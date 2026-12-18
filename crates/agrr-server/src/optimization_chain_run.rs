//! Runnable optimization chain steps (Rails job parity).

use crate::adapters::{NoopLogger, SystemClock};
use crate::state::AppState;
use crate::weather_prediction_anchors::SystemWeatherPredictionAnchors;
use agrr_adapters_agrr::WeatherDaemonGateway;
use agrr_adapters_sqlite::{
    CultivationPlanSqliteGateway, WeatherDataFarmSqliteGateway, WeatherDataGatewayBundle,
};
use agrr_domain::cultivation_plan::dtos::CultivationPlanPhaseName;
use agrr_domain::cultivation_plan::gateways::CultivationPlanGateway;
use agrr_domain::cultivation_plan::optimization_completion;
use agrr_domain::cultivation_plan::policies::cultivation_plan_optimization_complete_policy;
use agrr_domain::shared::ports::ClockPort;
use agrr_domain::weather_data::dtos::FetchWeatherDataPerformInput;
use agrr_domain::weather_data::gateways::WeatherDataGateway;
use agrr_domain::weather_data::interactors::FetchWeatherDataPerformInteractor;
use agrr_domain::weather_data::interactors::WeatherPredictionInteractor;
use agrr_domain::weather_data::ports::WeatherPredictionAnchorsPort;
use agrr_domain::weather_data::ports::{
    FetchWeatherAdvancePhasePort, FetchWeatherDataJobPresenterPort, FetchWeatherPhase,
    RecordFarmWeatherBlockCompletedPort,
};
use agrr_domain::weather_data::OptimizationJobChainWeatherComputation;
use std::sync::{Arc, OnceLock};
use time::{Date, OffsetDateTime};
use tracing::{error, warn};

use crate::cable::CableHub;
use crate::optimization_chain_phase::{
    advance_phase, broadcast_completed, ensure_plan_still_optimizing, plan_still_optimizing,
};
use crate::optimization_chain_telemetry::{StepOutcome, StepTimer};

#[derive(Clone)]
pub struct ChainContext {
    pub farm_id: i64,
    pub latitude: f64,
    pub longitude: f64,
    pub is_reference: bool,
    pub latest_weather_date: Option<Date>,
}

#[derive(Clone)]
struct ChainPlanSnapshot {
    farm_id: i64,
    latitude: f64,
    longitude: f64,
    is_reference: bool,
    weather_location_id: Option<i64>,
    latest_weather_date: Option<Date>,
}

#[derive(Clone)]
pub struct BootstrapData {
    pub ctx: ChainContext,
    pub start_date: Date,
    pub end_date: Date,
}

pub type BootstrapSlot = Arc<OnceLock<Result<BootstrapData, String>>>;

pub fn new_bootstrap_slot() -> BootstrapSlot {
    Arc::new(OnceLock::new())
}

pub fn plan_exists_in_db(pool: &agrr_adapters_sqlite::SqlitePool, plan_id: i64) -> bool {
    pool.with_read(|conn| {
        let exists = conn
            .query_row(
                "SELECT 1 FROM cultivation_plans WHERE id = ?1",
                rusqlite::params![plan_id],
                |_| Ok(()),
            )
            .is_ok();
        Ok(exists)
    })
    .unwrap_or(false)
}

pub async fn run_bootstrap_step(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    slot: &BootstrapSlot,
) -> bool {
    let state = state.clone();
    let channel = channel.to_string();
    let slot = slot.clone();
    crate::jobs::run_blocking_in_span(move || {
        run_bootstrap_step_sync(&state, plan_id, &channel, &slot)
    })
    .await
    .unwrap_or(false)
}

pub fn run_bootstrap_step_sync(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    slot: &BootstrapSlot,
) -> bool {
    let timer = StepTimer::start(plan_id, "bootstrap");
    let _step_span = crate::telemetry::optimization_step_span(plan_id, "bootstrap").entered();
    let result: Result<BootstrapData, String> = (|| {
        let pool = state.sqlite.clone();
        let snap = load_chain_plan_snapshot(&pool, state.weather_data.as_ref(), plan_id)?
            .ok_or_else(|| "plan context not found".to_string())?;
        let clock = SystemClock;
        if snap.is_reference {
            let anchors = SystemWeatherPredictionAnchors.anchors_for(clock.today());
            let historical_count = snap
                .weather_location_id
                .map(|wl_id| {
                    state.weather_data.historical_data_count(
                        wl_id,
                        anchors.training_start_date,
                        anchors.training_end_date,
                    )
                })
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or(0);
            OptimizationJobChainWeatherComputation::ensure_reference_farm_weather_ready(
                snap.weather_location_id,
                snap.latest_weather_date,
                historical_count,
            )?;
        }
        let ctx = chain_context_from_snapshot(&snap);
        let weather_window = OptimizationJobChainWeatherComputation::weather_window(
            ctx.latest_weather_date,
            &clock,
            ctx.is_reference,
        );
        advance_phase(
            state,
            plan_id,
            channel,
            CultivationPlanPhaseName::StartOptimizing,
            None,
        )?;
        Ok(BootstrapData {
            ctx,
            start_date: weather_window.start_date,
            end_date: weather_window.end_date,
        })
    })();

    match &result {
        Ok(_) => {
            timer.log(StepOutcome::Ok, None);
        }
        Err(err) => {
            timer.log(StepOutcome::Failed, Some(err));
            if let Err(phase_err) = advance_phase(
                state,
                plan_id,
                channel,
                CultivationPlanPhaseName::PhaseFailed,
                Some("bootstrap"),
            ) {
                eprintln!(
                    "optimization_chain phase_persist_failed plan_id={plan_id} step=bootstrap \
                     subphase=bootstrap error={phase_err}"
                );
                error!(
                    plan_id,
                    error = %phase_err,
                    "optimization chain: failed to persist failed phase after bootstrap error"
                );
            }
        }
    }

    let _ = slot.set(result);
    slot.get().map(|outcome| outcome.is_ok()).unwrap_or(false)
}

fn chain_context_from_snapshot(snap: &ChainPlanSnapshot) -> ChainContext {
    ChainContext {
        farm_id: snap.farm_id,
        latitude: snap.latitude,
        longitude: snap.longitude,
        is_reference: snap.is_reference,
        latest_weather_date: snap.latest_weather_date,
    }
}

fn load_chain_plan_snapshot(
    pool: &agrr_adapters_sqlite::SqlitePool,
    weather_data: &dyn WeatherDataGateway,
    plan_id: i64,
) -> Result<Option<ChainPlanSnapshot>, String> {
    let base = pool
        .with_read(|conn| {
            let row: Result<(i64, f64, f64, Option<i64>, i64), _> = conn.query_row(
            "SELECT cp.farm_id, f.latitude, f.longitude, f.weather_location_id, f.is_reference \
             FROM cultivation_plans cp \
             INNER JOIN farms f ON f.id = cp.farm_id \
             WHERE cp.id = ?1",
            rusqlite::params![plan_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        );
            let Ok((farm_id, latitude, longitude, weather_location_id, is_reference)) = row else {
                return Ok(None);
            };

            Ok(Some((
                farm_id,
                latitude,
                longitude,
                weather_location_id,
                is_reference != 0,
            )))
        })
        .map_err(|e| e.to_string())?;

    let Some(base) = base else {
        return Ok(None);
    };

    let latest_weather_date = match base.3 {
        Some(wl_id) => weather_data.latest_date(wl_id).map_err(|e| e.to_string())?,
        None => None,
    };

    Ok(Some(ChainPlanSnapshot {
        farm_id: base.0,
        latitude: base.1,
        longitude: base.2,
        is_reference: base.4,
        weather_location_id: base.3,
        latest_weather_date,
    }))
}

pub fn load_chain_context(
    pool: &agrr_adapters_sqlite::SqlitePool,
    plan_id: i64,
) -> Result<Option<ChainContext>, String> {
    let weather_bundle =
        WeatherDataGatewayBundle::resolve(pool.clone()).map_err(|e| e.to_string())?;
    Ok(load_chain_plan_snapshot(pool, &weather_bundle, plan_id)?
        .map(|snap| chain_context_from_snapshot(&snap)))
}

struct ChainFetchPresenter;

impl FetchWeatherDataJobPresenterPort for ChainFetchPresenter {
    fn info(&self, message: &str) {
        tracing::info!("{message}");
    }
    fn warn(&self, message: &str) {
        warn!("{message}");
    }
    fn error(&self, message: &str) {
        error!("{message}");
    }
    fn debug(&self, message: &str) {
        tracing::debug!("{message}");
    }
}

struct NoopRecordBlock;

impl RecordFarmWeatherBlockCompletedPort for NoopRecordBlock {
    fn call(
        &self,
        _farm_id: i64,
        _current_time: OffsetDateTime,
    ) -> Option<agrr_domain::weather_data::dtos::FarmWeatherProgressSnapshot> {
        None
    }
}

struct ChainFetchAdvance<'a> {
    state: &'a AppState,
}

impl FetchWeatherAdvancePhasePort for ChainFetchAdvance<'_> {
    fn call(&self, plan_id: i64, phase: FetchWeatherPhase, channel_class: &str) {
        let phase_name = match phase {
            FetchWeatherPhase::FetchingWeather => CultivationPlanPhaseName::PhaseFetchingWeather,
            FetchWeatherPhase::WeatherDataFetched => {
                CultivationPlanPhaseName::PhaseWeatherDataFetched
            }
        };
        let _ = advance_phase(self.state, plan_id, channel_class, phase_name, None);
    }
}

pub fn run_fetch_weather_step(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    ctx: &ChainContext,
    start_date: Date,
    end_date: Date,
) -> Result<(), String> {
    state
        .farm_weather_fetch_locks
        .with_farm_lock(ctx.farm_id, || {
            let pool = state.sqlite.clone();
            let farm_gateway = WeatherDataFarmSqliteGateway::new(pool);
            let agrr = WeatherDaemonGateway::from_env();
            let presenter = ChainFetchPresenter;
            let advance = ChainFetchAdvance { state };
            let record = NoopRecordBlock;
            let interactor = FetchWeatherDataPerformInteractor::new(
                state.weather_data.as_ref(),
                &farm_gateway,
                &advance,
                &record,
                &agrr,
                &presenter,
            );
            let clock = SystemClock;
            let now = clock.now();
            let input = FetchWeatherDataPerformInput {
                latitude: ctx.latitude,
                longitude: ctx.longitude,
                start_date,
                end_date,
                farm_id: Some(ctx.farm_id),
                cultivation_plan_id: Some(plan_id),
                channel_class: Some(channel.to_string()),
                executions: 1,
                current_time: now,
            };
            interactor
                .call(input)
                .map_err(|e| format!("fetch weather perform: {e}"))?;

            // Interactor skips API when DB already has enough rows but only advances `weather_data_fetched`
            // on the fetch path (Rails parity). Chain steps must leave `fetching_weather` before predict.
            advance_phase(
                state,
                plan_id,
                channel,
                CultivationPlanPhaseName::PhaseWeatherDataFetched,
                None,
            )?;
            Ok(())
        })
        .map_err(|e| format!("farm weather fetch lock: {e}"))
}

pub fn run_weather_prediction_step(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    end_date: Date,
) -> Result<(), String> {
    advance_phase(
        state,
        plan_id,
        channel,
        CultivationPlanPhaseName::PhasePredictingWeather,
        None,
    )?;

    let pool = state.sqlite.clone();
    let wl = crate::cultivation_plan_weather_load::load_weather_location(&pool, plan_id)?;
    let prediction = agrr_adapters_agrr::PredictionDaemonGateway::from_env();
    let logger = NoopLogger;
    let clock = SystemClock;
    let anchors = SystemWeatherPredictionAnchors;

    let interactor = WeatherPredictionInteractor::new(
        wl,
        state.predicted_weather.metadata.as_ref(),
        state.predicted_weather.store.as_ref(),
        state.weather_data.as_ref(),
        &prediction,
        &logger,
        &clock,
        &anchors,
    )
    .map_err(|e| format!("weather prediction init: {e}"))?;

    let plan_weather = crate::cultivation_plan_weather_load::load_plan_weather(
        &pool,
        &state.predicted_weather.metadata,
        plan_id,
    )?;
    let _predict_days =
        OptimizationJobChainWeatherComputation::predict_days_to_next_year_end(end_date, &clock);
    interactor
        .predict_for_cultivation_plan(&plan_weather, None)
        .map_err(|e| format!("weather prediction: {e}"))?;

    advance_phase(
        state,
        plan_id,
        channel,
        CultivationPlanPhaseName::PhaseWeatherPredictionCompleted,
        None,
    )?;
    Ok(())
}

/// Rails `OptimizationJob#perform` optimize body only.
///
/// Does **not** advance `phase_optimization_completed` (Rails bridge before
/// `TaskScheduleGenerationJob`). Rust chain: optimize → task_schedule_generation → `plan_finalize` → `completed`.
pub fn run_optimization_step(state: &AppState, plan_id: i64, channel: &str) -> Result<(), String> {
    crate::cultivation_plan_optimize::run_cultivation_plan_optimize_interactor(
        state, plan_id, channel,
    )?;

    let pool = state.sqlite.clone();
    let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
    let field_cultivations = plan_gateway
        .list_by_plan_id(plan_id)
        .map_err(|e| e.to_string())?;
    if field_cultivations.is_empty() {
        return Err(
            "optimization: interactor produced no field cultivations (check agrr field/crop ids)"
                .into(),
        );
    }

    Ok(())
}

/// Marks the plan completed only when domain policy is satisfied (never raw SQL `completed`).
pub fn run_plan_finalize_step(
    state: &AppState,
    plan_id: i64,
    channel: &str,
    hub: &CableHub,
) -> Result<(), String> {
    let pool = state.sqlite.clone();
    ensure_plan_still_optimizing(&pool, plan_id)?;

    let gateway = CultivationPlanSqliteGateway::new(pool.clone());
    let plan = gateway.find_by_id(plan_id).map_err(|e| e.to_string())?;
    let field_cultivations = gateway
        .list_by_plan_id(plan_id)
        .map_err(|e| e.to_string())?;
    let statuses: Vec<String> = field_cultivations
        .iter()
        .filter_map(|fc| fc.status.clone())
        .collect();
    let plan_status = plan
        .status
        .as_deref()
        .ok_or_else(|| "plan status missing".to_string())?;

    if field_cultivations.is_empty()
        || !cultivation_plan_optimization_complete_policy::should_mark_plan_completed(
            plan_status,
            &statuses,
        )
    {
        eprintln!(
            "optimization chain finalize rejected plan_id={plan_id}: field_cultivations={} statuses={statuses:?}",
            field_cultivations.len()
        );
        let _ = advance_phase(
            state,
            plan_id,
            channel,
            CultivationPlanPhaseName::PhaseFailed,
            Some("optimizing"),
        );
        return Err(
            "optimization chain: cannot finalize without completed field cultivations".into(),
        );
    }

    optimization_completion::apply(&gateway, plan_id).map_err(|e| e.to_string())?;
    advance_phase(
        state,
        plan_id,
        channel,
        CultivationPlanPhaseName::PhaseCompleted,
        None,
    )?;
    broadcast_completed(hub, plan_id, &pool);
    eprintln!(
        "optimization chain finalized plan_id={plan_id} field_cultivations={}",
        field_cultivations.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cable::CableHub;
    use crate::test_support::{
        test_app_state, test_pool_with_optimizing_plan, test_pool_with_plan,
        test_pool_without_optimization_phase_column,
    };

    #[test]
    fn run_plan_finalize_step_err_when_plan_not_optimizing() {
        let db = test_pool_with_plan(1);
        let state = test_app_state(db.pool);
        let hub = CableHub::default();
        let err = run_plan_finalize_step(&state, 1, "test", &hub)
            .expect_err("finalize must not run when plan left optimizing");
        assert!(
            err.contains("no longer optimizing"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn run_plan_finalize_step_err_when_status_query_fails() {
        let db = test_pool_with_optimizing_plan(1);
        let pool = db.pool.clone();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE cultivation_plans", [])?;
            Ok(())
        })
        .expect("drop cultivation_plans");
        let state = test_app_state(pool);
        let hub = CableHub::default();
        let err = run_plan_finalize_step(&state, 1, "test", &hub)
            .expect_err("DB errors must propagate before finalize side effects");
        assert!(!err.is_empty());
    }

    #[test]
    fn load_chain_context_returns_none_when_plan_missing() {
        let db = test_pool_with_plan(1);
        let ctx = load_chain_context(&db.pool, 999).expect("query");
        assert!(ctx.is_none());
    }

    #[test]
    fn load_chain_context_returns_farm_coordinates() {
        let db = test_pool_with_plan(1);
        let ctx = load_chain_context(&db.pool, 1)
            .expect("query")
            .expect("plan context");
        assert_eq!(ctx.farm_id, 1);
        assert!((ctx.latitude - 35.0).abs() < f64::EPSILON);
        assert!((ctx.longitude - 139.0).abs() < f64::EPSILON);
        assert!(ctx.latest_weather_date.is_none());
    }

    fn plan_optimization_phase(
        pool: &agrr_adapters_sqlite::SqlitePool,
        plan_id: i64,
    ) -> Option<String> {
        pool.with_read(|conn| {
            conn.query_row(
                "SELECT optimization_phase FROM cultivation_plans WHERE id = ?1",
                rusqlite::params![plan_id],
                |row| row.get(0),
            )
        })
        .ok()
    }

    // Locks docs/spec-defects/06 H5: fetch-weather chain advance_phase errors are discarded (`let _ =`).
    #[test]
    fn chain_fetch_advance_ignores_phase_persistence_errors() {
        let db = test_pool_without_optimization_phase_column(1);
        db.pool
            .with_write(|conn| {
                conn.execute(
                    "UPDATE cultivation_plans SET status = 'optimizing' WHERE id = 1",
                    [],
                )?;
                Ok(())
            })
            .expect("set optimizing");
        let state = test_app_state(db.pool.clone());
        let advance = ChainFetchAdvance { state: &state };
        advance.call(1, FetchWeatherPhase::FetchingWeather, "test");
        assert_eq!(
            plan_optimization_phase(&db.pool, 1),
            None,
            "advance_phase Err must be swallowed; phase column missing so nothing persisted"
        );
    }

    // Locks docs/spec-defects/06 H5: finalize requires a concrete plan status (no `unwrap_or("optimizing")`).
    #[test]
    fn run_plan_finalize_step_err_when_plan_status_missing() {
        let db = test_pool_with_optimizing_plan(1);
        db.pool
            .with_write(|conn| {
                conn.execute(
                    "UPDATE cultivation_plans SET status = NULL WHERE id = 1",
                    [],
                )?;
                Ok(())
            })
            .expect("clear status");
        let state = test_app_state(db.pool.clone());
        let hub = CableHub::default();
        let err = run_plan_finalize_step(&state, 1, "PlansOptimizationChannel", &hub)
            .expect_err("missing status must block finalize");
        assert!(
            err.contains("status"),
            "finalize must not proceed when plan status is NULL in DB: {err}"
        );
    }

    // Locks docs/spec-defects/06 H5: finalize rejection attempts failed phase (errors discarded).
    #[test]
    fn run_plan_finalize_step_rejects_incomplete_field_cultivations_and_marks_failed_phase() {
        let db = test_pool_with_optimizing_plan(1);
        db.pool
            .with_write(|conn| {
                conn.execute(
                    "INSERT INTO field_cultivations \
                     (id, cultivation_plan_id, cultivation_plan_field_id, cultivation_plan_crop_id, area, status) \
                     VALUES (1, 1, 1, 1, 10.0, 'pending')",
                    [],
                )?;
                Ok(())
            })
            .expect("seed field cultivation");

        let state = test_app_state(db.pool.clone());
        let hub = CableHub::default();
        let err = run_plan_finalize_step(&state, 1, "PlansOptimizationChannel", &hub)
            .expect_err("incomplete cultivations must block finalize");
        assert!(err.contains("cannot finalize"), "unexpected error: {err}");
        assert_eq!(
            plan_optimization_phase(&state.sqlite, 1).as_deref(),
            Some("failed"),
            "finalize rejection should advance optimization phase to failed"
        );
    }

    #[test]
    fn bootstrap_step_uses_shared_app_state_weather_data_gateway() {
        use agrr_domain::weather_data::dtos::WeatherData;
        use agrr_domain::weather_data::gateways::{
            WeatherDataGateway, WeatherDataStorageError, WeatherLocationRecord,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use time::macros::date;

        struct SpyWeatherGateway {
            latest_date_calls: Arc<AtomicUsize>,
            historical_count_calls: Arc<AtomicUsize>,
        }

        impl WeatherDataGateway for SpyWeatherGateway {
            fn weather_data_for_period(
                &self,
                _: i64,
                _: Date,
                _: Date,
            ) -> Result<Vec<WeatherData>, WeatherDataStorageError> {
                Ok(vec![])
            }
            fn weather_data_count(
                &self,
                _: i64,
                _: Option<Date>,
                _: Option<Date>,
            ) -> Result<i64, WeatherDataStorageError> {
                Ok(0)
            }
            fn historical_data_count(
                &self,
                _: i64,
                _: Date,
                _: Date,
            ) -> Result<i64, WeatherDataStorageError> {
                self.historical_count_calls.fetch_add(1, Ordering::SeqCst);
                Ok(7000)
            }
            fn earliest_date(&self, _: i64) -> Result<Option<Date>, WeatherDataStorageError> {
                Ok(Some(date!(2020 - 01 - 01)))
            }
            fn latest_date(&self, _: i64) -> Result<Option<Date>, WeatherDataStorageError> {
                self.latest_date_calls.fetch_add(1, Ordering::SeqCst);
                Ok(Some(date!(2026 - 12 - 01)))
            }
            fn upsert_weather_data(
                &self,
                _: &[WeatherData],
                _: i64,
            ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                Ok(())
            }
            fn find_by_coordinates(&self, _: f64, _: f64) -> Option<WeatherLocationRecord> {
                None
            }
            fn find_or_create_weather_location(
                &self,
                _: f64,
                _: f64,
                _: Option<f64>,
                _: Option<&str>,
            ) -> Result<WeatherLocationRecord, Box<dyn std::error::Error + Send + Sync>>
            {
                Err("unused".into())
            }
        }

        let db = test_pool_with_plan(1);
        db.pool
            .with_write(|conn| {
                conn.execute(
                    "UPDATE farms SET weather_location_id = 42, is_reference = 1 WHERE id = 1",
                    [],
                )?;
                Ok(())
            })
            .expect("seed reference farm with weather_location_id");

        let latest_calls = Arc::new(AtomicUsize::new(0));
        let historical_calls = Arc::new(AtomicUsize::new(0));
        let mut state = test_app_state(db.pool);
        state.weather_data = Arc::new(SpyWeatherGateway {
            latest_date_calls: Arc::clone(&latest_calls),
            historical_count_calls: Arc::clone(&historical_calls),
        });

        let slot = BootstrapSlot::new(std::sync::OnceLock::new());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let ok = rt.block_on(run_bootstrap_step(&state, 1, "test", &slot));
        assert!(ok, "bootstrap should succeed with spy weather gateway");
        assert_eq!(latest_calls.load(Ordering::SeqCst), 1);
        assert_eq!(historical_calls.load(Ordering::SeqCst), 1);
    }
}
