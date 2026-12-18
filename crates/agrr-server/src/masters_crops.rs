//! Masters crops API — `/api/v1/masters/crops`

use crate::adapters::PassthroughTranslator;
use crate::masters_auth::MastersUserId;
use crate::masters_json::{crop_to_json, masters_destroy_undo_json};
use crate::state::AppState;
use agrr_adapters_sqlite::{
    CropSqliteGateway, PersonalOrganizationSqliteGateway, UserLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::crop::dtos::{CropCreateInput, CropDetailOutput, CropUpdateInput};
use agrr_domain::crop::entities::CropEntity;
use agrr_domain::crop::gateways::CropGateway;
use agrr_domain::crop::interactors::crop_create_interactor::CropCreateInteractor;
use agrr_domain::crop::interactors::crop_destroy_interactor::CropDestroyInteractor;
use agrr_domain::crop::interactors::crop_detail_interactor::CropDetailInteractor;
use agrr_domain::crop::interactors::crop_list_interactor::CropListInteractor;
use agrr_domain::crop::interactors::crop_update_interactor::CropUpdateInteractor;
use agrr_domain::crop::ports::{
    CreateFailure, CropCreateOutputPort, CropDestroyOutputPort, CropDetailOutputPort,
    CropListOutputPort, DestroyFailure, DetailFailure, ListFailure,
};
use agrr_domain::shared::dtos::ReferencableListRow;
use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/masters/crops", get(list_crops).post(create_crop))
        .route(
            "/api/v1/masters/crops/{id}",
            get(show_crop)
                .patch(update_crop)
                .put(update_crop)
                .delete(destroy_crop),
        )
}

#[derive(Deserialize)]
struct CropBody {
    crop: CropAttrs,
}

#[derive(Deserialize)]
struct CropAttrs {
    name: Option<String>,
    variety: Option<String>,
    area_per_unit: Option<f64>,
    revenue_per_area: Option<f64>,
    region: Option<String>,
    groups: Option<Vec<String>>,
    is_reference: Option<bool>,
    updated_at: Option<String>,
}

async fn list_crops(
    State(state): State<AppState>,
    auth: MastersUserId,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = CropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let mut presenter = ListPresenter { body: None };
        let mut interactor = CropListInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call().map_err(internal)?;

        match presenter.body {
            Some(Ok(crops)) => Ok(Json(json!(crops
                .iter()
                .map(|c| crop_to_json(c, &[]))
                .collect::<Vec<_>>()))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn show_crop(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = CropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let mut presenter = DetailPresenter { body: None };
        let mut interactor = CropDetailInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call(id).map_err(internal)?;

        let stages = gateway.list_by_crop_id(id).unwrap_or_default();

        match presenter.body {
            Some(Ok(detail)) => Ok(Json(crop_to_json(&detail.crop, &stages))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn create_crop(
    State(state): State<AppState>,
    auth: MastersUserId,
    Json(payload): Json<CropBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        if payload.crop.name.as_deref().unwrap_or("").is_empty() {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"errors": ["name is required"]})),
            ));
        }
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = CropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool.clone());
        let personal_org_gateway = PersonalOrganizationSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut presenter = CreatePresenter { body: None };
        let mut interactor = CropCreateInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
            &scope_gateway,
            &personal_org_gateway,
        );
        let mut input = CropCreateInput::new(payload.crop.name.clone().unwrap());
        input.variety = payload.crop.variety.clone();
        input.area_per_unit = payload.crop.area_per_unit;
        input.revenue_per_area = payload.crop.revenue_per_area;
        input.region = payload.crop.region.clone();
        input.groups = payload.crop.groups.clone().unwrap_or_default();
        input.is_reference = payload.crop.is_reference.unwrap_or(false);
        interactor.call(input).map_err(internal)?;

        match presenter.body {
            Some(Ok(entity)) => Ok((StatusCode::CREATED, Json(crop_to_json(&entity, &[])))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn update_crop(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
    Json(payload): Json<CropBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = CropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let mut presenter = UpdatePresenter { body: None };
        let mut interactor = CropUpdateInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
            &scope_gateway,
        );
        let mut input = CropUpdateInput::new(id);
        input.name = payload.crop.name.clone();
        input.variety = payload.crop.variety.clone();
        input.area_per_unit = payload.crop.area_per_unit;
        input.revenue_per_area = payload.crop.revenue_per_area;
        input.region = payload.crop.region.clone();
        input.groups = payload.crop.groups.clone();
        input.is_reference = payload.crop.is_reference;
        input.updated_at = payload.crop.updated_at.clone();
        interactor.call(input).map_err(internal)?;

        match presenter.body {
            Some(Ok(entity)) => Ok(Json(crop_to_json(&entity, &[]))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn destroy_crop(
    State(state): State<AppState>,
    auth: MastersUserId,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = CropSqliteGateway::new(pool.clone());
        let crop_name = gateway
            .find_by_id(id)
            .map(|c| c.name)
            .unwrap_or_else(|_| "crop".into());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = state.locale_translator(&headers);
        let mut presenter = DestroyPresenter { body: None };
        let mut interactor = CropDestroyInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call(id).map_err(internal)?;

        match presenter.body {
            Some(Ok(output)) => Ok(Json(masters_destroy_undo_json(
                &output.undo,
                &format!("flash.crops.deleted:{crop_name}"),
            ))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

struct ListPresenter {
    body: Option<Result<Vec<CropEntity>, (StatusCode, Value)>>,
}

impl CropListOutputPort for ListPresenter {
    fn on_success(&mut self, rows: Vec<ReferencableListRow<CropEntity>>) {
        self.body = Some(Ok(rows.into_iter().map(|r| r.record).collect()));
    }

    fn on_failure(&mut self, error: ListFailure) {
        self.body = Some(Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [error_message(&error)]}),
        )));
    }
}

struct DetailPresenter {
    body: Option<Result<CropDetailOutput, (StatusCode, Value)>>,
}

impl CropDetailOutputPort for DetailPresenter {
    fn on_success(&mut self, output: CropDetailOutput) {
        self.body = Some(Ok(output));
    }

    fn on_failure(&mut self, error: DetailFailure) {
        self.body = Some(Err(detail_failure(error)));
    }
}

struct CreatePresenter {
    body: Option<Result<CropEntity, (StatusCode, Value)>>,
}

impl CropCreateOutputPort for CreatePresenter {
    fn on_success(&mut self, entity: CropEntity) {
        self.body = Some(Ok(entity));
    }

    fn on_failure(&mut self, error: CreateFailure) {
        self.body = Some(Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [error_message_create(&error)]}),
        )));
    }
}

struct UpdatePresenter {
    body: Option<Result<CropEntity, (StatusCode, Value)>>,
}

impl agrr_domain::crop::ports::CropUpdateOutputPort for UpdatePresenter {
    fn on_success(&mut self, entity: CropEntity) {
        self.body = Some(Ok(entity));
    }

    fn on_failure(&mut self, error: agrr_domain::crop::ports::UpdateFailure) {
        use agrr_domain::crop::ports::UpdateFailure;
        let (status, msg) = match error {
            UpdateFailure::Policy(_) => (
                StatusCode::FORBIDDEN,
                "crops.flash.no_permission".to_string(),
            ),
            UpdateFailure::ReferenceFlagChangeDenied(_) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "crops.flash.reference_flag_denied".to_string(),
            ),
            UpdateFailure::StaleUpdate => (StatusCode::CONFLICT, "stale_record".to_string()),
            UpdateFailure::Error(e) => (StatusCode::UNPROCESSABLE_ENTITY, e.message),
        };
        self.body = Some(Err((status, json!({"errors": [msg]}))));
    }
}

struct DestroyPresenter {
    body: Option<Result<agrr_domain::crop::dtos::CropDestroyOutput, (StatusCode, Value)>>,
}

impl CropDestroyOutputPort for DestroyPresenter {
    fn on_success(&mut self, output: agrr_domain::crop::dtos::CropDestroyOutput) {
        self.body = Some(Ok(output));
    }

    fn on_failure(&mut self, error: DestroyFailure) {
        self.body = Some(Err(destroy_failure(error)));
    }
}

fn error_message(error: &ListFailure) -> String {
    match error {
        ListFailure::Error(e) => e.message.clone(),
    }
}

fn error_message_create(error: &CreateFailure) -> String {
    match error {
        CreateFailure::LimitExceeded(e) => e.message.clone(),
        CreateFailure::Error(e) => e.message.clone(),
    }
}

fn detail_failure(error: DetailFailure) -> (StatusCode, Value) {
    match error {
        DetailFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["crops.flash.no_permission"]}),
        ),
        DetailFailure::Error(e) => {
            let status = if e.message == "Crop not found" {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            (status, json!({"errors": [e.message]}))
        }
    }
}

fn destroy_failure(error: DestroyFailure) -> (StatusCode, Value) {
    match error {
        DestroyFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["crops.flash.no_permission"]}),
        ),
        DestroyFailure::Error(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [e.message]}),
        ),
    }
}

fn auth_user(auth: MastersUserId) -> i64 {
    auth.0
}

fn internal(_: Box<dyn std::error::Error + Send + Sync>) -> (StatusCode, Json<Value>) {
    internal_error()
}

fn internal_error() -> (StatusCode, Json<Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"errors": ["internal"]})),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_adapters_sqlite::{CropSqliteGateway, SqlitePool};
    use tempfile::NamedTempFile;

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
                );",
            )?;
            Ok(())
        })
        .expect("schema");
        (pool, file)
    }

    use agrr_domain::crop::dtos::CropCreateLimitExceededFailure;
    use agrr_domain::crop::ports::{CropUpdateOutputPort, UpdateFailure};
    use agrr_domain::shared::dtos::{Error, ReferenceFlagChangeDeniedFailure};

    #[test]
    fn detail_failure_maps_policy_denied_to_403() {
        let (status, body) = detail_failure(DetailFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "crops.flash.no_permission");
    }

    #[test]
    fn detail_failure_maps_crop_not_found_to_404() {
        let (status, body) = detail_failure(DetailFailure::Error(Error::new("Crop not found")));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Crop not found");
    }

    #[test]
    fn detail_failure_maps_other_error_to_422() {
        let (status, body) = detail_failure(DetailFailure::Error(Error::new("db locked")));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "db locked");
    }

    #[test]
    fn destroy_failure_maps_policy_denied_to_403() {
        let (status, body) = destroy_failure(DestroyFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "crops.flash.no_permission");
    }

    #[test]
    fn error_message_create_maps_limit_exceeded() {
        let msg = error_message_create(&CreateFailure::LimitExceeded(
            CropCreateLimitExceededFailure::new("crops.limit.exceeded"),
        ));
        assert_eq!(msg, "crops.limit.exceeded");
    }

    #[test]
    fn update_presenter_maps_policy_denied_to_403() {
        let mut presenter = UpdatePresenter { body: None };
        presenter.on_failure(UpdateFailure::Policy(PolicyPermissionDenied));
        let Err((status, body)) = presenter.body.expect("failure body") else {
            panic!("expected failure");
        };
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "crops.flash.no_permission");
    }

    #[test]
    fn update_presenter_maps_reference_flag_change_to_422() {
        let mut presenter = UpdatePresenter { body: None };
        presenter.on_failure(UpdateFailure::ReferenceFlagChangeDenied(
            ReferenceFlagChangeDeniedFailure::new("crops.flash.reference_flag_denied", 9),
        ));
        let Err((status, body)) = presenter.body.expect("failure body") else {
            panic!("expected failure");
        };
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "crops.flash.reference_flag_denied");
    }

    #[test]
    fn update_presenter_maps_stale_update_to_409() {
        let mut presenter = UpdatePresenter { body: None };
        presenter.on_failure(UpdateFailure::StaleUpdate);
        let Err((status, body)) = presenter.body.expect("failure body") else {
            panic!("expected failure");
        };
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["errors"][0], "stale_record");
    }

    // Locks fail-open at show_crop (docs/spec-defects/06 item D): stages list Err → empty stages in JSON.
    #[test]
    fn show_crop_stages_empty_when_list_by_crop_id_fails() {
        let (pool, _file) = crop_test_pool();
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO crops (id, name, is_reference) VALUES (1, 'Tomato', 0)",
                [],
            )?;
            conn.execute("DROP TABLE crop_stages", [])?;
            Ok(())
        })
        .expect("seed crop and drop stages");
        let gateway = CropSqliteGateway::new(pool);
        let stages = gateway.list_by_crop_id(1).unwrap_or_default();
        assert!(
            stages.is_empty(),
            "unwrap_or_default must hide stage list DB errors from crop detail responses"
        );
    }
}
