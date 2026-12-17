//! `openherd login`: a CLI's own sign-in in a throwaway container (a stand-in here), and what
//! the runner keeps of it.

use std::cell::RefCell;
use std::rc::Rc;

use clap::Parser;

use super::super::Helper;
use super::super::login::{SIGN_INS, cli_sign_in, login};
use super::{no_programs, no_services, offline, out_dir, put, said};
use crate::fail::said as shown;
use crate::paths::{path, tty};
use crate::run::{Fake, IMAGE, Out};

/// A stand-in for Docker: `docker run` saves `saved` (name, text) in the container's `~/out`.
/// Every command it was given is kept in `ran`.
fn docker(saved: Option<(&'static str, &'static str)>, ran: Rc<RefCell<Vec<Vec<String>>>>) -> Fake {
    Box::new(move |args, _| {
        ran.borrow_mut()
            .push(args.iter().map(|a| (*a).to_string()).collect());
        if args.starts_with(&["docker", "run"])
            && let (Some((name, text)), Some(out)) = (saved, out_dir(args))
        {
            std::fs::write(out.join(name), text).unwrap();
        }
        Out::default()
    })
}

fn how(which: &str) -> &'static super::super::login::CliSignIn {
    SIGN_INS.iter().find(|s| s.which == which).unwrap()
}

#[test]
fn login_names_what_it_signs_in_to() {
    offline(no_programs(), no_services(), |_| {
        let e = login("gitlab").unwrap_err();
        assert_eq!(
            shown(&e),
            "Sign in to what? openherd login claude, codex, antigravity, grok, copilot, \
             opencode or github"
        );
        assert!(!path(&["secrets"]).exists(), "nothing made");
    });
}

#[test]
fn a_clis_sign_in_needs_a_terminal() {
    if tty() {
        return; // run by hand in a terminal: the check below is for CI and scripts
    }
    offline(no_programs(), no_services(), |_| {
        let e = login("codex").unwrap_err();
        assert_eq!(shown(&e), "Sign in from a terminal: openherd login codex");
    });
}

#[test]
fn what_a_clis_sign_in_saved_is_kept_for_the_gate_only() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let fake = docker(Some(("auth.json", r#"{"tokens": {}}"#)), ran.clone());
    offline(fake, no_services(), |dir| {
        put(dir, "keys/codex_login.json", "the gate's refreshed copy");
        super::super::keys::private_dirs().unwrap();
        cli_sign_in(how("codex")).unwrap();
        let kept = std::fs::read_to_string(path(&["secrets", "codex_login.json"])).unwrap();
        assert_eq!(kept, r#"{"tokens": {}}"#);
        assert!(
            !path(&["keys", "codex_login.json"]).exists(),
            "the old copy is gone"
        );
        let left: Vec<_> = std::fs::read_dir(path(&["secrets"])).unwrap().collect();
        assert_eq!(left.len(), 1, "the container's folder is gone");
        assert_eq!(said(), ["Codex is signed in, for the gate only."]);
    });
    let ran = ran.borrow();
    let run = &ran[0];
    let name = format!("openherd-signin-{}", std::process::id());
    assert_eq!(
        run[..6],
        ["docker", "run", "--rm", "-it", "--name", name.as_str()]
    );
    for pair in [
        ["--network", "bridge"],
        ["--cap-drop", "ALL"],
        ["-e", "LANG=C.UTF-8"],
    ] {
        assert!(run.windows(2).any(|w| w == pair), "{pair:?}");
    }
    let image = run.iter().position(|a| a == IMAGE).unwrap();
    assert_eq!(run[image + 1..], ["sh", "-c", how("codex").script]);
    assert_eq!(
        ran[1],
        ["docker", "rm", "-f", name.as_str()],
        "then it's removed"
    );
}

#[test]
fn a_sign_in_that_didnt_finish_keeps_nothing() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    offline(docker(None, ran), no_services(), |_| {
        super::super::keys::private_dirs().unwrap();
        let e = cli_sign_in(how("grok")).unwrap_err();
        assert_eq!(
            shown(&e),
            "The sign-in didn't finish. Try again: openherd login grok"
        );
        assert_eq!(std::fs::read_dir(path(&["secrets"])).unwrap().count(), 0);
    });
}

#[test]
fn antigravity_says_how_its_google_sign_in_goes() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let fake = docker(Some(("login.json", r#"{"box": {}}"#)), ran);
    offline(fake, no_services(), |_| {
        super::super::keys::private_dirs().unwrap();
        cli_sign_in(how("antigravity")).unwrap();
        assert!(path(&["secrets", "antigravity_google.json"]).exists());
        assert_eq!(
            said(),
            [
                "Antigravity's Google sign-in starts: open the link it shows, sign in, then \
                 paste the code Google gives you.",
                "Antigravity is signed in, for the gate only."
            ]
        );
    });
}

#[derive(Debug, Parser)]
struct InContainer {
    #[command(subcommand)]
    helper: Helper,
}

#[test]
fn the_containers_run_the_runners_own_helpers() {
    for (which, helper) in [("antigravity", "keep-antigravity"), ("grok", "keep-grok")] {
        let script = how(which).script;
        let call = format!("/usr/local/bin/openherd signin-helper {helper}");
        assert!(script.ends_with(&call), "{script}");
        let parsed = InContainer::try_parse_from(["openherd", helper]).unwrap();
        let expected = if which == "grok" {
            matches!(parsed.helper, Helper::KeepGrok)
        } else {
            matches!(parsed.helper, Helper::KeepAntigravity)
        };
        assert!(expected, "{helper}");
    }
}
