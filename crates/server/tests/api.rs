//! 道筋と DB の試験: 一時の DB を作り、Router に直に要求を通す（castlist の試験と同じ形）。
// 試験の道具は、一時の folder を消すのに同期の std::fs を使う（clippy.toml の断りを外す）。
#![allow(clippy::disallowed_methods)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use four_keys::app;
use four_keys::db::Db;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const DIGEST: &str = "sha256:b59d1262b3352bfdb83a1df61a9122efd20db151e27fa54e802361be6eccf74e";

/// 一時の DB と、それを読む Router。落とすと folder ごと消す。
struct App {
    router: Router,
    dir: PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl App {
    async fn new() -> App {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "four-keys-test-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("一時の folder を作る");
        let db = Db::open(&dir.join("four-keys.db"))
            .await
            .expect("DB を開く");
        App {
            router: app(Arc::new(db)),
            dir,
        }
    }

    /// Host を 127.0.0.1 にして送る。
    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send_with(method, uri, body, "127.0.0.1:8807").await
    }

    async fn send_with(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        host: &str,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", host);
        let body = match body {
            Some(v) => {
                request = request.header("content-type", "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).expect("要求を作る"))
            .await
            .expect("答える");
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("本文を読む")
            .to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        (status, value)
    }

    async fn add_repo(&self, name: &str, body: Value) {
        let (status, value) = self
            .send(Method::PUT, &format!("/api/repos/{name}"), Some(body))
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }

    async fn deploy(&self, id: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::PUT, &format!("/api/deployments/{id}"), Some(body))
            .await
    }
}

#[tokio::test]
async fn 外の_host_と_browser_の書く要求を断る() {
    let app = App::new().await;
    let (status, value) = app
        .send_with(Method::GET, "/healthz", None, "example.com")
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{value}");
    let (status, _) = app
        .send_with(Method::GET, "/healthz", None, "four-keys.box:8080")
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "container の名で来た要求は Host を付け替える"
    );
    let response = app
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/incidents")
                .header("host", "127.0.0.1")
                .header("origin", "http://127.0.0.1:8803")
                .header("content-type", "application/json")
                .body(Body::from(json!({"repo": "a/b", "title": "x"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let (status, value) = app.send(Method::GET, "/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["status"], "ok");
}

#[tokio::test]
async fn repo_は替えた時だけ行を足し_今の中身を返す() {
    let app = App::new().await;
    let (status, value) = app
        .send(
            Method::PUT,
            "/api/repos/uraitakahito/callboard",
            Some(json!({"deployFrom": "container"})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "container には image が要る: {value}"
    );

    app.add_repo(
        "uraitakahito/callboard",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/callboard"}),
    )
    .await;
    let (_, first) = app.send(Method::GET, "/api/repos", None).await;
    app.add_repo(
        "uraitakahito/callboard",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/callboard"}),
    )
    .await;
    let (_, again) = app.send(Method::GET, "/api/repos", None).await;
    assert_eq!(
        first, again,
        "同じ中身なら行を足さない（updatedAt も替わらない）"
    );

    app.add_repo(
        "uraitakahito/callboard",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/callboard", "recordingSince": "2026-12-05T00:00:00Z"}),
    )
    .await;
    app.add_repo("uraitakahito/roster", json!({"deployFrom": "merge"}))
        .await;
    let (_, list) = app.send(Method::GET, "/api/repos", None).await;
    let repos = list["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 2);
    assert_eq!(repos[0]["name"], "uraitakahito/callboard");
    assert_eq!(repos[0]["recordingSince"], "2026-12-05T00:00:00Z");
    assert_eq!(repos[1]["name"], "uraitakahito/roster");
}

#[tokio::test]
async fn デプロイは_image_から_repo_とバージョンを引き_同じ_id_は_1_件() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/hexascope",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/hexascope", "imageAliases": ["usagescope"]}),
    )
    .await;
    app.add_repo(
        "uraitakahito/authzdesk",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/authzdesk"}),
    )
    .await;

    let body = json!({"imageRef": "ghcr.io/uraitakahito/hexascope:v0.11.0", "startedAt": "2026-12-03T13:29:04.789Z", "source": "roster"});
    let (status, value) = app
        .deploy("roster:2026-12-03T13:29:04.789Z:hexascope", body.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["created"], true);
    assert_eq!(value["deployment"]["repo"], "uraitakahito/hexascope");
    assert_eq!(value["deployment"]["version"], "v0.11.0");

    let (status, value) = app
        .deploy("roster:2026-12-03T13:29:04.789Z:hexascope", body)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["created"], false, "送り直しは 1 件");

    let (status, value) = app
        .deploy(
            "roster:2026-12-03T13:29:04.789Z:hexascope",
            json!({"imageRef": "ghcr.io/uraitakahito/hexascope:v0.12.0", "startedAt": "2026-12-03T13:29:04.789Z", "source": "roster"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{value}");

    // 前の名の image は、その repo の物。
    let (status, value) = app
        .deploy(
            "r-0",
            json!({"imageRef": "ghcr.io/uraitakahito/usagescope:v0.5.0", "startedAt": "2026-12-01T00:00:00Z", "source": "roster"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["deployment"]["repo"], "uraitakahito/hexascope");

    // digest だけでも受ける（バージョンは無い）。
    let (status, value) = app
        .deploy(
            "r-2",
            json!({"imageRef": format!("ghcr.io/uraitakahito/authzdesk@{DIGEST}"), "startedAt": "2026-12-02T15:37:23.959Z", "source": "roster"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["deployment"]["digest"], DIGEST);
    assert!(value["deployment"].get("version").is_none());

    // CLI の deploy: repo とバージョンを名指す（頭の v の無いバージョンもそろえる）。
    let (status, value) = app
        .deploy(
            "c-1",
            json!({"repo": "uraitakahito/authzdesk", "version": "0.1.1", "startedAt": "2026-12-02T16:00:00Z", "source": "cli"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["deployment"]["version"], "v0.1.1");

    let (status, value) = app
        .deploy("x-1", json!({"imageRef": "ghcr.io/uraitakahito/unknown:v1.0.0", "startedAt": "2026-12-02T16:00:00Z", "source": "roster"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    let (status, value) = app
        .deploy("x-2", json!({"repo": "uraitakahito/authzdesk", "startedAt": "2026-12-02T16:00:00Z", "source": "cli"}))
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "バージョンも digest も無い: {value}"
    );
    let (status, value) = app
        .deploy("x-3", json!({"imageRef": "ghcr.io/uraitakahito/authzdesk:latest", "startedAt": "2026-12-02T16:00:00Z", "source": "roster"}))
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "バージョンでない tag だけ: {value}"
    );
}

#[tokio::test]
async fn デプロイは動き始めた順にページで並ぶ() {
    let app = App::new().await;
    app.add_repo("uraitakahito/roster", json!({"deployFrom": "merge"}))
        .await;
    for i in 0..5 {
        let (status, value) = app
            .deploy(
                &format!("m-{i}"),
                json!({"repo": "uraitakahito/roster", "digest": DIGEST, "startedAt": format!("2026-12-0{}T00:00:00Z", i + 1), "source": "merge"}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }
    let (_, page1) = app
        .send(Method::GET, "/api/deployments?maxResults=2", None)
        .await;
    let ids: Vec<&str> = page1["deployments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["m-0", "m-1"]);
    let token = page1["nextToken"].as_str().unwrap();
    let (_, page2) = app
        .send(
            Method::GET,
            &format!(
                "/api/deployments?maxResults=2&nextToken={}",
                token.replace(':', "%3A").replace('|', "%7C")
            ),
            None,
        )
        .await;
    let ids: Vec<&str> = page2["deployments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["m-2", "m-3"]);
    let (_, window) = app
        .send(
            Method::GET,
            "/api/deployments?from=2026-12-02T00%3A00%3A00Z&to=2026-12-04T00%3A00%3A00Z",
            None,
        )
        .await;
    assert_eq!(window["deployments"].as_array().unwrap().len(), 2);
    assert!(window.get("nextToken").is_none());
    let (status, _) = app
        .send(Method::GET, "/api/deployments?repo=uraitakahito/none", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn 障害は直前のデプロイに結び_直したバージョンか閉じた時で終わる() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/pagetray",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/pagetray"}),
    )
    .await;
    for (id, version, at) in [
        ("p-1", "v3.0.0", "2026-12-04T10:00:00Z"),
        ("p-2", "v3.0.1", "2026-12-04T12:00:00Z"),
    ] {
        let (status, value) = app
            .deploy(id, json!({"repo": "uraitakahito/pagetray", "version": version, "startedAt": at, "source": "roster"}))
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }

    let (status, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/pagetray", "title": "置き場が 503 を返す", "startedAt": "2026-12-04T11:00:00Z"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    let number = value["incident"]["number"].as_i64().unwrap();
    assert_eq!(number, 1);
    assert_eq!(
        value["incident"]["causedBy"]["id"], "p-1",
        "始まりより前の最後のデプロイ"
    );
    assert!(
        value["incident"].get("endedAt").is_none(),
        "開いている間は終わりが無い"
    );

    let (_, open) = app
        .send(Method::GET, "/api/incidents?open=true", None)
        .await;
    assert_eq!(open["incidents"].as_array().unwrap().len(), 1);

    let (status, value) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(json!({"closedAt": "2026-12-04T13:00:00Z", "version": "3.0.1"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value["incident"]["fixedVersion"], "v3.0.1");
    assert_eq!(
        value["incident"]["endedAt"], "2026-12-04T12:00:00Z",
        "直したバージョンが動き始めた時"
    );

    let (status, value) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "2 度は閉じない: {value}");
    let (_, open) = app
        .send(Method::GET, "/api/incidents?open=true", None)
        .await;
    assert_eq!(open["incidents"].as_array().unwrap().len(), 0);

    // バージョンを書かずに閉じれば、閉じた時が終わり。
    let (_, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/pagetray", "title": "設定だけ直した", "startedAt": "2026-12-04T14:00:00Z", "version": "v3.0.0"})),
        )
        .await;
    assert_eq!(
        value["incident"]["causedBy"]["id"], "p-1",
        "名指したバージョン"
    );
    let (_, value) = app
        .send(
            Method::POST,
            "/api/incidents/2/close",
            Some(json!({"closedAt": "2026-12-04T14:30:00Z"})),
        )
        .await;
    assert_eq!(value["incident"]["endedAt"], "2026-12-04T14:30:00Z");

    let (status, value) = app
        .send(Method::POST, "/api/incidents/9/close", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    let (status, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/none", "title": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{value}");
    let (status, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/pagetray", "title": "x", "startedAt": "2026-12-04T15:00:00Z"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{value}");
    let (status, value) = app
        .send(
            Method::POST,
            "/api/incidents/3/close",
            Some(json!({"closedAt": "2026-12-04T14:00:00Z"})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "閉じた時が始まりより前: {value}"
    );
    let (status, _) = app
        .send(Method::GET, "/api/incidents?open=false", None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn 送り直しの印で障害を_2_件にせず_読めないバージョンを断る() {
    let app = App::new().await;
    app.add_repo("uraitakahito/roster", json!({"deployFrom": "merge"}))
        .await;
    let body =
        json!({"repo": "uraitakahito/roster", "title": "送りが落ちる", "clientToken": "cli-0001"});
    let (status, first) = app
        .send(Method::POST, "/api/incidents", Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let (status, again) = app.send(Method::POST, "/api/incidents", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{again}");
    assert_eq!(
        first["incident"]["number"], again["incident"]["number"],
        "同じ印は 1 件"
    );
    let (_, all) = app.send(Method::GET, "/api/incidents", None).await;
    assert_eq!(all["incidents"].as_array().unwrap().len(), 1);

    let (status, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/roster", "title": "別の題", "clientToken": "cli-0001"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{value}");

    for version in ["01.2.3", "1.2.3-rc..1", "1.2.3-01"] {
        let (status, value) = app
            .send(
                Method::POST,
                "/api/incidents",
                Some(json!({"repo": "uraitakahito/roster", "title": "x", "version": version})),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{version}: {value}");
        let (status, value) = app
            .deploy(
                "m-bad",
                json!({"repo": "uraitakahito/roster", "version": version, "startedAt": "2026-12-04T00:00:00Z", "source": "merge"}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{version}: {value}");
    }
}

#[tokio::test]
async fn 送られた物どうしの食い違いと_repo_の形の誤りを断る() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/callboard",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/callboard"}),
    )
    .await;
    app.add_repo(
        "uraitakahito/pagetray",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/pagetray"}),
    )
    .await;

    let (status, value) = app
        .deploy(
            "a-1",
            json!({"version": "v1.0.0", "imageRef": "ghcr.io/uraitakahito/callboard:v2.0.0", "startedAt": "2026-12-04T00:00:00Z", "source": "roster"}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "バージョンと tag が違う: {value}"
    );
    let (status, value) = app
        .deploy(
            "a-2",
            json!({"repo": "uraitakahito/callboard", "imageRef": "ghcr.io/uraitakahito/pagetray:v2.0.0", "startedAt": "2026-12-04T00:00:00Z", "source": "roster"}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "repo と image が違う: {value}"
    );
    let body = json!({"repo": "uraitakahito/callboard", "version": "2.0.0", "imageRef": "ghcr.io/uraitakahito/callboard:v2.0.0", "startedAt": "2026-12-04T00:00:00Z", "source": "roster"});
    let (status, value) = app.deploy("a-3", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "合っていれば受ける: {value}");
    let (_, value) = app.deploy("a-3", body).await;
    assert_eq!(value["created"], false);

    for (image, aliases) in [
        (json!("ghcr.io/uraitakahito/callboard:latest"), json!([])),
        (json!("ghcr.io/uraitakahito/callboard@sha256:0"), json!([])),
        (json!("callboard"), json!([])),
        (
            json!("ghcr.io/uraitakahito/callboard"),
            json!(["ghcr.io/uraitakahito/old"]),
        ),
    ] {
        let (status, value) = app
            .send(
                Method::PUT,
                "/api/repos/uraitakahito/callboard",
                Some(json!({"deployFrom": "container", "image": image, "imageAliases": aliases})),
            )
            .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{image} {aliases}: {value}"
        );
    }
}

#[tokio::test]
async fn 閉じた障害の同じ中身の打ち直しは_200() {
    let app = App::new().await;
    app.add_repo("uraitakahito/roster", json!({"deployFrom": "merge"}))
        .await;
    let (_, value) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/roster", "title": "x", "startedAt": "2026-12-04T00:00:00Z"})),
        )
        .await;
    let number = value["incident"]["number"].as_i64().unwrap();
    let close = json!({"closedAt": "2026-12-04T01:00:00Z", "version": "v1.0.1"});
    let (status, first) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(close.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, again) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(close),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(first, again);
    let (status, _) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(json!({"version": "v1.0.1"})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "閉じた時を名指さない打ち直しは、バージョンだけを比べる"
    );
    let (status, value) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{number}/close"),
            Some(json!({"version": "v1.0.2"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "違うバージョン: {value}");
}

const SHA1: &str = "6548261d91f6d65508d6091447fe3d82655f9eb9";
const SHA2: &str = "50030e2856e876b14382172b31106252c6182579";

#[tokio::test]
async fn 取り込みは同じ物を_2_度足さず_最後の回を種類ごとに返す() {
    let app = App::new().await;
    app.add_repo("uraitakahito/roster", json!({"deployFrom": "merge"}))
        .await;
    let change = json!({"number": 98, "title": "test: 移行を移す（ABC-34）", "author": "uraitakahito", "isBot": false,
        "headRef": "abc-34/released", "firstCommitAt": "2026-12-03T11:29:50Z", "createdAt": "2026-12-03T11:30:23Z",
        "mergedAt": "2026-12-03T11:38:50Z", "mergeSha": SHA1});
    let (status, value) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/roster/changes",
            Some(json!({"changes": [change.clone()]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    assert_eq!(value, json!({"added": 1, "known": 0}));
    let (_, value) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/roster/changes",
            Some(json!({"changes": [change]})),
        )
        .await;
    assert_eq!(value, json!({"added": 0, "known": 1}));
    let (status, _) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/none/changes",
            Some(json!({"changes": []})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, value) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/roster/releases",
            Some(json!({"releases": [{"tag": "v1.0.0", "sha": SHA1, "publishedAt": "2026-12-03T12:00:00Z"}]})),
        )
        .await;
    assert_eq!(value, json!({"added": 1, "known": 0}));

    // merge をデプロイと数える repo は sha だけで受ける。
    let (status, value) = app
        .deploy(
            "merge:uraitakahito.roster:98",
            json!({"repo": "uraitakahito/roster", "sha": SHA1, "startedAt": "2026-12-03T11:38:50Z", "source": "merge"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let (_, value) = app
        .send(
            Method::POST,
            "/api/deployments/merge:uraitakahito.roster:98/commits",
            Some(json!({"shas": [SHA1, SHA2]})),
        )
        .await;
    assert_eq!(value, json!({"added": 2, "known": 0}));
    let (_, value) = app
        .send(
            Method::POST,
            "/api/deployments/merge:uraitakahito.roster:98/commits",
            Some(json!({"shas": [SHA1]})),
        )
        .await;
    assert_eq!(value, json!({"added": 0, "known": 1}));
    let (status, _) = app
        .send(
            Method::POST,
            "/api/deployments/none/commits",
            Some(json!({"shas": [SHA1]})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    for (kind, cursor, at) in [
        ("changes", "2026-12-02T00:00:00Z", "2026-12-03T00:00:00Z"),
        ("changes", "2026-12-03T11:38:50Z", "2026-12-04T00:00:00Z"),
        ("releases", "v1.0.0", "2026-12-04T00:00:00Z"),
    ] {
        let (status, value) = app
            .send(
                Method::POST,
                "/api/repos/uraitakahito/roster/sync-runs",
                Some(json!({"kind": kind, "cursor": cursor, "startedAt": at, "finishedAt": at, "summary": "1 件"})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
    }
    let (_, value) = app
        .send(
            Method::GET,
            "/api/repos/uraitakahito/roster/sync-state",
            None,
        )
        .await;
    let runs = value["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "{value}");
    assert_eq!(runs[0]["kind"], "changes");
    assert_eq!(runs[0]["cursor"], "2026-12-03T11:38:50Z", "最後の回");
    assert_eq!(runs[1]["kind"], "releases");
}

#[tokio::test]
async fn 数は週ごとに出て_変更ごとのリードタイムも読める() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/pagetray",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/pagetray"}),
    )
    .await;
    let changes = json!({"changes": [
        {"number": 1, "title": "直す", "author": "u", "isBot": false, "headRef": "abc-12/fix", "firstCommitAt": "2026-11-30T00:00:00Z",
         "createdAt": "2026-11-30T02:00:00Z", "mergedAt": "2026-11-30T04:00:00Z", "mergeSha": SHA2},
        {"number": 2, "title": "Bump", "author": "dependabot", "isBot": true, "headRef": "dependabot/x", "createdAt": "2026-11-30T02:00:00Z",
         "mergedAt": "2026-11-30T05:00:00Z", "mergeSha": SHA1}
    ]});
    app.send(
        Method::POST,
        "/api/repos/uraitakahito/pagetray/changes",
        Some(changes),
    )
    .await;
    for (id, v, at) in [
        ("p1", "v1.0.0", "2026-11-29T00:00:00Z"),
        ("p2", "v1.0.1", "2026-11-30T10:00:00Z"),
        ("p3", "v1.0.1", "2026-11-30T11:00:00Z"),
    ] {
        app.deploy(id, json!({"repo": "uraitakahito/pagetray", "version": v, "startedAt": at, "source": "roster"})).await;
    }
    app.send(
        Method::POST,
        "/api/deployments/p2/commits",
        Some(json!({"shas": [SHA2, SHA1]})),
    )
    .await;
    app.send(
        Method::POST,
        "/api/incidents",
        Some(json!({"repo": "uraitakahito/pagetray", "title": "x", "startedAt": "2026-11-30T12:00:00Z"})),
    )
    .await;
    app.send(
        Method::POST,
        "/api/incidents/1/close",
        Some(json!({"closedAt": "2026-11-30T15:00:00Z"})),
    )
    .await;

    let (status, value) = app
        .send(
            Method::GET,
            "/api/metrics?from=2026-11-30T00%3A00%3A00Z&to=2026-12-07T00%3A00%3A00Z",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{value}");
    let r = &value["repos"][0];
    assert_eq!(r["weeks"][0]["week"], "2026-W49");
    let n = &r["total"];
    assert_eq!(
        n["deployments"], 1,
        "p3 は同じバージョンの起こし直し。p1 は窓の前"
    );
    assert_eq!(
        n["failedDeployments"], 1,
        "障害は p3 に結ばれ、その前の数えたデプロイ p2 へ"
    );
    assert_eq!(n["changes"], 1, "bot を除く");
    assert_eq!(n["leadTimeMedianHours"], 10.0);
    assert_eq!(n["recoveryMedianHours"], 3.0);
    assert_eq!(r["levels"]["leadTime"], "elite");

    let (_, value) = app
        .send(Method::GET, "/api/changes?repo=uraitakahito/pagetray", None)
        .await;
    let cs = value["changes"].as_array().unwrap();
    assert_eq!(cs.len(), 2);
    assert_eq!(cs[0]["issueKey"], "ABC-12");
    assert_eq!(cs[0]["deploymentId"], "p2");
    assert_eq!(cs[0]["leadTimeHours"], 10.0);
    assert!(
        cs[1].get("leadTimeHours").is_none(),
        "bot はリードタイムを出さない"
    );

    let (status, _) = app
        .send(Method::GET, "/api/metrics?repo=uraitakahito/none", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .send(
            Method::GET,
            "/api/metrics?from=2026-12-07T00%3A00%3A00Z&to=2026-11-30T00%3A00%3A00Z",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn 推し量りは変更障害率に入り_候補と取り消しが効く() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/castlist",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/castlist", "recordingSince": "2026-12-01T00:00:00Z"}),
    )
    .await;
    // release だけ（起こし直しの記録が無い）: v2.0.0・v2.0.1（記し始める前の直しのバージョン）。
    app.send(
        Method::POST,
        "/api/repos/uraitakahito/castlist/releases",
        Some(json!({"releases": [
            {"tag": "v2.0.0", "sha": SHA1, "publishedAt": "2026-11-24T00:00:00Z"},
            {"tag": "v2.0.1", "sha": SHA2, "publishedAt": "2026-11-24T03:00:00Z"}
        ]})),
    )
    .await;
    let window = "from=2026-11-23T00%3A00%3A00Z&to=2026-12-14T00%3A00%3A00Z";
    let (_, value) = app
        .send(Method::GET, &format!("/api/metrics?{window}"), None)
        .await;
    let t = &value["repos"][0]["total"];
    assert_eq!(t["deployments"], 2, "推し量りのデプロイ 2");
    assert_eq!(t["failedDeployments"], 1);
    assert_eq!(t["inferredFailedDeployments"], 1);
    assert!(
        t.get("recoveryMedianHours").is_none(),
        "既定では復元時間に混ぜない"
    );
    let (_, with) = app
        .send(
            Method::GET,
            &format!("/api/metrics?{window}&withInferred=true"),
            None,
        )
        .await;
    assert_eq!(with["repos"][0]["total"]["recoveryMedianHours"], 3.0);
    let (_, recorded) = app
        .send(
            Method::GET,
            &format!("/api/metrics?{window}&recordedOnly=true"),
            None,
        )
        .await;
    assert_eq!(recorded["repos"][0]["total"]["deployments"], 0);
    let (status, _) = app
        .send(
            Method::GET,
            &format!("/api/metrics?{window}&recordedOnly=true&withInferred=true"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 記し始めた後: v2.0.2（直しのバージョン）を起こしたが、障害を記していない → 候補。
    app.deploy("c-1", json!({"repo": "uraitakahito/castlist", "version": "v2.0.1", "startedAt": "2026-12-02T00:00:00Z", "source": "cli"})).await;
    app.deploy("c-2", json!({"repo": "uraitakahito/castlist", "version": "v2.0.2", "startedAt": "2026-12-03T00:00:00Z", "source": "cli"})).await;
    let (_, gaps) = app.send(Method::GET, "/api/gaps", None).await;
    let g = &gaps["gaps"][0];
    assert_eq!(g["kind"], "fix-without-incident", "{gaps}");
    assert_eq!(g["what"], "v2.0.2");
    assert_eq!(g["previousVersion"], "v2.0.1");

    // 間違えたデプロイを取り消すと、候補からも数からも消える。2 度目は 409、無い物は 404。
    let (status, _) = app
        .send(
            Method::POST,
            "/api/deployments/c-2/void",
            Some(json!({"reason": "打ち違え"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, gaps) = app.send(Method::GET, "/api/gaps", None).await;
    assert_eq!(gaps["gaps"].as_array().unwrap().len(), 0, "{gaps}");
    let (status, _) = app
        .send(
            Method::POST,
            "/api/deployments/c-2/void",
            Some(json!({"reason": "2 度目"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app
        .send(
            Method::POST,
            "/api/deployments/none/void",
            Some(json!({"reason": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, list) = app
        .send(
            Method::GET,
            "/api/deployments?repo=uraitakahito/castlist",
            None,
        )
        .await;
    assert_eq!(list["deployments"].as_array().unwrap().len(), 1);

    // 障害の取り消し。
    let (_, v) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/castlist", "title": "違う repo だった"})),
        )
        .await;
    let n = v["incident"]["number"].as_i64().unwrap();
    let (status, _) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{n}/void"),
            Some(json!({"reason": "違う repo"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = app.send(Method::GET, "/api/incidents", None).await;
    assert_eq!(list["incidents"].as_array().unwrap().len(), 0);
    let (status, _) = app
        .send(
            Method::POST,
            &format!("/api/incidents/{n}/close"),
            Some(json!({})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "取り消した障害は閉じられない"
    );
}

#[tokio::test]
async fn 取り消したバージョンは推し量りで生き返らず_記し始めた後の_release_は推し量らない() {
    let app = App::new().await;
    // recordingSince を書かない: 記し始めた時は、repo を初めて足した時（今）。
    app.add_repo(
        "uraitakahito/callboard",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/callboard"}),
    )
    .await;
    app.send(
        Method::POST,
        "/api/repos/uraitakahito/callboard/releases",
        Some(json!({"releases": [
            {"tag": "v1.0.0", "sha": SHA1, "publishedAt": "2026-11-01T00:00:00Z"},
            {"tag": "v1.1.0", "sha": SHA2, "publishedAt": "2027-06-01T00:00:00Z"}
        ]})),
    )
    .await;
    app.deploy(
        "r-1",
        json!({"repo": "uraitakahito/callboard", "version": "v1.0.0", "startedAt": "2026-11-02T00:00:00Z", "source": "roster"}),
    )
    .await;
    app.send(
        Method::POST,
        "/api/deployments/r-1/void",
        Some(json!({"reason": "打ち違え"})),
    )
    .await;
    let (_, v) = app
        .send(
            Method::GET,
            "/api/metrics?from=2026-10-26T00%3A00%3A00Z&to=2027-06-07T00%3A00%3A00Z",
            None,
        )
        .await;
    assert_eq!(
        v["repos"][0]["total"]["deployments"], 0,
        "取り消した v1.0.0 は release から生き返らない。v1.1.0 は記し始めた後: {v}"
    );

    // 取り消した障害の送り直しの印は 409。
    let body = json!({"repo": "uraitakahito/callboard", "title": "x", "clientToken": "cli-void-1"});
    let (_, opened) = app
        .send(Method::POST, "/api/incidents", Some(body.clone()))
        .await;
    let n = opened["incident"]["number"].as_i64().unwrap();
    app.send(
        Method::POST,
        &format!("/api/incidents/{n}/void"),
        Some(json!({"reason": "x"})),
    )
    .await;
    let (status, value) = app.send(Method::POST, "/api/incidents", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{value}");
}

#[tokio::test]
async fn digest_だけのデプロイは送られたバージョンで数え_同じバージョンの_release_を推し量らない() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/authzdesk",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/authzdesk"}),
    )
    .await;
    // 記し始める前（repo を足した今より前）に出た release。
    app.send(
        Method::POST,
        "/api/repos/uraitakahito/authzdesk/releases",
        Some(json!({"releases": [
            {"tag": "v0.1.0", "sha": SHA1, "publishedAt": "2026-11-01T00:00:00Z"}
        ]})),
    )
    .await;
    app.deploy(
        "r-d",
        json!({"imageRef": format!("ghcr.io/uraitakahito/authzdesk@{DIGEST}"), "startedAt": "2026-11-02T00:00:00Z", "source": "roster"}),
    )
    .await;
    let metrics = "/api/metrics?from=2026-10-26T00%3A00%3A00Z&to=2026-11-09T00%3A00%3A00Z";
    let (_, before) = app.send(Method::GET, metrics, None).await;
    assert_eq!(
        before["repos"][0]["total"]["deployments"], 2,
        "バージョンを送る前は、digest の記録と release の推し量りが重なる: {before}"
    );

    let (status, put) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/authzdesk/image-versions",
            Some(json!({"versions": [{"digest": DIGEST, "version": "v0.1.0"}]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{put}");
    assert_eq!(put, json!({"added": 1, "known": 0, "conflicts": 0}));
    let (_, again) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/authzdesk/image-versions",
            Some(json!({"versions": [{"digest": DIGEST, "version": "v0.1.0"}, {"digest": DIGEST, "version": "v0.2.0"}]})),
        )
        .await;
    assert_eq!(
        again,
        json!({"added": 0, "known": 1, "conflicts": 1}),
        "同じ物は 1 件・違うバージョンは前の物を残す"
    );

    let (_, after) = app.send(Method::GET, metrics, None).await;
    assert_eq!(
        after["repos"][0]["total"]["deployments"], 1,
        "送ったバージョンで見ると、v0.1.0 は記録があるので推し量らない: {after}"
    );
    let (_, list) = app
        .send(
            Method::GET,
            "/api/deployments?repo=uraitakahito/authzdesk",
            None,
        )
        .await;
    assert_eq!(
        list["deployments"][0]["version"], "v0.1.0",
        "一覧も送ったバージョンで見せる: {list}"
    );

    // バージョンは core で読む: 頭の v の無いバージョンは v を付けて残し、core の読めないバージョンは断る。
    const OTHER: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000001";
    let (status, _) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/authzdesk/image-versions",
            Some(json!({"versions": [{"digest": OTHER, "version": "01.2.3"}]})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "core の読めないバージョン");
    let (_, plain) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/authzdesk/image-versions",
            Some(json!({"versions": [{"digest": OTHER, "version": "0.3.0"}, {"digest": OTHER, "version": "v0.3.0"}]})),
        )
        .await;
    assert_eq!(
        plain,
        json!({"added": 1, "known": 1, "conflicts": 0}),
        "0.3.0 と v0.3.0 は同じバージョン"
    );

    let (status, _) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/nothing/image-versions",
            Some(json!({"versions": []})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn 障害でないと記した直しのバージョンは候補から外れ_デプロイと数は変わらない() {
    let app = App::new().await;
    app.add_repo(
        "uraitakahito/castlist",
        json!({"deployFrom": "container", "image": "ghcr.io/uraitakahito/castlist", "recordingSince": "2026-12-01T00:00:00Z"}),
    )
    .await;
    app.deploy("c-1", json!({"repo": "uraitakahito/castlist", "version": "v2.1.0", "startedAt": "2026-12-02T00:00:00Z", "source": "cli"})).await;
    app.deploy("c-2", json!({"repo": "uraitakahito/castlist", "version": "v2.1.1", "startedAt": "2026-12-03T00:00:00Z", "source": "cli"})).await;
    let metrics = "/api/metrics?from=2026-11-30T00%3A00%3A00Z&to=2026-12-07T00%3A00%3A00Z";
    let (_, before) = app.send(Method::GET, metrics, None).await;
    let (_, gaps) = app.send(Method::GET, "/api/gaps", None).await;
    assert_eq!(gaps["gaps"][0]["what"], "v2.1.1", "{gaps}");

    // バージョンは頭の v が無くても同じバージョン。
    let (status, _) = app
        .send(
            Method::POST,
            "/api/repos/uraitakahito/castlist/dismissed-versions",
            Some(json!({"version": "2.1.1", "reason": "見た目の直しで、障害でない"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, gaps) = app.send(Method::GET, "/api/gaps", None).await;
    assert_eq!(gaps["gaps"].as_array().unwrap().len(), 0, "{gaps}");
    let (_, after) = app.send(Method::GET, metrics, None).await;
    assert_eq!(before, after, "数は変えない");
    let (_, list) = app
        .send(
            Method::GET,
            "/api/deployments?repo=uraitakahito/castlist",
            None,
        )
        .await;
    assert_eq!(list["deployments"].as_array().unwrap().len(), 2, "{list}");

    // 2 度目は 409。デプロイの無いバージョン・無い repo は 404。読めないバージョンは 400。
    for (repo, version, want) in [
        ("castlist", "v2.1.1", StatusCode::CONFLICT),
        ("castlist", "v2.1.9", StatusCode::NOT_FOUND),
        ("pagetray", "v2.1.1", StatusCode::NOT_FOUND),
        ("castlist", "02.1.1", StatusCode::BAD_REQUEST),
    ] {
        let (status, body) = app
            .send(
                Method::POST,
                &format!("/api/repos/uraitakahito/{repo}/dismissed-versions"),
                Some(json!({"version": version, "reason": "訳"})),
            )
            .await;
        assert_eq!(status, want, "{repo} {version}: {body}");
    }

    // 後から障害と分かれば、障害を記せば数に入る（外したのは候補だけ）。
    let (status, _) = app
        .send(
            Method::POST,
            "/api/incidents",
            Some(json!({"repo": "uraitakahito/castlist", "title": "後から分かった", "version": "v2.1.0", "startedAt": "2026-12-02T12:00:00Z"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, later) = app.send(Method::GET, metrics, None).await;
    assert_eq!(
        later["repos"][0]["total"]["failedDeployments"], 1,
        "{later}"
    );
}
