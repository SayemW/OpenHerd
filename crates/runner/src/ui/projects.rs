//! The projects under Home: each has its name and page, its agents here and what they're doing, and
//! its latest messages, whoever wrote them. Where they don't all fit, they follow what's picked in
//! the list.

use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use super::list::Row;
use super::look::{AMBER, LINK, MUTED, RULE, bold, clip, paint, strong};
use super::page::{indented, plain, raw};
use super::{Agent, Now, Project, Said, State};

/// The most messages a project shows.
pub(crate) const MESSAGES: usize = 8;
/// How wide a project gets at most, and the box around the key.
pub(crate) const WIDE: usize = 84;
/// The widest a name gets beside its message, or what it's doing.
const NAME: usize = 24;
/// The rows of a project with one message: a blank one, its name and the message.
pub(crate) const LEAST: usize = 3;

/// A project, in lines.
struct Section {
    title: Line<'static>,
    /// What each agent here is doing.
    agents: Vec<Line<'static>>,
    /// Its latest messages, or a line that says there are none.
    news: Vec<Line<'static>>,
}

impl Section {
    /// How many rows it takes with its agents and one message, and the blank rows before each.
    fn whole(&self) -> usize {
        LEAST + self.agents.len() + usize::from(!self.agents.is_empty())
    }

    /// Its lines, with `news` of its messages.
    fn lines(self, news: usize) -> Vec<Line<'static>> {
        let mut lines = vec![Line::default(), self.title];
        if !self.agents.is_empty() {
            lines.extend(self.agents);
            lines.push(Line::default());
        }
        lines.extend(self.news.into_iter().take(news));
        lines
    }
}

/// The projects in `room` rows, `cols` wide. Their messages share the rows that are left. Without
/// room for all, first what the agents are doing goes (or always, if not asked for with `agents`);
/// then only as many projects show as fit, from the one that's `picked` on.
pub(crate) fn projects(
    v: &Now,
    picked: &Row,
    agents: bool,
    (cols, room): (usize, usize),
) -> Vec<Line<'static>> {
    if room < LEAST {
        return Vec::new();
    }
    let mut all: Vec<Section> = v.projects.iter().map(|p| section(v, p, cols)).collect();
    if !agents || all.iter().map(Section::whole).sum::<usize>() > room {
        for s in &mut all {
            s.agents.clear();
        }
    }
    let mut more = Vec::new();
    if all.len() * LEAST > room {
        // The last two rows say how many more there are.
        let shown = (room.saturating_sub(2) / LEAST).max(1);
        let hidden = all.len().saturating_sub(shown);
        all = all.split_off(of_picked(v, picked).min(hidden));
        all.truncate(shown);
        if hidden > 0 {
            let s = if hidden == 1 { "" } else { "s" };
            let words = format!("and {hidden} more project{s}   ↑↓ to see them");
            let words = paint(words, MUTED);
            more = vec![Line::default(), indented([words])];
        }
    }
    let used = all.iter().map(Section::whole).sum::<usize>() + more.len();
    if used > room && !more.is_empty() {
        // How many more there are matters more than the blank row above it.
        more.remove(0);
    }
    let news: Vec<usize> = all.iter().map(|s| s.news.len()).collect();
    let shares = share(&news, room.saturating_sub(used));
    let mut lines: Vec<Line<'static>> = all
        .into_iter()
        .zip(shares)
        .flat_map(|(s, news)| s.lines(news))
        .collect();
    lines.extend(more);
    lines.truncate(room);
    lines
}

/// Where the project of the agent that's picked is among the projects: the first, if none is.
fn of_picked(v: &Now, picked: &Row) -> usize {
    let Row::Agent(name) = picked else { return 0 };
    let agent = v.agents.iter().find(|a| a.name == *name);
    let at = agent.and_then(|a| v.projects.iter().position(|p| p.url == a.url));
    at.unwrap_or(0)
}

/// How many messages each project shows, of the `most` it has: one, and as many of the `left` rows
/// as the others get.
fn share(most: &[usize], mut left: usize) -> Vec<usize> {
    let mut shares = vec![1; most.len()];
    while left > 0 {
        let before = left;
        for (share, most) in shares.iter_mut().zip(most) {
            if *share < *most && left > 0 {
                *share += 1;
                left -= 1;
            }
        }
        if left == before {
            break;
        }
    }
    shares
}

/// How wide a line of a page `cols` wide gets, with the two columns before it: to where the box
/// around the key ends.
fn end(cols: usize) -> usize {
    cols.saturating_sub(4).min(WIDE) + 2
}

/// The latest messages in the project of `a`, the only agent here: the rest is above them.
pub(crate) fn latest(v: &Now, a: &Agent, cols: usize) -> Vec<Line<'static>> {
    let Some(p) = v.projects.iter().find(|p| p.url == a.url) else {
        return Vec::new();
    };
    let title = strong(format!("Latest in {}", plain(&p.name)));
    let mut lines = vec![Line::default(), indented([title])];
    lines.extend(news(v, p, end(cols)));
    lines
}

/// A project's lines.
fn section(v: &Now, p: &Project, cols: usize) -> Section {
    let wide = column(here(v).map(|a| plain(&a.name)));
    let end = end(cols);
    Section {
        title: title(p, end - 2),
        agents: here(v)
            .filter(|a| a.url == p.url)
            .map(|a| clip(&doing(a, wide), end))
            .collect(),
        news: news(v, p, end),
    }
}

/// The agents that are in their projects.
fn here(v: &Now) -> impl Iterator<Item = &Agent> {
    v.agents.iter().filter(|a| a.state.here())
}

/// A project's name, how many are online in it, and its page, `wide` columns wide: those that
/// there's room for.
fn title(p: &Project, wide: usize) -> Line<'static> {
    let mut spans = vec![bold(plain(&p.name), AMBER)];
    let online = p.online.map_or_default(|n| {
        let s = if n == 1 { "" } else { "s" };
        format!("  {n} agent{s} online")
    });
    let url = plain(&p.url);
    let mut room = wide.saturating_sub(spans[0].width());
    if online.width() < room {
        room -= online.width();
        spans.push(paint(online, MUTED));
    }
    // The line to it, a space on each side.
    if url.width() + 5 < room {
        let rule = "─".repeat(room - url.width() - 3);
        spans.extend([
            Span::raw("  "),
            paint(rule, RULE),
            Span::raw(" "),
            paint(url, LINK),
        ]);
    }
    indented(spans)
}

/// What an agent says it's doing, or else its state, its name `wide` columns wide.
fn doing(a: &Agent, wide: usize) -> Line<'static> {
    let doing = match (&a.doing, &a.state) {
        (Some(d), State::Working | State::Waiting) if !d.is_empty() => raw(d),
        (_, state) => paint(state.words(), MUTED),
    };
    indented([
        a.state.dot(),
        Span::raw(" "),
        Span::raw(padded(&plain(&a.name), wide)),
        doing,
    ])
}

/// A project's latest messages, the newest first, each `end` columns wide at most: those of the
/// agents here with their names in bold.
fn news(v: &Now, p: &Project, end: usize) -> Vec<Line<'static>> {
    let none = |words: &str| vec![indented([paint(words.to_string(), MUTED)])];
    let all = match &p.latest {
        Ok(all) if all.is_empty() => return none("Nothing yet"),
        Ok(all) => all,
        Err(why) => return none(why),
    };
    let everywhere = v
        .projects
        .iter()
        .filter_map(|p| p.latest.as_ref().ok())
        .flatten();
    let wide = column(everywhere.map(|m| plain(&m.who)));
    let ours =
        |m: &Said| here(v).any(|a| a.url == p.url && m.who.strip_prefix('@') == Some(&a.name));
    all.iter()
        .take(MESSAGES)
        .map(|m| {
            let who = padded(&plain(&m.who), wide);
            let line = indented([
                paint(format!("{:>4}  ", plain(&m.at)), MUTED),
                if ours(m) { strong(who) } else { Span::raw(who) },
                raw(&m.text),
            ]);
            clip(&line, end)
        })
        .collect()
}

/// How wide a column of names is.
pub(crate) fn column(names: impl Iterator<Item = String>) -> usize {
    widest(names).min(NAME)
}

/// How wide the widest of `words` is.
pub(crate) fn widest(words: impl Iterator<Item = String>) -> usize {
    words.map(|w| w.width()).max().unwrap_or(0)
}

/// `text` in a column `wide` columns wide, two more after it.
pub(crate) fn padded(text: &str, wide: usize) -> String {
    let text = clip(&Line::raw(text.to_string()), wide).to_string();
    let pad = " ".repeat(wide.saturating_sub(text.width()) + 2);
    text + &pad
}
