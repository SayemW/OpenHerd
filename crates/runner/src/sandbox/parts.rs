//! What the person sees while Docker builds the box: the part it's at, how long that has taken,
//! and a ✓ when it's done. Docker names each step of the Dockerfile as it starts it.

use std::time::{Duration, Instant};

use crate::ui::{self, Step, took};

/// The box's parts, in the order they're built: words that only the steps that start one have, and
/// what it is. A step with none of them belongs to the part before it.
pub(super) const PARTS: [(&[&str], &str); 6] = [
    (&["FROM "], "Linux, with Node.js"),
    (
        &["build-essential", "npm install -g pnpm"],
        "Git, Python, C and everyday tools",
    ),
    (&["playwright install"], "A browser for the agents"),
    (
        &["@anthropic-ai/claude-code"],
        "Claude Code, Codex and the other agent apps",
    ),
    (&["antigravity.google"], "Antigravity"),
    (
        &["copilot --version", "COPY ", "exporting to"],
        "Putting the box together",
    ),
];
/// What Docker still had from an earlier build passes faster than this, and isn't shown.
const SHOWN_FROM: Duration = Duration::from_secs(1);

/// A build's parts, shown as Docker gets to them. Dropped halfway, it shows a ✗ at the part that
/// failed.
#[derive(Debug, Default)]
pub(super) struct Parts {
    /// The part being built: where it is in [`PARTS`], its line of the checklist, and since when.
    now: Option<(usize, Step, Instant)>,
}

impl Parts {
    /// Docker wrote `line`: the part it starts, if it's a later one, is the one being built.
    pub(super) fn heard(&mut self, line: &str) {
        let Some(part) = part_of(line) else { return };
        if self.now.as_ref().is_none_or(|(now, ..)| *now < part) {
            self.done();
            self.now = Some((part, ui::step(PARTS[part].1), Instant::now()));
        }
    }

    /// The part being built is done.
    pub(super) fn done(&mut self) {
        if let Some((part, step, since)) = self.now.take() {
            let time = since.elapsed();
            if time < SHOWN_FROM {
                step.unsaid();
            } else {
                step.done_as(&format!("{} ({})", PARTS[part].1, took(time)));
            }
        }
    }
}

/// The part a line of Docker's starts, as its place in [`PARTS`]: `#7 [ 3/17] RUN …` and
/// `#24 exporting to image`, or `Step 3/25 : RUN …` from a Docker without `BuildKit`. What the
/// steps themselves write comes after a time (`#7 1.234 …`), and starts none.
pub(super) fn part_of(line: &str) -> Option<usize> {
    let step = line.strip_prefix("Step ").or_else(|| {
        let (number, rest) = line.strip_prefix('#')?.split_once(' ')?;
        let starts = rest.starts_with('[') || rest.starts_with("exporting to");
        (number.parse::<u32>().is_ok() && starts).then_some(rest)
    })?;
    PARTS
        .iter()
        .position(|(words, _)| words.iter().any(|w| step.contains(w)))
}
