//! Keys, pastes and clicks on Windows: read from the console in UTF-16, as Microsoft's own editor
//! does (<https://github.com/microsoft/edit>), then by termina, as the escapes they are.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossterm_winapi::{Console, Handle, InputRecord};
use termina::{Event, Parser, PlatformTerminal, WindowSize};

use super::{Answer, Halves, types};

/// A question every console answers at once ("are you well?"): the answer ends a wait for keys.
const QUESTION: &str = "\x1b[5n";
/// How long the answer may take.
const PATIENCE: Duration = Duration::from_millis(500);

/// An event, or none for a wait that's to end.
type Said = io::Result<Option<Event>>;

/// Where the console's events come from: a thread that waits for them, until this is dropped.
pub(crate) struct Input {
    /// What it read.
    events: Receiver<Said>,
    /// Where it says so.
    say: Sender<Said>,
    /// Whether a wait is already to end.
    woken: Arc<AtomicBool>,
    /// Whether it's to end.
    ending: Arc<AtomicBool>,
    /// The thread.
    reader: JoinHandle<()>,
}

impl Input {
    /// The console's, once a terminal has it send keys as escapes.
    pub(crate) fn new(_: &PlatformTerminal) -> io::Result<Self> {
        let console = Console::from(Handle::current_in_handle()?);
        let (say, events) = mpsc::channel();
        let ending = Arc::new(AtomicBool::new(false));
        let (tell, end) = (say.clone(), Arc::clone(&ending));
        let reader = thread::Builder::new().name("keys".into()).spawn(move || {
            if let Err(e) = read(&console, &tell, &end) {
                let _ = tell.send(Err(e));
            }
        })?;
        Ok(Self {
            events,
            say,
            woken: Arc::default(),
            ending,
            reader,
        })
    }

    /// The next event, or none after `wait` or once woken ([`Input::waker`]).
    pub(crate) fn next(&self, wait: Duration) -> io::Result<Option<Event>> {
        match self.events.recv_timeout(wait) {
            Ok(Ok(None)) => {
                self.woken.store(false, Ordering::Release);
                Ok(None)
            }
            Ok(said) => said,
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// What ends a wait for an event from another thread.
    pub(crate) fn waker(&self) -> impl Fn() + Clone + Send + Sync + 'static {
        let (say, woken) = (self.say.clone(), Arc::clone(&self.woken));
        move || {
            if !woken.swap(true, Ordering::AcqRel) {
                let _ = say.send(Ok(None));
            }
        }
    }

    /// Has the thread end, so it takes no key that's meant for what comes after. `put` writes to
    /// the console.
    pub(crate) fn end(&self, put: impl FnOnce(&str)) {
        self.ending.store(true, Ordering::Release);
        put(QUESTION);
        let began = Instant::now();
        while !self.reader.is_finished() && began.elapsed() < PATIENCE {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Says each event of `console` to `say`, until `ending` or nothing listens.
fn read(console: &Console, say: &Sender<Said>, ending: &AtomicBool) -> io::Result<()> {
    let mut halves = Halves::default();
    let mut parser = Parser::default();
    let mut answer = Answer::default();
    loop {
        // Waits for one, then takes those that came with it. Once it's to end, one at a time: what
        // comes after the answer is for the shell.
        let mut records = vec![console.read_single_input_event()?];
        if !ending.load(Ordering::Acquire) {
            records.extend(console.read_console_input()?);
        }
        let mut units = Vec::new();
        for record in records {
            match record {
                InputRecord::KeyEvent(k)
                    if types(
                        k.key_down,
                        k.virtual_key_code,
                        k.virtual_scan_code,
                        k.u_char,
                    ) =>
                {
                    units.extend(std::iter::repeat_n(k.u_char, k.repeat_count.max(1).into()));
                }
                InputRecord::WindowBufferSizeEvent(to) => {
                    if let (Ok(cols @ 1..), Ok(rows @ 1..)) =
                        (u16::try_from(to.size.x), u16::try_from(to.size.y))
                    {
                        let size = WindowSize {
                            cols,
                            rows,
                            pixel_width: None,
                            pixel_height: None,
                        };
                        let _ = say.send(Ok(Some(Event::WindowResized(size))));
                    }
                }
                _ => {}
            }
        }
        if ending.load(Ordering::Acquire) {
            if units.into_iter().any(|unit| answer.ends(unit)) {
                return Ok(());
            }
            continue;
        }
        // An Esc with more behind it starts an escape: it isn't the key.
        let more = console.number_of_console_input_events()? > 0;
        parser.parse(halves.letters(units).as_bytes(), more);
        while let Some(event) = parser.pop() {
            // What the console answers to a question isn't the person's.
            if !event.is_escape() && say.send(Ok(Some(event))).is_err() {
                return Ok(());
            }
        }
    }
}
