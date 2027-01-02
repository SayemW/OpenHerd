//! Starting the gate and the box, keeping a box others run in, stopping them, and the gate's
//! rules.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::json;

use super::{Ran, agent, box_cmds, recording, starts};
use crate::agents::save_meta;
use crate::paths::{path, with_state};
use crate::run::{IMAGE, said, with_fake};
use crate::sandbox::containers::{box_command, gate_command};
use crate::sandbox::gpu::Cards;
use crate::sandbox::image::{hash_of, with_box_binary};
use crate::sandbox::limits::{CAPS, Size};
use crate::sandbox::up::{GATE_CA, down, ensure_up, keeps_box, up, update};
use crate::sandbox::{BOX_BIN, policy, tell_gate};

/// The gate's certificate, as the gate writes it once it starts.
const CA: &str = "-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";

#[test]
fn a_policy_holds_only_the_repositories_and_sites() {
    with_state(|_| {
        let mut one = agent("one", "claude");
        one.repo = "Owner/Game".into();
        save_meta(&one).unwrap();
        let mut new = agent("two", "codex");
        new.site = "http://localhost:8091/p/x".into();
        let pol = tell_gate(Some(&new)).unwrap();
        let want =
            json!({"repos": ["owner/game"], "sites": ["localhost:8091", "openherd.example"]});
        assert_eq!(pol, want);
        assert_eq!(policy(), want);
        let text = std::fs::read_to_string(path(&["policy.json"])).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            want
        );
    });
}

#[cfg(unix)]
#[test]
fn the_policy_is_written_in_place_so_the_gates_mount_follows_it() {
    use std::os::unix::fs::MetadataExt;
    with_state(|_| {
        tell_gate(None).unwrap();
        let before = std::fs::metadata(path(&["policy.json"])).unwrap().ino();
        tell_gate(Some(&agent("one", "claude"))).unwrap();
        assert_eq!(
            std::fs::metadata(path(&["policy.json"])).unwrap().ino(),
            before
        );
    });
}

#[test]
fn the_gate_runs_from_the_box_image_with_its_folder_and_the_sign_ins() {
    with_state(|state| {
        let args = gate_command().unwrap();
        let at = |w: &str| args.iter().position(|a| a == w).unwrap();
        assert!(starts(
            &args,
            &[
                "docker",
                "run",
                "-d",
                "--name",
                "openherd-gate",
                "--network",
                "openherd-out"
            ]
        ));
        assert_eq!(args[at("--entrypoint") + 1], BOX_BIN);
        // A gate that runs out of memory is killed, and starts again.
        assert_eq!(args[at("--memory") + 1], "1g");
        assert_eq!(args[at("--restart") + 1], "on-failure:5");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let owner = std::fs::metadata(state).unwrap();
            assert_eq!(
                args[at("--user") + 1],
                format!("{}:{}", owner.uid(), owner.gid())
            );
        }
        let mounts: Vec<&String> = args
            .windows(2)
            .filter(|w| w[0] == "-v")
            .map(|w| &w[1])
            .collect();
        let at_state = |rel: &str, inside: &str| format!("{}:{inside}", state.join(rel).display());
        assert_eq!(
            mounts,
            [
                &at_state("ca", "/gate/ca"),
                &at_state("policy.json", "/gate/policy.json:ro"),
                &at_state("log", "/gate/log"),
                &at_state("secrets", "/secrets:ro"),
                &at_state("keys", "/gate/keys"),
            ]
        );
        let tail = [
            IMAGE,
            "gate",
            "--listen",
            "0.0.0.0:8080",
            "--dir",
            "/gate",
            "--secrets",
            "/secrets",
        ];
        assert_eq!(args[args.len() - tail.len()..], tail.map(String::from));
        assert!(!args.iter().any(|a| a.contains("mitmproxy")));
    });
}

/// What Docker here has, as `docker info` says it: 10 CPUs and 7.75 GiB.
const INFO: &str = "10 8319438848\n";
/// The box's share of that: every CPU, and the memory but the gate's 1 GiB and 512 MiB.
const SHARE: [&str; 8] = [
    "--cpus",
    "10",
    "--memory",
    "6398m",
    "--memory-swap",
    "12796m",
    "--pids-limit",
    "4096",
];

/// What follows `flag` in `args`, each time.
fn after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|w| w[0] == flag)
        .map(|w| w[1].as_str())
        .collect()
}

/// Docker's own capabilities for a container's root.
const DOCKERS: &str = "CHOWN DAC_OVERRIDE FSETID FOWNER MKNOD NET_RAW SETGID SETUID SETFCAP \
                       SETPCAP NET_BIND_SERVICE SYS_CHROOT KILL AUDIT_WRITE";

#[test]
fn root_in_the_box_has_dockers_defaults_but_raw_sockets_and_devices() {
    let args = box_command(
        Size {
            cpus: 10,
            memory_mib: 6398,
        },
        &Cards::default(),
    );
    assert_eq!(after(&args, "--cap-drop"), ["ALL"]);
    let added: BTreeSet<&str> = after(&args, "--cap-add").into_iter().collect();
    let want: BTreeSet<&str> = DOCKERS
        .split_whitespace()
        .filter(|cap| !["NET_RAW", "MKNOD"].contains(cap))
        .collect();
    assert_eq!(added, want);
    assert_eq!(after(&args, "--cap-add"), CAPS);
    // No `--security-opt`: Docker's `seccomp` and `apparmor` profiles stay on.
    for flag in [
        "--privileged",
        "--device",
        "--security-opt",
        "--user",
        "-p",
        "--publish",
    ] {
        assert!(!args.contains(&flag.to_string()), "{flag}");
    }
    assert_eq!(after(&args, "--ulimit"), ["core=0:-1"]);
    assert!(!args.iter().any(|a| a.contains("docker.sock")));
    let at = args.iter().position(|a| a == "--cpus").unwrap();
    assert_eq!(args[at..at + SHARE.len()], SHARE.map(String::from));
}

#[test]
fn the_box_has_no_way_out_but_the_gate_and_placeholders_for_keys() {
    with_state(|_| {
        let args = box_command(
            Size {
                cpus: 2,
                memory_mib: 4096,
            },
            &Cards::default(),
        );
        assert!(args.contains(&"--init".to_string()));
        let env: Vec<&String> = args
            .windows(2)
            .filter(|w| w[0] == "-e")
            .map(|w| &w[1])
            // The time zone isn't there on a computer that can't tell its own.
            .filter(|e| !e.starts_with("TZ="))
            .collect();
        assert_eq!(env.len(), 31);
        for want in [
            "HTTPS_PROXY=http://openherd-gate:8080",
            "NODE_USE_ENV_PROXY=1",
            "GH_TOKEN=openherd-gate-adds-the-real-key",
            "COPILOT_GITHUB_TOKEN=gho_OpenHerdGateAddsTheRealKey0000000000",
            "NO_PROXY=localhost,127.0.0.1,::1",
        ] {
            assert!(env.iter().any(|e| *e == want), "{want}");
        }
        assert_eq!(args.last().unwrap(), IMAGE);
        assert_eq!(
            args[args.iter().position(|a| a == "--network").unwrap() + 1],
            "openherd-net"
        );
    });
}

/// A stand-in for Docker with the box's image built from `hash`, with Claude Code, the gate and box
/// running (`up`), and the running box built from `box_hash`.
pub(super) fn docker(hash: String, up: bool, box_hash: String) -> (Ran, crate::run::Fake) {
    recording(move |args| {
        let line = args.join(" ");
        if line.starts_with("docker image inspect") {
            let apps = line.contains("openherd.apps");
            return said(if apps { "claude\n" } else { &hash });
        }
        if line.contains("{{.State.Running}}") {
            return said(if up { "true\n" } else { "false\n" });
        }
        if line.starts_with("docker inspect -f {{ index") {
            return if up {
                said(&box_hash)
            } else {
                super::failed("No such container")
            };
        }
        if line.contains("curl") {
            return said("200");
        }
        if line.starts_with("docker info") {
            return said(INFO);
        }
        said("")
    })
}

/// Runs `f` with a made-up box program, in a state folder where the gate's certificate is made.
pub(super) fn ready<T>(f: impl FnOnce(&Path, String) -> T) -> T {
    with_state(|state| {
        let binary = state.join("openherd-box");
        std::fs::write(&binary, b"\x7fELF made up").unwrap();
        std::fs::create_dir_all(state.join("ca")).unwrap();
        std::fs::write(state.join("ca").join(GATE_CA), CA).unwrap();
        let want = hash_of(Some(b"\x7fELF made up"));
        with_box_binary(&binary, || f(state, want))
    })
}

/// The index of the first command that starts with `words`.
fn first(ran: &Ran, words: &[&str]) -> usize {
    ran.borrow()
        .iter()
        .position(|a| starts(a, words))
        .unwrap_or_else(|| panic!("no {words:?}"))
}

/// The index of the first command that starts with these words, as a line.
fn first_line(ran: &Ran, line: &str) -> usize {
    first(ran, &line.split(' ').collect::<Vec<_>>())
}

#[test]
fn up_starts_the_gate_then_the_box_from_scratch() {
    ready(|state, want| {
        let (ran, fake) = docker(want, false, String::new());
        with_fake(fake, || up(Some(&agent("one", "claude")), false)).unwrap();
        assert!(
            !ran.borrow().iter().any(|a| starts(a, &["docker", "build"])),
            "built already"
        );
        let order = [
            "docker rm -f openherd-box",
            "docker network create --label openherd.box=1 --internal -o \
             com.docker.network.bridge.inhibit_ipv4=true openherd-net",
            "docker network create --label openherd.box=1 openherd-out",
            "docker run -d --name openherd-gate",
            "docker network connect openherd-net openherd-gate",
            "docker volume create --label openherd.box=1 openherd-home",
            "docker volume create --label openherd.box=1 openherd-work",
            "docker run -d --init --name openherd-box",
        ]
        .map(|line| first_line(&ran, line));
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        let run = ran.borrow()[order[7]].clone();
        let at = run.iter().position(|a| a == "--cpus").unwrap();
        assert_eq!(run[at..at + SHARE.len()], SHARE.map(String::from));
        assert_eq!(std::fs::read_to_string(state.join("gate.pem")).unwrap(), CA);
        let puts: Vec<String> = ran
            .borrow()
            .iter()
            .filter(|a| starts(a, &["docker", "exec", "-u", "agent", "-i"]))
            .map(|a| a.last().unwrap().clone())
            .collect();
        // Its git name, then the CLIs' sign-ins as the box holds them (Codex's always).
        assert_eq!(puts, [".gitconfig", ".codex/auth.json"]);
        let health = box_cmds(&ran)
            .into_iter()
            .find(|(_, c)| c[0] == "curl")
            .unwrap()
            .1;
        assert_eq!(health.last().unwrap(), "https://openherd.example/health");
    });
}

#[test]
fn a_box_others_run_in_stays_and_one_no_one_runs_in_is_built_again() {
    assert!(
        keeps_box(true, true, || true),
        "another agent runs: the old box stays"
    );
    assert!(
        !keeps_box(true, true, || false),
        "no other agent runs: the newer box is built"
    );
    assert!(keeps_box(true, false, || panic!("not asked")));
    assert!(!keeps_box(false, false, || true));
    // The other agents' terminals (the listener's `look`) aren't asked about here: an old box with
    // no other agent in it is built again.
    ready(|_, want| {
        save_meta(&agent("busy-one", "claude")).unwrap();
        let (ran, fake) = docker(want, true, "old".into());
        with_fake(fake, || ensure_up(&agent("brand-new", "codex"))).unwrap();
        assert!(
            ran.borrow()
                .iter()
                .any(|a| starts(a, &["docker", "run", "-d", "--name", "openherd-gate"]))
        );
    });
}

#[test]
fn a_current_box_hears_of_the_new_project_and_gets_its_share_in_place() {
    ready(|_, want| {
        let (ran, fake) = docker(want.clone(), true, want);
        let mut new = agent("brand-new", "codex");
        new.repo = "o/r".into();
        with_fake(fake, || ensure_up(&new)).unwrap();
        let ran = ran.borrow();
        assert!(
            !ran.iter()
                .any(|a| starts(a, &["docker", "run"]) || starts(a, &["docker", "cp"]))
        );
        // It gets its share of the computer as it is now, in place.
        let mut update = vec!["docker", "update"];
        update.extend(SHARE);
        update.push("openherd-box");
        assert!(ran.iter().any(|a| *a == update), "{ran:?}");
        assert_eq!(policy()["repos"], json!(["o/r"]));
    });
}

#[test]
fn down_stops_both_and_their_networks() {
    let (ran, fake) = recording(|_| said(""));
    with_fake(fake, || down(true));
    let want: Vec<Vec<String>> = [
        vec!["docker", "rm", "-f", "openherd-box"],
        vec!["docker", "rm", "-f", "openherd-gate"],
        vec!["docker", "network", "rm", "openherd-net", "openherd-out"],
    ]
    .map(|c| c.into_iter().map(String::from).collect())
    .to_vec();
    assert_eq!(*ran.borrow(), want);
}

#[test]
fn update_builds_the_newest_clis_and_a_box_that_was_down_stays_down() {
    ready(|state, want| {
        let (ran, fake) = docker(want.clone(), false, String::new());
        with_fake(fake, update).unwrap();
        let build = ran
            .borrow()
            .iter()
            .find(|a| starts(a, &["docker", "build"]))
            .cloned()
            .unwrap();
        assert!(build.iter().any(|a| a.starts_with("--build-arg=FRESH=")));
        assert!(build.contains(&format!("--label=openherd.hash={want}")));
        assert_eq!(
            build.last().unwrap(),
            &state.join("box").to_string_lossy().into_owned()
        );
        assert!(!ran.borrow().iter().any(|a| starts(a, &["docker", "run"])));
    });
}
