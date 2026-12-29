//! Running programs: Docker on this computer, and commands in the box as its agent.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use crate::fail::stop;

/// The box's network: its only way out is the gate.
pub(crate) const NET: &str = "openherd-net";
/// The gate's own network to the internet, which no other container shares.
pub(crate) const OUT: &str = "openherd-out";
/// The gate's container.
pub(crate) const GATE: &str = "openherd-gate";
/// The box's container, where every agent runs.
pub(crate) const BOX: &str = "openherd-box";
/// The box's image.
pub(crate) const IMAGE: &str = "openherd-agent:latest";
/// Where the agents' folders are, in the box.
pub(crate) const WORK: &str = "/home/agent/openherd";
/// The volume that keeps the agent's home in the box: the CLIs' settings and conversations, and
/// what agents installed.
pub(crate) const HOME_VOLUME: &str = "openherd-home";
/// The volume that keeps the agents' folders ([`WORK`]).
pub(crate) const WORK_VOLUME: &str = "openherd-work";
/// What stands for a key in the box: the gate adds the real one on the way out.
pub(crate) const DUMMY: &str = "openherd-gate-adds-the-real-key";
/// The same, for Copilot, which takes only GitHub-shaped keys.
pub(crate) const COPILOT_DUMMY: &str = "gho_OpenHerdGateAddsTheRealKey0000000000";
/// Where an agent writes the time it wants to be woken at, in its folder.
pub(crate) const WAKE_AT: &str = ".openherd/wake-at";
/// Where `openherd ask` leaves what an agent asks its person, in its folder.
pub(crate) const QUESTION: &str = ".openherd/question";
/// OpenHerd's MCP server's name in each agent's CLI.
pub(crate) const MCP: &str = "openherd";

/// What a program did: its exit code (-1 if it couldn't start) and what it wrote.
#[derive(Debug, Default, Clone)]
pub(crate) struct Out {
    /// Its exit code, or -1 when it couldn't be started or was stopped by a signal.
    pub(crate) code: i32,
    /// What it wrote to its output.
    pub(crate) stdout: String,
    /// What it wrote to its errors, or why it couldn't start.
    pub(crate) stderr: String,
}

impl Out {
    /// Whether it ended well.
    pub(crate) fn ok(&self) -> bool {
        self.code == 0
    }
}

/// Whether this program's terminal is closing.
static CLOSING: AtomicBool = AtomicBool::new(false);

/// From now on, what this program starts goes on once its terminal is gone. A closing terminal ends
/// the programs in its foreground group, each in turn as its shell ends: a group of their own keeps
/// them out of it.
pub(crate) fn terminal_closes() {
    CLOSING.store(true, Ordering::Relaxed);
}

/// `args` as a command to start here, with `env`: a `docker …` one goes to OpenHerd's Docker in
/// WSL where that's the one used ([`crate::engine`]), and `env` goes with it. Everything that runs
/// a program and waits for it starts here.
fn command(args: &[&str], env: &[(&str, &str)]) -> Command {
    let all = crate::engine::command(args);
    let (program, rest) = all.split_first().map_or(("", &[][..]), |(p, r)| (p, r));
    let mut cmd = Command::new(program);
    cmd.args(rest).envs(env.iter().copied());
    // Docker's own tips, such as asking its AI about a sign-in that timed out.
    cmd.env("DOCKER_CLI_HINTS", "false");
    if program == "wsl.exe" {
        // What wsl.exe says itself (a Linux that's missing, say) in UTF-8, not UTF-16.
        cmd.env("WSL_UTF8", "1");
    }
    let names = env.iter().map(|(name, _)| *name);
    let names: Vec<&str> = names.chain(["DOCKER_CLI_HINTS"]).collect();
    if let Some(shared) = crate::engine::wslenv(program, &names) {
        cmd.env("WSLENV", shared);
    }
    #[cfg(unix)]
    if CLOSING.load(Ordering::Relaxed) {
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    }
    cmd
}

/// Keeps the program `cmd` starts off this terminal, on Windows: it gets a console of its own that
/// never shows. wsl.exe changes the mode of the one it's in for as long as it runs, even with its
/// output piped: a new line then no longer goes back to the left, and what `openherd` prints
/// meanwhile runs across the window like stairs.
#[cfg(windows)]
pub(crate) fn no_window(cmd: &mut Command) -> &mut Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NO_WINDOW)
}

/// Keeps the program `cmd` starts off this terminal: only Windows needs it.
#[cfg(not(windows))]
pub(crate) const fn no_window(cmd: &mut Command) -> &mut Command {
    cmd
}

/// Starts a program whose input and output are pipes, and that says nothing else here.
pub(crate) fn piped(args: &[&str]) -> std::io::Result<std::process::Child> {
    no_window(&mut command(args, &[]))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// Runs a program and keeps what it writes.
pub(crate) fn sh(args: &[&str]) -> Out {
    sh_input(args, None)
}

/// Runs a program with `input` on its standard input (if given), and keeps what it writes.
pub(crate) fn sh_input(args: &[&str], input: Option<&str>) -> Out {
    #[cfg(test)]
    if let Some(out) = FAKE.with(|f| f.borrow().as_ref().map(|f| f(args, input))) {
        return out;
    }
    #[cfg(test)]
    assert!(
        !crate::paths::has_test_home(),
        "a test with a home of its own runs nothing for real: {args:?}"
    );
    let mut cmd = command(args, &[]);
    no_window(&mut cmd)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = cmd.spawn().and_then(|mut child| {
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(text.as_bytes())?;
        }
        child.wait_with_output()
    });
    match child {
        Ok(out) => Out {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        },
        Err(e) => Out {
            code: -1,
            stdout: String::new(),
            stderr: e.to_string(),
        },
    }
}

/// Runs a program as [`sh`] does, and gives `each` every line it writes as it comes.
pub(crate) fn sh_lines(args: &[&str], mut each: impl FnMut(&str)) -> Out {
    #[cfg(test)]
    if let Some(out) = FAKE.with(|f| f.borrow().as_ref().map(|f| f(args, None))) {
        out.stdout.lines().chain(out.stderr.lines()).for_each(each);
        return out;
    }
    // Docker's builder writes lines too, whatever the person set it to: not a picture it redraws.
    let mut cmd = command(args, &[("BUILDKIT_PROGRESS", "plain")]);
    let child = no_window(&mut cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            return Out {
                code: -1,
                stdout: String::new(),
                stderr: e.to_string(),
            };
        }
    };
    let streams: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (false, child.stdout.take().map(|s| Box::new(s) as _)),
        (true, child.stderr.take().map(|s| Box::new(s) as _)),
    ];
    let mut out = Out::default();
    let (tx, lines) = mpsc::channel();
    std::thread::scope(|scope| {
        for (errors, stream) in streams {
            let tx = tx.clone();
            scope.spawn(move || {
                let mut stream = BufReader::new(stream?);
                let mut line = Vec::new();
                while stream.read_until(b'\n', &mut line).ok()? > 0 {
                    let text = String::from_utf8_lossy(&line).into_owned();
                    tx.send((errors, text)).ok()?;
                    line.clear();
                }
                Some(())
            });
        }
        drop(tx);
        for (errors, line) in lines {
            each(line.trim_end());
            let all = if errors {
                &mut out.stderr
            } else {
                &mut out.stdout
            };
            all.push_str(&line);
        }
    });
    out.code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
    out
}

/// What a test's stand-in for every program does: given the program and its arguments, and its
/// input, what it did.
#[cfg(test)]
pub(crate) type Fake = Box<dyn Fn(&[&str], Option<&str>) -> Out>;

#[cfg(test)]
thread_local! {
    static FAKE: std::cell::RefCell<Option<Fake>> = std::cell::RefCell::new(None);
}

/// Runs `f` with `fake` standing in for every program `sh` runs (Docker, tmux in the box…), on
/// this thread only. For tests: nothing is run.
#[cfg(test)]
pub(crate) fn with_fake<T>(fake: Fake, f: impl FnOnce() -> T) -> T {
    FAKE.with(|slot| *slot.borrow_mut() = Some(fake));
    let out = f();
    FAKE.with(|slot| *slot.borrow_mut() = None);
    out
}

/// What a program that ended well, writing `stdout`, did.
#[cfg(test)]
pub(crate) fn said(stdout: &str) -> Out {
    Out {
        code: 0,
        stdout: stdout.to_string(),
        stderr: String::new(),
    }
}

/// Runs a program that must succeed: its output, or a stop that names it and its last errors.
pub(crate) fn sh_checked(args: &[&str]) -> anyhow::Result<String> {
    let out = sh(args);
    if out.ok() {
        return Ok(out.stdout);
    }
    let named = args.iter().take(4).copied().collect::<Vec<_>>().join(" ");
    Err(stop!("failed: {named}…\n{}", last_chars(&out.stderr, 800)))
}

/// Runs a command in the box as the agent, in folder `cwd` if given.
pub(crate) fn in_box(args: &[&str], cwd: Option<&str>) -> Out {
    let mut all = vec!["docker", "exec", "-u", "agent"];
    if let Some(dir) = cwd {
        all.extend(["-w", dir]);
    }
    all.push(BOX);
    all.extend(args);
    sh(&all)
}

/// Writes `text` to a file in the agent's home in the box (`rel` from there), readable by the
/// agent only.
pub(crate) fn put(rel: &str, text: &str) -> anyhow::Result<()> {
    let script = r#"mkdir -p "$(dirname "$HOME/$1")" && cat > "$HOME/$1" && chmod 600 "$HOME/$1""#;
    let out = sh_input(
        &[
            "docker", "exec", "-u", "agent", "-i", BOX, "sh", "-c", script, "sh", rel,
        ],
        Some(text),
    );
    if out.ok() {
        Ok(())
    } else {
        Err(stop!(
            "Couldn't write ~/{rel} in the box: {}",
            last_chars(&out.stderr, 300)
        ))
    }
}

/// Hands this terminal to a program until it ends (the person types into it): its exit code.
pub(crate) fn hand_over(args: &[&str], env: &[(&str, &str)]) -> anyhow::Result<i32> {
    let status = command(args, env).status()?;
    Ok(status.code().unwrap_or(-1))
}

/// The last `n` characters of `text`, for an error message.
pub(crate) fn last_chars(text: &str, n: usize) -> String {
    let count = text.chars().count();
    text.chars()
        .skip(count.saturating_sub(n))
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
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
}
