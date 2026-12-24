//! A CLI's sign-in in the person's browser, run in its throwaway container, with nothing to type
//! in a terminal. The link it writes opens in the person's browser. Then either the service sends
//! that browser back to a port on this computer, which the link names and which is carried into the
//! container while the sign-in runs, or the person enters the code the CLI wrote.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::claude::CODES;
use super::login::{container, container_name, ready};
use super::{tell, webbrowser_open};
use crate::fail::stop;
use crate::port::Carried;
use crate::run::{Out, last_chars, sh, sh_lines};

/// A link in what a CLI writes.
static LINK: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"https://\S+").ok());
/// A code to enter on a page: `ABCD-1234`, or one longer in its second half (Codex's).
static CODE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b[A-Z0-9]{4}-[A-Z0-9]{4,5}\b").ok());

/// The first match of `re` in `line`, its colors aside.
fn first(re: &LazyLock<Option<Regex>>, line: &str) -> Option<String> {
    let line = CODES.as_ref()?.replace_all(line, " ");
    re.as_ref()?.find(&line).map(|m| m.as_str().to_string())
}

/// The link in a line that a CLI wrote.
pub(super) fn link(line: &str) -> Option<String> {
    first(&LINK, line)
}

/// The code in a line that a CLI wrote.
pub(super) fn code(line: &str) -> Option<String> {
    first(&CODE, line)
}

/// Whether the person's browser may be on another computer than this one, over SSH or on a Linux
/// with no screen: it couldn't come back to a port here.
pub(super) fn elsewhere() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let screen = has("DISPLAY") || has("WAYLAND_DISPLAY");
    has("SSH_CONNECTION") || (cfg!(target_os = "linux") && !screen)
}

/// Runs `script` in the sign-in container called `name` (with `sh -c`), with `out` as its `~/out`,
/// and gives `each` every line it writes.
fn run(name: &str, script: &str, out: &Path, each: impl FnMut(&str)) -> Out {
    let args = container(name, &[], Some(out), &["sh", "-c", script]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = sh_lines(&args, each);
    sh(&["docker", "rm", "-f", name]);
    ran
}

/// Says that the sign-in to the service of `which` didn't finish, and why.
fn unfinished(which: &str, why: &str) -> anyhow::Error {
    stop!("The sign-in didn't finish. Try again: openherd login {which}\n{why}")
}

/// Signs in to the service of `which`, called `title`, on a page in the person's browser, which
/// comes back to this computer. `script` writes the link to open, and saves what it got in `out`.
pub(super) fn by_page(which: &str, title: &str, script: &str, out: &Path) -> anyhow::Result<()> {
    ready(which)?;
    let name = container_name();
    let mut carried: Option<anyhow::Result<Carried>> = None;
    let ran = run(&name, script, out, |line| {
        let (None, Some(link)) = (&carried, link(line)) else {
            return;
        };
        let way_back = carry_back(&link, &name);
        if way_back.is_ok() {
            tell(&format!(
                "Sign in to {title} in your browser, which opens now. If it doesn't, open this \
                 link:\n\n{link}\n\nThis goes on once you've signed in."
            ));
            webbrowser_open(&link);
        } else {
            sh(&["docker", "rm", "-f", &name]); // it would wait for a browser that can't come back
        }
        carried = Some(way_back);
    });
    match carried.transpose() {
        Ok(_) if ran.ok() => Ok(()),
        Ok(_) => Err(unfinished(which, &last_chars(&ran.stderr, 300))),
        Err(e) => Err(unfinished(which, &e.to_string())),
    }
}

/// Signs in to the service of `which`, called `title`, on a page where the person enters a code.
/// `script` writes the page's link and the code, in any order, and saves what it got in `out`.
pub(super) fn by_code(which: &str, title: &str, script: &str, out: &Path) -> anyhow::Result<()> {
    ready(which)?;
    let (mut page, mut entered) = (None, None);
    let mut told = false;
    let ran = run(&container_name(), script, out, |line| {
        page = page.take().or_else(|| link(line));
        entered = entered.take().or_else(|| code(line));
        if let (false, Some(page), Some(code)) = (told, &page, &entered) {
            tell(&format!(
                "Sign in to {title}: open {page} and enter the code {code}.\nThis goes on once \
                 you've signed in."
            ));
            webbrowser_open(page);
            told = true;
        }
    });
    if ran.ok() {
        return Ok(());
    }
    Err(unfinished(which, &last_chars(&ran.stderr, 300)))
}

/// Carries the port of this computer that `link` sends the browser back to into the container
/// `name`, while the answer is held.
fn carry_back(link: &str, name: &str) -> anyhow::Result<Carried> {
    let Some(port) = port_in(link) else {
        return Err(stop!("Its link names no port to come back to."));
    };
    // In tests, any free port: the real one may be taken.
    let here = if cfg!(test) { 0 } else { port };
    crate::port::carry(here, name, port).map_err(|e| {
        stop!(
            "It comes back to port {port} on this computer, and that can't be opened ({e}). \
             Another sign-in may be open: close it first."
        )
    })
}

/// The port of this computer in a sign-in's link, where the service sends the browser back to.
pub(super) fn port_in(link: &str) -> Option<u16> {
    static BACK: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?:localhost|127\.0\.0\.1)(?::|%3A)(\d+)").ok());
    BACK.as_ref()?.captures(link)?[1].parse().ok()
}
