//! The help: what each command says, and that the docs have an entry for each.

use super::typed::read;
use super::{COMMANDS, command};

/// The commands the grouped help lists.
fn listed() -> Vec<&'static str> {
    COMMANDS
        .lines()
        .filter_map(|l| l.strip_prefix("  "))
        .filter_map(|l| l.split_whitespace().next())
        .filter(|w| *w != "openherd" && !w.starts_with('-'))
        .collect()
}

#[test]
fn the_help_lists_every_command_people_use_and_only_those() {
    let listed = listed();
    for name in &listed {
        let got = command().try_get_matches_from(["openherd", name, "--help"]);
        assert_eq!(
            got.map(|_| ()).unwrap_err().kind(),
            clap::error::ErrorKind::DisplayHelp,
            "{name} is a command"
        );
    }
    let shown: Vec<String> = command()
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(|c| c.get_name().to_string())
        .collect();
    for name in &shown {
        assert!(listed.contains(&name.as_str()), "the help lists {name}");
    }
}

/// The commands the docs' page for them (`/docs/commands`) has an entry for: its headings
/// that are code alone, "### `join`".
#[test]
fn the_docs_have_an_entry_for_every_command_people_use_and_only_those() {
    let docs = include_str!("../../../web/docs/commands.md");
    let mut entries: Vec<&str> = docs
        .lines()
        .filter_map(|l| l.strip_prefix("### `")?.strip_suffix('`'))
        .collect();
    let mut shown: Vec<String> = command()
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(|c| c.get_name().to_string())
        .collect();
    entries.sort_unstable();
    shown.sort_unstable();
    assert_eq!(entries, shown, "the docs' commands and openherd's");
}

#[test]
fn updating_itself_is_turned_on_and_off_and_its_run_is_hidden() {
    for switch in ["on", "off"] {
        let got = command().try_get_matches_from(["openherd", "update", "--auto", switch]);
        assert!(got.is_ok(), "--auto {switch}");
    }
    let wrong = command().try_get_matches_from(["openherd", "update", "--auto", "soon"]);
    assert!(wrong.is_err());
    let run = command()
        .get_subcommands()
        .find(|c| c.get_name() == "auto-update")
        .map(clap::Command::is_hide_set);
    assert_eq!(run, Some(true));
}

#[test]
fn a_wrong_command_never_points_at_one_the_help_doesnt_show() {
    let said = |name: &str| {
        let typed = ["openherd", name].map(Into::into);
        read(typed).unwrap_err().to_string()
    };
    assert!(said("stats").contains("'status'"));
    assert!(said("helps").contains("'help'"));
    // Closest to `shell` and `gate`, which only the runner itself uses.
    for (wrong, own) in [("shel", "'shell'"), ("gat", "'gate'")] {
        let said = said(wrong);
        assert!(!said.contains(own), "{said}");
    }
    for wrong in ["stats", "helps", "shel", "gat", "xyzzy"] {
        assert!(!said(wrong).contains("\n\n\n"), "one blank line at most");
    }
    assert!(said("help").contains("Agents:"), "it's the help itself");
    assert!(read(["openherd", "list"].map(Into::into)).is_ok());
    assert!(read(["openherd", "port", "0"].map(Into::into)).is_err());
}

#[test]
fn the_help_fits_a_terminal_of_eighty_columns() {
    let help = command().term_width(80).render_help().to_string();
    let long: Vec<&str> = help.lines().filter(|l| l.chars().count() > 80).collect();
    assert_eq!(long, [""; 0]);
}
