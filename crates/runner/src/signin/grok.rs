//! In Grok Build's sign-in container, once `grok login` signed in: keeps what the gate needs to
//! use and refresh the sign-in, and a copy for the box with placeholders in place of every key.

use std::fmt;
use std::fs;
use std::path::Path;

use anyhow::Context as _;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::{Iso8601, Rfc3339};

use super::truthy;
use crate::fail::stop;
use crate::run::DUMMY;

/// Ten years, in seconds: how long the box's copy says it lasts.
const TEN_YEARS: i64 = 10 * 365 * 86_400;

/// Keeps Grok Build's sign-in from `home/.grok/auth.json` in `home/out/login.json`.
pub(super) fn keep(home: &Path) -> anyhow::Result<()> {
    let file = home.join(".grok").join("auth.json");
    let text = fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let kept = keep_from(&text)?;
    fs::write(home.join("out").join("login.json"), kept.to_string())?;
    Ok(())
}

/// What's kept of Grok Build's sign-in (`auth.json`'s text): its first account's key, what
/// refreshes it, and the box's copy.
pub(super) fn keep_from(text: &str) -> anyhow::Result<Value> {
    let FirstEntry(first) = serde_json::from_str(text)?;
    let Some((name, Value::Object(entry))) = first else {
        return Err(stop!("Grok Build saved no sign-in."));
    };
    let Some(key) = entry.get("key") else {
        return Err(stop!("Grok Build's sign-in has no key."));
    };
    let (stamp, later) = expiry(entry.get("expires_at"))?;
    let mut boxed = entry.clone();
    for (k, v) in [
        ("key", json!(DUMMY)),
        ("refresh_token", json!(DUMMY)),
        ("expires_at", later),
        ("email", json!("agent@openherd.invalid")),
        ("first_name", json!("OpenHerd")),
        ("last_name", json!("agent")),
        ("profile_image_asset_id", Value::Null),
    ] {
        boxed.insert(k.to_string(), v);
    }
    let issuer = set_or(entry.get("oidc_issuer"), || json!("https://auth.x.ai"));
    let client = set_or(entry.get("oidc_client_id"), || {
        json!(name.rsplit("::").next().unwrap_or(&name))
    });
    let mut on_box = Map::new();
    on_box.insert(name, Value::Object(boxed));
    Ok(json!({
        "key": key,
        "refresh_token": entry.get("refresh_token").cloned().unwrap_or(Value::Null),
        "expires_at": stamp,
        "issuer": issuer,
        "client_id": client,
        "box": on_box,
    }))
}

/// `v` if it's set, or else `fallback`.
fn set_or(v: Option<&Value>, fallback: impl FnOnce() -> Value) -> Value {
    v.filter(|v| truthy(Some(v)))
        .cloned()
        .unwrap_or_else(fallback)
}

/// When the sign-in expires, in seconds since 1970, and what the box's copy says instead: a time
/// written as Grok wrote it (a date, or a number in seconds or milliseconds), ten years on.
pub(super) fn expiry(when: Option<&Value>) -> anyhow::Result<(Value, Value)> {
    if let Some(Value::String(date)) = when {
        let at = parse_date(&date.replace('Z', "+00:00"))
            .ok_or_else(|| stop!("Grok Build's sign-in has an expiry that isn't a date: {date}"))?;
        let stamp = (at - OffsetDateTime::UNIX_EPOCH).as_seconds_f64();
        return Ok((json!(stamp), json!("2036-01-01T00:00:00Z")));
    }
    let n = when.and_then(Value::as_number);
    let as_f64 = n.and_then(serde_json::Number::as_f64).unwrap_or(0.0);
    let scale: i32 = if as_f64 > 1e12 { 1000 } else { 1 };
    let stamp = as_f64 / f64::from(scale);
    let later = match n.and_then(serde_json::Number::as_i64) {
        Some(whole) => json!(whole + TEN_YEARS * i64::from(scale)),
        None if n.is_some() => json!(as_f64 + 315_360_000.0 * f64::from(scale)),
        None => json!(TEN_YEARS),
    };
    Ok((json!(stamp), later))
}

/// A date and time, as Python's `fromisoformat` reads it (one with no offset is read as UTC).
fn parse_date(text: &str) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(text, &Rfc3339)
        .or_else(|_| OffsetDateTime::parse(text, &Iso8601::DEFAULT))
        .ok()
        .or_else(|| {
            time::PrimitiveDateTime::parse(text, &Iso8601::DEFAULT)
                .ok()
                .map(time::PrimitiveDateTime::assume_utc)
        })
}

/// A JSON object's first entry, in the order it's written.
struct FirstEntry(Option<(String, Value)>);

impl<'de> Deserialize<'de> for FirstEntry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        /// Reads the first entry and skips the rest.
        struct First;
        impl<'de> Visitor<'de> for First {
            type Value = FirstEntry;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<FirstEntry, A::Error> {
                let first = map.next_entry::<String, Value>()?;
                while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(FirstEntry(first))
            }
        }
        d.deserialize_map(First)
    }
}
