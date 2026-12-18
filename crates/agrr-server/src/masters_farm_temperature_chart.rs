//! `GET /api/v1/masters/farms/{id}/temperature_chart`

use crate::adapters::SystemClock;
use crate::api_error::{extend_failure, single_failure};
use crate::masters_auth::MastersUserId;
use crate::state::AppState;
use agrr_adapters_sqlite::{
    FarmSqliteGateway, FarmTemperatureChartWeatherFromStorageGateway, UserLookupSqliteGateway,
    UserOrganizationScopeSqliteGateway,
};
use agrr_domain::farm::dtos::{
    FarmTemperatureChartInput, FarmTemperatureChartOutput, FarmTemperatureChartPoint,
};
use agrr_domain::farm::interactors::FarmTemperatureChartInteractor;
use agrr_domain::farm::ports::{FarmTemperatureChartOutputPort, TemperatureChartFailure};
use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/masters/farms/{id}/temperature_chart",
        get(show_farm_temperature_chart),
    )
}

#[derive(Deserialize)]
struct TemperatureChartQuery {
    period: Option<String>,
}

async fn show_farm_temperature_chart(
    State(state): State<AppState>,
    auth: MastersUserId,
    Path(farm_id): Path<i64>,
    Query(query): Query<TemperatureChartQuery>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    crate::blocking::run_blocking_http_result(move || {
        let user_id = auth.0;
        let pool = state.sqlite.clone();
        let farm_gateway = FarmSqliteGateway::new(pool.clone());
        let weather_gateway =
            FarmTemperatureChartWeatherFromStorageGateway::new(state.weather_data.as_ref());
        let user_lookup = UserLookupSqliteGateway::new(pool.clone());
        let scope_gateway = UserOrganizationScopeSqliteGateway::new(pool);
        let clock = SystemClock;

        let mut presenter = TemperatureChartPresenter { body: None };
        let mut interactor = FarmTemperatureChartInteractor::new(
            &mut presenter,
            user_id,
            &farm_gateway,
            &weather_gateway,
            &clock,
            &user_lookup,
            &scope_gateway,
        );

        interactor
            .call(FarmTemperatureChartInput::new(farm_id, query.period))
            .map_err(internal)?;

        match presenter.body {
            Some(Ok(output)) => Ok(Json(temperature_chart_to_json(&output))),
            Some(Err((status, body))) => Err((status, Json(body))),
            None => Err(internal_error()),
        }
    })
    .await
}

struct TemperatureChartPresenter {
    body: Option<Result<FarmTemperatureChartOutput, (StatusCode, Value)>>,
}

impl FarmTemperatureChartOutputPort for TemperatureChartPresenter {
    fn on_success(&mut self, output: FarmTemperatureChartOutput) {
        self.body = Some(Ok(output));
    }

    fn on_failure(&mut self, error: TemperatureChartFailure) {
        self.body = Some(Err(temperature_chart_failure(error)));
    }
}

fn temperature_chart_to_json(output: &FarmTemperatureChartOutput) -> Value {
    json!({
        "farm_id": output.farm_id,
        "period": output.period,
        "start_date": output.start_date.to_string(),
        "end_date": output.end_date.to_string(),
        "observed_only": output.observed_only,
        "data_quality": {
            "expected_days": output.data_quality.expected_days,
            "present_days": output.data_quality.present_days,
            "missing_days": output.data_quality.missing_days,
        },
        "points": output.points.iter().map(point_to_json).collect::<Vec<_>>(),
    })
}

fn point_to_json(point: &FarmTemperatureChartPoint) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("date".into(), json!(point.date.to_string()));
    if let Some(v) = point.temperature_min {
        obj.insert("temperature_min".into(), json!(v));
    }
    if let Some(v) = point.temperature_mean {
        obj.insert("temperature_mean".into(), json!(v));
    }
    if let Some(v) = point.temperature_max {
        obj.insert("temperature_max".into(), json!(v));
    }
    Value::Object(obj)
}

fn temperature_chart_failure(error: TemperatureChartFailure) -> (StatusCode, Value) {
    match error {
        TemperatureChartFailure::Policy(PolicyPermissionDenied) => {
            (StatusCode::NOT_FOUND, single_failure("not_found"))
        }
        TemperatureChartFailure::NotFound(e) => (StatusCode::NOT_FOUND, single_failure(&e.message)),
        TemperatureChartFailure::WeatherNotReady { status, progress } => (
            StatusCode::CONFLICT,
            extend_failure(
                single_failure("weather_data_not_ready"),
                json!({
                    "weather_data_status": status,
                    "weather_data_progress": progress,
                }),
            ),
        ),
        TemperatureChartFailure::MissingWeatherLocation(e) => {
            (StatusCode::UNPROCESSABLE_ENTITY, single_failure(&e.message))
        }
        TemperatureChartFailure::Storage(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            single_failure(&e.message),
        ),
    }
}

fn internal(error: Box<dyn std::error::Error + Send + Sync>) -> (StatusCode, Json<Value>) {
    let _ = error;
    internal_error()
}

fn internal_error() -> (StatusCode, Json<Value>) {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(single_failure("internal")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use agrr_domain::shared::dtos::Error;
    use agrr_domain::shared::policies::policy_permission_denied::PolicyPermissionDenied;

    #[test]
    fn temperature_chart_failure_maps_policy_denied_to_404() {
        let (status, body) =
            temperature_chart_failure(TemperatureChartFailure::Policy(PolicyPermissionDenied));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "not_found");
    }

    #[test]
    fn temperature_chart_failure_maps_weather_not_ready_to_409() {
        let (status, body) = temperature_chart_failure(TemperatureChartFailure::WeatherNotReady {
            status: "fetching".into(),
            progress: 42,
        });
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["errors"][0], "weather_data_not_ready");
        assert_eq!(body["weather_data_status"], "fetching");
        assert_eq!(body["weather_data_progress"], 42);
    }

    #[test]
    fn temperature_chart_failure_maps_not_found_message() {
        let (status, body) = temperature_chart_failure(TemperatureChartFailure::NotFound(
            Error::new("missing farm"),
        ));
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["errors"][0], "missing farm");
    }

    #[test]
    fn temperature_chart_failure_maps_missing_weather_location_to_422() {
        let (status, body) =
            temperature_chart_failure(TemperatureChartFailure::MissingWeatherLocation(Error::new(
                "farm has no weather location",
            )));
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["errors"][0], "farm has no weather location");
    }

    #[test]
    fn temperature_chart_failure_maps_storage_error_to_500() {
        let (status, body) =
            temperature_chart_failure(TemperatureChartFailure::Storage(Error::new("sqlite busy")));
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["errors"][0], "sqlite busy");
    }

    #[test]
    fn temperature_chart_to_json_maps_dates_quality_and_sparse_points() {
        use agrr_domain::farm::dtos::{
            FarmTemperatureChartDataQuality, FarmTemperatureChartOutput, FarmTemperatureChartPoint,
        };
        use time::macros::date;

        let output = FarmTemperatureChartOutput {
            farm_id: 7,
            period: "year".into(),
            start_date: date!(2026 - 01 - 01),
            end_date: date!(2026 - 12 - 31),
            observed_only: true,
            data_quality: FarmTemperatureChartDataQuality {
                expected_days: 365,
                present_days: 360,
                missing_days: 5,
            },
            points: vec![
                FarmTemperatureChartPoint {
                    date: date!(2026 - 06 - 01),
                    temperature_min: Some(12.0),
                    temperature_mean: None,
                    temperature_max: Some(28.5),
                },
                FarmTemperatureChartPoint {
                    date: date!(2026 - 06 - 02),
                    temperature_min: None,
                    temperature_mean: None,
                    temperature_max: None,
                },
            ],
        };

        let body = temperature_chart_to_json(&output);

        assert_eq!(body["farm_id"], 7);
        assert_eq!(body["period"], "year");
        assert_eq!(body["start_date"], "2026-01-01");
        assert_eq!(body["end_date"], "2026-12-31");
        assert_eq!(body["observed_only"], true);
        assert_eq!(body["data_quality"]["expected_days"], 365);
        assert_eq!(body["data_quality"]["present_days"], 360);
        assert_eq!(body["data_quality"]["missing_days"], 5);
        let points = body["points"].as_array().expect("points array");
        assert_eq!(points.len(), 2);
        assert_eq!(points[0]["date"], "2026-06-01");
        assert_eq!(points[0]["temperature_min"], 12.0);
        assert!(points[0].get("temperature_mean").is_none());
        assert_eq!(points[0]["temperature_max"], 28.5);
        assert_eq!(points[1]["date"], "2026-06-02");
        assert!(points[1].get("temperature_min").is_none());
        assert!(points[1].get("temperature_mean").is_none());
        assert!(points[1].get("temperature_max").is_none());
    }

    #[test]
    fn temperature_chart_to_json_emits_empty_points_array() {
        use agrr_domain::farm::dtos::{
            FarmTemperatureChartDataQuality, FarmTemperatureChartOutput,
        };
        use time::macros::date;

        let output = FarmTemperatureChartOutput {
            farm_id: 1,
            period: "month".into(),
            start_date: date!(2026 - 03 - 01),
            end_date: date!(2026 - 03 - 31),
            observed_only: false,
            data_quality: FarmTemperatureChartDataQuality {
                expected_days: 31,
                present_days: 0,
                missing_days: 31,
            },
            points: vec![],
        };

        let body = temperature_chart_to_json(&output);
        let points = body["points"].as_array().expect("points array");
        assert!(points.is_empty());
    }
}
