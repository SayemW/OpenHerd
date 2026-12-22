//! What the person hears when a window is closed.

use super::super::closing::{closed, closing, works_on};
use super::super::process::beat;
use super::{IDLE, boxed, in_test};
use crate::agents::{Meta, save_meta};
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

#[cfg(not(windows))] // there, a notification runs out of the test's sight
#[test]
fn of_windows_that_close_together_one_tells() {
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
            let other = crate::lock::now("closing.lock").unwrap().unwrap();
            closed();
            assert_eq!(told(), 0, "another window tells");
            drop(other);
            closed();
        });
        assert_eq!(told(), 1);
    });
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
