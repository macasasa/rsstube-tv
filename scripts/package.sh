#!/bin/bash
# Builds the Linux app on any machine (this Mac included) and lays out a folder to
# copy onto a USB drive:
#   dist/usb/RSSTube-linux-x64.tar.gz   the app, with its own Chromium: nothing to install
#   dist/usb/install.sh                 unpacks it on the Steam Machine and adds it to Steam
#   dist/usb/README.txt
#   dist/usb/Install-RSSTube.desktop    the same from the internet, with windows (Desktop Mode)
# The app is packed as a tar archive because USB drives (FAT, exFAT) can't hold the
# "executable" mark a Linux program needs; unpacking on the machine restores it.
set -euo pipefail
cd "$(dirname "$0")/.."
arch="${1:-x64}"

npm test

# The server is a Rust program, built here for Linux whatever this machine is
# (cargo-zigbuild brings the Linux linker). musl: one file with nothing to install,
# as the app itself is.
case "$arch" in
  x64) target=x86_64-unknown-linux-musl ;;
  arm64) target=aarch64-unknown-linux-musl ;;
  *) echo "Unknown architecture: $arch (x64 or arm64)"; exit 1 ;;
esac
command -v cargo >/dev/null 2>&1 || export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
# A program remembers the folders it was built in (for its error messages): the
# builder's home folder, with their name in it. Those are rewritten to names that
# say nothing, wherever this runs.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$PWD=/rsstube --remap-path-prefix=$HOME=/home"
# The C inside (SQLite, the encryption) has the same habit.
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME/.cargo=/cargo -ffile-prefix-map=$PWD=/rsstube -ffile-prefix-map=$HOME=/home"
cargo test --locked --manifest-path server/Cargo.toml
if [ "$(uname -s)" = Linux ] && rustup target list --installed 2>/dev/null | grep -qx "$target" && [ "$(uname -m | sed 's/aarch64/arm64/; s/x86_64/x64/')" = "$arch" ]; then
  # On Linux for the same kind of machine (how GitHub builds a release): no cross-linker needed.
  cargo build --locked --release --target "$target" --manifest-path server/Cargo.toml
else
  command -v cargo-zigbuild >/dev/null 2>&1 || { echo "Needs Rust with cargo-zigbuild and zig: see CLAUDE.md."; exit 1; }
  cargo zigbuild --locked --release --target "$target" --manifest-path server/Cargo.toml
fi
# --no-asar keeps the app as plain files, so the menu entry can point at its icon and
# anyone can read what runs.
rm -rf dist
npx electron-packager . RSSTube --platform=linux --arch="$arch" --out=dist --overwrite --prune=true --no-asar \
  --ignore='^/(test|scripts|dist|server|docs|\.git|\.github|\.gitignore|\.claude|CLAUDE\.md)($|/)'

# The app has no runtime dependencies; what pruning leaves behind is empty folders.
rm -rf "dist/RSSTube-linux-$arch/resources/app/node_modules"
# Without its tables the app would start in English and say nothing of it.
for language in de es fr it ja pt; do
  [ -s "dist/RSSTube-linux-$arch/resources/app/lang/$language.json" ] || { echo "lang/$language.json is missing from the package."; exit 1; }
done

# The server goes in beside the app's files, where app/backend.js looks for it. Not
# into this folder's own bin/: a Linux program there would be the one a run on this
# machine picks up.
mkdir -p "dist/RSSTube-linux-$arch/resources/app/bin"
cp "server/target/$target/release/rsstube-server" "dist/RSSTube-linux-$arch/resources/app/bin/rsstube-server"
chmod +x "dist/RSSTube-linux-$arch/resources/app/bin/rsstube-server"

mkdir -p dist/usb
# COPYFILE_DISABLE keeps macOS's "._" companion files out of the archive, and
# --no-xattrs its per-file attributes (com.apple.provenance), which Linux's tar
# answers with a warning for every file. Linux's own tar has the flag too.
# An archive also records who owned each file: the builder's user name. Every file
# is recorded as root's instead; the two kinds of tar spell that differently.
if tar --version 2>/dev/null | grep -q GNU; then nobody=(--owner=0 --group=0 --numeric-owner); else nobody=(--uid 0 --gid 0 --uname root --gname root); fi
COPYFILE_DISABLE=1 tar --no-xattrs "${nobody[@]}" -czf "dist/usb/RSSTube-linux-$arch.tar.gz" -C dist "RSSTube-linux-$arch"
sed "s/__ARCH__/$arch/g" scripts/install.sh > dist/usb/install.sh
cp scripts/USB-README.txt dist/usb/README.txt
# The one file to download and open on a Steam Machine (the x64 build's, which is the
# release's): it fetches install.sh from the newest release and runs it with windows.
[ "$arch" != x64 ] || cp scripts/Install-RSSTube.desktop dist/usb/Install-RSSTube.desktop
# Nothing leaves this folder with a name, a home folder or an address in it.
scripts/check-release.sh dist/usb
echo
echo "Ready: copy the contents of dist/usb/ to a USB drive."
du -sh dist/usb/*
