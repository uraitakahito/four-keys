#!/usr/bin/env bash
# 出したバージョンを書き写した所（本の run.md）のバージョンが、Cargo.toml のバージョンと同じかを見る。
# release の手順（docs/src/release.md）の 1 で、バージョンを上げる PR に書き写すのを忘れると、ここで落ちる（castlist で、出した後も
# run.md・index.md が前のバージョンのまま残ったため、castlist の同じ名の確かめを写した）。
#   見る形: image の名 `four-keys:v<バージョン>`（バージョンは `<数>.<数>.<数>`（4 つ以上の組も当てて落とす）と、付くなら `-rc.1` などの後ろ。
#   `v<version>` のような置き字は見ない）
#   1. 当たったバージョンが、全て Cargo.toml の初めの `version = "…"` の行の値と同じ
#   2. 見る file のどれにも、当たる物が 1 つはある（書き写す所を消して、確かめが空振りするのを止める）
# Cargo.toml のバージョンが pre-release（`-` の付く物。rc など）の時は、docs は前に出したバージョンを指したままにする
# （DevOps Engineer メンバーが起こすのは、出したバージョン）。その間は 1 の代わりに、当たったバージョンが全て同じで、pre-release でも、
# これから出すバージョン（1.3.0-rc.1 の時の 1.3.0）でもないことを見る。
# 1 つでも外れれば、file と行を出して exit 1。
# 使い方: ci/check-docs-version.sh [Cargo.toml の path [file…]]
#   （既定は repo の Cargo.toml と docs/src/run.md）
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cargo=${1:-$root/Cargo.toml}
[ "$#" -gt 0 ] && shift
if [ "$#" -eq 0 ]; then
  set -- "$root/docs/src/run.md"
fi

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$cargo" | head -1)
if [ -z "$version" ]; then
  echo "NG: $cargo に \`version = \"…\"\` の行が無い" >&2
  exit 1
fi

python3 - "$version" "$@" <<'PY'
import re, sys

version, files = sys.argv[1], sys.argv[2:]

prerelease = '-' in version
# バージョンの後ろの文の点（「…v2.2.2.」）をバージョンに含めず、v1.2.30・v1.2.3.4 の頭だけを当てることもしない（1.2.3.4 は 1.2.3.4 で当てて落とす）。
ver = r'(\d+(?:\.\d+){2,}(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?)(?![0-9A-Za-z]|\.[0-9A-Za-z])'
image = re.compile(r'four-keys:v' + ver)
bad, seen = [], []
for path in files:
    found = 0
    for n, line in enumerate(open(path, encoding='utf-8'), 1):
        for m in image.finditer(line):
            got = m.group(1)
            found += 1
            seen.append((got, f'{path}:{n}'))
            if prerelease:
                if '-' in got:
                    bad.append(f'{path}:{n}: pre-release のバージョン {got} を書いている（出したバージョンのままにする）: {line.strip()[:120]}')
                elif got == version.split('-')[0]:
                    bad.append(f'{path}:{n}: まだ出していないバージョン {got} を書いている（{version} の間は、出したバージョンのままにする）: {line.strip()[:120]}')
            elif got != version:
                bad.append(f'{path}:{n}: バージョンが {got}（Cargo.toml は {version}）: {line.strip()[:120]}')
    if found == 0:
        bad.append(f'{path}: 出したバージョンを書いた所（four-keys:v<バージョン>）が無い')
if prerelease:
    kinds = sorted({got for got, _ in seen})
    if len(kinds) > 1:
        bad.append(f'書き写したバージョンがそろっていない（{"・".join(kinds)}）: ' + '・'.join(f'{w} は {g}' for g, w in seen))
for b in bad:
    print(b, file=sys.stderr)
if bad:
    print(f'NG: 書き写したバージョンが Cargo.toml のバージョン {version} と合わない（上の行）。release の手順（docs/src/release.md）の 1 で、バージョンを上げる PR に一緒に直す', file=sys.stderr)
    sys.exit(1)
if prerelease:
    print(f'ok: Cargo.toml のバージョン {version} は pre-release。書き写したバージョンは、全て出したバージョン {seen[0][0]} でそろっている')
else:
    print(f'ok: 書き写したバージョンは、全て Cargo.toml のバージョン {version} と同じ')
PY
