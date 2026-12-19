//! `openherd connect`: one command on the person's computer that gives every agent in the box an
//! MCP server or an API, with no code for any one service. OpenHerd handles two things only: the
//! secret, kept at the gate and bound to the connection's host and one header, and the settings,
//! written for every agent app in the box with a placeholder in place of the secret.
//!
//! A connection signs in one of three ways: not at all; with a key the person types here
//! (hidden); or with MCP's own OAuth, in the person's browser here, the gate then keeping the
//! refresh token and refreshing the access token itself. An MCP server goes in every agent app;
//! an API (`--env VAR`) puts its placeholder in `VAR` in every agent's terminal, for the agents'
//! own programs (a local MCP server, say). `openherd connections` lists them, and
//! `openherd disconnect` takes one away. Either way, each agent that runs is reopened in its
//! conversation, so its app reads the change: at once if it's idle, else once it is.

mod callback;
mod checks;
mod net;
mod oauth;
mod probe;
pub(crate) mod store;
mod words;

#[cfg(test)]
mod tests;

use std::io::{BufRead as _, IsTerminal as _};

use net::{Internet, Web};
use probe::{Answer, Challenge, probe};
use store::{Plug, Secret, SignIn};

use crate::fail::stop;
use crate::listen::Reopened;
use crate::sandbox::Plugged;
use crate::ui;

/// What the person asked `openherd connect` for.
#[derive(Debug, Default, Clone)]
pub(crate) struct Wanted {
    /// The connection's name.
    pub(crate) name: String,
    /// Its address; None to sign in again to one there is.
    pub(crate) url: Option<String>,
    /// Whether it takes a key.
    pub(crate) key: bool,
    /// The header its key goes in.
    pub(crate) header: Option<String>,
    /// For an API: the variable its placeholder is in.
    pub(crate) env: Option<String>,
}

/// A connection `connect` made: what the box gets, and the secret the gate keeps.
#[derive(Debug)]
pub(super) struct Got {
    pub(super) plug: Plug,
    pub(super) secret: Option<Secret>,
    /// Whether its service hasn't checked the key: an API's (OpenHerd doesn't send it), or one
    /// an MCP server took that answers without a key too.
    pub(super) unchecked: bool,
}

/// A connection's name, address and host.
struct Target {
    name: String,
    url: String,
    host: String,
}

/// Asks for a key: what the person typed (hidden), or a line of the input when it isn't a
/// terminal.
type KeyAsk<'a> = &'a dyn Fn(&str) -> anyhow::Result<String>;

/// Connects: works out how the connection signs in, signs in, keeps the secret for the gate and
/// gives every agent app in the box the connection.
pub(crate) fn connect(wanted: &Wanted) -> anyhow::Result<()> {
    let got = ui::hold(|| {
        made(
            wanted,
            &Internet,
            &read_key,
            &crate::signin::webbrowser_open,
        )
    })?;
    crate::signin::private_dirs()?;
    // As the box had it already (connected again with no sign-in, say), no app needs reopening.
    let changed = store::plugs().get(&got.plug.name) != Some(&got.plug);
    store::keep(&got.plug, got.secret.as_ref())?;
    let in_box = to_box(None);
    ui::say(&words::connected(&got));
    let reopened = if changed { reopen(&in_box) } else { None };
    ui::say(&words::boxed(&in_box, reopened.as_ref(), "gets it"));
    Ok(())
}

/// What `openherd connections` says: every connection, and how it signs in.
pub(crate) fn list() {
    ui::say(&words::listed(&store::plugs()));
}

/// Takes a connection away: its secret from the gate, and it from every agent app in the box.
pub(crate) fn disconnect(name: &str) -> anyhow::Result<()> {
    let Some(gone) = store::forget(name)? else {
        return Err(stop!(
            "No connection is called {name}: openherd connections lists them."
        ));
    };
    let in_box = to_box(None);
    ui::say(&words::disconnected(&gone));
    let reopened = reopen(&in_box);
    ui::say(&words::boxed(&in_box, reopened.as_ref(), "loses it"));
    Ok(())
}

/// Once the box has taken the connections, reopens the app of every agent that runs, in its
/// conversation, so it reads them: which were reopened, and which wait to be idle. None when the
/// box didn't take them.
fn reopen(in_box: &Plugged) -> Option<Reopened> {
    (*in_box == Plugged::Done).then(|| {
        let step = ui::step("Reopening the agents that run, each in its same conversation");
        let reopened = crate::listen::reopen_all();
        step.unsaid(); // what's said of the connection says which
        reopened
    })
}

/// Gives the running box the connections: in every agent app (or only `cli`, an agent CLI's
/// id), and their variables for every agent's terminal.
pub(crate) fn to_box(cli: Option<&str>) -> Plugged {
    crate::sandbox::plug_in(&store::plugs_json(), cli)
}

/// The connection the person asked for, as the box knows it and as the gate keeps its secret.
fn made(
    wanted: &Wanted,
    web: &dyn Web,
    key: KeyAsk<'_>,
    open: &dyn Fn(&str),
) -> anyhow::Result<Got> {
    let name = checks::name(&wanted.name)?;
    let had = store::plugs().remove(&name);
    let Some(url) = wanted
        .url
        .clone()
        .or_else(|| had.as_ref().map(|p| p.url.clone()))
    else {
        return Err(stop!("Connect {name} to what? openherd connect {name} URL"));
    };
    let (url, host) = checks::url(&url)?;
    keyed_elsewhere(&host)?;
    let target = Target { name, url, host };
    // Signing in again, with no address: as it signed in before.
    let before = had.filter(|_| wanted.url.is_none());
    let env = wanted.env.clone().or_else(|| before.as_ref()?.env.clone());
    let header = wanted
        .header
        .clone()
        .or_else(|| before.as_ref()?.header.clone());
    let takes_key = wanted.key
        || wanted.header.is_some()
        || env.is_some()
        || before.is_some_and(|p| p.auth == SignIn::Key);
    if takes_key {
        return with_key(&target, header.as_deref(), env.as_deref(), web, key);
    }
    let answer = probe(web, &target.url, None).map_err(|e| unreached(&target, &e))?;
    match answer {
        Answer::Open => Ok(Got {
            plug: plain(&target),
            secret: None,
            unchecked: false,
        }),
        Answer::Closed(said) => with_oauth(&target, &said, web, open).map(|(plug, secret)| Got {
            plug,
            secret,
            unchecked: false,
        }),
        Answer::Other(status, kind) => Err(not_mcp(&target, status, &kind)),
    }
}

/// A host where the gate adds a sign-in of its own, or one the box can't reach: refused.
fn keyed_elsewhere(host: &str) -> anyhow::Result<()> {
    if let Some(whose) = crate::gate::keyed(host) {
        return Err(stop!(
            "The gate adds your {whose} sign-in on {host} itself, so a connection there can't \
             have a key of its own."
        ));
    }
    let sites = crate::sandbox::policy();
    let site = sites["sites"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s.as_str() == Some(host));
    if site || host == "openherd.ai" {
        return Err(stop!(
            "Agents reach OpenHerd ({host}) already, with OpenHerd's own MCP server."
        ));
    }
    if crate::gate::local(host) {
        return Err(stop!(
            "{host} is this computer or its network, which the box never reaches: connect a \
             service on the internet."
        ));
    }
    Ok(())
}

/// A connection with no sign-in.
fn plain(t: &Target) -> Plug {
    Plug {
        name: t.name.clone(),
        url: t.url.clone(),
        auth: SignIn::None,
        header: None,
        env: None,
        placeholder: None,
    }
}

/// A connection with a key the person types: checked with its MCP server (an API's can't be).
fn with_key(
    t: &Target,
    header: Option<&str>,
    env: Option<&str>,
    web: &dyn Web,
    key: KeyAsk<'_>,
) -> anyhow::Result<Got> {
    let header = checks::header(header)?;
    let env = env.map(checks::env).transpose()?;
    let typed = key(&format!("Key for {} (typing is hidden): ", t.name))?;
    let typed = typed.trim().to_string();
    if typed.is_empty() {
        return Err(stop!("No key typed: nothing changed."));
    }
    if http::HeaderValue::from_str(&typed).is_err() {
        return Err(stop!(
            "That key has characters a header can't carry: nothing changed. Type it again."
        ));
    }
    let placeholder = checks::placeholder(&t.name);
    let plug = Plug {
        auth: SignIn::Key,
        header: Some(header),
        env,
        placeholder: Some(placeholder.clone()),
        ..plain(t)
    };
    // An API's key isn't sent until an agent sends it.
    let mut unchecked = true;
    if let Some((name, value)) = plug.header_line().filter(|_| plug.mcp()) {
        let real = value.replace(&placeholder, &typed);
        let answer = probe(web, &t.url, Some((&name, &real))).map_err(|e| unreached(t, &e))?;
        match answer {
            Answer::Open => {}
            Answer::Closed(_) => {
                return Err(stop!(
                    "{} turned that key down: nothing changed. With another: openherd connect \
                     {} {} --key",
                    t.host,
                    t.name,
                    t.url
                ));
            }
            Answer::Other(status, kind) => return Err(not_mcp(t, status, &kind)),
        }
        // It took the key: whether it checked it shows in what it says to none.
        let bare = probe(web, &t.url, None);
        unchecked = !matches!(bare, Ok(Answer::Closed(_)));
    }
    let secret = secret(t, &plug, Some(typed), None);
    Ok(Got {
        plug,
        secret: Some(secret),
        unchecked,
    })
}

/// A connection that signs in with MCP's OAuth, in the person's browser.
fn with_oauth(
    t: &Target,
    said: &Challenge,
    web: &dyn Web,
    open: &dyn Fn(&str),
) -> anyhow::Result<(Plug, Option<Secret>)> {
    ui::say(&format!(
        "{} signs in with OAuth: its sign-in opens in your browser.",
        t.name
    ));
    let opened = |link: &str| {
        ui::say(&format!("If it didn't open, this link opens it:\n{link}"));
        open(link);
    };
    let oauth = oauth::sign_in(web, &t.url, said, &opened)?;
    let bearer = format!("Bearer {}", oauth.access_token);
    let answer =
        probe(web, &t.url, Some(("Authorization", &bearer))).map_err(|e| unreached(t, &e))?;
    if answer != Answer::Open {
        return Err(stop!(
            "You signed in, but {} turned the sign-in down: nothing changed. Try again: \
             openherd connect {} {}",
            t.host,
            t.name,
            t.url
        ));
    }
    let placeholder = checks::placeholder(&t.name);
    let plug = Plug {
        auth: SignIn::OAuth,
        header: Some("Authorization".into()),
        placeholder: Some(placeholder),
        ..plain(t)
    };
    let secret = secret(t, &plug, None, Some(oauth));
    Ok((plug, Some(secret)))
}

/// A connection's secret, bound to its host and header, with a new id.
fn secret(t: &Target, plug: &Plug, key: Option<String>, oauth: Option<store::OAuth>) -> Secret {
    Secret {
        id: uuid::Uuid::new_v4().simple().to_string(),
        host: t.host.clone(),
        header: plug.header.clone().unwrap_or_default(),
        placeholder: plug.placeholder.clone().unwrap_or_default(),
        key,
        oauth,
    }
}

/// The error for a server this computer couldn't reach.
fn unreached(t: &Target, why: &str) -> anyhow::Error {
    stop!(
        "{} didn't answer ({why}). Check the address and your internet, then try again.",
        t.url
    )
}

/// The error for an address that isn't an MCP server.
fn not_mcp(t: &Target, status: u16, kind: &str) -> anyhow::Error {
    let kind = if kind.is_empty() { "nothing" } else { kind };
    stop!(
        "{} answered MCP's first request with HTTP {status} ({kind}), so it isn't an MCP server \
         over HTTP. An API with a key connects with --key and --env VAR: openherd connect {} {} \
         --key --env VAR",
        t.url,
        t.name,
        t.url
    )
}

/// Reads a key: typed and not shown, or a line of the input when it isn't a terminal.
fn read_key(prompt: &str) -> anyhow::Result<String> {
    if std::io::stdin().is_terminal() {
        return Ok(rpassword::prompt_password(prompt)?);
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line)
}
