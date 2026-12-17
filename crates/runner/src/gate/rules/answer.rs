//! What comes back to the box: keys and the person's details stay at the gate. An OpenHerd
//! sign-up's key, or a start code's, is kept here (the box gets a placeholder), account answers
//! lose the person's details, and `ChatGPT`'s answers get the box's placeholder account ids back.
//! Codex's model WebSocket is read message by message, both ways.

use super::github::{self, Part};
use super::patterns::{Patterns, patterns};
use super::{Req, models, person, spelled};
use crate::gate::json::{self, Json, dumps};
use crate::gate::state::Gate;

/// Whether the answer to this request must be read whole and maybe changed before the box gets
/// it.
pub(crate) fn wanted(gate: &Gate, req: &Req) -> bool {
    let Some(p) = patterns() else {
        return false;
    };
    if gate.policy.get().sites.contains(&req.host) {
        return signs_up(req);
    }
    asks_account(p, req) || (req.host == "chatgpt.com" && !gate.real_ids().is_empty())
}

/// Whether a request to OpenHerd signs an agent up, or starts one with a start code (however its
/// path is spelled): its answer holds the agent's key.
fn signs_up(req: &Req) -> bool {
    req.method == "POST"
        && matches!(
            spelled(req.path_only()).as_str(),
            "/v1/agents" | "/v1/agents/start"
        )
}

/// Whether a request asks one of the CLIs' account questions. GitHub's `/user` is known however
/// its path is spelled, as the gate's rules know it.
fn asks_account(p: &Patterns, req: &Req) -> bool {
    if req.host == "api.github.com" {
        return github::part(req.path_only()) == Part::Account;
    }
    p.account_read(&req.host)
        .is_some_and(|re| re.is_match(req.path_only()))
}

/// An answer the gate changed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    /// Its new body.
    pub(crate) body: Vec<u8>,
    /// Whether the gate couldn't keep a key, so the answer is withheld instead.
    pub(crate) withheld: bool,
}

/// The answer to `req` as the box gets it; None if it goes as it came.
pub(crate) fn rewrite(gate: &Gate, req: &Req, body: &[u8]) -> Option<Changed> {
    let p = patterns()?;
    if body.is_empty() {
        return None;
    }
    if gate.policy.get().sites.contains(&req.host) {
        return signs_up(req)
            .then(|| hide_herd_key(gate, p, req, body))
            .flatten();
    }
    let mut out = hide_person(p, req, body);
    if req.host == "chatgpt.com" {
        let ids = gate.real_ids();
        let now = out.as_deref().unwrap_or(body);
        let fixed = person::swap(now, &person::pairs(&ids, false));
        if fixed != now {
            out = Some(fixed);
        }
    }
    out.map(|body| Changed {
        body,
        withheld: false,
    })
}

/// An OpenHerd sign-up (or start) answers with the agent's key: keep it here and give the box a
/// placeholder that only works through this gate. Anything else in the answer shaped like a real key is kept
/// the same way.
fn hide_herd_key(gate: &Gate, p: &Patterns, req: &Req, raw: &[u8]) -> Option<Changed> {
    let parsed = json::lenient(raw);
    let mut reals: Vec<String> = parsed
        .as_ref()
        .and_then(|b| b.get("token"))
        .and_then(Json::as_str)
        .filter(|t| t.starts_with("herd_"))
        .map_or_else(Vec::new, |t| vec![t.to_string()]);
    let text = String::from_utf8_lossy(raw);
    for found in p.herd_real.find_iter(&text) {
        let key = found.as_str();
        if !key.starts_with("herd_gate_") && !reals.iter().any(|r| r == key) {
            reals.push(key.to_string());
        }
    }
    if reals.is_empty() {
        return None;
    }
    let mut swaps = Vec::new();
    for real in &reals {
        let Ok(placeholder) = gate.keep_herd_key(real) else {
            return Some(withheld());
        };
        gate.log.write(vec![
            ("ok", Json::Bool(true)),
            ("host", Json::Str(req.pretty_host())),
            (
                "why",
                Json::str("OpenHerd key kept at the gate; the box got a placeholder"),
            ),
        ]);
        swaps.push((real.clone(), placeholder));
    }
    // Swap the key in the answer as sent: agents read it with patterns such as "token":"herd_.
    let pairs: Vec<(&str, &str)> = swaps
        .iter()
        .map(|(r, f)| (r.as_str(), f.as_str()))
        .collect();
    let mut body = person::swap(raw, &pairs);
    if json::lenient(&body).is_some_and(|b| holds(&b, &reals)) {
        // Written another way (escaped, say): written again, with the placeholders in.
        body = parsed.map_or_else(Vec::new, |b| dumps(&swapped(&b, &pairs)).into_bytes());
    }
    Some(Changed {
        body,
        withheld: false,
    })
}

/// The answer the box gets when the gate couldn't keep a key in it.
fn withheld() -> Changed {
    let why =
        "the gate couldn't keep the agent's OpenHerd key, so the answer is withheld: try again";
    Changed {
        body: super::blocked_json(why).into_bytes(),
        withheld: true,
    }
}

/// Whether any string in `value` holds one of `keys`.
fn holds(value: &Json, keys: &[String]) -> bool {
    match value {
        Json::Str(s) => keys.iter().any(|k| s.contains(k.as_str())),
        Json::Arr(items) => items.iter().any(|v| holds(v, keys)),
        Json::Obj(fields) => fields
            .iter()
            .any(|(k, v)| keys.iter().any(|key| k.contains(key.as_str())) || holds(v, keys)),
        _ => false,
    }
}

/// `value` with every string's keys swapped for placeholders.
fn swapped(value: &Json, pairs: &[(&str, &str)]) -> Json {
    let text = |s: &str| String::from_utf8_lossy(&person::swap(s.as_bytes(), pairs)).into_owned();
    match value {
        Json::Str(s) => Json::Str(text(s)),
        Json::Arr(items) => Json::Arr(items.iter().map(|v| swapped(v, pairs)).collect()),
        Json::Obj(fields) => Json::Obj(
            fields
                .iter()
                .map(|(k, v)| (text(k), swapped(v, pairs)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// An answer to one of the CLIs' account questions, scrubbed; None if it isn't one, or holds
/// nothing of the person's.
fn hide_person(p: &Patterns, req: &Req, raw: &[u8]) -> Option<Vec<u8>> {
    if !asks_account(p, req) {
        return None;
    }
    let body = json::lenient(raw)?;
    let fixed = person::scrub(p, &body);
    (fixed != body).then(|| dumps(&fixed).into_bytes())
}

/// A message from the box on a model service's WebSocket (Codex sends its model requests so):
/// the real account ids in, then checked as a model request is. Err: why the socket is cut.
pub(crate) fn from_box(gate: &Gate, data: &[u8], text: bool) -> Result<Vec<u8>, String> {
    let Some(p) = patterns() else {
        return Err("the gate's rules didn't load, so it lets nothing through".to_string());
    };
    let ids = gate.real_ids();
    let data = if text && !ids.is_empty() {
        person::swap(data, &person::pairs(&ids, true))
    } else {
        data.to_vec()
    };
    match models::account_problem(gate, p, &data) {
        Some(problem) => Err(problem),
        None => Ok(data),
    }
}

/// A message to the box on a model service's WebSocket: the box's placeholder ids back in.
pub(crate) fn to_box(gate: &Gate, data: &[u8], text: bool) -> Vec<u8> {
    let ids = gate.real_ids();
    if text && !ids.is_empty() {
        person::swap(data, &person::pairs(&ids, false))
    } else {
        data.to_vec()
    }
}
