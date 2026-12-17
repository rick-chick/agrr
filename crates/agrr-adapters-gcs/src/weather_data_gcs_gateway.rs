//! Sync GCS bulk weather store — Ruby: `WeatherDataGcsHttpGateway` (bulk I/O only).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use agrr_domain::weather_data::dtos::WeatherData;
use serde_json::{json, Value};
use time::{Date, OffsetDateTime};

use crate::gcs_object_client::GcsObjectClient;
use crate::gcs_read_log::{gcs_read_log_suffix_snapshot, set_gcs_read_log_suffix};
use crate::weather_json::{WeatherDataGcsConfig, WeatherDataGcsError, WeatherDataGcsReader};
use crate::weather_year_cache::{WeatherYearCache, WeatherYearCacheConfig};

const PREFIX: &str = "weather_data";
const MAX_CONCURRENT_YEAR_READS: usize = 6;

pub struct WeatherDataGcsBulkGateway {
    client: GcsObjectClient,
    year_cache: WeatherYearCache,
    now_fn: Arc<dyn Fn() -> Instant + Send + Sync>,
}

impl WeatherDataGcsBulkGateway {
    pub fn new(config: WeatherDataGcsConfig) -> Self {
        let cache_config = WeatherYearCacheConfig::for_gcs_config(&config);
        Self::with_cache_config(config, cache_config)
    }

    pub fn with_cache_config(
        config: WeatherDataGcsConfig,
        cache_config: WeatherYearCacheConfig,
    ) -> Self {
        Self {
            client: GcsObjectClient::new(config),
            year_cache: WeatherYearCache::new(cache_config),
            now_fn: Arc::new(Instant::now),
        }
    }

    #[cfg(test)]
    fn with_cache_config_and_clock(
        config: WeatherDataGcsConfig,
        cache_config: WeatherYearCacheConfig,
        now_fn: Arc<dyn Fn() -> Instant + Send + Sync>,
    ) -> Self {
        Self {
            client: GcsObjectClient::new(config),
            year_cache: WeatherYearCache::new(cache_config),
            now_fn,
        }
    }

    /// Instance-scoped `(reads, lists, writes)` I/O counters.
    pub fn io_counts(&self) -> (u64, u64, u64) {
        self.client.io_counts()
    }

    pub fn from_env() -> Result<Self, WeatherDataGcsError> {
        Ok(Self::new(WeatherDataGcsConfig::from_env()?))
    }

    pub fn object_key(weather_location_id: i64, year: i32) -> String {
        WeatherDataGcsReader::object_key(weather_location_id, year)
    }

    pub fn weather_data_for_period(
        &self,
        weather_location_id: i64,
        start_date: Date,
        end_date: Date,
    ) -> Result<Vec<WeatherData>, WeatherDataGcsError> {
        let years = years_for_range(Some(start_date), Some(end_date));
        let year_files = self.read_year_files_cached(weather_location_id, &years)?;
        let mut dtos = Vec::new();
        for data in year_files.values() {
            for (date_str, attrs) in data.iter() {
                let Some(date) = parse_date(date_str) else {
                    continue;
                };
                if date < start_date || date > end_date {
                    continue;
                }
                dtos.push(hash_to_dto(date, attrs));
            }
        }
        dtos.sort_by_key(|d| d.date);
        Ok(dtos)
    }

    pub fn weather_data_count(
        &self,
        weather_location_id: i64,
        start_date: Option<Date>,
        end_date: Option<Date>,
    ) -> Result<i64, WeatherDataGcsError> {
        Ok(self
            .weather_data_for_period_filtered(weather_location_id, start_date, end_date)?
            .len() as i64)
    }

    pub fn historical_data_count(
        &self,
        weather_location_id: i64,
        start_date: Date,
        end_date: Date,
    ) -> Result<i64, WeatherDataGcsError> {
        Ok(self
            .weather_data_for_period(weather_location_id, start_date, end_date)?
            .iter()
            .filter(|d| d.temperature_max.is_some() && d.temperature_min.is_some())
            .count() as i64)
    }

    pub fn earliest_date(&self, weather_location_id: i64) -> Result<Option<Date>, WeatherDataGcsError> {
        self.min_max_date(weather_location_id, true)
    }

    pub fn latest_date(&self, weather_location_id: i64) -> Result<Option<Date>, WeatherDataGcsError> {
        self.min_max_date(weather_location_id, false)
    }

    pub fn upsert_weather_data(
        &self,
        weather_data_dtos: &[WeatherData],
        weather_location_id: i64,
    ) -> Result<(), WeatherDataGcsError> {
        self.upsert_weather_data_returning_year_files(weather_data_dtos, weather_location_id)?;
        Ok(())
    }

    pub fn upsert_weather_data_returning_year_files(
        &self,
        weather_data_dtos: &[WeatherData],
        weather_location_id: i64,
    ) -> Result<BTreeMap<i32, BTreeMap<String, Value>>, WeatherDataGcsError> {
        if weather_data_dtos.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut by_year: BTreeMap<i32, Vec<&WeatherData>> = BTreeMap::new();
        for dto in weather_data_dtos {
            by_year.entry(dto.date.year()).or_default().push(dto);
        }
        let mut updated_year_files = BTreeMap::new();
        for (year, dtos) in by_year {
            // Bypass cache on read before write to prevent lost updates against external writers.
            let (mut existing, _was_missing) =
                self.read_year_file_uncached(weather_location_id, year)?;
            for dto in dtos {
                existing.insert(dto.date.to_string(), dto_to_value(dto));
            }
            self.write_year_file(weather_location_id, year, &existing)?;
            if self.year_cache.is_enabled() {
                self.year_cache.put(
                    weather_location_id,
                    year,
                    Arc::new(existing.clone()),
                    false,
                    (self.now_fn)(),
                    current_utc_year(),
                );
            }
            updated_year_files.insert(year, existing);
        }
        Ok(updated_year_files)
    }

    fn weather_data_for_period_filtered(
        &self,
        weather_location_id: i64,
        start_date: Option<Date>,
        end_date: Option<Date>,
    ) -> Result<Vec<WeatherData>, WeatherDataGcsError> {
        match (start_date, end_date) {
            (Some(s), Some(e)) => self.weather_data_for_period(weather_location_id, s, e),
            (None, None) => self.all_weather_data(weather_location_id),
            (start, end) => {
                let years = years_for_range(start, end);
                let year_files = self.read_year_files_cached(weather_location_id, &years)?;
                let mut dtos = Vec::new();
                for data in year_files.values() {
                    for (date_str, attrs) in data.iter() {
                        let Some(date) = parse_date(date_str) else {
                            continue;
                        };
                        if let Some(s) = start {
                            if date < s {
                                continue;
                            }
                        }
                        if let Some(e) = end {
                            if date > e {
                                continue;
                            }
                        }
                        dtos.push(hash_to_dto(date, attrs));
                    }
                }
                dtos.sort_by_key(|d| d.date);
                Ok(dtos)
            }
        }
    }

    fn all_weather_data(
        &self,
        weather_location_id: i64,
    ) -> Result<Vec<WeatherData>, WeatherDataGcsError> {
        let years = self.list_years(weather_location_id)?;
        let year_files = self.read_year_files_cached(weather_location_id, &years)?;
        let mut dtos = Vec::new();
        for data in year_files.values() {
            for (date_str, attrs) in data.iter() {
                if let Some(date) = parse_date(date_str) {
                    dtos.push(hash_to_dto(date, attrs));
                }
            }
        }
        dtos.sort_by_key(|d| d.date);
        Ok(dtos)
    }

    fn min_max_date(
        &self,
        weather_location_id: i64,
        want_min: bool,
    ) -> Result<Option<Date>, WeatherDataGcsError> {
        let years = self.list_years(weather_location_id)?;
        let year_files = self.read_year_files_cached(weather_location_id, &years)?;
        let mut result: Option<Date> = None;
        for data in year_files.values() {
            for date_str in data.keys() {
                let Some(date) = parse_date(date_str) else {
                    continue;
                };
                result = Some(match result {
                    None => date,
                    Some(cur) if want_min && date < cur => date,
                    Some(cur) if !want_min && date > cur => date,
                    Some(cur) => cur,
                });
            }
        }
        Ok(result)
    }

    /// Reads one year file directly from storage for metadata refresh / backfill,
    /// refreshing the cache on success.
    pub fn read_year_file(
        &self,
        weather_location_id: i64,
        year: i32,
    ) -> Result<BTreeMap<String, Value>, WeatherDataGcsError> {
        let (map, is_missing) = self.read_year_file_uncached(weather_location_id, year)?;
        if self.year_cache.is_enabled() {
            self.year_cache.put(
                weather_location_id,
                year,
                Arc::new(map.clone()),
                is_missing,
                (self.now_fn)(),
                current_utc_year(),
            );
        }
        Ok(map)
    }

    fn read_year_file_uncached(
        &self,
        weather_location_id: i64,
        year: i32,
    ) -> Result<(BTreeMap<String, Value>, bool), WeatherDataGcsError> {
        let key = Self::object_key(weather_location_id, year);
        let Some(bytes) = self.client.read_object(&key)? else {
            return Ok((BTreeMap::new(), true));
        };
        let map = parse_json_map_bytes(&bytes)?;
        Ok((map, false))
    }

    fn read_year_files_cached(
        &self,
        weather_location_id: i64,
        years: &[i32],
    ) -> Result<BTreeMap<i32, Arc<BTreeMap<String, Value>>>, WeatherDataGcsError> {
        let unique_years: Vec<i32> = years.iter().copied().collect::<BTreeSet<_>>().into_iter().collect();
        if unique_years.is_empty() {
            return Ok(BTreeMap::new());
        }

        let now = (self.now_fn)();
        let mut resolved = BTreeMap::new();
        let mut misses = Vec::new();
        for year in unique_years {
            if let Some(hit) = self.year_cache.get(weather_location_id, year, now) {
                resolved.insert(year, hit);
            } else {
                misses.push(year);
            }
        }

        if misses.is_empty() {
            return Ok(resolved);
        }

        let mut fetched = if misses.len() == 1 {
            let year = misses[0];
            vec![(year, self.read_year_file_uncached(weather_location_id, year))]
        } else {
            fetch_years_with_concurrency(&misses, MAX_CONCURRENT_YEAR_READS, |year| {
                self.read_year_file_uncached(weather_location_id, year)
            })
        };
        fetched.sort_by_key(|(year, _)| *year);

        let store_now = (self.now_fn)();
        let current_year = current_utc_year();
        let mut first_err: Option<WeatherDataGcsError> = None;
        for (year, outcome) in fetched {
            match outcome {
                Ok((map, is_missing)) => {
                    let arc = Arc::new(map);
                    self.year_cache.put(
                        weather_location_id,
                        year,
                        Arc::clone(&arc),
                        is_missing,
                        store_now,
                        current_year,
                    );
                    resolved.insert(year, arc);
                }
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }

        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(resolved)
    }

    fn write_year_file(
        &self,
        weather_location_id: i64,
        year: i32,
        data: &BTreeMap<String, Value>,
    ) -> Result<(), WeatherDataGcsError> {
        let key = Self::object_key(weather_location_id, year);
        let json_str = serde_json::to_string(data)?;
        self.client.write_object(&key, json_str.as_bytes())
    }

    pub fn list_years(&self, weather_location_id: i64) -> Result<Vec<i32>, WeatherDataGcsError> {
        let prefix = format!("{PREFIX}/{weather_location_id}/");
        let mut years = Vec::new();
        for name in self.client.list_object_names(&prefix)? {
            if let Some(file_name) = name.strip_prefix(&prefix) {
                if let Some(stem) = file_name.strip_suffix(".json") {
                    if let Ok(y) = stem.parse::<i32>() {
                        years.push(y);
                    }
                }
            }
        }
        years.sort_unstable();
        Ok(years)
    }
}

struct LogSuffixGuard;

impl LogSuffixGuard {
    fn enter(suffix: Option<String>) -> Self {
        set_gcs_read_log_suffix(suffix);
        Self
    }
}

impl Drop for LogSuffixGuard {
    fn drop(&mut self) {
        set_gcs_read_log_suffix(None);
    }
}

fn fetch_years_with_concurrency<T, E, F>(
    years: &[i32],
    max_concurrency: usize,
    fetch: F,
) -> Vec<(i32, Result<T, E>)>
where
    T: Send,
    E: Send,
    F: Fn(i32) -> Result<T, E> + Sync,
{
    if years.is_empty() {
        return Vec::new();
    }
    let worker_count = years.len().min(max_concurrency.max(1));
    if worker_count == 1 {
        return years.iter().map(|&y| (y, fetch(y))).collect();
    }

    let parent_suffix = gcs_read_log_suffix_snapshot();
    let next_idx = AtomicUsize::new(0);
    let fetch_ref = &fetch;

    let mut per_worker_results = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let suffix = parent_suffix.clone();
            let next_idx = &next_idx;
            handles.push(scope.spawn(move || {
                let _guard = LogSuffixGuard::enter(suffix);
                let mut local = Vec::new();
                loop {
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= years.len() {
                        break;
                    }
                    let year = years[idx];
                    local.push((year, fetch_ref(year)));
                }
                local
            }));
        }
        let mut all = Vec::with_capacity(worker_count);
        for handle in handles {
            all.push(handle.join().expect("year fetch worker thread panicked"));
        }
        all
    });

    let mut combined = Vec::with_capacity(years.len());
    for worker_vec in per_worker_results.drain(..) {
        combined.extend(worker_vec);
    }
    combined
}

fn current_utc_year() -> i32 {
    OffsetDateTime::now_utc().year()
}

fn years_for_range(start_date: Option<Date>, end_date: Option<Date>) -> Vec<i32> {
    match (start_date, end_date) {
        (None, None) => vec![],
        (Some(s), Some(e)) => (s.year()..=e.year()).collect(),
        (Some(s), None) => vec![s.year()],
        (None, Some(e)) => vec![e.year()],
    }
}

fn parse_date(s: &str) -> Option<Date> {
    Date::parse(s.trim(), &time::format_description::well_known::Iso8601::DATE).ok()
}

fn parse_json_map_bytes(raw: &[u8]) -> Result<BTreeMap<String, Value>, WeatherDataGcsError> {
    if raw.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(BTreeMap::new());
    }
    serde_json::from_slice::<BTreeMap<String, Value>>(raw).map_err(WeatherDataGcsError::Json)
}

/// GCS year files store numerics as JSON numbers or strings (Rails `.to_json` parity).
fn json_value_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn json_value_as_i32(value: &Value) -> Option<i32> {
    match value {
        Value::Number(n) => n.as_i64().and_then(|i| i32::try_from(i).ok()),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn hash_to_dto(date: Date, attrs: &Value) -> WeatherData {
    WeatherData::new(
        date,
        attrs.get("temperature_max").and_then(json_value_as_f64),
        attrs.get("temperature_min").and_then(json_value_as_f64),
        attrs.get("temperature_mean").and_then(json_value_as_f64),
        attrs.get("precipitation").and_then(json_value_as_f64),
        attrs.get("sunshine_hours").and_then(json_value_as_f64),
        attrs.get("wind_speed").and_then(json_value_as_f64),
        attrs.get("weather_code").and_then(json_value_as_i32),
    )
}

fn dto_to_value(dto: &WeatherData) -> Value {
    json!({
        "temperature_max": dto.temperature_max,
        "temperature_min": dto.temperature_min,
        "temperature_mean": dto.temperature_mean,
        "precipitation": dto.precipitation,
        "sunshine_hours": dto.sunshine_hours,
        "wind_speed": dto.wind_speed,
        "weather_code": dto.weather_code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;
    use tempfile::tempdir;
    use time::Month;

    fn local_gateway(dir: &Path) -> WeatherDataGcsBulkGateway {
        WeatherDataGcsBulkGateway::new(WeatherDataGcsConfig {
            bucket: "test-bucket".into(),
            use_http: true,
            local_root: Some(dir.to_path_buf()),
        })
    }

    #[test]
    fn weather_data_for_period_returns_empty_when_no_data() {
        let dir = tempdir().unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::January, 2).unwrap();
        let dtos = gw.weather_data_for_period(1, start, end).unwrap();
        assert!(dtos.is_empty());
    }

    #[test]
    fn weather_data_for_period_returns_dtos_from_local_files() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(1, 2023);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(
            file,
            r#"{{"2023-01-01": {{"temperature_max": 10.0, "temperature_min": 5.0, "temperature_mean": 7.5, "precipitation": 0.0, "sunshine_hours": 6.0, "wind_speed": 3.0, "weather_code": 0}}, "2023-01-02": {{"temperature_max": 12.0, "temperature_min": 6.0, "temperature_mean": 9.0, "precipitation": 0.0, "sunshine_hours": 7.0, "wind_speed": 4.0, "weather_code": 1}}}}"#
        )
        .unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::January, 2).unwrap();
        let dtos = gw.weather_data_for_period(1, start, end).unwrap();
        assert_eq!(dtos.len(), 2);
        assert_eq!(dtos[0].temperature_max, Some(10.0));
    }

    #[test]
    fn weather_data_for_period_parses_string_numeric_fields_from_gcs() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(6, 2024);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            r#"{"2024-01-01":{"temperature_max":"13.9","temperature_min":"4.3","temperature_mean":"8.5","precipitation":"0.0","sunshine_hours":"8.8","wind_speed":"6.6","weather_code":0}}"#,
        )
        .unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2024, Month::January, 1).unwrap();
        let end = start;
        let dtos = gw.weather_data_for_period(6, start, end).unwrap();
        assert_eq!(dtos.len(), 1);
        assert_eq!(dtos[0].temperature_max, Some(13.9));
        assert_eq!(dtos[0].temperature_min, Some(4.3));
        assert_eq!(gw.historical_data_count(6, start, end).unwrap(), 1);
    }

    #[test]
    fn weather_data_count_returns_correct_count() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(2, 2023);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, r#"{"2023-01-01": {}, "2023-01-02": {}}"#).unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::January, 2).unwrap();
        assert_eq!(gw.weather_data_count(2, Some(start), Some(end)).unwrap(), 2);
    }

    #[test]
    fn upsert_writes_and_merges_year_file() {
        let dir = tempdir().unwrap();
        let gw = local_gateway(dir.path());
        let d1 = Date::from_calendar_date(2023, Month::January, 3).unwrap();
        let dto = WeatherData::new(d1, Some(15.0), Some(10.0), Some(12.5), None, None, None, None);
        gw.upsert_weather_data(&[dto], 3).unwrap();

        let start = Date::from_calendar_date(2023, Month::January, 3).unwrap();
        let end = start;
        let dtos = gw.weather_data_for_period(3, start, end).unwrap();
        assert_eq!(dtos.len(), 1);
        assert_eq!(dtos[0].temperature_max, Some(15.0));

        let d2 = Date::from_calendar_date(2023, Month::January, 2).unwrap();
        let dto2 = WeatherData::new(d2, Some(12.0), Some(6.0), Some(9.0), None, None, None, None);
        gw.upsert_weather_data(&[dto2], 3).unwrap();
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::January, 3).unwrap();
        let merged = gw.weather_data_for_period(3, start, end).unwrap();
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn latest_and_earliest_date_scan_year_files() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(4, 2023);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, r#"{"2023-01-02": {}, "2023-01-01": {}}"#).unwrap();
        let gw = local_gateway(dir.path());
        let earliest = gw.earliest_date(4).unwrap();
        let latest = gw.latest_date(4).unwrap();
        assert_eq!(
            earliest,
            Some(Date::from_calendar_date(2023, Month::January, 1).unwrap())
        );
        assert_eq!(
            latest,
            Some(Date::from_calendar_date(2023, Month::January, 2).unwrap())
        );
    }

    #[test]
    fn historical_data_count_requires_temp_max_and_min() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(5, 2023);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            r#"{"2023-01-01": {"temperature_max": 10.0, "temperature_min": 5.0}, "2023-01-02": {"temperature_max": null, "temperature_min": 6.0}}"#,
        )
        .unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::January, 2).unwrap();
        assert_eq!(
            gw.historical_data_count(5, start, end).unwrap(),
            1
        );
    }

    #[test]
    fn invalid_json_returns_error_not_empty_map() {
        let dir = tempdir().unwrap();
        let key = WeatherDataGcsBulkGateway::object_key(9, 2023);
        let path = dir.path().join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "not-json").unwrap();
        let gw = local_gateway(dir.path());
        let start = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let end = start;
        assert!(gw.weather_data_for_period(9, start, end).is_err());
    }

    fn cached_local_gateway(dir: &Path, cache_config: WeatherYearCacheConfig) -> WeatherDataGcsBulkGateway {
        WeatherDataGcsBulkGateway::with_cache_config(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: Some(dir.to_path_buf()),
            },
            cache_config,
        )
    }

    fn write_year_json(dir: &Path, location_id: i64, year: i32, content: &str) {
        let key = WeatherDataGcsBulkGateway::object_key(location_id, year);
        let path = dir.join(&key);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn year_cache_serves_second_read_without_storage_io() {
        let dir = tempdir().unwrap();
        write_year_json(
            dir.path(),
            10,
            2023,
            r#"{"2023-01-01": {"temperature_max": 11.0, "temperature_min": 3.0}}"#,
        );
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        let first = gw.weather_data_for_period(10, d, d).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(gw.io_counts().0, 1);

        let second = gw.weather_data_for_period(10, d, d).unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].temperature_max, Some(11.0));
        assert_eq!(gw.io_counts().0, 1);
    }

    #[test]
    fn year_cache_negative_caches_missing_year_and_overwrites_on_upsert() {
        let dir = tempdir().unwrap();
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        assert!(gw.weather_data_for_period(11, d, d).unwrap().is_empty());
        assert_eq!(gw.io_counts().0, 1);

        // Second read of missing year must hit negative cache (no extra read).
        assert!(gw.weather_data_for_period(11, d, d).unwrap().is_empty());
        assert_eq!(gw.io_counts().0, 1);

        // Upsert reads storage directly (+1 read), writes, and updates cache write-through.
        let dto = WeatherData::new(d, Some(18.0), Some(7.0), Some(12.5), None, None, None, None);
        gw.upsert_weather_data(&[dto], 11).unwrap();
        assert_eq!(gw.io_counts().0, 2);

        // Subsequent read returns latest data directly from cache (no extra read).
        let after = gw.weather_data_for_period(11, d, d).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].temperature_max, Some(18.0));
        assert_eq!(gw.io_counts().0, 2);
    }

    #[test]
    fn upsert_bypasses_cache_on_read_to_prevent_lost_update_and_writes_through() {
        let dir = tempdir().unwrap();
        write_year_json(
            dir.path(),
            12,
            2023,
            r#"{"2023-01-01": {"temperature_max": 10.0, "temperature_min": 2.0}}"#,
        );
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
        let d1 = Date::from_calendar_date(2023, Month::January, 1).unwrap();
        let d3 = Date::from_calendar_date(2023, Month::January, 3).unwrap();

        // Populate cache with only 2023-01-01
        assert_eq!(gw.weather_data_for_period(12, d1, d3).unwrap().len(), 1);
        assert_eq!(gw.io_counts().0, 1);

        // External writer adds 2023-01-02 directly to storage
        write_year_json(
            dir.path(),
            12,
            2023,
            r#"{"2023-01-01": {"temperature_max": 10.0, "temperature_min": 2.0}, "2023-01-02": {"temperature_max": 11.0, "temperature_min": 3.0}}"#,
        );

        // Upsert 2023-01-03 must read directly from storage (preserving 2023-01-02) and refresh cache
        let dto3 = WeatherData::new(d3, Some(12.0), Some(4.0), Some(8.0), None, None, None, None);
        gw.upsert_weather_data(&[dto3], 12).unwrap();
        assert_eq!(gw.io_counts().0, 2);

        let merged = gw.weather_data_for_period(12, d1, d3).unwrap();
        assert_eq!(merged.len(), 3);
        assert_eq!(gw.io_counts().0, 2);
    }

    #[test]
    fn year_cache_does_not_cache_corrupt_json_errors() {
        let dir = tempdir().unwrap();
        write_year_json(dir.path(), 13, 2023, "corrupt-json");
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        assert!(gw.weather_data_for_period(13, d, d).is_err());
        assert_eq!(gw.year_cache.len(), 0);
        assert!(gw.weather_data_for_period(13, d, d).is_err());
        assert_eq!(gw.io_counts().0, 2);
    }

    #[test]
    fn local_root_default_constructor_bypasses_year_cache() {
        let dir = tempdir().unwrap();
        write_year_json(
            dir.path(),
            14,
            2023,
            r#"{"2023-01-01": {"temperature_max": 10.0}}"#,
        );
        let gw = local_gateway(dir.path());
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        assert_eq!(gw.weather_data_for_period(14, d, d).unwrap()[0].temperature_max, Some(10.0));
        // External write (as R4 contract fixtures do) must be immediately visible.
        write_year_json(
            dir.path(),
            14,
            2023,
            r#"{"2023-01-01": {"temperature_max": 25.0}}"#,
        );
        assert_eq!(gw.weather_data_for_period(14, d, d).unwrap()[0].temperature_max, Some(25.0));
        assert_eq!(gw.io_counts().0, 2);
    }

    #[test]
    fn parallel_year_fetcher_bounds_concurrency_and_propagates_read_log_suffix() {
        use std::sync::atomic::AtomicUsize;
        use std::time::Duration;

        let years: Vec<i32> = (2015..=2024).collect();
        let in_flight = AtomicUsize::new(0);
        let max_seen = AtomicUsize::new(0);

        set_gcs_read_log_suffix(Some(" plan_id=77 step=weather_prediction".into()));
        let results: Vec<(i32, Result<Option<String>, ()>)> =
            fetch_years_with_concurrency(&years, 4, |_year| {
                let suffix = gcs_read_log_suffix_snapshot();
                let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(cur, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(15));
                in_flight.fetch_sub(1, Ordering::SeqCst);
                Ok(suffix)
            });
        set_gcs_read_log_suffix(None);

        assert_eq!(results.len(), 10);
        for (_, res) in &results {
            assert_eq!(
                res.as_ref().unwrap().as_deref(),
                Some(" plan_id=77 step=weather_prediction")
            );
        }
        let peak = max_seen.load(Ordering::SeqCst);
        assert!(peak >= 2, "expected parallel execution, saw peak={peak}");
        assert!(peak <= 4, "expected concurrency <= 4, saw peak={peak}");
        assert_eq!(gcs_read_log_suffix_snapshot(), None);
    }

    #[test]
    fn multi_year_period_fetches_all_ten_years_sorted_and_only_reads_cache_misses() {
        let dir = tempdir().unwrap();
        for year in 2015..=2024 {
            write_year_json(
                dir.path(),
                20,
                year,
                &format!(
                    r#"{{"{year}-06-15": {{"temperature_max": {}.0, "temperature_min": 10.0}}}}"#,
                    year - 2000
                ),
            );
        }
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());

        // First query: 2020..=2022 (3 years -> 3 reads)
        let first = gw
            .weather_data_for_period(
                20,
                Date::from_calendar_date(2020, Month::January, 1).unwrap(),
                Date::from_calendar_date(2022, Month::December, 31).unwrap(),
            )
            .unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(gw.io_counts().0, 3);

        // Second query: 2015..=2024 (10 years -> only 7 cache misses read, total 10 reads)
        let all = gw
            .weather_data_for_period(
                20,
                Date::from_calendar_date(2015, Month::January, 1).unwrap(),
                Date::from_calendar_date(2024, Month::December, 31).unwrap(),
            )
            .unwrap();
        assert_eq!(all.len(), 10);
        for (idx, year) in (2015..=2024).enumerate() {
            assert_eq!(all[idx].date.year(), year);
        }
        assert_eq!(gw.io_counts().0, 10);
    }

    #[test]
    fn multi_year_period_returns_error_when_any_year_is_corrupt_without_caching_corrupt_year() {
        let dir = tempdir().unwrap();
        for year in 2020..=2023 {
            let content = if year == 2022 {
                "not-valid-json".to_string()
            } else {
                format!(r#"{{"{year}-05-01": {{"temperature_max": 20.0}}}}"#)
            };
            write_year_json(dir.path(), 21, year, &content);
        }
        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());

        let err = gw
            .weather_data_for_period(
                21,
                Date::from_calendar_date(2020, Month::January, 1).unwrap(),
                Date::from_calendar_date(2023, Month::December, 31).unwrap(),
            )
            .expect_err("corrupt year must fail closed");
        assert!(matches!(err, WeatherDataGcsError::Json(_)));

        // Corrupt year 2022 must not be cached; reading it again still errors.
        let d2022 = Date::from_calendar_date(2022, Month::May, 1).unwrap();
        assert!(gw.weather_data_for_period(21, d2022, d2022).is_err());
    }

    #[test]
    fn year_cache_negative_cache_expires_and_reloads_from_storage_via_gateway() {
        use std::sync::Mutex;
        use std::time::Duration;

        let dir = tempdir().unwrap();
        let t0 = Instant::now();
        let clock = Arc::new(Mutex::new(t0));
        let clock_reader = Arc::clone(&clock);
        let gw = WeatherDataGcsBulkGateway::with_cache_config_and_clock(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: Some(dir.path().to_path_buf()),
            },
            WeatherYearCacheConfig {
                enabled: true,
                max_entries: 16,
                past_year_ttl: Duration::from_secs(3600),
                current_or_future_year_ttl: Duration::from_secs(600),
                missing_year_ttl: Duration::from_secs(30),
            },
            Arc::new(move || *clock_reader.lock().unwrap()),
        );
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        // Initial miss populates negative cache (1 read)
        assert!(gw.weather_data_for_period(22, d, d).unwrap().is_empty());
        assert_eq!(gw.io_counts().0, 1);

        // External file appears while negative cache is still valid
        write_year_json(
            dir.path(),
            22,
            2023,
            r#"{"2023-01-01": {"temperature_max": 19.5, "temperature_min": 8.5}}"#,
        );
        *clock.lock().unwrap() = t0 + Duration::from_secs(29);
        assert!(gw.weather_data_for_period(22, d, d).unwrap().is_empty());
        assert_eq!(gw.io_counts().0, 1);

        // Once missing_year_ttl elapses, gateway reloads from storage
        *clock.lock().unwrap() = t0 + Duration::from_secs(30);
        let reloaded = gw.weather_data_for_period(22, d, d).unwrap();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].temperature_max, Some(19.5));
        assert_eq!(gw.io_counts().0, 2);
    }

    #[test]
    fn year_cache_rejects_non_utf8_bytes_without_caching_empty_map() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("weather_data/23/2023.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0xff_u8, 0xfe, 0x00]).unwrap();

        let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
        let d = Date::from_calendar_date(2023, Month::January, 1).unwrap();

        let err = gw
            .weather_data_for_period(23, d, d)
            .expect_err("non-UTF-8 bytes must fail closed");
        assert!(matches!(err, WeatherDataGcsError::Json(_)));
        assert_eq!(gw.year_cache.len(), 0);
        assert!(gw.weather_data_for_period(23, d, d).is_err());
        assert_eq!(gw.io_counts().0, 2);

        // Whitespace-only object still parses as empty map.
        write_year_json(dir.path(), 23, 2022, "  \n\t ");
        let d2022 = Date::from_calendar_date(2022, Month::January, 1).unwrap();
        assert!(gw.weather_data_for_period(23, d2022, d2022).unwrap().is_empty());
    }

    #[test]
    fn multi_year_period_returns_lowest_year_error_deterministically() {
        let dir = tempdir().unwrap();
        write_year_json(
            dir.path(),
            24,
            2020,
            r#"{"2020-05-01": {"temperature_max": 20.0}}"#,
        );
        // 2021 fails with key syntax error; 2023 fails with invalid type (sequence vs map).
        write_year_json(dir.path(), 24, 2021, "{bad");
        write_year_json(
            dir.path(),
            24,
            2022,
            r#"{"2022-05-01": {"temperature_max": 22.0}}"#,
        );
        write_year_json(dir.path(), 24, 2023, "[1, 2, 3]");

        let start = Date::from_calendar_date(2020, Month::January, 1).unwrap();
        let end = Date::from_calendar_date(2023, Month::December, 31).unwrap();

        for _ in 0..5 {
            let gw = cached_local_gateway(dir.path(), WeatherYearCacheConfig::enabled_default());
            let err = gw
                .weather_data_for_period(24, start, end)
                .expect_err("multiple corrupt years must return error");
            let msg = err.to_string();
            assert!(
                msg.contains("key must be a string"),
                "expected earliest corrupt year (2021) error, got: {msg}"
            );
        }
    }

    #[test]
    fn log_suffix_guard_clears_suffix_on_drop_and_unwind() {
        set_gcs_read_log_suffix(None);
        {
            let _guard = LogSuffixGuard::enter(Some(" step=normal".into()));
            assert_eq!(
                gcs_read_log_suffix_snapshot().as_deref(),
                Some(" step=normal")
            );
        }
        assert_eq!(gcs_read_log_suffix_snapshot(), None);

        let panicked = std::panic::catch_unwind(|| {
            let _guard = LogSuffixGuard::enter(Some(" step=panic".into()));
            assert_eq!(
                gcs_read_log_suffix_snapshot().as_deref(),
                Some(" step=panic")
            );
            panic!("simulated worker panic");
        });
        assert!(panicked.is_err());
        assert_eq!(gcs_read_log_suffix_snapshot(), None);
    }
}
