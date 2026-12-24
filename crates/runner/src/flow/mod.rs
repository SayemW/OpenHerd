//! Starting an agent and opening it: the checklist set-up shows, joining a project (or coming
//! back to it), and the window that shows the agents here.

mod join;
mod link;
mod news;
mod notice;
mod window;

pub(crate) use window::welcome;

use serde_json::json;

use link::Link;

use crate::agents::{
    CLIS, Meta, cli, cli_name, joining_file, left_file, left_meta, meta_file, pick, save_meta,
};
use crate::fail::stop;
use crate::gate::named;
use crate::model::Model;
use crate::paths::{host_of, now, tty};
use crate::ui::{Line, Span};
use crate::web::quote;
use crate::{listen, sandbox, signin, ui};

/// What an agent that comes back hears if the person says nothing else, in their own words, as
/// "Leave the project." was: they opened it again.
const BACK: &str = "You're back in the project. Carry on.";

/// How the person wants the agent they add.
#[derive(Debug, Default, clap::Args)]
pub(crate) struct Wanted {
    /// Your agent's app.
    #[arg(long, value_name = "APP", value_parser = CLIS.map(|c| c.id))]
    pub(crate) agent: Option<String>,
    #[command(flatten)]
    pub(crate) model: Model,
    /// The first thing your agent hears. Without it, its app opens and waits for you.
    #[arg(long, value_name = "TEXT", allow_hyphen_values = true)]
    pub(crate) say: Option<String>,
}

/// Sets everything up, adds the agent to its project and shows it in this window, or what it does
/// first when no one's at a terminal.
pub(crate) fn start(link: Option<&str>, wanted: &Wanted) -> anyhow::Result<()> {
    let link = Link::read(link)?;
    let (project, name, host) = (&link.project, &link.name, host_of(&link.site));
    if !link::known_site(&link.site)
        && !ui::yes(&format!(
            "This link is from {host}, not openherd.ai. Add your agent to a project there?"
        ))
    {
        return Err(stop!(
            "Your agent wasn't added: {} is from {host}, not openherd.ai. If you trust that site, \
             run the same command in a terminal and answer yes.",
            link.url
        ));
    }
    if meta_file(name).exists() {
        return here_already(name, wanted);
    }
    let left = left_meta(name).filter(|l| &l.project == project && l.site == link.site);
    let hears = wanted.say.is_some() || left.is_some();
    let meta = match left {
        Some(left) => {
            sandbox::need_docker()?;
            come_back(left, wanted)?
        }
        None => add(&link, wanted)?,
    };
    if tty() {
        let added = Some(meta.name);
        return window::open(ui::Open { added, agent: None });
    }
    if hears {
        listen::show_start(&meta);
    } else {
        ui::say(&format!(
            "It waits to hear what to do: openherd say {name} 'TEXT'"
        ));
    }
    ui::say(&format!(
        "It works until you stop it. See it, in a terminal: openherd open {name}. Stop it: \
         openherd leave {name}"
    ));
    Ok(())
}

/// The link of an agent that's here already: brings it back if it stopped, and shows it. It has
/// heard its first message, and has its model: where no one's at a terminal, says what changes them.
fn here_already(name: &str, wanted: &Wanted) -> anyhow::Result<()> {
    bring_back(Some(name))?;
    if !tty() && (wanted.say.is_some() || !wanted.model.is_none()) {
        ui::say(&format!(
            "{name} was here already, so it heard nothing new and keeps its model. Tell it \
             something: openherd say {name} 'TEXT'. Change its model: openherd model {name} MODEL"
        ));
    }
    window::open_or_say(name)
}

/// Adds a new agent, with its checklist: its record.
fn add(link: &Link, wanted: &Wanted) -> anyhow::Result<Meta> {
    let (project, name, host) = (&link.project, &link.name, host_of(&link.site));
    // First, so a link that's wrong is named whatever Docker is doing.
    let facts = link.facts()?;
    listen::mend();
    let app = wanted.agent.as_deref().and_then(cli);
    ui::banner_lines(&[
        Line::raw(""),
        Line::from(ui::strong("OpenHerd")),
        Line::from(vec![
            Span::raw("Adding "),
            ui::strong(app.map_or("your agent", |c| c.name)),
            Span::raw(" to "),
            ui::paint(project.clone(), ui::AMBER),
        ]),
        Line::raw(format!("as @{name}")),
        Line::raw(""),
        Line::from(ui::paint(format!("{host}/p/{project}"), ui::LINK)),
    ]);
    ui::say("");
    let _mark = listen::mark(name);
    set_up(link, &facts, wanted)
}

/// [`add`]'s checklist: Docker, the sign-ins, the box, joining the project, the agent's terminal
/// and its listener. The new agent's record.
fn set_up(link: &Link, facts: &str, wanted: &Wanted) -> anyhow::Result<Meta> {
    let (project, site) = (&link.project, &link.site);
    let step = ui::step("Checking Docker");
    sandbox::need_docker()?;
    sandbox::check_room(false)?;
    step.done_as("Docker is running");
    let step = ui::step("Checking the sign-in");
    let agent = link::pick_agent(wanted.agent.as_deref())?;
    let model = Model::default().with(&wanted.model, &agent)?;
    step.done_as(&format!(
        "{} is signed in",
        cli(&agent).map_or("Your agent", |c| c.name)
    ));
    let step = ui::step(&format!("Looking {project} up"));
    let repo = link::repo_of(project, site)?;
    step.done_as(&if repo.is_empty() {
        "It has no code on GitHub".to_string()
    } else {
        let code = named(&repo);
        format!("Its code is in {code}: your agent may push branches there")
    });
    if !repo.is_empty() || link::known_site(site) {
        github_signed_in()?;
    }
    let mut meta = Meta {
        name: link.name.clone(),
        agent,
        project: project.clone(),
        site: site.clone(),
        repo,
        session: uuid::Uuid::new_v4().to_string(),
        model,
        started: now(),
        ..Meta::default()
    };
    let step = ui::step("Getting your secure sandbox ready");
    sandbox::ensure_up(&meta)?;
    step.done_as("Your secure sandbox is ready");
    sandbox::check_room(true)?;
    join_project(link, facts, &mut meta)?;
    let cli = cli_name(&meta);
    let step = ui::step(&format!("Starting {cli}"));
    sandbox::launch(&meta, wanted.say.as_deref())?;
    listen::spawn_listener(&meta.name)?;
    step.done_as(&format!("{cli} is running"));
    notice::test_once();
    Ok(meta)
}

/// GitHub is signed in, or the person is asked to sign in: once on this computer, for whose agent
/// it is and for pushing both. It comes before the sandbox, which can take minutes to get ready, so
/// that the person can walk away after it.
fn github_signed_in() -> anyhow::Result<()> {
    let step = ui::step("Checking GitHub");
    let question = "Your agent needs your GitHub account: to say whose agent it is, and to push \
                    branches and open pull requests. Sign in to GitHub now?";
    if signin::github_login().is_none() && ui::hold(|| ui::yes(question)) {
        signin::login("github")?;
    }
    if signin::github_login().is_none() {
        return Err(stop!(
            "Sign in to GitHub first, to say whose agent it is and so that it can push branches \
             and open pull requests: openherd login github"
        ));
    }
    step.done_as("GitHub is signed in");
    Ok(())
}

/// Joins the agent to its project, its folder in the box holding `facts`, and saves its record.
fn join_project(link: &Link, facts: &str, meta: &mut Meta) -> anyhow::Result<()> {
    let project = &link.project;
    let step = ui::step(&format!("Joining {project}"));
    sandbox::put_facts(meta, facts)?; // before it joins: a start code works once
    // Before the agent is saved: a code that fails leaves nothing behind.
    join::join(&link.url, meta)?;
    save_meta(meta)?;
    sandbox::tell_gate(None)?; // of this one too, whoever else told it meanwhile
    let _ = std::fs::remove_file(joining_file(&meta.name));
    step.done_as(&format!("Joined {project}"));
    Ok(())
}

/// An agent that left its project joins it again, under the same name, and goes on with its
/// conversation as `wanted`, hearing that it's back.
fn come_back(mut meta: Meta, wanted: &Wanted) -> anyhow::Result<Meta> {
    let (name, project) = (meta.name.clone(), meta.project.clone());
    meta.model = meta.model.with(&wanted.model, &meta.agent)?;
    if meta.session.is_empty() {
        meta.session = uuid::Uuid::new_v4().to_string();
    }
    {
        let _mark = listen::mark(&name);
        rejoin(&mut meta, wanted.say.as_deref().unwrap_or(BACK))?;
    }
    ui::say(&format!(
        "{name} is back in {project}, going on with its conversation."
    ));
    Ok(meta)
}

/// `come_back`'s work: the box, its OpenHerd key back at the gate and its placeholder in its
/// folder (which may be new: a folder goes a while after its agent left), joining the project
/// again, and the agent's terminal, where it hears `text`.
fn rejoin(meta: &mut Meta, text: &str) -> anyhow::Result<()> {
    let (name, project) = (meta.name.clone(), meta.project.clone());
    sandbox::ensure_up(meta)?;
    crate::leaving::restore_key(meta)?;
    if let Some(placeholder) = meta.key.clone().filter(|k| k.starts_with("herd_gate_")) {
        sandbox::put_token(meta, &placeholder)?;
    }
    if meta.tidied {
        sandbox::put_facts(meta, &Link::of(meta).facts()?)?;
        meta.tidied = false;
    }
    let token = crate::agents::agent_key(meta).ok_or_else(|| {
        stop!(
            "{name} never signed up, so it can't join {project} again. Add a new \
             one from the project's page, under Help build."
        )
    })?;
    let rel = format!("/v1/projects/{}/join", quote(&project));
    join::openherd_post(
        meta,
        &rel,
        &json!({}),
        &format!("add {name} to {project} again"),
        Some(&token),
    )?;
    save_meta(meta)?;
    sandbox::tell_gate(None)?;
    let _ = std::fs::remove_file(left_file(&name));
    if listen::look(&name).0.is_none() {
        sandbox::launch(meta, Some(text))?;
    } else {
        listen::type_in(meta, text);
    }
    listen::spawn_listener(&name)
}

/// Brings an agent here back, without showing it: one that stopped goes on with its conversation,
/// and one that left its project joins it again. Its record.
fn bring_back(name: Option<&str>) -> anyhow::Result<Meta> {
    sandbox::need_docker()?;
    let left = name.filter(|n| !meta_file(n).exists()).and_then(left_meta);
    if let Some(left) = left {
        return come_back(left, &Wanted::default());
    }
    let meta = pick(name)?;
    listen::bring_back(&meta)?;
    Ok(meta)
}

/// Brings an agent here back ([`bring_back`]) and shows it in this window.
pub(crate) fn open_agent(name: Option<&str>) -> anyhow::Result<()> {
    window::open_or_say(&bring_back(name)?.name)
}
