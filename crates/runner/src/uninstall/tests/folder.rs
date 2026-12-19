//! OpenHerd's folder is only removed when it's clearly OpenHerd's, and only OpenHerd's parts.

use std::path::Path;

use super::{install, write};
use crate::fail::said;
use crate::paths::with_home;
use crate::uninstall::Report;
use crate::uninstall::folder::{Folder, find, find_at, names_in};

/// Why a folder is refused.
fn refused(home: &Path, base: &Path) -> String {
    let e = said(&find_at(home, base).unwrap_err());
    assert!(e.starts_with("Nothing was removed: "), "{e}");
    e
}

/// Removes everything of OpenHerd's in its folder.
fn remove(folder: &Folder) {
    folder.remove("state").unwrap();
    folder.remove("docker").unwrap();
    folder.remove_programs().unwrap();
}

#[test]
fn the_home_folder_and_whats_around_it_are_never_openherds() {
    with_home(|home| {
        // Even one that holds an OpenHerd.
        install(home);
        let why = "your home folder is it, or is in it";
        assert!(refused(home, home).contains(why));
        assert!(refused(home, &home.join(".")).contains(why));
        assert!(refused(home, home.parent().unwrap()).contains(why));
        assert!(refused(home, home.ancestors().last().unwrap()).contains(why));
        #[cfg(unix)]
        {
            let link = home.join("link");
            std::os::unix::fs::symlink(home, &link).unwrap();
            assert!(refused(home, &link).contains(why));
        }
    });
}

#[test]
fn another_folder_has_to_show_its_openherds() {
    with_home(|home| {
        let base = home.join("dev");
        write(&base.join("state").join("my-notes"), "mine");
        assert!(refused(home, &base).contains("OpenHerd's installer put no openherd in it"));
        install(&base);
        assert!(find_at(home, &base).unwrap().is_some());
        write(&base.join("thesis.txt"), "mine");
        assert!(refused(home, &base).contains("it holds other things too: thesis.txt"));
        assert!(find_at(home, &home.join("gone")).unwrap().is_none());
    });
}

#[test]
fn its_folder_goes_with_all_of_openherds_in_it() {
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        write(&home.join("other.txt"), "mine");
        let folder = find().unwrap().unwrap();
        let mut report = Report::default();
        folder.tell(false, &mut report);
        assert!(report.goes[0].starts_with('~') && report.stays.is_empty());
        remove(&folder);
        assert_eq!(names_in(home).unwrap(), ["other.txt"]);
        assert!(find().unwrap().is_none(), "and it's fine that it's gone");
        remove(&folder);
    });
}

#[test]
fn what_isnt_openherds_in_its_folder_stays_and_is_named() {
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        write(&base.join("notes.txt"), "mine");
        let folder = find().unwrap().unwrap();
        let mut report = Report::default();
        folder.tell(false, &mut report);
        assert!(report.goes[0].starts_with("OpenHerd's files in ~"));
        assert!(report.stays[0].contains("notes.txt"));
        remove(&folder);
        assert_eq!(names_in(&base).unwrap(), ["notes.txt"]);
    });
}

#[cfg(unix)]
#[test]
fn no_link_out_of_it_is_followed() {
    use std::os::unix::fs::symlink;
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        let mine = home.join("mine");
        write(&mine.join("file"), "mine");
        symlink(&mine, base.join("state").join("link")).unwrap();
        symlink(&mine, base.join("docker")).unwrap();
        let folder = find().unwrap().unwrap();
        folder.empty("docker").unwrap();
        remove(&folder);
        assert!(mine.join("file").exists());
        assert_eq!(names_in(&base).unwrap(), ["docker"], "a part elsewhere");
    });
}

#[test]
fn a_part_can_be_emptied_and_kept() {
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        write(&base.join("state").join("policy.json"), "{}");
        find().unwrap().unwrap().empty("state").unwrap();
        assert!(names_in(&base.join("state")).unwrap().is_empty());
    });
}
