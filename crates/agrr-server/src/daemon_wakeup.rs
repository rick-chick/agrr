//! `GET /api/v1/daemon/wakeup` — keep CPU allocated until agrr daemon socket accepts connections.
//!
//! Single in-flight waiter; additional callers receive the same snapshot as `/api/v1/ready`.

use crate::blocking::BlockingHttpError;
use agrr_adapters_agrr::{use_agrr_daemon_enabled, AgrrDaemonClient};
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
static WAKEUP_WAIT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WakeupConfig {
    pub poll_interval: Duration,
    pub max_wait: Duration,
}

impl WakeupConfig {
    pub fn from_env() -> Self {
        let max_wait_ms = std::env::var("AGRR_DAEMON_WAKEUP_MAX_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20_000);
        let poll_ms = std::env::var("AGRR_DAEMON_WAKEUP_POLL_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(100);
        Self {
            poll_interval: Duration::from_millis(poll_ms),
            max_wait: Duration::from_millis(max_wait_ms),
        }
    }
}

fn daemon_ready_body(ready: bool) -> Value {
    json!({
        "status": if ready { "ok" } else { "daemon_unavailable" },
        "daemon": { "ready": ready }
    })
}

pub(crate) fn readiness_response(ready: bool) -> (StatusCode, Json<Value>) {
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(daemon_ready_body(ready)))
}

struct WakeupWaitGuard;

impl WakeupWaitGuard {
    fn try_acquire() -> Option<Self> {
        if WAKEUP_WAIT_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            Some(Self)
        } else {
            None
        }
    }
}

impl Drop for WakeupWaitGuard {
    fn drop(&mut self) {
        WAKEUP_WAIT_IN_PROGRESS.store(false, Ordering::Release);
    }
}

async fn daemon_running() -> Result<bool, BlockingHttpError> {
    crate::blocking::run_blocking_http(|| AgrrDaemonClient::from_env().daemon_running()).await
}

fn blocking_failure(err: BlockingHttpError) -> axum::response::Response {
    err.into_response()
}

/// Poll until daemon accepts connections or `max_wait` elapses (tokio sleep only).
pub(crate) async fn wait_for_daemon_socket<F, Fut>(
    config: WakeupConfig,
    mut is_running: F,
) -> Result<bool, BlockingHttpError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<bool, BlockingHttpError>>,
{
    if is_running().await? {
        return Ok(true);
    }
    let deadline = Instant::now() + config.max_wait;
    while Instant::now() < deadline {
        tokio::time::sleep(config.poll_interval).await;
        if is_running().await? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub async fn api_v1_daemon_wakeup() -> axum::response::Response {
    if !use_agrr_daemon_enabled() {
        return readiness_response(true).into_response();
    }

    let running = match daemon_running().await {
        Ok(running) => running,
        Err(err) => return blocking_failure(err),
    };
    if running {
        return readiness_response(true).into_response();
    }

    if WAKEUP_WAIT_IN_PROGRESS.load(Ordering::Acquire) {
        return match daemon_running().await {
            Ok(running) => readiness_response(running).into_response(),
            Err(err) => blocking_failure(err),
        };
    }

    let Some(_wait_guard) = WakeupWaitGuard::try_acquire() else {
        return match daemon_running().await {
            Ok(running) => readiness_response(running).into_response(),
            Err(err) => blocking_failure(err),
        };
    };

    let running = match daemon_running().await {
        Ok(running) => running,
        Err(err) => return blocking_failure(err),
    };
    if running {
        return readiness_response(true).into_response();
    }

    let config = WakeupConfig::from_env();
    let ready = match wait_for_daemon_socket(config, || daemon_running()).await {
        Ok(ready) => ready,
        Err(err) => return blocking_failure(err),
    };
    readiness_response(ready).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn wait_for_daemon_socket_returns_true_when_already_running() {
        let config = WakeupConfig {
            poll_interval: Duration::from_millis(10),
            max_wait: Duration::from_millis(50),
        };
        let mut calls = 0u32;
        assert!(wait_for_daemon_socket(config, || {
            calls += 1;
            std::future::ready(Ok(true))
        })
        .await
        .expect("probe"));
        assert_eq!(1, calls);
    }

    #[tokio::test]
    async fn wait_for_daemon_socket_times_out() {
        let config = WakeupConfig {
            poll_interval: Duration::from_millis(5),
            max_wait: Duration::from_millis(25),
        };
        assert!(
            !wait_for_daemon_socket(config, || std::future::ready(Ok(false)))
                .await
                .expect("probe")
        );
    }

    #[tokio::test]
    async fn wait_for_daemon_socket_eventually_succeeds() {
        let config = WakeupConfig {
            poll_interval: Duration::from_millis(5),
            max_wait: Duration::from_millis(200),
        };
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c = counter.clone();
        assert!(wait_for_daemon_socket(config, move || {
            let n = c.fetch_add(1, Ordering::AcqRel);
            std::future::ready(Ok(n >= 2))
        })
        .await
        .expect("probe"));
    }

    #[test]
    fn readiness_response_maps_ready_to_200_and_not_ready_to_503() {
        let (ok_status, ok_json) = readiness_response(true);
        assert_eq!(StatusCode::OK, ok_status);
        assert_eq!(true, ok_json.0["daemon"]["ready"].as_bool().unwrap());

        let (fail_status, fail_json) = readiness_response(false);
        assert_eq!(StatusCode::SERVICE_UNAVAILABLE, fail_status);
        assert_eq!(false, fail_json.0["daemon"]["ready"].as_bool().unwrap());
    }

    #[tokio::test]
    async fn second_wakeup_while_first_waits_returns_snapshot_without_waiting() {
        WAKEUP_WAIT_IN_PROGRESS.store(false, Ordering::Release);

        let guard = WakeupWaitGuard::try_acquire().expect("first acquire");
        assert!(WakeupWaitGuard::try_acquire().is_none());

        let start = Instant::now();
        let ready = daemon_running().await.expect("probe");
        let _ = readiness_response(ready);
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_millis(50),
            "snapshot path should not sleep, took {elapsed:?}"
        );
        drop(guard);
    }

    #[tokio::test]
    async fn wait_for_daemon_socket_propagates_blocking_probe_error() {
        let config = WakeupConfig {
            poll_interval: Duration::from_millis(5),
            max_wait: Duration::from_millis(50),
        };
        let err = wait_for_daemon_socket(config, || {
            std::future::ready(Err(crate::blocking::blocking_http_failure()))
        })
            .await
            .expect_err("probe failure must not be treated as daemon unavailable");
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, err.0);
        assert_eq!(err.1 .0["errors"][0], "internal server error");
    }

    #[test]
    fn wakeup_config_from_env_defaults_overrides_and_invalid_fallback() {
        std::env::remove_var("AGRR_DAEMON_WAKEUP_MAX_MS");
        std::env::remove_var("AGRR_DAEMON_WAKEUP_POLL_MS");
        let defaults = WakeupConfig::from_env();
        assert_eq!(Duration::from_millis(20_000), defaults.max_wait);
        assert_eq!(Duration::from_millis(100), defaults.poll_interval);

        std::env::set_var("AGRR_DAEMON_WAKEUP_MAX_MS", "5000");
        std::env::set_var("AGRR_DAEMON_WAKEUP_POLL_MS", "250");
        let overrides = WakeupConfig::from_env();
        assert_eq!(Duration::from_millis(5_000), overrides.max_wait);
        assert_eq!(Duration::from_millis(250), overrides.poll_interval);

        std::env::set_var("AGRR_DAEMON_WAKEUP_MAX_MS", "nope");
        std::env::set_var("AGRR_DAEMON_WAKEUP_POLL_MS", "also-bad");
        let fallback = WakeupConfig::from_env();
        assert_eq!(Duration::from_millis(20_000), fallback.max_wait);
        assert_eq!(Duration::from_millis(100), fallback.poll_interval);

        std::env::remove_var("AGRR_DAEMON_WAKEUP_MAX_MS");
        std::env::remove_var("AGRR_DAEMON_WAKEUP_POLL_MS");
    }
}
