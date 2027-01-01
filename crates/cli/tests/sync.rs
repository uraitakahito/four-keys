//! sync の試験: gh と git の答えを作り物にし、本物の server（Router）に取り込む。
#![allow(clippy::disallowed_methods)]

use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use clap::Parser;
use four_keys::db::Db;
use four_keys_cli::sync::Tools;
use four_keys_cli::{Cli, client, run_with};
use serde_json::json;
use time::{OffsetDateTime, UtcOffset};

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccccccccccc";
const M1: &str = "1111111111111111111111111111111111111111";
const M2: &str = "2222222222222222222222222222222222222222";
const D0: &str = "d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0d0";
const D1: &str = "d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1";
const D9: &str = "d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9d9";

/// 作り物の gh と git。打たれた命令を覚える。
struct Fake {
    calls: Mutex<Vec<String>>,
    /// true の間、release の一覧を落とす。
    fail_releases: std::sync::atomic::AtomicBool,
}

type Boxed<'a> = Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send + 'a>>;

impl Tools for Fake {
    fn gh<'a>(&'a self, args: &'a [String]) -> Boxed<'a> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("gh {}", args.join(" ")));
        let joined = args.join(" ");
        Box::pin(async move {
            if joined.contains("graphql") {
                let repo = if joined.contains("name=roster") {
                    "roster"
                } else {
                    "callboard"
                };
                if repo != "roster" {
                    return Ok(json!({"data": {"repository": {"defaultBranchRef": {"name": "main"}, "pullRequests": {"nodes": []}}}}).to_string());
                }
                // 2 ページ（--paginate は JSON を続けて出す）。
                let p1 = json!({"data": {"repository": {"defaultBranchRef": {"name": "main"}, "pullRequests": {"nodes": [
                    {"number": 2, "title": "直す", "headRefName": "abc-12/fix", "baseRefName": "main", "createdAt": "2026-12-02T10:00:00Z",
                     "mergedAt": "2026-12-02T11:00:00Z", "author": {"__typename": "User", "login": "u"}, "mergeCommit": {"oid": M2},
                     "commits": {"nodes": [{"commit": {"authoredDate": "2026-12-02T09:00:00Z"}}]}, "reviews": {"nodes": []}},
                    {"number": 9, "title": "別の branch へ", "headRefName": "x", "baseRefName": "dev", "createdAt": "2026-12-02T10:00:00Z",
                     "mergedAt": "2026-12-02T11:30:00Z", "author": {"__typename": "User", "login": "u"}, "mergeCommit": {"oid": C},
                     "commits": {"nodes": []}, "reviews": {"nodes": []}}
                ]}}}});
                let p2 = json!({"data": {"repository": {"defaultBranchRef": {"name": "main"}, "pullRequests": {"nodes": [
                    {"number": 1, "title": "Bump serde", "headRefName": "dependabot/cargo/serde", "baseRefName": "main", "createdAt": "2026-12-01T10:00:00Z",
                     "mergedAt": "2026-12-01T11:00:00Z", "author": {"__typename": "Bot", "login": "dependabot"}, "mergeCommit": {"oid": M1},
                     "commits": {"nodes": [{"commit": {"authoredDate": "2026-12-01T09:00:00Z"}}]}, "reviews": {"nodes": [{"submittedAt": "2026-12-01T10:30:00Z"}]}},
                    {"number": 0, "title": "古い", "headRefName": "old", "baseRefName": "main", "createdAt": "2026-11-01T10:00:00Z",
                     "mergedAt": "2026-11-01T11:00:00Z", "author": null, "mergeCommit": {"oid": A},
                     "commits": {"nodes": []}, "reviews": {"nodes": []}}
                ]}}}});
                return Ok(format!("{p1}{p2}"));
            }
            if joined.contains("/releases") && self.fail_releases.load(Ordering::SeqCst) {
                return Err("gh api が落ちた（作り物）".to_owned());
            }
            if joined.contains("authzdesk/releases") {
                return Ok(json!([
                    {"tag_name": "v1.0.1", "draft": false, "prerelease": false, "published_at": "2026-12-02T12:00:00Z"},
                    {"tag_name": "v1.0.0", "draft": false, "prerelease": false, "published_at": "2026-12-01T12:00:00Z"}
                ]).to_string());
            }
            // packages のバージョンの一覧（gh の --jq の後の形: digest と tag を , で並べた物）。
            if joined.contains("/users/uraitakahito/packages/container/authzdesk/versions") {
                return Ok(format!(
                    "sha256:{D1} latest,v1.0.1\nsha256:{D0} v1.0.0\nsha256:{D9} \n"
                ));
            }
            if joined.contains("callboard/releases") {
                return Ok(json!([
                    {"tag_name": "v1.0.1", "draft": false, "prerelease": false, "published_at": "2026-12-02T12:00:00Z"},
                    {"tag_name": "v1.1.0-rc.1", "draft": false, "prerelease": true, "published_at": "2026-12-02T13:00:00Z"},
                    {"tag_name": "v1.0.0", "draft": false, "prerelease": false, "published_at": "2026-12-01T12:00:00Z"},
                    {"tag_name": "release-2024.01", "draft": false, "prerelease": false, "published_at": "2026-11-30T12:00:00Z"},
                    {"tag_name": "v9.9.9", "draft": false, "prerelease": false, "published_at": "2026-11-29T12:00:00Z"}
                ]).to_string());
            }
            Ok("[]".to_owned())
        })
    }

    fn git<'a>(&'a self, _dir: Option<&'a Path>, args: &'a [String]) -> Boxed<'a> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("git {}", args.join(" ")));
        let joined = args.join(" ");
        Box::pin(async move {
            Ok(match joined.as_str() {
                "rev-list -n 1 v1.0.0" => format!("{A}\n"),
                "rev-list -n 1 v9.9.9" => return Err("unknown revision".to_owned()),
                "rev-list -n 1 release-2024.01" => format!("{C}\n"),
                "rev-list -n 1 v1.0.1" => format!("{B}\n"),
                s if s == format!("rev-list {A}..{B}") => format!("{B}\n{C}\n"),
                s if s == format!("rev-list {M1}..{M2}") => format!("{M2}\n"),
                s if s == format!("rev-list {M1}^1..{M1}") => format!("{M1}\n"),
                _ => String::new(),
            })
        })
    }
}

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
        "four-keys-sync-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open(&dir.join("four-keys.db")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, four_keys::app(Arc::new(db)))
            .await
            .unwrap();
    });
    Server { url, dir }
}

async fn four_keys(s: &Server, fake: &Fake, args: &[&str]) -> Result<String, String> {
    let mut argv = vec!["four-keys", "--url", &s.url];
    argv.extend_from_slice(args);
    let cli = Cli::try_parse_from(argv).map_err(|e| e.to_string())?;
    let now = OffsetDateTime::parse(
        "2026-12-03T00:00:00Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    run_with(cli, now, UtcOffset::from_hms(9, 0, 0).unwrap(), fake)
        .await
        .map_err(|e| e.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn merge_と_release_を取り込み_デプロイの間の_commit_を結ぶ() {
    let s = server().await;
    let fake = Fake {
        calls: Mutex::new(Vec::new()),
        fail_releases: false.into(),
    };
    let git_dir = s.dir.join("git").to_string_lossy().into_owned();
    four_keys(
        &s,
        &fake,
        &["repo", "add", "uraitakahito/roster", "--deploy", "merge"],
    )
    .await
    .unwrap();
    four_keys(
        &s,
        &fake,
        &[
            "repo",
            "add",
            "uraitakahito/callboard",
            "--deploy",
            "release",
        ],
    )
    .await
    .unwrap();

    let e = four_keys(&s, &fake, &["sync", "--git-dir", &git_dir])
        .await
        .unwrap_err();
    assert!(
        e.contains("four-keys init --since"),
        "前の回が無ければ init を言う: {e}"
    );

    let out = four_keys(
        &s,
        &fake,
        &["init", "--since", "2026-11-21", "--git-dir", &git_dir],
    )
    .await
    .unwrap();
    assert!(
        out.contains("uraitakahito/roster: 変更 2 件（新しく 2）・release 0 件・デプロイとして送った 2 件・commit を結んだデプロイ 2・既定でない branch への merge を除いた 1"),
        "最初の merge も初めの親から結ぶ: {out}"
    );
    assert!(
        out.contains("uraitakahito/callboard: 変更 0 件（新しく 0）・release 3 件・デプロイとして送った 2 件・commit を結んだデプロイ 1・commit を引けない tag を飛ばした 1・バージョンと読めない tag の release を飛ばした 1・commit を結べなかったデプロイ 1"),
        "最初の release は前のバージョンが無いので結べない: {out}"
    );
    let calls = fake.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| c.starts_with(
            "git clone --bare --quiet --filter=blob:none https://github.com/uraitakahito/roster.git"
        )),
        "{calls:?}"
    );

    let c = client(&s.url);
    let roster = c
        .list_deployments()
        .repo("uraitakahito/roster")
        .send()
        .await
        .unwrap();
    let ids: Vec<&str> = roster.deployments().iter().map(|d| d.id()).collect();
    assert_eq!(
        ids,
        ["merge:uraitakahito.roster:1", "merge:uraitakahito.roster:2"],
        "既定の branch の、since より後の merge だけ"
    );
    let callboard = c
        .list_deployments()
        .repo("uraitakahito/callboard")
        .send()
        .await
        .unwrap();
    let versions: Vec<Option<&str>> = callboard
        .deployments()
        .iter()
        .map(|d| d.version())
        .collect();
    assert_eq!(
        versions,
        [Some("v1.0.0"), Some("v1.0.1")],
        "pre-release は除く"
    );

    // 2 度目の sync は、前の回の印（最も新しい merge）の 10 分前から読み直し、同じ物は足さない。
    let out = four_keys(
        &s,
        &fake,
        &["sync", "--repo", "roster", "--git-dir", &git_dir],
    )
    .await
    .unwrap();
    assert!(
        out.contains("uraitakahito/roster: 変更 1 件（新しく 0）"),
        "{out}"
    );
    let state = c
        .get_sync_state()
        .owner("uraitakahito")
        .name("roster")
        .send()
        .await
        .unwrap();
    let changes = state.runs().iter().find(|r| r.kind() == "changes").unwrap();
    assert_eq!(changes.cursor(), Some("2026-12-02T11:00:00Z"));
}

#[tokio::test(flavor = "multi_thread")]
async fn release_が落ちた回の_merge_のデプロイは次の回に送る() {
    let s = server().await;
    let fake = Fake {
        calls: Mutex::new(Vec::new()),
        fail_releases: true.into(),
    };
    let git_dir = s.dir.join("git").to_string_lossy().into_owned();
    four_keys(
        &s,
        &fake,
        &["repo", "add", "uraitakahito/roster", "--deploy", "merge"],
    )
    .await
    .unwrap();
    let e = four_keys(
        &s,
        &fake,
        &["init", "--since", "2026-11-21", "--git-dir", &git_dir],
    )
    .await
    .unwrap_err();
    assert!(e.contains("落ちた"), "{e}");
    let c = client(&s.url);
    assert_eq!(
        c.list_deployments()
            .send()
            .await
            .unwrap()
            .deployments()
            .len(),
        0
    );
    let state = c
        .get_sync_state()
        .owner("uraitakahito")
        .name("roster")
        .send()
        .await
        .unwrap();
    assert!(
        state.runs().iter().all(|r| r.kind() != "changes"),
        "印はまだ記していない"
    );

    fake.fail_releases.store(false, Ordering::SeqCst);
    let e = four_keys(&s, &fake, &["sync", "--git-dir", &git_dir])
        .await
        .unwrap_err();
    assert!(
        e.contains("four-keys init --since"),
        "印が無いので、init を打ち直す: {e}"
    );
    four_keys(
        &s,
        &fake,
        &["init", "--since", "2026-11-21", "--git-dir", &git_dir],
    )
    .await
    .unwrap();
    assert_eq!(
        c.list_deployments()
            .send()
            .await
            .unwrap()
            .deployments()
            .len(),
        2,
        "次の回で merge のデプロイが届く"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn digest_だけのデプロイは_packages_の_tag_をバージョンとして_commit_を結ぶ() {
    let s = server().await;
    let fake = Fake {
        calls: Mutex::new(Vec::new()),
        fail_releases: false.into(),
    };
    let git_dir = s.dir.join("git").to_string_lossy().into_owned();
    four_keys(
        &s,
        &fake,
        &[
            "repo",
            "add",
            "uraitakahito/authzdesk",
            "--deploy",
            "container",
            "--image",
            "ghcr.io/uraitakahito/authzdesk",
        ],
    )
    .await
    .unwrap();
    let c = client(&s.url);
    for (id, digest, at) in [
        ("roster:a", D0, "2026-12-01T13:00:00Z"),
        ("roster:b", D1, "2026-12-02T13:00:00Z"),
        // packages に tag の無い digest は、バージョンの無いまま。
        ("roster:c", D9, "2026-12-02T14:00:00Z"),
    ] {
        c.put_deployment()
            .id(id)
            .image_ref(format!("ghcr.io/uraitakahito/authzdesk@sha256:{digest}"))
            .started_at(
                aws_smithy_types::DateTime::from_str(
                    at,
                    aws_smithy_types::date_time::Format::DateTime,
                )
                .unwrap(),
            )
            .source("roster")
            .send()
            .await
            .unwrap();
    }
    let out = four_keys(
        &s,
        &fake,
        &["init", "--since", "2026-11-21", "--git-dir", &git_dir],
    )
    .await
    .unwrap();
    // a は最初のバージョン（前のバージョンの release が無い）で結べない。b は v1.0.0..v1.0.1 を結ぶ。c はバージョンが読めない。
    assert!(
        out.contains(
            "commit を結んだデプロイ 1・commit を結べなかったデプロイ 1・sha の読めないデプロイ 1"
        ),
        "{out}"
    );
    // 読んだバージョンは server に残り、一覧（と数・推し量り・候補）がそのバージョンで見る。
    let listed = c
        .list_deployments()
        .repo("uraitakahito/authzdesk")
        .send()
        .await
        .unwrap();
    let versions: Vec<Option<&str>> = listed.deployments().iter().map(|d| d.version()).collect();
    assert_eq!(versions, [Some("v1.0.0"), Some("v1.0.1"), None]);
    let calls = fake.calls.lock().unwrap().clone();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.contains("packages/container/authzdesk/versions"))
            .count(),
        1,
        "package ごとに 1 度だけ引く（人の道で引けたので組織の道は引かない）: {calls:?}"
    );
}
