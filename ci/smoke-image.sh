#!/usr/bin/env bash
# image が、空の image の中で起き、/healthz に答え、外の Host と browser からの書き込みを断り、
# API で書いて読み返せ、止める合図で自分から終わり、同じ volume で起こし直しても書いた物が読めるかを見る。
# API は /api の下で、断る答えは restJson1 の形（X-Amzn-Errortype）。
# 書いて読むのは repo の操作（PutRepo `PUT /api/repos/{owner}/{name}`・ListRepos `GET /api/repos`）。
# 使い方: ci/smoke-image.sh <image>
# container の名は smoke-four-keys にする（.claude/roles/config.jsonc の環境 four-keys の match（--name four-keys.box・
# -v four-keys-data* など）に当てないため）。
# 手元で流す時は、名と port を SMOKE_NAME・SMOKE_PORT で替えられる（既定は smoke-four-keys と 18807）。
set -euo pipefail

usage='使い方: ci/smoke-image.sh <image>'
image=${1:?$usage}
if [ $# -ne 1 ]; then
  echo "$usage" >&2
  exit 2
fi
name=${SMOKE_NAME:-smoke-four-keys}
port=${SMOKE_PORT:-18807}
url=http://127.0.0.1:$port
tmp=${RUNNER_TEMP:-/tmp}

up() {
  for _ in $(seq 1 40); do
    if curl -fsS "$url/healthz"; then return; fi
    sleep 0.5
  done
  return 1
}
# 後片付け: container と volume を消す（落ちた時は、消す前に log を出す）。
cleanup() {
  if docker inspect "$name" >/dev/null 2>&1; then docker logs "$name" || true; fi
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker volume rm "$name-data" >/dev/null 2>&1 || true
  if docker inspect "$name-prev" >/dev/null 2>&1; then docker logs "$name-prev" || true; fi
  docker rm -f "$name-prev" >/dev/null 2>&1 || true
  docker volume rm "$name-prev-data" >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker run -d --name "$name" -p "127.0.0.1:$port:8080" -v "$name-data:/data" "$image"
up | tee "$tmp/healthz.json"
jq -e '.status == "ok" and (.version | length > 0) and (.now | length > 0)' "$tmp/healthz.json" >/dev/null
code() { curl -s -o /dev/null -w '%{http_code}' "$@"; }
json='Content-Type: application/json'
repo='{"deployFrom":"container","image":"ghcr.io/smoke/one"}'
# Host が 127.0.0.1・localhost でない要求は 403（container の名で来た物も。読む側は Host を付け替える）。
test "$(code -H 'Host: evil.example' "$url/healthz")" = 403
test "$(code -H 'Host: four-keys.box:8080' "$url/api/repos")" = 403
# browser の中のページからの書く要求（Origin の付いた PUT）も 403。
test "$(code -X PUT -H 'Origin: https://evil.example' -H "$json" --data "$repo" "$url/api/repos/smoke/one")" = 403
# 断る答えは、生成した層の誤りと同じ restJson1 の形（header に型の名・本文は JSON の message）。
for header in 'Host: evil.example' 'Origin: https://evil.example'; do
  curl -s -D "$tmp/forbidden-head.txt" -o "$tmp/forbidden.json" -X PUT -H "$header" -H "$json" --data "$repo" "$url/api/repos/smoke/one"
  tr -d '\r' <"$tmp/forbidden-head.txt" | grep -qix 'x-amzn-errortype: forbidden'
  jq -e '.message | length > 0' "$tmp/forbidden.json" >/dev/null
done
# 断った物は書かれていない。
curl -fsS -o "$tmp/repos.json" "$url/api/repos"
jq -e '.repos == []' "$tmp/repos.json" >/dev/null
# 書いて読み返す（PutRepo は 200。同じ中身の送り直しも 200 で、行は増えない）。
test "$(curl -s -o "$tmp/repo.json" -w '%{http_code}' -X PUT -H "$json" --data "$repo" "$url/api/repos/smoke/one")" = 200
jq -e '.repo.name == "smoke/one" and .repo.deployFrom == "container" and .repo.image == "ghcr.io/smoke/one"' "$tmp/repo.json" >/dev/null
test "$(code -X PUT -H "$json" --data "$repo" "$url/api/repos/smoke/one")" = 200
read_back() {
  curl -fsS -o "$tmp/read.json" "$url/api/repos"
  jq -e '[.repos[] | .name + ":" + .deployFrom + ":" + .image] == ["smoke/one:container:ghcr.io/smoke/one"]' \
    "$tmp/read.json" >/dev/null
}
read_back
# 止める合図（SIGTERM）で、自分から終わるか（PID 1 は受け口が無いと合図を無視する）。
docker stop "$name"
test "$(docker inspect -f '{{.State.ExitCode}}' "$name")" = 0
# （grep -q に pipe でつながない: grep が先に終わると、書く側が SIGPIPE で落ち、pipefail で全体が落ちる）
logs=$(mktemp)
docker logs "$name" >"$logs" 2>&1
grep -q 'signal SIGTERM' "$logs"
grep -q 'four-keys stopped' "$logs"
rm -f "$logs"
# 起こし直した後も、volume の DB に書いた物が読める（当てた移行をもう一度当てようとして落ちない）。
docker start "$name"
up
read_back
# 出したバージョン（v0.2.1。release の本文の digest で固める）が書いた volume を、この image で開いて読めるか
# （バージョンを上げる時の形。出した移行の file を替えると、ここで断られる）。port は同じ物を使うので、先の container は止める。
docker stop "$name" >/dev/null
released=ghcr.io/uraitakahito/four-keys@sha256:cd7a18945c3b0958780e682e6d25c7054a41ec4abd20018d99047264c8595ebb
docker run -d --name "$name-prev" -p "127.0.0.1:$port:8080" -v "$name-prev-data:/data" "$released"
up
test "$(code -X PUT -H "$json" --data "$repo" "$url/api/repos/smoke/one")" = 200
docker stop "$name-prev" >/dev/null
docker rm "$name-prev" >/dev/null
docker run -d --name "$name-prev" -p "127.0.0.1:$port:8080" -v "$name-prev-data:/data" "$image"
up
read_back
echo "image は動く: ${image}"
