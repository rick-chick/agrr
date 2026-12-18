//! Private plans API (`/api/v1/plans`) — P6 Wave B.

use crate::adapters::{NoopLogger, PassthroughTranslator, SystemClock};
use crate::optimization_job_chain::enqueue_private_plan_weather_prep_chain;
use crate::plan_variance_learning::run_carryover_after_create;
use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use agrr_adapters_sqlite::{
    CropSqliteGateway, CultivationPlanFieldMutationSqliteGateway,
    CultivationPlanPrivateReadSqliteGateway, CultivationPlanPrivateSnapshotReadSqliteGateway,
    CultivationPlanSqliteGateway, FarmSqliteGateway, FieldSqliteGateway,
    PrivatePlanCreateReadinessSqliteGateway, UserLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::cultivation_plan::dtos::{
    CultivationPlanCreateAttrs, CultivationPlanInitFarm, CultivationPlanInitializeResult,
    PrivateCultivationPlanDetail, PrivatePlanIndexPlanRow,
    PrivatePlanInitializeFromSelectionFailure, PrivatePlanInitializeFromSelectionInput,
    PrivatePlanInitializeFromSelectionOutput, PrivatePlanMasterFieldSeed,
};
use agrr_domain::cultivation_plan::gateways::CultivationPlanFieldMutationGateway;
use agrr_domain::cultivation_plan::gateways::CultivationPlanGateway;
use agrr_domain::cultivation_plan::interactors::{
    CultivationPlanDestroyInteractor, PrivateOwnedPlanDetailInteractor,
    PrivateOwnedPlansListInteractor, PrivatePlanInitializeFromSelectionInteractor,
};
use agrr_domain::cultivation_plan::ports::{
    CultivationPlanDestroyOutputPort, PrivateOwnedPlanDetailOutputPort,
    PrivateOwnedPlansListOutputPort, PrivatePlanInitializeCallablePort,
    PrivatePlanInitializeFromSelectionOutputPort, PrivatePlanOptimizationJobChainGateway,
    PrivatePlanSessionIdGeneratorPort,
};
use agrr_domain::shared::dtos::Error;
use agrr_domain::shared::gateways::UserLookupGateway;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};
use time::Date;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/plans", get(list_plans).post(create_plan))
        .route("/api/v1/plans/{id}", get(show_plan).delete(destroy_plan))
}
#[derive(Serialize, Debug)]
struct PlanListItem {
    id: i64,
    name: String,
    status: String,
    farm_id: i64,
    farm_name: String,
    plan_year: Option<i32>,
}

#[derive(Serialize, Debug)]
struct PlanShowItem {
    id: i64,
    name: String,
    status: String,
}

struct ListPresenter {
    body: Option<Result<Vec<PlanListItem>, (String, u16)>>,
}

impl PrivateOwnedPlansListOutputPort for ListPresenter {
    fn on_success(&mut self, rows: Vec<PrivatePlanIndexPlanRow>) {
        let payload = rows
            .into_iter()
            .map(|row| PlanListItem {
                id: row.id,
                name: row.display_name,
                status: row.status,
                farm_id: row.farm_id,
                farm_name: row.farm_display_name,
                plan_year: row.plan_year,
            })
            .collect();
        self.body = Some(Ok(payload));
    }

    fn on_failure(&mut self, error: Error) {
        self.body = Some(Err((error.message, 422)));
    }
}

struct ShowPresenter {
    body: Option<ShowOutcome>,
}

#[derive(Debug)]
enum ShowOutcome {
    Success(PlanShowItem),
    NotFound,
    Failure(String),
}

impl PrivateOwnedPlanDetailOutputPort for ShowPresenter {
    fn on_success(&mut self, detail: PrivateCultivationPlanDetail) {
        self.body = Some(ShowOutcome::Success(PlanShowItem {
            id: detail.id,
            name: detail.display_name,
            status: detail.status,
        }));
    }

    fn on_not_found(&mut self) {
        self.body = Some(ShowOutcome::NotFound);
    }

    fn on_failure(&mut self, error: Error) {
        self.body = Some(ShowOutcome::Failure(error.message));
    }
}

async fn list_plans(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<Json<Vec<PlanListItem>>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;
        let pool = state.sqlite.clone();
        let gateway = CultivationPlanPrivateReadSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let logger = NoopLogger;
        let mut presenter = ListPresenter { body: None };

        let mut interactor = PrivateOwnedPlansListInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &logger,
            &user_lookup,
        );
        interactor.call().map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            )
        })?;

        match presenter.body {
            Some(Ok(items)) => Ok(Json(items)),
            Some(Err((msg, _))) => Err((
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({"errors": [msg]})),
            )),
            None => Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

async fn show_plan(
    State(state): State<AppState>,
    jar: CookieJar,
    Path(id): Path<i64>,
) -> Result<Json<PlanShowItem>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar).map_err(|status| {
            (
                status,
                Json(serde_json::json!({"errors": ["unauthorized"]})),
            )
        })?;
        let pool = state.sqlite.clone();
        let snapshot_gateway = CultivationPlanPrivateSnapshotReadSqliteGateway::new(pool.clone());
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let crop_gateway = CropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let logger = NoopLogger;
        let mut presenter = ShowPresenter { body: None };

        let mut interactor = PrivateOwnedPlanDetailInteractor::new(
            &mut presenter,
            user_id,
            &snapshot_gateway,
            &plan_gateway,
            &crop_gateway,
            &translator,
            &logger,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call_catch_all(id).map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["internal"]})),
            )
        })?;

        match presenter.body {
            Some(ShowOutcome::Success(item)) => Ok(Json(item)),
            Some(ShowOutcome::NotFound) => Err((
                axum::http::StatusCode::NOT_FOUND,
                Json(serde_json::json!({"errors": ["Plan not found"]})),
            )),
            Some(ShowOutcome::Failure(msg)) => Err((
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({"errors": [msg]})),
            )),
            None => Err((
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

#[derive(Deserialize)]
struct CreatePlanBody {
    plan: CreatePlanParams,
}

#[derive(Deserialize)]
struct CreatePlanParams {
    farm_id: i64,
    plan_name: Option<String>,
    carryover_from_plan_id: Option<i64>,
}

struct CreatePresenter {
    body: Option<CreateOutcome>,
}

#[derive(Debug)]
enum CreateOutcome {
    Success(i64),
    Failure { status: StatusCode, message: String },
}

impl PrivatePlanInitializeFromSelectionOutputPort for CreatePresenter {
    fn on_success(&mut self, dto: PrivatePlanInitializeFromSelectionOutput) {
        self.body = Some(CreateOutcome::Success(dto.id));
    }

    fn on_failure(&mut self, failure: PrivatePlanInitializeFromSelectionFailure) {
        let status = match failure.http_status {
            PrivatePlanInitializeFromSelectionFailure::HTTP_NOT_FOUND => StatusCode::NOT_FOUND,
            PrivatePlanInitializeFromSelectionFailure::HTTP_UNPROCESSABLE_ENTITY => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        self.body = Some(CreateOutcome::Failure {
            status,
            message: failure.message,
        });
    }
}

struct PrivatePlanInitializer<'a> {
    plan_gateway: &'a CultivationPlanSqliteGateway,
    field_gateway: &'a CultivationPlanFieldMutationSqliteGateway,
}

impl PrivatePlanInitializeCallablePort for PrivatePlanInitializer<'_> {
    fn call(
        &self,
        farm: &CultivationPlanInitFarm,
        master_fields: &[PrivatePlanMasterFieldSeed],
        user_id: i64,
        session_id: &str,
        plan_name: &str,
        planning_start_date: Date,
        planning_end_date: Date,
    ) -> Result<CultivationPlanInitializeResult, Box<dyn std::error::Error + Send + Sync>> {
        let total_area: f64 = master_fields.iter().map(|field| field.area).sum();
        let create_attrs = CultivationPlanCreateAttrs {
            farm_id: farm.id,
            user_id: Some(user_id),
            total_area,
            plan_type: "private".to_string(),
            session_id: Some(session_id.to_string()),
            plan_year: None,
            plan_name: Some(plan_name.to_string()),
            planning_start_date: Some(planning_start_date),
            planning_end_date: Some(planning_end_date),
            status: None,
        };

        let fields = master_fields.to_vec();
        let plan = self.plan_gateway.within_transaction(|| {
            let plan_entity = self.plan_gateway.create(&create_attrs)?;
            for field in &fields {
                self.field_gateway.create_field(
                    plan_entity.id,
                    &field.name,
                    field.area,
                    field.daily_fixed_cost,
                )?;
            }
            self.plan_gateway.find_by_id(plan_entity.id)
        })?;

        Ok(CultivationPlanInitializeResult::success(plan))
    }
}

struct SessionIdGen;

impl PrivatePlanSessionIdGeneratorPort for SessionIdGen {
    fn generate(&self) -> String {
        format!(
            "{:032x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    }
}

struct JobChainAdapter<'a> {
    state: &'a AppState,
}

impl PrivatePlanOptimizationJobChainGateway for JobChainAdapter<'_> {
    fn enqueue_after_create(
        &self,
        cultivation_plan_id: i64,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if enqueue_private_plan_weather_prep_chain(
            cultivation_plan_id,
            "PlansOptimizationChannel",
            self.state,
        ) {
            Ok(())
        } else {
            Err("optimization chain could not start".into())
        }
    }
}

async fn create_plan(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(body): Json<CreatePlanBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar)
            .map_err(|status| (status, Json(json!({"errors": ["unauthorized"]}))))?;
        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let farm_gateway = FarmSqliteGateway::new(pool.clone());
        let field_read_gateway = FieldSqliteGateway::new(pool.clone());
        let field_mutation = CultivationPlanFieldMutationSqliteGateway::new(pool.clone());
        let readiness_gateway = PrivatePlanCreateReadinessSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(state.sqlite.clone());
        let user = user_lookup.find(user_id);
        let translator = PassthroughTranslator;
        let logger = NoopLogger;
        let clock = SystemClock;
        let mut presenter = CreatePresenter { body: None };
        let initializer = PrivatePlanInitializer {
            plan_gateway: &plan_gateway,
            field_gateway: &field_mutation,
        };
        let session_gen = SessionIdGen;
        let job_chain = JobChainAdapter { state: &state };
        let mut interactor = PrivatePlanInitializeFromSelectionInteractor::new(
            &mut presenter,
            &plan_gateway,
            &farm_gateway,
            &field_read_gateway,
            &initializer,
            &logger,
            &translator,
            &clock,
            &session_gen,
            &job_chain,
            &readiness_gateway,
        );
        let input = PrivatePlanInitializeFromSelectionInput {
            farm_id: body.plan.farm_id,
            user,
            plan_name: body.plan.plan_name,
        };
        interactor.call(&input).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": [e.to_string()]})),
            )
        })?;
        match presenter.body {
            Some(CreateOutcome::Success(id)) => {
                if let Some(source_plan_id) = body.plan.carryover_from_plan_id {
                    if let Err(err) = run_carryover_after_create(
                        &state,
                        user_id,
                        id,
                        body.plan.farm_id,
                        source_plan_id,
                    ) {
                        let message = err
                            .downcast_ref::<agrr_domain::shared::exceptions::RecordInvalidError>()
                            .and_then(|invalid| invalid.detail_message())
                            .unwrap_or("carryover failed")
                            .to_string();
                        return Err((
                            StatusCode::UNPROCESSABLE_ENTITY,
                            Json(json!({"errors": [message]})),
                        ));
                    }
                }
                Ok((StatusCode::CREATED, Json(json!({"id": id}))))
            }
            Some(CreateOutcome::Failure { status, message }) => {
                Err((status, Json(json!({"errors": [message]}))))
            }
            None => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

struct DestroyPresenter {
    body: Option<DestroyOutcome>,
}

#[derive(Debug)]
enum DestroyOutcome {
    Success(Value),
    Failure { status: StatusCode, message: String },
}

impl CultivationPlanDestroyOutputPort for DestroyPresenter {
    fn on_not_found(&mut self) {
        self.body = Some(DestroyOutcome::Failure {
            status: StatusCode::NOT_FOUND,
            message: "Plan not found".into(),
        });
    }

    fn on_success(
        &mut self,
        dto: agrr_domain::cultivation_plan::dtos::CultivationPlanDestroyOutput,
    ) {
        let undo = dto.undo;
        let token = undo
            .get("undo_token")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        self.body = Some(DestroyOutcome::Success(json!({
            "undo_token": token,
            "undo_deadline": undo.get("undo_deadline"),
            "toast_message": undo.get("toast_message"),
            "undo_path": "/undo_deletion",
            "auto_hide_after": undo.get("auto_hide_after").and_then(|v| v.as_i64()).unwrap_or(5),
            "resource": undo.get("resource"),
            "redirect_path": "/plans",
            "resource_dom_id": undo.get("resource_dom_id"),
        })));
    }

    fn on_failure(&mut self, error: Error) {
        self.body = Some(DestroyOutcome::Failure {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            message: error.message,
        });
    }
}

async fn destroy_plan(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = user_id_from_session(&state, &jar)
            .map_err(|status| (status, Json(json!({"errors": ["unauthorized"]}))))?;
        let pool = state.sqlite.clone();
        let plan_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = state.locale_translator(&headers);
        let mut presenter = DestroyPresenter { body: None };
        let mut interactor = CultivationPlanDestroyInteractor::new(
            &mut presenter,
            user_id,
            &plan_gateway,
            &translator,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call(id).map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": [e.to_string()]})),
            )
        })?;
        match presenter.body {
            Some(DestroyOutcome::Success(body)) => Ok(Json(body)),
            Some(DestroyOutcome::Failure { status, message }) => {
                Err((status, Json(json!({"errors": [message]}))))
            }
            None => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["no response"]})),
            )),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::cultivation_plan::dtos::{
        CultivationPlanDestroyOutput, PrivateCultivationPlanDetail, PrivatePlanIndexPlanRow,
        PrivatePlanInitializeFromSelectionFailure, PrivatePlanInitializeFromSelectionOutput,
    };
    use agrr_domain::cultivation_plan::ports::{
        CultivationPlanDestroyOutputPort, PrivateOwnedPlanDetailOutputPort,
        PrivateOwnedPlansListOutputPort, PrivatePlanInitializeFromSelectionOutputPort,
    };
    use agrr_domain::shared::dtos::Error;

    #[test]
    fn list_presenter_maps_index_rows_to_api_items() {
        let mut presenter = ListPresenter { body: None };
        presenter.on_success(vec![PrivatePlanIndexPlanRow {
            id: 9,
            farm_id: 2,
            farm_display_name: "North".into(),
            total_area: 1.0,
            crops_count: 0,
            fields_count: 1,
            status: "pending".into(),
            display_name: "2026 plan".into(),
            created_at: "2026-01-01".into(),
            plan_year: Some(2026),
        }]);

        let items = presenter
            .body
            .expect("presenter wrote body")
            .expect("success");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 9);
        assert_eq!(items[0].farm_name, "North");
        assert_eq!(items[0].plan_year, Some(2026));
    }

    #[test]
    fn list_presenter_failure_maps_to_422_message() {
        let mut presenter = ListPresenter { body: None };
        presenter.on_failure(Error {
            message: "list denied".into(),
        });
        let err = presenter
            .body
            .expect("presenter wrote body")
            .expect_err("failure");
        assert_eq!(err.0, "list denied");
        assert_eq!(err.1, 422);
    }

    #[test]
    fn show_presenter_maps_not_found() {
        let mut presenter = ShowPresenter { body: None };
        presenter.on_not_found();
        assert!(matches!(presenter.body, Some(ShowOutcome::NotFound)));
    }

    #[test]
    fn show_presenter_maps_success() {
        let mut presenter = ShowPresenter { body: None };
        presenter.on_success(PrivateCultivationPlanDetail {
            id: 3,
            display_name: "Plan A".into(),
            farm_display_name: "Farm".into(),
            total_area: 0.0,
            field_cultivations_count: 0,
            cultivation_plan_fields_count: 0,
            planning_start_date: None,
            planning_end_date: None,
            status: "completed".into(),
            field_cultivations: vec![],
            cultivation_plan_fields: vec![],
            palette_used_crop_ids: vec![],
            palette_crops: vec![],
        });
        match presenter.body {
            Some(ShowOutcome::Success(item)) => {
                assert_eq!(item.id, 3);
                assert_eq!(item.name, "Plan A");
                assert_eq!(item.status, "completed");
            }
            other => panic!("expected success, got {other:?}"),
        }
    }

    #[test]
    fn show_presenter_maps_failure_message() {
        let mut presenter = ShowPresenter { body: None };
        presenter.on_failure(Error {
            message: "show failed".into(),
        });
        match presenter.body {
            Some(ShowOutcome::Failure(msg)) => assert_eq!(msg, "show failed"),
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn create_presenter_maps_not_found_to_404() {
        let mut presenter = CreatePresenter { body: None };
        presenter.on_failure(PrivatePlanInitializeFromSelectionFailure::new(
            PrivatePlanInitializeFromSelectionFailure::HTTP_NOT_FOUND,
            "farm missing",
        ));
        match presenter.body {
            Some(CreateOutcome::Failure { status, message }) => {
                assert_eq!(status, StatusCode::NOT_FOUND);
                assert_eq!(message, "farm missing");
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn create_presenter_maps_unprocessable_to_422() {
        let mut presenter = CreatePresenter { body: None };
        presenter.on_failure(PrivatePlanInitializeFromSelectionFailure::new(
            PrivatePlanInitializeFromSelectionFailure::HTTP_UNPROCESSABLE_ENTITY,
            "not ready",
        ));
        match presenter.body {
            Some(CreateOutcome::Failure { status, message }) => {
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
                assert_eq!(message, "not ready");
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn create_presenter_maps_unknown_http_status_to_500() {
        let mut presenter = CreatePresenter { body: None };
        presenter.on_failure(PrivatePlanInitializeFromSelectionFailure::new(
            "internal_server_error",
            "boom",
        ));
        match presenter.body {
            Some(CreateOutcome::Failure { status, message }) => {
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
                assert_eq!(message, "boom");
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn create_presenter_success_records_plan_id() {
        let mut presenter = CreatePresenter { body: None };
        presenter.on_success(PrivatePlanInitializeFromSelectionOutput { id: 55 });
        match presenter.body {
            Some(CreateOutcome::Success(id)) => assert_eq!(id, 55),
            other => panic!("expected success, got {other:?}"),
        }
    }

    #[test]
    fn destroy_presenter_maps_not_found_to_404() {
        let mut presenter = DestroyPresenter { body: None };
        presenter.on_not_found();
        match presenter.body {
            Some(DestroyOutcome::Failure { status, message }) => {
                assert_eq!(status, StatusCode::NOT_FOUND);
                assert_eq!(message, "Plan not found");
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }

    #[test]
    fn destroy_presenter_success_includes_undo_payload_and_defaults() {
        let mut presenter = DestroyPresenter { body: None };
        presenter.on_success(CultivationPlanDestroyOutput::new(json!({
            "undo_token": "tok",
            "undo_deadline": "2026-12-31T00:00:00Z",
            "toast_message": "deleted",
            "resource": "plan",
            "resource_dom_id": "plan-1"
        })));
        match presenter.body {
            Some(DestroyOutcome::Success(body)) => {
                assert_eq!(body["undo_token"], "tok");
                assert_eq!(body["redirect_path"], "/plans");
                assert_eq!(body["undo_path"], "/undo_deletion");
                assert_eq!(body["auto_hide_after"], 5);
            }
            other => panic!("expected success, got {other:?}"),
        }
    }

    #[test]
    fn destroy_presenter_failure_maps_to_422() {
        let mut presenter = DestroyPresenter { body: None };
        presenter.on_failure(Error {
            message: "destroy blocked".into(),
        });
        match presenter.body {
            Some(DestroyOutcome::Failure { status, message }) => {
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
                assert_eq!(message, "destroy blocked");
            }
            other => panic!("expected failure, got {other:?}"),
        }
    }
}
