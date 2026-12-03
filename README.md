# four-keys

開発の Four Keys（デプロイの頻度・変更のリードタイム・変更障害率・復元時間）を repo ごと・週ごとに数えて SQLite に残すサーバーと CLI。画面は持たず、API と CLI だけを持つ（画面は callboard と hexascope が API を読んで描く）。

v0.1.2 を出した（image は `ghcr.io/uraitakahito/four-keys:v0.1.2`。server の log の色の字を外し、CLI の sync が digest のデプロイの版を読む版。CLI は image に入れず、手元で `cargo install` する）。変えたことは [CHANGELOG.md](CHANGELOG.md)。

- 本: https://uraitakahito.github.io/four-keys/ （release の後に出る。原文は [docs/src/](docs/src/)）
- 動かす（起こす・止めるのは DevOps Engineer 担当）と CLI の入れ方: [docs/src/run.md](docs/src/run.md)・release を出す: [docs/src/release.md](docs/src/release.md)
- 開発のしかた: [docs/src/development.md](docs/src/development.md)
- license: MIT（[LICENSE](LICENSE)）
