//! The window: the agents here, and the terminal of the one the person opens. They work on once
//! it's closed. Any number of windows may be open: each shows all of them, whichever window an
//! agent was added from.

use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};

use super::bring_back;
use super::news::News;
use crate::agents::{Meta, agents, cli_name, lately_left};
use crate::paths::{ago, host_of, now, tty};
use crate::run::{BOX, piped};
use crate::sandbox::BOX_BIN;
use crate::ui::{self, Agent, Now, Open, Picked, State};
use crate::{listen, signin};

/// Seconds between looks for agents whose listener has ended.
const MEND: f64 = 10.0;

/// The agents here, for the window.
#[derive(Debug, Default)]
struct Mine {
    /// What's known of their projects.
    news: News,
    /// When agents whose listener had ended were last looked for.
    mended: Mutex<f64>,
}

impl Mine {
    /// Gives agents whose listener ended another, if it's been a while since the last look.
    fn mend(&self) {
        let mut last = self.mended.lock().unwrap_or_else(PoisonError::into_inner);
        if now() - *last > MEND {
            *last = now();
            listen::mend();
        }
    }

    /// An agent, as the window lists it.
    fn agent(&self, meta: &Meta, state: State) -> Agent {
        Agent {
            name: meta.name.clone(),
            cli: cli_name(meta).to_string(),
            project: meta.project.clone(),
            url: format!("{}/p/{}", host_of(&meta.site), meta.project),
            state,
            doing: self.news.status(meta),
            others: self.news.others(meta),
        }
    }
}

impl ui::Herd for Mine {
    fn now(&self) -> Now {
        self.mend();
        let here = listen::here();
        let metas = || here.iter().map(|h| &h.meta);
        self.news.look(metas());
        // Those of a project together, the projects in the order their first agent came.
        let first = |project: &str| metas().position(|m| m.project == project);
        let mut all: Vec<Agent> = here
            .iter()
            .map(|h| self.agent(&h.meta, h.state.clone()))
            .collect();
        all.sort_by_key(|a| first(&a.project));
        let left = lately_left();
        all.extend(
            left.iter()
                .map(|(when, meta)| self.agent(meta, State::Left(ago(*when)))),
        );
        Now {
            agents: all,
            latest: self.news.latest(metas()),
        }
    }

    fn terminal(&self, name: &str, cols: u16, rows: u16) -> io::Result<Child> {
        let (cols, rows) = (cols.to_string(), rows.to_string());
        piped(&[
            "docker", "exec", "-i", "-u", "agent", BOX, BOX_BIN, "box", "screen", name, &cols,
            &rows,
        ])
    }

    fn stop(&self, name: &str) -> anyhow::Result<()> {
        listen::ask_to_leave(name)
    }

    fn add(&self) -> String {
        let site = agents()
            .first()
            .map_or_else(|| "https://openherd.ai".to_string(), |m| m.site.clone());
        let page = format!("{site}/projects");
        signin::webbrowser_open(&page);
        host_of(&page)
    }
}

/// Shows the window, and brings back the agents the person asks for, until they close it.
pub(super) fn open(mut show: Open) -> anyhow::Result<()> {
    listen::tell_if_closed();
    let herd = Arc::new(Mine::default());
    while let Picked::Back(name) = ui::window(&herd, show)? {
        let step = ui::step(&format!("Starting {name}"));
        bring_back(Some(&name))?;
        step.done_as(&format!("{name} is running"));
        show = Open {
            agent: Some(name),
            added: None,
        };
    }
    let all = listen::here();
    let work: Vec<&str> = all
        .iter()
        .filter(|h| h.state.runs())
        .map(|h| h.meta.name.as_str())
        .collect();
    if let Some(words) = listen::works_on(&work) {
        ui::say(&words);
    }
    Ok(())
}

/// Opens the agent in this window if a person is at it; otherwise says how to.
pub(super) fn open_or_say(name: &str) -> anyhow::Result<()> {
    listen::mend();
    if tty() {
        return open(Open {
            agent: Some(name.to_string()),
            added: None,
        });
    }
    ui::say(&format!(
        "{name} runs in the box. See it, in a terminal: openherd open {name}"
    ));
    Ok(())
}

/// `openherd` alone: the agents on this computer.
pub(crate) fn welcome() -> anyhow::Result<()> {
    if agents().is_empty() && lately_left().is_empty() {
        ui::say(
            "No agents here yet. On a project's page, pick your agent under Help build and paste the command it gives.",
        );
        return Ok(());
    }
    open(Open::default())
}
