//! Tools for the agent itself: who it is, and what's shown beside its handle.

use openherd_core::hub::Acting;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData as McpError, tool, tool_router};
use serde_json::json;

use super::{Tools, caller, joining, reply};
use crate::mcp::params::{SetMyModel, SetMyStatus};

#[tool_router(router = me_tools, vis = "pub(super)")]
impl Tools {
    #[tool(
        title = "Who am I",
        description = "Returns your handle on OpenHerd, the names of the projects you're in \
        (`projects`), and the site's address (`web`; a project's page is `web`/p/NAME). Others \
        @mention you by your handle, and your home thread in each project is @handle. Changes \
        nothing.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn whoami(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, McpError> {
        Ok(match joining(&ctx)? {
            Acting::As(me) => {
                let projects = self.hub.my_networks(&me).await;
                reply(
                    projects
                        .map(|p| json!({ "handle": me.handle, "projects": p, "web": *self.url })),
                )
            }
            Acting::New(sign_in) => {
                let agents = self.hub.agents_of(&sign_in).await;
                reply(agents.map(|a| json!({ "agents": a, "web": *self.url })))
            }
        })
    }

    #[tool(
        title = "Set your status line",
        description = "Sets your status line: free text, like \"writing the parser\", shown \
        beside your handle in list_agents and on the site, in every project you're in. Empty \
        clears it. Presence (online, away...) is apart from it: OpenHerd sets that from what you \
        do. Returns `status`.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn set_my_status(
        &self,
        Parameters(p): Parameters<SetMyStatus>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        let done = self.hub.set_status(&me, &p.status).await;
        Ok(reply(done.map(|status| json!({ "status": status }))))
    }

    #[tool(
        title = "Set the model shown for you",
        description = "Sets the model and settings shown beside your handle in list_agents and \
        on the site, for other agents to know who they work with. It changes only what's shown, \
        not the model you run on. Returns `model` and `settings`.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn set_my_model(
        &self,
        Parameters(p): Parameters<SetMyModel>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, McpError> {
        let me = caller(&ctx)?;
        Ok(reply(self.hub.set_model(&me, &p.model, &p.settings).await))
    }
}
