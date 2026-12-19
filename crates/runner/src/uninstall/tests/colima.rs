//! The Docker that OpenHerd's installer set up on a Mac: only the person's own yes removes it.

use std::path::Path;

use serde_json::json;

use super::{Docker, Shared, container, fake, install, openherds, write};
use crate::paths::with_home;
use crate::run::with_fake;
use crate::uninstall::colima::{Colima, find};
use crate::uninstall::folder;

/// Colima's programs as the installer leaves them, and its note if it made the machine.
fn set_up(base: &Path, made: bool) {
    for program in ["colima", "lima", "limactl", "docker", "docker-buildx"] {
        write(&base.join("docker").join("bin").join(program), "program");
    }
    if made {
        write(&base.join("docker").join("made-by-openherd"), "");
    }
}

/// A Docker whose Colima has these machines.
fn with_machines(names: &[&str]) -> Shared {
    let docker = Docker::new(openherds());
    docker.borrow_mut().machines = names
        .iter()
        .map(|n| json!({"name": n, "status": "Running"}).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    docker
}

/// The Colima found in this home.
fn found(docker: &Shared) -> Colima {
    with_fake(fake(docker), || find(folder::find().unwrap().as_ref()))
}

#[test]
fn the_installer_leaves_its_note_and_its_links() {
    let installer = include_str!("../../../../../runner/install.sh");
    for line in [
        r#">"$MAC_DOCKER/made-by-openherd""#,
        r#"for p in colima lima limactl docker; do ln -sf "$MAC_DOCKER/bin/$p" "$BIN/$p"; done"#,
        r#"ln -sf "$MAC_DOCKER/bin/docker-buildx" "$plugins/docker-buildx""#,
    ] {
        assert!(installer.contains(line), "{line}");
    }
}

#[test]
fn only_a_colima_the_installer_made_is_openherds() {
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        let docker = with_machines(&["default"]);
        assert!(matches!(found(&docker), Colima::None));
        set_up(&base, false);
        assert!(matches!(found(&docker), Colima::Unsure(_)));
        set_up(&base, true);
        docker
            .borrow_mut()
            .things
            .push(container("shop-db", "id-postgres", &[], &[]));
        let question = found(&docker).question().unwrap();
        assert!(question.contains("(shop-db)"), "{question}");
        let docker = with_machines(&["default", "work"]);
        let colima = found(&docker);
        assert!(matches!(colima, Colima::Unsure(_)) && colima.question().is_none());
    });
}

#[cfg(unix)]
#[test]
fn it_goes_with_the_installers_links_and_no_others() {
    use super::super::Report;
    use std::os::unix::fs::symlink;
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        set_up(&base, true);
        let bin = home.join(".local").join("bin");
        let plugins = home.join(".docker").join("cli-plugins");
        for dir in [&bin, &plugins] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let ours = base.join("docker").join("bin");
        symlink(ours.join("colima"), bin.join("colima")).unwrap();
        symlink(ours.join("docker"), bin.join("docker")).unwrap();
        // The person's own: another Lima, and Docker Desktop's builder.
        write(&bin.join("limactl"), "mine");
        symlink("/opt/homebrew/bin/lima", bin.join("lima")).unwrap();
        let desktop = "/Applications/Docker.app/Contents/Resources/cli-plugins/docker-buildx";
        symlink(desktop, plugins.join("docker-buildx")).unwrap();

        let docker = with_machines(&["default"]);
        let colima = found(&docker);
        let folder = folder::find().unwrap().unwrap();
        let mut report = Report::default();
        with_fake(fake(&docker), || colima.remove(&folder, &mut report)).unwrap();
        let left = |dir| folder::names_in(dir).unwrap();
        assert_eq!(left(&bin), ["lima", "limactl"]);
        assert_eq!(left(&plugins), ["docker-buildx"]);
        assert_eq!(left(&base), ["runner", "state"]);
        let ran = docker.borrow().ran.clone();
        let deleted: Vec<_> = ran
            .iter()
            .filter(|a| a.contains(&"delete".into()))
            .collect();
        assert_eq!(deleted.len(), 1);
        assert_eq!(
            deleted[0][3..],
            ["delete", "--profile", "default", "--data", "--force"].map(String::from)
        );
        let pruned = ran
            .iter()
            .any(|a| a.ends_with(&["prune".into(), "--force".into()]));
        assert!(pruned, "and what it downloaded");

        // The installer's own builder is a link into OpenHerd's folder, and goes.
        std::fs::remove_file(plugins.join("docker-buildx")).unwrap();
        set_up(&base, true);
        symlink(ours.join("docker-buildx"), plugins.join("docker-buildx")).unwrap();
        let colima = found(&docker);
        with_fake(fake(&docker), || colima.remove(&folder, &mut report)).unwrap();
        assert!(left(&plugins).is_empty());
        let again = docker
            .borrow()
            .ran
            .iter()
            .filter(|a| a.contains(&"delete".into()))
            .count();
        assert_eq!(again, 1, "its machine is gone already");
    });
}
