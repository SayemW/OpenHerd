//! A CLI's sign-in in the person's browser, run in its throwaway container: the link it writes
//! opens in the person's browser here, and the port on this computer that the service sends that
//! browser back to, which the link names, is carried into the container while the sign-in runs.

use std::path::Path;

use super::login::{container, container_name, ready};
use super::{tell, webbrowser_open};
use crate::fail::stop;
use crate::port::Carried;
use crate::run::{last_chars, sh, sh_lines};

/// Whether the person's browser may be on another computer than this one, over SSH or on a Linux
/// with no screen: it couldn't come back to a port here.
pub(super) fn elsewhere() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let screen = has("DISPLAY") || has("WAYLAND_DISPLAY");
    has("SSH_CONNECTION") || (cfg!(target_os = "linux") && !screen)
}

/// Signs in to the service of `which`, called `title`, in the person's browser. `script` runs in the
/// container (with `sh -c`), with `out` as its `~/out`, and writes the link to open.
pub(super) fn sign_in(which: &str, title: &str, script: &str, out: &Path) -> anyhow::Result<()> {
    ready(which)?;
    let name = container_name();
    let args = container(&name, &[], Some(out), &["sh", "-c", script]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut carried: Option<anyhow::Result<Carried>> = None;
    let ran = sh_lines(&args, |link| {
        if carried.is_some() || !link.starts_with("https://") {
            return;
        }
        let way_back = carry_back(link, &name);
        if way_back.is_ok() {
            tell(&format!(
                "Sign in to {title} in your browser, which opens now. If it doesn't, open this \
                 link:\n\n{link}\n\nThis goes on once you've signed in."
            ));
            webbrowser_open(link);
        } else {
            sh(&["docker", "rm", "-f", &name]); // it would wait for a browser that can't come back
        }
        carried = Some(way_back);
    });
    sh(&["docker", "rm", "-f", &name]);
    let why = match carried.transpose() {
        Ok(_) if ran.ok() => return Ok(()),
        Ok(_) => last_chars(&ran.stderr, 300),
        Err(e) => e.to_string(),
    };
    Err(stop!(
        "The sign-in didn't finish. Try again: openherd login {which}\n{why}"
    ))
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

/// The port of `localhost` in a sign-in's link, where the service sends the browser back to.
pub(super) fn port_in(link: &str) -> Option<u16> {
    let (_, rest) = link
        .split_once("localhost%3A")
        .or_else(|| link.split_once("localhost:"))?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}
