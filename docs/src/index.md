# four-keys

開発の Four Keys を数えて SQLite に残すサーバーと CLI。

| 数 | 何を数えるか |
|---|---|
| デプロイの頻度 | 手元で新しいバージョンが動き始めた回（repo によっては release の公開・main への merge） |
| 変更のリードタイム | 変更の最初の commit から、その変更を含むデプロイが動き始めるまで |
| 変更障害率 | 障害の原因になったデプロイの回数 ÷ すべてのデプロイの回数 |
| 復元時間 | 障害の始まりから、直したバージョンが動き始めるまで（か、障害を閉じた時まで）。直したバージョンを名指して閉じた後にそのバージョンが動き始めれば、終わりはその時に替わる |

- 画面は持たない。[API](api-reference/index.md) と CLI（`four-keys`）だけを持ち、画面は API を読む側が描く。
- 障害は `four-keys incident open` と `close` の 2 行で記す。起こし直しは、container を起こす側が API で送る。
- GitHub と git の履歴は、手元の CLI（`four-keys sync`）が `gh` と `git` で読んで送る（サーバーは秘密を持たない）。

v0.3.0 を出した（image は `ghcr.io/uraitakahito/four-keys:v0.3.0`）。動かし方と CLI の入れ方は [動かす](run.md)、開発の手順は [開発](development.md)。
