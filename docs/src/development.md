# 開発

## 道具

- Rust は `rust-toolchain.toml` のバージョン（rustup が入れる）。
- Rust のバージョンを上げる時は、`Containerfile` の build の段の image（`rust:<バージョン>-alpine`）の tag と digest も一緒に替える。この image は、Docker Hub でなく ECR Public（`public.ecr.aws/docker/library/rust`。Docker の公式の image の写し）から取る。ECR Public が、取り元の IP の取りの量の上限（login 無しは IP ごとに月 500 GB。GitHub の runner は IP を分け合うので、待っても直らない）で断った時だけ、CI と release は、同じ digest の物を mirror.gcr.io（`mirror.gcr.io/library/rust`。Google の Docker Hub の写し）から取り、`docker build --build-context` で `FROM` の名をそれに替える（`ci/pull-image.sh --contexts`）。digest は `docker buildx imagetools inspect public.ecr.aws/docker/library/rust:<バージョン>-alpine` の `Digest`。バージョンを上げたら、mirror.gcr.io にも同じ digest があるかを `docker buildx imagetools inspect mirror.gcr.io/library/rust:<バージョン>-alpine` で見る（無くても、ふだんの ECR Public の取りは変わらない。断られた時の予備が「在らない」で落ちるだけ）。
- CI の job `advisories` の cargo-deny は、release の binary をバージョンと checksum で固定して置く。上げる時は `.github/workflows/ci.yml` の `CARGO_DENY_VERSION` と `CARGO_DENY_SHA256` を一緒に替える（checksum は、[cargo-deny の release](https://github.com/EmbarkStudios/cargo-deny/releases) に付いている `…-x86_64-unknown-linux-musl.tar.gz.sha256` の値）。どちらも自動では上がらない（この repo は Dependabot を使っていない）。
- 本は mdBook（`ci/docs-build.sh` で作る。中で `mdbook build docs` を流し、ERROR・WARN の行が出たら落とす）。本の図は [Archify](https://github.com/tt-a1i/archify) で描く（下の「本の図を描き直す」）。「API」のページは Redoc で描く（下の「API のページ」）。
- mdBook のバージョンは `.github/workflows/docs.yml` の `MDBOOK_VERSION` と `MDBOOK_SHA256`。上げる時は、作った本の `api-reference/index.html` が Redoc のページのまま残るかを見る（mdBook は `api-reference/index.md` から作るページを、同じ名の `index.html` で上書きさせて置く。0.5.4 では残る。残らなければ `ci/docs-api-check.sh` が落とす）。

## 確かめ

| 確かめ | 命令 | どこで流すか |
|---|---|---|
| 書き方 | `cargo fmt --all --check` | push の前と CI |
| lint | `cargo clippy --locked --all-targets -- -D warnings` | push の前と CI |
| 試験 | `cargo test --locked` | push の前と CI |
| 骨の protocol&nbsp;の<wbr>試験 | `cargo test --locked -p four_keys_sdk` | CI |
| 定義と生成物が<wbr>合うか | `ci/gen.sh --check` | CI（Smithy の CLI と生成器の jar を取るので、push の前には流さない） |
| 定義が壊す形に<wbr>変わっていないか | `ci/gen.sh --diff`（tag の `model/` を取り出して比べる）・`ci/test-gen-diff.sh`（必須の項目を足す・型を替える・操作を外すを止めるか）。わざと壊す時は、同じ PR で `Cargo.toml` のバージョンの大きい数（0.x の間は 2 つ目の数）を上げる（上げていれば比べずに通す） | CI（release の tag が出てから効く） |
| 表は足すだけ | `ci/check-sql.sh`（server の source と移行の SQL に、行を書き替える・消す SQL と trigger を外す SQL が無いか）・`ci/test-check-sql.sh`（見張りが当てるか） | push の前と CI |
| 出した移行を<wbr>替えていない | `ci/check-migrations.sh`（最新の release の tag の `crates/server/migrations/` の file が今も同じ中身か。足すのはよい）・`ci/test-check-migrations.sh`（見張りが当てるか） | push の前と CI（tag を比べるので、CI は履歴をみな取る） |
| tag&nbsp;とバージョンの<wbr>突き合わせ | `ci/test-check-release-version.sh`（release の workflow が使う `ci/check-release-version.sh` の試験） | push の前と CI |
| 同じ tag の image&nbsp;が<wbr>無いかの確かめ | `ci/test-check-image-absent.sh`（release の workflow が使う `ci/check-image-absent.sh` の試験） | push の前と CI |
| 元の image の<wbr>取り直し | `ci/test-pull-image.sh`（CI の job `image` と release の workflow が使う `ci/pull-image.sh` の試験。偽の docker で、通信が切れたら取りだけをやり直すか・量の上限で断られたら mirror.gcr.io から取るか） | push の前と CI |
| 400 の書き漏れ | `ci/check-api-errors.sh`（生成した骨が値の誤りの 400 を返す操作と、OpenAPI で 400 を持つ操作が同じか）・`ci/test-check-api-errors.sh` | push の前と CI |
| 書き写した<wbr>バージョン | `ci/check-docs-version.sh`（run.md の image のバージョンが `Cargo.toml` のバージョンと同じか）・`ci/test-check-docs-version.sh` | push の前と CI |
| image | `ci/check-image.sh`（中身の一覧・設定・秘密の走査）・`ci/smoke-image.sh`（空の image で起き、書いて読め、断り、起こし直せるか）。元の image は `ci/pull-image.sh` で先に取る（ECR Public から。取りの量の上限で断られたら mirror.gcr.io から同じ digest で取り、`--build-context` で build に渡す） | CI の job `image` と release（docker を要る。[release を出す](release.md)） |
| 本 | `ci/docs-build.sh`（`mdbook build docs` の出力に ERROR・WARN の行が出たら落とす。mdbook は `\{{#include …}}` の先が無くても exit 0 で終わる。SUMMARY.md の章の file が無い時は、`book.toml` の `create-missing = false` で mdbook が落ちる）・`ci/test-docs-build.sh`（偽の mdbook で打つ試験。`--with-mdbook` では、本物の mdbook で、この本の写し（そのまま・include の先が無い・章の file が無い）も作る） | push の前と CI |
| 本の図 | `ci/docs-figures.sh --check`（`docs/src/figures/` の HTML が、元の `docs/figures/` の file の今の中身から描いた物か） | push の前と CI |
| API のページの Redoc | `ci/docs-redoc.sh --check`（`docs/src/api-reference/redoc/` が、固めたバージョンの Redoc と同じか） | push の前と CI |
| API&nbsp;のページに<wbr>操作がみな出るか | `ci/docs-api-check.sh docs/book`（作った本を 127.0.0.1 で出し、headless の Chrome で開いて、OpenAPI の操作がみな描かれたか）・`ci/test-docs-api-check.sh`（DOM を読む所の試験。Chrome は要らない） | CI（Chrome が要るので、push の前には試験だけ） |
| 弱点と license | `cargo deny check advisories licenses` | CI（PR ごとと週に 1 度） |

push の前に流す物は `.claude/roles/config.jsonc` の `push` の欄に書く。

## main を守る決まり

GitHub の ruleset「main: CI が通らないと merge できない」（Settings → Rules → Rulesets）が、`main` への変更に、CI の `test`・`model`・`image`・`advisories`・`docs` の 5 つが通っていることを求める。PR は、5 つが通るまで merge できない。この ruleset には bypass できる人がいない（repo の admin も）ので、`main` への直の push も、5 つが通った commit でなければ止まる。workflow の job の名を変えた・PR で流れる job を足したら、ruleset の check の名も合わせて直す（合わないと、PR がいつまでも merge できない）。

workflow のどの job にも、時間の上限（`timeout-minutes`）を付ける。付けないと、runner が固まった job は落ちず、GitHub の既定の 6 時間まで「動いている」と出続ける。値は、ふだんの長さに余裕を足して決める。step でなく job に付ける（step の上限は runner が数えるので、runner ごと固まると効かない）。

急ぎで通したい時（CI の外の障害で必須の check が通らない など）は、repo の admin が自分の terminal で ruleset を一時に止め、通したい 1 本を merge したら、すぐ戻す（止めている間は、どの PR も check 無しで merge できる）。戻したら、3 行目で `active` が出るのを見る。メンバーの居場所からは打たない。

```sh
gh api -X PUT repos/uraitakahito/four-keys/rulesets/28760199 -f enforcement=disabled   # 止める
gh api -X PUT repos/uraitakahito/four-keys/rulesets/28760199 -f enforcement=active     # 戻す
gh api repos/uraitakahito/four-keys/rulesets/28760199 --jq .enforcement               # 戻ったか（active）
```

## crate

| crate | 中身 |
|---|---|
| `crates/core`（`four_keys_core`） | 数え方の純粋な計算。DB も網も持たない（バージョンの読み・image の参照の分け方・障害の結び方） |
| `crates/server`（`four-keys`・binary `four-keys-server`） | 定義の操作の handler・守りの層・SQLite（`crates/server/migrations/`。表は足すだけ。表の図は [DB の作り](figures/erd.html)、列の意味は [表ごとの解説](figures/tables.html)） |
| `crates/cli`（`four-keys-cli`・binary `four-keys`） | CLI。呼ぶ側の crate に TLS の無い HTTP の client を渡して server を呼ぶ（[CLI](cli.md)） |
| `crates/four-keys-sdk`（`four_keys_sdk`） | 定義（`model/`）から作った server の骨。手で直さない |
| `crates/four-keys-client`（`four_keys_client`） | 定義から作った呼ぶ側の crate（CLI が使う）。手で直さない |


## server を手元で起こす

```sh
FOUR_KEYS_DB=/tmp/four-keys.db FOUR_KEYS_LISTEN=127.0.0.1:8807 cargo run -p four-keys --bin four-keys-server
curl -s http://127.0.0.1:8807/healthz
```

受けるのは `Host` が 127.0.0.1・localhost の要求だけ。container の中から読む側は、Host を 127.0.0.1 に付け替えて送る。

## 定義を替える

1. `model/model/four-keys.smithy` を直す。
2. `ci/gen.sh` で 2 つの crate と OpenAPI（`docs/src/api-reference/four-keys.openapi.json`）を作り直す（要る物: curl・unzip・jq・rustfmt。Smithy の CLI はバージョンと digest を固めて取る。生成器は公開から 2 日たった物だけ。生成器とその依存の jar は `model/smithy-lock.json` の一覧と sha1 のとおりに取り、Smithy の CLI に Maven で依存を解かせない）。
   生成器のバージョン（`model/smithy-build.json` の `maven.dependencies`）か取り先（`maven.repositories`）を替えたら、先に `ci/gen.sh --lock` で `model/smithy-lock.json` を作り直し、一緒に commit する。
   Maven の物（pom の見出しと jar）の取り先は、`model/smithy-build.json` の `maven.repositories` の並び（1 番目が Google の Maven Central のミラー、2 番目が Maven Central）。`ci/gen.sh` はこの順に聞く。ミラーは Maven Central のような 429 を返さないが、写しが数時間遅れるので、まだ無い物（404）は Maven Central から取る。404 のほかで落ちた取り先は、その run の間はもう聞かない。jar の sha1 が一覧と違えば、次の取り先へは進まずに止まる。`ci/gen.sh` は終わりに、取り先ごとに取った jar の数を出す。
3. 作り直した crate と OpenAPI を、定義と同じ commit に入れる（CI の `ci/gen.sh --check` が合うかを見る）。

<a id="api-の頁"></a>

## API のページ

本の「API」のページ（`docs/src/api-reference/`）は、`ci/gen.sh` が定義から作った OpenAPI（`four-keys.openapi.json`）を、[Redoc](https://github.com/Redocly/redoc) で描く。説明の文はみな定義（`model/model/four-keys.smithy` の `///` の注と `@tags`、分類の説明は `model/smithy-build.json` の `openapi` の `jsonAdd`）に書き、ページに手書きの文は持たない。定義を替えれば、`ci/gen.sh` でページも替わる。

| file | 中身 |
|---|---|
| `index.html` | Redoc のページ。Content-Security-Policy で、読む人の browser から外へ取りに行くのを止める |
| `init.js`・`style.css` | Redoc を起こす設定と、上の帯 |
| `index.md` | 目次と検索に載せるための置き字。mdBook が作る同じ名のページは、`index.html` が上書きする |
| `redoc/` | Redoc の standalone と許しの文（`ci/docs-redoc.sh` が置く。手で直さない） |

- Redoc を上げる時は、`ci/docs-redoc.sh` の `REDOC_VERSION`・`REDOC_INTEGRITY`（npm の registry の `dist.integrity`）と 3 つの sha256 を一緒に替え、`ci/docs-redoc.sh` を流して commit する。公開から 2 日たっていないバージョンは使わない。3.x は、読む人の browser から Redocly へ使われ方を送るので使わない。
- 手元で `ci/docs-api-check.sh` を流す時は、Chrome を起こす命令を `DOCS_API_CHROME` で渡す（既定は `google-chrome`・`chromium`・`chromium-browser` の初めに見つかった物）。

## 本の図を描き直す

本の図のページは 2 つで、どちらも [Archify](https://github.com/tt-a1i/archify) で描いた HTML を commit した物（本を作る時も CI も、Archify を取りに行かない）。`ci/docs-figures.sh` が、元の `docs/figures/` から `docs/src/figures/` に描く（1 つの file で閉じ、外から何も取りに行かない）。

| ページ | 元 | 中身 |
|---|---|---|
| [DB の作り](figures/erd.html) | `docs/figures/erd.json`（Archify の ERD の JSON。書き方は Archify の `schemas/erd.schema.json`） | 操作できる ERD。表と列と結びのほか、DB の置き場所・表ごとの解説への link・点線の結び・表の決まりを、図の脇の札（`cards`）に書く |
| [表ごとの解説](figures/tables.html) | `docs/figures/tables.archify.md`（Archify の解説のページの下書き。書き方は Archify の `references/explainer-authoring.md`） | 表ごとの列の型と意味・行を足す時・結ぶ表の小さな図（1 つのページに図は 4 つまでなので、図は組ごと） |

md のページでないので `SUMMARY.md` には載せず、目次の「作る」の終わりの「DB の作り」は `docs/sidebar-figures.js`（`docs/book.toml` の `additional-js`）が足す。表ごとの解説は目次に載せず、ERD の札「表ごとの解説」の表の名から、その表の欄へ飛ぶ。札は字だけなので、札の中の `[字](tables.html#<欄>)` を `ci/docs-figures.sh` が描く時に link にする。前の `db.html` は、ERD へ転送する（`[output.html.redirect]`）。

1. 表や列を足したら（`crates/server/migrations/` に移行を足したら）、同じ PR で `docs/figures/erd.json` と `docs/figures/tables.archify.md` を直す。
2. Archify を取って置き、`ARCHIFY` にその `bin/archify.mjs` の path を入れて描く（node が要る。Archify のバージョンは `ci/docs-figures.sh` の `ARCHIFY_VERSION` に固めてあり、違うと落ちる）。

   ```sh
   git clone --depth 1 --branch v3.3.5 https://github.com/tt-a1i/archify <置く folder>   # ARCHIFY_VERSION の tag
   node <置く folder>/archify/bin/archify.mjs validate erd docs/figures/erd.json --quality showcase
   ARCHIFY=<置く folder>/archify/bin/archify.mjs ci/docs-figures.sh
   ```

3. 元と HTML を、一緒に commit する。HTML の 2 行目の注の hash が元の今の中身と違うと、`ci/docs-figures.sh --check`（push の前と CI）が落ちる（描き直し忘れ）。
4. ERD の脇の札（`docs/figures/erd.json` の `cards`）も、図に合わせて直す。

## 開発の手順

| 手順 | 中身 |
|---|---|
| 1 | 骨（workspace・CI・本・メンバーの設定（`.claude/roles/config.jsonc`）） |
| 2 | Smithy の定義と、そこから作る骨 |
| 3 | 表と受ける API |
| 4 | CLI（`repo`・`deploy`・`incident`） |
| 5 | GitHub と git の履歴の取り込み（`sync`・`init`） |
| 6 | 4 つの数（`report`） |
| 7 | 推し量りと記し忘れの候補（`gaps`） |
| 8 | container と release |
