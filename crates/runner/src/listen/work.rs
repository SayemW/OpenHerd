//! What an agent has running in the box beyond its app: its background work, which a restart
//! stops. One signal for every app, from the box's processes, since each app runs the commands it
//! starts in a session of their own (`setsid`), apart from its terminal's: Claude Code's shells,
//! Codex's background terminals, Grok Build's commands. Its own helpers (the MCP servers it
//! started, Codex's code-mode host) stay in its terminal's session.
//!
//! * In its terminal: what runs under the agent's app in another session. A shell with nothing
//!   under it waits for a command, and isn't work.
//! * Left in its folder: a command started with `&` or `nohup` whose shell has ended has no parent
//!   but the box's first process; it's the agent's when it runs in the agent's folder. Restarting
//!   the agent's app leaves it running; restarting the box stops it.

use std::collections::{BTreeMap, BTreeSet};

use crate::run::in_box;

/// What `Procs::look` runs in the box: each terminal's first process, every process (its parent,
/// its session and its command), and the folder each one with no parent but the first runs in.
const PROCS: &str = "tmux list-panes -a -F '#{session_name} #{pane_pid}' 2>/dev/null; \
                     echo '<<ps>>'; ps -eo pid=,ppid=,sid=,args=; echo '<<cwd>>'; \
                     ps -eo pid=,ppid= | while read -r p pp; do [ \"$pp\" = 1 ] && \
                     echo \"$p $(readlink /proc/$p/cwd 2>/dev/null)\"; done; true";

/// The shells, which run commands rather than being them.
const SHELLS: [&str; 7] = ["sh", "bash", "dash", "zsh", "fish", "ksh", "ash"];

/// The longest a command is named, in characters.
const NAMED: usize = 60;

/// What a restart stops: the agent's terminal, or the whole box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Restart {
    /// The agent's app, reopened in its conversation.
    Terminal,
    /// The box, started again: every process in it.
    Box,
}

/// A process in the box.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Proc {
    ppid: u32,
    sid: u32,
    args: String,
}

/// The box's processes, as one look found them.
#[derive(Debug, Default)]
pub(crate) struct Procs {
    /// Each by its pid.
    all: BTreeMap<u32, Proc>,
    /// Each terminal's first process (`openherd box session`), by agent.
    panes: BTreeMap<String, u32>,
    /// The folder each process with no parent but the first runs in.
    cwd: BTreeMap<u32, String>,
}

impl Procs {
    /// The box's processes now: none when it doesn't run.
    pub(crate) fn look() -> Self {
        Self::parse(&in_box(&["sh", "-c", PROCS], None).stdout)
    }

    /// The processes `PROCS` wrote.
    pub(crate) fn parse(text: &str) -> Self {
        let mut procs = Self::default();
        let (panes, rest) = text.split_once("<<ps>>\n").unwrap_or(("", ""));
        let (ps, cwd) = rest.split_once("<<cwd>>\n").unwrap_or((rest, ""));
        for line in panes.lines() {
            if let Some((name, pid)) = line.rsplit_once(' ')
                && let Ok(pid) = pid.trim().parse()
            {
                procs.panes.insert(name.to_string(), pid);
            }
        }
        for line in ps.lines() {
            let mut words = line.split_whitespace();
            let mut num = || words.next().and_then(|w| w.parse::<u32>().ok());
            if let (Some(pid), Some(ppid), Some(sid)) = (num(), num(), num()) {
                let args = words.collect::<Vec<_>>().join(" ");
                procs.all.insert(pid, Proc { ppid, sid, args });
            }
        }
        for line in cwd.lines() {
            if let Some((pid, dir)) = line.split_once(' ')
                && let Ok(pid) = pid.parse()
            {
                procs.cwd.insert(pid, dir.trim().to_string());
            }
        }
        procs
    }

    /// `pid` and everything under it.
    fn under(&self, pid: u32, into: &mut BTreeSet<u32>) {
        into.insert(pid);
        for (child, p) in &self.all {
            if p.ppid == pid && !into.contains(child) {
                self.under(*child, into);
            }
        }
    }

    /// The agent's work, as the commands it runs: what a restart of `what` stops, beyond its app
    /// and its app's helpers. `folder` is the agent's folder in the box.
    pub(crate) fn work(&self, name: &str, folder: &str, what: Restart) -> Vec<String> {
        let mut work = BTreeSet::new();
        if let Some(pane) = self.panes.get(name)
            && let Some(own) = self.all.get(pane).map(|p| p.sid)
        {
            let mut tree = BTreeSet::new();
            self.under(*pane, &mut tree);
            work.extend(tree.into_iter().filter(|pid| self.sid(*pid) != Some(own)));
        }
        if what == Restart::Box {
            let inside = format!("{folder}/");
            // tmux, which runs the agents' terminals, is none's.
            let tmux: BTreeSet<u32> = self.panes.values().filter_map(|p| self.ppid(*p)).collect();
            for (pid, dir) in &self.cwd {
                if !tmux.contains(pid) && (dir == folder || dir.starts_with(&inside)) {
                    self.under(*pid, &mut work);
                }
            }
        }
        self.named(&work)
    }

    fn sid(&self, pid: u32) -> Option<u32> {
        self.all.get(&pid).map(|p| p.sid)
    }

    fn ppid(&self, pid: u32) -> Option<u32> {
        self.all.get(&pid).map(|p| p.ppid)
    }

    /// The commands `work` holds: each that isn't a shell running commands, and that no such
    /// command in `work` runs.
    fn named(&self, work: &BTreeSet<u32>) -> Vec<String> {
        let command = |pid: &u32| self.all.get(pid).filter(|p| !runs_commands(&p.args));
        let mut names = Vec::new();
        for pid in work {
            let Some(p) = command(pid) else { continue };
            let mut up = p.ppid;
            let mut topmost = true;
            while work.contains(&up) && topmost {
                topmost = command(&up).is_none();
                up = self.all.get(&up).map_or(0, |p| p.ppid);
            }
            if topmost {
                names.push(short(&p.args));
            }
        }
        names
    }
}

/// Whether `args` is a shell that runs commands (`bash -c …`, or one waiting for them), rather
/// than a script (`bash build.sh`).
fn runs_commands(args: &str) -> bool {
    let mut words = args.split_whitespace();
    let program = words.next().unwrap_or("");
    let program = program.rsplit('/').next().unwrap_or(program);
    let rest: Vec<&str> = words.collect();
    // `-c`, alone or with other one-letter flags (`-lc`); or flags alone, as a shell that waits.
    let commands = |w: &&str| w.starts_with('-') && !w.starts_with("--") && w.contains('c');
    SHELLS.contains(&program.trim_start_matches('-'))
        && (rest.iter().any(commands) || rest.iter().all(|w| w.starts_with('-')))
}

/// A command, cut to `NAMED` characters.
fn short(args: &str) -> String {
    if args.chars().count() <= NAMED {
        return args.to_string();
    }
    let cut: String = args.chars().take(NAMED - 1).collect();
    format!("{}…", cut.trim_end())
}
