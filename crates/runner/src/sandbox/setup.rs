//! What agents set up in the box beyond their folders, set up again in a new box. A new box
//! (an update makes one) keeps its home and the agents' folders, and nothing else: what agents
//! installed elsewhere goes. `~/box-setup.sh`, which agents may keep (they're admin in the box),
//! runs again then, as the agent, before any agent starts, its output in `~/box-setup.log`. A new
//! box has no package lists, as the one it was written in had: they're fetched first. One that
//! fails, or runs past [`MOST`], is said, and the box goes on.

use crate::run::{Out, in_box};
use crate::ui;

/// The agents' setup, in the box's home.
const SCRIPT: &str = "box-setup.sh";
/// How long it may run.
const MOST: &str = "15m";
/// The box's home.
const HOME: &str = "/home/agent";

/// Runs `~/box-setup.sh` in the new box, if there is one, and says how it went.
pub(super) fn rerun() {
    if !in_box(&["test", "-f", SCRIPT], Some(HOME)).ok() {
        return;
    }
    let step = ui::step(&format!(
        "Running ~/{SCRIPT}, what your agents installed, in the new box"
    ));
    let script = format!(
        "sudo apt-get update >box-setup.log 2>&1; \
         timeout {MOST} bash {SCRIPT} >>box-setup.log 2>&1; echo $?"
    );
    match said(&in_box(&["bash", "-c", &script], Some(HOME))) {
        Ok(went) => step.done_as(&went),
        Err(why) => {
            drop(step);
            ui::say(&why);
        }
    }
}

/// How it went, for the person: from its exit code, which the run's last line is. An `Err` when
/// it didn't do it all.
pub(super) fn said(out: &Out) -> Result<String, String> {
    let code = out.stdout.trim().lines().last().unwrap_or("");
    Err(match code {
        "0" => {
            return Ok(format!(
                "~/{SCRIPT} ran: what your agents installed is back"
            ));
        }
        // `timeout`'s own code for a program it stopped.
        "124" => format!(
            "~/{SCRIPT} ran past {MOST} and was stopped. ~/box-setup.log in the box has what it \
             did; the box goes on."
        ),
        "" => format!(
            "~/{SCRIPT} couldn't run: {}. The box goes on.",
            crate::run::last_chars(&out.stderr, 200)
        ),
        code => format!(
            "~/{SCRIPT} ended with {code}. ~/box-setup.log in the box says why; the box goes on."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::{said as ran, with_fake};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn it_says_how_the_agents_setup_went() {
        assert!(said(&ran("0\n")).unwrap().contains("is back"));
        assert!(said(&ran("124\n")).unwrap_err().contains("stopped"));
        let failed = said(&ran("some output\n100\n")).unwrap_err();
        assert!(failed.contains("ended with 100"));
        let none = Out {
            code: 1,
            stderr: "Error response from daemon: container not running".into(),
            ..Out::default()
        };
        assert!(said(&none).unwrap_err().contains("container not running"));
    }

    #[test]
    fn it_runs_only_when_the_agents_keep_one_as_the_agent_in_its_home_with_a_limit() {
        for kept in [false, true] {
            let runs = Rc::new(RefCell::new(Vec::new()));
            let seen = Rc::clone(&runs);
            with_fake(
                Box::new(move |args, _| {
                    seen.borrow_mut().push(args.join(" "));
                    let test = args.contains(&"test");
                    Out {
                        code: i32::from(test && !kept),
                        stdout: if test { String::new() } else { "0\n".into() },
                        ..Out::default()
                    }
                }),
                rerun,
            );
            let runs = runs.borrow();
            assert_eq!(runs.len(), if kept { 2 } else { 1 }, "{runs:?}");
            assert!(runs[0].starts_with("docker exec -u agent -w /home/agent openherd-box test"));
            if kept {
                let (lists, setup) = runs[1].split_once("; ").unwrap();
                assert!(lists.ends_with("sudo apt-get update >box-setup.log 2>&1"));
                assert!(setup.starts_with("timeout 15m bash box-setup.sh >>box-setup.log"));
            }
        }
    }
}
