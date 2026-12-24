//! `openherd login`: a CLI's own sign-in in a throwaway container (a stand-in here), and what
//! the runner keeps of it.

use std::cell::RefCell;
use std::rc::Rc;

use clap::Parser;

use super::super::login::{SIGN_INS, Way, cli_sign_in, container, login};
use super::super::{Helper, browser};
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

/// A sign-in that runs in the person's terminal.
const PASTE: Way = Way::Paste("sign in");

/// What runs in the container for `way`.
fn script(way: Way) -> &'static str {
    match way {
        Way::Page(script) | Way::Code(script) | Way::Paste(script) => script,
    }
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
fn a_sign_in_where_something_is_typed_needs_a_terminal() {
    if tty() {
        return; // run by hand in a terminal: the check below is for CI and scripts
    }
    offline(no_programs(), no_services(), |_| {
        let e = shown(&login("opencode").unwrap_err());
        assert!(e.contains("in a terminal: openherd login opencode"), "{e}");
    });
}

/// Every sign-in goes without a terminal, with the person's browser on this computer.
#[test]
fn no_app_needs_anything_typed_here() {
    for how in &SIGN_INS {
        assert!(!matches!(how.here, Way::Paste(_)), "{}", how.title);
    }
}

#[test]
fn what_a_clis_sign_in_saved_is_kept_for_the_gate_only() {
    let ran = Rc::new(RefCell::new(Vec::new()));
    let fake = docker(Some(("login.json", r#"{"box": {}}"#)), ran.clone());
    offline(fake, no_services(), |dir| {
        put(dir, "keys/grok_login.json", "the gate's refreshed copy");
        super::super::keys::private_dirs().unwrap();
        cli_sign_in(how("grok"), PASTE).unwrap();
        let kept = std::fs::read_to_string(path(&["secrets", "grok_login.json"])).unwrap();
        assert_eq!(kept, r#"{"box": {}}"#);
        assert!(
            !path(&["keys", "grok_login.json"]).exists(),
            "the old copy is gone"
        );
        let left: Vec<_> = std::fs::read_dir(path(&["secrets"])).unwrap().collect();
        assert_eq!(left.len(), 1, "the container's folder is gone");
        assert_eq!(said()[1], "Grok Build is signed in, for the gate only.");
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
    assert_eq!(run[image + 1..], ["sh", "-c", "sign in"]);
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
        let e = cli_sign_in(how("grok"), PASTE).unwrap_err();
        assert_eq!(
            shown(&e),
            "The sign-in didn't finish. Try again: openherd login grok"
        );
        assert_eq!(std::fs::read_dir(path(&["secrets"])).unwrap().count(), 0);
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
        let call = format!("/usr/local/bin/openherd signin-helper {helper}");
        for way in [how(which).here, how(which).elsewhere] {
            assert!(script(way).contains(&call), "{way:?}");
        }
        let parsed = InContainer::try_parse_from(["openherd", helper]).unwrap();
        let expected = if which == "grok" {
            matches!(parsed.helper, Helper::KeepGrok)
        } else {
            matches!(parsed.helper, Helper::KeepAntigravity)
        };
        assert!(expected, "{helper}");
    }
}

/// A stand-in for Docker whose `docker run` writes `words`, then ends with `code`.
fn writes(words: String, code: i32) -> Fake {
    Box::new(move |args, _| {
        if !args.starts_with(&["docker", "run"]) {
            return Out::default();
        }
        Out {
            code,
            stdout: String::new(),
            stderr: words.clone(),
        }
    })
}

/// Codex's page, and Antigravity's, whose link stands in from the margin.
#[test]
fn a_page_that_comes_back_here_opens_in_the_persons_browser() {
    let link = "https://auth.example/authorize?back=http%3A%2F%2Flocalhost%3A1455%2Fa";
    let words = format!("Starting local login server.\n\n  {link}\n\nError logging in: why");
    offline(writes(words.clone(), 0), no_services(), |dir| {
        browser::by_page("codex", "Codex", "sign in", dir).unwrap();
        assert_eq!(opened(), [link]);
        assert!(said()[0].contains(link), "the link shows too: {:?}", said());
    });
    offline(writes(words, 1), no_services(), |dir| {
        let e = shown(&browser::by_page("codex", "Codex", "sign in", dir).unwrap_err());
        assert!(e.contains("openherd login codex"), "{e}");
        assert!(e.contains("Error logging in: why"), "{e}");
    });
}

#[test]
fn a_link_that_cant_come_back_here_isnt_opened() {
    let words = "https://example.org/".to_string();
    offline(writes(words, 0), no_services(), |dir| {
        let e = browser::by_page("codex", "Codex", "sign in", dir).unwrap_err();
        assert!(shown(&e).contains("openherd login codex"));
        assert!(opened().is_empty());
    });
}

/// What `gh`, Grok Build and Codex each write, as they do outside a terminal.
#[test]
fn a_code_to_enter_shows_with_its_page() {
    let gh = "! First copy your one-time code: AB12-CD34\n\
              Open this URL to continue in your web browser: https://github.com/login/device";
    let grok = "To sign in, open this URL in your browser:\n\n  \
                https://accounts.example/device?user_code=AB12-CD34\n\n\
                Confirm this code in your browser:\n\n  AB12-CD34\n";
    let codex = "1. Open this link\n   \u{1b}[94mhttps://auth.example/device\u{1b}[0m\n\
                 2. Enter this one-time code\n   \u{1b}[94mAB12-CD345\u{1b}[0m\n";
    for (words, link, code) in [
        (gh, "https://github.com/login/device", "AB12-CD34"),
        (
            grok,
            "https://accounts.example/device?user_code=AB12-CD34",
            "AB12-CD34",
        ),
        (codex, "https://auth.example/device", "AB12-CD345"),
    ] {
        offline(writes(words.into(), 0), no_services(), |dir| {
            browser::by_code("grok", "Grok Build", "sign in", dir).unwrap();
            assert_eq!(opened(), [link]);
            let said = said();
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(
                said[0].contains(&format!("{link} and enter the code {code}.")),
                "{said:?}"
            );
        });
    }
}

#[test]
fn a_code_that_wasnt_entered_says_why() {
    offline(
        writes("The code expired.".into(), 1),
        no_services(),
        |dir| {
            let e = shown(&browser::by_code("grok", "Grok Build", "sign in", dir).unwrap_err());
            assert!(
                e.contains("openherd login grok") && e.contains("The code expired."),
                "{e}"
            );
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
            "https://a.example/?uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback",
            Some(1455),
        ),
        (
            "https://a.example/?uri=https%3A%2F%2Fa.example%2Fcode",
            None,
        ),
        ("https://a.example/?uri=http://localhost:99999/", None),
    ] {
        assert_eq!(browser::port_in(link), port, "{link}");
    }
}

/// The words `name` ran in a container of the image [`IMAGE`] stands for, given line by line to
/// `each`.
fn really(name: &str, way: Way, each: impl FnMut(&str)) -> Out {
    let args = container(name, &[], None, &["sh", "-c", script(way)]);
    let image = std::env::var("OPENHERD_TEST_IMAGE").unwrap_or_else(|_| IMAGE.into());
    let args: Vec<&str> = args
        .iter()
        .map(|a| if a == IMAGE { &image } else { a.as_str() })
        .collect();
    crate::run::sh_lines(&args, each)
}

/// With real Docker and an image like the box's: each app's own sign-in in its container, and the
/// browser's way back to it, which here brings no sign-in.
#[test]
#[ignore = "needs Docker, and an image like the box's with the apps in it: OPENHERD_TEST_IMAGE"]
fn the_apps_own_pages_hear_the_browser_come_back() {
    for which in ["codex", "antigravity"] {
        let name = format!("openherd-test-{which}");
        let mut answer = String::new();
        let ran = really(&name, how(which).here, |line| {
            let Some(link) = browser::link(line).filter(|_| answer.is_empty()) else {
                return;
            };
            let port = browser::port_in(&link).unwrap();
            let _carried = crate::port::carry(port, &name, port).unwrap();
            let (_, back) = link.split_once(&format!("%3A{port}")).unwrap();
            let back = back.split('&').next().unwrap().replace("%2F", "/");
            let state = link.split('&').find(|p| p.starts_with("state=")).unwrap();
            let mut conn = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let ask = format!(
                "GET {back}?error=access_denied&{state} HTTP/1.1\r\nHost: localhost:{port}\r\n\
                 Connection: close\r\n\r\n"
            );
            std::io::Write::write_all(&mut conn, ask.as_bytes()).unwrap();
            std::io::Read::read_to_string(&mut conn, &mut answer).unwrap();
        });
        assert!(
            answer.starts_with("HTTP/1.1 "),
            "{which}: {answer} {}",
            ran.stderr
        );
        assert!(!ran.ok(), "{which}: it was refused");
    }
}

/// With real Docker, as above: each app's own page to enter a code on, and its code, which here
/// nobody enters.
#[test]
#[ignore = "needs Docker, and an image like the box's with the apps in it: OPENHERD_TEST_IMAGE"]
fn the_apps_own_codes_are_read() {
    for (which, way) in [
        ("codex", how("codex").elsewhere),
        ("copilot", how("copilot").here),
        ("grok", how("grok").here),
    ] {
        let name = format!("openherd-test-code-{which}");
        let (mut link, mut code) = (None, None);
        really(&name, way, |line| {
            link = link.take().or_else(|| browser::link(line));
            code = code.take().or_else(|| browser::code(line));
            if link.is_some() && code.is_some() {
                crate::run::sh(&["docker", "rm", "-f", &name]);
            }
        });
        assert!(link.is_some() && code.is_some(), "{which}: {link:?}");
    }
}
