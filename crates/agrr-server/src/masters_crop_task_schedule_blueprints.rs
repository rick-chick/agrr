//! Nested crop task schedule blueprints — `/api/v1/masters/crops/{crop_id}/task_schedule_blueprints`.

use crate::api_error::single_failure_with_code;
use crate::builtin_generation_deprecation::{
    builtin_generation_deprecated_json, BuiltinGenerationEndpoint,
};
use crate::masters_auth::MastersUserId;
use crate::masters_crop_context::{auth_user, internal_error};
use crate::state::AppState;
use agrr_adapters_agrr::{CropFertilizePlanAiQueryDaemonGateway, CropScheduleAiQueryDaemonGateway};
use agrr_adapters_sqlite::{
    AgriculturalTaskSqliteGateway, CropAgrrRequirementSqliteGateway,
    CropMastersTaskScheduleBlueprintSqliteGateway, CropSqliteGateway, UserLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::crop::dtos::{
    CropBlueprintRegenerateFailureReason, MastersCropTaskScheduleBlueprint,
    MastersCropTaskScheduleBlueprintCreateFailure,
    MastersCropTaskScheduleBlueprintCreateFailureReason,
    MastersCropTaskScheduleBlueprintCreateInput, MastersCropTaskScheduleBlueprintDestroyInput,
    MastersCropTaskScheduleBlueprintFailureReason, MastersCropTaskScheduleBlueprintIndexInput,
    MastersCropTaskScheduleBlueprintRegenerateInput, MastersCropTaskScheduleBlueprintUpdateInput,
};
use agrr_domain::crop::interactors::crop_masters_task_schedule_blueprint_create_interactor::CropMastersTaskScheduleBlueprintCreateInteractor;
use agrr_domain::crop::interactors::crop_masters_task_schedule_blueprint_destroy_interactor::CropMastersTaskScheduleBlueprintDestroyInteractor;
use agrr_domain::crop::interactors::crop_masters_task_schedule_blueprint_index_interactor::CropMastersTaskScheduleBlueprintIndexInteractor;
use agrr_domain::crop::interactors::crop_masters_task_schedule_blueprint_regenerate_interactor::CropMastersTaskScheduleBlueprintRegenerateInteractor;
use agrr_domain::crop::interactors::crop_masters_task_schedule_blueprint_update_interactor::CropMastersTaskScheduleBlueprintUpdateInteractor;
use agrr_domain::crop::interactors::crop_regenerate_task_schedule_blueprints_interactor::CropRegenerateTaskScheduleBlueprintsInteractor;
use agrr_domain::crop::ports::{
    CropMastersTaskScheduleBlueprintCreateOutputPort,
    CropMastersTaskScheduleBlueprintDestroyOutputPort,
    CropMastersTaskScheduleBlueprintIndexOutputPort,
    CropMastersTaskScheduleBlueprintRegenerateOutputPort,
    CropMastersTaskScheduleBlueprintUpdateOutputPort,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, patch, post},
    Json, Router,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/masters/crops/{crop_id}/task_schedule_blueprints",
            get(index).post(create),
        )
        .route(
            "/api/v1/masters/crops/{crop_id}/task_schedule_blueprints/regenerate",
            post(regenerate),
        )
        .route(
            "/api/v1/masters/crops/{crop_id}/task_schedule_blueprints/{id}",
            patch(update).delete(destroy),
        )
}

fn blueprint_json(b: &MastersCropTaskScheduleBlueprint) -> Value {
    json!({
        "id": b.id,
        "crop_id": b.crop_id,
        "agricultural_task_id": b.agricultural_task_id,
        "source_agricultural_task_id": b.source_agricultural_task_id,
        "stage_order": b.stage_order,
        "stage_name": b.stage_name,
        "gdd_trigger": decimal_to_json_f64(b.gdd_trigger),
        "gdd_tolerance": decimal_to_json_f64(b.gdd_tolerance),
        "task_type": b.task_type,
        "source": b.source,
        "priority": b.priority,
        "amount": decimal_to_json_f64(b.amount),
        "amount_unit": b.amount_unit,
        "description": b.description,
        "weather_dependency": b.weather_dependency,
        "time_per_sqm": decimal_to_json_f64(b.time_per_sqm),
        "name": b.name,
        "created_at": b.created_at,
        "updated_at": b.updated_at,
    })
}

fn decimal_to_json_f64(d: Option<Decimal>) -> Option<f64> {
    d.and_then(|v| v.to_string().parse().ok())
}

async fn index(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(crop_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let blueprint_gateway = CropMastersTaskScheduleBlueprintSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        struct Port {
            body: Option<Result<Json<Value>, (StatusCode, Json<Value>)>>,
        }
        impl CropMastersTaskScheduleBlueprintIndexOutputPort for Port {
            fn on_success(&mut self, rows: Vec<MastersCropTaskScheduleBlueprint>) {
                let json_rows: Vec<Value> = rows.iter().map(blueprint_json).collect();
                self.body = Some(Ok(Json(json!(json_rows))));
            }
            fn on_failure(
                &mut self,
                _: agrr_domain::crop::dtos::MastersCropTaskScheduleBlueprintFailure,
            ) {
                self.body = Some(Err((
                    StatusCode::NOT_FOUND,
                    Json(json!({"errors": ["Crop not found"]})),
                )));
            }
        }
        let mut port = Port { body: None };
        let mut interactor = CropMastersTaskScheduleBlueprintIndexInteractor::new(
            &mut port,
            &crop_gateway,
            &blueprint_gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor
            .call(MastersCropTaskScheduleBlueprintIndexInput::new(
                user_id, crop_id,
            ))
            .map_err(|_| internal_error())?;
        match port.body {
            Some(Ok(json)) => Ok(json),
            Some(Err(e)) => Err(e),
            None => Err(internal_error()),
        }
    })
    .await
}

#[derive(Deserialize)]
struct BlueprintCreateBody {
    agricultural_task_id: Option<i64>,
    stage_order: Option<i32>,
    stage_name: Option<String>,
    gdd_trigger: Option<f64>,
    task_type: Option<String>,
    description: Option<String>,
    priority: Option<i32>,
}

async fn create(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(crop_id): Path<i64>,
    Json(body): Json<BlueprintCreateBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let agricultural_task_gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let blueprint_gateway = CropMastersTaskScheduleBlueprintSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        struct Port {
            resp: Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>,
        }
        impl CropMastersTaskScheduleBlueprintCreateOutputPort for Port {
            fn on_success(&mut self, row: MastersCropTaskScheduleBlueprint) {
                self.resp = Some(Ok((StatusCode::CREATED, Json(blueprint_json(&row)))));
            }
            fn on_failure(&mut self, failure: MastersCropTaskScheduleBlueprintCreateFailure) {
                self.resp = Some(Err(create_failure_response(failure)));
            }
        }
        let mut port = Port { resp: None };
        let mut interactor = CropMastersTaskScheduleBlueprintCreateInteractor::new(
            &mut port,
            &crop_gateway,
            &agricultural_task_gateway,
            &blueprint_gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor
            .call(MastersCropTaskScheduleBlueprintCreateInput {
                user_id,
                crop_id,
                agricultural_task_id: body.agricultural_task_id,
                stage_order: body.stage_order,
                stage_name: body.stage_name,
                gdd_trigger: body.gdd_trigger,
                task_type: body.task_type,
                description: body.description,
                priority: body.priority,
            })
            .map_err(|_| internal_error())?;
        port.resp.unwrap_or(Err(internal_error()))
    })
    .await
}

async fn regenerate(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(crop_id): Path<i64>,
) -> Response {
    match crate::blocking::run_blocking_http(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let agricultural_task_gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let blueprint_gateway = CropMastersTaskScheduleBlueprintSqliteGateway::new(pool.clone());
        let agrr_req_gateway = CropAgrrRequirementSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let schedule_gateway = CropScheduleAiQueryDaemonGateway::from_env();
        let fertilize_gateway = CropFertilizePlanAiQueryDaemonGateway::from_env();
        let regenerate_core = CropRegenerateTaskScheduleBlueprintsInteractor::new(
            &crop_gateway,
            &blueprint_gateway,
            &agricultural_task_gateway,
            &agrr_req_gateway,
            &schedule_gateway,
            &fertilize_gateway,
        );
        struct Port {
            body: Option<Result<Json<Value>, (StatusCode, Json<Value>)>>,
        }
        impl CropMastersTaskScheduleBlueprintRegenerateOutputPort for Port {
            fn on_success(&mut self, rows: Vec<MastersCropTaskScheduleBlueprint>) {
                let json_rows: Vec<Value> = rows.iter().map(blueprint_json).collect();
                self.body = Some(Ok(Json(json!(json_rows))));
            }
            fn on_failure(
                &mut self,
                failure: agrr_domain::crop::dtos::CropBlueprintRegenerateFailure,
            ) {
                self.body = Some(Err(regenerate_failure_response(failure)));
            }
        }
        let mut port = Port { body: None };
        let mut interactor = CropMastersTaskScheduleBlueprintRegenerateInteractor::new(
            &mut port,
            regenerate_core,
            &crop_gateway,
            &user_lookup,
            &scope_gateway,
        );
        if interactor
            .call(MastersCropTaskScheduleBlueprintRegenerateInput::new(
                user_id, crop_id,
            ))
            .is_err()
        {
            return builtin_generation_deprecated_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"errors": ["internal"]}),
                BuiltinGenerationEndpoint::TaskScheduleBlueprintRegenerate,
            );
        }
        match port.body {
            Some(Ok(json)) => builtin_generation_deprecated_json(
                StatusCode::OK,
                json.0,
                BuiltinGenerationEndpoint::TaskScheduleBlueprintRegenerate,
            ),
            Some(Err((status, json))) => builtin_generation_deprecated_json(
                status,
                json.0,
                BuiltinGenerationEndpoint::TaskScheduleBlueprintRegenerate,
            ),
            None => builtin_generation_deprecated_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"errors": ["internal"]}),
                BuiltinGenerationEndpoint::TaskScheduleBlueprintRegenerate,
            ),
        }
    })
    .await
    {
        Ok(response) => response,
        Err((status, body)) => axum::response::IntoResponse::into_response((status, body)),
    }
}

#[derive(Deserialize)]
struct BlueprintBody {
    stage_order: Option<i64>,
    stage_name: Option<String>,
    gdd_trigger: Option<f64>,
    gdd_tolerance: Option<f64>,
    priority: Option<i64>,
    amount: Option<f64>,
    amount_unit: Option<String>,
    description: Option<String>,
    weather_dependency: Option<String>,
    time_per_sqm: Option<f64>,
    name: Option<String>,
}

async fn update(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path((crop_id, id)): Path<(i64, i64)>,
    Json(body): Json<BlueprintBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let attributes = json!({
            "stage_order": body.stage_order,
            "stage_name": body.stage_name,
            "gdd_trigger": body.gdd_trigger,
            "gdd_tolerance": body.gdd_tolerance,
            "priority": body.priority,
            "amount": body.amount,
            "amount_unit": body.amount_unit,
            "description": body.description,
            "weather_dependency": body.weather_dependency,
            "time_per_sqm": body.time_per_sqm,
            "name": body.name,
        });
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let blueprint_gateway = CropMastersTaskScheduleBlueprintSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        struct Port {
            body: Option<Result<Json<Value>, (StatusCode, Json<Value>)>>,
        }
        impl CropMastersTaskScheduleBlueprintUpdateOutputPort for Port {
            fn on_success(&mut self, row: MastersCropTaskScheduleBlueprint) {
                self.body = Some(Ok(Json(blueprint_json(&row))));
            }
            fn on_failure(
                &mut self,
                failure: agrr_domain::crop::dtos::MastersCropTaskScheduleBlueprintFailure,
            ) {
                self.body = Some(Err(blueprint_failure_response(failure)));
            }
        }
        let mut port = Port { body: None };
        let mut interactor = CropMastersTaskScheduleBlueprintUpdateInteractor::new(
            &mut port,
            &crop_gateway,
            &blueprint_gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor
            .call(MastersCropTaskScheduleBlueprintUpdateInput {
                user_id,
                crop_id,
                blueprint_id: id,
                attributes,
            })
            .map_err(|_| internal_error())?;
        match port.body {
            Some(Ok(json)) => Ok(json),
            Some(Err(e)) => Err(e),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn destroy(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path((crop_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let blueprint_gateway = CropMastersTaskScheduleBlueprintSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        struct Port {
            status: Option<Result<StatusCode, (StatusCode, Json<Value>)>>,
        }
        impl CropMastersTaskScheduleBlueprintDestroyOutputPort for Port {
            fn on_success(&mut self) {
                self.status = Some(Ok(StatusCode::NO_CONTENT));
            }
            fn on_failure(
                &mut self,
                failure: agrr_domain::crop::dtos::MastersCropTaskScheduleBlueprintFailure,
            ) {
                self.status = Some(Err(blueprint_failure_response(failure)));
            }
        }
        let mut port = Port { status: None };
        let mut interactor = CropMastersTaskScheduleBlueprintDestroyInteractor::new(
            &mut port,
            &crop_gateway,
            &blueprint_gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor
            .call(MastersCropTaskScheduleBlueprintDestroyInput {
                user_id,
                crop_id,
                blueprint_id: id,
            })
            .map_err(|_| internal_error())?;
        match port.status {
            Some(Ok(s)) => Ok(s),
            Some(Err(e)) => Err(e),
            None => Err(internal_error()),
        }
    })
    .await
}

fn create_failure_response(
    failure: MastersCropTaskScheduleBlueprintCreateFailure,
) -> (StatusCode, Json<Value>) {
    use MastersCropTaskScheduleBlueprintCreateFailureReason::*;
    match failure.reason {
        MissingAgriculturalTaskId => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(single_failure_with_code(
                "agricultural_task_id is required",
                "missing_agricultural_task_id",
            )),
        ),
        MissingGddTrigger => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(single_failure_with_code(
                "gdd_trigger is required",
                "missing_gdd_trigger",
            )),
        ),
        InvalidStageOrder => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(single_failure_with_code(
                "stage_order is required",
                "invalid_stage_order",
            )),
        ),
        CropNotFound => (
            StatusCode::NOT_FOUND,
            Json(single_failure_with_code("Crop not found", "crop_not_found")),
        ),
        AgriculturalTaskNotFound => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(single_failure_with_code(
                "Agricultural task not found",
                "agricultural_task_not_found",
            )),
        ),
        Duplicate => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(single_failure_with_code(
                "A task plan for this stage, task, and GDD timing already exists",
                "duplicate_blueprint",
            )),
        ),
        ValidationFailed => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"errors": failure.errors, "error_code": "validation_failed"})),
        ),
    }
}

fn regenerate_failure_response(
    failure: agrr_domain::crop::dtos::CropBlueprintRegenerateFailure,
) -> (StatusCode, Json<Value>) {
    use CropBlueprintRegenerateFailureReason::*;
    let (status, error_code) = match failure.reason {
        CropNotFound => (StatusCode::NOT_FOUND, "crop_not_found"),
        MissingBlueprints => (StatusCode::UNPROCESSABLE_ENTITY, "missing_blueprints"),
        MissingAgrrRequirement => (StatusCode::UNPROCESSABLE_ENTITY, "missing_agrr_requirement"),
        BlueprintRegenerationFromAgrrFailed => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "blueprint_generation_failed",
        ),
        AiUnavailable => (StatusCode::SERVICE_UNAVAILABLE, "ai_unavailable"),
        AiExecutionFailed => (StatusCode::UNPROCESSABLE_ENTITY, "ai_execution_failed"),
    };
    (
        status,
        Json(single_failure_with_code(&failure.message, error_code)),
    )
}

fn blueprint_failure_response(
    failure: agrr_domain::crop::dtos::MastersCropTaskScheduleBlueprintFailure,
) -> (StatusCode, Json<Value>) {
    use MastersCropTaskScheduleBlueprintFailureReason::*;
    match failure.reason {
        CropNotFound => (
            StatusCode::NOT_FOUND,
            Json(json!({"errors": ["Crop not found"]})),
        ),
        BlueprintNotFound => (
            StatusCode::NOT_FOUND,
            Json(json!({"errors": ["Blueprint not found"]})),
        ),
        Duplicate => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "errors": ["A task plan for this stage, task, and GDD timing already exists"],
                "error_code": "duplicate_blueprint"
            })),
        ),
    }
}

#[cfg(test)]
mod failure_mapper_tests {
    use super::*;
    use agrr_domain::crop::dtos::{
        CropBlueprintRegenerateFailure, CropBlueprintRegenerateFailureReason,
        MastersCropTaskScheduleBlueprintCreateFailure,
        MastersCropTaskScheduleBlueprintCreateFailureReason,
        MastersCropTaskScheduleBlueprintFailure, MastersCropTaskScheduleBlueprintFailureReason,
    };

    #[test]
    fn create_failure_response_maps_crop_not_found_to_404_with_code() {
        let (status, Json(body)) =
            create_failure_response(MastersCropTaskScheduleBlueprintCreateFailure::new(
                MastersCropTaskScheduleBlueprintCreateFailureReason::CropNotFound,
            ));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Crop not found");
        assert_eq!(body["error_code"], "crop_not_found");
    }

    #[test]
    fn create_failure_response_maps_validation_failed_to_422_with_errors() {
        let (status, Json(body)) = create_failure_response(
            MastersCropTaskScheduleBlueprintCreateFailure::validation_failed(vec![
                "bad stage".into()
            ]),
        );
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "bad stage");
        assert_eq!(body["error_code"], "validation_failed");
    }

    #[test]
    fn regenerate_failure_response_maps_ai_unavailable_to_503() {
        let (status, Json(body)) =
            regenerate_failure_response(CropBlueprintRegenerateFailure::new(
                CropBlueprintRegenerateFailureReason::AiUnavailable,
                "AI offline",
            ));
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["errors"][0], "AI offline");
        assert_eq!(body["error_code"], "ai_unavailable");
    }

    #[test]
    fn blueprint_failure_response_maps_duplicate_to_422_with_code() {
        let (status, Json(body)) =
            blueprint_failure_response(MastersCropTaskScheduleBlueprintFailure::new(
                MastersCropTaskScheduleBlueprintFailureReason::Duplicate,
            ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body["errors"][0],
            "A task plan for this stage, task, and GDD timing already exists"
        );
        assert_eq!(body["error_code"], "duplicate_blueprint");
    }

    #[test]
    fn create_failure_response_maps_missing_gdd_trigger_to_422_with_code() {
        let (status, Json(body)) =
            create_failure_response(MastersCropTaskScheduleBlueprintCreateFailure::new(
                MastersCropTaskScheduleBlueprintCreateFailureReason::MissingGddTrigger,
            ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "gdd_trigger is required");
        assert_eq!(body["error_code"], "missing_gdd_trigger");
    }

    #[test]
    fn create_failure_response_maps_duplicate_to_422_with_code() {
        let (status, Json(body)) =
            create_failure_response(MastersCropTaskScheduleBlueprintCreateFailure::new(
                MastersCropTaskScheduleBlueprintCreateFailureReason::Duplicate,
            ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body["errors"][0],
            "A task plan for this stage, task, and GDD timing already exists"
        );
        assert_eq!(body["error_code"], "duplicate_blueprint");
    }

    #[test]
    fn regenerate_failure_response_maps_crop_not_found_to_404() {
        let (status, Json(body)) =
            regenerate_failure_response(CropBlueprintRegenerateFailure::new(
                CropBlueprintRegenerateFailureReason::CropNotFound,
                "missing crop",
            ));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "missing crop");
        assert_eq!(body["error_code"], "crop_not_found");
    }

    #[test]
    fn regenerate_failure_response_maps_missing_agrr_requirement_to_422() {
        let (status, Json(body)) =
            regenerate_failure_response(CropBlueprintRegenerateFailure::new(
                CropBlueprintRegenerateFailureReason::MissingAgrrRequirement,
                "no agrr profile",
            ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "no agrr profile");
        assert_eq!(body["error_code"], "missing_agrr_requirement");
    }

    #[test]
    fn blueprint_failure_response_maps_blueprint_not_found_to_404() {
        let (status, Json(body)) =
            blueprint_failure_response(MastersCropTaskScheduleBlueprintFailure::new(
                MastersCropTaskScheduleBlueprintFailureReason::BlueprintNotFound,
            ));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Blueprint not found");
    }
}

#[cfg(test)]
mod blueprint_json_tests {
    use super::*;
    use agrr_domain::crop::dtos::MastersCropTaskScheduleBlueprint;

    fn sample_blueprint(gdd_trigger: Option<Decimal>) -> MastersCropTaskScheduleBlueprint {
        MastersCropTaskScheduleBlueprint {
            id: 10,
            crop_id: 20,
            agricultural_task_id: Some(3),
            source_agricultural_task_id: None,
            stage_order: Some(1),
            stage_name: Some("vegetative".into()),
            gdd_trigger,
            gdd_tolerance: None,
            task_type: "field_work".into(),
            source: "manual".into(),
            priority: 1,
            amount: None,
            amount_unit: None,
            description: None,
            weather_dependency: None,
            time_per_sqm: None,
            name: Some("till".into()),
            created_at: Some("2026-01-01".into()),
            updated_at: None,
        }
    }

    #[test]
    fn decimal_to_json_f64_converts_decimal_to_float() {
        assert_eq!(decimal_to_json_f64(Some(Decimal::new(125, 1))), Some(12.5));
        assert_eq!(decimal_to_json_f64(None), None);
    }

    #[test]
    fn blueprint_json_serializes_gdd_trigger_as_f64_not_string() {
        let json = blueprint_json(&sample_blueprint(Some(Decimal::new(200, 0))));
        assert_eq!(json["gdd_trigger"], 200.0);
        assert!(json["gdd_trigger"].is_f64());
        assert_eq!(json["crop_id"], 20);
        assert_eq!(json["name"], "till");
    }
}
