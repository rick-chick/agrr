//! GCS JSON API + local FS — authenticated read/write/list (Ruby SDK parity).

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use reqwest::StatusCode;
use serde_json::Value;

use crate::gcs_io_counters::{record_list, record_read, record_write};
use crate::gcs_read_log::log_read;
use crate::weather_json::{WeatherDataGcsConfig, WeatherDataGcsError};

const DEFAULT_GCS_API_BASE_URL: &str = "https://storage.googleapis.com";
const DEFAULT_METADATA_TOKEN_URL: &str =
    "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token";
const TOKEN_REFRESH_MARGIN: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
struct CachedToken {
    token: String,
    expires_at: Instant,
}

#[derive(Default)]
pub(crate) struct GcpTokenCache {
    cached: RwLock<Option<CachedToken>>,
    refresh_lock: Mutex<()>,
}

impl GcpTokenCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get_or_refresh<F>(
        &self,
        now: Instant,
        fetch: F,
    ) -> Result<String, WeatherDataGcsError>
    where
        F: FnOnce() -> Result<(String, Duration), WeatherDataGcsError>,
    {
        if let Some(entry) = self
            .cached
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if now < entry.expires_at {
                return Ok(entry.token.clone());
            }
        }

        let _refresh_guard = self
            .refresh_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        if let Some(entry) = self
            .cached
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if now < entry.expires_at {
                return Ok(entry.token.clone());
            }
        }

        let (token, ttl) = fetch()?;
        let effective_ttl = ttl.saturating_sub(TOKEN_REFRESH_MARGIN);
        let mut writer = self.cached.write().unwrap_or_else(|e| e.into_inner());
        *writer = Some(CachedToken {
            token: token.clone(),
            expires_at: now + effective_ttl,
        });
        Ok(token)
    }

    pub(crate) fn invalidate_if_matches(&self, stale_token: &str) {
        let mut writer = self.cached.write().unwrap_or_else(|e| e.into_inner());
        if writer.as_ref().is_some_and(|e| e.token == stale_token) {
            *writer = None;
        }
    }
}

fn shared_token_cache() -> &'static Arc<GcpTokenCache> {
    static CACHE: OnceLock<Arc<GcpTokenCache>> = OnceLock::new();
    CACHE.get_or_init(|| Arc::new(GcpTokenCache::new()))
}

pub struct GcsObjectClient {
    config: WeatherDataGcsConfig,
    http: Client,
    token_cache: Arc<GcpTokenCache>,
    api_base_url: String,
    metadata_token_url: String,
    io_reads: AtomicU64,
    io_lists: AtomicU64,
    io_writes: AtomicU64,
}

/// One process-wide blocking client. Per-request `Client::new()` + drop inside Tokio workers panics.
fn shared_blocking_http_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(Client::new)
}

/// Initialize the process-wide blocking client off the Tokio runtime (safe from `#[tokio::main]`).
pub fn preload_blocking_http_client() {
    std::thread::Builder::new()
        .name("gcs-blocking-http-init".into())
        .spawn(|| {
            let _ = shared_blocking_http_client();
        })
        .expect("spawn gcs blocking http init thread")
        .join()
        .expect("join gcs blocking http init thread");
}

impl GcsObjectClient {
    pub fn new(config: WeatherDataGcsConfig) -> Self {
        Self {
            config,
            http: shared_blocking_http_client().clone(),
            token_cache: Arc::clone(shared_token_cache()),
            api_base_url: DEFAULT_GCS_API_BASE_URL.to_string(),
            metadata_token_url: DEFAULT_METADATA_TOKEN_URL.to_string(),
            io_reads: AtomicU64::new(0),
            io_lists: AtomicU64::new(0),
            io_writes: AtomicU64::new(0),
        }
    }

    #[cfg(test)]
    fn with_test_endpoints(
        config: WeatherDataGcsConfig,
        token_cache: Arc<GcpTokenCache>,
        api_base_url: impl Into<String>,
        metadata_token_url: impl Into<String>,
    ) -> Self {
        Self {
            config,
            http: shared_blocking_http_client().clone(),
            token_cache,
            api_base_url: api_base_url.into(),
            metadata_token_url: metadata_token_url.into(),
            io_reads: AtomicU64::new(0),
            io_lists: AtomicU64::new(0),
            io_writes: AtomicU64::new(0),
        }
    }

    /// Instance-scoped `(reads, lists, writes)` counters (isolated across concurrent tests).
    pub fn io_counts(&self) -> (u64, u64, u64) {
        (
            self.io_reads.load(Ordering::Relaxed),
            self.io_lists.load(Ordering::Relaxed),
            self.io_writes.load(Ordering::Relaxed),
        )
    }

    pub fn uses_remote_gcs(&self) -> bool {
        self.config.use_http && self.config.local_root.is_none()
    }

    fn access_token(&self) -> Result<String, WeatherDataGcsError> {
        self.token_cache.get_or_refresh(Instant::now(), || {
            gcp_access_token_from_url(&self.http, &self.metadata_token_url)
        })
    }

    fn send_with_bearer_retry<F>(
        &self,
        mut build_and_send: F,
    ) -> Result<reqwest::blocking::Response, WeatherDataGcsError>
    where
        F: FnMut(&str) -> Result<reqwest::blocking::Response, reqwest::Error>,
    {
        let token = self.access_token()?;
        let resp = build_and_send(&token)?;
        if resp.status() != StatusCode::UNAUTHORIZED {
            return Ok(resp);
        }
        self.token_cache.invalidate_if_matches(&token);
        let refreshed = self.access_token()?;
        Ok(build_and_send(&refreshed)?)
    }

    /// Missing object or local file — not a transport failure.
    pub fn read_object(&self, key: &str) -> Result<Option<Vec<u8>>, WeatherDataGcsError> {
        self.io_reads.fetch_add(1, Ordering::Relaxed);
        record_read();
        log_read(&self.config.bucket, key);
        if let Some(root) = &self.config.local_root {
            let path = root.join(key);
            if !path.exists() {
                return Ok(None);
            }
            return Ok(Some(fs::read(path)?));
        }
        if !self.uses_remote_gcs() {
            return Ok(None);
        }
        let url = object_media_url(&self.api_base_url, &self.config.bucket, key);
        let resp = self.send_with_bearer_retry(|token| self.http.get(&url).bearer_auth(token).send())?;
        match resp.status() {
            StatusCode::NOT_FOUND => Ok(None),
            s if s.is_success() => Ok(Some(resp.bytes()?.to_vec())),
            s => Err(WeatherDataGcsError::HttpStatus {
                status: s.as_u16(),
                message: resp.text().unwrap_or_default(),
            }),
        }
    }

    pub fn write_object(&self, key: &str, bytes: &[u8]) -> Result<(), WeatherDataGcsError> {
        self.write_object_with_content_type(key, "application/json", bytes)
    }

    pub fn write_object_with_content_type(
        &self,
        key: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Result<(), WeatherDataGcsError> {
        self.io_writes.fetch_add(1, Ordering::Relaxed);
        record_write();
        if let Some(root) = &self.config.local_root {
            let path = root.join(key);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut file = fs::File::create(path)?;
            file.write_all(bytes)?;
            return Ok(());
        }
        if !self.uses_remote_gcs() {
            return Err(WeatherDataGcsError::MissingBucket);
        }
        let upload_url = format!(
            "{}/upload/storage/v1/b/{}/o?uploadType=media&name={}",
            self.api_base_url,
            self.config.bucket,
            urlencoding_key(key)
        );
        self.send_with_bearer_retry(|token| {
            self.http
                .post(&upload_url)
                .bearer_auth(token)
                .header("Content-Type", content_type)
                .body(bytes.to_vec())
                .send()
        })?
        .error_for_status()?;
        Ok(())
    }

    pub fn delete_object(&self, key: &str) -> Result<(), WeatherDataGcsError> {
        if let Some(root) = &self.config.local_root {
            let path = root.join(key);
            if path.exists() {
                fs::remove_file(path)?;
            }
            return Ok(());
        }
        if !self.uses_remote_gcs() {
            return Ok(());
        }
        let url = format!(
            "{}/storage/v1/b/{}/o/{}",
            self.api_base_url,
            self.config.bucket,
            urlencoding_key(key)
        );
        let resp =
            self.send_with_bearer_retry(|token| self.http.delete(&url).bearer_auth(token).send())?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        resp.error_for_status()?;
        Ok(())
    }

    pub fn list_object_names(&self, prefix: &str) -> Result<Vec<String>, WeatherDataGcsError> {
        self.io_lists.fetch_add(1, Ordering::Relaxed);
        record_list();
        if let Some(root) = &self.config.local_root {
            return list_local_prefix(root, prefix);
        }
        if !self.uses_remote_gcs() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/storage/v1/b/{}/o?prefix={}",
                self.api_base_url,
                self.config.bucket,
                urlencoding_key(prefix)
            );
            if let Some(ref token) = page_token {
                url.push_str("&pageToken=");
                url.push_str(&urlencoding_key(token));
            }
            let body: Value = self
                .send_with_bearer_retry(|token| self.http.get(&url).bearer_auth(token).send())?
                .error_for_status()?
                .json()?;
            if let Some(items) = body.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                        names.push(name.to_string());
                    }
                }
            }
            page_token = body
                .get("nextPageToken")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if page_token.is_none() {
                break;
            }
        }
        Ok(names)
    }
}

fn list_local_prefix(root: &Path, prefix: &str) -> Result<Vec<String>, WeatherDataGcsError> {
    let dir = root.join(prefix);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let file_name = file_name.to_string_lossy();
        names.push(format!("{prefix}{file_name}"));
    }
    Ok(names)
}

pub fn urlencoding_key(key: &str) -> String {
    key.split('/')
        .map(|segment| {
            segment
                .chars()
                .map(|c| match c {
                    'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => c.to_string(),
                    _ => format!("%{:02X}", c as u8),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("%2F")
}

fn object_media_url(api_base_url: &str, bucket: &str, key: &str) -> String {
    format!(
        "{api_base_url}/storage/v1/b/{bucket}/o/{}?alt=media",
        urlencoding_key(key)
    )
}

fn gcp_access_token_from_url(
    http: &Client,
    metadata_token_url: &str,
) -> Result<(String, Duration), WeatherDataGcsError> {
    let resp = http
        .get(metadata_token_url)
        .header("Metadata-Flavor", "Google")
        .query(&[(
            "scopes",
            "https://www.googleapis.com/auth/devstorage.read_write",
        )])
        .send()?;
    if !resp.status().is_success() {
        return Err(WeatherDataGcsError::AuthFailed);
    }
    let body: Value = resp.json()?;
    let token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .ok_or(WeatherDataGcsError::AuthFailed)?;
    let expires_in = body
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .filter(|&secs| secs > 0)
        .ok_or(WeatherDataGcsError::AuthFailed)?;
    Ok((token, Duration::from_secs(expires_in)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Barrier;
    use tempfile::tempdir;

    #[test]
    fn urlencoding_key_percent_encodes_special_chars_and_slashes() {
        assert_eq!(
            urlencoding_key("weather_data/42/2024.json"),
            "weather_data%2F42%2F2024.json"
        );
        assert_eq!(urlencoding_key("a b+c"), "a%20b%2Bc");
        assert_eq!(urlencoding_key("safe-name_1.0~"), "safe-name_1.0~");
    }

    #[test]
    fn local_root_read_write_list_roundtrip() {
        let dir = tempdir().unwrap();
        let client = GcsObjectClient::new(WeatherDataGcsConfig {
            bucket: "test-bucket".into(),
            use_http: false,
            local_root: Some(dir.path().to_path_buf()),
        });

        let key = "weather_data/7/2024.json";
        let payload = br#"{"2024-01-01":{"temperature_max":10.0}}"#;
        client.write_object(key, payload).expect("write");
        let read = client.read_object(key).expect("read");
        assert_eq!(read.as_deref(), Some(payload.as_slice()));

        let names = client
            .list_object_names("weather_data/7/")
            .expect("list");
        assert_eq!(names, vec![key.to_string()]);

        assert_eq!(client.read_object("missing/key.json").unwrap(), None);
    }

    #[test]
    fn token_cache_reuses_token_within_ttl_and_refreshes_after_margin() {
        let cache = GcpTokenCache::new();
        let calls = AtomicUsize::new(0);
        let t0 = Instant::now();

        let t1 = cache
            .get_or_refresh(t0, || {
                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Ok((format!("tok-{n}"), Duration::from_secs(3600)))
            })
            .expect("first token");
        assert_eq!(t1, "tok-1");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Just before 3600 - 60 = 3540s: must reuse cached token.
        let t2 = cache
            .get_or_refresh(t0 + Duration::from_secs(3539), || {
                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Ok((format!("tok-{n}"), Duration::from_secs(3600)))
            })
            .expect("cached token");
        assert_eq!(t2, "tok-1");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // At 3540s (margin reached): must refresh.
        let t3 = cache
            .get_or_refresh(t0 + Duration::from_secs(3540), || {
                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                Ok((format!("tok-{n}"), Duration::from_secs(3600)))
            })
            .expect("refreshed token");
        assert_eq!(t3, "tok-2");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn token_cache_does_not_pollute_cache_on_fetch_failure() {
        let cache = GcpTokenCache::new();
        let t0 = Instant::now();

        let err = cache
            .get_or_refresh(t0, || Err(WeatherDataGcsError::AuthFailed))
            .expect_err("must fail");
        assert!(matches!(err, WeatherDataGcsError::AuthFailed));

        let calls = AtomicUsize::new(0);
        let tok = cache
            .get_or_refresh(t0 + Duration::from_secs(1), || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(("tok-ok".into(), Duration::from_secs(300)))
            })
            .expect("subsequent fetch succeeds");
        assert_eq!(tok, "tok-ok");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn token_cache_coalesces_concurrent_refreshes_into_single_fetch() {
        let cache = Arc::new(GcpTokenCache::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(4));
        let t0 = Instant::now();

        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for _ in 0..4 {
                let cache = Arc::clone(&cache);
                let calls = Arc::clone(&calls);
                let barrier = Arc::clone(&barrier);
                handles.push(s.spawn(move || {
                    barrier.wait();
                    cache
                        .get_or_refresh(t0, || {
                            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                            std::thread::sleep(Duration::from_millis(20));
                            Ok((format!("tok-{n}"), Duration::from_secs(600)))
                        })
                        .expect("token")
                }));
            }
            for h in handles {
                assert_eq!(h.join().unwrap(), "tok-1");
            }
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn token_cache_invalidate_if_matches_clears_only_matching_token() {
        let cache = GcpTokenCache::new();
        let t0 = Instant::now();
        let calls = AtomicUsize::new(0);

        let old = cache
            .get_or_refresh(t0, || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(("tok-old".into(), Duration::from_secs(3600)))
            })
            .expect("prime");
        assert_eq!(old, "tok-old");

        let newer = cache
            .get_or_refresh(t0 + Duration::from_secs(3540), || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(("tok-new".into(), Duration::from_secs(3600)))
            })
            .expect("refresh");
        assert_eq!(newer, "tok-new");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        cache.invalidate_if_matches("tok-stale");
        let still_new = cache
            .get_or_refresh(t0 + Duration::from_secs(3601), || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(("tok-fresh".into(), Duration::from_secs(3600)))
            })
            .expect("stale miss must not clear newer cached token");
        assert_eq!(still_new, "tok-new");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        cache.invalidate_if_matches("tok-new");
        let refreshed = cache
            .get_or_refresh(t0 + Duration::from_secs(3602), || {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(("tok-fresh".into(), Duration::from_secs(3600)))
            })
            .expect("matching invalidate must force refresh");
        assert_eq!(refreshed, "tok-fresh");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    struct MockHttpResponse {
        status_line: &'static str,
        body: String,
    }

    fn spawn_mock_http_server<F>(max_requests: usize, handler: F) -> (String, std::thread::JoinHandle<()>)
    where
        F: Fn(&str, Option<&str>) -> MockHttpResponse + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let addr = listener.local_addr().expect("local addr");
        let handle = std::thread::spawn(move || {
            for _ in 0..max_requests {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
                let mut request_line = String::new();
                reader.read_line(&mut request_line).expect("request line");
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                let mut auth_header: Option<String> = None;
                let mut content_length: usize = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).expect("header line");
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((name, val)) = trimmed.split_once(':') {
                        if name.eq_ignore_ascii_case("authorization") {
                            auth_header = Some(val.trim().to_string());
                        } else if name.eq_ignore_ascii_case("content-length") {
                            content_length = val.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if content_length > 0 {
                    let mut discard = vec![0u8; content_length];
                    std::io::Read::read_exact(&mut reader, &mut discard).expect("read body");
                }
                let resp = handler(&path, auth_header.as_deref());
                let raw = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.status_line,
                    resp.body.len(),
                    resp.body
                );
                stream.write_all(raw.as_bytes()).expect("write response");
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn remote_client_caches_metadata_token_across_consecutive_requests() {
        let token_requests = Arc::new(AtomicUsize::new(0));
        let token_requests_srv = Arc::clone(&token_requests);
        let (base_url, handle) = spawn_mock_http_server(3, move |path, auth| {
            if path.starts_with("/token") {
                token_requests_srv.fetch_add(1, Ordering::SeqCst);
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"access_token":"cached-tok","expires_in":3600}"#.into(),
                }
            } else {
                assert_eq!(auth, Some("Bearer cached-tok"));
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"2024-01-01":{}}"#.into(),
                }
            }
        });

        let client = GcsObjectClient::with_test_endpoints(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: None,
            },
            Arc::new(GcpTokenCache::new()),
            base_url.clone(),
            format!("{base_url}/token"),
        );

        let r1 = client.read_object("weather_data/1/2024.json").expect("read 1");
        let r2 = client.read_object("weather_data/1/2024.json").expect("read 2");
        assert!(r1.is_some());
        assert!(r2.is_some());
        assert_eq!(token_requests.load(Ordering::SeqCst), 1);
        handle.join().unwrap();
    }

    #[test]
    fn remote_client_rejects_missing_or_zero_expires_in_without_caching() {
        let token_requests = Arc::new(AtomicUsize::new(0));
        let token_requests_srv = Arc::clone(&token_requests);
        let (base_url, handle) = spawn_mock_http_server(2, move |_path, _auth| {
            let n = token_requests_srv.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"access_token":"bad-tok"}"#.into(),
                }
            } else {
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"access_token":"bad-tok-2","expires_in":0}"#.into(),
                }
            }
        });

        let client = GcsObjectClient::with_test_endpoints(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: None,
            },
            Arc::new(GcpTokenCache::new()),
            base_url.clone(),
            format!("{base_url}/token"),
        );

        let e1 = client
            .read_object("weather_data/1/2024.json")
            .expect_err("missing expires_in must fail closed");
        assert!(matches!(e1, WeatherDataGcsError::AuthFailed));

        let e2 = client
            .read_object("weather_data/1/2024.json")
            .expect_err("zero expires_in must fail closed");
        assert!(matches!(e2, WeatherDataGcsError::AuthFailed));

        assert_eq!(token_requests.load(Ordering::SeqCst), 2);
        handle.join().unwrap();
    }

    #[test]
    fn remote_client_retries_once_on_401_after_invalidating_cached_token() {
        let token_requests = Arc::new(AtomicUsize::new(0));
        let token_requests_srv = Arc::clone(&token_requests);
        let (base_url, handle) = spawn_mock_http_server(4, move |path, auth| {
            if path.starts_with("/token") {
                let n = token_requests_srv.fetch_add(1, Ordering::SeqCst) + 1;
                MockHttpResponse {
                    status_line: "200 OK",
                    body: format!(r#"{{"access_token":"tok-{n}","expires_in":3600}}"#),
                }
            } else if auth == Some("Bearer tok-1") {
                MockHttpResponse {
                    status_line: "401 Unauthorized",
                    body: r#"{"error":"invalid_token"}"#.into(),
                }
            } else {
                assert_eq!(auth, Some("Bearer tok-2"));
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"ok":true}"#.into(),
                }
            }
        });

        let client = GcsObjectClient::with_test_endpoints(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: None,
            },
            Arc::new(GcpTokenCache::new()),
            base_url.clone(),
            format!("{base_url}/token"),
        );

        let body = client
            .read_object("weather_data/1/2024.json")
            .expect("retry after 401 succeeds");
        assert_eq!(body.as_deref(), Some(br#"{"ok":true}"#.as_slice()));
        assert_eq!(token_requests.load(Ordering::SeqCst), 2);
        handle.join().unwrap();
    }

    #[test]
    fn remote_client_fails_closed_when_401_persists_after_single_retry() {
        let token_requests = Arc::new(AtomicUsize::new(0));
        let token_requests_srv = Arc::clone(&token_requests);
        let (base_url, handle) = spawn_mock_http_server(4, move |path, _auth| {
            if path.starts_with("/token") {
                let n = token_requests_srv.fetch_add(1, Ordering::SeqCst) + 1;
                MockHttpResponse {
                    status_line: "200 OK",
                    body: format!(r#"{{"access_token":"tok-{n}","expires_in":3600}}"#),
                }
            } else {
                MockHttpResponse {
                    status_line: "401 Unauthorized",
                    body: r#"{"error":"still_unauthorized"}"#.into(),
                }
            }
        });

        let client = GcsObjectClient::with_test_endpoints(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: None,
            },
            Arc::new(GcpTokenCache::new()),
            base_url.clone(),
            format!("{base_url}/token"),
        );

        let err = client
            .read_object("weather_data/1/2024.json")
            .expect_err("persistent 401 must fail after 1 retry");
        assert!(matches!(
            err,
            WeatherDataGcsError::HttpStatus { status: 401, .. }
        ));
        assert_eq!(token_requests.load(Ordering::SeqCst), 2);
        handle.join().unwrap();
    }

    #[test]
    fn remote_client_list_object_names_follows_next_page_token() {
        let list_requests = Arc::new(AtomicUsize::new(0));
        let list_requests_srv = Arc::clone(&list_requests);
        let (base_url, handle) = spawn_mock_http_server(3, move |path, auth| {
            if path.starts_with("/token") {
                MockHttpResponse {
                    status_line: "200 OK",
                    body: r#"{"access_token":"list-tok","expires_in":3600}"#.into(),
                }
            } else if path.contains("/storage/v1/b/") {
                let page = list_requests_srv.fetch_add(1, Ordering::SeqCst);
                assert_eq!(auth, Some("Bearer list-tok"));
                if page == 0 {
                    assert!(
                        !path.contains("pageToken"),
                        "first list request must not send pageToken"
                    );
                    MockHttpResponse {
                        status_line: "200 OK",
                        body: r#"{"items":[{"name":"weather_data/7/2023.json"}],"nextPageToken":"page2"}"#
                            .into(),
                    }
                } else {
                    assert!(
                        path.contains("pageToken=page2"),
                        "second list request must pass encoded pageToken, got {path}"
                    );
                    MockHttpResponse {
                        status_line: "200 OK",
                        body: r#"{"items":[{"name":"weather_data/7/2024.json"}]}"#.into(),
                    }
                }
            } else {
                panic!("unexpected path: {path}");
            }
        });

        let client = GcsObjectClient::with_test_endpoints(
            WeatherDataGcsConfig {
                bucket: "test-bucket".into(),
                use_http: true,
                local_root: None,
            },
            Arc::new(GcpTokenCache::new()),
            base_url.clone(),
            format!("{base_url}/token"),
        );

        let names = client
            .list_object_names("weather_data/7/")
            .expect("paginated list");
        assert_eq!(
            names,
            vec![
                "weather_data/7/2023.json".to_string(),
                "weather_data/7/2024.json".to_string(),
            ]
        );
        assert_eq!(list_requests.load(Ordering::SeqCst), 2);
        handle.join().unwrap();
    }
}
