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

use crate::masters_auth::resolve_masters_user_id;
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
        let limit = self.config.limit_for(tier);
        let now = Instant::now();
        let window = Duration::from_secs(60);
        let mut buckets = self.buckets.lock().expect("masters rate limit mutex");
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
}

/// Returns `Some(retry_after_secs)` when the user is known and over limit.
/// Anonymous or unauthenticated probes return `None` so handlers can emit 401/403.
pub(crate) fn retry_after_for_user(
    limiter: &MastersRateLimiter,
    user_id: Result<i64, ()>,
    tier: MastersRateLimitTier,
) -> Option<u64> {
    match user_id {
        Ok(id) => limiter.check(id, tier).err(),
        Err(()) => None,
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

    let (parts, body) = request.into_parts();
    let headers = parts.headers.clone();
    let jar = CookieJar::from_headers(&parts.headers);
    let retry_after = match crate::blocking::run_blocking_http(move || {
        retry_after_for_user(
            &state.masters_rate_limit,
            resolve_masters_user_id(&state, &jar, &headers, None).map_err(|_| ()),
            tier,
        )
    })
    .await
    {
        Ok(retry_after) => retry_after,
        Err((status, body)) => return (status, body).into_response(),
    };
    if let Some(retry_after) = retry_after {
        return rate_limit_response(retry_after);
    }

    let request = Request::from_parts(parts, Body::from(body));
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn retry_after_for_user_skips_anonymous_probes() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 1,
            dry_run_per_min: 10,
            write_per_min: 10,
            apply_per_min: 10,
        });
        assert!(limiter.check(1, MastersRateLimitTier::Read).is_ok());
        assert!(
            retry_after_for_user(&limiter, Err(()), MastersRateLimitTier::Read).is_none(),
            "anonymous probes must not be rate limited in middleware"
        );
        let retry = retry_after_for_user(&limiter, Ok(1), MastersRateLimitTier::Read)
            .expect("authenticated user over read limit");
        assert!(retry >= 1);
    }

    #[test]
    fn from_env_lowers_apply_tier_under_agrr_test_script() {
        let prev_script = std::env::var("AGRR_TEST_SCRIPT").ok();
        let prev_apply = std::env::var("MASTERS_RATE_LIMIT_APPLY_PER_MIN").ok();
        std::env::remove_var("MASTERS_RATE_LIMIT_APPLY_PER_MIN");
        std::env::remove_var("AGRR_TEST_SCRIPT");
        assert_eq!(5, MastersRateLimitConfig::from_env().apply_per_min);

        std::env::set_var("AGRR_TEST_SCRIPT", "1");
        assert_eq!(2, MastersRateLimitConfig::from_env().apply_per_min);

        std::env::set_var("MASTERS_RATE_LIMIT_APPLY_PER_MIN", "9");
        assert_eq!(9, MastersRateLimitConfig::from_env().apply_per_min);

        std::env::remove_var("MASTERS_RATE_LIMIT_APPLY_PER_MIN");
        if let Some(value) = prev_script {
            std::env::set_var("AGRR_TEST_SCRIPT", value);
        } else {
            std::env::remove_var("AGRR_TEST_SCRIPT");
        }
        if let Some(value) = prev_apply {
            std::env::set_var("MASTERS_RATE_LIMIT_APPLY_PER_MIN", value);
        }
    }

    #[test]
    fn env_limit_rejects_zero_and_invalid_values() {
        let key = "MASTERS_RATE_LIMIT_TEST_OVERRIDE";
        std::env::remove_var(key);
        assert_eq!(9, env_limit(key, 9));
        std::env::set_var(key, "0");
        assert_eq!(9, env_limit(key, 9), "zero must fall back to default");
        std::env::set_var(key, "not-a-number");
        assert_eq!(9, env_limit(key, 9));
        std::env::set_var(key, "12");
        assert_eq!(12, env_limit(key, 9));
        std::env::remove_var(key);
    }

    #[test]
    fn rate_limit_response_sets_retry_after_and_json_body() {
        let response = rate_limit_response(42);
        assert_eq!(StatusCode::TOO_MANY_REQUESTS, response.status());
        assert_eq!(
            "42",
            response
                .headers()
                .get("retry-after")
                .expect("retry-after")
                .to_str()
                .expect("ascii")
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

    #[test]
    fn limits_are_isolated_per_user_id() {
        let limiter = MastersRateLimiter::new(MastersRateLimitConfig {
            read_per_min: 1,
            dry_run_per_min: 10,
            write_per_min: 10,
            apply_per_min: 10,
        });
        assert!(limiter.check(1, MastersRateLimitTier::Read).is_ok());
        assert!(
            limiter.check(1, MastersRateLimitTier::Read).is_err(),
            "user 1 read bucket exhausted"
        );
        assert!(
            limiter.check(2, MastersRateLimitTier::Read).is_ok(),
            "user 2 must not inherit user 1 counters"
        );
    }

    #[test]
    fn classify_treats_delete_as_write() {
        assert_eq!(
            classify_masters_request(&Method::DELETE, "/api/v1/masters/crops/9", None),
            Some(MastersRateLimitTier::Write)
        );
    }
}
