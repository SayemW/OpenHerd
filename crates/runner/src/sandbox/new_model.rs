//! A new model for a conversation `OpenCode` goes on with. `OpenCode` 1.19.6 takes `--model` in a
//! new conversation, and ignores it when it goes on with one: there it takes the model of the last
//! message. So a message carries the new model into the conversation, through `OpenCode`'s own
//! server, which asks the model nothing (`noReply`: <https://opencode.ai/docs/server>).

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::json;

use super::session::{Cfg, key, started};
use crate::web::{get_json, post_json};

/// How long the server gets to start, and to answer.
const WAIT: Duration = Duration::from_secs(20);

/// Gives the agent's conversation the model it was given since it last started, if any. The
/// folder keeps which one the conversation has, so each is given once: one picked in the app's own
/// terminal later stays. One that can't be given now is tried again at the next start.
pub(super) fn give(cfg: &Cfg) {
    if cfg.agent != "opencode" {
        return;
    }
    let folder = Path::new(&cfg.folder);
    let kept = folder.join(".openherd").join("model");
    let has = std::fs::read_to_string(&kept).unwrap_or_default();
    let Some(model) = cfg.model.model.as_deref().filter(|m| *m != has) else {
        return;
    };
    // A new conversation starts with it.
    if !started(folder).exists() || by_server(cfg, model).is_some() {
        let _ = std::fs::write(kept, model);
    }
}

/// Starts `OpenCode`'s server in the agent's folder, tells it the `model`, and stops it.
fn by_server(cfg: &Cfg, model: &str) -> Option<()> {
    let folder = Path::new(&cfg.folder);
    let mut server = Command::new("opencode")
        .args(["serve", "--hostname", "127.0.0.1", "--port", "0"])
        .current_dir(folder)
        .env("OPENHERD_TOKEN", key(folder))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (up, site) = channel();
    if let Some(out) = server.stdout.take() {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some((_, at)) = line.split_once("listening on ") {
                    let _ = up.send(at.trim().to_string());
                }
            }
        });
    }
    let site = site.recv_timeout(WAIT).ok();
    let told = site.and_then(|site| tell(&site, &cfg.folder, model));
    let _ = server.kill();
    let _ = server.wait();
    told
}

/// Tells the server at `site` that the conversation `--continue` goes on with, the last one in
/// `folder`, has `model` (`PROVIDER/MODEL`) from now on.
pub(super) fn tell(site: &str, folder: &str, model: &str) -> Option<()> {
    let (provider, name) = model.split_once('/')?;
    let all = format!("{site}/session?roots=true&directory={folder}");
    let all = get_json(&all, None, WAIT).ok()?;
    let updated = |s: &&serde_json::Value| s["time"]["updated"].as_u64();
    let last = all.as_array()?.iter().max_by_key(updated)?;
    let message = json!({
        "noReply": true,
        "model": {"providerID": provider, "modelID": name},
        "parts": [{"type": "text", "text": format!("[OpenHerd runner] Your model is now {model}.")}],
    });
    let to = format!("{site}/session/{}/message", last["id"].as_str()?);
    post_json(&to, &message, None, WAIT).ok().map(drop)
}
