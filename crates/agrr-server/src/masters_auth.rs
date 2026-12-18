//! Masters API authentication (API key or session cookie) — Rails `BaseController` parity.

use crate::api_error::{single_failure, single_failure_with_code};
use crate::state::AppState;
use agrr_adapters_sqlite::{ApiKeyPrincipalSqliteGateway, SessionCookiePrincipalSqliteGateway};
use agrr_domain::shared::dtos::{
    masters_api_scope_allows, MastersApiAccessRequirement, MastersApiCredentialsResolveInput,
    SessionPrincipal,
};
use agrr_domain::shared::interactors::MastersApiCredentialsResolveInteractor;
use agrr_domain::shared::ports::MastersApiCredentialsResolveOutputPort;
use axum::{
    extract::{FromRef, FromRequestParts},
    http::{request::Parts, HeaderMap, Method, StatusCode},
};
use axum_extra::extract::cookie::CookieJar;

#[cfg(test)]
tokio::task_local! {
    pub(crate) static RESOLVE_CALL_COUNT: std::sync::Arc<std::sync::atomic::AtomicUsize>;
}

#[cfg(test)]
thread_local! {
    static RESOLVE_COUNTER_IN_BLOCKING: std::cell::Cell<Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) struct BlockingResolveCounterGuard {
    _installed: bool,
}

#[cfg(test)]
impl BlockingResolveCounterGuard {
    pub(crate) fn install(counter: Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>) -> Self {
        RESOLVE_COUNTER_IN_BLOCKING.with(|c| c.set(counter));
        Self { _installed: true }
    }
}

#[cfg(test)]
impl Drop for BlockingResolveCounterGuard {
    fn drop(&mut self) {
        RESOLVE_COUNTER_IN_BLOCKING.with(|c| c.set(None));
    }
}

#[cfg(test)]
fn blocking_resolve_counter_slot_is_none() -> bool {
    RESOLVE_COUNTER_IN_BLOCKING.with(|c| {
        let value = c.take();
        let is_none = value.is_none();
        c.set(value);
        is_none
    })
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct MastersAuthBlockingPanicProbe;

/// Middleware → extractor handoff for a single auth resolution per request.
#[derive(Clone)]
pub(crate) enum MastersAuthResolution {
    Principal(SessionPrincipal),
    Denied,
}

/// Resolved masters API user id (non-anonymous).
#[derive(Clone, Copy)]
pub struct MastersUserId(pub i64);

struct ResolvePort {
    principal: Option<SessionPrincipal>,
    denied: bool,
}

impl MastersApiCredentialsResolveOutputPort for ResolvePort {
    fn on_success(&mut self, principal: SessionPrincipal) {
        if principal.authenticated() {
            self.principal = Some(principal);
        } else {
            self.denied = true;
        }
    }

    fn on_invalid_api_key(&mut self) {
        self.denied = true;
    }

    fn on_login_required(&mut self) {
        self.denied = true;
    }
}

pub fn extract_api_key(headers: &HeaderMap, _query: Option<&str>) -> Option<String> {
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let auth = auth.trim();
        if let Some(rest) = auth.strip_prefix("Bearer ") {
            let key = rest.trim();
            if !key.is_empty() {
                return Some(key.to_string());
            }
        }
    }
    if let Some(key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        let key = key.trim();
        if !key.is_empty() {
            return Some(key.to_string());
        }
    }
    None
}

pub fn resolve_masters_principal(
    state: &AppState,
    jar: &CookieJar,
    headers: &HeaderMap,
    query_api_key: Option<&str>,
) -> Result<SessionPrincipal, StatusCode> {
    #[cfg(test)]
    if let Some(counter) = RESOLVE_COUNTER_IN_BLOCKING.with(|c| c.take()) {
        counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        RESOLVE_COUNTER_IN_BLOCKING.with(|c| c.set(Some(counter)));
    }
    let session_id = jar.get("session_id").map(|c| c.value().to_string());
    let input =
        MastersApiCredentialsResolveInput::new(extract_api_key(headers, query_api_key), session_id);
    let api_gw = ApiKeyPrincipalSqliteGateway::new(state.sqlite.clone());
    let session_gw = SessionCookiePrincipalSqliteGateway::new(state.sqlite.clone());
    let mut port = ResolvePort {
        principal: None,
        denied: false,
    };
    let mut interactor =
        MastersApiCredentialsResolveInteractor::new(&mut port, &api_gw, &session_gw);
    interactor.call(&input);
    if port.denied {
        return Err(StatusCode::UNAUTHORIZED);
    }
    port.principal.ok_or(StatusCode::UNAUTHORIZED)
}

pub fn resolve_masters_user_id(
    state: &AppState,
    jar: &CookieJar,
    headers: &HeaderMap,
    query_api_key: Option<&str>,
) -> Result<i64, StatusCode> {
    resolve_masters_principal(state, jar, headers, query_api_key).map(|p| p.id)
}

fn scope_denied() -> (StatusCode, axum::Json<serde_json::Value>) {
    (
        StatusCode::FORBIDDEN,
        axum::Json(single_failure_with_code("forbidden", "insufficient_scope")),
    )
}

fn unauthorized() -> (StatusCode, axum::Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(single_failure("unauthorized")),
    )
}

fn enforce_api_key_scopes(
    principal: &SessionPrincipal,
    method: &Method,
    path: &str,
    query: Option<&str>,
) -> Result<(), (StatusCode, axum::Json<serde_json::Value>)> {
    let Some(scopes) = principal.api_key_scopes.as_ref() else {
        return Ok(());
    };
    let Some(requirement) = MastersApiAccessRequirement::from_http(method.as_str(), path, query)
    else {
        return Ok(());
    };
    if masters_api_scope_allows(scopes, requirement) {
        Ok(())
    } else {
        Err(scope_denied())
    }
}

impl<S> FromRequestParts<S> for MastersUserId
where
    S: Send + Sync,
    AppState: axum::extract::FromRef<S>,
{
    type Rejection = (StatusCode, axum::Json<serde_json::Value>);

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(resolution) = parts.extensions.get::<MastersAuthResolution>().cloned() {
            let method = parts.method.clone();
            let path = parts.uri.path().to_string();
            let query = parts.uri.query().map(str::to_string);
            return match resolution {
                MastersAuthResolution::Principal(principal) => {
                    enforce_api_key_scopes(&principal, &method, &path, query.as_deref())?;
                    Ok(MastersUserId(principal.id))
                }
                MastersAuthResolution::Denied => Err(unauthorized()),
            };
        }

        let app_state = AppState::from_ref(state);
        let jar = CookieJar::from_request_parts(parts, state)
            .await
            .map_err(|_| unauthorized())?;
        let headers = parts.headers.clone();
        let method = parts.method.clone();
        let path = parts.uri.path().to_string();
        let query = parts.uri.query().map(str::to_string);
        #[cfg(test)]
        let resolve_counter = RESOLVE_CALL_COUNT
            .try_with(|c| c.clone())
            .ok();
        #[cfg(test)]
        let panic_in_blocking = parts
            .extensions
            .get::<MastersAuthBlockingPanicProbe>()
            .is_some();
        crate::blocking::run_blocking_http_result(move || {
            #[cfg(test)]
            let _resolve_counter_guard =
                BlockingResolveCounterGuard::install(resolve_counter.clone());
            #[cfg(test)]
            if panic_in_blocking {
                panic!("intentional masters auth panic");
            }
            let principal = resolve_masters_principal(&app_state, &jar, &headers, None)
                .map_err(|_| unauthorized())?;
            enforce_api_key_scopes(&principal, &method, &path, query.as_deref())?;
            Ok(MastersUserId(principal.id))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_app_state;
    use agrr_adapters_sqlite::SqlitePool;
    use axum::body::Body;
    use axum::extract::FromRequestParts;
    use axum::http::Request;
    #[test]
    fn blocking_resolve_counter_guard_clears_slot_on_panic() {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;

        let counter = Arc::new(AtomicUsize::new(0));
        let panic_result = catch_unwind(AssertUnwindSafe(|| {
            let _guard = BlockingResolveCounterGuard::install(Some(counter));
            panic!("intentional guard panic");
        }));
        assert!(panic_result.is_err());
        assert!(
            blocking_resolve_counter_slot_is_none(),
            "thread_local counter slot must be cleared after panic"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn from_request_parts_reports_blocking_panic_as_internal_error() {
        let state = tokio::task::spawn_blocking(|| test_app_state(SqlitePool::new(":memory:")))
            .await
            .expect("app state");
        let request = Request::builder()
            .uri("/api/v1/masters/crops")
            .body(Body::empty())
            .expect("request");
        let (mut parts, _) = request.into_parts();
        parts.extensions.insert(MastersAuthBlockingPanicProbe);
        let rejection = MastersUserId::from_request_parts(&mut parts, &state).await;
        tokio::task::spawn_blocking(move || drop(state))
            .await
            .expect("drop app state");
        match rejection {
            Ok(_) => panic!("blocking panic must reject the extractor"),
            Err(error) => {
                assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, error.0);
                assert_eq!(error.1 .0["errors"][0], "internal server error");
            }
        }
    }

    #[test]
    fn enforce_api_key_scopes_allows_session_principal() {
        let principal = SessionPrincipal {
            id: 1,
            email: String::new(),
            name: String::new(),
            admin: false,
            anonymous: false,
            api_key_scopes: None,
        };
        assert!(
            enforce_api_key_scopes(&principal, &Method::POST, "/api/v1/masters/crops", None)
                .is_ok()
        );
    }

    #[test]
    fn extract_api_key_ignores_query_parameter() {
        let headers = HeaderMap::new();
        assert!(extract_api_key(&headers, Some("secret-key")).is_none());
    }

    #[test]
    fn enforce_api_key_scopes_denies_write_without_write_scope() {
        let principal = SessionPrincipal {
            id: 1,
            email: String::new(),
            name: String::new(),
            admin: false,
            anonymous: false,
            api_key_scopes: Some(vec!["masters:read".into()]),
        };
        assert!(
            enforce_api_key_scopes(&principal, &Method::GET, "/api/v1/masters/crops", None).is_ok()
        );
        assert!(
            enforce_api_key_scopes(&principal, &Method::POST, "/api/v1/masters/crops", None)
                .is_err()
        );
    }

    #[test]
    fn extract_api_key_reads_bearer_authorization_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            "Bearer   my-api-key  ".parse().expect("authorization"),
        );
        assert_eq!(
            extract_api_key(&headers, None).as_deref(),
            Some("my-api-key")
        );
    }

    #[test]
    fn extract_api_key_reads_x_api_key_when_bearer_absent() {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", "  secret-key  ".parse().expect("x-api-key"));
        assert_eq!(
            extract_api_key(&headers, None).as_deref(),
            Some("secret-key")
        );
    }

    #[test]
    fn extract_api_key_prefers_bearer_over_x_api_key() {
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Bearer bearer-key".parse().unwrap());
        headers.insert("x-api-key", "header-key".parse().unwrap());
        assert_eq!(
            extract_api_key(&headers, None).as_deref(),
            Some("bearer-key")
        );
    }

    #[test]
    fn extract_api_key_ignores_empty_bearer_and_blank_x_api_key() {
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Bearer   ".parse().unwrap());
        assert!(extract_api_key(&headers, None).is_none());

        headers.insert("x-api-key", "   ".parse().unwrap());
        assert!(extract_api_key(&headers, None).is_none());
    }

    fn masters_test_pool_with_api_key_user(
        user_id: i64,
        api_key: &str,
        scopes: Option<&str>,
    ) -> (agrr_adapters_sqlite::SqlitePool, tempfile::NamedTempFile) {
        use agrr_adapters_sqlite::api_keys::{api_key_prefix, hash_api_key};
        use agrr_adapters_sqlite::SqlitePool;
        use rusqlite::params;
        use tempfile::NamedTempFile;

        let file = NamedTempFile::new().expect("temp db");
        let path = file.path().to_str().expect("utf8 path");
        let pool = SqlitePool::new(path);
        let hash = hash_api_key(api_key);
        let prefix = api_key_prefix(api_key);
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE users (
                   id INTEGER PRIMARY KEY,
                   email TEXT,
                   name TEXT,
                   admin INTEGER DEFAULT 0,
                   is_anonymous INTEGER DEFAULT 0,
                   api_key TEXT,
                   api_key_hash TEXT,
                   api_key_prefix TEXT,
                   api_key_scopes TEXT,
                   created_at TEXT DEFAULT (datetime('now')),
                   updated_at TEXT DEFAULT (datetime('now'))
                 );
                 CREATE UNIQUE INDEX \"index_users_on_api_key_hash\" ON users (api_key_hash)
                   WHERE api_key_hash IS NOT NULL;",
            )?;
            conn.execute(
                "INSERT INTO users (id, email, name, admin, is_anonymous, api_key_hash, api_key_prefix, api_key_scopes)
                 VALUES (?1, 'u@test', 'User', 0, 0, ?2, ?3, ?4)",
                params![user_id, hash, prefix, scopes],
            )?;
            Ok(())
        })
        .expect("seed users");
        (pool, file)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn from_request_parts_uses_extension_principal_without_resolve() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let principal = SessionPrincipal {
                    id: 42,
                    email: String::new(),
                    name: String::new(),
                    admin: false,
                    anonymous: false,
                    api_key_scopes: Some(vec!["masters:read".into(), "masters:write".into()]),
                };
                let (pool, _db_file) =
                    masters_test_pool_with_api_key_user(42, "unused", None);
                let state = tokio::task::spawn_blocking(move || test_app_state(pool))
                    .await
                    .expect("app state");
                let request = Request::builder()
                    .uri("/api/v1/masters/crops")
                    .method(Method::GET)
                    .body(Body::empty())
                    .expect("request");
                let (mut parts, _) = request.into_parts();
                parts
                    .extensions
                    .insert(MastersAuthResolution::Principal(principal));
                let user_id =
                    MastersUserId::from_request_parts(&mut parts, &state)
                        .await
                        .expect("principal from extension");
                assert_eq!(user_id.0, 42);
                assert_eq!(counter.load(Ordering::Relaxed), 0);
            })
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn from_request_parts_extension_principal_enforces_scopes_without_resolve() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let principal = SessionPrincipal {
                    id: 42,
                    email: String::new(),
                    name: String::new(),
                    admin: false,
                    anonymous: false,
                    api_key_scopes: Some(vec!["masters:read".into()]),
                };
                let (pool, _db_file) =
                    masters_test_pool_with_api_key_user(42, "unused", None);
                let state = tokio::task::spawn_blocking(move || test_app_state(pool))
                    .await
                    .expect("app state");
                let request = Request::builder()
                    .uri("/api/v1/masters/crops")
                    .method(Method::POST)
                    .body(Body::empty())
                    .expect("request");
                let (mut parts, _) = request.into_parts();
                parts
                    .extensions
                    .insert(MastersAuthResolution::Principal(principal));
                let rejection =
                    MastersUserId::from_request_parts(&mut parts, &state).await;
                match rejection {
                    Err((status, _)) => assert_eq!(status, StatusCode::FORBIDDEN),
                    Ok(_) => panic!("expected forbidden"),
                }
                assert_eq!(counter.load(Ordering::Relaxed), 0);
            })
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn from_request_parts_denied_extension_returns_401_without_resolve() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let (pool, _db_file) = masters_test_pool_with_api_key_user(1, "unused", None);
                let state = tokio::task::spawn_blocking(move || test_app_state(pool))
                    .await
                    .expect("app state");
                let request = Request::builder()
                    .uri("/api/v1/masters/crops")
                    .body(Body::empty())
                    .expect("request");
                let (mut parts, _) = request.into_parts();
                parts.extensions.insert(MastersAuthResolution::Denied);
                let rejection =
                    MastersUserId::from_request_parts(&mut parts, &state).await;
                match rejection {
                    Err((status, _)) => assert_eq!(status, StatusCode::UNAUTHORIZED),
                    Ok(_) => panic!("expected unauthorized"),
                }
                assert_eq!(counter.load(Ordering::Relaxed), 0);
            })
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn from_request_parts_without_extension_resolves_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let api_key = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let (pool, _db_file) = masters_test_pool_with_api_key_user(
                    77,
                    api_key,
                    Some(r#"["masters:read"]"#),
                );
                let state = tokio::task::spawn_blocking(move || test_app_state(pool))
                    .await
                    .expect("app state");
                let request = Request::builder()
                    .uri("/api/v1/masters/crops")
                    .header("authorization", format!("Bearer {api_key}"))
                    .body(Body::empty())
                    .expect("request");
                let (mut parts, _) = request.into_parts();
                let user_id =
                    MastersUserId::from_request_parts(&mut parts, &state)
                        .await
                        .expect("resolved");
                assert_eq!(user_id.0, 77);
                assert_eq!(counter.load(Ordering::Relaxed), 1);
            })
            .await;
    }

    #[test]
    fn enforce_api_key_scopes_allows_unclassified_masters_http_methods() {
        let principal = SessionPrincipal {
            id: 1,
            email: String::new(),
            name: String::new(),
            admin: false,
            anonymous: false,
            api_key_scopes: Some(vec!["masters:read".into()]),
        };
        assert!(enforce_api_key_scopes(
            &principal,
            &Method::OPTIONS,
            "/api/v1/masters/crops",
            None,
        )
        .is_ok());
    }
}
