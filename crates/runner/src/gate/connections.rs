//! The person's connections (`openherd connect`): MCP servers and APIs, each with its key or
//! OAuth sign-in kept here, bound to one host and one header. The box holds a placeholder. On a
//! request to that host, over HTTPS, the gate puts the real secret in place of the placeholder in
//! that header, and nowhere else: a placeholder anywhere else (another host, another header, the
//! path or the body) goes on as it is. Sign-ins are refreshed here, near their end and after the
//! service turned one down (the request it turned down goes again, once: `proxy::forward`), as
//! Grok Build's and GitHub's are.

use http::HeaderName;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::keys::{json_file, write_private};
use super::rules::{Req, Verdict};
use super::state::Gate;
use crate::connect::store::{OAuth, Secret};
use crate::paths::now;

/// A placeholder this short could be part of other text: the gate binds none.
const SHORTEST: usize = 16;
/// How long before its end a sign-in is refreshed, in seconds.
const MARGIN: f64 = 120.0;
/// How long the gate waits between refreshes of one sign-in that keep failing, in seconds.
const RETRY: f64 = 30.0;

/// A connection's secret, as the gate holds it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Binding {
    /// The connection's name.
    pub(crate) name: String,
    /// The header it goes in.
    pub(crate) header: HeaderName,
    /// The secret, and the only host it goes to.
    pub(crate) secret: Secret,
}

/// Every connection with a secret.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Bindings(Vec<Binding>);

impl Bindings {
    /// The connections in `/secrets/connections.json`: each that's whole, with a host, a header,
    /// a placeholder long enough to tell apart, and one secret. None if it isn't an object.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let bound = object
            .iter()
            .filter_map(|(name, v)| {
                let mut secret: Secret = serde_json::from_value(v.clone()).ok()?;
                secret.host = secret.host.trim_end_matches('.').to_ascii_lowercase();
                let header = HeaderName::from_bytes(secret.header.as_bytes()).ok()?;
                let one = secret.key.is_some() != secret.oauth.is_some();
                let whole = one
                    && !secret.host.is_empty()
                    && secret.placeholder.len() >= SHORTEST
                    && secret.key.as_ref().is_none_or(|k| !k.is_empty());
                whole.then(|| Binding {
                    name: name.clone(),
                    header,
                    secret,
                })
            })
            .collect();
        Some(Self(bound))
    }

    /// The connections bound to `host`.
    pub(crate) fn on<'a>(&'a self, host: &'a str) -> impl Iterator<Item = &'a Binding> + 'a {
        self.0.iter().filter(move |b| b.secret.host == host)
    }
}

/// What the gate refreshed of a sign-in, in its own folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tokens {
    /// The sign-in it came from (the person may have signed in again since).
    id: String,
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: f64,
    /// When the gate got it.
    #[serde(default)]
    at: f64,
}

/// A request to a connection's host: its placeholder, in its header, becomes the real secret.
/// Blocks: a sign-in refreshed.
pub(crate) fn call(gate: &Gate, req: &mut Req) -> Verdict {
    let bindings = gate.connections.get();
    let host = req.host.clone();
    for b in bindings.on(&host) {
        let Some(value) = req.header(b.header.as_str()) else {
            continue;
        };
        if !value.contains(&b.secret.placeholder) {
            continue;
        }
        let real = if let Some(key) = &b.secret.key {
            key.clone()
        } else if let Some(oauth) = &b.secret.oauth {
            let Some(token) = gate.signed_in(b, oauth) else {
                return Verdict::Refuse(format!(
                    "the gate's sign-in to {0} ended, and {0} didn't refresh it; your person \
                     can sign in again with `openherd connect {0}`",
                    b.name
                ));
            };
            req.connection = Some(b.secret.id.clone());
            token
        } else {
            continue;
        };
        req.set_named(&b.header, &value.replace(&b.secret.placeholder, &real));
        req.swapped.push((real, b.secret.placeholder.clone()));
        return Verdict::Allow(format!("{} connection", b.name));
    }
    Verdict::Allow("internet".into())
}

impl Gate {
    /// Whether a connection's secret goes to this host.
    pub(crate) fn bound(&self, host: &str) -> bool {
        self.connections.get().on(host).next().is_some()
    }

    /// Whether a sign-in the gate refreshes goes to this host (a connection's OAuth sign-in, or
    /// Codex's from `openherd login codex`): the gate reads requests to it whole, to send one again
    /// with a new sign-in.
    pub(crate) fn signs_in(&self, host: &str) -> bool {
        (host == "chatgpt.com" && self.refreshes_codex())
            || self
                .connections
                .get()
                .on(host)
                .any(|b| b.secret.oauth.is_some())
    }

    /// A service turned down a sign-in the gate refreshes (by its id): the next request refreshes
    /// it, unless the gate got it only just now.
    pub(crate) fn turned_down(&self, sign_in: &str) {
        let mut turned = self
            .turned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        turned.insert(sign_in.to_string(), now());
    }

    /// The access token for a connection's sign-in: the newest the gate holds, refreshed near its
    /// end, or once its service turned it down. None once it ended and couldn't be refreshed.
    /// Blocks: a refresh.
    fn signed_in(&self, b: &Binding, oauth: &OAuth) -> Option<String> {
        let held = self.held(b, oauth);
        if !self.due(&held) {
            return Some(held.access_token);
        }
        let _one_at_a_time = self
            .refreshing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Another request may have refreshed it meanwhile.
        let held = self.held(b, oauth);
        if !self.due(&held) {
            return Some(held.access_token);
        }
        let alive = held.expires_at > now();
        let failed = || {
            self.failed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        // A refresh that failed isn't tried again at once: its service is down or said no.
        if failed().get(&b.name).is_some_and(|t| *t > now() - RETRY) {
            return alive.then_some(held.access_token);
        }
        if let Some(fresh) = self.refresh(b, oauth, &held) {
            failed().remove(&b.name);
            return Some(fresh);
        }
        failed().insert(b.name.clone(), now());
        alive.then_some(held.access_token)
    }

    /// Whether a sign-in is due a refresh: near its end, or turned down since the gate got it.
    fn due(&self, held: &Tokens) -> bool {
        if held.expires_at <= now() + MARGIN {
            return true;
        }
        let turned = self
            .turned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        turned.get(&held.id).is_some_and(|t| *t > held.at + 60.0)
    }

    /// The newest tokens the gate holds for a sign-in: what it refreshed of this one, or what the
    /// person signed in with.
    fn held(&self, b: &Binding, oauth: &OAuth) -> Tokens {
        let file = crate::connect::store::refreshed(&b.name);
        json_file(&self.keys(), &file)
            .and_then(|kept| serde_json::from_value::<Tokens>(Value::Object(kept)).ok())
            .filter(|kept| kept.id == b.secret.id && !kept.access_token.is_empty())
            .unwrap_or_else(|| Tokens {
                id: b.secret.id.clone(),
                access_token: oauth.access_token.clone(),
                refresh_token: oauth.refresh_token.clone(),
                expires_at: oauth.expires_at,
                at: 0.0,
            })
    }

    /// Refreshes a sign-in at its service, and keeps what it gives; None if it can't.
    fn refresh(&self, b: &Binding, oauth: &OAuth, held: &Tokens) -> Option<String> {
        let refresh = held.refresh_token.as_deref()?;
        let mut fields = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", oauth.client_id.as_str()),
        ];
        if let Some(secret) = &oauth.client_secret {
            fields.push(("client_secret", secret));
        }
        if let Some(resource) = &oauth.resource {
            fields.push(("resource", resource));
        }
        let got = self.outside.post_form(&oauth.token_url, &fields).ok()?;
        let access = got.get("access_token")?.as_str()?.to_string();
        let kept = got
            .get("refresh_token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(refresh)
            .to_string();
        let fresh = Tokens {
            id: b.secret.id.clone(),
            access_token: access.clone(),
            refresh_token: Some(kept),
            expires_at: now() + super::keys::lasts(&got),
            at: now(),
        };
        if let Ok(text) = serde_json::to_string(&fresh) {
            let file = self.keys().join(crate::connect::store::refreshed(&b.name));
            let _ = write_private(&file, &text, false);
        }
        Some(access)
    }
}
