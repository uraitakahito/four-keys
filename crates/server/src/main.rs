//! four-keys の server を起こす binary（image の中の /four-keys-server。Containerfile）。
//! - DB の path は `FOUR_KEYS_DB`（既定 `/data/four-keys.db`）、待ち受ける所は `FOUR_KEYS_LISTEN`（既定 `0.0.0.0:8080`）。
//! - 止める合図（SIGTERM・SIGINT）で新しい問い合わせを断り、走っている物を終えてから閉じる。
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use four_keys::app;
use four_keys::db::Db;
use tokio::signal::unix::{SignalKind, signal};

#[tokio::main]
async fn main() -> ExitCode {
    if std::env::args().len() > 1 {
        eprintln!(
            "使い方: four-keys-server（引数は取らない。FOUR_KEYS_DB・FOUR_KEYS_LISTEN で決める）"
        );
        return ExitCode::from(2);
    }
    // 色の制御字は付けない（container の log を grep で読むため。端末に出すことは無い）。
    tracing_subscriber::fmt()
        .with_target(false)
        .with_ansi(false)
        .init();
    match serve().await {
        Ok(()) => {
            tracing::info!("four-keys stopped");
            ExitCode::SUCCESS
        }
        Err(e) => {
            tracing::error!("four-keys: {e}");
            ExitCode::FAILURE
        }
    }
}

/// 起きて、止める合図まで受け続ける。
async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var("FOUR_KEYS_DB").unwrap_or_else(|_| "/data/four-keys.db".to_owned());
    let listen = std::env::var("FOUR_KEYS_LISTEN").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
    // container の中では PID 1 になる。PID 1 は、受け口を作らないと止める合図を無視するので、DB を開く前に作る。
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let db = Arc::new(Db::open(Path::new(&path)).await?);
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    // 待ち受けた所を出す（port を 0 にして空いた port を取らせた時も、取れた port が読める）。
    tracing::info!(
        "four-keys {} listen={} db={}",
        env!("CARGO_PKG_VERSION"),
        listener.local_addr()?,
        path
    );
    axum::serve(listener, app(db.clone()))
        .with_graceful_shutdown(async move {
            let name = tokio::select! {
                _ = term.recv() => "SIGTERM",
                _ = int.recv() => "SIGINT",
            };
            tracing::info!("signal {name}");
        })
        .await?;
    db.close().await;
    Ok(())
}
