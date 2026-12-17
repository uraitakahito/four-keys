#!/usr/bin/env bash
# 値の誤りの 400（ValidationException）を返す操作に、定義（model/）がみな 400 を書いているかを見る。
# server は、制約のある入力を持つ操作で 400 を返す。生成した server の骨（crates/four-keys-sdk/src/error.rs）は、
# そういう操作の誤りの型（`pub enum <操作>Error`）に ValidationException を持たせる（型が無いと、返す所の compile が落ちる）。
# 定義の errors に書き漏らすと、骨は返せるのに、ドキュメントの「API」のページ（OpenAPI）には 400 が出ない。
#   1. error.rs で ValidationException を持つ操作と、OpenAPI で 400 を持つ操作が同じ
#   2. error.rs の誤りの型の数が、OpenAPI の操作の数と同じで、0 でない（読み方が外れて、空のまま通るのを止める）
# 外れれば、操作の名を出して exit 1。Smithy は流さず、2 つの file だけを読む（push の確かめと CI の job `test` が流す）。
# 要る物: jq。
# 使い方: ci/check-api-errors.sh [error.rs の path OpenAPI の path]
#   （既定は crates/four-keys-sdk/src/error.rs と docs/src/api-reference/four-keys.openapi.json）
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
errors=${1:-$root/crates/four-keys-sdk/src/error.rs}
openapi=${2:-$root/docs/src/api-reference/four-keys.openapi.json}

ng() {
  echo "NG: $*" >&2
  exit 1
}

command -v jq >/dev/null || ng "jq が無い（OpenAPI を読むのに使う）"
[ -f "$errors" ] || ng "$errors が無い"
[ -f "$openapi" ] || ng "$openapi が無い"

# error.rs: `pub enum <操作>Error {` から `}` までを 1 つの型と読む。
all_rs=$(sed -n 's/^pub enum \([A-Za-z0-9]*\)Error {$/\1/p' "$errors" | sort)
with_rs=$(awk '
  /^pub enum [A-Za-z0-9]+Error \{$/ { op = $3; sub(/Error$/, "", op); next }
  /^\}/ { op = "" }
  op != "" && /^    ValidationException\(/ { print op }
' "$errors" | sort -u)

# OpenAPI: 操作（paths の下の method）ごとの operationId と、400 を持つか。
all_api=$(jq -r '.paths[][] | .operationId' "$openapi" | sort) || ng "$openapi を OpenAPI として読めない"
with_api=$(jq -r '.paths[][] | select(.responses["400"]) | .operationId' "$openapi" | sort) || ng "$openapi を OpenAPI として読めない"

n_rs=$(printf '%s' "$all_rs" | grep -c . || true)
n_api=$(printf '%s' "$all_api" | grep -c . || true)
[ "$n_rs" -gt 0 ] || ng "$errors に誤りの型（pub enum <操作>Error）が 1 つも無い（読み方が生成器の形と合わない）"
[ "$n_rs" = "$n_api" ] || ng "誤りの型の数（${n_rs}）が OpenAPI の操作の数（${n_api}）と違う（読み方が生成器の形と合わない）"

missing=$(comm -23 <(echo "$with_rs") <(echo "$with_api") | grep . || true)
extra=$(comm -13 <(echo "$with_rs") <(echo "$with_api") | grep . || true)
if [ -n "$missing" ]; then
  ng "400 を返すのに、定義の errors に ValidationException が無い操作: $(echo $missing)"
fi
if [ -n "$extra" ]; then
  ng "OpenAPI に 400 があるのに、server の骨が ValidationException を持たない操作: $(echo $extra)"
fi
echo "400（ValidationException）を返す $(printf '%s' "$with_rs" | grep -c . || true) の操作は、みな定義に書いてある（操作は ${n_api}）"
