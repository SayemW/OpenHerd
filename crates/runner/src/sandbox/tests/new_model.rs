//! A new model for a conversation `OpenCode` goes on with.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::model::Model;
use crate::paths::with_state;
use crate::sandbox::new_model::{give, tell};
use crate::sandbox::session::Cfg;

/// `OpenCode`'s server with `sessions` in it: its address, and each request's first line and body.
fn server(sessions: &Value) -> (String, Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let (tx, asked) = channel();
    let sessions = sessions.to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut text = String::new();
            let mut part = [0u8; 2048];
            // A POST's body may come on its own, after its head.
            while !text.contains("\r\n\r\n") || (text.starts_with("POST") && !text.ends_with('}')) {
                let read = stream.read(&mut part).unwrap();
                text.push_str(std::str::from_utf8(&part[..read]).unwrap());
            }
            let (head, body) = text.split_once("\r\n\r\n").unwrap();
            let line = head.lines().next().unwrap().to_string();
            let _ = tx.send((line, serde_json::from_str(body).unwrap_or_default()));
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sessions}",
                sessions.len()
            );
            stream.write_all(answer.as_bytes()).unwrap();
        }
    });
    (site, asked)
}

#[test]
fn the_last_conversation_hears_its_new_model_and_isnt_asked_to_answer() {
    let (site, asked) = server(&json!([
        {"id": "ses_old", "time": {"updated": 1}},
        {"id": "ses_last", "time": {"updated": 3}},
        {"id": "ses_mid", "time": {"updated": 2}},
    ]));
    let folder = "/home/agent/openherd/quick-otter-12";
    assert_eq!(tell(&site, folder, "openrouter/deepseek/v4"), Some(()));
    let (list, _) = asked.recv().unwrap();
    assert!(list.contains(&format!("directory={folder} ")), "{list}");
    let (to, message) = asked.recv().unwrap();
    assert!(to.starts_with("POST /session/ses_last/message "), "{to}");
    assert_eq!(message["noReply"], true);
    let model = json!({"providerID": "openrouter", "modelID": "deepseek/v4"});
    assert_eq!(message["model"], model);
}

#[test]
fn a_folder_with_no_conversation_takes_none() {
    let (site, _asked) = server(&json!([]));
    assert_eq!(tell(&site, "/x", "opencode/big-pickle"), None);
}

/// A first start has no conversation to change: it starts with its model, and the folder says so.
#[test]
fn a_new_conversation_starts_with_its_model() {
    with_state(|dir| {
        std::fs::create_dir_all(dir.join(".openherd")).unwrap();
        let mut cfg = Cfg {
            agent: "opencode".into(),
            folder: dir.to_string_lossy().into_owned(),
            ..Cfg::default()
        };
        let kept = dir.join(".openherd/model");
        give(&cfg);
        assert!(!kept.exists(), "its app's default");
        cfg.model = Model {
            model: Some("opencode/big-pickle".into()),
            effort: None,
        };
        give(&cfg);
        assert_eq!(
            std::fs::read_to_string(kept).unwrap(),
            "opencode/big-pickle"
        );
    });
}
