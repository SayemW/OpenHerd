//! The installer's lines in a shell's startup file: only they go, and only as it wrote them.

use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use super::write;
use crate::paths::with_home;
use crate::uninstall::folder::names_in;
use crate::uninstall::shell::{Startup, What, find, without};

/// What the installer adds.
const ADDED: &str = "\n# openherd\nexport PATH=\"$HOME/.local/bin:$PATH\"\n";
const INSTALLER: &str = include_str!("../../../../../runner/install.sh");

/// The one startup file found in `home`, cleared.
fn cleared(home: &Path) -> Startup {
    let mut found = find(home);
    assert_eq!(found.len(), 1, "{found:?}");
    let startup = found.remove(0);
    startup.clear().unwrap();
    startup
}

#[test]
fn these_are_the_lines_the_installer_writes() {
    let quoted = |line: &str| INSTALLER.contains(&format!("line='{line}'\n"));
    assert!(quoted(ADDED.lines().nth(2).unwrap()));
    assert!(INSTALLER.contains(r"printf '\n# openherd\n%s\n' "));
    with_home(|home| {
        let fish = "contains $HOME/.local/bin $PATH; or set -gx PATH $HOME/.local/bin $PATH";
        assert!(quoted(fish));
        let file = home.join(".config/fish/conf.d/openherd.fish");
        write(&file, &format!("\n# openherd\n{fish}\n"));
        assert_eq!(cleared(home).what, What::File);
        assert!(!file.exists() && file.parent().unwrap().exists());
    });
}

#[test]
fn only_the_two_lines_go_and_every_other_byte_stays() {
    let before = b"# mine \xff\xfe\r\nexport A=1\n".as_slice();
    let after = b"\n\nalias ll='ls -l'\nno end".as_slice();
    let text = [before, ADDED.as_bytes(), after].concat();
    let want = [before, b"\n", after].concat();
    assert_eq!(without(&text), Some(want));
    // As the file's last lines, with and without its last line end.
    assert_eq!(without(ADDED.as_bytes()), Some(b"\n".to_vec()));
    assert_eq!(without(ADDED.trim_end().as_bytes()), Some(b"\n".to_vec()));
}

#[test]
fn lines_someone_changed_stay_and_are_named() {
    for changed in [
        "# openherd\nexport PATH=\"$HOME/.local/bin:$HOME/bin:$PATH\"\n",
        "# openherd\n\nexport PATH=\"$HOME/.local/bin:$PATH\"\n",
        "# openherd\n",
    ] {
        with_home(|home| {
            let rc = home.join(".zshrc");
            write(&rc, changed);
            assert!(matches!(cleared(home).what, What::Leave(_)), "{changed}");
            assert_eq!(std::fs::read_to_string(&rc).unwrap(), changed);
        });
    }
    // Lines that aren't the installer's: another program adds the same PATH.
    for other in [
        "export PATH=\"$HOME/.local/bin:$PATH\"\n",
        "# openherd is nice\nexport PATH=\"$HOME/.local/bin:$PATH\"\n",
        " # openherd\r\n",
    ] {
        with_home(|home| {
            write(&home.join(".bashrc"), other);
            assert_eq!(find(home), [], "{other}");
        });
    }
}

#[test]
fn the_file_keeps_its_permissions_and_a_link_to_it_stays_a_link() {
    with_home(|home| {
        let real = home.join("dotfiles").join("zshrc");
        write(&real, &format!("export A=1\n{ADDED}export B=2\n"));
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        let rc = home.join(".zshrc");
        symlink("dotfiles/zshrc", &rc).unwrap();
        assert_eq!(cleared(home).what, What::Lines);
        assert_eq!(
            std::fs::read_link(&rc).unwrap(),
            Path::new("dotfiles/zshrc")
        );
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "export A=1\n\nexport B=2\n"
        );
        let mode = std::fs::metadata(&real).unwrap().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert_eq!(names_in(&home.join("dotfiles")).unwrap(), ["zshrc"]);
    });
}

#[test]
fn a_file_that_cant_be_written_as_it_is_stays() {
    with_home(|home| {
        let rc = home.join(".zshrc");
        write(&rc, ADDED);
        std::fs::hard_link(&rc, home.join("backup")).unwrap();
        assert!(matches!(cleared(home).what, What::Leave(_)));
        std::fs::remove_file(home.join("backup")).unwrap();
        std::fs::set_permissions(&rc, std::fs::Permissions::from_mode(0o444)).unwrap();
        assert!(matches!(cleared(home).what, What::Leave(_)));
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), ADDED);
    });
}
