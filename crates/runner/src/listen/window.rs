//! The agent's window. An agent opened in a terminal works while that window is open. Closing the
//! window stops it: it finishes its step, may post a last message, and leaves its project. The
//! box can't tell when a window closes (a closed window's `docker exec` lingers in it), so the
//! window itself says it's open, every few seconds, here on this computer (`agents/NAME.window`),
//! and the listener watches for that. An agent started with no terminal has no window, and runs
//! until it leaves.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;

use serde_json::{Map, Value, json};

use super::clock::{self, seconds};
use super::hearing::LOOK_SELDOM;
use super::process::take;
use crate::agents::meta_file;
use crate::paths::path;

/// Seconds between a window's "still open".
pub(crate) const WINDOW_BEAT: f64 = 5.0;
/// Seconds with no window before its agent leaves: time to undo a closing.
pub(crate) const WINDOW_GONE: f64 = 30.0;

/// The agent's window's heartbeat file.
pub(crate) fn window_file(name: &str) -> PathBuf {
    path(&["agents", &format!("{name}.window")])
}

/// A number in a window's file, as the runner wrote it (a number), or as text.
fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// What a window's file says.
fn read_window(file: &Path) -> Option<Map<String, Value>> {
    match serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()? {
        Value::Object(w) => Some(w),
        _ => None,
    }
}

/// The window that shows the agent: since when (which names it), its runner's pid, and when it
/// last said it's open. None for an agent that never had one.
pub(crate) fn window(name: &str) -> Option<Map<String, Value>> {
    read_window(&window_file(name))
}

/// Whether a window shows the agent now: it said so in the last three beats.
pub(crate) fn window_open(name: &str) -> bool {
    window(name).is_some_and(|w| {
        !w.is_empty() && clock::now() - number(w.get("beat")).unwrap_or(0.0) < 3.0 * WINDOW_BEAT
    })
}

/// Says, in `file`, that the window opened at `since` shows the agent. A window opened later
/// takes it over: then this one says nothing more, and false.
pub(crate) fn claim(file: &Path, since: f64) -> bool {
    let w = read_window(file).unwrap_or_default();
    if number(w.get("since")).is_some_and(|theirs| theirs > since) {
        return false;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(format!(".{}", std::process::id()));
    let text = json!({"since": since, "pid": std::process::id(), "beat": clock::now()});
    // A reader may hold the file open, on Windows: then next time.
    if std::fs::write(&tmp, text.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, file);
    }
    true
}

/// This window, showing the agent: it says so every few seconds until it's dropped.
#[derive(Debug)]
pub(crate) struct Window {
    /// When this window opened, in seconds since 1970: it names the window.
    pub(crate) since: f64,
    /// Dropped to stop the beating.
    stop: Option<Sender<()>>,
    /// The thread that beats.
    beating: Option<JoinHandle<()>>,
}

/// One beat of the window opened at `since`: it says, in `file`, that it's open, while the
/// agent's `record` is there. False once a later window took the agent.
pub(crate) fn window_beat(file: &Path, record: &Path, since: f64) -> bool {
    !record.exists() || claim(file, since)
}

/// Whether a window opened later than `since` (when this one opened) took the agent. One opened
/// earlier may still write, in the moment it reads: then this one takes it back at its next beat.
pub(crate) fn moved(name: &str, since: f64) -> bool {
    read_window(&window_file(name))
        .and_then(|w| number(w.get("since")))
        .is_some_and(|theirs| theirs > since)
}

impl Drop for Window {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(beating) = self.beating.take() {
            let _ = beating.join();
        }
    }
}

/// Makes this window the agent's: a window opened later takes it from an earlier one. It says
/// it's open every `WINDOW_BEAT` seconds, until it's dropped or a later window takes the agent.
/// Once the agent has left, and its record is gone, it says nothing (`window_beat`): leaving
/// removed the file, which a beat would write again.
pub(crate) fn claim_window(name: &str) -> anyhow::Result<Window> {
    let file = window_file(name);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let since = clock::now();
    claim(&file, since);
    let (stop, stopped) = channel::<()>();
    let (beat_file, record) = (file, meta_file(name));
    let time = clock::current();
    let beating = std::thread::spawn(move || {
        clock::on(time, || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(seconds(WINDOW_BEAT)) {
                if !window_beat(&beat_file, &record, since) {
                    break;
                }
            }
        });
    });
    Ok(Window {
        since,
        stop: Some(stop),
        beating: Some(beating),
    })
}

/// The listener's eye on the agent's window. `closed()` is true once the agent had a window and
/// none has said it's open for `WINDOW_GONE` seconds the listener saw pass: time this computer
/// slept doesn't count, since its windows slept too.
#[derive(Debug)]
pub(crate) struct Watch {
    /// The agent's name.
    name: String,
    /// Since when no window has shown it, if none does.
    missing: Option<f64>,
    /// When the listener last looked.
    last: f64,
}

impl Watch {
    /// Starts watching the agent's window.
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            missing: None,
            last: clock::now(),
        }
    }

    /// Whether the agent's window has been closed for `WINDOW_GONE` seconds.
    pub(crate) fn closed(&mut self) -> bool {
        let now = clock::now();
        let slept = now - self.last > 3.0 * WINDOW_BEAT + LOOK_SELDOM;
        self.last = now;
        if slept || window(&self.name).is_none() || window_open(&self.name) {
            self.missing = None;
            return false;
        }
        let missing = *self.missing.get_or_insert(now);
        now - missing >= WINDOW_GONE
    }
}

/// A mark that an agent is being started, so the box isn't stopped under it: a file this program
/// holds locked. It's gone when dropped, and says nothing once the program ended some other way
/// (its window closed halfway, say).
#[derive(Debug)]
pub(crate) struct Starting {
    /// The mark's file.
    mark: PathBuf,
    /// The mark, locked; None when another program starts the same agent.
    held: Option<File>,
}

impl Drop for Starting {
    fn drop(&mut self) {
        // Closed before it's removed, as Windows wants it.
        if self.held.take().is_some() {
            let _ = std::fs::remove_file(&self.mark);
        }
    }
}

/// Marks the agent as being started.
pub(crate) fn starting(name: &str) -> Starting {
    let mark = path(&["agents", &format!("{name}.starting")]);
    if let Some(dir) = mark.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let held = take(&mark).ok().flatten();
    Starting { mark, held }
}
