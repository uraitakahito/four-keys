#!/usr/bin/env bash
# 表は足すだけ: Rust の source と移行の SQL に、行を書き替える・消す SQL と、守りの trigger を外す SQL が無いかを見る
# （DB の trigger も断る。後の移行で trigger を外して書き替える道も、ここで止める）。castlist の ci/check-sql.sh から写して広げた物。
# 見る形（大文字と小文字は問わない・改行をまたいでも見る）:
#   update <表> set ・ delete from ・ insert or replace ・ replace into ・ do update ・ drop trigger
# 1 つでも当たれば、file と行と「NG:」の行を出して exit 1。見られなかった（perl が起きない・読めない）時は exit 2。
# 使い方: ci/check-sql.sh [path…]（既定は crates/server/src の *.rs と crates/server/migrations の *.sql）
set -euo pipefail

if [ "$#" -eq 0 ]; then
  here=$(cd "$(dirname "$0")" && pwd)
  root=$(dirname "$here")
  set -- "$root/crates/server/src" "$root/crates/server/migrations"
fi

files=$(find "$@" -type f \( -name '*.rs' -o -name '*.sql' \) | LC_ALL=C sort) || {
  echo "NG: 見られなかった（find が落ちた: $*）" >&2
  exit 2
}
if [ -z "$files" ]; then
  echo "NG: 見る file が無い: $*" >&2
  exit 2
fi

# perl で file を丸ごと読み、改行をまたいで探す（macOS と Linux のどちらでも同じに動く）。
# 終わりのコード: 0 = 当てた・1 = 無い・ほか = 見られなかった（perl が無い・file を読めない）。
set +e
# shellcheck disable=SC2086
perl -0777 -ne '
  while (/\b(update\s+[\w."`]+\s+set|delete\s+from|insert\s+or\s+replace|replace\s+into|do\s+update|drop\s+trigger)\b/gi) {
    my $line = 1 + (substr($_, 0, $-[0]) =~ tr/\n//);
    (my $hit = $1) =~ s/\s+/ /g;
    print "$ARGV:$line: $hit\n";
    $found = 1;
  }
  END { exit($found ? 0 : 1) }
' $files >&2
code=$?
set -e
case "$code" in
  0)
    echo "NG: 行を書き替える・消す SQL か、trigger を外す SQL がある（表は足すだけ。crates/server/migrations の頭）" >&2
    exit 1
    ;;
  1) echo "書き替える・消す SQL は無い: $*" ;;
  *)
    echo "NG: 見られなかった（perl の終わりのコード ${code}）" >&2
    exit 2
    ;;
esac
