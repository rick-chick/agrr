use serde_json::Value;
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

#[derive(Debug, Error)]
pub enum AgrrDaemonError {
    #[error("agrr daemon is not running at {0}")]
    NotRunning(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("daemon command failed: {0}")]
    CommandFailed(String),
}

/// Minimal Unix-socket client matching Ruby `DaemonClient` surface for P6.
pub struct AgrrDaemonClient {
    socket_path: PathBuf,
    /// When set, overrides `AGRR_DAEMON_REQUEST_RETRIES` for this client (tests / injection).
    request_retries_override: Option<u32>,
}

impl AgrrDaemonClient {
    pub fn from_env() -> Self {
        let socket_path = std::env::var("AGRR_SOCKET_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/tmp/agrr.sock"));
        Self {
            socket_path,
            request_retries_override: None,
        }
    }

    pub fn new(socket_path: impl AsRef<Path>) -> Self {
        Self {
            socket_path: socket_path.as_ref().to_path_buf(),
            request_retries_override: None,
        }
    }

    /// Override connect retries for this client only (parallel-safe for unit tests).
    pub fn with_request_retries(mut self, retries: u32) -> Self {
        self.request_retries_override = Some(retries);
        self
    }

    /// True only when the Unix socket accepts a connection (not merely when the path exists).
    ///
    /// Boot starts the daemon without readiness wait; a leftover socket file from a crashed
    /// instance must not be treated as healthy. See `execute_daemon_args` for request-time retries.
    pub fn daemon_running(&self) -> bool {
        socket_accepts_connection(&self.socket_path)
    }

    /// Send daemon request `{"args": [...]}` (Ruby `bin/agrr_client`).
    ///
    /// Retries on connect/`NotRunning` at request time only. Boot intentionally does not wait
    /// for daemon readiness so HTTP can bind in parallel; brief retries here absorb that gap.
    pub fn execute_daemon_args(&self, args: &[String]) -> Result<Value, AgrrDaemonError> {
        let run = || self.execute_daemon_args_sync(args);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(run)
            }
            _ => run(),
        }
    }

    fn execute_daemon_args_sync(&self, args: &[String]) -> Result<Value, AgrrDaemonError> {
        let request_retries = self
            .request_retries_override
            .unwrap_or_else(request_connect_retries);
        const REQUEST_RETRY_MS: u64 = 100;

        let request = serde_json::json!({ "args": args });
        let line = serde_json::to_string(&request).map_err(|e| {
            AgrrDaemonError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        })?;

        let mut last_err = AgrrDaemonError::NotRunning(self.socket_path.display().to_string());
        for attempt in 0..request_retries {
            match self.execute_daemon_args_once(&line) {
                Ok(value) => return Ok(value),
                Err(err) if request_time_recoverable(&err) && attempt + 1 < request_retries => {
                    last_err = err;
                    std::thread::sleep(std::time::Duration::from_millis(REQUEST_RETRY_MS));
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err)
    }

    fn execute_daemon_args_once(&self, line: &str) -> Result<Value, AgrrDaemonError> {
        let response = self.execute_json_command_sync(line)?;
        let value: Value = serde_json::from_str(&response).map_err(|e| {
            AgrrDaemonError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        })?;
        Ok(value)
    }

    fn execute_json_command_sync(&self, line: &str) -> Result<String, AgrrDaemonError> {
        #[cfg(unix)]
        {
            use std::io::{Read, Write};
            use std::os::unix::net::UnixStream as StdUnixStream;

            let mut stream = StdUnixStream::connect(&self.socket_path)
                .map_err(|_| AgrrDaemonError::NotRunning(self.socket_path.display().to_string()))?;
            stream.write_all(line.as_bytes())?;
            stream.write_all(b"\n")?;
            let mut buf = Vec::new();
            stream.read_to_end(&mut buf)?;
            let response = String::from_utf8_lossy(&buf).into_owned();
            if response.trim().is_empty() {
                return Err(AgrrDaemonError::CommandFailed(
                    "empty response from daemon".into(),
                ));
            }
            Ok(response)
        }
        #[cfg(not(unix))]
        {
            let _ = line;
            Err(AgrrDaemonError::NotRunning(
                self.socket_path.display().to_string(),
            ))
        }
    }

    pub async fn execute_json_command(&self, line: &str) -> Result<String, AgrrDaemonError> {
        let mut stream = UnixStream::connect(&self.socket_path)
            .await
            .map_err(|_| AgrrDaemonError::NotRunning(self.socket_path.display().to_string()))?;
        stream.write_all(line.as_bytes()).await?;
        stream.write_all(b"\n").await?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await?;
        let response = String::from_utf8_lossy(&buf).into_owned();
        if response.trim().is_empty() {
            return Err(AgrrDaemonError::CommandFailed(
                "empty response from daemon".into(),
            ));
        }
        Ok(response)
    }
}

fn request_connect_retries() -> u32 {
    std::env::var("AGRR_DAEMON_REQUEST_RETRIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15)
}

fn socket_accepts_connection(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        UnixStream::connect(path).is_ok()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

fn request_time_recoverable(error: &AgrrDaemonError) -> bool {
    match error {
        AgrrDaemonError::NotRunning(_) => true,
        AgrrDaemonError::Io(io_err) => matches!(
            io_err.kind(),
            std::io::ErrorKind::NotFound
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::WouldBlock
                | std::io::ErrorKind::Interrupted
        ),
        AgrrDaemonError::CommandFailed(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_running_without_socket() {
        let client = AgrrDaemonClient::new("/tmp/agrr_test_missing.sock");
        assert!(!client.daemon_running());
    }

    #[test]
    fn not_running_when_socket_path_exists_but_does_not_accept_connections() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr.sock");
        std::fs::write(&path, b"stale socket file").expect("write");
        let client = AgrrDaemonClient::new(&path);
        assert!(!client.daemon_running());
    }

    #[test]
    fn request_connect_retries_from_env() {
        std::env::remove_var("AGRR_DAEMON_REQUEST_RETRIES");
        assert_eq!(request_connect_retries(), 15);

        std::env::set_var("AGRR_DAEMON_REQUEST_RETRIES", "3");
        assert_eq!(request_connect_retries(), 3);
        std::env::set_var("AGRR_DAEMON_REQUEST_RETRIES", "bad");
        assert_eq!(request_connect_retries(), 15);
        std::env::remove_var("AGRR_DAEMON_REQUEST_RETRIES");
    }

    #[test]
    fn request_time_recoverable_matches_not_running_and_connection_errors() {
        assert!(request_time_recoverable(&AgrrDaemonError::NotRunning(
            "/tmp/agrr.sock".into()
        )));
        assert!(request_time_recoverable(&AgrrDaemonError::Io(
            std::io::Error::from(std::io::ErrorKind::ConnectionRefused)
        )));
        assert!(request_time_recoverable(&AgrrDaemonError::Io(
            std::io::Error::from_raw_os_error(11)
        )));
        assert!(request_time_recoverable(&AgrrDaemonError::Io(
            std::io::Error::from(std::io::ErrorKind::Interrupted)
        )));
        assert!(!request_time_recoverable(&AgrrDaemonError::CommandFailed(
            "exit 1".into()
        )));
    }

    #[cfg(unix)]
    fn spawn_counting_unix_server(
        socket_path: PathBuf,
        response: &'static str,
    ) -> (
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    ) {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        use std::time::Duration;

        let listener = UnixListener::bind(&socket_path).expect("bind unix listener");
        listener
            .set_nonblocking(true)
            .expect("set_nonblocking listener");
        let accept_count = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let accept_count_bg = Arc::clone(&accept_count);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        accept_count_bg.fetch_add(1, Ordering::AcqRel);
                        stream.set_nonblocking(false).expect("set blocking stream");
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) > 0 {
                            let mut stream = reader.into_inner();
                            let _ = stream.write_all(response.as_bytes());
                            let _ = stream.flush();
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });

        (accept_count, stop, handle)
    }

    #[test]
    #[cfg(unix)]
    fn execute_daemon_args_retries_not_running_until_socket_accepts() {
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("late_daemon.sock");
        let path_bg = path.clone();

        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(280));
            spawn_counting_unix_server(
                path_bg,
                r#"{"exit_code":0,"stdout":"ok","stderr":""}"#,
            )
        });

        let client = AgrrDaemonClient::new(&path).with_request_retries(8);
        let value = client
            .execute_daemon_args(&["ping".to_string()])
            .expect("daemon must become ready within retry budget");
        assert_eq!(value["exit_code"], 0);

        let (accept_count, stop, handle) = server.join().expect("join delayed server");
        stop.store(true, Ordering::Release);
        handle.join().expect("join server thread");
        assert_eq!(
            1,
            accept_count.load(Ordering::Acquire),
            "successful request must use a single socket accept"
        );
    }

    #[test]
    #[cfg(unix)]
    fn execute_daemon_args_connects_exactly_once_per_request() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr.sock");
        let (accept_count, stop, handle) = spawn_counting_unix_server(
            path.clone(),
            r#"{"exit_code":0,"stdout":"ok","stderr":""}"#,
        );

        let client = AgrrDaemonClient::new(&path).with_request_retries(1);
        let value = client
            .execute_daemon_args(&["ping".to_string()])
            .expect("daemon response");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert_eq!(value["exit_code"], 0);
        assert_eq!(
            1,
            accept_count.load(Ordering::Acquire),
            "expected exactly 1 socket accept per request"
        );
    }

    #[test]
    #[cfg(unix)]
    fn execute_daemon_args_returns_not_running_when_connect_retries_exhausted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("never_bound.sock");
        let client = AgrrDaemonClient::new(&path).with_request_retries(3);
        let started = std::time::Instant::now();
        let err = client
            .execute_daemon_args(&["ping".to_string()])
            .expect_err("missing socket must fail after retries");
        assert!(
            matches!(err, AgrrDaemonError::NotRunning(_)),
            "expected NotRunning after retries, got: {err:?}"
        );
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(200),
            "should sleep between connect retries, got {:?}",
            started.elapsed()
        );
    }

    #[test]
    #[cfg(unix)]
    fn execute_daemon_args_does_not_retry_command_failed_errors() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("empty_response.sock");
        let (accept_count, stop, handle) =
            spawn_counting_unix_server(path.clone(), "");

        let client = AgrrDaemonClient::new(&path).with_request_retries(5);
        let err = client
            .execute_daemon_args(&["ping".to_string()])
            .expect_err("empty daemon body must fail fast");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert!(
            matches!(err, AgrrDaemonError::CommandFailed(_)),
            "expected CommandFailed, got: {err:?}"
        );
        assert_eq!(
            1,
            accept_count.load(Ordering::Acquire),
            "CommandFailed must not trigger connect retries"
        );
    }

    #[test]
    #[cfg(unix)]
    fn execute_daemon_args_maps_stale_socket_to_not_running() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("stale.sock");
        std::fs::write(&path, b"stale socket").expect("write stale file");

        let client = AgrrDaemonClient::new(&path).with_request_retries(1);
        let err = client
            .execute_daemon_args(&["ping".to_string()])
            .expect_err("stale socket must fail");

        assert!(
            matches!(err, AgrrDaemonError::NotRunning(_)),
            "expected NotRunning for stale socket, got: {err:?}"
        );
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn execute_daemon_args_works_inside_current_thread_tokio_runtime() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr_current_thread.sock");
        let (accept_count, stop, handle) = spawn_counting_unix_server(
            path.clone(),
            r#"{"exit_code":0,"stdout":"ok","stderr":""}"#,
        );

        let client = AgrrDaemonClient::new(&path).with_request_retries(1);
        let value = client
            .execute_daemon_args(&["ping".to_string()])
            .expect("daemon response inside current_thread runtime");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert_eq!(value["exit_code"], 0);
        assert_eq!(1, accept_count.load(Ordering::Acquire));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[cfg(unix)]
    async fn execute_daemon_args_works_inside_multi_thread_tokio_runtime() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr_multi_thread.sock");
        let (accept_count, stop, handle) = spawn_counting_unix_server(
            path.clone(),
            r#"{"exit_code":0,"stdout":"ok","stderr":""}"#,
        );

        let client = AgrrDaemonClient::new(&path).with_request_retries(1);
        let value = client
            .execute_daemon_args(&["ping".to_string()])
            .expect("daemon response inside multi_thread runtime");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert_eq!(value["exit_code"], 0);
        assert_eq!(1, accept_count.load(Ordering::Acquire));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[cfg(unix)]
    async fn execute_daemon_args_from_spawn_blocking_does_not_panic() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr_spawn_blocking.sock");
        let (accept_count, stop, handle) = spawn_counting_unix_server(
            path.clone(),
            r#"{"exit_code":0,"stdout":"ok","stderr":""}"#,
        );

        let value = tokio::task::spawn_blocking(move || {
            AgrrDaemonClient::new(&path)
                .with_request_retries(1)
                .execute_daemon_args(&["ping".to_string()])
        })
        .await
        .expect("spawn_blocking join")
        .expect("daemon response from blocking thread");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert_eq!(value["exit_code"], 0);
        assert_eq!(1, accept_count.load(Ordering::Acquire));
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn execute_json_command_connects_exactly_once_and_maps_stale_socket() {
        use std::sync::atomic::Ordering;

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr_async.sock");
        let (accept_count, stop, handle) =
            spawn_counting_unix_server(path.clone(), r#"{"exit_code":0}"#);

        let client = AgrrDaemonClient::new(&path);
        let response = client
            .execute_json_command(r#"{"args":["ping"]}"#)
            .await
            .expect("async daemon response");

        stop.store(true, Ordering::Release);
        handle.join().expect("join server");

        assert_eq!(response, r#"{"exit_code":0}"#);
        assert_eq!(1, accept_count.load(Ordering::Acquire));

        let stale_path = dir.path().join("stale_async.sock");
        std::fs::write(&stale_path, b"stale").expect("write stale");
        let stale_client = AgrrDaemonClient::new(&stale_path);
        let err = stale_client
            .execute_json_command(r#"{"args":["ping"]}"#)
            .await
            .expect_err("stale socket must fail");
        assert!(
            matches!(err, AgrrDaemonError::NotRunning(_)),
            "expected NotRunning, got: {err:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[cfg(unix)]
    async fn execute_daemon_args_does_not_starve_multi_thread_workers() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc,
        };
        use std::time::{Duration, Instant};

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("agrr_slow.sock");
        let listener = UnixListener::bind(&path).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = Arc::new(AtomicBool::new(false));
        let accepted = Arc::new(AtomicUsize::new(0));
        let stop_bg = Arc::clone(&stop);
        let accepted_bg = Arc::clone(&accepted);

        let server = std::thread::spawn(move || {
            let mut conns = Vec::new();
            while !stop_bg.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        accepted_bg.fetch_add(1, Ordering::AcqRel);
                        conns.push(std::thread::spawn(move || {
                            stream.set_nonblocking(false).expect("blocking");
                            let mut reader = BufReader::new(stream);
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) > 0 {
                                std::thread::sleep(Duration::from_millis(250));
                                let mut stream = reader.into_inner();
                                let _ = stream
                                    .write_all(br#"{"exit_code":0,"stdout":"slow","stderr":""}"#);
                            }
                        }));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for c in conns {
                let _ = c.join();
            }
        });

        let p1 = path.clone();
        let p2 = path.clone();
        let handle = tokio::runtime::Handle::current();
        let t1 = tokio::spawn(async move {
            AgrrDaemonClient::new(&p1)
                .with_request_retries(1)
                .execute_daemon_args(&["slow1".into()])
        });
        let t2 = tokio::spawn(async move {
            AgrrDaemonClient::new(&p2)
                .with_request_retries(1)
                .execute_daemon_args(&["slow2".into()])
        });

        let accepted_observer = Arc::clone(&accepted);
        let probe_thread = std::thread::spawn(move || {
            let wait_deadline = Instant::now() + Duration::from_secs(1);
            while accepted_observer.load(Ordering::Acquire) < 2 && Instant::now() < wait_deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(2, accepted_observer.load(Ordering::Acquire));

            let (tx, rx) = std::sync::mpsc::channel();
            let probe_start = Instant::now();
            handle.spawn(async move {
                let _ = tx.send(probe_start.elapsed());
            });
            rx.recv_timeout(Duration::from_secs(2))
                .expect("probe task should complete")
        });

        let r1 = t1.await.expect("t1 join").expect("t1 ok");
        let r2 = t2.await.expect("t2 join").expect("t2 ok");
        let probe_elapsed = probe_thread.join().expect("probe thread join");
        stop.store(true, Ordering::Release);
        server.join().expect("server join");

        assert_eq!(0, r1["exit_code"]);
        assert_eq!(0, r2["exit_code"]);
        assert!(
            probe_elapsed < Duration::from_millis(120),
            "multi_thread workers were starved by daemon calls: probe took {probe_elapsed:?}"
        );
    }
}
