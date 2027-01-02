//! The sandbox on smolvm, with no smolvm: what it's told, the lock each machine gets, and moving
//! between it and Docker. A stand-in answers for every program.

mod moves;

use std::path::PathBuf;

use super::machine::{Folder, Machine};
use super::{as_if, command, on};
use crate::paths::with_home;
use crate::run::{BOX, GATE};

/// A machine with a bit of everything.
fn machine() -> Machine {
    Machine {
        name: "one".into(),
        cpus: 2,
        memory_mib: 512,
        disk_gib: 4,
        image: "/opt/images/one.tar".into(),
        folders: vec![
            Folder {
                here: "/opt/reads".into(),
                inside: "/r",
                writes: false,
            },
            Folder {
                here: "/opt/writes".into(),
                inside: "/w",
                writes: true,
            },
        ],
        disk: Some("/opt/disks/one.img".into()),
        reaches: Some(("/opt/sockets/gate.sock".into(), "/run/gate.sock")),
        runs: vec!["sleep".into(), "9".into()],
        ..Machine::default()
    }
}

/// The same, on the internet.
fn online() -> Machine {
    Machine {
        internet: true,
        ..machine()
    }
}

/// What the lock `of` allows in `place`, as the words each rule that names it starts with.
fn allowed(of: &str, place: &str) -> Vec<String> {
    let all = of.lines().filter(|l| l.contains(place));
    let words =
        all.filter_map(|l| Some(l.strip_prefix("(allow ")?.split(" (").next()?.to_string()));
    words.collect()
}

#[test]
fn a_machine_gets_what_its_made_with() {
    with_home(|_| {
        let args = machine().args().join(" ");
        assert!(!args.contains("--net"), "{args}");
        for given in [
            "--mem 512",
            "-v /opt/reads:/r:ro",
            "-v /opt/writes:/w",
            "--disk /opt/disks/one.img",
            "--mount-socket /opt/sockets/gate.sock:/run/gate.sock",
        ] {
            assert!(args.contains(given), "{given}: {args}");
        }
        assert!(args.ends_with("-- sleep 9"), "{args}");
        let online = online();
        assert!(online.args().join(" ").contains("--net --block-private"));
        assert!(online.lock().contains("remote ip"));
    });
}

#[test]
fn a_machines_lock_allows_what_its_made_with_and_no_more() {
    with_home(|_| {
        let lock = machine().lock();
        assert!(lock.starts_with("(version 1)\n(deny default)\n"), "{lock}");
        assert!(!lock.contains("remote ip"), "no network: {lock}");
        let reads = "file-read* file-map-executable";
        for read in ["/opt/reads", "/opt/images/one.tar"] {
            assert_eq!(allowed(&lock, read), [reads], "{read}: {lock}");
        }
        for written in ["/opt/writes", "/opt/disks/one.img"] {
            let got = allowed(&lock, written);
            assert!(
                got.len() == 2 && got[1].starts_with("file-write*"),
                "{got:?}"
            );
        }
        assert_eq!(allowed(&lock, "gate.sock"), ["network-outbound"]);
    });
}

#[test]
fn no_lock_opens_anything_of_the_persons_home_but_openherds_own_folders() {
    with_home(|home| {
        let home = home.to_string_lossy().into_owned();
        for lock in [machine().lock(), online().lock()] {
            let lines = lock.lines().map(|l| l.replace('\\', ""));
            for rule in lines.filter(|l| l.contains(&home)) {
                let others = rule.replace(&format!("{home}/.openherd/"), "");
                assert!(!others.contains(&home), "{rule}");
            }
        }
    });
}

/// A program that got out of its machine can put a link in the place of the folder it writes in.
#[test]
fn a_link_in_a_machines_place_opens_nothing_else() {
    with_home(|home| {
        let data = super::program::data(GATE);
        std::fs::create_dir_all(data.parent().unwrap()).unwrap();
        let secret = home.join("the persons");
        std::fs::create_dir_all(&secret).unwrap();
        std::os::unix::fs::symlink(&secret, &data).unwrap();
        let gate = Machine {
            name: GATE.into(),
            ..machine()
        };
        for lock in [gate.lock(), super::machine::asking(GATE, &["exec"])] {
            assert!(!lock.contains("the persons"), "{lock}");
            assert!(
                !allowed(&lock, "machines/openherd-gate").is_empty(),
                "{lock}"
            );
        }
    });
}

/// macOS itself reads the lock, and it holds: what it doesn't name can't be run.
#[test]
fn macos_takes_the_lock() {
    let out = crate::run::sh(&[
        "/usr/bin/sandbox-exec",
        "-p",
        &machine().lock(),
        "/usr/bin/true",
    ]);
    assert!(!out.ok());
    assert!(
        out.stderr.contains("execvp") && out.stderr.contains("not permitted"),
        "{}",
        out.stderr
    );
}

#[test]
fn commands_in_the_box_are_smolvms_only_while_the_sandbox_runs_on_it() {
    with_home(|_| {
        let line = |args: &[&str]| command(args).map(|all| all.join(" "));
        let ls = ["docker", "exec", "-u", "agent", "-w", "/w", BOX, "ls", "-i"];
        assert_eq!(line(&ls), None);
        as_if(true, || {
            let said = line(&ls).unwrap();
            assert!(said.starts_with("/usr/bin/env -i "), "{said}");
            let end = format!("machine exec --name {BOX} -u agent -w /w --stream -- ls -i");
            assert!(said.ends_with(&end), "{said}");
            let typed = line(&["docker", "exec", "-it", "-e", "A=b", BOX, "sh"]).unwrap();
            let end = format!("machine exec --name {BOX} -i -t -e A=b -- sh");
            assert!(typed.ends_with(&end), "{typed}");
            assert_eq!(line(&["docker", "info"]), None);
            assert_eq!(line(&["git", "status"]), None);
        });
        assert!(!on());
    });
}

#[test]
fn smolvm_runs_only_in_a_lock() {
    with_home(|_| {
        let locked = |verb: &str| {
            let all = command(&["smolvm", GATE, verb]).unwrap();
            let at = all.iter().position(|a| a == "/usr/bin/sandbox-exec");
            let at = at.unwrap_or_else(|| panic!("{verb} has no lock"));
            all[at + 2].clone()
        };
        let lock = locked("start");
        assert!(lock.ends_with("smolvm/locks/openherd-gate.sb"), "{lock}");
        assert_eq!(locked("create"), lock);
        // What the machine's program writes for smolvm to follow leads nowhere: not to a program,
        // another machine's files, or a network.
        for verb in ["exec", "status", "stop", "delete"] {
            let lock = locked(verb);
            assert_eq!(lock.matches("process-exec").count(), 1, "{lock}");
            assert!(lock.contains("smolvm-bin") && !lock.contains("remote ip"));
            assert_eq!(allowed(&lock, "machines/openherd-gate").len(), 2, "{lock}");
            assert!(
                !lock.contains(BOX) && !lock.contains("agents.img"),
                "{lock}"
            );
            let ends = ["stop", "delete"].contains(&verb);
            assert_eq!(lock.contains("(allow signal)"), ends, "{lock}");
            assert!(!lock.contains("ttys"), "{lock}");
        }
        let typed = command(&["smolvm", GATE, "exec", "-i", "-t", "--", "sh"]).unwrap();
        assert!(typed.iter().any(|a| a.contains("ttys")), "{typed:?}");
        let other = command(&["smolvm", GATE, "exec", "--", "ls", "-t"]).unwrap();
        assert!(!other.iter().any(|a| a.contains("ttys")), "{other:?}");
        // No machine can write its own lock, or another's.
        let (lock, data) = (PathBuf::from(lock), super::program::data(GATE));
        assert!(!lock.starts_with(data));
    });
}

#[test]
fn the_box_gets_every_processor_and_half_the_memory_and_its_builder_less() {
    use super::limits::{builder, size};
    let of = |gib: u64| {
        let mac = format!("10\n{}\n", gib * 1024 * 1024 * 1024);
        let fake = Box::new(move |_: &[&str], _: Option<&str>| crate::run::said(&mac));
        crate::run::with_fake(fake, || (size(), builder()))
    };
    let (size, builder) = of(24);
    assert_eq!((size.cpus, size.memory_mib), (10, 12 * 1024));
    assert_eq!(builder.memory_mib, 6 * 1024);
    let (size, builder) = of(8);
    assert_eq!((size.memory_mib, builder.memory_mib), (4 * 1024, 2 * 1024));
}

#[test]
fn the_builder_is_told_what_docker_build_would_be() {
    use super::image::option;
    let given = |arg: &str| option(arg);
    assert_eq!(
        given("--build-arg=APPS=claude codex").unwrap(),
        "--opt=build-arg:APPS=claude codex"
    );
    assert_eq!(
        given("--label=openherd.hash=abc").unwrap(),
        "--opt=label:openherd.hash=abc"
    );
    assert_eq!(given("--tag=openherd-agent:latest"), None);
}

#[test]
fn a_builder_that_was_cut_off_stops_before_it_starts_again() {
    let ran = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = std::rc::Rc::clone(&ran);
    let fake = move |args: &[&str], _: Option<&str>| {
        log.borrow_mut().push(args.join(" "));
        crate::run::said("")
    };
    with_home(|_| {
        crate::run::with_fake(Box::new(fake), || {
            machine().start_again().unwrap();
            ran.borrow_mut().clear();
            machine().start_again().unwrap();
        });
        let ran = ran.borrow();
        let at = |word: &str| ran.iter().position(|l| l == &format!("smolvm one {word}"));
        assert!(at("stop").unwrap() < at("start").unwrap(), "{ran:?}");
        assert!(!ran.iter().any(|l| l.contains("create")), "{ran:?}");
    });
}

#[test]
fn what_smolvm_couldnt_do_is_said_without_its_notes() {
    let ended = |stderr: &str| crate::run::Out {
        code: 1,
        stdout: String::new(),
        stderr: stderr.into(),
    };
    let said = |stderr| {
        let why = super::machine::went(&ended(stderr), "start one").unwrap_err();
        crate::fail::said(&why)
    };
    let noted = "WARN the marker wasn't written\nError: no such image";
    assert_eq!(
        said(noted),
        "smolvm couldn't start one: Error: no such image"
    );
    assert_eq!(said("cut off"), "smolvm couldn't start one: cut off");
}
