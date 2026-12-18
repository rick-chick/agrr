//! `GET /api/v1/plans/field_cultivations/{id}` — private plan field cultivation show (P6).

use crate::public_plan_session::extract_public_plan_session;
use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use agrr_adapters_sqlite::{FieldCultivationClimateSourceSqliteGateway, UserLookupSqliteGateway};
use agrr_domain::field_cultivation::dtos::FieldCultivationApiSummary;
use agrr_domain::field_cultivation::dtos::FieldCultivationApiUpdateInput;
use agrr_domain::field_cultivation::interactors::FieldCultivationShowInteractor;
use agrr_domain::field_cultivation::interactors::FieldCultivationUpdateInteractor;
use agrr_domain::field_cultivation::ports::FieldCultivationApiShowOutputPort;
use agrr_domain::field_cultivation::ports::{
    FieldCultivationApiUpdateOutputPort, FieldCultivationUpdateFailure,
};
use agrr_domain::shared::dtos::Error;
use agrr_domain::shared::exceptions::RecordNotFoundError;
use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    routing::get,
    Json, Router,
};
use axum_extra::extract::cookie::CookieJar;
use serde::Serialize;
use time::Date;

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/plans/field_cultivations/{id}",
        get(show_field_cultivation).patch(update_field_cultivation),
    )
}

pub fn public_routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/public_plans/field_cultivations/{id}",
        get(show_public_field_cultivation).patch(update_public_field_cultivation),
    )
}

#[derive(Serialize)]
struct FieldCultivationShowItem {
    id: i64,
    field_name: String,
    crop_name: String,
    area: f64,
    start_date: String,
    completion_date: String,
    cultivation_days: i32,
    estimated_cost: f64,
    gdd: Option<f64>,
    status: String,
}

struct ShowPresenter {
    body: Option<ShowOutcome>,
}

enum ShowOutcome {
    Success(FieldCultivationShowItem),
    NotFound,
}

impl FieldCultivationApiShowOutputPort for ShowPresenter {
    fn on_success(&mut self, dto: FieldCultivationApiSummary) {
        self.body = Some(ShowOutcome::Success(FieldCultivationShowItem {
            id: dto.id,
            field_name: dto.field_name,
            crop_name: dto.crop_name,
            area: dto.area,
            start_date: format_date(dto.start_date),
            completion_date: format_date(dto.completion_date),
            cultivation_days: dto.cultivation_days,
            estimated_cost: dto.estimated_cost,
            gdd: dto.gdd,
            status: dto.status,
        }));
    }

    fn on_failure(&mut self, _error: Error) {
        self.body = Some(ShowOutcome::NotFound);
    }
}

fn format_date(date: Date) -> String {
    format!("{date}")
}

async fn show_field_cultivation(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(id): Path<i64>,
) -> Result<Json<FieldCultivationShowItem>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;

        let pool = state.sqlite.clone();
        let gateway = FieldCultivationClimateSourceSqliteGateway::new(pool.database_path());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let mut presenter = ShowPresenter { body: None };

        let mut interactor = FieldCultivationShowInteractor::with_user(
            &mut presenter,
            &gateway,
            user_id,
            &user_lookup,
        );
        if let Err(err) = interactor.call(id) {
            if err.downcast_ref::<RecordNotFoundError>().is_some()
                || err.downcast_ref::<PolicyPermissionDenied>().is_some()
            {
                return Err((
                    axum::http::StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"errors": ["not found"]})),
                ));
            }
            return Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            ));
        }

        match presenter.body {
            Some(ShowOutcome::Success(item)) => Ok(Json(item)),
            Some(ShowOutcome::NotFound) => Err((
                axum::http::StatusCode::NOT_FOUND,
                Json(serde_json::json!({"errors": ["not found"]})),
            )),
            None => Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

#[derive(serde::Deserialize)]
struct UpdateFieldCultivationBody {
    field_cultivation: UpdateScheduleParams,
}

#[derive(serde::Deserialize)]
struct UpdateScheduleParams {
    start_date: String,
    completion_date: String,
}

struct UpdatePresenter {
    body: Option<UpdateOutcome>,
}

enum UpdateOutcome {
    Success(serde_json::Value),
    NotFound(String),
    Forbidden,
    Invalid(Vec<String>),
}

impl FieldCultivationApiUpdateOutputPort for UpdatePresenter {
    fn on_success(
        &mut self,
        dto: agrr_domain::field_cultivation::dtos::FieldCultivationApiUpdateOutput,
    ) {
        self.body = Some(UpdateOutcome::Success(serde_json::json!({
            "success": true,
            "field_cultivation": {
                "id": dto.field_cultivation_id,
                "start_date": dto.start_date,
                "completion_date": dto.completion_date
            }
        })));
    }

    fn on_failure(&mut self, failure: FieldCultivationUpdateFailure) {
        self.body = match failure {
            FieldCultivationUpdateFailure::Message(err) if err.message == "Forbidden" => {
                Some(UpdateOutcome::Forbidden)
            }
            FieldCultivationUpdateFailure::Message(err) => {
                Some(UpdateOutcome::NotFound(err.message))
            }
            FieldCultivationUpdateFailure::RecordInvalid(invalid) => {
                Some(UpdateOutcome::Invalid(invalid.flatten_error_messages()))
            }
        };
    }
}

fn map_update_outcome(
    presenter: UpdatePresenter,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    match presenter.body {
        Some(UpdateOutcome::Success(json)) => Ok(Json(json)),
        Some(UpdateOutcome::NotFound(msg)) => Err((
            axum::http::StatusCode::NOT_FOUND,
            Json(serde_json::json!({"errors": [msg]})),
        )),
        Some(UpdateOutcome::Forbidden) => Err((
            axum::http::StatusCode::FORBIDDEN,
            Json(serde_json::json!({"success": false, "errors": ["forbidden"]})),
        )),
        Some(UpdateOutcome::Invalid(errors)) => Err((
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"success": false, "errors": errors})),
        )),
        None => Err((
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"errors": ["no response"]})),
        )),
    }
}

async fn update_field_cultivation(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFieldCultivationBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;

        let pool = state.sqlite.clone();
        let gateway = FieldCultivationClimateSourceSqliteGateway::new(pool.database_path());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = crate::adapters::PassthroughTranslator;
        let mut presenter = UpdatePresenter { body: None };

        let mut interactor = FieldCultivationUpdateInteractor::with_user(
            &mut presenter,
            &gateway,
            user_id,
            &user_lookup,
            Some(&translator),
        );
        let input = FieldCultivationApiUpdateInput {
            field_cultivation_id: id,
            start_date: body.field_cultivation.start_date,
            completion_date: body.field_cultivation.completion_date,
            public_plan: false,
            public_session_id: None,
        };
        interactor.call(input).map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            )
        })?;

        map_update_outcome(presenter)
    })
    .await
}

async fn show_public_field_cultivation(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<FieldCultivationShowItem>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let pool = state.sqlite.clone();
        let gateway = FieldCultivationClimateSourceSqliteGateway::new(pool.database_path());
        let mut presenter = ShowPresenter { body: None };
        let mut interactor = FieldCultivationShowInteractor::<_, _, UserLookupSqliteGateway>::new(
            &mut presenter,
            &gateway,
        );
        if let Err(err) = interactor.call(id) {
            if err.downcast_ref::<RecordNotFoundError>().is_some()
                || err.downcast_ref::<PolicyPermissionDenied>().is_some()
            {
                return Err((
                    axum::http::StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"errors": ["not found"]})),
                ));
            }
            return Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            ));
        }

        match presenter.body {
            Some(ShowOutcome::Success(item)) => Ok(Json(item)),
            Some(ShowOutcome::NotFound) => Err((
                axum::http::StatusCode::NOT_FOUND,
                Json(serde_json::json!({"errors": ["not found"]})),
            )),
            None => Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

async fn update_public_field_cultivation(
    State(state): State<AppState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(id): Path<i64>,
    Json(body): Json<UpdateFieldCultivationBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let pool = state.sqlite.clone();
        let gateway = FieldCultivationClimateSourceSqliteGateway::new(pool.database_path());
        let mut presenter = UpdatePresenter { body: None };
        let mut interactor = FieldCultivationUpdateInteractor::<
            _,
            _,
            UserLookupSqliteGateway,
            crate::adapters::PassthroughTranslator,
        >::new(&mut presenter, &gateway);
        let input = FieldCultivationApiUpdateInput {
            field_cultivation_id: id,
            start_date: body.field_cultivation.start_date,
            completion_date: body.field_cultivation.completion_date,
            public_plan: true,
            public_session_id: extract_public_plan_session(&headers, &jar),
        };
        interactor.call(input).map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            )
        })?;

        map_update_outcome(presenter)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn map_update_outcome_returns_success_json() {
        let presenter = UpdatePresenter {
            body: Some(UpdateOutcome::Success(json!({
                "success": true,
                "field_cultivation": {"id": 3}
            }))),
        };
        let Json(body) = map_update_outcome(presenter).expect("success must return JSON");
        assert_eq!(body["success"], true);
        assert_eq!(body["field_cultivation"]["id"], 3);
    }

    #[test]
    fn map_update_outcome_maps_forbidden_to_403() {
        let presenter = UpdatePresenter {
            body: Some(UpdateOutcome::Forbidden),
        };
        let err =
            map_update_outcome(presenter).expect_err("forbidden must not return success JSON");
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        assert_eq!(err.1 .0["success"], false);
        assert_eq!(err.1 .0["errors"][0], "forbidden");
    }

    #[test]
    fn map_update_outcome_maps_not_found_message_to_errors_array() {
        let presenter = UpdatePresenter {
            body: Some(UpdateOutcome::NotFound("plans.errors.not_found".into())),
        };
        let err =
            map_update_outcome(presenter).expect_err("not found must not return success JSON");
        assert_eq!(err.0, StatusCode::NOT_FOUND);
        assert_eq!(err.1 .0["errors"][0], "plans.errors.not_found");
    }

    #[test]
    fn map_update_outcome_maps_validation_to_422_with_messages() {
        let presenter = UpdatePresenter {
            body: Some(UpdateOutcome::Invalid(vec!["start_date invalid".into()])),
        };
        let err =
            map_update_outcome(presenter).expect_err("validation must not return success JSON");
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.1 .0["success"], false);
        assert_eq!(err.1 .0["errors"][0], "start_date invalid");
    }

    #[test]
    fn map_update_outcome_maps_missing_presenter_to_internal_error() {
        let presenter = UpdatePresenter { body: None };
        let err = map_update_outcome(presenter)
            .expect_err("missing presenter must not return success JSON");
        assert_eq!(err.0, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err.1 .0["errors"][0], "no response");
    }
}
