//! What the gate holds while it runs: its folders, its rules, its view of the network, its log,
//! and the answers it keeps a while (forks, fresh sign-ins).

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::connections::Bindings;
use super::json::{Json, dumps};
use super::net::Net;
use super::policy::{PolicyFile, Watched};
use crate::paths::{LOG_MOST, rotate};

/// The gate's own requests to the internet: sign-ins refreshed, and GitHub asked about forks
/// and pull requests.
pub(crate) trait Outside: Send + Sync {
    /// POSTs a form to `url` and reads the JSON answer. Blocks.
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Value, String>;
    /// POSTs JSON to `url` with these headers and reads the JSON answer (`ChatGPT` refreshes its
    /// sign-ins so, and GitHub says whose a pull request is). Blocks.
    fn post_json(&self, url: &str, headers: &[(&str, &str)], body: &Value)
    -> Result<Value, String>;
    /// GETs JSON from `url` with these headers. Blocks.
    fn get_json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value, String>;
}

/// The gate.
pub(crate) struct Gate {
    /// Its folder: `policy.json`, `ca/`, `log/`, `keys/`.
    pub(crate) dir: PathBuf,
    /// The person's sign-ins, read only.
    pub(crate) secrets: PathBuf,
    /// Its rules.
    pub(crate) policy: PolicyFile,
    /// Its view of the network.
    pub(crate) net: Arc<Net>,
    /// Its own requests.
    pub(crate) outside: Box<dyn Outside>,
    /// Its log.
    pub(crate) log: Log,
    /// `owner/name` -> (when GitHub was asked, whether it's a fork of the person's).
    pub(crate) forks: Mutex<HashMap<String, (f64, bool)>>,
    /// A sign-in -> (its access token, when that expires).
    pub(crate) access: Mutex<HashMap<String, (String, f64)>>,
    /// The person's connections' secrets, from `/secrets/connections.json`.
    pub(crate) connections: Watched<Bindings>,
    /// Held while a connection's sign-in is refreshed: one refresh at a time.
    pub(crate) refreshing: Mutex<()>,
    /// A sign-in's id -> when its service last turned down what the gate sent.
    pub(crate) turned: Mutex<HashMap<String, f64>>,
    /// A connection -> when a refresh of its sign-in last failed.
    pub(crate) failed: Mutex<HashMap<String, f64>>,
}

impl Gate {
    /// The gate in `dir`, with the person's sign-ins in `secrets`. Opens its log.
    pub(crate) fn new(
        dir: &Path,
        secrets: &Path,
        net: Arc<Net>,
        outside: Box<dyn Outside>,
    ) -> io::Result<Self> {
        Ok(Self {
            dir: dir.to_path_buf(),
            secrets: secrets.to_path_buf(),
            policy: PolicyFile::new(dir.join("policy.json")),
            net,
            outside,
            log: Log::open(&dir.join("log").join("requests.jsonl"))?,
            forks: Mutex::new(HashMap::new()),
            access: Mutex::new(HashMap::new()),
            connections: Watched::with(
                secrets.join(crate::connect::store::SECRETS),
                Bindings::from_json,
            ),
            refreshing: Mutex::new(()),
            turned: Mutex::new(HashMap::new()),
            failed: Mutex::new(HashMap::new()),
        })
    }

    /// Where the gate keeps the agents' OpenHerd keys and the sign-ins it refreshed.
    pub(crate) fn keys(&self) -> PathBuf {
        self.dir.join("keys")
    }
}

/// The log: one JSON line per request (no headers or bodies), at `log/requests.jsonl`. Past
/// [`LOG_MOST`] it starts again, and the one before is kept as `requests.jsonl.1`.
pub(crate) struct Log {
    /// Where it is.
    path: PathBuf,
    /// The file, and how large it is.
    file: Mutex<(File, u64)>,
}

impl Log {
    /// The log at `path`, added to.
    fn open(path: &Path) -> io::Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            file: Mutex::new(Self::file(path)?),
        })
    }

    /// The log's file, added to, and how large it is.
    fn file(path: &Path) -> io::Result<(File, u64)> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    /// Adds a line: `t` (now, to the millisecond) and then these fields.
    pub(crate) fn write(&self, fields: Vec<(&str, Json)>) {
        let mut all = vec![("t", stamp())];
        all.extend(fields);
        let line = dumps(&Json::obj(&all)) + "\n";
        let mut held = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if held.1 + line.len() as u64 > LOG_MOST
            && rotate(&self.path, 0)
            && let Ok(fresh) = Self::file(&self.path)
        {
            *held = fresh;
        }
        if held.0.write_all(line.as_bytes()).is_ok() {
            held.1 += line.len() as u64;
        }
    }

    /// Adds a request's line: whether it went, and why.
    pub(crate) fn request(&self, line: &Line<'_>) {
        let path: String = line
            .path
            .split('?')
            .next()
            .unwrap_or("")
            .chars()
            .take(200)
            .collect();
        self.write(vec![
            ("ok", Json::Bool(line.ok)),
            ("method", Json::str(line.method)),
            ("host", Json::str(line.host)),
            ("path", Json::Str(path)),
            ("why", Json::str(line.why)),
        ]);
    }
}

/// A request's line in the log.
pub(crate) struct Line<'a> {
    /// Whether it went.
    pub(crate) ok: bool,
    /// Its method.
    pub(crate) method: &'a str,
    /// The host it named.
    pub(crate) host: &'a str,
    /// Its path (the query is left out).
    pub(crate) path: &'a str,
    /// Why.
    pub(crate) why: &'a str,
}

/// Now, in seconds since 1970, to the millisecond.
fn stamp() -> Json {
    let t = (crate::paths::now() * 1000.0).round() / 1000.0;
    serde_json::Number::from_f64(t).map_or(Json::Null, Json::Num)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_gate_pys_fields() {
        let dir = std::env::temp_dir().join(format!("gate-log-{}", uuid::Uuid::new_v4()));
        let log = Log::open(&dir.join("log").join("requests.jsonl")).unwrap();
        log.request(&Line {
            ok: false,
            method: "GET",
            host: "example.com",
            path: &format!("/{}?secret=1", "é".repeat(300)),
            why: "a reason",
        });
        let text = std::fs::read_to_string(dir.join("log").join("requests.jsonl")).unwrap();
        let line: Value = serde_json::from_str(text.trim()).unwrap();
        let pieces: Vec<&str> = text.split("\": ").collect();
        let keys: Vec<&str> = pieces[..pieces.len() - 1]
            .iter()
            .filter_map(|p| p.rsplit('"').next())
            .collect();
        assert_eq!(keys, ["t", "ok", "method", "host", "path", "why"]);
        assert_eq!(line["path"].as_str().unwrap().chars().count(), 200);
        assert!(!text.contains("secret") && text.contains("\\u00e9"));
        assert!(line["t"].as_f64().unwrap() > 1.7e9 && line["ok"] == false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A request's line, with `why`.
    fn line(why: &str) -> Line<'_> {
        Line {
            ok: true,
            method: "GET",
            host: "example.com",
            path: "/",
            why,
        }
    }

    #[test]
    fn the_log_starts_again_past_its_size_keeping_the_one_before() {
        let dir = std::env::temp_dir().join(format!("gate-log-{}", uuid::Uuid::new_v4()));
        let file = dir.join("log").join("requests.jsonl");
        std::fs::create_dir_all(dir.join("log")).unwrap();
        std::fs::write(&file, "x".repeat(usize::try_from(LOG_MOST).unwrap() - 10)).unwrap();
        let log = Log::open(&file).unwrap();
        log.request(&line("over"));
        log.request(&line("after"));
        let now = std::fs::read_to_string(&file).unwrap();
        let before = std::fs::read_to_string(crate::paths::older(&file)).unwrap();
        assert!(before.starts_with("xxx") && !before.contains("over"));
        assert_eq!(now.lines().count(), 2, "{now}");
        assert!(now.contains("over") && now.contains("after"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
