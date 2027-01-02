//! OpenHerd's files on this computer: its folder, the link to `openherd` in `~/.local/bin`, and
//! what puts it on the PATH (two lines in a shell's startup file, or Windows's own setting).

use super::folder::{self, Folder, names_in};
use super::shell::{self, Startup, What};
use super::{Report, and, bin, colima, home, links, shown, windows};

/// The most of other programs' names shown.
const NAMED: usize = 3;

/// OpenHerd's files, as they were found.
#[derive(Debug)]
pub(super) struct Files {
    /// OpenHerd's folder, if it's there.
    pub(super) folder: Option<Folder>,
    /// Whether `~/.local/bin/openherd` is there, and if so, whether it's the installer's link.
    link: Option<bool>,
    /// What else is in `~/.local/bin`: the installer's links to Colima's programs, and the rest.
    beside: (Vec<String>, Vec<String>),
    /// The shells' startup files with the installer's lines.
    startups: Vec<Startup>,
    /// Whether Windows's PATH for this user has OpenHerd's folder.
    on_path: bool,
}

impl Files {
    /// Looks for OpenHerd's files. Stops if its folder may not be its own.
    pub(super) fn find() -> anyhow::Result<Self> {
        let folder = folder::find()?;
        let part = |name: &str| {
            let base = super::base();
            folder
                .as_ref()
                .map_or_else(|| base.join(name), |f| f.at(name))
        };
        let (program, docker) = (part("runner").join("openherd"), part("docker"));
        let at = bin().join("openherd");
        let there = at.is_symlink() || at.exists();
        let beside = names_in(&bin())
            .unwrap_or_default()
            .into_iter()
            .filter(|name| name != "openherd")
            .partition(|name| colima::linked(&bin().join(name), name, &docker));
        Ok(Self {
            link: there.then(|| links::to(&at, &program)),
            beside,
            startups: if cfg!(windows) {
                Vec::new()
            } else {
                shell::find(&home())
            },
            on_path: cfg!(windows) && windows::on_path(&super::base().join("runner")),
            folder,
        })
    }

    /// Whether there's nothing of OpenHerd's to remove.
    pub(super) fn none(&self) -> bool {
        let goes = |s: &Startup| !matches!(s.what, What::Leave(_));
        let lines_go = self.need_path(false).is_empty() && self.startups.iter().any(goes);
        self.folder.is_none() && self.link != Some(true) && !self.on_path && !lines_go
    }

    /// The other programs in `~/.local/bin`, which need it on the PATH.
    fn need_path(&self, keeps_colima: bool) -> Vec<&str> {
        let (colimas, rest) = &self.beside;
        let colimas = colimas.iter().filter(|_| keeps_colima);
        let mine = self.link == Some(false);
        rest.iter()
            .chain(colimas)
            .map(String::as_str)
            .chain(mine.then_some("openherd"))
            .collect()
    }

    /// What goes and what stays, with Colima kept or not.
    pub(super) fn tell(&self, keeps_colima: bool, report: &mut Report) {
        if let Some(folder) = &self.folder {
            folder.tell(keeps_colima, report);
        }
        let link = shown(&bin().join("openherd"));
        match self.link {
            Some(true) => report.goes(link),
            Some(false) => {
                report.stays(format!(
                    "{link}, as it isn't the link OpenHerd's installer made"
                ));
            }
            None => {}
        }
        let need = self.need_path(keeps_colima);
        for startup in &self.startups {
            let file = shown(&startup.file);
            match &startup.what {
                What::Leave(why) => {
                    report.stays(format!("the installer's lines in {file}, as {why}"));
                }
                _ if !need.is_empty() => report.stays(format!(
                    "the installer's lines in {file}, which put ~/.local/bin on your PATH: {} \
                     there too",
                    others(&need)
                )),
                What::Lines => report.goes(format!("the installer's two lines in {file}")),
                What::File => report.goes(file),
            }
        }
        if self.on_path {
            report.goes("OpenHerd's folder on your PATH".into());
        }
    }

    /// Removes them, the programs last: until then, `openherd uninstall` can be run again.
    pub(super) fn remove(&mut self, keeps_colima: bool, report: &mut Report) -> anyhow::Result<()> {
        if let Some(folder) = &self.folder {
            folder.remove("smolvm")?;
            if keeps_colima {
                folder.empty("state")?;
            } else {
                folder.remove("state")?;
                // What's left of the Docker the installer set up, which itself has gone: a
                // download that broke off, or the folder WSL had a Linux in.
                folder.remove("docker")?;
                folder.remove("wsl")?;
            }
        }
        if self.need_path(keeps_colima).is_empty() {
            for startup in &mut self.startups {
                if let Err(e) = startup.clear() {
                    startup.what = What::Leave(format!("it couldn't be written ({e})"));
                }
            }
        }
        if self.link == Some(true) {
            links::remove(&bin().join("openherd"))?;
        }
        if self.on_path {
            windows::take_off_path(&super::base().join("runner"))?;
        }
        if let Some(folder) = &self.folder {
            folder.remove_programs()?;
        }
        self.tell(keeps_colima, report);
        Ok(())
    }
}

/// Programs' names, the first few: "a and b are", "a, b, c and 4 more are".
fn others(names: &[&str]) -> String {
    let more = names.len().saturating_sub(NAMED);
    let rest = format!("{more} more");
    let mut shown: Vec<&str> = names.iter().copied().take(NAMED).collect();
    if more > 0 {
        shown.push(&rest);
    }
    let are = if names.len() == 1 { "is" } else { "are" };
    format!("{} {are}", and(&shown))
}
