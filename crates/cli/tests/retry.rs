//! 命令の中の送り直しの試験: 本物の server の前に、書く要求の 1 度目だけ 503 を返す層を置き、
//! deploy と incident open が、送り直しても 1 件で通るかを見る（review-8 の提案 1）。
#![allow(clippy::disallowed_methods)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use clap::Parser;
use four_keys::db::Db;
use four_keys_cli::{Cli, client, run};
use time::{OffsetDateTime, UtcOffset};

static FAILED: AtomicUsize = AtomicUsize::new(0);

/// 書く要求（PUT・POST）ごとに、1 度目は 503 `Unavailable` を返し、2 度目から通す（数は要求の道ごとでなく、通しの数）。
async fn flaky(request: Request, next: Next) -> Response {
    let writes = matches!(*request.method(), Method::PUT | Method::POST)
        && !request.uri().path().starts_with("/api/repos");
    if writes && FAILED.fetch_add(1, Ordering::SeqCst).is_multiple_of(2) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [
                ("content-type", "application/json"),
                ("x-amzn-errortype", "Unavailable"),
            ],
            r#"{"message":"混んでいる"}"#,
        )
            .into_response();
    }
    next.run(request).await
}

#[tokio::test(flavor = "multi_thread")]
async fn 一度_503_でも送り直して_1_件で通る() {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "four-keys-retry-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open(&dir.join("four-keys.db")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = four_keys::app(Arc::new(db)).layer(middleware::from_fn(flaky));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let now = OffsetDateTime::parse(
        "2026-12-01T00:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let four_keys = |args: Vec<&str>| {
        let mut argv = vec!["four-keys", "--url", url.as_str()];
        argv.extend(args);
        let cli = Cli::try_parse_from(argv).unwrap();
        run(cli, now, UtcOffset::UTC)
    };
    four_keys(vec![
        "repo",
        "add",
        "uraitakahito/roster",
        "--deploy",
        "merge",
    ])
    .await
    .unwrap();

    let out = four_keys(vec![
        "deploy",
        "roster",
        "v1.0.0",
        "--at",
        "2026-12-01T00:00:00Z",
    ])
    .await
    .unwrap();
    assert!(out.starts_with("記した"), "{out}");
    let out = four_keys(vec!["incident", "open", "roster", "落ちる"])
        .await
        .unwrap();
    assert!(out.contains("開いた: 障害 1"), "{out}");
    assert!(
        FAILED.load(Ordering::SeqCst) >= 4,
        "503 を返してから送り直した"
    );

    let c = client(&url);
    let deployments = c.list_deployments().send().await.unwrap();
    assert_eq!(deployments.deployments().len(), 1);
    let incidents = c.list_incidents().send().await.unwrap();
    assert_eq!(incidents.incidents().len(), 1, "送り直しても障害は 1 件");
    let _ = std::fs::remove_dir_all(&dir);
}
