#!/bin/bash
# Builds the server's container image (deploy/Dockerfile) from a server program
# that is already built:
#   scripts/build-image.sh <rsstube-server-linux-x64> <image:tag> [version]
# Docker is handed that one file and an empty folder, nothing else of the machine.
set -euo pipefail
cd "$(dirname "$0")/.."
program="${1:?Usage: scripts/build-image.sh <rsstube-server-linux-x64> <image:tag> [version]}"
image="${2:?Usage: scripts/build-image.sh <rsstube-server-linux-x64> <image:tag> [version]}"
version="${3:-}"
context="$(mktemp -d)"
trap 'rm -rf "$context"' EXIT
cp "$program" "$context/rsstube-server-linux-x64"
# A file from a release download has lost its "may be run" mark; the image keeps the one set here.
chmod 755 "$context/rsstube-server-linux-x64"
mkdir "$context/data"
labels=(--label "org.opencontainers.image.revision=$(git rev-parse HEAD)")
[ -z "$version" ] || labels+=(--label "org.opencontainers.image.version=$version")
docker build --quiet --platform linux/amd64 -f deploy/Dockerfile -t "$image" "${labels[@]}" "$context"
