//! How an agent's CLI runs in its terminal, and how it ends.

use std::time::Duration;

use crate::paths::with_state;
use crate::sandbox::session::{at_once, run_cli};

/// The folder is marked while the CLI still runs, so a terminal stopped under it (a reopen, a
/// restart of the box) still goes on with its conversation; one that quits at once isn't.
#[test]
fn the_folder_is_marked_once_the_cli_has_run_a_while() {
    with_state(|dir| {
        let (marker, seen) = (dir.join("started"), dir.join("seen"));
        let mut cli = std::process::Command::new("sh");
        cli.args(["-c", r#"sleep 1; test -e "$1" && touch "$2""#, "sh"])
            .arg(&marker)
            .arg(&seen);
        run_cli(&mut cli, &marker, Duration::from_millis(100)).unwrap();
        assert!(seen.exists(), "marked before it quit");
        let quick = dir.join("quick");
        let mut cli = std::process::Command::new("true");
        run_cli(&mut cli, &quick, Duration::from_secs(10)).unwrap();
        assert!(!quick.exists(), "it quit at once");
        let mut none = std::process::Command::new("/no/such/cli");
        assert!(run_cli(&mut none, &quick, Duration::from_secs(1)).is_err());
    });
}

/// After a restart the agents start together, and one may find `OpenCode`'s database locked.
#[test]
fn a_cli_that_fails_at_once_is_told_from_one_that_quits() {
    let ended = |cli: &str| std::process::Command::new(cli).status();
    let soon = Duration::from_secs(1);
    assert!(at_once(&ended("false"), soon));
    assert!(at_once(&ended("/no/such/cli"), soon));
    assert!(!at_once(&ended("true"), soon));
    assert!(!at_once(&ended("false"), Duration::from_secs(60)));
}
