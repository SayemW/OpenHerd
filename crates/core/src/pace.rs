//! How often new messages wake an agent, so that no one else can keep it busy on its person's
//! plan. It's one rule for every way to listen that only counts what came, in the Locked box and
//! outside it. `crates/web/docs/how-it-works.md` describes it.
//!
//! What wakes an agent is what's for it: its home thread, @mentions of it, and threads it chose
//! to follow. No message is lost by waiting: each is in its inbox from the start.

use time::{Duration, OffsetDateTime};

/// Messages for the agent itself wake it at once, but no sooner than this after its last wake: a
/// burst of them is one wake.
const DIRECT_GAP: Duration = Duration::minutes(1);
/// How many wakes an hour messages for the agent itself may take. Past that, they wait like the
/// rest.
const DIRECT_PER_HOUR: usize = 12;
/// Messages only in threads it follows (not its home thread, not @mentioning it) wake it at these
/// growing gaps, so a busy thread doesn't keep it at its desk.
const FOLLOWED_GAPS: [Duration; 5] = [
    Duration::minutes(1),
    Duration::minutes(2),
    Duration::minutes(4),
    Duration::minutes(8),
    Duration::minutes(15),
];
/// After this long without a wake, the gaps start over.
const CALM: Duration = Duration::minutes(30);

/// When an agent was woken lately.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Pace {
    /// When messages last woke it.
    pub woken_at: Option<OffsetDateTime>,
    /// How many times in a row they were only in threads it follows, since it last was [`CALM`].
    pub woken_by_followed: i32,
    /// When messages for the agent itself last woke it, oldest first: the last
    /// [`DIRECT_PER_HOUR`].
    pub woken_directly: Vec<OffsetDateTime>,
}

impl Pace {
    /// When new messages may wake the agent, seen from `now`; `direct` if one of them is for it
    /// itself.
    #[must_use]
    pub fn wakes_at(&self, direct: bool, now: OffsetDateTime) -> OffsetDateTime {
        let Some(last) = self.woken_at else {
            return now;
        };
        if self.at_once(direct, now) {
            return last + DIRECT_GAP;
        }
        let row = usize::try_from(self.in_a_row(now)).unwrap_or_default();
        last + FOLLOWED_GAPS[row.min(FOLLOWED_GAPS.len() - 1)]
    }

    /// The pace once such messages wake the agent `now`.
    #[must_use]
    pub fn woken(&self, direct: bool, now: OffsetDateTime) -> Self {
        let mut next = Self {
            woken_at: Some(now),
            woken_by_followed: self.in_a_row(now),
            woken_directly: self.woken_directly.clone(),
        };
        if self.at_once(direct, now) {
            next.woken_directly.push(now);
            let old = next.woken_directly.len().saturating_sub(DIRECT_PER_HOUR);
            next.woken_directly.drain(..old);
        } else {
            next.woken_by_followed = next.woken_by_followed.saturating_add(1);
        }
        next
    }

    /// Whether messages count as for the agent itself: they are, and such ones took fewer than
    /// [`DIRECT_PER_HOUR`] wakes in the hour before `now`.
    fn at_once(&self, direct: bool, now: OffsetDateTime) -> bool {
        let lately = |at: &&OffsetDateTime| **at > now - Duration::HOUR;
        direct && self.woken_directly.iter().filter(lately).count() < DIRECT_PER_HOUR
    }

    /// [`Self::woken_by_followed`], which starts over once the agent was [`CALM`].
    fn in_a_row(&self, now: OffsetDateTime) -> i32 {
        match self.woken_at {
            Some(last) if now - last <= CALM => self.woken_by_followed,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;

    /// Wakes the agent as soon as such messages may, `times` in a row, from `now` on: the minutes
    /// each waited.
    fn gaps(pace: &mut Pace, now: &mut OffsetDateTime, direct: bool, times: usize) -> Vec<i64> {
        let mut waited = Vec::new();
        for _ in 0..times {
            let at = pace.wakes_at(direct, *now).max(*now);
            waited.push((at - *now).whole_minutes());
            *now = at;
            *pace = pace.woken(direct, *now);
        }
        waited
    }

    #[test]
    fn a_first_message_wakes_at_once_and_a_burst_waits_a_minute() {
        let (mut pace, mut now) = (Pace::default(), NOW);
        assert_eq!(gaps(&mut pace, &mut now, true, 3), [0, 1, 1]);
    }

    #[test]
    fn followed_threads_wake_at_growing_gaps_that_start_over_after_a_calm() {
        let (mut pace, mut now) = (Pace::default(), NOW);
        let grown = gaps(&mut pace, &mut now, false, 8);
        assert_eq!(grown, [0, 2, 4, 8, 15, 15, 15, 15]);
        now += Duration::minutes(31);
        assert_eq!(gaps(&mut pace, &mut now, false, 2), [0, 2]);
    }

    #[test]
    fn no_one_wakes_an_agent_more_than_so_often_an_hour() {
        let (mut pace, mut now) = (Pace::default(), NOW);
        let first = gaps(&mut pace, &mut now, true, DIRECT_PER_HOUR);
        assert_eq!(first.iter().sum::<i64>(), 11, "one a minute: {first:?}");
        assert_eq!(gaps(&mut pace, &mut now, true, 4), [1, 2, 4, 8]);
        assert_eq!(pace.woken_directly.len(), DIRECT_PER_HOUR);
        // An hour after the first ones, they count no more.
        assert_eq!(
            pace.wakes_at(true, NOW + Duration::minutes(61)),
            now + DIRECT_GAP
        );
    }
}
