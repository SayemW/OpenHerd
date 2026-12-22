//! The window: the list beside Home or across a small window, and what keys and clicks do.

use std::io;
use std::process::Child;
use std::sync::{Arc, Mutex};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use termina::Event;
use termina::event::{KeyCode, KeyEvent, Modifiers, MouseButton, MouseEventKind};

use super::keys::mouse;
#[cfg(unix)]
use super::soon;
use super::{FULL, busy, column_of, row, row_of, several};
use crate::ui::look::{BAR, PICKED};
use crate::ui::window::{News, Window};
use crate::ui::{Herd, Now, Open, Picked, State};

/// The agents, and what was asked for them.
#[derive(Default)]
struct Fake {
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
struct Shown {
    herd: Arc<Fake>,
    news: Arc<News>,
    window: Window<Fake>,
    term: Terminal<TestBackend>,
}

impl Shown {
    /// One `cols` by `rows` that shows `v`.
    fn new(v: Now, cols: u16, rows: u16) -> Self {
        let herd = Arc::new(Fake::default());
        let news = Arc::new(News::default());
        news.tell(v);
        let open = Open::default();
        let window = Window::new(Arc::clone(&herd), Arc::clone(&news), || {}, open, FULL);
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
    fn see(&mut self) -> Buffer {
        self.window.learn();
        self.term.draw(|f| self.window.draw(f)).unwrap();
        self.term.backend().buffer().clone()
    }

    /// Presses a key.
    fn press(&mut self, code: KeyCode) -> Option<Picked> {
        let picked = self.window.act(Event::Key(KeyEvent::from(code)));
        self.see();
        picked
    }

    /// Clicks where `text` shows.
    fn click(&mut self, text: &str) -> Option<Picked> {
        let buf = self.see();
        let y = row_of(&buf, text).unwrap_or_else(|| panic!("no {text}"));
        let x = column_of(&buf, y, text).unwrap();
        let down = MouseEventKind::Down(MouseButton::Left);
        let picked = self.window.act(mouse(down, x, y, Modifiers::NONE));
        self.see();
        picked
    }

    /// The rows that stand out as picked.
    fn picked(&mut self) -> Vec<String> {
        let buf = self.see();
        let stands_out = |y: &u16| (0..buf.area.width).any(|x| buf[(x, *y)].bg == PICKED);
        (0..buf.area.height)
            .filter(stands_out)
            .map(|y| row(&buf, y))
            .collect()
    }

    /// What was asked for the agents, and forgets it.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.herd.asked.lock().unwrap())
    }
}

#[test]
fn a_wide_window_lists_every_agent_beside_home() {
    let mut shown = Shown::new(several(), 120, 34);
    let buf = shown.see();
    let mut last = 0;
    for name in [
        "Home",
        "brave-fox-91",
        "cosy-sprout-66",
        "quick-cocoa-96",
        "calm-kiwi-12",
    ] {
        let y = (0..34).find(|&y| column_of(&buf, y, name).is_some_and(|x| x < 30));
        assert!(y.is_some_and(|y| y > last), "{name}");
        last = y.unwrap();
    }
    let rule = (0..33).all(|y| buf[(30, y)].symbol() == "│");
    assert!(rule, "a line between them");
    assert!(row_of(&buf, " Enter ").is_some(), "Home is there too");
}

#[test]
fn a_small_window_shows_the_agents_across_it_or_the_one_there_is() {
    let mut shown = Shown::new(several(), 80, 24);
    let buf = shown.see();
    let y = row_of(&buf, "brave-fox-91").unwrap();
    let line = row(&buf, y);
    assert!(
        line.contains("Claude Code") && line.contains("Reviewing PR #64"),
        "{line}"
    );
    assert!(line.trim_end().ends_with("working"), "{line}");
    assert!(row_of(&buf, "Latest in").is_some());
    assert_eq!(shown.picked().len(), 1, "one is picked from the start");
    // Alone, an agent gets the page.
    let mut alone = Shown::new(busy(State::Working), 80, 24);
    let buf = alone.see();
    assert!(row_of(&buf, "@brave-fox-91").is_some());
    assert!(row_of(&buf, " Enter ").is_some());
    assert!(alone.picked().is_empty());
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
fn arrows_go_through_the_rows_and_around() {
    for (cols, home) in [(120, 1), (80, 0)] {
        let mut shown = Shown::new(several(), cols, 34);
        let start = shown.picked();
        let mut seen = vec![start.clone()];
        // Its four agents, and adding one.
        for _ in 0..4 + home {
            shown.press(KeyCode::Down);
            let picked = shown.picked();
            assert_eq!(picked.len(), 1);
            assert!(!seen.contains(&picked), "{picked:?}");
            seen.push(picked);
        }
        shown.press(KeyCode::Down);
        assert_eq!(shown.picked(), start, "around");
        shown.press(KeyCode::Up);
        assert_eq!(shown.picked(), *seen.last().unwrap());
    }
}

#[test]
fn the_row_thats_picked_is_always_on_the_screen() {
    let mut v = several();
    let one = v.agents[0].clone();
    v.agents = (0..40)
        .map(|i| {
            let mut a = one.clone();
            a.name = format!("fox-{i}");
            a
        })
        .collect();
    for cols in [80, 120] {
        let mut shown = Shown::new(v.clone(), cols, 24);
        for _ in 0..45 {
            shown.press(KeyCode::Down);
            assert_eq!(shown.picked().len(), 1);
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
    shown.press(KeyCode::Down);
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
    shown.press(KeyCode::Down);
    shown.press(KeyCode::Char('s'));
    shown.click("Stop it, and leave");
    // It left between two looks, and another window brought it back.
    let mut left = several();
    left.agents[0].state = State::Left("now".into());
    shown.news.tell(left);
    shown.see();
    shown.news.tell(several());
    let row = row_of(&shown.see(), "brave-fox-91").unwrap();
    assert!(!super::row(&shown.see(), row).contains("leaving"));
}

#[test]
fn adding_an_agent_says_how_and_opens_the_site() {
    let mut shown = Shown::new(several(), 120, 34);
    for how in [KeyCode::Char('a'), KeyCode::Enter] {
        if how == KeyCode::Enter {
            shown.press(KeyCode::Up); // around, to the last row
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
