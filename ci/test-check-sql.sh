#!/usr/bin/env bash
# ci/check-sql.sh の試験: 当てるべき SQL（ci/testdata/bad-sql.rs・bad-sql.sql）を当てて exit 1 になるか、を見る。
# 終わりのコードだけでなく「NG: 行を書き替える」の行も見る（見られなかった時の exit 2 と分ける）。
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
for bad in "$here/testdata/bad-sql.rs" "$here/testdata/bad-sql.sql"; do
  set +e
  out=$("$here/check-sql.sh" "$bad" 2>&1)
  code=$?
  set -e
  if [ "$code" != 1 ] || ! printf '%s\n' "$out" | grep -q '^NG: 行を書き替える'; then
    printf '%s\n' "$out" >&2
    echo "NG: ci/check-sql.sh が $bad を当てなかった（終わりのコード ${code}）" >&2
    exit 1
  fi
done
echo "ci/check-sql.sh は、当てるべき SQL を当てた"
