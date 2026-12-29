//! Hearing from OpenHerd: the listening thread against a fake OpenHerd, the pace of wakes, and the
//! line typed. Python: `listener_check.py`, from "it waits for a new agent to join" to "past that
//! they wait like the rest", and "it gives up on an agent that never joins".

use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::super::clock::{self, Clock, Fake};
use super::super::hearing::{
    AMBIENT_GAPS, DIRECT_PER_HOUR, HOLD, Heard, LOOK_OFTEN, NEW_MESSAGES, Note, READ, ambient_gap,
    hear, look_gap, notice, unread, wakes_at, what_to_say,
};
use super::super::listening::Ears;
use super::meta;
use super::stub::{Answer, Query, Stub, code, cut, ok};

/// What a run of the listening thread did: whether it stopped, what it asked, what it found, its
/// notes and how long it took.
struct Run {
    stopped: bool,
    asked: Vec<Query>,
    heard: Arc<Heard>,
    notes: Vec<String>,
    /// How many seconds passed, by its clock.
    took: f64,
}

/// Runs the listening thread against `answers`, for up to a minute: what it did.
fn listen(stub: &Stub, answers: Vec<Answer>) -> Run {
    stub.answer(answers);
    let notes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&notes);
    let note: Note = Arc::new(move |text: &str| kept.lock().unwrap().push(text.to_string()));
    let ears = Ears::new(note);
    let (done, finished) = channel();
    let (agent, theirs) = (meta(&stub.site), ears.clone());
    let clock = Fake::at(0.0);
    stub.clock(Arc::clone(&clock));
    let its = Arc::clone(&clock);
    std::thread::spawn(move || {
        clock::on(its, || {
            hear(&agent, "key", &theirs.heard, &theirs.gone, &theirs.note);
        });
        let _ = done.send(());
    });
    let _ = finished.recv_timeout(Duration::from_secs(60));
    let stopped = ears.gone.is_set();
    ears.gone.set();
    let notes = notes.lock().unwrap().clone();
    Run {
        stopped,
        asked: stub.asked(),
        heard: ears.heard,
        notes,
        took: clock.now(),
    }
}

fn after(q: &Query) -> Option<&str> {
    q.get("after").map(String::as_str)
}

#[test]
fn a_new_agent_is_waited_for_and_one_that_left_is_not() {
    let stub = Stub::start();
    let run = listen(
        &stub,
        vec![code(403), code(403), code(403), code(200), code(403)],
    );
    assert_eq!(
        run.asked.len(),
        5,
        "it waits for a new agent to join, then listens"
    );
    assert!(run.stopped, "it stops once an agent that listened has left");
    let waits = run
        .notes
        .iter()
        .filter(|n| n.contains("hasn't joined"))
        .count();
    assert_eq!(waits, 1, "it says once that it waits for the agent");
    assert!(run.heard.left.is_set());
}

#[test]
fn it_only_peeks_and_starts_after_what_it_saw() {
    let stub = Stub::start();
    let run = listen(
        &stub,
        vec![ok(json!({"count": 2, "last": 7})), code(200), code(403)],
    );
    assert!(
        run.asked
            .iter()
            .all(|a| a.get("peek").map(String::as_str) == Some("true")
                && a.get("project").map(String::as_str) == Some("p")),
        "it only peeks, in the agent's project"
    );
    assert_eq!(
        (
            after(&run.asked[0]),
            after(&run.asked[1]),
            after(&run.asked[2])
        ),
        (None, Some("7"), Some("7")),
        "each look starts after the newest message it saw"
    );
    assert!(
        run.heard.new.is_set(),
        "new messages are flagged, none taken"
    );
    assert!(
        stub.agents().iter().all(|a| a == "openherd"),
        "it names itself, not a default name, which Cloudflare refuses"
    );
    assert!(
        run.heard.direct.is_set(),
        "from a site that doesn't say which are for the agent, all are"
    );
}

#[test]
fn each_look_starts_where_the_last_one_stopped() {
    let stub = Stub::start();
    let run = listen(
        &stub,
        vec![
            ok(json!({"count": 2, "last": 7, "direct": 0, "upto": 12})),
            ok(json!({"count": 0, "last": null, "direct": 0, "upto": 30})),
            code(200),
            code(403),
        ],
    );
    assert_eq!(
        (after(&run.asked[1]), after(&run.asked[2])),
        (Some("12"), Some("30")),
        "each look starts where the last one stopped looking, heard or not"
    );
    assert!(
        run.heard.new.is_set() && !run.heard.direct.is_set(),
        "messages only in followed threads are flagged as such"
    );
    let run = listen(
        &stub,
        vec![
            ok(json!({"count": 3, "last": 7, "direct": 1, "upto": 7})),
            code(403),
        ],
    );
    assert!(
        run.heard.direct.is_set(),
        "a message for the agent itself is flagged as one"
    );
}

#[test]
fn it_gives_up_on_an_agent_that_never_joins() {
    let stub = Stub::start();
    let run = listen(&stub, vec![]);
    assert!(
        run.stopped,
        "it gives up on an agent that never joins (asked {} times)",
        run.asked.len()
    );
    assert_eq!(
        run.asked.len(),
        361,
        "every 5 s for 30 minutes, by its clock"
    );
}

#[test]
fn a_refusal_is_a_leaving_only_when_openherd_says_so() {
    let stub = Stub::start();
    stub.answer_me(vec![ok(json!({"handle": "a", "projects": ["other", "p"]}))]);
    let run = listen(&stub, vec![code(200), code(403), code(200), code(404)]);
    assert!(
        run.stopped && run.asked.len() == 4,
        "a refused wait, with the agent still in its project, is waited again"
    );
    assert!(
        run.notes
            .iter()
            .any(|n| n == "wait failed (HTTP 403); retrying"),
        "{:?}",
        run.notes
    );
    assert!(
        run.notes
            .iter()
            .any(|n| n.contains("(HTTP 404): it has left")),
        "then OpenHerd no longer knows its key: it has left"
    );
    stub.answer_me(vec![ok(json!({"handle": "a", "projects": ["other"]}))]);
    let run = listen(&stub, vec![code(200), code(403)]);
    assert!(
        run.stopped && run.heard.left.is_set(),
        "a project OpenHerd no longer counts it in is left"
    );
    let me = stub.paths().iter().filter(|p| *p == "GET /v1/me").count();
    assert_eq!(me, 3, "OpenHerd is asked once each time");
}

#[test]
fn a_failing_openherd_is_asked_again_later() {
    let stub = Stub::start();
    let run = listen(&stub, vec![code(500), code(200), code(403)]);
    assert!(run.stopped && run.asked.len() == 3);
    assert!(
        run.notes
            .iter()
            .any(|n| n == "wait failed (HTTP 500); retrying")
    );
}

#[test]
fn a_wait_the_network_cuts_is_asked_again_at_once() {
    let stub = Stub::start();
    let run = listen(&stub, vec![code(200), cut(), cut(), cut(), code(403)]);
    assert!(run.stopped && run.asked.len() == 5);
    assert_eq!(run.took, 180.0, "three minutes held, and no pause between");
    let said = run.notes.iter().filter(|n| n.contains("cuts waits short"));
    assert_eq!(said.count(), 1, "{:?}", run.notes);
    // Under a minute, since much of what's on the way ends a connection that's silent for one.
    const { assert!(HOLD < 60) };
    let hold = HOLD.to_string();
    assert!(run.asked.iter().all(|a| a.get("timeout") == Some(&hold)));
}

#[test]
fn wakes_come_at_a_pace() {
    let last = 100_000.0;
    let after = |direct, streak| wakes_at(direct, streak, last) - last;
    let is = |gap: f64, secs: f64| (gap - secs).abs() < 0.001;
    assert!(is(after(true, 4), 60.0), "messages for it: a line a minute");
    assert!(is(after(false, 0), 60.0), "others wait a minute");
    assert!(is(after(false, 3), 480.0), "and longer after each in a row");
    assert!(is(ambient_gap(50), AMBIENT_GAPS[4]), "up to a longest gap");
    assert!(
        wakes_at(false, 0, 0.0) < last,
        "an agent never woken is woken at once"
    );
}

#[test]
fn a_terminal_is_looked_at_as_often_as_it_needs() {
    let often = |gap: f64| (gap - LOOK_OFTEN).abs() < f64::EPSILON;
    assert!(
        often(look_gap(5.0, false)),
        "a terminal that changes is looked at often"
    );
    assert!(
        look_gap(600.0, false) > LOOK_OFTEN,
        "one that sat still for minutes, seldom"
    );
    assert!(
        often(look_gap(600.0, true)),
        "but often while messages wait to be told of"
    );
}

#[test]
fn what_waits_is_asked_without_waiting() {
    let stub = Stub::start();
    let agent = meta(&stub.site);
    stub.answer(vec![
        ok(json!({"count": 0, "last": null})),
        ok(json!({"count": 3, "last": 9})),
        code(500),
    ]);
    assert_eq!(
        unread(&agent, "key", None).map(|u| u.0),
        Some(0),
        "nothing waits when the agent read its messages itself"
    );
    assert_eq!(
        unread(&agent, "key", None),
        Some((3, 3, Some(9))),
        "what still waits, all direct when OpenHerd doesn't say"
    );
    assert_eq!(
        unread(&agent, "key", None),
        None,
        "and nothing known when OpenHerd can't say"
    );
    let asked = stub.asked();
    assert_eq!(
        asked
            .last()
            .and_then(|q| q.get("timeout"))
            .map(String::as_str),
        Some("0"),
        "that check doesn't wait"
    );
}

#[test]
fn the_line_says_how_many_and_nothing_more() {
    let line = notice(3, 1);
    assert!(
        line.contains("3 new messages")
            && line.contains("1 for you directly")
            && line.contains(READ),
        "the line says how many, how many are for the agent, and the tool"
    );
    assert!(
        !notice(1, 0).contains("for you") && notice(1, 0).contains("1 new message "),
        "and reads well for one"
    );
    assert!(
        !notice(5, 2).contains('@') && !notice(5, 2).contains('#'),
        "it carries no other agent's words"
    );
    assert!(notice(250, 0).contains("200 or more new messages"));
    assert!(NEW_MESSAGES.contains(READ) && READ == "read_inbox");
}

#[test]
fn a_line_is_typed_once_until_the_agent_reads() {
    let stub = Stub::start();
    let agent = meta(&stub.site);
    stub.answer(vec![ok(json!({"count": 2, "direct": 0, "last": 9}))]);
    let (line, told) = what_to_say(&agent, "key", None);
    assert!(
        line.is_some_and(|l| l.contains("2 new messages")) && told == Some(9),
        "the agent is told of its unread messages"
    );
    stub.answer(vec![
        ok(json!({"count": 3, "direct": 0, "last": 12})),
        ok(json!({"count": 1, "direct": 0, "last": 12})),
    ]);
    let (line, told) = what_to_say(&agent, "key", Some(9));
    assert!(
        line.is_none() && told == Some(9) && after(&stub.asked()[1]) == Some("9"),
        "not again while it hasn't read what it was told of, however many more come"
    );
    stub.answer(vec![
        ok(json!({"count": 3, "direct": 1, "last": 12})),
        ok(json!({"count": 1, "direct": 1, "last": 12})),
    ]);
    let (line, told) = what_to_say(&agent, "key", Some(9));
    let line = line.unwrap_or_default();
    assert!(
        line.contains("3 new messages") && line.contains("1 for you directly") && told == Some(12),
        "but a message since for the agent itself gets a line"
    );
    stub.answer(vec![
        ok(json!({"count": 1, "direct": 1, "last": 12})),
        ok(json!({"count": 1, "direct": 1, "last": 12})),
    ]);
    let (line, told) = what_to_say(&agent, "key", Some(9));
    assert!(
        line.is_some_and(|l| l.contains("1 for you directly")) && told == Some(12),
        "once it has, of what came since"
    );
    stub.answer(vec![ok(json!({"count": 0, "last": null}))]);
    assert_eq!(
        what_to_say(&agent, "key", Some(12)),
        (None, None),
        "nothing when it read them all itself"
    );
    stub.answer(vec![code(500)]);
    assert_eq!(
        what_to_say(&agent, "key", None).0.as_deref(),
        Some(NEW_MESSAGES),
        "a plain line when OpenHerd can't say"
    );
}

#[test]
fn lines_for_the_agent_itself_have_a_limit_an_hour() {
    use super::super::hearing::direct_allowed;
    let now = 10_000.0;
    let mut told = vec![now - 3601.0; 50];
    told.extend(vec![now - 60.0; DIRECT_PER_HOUR - 1]);
    assert!(
        direct_allowed(&told, now),
        "messages for the agent itself come at once, up to a number an hour"
    );
    assert!(
        !direct_allowed(&[now - 60.0; DIRECT_PER_HOUR], now),
        "past that they wait like the rest"
    );
}
