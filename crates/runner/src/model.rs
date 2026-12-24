//! The model an agent's app runs with, and how hard it thinks: what the person chose for this
//! agent, kept in its record and given to its app each time it starts. The other agents of the
//! same app, which share its settings in the box, keep theirs.

use serde::{Deserialize, Serialize};

use crate::agents::{Meta, cli_name, save_meta};
use crate::fail::stop;
use crate::{listen, ui};

/// What takes a choice back: the app's own default again.
const DEFAULT: &str = "default";

/// The model an agent runs with, and how hard it thinks. None is its app's default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, clap::Args)]
pub(crate) struct Model {
    /// The model, as the app names it (opus, say), or default.
    #[arg(long, value_name = "MODEL")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    /// How hard it thinks, as the app names it (low, medium, high), or default.
    #[arg(long, value_name = "LEVEL")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effort: Option<String>,
}

impl Model {
    /// Whether nothing was chosen.
    pub(crate) fn is_none(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }

    /// This, with what `new` chooses in its place, for the agent app `agent`.
    pub(crate) fn with(&self, new: &Self, agent: &str) -> anyhow::Result<Self> {
        let chosen = |new: &Option<String>, old: &Option<String>| match new.as_deref() {
            None => Ok(old.clone()),
            Some(DEFAULT) => Ok(None),
            Some(name) if plain(name) => Ok(Some(name.to_string())),
            Some(name) => Err(stop!("{name} isn't a name an app would know.")),
        };
        let all = Self {
            model: chosen(&new.model, &self.model)?,
            effort: chosen(&new.effort, &self.effort)?,
        };
        if agent == "opencode" && all.effort.is_some() {
            return Err(stop!(
                "OpenCode takes only a model (--model PROVIDER/MODEL). How hard it thinks is set \
                 in its own terminal, with /variants."
            ));
        }
        Ok(all)
    }

    /// The options that start the agent app `agent` with it.
    pub(crate) fn options(&self, agent: &str) -> Vec<String> {
        let model = self
            .model
            .iter()
            .flat_map(|m| ["--model".into(), m.clone()]);
        let effort = self.effort.iter().flat_map(|e| match agent {
            "codex" => ["-c".into(), format!("model_reasoning_effort=\"{e}\"")],
            "copilot" | "grok" => ["--reasoning-effort".into(), e.clone()],
            _ => ["--effort".into(), e.clone()],
        });
        model.chain(effort).collect()
    }

    /// It, in words: `opus, high effort`.
    pub(crate) fn words(&self) -> String {
        let model = self.model.as_deref().unwrap_or("its app's default model");
        match &self.effort {
            Some(effort) => format!("{model}, {effort} effort"),
            None => model.to_string(),
        }
    }
}

/// Whether an app's option may hold `name`: a model's name or an effort, and nothing that could
/// be read as another option or a setting.
fn plain(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:[]@".contains(c))
}

/// `openherd model`: gives the agent what `new` chooses, and says what it runs with. Its app is
/// reopened with it in the same conversation, once the agent is idle.
pub(crate) fn change(mut meta: Meta, new: &Model) -> anyhow::Result<()> {
    let (name, app) = (meta.name.clone(), cli_name(&meta));
    let model = meta.model.with(new, &meta.agent)?;
    if model == meta.model {
        ui::say(&format!("{name} runs {app} with {}.", model.words()));
        return Ok(());
    }
    meta.model = model;
    save_meta(&meta)?;
    let when = match listen::reopen(&meta)? {
        None => "from when it's started again",
        Some(true) => "now, in the same conversation",
        Some(false) => "once it's done with what it's doing, in the same conversation",
    };
    ui::say(&format!(
        "{name} runs {app} with {}, {when}.",
        meta.model.words()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fail::said;

    fn of(model: &str, effort: &str) -> Model {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Model {
            model: some(model),
            effort: some(effort),
        }
    }

    #[test]
    fn a_choice_takes_the_place_of_the_one_before_and_default_takes_it_back() {
        let first = Model::default()
            .with(&of("opus", "high"), "claude")
            .unwrap();
        assert_eq!(first, of("opus", "high"));
        assert_eq!(
            first.with(&of("sonnet", ""), "claude").unwrap(),
            of("sonnet", "high")
        );
        assert_eq!(
            first.with(&of("default", "default"), "claude").unwrap(),
            Model::default()
        );
    }

    #[test]
    fn a_name_that_could_be_another_option_is_refused() {
        for name in ["--yolo", "x\" y=\"z", "a b", "-c", ""] {
            let new = Model {
                model: None,
                effort: Some(name.into()),
            };
            assert!(Model::default().with(&new, "codex").is_err(), "{name}");
        }
        for name in [
            "opus[1m]",
            "opencode/big-pickle",
            "gpt-5.6-sol",
            "claude-opus-5-6",
        ] {
            assert!(
                Model::default().with(&of(name, ""), "claude").is_ok(),
                "{name}"
            );
        }
    }

    #[test]
    fn opencode_says_where_its_effort_is_set() {
        let e = Model::default().with(&of("", "high"), "opencode");
        assert!(said(&e.unwrap_err()).contains("/variants"));
    }

    #[test]
    fn it_reads_in_words() {
        assert_eq!(of("opus", "high").words(), "opus, high effort");
        assert_eq!(of("", "low").words(), "its app's default model, low effort");
    }
}
