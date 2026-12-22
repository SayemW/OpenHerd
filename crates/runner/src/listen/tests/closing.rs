//! What the person hears when a window is closed.

use super::super::closing::works_on;
#[cfg(not(windows))]
use super::super::closing::{OPEN, closed, closing, ending};
#[cfg(not(windows))]
use super::super::process::beat;
#[cfg(not(windows))]
use super::{IDLE, boxed, in_test};
#[cfg(not(windows))]
use crate::agents::{Meta, save_meta};
#[cfg(not(windows))]
use crate::paths::{path, with_state};

#[test]
fn it_counts_the_agents_that_work_on() {
    assert_eq!(works_on(&[]), None);
    assert!(
        works_on(&["quick-otter-12"])
            .unwrap()
            .starts_with("quick-otter-12 ")
    );
    assert!(works_on(&["a", "b", "c"]).unwrap().contains(" 3 "));
}

/// Two agents work, and one is stopped. How often the person was told so, once `closes` ran.
#[cfg(not(windows))] // there, a notification runs out of the test's sight
fn times_told(closes: impl FnOnce(&dyn Fn() -> usize)) -> usize {
    with_state(|_| {
        for name in ["brave-fox-91", "quick-otter-12", "stopped-3"] {
            let agent = Meta {
                name: name.into(),
                ..Meta::default()
            };
            save_meta(&agent).unwrap();
        }
        let the_box = boxed(&[("brave-fox-91", IDLE), ("quick-otter-12", IDLE)]);
        let told = || {
            let all = the_box.lock().unwrap();
            let says = |args: &&Vec<String>| args.iter().any(|a| a.contains("Your 2 agents"));
            all.ran.iter().filter(says).count()
        };
        in_test(&the_box, 1000.0, || {
            for name in ["brave-fox-91", "quick-otter-12"] {
                std::fs::write(path(&["agents", &format!("{name}.pid")]), "7").unwrap();
                beat(name);
            }
            closes(&told);
        });
        told()
    })
}

#[cfg(not(windows))]
#[test]
fn of_windows_that_close_together_one_tells() {
    let told = times_told(|told| {
        let other = crate::lock::now("closing.lock").unwrap().unwrap();
        closed();
        assert_eq!(told(), 0, "another window tells");
        drop(other);
        // A program that another test starts holds the lock too, until it's running.
        for _ in 0..100 {
            closed();
            if told() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    assert_eq!(told, 1);
}

/// A terminal that's gone: writing to it fails.
#[cfg(not(windows))]
struct Gone;

#[cfg(not(windows))]
impl std::io::Write for Gone {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("Input/output error"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A window whose terminal is gone may end before it hears of that: it tells all the same, once.
#[cfg(not(windows))]
#[test]
fn a_window_that_ends_with_its_terminal_gone_tells_once() {
    let told = times_told(|told| {
        ending(&mut Gone);
        assert_eq!(told(), 0, "it showed no window");
        OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
        ending(&mut Vec::new());
        assert_eq!(told(), 0, "its person ended it");
        ending(&mut Gone);
        ending(&mut Gone);
    });
    assert_eq!(told, 1);
}

#[cfg(unix)]
#[test]
fn a_terminal_that_closes_is_heard() {
    let time = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    time.block_on(async {
        // From here on, a hangup no longer ends this program.
        let heard = closing().unwrap();
        let me = std::process::id().to_string();
        assert!(crate::run::sh(&["kill", "-HUP", &me]).ok());
        let wait = std::time::Duration::from_secs(10);
        tokio::time::timeout(wait, heard).await.unwrap().unwrap();
    });
}
