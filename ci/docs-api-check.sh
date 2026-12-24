#!/usr/bin/env bash
# 作った本（mdbook build docs の出力）の「API」のページを Chrome で開き、OpenAPI のすべての操作が描かれたかを見る。
# Redoc が読めない・OpenAPI を読めない・mdBook が API のページを index.md のページで上書きした、を公開の前に落とす。
#   ci/docs-api-check.sh <本の folder>                    本を 127.0.0.1 で出し、ページを開いて見る（CI の docs の job が、build の後に流す）
#   ci/docs-api-check.sh --dom <DOM の file> <OpenAPI>   描いた DOM の写しを読む所だけを流す（Chrome は要らない。試験 ci/test-docs-api-check.sh が使う）
# 開くのは headless の Chrome の --dump-dom。init.js は OpenAPI を取ってから描くので、--virtual-time-budget で描き終わりまで待たせ、
# 欠けたら 3 回まで開き直す。当て方は、data-section-id が operation/<名> で終わる要素（Redoc は分類ごとの
# tag/<分類>/operation/<名> も付けるので、完全な一致には頼らない）。
# Chrome を起こす命令は DOCS_API_CHROME で替えられる（空白で区切り、後ろに Chrome の引数を足す）。
# 既定は google-chrome・chromium・chromium-browser の初めに見つかった物（GitHub の ubuntu の runner には google-chrome が在る）。
# Chrome が要るので、push の確かめには入れない（DOM を読む所の試験は入れる）。
# 要る物: jq・python3（本を出す）・Chrome。
set -euo pipefail

ng() {
  echo "NG: $*" >&2
  exit 1
}

command -v jq >/dev/null || ng "jq が無い（OpenAPI を読むのに使う）"

# DOM の写し $1 に、OpenAPI $2 のすべての操作が在るか。在れば 0。欠けがあれば、欠けた名か訳を出して 1。
check_dom() {
  local dom=$1 spec=$2 want got missing total lack
  [ -s "$dom" ] || { echo "DOM が空"; return 1; }
  grep -q 'id="redoc-container"' "$dom" || { echo "redoc-container が無い（API のページでない）"; return 1; }
  want=$(jq -r '.paths[] | .[] | objects | .operationId // empty' "$spec" | sort -u)
  [ -n "$want" ] || { echo "OpenAPI に操作が無い"; return 1; }
  got=$(grep -oE 'data-section-id="([^"]*/)?operation/[A-Za-z0-9_]+"' "$dom" |
    sed -E 's|.*operation/([A-Za-z0-9_]+)"$|\1|' | sort -u || true)
  missing=$(comm -23 <(echo "$want") <(echo "$got"))
  total=$(echo "$want" | wc -l | tr -d ' ')
  if [ -n "$missing" ]; then
    lack=$(echo "$missing" | wc -l | tr -d ' ')
    echo "API のページに出ない操作: $(echo "$missing" | paste -sd ' ' -)（$((total - lack)) / ${total}）"
    return 1
  fi
  echo "API のページに、OpenAPI の操作がみな在る（${total} / ${total}）"
}

if [ "${1:-}" = "--dom" ]; then
  [ $# = 3 ] || { echo "使い方: ci/docs-api-check.sh --dom <DOM の file> <OpenAPI>" >&2; exit 2; }
  [ -f "$3" ] || ng "$3 が無い"
  jq -e . "$3" >/dev/null 2>&1 || ng "$3 を JSON として読めない"
  out=$(check_dom "$2" "$3") || ng "$out"
  echo "$out"
  exit 0
fi
[ $# = 1 ] || { echo "使い方: ci/docs-api-check.sh <本の folder> | --dom <DOM の file> <OpenAPI>" >&2; exit 2; }

book=$1
page=api-reference/index.html
spec=$book/api-reference/four-keys.openapi.json
[ -f "$book/$page" ] || ng "$book/$page が無い（mdbook build docs の後に流す）"
[ -f "$spec" ] || ng "$spec が無い"
grep -q 'id="redoc-container"' "$book/$page" || ng "$book/$page が API のページでない（mdBook が index.md のページで上書きした？）"

if [ -n "${DOCS_API_CHROME:-}" ]; then
  read -ra chrome <<<"$DOCS_API_CHROME"
else
  chrome=()
  for c in google-chrome chromium chromium-browser; do
    if command -v "$c" >/dev/null; then
      chrome=("$c")
      break
    fi
  done
  [ ${#chrome[@]} -gt 0 ] || ng "Chrome が無い（DOCS_API_CHROME で起こす命令を渡す）"
fi

work=$(mktemp -d)
server=
# 片付けても、終わりの状態（誤りで止まった時の 1 など）は替えない。
cleanup() {
  local status=$?
  if [ -n "$server" ]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT

# 本を 127.0.0.1 の空いた口で出す。口は、http.server の初めの行から読む。
python3 -I -u -m http.server 0 --bind 127.0.0.1 --directory "$book" >"$work/server.log" 2>&1 &
server=$!
port=
for _ in $(seq 50); do
  port=$(sed -nE 's/^Serving HTTP on .* port ([0-9]+) .*/\1/p' "$work/server.log")
  [ -z "$port" ] || break
  kill -0 "$server" 2>/dev/null || break
  sleep 0.2
done
[ -n "$port" ] || { cat "$work/server.log" >&2; ng "本を出す web サーバーが起きない"; }
url="http://127.0.0.1:$port/$page"

for try in 1 2 3; do
  "${chrome[@]}" --headless=new --no-sandbox --disable-gpu --virtual-time-budget=10000 --dump-dom "$url" \
    >"$work/dom.html" 2>"$work/chrome.log" || true
  if out=$(check_dom "$work/dom.html" "$spec"); then
    echo "${out}（${try} 回目）"
    exit 0
  fi
  echo "${try} 回目: $out" >&2
done
sed 's/^/  chrome| /' "$work/chrome.log" | tail -20 >&2
ng "$out"
