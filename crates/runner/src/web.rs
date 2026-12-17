//! Requests to OpenHerd and other services, named `openherd` (a site behind Cloudflare
//! refuses a client with no name).

use std::time::Duration;

use serde_json::Value;

/// Why a request got no good answer.
#[derive(Debug)]
pub(crate) enum WebError {
    /// The service answered with this status, and this body.
    Status(u16, String),
    /// The service couldn't be reached, or its answer couldn't be read.
    Net(String),
}

impl std::fmt::Display for WebError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Status(code, _) => write!(f, "HTTP {code}"),
            Self::Net(why) => f.write_str(why),
        }
    }
}

impl WebError {
    /// The status the service answered with, if it answered.
    pub(crate) fn status(&self) -> Option<u16> {
        match self {
            Self::Status(code, _) => Some(*code),
            Self::Net(_) => None,
        }
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent("openherd")
        .build()
        .into()
}

fn answer(
    got: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(String, String), WebError> {
    let mut response = got.map_err(|e| WebError::Net(e.to_string()))?;
    let status = response.status().as_u16();
    let kind = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| WebError::Net(e.to_string()))?;
    if (200..300).contains(&status) {
        Ok((kind, body))
    } else {
        Err(WebError::Status(status, body))
    }
}

/// GETs `url` and reads its answer as text: (its content type, its body).
pub(crate) fn get_text(
    url: &str,
    accept: &str,
    timeout: Duration,
) -> Result<(String, String), WebError> {
    answer(agent(timeout).get(url).header("Accept", accept).call())
}

/// GETs `url` and reads its answer as bytes, up to `limit` of them: a program, say.
pub(crate) fn get_bytes(url: &str, limit: u64, timeout: Duration) -> Result<Vec<u8>, WebError> {
    let mut response = agent(timeout)
        .get(url)
        .call()
        .map_err(|e| WebError::Net(e.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| WebError::Net(e.to_string()))?;
    if (200..300).contains(&status) {
        Ok(body)
    } else {
        Err(WebError::Status(
            status,
            String::from_utf8_lossy(&body).into_owned(),
        ))
    }
}

/// GETs `url` and reads its answer as JSON.
pub(crate) fn get_json(url: &str, key: Option<&str>, timeout: Duration) -> Result<Value, WebError> {
    let mut req = agent(timeout).get(url).header("Accept", "application/json");
    if let Some(key) = key {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let (_, body) = answer(req.call())?;
    serde_json::from_str(&body).map_err(|e| WebError::Net(e.to_string()))
}

/// POSTs `body` as JSON to `url`, with `key` as its bearer token if given, and reads the answer
/// as JSON (`null` for an empty one).
pub(crate) fn post_json(
    url: &str,
    body: &Value,
    key: Option<&str>,
    timeout: Duration,
) -> Result<Value, WebError> {
    let mut req = agent(timeout)
        .post(url)
        .header("Content-Type", "application/json");
    if let Some(key) = key {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let (_, text) = answer(req.send(body.to_string()))?;
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| WebError::Net(e.to_string()))
}

// Tests stand in for every request the sign-ins make, forms too.
#[cfg_attr(test, allow(dead_code))]
/// POSTs a form to `url` (GitHub's sign-in takes these) and reads the answer as JSON.
pub(crate) fn post_form(
    url: &str,
    fields: &[(&str, &str)],
    timeout: Duration,
) -> Result<Value, WebError> {
    let req = agent(timeout)
        .post(url)
        .header("Accept", "application/json");
    let (_, text) = answer(req.send_form(fields.iter().copied()))?;
    serde_json::from_str(&text).map_err(|e| WebError::Net(e.to_string()))
}

/// What a service said in its error answer, for the person: never the key. OpenHerd's errors are
/// `{"error": "…"}`; the model services' are `{"error": {"message": "…"}}`.
pub(crate) fn service_said(e: &WebError) -> String {
    let WebError::Status(code, body) = e else {
        return e.to_string();
    };
    let said = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        let error = v.get("error")?;
        error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .map(str::to_string)
    });
    match said {
        Some(s) if !s.is_empty() => {
            format!("HTTP {code}: {}", s.chars().take(160).collect::<String>())
        }
        _ => format!("HTTP {code}"),
    }
}

/// `text`, made safe to put in a URL path or query.
pub(crate) fn quote(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_error_says_its_message_never_more() {
        let model = WebError::Status(401, r#"{"error":{"message":"invalid x-api-key"}}"#.into());
        assert_eq!(service_said(&model), "HTTP 401: invalid x-api-key");
        let ours = WebError::Status(422, r#"{"error":"GitHub has no public repository"}"#.into());
        assert_eq!(
            service_said(&ours),
            "HTTP 422: GitHub has no public repository"
        );
        assert_eq!(
            service_said(&WebError::Status(500, "oops".into())),
            "HTTP 500"
        );
    }

    #[test]
    fn names_are_quoted_for_paths() {
        assert_eq!(quote("herd-e2e test/1"), "herd-e2e%20test%2F1");
    }
}
