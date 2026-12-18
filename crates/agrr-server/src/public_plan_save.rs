//! `POST /api/v1/public_plans/save_plan` — authenticated public plan → private copy.

use crate::adapters::{NoopLogger, PassthroughTranslator};
use crate::session_auth::user_id_from_session;
use crate::state::AppState;
use agrr_adapters_sqlite::{
    CultivationPlanSqliteGateway, FarmSqliteGateway, PersonalOrganizationSqliteGateway,
    PublicPlanSavePersistenceSqliteAdapter, PublicPlanSaveReadSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::cultivation_plan::dtos::{
    PublicPlanSaveFailure, PublicPlanSaveInput, PublicPlanSaveSuccess,
};
use agrr_domain::cultivation_plan::interactors::PublicPlanSaveInteractor;
use agrr_domain::cultivation_plan::ports::PublicPlanSaveFromSessionOutputPort;
use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/v1/public_plans/save_plan", post(save_plan))
}

#[derive(Deserialize)]
struct SavePlanBody {
    plan_id: Option<i64>,
}

struct SavePresenter {
    status: StatusCode,
    body: Value,
}

impl PublicPlanSaveFromSessionOutputPort for SavePresenter {
    fn on_success(&mut self, success: PublicPlanSaveSuccess) {
        self.status = StatusCode::OK;
        self.body = json!({
            "success": true,
            "cultivation_plan_id": success.cultivation_plan_id,
            "plan_reused": success.plan_reused,
        });
    }

    fn on_failure(&mut self, failure: PublicPlanSaveFailure) {
        let (status, error) = match failure.kind.as_str() {
            PublicPlanSaveFailure::KIND_MISSING_PLAN_ID => {
                (StatusCode::BAD_REQUEST, "plan_id is required".to_string())
            }
            PublicPlanSaveFailure::KIND_PLAN_NOT_FOUND => {
                (StatusCode::NOT_FOUND, "Plan not found".to_string())
            }
            PublicPlanSaveFailure::KIND_SAVE_FAILED => (
                StatusCode::UNPROCESSABLE_ENTITY,
                failure.message.unwrap_or_else(|| "Save failed".into()),
            ),
            _ => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal server error".to_string(),
            ),
        };
        self.status = status;
        self.body = json!({"success": false, "errors": [error]});
    }
}

async fn save_plan(
    State(state): State<AppState>,
    jar: CookieJar,
    Json(body): Json<SavePlanBody>,
) -> (StatusCode, Json<Value>) {
    match crate::blocking::run_blocking_http(move || {
        let user_id = match user_id_from_session(&state, &jar) {
            Ok(id) => id,
            Err(status) => {
                return (
                    status,
                    Json(json!({"success": false, "errors": ["unauthorized"]})),
                );
            }
        };
        let pool = state.sqlite.clone();
        let read_gateway = PublicPlanSaveReadSqliteGateway::new(pool.clone());
        let farm_gateway = FarmSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool.clone());
        let personal_org_gateway = PersonalOrganizationSqliteGateway::new(pool.clone());
        let txn_gateway = CultivationPlanSqliteGateway::new(pool.clone());
        let persistence = PublicPlanSavePersistenceSqliteAdapter::new(pool);
        let logger = NoopLogger;
        let translator = PassthroughTranslator;
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({"success": false, "errors": ["no response"]}),
        };
        let input = PublicPlanSaveInput {
            plan_id: body.plan_id,
            user_id,
            session_data: None,
        };
        let mut interactor = PublicPlanSaveInteractor::new(
            &mut presenter,
            &txn_gateway,
            &read_gateway,
            &farm_gateway,
            &persistence,
            &logger,
            &translator,
            &scope_gateway,
            &personal_org_gateway,
        );
        if interactor.call(&input).is_err() {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"success": false, "errors": ["internal"]})),
            );
        }
        (presenter.status, Json(presenter.body))
    })
    .await
    {
        Ok(response) => response,
        Err(error) => error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::cultivation_plan::dtos::PublicPlanSaveFailure;

    #[test]
    fn save_presenter_success_includes_plan_id_and_reused_flag() {
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({}),
        };
        presenter.on_success(PublicPlanSaveSuccess::new(Some(99), true));
        assert_eq!(presenter.status, StatusCode::OK);
        assert_eq!(presenter.body["success"], true);
        assert_eq!(presenter.body["cultivation_plan_id"], 99);
        assert_eq!(presenter.body["plan_reused"], true);
    }

    #[test]
    fn save_presenter_missing_plan_id_maps_to_400() {
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({}),
        };
        presenter.on_failure(PublicPlanSaveFailure::new(
            PublicPlanSaveFailure::KIND_MISSING_PLAN_ID,
            None,
        ));
        assert_eq!(presenter.status, StatusCode::BAD_REQUEST);
        assert_eq!(presenter.body["errors"][0], "plan_id is required");
    }

    #[test]
    fn save_presenter_plan_not_found_maps_to_404() {
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({}),
        };
        presenter.on_failure(PublicPlanSaveFailure::new(
            PublicPlanSaveFailure::KIND_PLAN_NOT_FOUND,
            None,
        ));
        assert_eq!(presenter.status, StatusCode::NOT_FOUND);
        assert_eq!(presenter.body["errors"][0], "Plan not found");
    }

    #[test]
    fn save_presenter_save_failed_uses_message_or_default() {
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({}),
        };
        presenter.on_failure(PublicPlanSaveFailure::new(
            PublicPlanSaveFailure::KIND_SAVE_FAILED,
            Some("quota exceeded".into()),
        ));
        assert_eq!(presenter.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(presenter.body["errors"][0], "quota exceeded");

        presenter.on_failure(PublicPlanSaveFailure::new(
            PublicPlanSaveFailure::KIND_SAVE_FAILED,
            None,
        ));
        assert_eq!(presenter.body["errors"][0], "Save failed");
    }

    #[test]
    fn save_presenter_unknown_kind_maps_to_internal_error() {
        let mut presenter = SavePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({}),
        };
        presenter.on_failure(PublicPlanSaveFailure::new(
            PublicPlanSaveFailure::KIND_UNEXPECTED,
            Some("db blew up".into()),
        ));
        assert_eq!(presenter.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(presenter.body["errors"][0], "Internal server error");
    }
}
