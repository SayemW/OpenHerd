//! A window that's closed: the agents work on, and the person hears so, once, from the window's
//! own program as it ends. Nothing else keeps track of windows: each is only a view of the agents
//! here, and any number may be open.

use std::io::{self, Write};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use super::clock;
use super::process::listener_pid;
use super::terminal::{detach_window, notify};
use crate::agents::agents;

/// Seconds within which windows close together.
const TOGETHER: f64 = 1.0;

/// Whether this program shows a window.
pub(super) static OPEN: AtomicBool = AtomicBool::new(false);

/// A closed window's last things, done once. Who comes second waits until they're done.
static CLOSED: Once = Once::new();

/// Tells the person, if this window is closed from now on, that their agents work on. (Closing it
/// from its own screen says so there.)
pub(crate) fn tell_if_closed() {
    if OPEN.swap(true, Ordering::Relaxed) {
        return;
    }
    // Without the thread, `Ending` tells them.
    let _ = std::thread::Builder::new()
        .name("window-closed".into())
        .spawn(|| {
            let time = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if time
                .and_then(|t| t.block_on(async { closing()?.await }))
                .is_ok()
            {
                CLOSED.call_once(closed);
                #[allow(clippy::exit)] // its window is gone: there's nothing to go back to
                std::process::exit(1);
            }
        });
}

/// Held until the program ends. One whose terminal is gone often fails at reading or writing it,
/// and ends (panics, even) before it hears of the closing: the person is told first all the same.
pub(crate) struct Ending;

impl Drop for Ending {
    fn drop(&mut self) {
        ending(&mut io::stdout());
    }
}

/// The program ends. Only writing to `terminal` says whether it's gone: a Mac still calls it one.
pub(super) fn ending(terminal: &mut dyn Write) {
    let mut gone = || {
        let plain = terminal.write_all(b"\x1b[0m"); // which it is already
        plain.and_then(|()| terminal.flush()).is_err()
    };
    if OPEN.load(Ordering::Relaxed) && gone() {
        CLOSED.call_once(closed);
    }
}

/// Heard from now on: this window's terminal closes, or something ends this program (`SIGTERM`).
/// Ctrl-C isn't heard here, and does what it does without this.
#[cfg(unix)]
pub(super) fn closing() -> io::Result<impl Future<Output = io::Result<()>>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut hangup = signal(SignalKind::hangup())?;
    let mut end = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = hangup.recv() => {}
            _ = end.recv() => {}
        }
        Ok(())
    })
}

/// Heard from now on: this window's console closes. Windows then gives this program 5 seconds.
#[cfg(windows)]
pub(super) fn closing() -> io::Result<impl Future<Output = io::Result<()>>> {
    let mut close = tokio::signal::windows::ctrl_close()?;
    Ok(async move {
        close.recv().await;
        Ok(())
    })
}

/// What's left to do as this window closes. Of windows that close together (their terminal app was
/// quit), one tells the person.
pub(super) fn closed() {
    crate::run::terminal_closes();
    detach_window();
    let one = crate::lock::now("closing.lock").ok().flatten();
    if one.is_some() {
        let all = agents();
        let working: Vec<&str> = all
            .iter()
            .map(|m| m.name.as_str())
            .filter(|name| listener_pid(name).is_some())
            .collect();
        if let Some(text) = works_on(&working) {
            notify("OpenHerd", &text);
            clock::sleep(TOGETHER);
        }
    }
}

/// What the person hears of the agents that work on.
pub(super) fn works_on(agents: &[&str]) -> Option<String> {
    match agents {
        [] => None,
        [one] => Some(format!("{one} keeps working. Type openherd to see it.")),
        all => Some(format!(
            "Your {} agents keep working. Type openherd to see them.",
            all.len()
        )),
    }
}
