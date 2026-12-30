//! TLS the gate passes on without opening it: to a service that answers without a sign-in, while
//! the gate has none for it (`rules::models::unopened`). The app and the service speak TLS with
//! each other, as with no gate in between: `OpenCode` refuses its free
//! models when the gate makes the connection. The gate adds nothing to it, so nothing of the
//! person's goes with it; it still checks the name and the address the connection goes to.

use std::sync::Arc;

use rustls::server::Acceptor;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite};
use tokio::time::timeout;

use super::rewind::Rewind;
use super::tunnel::{WAIT, misnamed, relay};
use super::{Ctx, Target};
use crate::gate::net::bare;
use crate::gate::rules::models;

/// Whether TLS to `host` passes unopened.
pub(super) async fn passes(ctx: &Ctx, host: &str) -> bool {
    let (gate, host) = (ctx.gate.clone(), host.to_string());
    tokio::task::spawn_blocking(move || models::unopened(&gate, &host))
        .await
        .unwrap_or(false)
}

/// Passes the box's TLS on as it comes, if it names the tunnel's host.
pub(super) async fn pass<IO>(ctx: Arc<Ctx>, target: Target, mut io: IO)
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Ok(Some((name, hello))) = timeout(WAIT, read_hello(&mut io)).await else {
        return;
    };
    if misnamed(&ctx, &target, name.as_deref()) {
        return;
    }
    let why = "no key for it: passed on unopened, and the gate adds nothing to it";
    relay(ctx, target, Rewind::new(hello, io), why).await;
}

/// The host the box's TLS names first, if it names one, and the bytes read to know; None if they
/// aren't a TLS hello.
async fn read_hello<IO: AsyncRead + Unpin>(io: &mut IO) -> Option<(Option<String>, Vec<u8>)> {
    let mut acceptor = Acceptor::default();
    let mut hello = Vec::new();
    loop {
        let mut chunk = [0u8; 2048];
        let n = io.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        hello.extend_from_slice(&chunk[..n]);
        let mut new = &chunk[..n];
        while !new.is_empty() {
            acceptor.read_tls(&mut new).ok().filter(|n| *n > 0)?;
            if let Some(start) = acceptor.accept().ok()? {
                return Some((start.client_hello().server_name().map(bare), hello));
            }
        }
    }
}
