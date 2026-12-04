//! 操作に共通の誤りの作り方。
use axum::http::{HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};
use four_keys_sdk::error::{
    CloseIncidentError, Conflict, DismissGapError, GetMetricsError, GetSyncStateError,
    InternalError, ListChangesError, ListDeploymentsError, ListGapsError, ListIncidentsError,
    ListReposError, NotFound, OpenIncidentError, PutChangesError, PutDeploymentCommitsError,
    PutDeploymentError, PutImageVersionsError, PutReleasesError, PutRepoError, PutSyncRunError,
    Unavailable, ValidationException, VoidDeploymentError, VoidIncidentError,
};

use crate::db::WriteError;

/// server の中の失敗（DB の誤りなど）。訳は記録に書き、答えは決まった字にする（中の誤りの字を外に出さない）。
pub fn internal(operation: &str, error: &dyn std::fmt::Display) -> InternalError {
    tracing::error!(operation, %error, "internal failure");
    InternalError {
        message: "server の中で失敗した".to_owned(),
    }
}

/// 生成した層の外（守りの層）で返す誤りの答え。生成した層の誤りと同じ restJson1 の形にする:
/// header `X-Amzn-Errortype` に定義の型の名（`kind`）、本文は JSON の `{"message":…}`。
pub fn reply(status: StatusCode, kind: &'static str, message: &str) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json"),
            (HeaderName::from_static("x-amzn-errortype"), kind),
        ],
        serde_json::json!({ "message": message }).to_string(),
    )
        .into_response()
}

/// 操作の失敗。どの操作の誤りにも直せる（その操作に無い型は、中の失敗にする）。
#[derive(Debug)]
pub enum Failure {
    /// 中身の誤り（400）。
    Invalid(String),
    /// 名指した物が無い（404）。
    NotFound(String),
    /// 同じ id で違う中身など（409）。
    Conflict(String),
    /// 混んでいる（503）。
    Busy,
    /// 中の失敗（500。訳はもう記録に書いた）。
    Internal(InternalError),
}

impl Failure {
    /// 読む時の DB の誤り。接続を待ちきれなければ混んでいる、ほかは中の失敗。
    pub fn db(operation: &str, error: sqlx::Error) -> Self {
        match error {
            sqlx::Error::PoolTimedOut => Failure::Busy,
            error => Failure::Internal(internal(operation, &error)),
        }
    }

    /// 書けない訳。
    pub fn write(operation: &str, error: WriteError) -> Self {
        match error {
            WriteError::Busy => Failure::Busy,
            WriteError::NotFound(message) => Failure::NotFound(message),
            WriteError::Conflict(message) => Failure::Conflict(message),
            WriteError::Invalid(message) => Failure::Invalid(message),
            WriteError::Db(e) => Failure::Internal(internal(operation, &e)),
        }
    }

    /// 残っている行を答えの形に直せない（中の失敗）。
    pub fn data(operation: &str, error: &dyn std::fmt::Display) -> Self {
        Failure::Internal(internal(operation, error))
    }
}

fn busy() -> Unavailable {
    Unavailable {
        message: "混んでいる。少し待ってから送り直す".to_owned(),
    }
}

fn validation(message: String) -> ValidationException {
    ValidationException {
        message,
        field_list: None,
    }
}

/// その操作に無い誤りの型を、中の失敗にする（handler の書き違い。記録に残す）。
fn not_in(operation: &str, kind: &str, message: &str) -> InternalError {
    internal(
        operation,
        &format!("{kind} はこの操作の誤りに無い: {message}"),
    )
}

/// 誤りの型ごとに、その操作が持つか（持たなければ中の失敗）を書いて From を作る。
macro_rules! from_failure {
    ($error:ident: $($kind:ident),*) => {
        impl From<Failure> for $error {
            #[allow(unreachable_patterns)]
            fn from(failure: Failure) -> Self {
                match failure {
                    $(from_failure!(@pat $kind message) => from_failure!(@make $error $kind message),)*
                    Failure::Busy => $error::Unavailable(busy()),
                    Failure::Internal(e) => $error::InternalError(e),
                    Failure::Invalid(m) => $error::InternalError(not_in(stringify!($error), "ValidationException", &m)),
                    Failure::NotFound(m) => $error::InternalError(not_in(stringify!($error), "NotFound", &m)),
                    Failure::Conflict(m) => $error::InternalError(not_in(stringify!($error), "Conflict", &m)),
                }
            }
        }
    };
    (@pat Invalid $m:ident) => { Failure::Invalid($m) };
    (@pat NotFound $m:ident) => { Failure::NotFound($m) };
    (@pat Conflict $m:ident) => { Failure::Conflict($m) };
    (@make $error:ident Invalid $m:ident) => { $error::ValidationException(validation($m)) };
    (@make $error:ident NotFound $m:ident) => { $error::NotFound(NotFound { message: $m }) };
    (@make $error:ident Conflict $m:ident) => { $error::Conflict(Conflict { message: $m }) };
}

from_failure!(PutRepoError: Invalid);
from_failure!(ListReposError:);
from_failure!(PutDeploymentError: Invalid, NotFound, Conflict);
from_failure!(ListDeploymentsError: Invalid, NotFound);
from_failure!(OpenIncidentError: Invalid, NotFound, Conflict);
from_failure!(CloseIncidentError: Invalid, NotFound, Conflict);
from_failure!(ListIncidentsError: Invalid, NotFound);
from_failure!(PutChangesError: Invalid, NotFound);
from_failure!(PutReleasesError: Invalid, NotFound);
from_failure!(PutImageVersionsError: Invalid, NotFound);
from_failure!(PutDeploymentCommitsError: Invalid, NotFound);
from_failure!(PutSyncRunError: Invalid, NotFound);
from_failure!(GetSyncStateError: Invalid, NotFound);
from_failure!(GetMetricsError: Invalid, NotFound);
from_failure!(ListChangesError: Invalid, NotFound);
from_failure!(ListGapsError: Invalid, NotFound);
from_failure!(VoidIncidentError: Invalid, NotFound, Conflict);
from_failure!(VoidDeploymentError: Invalid, NotFound, Conflict);
from_failure!(DismissGapError: Invalid, NotFound, Conflict);
