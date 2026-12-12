#!/bin/bash
# Looks for things that must never be in a public repo: a home folder's path, an
# email address, a private key, a home network's address, and (when given) a
# person's own words. One of several layers; the others are gitleaks on every commit
# and on GitHub, and reading the change.
#   scripts/check-public.sh           the files as they are now
#   scripts/check-public.sh <base>    also every commit since <base>: what it adds,
#                                     its message, and who it says wrote it
# The second form matters even though a PR is squashed: GitHub keeps a PR's own
# commits readable (refs/pull/N/head), so a file added and then removed is public too.
#
# Besides those, the words that are someone's own (a name, a device's name) are
# looked for: scripts/personal-terms.sh says which, from the PERSONAL_TERMS secret
# on GitHub and from this machine. Their matches are reported by place only, never
# printed, so a build log can't leak what it found.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
PERSONAL_TERMS="$(scripts/personal-terms.sh)"
public="$(scripts/personal-terms.sh --public)"
base="${1:-}"
# Each finding is reported from inside a pipeline, which can't set a variable out
# here: a file remembers that there was one.
found="$(mktemp)"
trap 'rm -f "$found"' EXIT

# What is looked for, and what is allowed although it looks the same.
#   /home/deck is SteamOS's one user, the same on every machine, and /home/runner
#   is GitHub's build machine: neither is a person.
#   The project's address (personal-terms.sh --public), GitHub's no-reply addresses
#   and example.com are public.
paths='/Users/[A-Za-z0-9._-]+|/home/[a-z_][a-z0-9_-]*|[A-Za-z]:\\\\Users\\\\'
paths_ok='/home/(deck|runner)([^a-z0-9_-]|$)'
emails='[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'
#   "user@www.youtube.com" is no address: it is a made-up login inside a web
#   address, in the test that such addresses are refused (server/src/fetch.rs).
#   Dependabot signs its commits off as GitHub's public support address.
emails_ok="$public"'|@users\.noreply\.github\.com|noreply@(github|anthropic)\.com|dependabot\[bot\] <support@github\.com>|@example\.(com|org|net)|://user@www\.youtube\.com'
keys='BEGIN [A-Z ]*PRIVATE KEY'
networks='(^|[^0-9.])(192\.168|10\.[0-9]{1,3}|172\.(1[6-9]|2[0-9]|3[01]))\.[0-9]{1,3}\.[0-9]{1,3}([^0-9]|$)'

# Lines from stdin ("place:text") that hold `pattern` somewhere `allowed` doesn't excuse.
offending() {
  local pattern="$1" allowed="${2:-}"
  if [ -n "$allowed" ]; then
    grep -E -- "$pattern" | while IFS= read -r line; do
      # Excused only when nothing is left once the allowed forms are taken out.
      if printf '%s\n' "$line" | sed -E "s#$allowed##g" | grep -qE -- "$pattern"; then printf '%s\n' "$line"; fi
    done
  else
    grep -E -- "$pattern"
  fi
}

report() {
  local what="$1" lines
  lines="$(cat)"
  [ -z "$lines" ] && return
  echo yes >> "$found"
  echo "FOUND: $what"
  printf '%s\n' "$lines" | cut -c1-200 | sed 's/^/  /'
}

# Saved YouTube pages and the lock file are other people's text, full of addresses
# that aren't ours; this file names the patterns. They are still searched for
# PERSONAL_TERMS.
skip=(':!test/fixtures' ':!server/tests/fixtures' ':!package-lock.json' ':!scripts/check-public.sh')

tree() { git grep -nIE -- "$1" -- . "${skip[@]}" 2>/dev/null; }
tree "$paths" | offending "$paths" "$paths_ok" | report "a home folder's path"
tree "$emails" | offending "$emails" "$emails_ok" | report "an email address"
tree "$keys" | report "a private key"
# The tests make up networks to test with; nowhere else has a reason to name one.
git grep -nIE -- "$networks" -- . "${skip[@]}" ':!test' ':!server/tests' 2>/dev/null | report "a private network address"
if [ -n "${PERSONAL_TERMS:-}" ]; then
  # A file whose own name holds a term is counted, not named. What holds one on
  # purpose (personal-terms.sh --public) is taken out first, in that form only.
  git grep -nIiE -- "$PERSONAL_TERMS" -- . 2>/dev/null | sed -E "s#$public##g" | grep -iE -- "$PERSONAL_TERMS" | cut -d: -f1,2 | grep -viE -- "$PERSONAL_TERMS" | report "a personal term (place only)"
  git ls-files | grep -icE -- "$PERSONAL_TERMS" | grep -v '^0$' | sed 's/$/ file(s), not named here/' | report "a personal term in a file's name"
fi

if [ -n "$base" ]; then
  range="$base..HEAD"
  # Added lines, each with the commit and file it came from.
  added() {
    git log --no-merges -p --format='commit %h' "$range" -- . "$@" | awk '
      /^commit / { commit = $2; next }
      /^\+\+\+ b\// { file = substr($0, 7); next }
      /^\+/ && !/^\+\+\+/ { print commit ":" file ":" substr($0, 2) }'
  }
  added "${skip[@]}" | offending "$paths" "$paths_ok" | report "a home folder's path, in a commit"
  added "${skip[@]}" | offending "$emails" "$emails_ok" | report "an email address, in a commit"
  added "${skip[@]}" | grep -E -- "$keys" | report "a private key, in a commit"
  added "${skip[@]}" ':!test' ':!server/tests' | grep -E -- "$networks" | report "a private network address, in a commit"

  messages="$(git log --format='%h:message:%B' "$range" | grep -v '^$')"
  printf '%s\n' "$messages" | offending "$paths" "$paths_ok" | report "a home folder's path, in a commit message"
  printf '%s\n' "$messages" | offending "$emails" "$emails_ok" | report "an email address, in a commit message"
  printf '%s\n' "$messages" | grep -E -- "$networks" | report "a private network address, in a commit message"

  # Commits are written under GitHub's no-reply address, never a real one.
  git log --format='%h:%ae%n%h:%ce' "$range" | sort -u | grep -vE '@users\.noreply\.github\.com$|:noreply@github\.com$' | report "a commit under a real email address"

  if [ -n "${PERSONAL_TERMS:-}" ]; then
    { added; git log --format='%h:message:%B%n%h:author:%an %cn' "$range"; } \
      | sed -E "s#$public##g" | grep -iE -- "$PERSONAL_TERMS" | cut -d: -f1 | sort -u | sed 's/$/ (commit)/' | report "a personal term, in a commit (commit only)"
  fi
fi

if [ -s "$found" ]; then
  echo
  echo "Take these out before this goes further. If one is public on purpose, allow it in scripts/check-public.sh."
  exit 1
fi
echo "Nothing personal found${base:+ (files and commits since $base)}${PERSONAL_TERMS:+, personal terms included}."
