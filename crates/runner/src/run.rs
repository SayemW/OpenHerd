//! Running programs: Docker on this computer, and commands in the box, each as the agent it's for.

use std::io::Write;
use std::process::{Command, Stdio};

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
/// Where the agents' homes are, in the box: each agent's is `HOMES/NAME`, its own.
pub(crate) const HOMES: &str = "/home/agent/openherd/.homes";
/// The user every agent ran as before each got its own (`sandbox::users`). The box's own
/// commands still run as it; nothing of an agent's that has its own user is its.
pub(crate) const SHARED: &str = "agent";
/// What stands for a key in the box: the gate adds the real one on the way out.
pub(crate) const DUMMY: &str = "openherd-gate-adds-the-real-key";
/// The same, for Copilot, which takes only GitHub-shaped keys.
pub(crate) const COPILOT_DUMMY: &str = "gho_OpenHerdGateAddsTheRealKey0000000000";
/// Where an agent writes the time it wants to be woken at, in its folder.
pub(crate) const WAKE_AT: &str = ".openherd/wake-at";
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
    let Some((program, rest)) = args.split_first() else {
        return Out {
            code: -1,
            ..Out::default()
        };
    };
    let mut cmd = Command::new(program);
    cmd.args(rest)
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

/// Runs one of the box's own commands (no agent's), in folder `cwd` if given.
pub(crate) fn in_box(args: &[&str], cwd: Option<&str>) -> Out {
    let mut all = vec!["docker", "exec", "-u", SHARED];
    if let Some(dir) = cwd {
        all.extend(["-w", dir]);
    }
    all.push(BOX);
    all.extend(args);
    sh(&all)
}

/// The agent's home in the box.
pub(crate) fn home_of(name: &str) -> String {
    format!("{HOMES}/{name}")
}

/// Who a command runs as for the agent called `name`, as `docker exec` takes it: its own user
/// (`uid`, a number), with its own home, where its terminal's tmux keeps its socket too; or, until
/// it has one, the user agents shared.
pub(crate) fn user_args(name: &str, uid: Option<u32>) -> Vec<String> {
    let Some(uid) = uid else {
        return vec!["-u".into(), SHARED.into()];
    };
    let home = home_of(name);
    vec![
        "-u".into(),
        format!("{uid}:{uid}"),
        "-e".into(),
        format!("HOME={home}"),
        "-e".into(),
        format!("TMUX_TMPDIR={home}"),
    ]
}

/// `docker exec`, `more` of its options (`-it`, say), and who runs the command for the agent
/// called `name` (its record says), up to the box's name.
pub(crate) fn exec_for(name: &str, more: &[&str]) -> Vec<String> {
    exec_as(name, crate::agents::uid_of(name), more)
}

/// The same, with the agent's user given (`uid`), not read from its record.
pub(crate) fn exec_as(name: &str, uid: Option<u32>, more: &[&str]) -> Vec<String> {
    let mut all = vec!["docker".to_string(), "exec".into()];
    all.extend(more.iter().map(|m| (*m).to_string()));
    all.extend(user_args(name, uid));
    all.push(BOX.into());
    all
}

/// Runs a command in the box as the agent called `name`, in folder `cwd` if given, with `input`
/// on its standard input if given.
pub(crate) fn as_agent_input(
    name: &str,
    args: &[&str],
    cwd: Option<&str>,
    input: Option<&str>,
) -> Out {
    let mut more = Vec::new();
    if input.is_some() {
        more.push("-i");
    }
    if let Some(dir) = cwd {
        more.extend(["-w", dir]);
    }
    let mut all = exec_for(name, &more);
    all.extend(args.iter().map(|a| (*a).to_string()));
    sh_input(&all.iter().map(String::as_str).collect::<Vec<_>>(), input)
}

/// Runs a command in the box as the agent called `name`, in folder `cwd` if given.
pub(crate) fn as_agent(name: &str, args: &[&str], cwd: Option<&str>) -> Out {
    as_agent_input(name, args, cwd, None)
}

/// Writes `text` to a file in the home of the agent called `name` (its user `uid`) in the box
/// (`rel` from there), readable by the agent only.
pub(crate) fn put(name: &str, uid: Option<u32>, rel: &str, text: &str) -> anyhow::Result<()> {
    let script = r#"mkdir -p "$(dirname "$HOME/$1")" && cat > "$HOME/$1" && chmod 600 "$HOME/$1""#;
    let mut all = exec_as(name, uid, &["-i"]);
    all.extend(["sh", "-c", script, "sh", rel].map(String::from));
    let out = sh_input(
        &all.iter().map(String::as_str).collect::<Vec<_>>(),
        Some(text),
    );
    if out.ok() {
        Ok(())
    } else {
        Err(stop!(
            "Couldn't write ~/{rel} in the box for {name}: {}",
            last_chars(&out.stderr, 300)
        ))
    }
}

/// Hands this terminal to a program until it ends (the person types into it): its exit code.
pub(crate) fn hand_over(args: &[&str], env: &[(&str, &str)]) -> anyhow::Result<i32> {
    let (program, rest) = args.split_first().ok_or_else(|| stop!("Nothing to run."))?;
    let status = Command::new(program)
        .args(rest)
        .envs(env.iter().copied())
        .status()?;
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
        let out = sh(&["no-such-program-here"]);
        assert!(!out.ok() && !out.stderr.is_empty());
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
    fn an_agent_runs_as_its_own_user_with_its_own_home() {
        let own = user_args("calm-kiwi-58", Some(2003)).join(" ");
        let home = format!("{HOMES}/calm-kiwi-58");
        assert_eq!(
            own,
            format!("-u 2003:2003 -e HOME={home} -e TMUX_TMPDIR={home}")
        );
        assert_eq!(user_args("calm-kiwi-58", None), ["-u", "agent"]);
    }

    #[test]
    fn an_agents_command_runs_as_its_record_says() {
        crate::paths::with_state(|_| {
            let mut meta = crate::agents::Meta {
                name: "calm-kiwi-58".into(),
                ..crate::agents::Meta::default()
            };
            crate::agents::save_meta(&meta).unwrap();
            let echo = || {
                with_fake(Box::new(|args, _| said(&args.join(" "))), || {
                    as_agent("calm-kiwi-58", &["tmux", "ls"], Some("/w")).stdout
                })
            };
            assert_eq!(echo(), format!("docker exec -w /w -u agent {BOX} tmux ls"));
            meta.uid = Some(2001);
            crate::agents::save_meta(&meta).unwrap();
            assert!(echo().starts_with("docker exec -w /w -u 2001:2001 -e HOME="));
        });
    }

    #[test]
    fn errors_keep_their_end() {
        assert_eq!(last_chars("abcdef", 3), "def");
        assert_eq!(last_chars("ab", 3), "ab");
    }
}
