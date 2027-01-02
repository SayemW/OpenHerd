//! Which Docker the runner talks to: the `docker` command here (Docker Desktop, Colima, Docker
//! Engine), or, on Windows without Docker Desktop, OpenHerd's own Docker in WSL. That one is a
//! small Linux of its own (`OpenHerd`, which the installer sets up) with Docker Engine in it. It
//! sees none of this computer's drives, only the state folder, and is reached through `wsl.exe`.

use std::path::{Path, PathBuf};

/// OpenHerd's own Linux in WSL.
pub(crate) const DISTRO: &str = "OpenHerd";
/// Where that Linux has the state folder, the one folder of this computer it sees.
pub(crate) const STATE: &str = "/mnt/openherd-state";
/// The program in that Linux that starts its Docker, with the state folder, and runs as long as
/// Docker does: while it runs, WSL keeps that Linux running.
const ENGINE: &str = "/usr/local/bin/openherd-engine";

/// The folder of OpenHerd's Linux in WSL, its disk: the installer puts it there.
pub(crate) fn folder() -> PathBuf {
    crate::paths::base().join("wsl")
}

/// Whether this runner uses OpenHerd's Docker in WSL: on Windows, once the installer set it up.
/// (A test may set one up on any computer, in a home of its own.)
pub(crate) fn ours() -> bool {
    cfg!(any(windows, test)) && folder().join("ext4.vhdx").is_file()
}

/// The command that runs `args` here: a `docker …` command with OpenHerd's Docker in WSL when
/// that's the one used, one for the sandbox on smolvm with that ([`crate::smol`]), any other as
/// it is.
pub(crate) fn command(args: &[&str]) -> Vec<String> {
    if let Some(all) = crate::smol::command(args) {
        return all;
    }
    if args.first() == Some(&"docker") && ours() {
        in_wsl(args, &crate::paths::state())
    } else {
        args.iter().map(ToString::to_string).collect()
    }
}

/// `args` run in OpenHerd's Linux: through `wsl.exe` as its root, with no shell in between, and
/// with each path into `state` (the start of an argument) as that Linux has it.
pub(crate) fn in_wsl(args: &[&str], state: &Path) -> Vec<String> {
    let mut all = wsl();
    all.extend(args.iter().map(|arg| inside(arg, state)));
    all
}

/// `arg`, with a path into `state` it starts with as OpenHerd's Linux has it: a mount's
/// `HOST:INSIDE` too, as Windows paths have no `:` past the drive's.
pub(crate) fn inside(arg: &str, state: &Path) -> String {
    let state = state.to_string_lossy();
    match arg.strip_prefix(state.as_ref()) {
        Some(rest) if rest.is_empty() || rest.starts_with(['\\', '/', ':']) => {
            format!("{STATE}{}", rest.replace('\\', "/"))
        }
        _ => arg.to_string(),
    }
}

/// What starts OpenHerd's Docker: that Linux, then Docker in it, sharing `state` with it (as
/// Windows has it). It runs until Docker stops; one that finds Docker running ends at once.
pub(crate) fn starter(state: &Path) -> Vec<String> {
    let mut all = wsl();
    all.extend([ENGINE.to_string(), state.to_string_lossy().into_owned()]);
    all
}

/// `wsl.exe`, running a program in OpenHerd's Linux as its root.
fn wsl() -> Vec<String> {
    ["wsl.exe", "-d", DISTRO, "-u", "root", "--exec"]
        .map(String::from)
        .to_vec()
}

/// What a program started with the environment `names` needs for them to reach the Linux side
/// too, when `program` is `wsl.exe`: `WSLENV`, naming them, with what it named before.
pub(crate) fn wslenv(program: &str, names: &[&str]) -> Option<String> {
    if program != "wsl.exe" || names.is_empty() {
        return None;
    }
    let before = std::env::var("WSLENV").unwrap_or_default();
    let all: Vec<&str> = before
        .split(':')
        .filter(|n| !n.is_empty())
        .chain(names.iter().copied())
        .collect();
    Some(all.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_into_the_state_folder_are_as_openherds_linux_has_them_and_others_stay() {
        let state = Path::new(r"C:\Users\Ann Lee\.openherd\state");
        let cases = [
            (r"C:\Users\Ann Lee\.openherd\state", "/mnt/openherd-state"),
            (
                r"C:\Users\Ann Lee\.openherd\state\box",
                "/mnt/openherd-state/box",
            ),
            (
                r"C:\Users\Ann Lee\.openherd\state\ca:/gate/ca",
                "/mnt/openherd-state/ca:/gate/ca",
            ),
            (
                r"C:\Users\Ann Lee\.openherd\state\policy.json:/gate/policy.json:ro",
                "/mnt/openherd-state/policy.json:/gate/policy.json:ro",
            ),
            (
                r"C:\Users\Ann Lee\.openherd\state\secrets\login-7:/home/agent/out",
                "/mnt/openherd-state/secrets/login-7:/home/agent/out",
            ),
            (
                r"C:\Users\Ann Lee\.openherd\statefile",
                r"C:\Users\Ann Lee\.openherd\statefile",
            ),
            ("openherd-box", "openherd-box"),
            ("sh -c 'echo C:\\x'", "sh -c 'echo C:\\x'"),
        ];
        for (arg, want) in cases {
            assert_eq!(inside(arg, state), want, "{arg}");
        }
    }

    #[test]
    fn docker_runs_in_openherds_linux_through_wsl_with_no_shell_between() {
        let state = Path::new(r"D:\oh\state");
        let run = in_wsl(&["docker", "build", "-q", r"D:\oh\state\box"], state);
        assert_eq!(
            run,
            [
                "wsl.exe",
                "-d",
                "OpenHerd",
                "-u",
                "root",
                "--exec",
                "docker",
                "build",
                "-q",
                "/mnt/openherd-state/box"
            ]
        );
        // Its starter gets the folder as Windows has it: that Linux shares it from there.
        let start = starter(state);
        assert_eq!(start.last().map(String::as_str), Some(r"D:\oh\state"));
        assert_eq!(start[..6], run[..6]);
    }

    #[test]
    fn only_docker_commands_change_and_only_with_openherds_docker() {
        // Never on a Mac or Linux, and on Windows only once the installer set it up.
        if !cfg!(windows) {
            assert!(!ours());
        }
        if !ours() {
            assert_eq!(command(&["docker", "info"]), ["docker", "info"]);
        }
        assert_eq!(command(&["taskkill", "/F"]), ["taskkill", "/F"]);
    }

    #[test]
    fn names_reach_the_linux_side_only_through_wsl() {
        assert_eq!(wslenv("docker", &["A"]), None);
        assert_eq!(wslenv("wsl.exe", &[]), None);
        let set = wslenv("wsl.exe", &["DOCKER_CLI_HINTS"]).unwrap_or_default();
        assert!(set.ends_with("DOCKER_CLI_HINTS"), "{set}");
    }
}
