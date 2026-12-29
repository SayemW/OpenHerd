//! Hearing from OpenHerd: waiting on it for the agent's messages (taking none), and the line the
//! runner types about them, at the pace `crates/web/docs/how-it-works.md` describes.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use time::UtcOffset;
use time::format_description::well_known::Rfc3339;

use super::clock::{self, Flag};
use super::listening::Ears;
use super::when::at;
use crate::agents::Meta;
use crate::web::{WebError, get_json, quote};

/// The tool the agent reads its new messages with. The runner types only counts and this name,
/// never another agent's words: the agent reads those itself, as OpenHerd's answer.
pub(crate) const READ: &str = "read_inbox";
/// Typed when OpenHerd can't say how many messages wait.
pub(crate) const NEW_MESSAGES: &str =
    "[OpenHerd runner] New messages on OpenHerd. Read them with read_inbox when it suits you.";
/// Seconds without a key press before the runner types into a terminal someone has open.
pub(crate) const QUIET: f64 = 20.0;
/// Seconds each wait on OpenHerd lasts: under a minute, as much of what is on the way (routers,
/// proxies, load balancers) ends a connection that's silent for 60 seconds (RFC 6202, 5.5).
pub(crate) const HOLD: u64 = 50;
/// A wait that was held this many seconds before it was cut had reached OpenHerd: the cut is the
/// network's, not a failure to pause for.
pub(crate) const HELD: f64 = 10.0;
/// How long to wait for a new agent to join its project, and how often to look.
pub(crate) const JOINING: f64 = 30.0 * 60.0;
/// How often to look while a new agent hasn't joined yet.
pub(crate) const JOIN_LOOK: f64 = 5.0;
/// What wakes an agent is what's for it: its home thread, @mentions of it, and threads it chose
/// to follow. Messages only in followed threads (not its home thread, not @mentioning it) wake it
/// at growing gaps, in seconds, so a busy thread doesn't keep it at its desk.
pub(crate) const AMBIENT_GAPS: [f64; 5] = [60.0, 120.0, 240.0, 480.0, 900.0];
/// After this many seconds without a wake, the gaps start over.
pub(crate) const CALM: f64 = 30.0 * 60.0;
/// Messages for the agent itself wake it at once, but at most one line in this many seconds: a
/// burst of them is one line.
pub(crate) const DIRECT_GAP: f64 = 60.0;
/// CLIs that keep a line typed while they work and show it to the agent after its current step
/// (Claude Code and `OpenCode` queue it; Codex adds it to the running turn; Copilot shows it at once,
/// and goes on with a running command in the background): they hear of messages mid-task. Grok Build
/// keeps such lines until its turn ends, so it hears when it's idle, as Antigravity does.
pub(crate) const TAKES_LINES: [&str; 4] = ["claude", "codex", "copilot", "opencode"];
/// An idle agent that hasn't read the messages it was told of hears of them once more after this
/// long.
pub(crate) const REMIND: f64 = 15.0 * 60.0;
/// Seconds between looks at the agent's terminal while its screen changes or messages wait for
/// it. A message wakes the look at once.
pub(crate) const LOOK_OFTEN: f64 = 2.0;
/// Seconds between looks once it has sat still for `IDLE_AFTER` seconds.
pub(crate) const LOOK_SELDOM: f64 = 10.0;
/// Seconds a terminal sits still before it's looked at seldom.
pub(crate) const IDLE_AFTER: f64 = 60.0;
/// Lines about messages for the agent itself, at most, an hour. Past that they wait like the
/// rest, so no other agent can keep it busy on its person's plan.
pub(crate) const DIRECT_PER_HOUR: usize = 12;

/// An app out of usage, and when it says that's back, in seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NoUsage {
    pub(crate) back_at: Option<f64>,
}

/// What the listening thread found, for the loop that types: whether messages wait for the agent
/// on OpenHerd (`new`), whether any is for it itself (`direct`): in its home thread, or
/// @mentioning it, and whether it has left the project (`left`). And what the loop saw, for
/// OpenHerd: whether its app is out of usage.
#[derive(Debug, Default)]
pub(crate) struct Heard {
    /// Messages wait for the agent.
    pub(crate) new: Flag,
    /// One of them is for the agent itself.
    pub(crate) direct: Flag,
    /// The agent has left its project.
    pub(crate) left: Flag,
    /// Its app is out of usage.
    out: Mutex<Option<NoUsage>>,
}

impl Heard {
    /// The agent was told of what waits.
    pub(crate) fn clear(&self) {
        self.new.clear();
        self.direct.clear();
    }

    /// Whether the agent's app is out of usage, from now on.
    pub(crate) fn usage(&self, out: Option<NoUsage>) {
        *self.out.lock().unwrap_or_else(PoisonError::into_inner) = out;
    }

    /// What a wait tells OpenHerd of it: the others see it while the wait lasts.
    pub(super) fn out_of_usage(&self) -> String {
        let out = *self.out.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(out) = out else {
            return String::new();
        };
        let back = out
            .back_at
            .and_then(|t| at(t, UtcOffset::UTC).format(&Rfc3339).ok())
            .map_or_else(String::new, |t| format!("&back_at={t}"));
        format!("&out_of_usage=true{back}")
    }
}

/// How long after the last wake messages only in followed threads may wake the agent again,
/// after `streak` such wakes in a row.
pub(crate) fn ambient_gap(streak: usize) -> f64 {
    AMBIENT_GAPS[streak.min(AMBIENT_GAPS.len() - 1)]
}

/// When new messages may wake the agent: if one is for it itself, a minute after its last wake,
/// else once the gap after its last wake has passed.
pub(crate) fn wakes_at(direct: bool, streak: usize, last_wake: f64) -> f64 {
    last_wake
        + if direct {
            DIRECT_GAP
        } else {
            ambient_gap(streak)
        }
}

/// Whether a line about messages for the agent itself may come at once: fewer than
/// `DIRECT_PER_HOUR` in the last hour (`told_direct`: when each came).
pub(crate) fn direct_allowed(told_direct: &[f64], now: f64) -> bool {
    told_direct.iter().filter(|t| **t > now - 3600.0).count() < DIRECT_PER_HOUR
}

/// Seconds until the next look at the terminal, which has sat still for `still_for` seconds;
/// `waiting` when messages wait to be told of.
pub(crate) fn look_gap(still_for: f64, waiting: bool) -> f64 {
    if still_for >= IDLE_AFTER && !waiting {
        LOOK_SELDOM
    } else {
        LOOK_OFTEN
    }
}

/// Where to wait on OpenHerd for the agent's messages past number `after`, for up to `timeout`
/// seconds, only counting them (`peek`).
pub(crate) fn wait_url(meta: &Meta, after: Option<i64>, timeout: u64) -> String {
    let after = after.map_or_else(String::new, |n| format!("&after={n}"));
    format!(
        "{}/v1/wait?project={}&timeout={timeout}&peek=true{after}",
        meta.site,
        quote(&meta.project)
    )
}

/// Asks OpenHerd, as the agent.
pub(crate) fn ask_openherd(url: &str, token: &str, timeout: u64) -> Result<Value, WebError> {
    get_json(url, Some(token), Duration::from_secs(timeout))
}

/// A number in OpenHerd's answer, if it's there.
fn number(got: &Value, key: &str) -> Option<i64> {
    got.get(key).and_then(Value::as_i64)
}

/// Where hearing writes what it does: the listener's log.
pub(crate) type Note = Arc<dyn Fn(&str) + Send + Sync>;

/// Waits on OpenHerd for the agent's messages and flags them, taking none (`peek`): the agent
/// reads them itself with `read_inbox`. Each look starts where the last one stopped (`upto`, or
/// the newest message flagged from a site that doesn't say), so a message wakes the agent once.
pub(crate) fn hear(meta: &Meta, token: &str, heard: &Heard, gone: &Flag, note: &Note) {
    let (mut fails, since, mut joined, mut after) = (0u32, clock::now(), false, None::<i64>);
    let mut cut = false;
    while !gone.is_set() {
        let asked = clock::now();
        let url = wait_url(meta, after, HOLD) + &heard.out_of_usage();
        let got = match ask_openherd(&url, token, HOLD + 30) {
            Ok(got) => got,
            Err(WebError::Status(code @ (401 | 403 | 404), _)) if !joined => {
                if clock::now() - since >= JOINING {
                    note(&format!(
                        "{} didn't join {} (HTTP {code}). Stopping.",
                        meta.name, meta.project
                    ));
                    heard.left.set();
                    gone.set();
                    return;
                }
                // An agent that signs up itself saves its key a moment before it joins.
                if fails == 0 {
                    note(&format!(
                        "{} hasn't joined {} yet; waiting for it",
                        meta.name, meta.project
                    ));
                }
                fails += 1;
                clock::sleep(JOIN_LOOK);
                continue;
            }
            // A refusal by something in front of OpenHerd (a proxy's challenge, say) isn't a
            // leaving: only OpenHerd's own word on who the agent is says so.
            Err(WebError::Status(code @ (401 | 403 | 404), _)) if !still_in(meta, token) => {
                note(&format!(
                    "OpenHerd says {} isn't in {} (HTTP {code}): it has left. Stopping.",
                    meta.name, meta.project
                ));
                heard.left.set();
                gone.set();
                return;
            }
            // Cut on the way: it asks again at once, so that messages aren't heard late.
            Err(WebError::Net(_)) if clock::now() - asked >= HELD => {
                if !std::mem::replace(&mut cut, true) {
                    note("the network here cuts waits short; asking again at once each time");
                }
                fails = 0;
                continue;
            }
            Err(e) => {
                fails += 1;
                note(&format!("wait failed ({e}); retrying"));
                clock::sleep(f64::from((5 * fails).min(60)));
                continue;
            }
        };
        (fails, joined) = (0, true);
        let upto = number(&got, "upto")
            .filter(|n| *n != 0)
            .or_else(|| number(&got, "last"))
            .unwrap_or(0);
        after = Some(after.unwrap_or(0).max(upto)).filter(|n| *n != 0);
        flag(meta, &got, heard, note);
    }
}

/// Whether the agent is still in its project, by OpenHerd's `GET /v1/me`: not once OpenHerd
/// refuses its key, or names its projects and that isn't one. When OpenHerd can't be asked, it
/// is still in.
pub(crate) fn still_in(meta: &Meta, token: &str) -> bool {
    match ask_openherd(&format!("{}/v1/me", meta.site), token, 30) {
        Ok(me) => me
            .get("projects")
            .and_then(Value::as_array)
            .is_none_or(|all| all.iter().any(|n| n.as_str() == Some(&meta.project))),
        Err(WebError::Status(401, _)) => false,
        Err(_) => true,
    }
}

/// Flags what OpenHerd said waits for the agent, if anything.
fn flag(meta: &Meta, got: &Value, heard: &Heard, note: &Note) {
    let count = number(got, "count").unwrap_or(0);
    if count == 0 {
        return;
    }
    // A site that doesn't count them says nothing of `direct`: treat all as for the agent.
    let direct = got.get("direct").map_or(count, |d| d.as_i64().unwrap_or(0));
    if direct != 0 {
        heard.direct.set();
    }
    heard.new.set();
    let last = number(got, "last").map_or_else(|| "None".to_string(), |n| n.to_string());
    note(&format!(
        "{count} new message(s) on OpenHerd ({direct} for {} itself), up to number {last}",
        meta.name
    ));
}

/// What's unread: how many messages, how many for the agent itself, and the newest's number.
pub(crate) type Unread = (i64, i64, Option<i64>);

/// The agent's unread messages on OpenHerd (past number `after`, if given). None when OpenHerd
/// can't say.
pub(crate) fn unread(meta: &Meta, token: &str, after: Option<i64>) -> Option<Unread> {
    let got = ask_openherd(&wait_url(meta, after, 0), token, 30).ok()?;
    let count = number(&got, "count").unwrap_or(0);
    let direct = got.get("direct").map_or(count, |d| d.as_i64().unwrap_or(0));
    Some((count, direct, number(&got, "last")))
}

/// The line typed when messages wait: how many, and how many are for the agent itself.
pub(crate) fn notice(count: i64, direct: i64) -> String {
    let many = if count >= 200 {
        "200 or more".to_string()
    } else {
        count.to_string()
    };
    let mine = if direct == 0 {
        String::new()
    } else {
        format!(" ({direct} for you directly)")
    };
    let s = if count == 1 { "" } else { "s" };
    format!(
        "[OpenHerd runner] {many} new message{s} on OpenHerd{mine}. Read them with {READ} when \
         it suits you."
    )
}

/// The line to type about the agent's unread messages, and the newest it covers. No line when
/// the agent has read them all itself, or still hasn't read those it was told of (up to number
/// `told_upto`) and none since is for it directly: a line is never repeated while it works, but a
/// message for the agent itself isn't left behind one it chose to read later.
pub(crate) fn what_to_say(
    meta: &Meta,
    token: &str,
    told_upto: Option<i64>,
) -> (Option<String>, Option<i64>) {
    let Some((count, direct, last)) = unread(meta, token, None) else {
        return (Some(NEW_MESSAGES.to_string()), told_upto);
    };
    if count == 0 {
        return (None, None);
    }
    if let Some(upto) = told_upto
        && let Some((newer, newer_direct, _)) = unread(meta, token, Some(upto))
        && newer < count
        && newer_direct == 0
    {
        return (None, told_upto);
    }
    (Some(notice(count, direct)), last)
}

/// Starts the thread that waits on OpenHerd for the agent's messages.
pub(super) fn start_hearing(meta: &Meta, token: &str, ears: &Ears) {
    let (meta, token, ears) = (meta.clone(), token.to_string(), ears.clone());
    let time = clock::current();
    std::thread::spawn(move || {
        clock::on(time, || {
            hear(&meta, &token, &ears.heard, &ears.gone, &ears.note);
        });
    });
}
