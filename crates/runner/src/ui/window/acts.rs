//! What keys, pastes and clicks do in the window.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use ratatui::layout::Position;
use termina::Event;
use termina::event::{MouseEvent, MouseEventKind};

use super::Window;
use crate::ui::list::{Row, rows};
use crate::ui::live::Live;
use crate::ui::over::Over;
use crate::ui::page::target;
use crate::ui::pass::bytes;
use crate::ui::pick::pick_from;
use crate::ui::screen::{Key, key_of};
use crate::ui::view::{To, across, parts, stoppable};
use crate::ui::{Herd, Picked, State};

impl<H: Herd> Window<H> {
    /// Does what an event is for. What the window can't do ends it.
    pub(crate) fn act(&mut self, event: Event) -> Option<Picked> {
        let key = key_of(&event);
        if self.over.is_some() {
            self.answer(key);
            return None;
        }
        if self.live.is_none() {
            return self.home_key(key?);
        }
        if key == Some(Key::F1) {
            self.live = None;
            return None;
        }
        if let Event::Mouse(mouse) = event {
            return self.mouse(mouse, key);
        }
        self.type_in(event);
        None
    }

    /// Has the opened agent's terminal hear `event`.
    fn type_in(&self, event: Event) {
        if let (Some(live), Some(bytes)) = (&self.live, bytes(event)) {
            live.type_in(&bytes);
        }
    }

    /// The mouse with an agent's terminal open: its own there, and what's clicked elsewhere. A drag
    /// that began there stays its own until the button is let go.
    fn mouse(&mut self, mut mouse: MouseEvent, key: Option<Key>) -> Option<Picked> {
        let at = parts(self.area).terminal;
        let inside = at.contains(Position::new(mouse.column, mouse.row));
        if !inside && !self.dragging {
            return self.clicked(key?);
        }
        match mouse.kind {
            MouseEventKind::Down(_) => self.dragging = true,
            MouseEventKind::Up(_) => self.dragging = false,
            _ => {}
        }
        mouse.column = mouse.column.clamp(at.left(), at.right().saturating_sub(1)) - at.left();
        mouse.row = mouse.row.clamp(at.top(), at.bottom().saturating_sub(1)) - at.top();
        self.type_in(Event::Mouse(mouse));
        None
    }

    /// Does what a click is for, if it's on something.
    fn clicked(&mut self, key: Key) -> Option<Picked> {
        match self.spot(key)? {
            To::Row(Row::Home) | To::Back => {
                self.live = None;
                self.picked = Row::Home;
                None
            }
            To::Row(row) => {
                self.picked = row;
                // One that left joins its project again: a click by mistake isn't enough for that.
                if target(&self.now, &self.picked).is_some_and(|a| a.state.gone()) {
                    self.live = None;
                    return None;
                }
                self.enter()
            }
            To::Enter => self.enter(),
            To::Answer(_) => None,
        }
    }

    /// What's at a click.
    fn spot(&self, key: Key) -> Option<To> {
        let Key::Click { x, y } = key else {
            return None;
        };
        let at = Position::new(x, y);
        let spot = self.spots.iter().rfind(|(area, _)| area.contains(at));
        spot.map(|(_, to)| to.clone())
    }

    /// A key on Home.
    fn home_key(&mut self, key: Key) -> Option<Picked> {
        match key {
            Key::Up => self.pick(-1, true),
            Key::Down => self.pick(1, true),
            Key::Scroll(by) => self.pick(by, false),
            Key::Enter => return self.enter(),
            Key::Char('q' | 'Q') | Key::CtrlC => return Some(Picked::Close),
            Key::Char('a' | 'A') => self.over = Some(Over::Add(self.herd.add())),
            Key::Char('s' | 'S') => {
                if let Some(a) = stoppable(&self.now, &self.picked) {
                    self.over = Some(Over::Stop(a.name.clone(), a.project.clone(), 0));
                }
            }
            Key::Click { .. } => return self.clicked(key),
            _ => {}
        }
        None
    }

    /// Picks the row `by` further down: past the last, the first again if it goes `around`.
    fn pick(&mut self, by: isize, around: bool) {
        let rows = rows(&self.now, !across(&self.now, self.area));
        let at = rows.iter().position(|r| *r == self.picked).unwrap_or(0);
        let len = rows.len().cast_signed();
        let next = at.cast_signed() + by;
        let next = if around {
            next.rem_euclid(len)
        } else {
            next.clamp(0, len - 1)
        };
        self.picked = rows[next.cast_unsigned()].clone();
    }

    /// What Enter does: opens the agent that's picked, or says how to add one.
    fn enter(&mut self) -> Option<Picked> {
        let Some(name) = target(&self.now, &self.picked).map(|a| a.name.clone()) else {
            self.over = Some(Over::Add(self.herd.add()));
            return None;
        };
        self.open(&name)
    }

    /// Opens the agent's terminal; one that isn't running has to be brought back first.
    pub(super) fn open(&mut self, name: &str) -> Option<Picked> {
        let agent = self.now.agents.iter().find(|a| a.name == name)?;
        if agent.state == State::Starting {
            return None;
        }
        if !agent.state.runs() {
            return Some(Picked::Back(name.to_string()));
        }
        self.picked = Row::Agent(name.to_string());
        if self.live.as_ref().is_some_and(|l| l.name == name) {
            return None;
        }
        self.live = None;
        self.dragging = false;
        let size = self.terminal();
        let (news, wake) = (Arc::clone(&self.news), Arc::clone(&self.wake));
        let told = move || {
            news.fresh.store(true, Ordering::Release);
            wake();
        };
        let program = self.herd.terminal(name, size.width, size.height);
        match program.and_then(|p| Live::new(name, p, size, told)) {
            Ok(live) => self.live = Some(live),
            Err(e) => self.over = Some(Over::Wrong(format!("{name} can't be shown: {e}"))),
        }
        None
    }

    /// A key while something is in front.
    fn answer(&mut self, key: Option<Key>) {
        let answered = key.and_then(|k| self.spot(k));
        let Some(Over::Stop(name, _, picked)) = &mut self.over else {
            if matches!(
                key,
                Some(Key::Enter | Key::Esc | Key::CtrlC | Key::Click { .. })
            ) {
                self.over = None;
            }
            return;
        };
        let done = if let Some(To::Answer(i)) = answered {
            *picked = i;
            true
        } else if matches!(key, Some(Key::Esc | Key::CtrlC)) {
            *picked = 0;
            true
        } else {
            let key = key.filter(|k| !matches!(k, Key::Click { .. }));
            let (now, done) = pick_from(2, *picked, key, 0);
            *picked = now;
            done
        };
        if done {
            let stop = (*picked == 1).then(|| name.clone());
            self.over = None;
            if let Some(name) = stop {
                self.stop(name);
            }
        }
    }

    /// Has the agent leave its project.
    fn stop(&mut self, name: String) {
        match self.herd.stop(&name) {
            Ok(()) => {
                self.leaving.insert(name);
                self.learn();
            }
            Err(e) => self.over = Some(Over::Wrong(crate::fail::said(&e))),
        }
    }
}
