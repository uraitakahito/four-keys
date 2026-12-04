# 変えたこと

版ごとに、API（定義は `model/`）と DB の移行（`crates/server/migrations/`）が変わったかを書く。release の workflow は、tag の版の節（`## <版>`）が無いと何も出さない（`ci/check-release-version.sh`）。出した移行の file は替えない（`ci/check-migrations.sh`）。

## 0.2.0

API に `DismissGap`（`POST /api/repos/{owner}/{name}/dismissed-versions`。直しの版を障害でないと記す）を足し、DB の移行 `0005_dismissed_versions.sql`（足すだけの表 dismissed_versions）を足した（前の版へは戻せない）。CLI に `four-keys dismiss <repo> <版> '<訳>'` を足し、`four-keys gaps` の直しの版の候補に、その 1 行を出す。障害でないと記した版は、記し忘れの候補（`ListGaps`）から外れる。デプロイの数・リードタイム・変更障害率・復元時間は変えない（AI-55）。image の smoke の「出した版の volume を読む」段を v0.1.2 にした。機能を足す版なので、版は 2 つ目の数を上げた（3 つ目を上げると、four-keys の起こし自体が直しの版として記し忘れの候補になる。review-28）。image は `ghcr.io/uraitakahito/four-keys:v0.2.0`。

## 0.1.2

API に `PutImageVersions`（digest の版を足す）を足し、DB の移行 `0004_image_versions.sql`（足すだけの表 image_versions）を足した（前の版へは戻せない）。CLI の `four-keys sync` が、digest だけで起こしたデプロイの版を ghcr の packages の tag から読んで server に送り、server は数・推し量り・候補・一覧でその版を引く（`gh` の token に `read:packages` が要る。#10）。server の log に色の制御字（ANSI）を付けない（container の log を grep で読むため）。image の smoke の「出した版の volume を読む」段を v0.1.1 にした。image は `ghcr.io/uraitakahito/four-keys:v0.1.2`。

## 0.1.1

API と DB の移行は 0.1.0 と同じ。定義（`model/model/four-keys.smithy`）の GetHealth の試験の例の id を `FourKeysGetHealthRequest`・`FourKeysGetHealthResponse` にした（roster の `cli/gen` は、ほかの repo の定義と 1 度に build するので、castlist の `GetHealthResponse` と重なって落ちた。AI-55 の段 9）。image の smoke に、v0.1.0 が書いた volume をこの版で開いて読む段を足した。image は `ghcr.io/uraitakahito/four-keys:v0.1.1`。

## 0.1.0

初めの版。image は `ghcr.io/uraitakahito/four-keys:v0.1.0`（arm64）。DB の移行は `0001_init.sql`・`0002_ingest.sql`・`0003_voids.sql`。

- 骨を置いた: workspace・数え方の crate（`four_keys_core`。今は版の読みだけ）・CI・docs の本・roster の設定（AI-55 の段 1）。
- API の定義（Smithy）を置き、server の骨（`four_keys_sdk`）と呼ぶ側の crate（`four_keys_client`）を作った。操作は repo・デプロイ・障害（AI-55 の段 2）。
- server を置いた: repo・デプロイ・障害を SQLite の足すだけの表に残し、障害を壊したデプロイと終わりに結んで返す。障害を開く時の送り直しの印（`clientToken`）で、打ち直しても 1 件にする（AI-55 の段 3）。
- CLI `four-keys` を置いた: `repo add|list`・`deploy`・`incident open|close|list`。`--at` は手元の時差で読める（AI-55 の段 4）。
- 取り込みを置いた: `four-keys init --since`・`sync` が、GitHub（`gh api`）と手元の bare clone から、merge した変更・release・デプロイの間の commit を server に送る。merge・release を数える repo は、そのデプロイも送る。server に取り込みの操作（PutChanges・PutReleases・PutDeploymentCommits・PutSyncRun・GetSyncState）と表を足した。CLI の送り直しの 1 度の上限を 6 秒にした（AI-55 の段 5）。
- 4 つの数を置いた: `GET /api/metrics`（repo ごと・週ごと・窓の全体・DORA 2023 の段）・`GET /api/changes`（変更ごとのリードタイムと 4 区間・課題の Key）・`four-keys report`（AI-55 の段 6）。
- 推し量り・記し忘れの候補・取り消しを置いた: 起こし直しの記録が無い release を推し量りのデプロイに、記し始める前の直しの版を推し量りの障害にする（変更障害率に入れ、復元時間には既定で入れない。`recordedOnly`・`withInferred`）。`GET /api/gaps`・`four-keys gaps`（直しの版で障害に結ばれていない・7 日を過ぎて閉じていない・版の読めないデプロイ）。`four-keys void incident|deployment`（行を消さずに取り消す）（AI-55 の段 7）。
- container と release を置いた: `Containerfile`（空の image に `/four-keys-server`・空の `/data`・許しの文の `/licenses` だけ）・CI の job `image`（中身の一覧・設定・秘密の走査・動くか）・release の workflow（確かめてから `ghcr.io` に置き、本を GitHub Pages に出す）・出した移行の file を替えていないかの確かめ（`ci/check-migrations.sh`）・[動かす](docs/src/run.md) と [release を出す](docs/src/release.md)（AI-55 の段 8）。
