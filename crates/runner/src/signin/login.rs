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
use crate::smol;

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
    /// How it goes with the person's browser on this computer.
    pub(super) here: Way,
    /// How it goes with their browser on another one ([`super::browser::elsewhere`]).
    pub(super) elsewhere: Way,
    /// What it saves in `~/out`.
    pub(super) got: &'static str,
    /// Where the gate keeps it, in `state/secrets/`.
    pub(super) keep: &'static str,
}

/// How the person signs in, with what runs in the container for it (with `sh -c`).
#[derive(Debug, Clone, Copy)]
pub(super) enum Way {
    /// On a page in their browser, which comes back to a port of this computer by itself.
    Page(&'static str),
    /// On a page where they enter the code that the CLI shows.
    Code(&'static str),
    /// On a page that gives them a code, which they paste into the terminal.
    Paste(&'static str),
}

/// Copilot's sign-in, with a key that lasts: gh's usual one lasts 8 hours, and nothing refreshes
/// it once the container is gone.
const COPILOT: Way = Way::Code(
    "timeout 900 gh auth login --no-expiring --hostname github.com --git-protocol https --web && \
     gh auth token > ~/out/token",
);

/// Grok Build's sign-in.
const GROK: Way = Way::Code(
    "timeout 900 grok login --device-auth && /usr/local/bin/openherd signin-helper keep-grok",
);

/// The sign-ins that run in a container: how each goes, what it saves in `~/out`, and where the
/// gate keeps it. Antigravity's and Grok Build's then run the runner's own helper there
/// (`openherd signin-helper`, in the box's image). A page that comes back needs the container a
/// moment longer, for its last answer to get through.
pub(super) const SIGN_INS: [CliSignIn; 4] = [
    CliSignIn {
        which: "codex",
        title: "Codex",
        // The one by code needs a ChatGPT setting that's off at first.
        here: Way::Page(
            "BROWSER=true timeout 900 codex login && cp ~/.codex/auth.json ~/out/ && sleep 1",
        ),
        elsewhere: Way::Code(
            "timeout 900 codex login --device-auth && cp ~/.codex/auth.json ~/out/",
        ),
        got: "auth.json",
        keep: "codex_login.json",
    },
    CliSignIn {
        which: "copilot",
        title: "Copilot",
        here: COPILOT,
        elsewhere: COPILOT,
        got: "token",
        keep: super::COPILOT_LOGIN,
    },
    CliSignIn {
        which: "antigravity",
        title: "Antigravity",
        // It takes a computer with a screen for one with a browser.
        here: Way::Page(
            "DISPLAY=:0 AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 timeout 900 agy login && \
             /usr/local/bin/openherd signin-helper keep-antigravity && sleep 1",
        ),
        elsewhere: Way::Paste(
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 agy login --no-browser && \
             /usr/local/bin/openherd signin-helper keep-antigravity",
        ),
        got: "login.json",
        keep: AGY_LOGIN,
    },
    CliSignIn {
        which: "grok",
        title: "Grok Build",
        here: GROK,
        elsewhere: GROK,
        got: "login.json",
        keep: GROK_LOGIN,
    },
];

impl CliSignIn {
    /// How it goes now.
    fn way(&self) -> Way {
        if super::browser::elsewhere() {
            self.elsewhere
        } else {
            self.here
        }
    }
}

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
    if !tty() && types(which) {
        return Err(stop!(
            "{which}'s sign-in needs something typed. Run it in a terminal: openherd login {which}"
        ));
    }
    if which != "opencode"
        && let Some(problem) = crate::sandbox::docker_problem()
    {
        return Err(stop!("{problem}"));
    }
    match SIGN_INS.iter().find(|s| s.which == which) {
        Some(how) => cli_sign_in(how, how.way()),
        None if which == "claude" => claude_login(),
        None => paste_key(which),
    }
}

/// Whether the person types something in the terminal to sign in: a code their browser gave them,
/// or a key.
fn types(which: &str) -> bool {
    match SIGN_INS.iter().find(|s| s.which == which) {
        Some(how) => matches!(how.way(), Way::Paste(_)),
        None => which != "claude" || super::browser::elsewhere(),
    }
}

/// Runs a CLI's own sign-in in its container, the way it goes here, and keeps what it saved, for
/// the gate.
pub(super) fn cli_sign_in(how: &CliSignIn, way: Way) -> anyhow::Result<()> {
    let out = sign_in_dir()?;
    let kept = run_it(how, way, &out).and_then(|()| keep_what_it_saved(how, &out));
    let _ = fs::remove_dir_all(&out); // a throwaway folder
    kept?;
    tell(&format!("{} is signed in, for the gate only.", how.title));
    Ok(())
}

/// Runs the sign-in with `out` as its `~/out`.
fn run_it(how: &CliSignIn, way: Way, out: &Path) -> anyhow::Result<()> {
    let CliSignIn { which, title, .. } = how;
    match way {
        Way::Page(script) => super::browser::by_page(which, title, script, out),
        Way::Code(script) => super::browser::by_code(which, title, script, out),
        Way::Paste(script) => {
            tell(&format!(
                "{title}'s sign-in starts: open the link it shows, sign in, then paste the code \
                 you get there. It waits 5 minutes."
            ));
            signin_box(which, &["sh", "-c", script], Some(out)).map(|_| ())
        }
    }
}

/// Keeps what the sign-in saved in `out`, for the gate.
fn keep_what_it_saved(how: &CliSignIn, out: &Path) -> anyhow::Result<()> {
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
    let args = begin(&name, &["-it", "-e", &term], out, cmd)?;
    let code = interactive(&args.iter().map(String::as_str).collect::<Vec<_>>());
    take_away(&name);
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

/// What the names of the sign-ins' containers start with.
pub(crate) const SIGN_IN: &str = "openherd-signin-";

/// A sign-in container's name, its own: two sign-ins at once don't collide.
pub(super) fn container_name() -> String {
    format!("{SIGN_IN}{}", std::process::id())
}

/// The command that runs `cmd` for a sign-in, with `flags` as Docker's and `out` as its `~/out`: in
/// a container of its own, or on smolvm in a machine of its own, which is started here.
pub(super) fn begin(
    name: &str,
    flags: &[&str],
    out: Option<&Path>,
    cmd: &[&str],
) -> anyhow::Result<Vec<String>> {
    if !smol::on() {
        return Ok(container(name, flags, out, cmd));
    }
    smol::start_sign_in(name, out)?;
    let exec = [
        &["docker", "exec"],
        flags,
        &["-u", "agent", "-w", "/home/agent", name],
    ];
    let all = exec.concat().into_iter().chain(cmd.iter().copied());
    Ok(all.map(String::from).collect())
}

/// Takes a sign-in's container (or machine) away.
pub(super) fn take_away(name: &str) {
    if smol::on() {
        smol::remove_sign_in(name);
    } else {
        sh(&["docker", "rm", "-f", name]);
    }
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
