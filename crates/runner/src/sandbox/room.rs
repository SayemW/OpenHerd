//! Whether Docker here has room for agents' work: its CPUs, memory and free disk, at two levels.
//! Under [`FLOOR`] an agent can't work at all, so joining stops and says what it needs. Under
//! [`WANTED`], what building and testing apps with a browser wants, agents work but may run short
//! or slow, so joining says so and goes on. Doctor says either, with how to give Docker more.

use crate::fail::stop;
use crate::run::{BOX, sh};
use crate::ui;

/// A mebibyte.
pub(super) const MIB: u64 = 1024 * 1024;
/// A gibibyte: Docker counts memory in them, and its settings call them GB.
pub(super) const GIB: u64 = 1024 * MIB;

/// The least an agent works in at all: below it, joining stops. Measured on Colima with a
/// stand-in for the agent's CLI (250 MB, what Codex holds idle) while it clones a project and
/// commits a change, then makes, installs and builds a Vite app. Colima's 1 GB (955 MiB in its
/// Linux) built the box and ran all of it; at 0.75 GB the CLI was killed for memory. With 0.5 GB
/// of free disk all of it ran; with 100 MB the install ran out but the clone and commit worked;
/// with 20 MB the CLI started, cloned, committed and saved 5 MB of conversation; with 2 MB
/// nothing could be written.
pub(super) const FLOOR: Need = Need {
    cpus: 1,
    memory: 896 * MIB,
    disk: 20 * MIB,
    said: "1 GB of memory and 20 MB of free disk",
};
/// What building and testing apps with a browser wants: with less, agents work, but slower or
/// short of room for big builds (at 1 GB, a Next.js app's install was killed for memory). Docker
/// reports a little less memory than its settings say: its 8 GB is 7.75 GiB.
pub(super) const WANTED: Need = Need {
    cpus: 4,
    memory: 7 * GIB + GIB / 2,
    disk: 19 * GIB + GIB / 2,
    said: "4 CPUs, 8 GB of memory and 20 GB of free disk",
};

/// An amount of room.
pub(super) struct Need {
    /// CPUs.
    cpus: u32,
    /// Memory, in bytes.
    memory: u64,
    /// Free disk, in bytes.
    disk: u64,
    /// It, for the person.
    pub(super) said: &'static str,
}

/// How much room Docker has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    /// Less than an agent works in.
    Short,
    /// Enough to work in, less than agents' work wants.
    Low,
    /// What agents' work wants, or more.
    Enough,
}

/// What Docker here has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Room {
    /// Its CPUs.
    pub(super) cpus: u32,
    /// Its memory, in bytes.
    pub(super) memory: u64,
    /// Its free disk, in bytes, when the box runs to ask.
    pub(super) free: Option<u64>,
    /// Whether that's all this computer has, less than Docker's virtual disk could grow to.
    pub(super) all: bool,
    /// Which Docker it is, for how to give it more.
    pub(super) kind: Kind,
}

/// Which Docker it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Docker on Linux: the computer's own CPUs and memory.
    Linux,
    /// Docker Desktop, on a Mac or Windows.
    Desktop,
    /// Colima, on a Mac.
    Colima,
    /// Docker in WSL, on Windows.
    Wsl,
    /// No Docker: smolvm, on a Mac.
    Smolvm,
    /// Another.
    Other,
}

/// What Docker here has, or None when it doesn't say. On smolvm, the box's share of this Mac.
pub(super) fn room() -> Option<Room> {
    if crate::smol::on() {
        let size = crate::smol::size();
        return Some(Room {
            cpus: size.cpus,
            memory: size.memory_mib * MIB,
            free: fs4::available_space(crate::paths::home()).ok(),
            all: false,
            kind: Kind::Smolvm,
        });
    }
    let info = sh(&[
        "docker",
        "info",
        "--format",
        "{{.NCPU}} {{.MemTotal}} {{.Name}} {{.OperatingSystem}}",
    ]);
    let (cpus, memory, name, os) = parse_info(&info.stdout)?;
    let kind = kind(os, name);
    let df = sh(&["docker", "exec", BOX, "df", "-Pk", "/"]);
    let linux = df.ok().then(|| parse_df(&df.stdout)).flatten();
    let (free, all) = free(kind, linux, fs4::available_space(crate::paths::home()).ok());
    Some(Room {
        cpus,
        memory,
        free,
        all,
        kind,
    })
}

/// The free disk, and whether that's all `computer` has. Outside Linux, Docker's disk is a file in
/// the person's own folder that grows as it fills: its Linux sees how big it may get (1 TB in
/// WSL), whatever this computer has left for it.
pub(super) fn free(kind: Kind, linux: Option<u64>, computer: Option<u64>) -> (Option<u64>, bool) {
    match (kind, linux, computer) {
        (Kind::Desktop | Kind::Colima | Kind::Wsl, Some(linux), Some(computer))
            if computer < linux =>
        {
            (Some(computer), true)
        }
        _ => (linux, false),
    }
}

/// CPUs, memory, the machine's name and its system's, from `docker info` as `room` asks.
pub(super) fn parse_info(text: &str) -> Option<(u32, u64, &str, &str)> {
    let mut words = text.trim().splitn(4, ' ');
    let cpus = words.next()?.parse().ok()?;
    let memory = words.next()?.parse().ok()?;
    let name = words.next().unwrap_or("");
    Some((cpus, memory, name, words.next().unwrap_or("")))
}

/// The free bytes on `/`, from `df -Pk /`: its second line's fourth column, in KiB.
pub(super) fn parse_df(text: &str) -> Option<u64> {
    let line = text.lines().nth(1)?;
    let kib: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(kib * 1024)
}

/// Which Docker: from its system's name and its machine's, which Colima names `colima` (or
/// `colima-PROFILE`).
pub(super) fn kind(os: &str, name: &str) -> Kind {
    if os.contains("Docker Desktop") {
        Kind::Desktop
    } else if name.starts_with("colima") {
        Kind::Colima
    } else if cfg!(target_os = "linux") {
        Kind::Linux
    } else if cfg!(windows) {
        Kind::Wsl
    } else {
        Kind::Other
    }
}

impl Room {
    /// Whether it has `need`. Free disk not known counts as enough.
    fn meets(&self, need: &Need) -> bool {
        self.cpus >= need.cpus
            && self.memory >= need.memory
            && self.free.is_none_or(|f| f >= need.disk)
    }

    /// How much room it is.
    pub(super) fn level(&self) -> Level {
        if !self.meets(&FLOOR) {
            Level::Short
        } else if self.meets(&WANTED) {
            Level::Enough
        } else {
            Level::Low
        }
    }

    /// What it has, in a line.
    fn has(&self) -> String {
        let all = if self.all {
            " (all this computer has left)"
        } else {
            ""
        };
        let free = self
            .free
            .map_or_else(String::new, |f| format!(" and {} of free disk{all}", gb(f)));
        let cpus = match self.cpus {
            1 => "1 CPU".to_string(),
            n => format!("{n} CPUs"),
        };
        let who = if self.kind == Kind::Smolvm {
            "The box"
        } else {
            "Docker"
        };
        format!("{who} has {cpus}, {} of memory{free}", gb(self.memory))
    }

    /// For the person: what it has, and when it's short of either level, that level and how to
    /// give Docker more.
    pub(super) fn said(&self) -> String {
        let has = self.has();
        let more = more(self.kind);
        match self.level() {
            Level::Enough => format!("{has}: room for agents' work"),
            Level::Low => format!(
                "{has}. Agents work in that, but building and testing apps wants {}: with less \
                 they're slower, and bigger installs and builds may run out. {more}",
                WANTED.said
            ),
            Level::Short => format!(
                "{has}: too little for an agent to work in, which needs at least {}. {more}",
                FLOOR.said
            ),
        }
    }
}

/// How to give this Docker more.
fn more(kind: Kind) -> &'static str {
    match kind {
        Kind::Linux => {
            "That's this computer's own: its memory, and the free space where Docker keeps its \
             data."
        }
        Kind::Desktop => "To give Docker more: Docker Desktop's Settings, Resources.",
        Kind::Colima => {
            "To give Docker more: colima stop, then colima start --cpus 4 --memory 8 --disk 100 \
             (memory and disk in GB)."
        }
        Kind::Wsl => {
            "To give Docker more: under [wsl2] in .wslconfig in your user folder, memory=8GB and \
             processors=4, then wsl --shutdown. Its disk is your Windows drive's free space."
        }
        Kind::Smolvm => "That's half this Mac's memory, its processors and its free disk.",
        Kind::Other => "To give Docker more: its own settings.",
    }
}

/// Bytes, in GB as Docker's settings count them (GiB), for the person: to a tenth under 2 GB,
/// else whole, and under 0.1 GB in MB.
pub(super) fn gb(n: u64) -> String {
    if n < GIB / 10 {
        return format!("{} MB", n / MIB);
    }
    let tenths = (n * 10 + GIB / 2) / GIB;
    if tenths < 20 {
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} GB", (n + GIB / 2) / GIB)
    }
}

/// As an agent joins: stops when Docker has less room than an agent works in, and, with `warn`
/// (once the box runs, so its free disk is known), says when it has less than agents' work wants.
pub(crate) fn check_room(warn: bool) -> anyhow::Result<()> {
    let Some(room) = room() else {
        return Ok(());
    };
    match room.level() {
        Level::Short => Err(stop!("{}", room.said())),
        Level::Low if warn => {
            ui::say(&room.said());
            Ok(())
        }
        Level::Low | Level::Enough => Ok(()),
    }
}

/// How to give this Docker more, when Docker says what it is.
pub(super) fn how_to_give_more() -> &'static str {
    more(room().map_or(Kind::Other, |r| r.kind))
}
