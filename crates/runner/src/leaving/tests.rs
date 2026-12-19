//! What an agent that leaves takes with it: its key from the gate at once, and a while later its
//! folder and conversations in the box. No Docker: a stand-in answers for every program.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use super::tidy::KEEP;
use super::{forget, restore_key, tidy};
use crate::agents::{Meta, agent_key, left_file, left_meta, save_meta};
use crate::paths::{path, with_state};
use crate::run::{Out, said, with_fake};
use crate::sandbox::Gone;

/// An agent's placeholder, and the real key the gate keeps for it.
const PLACEHOLDER: &str = "herd_gate_0123456789abcdef0123456789abcdef";
const REAL: &str = "herd_realrealrealrealrealrealreal";

/// An agent in project `p`, with `PLACEHOLDER` as its key.
fn agent(name: &str) -> Meta {
    Meta {
        name: name.into(),
        agent: "claude".into(),
        project: "p".into(),
        site: "https://openherd.example".into(),
        session: "0d714c11-68fc-4d65-b5c9-06f3d14ae6de".into(),
        key: Some(PLACEHOLDER.into()),
        ..Meta::default()
    }
}

/// Keeps the real key at the gate, as joining does.
fn keep_at_gate() {
    crate::signin::private_dirs().unwrap();
    std::fs::write(path(&["keys", PLACEHOLDER]), REAL).unwrap();
}

/// What ran, word by word: every program a stand-in that says the box is running.
type Ran = Rc<RefCell<Vec<Vec<String>>>>;

fn box_running() -> (Ran, crate::run::Fake) {
    let ran: Ran = Rc::default();
    let log = Rc::clone(&ran);
    let fake: crate::run::Fake = Box::new(move |args, _| {
        log.borrow_mut()
            .push(args.iter().map(|a| (*a).to_string()).collect());
        if args.starts_with(&["docker", "inspect"]) {
            said("true\n")
        } else {
            Out::default()
        }
    });
    (ran, fake)
}

/// The agents the box was told to tidy, in each `openherd box tidy` that ran.
fn tidied(ran: &Ran) -> Vec<Vec<Gone>> {
    ran.borrow()
        .iter()
        .filter_map(|args| {
            let at = args.iter().position(|a| a == "tidy")?;
            (args.get(at - 1)? == "box").then(|| serde_json::from_str(&args[at + 1]).unwrap())
        })
        .collect()
}

/// Files the agent under left, as having left `ago`.
fn left_ago(meta: &Meta, ago: Duration) {
    std::fs::create_dir_all(path(&["agents", "left"])).unwrap();
    let file = left_file(&meta.name);
    std::fs::write(&file, serde_json::to_string(meta).unwrap()).unwrap();
    let when = SystemTime::now() - ago;
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn an_agent_that_leaves_takes_its_key_from_the_gate_and_gets_it_back_on_return() {
    with_state(|_| {
        let (_, fake) = box_running();
        with_fake(fake, || {
            let meta = agent("gone-agent-1");
            save_meta(&meta).unwrap();
            keep_at_gate();
            assert_eq!(agent_key(&meta).as_deref(), Some(REAL));
            forget(&meta).unwrap();
            assert!(
                !path(&["keys", PLACEHOLDER]).exists(),
                "the gate no longer has the key its placeholder stands for"
            );
            let left = left_meta("gone-agent-1").unwrap();
            assert_eq!(agent_key(&left), None);
            restore_key(&left).unwrap();
            assert_eq!(
                agent_key(&left).as_deref(),
                Some(REAL),
                "back in its project, its placeholder works again"
            );
        });
    });
}

#[test]
fn a_placeholder_another_agent_in_a_project_has_stays_at_the_gate() {
    with_state(|_| {
        let (_, fake) = box_running();
        with_fake(fake, || {
            save_meta(&agent("stays-here-2")).unwrap();
            let gone = agent("gone-agent-2");
            save_meta(&gone).unwrap();
            keep_at_gate();
            forget(&gone).unwrap();
            assert!(path(&["keys", PLACEHOLDER]).exists());
        });
    });
}

#[test]
fn a_while_after_an_agent_left_its_things_in_the_box_go_once() {
    with_state(|_| {
        let (ran, fake) = box_running();
        with_fake(fake, || {
            let old = agent("long-gone-3");
            left_ago(&old, KEEP + Duration::from_secs(60));
            left_ago(&agent("just-left-4"), Duration::from_secs(60));
            left_ago(&agent("coming-back-5"), KEEP * 2);
            left_ago(&agent("in-again-6"), KEEP * 2);
            save_meta(&agent("in-again-6")).unwrap(); // the same name, in a project again
            std::fs::create_dir_all(path(&["log"])).unwrap();
            let log = path(&["log", "long-gone-3-listen.log"]);
            std::fs::write(&log, "heard").unwrap();
            let when = std::fs::metadata(left_file("long-gone-3"))
                .unwrap()
                .modified()
                .unwrap();
            tidy(Some("coming-back-5"));
            let gone = Gone {
                folder: "/home/agent/openherd/long-gone-3".into(),
                session: old.session,
            };
            assert_eq!(tidied(&ran), vec![vec![gone]]);
            let record = left_meta("long-gone-3").unwrap();
            assert!(record.tidied && !log.exists());
            let now = std::fs::metadata(left_file("long-gone-3")).unwrap();
            assert_eq!(now.modified().unwrap(), when, "when it left stays");
            tidy(None);
            let again = tidied(&ran);
            assert_eq!(
                again.len(),
                2,
                "coming-back-5 is due now, long-gone-3 isn't"
            );
            assert_eq!(again[1].len(), 1);
            assert!(again[1][0].folder.ends_with("/coming-back-5"));
        });
    });
}

#[test]
fn starting_the_box_takes_the_keys_of_agents_that_left_from_the_gate() {
    with_state(|_| {
        let (ran, fake) = box_running();
        with_fake(fake, || {
            keep_at_gate();
            left_ago(&agent("left-before-7"), Duration::from_secs(60));
            tidy(None);
            assert!(!path(&["keys", PLACEHOLDER]).exists());
            assert!(tidied(&ran).is_empty(), "its folder stays a while");
        });
    });
}

#[test]
fn with_the_box_stopped_nothing_in_it_is_marked_gone() {
    with_state(|_| {
        with_fake(Box::new(|_, _| Out::default()), || {
            left_ago(&agent("long-gone-8"), KEEP * 2);
            tidy(None);
            assert!(!left_meta("long-gone-8").unwrap().tidied);
        });
    });
}

/// A window that said it was open once more as its agent left leaves a file: tidying removes it,
/// and the windows of agents still here stay.
#[test]
fn tidying_removes_the_window_files_of_agents_that_left() {
    with_state(|_| {
        with_fake(Box::new(|_, _| Out::default()), || {
            save_meta(&agent("still-here-9")).unwrap();
            left_ago(&agent("hasty-heron-26"), Duration::from_secs(60));
            let window = |name: &str| crate::listen::window_file(name);
            for name in ["still-here-9", "hasty-heron-26", "never-had-a-record"] {
                std::fs::write(window(name), "{}").unwrap();
            }
            tidy(None);
            assert!(window("still-here-9").exists());
            assert!(!window("hasty-heron-26").exists());
            assert!(!window("never-had-a-record").exists());
            assert!(left_meta("hasty-heron-26").is_some(), "its record stays");
        });
    });
}
