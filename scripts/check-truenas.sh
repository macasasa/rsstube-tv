#!/bin/bash
# Runs deploy/truenas.yaml for real, where Docker is (GitHub's machines; not this
# project's Mac), with a folder standing in for the dataset:
#   scripts/check-truenas.sh <the server program>
# It puts the program in the folder without its "may be run" mark and owned by the
# apps user, as a file copied onto a share arrives, starts the app as TrueNAS would,
# sets it up, restarts it, and looks that the library was kept. Then, in an empty
# dataset, that the app fetches the newest published release and runs it.
set -euo pipefail
cd "$(dirname "$0")/.."
program="${1:?Usage: scripts/check-truenas.sh <rsstube-server-linux-x64>}"
dataset="$(mktemp -d)"
cp "$program" "$dataset/rsstube-server-linux-x64"
chmod 644 "$dataset/rsstube-server-linux-x64"
sudo chown -R 568:568 "$dataset"
sudo chmod 755 "$dataset"
compose="$(mktemp -d)/compose.yaml"
# `dataset`: this run is of the program just built, not of a published release.
sed -e "s|/mnt/POOL/rsstube|$dataset|" -e "s|RSSTUBE_RELEASE: latest|RSSTUBE_RELEASE: dataset|" deploy/truenas.yaml > "$compose"
grep -q "$dataset:/data" "$compose" || { echo "The dataset line of deploy/truenas.yaml changed: update this check."; exit 1; }
grep -q "RSSTUBE_RELEASE: dataset" "$compose" || { echo "The release line of deploy/truenas.yaml changed: update this check."; exit 1; }
down() { docker compose -f "$compose" down -t 30 >/dev/null 2>&1 || true; }
trap down EXIT

answer() { curl -sf "http://127.0.0.1:8787$1" "${@:2}"; }
up() {
  docker compose -f "$compose" up -d --quiet-pull
  for attempt in $(seq 1 180); do answer /api/status >/dev/null 2>&1 && return 0; sleep 0.5; done
  echo "It did not start:"; docker compose -f "$compose" logs; exit 1
}

up
answer /api/status | grep -q '"needsSetup":true' || { echo "A new server should ask to be set up."; exit 1; }
answer / | grep -q '<main id="app">' || { echo "The server's page isn't served."; exit 1; }
password="check-$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
key="$(answer /api/setup -X POST -d "{\"name\":\"Check\",\"password\":\"$password\",\"device\":\"check\"}" | sed -n 's/.*"key":"\([^"]*\)".*/\1/p')"
[ -n "$key" ] || { echo "Setting it up failed."; exit 1; }
answer /api/library/createPlaylist -X POST -H "Authorization: Bearer $key" -d '["Kept"]' | grep -q '"name":"Kept"' || { echo "The library didn't take a change."; exit 1; }

# Stopped the way TrueNAS stops an app, it says it saved; started again, the library is there.
docker compose -f "$compose" stop -t 30
docker compose -f "$compose" logs | grep -q "everything is saved" || { echo "It did not stop cleanly:"; docker compose -f "$compose" logs; exit 1; }
up
answer /api/status | grep -q '"needsSetup":false' || { echo "The user was lost over a restart."; exit 1; }
answer /api/library/sidebar -X POST -H "Authorization: Bearer $key" -d '[]' | grep -q '"name":"Kept"' || { echo "The library was lost over a restart."; exit 1; }
sudo test -f "$dataset/library/rsstube.db" || { echo "The library file isn't in the dataset."; exit 1; }
[ "$(sudo stat -c %u "$dataset/library/rsstube.db")" = 568 ] || { echo "The library file isn't the apps user's."; exit 1; }
# Whether it can reach YouTube from inside the container (names, encryption). Said,
# not required: YouTube turns GitHub's machines away at times.
echo "A lookup from inside the container: $(answer /api/library/lookup -X POST -H "Authorization: Bearer $key" -d '["https://youtu.be/jNQXAC9IVRw"]' | cut -c1-120)"
echo "deploy/truenas.yaml runs: set up, changed, stopped saved, restarted with its library, as user 568 on a read-only system."

# An empty dataset, as on a new install: the app fetches the newest published
# release, keeps it in the dataset, and runs it.
down
dataset="$(mktemp -d)"
sudo chown 568:568 "$dataset"
sudo chmod 755 "$dataset"
sed "s|/mnt/POOL/rsstube|$dataset|" deploy/truenas.yaml > "$compose"
up
docker compose -f "$compose" logs | grep -q "Fetched the server program (latest release)" || { echo "It did not fetch the release:"; docker compose -f "$compose" logs; exit 1; }
published="$(curl -sfL https://github.com/macasasa/rsstube-tv/releases/latest/download/SHA256SUMS | grep ' rsstube-server-linux-x64$' | cut -d ' ' -f 1)"
[ "$(sudo sha256sum "$dataset/rsstube-server-linux-x64" | cut -d ' ' -f 1)" = "$published" ] || { echo "The dataset doesn't hold the published program."; exit 1; }
echo "An empty dataset fetched and ran the published release: $(answer /api/status)"
