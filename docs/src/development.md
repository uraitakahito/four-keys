# 開発

## 道具

- Rust は `rust-toolchain.toml` の版（rustup が入れる）。
- 本は mdBook（`mdbook build docs`）。

## 確かめ

| 確かめ | 命令 | どこで流すか |
|---|---|---|
| 書き方 | `cargo fmt --all --check` | push の前（roster push）と CI |
| lint | `cargo clippy --locked --all-targets -- -D warnings` | push の前と CI |
| 試験 | `cargo test --locked` | push の前と CI |
| 本 | `mdbook build docs` | push の前と CI |
| 弱点と license | `cargo deny check advisories licenses` | CI（PR ごとと週に 1 度） |

push の前に流す物は `.claude/roles/config.jsonc` の `push` の欄に書く。

## crate

| crate | 中身 |
|---|---|
| `crates/core`（`four_keys_core`） | 数え方の純粋な計算。DB も網も持たない |

server・CLI・Smithy から作る骨は、後の段で足す。

## 作る段

| 段 | 中身 |
|---|---|
| 1 | 骨（workspace・CI・本・roster の設定） |
| 2 | Smithy の定義と、そこから作る骨 |
| 3 | 表と受ける API |
| 4 | CLI（`repo`・`deploy`・`incident`） |
| 5 | GitHub と git の履歴の取り込み（`sync`・`init`） |
| 6 | 4 つの数（`report`） |
| 7 | 推し量りと記し忘れの候補（`gaps`） |
| 8 | container と release |
