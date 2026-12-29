//! Whether what an agent's listening found may wake it now ([`crate::pace`]).

use std::time::Duration;

use time::OffsetDateTime;

use super::Hub;
use crate::Result;
use crate::model::{Me, Peeked};
use crate::store::agents;
use crate::wakeup::Found;

/// The shortest pause before looking again at messages that have to wait.
const SOON: Duration = Duration::from_secs(1);

/// What an agent's listening found, and how long that has to wait yet.
#[derive(Debug, Clone, Copy)]
pub(super) struct Paced {
    new: Peeked,
    held: Option<Duration>,
}

impl Paced {
    /// What to tell the agent now: `None` if there are messages, but they have to wait.
    pub(super) fn told(self) -> Option<Peeked> {
        self.held.is_none().then_some(self.new)
    }
}

impl Found for Paced {
    fn found(&self) -> bool {
        self.held.is_none() && self.new.found()
    }

    fn again_in(&self) -> Option<Duration> {
        self.held
    }
}

impl Hub {
    /// `new`, the messages `me` hears, if there are any and they may wake it now, which this notes:
    /// so call it only with what then goes to `me`. Else, how long they have to wait yet.
    pub(super) async fn paced(&self, me: &Me, new: Peeked) -> Result<Paced> {
        let mut held = None;
        if new.found() {
            let (now, direct) = (OffsetDateTime::now_utc(), new.direct > 0);
            let last = agents::pace(&self.pool, me.id).await?;
            let at = last.wakes_at(direct, now);
            if at > now || !agents::wake(&self.pool, me.id, &last, &last.woken(direct, now)).await?
            {
                held = Some(Duration::try_from(at - now).unwrap_or(SOON).max(SOON));
            }
        }
        Ok(Paced { new, held })
    }
}
