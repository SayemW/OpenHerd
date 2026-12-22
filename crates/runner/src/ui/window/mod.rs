//! The window: Home and the agents here, one of whose terminals can be open in it, until the person
//! closes it. What it knows and draws; what keys, pastes and clicks do is in [`acts`].

mod acts;

use std::collections::HashSet;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::{Rect, Size};
use termina::Event;

use super::colors::Look;
use super::list::Row;
use super::live::Live;
use super::over::Over;
use super::page::target;
use super::screen::Screen;
use super::sheep::Graze;
use super::view::{Scene, To, across, draw, parts};
use super::{Herd, Now, Open, Picked, State};

/// How often a sheep that grazes moves, as on the site.
const TICK: Duration = Duration::from_millis(120);
/// How long nothing has to change for the window to look at itself again.
const IDLE: Duration = Duration::from_secs(1);
/// The least time from one drawing to the next: a terminal that prints a lot is drawn at this pace.
const FRAME: Duration = Duration::from_millis(12);
/// How often it asks what's true.
const REFRESH: Duration = Duration::from_secs(1);

/// What's told by other threads: what's true, and that there's something to draw.
#[derive(Debug, Default)]
pub(crate) struct News {
    /// What's true now.
    now: Mutex<Now>,
    /// Whether anything changed since it was last drawn.
    fresh: AtomicBool,
}

impl News {
    /// What's true, whatever a thread that told it did.
    fn now(&self) -> Now {
        self.now
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells what's true now.
    pub(crate) fn tell(&self, now: Now) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
        self.fresh.store(true, Ordering::Release);
    }
}

/// Shows the window until the person closes it, or picks what it can't do itself.
pub(crate) fn show(herd: &Arc<impl Herd>, open: Open) -> anyhow::Result<Picked> {
    let news = Arc::new(News::default());
    news.tell(herd.now());
    let mut screen = Screen::open()?;
    let wake = screen.waker();
    let (done, gone) = mpsc::channel::<()>();
    let (asked, told, woken) = (Arc::clone(herd), Arc::clone(&news), wake.clone());
    // Without a thread of its own, the window shows what it first knew.
    let _ = thread::Builder::new()
        .name("window-now".into())
        .spawn(move || {
            refresh(
                || attempt(&*asked),
                &gone,
                REFRESH,
                |now| {
                    told.tell(now);
                    woken();
                },
            );
        });
    let mut window = Window::new(Arc::clone(herd), news, wake, open, screen.look());
    let picked = window.run(&mut screen);
    drop(done);
    Ok(picked?)
}

/// What `herd` says is true, or nothing if it failed (panicked).
pub(crate) fn attempt(herd: &impl Herd) -> Option<Now> {
    catch_unwind(AssertUnwindSafe(|| herd.now())).ok()
}

/// Asks what's true `every` so often, and tells it, until `done` says the window is over (or is
/// dropped). A question that gives nothing tells nothing.
pub(crate) fn refresh(
    ask: impl Fn() -> Option<Now>,
    done: &Receiver<()>,
    every: Duration,
    tell: impl Fn(Now),
) {
    while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(every) {
        if let Some(now) = ask() {
            tell(now);
        }
    }
}

/// A window, and what its person did in it.
pub(crate) struct Window<H> {
    /// The agents' side.
    herd: Arc<H>,
    /// What other threads tell.
    news: Arc<News>,
    /// Ends the wait for a key, once there's news.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// What's true now.
    now: Now,
    /// The row that's picked.
    picked: Row,
    /// The agent's terminal that's open.
    live: Option<Live>,
    /// What's in front.
    over: Option<Over>,
    /// The agents that were asked to leave in this window.
    leaving: HashSet<String>,
    /// The agent whose terminal opens first.
    first: Option<String>,
    /// Whether the person just added an agent.
    added: bool,
    /// The sheep.
    graze: Graze,
    /// Whether the mouse was pressed in the agent's terminal, and not let go yet.
    dragging: bool,
    /// How big it is.
    area: Rect,
    /// What can be clicked.
    spots: Vec<(Rect, To)>,
    /// How the terminal shows colors.
    look: Look,
}

impl<H: Herd> Window<H> {
    /// A window that shows what `open` says.
    pub(crate) fn new(
        herd: Arc<H>,
        news: Arc<News>,
        wake: impl Fn() + Send + Sync + 'static,
        open: Open,
        look: Look,
    ) -> Self {
        let added = open.added.is_some();
        let picked = open.added.or_else(|| open.agent.clone());
        Self {
            herd,
            news,
            wake: Arc::new(wake),
            now: Now::default(),
            picked: picked.map_or(Row::Home, Row::Agent),
            live: None,
            over: None,
            leaving: HashSet::new(),
            first: open.agent,
            added,
            graze: Graze::new(look),
            dragging: false,
            area: Rect::default(),
            spots: Vec::new(),
            look,
        }
    }

    /// Draws, and acts on keys and clicks, until the person closes it or picks what it can't do.
    fn run(&mut self, screen: &mut Screen) -> io::Result<Picked> {
        let mut drawn: Option<Instant> = None;
        loop {
            // What came right after the last drawing waits a moment for the rest of it.
            if let Some(rest) = drawn.and_then(|at| FRAME.checked_sub(at.elapsed())) {
                thread::sleep(rest);
            }
            self.learn();
            screen.frame(|f| self.draw(f))?;
            drawn = Some(Instant::now());
            for text in self.live.as_mut().map_or_else(Vec::new, Live::copied) {
                // To the person's clipboard, by their terminal.
                screen.put(format!("\x1b]52;c;{text}\x07"))?;
            }
            if let Some(name) = self.first.take()
                && let Some(picked) = self.open(&name)
            {
                return Ok(picked);
            }
            if let Some(picked) = self.wait(screen)? {
                return Ok(picked);
            }
        }
    }

    /// Waits until there's something to draw, and acts on keys and clicks meanwhile.
    fn wait(&mut self, screen: &mut Screen) -> io::Result<Option<Picked>> {
        let end = Instant::now() + if self.grazes() { TICK } else { IDLE };
        loop {
            if self.news.fresh.load(Ordering::Acquire) {
                return Ok(None);
            }
            let left = end.saturating_duration_since(Instant::now());
            let Some(event) = screen.event(left)? else {
                return Ok(None);
            };
            // A key for the agent draws nothing here: what it does there comes as news.
            let passed = self.live.is_some() && self.over.is_none();
            let resized = matches!(event, Event::WindowResized(_));
            if let Some(picked) = self.act(event) {
                return Ok(Some(picked));
            }
            if resized || !passed || self.live.is_none() || self.over.is_some() {
                return Ok(None);
            }
        }
    }

    /// Whether a sheep grazes in it now.
    fn grazes(&self) -> bool {
        let works = |s: &State| *s == State::Working;
        self.live.is_none() && self.now.agents.iter().any(|a| works(&a.state))
    }

    /// Takes in what other threads told.
    pub(crate) fn learn(&mut self) {
        self.news.fresh.store(false, Ordering::Release);
        self.now = self.news.now();
        if let Some(live) = &mut self.live {
            live.take_in();
        }
        // What it was asked shows at once, before it's known elsewhere.
        for a in &mut self.now.agents {
            if a.state == State::Leaving || !a.state.here() {
                self.leaving.remove(&a.name);
            } else if self.leaving.contains(&a.name) {
                a.state = State::Leaving;
            }
        }
        let here = |name: &str| self.now.agents.iter().any(|a| a.name == name);
        if matches!(&self.picked, Row::Agent(name) if !here(name)) {
            self.picked = Row::Home;
        }
        if let Some(live) = self.live.take_if(|live| live.over())
            && live.failed()
        {
            self.over = Some(Over::Wrong(format!(
                "{}'s terminal can't be shown now. To check the box, run: openherd doctor",
                live.name
            )));
        }
    }

    /// Draws it.
    pub(crate) fn draw(&mut self, frame: &mut Frame<'_>) {
        self.area = frame.area();
        if across(&self.now, self.area) && self.picked == Row::Home {
            // Home has no row there: what it stands for is picked.
            let agent = target(&self.now, &self.picked).or(self.now.agents.first());
            self.picked = agent.map_or(Row::Add, |a| Row::Agent(a.name.clone()));
        }
        let terminal = self.terminal();
        if let Some(live) = &mut self.live {
            live.resize(terminal);
        }
        let sheep = self.graze.next(self.grazes());
        let scene = Scene {
            now: &self.now,
            picked: &self.picked,
            open: self.live.as_ref(),
            over: self.over.as_ref(),
            added: self.added,
            sheep: &sheep,
            look: self.look,
        };
        self.spots = draw(&scene, frame);
    }

    /// The size an opened agent's terminal has here.
    fn terminal(&self) -> Size {
        let at = parts(self.area).terminal;
        Size::new(at.width.max(20), at.height.max(5))
    }
}
