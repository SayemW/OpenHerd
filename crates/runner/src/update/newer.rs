//! Telling the person when there's something newer, as other command-line tools do (GitHub's
//! `gh`, Codex): a listener (one runs while any agent does) looks once an hour, and keeps what it
//! found in `update.json`.
//!
//! * A newer OpenHerd: the newest `SHA256SUMS` names other files than this one's. It may have an
//!   urgent fix that this one lacks (`urgent`).
//! * The agents' apps a week old: the box's apps update only with the box (their own updaters
//!   are off in it), and most release every few days.
//!
//! While OpenHerd updates itself (`auto`), it fetches and rebuilds what's newer on its own, and its
//! own notification says what it updated. Else each is told once as a desktop notification, a newer
//! OpenHerd without an urgent fix once a day at most. Either way, after each of the person's
//! `openherd` commands while it's so.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::urgent::{self, HOUR};
use super::{assets, differ, installed_in, newest_sums, program_in, source, sum_for};
use crate::paths::path;
use crate::run::{IMAGE, sh};

/// Seconds between the updates OpenHerd begins on its own.
pub(super) const DAY: f64 = 24.0 * 60.0 * 60.0;
/// How old the box's apps are, in seconds, when they're told of.
const WEEK: f64 = 7.0 * DAY;
/// Where the person reads what changed in OpenHerd's runner.
pub(crate) const CHANGES: &str =
    "https://github.com/openherd-ai/OpenHerd/commits/main/crates/runner";

/// Something newer to tell of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    /// A newer OpenHerd is out.
    Newer,
    /// A newer OpenHerd is out, with an urgent fix this one lacks.
    Urgent,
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
            (Self::Urgent, false) => {
                "An urgent fix for OpenHerd is out. Run now: openherd update (your agents carry on \
                 where they were)"
            }
            (Self::Urgent, true) => {
                "An urgent fix for OpenHerd is out. It goes in by itself within a few hours, or now \
                 with: openherd update (your agents carry on where they were)"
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
    /// When they were fetched, in seconds since 1970.
    #[serde(default)]
    sums_at: f64,
    /// The newest OpenHerd a notification told of: its sums for this computer and the box.
    #[serde(default)]
    told: String,
    /// When, in seconds since 1970.
    #[serde(default)]
    told_at: f64,
    /// The box's image, and since when the looks have seen it.
    #[serde(default)]
    image: String,
    #[serde(default)]
    image_since: f64,
    /// The box's image a notification told of as old.
    #[serde(default)]
    told_image: String,
    /// When OpenHerd's own update (`auto`) last began to fetch a newer OpenHerd: once a day at
    /// most.
    #[serde(default)]
    pub(super) fetched: f64,
    /// When it last began to build a new box: once a day at most.
    #[serde(default)]
    pub(super) tried: f64,
    /// When OpenHerd's own update last failed: it's tried again a day later.
    #[serde(default)]
    pub(super) failed: f64,
    /// When OpenHerd's own update got the new box ready, until it goes in: its deadline counts
    /// from then.
    #[serde(default)]
    pub(super) ready: f64,
    /// Whether the box that runs lacks an urgent fix, from the look that found it until the box
    /// starts again from a new one.
    #[serde(default)]
    pub(super) urgent: bool,
    /// How many urgent fixes the OpenHerd has that OpenHerd's own update put in place: a listener
    /// that runs on is still the one before, and knows only how many that one had.
    #[serde(default)]
    fixes: u32,
}

impl Seen {
    /// Whether the newest OpenHerd has an urgent fix that the one in place lacks.
    fn lacks_fix(&self) -> bool {
        urgent::newest(&self.sums) > self.fixes.max(urgent::here())
    }

    /// Notes that the newest OpenHerd is in place now, its urgent fixes with it: the box lacks
    /// them still.
    pub(super) fn in_place(&mut self) {
        self.urgent |= self.lacks_fix();
        self.fixes = urgent::newest(&self.sums);
    }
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
pub(crate) fn held() -> bool {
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

/// When the OpenHerd in `dir` was put there, in seconds since 1970: 0 when that can't be read.
fn placed(dir: &Path) -> f64 {
    std::fs::metadata(program_in(dir))
        .and_then(|program| program.modified())
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0.0, |since| since.as_secs_f64())
}

/// Whether what the looks found names an OpenHerd newer than the one in `dir`. Sums fetched before
/// that one was put there say nothing of it: the installer ran since, and got the newest.
fn newer_than(dir: &Path, seen: &Seen) -> bool {
    !seen.sums.is_empty()
        && seen.sums_at >= placed(dir)
        && differ(dir, &seen.sums).is_some_and(|(here, boxed)| here || boxed)
}

/// What there is to tell at `now`, by `seen`, for the OpenHerd in `dir` (None for one that
/// didn't come from OpenHerd's installer: it's updated the way it came).
fn news_in(seen: &Seen, dir: Option<&Path>, now: f64) -> Option<News> {
    if dir.is_some_and(|dir| newer_than(dir, seen)) {
        return Some(if seen.lacks_fix() {
            News::Urgent
        } else {
            News::Newer
        });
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
    if crate::smol::on() {
        return crate::smol::built().map(|b| format!("{} {}", b.hash, b.created));
    }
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
        seen.sums_at = now;
    }
    see_image(seen, image, now);
    let news = news_in(seen, dir, now)?;
    seen.urgent |= news == News::Urgent;
    match news {
        News::Newer | News::Urgent => {
            let newest = newest(&seen.sums);
            let due = news == News::Urgent || now - seen.told_at >= DAY;
            (due && seen.told != newest).then(|| {
                seen.told = newest;
                seen.told_at = now;
                news
            })
        }
        News::OldApps => (seen.told_image != seen.image).then(|| {
            seen.told_image.clone_from(&seen.image);
            News::OldApps
        }),
    }
}

/// Looks for something newer, if an hour has passed since the last look, and tells the person
/// once of each, unless OpenHerd updates itself. One listener looks at a time, and none while
/// OpenHerd updates.
pub(crate) fn look_hourly() {
    let Some(_lock) = hold() else {
        return;
    };
    let file = seen_file();
    let mut seen = read(&file);
    let now = crate::paths::now();
    if now - seen.checked < HOUR {
        return;
    }
    // A box that starts again for another reason has the fix too.
    seen.urgent &= seen.lacks_fix() || crate::sandbox::outdated();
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
    seen.sums_at = crate::paths::now();
    write(&file, &seen);
}

/// Notes the box `openherd update` just built: its apps are the newest.
pub(crate) fn box_rebuilt() {
    let file = seen_file();
    let mut seen = read(&file);
    see_image(&mut seen, box_image(), crate::paths::now());
    seen.ready = 0.0;
    seen.urgent = false;
    write(&file, &seen);
}

#[cfg(test)]
mod tests;
