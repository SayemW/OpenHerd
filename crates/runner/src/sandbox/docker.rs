//! Docker on this computer: whether it's there and runs, starting it (Colima or Docker Desktop)
//! when it doesn't, and whether a container runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::fail::stop;
use crate::run::{Out, sh};
use crate::ui;

/// How long to wait for Docker that's starting.
const DOCKER_START: Duration = Duration::from_secs(180);
/// How often to ask whether it runs yet.
const DOCKER_LOOK: Duration = Duration::from_secs(3);

/// How it says that this command may not use Docker.
const NOT_ALLOWED: &str = "openherd isn't allowed to use Docker here";

/// Whether Docker is on this computer: OpenHerd's own in WSL, or a `docker` command.
pub(crate) fn installed() -> bool {
    crate::smol::on() || crate::engine::ours() || on_path("docker")
}

/// What's wrong with Docker here (or smolvm, where the sandbox runs on it), for the person, or
/// None.
pub(crate) fn docker_problem() -> Option<String> {
    if crate::smol::on() {
        return crate::smol::problem();
    }
    let info = sh(&["docker", "info"]);
    if info.ok() {
        return None;
    }
    problem(installed(), &info, Host::here())
}

/// Stops a command that may not use Docker here, with what to do: from there, everything would
/// look stopped.
pub(crate) fn may_use_docker() -> anyhow::Result<()> {
    match docker_problem() {
        Some(problem) if problem.starts_with(NOT_ALLOWED) => Err(stop!("{problem}")),
        _ => Ok(()),
    }
}

/// Where Docker runs, for what to say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Host {
    /// Linux, with Docker Engine.
    Linux,
    /// A Mac: Colima (OpenHerd's own, say) or Docker Desktop.
    Mac,
    /// Windows, with Docker Desktop.
    Windows,
    /// Windows, with OpenHerd's own Docker in WSL.
    Wsl,
}

impl Host {
    /// This computer's.
    pub(super) fn here() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if crate::engine::ours() {
            Self::Wsl
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Mac
        }
    }
}

/// What's wrong with Docker, from whether it's installed and what `docker info` did, here.
pub(super) fn problem(installed: bool, info: &Out, host: Host) -> Option<String> {
    if !installed {
        let how = match host {
            Host::Linux => "run: curl -fsSL https://get.docker.com | sh, start it,",
            Host::Mac => {
                "run OpenHerd's installer again, which sets it up: curl -fsSL \
                 https://openherd.ai/run.sh | OPENHERD_DOCKER=colima sh,"
            }
            Host::Windows | Host::Wsl => {
                "run OpenHerd's installer again, which sets it up: irm https://openherd.ai/run.ps1 \
                 | iex,"
            }
        };
        return Some(format!("Docker isn't installed: {how} and try again."));
    }
    if info.ok() {
        return None;
    }
    let said = info.stderr.to_lowercase();
    if host == Host::Windows && said.contains("access is denied") {
        return Some(
            "Docker Desktop runs, but your user may not use it. Add your user to the \
             docker-users group, sign out and back in, and try again."
                .into(),
        );
    }
    if said.contains("permission denied") || said.contains("operation not permitted") {
        let sandboxed = format!(
            "{NOT_ALLOWED}. If an app runs this command in a sandbox, run it outside that sandbox."
        );
        return Some(match host {
            Host::Linux => format!(
                "{sandboxed} If not, run: sudo usermod -aG docker $USER, then log out and back in, \
                 and try again."
            ),
            _ => sandboxed,
        });
    }
    Some(match host {
        Host::Linux => {
            "Docker isn't running. Start it (sudo systemctl start docker) and try again.".into()
        }
        Host::Windows => "Docker isn't running. Start Docker Desktop, wait until it says it's \
                          running, and try again."
            .into(),
        Host::Wsl => format!(
            "Docker isn't running: OpenHerd's, in WSL ({}). Run OpenHerd's installer again, \
             which starts it and says what's wrong: irm https://openherd.ai/run.ps1 | iex",
            crate::run::last_chars(&info.stderr, 300)
        ),
        Host::Mac => "Docker isn't running. Start it (colima start, or Docker Desktop), wait \
                      until it runs, and try again."
            .into(),
    })
}

/// Makes sure Docker runs, for a command that needs it: one that isn't running is started, and
/// waited for, up to 3 minutes. Else what's wrong with it, for the person.
pub(crate) fn need_docker() -> anyhow::Result<()> {
    wait_for_docker().map_or(Ok(()), |problem| Err(stop!("{problem}")))
}

/// What's wrong with Docker, or None. Docker that isn't running is started, and waited for.
fn wait_for_docker() -> Option<String> {
    let problem = docker_problem()?;
    let starter = if problem.contains("isn't running") {
        docker_starter()
    } else {
        None
    };
    let Some((program, args)) = starter.as_ref().and_then(|s| s.split_first()) else {
        return Some(problem);
    };
    ui::say("Starting Docker. This carries on by itself once it runs.");
    let mut start = Command::new(program);
    if let Some(dirs) = starter_path() {
        start.env("PATH", dirs);
    }
    start
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // On Windows it outlives this terminal: OpenHerd's Docker in WSL runs as long as it does.
    #[cfg(windows)]
    crate::listen::on_its_own(&mut start);
    let child = start.spawn();
    if let Ok(mut child) = child {
        // It may run on after this (Colima does): reaped whenever it ends.
        std::thread::spawn(move || child.wait());
    }
    let deadline = Instant::now() + DOCKER_START;
    while Instant::now() < deadline {
        std::thread::sleep(DOCKER_LOOK);
        if sh(&["docker", "info"]).ok() {
            return None;
        }
    }
    Some(problem)
}

/// Where OpenHerd's installer puts Docker on a Mac without it: Colima, Lima and Docker's command.
fn our_docker() -> PathBuf {
    crate::paths::base().join("docker").join("bin")
}

/// Stops the Colima that OpenHerd's installer set up, once the sandbox no longer needs it, unless
/// something else runs in it: it holds memory. Docker that's the person's own stays as it is.
pub(crate) fn rest_docker() {
    let colima = our_docker().join("colima");
    // That Docker, and not the one the person may use otherwise.
    let others = crate::run::sh(&["docker", "--context", "colima", "ps", "-q"]);
    if !colima.is_file() || !others.ok() || !others.stdout.trim().is_empty() {
        return;
    }
    let mut stop = Command::new(colima);
    if let Some(dirs) = starter_path() {
        stop.env("PATH", dirs);
    }
    let quiet = || Stdio::null();
    let _ = stop
        .arg("stop")
        .stdin(quiet())
        .stdout(quiet())
        .stderr(quiet())
        .status();
}

/// The PATH for what starts Docker: OpenHerd's own Colima's folder first, where its Lima is, when
/// there is one.
pub(crate) fn starter_path() -> Option<std::ffi::OsString> {
    let ours = our_docker();
    if !ours.is_dir() {
        return None;
    }
    let rest = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(ours).chain(std::env::split_paths(&rest))).ok()
}

/// The command that starts Docker here, or None: on a Mac, as `mac_starter` chooses; on Windows,
/// OpenHerd's Docker in WSL when it's the one used, else Docker Desktop.
pub(super) fn docker_starter() -> Option<Vec<String>> {
    if cfg!(target_os = "macos") {
        let context = sh(&["docker", "context", "show"]).stdout;
        let ours = our_docker().join("colima");
        return mac_starter(&Mac {
            context: context.trim(),
            ours: ours.is_file().then_some(ours.as_path()),
            desktop: Path::new("/Applications/Docker.app").is_dir(),
            colima: on_path("colima"),
        });
    }
    if crate::engine::ours() {
        return Some(crate::engine::starter(&crate::paths::state()));
    }
    if cfg!(windows) {
        let programs = std::env::var_os("ProgramFiles")
            .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from);
        let exe = programs
            .join("Docker")
            .join("Docker")
            .join("Docker Desktop.exe");
        return exe
            .exists()
            .then(|| vec![exe.to_string_lossy().into_owned()]);
    }
    None
}

/// A Mac's Dockers, for `mac_starter`.
pub(super) struct Mac<'a> {
    /// The `docker` command's context: colima, desktop-linux, or default (Colima, stopping,
    /// takes its own away).
    pub(super) context: &'a str,
    /// The Colima OpenHerd's installer set up, if there is one.
    pub(super) ours: Option<&'a Path>,
    /// Whether Docker Desktop is installed.
    pub(super) desktop: bool,
    /// Whether a Colima is on the PATH.
    pub(super) colima: bool,
}

/// What starts Docker on a Mac: the one the `docker` command is set to use, Colima or Docker
/// Desktop; else OpenHerd's own Colima, then Docker Desktop, then another Colima.
pub(super) fn mac_starter(mac: &Mac) -> Option<Vec<String>> {
    let colima = || {
        let program = mac
            .ours
            .map_or_else(|| "colima".into(), |p| p.to_string_lossy().into_owned());
        (mac.ours.is_some() || mac.colima).then(|| vec![program, "start".into()])
    };
    let desktop = || {
        mac.desktop
            .then(|| vec!["open".into(), "-a".into(), "Docker".into()])
    };
    let colima_first =
        mac.context.starts_with("colima") || (mac.ours.is_some() && mac.context != "desktop-linux");
    if colima_first {
        colima().or_else(desktop)
    } else {
        desktop().or_else(colima)
    }
}

/// Whether the container runs.
pub(crate) fn running(container: &str) -> bool {
    if crate::smol::on() {
        return crate::smol::running(container);
    }
    sh(&["docker", "inspect", "-f", "{{.State.Running}}", container])
        .stdout
        .trim()
        == "true"
}

/// Whether `program` is on this computer's PATH.
pub(super) fn on_path(program: &str) -> bool {
    let Some(dirs) = std::env::var_os("PATH") else {
        return false;
    };
    let names: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into())
            .split(';')
            .map(|ext| format!("{program}{}", ext.to_lowercase()))
            .chain([program.to_string()])
            .collect()
    } else {
        vec![program.to_string()]
    };
    std::env::split_paths(&dirs).any(|dir| names.iter().any(|n| dir.join(n).is_file()))
}
