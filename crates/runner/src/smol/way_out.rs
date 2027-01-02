//! The box's way out, in the box: where its programs expect the gate, on the box's own
//! `127.0.0.1:8080`, each connection goes to the gate's socket. It's the box's main program: it
//! runs as long as the box does.

/// Carries connections to the gate, for as long as the box runs.
#[cfg(unix)]
pub(crate) fn way_out() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 8080)).await?;
        loop {
            let Ok((mut from, _)) = listener.accept().await else {
                // Out of files, say: some are free again soon.
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            };
            let _ = from.set_nodelay(true);
            tokio::spawn(async move {
                if let Ok(mut gate) = tokio::net::UnixStream::connect(super::boxes::IN_BOX).await {
                    let _ = tokio::io::copy_bidirectional(&mut from, &mut gate).await;
                }
            });
        }
    })
}

/// The box is Linux.
#[cfg(not(unix))]
pub(crate) fn way_out() -> anyhow::Result<()> {
    Err(crate::fail::stop!("It runs in the box, which is Linux."))
}
