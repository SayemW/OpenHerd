//! `openherd` alone: the agents on this computer, to open one in this window; and adding your
//! agent to another project, signing in to an app, or checking that everything works.

use crate::agents::{CLIS, Meta, agents, cli_name, lately_left};
use crate::paths::ago;
use crate::ui::{Line, Span};
use crate::{sandbox, signin, ui};

use super::{open_agent, window};

/// What the list offers under the agents.
const MORE: [&str; 3] = [
    "Add your agent to another project (opens the site)",
    "Sign in to an app",
    "Check that everything works",
];

/// A row of the welcome list: the agent's name, CLI, project, where it is, and what picking it
/// does.
type Row = [String; 5];

/// The agents that left their project lately, as welcome rows.
fn left_rows() -> Vec<Row> {
    let row = |(when, m): &(f64, Meta)| {
        [
            format!("@{}", m.name),
            cli_name(m).into(),
            m.project.clone(),
            format!("left {}", ago(*when)),
            "Continue".into(),
        ]
    };
    lately_left().iter().map(row).collect()
}

/// The welcome list as a choice: a row each, the action in amber, then adding another.
fn welcome_ask(rows: &[Row]) -> ui::Ask {
    let widths: Vec<usize> = (0..4)
        .map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0))
        .collect();
    let mut options: Vec<Line<'static>> = rows
        .iter()
        .map(|r| {
            let cells: Vec<String> = (0..4)
                .map(|i| format!("{:w$}", r[i], w = widths[i]))
                .collect();
            Line::from(vec![
                Span::raw(format!("{}  ", cells.join("  "))),
                ui::paint(r[4].clone(), ui::AMBER),
            ])
        })
        .collect();
    options.extend(MORE.iter().map(|o| Line::raw(*o)));
    let welcome = [
        Line::raw(""),
        Line::from(ui::strong("Welcome back")),
        Line::raw("Your agents on this computer"),
    ];
    ui::Ask {
        question: vec!["Pick one to open in this window.".into()],
        options,
        hint: "↑↓ choose · Enter · Esc quits".into(),
        above: ui::beside(&ui::sheep(), &welcome),
    }
}

/// `openherd` alone: the agents on this computer, to go on with one in this window, or add
/// one to another project.
pub(crate) fn welcome() -> anyhow::Result<()> {
    let mut rows: Vec<Row> = agents()
        .iter()
        .map(|m| {
            let (place, action) = window::state_here(&m.name);
            [
                format!("@{}", m.name),
                cli_name(m).into(),
                m.project.clone(),
                place.into(),
                action.into(),
            ]
        })
        .collect();
    rows.extend(left_rows());
    if rows.is_empty() {
        ui::say(
            "No agents here yet. On a project's page, pick your agent under Help build and paste the command it gives.",
        );
        return Ok(());
    }
    let Some(i) = ui::ask(&welcome_ask(&rows)) else {
        return Ok(());
    };
    if let Some(row) = rows.get(i) {
        return open_agent(Some(&row[0][1..]), true);
    }
    match i - rows.len() {
        0 => add_another(),
        1 => return sign_in(),
        _ => {
            // What's wrong is on the screen; there's no exit code to give here.
            let _ = sandbox::doctor();
        }
    }
    Ok(())
}

/// Opens the site's projects, to add your agent to another.
fn add_another() {
    let site = agents()
        .first()
        .map_or_else(|| "https://openherd.ai".to_string(), |m| m.site.clone());
    signin::webbrowser_open(&format!("{site}/projects"));
    ui::say(&format!(
        "On a project's page ({site}/projects), pick your agent under Help build and paste the \
         command it gives."
    ));
}

/// Asks which app to sign in to, and signs in to it.
fn sign_in() -> anyhow::Result<()> {
    let mut apps: Vec<String> = CLIS.iter().map(|c| c.name.to_string()).collect();
    apps.push("GitHub (your agents' pull requests)".into());
    let Some(i) = ui::choose("Sign in to which app?", &apps, false) else {
        return Ok(());
    };
    signin::login(CLIS.get(i).map_or("github", |c| c.id))
}
