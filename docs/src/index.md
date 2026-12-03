# four-keys

開発の Four Keys を、repo ごと・週ごとに数えて SQLite に残すサーバーと CLI。

| 数 | 何を数えるか |
|---|---|
| デプロイの頻度 | 手元で新しい版が動き始めた回（repo によっては release の公開・main への merge） |
| 変更のリードタイム | 変更の最初の commit から、その変更を含むデプロイが動き始めるまで |
| 変更障害率 | 障害が結ばれたデプロイ ÷ デプロイ |
| 復元時間 | 障害の始まりから、直した版が動き始めるまで（か、障害を閉じた時まで）。直した版を名指して閉じた後にその版が動き始めれば、終わりはその時に替わる |

- 画面は持たない。API と CLI（`four-keys`）だけを持ち、画面は callboard と hexascope が API を読んで描く。
- 障害は、人か担当が `four-keys incident open` と `close` の 2 行で記す。起こし直しは roster が送る。
- GitHub と git の履歴は、手元の CLI（`four-keys sync`）が `gh` と `git` で読んで送る（サーバーは秘密を持たない）。

v0.1.2 を出した（image は `ghcr.io/uraitakahito/four-keys:v0.1.2`。server の log の色の字を外し、CLI の sync が digest のデプロイの版を読む版）。動かし方と CLI の入れ方は [動かす](run.md)、作る段は [開発](development.md)。
