//! What a listener knows of an app out of usage, kept in `agents/NAME.usage`. An update starts the
//! listener again, and before the app has drawn its conversation its screen doesn't say it's out:
//! the next listener goes on from here, so the agent hears no line too early, its person isn't
//! told twice, and OpenHerd hears it from the first wait on.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::clock;
use super::listening::Listener;
use super::spent::{Out, Spent};
use crate::agents::cli;
use crate::paths::{path, write_private};

/// An app out of usage, as it's kept: times are in seconds since 1970.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// Since when.
    since: f64,
    /// When the app says its usage is back, in its words.
    back: Option<String>,
    /// The same as a time.
    back_at: Option<f64>,
    /// When the agent last heard a line.
    last_wake: f64,
}

/// Where it's kept.
pub(crate) fn usage_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.usage")])
}

impl Listener {
    /// Goes on from what the listener before this one knew, if the app was out of usage.
    pub(crate) fn take_up(&mut self) {
        let text = std::fs::read_to_string(usage_file(&self.meta.name)).ok();
        let kept: Option<Kept> = text.and_then(|t| serde_json::from_str(&t).ok());
        let (Some(kept), Some(cli)) = (kept, cli(&self.meta.agent)) else {
            return;
        };
        self.last_wake = kept.last_wake;
        self.out = Some(Out {
            since: kept.since,
            said: Spent {
                app: cli.name,
                back: kept.back.clone(),
            },
            back_at: kept.back_at,
            taken_up: clock::now(),
        });
        self.kept = Some(kept);
        self.tell_openherd();
    }

    /// Keeps whether the app is out of usage for the next listener, if that has changed.
    pub(super) fn keep(&mut self) {
        let now = self.out.as_ref().map(|out| Kept {
            since: out.since,
            back: out.said.back.clone(),
            back_at: out.back_at,
            last_wake: self.last_wake,
        });
        if now == self.kept {
            return;
        }
        let file = usage_file(&self.meta.name);
        let done = match &now {
            Some(kept) => serde_json::to_string(kept)
                .map_err(anyhow::Error::from)
                .and_then(|text| write_private(&file, &text)),
            None => std::fs::remove_file(&file).map_err(anyhow::Error::from),
        };
        if let Err(e) = done {
            let file = file.display();
            self.ears.note(&format!("couldn't update {file}: {e:#}"));
        }
        self.kept = now;
    }
}
