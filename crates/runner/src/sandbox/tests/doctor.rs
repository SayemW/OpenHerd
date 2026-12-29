//! `openherd doctor`: Docker, and the running box's checks.

use super::{failed, recording};
use crate::paths::{now, path, with_state};
use crate::run::{Out, said, with_fake};
use crate::sandbox::docker::{
    Host, Mac, docker_problem, installed, mac_starter, may_use_docker, need_docker, problem,
    running,
};
use crate::sandbox::doctor::{
    CODEX_LOGIN_EXPIRED, CODEX_OWN_EXPIRED, Checks, box_checks, codex_check, doctor, ready,
};
use crate::signin::CodexFrom;

#[test]
fn docker_says_what_to_do_when_it_isnt_there_may_not_be_used_or_doesnt_run() {
    let none = Out::default();
    assert_eq!(
        problem(false, &none, Host::Linux).unwrap(),
        "Docker isn't installed: run: curl -fsSL https://get.docker.com | sh, start it, and try again."
    );
    // Elsewhere, OpenHerd's installer sets Docker up.
    let mac = problem(false, &none, Host::Mac).unwrap();
    assert!(mac.contains("run.sh"), "{mac}");
    let windows = problem(false, &none, Host::Windows).unwrap();
    assert!(windows.contains("run.ps1"), "{windows}");
    let denied = failed("permission denied while trying to connect to the Docker daemon socket");
    assert!(
        problem(true, &denied, Host::Linux)
            .unwrap()
            .contains("sudo usermod -aG docker $USER")
    );
    let desktop_denied = failed("open //./pipe/docker_engine: Access is denied.");
    let desktop_denied = problem(true, &desktop_denied, Host::Windows).unwrap();
    assert!(desktop_denied.contains("docker-users"), "{desktop_denied}");
    let off = failed("Cannot connect to the Docker daemon");
    assert_eq!(
        problem(true, &off, Host::Linux).unwrap(),
        "Docker isn't running. Start it (sudo systemctl start docker) and try again."
    );
    for (host, start) in [
        (Host::Mac, "colima start"),
        (Host::Windows, "Docker Desktop"),
        (Host::Wsl, "run.ps1"),
    ] {
        let said = problem(true, &off, host).unwrap();
        // "isn't running" is what has the runner start it.
        assert!(
            said.contains("isn't running") && said.contains(start),
            "{said}"
        );
    }
    assert_eq!(problem(true, &said("ok"), Host::Linux), None);
}

#[test]
fn a_command_that_needs_docker_goes_on_with_it_and_stops_with_what_to_do_without() {
    let with = |info: Out| -> crate::run::Fake { Box::new(move |_, _| info.clone()) };
    assert!(with_fake(with(said("ok")), need_docker).is_ok());
    // One the person may not use isn't one to start. (Where there's no Docker, it says that.)
    // Nor does it say that anything there stopped, as an app's sandbox would have it.
    let denied = failed("permission denied while trying to connect");
    let why = with_fake(with(denied.clone()), docker_problem).unwrap();
    let stopped = with_fake(with(denied.clone()), need_docker).unwrap_err();
    assert_eq!(stopped.to_string(), why);
    if installed() {
        let stopped = with_fake(with(denied), may_use_docker).unwrap_err();
        assert!(stopped.to_string().contains("outside that sandbox"));
    }
    let off = failed("Cannot connect to the Docker daemon");
    assert!(with_fake(with(off), may_use_docker).is_ok());
}

#[test]
fn openherds_docker_in_wsl_that_doesnt_run_says_what_wsl_said() {
    let missing = failed("There is no distribution with the supplied name.");
    let said = problem(true, &missing, Host::Wsl).unwrap();
    assert!(said.contains("There is no distribution"), "{said}");
}

#[test]
fn a_mac_starts_the_docker_its_docker_command_uses_else_openherds_own_colima() {
    let ours = std::path::Path::new("/Users/me/.openherd/docker/bin/colima");
    let mac = |context, ours, desktop, colima| Mac {
        context,
        ours,
        desktop,
        colima,
    };
    let start = |m: Mac| mac_starter(&m).map(|w| w.join(" "));
    let ours_start = Some("/Users/me/.openherd/docker/bin/colima start".to_string());
    let desktop = Some("open -a Docker".to_string());
    // Set to use Colima (after a restart, say), with Docker Desktop installed too.
    assert_eq!(start(mac("colima", Some(ours), true, true)), ours_start);
    assert_eq!(
        start(mac("colima", None, true, true)),
        Some("colima start".into())
    );
    // Set to use Docker Desktop.
    assert_eq!(start(mac("desktop-linux", Some(ours), true, true)), desktop);
    // Neither (Colima, stopping, takes its context away): OpenHerd's own Colima first.
    assert_eq!(start(mac("default", Some(ours), true, false)), ours_start);
    assert_eq!(start(mac("default", None, true, true)), desktop);
    assert_eq!(
        start(mac("default", None, false, true)),
        Some("colima start".into())
    );
    assert_eq!(start(mac("default", None, false, false)), None);
}

#[test]
fn doctor_stops_at_docker_that_doesnt_run() {
    with_state(|_| {
        let (ran, fake) = recording(|_| failed("Cannot connect to the Docker daemon"));
        assert_eq!(with_fake(fake, doctor), 1);
        assert_eq!(ran.borrow().len(), 1, "nothing after docker info");
    });
}

/// An expired Codex sign-in is a problem only where the gate can't refresh it: the person's own
/// Codex refreshes theirs as it's used, and the gate refreshes the one `openherd login codex` made.
#[test]
fn an_expired_codex_sign_in_says_who_refreshes_it() {
    let good = |exp: f64, from| {
        let mut c = Checks { good: true };
        codex_check(&mut c, exp, from);
        c.good
    };
    assert!(good(now() + 3600.0, CodexFrom::Own) && good(now() + 3600.0, CodexFrom::Login));
    assert!(
        !good(now() - 10.0, CodexFrom::Own),
        "their own: they use Codex"
    );
    assert!(
        good(now() - 10.0, CodexFrom::Login),
        "the gate refreshes it"
    );
    assert!(CODEX_OWN_EXPIRED.contains("use Codex on this computer"));
    assert!(
        CODEX_LOGIN_EXPIRED.contains("the gate refreshes it")
            && CODEX_LOGIN_EXPIRED.contains("run `openherd login codex`")
            && !CODEX_LOGIN_EXPIRED.contains("this computer")
    );
}

/// An app the person is signed in to isn't ready once an agent's terminal shows its usage has run
/// out: doctor names the agent, and when the app says it comes back.
#[test]
fn an_app_whose_usage_ran_out_isnt_ready() {
    assert_eq!(
        ready(" (free models)", None),
        (true, "ready (free models)".into())
    );
    let when = ": \"retrying in 1h 12m\"".to_string();
    assert_eq!(
        ready(" (free models)", Some(("calm-kiwi-58", when))),
        (
            false,
            "signed in (free models), but calm-kiwi-58's terminal shows its usage has run out: \
             \"retrying in 1h 12m\""
                .into()
        )
    );
}

#[test]
fn a_container_runs_when_docker_says_so() {
    let yes = Box::new(|_: &[&str], _: Option<&str>| said("true\n"));
    assert!(with_fake(yes, || running("openherd-box")));
    let no = Box::new(|_: &[&str], _: Option<&str>| failed("No such object"));
    assert!(!with_fake(no, || running("openherd-box")));
}

/// A stand-in for a running box: on `nets` (the box's networks, as Docker's JSON), with `env`,
/// a home that holds `home`, and the gate answering `health` and `host` for OpenHerd and this
/// computer.
fn a_box(nets: &'static str, env: &'static str, home: &'static str) -> crate::run::Fake {
    Box::new(move |args, _| {
        let line = args.join(" ");
        let says = if line.contains(".NetworkSettings.Networks") && line.ends_with("openherd-box") {
            nets
        } else if line.contains(".NetworkSettings.Networks") {
            r#"{"openherd-out":{},"openherd-net":{}}"#
        } else if line.contains("{{.Internal}} {{index .Options") {
            "true true\n"
        } else if line.contains(".Config.Env") {
            env
        } else if line.contains("cat ~/.codex/auth.json") {
            home
        } else if line.ends_with("/health") {
            "200"
        } else if line.ends_with("host.docker.internal") {
            "403"
        } else {
            ""
        };
        said(says)
    })
}

/// Whether the running box's checks were all good.
fn box_good(fake: crate::run::Fake) -> bool {
    let mut c = Checks { good: true };
    with_fake(fake, || box_checks(&mut c));
    c.good
}

#[test]
fn a_box_with_its_one_network_no_key_and_the_gate_working_is_good() {
    with_state(|_| {
        assert!(box_good(a_box(
            r#"{"openherd-net":{}}"#,
            "[\"HOME=/home/agent\"]",
            "{}"
        )));
        assert!(
            !box_good(a_box(r#"{"openherd-net":{},"bridge":{}}"#, "[]", "{}")),
            "a route out"
        );
    });
}

#[test]
fn a_box_network_with_an_address_on_this_computer_is_found() {
    with_state(|_| {
        let base = a_box(r#"{"openherd-net":{}}"#, "[]", "{}");
        let addressed: crate::run::Fake = Box::new(move |args, input| {
            if args.iter().any(|a| a.contains("{{.Internal}}")) {
                said("true <no value>\n")
            } else {
                base(args, input)
            }
        });
        assert!(!box_good(addressed));
    });
}

#[test]
fn a_real_key_in_the_box_is_found() {
    with_state(|_| {
        std::fs::create_dir_all(path(&["secrets"])).unwrap();
        std::fs::write(
            path(&["secrets", "claude_oauth_token"]),
            "sk-ant-oat01-realrealreal\n",
        )
        .unwrap();
        let nets = r#"{"openherd-net":{}}"#;
        assert!(box_good(a_box(
            nets,
            "[\"A=sk-ant-oat01-placeholder\"]",
            "{}"
        )));
        assert!(!box_good(a_box(
            nets,
            "[\"CLAUDE_CODE_OAUTH_TOKEN=sk-ant-oat01-realrealreal\"]",
            "{}"
        )));
        assert!(!box_good(a_box(
            nets,
            "[]",
            "{\"token\":\"sk-ant-oat01-realrealreal\"}"
        )));
    });
}

#[test]
fn a_gate_that_lets_the_box_reach_this_computer_is_found() {
    with_state(|_| {
        let base = a_box(r#"{"openherd-net":{}}"#, "[]", "{}");
        let open: crate::run::Fake = Box::new(move |args, input| {
            if args.last() == Some(&"http://host.docker.internal") {
                said("200")
            } else {
                base(args, input)
            }
        });
        assert!(!box_good(open));
    });
}
