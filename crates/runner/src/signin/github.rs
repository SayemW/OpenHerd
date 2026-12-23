//! GitHub's sign-in for the gate, with OpenHerd's GitHub app: GitHub's device sign-in, which asks
//! for `SCOPES` only, so the key reaches public repositories and nothing private.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};

use super::net::{self, Ask, Body};
use super::{GITHUB_LOGIN, int_of, pause, read_json, tell, text_at, truthy, webbrowser_open};
use crate::fail::stop;
use crate::paths::{now, path, write_private};
use crate::web::service_said;

/// OpenHerd's GitHub app. Its client ID is public: it names the app on GitHub's sign-in page,
/// which asks for public repositories only.
pub(super) const GITHUB_APP: &str = "Ov23liJYMO2gLtIeyVpf";
/// What the sign-in asks for: public repositories, and their workflow files, which GitHub keeps to
/// keys with a scope of their own. Without it GitHub also refuses a push to a fork that brings in
/// workflows its original changed since.
pub(super) const SCOPES: [&str; 2] = ["public_repo", "workflow"];
/// Where a device sign-in starts.
pub(super) const DEVICE_URL: &str = "https://github.com/login/device/code";
/// Where a device sign-in gets its key.
pub(super) const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
/// Who the key signs in as, and (in a header) what it may do.
pub(super) const USER_URL: &str = "https://api.github.com/user";
/// Said when the sign-in didn't go through.
const AGAIN: &str = "Try again: openherd login github";

/// The person's GitHub sign-in for the gate (OpenHerd's app), if they signed in.
pub(crate) fn github_login() -> Option<Value> {
    read_json(&path(&["secrets", GITHUB_LOGIN]))
}

/// The key of the person's GitHub sign-in, if they signed in.
pub(crate) fn github_key() -> Option<String> {
    text_at(github_login().as_ref(), "key").map(str::to_string)
}

/// POSTs a form to GitHub's sign-in and reads its JSON answer.
fn github_post(url: &str, fields: &[(&str, &str)]) -> anyhow::Result<Value> {
    let ask = Ask {
        url,
        headers: &[],
        body: Body::Form(fields),
        timeout: Duration::from_secs(30),
    };
    net::send(&ask)
        .and_then(|r| r.json())
        .map_err(|e| stop!("GitHub didn't answer ({}). {AGAIN}", service_said(&e)))
}

/// What one look at the sign-in found.
enum Poll {
    /// The person hasn't entered the code yet: look again after this many seconds.
    Wait(u64),
    /// GitHub gave the key.
    Got(Value),
}

/// GitHub's device sign-in with OpenHerd's app, which asks for `SCOPES` only: the key reaches
/// public repositories and nothing private. The person enters a code on github.com.
pub(super) fn login_github() -> anyhow::Result<()> {
    let code = github_post(
        DEVICE_URL,
        &[("client_id", GITHUB_APP), ("scope", &SCOPES.join(" "))],
    )?;
    let field = |k: &str| code.get(k).and_then(Value::as_str);
    let (Some(uri), Some(user_code), Some(device)) = (
        field("verification_uri"),
        field("user_code"),
        field("device_code"),
    ) else {
        return Err(stop!("GitHub gave no code to enter. {AGAIN}"));
    };
    tell(&format!(
        "Open {uri} and enter the code {user_code}.\nGitHub asks you to authorize OpenHerd for \
         your public repositories and their workflows."
    ));
    webbrowser_open(uri);
    let mut wait = int_of(code.get("interval"), 5);
    let lifetime = int_of(code.get("expires_in"), 900);
    #[allow(clippy::cast_precision_loss)] // seconds: far below where f64 loses any
    let deadline = now() + lifetime as f64;
    while now() < deadline {
        pause(wait);
        match poll(device, wait)? {
            Poll::Wait(next) => wait = next,
            Poll::Got(got) => return save_github_login(&got),
        }
    }
    Err(stop!("The code expired. {AGAIN}"))
}

/// Asks GitHub once whether the person entered the code.
fn poll(device: &str, wait: u64) -> anyhow::Result<Poll> {
    let got = github_post(
        TOKEN_URL,
        &[
            ("client_id", GITHUB_APP),
            ("device_code", device),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )?;
    let error = got.get("error");
    match error.and_then(Value::as_str) {
        Some("authorization_pending") => Ok(Poll::Wait(wait)),
        Some("slow_down") => Ok(Poll::Wait(int_of(got.get("interval"), wait + 5))),
        _ if truthy(error) => {
            let why = got
                .get("error_description")
                .filter(|d| truthy(Some(d)))
                .or(error)
                .map_or_else(String::new, |v| {
                    v.as_str().map_or_else(|| v.to_string(), str::to_string)
                });
            Err(stop!("GitHub didn't sign you in ({why}). {AGAIN}"))
        }
        _ => Ok(Poll::Got(got)),
    }
}

/// What a key may do beyond public repositories, from GitHub's `X-OAuth-Scopes`: none for a key
/// with no scopes listed (a GitHub App's).
pub(super) fn extra_scopes(scopes: &str) -> Vec<String> {
    let all: BTreeSet<&str> = scopes.split(',').map(str::trim).collect();
    all.into_iter()
        .filter(|s| !s.is_empty() && !SCOPES.contains(s))
        .map(str::to_string)
        .collect()
}

/// Keeps the key GitHub gave, for the gate, once GitHub says it reaches public repositories only.
fn save_github_login(got: &Value) -> anyhow::Result<()> {
    let Some(key) = got.get("access_token").and_then(Value::as_str) else {
        return Err(stop!("GitHub gave no key. {AGAIN}"));
    };
    let auth = format!("token {key}");
    let ask = Ask {
        url: USER_URL,
        headers: &[("Authorization", &auth)],
        body: Body::Nothing,
        timeout: Duration::from_secs(30),
    };
    let reply = net::send(&ask).map_err(|e| {
        stop!(
            "GitHub didn't say who signed in ({}). {AGAIN}",
            service_said(&e)
        )
    })?;
    let me = reply
        .json()
        .ok()
        .and_then(|v| v.get("login").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(|| stop!("GitHub didn't say who signed in. {AGAIN}"))?;
    let extra = extra_scopes(reply.header("X-OAuth-Scopes").unwrap_or(""));
    if !extra.is_empty() {
        // Private repositories, or more than repositories: never at the gate.
        return Err(stop!(
            "That GitHub key can do more than public repositories ({}), so the gate won't keep \
             it. Revoke OpenHerd at https://github.com/settings/applications and sign in again.",
            extra.join(", ")
        ));
    }
    let mut login = json!({"key": key, "login": me, "client_id": GITHUB_APP});
    if truthy(got.get("refresh_token")) {
        #[allow(clippy::cast_precision_loss)] // seconds: far below where f64 loses any
        let expires_at = now() + int_of(got.get("expires_in"), 28_800) as f64;
        login["refresh_token"] = got["refresh_token"].clone();
        login["expires_at"] = json!(expires_at);
    }
    write_private(&path(&["secrets", GITHUB_LOGIN]), &login.to_string())?;
    // The gate's refreshed copy of the old sign-in, if there's one.
    let _ = std::fs::remove_file(path(&["keys", GITHUB_LOGIN]));
    tell(&format!(
        "GitHub is signed in as {me}, for public repositories. The gate keeps the key."
    ));
    Ok(())
}
