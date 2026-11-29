#!/bin/bash
# Installs RSSTube for the current user, or updates it. No password, nothing else to
# install, and the library (~/.config/RSSTube) is kept. Three ways to run it:
#
# - From the file "Install RSSTube" (Install-RSSTube.desktop), downloaded and opened
#   in Desktop Mode: it fetches this script from the newest release and runs it with
#   --gui, which asks with windows instead of a terminal.
# - From a USB drive, next to RSSTube-linux-__ARCH__.tar.gz, in Konsole:
#     bash /path/to/usb/install.sh
#   Nothing is downloaded: the archive beside it is installed.
# - Alone, in Konsole: it downloads the newest release from GitHub.
#
#   --gui          ask with windows (zenity, which SteamOS has) and say how it went in one
#   --no-steam     don't add RSSTube to Steam
#   --desktop      also put a shortcut on the desktop
#
# A download is checked against the release's SHA256SUMS before anything is replaced.
# Once installed, the app updates itself and checks every update against the
# project's signature (app/updater.js).
set -euo pipefail

ARCH="__ARCH__"
RELEASES="${RSSTUBE_DOWNLOAD:-https://github.com/macasasa/rsstube-tv/releases/latest/download}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
archive_name="RSSTube-linux-$ARCH.tar.gz"
apps="$HOME/Applications"
target="$apps/RSSTube"
desktop="$HOME/.local/share/applications/rsstube.desktop"

gui=no
steam=yes
shortcut=no
for argument in "$@"; do
  case "$argument" in
    --gui) gui=yes ;;
    --no-steam) steam=no ;;
    --desktop) shortcut=yes ;;
    *) echo "Unknown option: $argument"; exit 2 ;;
  esac
done
# Windows only where there is a screen and the tool to draw them.
if [ "$gui" = yes ] && { ! command -v zenity >/dev/null 2>&1 || [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; }; then gui=no; fi

# In a window: the progress line. In a terminal: a line.
step() { if [ "$gui" = yes ]; then echo "# $*"; else echo "$*"; fi; }
# What went wrong, said after (in a window: in the last one). The steps run inside
# `&&` lists, where `set -e` doesn't stop them, so each failure returns by itself.
fail() { echo "$*" >&2; return 1; }

# What there is to choose, asked once, before anything is done.
ask() {
  [ "$gui" = yes ] || return 0
  local choice
  if [ -d "$target" ]; then verb="Update"; else verb="Install"; fi
  choice="$(zenity --list --checklist --title="$verb RSSTube" --width=560 --height=320 --hide-header \
    --text="RSSTube: YouTube without the algorithm, for the TV.\nYour library and settings are kept." \
    --column="" --column="" --separator="|" --ok-label="$verb" --cancel-label="Cancel" \
    TRUE "Add to Steam, with its cover, banner and logo" \
    "$( [ "$shortcut" = yes ] && echo TRUE || echo FALSE )" "Put a shortcut on the desktop")" || exit 0
  case "$choice" in *Steam*) steam=yes ;; *) steam=no ;; esac
  case "$choice" in *desktop*) shortcut=yes ;; *) shortcut=no ;; esac
}

# The archive to install: the one beside this script, or the newest release's,
# downloaded and checked.
fetch() {
  if [ -f "$here/$archive_name" ]; then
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

# Steam library pictures (cover, banner, background, logo). They are filed under the
# ID Steam gives the shortcut, so this only works once Steam knows the app. The app's
# own program runs the script (as plain Node), so nothing needs installing.
artwork() {
  ELECTRON_RUN_AS_NODE=1 "$target/RSSTube" "$target/resources/app/steam/apply-art.js" "$target/RSSTube" 2>/dev/null
}

add_to_steam() {
  [ "$steam" = yes ] || { finished="Installed. Open it from the Desktop Mode menu."; return 0; }
  if artwork; then
    # An update: Steam already has the shortcut, and adding it again would make a second one.
    finished="Updated. In Gaming Mode: Library, Non-Steam, RSSTube."
  elif command -v steamos-add-to-steam >/dev/null 2>&1; then
    step "Adding RSSTube to Steam…"
    # SteamOS ships this helper; it puts the app in the Steam library (Non-Steam), which
    # is where Gaming Mode finds it.
    # When Steam isn't running, the helper starts it and stays with it until Steam
    # quits, printing all of Steam's own log. So it runs on its own (setsid: closing
    # the window must not close Steam), silently, and this script carries on.
    local apart=nohup
    if command -v setsid >/dev/null 2>&1; then apart=setsid; fi
    "$apart" steamos-add-to-steam "$desktop" >/dev/null 2>&1 </dev/null &
    # Steam writes the new shortcut to disk a moment after it has it.
    local placed=no
    for _ in $(seq 1 45); do
      if artwork; then placed=yes; break; fi
      sleep 2
    done
    if [ "$placed" = yes ]; then
      finished="Added to Steam, with its artwork. In Gaming Mode: Library, Non-Steam, RSSTube. Steam shows the artwork after it restarts."
    else
      finished="Installed. Look for it in Steam: Library, Non-Steam. For its artwork, restart Steam and install once more."
    fi
  else
    finished="Installed. To see it in Gaming Mode: in Steam, Games, Add a Non-Steam Game, RSSTube. Then install once more for its artwork."
  fi
}

work() {
  fetch && unpack && menu_entry && add_to_steam
  local done=$?
  [ -z "${download:-}" ] || rm -rf "$download"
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
  work
  cat "$result"
  rm -f "$result"
  echo "Installed in $target"
}

# Everything runs from here, the last line: a copy cut off on the way runs nothing.
main
