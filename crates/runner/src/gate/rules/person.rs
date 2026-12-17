//! Who the person is stays at the gate, as their keys do: the box gets placeholders.
//! * Account ids: Codex's sign-in names the person's `ChatGPT` account. The box holds made-up ids;
//!   the real ones go in on the way out and come back out on the way in.
//! * Account reads: the CLIs ask their services who's signed in. The answers lose the person's
//!   email, name and own instructions, so a fooled agent has none to post.
//! * Google: Antigravity's sign-in is a placeholder; the gate answers its account questions.

use http::HeaderValue;

use super::patterns::Patterns;
use super::{DUMMY, Req, Verdict};
use crate::gate::json::{Json, dumps};

/// The email the box sees in place of the person's.
pub(crate) const PLACEHOLDER_EMAIL: &str = "agent@openherd.invalid";
/// The name the box sees in place of the person's.
pub(crate) const PLACEHOLDER_NAME: &str = "OpenHerd agent";

/// Fields that name the person.
const PERSONAL: [&str; 10] = [
    "email",
    "email_address",
    "full_name",
    "display_name",
    "first_name",
    "last_name",
    "given_name",
    "family_name",
    "phone",
    "phone_number",
];

/// The person's own words to their account.
const PRIVATE: [&str; 2] = ["custom_instructions", "communication_guide"];

/// Every `from` in `text` swapped for its `to`, one pair after another (as Python's
/// `str.replace` does each).
pub(crate) fn swap(text: &[u8], pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut out = text.to_vec();
    for (from, to) in pairs {
        if from.is_empty() {
            continue;
        }
        let finder = memchr::memmem::Finder::new(from.as_bytes());
        if finder.find(&out).is_none() {
            continue;
        }
        let mut next = Vec::with_capacity(out.len());
        let mut at = 0;
        for found in finder.find_iter(&out) {
            next.extend_from_slice(&out[at..found]);
            next.extend_from_slice(to.as_bytes());
            at = found + from.len();
        }
        next.extend_from_slice(&out[at..]);
        out = next;
    }
    out
}

/// The account ids as pairs to swap: placeholders for real ones (`to_real`), or back.
pub(crate) fn pairs(ids: &[(String, String)], to_real: bool) -> Vec<(&str, &str)> {
    ids.iter()
        .map(|(fake, real)| {
            if to_real {
                (fake.as_str(), real.as_str())
            } else {
                (real.as_str(), fake.as_str())
            }
        })
        .collect()
}

/// A `ChatGPT` request, with the real account ids in place of the box's: in its path, headers and
/// body.
pub(crate) fn put_real_ids(req: &mut Req, ids: &[(String, String)]) {
    if ids.is_empty() {
        return;
    }
    let to_real = pairs(ids, true);
    req.path = String::from_utf8_lossy(&swap(req.path.as_bytes(), &to_real)).into_owned();
    for value in req.headers.values_mut() {
        let swapped = swap(value.as_bytes(), &to_real);
        if swapped != value.as_bytes()
            && let Ok(new) = HeaderValue::from_bytes(&swapped)
        {
            *value = new;
        }
    }
    if !req.body.is_empty() {
        let swapped = swap(&req.body, &to_real);
        if swapped != req.body {
            req.body = swapped;
            req.body_changed = true;
        }
    }
}

/// An account answer (parsed JSON) without the person's details: emails and names become
/// placeholders, and the person's own instructions are emptied.
pub(crate) fn scrub(p: &Patterns, value: &Json) -> Json {
    match value {
        Json::Arr(items) => Json::Arr(items.iter().map(|v| scrub(p, v)).collect()),
        Json::Str(s) => Json::Str(p.email.replace_all(s, PLACEHOLDER_EMAIL).into_owned()),
        Json::Obj(fields) => {
            // With an email in it, an object's `name` is the person's.
            let person = value.get("email").is_some() || value.get("email_address").is_some();
            Json::Obj(
                fields
                    .iter()
                    .map(|(k, v)| (k.clone(), scrub_field(p, k, v, person)))
                    .collect(),
            )
        }
        other => other.clone(),
    }
}

/// One field of an account answer, as the box gets it.
fn scrub_field(p: &Patterns, key: &str, value: &Json, person: bool) -> Json {
    if !matches!(value, Json::Str(_)) {
        return scrub(p, value);
    }
    if PRIVATE.contains(&key) {
        return Json::str("");
    }
    if key.contains("email") {
        return Json::str(PLACEHOLDER_EMAIL);
    }
    if PERSONAL.contains(&key) || (person && key == "name") {
        return Json::str(PLACEHOLDER_NAME);
    }
    scrub(p, value)
}

/// A form's (or a query's) fields, decoded: `+` is a space.
pub(crate) fn form(raw: &[u8]) -> Vec<(String, String)> {
    let decode = |s: &[u8]| {
        let spaced: Vec<u8> = s
            .iter()
            .map(|&b| if b == b'+' { b' ' } else { b })
            .collect();
        percent_encoding::percent_decode(&spaced)
            .decode_utf8_lossy()
            .into_owned()
    };
    raw.split(|&b| b == b'&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.iter().position(|&b| b == b'=') {
            Some(i) => (decode(&part[..i]), decode(&part[i + 1..])),
            None => (decode(part), String::new()),
        })
        .collect()
}

/// The placeholder person Google's account questions are answered with.
fn google_person() -> Vec<(&'static str, Json)> {
    vec![
        ("id", Json::str("openherd-gate-user")),
        ("sub", Json::str("openherd-gate-user")),
        ("email", Json::str(PLACEHOLDER_EMAIL)),
        ("verified_email", Json::Bool(true)),
        ("email_verified", Json::Bool(true)),
        ("name", Json::str(PLACEHOLDER_NAME)),
    ]
}

/// Antigravity holds a placeholder Google sign-in: the gate answers its account questions itself
/// (a placeholder person), so it never sends the real token, or the person's email, in. None for
/// anything else.
pub(crate) fn google_placeholder(req: &Req, path: &str) -> Option<Verdict> {
    let refresh: Vec<String> = form(&req.body)
        .into_iter()
        .filter(|(k, v)| k == "refresh_token" && !v.is_empty())
        .map(|(_, v)| v)
        .collect();
    let answer = if req.host == "oauth2.googleapis.com" && path == "/token" && refresh == [DUMMY] {
        vec![
            ("access_token", Json::str(DUMMY)),
            ("expires_in", Json::Num(3599.into())),
            ("token_type", Json::str("Bearer")),
        ]
    } else if !req
        .header("authorization")
        .unwrap_or_default()
        .contains(DUMMY)
        && !req
            .query("access_token")
            .first()
            .is_some_and(|t| t.contains(DUMMY))
    {
        return None;
    } else if path.contains("userinfo") || path == "/oauth2/v2/me" {
        google_person()
    } else if path.contains("tokeninfo") {
        let mut person = google_person();
        person.push(("expires_in", Json::Num(3599.into())));
        person.push(("access_type", Json::str("offline")));
        person
    } else {
        return None;
    };
    Some(Verdict::Answer(
        dumps(&Json::obj(&answer)),
        "Google sign-in placeholder, answered by the gate".to_string(),
    ))
}
