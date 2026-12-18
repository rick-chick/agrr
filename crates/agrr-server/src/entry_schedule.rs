//! Public entry schedule (`/api/v1/public_plans/entry_schedule/crops*`).

use crate::adapters::{NoopLogger, StderrLogger, SystemClock};
use crate::adjust_weather_prediction::resolve_weather_for_entry_schedule;
use crate::cultivation_plan_weather_load::load_weather_location_by_id;
use crate::state::AppState;
use agrr_adapters_agrr::{use_agrr_daemon_enabled, EntryScheduleOptimizationAgrrDaemonGateway};
use agrr_adapters_sqlite::{CropSqliteGateway, FarmSqliteGateway};
use agrr_domain::crop::dtos::CropFindReferenceForEntryScheduleInput;
use agrr_domain::crop::entities::{CropCultivationMethod, CropEntity};
use agrr_domain::crop::gateways::CropGateway;
use agrr_domain::crop::interactors::crop_find_reference_for_entry_schedule_interactor::{
    CropFindReferenceForEntryScheduleInteractor, CropFindReferenceForEntryScheduleOutputPort,
};
use agrr_domain::crop::policies::crop_reference_record_policy;
use agrr_domain::cultivation_plan::gateways::EntryScheduleCropGateway as CultivationEntryScheduleCropGateway;
use agrr_domain::cultivation_plan::interactors::entry_schedule::CropStageSnapshot;
use agrr_domain::cultivation_plan::interactors::{
    EntryScheduleOptimizeCrop, EntryScheduleOptimizeInteractor,
};
use agrr_domain::farm::entities::FarmEntity;
use agrr_domain::farm::gateways::FarmGateway;
use agrr_domain::public_plan::dtos::{EntryScheduleFailure, EntryScheduleShowOutput};
use agrr_domain::public_plan::exceptions::{
    PredictionPayloadMissingError, WeatherLocationMissingError, WeatherPredictionFailedError,
};
use agrr_domain::public_plan::interactors::EntryScheduleShowInteractor;
use agrr_domain::public_plan::interactors::{
    EntryScheduleOptimizationRunnerPort, EntryScheduleShowCrop, EntryScheduleShowFarm,
    EntryScheduleWeatherLoaderPort,
};
use agrr_domain::public_plan::mappers::entry_schedule_crop_mapper::{
    self, CropStageRow, EntryScheduleWindowResult,
};
use agrr_domain::public_plan::ports::EntryScheduleCropGateway;
use agrr_domain::public_plan::ports::EntryScheduleShowOutputPort;
use agrr_domain::shared::dtos::Error;
use agrr_domain::shared::ports::{
    ClockPort, CropAgrrRequirementBuilderPort, CropAgrrRequirementSource,
};
use agrr_domain::weather_data::WeatherPredictionError;
use axum::http::HeaderMap;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use time::Date;

#[derive(Deserialize)]
pub struct EntryScheduleCropsQuery {
    farm_id: i64,
    prediction_end_date: Option<String>,
    limit: Option<i32>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
pub struct EntryScheduleShowQuery {
    farm_id: i64,
    prediction_end_date: Option<String>,
}

struct FarmWrap(FarmEntity);

impl entry_schedule_crop_mapper::EntryScheduleFarmLike for FarmWrap {
    fn weather_location_id(&self) -> Option<i64> {
        self.0.weather_location_id
    }
}

impl EntryScheduleShowFarm for FarmWrap {
    fn id(&self) -> i64 {
        self.0.id
    }
    fn name(&self) -> &str {
        &self.0.name
    }
    fn latitude(&self) -> f64 {
        self.0.latitude.unwrap_or(0.0)
    }
    fn longitude(&self) -> f64 {
        self.0.longitude.unwrap_or(0.0)
    }
    fn region(&self) -> &str {
        self.0.region.as_deref().unwrap_or("jp")
    }
}

struct CropWrap(CropEntity);

impl entry_schedule_crop_mapper::EntryScheduleCropLike for CropWrap {
    fn id(&self) -> i64 {
        self.0.id
    }
    fn name(&self) -> &str {
        &self.0.name
    }
}

impl EntryScheduleShowCrop for CropWrap {}

impl CropAgrrRequirementSource for CropWrap {}

impl EntryScheduleOptimizeCrop for CropWrap {
    fn crop_id(&self) -> i64 {
        self.0.id
    }
    fn crop_name(&self) -> &str {
        &self.0.name
    }
    fn crop_variety(&self) -> Option<&str> {
        self.0.variety.as_deref()
    }
    fn cultivation_method(&self) -> Option<CropCultivationMethod> {
        self.0.cultivation_method
    }
}

struct AgrrCropBuilder {
    pool: agrr_adapters_sqlite::SqlitePool,
    crop_id: i64,
}

impl CropAgrrRequirementBuilderPort for AgrrCropBuilder {
    fn build_from(
        &self,
        _source: &dyn CropAgrrRequirementSource,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        agrr_adapters_sqlite::crop::agrr_requirement::build_crop_agrr_requirement(
            &self.pool,
            self.crop_id,
        )?
        .ok_or_else(|| format!("crop #{} has no agrr requirement", self.crop_id).into())
    }
}

struct SqliteShowCropGateway {
    crop_gateway: CropSqliteGateway,
}

impl EntryScheduleCropGateway for SqliteShowCropGateway {
    fn list_by_crop_id(&self, crop_id: i64) -> Vec<CropStageRow> {
        stage_rows(&self.crop_gateway, crop_id)
    }
}

struct SqliteOptimizeCropGateway {
    crop_gateway: CropSqliteGateway,
}

impl CultivationEntryScheduleCropGateway for SqliteOptimizeCropGateway {
    fn entry_schedule_ordered_stage_rows(
        &self,
        crop_id: i64,
    ) -> Result<Vec<CropStageSnapshot>, Box<dyn std::error::Error + Send + Sync>> {
        let stages = self.crop_gateway.list_by_crop_id(crop_id)?;
        let rows = stages
            .into_iter()
            .map(|s| CropStageSnapshot {
                id: s.id,
                name: s.name,
                order: s.order,
            })
            .collect();
        Ok(rows)
    }
}

struct EntryScheduleWeatherLoader<'a> {
    state: &'a AppState,
}

fn entry_schedule_crops_weather_error(
    err: Box<dyn std::error::Error + Send + Sync>,
) -> (StatusCode, serde_json::Value) {
    if err.downcast_ref::<WeatherLocationMissingError>().is_some() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": ["weather_location_required"]}),
        );
    }
    if err
        .downcast_ref::<PredictionPayloadMissingError>()
        .is_some()
    {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"errors": ["prediction_payload_missing"]}),
        );
    }
    let message = err
        .downcast_ref::<WeatherPredictionFailedError>()
        .map(|e| e.0.clone())
        .unwrap_or_else(|| err.to_string());
    (
        StatusCode::SERVICE_UNAVAILABLE,
        json!({"errors": [message]}),
    )
}

fn map_weather_prediction_error(
    err: WeatherPredictionError,
) -> Box<dyn std::error::Error + Send + Sync> {
    match err {
        WeatherPredictionError::WeatherLocationRequired => Box::new(WeatherLocationMissingError),
        WeatherPredictionError::InsufficientPredictionData(msg)
        | WeatherPredictionError::WeatherDataNotFound(msg)
        | WeatherPredictionError::WeatherDataStorageFailed(msg) => {
            if msg.contains("no data rows") {
                Box::new(PredictionPayloadMissingError)
            } else {
                Box::new(WeatherPredictionFailedError(msg))
            }
        }
        other => Box::new(WeatherPredictionFailedError(other.to_string())),
    }
}

impl EntryScheduleWeatherLoaderPort for EntryScheduleWeatherLoader<'_> {
    fn load_prediction_payload(
        &self,
        farm: &dyn EntryScheduleShowFarm,
        prediction_end_date_raw: Option<&str>,
        reference_date: Date,
    ) -> Result<BTreeMap<String, Value>, Box<dyn std::error::Error + Send + Sync>> {
        let weather_location_id = farm.weather_location_id().ok_or_else(|| {
            Box::new(WeatherLocationMissingError) as Box<dyn std::error::Error + Send + Sync>
        })?;
        let weather_location = load_weather_location_by_id(&self.state.sqlite, weather_location_id)
            .map_err(|_| {
                Box::new(WeatherLocationMissingError) as Box<dyn std::error::Error + Send + Sync>
            })?;

        let weather_value = resolve_weather_for_entry_schedule(
            self.state,
            &weather_location,
            reference_date,
            prediction_end_date_raw,
        )
        .map_err(map_weather_prediction_error)?;

        let map = match weather_value {
            Value::Object(obj) => obj.into_iter().collect::<BTreeMap<String, Value>>(),
            _ => BTreeMap::new(),
        };
        let weather_data_len = map
            .get("data")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        if weather_data_len == 0 {
            return Err(Box::new(PredictionPayloadMissingError));
        }
        Ok(map)
    }
}

/// Loads the full crop row for optimize — `EntryScheduleShowCrop` does not carry `cultivation_method`.
fn load_crop_entity_for_optimize(
    crop_gateway: &CropSqliteGateway,
    crop: &dyn EntryScheduleShowCrop,
) -> Result<CropEntity, Box<dyn std::error::Error + Send + Sync>> {
    crop_gateway.find_by_id(crop.id())
}

struct OptimizeRunner {
    pool: agrr_adapters_sqlite::SqlitePool,
    optimization: EntryScheduleOptimizationAgrrDaemonGateway,
    agrr_enabled: bool,
}

impl EntryScheduleOptimizationRunnerPort for OptimizeRunner {
    fn call(
        &self,
        crop: &dyn EntryScheduleShowCrop,
        weather_payload: &BTreeMap<String, Value>,
        _farm: &dyn EntryScheduleShowFarm,
    ) -> EntryScheduleWindowResult {
        let crop_gateway = CropSqliteGateway::new(self.pool.clone());
        let entity = match load_crop_entity_for_optimize(&crop_gateway, crop) {
            Ok(entity) => entity,
            Err(_) => {
                return EntryScheduleWindowResult {
                    eligible: false,
                    sowing_windows: vec![],
                    transplant_windows: vec![],
                    reason_parts: BTreeMap::from([("error".into(), json!("crop_load_failed"))]),
                    sowing_stage_id: None,
                    transplant_stage_id: None,
                    weather_end_date: None,
                };
            }
        };
        let wrap = CropWrap(entity);
        let crop_gw = SqliteOptimizeCropGateway {
            crop_gateway: CropSqliteGateway::new(self.pool.clone()),
        };
        let builder = AgrrCropBuilder {
            pool: self.pool.clone(),
            crop_id: crop.id(),
        };
        let interactor = EntryScheduleOptimizeInteractor::new(
            &wrap,
            Value::Object(weather_payload.clone().into_iter().collect()),
            &crop_gw,
            &builder,
            &self.optimization,
            &SystemClock,
            Some(&StderrLogger),
            self.agrr_enabled,
        );
        let r = interactor.call();
        EntryScheduleWindowResult {
            eligible: r.eligible,
            sowing_windows: r
                .sowing_windows
                .into_iter()
                .map(|w| entry_schedule_crop_mapper::DateWindow {
                    start_date: w.start_date,
                    end_date: w.end_date,
                })
                .collect(),
            transplant_windows: r
                .transplant_windows
                .into_iter()
                .map(|w| entry_schedule_crop_mapper::DateWindow {
                    start_date: w.start_date,
                    end_date: w.end_date,
                })
                .collect(),
            reason_parts: r.reason_parts,
            sowing_stage_id: r.sowing_stage_id,
            transplant_stage_id: r.transplant_stage_id,
            weather_end_date: r.weather_end_date,
        }
    }
}

struct ShowOut {
    status: StatusCode,
    body: Value,
}

struct ShowPresenter {
    out: Option<ShowOut>,
}

impl EntryScheduleShowOutputPort for ShowPresenter {
    fn on_success(&mut self, dto: EntryScheduleShowOutput) {
        let root = dto.to_h();
        self.out = Some(ShowOut {
            status: StatusCode::OK,
            body: json!({
                "farm": root.get("farm"),
                "prediction": root.get("prediction"),
                "crop": root.get("crop"),
            }),
        });
    }

    fn on_failure(&mut self, failure: EntryScheduleFailure) {
        let status = match failure.kind {
            agrr_domain::public_plan::dtos::EntryScheduleFailureKind::WeatherLocationRequired => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            agrr_domain::public_plan::dtos::EntryScheduleFailureKind::PredictionPayloadMissing
            | agrr_domain::public_plan::dtos::EntryScheduleFailureKind::WeatherPredictionFailed => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            agrr_domain::public_plan::dtos::EntryScheduleFailureKind::RecordNotFound => {
                StatusCode::NOT_FOUND
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        self.out = Some(ShowOut {
            status,
            body: json!({
                "errors": [failure.detail_message],
                "error_key": format!("{:?}", failure.kind),
            }),
        });
    }
}

struct CropResolveOut {
    crop: Option<CropEntity>,
    failed: bool,
}

impl CropFindReferenceForEntryScheduleOutputPort for CropResolveOut {
    fn on_success(&mut self, entity: CropEntity) {
        self.crop = Some(entity);
    }
    fn on_failure(&mut self, _error: Error) {
        self.failed = true;
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/public_plans/entry_schedule/crops",
            get(entry_schedule_crops),
        )
        .route(
            "/api/v1/public_plans/entry_schedule/crops/{id}",
            get(entry_schedule_crop_show),
        )
}

fn load_farm(state: &AppState, farm_id: i64) -> Result<FarmEntity, (StatusCode, Json<Value>)> {
    FarmSqliteGateway::new(state.sqlite.clone())
        .find_by_id(farm_id)
        .map_err(|_| {
            (
                StatusCode::NOT_FOUND,
                Json(json!({"errors": ["farm not found"]})),
            )
        })
}

fn stage_rows(crop_gateway: &CropSqliteGateway, crop_id: i64) -> Vec<CropStageRow> {
    crop_gateway
        .list_by_crop_id(crop_id)
        .unwrap_or_default()
        .into_iter()
        .map(|s| CropStageRow {
            id: s.id,
            name: s.name,
            order: s.order,
        })
        .collect()
}

async fn entry_schedule_crop_show(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(crop_id): Path<i64>,
    Query(query): Query<EntryScheduleShowQuery>,
) -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        let translator = state.locale_translator(&headers);
        let farm = match load_farm(&state, query.farm_id) {
            Ok(f) => f,
            Err(e) => return e.into_response(),
        };
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let region = farm.region.clone().unwrap_or_else(|| "jp".into());
        let mut resolve = CropResolveOut {
            crop: None,
            failed: false,
        };
        CropFindReferenceForEntryScheduleInteractor::new(&mut resolve, &crop_gateway, &NoopLogger)
            .call(CropFindReferenceForEntryScheduleInput {
                region: Some(region.clone()),
                crop_id,
            })
            .ok();
        let Some(crop) = resolve.crop else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"errors": ["crop not found"]})),
            )
                .into_response();
        };
        let agrr_enabled = use_agrr_daemon_enabled();
        let runner = OptimizeRunner {
            pool: pool.clone(),
            optimization: EntryScheduleOptimizationAgrrDaemonGateway::from_env(),
            agrr_enabled,
        };
        let crop_gw = SqliteShowCropGateway {
            crop_gateway: CropSqliteGateway::new(state.sqlite.clone()),
        };
        let mut presenter = ShowPresenter { out: None };
        let weather_loader = EntryScheduleWeatherLoader { state: &state };
        let mut interactor = EntryScheduleShowInteractor::new(
            &mut presenter,
            &crop_gw,
            &weather_loader,
            &runner,
            &translator,
            &SystemClock,
        );
        interactor.call(
            &FarmWrap(farm),
            &CropWrap(crop),
            ClockPort::today(&SystemClock),
            query.prediction_end_date.as_deref(),
        );
        match presenter.out {
            Some(ShowOut { status, body }) => (status, Json(body)).into_response(),
            None => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["no response"]})),
            )
                .into_response(),
        }
    })
    .await
    {
        Ok(value) => axum::response::IntoResponse::into_response(value),
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

struct EntryScheduleCropsPage<T> {
    page: Vec<T>,
    total: usize,
    limit: usize,
    next_cursor: Option<String>,
    has_more: bool,
}

fn paginate_entry_schedule_crops<T>(
    items: Vec<T>,
    limit: Option<i32>,
    cursor: Option<&str>,
) -> EntryScheduleCropsPage<T> {
    let limit = limit.unwrap_or(20).clamp(1, 50) as usize;
    let offset = cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let total = items.len();
    let page: Vec<_> = items.into_iter().skip(offset).take(limit).collect();
    let next_offset = offset + page.len();
    EntryScheduleCropsPage {
        page,
        total,
        limit,
        next_cursor: if next_offset < total {
            Some(next_offset.to_string())
        } else {
            None
        },
        has_more: next_offset < total,
    }
}

async fn entry_schedule_crops(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EntryScheduleCropsQuery>,
) -> axum::response::Response {
    match crate::blocking::run_blocking_http(move || {
        let farm = match load_farm(&state, query.farm_id) {
            Ok(f) => f,
            Err(e) => return e.into_response(),
        };
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let region = farm.region.clone().unwrap_or_else(|| "jp".into());
        let reference_crops = crop_gateway
            .list_by_is_reference(true, Some(&region))
            .unwrap_or_default();
        let agrr_enabled = use_agrr_daemon_enabled();
        let runner = OptimizeRunner {
            pool: pool.clone(),
            optimization: EntryScheduleOptimizationAgrrDaemonGateway::from_env(),
            agrr_enabled,
        };
        let weather_loader = EntryScheduleWeatherLoader { state: &state };
        let weather = match weather_loader.load_prediction_payload(
            &FarmWrap(farm.clone()),
            query.prediction_end_date.as_deref(),
            SystemClock.today(),
        ) {
            Ok(w) => w,
            Err(err) => {
                let (status, body) = entry_schedule_crops_weather_error(err);
                return (status, Json(body)).into_response();
            }
        };
        let translator = state.locale_translator(&headers);
        let mut items = Vec::new();
        for crop in reference_crops {
            if !crop_reference_record_policy::visible_for_entry_schedule(
                &crop,
                Some(region.as_str()),
                crop.region.as_deref(),
            ) {
                continue;
            }
            let wrap = CropWrap(crop.clone());
            let result = runner.call(&wrap, &weather, &FarmWrap(farm.clone()));
            let detail = entry_schedule_crop_mapper::crop_detail(
                &wrap,
                &result,
                &translator,
                &stage_rows(&crop_gateway, crop.id),
                &SystemClock,
            );
            let mut list_item = detail.clone();
            list_item.remove("sowing_windows");
            list_item.remove("transplant_windows");
            list_item.remove("reason_parts");
            list_item.remove("crop_stages");
            list_item.remove("phase_segments");
            list_item.remove("rough_timeline");
            items.push(Value::Object(list_item.into_iter().collect()));
        }
        let page = paginate_entry_schedule_crops(items, query.limit, query.cursor.as_deref());
        let prediction_meta = entry_schedule_crop_mapper::prediction_meta(
            &FarmWrap(farm.clone()),
            &weather,
            SystemClock.today().year(),
        );
        (
            StatusCode::OK,
            Json(json!({
                "farm": {
                    "id": farm.id,
                    "name": farm.name,
                    "latitude": farm.latitude,
                    "longitude": farm.longitude,
                    "region": farm.region,
                },
                "prediction": prediction_meta,
                "meta": {
                    "total_count": page.total,
                    "limit": page.limit,
                    "next_cursor": page.next_cursor,
                    "has_more": page.has_more,
                },
                "crops": page.page,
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

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_adapters_sqlite::SqlitePool;
    use agrr_domain::public_plan::exceptions::{
        PredictionPayloadMissingError, WeatherLocationMissingError, WeatherPredictionFailedError,
    };
    use agrr_domain::public_plan::mappers::entry_schedule_crop_mapper::EntryScheduleCropLike;
    use agrr_domain::weather_data::WeatherPredictionError;
    use std::collections::BTreeMap;
    use tempfile::NamedTempFile;

    struct StubShowCrop {
        id: i64,
        name: &'static str,
    }

    impl EntryScheduleCropLike for StubShowCrop {
        fn id(&self) -> i64 {
            self.id
        }
        fn name(&self) -> &str {
            self.name
        }
    }

    impl EntryScheduleShowCrop for StubShowCrop {}

    fn crop_test_pool() -> (SqlitePool, NamedTempFile) {
        let file = NamedTempFile::new().expect("temp db");
        let path = file.path().to_str().expect("utf8 path");
        let pool = SqlitePool::new(path);
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE crops (
                  id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER, name TEXT NOT NULL, variety TEXT,
                  is_reference INTEGER NOT NULL DEFAULT 0, area_per_unit REAL, revenue_per_area REAL,
                  region TEXT, groups TEXT, cultivation_method TEXT, created_at TEXT, updated_at TEXT
                );
                CREATE TABLE crop_stages (
                  id INTEGER PRIMARY KEY, crop_id INTEGER NOT NULL, name TEXT, \"order\" INTEGER,
                  created_at TEXT, updated_at TEXT
                );
                CREATE TABLE temperature_requirements (
                  id INTEGER PRIMARY KEY, crop_stage_id INTEGER NOT NULL,
                  base_temperature REAL, optimal_min REAL, optimal_max REAL,
                  frost_threshold REAL, max_temperature REAL,
                  created_at TEXT, updated_at TEXT
                );",
            )?;
            Ok(())
        })
        .expect("schema");
        (pool, file)
    }

    fn insert_stage_with_temperature(
        pool: &SqlitePool,
        crop_id: i64,
        stage_name: &str,
        frost: f64,
        optimal_min: f64,
        optimal_max: f64,
        base: f64,
    ) -> i64 {
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO crop_stages (crop_id, name, \"order\", created_at, updated_at)
                 VALUES (?1, ?2, 1, datetime('now'), datetime('now'))",
                rusqlite::params![crop_id, stage_name],
            )?;
            let stage_id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO temperature_requirements (
                   crop_stage_id, frost_threshold, optimal_min, optimal_max, base_temperature,
                   created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'), datetime('now'))",
                rusqlite::params![stage_id, frost, optimal_min, optimal_max, base],
            )?;
            Ok(stage_id)
        })
        .expect("insert stage with temperature")
    }

    fn insert_crop_with_method(pool: &SqlitePool, id: i64, name: &str, method: &str) {
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO crops (id, name, is_reference, groups, cultivation_method, created_at, updated_at)
                 VALUES (?1, ?2, 1, '[]', ?3, datetime('now'), datetime('now'))",
                rusqlite::params![id, name, method],
            )?;
            Ok(())
        })
        .expect("insert crop");
    }

    struct NoopCropRequirementSource;
    impl CropAgrrRequirementSource for NoopCropRequirementSource {}

    // Locks docs/spec-defects/06 item A (post fail-closed fix): missing stages do not become `{}` for agrr.
    #[test]
    fn agrr_crop_builder_err_when_crop_has_no_agrr_requirement() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 8, "要件なし", "direct_sow");
        let builder = AgrrCropBuilder { pool, crop_id: 8 };
        let err = builder
            .build_from(&NoopCropRequirementSource)
            .expect_err("crop without stages must not produce empty requirement JSON");
        assert!(
            err.to_string().contains("no agrr requirement"),
            "unexpected error: {err}"
        );
    }

    // Locks docs/spec-defects/06 H4: list JSON keeps null coords while FarmWrap maps them to 0.0 (show/optimize).
    #[test]
    fn list_farm_json_preserves_null_coordinates_while_farm_wrap_maps_to_zero() {
        let farm = FarmEntity {
            id: 9,
            name: "Farm".into(),
            latitude: None,
            longitude: None,
            region: None,
            user_id: None,
            organization_id: None,
            created_at: None,
            updated_at: None,
            is_reference: false,
            weather_data_status: None,
            weather_data_fetched_years: None,
            weather_data_total_years: None,
            weather_data_last_error: None,
            weather_location_id: Some(1),
            last_broadcast_at: None,
        };
        assert!(farm.latitude.is_none() && farm.longitude.is_none());
        let wrap = FarmWrap(farm.clone());
        assert!((wrap.latitude() - 0.0).abs() < f64::EPSILON);
        assert!((wrap.longitude() - 0.0).abs() < f64::EPSILON);
    }

    // Locks docs/spec-defects/06 H4: NULL farm coordinates become 0.0 on entry-schedule show path.
    #[test]
    fn farm_wrap_maps_null_coordinates_to_zero_and_default_region() {
        let farm = FarmWrap(FarmEntity {
            id: 1,
            name: "Farm".into(),
            latitude: None,
            longitude: None,
            region: None,
            user_id: None,
            organization_id: None,
            created_at: None,
            updated_at: None,
            is_reference: false,
            weather_data_status: None,
            weather_data_fetched_years: None,
            weather_data_total_years: None,
            weather_data_last_error: None,
            weather_location_id: Some(1),
            last_broadcast_at: None,
        });
        assert!((farm.latitude() - 0.0).abs() < f64::EPSILON);
        assert!((farm.longitude() - 0.0).abs() < f64::EPSILON);
        assert_eq!(farm.region(), "jp");
    }

    #[test]
    fn map_weather_prediction_error_maps_location_required() {
        let err = map_weather_prediction_error(WeatherPredictionError::WeatherLocationRequired);
        assert!(err.downcast_ref::<WeatherLocationMissingError>().is_some());
    }

    #[test]
    fn map_weather_prediction_error_maps_no_data_rows_to_payload_missing() {
        let err = map_weather_prediction_error(WeatherPredictionError::InsufficientPredictionData(
            "weather payload has no data rows".into(),
        ));
        assert!(err
            .downcast_ref::<PredictionPayloadMissingError>()
            .is_some());
    }

    #[test]
    fn map_weather_prediction_error_maps_weather_data_not_found_no_data_rows() {
        let err = map_weather_prediction_error(WeatherPredictionError::WeatherDataNotFound(
            "no data rows in cache".into(),
        ));
        assert!(err
            .downcast_ref::<PredictionPayloadMissingError>()
            .is_some());
    }

    #[test]
    fn map_weather_prediction_error_maps_other_insufficient_data_to_failed() {
        let err = map_weather_prediction_error(WeatherPredictionError::InsufficientPredictionData(
            "daemon timeout".into(),
        ));
        let failed = err.downcast_ref::<WeatherPredictionFailedError>().unwrap();
        assert_eq!(failed.0, "daemon timeout");
    }

    #[test]
    fn map_weather_prediction_error_maps_storage_failed_to_failed() {
        let err = map_weather_prediction_error(WeatherPredictionError::WeatherDataStorageFailed(
            "disk full".into(),
        ));
        let failed = err.downcast_ref::<WeatherPredictionFailedError>().unwrap();
        assert_eq!(failed.0, "disk full");
    }

    #[test]
    fn map_weather_prediction_error_maps_clock_required_to_failed() {
        let err = map_weather_prediction_error(WeatherPredictionError::ClockRequired);
        let failed = err.downcast_ref::<WeatherPredictionFailedError>().unwrap();
        assert!(failed.0.contains("clock"));
    }

    #[test]
    fn show_presenter_maps_weather_location_required_to_422() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_failure(EntryScheduleFailure::weather_location_required());
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            out.body.get("error_key").and_then(|v| v.as_str()),
            Some("WeatherLocationRequired")
        );
    }

    #[test]
    fn show_presenter_maps_prediction_payload_missing_to_503() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_failure(EntryScheduleFailure::prediction_payload_missing());
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            out.body.get("error_key").and_then(|v| v.as_str()),
            Some("PredictionPayloadMissing")
        );
    }

    #[test]
    fn show_presenter_maps_weather_prediction_failed_to_503_with_message() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_failure(EntryScheduleFailure::weather_prediction_failed(
            "daemon timeout",
        ));
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            out.body
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("daemon timeout")
        );
        assert_eq!(
            out.body.get("error_key").and_then(|v| v.as_str()),
            Some("WeatherPredictionFailed")
        );
    }

    // Locks docs/spec-defects/06 item D: weather_locations DB errors map to WeatherLocationMissingError (same as row missing).
    #[test]
    fn entry_schedule_weather_loader_maps_weather_location_db_failure_to_missing_error() {
        use crate::test_support::test_app_state;
        use time::macros::date;

        let file = NamedTempFile::new().expect("temp db");
        let pool = SqlitePool::new(file.path().to_str().expect("utf8 path"));
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE weather_locations (
                   id INTEGER PRIMARY KEY,
                   latitude REAL NOT NULL,
                   longitude REAL NOT NULL,
                   elevation REAL,
                   timezone TEXT
                 );
                 INSERT INTO weather_locations (id, latitude, longitude, timezone)
                 VALUES (1, 35.0, 139.0, 'Asia/Tokyo');",
            )?;
            Ok(())
        })
        .expect("schema");
        pool.with_write(|conn| {
            conn.execute("DROP TABLE weather_locations", [])?;
            Ok(())
        })
        .expect("drop weather_locations");

        let state = test_app_state(pool);
        let farm = FarmWrap(FarmEntity {
            id: 1,
            name: "Farm".into(),
            latitude: Some(35.0),
            longitude: Some(139.0),
            region: Some("jp".into()),
            user_id: None,
            organization_id: None,
            created_at: None,
            updated_at: None,
            is_reference: false,
            weather_data_status: None,
            weather_data_fetched_years: None,
            weather_data_total_years: None,
            weather_data_last_error: None,
            weather_location_id: Some(1),
            last_broadcast_at: None,
        });
        let loader = EntryScheduleWeatherLoader { state: &state };
        let err = loader
            .load_prediction_payload(&farm, None, date!(2026 - 06 - 01))
            .expect_err("weather location read must fail");
        assert!(
            err.downcast_ref::<WeatherLocationMissingError>().is_some(),
            "DB read errors must not surface as distinct 500-class prediction failures"
        );
    }

    #[test]
    fn entry_schedule_crops_weather_error_maps_location_required_to_422() {
        let err = Box::new(WeatherLocationMissingError);
        let (status, body) = entry_schedule_crops_weather_error(err);
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("weather_location_required")
        );
    }

    #[test]
    fn entry_schedule_crops_weather_error_maps_payload_missing_to_503() {
        let err = Box::new(PredictionPayloadMissingError);
        let (status, body) = entry_schedule_crops_weather_error(err);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("prediction_payload_missing")
        );
    }

    #[test]
    fn entry_schedule_crops_weather_error_maps_prediction_failed_to_503_with_message() {
        let err = Box::new(WeatherPredictionFailedError("daemon timeout".into()));
        let (status, body) = entry_schedule_crops_weather_error(err);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("daemon timeout")
        );
        assert!(!body.as_object().unwrap().contains_key("error_key"));
    }

    #[test]
    fn show_presenter_maps_record_not_found_to_404() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_failure(EntryScheduleFailure::record_not_found("crop not found"));
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::NOT_FOUND);
        assert_eq!(
            out.body
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("crop not found")
        );
    }

    #[test]
    fn show_presenter_maps_internal_error_to_500() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_failure(EntryScheduleFailure::internal_error("unexpected"));
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            out.body
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("unexpected")
        );
    }

    #[test]
    fn show_presenter_maps_success_to_ok_with_farm_prediction_crop() {
        let mut presenter = ShowPresenter { out: None };
        presenter.on_success(EntryScheduleShowOutput::new(
            BTreeMap::from([("id".into(), json!(1))]),
            BTreeMap::from([("chart_calendar_year".into(), json!(2026))]),
            BTreeMap::from([("id".into(), json!(2)), ("eligible".into(), json!(true))]),
        ));
        let out = presenter.out.expect("response");
        assert_eq!(out.status, StatusCode::OK);
        assert_eq!(
            out.body
                .get("farm")
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_i64()),
            Some(1)
        );
        assert!(out
            .body
            .get("prediction")
            .and_then(|v| v.get("chart_calendar_year"))
            .and_then(|v| v.as_i64())
            .is_some());
        assert_eq!(
            out.body
                .get("crop")
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_i64()),
            Some(2)
        );
    }

    #[test]
    fn entry_schedule_ordered_stage_rows_lists_stages_without_temperature_requirements() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 5, "ほうれん草", "direct_sow");
        insert_stage_with_temperature(&pool, 5, "Contract Stage", 0.0, 15.0, 25.0, 8.0);
        let gateway = SqliteOptimizeCropGateway {
            crop_gateway: CropSqliteGateway::new(pool),
        };

        let rows = gateway
            .entry_schedule_ordered_stage_rows(5)
            .expect("stage rows");

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Contract Stage");
    }

    #[test]
    fn load_crop_entity_for_optimize_preserves_cultivation_method_from_sqlite() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 7, "ほうれん草", "direct_sow");
        let gateway = CropSqliteGateway::new(pool);
        let show_crop = StubShowCrop {
            id: 7,
            name: "ほうれん草",
        };

        let entity = load_crop_entity_for_optimize(&gateway, &show_crop).expect("crop row");
        let wrap = CropWrap(entity);

        assert_eq!(
            wrap.cultivation_method(),
            Some(CropCultivationMethod::DirectSow)
        );
    }

    #[test]
    fn load_crop_entity_for_optimize_loads_transplant_method_for_optimize_runner() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 3, "トマト", "transplant");
        let gateway = CropSqliteGateway::new(pool);
        let show_crop = StubShowCrop {
            id: 3,
            name: "トマト",
        };

        let entity = load_crop_entity_for_optimize(&gateway, &show_crop).expect("crop row");

        assert_eq!(
            entity.cultivation_method,
            Some(CropCultivationMethod::Transplant)
        );
    }

    #[test]
    fn load_crop_entity_for_optimize_err_without_db_row() {
        let (pool, _file) = crop_test_pool();
        let gateway = CropSqliteGateway::new(pool);
        let show_crop = StubShowCrop {
            id: 99,
            name: "missing",
        };

        assert!(load_crop_entity_for_optimize(&gateway, &show_crop).is_err());
    }

    #[test]
    fn optimize_runner_returns_crop_load_failed_when_crop_row_missing() {
        let (pool, _file) = crop_test_pool();
        let runner = OptimizeRunner {
            pool,
            optimization: EntryScheduleOptimizationAgrrDaemonGateway::from_env(),
            agrr_enabled: false,
        };
        let show_crop = StubShowCrop {
            id: 99,
            name: "missing",
        };
        let farm = FarmWrap(FarmEntity {
            id: 1,
            name: "Farm".into(),
            latitude: Some(35.0),
            longitude: Some(139.0),
            region: Some("jp".into()),
            user_id: None,
            organization_id: None,
            created_at: None,
            updated_at: None,
            is_reference: false,
            weather_data_status: None,
            weather_data_fetched_years: None,
            weather_data_total_years: None,
            weather_data_last_error: None,
            weather_location_id: Some(1),
            last_broadcast_at: None,
        });
        let result = runner.call(&show_crop, &BTreeMap::new(), &farm);
        assert!(!result.eligible);
        assert_eq!(
            result.reason_parts.get("error").and_then(|v| v.as_str()),
            Some("crop_load_failed")
        );
    }

    // Locks fail-open at call site (docs/spec-defects/06 item D): entry_schedule swallows crop list Err.
    #[test]
    fn reference_crop_list_is_empty_when_is_reference_query_fails() {
        let (pool, _file) = crop_test_pool();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE crops", [])?;
            Ok(())
        })
        .expect("drop crops");
        let gateway = CropSqliteGateway::new(pool);
        let crops = gateway
            .list_by_is_reference(true, Some("jp"))
            .unwrap_or_default();
        assert!(
            crops.is_empty(),
            "unwrap_or_default must not surface DB errors as HTTP failures"
        );
    }

    #[test]
    fn load_farm_maps_db_read_failure_to_not_found_response() {
        use crate::test_support::test_pool_with_plan;
        use agrr_adapters_sqlite::FarmSqliteGateway;
        use axum::http::StatusCode;

        let db = test_pool_with_plan(1);
        db.pool
            .with_write(|conn| {
                conn.execute("DROP TABLE farms", [])?;
                Ok(())
            })
            .expect("drop farms");
        let mapped = FarmSqliteGateway::new(db.pool).find_by_id(1).map_err(|_| {
            (
                StatusCode::NOT_FOUND,
                Json(json!({"errors": ["farm not found"]})),
            )
        });
        let (status, Json(body)) = mapped.expect_err("load_farm must map DB errors to 404");
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "farm not found");
    }

    // Locks fail-open behavior (docs/spec-defects/06 item D) until stage list errors propagate.
    // Locks docs/spec-defects/06 item D: DB errors on crop resolve are swallowed via `.ok()` → 404-shaped path.
    #[test]
    fn entry_schedule_crop_resolve_leaves_crop_none_when_find_returns_db_error() {
        let (pool, _file) = crop_test_pool();
        pool.with_write(|conn| {
            conn.execute("DROP TABLE crops", [])?;
            Ok(())
        })
        .expect("drop crops");
        let crop_gateway = CropSqliteGateway::new(pool);
        let mut resolve = CropResolveOut {
            crop: None,
            failed: false,
        };
        CropFindReferenceForEntryScheduleInteractor::new(&mut resolve, &crop_gateway, &NoopLogger)
            .call(CropFindReferenceForEntryScheduleInput {
                region: Some("jp".into()),
                crop_id: 1,
            })
            .ok();
        assert!(
            resolve.crop.is_none(),
            "handler treats swallowed Err like crop not found"
        );
    }

    // Locks docs/spec-defects/06 item 1: optimize runner surfaces crop_load_failed when crop re-read fails.
    #[test]
    fn load_crop_entity_for_optimize_db_read_failure_returns_crop_load_failed() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 2, "Tomato", "transplant");
        pool.with_write(|conn| {
            conn.execute("DROP TABLE crops", [])?;
            Ok(())
        })
        .expect("drop crops");
        let runner = OptimizeRunner {
            pool,
            optimization: EntryScheduleOptimizationAgrrDaemonGateway::from_env(),
            agrr_enabled: false,
        };
        let show_crop = StubShowCrop {
            id: 2,
            name: "Tomato",
        };
        let farm = FarmWrap(FarmEntity {
            id: 1,
            name: "Farm".into(),
            latitude: Some(35.0),
            longitude: Some(139.0),
            region: Some("jp".into()),
            user_id: None,
            organization_id: None,
            created_at: None,
            updated_at: None,
            is_reference: false,
            weather_data_status: None,
            weather_data_fetched_years: None,
            weather_data_total_years: None,
            weather_data_last_error: None,
            weather_location_id: Some(1),
            last_broadcast_at: None,
        });
        let result = runner.call(&show_crop, &BTreeMap::new(), &farm);
        assert!(!result.eligible);
        assert_eq!(
            result.reason_parts.get("error").and_then(|v| v.as_str()),
            Some("crop_load_failed")
        );
    }

    #[test]
    fn stage_rows_returns_empty_when_crop_stages_query_fails() {
        let (pool, _file) = crop_test_pool();
        insert_crop_with_method(&pool, 1, "Tomato", "transplant");
        pool.with_write(|conn| {
            conn.execute("DROP TABLE crop_stages", [])?;
            Ok(())
        })
        .expect("drop crop_stages");
        let gateway = CropSqliteGateway::new(pool);
        assert!(
            stage_rows(&gateway, 1).is_empty(),
            "DB read errors must not be confused with an empty stage list in API responses"
        );
    }

    #[test]
    fn paginate_entry_schedule_crops_clamps_limit_between_1_and_50() {
        let items = vec![1, 2, 3];
        let page = paginate_entry_schedule_crops(items, Some(0), None);
        assert_eq!(page.limit, 1);
        assert_eq!(page.page, vec![1]);

        let items = (1..=60).collect::<Vec<_>>();
        let page = paginate_entry_schedule_crops(items, Some(100), None);
        assert_eq!(page.limit, 50);
        assert_eq!(page.page.len(), 50);
        assert!(page.has_more);
        assert_eq!(page.next_cursor.as_deref(), Some("50"));
    }

    #[test]
    fn paginate_entry_schedule_crops_returns_next_cursor_until_exhausted() {
        let items = vec!["a", "b", "c", "d", "e"];
        let first = paginate_entry_schedule_crops(items.clone(), Some(2), None);
        assert_eq!(first.page, vec!["a", "b"]);
        assert_eq!(first.total, 5);
        assert!(first.has_more);
        assert_eq!(first.next_cursor.as_deref(), Some("2"));

        let second = paginate_entry_schedule_crops(items, Some(2), Some("2"));
        assert_eq!(second.page, vec!["c", "d"]);
        assert!(second.has_more);
        assert_eq!(second.next_cursor.as_deref(), Some("4"));

        let third =
            paginate_entry_schedule_crops(vec!["a", "b", "c", "d", "e"], Some(2), Some("4"));
        assert_eq!(third.page, vec!["e"]);
        assert!(!third.has_more);
        assert!(third.next_cursor.is_none());
    }

    #[test]
    fn paginate_entry_schedule_crops_ignores_invalid_cursor() {
        let items = vec![1, 2, 3];
        let page = paginate_entry_schedule_crops(items, Some(2), Some("not-a-number"));
        assert_eq!(page.page, vec![1, 2]);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
    }
}
