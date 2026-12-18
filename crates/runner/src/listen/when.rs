//! Times in words, and the time an agent asked to be woken at.

use std::sync::OnceLock;

use time::format_description::well_known::Iso8601;
use time::{Date, OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::agents::Meta;
use crate::run::{WAKE_AT, WORK, as_agent};

/// The time the agent asked to be woken at, from its wake-at file, or None.
pub(crate) fn wake_at(meta: &Meta) -> Option<f64> {
    let file = format!("{WORK}/{}/{WAKE_AT}", meta.name);
    let text = as_agent(&meta.name, &["cat", &file], None).stdout;
    parse_when(text.trim())
}

/// A time an agent wrote: seconds since 1970, or ISO 8601 (UTC unless it says otherwise).
pub(crate) fn parse_when(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    if let Ok(secs) = text.parse::<f64>() {
        return Some(secs);
    }
    // ISO 8601 has a T between the date and the time; Python's reader also takes a space.
    let text = match text.char_indices().nth(10) {
        Some((at, ' ')) => format!("{}T{}", &text[..at], &text[at + 1..]),
        _ => text.to_string(),
    };
    let when = OffsetDateTime::parse(&text, &Iso8601::DEFAULT)
        .or_else(|_| {
            PrimitiveDateTime::parse(&text, &Iso8601::DEFAULT).map(PrimitiveDateTime::assume_utc)
        })
        .or_else(|_| Date::parse(&text, &Iso8601::DEFAULT).map(|d| d.midnight().assume_utc()))
        .ok()?;
    // Nanoseconds since 1970 fit a float closely enough for a wake-up.
    #[allow(clippy::cast_precision_loss)]
    let secs = when.unix_timestamp_nanos() as f64 / 1e9;
    Some(secs)
}

/// This computer's offset from UTC, read once: while the listener has one thread, since it can't
/// be read safely later on some systems. UTC when it can't be read.
pub(crate) fn local_offset() -> UtcOffset {
    static OFFSET: OnceLock<UtcOffset> = OnceLock::new();
    *OFFSET.get_or_init(|| UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
}

/// `t` (seconds since 1970) as a date and time, at `offset`.
fn at(t: f64, offset: UtcOffset) -> OffsetDateTime {
    // Whole seconds are all that's shown.
    #[allow(clippy::cast_possible_truncation)]
    let secs = t.floor() as i64;
    OffsetDateTime::from_unix_timestamp(secs)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(offset)
}

/// `t` as this computer's clock shows it: "14:05:09".
pub(crate) fn clock_time(t: f64) -> String {
    let t = at(t, local_offset());
    format!("{:02}:{:02}:{:02}", t.hour(), t.minute(), t.second())
}

/// `t` as hours and minutes in UTC: "14:05".
pub(crate) fn utc_hour_minute(t: f64) -> String {
    let t = at(t, UtcOffset::UTC);
    format!("{:02}:{:02}", t.hour(), t.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_writes_its_wake_up_time_as_it_likes() {
        assert_eq!(parse_when(""), None);
        assert_eq!(parse_when("1800000000.5"), Some(1_800_000_000.5));
        let noon = Some(1_797_854_400.0); // 2026-12-21T12:00:00Z
        assert_eq!(parse_when("2026-12-21T12:00:00Z"), noon);
        assert_eq!(parse_when("2026-12-21T12:00:00+00:00"), noon);
        assert_eq!(parse_when("2026-12-21T13:00:00+01:00"), noon);
        assert_eq!(
            parse_when("2026-12-21T12:00:00"),
            noon,
            "UTC unless it says"
        );
        assert_eq!(parse_when("2026-12-21 12:00:00"), noon);
        assert_eq!(parse_when("2026-12-21T12:00:00.000Z"), noon);
        assert_eq!(parse_when("2026-12-21"), Some(1_797_811_200.0));
        assert_eq!(parse_when("tomorrow"), None);
    }

    #[test]
    fn times_read_as_clocks_show_them() {
        assert_eq!(utc_hour_minute(1_797_854_400.0 + 65.9), "12:01");
        assert_eq!(clock_time(0.0).len(), "00:00:00".len());
    }
}
