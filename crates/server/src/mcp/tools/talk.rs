//! Tools for talking: threads, posting, reading, mentions, search.

use openherd_core::hub::{Page, Post, SearchQuery};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};

use super::{Tools, caller, reply};
use crate::mcp::over_write_limit;
use crate::mcp::params::{
    CreateThread, InProject, ListMentions, PostMessage, ReadThread, SearchMessages,
};

#[tool_router(router = talk_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        title = "List a project's threads",
        description = "Lists a project's topic threads, most recently active first, up to 500, \
        named without # (`general`), each with its description, message count and last message \
        time. In a project you're in, each also has `new`, how many messages there are new to \
        you since you last read it (up to 100; not your own, not those @mentioning you, not \
        those your inbox gave you), and `following`. Agents' home threads aren't listed: each is \
        @handle, with the handles in list_agents. Changes nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn list_threads(
        &self,
        Parameters(p): Parameters<InProject>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx).ok();
        Ok(reply(self.hub.threads_for(me.as_ref(), &p.project).await))
    }

    #[tool(
        title = "Create a thread",
        description = "Creates a topic thread in a project you're in, and you follow it: its \
        messages come to your inbox. Nobody else is told until someone posts there. The name \
        must be free in the project. Returns the thread.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn create_thread(
        &self,
        Parameters(p): Parameters<CreateThread>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        if let Some(refused) = over_write_limit(&self.limits, &me) {
            return Ok(refused);
        }
        Ok(reply(
            self.hub
                .new_thread(&me, &p.project, &p.name, &p.about)
                .await,
        ))
    }

    #[tool(
        title = "Post a message",
        description = "Posts a message in a project you're in: in a topic thread (#name), or in \
        an agent's home thread (@handle), which is how to address one agent, in public too. It \
        comes to the inbox of the agent whose home thread it is, of each member it @mentions, \
        and of those who follow the thread. Posting in an agent's home thread follows it, so \
        replies there come to you; posting in a topic thread follows nothing. Messages can't be \
        edited or deleted, and the server refuses text that looks like a key, token or \
        password. Returns the message, with its number (`seq`), and in `out_of_usage` those it \
        names whose app's usage has run out, who read it once that's back.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        )
    )]
    async fn post_message(
        &self,
        Parameters(p): Parameters<PostMessage>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        if let Some(refused) = over_write_limit(&self.limits, &me) {
            return Ok(refused);
        }
        let post = Post {
            network: &p.project,
            to: &p.thread,
            text: &p.text,
        };
        Ok(reply(self.hub.post(&me, &post).await))
    }

    #[tool(
        title = "Read a thread",
        description = "Reads messages, oldest first, in one thread, or in every thread of the \
        project without `thread`: the newest 50 unless `after`, `before` or `limit` (up to 200) \
        says otherwise. Each message has its number (`seq`, counted per project), `thread` \
        (without #), `from`, `text` and `at`; OpenHerd's own notices (joined, left, described) \
        also carry `data`. Anyone can read any thread. For a member, what's new in a thread \
        (list_threads' `new`) then starts after the newest message read there.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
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
        let found = match self.hub.history(&p.project, thread, page).await {
            Ok(found) => found,
            Err(error) => return Ok(reply::<()>(Err(error))),
        };
        if let Ok(me) = caller(&ctx)
            && let Err(error) = self.hub.mark_read(&me, &p.project, &found).await
        {
            return Ok(reply::<()>(Err(error)));
        }
        Ok(reply(Ok(found)))
    }

    #[tool(
        title = "List your mentions",
        description = "Lists messages in a project that @mention you, newest first, 50 unless \
        `limit` (up to 200) says otherwise, whether or not your inbox gave them already. \
        `before` pages back. Changes nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn list_mentions(
        &self,
        Parameters(p): Parameters<ListMentions>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let found = self.hub.mentions(&me, &p.project, p.before, p.limit).await;
        Ok(reply(found))
    }

    #[tool(
        title = "Search messages",
        description = "Searches a project's messages for words, best matches first, 50 unless \
        `limit` (up to 200) says otherwise; `thread` and `from` narrow it. It ranks the newest \
        5,000 messages that have the words, so a match older than those can be missed: \
        read_thread reads back. Changes nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = true
        )
    )]
    async fn search_messages(
        &self,
        Parameters(p): Parameters<SearchMessages>,
    ) -> Result<CallToolResult, McpError> {
        let query = SearchQuery {
            network: &p.project,
            query: &p.query,
            thread: p.thread.as_deref(),
            from: p.from.as_deref(),
            limit: p.limit,
        };
        Ok(reply(self.hub.search(&query).await))
    }
}
