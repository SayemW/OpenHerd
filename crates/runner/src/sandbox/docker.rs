//! Docker on this computer: whether it's there and runs, starting Docker Desktop (or Colima) when
//! it doesn't, and whether a container runs.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::run::{Out, sh};
use crate::ui;

/// How long to wait for Docker that's starting.
const DOCKER_START: Duration = Duration::from_secs(180);
/// How often to ask whether it runs yet.
const DOCKER_LOOK: Duration = Duration::from_secs(3);

/// What's wrong with Docker here, for the person, or None.
pub(crate) fn docker_problem() -> Option<String> {
    let info = sh(&["docker", "info"]);
    if info.ok() {
        return None;
    }
    problem(on_path("docker"), &info, cfg!(target_os = "linux"))
}

/// What's wrong with Docker, from whether it's installed and what `docker info` did, on Linux or
/// elsewhere.
pub(super) fn problem(installed: bool, info: &Out, linux: bool) -> Option<String> {
    if !installed {
        let how = if linux {
            "run: curl -fsSL https://get.docker.com | sh"
        } else {
            "install Docker Desktop (https://www.docker.com/products/docker-desktop)"
        };
        return Some(format!(
            "Docker isn't installed: {how}, start it, and try again."
        ));
    }
    if info.ok() {
        return None;
    }
    let said = info.stderr.to_lowercase();
    if cfg!(windows) && said.contains("access is denied") {
        return Some(
            "Docker Desktop runs, but your user may not use it. Add your user to the \
             docker-users group, sign out and back in, and try again."
                .into(),
        );
    }
    if said.contains("permission denied") {
        return Some(
            "Docker is installed, but your user may not use it. Run: sudo usermod -aG docker \
             $USER, then log out and back in, and try again."
                .into(),
        );
    }
    Some(if linux {
        "Docker isn't running. Start it (sudo systemctl start docker) and try again.".into()
    } else {
        "Docker isn't running. Start Docker Desktop, wait until it says it's running, and try \
         again."
            .into()
    })
}

/// What's wrong with Docker, or None. Docker Desktop (or Colima) that isn't running is started,
/// and waited for, up to 3 minutes.
pub(crate) fn wait_for_docker() -> Option<String> {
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
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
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

/// The command that starts Docker here, or None: Docker Desktop on a Mac or Windows, or Colima on
/// a Mac without it.
pub(super) fn docker_starter() -> Option<Vec<String>> {
    let words = |w: &[&str]| w.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    if cfg!(target_os = "macos") {
        if Path::new("/Applications/Docker.app").is_dir() {
            return Some(words(&["open", "-a", "Docker"]));
        }
        return on_path("colima").then(|| words(&["colima", "start"]));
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

/// Whether the container runs.
pub(crate) fn running(container: &str) -> bool {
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
