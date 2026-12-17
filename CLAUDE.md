# RSSTube for Linux, and the RSSTube server

YouTube without the algorithm, as a TV app for the Steam Machine: channels followed
through public RSS feeds, an ad-blocking player, no account with anyone. Two parts:

- **The app**: Electron (its bundled Chromium plays YouTube's embed and needs nothing installed
  on any Linux), plain JavaScript, no build step, no runtime dependencies. The window and player.
- **The server** (`server/`, Rust): it holds the library and is the only thing that talks to
  YouTube. The app runs its own, or connects to one on a home server the whole house shares.

GPL-3.0. No code shared with the iOS app, only formats (OPML, the shared-playlist link) and starter channels.

## Build and test

```sh
npm test                         # node --test: what the app decides in JavaScript (links, lyrics, the phone's door), and every phrase in every language
cargo test --manifest-path server/Cargo.toml && cargo clippy --manifest-path server/Cargo.toml --locked --all-targets -- -D warnings   # the Rust server and its linter, and the same for worker/: CI fails on any warning (rustup; `cargo zigbuild` cross-builds for Linux)
cargo run --manifest-path server/Cargo.toml -- --data /tmp/rsstube --listen 127.0.0.1:8787   # the server, here
npm start -- --in-memory         # run on this machine, saving nothing
npm run package                  # dist/usb/ for a USB drive (Linux x64; `bash scripts/package.sh arm64` for ARM)
scripts/check.sh ui-check.js     # drives the real app with key presses, real network; pictures in $OUT (language-check.js --debug-language=de: every screen in a language)
scripts/check.sh player-check.js --debug-skip-onboarding [--debug-player] [--debug-refuse-embed]
scripts/check.sh lyrics-check.js --debug-skip-onboarding   # the lyrics panel; KIND, LOOKUP=on|off|ask, VIDEOS
scripts/check.sh phone-check.js --debug-skip-onboarding   # Add from Phone, the script playing the phone
scripts/check.sh server-check.js --debug-skip-onboarding  # signing in to a server, and by a code; SERVER, SERVER_USER, SERVER_PASSWORD
scripts/check.sh held-check.js --debug-skip-onboarding  # a held video: the server's file, captions, then YouTube; SERVER…, MEDIA, FILM. downloads-check.js: Download to Server, the script playing the worker
scripts/check.sh update-check.js --debug-skip-onboarding --debug-update=9.9.9   # the app updating itself; Linux: scripts/check-install.sh dist/usb
scripts/check-linux.sh dist/usb  # Linux: installs, joins Steam, starts; check-distro.sh <image> dist/usb: in Docker; check-worker.sh: the whole TrueNAS recipe
scripts/check-public.sh [base]   # nothing personal in the files (and in the commits since base)
npx electron scripts/make-art.js # redraws every icon and picture from the iOS app's icon (on a Mac: the wordmark's font)
```

- Flags: `--in-memory` (no library file), `--windowed`, `--user-data=<dir>`, `--debug-run=<script>` (a script
  handed `{app, window, library}`), `--debug-player` (log the player page), `--debug-refuse-embed` (act as an embed
  refusal), `--debug-skip-onboarding`, `--debug-update=<version>` (an update against a made-up release), `--debug-language=<code>` (checks run in English). `VIDEOS=id,id PANEL=transcript` steer the player check. `mouse-check.js` uses the app with a mouse. With RSSTube open on the machine a check needs its own `--user-data`, or it never starts.
- **Never `pkill` Electron on macOS** in a check: the next launch hangs on the system's
  "reopen windows?" state. Let the script call `app.quit()`.
- A promise from `executeJavaScript` is waited for: call UI actions that open a dialog as `void action()`.
- The Linux build can't run on the Mac. To run the packaged files under the Mac's
  Electron (it catches a missing file), name the Mac's own server build:
  `RSSTUBE_SERVER=$PWD/server/target/release/rsstube-server npx electron dist/RSSTube-linux-x64/resources/app`.
- **The app runs on the server.** `npm start` needs it built once
  (`cargo build --release --manifest-path server/Cargo.toml`); `npm run package` builds it
  for Linux with `cargo zigbuild` (Rust from `brew install rustup zig`, then
  `cargo install cargo-zigbuild`; `rustup` is not on the PATH by itself).

## Layout

- `core/`: what the app still decides in JavaScript, pure logic with tests: `ids` and
  `links` (the link classifier, for what a phone sends), `shared` (playlist share
  links), `captions` and `lyrics` (which song a title is, which LRCLIB record wins,
  fitting lyrics to captions), `shortcuts` (Steam's shortcut file, for the artwork),
  `qr`, `phone` (the address a phone can reach, the page it gets), `updates`, `gamepads`, `graphics`, `language` (which one, from `lang/`).
- `app/`: `backend` (the line to the server: starts the app's own, or talks to one
  elsewhere), `lyrics` (LRCLIB requests and their answers, a file per video in
  `lyrics/`), `phone` (the web server a phone on the same network reaches), `updater`, `gamepads`, `graphics`, `media` (held videos on their way from the server).
- `steam/`: the Steam library pictures and `apply-art.js`, which `install.sh` runs with
  the app's own program to file them under the shortcut's ID. Drawn, like `ui/icon.png`,
  by `scripts/make-art.js` from the iOS app's icon.
- `server/`: the Rust server. It holds the library and is the only thing that talks to
  YouTube; the Electron app is its window and player and runs its own copy
  (`app/backend.js` starts `bin/rsstube-server` on 127.0.0.1 and signs in as its one
  user), or is connected to one elsewhere by name and password, as the iPhone is, or by a code (Settings, Library Storage;
  [docs/TRUENAS.md](docs/TRUENAS.md), `deploy/truenas.yaml`, `deploy/Dockerfile`). In `server/src/`: `core/` (every rule and parser), `youtube.rs` and `fetch.rs` (only YouTube's addresses, ever), `library/`
  (`session`: without the network; `remote`: never asks YouTube while the library is
  locked), `database.rs` (SQLite, a row per thing, each with the change number a mirror reads), `media.rs` (videos kept as files), `downloads.rs` (who keeps which, the queue, what a worker may do), `accounts.rs` (users, sign-in,
  device keys, linking by code), `server/` (state, calls, routes; `pages/`: the server's own web client, ES modules, the same calls as the TV), `main.rs`. The
  contract for apps: [docs/SERVER.md](docs/SERVER.md). `server/tests/fixtures/*-from-js.*`
  were written by the JavaScript library this replaced, and pin the formats it shares
  with it; `library-with-ios-fields.json` is a backup with the iOS app's fields.
  `cargo test live -- --ignored` asks the real YouTube.
- `main.js`: window, the line to the server, the player's session (consent cookie,
  network ad rules), the whitelist of calls the interface may make. `preload.js`: the interface's only door.
- `player-preload.js`: inside YouTube's page: prunes ad schedules, hides everything
  but picture and captions, reports state, takes commands (`window.__rsstube`).
- `ui/`: the interface, ES modules, no framework. `nav` (focus by direction, layers,
  keyboard and gamepad), `dialogs` (menu, prompt, number pad, pages), `list` (side menu
  and the one list), `player` with `film` (a held video: the same commands and messages as YouTube's page), `add` (Add from YouTube, pickers), `folders` (a folder's name and icon), `downloads` (Server Downloads), `phone` (Add from Phone), `settings` (and
  profiles, kid mode), `gate` (the kid lock), `app` (start, shared actions, first run).

## Rules

- **The interface holds no rules.** Anything decidable without the screen lives in the
  server with a test, and the interface asks through `host.library(...)` or
  `host.app(...)`. A new call is added to `server/src/server/calls.rs`, to
  `LIBRARY_CALLS` (or `RULE_CALLS`) in `main.js`, and to [docs/SERVER.md](docs/SERVER.md).
- **One way in for every link:** the server's `core::links::classify`, looked up by
  `Handle::lookup`, asked by `ui/js/add.js`. `core/links.js` is the same classifier in
  JavaScript, for what a phone sends; a link form added to one is added to the other.
- **Every control is reachable by direction,** and by mouse (hover styles hang on `.pointing`, nav.js). A focusable element has `data-f`; give redrawn
  ones a `data-key` so the focus survives a redraw. A horizontal strip is `data-row`; the side
  menu and the content are `data-zone`s that remember their focus. Check with arrow keys only.
- Sizes are `rem`; one rem follows the screen height, so 720p to 4K look the same.
- Feeds: the header's `<author><name>` is the channel name (the long-form feed's
  title is just "Videos"). Never read plain `"channelId"` from a channel page.
- **The feed has outages**: subscribing reads only web pages, and a refresh falls back
  to the Videos page. Page videos are `isApproximate` and never overwrite feed data.
- **Watch pages get throttled** (HTTP 429, a Google "sorry" page) before anything
  else: lookups fall back to oEmbed, and errors say `busy`, not "not found".
- New videos from before a week before the channel was followed arrive watched, on every refresh (`rules::merge::backlog_cutoff`), and so do those older than
  Keep Videos keeps (`rules::keep`): the cleanup after a refresh removes old untouched videos, never what is played, saved or in a playlist, nor a channel's 30 newest.
- Ad blocking is three layers (network rules in `main.js`, pruning and the skip
  fallback in `player-preload.js`). Never block `jnn-pa.googleapis.com` or `/js/th/`.
- An embed refusal shows three ways: an error screen, the player response's `playabilityStatus`,
  or `getVideoData().errorCode` with no response at all. All three fall back to the watch page once.
- Game Mode: `GTK_IM_MODULE=Steam` doubles typed text (`main.js` clears it). Controllers: read from Linux (`app/gamepads.js`, Steam's skip list, `$SteamVirtualGamepadInfo`); buttons named by base.js `padKey`.
  Two graphics cards: on X11 Chromium unpacks video on the wrong one and crashes (`app/graphics.js`). Check under `gamescope --backend headless --`; a Wayland desktop hides it.
- The player's web view takes no input (`pointer-events: none`) and can only load YouTube; the interface page has a CSP, no Node access and no network: a held video comes by `rsstube-media:`. Keep all of it.
- **Lyrics from LRCLIB** (lrclib.net: free, no key) are the only requests about what is
  watched that don't go to YouTube, so they're per profile and off until turned on (`lyricsLookup`: null
  is not asked yet, and the panel offers it once, never in a kid profile). Only
  `Library.lyricsRequest` says what may be asked: a video in a Music playlist, its title and uploader,
  or the song YouTube's Music card names on its page (read by the server, last). Never send anything else, and never ask from the interface.
  - Which song and which record: `core/lyrics` `songQuery` (then the song's name alone, then `namedSong`), `records.match` (only a
    record within 3 s of the video's length is in step as it comes). Timed lyrics
    come before captions; untimed words show alone only without captions (`source`).
    The Lyrics button's menu picks it and `lyricsPlacement`: `picture` (karaoke) or `side`.
  - Lyrics are fitted to the video once by its captions (`aligner`, `kept.fit`): a shift,
    several where the video has an insert, or a time per line for words without times.
    Also the server's `core::lyrics` (`fitLyrics`), for other apps: change both together.
    No captions: LRCLIB's times as they are. No timing by ear as on iOS.
  - Answers, found or not, are kept in `lyrics/<videoID>.json` beside the library
    file (memory only with `--in-memory`); "not found" is asked again after two
    weeks. Raise `kept.rules` or `kept.timingRules` when matching or fitting gets
    better. One request at a time, and none until a 429's `Retry-After` has passed.
  - Test fixtures use made-up songs: never commit real lyrics.
- Add from Phone is the app's only open port. It listens only while its screen is up,
  on one address, behind a random key that is only in the QR code, and checks the
  Host header. A link from it goes through `links.findLinks` and gets the same question
  as a typed one; nothing a phone sends is added without the TV. Keep all of that.
- **The server runs no other program and downloads no video.** That is `worker/`'s (yt-dlp, its own image, rebuilt daily): it asks for work, its key opens only `/api/work/`, and a new kind of work is a new job kind. One queue for all that asks YouTube; a refusal stops it for hours.
- **The server never updates itself**; what installed it does. A published release becomes the
  image TrueNAS watches (`image.yml`), and only `updates.rs` asks anyone but YouTube ([docs/SERVER.md](docs/SERVER.md)).
- **Installs on any Linux** (`scripts/install.sh`). Steam only when native (Flatpak and Snap Steam
  can't start it): SteamOS's helper, else Steam's `addnonsteamgame` link while it runs, else
  `apply-art.js --add` writes `shortcuts.vdf` (never while Steam runs). Ubuntu 23.10+ gets an
  AppArmor profile for Chromium's sandbox (`allow_sandbox`); never `--no-sandbox`.
- **The app does update itself** (`app/updater.js`, where install.sh put it), taking only releases
  the release key signed (`core/updates.js`, [docs/PUBLISHING.md](docs/PUBLISHING.md)).
- Kid mode: nothing that leads out of the app is offered in a kid profile, unlocked or not. The PIN is stored only as a salted hash and never sent to the interface.
- **Only RSSTube's own artwork**: the iOS app's icon via `scripts/make-art.js`, never a stand-in or YouTube-like mark.
- Copy is short and has no em dashes. Every string goes through `t()` (a count through `plural()`), English as the key, and is in every table in `lang/`, which the server's pages read too: [docs/LANGUAGES.md](docs/LANGUAGES.md).
- **Nothing personal is published, and releases are built only on GitHub**: the guards and the
  steps are [docs/PUBLISHING.md](docs/PUBLISHING.md). A finding is taken out, never allowed away,
  unless it is public on purpose. A local `npm run package` is for the USB drive on the desk.
- Git: `feature/<name>` or `fix/<name>` from `master`, PR into `master`, squash. GPL-3.0.
- **No attribution anywhere**: no `Co-Authored-By`, `Claude-Session`, "Generated with/by Claude
  Code", "Requested by" or session links in commits, PR bodies or squash-merge messages (strip
  any from the squash body). `.claude/settings.json` turns it off for web sessions too.
- **What comes next, in order, and what isn't done:** [docs/ROADMAP.md](docs/ROADMAP.md).
