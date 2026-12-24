//! The box with this computer's graphics cards: it gets them as it starts, and starts without them
//! when Docker doesn't share them.

use super::boxes::{docker, ready};
use super::{Ran, agent, failed, recording, starts};
use crate::run::{Fake, said, with_fake};
use crate::sandbox::doctor::graphics;
use crate::sandbox::up::up;

/// Docker as [`docker`] stands in for it, whose Linux lists these `devices`, and whose box starts
/// only if `shares` or if it asks for no card.
fn with_cards(hash: String, devices: &'static str, shares: bool) -> (Ran, Fake) {
    let (_, rest) = docker(hash, false, String::new());
    recording(move |args| {
        if args.contains(&"/dev:/there:ro") {
            return said(devices);
        }
        let card = args.contains(&"--device") || args.contains(&"--gpus");
        if card && !shares {
            return failed("Error response from daemon: no known GPU vendor found");
        }
        rest(args, None)
    })
}

/// How the box was started, each time.
fn box_runs(ran: &Ran) -> Vec<Vec<String>> {
    let start = ["docker", "run", "-d", "--init", "--name", "openherd-box"];
    ran.borrow()
        .iter()
        .filter(|a| starts(a, &start))
        .cloned()
        .collect()
}

#[test]
fn the_box_gets_the_card_and_nothing_else_of_the_computers_devices() {
    ready(|_, want| {
        let (ran, fake) = with_cards(want, "/dev/dxg 0 \n", true);
        with_fake(fake, || up(Some(&agent("one", "claude")), false)).unwrap();
        let runs = box_runs(&ran);
        assert_eq!(runs.len(), 1);
        let devices: Vec<&String> = runs[0]
            .windows(2)
            .filter(|w| w[0] == "--device")
            .map(|w| &w[1])
            .collect();
        assert_eq!(devices, ["/dev/dxg"]);
        assert!(!runs[0].contains(&"--privileged".to_string()));
        // What looks for the cards can open none, and reaches nothing.
        let ran = ran.borrow();
        let look = ran
            .iter()
            .find(|a| a.contains(&"/dev:/there:ro".to_string()))
            .unwrap();
        for limits in [["--network", "none"], ["--cap-drop", "ALL"]] {
            assert!(look.windows(2).any(|w| w == limits), "{look:?}");
        }
    });
}

#[test]
fn a_card_docker_doesnt_share_leaves_a_box_without_it() {
    ready(|_, want| {
        let (ran, fake) = with_cards(want, "/dev/nvidiactl 0 \n", false);
        with_fake(fake, || up(Some(&agent("one", "claude")), false)).unwrap();
        let runs = box_runs(&ran);
        assert_eq!(runs.len(), 2);
        assert!(runs[0].contains(&"--gpus".to_string()));
        assert!(!runs[1].contains(&"--gpus".to_string()));
        // The one that was made and didn't start is gone first, as its name is taken.
        let ran = ran.borrow();
        let first = ran.iter().position(|a| *a == runs[0]).unwrap();
        assert!(starts(
            &ran[first + 1],
            &["docker", "rm", "-f", "openherd-box"]
        ));
    });
}

#[test]
fn doctor_names_the_card_in_the_box_and_looks_for_one_only_when_it_has_none() {
    let has = |names: &'static str| {
        let (ran, fake) =
            recording(move |args| said(if args.contains(&"exec") { names } else { "" }));
        with_fake(fake, graphics);
        ran.borrow().len() > 1
    };
    assert!(!has("NVIDIA GeForce RTX 3070 Laptop GPU\n"));
    assert!(has(""));
}
