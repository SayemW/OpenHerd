//! Reopening agents' apps when the box's connections change: those that are idle at once, the
//! others by their listener once they are, none mid-step or with work in the background. And
//! restarting the box: which agents hear what it cut off.

use super::super::restart::{
    Reopened, after_restart, all_idle, before_restart, cut_off, reopen, reopen_all, reopen_file,
};
use super::{ASKS, BUSY, IDLE, RAN_OUT, boxed, in_test, meta};
use crate::agents::{Meta, save_meta};
use crate::paths::with_state;

/// An agent called `name`, its record saved.
fn saved(name: &str) -> Meta {
    let agent = Meta {
        name: name.into(),
        ..meta("https://openherd.example")
    };
    save_meta(&agent).unwrap();
    agent
}

#[test]
fn idle_agents_are_reopened_at_once_and_the_others_wait() {
    with_state(|_| {
        for name in ["asks", "busy", "idle", "off"] {
            saved(name);
        }
        let the_box = boxed(&[("asks", ASKS), ("busy", BUSY), ("idle", IDLE)]);
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(
            done,
            Reopened {
                now: vec!["idle".into()],
                later: vec!["asks".into(), "busy".into()],
                failed: Vec::new(),
            },
            "one that isn't running gets the change when it starts"
        );
        let the_box = the_box.lock().unwrap();
        let stopped = the_box.ran_with(&["tmux", "kill-session"]);
        assert_eq!(stopped.len(), 1, "none stopped mid-step");
        assert_eq!(stopped[0].last().map(String::as_str), Some("idle"));
        assert_eq!(the_box.ran_with(&["tmux", "new-session"]).len(), 1);
        assert!(the_box.typed().is_empty(), "nothing typed into any");
        let waits = |name: &str| reopen_file(name).exists();
        assert!(waits("asks") && waits("busy") && !waits("idle") && !waits("off"));
    });
}

/// Changing one agent's model reopens that one, and no other.
#[test]
fn one_agent_is_reopened_on_its_own() {
    with_state(|_| {
        let (busy, idle, off) = (saved("busy"), saved("idle"), saved("off"));
        saved("other");
        let the_box = boxed(&[("busy", BUSY), ("idle", IDLE), ("other", IDLE)]);
        let one = |agent: &Meta| in_test(&the_box, 0.0, || reopen(agent)).unwrap();
        assert_eq!(one(&idle), Some(true));
        assert_eq!(one(&busy), Some(false), "its listener does, once it's idle");
        assert_eq!(one(&off), None, "it reads its settings when it starts");
        let stopped = the_box.lock().unwrap().ran_with(&["tmux", "kill-session"]);
        assert_eq!(stopped.len(), 1);
        assert!(reopen_file("busy").exists() && !reopen_file("off").exists());
    });
}

/// `OpenCode` waits for its usage by itself, which looks like work, for hours: another model may
/// be what it needs, so it's reopened at once, and hears why it stopped.
#[test]
fn one_that_waits_for_its_usage_is_reopened_at_once() {
    with_state(|_| {
        let mut out = saved("out");
        out.agent = "opencode".into();
        save_meta(&out).unwrap();
        let the_box = boxed(&[("out", RAN_OUT)]);
        let done = in_test(&the_box, 0.0, || reopen(&out)).unwrap();
        assert_eq!(done, Some(true));
        let the_box = the_box.lock().unwrap();
        let new = the_box.ran_with(&["tmux", "new-session"]);
        let cfg = new[0].last().unwrap();
        assert!(cfg.contains("Your usage had run out"), "{cfg}");
    });
}

#[test]
fn an_agent_someone_types_in_waits() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        the_box.lock().unwrap().quiet = Some(5);
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(done.later, ["idle"]);
        assert!(
            the_box
                .lock()
                .unwrap()
                .ran_with(&["kill-session"])
                .is_empty()
        );
    });
}

#[test]
fn an_agent_that_doesnt_start_again_is_said_to() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        let shared = std::sync::Arc::clone(&the_box);
        let fake = Box::new(move |args: &[&str], _: Option<&str>| {
            if args.contains(&"new-session") {
                crate::run::Out {
                    code: 1,
                    stderr: "no server running".into(),
                    ..crate::run::Out::default()
                }
            } else {
                shared.lock().unwrap().answer(args)
            }
        });
        let done = crate::run::with_fake(fake, reopen_all);
        let why = "Couldn't start Claude Code in the box: no server running";
        assert_eq!(done.failed, [("idle".to_string(), why.to_string())]);
        assert!(
            !reopen_file("idle").exists(),
            "it was taken, not left for its listener"
        );
    });
}

/// The box's processes with `bg`'s terminal running `npm run dev` in the background, and `sleep
/// 280` left running in its folder.
fn background(name: &str) -> String {
    format!(
        "{name} 100\n<<ps>>\n100 50 100 openherd box session\n101 100 100 claude\n\
         110 101 110 /bin/bash -c eval 'npm run dev'\n111 110 110 npm run dev\n\
         300 1 300 sleep 280\n<<cwd>>\n300 /home/agent/openherd/{name}\n"
    )
}

#[test]
fn reopening_waits_for_work_in_the_background_and_not_for_what_outlives_it() {
    with_state(|_| {
        saved("bg");
        let the_box = boxed(&[("bg", IDLE)]);
        the_box.lock().unwrap().procs = background("bg");
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(done.later, ["bg"], "its background shell would stop");
        assert!(reopen_file("bg").exists(), "its listener reopens it later");
        let left = "bg 100\n<<ps>>\n100 50 100 openherd box session\n300 1 300 sleep 280\n\
                    <<cwd>>\n300 /home/agent/openherd/bg\n";
        the_box.lock().unwrap().procs = left.into();
        let done = in_test(&the_box, 0.0, reopen_all);
        assert_eq!(
            done.now,
            ["bg"],
            "what it left running goes on when its app reopens"
        );
    });
}

#[test]
fn the_note_says_what_the_restart_cut_off() {
    assert_eq!(cut_off(false, &[]), None, "nothing: no line to wake it for");
    let mid = cut_off(true, &[]).unwrap();
    assert!(mid.contains("in the middle of a step") && !mid.contains("Stopped"));
    let stopped = ["npm run dev".to_string(), "gh run watch 123".to_string()];
    let bg = cut_off(false, &stopped).unwrap();
    assert!(bg.ends_with(
        "restarted this terminal. The conversation and your home folder are as they were; /tmp is \
         empty. Stopped with it: npm run dev, gh run watch 123."
    ));
    assert!(
        cut_off(true, &stopped)
            .unwrap()
            .contains("step. The conversation")
    );
}

#[test]
fn only_agents_the_restart_cut_off_hear_of_it() {
    with_state(|_| {
        for name in ["bg", "busy", "idle", "off"] {
            saved(name);
        }
        let the_box = boxed(&[("bg", IDLE), ("busy", BUSY), ("idle", IDLE)]);
        the_box.lock().unwrap().procs = background("bg");
        let before = in_test(&the_box, 0.0, before_restart);
        assert!(!before.all_idle());
        // The box restarted: no terminal runs.
        the_box.lock().unwrap().screens.clear();
        in_test(&the_box, 0.0, || after_restart(&before)).unwrap();
        let first = |name: &str| {
            let the_box = the_box.lock().unwrap();
            let started = the_box.ran_with(&["new-session", name]);
            let cfg: serde_json::Value = serde_json::from_str(started[0].last().unwrap()).unwrap();
            cfg["text"].as_str().map(str::to_string)
        };
        assert_eq!(first("idle"), None, "idle: nothing to wake it for");
        assert!(first("busy").unwrap().contains("in the middle of a step"));
        let bg = first("bg").unwrap();
        assert!(
            bg.ends_with("Stopped with it: npm run dev, sleep 280."),
            "{bg}"
        );
        let starts = the_box.lock().unwrap().ran_with(&["new-session"]).len();
        assert_eq!(starts, 3, "one that didn't run stays so");
    });
}

#[test]
fn every_agent_idle_means_nothing_to_cut_off() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        assert!(in_test(&the_box, 0.0, all_idle));
        the_box.lock().unwrap().procs = background("idle");
        assert!(!in_test(&the_box, 0.0, all_idle), "work in the background");
        the_box.lock().unwrap().procs.clear();
        the_box.lock().unwrap().quiet = Some(5);
        assert!(!in_test(&the_box, 0.0, all_idle), "someone types in it");
    });
}

#[test]
fn agents_that_left_and_their_old_files_are_left_alone() {
    with_state(|_| {
        saved("live");
        saved("gone");
        let agents = crate::paths::path(&["agents"]);
        std::fs::create_dir_all(agents.join("left")).unwrap();
        std::fs::rename(agents.join("gone.json"), agents.join("left/gone.json")).unwrap();
        for stale in ["witty-saffron-30.lock", "zesty-fox-85.lock"] {
            std::fs::write(agents.join(stale), "").unwrap();
        }
        let the_box = boxed(&[("live", IDLE), ("gone", IDLE)]);
        assert!(
            !crate::listen::any_marked(),
            "an old lock isn't an agent starting"
        );
        let before = in_test(&the_box, 0.0, before_restart);
        assert!(before.all_idle());
        the_box.lock().unwrap().screens.clear();
        in_test(&the_box, 0.0, || after_restart(&before)).unwrap();
        let the_box = the_box.lock().unwrap();
        let started = the_box.ran_with(&["new-session"]);
        assert_eq!(started.len(), 1, "{started:?}");
        assert!(started[0].iter().any(|w| w == "live"));
        assert!(agents.join("left/gone.json").exists(), "its record stays");
    });
}

#[test]
fn a_terminal_that_still_runs_isnt_started_twice() {
    with_state(|_| {
        saved("idle");
        let the_box = boxed(&[("idle", IDLE)]);
        let before = in_test(&the_box, 0.0, before_restart);
        in_test(&the_box, 0.0, || after_restart(&before)).unwrap();
        assert!(
            the_box
                .lock()
                .unwrap()
                .ran_with(&["new-session"])
                .is_empty()
        );
    });
}
