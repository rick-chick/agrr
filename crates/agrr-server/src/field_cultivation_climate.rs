//! `GET .../field_cultivations/:id/climate_data` — domain interactor wiring.

use crate::adapters::{PassthroughTranslator, StderrLogger, SystemClock};
use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use agrr_adapters_agrr::FieldCultivationClimateAgrrGateway;
use agrr_adapters_sqlite::{
    FieldCultivationClimateSourceSqliteGateway, FieldCultivationCropSqliteGateway,
    FieldCultivationWeatherDataFromStorageGateway, UserLookupSqliteGateway,
};
use agrr_domain::field_cultivation::dtos::{
    FieldCultivationClimateDataInput, FieldCultivationClimateDataOutput,
};
use agrr_domain::field_cultivation::dtos::{
    FieldCultivationClimateFailure, FieldCultivationClimateFailureReason,
};
use agrr_domain::field_cultivation::interactors::FieldCultivationClimateDataInteractor;
use agrr_domain::field_cultivation::ports::{
    FieldCultivationClimateDataInputPort, FieldCultivationClimateDataOutputPort,
};
use agrr_domain::shared::dtos::Error;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json, Router,
};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde_json::{json, Value};

struct ClimatePresenter {
    body: Option<ClimateOutcome>,
}

enum ClimateOutcome {
    Success(FieldCultivationClimateDataOutput),
    Error(String),
    Failure(FieldCultivationClimateFailure),
}

impl FieldCultivationClimateDataOutputPort for ClimatePresenter {
    fn present(&mut self, data: FieldCultivationClimateDataOutput) {
        self.body = Some(ClimateOutcome::Success(data));
    }

    fn on_error(&mut self, error: Error) {
        self.body = Some(ClimateOutcome::Error(error.message));
    }

    fn on_failure(&mut self, failure: FieldCultivationClimateFailure) {
        self.body = Some(ClimateOutcome::Failure(failure));
    }
}

fn climate_failure_response(failure: FieldCultivationClimateFailure) -> (StatusCode, Json<Value>) {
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

#[derive(Deserialize)]
pub struct ClimateQuery {
    display_start_date: Option<String>,
    display_end_date: Option<String>,
}

fn status_for_message(message: &str) -> StatusCode {
    let m = message.to_lowercase();
    if m.contains("栽培期間") || m.contains("cultivation period") || m.contains("start_date") {
        return StatusCode::BAD_REQUEST;
    }
    if m.contains("not found")
        || m.contains("missing")
        || m.contains("weather")
        || m.contains("crop")
        || m.contains("field cultivation")
    {
        return StatusCode::NOT_FOUND;
    }
    StatusCode::INTERNAL_SERVER_ERROR
}

fn success_json(dto: FieldCultivationClimateDataOutput) -> Value {
    json!({
        "success": true,
        "field_cultivation": dto.field_cultivation,
        "farm": dto.farm,
        "crop_requirements": dto.crop_requirements,
        "weather_data": dto.weather_data,
        "gdd_data": dto.gdd_data,
        "stages": dto.stages,
    })
}

pub fn climate_routes(private: bool) -> Router<AppState> {
    if private {
        Router::new().route(
            "/api/v1/plans/field_cultivations/{id}/climate_data",
            axum::routing::get(private_climate_data),
        )
    } else {
        Router::new().route(
            "/api/v1/public_plans/field_cultivations/{id}/climate_data",
            axum::routing::get(public_climate_data),
        )
    }
}

async fn private_climate_data(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(id): Path<i64>,
    Query(query): Query<ClimateQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(json!({"success": false, "errors": ["unauthorized"]})),
            )
        })?;
        run_climate_data(&state, Some(user_id), id, query)
    })
    .await
}

async fn public_climate_data(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<ClimateQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || run_climate_data(&state, None, id, query))
        .await
}

fn run_climate_data(
    state: &AppState,
    user_id: Option<i64>,
    field_cultivation_id: i64,
    query: ClimateQuery,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let pool = state.sqlite.clone();
    let db_path = pool.database_path();
    let weather_data =
        FieldCultivationWeatherDataFromStorageGateway::new(state.weather_data.as_ref());
    let climate_source = FieldCultivationClimateSourceSqliteGateway::new(db_path);
    let crop_gateway = FieldCultivationCropSqliteGateway::new(pool.clone());
    let agrr = FieldCultivationClimateAgrrGateway::from_env();
    let user_lookup = UserLookupSqliteGateway::new(pool);
    let logger = StderrLogger;
    let translator = PassthroughTranslator;
    let clock = SystemClock;
    let mut presenter = ClimatePresenter { body: None };
    let mut interactor = FieldCultivationClimateDataInteractor::new(
        &mut presenter,
        &logger,
        user_id,
        if user_id.is_some() {
            Some(&user_lookup as &dyn agrr_domain::shared::gateways::UserLookupGateway)
        } else {
            None
        },
        &climate_source,
        &crop_gateway,
        &weather_data,
        state.predicted_weather.store.as_ref(),
        &agrr,
        &clock,
        &translator,
    );

    let input = FieldCultivationClimateDataInput {
        field_cultivation_id,
        display_start_date: query.display_start_date,
        display_end_date: query.display_end_date,
    };
    interactor.call(input).map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"success": false, "errors": [e.to_string()]})),
        )
    })?;

    match presenter.body {
        Some(ClimateOutcome::Success(dto)) => Ok(Json(success_json(dto))),
        Some(ClimateOutcome::Error(msg)) => Err((
            status_for_message(&msg),
            Json(json!({"success": false, "errors": [msg]})),
        )),
        Some(ClimateOutcome::Failure(failure)) => Err(climate_failure_response(failure)),
        None => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"success": false, "errors": ["no response"]})),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::field_cultivation::dtos::{
        FieldCultivationClimateFailure, FieldCultivationClimateFailureReason,
    };

    #[test]
    fn climate_failure_response_maps_progress_daemon_unavailable_to_503() {
        let (status, body) = climate_failure_response(FieldCultivationClimateFailure::new(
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
    fn climate_failure_response_maps_crop_requirement_incomplete_to_422() {
        let (status, body) = climate_failure_response(FieldCultivationClimateFailure::new(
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
    fn climate_failure_response_maps_progress_execution_failed_to_500() {
        let (status, body) = climate_failure_response(FieldCultivationClimateFailure::new(
            FieldCultivationClimateFailureReason::ProgressExecutionFailed,
            "agrr failed",
        ));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            body.get("error_code").and_then(|v| v.as_str()),
            Some("progress_execution_failed")
        );
    }

    #[test]
    fn climate_failure_response_omits_legacy_error_and_message_keys() {
        let (_, body) = climate_failure_response(FieldCultivationClimateFailure::new(
            FieldCultivationClimateFailureReason::ProgressResultInvalid,
            "bad payload",
        ));
        assert!(body.get("error").is_none());
        assert!(body.get("message").is_none());
    }

    #[test]
    fn climate_failure_response_maps_progress_result_invalid_to_500() {
        let (status, body) = climate_failure_response(FieldCultivationClimateFailure::new(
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

    // Locks legacy `on_error` path until typed failures replace string-based status (docs/spec-defects/05 §3.A-6).
    #[test]
    fn status_for_message_maps_cultivation_period_errors_to_400() {
        assert_eq!(
            status_for_message("missing cultivation period for field"),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            status_for_message("栽培期間が未設定です"),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            status_for_message("invalid start_date on field cultivation"),
            StatusCode::BAD_REQUEST
        );
    }

    #[test]
    fn status_for_message_treats_no_cultivation_period_key_as_500() {
        assert_eq!(
            status_for_message("api.errors.no_cultivation_period"),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn status_for_message_maps_not_found_phrases_to_404() {
        assert_eq!(
            status_for_message("field cultivation not found"),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            status_for_message("api.errors.weather_missing"),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn status_for_message_defaults_unknown_messages_to_500() {
        assert_eq!(
            status_for_message("api.errors.climate_progress_unavailable"),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            status_for_message("Forbidden"),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
