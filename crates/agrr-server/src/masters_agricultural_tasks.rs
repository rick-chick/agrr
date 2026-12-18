//! Masters agricultural tasks API.

use crate::adapters::PassthroughTranslator;
use crate::masters_auth::MastersUserId;
use crate::state::AppState;
use agrr_adapters_sqlite::{AgriculturalTaskSqliteGateway, UserLookupSqliteGateway};
use agrr_domain::agricultural_task::dtos::{
    AgriculturalTaskCreateInput, AgriculturalTaskDestroyOutput, AgriculturalTaskDetailOutput,
    AgriculturalTaskListInput, AgriculturalTaskUpdateInput,
};
use agrr_domain::agricultural_task::entities::AgriculturalTaskEntity;
use agrr_domain::agricultural_task::interactors::{
    AgriculturalTaskCreateInteractor, AgriculturalTaskDestroyInteractor,
    AgriculturalTaskDetailInteractor, AgriculturalTaskListInteractor,
    AgriculturalTaskUpdateInteractor,
};
use agrr_domain::agricultural_task::ports::{
    AgriculturalTaskCreateOutputPort, AgriculturalTaskDestroyOutputPort,
    AgriculturalTaskDetailOutputPort, AgriculturalTaskListOutputPort,
    AgriculturalTaskUpdateOutputPort, DestroyFailure, DetailFailure, ListFailure, UpdateFailure,
};
use agrr_domain::shared::dtos::Error;
use agrr_domain::shared::dtos::ReferencableListRow;
use agrr_domain::shared::gateways::UserLookupGateway;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/masters/agricultural_tasks",
            get(index).post(create),
        )
        .route(
            "/api/v1/masters/agricultural_tasks/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

#[derive(Deserialize)]
struct ListQuery {
    filter: Option<String>,
    q: Option<String>,
}

fn task_json(e: &AgriculturalTaskEntity) -> Value {
    json!({
        "id": e.id,
        "user_id": e.user_id,
        "name": e.name,
        "description": e.description,
        "time_per_sqm": e.time_per_sqm,
        "weather_dependency": e.weather_dependency,
        "required_tools": e.required_tools,
        "skill_level": e.skill_level,
        "region": e.region,
        "task_type": e.task_type,
        "is_reference": e.is_reference,
        "created_at": e.created_at,
        "updated_at": e.updated_at,
    })
}

fn take_response(
    out: &Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    match out.lock().unwrap().take() {
        Some(Ok(v)) => Ok(v),
        Some(Err(e)) => Err(e),
        None => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"errors": ["internal"]})),
        )),
    }
}

struct ListPort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl AgriculturalTaskListOutputPort for ListPort {
    fn on_success(&mut self, rows: Vec<ReferencableListRow<AgriculturalTaskEntity>>) {
        let payload: Vec<_> = rows.iter().map(|r| task_json(&r.record)).collect();
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(json!(payload)))));
    }
    fn on_failure(&mut self, failure: ListFailure) {
        let (status, body) = list_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn list_failure(failure: ListFailure) -> (StatusCode, Value) {
    let msg = match failure {
        ListFailure::Error(e) => e.message,
        ListFailure::Policy(_) => "forbidden".into(),
    };
    (StatusCode::FORBIDDEN, json!({"errors": [msg]}))
}

async fn index(
    State(state): State<AppState>,
    auth: MastersUserId,
    Query(q): Query<ListQuery>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let pool = state.sqlite.clone();
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let user = user_lookup.find(user_id);
        let input = AgriculturalTaskListInput::new(user.admin, q.filter.as_deref(), q.q.clone());
        let out = Arc::new(Mutex::new(None));
        let gateway = AgriculturalTaskSqliteGateway::new(pool);
        let mut port = ListPort(out.clone());
        let mut interactor =
            AgriculturalTaskListInteractor::new(&mut port, user_id, &gateway, &user_lookup);
        interactor.call(Some(input)).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        take_response(&out)
    })
    .await
}

struct DetailPort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl AgriculturalTaskDetailOutputPort for DetailPort {
    fn on_success(&mut self, dto: AgriculturalTaskDetailOutput) {
        // Rails `AgriculturalTaskDetailApiPresenter` returns flat task entity JSON.
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(task_json(&dto.task)))));
    }
    fn on_failure(&mut self, failure: DetailFailure) {
        let (status, body) = detail_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn detail_failure(failure: DetailFailure) -> (StatusCode, Value) {
    let (status, msg) = match failure {
        DetailFailure::Error(e) => (StatusCode::NOT_FOUND, e.message),
        DetailFailure::Policy(_) => (StatusCode::FORBIDDEN, "forbidden".into()),
    };
    (status, json!({"errors": [msg]}))
}

async fn show(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let mut port = DetailPort(out.clone());
        let mut interactor =
            AgriculturalTaskDetailInteractor::new(&mut port, user_id, &gateway, &user_lookup);
        interactor.call(id).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        take_response(&out)
    })
    .await
}

#[derive(Deserialize)]
struct TaskRequest {
    agricultural_task: TaskAttrs,
}

#[derive(Deserialize)]
struct TaskAttrs {
    name: Option<String>,
    description: Option<String>,
    time_per_sqm: Option<f64>,
    weather_dependency: Option<String>,
    skill_level: Option<String>,
    region: Option<String>,
    task_type: Option<String>,
    is_reference: Option<bool>,
}

struct CreatePort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl AgriculturalTaskCreateOutputPort for CreatePort {
    fn on_success(&mut self, entity: AgriculturalTaskEntity) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::CREATED, Json(task_json(&entity)))));
    }
    fn on_failure(&mut self, error: Error) {
        let (status, body) = create_failure(error);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn create_failure(error: Error) -> (StatusCode, Value) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"errors": [error.message]}),
    )
}

async fn create(
    State(state): State<AppState>,
    auth: MastersUserId,
    Json(payload): Json<TaskRequest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let body = payload.agricultural_task;
        let user_id = auth.0;
        let mut input = AgriculturalTaskCreateInput::new(body.name.clone().unwrap_or_default());
        input.description = body.description.clone();
        input.time_per_sqm = body.time_per_sqm;
        input.weather_dependency = body.weather_dependency.clone();
        input.skill_level = body.skill_level.clone();
        input.region = body.region.clone();
        input.task_type = body.task_type.clone();
        input.is_reference = body.is_reference;
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut port = CreatePort(out.clone());
        let mut interactor = AgriculturalTaskCreateInteractor::new(
            &mut port,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
        );
        interactor.call(input).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        take_response(&out)
    })
    .await
}

struct UpdatePort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl AgriculturalTaskUpdateOutputPort for UpdatePort {
    fn on_success(&mut self, entity: AgriculturalTaskEntity) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(task_json(&entity)))));
    }
    fn on_failure(&mut self, failure: UpdateFailure) {
        let (status, body) = update_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn update_failure(failure: UpdateFailure) -> (StatusCode, Value) {
    let msg = match failure {
        UpdateFailure::Error(e) => e.message,
        UpdateFailure::Policy(_) => "forbidden".into(),
        UpdateFailure::ReferenceFlag(_) => "reference flag change denied".into(),
    };
    (StatusCode::UNPROCESSABLE_ENTITY, json!({"errors": [msg]}))
}

async fn update(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
    Json(payload): Json<TaskRequest>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let body = payload.agricultural_task;
        let user_id = auth.0;
        let input = AgriculturalTaskUpdateInput {
            id,
            name: body.name.clone(),
            description: body.description.clone(),
            time_per_sqm: body.time_per_sqm,
            weather_dependency: body.weather_dependency.clone(),
            skill_level: body.skill_level.clone(),
            region: body.region.clone(),
            task_type: body.task_type.clone(),
            is_reference: body.is_reference,
            required_tools: None,
            selected_crop_ids: None,
        };
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut port = UpdatePort(out.clone());
        let mut interactor = AgriculturalTaskUpdateInteractor::new(
            &mut port,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
        );
        interactor.call(input).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        take_response(&out)
    })
    .await
}

struct DestroyPort(
    Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>,
);
impl AgriculturalTaskDestroyOutputPort for DestroyPort {
    fn on_success(&mut self, output: AgriculturalTaskDestroyOutput) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(output.undo.raw))));
    }
    fn on_failure(&mut self, failure: DestroyFailure) {
        let (status, body) = destroy_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn destroy_failure(failure: DestroyFailure) -> (StatusCode, Value) {
    let (status, msg) = match failure {
        DestroyFailure::Error(e) => (StatusCode::UNPROCESSABLE_ENTITY, e.message),
        DestroyFailure::Policy(_) => (StatusCode::FORBIDDEN, "forbidden".into()),
    };
    (status, json!({"errors": [msg]}))
}

async fn destroy(
    State(state): State<AppState>,
    auth: MastersUserId,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = AgriculturalTaskSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = state.locale_translator(&headers);
        let mut port = DestroyPort(out.clone());
        let mut interactor = AgriculturalTaskDestroyInteractor::new(
            &mut port,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
        );
        interactor.call(id).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        take_response(&out)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::agricultural_task::ports::{
        DestroyFailure, DetailFailure, ListFailure, UpdateFailure,
    };
    use agrr_domain::shared::dtos::{Error, ReferenceFlagChangeDeniedFailure};
    use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;

    #[test]
    fn list_failure_maps_policy_and_error_both_to_403() {
        let (status, body) = list_failure(ListFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "forbidden");

        let (status, body) = list_failure(ListFailure::Error(Error::new("db locked")));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "db locked");
    }

    #[test]
    fn detail_failure_maps_not_found_and_policy() {
        let (status, body) = detail_failure(DetailFailure::Error(Error::new("Task not found")));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Task not found");

        let (status, body) = detail_failure(DetailFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "forbidden");
    }

    #[test]
    fn create_failure_maps_domain_error_to_422() {
        let (status, body) = create_failure(Error::new("invalid task"));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "invalid task");
    }

    #[test]
    fn update_failure_maps_all_variants_to_422_including_policy() {
        let (status, body) = update_failure(UpdateFailure::Error(Error::new("stale")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "stale");

        let (status, body) = update_failure(UpdateFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "forbidden");

        let (status, body) = update_failure(UpdateFailure::ReferenceFlag(
            ReferenceFlagChangeDeniedFailure::new("denied", 2),
        ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "reference flag change denied");
    }

    #[test]
    fn destroy_failure_maps_error_to_422_and_policy_to_403() {
        let (status, body) = destroy_failure(DestroyFailure::Error(Error::new("in use")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "in use");

        let (status, body) = destroy_failure(DestroyFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "forbidden");
    }
}
