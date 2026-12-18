//! `POST/GET/PATCH/DELETE /api/v1/plans/{plan_id}/work_records` — work record CRUD (P4).

use std::collections::BTreeMap;

use crate::adapters::SystemClock;
use crate::api_error::single_failure;
use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use crate::work_record_climate_snapshot::WorkRecordClimateSnapshotService;
use crate::work_record_photos::load_photos_json_for_records;
use agrr_adapters_sqlite::{
    CultivationPlanSqliteGateway, TaskScheduleItemLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway, WorkRecordPhotoSqliteGateway, WorkRecordSqliteGateway,
};
use agrr_domain::field_cultivation::dtos::{
    FieldCultivationClimateFailure, FieldCultivationClimateFailureReason,
};
use agrr_domain::work_record::dtos::{WorkRecordDestroyOutput, WorkRecordRead};
use agrr_domain::work_record::interactors::{
    WorkRecordCreateInteractor, WorkRecordDestroyInteractor, WorkRecordListInteractor,
    WorkRecordUpdateInteractor,
};
use agrr_domain::work_record::ports::{
    DestroyFailure, WorkRecordCreateOutputPort, WorkRecordDestroyOutputPort,
    WorkRecordListOutputPort, WorkRecordUpdateOutputPort,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, patch},
    Json, Router,
};
use axum_extra::extract::cookie::CookieJar;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use time::format_description::well_known::Iso8601;
use time::{Date, OffsetDateTime};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/plans/{plan_id}/work_records",
            get(list_work_records).post(create_work_record),
        )
        .route(
            "/api/v1/plans/{plan_id}/work_records/{id}",
            patch(update_work_record).delete(destroy_work_record),
        )
}

#[derive(Deserialize)]
struct WorkRecordBody {
    work_record: BTreeMap<String, Value>,
}

type QueryParams = BTreeMap<String, String>;

struct CreatePresenter {
    body: Option<MutationOutcome<WorkRecordRead>>,
}

struct ListPresenter {
    body: Option<ListOutcome>,
}

struct UpdatePresenter {
    body: Option<MutationOutcome<WorkRecordRead>>,
}

struct DestroyPresenter {
    body: Option<DestroyOutcome>,
}

enum MutationOutcome<T> {
    Success(T),
    NotFound,
    RecordInvalid(BTreeMap<String, Vec<String>>),
    Stale,
    SnapshotUnavailable(FieldCultivationClimateFailure),
}

enum ListOutcome {
    Success(Vec<WorkRecordRead>),
    NotFound,
    RecordInvalid(BTreeMap<String, Vec<String>>),
}

enum DestroyOutcome {
    Success(Value),
    NotFound,
    RecordInvalid(BTreeMap<String, Vec<String>>),
    Failure(String),
}

impl WorkRecordCreateOutputPort for CreatePresenter {
    fn on_success(&mut self, record: WorkRecordRead) {
        self.body = Some(MutationOutcome::Success(record));
    }

    fn on_record_invalid(
        &mut self,
        errors: BTreeMap<String, Vec<String>>,
        _fallback_message: &str,
    ) {
        self.body = Some(MutationOutcome::RecordInvalid(errors));
    }

    fn on_not_found(&mut self) {
        self.body = Some(MutationOutcome::NotFound);
    }

    fn on_climate_snapshot_unavailable(&mut self, failure: FieldCultivationClimateFailure) {
        self.body = Some(MutationOutcome::SnapshotUnavailable(failure));
    }
}

impl WorkRecordListOutputPort for ListPresenter {
    fn on_success(&mut self, records: Vec<WorkRecordRead>) {
        self.body = Some(ListOutcome::Success(records));
    }

    fn on_record_invalid(
        &mut self,
        errors: BTreeMap<String, Vec<String>>,
        _fallback_message: &str,
    ) {
        self.body = Some(ListOutcome::RecordInvalid(errors));
    }

    fn on_not_found(&mut self) {
        self.body = Some(ListOutcome::NotFound);
    }
}

impl WorkRecordUpdateOutputPort for UpdatePresenter {
    fn on_success(&mut self, record: WorkRecordRead) {
        self.body = Some(MutationOutcome::Success(record));
    }

    fn on_record_invalid(
        &mut self,
        errors: BTreeMap<String, Vec<String>>,
        _fallback_message: &str,
    ) {
        self.body = Some(MutationOutcome::RecordInvalid(errors));
    }

    fn on_not_found(&mut self) {
        self.body = Some(MutationOutcome::NotFound);
    }

    fn on_stale_update(&mut self) {
        self.body = Some(MutationOutcome::Stale);
    }

    fn on_climate_snapshot_unavailable(&mut self, failure: FieldCultivationClimateFailure) {
        self.body = Some(MutationOutcome::SnapshotUnavailable(failure));
    }
}

impl WorkRecordDestroyOutputPort for DestroyPresenter {
    fn on_success(&mut self, output: WorkRecordDestroyOutput) {
        self.body = Some(DestroyOutcome::Success(output.undo));
    }

    fn on_failure(&mut self, error: DestroyFailure) {
        match error {
            DestroyFailure::Error(e) => {
                self.body = Some(DestroyOutcome::Failure(e.message));
            }
        }
    }

    fn on_record_invalid(
        &mut self,
        errors: BTreeMap<String, Vec<String>>,
        _fallback_message: &str,
    ) {
        self.body = Some(DestroyOutcome::RecordInvalid(errors));
    }

    fn on_not_found(&mut self) {
        self.body = Some(DestroyOutcome::NotFound);
    }
}

fn unauthorized() -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"errors": ["unauthorized"]})),
    )
}

fn not_found() -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"errors": ["plans.errors.not_found"]})),
    )
}

fn record_invalid(errors: BTreeMap<String, Vec<String>>) -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({"errors": errors_map_to_json(&errors)})),
    )
}

fn internal_error() -> (StatusCode, Json<Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"errors": ["internal"]})),
    )
}

fn climate_snapshot_unavailable_response(
    failure: FieldCultivationClimateFailure,
) -> (StatusCode, Json<Value>) {
    let (status, error_key, error_code) = match failure.reason {
        FieldCultivationClimateFailureReason::ProgressDaemonUnavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "api.errors.climate_progress_daemon_unavailable",
            "progress_daemon_unavailable",
        ),
        FieldCultivationClimateFailureReason::ProgressExecutionFailed => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "api.errors.climate_progress_execution_failed",
            "progress_execution_failed",
        ),
        FieldCultivationClimateFailureReason::ProgressResultInvalid => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "api.errors.climate_progress_result_invalid",
            "progress_result_invalid",
        ),
        FieldCultivationClimateFailureReason::CropRequirementIncomplete => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "api.errors.climate_crop_requirement_incomplete",
            "crop_requirement_incomplete",
        ),
    };
    (
        status,
        Json(json!({
            "success": false,
            "errors": [error_key],
            "error_code": error_code,
        })),
    )
}

fn errors_map_to_json(errors: &BTreeMap<String, Vec<String>>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, messages) in errors {
        map.insert(key.clone(), json!(messages));
    }
    map
}

fn format_date(date: Date) -> String {
    date.format(&Iso8601::DATE)
        .unwrap_or_else(|_| date.to_string())
}

fn format_datetime(dt: OffsetDateTime) -> String {
    dt.format(&Iso8601::DEFAULT)
        .unwrap_or_else(|_| dt.to_string())
}

fn format_decimal(amount: Option<Decimal>) -> Option<String> {
    amount.map(|d| d.to_string())
}

fn work_record_to_json(record: WorkRecordRead, photos: Vec<Value>) -> Value {
    json!({
        "id": record.id,
        "cultivation_plan_id": record.cultivation_plan_id,
        "field_cultivation_id": record.field_cultivation_id,
        "task_schedule_item_id": record.task_schedule_item_id,
        "agricultural_task_id": record.agricultural_task_id,
        "fertilize_id": record.fertilize_id,
        "pesticide_id": record.pesticide_id,
        "name": record.name,
        "task_type": record.task_type,
        "actual_date": format_date(record.actual_date),
        "amount": format_decimal(record.amount),
        "amount_unit": record.amount_unit,
        "time_spent_minutes": record.time_spent_minutes,
        "notes": record.notes,
        "gdd_at_actual": record.gdd_at_actual,
        "weather_snapshot": record.weather_snapshot,
        "field_name": record.field_name,
        "crop_name": record.crop_name,
        "created_at": format_datetime(record.created_at),
        "updated_at": format_datetime(record.updated_at),
        "task_schedule_item": record.task_schedule_item.map(|item| json!({
            "id": item.id,
            "name": item.name,
            "scheduled_date": item.scheduled_date.map(format_date),
        })),
        "photos": photos,
    })
}

/// Update responses attach photos after persist; DB errors must not fail the mutation (fail-open).
fn photos_for_mutation_response(
    load: Result<BTreeMap<i64, Vec<Value>>, Box<dyn std::error::Error + Send + Sync>>,
    record_id: i64,
) -> Vec<Value> {
    load.ok()
        .and_then(|map| map.get(&record_id).cloned())
        .unwrap_or_default()
}

fn map_mutation_outcome<T>(
    outcome: Option<MutationOutcome<T>>,
    success: impl FnOnce(T) -> Value,
    success_status: StatusCode,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    match outcome {
        Some(MutationOutcome::Success(record)) => Ok((success_status, Json(success(record)))),
        Some(MutationOutcome::NotFound) => Err(not_found()),
        Some(MutationOutcome::RecordInvalid(errors)) => Err(record_invalid(errors)),
        Some(MutationOutcome::Stale) => Err(stale_conflict()),
        Some(MutationOutcome::SnapshotUnavailable(failure)) => {
            Err(climate_snapshot_unavailable_response(failure))
        }
        None => Err(internal_error()),
    }
}

fn map_destroy_outcome(
    outcome: Option<DestroyOutcome>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match outcome {
        Some(DestroyOutcome::Success(undo)) => Ok(Json(undo)),
        Some(DestroyOutcome::NotFound) => Err(not_found()),
        Some(DestroyOutcome::RecordInvalid(errors)) => Err(record_invalid(errors)),
        Some(DestroyOutcome::Failure(message)) => Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"errors": [message]})),
        )),
        None => Err(internal_error()),
    }
}

fn stale_conflict() -> (StatusCode, Json<Value>) {
    (StatusCode::CONFLICT, Json(single_failure("stale_record")))
}

async fn create_work_record(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(plan_id): Path<i64>,
    Json(body): Json<WorkRecordBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|_| unauthorized())?;

        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let work_record_gateway = WorkRecordSqliteGateway::new(pool.clone());
        let item_lookup = TaskScheduleItemLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let climate_snapshot = WorkRecordClimateSnapshotService::from_state(&state);
        let clock = SystemClock;
        let mut presenter = CreatePresenter { body: None };

        let mut interactor = WorkRecordCreateInteractor::new(
            &mut presenter,
            &plan_gateway,
            &work_record_gateway,
            &item_lookup,
            &climate_snapshot,
            &clock,
            &scope_gateway,
        );
        interactor
            .call_rescuing(user_id, plan_id, &body.work_record)
            .map_err(|_| internal_error())?;

        map_mutation_outcome(
            presenter.body,
            |record| {
                let photos = vec![];
                json!({"work_record": work_record_to_json(record, photos)})
            },
            StatusCode::CREATED,
        )
    })
    .await
}

async fn list_work_records(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(plan_id): Path<i64>,
    Query(query): Query<QueryParams>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|_| unauthorized())?;

        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let work_record_gateway = WorkRecordSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let mut presenter = ListPresenter { body: None };

        let mut interactor = WorkRecordListInteractor::new(
            &mut presenter,
            &plan_gateway,
            &work_record_gateway,
            &scope_gateway,
        );
        interactor
            .call_rescuing(user_id, plan_id, &query)
            .map_err(|_| internal_error())?;

        match presenter.body {
            Some(ListOutcome::Success(records)) => {
                let record_ids: Vec<i64> = records.iter().map(|r| r.id).collect();
                let photo_gateway = WorkRecordPhotoSqliteGateway::new(state.sqlite.clone());
                let photos_by_record =
                    load_photos_json_for_records(&photo_gateway, plan_id, &record_ids)
                        .map_err(|_| internal_error())?;
                let items: Vec<Value> = records
                    .into_iter()
                    .map(|record| {
                        let photos = photos_by_record
                            .get(&record.id)
                            .cloned()
                            .unwrap_or_default();
                        work_record_to_json(record, photos)
                    })
                    .collect();
                Ok(Json(json!({"work_records": items})))
            }
            Some(ListOutcome::NotFound) => Err(not_found()),
            Some(ListOutcome::RecordInvalid(errors)) => Err(record_invalid(errors)),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn update_work_record(
    State(state): State<AppState>,
    jar: CookieJar,
    Path((plan_id, record_id)): Path<(i64, i64)>,
    Json(body): Json<WorkRecordBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|_| unauthorized())?;

        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let work_record_gateway = WorkRecordSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let climate_snapshot = WorkRecordClimateSnapshotService::from_state(&state);
        let clock = SystemClock;
        let mut presenter = UpdatePresenter { body: None };

        let mut interactor = WorkRecordUpdateInteractor::new(
            &mut presenter,
            &plan_gateway,
            &work_record_gateway,
            &climate_snapshot,
            &clock,
            &scope_gateway,
        );
        interactor
            .call_rescuing(user_id, plan_id, record_id, &body.work_record)
            .map_err(|_| internal_error())?;

        map_mutation_outcome(
            presenter.body,
            |record| {
                let photo_gateway = WorkRecordPhotoSqliteGateway::new(state.sqlite.clone());
                let photos = photos_for_mutation_response(
                    load_photos_json_for_records(&photo_gateway, plan_id, &[record.id]),
                    record.id,
                );
                json!({"work_record": work_record_to_json(record, photos)})
            },
            StatusCode::OK,
        )
        .map(|(_, json)| json)
    })
    .await
}

async fn destroy_work_record(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path((plan_id, record_id)): Path<(i64, i64)>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|_| unauthorized())?;

        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let work_record_gateway = WorkRecordSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = state.locale_translator(&headers);
        let mut presenter = DestroyPresenter { body: None };

        let mut interactor = WorkRecordDestroyInteractor::new(
            &mut presenter,
            &plan_gateway,
            &work_record_gateway,
            &translator,
            &scope_gateway,
        );
        interactor
            .call_rescuing(user_id, plan_id, record_id)
            .map_err(|_| internal_error())?;

        map_destroy_outcome(presenter.body)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::field_cultivation::dtos::{
        FieldCultivationClimateFailure, FieldCultivationClimateFailureReason,
    };

    // Locks docs/spec-defects/06 H9: work record create/update map typed climate failures to errors-array HTTP.
    #[test]
    fn climate_snapshot_unavailable_response_maps_progress_daemon_unavailable_to_503() {
        let (status, body) =
            climate_snapshot_unavailable_response(FieldCultivationClimateFailure::new(
                FieldCultivationClimateFailureReason::ProgressDaemonUnavailable,
                "daemon down",
            ));
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.climate_progress_daemon_unavailable")
        );
        assert_eq!(
            body.get("error_code").and_then(|v| v.as_str()),
            Some("progress_daemon_unavailable")
        );
        assert_eq!(body.get("success").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    fn climate_snapshot_unavailable_response_omits_legacy_error_and_message_keys() {
        let (_, body) = climate_snapshot_unavailable_response(FieldCultivationClimateFailure::new(
            FieldCultivationClimateFailureReason::CropRequirementIncomplete,
            "missing stages",
        ));
        assert!(body.get("error").is_none());
        assert!(body.get("message").is_none());
    }

    #[test]
    fn map_mutation_outcome_maps_snapshot_unavailable_to_climate_http_response() {
        let failure = FieldCultivationClimateFailure::new(
            FieldCultivationClimateFailureReason::ProgressDaemonUnavailable,
            "daemon down",
        );
        let result = map_mutation_outcome(
            Some(MutationOutcome::<WorkRecordRead>::SnapshotUnavailable(
                failure,
            )),
            |_: WorkRecordRead| json!({"ignored": true}),
            StatusCode::CREATED,
        );
        let err = result.expect_err("climate failure must not return success JSON");
        assert_eq!(err.0, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.climate_progress_daemon_unavailable")
        );
    }

    // Locks docs/spec-defects/06 §2.4: work record update still returns 200 with empty photos when photo load fails.
    #[test]
    fn photos_for_mutation_response_empty_when_load_errors() {
        let photos = photos_for_mutation_response(Err("db unavailable".into()), 42);
        assert!(photos.is_empty());
    }

    #[test]
    fn photos_for_mutation_response_returns_record_photos_on_success() {
        let mut map = BTreeMap::new();
        map.insert(42_i64, vec![json!({"id": 7})]);
        let photos = photos_for_mutation_response(Ok(map), 42);
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].get("id").and_then(|v| v.as_i64()), Some(7));
    }

    #[test]
    fn photos_for_mutation_response_empty_when_record_missing_from_map() {
        let photos = photos_for_mutation_response(Ok(BTreeMap::new()), 42);
        assert!(photos.is_empty());
    }

    #[test]
    fn map_mutation_outcome_maps_stale_to_409_stale_record() {
        let result = map_mutation_outcome(
            Some(MutationOutcome::<WorkRecordRead>::Stale),
            |_: WorkRecordRead| json!({"ignored": true}),
            StatusCode::OK,
        );
        let err = result.expect_err("stale update must not return success JSON");
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("stale_record")
        );
    }

    #[test]
    fn climate_snapshot_unavailable_response_maps_progress_execution_failed_to_500() {
        let (status, body) =
            climate_snapshot_unavailable_response(FieldCultivationClimateFailure::new(
                FieldCultivationClimateFailureReason::ProgressExecutionFailed,
                "agrr failed",
            ));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.climate_progress_execution_failed")
        );
        assert_eq!(
            body.get("error_code").and_then(|v| v.as_str()),
            Some("progress_execution_failed")
        );
    }

    #[test]
    fn climate_snapshot_unavailable_response_maps_crop_requirement_incomplete_to_422() {
        let (status, body) =
            climate_snapshot_unavailable_response(FieldCultivationClimateFailure::new(
                FieldCultivationClimateFailureReason::CropRequirementIncomplete,
                "missing stages",
            ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.climate_crop_requirement_incomplete")
        );
        assert_eq!(
            body.get("error_code").and_then(|v| v.as_str()),
            Some("crop_requirement_incomplete")
        );
    }

    #[test]
    fn climate_snapshot_unavailable_response_maps_progress_result_invalid_to_500() {
        let (status, body) =
            climate_snapshot_unavailable_response(FieldCultivationClimateFailure::new(
                FieldCultivationClimateFailureReason::ProgressResultInvalid,
                "empty progress records",
            ));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            body.get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.climate_progress_result_invalid")
        );
        assert_eq!(
            body.get("error_code").and_then(|v| v.as_str()),
            Some("progress_result_invalid")
        );
    }

    #[test]
    fn map_mutation_outcome_maps_not_found_to_plan_not_found() {
        let result = map_mutation_outcome(
            Some(MutationOutcome::<WorkRecordRead>::NotFound),
            |_: WorkRecordRead| json!({"ignored": true}),
            StatusCode::OK,
        );
        let err = result.expect_err("not found must not return success JSON");
        assert_eq!(err.0, StatusCode::NOT_FOUND);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("plans.errors.not_found")
        );
    }

    #[test]
    fn map_mutation_outcome_maps_record_invalid_to_field_errors() {
        let errors = BTreeMap::from([("name".into(), vec!["blank".into()])]);
        let result = map_mutation_outcome(
            Some(MutationOutcome::<WorkRecordRead>::RecordInvalid(errors)),
            |_: WorkRecordRead| json!({"ignored": true}),
            StatusCode::CREATED,
        );
        let err = result.expect_err("validation failure must not return success JSON");
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get("name"))
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("blank")
        );
    }

    #[test]
    fn map_mutation_outcome_maps_missing_presenter_to_internal_error() {
        let result = map_mutation_outcome(
            None,
            |_: WorkRecordRead| json!({"ignored": true}),
            StatusCode::OK,
        );
        let err = result.expect_err("missing presenter must not return success JSON");
        assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("internal")
        );
    }

    #[test]
    fn map_mutation_outcome_returns_success_status_and_json() {
        let result = map_mutation_outcome(
            Some(MutationOutcome::Success(WorkRecordRead {
                id: 1,
                cultivation_plan_id: 2,
                field_cultivation_id: None,
                task_schedule_item_id: None,
                agricultural_task_id: None,
                fertilize_id: None,
                pesticide_id: None,
                name: "task".into(),
                task_type: None,
                actual_date: time::Date::from_calendar_date(2026, time::Month::January, 1).unwrap(),
                amount: None,
                amount_unit: None,
                time_spent_minutes: None,
                notes: None,
                gdd_at_actual: None,
                weather_snapshot: None,
                created_at: time::OffsetDateTime::UNIX_EPOCH,
                updated_at: time::OffsetDateTime::UNIX_EPOCH,
                field_name: None,
                crop_name: None,
                task_schedule_item: None,
            })),
            |_| json!({"work_record": {"id": 1}}),
            StatusCode::CREATED,
        );
        let (status, Json(body)) = result.expect("success path must return JSON");
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["work_record"]["id"], 1);
    }

    // Locks destroy HTTP mapping (07 errors-array contract): domain failures vs validation vs not found.
    #[test]
    fn map_destroy_outcome_maps_destroy_failure_to_422_errors_array() {
        let err = map_destroy_outcome(Some(DestroyOutcome::Failure(
            "api.errors.work_record_destroy_blocked".into(),
        )))
        .expect_err("destroy failure must not return undo JSON");
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("api.errors.work_record_destroy_blocked")
        );
    }

    #[test]
    fn map_destroy_outcome_maps_not_found_to_plan_not_found() {
        let err = map_destroy_outcome(Some(DestroyOutcome::NotFound))
            .expect_err("not found must not return undo JSON");
        assert_eq!(err.0, StatusCode::NOT_FOUND);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("plans.errors.not_found")
        );
    }

    #[test]
    fn map_destroy_outcome_returns_undo_json_on_success() {
        let undo = json!({"undo": {"work_record_id": 9}});
        let Json(body) = map_destroy_outcome(Some(DestroyOutcome::Success(undo.clone())))
            .expect("success must return undo payload");
        assert_eq!(body, undo);
    }

    #[test]
    fn map_destroy_outcome_maps_record_invalid_to_field_errors() {
        let mut errors = BTreeMap::new();
        errors.insert("base".into(), vec!["cannot destroy".into()]);
        let err = map_destroy_outcome(Some(DestroyOutcome::RecordInvalid(errors)))
            .expect_err("validation must not return undo JSON");
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.1 .0["errors"]["base"][0], "cannot destroy");
    }

    #[test]
    fn map_destroy_outcome_maps_missing_presenter_to_internal_error() {
        let err =
            map_destroy_outcome(None).expect_err("missing presenter must not return undo JSON");
        assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            err.1
                .get("errors")
                .and_then(|v| v.get(0))
                .and_then(|v| v.as_str()),
            Some("internal")
        );
    }
}
