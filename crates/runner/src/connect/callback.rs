//! Where the person's browser comes back after an OAuth sign-in: a port on this computer's
//! loopback address (RFC 8252), open only while `openherd connect` waits for it.

use std::io::{ErrorKind, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use crate::gate::form;

/// How long the person has to sign in.
pub(super) const PATIENCE: Duration = Duration::from_secs(600);

/// What the browser brought back: the code, or the service's error.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Back {
    /// The sign-in's code, and the state it came with.
    Code(String, String),
    /// The service said no: its error, and its description.
    Error(String),
}

/// A port on the loopback address, waiting for the browser.
pub(super) struct Callback {
    listener: TcpListener,
}

impl Callback {
    /// Opens a free port on 127.0.0.1.
    pub(super) fn open() -> anyhow::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        Ok(Self { listener })
    }

    /// Where the service sends the browser back to.
    pub(super) fn redirect(&self) -> String {
        let port = self.listener.local_addr().map_or(0, |a| a.port());
        format!("http://127.0.0.1:{port}/callback")
    }

    /// Waits for the browser to come back, `patience` at most: what it brought, or None.
    pub(super) fn wait(&self, name: &str, patience: Duration) -> Option<Back> {
        let deadline = Instant::now() + patience;
        while Instant::now() < deadline {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(back) = answer(stream, name) {
                        return Some(back);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// Reads one request from the browser and answers it; what it brought, if it's the callback.
fn answer(mut stream: TcpStream, name: &str) -> Option<Back> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let target = head.lines().next()?.split(' ').nth(1)?.to_string();
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    if path != "/callback" {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    let back = read_back(query);
    let words = match &back {
        Back::Code(..) => format!("{name} is connected. This tab can be closed."),
        Back::Error(why) => format!("{name} didn't connect: {why}"),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>OpenHerd</title>\
         <p style=\"font:16px system-ui;margin:3em\">{}</p>",
        escape(&words)
    );
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{page}",
            page.len()
        )
        .as_bytes(),
    );
    Some(back)
}

/// What the callback's query says.
pub(super) fn read_back(query: &str) -> Back {
    let fields = form(query.as_bytes());
    let get = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    if let Some(error) = get("error") {
        let said = get("error_description").map_or(error.clone(), |d| format!("{error}: {d}"));
        return Back::Error(said);
    }
    match get("code") {
        Some(code) => Back::Code(code, get("state").unwrap_or_default()),
        None => Back::Error("the service sent no code".into()),
    }
}

/// Text for a page, with nothing in it read as markup.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_comes_back_with_a_code_or_an_error() {
        let callback = Callback::open().unwrap();
        let redirect = callback.redirect();
        assert!(redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"));
        let port = callback.listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || {
            let get = |path: &str| {
                let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
                let mut page = String::new();
                let _ = s.read_to_string(&mut page);
                page
            };
            let missing = get("/favicon.ico");
            let page = get("/callback?code=abc%2B1&state=s1&iss=x");
            (missing, page)
        });
        let back = callback.wait("<linear>", Duration::from_secs(20));
        assert_eq!(back, Some(Back::Code("abc+1".into(), "s1".into())));
        let (missing, page) = browser.join().unwrap();
        assert!(missing.starts_with("HTTP/1.1 404"));
        assert!(page.contains("&lt;linear&gt; is connected") && !page.contains("<linear>"));
        assert_eq!(
            read_back("error=access_denied&error_description=No+thanks"),
            Back::Error("access_denied: No thanks".into())
        );
        assert_eq!(
            read_back(""),
            Back::Error("the service sent no code".into())
        );
    }

    #[test]
    fn nobody_coming_back_ends_the_wait() {
        let callback = Callback::open().unwrap();
        assert_eq!(callback.wait("x", Duration::from_millis(300)), None);
    }
}
