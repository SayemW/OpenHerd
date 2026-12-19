//! The lines OpenHerd's installer adds to a shell's startup file for `~/.local/bin` to be on the
//! PATH. Only those two lines go, exactly as the installer writes them; every other byte of the
//! file stays, and so do its permissions and a link to it. Lines someone changed stay too.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The installer's first line.
const MARK: &str = "# openherd";
/// Its second, in every shell but fish.
const LINE: &str = r#"export PATH="$HOME/.local/bin:$PATH""#;
/// Its second in fish.
const FISH_LINE: &str = "contains $HOME/.local/bin $PATH; or set -gx PATH $HOME/.local/bin $PATH";
/// The startup files it may add them to, in the person's home folder.
const FILES: [&str; 4] = [".zshrc", ".bash_profile", ".bashrc", ".profile"];
/// The file of its own it makes for fish.
const FISH: &str = ".config/fish/conf.d/openherd.fish";

/// What to do about a startup file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum What {
    /// Take the installer's two lines out of it.
    Lines,
    /// Remove it: the installer made it, and it holds nothing else.
    File,
    /// Leave it: why.
    Leave(String),
}

/// A startup file with the installer's lines in it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Startup {
    /// The file.
    pub(super) file: PathBuf,
    /// What to do about it.
    pub(super) what: What,
}

/// The startup files in `home` that have the installer's lines, or what's left of them.
pub(super) fn find(home: &Path) -> Vec<Startup> {
    let mut found = Vec::new();
    for name in FILES {
        let file = home.join(name);
        let Ok(text) = std::fs::read(&file) else {
            continue;
        };
        let what = match without(&text) {
            Some(_) => lone(&file).map_or(What::Lines, leave),
            None if has_mark(&text) => leave("they were changed"),
            None => continue,
        };
        found.push(Startup { file, what });
    }
    let fish = home.join(FISH);
    if let Ok(text) = std::fs::read(&fish) {
        let as_made = text == format!("\n{MARK}\n{FISH_LINE}\n").as_bytes();
        let what = if as_made && !fish.is_symlink() {
            What::File
        } else {
            leave("they were changed")
        };
        found.push(Startup { file: fish, what });
    }
    found
}

fn leave(why: &str) -> What {
    What::Leave(why.to_string())
}

/// Why a file can't be written with everything else about it kept; None if it can.
fn lone(file: &Path) -> Option<&'static str> {
    let about = std::fs::metadata(file).ok()?;
    if about.permissions().readonly() {
        return Some("the file is read-only");
    }
    // Written as a new file that takes its place, which only one of its names would get.
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&about) > 1 {
        return Some("the file has another name too (a hard link)");
    }
    None
}

/// `text` without the installer's two lines, or None if they're not in it exactly as it writes
/// them.
pub(super) fn without(text: &[u8]) -> Option<Vec<u8>> {
    let lines: Vec<&[u8]> = text.split_inclusive(|b| *b == b'\n').collect();
    let at = lines
        .windows(2)
        .position(|two| bare(two[0]) == MARK.as_bytes() && bare(two[1]) == LINE.as_bytes())?;
    Some([lines[..at].concat(), lines[at + 2..].concat()].concat())
}

/// Whether the installer's first line is in `text`.
fn has_mark(text: &[u8]) -> bool {
    text.split(|b| *b == b'\n').any(|l| l == MARK.as_bytes())
}

/// A line without its end.
fn bare(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
}

impl Startup {
    /// Takes the installer's lines out of it.
    pub(super) fn clear(&self) -> std::io::Result<()> {
        match self.what {
            What::Lines => {
                let text = std::fs::read(&self.file)?;
                without(&text).map_or(Ok(()), |rest| rewrite(&self.file, &rest))
            }
            What::File => std::fs::remove_file(&self.file),
            What::Leave(_) => Ok(()),
        }
    }
}

/// Writes `text` to `file` whole: to a copy beside it, which has its permissions and then takes
/// its place, so it's never empty or cut short. A link to the file stays a link.
fn rewrite(file: &Path, text: &[u8]) -> std::io::Result<()> {
    let real = file.canonicalize()?;
    let mut name = real.as_os_str().to_owned();
    name.push(format!(".openherd-{}", uuid::Uuid::new_v4()));
    let copy = PathBuf::from(name);
    let done = write_copy(&real, &copy, text).and_then(|()| std::fs::rename(&copy, &real));
    if done.is_err() {
        let _ = std::fs::remove_file(&copy);
    }
    done
}

/// Makes `copy` as `real` is, but with `text` in it, on the disk by the time this is done.
fn write_copy(real: &Path, copy: &Path, text: &[u8]) -> std::io::Result<()> {
    std::fs::copy(real, copy)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(copy)?;
    file.write_all(text)?;
    file.sync_all()
}
