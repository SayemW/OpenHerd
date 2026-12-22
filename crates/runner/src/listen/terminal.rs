//! The agent's terminal in the box (its CLI in tmux): what it shows, whether the agent works or
//! asks its person something, and typing into it. And the person's desktop notifications.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::clock;
use crate::agents::{Meta, cli};
use crate::run::{BOX, in_box};

/// How long a terminal no one typed into, or one that isn't running, has been quiet.
pub(crate) const NEVER: f64 = 1e9;

/// What `look` runs in the box: the box's time, when someone last pressed a key in each window
/// that shows the terminal, and the screen.
const LOOK: &str = "date +%s; tmux list-clients -t \"$1\" -F \"#{client_activity}\" 2>/dev/null; \
                    echo \"<<screen>>\"; tmux capture-pane -p -t \"$1\" 2>/dev/null || echo \"<<off>>\"";

/// The agent's terminal as it shows now (None when it isn't running), and how many seconds since
/// someone pressed a key in it (`NEVER` when no window shows it).
pub(crate) fn look(name: &str) -> (Option<String>, f64) {
    let out = in_box(&["sh", "-c", LOOK, "sh", name], None).stdout;
    let Some((head, screen)) = out.split_once("<<screen>>\n") else {
        return (None, NEVER);
    };
    if screen.is_empty() || screen.trim() == "<<off>>" {
        return (None, NEVER);
    }
    let nums: Vec<i64> = head
        .split_whitespace()
        .filter(|x| x.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|x| x.parse().ok())
        .collect();
    let quiet = match nums.split_first() {
        Some((box_now, keys)) if !keys.is_empty() => {
            let last_key = keys.iter().copied().max().unwrap_or(*box_now);
            // Seconds, which a float holds exactly.
            #[allow(clippy::cast_precision_loss)]
            let quiet = (box_now - last_key) as f64;
            quiet
        }
        _ => NEVER,
    };
    (Some(screen.to_string()), quiet)
}

/// What `looks` runs in the box: for each terminal, a line of `$1` and its name, then its screen.
const LOOKS: &str = "tmux list-sessions -F \"#{session_name}\" 2>/dev/null | while read -r s; do \
                     echo \"$1$s\"; tmux capture-pane -p -t \"$s\" 2>/dev/null; done";

/// Every terminal that runs in the box, by its agent's name, as it shows now: one look into the
/// box for them all.
pub(crate) fn looks() -> HashMap<String, String> {
    // Another each time, so nothing a terminal shows passes for the start of the next one.
    let mark = format!("<<{}>>", uuid::Uuid::new_v4());
    let out = in_box(&["sh", "-c", LOOKS, "sh", &mark], None).stdout;
    out.split(&mark)
        .skip(1)
        .filter_map(|one| one.split_once('\n'))
        .filter(|(_, screen)| !screen.is_empty())
        .map(|(name, screen)| (name.to_string(), screen.to_string()))
        .collect()
}

/// This window, as the box knows what it runs there: `OPENHERD_WINDOW` in its environment.
static WINDOW: LazyLock<String> =
    LazyLock::new(|| format!("OPENHERD_WINDOW={}", uuid::Uuid::new_v4()));

/// The command that shows the agent's terminal in this window. Others may show it too.
pub(crate) fn attach_command(name: &str) -> Vec<String> {
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    let term = format!("TERM={term}");
    [
        "docker", "exec", "-it", "-u", "agent", "-e", &term, "-e", &WINDOW, BOX, "tmux", "-u",
        "attach", "-t", name,
    ]
    .map(String::from)
    .to_vec()
}

/// Takes this window, which closes, off the terminal it shows: `docker exec` doesn't end what it
/// ran in the box when its own terminal goes.
pub(super) fn detach_window() {
    let all = "for p in $(tmux list-clients -F \"#{client_pid}\" 2>/dev/null); do \
               grep -qzxF \"$1\" \"/proc/$p/environ\" && kill \"$p\"; done";
    in_box(&["sh", "-c", all, "sh", &WINDOW], None);
}

/// The last `n` lines of `screen`, without the blank lines at its end.
pub(super) fn last_lines(screen: &str, n: usize) -> String {
    let lines: Vec<&str> = screen.trim_end().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Whether the agent's CLI is working, from its screen: the last lines show what its CLI shows
/// while it works.
pub(crate) fn working(meta: &Meta, screen: &str) -> bool {
    let tail = last_lines(screen, 12).to_lowercase();
    cli(&meta.agent).is_some_and(|c| c.busy.iter().any(|mark| tail.contains(mark)))
}

/// A CLI asking its person to choose (allow a command, apply an edit): never typed into, since
/// Enter would pick the choice for them.
static ASKING: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?m)^\s*(?:[❯›>●]\s*)?1\.\s+(?:Yes|Allow)|(?:│\s*●|❯|›)\s*1\.\s+\S|",
        r"Allow execution of|Do you want to ",
        r"(?:proceed|make this edit|run)|Would you like to run|Permission required|",
        r"Waiting for user confirmation|Press enter to confirm|Yes, allow once|",
        r"Run this command\?|Allow access to this URL\?|Allow calling this tool\?|",
        r"Yes, proceed|Terms of Service|Confirm folder trust|Workspace Trust|",
        r"Do you trust|needs information|ctrl\+d decline|^[^\w\n]*\d \([○●]\) ",
    ))
    .ok()
});

/// The question the agent's CLI is asking its person now, if any.
pub(crate) fn asking(screen: &str) -> Option<String> {
    let lines = last_lines(screen, 25);
    let found = ASKING.as_ref()?.find(&lines)?;
    Some(found.as_str().trim().to_string())
}

/// Seconds an app may take to show what it made of a line typed into it.
const TAKES: f64 = 6.0;
/// Seconds a screen that still shows the line must stay the same before the line counts as kept.
const SETTLED: f64 = 2.0;

/// How many of the terminal's last lines an app's input box is looked for in.
const INPUT: usize = 10;

/// Types `text` into the agent's terminal, and Enter. An app that reads the text and the Enter
/// in one go (Codex, busy as it starts) takes both as a paste, and keeps the line in its input
/// box: then Enter once more, which sends it. Never while the app asks its person something; and
/// in an empty input box, Enter sends nothing.
pub(crate) fn type_in(meta: &Meta, text: &str) {
    let name = &meta.name;
    let before = look(name).0.unwrap_or_default();
    in_box(&["tmux", "send-keys", "-t", name, "-l", text], None);
    clock::sleep(0.5);
    in_box(&["tmux", "send-keys", "-t", name, "Enter"], None);
    if kept(meta, text, &before) {
        in_box(&["tmux", "send-keys", "-t", name, "Enter"], None);
    }
}

/// Whether the agent's app kept `text`, just typed and entered, in its input box: it neither
/// starts work nor asks anything, and its last lines show the text, the same for `SETTLED`
/// seconds. A screen as it was `before` the text says nothing yet: the app hasn't drawn it.
fn kept(meta: &Meta, text: &str, before: &str) -> bool {
    let began = clock::now();
    let mut last = (before.to_string(), began);
    while clock::now() - began < TAKES {
        clock::sleep(0.5);
        let Some(screen) = look(&meta.name).0 else {
            return false;
        };
        if working(meta, &screen) || asking(&screen).is_some() {
            return false;
        }
        let now = clock::now();
        if screen != last.0 {
            last = (screen, now);
        } else if shows(&screen, text) {
            if now - last.1 >= SETTLED {
                return true;
            }
        } else if screen != before {
            return false; // the line left its input box
        }
    }
    false
}

/// Whether the screen's last lines show how `text` ends, however the app wrapped it.
fn shows(screen: &str, text: &str) -> bool {
    let squash = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<Vec<char>>()
    };
    let typed = squash(text);
    let end: String = typed[typed.len().saturating_sub(40)..].iter().collect();
    let input: String = squash(&last_lines(screen, INPUT)).into_iter().collect();
    !end.is_empty() && input.contains(&end)
}

/// The last `n` lines of `screen` that hold something, without their trailing spaces, and with
/// the lines its app wrapped to fit the terminal joined again (`unwrapped`).
pub(crate) fn tail(screen: Option<&str>, n: usize) -> Vec<String> {
    let lines: Vec<String> = unwrapped(screen.unwrap_or(""))
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

/// The narrowest screen whose lines may be wrapped ones: on a narrower one, lines are short ones.
const WRAPS_FROM: usize = 80;

/// Columns an app may keep free at the right of the lines it wraps.
const MARGIN: usize = 2;

/// The screen's lines, without their trailing spaces, with the lines its app wrapped to fit the
/// terminal joined again. The terminal is as wide as the screen's widest line (apps draw rules
/// across it).
fn unwrapped(screen: &str) -> Vec<String> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let goes_on = i > 0 && wrapped(lines[i - 1], line, width);
        match out.last_mut() {
            Some(last) if goes_on => {
                last.push(' ');
                last.push_str(line.trim_start());
            }
            _ => out.push((*line).to_string()),
        }
    }
    out
}

/// Whether an app wrapped `line` onto `next` to fit `width` columns: both are words (no rule, no
/// columns with a wide gap between), and `next`'s first word wouldn't have fit on `line`. What
/// starts a line of its own (a bullet, a prompt, a box's side) stands alone, with no letter or
/// digit: a word with one, as in `.openherd/token`, goes on.
fn wrapped(line: &str, next: &str, width: usize) -> bool {
    let words = |l: &str| l.chars().any(char::is_alphanumeric) && !l.trim().contains("   ");
    let Some(word) = next.split_whitespace().next() else {
        return false;
    };
    width >= WRAPS_FROM
        && words(line)
        && words(next)
        && word.chars().any(char::is_alphanumeric)
        && line.chars().count() + 1 + word.chars().count() > width - MARGIN
}

/// The command that shows a desktop notification here, if there's one.
pub(crate) fn notify_command(title: &str, text: &str) -> Vec<String> {
    if cfg!(target_os = "macos") {
        let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
        let script = format!(
            "display notification {} with title {}",
            quoted(text),
            quoted(title)
        );
        return vec!["osascript".into(), "-e".into(), script];
    }
    if cfg!(windows) {
        // In PowerShell's single quotes, a ' is written ''.
        let quoted = |s: &str| s.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; $n = New-Object \
             System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.Visible = $true; $n.ShowBalloonTip(8000, '{}', '{}', 'Info'); \
             Start-Sleep 9; $n.Dispose()",
            quoted(title),
            quoted(text)
        );
        // No -WindowStyle Hidden: it hides the console PowerShell is in, which may be the
        // person's. `notify` gives it none.
        let args = ["powershell", "-NoProfile", "-NonInteractive", "-Command"];
        return args
            .iter()
            .map(|a| (*a).to_string())
            .chain([script])
            .collect();
    }
    vec!["notify-send".into(), title.into(), text.into()]
}

/// Tells the person, on their desktop, that the agent asks them something.
pub(super) fn tell_asking(name: &str) {
    notify(
        &format!("OpenHerd: {name}"),
        &format!("{name} asks you something. Run: openherd open {name}"),
    );
}

/// A desktop notification for the person, in the runner's own words. Nothing when this computer
/// has no way to show one.
pub(crate) fn notify(title: &str, text: &str) {
    let command = notify_command(title, text);
    let args: Vec<&str> = command.iter().map(String::as_str).collect();
    if cfg!(windows) {
        // Its balloon stays a few seconds: the runner doesn't wait for it.
        if let Some((program, rest)) = args.split_first() {
            let mut cmd = std::process::Command::new(program);
            cmd.args(rest)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            let _ = crate::run::no_window(&mut cmd).spawn();
        }
        return;
    }
    crate::run::sh(&args);
}
