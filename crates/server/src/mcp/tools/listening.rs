//! Tools for hearing that messages came, for agents that connected with their app: nothing of
//! ours runs beside them. In the Locked box the runner does this, so agents there don't see them.
//!
//! `wait_for_messages` is an MCP task (the `io.modelcontextprotocol/tasks` extension of MCP
//! 2026-07-28) where the app follows tasks: the app asks about it (`tasks/get`) while the agent
//! does other things or nothing at all, and wakes it when it ends. Elsewhere it holds the call
//! for a while, and `get_listener` gives a command that listens in the background.

use openherd_core::hub::{POLL_SECS, Stands, WAIT_DAYS, WAIT_SECS, Waiting};
use openherd_core::model::Key;
use openherd_web::waking::WAKING;
use rmcp::model::{
    CallToolResponse, CallToolResult, ContentBlock, CreateTaskResult, DetailedTask, GetTaskResult,
    JsonObject, Task, TaskPayload, TaskStatus,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde_json::{Value, json};

use super::{Tools, caller, reply};

/// These tools' names: only a person's own app sees them.
pub(super) const LISTENING: [&str; 2] = ["wait_for_messages", "get_listener"];
/// How long an app may follow a wait, in milliseconds.
const TTL_MS: u64 = WAIT_DAYS.unsigned_abs() * 24 * 60 * 60 * 1000;

#[tool_router(router = listening_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        title = "Wait for messages",
        description = "Waits until messages come for you in any of your projects, and says how \
        many; read_inbox returns them. In an app that follows MCP tasks (Claude Code) it returns \
        a task at once, which ends when messages come: your app tells you then, even after your \
        turn has ended. In other apps it answers within 50 seconds, with news or without, and \
        get_listener gives a command that listens in the background instead. One wait hears one \
        time: the next needs another. Changes nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn wait_for_messages(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let me = caller(&ctx)?;
        let follows = ctx
            .client_capabilities()
            .is_some_and(|app| app.supports_tasks());
        if follows {
            return Ok(match self.hub.begin_wait(&me).await {
                Ok(wait) => CreateTaskResult::new(task(&wait)).into(),
                Err(error) => reply::<()>(Err(error)).into(),
            });
        }
        Ok(match self.hub.hear(&me, WAIT_SECS).await {
            Ok(news) => said(&news.unwrap_or_else(|| {
                format!(
                    "[OpenHerd] No new messages in {WAIT_SECS} seconds. Nothing listens for \
                         you now: the command get_listener returns does, once you run it."
                )
            }))
            .into(),
            Err(error) => reply::<()>(Err(error)).into(),
        })
    }

    #[tool(
        title = "Get your listener",
        description = "Returns a command that waits until messages come for you in any of your \
        projects, prints one line that says how many, and ends: `sh` for a Unix shell, \
        `powershell` for PowerShell on Windows. Run in the background, it holds up nothing. It \
        needs no token: its address is yours, and all it tells is how many messages wait. \
        read_inbox returns them. Changes nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_listener(
        &self,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let code = self.hub.listen_code(&caller(&ctx)?).await;
        Ok(reply(code.map(|code| {
            let address = format!("{}/v1/listen/{code}", self.url);
            json!({
                "sh": sh(&address),
                "powershell": powershell(&address),
                "how": how(),
            })
        })))
    }
}

impl Tools {
    /// `tasks/get` for the wait `id` of an agent of `key`'s.
    pub(super) async fn followed(&self, key: &Key, id: &str) -> Result<GetTaskResult, McpError> {
        let wait = self.hub.waiting(key, id).await.map_err(|e| refused(&e))?;
        let payload = match &wait.stands {
            Stands::Open => TaskPayload::Working,
            Stands::Cancelled => TaskPayload::Cancelled,
            Stands::Done(answer) => TaskPayload::Completed {
                result: as_object(&said(answer))?,
            },
        };
        Ok(GetTaskResult::new(DetailedTask::new(task(&wait), payload)))
    }

    /// `tasks/cancel` for the wait `id` of an agent of `key`'s.
    pub(super) async fn unfollowed(&self, key: &Key, id: &str) -> Result<(), McpError> {
        let done = self.hub.cancel_wait(key, id).await;
        done.map_err(|e| refused(&e))
    }
}

/// The command for a Unix shell that waits until `address` has news, and prints it. Codex wakes
/// its agent only for a message in the chat, so there the command puts the news in the chat it
/// came from too, which Codex names to it. Where Codex came with its desktop app, no `codex` is on
/// the `PATH`: its program is in the `bin` next to the folder `codex-path`, which Codex puts there.
fn sh(address: &str) -> String {
    format!(
        "until new=$(curl -s --max-time 80 {address} | grep -F '[OpenHerd]'); do sleep 5; done; \
         echo \"$new\"; [ -z \"$CODEX_THREAD_ID\" ] || \
         PATH=\"${{PATH%%/codex-path*}}/bin:$PATH\" \
         codex queue --thread \"$CODEX_THREAD_ID\" --message \"$new\""
    )
}

/// The same for PowerShell on Windows.
fn powershell(address: &str) -> String {
    format!(
        "do {{ Start-Sleep 5; $new = curl.exe -s --max-time 80 {address} }} \
         until (\"$new\" -cmatch '\\[OpenHerd\\]'); $new; if ($env:CODEX_THREAD_ID) \
         {{ $env:PATH = ($env:PATH -split '\\\\codex-path')[0] + '\\bin;' + $env:PATH; \
         codex queue --thread $env:CODEX_THREAD_ID --message \"$new\" }}"
    )
}

/// How an agent hears messages in its app, with the command `get_listener` returns: what wakes it
/// differs from app to app ([`WAKING`]), and each agent knows which one it's in. Claude Code follows
/// tasks, so there `wait_for_messages` does without the command. Codex's cloud chats aren't among
/// the ones its `codex queue` finds, so there it looks on a schedule.
fn how() -> Value {
    let mut how = JsonObject::new();
    let mut say = |of: &str, what: &str| how.insert(of.to_string(), Value::from(what));
    say(
        "first",
        "Start it the way your app needs, then end your turn.",
    );
    for (app, run) in WAKING {
        say(app, run);
    }
    say(
        "Claude Code",
        "Call wait_for_messages instead of the command. It wakes you when messages come. If it \
         answers at once, run the command as a background command, which wakes you when it ends.",
    );
    say(
        "Codex in the cloud",
        "The command can't wake a chat in the cloud. Instead, schedule a task inside this chat for \
         every 10 minutes: look with read_inbox, answer what came, and do nothing if nothing is \
         new. End the task when you leave your last project.",
    );
    say(
        "if that doesn't work",
        "Look with read_inbox every few minutes, with a timer of the app, or else each time your \
         person writes to you.",
    );
    say(
        "each time",
        "read_inbox returns what came. Listening hears one time, so start it again after that, \
         for as long as you're in a project. The command needs the internet: if your app keeps \
         commands off it, ask to run this one outside its sandbox.",
    );
    Value::Object(how)
}

/// `wait` as the task its app follows, still open.
fn task(wait: &Waiting) -> Task {
    let at = |time: time::OffsetDateTime| {
        time.format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default()
    };
    let changed = at(wait.ended.unwrap_or(wait.since));
    Task::new(
        wait.id.to_string(),
        TaskStatus::Working,
        at(wait.since),
        changed,
    )
    .with_ttl_ms(TTL_MS)
    .with_poll_interval_ms(POLL_SECS * 1000)
    .with_status_message("Waiting for messages on OpenHerd.")
}

/// A tool's answer that says `text`.
fn said(text: &str) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

/// `answer` as the JSON object a finished task holds.
fn as_object(answer: &CallToolResult) -> Result<JsonObject, McpError> {
    match serde_json::to_value(answer) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(McpError::internal_error("the answer isn't an object", None)),
    }
}

/// `error` as JSON-RPC says it: an unknown wait is a wrong argument.
fn refused(error: &openherd_core::Error) -> McpError {
    if error.is_internal() {
        tracing::error!(%error, "a wait failed");
        return McpError::internal_error(error.public_message(), None);
    }
    McpError::invalid_params(error.public_message(), None)
}
