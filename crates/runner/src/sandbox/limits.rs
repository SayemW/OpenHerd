//! What the box may do and use: root's capabilities in it, and its share of this computer: every
//! CPU Docker has, and Docker's memory but the gate's and a little for Docker itself. The share is
//! a cap, not a reservation: what the box doesn't use stays free for the rest of the computer.

use crate::run::{BOX, sh, sh_checked};

/// What root in the box may do: of Docker's own defaults, what `sudo` and installing software
/// need. `apt-get` fails without the first five (`sudo` needs `SETUID` and `SETGID`); without
/// `FSETID` it installs programs without their setgid bit, without `KILL` root can't stop a
/// service it installed under the service's own user, and without `AUDIT_WRITE` every `sudo` says
/// it couldn't log. Not the rest of Docker's: `NET_RAW`, `MKNOD`, `SYS_CHROOT`, `SETFCAP`,
/// `SETPCAP`, and `NET_BIND_SERVICE` (Docker lets anyone in a container use ports under 1024).
/// Never the network's (`NET_ADMIN`), mounting (`SYS_ADMIN`), tracing (`SYS_PTRACE`) or the
/// kernel's (`SYS_MODULE`).
pub(super) const CAPS: [&str; 8] = [
    "CHOWN",
    "DAC_OVERRIDE",
    "FOWNER",
    "SETUID",
    "SETGID",
    "FSETID",
    "KILL",
    "AUDIT_WRITE",
];

/// The gate's memory, as Docker takes it: the box leaves it that much.
pub(super) const GATE_MEMORY: &str = "1g";
/// The gate's memory in MiB.
const GATE_MIB: u64 = 1024;
/// What the box leaves Docker's own programs, in MiB.
const HEADROOM_MIB: u64 = 512;
/// The least memory the box gets, in MiB.
const LEAST_MIB: u64 = 1024;
/// The most processes the box runs at once.
const PIDS: u32 = 4096;
/// The box's share when Docker doesn't say what it has.
const UNKNOWN: Size = Size {
    cpus: 2,
    memory_mib: 4096,
};

/// The box's share of this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Size {
    /// CPUs.
    pub(crate) cpus: u32,
    /// Memory, in MiB.
    pub(crate) memory_mib: u64,
}

impl Size {
    /// The box's share of a Docker with `cpus` CPUs and `memory` bytes of memory.
    pub(crate) fn of(cpus: u32, memory: u64) -> Self {
        let total = memory / (1024 * 1024);
        Self {
            cpus: cpus.max(1),
            memory_mib: total.saturating_sub(GATE_MIB + HEADROOM_MIB).max(LEAST_MIB),
        }
    }

    /// Docker's flags for it: CPUs, memory (with as much swap again, Docker's own default), and
    /// processes.
    pub(crate) fn flags(self) -> Vec<String> {
        vec![
            "--cpus".into(),
            self.cpus.to_string(),
            "--memory".into(),
            format!("{}m", self.memory_mib),
            "--memory-swap".into(),
            format!("{}m", self.memory_mib * 2),
            "--pids-limit".into(),
            PIDS.to_string(),
        ]
    }
}

/// The box's share of what Docker here has (`docker info`), or 2 CPUs and 4 GiB when it doesn't
/// say.
pub(crate) fn size() -> Size {
    let out = sh(&["docker", "info", "--format", "{{.NCPU}} {{.MemTotal}}"]);
    parse(&out.stdout).unwrap_or(UNKNOWN)
}

/// The share from `docker info`'s CPUs and memory, as `size` asks for them.
fn parse(text: &str) -> Option<Size> {
    let mut words = text.split_whitespace();
    let cpus = words.next()?.parse().ok()?;
    let memory = words.next()?.parse().ok()?;
    Some(Size::of(cpus, memory))
}

/// Gives the running box its share: Docker changes a running container's limits in place, so
/// nothing in it restarts.
pub(super) fn resize(size: Size) -> anyhow::Result<()> {
    let mut args = vec!["docker".to_string(), "update".into()];
    args.extend(size.flags());
    args.push(BOX.into());
    sh_checked(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn the_box_gets_every_cpu_and_the_memory_but_the_gates_and_some_headroom() {
        assert_eq!(
            parse("10 8319438848\n"),
            Some(Size {
                cpus: 10,
                memory_mib: 7934 - 1024 - 512
            })
        );
        assert_eq!(Size::of(64, 256 * GIB).memory_mib, 256 * 1024 - 1536);
        assert_eq!(
            Size::of(0, 2 * GIB),
            Size {
                cpus: 1,
                memory_mib: 1024
            },
            "the least"
        );
        assert_eq!(parse(""), None);
        assert_eq!(parse("ten"), None);
    }

    #[test]
    fn the_flags_cap_cpus_memory_swap_and_processes() {
        let flags = Size {
            cpus: 10,
            memory_mib: 6398,
        }
        .flags();
        assert_eq!(
            flags,
            [
                "--cpus",
                "10",
                "--memory",
                "6398m",
                "--memory-swap",
                "12796m",
                "--pids-limit",
                "4096"
            ]
        );
    }
}
