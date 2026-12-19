//! What the box's programs find in their environment. A program reaches the internet from the
//! box with two things: the way out, which is the gate, as its proxy; and trust in the gate's
//! certificate, which the box adds to the system's store as it starts (`entrypoint.sh`). Most
//! programs read both from the standard places. Those that don't are told in their own standard
//! way, as other sandboxes behind a proxy that reads HTTPS tell them (Vercel's Sandbox, for
//! one). The rest: placeholders for keys, and no updates of the CLIs' own.

use crate::run::{COPILOT_DUMMY, DUMMY, GATE};

/// The box's own addresses, which programs in it reach directly: its apps, not this computer.
const LOCAL: &str = "localhost,127.0.0.1,::1";

/// The system's certificates, the gate's among them.
const CERTS: &str = "/etc/ssl/certs/ca-certificates.crt";

/// Trust, for programs that read a bundle of their own unless told the system's: each one's
/// standard setting.
pub(super) const TRUST: [(&str, &str); 9] = [
    // OpenSSL's programs, and Go, Ruby, uv and httpx, which read it too.
    ("SSL_CERT_FILE", CERTS),
    ("NODE_EXTRA_CA_CERTS", CERTS),
    // Python's `requests` and pip (of any version) read the bundle they come with.
    ("REQUESTS_CA_BUNDLE", CERTS),
    ("PIP_CERT", CERTS),
    ("GRPC_DEFAULT_SSL_ROOTS_FILE_PATH", CERTS),
    ("AWS_CA_BUNDLE", CERTS),
    ("CODEX_CA_CERTIFICATE", CERTS),
    ("HEX_CACERTS_PATH", CERTS),
    ("DENO_TLS_CA_STORE", "system"),
];

/// The way out: the gate, but for the box's own `localhost`.
pub(super) fn way_out() -> Vec<(&'static str, String)> {
    let proxy = format!("http://{GATE}:8080");
    // Java (Maven, Gradle, Android's tools) reads no proxy from the environment, and trusts a
    // store of its own: the box makes one from the system's as it starts (`entrypoint.sh`). Maven
    // heeds Java's proxy only when told to: 3.9 by `connector.http`, later ones by
    // `transport.apache`.
    let java = format!(
        "-Dhttp.proxyHost={GATE} -Dhttp.proxyPort=8080 -Dhttps.proxyHost={GATE} \
         -Dhttps.proxyPort=8080 -Dhttp.nonProxyHosts=localhost|127.*|[::1] \
         -Djavax.net.ssl.trustStore=/etc/ssl/java-cacerts \
         -Daether.connector.http.useSystemProperties=true \
         -Daether.transport.apache.useSystemProperties=true"
    );
    let mut env = Vec::from(
        ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"].map(|k| (k, proxy.clone())),
    );
    env.extend([
        ("NO_PROXY", LOCAL.to_owned()),
        ("no_proxy", LOCAL.to_owned()),
        // Node's own `fetch` and `https` go straight out, where there's no route, unless told
        // the proxy is there.
        ("NODE_USE_ENV_PROXY", "1".to_owned()),
        ("JAVA_TOOL_OPTIONS", java),
    ]);
    env
}

/// Everything else: placeholders for keys, which the gate turns into the real ones, and no
/// updates or extra traffic of the CLIs' own.
const REST: [(&str, &str); 13] = [
    ("GH_TOKEN", DUMMY),
    ("CLAUDE_CODE_OAUTH_TOKEN", DUMMY),
    ("COPILOT_GITHUB_TOKEN", COPILOT_DUMMY),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("AGY_CLI_DISABLE_AUTO_UPDATE", "true"),
    ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1"),
    ("COPILOT_AUTO_UPDATE", "false"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("OPENCODE_CONFIG", "/etc/opencode/opencode.json"),
    ("LANG", "C.UTF-8"),
    ("LC_ALL", "C.UTF-8"),
    ("COLORTERM", "truecolor"),
];

/// The box's environment: its home, this computer's time zone, so its clock shows the person's
/// time (UTC if the zone can't be told), the way out, trust, and the rest.
pub(crate) fn box_env() -> Vec<(&'static str, String)> {
    let mut env = vec![("HOME", "/home/agent".to_owned())];
    env.extend(iana_time_zone::get_timezone().ok().map(|zone| ("TZ", zone)));
    env.extend(way_out());
    env.extend(TRUST.iter().chain(&REST).map(|&(k, v)| (k, v.to_owned())));
    env
}
