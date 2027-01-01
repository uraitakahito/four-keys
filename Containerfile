# four-keys の image。build の段で静的な binary と許しの文の一覧を作り、動かす段は空の image に
# binary 1 つ・空の /data・/licenses（配る時に添える許しの文）だけを置く。
# server は crates/server（package four-keys・binary four-keys-server）。image の中の path は /four-keys-server。
# CLI（crates/cli の binary four-keys）は image に入れない（手元で cargo install する。docs/src/run.md）。
# build の段の Rust のバージョンは rust-toolchain.toml と合わせる（合わないと、build の中で別のバージョンを取りに行く）。
# image は、Docker の公式の image の写し（Amazon の ECR Public）から取る。Docker Hub は、CI の runner の共用の login が断られると、
# code と関わりなく build が落ちる。digest は Docker Hub の物と同じ。ECR Public が取りの量の上限で断った時は、CI と release が同じ digest を
# mirror.gcr.io から取って build に渡す（ci/pull-image.sh の --contexts）。上げ方は docs/src/development.md の「道具」。
FROM public.ecr.aws/docker/library/rust:1.100.0-alpine@sha256:8d0e82abfdf9a38071e07cabc5afba4ddbe077631a80e4e742a760c38beadc33 AS build
RUN apk add --no-cache musl-dev curl
# cargo-about（第三者の許しの文の一覧を作る道具）の release の binary。digest を確かめてから置く。
# バージョンを上げる時は、バージョンと 2 つの digest（release の *.sha256 の字）を一緒に替える。
RUN set -eu; arch="$(uname -m)"; \
    case "$arch" in \
      aarch64) sum=eb4d9ff6ebd2518152a8308729431a04b3836e71d2bd5ead7aea69f91a71162e ;; \
      x86_64) sum=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4 ;; \
      *) echo "cargo-about の digest が無い arch: $arch" >&2; exit 1 ;; \
    esac; \
    name="cargo-about-0.9.3-$arch-unknown-linux-musl"; \
    curl -fsSLo /tmp/cargo-about.tar.gz "https://github.com/EmbarkStudios/cargo-about/releases/download/0.9.3/$name.tar.gz"; \
    echo "$sum  /tmp/cargo-about.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/cargo-about.tar.gz -C /usr/local/bin --strip-components=1 "$name/cargo-about"; \
    rm /tmp/cargo-about.tar.gz
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p four-keys --bin four-keys-server && mkdir /data
# 許しの文: 第三者の crate の一覧（cargo-about。about.toml・about.hbs）・Rust の std とその依存（toolchain が持つ
# COPYRIGHT-library.html）・static に入る musl libc（licenses/musl-COPYRIGHT）・LICENSE も authors も持たない
# crate の著作権の行（licenses/third-party-holders.txt）・four-keys 自身の LICENSE。
# --frozen（offline）にするため、先に cargo fetch で全ての target の crate を取る。
RUN cargo fetch --locked && mkdir /licenses \
 && cargo about generate --frozen --fail -m crates/server/Cargo.toml \
      -o /licenses/four-keys-server.third-party.txt about.hbs \
 && cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" /licenses/rust-std-COPYRIGHT.html \
 && cp licenses/musl-COPYRIGHT licenses/third-party-holders.txt /licenses/ \
 && cp LICENSE /licenses/four-keys-LICENSE

FROM scratch
COPY --from=build /src/target/release/four-keys-server /four-keys-server
# DB の置き場。動かす時に volume を付ける。
COPY --from=build /data /data
COPY --from=build /licenses /licenses
ENV FOUR_KEYS_DB=/data/four-keys.db FOUR_KEYS_LISTEN=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/four-keys-server"]
