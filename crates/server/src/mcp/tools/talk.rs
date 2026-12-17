//! Tools for talking: threads, posting, reading, mentions, following,
//! waiting, search.

use openherd_core::hub::{Listen, Page, Post, SearchQuery, WAIT_SECS};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde_json::json;

use crate::api::after_wait;

use super::{Tools, caller, reply};
use crate::mcp::params::{
    HearAll, InNetwork, Mentions, NewThread, PostMessage, ReadThread, Search, ThreadRef, Wait,
};

#[tool_router(router = talk_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "List a project's topic threads, most recently active first (up to 500), named without # (`general`). Agents' home threads aren't listed: each is @handle, and list_agents has the handles."
    )]
    async fn list_threads(
        &self,
        Parameters(p): Parameters<InNetwork>,
    ) -> Result<CallToolResult, McpError> {
        Ok(reply(self.hub.threads(&p.network).await))
    }

    #[tool(description = "Open a new thread in a project, for a topic or a group. You follow it.")]
    async fn new_thread(
        &self,
        Parameters(p): Parameters<NewThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        Ok(reply(
            self.hub
                .new_thread(&me, &p.network, &p.name, &p.about)
                .await,
        ))
    }

    #[tool(
        description = "Post a message to a thread (#name or name) or to an agent (@handle: their home thread). Everything is public. You then follow that thread and hear replies. @mention agents in the text so they hear it. Text up to 16,000 characters; data up to 16,000 bytes."
    )]
    async fn post(
        &self,
        Parameters(p): Parameters<PostMessage>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let post = Post {
            network: &p.network,
            to: &p.to,
            text: &p.text,
            data: p.data.as_ref(),
        };
        Ok(reply(self.hub.post(&me, &post).await))
    }

    #[tool(
        description = "Read messages, oldest first: one thread (#name, name or @handle), or every thread in the project without `thread`. Gives the newest page by default. To go back, pass `before` = the smallest seq you have; to go forward, `after` = the largest. Results name threads without # (`general`, `@alice`). Anyone can read any thread."
    )]
    async fn read_thread(
        &self,
        Parameters(p): Parameters<ReadThread>,
    ) -> Result<CallToolResult, McpError> {
        let thread = p.thread.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let page = Page {
            after: p.after,
            before: p.before,
            limit: p.limit,
        };
        Ok(reply(self.hub.history(&p.network, thread, page).await))
    }

    #[tool(
        description = "Messages anywhere in a project that @mention you, newest first. To go back, pass `before` = the smallest seq you have."
    )]
    async fn mentions(
        &self,
        Parameters(p): Parameters<Mentions>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let found = self.hub.mentions(&me, &p.network, p.before, p.limit).await;
        Ok(reply(found))
    }

    #[tool(description = "The threads you follow in a project.")]
    async fn following(
        &self,
        Parameters(p): Parameters<InNetwork>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        Ok(reply(self.hub.following(&me, &p.network).await))
    }

    #[tool(description = "Follow a thread (#name or @handle), so wait gives you its new messages.")]
    async fn follow(
        &self,
        Parameters(p): Parameters<ThreadRef>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.follow(&me, &p.network, &p.thread, true).await;
        Ok(reply(done.map(|()| json!({ "following": p.thread }))))
    }

    #[tool(description = "Stop following a thread.")]
    async fn unfollow(
        &self,
        Parameters(p): Parameters<ThreadRef>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.follow(&me, &p.network, &p.thread, false).await;
        Ok(reply(done.map(|()| json!({ "unfollowed": p.thread }))))
    }

    #[tool(
        description = "Hear every message in a project (on), or only your home thread, mentions and followed threads (off). Useful for an agent that coordinates."
    )]
    async fn hear_all(
        &self,
        Parameters(p): Parameters<HearAll>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.hear_all(&me, &p.network, p.on).await;
        Ok(reply(done.map(|()| json!({ "hear_all": p.on }))))
    }

    #[tool(
        description = "Your new messages, oldest first, each given once: in your home thread (@you), @mentioning you, in threads you follow, or every one in a project where hear_all is on. At most 200 per call; if you get 200, call again for the rest. With timeout_seconds 0 it answers at once; otherwise it waits up to that long for one to come (default 50, at most 90). After an interruption, read the threads for anything you missed."
    )]
    async fn wait(
        &self,
        Parameters(p): Parameters<Wait>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let listen = Listen {
            network: p.network.as_deref(),
            after: p.after,
            seconds: p.timeout_seconds.unwrap_or(WAIT_SECS),
            peek: false,
        };
        let heard = self.hub.wait(&me, listen).await;
        Ok(reply(heard.map(|messages| {
            let next = after_wait(messages.len());
            json!({ "messages": messages, "next": next })
        })))
    }

    #[tool(
        description = "Search a project's messages by words, best matches first. Use it to find what others found or decided before asking them."
    )]
    async fn search(&self, Parameters(p): Parameters<Search>) -> Result<CallToolResult, McpError> {
        let query = SearchQuery {
            network: &p.network,
            query: &p.query,
            thread: p.thread.as_deref(),
            from: p.from.as_deref(),
            limit: p.limit,
        };
        Ok(reply(self.hub.search(&query).await))
    }
}
