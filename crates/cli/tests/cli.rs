//! CLI の試験: 本物の server（crates/server の Router）を空いた口で起こし、CLI の `run` を通して記して読む。
// 試験の道具は、一時の folder を消すのに同期の std::fs を使う（clippy.toml の断りを外す）。
#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use clap::Parser;
use four_keys::db::Db;
use four_keys_cli::{Cli, run};
use time::{OffsetDateTime, UtcOffset};

/// 起こした server と、一時の DB の folder。落とすと folder ごと消す。
struct Server {
    url: String,
    dir: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn server() -> Server {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "four-keys-cli-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("一時の folder を作る");
    let db = Db::open(&dir.join("four-keys.db"))
        .await
        .expect("DB を開く");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("口を取る");
    let url = format!("http://{}", listener.local_addr().expect("口を読む"));
    tokio::spawn(async move {
        axum::serve(listener, four_keys::app(Arc::new(db)))
            .await
            .expect("server が動く");
    });
    Server { url, dir }
}

/// 時差 +09:00・「今」を固めて命令を流す。
async fn four_keys(server: &Server, args: &[&str]) -> Result<String, String> {
    let mut argv = vec!["four-keys", "--url", &server.url];
    argv.extend_from_slice(args);
    let cli = Cli::try_parse_from(argv).map_err(|e| e.to_string())?;
    let now = OffsetDateTime::parse(
        "2026-12-04T13:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let jst = UtcOffset::from_hms(9, 0, 0).unwrap();
    run(cli, now, jst).await.map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn repo_を足し_デプロイと障害を記して読む() {
    let s = server().await;
    let out = four_keys(
        &s,
        &[
            "repo",
            "add",
            "uraitakahito/pagetray",
            "--deploy",
            "container",
            "--image",
            "ghcr.io/uraitakahito/pagetray",
        ],
    )
    .await
    .unwrap();
    assert!(
        out.contains("足した: uraitakahito/pagetray  container"),
        "{out}"
    );
    four_keys(
        &s,
        &[
            "repo",
            "add",
            "uraitakahito/castlist",
            "--deploy",
            "container",
            "--image",
            "ghcr.io/uraitakahito/castlist",
        ],
    )
    .await
    .unwrap();

    // 名の最後の部分で書け、--at は手元の時差（+09:00）で読む。同じ命令の打ち直しは 1 件。
    let out = four_keys(
        &s,
        &["deploy", "pagetray", "v3.0.0", "--at", "2026-12-04 19:00"],
    )
    .await
    .unwrap();
    assert!(
        out.contains(
            "記した: uraitakahito/pagetray v3.0.0（2026-12-04 19:00:00 +09:00 に動き始めた）"
        ),
        "{out}"
    );
    let again = four_keys(
        &s,
        &["deploy", "pagetray", "v3.0.0", "--at", "2026-12-04 19:00"],
    )
    .await
    .unwrap();
    assert!(again.starts_with("もう記してある"), "{again}");
    four_keys(
        &s,
        &[
            "deploy",
            "pagetray",
            "v3.0.1",
            "--at",
            "2026-12-04T12:00:00Z",
        ],
    )
    .await
    .unwrap();

    let out = four_keys(
        &s,
        &[
            "incident",
            "open",
            "pagetray",
            "置き場が 503 を返す",
            "--at",
            "2026-12-04 20:00",
        ],
    )
    .await
    .unwrap();
    assert!(
        out.contains(
            "開いた: 障害 1（uraitakahito/pagetray・壊した版の見立て uraitakahito/pagetray v3.0.0"
        ),
        "{out}"
    );
    assert!(
        out.contains("four-keys incident close 1 --version"),
        "{out}"
    );

    let out = four_keys(&s, &["incident", "list", "--open"])
        .await
        .unwrap();
    assert!(out.contains("開いている"), "{out}");

    let out = four_keys(&s, &["incident", "close", "1", "--version", "v3.0.1"])
        .await
        .unwrap();
    assert!(
        out.contains(
            "閉じた: 障害 1（終わり = v3.0.1 が動き始めた時・2026-12-04 21:00:00 +09:00）"
        ),
        "{out}"
    );
    let out = four_keys(&s, &["incident", "list", "--open"])
        .await
        .unwrap();
    assert_eq!(out, "障害は無い\n");

    let json = four_keys(&s, &["incident", "list", "--json"])
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v[0]["fixedVersion"], "v3.0.1");
    assert_eq!(v[0]["endedAt"], "2026-12-04T12:00:00Z");
}

#[tokio::test(flavor = "multi_thread")]
async fn 誤りは_server_の訳を見せる() {
    let s = server().await;
    four_keys(
        &s,
        &[
            "repo",
            "add",
            "uraitakahito/callboard",
            "--deploy",
            "container",
            "--image",
            "ghcr.io/uraitakahito/callboard",
        ],
    )
    .await
    .unwrap();
    four_keys(&s, &["repo", "add", "other/callboard", "--deploy", "merge"])
        .await
        .unwrap();
    let e = four_keys(&s, &["deploy", "callboard", "v1.0.0"])
        .await
        .unwrap_err();
    assert!(e.contains("1 つに決まらない"), "{e}");
    let e = four_keys(&s, &["deploy", "nothing", "v1.0.0"])
        .await
        .unwrap_err();
    assert!(e.contains("repo nothing は無い"), "{e}");
    let e = four_keys(&s, &["incident", "close", "9"])
        .await
        .unwrap_err();
    assert!(e.contains("障害 9 は無い（NotFound）"), "{e}");
    let e = four_keys(&s, &["deploy", "uraitakahito/callboard"])
        .await
        .unwrap_err();
    assert!(e.contains("版か --digest"), "{e}");
    let e = four_keys(
        &s,
        &[
            "deploy",
            "uraitakahito/callboard",
            "v1.0.0",
            "--at",
            "きのう",
        ],
    )
    .await
    .unwrap_err();
    assert!(e.contains("時刻を読めない"), "{e}");
    let e = four_keys(&s, &["repo", "add", "callboard", "--deploy", "merge"])
        .await
        .unwrap_err();
    assert!(e.contains("owner/name"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn 繋がらない時は_url_を見るよう言う() {
    let cli =
        Cli::try_parse_from(["four-keys", "--url", "http://127.0.0.1:9", "repo", "list"]).unwrap();
    let e = run(cli, OffsetDateTime::now_utc(), UtcOffset::UTC)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("server に繋がらない"), "{e}");
}
