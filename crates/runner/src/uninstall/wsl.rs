//! OpenHerd's own Docker on Windows: a small Linux of its own in WSL (`engine`), which its
//! installer makes in OpenHerd's folder. Nothing but OpenHerd uses it, so it goes whole, with the
//! box and the agents' folders in it, whether or not its Docker runs. WSL knows a Linux by its
//! name only, so it's taken only if WSL also has it in OpenHerd's folder.

use super::{Report, again, and, base, docker, windows};
use crate::engine::{DISTRO, folder, ours};
use crate::fail::stop;
use crate::run::{last_chars, sh};
use crate::ui;

/// Says where WSL has this user's Linux of OpenHerd's name: `here`, in `$dir`, or else its
/// folder. It's in the registry, where `wsl.exe` keeps it too, but doesn't show it.
const WHERE: &str = "$ErrorActionPreference = 'Stop'
$all = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Lxss'
if (Test-Path $all) {
    Get-ChildItem $all | Where-Object { $_.GetValue('DistributionName') -eq $name } | ForEach-Object {
        $at = ([string]$_.GetValue('BasePath')) -replace '^\\\\\\\\\\?\\\\', ''
        if ($at.TrimEnd('\\') -eq $dir.TrimEnd('\\')) { 'here' } else { $at }
    }
}";

/// What was found of it.
#[derive(Debug, Default)]
pub(super) struct Linux {
    /// Whether WSL has it, in OpenHerd's folder.
    registered: bool,
    /// Whether its disk is in OpenHerd's folder.
    disk: bool,
    /// The folder of another Linux with its name.
    elsewhere: Option<String>,
    /// The containers in it that aren't OpenHerd's, if its Docker runs.
    others: Vec<String>,
}

/// Looks for it. Stops if its disk is here and Windows can't say whether WSL has it.
pub(super) fn find() -> anyhow::Result<Linux> {
    if !cfg!(any(windows, test)) {
        return Ok(Linux::default());
    }
    let disk = ours();
    let script = format!("$name = '{DISTRO}'\n{WHERE}");
    let out = windows::powershell(&folder(), &script);
    if disk && !out.ok() {
        return Err(stop!(
            "Nothing was removed: Windows couldn't say where WSL has OpenHerd's Linux. {}\n{}",
            again(),
            last_chars(&out.stderr, 300)
        ));
    }
    let at = out.stdout.trim();
    Ok(Linux {
        registered: at == "here",
        disk,
        elsewhere: (!["", "here"].contains(&at)).then(|| at.to_string()),
        others: if disk {
            docker::others(&["docker"])
        } else {
            Vec::new()
        },
    })
}

impl Linux {
    /// Whether there's any of it to remove.
    pub(super) fn there(&self) -> bool {
        self.registered || self.disk
    }

    /// What goes with it, and a Linux of its name that stays.
    pub(super) fn tell(&self, report: &mut Report) {
        if self.there() {
            let too = if self.others.is_empty() {
                String::new()
            } else {
                format!(", and other programs' containers ({})", and(&self.others))
            };
            report.goes(format!(
                "OpenHerd's own Docker, the Linux {DISTRO} in WSL, with everything in it: every \
                 agent's folder and conversations, with any work that isn't pushed{too}"
            ));
        }
        if let Some(at) = &self.elsewhere {
            report.stays(format!(
                "the Linux {DISTRO} in WSL, as it's in {at}, not in {}",
                base().display()
            ));
        }
    }

    /// Takes it out of WSL, which stops it and deletes its disk. What's left of its folder goes
    /// with OpenHerd's.
    pub(super) fn remove(&self, report: &mut Report) -> anyhow::Result<()> {
        if self.registered {
            let step = ui::step("Removing OpenHerd's Docker from WSL");
            let out = sh(&["wsl.exe", "--unregister", DISTRO]);
            if !out.ok() {
                return Err(stop!(
                    "WSL couldn't remove OpenHerd's Linux. OpenHerd's own files are still here. \
                     {}\n{}",
                    again(),
                    last_chars(&format!("{}{}", out.stdout, out.stderr), 300)
                ));
            }
            step.done_as("OpenHerd's Docker is gone from WSL");
        }
        self.tell(report);
        Ok(())
    }
}
