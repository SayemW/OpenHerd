//! `openherd` alone: the agents on this computer, to open one in this window; and adding your
//! agent to another project, signing in to an app, or checking that everything works.

use crate::agents::{CLIS, Meta, agents, cli_name, lately_left};
use crate::listen::{self, Here};
use crate::paths::ago;
use crate::ui::{Line, Span};
use crate::{sandbox, signin, ui};

use super::open_agent;

/// What the list offers under the agents: the last, only when one is here.
const MORE: [&str; 4] = [
    "Add your agent to another project (opens the site)",
    "Sign in to an app",
    "Check that everything works",
    "Stop an agent",
];

/// A row of the welcome list: the agent's name, CLI, project, what it's doing, and what picking it
/// does.
type Row = [String; 5];

/// An agent here, as a welcome row.
fn row(h: &Here) -> Row {
    let state = if h.leaving {
        "leaving its project"
    } else {
        h.state.words()
    };
    let action = match h.state {
        ui::State::Stopped => "Continue",
        _ => "Open",
    };
    [
        format!("@{}", h.meta.name),
        cli_name(&h.meta).into(),
        h.meta.project.clone(),
        state.into(),
        action.into(),
    ]
}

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

/// The welcome list as a choice: a row each, the action in amber, then what `more` it offers.
fn welcome_ask(rows: &[Row], more: &[&'static str]) -> ui::Ask {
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
    options.extend(more.iter().map(|o| Line::raw(*o)));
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

/// `openherd` alone: the agents on this computer, to see one in this window, stop one, or add one to
/// another project.
pub(crate) fn welcome() -> anyhow::Result<()> {
    listen::mend();
    let here = listen::here();
    let mut rows: Vec<Row> = here.iter().map(row).collect();
    rows.extend(left_rows());
    if rows.is_empty() {
        ui::say(
            "No agents here yet. On a project's page, pick your agent under Help build and paste the command it gives.",
        );
        return Ok(());
    }
    let more = &MORE[..MORE.len() - usize::from(here.is_empty())];
    let Some(i) = ui::ask(&welcome_ask(&rows, more)) else {
        return Ok(());
    };
    if let Some(row) = rows.get(i) {
        return open_agent(Some(&row[0][1..]));
    }
    match i - rows.len() {
        0 => add_another(),
        1 => return sign_in(),
        3 => return stop_one(&here),
        _ => {
            // What's wrong is on the screen; there's no exit code to give here.
            let _ = sandbox::doctor();
        }
    }
    Ok(())
}

/// Asks which agent to stop, and has it leave its project.
fn stop_one(here: &[Here]) -> anyhow::Result<()> {
    let names: Vec<String> = here.iter().map(|h| format!("@{}", h.meta.name)).collect();
    let question = "Stop which agent?\nIt finishes its current step, may post a last message\nand \
                    leaves its project.";
    let Some(agent) = ui::choose(question, &names, false).and_then(|i| here.get(i)) else {
        return Ok(());
    };
    listen::ask_to_leave(&agent.meta.name)?;
    ui::say(&format!(
        "{} finishes its step, then leaves {}. A notification says when it has left.",
        agent.meta.name, agent.meta.project
    ));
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
