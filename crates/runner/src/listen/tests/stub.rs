//! A small fake OpenHerd on this computer (127.0.0.1): it answers each request with the next
//! answer it was given (a status, and a body or the default one), 403 once they run out, and
//! keeps each request's query, path and user agent. `GET /v1/me` has answers of its own, 401
//! (no such key) once they run out, and its queries aren't kept.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::super::clock::Fake;

/// An answer: a status, and a body (None: `{"count": 0, "last": null}` for 200, else an error).
pub(super) type Answer = (u16, Option<Value>);

/// 200 with this body.
pub(super) fn ok(body: Value) -> Answer {
    (200, Some(body))
}

/// This status, with the default body.
pub(super) fn code(status: u16) -> Answer {
    (status, None)
}

/// No answer: the connection is held for a minute, by the clock [`Stub::clock`] gave, and cut.
pub(super) fn cut() -> Answer {
    (0, None)
}

/// A request's query, by name.
pub(super) type Query = HashMap<String, String>;

#[derive(Default)]
struct Seen {
    answers: VecDeque<Answer>,
    me: VecDeque<Answer>,
    asked: Vec<Query>,
    agents: Vec<String>,
    paths: Vec<String>,
    clock: Option<Arc<Fake>>,
}

/// The fake OpenHerd, at `site`.
pub(super) struct Stub {
    /// Where it answers: `http://127.0.0.1:PORT`.
    pub(super) site: String,
    seen: Arc<Mutex<Seen>>,
}

impl Stub {
    /// Starts one, on a port of its own.
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Seen::default()));
        let shared = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &shared);
            }
        });
        Self { site, seen }
    }

    /// Answers the next requests with `answers`, and forgets what was asked before.
    pub(super) fn answer(&self, answers: Vec<Answer>) {
        let mut seen = self.seen.lock().unwrap();
        seen.answers = answers.into();
        seen.asked.clear();
    }

    /// Answers the next `GET /v1/me` with `answers`.
    pub(super) fn answer_me(&self, answers: Vec<Answer>) {
        self.seen.lock().unwrap().me = answers.into();
    }

    /// The clock of who asks, for [`cut`].
    pub(super) fn clock(&self, clock: Arc<Fake>) {
        self.seen.lock().unwrap().clock = Some(clock);
    }

    /// The queries asked since the last `answer`.
    pub(super) fn asked(&self) -> Vec<Query> {
        self.seen.lock().unwrap().asked.clone()
    }

    /// Every request's user agent.
    pub(super) fn agents(&self) -> Vec<String> {
        self.seen.lock().unwrap().agents.clone()
    }

    /// Every request's method and path.
    pub(super) fn paths(&self) -> Vec<String> {
        self.seen.lock().unwrap().paths.clone()
    }
}

/// `%41+b` as `A b`.
fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap();
                out.push(u8::from_str_radix(hex, 16).unwrap());
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).unwrap()
}

/// The query of a request's target.
fn query(target: &str) -> Query {
    let Some((_, query)) = target.split_once('?') else {
        return Query::new();
    };
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (unquote(k), unquote(v)))
        .collect()
}

/// Reads one request and answers it.
fn serve(stream: TcpStream, seen: &Mutex<Seen>) {
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let (mut length, mut agent) = (0usize, String::new());
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().unwrap_or(0),
                "user-agent" => agent = value.trim().to_string(),
                _ => {}
            }
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    let (status, body) = {
        let mut seen = seen.lock().unwrap();
        let at = target.split('?').next().unwrap_or("").to_string();
        seen.agents.push(agent);
        seen.paths.push(format!("{method} {at}"));
        if at == "/v1/me" {
            seen.me.pop_front().unwrap_or((401, None))
        } else {
            seen.asked.push(query(&target));
            let answer = seen.answers.pop_front().unwrap_or((403, None));
            if let ((0, _), Some(clock)) = (&answer, &seen.clock) {
                clock.advance(60.0);
                return;
            }
            answer
        }
    };
    let body = body.unwrap_or_else(|| {
        if status == 200 {
            json!({"count": 0, "last": null})
        } else {
            json!({"error": "not a member"})
        }
    });
    let text = body.to_string();
    let mut stream = stream;
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{text}",
        text.len()
    );
}
