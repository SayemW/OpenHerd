//! What `openherd connect` keeps. Each connection as the box knows it, in
//! `state/connections.json`: its address, how it signs in, and the header or variable that carries
//! its placeholder. Its secret, bound to its host and header, in `state/secrets/connections.json`,
//! which only the gate reads (as `/secrets/connections.json`).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths::path;

/// The connections, as the box knows them, in the state folder.
const PLUGS: &str = "connections.json";
/// Their secrets, in the state folder's `secrets/`: the gate's `/secrets/connections.json`.
pub(crate) const SECRETS: &str = "connections.json";

/// How a connection signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SignIn {
    /// It doesn't: nothing is kept.
    None,
    /// With a key the person typed.
    Key,
    /// With OAuth, in the person's browser; the gate refreshes it.
    #[serde(rename = "oauth")]
    OAuth,
}

/// A connection as the box knows it: nothing secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Plug {
    /// Its name: the MCP server's in every agent app.
    pub(crate) name: String,
    /// Its address.
    pub(crate) url: String,
    /// How it signs in.
    pub(crate) auth: SignIn,
    /// The header its placeholder goes in; None when it has no secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) header: Option<String>,
    /// For an API: the variable that holds its placeholder in every agent's terminal. None for
    /// an MCP server, which is in every agent app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) env: Option<String>,
    /// What stands for its secret in the box; None when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) placeholder: Option<String>,
}

impl Plug {
    /// Whether it's an MCP server, which every agent app gets (not an API).
    pub(crate) fn mcp(&self) -> bool {
        self.env.is_none()
    }

    /// The header an agent app sends it, with the placeholder: `Authorization: Bearer …`, or the
    /// placeholder alone in another header. None when it has no secret.
    pub(crate) fn header_line(&self) -> Option<(String, String)> {
        let (header, placeholder) = (self.header.as_ref()?, self.placeholder.as_ref()?);
        let value = if header.eq_ignore_ascii_case("authorization") {
            format!("Bearer {placeholder}")
        } else {
            placeholder.clone()
        };
        Some((header.clone(), value))
    }
}

/// A connection's secret, bound to its host and header: the gate puts it in place of the
/// placeholder there, and nowhere else.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Secret {
    /// This sign-in's own id: what the gate refreshed is kept for it, and dropped with it.
    pub(crate) id: String,
    /// The only host it goes to.
    pub(crate) host: String,
    /// The only header it goes in.
    pub(crate) header: String,
    /// What stands for it in the box.
    pub(crate) placeholder: String,
    /// A key the person typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) key: Option<String>,
    /// An OAuth sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) oauth: Option<OAuth>,
}

/// An OAuth sign-in, and what refreshes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OAuth {
    /// Where it's refreshed.
    pub(crate) token_url: String,
    /// The app OpenHerd registered there.
    pub(crate) client_id: String,
    /// That app's secret, if the service gave it one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) client_secret: Option<String>,
    /// The MCP server it's for (RFC 8707's resource).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resource: Option<String>,
    /// The access token.
    pub(crate) access_token: String,
    /// The refresh token, if the service gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) refresh_token: Option<String>,
    /// When the access token expires, in seconds since 1970.
    #[serde(default)]
    pub(crate) expires_at: f64,
}

/// The connections, by name.
pub(crate) fn plugs() -> BTreeMap<String, Plug> {
    let list: Vec<Plug> = std::fs::read_to_string(path(&[PLUGS]))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    list.into_iter().map(|p| (p.name.clone(), p)).collect()
}

/// The connections, as the box gets them: JSON.
pub(crate) fn plugs_json() -> String {
    let list: Vec<Plug> = plugs().into_values().collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
}

/// The secrets, by connection.
pub(crate) fn secrets() -> BTreeMap<String, Secret> {
    std::fs::read_to_string(path(&["secrets", SECRETS]))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Every real secret the connections hold: keys, and their sign-ins' tokens and app secrets.
pub(crate) fn real() -> Vec<String> {
    let mut real = Vec::new();
    for secret in secrets().into_values() {
        real.extend(secret.key);
        if let Some(oauth) = secret.oauth {
            real.push(oauth.access_token);
            real.extend(oauth.refresh_token);
            real.extend(oauth.client_secret);
        }
    }
    real
}

/// Keeps a connection, and its secret if it has one (in place of any it had).
pub(crate) fn keep(plug: &Plug, secret: Option<&Secret>) -> anyhow::Result<()> {
    let mut all = secrets();
    all.remove(&plug.name);
    if let Some(secret) = secret {
        all.insert(plug.name.clone(), secret.clone());
    }
    save(&path(&["secrets", SECRETS]), &serde_json::to_string(&all)?)?;
    let mut plugs = plugs();
    plugs.insert(plug.name.clone(), plug.clone());
    let list: Vec<&Plug> = plugs.values().collect();
    save(&path(&[PLUGS]), &serde_json::to_string_pretty(&list)?)?;
    // What the gate refreshed of the sign-in before, if anything.
    let _ = std::fs::remove_file(path(&["keys", &refreshed(&plug.name)]));
    Ok(())
}

/// Forgets a connection and its secret; false if there's none by that name.
pub(crate) fn forget(name: &str) -> anyhow::Result<Option<Plug>> {
    let mut plugs = plugs();
    let had = plugs.remove(name);
    let mut all = secrets();
    let had_secret = all.remove(name).is_some();
    if had_secret {
        save(&path(&["secrets", SECRETS]), &serde_json::to_string(&all)?)?;
    }
    if had.is_some() {
        let list: Vec<&Plug> = plugs.values().collect();
        save(&path(&[PLUGS]), &serde_json::to_string_pretty(&list)?)?;
    }
    let _ = std::fs::remove_file(path(&["keys", &refreshed(name)]));
    Ok(had)
}

/// The file in the gate's `keys/` that holds what it refreshed of a connection's sign-in.
pub(crate) fn refreshed(name: &str) -> String {
    format!("connection-{name}.json")
}

/// Writes `text` to `file` whole, readable by this user only: written beside it, then put in its
/// place, so the gate reads the old file or the new one, never half of one.
pub(crate) fn save(file: &Path, text: &str) -> anyhow::Result<()> {
    let dir = file.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = file.file_name().map_or_else(
        || "connections".into(),
        |n| n.to_string_lossy().into_owned(),
    );
    let next = dir.join(format!(".{name}.{}", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&next)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&next, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&next);
    }
    Ok(written?)
}
