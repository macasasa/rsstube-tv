#!/bin/bash
# Installs a built release on this Linux as a person would, with Steam signed in but
# closed, and starts the installed app with its sandbox, as a person's desktop does:
#   scripts/check-linux.sh <release folder>
# Run as an ordinary user (Chromium refuses to run as root) with a screen or
# xvfb-run. GitHub runs it on Ubuntu itself and in Arch and Fedora containers
# (.github/workflows/checks.yml). On Ubuntu, where AppArmor holds back the sandbox,
# it also shows that the app can't start without the installer's profile, and can
# with it; that part needs sudo without a password, as GitHub's machines have.
set -euo pipefail
release="$(cd "${1:?Usage: scripts/check-linux.sh <release folder>}" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "FAILED: $*"; exit 1; }
[ "$(id -u)" != 0 ] || fail "run as an ordinary user: Chromium refuses to run as root"
. /etc/os-release
echo "On $PRETTY_NAME"

home="$work/home"
account="$home/.local/share/Steam/userdata/1001/config"
mkdir -p "$account"
program="$home/Applications/RSSTube/RSSTube"

# Installed from the folder, as from a USB drive, and added to the closed Steam.
HOME="$home" bash "$release/install.sh" --steam > "$work/install.log" 2>&1 < /dev/null || { cat "$work/install.log"; fail "installing"; }
cat "$work/install.log"
[ -x "$program" ] || fail "the program isn't installed"
grep -qa "RSSTube" "$account/shortcuts.vdf" || fail "the shortcut wasn't added to Steam"
grep -qa "\"$program\"" "$account/shortcuts.vdf" || fail "Steam's shortcut doesn't start the installed program"
[ "$(find "$account/grid" -name '*.png' | wc -l)" = 4 ] || fail "the artwork isn't in Steam's grid folder"
echo "Installed and added to Steam, with its 4 pictures."

start() {
  local log="$work/start.log"
  local display=()
  [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || display=(xvfb-run -a)
  HOME="$home" timeout 120 "${display[@]}" "$program" --in-memory --windowed --debug-skip-onboarding \
    --debug-run="$here/start-check.js" > "$log" 2>&1 && grep -q "^RSSTube started" "$log"
}
show_start() { grep -v "Content Security\|report-only" "$work/start.log" | tail -n 15; }

restricted="$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo 0)"
if [ "$restricted" = 1 ]; then
  profile="/etc/apparmor.d/rsstube-$(id -un)"
  [ -f "$profile" ] || fail "Ubuntu holds back the sandbox, and the installer wrote no AppArmor profile"
  echo "AppArmor profile written: $profile"
  if sudo -n true 2>/dev/null; then
    # Without the profile: the sandbox can't start, so neither can the app.
    sudo apparmor_parser -R "$profile"
    sudo rm "$profile"
    if start; then show_start; fail "the app started without the profile, so this check can't see the problem"; fi
    echo "Without the profile it can't start, as expected: $(grep -m1 -io 'sandbox[^.]*' "$work/start.log" || echo "no sandbox message")"
    # The installer run again (an update) puts it back.
    HOME="$home" bash "$release/install.sh" --steam > "$work/install.log" 2>&1 < /dev/null || { cat "$work/install.log"; fail "installing again"; }
    [ -f "$profile" ] || fail "installing again didn't write the profile"
  fi
fi

start || { show_start; fail "the installed app didn't start"; }
grep "^RSSTube started" "$work/start.log"
grep -q "sandboxed: yes" "$work/start.log" || fail "the app ran without its sandbox"

# Installed again over itself, as an update is: Steam keeps one shortcut.
HOME="$home" bash "$release/install.sh" --steam > "$work/again.log" 2>&1 < /dev/null || { cat "$work/again.log"; fail "installing again"; }
count="$(ELECTRON_RUN_AS_NODE=1 "$program" -e "
  const s = require('$home/Applications/RSSTube/resources/app/core/shortcuts.js');
  console.log(s.list(require('fs').readFileSync('$account/shortcuts.vdf')).length)")"
[ "$count" = 1 ] || fail "installing again made $count shortcuts"
grep -q "^Updated" "$work/again.log" || { cat "$work/again.log"; fail "installing again didn't say Updated"; }
echo "Installed again: one shortcut, and it said: $(head -n1 "$work/again.log")"
echo "RSSTube installs, joins Steam and starts on $PRETTY_NAME."
