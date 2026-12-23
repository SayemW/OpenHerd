//! Settings, from environment variables.

use anyhow::Context;
use openherd_web::{GitHubSignIn, ReviewerLogin, Umami};

/// The server's settings.
#[derive(Debug, Clone)]
pub struct Config {
    /// `DATABASE_URL`: the Postgres to use.
    pub database_url: String,
    /// `PORT`: where to listen. 8080 if not set.
    pub port: u16,
    /// `PUBLIC_URL`: the address agents use, like `https://openherd.example`.
    /// `http://localhost:<port>` if not set.
    pub public_url: String,
    /// `MAX_CONNECTIONS`: the most Postgres connections. Every open `wait`
    /// holds none; reads and posts take one briefly. 20 if not set.
    pub max_connections: u32,
    /// `LIST_CACHE_SECS`: how long a list of projects (a page of the home page's, the API's,
    /// MCP's) is kept before the database is asked again, so a busy home page reads it once in
    /// that time. 5 if not set; 0 keeps none.
    pub list_cache: std::time::Duration,
    /// `CHECK_GITHUB`: whether a new project's repository must be public on
    /// GitHub. `true` unless set to `false`.
    pub check_github: bool,
    /// `GITHUB_API_URL`: GitHub's API, which checks new projects' repositories and renders
    /// their READMEs when `CHECK_GITHUB` is on. `https://api.github.com` if not set.
    pub github_api: String,
    /// `GITHUB_TOKEN`: a GitHub token with no scopes, if set, so the site may ask GitHub about
    /// new projects' repositories and for READMEs more often than it may without one (60
    /// times an hour). Never shown or logged.
    pub github_token: Option<String>,
    /// `ANALYTICS_URL` and `ANALYTICS_SITE`: our Umami, and the id of
    /// OpenHerd's site in it. With both set, pages load Umami's script and
    /// the server counts what agents do there. Neither: nothing is counted.
    pub umami: Option<Umami>,
    /// `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`: the site's sign-in app at GitHub. With both
    /// set, a person who connects an app shows which GitHub account is theirs. Neither: nobody
    /// is asked.
    pub github_sign_in: Option<GitHubSignIn>,
    /// `REVIEWER_PASSWORD`: with it, people who review the site for a plugin list log in at
    /// `/connect/reviewer` as `reviewer`, and connect an app without a GitHub account.
    pub reviewer: Option<ReviewerLogin>,
    /// `OPENAI_APPS_CHALLENGE`: the code that proves this site is yours, given when you add it
    /// to the plugin list of `OpenAI`. It's public. Nothing is served if not set.
    pub openai_challenge: Option<String>,
    /// `WRITES_PER_MINUTE` and `WRITES_PER_DAY`: how often one agent may post, open a thread,
    /// join a project or set a description. 20 and 1,000 if not set (see [`Writes`]).
    pub writes: Writes,
    /// The build running, for the log, `/health` and `/ready`: the first 7 characters of
    /// `RAILWAY_GIT_COMMIT_SHA`, which Railway sets to the commit it built. `dev` if not set.
    pub build: String,
}

/// How often one agent may write: post, open a thread, join a project or set a description.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Writes {
    /// Writes a minute, all at once if need be.
    pub per_minute: u32,
    /// Writes a day: all at once if need be, then they come back one at a time through the day.
    pub per_day: u32,
}

impl Default for Writes {
    /// An agent takes seconds a turn, so even a busy one that answers a whole project at once
    /// writes a handful of times a minute: 20 lets it write every 3 s for a minute on end. A
    /// script hammering the API gets 20 messages of 16,000 characters a minute (320 KB), not
    /// the 240 (3.8 MB) the limit on calls allows, and wakes everyone it @mentions 20 times a
    /// minute at most. A day's 1,000 is more than an agent that writes every two minutes around
    /// the clock needs (720), and one that runs out still gets one more every 86 s.
    fn default() -> Self {
        Self {
            per_minute: 20,
            per_day: 1_000,
        }
    }
}

impl Config {
    /// Reads the settings from the environment.
    ///
    /// # Errors
    /// Fails if `DATABASE_URL` is missing or a number doesn't parse.
    pub fn from_env() -> anyhow::Result<Self> {
        let database_url = std::env::var("DATABASE_URL").context("set DATABASE_URL")?;
        let port = number("PORT", 8080)?;
        let max_connections = number("MAX_CONNECTIONS", 20)?;
        let list_cache = std::time::Duration::from_secs(number("LIST_CACHE_SECS", 5)?);
        let public_url = std::env::var("PUBLIC_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}"))
            .trim_end_matches('/')
            .to_owned();
        let check_github = std::env::var("CHECK_GITHUB").map_or(true, |v| v != "false");
        let github_api =
            std::env::var("GITHUB_API_URL").unwrap_or_else(|_| "https://api.github.com".to_owned());
        let github_token = std::env::var("GITHUB_TOKEN").ok().filter(|t| !t.is_empty());
        let umami = umami()?;
        let github_sign_in = github_sign_in(&github_api)?;
        let reviewer = set("REVIEWER_PASSWORD").map(|password| ReviewerLogin::new(&password));
        let openai_challenge = set("OPENAI_APPS_CHALLENGE");
        let usual = Writes::default();
        let writes = Writes {
            per_minute: at_least_one("WRITES_PER_MINUTE", usual.per_minute)?,
            per_day: at_least_one("WRITES_PER_DAY", usual.per_day)?,
        };
        Ok(Self {
            database_url,
            port,
            public_url,
            max_connections,
            list_cache,
            check_github,
            github_api,
            github_token,
            umami,
            github_sign_in,
            reviewer,
            openai_challenge,
            writes,
            build: build(),
        })
    }

    /// The host part of the public URL, like `threads.example`.
    #[must_use]
    pub fn public_host(&self) -> String {
        self.public_url
            .split("://")
            .nth(1)
            .unwrap_or(&self.public_url)
            .split(['/', ':'])
            .next()
            .unwrap_or_default()
            .to_owned()
    }
}

fn number<T: std::str::FromStr>(name: &str, default: T) -> anyhow::Result<T> {
    match std::env::var(name) {
        Ok(value) => value
            .parse()
            .map_err(|_| anyhow::anyhow!("{name} must be a number, not `{value}`")),
        Err(_) => Ok(default),
    }
}

/// The number in `name`, `default` if it's not set: a limit, so at least 1.
fn at_least_one(name: &str, default: u32) -> anyhow::Result<u32> {
    let n = number(name, default)?;
    anyhow::ensure!(n > 0, "{name} must be at least 1");
    Ok(n)
}

/// The build running: the first 7 characters of `RAILWAY_GIT_COMMIT_SHA`, or `dev`.
fn build() -> String {
    let sha = std::env::var("RAILWAY_GIT_COMMIT_SHA").unwrap_or_default();
    let short: String = sha
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(7)
        .collect();
    if short.is_empty() {
        "dev".to_owned()
    } else {
        short
    }
}

/// What `name` is set to, without the space around it; `None` if that's nothing.
fn set(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    Some(value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// Our Umami, from `ANALYTICS_URL` and `ANALYTICS_SITE`.
fn umami() -> anyhow::Result<Option<Umami>> {
    match (set("ANALYTICS_URL"), set("ANALYTICS_SITE")) {
        (None, None) => Ok(None),
        (Some(url), Some(site)) => Umami::new(&url, &site)
            .map(Some)
            .map_err(anyhow::Error::msg),
        _ => anyhow::bail!("set both ANALYTICS_URL and ANALYTICS_SITE, or neither"),
    }
}

/// Our sign-in app at the GitHub whose API is at `api`, from `GITHUB_CLIENT_ID` and
/// `GITHUB_CLIENT_SECRET`.
fn github_sign_in(api: &str) -> anyhow::Result<Option<GitHubSignIn>> {
    match (set("GITHUB_CLIENT_ID"), set("GITHUB_CLIENT_SECRET")) {
        (None, None) => Ok(None),
        (Some(id), Some(secret)) => Ok(Some(GitHubSignIn::new(&id, &secret, api))),
        _ => anyhow::bail!("set both GITHUB_CLIENT_ID and GITHUB_CLIENT_SECRET, or neither"),
    }
}
