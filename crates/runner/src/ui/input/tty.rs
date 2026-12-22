//! Keys, pastes and clicks on macOS and Linux: termina reads them from the terminal.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use termina::{Event, EventReader, PlatformTerminal, Terminal as _};

/// Where a terminal's events come from.
pub(crate) struct Input(EventReader);

impl Input {
    /// Those of `terminal`.
    #[allow(clippy::unnecessary_wraps, reason = "on Windows it can fail")]
    pub(crate) fn new(terminal: &PlatformTerminal) -> io::Result<Self> {
        Ok(Self(terminal.event_reader()))
    }

    /// The next event, or none after `wait` or once woken ([`Input::waker`]).
    pub(crate) fn next(&self, wait: Duration) -> io::Result<Option<Event>> {
        // What a terminal answers to a question isn't the person's.
        let theirs = |e: &Event| !e.is_escape();
        if self.0.poll(Some(wait), theirs)? {
            self.0.read(theirs).map(Some)
        } else {
            Ok(None)
        }
    }

    /// What ends a wait for an event from another thread.
    pub(crate) fn waker(&self) -> impl Fn() + Clone + Send + Sync + 'static {
        let waker = Arc::new(self.0.waker());
        // One that can't wake it: the wait ends by itself soon enough.
        move || drop(waker.wake())
    }
}
