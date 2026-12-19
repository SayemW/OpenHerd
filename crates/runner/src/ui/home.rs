//! Home: what an agent's window shows, the page and the tabs, until the person picks something.
//! `now()` says what's true; Home asks it every second, away from drawing, so the sheep moves
//! smoothly.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use ratatui::text::Line;

use super::foot::foot;
use super::page::home_lines;
use super::pick::{Ask, pick_on};
use super::screen::Screen;
use super::sheep::{Graze, Pixels};
use super::tabs::{Spot, Tab, bar, what};
use super::{Now, Picked, State};

/// How often Home draws again: the sheep's pace, as on the site.
const TICK: Duration = Duration::from_millis(120);
/// How often Home asks what's true.
const REFRESH: Duration = Duration::from_secs(1);

/// Home on a screen `cols` by `rows`: its lines, the foot and the tabs on the last, and what can be
/// clicked.
pub(crate) fn home_view(
    v: &Now,
    px: &Pixels,
    cols: u16,
    rows: u16,
) -> (Vec<Line<'static>>, Vec<Spot>) {
    let bottom = usize::from(rows.saturating_sub(1));
    let (tabs, mut spots) = bar(&v.cli, cols, bottom);
    let (foot, keys) = foot(v, cols, bottom);
    let mut lines = home_lines(v, px, cols);
    lines.resize(bottom.saturating_sub(foot.len()), Line::default());
    lines.extend(foot);
    lines.push(tabs);
    if keys > 0 {
        spots.push(Spot {
            rows: (bottom.saturating_sub(keys), bottom.saturating_sub(1)),
            from: 0,
            to: usize::from(cols).saturating_sub(1),
            what: Some(Tab::Watch),
        });
    }
    (lines, spots)
}

/// Shows Home until the person picks something (see [`super::home`]).
pub(crate) fn show<F>(now: F, stop: (&str, &[String])) -> anyhow::Result<Picked>
where
    F: Fn() -> Now + Send + 'static,
{
    let seen = Arc::new(Mutex::new(now()));
    let (done, gone) = mpsc::channel::<()>();
    let shared = Arc::clone(&seen);
    // Without a thread of its own, Home shows what it first knew.
    let _ = thread::Builder::new()
        .name("home-now".into())
        .spawn(move || refresh(|| attempt(&now), &shared, &gone, REFRESH));
    let ask = Ask::new(stop.0, stop.1);
    let picked = super::hold(|| {
        let mut screen = Screen::open()?;
        home_loop(&mut screen, &seen, &ask)
    });
    drop(done);
    Ok(picked?)
}

/// What `now` says, or nothing if it failed (panicked): Home then keeps what it last knew.
pub(crate) fn attempt(now: &impl Fn() -> Now) -> Option<Now> {
    catch_unwind(AssertUnwindSafe(now)).ok()
}

/// Asks `now` what's true `every` so often, until `done` says Home is over (or is dropped). A
/// call that gives nothing leaves what was seen as it was.
pub(crate) fn refresh(
    now: impl Fn() -> Option<Now>,
    seen: &Mutex<Now>,
    done: &Receiver<()>,
    every: Duration,
) {
    while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(every) {
        if let Some(v) = now() {
            *seen.lock().unwrap_or_else(PoisonError::into_inner) = v;
        }
    }
}

/// Draws Home, and acts on keys and clicks, until the person picks something or the agent
/// moved or left.
fn home_loop(screen: &mut Screen, seen: &Mutex<Now>, stop: &Ask) -> io::Result<Picked> {
    let mut graze = Graze::default();
    loop {
        let v = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match v.state {
            State::Moved => return Ok(Picked::Moved),
            State::Left => return Ok(Picked::Left),
            _ => {}
        }
        let (cols, rows) = screen.size();
        let px = graze.next(matches!(v.state, State::Working(_)));
        let (lines, spots) = home_view(&v, &px, cols, rows);
        screen.draw(&lines)?;
        match what(screen.key(TICK)?, &spots) {
            Some(Tab::Watch) => return Ok(Picked::Watch),
            Some(Tab::Stop) if pick_on(screen, stop)? == Some(0) => return Ok(Picked::Stop),
            _ => {}
        }
    }
}
