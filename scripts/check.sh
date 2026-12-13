#!/bin/bash
# Runs one of the checks in this folder against the real app and prints what it said.
#   scripts/check.sh player-check.js [--debug-player]     (environment: OUT, VIDEOS, PANEL, STEPS; add --debug-skip-onboarding for the player check)
cd "$(dirname "$0")/.." || exit 1
script="$1"; shift
log="$(mktemp)"
# The checks read the screen in English, whatever this machine speaks, unless one is told a language.
case " $* " in *" --debug-language="*) language="" ;; *) language="--debug-language=en" ;; esac
npx electron . --in-memory --windowed $language "$@" --debug-run="scripts/$script" > "$log" 2>&1
grep -v "Content Security Policy\|report-only\|^\[[0-9]" "$log" | cut -c1-1600 | awk '!seen[$0]++'
rm -f "$log"
