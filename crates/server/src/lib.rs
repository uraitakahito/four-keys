//! four-keys の server。
//!
//! 定義（model/）から作った骨（crates/four-keys-sdk/）に処理（handler）を入れ、守りの層（[`guard`]）を前に掛ける。
//! 画面は持たない（four-keys-view が API を読んで描く）。
pub mod db;
mod deployments;
mod errors;
mod generated;
mod guard;
mod incidents;
mod ingest;
mod metrics;
mod repos;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::middleware;
use four_keys_sdk::error::GetHealthError;
use four_keys_sdk::output::GetHealthOutput;
use four_keys_sdk::{FourKeys, FourKeysConfig};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::db::Db;
use crate::generated::Generated;

/// 1 つの問い合わせにかけてよい長さ。過ぎれば 503 `Unavailable` で返す。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// 本文の上限（2 MiB）。超えれば 413 `PayloadTooLarge` で返す。
pub const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// 動かす Router（時間切れは既定）。
pub fn app(db: Arc<Db>) -> Router {
    app_with(db, REQUEST_TIMEOUT)
}

/// 動かす Router。DB は、どの handler も同じ物を使う。
pub fn app_with(db: Arc<Db>, timeout: Duration) -> Router {
    let generated = FourKeys::builder(FourKeysConfig::builder().build())
        .get_health(get_health)
        .put_repo({
            let db = db.clone();
            move |input| repos::put_repo(db.clone(), input)
        })
        .list_repos({
            let db = db.clone();
            move |input| repos::list_repos(db.clone(), input)
        })
        .put_deployment({
            let db = db.clone();
            move |input| deployments::put_deployment(db.clone(), input)
        })
        .list_deployments({
            let db = db.clone();
            move |input| deployments::list_deployments(db.clone(), input)
        })
        .open_incident({
            let db = db.clone();
            move |input| incidents::open_incident(db.clone(), input)
        })
        .close_incident({
            let db = db.clone();
            move |input| incidents::close_incident(db.clone(), input)
        })
        .list_incidents({
            let db = db.clone();
            move |input| incidents::list_incidents(db.clone(), input)
        })
        .put_changes({
            let db = db.clone();
            move |input| ingest::put_changes(db.clone(), input)
        })
        .put_releases({
            let db = db.clone();
            move |input| ingest::put_releases(db.clone(), input)
        })
        .put_image_versions({
            let db = db.clone();
            move |input| ingest::put_image_versions(db.clone(), input)
        })
        .put_deployment_commits({
            let db = db.clone();
            move |input| ingest::put_deployment_commits(db.clone(), input)
        })
        .put_sync_run({
            let db = db.clone();
            move |input| ingest::put_sync_run(db.clone(), input)
        })
        .get_sync_state({
            let db = db.clone();
            move |input| ingest::get_sync_state(db.clone(), input)
        })
        .get_metrics({
            let db = db.clone();
            move |input| metrics::get_metrics(db.clone(), input)
        })
        .list_changes({
            let db = db.clone();
            move |input| metrics::list_changes(db.clone(), input)
        })
        .list_gaps({
            let db = db.clone();
            move |input| metrics::list_gaps(db.clone(), input)
        })
        .void_incident({
            let db = db.clone();
            move |input| incidents::void_incident(db.clone(), input)
        })
        .void_deployment({
            let db = db.clone();
            move |input| deployments::void_deployment(db.clone(), input)
        })
        .dismiss_gap({
            let db = db.clone();
            move |input| metrics::dismiss_gap(db.clone(), input)
        })
        .build()
        .expect("どの操作にも handler がある");
    Router::new()
        .fallback_service(Generated::new(generated))
        .layer(middleware::from_fn(guard::limit))
        .layer(middleware::from_fn_with_state(timeout, guard::timeout))
        .layer(middleware::from_fn(guard::guard))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(DefaultOnResponse::new().level(Level::INFO)),
        )
        // 一番外に置く。guard が断った答えにも付く。
        .layer(middleware::from_fn(guard::stamp))
}

async fn get_health(
    _input: four_keys_sdk::input::GetHealthInput,
) -> Result<GetHealthOutput, GetHealthError> {
    Ok(GetHealthOutput {
        status: "ok".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        now: aws_smithy_types::DateTime::from(std::time::SystemTime::now()),
    })
}

/// DB の字の時刻を、答えの時刻にする。読めなければ、その訳。
fn datetime(s: &str) -> Result<aws_smithy_types::DateTime, String> {
    OffsetDateTime::parse(s, &Rfc3339)
        .ok()
        .and_then(|t| aws_smithy_types::DateTime::from_nanos(t.unix_timestamp_nanos()).ok())
        .ok_or_else(|| format!("DB の時刻を読めない: {s}"))
}

/// 空かもしれない DB の字の時刻を、答えの時刻にする。
fn datetime_opt(s: Option<&str>) -> Result<Option<aws_smithy_types::DateTime>, String> {
    s.map(datetime).transpose()
}

/// 送られた時刻を、DB に残す字（UTC・ミリ秒まで・24 字）にする。年が 4 桁に収まらなければ、その訳。
fn stored_time(name: &str, t: &aws_smithy_types::DateTime) -> Result<String, String> {
    OffsetDateTime::from_unix_timestamp_nanos(t.as_nanos())
        .ok()
        .filter(|t| (0..=9999).contains(&t.year()))
        .map(db::stamp)
        .ok_or_else(|| format!("{name} の時刻が扱える幅（0〜9999 年）の外"))
}

/// バージョンを `v` 付きの形にそろえる。core が読めないバージョン（定義の pattern は通るが、頭に 0 の付いた数など）は断る
/// （受けると、並べられず、直しのバージョンの判じにも乗らないため）。
fn normalized(version: Option<&str>) -> Result<Option<String>, String> {
    version
        .map(|v| {
            four_keys_core::version::Version::parse(v)
                .map(|p| format!("v{p}"))
                .ok_or_else(|| format!("バージョンを読めない（semver の x.y.z の形にする）: {v}"))
        })
        .transpose()
}
