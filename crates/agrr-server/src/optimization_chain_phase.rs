//! Cultivation-plan optimization phase updates and Cable broadcasts (edge adapter).

use crate::adapters::PassthroughTranslator;
use crate::cable::CableHub;
use crate::optimization_chain_telemetry::{StepOutcome, StepTimer};
use crate::state::AppState;
use agrr_adapters_agrr::is_daemon_unavailable_message;
use agrr_adapters_sqlite::{CultivationPlanSqliteGateway, PlanVarianceLearningSqliteGateway};
use agrr_domain::cultivation_plan::dtos::{
    AdvanceCultivationPlanPhaseInput, CultivationPlanPhaseName,
};
use agrr_domain::cultivation_plan::gateways::CultivationPlanGateway;
use agrr_domain::cultivation_plan::interactors::{
    AdvanceCultivationPlanPhaseInteractor, OptimizationChainOrchestrationProgressUpdateInteractor,
};
use agrr_domain::cultivation_plan::policies::optimization_chain_orchestration_progress_policy::OptimizationChainOrchestrationStep;
use agrr_domain::shared::ports::CultivationPlanPhaseBroadcastPort;
use rusqlite::params;
use serde_json::{json, Value};
use std::sync::Arc;
use tracing::error;

struct CablePhaseBroadcast {
    hub: Arc<CableHub>,
}

impl CultivationPlanPhaseBroadcastPort for CablePhaseBroadcast {
    fn broadcast_phase_update(&self, plan_id: i64, _channel_class: &str, payload: &Value) {
        self.hub.broadcast_plan_message(plan_id, payload.clone());
    }
}

/// Whether the optimization job chain may run steps for this plan.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PlanOptimizationGuard {
    StillOptimizing,
    Stopped { status: Option<String> },
}

/// Row missing or status not `optimizing` is a normal stop (not an error).
pub(crate) fn plan_optimization_guard(
    pool: &agrr_adapters_sqlite::SqlitePool,
    plan_id: i64,
) -> Result<PlanOptimizationGuard, String> {
    pool.with_read(|conn| -> rusqlite::Result<PlanOptimizationGuard> {
        match conn.query_row(
            "SELECT status FROM cultivation_plans WHERE id = ?1",
            params![plan_id],
            |row| row.get::<_, String>(0),
        ) {
            Ok(status) if status == "optimizing" => Ok(PlanOptimizationGuard::StillOptimizing),
            Ok(status) => Ok(PlanOptimizationGuard::Stopped {
                status: Some(status),
            }),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Ok(PlanOptimizationGuard::Stopped { status: None })
            }
            Err(err) => Err(err),
        }
    })
    .map_err(|e| e.to_string())
}

pub(crate) fn plan_still_optimizing(pool: &agrr_adapters_sqlite::SqlitePool, plan_id: i64) -> bool {
    matches!(
        plan_optimization_guard(pool, plan_id),
        Ok(PlanOptimizationGuard::StillOptimizing)
    )
}

pub(crate) fn ensure_plan_still_optimizing(
    pool: &agrr_adapters_sqlite::SqlitePool,
    plan_id: i64,
) -> Result<(), String> {
    match plan_optimization_guard(pool, plan_id)? {
        PlanOptimizationGuard::StillOptimizing => Ok(()),
        PlanOptimizationGuard::Stopped { status } => Err(format!(
            "plan is no longer optimizing (status={})",
            status.as_deref().unwrap_or("missing")
        )),
    }
}

/// Runs `step` when the plan is still optimizing. On failure, optionally advances to `failed`.
/// Returns `true` to continue the job chain, `false` to stop remaining steps for this plan.
pub(crate) fn run_guarded_optimization_step(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    step_name: &'static str,
    failure_subphase: Option<&str>,
    orchestration_step: Option<OptimizationChainOrchestrationStep>,
    step: impl FnOnce() -> Result<(), String>,
) -> bool {
    let pool = state.sqlite.clone();
    match plan_optimization_guard(&pool, plan_id) {
        Ok(PlanOptimizationGuard::StillOptimizing) => {}
        Ok(PlanOptimizationGuard::Stopped { status }) => {
            tracing::info!(
                plan_id,
                status = status.as_deref().unwrap_or("missing"),
                step = step_name,
                "optimization chain: skipping step because plan is not optimizing"
            );
            return false;
        }
        Err(err) => {
            error!(
                plan_id,
                step = step_name,
                error = %err,
                "optimization chain: failed to read plan status"
            );
            if let Some(chain_step) = orchestration_step {
                notify_orchestration_on_failure(state, plan_id, chain_step, &err);
            }
            if let Some(subphase) = failure_subphase {
                if let Err(phase_err) = advance_phase(
                    state,
                    plan_id,
                    channel,
                    CultivationPlanPhaseName::PhaseFailed,
                    Some(subphase),
                ) {
                    error!(
                        plan_id,
                        step = step_name,
                        subphase,
                        error = %phase_err,
                        "optimization chain: failed to persist failed phase after status read error"
                    );
                }
            }
            return false;
        }
    }
    let timer = StepTimer::start(plan_id, step_name);
    let _step_span = crate::telemetry::optimization_step_span(plan_id, step_name).entered();
    match step() {
        Ok(()) => {
            timer.log(StepOutcome::Ok, None);
            if let Some(chain_step) = orchestration_step {
                notify_orchestration_on_success(state, plan_id, chain_step);
            }
            true
        }
        Err(e) => {
            timer.log(StepOutcome::Failed, Some(&e));
            if let Some(chain_step) = orchestration_step {
                notify_orchestration_on_failure(state, plan_id, chain_step, &e);
            }
            if let Some(subphase) = failure_subphase {
                let effective_subphase = if is_daemon_unavailable_message(&e) {
                    "daemon_unavailable"
                } else {
                    subphase
                };
                if let Err(phase_err) = advance_phase(
                    state,
                    plan_id,
                    channel,
                    CultivationPlanPhaseName::PhaseFailed,
                    Some(effective_subphase),
                ) {
                    eprintln!(
                        "optimization_chain phase_persist_failed plan_id={plan_id} step={step_name} \
                         subphase={subphase} error={phase_err}"
                    );
                    error!(
                        plan_id,
                        step = step_name,
                        subphase,
                        error = %phase_err,
                        "optimization chain: failed to persist failed phase after step error"
                    );
                }
            }
            false
        }
    }
}

fn notify_orchestration_on_success(
    state: &AppState,
    plan_id: i64,
    step: OptimizationChainOrchestrationStep,
) {
    let gateway = PlanVarianceLearningSqliteGateway::new(state.sqlite.clone());
    let interactor = OptimizationChainOrchestrationProgressUpdateInteractor::new(&gateway);
    if let Err(err) = interactor.on_chain_step_success(plan_id, step) {
        error!(
            plan_id,
            error = %err,
            "optimization chain: orchestration progress update failed after step success"
        );
    }
}

fn notify_orchestration_on_failure(
    state: &AppState,
    plan_id: i64,
    _step: OptimizationChainOrchestrationStep,
    error: &str,
) {
    let gateway = PlanVarianceLearningSqliteGateway::new(state.sqlite.clone());
    let interactor = OptimizationChainOrchestrationProgressUpdateInteractor::new(&gateway);
    if let Err(err) = interactor.on_chain_step_failure(plan_id, error) {
        error!(
            plan_id,
            error = %err,
            "optimization chain: orchestration progress update failed after step failure"
        );
    }
}

pub(crate) fn advance_phase(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    phase_name: CultivationPlanPhaseName,
    failure_subphase: Option<&str>,
) -> Result<(), String> {
    let plan_gateway = CultivationPlanSqliteGateway::new(state.sqlite.clone());
    let translator = PassthroughTranslator;
    let broadcast = CablePhaseBroadcast {
        hub: state.cable_hub.clone(),
    };
    let interactor =
        AdvanceCultivationPlanPhaseInteractor::new(&plan_gateway, &translator, &broadcast);
    interactor
        .call(AdvanceCultivationPlanPhaseInput {
            plan_id,
            phase_name,
            channel_class: Some(channel.to_string()),
            failure_subphase: failure_subphase.map(str::to_string),
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn broadcast_completed(
    hub: &CableHub,
    plan_id: i64,
    pool: &agrr_adapters_sqlite::SqlitePool,
) {
    let gateway = CultivationPlanSqliteGateway::new(pool.clone());
    let Ok(plan) = gateway.find_by_id(plan_id) else {
        return;
    };
    let Ok(field_cultivations) = gateway.list_by_plan_id(plan_id) else {
        return;
    };
    let statuses: Vec<String> = field_cultivations
        .iter()
        .filter_map(|fc| fc.status.clone())
        .collect();
    let plan_status = plan.status.as_deref().unwrap_or("");
    let all_fc_completed =
        !field_cultivations.is_empty() && statuses.iter().all(|s| s == "completed");
    if plan_status != "completed" || !all_fc_completed {
        eprintln!(
            "optimization chain: skip broadcast_completed plan_id={plan_id} status={plan_status} field_cultivations={}",
            field_cultivations.len()
        );
        return;
    }
    hub.broadcast_plan_message(
        plan_id,
        json!({
            "status": "completed",
            "progress": 100,
            "phase": "completed",
            "phase_message": "Completed",
            "message_key": "models.cultivation_plan.phases.completed"
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        test_app_state, test_pool_with_optimizing_plan, test_pool_with_plan,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn plan_status(pool: &agrr_adapters_sqlite::SqlitePool, plan_id: i64) -> String {
        pool.with_read(|conn| {
            conn.query_row(
                "SELECT status FROM cultivation_plans WHERE id = ?1",
                rusqlite::params![plan_id],
                |row| row.get(0),
            )
        })
        .expect("read status")
    }

    fn plan_phase_message(pool: &agrr_adapters_sqlite::SqlitePool, plan_id: i64) -> Option<String> {
        pool.with_read(|conn| {
            conn.query_row(
                "SELECT optimization_phase_message FROM cultivation_plans WHERE id = ?1",
                rusqlite::params![plan_id],
                |row| row.get(0),
            )
        })
        .ok()
    }

    #[test]
    fn run_guarded_optimization_step_uses_daemon_unavailable_subphase_for_daemon_errors() {
        let db = test_pool_with_optimizing_plan(1);
        let state = test_app_state(db.pool.clone());

        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "fetch_weather",
            Some("fetching_weather"),
            None,
            || Err("fetch weather perform: daemon_unavailable".into()),
        );

        assert!(!continue_chain);
        assert_eq!(
            plan_phase_message(&state.sqlite, 1).as_deref(),
            Some("models.cultivation_plan.phase_failed.daemon_unavailable")
        );
    }

    #[test]
    fn advance_phase_returns_err_when_plan_missing() {
        let state = test_app_state(test_pool_with_plan(1).pool);
        let err = advance_phase(
            &state,
            999,
            "PublicPlanChannel",
            CultivationPlanPhaseName::StartOptimizing,
            None,
        )
        .expect_err("missing plan should fail");
        assert!(
            !err.is_empty(),
            "error message should describe failure: {err}"
        );
    }

    #[test]
    fn plan_still_optimizing_is_true_only_for_optimizing_status() {
        let db = test_pool_with_plan(1);
        let pool = db.pool.clone();
        assert!(!plan_still_optimizing(&pool, 1));

        pool.with_write(|conn| {
            conn.execute(
                "UPDATE cultivation_plans SET status = 'optimizing' WHERE id = 1",
                [],
            )?;
            Ok(())
        })
        .expect("set optimizing");
        assert!(plan_still_optimizing(&pool, 1));

        pool.with_write(|conn| {
            conn.execute(
                "UPDATE cultivation_plans SET status = 'failed' WHERE id = 1",
                [],
            )?;
            Ok(())
        })
        .expect("set failed");
        assert!(!plan_still_optimizing(&pool, 1));
    }

    #[test]
    fn plan_optimization_guard_err_when_status_query_fails() {
        let db = test_pool_with_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE cultivation_plans", [])?;
            Ok(())
        })
        .expect("drop cultivation_plans");
        assert!(
            plan_optimization_guard(&pool, 1).is_err(),
            "DB errors must propagate"
        );
    }

    // Locks docs/spec-defects/06 item 4: legacy `plan_still_optimizing` treats DB errors like a normal stop.
    #[test]
    fn plan_still_optimizing_returns_false_when_status_query_fails() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE cultivation_plans", [])?;
            Ok(())
        })
        .expect("drop cultivation_plans");
        assert!(
            !plan_still_optimizing(&pool, 1),
            "DB errors must not be distinguished from a non-optimizing plan (fail-open bool helper)"
        );
    }

    #[test]
    fn ensure_plan_still_optimizing_err_when_status_query_fails() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE cultivation_plans", [])?;
            Ok(())
        })
        .expect("drop cultivation_plans");
        assert!(
            ensure_plan_still_optimizing(&pool, 1).is_err(),
            "inner chain steps must not treat DB errors as a normal stop"
        );
    }

    #[test]
    fn run_guarded_optimization_step_skips_step_when_status_query_fails() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE cultivation_plans", [])?;
            Ok(())
        })
        .expect("drop cultivation_plans");
        let state = test_app_state(pool);
        let step_ran = Arc::new(AtomicBool::new(false));
        let step_ran_in = step_ran.clone();

        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "fetch_weather_data",
            Some("fetching_weather"),
            None,
            || {
                step_ran_in.store(true, Ordering::SeqCst);
                Ok(())
            },
        );

        assert!(!continue_chain);
        assert!(
            !step_ran.load(Ordering::SeqCst),
            "step must not run when plan status cannot be read"
        );
    }

    #[test]
    fn run_guarded_optimization_step_skips_when_plan_not_optimizing() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);
        let step_ran = Arc::new(AtomicBool::new(false));
        let step_ran_in = step_ran.clone();

        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "fetch_weather_data",
            Some("fetching_weather"),
            None,
            || {
                step_ran_in.store(true, Ordering::SeqCst);
                Ok(())
            },
        );

        assert!(!continue_chain);
        assert!(!step_ran.load(Ordering::SeqCst));
    }

    #[test]
    fn run_guarded_optimization_step_returns_true_when_step_succeeds() {
        let db = test_pool_with_optimizing_plan(1);
        let state = test_app_state(db.pool);

        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "weather_prediction",
            Some("predicting_weather"),
            None,
            || Ok(()),
        );

        assert!(continue_chain);
        assert_eq!(plan_status(&state.sqlite, 1), "optimizing");
    }

    #[test]
    fn run_guarded_optimization_step_persists_orchestration_on_success() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE plan_variance_learning_orchestration_steps (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   plan_id INTEGER NOT NULL UNIQUE,
                   placement_complete INTEGER NOT NULL DEFAULT 0,
                   regenerate_complete INTEGER NOT NULL DEFAULT 0,
                   sync_verify_complete INTEGER NOT NULL DEFAULT 0,
                   return_to_learn INTEGER NOT NULL DEFAULT 0,
                   pipeline_active INTEGER NOT NULL DEFAULT 0,
                   current_phase TEXT NOT NULL DEFAULT 'idle',
                   last_error TEXT,
                   created_at TEXT NOT NULL DEFAULT (datetime('now')),
                   updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                 );",
            )?;
            conn.execute(
                "INSERT INTO plan_variance_learning_orchestration_steps \
                 (plan_id, pipeline_active, current_phase) VALUES (1, 1, 'optimizing')",
                [],
            )?;
            Ok(())
        })
        .expect("seed orchestration");

        let state = test_app_state(pool);
        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "optimization",
            Some("optimizing"),
            Some(OptimizationChainOrchestrationStep::Optimization),
            || Ok(()),
        );

        assert!(continue_chain);
        let (placement_complete, current_phase): (i32, String) = state
            .sqlite
            .with_read(|conn| {
                conn.query_row(
                    "SELECT placement_complete, current_phase \
                     FROM plan_variance_learning_orchestration_steps WHERE plan_id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .expect("read orchestration progress");
        assert_eq!(1, placement_complete);
        assert_eq!("regenerate", current_phase);
    }

    #[test]
    fn run_guarded_optimization_step_marks_failed_when_step_errors() {
        let db = test_pool_with_optimizing_plan(1);
        let state = test_app_state(db.pool);

        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "optimization",
            Some("optimizing"),
            Some(OptimizationChainOrchestrationStep::Optimization),
            || Err("daemon unavailable".into()),
        );

        assert!(!continue_chain);
        assert_eq!(plan_status(&state.sqlite, 1), "failed");
    }

    #[test]
    fn run_guarded_optimization_step_persists_orchestration_failure_on_step_error() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE plan_variance_learning_orchestration_steps (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   plan_id INTEGER NOT NULL UNIQUE,
                   placement_complete INTEGER NOT NULL DEFAULT 0,
                   regenerate_complete INTEGER NOT NULL DEFAULT 0,
                   sync_verify_complete INTEGER NOT NULL DEFAULT 0,
                   return_to_learn INTEGER NOT NULL DEFAULT 0,
                   pipeline_active INTEGER NOT NULL DEFAULT 0,
                   current_phase TEXT NOT NULL DEFAULT 'idle',
                   last_error TEXT,
                   created_at TEXT NOT NULL DEFAULT (datetime('now')),
                   updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                 );",
            )?;
            conn.execute(
                "INSERT INTO plan_variance_learning_orchestration_steps \
                 (plan_id, pipeline_active, current_phase) VALUES (1, 1, 'optimizing')",
                [],
            )?;
            Ok(())
        })
        .expect("seed orchestration");

        let state = test_app_state(pool);
        let continue_chain = run_guarded_optimization_step(
            &state,
            1,
            "PlansOptimizationChannel",
            "optimization",
            Some("optimizing"),
            Some(OptimizationChainOrchestrationStep::Optimization),
            || Err("daemon unavailable".into()),
        );

        assert!(!continue_chain);
        let (current_phase, last_error): (String, Option<String>) = state
            .sqlite
            .with_read(|conn| {
                conn.query_row(
                    "SELECT current_phase, last_error \
                     FROM plan_variance_learning_orchestration_steps WHERE plan_id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .expect("read orchestration progress after failure");
        assert_eq!("failed", current_phase);
        assert_eq!(
            Some("daemon unavailable".to_string()),
            last_error,
            "chain step failure must persist orchestration failed phase and error for Learn UI"
        );
    }

    #[test]
    fn broadcast_completed_skips_when_field_cultivations_incomplete() {
        let db = test_pool_with_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute(
                "UPDATE cultivation_plans SET status = 'completed' WHERE id = 1",
                [],
            )?;
            conn.execute(
                "INSERT INTO field_cultivations (id, cultivation_plan_id, status)
                 VALUES (1, 1, 'pending')",
                [],
            )?;
            Ok(())
        })
        .expect("seed incomplete finalize");

        let hub = CableHub::default();
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut rx = rt.block_on(hub.subscribe_plan(1));

        broadcast_completed(&hub, 1, &pool);

        assert!(
            rx.try_recv().is_err(),
            "must not broadcast completed when field cultivations are not all completed"
        );
    }

    #[test]
    fn broadcast_completed_sends_when_plan_and_fields_completed() {
        let db = test_pool_with_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute(
                "UPDATE cultivation_plans SET status = 'completed' WHERE id = 1",
                [],
            )?;
            conn.execute(
                "INSERT INTO field_cultivations (id, cultivation_plan_id, status)
                 VALUES (1, 1, 'completed')",
                [],
            )?;
            Ok(())
        })
        .expect("seed completed finalize");

        let hub = CableHub::default();
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let mut rx = rt.block_on(hub.subscribe_plan(1));

        broadcast_completed(&hub, 1, &pool);

        let payload = rx.try_recv().expect("completed broadcast expected");
        assert!(
            payload.contains("\"status\":\"completed\"") && payload.contains("\"progress\":100"),
            "payload should be completed snapshot: {payload}"
        );
    }
}
