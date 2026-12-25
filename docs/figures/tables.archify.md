# four-keys の表ごとの解説 {#four-keys-tables}

four-keys の DB は SQLite の表 10 個で、どの表も **行を足すだけ** で、書き替えも消しもしない。

- 替える時は新しい行を足し、読む時に新しい行を使う（`repos` と `sync_runs`）。
- 間違えて記した物は、消さずに取り消しの行を足す（`voids` と `dismissed_versions`）。
- 外のキーは使わず、repo は名（`owner/name` の字）で結ぶ。
- 時刻は UTC・ミリ秒までの 24 字（`2026-12-04T00:00:00.000Z`）で、字の順に並べれば時の順になる。

@answer scope="crates/server/migrations の 0001 から 0005 と、server と CLI が行を足す所から読んだ"
@meta locale=ja
@source m-repos title="repos の表" path=crates/server/migrations/0001_init.sql lines=1:18
@source m-deployments title="deployments の表" path=crates/server/migrations/0001_init.sql lines=20:38
@source m-incidents title="incident_events の表" path=crates/server/migrations/0001_init.sql lines=40:57
@source m-changes title="changes の表" path=crates/server/migrations/0002_ingest.sql lines=1:25
@source m-releases title="releases の表" path=crates/server/migrations/0002_ingest.sql lines=27:37
@source m-commits title="deployment_commits の表" path=crates/server/migrations/0002_ingest.sql lines=39:47
@source m-sync title="sync_runs の表" path=crates/server/migrations/0002_ingest.sql lines=49:60
@source m-voids title="voids の表" path=crates/server/migrations/0003_voids.sql lines=1:11
@source m-images title="image_versions の表" path=crates/server/migrations/0004_image_versions.sql lines=1:10
@source m-dismissed title="dismissed_versions の表" path=crates/server/migrations/0005_dismissed_versions.sql lines=1:9
@source db-rs title="行を足す所" path=crates/server/src/db.rs
@source sync-rs title="CLI の取り込み" path=crates/cli/src/sync.rs

## どの表にもある列 {#common}

`seq` と `received_at` は、ほとんどの表にある。行を書き替えようとしても消そうとしても、表ごとの trigger が断る。10 個の表の結びの全体は、本の目次の「DB の作り」の図にある。

| 列 | 型 | 意味 |
| --- | --- | --- |
| `seq` | `integer` | 足した順の番号（主キー）。`image_versions` と `dismissed_versions` には無い |
| `received_at` | `text` | server が行を受けた時 |

## repos: 計測対象のリポジトリ {#repos}

repo を足すか中身を替えるたびに 1 行を足す。1 つの名に行がいくつもあり、`seq` の大きい行が今の中身。今と同じ中身を送っても行は足さない。[](source:m-repos)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `name` | `text` | repo の名（`owner/name`）。ほかの表の `repo` はこの字 |
| `deploy_from` | `text` | 何をデプロイと数えるか。`container`・`release`・`merge` のどれか |
| `image` | `text`・空も可 | container の image の名 |
| `image_aliases` | `text` | 前の image の名（JSON の字の配列。無ければ `[]`） |
| `recording_since` | `text`・空も可 | 記し始めた時。これより前は推し量りで埋め、後は記し忘れの候補を出す |

@erd id=repo-model title="repo の名で結ぶ表"
| entity repos | repos |
| entity deployments | deployments |
| entity changes | changes |
| entity releases | releases |
| entity incident_events | incident_events |
| entity sync_runs | sync_runs |
| repos.name | text | |
| deployments.repo | text | | repos.name |
| changes.repo | text | | repos.name |
| releases.repo | text | | repos.name |
| incident_events.repo | text | | repos.name |
| sync_runs.repo | text | | repos.name |
| deployments > repos | many:one | repo = name |
| changes > repos | many:one | repo = name |
| releases > repos | many:one | repo = name |
| incident_events > repos | many:one | repo = name |
| sync_runs > repos | many:one | repo = name |

## deployments: デプロイ {#deployments}

動き始めた 1 回が 1 行。container を起こす側が API で送るか `four-keys deploy` で送り、`four-keys sync` が merge と release を送る。同じ `id` を同じ中身で送り直しても 1 件で、違う中身なら断る。[](source:m-deployments)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `id` | `text` | 送り手が決める印（一意）。`four-keys sync` は `merge:` か `release:` で始める |
| `repo` | `text` | repo の名 |
| `version` | `text`・空も可 | 動いたバージョン |
| `image_ref` | `text`・空も可 | 起こした image の名 |
| `digest` | `text`・空も可 | 起こした image の digest |
| `sha` | `text`・空も可 | 動いた commit。無ければ読む時に release の tag から引く |
| `started_at` | `text` | 動き始めた時 |
| `source` | `text` | どこから届いたか。起こし直しの道具・CLI・release・merge の 4 つ |

`version`・`digest`・`sha` のどれか 1 つは要る。merge をデプロイと数える repo は `sha` だけで届く。

@erd id=deploy-model title="デプロイと結ぶ表"
| entity deployments | deployments |
| entity deployment_commits | deployment_commits |
| entity image_versions | image_versions |
| entity changes | changes |
| deployments.id | text | uk |
| deployments.repo | text | |
| deployments.digest | text | |
| deployment_commits.deployment_id | text | fk | deployments.id |
| deployment_commits.sha | text | |
| image_versions.repo | text | pk |
| image_versions.digest | text | pk |
| changes.merge_sha | text | |
| deployment_commits > deployments | many:one | deployment_id = id |
| deployments > image_versions | many:one | repo・digest |
| deployment_commits > changes | many:one | sha = merge_sha |

## deployment_commits: デプロイに入った commit {#deployment-commits}

前に動いたデプロイとの間の commit を、1 つずつ 1 行にする。`four-keys sync` が送り、リードタイムの「出す」の区間に使う。デプロイと commit の組で 1 件。[](source:m-commits)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `deployment_id` | `text` | デプロイの `id`。無いデプロイには足せない |
| `sha` | `text` | 入った commit。`changes` の `merge_sha` と結ぶ |

## image_versions: digest のバージョン {#image-versions}

digest だけで起こしたデプロイのバージョンを、`four-keys sync` が ghcr の packages の記録から読んで送る。デプロイの行は書き替えず、読む時にバージョンの無いデプロイのバージョンをここから引く。repo と digest の組で 1 件で、同じ digest に違うバージョンが来ても前の物を残す。[](source:m-images)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `repo` | `text` | repo の名（主キーの 1 つ目） |
| `digest` | `text` | image の digest（主キーの 2 つ目） |
| `version` | `text` | その digest の tag から読んだバージョン |

## changes: merge した変更 {#changes}

既定の branch に merge した PR が 1 行。`four-keys sync` が GitHub から読んで送る。merge の後は変わらないので、repo と番号の組で 1 件。[](source:m-changes)[](source:sync-rs)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `number` | `integer` | PR の番号 |
| `title`・`author` | `text` | PR の題と書いた人 |
| `is_bot` | `integer` | bot が書いた物は 1（リードタイムから除く） |
| `head_ref` | `text` | PR の branch の名 |
| `issue_key` | `text`・空も可 | 題か branch の名から読んだ課題の Key |
| `first_commit_at` | `text`・空も可 | 最初の commit を書いた時 |
| `created_at` | `text` | PR を開いた時 |
| `first_review_at` | `text`・空も可 | 書いた人でない人の最初の review の時（merge より前の物） |
| `merged_at`・`merge_sha` | `text` | merge した時と、その commit |

@erd id=ingest-model title="取り込みとデプロイ"
| entity changes | changes |
| entity releases | releases |
| entity deployment_commits | deployment_commits |
| entity deployments | deployments |
| changes.merge_sha | text | |
| releases.tag | text | |
| releases.sha | text | |
| deployment_commits.sha | text | |
| deployment_commits.deployment_id | text | fk | deployments.id |
| deployments.id | text | uk |
| deployments.version | text | |
| deployment_commits > changes | many:one | sha = merge_sha |
| deployment_commits > deployments | many:one | deployment_id = id |
| deployments > releases | many:one | version = tag |

## releases: release {#releases}

公開した release が 1 行（下書きと pre-release は除く）。`four-keys sync` が GitHub から読み、tag の commit は手元の git で引いて送る。repo と tag の組で 1 件。[](source:m-releases)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `tag` | `text` | release の tag |
| `sha` | `text` | tag の指す commit |
| `published_at` | `text` | 公開した時 |

バージョンだけで届いたデプロイの commit は、同じ名の tag の `sha` から引く。

## sync_runs: 取り込みの回 {#sync-runs}

`four-keys sync` が repo ごとに、取り込みの種類ごとの 1 回を 1 行にする。repo と種類ごとに、`seq` の大きい行が最後の回。[](source:m-sync)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `kind` | `text` | `changes`・`releases`・`commits` のどれか |
| `cursor` | `text`・空も可 | 次の回の印。`changes` は最も新しい merge の時、`releases` は最も新しい tag |
| `started_at`・`finished_at` | `text` | 回の始まりと終わり |
| `result` | `text` | 回の結果の短い文（取った件数など） |

次の `four-keys sync` は、`changes` の印の 10 分前から読み直す。

## incident_events: 障害の出来事 {#incident-events}

障害を開く時と閉じる時に、それぞれ 1 行を足す。番号は server が今までの最大に 1 を足して出し、1 つの障害に開くと閉じるが 1 行ずつ。[](source:m-incidents)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `incident` | `integer` | 障害の番号（1 から） |
| `kind` | `text` | `open`（開く）か `close`（閉じる） |
| `title` | `text`・空も可 | 障害の題。`open` の行だけにある |
| `at` | `text` | `open` は始まり、`close` は閉じた時 |
| `version` | `text`・空も可 | `open` は壊したバージョン、`close` は直したバージョン（名指した時だけ） |
| `client_token` | `text`・空も可 | 送り直しの印（一意）。同じ印の `open` は 1 件 |

壊したバージョンを名指さなければ、読む時に、始まりより前にその repo で最後に動き始めたバージョンと見立てる。

@erd id=incident-model title="障害と取り消し"
| entity incident_events | incident_events |
| entity deployments | deployments |
| entity dismissed_versions | dismissed_versions |
| entity voids | voids |
| incident_events.incident | integer | |
| incident_events.repo | text | |
| incident_events.version | text | |
| deployments.id | text | uk |
| deployments.repo | text | |
| deployments.version | text | |
| dismissed_versions.repo | text | pk |
| dismissed_versions.version | text | pk |
| voids.kind | text | uk |
| voids.target | text | uk |
| incident_events > deployments | many:one | repo・version |
| dismissed_versions > deployments | many:one | repo・version |
| voids > incident_events | one:one | target = incident |
| voids > deployments | one:one | target = id |

## dismissed_versions: 障害でないと記した直しのバージョン {#dismissed-versions}

`four-keys dismiss` が 1 行を足す。記し忘れの候補「直しのバージョンで、記した障害に結ばれていない」から、読む時に外す。外すのは候補だけで、デプロイと数には触れない。repo とバージョンの組で 1 件で、戻す手は無い。[](source:m-dismissed)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `repo` | `text` | repo の名（主キーの 1 つ目） |
| `version` | `text` | 直しのバージョン（主キーの 2 つ目）。その repo にこのバージョンのデプロイが要る |
| `reason` | `text` | 障害でないと記した訳 |

## voids: 取り消し {#voids}

`four-keys void` が 1 行を足し、間違えて記した障害かデプロイを、行を消さずに取り消す。取り消した物は、読む時に数・一覧・記し忘れの候補から除く。同じ物の取り消しは 1 件。[](source:m-voids)

| 列 | 型 | 意味 |
| --- | --- | --- |
| `kind` | `text` | `incident`（障害）か `deployment`（デプロイ） |
| `target` | `text` | 障害の番号の字か、デプロイの `id` |
| `reason` | `text` | 取り消した訳 |
