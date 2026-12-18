//! HTTP API routes (BC slices) not yet owned by feature modules.

use crate::daemon_wakeup::api_v1_daemon_wakeup;
use crate::scheduler_weather_update::trigger_scheduler_weather_update;
use crate::state::AppState;
use agrr_adapters_agrr::{use_agrr_daemon_enabled, AgrrDaemonClient};
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

pub fn api_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/health", get(api_v1_health))
        .route("/api/v1/ready", get(api_v1_ready))
        .route("/api/v1/daemon/wakeup", get(api_v1_daemon_wakeup))
        .route(
            "/api/v1/internal/jobs/trigger_weather_update",
            post(trigger_weather_update),
        )
}

async fn api_v1_health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let timestamp = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| OffsetDateTime::now_utc().to_string());
    let environment = std::env::var("RAILS_ENV")
        .or_else(|_| std::env::var("AGRR_ENV"))
        .unwrap_or_else(|_| "production".into());
    let captcha_configured = state.captcha_verifier.is_configured();
    let mut warnings = Vec::new();
    if !captcha_configured {
        warnings.push("TURNSTILE_SECRET_KEY is unset; contact messages are rejected");
    }
    Json(serde_json::json!({
        "status": "ok",
        "database": "sqlite3",
        "storage": "connected",
        "timestamp": timestamp,
        "environment": environment,
        "version": "1.0.0",
        "captcha_configured": captcha_configured,
        "warnings": warnings,
    }))
}

/// Readiness probe: when `USE_AGRR_DAEMON=true`, requires agrr daemon socket accept.
async fn api_v1_ready() -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        if use_agrr_daemon_enabled() {
            let client = AgrrDaemonClient::from_env();
            if !client.daemon_running() {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({
                        "status": "daemon_unavailable",
                        "daemon": { "ready": false }
                    })),
                )
                    .into_response();
            }
        }

        (
            StatusCode::OK,
            Json(serde_json::json!({
                "status": "ok",
                "daemon": { "ready": true }
            })),
        )
            .into_response()
    })
    .await
    {
        Ok(value) => axum::response::IntoResponse::into_response(value),
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

fn extract_scheduler_token(headers: &HeaderMap) -> Option<String> {
    if let Some(token) = headers
        .get("X-Scheduler-Token")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
    {
        return Some(token);
    }
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string)
}

async fn trigger_weather_update(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        if state.scheduler_auth_token.is_empty() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({"errors": ["Authentication not configured"]})),
            )
                .into_response();
        }

        let Some(provided_token) = extract_scheduler_token(&headers) else {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"errors": ["Missing authentication token"]})),
            )
                .into_response();
        };

        if provided_token != state.scheduler_auth_token.as_str() {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({"errors": ["Invalid authentication token"]})),
            )
                .into_response();
        }

        trigger_scheduler_weather_update(&state)
    })
    .await
    {
        Ok(value) => axum::response::IntoResponse::into_response(value),
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn extract_scheduler_token_prefers_x_scheduler_token_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "X-Scheduler-Token",
            HeaderValue::from_static("header-token"),
        );
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer bearer-token"),
        );
        assert_eq!(
            Some("header-token".to_string()),
            extract_scheduler_token(&headers)
        );
    }

    #[test]
    fn extract_scheduler_token_accepts_bearer_authorization() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer bearer-token"),
        );
        assert_eq!(
            Some("bearer-token".to_string()),
            extract_scheduler_token(&headers)
        );
    }

    #[test]
    fn extract_scheduler_token_rejects_query_only_auth() {
        assert_eq!(None, extract_scheduler_token(&HeaderMap::new()));
    }
}
