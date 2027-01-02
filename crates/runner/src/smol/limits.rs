//! What the machines get of this Mac. It's a cap, never a reservation: a machine takes the memory
//! it uses, and gives it back.

use crate::run::sh;
use crate::sandbox::Size;

/// A gibibyte, in MiB.
const GIB: u64 = 1024;

/// The box's share: every processor, and half this Mac's memory at most, as Docker Desktop takes.
pub(crate) fn size() -> Size {
    let (cpus, memory_mib) = mac();
    Size {
        cpus,
        memory_mib: (memory_mib / 2).max(2 * GIB),
    }
}

/// The builder's: it works while the box does, so less of the memory.
pub(super) fn builder() -> Size {
    let (cpus, memory_mib) = mac();
    Size {
        cpus,
        memory_mib: (memory_mib / 4).clamp(2 * GIB, 6 * GIB),
    }
}

/// This Mac's processors, and its memory in MiB.
fn mac() -> (u32, u64) {
    parse(&sh(&["sysctl", "-n", "hw.ncpu", "hw.memsize"]).stdout).unwrap_or((4, 8 * GIB))
}

/// Both, as `sysctl` says them: each on its line, the memory in bytes.
fn parse(said: &str) -> Option<(u32, u64)> {
    let mut lines = said.lines();
    let cpus = lines.next()?.trim().parse().ok()?;
    let bytes: u64 = lines.next()?.trim().parse().ok()?;
    Some((cpus, bytes / (1024 * 1024)))
}
