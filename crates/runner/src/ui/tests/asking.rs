//! How the window asks what's true, each second: what fails tells nothing, and ends nothing.

use std::io;
use std::process::Child;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use super::{busy, soon};
use crate::ui::window::{attempt, refresh};
use crate::ui::{Herd, Now, State};

#[test]
fn the_window_keeps_what_it_last_knew_when_asking_fails() {
    let calls = Mutex::new(0);
    let told = Mutex::new(Vec::new());
    let (done, gone) = mpsc::channel();
    let (calls_there, told_there) = (&calls, &told);
    thread::scope(|s| {
        s.spawn(move || {
            let now = || {
                let mut n = calls_there.lock().unwrap();
                *n += 1;
                (*n == 2).then(|| busy(State::Working)) // the second call works, no other
            };
            let tell = |now| told_there.lock().unwrap().push(now);
            refresh(now, &gone, Duration::from_millis(10), tell);
        });
        assert!(soon(|| *calls.lock().unwrap() > 3));
        done.send(()).unwrap();
    });
    assert_eq!(*told.lock().unwrap(), [busy(State::Working)]);
}

/// Agents of whom this is true.
struct True(fn() -> Now);

impl Herd for True {
    fn now(&self) -> Now {
        (self.0)()
    }

    fn terminal(&self, _: &str, _: u16, _: u16) -> io::Result<Child> {
        Err(io::Error::other("none"))
    }

    fn stop(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }

    fn add(&self) -> String {
        String::new()
    }
}

#[test]
fn asking_that_panics_gives_nothing() {
    let known = || busy(State::Working);
    assert_eq!(attempt(&True(known)), Some(known()));
    assert_eq!(attempt(&True(|| panic!("the site is down"))), None);
}
