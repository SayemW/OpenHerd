//! Programs run, with what they write and how they end.

use super::*;

#[test]
fn a_program_that_runs_gives_its_output() {
    let out = sh_input(&["sh", "-c", "cat; echo err >&2; exit 3"], Some("in"));
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.trim()),
        (3, "in", "err")
    );
}

#[test]
fn a_program_that_cant_start_says_why() {
    for out in [
        sh(&["no-such-program-here"]),
        sh_lines(&["no-such-program-here"], |_| {}),
    ] {
        assert!(!out.ok() && !out.stderr.is_empty());
    }
}

#[test]
fn docker_is_reached_through_wsl_where_its_openherds_own_with_the_environment_it_gets() {
    crate::paths::with_home(|_| {
        let env = [("BUILDKIT_PROGRESS", "plain")];
        let started = |cmd: &Command| cmd.get_program().to_string_lossy().into_owned();
        let get = |cmd: &Command, name: &str| {
            let mut all = cmd.get_envs();
            all.find_map(|(n, v)| (n == name).then(|| v?.to_str().map(String::from)))
        };
        assert_eq!(started(&command(&["docker", "build"], &env)), "docker");
        let disk = crate::engine::folder();
        std::fs::create_dir_all(&disk).unwrap();
        std::fs::write(disk.join("ext4.vhdx"), "").unwrap();
        let build = command(&["docker", "build"], &env);
        assert_eq!(started(&build), "wsl.exe");
        let last: Vec<_> = build.get_args().skip(5).collect();
        assert_eq!(last, ["docker", "build"]);
        let shared = get(&build, "WSLENV").flatten().unwrap();
        assert!(
            shared.split(':').any(|n| n == "BUILDKIT_PROGRESS"),
            "{shared}"
        );
        // Anything else runs here.
        assert_eq!(started(&command(&["tar", "-x"], &env)), "tar");
    });
}

#[test]
fn a_programs_lines_come_while_it_runs() {
    // It ends once the file is there, which its first line has made.
    let file = std::env::temp_dir().join(format!("openherd-lines-{}", std::process::id()));
    let script = r#"echo one; for i in $(seq 100); do [ -e "$0" ] && break; sleep 0.1; done
        [ -e "$0" ] && echo two >&2; exit 3"#;
    let args = ["sh", "-c", script, &file.to_string_lossy()];
    let mut heard = Vec::new();
    let out = sh_lines(&args, |line| {
        heard.push(line.to_string());
        std::fs::write(&file, "").unwrap();
    });
    let _ = std::fs::remove_file(&file);
    assert_eq!(heard, ["one", "two"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (3, "one\n", "two\n")
    );
}

#[test]
fn a_fake_stands_in_for_programs() {
    let out = with_fake(Box::new(|args, _| said(&args.join(" "))), || {
        in_box(&["tmux", "ls"], None)
    });
    assert_eq!(out.stdout, format!("docker exec -u agent {BOX} tmux ls"));
    assert_eq!(sh(&["sh", "-c", "echo real"]).stdout.trim(), "real");
}

#[test]
fn errors_keep_their_end() {
    assert_eq!(last_chars("abcdef", 3), "def");
    assert_eq!(last_chars("ab", 3), "ab");
}
