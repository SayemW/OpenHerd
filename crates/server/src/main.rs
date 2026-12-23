//! The OpenHerd server: `openherd`, configured by environment
//! variables (see [`openherd_server::config`]).

use anyhow::Context;
use openherd_core::wakeup::Wakeups;
use openherd_core::{Hub, db};
use openherd_server::config::Config;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Its own thread writes the log, so a host that's slow to take it never holds up an answer.
    let (log, _written) = tracing_appender::non_blocking(std::io::stdout());
    tracing_subscriber::fmt()
        .with_writer(log)
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        // Colours only on a terminal: hosts like Railway show logs as plain text.
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .init();
    let config = Config::from_env()?;
    let pool = db::connect(&config.database_url, config.max_connections)
        .await
        .context("connecting to Postgres")?;
    let wakeups = Wakeups::listen(pool.clone())
        .await
        .context("listening for new messages")?;
    let app = openherd_server::app(Hub::new(pool, wakeups), &config);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port))
        .await
        .with_context(|| format!("binding port {}", config.port))?;
    // Whether GITHUB_TOKEN is set, never the token: GitHub answers the site 5,000 times an hour
    // with one, 60 without.
    let github_token = config.github_token.is_some();
    tracing::info!(
        port = config.port,
        url = %config.public_url,
        github_token,
        build = %config.build,
        "OpenHerd is up"
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await?;
    Ok(())
}

/// Resolves on Ctrl-C or SIGTERM (what Railway sends on a redeploy).
async fn shutdown() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = term => {}
    }
    tracing::info!("shutting down");
}
