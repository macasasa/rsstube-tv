#!/bin/bash
# Installs RSSTube from this folder (a USB drive) for the current user. No password
# and no internet needed. Run it from Desktop Mode, in Konsole:
#   bash /path/to/usb/install.sh
# Running it again updates the app; your library (~/.config/RSSTube) is kept.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
archive="$here/RSSTube-linux-__ARCH__.tar.gz"
apps="$HOME/Applications"
target="$apps/RSSTube"

[ -f "$archive" ] || { echo "Can't find $(basename "$archive") next to this script."; exit 1; }
mkdir -p "$apps"
rm -rf "$target" "$apps/RSSTube-linux-__ARCH__"
tar -xzf "$archive" -C "$apps"
mv "$apps/RSSTube-linux-__ARCH__" "$target"
chmod +x "$target/RSSTube"

# A menu entry, so it shows up in Desktop Mode's launcher and can be added to Steam.
desktop="$HOME/.local/share/applications/rsstube.desktop"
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

# Steam library pictures (cover, banner, background, logo). They are filed under the
# ID Steam gives the shortcut, so this only works once Steam knows the app. The app's
# own program runs the script (as plain Node), so nothing needs installing.
artwork() {
  ELECTRON_RUN_AS_NODE=1 "$target/RSSTube" "$target/resources/app/steam/apply-art.js" "$target/RSSTube" 2>/dev/null
}

if artwork; then
  # An update: Steam already has the shortcut, and adding it again would make a second one.
  echo "Already in Steam. Its artwork is up to date."
elif command -v steamos-add-to-steam >/dev/null 2>&1; then
  # SteamOS ships this helper; it puts the app in the Steam library (Non-Steam), which
  # is where Gaming Mode finds it.
  # When Steam isn't running, the helper starts it and stays with it until Steam
  # quits, printing all of Steam's own log. So it runs on its own (setsid: closing
  # Konsole must not close Steam), silently, and this script carries on.
  apart=nohup
  if command -v setsid >/dev/null 2>&1; then apart=setsid; fi
  "$apart" steamos-add-to-steam "$desktop" >/dev/null 2>&1 </dev/null &
  echo "Asked Steam to add RSSTube. Waiting for Steam (it may be starting)..."
  # Steam writes the new shortcut to disk a moment after it has it.
  placed=no
  for _ in $(seq 1 45); do
    if artwork; then placed=yes; break; fi
    sleep 2
  done
  if [ "$placed" = yes ]; then
    echo "Added to Steam, with its artwork. In Gaming Mode: Library, Non-Steam, RSSTube."
    echo "Steam shows the artwork after it restarts."
  else
    echo "Steam hasn't saved RSSTube yet. Look for it in Steam: Library, Non-Steam."
    echo "For the artwork, restart Steam and run this again."
  fi
else
  echo "To see it in Gaming Mode: in Steam, Games, Add a Non-Steam Game, RSSTube."
  echo "Then run this again to give it its artwork."
fi
echo "Installed in $target"
