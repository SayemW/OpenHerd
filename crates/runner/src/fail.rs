//! The runner's errors are for the person: each says what happened and what to do next.

use std::fmt;

/// An error shown as it is: its words already say what to do.
#[derive(Debug)]
pub(crate) struct Stop(pub(crate) String);

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Stop {}

/// Ends the run with a message for the person: `return Err(stop!("…{x}…"))`.
macro_rules! stop {
    ($($words:tt)*) => {
        anyhow::Error::new($crate::fail::Stop(format!($($words)*)))
    };
}
pub(crate) use stop;

/// What to show for an error: a [`Stop`] as it is, anything else with its causes.
pub(crate) fn said(e: &anyhow::Error) -> String {
    e.downcast_ref::<Stop>()
        .map_or_else(|| format!("{e:#}"), |s| s.0.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_shows_as_it_is() {
        assert_eq!(
            said(&stop!("Run it {} again.", "once")),
            "Run it once again."
        );
        let other = anyhow::anyhow!("inner").context("outer");
        assert_eq!(said(&other), "outer: inner");
    }
}
