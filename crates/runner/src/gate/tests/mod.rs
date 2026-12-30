//! The gate's checks, its rules' and its proxy's, on this computer with made-up services. Nothing
//! leaves: names are looked up in a made-up table, and GitHub's and the sign-ins' answers are
//! made up.

mod accounts;
mod attacks;
mod codex;
mod connections;
mod decide;
mod echoes;
mod github;
mod graphql;
mod leaving;
mod models;
mod proxy;
mod pulls;
mod refreshes;
mod unopened;
mod upstreams;

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use http::{HeaderMap, HeaderValue};
use serde_json::{Value, json};

use super::net::{Net, Resolve};
use super::rules::{self, Req, Verdict};
use super::state::{Gate, Outside};

/// The project's repository.
pub(super) const REPO: &str = "owner/project";
/// The OpenHerd site.
pub(super) const SITE: &str = "openherd.example";
/// A public address every name has, unless the table says otherwise.
const PUBLIC: &str = "93.184.215.14";

/// Names and their addresses, made up.
#[derive(Clone, Default)]
pub(super) struct Names(Arc<Mutex<HashMap<String, Vec<IpAddr>>>>);

impl Names {
    /// `host` has these addresses from now on.
    pub(super) fn set(&self, host: &str, ips: &[&str]) {
        let ips = ips.iter().map(|ip| ip.parse().unwrap()).collect();
        self.0.lock().unwrap().insert(host.to_string(), ips);
    }
}

impl Resolve for Names {
    fn lookup(&self, host: &str, _port: u16) -> io::Result<Vec<IpAddr>> {
        let found = self.0.lock().unwrap().get(host).cloned();
        Ok(found.unwrap_or_else(|| vec![PUBLIC.parse().unwrap()]))
    }
}

/// What the gate asked the internet: (URL, Authorization).
pub(super) type Asked = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// A check: what, method, URL, body ("" none; `push:BRANCH` a git push of it), Authorization
/// ("" none), and what the gate does: `ok`, `key AUTHORIZATION`, `no key`, `refused`, or
/// `refused: WORDS` (words of its reason).
pub(super) type Check = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// GitHub's answers about forks, and the sign-ins' refreshes, made up; what the gate asked.
#[derive(Default)]
pub(super) struct Made {
    pub(super) asked: Asked,
}

impl Outside for Made {
    fn post_form(&self, url: &str, fields: &[(&str, &str)]) -> Result<Value, String> {
        let form: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let form = Some(form.join("&"));
        self.asked
            .lock()
            .unwrap()
            .push((url.to_string(), form.clone()));
        if url == connections::TOKEN_URL {
            return connections::refreshed(form.as_deref().unwrap_or(""));
        }
        if url == "https://github.com/login/oauth/access_token" {
            return Ok(
                json!({"access_token": "gh-test-token-2", "refresh_token": "refresh-2", "expires_in": 28800}),
            );
        }
        Err("no network in the gate's checks".into())
    }

    fn post_json(
        &self,
        url: &str,
        _headers: &[(&str, &str)],
        body: &Value,
    ) -> Result<Value, String> {
        let sent = Some(body.to_string());
        self.asked.lock().unwrap().push((url.to_string(), sent));
        if url == codex::TOKEN_URL {
            return codex::refreshed(body);
        }
        if url == "https://api.github.com/graphql" {
            return pulls::whose(body);
        }
        Err("no network in the gate's checks".into())
    }

    fn get_json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value, String> {
        let auth = headers
            .iter()
            .find(|(k, _)| *k == "Authorization")
            .map(|(_, v)| (*v).to_string());
        self.asked.lock().unwrap().push((url.to_string(), auth));
        match url.strip_prefix("https://api.github.com/repos/") {
            Some("me/project" | "stranger/project" | "me/other" | "me/hello-world") => {
                Ok(json!({"fork": true}))
            }
            Some("me/mine") => Ok(json!({"fork": false})),
            _ => pulls::branch(url).ok_or_else(|| "no network in the gate's checks".into()),
        }
    }
}

/// A gate in a folder of its own, with made-up sign-ins.
pub(super) struct Fixture {
    pub(super) gate: Arc<Gate>,
    pub(super) dir: PathBuf,
    pub(super) names: Names,
    pub(super) asked: Asked,
    writes: AtomicUsize,
}

impl Fixture {
    /// The gate, with the project's repository.
    pub(super) fn new() -> Self {
        Self::with(|_| {})
    }

    /// The gate, with `net` changed before it starts (the proxy's tests let it reach loopback).
    pub(super) fn with(change: impl FnOnce(&mut Net)) -> Self {
        Self::reaching(change, |_| None)
    }

    /// The gate, with `net` changed, and its own requests sent by `outside` (on the net it has):
    /// None for made-up answers.
    pub(super) fn reaching(
        change: impl FnOnce(&mut Net),
        outside: impl FnOnce(Arc<Net>) -> Option<Box<dyn Outside>>,
    ) -> Self {
        let dir =
            std::env::temp_dir().join(format!("openherd-gate-check-{}", uuid::Uuid::new_v4()));
        Self::made(dir, change, outside)
    }

    /// The gate in `dir`: the runner's state folder, whose `keys/` the gate reads as its own.
    pub(super) fn at(dir: PathBuf) -> Self {
        Self::made(dir, |_| {}, |_| None)
    }

    /// The gate in `dir`, as [`Self::reaching`] makes it.
    fn made(
        dir: PathBuf,
        change: impl FnOnce(&mut Net),
        outside: impl FnOnce(Arc<Net>) -> Option<Box<dyn Outside>>,
    ) -> Self {
        let secrets = dir.join("secrets");
        for d in ["log", "keys", "secrets"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        // Made up: no key here reaches anything.
        let claude = ["sk", "ant", "test", "claude"].join("-");
        std::fs::write(secrets.join("copilot_token"), "gho-test-copilot").unwrap();
        std::fs::write(secrets.join("claude_oauth_token"), claude).unwrap();
        let github = json!({"key": "gh-test-token", "login": "me", "client_id": "test-app"});
        std::fs::write(secrets.join("github_login.json"), github.to_string()).unwrap();
        let grok = json!({"key": "grok-test-key", "expires_at": crate::paths::now() + 86400.0});
        std::fs::write(dir.join("keys").join("grok_login.json"), grok.to_string()).unwrap();
        let names = Names::default();
        let mut net = Net::new(Box::new(names.clone()));
        change(&mut net);
        let net = Arc::new(net);
        let made = Made::default();
        let asked = made.asked.clone();
        let outside = outside(net.clone()).unwrap_or_else(|| Box::new(made));
        let gate = Gate::new(&dir, &secrets, net, outside).unwrap();
        gate.access.lock().unwrap().insert(
            "antigravity_google.json".into(),
            ("google-test-token".into(), crate::paths::now() + 3600.0),
        );
        let fx = Self {
            gate: Arc::new(gate),
            dir,
            names,
            asked,
            writes: AtomicUsize::new(0),
        };
        fx.policy(&[]);
        fx
    }

    /// Writes the policy: the project's repository and these, and the site. Each a new size, so
    /// the gate reads it again however fast.
    pub(super) fn policy(&self, more: &[&str]) {
        self.policy_with(more, json!({}));
    }

    /// Writes the policy as [`Self::policy`] does, with `extra`'s fields too: a file an older
    /// runner wrote, say.
    pub(super) fn policy_with(&self, more: &[&str], extra: Value) {
        let pad = "x".repeat(100 + self.writes.fetch_add(1, Ordering::SeqCst));
        let mut repos = vec![REPO];
        repos.extend_from_slice(more);
        let count = repos.len();
        let mut policy = json!({"repos": repos, "sites": [SITE], "pad": pad});
        if let (Some(all), Value::Object(fields)) = (policy.as_object_mut(), extra) {
            all.extend(fields);
        }
        std::fs::write(self.dir.join("policy.json"), policy.to_string()).unwrap();
        // Windows may hold a file just written for a while (its virus check, say), and the gate
        // keeps its last rules while it can't read them: wait until it has the new ones.
        for _ in 0..1000 {
            let now = self.gate.policy.get();
            if now.repos.len() == count {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the gate never read the new policy");
    }

    /// The gate's decision on a request, and the request as it goes on.
    pub(super) fn decide(&self, call: &Call) -> (Verdict, Req) {
        let mut req = call.req();
        let verdict = rules::decide(&self.gate, &mut req);
        (verdict, req)
    }

    /// Checks the gate allows it, and returns it as it goes on.
    pub(super) fn allows(&self, name: &str, call: &Call) -> Req {
        let (verdict, req) = self.decide(call);
        assert!(
            matches!(verdict, Verdict::Allow(_)),
            "{name}: allowed, but {verdict:?}"
        );
        req
    }

    /// Checks the gate allows it, with this Authorization (None: none).
    pub(super) fn keyed(&self, name: &str, call: &Call, header: Option<&str>) {
        let req = self.allows(name, call);
        assert_eq!(
            req.header("authorization").as_deref(),
            header,
            "{name}: its Authorization"
        );
    }

    /// Checks the gate refuses it, saying `says` if given.
    pub(super) fn refuses(&self, name: &str, call: &Call, says: Option<&str>) {
        let (verdict, _) = self.decide(call);
        let Verdict::Refuse(why) = verdict else {
            panic!("{name}: refused, but {verdict:?}");
        };
        if let Some(says) = says {
            assert!(
                why.contains(says),
                "{name}: the reason says {says:?}: {why}"
            );
        }
    }
}

impl Fixture {
    /// Runs checks, each as its line says.
    pub(super) fn checks(&self, checks: &[Check]) {
        for &(what, method, url, body, auth, want) in checks {
            let mut c = match body.strip_prefix("push:") {
                Some(branch) => call(method, url).body(&push(branch)),
                None => call(method, url).body(body.as_bytes()),
            };
            if !auth.is_empty() {
                c = c.auth(auth);
            }
            if want == "ok" {
                self.allows(what, &c);
            } else if want == "no key" {
                self.keyed(what, &c, None);
            } else if let Some(key) = want.strip_prefix("key ") {
                self.keyed(what, &c, Some(key));
            } else if want == "refused" {
                self.refuses(what, &c, None);
            } else if let Some(says) = want.strip_prefix("refused: ") {
                self.refuses(what, &c, Some(says));
            } else {
                panic!("{what}: what's {want:?}?");
            }
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A request as the box sends it.
pub(super) struct Call {
    method: String,
    url: String,
    body: Vec<u8>,
    auth: Option<String>,
}

/// A request with no body or Authorization.
pub(super) fn call(method: &str, url: &str) -> Call {
    Call {
        method: method.to_string(),
        url: url.to_string(),
        body: Vec::new(),
        auth: None,
    }
}

impl Call {
    /// With this body.
    pub(super) fn body(mut self, body: &[u8]) -> Self {
        self.body = body.to_vec();
        self
    }

    /// With this JSON body.
    pub(super) fn json(self, value: &Value) -> Self {
        self.body(&j(value))
    }

    /// With this Authorization.
    pub(super) fn auth(mut self, auth: &str) -> Self {
        self.auth = Some(auth.to_string());
        self
    }

    /// The request as the rules read it: `Host` the URL's host, with no port.
    pub(super) fn req(&self) -> Req {
        let uri: http::Uri = self.url.parse().unwrap();
        let host = uri.host().unwrap().trim_matches(['[', ']']).to_lowercase();
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_str(&host).unwrap());
        if let Some(auth) = &self.auth {
            headers.insert("authorization", HeaderValue::from_str(auth).unwrap());
        }
        Req {
            method: self.method.clone(),
            scheme: uri.scheme_str().unwrap().to_string(),
            host,
            path: uri.path_and_query().map_or("/", |p| p.as_str()).to_string(),
            headers,
            authority: None,
            body: self.body.clone(),
            body_changed: false,
            bad_header: false,
            connection: None,
            swapped: Vec::new(),
        }
    }
}

/// A JSON body.
pub(super) fn j(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// A git push of one branch, as git sends it.
pub(super) fn push(branch: &str) -> Vec<u8> {
    let zero = "0".repeat(40);
    let one = "1".repeat(40);
    format!("0076{zero} {one} refs/heads/{branch}\0 report-status\n0000").into_bytes()
}

#[tokio::test]
async fn the_gate_sets_itself_up_in_its_folder() {
    let dir = std::env::temp_dir().join(format!("openherd-gate-setup-{}", uuid::Uuid::new_v4()));
    let roots = super::tls::Tls::web_roots();
    let net = Net::new(Box::new(Names::default()));
    let ctx = super::setup(&dir, &dir.join("secrets"), &roots, net).unwrap();
    assert!(dir.join("ca").join("gate-ca.pem").is_file() && dir.join("keys").is_dir());
    assert!(dir.join("log").join("requests.jsonl").is_file());
    assert!(ctx.ca.certified("example.com").is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
