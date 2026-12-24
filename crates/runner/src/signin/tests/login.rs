//! `openherd login`: a CLI's own sign-in in a throwaway container (a stand-in here), and what
//! the runner keeps of it.

use std::cell::RefCell;
use std::rc::Rc;

use clap::Parser;

use super::super::Helper;
use super::super::login::{SIGN_INS, cli_sign_in, login};
use super::{no_programs, no_services, offline, opened, out_dir, put, said};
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
fn a_sign_in_that_isnt_all_in_the_browser_needs_a_terminal() {
    if tty() {
        return; // run by hand in a terminal: the check below is for CI and scripts
    }
    offline(no_programs(), no_services(), |_| {
        let e = login("copilot").unwrap_err();
        assert_eq!(shown(&e), "Sign in from a terminal: openherd login copilot");
    });
}

#[test]
fn what_a_clis_sign_in_saved_is_kept_for_the_gate_only() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let fake = docker(Some(("login.json", r#"{"box": {}}"#)), ran.clone());
    offline(fake, no_services(), |dir| {
        put(dir, "keys/grok_login.json", "the gate's refreshed copy");
        super::super::keys::private_dirs().unwrap();
        cli_sign_in(how("grok")).unwrap();
        let kept = std::fs::read_to_string(path(&["secrets", "grok_login.json"])).unwrap();
        assert_eq!(kept, r#"{"box": {}}"#);
        assert!(
            !path(&["keys", "grok_login.json"]).exists(),
            "the old copy is gone"
        );
        let left: Vec<_> = std::fs::read_dir(path(&["secrets"])).unwrap().collect();
        assert_eq!(left.len(), 1, "the container's folder is gone");
        assert_eq!(said(), ["Grok Build is signed in, for the gate only."]);
    });
    let ran = ran.borrow();
    let run = &ran[0];
    let name = format!("openherd-signin-{}", std::process::id());
    assert_eq!(
        run[..6],
        ["docker", "run", "--rm", "--name", name.as_str(), "-it"]
    );
    for pair in [
        ["--network", "bridge"],
        ["--cap-drop", "ALL"],
        ["-e", "LANG=C.UTF-8"],
    ] {
        assert!(run.windows(2).any(|w| w == pair), "{pair:?}");
    }
    let image = run.iter().position(|a| a == IMAGE).unwrap();
    assert_eq!(run[image + 1..], ["sh", "-c", how("grok").script]);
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
                 paste the code Google gives you. It waits 5 minutes.",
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

/// A stand-in for Docker whose `docker run` writes what Codex's sign-in does, with `link`, then
/// ends with `code`, saving its sign-in when that's 0.
fn codex_writes(link: &'static str, code: i32) -> Fake {
    Box::new(move |args, _| {
        if !args.starts_with(&["docker", "run"]) {
            return Out::default();
        }
        if let (0, Some(out)) = (code, out_dir(args)) {
            std::fs::write(out.join("auth.json"), "{}").unwrap();
        }
        Out {
            code,
            stdout: String::new(),
            stderr: format!("Starting local login server.\n\n{link}\n\nError logging in: why"),
        }
    })
}

#[test]
fn codex_signs_in_in_the_persons_browser() {
    let link = "https://auth.openai.com/oauth/authorize?back=http%3A%2F%2Flocalhost%3A1455%2Fa";
    let codex = how("codex");
    let sign_in = |out: &std::path::Path| {
        super::super::browser::sign_in(codex.which, codex.title, codex.browser.unwrap(), out)
    };
    offline(codex_writes(link, 0), no_services(), |dir| {
        sign_in(dir).unwrap();
        assert_eq!(opened(), [link]);
        assert!(said()[0].contains(link), "the link shows too: {:?}", said());
    });
    offline(codex_writes(link, 1), no_services(), |dir| {
        let e = shown(&sign_in(dir).unwrap_err());
        assert!(e.contains("openherd login codex"), "{e}");
        assert!(e.contains("Error logging in: why"), "{e}");
    });
}

#[test]
fn a_link_that_cant_come_back_here_isnt_opened() {
    let codex = how("codex");
    offline(
        codex_writes("https://example.org/", 0),
        no_services(),
        |dir| {
            let e = super::super::browser::sign_in("codex", "Codex", codex.browser.unwrap(), dir);
            assert!(shown(&e.unwrap_err()).contains("openherd login codex"));
            assert!(opened().is_empty());
        },
    );
}

#[test]
fn a_sign_ins_link_names_the_port_it_comes_back_to() {
    for (link, port) in [
        (
            "https://a.example/?uri=http%3A%2F%2Flocalhost%3A37077%2Fcallback&b=1",
            Some(37077),
        ),
        (
            "https://a.example/?uri=http://localhost:1455/auth/callback",
            Some(1455),
        ),
        (
            "https://a.example/?uri=https%3A%2F%2Fa.example%2Fcode",
            None,
        ),
        ("https://a.example/?uri=http://localhost:99999/", None),
    ] {
        assert_eq!(super::super::browser::port_in(link), port, "{link}");
    }
}

/// With real Docker and the box's image: Codex's own sign-in in its container, and the browser's
/// way back to it, which here brings no sign-in.
#[test]
#[ignore = "needs Docker, and an image like the box's with Codex in it: OPENHERD_TEST_IMAGE"]
fn codexs_own_sign_in_hears_the_browser_come_back() {
    let codex = how("codex");
    let name = super::super::login::container_name();
    let args =
        super::super::login::container(&name, &[], None, &["sh", "-c", codex.browser.unwrap()]);
    let image = std::env::var("OPENHERD_TEST_IMAGE").unwrap_or_else(|_| IMAGE.into());
    let args: Vec<&str> = args
        .iter()
        .map(|a| if a == IMAGE { &image } else { a.as_str() })
        .collect();
    let carried = crate::port::carry(14550, &name, 1455).unwrap();
    let mut answer = String::new();
    let ran = crate::run::sh_lines(&args, |line| {
        let Some((_, query)) = line
            .split_once('?')
            .filter(|_| line.starts_with("https://"))
        else {
            return;
        };
        let state = query.split('&').find(|p| p.starts_with("state=")).unwrap();
        assert!(
            query.contains("1455"),
            "it comes back to the port that's carried"
        );
        let back = format!("/auth/callback?error=access_denied&{state}");
        let mut conn = std::net::TcpStream::connect(("127.0.0.1", 14550)).unwrap();
        std::io::Write::write_all(
            &mut conn,
            format!("GET {back} HTTP/1.1\r\nHost: localhost:1455\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        std::io::Read::read_to_string(&mut conn, &mut answer).unwrap();
    });
    drop(carried);
    assert!(answer.starts_with("HTTP/1.1 "), "{answer} {}", ran.stderr);
    assert!(!ran.ok(), "it was refused");
}
