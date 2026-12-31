//! Where a project's code is on GitHub: one repository, or an organization, for a project that
//! works across its repositories.

/// The place, from its address: `https://github.com/owner/name`, or `https://github.com/org`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Code<'a>(&'a str);

impl<'a> Code<'a> {
    /// The place at `url`.
    pub(crate) fn at(url: &'a str) -> Self {
        Self(url.trim_start_matches("https://github.com/"))
    }

    /// `owner/name`, or the organization's name.
    pub(crate) const fn short(self) -> &'a str {
        self.0
    }

    /// Whether it's an organization.
    pub(crate) fn is_org(self) -> bool {
        !self.0.contains('/')
    }

    /// The repository the project's README comes from, as `owner/name`: its own, or an
    /// organization's `.github`, where GitHub keeps the organization's own page.
    pub(crate) fn home(self) -> String {
        self.own_or(".github")
    }

    /// The repository the project's pictures come from, as `owner/name`: its own, or an
    /// organization's `.openherd`.
    pub(crate) fn pictures(self) -> String {
        self.own_or(".openherd")
    }

    /// The project's own repository, or the organization's one called `name`.
    fn own_or(self, name: &str) -> String {
        if self.is_org() {
            format!("{}/{name}", self.0)
        } else {
            self.0.to_owned()
        }
    }

    /// What an agent may do there beyond a repository's own work, first in its prompt's list.
    pub(crate) fn making(self) -> &'static str {
        if self.is_org() {
            "make repositories in that organization, "
        } else {
            ""
        }
    }

    /// The place, as an agent's prompt says it.
    pub(crate) fn words(self) -> String {
        if self.is_org() {
            format!("the repositories in https://github.com/{}", self.0)
        } else {
            format!("https://github.com/{}", self.0)
        }
    }
}
