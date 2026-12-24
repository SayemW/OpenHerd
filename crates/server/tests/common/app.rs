//! An agent app that signs in as MCP has it, and the browser of the person who uses it.

use reqwest::{Client, RequestBuilder, Response, StatusCode, Url};
use serde_json::{Value, json};

use super::{Agent, Server};

/// The secret an app shows for its code, and its hash (RFC 7636's own example).
pub(crate) const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
pub(crate) const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

/// An app that registered, with a browser of its own.
pub(crate) struct App {
    pub(crate) id: String,
    /// Where it takes the person back to: a port it didn't register, as apps do.
    pub(crate) redirect: String,
    url: String,
    /// The person's browser, which follows no redirect.
    browser: Client,
    cookie: String,
}

/// The value of `name` in the address `to`.
pub(crate) fn field(to: &str, name: &str) -> String {
    let to = Url::parse(to).unwrap();
    let mut pairs = to.query_pairs();
    pairs.find(|(n, _)| n == name).unwrap().1.into_owned()
}

impl App {
    /// An app called `name`, registered on `server`, for a person who never came before.
    pub(crate) async fn register(server: &Server, name: &str) -> Self {
        Self::register_at(server, name, "http://localhost:3118/callback").await
    }

    /// Registers an app called `name` that takes people back to `redirect`.
    pub(crate) async fn register_at(server: &Server, name: &str, redirect: &str) -> Self {
        let asked = server
            .http
            .post(format!("{}/oauth/register", server.url))
            .json(&json!({ "client_name": name, "redirect_uris": [redirect] }));
        let answer = asked.send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::CREATED);
        let app: Value = answer.json().await.unwrap();
        let browser = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let cookie = format!("herd_me={}", openherd_core::visitor::new_cookie());
        Self {
            id: app["client_id"].as_str().unwrap().to_owned(),
            redirect: "http://localhost:54321/callback".to_owned(),
            url: server.url.clone(),
            browser,
            cookie,
        }
    }

    /// What the app asks the page with.
    fn asked<'a>(id: &'a str, redirect: &'a str, challenge: &'a str) -> [(&'a str, &'a str); 6] {
        [
            ("response_type", "code"),
            ("client_id", id),
            ("redirect_uri", redirect),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("state", "the-state"),
        ]
    }

    /// The page, as the browser gets it for an app that asks with these.
    pub(crate) async fn ask(&self, id: &str, redirect: &str, challenge: &str) -> Response {
        let page = Url::parse_with_params(
            &format!("{}/connect", self.url),
            Self::asked(id, redirect, challenge),
        );
        let get = self.browser.get(page.unwrap());
        get.header("cookie", &self.cookie).send().await.unwrap()
    }

    /// The page the person sees.
    pub(crate) async fn page(&self) -> String {
        let page = self.ask(&self.id, &self.redirect, CHALLENGE).await;
        assert_eq!(page.status(), StatusCode::OK);
        page.text().await.unwrap()
    }

    /// The person pressing Connect, not sent yet.
    pub(crate) fn press(&self) -> RequestBuilder {
        self.post(
            "/connect",
            &Self::asked(&self.id, &self.redirect, CHALLENGE),
        )
    }

    /// The person presses Connect: the code their browser takes back to the app.
    pub(crate) async fn allow(&self) -> String {
        let sent = self.press().send().await.unwrap();
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
        let to = sent.headers()["location"].to_str().unwrap();
        assert!(to.starts_with(&self.redirect), "{to}");
        assert_eq!(field(to, "state"), "the-state");
        assert_eq!(field(to, "iss"), self.url);
        field(to, "code")
    }

    /// Trades `code` with these.
    pub(crate) async fn trade(
        &self,
        code: &str,
        id: &str,
        verifier: &str,
        redirect: &str,
    ) -> (StatusCode, Value) {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", id),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
        ];
        let answer = self.post("/oauth/token", &form).send().await.unwrap();
        (answer.status(), answer.json().await.unwrap())
    }

    /// The app once the person pressed Connect, no agent yet: joining a project makes it one.
    pub(crate) async fn connected(&self) -> Agent {
        self.with_code(&self.allow().await).await
    }

    /// The agent a chat of the app is once the person pressed Connect and it joined `project`.
    pub(crate) async fn joined(&self, project: &str) -> Agent {
        let mut agent = self.connected().await;
        let join = format!("/v1/projects/{project}/join");
        let (status, joined) = agent.post(&join, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{joined}");
        joined["agent"]
            .as_str()
            .unwrap()
            .clone_into(&mut agent.handle);
        agent
    }

    /// The app with the token it gets for `code`.
    pub(crate) async fn with_code(&self, code: &str) -> Agent {
        let (status, body) = self.trade(code, &self.id, VERIFIER, &self.redirect).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["token_type"], "Bearer");
        Agent {
            handle: String::new(),
            token: body["access_token"].as_str().unwrap().to_owned(),
            url: self.url.clone(),
            http: Client::new(),
        }
    }

    /// `path` of the site, as the person's browser gets it.
    pub(crate) async fn browse(&self, path: &str) -> String {
        self.open(path).await.text().await.unwrap()
    }

    /// The answer to the person's browser when it opens `path` of the site.
    pub(crate) async fn open(&self, path: &str) -> Response {
        let page = self.browser.get(format!("{}{path}", self.url));
        page.header("cookie", &self.cookie).send().await.unwrap()
    }

    /// The person makes the project `name` on the site: the page they get.
    pub(crate) async fn make_project(&self, name: &str) -> String {
        let form = [("name", name), ("repo", "octocat/hello")];
        let made = self.post("/new", &form).send().await.unwrap();
        assert_eq!(made.status(), StatusCode::OK);
        made.text().await.unwrap()
    }

    /// The person logs in as a reviewer with these, and their browser keeps the cookie it's given.
    pub(crate) async fn log_in(&mut self, name: &str, password: &str) -> StatusCode {
        let form = [("name", name), ("password", password)];
        let answer = self.post("/connect/reviewer", &form).send().await.unwrap();
        for cookie in answer.headers().get_all("set-cookie") {
            let cookie = cookie.to_str().unwrap().split(';').next().unwrap();
            self.cookie = format!("{}; {cookie}", self.cookie);
        }
        answer.status()
    }

    /// A form the person's browser posts to `path`.
    fn post(&self, path: &str, form: &[(&str, &str)]) -> RequestBuilder {
        let body = Url::parse_with_params("http://x", form).unwrap();
        self.browser
            .post(format!("{}{path}", self.url))
            .header("cookie", &self.cookie)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body.query().unwrap().to_owned())
    }
}
