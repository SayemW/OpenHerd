//! The gate's rules from `policy.json`, which `openherd` writes: the projects' repositories
//! and sites. Read again whenever the file changes (a
//! new project, say); a copy that's half written keeps the last good one.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// The rules as last read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Policy {
    /// The projects' repositories (`owner/name`), and organizations whose every repository is a
    /// project's (`owner`), lowercased.
    pub(crate) repos: BTreeSet<String>,
    /// The projects' sites (OpenHerd), by host, lowercased.
    pub(crate) sites: BTreeSet<String>,
}

/// `place` in words: a repository, or all of an organization's.
pub(crate) fn named(place: &str) -> String {
    if place.contains('/') {
        place.to_string()
    } else {
        format!("all of {place}'s repositories")
    }
}

impl Policy {
    /// Whether `repo` (`owner/name`, lowercased) is a project's, or in a project's organization.
    pub(crate) fn has(&self, repo: &str) -> bool {
        let owner = repo.split('/').next().unwrap_or_default();
        self.repos.contains(repo) || self.repos.contains(owner)
    }

    /// Whether `org` is a project's organization.
    pub(crate) fn has_org(&self, org: &str) -> bool {
        self.repos.contains(&org.to_lowercase())
    }

    /// What the rules let the person's GitHub key change, in words.
    pub(crate) fn shown(&self) -> String {
        let names: Vec<String> = self.repos.iter().map(|place| named(place)).collect();
        let names = names.join(", ");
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
        })
    }
}

/// When a file was last changed, and its size.
type Stamp = (u128, u64);

/// How long after a change the file is read again whatever its stamp says: a file's time moves
/// in steps (on Windows, about 15 ms), so two quick writes of one size can share a stamp.
const SETTLING: Duration = Duration::from_secs(2);

/// The policy file, and what it said when last read.
pub(crate) type PolicyFile = Watched<Policy>;

impl PolicyFile {
    /// The rules at `path`, read on first use.
    pub(crate) fn new(path: PathBuf) -> Self {
        Self::with(path, Policy::from_json)
    }
}

/// A JSON file the gate reads again whenever it changes, and what it said when last read: a
/// copy that's half written, or that doesn't read as `T`, keeps the last good one.
pub(crate) struct Watched<T> {
    path: PathBuf,
    read: fn(&Value) -> Option<T>,
    last: Mutex<(Option<Stamp>, Arc<T>)>,
}

impl<T: Default> Watched<T> {
    /// The file at `path`, read as `read` says, on first use.
    pub(crate) fn with(path: PathBuf, read: fn(&Value) -> Option<T>) -> Self {
        Self {
            path,
            read,
            last: Mutex::new((None, Arc::new(T::default()))),
        }
    }

    /// What it says now: read again if the file's time or size changed, or it changed only just
    /// now.
    pub(crate) fn get(&self) -> Arc<T> {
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
                .and_then(|value| (self.read)(&value));
            if let Some(got) = read {
                *last = (Some(stamp), Arc::new(got));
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
        assert!(read.sites.contains("openherd.example"));
        std::fs::write(&file, r#"{"repos": ["other/one"#).unwrap();
        assert_eq!(policy.get(), read, "half written: the last good copy");
        std::fs::write(&file, r#"["not", "an", "object", "at", "all"]"#).unwrap();
        assert_eq!(policy.get(), read);
        assert!(read.has("owner/project") && !read.has("owner/other"));
        std::fs::write(&file, r#"{"repos": ["b/b", "a/a", "Org"]}"#).unwrap();
        let read = policy.get();
        assert_eq!(
            read.shown(),
            "the projects' repositories (a/a, b/b, all of org's repositories) and your forks"
        );
        assert!(read.has("org/any") && read.has("a/a") && !read.has("a/other"));
        assert!(read.has_org("Org") && !read.has_org("a"));
        assert!(read.sites.is_empty());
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
        write(r#"{"repos": ["a/a"]}"#);
        assert!(policy.get().repos.contains("a/a"));
        write(r#"{"repos": ["b/b"]}"#);
        assert!(
            policy.get().repos.contains("b/b"),
            "the same time and size, read again"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
