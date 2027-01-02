//! The whole command: what it shows and asks, and that nothing goes before every agent has left.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;

use super::{Docker, Shared, container, fake, image, install, openherds, write};
use crate::agents::{Meta, left_file, meta_file, save_meta};
use crate::fail::said;
use crate::paths::{path, with_home};
use crate::run::with_fake;
use crate::uninstall::folder::names_in;
use crate::uninstall::{How, Report, leave_projects, run};

/// An address nothing answers at.
const AWAY: &str = "http://127.0.0.1:9";

/// A home with OpenHerd in it, as the installer leaves it, and a shell's startup file.
fn installed<T>(f: impl FnOnce(&Path) -> T) -> T {
    with_home(|home| {
        install(&home.join(".openherd"));
        write(&home.join("thesis.txt"), "mine");
        f(home)
    })
}

/// An agent in project `game` at `site`, with its key at the gate.
fn agent(name: &str, site: &str) -> Meta {
    let key = format!("herd_gate_{name}");
    write(&path(&["keys", &key]), "herd_real");
    let meta = Meta {
        name: name.into(),
        agent: "claude".into(),
        project: "game".into(),
        site: site.into(),
        key: Some(key),
        ..Meta::default()
    };
    save_meta(&meta).unwrap();
    meta
}

/// An OpenHerd that says yes to everything: its address.
fn site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut line, mut length) = (String::new(), 0);
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                line.clear();
            }
            // Windows cuts an answer off when some of the request wasn't read.
            let _ = reader.read_exact(&mut vec![0; length]);
            let _ = reader
                .get_mut()
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    at
}

/// Runs it, with these answers from the person; none: there's no terminal. What was asked.
fn uninstall(docker: &Shared, how: How, answers: &[bool]) -> anyhow::Result<Vec<String>> {
    let mut asked = Vec::new();
    let done = with_fake(fake(docker), || {
        run(how, &mut |question| {
            asked.push(question.to_string());
            answers.get(asked.len() - 1).copied()
        })
    });
    docker.borrow().was_careful();
    done.map(|()| asked)
}

/// The person types nothing: `--yes`.
const YES: How = How {
    yes: true,
    colima: false,
    force: false,
};
const FORCED: How = How {
    yes: true,
    colima: false,
    force: true,
};

/// Whether all of OpenHerd is still here.
fn untouched(docker: &Shared, home: &Path) -> bool {
    docker.borrow().things.len() == openherds().len()
        && home
            .join(".openherd")
            .join("runner")
            .join("source")
            .exists()
        && path(&["log", "update.log"]).exists()
}

#[test]
fn it_removes_nothing_without_a_yes() {
    installed(|home| {
        let docker = Docker::new(openherds());
        agent("wren", AWAY);
        let e = said(&uninstall(&docker, How::default(), &[]).unwrap_err());
        assert!(
            e.starts_with("Nothing was removed: there's no terminal"),
            "{e}"
        );
        let asked = uninstall(&docker, How::default(), &[false]).unwrap();
        assert_eq!(asked.len(), 1);
        assert!(untouched(&docker, home) && meta_file("wren").exists());
    });
}

#[test]
fn the_sandbox_on_smolvm_goes_and_what_docker_still_has_of_it() {
    installed(|home| {
        let docker = Docker::new(openherds());
        write(&path(&["engine"]), "smolvm");
        write(&path(&["smolvm", "agents.img"]), "work");
        write(&path(&["smolvm", "machines", "openherd-box", "db"]), "its");
        let program = home.join(".openherd").join("smolvm").join("1.0.0");
        write(&program.join("smolvm-bin"), "program");
        agent("wren", &site());
        uninstall(&docker, YES, &[]).unwrap();
        assert_eq!(names_in(home).unwrap(), ["thesis.txt"]);
        let docker = docker.borrow();
        let gone = ["smolvm", "openherd-box", "delete"].map(String::from);
        assert!(
            docker.ran.iter().any(|a| a.starts_with(&gone)),
            "{:?}",
            docker.ran
        );
        // Only a computer with Docker may have had it there.
        assert!(docker.has().is_empty() || !crate::sandbox::installed());
    });
}

#[test]
fn everything_goes_once_the_person_says_yes_and_nothing_else() {
    installed(|home| {
        let mut things = openherds();
        things.push(container("web", "id-nginx", &[], &[]));
        things.push(image("id-nginx", &["nginx:latest"], &serde_json::json!({})));
        let docker = Docker::new(things);
        let at = site();
        agent("wren", &at);
        agent("finch", &at);
        uninstall(&docker, How::default(), &[true]).unwrap();
        assert_eq!(
            docker.borrow().has(),
            ["container web", "image nginx:latest"]
        );
        assert_eq!(names_in(home).unwrap(), ["thesis.txt"]);
        // Again: there's nothing to remove, and that's fine.
        uninstall(&docker, YES, &[]).unwrap();
    });
}

#[test]
fn nothing_goes_while_an_agent_cant_leave_its_project() {
    installed(|home| {
        let docker = Docker::new(openherds());
        agent("finch", &site());
        agent("wren", AWAY);
        let e = said(&uninstall(&docker, YES, &[]).unwrap_err());
        assert!(
            e.contains("wren in game (127.0.0.1:9)") && !e.contains("finch"),
            "{e}"
        );
        assert!(untouched(&docker, home));
        assert!(left_file("finch").exists(), "one that could has left");
        assert!(
            path(&["keys", "herd_gate_wren"]).exists(),
            "its key is here"
        );

        // Online again, it goes on from there.
        agent("wren", &site());
        uninstall(&docker, YES, &[]).unwrap();
        assert!(!home.join(".openherd").exists() && docker.borrow().things.is_empty());
    });
}

#[test]
fn forced_it_goes_on_without_an_agent_or_docker() {
    installed(|home| {
        let docker = Docker::new(openherds());
        agent("wren", AWAY);
        docker.borrow_mut().down = true;
        let e = said(&uninstall(&docker, YES, &[]).unwrap_err());
        assert!(
            e.starts_with("Nothing was removed: the box and your agents'"),
            "{e}"
        );
        assert!(untouched(&docker, home));
        uninstall(&docker, FORCED, &[]).unwrap();
        assert!(!home.join(".openherd").exists());
        assert_eq!(docker.borrow().things.len(), openherds().len());
    });
}

#[test]
fn an_agent_thats_left_behind_is_named_once() {
    with_home(|_| {
        let wren = agent("wren", AWAY);
        let mut report = Report::default();
        let docker = Docker::new(Vec::new());
        with_fake(fake(&docker), || leave_projects(&[wren], true, &mut report)).unwrap();
        assert_eq!(
            report.stays,
            ["wren in game (127.0.0.1:9), listed there for good"]
        );
    });
}

#[test]
fn what_docker_wont_remove_leaves_openherds_files_to_try_again() {
    installed(|home| {
        let docker = Docker::new(openherds());
        docker.borrow_mut().stuck = vec!["openherd-home".into()];
        assert!(uninstall(&docker, YES, &[]).is_err());
        assert!(
            home.join(".openherd")
                .join("runner")
                .join("source")
                .exists()
        );
        docker.borrow_mut().stuck.clear();
        uninstall(&docker, YES, &[]).unwrap();
        assert_eq!(names_in(home).unwrap(), ["thesis.txt"]);
    });
}

#[test]
fn it_waits_for_an_agent_thats_being_started() {
    installed(|home| {
        let docker = Docker::new(openherds());
        let mark = crate::listen::mark("wren");
        let e = said(&uninstall(&docker, YES, &[]).unwrap_err());
        assert!(
            e.starts_with("Nothing was removed: another window starts an agent now"),
            "{e}"
        );
        assert!(untouched(&docker, home));
        drop(mark);
        uninstall(&docker, YES, &[]).unwrap();
        assert!(!home.join(".openherd").exists());
    });
}

/// What the installer leaves outside OpenHerd's folder, and the person's own beside it.
#[cfg(unix)]
mod outside {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::uninstall::Here;

    const ADDED: &str = "\n# openherd\nexport PATH=\"$HOME/.local/bin:$PATH\"\n";

    /// The installer's link and its lines.
    fn link_and_lines(home: &Path) {
        let bin = home.join(".local").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let program = home.join(".openherd").join("runner").join("openherd");
        symlink(program, bin.join("openherd")).unwrap();
        write(&home.join(".zshrc"), &format!("export A=1\n{ADDED}"));
    }

    #[test]
    fn the_link_and_the_lines_go() {
        installed(|home| {
            link_and_lines(home);
            let docker = Docker::new(openherds());
            uninstall(&docker, YES, &[]).unwrap();
            let bin = home.join(".local").join("bin");
            assert!(names_in(&bin).unwrap().is_empty(), "and the folder stays");
            let rc = std::fs::read_to_string(home.join(".zshrc")).unwrap();
            assert_eq!(rc, "export A=1\n\n");
        });
    }

    #[test]
    fn the_lines_stay_while_another_program_needs_them() {
        installed(|home| {
            link_and_lines(home);
            write(&home.join(".local").join("bin").join("uv"), "mine");
            let docker = Docker::new(openherds());
            uninstall(&docker, YES, &[]).unwrap();
            assert_eq!(names_in(&home.join(".local").join("bin")).unwrap(), ["uv"]);
            let rc = std::fs::read_to_string(home.join(".zshrc")).unwrap();
            assert_eq!(rc, format!("export A=1\n{ADDED}"));
            // Again: the lines are no reason to ask anything.
            assert!(uninstall(&docker, How::default(), &[]).unwrap().is_empty());
        });
    }

    #[test]
    fn an_openherd_that_isnt_the_installers_link_stays() {
        installed(|home| {
            let mine = home.join(".local").join("bin").join("openherd");
            write(&mine, "mine");
            let docker = Docker::new(openherds());
            uninstall(&docker, YES, &[]).unwrap();
            assert!(mine.exists() && !home.join(".openherd").exists());
        });
    }

    /// OpenHerd's Colima, with its machine made by the installer.
    fn colima(home: &Path, docker: &Shared) {
        link_and_lines(home);
        let base = home.join(".openherd").join("docker");
        write(&base.join("bin").join("colima"), "program");
        write(&base.join("made-by-openherd"), "");
        let link = home.join(".local").join("bin").join("colima");
        symlink(base.join("bin").join("colima"), link).unwrap();
        docker.borrow_mut().machines = r#"{"name":"default"}"#.into();
    }

    #[test]
    fn colima_stays_on_yes_alone_with_what_it_needs() {
        installed(|home| {
            let docker = Docker::new(openherds());
            colima(home, &docker);
            uninstall(&docker, YES, &[]).unwrap();
            let base = home.join(".openherd");
            assert_eq!(names_in(&base).unwrap(), ["docker", "state"]);
            assert!(names_in(&base.join("state")).unwrap().is_empty());
            assert_eq!(names_in(&home.join(".local/bin")).unwrap(), ["colima"]);
            let rc = std::fs::read_to_string(home.join(".zshrc")).unwrap();
            assert!(rc.contains("# openherd"), "it's on the PATH still");
            assert!(!docker.borrow().machines.is_empty());
        });
    }

    #[test]
    fn nothing_in_colima_is_said_to_stay_when_it_goes() {
        installed(|home| {
            let mut things = openherds();
            things.push(container("mine", "id-openherd-agent:latest", &[], &[]));
            let docker = Docker::new(things);
            colima(home, &docker);
            let whole = How {
                colima: true,
                ..YES
            };
            with_fake(fake(&docker), || {
                let here = Here::find(whole).unwrap();
                assert!(!here.before(whole).stays.join(" ").contains("mine"));
                let after = here.remove(true, false).unwrap();
                assert!(!after.stays.join(" ").contains("mine"), "{:?}", after.stays);
            });
            assert!(docker.borrow().machines.is_empty());
        });
    }

    #[test]
    fn colima_takes_a_yes_of_its_own() {
        for (answers, goes) in [([true, false], false), ([true, true], true)] {
            installed(|home| {
                let docker = Docker::new(openherds());
                colima(home, &docker);
                let asked = uninstall(&docker, How::default(), &answers).unwrap();
                assert!(asked[1].contains("(Colima)"), "{asked:?}");
                assert_eq!(docker.borrow().machines.is_empty(), goes);
                assert_eq!(home.join(".openherd").exists(), !goes);
            });
        }
    }
}
