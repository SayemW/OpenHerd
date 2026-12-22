//! When an app's usage comes back, as a time: from its own words, such as "try again at 3:04 PM",
//! "resets Dec 22 at 8:04 AM" or "retrying in 1h 12m".

use std::sync::LazyLock;

use interim::{Dialect, parse_date_string};
use regex::Regex;
use time::{Duration, OffsetDateTime, UtcOffset};

/// What stands before the time.
static LEAD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:resets?|try again|retrying)\s+(?:(at|on|in)\s+)?").ok());

/// How apps write dates that `interim` doesn't read: "Dec 25th", "Dec 22 at 8:04 AM", a zone.
static EXTRA: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(?P<day>\d)(?:st|nd|rd|th)\b|\s+at\b|\s*\([^)]*\)?").ok());

/// A wait: "82h27m25s", "1h 12m", "2 hours and 5 minutes".
static WAIT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let part = |unit: &str| format!(r"(?:(\d{{1,6}})\s*{unit}(?:\s*and)?\s*)?");
    let units = [
        "d(?:ays?)?",
        "h(?:(?:ou)?rs?)?",
        "m(?:in(?:ute)?s?)?",
        "s(?:ecs?|econds?)?",
    ];
    Regex::new(&format!("(?i)^{}$", units.map(part).concat())).ok()
});

/// How long ago a time with no date may be and still be today's: the words stay on the screen past
/// it. Longer ago, it's tomorrow's.
const JUST_PAST: Duration = Duration::hours(1);

/// The time `words` say, at `now` on this computer's clock, which the box's apps share. `None` for
/// words that name none, such as "resets over a rolling 24-hour window".
pub(crate) fn back_at(words: &str, now: OffsetDateTime) -> Option<OffsetDateTime> {
    let lead = LEAD.as_ref()?.captures(words)?;
    let rest = words.get(lead.get(0)?.end()..)?.trim();
    if let Some(wait) = wait(rest) {
        return now.checked_add(wait);
    }
    let now = if rest.contains("UTC)") {
        now.to_offset(UtcOffset::UTC)
    } else {
        now
    };
    let plain = EXTRA.as_ref()?.replace_all(rest, "$day");
    let at = parse_date_string(plain.trim(), now, Dialect::Us).ok()?;
    let dated = plain.trim_start().starts_with(|c: char| c.is_alphabetic());
    if dated && at < now - Duration::days(180) {
        // "Jan 2", said in December.
        at.replace_year(at.year() + 1).ok()
    } else if !dated && at < now - JUST_PAST {
        at.checked_add(Duration::DAY)
    } else {
        Some(at)
    }
}

/// How long `words` say to wait, if that's what they say.
fn wait(words: &str) -> Option<Duration> {
    let parts = WAIT.as_ref()?.captures(words)?;
    let units = [86_400, 3_600, 60, 1].iter().zip(1..);
    let seconds = units.map(|(unit, i)| {
        let n = parts.get(i).and_then(|n| n.as_str().parse::<i64>().ok());
        n.unwrap_or(0) * unit
    });
    Some(Duration::seconds(seconds.sum())).filter(|wait| wait.is_positive())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    const NOW: OffsetDateTime = datetime!(2026-12-22 06:27:55 -8);

    #[test]
    fn each_apps_words_give_a_time() {
        for (words, at) in [
            ("try again at 9:03 AM", datetime!(2026-12-22 09:03 -8)),
            ("resets 3pm", datetime!(2026-12-22 15:00 -8)),
            ("resets 3pm (Etc/UTC)", datetime!(2026-12-22 15:00 UTC)),
            (
                "resets 3am (America/Los_Angeles)",
                datetime!(2026-12-23 03:00 -8),
            ),
            ("Resets Dec 23 at 8:04 AM", datetime!(2026-12-23 08:04 -8)),
            (
                "try again at Dec 25th, 2026 3:04 PM",
                datetime!(2026-12-25 15:04 -8),
            ),
            ("resets Jan 2 at 3am", datetime!(2027-01-02 03:00 -8)),
            ("Resets in 82h27m25s", datetime!(2026-12-25 16:55:20 -8)),
            ("try again in 45 minutes", datetime!(2026-12-22 07:12:55 -8)),
            (
                "retrying in 3 days 4 hours",
                datetime!(2026-12-25 10:27:55 -8),
            ),
            ("retrying in 1h 12m", datetime!(2026-12-22 07:39:55 -8)),
            (
                "resets in 2 hours and 5 minutes",
                datetime!(2026-12-22 08:32:55 -8),
            ),
        ] {
            assert_eq!(back_at(words, NOW), Some(at), "{words}");
        }
    }

    #[test]
    fn a_time_just_past_is_todays() {
        let at = datetime!(2026-12-22 06:00 -8);
        assert_eq!(back_at("try again at 6:00 AM", NOW), Some(at));
    }

    #[test]
    fn words_with_no_time_give_none() {
        for words in [
            "resets over a rolling 24-hour window",
            "resets",
            "try again later",
            "",
            "resets soon",
        ] {
            assert_eq!(back_at(words, NOW), None, "{words}");
        }
    }
}
