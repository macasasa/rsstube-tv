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
echo "The installer works: from the folder, downloaded, refused when damaged, with windows, and from the launcher."
