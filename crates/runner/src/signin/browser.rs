//! A CLI's sign-in in the person's browser, run in its throwaway container: the link it writes
//! opens in the person's browser here, and the port on this computer that the service sends that
//! browser back to is carried into the container while the sign-in runs.

use std::path::Path;

use super::login::{Browser, CliSignIn, container, container_name, ready};
use super::{tell, webbrowser_open};
use crate::fail::stop;
use crate::run::{last_chars, sh, sh_lines};

/// Whether the person's browser may be on another computer than this one, over SSH or on a Linux
/// with no screen: it couldn't come back to a port here.
pub(super) fn elsewhere() -> bool {
    let has = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let screen = has("DISPLAY") || has("WAYLAND_DISPLAY");
    has("SSH_CONNECTION") || (cfg!(target_os = "linux") && !screen)
}

/// Signs in to `how`'s service in the person's browser, with `out` as the container's `~/out`.
pub(super) fn sign_in(how: &CliSignIn, browser: &Browser, out: &Path) -> anyhow::Result<()> {
    ready(how.which)?;
    let name = container_name();
    // In tests, any free port: the real one may be taken.
    let here = if cfg!(test) { 0 } else { browser.back };
    let carried = crate::port::carry(here, &name, browser.back).map_err(|e| {
        stop!(
            "The sign-in comes back to port {here} on this computer, and that can't be opened \
             ({e}). Another {} sign-in may be open: close it, then try again: openherd login {}",
            how.title,
            how.which
        )
    })?;
    let mut opened = false;
    let args = container(&name, &[], Some(out), &["sh", "-c", browser.script]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ran = sh_lines(&args, |line| {
        if !opened && line.starts_with("https://") {
            opened = true;
            tell(&format!(
                "Sign in to {} in your browser, which opens now. If it doesn't, open this link:\
                 \n\n{line}\n\nThis goes on once you've signed in.",
                how.title
            ));
            webbrowser_open(line);
        }
    });
    drop(carried);
    sh(&["docker", "rm", "-f", &name]);
    if ran.ok() {
        return Ok(());
    }
    Err(stop!(
        "The sign-in didn't finish. Try again: openherd login {}\n{}",
        how.which,
        last_chars(&ran.stderr, 300)
    ))
}
