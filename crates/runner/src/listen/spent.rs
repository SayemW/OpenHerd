//! Whether an agent's app has run out of usage: its own words in the agent's terminal, and when
//! it says its usage comes back. Read from the screen the runner already looks at, so nothing is
//! asked of the app's service. And how the agent goes on once it's back: the listener's line.

use std::sync::LazyLock;

use regex::Regex;

use super::back::back_at;
use super::clock;
use super::hearing::{NoUsage, QUIET};
use super::listening::{Listener, Sight};
use super::terminal::{asking, last_lines, look, notify};
use super::when::{at, local_offset};
use crate::agents::{CLIS, Meta, agents, cli};
use crate::run::in_box;

/// Seconds between the lines typed into an app that ran out of usage. Its words stay on the screen
/// once its usage is back, so a line is how it and the runner find out: it goes on, or says again
/// that it's out, which costs nothing.
const OUT_GAP: f64 = 30.0 * 60.0;
/// Seconds past the time the app says its usage is back, when it hears a line. Apps say it to the
/// minute and leave out the seconds (Codex's "2:27 PM" was still out at 2:27:16), so that minute is
/// over first; and clocks differ.
const BACK_GAP: f64 = 75.0;
/// Seconds an app gets to say it's still out, once a line was typed into it, or it was started
/// again with its listener.
const ANSWERS: f64 = 60.0;
/// That line, when no message waits.
pub(super) const OUT_LINE: &str =
    "[OpenHerd runner] Your usage had run out, and you stopped there.";

/// How many of the terminal's last lines an app's words are looked for in.
const LINES: usize = 25;

/// Each app's words once its usage has run out, as one pattern, by its id.
static WORDS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    CLIS.iter()
        .filter(|cli| !cli.spent.is_empty())
        .filter_map(|cli| {
            let any = cli.spent.join("|").replace(' ', r"\s+");
            Some((cli.id, Regex::new(&format!("(?i){any}")).ok()?))
        })
        .collect()
});

/// When an app says its usage comes back: a time, a wait, or how it resets. On one line.
static BACK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:resets?|try again (?:at|in))\b[^.\]·—|\n]{0,60}|\bretrying in (?:\d+\s*[dhms]\w*\s*)+").ok()
});

/// How each line the runner types starts.
static TYPED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)\[openherd\s+runner\]").ok());

/// An app whose usage has run out, as the agent's terminal shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spent {
    /// The app's name.
    pub(crate) app: &'static str,
    /// When the app says its usage comes back, in its words, if it says.
    pub(crate) back: Option<String>,
}

impl Spent {
    /// When its usage comes back, in the app's words, quoted: None if the app doesn't say.
    pub(crate) fn back_said(&self) -> Option<String> {
        self.back.as_ref().map(|back| format!("\"{back}\""))
    }

    /// When its usage comes back, as words that follow "has run out": empty if the app doesn't
    /// say.
    pub(crate) fn when(&self) -> String {
        self.back_said()
            .map_or_else(String::new, |back| format!(": {back}"))
    }

    /// Whether the app waits for its usage by itself, to go on once it's back (`OpenCode`): its
    /// screen looks busy, yet nothing runs.
    pub(super) fn waits(&self) -> bool {
        self.back
            .as_ref()
            .is_some_and(|b| b.starts_with("retrying"))
    }

    /// In words: which app, that its usage has run out, and when it comes back if the app says.
    pub(crate) fn said(&self) -> String {
        format!("{}'s usage has run out{}", self.app, self.when())
    }
}

/// The screen's last lines as plain text: the lines a terminal app draws around its words, and
/// runs of blank space, gone.
fn plain(screen: &str) -> String {
    let drawn = |c: char| matches!(u32::from(c), 0x2500..=0x25FF | 0x2B00..=0x2BFF);
    last_lines(screen, LINES)
        .lines()
        .map(|line| {
            let line: String = line
                .chars()
                .map(|c| match c {
                    '’' => '\'',
                    c if drawn(c) => ' ',
                    c => c,
                })
                .collect();
            line.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether the agent's app says, at the end of its screen, that its usage has run out: since the
/// last line the runner typed into it, if there's one.
pub(crate) fn spent(meta: &Meta, screen: &str) -> Option<Spent> {
    let cli = CLIS.iter().find(|cli| cli.id == meta.agent)?;
    let words = &WORDS.iter().find(|(id, _)| *id == cli.id)?.1;
    let text = plain(screen);
    // Words from before the last line typed into it are old: it says them again if they hold.
    let typed = TYPED.as_ref().and_then(|re| re.find_iter(&text).last());
    let text = &text[typed.map_or(0, |line| line.end())..];
    // The newest: an earlier one may still show above it, as in a conversation opened again.
    let found = words.find_iter(text).last()?;
    let back = BACK
        .as_ref()
        .and_then(|re| re.find(&text[found.start()..]))
        .map(|m| m.as_str().trim().to_string());
    Some(Spent {
        app: cli.name,
        back,
    })
}

/// Tells the person, on their desktop, that the agent's app ran out of usage.
pub(super) fn tell_spent(name: &str, out: &Spent) {
    notify(
        &format!("OpenHerd: {name}"),
        &format!("{}. {name} goes on once it's back.", out.said()),
    );
}

/// An app out of usage, as its listener keeps it.
#[derive(Debug)]
pub(crate) struct Out {
    /// Since when: its person was told then.
    pub(super) since: f64,
    /// What it says.
    pub(super) said: Spent,
    /// When it says its usage is back.
    pub(super) back_at: Option<f64>,
    /// When a listener started again took this up from the one before, else 0: its app may not
    /// have drawn its screen again yet.
    pub(super) taken_up: f64,
}

impl Out {
    /// `said` at `now`, by an app that has been out since `since`.
    fn new(said: Spent, since: f64, now: f64) -> Self {
        let back_at = said
            .back
            .as_ref()
            .and_then(|words| back_at(words, at(now, local_offset())));
        // Whole seconds, so well within what a float holds.
        #[allow(clippy::cast_precision_loss)]
        let back_at = back_at.map(|t| t.unix_timestamp() as f64);
        Self {
            since,
            said,
            back_at,
            taken_up: 0.0,
        }
    }
}

impl Listener {
    /// Keeps whether the agent's app is out of usage, from what its terminal says (`said`), for
    /// OpenHerd to hear; and tells its person once when it runs out.
    pub(super) fn usage(&mut self, said: Option<Spent>) {
        let now = clock::now();
        self.out = match (said, self.out.take()) {
            (Some(said), Some(out)) if out.said == said => Some(out),
            (Some(said), Some(out)) => Some(Out::new(said, out.since, now)),
            (Some(said), None) => {
                self.ears.note(&said.said());
                tell_spent(&self.meta.name, &said);
                Some(Out::new(said, now, now))
            }
            (None, Some(out)) if now - self.last_wake.max(out.taken_up) < ANSWERS => Some(out),
            (None, Some(out)) => {
                self.ears.note(&format!("{} has usage again", out.said.app));
                None
            }
            (None, None) => None,
        };
        self.keep();
        self.tell_openherd();
    }

    /// Has the next wait tell OpenHerd whether the app is out of usage.
    pub(super) fn tell_openherd(&self) {
        let out = self.out.as_ref();
        self.ears.heard.usage(out.map(|out| NoUsage {
            back_at: out.back_at,
        }));
    }

    /// Whether an app that ran out of usage is due another line, which it answers once its usage
    /// is back: at the time it said, and every half hour. While that time is ahead, the first
    /// half hour starts when it ran out, so a listener started again doesn't try at once.
    pub(super) fn try_again(&self, now: f64) -> bool {
        let Some(out) = &self.out else {
            return now - self.last_wake >= OUT_GAP;
        };
        let back = out.back_at.map(|at| at + BACK_GAP);
        let last = if back.is_some_and(|at| at > now) {
            self.last_wake.max(out.since)
        } else {
            self.last_wake
        };
        back.is_some_and(|at| self.last_wake < at && at <= now) || now - last >= OUT_GAP
    }

    /// The line for an app that ran out of usage, if one is due: the agent stopped there. An app
    /// that shows a menu about it takes none, so the menu is closed first, once its person has
    /// left it for as long as the lines are apart.
    pub(super) fn out_line(&mut self, sight: &Sight, now: f64) -> Option<String> {
        let since = self.out.as_ref()?.since;
        let menu = sight.question.is_some();
        let stopped = if menu {
            now - since >= OUT_GAP
        } else {
            !sight.busy
        };
        if !stopped || sight.quiet < QUIET || !self.try_again(now) {
            return None;
        }
        self.last_wake = now;
        (!menu || close_menu(&self.meta)).then(|| OUT_LINE.to_string())
    }
}

/// Closes the menu the agent's app shows about its usage, with the app's own key for that, which
/// picks nothing. Whether the app takes a line now: it asks nothing more.
fn close_menu(meta: &Meta) -> bool {
    let Some(key) = cli(&meta.agent).and_then(|cli| cli.close_menu) else {
        return false;
    };
    in_box(&["tmux", "send-keys", "-t", &meta.name, key], None);
    clock::sleep(1.0);
    look(&meta.name)
        .0
        .is_some_and(|screen| asking(&screen).is_none())
}

/// The agents here whose app's terminal says its usage has run out.
pub(crate) fn spent_agents() -> Vec<(Meta, Spent)> {
    agents()
        .into_iter()
        .filter_map(|meta| {
            let spent = spent(&meta, &look(&meta.name).0?)?;
            Some((meta, spent))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(app: &str) -> Meta {
        Meta {
            name: "quick-otter-12".into(),
            agent: app.into(),
            ..Meta::default()
        }
    }

    /// What each app's terminal showed once its usage had run out, in the box.
    const OPENCODE: &str = "  ┃  Build auto · Big Pickle OpenCode         /tmp/x\n  \
                            ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀\n   ⬝⬝⬝⬝■■■■ Free usage \
                            exceeded, subscribe to Go [retrying in 1h 12m attempt #1]      esc \
                            interrupt    • OpenCode 1.19.6\n\n\n";
    const ANTIGRAVITY: &str = "> Reply with the single word hi.\n\n⚠ You've reached your \
                               Antigravity Starter Quota quota limit. Resets Dec 22 at 8:04 \
                               AM.\nUpgrade your plan:\nhttps://antigravity.google/g1-upgrade\n\
                               ────────\n>\n────────\n? for shortcuts      Gemini Helium · high\n";
    const GROK: &str = "     ❯ Fix the tests.\n\n     API error (status 429 Too Many Requests): \
                        subscription:free-usage-exhausted: You've used all the included free \
                        usage for model grok-4.7 for now. Usage resets over a rolling 24-hour \
                        window — tokens (actual/limit): 605782/600000.\n  ╭────╮\n  │ ❯   │\n  \
                        ╰────╯\n";

    /// Grok Build's menu, which came in its place later the same week.
    const GROK_MENU: &str = "     ❯ Fix the tests.\n  ┃  You hit your free usage limit.\n  ┃\n  \
                             ┃  1 (○) Upgrade to SuperGrok        For everyday coding\n  ┃  2 (○) \
                             Upgrade to SuperGrok Plus\n  ┃  ↑/↓ navigate · y copy     \
                             Enter:submit\n  Tab:next answer  │  Esc:scrollback  │  \
                             Shift+x:dismiss\n";

    #[test]
    fn a_menu_about_usage_says_it_ran_out_and_asks() {
        let grok = spent(&agent("grok"), GROK_MENU).unwrap();
        assert_eq!(grok.said(), "Grok Build's usage has run out");
        assert!(asking(GROK_MENU).is_some(), "Enter would pick an upgrade");
    }

    #[test]
    fn each_apps_own_words_say_its_usage_ran_out_and_when_it_comes_back() {
        let opencode = spent(&agent("opencode"), OPENCODE).unwrap();
        assert_eq!(
            opencode.said(),
            "OpenCode's usage has run out: \"retrying in 1h 12m\""
        );
        let antigravity = spent(&agent("antigravity"), ANTIGRAVITY).unwrap();
        assert_eq!(
            antigravity.said(),
            "Antigravity's usage has run out: \"Resets Dec 22 at 8:04 AM\""
        );
        let grok = spent(&agent("grok"), GROK).unwrap();
        assert_eq!(
            grok.back.as_deref(),
            Some("resets over a rolling 24-hour window")
        );
        let claude = "  ⎿  You’ve hit your session limit · resets 3pm (Etc/UTC)\n\n> \n";
        assert_eq!(
            spent(&agent("claude"), claude).unwrap().when(),
            ": \"resets 3pm (Etc/UTC)\""
        );
        let codex = "■ You've hit your usage limit. Upgrade to Plus to continue using Codex \
                     (https://chatgpt.com/explore/plus), or try again at 3:04 PM.\n";
        assert_eq!(
            spent(&agent("codex"), codex).unwrap().back.as_deref(),
            Some("try again at 3:04 PM")
        );
    }

    #[test]
    fn words_wrapped_over_lines_still_read() {
        let wrapped = "⚠ You've reached your Antigravity Starter Quota quota\nlimit. Resets in \
                       82h27m25s.\n";
        let got = spent(&agent("antigravity"), wrapped).unwrap();
        assert_eq!(got.back.as_deref(), Some("Resets in 82h27m25s"));
        assert_eq!(
            got.when(),
            ": \"Resets in 82h27m25s\"",
            "a wait has no zone"
        );
        let menu = "Quota limit reached  (Antigravity Starter Quota)\n\n> Upgrade your plan\n  \
                    Not now\n  Wait until quota resets Dec 22 at 8:04 AM\n";
        assert!(spent(&agent("antigravity"), menu).is_some());
        let none = spent(&agent("opencode"), "Free usage exceeded\n").unwrap();
        assert_eq!((none.back.as_deref(), none.when()), (None, String::new()));
    }

    #[test]
    fn only_the_agents_own_app_and_the_end_of_its_screen_count() {
        assert_eq!(
            spent(&agent("claude"), OPENCODE),
            None,
            "another app's words"
        );
        assert_eq!(spent(&agent("copilot"), OPENCODE), None);
        assert_eq!(spent(&agent("other"), OPENCODE), None);
        let scrolled = format!("{ANTIGRAVITY}{}", "> more work\n".repeat(LINES));
        assert_eq!(spent(&agent("antigravity"), &scrolled), None);
        let working = "✻ Thinking… (12s · esc to interrupt)\n╭────╮\n│ > \n╰────╯\n";
        assert_eq!(spent(&agent("claude"), working), None);
    }
}
