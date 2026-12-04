#!/bin/bash
# Installs RSSTube for the current user, or updates it, on any Linux. Nothing else to
# install, and the library (~/.config/RSSTube) is kept. No password, except once on
# Ubuntu (see allow_sandbox). Three ways to run it:
#
# - From the file "Install RSSTube" (Install-RSSTube.desktop), downloaded and opened
#   in SteamOS's Desktop Mode: it fetches this script from the newest release and runs
#   it with --gui, which asks with windows instead of a terminal.
# - In a terminal, on any Linux, the README's one line:
#     curl -fsSL https://myhappy.work/rsstube/install.sh | bash
#   (myhappy.work forwards to the newest release's install.sh). It downloads the
#   newest release from GitHub. Piped like this, bash reads the script from curl, so
#   questions are asked on the terminal itself (/dev/tty), not on the script's input.
# - From a USB drive, next to RSSTube-linux-__ARCH__.tar.gz:
#     bash /path/to/usb/install.sh
#   Nothing is downloaded: the archive beside it is installed.
#
#   --gui          ask with windows (zenity, which SteamOS has) and say how it went in one
#   --steam        add RSSTube to Steam without asking
#   --no-steam     don't add RSSTube to Steam
#   --desktop      also put a shortcut on the desktop
#
# In a terminal it asks whether to add RSSTube to Steam, and only when Steam is
# installed. Steam from Flatpak or Snap is walled off from the rest of the computer
# and can't start a program installed here, so it isn't offered there.
#
# A download is checked against the release's SHA256SUMS before anything is replaced.
# Once installed, the app updates itself and checks every update against the
# project's signature (app/updater.js).
set -euo pipefail

ARCH="__ARCH__"
RELEASES="${RSSTUBE_DOWNLOAD:-https://github.com/macasasa/rsstube-tv/releases/latest/download}"
# The folder this file is in, for an archive beside it (a USB drive). Piped into bash
# it is in no folder, and an archive wherever the terminal happens to be isn't ours.
here=""
if [ -f "${BASH_SOURCE[0]:-}" ]; then here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"; fi
archive_name="RSSTube-linux-$ARCH.tar.gz"
apps="$HOME/Applications"
target="$apps/RSSTube"
desktop="$HOME/.local/share/applications/rsstube.desktop"

gui=no
steam=ask
shortcut=no
for argument in "$@"; do
  case "$argument" in
    --gui) gui=yes ;;
    --steam) steam=yes ;;
    --no-steam) steam=no ;;
    --desktop) shortcut=yes ;;
    *) echo "Unknown option: $argument"; exit 2 ;;
  esac
done
# Windows only where there is a screen and the tool to draw them. Asked for and not
# possible (no zenity, as on most Linux but SteamOS), the end is still said, in a
# notification: whatever opened the launcher shows no terminal.
gui_wanted="$gui"
if [ "$gui" = yes ] && { ! command -v zenity >/dev/null 2>&1 || [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; }; then gui=no; fi

# Whether there is a person at a terminal to ask: the output goes to one, and the
# terminal can be read even when the script itself arrives on the input (curl | bash).
terminal() { [ -t 1 ] && { : < /dev/tty; } 2>/dev/null; }

# Which Steam there is: native (SteamOS, or the system's own package), flatpak, snap
# or none. Only a native Steam can start a program from ~/Applications.
detect_steam() {
  if command -v steam >/dev/null 2>&1 || [ -d "$HOME/.local/share/Steam" ] || [ -e "$HOME/.steam/steam" ]; then
    steam_kind=native
  elif [ -d "$HOME/.var/app/com.valvesoftware.Steam" ] || { command -v flatpak >/dev/null 2>&1 && flatpak info com.valvesoftware.Steam >/dev/null 2>&1; }; then
    steam_kind=Flatpak
  elif [ -d "$HOME/snap/steam" ]; then
    steam_kind=Snap
  else
    steam_kind=none
  fi
}
detect_steam
# Where things are, in the words of the machine: SteamOS has Desktop Mode and Gaming Mode.
if grep -qs '^ID=steamos' /etc/os-release; then
  in_menu="Open it from the Desktop Mode menu."
  in_steam="In Gaming Mode: Library, Non-Steam, RSSTube."
else
  in_menu="Open it from your applications menu."
  in_steam="In Steam: Library, Non-Steam, RSSTube."
fi

# In a window: the progress line. In a terminal: a line.
step() { if [ "$gui" = yes ]; then echo "# $*"; else echo "$*"; fi; }
# What went wrong, said after (in a window: in the last one). The steps run inside
# `&&` lists, where `set -e` doesn't stop them, so each failure returns by itself.
fail() { echo "$*" >&2; return 1; }

# What there is to choose, asked once, before anything is done: in windows, or in the
# terminal when one is there to answer. Steam is offered only when it can be added.
ask() {
  if [ "$gui" = yes ]; then
    local choice rows=()
    if [ -d "$target" ]; then verb="Update"; else verb="Install"; fi
    if [ "$steam_kind" = native ] && [ "$steam" != no ]; then rows+=(TRUE "Add to Steam, with its cover, banner and logo"); fi
    rows+=("$( [ "$shortcut" = yes ] && echo TRUE || echo FALSE )" "Put a shortcut on the desktop")
    choice="$(zenity --list --checklist --title="$verb RSSTube" --width=560 --height=320 --hide-header \
      --text="RSSTube: YouTube without the algorithm, for the TV.\nYour library and settings are kept." \
      --column="" --column="" --separator="|" --ok-label="$verb" --cancel-label="Cancel" "${rows[@]}")" || exit 0
    case "$choice" in *Steam*) steam=yes ;; *) steam=no ;; esac
    case "$choice" in *desktop*) shortcut=yes ;; *) shortcut=no ;; esac
  elif [ "$steam" = ask ]; then
    steam=yes
    if [ "$steam_kind" = native ] && terminal; then
      local answer=""
      read -r -p "Steam is installed. Add RSSTube to Steam, with its cover, banner and logo? [Y/n] " answer < /dev/tty || true
      case "$answer" in [nN]*) steam=no ;; esac
    fi
  fi
}

# The archive to install: the one beside this script, or the newest release's,
# downloaded and checked.
fetch() {
  if [ -n "$here" ] && [ -f "$here/$archive_name" ]; then
    archive="$here/$archive_name"
    return
  fi
  command -v curl >/dev/null 2>&1 || { fail "Needs curl to download RSSTube."; return 1; }
  download="$(mktemp -d)"
  step "Downloading RSSTube…"
  curl -fsL --retry 2 -o "$download/$archive_name" "$RELEASES/$archive_name" || { fail "Couldn't download RSSTube. Check the internet connection."; return 1; }
  curl -fsL --retry 2 -o "$download/SHA256SUMS" "$RELEASES/SHA256SUMS" || { fail "Couldn't download RSSTube's checksums."; return 1; }
  step "Checking the download…"
  (cd "$download" && grep " $archive_name\$" SHA256SUMS | sha256sum --check --status) || { fail "The download was damaged. Nothing was changed."; return 1; }
  archive="$download/$archive_name"
}

unpack() {
  step "Installing…"
  mkdir -p "$apps" || { fail "Couldn't make $apps."; return 1; }
  # Into a folder of its own first: the app already there stays until the new one is whole.
  local fresh="$apps/.RSSTube-install"
  rm -rf "$fresh" "$apps/RSSTube-linux-$ARCH"
  mkdir -p "$fresh"
  tar -xzf "$archive" -C "$fresh" || { rm -rf "$fresh"; fail "The archive couldn't be unpacked (is the disk full?). Nothing was changed."; return 1; }
  [ -x "$fresh/RSSTube-linux-$ARCH/RSSTube" ] || { rm -rf "$fresh"; fail "The archive doesn't hold RSSTube. Nothing was changed."; return 1; }
  rm -rf "$target"
  mv "$fresh/RSSTube-linux-$ARCH" "$target" || { fail "Couldn't put RSSTube in $target."; return 1; }
  rm -rf "$fresh" "$apps/.RSSTube-old" "$apps/.RSSTube-update"
}

# A menu entry, so it shows up in Desktop Mode's launcher and can be added to Steam.
menu_entry() {
  mkdir -p "$(dirname "$desktop")"
  cat > "$desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=RSSTube
Comment=YouTube without the algorithm
Exec="$target/RSSTube"
Icon=$target/resources/app/ui/icon.png
Categories=AudioVideo;Video;
Terminal=false
ENTRY
  chmod +x "$desktop"
  if [ "$shortcut" = yes ]; then
    local folder
    folder="$(command -v xdg-user-dir >/dev/null 2>&1 && xdg-user-dir DESKTOP || echo "$HOME/Desktop")"
    mkdir -p "$folder"
    cp "$desktop" "$folder/RSSTube.desktop"
    chmod +x "$folder/RSSTube.desktop"
    # KDE opens a shortcut without asking once it is marked as trusted.
    command -v gio >/dev/null 2>&1 && gio set "$folder/RSSTube.desktop" metadata::trusted true 2>/dev/null || true
  fi
}

# Ubuntu (23.10 and later) lets a program use user namespaces, which Chromium's
# sandbox is built on, only when an AppArmor profile names it. Without one RSSTube's
# built-in browser refuses to start at all. The profile Ubuntu itself gives Chrome and
# VS Code says only that: this program may use them, and is otherwise unrestricted as
# before. Writing it into /etc needs the password once; an update finds it there.
# Never --no-sandbox instead: that would let a web page reach the person's files.
allow_sandbox() {
  local setting="${RSSTUBE_USERNS_SETTING:-/proc/sys/kernel/apparmor_restrict_unprivileged_userns}"
  local folder="${RSSTUBE_APPARMOR_DIR:-/etc/apparmor.d}"
  [ "$(cat "$setting" 2>/dev/null)" = 1 ] || return 0
  local program name profile draft user
  program="$(realpath "$target/RSSTube")"
  user="$(id -un)"
  name="rsstube-${user//[^A-Za-z0-9_.-]/_}"
  profile="$folder/$name"
  grep -qsF "\"$program\"" "$profile" && return 0
  draft="$(mktemp)"
  cat > "$draft" <<PROFILE
# Lets RSSTube's built-in browser keep web pages in Chromium's sandbox, which needs user
# namespaces: Ubuntu allows them only to a program with a profile. Written by
# RSSTube's installer for $program; delete this file to take it back.
abi <abi/4.0>,
include <tunables/global>

profile $name "$program" flags=(unconfined) {
  userns,

  include if exists <local/$name>
}
PROFILE
  local elevate=""
  # sudo in a terminal (or where it needs no password); a window for it otherwise.
  if [ "$gui" = no ] && command -v sudo >/dev/null 2>&1 && { terminal || sudo -n true 2>/dev/null; }; then
    elevate=sudo
    echo
    echo "Ubuntu needs your permission once: RSSTube's built-in browser keeps web pages in a"
    echo "protected sandbox, and Ubuntu allows that only to apps it has been told about."
  elif command -v pkexec >/dev/null 2>&1; then
    elevate=pkexec
    step "Asking Ubuntu's permission for the browser's sandbox…"
  fi
  # One command with the password: put the profile in place and load it now, so
  # RSSTube starts without a restart. ($1 and $2 are the inner shell's, on purpose.)
  # shellcheck disable=SC2016
  if [ -n "$elevate" ] && "$elevate" /bin/sh -c 'install -m 644 "$1" "$2" && apparmor_parser -r "$2"' sh "$draft" "$profile"; then
    rm -f "$draft"
    return 0
  fi
  rm -f "$draft"
  sandbox_note="RSSTube can't start yet: Ubuntu needs your permission for its built-in browser's sandbox. Run this installer again from a terminal and enter your password."
  return 0
}

# Asks a running Steam to add a non-Steam game, exactly as SteamOS's own
# steamos-add-to-steam does: the link names the menu entry (which gives Steam the
# name, icon and program), and the helper creates /tmp/addnonsteamgamefile first.
steam_link() {
  local text="$1" encoded="" c i
  local LC_ALL=C
  for ((i = 0; i < ${#text}; i++)); do
    c="${text:i:1}"
    case "$c" in [A-Za-z0-9._~-]) encoded+="$c" ;; *) printf -v c '%%%02X' "'$c"; encoded+="$c" ;; esac
  done
  touch /tmp/addnonsteamgamefile
  "$apart" steam "steam://addnonsteamgame/$encoded" >/dev/null 2>&1 </dev/null &
}

# Whether Steam is running: it writes its list of shortcuts when it quits, so the file
# may be written only while it isn't.
steam_running() {
  local comm name
  for comm in /proc/[0-9]*/comm; do
    read -r name < "$comm" 2>/dev/null || continue
    [ "$name" = steam ] && return 0
  done
  return 1
}

# Steam library pictures (cover, banner, background, logo). They are filed under the
# ID Steam gives the shortcut, so this only works once Steam knows the app. The app's
# own program runs the script (as plain Node), so nothing needs installing.
artwork() {
  ELECTRON_RUN_AS_NODE=1 "$target/RSSTube" "$target/resources/app/steam/apply-art.js" "$target/RSSTube" "$@" 2>/dev/null
}

# Waits for Steam to write down the shortcut it was just given, then gives it its
# pictures. Steam writes it to disk a moment after it has it.
art_when_added() {
  local _
  for _ in $(seq 1 "${RSSTUBE_STEAM_WAIT:-45}"); do
    if artwork; then return 0; fi
    sleep 2
  done
  return 1
}

add_to_steam() {
  case "$steam_kind" in
    none) finished="Installed. $in_menu"; return 0 ;;
    Flatpak | Snap)
      finished="Installed. $in_menu Your Steam is the $steam_kind version, which can't start apps from outside it, so RSSTube wasn't added to Steam."
      return 0 ;;
  esac
  [ "$steam" = yes ] || { finished="Installed. $in_menu"; return 0; }
  # When Steam isn't running, starting it stays with it until Steam quits, printing all
  # of Steam's own log. So it runs on its own (setsid: closing the window must not
  # close Steam), silently, and this script carries on.
  apart="nohup"
  if command -v setsid >/dev/null 2>&1; then apart=setsid; fi
  if artwork; then
    # An update: Steam already has the shortcut, and adding it again would make a second one.
    finished="Updated. $in_steam"
  elif command -v steamos-add-to-steam >/dev/null 2>&1; then
    step "Adding RSSTube to Steam…"
    # SteamOS ships this helper; it puts the app in the Steam library (Non-Steam), which
    # is where Gaming Mode finds it.
    "$apart" steamos-add-to-steam "$desktop" >/dev/null 2>&1 </dev/null &
    added_by_steam
  elif steam_running; then
    # Steam is open: it is asked, as SteamOS's helper asks it.
    step "Adding RSSTube to Steam…"
    steam_link "$desktop"
    added_by_steam
  elif artwork --add; then
    # Steam is closed: the shortcut is written into its list, which it reads when it starts.
    finished="Added to Steam, with its artwork. $in_steam"
  else
    finished="Installed. $in_menu To add it to Steam, open Steam once and sign in, then run this installer again."
  fi
}

added_by_steam() {
  if art_when_added; then
    finished="Added to Steam, with its artwork. $in_steam Steam shows the artwork after it restarts."
  else
    finished="Installed. Look for it in Steam: Library, Non-Steam. For its artwork, restart Steam and install once more."
  fi
}

work() {
  fetch && unpack && menu_entry && allow_sandbox && add_to_steam
  local done=$?
  [ -z "${download:-}" ] || rm -rf "$download"
  # What stops it from starting goes first.
  if [ -n "${sandbox_note:-}" ]; then finished="$sandbox_note
$finished"; fi
  [ "$done" = 0 ] && echo "$finished" > "$result"
  return "$done"
}

main() {
  ask
  result="$(mktemp)"
  if [ "$gui" = yes ]; then
    # The window shows each step; what went wrong is kept to say after.
    errors="$(mktemp)"
    set +e
    ( work 2>"$errors" ) | zenity --progress --pulsate --auto-close --no-cancel --title="RSSTube" --width=420 --text="Starting…"
    status=${PIPESTATUS[0]}
    set -e
    if [ "$status" = 0 ] && [ -s "$result" ]; then
      zenity --info --title="RSSTube" --width=420 --text="$(cat "$result")"
    else
      zenity --error --title="RSSTube" --width=420 --text="RSSTube could not be installed.\n\n$(grep -v '^#' "$errors" | tail -n 3)"
    fi
    rm -f "$errors" "$result"
    # Said in a window already: the launcher has nothing to add.
    exit 0
  fi
  status=0
  work || status=$?
  if [ "$gui_wanted" = yes ] && command -v notify-send >/dev/null 2>&1; then
    if [ "$status" = 0 ]; then notify-send RSSTube "$(cat "$result")"; else notify-send RSSTube "RSSTube could not be installed. Run install.sh in a terminal to see why."; fi
  fi
  [ "$status" = 0 ] || exit "$status"
  cat "$result"
  rm -f "$result"
  echo "Installed in $target"
}

# Everything runs from here, the last line: a copy cut off on the way runs nothing.
main
