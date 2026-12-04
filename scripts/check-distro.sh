#!/bin/bash
# Runs scripts/check-linux.sh in a container of another kind of Linux, as an ordinary
# user, with what a desktop of that kind has (GTK, NSS, sound, a screen by xvfb):
#   scripts/check-distro.sh archlinux:latest dist/usb
#   scripts/check-distro.sh fedora:latest dist/usb
# Chromium's sandbox needs user namespaces, which Docker's default filters refuse to
# a container; a desktop allows them, so the filters are off here.
set -euo pipefail
image="${1:?Usage: scripts/check-distro.sh <image> <release folder>}"
release="$(cd "${2:?Usage: scripts/check-distro.sh <image> <release folder>}" && pwd)"
repo="$(cd "$(dirname "$0")/.." && pwd)"
case "$image" in
  archlinux*) packages='pacman -Syu --noconfirm --needed --quiet nss gtk3 alsa-lib libcups mesa xorg-server-xvfb xorg-xauth' ;;
  fedora*) packages='dnf install -y -q nss gtk3 alsa-lib cups-libs mesa-libgbm /usr/bin/xvfb-run xauth util-linux tar gzip findutils' ;;
  *) echo "Unknown kind of Linux: $image"; exit 2 ;;
esac
docker run --rm --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  -v "$repo:/repo:ro" -v "$release:/release:ro" "$image" bash -c "
    set -e
    $packages > /tmp/packages.log 2>&1 || { tail -n 30 /tmp/packages.log; exit 1; }
    useradd -m person
    runuser -u person -- bash /repo/scripts/check-linux.sh /release"
