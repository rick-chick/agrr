//! JSON API auth routes (`GET /api/v1/auth/me`).

use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use agrr_adapters_sqlite::SessionUserReadSqliteGateway;
use agrr_adapters_sqlite::UserSessionRevocationSqliteGateway;
use agrr_domain::auth::interactors::AuthUserLogoutInteractor;
use agrr_domain::auth::ports::AuthUserLogoutOutputPort;
use axum::{
    extract::State,
    http::StatusCode,
    routing::{delete, get},
    Json, Router,
};
use axum_extra::extract::cookie::{Cookie, CookieJar};
use serde::Serialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/me", get(auth_me))
        .route("/api/v1/auth/logout", delete(auth_logout))
}

struct LogoutPresenter;

impl AuthUserLogoutOutputPort for LogoutPresenter {
    fn on_success(&mut self) {}
    fn on_not_logged_in(&mut self) {}
}

#[derive(Serialize)]
struct MeResponse {
    user: MeUser,
}

#[derive(Serialize)]
struct MeUser {
    id: i64,
    name: Option<String>,
    email: Option<String>,
    avatar_url: Option<String>,
    admin: bool,
    /// Masked preview only — full key is returned from generate/regenerate endpoints.
    api_key: Option<String>,
}

/// Mask API key for `/me` — full key is only returned on generate/regenerate.
fn mask_api_key(raw: &str) -> String {
    if raw.len() <= 8 {
        return "****".to_string();
    }
    format!("{}****{}", &raw[..4], &raw[raw.len() - 4..])
}

async fn auth_logout(State(state): State<AppState>, jar: CookieJar) -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        let session_id = jar.get("session_id").map(|c| c.value().to_string());
        let authenticated = session_id.is_some();
        let gateway = UserSessionRevocationSqliteGateway::new(state.sqlite.clone());
        let mut presenter = LogoutPresenter;
        let mut interactor = AuthUserLogoutInteractor::new(&mut presenter, &gateway);
        interactor.call(authenticated, session_id.as_deref().unwrap_or(""));
        let jar = jar.remove(Cookie::from("session_id"));
        (jar, Json(serde_json::json!({"success": true})))
    })
    .await
    {
        Ok(value) => axum::response::IntoResponse::into_response(value),
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

async fn auth_me(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Json<MeResponse>, (StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;
        let gateway = SessionUserReadSqliteGateway::new(state.sqlite.clone());
        let row = gateway.find_by_id(user_id).map_err(|_| {
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;
        Ok(Json(MeResponse {
            user: MeUser {
                id: row.id,
                name: row.name,
                email: row.email,
                avatar_url: row.avatar_url,
                admin: row.admin,
                api_key: row.api_key.as_deref().map(mask_api_key),
            },
        }))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_api_key_hides_middle_of_long_key() {
        let raw = "agr_test_key_1234567890";
        let masked = mask_api_key(raw);
        assert_eq!(masked, "agr_****7890");
        assert_ne!(masked, raw);
    }

    #[test]
    fn mask_api_key_short_key_is_fully_hidden() {
        assert_eq!(mask_api_key("short"), "****");
    }
}
