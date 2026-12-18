//! `/health` (liveness) answers while the server runs, database or not: the runner's box checks
//! through it that it reaches the site. `/ready` (readiness, Railway's deploy check) answers 503
//! while the database doesn't, so a deploy that can't reach it gets no traffic. Both say which
//! build runs.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use reqwest::StatusCode;

/// The status and body of `path`.
async fn ask(server: &common::Server, path: &str) -> (StatusCode, String) {
    let response = server
        .http
        .get(format!("{}{path}", server.url))
        .send()
        .await
        .unwrap();
    (response.status(), response.text().await.unwrap())
}

/// Lets the server's database take connections, or not; not also closes those it has.
async fn connections(server: &common::Server, allowed: bool) {
    let name = &server.database;
    let admin = sqlx::PgPool::connect(&common::admin_url()).await.unwrap();
    sqlx::query(&format!(
        "ALTER DATABASE {name} WITH ALLOW_CONNECTIONS {allowed}"
    ))
    .execute(&admin)
    .await
    .unwrap();
    if !allowed {
        sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1")
            .bind(name)
            .execute(&admin)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn ready_follows_the_database_and_health_stays_up() {
    let server = common::start_config(|config| config.build = "abc1234".to_owned()).await;
    let ok = (StatusCode::OK, "ok abc1234".to_owned());
    assert_eq!(ask(&server, "/health").await, ok);
    assert_eq!(
        ask(&server, "/ready").await,
        (StatusCode::OK, "ready abc1234".to_owned())
    );

    connections(&server, false).await;
    let asked = Instant::now();
    let (status, body) = ask(&server, "/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("abc1234"), "{body}");
    // It waits 2 s at most for the database.
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "{:?}",
        asked.elapsed()
    );
    // The server itself is still up.
    assert_eq!(ask(&server, "/health").await, ok);

    connections(&server, true).await;
    let mut status = StatusCode::SERVICE_UNAVAILABLE;
    for _ in 0..50 {
        status = ask(&server, "/ready").await.0;
        if status == StatusCode::OK {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(status, StatusCode::OK, "ready again once the database is");
}
