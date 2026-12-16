#!/bin/bash
# Builds the worker program for Linux (worker/, the second program of a home server):
#   scripts/build-worker.sh <where to put it>
# One file that needs nothing installed, as the server is; the tools it drives are the
# image's (scripts/build-worker-image.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
to="${1:?Usage: scripts/build-worker.sh <file>}"
target=x86_64-unknown-linux-musl
command -v cargo >/dev/null 2>&1 || export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
# No trace of the folders it was built in (scripts/package.sh says why).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$PWD=/rsstube --remap-path-prefix=$HOME=/home"
export CFLAGS="${CFLAGS:-} -ffile-prefix-map=$HOME/.cargo=/cargo -ffile-prefix-map=$PWD=/rsstube -ffile-prefix-map=$HOME=/home"
if [ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] && rustup target list --installed 2>/dev/null | grep -qx "$target"; then
  cargo build --locked --release --target "$target" --manifest-path worker/Cargo.toml
else
  command -v cargo-zigbuild >/dev/null 2>&1 || { echo "Needs Rust with cargo-zigbuild and zig: see CLAUDE.md."; exit 1; }
  cargo zigbuild --locked --release --target "$target" --manifest-path worker/Cargo.toml
fi
cp "worker/target/$target/release/rsstube-worker" "$to"
