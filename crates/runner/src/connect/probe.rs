//! What a URL is: an MCP server (it answers MCP's first request, `initialize`), and how it signs
//! in, from its answer without a key: a 401 that names where its OAuth sign-in is described
//! (MCP's authorization: RFC 9728's protected resource metadata), or one that doesn't.

use serde_json::json;

use super::net::{Ask, Reply, Web};

/// What a URL answered MCP's first request with.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// It's an MCP server, and let the request in.
    Open,
    /// It wants a sign-in (401 or 403): what its `WWW-Authenticate` says.
    Closed(Challenge),
    /// Something else: its status and content type.
    Other(u16, String),
}

/// What a `WWW-Authenticate: Bearer …` header says about signing in.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Challenge {
    /// Where its protected resource metadata is, if it says.
    pub(super) metadata: Option<String>,
    /// The scope it asks for, if it says.
    pub(super) scope: Option<String>,
}

/// MCP's first request, `initialize`.
fn initialize(url: &str) -> Ask {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "openherd", "version": env!("CARGO_PKG_VERSION")},
        },
    });
    let mut ask = Ask::json(url, &body);
    ask.headers[0].1 = "application/json, text/event-stream".into();
    // The answer may be a stream: its status and headers say enough.
    ask.read = false;
    ask
}

/// Sends `initialize` to `url`, with this header if given: what it answered.
pub(super) fn probe(
    web: &dyn Web,
    url: &str,
    header: Option<(&str, &str)>,
) -> Result<Answer, String> {
    let mut ask = initialize(url);
    if let Some((name, value)) = header {
        ask = ask.header(name, value);
    }
    let reply = web.send(&ask)?;
    Ok(read(&reply))
}

/// What an answer to `initialize` says.
fn read(reply: &Reply) -> Answer {
    let kind = reply
        .header("content-type")
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match reply.status {
        401 | 403 => Answer::Closed(challenge(reply.header("www-authenticate").unwrap_or(""))),
        200..300 if kind == "application/json" || kind == "text/event-stream" => Answer::Open,
        status => Answer::Other(status, kind),
    }
}

/// What a `WWW-Authenticate` header says: its `resource_metadata` and `scope` parameters.
pub(super) fn challenge(header: &str) -> Challenge {
    let mut out = Challenge::default();
    let mut rest = header.trim();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else {
            break;
        };
        // The parameter's name is the last word before `=` (after a scheme or a comma).
        let name = rest[..eq]
            .rsplit([' ', ','])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let (value, after) = value_at(&rest[eq + 1..]);
        match name.as_str() {
            "resource_metadata" => out.metadata = Some(value).filter(|s| !s.is_empty()),
            "scope" => out.scope = Some(value).filter(|s| !s.is_empty()),
            _ => {}
        }
        rest = after.trim_start_matches([' ', ',']);
    }
    out
}

/// A parameter's value (quoted, or a token) at the start of `text`, and what follows it.
fn value_at(text: &str) -> (String, &str) {
    let text = text.trim_start();
    if let Some(quoted) = text.strip_prefix('"') {
        let mut value = String::new();
        let mut chars = quoted.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => {
                    if let Some((_, next)) = chars.next() {
                        value.push(next);
                    }
                }
                '"' => return (value, &quoted[i + 1..]),
                c => value.push(c),
            }
        }
        return (value, "");
    }
    let end = text.find([',', ' ']).unwrap_or(text.len());
    (text[..end].to_string(), &text[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_names_its_metadata_and_scope() {
        let said = challenge(
            r#"Bearer realm="mcp", error="invalid_token", resource_metadata="https://x.example/.well-known/oauth-protected-resource/mcp", scope="read write""#,
        );
        assert_eq!(
            said.metadata.as_deref(),
            Some("https://x.example/.well-known/oauth-protected-resource/mcp")
        );
        assert_eq!(said.scope.as_deref(), Some("read write"));
        let bare = challenge("Bearer resource_metadata=https://x.example/m,scope=a");
        assert_eq!(bare.metadata.as_deref(), Some("https://x.example/m"));
        assert_eq!(bare.scope.as_deref(), Some("a"));
        assert_eq!(challenge("Bearer"), Challenge::default());
        assert_eq!(challenge(""), Challenge::default());
        let odd = challenge(r#"Bearer scope="a \"b\"", resource_metadata=""#);
        assert_eq!(odd.scope.as_deref(), Some(r#"a "b""#));
    }

    #[test]
    fn an_answer_says_what_the_url_is() {
        let reply = |status, kind: &str, auth: &str| Reply {
            status,
            headers: vec![
                ("Content-Type".into(), kind.into()),
                ("WWW-Authenticate".into(), auth.into()),
            ],
            body: String::new(),
        };
        let open = reply(200, "text/event-stream; charset=utf-8", "");
        assert_eq!(read(&open), Answer::Open);
        assert_eq!(read(&reply(200, "application/json", "")), Answer::Open);
        assert_eq!(
            read(&reply(200, "text/html", "")),
            Answer::Other(200, "text/html".into())
        );
        let closed = read(&reply(401, "", r#"Bearer resource_metadata="https://m""#));
        assert!(matches!(closed, Answer::Closed(c) if c.metadata.as_deref() == Some("https://m")));
        assert_eq!(read(&reply(404, "", "")), Answer::Other(404, String::new()));
    }
}
