//! What `openherd connect` takes: a name for the connection, its address, the header its key
//! goes in and the variable that holds its placeholder, each checked before anything is kept.

use crate::fail::stop;
use crate::sandbox::box_env;

/// The longest name a connection has.
const LONGEST: usize = 40;

/// Variables an API's placeholder can't take beside those the box sets
/// ([`crate::sandbox::box_env`]): the shell's own.
const SHELLS: [&str; 4] = ["PATH", "USER", "SHELL", "TERM"];

/// Headers a key can't go in: they say how the request travels, not who sends it.
const NOT_KEYS: [&str; 9] = [
    "host",
    "content-length",
    "content-type",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "upgrade",
    "te",
    "cookie",
];

/// A connection's name: lowercase letters, digits, `-` and `_`, as every agent app takes it.
pub(super) fn name(name: &str) -> anyhow::Result<String> {
    let ok = !name.is_empty()
        && name.len() <= LONGEST
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !ok {
        return Err(stop!(
            "A connection's name is lowercase letters, digits, - and _ (up to {LONGEST}), like \
             linear or brave-search."
        ));
    }
    if name == crate::run::MCP {
        return Err(stop!(
            "openherd is OpenHerd's own MCP server in every agent app: give this one another name."
        ));
    }
    Ok(name.to_string())
}

/// A connection's address: over HTTPS, without a key or a fragment in it. Its host, lowercased.
pub(super) fn url(url: &str) -> anyhow::Result<(String, String)> {
    let url = url.trim();
    let uri: http::Uri = url
        .parse()
        .map_err(|_| stop!("{url} isn't an address: give one like https://mcp.example.com/mcp"))?;
    if uri.scheme_str() != Some("https") {
        return Err(stop!(
            "Connections go over HTTPS only, so their keys go out encrypted: give an https:// \
             address."
        ));
    }
    let Some(authority) = uri.authority() else {
        return Err(stop!(
            "{url} names no host: give one like https://mcp.example.com/mcp"
        ));
    };
    if authority.as_str().contains('@') || url.contains('#') {
        return Err(stop!(
            "Give the address without a name, password or #part in it: the key goes in a header."
        ));
    }
    let host = authority
        .host()
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    Ok((url.to_string(), host))
}

/// The header a key goes in: Authorization (as `Bearer KEY`) unless another is named.
pub(super) fn header(header: Option<&str>) -> anyhow::Result<String> {
    let header = header.unwrap_or("Authorization").trim();
    let name = http::HeaderName::from_bytes(header.as_bytes()).map_err(|_| {
        stop!("{header} isn't a header's name: give one like X-API-Key, or leave --header out.")
    })?;
    let lower = name.as_str();
    if NOT_KEYS.contains(&lower) || lower.starts_with("proxy-") || lower.starts_with("sec-") {
        return Err(stop!(
            "A key can't go in {header}: give the header the service reads it from, like \
             X-API-Key."
        ));
    }
    Ok(header.to_string())
}

/// The variable an API's placeholder is in: capitals, digits and `_`, and not one of the box's.
pub(super) fn env(var: &str) -> anyhow::Result<String> {
    let ok = !var.is_empty()
        && var.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && var
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(stop!(
            "{var} isn't a variable's name: capitals, digits and _, like OPENAI_API_KEY."
        ));
    }
    let lower = var.to_ascii_lowercase();
    let taken = SHELLS.contains(&var) || box_env().iter().any(|(k, _)| *k == var);
    if taken || var.starts_with("OPENHERD_") || lower.ends_with("_proxy") {
        return Err(stop!(
            "{var} is the box's own: give the API's key another variable, like OPENAI_API_KEY."
        ));
    }
    Ok(var.to_string())
}

/// A placeholder for a connection's secret: its name and a random part, so no two are alike.
pub(super) fn placeholder(name: &str) -> String {
    let random = uuid::Uuid::new_v4().simple().to_string();
    format!("openherd-gate-{name}-{}", &random[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_ones_every_agent_app_takes() {
        for good in ["linear", "brave-search", "a1", "x_y"] {
            assert_eq!(name(good).unwrap(), good);
        }
        let long = "a".repeat(41);
        for bad in [
            "",
            "Linear",
            "-x",
            "a b",
            "a.b",
            "é",
            "openherd",
            long.as_str(),
        ] {
            assert!(name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn addresses_are_https_with_a_host_and_nothing_secret() {
        assert_eq!(
            url(" https://MCP.Example.com./mcp/ ").unwrap(),
            (
                "https://MCP.Example.com./mcp/".into(),
                "mcp.example.com".into()
            )
        );
        assert_eq!(url("https://[::1]:8443/x").unwrap().1, "::1");
        for bad in [
            "http://mcp.example.com/mcp",
            "mcp.example.com",
            "https://user:pw@mcp.example.com/mcp",
            "https://mcp.example.com/mcp#x",
            "not a url",
        ] {
            assert!(url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn keys_go_in_a_header_that_carries_keys() {
        assert_eq!(header(None).unwrap(), "Authorization");
        assert_eq!(header(Some("X-API-Key")).unwrap(), "X-API-Key");
        for bad in [
            "Host",
            "Content-Length",
            "Proxy-Authorization",
            "bad header",
            "",
        ] {
            assert!(header(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn variables_are_the_apis_own() {
        assert_eq!(env("OPENAI_API_KEY").unwrap(), "OPENAI_API_KEY");
        for bad in [
            "openai",
            "1KEY",
            "HOME",
            "OPENHERD_TOKEN",
            "HTTPS_PROXY",
            "GH_TOKEN",
            "",
        ] {
            assert!(env(bad).is_err(), "{bad}");
        }
        // Every variable the box sets is its own, as it grows.
        for (k, _) in box_env() {
            assert!(env(k).is_err(), "{k}");
        }
    }

    #[test]
    fn placeholders_name_their_connection_and_differ() {
        let (a, b) = (placeholder("linear"), placeholder("linear"));
        assert!(
            a.starts_with("openherd-gate-linear-") && a.len() == "openherd-gate-linear-".len() + 16
        );
        assert_ne!(a, b);
    }
}
