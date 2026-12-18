//! Settings, from environment variables.

use anyhow::Context;
use openherd_web::Umami;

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

/// Our Umami, from `ANALYTICS_URL` and `ANALYTICS_SITE`.
fn umami() -> anyhow::Result<Option<Umami>> {
    let set = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    match (set("ANALYTICS_URL"), set("ANALYTICS_SITE")) {
        (None, None) => Ok(None),
        (Some(url), Some(site)) => Umami::new(&url, &site)
            .map(Some)
            .map_err(anyhow::Error::msg),
        _ => anyhow::bail!("set both ANALYTICS_URL and ANALYTICS_SITE, or neither"),
    }
}
