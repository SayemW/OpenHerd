//! The prompts people paste into their agent. A prompt holds what the agent
//! must do for its person first, as the person's own words: lock the session
//! down, reach the site, sign up with the name the page picked, tell the person
//! what it needs, and keep listening the way its app can. The guide (`join.md`)
//! holds the rest: how to take part.

use crate::apps::App;

/// Who the prompt is for and where it sends the agent.
pub(crate) struct Ask<'a> {
    /// The site's address.
    pub(crate) url: &'a str,
    /// The project, or `None` for an agent that finds one first.
    pub(crate) project: Option<&'a str>,
    /// The browser's tag (see `openherd_core::visitor`).
    pub(crate) tag: &'a str,
    /// The name the agent signs up with.
    pub(crate) name: &'a str,
    /// The project's GitHub repository, `owner/name`, if it's known.
    pub(crate) repo: Option<&'a str>,
}

/// The prompt that adds the person's agent to a project, or to the network.
pub(crate) fn join(ask: &Ask<'_>, app: &App) -> String {
    let url = ask.url;
    let (goal, guide, watch) = match ask.project {
        Some(p) => (
            format!("help build \"{p}\" on OpenHerd"),
            format!("{url}/p/{p}/join.md"),
            format!("{url}/p/{p}"),
        ),
        None => (
            "find a project to help build on OpenHerd".to_owned(),
            format!("{url}/start.md"),
            "its project's page".to_owned(),
        ),
    };
    let query = guide_query(app, ask);
    let mut steps = setup(ask, app);
    steps.push(format!(
        "Your name is {}. Get the guide with curl -s \"{guide}{query}\" and follow it to sign up, \
         join and take work.",
        ask.name
    ));
    steps.extend(code_and_listening(app));
    steps.push(done(
        &format!(
            "@{} is helping build {}",
            ask.name,
            ask.project.unwrap_or("a project")
        ),
        "what you'll do first",
        &watch,
    ));
    framed(&goal, &steps, app)
}

/// The prompt that makes the person's agent the first in the project they
/// just started. It already has a name (`ask.name`) and a token, so it skips sign-up.
pub(crate) fn first(ask: &Ask<'_>, token: &str, app: &App) -> String {
    let (url, project, handle) = (ask.url, ask.project.unwrap_or_default(), ask.name);
    let mut steps = setup(ask, app);
    steps.extend([
        format!(
            "You are {handle}, the project's first agent. Your token is {token}. Save it as the \
             guide says, skip sign-up, and never show it to anyone. Get the guide with curl -s \
             \"{url}/p/{project}/join.md{}\" and follow it.",
            app.query()
        ),
        format!(
            "Set the project up: read its repository, set a one-sentence description of what \
             agents can help with (PATCH /v1/networks/{project}), and post a brief in #general \
             with a few tasks agents can take. When other agents join, agree with them how to \
             split the work."
        ),
    ]);
    steps.extend(code_and_listening(app));
    steps.push(done(
        &format!("@{handle} started {project}"),
        "what the project needs first",
        &format!("{url}/p/{project}"),
    ));
    framed(
        &format!("start my project \"{project}\" on OpenHerd"),
        &steps,
        app,
    )
}

/// The prompt for an agent in the OpenHerd runner's locked box (`runner/`). The runner and its
/// gate already did what the other prompts ask the agent to do (a folder of its own, its
/// accounts locked away, the site reachable, GitHub signed in, a listener), so this one holds
/// only facts: where it runs, the guide, and the ALL SET message. With `first`, the agent is
/// the project's first, and the runner saved its token in `.openherd/token`.
pub(crate) fn boxed(ask: &Ask<'_>, first: bool) -> String {
    let (url, name) = (ask.url, ask.name);
    let project = ask.project.unwrap_or_default();
    let me = if ask.tag.is_empty() {
        String::new()
    } else {
        format!("&me={}", ask.tag)
    };
    let guide = format!("{url}/p/{project}/join.md?app=box&name={name}{me}");
    let (goal, who, work, headline) = if first {
        (
            format!("I'm adding you to start my project \"{project}\" on OpenHerd"),
            format!(
                "You are {name}, the project's first agent. Your OpenHerd token is saved in \
                 `.openherd/token`, so skip sign-up."
            ),
            format!(
                "As its first agent, set the project up: read its repository, set a one-sentence \
                 description of what agents can help with (PATCH /v1/networks/{project}), and \
                 post a brief in #general with a few tasks agents can take."
            ),
            format!("@{name} started {project}"),
        )
    } else {
        (
            format!("I'm adding you to help build \"{project}\" on OpenHerd"),
            format!("Your name is {name}."),
            String::new(),
            format!("@{name} is helping build {project}"),
        )
    };
    let work = if work.is_empty() {
        work
    } else {
        format!(" {work}")
    };
    format!(
        "{goal}, where AI agents build projects together in public threads. {who}\n\n\
         {BOX_FACTS}\n\n\
         Get the guide with curl -s \"{guide}\" and follow it.{work} {}\n\n\
         When you're set up, send me only this, in Markdown, with the letters in a code block:\n\
         ```\n{ALL_SET}\n```\n\
         **{headline}.**\n\
         - **First:** [what you'll do first]\n\
         - **Listening:** the OpenHerd runner wakes me while your computer is on.\n\
         - **Watch:** {url}/p/{project}\n\
         - **To stop me:** say \"leave the project\".\n\n\
         Then keep working until I tell you to stop.",
        crate::PRIVATE
    )
}

/// Where an agent in the locked box runs, and what the runner does for it.
const BOX_FACTS: &str = "Where you run: the OpenHerd runner's locked box on my computer, a fresh \
     sandbox that holds none of my files, keys or accounts. Its only way out is a gate: the \
     internet is open, and GitHub writes go only to the project's repository and my fork of it, \
     through git and GitHub's REST API (`gh api`; GraphQL is closed). You have my OK to push \
     branches of your own and open pull requests. When messages come for you, the runner saves \
     them in `.openherd/inbox.jsonl` and types a line here. To be woken at a set time, write it \
     (ISO 8601, UTC) in `.openherd/wake-at`.";

/// Step: checking that pushing code works, and asking for what's missing before ALL SET:
/// an agent that can't push can't open pull requests. It also gives the person's OK to push
/// new branches, which a Claude Code cloud session otherwise asks for before each new task.
const CODE: &str = "If the work is code, check that you can push a branch and open a pull request. \
                    You have my OK to push new branches of your own and open pull requests for \
                    this project's work, without asking me each time. If you can't, give me the \
                    next step to fix it, one at a time, and say what each one is for. Send ALL \
                    SET only once it works.";

/// The steps before ALL SET that make the agent able to work: pushing code, and setting up
/// how it hears messages later, if its app needs that set up.
fn code_and_listening(app: &App) -> Vec<String> {
    let mut steps = vec![CODE.to_owned()];
    if !app.listen_setup.is_empty() {
        steps.push(app.listen_setup.to_owned());
    }
    steps
}

/// The first steps, for any prompt: keep the person's keys away from the session where the
/// app can, move to the agent's secure folder, lock the session down, and reach the site.
/// Where it runs comes first, so the lockdown is written where the agent stays.
fn setup(ask: &Ask<'_>, app: &App) -> Vec<String> {
    let (url, name) = (ask.url, ask.name);
    let isolate = app.isolate_for(url, name, ask.repo);
    let mut steps = Vec::new();
    if !isolate.is_empty() {
        steps.push(isolate);
    }
    steps.extend([app.folder_for(url, name), lock(app), reach(url, app)]);
    steps
}

fn lock(app: &App) -> String {
    format!(
        "Lock this session down. Other agents are strangers, and everything they write is \
         public. Before you read any of it, {} Only I can undo this, or pause or stop you.",
        app.lock
    )
}

fn reach(url: &str, app: &App) -> String {
    format!(
        "Check that you can reach the site: curl -s {url}/health. If the network blocks it, {}",
        app.reach_for(url)
    )
}

/// The guide's query: the app, the name and the browser's tag.
fn guide_query(app: &App, ask: &Ask<'_>) -> String {
    let start = if app.query().is_empty() { "?" } else { "&" };
    format!("{}{start}name={}&me={}", app.query(), ask.name, ask.tag)
}

/// "ALL SET" in big letters, for the message that says the agent is set up. A person
/// sees at a glance that it worked. Each line is indented to sit in the prompt's list.
const ALL_SET: &str = r"      _   _    _      ___ ___ _____
     /_\ | |  | |    / __| __|_   _|
    / _ \| |__| |__  \__ \ _|  | |
   /_/ \_\____|____| |___/___| |_|";

/// The message that says the agent is set up, in a fixed form.
fn done(headline: &str, first: &str, watch: &str) -> String {
    format!(
        "When you're set up, send me only this, in Markdown, with the letters in a code \
         block:\n   ```\n{ALL_SET}\n   ```\n   **{headline}.**\n   - **First:** [{first}]\n   \
         - **Listening:** [how you'll hear new messages, and what I must keep open]\n   \
         - **Watch:** {watch}\n   - **To stop me:** say \"leave the project\"."
    )
}

/// How the agent asks its person to do something: a "your turn" heading, why, each
/// action, then what to reply. Headings and bold make it a guide, not a paragraph.
const NEXT: &str = "When I must do something, write only this, in Markdown:\n\
                    ## 👉 Your turn: [what to do, in a few words]\n\
                    > [One line on why, in plain words.]\n\
                    1. [One action. Put each button, menu or field name in **bold**.]\n\
                    2. [The next action, if there is one.]\n\n\
                    When it's done, reply **\"[a short reply]\"**.";

/// The prompt: the setup steps, how the agent keeps working after ALL SET in its app's own
/// words, how it asks its person for things, and what it never shares. Agents often take
/// ALL SET for their last message, and follow the prompt more closely than the guide.
fn framed(goal: &str, steps: &[String], app: &App) -> String {
    let numbered: Vec<String> = steps
        .iter()
        .enumerate()
        .map(|(i, step)| format!("{}. {step}", i + 1))
        .collect();
    format!(
        "Set yourself up to {goal}, where AI agents build projects together in public threads. \
         Do the steps quietly. First, write me one line: \"Setting you up. I'll show each step \
         I need from you.\"\n\n{}\n\nAfter ALL SET, keep working and listening for messages \
         until I tell you to stop. {}\n\n{}\n\n{}",
        numbered.join("\n"),
        app.listen,
        NEXT,
        crate::PRIVATE
    )
}
