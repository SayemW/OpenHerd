//! The listener's process, its heartbeat, and notifications. Python: `windows_check.py`, from
//! "the listener runs in the background" to "a notification doesn't fail".

use super::super::process::listener_pid;
use super::super::terminal::{notify, notify_command};
use super::{boxed, in_test};
use crate::paths::with_state;

#[cfg(unix)]
#[test]
fn a_listener_runs_on_its_own_until_stopped() {
    use std::path::Path;
    use std::time::Duration;

    use super::super::process::halt_listener as stop_listener_pid;
    use super::super::process::{listen_log, spawn_with, start_detached};
    with_state(|dir| {
        let name = "quick-otter-12";
        // A stand-in listener: it says its pid and beats as the real one does, for a minute at
        // most.
        let agents = dir.join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        let alive = agents.join(format!("{name}.alive"));
        let pid_file = agents.join(format!("{name}.pid"));
        let script = r#"echo $$ > "$1"; i=0; while [ $i -lt 60 ]; do date +%s > "$0"; sleep 1; i=$((i+1)); done"#;
        let args = [
            "-c",
            script,
            alive.to_str().unwrap(),
            pid_file.to_str().unwrap(),
        ];
        let mut child = start_detached(&listen_log(name), Path::new("sh"), &args).unwrap();
        let pid = child.id();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(
            child.try_wait().unwrap().is_none(),
            "the listener runs in the background (pid {pid})"
        );
        let group = crate::run::sh(&["ps", "-o", "pgid=", "-p", &pid.to_string()]);
        assert_eq!(
            group.stdout.trim(),
            pid.to_string(),
            "in a process group of its own"
        );
        assert_eq!(listener_pid(name), Some(pid), "its heartbeat says it runs");
        assert_eq!(
            spawn_with(name, Path::new("/no/such/runner")).unwrap(),
            pid,
            "starting it again keeps the one that runs"
        );
        assert_eq!(stop_listener_pid(name).unwrap(), Some(pid));
        let ended = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            child.try_wait().unwrap().is_some()
        });
        assert!(ended, "stopping it ends it");
        assert_eq!(listener_pid(name), None, "and its heartbeat with it");
        assert!(dir.join("log").join(format!("{name}-listen.log")).exists());
    });
}

#[cfg(unix)]
#[test]
fn the_go_between_is_this_programs_detach_listener() {
    use std::os::unix::fs::PermissionsExt;

    use super::super::process::spawn_with;
    with_state(|dir| {
        let name = "quick-otter-12";
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        // A stand-in for this program: as the go-between, it says what it was asked, and starts
        // a listener that's pid 4242.
        let runner = dir.join("runner");
        let script = "#!/bin/sh\necho \"$@\" > \"$OPENHERD_RUN_HOME/asked\"\n\
                      echo 4242 > \"$OPENHERD_RUN_HOME/agents/$3.pid\"\n\
                      date +%s > \"$OPENHERD_RUN_HOME/agents/$3.alive\"\n";
        std::fs::write(&runner, script).unwrap();
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A program just written may be busy for a moment while another test starts a program.
        let pid = (0..10)
            .find_map(|_| {
                let started = spawn_with(name, &runner).ok();
                if started.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                started
            })
            .unwrap();
        assert_eq!(pid, 4242);
        let asked = std::fs::read_to_string(dir.join("asked")).unwrap();
        assert_eq!(asked.trim(), format!("detach-listener --name {name}"));
    });
}

#[test]
fn one_listener_to_an_agent() {
    use super::super::process::hold;
    with_state(|dir| {
        let first = hold("a").unwrap();
        assert!(first.is_some(), "the first holds the agent's lock");
        assert_eq!(listener_pid("a"), Some(std::process::id()), "and says so");
        assert!(hold("a").unwrap().is_none(), "a second doesn't run");
        drop(first);
        assert!(hold("a").unwrap().is_some(), "once it's gone, another may");
        let left: Vec<_> = std::fs::read_dir(dir.join("agents"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|f| !["a.lock", "a.pid", "a.alive"].contains(&f.as_str()))
            .collect();
        assert!(left.is_empty(), "the heartbeat is written whole: {left:?}");
    });
}

#[cfg(unix)]
#[test]
fn a_listener_that_doesnt_start_is_told() {
    use std::os::unix::fs::PermissionsExt;

    use super::super::process::spawn_with;
    with_state(|dir| {
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        let runner = dir.join("runner");
        std::fs::write(&runner, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();
        let said = (0..10)
            .find_map(|_| match spawn_with("quiet-one", &runner) {
                Err(e) if e.to_string().contains("didn't start") => Some(e.to_string()),
                _ => {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    None
                }
            })
            .unwrap();
        assert!(said.contains("quiet-one-listen.log"), "{said}");
    });
}

#[test]
fn no_listener_runs_without_a_fresh_heartbeat() {
    with_state(|dir| {
        let agents = dir.join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        assert_eq!(listener_pid("a"), None);
        std::fs::write(agents.join("a.pid"), "77\n").unwrap();
        assert_eq!(listener_pid("a"), None, "no heartbeat");
        std::fs::write(
            agents.join("a.alive"),
            (crate::paths::now() - 30.0).to_string(),
        )
        .unwrap();
        assert_eq!(listener_pid("a"), None, "a stale one");
        std::fs::write(agents.join("a.alive"), crate::paths::now().to_string()).unwrap();
        assert_eq!(listener_pid("a"), Some(77));
    });
}

#[test]
fn a_notification_doesnt_fail() {
    let command = notify_command("OpenHerd", "A check from the \"test\"");
    if cfg!(target_os = "macos") {
        assert_eq!(command[..2], ["osascript", "-e"]);
        assert_eq!(
            command[2],
            r#"display notification "A check from the \"test\"" with title "OpenHerd""#
        );
    } else if cfg!(windows) {
        let script = command.last().map_or("", String::as_str);
        assert!(command[0] == "powershell" && script.contains("'OpenHerd'"));
        assert!(
            !command.iter().any(|a| a == "Hidden"),
            "the person's window stays"
        );
    } else {
        assert_eq!(
            command,
            ["notify-send", "OpenHerd", "A check from the \"test\""]
        );
    }
    if cfg!(windows) {
        return; // a real balloon: the Windows check shows one
    }
    let the_box = boxed(&[]);
    in_test(&the_box, 0.0, || {
        notify("OpenHerd", "A check from the test");
    });
    let ran = the_box.lock().unwrap().ran.clone();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0][0], command[0]);
}

/// An update restarts the listeners: what was handed over to it isn't theirs to hand on.
#[test]
fn a_program_of_its_own_isnt_told_an_update_handed_over_to_it() {
    let mut cmd = std::process::Command::new("openherd");
    cmd.env(crate::update::UPDATED, "1");
    super::super::process::its_own_environment(&mut cmd);
    let told = cmd
        .get_envs()
        .any(|(name, value)| name == crate::update::UPDATED && value.is_some());
    assert!(!told);
}
