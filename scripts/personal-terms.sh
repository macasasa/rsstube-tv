#!/bin/bash
# Prints, as one regular expression (case ignored by its users), the words that are
# someone's own and must never be published: in a file, a commit, or a built program.
#
# They come from three places, joined:
#   PERSONAL_TERMS             the environment; on GitHub, the repository secret
#   ~/.config/rsstube/personal-terms   one word or pattern per line, on a developer's machine
#   this machine itself        the signed-in user's name and the machine's name, which
#                              are exactly what a build made here would carry
# Prints nothing when there are none. The words are not in the repo: they are
# themselves personal.
#
#   scripts/personal-terms.sh --public   prints instead what holds such a word on purpose
#
# The project's contact address is published on purpose (README, SECURITY, About), and
# it holds a person's first name, so it is excused in exactly this form and no other:
# the name alone, anywhere else, is still found. It is written here as it is published
# and made a pattern only when printed, so this file passes its own search too.
if [ "${1:-}" = --public ]; then
  printf '%s\n' 'niko@myhappy.work' | sed 's/[.]/\\./g'
  exit 0
fi
terms=()
[ -n "${PERSONAL_TERMS:-}" ] && terms+=("$PERSONAL_TERMS")
file="${HOME:-/nonexistent}/.config/rsstube/personal-terms"
if [ -r "$file" ]; then
  while IFS= read -r line; do
    line="${line%%#*}"; line="$(printf '%s' "$line" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')"
    [ -n "$line" ] && terms+=("$line")
  done < "$file"
fi
# Names every machine has, or that say nothing about a person, are not terms: they
# would match everywhere. On GitHub's own machines there is nobody to name.
if [ -z "${GITHUB_ACTIONS:-}" ]; then
  for word in "$(id -un 2>/dev/null)" "$(hostname -s 2>/dev/null)"; do
    case "$(printf '%s' "$word" | tr '[:upper:]' '[:lower:]')" in
      ''|root|runner|deck|user|admin|ubuntu|localhost|mac|macbook|imac) ;;
      *) [ "${#word}" -ge 4 ] && terms+=("$(printf '%s' "$word" | sed 's/[][\.^$*+?(){}|]/\\&/g')") ;;
    esac
  done
fi
[ "${#terms[@]}" -eq 0 ] && exit 0
(IFS='|'; printf '%s\n' "${terms[*]}")
