//! Private/public plan optimization job chains (in-process) + Cable progress broadcast.
//!
//! Ruby: `PrivatePlanOptimizationJobChainBuilder` + job classes.
//!
//! Chains run on [`AppState::optimization_chain_dispatcher`], separate from
//! [`AppState::weather_fetch_job_dispatcher`] (farm / scheduler weather jobs), so long
//! farm/scheduler weather fetches cannot stall plan optimization. Different plans on the
//! optimization dispatcher run **concurrently** (steps within one plan stay sequential).
//!
//! Step bodies and phase guards live in [`crate::optimization_chain_run`] and
//! [`crate::optimization_chain_phase`].

use crate::jobs::JobStep;
use crate::optimization_chain_phase::run_guarded_optimization_step;
use agrr_domain::cultivation_plan::policies::optimization_chain_orchestration_progress_policy::OptimizationChainOrchestrationStep;
use crate::optimization_chain_run::{
    new_bootstrap_slot, plan_exists_in_db, run_bootstrap_step, run_fetch_weather_step,
    run_optimization_step, run_plan_finalize_step, run_weather_prediction_step, BootstrapData,
};
use crate::state::AppState;
use std::sync::Arc;
use tracing::{error, info};

/// Schedule bootstrap → weather → prediction → optimization → finalize.
///
/// HTTP handlers return after this call; GCS `load_chain_context` and `StartOptimizing` run
/// inside the async `bootstrap` step.
///
/// Returns `true` when the chain was enqueued; `false` when the plan row is missing.
pub fn enqueue_private_plan_optimization_chain(plan_id: i64, channel: &str, state: &AppState) -> bool {
    let channel = channel.to_string();
    let hub = state.cable_hub.clone();
    let pool = state.sqlite.clone();
    let dispatcher = state.optimization_chain_dispatcher.clone();
    let state_clone = state.clone();

    if !plan_exists_in_db(&pool, plan_id) {
        error!(plan_id, "optimization chain: plan not found");
        return false;
    }

    let Some(chain_guard) = state.plan_optimization_chain_locks.try_acquire(plan_id) else {
        info!(plan_id, "optimization chain: already running for plan");
        return false;
    };

    let bootstrap_slot = new_bootstrap_slot();
    let mut steps: Vec<JobStep> = vec![];

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "bootstrap",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move { run_bootstrap_step(&state, plan_id, &channel, &slot).await })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "fetch_weather_data",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move {
                    let Some(BootstrapData {
                        ctx,
                        start_date,
                        end_date,
                    }) = bootstrap_data(&slot)
                    else {
                        return false;
                    };
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "fetch_weather_data",
                        Some("fetching_weather"),
                        None,
                        || run_fetch_weather_step(&state, plan_id, &channel, &ctx, start_date, end_date),
                    )
                })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "weather_prediction",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move {
                    let Some(BootstrapData { end_date, .. }) = bootstrap_data(&slot) else {
                        return false;
                    };
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "weather_prediction",
                        Some("predicting_weather"),
                        None,
                        || run_weather_prediction_step(&state, plan_id, &channel, end_date),
                    )
                })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        steps.push(JobStep {
            name: "optimization",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                Box::pin(async move {
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "optimization",
                        Some("optimizing"),
                        Some(OptimizationChainOrchestrationStep::Optimization),
                        || run_optimization_step(&state, plan_id, &channel),
                    )
                })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        steps.push(JobStep {
            name: "task_schedule_generation",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                Box::pin(async move {
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "task_schedule_generation",
                        None,
                        Some(OptimizationChainOrchestrationStep::TaskScheduleGeneration),
                        || {
                            crate::task_schedule_generation::run_task_schedule_generation_step(
                                &state, plan_id, &channel,
                            )
                        },
                    )
                })
            }),
        });
    }

    {
        let hub = hub.clone();
        let channel = channel.clone();
        let state = state_clone.clone();
        steps.push(JobStep {
            name: "plan_finalize",
            run: Arc::new(move || {
                let hub = hub.clone();
                let channel = channel.clone();
                let state = state.clone();
                Box::pin(async move {
                    let ok = run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "plan_finalize",
                        None,
                        Some(OptimizationChainOrchestrationStep::PlanFinalize),
                        || run_plan_finalize_step(&state, plan_id, &channel, &hub),
                    );
                    if ok {
                        info!(plan_id, "optimization chain finalized");
                    }
                    ok
                })
            }),
        });
    }

    info!(plan_id, steps = steps.len(), "optimization chain enqueued");
    let chain_span = crate::telemetry::optimization_chain_span(plan_id, &channel);
    dispatcher.enqueue_chain_in_span_with_hold(steps, chain_span, chain_guard);
    true
}

/// Schedule bootstrap → weather fetch → prediction only (no optimization / finalize).
///
/// Used when creating an empty private plan so add_crop can run after weather prep
/// without failing optimization on zero field cultivations.
pub fn enqueue_private_plan_weather_prep_chain(
    plan_id: i64,
    channel: &str,
    state: &AppState,
) -> bool {
    let channel = channel.to_string();
    let dispatcher = state.optimization_chain_dispatcher.clone();
    let state_clone = state.clone();
    let pool = state.sqlite.clone();

    if !plan_exists_in_db(&pool, plan_id) {
        error!(plan_id, "weather prep chain: plan not found");
        return false;
    }

    let Some(chain_guard) = state.plan_optimization_chain_locks.try_acquire(plan_id) else {
        info!(plan_id, "weather prep chain: optimization chain already running for plan");
        return false;
    };

    let bootstrap_slot = new_bootstrap_slot();
    let mut steps: Vec<JobStep> = vec![];

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "bootstrap",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move { run_bootstrap_step(&state, plan_id, &channel, &slot).await })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "fetch_weather_data",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move {
                    let Some(BootstrapData {
                        ctx,
                        start_date,
                        end_date,
                    }) = bootstrap_data(&slot)
                    else {
                        return false;
                    };
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "fetch_weather_data",
                        Some("fetching_weather"),
                        None,
                        || run_fetch_weather_step(&state, plan_id, &channel, &ctx, start_date, end_date),
                    )
                })
            }),
        });
    }

    {
        let state = state_clone.clone();
        let channel = channel.clone();
        let slot = bootstrap_slot.clone();
        steps.push(JobStep {
            name: "weather_prediction",
            run: Arc::new(move || {
                let state = state.clone();
                let channel = channel.clone();
                let slot = slot.clone();
                Box::pin(async move {
                    let Some(BootstrapData { end_date, .. }) = bootstrap_data(&slot) else {
                        return false;
                    };
                    run_guarded_optimization_step(
                        &state,
                        plan_id,
                        &channel,
                        "weather_prediction",
                        Some("predicting_weather"),
                        None,
                        || run_weather_prediction_step(&state, plan_id, &channel, end_date),
                    )
                })
            }),
        });
    }

    info!(plan_id, steps = steps.len(), "weather prep chain enqueued");
    let chain_span = crate::telemetry::optimization_chain_span(plan_id, &channel);
    dispatcher.enqueue_chain_in_span_with_hold(steps, chain_span, chain_guard);
    true
}

fn bootstrap_data(slot: &crate::optimization_chain_run::BootstrapSlot) -> Option<BootstrapData> {
    slot.get()?.as_ref().ok().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{test_app_state, test_pool_with_plan, test_pool_without_optimization_phase_column};
    use std::thread;
    use std::time::{Duration, Instant};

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

    fn plan_status(pool: &agrr_adapters_sqlite::SqlitePool, plan_id: i64) -> String {
        pool.with_read(|conn| {
            conn.query_row(
                "SELECT status FROM cultivation_plans WHERE id = ?1",
                rusqlite::params![plan_id],
                |row| row.get(0),
            )
        })
        .expect("status")
    }

    #[test]
    fn returns_false_when_plan_missing() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);

        assert!(!enqueue_private_plan_optimization_chain(
            999,
            "PlansOptimizationChannel",
            &state
        ));
    }

    #[test]
    fn weather_prep_chain_returns_false_when_plan_missing() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);

        assert!(!enqueue_private_plan_weather_prep_chain(
            999,
            "PlansOptimizationChannel",
            &state
        ));
    }

    #[test]
    fn returns_true_and_leaves_plan_pending_before_bootstrap_runs() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use tokio::sync::Notify;

        let db = test_pool_with_plan(1);
        let pool = db.pool.clone();
        let mut state = test_app_state(db.pool);
        // Occupy the single concurrency slot so bootstrap cannot start before we assert the
        // synchronous post-enqueue status, eliminating any worker race.
        let dispatcher = Arc::new(crate::jobs::JobChainDispatcher::with_max_concurrent_chains(
            Some(1),
        ));
        let blocker_started = Arc::new(AtomicBool::new(false));
        let release_blocker = Arc::new(Notify::new());
        {
            let started = Arc::clone(&blocker_started);
            let release = Arc::clone(&release_blocker);
            dispatcher.enqueue_chain(vec![JobStep {
                name: "hold_slot",
                run: Arc::new(move || {
                    let started = Arc::clone(&started);
                    let release = Arc::clone(&release);
                    Box::pin(async move {
                        started.store(true, Ordering::SeqCst);
                        release.notified().await;
                        true
                    })
                }),
            }]);
        }
        assert!(
            wait_until(Duration::from_secs(2), || {
                blocker_started.load(Ordering::SeqCst)
            }),
            "blocker chain must acquire dispatcher slot"
        );
        state.optimization_chain_dispatcher = dispatcher;

        assert!(enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
        assert_eq!(plan_status(&pool, 1), "pending");

        release_blocker.notify_one();
    }

    #[test]
    fn schedules_chain_even_when_bootstrap_will_fail() {
        let db = test_pool_without_optimization_phase_column(1);
        let pool = db.pool.clone();
        let state = test_app_state(db.pool);

        assert!(enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));

        assert!(
            wait_until(Duration::from_secs(2), || plan_status(&pool, 1) != "optimizing"),
            "bootstrap must not reach optimizing without phase columns"
        );
        assert_eq!(
            plan_status(&pool, 1),
            "pending",
            "phase persistence is unavailable; plan stays pending after bootstrap error"
        );
    }

    #[test]
    fn returns_false_when_chain_already_running_for_plan() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);
        let guard = state
            .plan_optimization_chain_locks
            .try_acquire(1)
            .expect("hold plan lock");

        assert!(!enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));

        drop(guard);
        assert!(enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
    }

    #[test]
    fn weather_prep_returns_false_when_chain_already_running_for_plan() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);
        let guard = state
            .plan_optimization_chain_locks
            .try_acquire(1)
            .expect("hold plan lock");

        assert!(!enqueue_private_plan_weather_prep_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));

        drop(guard);
        assert!(enqueue_private_plan_weather_prep_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
    }

    #[test]
    fn weather_prep_returns_false_while_optimization_chain_is_enqueued() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);

        assert!(enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
        assert!(
            !enqueue_private_plan_weather_prep_chain(1, "PlansOptimizationChannel", &state),
            "weather prep must not start while optimization chain holds plan lock (#1111)"
        );
    }

    #[test]
    fn optimization_returns_false_while_weather_prep_chain_is_enqueued() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);

        assert!(enqueue_private_plan_weather_prep_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
        assert!(
            !enqueue_private_plan_optimization_chain(1, "PlansOptimizationChannel", &state),
            "optimization must not start while weather prep chain holds plan lock (#1111)"
        );
    }

    #[test]
    fn releases_plan_lock_after_enqueued_chain_finishes() {
        use crate::jobs::JobChainDispatcher;
        use crate::plan_optimization_chain_locks::PlanOptimizationChainLocks;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let locks = PlanOptimizationChainLocks::new();
        let dispatcher = JobChainDispatcher::new();
        let chain_done = Arc::new(AtomicBool::new(false));
        let chain_done_in = chain_done.clone();

        let guard = locks.try_acquire(1).expect("acquire plan lock");
        dispatcher.enqueue_chain_in_span_with_hold(
            vec![JobStep {
                name: "slow_hold_step",
                run: Arc::new(move || {
                    let chain_done = chain_done_in.clone();
                    Box::pin(async move {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        chain_done.store(true, Ordering::SeqCst);
                        true
                    })
                }),
            }],
            tracing::Span::current(),
            guard,
        );

        assert!(
            locks.try_acquire(1).is_none(),
            "plan lock must stay held while optimization chain runs (#1111)"
        );
        assert!(
            wait_until(Duration::from_secs(2), || chain_done.load(Ordering::SeqCst)),
            "chain step must complete"
        );
        assert!(
            wait_until(Duration::from_secs(2), || locks.try_acquire(1).is_some()),
            "plan lock must be released after chain finishes (#1111)"
        );
    }

    #[test]
    fn returns_true_when_plan_exists() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);

        assert!(enqueue_private_plan_optimization_chain(
            1,
            "PlansOptimizationChannel",
            &state
        ));
    }
}
