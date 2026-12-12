#!/bin/bash
# Looks through what is about to be handed out (the files in a release folder, and
# everything inside its archives) for anything personal, and refuses the release
# when it finds any:
#   scripts/check-release.sh <folder>        (--require-terms: fail when no personal words are known)
#
# What it looks for:
# - Who an archive says owned its files. Only root, which names nobody.
# - The words that are someone's own (scripts/personal-terms.sh), in every file,
#   built programs included: a program remembers the folders it was built in.
# - A home folder's path, in everything that is ours (the app's own files and the
#   server). Chromium's own files are left out of this one: they hold such paths as
#   examples, and are the same files everybody ships.
#
# Electron's own files, when they are byte for byte the ones Electron hands out
# (the archive the packager downloaded and checked, kept in its cache), are not
# searched at all: nothing of ours can be in a
# file we didn't change, and Chromium is large enough to hold almost any word, a
# person's name included. A file that differs by one byte is searched like any other.
#
# A match is reported by file and count, never printed: this runs where logs are public.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
require_terms=no
folder=""
for argument in "$@"; do
  case "$argument" in --require-terms) require_terms=yes ;; *) folder="$argument" ;; esac
done
[ -d "$folder" ] || { echo "Usage: scripts/check-release.sh <folder> [--require-terms]"; exit 2; }

terms="$("$here/personal-terms.sh")"
public="$("$here/personal-terms.sh" --public)"
if [ -z "$terms" ] && [ "$require_terms" = yes ]; then
  echo "REFUSED: no personal words to look for. Set the PERSONAL_TERMS secret (docs/PUBLISHING.md)."
  echo "A release is never checked against nothing."
  exit 1
fi
# /home/deck is SteamOS's one user; /home/runner is GitHub's build machine: neither is a person.
paths='/Users/[A-Za-z0-9._-]+|/home/[a-z_][a-z0-9_-]*|[A-Za-z]:\\Users\\'
paths_ok='/home/(deck|runner)([^a-z0-9_-]|$)'

# What Electron's own files look like, as fingerprints: taken from the archives of
# Electron for Linux that the packager downloaded (and checked against Electron's
# published checksums) to build the package.
sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
work="$(mktemp -d)"
found="$work/found"
trap 'rm -rf "$work"' EXIT
pristine=""
for cache in "${XDG_CACHE_HOME:-$HOME/.cache}/electron" "$HOME/Library/Caches/electron"; do
  [ -d "$cache" ] || continue
  while IFS= read -r -d '' archive; do
    mkdir -p "$work/electron"
    unzip -q -o "$archive" -d "$work/electron" 2>/dev/null || true
  done < <(find "$cache" -name 'electron-v*-linux-*.zip' -print0)
done
if [ -d "$work/electron" ]; then
  pristine="$(find "$work/electron" -type f -print0 | while IFS= read -r -d '' file; do sum "$file"; done | sort -u)"
  rm -rf "$work/electron"
fi
untouched=0

# How often a personal word is in `file`, text or program alike, leaving out what holds
# one on purpose (personal-terms.sh --public): each match is taken with the text around
# it, the public forms are taken out of that, and it counts if a word is still there.
count_terms() {
  LC_ALL=C grep -a -o -i -E -- "[^[:space:]\"'<>]{0,60}($terms)[^[:space:]\"'<>]{0,60}" "$1" 2>/dev/null \
    | LC_ALL=C sed -E "s#$public##g" | LC_ALL=C grep -a -c -i -E -- "$terms" || true
}
note() { echo "FOUND: $1" ; echo yes >> "$found"; }

# How often `pattern` is in `file`, text or program alike, once the allowed forms are taken out.
count() {
  local file="$1" pattern="$2" allowed="${3:-}" flags="${4:-}"
  if [ -n "$allowed" ]; then
    LC_ALL=C grep -a -o -E $flags -- "$pattern[^[:space:]\"']{0,40}" "$file" 2>/dev/null | LC_ALL=C grep -v -c -E -- "$allowed" || true
  else
    LC_ALL=C grep -a -c -E $flags -- "$pattern" "$file" 2>/dev/null || true
  fi
}

scan_tree() {
  local root="$1" label="$2" file relative hits
  while IFS= read -r -d '' file; do
    relative="$label${file#"$root"}"
    # Electron's own, unchanged: not ours to search. Never the app's own files.
    case "$relative" in
      */resources/app/*) ;;
      */RSSTube-linux-*/*)
        if [ -n "$pristine" ] && printf '%s\n' "$pristine" | grep -q -x -F -- "$(sum "$file")"; then untouched=$((untouched + 1)); continue; fi ;;
    esac
    if [ -n "$terms" ]; then
      hits="$(count_terms "$file")"
      [ "${hits:-0}" -gt 0 ] && note "a personal word, $hits time(s), in $relative"
      # A file's own name can hold one too.
      printf '%s' "${file#"$root"}" | LC_ALL=C grep -q -i -E -- "$terms" && note "a personal word in a file's name, under $label"
    fi
    # Ours: the release's own files, the app's files, the server. Not Chromium's.
    case "$relative" in
      */resources/app/*|"$label"/[!/]*)
        case "$relative" in */RSSTube-linux-*/*) case "$relative" in */resources/app/*) ;; *) continue ;; esac ;; esac
        hits="$(count "$file" "$paths" "$paths_ok")"
        [ "${hits:-0}" -gt 0 ] && note "a home folder's path, $hits time(s), in $relative" ;;
    esac
  done < <(find "$root" -type f -print0)
}

for archive in "$folder"/*.tar.gz "$folder"/*.tgz "$folder"/*.tar; do
  [ -f "$archive" ] || continue
  name="$(basename "$archive")"
  # Owner and group of every entry, as the archive records them. Linux's tar lists
  # them as one column (owner/group), the Mac's as two.
  owners="$(tar -tvf "$archive" 2>/dev/null | awk '{ if (index($2, "/")) print $2; else print $3 "/" $4 }' | sort -u | grep -v -x -E '(root|0)/(root|wheel|0)' || true)"
  [ -n "$owners" ] && note "$name records who owned its files ($(printf '%s\n' "$owners" | wc -l | tr -d ' ') different owner(s) that aren't root)"
  mkdir -p "$work/$name"
  tar -xf "$archive" -C "$work/$name" 2>/dev/null || note "$name could not be opened to look inside"
  scan_tree "$work/$name" "$name"
done
scan_tree "$folder" "$(basename "$folder")"

if [ -s "$found" ]; then
  echo
  echo "REFUSED: this release holds something personal. Nothing here may be handed out."
  exit 1
fi
echo "Release checked: nothing personal in $(find "$folder" -type f | wc -l | tr -d ' ') file(s) and their archives${terms:+, personal words included}."
if [ "$untouched" -gt 0 ]; then echo "($untouched of Electron's own files are exactly as Electron hands them out and were not searched.)"; fi
exit 0
