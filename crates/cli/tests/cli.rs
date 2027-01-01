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
        &["deploy", "pagetray", "v3.0.0", "--at", "2026-12-01 19:00"],
    )
    .await
    .unwrap();
    assert!(
        out.contains(
            "記した: uraitakahito/pagetray v3.0.0（2026-12-01 19:00:00 +09:00 に動き始めた）"
        ),
        "{out}"
    );
    let again = four_keys(
        &s,
        &["deploy", "pagetray", "v3.0.0", "--at", "2026-12-01 19:00"],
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
            "2026-12-01T12:00:00Z",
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
            "2026-12-01 20:00",
        ],
    )
    .await
    .unwrap();
    assert!(
        out.contains(
            "開いた: 障害 1（uraitakahito/pagetray・壊したバージョンの見立て uraitakahito/pagetray v3.0.0"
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
            "閉じた: 障害 1（終わり = v3.0.1 が動き始めた時・2026-12-01 21:00:00 +09:00）"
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
    assert_eq!(v[0]["endedAt"], "2026-12-01T12:00:00Z");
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
    assert!(e.contains("バージョンか --digest"), "{e}");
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

/// 「今」を替えて命令を流す（打ち直しを、別の時に打った物として試す）。
async fn four_keys_at(server: &Server, now: &str, args: &[&str]) -> Result<String, String> {
    let mut argv = vec!["four-keys", "--url", &server.url];
    argv.extend_from_slice(args);
    let cli = Cli::try_parse_from(argv).map_err(|e| e.to_string())?;
    let now = OffsetDateTime::parse(now, &time::format_description::well_known::Rfc3339).unwrap();
    run(cli, now, UtcOffset::from_hms(9, 0, 0).unwrap())
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn 打ち直しが_1_件になる条件() {
    let s = server().await;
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

    // deploy: 同じ --at なら 1 件。--at を書かずに別の時に打てば別の 1 件（docs のとおり）。
    let first = four_keys_at(
        &s,
        "2026-12-04T13:00:00Z",
        &["deploy", "castlist", "v2.2.2", "--at", "2026-12-04 21:00"],
    )
    .await
    .unwrap();
    let again = four_keys_at(
        &s,
        "2026-12-04T13:05:00Z",
        &["deploy", "castlist", "v2.2.2", "--at", "2026-12-04 21:00"],
    )
    .await
    .unwrap();
    assert!(first.starts_with("記した"), "{first}");
    assert!(again.starts_with("もう記してある"), "{again}");
    let later = four_keys_at(
        &s,
        "2026-12-04T13:10:00Z",
        &["deploy", "castlist", "v2.2.2"],
    )
    .await
    .unwrap();
    assert!(
        later.starts_with("記した"),
        "--at 無しは打った時の 1 件: {later}"
    );

    // open: 出た打ち直しの命令の --token を付ければ、同じ 1 件。
    let a = four_keys_at(
        &s,
        "2026-12-01T14:00:00Z",
        &[
            "incident",
            "open",
            "castlist",
            "落ちる",
            "--token",
            "cli-retry-1",
        ],
    )
    .await
    .unwrap();
    let b = four_keys_at(
        &s,
        "2026-12-01T14:01:00Z",
        &[
            "incident",
            "open",
            "castlist",
            "落ちる",
            "--token",
            "cli-retry-1",
        ],
    )
    .await
    .unwrap();
    assert!(a.contains("開いた: 障害 1"), "{a}");
    assert!(b.contains("開いた: 障害 1"), "{b}");

    // close: --at を書かずに打ち直せば、同じバージョンなら 200（2 度目も「閉じた」）。
    four_keys(
        &s,
        &[
            "deploy",
            "castlist",
            "v2.2.3",
            "--at",
            "2026-12-01T14:30:00Z",
        ],
    )
    .await
    .unwrap();
    let c1 = four_keys(&s, &["incident", "close", "1", "--version", "v2.2.3"])
        .await
        .unwrap();
    let c2 = four_keys(&s, &["incident", "close", "1", "--version", "v2.2.3"])
        .await
        .unwrap();
    assert!(c1.contains("終わり = v2.2.3 が動き始めた時"), "{c1}");
    assert_eq!(c1, c2);
}

#[tokio::test(flavor = "multi_thread")]
async fn 直したバージョンのデプロイが閉じた時と同じ時刻でも_動き始めた時と言う() {
    let s = server().await;
    four_keys(
        &s,
        &["repo", "add", "uraitakahito/roster", "--deploy", "merge"],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &[
            "incident",
            "open",
            "roster",
            "x",
            "--at",
            "2026-12-04T10:00:00Z",
        ],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &["deploy", "roster", "v1.0.1", "--at", "2026-12-04T11:00:00Z"],
    )
    .await
    .unwrap();
    let out = four_keys(
        &s,
        &[
            "incident",
            "close",
            "1",
            "--version",
            "v1.0.1",
            "--at",
            "2026-12-04T11:00:00Z",
        ],
    )
    .await
    .unwrap();
    assert!(out.contains("終わり = v1.0.1 が動き始めた時"), "{out}");
}

#[tokio::test(flavor = "multi_thread")]
async fn 長い_repo_の名と_digest_でも_id_が切れない() {
    let s = server().await;
    let long = format!("uraitakahito/{}", "a".repeat(100));
    let image = format!("ghcr.io/{long}");
    four_keys(
        &s,
        &[
            "repo",
            "add",
            &long,
            "--deploy",
            "container",
            "--image",
            &image,
        ],
    )
    .await
    .unwrap();
    let digest = format!("sha256:{}", "b".repeat(64));
    let one = four_keys(
        &s,
        &[
            "deploy",
            &long,
            "--digest",
            &digest,
            "--at",
            "2026-12-04T10:00:00Z",
        ],
    )
    .await
    .unwrap();
    let two = four_keys(
        &s,
        &[
            "deploy",
            &long,
            "--digest",
            &digest,
            "--at",
            "2026-12-04T11:00:00Z",
        ],
    )
    .await
    .unwrap();
    assert!(
        one.starts_with("記した") && two.starts_with("記した"),
        "時刻の違う 2 件: {one} {two}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn report_は週ごとの表と段を出す() {
    let s = server().await;
    four_keys(
        &s,
        &["repo", "add", "uraitakahito/roster", "--deploy", "merge"],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &["deploy", "roster", "v1.0.0", "--at", "2026-12-02T00:00:00Z"],
    )
    .await
    .unwrap();
    let out = four_keys(&s, &["report", "--weeks", "2"]).await.unwrap();
    assert!(
        out.contains("uraitakahito/roster          2026-W48       0"),
        "{out}"
    );
    assert!(
        out.contains("uraitakahito/roster          2026-W49       1"),
        "{out}"
    );
    assert!(
        out.contains("段: 頻度 high"),
        "元のある長さ（1 週より短ければ 1 週）で割る: {out}"
    );
    let json = four_keys(&s, &["report", "--weeks", "1", "--json"])
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["repos"][0]["total"]["deployments"], 1);
    assert_eq!(v["from"], "2026-11-30T00:00:00Z");
}

#[tokio::test(flavor = "multi_thread")]
async fn gaps_と_void_と_report_の推し量り() {
    let s = server().await;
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
            "--recording-since",
            "2026-12-01T00:00:00Z",
        ],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &[
            "deploy",
            "castlist",
            "v2.1.0",
            "--at",
            "2026-12-02T00:00:00Z",
        ],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &[
            "deploy",
            "castlist",
            "v2.1.1",
            "--at",
            "2026-12-03T00:00:00Z",
        ],
    )
    .await
    .unwrap();
    let out = four_keys(&s, &["gaps"]).await.unwrap();
    assert!(
        out.contains(
            "uraitakahito/castlist  v2.1.1  直しのバージョンだが、記した障害に結ばれていない"
        ),
        "{out}"
    );
    assert!(
        out.contains("four-keys incident open castlist '<何が起きたか>' --version v2.1.0"),
        "{out}"
    );
    assert!(
        out.contains("→ 障害でなければ four-keys dismiss castlist v2.1.1 '<訳>'"),
        "{out}"
    );
    let out = four_keys(&s, &["dismiss", "castlist", "v2.1.1", "見た目の直し"])
        .await
        .unwrap();
    assert_eq!(
        out,
        "障害でないと記した: uraitakahito/castlist v2.1.1（記し忘れの候補から外す。デプロイと数は変えない）\n"
    );
    assert_eq!(
        four_keys(&s, &["gaps"]).await.unwrap(),
        "記し忘れの候補は無い\n"
    );

    let ids = four_keys_client(&s).await;
    let id = ids
        .iter()
        .find(|i| i.contains("2026-12-03"))
        .unwrap()
        .clone();
    let out = four_keys(&s, &["void", "deployment", &id, "打ち違え"])
        .await
        .unwrap();
    assert!(out.starts_with("取り消した: デプロイ"), "{out}");
    assert_eq!(
        four_keys(&s, &["gaps"]).await.unwrap(),
        "記し忘れの候補は無い\n"
    );

    let out = four_keys(&s, &["report", "--weeks", "1", "--recorded-only"])
        .await
        .unwrap();
    assert!(
        out.contains("uraitakahito/castlist        2026-W49       1"),
        "{out}"
    );
    let e = four_keys(&s, &["report", "--recorded-only", "--with-inferred"])
        .await
        .unwrap_err();
    assert!(e.contains("cannot be used with"), "{e}");
}

/// デプロイの id をみな（作った client で読む）。
async fn four_keys_client(s: &Server) -> Vec<String> {
    four_keys_cli::client(&s.url)
        .list_deployments()
        .send()
        .await
        .unwrap()
        .deployments()
        .iter()
        .map(|d| d.id().to_owned())
        .collect()
}
