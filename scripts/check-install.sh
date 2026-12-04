#!/bin/bash
# Runs the installer the three ways a person does, on Linux, against a built release
# folder, each time in a home folder of its own:
#   scripts/check-install.sh dist/usb
# From the folder (a USB drive), downloaded from a release (a small web server here
# stands in for GitHub), and with windows (a stand-in for zenity that answers as a
# person would and writes down what it was asked). Then that a damaged download
# changes nothing, and that the launcher file runs the same. Needs Linux (bash,
# curl, tar, python3): GitHub's machines, or a container on a Mac.
set -euo pipefail
release="$(cd "${1:?Usage: scripts/check-install.sh <release folder>}" && pwd)"
work="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null; rm -rf "$work"' EXIT

fresh_home() { local home="$work/home-$1"; mkdir -p "$home"; echo "$home"; }
installed_version() { node_or_grep "$1/Applications/RSSTube/resources/app/package.json"; }
node_or_grep() { sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$1" | head -n1; }
expected="$(tar -xzOf "$release/RSSTube-linux-x64.tar.gz" RSSTube-linux-x64/resources/app/package.json | sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' | head -n1)"
fail() { echo "FAILED: $*"; exit 1; }
# Ubuntu's sandbox rule is played by a file of our own (case 8): the runner's own
# setting must not send these installs to the real sudo.
echo 0 > "$work/userns-off"
export RSSTUBE_USERNS_SETTING="$work/userns-off"

# 1. From the folder, in a terminal: nothing downloaded.
home="$(fresh_home usb)"
HOME="$home" RSSTUBE_DOWNLOAD=http://127.0.0.1:9/nowhere bash "$release/install.sh" > "$work/usb.log" 2>&1 || { cat "$work/usb.log"; fail "installing from the folder"; }
[ "$(installed_version "$home")" = "$expected" ] || fail "the folder's version isn't installed"
[ -x "$home/Applications/RSSTube/RSSTube" ] || fail "the program isn't runnable"
grep -q "Exec=\"$home/Applications/RSSTube/RSSTube\"" "$home/.local/share/applications/rsstube.desktop" || fail "no menu entry"
echo "From the folder: $expected installed, menu entry made. It said: $(grep -v '^Installed in' "$work/usb.log" | tail -n1)"

# A release on a web server, as GitHub serves it: the installer alone is fetched.
mkdir -p "$work/site" "$work/alone"
cp "$release/RSSTube-linux-x64.tar.gz" "$release/SHA256SUMS" "$release/install.sh" "$work/site/"
cp "$release/install.sh" "$work/alone/install.sh"
(cd "$work/site" && exec python3 -m http.server 8765 --bind 127.0.0.1) > /dev/null 2>&1 &
server=$!
for _ in $(seq 1 40); do curl -sf -o /dev/null http://127.0.0.1:8765/SHA256SUMS && break; sleep 0.25; done
site=http://127.0.0.1:8765

# 2. Downloaded, in a terminal, over an older install: updated, the library kept.
home="$(fresh_home download)"
mkdir -p "$home/Applications/RSSTube/resources/app" "$home/.config/RSSTube"
echo '{"version": "0.0.1"}' > "$home/Applications/RSSTube/resources/app/package.json"
echo kept > "$home/.config/RSSTube/library-check"
HOME="$home" RSSTUBE_DOWNLOAD="$site" bash "$work/alone/install.sh" --no-steam > "$work/download.log" 2>&1 || { cat "$work/download.log"; fail "installing from a download"; }
[ "$(installed_version "$home")" = "$expected" ] || fail "the download isn't installed"
[ "$(cat "$home/.config/RSSTube/library-check")" = kept ] || fail "the library was touched"
grep -q "Checking the download" "$work/download.log" || fail "the download wasn't checked"
echo "Downloaded: 0.0.1 updated to $expected, checked against SHA256SUMS, library kept."

# 3. A damaged download: refused, and the app already there is left as it was.
cp "$work/site/RSSTube-linux-x64.tar.gz" "$work/good.tar.gz"
printf 'x' >> "$work/site/RSSTube-linux-x64.tar.gz"
if HOME="$home" RSSTUBE_DOWNLOAD="$site" bash "$work/alone/install.sh" --no-steam > "$work/damaged.log" 2>&1; then fail "a damaged download was installed"; fi
grep -q "damaged" "$work/damaged.log" || { cat "$work/damaged.log"; fail "the refusal didn't say why"; }
[ "$(installed_version "$home")" = "$expected" ] || fail "a refused download changed the app"
[ ! -e "$home/Applications/.RSSTube-install" ] || fail "something was left beside the app"
cp "$work/good.tar.gz" "$work/site/RSSTube-linux-x64.tar.gz"
echo "Damaged: refused, the installed app untouched."

# 4. With windows: a stand-in for zenity answers as a person who ticks both boxes.
mkdir -p "$work/bin"
cat > "$work/bin/zenity" <<'STANDIN'
#!/bin/bash
echo "zenity $*" >> "$ZENITY_LOG"
case "$*" in
  *--list*) echo "Add to Steam, with its cover, banner and logo|Put a shortcut on the desktop" ;;
  *--progress*) while IFS= read -r line; do echo "  progress: $line" >> "$ZENITY_LOG"; done ;;
esac
exit 0
STANDIN
chmod +x "$work/bin/zenity"
home="$(fresh_home gui)"
ZENITY_LOG="$work/zenity.log" DISPLAY=:0 PATH="$work/bin:$PATH" HOME="$home" RSSTUBE_DOWNLOAD="$site" bash "$work/alone/install.sh" --gui > "$work/gui.log" 2>&1 || { cat "$work/gui.log"; fail "installing with windows"; }
grep -q -- "--checklist" "$work/zenity.log" || fail "no question was asked"
grep -q "progress: # Downloading RSSTube" "$work/zenity.log" || fail "the progress window didn't show the steps"
grep -q -- "--info" "$work/zenity.log" || { cat "$work/zenity.log"; fail "it didn't say it was done"; }
[ -x "$home/Desktop/RSSTube.desktop" ] || fail "the desktop shortcut wasn't made"
[ "$(installed_version "$home")" = "$expected" ] || fail "the windows' install didn't install"
echo "With windows: asked, showed $(grep -c 'progress: #' "$work/zenity.log") steps, made the desktop shortcut, said: $(grep -- '--info' "$work/zenity.log" | sed 's/.*--text=//' | cut -c1-80)"

# A failure with windows is said in a window, and the launcher isn't told twice.
: > "$work/zenity.log"
ZENITY_LOG="$work/zenity.log" DISPLAY=:0 PATH="$work/bin:$PATH" HOME="$(fresh_home gui-fail)" RSSTUBE_DOWNLOAD=http://127.0.0.1:9/nowhere bash "$work/alone/install.sh" --gui > /dev/null 2>&1 || fail "with windows, the installer itself says what failed"
grep -q -- "--error" "$work/zenity.log" && grep -q "Couldn't download RSSTube" "$work/zenity.log" || { cat "$work/zenity.log"; fail "the failure wasn't said in a window"; }
grep -q "curl:" "$work/zenity.log" && fail "the window shows curl's own words, not ours"
echo "With windows, offline: said in a window."

# 5. The launcher file: valid, and its command runs the installer with windows.
launcher="$release/Install-RSSTube.desktop"
[ -f "$launcher" ] || fail "no Install-RSSTube.desktop in the release"
if command -v desktop-file-validate >/dev/null 2>&1; then desktop-file-validate "$launcher" || fail "the launcher isn't a valid desktop file"; fi
command="$(sed -n 's/^Exec=sh -c "\(.*\)"$/\1/p' "$launcher")"
[ -n "$command" ] || fail "the launcher's command couldn't be read"
: > "$work/zenity.log"
home="$(fresh_home launcher)"
ZENITY_LOG="$work/zenity.log" DISPLAY=:0 PATH="$work/bin:$PATH" HOME="$home" RSSTUBE_DOWNLOAD="$site" \
  sh -c "${command//https:\/\/github.com\/macasasa\/rsstube-tv\/releases\/latest\/download/$site}" || fail "the launcher's command failed"
[ "$(installed_version "$home")" = "$expected" ] || { cat "$work/zenity.log"; fail "the launcher didn't install"; }
grep -q -- "--info" "$work/zenity.log" || fail "the launcher's install didn't say it was done"
echo "The launcher: fetched install.sh, installed with windows."

# 6. In a terminal, with Steam installed: asked once whether to add it. `script` gives
# the installer a terminal to ask in; the answer comes on its input.
steam_home() { local home; home="$(fresh_home "$1")"; mkdir -p "$home/.local/share/Steam/userdata/1001/config"; echo "$home"; }
shortcut_count() { ELECTRON_RUN_AS_NODE=1 "$1/Applications/RSSTube/RSSTube" -e "
  const s = require('$1/Applications/RSSTube/resources/app/core/shortcuts.js');
  let file = null; try { file = require('fs').readFileSync('$1/.local/share/Steam/userdata/1001/config/shortcuts.vdf'); } catch {}
  console.log(file ? s.list(file).filter((x) => x.name === 'RSSTube').length : 0)"; }
command -v script >/dev/null 2>&1 || fail "needs script (util-linux) to play a terminal"
home="$(steam_home asked-no)"
echo n | HOME="$home" script -qec "bash '$release/install.sh'" /dev/null > "$work/asked.log" 2>&1 || { cat "$work/asked.log"; fail "installing in a terminal"; }
grep -q "Add RSSTube to Steam" "$work/asked.log" || { cat "$work/asked.log"; fail "it didn't ask about Steam"; }
[ "$(shortcut_count "$home")" = 0 ] || fail "answered no, and it was added to Steam"
home="$(steam_home asked-yes)"
echo | HOME="$home" script -qec "bash '$release/install.sh'" /dev/null > "$work/asked.log" 2>&1 || { cat "$work/asked.log"; fail "installing in a terminal"; }
[ "$(shortcut_count "$home")" = 1 ] || { cat "$work/asked.log"; fail "answered yes (Enter), and it wasn't added to Steam"; }
grep -q "Added to Steam, with its artwork" "$work/asked.log" || { cat "$work/asked.log"; fail "it didn't say it was added"; }
compgen -G "$home/.local/share/Steam/userdata/1001/config/grid/*p.png" > /dev/null || fail "no artwork in Steam's grid folder"
home="$(fresh_home no-steam)"
echo | HOME="$home" script -qec "bash '$release/install.sh'" /dev/null > "$work/asked.log" 2>&1 || { cat "$work/asked.log"; fail "installing without Steam"; }
grep -q "Add RSSTube to Steam" "$work/asked.log" && fail "Steam isn't installed, and it asked about it"
grep -q "Installed. Open it from your applications menu." "$work/asked.log" || { cat "$work/asked.log"; fail "it didn't say where to find it"; }
echo "In a terminal: asked about Steam only with Steam there; no left it out, Enter added it (Steam closed: written into its list, with artwork)."

# Piped into bash, as the README's line runs it (curl … | bash): asked on the terminal
# all the same, and downloaded; an archive wherever the terminal is isn't taken.
home="$(steam_home piped)"
mkdir -p "$work/elsewhere"
echo "not RSSTube" > "$work/elsewhere/RSSTube-linux-x64.tar.gz"
(cd "$work/elsewhere" && echo | HOME="$home" RSSTUBE_DOWNLOAD="$site" script -qec "cat '$work/alone/install.sh' | bash" /dev/null) > "$work/piped.log" 2>&1 || { cat "$work/piped.log"; fail "installing piped into bash"; }
grep -q "Add RSSTube to Steam" "$work/piped.log" || { cat "$work/piped.log"; fail "piped into bash, it didn't ask about Steam"; }
grep -q "Checking the download" "$work/piped.log" || { cat "$work/piped.log"; fail "piped into bash, it didn't download"; }
[ "$(installed_version "$home")" = "$expected" ] || fail "piped into bash, the release isn't installed"
[ "$(shortcut_count "$home")" = 1 ] || { cat "$work/piped.log"; fail "piped into bash, Enter didn't add it to Steam"; }
echo "Piped into bash: asked on the terminal, downloaded and checked, added to Steam."

# 7. Steam open: asked with Steam's own link, as SteamOS's helper does. A stand-in
# named steam is running, and on the link adds the shortcut as Steam would.
mkdir -p "$work/steam-bin"
cat > "$work/steam-bin/steam" <<'STANDIN'
#!/bin/bash
case "${1:-}" in
  steam://addnonsteamgame/*)
    echo "$1" >> "$STEAM_LOG"
    ELECTRON_RUN_AS_NODE=1 "$HOME/Applications/RSSTube/RSSTube" "$HOME/Applications/RSSTube/resources/app/steam/apply-art.js" "$HOME/Applications/RSSTube/RSSTube" --add ;;
  # Stays itself while it "runs" (exec would make it sleep): the installer looks for a steam.
  *) sleep 120 & wait ;;
esac
STANDIN
chmod +x "$work/steam-bin/steam"
home="$(steam_home steam-open)"
"$work/steam-bin/steam" --running & running=$!
rm -f /tmp/addnonsteamgamefile
STEAM_LOG="$work/steam.log" RSSTUBE_STEAM_WAIT=10 PATH="$work/steam-bin:$PATH" HOME="$home" bash "$release/install.sh" --steam < /dev/null > "$work/open.log" 2>&1 || { kill "$running"; cat "$work/open.log"; fail "installing with Steam open"; }
kill "$running" 2>/dev/null || true
grep -qx "steam://addnonsteamgame/${home//\//%2F}%2F.local%2Fshare%2Fapplications%2Frsstube.desktop" "$work/steam.log" || { cat "$work/steam.log"; fail "Steam wasn't asked with the menu entry's link"; }
[ -e /tmp/addnonsteamgamefile ] || fail "the file SteamOS's helper makes first wasn't made"
[ "$(shortcut_count "$home")" = 1 ] || fail "the shortcut isn't there once"
grep -q "Added to Steam, with its artwork" "$work/open.log" || { cat "$work/open.log"; fail "it didn't say it was added"; }
echo "Steam open: asked with $(sed 's/%2F[^%]*%2F.*%2F/…%2F/' "$work/steam.log"), the artwork followed."

# Steam from Flatpak can't start a program from outside it: not offered, and said why.
home="$(fresh_home flatpak)"
mkdir -p "$home/.var/app/com.valvesoftware.Steam"
echo | HOME="$home" script -qec "bash '$release/install.sh'" /dev/null > "$work/flatpak.log" 2>&1 || { cat "$work/flatpak.log"; fail "installing beside Flatpak Steam"; }
grep -q "Add RSSTube to Steam" "$work/flatpak.log" && fail "Flatpak Steam was offered"
grep -q "Your Steam is the Flatpak version" "$work/flatpak.log" || { cat "$work/flatpak.log"; fail "it didn't say why Steam was left out"; }
echo "Flatpak Steam: not offered, and said why."

# 8. Ubuntu: AppArmor holds back the sandbox. The installer writes the profile with
# the password once (a stand-in sudo), not again on an update, and says so when refused.
echo 1 > "$work/userns-on"
mkdir -p "$work/sudo-bin" "$work/apparmor"
printf '#!/bin/bash\necho "sudo $*" >> "$SUDO_LOG"\n[ -z "${SUDO_REFUSE:-}" ] || exit 1\n[ "$1" != -n ] || shift\nexec "$@"\n' > "$work/sudo-bin/sudo"
printf '#!/bin/bash\necho "apparmor_parser $*" >> "$SUDO_LOG"\n' > "$work/sudo-bin/apparmor_parser"
chmod +x "$work/sudo-bin/sudo" "$work/sudo-bin/apparmor_parser"
ubuntu() { SUDO_LOG="$work/sudo.log" RSSTUBE_USERNS_SETTING="$work/userns-on" RSSTUBE_APPARMOR_DIR="$work/apparmor" PATH="$work/sudo-bin:$PATH" HOME="$home" "$@"; }
home="$(fresh_home ubuntu)"
ubuntu bash "$release/install.sh" --no-steam < /dev/null > "$work/ubuntu.log" 2>&1 || { cat "$work/ubuntu.log"; fail "installing on Ubuntu"; }
profile="$work/apparmor/rsstube-$(id -un)"
grep -qF "\"$(realpath "$home/Applications/RSSTube/RSSTube")\" flags=(unconfined)" "$profile" || { cat "$profile" "$work/ubuntu.log"; fail "no profile for the installed program"; }
grep -q "^  userns,$" "$profile" || fail "the profile doesn't allow user namespaces"
grep -q "^apparmor_parser -r $profile$" "$work/sudo.log" || { cat "$work/sudo.log"; fail "the profile wasn't loaded"; }
grep -q "Ubuntu needs your permission once" "$work/ubuntu.log" || fail "it didn't say why it asks for the password"
: > "$work/sudo.log"
ubuntu bash "$release/install.sh" --no-steam < /dev/null > "$work/ubuntu.log" 2>&1 || fail "updating on Ubuntu"
[ ! -s "$work/sudo.log" ] || fail "an update asked for the password again"
home="$(fresh_home ubuntu-refused)"
SUDO_REFUSE=1 ubuntu bash "$release/install.sh" --no-steam < /dev/null > "$work/ubuntu.log" 2>&1 || { cat "$work/ubuntu.log"; fail "a refused password failed the install"; }
grep -q "RSSTube can't start yet" "$work/ubuntu.log" || { cat "$work/ubuntu.log"; fail "a refused password wasn't said"; }
echo "Ubuntu: profile written and loaded with the password once, not asked again, a refusal said."

echo "The installer works: from the folder, downloaded, refused when damaged, with windows, from the launcher, in a terminal, with Steam open or closed, beside Flatpak Steam, and on Ubuntu."
