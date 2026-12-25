# CLI

`four-keys` は server の [API](api-reference/index.md) を呼ぶ。server の URL は環境変数 `FOUR_KEYS_URL`（既定 `http://127.0.0.1:8807`）か `--url`。

- repo は `owner/name` か、名の最後の部分（`message-records`。足した repo の中で 1 つに決まる時だけ）。
- 時刻（`--at`）は RFC 3339（`2026-12-04T12:40:00Z`）か、手元の時差で読む `2026-12-04 21:40`。書かなければ、打った時（`close` は server が受けた時）。
  `2026-12-04 21:40` の形は、打った時の時差で読む（夏時間をまたぐ時刻は 1 時間ずれる。日本では起きない）。
- 時間切れ・503 は、命令の中で 3 回まで送り直す（同じ 1 件として届く）。それでも時間切れで終わったら、届いたかもしれない。出た「同じ 1 件として打ち直すなら」の命令で打ち直す。

## repo

```sh
four-keys repo add uraitakahito/message-records --deploy container --image ghcr.io/uraitakahito/message-records
four-keys repo add uraitakahito/castlist --deploy container --image ghcr.io/uraitakahito/castlist --alias <image の前の名>
four-keys repo add uraitakahito/four-keys --deploy release
four-keys repo list
```

`--deploy` は、何をデプロイと数えるか: `container`（手元で動き始めた時）・`release`（release の公開）・`merge`（main への merge）。

`--recording-since <時>` は、記し始めた時（これより前は推し量りで埋め、これより後は記し忘れの候補を出す。[数え方](metrics.md)）。書かなければ、repo を初めて足した時。

## デプロイ

起こし直しを API で送る道具を通して起こした container は、その道具が送る。それを通さずに起こした container（castlist など）は、起こした後に 1 行:

```sh
four-keys deploy castlist v2.2.2
four-keys deploy authzdesk --digest sha256:…     # digest だけで起こした時
```

同じ `--at` で打ち直せば 1 件（id は動き始めた時と repo・バージョンから作る）。`--at` を書かずに打ち直すと、打った時が替わるので、別の 1 件になる（同じバージョンの起こし直しは、デプロイの数には入らない）。

## 障害

打つ順: 気づいたら `open` → 直したバージョンを起こす → 動いたのを見て `close`。

```sh
four-keys incident open message-records "記録が 503 を返す"   # 番号が出る
four-keys incident close 13 --version v3.0.1                    # 終わり = v3.0.1 が動き始めた時
four-keys incident close 14                                     # 設定だけ直した時など: 終わり = 閉じた時
four-keys incident list --open
```

- 壊したバージョンは、`--version` で名指さなければ、始まりより前にその repo で最後に動き始めたバージョンと見立てる。
- `open` を打ち直すと、別の障害になる（時間切れで終わった時は、先に `incident list --open` で届いたかを見る。出た打ち直しの命令は、同じ送り直しの印を付けるので 1 件）。
- `close` を `--at` を書かずに打ち直すと、同じバージョンなら同じ 1 件として受ける。

## 取り込み（GitHub と git）

```sh
four-keys init --since 2026-11-21          # 初め: この日より後に merge した変更から
four-keys sync                             # 次から: 前の回の続きから（数を見る前に 1 行）
four-keys sync --repo message-records      # 1 つの repo だけ
```

- GitHub は手元の `gh api` で読む（`gh` の token。server には渡さない）。git の履歴は、repo ごとの bare clone（`~/.local/share/four-keys/git/<owner>/<名>.git`。`--git-dir` で替えられる）で読む。clone は資格を持たないので、公開の repo だけを読む（端末で名を聞いて止まらないよう、`GIT_TERMINAL_PROMPT=0` で打つ）。
- `sync` は、前の回の印（最も新しい merge の時）の 10 分前から読み直す（同じ変更は server が足さない）。印は、merge のデプロイを送り終えた後に記すので、途中で落ちた回の merge は、次の回に読み直す。
- 取る物: 既定の branch へ merge した PR（最初の commit・最初の review・merge の commit）・release（下書きと pre-release を除く。tag の commit は手元の git で引く）。
- `--deploy merge` の repo は merge を、`--deploy release` の repo は release を、デプロイとして送る。`--deploy container` の repo のデプロイは、container を起こす側が API で送るか、`four-keys deploy` で送る。
- デプロイを動き始めた順に並べ、前に動いた commit と違う時だけ、その間の commit を送る（リードタイムの「出す」の区間に使う）。`--deploy container` のデプロイはバージョンだけで届くので、release の tag から commit を引く。
- 1 つの repo が落ちても、ほかの repo は続ける（落ちた repo は出力の行に出て、命令は 1 で終わる）。
- 1 つの変わった物は、数えて飛ばし、repo の取り込みを止めない: 既定でない branch への merge・commit を引けない tag・バージョンと読めない tag の release（`--deploy release` の時）・前と中身の違うデプロイ（tag の付け替え。409）・commit を結べないデプロイ（手元に無い commit）。数は出力の行に出る。
- 並べた最初のデプロイも、merge なら初めの親から、バージョンのあるデプロイなら前のバージョンの release の tag から、commit を結ぶ。
- digest だけで起こしたデプロイ（authzdesk）のバージョンは、ghcr の packages の記録（`gh api /users/<owner>/packages/container/<名>/versions`。人の package で無ければ `/orgs/…`）の、バージョンと読める tag から読み、その release の tag から commit を引く。読んだバージョンは server に送り（`PutImageVersions`。repo と digest で 1 件）、server は、バージョンの無いデプロイのバージョンをそこから引いて、数・推し量り・候補・一覧に使う（デプロイの行は書き換えない。読む前は、digest の記録と同じバージョンの release の推し量りが 2 重に数えられる）。`gh` の token に `read:packages` が要る（`gh auth refresh -s read:packages`）。読めない package は出力の「ghcr の packages を読めなかった」に、tag の無い digest は「sha の読めないデプロイ」に数える。

## 数を見る

```sh
four-keys sync                     # 先に取り込む
four-keys report                   # 今の週を含む 4 週
four-keys report --weeks 12 --repo message-records
four-keys report --json            # 段も含む
four-keys report --recorded-only   # 推し量りを使わない
four-keys gaps                     # 記し忘れの候補
four-keys dismiss castlist v2.2.3 '見た目の直しで障害でない'   # 直しのバージョンを障害でないと記し、候補から外す
four-keys void incident 13 '違う repo だった'
```

数え方は [数え方](metrics.md)。
