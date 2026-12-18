//! OAuth / session routes (案 A — paths match OmniAuth).
//!
//! Ruby: `AuthController`, `config/initializers/omniauth.rb`

use crate::auth_return_to::{
    allowed_return_to, append_oauth_conversion_query, default_post_login_redirect,
    google_oauth_configured, login_error, normalize_oauth_return_to, oauth_csrf_state_matches,
    spa_login_redirect_url, OAUTH_CSRF_STATE_COOKIE, OAUTH_RETURN_TO_COOKIE,
};
use crate::security_audit_log::log_login_success;
use crate::security_audit_log::log_logout;
use crate::state::AppState;
use agrr_adapters_sqlite::{
    AuthOmniauthSessionSqliteGateway, GoogleOAuthUserInfo, OmniauthCallbackStatus,
    SessionLookupSqliteGateway,
};
use agrr_domain::auth::gateways::UserSessionRevocationGateway;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Router,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use oauth2::{
    basic::BasicClient, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, RedirectUrl,
    Scope, TokenResponse, TokenUrl,
};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/login", get(login_page))
        .route("/{locale}/auth/login", get(login_page))
        .route("/auth/google_oauth2", post(start_google_oauth))
        .route("/auth/google_oauth2/callback", get(google_callback))
        .route("/auth/failure", get(auth_failure))
        .route("/auth/logout", post(logout))
}

#[derive(Debug, Deserialize)]
struct LoginQuery {
    return_to: Option<String>,
}

async fn login_page(Query(query): Query<LoginQuery>) -> Redirect {
    Redirect::temporary(&spa_login_redirect_url(query.return_to.as_deref(), None))
}

async fn start_google_oauth(
    State(state): State<AppState>,
    Query(query): Query<LoginQuery>,
    jar: CookieJar,
) -> Result<Response, StatusCode> {
    if !google_oauth_configured(&state.google_client_id, &state.google_client_secret) {
        tracing::warn!("Google OAuth not configured — redirecting to SPA login");
        return Ok(Redirect::to(&spa_login_redirect_url(
            query.return_to.as_deref(),
            Some(login_error::OAUTH_NOT_CONFIGURED),
        ))
        .into_response());
    }

    let jar = if let Some(ref url) = query.return_to.filter(|u| allowed_return_to(u)) {
        let mut cookie = Cookie::new(OAUTH_RETURN_TO_COOKIE, url.clone());
        cookie.set_http_only(true);
        cookie.set_same_site(SameSite::Lax);
        cookie.set_path("/");
        jar.add(cookie)
    } else {
        jar
    };

    let client = google_oauth_client(&state)?;
    let (auth_url, csrf_secret) = build_google_authorize_url(&client);
    let jar = jar_with_oauth_csrf(jar, &csrf_secret);
    Ok((jar, Redirect::to(auth_url.as_str())).into_response())
}

#[derive(Debug, Deserialize)]
struct OAuthCallbackQuery {
    code: Option<String>,
    error: Option<String>,
    state: Option<String>,
}

async fn google_callback(
    State(state): State<AppState>,
    Query(query): Query<OAuthCallbackQuery>,
    jar: CookieJar,
) -> Result<Response, StatusCode> {
    if query.error.is_some() || query.code.is_none() {
        return Ok(Redirect::temporary(&spa_login_redirect_url(
            None,
            Some(login_error::OAUTH_DENIED),
        ))
        .into_response());
    }
    let stored_csrf = jar
        .get(OAUTH_CSRF_STATE_COOKIE)
        .map(|c| c.value().to_string());
    if !oauth_csrf_state_matches(stored_csrf.as_deref(), query.state.as_deref()) {
        tracing::warn!("OAuth callback rejected: CSRF state mismatch");
        return Ok(Redirect::temporary(&spa_login_redirect_url(
            None,
            Some(login_error::CSRF_MISMATCH),
        ))
        .into_response());
    }
    let jar = jar.remove(Cookie::from(OAUTH_CSRF_STATE_COOKIE));
    let client = google_oauth_client(&state)?;
    let token = match client
        .exchange_code(AuthorizationCode::new(query.code.unwrap()))
        .request_async(oauth2::reqwest::async_http_client)
        .await
    {
        Ok(token) => token,
        Err(err) => {
            tracing::warn!("OAuth token exchange failed: {err}");
            return Ok(Redirect::temporary(&spa_login_redirect_url(
                None,
                Some(login_error::TOKEN_EXCHANGE_FAILED),
            ))
            .into_response());
        }
    };

    let userinfo: serde_json::Value = match reqwest::Client::new()
        .get("https://www.googleapis.com/oauth2/v2/userinfo")
        .bearer_auth(token.access_token().secret())
        .send()
        .await
    {
        Ok(response) => match response.json().await {
            Ok(json) => json,
            Err(err) => {
                tracing::warn!("OAuth userinfo JSON parse failed: {err}");
                return Ok(Redirect::temporary(&spa_login_redirect_url(
                    None,
                    Some(login_error::TOKEN_EXCHANGE_FAILED),
                ))
                .into_response());
            }
        },
        Err(err) => {
            tracing::warn!("OAuth userinfo request failed: {err}");
            return Ok(Redirect::temporary(&spa_login_redirect_url(
                None,
                Some(login_error::TOKEN_EXCHANGE_FAILED),
            ))
            .into_response());
        }
    };

    let info = extract_google_oauth_user_info(&userinfo);

    let sqlite = state.sqlite.clone();
    let result = match crate::blocking::run_blocking_http(move || {
        AuthOmniauthSessionSqliteGateway::new(sqlite).process_google_callback(&info)
    })
    .await
    {
        Ok(result) => result,
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    if result.status != OmniauthCallbackStatus::Success {
        return Ok(Redirect::temporary(&spa_login_redirect_url(
            None,
            Some(login_error::AUTHENTICATION_FAILED),
        ))
        .into_response());
    }

    if let Some(user_id) = result.user_id {
        log_login_success(user_id);
    }

    let mut cookie = Cookie::new("session_id", result.session_id.unwrap_or_default());
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_path("/");
    if state.secure_cookies {
        cookie.set_secure(true);
    }
    if let Some(expires) = result.expires_at_rfc3339 {
        if let Ok(time) = time::OffsetDateTime::parse(
            &expires,
            &time::format_description::well_known::Iso8601::DEFAULT,
        ) {
            cookie.set_expires(time);
        }
    }

    let redirect_target = jar
        .get(OAUTH_RETURN_TO_COOKIE)
        .map(|c| c.value().to_string())
        .filter(|u| allowed_return_to(u))
        .map(|u| normalize_oauth_return_to(&u))
        .map(|u| append_oauth_conversion_query(&u))
        .unwrap_or_else(|| append_oauth_conversion_query(&default_post_login_redirect()));

    let jar = jar.add(cookie).remove(Cookie::from(OAUTH_RETURN_TO_COOKIE));
    Ok((jar, Redirect::temporary(&redirect_target)).into_response())
}

async fn auth_failure() -> Redirect {
    Redirect::temporary(&spa_login_redirect_url(
        None,
        Some(login_error::AUTHENTICATION_FAILED),
    ))
}

async fn logout(State(state): State<AppState>, jar: CookieJar) -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        if let Some(session_cookie) = jar.get("session_id") {
            if let Ok(Some(record)) = SessionLookupSqliteGateway::new(state.sqlite.clone())
                .find_active_by_session_id(session_cookie.value())
            {
                log_logout(record.user_id);
                agrr_adapters_sqlite::UserSessionRevocationSqliteGateway::new(state.sqlite.clone())
                    .delete_session_by_session_id(session_cookie.value());
            }
        }
        let jar = jar.remove(Cookie::from("session_id"));
        (jar, Redirect::to(&spa_login_redirect_url(None, None)))
    })
    .await
    {
        Ok(value) => axum::response::IntoResponse::into_response(value),
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

fn jar_with_oauth_csrf(jar: CookieJar, csrf_secret: &str) -> CookieJar {
    let mut cookie = Cookie::new(OAUTH_CSRF_STATE_COOKIE, csrf_secret.to_string());
    cookie.set_http_only(true);
    cookie.set_same_site(SameSite::Lax);
    cookie.set_path("/");
    jar.add(cookie)
}

fn google_oauth_client(state: &AppState) -> Result<BasicClient, StatusCode> {
    let redirect = crate::auth_return_to::google_oauth_redirect_uri();
    Ok(BasicClient::new(
        ClientId::new(state.google_client_id.to_string()),
        Some(ClientSecret::new(state.google_client_secret.to_string())),
        AuthUrl::new("https://accounts.google.com/o/oauth2/v2/auth".into()).unwrap(),
        Some(TokenUrl::new("https://oauth2.googleapis.com/token".into()).unwrap()),
    )
    .set_redirect_uri(RedirectUrl::new(redirect).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?))
}

fn build_google_authorize_url(client: &BasicClient) -> (url::Url, String) {
    let (auth_url, csrf) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new("openid".into()))
        .add_scope(Scope::new("email".into()))
        .url();
    (auth_url, csrf.secret().to_string())
}

/// OAuth userinfo JSON から `google_id` と `email` のみを取り出す（name / picture は無視）。
fn extract_google_oauth_user_info(userinfo: &serde_json::Value) -> GoogleOAuthUserInfo {
    GoogleOAuthUserInfo {
        google_id: userinfo["id"].as_str().unwrap_or("").to_string(),
        email: userinfo["email"].as_str().unwrap_or("").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oauth2::{basic::BasicClient, AuthUrl, ClientId, RedirectUrl, TokenUrl};

    fn test_oauth_client() -> BasicClient {
        BasicClient::new(
            ClientId::new("test-client-id".into()),
            None,
            AuthUrl::new("https://accounts.google.com/o/oauth2/v2/auth".into()).unwrap(),
            Some(TokenUrl::new("https://oauth2.googleapis.com/token".into()).unwrap()),
        )
        .set_redirect_uri(RedirectUrl::new("http://localhost/auth/callback".into()).unwrap())
    }

    #[test]
    fn build_google_authorize_url_scopes_openid_and_email_only() {
        let client = test_oauth_client();
        let (url, _csrf) = build_google_authorize_url(&client);
        let query = url.query().unwrap_or("");
        assert!(query.contains("scope="), "query: {query}");
        let scope_param = query
            .split('&')
            .find(|p| p.starts_with("scope="))
            .expect("scope param");
        let scope_value = scope_param.trim_start_matches("scope=");
        let scope_decoded = scope_value.replace('+', " ").replace("%20", " ");
        assert!(scope_decoded.contains("openid"));
        assert!(scope_decoded.contains("email"));
        assert!(
            !scope_decoded.contains("profile"),
            "profile scope must not be requested: {scope_decoded}"
        );
    }

    #[test]
    fn extract_google_oauth_user_info_ignores_name_and_picture() {
        let userinfo = serde_json::json!({
            "id": "google-subject-123",
            "email": "user@example.com",
            "name": "Full Name",
            "picture": "https://lh3.googleusercontent.com/photo"
        });
        let info = extract_google_oauth_user_info(&userinfo);
        assert_eq!(info.google_id, "google-subject-123");
        assert_eq!(info.email, "user@example.com");
    }

    #[test]
    fn extract_google_oauth_user_info_defaults_missing_fields_to_empty() {
        let userinfo = serde_json::json!({ "verified_email": true });
        let info = extract_google_oauth_user_info(&userinfo);
        assert_eq!(info.google_id, "");
        assert_eq!(info.email, "");
    }

    #[test]
    fn post_google_oauth2_returns_see_other_when_oauth_not_configured() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/auth/google_oauth2")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::SEE_OTHER, response.status());
    }

    #[test]
    fn post_google_oauth2_redirects_to_google_when_configured() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use std::sync::Arc;
        use tower::util::ServiceExt;

        let _guard = crate::auth_return_to::oauth_env_test_lock::env_test_lock();
        std::env::set_var("FRONTEND_URL", "http://127.0.0.1:4200");

        let mut state = test_app_state(test_pool_with_plan(1).pool);
        state.google_client_id = Arc::new("integration-test-client-id".into());
        state.google_client_secret = Arc::new("integration-test-client-secret".into());
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"http://127.0.0.1:4200/plans").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/auth/google_oauth2?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::SEE_OTHER, response.status());
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            location.starts_with("https://accounts.google.com/o/oauth2"),
            "location: {location}"
        );
        let set_cookie = response
            .headers()
            .get_all(axum::http::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            set_cookie.contains("oauth_return_to="),
            "expected return_to cookie, cookies: {set_cookie}"
        );
        assert!(
            set_cookie.contains("oauth_csrf_state="),
            "expected csrf cookie, cookies: {set_cookie}"
        );

        std::env::remove_var("FRONTEND_URL");
    }

    #[test]
    fn post_google_oauth2_omits_return_to_cookie_when_disallowed() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use std::sync::Arc;
        use tower::util::ServiceExt;

        let mut state = test_app_state(test_pool_with_plan(1).pool);
        state.google_client_id = Arc::new("integration-test-client-id".into());
        state.google_client_secret = Arc::new("integration-test-client-secret".into());
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"https://evil.example/phish").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/auth/google_oauth2?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::SEE_OTHER, response.status());
        let set_cookie = response
            .headers()
            .get_all(axum::http::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !set_cookie.contains("oauth_return_to="),
            "disallowed return_to must not be stored: {set_cookie}"
        );
        assert!(
            set_cookie.contains("oauth_csrf_state="),
            "csrf cookie still required: {set_cookie}"
        );
    }

    #[test]
    fn post_google_oauth2_omits_return_to_cookie_for_javascript_scheme() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use std::sync::Arc;
        use tower::util::ServiceExt;

        let mut state = test_app_state(test_pool_with_plan(1).pool);
        state.google_client_id = Arc::new("integration-test-client-id".into());
        state.google_client_secret = Arc::new("integration-test-client-secret".into());
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"javascript:alert(document.domain)").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/auth/google_oauth2?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::SEE_OTHER, response.status());
        let set_cookie = response
            .headers()
            .get_all(axum::http::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !set_cookie.contains("oauth_return_to="),
            "javascript return_to must not be stored: {set_cookie}"
        );
    }

    #[test]
    fn login_page_redirects_to_spa_login_without_query() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let _guard = crate::auth_return_to::oauth_env_test_lock::env_test_lock();
        std::env::set_var("FRONTEND_URL", "http://127.0.0.1:4200");

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .uri("/auth/login")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::TEMPORARY_REDIRECT, response.status());
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(location, "http://127.0.0.1:4200/login");

        std::env::remove_var("FRONTEND_URL");
    }

    #[test]
    fn login_page_redirects_with_allowed_return_to_query() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let _guard = crate::auth_return_to::oauth_env_test_lock::env_test_lock();
        std::env::set_var("FRONTEND_URL", "http://127.0.0.1:4200");

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"http://127.0.0.1:4200/plans").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .uri(format!("/auth/login?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::TEMPORARY_REDIRECT, response.status());
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(
            location,
            "http://127.0.0.1:4200/login?return_to=http%3A%2F%2F127.0.0.1%3A4200%2Fplans"
        );

        std::env::remove_var("FRONTEND_URL");
    }

    #[test]
    fn login_page_omits_disallowed_return_to_query() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let _guard = crate::auth_return_to::oauth_env_test_lock::env_test_lock();
        std::env::set_var("FRONTEND_URL", "http://127.0.0.1:4200");

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"https://evil.example/phish").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .uri(format!("/auth/login?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::TEMPORARY_REDIRECT, response.status());
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(location, "http://127.0.0.1:4200/login");

        std::env::remove_var("FRONTEND_URL");
    }

    #[test]
    fn login_page_locale_prefixed_route_redirects_like_plain_login() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let _guard = crate::auth_return_to::oauth_env_test_lock::env_test_lock();
        std::env::set_var("FRONTEND_URL", "http://127.0.0.1:4200");

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let return_to: String =
            url::form_urlencoded::byte_serialize(b"http://127.0.0.1:4200/plans").collect();
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .uri(format!("/ja/auth/login?return_to={return_to}"))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::TEMPORARY_REDIRECT, response.status());
        let location = response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert_eq!(
            location,
            "http://127.0.0.1:4200/login?return_to=http%3A%2F%2F127.0.0.1%3A4200%2Fplans"
        );

        std::env::remove_var("FRONTEND_URL");
    }

    #[test]
    fn post_logout_returns_see_other() {
        use crate::test_support::{test_app_state, test_pool_with_plan};
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::util::ServiceExt;

        let state = test_app_state(test_pool_with_plan(1).pool);
        let app = routes().with_state(state);
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let response = rt.block_on(async {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/auth/logout")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response")
        });

        assert_eq!(StatusCode::SEE_OTHER, response.status());
    }
}
