//! `openherd login`: signing in to an agent's service, or GitHub, for the gate. A CLI signs in
//! with its own command in a throwaway container from the box's image, which reaches the internet
//! and holds none of the person's files; the runner keeps what it saved.

use std::fs;
use std::path::{Path, PathBuf};

use super::claude::{claude_login, paste_key};
use super::github::login_github;
use super::keys::private_dirs;
use super::{AGY_LOGIN, GROK_LOGIN, tell};
use crate::fail::stop;
use crate::paths::{path, tty, write_private};
use crate::run::{IMAGE, sh};

/// What `login` signs in to.
pub(super) const WHICH: [&str; 7] = [
    "claude",
    "codex",
    "antigravity",
    "grok",
    "copilot",
    "opencode",
    "github",
];

/// A sign-in that runs the CLI's own command in a throwaway container.
pub(super) struct CliSignIn {
    /// The CLI's id.
    pub(super) which: &'static str,
    /// Its name, for the person.
    pub(super) title: &'static str,
    /// What runs in the container (with `sh -c`), with the person's terminal.
    pub(super) script: &'static str,
    /// What runs there instead for a browser on this computer, if the CLI's sign-in comes back to
    /// it by itself ([`super::browser::sign_in`]): it writes the link to open.
    pub(super) browser: Option<&'static str>,
    /// What it saves in `~/out`.
    pub(super) got: &'static str,
    /// Where the gate keeps it, in `state/secrets/`.
    pub(super) keep: &'static str,
}

/// The sign-ins that run in a container: what each runs, what it saves in `~/out`, and where the
/// gate keeps it. Antigravity's and Grok Build's then run the runner's own helper there
/// (`openherd signin-helper`, in the box's image).
pub(super) const SIGN_INS: [CliSignIn; 4] = [
    CliSignIn {
        which: "codex",
        title: "Codex",
        script: "codex login --device-auth && cp ~/.codex/auth.json ~/out/",
        // Codex's usual sign-in: the one by code needs a ChatGPT setting that's off at first. The
        // container has no browser to open, and stays a moment for the last page to get through.
        browser: Some(
            "BROWSER=true timeout 900 codex login && cp ~/.codex/auth.json ~/out/ && sleep 1",
        ),
        got: "auth.json",
        keep: "codex_login.json",
    },
    CliSignIn {
        which: "copilot",
        title: "Copilot",
        // A key that lasts: gh's usual one lasts 8 hours, and nothing refreshes it once this
        // container is gone.
        script: "gh auth login --no-expiring --hostname github.com --git-protocol https --web && \
                 gh auth token > ~/out/token",
        browser: None,
        got: "token",
        keep: super::COPILOT_LOGIN,
    },
    CliSignIn {
        which: "antigravity",
        title: "Antigravity",
        script: "AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 agy login --no-browser && \
                 /usr/local/bin/openherd signin-helper keep-antigravity",
        browser: None,
        got: "login.json",
        keep: AGY_LOGIN,
    },
    CliSignIn {
        which: "grok",
        title: "Grok Build",
        script: "grok login --device-auth && /usr/local/bin/openherd signin-helper keep-grok",
        browser: None,
        got: "login.json",
        keep: GROK_LOGIN,
    },
];

/// How a sign-in container runs: on Docker's own network, with no powers but dropping to the
/// agent's user.
const LOCKED: [&str; 12] = [
    "--network",
    "bridge",
    "--cap-drop",
    "ALL",
    "--cap-add",
    "SETUID",
    "--cap-add",
    "SETGID",
    "--security-opt",
    "no-new-privileges",
    "-e",
    "LANG=C.UTF-8",
];

/// Signs in to an agent's service, or GitHub (`which`), for the gate: its key never enters the
/// box.
pub(crate) fn login(which: &str) -> anyhow::Result<()> {
    crate::ui::hold(|| sign_in(which))
}

/// Signs in, with the checklist's spinner paused.
fn sign_in(which: &str) -> anyhow::Result<()> {
    if !WHICH.contains(&which) {
        return Err(stop!(
            "Sign in to what? openherd login claude, codex, antigravity, grok, copilot, \
             opencode or github"
        ));
    }
    private_dirs()?;
    if which == "github" {
        // A code to enter on github.com: nothing to type here.
        return login_github();
    }
    if !tty() && !in_browser(which) {
        return Err(stop!("Sign in from a terminal: openherd login {which}"));
    }
    if which != "opencode"
        && let Some(problem) = crate::sandbox::docker_problem()
    {
        return Err(stop!("{problem}"));
    }
    match which {
        "claude" => claude_login(),
        "opencode" => paste_key(which),
        _ => SIGN_INS
            .iter()
            .find(|s| s.which == which)
            .map_or_else(|| paste_key(which), cli_sign_in),
    }
}

/// Whether the whole sign-in is in the person's browser, here: it needs no terminal.
fn in_browser(which: &str) -> bool {
    let by_browser = |s: &CliSignIn| s.which == which && s.browser.is_some();
    (which == "claude" || SIGN_INS.iter().any(by_browser)) && !super::browser::elsewhere()
}

/// Runs a CLI's own sign-in in its container, and keeps what it saved, for the gate.
pub(super) fn cli_sign_in(how: &CliSignIn) -> anyhow::Result<()> {
    if how.which == "antigravity" {
        tell(
            "Antigravity's Google sign-in starts: open the link it shows, sign in, then paste \
             the code Google gives you. It waits 5 minutes.",
        );
    }
    let out = sign_in_dir()?;
    let kept = keep_what_it_saved(how, &out);
    let _ = fs::remove_dir_all(&out); // a throwaway folder
    kept?;
    tell(&format!("{} is signed in, for the gate only.", how.title));
    Ok(())
}

/// Runs the sign-in with `out` as its `~/out`, and keeps what it saved there.
fn keep_what_it_saved(how: &CliSignIn, out: &Path) -> anyhow::Result<()> {
    match how.browser {
        Some(script) if !super::browser::elsewhere() => {
            super::browser::sign_in(how.which, how.title, script, out)?;
        }
        _ => {
            signin_box(how.which, &["sh", "-c", how.script], Some(out))?;
        }
    }
    let got = fs::read_to_string(out.join(how.got)).unwrap_or_default();
    if got.is_empty() {
        return Err(stop!(
            "The sign-in didn't finish. Try again: openherd login {}",
            how.which
        ));
    }
    write_private(&path(&["secrets", how.keep]), &got)?;
    // The gate's refreshed copy of the old sign-in, if there's one.
    let _ = fs::remove_file(path(&["keys", how.keep]));
    Ok(())
}

/// Runs `app`'s own sign-in in a throwaway container from the box's image: it reaches the
/// internet, and holds none of the person's files. `out` is a folder of this computer it may
/// write. Its exit code.
pub(super) fn signin_box(app: &str, cmd: &[&str], out: Option<&Path>) -> anyhow::Result<i32> {
    ready(app)?;
    let term = std::env::var("TERM")
        .ok()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "xterm-256color".into());
    let term = format!("TERM={term}");
    let name = container_name();
    let args = container(&name, &["-it", "-e", &term], out, cmd);
    let code = interactive(&args.iter().map(String::as_str).collect::<Vec<_>>());
    sh(&["docker", "rm", "-f", &name]);
    code
}

/// Makes sure the box's image is there, with `app`'s CLI in it.
pub(super) fn ready(app: &str) -> anyhow::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    crate::sandbox::build(Some(app), false)?;
    Ok(())
}

/// A sign-in container's name, its own: two sign-ins at once don't collide.
pub(super) fn container_name() -> String {
    format!("openherd-signin-{}", std::process::id())
}

/// The command that runs `cmd` in a throwaway container, with Docker's `flags` for it, and `out`
/// as its `~/out`.
pub(super) fn container(
    name: &str,
    flags: &[&str],
    out: Option<&Path>,
    cmd: &[&str],
) -> Vec<String> {
    let mut args = vec!["docker", "run", "--rm", "--name", name];
    args.extend(flags);
    args.extend(LOCKED);
    let mount = out.map(|o| format!("{}:/home/agent/out", o.display()));
    if let Some(mount) = &mount {
        args.extend(["-v", mount]);
    }
    args.push(IMAGE);
    args.extend(cmd);
    args.into_iter().map(String::from).collect()
}

/// Hands this terminal to a program until it ends: its exit code. In tests, the program is the
/// test's stand-in (`run::with_fake`).
fn interactive(args: &[&str]) -> anyhow::Result<i32> {
    if cfg!(test) {
        Ok(sh(args).code)
    } else {
        crate::run::hand_over(args, &[])
    }
}

/// A folder the sign-in container may write, inside the runner's private secrets folder.
pub(super) fn sign_in_dir() -> anyhow::Result<PathBuf> {
    let id: String = uuid::Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(8)
        .collect();
    let out = path(&["secrets", &format!("login-{id}")]);
    fs::create_dir(&out)?;
    // The container's user writes here; the folder around it is private.
    #[cfg(unix)]
    fs::set_permissions(&out, std::os::unix::fs::PermissionsExt::from_mode(0o777))?;
    Ok(out)
}
