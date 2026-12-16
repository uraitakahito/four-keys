#!/usr/bin/env bash
# 本の図を描く・描いた物が元より古くないかを見る。
#   元: docs/figures/<名>.json（Archify の図の JSON。今は ERD の erd.json だけ）
#   描いた物: docs/src/figures/<名>-light.svg と <名>-dark.svg（本は明るい色と暗い色で出し分ける。docs/src/db.md）と、
#             <名>.html（Archify の操作できる図。1 つの file で閉じ、本の図を押すと開く）
# 使い方:
#   ARCHIFY=<Archify の bin/archify.mjs の path> ci/docs-figures.sh   描き直す（node が要る。Archify のバージョンは下の ARCHIFY_VERSION）
#   ci/docs-figures.sh --check                                    SVG と HTML が元と合うかを見るだけ（node も Archify も要らない。push の前と CI）
# 描く時は、SVG と HTML の 2 行目に注 `<!-- 元: docs/figures/<名>.json sha256:<hash> Archify <バージョン> -->` を書く。
# --check は、この hash と元の今の中身の hash を比べ、違えば（元を直して描き直していない）落ちる。
# 描き方は docs/src/development.md の「本の図を描き直す」。
set -euo pipefail

ARCHIFY_VERSION=3.3.5
root=$(cd "$(dirname "$0")/.." && pwd)
check=false
if [ "${1:-}" = "--check" ]; then check=true; fi

shopt -s nullglob
sources=("$root"/docs/figures/*.json)
if [ "${#sources[@]}" -eq 0 ]; then
  echo "NG: docs/figures/ に図の元（*.json）が無い" >&2
  exit 1
fi

if ! $check; then
  archify=${ARCHIFY:?ARCHIFY に Archify の bin/archify.mjs の path を入れる}
  have=$(node -p 'require(process.argv[1]).version' "$(dirname "$archify")/../package.json")
  if [ "$have" != "$ARCHIFY_VERSION" ]; then
    echo "NG: Archify のバージョンが $have（$ARCHIFY_VERSION で描く。上げる時は、この file の ARCHIFY_VERSION を直して、図をみな描き直す）" >&2
    exit 1
  fi
fi

# macOS には sha256sum が無いので、shasum を使う（ci/gen.sh と同じ形）。
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

status=0
for src in "${sources[@]}"; do
  name=$(basename "$src" .json)
  rel=docs/figures/$name.json
  hash=$(sha256 "$src")
  if ! $check; then
    type=$(node -p 'require(process.argv[1]).diagram_type' "$src")
    tmp=$(mktemp -d)
    node "$archify" export-svg "$type" "$src" "$tmp/$name" --theme both --quality showcase >/dev/null
    node "$archify" render "$type" "$src" "$tmp/$name.html" --quality showcase >/dev/null 2>&1
  fi
  for out in "$name-light.svg" "$name-dark.svg" "$name.html"; do
    file=$root/docs/src/figures/$out
    note="<!-- 元: $rel sha256:$hash Archify $ARCHIFY_VERSION -->"
    if $check; then
      if [ ! -s "$file" ]; then
        echo "NG: docs/src/figures/$out が無い（ci/docs-figures.sh で描く）" >&2
        status=1
      elif [ "$(sed -n 2p "$file")" != "$note" ]; then
        echo "NG: docs/src/figures/$out が、元（$rel）の今の中身から描いた物でない（ci/docs-figures.sh で描き直して、元と一緒に commit する）" >&2
        status=1
      fi
    else
      # 1 行目（SVG は <?xml …?> か <svg …>、HTML は <!DOCTYPE html>）の次に注を入れる。
      { sed -n 1p "$tmp/$out"; echo "$note"; sed '1d' "$tmp/$out"; } > "$file"
      echo "描いた: docs/src/figures/$out"
    fi
  done
  if ! $check; then rm -r "$tmp"; fi
done

if $check && [ "$status" = 0 ]; then
  echo "OK: 本の図は元と合う（元 ${#sources[@]} つ）"
fi
exit "$status"
