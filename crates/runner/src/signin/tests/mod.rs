//! Tests of the sign-ins. Nothing real runs (`run::with_fake`), nothing is sent (`net::with_net`),
//! and nothing is read or written outside the test's own state folder (`paths::with_state`): the
//! person's home, for their CLIs' sign-ins, is a folder in it too.

mod claude;
mod codex;
mod github;
mod helpers;
mod keys;
mod login;

use std::path::Path;

use serde_json::Value;

use super::net::{FakeNet, Reply, with_net};
use super::{OPENED, PAUSES, SAID};
use crate::run::{Fake, Out, with_fake};
use crate::web::WebError;

/// Runs `f` with a fresh state folder, `programs` standing in for every program and `services`
/// for every service.
fn offline<T>(programs: Fake, services: FakeNet, f: impl FnOnce(&Path) -> T) -> T {
    SAID.with(|s| s.borrow_mut().clear());
    OPENED.with(|s| s.borrow_mut().clear());
    PAUSES.with(|s| s.borrow_mut().clear());
    crate::paths::with_state(|dir| with_fake(programs, || with_net(services, || f(dir))))
}

/// No program can start.
fn no_programs() -> Fake {
    Box::new(|_, _| Out {
        code: -1,
        stdout: String::new(),
        stderr: "no programs in tests".into(),
    })
}

/// No service can be reached.
fn no_services() -> FakeNet {
    Box::new(|_| Err(WebError::Net("no network in tests".into())))
}

/// A service's good answer, in JSON.
fn answer(v: &Value) -> Reply {
    Reply {
        headers: Vec::new(),
        body: v.to_string(),
    }
}

/// What the sign-ins told the person, on this thread.
fn said() -> Vec<String> {
    SAID.with(|s| s.borrow().clone())
}

/// What the sign-ins opened in a browser, on this thread.
fn opened() -> Vec<String> {
    OPENED.with(|s| s.borrow().clone())
}

/// How long the sign-ins waited, on this thread.
fn pauses() -> Vec<u64> {
    PAUSES.with(|s| s.borrow().clone())
}

/// Writes `text` to `rel` under `dir`, making its folders.
fn put(dir: &Path, rel: &str, text: &str) {
    let file = dir.join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// The folder a fake `docker run` was given as the container's `~/out`.
fn out_dir(args: &[&str]) -> Option<std::path::PathBuf> {
    let at = args.iter().position(|a| *a == "-v")?;
    let mount = args.get(at + 1)?;
    Some(mount.strip_suffix(":/home/agent/out")?.into())
}

/// The fields a request sent as a form, as (name, value).
fn form(ask: &super::net::Ask<'_>) -> Vec<(String, String)> {
    match ask.body {
        super::net::Body::Form(fields) => fields
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        _ => Vec::new(),
    }
}
