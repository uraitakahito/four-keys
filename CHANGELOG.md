# 変えたこと

バージョンごとに、API（定義は `model/`）と DB の移行（`crates/server/migrations/`）が変わったかを書く。release の workflow は、tag のバージョンの節（`## <バージョン>`）が無いと何も出さない（`ci/check-release-version.sh`）。出した移行の file は替えない（`ci/check-migrations.sh`）。

## 0.3.1

変更（PR）の課題の Key の読みに、roster のローカルの課題の Key（`local-12`。roster が local-issues に作る）を足した（t-ga44）。API の形と DB の移行は 0.3.0 と同じ。

- branch の頭が `local-12` なら、大文字にせずそのまま Key にする（0.3.0 までは `LOCAL-12` と Jira の Key に読んでいた）。題の中の `local-12` も、Jira の Key・`t-x7k2` が無い時の手がかりに読む（`crates/core/src/change.rs`）。`local-` に続く数が 0 で始まる物はローカルの課題の Key と読まない（branch の頭なら、今までどおり大文字にして Jira の形で読む）。
- 試験: `local-12/impl`・題の `local-7`・題で Jira の Key が先・`local-x`。
- `crates/core/src/change.rs` の頭の注「AI の使用量と変更を結べるように持つ」を、定義の `issueKey` の説明（ほかの道具が変更と課題を結ぶ）に合わせた（heptascope は 0.17.0 から four-keys を読まない）。

## 0.3.0

本に「API」の頁を足した（https://uraitakahito.github.io/four-keys/api-reference/ 。定義から作った OpenAPI を Redoc で描く）。server の振る舞いと DB の移行は 0.2.1 と同じ。

- 定義（`model/model/four-keys.smithy`）に、server が前から返していた値の誤りの 400（`ValidationException`）を、返す操作ごとに書いた。`four_keys_client` は、その答えを型の付いた誤り（`ValidationException`。誤った値の欄の一覧を持つ）として読む。操作を「測る repo」「デプロイ」「障害」などの分類に分け、server と操作の説明を書き足した。
- `ci/gen.sh` が、定義から OpenAPI 3.1（`four-keys.openapi.json`）も作る。400 の書き漏らしは `ci/check-api-errors.sh` が、頁に操作がみな出るかは `ci/docs-api-check.sh`（headless の Chrome で開く）が見る。
- image の smoke の「出した版の volume を読む」段を v0.2.1 にした。
- release の workflow は、同じ tag の image が ghcr.io に無いと確かに分かった時だけ置く（`ci/check-image-absent.sh`。あるか無いかを聞けない時も、何も置かずに止まる）。
- build の段の Rust の image を、同じ digest のまま ECR Public から取る。cargo-deny は release の binary を checksum で固めて置く。
- CI の job に時間の上限（`timeout-minutes`）を付けた。
- 本の「DB の作り」の頁を、操作できる ERD と表ごとの解説（目次の「作る」の終わり）に替えた。前の `db.html` は ERD へ送る。本の字を直した（使う人向けの頁から roster の名を外す・「版」を「バージョン」にそろえる、など）。

API の答えに型が足されたので、版は 2 つ目の数を上げた。image は `ghcr.io/uraitakahito/four-keys:v0.3.0`。

## 0.2.1

API と DB の移行は 0.2.0 と同じ（定義の `model/model/four-keys.smithy` は注だけを替え、`four_keys_sdk`・`four_keys_client` も注だけが変わった）。依存の serde・serde_core・serde_derive を 1.0.230、serde_json を 1.0.157 に上げた（serde 1.0.229 の yanked と、serde_json の RUSTSEC-2026-0649・RUSTSEC-2026-0650・RUSTSEC-2026-0659 の直し）。docs・注・CI の字の、コンピューターを指す「機械」を「環境」「host」「OS・CPU」「platform」に替えた。直しの版なので、版は 3 つ目の数を上げた。image は `ghcr.io/uraitakahito/four-keys:v0.2.1`。

- CI の `ci/gen.sh` が、Smithy の CLI の zip を CI で `GITHUB_TOKEN` を付けて releases API から取り、Maven の物を Google の Maven Central のミラーから先に取って、取れない時だけ Maven Central に聞く（`model/smithy-build.json` の `maven.repositories`。lock も作り直した）。Smithy の cache を同じ版の前の物から戻し、release の答えを読み損ねた時・Maven Central の問い合わせが落ちた時も NG の行を出す。
- roster setup が、host を起こし直した後に止まっている four-keys を起こして healthz で確かめる宣言と、動いている版を tag と比べる宣言を `.claude/roles/config.jsonc` に足した。
- [開発](docs/src/development.md) の「main を守る決まり」を、素通り無しの ruleset に合わせ、急ぎの手を書いた。

## 0.2.0

API に `DismissGap`（`POST /api/repos/{owner}/{name}/dismissed-versions`。直しの版を障害でないと記す）を足し、DB の移行 `0005_dismissed_versions.sql`（足すだけの表 dismissed_versions）を足した（前の版へは戻せない）。CLI に `four-keys dismiss <repo> <版> '<訳>'` を足し、`four-keys gaps` の直しの版の候補に、その 1 行を出す。障害でないと記した版は、記し忘れの候補（`ListGaps`）から外れる。デプロイの数・リードタイム・変更障害率・復元時間は変えない。image の smoke の「出した版の volume を読む」段を v0.1.2 にした。機能を足す版なので、版は 2 つ目の数を上げた（3 つ目を上げると、four-keys の起こし自体が直しの版として記し忘れの候補になる）。image は `ghcr.io/uraitakahito/four-keys:v0.2.0`。

## 0.1.2

API に `PutImageVersions`（digest の版を足す）を足し、DB の移行 `0004_image_versions.sql`（足すだけの表 image_versions）を足した（前の版へは戻せない）。CLI の `four-keys sync` が、digest だけで起こしたデプロイの版を ghcr の packages の tag から読んで server に送り、server は数・推し量り・候補・一覧でその版を引く（`gh` の token に `read:packages` が要る。#10）。server の log に色の制御字（ANSI）を付けない（container の log を grep で読むため）。image の smoke の「出した版の volume を読む」段を v0.1.1 にした。image は `ghcr.io/uraitakahito/four-keys:v0.1.2`。

## 0.1.1

API と DB の移行は 0.1.0 と同じ。定義（`model/model/four-keys.smithy`）の GetHealth の試験の例の id を `FourKeysGetHealthRequest`・`FourKeysGetHealthResponse` にした（roster の `cli/gen` は、ほかの repo の定義と 1 度に build するので、castlist の `GetHealthResponse` と重なって落ちた）。image の smoke に、v0.1.0 が書いた volume をこの版で開いて読む段を足した。image は `ghcr.io/uraitakahito/four-keys:v0.1.1`。

## 0.1.0

初めの版。image は `ghcr.io/uraitakahito/four-keys:v0.1.0`（arm64）。DB の移行は `0001_init.sql`・`0002_ingest.sql`・`0003_voids.sql`。

- 骨を置いた: workspace・数え方の crate（`four_keys_core`。今は版の読みだけ）・CI・docs の本・roster の設定。
- API の定義（Smithy）を置き、server の骨（`four_keys_sdk`）と呼ぶ側の crate（`four_keys_client`）を作った。操作は repo・デプロイ・障害。
- server を置いた: repo・デプロイ・障害を SQLite の足すだけの表に残し、障害を壊したデプロイと終わりに結んで返す。障害を開く時の送り直しの印（`clientToken`）で、打ち直しても 1 件にする。
- CLI `four-keys` を置いた: `repo add|list`・`deploy`・`incident open|close|list`。`--at` は手元の時差で読める。
- 取り込みを置いた: `four-keys init --since`・`sync` が、GitHub（`gh api`）と手元の bare clone から、merge した変更・release・デプロイの間の commit を server に送る。merge・release を数える repo は、そのデプロイも送る。server に取り込みの操作（PutChanges・PutReleases・PutDeploymentCommits・PutSyncRun・GetSyncState）と表を足した。CLI の送り直しの 1 度の上限を 6 秒にした。
- 4 つの数を置いた: `GET /api/metrics`（repo ごと・週ごと・窓の全体・DORA 2023 の段）・`GET /api/changes`（変更ごとのリードタイムと 4 区間・課題の Key）・`four-keys report`。
- 推し量り・記し忘れの候補・取り消しを置いた: 起こし直しの記録が無い release を推し量りのデプロイに、記し始める前の直しの版を推し量りの障害にする（変更障害率に入れ、復元時間には既定で入れない。`recordedOnly`・`withInferred`）。`GET /api/gaps`・`four-keys gaps`（直しの版で障害に結ばれていない・7 日を過ぎて閉じていない・版の読めないデプロイ）。`four-keys void incident|deployment`（行を消さずに取り消す）。
- container と release を置いた: `Containerfile`（空の image に `/four-keys-server`・空の `/data`・許しの文の `/licenses` だけ）・CI の job `image`（中身の一覧・設定・秘密の走査・動くか）・release の workflow（確かめてから `ghcr.io` に置き、本を GitHub Pages に出す）・出した移行の file を替えていないかの確かめ（`ci/check-migrations.sh`）・[動かす](docs/src/run.md) と [release を出す](docs/src/release.md)。
