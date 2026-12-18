//! Per-user rate limits for Masters API (`/api/v1/masters/*`).

use crate::api_error::single_failure;
use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::CookieJar;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::masters_auth::{resolve_masters_principal, MastersAuthResolution};
use crate::state::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MastersRateLimitTier {
    Read,
    DryRun,
    Write,
    Apply,
}

#[derive(Debug, Clone, Copy)]
pub struct MastersRateLimitConfig {
    pub read_per_min: u32,
    pub dry_run_per_min: u32,
    pub write_per_min: u32,
    pub apply_per_min: u32,
}

impl MastersRateLimitConfig {
    pub fn from_env() -> Self {
        let test_script = std::env::var("AGRR_TEST_SCRIPT").ok().as_deref() == Some("1");
        Self {
            read_per_min: env_limit(
                "MASTERS_RATE_LIMIT_READ_PER_MIN",
                if test_script { 120 } else { 120 },
            ),
            dry_run_per_min: env_limit(
                "MASTERS_RATE_LIMIT_DRY_RUN_PER_MIN",
                if test_script { 30 } else { 30 },
            ),
            write_per_min: env_limit(
                "MASTERS_RATE_LIMIT_WRITE_PER_MIN",
                if test_script { 60 } else { 60 },
            ),
            apply_per_min: env_limit(
                "MASTERS_RATE_LIMIT_APPLY_PER_MIN",
                if test_script { 2 } else { 5 },
            ),
        }
    }

    fn limit_for(&self, tier: MastersRateLimitTier) -> u32 {
        match tier {
            MastersRateLimitTier::Read => self.read_per_min,
            MastersRateLimitTier::DryRun => self.dry_run_per_min,
            MastersRateLimitTier::Write => self.write_per_min,
            MastersRateLimitTier::Apply => self.apply_per_min,
        }
    }
}

fn env_limit(name: &str, default: u32) -> u32 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(default)
}

#[derive(Debug)]
struct WindowEntry {
    window_start: Instant,
    count: u32,
}

pub struct MastersRateLimiter {
    config: MastersRateLimitConfig,
    buckets: Mutex<HashMap<(i64, MastersRateLimitTier), WindowEntry>>,
}

impl MastersRateLimiter {
    pub fn new(config: MastersRateLimitConfig) -> Self {
        Self {
            config,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Returns `Ok(())` or `Err(retry_after_seconds)`.
    pub fn check(&self, user_id: i64, tier: MastersRateLimitTier) -> Result<(), u64> {
        self.check_at(user_id, tier, Instant::now())
    }

    fn check_at(&self, user_id: i64, tier: MastersRateLimitTier, now: Instant) -> Result<(), u64> {
        let limit = self.config.limit_for(tier);
        let window = Duration::from_secs(60);
        let mut buckets = self.buckets.lock().expect("masters rate limit mutex");
        buckets.retain(|_, entry| now.duration_since(entry.window_start) < window);
        let key = (user_id, tier);
        let entry = buckets.entry(key).or_insert(WindowEntry {
            window_start: now,
            count: 0,
        });
        if now.duration_since(entry.window_start) >= window {
            entry.window_start = now;
            entry.count = 0;
        }
        if entry.count >= limit {
            let elapsed = now.duration_since(entry.window_start);
            let retry_after = window.saturating_sub(elapsed).as_secs().max(1);
            return Err(retry_after);
        }
        entry.count += 1;
        Ok(())
    }

    #[cfg(test)]
    fn test_bucket_count(&self) -> usize {
        self.buckets.lock().expect("masters rate limit mutex").len()
    }
}

pub fn classify_masters_request(
    method: &Method,
    path: &str,
    query: Option<&str>,
) -> Option<MastersRateLimitTier> {
    if !path.starts_with("/api/v1/masters/") {
        return None;
    }
    if path.contains("/setup_proposal") {
        let query = query.unwrap_or("");
        if query.contains("mode=apply") {
            return Some(MastersRateLimitTier::Apply);
        }
        if query.contains("mode=dry_run") {
            return Some(MastersRateLimitTier::DryRun);
        }
    }
    if *method == Method::GET || *method == Method::HEAD {
        return Some(MastersRateLimitTier::Read);
    }
    if matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return Some(MastersRateLimitTier::Write);
    }
    None
}

fn rate_limit_response(retry_after: u64) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        "retry-after",
        HeaderValue::from_str(&retry_after.to_string()).unwrap_or(HeaderValue::from_static("60")),
    );
    (
        StatusCode::TOO_MANY_REQUESTS,
        headers,
        Json(single_failure("rate_limit")),
    )
        .into_response()
}

pub async fn middleware(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let query = request.uri().query().map(str::to_string);

    let Some(tier) = classify_masters_request(&method, &path, query.as_deref()) else {
        return next.run(request).await;
    };

    let (mut parts, body) = request.into_parts();
    let headers = parts.headers.clone();
    let jar = CookieJar::from_headers(&parts.headers);
    #[cfg(test)]
    let resolve_counter = crate::masters_auth::RESOLVE_CALL_COUNT
        .try_with(|c| c.clone())
        .ok();
    let state_for_blocking = state.clone();
    let resolution = match crate::blocking::run_blocking_http(move || {
        #[cfg(test)]
        let _resolve_counter_guard =
            crate::masters_auth::BlockingResolveCounterGuard::install(resolve_counter);
        resolve_masters_principal(&state_for_blocking, &jar, &headers, None)
    })
    .await
    {
        Ok(resolution) => resolution,
        Err((status, body)) => return (status, body).into_response(),
    };

    match resolution {
        Ok(principal) => {
            let user_id = principal.id;
            if let Err(retry_after) = state.masters_rate_limit.check(user_id, tier) {
                return rate_limit_response(retry_after);
            }
            parts
                .extensions
                .insert(MastersAuthResolution::Principal(principal));
        }
        Err(_) => {
            parts.extensions.insert(MastersAuthResolution::Denied);
        }
    }

    let request = Request::from_parts(parts, Body::from(body));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::masters_auth::MastersUserId;
    use crate::test_support::test_app_state;
    use agrr_adapters_sqlite::api_keys::{api_key_prefix, hash_api_key};
    use agrr_adapters_sqlite::SqlitePool;
    use axum::body::Body;
    use axum::http::Request;
    use axum::routing::get;
    use axum::{middleware, Router};
    use rusqlite::params;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tempfile::NamedTempFile;
    use tower::util::ServiceExt;

    fn masters_auth_pool(user_id: i64, api_key: &str) -> (SqlitePool, NamedTempFile) {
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
                   api_key_hash TEXT,
                   api_key_prefix TEXT,
                   api_key_scopes TEXT
                 );
                 CREATE UNIQUE INDEX \"index_users_on_api_key_hash\" ON users (api_key_hash)
                   WHERE api_key_hash IS NOT NULL;",
            )?;
            conn.execute(
                "INSERT INTO users (id, email, name, api_key_hash, api_key_prefix, api_key_scopes)
                 VALUES (?1, 'u@test', 'User', ?2, ?3, ?4)",
                params![
                    user_id,
                    hash,
                    prefix,
                    r#"["masters:read"]"#
                ],
            )?;
            Ok(())
        })
        .expect("seed");
        (pool, file)
    }

    async fn masters_middleware_test_app_with_handler_hits(
        state: crate::state::AppState,
        handler_hits: Arc<AtomicUsize>,
    ) -> Router {
        use axum::Extension;

        async fn echo_user_with_hit(
            MastersUserId(id): MastersUserId,
            Extension(hits): Extension<Arc<AtomicUsize>>,
        ) -> String {
            hits.fetch_add(1, Ordering::Relaxed);
            id.to_string()
        }

        Router::new()
            .route("/api/v1/masters/crops", get(echo_user_with_hit))
            .route_layer(middleware::from_fn_with_state(
                state.clone(),
                super::middleware,
            ))
            .layer(Extension(handler_hits))
            .with_state(state)
    }

    async fn masters_middleware_test_app(
        state: crate::state::AppState,
    ) -> Router {
        async fn echo_user(MastersUserId(id): MastersUserId) -> String {
            id.to_string()
        }

        Router::new()
            .route("/api/v1/masters/crops", get(echo_user))
            .route_layer(middleware::from_fn_with_state(
                state.clone(),
                super::middleware,
            ))
            .with_state(state)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn middleware_and_extractor_resolve_principal_once_on_success() {
        use crate::masters_auth::RESOLVE_CALL_COUNT;
        let api_key = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let (pool, db_file) = masters_auth_pool(55, api_key);
        let state = tokio::task::spawn_blocking(move || test_app_state(pool))
            .await
            .expect("state");
        let _keep_db = db_file;
        let app = masters_middleware_test_app(state).await;
        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let response = app
                    .oneshot(
                        Request::builder()
                            .uri("/api/v1/masters/crops")
                            .header("authorization", format!("Bearer {api_key}"))
                            .body(Body::empty())
                            .expect("request"),
                    )
                    .await
                    .expect("response");
                assert_eq!(response.status(), StatusCode::OK);
                assert_eq!(counter.load(Ordering::Relaxed), 1);
            })
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn middleware_returns_429_without_running_handler_when_rate_limited() {
        use crate::masters_auth::RESOLVE_CALL_COUNT;

        let api_key = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
        let user_id = 88_i64;
        let (pool, db_file) = masters_auth_pool(user_id, api_key);
        let state = tokio::task::spawn_blocking(move || {
            let mut state = test_app_state(pool);
            state.masters_rate_limit = Arc::new(MastersRateLimiter::new(MastersRateLimitConfig {
                read_per_min: 1,
                dry_run_per_min: 30,
                write_per_min: 60,
                apply_per_min: 5,
            }));
            state
                .masters_rate_limit
                .check(user_id, MastersRateLimitTier::Read)
                .expect("precheck exhausts read window");
            state
        })
        .await
        .expect("state");
        let _keep_db = db_file;
        let handler_hits = Arc::new(AtomicUsize::new(0));
        let app = masters_middleware_test_app_with_handler_hits(state, handler_hits.clone()).await;
        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let response = app
                    .oneshot(
                        Request::builder()
                            .uri("/api/v1/masters/crops")
                            .header("authorization", format!("Bearer {api_key}"))
                            .body(Body::empty())
                            .expect("request"),
                    )
                    .await
                    .expect("response");
                assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
                assert_eq!(handler_hits.load(Ordering::Relaxed), 0);
                assert_eq!(counter.load(Ordering::Relaxed), 1);
            })
            .await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn middleware_and_extractor_resolve_once_for_unauthorized() {
        use crate::masters_auth::RESOLVE_CALL_COUNT;
        let (pool, db_file) = masters_auth_pool(
            1,
            "unused-key-012345678901234567890123456789012345678901234567890",
        );
        let state = tokio::task::spawn_blocking(move || test_app_state(pool))
            .await
            .expect("state");
        let _keep_db = db_file;
        let app = masters_middleware_test_app(state).await;
        let counter = Arc::new(AtomicUsize::new(0));
        RESOLVE_CALL_COUNT
            .scope(counter.clone(), async {
                let response = app
                    .oneshot(
                        Request::builder()
                            .uri("/api/v1/masters/crops")
                            .body(Body::empty())
                            .expect("request"),
                    )
                    .await
                    .expect("response");
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
                assert_eq!(counter.load(Ordering::Relaxed), 1);
            })
            .await;
    }

    #[test]
    fn classify_apply_dry_run_and_read() {
        assert_eq!(
            classify_masters_request(
                &Method::POST,
                "/api/v1/masters/crops/1/setup_proposal",
                Some("mode=apply")
            ),
            Some(MastersRateLimitTier::Apply)
        );
        assert_eq!(
            classify_masters_request(
                &Method::POST,
                "/api/v1/masters/crops/1/setup_proposal",
                Some("mode=dry_run")
            ),
            Some(MastersRateLimitTier::DryRun)
        );
        assert_eq!(
            classify_masters_request(&Method::GET, "/api/v1/masters/crops", None),
            Some(MastersRateLimitTier::Read)
        );
        assert_eq!(
            classify_masters_request(&Method::POST, "/api/v1/masters/crops", None),
            Some(MastersRateLimitTier::Write)
        );
    }

    #[test]
    fn apply_limit_returns_retry_after() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 10,
            dry_run_per_min: 10,
            write_per_min: 10,
            apply_per_min: 2,
        });
        assert!(limiter.check(42, MastersRateLimitTier::Apply).is_ok());
        assert!(limiter.check(42, MastersRateLimitTier::Apply).is_ok());
        let retry = limiter
            .check(42, MastersRateLimitTier::Apply)
            .expect_err("third apply should be limited");
        assert!(retry >= 1);
    }

    #[test]
    fn write_limit_returns_retry_after() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 10,
            dry_run_per_min: 10,
            write_per_min: 2,
            apply_per_min: 10,
        });
        assert!(limiter.check(7, MastersRateLimitTier::Write).is_ok());
        assert!(limiter.check(7, MastersRateLimitTier::Write).is_ok());
        let retry = limiter
            .check(7, MastersRateLimitTier::Write)
            .expect_err("third write should be limited");
        assert!(retry >= 1);
    }

    #[test]
    fn classify_ignores_non_masters_paths() {
        assert_eq!(
            classify_masters_request(&Method::GET, "/api/v1/plans", None),
            None
        );
    }

    #[test]
    fn classify_treats_head_as_read_and_setup_proposal_without_mode_as_write() {
        assert_eq!(
            classify_masters_request(&Method::HEAD, "/api/v1/masters/crops", None),
            Some(MastersRateLimitTier::Read)
        );
        assert_eq!(
            classify_masters_request(
                &Method::POST,
                "/api/v1/masters/crops/1/setup_proposal",
                None
            ),
            Some(MastersRateLimitTier::Write)
        );
    }

    #[test]
    fn dry_run_limit_returns_retry_after() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 10,
            dry_run_per_min: 2,
            write_per_min: 10,
            apply_per_min: 10,
        });
        assert!(limiter.check(5, MastersRateLimitTier::DryRun).is_ok());
        assert!(limiter.check(5, MastersRateLimitTier::DryRun).is_ok());
        let retry = limiter
            .check(5, MastersRateLimitTier::DryRun)
            .expect_err("third dry_run should be limited");
        assert!(retry >= 1);
    }

    #[test]
    fn classify_returns_none_for_non_http_methods_on_masters_paths() {
        assert_eq!(
            classify_masters_request(&Method::OPTIONS, "/api/v1/masters/crops", None),
            None
        );
    }

    #[test]
    fn check_at_sweeps_expired_buckets_across_users() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 10,
            dry_run_per_min: 10,
            write_per_min: 10,
            apply_per_min: 10,
        });
        let t0 = Instant::now();
        assert!(limiter.check_at(1, MastersRateLimitTier::Read, t0).is_ok());
        assert!(limiter.check_at(2, MastersRateLimitTier::Read, t0).is_ok());
        assert_eq!(limiter.test_bucket_count(), 2);
        let t1 = t0 + Duration::from_secs(61);
        assert!(limiter.check_at(3, MastersRateLimitTier::Read, t1).is_ok());
        assert_eq!(
            limiter.test_bucket_count(),
            1,
            "expired read buckets should be removed on check"
        );
    }

    #[test]
    fn read_and_apply_limits_use_separate_buckets_per_user() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 1,
            dry_run_per_min: 10,
            write_per_min: 10,
            apply_per_min: 1,
        });
        assert!(limiter.check(99, MastersRateLimitTier::Read).is_ok());
        assert!(
            limiter.check(99, MastersRateLimitTier::Read).is_err(),
            "read bucket exhausted"
        );
        assert!(
            limiter.check(99, MastersRateLimitTier::Apply).is_ok(),
            "apply tier uses a different bucket"
        );
    }
}
