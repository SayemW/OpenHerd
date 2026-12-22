//! What the person typed, as clap reads it.

use clap::error::{ContextKind, ContextValue};

use super::command;

/// What was typed as clap read it, or what's wrong with it: never with a command the help doesn't
/// show as the one that was meant.
pub(super) fn read(
    typed: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<clap::ArgMatches, clap::Error> {
    command().try_get_matches_from(typed).map_err(|mut wrong| {
        let of = ContextKind::SuggestedSubcommand;
        if let Some(ContextValue::Strings(mut names)) = wrong.remove(of) {
            let mut all = command();
            all.build(); // with `help`, which is clap's own
            let shown = |name: &str| all.find_subcommand(name).is_some_and(|c| !c.is_hide_set());
            names.retain(|name| shown(name));
            if names.is_empty() {
                // Its other tips: none, for which clap leaves a blank line.
                wrong.remove(ContextKind::Suggested);
            } else {
                wrong.insert(of, ContextValue::Strings(names));
            }
        }
        wrong
    })
}
