//! Shared SQLite access: busy timeout (Rails `SQLITE_BUSY_TIMEOUT_MS`) and write serialization.

mod scope;

use rusqlite::Connection;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const DEFAULT_BUSY_TIMEOUT_MS: u64 = 20_000;
pub const DEFAULT_READ_POOL_SIZE: usize = 8;
pub const DEFAULT_CACHE_SIZE_KIB: i64 = -16_000;
pub const DEFAULT_MMAP_SIZE_BYTES: i64 = 134_217_728;

/// Pool sizing and per-connection PRAGMA values (tests may override via [`SqlitePool::with_config`]).
#[derive(Clone, Debug)]
pub struct SqlitePoolConfig {
    pub busy_timeout_ms: u64,
    pub read_pool_size: usize,
    pub cache_size_kib: i64,
    pub mmap_size_bytes: i64,
}

impl Default for SqlitePoolConfig {
    fn default() -> Self {
        Self {
            busy_timeout_ms: DEFAULT_BUSY_TIMEOUT_MS,
            read_pool_size: DEFAULT_READ_POOL_SIZE,
            cache_size_kib: DEFAULT_CACHE_SIZE_KIB,
            mmap_size_bytes: DEFAULT_MMAP_SIZE_BYTES,
        }
    }
}

struct ReadPoolState {
    idle: Vec<Connection>,
    created: usize,
}

struct SqlitePoolInner {
    database_path: String,
    config: SqlitePoolConfig,
    write_serial: Mutex<()>,
    write_conn: Mutex<Option<Connection>>,
    read_pool: Mutex<ReadPoolState>,
    read_available: Condvar,
    open_count: AtomicUsize,
}

/// Thread-safe SQLite pool with a single write mutex (Litestream single-writer compatible).
#[derive(Clone)]
pub struct SqlitePool {
    inner: Arc<SqlitePoolInner>,
}

impl SqlitePool {
    pub fn new(database_path: impl Into<String>) -> Self {
        let ms = std::env::var("SQLITE_BUSY_TIMEOUT_MS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(DEFAULT_BUSY_TIMEOUT_MS);
        let mut config = SqlitePoolConfig::default();
        config.busy_timeout_ms = ms;
        Self::with_config(database_path, config)
    }

    pub fn with_config(database_path: impl Into<String>, mut config: SqlitePoolConfig) -> Self {
        if config.read_pool_size == 0 {
            config.read_pool_size = 1;
        }
        Self {
            inner: Arc::new(SqlitePoolInner {
                database_path: database_path.into(),
                config,
                write_serial: Mutex::new(()),
                write_conn: Mutex::new(None),
                read_pool: Mutex::new(ReadPoolState {
                    idle: Vec::new(),
                    created: 0,
                }),
                read_available: Condvar::new(),
                open_count: AtomicUsize::new(0),
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn open_count(&self) -> usize {
        self.inner.open_count.load(Ordering::SeqCst)
    }

    fn pool_id(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }

    pub fn from_env() -> Self {
        Self::new(
            std::env::var("AGRR_SQLITE_PATH")
                .unwrap_or_else(|_| "storage/development.sqlite3".into()),
        )
    }

    pub fn database_path(&self) -> &str {
        &self.inner.database_path
    }

    pub fn with_read<F, T>(&self, f: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        let pool_id = self.pool_id();
        if scope::is_active_for(pool_id) {
            return scope::with_borrow(pool_id, f);
        }
        if scope::is_write_callback_active_for(pool_id) {
            return scope::with_nested_write(pool_id, f);
        }
        if Self::is_memory_path(&self.inner.database_path) {
            return self.with_write(f);
        }
        let guard = self.acquire_read_connection()?;
        f(guard.connection())
    }

    pub fn with_write<F, T>(&self, f: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        let pool_id = self.pool_id();
        if scope::is_active_for(pool_id) {
            return scope::with_borrow(pool_id, f);
        }
        if scope::is_write_callback_active_for(pool_id) {
            return scope::with_nested_write(pool_id, f);
        }
        let write_serial = self
            .inner
            .write_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let conn = {
            let mut slot_guard = self
                .inner
                .write_conn
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            self.ensure_write_connection(&mut *slot_guard)?;
            slot_guard.take().unwrap()
        };
        let active = ActiveWriteCall {
            _write_serial: write_serial,
            inner: Arc::clone(&self.inner),
            conn: Some(conn),
        };
        let _callback = WriteCallbackGuard::new(pool_id, active.connection());
        f(active.connection())
    }

    /// Serialize writes and wrap `f` in `BEGIN IMMEDIATE` / `COMMIT` (or `ROLLBACK` on error).
    pub fn with_write_transaction<F, T>(&self, f: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        let pool_id = self.pool_id();
        if scope::is_active_for(pool_id) {
            return scope::with_borrow(pool_id, f);
        }
        if scope::is_write_callback_active_for(pool_id) {
            return scope::with_nested_write_transaction(pool_id, f);
        }
        let _write_serial = self
            .inner
            .write_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut slot_guard = self
            .inner
            .write_conn
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.ensure_write_connection(&mut *slot_guard)?;
        let conn = slot_guard.take().unwrap();
        if let Err(e) = conn.execute_batch("BEGIN IMMEDIATE") {
            if conn.is_autocommit() {
                *slot_guard = Some(conn);
            }
            return Err(e);
        }
        drop(slot_guard);
        scope::enter(pool_id, conn);
        let txn_guard = ActiveWriteTransaction {
            inner: Arc::clone(&self.inner),
            pool_id,
            completed: false,
        };
        let result = scope::with_borrow(pool_id, f);
        match result {
            Ok(value) => {
                txn_guard.finish_success()?;
                Ok(value)
            }
            Err(err) => {
                drop(txn_guard);
                Err(err)
            }
        }
    }

    /// Connection-scoped SQL transaction for gateway `within_transaction` blocks that call
    /// other gateway methods on the same pool (no `&Connection` parameter required).
    pub fn with_write_transaction_scoped<T, F>(
        &self,
        f: F,
    ) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce() -> Result<T, Box<dyn std::error::Error + Send + Sync>>,
    {
        let pool_id = self.pool_id();
        if scope::is_active_for(pool_id) {
            return f();
        }
        if scope::is_write_callback_active_for(pool_id) {
            return scope::with_nested_write_transaction_scoped(pool_id, f);
        }
        let _write_serial = self
            .inner
            .write_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut slot_guard = self
            .inner
            .write_conn
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.ensure_write_connection(&mut *slot_guard)
            .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
        let conn = slot_guard.take().unwrap();
        if let Err(e) = conn.execute_batch("BEGIN IMMEDIATE") {
            if conn.is_autocommit() {
                *slot_guard = Some(conn);
            }
            return Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>);
        }
        drop(slot_guard);
        scope::enter(pool_id, conn);
        let txn_guard = ActiveWriteTransaction {
            inner: Arc::clone(&self.inner),
            pool_id,
            completed: false,
        };
        let result = f();
        match result {
            Ok(value) => {
                txn_guard
                    .finish_success()
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
                Ok(value)
            }
            Err(err) => {
                drop(txn_guard);
                Err(err)
            }
        }
    }

    /// Run `f` inside a single SQL transaction. Nested calls reuse the active transaction.
    pub fn with_transaction_scope<F, T>(
        &self,
        f: F,
    ) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce() -> Result<T, Box<dyn std::error::Error + Send + Sync>>,
    {
        self.with_write_transaction_scoped(f)
    }

    fn is_memory_path(path: &str) -> bool {
        path == ":memory:" || path.starts_with("file::memory:")
    }

    fn open_connection(&self, write: bool) -> rusqlite::Result<Connection> {
        let conn = Connection::open(self.inner.database_path.as_str())?;
        self.inner.open_count.fetch_add(1, Ordering::SeqCst);
        self.apply_connection_pragmas(&conn, write)?;
        Ok(conn)
    }

    fn apply_connection_pragmas(&self, conn: &Connection, write: bool) -> rusqlite::Result<()> {
        apply_connection_pragmas_to(
            &self.inner.database_path,
            &self.inner.config,
            conn,
            write,
        )
    }

    fn ensure_write_connection(
        &self,
        slot: &mut Option<Connection>,
    ) -> rusqlite::Result<()> {
        if slot.is_none() {
            *slot = Some(self.open_connection(true)?);
        }
        Ok(())
    }

    fn return_write_connection(inner: &SqlitePoolInner, conn: Connection) {
        if !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
        }
        let mut slot = inner
            .write_conn
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if conn.is_autocommit() {
            *slot = Some(conn);
        } else {
            *slot = None;
        }
    }

    fn acquire_read_connection(&self) -> rusqlite::Result<ReadConnGuard> {
        let inner = Arc::clone(&self.inner);
        loop {
            let mut pool = inner
                .read_pool
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(conn) = pool.idle.pop() {
                drop(pool);
                return Ok(ReadConnGuard {
                    inner: Arc::clone(&inner),
                    conn: Some(conn),
                });
            }
            if pool.created < inner.config.read_pool_size {
                pool.created += 1;
                drop(pool);
                match Connection::open(inner.database_path.as_str()) {
                    Ok(conn) => {
                        inner.open_count.fetch_add(1, Ordering::SeqCst);
                        if let Err(e) = apply_connection_pragmas_to(
                            &inner.database_path,
                            &inner.config,
                            &conn,
                            false,
                        ) {
                            let mut pool = inner
                                .read_pool
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            pool.created -= 1;
                            inner.read_available.notify_one();
                            return Err(e);
                        }
                        return Ok(ReadConnGuard {
                            inner,
                            conn: Some(conn),
                        });
                    }
                    Err(e) => {
                        let mut pool = inner
                            .read_pool
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        pool.created -= 1;
                        inner.read_available.notify_one();
                        return Err(e);
                    }
                }
            }
            pool = inner
                .read_available
                .wait(pool)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Map `with_read` to boxed errors; `QueryReturnedNoRows` becomes `RecordNotFoundError`.
    pub fn with_read_box<T, F>(&self, f: F) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        match self.with_read(f) {
            Ok(v) => Ok(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(Box::new(agrr_domain::shared::exceptions::RecordNotFoundError)
                    as Box<dyn std::error::Error + Send + Sync>)
            }
            Err(e) => Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>),
        }
    }

    /// Map `with_write` to boxed errors; `QueryReturnedNoRows` becomes `RecordNotFoundError`.
    pub fn with_write_box<T, F>(&self, f: F) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        match self.with_write(f) {
            Ok(v) => Ok(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(Box::new(agrr_domain::shared::exceptions::RecordNotFoundError)
                    as Box<dyn std::error::Error + Send + Sync>)
            }
            Err(e) => Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>),
        }
    }

    /// Map `with_write_transaction` to boxed errors; `QueryReturnedNoRows` becomes `RecordNotFoundError`.
    pub fn with_write_transaction_box<T, F>(
        &self,
        f: F,
    ) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
    where
        F: FnOnce(&Connection) -> rusqlite::Result<T>,
    {
        match self.with_write_transaction(f) {
            Ok(v) => Ok(v),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(Box::new(agrr_domain::shared::exceptions::RecordNotFoundError)
                    as Box<dyn std::error::Error + Send + Sync>)
            }
            Err(e) => Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>),
        }
    }
}

struct WriteCallbackGuard {
    pool_id: usize,
}

impl Drop for WriteCallbackGuard {
    fn drop(&mut self) {
        scope::pop_nested_write(self.pool_id);
    }
}

impl WriteCallbackGuard {
    fn new(pool_id: usize, conn: &Connection) -> Self {
        scope::push_nested_write(pool_id, conn as *const Connection);
        Self { pool_id }
    }
}

struct ActiveWriteCall<'a> {
    _write_serial: std::sync::MutexGuard<'a, ()>,
    inner: Arc<SqlitePoolInner>,
    conn: Option<Connection>,
}

impl ActiveWriteCall<'_> {
    fn connection(&self) -> &Connection {
        self.conn.as_ref().expect("write connection missing")
    }
}

impl Drop for ActiveWriteCall<'_> {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        SqlitePool::return_write_connection(&self.inner, conn);
    }
}

struct ReadConnGuard {
    inner: Arc<SqlitePoolInner>,
    conn: Option<Connection>,
}

impl ReadConnGuard {
    fn connection(&self) -> &Connection {
        self.conn.as_ref().expect("read connection missing")
    }
}

impl Drop for ReadConnGuard {
    fn drop(&mut self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        if !conn.is_autocommit() {
            if conn.execute_batch("ROLLBACK").is_err() || !conn.is_autocommit() {
                let mut pool = self
                    .inner
                    .read_pool
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                pool.created = pool.created.saturating_sub(1);
                self.inner.read_available.notify_one();
                return;
            }
        }
        let mut pool = self
            .inner
            .read_pool
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pool.idle.push(conn);
        self.inner.read_available.notify_one();
    }
}

struct ActiveWriteTransaction {
    inner: Arc<SqlitePoolInner>,
    pool_id: usize,
    completed: bool,
}

impl ActiveWriteTransaction {
    fn finish_success(mut self) -> rusqlite::Result<()> {
        self.completed = true;
        let conn = scope::take(self.pool_id);
        if let Err(e) = conn.execute_batch("COMMIT") {
            let _ = conn.execute_batch("ROLLBACK");
            SqlitePool::return_write_connection(&self.inner, conn);
            return Err(e);
        }
        if !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
        }
        SqlitePool::return_write_connection(&self.inner, conn);
        Ok(())
    }
}

impl Drop for ActiveWriteTransaction {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let Some(conn) = scope::take_if_active_for(self.pool_id) else {
            return;
        };
        if !conn.is_autocommit() {
            let _ = conn.execute_batch("ROLLBACK");
        }
        SqlitePool::return_write_connection(&self.inner, conn);
    }
}

fn apply_connection_pragmas_to(
    database_path: &str,
    config: &SqlitePoolConfig,
    conn: &Connection,
    write: bool,
) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_millis(config.busy_timeout_ms))?;
    let is_memory = SqlitePool::is_memory_path(database_path);
    if !is_memory && write {
        conn.execute_batch("PRAGMA journal_mode = WAL;")?;
    }
    let cache = config.cache_size_kib;
    conn.execute_batch(&format!(
        "PRAGMA synchronous = NORMAL; PRAGMA temp_store = MEMORY; PRAGMA cache_size = {cache};"
    ))?;
    if !is_memory {
        let mmap = config.mmap_size_bytes;
        conn.execute_batch(&format!("PRAGMA mmap_size = {mmap};"))?;
    }
    if !write && !is_memory {
        conn.execute_batch("PRAGMA query_only = ON;")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn with_write_serializes_access() {
        let dir = std::env::temp_dir().join(format!("agrr_sqlite_pool_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")?;
            Ok(())
        })
        .unwrap();
        pool.with_read(|conn| {
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
        pool.with_write(|conn| {
            conn.execute("INSERT INTO t DEFAULT VALUES", params![])?;
            Ok(())
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_write_transaction_allows_nested_with_write_on_same_connection() {
        let dir = std::env::temp_dir().join(format!(
            "agrr_sqlite_pool_nested_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        pool.with_write_transaction(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('outer')", [])?;
            pool.with_write(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('inner')", [])?;
                Ok(())
            })?;
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_write_transaction_rolls_back_on_error() {
        let dir = std::env::temp_dir().join(format!(
            "agrr_sqlite_pool_txn_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            conn.execute("INSERT INTO t (name) VALUES ('seed')", [])?;
            Ok(())
        })
        .unwrap();

        let result = pool.with_write_transaction(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('committed')", [])?;
            conn.execute("INSERT INTO t (name) VALUES (NULL)", [])?;
            Ok::<(), rusqlite::Error>(())
        });
        assert!(result.is_err());

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_write_transaction_scoped_rolls_back_nested_with_write() {
        let dir = std::env::temp_dir().join(format!(
            "agrr_sqlite_pool_scoped_txn_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        let result = pool.with_write_transaction_scoped(|| {
            pool.with_write_box(|conn| {
                conn.execute("INSERT INTO t (name) VALUES ('step1')", [])?;
                Ok(())
            })?;
            pool.with_write_box(|conn| {
                conn.execute("INSERT INTO t (name) VALUES (NULL)", [])?;
                Ok(())
            })?;
            Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
        });
        assert!(result.is_err());

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn pragma_int(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn pragma_string(conn: &Connection, name: &str) -> String {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn assert_common_pragmas(conn: &Connection, busy_timeout_ms: u64) {
        assert_eq!(pragma_int(conn, "synchronous"), 1);
        assert_eq!(pragma_int(conn, "temp_store"), 2);
        assert_eq!(pragma_int(conn, "busy_timeout"), busy_timeout_ms as i64);
        assert_eq!(pragma_int(conn, "cache_size"), DEFAULT_CACHE_SIZE_KIB);
        assert_eq!(pragma_int(conn, "mmap_size"), DEFAULT_MMAP_SIZE_BYTES);
    }

    #[test]
    fn pool_connection_applies_pragmas() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pragmas.sqlite3");
        let busy = 12_345u64;
        let config = SqlitePoolConfig {
            busy_timeout_ms: busy,
            ..SqlitePoolConfig::default()
        };
        let pool = SqlitePool::with_config(path.to_str().unwrap(), config);

        pool.with_write(|conn| {
            assert_common_pragmas(conn, busy);
            assert_eq!(pragma_int(conn, "query_only"), 0);
            assert_eq!(pragma_string(conn, "journal_mode").to_lowercase(), "wal");
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")?;
            Ok(())
        })
        .unwrap();

        pool.with_read(|conn| {
            assert_common_pragmas(conn, busy);
            assert_eq!(pragma_int(conn, "query_only"), 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn with_read_and_with_write_reuse_connections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reuse.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")?;
            Ok(())
        })
        .unwrap();

        for _ in 0..5 {
            pool.with_write(|conn| {
                conn.execute("INSERT INTO t DEFAULT VALUES", params![])?;
                Ok(())
            })
            .unwrap();
        }
        for _ in 0..5 {
            let _: i64 = pool
                .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
                .unwrap();
        }
        assert_eq!(pool.open_count(), 2);
    }

    #[test]
    fn with_read_rejects_write_outside_transaction_scope() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("query_only.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        let insert_err = pool.with_read(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('x')", params![])?;
            Ok(())
        });
        assert!(insert_err.is_err());

        pool.with_write_transaction(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('scoped')", params![])?;
            pool.with_read(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('nested')", params![])?;
                Ok(())
            })?;
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn with_write_transaction_recovers_after_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panic_txn.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.with_write_transaction(|conn| {
                conn.execute("INSERT INTO t (name) VALUES ('lost')", params![])?;
                panic!("abort txn");
                #[allow(unreachable_code)]
                Ok::<(), rusqlite::Error>(())
            })
            .ok();
        }));

        pool.with_write(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('after')", params![])?;
            Ok(())
        })
        .unwrap();
        pool.with_read(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
            assert_eq!(count, 1);
            Ok(())
        })
        .unwrap();
        pool.with_write_transaction(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('txn')", params![])?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn with_write_transaction_scoped_recovers_after_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panic_scoped.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|conn| {
                    conn.execute("INSERT INTO t (name) VALUES ('lost')", params![])?;
                    Ok(())
                })?;
                panic!("abort scoped txn");
                #[allow(unreachable_code)]
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })
            .ok();
        }));

        pool.with_write(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('after')", params![])?;
            Ok(())
        })
        .unwrap();
        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn with_write_rolls_back_dangling_manual_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dangling.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        let err: rusqlite::Result<()> = pool.with_write(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute("INSERT INTO t (name) VALUES ('dangling')", params![])?;
            Err(rusqlite::Error::ExecuteReturnedResults)
        });
        assert!(err.is_err());

        pool.with_write_transaction(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('committed')", params![])?;
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn concurrent_reads_and_writes_complete_without_busy_errors() {
        use std::sync::Barrier;
        use std::thread;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concurrent.sqlite3");
        let config = SqlitePoolConfig {
            read_pool_size: 4,
            ..SqlitePoolConfig::default()
        };
        let pool = Arc::new(SqlitePool::with_config(path.to_str().unwrap(), config));
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE t (id INTEGER PRIMARY KEY AUTOINCREMENT, tag TEXT NOT NULL)",
            )?;
            Ok(())
        })
        .unwrap();

        let read_threads = 8;
        let write_threads = 4;
        let iterations = 20;
        let start_barrier = Arc::new(Barrier::new(read_threads + write_threads));
        let mut handles = Vec::new();

        for _ in 0..read_threads {
            let pool = Arc::clone(&pool);
            let barrier = Arc::clone(&start_barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                for _ in 0..iterations {
                    pool.with_read(|conn| {
                        let _: i64 =
                            conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
                        Ok(())
                    })
                    .expect("read failed");
                }
            }));
        }

        for i in 0..write_threads {
            let pool = Arc::clone(&pool);
            let barrier = Arc::clone(&start_barrier);
            let use_txn = i % 2 == 0;
            handles.push(thread::spawn(move || {
                barrier.wait();
                for j in 0..iterations {
                    let tag = format!("w{i}-{j}");
                    if use_txn {
                        pool.with_write_transaction(|conn| {
                            conn.execute("INSERT INTO t (tag) VALUES (?1)", params![tag])?;
                            Ok(())
                        })
                        .expect("write txn failed");
                    } else {
                        pool.with_write(|conn| {
                            conn.execute("INSERT INTO t (tag) VALUES (?1)", params![tag])?;
                            Ok(())
                        })
                        .expect("write failed");
                    }
                }
            }));
        }

        for h in handles {
            h.join().expect("thread panicked");
        }

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, (write_threads * iterations) as i64);
        assert!(pool.open_count() <= 5);
    }

    #[test]
    fn transaction_scope_does_not_leak_across_distinct_pools() {
        let dir = tempfile::tempdir().unwrap();
        let path_a = dir.path().join("a.sqlite3");
        let path_b = dir.path().join("b.sqlite3");
        let pool_a = SqlitePool::new(path_a.to_str().unwrap());
        let pool_b = SqlitePool::new(path_b.to_str().unwrap());
        pool_a
            .with_write(|conn| {
                conn.execute_batch("CREATE TABLE ta (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
                Ok(())
            })
            .unwrap();
        pool_b
            .with_write(|conn| {
                conn.execute_batch("CREATE TABLE tb (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
                Ok(())
            })
            .unwrap();

        pool_a
            .with_write_transaction(|conn_a| {
                conn_a.execute("INSERT INTO ta (name) VALUES ('from_a')", [])?;
                let count_b: i64 = pool_b
                    .with_read(|conn_b| conn_b.query_row("SELECT COUNT(*) FROM tb", [], |row| row.get(0)))?;
                assert_eq!(count_b, 0);
                pool_b.with_write(|conn_b| conn_b.execute("INSERT INTO tb (name) VALUES ('from_b')", []))?;
                Ok(())
            })
            .unwrap();

        let count_a: i64 = pool_a
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM ta", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count_a, 1);
        let count_b: i64 = pool_b
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM tb", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count_b, 1);
    }

    #[test]
    fn with_write_allows_nested_with_write_transaction_without_deadlock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested_txn.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('outer')", [])?;
            pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('inner')", [])?;
                Ok(())
            })?;
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 2);

        pool.with_write(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('outer2')", [])?;
            let err: rusqlite::Result<()> = pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('inner2')", [])?;
                Err(rusqlite::Error::ExecuteReturnedResults)
            });
            assert!(err.is_err());
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 3);
    }

    #[test]
    fn with_write_recovers_and_reuses_connection_after_panic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panic_write.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();
        pool.with_read(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
        let open_before = pool.open_count();

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.with_write(|conn| {
                conn.execute_batch("BEGIN IMMEDIATE")?;
                conn.execute("INSERT INTO t (name) VALUES ('lost')", [])?;
                panic!("boom");
                #[allow(unreachable_code)]
                Ok::<(), rusqlite::Error>(())
            })
            .ok();
        }));

        pool.with_write(|conn| {
            conn.execute("INSERT INTO t (name) VALUES ('after')", [])?;
            Ok(())
        })
        .unwrap();
        pool.with_read(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
            assert_eq!(count, 1);
            Ok(())
        })
        .unwrap();
        assert_eq!(pool.open_count(), open_before);
    }

    #[test]
    fn nested_distinct_pools_preserve_outer_write_and_transaction_scopes() {
        let dir = tempfile::tempdir().unwrap();
        let path_a = dir.path().join("nested_a.sqlite3");
        let path_b = dir.path().join("nested_b.sqlite3");
        let pool_a = SqlitePool::new(path_a.to_str().unwrap());
        let pool_b = SqlitePool::new(path_b.to_str().unwrap());
        pool_a
            .with_write(|conn| {
                conn.execute_batch("CREATE TABLE ta (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
                Ok(())
            })
            .unwrap();
        pool_b
            .with_write(|conn| {
                conn.execute_batch("CREATE TABLE tb (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
                Ok(())
            })
            .unwrap();

        pool_a
            .with_write(|conn_a| {
                conn_a.execute("INSERT INTO ta (name) VALUES ('outer_write')", [])?;
                pool_b.with_write(|conn_b| {
                    conn_b.execute("INSERT INTO tb (name) VALUES ('from_nested_write')", [])?;
                    Ok(())
                })?;
                pool_b.with_write_transaction(|conn_b| {
                    conn_b.execute("INSERT INTO tb (name) VALUES ('from_nested_txn')", [])?;
                    Ok(())
                })?;
                Ok(())
            })
            .unwrap();

        let count_b_mid: i64 = pool_b
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM tb", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count_b_mid, 2);

        pool_a
            .with_write_transaction_scoped(|| {
                pool_a.with_write_box(|conn| {
                    conn.execute("INSERT INTO ta (name) VALUES ('scoped_after_nested')", [])?;
                    Ok(())
                })?;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })
            .unwrap();

        pool_a
            .with_write(|conn| {
                conn.execute("INSERT INTO ta (name) VALUES ('write_after_nested')", [])?;
                Ok(())
            })
            .unwrap();

        let count_a: i64 = pool_a
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM ta", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count_a, 3);
        let count_b: i64 = pool_b
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM tb", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count_b, 2);
    }

    #[test]
    fn with_write_nested_transaction_allows_with_read_to_see_uncommitted_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested_read.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|_| {
            let scoped = pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|conn| {
                    conn.execute("INSERT INTO t (name) VALUES ('scoped')", [])?;
                    Ok(())
                })?;
                let c: i64 = pool
                    .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
                assert_eq!(c, 1);
                Err::<(), Box<dyn std::error::Error + Send + Sync>>(Box::new(
                    rusqlite::Error::ExecuteReturnedResults,
                ))
            });
            assert!(scoped.is_err());
            let c: i64 = pool
                .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
            assert_eq!(c, 0);
            Ok(())
        })
        .unwrap();

        pool.with_write(|_| {
            let txn: rusqlite::Result<()> = pool.with_write_transaction(|conn| {
                conn.execute("INSERT INTO t (name) VALUES ('txn')", [])?;
                let c: i64 = pool
                    .with_read(|inner| inner.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
                assert_eq!(c, 1);
                Err(rusqlite::Error::ExecuteReturnedResults)
            });
            assert!(txn.is_err());
            let c: i64 = pool
                .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
            assert_eq!(c, 0);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn nested_transaction_rolls_back_when_commit_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fk_nested.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                 CREATE TABLE child (
                   id INTEGER PRIMARY KEY,
                   parent_id INTEGER REFERENCES parent(id)
                     DEFERRABLE INITIALLY DEFERRED
                 );",
            )?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;

            let err = pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO child (parent_id) VALUES (999)", [])?;
                Ok(())
            });
            assert!(err.is_err());

            assert!(
                conn.is_autocommit(),
                "failed nested COMMIT must leave connection rolled back"
            );

            pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO parent (id) VALUES (1)", [])?;
                inner.execute("INSERT INTO child (parent_id) VALUES (1)", [])?;
                Ok(())
            })?;
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn top_level_write_transaction_rolls_back_when_commit_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fk_top.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                 CREATE TABLE child (
                   id INTEGER PRIMARY KEY,
                   parent_id INTEGER REFERENCES parent(id)
                     DEFERRABLE INITIALLY DEFERRED
                 );",
            )?;
            Ok(())
        })
        .unwrap();

        let err = pool.with_write_transaction(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            conn.execute("INSERT INTO child (parent_id) VALUES (999)", [])?;
            Ok(())
        });
        assert!(
            err.is_err(),
            "deferred FK violation must fail COMMIT in finish_success"
        );

        pool.with_write_transaction(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            conn.execute("INSERT INTO parent (id) VALUES (1)", [])?;
            conn.execute("INSERT INTO child (parent_id) VALUES (1)", [])?;
            Ok(())
        })
        .expect("write pool must stay usable after failed COMMIT");

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    /// Gateway `within_transaction` uses `with_write_transaction_scoped` (#1467).
    #[test]
    fn top_level_write_transaction_scoped_rolls_back_when_commit_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fk_scoped_top.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                 CREATE TABLE child (
                   id INTEGER PRIMARY KEY,
                   parent_id INTEGER REFERENCES parent(id)
                     DEFERRABLE INITIALLY DEFERRED
                 );",
            )?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|conn| conn.execute_batch("PRAGMA foreign_keys = ON;"))
            .unwrap();

        let err = pool.with_write_transaction_scoped(|| {
            pool.with_write_box(|inner| {
                inner.execute("INSERT INTO child (parent_id) VALUES (999)", [])?;
                Ok(())
            })
        });
        assert!(
            err.is_err(),
            "deferred FK violation must fail COMMIT in scoped finish_success"
        );

        pool.with_write_transaction_scoped(|| {
            pool.with_write_box(|inner| {
                inner.execute("INSERT INTO parent (id) VALUES (1)", [])?;
                inner.execute("INSERT INTO child (parent_id) VALUES (1)", [])?;
                Ok(())
            })
        })
        .expect("write pool must stay usable after failed scoped COMMIT");

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    /// When an outer `with_write_transaction` is active, `with_write_transaction_scoped` runs
    /// inline (`scope::is_active_for`). Deferred FK violations must still fail the outer COMMIT
    /// in `finish_success` and leave the pool usable (#1467 gateway `within_transaction`).
    #[test]
    fn active_transaction_scoped_gateway_rolls_back_on_deferred_fk_commit_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fk_scoped_active.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                 CREATE TABLE child (
                   id INTEGER PRIMARY KEY,
                   parent_id INTEGER REFERENCES parent(id)
                     DEFERRABLE INITIALLY DEFERRED
                 );",
            )?;
            Ok(())
        })
        .unwrap();

        let err = pool.with_write_transaction(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|inner| {
                    inner.execute("INSERT INTO child (parent_id) VALUES (999)", [])?;
                    Ok(())
                })
            })
            .expect("scoped gateway insert should succeed; FK fails at outer COMMIT");
            Ok(())
        });
        assert!(
            err.is_err(),
            "deferred FK violation must fail outer COMMIT after inline scoped gateway work"
        );

        pool.with_write_transaction(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            conn.execute("INSERT INTO parent (id) VALUES (1)", [])?;
            conn.execute("INSERT INTO child (parent_id) VALUES (1)", [])?;
            Ok(())
        })
        .expect("write pool must stay usable after failed outer COMMIT");

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    /// Outer `with_write` + inner `with_write_transaction_scoped` routes through
    /// `scope::with_nested_write_transaction_scoped` (#1467).
    #[test]
    fn nested_write_transaction_scoped_rolls_back_when_commit_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fk_scoped_nested.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                 CREATE TABLE child (
                   id INTEGER PRIMARY KEY,
                   parent_id INTEGER REFERENCES parent(id)
                     DEFERRABLE INITIALLY DEFERRED
                 );",
            )?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|conn| {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;

            let err = pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|inner| {
                    inner.execute("INSERT INTO child (parent_id) VALUES (999)", [])?;
                    Ok(())
                })
            });
            assert!(
                err.is_err(),
                "deferred FK violation must fail COMMIT in nested scoped finish_success"
            );

            assert!(
                conn.is_autocommit(),
                "failed nested scoped COMMIT must leave outer write connection usable"
            );

            pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|inner| {
                    inner.execute("INSERT INTO parent (id) VALUES (1)", [])?;
                    inner.execute("INSERT INTO child (parent_id) VALUES (1)", [])?;
                    Ok(())
                })
            })
            .expect("nested scoped COMMIT must succeed after prior failure");

            Ok(())
        })
        .expect("outer with_write must stay usable after failed nested scoped COMMIT");

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 1);
    }

    /// When `scope::is_active_for`, scoped gateway work runs inline. A returned error must
    /// abort the outer SQL transaction, not leave partial rows committed (#1467).
    #[test]
    fn active_transaction_inline_scoped_gateway_error_rolls_back_outer_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scoped_active_err.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            conn.execute("INSERT INTO t (name) VALUES ('seed')", [])?;
            Ok(())
        })
        .unwrap();

        let err = pool.with_write_transaction(|_conn| {
            pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|inner| {
                    inner.execute("INSERT INTO t (name) VALUES ('partial')", [])?;
                    Ok(())
                })?;
                Err::<(), Box<dyn std::error::Error + Send + Sync>>(Box::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "gateway failed"),
                ))
            })
            .map_err(|_| rusqlite::Error::ExecuteReturnedResults)?;
            Ok(())
        });
        assert!(
            err.is_err(),
            "inline scoped gateway failure must fail outer with_write_transaction"
        );

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(
            count, 1,
            "outer transaction must roll back rows written before scoped gateway error"
        );
    }

    /// When `scope::is_active_for`, nested `with_write_transaction` runs via `with_borrow`
    /// (no nested BEGIN). A returned error must abort the outer SQL transaction (#1467).
    #[test]
    fn active_transaction_inline_write_transaction_error_rolls_back_outer_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inline_txn_err.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            conn.execute("INSERT INTO t (name) VALUES ('seed')", [])?;
            Ok(())
        })
        .unwrap();

        let err = pool.with_write_transaction(|conn| -> rusqlite::Result<()> {
            conn.execute("INSERT INTO t (name) VALUES ('before')", [])?;
            pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('partial')", [])?;
                Err(rusqlite::Error::ExecuteReturnedResults)
            })
        });
        assert!(
            err.is_err(),
            "inline nested with_write_transaction failure must fail outer with_write_transaction"
        );

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(
            count, 1,
            "outer transaction must roll back all rows when inline nested txn returns Err"
        );
    }

    /// Inline nested `with_write_transaction` must not COMMIT independently when it returns Ok;
    /// outer failure must still roll back nested inserts (#1467 `is_active_for` → `with_borrow`).
    #[test]
    fn active_transaction_inline_nested_write_transaction_ok_still_rolls_back_with_outer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inline_txn_ok_outer_err.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            conn.execute("INSERT INTO t (name) VALUES ('seed')", [])?;
            Ok(())
        })
        .unwrap();

        let err = pool.with_write_transaction(|conn| -> rusqlite::Result<()> {
            conn.execute("INSERT INTO t (name) VALUES ('before')", [])?;
            pool.with_write_transaction(|inner| {
                inner.execute("INSERT INTO t (name) VALUES ('nested_ok')", [])?;
                let c: i64 = pool.with_read(|read| {
                    read.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
                })?;
                assert_eq!(
                    c, 3,
                    "nested with_read must see all rows in the same outer SQL transaction"
                );
                Ok(())
            })?;
            assert!(
                !conn.is_autocommit(),
                "inline nested with_write_transaction must not COMMIT while outer txn is open"
            );
            Err(rusqlite::Error::ExecuteReturnedResults)
        });
        assert!(
            err.is_err(),
            "outer with_write_transaction must fail after inline nested txn returns Ok"
        );

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(
            count, 1,
            "inline nested Ok must not persist rows when outer with_write_transaction rolls back"
        );
    }

    /// Outer `with_write` + nested scoped gateway uses `with_nested_write_transaction_scoped`.
    /// Business errors must roll back the nested BEGIN, not leave partial rows visible (#1467).
    #[test]
    fn nested_write_callback_scoped_gateway_error_rolls_back_nested_transaction() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scoped_nested_err.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|conn| {
            let err = pool.with_write_transaction_scoped(|| {
                pool.with_write_box(|inner| {
                    inner.execute("INSERT INTO t (name) VALUES ('partial')", [])?;
                    Ok(())
                })?;
                Err::<(), Box<dyn std::error::Error + Send + Sync>>(Box::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "gateway failed"),
                ))
            });
            assert!(err.is_err(), "nested scoped gateway failure must surface as Err");
            assert!(
                conn.is_autocommit(),
                "failed nested scoped work must leave outer write connection autocommit"
            );
            Ok(())
        })
        .unwrap();

        let count: i64 = pool
            .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))
            .unwrap();
        assert_eq!(count, 0, "nested scoped gateway error must not persist partial inserts");
    }

    fn assert_memory_pragmas(conn: &Connection, busy_timeout_ms: u64) {
        assert_eq!(pragma_int(conn, "synchronous"), 1);
        assert_eq!(pragma_int(conn, "temp_store"), 2);
        assert_eq!(pragma_int(conn, "busy_timeout"), busy_timeout_ms as i64);
        assert_eq!(pragma_int(conn, "cache_size"), DEFAULT_CACHE_SIZE_KIB);
        assert_eq!(pragma_string(conn, "journal_mode").to_lowercase(), "memory");
        let mmap: i64 = conn
            .query_row("PRAGMA mmap_size", [], |row| row.get(0))
            .unwrap_or(0);
        assert_eq!(mmap, 0);
    }

    #[test]
    fn memory_database_skips_wal_and_mmap_pragmas() {
        let busy = DEFAULT_BUSY_TIMEOUT_MS;
        let pool = SqlitePool::new(":memory:");

        pool.with_write(|conn| {
            assert_memory_pragmas(conn, busy);
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)")?;
            conn.execute("INSERT INTO t DEFAULT VALUES", [])?;
            Ok(())
        })
        .unwrap();

        pool.with_read(|conn| {
            assert_memory_pragmas(conn, busy);
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))?;
            assert_eq!(count, 1);
            Ok(())
        })
        .unwrap();
    }

    /// `:memory:` routes `with_read` through the shared write connection (#1467).
    #[test]
    fn memory_with_read_inside_write_transaction_sees_uncommitted_rows() {
        let pool = SqlitePool::new(":memory:");
        pool.with_write(|conn| {
            conn.execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")?;
            Ok(())
        })
        .unwrap();

        pool.with_write(|_| {
            let txn: rusqlite::Result<()> = pool.with_write_transaction(|conn| {
                conn.execute("INSERT INTO t (name) VALUES ('txn')", [])?;
                let c: i64 = pool
                    .with_read(|inner| inner.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
                assert_eq!(c, 1);
                Err(rusqlite::Error::ExecuteReturnedResults)
            });
            assert!(txn.is_err());
            let c: i64 = pool
                .with_read(|conn| conn.query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0)))?;
            assert_eq!(c, 0);
            Ok(())
        })
        .unwrap();
    }
}