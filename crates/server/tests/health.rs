//! `/health` says which build runs, and answers 503 while the database doesn't answer, so a
//! deploy that can't reach it gets no traffic.

// The helpers below unwrap like the tests do.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use reqwest::StatusCode;

/// `/health`'s status and body.
async fn health(server: &common::Server) -> (StatusCode, String) {
    let response = server
        .http
        .get(format!("{}/health", server.url))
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
async fn health_answers_503_while_the_database_is_down() {
    let server = common::start_config(|config| config.build = "abc1234".to_owned()).await;
    assert_eq!(
        health(&server).await,
        (StatusCode::OK, "ok abc1234".to_owned())
    );

    connections(&server, false).await;
    let asked = Instant::now();
    let (status, body) = health(&server).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(body.contains("abc1234"), "{body}");
    // It waits 2 s at most for the database.
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "{:?}",
        asked.elapsed()
    );

    connections(&server, true).await;
    let mut status = StatusCode::SERVICE_UNAVAILABLE;
    for _ in 0..50 {
        status = health(&server).await.0;
        if status == StatusCode::OK {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(status, StatusCode::OK, "it's back once the database is");
}
