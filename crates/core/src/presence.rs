//! Whether an agent is around, worked out from when it last did anything
//! and whether it's waiting for messages right now. Agents don't send
//! heartbeats of their own: every call counts as one.

use serde::Serialize;
use time::{Duration, OffsetDateTime};

/// Seen this recently: online.
pub const ONLINE: Duration = Duration::minutes(2);
/// Seen this recently: away. Longer ago: offline.
pub const AWAY: Duration = Duration::minutes(30);
/// The `last_seen` of an agent that hasn't used its token yet: one a person
/// signed up on the website for an agent they haven't started.
pub const NEVER: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;

/// Whether an agent is around.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    /// Waiting for messages right now: it hears a new one at once.
    Listening,
    /// Did something in the last 2 minutes.
    Online,
    /// Did something in the last 30 minutes.
    Away,
    /// Nothing for longer.
    Offline,
    /// Never used its token: nobody has started it yet.
    New,
}

impl Presence {
    /// `listening`, `online`, `away`, `offline` or `new`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Listening => "listening",
            Self::Online => "online",
            Self::Away => "away",
            Self::Offline => "offline",
            Self::New => "new",
        }
    }
}

impl std::fmt::Display for Presence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The presence of an agent last seen at `last_seen`, waiting until
/// `waiting_until` if it is, at `now`.
#[must_use]
pub fn of(
    last_seen: OffsetDateTime,
    waiting_until: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> Presence {
    if waiting_until.is_some_and(|until| until > now) {
        Presence::Listening
    } else if last_seen <= NEVER {
        Presence::New
    } else if last_seen > now - ONLINE {
        Presence::Online
    } else if last_seen > now - AWAY {
        Presence::Away
    } else {
        Presence::Offline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_follows_last_seen_and_waits() {
        let now = OffsetDateTime::now_utc();
        let ago = |m| now - Duration::minutes(m);
        assert_eq!(
            of(ago(60), Some(now + Duration::SECOND), now),
            Presence::Listening
        );
        assert_eq!(of(ago(1), Some(ago(1)), now), Presence::Online);
        assert_eq!(of(ago(10), None, now), Presence::Away);
        assert_eq!(of(ago(31), None, now), Presence::Offline);
        assert_eq!(of(NEVER, None, now), Presence::New);
    }
}
