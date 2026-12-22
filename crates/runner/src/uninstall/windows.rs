//! Windows' own settings, through PowerShell, which every Windows has.
//!
//! The user's own PATH, which the installer adds OpenHerd's programs' folder to.
//! Windows keeps it in the registry. It's changed there as it's written: other entries keep their variables (`%USERPROFILE%`), and the value its kind.

use std::path::Path;

use super::again;
use crate::fail::stop;
use crate::run::{Out, last_chars, sh};

/// What the PATH's scripts start with: the PATH as it's written, and without the folder.
const READ: &str = "$ErrorActionPreference = 'Stop'
$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
$path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$rest = @($path -split ';' | Where-Object { $_.TrimEnd('\\') -ne $dir }) -join ';'
";

/// Writes the PATH without the folder. Removing a variable that isn't there tells the programs
/// that run that the settings changed, as Windows itself does.
const WRITE: &str = "if ($rest -cne $path) {
    $key.SetValue('Path', $rest, $key.GetValueKind('Path'))
    [Environment]::SetEnvironmentVariable('OPENHERD_REMOVED', $null, 'User')
}";

/// Whether the user's PATH has `dir`.
pub(super) fn on_path(dir: &Path) -> bool {
    let out = powershell(dir, &format!("{READ}if ($rest -cne $path) {{ 'yes' }}"));
    out.stdout.trim() == "yes"
}

/// Takes `dir` off the user's PATH.
pub(super) fn take_off_path(dir: &Path) -> anyhow::Result<()> {
    let out = powershell(dir, &format!("{READ}{WRITE}"));
    if out.ok() {
        return Ok(());
    }
    Err(stop!(
        "Couldn't take {} off your PATH. {}\n{}",
        dir.display(),
        again(),
        last_chars(&out.stderr, 300)
    ))
}

/// Runs `script` with `dir` as `$dir`.
pub(super) fn powershell(dir: &Path, script: &str) -> Out {
    let dir = dir.display().to_string().replace('\'', "''");
    let script = format!("$dir = '{dir}'\n{script}");
    let args = ["powershell", "-NoProfile", "-NonInteractive", "-Command"];
    sh(&[&args[..], &[&script]].concat())
}
