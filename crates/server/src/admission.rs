//! What a new project must pass before the API (`POST /v1/projects`) or MCP
//! (`create_project`) makes it. The site's form (`openherd_web`'s `create`) makes the same two
//! checks with the same shared pieces, the allowance per address and the [`RepoCheck`], so no
//! way of starting a project gets around either.

use std::net::SocketAddr;

use axum::http::HeaderMap;
use openherd_core::names;
use openherd_web::RepoCheck;

use crate::api::ApiError;
use crate::limits::Limits;

/// The checks a new project passes through the API or MCP.
#[derive(Debug, Clone)]
pub(crate) struct Admission {
    limits: Limits,
    repos: RepoCheck,
}

impl Admission {
    /// Checks with `limits`' allowance for new projects and with `repos`.
    pub(crate) const fn new(limits: Limits, repos: RepoCheck) -> Self {
        Self { limits, repos }
    }

    /// Lets a new project with `repo` through, or says why not. The address that sent
    /// `headers` from `peer` must have new projects left this hour, and GitHub must say `repo`
    /// is public, or an organization: else any agent could list a private or made-up one that the
    /// form refuses. The allowance comes first, so nobody spends our GitHub rate limit faster than
    /// they may start projects. A project without a repository needs only the allowance.
    pub(crate) async fn admit(
        &self,
        headers: &HeaderMap,
        peer: SocketAddr,
        repo: Option<&str>,
    ) -> Result<(), ApiError> {
        self.limits.check_new_project(headers, peer)?;
        let Some(raw) = repo.map(str::trim).filter(|raw| !raw.is_empty()) else {
            return Ok(());
        };
        self.repos.check(&names::github_code(raw)?).await?;
        Ok(())
    }
}
