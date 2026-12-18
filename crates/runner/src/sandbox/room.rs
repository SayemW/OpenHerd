//! Whether Docker here has room for agents' work: its CPUs, memory and free disk, at two levels.
//! Under [`FLOOR`] an agent can't work at all, so joining stops and says what it needs. Under
//! [`WANTED`], what building and testing apps with a browser wants, agents work but may run short
//! or slow, so joining says so and goes on. Doctor says either, with how to give Docker more.

use crate::fail::stop;
use crate::run::{BOX, sh};
use crate::ui;

/// A gibibyte: Docker counts memory in them, and its settings call them GB.
const GIB: u64 = 1024 * 1024 * 1024;

/// The least an agent works in, measured on Colima: an agent's CLI (250 MB, what Codex holds idle)
/// beside a Vite app's install, build and headless Chromium, then a Next.js app's install and
/// build. With 1.5 GB of memory (the box gets 1 GB) and 1 CPU all of it ran; with 1 GB, the
/// Next.js install was killed for memory. It took 1.3 GB of disk (npm's cache and the app): with
/// 2 GB free it ran, with 1 GB it ran out.
const FLOOR: Need = Need {
    cpus: 1,
    memory: 2,
    disk: 2,
};
/// What building and testing apps with a browser wants: with less, agents work, but slower or
/// short of room for big builds.
const WANTED: Need = Need {
    cpus: 4,
    memory: 8,
    disk: 20,
};

/// An amount of room, in whole GB as Docker's settings count them. Docker reports a little less
/// memory than its settings say, which rounds to it.
struct Need {
    /// CPUs.
    cpus: u32,
    /// Memory, in GB.
    memory: u64,
    /// Free disk, in GB.
    disk: u64,
}

impl Need {
    /// It, for the person.
    fn said(&self) -> String {
        let cpus = if self.cpus > 1 {
            format!("{} CPUs, ", self.cpus)
        } else {
            String::new()
        };
        format!(
            "{cpus}{} GB of memory and {} GB of free disk",
            self.memory, self.disk
        )
    }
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
    /// Another.
    Other,
}

/// What Docker here has, or None when it doesn't say.
pub(super) fn room() -> Option<Room> {
    let info = sh(&[
        "docker",
        "info",
        "--format",
        "{{.NCPU}} {{.MemTotal}} {{.Name}} {{.OperatingSystem}}",
    ]);
    let (cpus, memory, name, os) = parse_info(&info.stdout)?;
    let df = sh(&["docker", "exec", BOX, "df", "-Pk", "/"]);
    Some(Room {
        cpus,
        memory,
        free: df.ok().then(|| parse_df(&df.stdout)).flatten(),
        kind: kind(os, name),
    })
}

/// CPUs, memory, the machine's name and its system's, from `docker info` as `room` asks.
fn parse_info(text: &str) -> Option<(u32, u64, &str, &str)> {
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
            && whole(self.memory) >= need.memory
            && self.free.is_none_or(|f| whole(f) >= need.disk)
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
        let free = self
            .free
            .map_or_else(String::new, |f| format!(" and {} of free disk", gb(f)));
        let cpus = match self.cpus {
            1 => "1 CPU".to_string(),
            n => format!("{n} CPUs"),
        };
        format!("Docker has {cpus}, {} of memory{free}", gb(self.memory))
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
                 they're slower and may run short. {more}",
                WANTED.said()
            ),
            Level::Short => format!(
                "{has}: too little for an agent to work in, which needs at least {}. {more}",
                FLOOR.said()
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
        Kind::Other => "To give Docker more: its own settings.",
    }
}

/// Bytes, in whole GB as Docker's settings count them (GiB).
fn whole(n: u64) -> u64 {
    (n + GIB / 2) / GIB
}

/// Bytes, in whole GB, for the person.
fn gb(n: u64) -> String {
    format!("{} GB", whole(n))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn room(cpus: u32, memory_gib: u64, free_gib: Option<u64>, kind: Kind) -> Room {
        Room {
            cpus,
            memory: memory_gib * GIB,
            free: free_gib.map(|g| g * GIB),
            kind,
        }
    }

    #[test]
    fn docker_says_its_cpus_memory_and_kind_and_df_its_free_disk() {
        assert_eq!(
            parse_info("10 12503138304 docker-desktop Docker Desktop\n"),
            Some((10, 12_503_138_304, "docker-desktop", "Docker Desktop"))
        );
        assert_eq!(
            parse_info("2 3039526912 colima Ubuntu 24.04.4 LTS"),
            Some((2, 3_039_526_912, "colima", "Ubuntu 24.04.4 LTS"))
        );
        assert_eq!(parse_info(""), None);
        let df = "Filesystem     1024-blocks     Used Available Capacity Mounted on\n\
                  overlay          102626232 20263716  77103252      21% /\n";
        assert_eq!(parse_df(df), Some(77_103_252 * 1024));
        assert_eq!(parse_df("df: /: No such file"), None);
        assert_eq!(kind("Docker Desktop", "docker-desktop"), Kind::Desktop);
        assert_eq!(kind("Ubuntu 24.04.4 LTS", "colima"), Kind::Colima);
        assert_eq!(kind("Ubuntu 24.04.4 LTS", "colima-work"), Kind::Colima);
    }

    #[test]
    fn under_the_floor_an_agent_cant_work_and_under_what_apps_want_it_works_short() {
        // Docker Desktop's 8 GB on a 16 GB Mac: it reports 7.75 GiB.
        let desktop = Room {
            memory: 8_319_438_848,
            ..room(8, 0, Some(60), Kind::Desktop)
        };
        assert_eq!(desktop.level(), Level::Enough, "{}", desktop.said());
        assert_eq!(room(4, 8, None, Kind::Linux).level(), Level::Enough);
        for low in [
            room(2, 12, Some(60), Kind::Colima),
            room(8, 4, Some(60), Kind::Colima),
            room(8, 12, Some(10), Kind::Colima),
            room(1, 2, Some(2), Kind::Colima),
        ] {
            assert_eq!(low.level(), Level::Low, "{}", low.said());
            assert!(low.said().contains("colima start"), "{}", low.said());
        }
        // Colima's 2 GB: its Linux reports 1.9 GiB.
        let two = Room {
            memory: 2_040_000_000,
            ..room(1, 0, Some(30), Kind::Colima)
        };
        assert_eq!(two.level(), Level::Low, "{}", two.said());
        for short in [
            room(4, 1, Some(60), Kind::Desktop),
            room(4, 8, Some(1), Kind::Desktop),
            Room {
                memory: 3 * GIB / 2 - 1,
                ..room(4, 0, None, Kind::Desktop)
            },
        ] {
            assert_eq!(short.level(), Level::Short, "{}", short.said());
            assert!(short.said().contains("Resources"), "{}", short.said());
        }
        // What's said agrees with what's compared: 1.5 GiB is said as 2 GB, and is enough.
        assert_eq!(
            Room {
                memory: 3 * GIB / 2,
                ..room(1, 0, None, Kind::Desktop)
            }
            .level(),
            Level::Low
        );
    }

    #[test]
    fn it_says_what_docker_has_and_how_to_give_it_more() {
        let wsl = room(2, 4, Some(93), Kind::Wsl).said();
        assert!(wsl.contains(".wslconfig"), "{wsl}");
        assert!(wsl.contains("2 CPUs, 4 GB of memory and 93 GB"), "{wsl}");
        let one = room(1, 1, Some(84), Kind::Colima).said();
        assert!(one.starts_with("Docker has 1 CPU, 1 GB"), "{one}");
        assert!(
            FLOOR.said().starts_with("2 GB of memory"),
            "{}",
            FLOOR.said()
        );
        assert!(
            WANTED.said().starts_with("4 CPUs, 8 GB"),
            "{}",
            WANTED.said()
        );
    }
}
