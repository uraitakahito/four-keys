# 動かす

Apple Container（`container` CLI）で、release の image を動かす。host（four-keys を動かす環境）の `127.0.0.1` だけに出し、LAN にもインターネットにも開かない。CLI（`four-keys`）は image に入れず、使う環境に入れる（下の「CLI を入れる」）。

> [!WARNING]
> four-keys の container を起こす・止める・版を上げる・消すのと、data の volume（`four-keys-data-v1`）に触るのは、**DevOps Engineer 担当**がする。repo の `.claude/roles/config.jsonc` の環境 `four-keys` は `guard: tpm` で、`--name four-keys.box`・`container start four-keys.box`・`container stop four-keys.box`・`-v four-keys-data…` などに当たる命令は、ほかの担当には断られる。打つ前に、環境 `four-keys` の手続きを TPM に相談する（callboard・hexascope と同じ）。host を起こし直した後は、Product Manager の `roster setup` も、止まっている four-keys を起こす（環境 `four-keys` の `start`・`healthz` の宣言。roster の docs の運用の「[設定が宣言した container（段 8）](https://uraitakahito.github.io/roster/operations/#設定が宣言した-container段-8)」）。
>
> 止めると、roster が送る起こし直しの記録が溜めに回り、callboard・hexascope の画面の数が出なくなる。volume を消すと、記した障害が戻らない。

| 物 | 値 |
|---|---|
| image | `ghcr.io/uraitakahito/four-keys:v<version>`（[release](https://github.com/uraitakahito/four-keys/releases) に digest がある。arm64） |
| container | `four-keys.box`（`127.0.0.1:8807` → 中の 8080。メモリは Apple Container の下限の 200 MiB、CPU は 1） |
| URL | host の roster と CLI からは `http://127.0.0.1:8807/`（API は `/api/`。CLI の既定の `FOUR_KEYS_URL` もこれ）。同じ network の container（callboard・hexascope）からは `http://four-keys.box:8080/` に `Host: 127.0.0.1` を付けて |
| DB | 名前つきの volume `four-keys-data-v1`（中の `/data/four-keys.db`）。host の folder は mount しない |
| 設定 | 環境変数 `FOUR_KEYS_DB`（既定 `/data/four-keys.db`）・`FOUR_KEYS_LISTEN`（既定 `0.0.0.0:8080`）。image の既定のままでよい |

## container の名と、届く所

- 名は `four-keys.box`。Apple Container は、名の `.` の後ろ（`box`）を DNS の domain として、同じ network（`default`）の container に名で答える。callboard・hexascope と同じ network に置き、名で引かせる。番地は起こし直すと替わりうるので、番地では書かない。
- domain `box` は、host に前からある物を使う（`container system dns list` に出る）。無い host では、`sudo container system dns create box` で作る（管理者のパスワードが要る。TPM に相談する）。

### 同じ network の container からは、Host を付け替えて読む

four-keys が受けるのは、`Host` が `127.0.0.1`・`localhost` の要求だけ（ほかは 403）。browser で開いたほかのページが four-keys を読む・書く（DNS rebinding など）のを断るため。だから、中から読む側（callboard・hexascope）は、`http://four-keys.box:8080/` に `Host: 127.0.0.1` を付け替えて送る（名のままの `Host: four-keys.box:8080` は 403）。

`Origin` の付いた書く要求（`GET`・`HEAD` のほか）も 403。roster と CLI は `Origin` を付けない。host の外（LAN・インターネット）からは、`-p 127.0.0.1:…` で出すので、そもそも届かない。

## 初めて起こす

```sh
container system dns list                    # domain box が出るか（出なければ、上の「container の名と、届く所」）
container image pull ghcr.io/uraitakahito/four-keys:v0.2.1
container image inspect ghcr.io/uraitakahito/four-keys:v0.2.1 | grep -o '"digest" *: *"sha256:[0-9a-f]*"'   # release の digest がこの中にあるか
container volume create four-keys-data-v1
container run -d --name four-keys.box -p 127.0.0.1:8807:8080 -v four-keys-data-v1:/data -m 200M -c 1 ghcr.io/uraitakahito/four-keys:v0.2.1
```

- digest の見方: `container image list` に出る digest は、Apple Container が付ける別の値。release の digest は、`container image inspect` の `variants` の中の `digest` に出る。
- `container volume create` は初めての時だけ。2 度目からは、volume はもうある。
- 起きる時に、まだ当てていない移行の SQL（`crates/server/migrations/`）を DB に当てる。
- 起こした後、測る repo を CLI で足す（[CLI](cli.md) の「repo」）。

> [!WARNING]
> `-p` には必ず `127.0.0.1:` を書く。`-p 8807:8080` と書くと LAN に開く。

## 止める・起こし直す

```sh
container stop four-keys.box
container start four-keys.box
```

- 止める合図（SIGTERM）で、走っている問い合わせを終えてから閉じる。
- host を起こし直すと止まったままになる。`container system start` の後に `container start four-keys.box` を打ち、「確かめる」をする（roster を使う環境では、Product Manager が roster の project の folder で `roster setup` を打てば、ほかの container と一緒に起こし、`/healthz` も確かめる）。

## 確かめる

1. `container list` で `four-keys.box` が `running`。
2. `curl -s http://127.0.0.1:8807/healthz` が `{"status":"ok","version":"<version>","now":"…"}` を返す（`version` が起こした版）。
3. `lsof -nP -iTCP:8807 -sTCP:LISTEN` が `127.0.0.1:8807` だけを出す（`*:` で始まる行があれば LAN に開いている）。
4. `container logs four-keys.box` に、`four-keys <version> listen=0.0.0.0:8080 db=/data/four-keys.db` の行がある。
5. `four-keys repo list`（CLI）か `curl -s http://127.0.0.1:8807/api/repos` が、足した repo を返す。

## CLI を入れる

CLI（`four-keys`）は、使う環境で source から入れる（release に file は付けない）。four-keys の repo の clone の一番上で、出した版の tag にして打つ:

```sh
git switch --detach v<version>
cargo install --path crates/cli --locked
four-keys repo list            # 既定の FOUR_KEYS_URL（http://127.0.0.1:8807）の server を呼ぶ
```

- 入るのは `~/.cargo/bin/four-keys`。Rust は `rust-toolchain.toml` の版（rustup が入れる）。
- server を別の所で動かす時は、環境変数 `FOUR_KEYS_URL` か `--url` で名指す（[CLI](cli.md)）。
- 版を上げた時は、同じ 2 行を新しい版の tag で打ち直す。

## DB を写して残す

**版を上げる前と、volume に触る前**に取る。four-keys に写しを返す API は無いので、止めてから、volume を別の container に付けて写す（volume は、動いている container と同時には付けられない）。

```sh
container stop four-keys.box
container run --rm -v four-keys-data-v1:/data -v "<写しの folder>:/out" docker.io/library/rust:1.100.0-alpine sh -c 'cp /data/four-keys.db* /out/'
container start four-keys.box
```

- 動かす image は空で `cp` も無いので、写す時だけ、shell のある image を借りる（上は `Containerfile` の build の段と同じ物。何でもよい）。
- 写しには、記した障害・デプロイ・取り込んだ履歴のすべてが入る。この repo にも CI にも置かない（`.gitignore` と `.dockerignore` が `*.db` を外す）。

## 版を上げる

1. [CHANGELOG.md](https://github.com/uraitakahito/four-keys/blob/main/CHANGELOG.md) で、API と移行の SQL が変わるかを見る（移行が足された版は、当てた後に前の版へ戻せない。前の版は、知らない移行の当たった DB を開かない）。
2. 新しい版の image を pull し、digest を release の値と見比べる（「初めて起こす」の初めの 2 行の版を替えて打つ）。
3. 「DB を写して残す」をする。
4. 止めて、container を消し、新しい版で起こす。volume はそのまま付くので、data は残る。

   ```sh
   container stop four-keys.box
   container rm four-keys.box
   container run -d --name four-keys.box -p 127.0.0.1:8807:8080 -v four-keys-data-v1:/data -m 200M -c 1 ghcr.io/uraitakahito/four-keys:v<新しい版>
   ```

5. 「確かめる」をする。駄目なら、`container stop four-keys.box`・`container rm four-keys.box` の後、前の版で `container run` を打つ（移行が足されていなければ、同じ volume で起きる。足されていたら、3 の写しを戻す）。
6. 古い image は `container image delete` で消す。CLI も新しい版で入れ直す（「CLI を入れる」）。

## 写しを戻す

volume を失った・DB が壊れた時。戻す間、four-keys は答えない。

```sh
container stop four-keys.box
container run --rm -v four-keys-data-v1:/data -v "<写しの folder>:/in:ro" docker.io/library/rust:1.100.0-alpine sh -c 'rm -f /data/four-keys.db-wal /data/four-keys.db-shm && cp /in/four-keys.db* /data/'
container start four-keys.box
```

- 起こしたら「確かめる」をする。

## volume を消す

> [!CAUTION]
> `container volume delete four-keys-data-v1` は、**記した障害・デプロイ・取り込んだ履歴のすべてを消す**。GitHub と git から取り込んだ物は `four-keys sync` で取り直せるが、人と担当が記した障害と、roster が送った起こし直しの記録は戻らない。戻せるのは、前に取った写しからだけ。
>
> 消すのは DevOps Engineer 担当で、TPM に相談し、消す前に「DB を写して残す」をする。
