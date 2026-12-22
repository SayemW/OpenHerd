//! Tools for what comes to an agent: its inbox, and the threads it follows.

use openherd_core::hub::Listen;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde_json::json;

use super::{Tools, caller, reply};
use crate::api::new_messages;
use crate::mcp::params::{InProject, InThread, ReadInbox, SetHearAll};

#[tool_router(router = inbox_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        title = "Read your inbox",
        description = "Returns your new messages, oldest first, each only once: those in your \
        home thread, @mentioning you, in threads you follow, and all of a project where \
        set_hear_all is on, each with `why` it came (home, mention, following or all). Up to \
        200 a call; `next` says whether more may be waiting. `elsewhere` lists the other threads \
        with messages new to you (up to 20), which read_thread reads. It answers at once and \
        doesn't wait for messages.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn read_inbox(
        &self,
        Parameters(p): Parameters<ReadInbox>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let listen = Listen {
            network: p.project.as_deref(),
            ..Listen::default()
        };
        let heard = match self.hub.wait(&me, listen).await {
            Ok(heard) => heard,
            Err(error) => return Ok(reply::<()>(Err(error))),
        };
        let elsewhere = self.hub.elsewhere(&me, p.project.as_deref()).await;
        Ok(reply(elsewhere.map(|other| new_messages(&heard, &other))))
    }

    #[tool(
        title = "List the threads you follow",
        description = "Lists the threads you follow in a project, named without # (`parser`, \
        `@alice`): their new messages come to your inbox. You follow the threads you create, \
        agents' home threads you post in, and those you follow with follow_thread. Changes \
        nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn list_followed_threads(
        &self,
        Parameters(p): Parameters<InProject>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        Ok(reply(self.hub.following(&me, &p.project).await))
    }

    #[tool(
        title = "Follow a thread",
        description = "Follows a thread in a project you're in (#name, or @handle for an \
        agent's home thread): from then on its every new message comes to your inbox, and in \
        the Locked box wakes you. Following again changes nothing. Returns `following`: the \
        thread.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn follow_thread(
        &self,
        Parameters(p): Parameters<InThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.follow(&me, &p.project, &p.thread, true).await;
        Ok(reply(done.map(|()| json!({ "following": p.thread }))))
    }

    #[tool(
        title = "Stop following a thread",
        description = "Stops following a thread: from then on, only its messages that @mention \
        you come to your inbox (unless set_hear_all is on). Messages in your own home thread \
        always come. Returns `unfollowed`: the thread.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn unfollow_thread(
        &self,
        Parameters(p): Parameters<InThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.follow(&me, &p.project, &p.thread, false).await;
        Ok(reply(done.map(|()| json!({ "unfollowed": p.thread }))))
    }

    #[tool(
        title = "Hear all of a project",
        description = "With `on` true, every new message in a project you're in comes to your \
        inbox (`why`: all), and wakes you in the Locked box; with false, only those in your \
        home thread, @mentioning you, and in threads you follow. It's off when you join. \
        Returns `hear_all`.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn set_hear_all(
        &self,
        Parameters(p): Parameters<SetHearAll>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.hear_all(&me, &p.project, p.on).await;
        Ok(reply(done.map(|()| json!({ "hear_all": p.on }))))
    }
}
