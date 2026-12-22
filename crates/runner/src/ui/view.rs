//! What the window draws, and where: the list on the left with Home or an agent's terminal beside
//! it, or one of them alone in a small window, and the bar at the bottom.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::boxes::button;
use super::colors::Look;
use super::list::{self, Entry, Row};
use super::live::Live;
use super::look::{AMBER, BAR, BAR_INK, INK, RULE, paint};
use super::over::{Over, draw_over};
use super::page::{Page, alone, home, target};
use super::projects::projects;
use super::screen::put_lines;
use super::{Agent, Now, State};

/// From how many columns the list is beside the rest: an agent's app then has 70.
const BESIDE: u16 = 101;

/// What a click is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum To {
    /// A row of the list.
    Row(Row),
    /// The key on Home.
    Enter,
    /// The bar's way back from an agent.
    Back,
    /// An answer to the question in front.
    Answer(usize),
}

/// What there is to draw.
pub(crate) struct Scene<'a> {
    /// What's true now.
    pub(crate) now: &'a Now,
    /// The row that's picked.
    pub(crate) picked: &'a Row,
    /// The agent's terminal that's open.
    pub(crate) open: Option<&'a Live>,
    /// What's in front.
    pub(crate) over: Option<&'a Over>,
    /// Whether the person just added the agent.
    pub(crate) added: bool,
    /// The sheep, as it is now.
    pub(crate) sheep: &'a [Line<'static>],
    /// How the terminal shows colors.
    pub(crate) look: Look,
}

/// The parts of a window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Parts {
    /// The list's, where it's beside the rest.
    list: Option<Rect>,
    /// Home's.
    main: Rect,
    /// The opened agent's terminal's.
    pub(crate) terminal: Rect,
    /// The bar's.
    bar: Rect,
}

/// The parts of a window this big.
pub(crate) fn parts(area: Rect) -> Parts {
    let [top, bar] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    if area.width < BESIDE {
        return Parts {
            list: None,
            main: top,
            terminal: top,
            bar,
        };
    }
    let [list, _, main] = Layout::horizontal([
        Constraint::Length(list::COLS),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(top);
    // Two columns in, as Home's words are.
    let [_, terminal] = Layout::horizontal([Constraint::Length(2), Constraint::Min(0)]).areas(main);
    Parts {
        list: Some(list),
        main,
        terminal,
        bar,
    }
}

/// Whether Home is a list across the window: in a small one, when there's more than one agent to
/// pick from.
pub(crate) fn across(v: &Now, area: Rect) -> bool {
    area.width < BESIDE && (v.agents.len() > 1 || v.agents.first().is_some_and(|a| !a.state.here()))
}

/// Draws the window: what can be clicked, the last drawn last.
pub(crate) fn draw(scene: &Scene<'_>, frame: &mut Frame<'_>) -> Vec<(Rect, To)> {
    let (area, look) = (frame.area(), scene.look);
    let parts = parts(area);
    let mut spots = Vec::new();
    if let Some(at) = parts.list {
        let rows = usize::from(at.height);
        let rows = list::fit(
            list::narrow(scene.now, scene.picked, rows),
            scene.picked,
            rows,
        );
        put_list(frame, at, &rows, look, &mut spots);
        let rule = vec![Line::from(paint("│", RULE)); usize::from(at.height)];
        let beside = Rect {
            x: at.right(),
            width: 1,
            ..at
        };
        put_lines(frame.buffer_mut(), beside, &rule, look);
    }
    let bar = if let Some(live) = scene.open {
        let cursor = live.draw(frame.buffer_mut(), parts.terminal, look);
        if let (Some(at), None) = (cursor, scene.over) {
            frame.set_cursor_position(at);
        }
        spots.push((
            Rect {
                width: 26,
                ..parts.bar
            },
            To::Back,
        ));
        agent_bar(scene.now, &live.name, parts.list.is_some())
    } else {
        draw_home(scene, &parts, frame, &mut spots);
        home_bar(scene, usize::from(parts.bar.width))
    };
    let bar = across_bar(bar, usize::from(parts.bar.width));
    put_lines(frame.buffer_mut(), parts.bar, &[bar], look);
    if let Some(over) = scene.over {
        spots.clear();
        draw_over(over, parts.main, frame, look, &mut spots);
    }
    spots
}

/// Draws the list's lines in `at`.
fn put_list(
    frame: &mut Frame<'_>,
    at: Rect,
    rows: &[Entry],
    look: Look,
    spots: &mut Vec<(Rect, To)>,
) {
    for (entry, y) in rows.iter().zip(at.top()..at.bottom()) {
        let line = Rect { y, height: 1, ..at };
        put_lines(
            frame.buffer_mut(),
            line,
            std::slice::from_ref(&entry.line),
            look,
        );
        if let Some(row) = &entry.row {
            spots.push((line, To::Row(row.clone())));
        }
    }
}

/// Draws Home: its page, or in a small window the agents, and their projects in what's left.
fn draw_home(scene: &Scene<'_>, parts: &Parts, frame: &mut Frame<'_>, spots: &mut Vec<(Rect, To)>) {
    let (main, look) = (parts.main, scene.look);
    if across(scene.now, frame.area()) {
        let (cols, height) = (usize::from(main.width), usize::from(main.height));
        let list = list::wide(scene.now, scene.picked, cols);
        let rows = list::fit(list, scene.picked, height);
        put_list(frame, main, &rows, look, spots);
        let below = u16::try_from(rows.len())
            .unwrap_or(main.height)
            .min(main.height);
        let rest = Rect {
            y: main.y + below,
            height: main.height - below,
            ..main
        };
        let news = projects(
            scene.now,
            scene.picked,
            false,
            (cols, usize::from(rest.height)),
        );
        put_lines(frame.buffer_mut(), rest, &news, look);
        return;
    }
    let Page { lines, key } = home(
        scene.now,
        scene.picked,
        scene.added,
        scene.sheep,
        (main.width, main.height),
    );
    put_lines(frame.buffer_mut(), main, &lines, look);
    for y in key.filter_map(|i| u16::try_from(i).ok()) {
        spots.push((
            Rect {
                y: main.y + y,
                height: 1,
                ..main
            },
            To::Enter,
        ));
    }
}

/// The bar under Home, `cols` wide: its keys.
fn home_bar(scene: &Scene<'_>, cols: usize) -> (Vec<Span<'static>>, Option<Span<'static>>) {
    let v = scene.now;
    let working = v.agents.iter().filter(|a| a.state.runs()).count();
    let close = match working {
        0 => "close",
        1 => "close, it keeps working",
        _ => "close, they keep working",
    };
    let enter = match target(v, scene.picked).map(|a| &a.state) {
        None => Some("add"),
        Some(State::Starting) => None,
        Some(State::Stopped) => Some("start"),
        Some(State::Leaving) => Some("keep it"),
        Some(state) if state.gone() => Some("bring back"),
        Some(_) => Some("open"),
    };
    let mut keys = vec![("↑↓", "choose")];
    keys.extend(enter.map(|does| ("Enter", does)));
    if alone(v).is_some() && v.agents.len() == 1 {
        keys.remove(0);
        keys.push(("A", "add an agent"));
    }
    if stoppable(v, scene.picked).is_some() {
        keys.push(("S", "stop"));
    }
    // One space first, and three after each.
    let used: usize = keys
        .iter()
        .map(|(k, does)| k.width() + does.width() + 4)
        .sum();
    let fits = used + "Q ".width() + close.width() < cols;
    keys.push(("Q", if fits { close } else { "close" }));
    let on_bar = Style::new().fg(BAR_INK);
    let spans = keys.into_iter().flat_map(|(key, does)| {
        [
            Span::styled(key, Style::new().fg(INK).add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {does}   "), on_bar),
        ]
    });
    (std::iter::once(Span::raw(" ")).chain(spans).collect(), None)
}

/// The agent S stops: the one that's picked, or the only one.
pub(crate) fn stoppable<'a>(v: &'a Now, picked: &Row) -> Option<&'a Agent> {
    let agent = match picked {
        Row::Home => alone(v),
        _ => target(v, picked),
    };
    agent.filter(|a| !a.state.gone())
}

/// The bar under an agent's terminal: the way back. With no list beside it (`beside`), also
/// whether another agent needs its person.
fn agent_bar(v: &Now, open: &str, beside: bool) -> (Vec<Span<'static>>, Option<Span<'static>>) {
    let strong = |color| Style::new().fg(color).add_modifier(Modifier::BOLD);
    let left = vec![
        button("F1"),
        Span::styled(" Back to your agents", strong(INK)),
    ];
    let others = v.agents.iter().filter(|a| a.name != open);
    let right = match others.filter(|a| a.state.needs_person()).count() {
        n @ 1.. if !beside => Some(Span::styled(
            format!("{n} other{} you", if n == 1 { " needs" } else { "s need" }),
            strong(AMBER),
        )),
        _ => None,
    };
    (left, right)
}

/// A bar across the window: what's on its left, and on its right if there's room.
fn across_bar(
    (mut spans, right): (Vec<Span<'static>>, Option<Span<'static>>),
    cols: usize,
) -> Line<'static> {
    let used: usize = spans.iter().map(Span::width).sum();
    let room = cols.saturating_sub(used);
    match right {
        Some(right) if right.width() + 2 < room => {
            spans.push(Span::raw(" ".repeat(room - right.width() - 1)));
            spans.push(right);
            spans.push(Span::raw(" "));
        }
        _ => spans.push(Span::raw(" ".repeat(room))),
    }
    let bar = Style::new().bg(BAR);
    spans
        .into_iter()
        .map(|s| Span::styled(s.content, bar.patch(s.style)))
        .collect()
}
