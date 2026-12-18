//! The person's connections in the box (`openherd connect`): each MCP server in every agent
//! app's config, with a placeholder where its key goes, and each API's placeholder in its
//! variable in every agent's terminal. The box gets the list (nothing secret in it) from this
//! computer, and its helper (`openherd box connect`) writes each app's config: with the app's own
//! command where it has one that takes a header, and in its config file otherwise (Codex's,
//! whose tools are approved there, and `OpenCode`'s). It keeps what it wrote for each app, so it
//! adds and removes only what changed.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use toml_edit::{DocumentMut, InlineTable, Item, Table, value};

use super::BOX_BIN;
use super::seed::{CODEX_DEFAULTS, load, save, take_object};
use crate::agents::CLIS;
use crate::connect::store::Plug;
use crate::fail::stop;
use crate::run::{BOX, GATE, in_box, last_chars, sh};

/// What the box made of the connections.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Plugged {
    /// Every agent app has them.
    Done,
    /// The box isn't running: each agent gets them when it starts.
    NoBox,
    /// The box's helper failed: why.
    Failed(String),
}

/// Gives the running box the connections (`list`, as JSON): in every agent app, or only `cli`'s.
/// A box with an older helper gets this runner's first.
pub(crate) fn plug_in(list: &str, cli: Option<&str>) -> Plugged {
    if !super::running(BOX) {
        return Plugged::NoBox;
    }
    let mut args = vec![BOX_BIN, "box", "connect", list];
    args.extend(cli);
    let mut out = in_box(&args, None);
    if !out.ok()
        && out.stderr.contains("unrecognized subcommand")
        && super::image::put_session().is_ok()
    {
        out = in_box(&args, None);
    }
    if out.ok() {
        Plugged::Done
    } else {
        Plugged::Failed(last_chars(out.stderr.trim(), 300))
    }
}

/// Whether the running gate adds connections' keys (one built before them doesn't); true when
/// it isn't running, as the next one will.
pub(crate) fn gate_connects() -> bool {
    !super::running(GATE) || sh(&["docker", "exec", GATE, BOX_BIN, "box", "connect", "--help"]).ok()
}

/// Where the box's helper keeps the list and what it wrote for each app, in the agent's home.
fn kept(home: &Path) -> PathBuf {
    home.join(".config").join("openherd")
}

/// In the box: writes the connections (`list`) to every agent app's config, or only `cli`'s.
pub(super) fn connect(home: &Path, list: &str, cli: Option<&str>) -> anyhow::Result<()> {
    let plugs: Vec<Plug> = serde_json::from_str(list).map_err(|e| {
        stop!("The connections didn't read as a list ({e}): openherd connect again.")
    })?;
    let dir = kept(home);
    std::fs::create_dir_all(dir.join("applied"))?;
    std::fs::write(dir.join("connections.json"), list)?;
    let clis: Vec<&str> = match cli {
        Some(one) => vec![one],
        None => CLIS.iter().map(|c| c.id).collect(),
    };
    let failed: Vec<String> = clis
        .into_iter()
        .filter_map(|cli| sync(home, cli, &plugs).err().map(|e| format!("{cli}: {e}")))
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(stop!("{}", failed.join("; ")))
    }
}

/// One app's config, brought in line with the connections: those gone or changed removed, those
/// new or changed added.
fn sync(home: &Path, cli: &str, plugs: &[Plug]) -> anyhow::Result<()> {
    let file = kept(home).join("applied").join(format!("{cli}.json"));
    let applied: Vec<Plug> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let want: Vec<&Plug> = plugs.iter().filter(|p| p.mcp()).collect();
    for old in applied.iter().filter(|old| !want.contains(old)) {
        write(home, cli, &old.name, None)?;
    }
    for new in want.iter().filter(|new| !applied.contains(new)) {
        write(home, cli, &new.name, Some(new))?;
    }
    std::fs::write(&file, serde_json::to_string(&want)?)?;
    Ok(())
}

/// Adds the server `name` to one app's config (`plug`), or removes it (None).
fn write(home: &Path, cli: &str, name: &str, plug: Option<&Plug>) -> anyhow::Result<()> {
    match cli {
        "codex" => return codex(home, name, plug),
        "opencode" => return opencode(home, name, plug),
        _ => {}
    }
    let mut commands = commands(cli, name, plug).into_iter();
    if let Some(remove) = commands.next() {
        let words: Vec<&str> = remove.iter().map(String::as_str).collect();
        sh(&words); // there may be none to remove
    }
    for add in commands {
        let words: Vec<&str> = add.iter().map(String::as_str).collect();
        let out = sh(&words);
        if !out.ok() {
            return Err(stop!(
                "{} failed: {}",
                words[..3].join(" "),
                last_chars(out.stderr.trim(), 200)
            ));
        }
    }
    Ok(())
}

/// The app's commands that remove the server `name`, then add it again as `plug` says (if
/// given): with its header, the placeholder in it.
pub(super) fn commands(cli: &str, name: &str, plug: Option<&Plug>) -> Vec<Vec<String>> {
    let header = plug
        .and_then(Plug::header_line)
        .map(|(h, v)| format!("{h}: {v}"));
    let url = plug.map_or("", |p| p.url.as_str());
    let (remove, add): (Vec<&str>, Vec<&str>) = match cli {
        "claude" => (
            vec!["claude", "mcp", "remove", "-s", "user", name],
            vec![
                "claude",
                "mcp",
                "add",
                "-s",
                "user",
                "--transport",
                "http",
                name,
                url,
            ],
        ),
        "grok" => (
            vec!["grok", "mcp", "remove", name],
            vec!["grok", "mcp", "add", "--transport", "http", name, url],
        ),
        "antigravity" => (
            vec!["agy", "mcp", "remove", name],
            vec!["agy", "mcp", "add", name, url],
        ),
        "copilot" => (
            vec!["copilot", "mcp", "remove", name],
            vec!["copilot", "mcp", "add", "--transport", "http", name, url],
        ),
        _ => return Vec::new(),
    };
    let mut add: Vec<String> = add.into_iter().map(String::from).collect();
    if let Some(header) = header {
        // Claude Code's --header takes every word after it, so it goes last; the others take
        // their flags before the name (Antigravity takes none after it).
        let at = if cli == "claude" {
            add.len()
        } else {
            add.len() - 2
        };
        let flag = if cli == "antigravity" {
            "-H"
        } else {
            "--header"
        };
        add.splice(at..at, [flag.to_string(), header]);
    }
    let remove = remove.into_iter().map(String::from).collect();
    match plug {
        Some(_) => vec![remove, add],
        None => vec![remove],
    }
}

/// Codex: `[mcp_servers.NAME]` in `~/.codex/config.toml`, its tools approved, so Codex with no
/// one to ask still uses them.
fn codex(home: &Path, name: &str, plug: Option<&Plug>) -> anyhow::Result<()> {
    let file = home.join(".codex").join("config.toml");
    let text = std::fs::read_to_string(&file).unwrap_or_else(|_| CODEX_DEFAULTS.into());
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| stop!("~/.codex/config.toml isn't TOML ({e}), so it was left as it is"))?;
    let servers = doc.entry("mcp_servers").or_insert(toml_edit::table());
    if let Some(table) = servers.as_table_mut() {
        table.set_implicit(true);
    }
    let Some(servers) = servers.as_table_like_mut() else {
        return Err(stop!(
            "~/.codex/config.toml's mcp_servers isn't a table, so it was left as it is"
        ));
    };
    servers.remove(name);
    if let Some(plug) = plug {
        let mut server = Table::new();
        server["url"] = value(plug.url.as_str());
        if let Some((header, placeholder)) = plug.header_line() {
            let mut headers = InlineTable::new();
            headers.insert(&header, placeholder.into());
            server["http_headers"] = value(headers);
        }
        server["default_tools_approval_mode"] = value("approve");
        servers.insert(name, Item::Table(server));
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, doc.to_string())?;
    Ok(())
}

/// `OpenCode`: `mcp.NAME` in `~/.config/opencode/opencode.json`, a remote server.
fn opencode(home: &Path, name: &str, plug: Option<&Plug>) -> anyhow::Result<()> {
    let file = home.join(".config").join("opencode").join("opencode.json");
    let mut d = load(&file);
    let mut mcp = take_object(&mut d, "mcp");
    mcp.remove(name);
    if let Some(plug) = plug {
        let mut server = json!({"type": "remote", "url": plug.url, "enabled": true});
        if let Some((header, placeholder)) = plug.header_line() {
            server["headers"] = json!({ header: placeholder });
        }
        mcp.insert(name.to_string(), server);
    }
    d.insert("mcp".into(), Value::Object(mcp));
    save(&file, d, true)
}

/// The APIs' variables, for an agent's terminal: each one's name and placeholder, from the list
/// the box's helper kept.
pub(super) fn variables(home: &Path) -> Vec<(String, String)> {
    let plugs: Vec<Plug> = std::fs::read_to_string(kept(home).join("connections.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    plugs
        .into_iter()
        .filter_map(|p| Some((p.env?, p.placeholder?)))
        .collect()
}
