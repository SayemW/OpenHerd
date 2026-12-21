//! The first line for a CLI that drops the one it's started with. `OpenCode` 1.19.6 takes
//! `--prompt` in a new conversation, and ignores it when it goes on with one. So there the
//! agent's terminal types the line itself, once the CLI's screen is up.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the terminal is looked at.
const LOOK: Duration = Duration::from_millis(200);
/// How long the CLI's screen must stay the same before it takes a line.
const STILL: Duration = Duration::from_secs(1);
/// How long that may take: then the line is typed all the same.
const PATIENCE: Duration = Duration::from_secs(60);

/// The CLI's screen, as last seen, and since when it has been the same.
#[derive(Debug, Default)]
struct Seen {
    screen: Option<String>,
    since: Duration,
}

impl Seen {
    /// Whether the CLI takes a line now, `at` since it started: its `screen` (None before it
    /// draws one) has been the same for [`STILL`], or its time is up.
    fn ready(&mut self, screen: Option<String>, at: Duration) -> bool {
        if screen != self.screen {
            self.screen = screen;
            self.since = at;
        }
        (self.screen.is_some() && at.saturating_sub(self.since) >= STILL) || at >= PATIENCE
    }
}

/// What tmux says to `args`.
fn tmux(args: &[&str]) -> String {
    Command::new("tmux")
        .args(args)
        .output()
        .map_or_default(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The CLI's own screen in `pane`: None while the terminal still shows what was there before it,
/// or the CLI has drawn nothing yet.
fn screen(pane: &str) -> Option<String> {
    let both = ["display", "-p", "-t", pane, "#{alternate_on}", ";"];
    let said = tmux(&[&both[..], &["capture-pane", "-p", "-t", pane]].concat());
    let (its_own, screen) = said.split_once('\n')?;
    (its_own == "1" && !screen.trim().is_empty()).then(|| screen.to_string())
}

/// Types `line` and Enter into this terminal, once the CLI that just started in it takes one.
/// Nothing is typed once the CLI has `quit`.
pub(super) fn type_when_ready(line: &str, quit: &AtomicBool) {
    let Ok(pane) = std::env::var("TMUX_PANE") else {
        return;
    };
    let began = Instant::now();
    let mut seen = Seen::default();
    while !seen.ready(screen(&pane), began.elapsed()) {
        std::thread::sleep(LOOK);
        if quit.load(Ordering::Relaxed) {
            return;
        }
    }
    tmux(&["send-keys", "-t", &pane, "-l", "--", line]);
    std::thread::sleep(LOOK * 2);
    tmux(&["send-keys", "-t", &pane, "Enter"]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_waits_until_the_clis_screen_holds_still() {
        let at = Duration::from_millis;
        let shows = |s: &str| Some(s.to_string());
        let mut seen = Seen::default();
        assert!(!seen.ready(None, at(0)));
        assert!(!seen.ready(None, at(5000)), "it has drawn nothing yet");
        assert!(!seen.ready(shows("Loading"), at(5200)));
        assert!(!seen.ready(shows("Ask anything"), at(6300)), "it changed");
        assert!(!seen.ready(shows("Ask anything"), at(7200)));
        assert!(seen.ready(shows("Ask anything"), at(7300)));
    }

    #[test]
    fn a_screen_that_never_holds_still_gets_the_line_in_the_end() {
        let mut seen = Seen::default();
        let mut at = Duration::ZERO;
        while !seen.ready(Some(format!("{at:?}")), at) {
            at += LOOK;
        }
        assert_eq!(at, PATIENCE);
    }
}
