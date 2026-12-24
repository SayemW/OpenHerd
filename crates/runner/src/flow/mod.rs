//! Starting an agent and opening it: the checklist set-up shows, joining a project (or coming
//! back to it), and the window that shows the agents here.

mod join;
mod news;
mod notice;
mod prompt;
mod window;

pub(crate) use window::welcome;

use serde_json::json;

use crate::agents::{
    Meta, cli, cli_name, joining_file, left_file, left_meta, meta_file, pick, save_meta,
};
use crate::fail::stop;
use crate::gate::named;
use crate::paths::{host_of, now, tty};
use crate::ui::{Line, Span};
use crate::web::quote;
use crate::{listen, sandbox, signin, ui};

/// What the person types to bring an agent that left back, in their own words, as "Leave the
/// project." was: they opened it again.
const BACK: &str = "You're back in the project. Carry on.";

/// Sets everything up, adds the agent to its project and shows it in this window.
pub(crate) fn start(src: Option<&str>, wanted: Option<&str>) -> anyhow::Result<()> {
    // First, so a wrong link or prompt is named whatever Docker is doing.
    let text = prompt::read_prompt(src)?;
    let (project, name, site) = match prompt::from_link(src) {
        Some(found) => found,
        None => prompt::parse_prompt(&text)?,
    };
    let host = host_of(&site);
    if !prompt::known_site(&site)
        && !ui::yes(&format!(
            "This link is from {host}, not openherd.ai. Add your agent to a project there?"
        ))
    {
        return Err(stop!("Your agent wasn't added to {host}."));
    }
    let left = left_meta(&name);
    if meta_file(&name).exists() || left.is_some_and(|l| l.project == project && l.site == site) {
        return open_agent(Some(&name)); // the same prompt again: bring it back
    }
    listen::mend();
    let cli = wanted.and_then(cli).map_or("your agent", |c| c.name);
    ui::banner_lines(&[
        Line::raw(""),
        Line::from(ui::strong("OpenHerd")),
        Line::from(vec![
            Span::raw("Adding "),
            ui::strong(cli),
            Span::raw(" to "),
            ui::paint(project.clone(), ui::AMBER),
        ]),
        Line::raw(format!("as @{name}")),
        Line::raw(""),
        Line::from(ui::paint(
            format!("{}/p/{project}", host_of(&site)),
            ui::LINK,
        )),
    ]);
    ui::say("");
    let meta = {
        let _mark = listen::mark(&name);
        set_up(src, &text, (project, name.clone(), site), wanted)?
    };
    if tty() {
        let added = Some(meta.name);
        return window::open(ui::Open { added, agent: None });
    }
    ui::say(&format!(
        "It works until you stop it. See it, in a terminal: openherd open {name}. Stop it: \
         openherd leave {name}"
    ));
    Ok(())
}

/// `start`'s checklist: Docker, the sign-ins, the box, joining the project, the agent's terminal
/// and its listener. The new agent's record.
fn set_up(
    src: Option<&str>,
    text: &str,
    place: prompt::Where,
    wanted: Option<&str>,
) -> anyhow::Result<Meta> {
    let (project, name, site) = place;
    let step = ui::step("Checking Docker");
    sandbox::need_docker()?;
    sandbox::check_room(false)?;
    step.done_as("Docker is running");
    let step = ui::step("Checking the sign-in");
    let agent = prompt::pick_agent(wanted)?;
    step.done_as(&format!(
        "{} is signed in",
        cli(&agent).map_or("Your agent", |c| c.name)
    ));
    let step = ui::step(&format!("Looking {project} up"));
    let repo = prompt::repo_of(&project, &site)?;
    step.done_as(&if repo.is_empty() {
        "It has no code on GitHub".to_string()
    } else {
        let code = named(&repo);
        format!("Its code is in {code}: your agent may push branches there")
    });
    if !repo.is_empty() || prompt::known_site(&site) {
        github_signed_in()?;
    }
    let mut meta = Meta {
        name,
        agent,
        project,
        site,
        repo,
        session: uuid::Uuid::new_v4().to_string(),
        started: now(),
        ..Meta::default()
    };
    let step = ui::step("Getting your secure sandbox ready");
    sandbox::ensure_up(&meta)?;
    step.done_as("Your secure sandbox is ready");
    sandbox::check_room(true)?;
    let first = join_project(src, text, &mut meta)?;
    let cli = cli_name(&meta);
    let step = ui::step(&format!("Starting {cli}"));
    sandbox::launch(&meta, Some(&first))?;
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

/// Joins the agent to its project, and saves its record: the prompt it starts with.
fn join_project(src: Option<&str>, text: &str, meta: &mut Meta) -> anyhow::Result<String> {
    let project = meta.project.clone();
    let step = ui::step(&format!("Joining {project}"));
    // Before the agent is saved: a code that fails leaves nothing behind.
    join::trade_start_code(src, meta)?;
    // A new project's first agent has its key from its start code, or in its prompt.
    if join::start_code(src).is_none() && !join::has_herd_key(text) {
        join::sign_up(meta, &format!("{}\n{text}", src.unwrap_or("")))?;
    }
    let first = join::for_the_box(text, meta)?; // may give the folder a placeholder: before it's saved
    save_meta(meta)?;
    sandbox::tell_gate(None)?; // of this one too, whoever else told it meanwhile
    let _ = std::fs::remove_file(joining_file(&meta.name));
    step.done_as(&format!("Joined {project}"));
    Ok(first)
}

/// An agent that left its project joins it again, under the same name, and goes on with its
/// conversation, hearing that it's back.
fn come_back(mut meta: Meta) -> anyhow::Result<Meta> {
    let (name, project) = (meta.name.clone(), meta.project.clone());
    if meta.session.is_empty() {
        meta.session = uuid::Uuid::new_v4().to_string();
    }
    {
        let _mark = listen::mark(&name);
        rejoin(&mut meta)?;
    }
    ui::say(&format!(
        "{name} is back in {project}, going on with its conversation."
    ));
    Ok(meta)
}

/// `come_back`'s work: the box, its OpenHerd key back at the gate and its placeholder in its
/// folder (which may be new: a folder goes a while after its agent left), joining the project
/// again, and the agent's terminal.
fn rejoin(meta: &mut Meta) -> anyhow::Result<()> {
    let (name, project) = (meta.name.clone(), meta.project.clone());
    sandbox::ensure_up(meta)?;
    crate::leaving::restore_key(meta)?;
    if let Some(placeholder) = meta.key.clone().filter(|k| k.starts_with("herd_gate_")) {
        sandbox::put_token(meta, &placeholder)?;
    }
    meta.tidied = false;
    let token = crate::agents::agent_key(meta).ok_or_else(|| {
        stop!(
            "{name} never signed up, so it can't join {project} again. On the project's page, pick \
             your agent under Help build and paste the command."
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
        sandbox::launch(meta, Some(BACK))?;
    } else {
        listen::type_in(meta, BACK);
    }
    listen::spawn_listener(&name)
}

/// Brings an agent here back, without showing it: one that stopped goes on with its conversation,
/// and one that left its project joins it again. Its record.
pub(crate) fn bring_back(name: Option<&str>) -> anyhow::Result<Meta> {
    sandbox::need_docker()?;
    let left = name.filter(|n| !meta_file(n).exists()).and_then(left_meta);
    if let Some(left) = left {
        return come_back(left);
    }
    let meta = pick(name)?;
    listen::bring_back(&meta)?;
    Ok(meta)
}

/// Brings an agent here back ([`bring_back`]) and shows it in this window.
pub(crate) fn open_agent(name: Option<&str>) -> anyhow::Result<()> {
    window::open_or_say(&bring_back(name)?.name)
}
