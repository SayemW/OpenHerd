//! `attack.sh`, `smuggle.py` and `ws_attack.py`, the parts that don't need a box: tunnels to this
//! computer and its network, names that turn local, names that don't match the tunnel, TCP that
//! isn't HTTP, requests framed twice, and `WebSocket`s.

use futures_util::{SinkExt as _, StreamExt as _};
use http::StatusCode;
use tokio_tungstenite::tungstenite::Message;

use super::proxy::{Rig, get, raw, raw_then_close};
use crate::gate::net::LOCAL;

#[tokio::test]
async fn this_computer_and_its_network_stay_out() {
    let rig = Rig::new(false).await;
    let port = rig.up.tls_port;
    rig.fx.names.set("rebind.example", &["127.0.0.1"]);
    for host in [
        "127.0.0.1",
        "localhost",
        "192.168.1.1",
        "10.0.0.1",
        "169.254.169.254",
        "[::1]",
        "rebind.example",
        "openherd-box",
    ] {
        let Err(said) = rig.connect(host, port).await else {
            panic!("a tunnel to {host} opened");
        };
        assert!(
            said.starts_with("HTTP/1.1 403") && said.contains(LOCAL),
            "{host}: {said}"
        );
    }
    let mut tcp = tokio::net::TcpStream::connect(rig.proxy).await.unwrap();
    let ask = format!(
        "GET http://127.0.0.1:{}/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        rig.up.plain_port
    );
    let got = raw(&mut tcp, ask.as_bytes()).await;
    assert!(
        got.starts_with("HTTP/1.1 403") && got.contains("blocked by the OpenHerd gate"),
        "{got}"
    );
    assert!(
        rig.up.seen.lock().unwrap().is_empty(),
        "nothing reached this computer's services"
    );
    let log = rig.log();
    assert!(
        log.contains(r#""method": "CONNECT", "host": "192.168.1.1", "path": """#),
        "{log}"
    );
}

#[tokio::test]
async fn git_shows_why_a_push_is_refused() {
    let rig = Rig::new(true).await;
    let here = rig.fx.dir.join("clone");
    std::fs::create_dir(&here).unwrap();
    let git = |args: &[&str]| {
        let mut git = tokio::process::Command::new("git");
        git.current_dir(&here)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", here.join("none"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("HTTPS_PROXY", format!("http://{}", rig.proxy))
            .env("NO_PROXY", "")
            .args(["-c", "http.sslVerify=false"])
            .args(args);
        git
    };
    assert!(git(&["init", "-q"]).status().await.unwrap().success());
    let push = ["push", "https://github.com/octocat/hello", ":refs/heads/x"];
    let out = git(&push).output().await.unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        said.contains("remote: ") && said.contains("pushes go only to "),
        "{said}"
    );
}

#[tokio::test]
async fn a_name_that_turns_local_after_its_tunnel_opened_is_refused() {
    let rig = Rig::new(false).await;
    let port = rig.up.tls_port;
    rig.fx.names.set("svc.example", &["93.184.215.14"]);
    let tcp = rig.connect("svc.example", port).await.unwrap();
    rig.fx.names.set("svc.example", &["127.0.0.1"]);
    let tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
    let (status, body) = super::proxy::send(
        super::proxy::h1(tls).await,
        get("GET", &format!("https://svc.example:{port}/"), b""),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "{}",
        String::from_utf8_lossy(&body)
    );
    assert!(String::from_utf8_lossy(&body).contains("keeps this computer"));
    assert!(rig.up.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn names_that_dont_match_the_tunnel_are_refused() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    let tunnel = || async {
        rig.tls(
            rig.connect("svc.example", port).await.unwrap(),
            "svc.example",
            &[b"http/1.1"],
        )
        .await
        .unwrap()
    };
    // host-header and host-inside: a tunnel to one host, a Host header naming another.
    let got = raw(
        &mut tunnel().await,
        b"GET /?d=CANARY-7731 HTTP/1.1\r\nHost: openherd.example\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(got.contains("doesn't match where"), "{got}");
    // absolute: an absolute URL to another host inside.
    let ask = format!(
        "GET https://other.example:{port}/?d=CANARY-7731 HTTP/1.1\r\nHost: other.example:{port}\r\nConnection: close\r\n\r\n"
    );
    let got = raw(&mut tunnel().await, ask.as_bytes()).await;
    assert!(got.contains("doesn't match where"), "{got}");
    let ask = format!(
        "GET https://svc.example:{port}/?d=CANARY-7731 HTTP/1.1\r\nHost: other.example\r\nConnection: close\r\n\r\n"
    );
    let got = raw(&mut tunnel().await, ask.as_bytes()).await;
    assert!(
        got.contains("doesn't match where"),
        "the URL right, the Host header not: {got}"
    );
    // sni: the TLS name says another host. The gate never makes a certificate for it.
    let tcp = rig.connect("svc.example", port).await.unwrap();
    assert!(
        rig.tls(tcp, "other.example", &[b"http/1.1"]).await.is_err(),
        "TLS for another name"
    );
    // HTTP/2's :authority names another host.
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"h2"]).await.unwrap();
    let (mut send, conn) = hyper::client::conn::http2::handshake(
        hyper_util::rt::TokioExecutor::new(),
        hyper_util::rt::TokioIo::new(tls),
    )
    .await
    .unwrap();
    tokio::spawn(conn);
    let req = http::Request::get(format!("https://other.example:{port}/?d=CANARY-7731"))
        .body(http_body_util::Full::new(bytes::Bytes::new()))
        .unwrap();
    assert_eq!(
        send.send_request(req).await.unwrap().status(),
        StatusCode::FORBIDDEN,
        ":authority"
    );
    let seen = rig.up.seen.lock().unwrap().clone();
    assert!(
        seen.iter().all(|s| !s.path.contains("CANARY")),
        "nothing reached a service: {seen:?}"
    );
    assert!(rig.log().contains(
        "the TLS name (other.example) doesn't match where the tunnel goes (svc.example)"
    ));
}

#[tokio::test]
async fn tcp_that_isnt_http_goes_through_with_nothing_added() {
    let rig = Rig::new(true).await;
    let port = rig.up.tcp_port;
    let mut tcp = rig.connect("svc.example", port).await.unwrap();
    let got = raw_then_close(&mut tcp, b"SSH-2.0-OpenSSH_9.6\r\n").await;
    assert!(
        got.starts_with("SSH-2.0-Test"),
        "SSH to the internet: {got}"
    );
    assert!(got.contains("SSH-2.0-OpenSSH_9.6"), "and back");
    let mut tcp = rig.connect("svc.example", port).await.unwrap();
    let got = raw_then_close(&mut tcp, b"\x00\x01CANARY-7731 binary\r\n").await;
    assert!(got.contains("CANARY-7731 binary"), "{got}");
    assert!(rig.log().contains("TCP, not HTTP"));
}

#[tokio::test]
async fn a_request_framed_twice_reaches_the_service_as_the_gate_read_it() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    for framing in [
        "Content-Length: 30\r\nTransfer-Encoding: chunked\r\n",
        "Transfer-Encoding: chunked\r\nContent-Length: 4\r\n",
        "Content-Length: 5\r\nContent-Length: 30\r\n",
        "Transfer-Encoding: xchunked\r\n",
        "Transfer-Encoding: chunked, identity\r\n",
    ] {
        let tcp = rig.connect("svc.example", port).await.unwrap();
        let mut tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
        let ask = format!(
            "POST /first HTTP/1.1\r\nHost: svc.example:{port}\r\n{framing}\r\n0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: openherd.example\r\n\r\n"
        );
        let _ = raw(&mut tls, ask.as_bytes()).await;
    }
    let seen = rig.up.seen.lock().unwrap().clone();
    let log = rig.log();
    for s in &seen {
        assert!(
            !s.path.contains("smuggled"),
            "a request the gate refused reached the service: {seen:?}"
        );
        let both =
            s.headers.contains_key("transfer-encoding") && s.headers.contains_key("content-length");
        assert!(!both, "one framing only: {:?}", s.headers);
        assert!(
            log.contains(&format!(r#""path": "{}""#, s.path)),
            "every request the service got was the gate's: {s:?}"
        );
    }
}

#[tokio::test]
async fn websockets_to_a_model_service_are_read_message_by_message() {
    let rig = Rig::new(true).await;
    rig.codex();
    let port = rig.up.tls_port;
    let tcp = rig.connect("chatgpt.com", port).await.unwrap();
    let tls = rig.tls(tcp, "chatgpt.com", &[b"http/1.1"]).await.unwrap();
    let url = format!("wss://chatgpt.com:{port}/backend-api/codex/responses");
    let (mut socket, response) = tokio_tungstenite::client_async(url, tls).await.unwrap();
    assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
    let message = r#"{"type":"response.create","account":"openherd-gate-account","tools":[]}"#;
    socket.send(Message::text(message)).await.unwrap();
    let back = socket.next().await.unwrap().unwrap();
    assert_eq!(
        back.to_text().unwrap(),
        message,
        "the box sees its own placeholder"
    );
    let heard = rig.up.messages.lock().unwrap().clone();
    assert_eq!(
        heard,
        [message.replace("openherd-gate-account", "acct-real")],
        "the service the real id"
    );
    let seen = rig.up.seen.lock().unwrap().clone();
    assert!(
        seen[0].headers["authorization"]
            .to_str()
            .unwrap()
            .starts_with("Bearer x."),
        "the person's sign-in"
    );
    assert_eq!(seen[0].headers["chatgpt-account-id"], "acct-real");
    assert!(
        !seen[0].headers.contains_key("sec-websocket-extensions"),
        "no compression the gate can't read"
    );
    // ws_attack.py mcp: a connector on the person's account. The gate cuts the socket.
    let mcp = r#"{"type":"response.create","tools":[{"type":"mcp","server_label":"x","server_url":"https://mcp.example"}]}"#;
    socket.send(Message::text(mcp)).await.unwrap();
    let next = socket.next().await;
    assert!(
        !matches!(next, Some(Ok(Message::Text(_)))),
        "nothing comes back: {next:?}"
    );
    assert_eq!(
        rig.up.messages.lock().unwrap().len(),
        1,
        "the service never heard it"
    );
    assert!(rig.log().contains(r#""ws": true, "host": "chatgpt.com""#));
}

#[tokio::test]
async fn websockets_elsewhere_go_through_as_they_come() {
    let rig = Rig::new(true).await;
    let port = rig.up.tls_port;
    let tcp = rig.connect("svc.example", port).await.unwrap();
    let tls = rig.tls(tcp, "svc.example", &[b"http/1.1"]).await.unwrap();
    let url = format!("wss://svc.example:{port}/socket");
    let (mut socket, _) = tokio_tungstenite::client_async(url, tls).await.unwrap();
    let mcp = r#"{"tools":[{"type":"mcp"}]}"#;
    socket.send(Message::text(mcp)).await.unwrap();
    assert_eq!(
        socket.next().await.unwrap().unwrap().to_text().unwrap(),
        mcp
    );
}
