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
if [ -z "$terms" ] && [ "$require_terms" = yes ]; then
  echo "REFUSED: no personal words to look for. Set the PERSONAL_TERMS secret (docs/PUBLISHING.md)."
  echo "A release is never checked against nothing."
  exit 1
fi
# /home/deck is SteamOS's one user; /home/runner is GitHub's build machine: neither is a person.
paths='/Users/[A-Za-z0-9._-]+|/home/[a-z_][a-z0-9_-]*|[A-Za-z]:\\Users\\'
paths_ok='/home/(deck|runner)([^a-z0-9_-]|$)'

work="$(mktemp -d)"
found="$work/found"
trap 'rm -rf "$work"' EXIT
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
    if [ -n "$terms" ]; then
      hits="$(count "$file" "$terms" "" -i)"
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
