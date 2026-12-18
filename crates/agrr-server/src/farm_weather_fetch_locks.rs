//! Per-farm mutexes so concurrent optimization chains do not fetch weather for the same farm in parallel.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct FarmWeatherFetchLocks {
    inner: Arc<Mutex<HashMap<i64, Arc<Mutex<()>>>>>,
}

struct FarmLockCleanup {
    farm_id: i64,
    mutex: Arc<Mutex<()>>,
    map: Arc<Mutex<HashMap<i64, Arc<Mutex<()>>>>>,
}

impl Drop for FarmLockCleanup {
    fn drop(&mut self) {
        if let Ok(mut map) = self.map.lock() {
            if Arc::strong_count(&self.mutex) == 2 {
                map.remove(&self.farm_id);
            }
        }
    }
}

impl FarmWeatherFetchLocks {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `step` while holding the per-farm lock (blocks concurrent fetches for the same `farm_id`).
    pub fn with_farm_lock<R>(
        &self,
        farm_id: i64,
        step: impl FnOnce() -> Result<R, String>,
    ) -> Result<R, String> {
        let owned = {
            let mut map = self
                .inner
                .lock()
                .map_err(|e| format!("farm weather lock map poisoned: {e}"))?;
            map.entry(farm_id)
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let cleanup = FarmLockCleanup {
            farm_id,
            mutex: owned,
            map: self.inner.clone(),
        };
        let result = {
            let _guard = cleanup
                .mutex
                .lock()
                .map_err(|e| format!("farm weather lock poisoned farm_id={farm_id}: {e}"))?;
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
    fn same_farm_id_serializes_holders() {
        let locks = FarmWeatherFetchLocks::new();
        let entered_first = Arc::new(AtomicBool::new(false));
        let entered_second = Arc::new(AtomicBool::new(false));
        let release_first = Arc::new(AtomicBool::new(false));

        let locks_first = locks.clone();
        let entered_first_in = entered_first.clone();
        let release_first_in = release_first.clone();
        let handle_first = thread::spawn(move || {
            locks_first
                .with_farm_lock(1, || {
                    entered_first_in.store(true, Ordering::SeqCst);
                    while !release_first_in.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Ok(())
                })
                .expect("first farm lock");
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
                .with_farm_lock(1, || {
                    entered_second_in.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .expect("second farm lock");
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
    fn different_farm_ids_do_not_block_each_other() {
        let locks = FarmWeatherFetchLocks::new();
        let release_first = Arc::new(AtomicBool::new(false));
        let entered_first = Arc::new(AtomicBool::new(false));

        let locks_first = locks.clone();
        let entered_first_in = entered_first.clone();
        let release_first_in = release_first.clone();
        let _handle_first = thread::spawn(move || {
            locks_first
                .with_farm_lock(1, || {
                    entered_first_in.store(true, Ordering::SeqCst);
                    while !release_first_in.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Ok(())
                })
                .expect("lock farm 1");
        });

        assert!(
            wait_until(Duration::from_secs(1), || entered_first
                .load(Ordering::SeqCst)),
            "first farm lock should be held"
        );

        let locks_second = locks.clone();
        let acquired = Arc::new(AtomicBool::new(false));
        let acquired_in = acquired.clone();
        let handle_second = thread::spawn(move || {
            locks_second
                .with_farm_lock(2, || {
                    acquired_in.store(true, Ordering::SeqCst);
                    Ok(())
                })
                .expect("lock farm 2");
        });

        assert!(
            wait_until(Duration::from_millis(200), || acquired
                .load(Ordering::SeqCst)),
            "different farms should not share a lock"
        );
        release_first.store(true, Ordering::SeqCst);
        handle_second.join().expect("join second");
    }

    #[test]
    fn map_empty_after_lock_released() {
        let locks = FarmWeatherFetchLocks::new();
        locks
            .with_farm_lock(7, || Ok::<_, String>(()))
            .expect("farm lock");
        assert_eq!(locks.test_map_len(), 0);
    }

    #[test]
    fn map_empty_after_step_panics() {
        let locks = FarmWeatherFetchLocks::new();
        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = locks.with_farm_lock(9, || -> Result<(), String> {
                panic!("step panic");
            });
        }));
        assert!(panic_result.is_err());
        assert_eq!(locks.test_map_len(), 0);
    }

    #[test]
    fn map_retains_entry_while_another_thread_waits() {
        let locks = FarmWeatherFetchLocks::new();
        let release_first = Arc::new(AtomicBool::new(false));
        let locks_a = locks.clone();
        let release = release_first.clone();
        let handle = thread::spawn(move || {
            locks_a
                .with_farm_lock(3, || {
                    while !release.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                })
                .expect("holder");
        });
        assert!(
            wait_until(Duration::from_secs(1), || locks.test_map_len() == 1),
            "map should retain farm entry while lock is held"
        );
        let locks_b = locks.clone();
        let entered = Arc::new(AtomicBool::new(false));
        let entered_in = entered.clone();
        let waiter = thread::spawn(move || {
            locks_b
                .with_farm_lock(3, || {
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
