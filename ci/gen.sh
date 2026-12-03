#!/usr/bin/env bash
# 定義（model/）から、server の骨（crates/four-keys-sdk/）と CLI が使う呼ぶ側の crate（crates/four-keys-client/）を作り直す。
# 生成した物は repo に入れ、手で直さない。castlist の ci/gen.sh（server）と callboard の ci/gen.sh（呼ぶ側）を合わせた物。
#   ci/gen.sh           作り直して 2 つの crate を置き換える
#   ci/gen.sh --check   作り直した物と、入れてある物が同じかを見る（CI が流す）。違えば exit 1
#   ci/gen.sh --diff    定義を、定義の入った最新の release の tag（v*。版の後ろに - の付く物（rc など）は除く）と比べ、壊す変わり（DANGER 以上）があれば exit 1（CI が流す）。
#                       定義の入った tag がまだ無ければ、比べずに通す
# 要る物: curl・unzip・jq・shasum か sha256sum・rustfmt（rustup。rust-toolchain.toml の版）。Smithy の CLI は JRE を同梱しているので、Java は要らない。
# 生成器の版は model/smithy-build.json に書く。そこに名指した Maven の物は、公開から 2 日たっていなければ使わない。
# 作るのは repo の中（model/build。git は無視）。字の並びは rust-toolchain.toml の版の rustfmt で整える（下の 4）。
# macOS の bash（3.2）でも動く書き方にする。
set -euo pipefail

SMITHY_VERSION=1.74.1
# release の digest（https://github.com/smithy-lang/smithy/releases/tag/1.74.1）。
# 版は model/smithy-build.json の trait の package（smithy-aws-traits など）と同じにする。上げる時は 2 か所と digest を一緒に替える。
sha_for() {
  case "$1" in
    darwin-aarch64) echo ebb5e931936aa503055b4620c4981319f2b060656482553ada0151235ff0f1ac ;;
    darwin-x86_64) echo 06b5fa6660fd3ab0281511af1d04f3128e10fa6220c552bc2b94ff18d660886d ;;
    linux-aarch64) echo c563b5387c66fe04b8c459178dfcc08316798bc107c03fd92474dd8a0c028850 ;;
    linux-x86_64) echo 6b50c0b9f2443400bb7115b9badb54b3609816ec5fb4f625954eadd2f6b2f52a ;;
    *) return 1 ;;
  esac
}
MIN_AGE_SECONDS=$((2 * 24 * 60 * 60))
# つなぎの一時の失敗（github.com や Maven Central への時間切れ）は、少し待って送り直す（AI-36 の台帳 #153）。
# 送り直すのは時間切れ・5xx・つなぐ前の断り。404 などの書き違いは早く落とす（--retry-all-errors は使わない）。
CURL_RETRY="--retry 5 --retry-connrefused --retry-delay 5 --connect-timeout 20"

root=$(cd "$(dirname "$0")/.." && pwd)
# 作る crate: 生成器の plugin の名と、置き場。
crates="rust-server-codegen:crates/four-keys-sdk rust-client-codegen:crates/four-keys-client"
check=false
diff_mode=false
case "${1:-}" in
  --check) check=true ;;
  --diff) diff_mode=true ;;
  "") ;;
  *) echo "使い方: ci/gen.sh [--check|--diff]" >&2; exit 2 ;;
esac

ng() {
  echo "NG: $*" >&2
  exit 1
}
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# 1. Smithy の CLI を取る（版と digest を確かめ、cache に置く）。
os=$(uname -s | tr '[:upper:]' '[:lower:]')
arch=$(uname -m)
[ "$arch" = arm64 ] && arch=aarch64
platform="$os-$arch"
want=$(sha_for "$platform") || ng "Smithy の CLI の無い機械: $platform"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/four-keys-smithy/$SMITHY_VERSION-$platform"
smithy="$cache/smithy-cli-$platform/bin/smithy"
# cache（手元の folder と、CI の actions/cache）には、取った zip を残す。毎回 zip の digest を見てから、zip から開き直す
# （開いた物を cache から戻してそのまま使うと、digest を見ないまま走らせることになるため）。
zip="$cache/cli.zip"
if [ ! -f "$zip" ] || [ "$(sha256 "$zip")" != "$want" ]; then
  rm -rf "$cache"
  mkdir -p "$cache"
  curl -fsSL $CURL_RETRY -o "$zip" "https://github.com/smithy-lang/smithy/releases/download/$SMITHY_VERSION/smithy-cli-$platform.zip"
  got=$(sha256 "$zip")
  [ "$got" = "$want" ] || ng "Smithy の CLI の digest が違う（${got}。$want のはず）"
fi
rm -rf "$cache/smithy-cli-$platform"
unzip -q -o "$zip" -d "$cache"
[ -x "$smithy" ] || ng "Smithy の CLI の zip に bin/smithy が無い"

# 2. 生成器（Maven の物）が、公開から 2 日たっているか。
# 依存は JSON として読む（.maven.dependencies）。どれも group:artifact:版 の形でなければ断る。
# 公開の時刻は増えないので、一度 2 日を越えたと見た物は、cache に印を置き、次からは Maven Central に聞かない
# （CI で何度も流すと、Maven Central が 429 で断ることがあった）。
now=$(date -u +%s)
deps=$(jq -r '.maven.dependencies // [] | .[]' "$root/model/smithy-build.json") || ng "model/smithy-build.json を JSON として読めない"
[ -n "$deps" ] || ng "model/smithy-build.json に Maven の依存が無い"
aged="$cache/maven-aged"
mkdir -p "$aged"
for dep in $deps; do
  echo "$dep" | grep -Eqx '[a-zA-Z0-9._-]+:[a-zA-Z0-9._-]+:[0-9][a-zA-Z0-9._-]*' || ng "Maven の依存の形が違う: $dep"
  [ -f "$aged/$dep" ] && continue
  group=${dep%%:*}
  rest=${dep#*:}
  artifact=${rest%%:*}
  version=${rest#*:}
  pom="https://repo1.maven.org/maven2/$(echo "$group" | tr . /)/$artifact/$version/$artifact-$version.pom"
  modified=$(curl -fsSI $CURL_RETRY "$pom" | tr -d '\r' | sed -n 's/^[Ll]ast-[Mm]odified: //p')
  [ -n "$modified" ] || ng "$dep の公開の時刻を読めない（${pom}）"
  if date -u -d "$modified" +%s >/dev/null 2>&1; then
    published=$(date -u -d "$modified" +%s)
  else
    published=$(LC_ALL=C date -u -j -f '%a, %d %b %Y %H:%M:%S GMT' "$modified" +%s)
  fi
  [ $((now - published)) -ge $MIN_AGE_SECONDS ] || ng "$dep は公開から 2 日たっていない（${modified}）"
  : >"$aged/$dep"
done

# 3. 壊す変わりを見る（--diff）。
if $diff_mode; then
  base=""
  for tag in $(git -C "$root" tag --list 'v*' --sort=-version:refname | grep -v -- '-'); do
    if git -C "$root" cat-file -e "$tag:model/smithy-build.json" 2>/dev/null; then
      base=$tag
      break
    fi
  done
  if [ -z "$base" ]; then
    echo "定義の入った release の tag がまだ無いので、比べない"
    exit 0
  fi
  (cd "$root/model" && "$smithy" diff --mode git --old "$base" --severity DANGER) || ng "定義が $base から壊す形に変わった（上の DANGER・ERROR）"
  echo "定義は $base から壊す形に変わっていない"
  exit 0
fi

# 4. 作る（repo の中の model/build で。git は無視する）。
build="$root/model/build"
rm -rf "$build"
log="$build.log"
(cd "$root/model" && "$smithy" build --quiet >"$log" 2>&1) || {
  cat "$log" >&2
  rm -f "$log"
  ng "smithy build が落ちた"
}
rm -f "$log"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
bad=0
for pair in $crates; do
  plugin=${pair%%:*}
  dir=${pair#*:}
  made="$build/smithy/source/$plugin"
  out="$root/$dir"
  [ -f "$made/Cargo.toml" ] || ng "$plugin の crate が作られていない"
  # 字の並びを整える。生成器も cargo fmt を流すが、作る folder が workspace の外の扱いになって落ちる（warning で続く）ので、
  # ここで rustfmt を直に流す。repo の中で打つので、rust-toolchain.toml の版の rustfmt が使われる。
  (cd "$root" && find "$made" -name '*.rs' -print0 | xargs -0 rustfmt --edition 2021) || ng "rustfmt が落ちた（${plugin}）"
  # 生成した crate には clippy を掛けない。生成器が付ける断り（lib.rs の頭の allow）は、新しい Rust の lint に追いつかないので、
  # clippy の lint をまとめて外す 1 行を、頭に足す。
  lib="$made/src/lib.rs"
  [ -f "$lib" ] || ng "$plugin の lib.rs が無い"
  { echo '#![allow(clippy::all)]'; cat "$lib"; } >"$lib.new" && mv "$lib.new" "$lib"
  if [ "$plugin" = rust-client-codegen ]; then
    # 呼ぶ側の crate は、既定で https の client（rustls と aws-lc）を引く。CLI が呼ぶのは同じ機械の中の http:// だけなので、
    # 既定の features から外し、その 2 つの features も消す（TLS の crate を build せず、license の見張りにも入れない。callboard の t-x5y5 と同じ）。
    manifest="$made/Cargo.toml"
    for line in 'default = \["rt-tokio", "rustls", "default-https-client"\]' \
      'rustls = \["aws-smithy-runtime/tls-rustls"\]' \
      'default-https-client = \["aws-smithy-runtime/default-https-client"\]'; do
      grep -qx "$line" "$manifest" || ng "$plugin の Cargo.toml の features が、思った形でない（ci/gen.sh を見直す）: $line"
    done
    sed -e 's/^default = \["rt-tokio", "rustls", "default-https-client"\]$/default = ["rt-tokio"]/' \
      -e '/^rustls = \["aws-smithy-runtime\/tls-rustls"\]$/d' \
      -e '/^default-https-client = \["aws-smithy-runtime\/default-https-client"\]$/d' \
      "$manifest" >"$manifest.new" && mv "$manifest.new" "$manifest"
  fi
  if $check; then
    if ! diff -r "$made" "$out" >"$work/diff.txt"; then
      head -50 "$work/diff.txt" >&2
      echo "NG: $dir/ が定義と合わない。ci/gen.sh を流して、作り直した物を commit する" >&2
      bad=1
    else
      echo "$dir/ は定義（model/）と合っている"
    fi
  else
    rm -rf "$out"
    mkdir -p "$(dirname "$out")"
    cp -R "$made" "$out"
    echo "作り直した: $dir/"
  fi
done
[ "$bad" = 0 ] || exit 1
