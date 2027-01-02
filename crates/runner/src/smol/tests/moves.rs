//! Moving the sandbox between Docker and smolvm, and back to Docker when smolvm doesn't work. A
//! stand-in is every program: it keeps what ran, and fails where a test says so.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use crate::agents::{Meta, save_meta};
use crate::paths::{path, with_home};
use crate::run::{BOX, GATE, Out, said, with_fake};
use crate::sandbox::{hash_of, up, with_box_binary};
use crate::smol::switch::{Engine, switch, why_not};
use crate::smol::{boxes, image, on, program};

/// The gate's certificate, as the gate writes it once it starts.
const CA: &str = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";

/// In the line that packs the agents' files.
const PACKS: &str = "# Writes the agents' files";
/// In the line that puts them in the place of what was there.
const UNPACKS: &str = "--keep-directory-symlink";

/// What ran, a line each.
type Ran = Rc<RefCell<Vec<String>>>;

/// A computer with smolvm, Docker and the box's image on both, where a program whose line has one
/// of `fails` in it fails: what ran while `f` did.
fn on_a_mac<T>(fails: &'static [&'static str], f: impl FnOnce() -> T) -> (T, Vec<String>) {
    running(fails, "90", f)
}

/// The same, where nothing fails and the agents' files have as many bytes in them as `files` says.
fn on_a_mac_with<T>(files: &'static str, f: impl FnOnce() -> T) -> (T, Vec<String>) {
    running(&[], files, f)
}

/// What both do.
fn running<T>(
    fails: &'static [&'static str],
    files: &'static str,
    f: impl FnOnce() -> T,
) -> (T, Vec<String>) {
    let ran: Ran = Rc::default();
    let log = Rc::clone(&ran);
    let hash = hash_of(Some(b"x"));
    let fake = move |args: &[&str], _: Option<&str>| -> Out {
        let line = args.join(" ");
        log.borrow_mut().push(line.clone());
        if fails.iter().any(|f| line.contains(f)) {
            // Docker that isn't this user's to use is never started, as one that's stopped is.
            let docker = line.starts_with("docker info");
            let why = if docker {
                "permission denied"
            } else {
                "SQLite"
            };
            return Out {
                code: 1,
                stdout: String::new(),
                stderr: why.into(),
            };
        }
        if line == format!("smolvm {GATE} start") || line.contains(&format!("run -d --name {GATE}"))
        {
            gate_starts();
        }
        if line.contains("-c find /home/agent") {
            return said(files);
        }
        said(&answer(&line, &hash))
    };
    let out = with_fake(Box::new(fake), f);
    let ran = ran.borrow().clone();
    (out, ran)
}

/// What a program of this line writes.
fn answer(line: &str, hash: &str) -> String {
    if line.contains("%{http_code}") {
        return "200".into();
    }
    if line.contains("openherd.apps") {
        return "claude".into();
    }
    if line.contains("openherd.hash") {
        return hash.into();
    }
    if line.ends_with("status") {
        return "running (PID: 1)".into();
    }
    String::new()
}

/// What the gate does as it starts.
fn gate_starts() {
    std::fs::create_dir_all(path(&["ca"])).unwrap();
    std::fs::write(path(&["ca", "gate-ca.pem"]), CA).unwrap();
    let _ = std::fs::write(path(&["smolvm", "gate-socket", "gate.sock"]), "");
}

/// A home with one agent, whose sandbox runs on `engine`, and both images built.
fn with_an_agent(engine: Engine, f: impl FnOnce()) {
    with_home(|home| {
        let binary = home.join("made-up-box");
        std::fs::write(&binary, b"x").unwrap();
        for dir in [path(&["smolvm", "image"]), program::newest()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(program::newest().join(program::BINARY), "").unwrap();
        std::fs::write(image::file(), "").unwrap();
        let built = image::Built {
            hash: hash_of(Some(b"x")),
            apps: "claude".into(),
            ..image::Built::default()
        };
        std::fs::write(image::note(), serde_json::to_string(&built).unwrap()).unwrap();
        engine.note().unwrap();
        if engine == Engine::Smolvm {
            std::fs::write(boxes::disk(), "the agents' files").unwrap();
            std::fs::write(path(&["smolvm", "agents.img.used"]), "").unwrap();
        }
        let agent = Meta {
            name: "one".into(),
            agent: "claude".into(),
            site: "https://openherd.example/p/x".into(),
            ..Meta::default()
        };
        save_meta(&agent).unwrap();
        with_box_binary(&binary, f);
    });
}

/// Where in `ran` the first line with all of `words` in it is.
fn at(ran: &[String], words: &[&str]) -> Option<usize> {
    ran.iter().position(|l| words.iter().all(|w| l.contains(w)))
}

#[test]
fn a_switch_copies_the_files_with_nothing_running_and_starts_there() {
    with_an_agent(Engine::Docker, || {
        let (done, ran) = on_a_mac(&[], || switch(Engine::Smolvm));
        done.unwrap();
        assert!(on() && why_not().is_none());
        let unpacks = at(&ran, &[&format!("smolvm {BOX} start")]).unwrap();
        let stopped = at(&ran, &["docker", "rm", "-f", BOX]).unwrap();
        assert!(unpacks < stopped, "the agents work on meanwhile: {ran:#?}");
        let packed = at(&ran, &["docker run", "--network none", PACKS]).unwrap();
        let unpacked = at(&ran, &["smolvm", BOX, "exec -i -u root", UNPACKS]).unwrap();
        let gate = at(&ran, &[&format!("smolvm {GATE} create")]).unwrap();
        assert!(
            stopped < packed && packed < unpacked && unpacked < gate,
            "{ran:#?}"
        );
        // Docker's copy stays, for the way back.
        assert_eq!(at(&ran, &["docker volume rm"]), None);
        assert!(boxes::has_files());

        let (done, ran) = on_a_mac(&[], || switch(Engine::Docker));
        done.unwrap();
        assert!(!on());
        let packed = at(&ran, &["smolvm", BOX, "exec --stream -u root", PACKS]).unwrap();
        let started = at(&ran, &["docker run -d", BOX]).unwrap();
        assert!(packed < started, "{ran:#?}");
        // smolvm's copy of the files stays too; what can be made again doesn't.
        assert!(boxes::has_files() && !image::folder().exists());
        assert!(!program::data(BOX).exists());
    });
}

#[test]
fn a_switch_that_fails_leaves_dockers_files_as_they_were() {
    // While the files move, and once they have: where smolvm fails then, its copy of them may be
    // broken, and Docker's is the good one.
    for fails in [
        &["exec -i -u root -- sh -c # Puts"],
        &["this failed in the box"],
    ] {
        with_an_agent(Engine::Docker, || {
            let (done, ran) = on_a_mac(fails, || switch(Engine::Smolvm));
            let why = crate::fail::said(&done.unwrap_err());
            assert!(why.contains("stays on Docker"), "{why}");
            assert!(!on() && !boxes::has_files());
            assert_eq!(at(&ran, &["docker run", UNPACKS]), None, "{ran:#?}");
            let started = at(&ran, &["docker run -d", BOX]).unwrap();
            for name in [BOX, GATE] {
                let gone = format!("smolvm {name} delete");
                let gone = ran.iter().rposition(|l| l.contains(&gone));
                assert!(gone.is_some_and(|gone| gone < started), "{ran:#?}");
            }
        });
    }
}

#[test]
fn files_that_dont_fit_stop_a_switch_before_any_agent_stops() {
    with_an_agent(Engine::Docker, || {
        let (done, ran) = on_a_mac_with("900000000000000000", || switch(Engine::Smolvm));
        let why = crate::fail::said(&done.unwrap_err());
        assert!(why.contains("free"), "{why}");
        assert!(!on());
        assert_eq!(at(&ran, &["docker", "rm", "-f", BOX]), None, "{ran:#?}");
    });
}

#[test]
fn files_taken_off_the_disk_without_smolvm_leave_it_kept() {
    with_an_agent(Engine::Smolvm, || {
        let fails = &["openherd-box start"];
        on_a_mac(fails, || up(None, false)).0.unwrap();
        assert!(!on());
        // A later switch makes a disk of its own: what may have been missed is still there.
        on_a_mac(&[], || switch(Engine::Smolvm)).0.unwrap();
        assert!(on());
        let kept = std::fs::read_to_string(boxes::old_disk()).unwrap();
        assert_eq!(kept, "the agents' files");
    });
}

#[test]
fn a_disk_nothing_can_read_leaves_a_way_to_go_on() {
    with_an_agent(Engine::Smolvm, || {
        let fails = &["openherd-box start", "# Takes the agents' files out"];
        let why = on_a_mac(fails, || switch(Engine::Docker)).0.unwrap_err();
        let (why, disk) = (crate::fail::said(&why), boxes::disk());
        assert!(why.contains(&disk.display().to_string()), "{why}");
        assert!(on() && boxes::has_files());
        // The person does what it says.
        std::fs::rename(&disk, disk.with_extension("away")).unwrap();
        on_a_mac(fails, || switch(Engine::Docker)).0.unwrap();
        assert!(!on());
    });
}

#[test]
fn smolvm_that_fails_a_check_twice_gives_way_to_docker_with_the_files() {
    with_an_agent(Engine::Smolvm, || {
        let (done, ran) = on_a_mac(&["this failed in the box"], || up(None, false));
        done.unwrap();
        assert!(!on());
        assert!(why_not().unwrap().contains("SQLite"));
        let checks = ran.iter().filter(|l| l.contains("this failed in the box"));
        assert_eq!(checks.count(), 2, "a second try, and no third");
        let packed = at(&ran, &["smolvm", BOX, "exec --stream -u root", PACKS]).unwrap();
        let started = at(&ran, &["docker run -d", BOX]).unwrap();
        assert!(packed < started, "{ran:#?}");

        // Once the person has it on smolvm again, and it works, that's over.
        on_a_mac(&[], || switch(Engine::Smolvm)).0.unwrap();
        assert!(on() && why_not().is_none());
    });
}

#[test]
fn without_docker_to_go_back_to_it_says_so_and_keeps_the_files() {
    with_an_agent(Engine::Smolvm, || {
        let fails = &["openherd-box start", "docker info"];
        let (done, ran) = on_a_mac(fails, || up(None, false));
        let why = crate::fail::said(&done.unwrap_err());
        assert!(why.contains("openherd switch docker"), "{why}");
        assert!(on() && boxes::has_files());
        assert_eq!(at(&ran, &["docker run"]), None);
    });
}

#[test]
fn a_gate_that_was_cut_off_starts_again_beside_the_box() {
    for (gate, starts) in [("stopped", true), ("running (PID: 1)", false)] {
        with_an_agent(Engine::Smolvm, || {
            let ran: Ran = Rc::default();
            let log = Rc::clone(&ran);
            let fake = move |args: &[&str], _: Option<&str>| {
                let line = args.join(" ");
                log.borrow_mut().push(line.clone());
                if line == format!("smolvm {GATE} start") {
                    gate_starts();
                }
                said(&match line.strip_suffix(" status") {
                    Some(box_) if box_.ends_with(BOX) => "Machine: running (PID: 2)".into(),
                    Some(_) if at(&log.borrow(), &[GATE, "stop"]).is_none() => {
                        format!("Machine: {gate}")
                    }
                    _ => String::new(),
                })
            };
            std::fs::write(path(&["policy.json"]), "{}").unwrap();
            let did = with_fake(Box::new(fake), crate::smol::mend);
            assert_eq!(did.map(Result::unwrap).is_some(), starts);
            let ran = ran.borrow();
            assert_eq!(at(&ran, &[GATE, "start"]).is_some(), starts, "{ran:#?}");
            assert_eq!(at(&ran, &[BOX, "stop"]), None, "the agents work on");
        });
    }
}

#[test]
fn a_mac_thats_offline_isnt_smolvms_fault() {
    with_an_agent(Engine::Smolvm, || {
        // Neither the box nor this Mac reaches the site.
        let (done, ran) = on_a_mac(&["https://openherd.example/health"], || {
            crate::smol::blame(
                anyhow::anyhow!("no way out"),
                "https://openherd.example/health",
            )
        });
        assert!(!crate::smol::broken(&done));
        assert_eq!(ran.len(), 1);
        let (done, _) = on_a_mac(&[], || {
            crate::smol::blame(
                anyhow::anyhow!("no way out"),
                "https://openherd.example/health",
            )
        });
        assert!(crate::smol::broken(&done));
    });
}

#[test]
fn a_new_image_takes_the_place_of_what_smolvm_unpacked_of_the_old_one() {
    with_an_agent(Engine::Smolvm, || {
        let old = program::data(BOX).join("unpacked");
        let start = || on_a_mac(&[], boxes::start_still).0.unwrap();
        start();
        std::fs::write(&old, "").unwrap();
        start();
        assert!(old.exists(), "the same image: nothing to unpack again");
        std::fs::write(image::note(), r#"{"hash": "new"}"#).unwrap();
        start();
        assert!(!old.exists());
        assert!(Path::new(&boxes::disk()).exists(), "the agents' files stay");
    });
}

#[test]
fn a_sign_in_runs_in_a_machine_of_its_own_thats_gone_after() {
    with_an_agent(Engine::Smolvm, || {
        let name = "openherd-signin-1";
        let out = path(&["secrets", "signin-1"]);
        std::fs::create_dir_all(&out).unwrap();
        let ((), ran) = on_a_mac(&[], || {
            boxes::start_sign_in(name, Some(&out)).unwrap();
            boxes::remove_sign_in(name);
        });
        let made = &ran[at(&ran, &[name, "create"]).unwrap()];
        assert!(
            made.contains("/home/agent/out") && made.contains("--net"),
            "{made}"
        );
        for kept in ["keys", "gate-socket", "agents.img", ".claude"] {
            assert!(!made.contains(kept), "{made}");
        }
        let lock = crate::smol::machine::lock_file(name);
        assert!(
            !program::data(name).exists() && !lock.exists(),
            "nothing of it stays"
        );
    });
}

#[test]
fn removing_all_leaves_no_machine() {
    with_an_agent(Engine::Smolvm, || {
        let ((), ran) = on_a_mac(&[], || {
            up(None, false).unwrap();
            crate::smol::remove_all();
        });
        for name in [BOX, GATE] {
            let gone = format!("smolvm {name} delete");
            let made = format!("smolvm {name} create");
            let last = ran.iter().rposition(|l| l.contains(&gone));
            assert!(last > at(&ran, &[&made]), "{ran:#?}");
            assert!(!program::data(name).exists());
        }
    });
}
