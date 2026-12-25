#!/usr/bin/env bash
# ci/docs-api-check.sh の DOM を読む所（--dom）の試験。一時の folder に作り物の OpenAPI と DOM の写しを置き、通る形と落ちる形で打つ。
# Chrome は要らない。期待と違えば、その場合を出して exit 1。push の確かめと CI の job `test` が流す。
# 使い方: ci/test-docs-api-check.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/docs-api-check.sh"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0

# $1 は場合の名、$2 は期待する exit（0 か 1）、残りは script の引数。
# 落ちる場合は、exit 1 に加えて、script 自身の「NG: 」の行を求める（script が無くて落ちたのを、通ったと見ない）。
expect() {
  local name=$1 want=$2 got=0
  shift 2
  "$script" "$@" >"$work/out.txt" 2>&1 || got=$?
  if [ "$got" = 1 ] && ! grep -q '^NG: ' "$work/out.txt"; then got="1（NG: の行が無い）"; fi
  if [ "$got" = "$want" ]; then
    echo "ok: ${name}（exit ${got}）"
  else
    echo "NG: ${name}: exit ${got}（期待は ${want}）" >&2
    sed 's/^/  /' "$work/out.txt" >&2
    fail=1
  fi
}

# OpenAPI。引数は操作の名。
api() {
  local f=$work/$1 op n=0
  shift
  {
    printf '{"openapi":"3.1.0","paths":{'
    for op in "$@"; do
      [ "$n" -gt 0 ] && printf ','
      n=$((n + 1))
      printf '"/p%s":{"post":{"operationId":"%s","responses":{"200":{}}}}' "$n" "$op"
    done
    printf '}}\n'
  } >"$f"
}

# 描いた DOM の写し。引数は data-section-id の値（Redoc の形）。
dom() {
  local f=$work/$1 id
  shift
  {
    printf '<html><body><div id="redoc-container" data-spec-url="four-keys.openapi.json">\n'
    for id in "$@"; do
      printf '<div id="%s" data-section-id="%s"><h2>x</h2></div>\n' "$id" "$id"
    done
    printf '</div></body></html>\n'
  } >"$f"
}

api spec.json ListRepos PutRepo GetHealth
api prefix.json List ListRepos
api empty.json
dom both.html operation/ListRepos operation/PutRepo operation/GetHealth \
  "tag/計測対象のリポジトリ/operation/ListRepos" "tag/計測対象のリポジトリ/operation/PutRepo" "tag/動いているか/operation/GetHealth"
dom tagged.html "tag/repo/operation/ListRepos" "tag/repo/operation/PutRepo" "tag/health/operation/GetHealth"
dom short.html operation/ListRepos operation/PutRepo
dom longer.html operation/ListRepos
printf '<html><body><main><h1>API</h1><p>検索に当てる字</p></main></body></html>\n' >"$work/mdbook.html"
: >"$work/blank.html"

expect "操作がみな在る（2 つの形の id）" 0 --dom "$work/both.html" "$work/spec.json"
expect "分類の形の id だけでも当たる" 0 --dom "$work/tagged.html" "$work/spec.json"
expect "操作が 1 つ欠けた" 1 --dom "$work/short.html" "$work/spec.json"
expect "名の頭が同じ別の操作を数えない" 1 --dom "$work/longer.html" "$work/prefix.json"
expect "redoc-container が無い（mdBook のページ）" 1 --dom "$work/mdbook.html" "$work/spec.json"
expect "DOM が空（Chrome が何も出さない）" 1 --dom "$work/blank.html" "$work/spec.json"
expect "OpenAPI に操作が無い" 1 --dom "$work/both.html" "$work/empty.json"
expect "OpenAPI を JSON として読めない" 1 --dom "$work/both.html" "$work/both.html"

if [ "$fail" != 0 ]; then
  echo "NG: ci/docs-api-check.sh の試験が落ちた" >&2
  exit 1
fi
echo "ci/docs-api-check.sh の試験はみな通った"
