//! The box's image: its files, the hash that says which a box was built from, building it, and
//! this runner's program in a box built before.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use super::{failed, recording, starts};
use crate::paths::with_state;
use crate::run::{IMAGE, said, with_fake};
use crate::sandbox::BOX_BIN;
use crate::sandbox::disk::LABEL;
use crate::sandbox::image::{
    FILES, agent_hash, build, building, hash_of, put_session, waiting_since, why_failed,
    with_box_binary,
};

/// One of the box's files.
fn file(name: &str) -> &'static str {
    FILES.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn it_hashes_the_box_files_and_its_program() {
    let hash = agent_hash();
    assert_eq!(hash.len(), 16);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(hash_of(Some(b"one")), hash_of(Some(b"two")));
    assert_ne!(hash_of(None), hash_of(Some(b"one")));
    with_state(|dir| {
        let binary = dir.join("openherd-box");
        std::fs::write(&binary, b"two").unwrap();
        assert_eq!(with_box_binary(&binary, agent_hash), hash_of(Some(b"two")));
    });
}

#[test]
fn the_files_are_in_order_and_the_image_holds_this_program() {
    let names: Vec<&str> = FILES.iter().map(|(n, _)| *n).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "listed, and hashed, in order of name");
    let dockerfile = file("Dockerfile");
    assert!(dockerfile.contains(&format!("COPY openherd {BOX_BIN}")));
    assert!(
        dockerfile.contains("python3"),
        "the agents use it for their work"
    );
}

#[test]
fn the_terminal_in_the_box_has_no_bar_and_takes_no_key_an_app_uses() {
    let conf = file("tmux.conf");
    assert!(conf.contains("set -g status off"), "the window has one");
    let taken: Vec<&str> = conf.lines().filter(|l| l.starts_with("bind")).collect();
    assert_eq!(taken, ["bind F12 send-prefix"]);
    // Codex reads Shift+Enter in this form alone, which tmux has since 3.5.
    assert!(conf.contains("set -g extended-keys-format csi-u"));
    assert!(file("Dockerfile").contains("tmux/bookworm-backports"));
}

/// What Docker builds the box from, as it was while Docker built it: each file's bytes, and
/// the program's mode.
type Context = Rc<RefCell<Vec<(String, Vec<u8>, u32)>>>;

/// Keeps what's in `dir` when called.
fn snapshot(dir: &Path, into: &Context) {
    for entry in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
        let meta = entry.metadata().unwrap();
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o777;
        #[cfg(not(unix))]
        let mode = u32::from(meta.permissions().readonly());
        let name = entry.file_name().to_string_lossy().into_owned();
        into.borrow_mut()
            .push((name, std::fs::read(entry.path()).unwrap(), mode));
    }
}

#[test]
fn building_writes_the_files_and_the_program_and_labels_the_image() {
    with_state(|dir| {
        let binary = dir.join("made-up-box");
        std::fs::write(&binary, b"\x7fELF").unwrap();
        let context = dir.join("box");
        let seen: Context = Rc::default();
        let (keep, at) = (Rc::clone(&seen), context.clone());
        let (ran, fake) = recording(move |args| {
            if args[1] == "build" {
                snapshot(&at, &keep);
            }
            if args[1] == "image" {
                said("old\n")
            } else {
                said("")
            }
        });
        let built =
            with_box_binary(&binary, || with_fake(fake, || build(Some("codex"), false))).unwrap();
        assert!(built, "it built one");
        let args = ran
            .borrow()
            .iter()
            .find(|a| starts(a, &["docker", "build"]))
            .cloned()
            .unwrap();
        assert!(args[2].starts_with("--build-arg=FRESH="), "the newest apps");
        let want = [
            "--build-arg=APPS=codex".to_string(),
            format!("--label=openherd.hash={}", hash_of(Some(b"\x7fELF"))),
            "--label=openherd.apps=codex".into(),
            "--label=openherd.update=old".into(),
            format!("--label={LABEL}=1"),
            format!("--tag={IMAGE}"),
            context.to_string_lossy().into_owned(),
        ];
        assert_eq!(args[3..], want);
        let seen = seen.borrow();
        let read = |name: &str| seen.iter().find(|(n, ..)| n == name).cloned().unwrap();
        for (name, text) in FILES {
            assert_eq!(read(name).1, text.replace("\r\n", "\n").into_bytes());
        }
        let (_, program, mode) = read("openherd");
        assert_eq!(program, b"\x7fELF");
        if cfg!(unix) {
            assert_eq!(mode, 0o755);
        }
        assert!(!context.exists(), "Docker has it: its copy here is gone");
    });
}

/// Two sign-ins at once each put their app in the box: they wrote and removed the same folder,
/// and the second stopped with "No such file or directory".
#[test]
fn one_build_waits_for_another() {
    with_state(|dir| {
        let binary = dir.join("made-up-box");
        std::fs::write(&binary, b"x").unwrap();
        let other = crate::lock::now("image.lock").unwrap().unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&done);
        let builds = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            drop(other);
        });
        let (ran, fake) = recording(move |_| {
            assert!(done.load(std::sync::atomic::Ordering::SeqCst), "too early");
            said("")
        });
        with_box_binary(&binary, || with_fake(fake, || build(Some("codex"), false))).unwrap();
        builds.join().unwrap();
        assert!(ran.borrow().iter().any(|a| starts(a, &["docker", "build"])));
    });
}

#[test]
fn the_box_says_it_is_openherds_for_its_older_builds_to_be_found() {
    let dockerfile = file("Dockerfile");
    assert!(dockerfile.contains(&format!("LABEL {LABEL}=")));
    let copy = format!("COPY openherd {BOX_BIN}");
    assert!(
        dockerfile.lines().any(|l| l.trim_end() == copy),
        "the step that marks its build cache as OpenHerd's"
    );
}

#[test]
fn a_box_built_from_these_files_isnt_built_again_and_a_failed_build_says_why() {
    with_state(|dir| {
        let binary = dir.join("made-up-box");
        std::fs::write(&binary, b"x").unwrap();
        let want = hash_of(Some(b"x"));
        let (ran, fake) = recording(move |args| {
            let apps = args.iter().any(|a| a.contains("openherd.apps"));
            said(if apps { "codex" } else { &want })
        });
        with_box_binary(&binary, || with_fake(fake, || build(Some("codex"), false))).unwrap();
        assert!(
            ran.borrow()
                .iter()
                .all(|a| starts(a, &["docker", "image", "inspect"])),
            "only asked what it was built from"
        );
        let fake = Box::new(|args: &[&str], _: Option<&str>| {
            if args[1] == "build" {
                failed("no space left on device")
            } else {
                said("old")
            }
        });
        let e = with_box_binary(&binary, || with_fake(fake, || build(Some("codex"), false)))
            .unwrap_err();
        let said = crate::fail::said(&e);
        assert!(
            said.starts_with("Building the box failed:\nno space left on device\n"),
            "{said}"
        );
        assert!(said.contains("out of disk"), "{said}");
    });
}

#[test]
fn this_runners_program_goes_into_a_box_built_before_it_as_root() {
    use base64::Engine;
    with_state(|dir| {
        let binary = dir.join("made-up-box");
        std::fs::write(&binary, b"\x7fELF\x00\xff").unwrap();
        let got = std::rc::Rc::new(std::cell::RefCell::new(None));
        let seen = std::rc::Rc::clone(&got);
        let fake = Box::new(move |args: &[&str], input: Option<&str>| {
            *seen.borrow_mut() = Some((args.join(" "), input.map(str::to_string)));
            said("")
        });
        with_box_binary(&binary, || with_fake(fake, put_session)).unwrap();
        let (line, input) = got.borrow_mut().take().unwrap();
        assert!(line.starts_with("docker exec -u root -i openherd-box sh -c base64 -d"));
        assert!(line.contains(&format!("mv \"{BOX_BIN}.new\" \"{BOX_BIN}\"")));
        let sent = base64::engine::general_purpose::STANDARD
            .decode(input.unwrap())
            .unwrap();
        assert_eq!(sent, b"\x7fELF\x00\xff");
    });
}

#[test]
fn a_new_image_waits_for_the_box_to_start_again_from_when_docker_built_it() {
    let image = |running: &'static str| {
        Box::new(move |args: &[&str], _: Option<&str>| match args {
            ["docker", "inspect", ..] => said(running),
            ["docker", "image", "inspect", ..] => {
                said("2026-12-18T21:27:06.651603256Z files2 update2\n")
            }
            _ => failed(""),
        })
    };
    for older in ["files1 update2\n", "files2 update1\n"] {
        let since = with_fake(image(older), waiting_since).unwrap();
        assert!((since - 1_797_629_226.65).abs() < 0.01, "{since}");
    }
    // Also when the image was built since for another app, which the box got itself.
    assert_eq!(with_fake(image("files2 update2\n"), waiting_since), None);
    assert_eq!(with_fake(Box::new(|_, _| failed("")), waiting_since), None);
}

#[test]
fn a_build_says_which_app_it_is_for() {
    // `openherd login codex` first puts Codex in the box: it says so, before the wait.
    assert!(building(true, Some("codex")).contains("Codex"));
    assert_ne!(building(true, None), building(false, None));
    assert_eq!(building(false, Some("codex")), building(false, None));
}

#[test]
fn a_build_that_failed_says_why_and_not_only_what_it_ran() {
    let wrote = "#5 ERROR: process \"/bin/sh -c apt-get\" failed\n------\n > [ 2/19] RUN apt-get \
                 install:\n0.1 start\n0.2 E: no such package\n------\nDockerfile:12\n---\n  12 | >>> \
                 RUN apt-get install\n---\nERROR: failed to solve: process \"/bin/sh -c apt-get\"";
    assert_eq!(why_failed(wrote), "0.1 start\n0.2 E: no such package");
    // Docker that isn't there says so itself.
    for other in ["Cannot connect to the Docker daemon", "one\n------\ntwo"] {
        assert_eq!(why_failed(other), other);
    }
}
