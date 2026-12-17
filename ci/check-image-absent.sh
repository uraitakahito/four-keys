#!/usr/bin/env bash
# release の image を置く前に、同じ tag が registry に無いことを確かめる。無いと確かに分かった時だけ 0 で終わる。
#   0 = 無い（registry が、その tag は無い（MANIFEST_UNKNOWN）と答えた）。置いてよい。
#   1 = もうある。同じ tag を置き直さない。
#   3 = 決められない（網・認証・registry の不調など）。CHECK_IMAGE_TRIES 回聞いても決まらない時。置かない。
# 「聞けなかった」を「無い」と読むと、出した版の image を上書きしうるので、分からない時は止める。
# docker の「no such manifest」の字は、無い印に使わない: docker は、認証の落ち（401）や読めない答えを読み飛ばした後にも、
# この字で終わる。--debug を付けると、registry が返した元の誤りが「continuing on error (<型>) <誤り>」の行に出るので、そちらを見る。
# 使い方: ci/check-image-absent.sh <image>:<tag>
set -euo pipefail

if [ $# -ne 1 ] || [ -z "$1" ]; then
  echo "使い方: ci/check-image-absent.sh <image>:<tag>" >&2
  exit 2
fi
ref=$1
tries=${CHECK_IMAGE_TRIES:-3}
wait=${CHECK_IMAGE_WAIT:-5}

log=$(mktemp)
trap 'rm -f "$log"' EXIT
try=1
while true; do
  if docker --debug manifest inspect "$ref" >/dev/null 2>"$log"; then
    echo "NG: $ref は、もうある。同じ tag を置き直さない（版を上げて出し直す）" >&2
    exit 1
  fi
  if grep -qE '(^|continuing on error \(errcode\.[A-Za-z]+\) )manifest unknown' "$log"; then
    echo "ok: $ref は、まだ無い"
    exit 0
  fi
  echo "$ref が在るかを聞けない（${try} 回目）。docker の答え:" >&2
  # debug の行は、registry の元の誤りの行だけを出す。
  grep -E 'continuing on error|^error |level=(warning|error)' "$log" >&2 || true
  grep -vE 'level=debug' "$log" >&2 || true
  [ "$try" -lt "$tries" ] || break
  sleep "$wait"
  try=$((try + 1))
done
echo "NG: $ref が在るか無いかを決められない。何も置かずに止める（registry が戻ってから、落ちた job だけを流し直してよい）" >&2
exit 3
