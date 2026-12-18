//! Masters pests API (`/api/v1/masters/pests`).

use crate::adapters::{NoopLogger, PassthroughTranslator};
use crate::masters_auth::MastersUserId;
use crate::security_audit_log::log_reference_master_admin_change;
use crate::state::AppState;
use agrr_adapters_sqlite::{PestSqliteGateway, UserLookupSqliteGateway};
use agrr_domain::pest::dtos::{PestCreateInput, PestDestroyOutput, PestUpdateInput};
use agrr_domain::pest::entities::PestEntity;
use agrr_domain::pest::interactors::{
    PestCreateInteractor, PestDestroyInteractor, PestDetailInteractor, PestListInteractor,
    PestUpdateInteractor,
};
use agrr_domain::pest::ports::{
    CreateFailure, DestroyFailure, DetailFailure, ListFailure, PestCreateOutputPort,
    PestDestroyOutputPort, PestDetailOutputPort, PestListOutputPort, PestUpdateOutputPort,
    UpdateFailure,
};
use agrr_domain::shared::dtos::ReferencableListRow;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/masters/pests", get(index).post(create))
        .route(
            "/api/v1/masters/pests/{id}",
            get(show).put(update).patch(update).delete(destroy),
        )
}

fn pest_entity_json(entity: &PestEntity) -> Value {
    json!({
        "id": entity.id,
        "user_id": entity.user_id,
        "name": entity.name,
        "name_scientific": entity.name_scientific,
        "family": entity.family,
        "order": entity.order,
        "description": entity.description,
        "occurrence_season": entity.occurrence_season,
        "region": entity.region,
        "is_reference": entity.is_reference,
        "created_at": entity.created_at,
        "updated_at": entity.updated_at,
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

fn maybe_log_pest_reference_master_change(user_id: i64, body: &Value, action: &str) {
    if body.get("is_reference").and_then(|v| v.as_bool()) != Some(true) {
        return;
    }
    if let Some(id) = body.get("id").and_then(|v| v.as_i64()) {
        log_reference_master_admin_change(user_id, "pest", id, action);
    }
}

struct ListPort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl PestListOutputPort for ListPort {
    fn on_success(&mut self, rows: Vec<ReferencableListRow<PestEntity>>) {
        let payload: Vec<_> = rows.iter().map(|r| pest_entity_json(&r.record)).collect();
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(json!(payload)))));
    }
    fn on_failure(&mut self, failure: agrr_domain::pest::ports::ListFailure) {
        let (status, body) = list_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn list_failure(failure: ListFailure) -> (StatusCode, Value) {
    let msg = match failure {
        ListFailure::Error(e) => e.message,
    };
    (StatusCode::UNPROCESSABLE_ENTITY, json!({"errors": [msg]}))
}

async fn index(
    State(state): State<AppState>,
    auth: MastersUserId,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = PestSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let mut port = ListPort(out.clone());
        let mut interactor = PestListInteractor::new(&mut port, user_id, &gateway, &user_lookup);
        interactor.call().map_err(|_| {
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
impl PestDetailOutputPort for DetailPort {
    fn on_success(&mut self, output: agrr_domain::pest::dtos::PestDetailOutput) {
        // Rails `PestDetailApiPresenter` returns a flat pest entity (Angular `PestApiGateway.show`).
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(pest_entity_json(&output.pest)))));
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
        let gateway = PestSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut port = DetailPort(out.clone());
        let mut interactor =
            PestDetailInteractor::new(&mut port, user_id, &gateway, &translator, &user_lookup);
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
struct PestBody {
    pest: PestAttrs,
}

#[derive(Deserialize)]
struct PestAttrs {
    name: Option<String>,
    name_scientific: Option<String>,
    family: Option<String>,
    order: Option<String>,
    description: Option<String>,
    occurrence_season: Option<String>,
    region: Option<String>,
    is_reference: Option<bool>,
}

struct CreatePort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl PestCreateOutputPort for CreatePort {
    fn on_success(&mut self, entity: PestEntity) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::CREATED, Json(pest_entity_json(&entity)))));
    }
    fn on_failure(&mut self, failure: CreateFailure) {
        let (status, body) = create_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn create_failure(failure: CreateFailure) -> (StatusCode, Value) {
    let msg = match failure {
        CreateFailure::Error(e) => e.message,
    };
    (StatusCode::UNPROCESSABLE_ENTITY, json!({"errors": [msg]}))
}

async fn create(
    State(state): State<AppState>,
    auth: MastersUserId,
    Json(payload): Json<PestBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        if payload.pest.name.as_deref().unwrap_or("").trim().is_empty() {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"errors": ["name is required"]})),
            ));
        }
        let user_id = auth.0;
        let mut input = PestCreateInput::new(payload.pest.name.clone().unwrap());
        input.name_scientific = payload.pest.name_scientific.clone();
        input.family = payload.pest.family.clone();
        input.order = payload.pest.order.clone();
        input.description = payload.pest.description.clone();
        input.occurrence_season = payload.pest.occurrence_season.clone();
        input.region = payload.pest.region.clone();
        input.is_reference = payload.pest.is_reference;
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = PestSqliteGateway::new(pool.clone());
        let crop_gw = agrr_adapters_sqlite::PestCropSqliteGateway::new(pool.clone());
        let crop_pest_gw = agrr_adapters_sqlite::CropPestSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut port = CreatePort(out.clone());
        let mut interactor = PestCreateInteractor::new(
            &mut port,
            user_id,
            &gateway,
            &crop_gw,
            &crop_pest_gw,
            &translator,
            &user_lookup,
        );
        interactor.call(input).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        match take_response(&out) {
            Ok((status, body)) => {
                maybe_log_pest_reference_master_change(user_id, &body, "create");
                Ok((status, body))
            }
            Err(e) => Err(e),
        }
    })
    .await
}

struct UpdatePort(Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>);
impl PestUpdateOutputPort for UpdatePort {
    fn on_success(&mut self, entity: PestEntity) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(pest_entity_json(&entity)))));
    }
    fn on_failure(&mut self, failure: UpdateFailure) {
        let (status, body) = update_failure(failure);
        *self.0.lock().unwrap() = Some(Err((status, Json(body))));
    }
}

fn update_failure(failure: UpdateFailure) -> (StatusCode, Value) {
    let (status, msg) = match failure {
        UpdateFailure::Error(e) => (StatusCode::UNPROCESSABLE_ENTITY, e.message),
        UpdateFailure::Policy(_) => (StatusCode::FORBIDDEN, "forbidden".into()),
        UpdateFailure::ReferenceFlagChange(_) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "reference flag change denied".into(),
        ),
    };
    (status, json!({"errors": [msg]}))
}

async fn update(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
    Json(payload): Json<PestBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let input = PestUpdateInput {
            pest_id: id,
            name: payload.pest.name.clone(),
            name_scientific: payload.pest.name_scientific.clone(),
            family: payload.pest.family.clone(),
            order: payload.pest.order.clone(),
            description: payload.pest.description.clone(),
            occurrence_season: payload.pest.occurrence_season.clone(),
            region: payload.pest.region.clone(),
            is_reference: payload.pest.is_reference,
            pest_temperature_profile_attributes: None,
            pest_thermal_requirement_attributes: None,
            pest_control_methods_attributes: None,
            crop_ids: None,
        };
        let out = Arc::new(Mutex::new(None));
        let pool = state.sqlite.clone();
        let gateway = PestSqliteGateway::new(pool.clone());
        let crop_gw = agrr_adapters_sqlite::PestCropSqliteGateway::new(pool.clone());
        let crop_pest_gw = agrr_adapters_sqlite::CropPestSqliteGateway::new(pool);
        let user_lookup = UserLookupSqliteGateway::new(state.sqlite.clone());
        let translator = PassthroughTranslator;
        let logger = NoopLogger;
        let mut port = UpdatePort(out.clone());
        let mut interactor = PestUpdateInteractor::new(
            &mut port,
            user_id,
            &gateway,
            &crop_gw,
            &crop_pest_gw,
            &logger,
            &translator,
            &user_lookup,
        );
        interactor.call(input).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"errors": ["internal"]})),
            )
        })?;
        match take_response(&out) {
            Ok((status, body)) => {
                maybe_log_pest_reference_master_change(user_id, &body, "update");
                Ok((status, body))
            }
            Err(e) => Err(e),
        }
    })
    .await
}

struct DestroyPort(
    Arc<Mutex<Option<Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)>>>>,
);
impl PestDestroyOutputPort for DestroyPort {
    fn on_success(&mut self, output: PestDestroyOutput) {
        *self.0.lock().unwrap() = Some(Ok((StatusCode::OK, Json(output.undo))));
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
        let gateway = PestSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        let translator = state.locale_translator(&headers);
        let mut port = DestroyPort(out.clone());
        let mut interactor =
            PestDestroyInteractor::new(&mut port, user_id, &gateway, &translator, &user_lookup);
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
    use agrr_domain::pest::entities::{PestEntity, PestEntityAttrs};
    use agrr_domain::shared::dtos::{Error, ReferenceFlagChangeDeniedFailure};
    use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;

    #[test]
    fn pest_entity_json_exposes_name_at_top_level() {
        let entity = PestEntity::new(PestEntityAttrs {
            id: Some(1),
            user_id: Some(7),
            name: "テスト害虫".into(),
            name_scientific: Some("Testus pestus".into()),
            family: Some("テスト科".into()),
            is_reference: false,
            ..Default::default()
        })
        .expect("valid");
        let json = pest_entity_json(&entity);
        assert_eq!(json["id"], 1);
        assert_eq!(json["name"], "テスト害虫");
        assert_eq!(json["name_scientific"], "Testus pestus");
        assert_eq!(json["family"], "テスト科");
        assert!(!json.as_object().unwrap().contains_key("pest"));
    }

    #[test]
    fn list_failure_maps_error_to_422() {
        let (status, body) = list_failure(ListFailure::Error(Error::new("db locked")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "db locked");
    }

    #[test]
    fn detail_failure_maps_not_found_to_404() {
        let (status, body) = detail_failure(DetailFailure::Error(Error::new("Pest not found")));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Pest not found");
    }

    #[test]
    fn detail_failure_maps_policy_to_403() {
        let (status, body) = detail_failure(DetailFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "forbidden");
    }

    #[test]
    fn update_failure_maps_reference_flag_change_to_422() {
        let (status, body) = update_failure(UpdateFailure::ReferenceFlagChange(
            ReferenceFlagChangeDeniedFailure::new("denied", 3),
        ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "reference flag change denied");
    }

    #[test]
    fn update_failure_maps_policy_to_403() {
        let (status, body) = update_failure(UpdateFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "forbidden");
    }

    #[test]
    fn create_failure_maps_domain_error_to_422() {
        let (status, body) = create_failure(CreateFailure::Error(Error::new("duplicate")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "duplicate");
    }

    #[test]
    fn update_failure_maps_domain_error_to_422() {
        let (status, body) = update_failure(UpdateFailure::Error(Error::new("stale")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "stale");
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
