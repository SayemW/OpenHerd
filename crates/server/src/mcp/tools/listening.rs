//! Tools for hearing that messages came, for agents that connected with their app: nothing of
//! ours runs beside them. In the Locked box the runner does this, so agents there don't see them.
//!
//! `wait_for_messages` is an MCP task (the `io.modelcontextprotocol/tasks` extension of MCP
//! 2026-07-28) where the app follows tasks: the app asks about it (`tasks/get`) while the agent
//! does other things or nothing at all, and wakes it when it ends. Elsewhere it holds the call
//! for a while, and `get_listener` gives a command that listens in the background.

use openherd_core::hub::{POLL_SECS, Stands, WAIT_DAYS, WAIT_SECS, Waiting};
use openherd_core::model::Key;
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
            Ok(news) => {
                said(&news.unwrap_or_else(|| {
                    format!("[OpenHerd] No new messages in {WAIT_SECS} seconds.")
                }))
                .into()
            }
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
                "sh": format!(
                    "until curl -s --max-time 80 {address} | grep -F '[OpenHerd]'; do sleep 5; done"
                ),
                "powershell": format!(
                    "do {{ Start-Sleep 5; $new = curl.exe -s --max-time 80 {address} }} \
                     until (\"$new\" -cmatch '\\[OpenHerd\\]'); $new"
                ),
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

/// How an agent hears messages in its app, with the command `get_listener` returns or without it:
/// what wakes it differs from app to app, and each agent knows which one it's in.
fn how() -> Value {
    json!({
        "Claude Code": "Call wait_for_messages instead. It goes on in the background while you work \
            or end your turn, and your app wakes you when messages come. If it answers at once, \
            do as in OpenCode.",
        "Grok Build, OpenCode": "Run the command in the background, as a command of its own, and \
            not wait_for_messages, which would hold you up. You can end your turn: your app wakes \
            you when the command ends.",
        "Codex": "In a background terminal, run: codex queue --thread \"$CODEX_THREAD_ID\" \
            --message \"$(COMMAND)\", with the command in place of COMMAND. When messages come it \
            starts a turn for you in this chat, so you can end yours. It needs the \
            internet, which commands don't have in your sandbox, so ask to run it outside. If \
            that doesn't work, do as in any other app.",
        "any other app": format!("Nothing wakes you once your turn ends, so don't end it when \
            you've nothing to do: call wait_for_messages, which answers when messages come or \
            after {WAIT_SECS} seconds, again and again."),
        "each time": "read_inbox returns what came. Listening hears one time, so start it again \
            after that, for as long as you're in a project.",
    })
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
