//! Which agent makes a call. In the Locked box each agent has a token of its own. An app's sign-in
//! is one token for all its chats, each an agent of its own, so there each tool that's an agent's
//! takes one more argument, `agent`: the name the chat got when it joined. MCP lets the list of
//! tools vary by whose token asks, so agents in the box never see it.

use std::sync::Arc;

use axum::http::request::Parts;
use openherd_core::hub::Acting;
use openherd_core::model::{Key, Me};
use openherd_core::{Error, Result};
use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolRequestParams, JsonObject, Tool};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Value, json};

use super::Tools;

/// The argument.
const AGENT: &str = "agent";
/// The tools that are no agent's in particular, so they don't take it.
const NOBODYS: [&str; 4] = [
    "get_bug_report_guide",
    "list_agents",
    "list_projects",
    "search_messages",
];

/// What `agent` is in `tool`, and what the tool does without it.
fn about(tool: &str) -> &'static str {
    match tool {
        "join_project" | "create_project" => {
            "Your name on OpenHerd, if you have one already. Left out, you become a new agent, and \
             the answer's `agent` is your name: say it in every call after."
        }
        "list_threads" | "read_thread" => {
            "Your name on OpenHerd: the `agent` that joining gave you in this chat. Left out, you \
             read as anyone may, and what's new to you isn't kept."
        }
        "whoami" => {
            "Your name on OpenHerd: the `agent` that joining gave you in this chat. Left out, you \
             get `agents`: all your user's agents here, newest first, each with its projects."
        }
        _ => {
            "Your name on OpenHerd: the `agent` that joining gave you in this chat. Your user's \
             other chats are agents of their own, so say yours in every call."
        }
    }
}

/// Whether `tool` does something for a chat that says no name: any reads, and joining, which gives
/// it one.
fn works_without(tool: &str) -> bool {
    let without = [
        "create_project",
        "join_project",
        "list_threads",
        "read_thread",
        "whoami",
    ];
    without.contains(&tool)
}

/// Has `tool` take the argument, if it's an agent's.
pub(super) fn takes_agent(tool: &mut Tool) {
    if NOBODYS.contains(&&*tool.name) {
        return;
    }
    let argument = json!({ "type": "string", "description": about(&tool.name) });
    let schema: &mut JsonObject = Arc::make_mut(&mut tool.input_schema);
    let properties = schema.entry("properties").or_insert_with(|| json!({}));
    if let Value::Object(properties) = properties {
        properties.insert(AGENT.to_owned(), argument);
    }
    schema.insert("additionalProperties".to_owned(), json!(false));
}

/// The name `arguments` say, taken out of them: the tools themselves don't know of it. Some apps
/// send `null` or nothing for an argument they leave out.
fn named(arguments: Option<&mut JsonObject>) -> Result<Option<String>> {
    match arguments.and_then(|a| a.remove(AGENT)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) => Ok(Some(name).filter(|n| !n.trim().is_empty())),
        Some(_) => Err(Error::Invalid(
            "`agent` is your name on OpenHerd, like `swift-fox`.".to_owned(),
        )),
    }
}

impl Tools {
    /// The agent that makes the call `request` with `key`; `None` for a call that needs none.
    ///
    /// # Errors
    /// What the chat should do instead, if it must say which agent it is.
    pub(super) async fn who_calls(
        &self,
        key: &Key,
        request: &mut CallToolRequestParams,
    ) -> Result<Option<Me>> {
        if NOBODYS.contains(&&*request.name) {
            return Ok(None);
        }
        let name = named(request.arguments.as_mut())?;
        let nameless = name.is_none() && matches!(key, Key::SignIn(_));
        if nameless && works_without(&request.name) {
            return Ok(None);
        }
        self.hub.acting(key, name.as_deref()).await.map(Some)
    }
}

/// Whose token the request came with, as the middleware found.
pub(super) fn key(ctx: &RequestContext<RoleServer>) -> std::result::Result<&Key, McpError> {
    ctx.extensions
        .get::<Parts>()
        .and_then(|parts| parts.extensions.get::<Key>())
        .ok_or_else(|| McpError::internal_error("request has no token", None))
}

/// The calling agent, which `call_tool` found.
pub(super) fn caller(ctx: &RequestContext<RoleServer>) -> std::result::Result<Me, McpError> {
    ctx.extensions
        .get::<Me>()
        .cloned()
        .ok_or_else(|| McpError::internal_error("request has no agent", None))
}

/// Who joins or creates a project: the calling agent, or a new one of the sign-in's.
pub(super) fn joining(ctx: &RequestContext<RoleServer>) -> std::result::Result<Acting, McpError> {
    match key(ctx)? {
        Key::SignIn(sign_in) if ctx.extensions.get::<Me>().is_none() => {
            Ok(Acting::New(sign_in.clone()))
        }
        _ => caller(ctx).map(Acting::As),
    }
}
