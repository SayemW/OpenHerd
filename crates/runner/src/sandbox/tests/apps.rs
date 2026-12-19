//! The agents' apps in the box: only those that agents on this computer run.

use super::{agent, failed, recording, starts};
use crate::agents::{CLIS, save_meta};
use crate::paths::with_state;
use crate::run::{Fake, said, with_fake};
use crate::sandbox::apps::{ids, number, put_in, versions, wanted};
use crate::sandbox::image::FILES;

/// A stand-in for Docker whose image of the box has `apps`.
fn image_with(apps: &'static str) -> Fake {
    Box::new(move |_, _| said(apps))
}

#[test]
fn the_box_gets_the_apps_the_agents_here_run() {
    with_state(|_| {
        let next = |image, new, fresh| with_fake(image_with(image), || ids(&wanted(new, fresh)));
        assert_eq!(next("", Some("codex"), false), "codex", "the first agent's");
        save_meta(&agent("one", "codex")).unwrap();
        assert_eq!(next("codex", None, false), "codex");
        assert_eq!(next("codex", Some("claude"), false), "claude codex");
        // A sign-in with no agent yet keeps its app until an update.
        assert_eq!(next("grok codex", None, false), "codex grok");
        assert_eq!(next("grok codex", None, true), "codex");
    });
}

#[test]
fn each_app_is_named_with_its_version() {
    assert_eq!(number("2.1.34 (Claude Code)"), Some("2.1.34"));
    assert_eq!(number("codex-cli 0.178.0"), Some("0.178.0"));
    assert_eq!(number("v1.19.6"), Some("1.19.6"));
    assert_eq!(number("not found"), None);
    let (_, fake) = recording(|args| {
        let image = args.contains(&"inspect");
        said(if image {
            "claude codex opencode"
        } else {
            "2.1.34 (Claude Code)\n\n1.19.6\n"
        })
    });
    let lines = with_fake(fake, versions);
    assert_eq!(
        lines, "  Claude Code 2.1.34\n  OpenCode 1.19.6",
        "Codex said nothing"
    );
}

#[test]
fn an_app_the_running_box_lacks_is_installed_there_once() {
    let (ran, fake) = recording(|args| match args {
        [.., "test", "-e", "/opt/apps/antigravity"] => failed(""),
        _ => said(""),
    });
    with_fake(fake, || {
        put_in(&agent("one", "claude")).unwrap();
        put_in(&agent("two", "antigravity")).unwrap();
    });
    let installs: Vec<Vec<String>> = ran
        .borrow()
        .iter()
        .filter(|a| starts(a, &["docker", "exec", "-u", "root"]))
        .cloned()
        .collect();
    assert_eq!(installs.len(), 1, "the box has Claude Code already");
    assert!(installs[0].ends_with(&["install-apps".into(), "antigravity".into()]));
}

#[test]
fn an_app_that_cant_be_installed_stops_with_why() {
    let (_, fake) = recording(|_| failed("npm error network"));
    let e = with_fake(fake, || put_in(&agent("one", "codex"))).unwrap_err();
    let said = crate::fail::said(&e);
    assert!(said.contains("Codex") && said.contains("npm error network"));
}

#[test]
fn the_installer_knows_every_app() {
    let (_, script) = FILES.iter().find(|(n, _)| *n == "install-apps.sh").unwrap();
    for app in CLIS {
        assert!(script.contains(&format!("\n    {})", app.id)), "{}", app.id);
    }
    assert!(
        script.lines().any(|l| l == "marks=/opt/apps"),
        "where `has` looks"
    );
}
