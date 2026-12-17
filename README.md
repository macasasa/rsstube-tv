# RSSTube for Linux, and the RSSTube server

YouTube the way it should be, on the TV: only the channels you follow, newest first,
no recommendations, no account. Made for the Steam Machine and a controller; it also
runs on any Linux desktop (x64) with a keyboard and mouse.

RSSTube follows channels through YouTube's public RSS feeds and plays videos in
YouTube's own embedded player with ad and tracker blocking. Your channels, playlists,
watched videos and resume positions live in one file on your machine, kept by a small
server the app runs for itself. Or on a server of your own at home, which every device
in the house then shares. There is no RSSTube service and no account with anyone.
Besides YouTube it talks to one other site, lrclib.net, and only if you turn on lyrics.
A home server can also keep the videos you choose, to play without YouTube or the internet.

This is the Linux sibling of RSSTube for iPhone and iPad. The two are separate apps
with separate code; they exchange channels through OPML files and playlists through
share links, or keep one library on the same RSSTube server.

## What it does

- **The side menu is the top layer**: Unwatched, Watch Later, History, All Videos,
  your playlists (the five opened last, and All Playlists) and every folder, always
  one press away. Beside it, the one list of
  videos, as shelves per channel, a grid or rows; grouped by channel or folder. A
  folder has an icon of your choice, the same on every device, and a group's header
  shows it, or the channel's picture: select it to see only that group. Each
  list keeps its own grouping, sort and how many videos a group shows (5, 10, 25 or
  all, with Show More), and a group folds away from its header. While a playlist
  plays, the list follows: Next and Previous bring the playing video to its middle,
  and closing the player comes back to that video.
- **Add anything by link**: a channel page, `@handle`, video, Short, playlist, album,
  mix, or a playlist shared from RSSTube on a phone. One question per kind of link.
- **Add from Phone**: the TV shows a QR code; a phone on the same Wi-Fi opens it and
  gets a page for pasting links or sending an OPML file, so nobody types a link with
  a controller. The page comes from the app itself, only while that screen is open.
- If YouTube's feed is down, new videos still arrive from the channel's Videos page.
- **A library that stays small**: Keep Videos (Settings, Videos & Lists; 3 Months, 1 Year
  or Forever, a year until you choose) removes videos you never played or saved once they
  are older than that. Each channel's 30 newest always stay, and so do History, Watch
  Later and playlists. A channel's **older videos** are still one press away: under its
  All Videos they come live from YouTube, a page at a time, and one you play or save
  is kept.
- **Player**: resumes where you stopped, marks finished videos watched, skip buttons
  that speed up on quick presses, captions, quality, sleep timer, chapter times in the
  description, and the captions as a transcript in step with the video. A description
  that lists chapters gives the player the chapter that plays, marks on the bar, a
  Chapters list to jump from, and a heading per chapter in the transcript. A video whose
  uploader disabled embedding plays from YouTube's watch page instead.
- **Lyrics**: songs in a Music playlist can show synced lyrics from lrclib.net, a
  free lyrics library, fitted to the video by its captions. Off until you turn it on
  (Settings, Player, Lyrics from LRCLIB): it sends the song's title and artist, nothing else.
  A title that hides the song is tried by the song's name alone, then by the song YouTube
  itself names on the video's page. An instrumental break shows as three dots that fill
  until the next line.
- **Playlists**: your own, followed YouTube playlists (add-only, first 500 videos),
  saved mixes; Videos or Music, Shuffle and Repeat, Edit Order, Share Playlist.
  **All Playlists** finds one by name and plays several as one: select them, then
  Play. That mix shows each video once, plays by its own Shuffle and Repeat, and
  Save as Playlist keeps it.
- **Profiles**, each with its own library and settings, and **Kid Mode**: a parent
  gate (a sum, or a PIN) before Settings, adding and changing the library, and a choice
  of which lists a kid sees.
- **Folders**, **OPML import and export**, and a whole-library export and import.
- Hide Shorts and Hide Members-Only Videos, per profile.
- **In seven languages**: English, German, Spanish, French, Italian, Japanese and
  Portuguese, by the system's language. The server's pages follow the browser's.

## Controls

| Controller | Keyboard | Does |
| --- | --- | --- |
| D-pad / left stick | Arrows | Move |
| A | Enter | Select, play |
| B | Esc, Backspace | Back |
| X | X | Mark watched or unwatched |
| Y | M, right click | A video's options; in the player, hide or show the description or transcript |
| LB / RB | Page Up / Page Down, [ ] | Previous / next video; in Edit Order, move up / down |
| LT / RT | J / L | Back / forward 10 seconds, more on quick presses |
| Start | Space, K | Play / pause |
| | / | Search |
| | F | Full screen |

Every connected controller drives the app, as many as are connected: on Linux it reads them
itself, and skips the physical ones Steam plays through controllers of its own. Settings,
Controllers shows the buttons and which controllers it reads. Every screen shows its buttons at
the bottom right.

Typing with a controller: Steam + X opens Steam's on-screen keyboard. Or don't type:
Add from Phone.

## Install on a Steam Machine (or Steam Deck)

In Desktop Mode, download
[Install RSSTube](https://github.com/macasasa/rsstube-tv/releases/latest/download/Install-RSSTube.desktop)
and open it (SteamOS asks once whether to trust it). A window asks whether to add RSSTube to
Steam with its cover, banner and logo, and whether to put a shortcut on the desktop; it then
downloads the newest release, checks it and installs it. In Gaming Mode RSSTube is in Library,
Non-Steam. Nothing else needs installing and no password is asked: the app carries its own
Chromium and its own server.

Another SteamOS machine signed in to the same Steam account also shows this one's RSSTube, as a
tile without artwork that offers to stream it from here (Steam's Remote Play). Install RSSTube
there instead; the streamed tile can be hidden (Options, Manage, Hide this game).

Without the internet, from a USB drive: put a release's `RSSTube-linux-x64.tar.gz` and
`install.sh` in one folder and in Desktop Mode run `bash /path/to/install.sh`.

## Install on any other Linux

Bazzite, CachyOS, Omarchy, Fedora, Ubuntu, Mint and the rest: open a terminal, paste this line
and press Enter. It runs the installer from the newest release (myhappy.work forwards to
[it on GitHub](https://github.com/macasasa/rsstube-tv/releases/latest/download/install.sh)).

```sh
curl -fsSL https://myhappy.work/rsstube/install.sh | bash
```

It installs RSSTube into your home folder and your applications menu, and when Steam is installed
it asks whether to add RSSTube to Steam, with its cover, banner and logo (Library, Non-Steam).
No password is asked, except once on Ubuntu 24.04 and later: Ubuntu lets an app's built-in browser
keep web pages in their protected sandbox only when it has been told about the app, the same
permission Chrome's installer gives itself there.

Steam installed from Flatpak or Snap is walled off from the rest of the computer and can't start
an app installed outside it, so RSSTube isn't added there. Use it from the applications menu.

**Updates come to the app.** When a newer release is out, a line in the side menu says so; Update
downloads it, checks its signature and restarts into it, in Gaming Mode, with the controller. The
library, in `~/.config/RSSTube`, is never touched. Settings, About has the switch that stops the
app asking GitHub for the newest version.

## One library for the whole house

The same server runs by itself on a home server, and every RSSTube then shares one
library: channels, playlists, what is watched and where each video was left.

- **On TrueNAS**, it is one dataset and one YAML: [docs/TRUENAS.md](docs/TRUENAS.md).
  Anywhere else, it is one program: `rsstube-server --data <folder>`.
- **Users**: the first one made is the admin and makes the others. Each has their own
  library.
- **Devices** sign in with your name and password on the server, as the iPhone app
  does: in the app, Settings, Library Storage, RSSTube Server. The password isn't
  kept on the device. Or, with nothing to type but the address, Use a Code Instead:
  the app shows a code and you approve it on the server's page. A device is removed
  there again, and stops working at once.
- **Download to Server**: once an admin turns it on, a video or a whole playlist can be kept
  on the server as a file (H.264 up to 1080p, and a sharper one beside it up to 4K and
  more when you choose that), and *Keep Downloaded* also fetches what is
  added to that playlist later. The TV and the browser then play the file, without the
  internet too, and go to YouTube when it can't be played. One copy for everyone, deleted
  when nobody keeps it. A second program does the downloading, with yt-dlp and no account;
  the recipe in [docs/TRUENAS.md](docs/TRUENAS.md) has it, and the server is complete without it. Whether you may keep a
  copy of a video is between you, its maker, YouTube's terms and your country's law.
- **In a browser**: open the server's address and sign in. The library is there as on the
  TV, with a player, adding from any YouTube link, channels, folders, playlists, profiles and
  their settings. Videos play in YouTube's own embedded player, so a browser's ad blocker
  is what keeps the ads out.
- Keep it on your home network. From outside, reach it through a VPN or a tunnel,
  never a forwarded port.

How apps talk to it: [docs/SERVER.md](docs/SERVER.md).

## Building

Needs Node.js 22 or later, and Rust for the server. Everything builds on any machine.

```sh
npm install
cargo build --release --manifest-path server/Cargo.toml   # the server the app starts
npm test                                                  # what the app decides in JavaScript
cargo test --manifest-path server/Cargo.toml              # the server: every rule, the library, the web service
cargo test --manifest-path worker/Cargo.toml              # the worker, which downloads for a home server
npm start                # run it here (a window; add -- --in-memory to keep nothing)
npm run package          # dist/usb/: the Linux x64 app with its server, install.sh and a README
```

Releases are built on GitHub, not on a developer's machine:
[docs/PUBLISHING.md](docs/PUBLISHING.md).

Checks that drive the real app against the real YouTube:

```sh
scripts/check.sh ui-check.js                                   # first run, lists, Add, kid gate, Settings
scripts/check.sh player-check.js --debug-skip-onboarding       # play, skip, pause, next, progress
scripts/check.sh lyrics-check.js --debug-skip-onboarding       # lyrics from LRCLIB in a Music playlist
scripts/check.sh phone-check.js --debug-skip-onboarding        # Add from Phone
cargo test live --manifest-path server/Cargo.toml -- --ignored # the YouTube client alone
```

## Not here

Compared with the iPhone app: no iCloud sync (to share one library with an iPhone or iPad, sign
both in to the same RSSTube server; the iPhone app has it in Settings, Library Storage), no
Picture in Picture or AirPlay (it's already the TV), lyrics are timed by the video's captions
only (not by ear), no customizable button layout. There is nothing to buy: every
feature is on.

## Licence

RSSTube is free software under the GNU General Public License v3.0, see
[LICENSE](LICENSE). Contact: niko@myhappy.work. To report a security problem:
[SECURITY.md](SECURITY.md).

RSSTube is not affiliated with or endorsed by YouTube or Google.
