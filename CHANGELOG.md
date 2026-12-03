# 変えたこと

## 未公開

- 骨を置いた: workspace・数え方の crate（`four_keys_core`。今は版の読みだけ）・CI・docs の本・roster の設定（AI-55 の段 1）。
- API の定義（Smithy）を置き、server の骨（`four_keys_sdk`）と呼ぶ側の crate（`four_keys_client`）を作った。操作は repo・デプロイ・障害（AI-55 の段 2）。
- server を置いた: repo・デプロイ・障害を SQLite の足すだけの表に残し、障害を壊したデプロイと終わりに結んで返す。障害を開く時の送り直しの印（`clientToken`）で、打ち直しても 1 件にする（AI-55 の段 3）。
- CLI `four-keys` を置いた: `repo add|list`・`deploy`・`incident open|close|list`。`--at` は手元の時差で読める（AI-55 の段 4）。
- 取り込みを置いた: `four-keys init --since`・`sync` が、GitHub（`gh api`）と手元の bare clone から、merge した変更・release・デプロイの間の commit を server に送る。merge・release を数える repo は、そのデプロイも送る。server に取り込みの操作（PutChanges・PutReleases・PutDeploymentCommits・PutSyncRun・GetSyncState）と表を足した。CLI の送り直しの 1 度の上限を 6 秒にした（AI-55 の段 5）。
- 4 つの数を置いた: `GET /api/metrics`（repo ごと・週ごと・窓の全体・DORA 2023 の段）・`GET /api/changes`（変更ごとのリードタイムと 4 区間・課題の Key）・`four-keys report`（AI-55 の段 6）。
- 推し量り・記し忘れの候補・取り消しを置いた: 起こし直しの記録が無い release を推し量りのデプロイに、記し始める前の直しの版を推し量りの障害にする（変更障害率に入れ、復元時間には既定で入れない。`recordedOnly`・`withInferred`）。`GET /api/gaps`・`four-keys gaps`（直しの版で障害に結ばれていない・7 日を過ぎて閉じていない・版の読めないデプロイ）。`four-keys void incident|deployment`（行を消さずに取り消す）（AI-55 の段 7）。
