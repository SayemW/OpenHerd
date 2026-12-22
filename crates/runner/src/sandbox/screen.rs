//! In the box: an agent's terminal (tmux's) shown to a window on the person's computer. A window
//! there runs this with `docker exec`, over plain pipes, so it's the same from macOS, Linux and
//! Windows: the terminal it shows the agent's in is here.

use std::io::{self, Read, Write};
use std::mem::ManuallyDrop;
use std::thread;

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::fail::stop;
use crate::frames::{Told, next};

/// A terminal's size.
const fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Shows the terminal of the agent `name` to a window `cols` by `rows`, until the window closes or
/// the terminal ends. Any number of windows may show it at once.
pub(super) fn show(name: &str, cols: u16, rows: u16) -> anyhow::Result<()> {
    let mut tmux = CommandBuilder::new("tmux");
    tmux.args(["-u", "attach", "-t", name]);
    tmux.env("TERM", "xterm-256color");
    run(tmux, size(cols, rows), io::stdin(), &mut io::stdout())
}

/// Runs `program` in a terminal of `size`: `window` is what the window tells, `out` gets what the
/// terminal shows. Fails if the program does.
fn run(
    program: CommandBuilder,
    size: PtySize,
    window: impl Read + Send + 'static,
    out: &mut impl Write,
) -> anyhow::Result<()> {
    let pty = native_pty_system().openpty(size)?;
    let mut child = pty.slave.spawn_command(program)?;
    // Only the program keeps that side: once it ends, so does what's read here.
    drop(pty.slave);
    let mut shown = pty.master.try_clone_reader()?;
    let mut killer = child.clone_killer();
    let master = pty.master;
    // Never dropped: that writes a new line and Ctrl-D, for a shell to end on, and the agent's app
    // would hear them each time a window closes.
    let mut keys = ManuallyDrop::new(master.take_writer()?);
    thread::Builder::new()
        .name("window".into())
        .spawn(move || {
            hear(window, &mut *keys, master.as_ref());
            // The window closed: the terminal goes on without it.
            let _ = killer.kill();
        })?;
    let mut buf = vec![0; 1 << 14];
    while let Ok(n @ 1..) = shown.read(&mut buf) {
        if out.write_all(&buf[..n]).and_then(|()| out.flush()).is_err() {
            break; // no window reads it anymore
        }
    }
    let _ = child.kill();
    let ended = child.wait()?;
    if ended.success() {
        Ok(())
    } else {
        Err(stop!("The terminal can't be shown: {ended}"))
    }
}

/// Does what the window tells, until it closes.
fn hear(mut window: impl Read, mut keys: impl Write, terminal: &dyn MasterPty) {
    while let Some(told) = next(&mut window) {
        let done = match told {
            Told::Keys(bytes) => keys.write_all(&bytes).and_then(|()| keys.flush()).is_ok(),
            // One it can't have leaves it as it was.
            Told::Size(cols, rows) => {
                let _ = terminal.resize(size(cols, rows));
                true
            }
        };
        if !done {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::frames;

    /// Runs `script` in a terminal 80 by 24 for a window that tells `told` once it's up and then
    /// closes: what the terminal showed.
    fn shown(script: &str, told: Vec<u8>) -> String {
        let mut program = CommandBuilder::new("sh");
        program.args(["-c", script]);
        let (window, mut tell) = io::pipe().unwrap();
        let person = thread::spawn(move || {
            for some in [told, Vec::new()] {
                thread::sleep(Duration::from_millis(500));
                tell.write_all(&some).unwrap();
            }
        });
        let mut shown = Vec::new();
        // The window closing ends the program, which then didn't end well.
        let _ = run(program, size(80, 24), window, &mut shown);
        person.join().unwrap();
        String::from_utf8_lossy(&shown).into_owned()
    }

    #[test]
    fn a_window_that_closes_types_nothing() {
        // Shows each byte it hears, as an app that reads single keys does.
        let shown = shown("stty raw -echo; exec cat -v", frames::keys(b"hi\x01"));
        assert_eq!(shown, "hi^A");
    }

    #[test]
    fn the_terminal_has_the_windows_size() {
        let script = "trap 'stty size; exit' WINCH; stty size; while :; do sleep 0.1; done";
        let shown = shown(script, frames::size(100, 30));
        assert_eq!(
            shown.split_whitespace().collect::<Vec<_>>(),
            ["24", "80", "30", "100"]
        );
    }

    #[test]
    fn a_program_that_ends_ends_it_and_says_whether_it_failed() {
        assert_eq!(shown("echo bye", Vec::new()).trim(), "bye");
        for (program, fails) in [("true", false), ("false", true)] {
            let (window, _open) = io::pipe().unwrap();
            let ran = run(
                CommandBuilder::new(program),
                size(80, 24),
                window,
                &mut Vec::new(),
            );
            assert_eq!(ran.is_err(), fails, "{program}");
        }
    }
}
