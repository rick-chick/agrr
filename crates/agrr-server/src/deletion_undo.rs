//! `POST /undo_deletion` — restore a soft-deleted resource (JSON API).

use crate::adapters::SystemClock;
use crate::state::AppState;
use crate::work_record_photos::work_record_photo_store;
use agrr_adapters_sqlite::deletion_undo::photo_finalize::finalize_deferred_photo_objects;
use agrr_adapters_sqlite::DeletionUndoSqliteGateway;
use agrr_domain::deletion_undo::dtos::{DeletionUndoRestoreInput, DeletionUndoRestoreOutput};
use agrr_domain::deletion_undo::interactors::DeletionUndoRestoreInteractor;
use agrr_domain::deletion_undo::ports::DeletionUndoRestoreOutputPort;
use agrr_domain::shared::dtos::Error;
use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new().route("/undo_deletion", post(restore))
}

#[derive(Deserialize)]
struct RestoreBody {
    undo_token: String,
}

struct RestorePresenter {
    status: StatusCode,
    body: Value,
}

impl DeletionUndoRestoreOutputPort for RestorePresenter {
    fn on_success(&mut self, output: DeletionUndoRestoreOutput) {
        self.status = StatusCode::OK;
        self.body = json!({
            "status": output.status,
            "undo_token": output.undo_token,
        });
    }

    fn on_failure(&mut self, error: Error) {
        let msg = error.message;
        let (status, display) = classify_restore_error(&msg);
        self.status = status;
        self.body = json!({ "status": "error", "errors": [display] });
    }
}

fn classify_restore_error(message: &str) -> (StatusCode, String) {
    let lower = message.to_lowercase();
    if lower.contains("not found") {
        (StatusCode::NOT_FOUND, message.to_string())
    } else if lower.contains("expired") || lower.contains("token") {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Undo token has expired".to_string(),
        )
    } else if lower.contains("conflict") {
        (StatusCode::CONFLICT, message.to_string())
    } else {
        (StatusCode::INTERNAL_SERVER_ERROR, message.to_string())
    }
}

async fn restore(
    State(state): State<AppState>,
    Json(body): Json<RestoreBody>,
) -> (StatusCode, Json<Value>) {
    match crate::blocking::run_blocking_http(move || {
        let gateway = DeletionUndoSqliteGateway::new(state.sqlite.clone());
        let clock = SystemClock;
        let mut presenter = RestorePresenter {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({"status": "error", "errors": ["no response"]}),
        };
        let undo_token = body.undo_token.clone();
        let input = DeletionUndoRestoreInput::new(body.undo_token);
        let mut interactor = DeletionUndoRestoreInteractor::new(&mut presenter, &gateway, &clock);
        interactor.call(input);

        if presenter.status == StatusCode::UNPROCESSABLE_ENTITY {
            if let Ok(store) = work_record_photo_store() {
                let _ = finalize_deferred_photo_objects(&gateway, &undo_token, store.as_ref());
            }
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

    #[test]
    fn classify_restore_error_maps_not_found_to_404() {
        let (status, msg) = classify_restore_error("Record not found");
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(msg, "Record not found");
    }

    #[test]
    fn classify_restore_error_maps_expired_token_to_sanitized_message() {
        let (status, msg) = classify_restore_error("undo token expired");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(msg, "Undo token has expired");
    }

    #[test]
    fn classify_restore_error_maps_conflict_to_409() {
        let (status, _) = classify_restore_error("restore conflict");
        assert_eq!(status, StatusCode::CONFLICT);
    }

    #[test]
    fn classify_restore_error_maps_invalid_token_substring_to_sanitized_422() {
        let (status, msg) = classify_restore_error("invalid undo token");
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(msg, "Undo token has expired");
    }

    #[test]
    fn classify_restore_error_maps_unknown_message_to_500() {
        let (status, msg) = classify_restore_error("database unavailable");
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(msg, "database unavailable");
    }
}
