//! The parts of the box a build shows, from what Docker writes.

use crate::sandbox::image::FILES;
use crate::sandbox::parts::{PARTS, part_of};

/// The place of the part called `name`.
fn named(name: &str) -> Option<usize> {
    PARTS.iter().position(|(_, n)| *n == name)
}

#[test]
fn each_step_of_the_dockerfile_that_takes_long_is_a_part() {
    let (_, dockerfile) = FILES.iter().find(|(n, _)| *n == "Dockerfile").unwrap();
    let joined = dockerfile.replace("\r\n", "\n").replace("\\\n", " ");
    let steps: Vec<&str> = joined.lines().filter(|l| !l.starts_with('#')).collect();
    let mut last = None;
    for (n, step) in steps.iter().enumerate() {
        // As Docker writes it, with BuildKit and without.
        let part = part_of(&format!("#{n} [ {n}/{}] {step}", steps.len()));
        assert_eq!(part, part_of(&format!("Step {n}/{} : {step}", steps.len())));
        let fetches = ["FROM ", "apt-get install", "npm install", "curl "];
        if fetches.iter().any(|f| step.contains(f)) && step.starts_with(['F', 'R']) {
            assert!(part.is_some(), "a part of its own: {step}");
        }
        if part.is_some() {
            assert!(part >= last, "in the order they're built: {step}");
            last = part;
        }
    }
    assert_eq!(last, Some(PARTS.len() - 1), "every part, to the last");
}

#[test]
fn only_a_step_that_starts_is_a_part() {
    let last = named("Putting the box together");
    assert!(last.is_some());
    assert_eq!(part_of("#24 exporting to image"), last);
    assert_eq!(part_of("#24 exporting layers 12.1s done"), None);
    for line in [
        "#7 12.34 Get:1 http://deb.debian.org build-essential",
        "#7 DONE 35.2s",
        "#7 CACHED",
        "#1 [internal] load build definition from Dockerfile",
        "#0 building with \"colima\" instance using docker driver",
        " > [3/17] RUN playwright install:",
        "",
    ] {
        assert_eq!(part_of(line), None, "{line}");
    }
}
