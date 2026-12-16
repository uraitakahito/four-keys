# DB の作り

four-keys は、記した物と取り込んだ物を SQLite の file 1 つに持つ（置き場所は [動かす](run.md) の表の「DB」）。この章は、その中の表と、表どうしの結びを図で書く。表を作るのは `crates/server/migrations/` の SQL で、サーバーが起きる時に、まだ当てていない物を当てる。

## 表と結び（ERD）

<a href="figures/erd-light.svg">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="figures/erd-dark.svg">
  <img src="figures/erd-light.svg" alt="four-keys の表と、表どうしの結び（ERD）">
</picture>
</a>

図: 表は 10 個で、4 つの組に分けた。取り込み（`changes`・`releases`・`sync_runs`）、デプロイ（`deployment_commits`・`deployments`・`image_versions`）、障害（`dismissed_versions`・`incident_events`）、それに `repos` と `voids`。点線は、値で結ぶ所。`deployment_commits` の `deployment_id` が `deployments` の `id` を、`sha` が `changes` の `merge_sha` を指す。`deployments` のバージョンの無い行は、`repo` と `digest` で `image_versions` からバージョンを引く。`incident_events` と `dismissed_versions` は、`repo` と `version` で `deployments` のバージョンに結ぶ。`voids` の `target` は、取り消したデプロイの `id` か、障害の番号（`incident`）を指す。図を押すと、大きく開く。

- **外部キーは無い**: 結びは、読む時に値を突き合わせるだけで、DB は結びを確かめない。
- **repo は名で結ぶ**: どの表も、repo を `repos` の `name` と同じ字（`repo` の列）で持つ。`repos` は替えるたびに行を足すので、1 つの名に行がいくつもあり、`seq` の大きい行が今の中身。図には、この結びの線を引いていない。
- **表は足すだけ**: どの表も、行の書き替えと消しを trigger が断る（[開発](development.md) の「表は足すだけ」）。間違えて記した障害とデプロイは、`voids` に行を足して取り消す。
- **主キーと一意**: PK は主キー、UK は一意。組で一意の物（`changes` の `repo` と `number` など）は、組の列のどれにも UK を付けた。
- どの表も `strict`（列の型に合わない値は入らない）。時刻は UTC の字（`2026-12-04T00:00:00.000Z`）で、字の順で比べられる。
