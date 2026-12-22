//! OpenHerd's own Docker on Windows, a Linux in WSL: it goes whole, also when its Docker doesn't
//! run, and only if WSL has it in OpenHerd's folder. The stand-in plays Windows on any computer.

use std::path::Path;

use super::{Docker, Shared, container, fake, install, openherds, write};
use crate::fail::said;
use crate::paths::with_home;
use crate::run::with_fake;
use crate::uninstall::folder::names_in;
use crate::uninstall::{How, run};

/// A home with OpenHerd in it, and its Linux's disk.
fn installed<T>(f: impl FnOnce(&Path) -> T) -> T {
    with_home(|home| {
        let base = home.join(".openherd");
        install(&base);
        write(&base.join("wsl").join("ext4.vhdx"), "disk");
        write(&home.join("thesis.txt"), "mine");
        f(home)
    })
}

/// Runs it, with a yes from the person: what it was asked.
fn uninstall(docker: &Shared) -> anyhow::Result<Vec<String>> {
    let mut asked = Vec::new();
    with_fake(fake(docker), || {
        run(How::default(), &mut |question| {
            asked.push(question.to_string());
            Some(true)
        })
    })
    .map(|()| asked)
}

/// The commands to WSL that were run.
fn to_wsl(docker: &Shared) -> Vec<String> {
    let ran = &docker.borrow().ran;
    ran.iter()
        .filter(|args| args[0] == "wsl.exe")
        .map(|args| args[1..].join(" "))
        .collect()
}

#[test]
fn it_goes_whole_in_one_question_also_when_its_docker_doesnt_run() {
    for down in [false, true] {
        installed(|home| {
            let docker = Docker::new(openherds());
            docker.borrow_mut().down = down;
            docker.borrow_mut().wsl = "here".into();
            let asked = uninstall(&docker).unwrap();
            assert_eq!(asked.len(), 1, "{asked:?}");
            assert_eq!(to_wsl(&docker), ["--unregister OpenHerd"]);
            assert_eq!(names_in(home).unwrap(), ["thesis.txt"]);
            let removed_one_by_one = docker
                .borrow()
                .ran
                .iter()
                .any(|args| args[0] == "docker" && args.iter().any(|a| a == "rm"));
            assert!(!removed_one_by_one, "what's in it goes with it");
        });
    }
}

#[test]
fn another_linux_of_its_name_stays() {
    with_home(|home| {
        install(&home.join(".openherd"));
        let docker = Docker::new(openherds());
        docker.borrow_mut().wsl = r"D:\mine\OpenHerd".into();
        uninstall(&docker).unwrap();
        assert!(to_wsl(&docker).is_empty());
        assert!(docker.borrow().has().is_empty(), "the box still goes");
    });
}

#[test]
fn its_files_stay_when_wsl_cant_remove_it() {
    installed(|home| {
        let docker = Docker::new(openherds());
        docker.borrow_mut().wsl = "here".into();
        docker.borrow_mut().stuck.push("OpenHerd".into());
        let e = said(&uninstall(&docker).unwrap_err());
        assert!(e.contains("openherd uninstall"), "it says what next: {e}");
        let base = home.join(".openherd");
        assert_eq!(names_in(&base).unwrap(), ["runner", "state", "wsl"]);
        // Once WSL can, it goes on from there.
        docker.borrow_mut().stuck.clear();
        uninstall(&docker).unwrap();
        assert!(!base.exists());
    });
}

#[test]
fn nothing_goes_when_windows_cant_say_whose_it_is() {
    installed(|home| {
        let docker = Docker::new(openherds());
        docker.borrow_mut().wsl = "unknown".into();
        let e = said(&uninstall(&docker).unwrap_err());
        assert!(e.starts_with("Nothing was removed: "), "{e}");
        let base = home.join(".openherd");
        assert!(base.join("wsl").join("ext4.vhdx").exists() && to_wsl(&docker).is_empty());
    });
}

#[test]
fn other_programs_containers_in_it_are_named_first() {
    installed(|_| {
        let mut things = openherds();
        things.push(container("web", "id-nginx", &[], &[]));
        let docker = Docker::new(things);
        docker.borrow_mut().wsl = "here".into();
        let linux = with_fake(fake(&docker), crate::uninstall::wsl::find).unwrap();
        let mut report = crate::uninstall::Report::default();
        linux.tell(&mut report);
        assert!(report.goes[0].contains("(web)"), "{:?}", report.goes);
    });
}
