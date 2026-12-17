#!/usr/bin/env bash
# ci/check-api-errors.sh の試験。一時の folder に作り物の error.rs と OpenAPI を置き、通る形と落ちる形で打つ。
# 期待と違えば、その場合を出して exit 1。CI の job `test` が流す。
# 使い方: ci/test-check-api-errors.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/check-api-errors.sh"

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

# 生成器の形の error.rs。引数は「操作の名:v」（v なら ValidationException を持つ）か「操作の名」。
rs() {
  local f=$work/$1 op
  shift
  : >"$f"
  for op in "$@"; do
    printf '/// Error type for the `%s` operation.\n#[derive(::std::fmt::Debug)]\npub enum %sError {\n' "${op%%:*}" "${op%%:*}" >>"$f"
    [ "${op#*:}" = v ] && printf '    /// A standard error for input validation failures.\n    ValidationException(crate::error::ValidationException),\n' >>"$f"
    printf '    /// 本文が上限より大きい。\n    PayloadTooLarge(crate::error::PayloadTooLarge),\n}\n' >>"$f"
    # ほかの型の中の同じ字（変換の match の腕）は数えない。
    printf 'impl %sError {\n    pub fn name(&self) -> &str {\n        match self {\n            %sError::ValidationException(_) => "x",\n        }\n    }\n}\n' "${op%%:*}" "${op%%:*}" >>"$f"
  done
}

# OpenAPI。引数は rs と同じ形（v なら 400 を持つ）。
api() {
  local f=$work/$1 op n=0
  shift
  {
    printf '{"openapi":"3.1.0","paths":{'
    for op in "$@"; do
      [ "$n" -gt 0 ] && printf ','
      n=$((n + 1))
      printf '"/p%s":{"post":{"operationId":"%s","responses":{"200":{}' "$n" "${op%%:*}"
      [ "${op#*:}" = v ] && printf ',"400":{}'
      printf '}}}'
    done
    printf '}}\n'
  } >"$f"
}

rs good.rs PutA:v GetB ListC:v
api good.json PutA:v GetB ListC:v
api missing.json PutA:v GetB ListC
api extra.json PutA:v GetB:v ListC:v
api more.json PutA:v GetB ListC:v DropD
rs none.rs
api none.json
printf 'pub struct Nothing;\n' >"$work/shape.rs"

expect "400 を返す操作と OpenAPI の 400 が合う" 0 "$work/good.rs" "$work/good.json"
expect "定義の errors に ValidationException が漏れた" 1 "$work/good.rs" "$work/missing.json"
expect "OpenAPI にだけ 400 がある" 1 "$work/good.rs" "$work/extra.json"
expect "誤りの型の数が操作の数と違う" 1 "$work/good.rs" "$work/more.json"
expect "誤りの型が 0（OpenAPI も空）" 1 "$work/none.rs" "$work/none.json"
expect "誤りの型の形が読めない" 1 "$work/shape.rs" "$work/good.json"
expect "error.rs が無い" 1 "$work/absent.rs" "$work/good.json"
expect "OpenAPI を JSON として読めない" 1 "$work/good.rs" "$work/shape.rs"

if [ "$fail" != 0 ]; then
  echo "NG: ci/check-api-errors.sh の試験が落ちた" >&2
  exit 1
fi
echo "ci/check-api-errors.sh の試験はみな通った"
