//! Offload one synchronous HTTP use-case onto Tokio's blocking pool.
//!
//! Domain interactors stay synchronous. Call this once per use case so
//! `thread_local` SQLite transactions stay on a single blocking thread.

use crate::api_error::single_failure;
use crate::jobs::run_blocking_in_span;
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;

/// Cap for each runtime's blocking pool.
///
/// Covers the SQLite read pool (8) and optimization chain concurrency (5)
/// without Tokio's default of 512 threads on a 2Gi instance.
pub const MAX_BLOCKING_THREADS: usize = 16;

pub type BlockingHttpError = (StatusCode, Json<Value>);

pub fn blocking_http_failure() -> BlockingHttpError {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(single_failure("internal server error")),
    )
}

pub fn build_multi_thread_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .max_blocking_threads(MAX_BLOCKING_THREADS)
        .build()
}

/// Runs `f` on the blocking pool and maps a panic to HTTP 500.
pub async fn run_blocking_http<F, T>(f: F) -> Result<T, BlockingHttpError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    run_blocking_in_span(f).await.map_err(|err| {
        tracing::error!(error = %err, "http blocking task panicked");
        blocking_http_failure()
    })
}

pub async fn run_blocking_http_result<F, T>(f: F) -> Result<T, BlockingHttpError>
where
    F: FnOnce() -> Result<T, BlockingHttpError> + Send + 'static,
    T: Send + 'static,
{
    match run_blocking_http(f).await {
        Ok(result) => result,
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    async fn probe_while_two_workers_run(
        spawn_sleeper: impl Fn(Arc<AtomicUsize>) -> tokio::task::JoinHandle<()>,
    ) -> Duration {
        let entered = Arc::new(AtomicUsize::new(0));
        let first = spawn_sleeper(Arc::clone(&entered));
        let second = spawn_sleeper(Arc::clone(&entered));
        let handle = tokio::runtime::Handle::current();
        let entered_obs = Arc::clone(&entered);
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(2);
            while entered_obs.load(Ordering::Acquire) < 2 && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                2,
                entered_obs.load(Ordering::Acquire),
                "both blocking bodies must start"
            );
            let (probe_tx, probe_rx) = std::sync::mpsc::channel();
            let probe_start = Instant::now();
            handle.spawn(async move {
                let _ = probe_tx.send(probe_start.elapsed());
            });
            let elapsed = probe_rx
                .recv_timeout(Duration::from_secs(2))
                .expect("probe task should be polled");
            let _ = tx.send(elapsed);
        });
        tokio::task::yield_now().await;
        let elapsed = rx.await.expect("probe thread result");
        let _ = first.await;
        let _ = second.await;
        elapsed
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn run_blocking_http_does_not_stall_worker_probe() {
        let elapsed = probe_while_two_workers_run(|entered| {
            tokio::spawn(async move {
                let _ = run_blocking_http(move || {
                    entered.fetch_add(1, Ordering::AcqRel);
                    std::thread::sleep(Duration::from_millis(200));
                })
                .await;
            })
        })
        .await;
        assert!(
            elapsed < Duration::from_millis(50),
            "worker probe stalled for {elapsed:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn worker_thread_sleep_stalls_probe() {
        let elapsed = probe_while_two_workers_run(|entered| {
            tokio::spawn(async move {
                entered.fetch_add(1, Ordering::AcqRel);
                std::thread::sleep(Duration::from_millis(200));
            })
        })
        .await;
        assert!(
            elapsed >= Duration::from_millis(150),
            "expected worker starvation, probe returned in {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn panic_inside_run_blocking_http_is_internal_error() {
        let error = run_blocking_http(|| -> () { panic!("intentional blocking panic") })
            .await
            .expect_err("panic must become a result");
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, error.0);
        assert_eq!(error.1 .0["errors"][0], "internal server error");
    }

    #[tokio::test]
    async fn run_blocking_http_enters_current_span() {
        let _ = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_test_writer()
            .try_init();
        let span = tracing::info_span!("http_request");
        let expected = span.id();
        assert!(expected.is_some(), "span must be enabled");
        let _entered = span.enter();
        let seen = run_blocking_http(|| tracing::Span::current().id())
            .await
            .expect("blocking result");
        assert_eq!(expected, seen);
    }

    #[tokio::test]
    async fn run_blocking_http_result_unwraps_success() {
        let value = run_blocking_http_result(|| Ok::<_, BlockingHttpError>("ok".to_string()))
            .await
            .expect("inner ok");
        assert_eq!(value, "ok");
    }

    #[tokio::test]
    async fn run_blocking_http_result_propagates_business_error() {
        let business = (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"errors": ["invalid"]})),
        );
        let error = run_blocking_http_result(|| Err::<(), _>(business))
            .await
            .expect_err("business failure must not become 500");
        assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, error.0);
        assert_eq!(error.1 .0["errors"][0], "invalid");
    }

    #[tokio::test]
    async fn run_blocking_http_result_maps_panic_to_internal_error() {
        let error = run_blocking_http_result(|| -> Result<(), BlockingHttpError> {
            panic!("intentional nested panic");
        })
        .await
        .expect_err("panic must become internal error");
        assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, error.0);
        assert_eq!(error.1 .0["errors"][0], "internal server error");
    }

    /// Acceptance: HTTP and job runtimes share one blocking-pool cap (server-optimization doc §9.6).
    #[test]
    fn http_and_job_runtimes_use_shared_max_blocking_threads() {
        let jobs_src = include_str!("jobs.rs");
        assert!(
            jobs_src.contains(".max_blocking_threads(crate::blocking::MAX_BLOCKING_THREADS)"),
            "job runtime must cap blocking threads via MAX_BLOCKING_THREADS"
        );
        let main_src = include_str!("main.rs");
        assert!(
            main_src.contains("agrr_server::blocking::build_multi_thread_runtime"),
            "HTTP binary must build runtime via build_multi_thread_runtime"
        );
        assert_eq!(16, MAX_BLOCKING_THREADS, "documented cap for 2Gi instances");
    }
}
