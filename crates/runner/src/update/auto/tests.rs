//! When OpenHerd updates itself: the decision, and its switch.

use super::watch::watching;
use super::*;
use crate::paths::with_state;
use crate::run::{Out, said, with_fake};
use crate::sandbox::with_box_binary;
use crate::update::newer::held;
use crate::update::urgent::HOUR;

/// Facts with OpenHerd updating itself, nothing running, and the last update two days ago; the
/// OpenHerd installed is the newest, and the box is as `old` says.
fn facts<'a>(
    waiting: &'a dyn Fn() -> Option<f64>,
    old: &'a dyn Fn() -> bool,
    idle: &'a dyn Fn() -> bool,
) -> Facts<'a> {
    Facts {
        on: true,
        now: 10.0 * DAY,
        urgent: false,
        fetched: 8.0 * DAY,
        tried: 8.0 * DAY,
        failed: 0.0,
        ready: 0.0,
        busy: false,
        waiting,
        newer: &nothing,
        old,
        idle,
    }
}

fn none() -> Option<f64> {
    None
}

/// No newer OpenHerd.
fn nothing() -> Option<News> {
    None
}

fn yes() -> bool {
    true
}

fn no() -> bool {
    false
}

/// Asked only when it decides: fails the test if it's asked.
fn never() -> bool {
    panic!("asked for nothing")
}

#[test]
fn an_old_box_is_built_anew_once_a_day_whoever_is_busy() {
    assert_eq!(due(&facts(&none, &yes, &never)), Due::Build);
    assert_eq!(due(&facts(&none, &no, &never)), Due::Nothing);
    let mut today = facts(&none, &yes, &never);
    today.tried = today.now - DAY / 2.0;
    assert_eq!(due(&today), Due::Nothing, "one a day");
}

#[test]
fn a_newer_openherd_is_fetched_first_and_builds_the_box_itself() {
    let newer = || Some(News::Newer);
    let mut facts = facts(&none, &yes, &never);
    facts.newer = &newer;
    assert_eq!(due(&facts), Due::Fetch);
    facts.fetched = facts.now - 60.0;
    assert_eq!(due(&facts), Due::Build, "a minute later, no second fetch");
    facts.tried = facts.now - 30.0;
    assert_eq!(due(&facts), Due::Nothing, "nor a second build");
}

#[test]
fn an_urgent_fix_goes_by_the_hour() {
    let now = 10.0 * DAY;
    let (newer, urgent) = (|| Some(News::Newer), || Some(News::Urgent));
    // A box without it got ready two hours ago, and someone is busy.
    let waits = move || Some(now - 2.0 * HOUR);
    let mut facts = facts(&waits, &yes, &no);
    facts.fetched = now - 2.0 * HOUR;
    facts.tried = now - 2.0 * HOUR;
    assert_eq!(due(&facts), Due::Nothing, "another update waits a day");
    facts.urgent = true;
    facts.newer = &urgent;
    assert_eq!(
        due(&facts),
        Due::Fetch,
        "before the box that lacks it goes in"
    );
    facts.fetched = now - 60.0;
    facts.newer = &newer;
    facts.waiting = &none;
    assert_eq!(due(&facts), Due::Build, "one a day isn't the limit");
    facts.tried = now - 30.0;
    assert_eq!(due(&facts), Due::Nothing, "one an hour is");
    let ready = move || Some(now - HOUR);
    facts.waiting = &ready;
    assert_eq!(due(&facts), Due::Swap, "busy or not, after an hour");
    facts.failed = now - HOUR / 2.0;
    assert_eq!(due(&facts), Due::Nothing, "a failure waits an hour too");
}

/// A listener that an update started again once told each update it started that one had handed
/// over to it. Those built the box every minute: none noted it, or saw that one had.
#[test]
fn a_build_is_noted_so_it_isnt_started_again_that_day_whatever_it_built() {
    // The box runs older files, and goes on so: what's built never shows up as new.
    let builds = std::rc::Rc::new(std::cell::Cell::new(0));
    let docker = || {
        let builds = builds.clone();
        Box::new(move |args: &[&str], _: Option<&str>| match args {
            ["docker", "image", "inspect", "-f", form, ..] if form.contains("Created") => {
                said("2026-12-18T21:27:06Z older")
            }
            ["docker", "inspect", ..] | ["docker", "image", "inspect", ..] => said("older"),
            ["docker", "build", ..] => {
                builds.set(builds.get() + 1);
                said("")
            }
            _ => not_there(),
        })
    };
    with_state(|state| {
        let program = state.join("openherd-box");
        std::fs::write(&program, b"new").unwrap();
        let updates = || with_box_binary(&program, || with_fake(docker(), run));
        updates();
        assert_eq!(builds.get(), 1);
        updates();
        assert_eq!(builds.get(), 1, "the next look starts none");
    });
}

#[test]
fn after_a_failure_nothing_starts_for_a_day() {
    let now = 10.0 * DAY;
    let late = move || Some(now - DAY);
    let mut failed = facts(&late, &yes, &yes);
    failed.failed = now - DAY / 2.0;
    assert_eq!(
        due(&failed),
        Due::Nothing,
        "not even a new box past its deadline"
    );
    failed.failed = now - DAY;
    assert_eq!(due(&failed), Due::Swap);
}

#[test]
fn a_ready_box_goes_in_once_every_agent_is_idle_or_at_its_deadline() {
    let now = 10.0 * DAY;
    let ready = move || Some(now - 3600.0);
    assert_eq!(due(&facts(&ready, &never, &yes)), Due::Swap, "all idle");
    assert_eq!(
        due(&facts(&ready, &never, &no)),
        Due::Nothing,
        "someone busy"
    );
    let late = move || Some(now - DAY);
    assert_eq!(
        due(&facts(&late, &never, &never)),
        Due::Swap,
        "its deadline passed: busy or not"
    );
    let mut readied = facts(&late, &never, &no);
    readied.ready = now - 3600.0;
    assert_eq!(
        due(&readied),
        Due::Nothing,
        "the deadline counts from when the update got it ready, not from Docker's build"
    );
    let mut set_back = facts(&ready, &never, &no);
    set_back.ready = now - DAY;
    assert_eq!(due(&set_back), Due::Swap);
}

#[test]
fn nothing_starts_while_off_or_while_another_runs() {
    let ready = || Some(0.0);
    let mut off = facts(&ready, &yes, &yes);
    off.on = false;
    assert_eq!(due(&off), Due::Nothing, "off: never");
    let mut running = facts(&ready, &yes, &yes);
    running.busy = true;
    assert_eq!(
        due(&running),
        Due::Nothing,
        "an update, a look or an agent starting: no second one"
    );
}

#[test]
fn it_runs_unless_turned_off() {
    with_state(|_| {
        assert!(on(), "on by default");
        set(false).unwrap();
        assert!(!on());
        assert!(status().unwrap().contains("off"), "status says it's off");
        set(false).unwrap();
        assert!(!on(), "twice is once");
        set(true).unwrap();
        set(true).unwrap();
        assert!(on());
    });
}

/// What Docker says of something it doesn't have.
fn not_there() -> Out {
    Out {
        code: 1,
        ..said("")
    }
}

#[test]
fn status_says_when_the_box_is_older_than_the_openherd_installed() {
    // As after the installer ran again: newer files here, and no new box built yet.
    let runs = |hash: String| {
        Box::new(move |args: &[&str], _: Option<&str>| match args {
            ["docker", "inspect", ..] => said(&hash),
            ["docker", "image", "inspect", ..] => said(&format!("2026-12-18T21:27:06Z {hash}")),
            _ => not_there(),
        })
    };
    with_state(|_| {
        let told = with_fake(runs("older".into()), status);
        assert_eq!(told, Some(box_before(false)));
        assert_eq!(
            with_fake(Box::new(|_, _| not_there()), status),
            None,
            "no box"
        );
    });
}

#[test]
fn only_one_update_holds_the_lock() {
    with_state(|_| {
        let first = hold().unwrap();
        assert!(held() && hold().is_none(), "a second waits its turn");
        drop(first);
        assert!(!held() && hold().is_some());
    });
}

#[test]
fn one_listener_watches_for_updates_at_a_time() {
    with_state(|_| {
        let first = watching().unwrap();
        let other = std::fs::File::open(crate::paths::path(&["update-watch.lock"])).unwrap();
        assert!(other.try_lock().is_err(), "a second waits its turn");
        drop(first);
        assert!(
            other.try_lock().is_ok(),
            "and takes over once the first stops"
        );
    });
}

#[test]
fn the_person_hears_what_was_updated() {
    assert!(updated(true).contains(crate::cli::VERSION));
    assert!(updated(false).contains("apps"));
}
