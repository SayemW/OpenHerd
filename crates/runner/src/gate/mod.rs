//! The gate: the box's only way out to the internet. An HTTPS proxy that reads every request
//! (the box trusts its certificate), with three rules on what stays out: the person's keys
//! (added on the way out, over HTTPS only, where they're for), their GitHub beyond the projects'
//! repositories and their forks, and this computer and its network.
//!
//! It runs in its own container (`openherd gate`), with `/gate` holding its rules
//! (`policy.json`), its certificate (`ca/`), its log (`log/requests.jsonl`) and the agents'
//! OpenHerd keys (`keys/`), and `/secrets` the person's sign-ins.
//!
//! Ported from `runner/gate/gate.py` (a mitmproxy addon, Python). The decisions are plain
//! functions (`rules`); the proxy (`proxy`) reads the box's requests, asks them, and carries out
//! what they say.

mod ca;
mod codex;
mod connections;
mod fetch;
mod json;
mod keys;
mod net;
mod policy;
mod proxy;
mod rules;
mod state;
mod tls;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::net::TcpListener;
use tokio::runtime::Handle;

use crate::fail::stop;
use ca::Ca;
use net::{Net, System};
use proxy::Ctx;
use state::{Gate, Outside};
use tls::Tls;

pub(crate) use rules::person::form;

/// Whose sign-in the gate adds on `host` itself, if it adds one: GitHub's, or a model service's.
pub(crate) fn keyed(host: &str) -> Option<&'static str> {
    if rules::models::service(host).is_some() {
        return rules::models::service(host);
    }
    rules::key_host(host).then_some("GitHub")
}

/// Whether `host` is this computer or its network, which the box never reaches. Blocks: a
/// lookup.
pub(crate) fn local(host: &str) -> bool {
    if cfg!(test) {
        // Tests look nothing up: a name is local by its shape, an address by its block.
        let ip = net::bare(host).parse::<std::net::IpAddr>();
        return net::local_name(host) || ip.is_ok_and(|ip| !net::public(ip));
    }
    Net::new(Box::new(System)).local(host)
}

/// Where the gate listens and what it reads.
#[derive(Debug, clap::Args)]
pub(crate) struct GateArgs {
    /// The address it listens on.
    #[arg(long, default_value = "0.0.0.0:8080")]
    pub(crate) listen: String,
    /// Its folder: `policy.json`, `ca/`, `log/`, `keys/`.
    #[arg(long, default_value = "/gate")]
    pub(crate) dir: PathBuf,
    /// The person's sign-ins, read only.
    #[arg(long, default_value = "/secrets")]
    pub(crate) secrets: PathBuf,
}

/// Runs the gate until it's stopped.
pub(crate) fn run(args: &GateArgs) -> anyhow::Result<()> {
    if rules::patterns::patterns().is_none() {
        return Err(stop!(
            "The gate's rules didn't compile, so it won't start: this build of openherd is broken. Update it."
        ));
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let ctx = setup(
            &args.dir,
            &args.secrets,
            &Tls::web_roots(),
            Net::new(Box::new(System)),
        )?;
        let listener = TcpListener::bind(&args.listen).await.map_err(|e| {
            stop!(
                "The gate can't listen on {}: {e}. Is another gate running?",
                args.listen
            )
        })?;
        tokio::select! {
            () = proxy::serve(Arc::new(ctx), listener) => {}
            () = stopped() => {}
        }
        Ok(())
    })
}

/// The gate in `dir`, its CA made if it has none, trusting `roots` for services. Call inside the
/// runtime: the gate's own requests run on it.
fn setup(
    dir: &Path,
    secrets: &Path,
    roots: &Arc<rustls::RootCertStore>,
    net: Net,
) -> anyhow::Result<Ctx> {
    let tls = Arc::new(Tls::new(roots)?);
    let net = Arc::new(net);
    let outside: Box<dyn Outside> = Box::new(fetch::Fetch::new(
        net.clone(),
        tls.clone(),
        Handle::current(),
    ));
    std::fs::create_dir_all(dir.join("keys"))
        .map_err(|e| stop!("The gate can't keep keys in {}: {e}", dir.display()))?;
    let gate = Gate::new(dir, secrets, net, outside)
        .map_err(|e| stop!("The gate can't write its log in {}: {e}", dir.display()))?;
    let ca = Ca::load_or_make(&dir.join("ca")).map_err(|e| {
        stop!(
            "The gate can't make its certificate in {}: {e}",
            dir.display()
        )
    })?;
    Ok(Ctx {
        gate: Arc::new(gate),
        ca,
        tls,
    })
}

/// When the gate is told to stop: Ctrl-C, or (in its container) `docker stop`.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
