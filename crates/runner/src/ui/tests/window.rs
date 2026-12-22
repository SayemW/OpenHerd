//! The window: the list beside Home or across a small window, and what keys and clicks do.

use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, Cell};
use termina::Event;
use termina::event::{KeyCode, KeyEvent, Modifiers, MouseButton, MouseEventKind};

use super::keys::mouse;
#[cfg(unix)]
use super::soon;
use super::{FULL, busy, column_of, row, row_of, several};
use crate::ui::colors::Look;
use crate::ui::look::{BAR, PICKED};
use crate::ui::window::{News, Window};
use crate::ui::{Herd, Now, Open, Picked, State};

/// The agents, and what was asked for them.
#[derive(Default)]
pub(super) struct Fake {
    now: Mutex<Now>,
    asked: Mutex<Vec<String>>,
}

impl Herd for Fake {
    fn now(&self) -> Now {
        self.now.lock().unwrap().clone()
    }

    fn terminal(&self, name: &str, cols: u16, rows: u16) -> io::Result<Child> {
        let asked = format!("open {name} {cols}x{rows}");
        self.asked.lock().unwrap().push(asked);
        #[cfg(unix)]
        return Ok(super::live::shell(&format!(
            "printf 'the app of {name}'; cat >/dev/null"
        )));
        #[cfg(not(unix))]
        Err(io::Error::other("there's no shell here"))
    }

    fn stop(&self, name: &str) -> anyhow::Result<()> {
        self.asked.lock().unwrap().push(format!("stop {name}"));
        Ok(())
    }

    fn add(&self) -> String {
        self.asked.lock().unwrap().push("add".into());
        "openherd.ai/projects".into()
    }
}

/// A window on a test screen.
pub(super) struct Shown {
    herd: Arc<Fake>,
    news: Arc<News>,
    pub(super) window: Window<Fake>,
    term: Terminal<TestBackend>,
}

impl Shown {
    /// One `cols` by `rows` that shows `v`, in full color.
    pub(super) fn new(v: Now, cols: u16, rows: u16) -> Self {
        Self::on(v, (cols, rows), FULL)
    }

    /// One on a terminal that looks like `look`.
    pub(super) fn on(v: Now, (cols, rows): (u16, u16), look: Look) -> Self {
        let herd = Arc::new(Fake::default());
        let news = Arc::new(News::default());
        news.tell(v);
        let open = Open::default();
        let window = Window::new(Arc::clone(&herd), Arc::clone(&news), || {}, open, look);
        let term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
        let mut shown = Self {
            herd,
            news,
            window,
            term,
        };
        shown.see();
        shown
    }

    /// What it shows now.
    pub(super) fn see(&mut self) -> Buffer {
        self.window.learn();
        self.term.draw(|f| self.window.draw(f)).unwrap();
        self.term.backend().buffer().clone()
    }

    /// Presses a key.
    pub(super) fn press(&mut self, code: KeyCode) -> Option<Picked> {
        let picked = self.window.act(Event::Key(KeyEvent::from(code)));
        self.see();
        picked
    }

    /// Clicks where `text` shows: in the list, if it's there.
    fn click(&mut self, text: &str) -> Option<Picked> {
        let buf = self.see();
        let shows = (0..buf.area.height).filter_map(|y| Some((column_of(&buf, y, text)?, y)));
        let (x, y) = shows.min().unwrap_or_else(|| panic!("no {text}"));
        let down = MouseEventKind::Down(MouseButton::Left);
        let picked = self.window.act(mouse(down, x, y, Modifiers::NONE));
        self.see();
        picked
    }

    /// Goes down the list to the agent `name`.
    fn pick(&mut self, name: &str) {
        while !self.picked().concat().contains(name) {
            self.press(KeyCode::Down);
        }
    }

    /// What stands out as picked: rows under one another are one.
    pub(super) fn picked(&mut self) -> Vec<String> {
        let buf = self.see();
        let stands_out = |y: u16| -> String {
            let cells = (0..buf.area.width).map(|x| &buf[(x, y)]);
            let picked = cells.filter(|c| c.bg == PICKED);
            picked.map(Cell::symbol).collect()
        };
        let rows: Vec<String> = (0..buf.area.height).map(stands_out).collect();
        rows.split(String::is_empty)
            .filter(|one| !one.is_empty())
            .map(<[String]>::concat)
            .collect()
    }

    /// What was asked for the agents, and forgets it.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.herd.asked.lock().unwrap())
    }
}

#[test]
fn the_bar_is_the_bottom_row_across_the_window() {
    for (cols, rows) in [(80, 24), (120, 40), (60, 12), (40, 10)] {
        for v in [busy(State::Waiting), several(), Now::default()] {
            let buf = Shown::new(v, cols, rows).see();
            let barred = |y: u16| (0..cols).all(|x| buf[(x, y)].bg == BAR);
            assert!(barred(rows - 1), "{cols}x{rows}: {}", row(&buf, rows - 1));
            assert!(!(0..rows - 1).any(barred), "only the bottom row");
        }
    }
}

#[test]
fn q_and_ctrl_c_close_it_and_the_agents_work_on() {
    let mut shown = Shown::new(several(), 120, 34);
    assert_eq!(shown.press(KeyCode::Char('q')), Some(Picked::Close));
    let mut ctrl_c = KeyEvent::from(KeyCode::Char('c'));
    ctrl_c.modifiers = Modifiers::CONTROL;
    assert_eq!(shown.window.act(Event::Key(ctrl_c)), Some(Picked::Close));
    assert!(shown.asked().is_empty());
}

#[cfg(unix)]
#[test]
fn an_agent_opens_by_enter_or_a_click_and_f1_goes_back() {
    let mut shown = Shown::new(several(), 120, 34);
    // From Home: the one that asks something.
    assert_eq!(shown.press(KeyCode::Enter), None);
    assert_eq!(shown.asked(), ["open quick-cocoa-96 87x33"]);
    assert!(soon(
        || row_of(&shown.see(), "the app of quick-cocoa-96").is_some()
    ));
    // All beside the list is the app's: what the list says of it isn't said again above it.
    let buf = shown.see();
    assert_eq!(row_of(&buf, "the app of quick-cocoa-96"), Some(0));
    // Keys are the app's now.
    assert_eq!(shown.press(KeyCode::Char('q')), None);
    assert_eq!(shown.press(KeyCode::Char('s')), None);
    // Another, from the list; then the same again, which changes nothing.
    shown.click("cosy-sprout-66");
    shown.click("cosy-sprout-66");
    assert_eq!(shown.asked(), ["open cosy-sprout-66 87x33"]);
    assert!(soon(
        || row_of(&shown.see(), "the app of cosy-sprout-66").is_some()
    ));
    // The list shows who needs the person: the bar has the way back alone.
    assert_eq!(row(&shown.see(), 33).trim(), "F1  Back to your agents");
    shown.press(KeyCode::Function(1));
    let buf = shown.see();
    assert_eq!(row_of(&buf, "the app of"), None);
    assert!(row_of(&buf, " Enter ").is_some());
    // The bar's way back works too.
    shown.press(KeyCode::Enter);
    shown.click("Back to your agents");
    assert_eq!(row_of(&shown.see(), "the app of"), None);
}

#[cfg(unix)]
#[test]
fn in_a_small_window_an_opened_agent_fills_it() {
    let mut shown = Shown::new(several(), 80, 24);
    shown.press(KeyCode::Enter);
    let asked = shown.asked();
    assert!(asked[0].ends_with(" 80x23"), "{asked:?}");
    assert!(soon(|| column_of(&shown.see(), 0, "the app of") == Some(0)));
}

#[cfg(unix)]
#[test]
fn an_agent_whose_app_ends_goes_back_to_home() {
    let mut shown = Shown::new(busy(State::Working), 120, 34);
    shown.press(KeyCode::Enter);
    assert!(soon(|| row_of(&shown.see(), "the app of").is_some()));
    // The one that shows it is dropped here, as when it ends by itself.
    shown.press(KeyCode::Function(1));
    assert!(row_of(&shown.see(), "@brave-fox-91").is_some());
}

#[test]
fn one_that_isnt_running_is_brought_back() {
    let mut v = several();
    v.agents[1].state = State::Stopped;
    let mut shown = Shown::new(v.clone(), 120, 34);
    let back = |name: &str| Some(Picked::Back(name.into()));
    assert_eq!(shown.click("cosy-sprout-66"), back("cosy-sprout-66"));
    // One that left would join its project again: a click only picks it.
    assert_eq!(shown.click("calm-kiwi-12"), None);
    assert!(shown.picked().concat().contains("calm-kiwi-12"));
    assert_eq!(shown.press(KeyCode::Enter), back("calm-kiwi-12"));
    v.agents[1].state = State::Starting;
    let mut shown = Shown::new(v, 120, 34);
    assert_eq!(shown.click("cosy-sprout-66"), None, "it's on its way");
    assert!(shown.asked().is_empty());
}

#[test]
fn home_is_about_the_agent_thats_picked() {
    let mut v = busy(State::Waiting);
    let mut left = several().agents.remove(3);
    left.name = "sunny-maple-10".into();
    v.agents.push(left);
    let mut shown = Shown::new(v, 120, 34);
    assert!(row_of(&shown.see(), "@brave-fox-91  ·").is_some());
    shown.press(KeyCode::Up);
    let buf = shown.see();
    assert!(row_of(&buf, "@brave-fox-91  ·").is_none(), "it's the other");
    assert!(row_of(&buf, "@sunny-maple-10 left").is_some());
    assert!(row(&buf, 33).contains("Enter bring back"));
    let listed = shown.picked().concat();
    assert!(listed.contains("2 h ago"), "{listed}");
}

#[test]
fn stopping_an_agent_asks_first_and_shows_at_once() {
    let mut shown = Shown::new(several(), 120, 34);
    shown.press(KeyCode::Char('s'));
    assert!(row_of(&shown.see(), "Stop @").is_none(), "none is picked");
    shown.pick("brave-fox-91");
    // Enter keeps it, unless the other answer is picked.
    shown.press(KeyCode::Char('s'));
    assert!(row_of(&shown.see(), "Stop @brave-fox-91?").is_some());
    let picked = shown.picked().concat();
    assert!(
        picked.contains("Keep it") && !picked.contains("Stop it"),
        "{picked}"
    );
    shown.press(KeyCode::Enter);
    shown.press(KeyCode::Char('s'));
    shown.press(KeyCode::Down);
    shown.press(KeyCode::Escape);
    assert!(row_of(&shown.see(), "Stop @").is_none());
    assert!(shown.asked().is_empty());
    shown.press(KeyCode::Char('s'));
    shown.press(KeyCode::Down);
    shown.press(KeyCode::Enter);
    assert_eq!(shown.asked(), ["stop brave-fox-91"]);
    let of_fox = |shown: &mut Shown| shown.picked().concat();
    assert!(of_fox(&mut shown).contains("leaving"));
    shown.news.tell(several());
    assert!(
        of_fox(&mut shown).contains("leaving"),
        "until it's heard elsewhere"
    );
    // By mouse: the answer under the pointer.
    shown.press(KeyCode::Down);
    shown.press(KeyCode::Char('s'));
    shown.click("Stop it, and leave");
    assert_eq!(shown.asked(), ["stop cosy-sprout-66"]);
    // One that's leaving already can't be stopped again.
    shown.press(KeyCode::Char('s'));
    assert!(row_of(&shown.see(), "Stop @").is_none());
}

#[test]
fn an_agent_that_left_at_once_and_came_back_isnt_leaving() {
    let mut shown = Shown::new(several(), 120, 34);
    shown.pick("brave-fox-91");
    shown.press(KeyCode::Char('s'));
    shown.click("Stop it, and leave");
    // It left between two looks, and another window brought it back.
    let mut left = several();
    left.agents[0].state = State::Left("now".into());
    shown.news.tell(left);
    shown.see();
    shown.news.tell(several());
    assert_eq!(row_of(&shown.see(), "leaving"), None);
}

#[test]
fn adding_an_agent_says_how_and_opens_the_site() {
    let mut shown = Shown::new(several(), 120, 34);
    for how in [KeyCode::Char('a'), KeyCode::Enter] {
        if how == KeyCode::Enter {
            shown.press(KeyCode::Down); // under Home
        }
        shown.press(how);
        assert_eq!(shown.asked(), ["add"]);
        assert!(row_of(&shown.see(), "openherd.ai/projects").is_some());
        shown.press(KeyCode::Enter);
        assert!(row_of(&shown.see(), "openherd.ai/projects").is_none());
    }
}

#[test]
fn an_agent_added_in_another_window_shows_and_one_gone_isnt_picked() {
    let mut shown = Shown::new(busy(State::Working), 120, 34);
    assert!(row_of(&shown.see(), "quick-cocoa-96").is_none());
    shown.news.tell(several());
    assert!(row_of(&shown.see(), "quick-cocoa-96").is_some());
    shown.click("calm-kiwi-12");
    shown.news.tell(busy(State::Working));
    assert!(shown.picked().concat().contains("Home"));
}

#[test]
fn in_a_small_window_whats_said_is_whole() {
    let resets = "\"Resets Dec 22 at 8:04 AM (America/Los_Angeles)\"".to_string();
    // Home and its bar, but for what others wrote: how it goes, and what one needs.
    for state in [
        State::Waiting,
        State::Asking("OK".into()),
        State::OutOfUsage(Some(resets)),
    ] {
        let mut v = busy(state);
        (v.agents[0].doing, v.projects[0].latest) = (None, Ok(Vec::new()));
        let buf = Shown::new(v, 60, 18).see();
        assert_eq!(row_of(&buf, "…"), None, "{buf:?}");
    }
    // The questions in front.
    for key in ['a', 's'] {
        let mut shown = Shown::new(busy(State::Waiting), 60, 18);
        shown.press(KeyCode::Char(key));
        let buf = shown.see();
        assert_eq!(row_of(&buf, "…"), None, "{buf:?}");
    }
}

#[test]
fn an_agent_thats_starting_cant_be_opened_yet() {
    let keys = |state| row(&Shown::new(busy(state), 80, 24).see(), 23);
    assert!(keys(State::Waiting).contains("Enter"));
    assert!(!keys(State::Starting).contains("Enter"));
}
