# 動かす

four-keys は、公開済みの image を Docker などの container ランタイムで起動して使う。ランタイムは、OCI の image を動かせる物ならよい（Apple Container・Docker・Podman など。下の「container ランタイム」）。host（four-keys を動かす環境）の `127.0.0.1` だけに出し、LAN にもインターネットにも開かない。CLI（`four-keys`）は image に入れず、使う環境に入れる（下の「CLI を入れる」）。

> [!WARNING]
> four-keys の container を起こす・止める・バージョンを上げる・消すのと、data の volume（`four-keys-data-v1`）に触るのは、**決まったメンバーだけ**がする。repo の `.claude/roles/config.jsonc` の環境 `four-keys` で、`--name four-keys.box`・`container stop four-keys.box`・`docker stop four-keys.box`・`podman stop four-keys.box`・`-v four-keys-data…` などに当たる命令は、ほかのメンバーには断られる（Apple Container・Docker・Podman の命令を見る）。ほかの container ランタイムの命令と、`docker run --name=four-keys.box` のように旗と値を `=` でつないだ命令は、断られないことがあるが、決まりは同じ。
>
> 止めると、起こし直しを送る側の記録が溜めに回り、API を読む側の画面の数が出なくなる。volume を消すと、記した障害が戻らない。

| 物 | 値 |
|---|---|
| image | `ghcr.io/uraitakahito/four-keys:v<version>`（[release](https://github.com/uraitakahito/four-keys/releases) に digest がある。arm64 だけなので、arm64 の host で動かす） |
| container | `four-keys.box`（`127.0.0.1:8807` → 中の 8080。メモリは 200 MiB（Apple Container で付けられる下限）、CPU は 1） |
| URL | host の CLI と、host で API を呼ぶ側からは `http://127.0.0.1:8807/`（API は `/api/`。操作は [API](api-reference/index.md) のページ。CLI の既定の `FOUR_KEYS_URL` もこれ）。同じ network の container からは `http://four-keys.box:8080/` に `Host: 127.0.0.1` を付けて |
| DB | 名前つきの volume `four-keys-data-v1`（中の `/data/four-keys.db`）。host の folder は mount しない |
| 設定 | 環境変数 `FOUR_KEYS_DB`（既定 `/data/four-keys.db`）・`FOUR_KEYS_LISTEN`（既定 `0.0.0.0:8080`）。image の既定のままでよい |

## container ランタイム

このページの命令は、Apple Container の `container` で書く。Docker と Podman では、頭の `container` を `docker`・`podman` に替えて打つ。替えるだけでは通らないのは、次の 2 つ:

- `container list`: Docker・Podman では、`docker ps`・`podman ps`。
- `container system …`: Apple Container だけの命令。Docker・Podman では打たない（ランタイムは、それぞれの起こし方で起こす。名前で引くための用意は、下の「container の名前と DNS」）。

## container の名前と DNS

名前は `four-keys.box`。API を読む container と同じ network に置き、名前で引かせる。IP アドレスは起こし直すと替わりうるので、IP アドレスでは書かない。名前で引くための用意は、container ランタイムによって違う:

- **Apple Container**: 名前の `.` の後ろ（`box`）を DNS の domain として、同じ network（`default`）の container に名前で答える。domain `box` は、host に前からある物を使う（`container system dns list` に出る）。無い host では、`sudo container system dns create box` で作る（管理者のパスワードが要る）。
- **Docker・Podman**: 名前で引けるのは、自分で作った network の中だけ（初めからある network では引けない）。`docker network create <network>` で作り、four-keys と、API を読む container の両方の `run` に `--network <network>` を足す（バージョンを上げる時の `run` にも）。host からだけ読むなら、要らない。

### 同じ network の container からは、Host を付け替えて読む

four-keys が受けるのは、`Host` が `127.0.0.1`・`localhost` の要求だけ（ほかは 403）。browser で開いたほかのページが four-keys を読む・書く（DNS rebinding など）のを断るため。だから、中から読む側は、`http://four-keys.box:8080/` に `Host: 127.0.0.1` を付け替えて送る（名前のままの `Host: four-keys.box:8080` は 403）。

`Origin` の付いた書く要求（`GET`・`HEAD` のほか）も 403。CLI は `Origin` を付けない（browser でなく API を呼ぶ側も、付けずに送る）。host の外（LAN・インターネット）からは、`-p 127.0.0.1:…` で出すので、そもそも届かない。

## 初めて起こす

```sh
container system dns list                    # Apple Container だけ。domain box が出るか（出なければ、上の節）
container image pull ghcr.io/uraitakahito/four-keys:v0.3.0
container image inspect ghcr.io/uraitakahito/four-keys:v0.3.0 | grep -o 'sha256:[0-9a-f]*'   # release の digest がこの中にあるか
container volume create four-keys-data-v1
container run -d --name four-keys.box -p 127.0.0.1:8807:8080 -v four-keys-data-v1:/data -m 200M --cpus 1 ghcr.io/uraitakahito/four-keys:v0.3.0
```

- digest の見方: `container image inspect` の行が出す値のどれかが、release の digest と同じならよい（ほかは、image の層などの digest）。Apple Container の `container image list` に出る digest は、Apple Container が付ける別の値なので、比べるのに使わない。
- `container volume create` は初めての時だけ。2 度目からは、volume はもうある。
- 起きる時に、まだ当てていない移行の SQL（`crates/server/migrations/`）を DB に当てる。
- 起こした後、計測対象のリポジトリを CLI で足す（[CLI](cli.md) の「repo」）。

> [!WARNING]
> `-p` には必ず `127.0.0.1:` を書く。`-p 8807:8080` と書くと LAN に開く。

## 止める・起こし直す

```sh
container stop four-keys.box
container start four-keys.box
```

- 止める合図（SIGTERM）で、走っている問い合わせを終えてから閉じる。
- host を起こし直すと止まったままになる。container ランタイムを起こした（Apple Container は `container system start`）後に `container start four-keys.box` を打ち、「確かめる」をする。

## 確かめる

1. `container list` で `four-keys.box` が `running`（Docker・Podman は `docker ps`・`podman ps` で `Up …`）。
2. `curl -s http://127.0.0.1:8807/healthz` が `{"status":"ok","version":"<version>","now":"…"}` を返す（`version` が起こしたバージョン）。
3. `lsof -nP -iTCP:8807 -sTCP:LISTEN` が `127.0.0.1:8807` だけを出す（`*:` で始まる行があれば LAN に開いている）。何も出ない時は `sudo` を付ける（Linux の Docker のように、root の process が待ち受ける container ランタイムでは、付けないと出ない）。
4. `container logs four-keys.box` に、`four-keys <version> listen=0.0.0.0:8080 db=/data/four-keys.db` の行がある。
5. `four-keys repo list`（CLI）か `curl -s http://127.0.0.1:8807/api/repos` が、足した repo を返す。
6. ほかの container から名 `four-keys.box` が引ける（Apple Container の時。名で呼ぶ lightboard などのため）。起こし直した後は、host の port が戻っても、DNS が新しい IP を答えるまで 1 分を超えることがある（2026-12-25 に、ほかの container の起こし直しで約 76 秒）。下の 2 行目が、`container list` に出る `four-keys.box` の IP を返せば引けた。何も返らない・前の IP が返る間は、10 秒ほど置いて打ち直す。3 分を過ぎても返らなければ、バージョンは戻さない（作り直すと同じ待ちがまた起きる）。`container system dns list` に `box` が在るかと、名で呼ぶ側がつながるかを見て、つながらなければ落ちとして知らせる（roster を使う host では `roster ask tpm`）。

   ```sh
   container network inspect default | grep ipv4Gateway   # DNS の番地（status.ipv4Gateway）
   dig +short @<dns-address> four-keys.box
   ```

## CLI を入れる

CLI（`four-keys`）は、使う環境で source から入れる（release に file は付けない）。four-keys の repo の clone の一番上で、出したバージョンの tag にして打つ:

```sh
git switch --detach v<version>
cargo install --path crates/cli --locked
four-keys repo list            # 既定の FOUR_KEYS_URL（http://127.0.0.1:8807）の server を呼ぶ
```

- 入るのは `~/.cargo/bin/four-keys`。Rust は `rust-toolchain.toml` のバージョン（rustup が入れる）。
- server を別の所で動かす時は、環境変数 `FOUR_KEYS_URL` か `--url` で名指す（[CLI](cli.md)）。
- バージョンを上げた時は、同じ 2 行を新しいバージョンの tag で打ち直す。

## DB を写して残す

**バージョンを上げる前と、volume に触る前**に取る。four-keys に写しを返す API は無いので、止めてから、volume を別の container に付けて写す（動いている間に写すと、書きかけの DB を写しうる。Apple Container では、volume を動いている container と同時に付けることもできない）。

```sh
container stop four-keys.box
container run --rm -v four-keys-data-v1:/data -v "<写しの folder>:/out" docker.io/library/rust:1.100.0-alpine sh -c 'cp /data/four-keys.db* /out/'
container start four-keys.box
```

- `<写しの folder>` は絶対 path で書く（名前だけを書くと、folder でなく、その名の volume と読む container ランタイムがある）。
- 動かす image は空で `cp` も無いので、写す時だけ、shell のある image を借りる（上は `Containerfile` の build の段と同じ物。何でもよい）。
- 写しには、記した障害・デプロイ・取り込んだ履歴のすべてが入る。この repo にも CI にも置かない（`.gitignore` と `.dockerignore` が `*.db` を外す）。

## バージョンを上げる

1. [CHANGELOG.md](https://github.com/uraitakahito/four-keys/blob/main/CHANGELOG.md) で、API と移行の SQL が変わるかを見る（移行が足されたバージョンは、当てた後に前のバージョンへ戻せない。前のバージョンは、知らない移行の当たった DB を開かない）。
2. 新しいバージョンの image を pull し、digest を release の値と見比べる（「初めて起こす」の `container image pull` と `container image inspect` の行のバージョンを替えて打つ）。
3. 「DB を写して残す」をする。
4. 止めて、container を消し、新しいバージョンで起こす。volume はそのまま付くので、data は残る。

   ```sh
   container stop four-keys.box
   container rm four-keys.box
   container run -d --name four-keys.box -p 127.0.0.1:8807:8080 -v four-keys-data-v1:/data -m 200M --cpus 1 ghcr.io/uraitakahito/four-keys:v<新しいバージョン>
   ```

5. 「確かめる」をする。駄目なら、`container stop four-keys.box`・`container rm four-keys.box` の後、前のバージョンで `container run` を打つ（移行が足されていなければ、同じ volume で起きる。足されていたら、3 の写しを戻す）。
6. 古い image は `container image rm` で消す。CLI も新しいバージョンで入れ直す（「CLI を入れる」）。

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
> `container volume rm four-keys-data-v1` は、**記した障害・デプロイ・取り込んだ履歴のすべてを消す**。GitHub と git から取り込んだ物は `four-keys sync` で取り直せるが、人とメンバーが記した障害と、送られた起こし直しの記録は戻らない。戻せるのは、前に取った写しからだけ。
>
> 消す前に、「DB を写して残す」をする。
