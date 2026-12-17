//! Time as the listener and the agent's window read it, and flags one thread raises for another.
//!
//! Times are seconds since 1970, from the computer's own clock: a computer that slept sees its
//! clock jump, which is how the listener tells that it slept. In tests a clock of their own
//! stands in, on their thread: it moves only when something waits.

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// A clock: what time it is, and waiting.
pub(crate) trait Clock: Send + Sync {
    /// Seconds since 1970.
    fn now(&self) -> f64;
    /// Waits `secs` seconds.
    fn sleep(&self, secs: f64);
    /// Waits up to `secs` seconds for `flag`: whether it's raised.
    fn wait(&self, flag: &Flag, secs: f64) -> bool;
}

/// The computer's own clock.
#[derive(Debug)]
struct Real;

impl Clock for Real {
    fn now(&self) -> f64 {
        crate::paths::now()
    }

    fn sleep(&self, secs: f64) {
        std::thread::sleep(seconds(secs));
    }

    fn wait(&self, flag: &Flag, secs: f64) -> bool {
        flag.wait_for(seconds(secs))
    }
}

/// `secs` as a duration (none for less than nothing).
pub(crate) fn seconds(secs: f64) -> Duration {
    Duration::try_from_secs_f64(secs).unwrap_or(Duration::ZERO)
}

/// A clock to share with another thread.
pub(crate) type Shared = Arc<dyn Clock>;

#[cfg(test)]
thread_local! {
    static TEST_CLOCK: std::cell::RefCell<Option<Shared>> = const { std::cell::RefCell::new(None) };
}

/// This thread's clock: the computer's, or in a test its own.
pub(crate) fn current() -> Shared {
    #[cfg(test)]
    if let Some(clock) = TEST_CLOCK.with(|c| c.borrow().clone()) {
        return clock;
    }
    Arc::new(Real)
}

/// Seconds since 1970, by this thread's clock.
pub(crate) fn now() -> f64 {
    current().now()
}

/// Waits `secs` seconds, by this thread's clock.
pub(crate) fn sleep(secs: f64) {
    current().sleep(secs);
}

/// Waits up to `secs` seconds for `flag`, by this thread's clock: whether it's raised.
pub(crate) fn wait(flag: &Flag, secs: f64) -> bool {
    current().wait(flag, secs)
}

/// Runs `f` with `clock` as this thread's clock: a thread another one started reads time as it
/// does. Only tests have a clock other than the computer's.
pub(crate) fn on<T>(clock: Shared, f: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    {
        let before = TEST_CLOCK.with(|c| c.borrow_mut().replace(clock));
        let out = f();
        TEST_CLOCK.with(|c| *c.borrow_mut() = before);
        out
    }
    #[cfg(not(test))]
    {
        drop(clock);
        f()
    }
}

/// A clock for tests: it stands still until something waits, and then moves on at once.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Fake(Mutex<f64>);

#[cfg(test)]
impl Fake {
    /// A clock that reads `at`.
    pub(crate) fn at(at: f64) -> Arc<Self> {
        Arc::new(Self(Mutex::new(at)))
    }

    /// Moves the clock on by `secs`, as a computer that slept sees it.
    pub(crate) fn advance(&self, secs: f64) {
        *self.0.lock().unwrap() += secs;
    }
}

#[cfg(test)]
impl Clock for Fake {
    fn now(&self) -> f64 {
        *self.0.lock().unwrap()
    }

    fn sleep(&self, secs: f64) {
        self.advance(secs.max(0.0));
    }

    fn wait(&self, flag: &Flag, secs: f64) -> bool {
        if !flag.is_set() {
            self.advance(secs.max(0.0));
            // Another thread may be about to raise it: give it a moment, as time passed.
            std::thread::yield_now();
        }
        flag.is_set()
    }
}

/// A flag one thread raises and another waits for.
#[derive(Debug, Default)]
pub(crate) struct Flag {
    on: Mutex<bool>,
    changed: Condvar,
}

impl Flag {
    /// Raises it, waking whoever waits for it.
    pub(crate) fn set(&self) {
        *self.on.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    /// Lowers it.
    pub(crate) fn clear(&self) {
        *self.on.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }

    /// Whether it's raised.
    pub(crate) fn is_set(&self) -> bool {
        *self.on.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits up to `limit` for it, in real time: whether it's raised.
    fn wait_for(&self, limit: Duration) -> bool {
        let on = self.on.lock().unwrap_or_else(PoisonError::into_inner);
        let (on, _) = self
            .changed
            .wait_timeout_while(on, limit, |on| !*on)
            .unwrap_or_else(PoisonError::into_inner);
        *on
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_wakes_its_waiter_at_once() {
        let flag = Arc::new(Flag::default());
        let raiser = Arc::clone(&flag);
        let began = std::time::Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            raiser.set();
        });
        assert!(wait(&flag, 30.0));
        assert!(began.elapsed() < Duration::from_secs(5));
        flag.clear();
        assert!(!wait(&flag, 0.05));
    }

    #[test]
    fn a_test_clock_moves_only_when_something_waits() {
        let clock = Fake::at(100.0);
        on(clock, || {
            assert!((now() - 100.0).abs() < f64::EPSILON);
            sleep(30.0);
            assert!(!wait(&Flag::default(), 10.0));
            assert!((now() - 140.0).abs() < f64::EPSILON);
        });
        assert!(now() > 1_000_000_000.0, "the computer's clock again");
        assert!(seconds(-1.0).is_zero());
    }
}
