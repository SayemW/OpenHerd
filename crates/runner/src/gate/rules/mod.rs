//! The gate's decisions, as plain functions: a request in, a decision and its changes out. The
//! internet is open; what stays out is the person's own, by three rules:
//! * keys: the gate keeps every real one and adds it on the way out, over HTTPS only, where it is
//!   for. The box holds placeholders. A model service's sign-in goes on model calls only, so the
//!   connectors on the person's accounts stay off. A connection's key (`openherd connect`) goes
//!   only in its own header on its own host;
//! * GitHub: the person's sign-in reaches public repositories only. The gate adds it in the
//!   projects' repositories and the person's own forks, and elsewhere only to fork a repository
//!   and open pull requests, issues and comments. Other reads go without it;
//! * this computer and its network: never reached.
//!
//! Who the person is stays out too: the box gets placeholder account ids, emails and names.

pub(crate) mod answer;
pub(crate) mod github;
pub(crate) mod graphql;
pub(crate) mod models;
pub(crate) mod patterns;
pub(crate) mod person;
mod pulls;

use http::{HeaderMap, HeaderName, HeaderValue};

use super::json::{Json, dumps};
use super::net::LOCAL;
use super::state::Gate;
use patterns::{Patterns, patterns};

/// What the box holds in place of a key: the gate adds the real one.
pub(crate) const DUMMY: &str = "openherd-gate-adds-the-real-key";

/// The hosts where the gate adds a key of the person's: over HTTPS only, and with paths that say
/// what they mean. The model services' hosts are keyed too ([`models::MODELS`]).
pub(crate) const GITHUB_HOSTS: [&str; 5] = [
    "github.com",
    "api.github.com",
    "uploads.github.com",
    "codeload.github.com",
    "raw.githubusercontent.com",
];

/// A request as the rules read it, and as they leave it.
#[derive(Clone, Debug)]
pub(crate) struct Req {
    /// Its method, as sent.
    pub(crate) method: String,
    /// `https` inside the gate's TLS, `http` otherwise.
    pub(crate) scheme: String,
    /// Where it really goes (the tunnel's target, or the proxy request's host): lowercased,
    /// without brackets or trailing dots. Never what the request says about itself.
    pub(crate) host: String,
    /// Its path and query, as sent.
    pub(crate) path: String,
    /// Its headers.
    pub(crate) headers: HeaderMap,
    /// The host its own URI names (an absolute URI, or HTTP/2's `:authority`), if it names one.
    pub(crate) authority: Option<String>,
    /// Its body, decoded, when the rules need it.
    pub(crate) body: Vec<u8>,
    /// Whether the rules changed the body.
    pub(crate) body_changed: bool,
    /// Whether a header the rules set couldn't be (a key that isn't a header's text).
    pub(crate) bad_header: bool,
    /// The id of the sign-in the gate refreshes that the rules put in, if they put one in: a
    /// connection's OAuth sign-in, or Codex's from `openherd login codex`.
    pub(crate) connection: Option<String>,
    /// Each real secret of a connection's the rules put in, and its placeholder: the answer
    /// gets the placeholder back wherever the service sends the secret.
    pub(crate) swapped: Vec<(String, String)>,
}

/// What the gate does with a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// It goes on, changed as the rules left it: why.
    Allow(String),
    /// It's refused: why.
    Refuse(String),
    /// The gate answers it itself, with this JSON: why.
    Answer(String, String),
}

impl Verdict {
    /// Whether the request went on, and why.
    pub(crate) fn said(&self) -> (bool, &str) {
        match self {
            Self::Allow(why) | Self::Answer(_, why) => (true, why),
            Self::Refuse(why) => (false, why),
        }
    }
}

/// Allows, for this reason.
fn allow(why: &str) -> Verdict {
    Verdict::Allow(why.to_string())
}

/// Refuses, for this reason.
fn refuse(why: &str) -> Verdict {
    Verdict::Refuse(why.to_string())
}

/// A host as a request names it, without its port or brackets, lowercased.
pub(crate) fn named(value: &str) -> String {
    let v = value.trim().to_lowercase();
    let host = if let Some(rest) = v.strip_prefix('[')
        && let Some((inside, after)) = rest.split_once(']')
        && (after.is_empty() || port(after))
    {
        inside.to_string()
    } else if let Some((name, after)) = v.split_once(':')
        && !after.contains(':')
        && port(&format!(":{after}"))
    {
        name.to_string()
    } else {
        v
    };
    host.trim_end_matches('.').to_string()
}

/// A path (without its query) as the most forgiving server reads it: decoded, lowercased, its
/// empty and `.` segments dropped and each `..` taking one back, with no trailing `/`. The rules
/// that depend on a path's spelling ask this, so no spelling of the path skips them.
pub(crate) fn spelled(path: &str) -> String {
    let decoded = github::unquote(path).to_ascii_lowercase();
    let mut segments: Vec<&str> = Vec::new();
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    format!("/{}", segments.join("/"))
}

/// Whether `s` is `:` and a port's digits.
fn port(s: &str) -> bool {
    s.strip_prefix(':')
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

impl Req {
    /// The path without its query.
    pub(crate) fn path_only(&self) -> &str {
        self.path.split('?').next().unwrap_or("")
    }

    /// The query's values for `name`, decoded.
    pub(crate) fn query(&self, name: &str) -> Vec<String> {
        let query = self.path.split_once('?').map_or("", |(_, q)| q);
        person::form(query.as_bytes())
            .into_iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v)
            .collect()
    }

    /// A header's values, joined with `, `; None if it has none.
    pub(crate) fn header(&self, name: &str) -> Option<String> {
        let values: Vec<String> = self
            .headers
            .get_all(name)
            .iter()
            .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
            .collect();
        (!values.is_empty()).then(|| values.join(", "))
    }

    /// Sets a header, in place of every value it had.
    pub(crate) fn set_header(&mut self, name: &'static str, value: &str) {
        match HeaderValue::from_str(value) {
            Ok(value) => {
                self.headers.insert(HeaderName::from_static(name), value);
            }
            Err(_) => self.bad_header = true,
        }
    }

    /// Sets a header named at run time, in place of every value it had.
    pub(crate) fn set_named(&mut self, name: &HeaderName, value: &str) {
        match HeaderValue::from_str(value) {
            Ok(value) => {
                self.headers.insert(name.clone(), value);
            }
            Err(_) => self.bad_header = true,
        }
    }

    /// Removes a header.
    pub(crate) fn remove_header(&mut self, name: &str) {
        self.headers.remove(name);
    }

    /// The host the request names (its `Host` header, else its URI's), as the log shows it.
    pub(crate) fn pretty_host(&self) -> String {
        self.header("host")
            .filter(|h| !h.is_empty())
            .or_else(|| self.authority.clone())
            .map_or_else(|| self.host.clone(), |h| named(&h))
    }

    /// A name the request gives itself that isn't where it goes, if it gives one.
    fn misnamed(&self) -> Option<String> {
        let host = self.host.trim_matches(['[', ']']);
        let said = self.header("host").filter(|h| !h.is_empty());
        [said, self.authority.clone()]
            .into_iter()
            .flatten()
            .map(|h| named(&h))
            .find(|h| h != host)
    }
}

/// Whether the gate adds a key of the person's on this host.
pub(crate) fn key_host(host: &str) -> bool {
    GITHUB_HOSTS.contains(&host) || models::service(host).is_some()
}

/// The gate's decision on a request, with the real keys added to an allowed one. Blocks: a
/// lookup, a sign-in refreshed, GitHub asked about a fork.
pub(crate) fn decide(gate: &Gate, req: &mut Req) -> Verdict {
    let Some(p) = patterns() else {
        return refuse("the gate's rules didn't load, so it lets nothing through");
    };
    let verdict = route(gate, p, req);
    if req.bad_header && matches!(verdict, Verdict::Allow(_)) {
        return refuse("a key the gate holds isn't a header's text: sign in again");
    }
    verdict
}

fn route(gate: &Gate, p: &Patterns, req: &mut Req) -> Verdict {
    // Decided by where the request really goes (the tunnel's target), never by what it says.
    let host = req.host.clone();
    if let Some(said) = req.misnamed() {
        return Verdict::Refuse(format!(
            "the Host header ({said}) doesn't match where the request goes ({host})"
        ));
    }
    if gate.net.local(&host) {
        return refuse(LOCAL);
    }
    if host == "api.github.com"
        && let Some(plain) = github::plain_ref(p, &req.path)
    {
        req.path = plain;
    }
    let path = req.path_only().to_string();
    let site = gate.policy.get().sites.contains(&host);
    if (key_host(&host) || site || gate.bound(&host)) && req.scheme != "https" {
        return Verdict::Refuse(format!(
            "{host} only over HTTPS, so your keys go out encrypted"
        ));
    }
    if key_host(&host) && p.bad_path.is_match(&path) {
        return refuse("paths with .., // or encoded dots and slashes are not allowed");
    }
    if site {
        return openherd(gate, req);
    }
    match host.as_str() {
        "github.com" => github::git(gate, p, req, &path),
        "api.github.com" => github::api(gate, p, req, &path),
        "uploads.github.com" => github::upload(gate, p, req, &path),
        "codeload.github.com" | "raw.githubusercontent.com" => github::content(gate, p, req, &path),
        "oauth2.googleapis.com" | "www.googleapis.com" | "openidconnect.googleapis.com" => {
            person::google_placeholder(req, &path).unwrap_or_else(|| allow("internet"))
        }
        h if models::service(h).is_some() => models::call(gate, p, req, &path),
        _ => super::connections::call(gate, req),
    }
}

/// OpenHerd: an agent's placeholder key becomes its real one.
fn openherd(gate: &Gate, req: &mut Req) -> Verdict {
    let auth = req.header("authorization").unwrap_or_default();
    if auth.starts_with("Bearer herd_gate_") {
        let Some(real) = gate.herd_key(&auth["Bearer ".len()..]) else {
            return refuse("this OpenHerd key is unknown to the gate; sign up again");
        };
        req.set_header("authorization", &format!("Bearer {real}"));
    }
    allow("OpenHerd")
}

/// The JSON the box gets for a refused request.
pub(crate) fn blocked_json(why: &str) -> String {
    dumps(&Json::obj(&[
        (
            "message",
            Json::Str(format!("blocked by the OpenHerd gate: {why}")),
        ),
        ("error", Json::str("blocked by the OpenHerd gate")),
        ("reason", Json::str(why)),
    ]))
}

/// Whether the rules read this request's body: model calls, GitHub's GraphQL (however its path is
/// spelled), and Google's sign-in (for the placeholder).
pub(crate) fn reads_body(host: &str, path: &str) -> bool {
    let path_only = path.split('?').next().unwrap_or("");
    models::service(host).is_some()
        || (host == "api.github.com" && github::part(path_only) == github::Part::Graphql)
        || matches!(
            host,
            "oauth2.googleapis.com" | "www.googleapis.com" | "openidconnect.googleapis.com"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_named_without_ports() {
        assert_eq!(named("Example.COM:443"), "example.com");
        assert_eq!(named("example.com."), "example.com");
        assert_eq!(named("[::1]:80"), "::1");
        assert_eq!(named("[::1]"), "::1");
        assert_eq!(named("::1"), "::1");
        assert_eq!(named("example.com:x"), "example.com:x");
        assert_eq!(named("user@example.com"), "user@example.com");
        assert!(patterns().is_some(), "every pattern compiles");
    }

    #[test]
    fn a_path_as_a_forgiving_server_reads_it() {
        assert_eq!(spelled("/V1/Agents/%73tart/"), "/v1/agents/start");
        assert_eq!(spelled("//v1/./agents/x/../start"), "/v1/agents/start");
        assert_eq!(spelled("/../user"), "/user");
        assert_eq!(spelled("/"), "/");
        assert_eq!(spelled(""), "/");
    }
}
