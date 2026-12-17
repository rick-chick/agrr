//! Thread-local write connection scope for nested gateway calls inside SQL transactions.

use rusqlite::Connection;
use std::cell::RefCell;

thread_local! {
    static WRITE_SCOPE: RefCell<Vec<(usize, Box<Connection>)>> = const { RefCell::new(Vec::new()) };
    static NESTED_WRITE: RefCell<Vec<(usize, *const Connection)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn push_nested_write(pool_id: usize, ptr: *const Connection) {
    NESTED_WRITE.with(|stack| stack.borrow_mut().push((pool_id, ptr)));
}

pub(crate) fn pop_nested_write(pool_id: usize) {
    NESTED_WRITE.with(|stack| {
        let mut borrowed = stack.borrow_mut();
        if let Some(index) = borrowed.iter().rposition(|(id, _)| *id == pool_id) {
            borrowed.remove(index);
        }
    });
}

pub(crate) fn is_write_callback_active_for(pool_id: usize) -> bool {
    NESTED_WRITE.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .any(|(active_id, _)| *active_id == pool_id)
    })
}

pub(crate) fn with_nested_write<F, T>(pool_id: usize, f: F) -> rusqlite::Result<T>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    let conn_ptr = NESTED_WRITE.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .find_map(|(active_id, ptr)| {
                if *active_id == pool_id {
                    Some(*ptr)
                } else {
                    None
                }
            })
            .expect("nested write connection missing while write callback is active for this pool")
    });
    // SAFETY: `conn_ptr` points at the outer `with_write` stack frame's `Connection`,
    // which outlives nested callbacks on the same thread while the write callback guard is active.
    unsafe { f(&*conn_ptr) }
}

struct NestedTransactionGuard<'a> {
    conn: &'a Connection,
    began: bool,
    finished: bool,
}

impl<'a> NestedTransactionGuard<'a> {
    fn new(conn: &'a Connection) -> rusqlite::Result<Self> {
        let began = if conn.is_autocommit() {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            true
        } else {
            false
        };
        Ok(Self {
            conn,
            began,
            finished: false,
        })
    }

    fn commit(mut self) -> rusqlite::Result<()> {
        if self.began {
            if let Err(err) = self.conn.execute_batch("COMMIT") {
                if !self.conn.is_autocommit() {
                    let _ = self.conn.execute_batch("ROLLBACK");
                }
                self.finished = true;
                return Err(err);
            }
        }
        self.finished = true;
        Ok(())
    }
}

impl Drop for NestedTransactionGuard<'_> {
    fn drop(&mut self) {
        if self.began && !self.finished && !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

pub(crate) fn with_nested_write_transaction<F, T>(pool_id: usize, f: F) -> rusqlite::Result<T>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    with_nested_write(pool_id, |conn| {
        let txn = NestedTransactionGuard::new(conn)?;
        let result = f(conn);
        match result {
            Ok(value) => {
                txn.commit()?;
                Ok(value)
            }
            Err(err) => Err(err),
        }
    })
}

pub(crate) fn with_nested_write_transaction_scoped<T, F>(
    pool_id: usize,
    f: F,
) -> Result<T, Box<dyn std::error::Error + Send + Sync>>
where
    F: FnOnce() -> Result<T, Box<dyn std::error::Error + Send + Sync>>,
{
    let conn_ptr = NESTED_WRITE.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .find_map(|(active_id, ptr)| {
                if *active_id == pool_id {
                    Some(*ptr)
                } else {
                    None
                }
            })
            .expect("nested write connection missing while write callback is active for this pool")
    });
    // SAFETY: same invariants as `with_nested_write`.
    let conn = unsafe { &*conn_ptr };
    let txn = NestedTransactionGuard::new(conn)
        .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
    let result = f();
    match result {
        Ok(value) => {
            txn.commit()
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            Ok(value)
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn is_active_for(pool_id: usize) -> bool {
    WRITE_SCOPE.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .any(|(id, _)| *id == pool_id)
    })
}

pub(crate) fn with_borrow<F, T>(pool_id: usize, f: F) -> rusqlite::Result<T>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    let conn_ptr = WRITE_SCOPE.with(|stack| {
        stack
            .borrow()
            .iter()
            .rev()
            .find_map(|(id, conn)| {
                if *id == pool_id {
                    Some(conn.as_ref() as *const Connection)
                } else {
                    None
                }
            })
            .expect("write scope connection missing for pool while scope is active")
    });
    // SAFETY: `conn_ptr` points at the thread-local transaction connection, which
    // outlives this call and is only used on the current thread while the write lock
    // is held. Nested `with_write` calls reuse the same pointer without re-borrowing
    // the `RefCell`, which would panic during reentrant plan-save persistence.
    unsafe { f(&*conn_ptr) }
}

pub(crate) fn enter(pool_id: usize, conn: Connection) {
    WRITE_SCOPE.with(|stack| stack.borrow_mut().push((pool_id, Box::new(conn))));
}

pub(crate) fn take(pool_id: usize) -> Connection {
    WRITE_SCOPE.with(|stack| {
        let mut borrowed = stack.borrow_mut();
        let index = borrowed
            .iter()
            .rposition(|(id, _)| *id == pool_id)
            .expect("write scope connection missing on take");
        *borrowed.remove(index).1
    })
}

/// Take the active connection without panicking when the scope is inactive or already taken.
pub(crate) fn take_if_active_for(pool_id: usize) -> Option<Connection> {
    WRITE_SCOPE.with(|stack| {
        let mut borrowed = stack.borrow_mut();
        let index = borrowed.iter().rposition(|(id, _)| *id == pool_id)?;
        Some(*borrowed.remove(index).1)
    })
}