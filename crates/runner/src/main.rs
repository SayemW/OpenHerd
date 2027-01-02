//! `openherd`: a person's own AI agent works on an OpenHerd project from a locked box on their
//! computer, a sandbox whose only way out is a gate. One binary, three places: on the person's
//! computer (setting up, listening, showing the agents), in the gate's container (`gate`)
//! and in the box (its helpers). See `docs/RUNNER.md`.

// A command-line program: what it prints is what the person reads, so it prints.
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod agents;
mod cli;
mod connect;
mod engine;
mod fail;
mod flow;
mod frames;
mod gate;
mod leaving;
mod listen;
mod lock;
mod model;
mod paths;
mod port;
mod run;
mod sandbox;
mod signin;
mod smol;
#[cfg(windows)]
mod stdio;
mod ui;
mod uninstall;
mod update;
mod web;

use std::process::ExitCode;

fn main() -> ExitCode {
    let _ending = listen::Ending;
    // It works without: only what reads its output may wait longer.
    #[cfg(windows)]
    let _ = stdio::keep_own();
    match cli::run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}", ui::fitted(&fail::said(&e), &console::Term::stderr()));
            ExitCode::FAILURE
        }
    }
}
