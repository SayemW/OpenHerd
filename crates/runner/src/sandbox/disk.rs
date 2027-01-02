//! What OpenHerd takes on this computer's disk, and what older builds of the box leave in Docker,
//! tidied after a build: only OpenHerd's, never another program's. Its images carry the label
//! [`LABEL`]. Docker's build cache has no labels: OpenHerd's records are those of the steps that
//! led to the box's program ([`BOX_BIN`], which the Dockerfile copies in), and those after them,
//! back to the base image Docker pulled.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::paths::path;
use crate::run::{HOME_VOLUME, WORK_VOLUME, sh};
use crate::ui;

use super::BOX_BIN;

/// The label everything of OpenHerd's in Docker carries: the box's images (its build sets it, and
/// so does the Dockerfile), and so the containers made from them, its networks and its volumes.
pub(crate) const LABEL: &str = "openherd.box";
/// The label, as Docker is given it.
pub(super) const OURS: &str = "openherd.box=1";

/// A record of Docker's build cache, as Docker shows it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Record {
    /// Its id.
    pub(super) id: String,
    /// The records it was built on.
    pub(super) parents: Vec<String>,
    /// What made it: a step of a Dockerfile, or the base image pulled.
    pub(super) description: String,
    /// Whether a build uses it now.
    pub(super) in_use: bool,
    /// Whether an image or another record holds the same files: the box's image, for its build.
    pub(super) shared: bool,
    /// Its size, in bytes.
    pub(super) size: u64,
    /// When a build made it, as Docker writes it.
    pub(super) created: String,
    /// When a build last used it, as Docker writes it.
    pub(super) used: String,
}

/// A field of Docker's JSON, as text, whether Docker wrote a string or not.
fn text(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A size as Docker writes it ("4.11GB", "739.3MB", "0B"), in bytes.
pub(super) fn bytes(size: &str) -> u64 {
    let size = size.trim();
    let at = size
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(size.len());
    let (number, unit) = size.split_at(at);
    let scale = match unit {
        "" | "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        _ => 0.0,
    };
    // A size on disk: whole bytes, and never below zero.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (number.trim().parse::<f64>().unwrap_or(0.0) * scale) as u64;
    n
}

/// A size in bytes, for the person: "4.1 GB", "740 MB", "2.3 MB", "0 B".
pub(crate) fn human(n: u64) -> String {
    // Two or three figures are all a size needs.
    #[allow(clippy::cast_precision_loss)]
    let f = n as f64;
    let units = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("kB", 1e3)];
    let Some((unit, scale)) = units.into_iter().find(|(_, s)| f >= *s) else {
        return format!("{n} B");
    };
    let v = f / scale;
    if v < 10.0 {
        format!("{v:.1} {unit}")
    } else {
        format!("{v:.0} {unit}")
    }
}

/// The build cache's records, from `docker system df -v`'s JSON.
pub(super) fn records(df: &Value) -> Vec<Record> {
    let list = df["BuildCache"].as_array();
    list.into_iter().flatten().map(record).collect()
}

/// The build cache's records, from what `docker buildx du` says: one's JSON on each line.
pub(super) fn listed(du: &str) -> Vec<Record> {
    let lines = du.lines().filter_map(|l| serde_json::from_str(l).ok());
    lines.map(|r: Value| record(&r)).collect()
}

/// A record, as either writes it: `df` names its parents in one text and says whether it's in
/// use, `du` gives a list of them and says whether it's reclaimable.
fn record(r: &Value) -> Record {
    let parents = match &r["Parents"] {
        Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
        _ => r["Parent"]
            .as_str()
            .map_or_default(|p| p.split(',').collect()),
    };
    let parents: Vec<&str> = parents;
    let parents = parents.into_iter().map(str::trim).filter(|p| !p.is_empty());
    Record {
        id: text(r, "ID"),
        parents: parents.map(str::to_string).collect(),
        description: text(r, "Description"),
        in_use: text(r, "InUse") == "true" || text(r, "Reclaimable") == "false",
        shared: text(r, "Shared") == "true",
        size: bytes(&text(r, "Size")),
        created: text(r, "CreatedAt"),
        used: text(r, "LastUsedAt"),
    }
}

/// When Docker says a record was last used ("2026-12-16 01:12:35.19 +0000 UTC"), in nanoseconds
/// since 1970; 0 if it can't be read.
pub(super) fn when(used: &str) -> i128 {
    let mut parts = used.split_whitespace();
    let (Some(day), Some(clock), Some(zone)) = (parts.next(), parts.next(), parts.next()) else {
        return 0;
    };
    let numbers = |text: &str, by: char| -> Vec<i32> {
        text.split(by).map(|n| n.parse().unwrap_or(-1)).collect()
    };
    let (whole, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let (d, t) = (numbers(day, '-'), numbers(whole, ':'));
    let (Some(&[y, mo, dd]), Some(&[h, mi, se])) = (d.get(..3), t.get(..3)) else {
        return 0;
    };
    let nanos: u32 = format!("{fraction:0<9}")
        .get(..9)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let offset = zone.trim_start_matches(['+', '-']);
    let (oh, om) = (offset.get(..2), offset.get(2..4));
    let (Some(oh), Some(om)) = (
        oh.and_then(|n| n.parse::<i8>().ok()),
        om.and_then(|n| n.parse::<i8>().ok()),
    ) else {
        return 0;
    };
    let to_u8 = |n: i32| u8::try_from(n).ok();
    let date = to_u8(mo)
        .and_then(|m| time::Month::try_from(m).ok())
        .zip(to_u8(dd))
        .and_then(|(m, dd)| time::Date::from_calendar_date(y, m, dd).ok());
    let clock = to_u8(h)
        .zip(to_u8(mi))
        .zip(to_u8(se))
        .and_then(|((h, mi), se)| time::Time::from_hms_nano(h, mi, se, nanos).ok());
    let zone = time::UtcOffset::from_hms(sign * oh, sign * om, 0).ok();
    match (date, clock, zone) {
        (Some(date), Some(clock), Some(zone)) => time::PrimitiveDateTime::new(date, clock)
            .assume_offset(zone)
            .unix_timestamp_nanos(),
        _ => 0,
    }
}

/// OpenHerd's records: the steps that led to the box's program and those after them, back to
/// (not with) the base image.
pub(super) fn ours(records: &[Record]) -> HashSet<String> {
    let by: HashMap<&str, &Record> = records.iter().map(|r| (r.id.as_str(), r)).collect();
    let marked: Vec<&str> = records
        .iter()
        .filter(|r| r.description.contains(BOX_BIN))
        .map(|r| r.id.as_str())
        .collect();
    let mut found = lineage(records, &marked);
    found.retain(|id| {
        by.get(id.as_str())
            .is_some_and(|r| !r.description.starts_with("pulled from"))
    });
    found
}

/// The records `from` were built on, back to the first, and those built on `from`.
fn lineage(records: &[Record], from: &[&str]) -> HashSet<String> {
    let by: HashMap<&str, &Record> = records.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut kids: HashMap<&str, Vec<&str>> = HashMap::new();
    for r in records {
        for p in &r.parents {
            kids.entry(p.as_str()).or_default().push(r.id.as_str());
        }
    }
    let mut found: HashSet<String> = HashSet::new();
    let mut up: Vec<&str> = from.to_vec();
    while let Some(id) = up.pop() {
        if found.insert(id.to_string())
            && let Some(r) = by.get(id)
        {
            up.extend(r.parents.iter().map(String::as_str));
        }
    }
    let mut down: Vec<&str> = from.to_vec();
    while let Some(id) = down.pop() {
        for kid in kids.get(id).into_iter().flatten() {
            if found.insert((*kid).to_string()) {
                down.push(kid);
            }
        }
    }
    found
}

/// What older builds of the box left in the build cache: OpenHerd's records but the newest
/// build's, none held by a build or an image. The newest build's are the lineage of the record
/// with the box's program made last. Not of the record used last: a build touches the records it
/// reused as well as its own, in no set order, and an older build's when its image goes.
pub(super) fn leftovers(records: &[Record]) -> Vec<String> {
    let ours = ours(records);
    let newest = records
        .iter()
        .filter(|r| ours.contains(&r.id) && r.description.contains(BOX_BIN))
        .max_by_key(|r| when(&r.created));
    let Some(newest) = newest else {
        return Vec::new();
    };
    let keep = lineage(records, &[newest.id.as_str()]);
    let mut gone: Vec<String> = records
        .iter()
        .filter(|r| ours.contains(&r.id) && !keep.contains(&r.id) && !r.in_use && !r.shared)
        .map(|r| r.id.clone())
        .collect();
    gone.sort();
    gone
}

/// The build cache's records. `df` has them too, but first adds up every volume on the computer,
/// which takes minutes with large ones: it's asked only where `du` can't say it in JSON.
fn build_cache() -> Vec<Record> {
    let du = sh(&["docker", "buildx", "du", "--format", "{{json .}}"]);
    if du.ok() {
        return listed(&du.stdout);
    }
    df().map_or_default(|df| records(&df))
}

/// Docker's disk use, as `docker system df -v` shows it: minutes with large volumes.
fn df() -> Option<Value> {
    let out = sh(&["docker", "system", "df", "-v", "--format", "{{json .}}"]);
    serde_json::from_str(out.stdout.trim()).ok()
}

/// What a prune says it freed, in bytes: its line "Total…: SIZE".
pub(super) fn freed(said: &str) -> u64 {
    said.lines()
        .filter(|l| l.trim_start().starts_with("Total"))
        .filter_map(|l| l.split_whitespace().last())
        .map(bytes)
        .sum()
}

/// Removes what older builds of the box left in Docker, after a build: their images no
/// container uses, and their build cache. Only OpenHerd's.
pub(crate) fn prune() {
    if crate::smol::on() {
        crate::smol::tidy();
        return;
    }
    let step = ui::step("Removing what older builds of the box left in Docker");
    let label = format!("label={LABEL}");
    let mut total = freed(&sh(&["docker", "image", "prune", "-f", "--filter", &label]).stdout);
    let gone = leftovers(&build_cache());
    if !gone.is_empty() {
        // Record ids are letters and digits: as one pattern, each matches only itself.
        let ids = format!("id={}", gone.join("|"));
        total += freed(&sh(&["docker", "builder", "prune", "-f", "--filter", &ids]).stdout);
    }
    if total > 0 {
        step.done_as(&format!(
            "Removed {} that older builds of the box left in Docker",
            human(total)
        ));
    } else {
        step.unsaid();
    }
}

/// The box's images: what their layers take, each counted once.
fn image_bytes(df: &Value) -> u64 {
    let label = format!("label={LABEL}");
    let ids = sh(&[
        "docker",
        "image",
        "ls",
        "-a",
        "-q",
        "--no-trunc",
        "--filter",
        &label,
    ])
    .stdout;
    let ids: HashSet<&str> = ids.split_whitespace().collect();
    let images: Vec<&Value> = df["Images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| ids.contains(text(i, "ID").as_str()))
        .collect();
    let unique: u64 = images.iter().map(|i| bytes(&text(i, "UniqueSize"))).sum();
    let shared = images.iter().map(|i| bytes(&text(i, "SharedSize"))).max();
    match unique + shared.unwrap_or(0) {
        0 => images.iter().map(|i| bytes(&text(i, "Size"))).sum(),
        n => n,
    }
}

/// What the runner's logs take.
fn log_bytes() -> u64 {
    std::fs::read_dir(path(&["log"]))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .filter(std::fs::Metadata::is_file)
        .map(|m| m.len())
        .sum()
}

/// What OpenHerd's build cache takes beyond the box's image: its records no image shares.
pub(super) fn cache_bytes(records: &[Record]) -> u64 {
    let ours = ours(records);
    records
        .iter()
        .filter(|r| ours.contains(&r.id) && !r.shared)
        .map(|r| r.size)
        .sum()
}

/// What OpenHerd takes on disk, in a line: the box's image, its volumes, its build cache and the
/// logs. None when Docker doesn't say.
pub(super) fn usage() -> Option<String> {
    if crate::smol::on() {
        let logs = log_bytes();
        let (image, files, rest) = crate::smol::takes()?;
        return Some(format!(
            "OpenHerd takes {} on disk: the box's image {}, your agents' files {}, what builds and \
             runs the box {}, logs {}",
            human(image + files + rest + logs),
            human(image),
            human(files),
            human(rest),
            human(logs)
        ));
    }
    let df = df()?;
    let image = image_bytes(&df);
    let volumes: u64 = df["Volumes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| [HOME_VOLUME, WORK_VOLUME].contains(&text(v, "Name").as_str()))
        .map(|v| bytes(&text(v, "Size")))
        .sum();
    let cache = cache_bytes(&records(&df));
    let logs = log_bytes();
    let left = crate::smol::left();
    let copy = if left > 0 {
        format!(", the agents' files as they were on smolvm {}", human(left))
    } else {
        String::new()
    };
    Some(format!(
        "OpenHerd takes {} on disk: the box's image {}, its volumes {}, build cache {}, logs {}{copy}",
        human(image + volumes + cache + logs + left),
        human(image),
        human(volumes),
        human(cache),
        human(logs)
    ))
}
