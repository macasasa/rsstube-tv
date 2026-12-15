#!/bin/bash
# Builds the server's image and runs deploy/truenas.yaml with it for real, where
# Docker is (GitHub's machines; on a Mac, with `colima start`), a folder standing in
# for the dataset:
#   scripts/check-truenas.sh <the server program> [version]
# It starts the app as TrueNAS would, waits for Docker to call it healthy, sets it
# up, restarts it, and looks that the library was kept. Then that the image runs by
# itself, with no dataset prepared. The image is left as `rsstube-server:check`,
# which is what a release publishes. The recipe's second service, the downloader, has
# a check of its own: scripts/check-worker.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
program="${1:?Usage: scripts/check-truenas.sh <rsstube-server-linux-x64> [version]}"
image=rsstube-server:check
scripts/build-image.sh "$program" "$image" "${2:-}" >/dev/null

# As root where the dataset's owner can be set that way (GitHub's machines); in a
# container otherwise, which can.
dataset="$(mktemp -d)"
if sudo -n true 2>/dev/null; then as_root() { sudo "$@"; }; else as_root() { docker run --rm -v "$dataset:$dataset" alpine:3 "$@"; }; fi
# A dataset the earlier recipe used still holds the program that recipe fetched.
touch "$dataset/rsstube-server-linux-x64"
as_root chown -R 568:568 "$dataset"
as_root chmod 755 "$dataset"
compose="$(mktemp -d)/compose.yaml"
sed -e "s|/mnt/POOL/rsstube|$dataset|" -e "s|image: ghcr.io/macasasa/rsstube-server:latest|image: $image|" deploy/truenas.yaml > "$compose"
grep -q "$dataset:/data" "$compose" || { echo "The dataset line of deploy/truenas.yaml changed: update this check."; exit 1; }
# The image just built, never one fetched from the registry.
grep -q "image: $image" "$compose" || { echo "The image line of deploy/truenas.yaml changed: update this check."; exit 1; }
down() { docker compose -f "$compose" down -t 30 >/dev/null 2>&1 || true; docker rm -f rsstube-alone >/dev/null 2>&1 || true; }
trap down EXIT

answer() { curl -sf "http://127.0.0.1:${port:-8787}$1" "${@:2}"; }
logs() { docker compose -f "$compose" logs; }
up() {
  docker compose -f "$compose" up -d --pull never rsstube
  for attempt in $(seq 1 60); do answer /api/status >/dev/null 2>&1 && return 0; sleep 0.5; done
  echo "It did not start:"; logs; exit 1
}
healthy() {
  for attempt in $(seq 1 60); do [ "$(docker inspect --format '{{.State.Health.Status}}' "$1")" = healthy ] && return 0; sleep 0.5; done
  echo "Docker never called it healthy:"; docker inspect --format '{{json .State.Health}}' "$1"; exit 1
}

up
healthy rsstube
answer /api/status | grep -q '"needsSetup":true' || { echo "A new server should ask to be set up."; exit 1; }
answer / | grep -q 'id="app"' || { echo "The server's page isn't served."; exit 1; }
password="check-$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
key="$(answer /api/setup -X POST -d "{\"name\":\"Check\",\"password\":\"$password\",\"device\":\"check\"}" | sed -n 's/.*"key":"\([^"]*\)".*/\1/p')"
[ -n "$key" ] || { echo "Setting it up failed."; exit 1; }
answer /api/library/createPlaylist -X POST -H "Authorization: Bearer $key" -d '["Kept"]' | grep -q '"name":"Kept"' || { echo "The library didn't take a change."; exit 1; }

# Stopped the way TrueNAS stops an app, it says it saved; started again, the library is there.
docker compose -f "$compose" stop -t 30
logs | grep -q "everything is saved" || { echo "It did not stop cleanly:"; logs; exit 1; }
up
answer /api/status | grep -q '"needsSetup":false' || { echo "The user was lost over a restart."; exit 1; }
answer /api/library/sidebar -X POST -H "Authorization: Bearer $key" -d '[]' | grep -q '"name":"Kept"' || { echo "The library was lost over a restart."; exit 1; }
as_root test -f "$dataset/library/rsstube.db" || { echo "The library file isn't in the dataset's library folder."; exit 1; }
[ "$(as_root stat -c %u "$dataset/library/rsstube.db")" = 568 ] || { echo "The library file isn't the apps user's."; exit 1; }
as_root test -f "$dataset/media/.rsstube-media" || { echo "The folder for videos wasn't set up in the dataset."; exit 1; }
# Whether it can reach YouTube from inside the container (names, encryption, with
# nothing in the image but the program). Said, not required: YouTube turns GitHub's
# machines away at times.
echo "A lookup from inside the container: $(answer /api/library/lookup -X POST -H "Authorization: Bearer $key" -d '["https://youtu.be/jNQXAC9IVRw"]' | cut -c1-120)"
echo "deploy/truenas.yaml runs: healthy, set up, changed, stopped saved, restarted with its library, as user 568 on a read-only system."

# The image by itself, as someone without TrueNAS runs it: nothing prepared, its
# library in a volume Docker makes.
docker compose -f "$compose" down -t 30 >/dev/null 2>&1
port=18787
docker run -d --name rsstube-alone -p "127.0.0.1:$port:8787" "$image" >/dev/null
healthy rsstube-alone
answer /api/status | grep -q '"needsSetup":true' || { echo "The image did not run by itself:"; docker logs rsstube-alone; exit 1; }
echo "The image runs by itself: $(answer /api/status)"
