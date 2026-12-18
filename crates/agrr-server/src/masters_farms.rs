//! Masters farms API — `/api/v1/masters/farms`

use crate::adapters::PassthroughTranslator;
use crate::adapters::SystemClock;
use crate::farm_weather_fetch::StartFarmWeatherFetchAdapter;
use crate::masters_auth::MastersUserId;
use crate::masters_json::{farm_field_to_json, farm_to_json, masters_destroy_undo_json};
use crate::state::AppState;
use agrr_adapters_sqlite::{
    FarmSqliteGateway, PersonalOrganizationSqliteGateway, UserLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::farm::dtos::{FarmCreateInput, FarmListInput, FarmUpdateInput};
use agrr_domain::farm::entities::FarmEntity;
use agrr_domain::farm::interactors::{
    FarmCreateInteractor, FarmDestroyInteractor, FarmDetailInteractor, FarmListInteractor,
    FarmUpdateInteractor,
};
use agrr_domain::farm::ports::{
    CreateFailure, DestroyFailure, DetailFailure, FarmCreateOutputPort, FarmDestroyOutputPort,
    FarmDetailOutputPort, FarmListOutputPort, FarmListSuccess, FarmUpdateOutputPort, ListFailure,
    UpdateFailure,
};
use agrr_domain::shared::gateways::UserLookupGateway;
use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;
use agrr_domain::shared::ports::ClockPort;
use agrr_domain::weather_data::gateways::StartFarmWeatherDataFetchPort;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

const FARM_REQUIRED_FIELDS_MSG: &str = "farms.validation.required_fields";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/masters/farms", get(list_farms).post(create_farm))
        .route(
            "/api/v1/masters/farms/{id}",
            get(show_farm)
                .patch(update_farm)
                .put(update_farm)
                .delete(destroy_farm),
        )
        .route(
            "/api/v1/masters/farms/{id}/fetch_weather_data",
            post(fetch_farm_weather_data),
        )
}

#[derive(Deserialize)]
struct FarmBody {
    farm: FarmAttrs,
}

#[derive(Deserialize)]
struct FarmAttrs {
    name: Option<String>,
    region: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

async fn list_farms(
    State(state): State<AppState>,
    auth: MastersUserId,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let user = user_lookup.find(user_id);
        let mut presenter = ListPresenter { body: None };
        let mut interactor =
            FarmListInteractor::new(&mut presenter, user_id, &gateway, &scope_gateway);
        interactor
            .call(Some(FarmListInput::new(user.admin)))
            .map_err(internal)?;

        match presenter.body {
            Some(Ok(farms)) => Ok(Json(json!(farms
                .iter()
                .map(farm_to_json)
                .collect::<Vec<_>>()))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn show_farm(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let mut presenter = DetailPresenter { body: None };
        let mut interactor = FarmDetailInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call(id).map_err(internal)?;

        match presenter.body {
            Some(Ok(detail)) => {
                let mut farm_json = farm_to_json(&detail.farm);
                if let Some(obj) = farm_json.as_object_mut() {
                    obj.insert(
                        "fields".into(),
                        json!(detail
                            .fields
                            .iter()
                            .map(farm_field_to_json)
                            .collect::<Vec<_>>()),
                    );
                }
                Ok(Json(farm_json))
            }
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn create_farm(
    State(state): State<AppState>,
    auth: MastersUserId,
    Json(payload): Json<FarmBody>,
) -> Result<(StatusCode, Json<Value>), (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let attrs = &payload.farm;
        if attrs.name.as_deref().unwrap_or("").is_empty()
            || attrs.region.as_deref().unwrap_or("").is_empty()
            || attrs.latitude.is_none()
            || attrs.longitude.is_none()
        {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"errors": [FARM_REQUIRED_FIELDS_MSG]})),
            ));
        }
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool.clone());
        let personal_org_gateway = PersonalOrganizationSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let weather_fetch = StartFarmWeatherFetchAdapter::new(state.clone());
        let clock = SystemClock;
        let mut presenter = CreatePresenter { body: None };
        let mut interactor = FarmCreateInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
            &weather_fetch,
            &clock,
            &scope_gateway,
            &personal_org_gateway,
        );
        let input = FarmCreateInput::new(
            attrs.name.clone().unwrap(),
            attrs.region.clone(),
            attrs.latitude,
            attrs.longitude,
        );
        interactor.call(input).map_err(internal)?;

        match presenter.body {
            Some(Ok(entity)) => Ok((StatusCode::CREATED, Json(farm_to_json(&entity)))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn update_farm(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
    Json(payload): Json<FarmBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let translator = PassthroughTranslator;
        let weather_fetch = StartFarmWeatherFetchAdapter::new(state.clone());
        let clock = SystemClock;
        let mut presenter = UpdatePresenter { body: None };
        let mut interactor = FarmUpdateInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &translator,
            &user_lookup,
            &weather_fetch,
            &clock,
            &scope_gateway,
        );
        let input = FarmUpdateInput {
            farm_id: id,
            name: payload.farm.name.clone(),
            region: payload.farm.region.clone(),
            latitude: payload.farm.latitude,
            longitude: payload.farm.longitude,
        };
        interactor.call(input).map_err(internal)?;

        match presenter.body {
            Some(Ok(entity)) => Ok(Json(farm_to_json(&entity))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

async fn fetch_farm_weather_data(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool.clone());
        let mut presenter = DetailPresenter { body: None };
        let mut interactor = FarmDetailInteractor::new(
            &mut presenter,
            user_id,
            &gateway,
            &user_lookup,
            &scope_gateway,
        );
        interactor.call(id).map_err(internal)?;

        match presenter.body {
            Some(Err((status, body))) => Err((status, Json(body))),
            Some(Ok(_)) => {
                let weather_fetch = StartFarmWeatherFetchAdapter::new(state.clone());
                let clock = SystemClock;
                weather_fetch.call(id, clock.today());

                let gateway = FarmSqliteGateway::new(state.sqlite.clone());
                let user_lookup = UserLookupSqliteGateway::new(state.sqlite.clone());
                let scope_gateway = UserOrganizationScopeSqliteGateway::new(state.sqlite.clone());
                let mut presenter = DetailPresenter { body: None };
                let mut interactor = FarmDetailInteractor::new(
                    &mut presenter,
                    user_id,
                    &gateway,
                    &user_lookup,
                    &scope_gateway,
                );
                interactor.call(id).map_err(internal)?;
                match presenter.body {
                    Some(Ok(detail)) => {
                        let mut farm_json = farm_to_json(&detail.farm);
                        if let Some(obj) = farm_json.as_object_mut() {
                            obj.insert(
                                "fields".into(),
                                json!(detail
                                    .fields
                                    .iter()
                                    .map(farm_field_to_json)
                                    .collect::<Vec<_>>()),
                            );
                        }
                        Ok(Json(farm_json))
                    }
                    Some(Err((status, body))) => Err((status, Json(body))),
                    None => Err(internal_error()),
                }
            }
            None => Err(internal_error()),
        }
    })
    .await
}

async fn destroy_farm(
    State(state): State<AppState>,
    auth: MastersUserId,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        let pool = state.sqlite.clone();
        let gateway = FarmSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool.clone());
        let translator = state.locale_translator(&headers);
        let mut presenter = DestroyPresenter { body: None };
        let mut interactor = FarmDestroyInteractor::new(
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
                &format!("flash.farms.deleted:{}", output.farm_name),
            ))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

struct ListPresenter {
    body: Option<Result<Vec<FarmEntity>, (StatusCode, Value)>>,
}

impl FarmListOutputPort for ListPresenter {
    fn on_success(&mut self, result: FarmListSuccess) {
        self.body = Some(Ok(result.farms));
    }

    fn on_failure(&mut self, error: ListFailure) {
        self.body = Some(Err(list_failure(error)));
    }
}

struct DetailPresenter {
    body: Option<Result<agrr_domain::farm::dtos::FarmDetailOutput, (StatusCode, Value)>>,
}

impl FarmDetailOutputPort for DetailPresenter {
    fn on_success(&mut self, output: agrr_domain::farm::dtos::FarmDetailOutput) {
        self.body = Some(Ok(output));
    }

    fn on_failure(&mut self, error: DetailFailure) {
        self.body = Some(Err(detail_failure(error)));
    }
}

struct CreatePresenter {
    body: Option<Result<FarmEntity, (StatusCode, Value)>>,
}

impl FarmCreateOutputPort for CreatePresenter {
    fn on_success(&mut self, entity: FarmEntity) {
        self.body = Some(Ok(entity));
    }

    fn on_failure(&mut self, error: CreateFailure) {
        self.body = Some(Err(create_failure(error)));
    }
}

struct UpdatePresenter {
    body: Option<Result<FarmEntity, (StatusCode, Value)>>,
}

impl FarmUpdateOutputPort for UpdatePresenter {
    fn on_success(&mut self, entity: FarmEntity) {
        self.body = Some(Ok(entity));
    }

    fn on_failure(&mut self, error: UpdateFailure) {
        self.body = Some(Err(update_failure(error)));
    }
}

struct DestroyPresenter {
    body: Option<Result<agrr_domain::farm::dtos::FarmDestroyOutput, (StatusCode, Value)>>,
}

impl FarmDestroyOutputPort for DestroyPresenter {
    fn on_success(&mut self, output: agrr_domain::farm::dtos::FarmDestroyOutput) {
        self.body = Some(Ok(output));
    }

    fn on_failure(&mut self, error: DestroyFailure) {
        self.body = Some(Err(destroy_failure(error)));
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

fn list_failure(error: ListFailure) -> (StatusCode, Value) {
    match error {
        ListFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["farms.flash.no_permission"]}),
        ),
        ListFailure::Error(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [e.message]}),
        ),
    }
}

fn detail_failure(error: DetailFailure) -> (StatusCode, Value) {
    match error {
        DetailFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["farms.flash.no_permission"]}),
        ),
        DetailFailure::Error(e) => (StatusCode::NOT_FOUND, json!({"errors": [e.message]})),
    }
}

fn create_failure(error: CreateFailure) -> (StatusCode, Value) {
    let msg = match error {
        CreateFailure::LimitExceeded(e) => e.message,
        CreateFailure::Error(e) => e.message,
    };
    (StatusCode::UNPROCESSABLE_ENTITY, json!({"errors": [msg]}))
}

fn update_failure(error: UpdateFailure) -> (StatusCode, Value) {
    match error {
        UpdateFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["farms.flash.no_permission"]}),
        ),
        UpdateFailure::Error(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [e.message]}),
        ),
    }
}

fn destroy_failure(error: DestroyFailure) -> (StatusCode, Value) {
    match error {
        DestroyFailure::Policy(PolicyPermissionDenied) => (
            StatusCode::FORBIDDEN,
            json!({"errors": ["farms.flash.no_permission"]}),
        ),
        DestroyFailure::Error(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"errors": [e.message]}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::farm::dtos::FarmCreateLimitExceededFailure;
    use agrr_domain::shared::dtos::Error;

    #[test]
    fn list_failure_maps_policy_denied_to_403() {
        let (status, body) = list_failure(ListFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "farms.flash.no_permission");
    }

    #[test]
    fn detail_failure_maps_policy_denied_to_403() {
        let (status, body) = detail_failure(DetailFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "farms.flash.no_permission");
    }

    #[test]
    fn detail_failure_maps_not_found_to_404() {
        let (status, body) = detail_failure(DetailFailure::Error(Error::new("farm not found")));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "farm not found");
    }

    #[test]
    fn create_failure_maps_limit_exceeded_to_422() {
        let (status, body) = create_failure(CreateFailure::LimitExceeded(
            FarmCreateLimitExceededFailure::new("farms.limit.exceeded"),
        ));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "farms.limit.exceeded");
    }

    #[test]
    fn update_failure_maps_policy_denied_to_403() {
        let (status, body) = update_failure(UpdateFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "farms.flash.no_permission");
    }

    #[test]
    fn destroy_failure_maps_policy_denied_to_403() {
        let (status, body) = destroy_failure(DestroyFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["errors"][0], "farms.flash.no_permission");
    }
}
