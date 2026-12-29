//! The patterns the gate's rules match, compiled once. If one didn't compile, the gate lets
//! nothing through (and won't start: `run` checks).

use std::sync::LazyLock;

use regex::Regex;

/// The model services' calls, by service: (method, path). The person's sign-in goes on these only.
const CALLS: [(&str, &[(&str, &str)]); 6] = [
    (
        "Claude",
        &[
            ("POST", r"/v1/messages(/count_tokens)?"),
            ("GET", r"/v1/models(/.*)?"),
            ("GET", r"/api/oauth/(profile|claude_cli/roles)"),
            ("GET", r"/api/claude_cli_profile"),
            // The organization's settings and limits for Claude Code, which then hold in the box.
            ("GET", r"/api/claude_code/(settings|policy_limits)"),
        ],
    ),
    (
        "Codex",
        &[
            ("POST", r"/backend-api/codex/responses(/compact)?"),
            ("GET", r"/backend-api/codex/responses"), // the WebSocket upgrade
            ("GET", r"/backend-api/codex/models"),
            ("GET", r"/backend-api/wham/usage"),
            ("GET", r"/backend-api/wham/accounts/check"), // which workspace serves this account
            ("GET", r"/backend-api/wham/settings/user"),
        ],
    ),
    (
        // Antigravity, signed in with Google (Code Assist).
        "Antigravity",
        &[
            (
                "POST",
                r"/v1internal:(loadCodeAssist|onboardUser|generateContent|streamGenerateContent|countTokens|listExperiments|retrieveUserQuota|retrieveUserQuotaSummary|fetchAdminControls|fetchAvailableModels|fetchUserInfo)",
            ),
            ("GET", r"/v1internal/(operations/[\w.-]+|cascadeNuxes)"), // cascadeNuxes: new-user tips
        ],
    ),
    (
        "Grok Build",
        &[
            ("POST", r"/v1/responses"),
            (
                "GET",
                r"/v1/(models|settings|user|billing|feedback/config|bundle/archive|subagents/bundle)(/.*)?",
            ),
        ],
    ),
    (
        "Copilot",
        &[
            (
                "POST",
                r"/(chat/completions|responses|v1/messages|embeddings|auto)",
            ), // auto: picks the model
            ("GET", r"/(models|meta|responses|agents/[\w./-]+)(/.*)?"),
        ],
    ),
    (
        // OpenCode's hosted models (Zen and Go), some of them free.
        "OpenCode",
        &[
            (
                "POST",
                r"/(zen|inference(/go)?/(openai|anthropic))/v1/(chat/completions|responses|messages)",
            ),
            (
                "POST",
                r"/inference(/go)?/google/v1beta/models/[\w.-]+:(generateContent|streamGenerateContent)",
            ),
            (
                "GET",
                r"/(zen|inference(/go)?/(openai|anthropic))/v1/models",
            ),
        ],
    ),
];

/// The CLIs' account questions, by host: their answers reach the box without the person's
/// details. GitHub's (`/user`) is known by its path however it's spelled ([`super::github::part`]).
const ACCOUNT_READS: [(&str, &str); 3] = [
    (
        "api.anthropic.com",
        r"/api/(oauth/(profile|claude_cli/roles)|claude_cli_profile)",
    ),
    (
        "chatgpt.com",
        r"/backend-api/wham/(settings/user|accounts/check|usage)",
    ),
    (
        "cli-chat-proxy.grok.com",
        r"/v1/(user|settings|billing)(/.*)?",
    ),
];

/// Every pattern of the rules.
pub(crate) struct Patterns {
    /// `.` and `..` as a path's parts, encoded dots and slashes, `//` and backslashes: a path
    /// means what it says (GitHub's `compare/main...branch` is fine).
    pub(crate) bad_path: Regex,
    /// `OWNER/NAME` at a GitHub path's start (git, downloads).
    pub(crate) repo_git: Regex,
    /// `OWNER/NAME` after `/repos` (GitHub's REST API).
    pub(crate) repo_api: Regex,
    /// A repository's settings (who has access, its keys, webhooks, branch rules, Actions
    /// secrets, transfer, visibility), read with dots matching line breaks too.
    pub(crate) settings: Regex,
    /// The repository itself: changing or deleting it is a setting too.
    pub(crate) repo: Regex,
    /// A new repository in an organization, which it names.
    pub(crate) new_repo: Regex,
    /// A new repository made from this one, a template.
    pub(crate) generate: Regex,
    /// A workflow's run that waits for its environment's reviewer, which the person may be: GitHub
    /// gives it the environment's secrets once they approve.
    pub(crate) approval: Regex,
    /// What comes before a branch's or tag's name where it's changed or deleted.
    pub(crate) git_ref: Regex,
    /// A pull request's branch brought up to date, by the pull request's number.
    pub(crate) update_branch: Regex,
    /// A release's files, where one is added.
    pub(crate) release_file: Regex,
    /// Talk on GitHub: forks, pull requests, issues, comments, reviews and reactions.
    pub(crate) talk: Regex,
    /// What the Copilot CLI reads about the person's Copilot plan. Not `/copilot_internal/v2/token`,
    /// which would hand the box a working Copilot key.
    pub(crate) copilot_settings: Regex,
    /// Tools a model service runs on the person's account: connectors (MCP servers, apps) and
    /// searches over their own data.
    pub(crate) account_tools: Regex,
    /// An email address.
    pub(crate) email: Regex,
    /// Something shaped like a real OpenHerd key.
    pub(crate) herd_real: Regex,
    /// The model services' calls, by service.
    pub(crate) calls: Vec<(&'static str, Vec<(&'static str, Regex)>)>,
    /// The CLIs' account questions, by host.
    pub(crate) account_reads: Vec<(&'static str, Regex)>,
}

/// A pattern that matches a whole string.
fn whole(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&format!("^(?:{pattern})$"))
}

impl Patterns {
    fn compile() -> Result<Self, regex::Error> {
        let settings = r"(?is)/(repos/[^/]+/[^/]+|repositories/[^/]+)(/(collaborators|invitations|keys|hooks|branches/.+/protection|rulesets|transfer|actions/(secrets|variables|permissions|runners|oidc)|environments|pages|teams|dependabot|code-scanning|secret-scanning|vulnerability-alerts|automated-security-fixes|private-vulnerability-reporting|interaction-limits|autolinks|properties|traffic)(/.*)?)";
        let talk = r"(?i)/repos/[^/]+/[^/]+/(forks|pulls|issues|(issues|pulls)/\d+(/(comments|reviews(/\d+/events)?|requested_reviewers|reactions|labels|assignees))?|(issues|pulls)/comments/\d+(/reactions)?)/?";
        let calls = CALLS
            .iter()
            .map(|(name, rules)| {
                let compiled = rules
                    .iter()
                    .map(|(method, path)| Ok((*method, whole(path)?)))
                    .collect::<Result<Vec<_>, regex::Error>>()?;
                Ok((*name, compiled))
            })
            .collect::<Result<Vec<_>, regex::Error>>()?;
        let account_reads = ACCOUNT_READS
            .iter()
            .map(|(host, path)| Ok((*host, whole(path)?)))
            .collect::<Result<Vec<_>, regex::Error>>()?;
        Ok(Self {
            bad_path: Regex::new(r"(?i)(^|/)\.\.?(/|$)|%2e|%2f|%5c|//|\\")?,
            repo_git: Regex::new(r"^/([\w.-]+)/([\w.-]+?)(?:\.git)?(?:/|$)")?,
            repo_api: Regex::new(r"^/repos/([\w.-]+)/([\w.-]+?)(?:\.git)?(?:/|$)")?,
            settings: whole(settings)?,
            repo: whole(r"/repos/[^/]+/[^/]+/?")?,
            new_repo: whole(r"/orgs/([\w-]+)/repos")?,
            generate: whole(r"(?i)/repos/[^/]+/[^/]+/generate/?")?,
            approval: whole(
                r"(?is)/repos/[^/]+/[^/]+/actions/runs/[^/]+/(pending_deployments|deployment_protection_rule)(/.*)?",
            )?,
            git_ref: Regex::new(r"^/repos/[\w.-]+/[\w.-]+/git/refs/")?,
            update_branch: whole(r"(?is)/repos/[^/]+/[^/]+/pulls/([^/]+)/update-branch/?")?,
            release_file: whole(r"/repos/[^/]+/[^/]+/releases/\d+/assets")?,
            talk: whole(talk)?,
            copilot_settings: whole(
                r"/copilot_internal/(user|managed_settings|team_customizations)",
            )?,
            account_tools: Regex::new(
                r"(?i)mcp|connector|retrieval|file_?search|collections_search",
            )?,
            email: Regex::new(r"[\w.+-]+@[\w-]+(\.[\w-]+)+")?,
            herd_real: Regex::new(r"herd_[A-Za-z0-9_-]{16,}")?,
            calls,
            account_reads,
        })
    }

    /// The calls a model service makes, by its name.
    pub(crate) fn calls(&self, service: &str) -> &[(&'static str, Regex)] {
        self.calls
            .iter()
            .find(|(name, _)| *name == service)
            .map_or(&[], |(_, rules)| rules.as_slice())
    }

    /// The pattern of a host's account questions.
    pub(crate) fn account_read(&self, host: &str) -> Option<&Regex> {
        self.account_reads
            .iter()
            .find(|(h, _)| *h == host)
            .map(|(_, re)| re)
    }

    /// `OWNER/NAME`, lowercased, that a GitHub path names (after `/repos` for the API).
    pub(crate) fn repo_in(&self, path: &str, api: bool) -> Option<String> {
        let re = if api { &self.repo_api } else { &self.repo_git };
        let m = re.captures(path)?;
        Some(format!("{}/{}", &m[1], &m[2]).to_lowercase())
    }
}

static PATTERNS: LazyLock<Option<Patterns>> = LazyLock::new(|| Patterns::compile().ok());

/// The rules' patterns; None if they didn't compile.
pub(crate) fn patterns() -> Option<&'static Patterns> {
    PATTERNS.as_ref()
}
