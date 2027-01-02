//! The box's way out and its trust in the gate's certificate, for every program: those that
//! read neither from the standard places are told in their own standard way, and `sudo` keeps it.

use std::collections::BTreeSet;

use crate::paths::with_state;
use crate::sandbox::containers::box_command;
use crate::sandbox::env::{TRUST, box_env, way_out};
use crate::sandbox::gpu::Cards;
use crate::sandbox::limits::Size;

/// The box's image, whose `sudo` keeps some of the environment.
const DOCKERFILE: &str = include_str!("../../../../../runner/agent/Dockerfile");
/// What the box runs as it starts.
const ENTRYPOINT: &str = include_str!("../../../../../runner/agent/entrypoint.sh");

/// The value of `name` in the box's environment.
fn value(name: &str) -> String {
    box_env()
        .into_iter()
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
        .unwrap()
}

#[test]
fn the_clock_in_the_box_shows_this_computers_time_zone() {
    // By name, as "America/Los_Angeles", so summer time is right too.
    let zone = box_env().into_iter().find(|(k, _)| *k == "TZ");
    assert_eq!(
        zone.map(|(_, v)| v),
        iana_time_zone::get_timezone().ok(),
        "UTC only if the computer can't tell"
    );
}

#[test]
fn java_is_told_the_gate_and_the_rest_the_systems_certificates() {
    // Java (Maven, Gradle, Android's tools) reads no proxy from the environment.
    let java = value("JAVA_TOOL_OPTIONS");
    let options: Vec<&str> = java.split(' ').collect();
    for want in [
        "-Dhttp.proxyHost=openherd-gate",
        "-Dhttp.proxyPort=8080",
        "-Dhttps.proxyHost=openherd-gate",
        "-Dhttps.proxyPort=8080",
        // Maven 3.9 and later ones, which heed those only when told to.
        "-Daether.connector.http.useSystemProperties=true",
        "-Daether.transport.apache.useSystemProperties=true",
    ] {
        assert!(options.contains(&want), "{java}");
    }
    // It trusts the store the box makes as it starts.
    let store = options
        .iter()
        .find_map(|o| o.strip_prefix("-Djavax.net.ssl.trustStore="))
        .unwrap();
    assert!(ENTRYPOINT.contains(store), "{store}");
    // The box's own `localhost` goes straight, as NO_PROXY says for everything else.
    assert!(
        options
            .iter()
            .any(|o| o.starts_with("-Dhttp.nonProxyHosts=localhost|"))
    );
    // Programs with a bundle of their own are told the system's, where the gate's is.
    for name in [
        "REQUESTS_CA_BUNDLE",
        "PIP_CERT",
        "GRPC_DEFAULT_SSL_ROOTS_FILE_PATH",
        "HEX_CACERTS_PATH",
    ] {
        assert_eq!(value(name), "/etc/ssl/certs/ca-certificates.crt", "{name}");
    }
    assert_eq!(value("DENO_TLS_CA_STORE"), "system");
}

#[test]
fn sudo_keeps_the_way_out_and_the_trust() {
    let kept: BTreeSet<&str> = DOCKERFILE
        .lines()
        .filter_map(|l| l.split("env_keep += \"").nth(1))
        .flat_map(|l| l.split('"').next().unwrap_or_default().split(' '))
        .collect();
    let names = way_out()
        .into_iter()
        .map(|(k, _)| k)
        .chain(TRUST.map(|(k, _)| k));
    for name in names {
        assert!(kept.contains(name), "sudo drops {name}");
    }
}

/// Debian marks its Python as apt's (PEP 668), so pip refuses to install into it unless told
/// otherwise. The box tells it in the system-wide config, which the agent and root both read.
#[test]
fn plain_pip_install_works_as_the_agent_and_under_sudo() {
    let conf = DOCKERFILE
        .lines()
        .find(|l| l.ends_with("> /etc/pip.conf"))
        .unwrap();
    assert!(
        conf.contains(r"[global]\nbreak-system-packages = true"),
        "{conf}"
    );
}

#[test]
fn shared_memory_is_half_the_memory_as_on_an_ordinary_linux() {
    with_state(|_| {
        let args = box_command(
            Size {
                cpus: 2,
                memory_mib: 4096,
            },
            &Cards::default(),
        );
        let at = args.iter().position(|a| a == "--shm-size").unwrap();
        assert_eq!(args[at + 1], "2048m");
    });
}
