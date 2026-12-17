//! Headers about one hop of a connection are never passed on, so each side frames its messages
//! itself: what the service reads is what the gate checked (no request smuggled in a second
//! framing).

use http::{HeaderMap, HeaderValue, header};

/// Headers about one hop, never passed on.
const HOP: [&str; 11] = [
    "connection",
    "proxy-connection",
    "keep-alive",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "proxy-authorization",
    "proxy-authenticate",
    "expect",
    "http2-settings",
];

/// `headers` without those about one hop (and those `Connection` names). `upgrade`: a WebSocket
/// upgrade, whose `Upgrade` and `Connection: Upgrade` stay.
pub(crate) fn hop_free(headers: &HeaderMap, upgrade: bool) -> HeaderMap {
    let listed: Vec<String> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|v| v.trim().to_ascii_lowercase())
        .collect();
    let mut out = HeaderMap::new();
    for (name, value) in headers {
        let n = name.as_str();
        let trailers = n == "te" && value.as_bytes().eq_ignore_ascii_case(b"trailers");
        let hop = (HOP.contains(&n) && !trailers) || listed.iter().any(|l| l == n);
        if hop && !(upgrade && n == "upgrade") {
            continue;
        }
        out.append(name.clone(), value.clone());
    }
    if upgrade {
        out.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    }
    out
}

/// Whether a request asks for a WebSocket (HTTP/1.1's upgrade).
pub(crate) fn websocket(headers: &HeaderMap) -> bool {
    let has = |name: header::HeaderName, token: &str| {
        headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|v| v.trim().eq_ignore_ascii_case(token))
    };
    has(header::CONNECTION, "upgrade") && has(header::UPGRADE, "websocket")
}

/// Cookies in one header, as HTTP/1.1 wants them (HTTP/2 may split them).
pub(crate) fn join_cookies(headers: &mut HeaderMap) {
    let cookies: Vec<&[u8]> = headers
        .get_all(header::COOKIE)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect();
    if cookies.len() < 2 {
        return;
    }
    let joined = cookies.join(&b"; "[..]);
    if let Ok(value) = HeaderValue::from_bytes(&joined) {
        headers.insert(header::COOKIE, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, HeaderValue::from_static(v));
        }
        h
    }

    #[test]
    fn one_hops_headers_stay_behind() {
        let h = map(&[
            ("connection", "keep-alive, X-Secret"),
            ("x-secret", "1"),
            ("transfer-encoding", "chunked"),
            ("te", "gzip"),
            ("upgrade", "h2c"),
            ("proxy-authorization", "Basic x"),
            ("expect", "100-continue"),
            ("accept", "*/*"),
        ]);
        let out = hop_free(&h, false);
        assert_eq!(out.len(), 1);
        assert_eq!(out["accept"], "*/*");
        let ws = map(&[
            ("connection", "Upgrade"),
            ("upgrade", "websocket"),
            ("te", "trailers"),
        ]);
        assert!(websocket(&ws));
        let out = hop_free(&ws, true);
        assert_eq!(out["upgrade"], "websocket");
        assert_eq!(out["connection"], "Upgrade");
        assert_eq!(out["te"], "trailers");
        assert!(!websocket(&map(&[("upgrade", "websocket")])));
    }

    #[test]
    fn cookies_join() {
        let mut h = map(&[("cookie", "a=1"), ("cookie", "b=2")]);
        join_cookies(&mut h);
        assert_eq!(h.get_all("cookie").iter().count(), 1);
        assert_eq!(h["cookie"], "a=1; b=2");
    }
}
