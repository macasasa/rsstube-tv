#!/bin/bash
# Builds the worker's container image (deploy/Dockerfile.worker) from a worker program
# that is already built, with the newest yt-dlp:
#   scripts/build-worker-image.sh <rsstube-worker-linux-x64> <image:tag> [version]
#   scripts/build-worker-image.sh --newest     only says which yt-dlp that would be
# Every tool is checked before it goes in: yt-dlp against its makers' signature
# (deploy/yt-dlp.key), deno against the fingerprint here, ffmpeg against its release's list.
set -euo pipefail
cd "$(dirname "$0")/.."
# yt-dlp's nightly builds: YouTube changes more often than the stable ones come.
nightly=https://github.com/yt-dlp/yt-dlp-nightly-builds/releases
ffmpeg=https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest
deno_version=2.9.9
deno_sha256=96d071a7efe3104f3aab665ea4cfd7be8268a9b0e1ecdb4648b0108da91dd909

# Where "the newest" leads: …/releases/tag/<version>.
ytdlp="$(curl -sSfL --retry 3 -o /dev/null -w '%{url_effective}' "$nightly/latest" | sed 's@.*/tag/@@')"
[[ "$ytdlp" =~ ^20[0-9]{2}\.[0-9]{2}\.[0-9]{2}(\.[0-9]+)?$ ]] || { echo "Can't tell the newest yt-dlp: $ytdlp"; exit 1; }
[ "${1:-}" != --newest ] || { echo "$ytdlp"; exit 0; }

program="${1:?Usage: scripts/build-worker-image.sh <rsstube-worker-linux-x64> <image:tag> [version]}"
image="${2:?Usage: scripts/build-worker-image.sh <rsstube-worker-linux-x64> <image:tag> [version]}"
version="${3:-}"
context="$(mktemp -d)"; downloads="$(mktemp -d)"
trap 'rm -rf "$context" "$downloads"' EXIT
fetch() { curl -sSfL --retry 3 -o "$downloads/$2" "$1/$2"; }

fetch "$nightly/download/$ytdlp" yt-dlp_linux.zip
fetch "$nightly/download/$ytdlp" SHA2-256SUMS
fetch "$nightly/download/$ytdlp" SHA2-256SUMS.sig
fetch "https://github.com/denoland/deno/releases/download/v$deno_version" deno-x86_64-unknown-linux-gnu.zip
fetch "$ffmpeg" ffmpeg-master-latest-linux64-gpl.tar.xz
fetch "$ffmpeg" checksums.sha256
(
  cd "$downloads"
  # A keyring with that one key in it: a good signature can only be theirs.
  export GNUPGHOME="$downloads/gnupg"; mkdir -m 700 "$GNUPGHOME"
  gpg --quiet --batch --import "$OLDPWD/deploy/yt-dlp.key" 2>/dev/null
  gpg --quiet --batch --verify SHA2-256SUMS.sig SHA2-256SUMS 2>/dev/null || { echo "REFUSED: yt-dlp $ytdlp isn't signed by its makers."; exit 1; }
  grep ' yt-dlp_linux.zip$' SHA2-256SUMS | sha256sum --check --quiet
  echo "$deno_sha256  deno-x86_64-unknown-linux-gnu.zip" | sha256sum --check --quiet
  grep ' ffmpeg-master-latest-linux64-gpl.tar.xz$' checksums.sha256 | sha256sum --check --quiet
)
unzip -q "$downloads/yt-dlp_linux.zip" -d "$context/yt-dlp"
unzip -q "$downloads/deno-x86_64-unknown-linux-gnu.zip" deno -d "$context"
mkdir "$downloads/ffmpeg"; tar -xf "$downloads/ffmpeg-master-latest-linux64-gpl.tar.xz" -C "$downloads/ffmpeg" --strip-components=1
cp "$downloads/ffmpeg/bin/ffmpeg" "$downloads/ffmpeg/bin/ffprobe" "$context/"
cp "$program" "$context/rsstube-worker"
chmod 755 "$context"/{rsstube-worker,deno,ffmpeg,ffprobe} "$context/yt-dlp/yt-dlp_linux"
mkdir "$context/work"
cat > "$context/NOTICE" <<NOTICE
This image holds programs by others, unchanged, each under its own licence:

yt-dlp $ytdlp, GPL-3.0-or-later as built: https://github.com/yt-dlp/yt-dlp-nightly-builds/releases/tag/$ytdlp
  Its source: https://github.com/yt-dlp/yt-dlp
FFmpeg ($("$context/ffmpeg" -version | head -n 1 | cut -d' ' -f3)), GPL-3.0-or-later as built: https://github.com/yt-dlp/FFmpeg-Builds
  Its source: https://git.ffmpeg.org/ffmpeg.git, at the commit its version names
Deno $deno_version, MIT: https://github.com/denoland/deno/tree/v$deno_version
Debian's packages: their licences are in /usr/share/doc, their source at https://sources.debian.org

rsstube-worker, GPL-3.0-only: https://github.com/macasasa/rsstube-tv
NOTICE
labels=(--label "org.opencontainers.image.revision=$(git rev-parse HEAD)" --label "work.myhappy.rsstube.yt-dlp=$ytdlp")
[ -z "$version" ] || labels+=(--label "org.opencontainers.image.version=$version")
docker build --quiet --platform linux/amd64 -f deploy/Dockerfile.worker -t "$image" "${labels[@]}" "$context"
# The tools run where they are going to: as that user, on a system that can't be written to.
docker run --rm --read-only --tmpfs /tmp --entrypoint sh "$image" -ec 'echo "yt-dlp $(yt-dlp --version)"; deno --version | head -n 1; ffmpeg -version | head -n 1 | cut -c1-60; ffprobe -version >/dev/null'
