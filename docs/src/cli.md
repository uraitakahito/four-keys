# CLI

`four-keys` は server の API を呼ぶ。server の URL は環境変数 `FOUR_KEYS_URL`（既定 `http://127.0.0.1:8807`）か `--url`。

- repo は `owner/name` か、名の最後の部分（`pagetray`。足した repo の中で 1 つに決まる時だけ）。
- 時刻（`--at`）は RFC 3339（`2026-12-04T12:40:00Z`）か、手元の時差で読む `2026-12-04 21:40`。書かなければ、打った時。

## repo

```sh
four-keys repo add uraitakahito/callboard --deploy container --image ghcr.io/uraitakahito/callboard
four-keys repo add uraitakahito/hexascope --deploy container --image ghcr.io/uraitakahito/hexascope --alias usagescope
four-keys repo add uraitakahito/roster --deploy merge
four-keys repo list
```

`--deploy` は、何をデプロイと数えるか: `container`（手元で動き始めた時）・`release`（release の公開）・`merge`（main への merge）。

## デプロイ

roster の起こし直しは roster が送る。roster を通さずに起こした container（castlist など）は、起こした後に 1 行:

```sh
four-keys deploy castlist v2.2.2
four-keys deploy authzdesk --digest sha256:…     # digest だけで起こした時
```

同じ命令の打ち直しは 1 件（repo・版・動き始めた時から id を作る）。

## 障害

打つ順: 気づいたら `open` → 直した版を起こす → 動いたのを見て `close`。

```sh
four-keys incident open pagetray "置き場が 503 を返す"          # 番号が出る
four-keys incident close 13 --version v3.0.1                    # 終わり = v3.0.1 が動き始めた時
four-keys incident close 14                                     # 設定だけ直した時など: 終わり = 閉じた時
four-keys incident list --open
```

- 壊した版は、`--version` で名指さなければ、始まりより前にその repo で最後に動き始めた版と見立てる。
- `open` は送り直しの印を付けるので、答えが届く前に時間切れになっても障害は 1 件。
