//! What the person reads when the gate didn't start.

use crate::fail::{said as shown, stop};
use crate::paths::with_state;
use crate::run::{Out, said, with_fake};
use crate::sandbox::containers::why_not_started;

/// The error the person sees when Docker's was "gone", the gate is `state` and last said `words`.
fn told(state: &'static str, words: &'static str) -> String {
    let fake = move |args: &[&str], _: Option<&str>| {
        if args[1] == "inspect" {
            return said(state);
        }
        Out {
            stderr: format!("{words}\n"),
            ..said("")
        }
    };
    with_fake(Box::new(fake), || shown(&why_not_started(stop!("gone"))))
}

#[test]
fn a_gate_that_stopped_says_why_itself() {
    assert!(told("restarting 3", "The port is taken").contains("The port is taken"));
    assert!(told("exited 5", "The port is taken").contains("The port is taken"));
}

#[test]
fn a_folder_docker_cant_see_is_named() {
    with_state(|home| {
        let told = told("exited 5", "Can't write in /gate: Permission denied");
        assert!(told.contains(&home.display().to_string()), "{told}");
    });
}

#[test]
fn a_gate_that_runs_or_said_nothing_leaves_dockers_error() {
    assert_eq!(told("running 0", "Listening"), "gone");
    assert_eq!(told("exited 5", ""), "gone");
}
