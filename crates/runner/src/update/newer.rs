//! Telling the person when there's something newer, as other command-line tools do (GitHub's
//! `gh`, Codex): a listener (one runs while any agent does) looks at most once a day, and keeps
//! what it found in `update.json`.
//!
//! * A newer OpenHerd: the newest `SHA256SUMS` names other files than this one's.
//! * The agents' apps a week old: the box's apps update only with the box (their own updaters
//!   are off in it), and most release every few days.
//!
//! While OpenHerd updates itself (`auto`), it fetches and rebuilds what's newer on its own, and its
//! own notification says what it updated. Else each is told once as a desktop notification. Either
//! way, after each of the person's `openherd` commands while it's so.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{assets, differ, installed_in, newest_sums, source, sum_for};
use crate::paths::path;
use crate::run::{IMAGE, sh};

/// Seconds between looks, and between the updates OpenHerd begins on its own.
pub(super) const DAY: f64 = 24.0 * 60.0 * 60.0;
/// How old the box's apps are, in seconds, when they're told of.
const WEEK: f64 = 7.0 * DAY;
/// Where the person reads what changed in OpenHerd's runner.
pub(crate) const CHANGES: &str = "https://github.com/SayemW/OpenHerd/commits/main/crates/runner";

/// Something newer to tell of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    /// A newer OpenHerd is out.
    Newer,
    /// The box's agent apps are a week old or more.
    OldApps,
}

impl News {
    /// What the person is told, in a notification and after their commands, while OpenHerd
    /// updates itself (`auto`) or not.
    pub(crate) fn text(self, auto: bool) -> &'static str {
        match (self, auto) {
            (Self::Newer, false) => {
                "A newer OpenHerd is out. Run: openherd update (your agents carry on where they \
                 were)"
            }
            (Self::Newer, true) => {
                "A newer OpenHerd is out. It goes in once your agents are idle, or now with: \
                 openherd update (your agents carry on where they were)"
            }
            (Self::OldApps, false) => {
                "Your agents' apps are a week old or more. Run: openherd update for the newest \
                 (your agents carry on where they were)"
            }
            (Self::OldApps, true) => {
                "Your agents' apps are a week old or more. The newest go in once your agents are \
                 idle, or now with: openherd update (your agents carry on where they were)"
            }
        }
    }
}

/// What the looks found.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub(super) struct Seen {
    /// When one last looked, in seconds since 1970.
    #[serde(default)]
    checked: f64,
    /// The newest `SHA256SUMS`.
    #[serde(default)]
    pub(super) sums: String,
    /// The newest OpenHerd a notification told of: its sums for this computer and the box.
    #[serde(default)]
    told: String,
    /// The box's image, and since when the looks have seen it.
    #[serde(default)]
    image: String,
    #[serde(default)]
    image_since: f64,
    /// The box's image a notification told of as old.
    #[serde(default)]
    told_image: String,
    /// When OpenHerd last began to get its update ready (`auto`): once a day at most.
    #[serde(default)]
    pub(super) tried: f64,
    /// When OpenHerd's own update last failed: it's tried again a day later.
    #[serde(default)]
    pub(super) failed: f64,
    /// When OpenHerd's own update got the new box ready, until it goes in: its deadline counts
    /// from then.
    #[serde(default)]
    pub(super) ready: f64,
}

/// The file the looks keep what they found in.
pub(super) fn seen_file() -> PathBuf {
    path(&["update.json"])
}

/// The lock one look or update at a time holds, while it reads and writes what the looks found.
fn lock() -> Option<File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(&["update.lock"]))
        .ok()
}

/// The lock, unless another look or update holds it: held until it's dropped. On a file system
/// without locks, each gets it.
pub(super) fn hold() -> Option<File> {
    let lock = lock()?;
    match lock.try_lock() {
        Err(TryLockError::WouldBlock) => None,
        _ => Some(lock),
    }
}

/// Whether another look or update holds the lock.
pub(super) fn held() -> bool {
    lock().is_some_and(|lock| matches!(lock.try_lock(), Err(TryLockError::WouldBlock)))
}

/// The lock, once the look or update that holds it is done.
pub(super) fn wait_for_lock() -> anyhow::Result<File> {
    let lock = lock()
        .ok_or_else(|| anyhow::anyhow!("couldn't open {}", path(&["update.lock"]).display()))?;
    lock.lock()?;
    Ok(lock)
}

/// What the looks found, or nothing when there was none.
pub(super) fn read(file: &Path) -> Seen {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Keeps what a look found, whole: a reader never finds it half written.
pub(super) fn write(file: &Path, seen: &Seen) {
    let mut part = file.as_os_str().to_owned();
    part.push(format!(".{}", std::process::id()));
    if let Ok(text) = serde_json::to_string(seen)
        && std::fs::write(&part, text).is_ok()
        && std::fs::rename(&part, file).is_err()
    {
        let _ = std::fs::remove_file(&part);
    }
}

/// The newest OpenHerd's sums for this computer and the box, as `sums` gives them.
fn newest(sums: &str) -> String {
    assets().map_or_else(String::new, |(mine, boxed)| {
        let sum = |asset: &str| sum_for(sums, asset).unwrap_or_default();
        format!("{} {}", sum(&mine), sum(&boxed))
    })
}

/// Whether `sums` names an OpenHerd newer than the one in `dir`.
fn newer_than(dir: &Path, sums: &str) -> bool {
    !sums.is_empty() && differ(dir, sums).is_some_and(|(here, boxed)| here || boxed)
}

/// What there is to tell at `now`, by `seen`, for the OpenHerd in `dir` (None for one that
/// didn't come from OpenHerd's installer: it's updated the way it came).
fn news_in(seen: &Seen, dir: Option<&Path>, now: f64) -> Option<News> {
    if dir.is_some_and(|dir| newer_than(dir, &seen.sums)) {
        return Some(News::Newer);
    }
    (!seen.image.is_empty() && now - seen.image_since >= WEEK).then_some(News::OldApps)
}

/// What there is to tell now, by what the looks found.
pub(crate) fn news() -> Option<News> {
    news_in(
        &read(&seen_file()),
        installed_in().as_deref(),
        crate::paths::now(),
    )
}

/// The box's image now, if Docker can say.
fn box_image() -> Option<String> {
    let out = sh(&["docker", "image", "inspect", "-f", "{{.Id}}", IMAGE]);
    let id = out.stdout.trim();
    (out.ok() && !id.is_empty()).then(|| id.to_string())
}

/// Notes `image` as the box's from `now`, unless it already was.
fn see_image(seen: &mut Seen, image: Option<String>, now: f64) {
    if let Some(id) = image
        && id != seen.image
    {
        seen.image = id;
        seen.image_since = now;
    }
}

/// What a look at `now` changes in `seen`, given the newest `sums` and the box's `image` (None
/// for each it couldn't find), for the OpenHerd in `dir`: what to tell, if it wasn't told yet.
fn update_seen(
    seen: &mut Seen,
    now: f64,
    sums: Option<String>,
    image: Option<String>,
    dir: Option<&Path>,
) -> Option<News> {
    seen.checked = now;
    if let Some(sums) = sums {
        seen.sums = sums;
    }
    see_image(seen, image, now);
    match news_in(seen, dir, now)? {
        News::Newer => {
            let newest = newest(&seen.sums);
            (seen.told != newest).then(|| {
                seen.told = newest;
                News::Newer
            })
        }
        News::OldApps => (seen.told_image != seen.image).then(|| {
            seen.told_image.clone_from(&seen.image);
            News::OldApps
        }),
    }
}

/// Looks for something newer, if a day has passed since the last look, and tells the person
/// once of each, unless OpenHerd updates itself. One listener looks at a time, and none while
/// OpenHerd updates.
pub(crate) fn look_daily() {
    let Some(_lock) = hold() else {
        return;
    };
    let file = seen_file();
    let mut seen = read(&file);
    let now = crate::paths::now();
    if now - seen.checked < DAY {
        return;
    }
    let dir = installed_in();
    let sums = dir
        .as_deref()
        .and_then(|dir| newest_sums(&source(dir), Duration::from_secs(30)).ok());
    if let Some(news) = update_seen(&mut seen, now, sums, box_image(), dir.as_deref())
        && !super::auto::on()
    {
        crate::listen::notify("OpenHerd", news.text(false));
    }
    write(&file, &seen);
}

/// Notes the newest `sums`, as an update fetched them: what's newer is reckoned against them, not
/// against what the last look found, which an install since may have overtaken.
pub(super) fn saw_sums(sums: &str) {
    let file = seen_file();
    let mut seen = read(&file);
    sums.clone_into(&mut seen.sums);
    write(&file, &seen);
}

/// Notes the box `openherd update` just built: its apps are the newest.
pub(crate) fn box_rebuilt() {
    let file = seen_file();
    let mut seen = read(&file);
    see_image(&mut seen, box_image(), crate::paths::now());
    seen.ready = 0.0;
    write(&file, &seen);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the box runs this very build, as on Linux: then the two are one file's copies.
    fn shared() -> bool {
        let (mine, theirs) = assets().unwrap();
        mine == theirs
    }

    /// A folder like the installer's: this program and the box's, with these bytes.
    fn installed(here: &[u8], boxed: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("openherd-newer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(super::super::program_in(&dir), here).unwrap();
        let boxed = if shared() { here } else { boxed };
        std::fs::write(dir.join("openherd-box"), boxed).unwrap();
        dir
    }

    /// A `SHA256SUMS` naming these bytes for this computer and the box.
    fn sums_for(here: &[u8], boxed: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let (mine, theirs) = assets().unwrap();
        let hex = |b: &[u8]| super::super::hex(&Sha256::digest(b));
        if shared() {
            return format!("{}  {mine}\n", hex(here));
        }
        format!("{}  {mine}\n{}  {theirs}\n", hex(here), hex(boxed))
    }

    #[test]
    fn a_newer_openherd_is_told_of_once() {
        let dir = installed(b"old", b"old box");
        let at = Some(dir.as_path());
        let mut seen = Seen::default();
        let same = Some(sums_for(b"old", b"old box"));
        assert_eq!(update_seen(&mut seen, 1.0, same, None, at), None);
        let newer = sums_for(b"new", b"old box");
        let told = update_seen(&mut seen, 2.0, Some(newer.clone()), None, at);
        assert_eq!(told, Some(News::Newer));
        assert_eq!(
            news_in(&seen, at, 2.0),
            Some(News::Newer),
            "said after commands"
        );
        assert_eq!(
            update_seen(&mut seen, 3.0, Some(newer), None, at),
            None,
            "once"
        );
        assert_eq!(
            update_seen(&mut seen, 4.0, None, None, at),
            None,
            "a look that fetched nothing keeps what it knew, and tells nothing again"
        );
        assert_eq!(news_in(&seen, at, 4.0), Some(News::Newer));
        assert_eq!(
            news_in(&seen, None, 4.0),
            None,
            "not for a build of one's own"
        );
        if !shared() {
            let newest = Some(sums_for(b"old", b"new box"));
            let told = update_seen(&mut seen, 5.0, newest, None, at);
            assert_eq!(told, Some(News::Newer), "a newer box is a newer OpenHerd");
            std::fs::write(dir.join("openherd-box"), b"new box").unwrap();
            assert_eq!(
                news_in(&seen, at, 5.0),
                None,
                "once updated, nothing to say"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn apps_a_week_old_are_told_of_once_a_box() {
        let mut seen = Seen::default();
        let image = || Some("sha256:a".to_string());
        assert_eq!(update_seen(&mut seen, 0.0, None, image(), None), None);
        assert_eq!(update_seen(&mut seen, DAY, None, image(), None), None);
        let told = update_seen(&mut seen, WEEK, None, image(), None);
        assert_eq!(
            told,
            Some(News::OldApps),
            "a week after the box was first seen"
        );
        assert_eq!(news_in(&seen, None, WEEK + DAY), Some(News::OldApps));
        assert_eq!(update_seen(&mut seen, WEEK + DAY, None, None, None), None);
        let rebuilt = Some("sha256:b".to_string());
        see_image(&mut seen, rebuilt.clone(), WEEK + DAY);
        assert_eq!(news_in(&seen, None, WEEK + 2.0 * DAY), None, "a new box");
        let told = update_seen(&mut seen, 2.0 * WEEK + DAY, None, rebuilt, None);
        assert_eq!(told, Some(News::OldApps), "and a week later, again");
    }

    #[test]
    fn what_a_look_found_is_kept_whole() {
        let dir = installed(b"", b"");
        let file = dir.join("update.json");
        assert_eq!(read(&file), Seen::default(), "no look yet");
        let seen = Seen {
            checked: 7.0,
            sums: "ab  openherd-x\n".into(),
            told: "ab cd".into(),
            image: "sha256:a".into(),
            image_since: 3.0,
            told_image: String::new(),
            tried: 0.0,
            failed: 0.0,
            ready: 0.0,
        };
        write(&file, &seen);
        assert_eq!(read(&file), seen);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
