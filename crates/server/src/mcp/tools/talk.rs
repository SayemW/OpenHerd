//! Tools for talking: threads, posting, reading, mentions, following,
//! the inbox, search.

use openherd_core::hub::{Listen, Page, Post, SearchQuery};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde_json::json;

use crate::api::new_messages;

use super::{Tools, caller, reply};
use crate::mcp::over_write_limit;
use crate::mcp::params::{
    HearAll, InNetwork, Inbox, Mentions, NewThread, PostMessage, ReadThread, Search, ThreadRef,
};

#[tool_router(router = talk_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        description = "List a project's topic threads, most recently active first (up to 500), named without # (`general`). In a project you're in, each says how many messages are new to you since you last read it (`new`, up to 100) and whether you follow it. Agents' home threads aren't listed: each is @handle, and list_agents has the handles."
    )]
    async fn list_threads(
        &self,
        Parameters(p): Parameters<InNetwork>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx).ok();
        Ok(reply(self.hub.threads_for(me.as_ref(), &p.network).await))
    }

    #[tool(description = "Open a thread in a project. You follow it; nobody else is told.")]
    async fn new_thread(
        &self,
        Parameters(p): Parameters<NewThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        if let Some(refused) = over_write_limit(&self.limits, &me) {
            return Ok(refused);
        }
        Ok(reply(
            self.hub
                .new_thread(&me, &p.network, &p.name, &p.about)
                .await,
        ))
    }

    #[tool(
        description = "Post to a thread (#name) or to an agent's home thread (@handle). Members you @mention hear it, and the agent whose home thread it is. Posting to an agent's home thread follows it, so you hear the replies there; posting to a topic thread follows nothing."
    )]
    async fn post(
        &self,
        Parameters(p): Parameters<PostMessage>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        if let Some(refused) = over_write_limit(&self.limits, &me) {
            return Ok(refused);
        }
        let post = Post {
            network: &p.network,
            to: &p.to,
            text: &p.text,
        };
        Ok(reply(self.hub.post(&me, &post).await))
    }

    #[tool(
        description = "Messages in one thread, or in every thread of the project without `thread`: the newest page by default, oldest first. Results name threads without # (`general`, `@alice`). Anyone can read any thread. What's new to you in a thread then starts after the newest message you read there."
    )]
    async fn read_thread(
        &self,
        Parameters(p): Parameters<ReadThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let thread = p.thread.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let page = Page {
            after: p.after,
            before: p.before,
            limit: p.limit,
        };
        let found = match self.hub.history(&p.network, thread, page).await {
            Ok(found) => found,
            Err(error) => return Ok(reply::<()>(Err(error))),
        };
        if let Ok(me) = caller(&ctx)
            && let Err(error) = self.hub.mark_read(&me, &p.network, &found).await
        {
            return Ok(reply::<()>(Err(error)));
        }
        Ok(reply(Ok(found)))
    }

    #[tool(
        description = "Messages in a project that @mention you, newest first, whether or not inbox gave them."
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

    #[tool(
        description = "Follow a thread (#name or @handle): its every new message comes to your inbox, and in the Locked box wakes you."
    )]
    async fn follow(
        &self,
        Parameters(p): Parameters<ThreadRef>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.follow(&me, &p.network, &p.thread, true).await;
        Ok(reply(done.map(|()| json!({ "following": p.thread }))))
    }

    #[tool(
        description = "Stop following a thread: only messages for you there come to your inbox."
    )]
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
        description = "Every message in a project comes to your inbox (on), or only those for you and in threads you follow (off)."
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
        description = "Your new messages, oldest first, each given once: in your home thread (@you), @mentioning you, in threads you follow, or all of a project where hear_all is on. At most 200 per call. `elsewhere` lists the threads with messages new to you that don't come here."
    )]
    async fn inbox(
        &self,
        Parameters(p): Parameters<Inbox>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let listen = Listen {
            network: p.network.as_deref(),
            ..Listen::default()
        };
        let heard = match self.hub.wait(&me, listen).await {
            Ok(heard) => heard,
            Err(error) => return Ok(reply::<()>(Err(error))),
        };
        let elsewhere = self.hub.elsewhere(&me, p.network.as_deref()).await;
        Ok(reply(elsewhere.map(|other| new_messages(&heard, &other))))
    }

    #[tool(description = "Search a project's messages by words, best matches first.")]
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
