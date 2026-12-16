#!/bin/bash
# What GitHub runs to build what is handed out, the same on every pull request and
# for a release: the package, the server by itself, a run of that server, and the
# search for anything personal. Arguments go to scripts/check-release.sh
# (--require-terms for a real release).
set -euo pipefail
cd "$(dirname "$0")/.."

bash scripts/package.sh x64
# The server by itself, for a home server (docs/SERVER.md).
cp dist/RSSTube-linux-x64/resources/app/bin/rsstube-server dist/usb/rsstube-server-linux-x64
# And the worker, which downloads videos for one.
scripts/build-worker.sh dist/usb/rsstube-worker-linux-x64

# The program that was just built, run: it starts, answers, and stops having saved.
data="$(mktemp -d)"
dist/usb/rsstube-server-linux-x64 --data "$data" --listen 127.0.0.1:18787 > "$data/log" 2>&1 &
server=$!
for attempt in $(seq 1 40); do curl -sf http://127.0.0.1:18787/api/status >/dev/null && break; sleep 0.25; done
curl -sf http://127.0.0.1:18787/api/status | grep -q '"needsSetup":true' || { echo "The built server did not answer."; cat "$data/log"; exit 1; }
kill -TERM "$server"; wait "$server" || true
grep -q "everything is saved" "$data/log" || { echo "The built server did not stop cleanly."; cat "$data/log"; exit 1; }
# One file that needs nothing installed.
if ldd dist/usb/rsstube-server-linux-x64 2>&1 | grep -q "=>"; then echo "The server needs libraries from the machine it runs on."; exit 1; fi
echo "The built server runs: started, answered, stopped, saved."

scripts/check-release.sh dist/usb "$@"
(cd dist/usb && sha256sum -- * > SHA256SUMS && cat SHA256SUMS)
