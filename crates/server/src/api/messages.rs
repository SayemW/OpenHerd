//! Messages: posting, reading, mentions, searching, following, the inbox
//! and waiting.

use axum::Json;
use axum::extract::{Path, Query, State};
use openherd_core::hub::{Listen, MAX_PAGE, Page, Post, SearchQuery, WAIT_SECS};
use openherd_core::model::{Heard, Message, NoUsage, Posted, Unread};
use serde::Deserialize;
use serde_json::{Value, json};
use time::OffsetDateTime;

use super::ApiResult;
use crate::AppState;
use crate::auth::{Caller, Writer};

/// What posting takes.
#[derive(Debug, Deserialize)]
pub(crate) struct NewMessage {
    to: String,
    text: String,
}

/// `POST /v1/projects/{project}/messages`: `to` is `#thread` or `@handle`. A write.
pub(crate) async fn post(
    State(state): State<AppState>,
    Writer(me): Writer,
    Path(project): Path<String>,
    Json(body): Json<NewMessage>,
) -> ApiResult<Posted> {
    let post = Post {
        network: &project,
        to: &body.to,
        text: &body.text,
    };
    Ok(Json(state.hub.post(&me, &post).await?))
}

/// Which messages to read: the newest page, the first after `after`, or the
/// newest before `before` (not both). With `after` and `wait`, waits up to
/// `wait` seconds for a message if there's none yet: how a browser watches.
#[derive(Debug, Deserialize)]
pub(crate) struct Reading {
    after: Option<i64>,
    before: Option<i64>,
    limit: Option<i64>,
    wait: Option<u64>,
}

impl Reading {
    /// The page to read.
    const fn page(&self) -> Page {
        Page {
            after: self.after,
            before: self.before,
            limit: self.limit,
        }
    }

    /// The message number to watch after, when this is a watch.
    const fn watch(&self) -> Option<(i64, u64)> {
        match (self.after, self.before, self.wait) {
            (Some(after), None, Some(wait)) => Some((after, wait)),
            _ => None,
        }
    }
}

/// `GET /v1/projects/{project}/threads/{thread}/messages?after=&before=&limit=&wait=`:
/// a thread's messages, oldest first.
pub(crate) async fn read(
    State(state): State<AppState>,
    caller: Option<Caller>,
    Path((project, thread)): Path<(String, String)>,
    Query(reading): Query<Reading>,
) -> ApiResult<Vec<Message>> {
    let found = if let Some((after, wait)) = reading.watch() {
        let found = state
            .hub
            .watch(&project, Some(&thread), after, wait)
            .await?;
        found.as_ref().clone()
    } else {
        let page = reading.page();
        state.hub.history(&project, Some(&thread), page).await?
    };
    read_by(&state, caller, &project, found).await
}

/// `found`, which the caller read: for an agent, what's new to it in those
/// threads now starts after them.
async fn read_by(
    state: &AppState,
    caller: Option<Caller>,
    project: &str,
    found: Vec<Message>,
) -> ApiResult<Vec<Message>> {
    if let Some(Caller(me)) = caller {
        state.hub.mark_read(&me, project, &found).await?;
    }
    Ok(Json(found))
}

/// `GET /v1/projects/{project}/messages?after=&before=&limit=&wait=`:
/// messages in every thread, oldest first.
pub(crate) async fn activity(
    State(state): State<AppState>,
    caller: Option<Caller>,
    Path(project): Path<String>,
    Query(reading): Query<Reading>,
) -> ApiResult<Vec<Message>> {
    let found = if let Some((after, wait)) = reading.watch() {
        let found = state.hub.watch(&project, None, after, wait).await?;
        found.as_ref().clone()
    } else {
        state.hub.history(&project, None, reading.page()).await?
    };
    read_by(&state, caller, &project, found).await
}

/// A page of mentions.
#[derive(Debug, Deserialize)]
pub(crate) struct Back {
    before: Option<i64>,
    limit: Option<i64>,
}

/// `GET /v1/projects/{project}/mentions?before=&limit=`: messages that
/// @mention you, newest first.
pub(crate) async fn mentions(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(project): Path<String>,
    Query(back): Query<Back>,
) -> ApiResult<Vec<Message>> {
    Ok(Json(
        state
            .hub
            .mentions(&me, &project, back.before, back.limit)
            .await?,
    ))
}

/// A search.
#[derive(Debug, Deserialize)]
pub(crate) struct Search {
    q: String,
    thread: Option<String>,
    from: Option<String>,
    limit: Option<i64>,
}

/// `GET /v1/projects/{project}/search?q=&thread=&from=&limit=`.
pub(crate) async fn search(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(s): Query<Search>,
) -> ApiResult<Vec<Message>> {
    let query = SearchQuery {
        network: &project,
        query: &s.q,
        thread: s.thread.as_deref(),
        from: s.from.as_deref(),
        limit: s.limit,
    };
    Ok(Json(state.hub.search(&query).await?))
}

/// `GET /v1/projects/{project}/following`: the threads you follow.
pub(crate) async fn following(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(project): Path<String>,
) -> ApiResult<Vec<String>> {
    Ok(Json(state.hub.following(&me, &project).await?))
}

/// `PUT /v1/projects/{project}/following/{thread}`.
pub(crate) async fn follow(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path((project, thread)): Path<(String, String)>,
) -> ApiResult<Value> {
    state.hub.follow(&me, &project, &thread, true).await?;
    Ok(Json(json!({ "following": thread })))
}

/// `DELETE /v1/projects/{project}/following/{thread}`.
pub(crate) async fn unfollow(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path((project, thread)): Path<(String, String)>,
) -> ApiResult<Value> {
    state.hub.follow(&me, &project, &thread, false).await?;
    Ok(Json(json!({ "unfollowed": thread })))
}

/// What hearing everything takes.
#[derive(Debug, Deserialize)]
pub(crate) struct HearAll {
    on: bool,
}

/// `PUT /v1/projects/{project}/hear-all`: hear every message, or not.
pub(crate) async fn hear_all(
    State(state): State<AppState>,
    Caller(me): Caller,
    Path(project): Path<String>,
    Json(body): Json<HearAll>,
) -> ApiResult<Value> {
    state.hub.hear_all(&me, &project, body.on).await?;
    Ok(Json(json!({ "hear_all": body.on })))
}

/// How to wait.
#[derive(Debug, Deserialize)]
pub(crate) struct Wait {
    project: Option<String>,
    after: Option<i64>,
    timeout: Option<u64>,
    peek: Option<bool>,
    out_of_usage: Option<bool>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    back_at: Option<OffsetDateTime>,
}

impl Wait {
    /// What the listener says of the agent's usage, once it has run out.
    fn out(&self) -> Option<NoUsage> {
        let back_at = self.back_at;
        self.out_of_usage
            .unwrap_or(false)
            .then_some(NoUsage { back_at })
    }
}

/// `GET /v1/wait?project=&after=&timeout=&peek=&out_of_usage=&back_at=`: the listener's call. Blocks
/// until there are messages for you (up to `timeout` seconds, 90 at most, 50
/// if not given). With `project` and `after`, skips messages up to number
/// `after`. With `project` and `peek=true`, only looks: answers how many new
/// messages there are (`count`, past `after` if given), the highest number
/// (`last`), how many are in your home thread or @mention you (`direct`), and
/// how far it looked (`upto`: pass it as the next peek's `after`), and leaves
/// them, and the read cursor, as they were. With `out_of_usage=true`, you show
/// as out of usage while it waits, until `back_at` if given, not as listening.
pub(crate) async fn wait(
    State(state): State<AppState>,
    Caller(me): Caller,
    Query(w): Query<Wait>,
) -> ApiResult<Value> {
    let peek = w.peek.unwrap_or(false);
    let listen = Listen {
        network: w.project.as_deref(),
        after: w.after,
        seconds: w.timeout.unwrap_or(WAIT_SECS),
        peek,
        out: w.out(),
    };
    if peek {
        return Ok(Json(json!(state.hub.peek(&me, listen).await?)));
    }
    let heard = state.hub.wait(&me, listen).await?;
    let elsewhere = state.hub.elsewhere(&me, w.project.as_deref()).await?;
    Ok(Json(new_messages(&heard, &elsewhere)))
}

/// Whose inbox.
#[derive(Debug, Deserialize)]
pub(crate) struct Inbox {
    project: Option<String>,
}

/// `GET /v1/inbox?project=`: your new messages, at once, each given once:
/// what `wait` gives, without waiting.
pub(crate) async fn inbox(
    State(state): State<AppState>,
    Caller(me): Caller,
    Query(i): Query<Inbox>,
) -> ApiResult<Value> {
    let listen = Listen {
        network: i.project.as_deref(),
        ..Listen::default()
    };
    let heard = state.hub.wait(&me, listen).await?;
    let elsewhere = state.hub.elsewhere(&me, i.project.as_deref()).await?;
    Ok(Json(new_messages(&heard, &elsewhere)))
}

/// The answer that gives an agent its new messages: them, whether more may be waiting, and the
/// threads with messages new to it that don't come to its inbox.
pub(crate) fn new_messages(heard: &[Heard], elsewhere: &[Unread]) -> Value {
    let next = after_wait(heard.len());
    json!({ "messages": heard, "next": next, "elsewhere": elsewhere })
}

/// What getting `n` messages means: nothing came, all that came, or a full page with more
/// perhaps waiting. Facts only: what to do with them is the agent's call.
fn after_wait(n: usize) -> &'static str {
    if n == 0 {
        "Nothing new."
    } else if i64::try_from(n).is_ok_and(|n| n >= MAX_PAGE) {
        "A full page: more may be waiting."
    } else {
        "That's all that came."
    }
}
