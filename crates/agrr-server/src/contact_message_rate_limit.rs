//! IP-based rate limiting for anonymous `POST /api/v1/contact_messages`.

use agrr_domain::contact_messages::ports::{ContactMessageRateLimiterPort, RateLimitTrackResult};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DEFAULT_LIMIT_CONFIG: &str = "10/min";
const DEFAULT_PERIOD_SECS: u64 = 60;
const SWEEP_AT_BUCKET_COUNT: usize = 1024;
const MAX_BUCKET_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContactMessageRateLimitConfig {
    pub limit: u32,
    pub period_secs: u64,
}

impl ContactMessageRateLimitConfig {
    pub fn from_env() -> Self {
        parse_limit_config(
            std::env::var("CONTACT_RATE_LIMIT")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .as_deref()
                .unwrap_or(DEFAULT_LIMIT_CONFIG),
        )
    }
}

pub fn parse_limit_config(value: &str) -> ContactMessageRateLimitConfig {
    let trimmed = value.trim();
    if let Some((limit_str, period_str)) = trimmed.split_once('/') {
        let limit = limit_str.trim().parse().unwrap_or(10);
        let period_secs = period_seconds(period_str.trim());
        return ContactMessageRateLimitConfig { limit, period_secs };
    }
    if let Ok(limit) = trimmed.parse::<u32>() {
        return ContactMessageRateLimitConfig {
            limit,
            period_secs: DEFAULT_PERIOD_SECS,
        };
    }
    ContactMessageRateLimitConfig {
        limit: 10,
        period_secs: DEFAULT_PERIOD_SECS,
    }
}

fn period_seconds(period: &str) -> u64 {
    match period.to_ascii_lowercase().as_str() {
        "second" | "sec" | "s" => 1,
        "minute" | "min" | "m" => 60,
        "hour" | "hr" | "h" => 3_600,
        "day" | "d" => 86_400,
        _ => DEFAULT_PERIOD_SECS,
    }
}

#[derive(Debug)]
struct WindowEntry {
    window_start: Instant,
    count: u32,
}

pub struct ContactMessageRateLimiter {
    config: ContactMessageRateLimitConfig,
    buckets: Mutex<HashMap<String, WindowEntry>>,
}

impl ContactMessageRateLimiter {
    pub fn new(config: ContactMessageRateLimitConfig) -> Self {
        Self {
            config,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn from_env() -> Self {
        Self::new(ContactMessageRateLimitConfig::from_env())
    }

    pub fn track_ip(&self, ip: &str) -> RateLimitTrackResult {
        if self.config.limit == 0 {
            return RateLimitTrackResult::Ok;
        }
        self.track_at(
            ip,
            Instant::now(),
            SWEEP_AT_BUCKET_COUNT,
            MAX_BUCKET_ENTRIES,
        )
    }

    fn track_at(
        &self,
        ip: &str,
        now: Instant,
        sweep_at: usize,
        max_entries: usize,
    ) -> RateLimitTrackResult {
        let key = format!("contact_message_rate:{}", ip);
        let window = Duration::from_secs(self.config.period_secs);
        let mut buckets = self.buckets.lock().expect("contact rate limit mutex");
        if buckets.len() >= sweep_at {
            buckets.retain(|_, entry| now.duration_since(entry.window_start) < window);
        }
        let known = buckets.contains_key(&key);
        if !known && buckets.len() >= max_entries {
            return RateLimitTrackResult::RateLimited;
        }
        let entry = buckets.entry(key).or_insert(WindowEntry {
            window_start: now,
            count: 0,
        });
        if now.duration_since(entry.window_start) >= window {
            entry.window_start = now;
            entry.count = 0;
        }
        entry.count += 1;
        if entry.count > self.config.limit {
            RateLimitTrackResult::RateLimited
        } else {
            RateLimitTrackResult::Ok
        }
    }

    #[cfg(test)]
    fn test_bucket_count(&self) -> usize {
        self.buckets.lock().expect("contact rate limit mutex").len()
    }
}

pub struct ContactMessageRateLimiterAdapter<'a> {
    limiter: &'a ContactMessageRateLimiter,
    remote_ip: String,
}

impl<'a> ContactMessageRateLimiterAdapter<'a> {
    pub fn new(limiter: &'a ContactMessageRateLimiter, remote_ip: impl Into<String>) -> Self {
        Self {
            limiter,
            remote_ip: remote_ip.into(),
        }
    }
}

impl ContactMessageRateLimiterPort for ContactMessageRateLimiterAdapter<'_> {
    fn track(&self) -> RateLimitTrackResult {
        self.limiter.track_ip(&self.remote_ip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_limit_config_supports_day_and_second_suffixes() {
        assert_eq!(
            parse_limit_config("2/day"),
            ContactMessageRateLimitConfig {
                limit: 2,
                period_secs: 86_400,
            }
        );
        assert_eq!(
            parse_limit_config("20/sec"),
            ContactMessageRateLimitConfig {
                limit: 20,
                period_secs: 1,
            }
        );
    }

    #[test]
    fn parse_limit_config_supports_per_minute_and_plain_number() {
        assert_eq!(
            parse_limit_config("10/min"),
            ContactMessageRateLimitConfig {
                limit: 10,
                period_secs: 60,
            }
        );
        assert_eq!(
            parse_limit_config("5"),
            ContactMessageRateLimitConfig {
                limit: 5,
                period_secs: 60,
            }
        );
    }

    #[test]
    fn track_ip_returns_rate_limited_after_limit_exceeded() {
        let limiter = ContactMessageRateLimiter::new(ContactMessageRateLimitConfig {
            limit: 2,
            period_secs: 60,
        });
        assert_eq!(limiter.track_ip("203.0.113.1"), RateLimitTrackResult::Ok);
        assert_eq!(limiter.track_ip("203.0.113.1"), RateLimitTrackResult::Ok);
        assert_eq!(
            limiter.track_ip("203.0.113.1"),
            RateLimitTrackResult::RateLimited
        );
        assert_eq!(limiter.track_ip("203.0.113.2"), RateLimitTrackResult::Ok);
    }

    #[test]
    fn parse_limit_config_maps_hour_suffix_and_falls_back_on_garbage() {
        assert_eq!(
            parse_limit_config("3/hour"),
            ContactMessageRateLimitConfig {
                limit: 3,
                period_secs: 3_600,
            }
        );
        assert_eq!(
            parse_limit_config("not-a-limit"),
            ContactMessageRateLimitConfig {
                limit: 10,
                period_secs: 60,
            }
        );
    }

    #[test]
    fn track_ip_skips_limiting_when_limit_is_zero() {
        let limiter = ContactMessageRateLimiter::new(ContactMessageRateLimitConfig {
            limit: 0,
            period_secs: 60,
        });
        for _ in 0..5 {
            assert_eq!(limiter.track_ip("203.0.113.9"), RateLimitTrackResult::Ok);
        }
    }

    #[test]
    fn track_at_removes_expired_ips_on_sweep() {
        let limiter = ContactMessageRateLimiter::new(ContactMessageRateLimitConfig {
            limit: 10,
            period_secs: 60,
        });
        let t0 = Instant::now();
        assert_eq!(
            limiter.track_at("203.0.113.1", t0, 1, 100),
            RateLimitTrackResult::Ok
        );
        assert_eq!(limiter.test_bucket_count(), 1);
        let t1 = t0 + Duration::from_secs(61);
        assert_eq!(
            limiter.track_at("203.0.113.2", t1, 1, 100),
            RateLimitTrackResult::Ok
        );
        assert_eq!(
            limiter.test_bucket_count(),
            1,
            "expired IP bucket should be swept when len >= sweep_at"
        );
    }

    #[test]
    fn track_at_rejects_unknown_ip_when_at_capacity() {
        let limiter = ContactMessageRateLimiter::new(ContactMessageRateLimitConfig {
            limit: 10,
            period_secs: 60,
        });
        let now = Instant::now();
        assert_eq!(
            limiter.track_at("203.0.113.1", now, 1024, 2),
            RateLimitTrackResult::Ok
        );
        assert_eq!(
            limiter.track_at("203.0.113.2", now, 1024, 2),
            RateLimitTrackResult::Ok
        );
        assert_eq!(
            limiter.track_at("203.0.113.3", now, 1024, 2),
            RateLimitTrackResult::RateLimited
        );
        assert_eq!(limiter.test_bucket_count(), 2);
    }

    #[test]
    fn track_at_continues_counting_known_ip_at_capacity() {
        let limiter = ContactMessageRateLimiter::new(ContactMessageRateLimitConfig {
            limit: 2,
            period_secs: 60,
        });
        let now = Instant::now();
        assert_eq!(
            limiter.track_at("203.0.113.1", now, 1024, 1),
            RateLimitTrackResult::Ok
        );
        assert_eq!(
            limiter.track_at("203.0.113.1", now, 1024, 1),
            RateLimitTrackResult::Ok,
            "known IP should still advance count at max_entries capacity"
        );
        assert_eq!(
            limiter.track_at("203.0.113.1", now, 1024, 1),
            RateLimitTrackResult::RateLimited
        );
    }
}
