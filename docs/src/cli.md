# CLI

`four-keys` は server の API を呼ぶ。server の URL は環境変数 `FOUR_KEYS_URL`（既定 `http://127.0.0.1:8807`）か `--url`。

- repo は `owner/name` か、名の最後の部分（`pagetray`。足した repo の中で 1 つに決まる時だけ）。
- 時刻（`--at`）は RFC 3339（`2026-12-04T12:40:00Z`）か、手元の時差で読む `2026-12-04 21:40`。書かなければ、打った時（`close` は server が受けた時）。
  `2026-12-04 21:40` の形は、打った時の時差で読む（夏時間をまたぐ時刻は 1 時間ずれる。日本では起きない）。
- 時間切れ・503 は、命令の中で 3 回まで送り直す（同じ 1 件として届く）。それでも時間切れで終わったら、届いたかもしれない。出た「同じ 1 件として打ち直すなら」の命令で打ち直す。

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

同じ `--at` で打ち直せば 1 件（id は動き始めた時と repo・版から作る）。`--at` を書かずに打ち直すと、打った時が替わるので、別の 1 件になる（同じ版の起こし直しは、デプロイの数には入らない）。

## 障害

打つ順: 気づいたら `open` → 直した版を起こす → 動いたのを見て `close`。

```sh
four-keys incident open pagetray "置き場が 503 を返す"          # 番号が出る
four-keys incident close 13 --version v3.0.1                    # 終わり = v3.0.1 が動き始めた時
four-keys incident close 14                                     # 設定だけ直した時など: 終わり = 閉じた時
four-keys incident list --open
```

- 壊した版は、`--version` で名指さなければ、始まりより前にその repo で最後に動き始めた版と見立てる。
- `open` を打ち直すと、別の障害になる（時間切れで終わった時は、先に `incident list --open` で届いたかを見る。出た打ち直しの命令は、同じ送り直しの印を付けるので 1 件）。
- `close` を `--at` を書かずに打ち直すと、同じ版なら同じ 1 件として受ける。
