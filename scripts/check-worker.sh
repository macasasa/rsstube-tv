#!/bin/bash
# Runs the whole of deploy/truenas.yaml for real, the server and the worker, as TrueNAS
# would: the worker waits to be let in, an admin allows it, it asks for work, and it
# is still known after both were stopped and started.
#   scripts/check-worker.sh <rsstube-server-linux-x64> <rsstube-worker-linux-x64> [version]
# YouTube isn't asked for anything: it turns GitHub's machines away. With
# DOWNLOAD=<videoID> it is, and the video has to arrive. The worker's image is left as
# `rsstube-worker:check`, which is what worker-image.yml publishes.
set -euo pipefail
cd "$(dirname "$0")/.."
usage="Usage: scripts/check-worker.sh <rsstube-server-linux-x64> <rsstube-worker-linux-x64> [version]"
scripts/build-image.sh "${1:?$usage}" rsstube-server:check >/dev/null
scripts/build-worker-image.sh "${2:?$usage}" rsstube-worker:check "${3:-}"

dataset="$(mktemp -d)"
if sudo -n true 2>/dev/null; then as_root() { sudo "$@"; }; else as_root() { docker run --rm -v "$dataset:$dataset" alpine:3 "$@"; }; fi
as_root chown -R 568:568 "$dataset"
compose="$(mktemp -d)/compose.yaml"
sed -e "s|/mnt/POOL/rsstube|$dataset|" -e "s|image: ghcr.io/macasasa/\(rsstube-[a-z]*\):latest|image: \1:check|" deploy/truenas.yaml > "$compose"
[ "$(grep -c 'image: rsstube-[a-z]*:check' "$compose")" = 2 ] || { echo "The image lines of deploy/truenas.yaml changed: update this check."; exit 1; }
trap 'docker compose -f "$compose" down -v -t 30 >/dev/null 2>&1 || true' EXIT
logs() { docker compose -f "$compose" logs; }
fail() { echo "$1"; logs; exit 1; }
answer() { curl -sf "http://127.0.0.1:8787$1" ${key:+-H "Authorization: Bearer $key"} "${@:2}"; }
until_true() { for attempt in $(seq 1 "$1"); do "${@:2}" >/dev/null 2>&1 && return 0; sleep 1; done; return 1; }
up() { docker compose -f "$compose" up -d --pull never; until_true 60 answer /api/status || fail "The server did not start:"; }
status() { answer /api/admin/downloads; }
waits() { status | grep -q '"waitingWorkers":\[{"code"'; }
works() { status | grep -q '"tool":"yt-dlp 20'; }
healthy() { [ "$(docker inspect --format '{{.State.Health.Status}}' rsstube-downloader)" = healthy ]; }

key=""; up
password="check-$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
key="$(answer /api/setup -d "{\"name\":\"Check\",\"password\":\"$password\",\"device\":\"check\"}" | sed -n 's/.*"key":"\([^"]*\)".*/\1/p')"
[ -n "$key" ] || fail "Setting it up failed."
[ "$(answer /api/admin/downloads/settings -d '{"on":true,"limitGB":5,"freeGB":1}')" = "{}" ] || fail "Downloads couldn't be turned on."
until_true 60 waits || fail "The worker never asked to be let in."
code="$(status | sed -n 's/.*"waitingWorkers":\[{"code":"\([A-Z0-9]*\)".*/\1/p')"
logs | grep -q "allow the code $code" || fail "The worker's log doesn't show its code, $code."
[ "$(answer /api/admin/downloads/approve -d "{\"code\":\"$code\"}")" = "{}" ] || fail "The worker couldn't be let in."
until_true 30 works || fail "The worker was let in and never asked for work."
until_true 60 healthy || fail "Docker never called the worker healthy:"
if [ -n "${DOWNLOAD:-}" ]; then
  answer /api/library/addVideo -d "[{\"videoID\":\"$DOWNLOAD\",\"title\":\"Check\"}]" >/dev/null
  answer /api/library/download -d "[[\"$DOWNLOAD\"]]" >/dev/null
  held() { answer /api/library/heldVideos -d '[]' | grep -q "$DOWNLOAD"; }
  until_true 300 held || fail "$DOWNLOAD did not arrive: $(answer /api/library/downloads -d '[]')"
  echo "Downloaded: $(as_root find "$dataset/media/library" -name '*.mp4')"
fi
docker compose -f "$compose" stop -t 30
up
until_true 40 works || fail "After a restart the worker wasn't known any more."
echo "deploy/truenas.yaml runs whole: the worker was let in by its code, asks for work as $(status | sed -n 's/.*"tool":"\([^"]*\)".*/\1/p'), and is known after a restart."
