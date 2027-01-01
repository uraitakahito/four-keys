//! four-keys の数え方の純粋な計算。DB も網も持たず、渡された行から数を出す。
//!
//! 今あるのは、バージョンの読み（[`version`]）・image の参照の分け方（[`image`]）・障害の結び方（[`incident`]）・
//! 変更の課題の Key の読み（[`change`]）。
//! 4 つの数・推し量り・記し忘れの候補は、後の段で足す。

pub mod change;
pub mod image;
pub mod incident;
pub mod infer;
pub mod metrics;
pub mod version;
