//! Bounded in-memory LRU + TTL cache for parsed GCS weather year files.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::weather_json::WeatherDataGcsConfig;

pub const DEFAULT_YEAR_CACHE_MAX_ENTRIES: usize = 500;
pub const DEFAULT_PAST_YEAR_TTL: Duration = Duration::from_secs(6 * 3600);
pub const DEFAULT_CURRENT_OR_FUTURE_YEAR_TTL: Duration = Duration::from_secs(10 * 60);
pub const DEFAULT_MISSING_YEAR_TTL: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Clone)]
pub struct WeatherYearCacheConfig {
    pub enabled: bool,
    pub max_entries: usize,
    pub past_year_ttl: Duration,
    pub current_or_future_year_ttl: Duration,
    pub missing_year_ttl: Duration,
}

impl WeatherYearCacheConfig {
    /// Remote GCS enables caching by default; local FS (`local_root`) bypasses it by default
    /// so external file writes (e.g. R4 contract fixtures) are immediately visible.
    pub fn for_gcs_config(config: &WeatherDataGcsConfig) -> Self {
        let enabled = config.use_http && config.local_root.is_none();
        Self {
            enabled,
            ..Self::enabled_default()
        }
    }

    pub fn enabled_default() -> Self {
        Self {
            enabled: true,
            max_entries: DEFAULT_YEAR_CACHE_MAX_ENTRIES,
            past_year_ttl: DEFAULT_PAST_YEAR_TTL,
            current_or_future_year_ttl: DEFAULT_CURRENT_OR_FUTURE_YEAR_TTL,
            missing_year_ttl: DEFAULT_MISSING_YEAR_TTL,
        }
    }

    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::enabled_default()
        }
    }
}

struct CacheEntry {
    value: Arc<BTreeMap<String, Value>>,
    expires_at: Instant,
    last_access_seq: u64,
}

#[derive(Default)]
struct LruState {
    entries: HashMap<(i64, i32), CacheEntry>,
    access_seq: u64,
}

pub(crate) struct WeatherYearCache {
    config: WeatherYearCacheConfig,
    inner: Mutex<LruState>,
}

impl WeatherYearCache {
    pub(crate) fn new(config: WeatherYearCacheConfig) -> Self {
        Self {
            config,
            inner: Mutex::new(LruState::default()),
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.config.enabled && self.config.max_entries > 0
    }

    pub(crate) fn get(
        &self,
        location_id: i64,
        year: i32,
        now: Instant,
    ) -> Option<Arc<BTreeMap<String, Value>>> {
        if !self.is_enabled() {
            return None;
        }
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = (location_id, year);
        let expired = match state.entries.get(&key) {
            Some(entry) => now >= entry.expires_at,
            None => return None,
        };
        if expired {
            state.entries.remove(&key);
            return None;
        }
        state.access_seq = state.access_seq.wrapping_add(1);
        let seq = state.access_seq;
        let entry = state.entries.get_mut(&key)?;
        entry.last_access_seq = seq;
        Some(Arc::clone(&entry.value))
    }

    pub(crate) fn put(
        &self,
        location_id: i64,
        year: i32,
        value: Arc<BTreeMap<String, Value>>,
        is_missing: bool,
        now: Instant,
        current_year: i32,
    ) {
        if !self.is_enabled() {
            return;
        }
        let ttl = if is_missing {
            self.config.missing_year_ttl
        } else if year < current_year {
            self.config.past_year_ttl
        } else {
            self.config.current_or_future_year_ttl
        };
        let key = (location_id, year);
        let mut state = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if ttl.is_zero() {
            state.entries.remove(&key);
            return;
        }
        if !state.entries.contains_key(&key) && state.entries.len() >= self.config.max_entries {
            state.entries.retain(|_, entry| now < entry.expires_at);
            while state.entries.len() >= self.config.max_entries {
                if let Some((&oldest_key, _)) = state
                    .entries
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_access_seq)
                {
                    state.entries.remove(&oldest_key);
                } else {
                    break;
                }
            }
        }
        state.access_seq = state.access_seq.wrapping_add(1);
        let seq = state.access_seq;
        state.entries.insert(
            key,
            CacheEntry {
                value,
                expires_at: now + ttl,
                last_access_seq: seq,
            },
        );
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_map(date: &str) -> Arc<BTreeMap<String, Value>> {
        let mut map = BTreeMap::new();
        map.insert(date.to_string(), json!({"temperature_max": 10.0}));
        Arc::new(map)
    }

    #[test]
    fn past_year_uses_longer_ttl_than_current_or_future_year() {
        let cache = WeatherYearCache::new(WeatherYearCacheConfig {
            enabled: true,
            max_entries: 10,
            past_year_ttl: Duration::from_secs(600),
            current_or_future_year_ttl: Duration::from_secs(60),
            missing_year_ttl: Duration::from_secs(30),
        });
        let t0 = Instant::now();
        cache.put(1, 2024, sample_map("2024-01-01"), false, t0, 2026);
        cache.put(1, 2026, sample_map("2026-01-01"), false, t0, 2026);

        // After 59s: both hit
        assert!(cache.get(1, 2024, t0 + Duration::from_secs(59)).is_some());
        assert!(cache.get(1, 2026, t0 + Duration::from_secs(59)).is_some());

        // At 60s: current year expires, past year still hits
        assert!(cache.get(1, 2026, t0 + Duration::from_secs(60)).is_none());
        assert!(cache.get(1, 2024, t0 + Duration::from_secs(60)).is_some());

        // At 600s: past year also expires
        assert!(cache.get(1, 2024, t0 + Duration::from_secs(600)).is_none());
    }

    #[test]
    fn missing_year_uses_short_negative_cache_ttl() {
        let cache = WeatherYearCache::new(WeatherYearCacheConfig {
            enabled: true,
            max_entries: 10,
            past_year_ttl: Duration::from_secs(600),
            current_or_future_year_ttl: Duration::from_secs(60),
            missing_year_ttl: Duration::from_secs(15),
        });
        let t0 = Instant::now();
        cache.put(1, 1995, Arc::new(BTreeMap::new()), true, t0, 2026);

        let hit = cache.get(1, 1995, t0 + Duration::from_secs(14));
        assert!(hit.is_some());
        assert!(hit.unwrap().is_empty());

        assert!(cache.get(1, 1995, t0 + Duration::from_secs(15)).is_none());
    }

    #[test]
    fn lru_evicts_least_recently_used_entry_when_capacity_exceeded() {
        let cache = WeatherYearCache::new(WeatherYearCacheConfig {
            enabled: true,
            max_entries: 2,
            past_year_ttl: Duration::from_secs(600),
            current_or_future_year_ttl: Duration::from_secs(60),
            missing_year_ttl: Duration::from_secs(15),
        });
        let t0 = Instant::now();
        cache.put(1, 2020, sample_map("2020-01-01"), false, t0, 2026);
        cache.put(1, 2021, sample_map("2021-01-01"), false, t0, 2026);

        // Touch 2020 so 2021 becomes LRU
        assert!(cache.get(1, 2020, t0 + Duration::from_secs(1)).is_some());

        // Insert 2022 -> must evict 2021, keep 2020 and 2022
        cache.put(1, 2022, sample_map("2022-01-01"), false, t0 + Duration::from_secs(2), 2026);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(1, 2021, t0 + Duration::from_secs(3)).is_none());
        assert!(cache.get(1, 2020, t0 + Duration::from_secs(3)).is_some());
        assert!(cache.get(1, 2022, t0 + Duration::from_secs(3)).is_some());
    }

    #[test]
    fn disabled_cache_never_stores_or_returns_entries() {
        let cache = WeatherYearCache::new(WeatherYearCacheConfig::disabled());
        let t0 = Instant::now();
        cache.put(1, 2024, sample_map("2024-01-01"), false, t0, 2026);
        assert_eq!(cache.len(), 0);
        assert!(cache.get(1, 2024, t0).is_none());
    }

    #[test]
    fn enabled_with_zero_max_entries_never_stores_or_returns() {
        let cache = WeatherYearCache::new(WeatherYearCacheConfig {
            enabled: true,
            max_entries: 0,
            ..WeatherYearCacheConfig::enabled_default()
        });
        let t0 = Instant::now();
        cache.put(1, 2024, sample_map("2024-01-01"), false, t0, 2026);
        assert_eq!(cache.len(), 0);
        assert!(cache.get(1, 2024, t0).is_none());
        assert!(!cache.is_enabled());
    }

    #[test]
    fn for_gcs_config_disables_cache_for_local_root_and_enables_for_remote_http() {
        let local = WeatherYearCacheConfig::for_gcs_config(&WeatherDataGcsConfig {
            bucket: "b".into(),
            use_http: true,
            local_root: Some(std::path::PathBuf::from("/tmp/local")),
        });
        assert!(!local.enabled);

        let remote = WeatherYearCacheConfig::for_gcs_config(&WeatherDataGcsConfig {
            bucket: "b".into(),
            use_http: true,
            local_root: None,
        });
        assert!(remote.enabled);
    }
}
