//! MCP's authorization, on this computer, in the person's own browser: where the server's
//! sign-in is (RFC 9728's protected resource metadata, then RFC 8414's authorization server
//! metadata, or the older spec's defaults on the server's own origin), an app registered for
//! OpenHerd there (RFC 7591's dynamic client registration), and the sign-in itself (an
//! authorization code with PKCE, RFC 7636, for this MCP server only, RFC 8707). The gate gets
//! the tokens; this computer keeps nothing else.

use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::callback::{Back, Callback, PATIENCE};
use super::net::{Ask, Web, encode};
use super::probe::Challenge;
use crate::connect::store::OAuth;
use crate::fail::stop;
use crate::paths::now;

/// Where a server's sign-in is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Server {
    /// Where the browser signs in.
    pub(super) authorize: String,
    /// Where codes and refresh tokens become access tokens.
    pub(super) token: String,
    /// Where an app is registered, if apps may register themselves.
    pub(super) register: Option<String>,
    /// The MCP server the tokens are for.
    pub(super) resource: String,
    /// The scope to ask for, if any.
    pub(super) scope: Option<String>,
}

/// The URL's origin: `https://host[:port]`.
fn origin(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    format!("https://{host}")
}

/// The URL's path, without a trailing `/` (empty for none).
fn path_of(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    rest.find('/')
        .map_or("", |i| &rest[i..])
        .trim_end_matches('/')
        .to_string()
}

/// The first of `urls` that answers with a JSON object.
fn first_json(web: &dyn Web, urls: &[String]) -> Option<Value> {
    urls.iter().find_map(|url| {
        let got = web.send(&Ask::get(url)).ok()?.json()?;
        got.is_object().then_some(got)
    })
}

/// Where the MCP server at `url` has its sign-in, from what its 401 said.
pub(super) fn discover(web: &dyn Web, url: &str, said: &Challenge) -> anyhow::Result<Server> {
    let (o, p) = (origin(url), path_of(url));
    let mut places: Vec<String> = said.metadata.iter().cloned().collect();
    if !p.is_empty() {
        places.push(format!("{o}/.well-known/oauth-protected-resource{p}"));
    }
    places.push(format!("{o}/.well-known/oauth-protected-resource"));
    let resource = first_json(web, &places);
    let issuer = resource
        .as_ref()
        .and_then(|r| r.get("authorization_servers")?.get(0)?.as_str())
        .map_or_else(|| o.clone(), |s| s.trim_end_matches('/').to_string());
    let scope = said.scope.clone().or_else(|| {
        let scopes = resource.as_ref()?.get("scopes_supported")?.as_array()?;
        let words: Vec<&str> = scopes.iter().filter_map(Value::as_str).collect();
        (!words.is_empty()).then(|| words.join(" "))
    });
    let resource = resource
        .as_ref()
        .and_then(|r| r.get("resource")?.as_str().map(str::to_string))
        .unwrap_or_else(|| url.to_string());
    let meta = first_json(web, &metadata_places(&issuer));
    let at = |key: &str, default: &str| {
        meta.as_ref()
            .and_then(|m| m.get(key)?.as_str().map(str::to_string))
            .or_else(|| (meta.is_none() && !default.is_empty()).then(|| format!("{o}{default}")))
    };
    let (Some(authorize), Some(token)) = (
        at("authorization_endpoint", "/authorize"),
        at("token_endpoint", "/token"),
    ) else {
        return Err(stop!(
            "{url}'s sign-in names no authorization and token endpoints, so OpenHerd can't sign in to it."
        ));
    };
    let server = Server {
        authorize,
        token,
        register: at("registration_endpoint", "/register"),
        resource,
        scope,
    };
    for endpoint in [&server.authorize, &server.token]
        .into_iter()
        .chain(server.register.as_ref())
    {
        if !endpoint.starts_with("https://") {
            return Err(stop!(
                "{url}'s sign-in is at {endpoint}, not over HTTPS, so OpenHerd won't sign in there."
            ));
        }
    }
    Ok(server)
}

/// Where an authorization server at `issuer` may describe itself (RFC 8414's and `OpenID` Connect's, with
/// the issuer's path after the well-known part first, then after it).
fn metadata_places(issuer: &str) -> Vec<String> {
    let (o, p) = (origin(issuer), path_of(issuer));
    if p.is_empty() {
        return vec![
            format!("{o}/.well-known/oauth-authorization-server"),
            format!("{o}/.well-known/openid-configuration"),
        ];
    }
    vec![
        format!("{o}/.well-known/oauth-authorization-server{p}"),
        format!("{o}/.well-known/openid-configuration{p}"),
        format!("{o}{p}/.well-known/openid-configuration"),
    ]
}

/// The app OpenHerd registers at a server: its id, and its secret if the server gave one.
fn register(
    web: &dyn Web,
    server: &Server,
    redirect: &str,
) -> anyhow::Result<(String, Option<String>)> {
    let Some(at) = &server.register else {
        return Err(stop!(
            "This server's sign-in takes no apps that register themselves (MCP's dynamic client registration), so OpenHerd can't sign in to it."
        ));
    };
    let mut app = json!({
        "client_name": "OpenHerd",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if let Some(scope) = &server.scope {
        app["scope"] = json!(scope);
    }
    let reply = web
        .send(&Ask::json(at, &app))
        .map_err(|e| stop!("The server's sign-in didn't answer ({e}). Try again."))?;
    let got = reply.json().ok_or_else(|| {
        stop!(
            "The server's sign-in turned down OpenHerd's app (HTTP {}). Try again.",
            reply.status
        )
    })?;
    let id = got.get("client_id").and_then(Value::as_str);
    let id =
        id.ok_or_else(|| stop!("The server's sign-in gave OpenHerd's app no id. Try again."))?;
    let secret = got
        .get("client_secret")
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok((id.to_string(), secret))
}

/// A PKCE pair: the verifier, and its S256 challenge.
pub(super) fn pkce() -> (String, String) {
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let hash = Sha256::digest(verifier.as_bytes());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hash);
    (verifier, challenge)
}

/// The address the browser opens to sign in.
pub(super) fn authorize_url(
    server: &Server,
    client: &str,
    redirect: &str,
    challenge: &str,
    state: &str,
) -> String {
    let mut fields = vec![
        ("response_type", "code"),
        ("client_id", client),
        ("redirect_uri", redirect),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
        ("resource", server.resource.as_str()),
    ];
    if let Some(scope) = &server.scope {
        fields.push(("scope", scope));
    }
    let query: Vec<String> = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect();
    let join = if server.authorize.contains('?') {
        '&'
    } else {
        '?'
    };
    format!("{}{join}{}", server.authorize, query.join("&"))
}

/// Signs in to the MCP server at `url` in the person's browser (`open` opens a link there):
/// the sign-in, as the gate keeps it.
pub(super) fn sign_in(
    web: &dyn Web,
    url: &str,
    said: &Challenge,
    open: &dyn Fn(&str),
) -> anyhow::Result<OAuth> {
    let server = discover(web, url, said)?;
    let callback = Callback::open()?;
    let redirect = callback.redirect();
    let (client_id, client_secret) = register(web, &server, &redirect)?;
    let (verifier, challenge) = pkce();
    let state = uuid::Uuid::new_v4().simple().to_string();
    open(&authorize_url(
        &server, &client_id, &redirect, &challenge, &state,
    ));
    let code = match callback.wait(url, PATIENCE) {
        Some(Back::Code(code, back)) if back == state => code,
        Some(Back::Code(..)) => {
            return Err(stop!(
                "The sign-in came back for another request. Try again."
            ));
        }
        Some(Back::Error(why)) => {
            return Err(stop!("The sign-in didn't go through ({why}). Try again."));
        }
        None => return Err(stop!("No sign-in came back in 10 minutes. Try again.")),
    };
    let mut fields = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
        ("resource", server.resource.as_str()),
    ];
    if let Some(secret) = &client_secret {
        fields.push(("client_secret", secret));
    }
    let reply = web
        .send(&Ask::form(&server.token, &fields))
        .map_err(|e| stop!("The server's sign-in didn't answer ({e}). Try again."))?;
    let got = reply.json().ok_or_else(|| {
        stop!(
            "The server's sign-in gave no token (HTTP {}). Try again.",
            reply.status
        )
    })?;
    tokens(&got, server, client_id, client_secret)
}

/// The sign-in, from the token endpoint's answer.
fn tokens(
    got: &Value,
    server: Server,
    client_id: String,
    client_secret: Option<String>,
) -> anyhow::Result<OAuth> {
    let text = |key: &str| {
        got.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let access = text("access_token")
        .ok_or_else(|| stop!("The server's sign-in gave no access token. Try again."))?;
    let lasts = got
        .get("expires_in")
        .and_then(Value::as_f64)
        .unwrap_or(3600.0);
    Ok(OAuth {
        token_url: server.token,
        client_id,
        client_secret,
        resource: Some(server.resource),
        access_token: access,
        refresh_token: text("refresh_token"),
        expires_at: now() + lasts,
    })
}
