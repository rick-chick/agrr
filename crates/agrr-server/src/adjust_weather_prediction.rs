//! Ruby: `AdjustWeatherPredictionActiveRecordGateway` — WeatherPredictionInteractor wiring for adjust/add_crop.

use agrr_adapters_agrr::PredictionDaemonGateway;
use agrr_domain::cultivation_plan::gateways::{
    AdjustWeatherPredictionGateway, WeatherPredictionService,
};
use agrr_domain::cultivation_plan::normalizers::entry_schedule_weather_preparer;
use agrr_domain::shared::hash::present;
use agrr_domain::shared::ports::LoggerPort;
use agrr_domain::weather_data::dtos::{CultivationPlanWeather, WeatherLocation};
use agrr_domain::weather_data::gateways::{
    PredictedWeatherMetadataGateway, PredictedWeatherStoreGateway, WeatherDataGateway,
};
use agrr_domain::weather_data::helpers::normalize_nested_weather_data;
use agrr_domain::weather_data::interactors::WeatherPredictionInteractor;
use agrr_domain::weather_data::WeatherPredictionError;
use serde_json::Value;
use std::sync::Arc;
use time::Date;

use crate::adapters::{StderrLogger, SystemClock};
use crate::state::AppState;
use crate::weather_prediction_anchors::SystemWeatherPredictionAnchors;

#[derive(Clone)]
pub struct SqliteAdjustWeatherPredictionGateway {
    weather_gateway: Arc<dyn WeatherDataGateway>,
    metadata: Arc<dyn PredictedWeatherMetadataGateway>,
    store: Arc<dyn PredictedWeatherStoreGateway>,
}

impl SqliteAdjustWeatherPredictionGateway {
    pub fn new(
        weather_gateway: Arc<dyn WeatherDataGateway>,
        metadata: Arc<dyn PredictedWeatherMetadataGateway>,
        store: Arc<dyn PredictedWeatherStoreGateway>,
    ) -> Self {
        Self {
            weather_gateway,
            metadata,
            store,
        }
    }

    pub fn from_state(state: &AppState) -> Self {
        Self::new(
            state.weather_data.clone(),
            state.predicted_weather.metadata.clone(),
            state.predicted_weather.store.clone(),
        )
    }
}

impl AdjustWeatherPredictionGateway for SqliteAdjustWeatherPredictionGateway {
    fn prediction_service(
        &self,
        weather_location: &WeatherLocation,
    ) -> Result<Box<dyn WeatherPredictionService>, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Box::new(OwnedWeatherPredictionService {
            weather_location: weather_location.clone(),
            logger: StderrLogger,
            metadata: self.metadata.clone(),
            store: self.store.clone(),
            weather_gateway: self.weather_gateway.clone(),
            prediction_gateway: PredictionDaemonGateway::from_env(),
            clock: SystemClock,
            anchors: SystemWeatherPredictionAnchors,
        }))
    }
}

struct OwnedWeatherPredictionService {
    weather_location: WeatherLocation,
    logger: StderrLogger,
    metadata: Arc<dyn PredictedWeatherMetadataGateway>,
    store: Arc<dyn PredictedWeatherStoreGateway>,
    weather_gateway: Arc<dyn WeatherDataGateway>,
    prediction_gateway: PredictionDaemonGateway,
    clock: SystemClock,
    anchors: SystemWeatherPredictionAnchors,
}

impl OwnedWeatherPredictionService {
    fn with_interactor<R>(
        &self,
        f: impl FnOnce(&WeatherPredictionInteractor<'_>) -> R,
    ) -> Result<R, WeatherPredictionError> {
        let interactor = WeatherPredictionInteractor::new(
            self.weather_location.clone(),
            self.metadata.as_ref(),
            self.store.as_ref(),
            self.weather_gateway.as_ref(),
            &self.prediction_gateway,
            &self.logger,
            &self.clock,
            &self.anchors,
        )?;
        Ok(f(&interactor))
    }
}

impl WeatherPredictionService for OwnedWeatherPredictionService {
    fn get_existing_prediction(
        &self,
        target_end_date: Date,
        cultivation_plan_weather: &CultivationPlanWeather,
    ) -> Option<Value> {
        self.with_interactor(|interactor| {
            interactor
                .get_existing_prediction(Some(target_end_date), Some(cultivation_plan_weather))
                .map(|r| normalize_nested_weather_data(r.data))
        })
        .ok()
        .flatten()
    }

    fn predict_for_cultivation_plan(
        &self,
        cultivation_plan_weather: &CultivationPlanWeather,
        target_end_date: Option<Date>,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        self.with_interactor(|interactor| {
            interactor
                .predict_for_cultivation_plan(cultivation_plan_weather, target_end_date)
                .map(|info| normalize_nested_weather_data(info.data))
        })
        .and_then(|r| r)
        .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    }

    fn get_existing_location_prediction(&self, target_end_date: Date) -> Option<Value> {
        self.with_interactor(|interactor| {
            interactor
                .get_existing_prediction(Some(target_end_date), None)
                .map(|result| normalize_nested_weather_data(result.data))
        })
        .ok()
        .flatten()
    }

    fn predict_for_location(
        &self,
        target_end_date: Date,
    ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
        self.with_interactor(|interactor| {
            interactor
                .predict_for_location(Some(target_end_date))
                .map(|info| normalize_nested_weather_data(info.data))
        })
        .and_then(|r| r)
        .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)
    }
}

/// Rails optimize: `get_existing_prediction` → `weather_info[:data]` (+ normalize).
pub fn existing_prediction_weather_for_allocate(
    state: &AppState,
    weather_location: &WeatherLocation,
    plan_weather: &CultivationPlanWeather,
    planning_end_date: Date,
) -> Result<Value, String> {
    let gateway = SqliteAdjustWeatherPredictionGateway::from_state(state);
    let service = gateway
        .prediction_service(weather_location)
        .map_err(|e| e.to_string())?;
    let weather = service
        .get_existing_prediction(planning_end_date, plan_weather)
        .ok_or_else(|| {
            "天気予測データが存在しません。計画作成時に天気予測が実行されていません。".to_string()
        })?;
    let days = weather
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    if days == 0 {
        return Err(
            "天気予測データが存在しません（data 行が空）。計画作成時に天気予測を実行してください。"
                .into(),
        );
    }
    Ok(weather)
}

fn parse_entry_schedule_target_end_date(
    reference_date: Date,
    prediction_end_date_raw: Option<&str>,
) -> Result<Date, WeatherPredictionError> {
    if let Some(raw) = prediction_end_date_raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return agrr_domain::cultivation_plan::helpers::parse_iso_date(raw).ok_or_else(|| {
            WeatherPredictionError::InsufficientPredictionData(format!(
                "invalid prediction_end_date: {raw}"
            ))
        });
    }
    Date::from_calendar_date(reference_date.year() + 1, time::Month::December, 31).map_err(|_| {
        WeatherPredictionError::InsufficientPredictionData(
            "failed to derive entry schedule target end date".into(),
        )
    })
}

fn resolve_entry_schedule_weather_data(
    service: &dyn WeatherPredictionService,
    weather_location: &WeatherLocation,
    target_end: Date,
    logger: &StderrLogger,
) -> Result<Value, WeatherPredictionError> {
    let weather_data = if let Some(existing) = service.get_existing_location_prediction(target_end)
    {
        logger.info(&format!(
            "📡 [EntrySchedule] Weather cache hit (target_end_date={target_end})"
        ));
        existing
    } else {
        logger.info(&format!(
            "📡 [EntrySchedule] Weather cache miss - invoking prediction (target_end_date={target_end})"
        ));
        service
            .predict_for_location(target_end)
            .map_err(|e| WeatherPredictionError::InsufficientPredictionData(e.to_string()))?
    };

    let normalized = entry_schedule_weather_preparer::prepare(weather_data, weather_location)
        .map_err(|e| WeatherPredictionError::InsufficientPredictionData(e.to_string()))?;
    log_entry_schedule_weather_payload(&normalized, logger);
    Ok(normalized)
}

/// Entry schedule: load or predict location-scoped weather (no cultivation plan).
pub(crate) fn resolve_weather_for_entry_schedule(
    state: &AppState,
    weather_location: &WeatherLocation,
    reference_date: Date,
    prediction_end_date_raw: Option<&str>,
) -> Result<Value, WeatherPredictionError> {
    let target_end = parse_entry_schedule_target_end_date(reference_date, prediction_end_date_raw)?;
    let logger = StderrLogger;
    let gateway = SqliteAdjustWeatherPredictionGateway::from_state(state);
    let service = gateway
        .prediction_service(weather_location)
        .map_err(|e| WeatherPredictionError::InsufficientPredictionData(e.to_string()))?;

    resolve_entry_schedule_weather_data(service.as_ref(), weather_location, target_end, &logger)
}

fn log_entry_schedule_weather_payload(weather_data: &Value, logger: &StderrLogger) {
    let days = weather_data
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let has_lat = weather_data.get("latitude").map(present).unwrap_or(false);
    let has_lon = weather_data.get("longitude").map(present).unwrap_or(false);
    logger.info(&format!(
        "📡 [EntrySchedule] Weather payload ready: days={days} latitude_present={has_lat} longitude_present={has_lon}"
    ));
}

/// Normalizes cached weather for add-crop candidates: same enrich→validate path as entry schedule.
fn prepare_candidates_weather_payload(
    weather_data: Value,
    weather_location: &WeatherLocation,
) -> Result<Value, WeatherPredictionError> {
    entry_schedule_weather_preparer::prepare(weather_data, weather_location)
        .map_err(|e| WeatherPredictionError::InsufficientPredictionData(e.to_string()))
}

fn resolve_candidates_weather_data(
    service: &dyn WeatherPredictionService,
    weather_location: &WeatherLocation,
    plan_weather: &CultivationPlanWeather,
    target_end_date: Date,
    logger: &StderrLogger,
) -> Result<Value, WeatherPredictionError> {
    let weather_data = if let Some(existing) =
        service.get_existing_prediction(target_end_date, plan_weather)
    {
        logger.info(&format!(
            "📡 [Candidates] WeatherPredictionInteractor cache hit (target_end_date={target_end_date})"
        ));
        existing
    } else {
        logger.info(&format!(
            "📡 [Candidates] WeatherPredictionInteractor cache miss - invoking prediction (target_end_date={target_end_date})"
        ));
        service
            .predict_for_cultivation_plan(plan_weather, Some(target_end_date))
            .map_err(|e| {
                e.downcast::<WeatherPredictionError>()
                    .map(|boxed| *boxed)
                    .unwrap_or_else(|e| {
                        WeatherPredictionError::InsufficientPredictionData(e.to_string())
                    })
            })?
    };

    let days_before = weather_data
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    let normalized = prepare_candidates_weather_payload(weather_data, weather_location)?;

    let days_after = normalized
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    logger.info(&format!(
        "📡 [Candidates] WeatherPredictionInteractor result: days_before={days_before} days_after={days_after}"
    ));

    Ok(normalized)
}

/// Ruby CompositionRoot `weather_for_candidates` lambda (add_crop candidates).
pub(crate) fn resolve_weather_for_candidates(
    state: &AppState,
    plan_id: i64,
    plan_weather: &CultivationPlanWeather,
    target_end_date: Date,
    logger: &StderrLogger,
) -> Result<Value, WeatherPredictionError> {
    let weather_location =
        crate::cultivation_plan_weather_load::load_weather_location(&state.sqlite, plan_id)
            .map_err(|_| WeatherPredictionError::WeatherLocationRequired)?;

    let gateway = SqliteAdjustWeatherPredictionGateway::from_state(state);
    let service = gateway
        .prediction_service(&weather_location)
        .map_err(|e| WeatherPredictionError::InsufficientPredictionData(e.to_string()))?;

    logger.info(&format!(
        "🔍 [Candidates] Weather target end date: {target_end_date}"
    ));

    resolve_candidates_weather_data(
        service.as_ref(),
        &weather_location,
        plan_weather,
        target_end_date,
        logger,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use time::macros::date;

    #[test]
    fn entry_schedule_target_end_defaults_to_next_year_december31() {
        let end = parse_entry_schedule_target_end_date(date!(2026 - 06 - 15), None).unwrap();
        assert_eq!(end, date!(2027 - 12 - 31));
    }

    #[test]
    fn entry_schedule_target_end_parses_explicit_iso_date() {
        let end = parse_entry_schedule_target_end_date(date!(2026 - 06 - 15), Some("2028-03-31"))
            .unwrap();
        assert_eq!(end, date!(2028 - 03 - 31));
    }

    #[test]
    fn entry_schedule_target_end_rejects_invalid_iso_date() {
        let err = parse_entry_schedule_target_end_date(date!(2026 - 06 - 15), Some("not-a-date"))
            .unwrap_err();
        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err.to_string().contains("invalid prediction_end_date"));
    }

    #[test]
    fn entry_schedule_target_end_treats_blank_as_default() {
        let end = parse_entry_schedule_target_end_date(date!(2026 - 01 - 01), Some("  ")).unwrap();
        assert_eq!(end, date!(2027 - 12 - 31));
    }

    #[test]
    fn prepare_candidates_weather_payload_enriches_coordinate_less_gcs_cache() {
        let payload = json!({
            "data": [
                { "time": "2026-09-09", "temperature_2m_mean": 20.0 },
                { "time": "2026-09-10", "temperature_2m_mean": 21.0 }
            ],
            "prediction_start_date": "2026-01-01",
            "prediction_end_date": "2027-12-31",
            "target_end_date": "2027-12-31"
        });
        let location =
            WeatherLocation::new(28, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));

        let prepared = prepare_candidates_weather_payload(payload, &location).unwrap();

        assert_eq!(
            prepared.get("latitude").and_then(|v| v.as_f64()),
            Some(35.6895)
        );
        assert_eq!(
            prepared.get("longitude").and_then(|v| v.as_f64()),
            Some(139.6917)
        );
        assert_eq!(
            prepared.get("elevation").and_then(|v| v.as_f64()),
            Some(40.0)
        );
        assert_eq!(
            prepared.get("timezone").and_then(|v| v.as_str()),
            Some("Asia/Tokyo")
        );
        assert_eq!(prepared["data"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn prepare_candidates_weather_payload_rejects_empty_data_rows() {
        let payload = json!({ "data": [] });
        let location = WeatherLocation::new(28, 35.6895, 139.6917, None, None);

        let err = prepare_candidates_weather_payload(payload, &location).unwrap_err();

        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err.to_string().contains("no data rows"));
    }

    struct MockEntrySchedulePredictionService {
        existing: Option<Value>,
        predict_payload: Value,
        predict_should_fail: bool,
        predict_called: std::sync::atomic::AtomicBool,
    }

    impl MockEntrySchedulePredictionService {
        fn cache_hit(payload: Value) -> Self {
            Self {
                existing: Some(payload),
                predict_payload: json!({}),
                predict_should_fail: false,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn cache_miss(payload: Value) -> Self {
            Self {
                existing: None,
                predict_payload: payload,
                predict_should_fail: false,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn cache_miss_failing() -> Self {
            Self {
                existing: None,
                predict_payload: json!({}),
                predict_should_fail: true,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn predict_was_called(&self) -> bool {
            self.predict_called
                .load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl WeatherPredictionService for MockEntrySchedulePredictionService {
        fn get_existing_prediction(&self, _: Date, _: &CultivationPlanWeather) -> Option<Value> {
            None
        }

        fn predict_for_cultivation_plan(
            &self,
            _: &CultivationPlanWeather,
            _: Option<Date>,
        ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
            Err("not used in entry schedule tests".into())
        }

        fn get_existing_location_prediction(&self, _: Date) -> Option<Value> {
            self.existing.clone()
        }

        fn predict_for_location(
            &self,
            _: Date,
        ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
            self.predict_called
                .store(true, std::sync::atomic::Ordering::SeqCst);
            if self.predict_should_fail {
                return Err("predict_for_location failed".into());
            }
            Ok(self.predict_payload.clone())
        }
    }

    fn coordinate_less_gcs_cache_payload() -> Value {
        json!({
            "data": [
                { "time": "2026-09-09", "temperature_2m_mean": 20.0 },
                { "time": "2026-09-10", "temperature_2m_mean": 21.0 }
            ],
            "prediction_start_date": "2026-01-01",
            "prediction_end_date": "2027-12-31",
            "target_end_date": "2027-12-31"
        })
    }

    #[test]
    fn resolve_entry_schedule_weather_data_enriches_coordinate_less_cache_hit() {
        let location =
            WeatherLocation::new(28, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service =
            MockEntrySchedulePredictionService::cache_hit(coordinate_less_gcs_cache_payload());
        let logger = StderrLogger;

        let prepared = resolve_entry_schedule_weather_data(
            &service,
            &location,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap();

        assert!(!service.predict_was_called());
        assert_eq!(
            prepared.get("latitude").and_then(|v| v.as_f64()),
            Some(35.6895)
        );
        assert_eq!(
            prepared.get("longitude").and_then(|v| v.as_f64()),
            Some(139.6917)
        );
        assert_eq!(
            prepared.get("elevation").and_then(|v| v.as_f64()),
            Some(40.0)
        );
        assert_eq!(
            prepared.get("timezone").and_then(|v| v.as_str()),
            Some("Asia/Tokyo")
        );
        assert_eq!(prepared["data"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn resolve_entry_schedule_weather_data_predicts_on_cache_miss_and_enriches() {
        let location =
            WeatherLocation::new(28, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service =
            MockEntrySchedulePredictionService::cache_miss(coordinate_less_gcs_cache_payload());
        let logger = StderrLogger;

        let prepared = resolve_entry_schedule_weather_data(
            &service,
            &location,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap();

        assert!(service.predict_was_called());
        assert_eq!(
            prepared.get("latitude").and_then(|v| v.as_f64()),
            Some(35.6895)
        );
        assert_eq!(
            prepared.get("longitude").and_then(|v| v.as_f64()),
            Some(139.6917)
        );
    }

    #[test]
    fn resolve_entry_schedule_weather_data_propagates_predict_failure_on_cache_miss() {
        let location = WeatherLocation::new(28, 35.6895, 139.6917, None, None);
        let service = MockEntrySchedulePredictionService::cache_miss_failing();
        let logger = StderrLogger;

        let err = resolve_entry_schedule_weather_data(
            &service,
            &location,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap_err();

        assert!(service.predict_was_called());
        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err.to_string().contains("predict_for_location failed"));
    }

    #[test]
    fn resolve_entry_schedule_weather_data_rejects_empty_data_rows_after_prepare() {
        let location = WeatherLocation::new(28, 35.6895, 139.6917, None, None);
        let service = MockEntrySchedulePredictionService::cache_hit(json!({ "data": [] }));
        let logger = StderrLogger;

        let err = resolve_entry_schedule_weather_data(
            &service,
            &location,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap_err();

        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err.to_string().contains("no data rows"));
    }

    struct MockCandidatesPredictionService {
        existing: Option<Value>,
        predict_payload: Value,
        predict_should_fail: bool,
        predict_called: std::sync::atomic::AtomicBool,
    }

    impl MockCandidatesPredictionService {
        fn cache_hit(payload: Value) -> Self {
            Self {
                existing: Some(payload),
                predict_payload: json!({}),
                predict_should_fail: false,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn cache_miss(payload: Value) -> Self {
            Self {
                existing: None,
                predict_payload: payload,
                predict_should_fail: false,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn cache_miss_failing() -> Self {
            Self {
                existing: None,
                predict_payload: json!({}),
                predict_should_fail: true,
                predict_called: std::sync::atomic::AtomicBool::new(false),
            }
        }

        fn predict_was_called(&self) -> bool {
            self.predict_called
                .load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl WeatherPredictionService for MockCandidatesPredictionService {
        fn get_existing_prediction(&self, _: Date, _: &CultivationPlanWeather) -> Option<Value> {
            self.existing.clone()
        }

        fn predict_for_cultivation_plan(
            &self,
            _: &CultivationPlanWeather,
            _: Option<Date>,
        ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
            self.predict_called
                .store(true, std::sync::atomic::Ordering::SeqCst);
            if self.predict_should_fail {
                return Err("predict_for_cultivation_plan failed".into());
            }
            Ok(self.predict_payload.clone())
        }

        fn get_existing_location_prediction(&self, _: Date) -> Option<Value> {
            None
        }

        fn predict_for_location(
            &self,
            _: Date,
        ) -> Result<Value, Box<dyn std::error::Error + Send + Sync>> {
            Err("not used in candidates tests".into())
        }
    }

    fn sample_plan_weather() -> CultivationPlanWeather {
        CultivationPlanWeather::new(
            1,
            Some(date!(2027 - 12 - 31)),
            Some(date!(2027 - 12 - 31)),
            None,
        )
    }

    #[test]
    fn resolve_candidates_weather_data_enriches_coordinate_less_cache_hit() {
        let location =
            WeatherLocation::new(28, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service =
            MockCandidatesPredictionService::cache_hit(coordinate_less_gcs_cache_payload());
        let logger = StderrLogger;
        let plan_weather = sample_plan_weather();

        let prepared = resolve_candidates_weather_data(
            &service,
            &location,
            &plan_weather,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap();

        assert!(!service.predict_was_called());
        assert_eq!(
            prepared.get("latitude").and_then(|v| v.as_f64()),
            Some(35.6895)
        );
        assert_eq!(
            prepared.get("longitude").and_then(|v| v.as_f64()),
            Some(139.6917)
        );
        assert_eq!(prepared["data"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn resolve_candidates_weather_data_predicts_on_cache_miss_and_enriches() {
        let location =
            WeatherLocation::new(28, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service =
            MockCandidatesPredictionService::cache_miss(coordinate_less_gcs_cache_payload());
        let logger = StderrLogger;
        let plan_weather = sample_plan_weather();

        let prepared = resolve_candidates_weather_data(
            &service,
            &location,
            &plan_weather,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap();

        assert!(service.predict_was_called());
        assert_eq!(
            prepared.get("latitude").and_then(|v| v.as_f64()),
            Some(35.6895)
        );
        assert_eq!(
            prepared.get("longitude").and_then(|v| v.as_f64()),
            Some(139.6917)
        );
    }

    #[test]
    fn resolve_candidates_weather_data_propagates_predict_failure_on_cache_miss() {
        let location = WeatherLocation::new(28, 35.6895, 139.6917, None, None);
        let service = MockCandidatesPredictionService::cache_miss_failing();
        let logger = StderrLogger;
        let plan_weather = sample_plan_weather();

        let err = resolve_candidates_weather_data(
            &service,
            &location,
            &plan_weather,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap_err();

        assert!(service.predict_was_called());
        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err
            .to_string()
            .contains("predict_for_cultivation_plan failed"));
    }

    #[test]
    fn resolve_candidates_weather_data_rejects_empty_data_rows_after_prepare() {
        let location = WeatherLocation::new(28, 35.6895, 139.6917, None, None);
        let service = MockCandidatesPredictionService::cache_hit(json!({ "data": [] }));
        let logger = StderrLogger;
        let plan_weather = sample_plan_weather();

        let err = resolve_candidates_weather_data(
            &service,
            &location,
            &plan_weather,
            date!(2027 - 12 - 31),
            &logger,
        )
        .unwrap_err();

        assert!(matches!(
            err,
            WeatherPredictionError::InsufficientPredictionData(_)
        ));
        assert!(err.to_string().contains("no data rows"));
    }

    use agrr_domain::weather_data::dtos::{PredictedWeatherMetadata, PredictedWeatherScope};
    use agrr_domain::weather_data::gateways::{
        PredictedWeatherMetadataGateway, PredictedWeatherStoreGateway,
    };
    use serde_json::Value;
    use std::sync::Arc;

    struct ErrMetadataGateway;

    impl PredictedWeatherMetadataGateway for ErrMetadataGateway {
        fn find(
            &self,
            _: PredictedWeatherScope,
            _: i64,
        ) -> Result<Option<PredictedWeatherMetadata>, Box<dyn std::error::Error + Send + Sync>>
        {
            Err("metadata read failed".into())
        }

        fn upsert(
            &self,
            _: &PredictedWeatherMetadata,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }

        fn copy_plan_metadata(
            &self,
            _: i64,
            _: i64,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    struct OkMetadataGateway {
        metadata: PredictedWeatherMetadata,
    }

    impl PredictedWeatherMetadataGateway for OkMetadataGateway {
        fn find(
            &self,
            _: PredictedWeatherScope,
            _: i64,
        ) -> Result<Option<PredictedWeatherMetadata>, Box<dyn std::error::Error + Send + Sync>>
        {
            Ok(Some(self.metadata.clone()))
        }

        fn upsert(
            &self,
            _: &PredictedWeatherMetadata,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }

        fn copy_plan_metadata(
            &self,
            _: i64,
            _: i64,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    struct ErrStoreGateway;

    impl PredictedWeatherStoreGateway for ErrStoreGateway {
        fn read_payload(
            &self,
            _: PredictedWeatherScope,
            _: i64,
        ) -> Result<Option<Value>, Box<dyn std::error::Error + Send + Sync>> {
            Err("store read failed".into())
        }

        fn write_payload(
            &self,
            _: PredictedWeatherScope,
            _: i64,
            _: &Value,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }

        fn copy_plan_payload(
            &self,
            _: i64,
            _: i64,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    struct EmptyStoreGateway;

    impl PredictedWeatherStoreGateway for EmptyStoreGateway {
        fn read_payload(
            &self,
            _: PredictedWeatherScope,
            _: i64,
        ) -> Result<Option<Value>, Box<dyn std::error::Error + Send + Sync>> {
            Ok(None)
        }

        fn write_payload(
            &self,
            _: PredictedWeatherScope,
            _: i64,
            _: &Value,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }

        fn copy_plan_payload(
            &self,
            _: i64,
            _: i64,
        ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            Ok(())
        }
    }

    // Locks docs/spec-defects/06 H10 (adjust path): metadata lookup errors become `None` (cache miss).
    #[test]
    fn prediction_service_get_existing_prediction_returns_none_when_metadata_lookup_errors() {
        let db = crate::test_support::test_pool_with_plan(1);
        let state = crate::test_support::test_app_state(db.pool);
        let gateway = SqliteAdjustWeatherPredictionGateway::new(
            state.weather_data.clone(),
            Arc::new(ErrMetadataGateway),
            Arc::new(EmptyStoreGateway),
        );
        let location =
            WeatherLocation::new(1, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service = gateway.prediction_service(&location).expect("service");
        let plan_weather = CultivationPlanWeather::new(1, None, None, None);

        assert!(
            service
                .get_existing_prediction(date!(2027 - 12 - 31), &plan_weather)
                .is_none(),
            "metadata Err must not propagate from adjust prediction service"
        );
    }

    // Locks docs/spec-defects/06 H10 (adjust path): cached payload read errors become `None` (cache miss).
    #[test]
    fn prediction_service_get_existing_prediction_returns_none_when_store_read_errors() {
        let target = date!(2027 - 12 - 31);
        let metadata = PredictedWeatherMetadata {
            scope: PredictedWeatherScope::Location,
            scope_id: 1,
            prediction_start_date: date!(2026 - 01 - 01),
            prediction_end_date: target,
            target_end_date: target,
            data_end_date: target,
            generated_at: "test".into(),
        };
        let db = crate::test_support::test_pool_with_plan(1);
        let state = crate::test_support::test_app_state(db.pool);
        let gateway = SqliteAdjustWeatherPredictionGateway::new(
            state.weather_data.clone(),
            Arc::new(OkMetadataGateway { metadata }),
            Arc::new(ErrStoreGateway),
        );
        let location =
            WeatherLocation::new(1, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service = gateway.prediction_service(&location).expect("service");
        let plan_weather = CultivationPlanWeather::new(1, None, None, None);

        assert!(
            service
                .get_existing_prediction(target, &plan_weather)
                .is_none(),
            "store Err must not propagate from adjust prediction service"
        );
    }

    // Locks docs/spec-defects/06 H10 (adjust path): location cache metadata errors become `None`.
    #[test]
    fn prediction_service_get_existing_location_prediction_returns_none_when_metadata_lookup_errors(
    ) {
        let db = crate::test_support::test_pool_with_plan(1);
        let state = crate::test_support::test_app_state(db.pool);
        let gateway = SqliteAdjustWeatherPredictionGateway::new(
            state.weather_data.clone(),
            Arc::new(ErrMetadataGateway),
            Arc::new(EmptyStoreGateway),
        );
        let location =
            WeatherLocation::new(1, 35.6895, 139.6917, Some(40.0), Some("Asia/Tokyo".into()));
        let service = gateway.prediction_service(&location).expect("service");

        assert!(
            service
                .get_existing_location_prediction(date!(2027 - 12 - 31))
                .is_none(),
            "metadata Err must not propagate from adjust prediction service"
        );
    }
}
