//! The gate's rules from `policy.json`, which `openherd` writes: the projects' repositories
//! and sites, and whether the person's accounts are on. Read again whenever the file changes (a
//! new project, say); a copy that's half written keeps the last good one.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// The rules as last read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Policy {
    /// The projects' repositories, `owner/name`, lowercased.
    pub(crate) repos: BTreeSet<String>,
    /// The projects' sites (OpenHerd), by host, lowercased.
    pub(crate) sites: BTreeSet<String>,
    /// Whether the person turned their accounts' connectors on.
    pub(crate) accounts: bool,
}

impl Policy {
    /// What the rules let the person's GitHub key change, in words.
    pub(crate) fn shown(&self) -> String {
        let names = self.repos.iter().cloned().collect::<Vec<_>>().join(", ");
        let names = if names.is_empty() {
            "none here".to_string()
        } else {
            names
        };
        format!("the projects' repositories ({names}) and your forks")
    }

    /// The rules in a policy file's JSON; None if it isn't an object.
    fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let names = |key: &str| -> BTreeSet<String> {
            object
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect()
        };
        Some(Self {
            repos: names("repos"),
            sites: names("sites"),
            accounts: object.get("accounts").is_some_and(truthy),
        })
    }
}

/// Whether Python reads a JSON value as true.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// When a file was last changed, and its size.
type Stamp = (u128, u64);

/// How long after a change the file is read again whatever its stamp says: a file's time moves
/// in steps (on Windows, about 15 ms), so two quick writes of one size can share a stamp.
const SETTLING: Duration = Duration::from_secs(2);

/// The policy file, and what it said when last read.
pub(crate) struct PolicyFile {
    path: PathBuf,
    last: Mutex<(Option<Stamp>, Arc<Policy>)>,
}

impl PolicyFile {
    /// The rules at `path`, read on first use.
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            last: Mutex::new((None, Arc::new(Policy::default()))),
        }
    }

    /// The rules as they are now: read again if the file's time or size changed, or it changed
    /// only just now.
    pub(crate) fn get(&self) -> Arc<Policy> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(stamp) = self.stamp() else {
            return last.1.clone();
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        if last.0 != Some(stamp) || now.saturating_sub(stamp.0) < SETTLING.as_nanos() {
            let read = std::fs::read(&self.path)
                .ok()
                .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
                .and_then(|value| Policy::from_json(&value));
            if let Some(policy) = read {
                *last = (Some(stamp), Arc::new(policy));
            }
        }
        last.1.clone()
    }

    /// The file's modification time (nanoseconds) and size.
    fn stamp(&self) -> Option<(u128, u64)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        let when = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some((when.as_nanos(), meta.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_again_when_it_changes_and_kept_when_half_written() {
        let dir = std::env::temp_dir().join(format!("gate-policy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("policy.json");
        let policy = PolicyFile::new(file.clone());
        assert_eq!(*policy.get(), Policy::default());
        assert_eq!(
            policy.get().shown(),
            "the projects' repositories (none here) and your forks"
        );
        std::fs::write(
            &file,
            r#"{"repos": ["Owner/Project", "", 3], "sites": ["OpenHerd.example"], "accounts": 1}"#,
        )
        .unwrap();
        let read = policy.get();
        assert!(read.repos.contains("owner/project") && read.repos.len() == 1);
        assert!(read.sites.contains("openherd.example") && read.accounts);
        std::fs::write(&file, r#"{"repos": ["other/one"#).unwrap();
        assert_eq!(policy.get(), read, "half written: the last good copy");
        std::fs::write(&file, r#"["not", "an", "object", "at", "all"]"#).unwrap();
        assert_eq!(policy.get(), read);
        std::fs::write(&file, r#"{"repos": ["b/b", "a/a"], "accounts": false}"#).unwrap();
        let read = policy.get();
        assert_eq!(
            read.shown(),
            "the projects' repositories (a/a, b/b) and your forks"
        );
        assert!(!read.accounts && read.sites.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_quick_writes_of_one_size_are_both_read() {
        let dir = std::env::temp_dir().join(format!("gate-policy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("policy.json");
        let policy = PolicyFile::new(file.clone());
        let when = SystemTime::now();
        let write = |text: &str| {
            std::fs::write(&file, text).unwrap();
            let f = std::fs::File::options().write(true).open(&file).unwrap();
            f.set_modified(when).unwrap();
        };
        write(r#"{"accounts": true}"#);
        assert!(policy.get().accounts);
        write(r#"{"accounts":false}"#);
        assert!(!policy.get().accounts, "the same time and size, read again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
