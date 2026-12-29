//! What an agent asks its person: `openherd ask`, which it runs in the box, leaves the question in
//! its folder. Every look at the terminals reads it, so the agent shows as asking, and the
//! person's own app hears of it (`openherd wait`, in `waiting`). It's gone once someone answered:
//! `openherd say` takes it away, and so does a look, once a key was pressed in the agent's terminal
//! after it was asked.

use std::io::Write as _;
use std::path::Path;

use crate::fail::stop;
use crate::run::{QUESTION, WORK, in_box};

/// A function for a script in the box: what the agent `$1`, with its folder in `$2`, asked, unless
/// someone pressed a key in its terminal since. A window that opens says things of its own there,
/// at once: those are no keys.
pub(super) const ASKED: &str = "asked() { f=\"$2/$1/.openherd/question\"; \
    k=$(tmux list-clients -t \"$1\" -F \"#{client_activity} #{client_created}\" 2>/dev/null | \
    awk '$1 > $2 + 2 && $1 > k { k = $1 } END { print k }'); \
    if [ -n \"$k\" ]; then find \"$f\" ! -newermt \"@$k\" -delete 2>/dev/null; fi; \
    head -c 4000 \"$f\" 2>/dev/null; }; ";

/// Leaves `question` for the person, from anywhere in the agent's folder. One asked before, and
/// not answered yet, stays above it.
pub(crate) fn ask(from: &Path, question: &str) -> anyhow::Result<()> {
    let question = question.trim();
    if question.is_empty() {
        return Err(stop!("Say what you ask: openherd ask 'QUESTION'"));
    }
    let own = |folder: &&Path| folder.join(".openherd").join("token").is_file();
    let Some(folder) = from.ancestors().find(own) else {
        return Err(stop!(
            "`openherd ask` is how an agent in the box asks its person something. If that's you, \
             run it in your own folder: {WORK}/NAME"
        ));
    };
    let mut file = std::fs::File::options()
        .create(true)
        .append(true)
        .open(folder.join(QUESTION))?;
    writeln!(file, "{question}")?;
    println!("Asked. The answer comes as a message in this chat.");
    Ok(())
}

/// The question in what a look read of its file: on one line, with nothing a terminal would obey.
pub(super) fn question(read: &str) -> Option<String> {
    let words: Vec<&str> = read
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// What the agent asked its person, if anything.
pub(super) fn asked(name: &str) -> Option<String> {
    let script = format!("{ASKED}asked \"$1\" \"$2\"");
    question(&in_box(&["sh", "-c", &script, "sh", name, WORK], None).stdout)
}

/// Takes away what the agent asked: its person answered.
pub(super) fn answered(name: &str) {
    in_box(&["rm", "-f", &format!("{WORK}/{name}/{QUESTION}")], None);
}
