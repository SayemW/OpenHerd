//! The sign-ins' requests to services, through one door, so a test can stand in for every service:
//! in tests nothing is ever sent.

use std::time::Duration;

use serde_json::Value;

use crate::web::WebError;

/// A request: where it goes, its headers (besides the runner's name), what it sends, and how long
/// it may take.
pub(super) struct Ask<'a> {
    /// Where it goes.
    pub(super) url: &'a str,
    /// Its headers, besides the runner's name.
    pub(super) headers: &'a [(&'a str, &'a str)],
    /// What it sends.
    pub(super) body: Body<'a>,
    /// How long it may take.
    pub(super) timeout: Duration,
}

/// What a request sends.
pub(super) enum Body<'a> {
    /// Nothing: a GET.
    Nothing,
    /// A form, sent with POST; its answer is JSON (GitHub's and Google's sign-ins).
    Form(&'a [(&'a str, &'a str)]),
    /// JSON, sent with POST.
    Json(&'a Value),
}

/// A service's good answer: its headers and its body.
#[derive(Debug, Default)]
pub(super) struct Reply {
    /// Its headers, as (name, value).
    pub(super) headers: Vec<(String, String)>,
    /// Its body.
    pub(super) body: String,
}

impl Reply {
    /// The header called `name` (in any case), if the answer has it.
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The body, read as JSON.
    pub(super) fn json(&self) -> Result<Value, WebError> {
        serde_json::from_str(&self.body).map_err(|e| WebError::Net(e.to_string()))
    }
}

/// Sends a request: the service's answer when it's good (2xx), or why there's none.
#[cfg(not(test))]
pub(super) fn send(ask: &Ask<'_>) -> Result<Reply, WebError> {
    match ask.body {
        Body::Form(fields) => crate::web::post_form(ask.url, fields, ask.timeout).map(|v| Reply {
            headers: Vec::new(),
            body: v.to_string(),
        }),
        _ => direct(ask),
    }
}

/// Sends a request with headers `crate::web` doesn't set, or reads its answer's headers.
#[cfg_attr(test, allow(dead_code))]
fn direct(ask: &Ask<'_>) -> Result<Reply, WebError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(ask.timeout))
        .user_agent("openherd")
        .build()
        .into();
    let got = if let Body::Json(body) = ask.body {
        let mut req = agent.post(ask.url);
        for (k, v) in ask.headers {
            req = req.header(*k, *v);
        }
        req.send(body.to_string())
    } else {
        let mut req = agent.get(ask.url);
        for (k, v) in ask.headers {
            req = req.header(*k, *v);
        }
        req.call()
    };
    let mut response = got.map_err(|e| WebError::Net(e.to_string()))?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| WebError::Net(e.to_string()))?;
    if (200..300).contains(&status) {
        Ok(Reply { headers, body })
    } else {
        Err(WebError::Status(status, body))
    }
}

/// A test's stand-in for every service: given the request, the answer.
#[cfg(test)]
pub(super) type FakeNet = Box<dyn Fn(&Ask<'_>) -> Result<Reply, WebError>>;

#[cfg(test)]
thread_local! {
    /// This thread's stand-in for every service.
    static FAKE: std::cell::RefCell<Option<FakeNet>> = const { std::cell::RefCell::new(None) };
}

/// In tests: the stand-in's answer. With none, no service can be reached.
#[cfg(test)]
pub(super) fn send(ask: &Ask<'_>) -> Result<Reply, WebError> {
    FAKE.with(|f| {
        f.borrow().as_ref().map_or_else(
            || Err(WebError::Net("no network in tests".into())),
            |fake| fake(ask),
        )
    })
}

/// Runs `f` with `fake` standing in for every service the sign-ins ask, on this thread only.
#[cfg(test)]
pub(super) fn with_net<T>(fake: FakeNet, f: impl FnOnce() -> T) -> T {
    FAKE.with(|slot| *slot.borrow_mut() = Some(fake));
    let out = f();
    FAKE.with(|slot| *slot.borrow_mut() = None);
    out
}
