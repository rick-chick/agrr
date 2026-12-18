//! Nested crop pesticides index — `/api/v1/masters/crops/{crop_id}/pesticides`.

use crate::masters_auth::MastersUserId;
use crate::masters_crop_context::{auth_user, internal_error, load_user_non_reference_crop};
use crate::state::AppState;
use agrr_adapters_sqlite::{
    PesticideCropSqliteGateway, PesticideSqliteGateway, UserLookupSqliteGateway,
};
use agrr_domain::pesticide::entities::PesticideEntity;
use agrr_domain::pesticide::interactors::MastersCropPesticidesIndexInteractor;
use agrr_domain::pesticide::ports::MastersCropPesticidesIndexOutputPort;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/masters/crops/{crop_id}/pesticides", get(index))
}

fn pesticide_json(e: &PesticideEntity) -> Value {
    json!({
        "id": e.id,
        "user_id": e.user_id,
        "name": e.name,
        "active_ingredient": e.active_ingredient,
        "description": e.description,
        "crop_id": e.crop_id,
        "pest_id": e.pest_id,
        "region": e.region,
        "is_reference": e.is_reference,
        "created_at": e.created_at,
        "updated_at": e.updated_at,
    })
}

async fn index(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(crop_id): Path<i64>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth_user(auth);
        load_user_non_reference_crop(&state, user_id, crop_id)?;
        let pool = state.sqlite.clone();
        let pesticide_gateway = PesticideSqliteGateway::new(pool.clone());
        let crop_gateway = PesticideCropSqliteGateway::new(pool.clone());
        let user_lookup = UserLookupSqliteGateway::new(pool);
        struct Port {
            body: Option<Result<Json<Value>, (StatusCode, Json<Value>)>>,
        }
        impl MastersCropPesticidesIndexOutputPort for Port {
            fn on_success(&mut self, pesticides: Vec<PesticideEntity>) {
                let payload: Vec<_> = pesticides.iter().map(pesticide_json).collect();
                self.body = Some(Ok(Json(json!(payload))));
            }
            fn on_not_found(&mut self) {
                let (status, body) = crop_pesticides_index_crop_not_found();
                self.body = Some(Err((status, Json(body))));
            }
        }
        let mut port = Port { body: None };
        let mut interactor = MastersCropPesticidesIndexInteractor::new(
            &mut port,
            user_id,
            &user_lookup,
            &pesticide_gateway,
            &crop_gateway,
        );
        interactor.call(crop_id).map_err(|_| internal_error())?;
        match port.body {
            Some(Ok(json)) => Ok(json),
            Some(Err(e)) => Err(e),
            None => Err(internal_error()),
        }
    })
    .await
}

fn crop_pesticides_index_crop_not_found() -> (StatusCode, Value) {
    (StatusCode::NOT_FOUND, json!({"errors": ["Crop not found"]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::pesticide::entities::{PesticideEntity, PesticideEntityAttrs};

    fn sample_pesticide() -> PesticideEntity {
        PesticideEntity::new(PesticideEntityAttrs {
            id: 7,
            user_id: Some(2),
            name: "Sample spray".into(),
            active_ingredient: Some("active".into()),
            description: Some("desc".into()),
            crop_id: Some(10),
            pest_id: Some(20),
            region: Some("jp".into()),
            is_reference: false,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-02T00:00:00Z".into(),
        })
        .expect("valid pesticide")
    }

    #[test]
    fn crop_pesticides_index_crop_not_found_maps_to_404() {
        let (status, body) = crop_pesticides_index_crop_not_found();
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "Crop not found");
    }

    #[test]
    fn pesticide_json_exposes_association_and_metadata_fields() {
        let value = pesticide_json(&sample_pesticide());
        assert_eq!(value["id"], 7);
        assert_eq!(value["name"], "Sample spray");
        assert_eq!(value["crop_id"], 10);
        assert_eq!(value["pest_id"], 20);
        assert_eq!(value["active_ingredient"], "active");
        assert_eq!(value["is_reference"], false);
    }
}
