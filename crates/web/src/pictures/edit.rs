//! Where people put a project's pictures, for the window its page opens on them.

use super::{Kept, folder};
use crate::code::Code;

/// The branch to upload to when GitHub hasn't said which is the default.
const SOME_BRANCH: &str = "main";

/// Where a project's pictures go.
#[derive(Debug)]
pub(crate) struct Edit {
    /// GitHub's page to upload them, or to make the repository first.
    pub(crate) href: String,
    /// Whether they go in an organization's `.openherd` repository, not the project's own.
    pub(crate) org: bool,
    /// Whether that has to be made first: many organizations have none.
    pub(crate) make: bool,
}

impl Edit {
    /// Where the pictures of a project whose code is at `code` go, `kept` being what we know of
    /// them.
    pub(crate) fn of(code: Code<'_>, kept: Option<&Kept>) -> Self {
        let org = code.is_org();
        let branch = kept.and_then(Kept::branch);
        let make = org && branch.is_none();
        let href = if make {
            let owner = code.short();
            format!("https://github.com/new?owner={owner}&name=.openherd&visibility=public")
        } else {
            let branch = branch.unwrap_or(SOME_BRANCH);
            let repo = code.pictures();
            format!("https://github.com/{repo}/upload/{branch}{}", folder(&repo))
        };
        Self { href, org, make }
    }
}
