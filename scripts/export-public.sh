#!/bin/bash
# Makes the repository that will be public: the files as they are on master, as one
# first commit, with none of the history behind them.
#   scripts/export-public.sh <new folder>
#
# Why a new repository and not this one made public: this one's history, pull
# requests and build logs were written while it was private. The files are what is
# meant to be published; what they need to say is in them and in docs/.
#
# It audits before it commits, and refuses on any finding. It creates nothing on
# GitHub: that step is a person's (docs/PUBLISHING.md).
set -euo pipefail
cd "$(dirname "$0")/.."
target="${1:-}"
[ -n "$target" ] || { echo "Usage: scripts/export-public.sh <new folder>"; exit 2; }
[ ! -e "$target" ] || { echo "$target already exists. Name a folder that doesn't."; exit 2; }
[ -z "$(git status --porcelain)" ] || { echo "There are uncommitted changes. Export only what is committed."; exit 1; }
branch="$(git symbolic-ref --short refs/remotes/origin/HEAD | sed 's@^origin/@@')"
git fetch -q origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse "origin/$branch")" ] || { echo "This is not origin/$branch. Export only what is merged."; exit 1; }

terms="$(scripts/personal-terms.sh)"
[ -n "$terms" ] || { echo "No personal words to look for (scripts/personal-terms.sh). An export is never checked against nothing."; exit 1; }

mkdir -p "$target"
git archive HEAD | tar -x -C "$target"
cd "$target"
git init -q -b master
git add -A

echo "Auditing $(git ls-files | wc -l | tr -d ' ') files..."
problems=0
problem() { echo "FOUND: $1"; problems=1; }

# The same search every pull request gets, on exactly what will be published.
scripts/check-public.sh || problems=1

# Things that have no place in a repository, whatever they hold.
while IFS= read -r file; do
  # By its name alone, wherever in the tree it is.
  case "${file##*/}" in
    .env*|*.p8|*.p12|*.pem|*.key|*.mobileprovision|*.sqlite|*.db|*.log|.DS_Store|local.json|personal-terms) problem "a file that shouldn't be published: $file" ;;
  esac
  # A link out of the repository would publish whatever it points at.
  [ -L "$file" ] && problem "a link, which can point outside the repository: $file"
  size=$(wc -c < "$file" | tr -d ' ')
  [ "$size" -gt 5000000 ] && problem "a large file ($((size / 1000000)) MB), worth a look: $file"
done < <(git ls-files)

# Pictures can carry text about who made them and where.
while IFS= read -r picture; do
  LC_ALL=C grep -a -q -E 'tEXt|iTXt|zTXt|eXIf|Exif|<x:xmpmeta' "$picture" && problem "a picture with hidden details (who, when, where): $picture"
done < <(git ls-files | grep -i -E '\.(png|jpe?g|gif|webp)$' || true)

# Who the first commit will say wrote it.
email="$(git config user.email || true)"
case "$email" in
  *@users.noreply.github.com) ;;
  *) problem "the commit would carry a real email address. Set: git config user.email <id+name>@users.noreply.github.com" ;;
esac
git config user.name | LC_ALL=C grep -q -i -E -- "$terms" && problem "the commit would carry a personal name as its author"

if [ "$problems" = 1 ]; then
  cd - >/dev/null
  rm -rf "$target"
  echo
  echo "REFUSED: fix what was found on master, then export again. Nothing was left behind."
  exit 1
fi

git commit -q -m "RSSTube for Linux, and the RSSTube server

YouTube without the algorithm: channels followed through public RSS feeds, an
ad-blocking player, no account. A TV app for the Steam Machine and Linux, and
the small server that keeps its library, which can also run on a home server
for every device in the house.

README.md says what it is and how to run it; docs/ has the rest."
echo
echo "Ready: $target holds one commit, $(git rev-parse --short HEAD), by $(git log -1 --format='%an <%ae>')."
echo "Next: docs/PUBLISHING.md, Going public."
