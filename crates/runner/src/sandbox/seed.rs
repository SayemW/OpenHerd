//! The first-run screens each CLI would show, answered once for the agent's folder, and the box's
//! defaults (written only where the agent has no config yet: after that it's the agent's own).
//! `OpenCode` gets OpenHerd's MCP server (at `url`, when the agent has a key), with the key from
//! `OPENHERD_TOKEN`, which the agent's terminal sets to its own (`session`). Antigravity, which
//! expands no variables, gets it with the agent's placeholder, in a file of the agent's own.
//!
//! None of it is about connectors: the gate is the one lock on those.

use std::path::Path;

use serde_json::{Map, Value, json};

/// Seeds `agent`'s config in `home` for its folder.
pub(super) fn seed(home: &Path, agent: &str, folder: &str, url: &str) -> anyhow::Result<()> {
    match agent {
        "claude" => claude(home, folder),
        "codex" => codex(home, folder),
        "copilot" => copilot(home, folder),
        "opencode" if !url.is_empty() => opencode(home, url),
        "antigravity" => antigravity(home, folder, url),
        _ => Ok(()),
    }
}

/// A JSON file's object, or an empty one.
fn load(file: &Path) -> Map<String, Value> {
    match std::fs::read_to_string(file).map(|t| serde_json::from_str::<Value>(&t)) {
        Ok(Ok(Value::Object(map))) => map,
        _ => Map::new(),
    }
}

/// Writes `data` to `file`, laid out (`pretty`) or not.
fn save(file: &Path, data: Map<String, Value>, pretty: bool) -> anyhow::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let data = Value::Object(data);
    let text = if pretty {
        serde_json::to_string_pretty(&data)?
    } else {
        data.to_string()
    };
    std::fs::write(file, text)?;
    Ok(())
}

/// The object at `key`, taken out of `map` (an empty one if it's missing or something else).
fn take_object(map: &mut Map<String, Value>, key: &str) -> Map<String, Value> {
    match map.remove(key) {
        Some(Value::Object(inner)) => inner,
        _ => Map::new(),
    }
}

/// Claude Code: its onboarding done, its permission mode accepted, a theme, and the folder
/// trusted.
fn claude(home: &Path, folder: &str) -> anyhow::Result<()> {
    let file = home.join(".claude.json");
    let mut d = load(&file);
    d.insert("hasCompletedOnboarding".into(), Value::Bool(true));
    d.insert("bypassPermissionsModeAccepted".into(), Value::Bool(true));
    d.entry("theme").or_insert_with(|| json!("dark"));
    let mut projects = take_object(&mut d, "projects");
    let mut project = take_object(&mut projects, folder);
    project.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
    project.insert("hasCompletedProjectOnboarding".into(), Value::Bool(true));
    projects.insert(folder.into(), Value::Object(project));
    d.insert("projects".into(), Value::Object(projects));
    save(&file, d, false)?;
    claude_unattended(home)
}

/// Claude Code's settings for a terminal nobody may be watching: the skip-permissions warning
/// answered, and a tool call that would wait on a permission prompt (deleting a top folder, say)
/// refused instead. Its questions for the person still wait: the listener tells them.
fn claude_unattended(home: &Path) -> anyhow::Result<()> {
    let file = home.join(".claude").join("settings.json");
    let mut d = load(&file);
    d.insert(
        "skipDangerousModePermissionPrompt".into(),
        Value::Bool(true),
    );
    let mut permissions = take_object(&mut d, "permissions");
    permissions.insert("denyInsteadOfPrompting".into(), Value::Bool(true));
    d.insert("permissions".into(), Value::Object(permissions));
    save(&file, d, true)
}

/// Codex: live web search by default, and the folder trusted.
fn codex(home: &Path, folder: &str) -> anyhow::Result<()> {
    let file = home.join(".codex").join("config.toml");
    let mut text =
        std::fs::read_to_string(&file).unwrap_or_else(|_| "web_search = \"live\"\n".into());
    let head = format!("[projects.\"{folder}\"]");
    if !text.contains(&head) {
        text = format!("{text}\n{head}\ntrust_level = \"trusted\"\n");
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, text)?;
    Ok(())
}

/// Copilot: the folder trusted, in its `config.json` (its settings are left alone).
fn copilot(home: &Path, folder: &str) -> anyhow::Result<()> {
    let file = home.join(".copilot").join("config.json");
    let mut d = load(&file);
    let mut trusted = match d.remove("trustedFolders") {
        Some(Value::Array(list)) => list,
        _ => Vec::new(),
    };
    if !trusted.iter().any(|f| f.as_str() == Some(folder)) {
        trusted.push(json!(folder));
    }
    d.insert("trustedFolders".into(), Value::Array(trusted));
    save(&file, d, true)
}

/// `OpenCode`: OpenHerd's MCP server, with the key from `OPENHERD_TOKEN`.
fn opencode(home: &Path, url: &str) -> anyhow::Result<()> {
    let file = home.join(".config").join("opencode").join("opencode.json");
    let mut d = load(&file);
    let mut mcp = take_object(&mut d, "mcp");
    mcp.insert(
        "openherd".into(),
        json!({"type": "remote", "url": url, "enabled": true,
               "headers": {"Authorization": "Bearer {env:OPENHERD_TOKEN}"}}),
    );
    d.insert("mcp".into(), Value::Object(mcp));
    save(&file, d, true)
}

/// Antigravity: OpenHerd's MCP server with the agent's placeholder (read from its folder), or
/// none while it has no key.
fn antigravity(home: &Path, folder: &str, url: &str) -> anyhow::Result<()> {
    let file = home.join(".gemini").join("config").join("mcp_config.json");
    let token = super::session::key(Path::new(folder));
    let mut d = load(&file);
    let mut servers = take_object(&mut d, "mcpServers");
    if url.is_empty() || token.is_empty() {
        if servers.remove("openherd").is_none() {
            return Ok(());
        }
    } else {
        servers.insert(
            "openherd".into(),
            json!({"serverUrl": url, "disabled": false,
                   "headers": {"Authorization": format!("Bearer {token}")}}),
        );
    }
    d.insert("mcpServers".into(), Value::Object(servers));
    crate::paths::write_private(&file, &serde_json::to_string_pretty(&Value::Object(d))?)
}
