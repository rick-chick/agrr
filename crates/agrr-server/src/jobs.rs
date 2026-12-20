//! In-process job chain dispatcher (`ChainedJobRunnerJob` equivalent).
//!
//! Each [`JobChainDispatcher::enqueue_chain`] call runs its steps **sequentially** on a shared
//! Tokio runtime. **Different chains run concurrently**, so one plan's long `fetch_weather` does
//! not block another plan's optimization chain on the same dispatcher instance.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::Semaphore;
use tracing::{error, info, Instrument};

/// `true` = continue chain; `false` = abort remaining steps (plan failed or already terminal).
pub type JobFuture = Pin<Box<dyn Future<Output = bool> + Send>>;

/// Offload synchronous blocking work onto Tokio's blocking thread pool while propagating
/// the caller's current [`tracing::Span`].
pub async fn run_blocking_in_span<F, T>(f: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let span = tracing::Span::current();
    tokio::task::spawn_blocking(move || span.in_scope(f)).await
}

pub struct JobStep {
    pub name: &'static str,
    pub run: Arc<dyn Fn() -> JobFuture + Send + Sync>,
}

impl JobStep {
    /// Step whose body performs synchronous blocking work (SQLite, GCS, agrr daemon).
    /// Runs on Tokio's blocking thread pool with the active `tracing::Span` propagated so
    /// shared `agrr-job-worker` async workers are never starved.
    pub fn blocking(name: &'static str, f: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        let f = Arc::new(f);
        Self {
            name,
            run: Arc::new(move || {
                let f = Arc::clone(&f);
                Box::pin(async move {
                    match run_blocking_in_span(move || f()).await {
                        Ok(continue_chain) => continue_chain,
                        Err(err) => {
                            error!(step = name, error = %err, "job chain blocking step failed");
                            false
                        }
                    }
                })
            }),
        }
    }

    /// Blocking step executed after an async delay (e.g., debounce or staggered weather fetch).
    pub fn blocking_after_delay(
        name: &'static str,
        delay: std::time::Duration,
        f: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        let f = Arc::new(f);
        Self {
            name,
            run: Arc::new(move || {
                let f = Arc::clone(&f);
                Box::pin(async move {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    match run_blocking_in_span(move || f()).await {
                        Ok(continue_chain) => continue_chain,
                        Err(err) => {
                            error!(step = name, error = %err, "job chain blocking step failed");
                            false
                        }
                    }
                })
            }),
        }
    }
}

/// Process-wide dedicated Tokio runtime shared across all [`JobChainDispatcher`] instances.
///
/// Kept separate from the main HTTP runtime so synchronous work in job steps does not starve
/// HTTP workers, while avoiding spawning a separate runtime + parked thread per dispatcher.
pub fn shared_job_runtime_handle() -> Handle {
    static SHARED_JOB_RUNTIME: OnceLock<Runtime> = OnceLock::new();
    SHARED_JOB_RUNTIME
        .get_or_init(|| {
            let worker_threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .max(2);
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(worker_threads)
                .max_blocking_threads(crate::blocking::MAX_BLOCKING_THREADS)
                .thread_name("agrr-job-worker")
                .enable_all()
                .build()
                .expect("shared job chain runtime")
        })
        .handle()
        .clone()
}

pub struct JobChainDispatcher {
    handle: Handle,
    /// When set, limits how many chains may run their steps concurrently on this dispatcher.
    chain_semaphore: Option<Arc<Semaphore>>,
}

impl JobChainDispatcher {
    pub fn new() -> Self {
        Self::with_max_concurrent_chains(None)
    }

    pub fn with_max_concurrent_chains(max_concurrent_chains: Option<usize>) -> Self {
        Self::with_handle(shared_job_runtime_handle(), max_concurrent_chains)
    }

    pub fn with_handle(handle: Handle, max_concurrent_chains: Option<usize>) -> Self {
        let chain_semaphore = max_concurrent_chains.map(|n| Arc::new(Semaphore::new(n)));
        Self {
            handle,
            chain_semaphore,
        }
    }

    pub fn enqueue_chain(&self, steps: Vec<JobStep>) {
        self.enqueue_chain_in_span(steps, tracing::Span::current());
    }

    pub fn enqueue_chain_in_span(&self, steps: Vec<JobStep>, parent_span: tracing::Span) {
        self.enqueue_chain_in_span_with_hold(steps, parent_span, ());
    }

    /// Like [`Self::enqueue_chain_in_span`], but keeps `hold` alive until all steps finish.
    pub fn enqueue_chain_in_span_with_hold<H: Send + 'static>(
        &self,
        steps: Vec<JobStep>,
        parent_span: tracing::Span,
        hold: H,
    ) {
        let handle = self.handle.clone();
        let chain_semaphore = self.chain_semaphore.clone();
        handle.spawn(
            async move {
                let _hold = hold;
                let _permit = match chain_semaphore {
                    Some(sem) => Some(
                        sem.acquire_owned()
                            .await
                            .expect("job chain concurrency semaphore closed"),
                    ),
                    None => None,
                };
                for step in steps {
                    info!(step = step.name, "job chain step start");
                    let continue_chain = (step.run)().await;
                    info!(
                        step = step.name,
                        continue = continue_chain,
                        "job chain step done"
                    );
                    if !continue_chain {
                        break;
                    }
                }
            }
            .instrument(parent_span),
        );
    }
}

impl Default for JobChainDispatcher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    fn sleep_step(name: &'static str, millis: u64) -> JobStep {
        JobStep {
            name,
            run: Arc::new(move || {
                Box::pin(async move {
                    tokio::time::sleep(Duration::from_millis(millis)).await;
                    true
                })
            }),
        }
    }

    fn flag_step(name: &'static str, flag: Arc<AtomicBool>) -> JobStep {
        let flag_in = flag.clone();
        JobStep {
            name,
            run: Arc::new(move || {
                let flag = flag_in.clone();
                Box::pin(async move {
                    flag.store(true, Ordering::SeqCst);
                    true
                })
            }),
        }
    }

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Two [`JobChainDispatcher`] instances do not share a queue (farm weather vs plan optimization).
    #[test]
    fn separate_dispatcher_instances_do_not_block_each_other() {
        let weather_dispatcher = JobChainDispatcher::new();
        let optimization_dispatcher = JobChainDispatcher::new();
        let optimization_ran = Arc::new(AtomicBool::new(false));

        weather_dispatcher.enqueue_chain(vec![sleep_step("scheduler_fetch_weather", 500)]);
        optimization_dispatcher.enqueue_chain(vec![flag_step(
            "fetch_weather_data",
            optimization_ran.clone(),
        )]);

        assert!(
            wait_until(Duration::from_millis(200), || {
                optimization_ran.load(Ordering::SeqCst)
            }),
            "optimization dispatcher must run while weather dispatcher is busy"
        );
    }

    /// Separate `enqueue_chain` calls on the same dispatcher run concurrently.
    #[test]
    fn parallel_chains_do_not_block_each_other() {
        let dispatcher = JobChainDispatcher::new();
        let slow_chain_done = Arc::new(AtomicBool::new(false));
        let fast_chain_done = Arc::new(AtomicBool::new(false));

        dispatcher.enqueue_chain(vec![
            sleep_step("slow_plan_fetch", 250),
            flag_step("slow_plan_done", slow_chain_done.clone()),
        ]);
        dispatcher.enqueue_chain(vec![flag_step("fast_plan_fetch", fast_chain_done.clone())]);

        assert!(
            wait_until(Duration::from_millis(200), || fast_chain_done
                .load(Ordering::SeqCst)),
            "fast chain should finish while slow chain is still on its first step"
        );
        assert!(
            !slow_chain_done.load(Ordering::SeqCst),
            "slow chain must not have reached its second step yet"
        );
        assert!(
            wait_until(Duration::from_secs(2), || slow_chain_done
                .load(Ordering::SeqCst)),
            "slow chain should eventually complete"
        );
    }

    /// When `max_concurrent_chains` is 1, a second chain waits for the first to finish.
    #[test]
    fn max_concurrent_chains_limits_parallel_execution() {
        let dispatcher = JobChainDispatcher::with_max_concurrent_chains(Some(1));
        let second_started = Arc::new(AtomicBool::new(false));

        dispatcher.enqueue_chain(vec![sleep_step("blocking_first_chain", 300)]);
        dispatcher.enqueue_chain(vec![JobStep {
            name: "second_chain_start",
            run: Arc::new({
                let second_started = second_started.clone();
                move || {
                    let second_started = second_started.clone();
                    Box::pin(async move {
                        second_started.store(true, Ordering::SeqCst);
                        true
                    })
                }
            }),
        }]);

        assert!(
            !wait_until(Duration::from_millis(150), || {
                second_started.load(Ordering::SeqCst)
            }),
            "second chain should wait for first chain to release the semaphore"
        );
        assert!(
            wait_until(Duration::from_secs(2), || second_started
                .load(Ordering::SeqCst)),
            "second chain should run after first chain completes"
        );
    }

    /// `hold` passed to [`JobChainDispatcher::enqueue_chain_in_span_with_hold`] stays alive until all steps finish.
    #[test]
    fn enqueue_chain_in_span_with_hold_keeps_hold_until_chain_finishes() {
        let dispatcher = JobChainDispatcher::new();
        let hold_alive = Arc::new(AtomicBool::new(true));
        let hold = HoldProbe {
            alive: hold_alive.clone(),
        };

        dispatcher.enqueue_chain_in_span_with_hold(
            vec![sleep_step("slow_hold_step", 200)],
            tracing::Span::current(),
            hold,
        );

        assert!(
            hold_alive.load(Ordering::SeqCst),
            "hold must stay alive while chain steps are running"
        );
        assert!(
            !wait_until(Duration::from_millis(50), || !hold_alive
                .load(Ordering::SeqCst)),
            "hold must not drop before chain steps finish"
        );
        assert!(
            wait_until(Duration::from_secs(2), || !hold_alive
                .load(Ordering::SeqCst)),
            "hold must drop after all chain steps complete"
        );
    }

    struct HoldProbe {
        alive: Arc<AtomicBool>,
    }

    impl Drop for HoldProbe {
        fn drop(&mut self) {
            self.alive.store(false, Ordering::SeqCst);
        }
    }

    /// Steps enqueued in one `enqueue_chain` call run sequentially.
    #[test]
    fn blocking_first_step_delays_second_step() {
        let dispatcher = JobChainDispatcher::new();
        let second_ran = Arc::new(AtomicBool::new(false));

        dispatcher.enqueue_chain(vec![
            sleep_step("blocking_first", 300),
            flag_step("blocked_second", second_ran.clone()),
        ]);

        assert!(
            !wait_until(Duration::from_millis(100), || second_ran
                .load(Ordering::SeqCst)),
            "second step should not run while first is still sleeping"
        );
        assert!(
            wait_until(Duration::from_secs(2), || second_ran.load(Ordering::SeqCst)),
            "second step should eventually run after first completes"
        );
    }

    /// Multiple dispatchers created via default constructors share a single job Tokio runtime.
    #[test]
    fn dispatchers_created_via_default_share_single_runtime_handle() {
        use std::sync::Mutex;

        let weather = JobChainDispatcher::new();
        let optimization = JobChainDispatcher::with_max_concurrent_chains(Some(2));
        let regen = JobChainDispatcher::new();

        let ids: Arc<Mutex<Vec<tokio::runtime::Id>>> = Arc::new(Mutex::new(Vec::new()));
        for dispatcher in [&weather, &optimization, &regen] {
            let ids_in = Arc::clone(&ids);
            dispatcher.enqueue_chain(vec![JobStep {
                name: "record_runtime_id",
                run: Arc::new(move || {
                    let ids_in = Arc::clone(&ids_in);
                    Box::pin(async move {
                        let id = tokio::runtime::Handle::current().id();
                        ids_in.lock().expect("lock").push(id);
                        true
                    })
                }),
            }]);
        }

        assert!(
            wait_until(Duration::from_secs(2), || ids.lock().expect("lock").len()
                == 3),
            "all 3 dispatchers should execute their step"
        );
        let recorded = ids.lock().expect("lock");
        assert_eq!(
            recorded[0], recorded[1],
            "weather and optimization dispatchers must share one job runtime"
        );
        assert_eq!(
            recorded[1], recorded[2],
            "optimization and regen dispatchers must share one job runtime"
        );
    }

    #[tokio::test]
    async fn dropping_dispatcher_inside_tokio_runtime_does_not_panic() {
        let dispatcher = JobChainDispatcher::new();
        let ran = Arc::new(AtomicBool::new(false));
        dispatcher.enqueue_chain(vec![flag_step("async_drop_probe", Arc::clone(&ran))]);
        assert!(
            wait_until(Duration::from_secs(2), || ran.load(Ordering::SeqCst)),
            "step should complete"
        );
        drop(dispatcher);
    }

    #[test]
    fn with_handle_uses_supplied_runtime_handle() {
        use std::sync::Mutex;

        let dedicated = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("dedicated runtime");
        let expected_id = dedicated.handle().id();
        let dispatcher = JobChainDispatcher::with_handle(dedicated.handle().clone(), Some(1));

        let observed: Arc<Mutex<Option<tokio::runtime::Id>>> = Arc::new(Mutex::new(None));
        let observed_in = Arc::clone(&observed);
        dispatcher.enqueue_chain(vec![JobStep {
            name: "check_handle_id",
            run: Arc::new(move || {
                let observed_in = Arc::clone(&observed_in);
                Box::pin(async move {
                    *observed_in.lock().expect("lock") =
                        Some(tokio::runtime::Handle::current().id());
                    true
                })
            }),
        }]);

        assert!(
            wait_until(Duration::from_secs(2), || observed
                .lock()
                .expect("lock")
                .is_some()),
            "step must run on supplied handle"
        );
        assert_eq!(Some(expected_id), *observed.lock().expect("lock"));
    }

    #[test]
    fn blocking_steps_on_two_worker_runtime_do_not_starve_other_dispatcher() {
        use std::sync::atomic::AtomicUsize;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("2-worker runtime");
        let weather = JobChainDispatcher::with_handle(rt.handle().clone(), None);
        let optimization = JobChainDispatcher::with_handle(rt.handle().clone(), Some(5));

        let started = Arc::new(AtomicUsize::new(0));
        for _ in 0..2 {
            let started_in = Arc::clone(&started);
            weather.enqueue_chain(vec![JobStep::blocking("slow_sync_weather", move || {
                started_in.fetch_add(1, Ordering::AcqRel);
                thread::sleep(Duration::from_millis(300));
                true
            })]);
        }

        assert!(
            wait_until(Duration::from_secs(1), || started.load(Ordering::Acquire)
                == 2),
            "both slow weather chains must start"
        );

        let opt_done = Arc::new(AtomicBool::new(false));
        let opt_done_in = Arc::clone(&opt_done);
        let opt_start = Instant::now();
        optimization.enqueue_chain(vec![JobStep::blocking("fast_opt", move || {
            opt_done_in.store(true, Ordering::Release);
            true
        })]);

        assert!(
            wait_until(Duration::from_millis(120), || opt_done
                .load(Ordering::Acquire)),
            "optimization dispatcher was starved by 2 blocking weather chains (elapsed: {:?})",
            opt_start.elapsed()
        );
    }

    #[test]
    fn blocking_steps_on_two_worker_runtime_support_five_concurrent_chains() {
        use std::sync::atomic::AtomicUsize;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("2-worker runtime");
        let optimization = JobChainDispatcher::with_handle(rt.handle().clone(), Some(5));

        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let completed = Arc::new(AtomicUsize::new(0));

        for _ in 0..5 {
            let active_in = Arc::clone(&active);
            let peak_in = Arc::clone(&peak);
            let completed_in = Arc::clone(&completed);
            optimization.enqueue_chain(vec![JobStep::blocking("sync_opt_chain", move || {
                let now = active_in.fetch_add(1, Ordering::AcqRel) + 1;
                peak_in.fetch_max(now, Ordering::AcqRel);
                thread::sleep(Duration::from_millis(150));
                active_in.fetch_sub(1, Ordering::AcqRel);
                completed_in.fetch_add(1, Ordering::AcqRel);
                true
            })]);
        }

        assert!(
            wait_until(Duration::from_secs(2), || completed.load(Ordering::Acquire)
                == 5),
            "all 5 chains must finish"
        );
        assert_eq!(
            5,
            peak.load(Ordering::Acquire),
            "all 5 blocking chains should run concurrently even on a 2-worker Tokio runtime"
        );
    }

    #[test]
    fn blocking_after_delay_waits_before_running_body() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        let dispatcher = JobChainDispatcher::with_handle(rt.handle().clone(), Some(1));
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in = Arc::clone(&ran);
        let start = Instant::now();
        dispatcher.enqueue_chain(vec![JobStep::blocking_after_delay(
            "delayed_weather_fetch",
            Duration::from_millis(150),
            move || {
                ran_in.store(true, Ordering::SeqCst);
                true
            },
        )]);

        assert!(
            !wait_until(Duration::from_millis(80), || ran.load(Ordering::SeqCst)),
            "blocking body must not run before delay elapses"
        );
        assert!(
            wait_until(Duration::from_secs(2), || ran.load(Ordering::SeqCst)),
            "blocking body must run after delay"
        );
        assert!(
            start.elapsed() >= Duration::from_millis(120),
            "elapsed {:?} should reflect configured delay",
            start.elapsed()
        );
    }

    #[test]
    fn blocking_after_delay_zero_skips_sleep_and_runs_immediately() {
        let dispatcher = JobChainDispatcher::new();
        let ran = Arc::new(AtomicBool::new(false));
        let ran_in = Arc::clone(&ran);
        let start = Instant::now();
        dispatcher.enqueue_chain(vec![JobStep::blocking_after_delay(
            "immediate_weather_block",
            Duration::ZERO,
            move || {
                ran_in.store(true, Ordering::SeqCst);
                true
            },
        )]);

        assert!(
            wait_until(Duration::from_secs(1), || ran.load(Ordering::SeqCst)),
            "zero delay must still run the blocking body"
        );
        assert!(
            start.elapsed() < Duration::from_millis(80),
            "zero delay must not sleep, took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn blocking_after_delay_panic_aborts_remaining_steps_safely() {
        let dispatcher = JobChainDispatcher::new();
        let second_ran = Arc::new(AtomicBool::new(false));
        let hold_alive = Arc::new(AtomicBool::new(true));
        let hold = HoldProbe {
            alive: Arc::clone(&hold_alive),
        };

        dispatcher.enqueue_chain_in_span_with_hold(
            vec![
                JobStep::blocking_after_delay(
                    "panicking_delayed_step",
                    Duration::from_millis(10),
                    || panic!("intentional delayed panic"),
                ),
                flag_step("should_not_run", Arc::clone(&second_ran)),
            ],
            tracing::Span::current(),
            hold,
        );

        assert!(
            wait_until(Duration::from_secs(2), || !hold_alive.load(Ordering::SeqCst)),
            "chain must finish and release hold even after a delayed blocking step panic"
        );
        assert!(
            !second_ran.load(Ordering::SeqCst),
            "subsequent step must not run after panicking delayed step"
        );
    }

    #[test]
    fn blocking_step_panic_aborts_remaining_steps_safely() {
        let dispatcher = JobChainDispatcher::new();
        let second_ran = Arc::new(AtomicBool::new(false));
        let hold_alive = Arc::new(AtomicBool::new(true));
        let hold = HoldProbe {
            alive: Arc::clone(&hold_alive),
        };

        dispatcher.enqueue_chain_in_span_with_hold(
            vec![
                JobStep::blocking("panicking_step", || panic!("intentional test panic")),
                flag_step("should_not_run", Arc::clone(&second_ran)),
            ],
            tracing::Span::current(),
            hold,
        );

        assert!(
            wait_until(Duration::from_secs(2), || !hold_alive
                .load(Ordering::SeqCst)),
            "chain must finish and release hold even after a blocking step panic"
        );
        assert!(
            !second_ran.load(Ordering::SeqCst),
            "subsequent step must not run after panicking step"
        );
    }
}
