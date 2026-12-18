//! Per-plan mutexes so concurrent task schedule regen jobs do not interleave writes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct PlanTaskScheduleRegenLocks {
    inner: Arc<Mutex<HashMap<i64, Arc<Mutex<()>>>>>,
}

struct PlanLockCleanup {
    plan_id: i64,
    mutex: Arc<Mutex<()>>,
    map: Arc<Mutex<HashMap<i64, Arc<Mutex<()>>>>>,
}

impl Drop for PlanLockCleanup {
    fn drop(&mut self) {
        if let Ok(mut map) = self.map.lock() {
            if Arc::strong_count(&self.mutex) == 2 {
                map.remove(&self.plan_id);
            }
        }
    }
}

impl PlanTaskScheduleRegenLocks {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `step` while holding the per-plan lock (blocks concurrent regen for the same `plan_id`).
    pub fn with_plan_lock<R>(
        &self,
        plan_id: i64,
        step: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        let owned = {
            let mut map = self
                .inner
                .lock()
                .map_err(|e| format!("plan regen lock poisoned: {e}"))?;
            map.entry(plan_id)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let cleanup = PlanLockCleanup {
            plan_id,
            mutex: owned,
            map: self.inner.clone(),
        };
        let result = {
            let _guard = cleanup
                .mutex
                .lock()
                .map_err(|e| format!("plan regen lock poisoned plan_id={plan_id}: {e}"))?;
            step()
        };
        result
    }

    #[cfg(test)]
    fn test_map_len(&self) -> usize {
        self.inner.lock().map(|m| m.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn same_plan_id_serializes_holders() {
        let locks = PlanTaskScheduleRegenLocks::new();
        let entered_first = Arc::new(AtomicBool::new(false));
        let entered_second = Arc::new(AtomicBool::new(false));
        let release_first = Arc::new(AtomicBool::new(false));

        let locks_first = locks.clone();
        let entered_first_in = entered_first.clone();
        let release_first_in = release_first.clone();
        let handle_first = thread::spawn(move || {
            locks_first
                .with_plan_lock(1, || {
                    entered_first_in.store(true, Ordering::SeqCst);
                    while !release_first_in.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Ok(())
                })
                .expect("first plan lock");
        });

        assert!(
            wait_until(Duration::from_secs(1), || entered_first
                .load(Ordering::SeqCst)),
            "first holder should enter"
        );

        let locks_second = locks.clone();
        let entered_second_in = entered_second.clone();
        let handle_second = thread::spawn(move || {
            locks_second
                .with_plan_lock(1, || {
                    entered_second_in.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .expect("second plan lock");
        });

        assert!(
            !wait_until(Duration::from_millis(150), || entered_second
                .load(Ordering::SeqCst)),
            "second holder should block until first releases"
        );
        release_first.store(true, Ordering::SeqCst);
        assert!(
            wait_until(Duration::from_secs(1), || entered_second
                .load(Ordering::SeqCst)),
            "second holder should enter after first releases"
        );
        handle_first.join().expect("join first");
        handle_second.join().expect("join second");
    }

    #[test]
    fn map_empty_after_lock_released() {
        let locks = PlanTaskScheduleRegenLocks::new();
        locks
            .with_plan_lock(7, || Ok::<_, String>(()))
            .expect("plan lock");
        assert_eq!(locks.test_map_len(), 0);
    }

    #[test]
    fn map_empty_after_step_panics() {
        let locks = PlanTaskScheduleRegenLocks::new();
        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = locks.with_plan_lock(9, || -> Result<(), String> {
                panic!("step panic");
            });
        }));
        assert!(panic_result.is_err());
        assert_eq!(locks.test_map_len(), 0);
    }

    #[test]
    fn map_retains_entry_while_another_thread_waits() {
        let locks = PlanTaskScheduleRegenLocks::new();
        let release_first = Arc::new(AtomicBool::new(false));
        let locks_a = locks.clone();
        let release = release_first.clone();
        let handle = thread::spawn(move || {
            locks_a
                .with_plan_lock(3, || {
                    while !release.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                })
                .expect("holder");
        });
        assert!(
            wait_until(Duration::from_secs(1), || locks.test_map_len() == 1),
            "map should retain plan entry while lock is held"
        );
        let locks_b = locks.clone();
        let entered = Arc::new(AtomicBool::new(false));
        let entered_in = entered.clone();
        let waiter = thread::spawn(move || {
            locks_b
                .with_plan_lock(3, || {
                    entered_in.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .expect("waiter");
        });
        assert!(
            !wait_until(Duration::from_millis(80), || entered.load(Ordering::SeqCst)),
            "waiter should block"
        );
        assert_eq!(locks.test_map_len(), 1);
        release_first.store(true, Ordering::SeqCst);
        handle.join().expect("join holder");
        waiter.join().expect("join waiter");
        assert_eq!(locks.test_map_len(), 0);
    }
}
