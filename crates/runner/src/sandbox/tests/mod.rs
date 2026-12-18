//! The box and the gate, with no Docker and nothing sent anywhere: a stand-in answers for every
//! program, and each test has a state folder of its own.
//!
//! Ported from `runner/tests/mcp_check.py`, and the box's and Docker's parts of
//! `windows_check.py`, `listener_check.py` and `github_check.py`.

mod boxes;
mod doctor;
mod image;
mod inside;
mod launch;
mod users;

use std::cell::RefCell;
use std::rc::Rc;

use crate::agents::Meta;
use crate::run::{BOX, Fake, Out, said};

/// OpenHerd's MCP server, made up.
const URL: &str = "https://openherd.example/mcp";
/// An agent's placeholder key, as its folder holds it.
const PLACEHOLDER: &str = "herd_gate_abababababababababababababababab";
/// A made-up real key: never printed.
const KEY: &str = "herd_kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";

/// What the stand-in ran, word by word, in order.
type Ran = Rc<RefCell<Vec<Vec<String>>>>;

/// A stand-in for every program that keeps what ran and answers as `answer` says.
fn recording(answer: impl Fn(&[&str]) -> Out + 'static) -> (Ran, Fake) {
    let ran: Ran = Rc::default();
    let log = Rc::clone(&ran);
    let fake: Fake = Box::new(move |args, _| {
        log.borrow_mut()
            .push(args.iter().map(|a| (*a).to_string()).collect());
        answer(args)
    });
    (ran, fake)
}

/// A program that failed, saying `stderr`.
fn failed(stderr: &str) -> Out {
    Out {
        code: 1,
        stdout: String::new(),
        stderr: stderr.to_string(),
    }
}

/// A command run in the box: its folder (`-w`), if given, and its words.
type BoxCmd = (Option<String>, Vec<String>);

/// What a command run in the box was: who ran it (`-u`), its folder (`-w`), if given, and its
/// words.
fn in_box_parts(args: &[String]) -> Option<(String, Option<String>, Vec<String>)> {
    let rest = args.strip_prefix(&["docker", "exec"].map(String::from))?;
    let at = rest.iter().position(|a| a == BOX)?;
    let (opts, words) = (&rest[..at], &rest[at + 1..]);
    let value = |flag: &str| {
        let i = opts.iter().position(|o| o == flag)?;
        opts.get(i + 1).cloned()
    };
    Some((value("-u")?, value("-w"), words.to_vec()))
}

/// What a command run in the box was: its folder (`-w`), if given, and its words.
fn in_box_cmd(args: &[String]) -> Option<BoxCmd> {
    let (_, cwd, words) = in_box_parts(args)?;
    Some((cwd, words))
}

/// Who each command run in the box ran as, in order.
fn box_users(ran: &Ran) -> Vec<String> {
    ran.borrow()
        .iter()
        .filter_map(|a| in_box_parts(a))
        .map(|(user, _, _)| user)
        .collect()
}

/// The commands run in the box, in order, with their folders.
fn box_cmds(ran: &Ran) -> Vec<BoxCmd> {
    ran.borrow().iter().filter_map(|a| in_box_cmd(a)).collect()
}

/// Whether `args` start with `words`.
fn starts(args: &[String], words: &[&str]) -> bool {
    args.len() >= words.len() && args.iter().zip(words).all(|(a, w)| a == w)
}

/// An agent, as `launch` gets it.
fn agent(name: &str, cli: &str) -> Meta {
    Meta {
        name: name.into(),
        agent: cli.into(),
        project: "p".into(),
        site: "https://openherd.example".into(),
        session: "s".into(),
        ..Meta::default()
    }
}

#[test]
fn a_box_command_is_read_back() {
    let (ran, fake) = recording(|_| said(""));
    crate::run::with_fake(fake, || {
        crate::run::in_box(&["tmux", "ls"], Some("/w"));
    });
    assert_eq!(
        box_cmds(&ran),
        vec![(Some("/w".into()), vec!["tmux".into(), "ls".into()])]
    );
}
