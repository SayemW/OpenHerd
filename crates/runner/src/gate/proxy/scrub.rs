//! A connection's secret kept out of its service's answers. The gate put the real secret in on
//! the way out; a service that sends it back (an echo, an error that quotes it, a debug page)
//! would hand it to the box. So on those answers the gate puts the placeholder back, in the
//! headers and the body: as the body streams (an MCP server's SSE goes on as it comes), holding
//! back only the end of a piece that could begin a secret. The gate asks for answers plain; one
//! encoded all the same is read whole and decoded. A copy the service changes (encoded, cut or
//! masked) isn't the secret as sent, and isn't caught.

use bytes::Bytes;
use futures_util::StreamExt as _;
use http::{HeaderMap, HeaderValue, Response, StatusCode, Version, header};
use http_body_util::{BodyExt, BodyStream, StreamBody};
use hyper::body::{Frame, Incoming};

use super::body::{self, Body, BoxError, LIMIT};
use super::headers::hop_free;
use super::plain;

/// Each real secret the gate sent, and its placeholder.
pub(crate) type Pairs = Vec<(String, String)>;

/// The placeholders put back in a stream, piece by piece.
pub(crate) struct Scrub {
    /// Real secret, placeholder: the longest secret first, so it wins where one begins another.
    pairs: Vec<(Vec<u8>, Vec<u8>)>,
    /// The end of what came, held back: it could begin a secret.
    held: Vec<u8>,
}

impl Scrub {
    pub(crate) fn new(pairs: &Pairs) -> Self {
        let mut pairs: Vec<(Vec<u8>, Vec<u8>)> = pairs
            .iter()
            .filter(|(real, _)| !real.is_empty())
            .map(|(real, placeholder)| {
                (real.clone().into_bytes(), placeholder.clone().into_bytes())
            })
            .collect();
        pairs.sort_by_key(|(real, _)| std::cmp::Reverse(real.len()));
        Self {
            pairs,
            held: Vec::new(),
        }
    }

    /// The next piece of the answer: what can go on now, placeholders back in.
    pub(crate) fn push(&mut self, piece: &[u8]) -> Vec<u8> {
        let mut all = std::mem::take(&mut self.held);
        all.extend_from_slice(piece);
        let mut out = self.replaced(&all);
        let keep = self.begins_a_secret(&out);
        self.held = out.split_off(out.len() - keep);
        out
    }

    /// The end of the answer: what was held back (no whole secret).
    pub(crate) fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }

    /// `data` with every whole secret in it replaced by its placeholder.
    fn replaced(&self, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        let mut at = 0;
        while at < data.len() {
            let found = self
                .pairs
                .iter()
                .find(|(real, _)| data[at..].starts_with(real));
            if let Some((real, placeholder)) = found {
                out.extend_from_slice(placeholder);
                at += real.len();
            } else {
                out.push(data[at]);
                at += 1;
            }
        }
        out
    }

    /// How much of the end of `data` could begin a secret: the longest such end.
    fn begins_a_secret(&self, data: &[u8]) -> usize {
        self.pairs
            .iter()
            .filter_map(|(real, _)| {
                (1..real.len().min(data.len() + 1))
                    .rev()
                    .find(|&n| data.ends_with(&real[..n]))
            })
            .max()
            .unwrap_or(0)
    }
}

/// The text with each real secret replaced by its placeholder.
fn text(scrub: &Scrub, data: &[u8]) -> Vec<u8> {
    scrub.replaced(data)
}

/// Headers with each real secret replaced by its placeholder.
fn headers(scrub: &Scrub, map: &mut HeaderMap) {
    for value in map.values_mut() {
        let clean = text(scrub, value.as_bytes());
        if clean != value.as_bytes()
            && let Ok(clean) = HeaderValue::from_bytes(&clean)
        {
            *value = clean;
        }
    }
}

/// A connection's answer, with the placeholders back where the service sent the real secrets.
pub(crate) async fn answer(response: Response<Incoming>, pairs: &Pairs) -> Response<Body> {
    let scrub = Scrub::new(pairs);
    let (mut parts, incoming) = response.into_parts();
    parts.headers = hop_free(&parts.headers, false);
    parts.version = Version::HTTP_11;
    headers(&scrub, &mut parts.headers);
    // A placeholder's length isn't its secret's: the body's is known once it's sent.
    parts.headers.remove(header::CONTENT_LENGTH);
    let encoding = parts
        .headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .filter(|e| !e.trim().eq_ignore_ascii_case("identity"));
    let Some(encoding) = encoding else {
        return Response::from_parts(parts, streamed(incoming, scrub));
    };
    // Encoded though the gate asked for it plain: read whole, decoded.
    let decoded = match body::read(incoming, LIMIT).await {
        Ok(raw) => body::decode(&raw, Some(&encoding)),
        Err(why) => Err(why),
    };
    match decoded {
        Ok(plain_body) => {
            parts.headers.remove(header::CONTENT_ENCODING);
            Response::from_parts(parts, body::full(text(&scrub, &plain_body)))
        }
        Err(why) => plain(
            StatusCode::BAD_GATEWAY,
            &format!(
                "the gate puts placeholders back in a connection's answers, and this one {why}"
            ),
        ),
    }
}

/// A body streamed through with the placeholders put back. Trailers are dropped: they could
/// carry a secret, and the answers connections give don't use them.
pub(crate) fn streamed(incoming: Incoming, scrub: Scrub) -> Body {
    let frames = BodyStream::new(incoming);
    let pieces = futures_util::stream::unfold(Some((frames, scrub)), |state| async move {
        let (mut frames, mut scrub) = state?;
        loop {
            match frames.next().await {
                Some(Ok(frame)) => {
                    let Ok(data) = frame.into_data() else {
                        continue;
                    };
                    let out = scrub.push(&data);
                    if !out.is_empty() {
                        return Some((Ok(Frame::data(Bytes::from(out))), Some((frames, scrub))));
                    }
                }
                Some(Err(e)) => return Some((Err(BoxError::from(e)), None)),
                None => {
                    let rest = scrub.finish();
                    return (!rest.is_empty()).then(|| (Ok(Frame::data(Bytes::from(rest))), None));
                }
            }
        }
    });
    BodyExt::boxed(StreamBody::new(pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = "sk-real-key-0123456789";
    const PLACEHOLDER: &str = "openherd-gate-api-0123456789abcdef";

    fn scrub() -> Scrub {
        Scrub::new(&vec![
            (REAL.to_string(), PLACEHOLDER.to_string()),
            (
                "tok-abab".to_string(),
                "openherd-gate-two-00000000000000".to_string(),
            ),
        ])
    }

    /// `pieces` through a scrub, joined.
    fn through(pieces: &[&[u8]]) -> String {
        let mut s = scrub();
        let mut out = Vec::new();
        for piece in pieces {
            out.extend(s.push(piece));
        }
        out.extend(s.finish());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_secret_split_anywhere_comes_out_as_its_placeholder() {
        let answer = format!(
            r#"data: {{"echo": "Bearer {REAL}", "again": "{REAL}{REAL}", "two": "tok-ababab tok-abab"}}"#
        );
        let want = answer
            .replace(REAL, PLACEHOLDER)
            .replace("tok-abab", "openherd-gate-two-00000000000000");
        let bytes = answer.as_bytes();
        assert_eq!(through(&[bytes]), want);
        for cut in 0..=bytes.len() {
            assert_eq!(
                through(&[&bytes[..cut], &bytes[cut..]]),
                want,
                "cut at {cut}"
            );
        }
        for (a, b) in [(3, 30), (20, 21), (40, 70), (1, 2)] {
            let pieces = [&bytes[..a], &bytes[a..b], &bytes[b..]];
            assert_eq!(through(&pieces), want, "cut at {a} and {b}");
        }
        let one_by_one: Vec<&[u8]> = bytes.chunks(1).collect();
        assert_eq!(through(&one_by_one), want);
    }

    #[test]
    fn only_what_could_begin_a_secret_is_held_back() {
        let mut s = scrub();
        assert_eq!(
            s.push(b"event: message\ndata: {}\n\n"),
            b"event: message\ndata: {}\n\n"
        );
        assert_eq!(s.push(b"so far sk-re"), b"so far ");
        assert_eq!(s.push(b"ad on"), b"sk-read on", "not a secret after all");
        assert_eq!(s.push(b"tok-a"), b"");
        assert_eq!(s.finish(), b"tok-a", "a secret's start alone at the end");
    }

    #[test]
    fn headers_get_their_placeholders_back() {
        let s = scrub();
        let mut map = HeaderMap::new();
        map.insert(
            "x-echo",
            HeaderValue::from_str(&format!("Bearer {REAL}")).unwrap(),
        );
        map.insert("x-other", HeaderValue::from_static("fine"));
        headers(&s, &mut map);
        assert_eq!(map["x-echo"], format!("Bearer {PLACEHOLDER}").as_str());
        assert_eq!(map["x-other"], "fine");
    }
}
