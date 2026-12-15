# Roadmap

What comes next, in order: what the iPhone app has that the server and the TV don't yet, so the
server becomes the one complete RSSTube library for every app in the house, and the TV gets
the iPhone's polish. After that, section 8: a home server that keeps videos to play with no
internet. Remove an item when it ships; its commit and PR are the record.

## How to work through it

- **One item, one PR** (`feature/<name>` from `master`), squash-merged by the owner. An item
  marked *server* and *TV* is one PR when the change is small, else the server first.
- **The iPhone app is the specification.** Each item names the iOS file whose rule it ports
  (`rssTube/Core/*.swift` in the iOS repository) and its tests (`Tests/RSSTubeCoreTests/`).
  Read both before writing anything: the doc comments there explain every edge case already
  decided. Port the rule into the server (`server/src/core/` or `library/`) with the same
  cases as Rust tests, never into the interface ([CLAUDE.md](../CLAUDE.md), "The interface
  holds no rules"). Where this page and the iOS code disagree, the code is newer: say so.
- **Every new call** goes into `server/src/server/calls.rs`, `LIBRARY_CALLS` in `main.js`,
  and [SERVER.md](SERVER.md), in the same PR. A field the iPhone mirrors (records, settings)
  must keep the iPhone working: an old iPhone build ignores what it doesn't know, and nothing
  it already reads changes meaning.
- **The web client** (`server/src/server/pages/`) uses the same calls, so each feature lands
  there too, in the same PR or the next one, unless the item says it doesn't apply.
- **Polish is part of the item, not a follow-up:** reachable by direction only (arrow keys and
  a controller), `data-key` on redrawn controls, `rem` sizes, every string through `t()`
  and in every language ([LANGUAGES.md](LANGUAGES.md)),
  short copy without em dashes, the kid profile considered (what a kid sees, what needs the
  gate), the empty state, a huge library, and the bottom-right button hints.
- **Verification**, sized to the change: `cargo test` and `npm test` always; the
  `scripts/check.sh` check that covers the screen (`ui-check`, `player-check`, `lyrics-check`,
  `server-check`), run once, with its pictures looked at; the web client in a browser for
  its part. Write in the PR what ran and what it showed.
- **Releases:** each milestone ends in a version (`package.json` and `server/Cargo.toml`
  together, [PUBLISHING.md](PUBLISHING.md)); the owner runs and publishes the Release
  workflow. README's feature list and CLAUDE.md change in the PR that changes behaviour.
- **iPhone work** named under an item is done in the iOS repository, in a session there,
  after the server side has shipped; this page only fixes the contract it relies on.

## Shipped in 0.9.0

Sections 1 to 6 of this roadmap: search and the lists' own options, All Playlists and
several playlists played as one, folder icons, chapters, more ways to a song's lyrics,
Keep Videos and a channel's older videos. Their commits and pull requests are the record.

## Shipped in 0.10.0

Section 7, the last numbered one: the iPhone's six languages (German, Spanish, French,
Italian, Japanese, Portuguese) for the TV and the server's pages
([LANGUAGES.md](LANGUAGES.md)).

## For the iPhone app, now that the server has these

Two things a server of 0.9.0 or newer does that the iPhone app doesn't use yet. Both are
done in the iOS repository; the contract for each is in [SERVER.md](SERVER.md), and
`GET /api/status` says which version a server runs.

- **Folder icons, shared.** In server mode, read and write the profile's own `folderIcons`
  ([SERVER.md, "Folder icons"](SERVER.md#folder-icons)) in place of the copy the app keeps
  inside `ios`. Read: when the profile's `settings` have `folderIcons`, it wins over
  `ios.folderIcons`. Write: one icon with `setFolderIcon` `[folder, icon]`, or the whole
  object through `setSettings`. The server moves an icon when a folder is renamed and drops
  it when the folder is removed, so the app doesn't do that itself there. Until this is in,
  the iPhone's icons show on the TV only for as long as no icon was set on a TV or in a
  browser; after that the two differ.
- **Keep Videos, in server mode.** Show the setting there and stop refusing the cleanup
  ([SERVER.md, "Keep Videos"](SERVER.md#keep-videos)). The server removes; the app never
  does in server mode. It sets `keepVideos` (`threeMonths`, `oneYear`, `forever`) through
  `setSettings`, asks `keepVideosCount` `[profileID, period]` first for the "Remove N
  videos?" question, and its copy shrinks by reading the `deleted` video rows as it already
  does for any deletion.

- **The server page's "Devices", in each language.** The iPhone tells someone with too many
  devices to remove one "on your server's page, under Devices", with Devices left in
  English in every language. The page is translated now: the word there is the value of
  `Devices` in `lang/<code>.json` ([LANGUAGES.md](LANGUAGES.md)).

## 8. Videos kept on the home server

A home server keeps copies of videos its people choose, so they play with no internet, and
holds lyrics and other files made from them. Here the iPhone app is not the specification:
these rules are, and they hold for every item.

- **The server program stays what it is:** one program that needs nothing installed, in an
  empty image, asking YouTube's own addresses and nothing else. It gains three abilities:
  holding files, serving them, and handing out work.
- **Everything that needs another program is a worker** (yt-dlp, ffmpeg, a model): a second
  program in `worker/` in this repository, with its own image, on the server's machine or
  on another one in the house. A worker asks the server for work; the server never calls a
  worker and never needs its address.
- **The phone apps play what the server holds and nothing more.** No control in the iPhone
  or Android app starts a download, and neither app nor its store page mentions one.
- **A home server only.** The TV's own server keeps no files and runs no worker.
- **No account with anyone, still:** no cookies, no sign-in, no token service. Everything
  that asks YouTube shares one queue, one request at a time with pauses, and a refusal
  (HTTP 429, "sign in to confirm") stops the queue for hours instead of trying again.
- **An original is never replaced or deleted by a worker or an agent.** Every file made
  from one records what made it (tool, version, model, settings), and can be undone.
- **One file every app plays:** H.264 with AAC in an MP4 whose index comes first, 1080p at
  most. No transcoding and no HLS.
- **Only free tools,** and no model whose licence forbids it is put in an image.

15. **Hold and serve** (*server*, *web client*). A media folder beside the library (its own
    setting, so it can be another dataset), with a marker file: when the marker is missing
    nothing is scanned or cleaned. Originals in a tree other players can read,
    `Channel [channelID]/Season YYYY/date - Title [videoID].mp4` with its thumbnail,
    captions and lyrics beside it; only the IDs in brackets are trusted and a name is never
    rewritten. Files made from an original go in `derived/<videoID>/<kind>/`. New tables
    beside `records`, never inside it: `media` (a row per held video, read by change number
    like records) and `artifacts` (every file: kind, original or derived, checksum, size).
    A file put in `import/` with `[videoID]` in its name is taken in. `GET /media/...`
    answers byte ranges, for a user who has the video. Thumbnails are held too, so a list
    shows offline. The web client plays a held video and keeps its place.
16. **The TV plays a held video** (*TV*). A second player beside YouTube's embed: a `<video>`
    fed through the main process, which adds the key, so the interface still has no network
    of its own. Chapters, resume, the queue and the lyrics panel are the ones there are;
    captions are drawn by the app. The server says whether a play is the held file or
    YouTube. Check first: the packaged Electron plays H.264 and AAC, and seeking works.
17. **Jobs and the download worker** (*server*, *worker*, *TV*, *web client*). A `jobs` table
    (kind, queue, state, attempts, a lease and its heartbeat) and one thread that hands
    work out; progress goes out as notices, never as rows. A worker is a linked device of
    its own kind whose key can only claim work, report on it, send a file in and finish.
    `worker/` drives yt-dlp one video at a time with fixed options. Its image carries
    yt-dlp, the JavaScript runtime yt-dlp needs and ffmpeg, and a daily workflow rebuilds it
    when yt-dlp has a new build, so "the server never updates itself" stays true: what
    installed it updates it. Keep Offline on a video or a playlist, never offered in a kid
    profile. A size limit and a free-space floor pause downloads and say so; a file goes
    when nobody keeps it any more, never one in a playlist. "YouTube changed" is a state a
    screen names ("Waiting for a downloader update"), tried again when the worker is newer.
    README, SECURITY.md, CLAUDE.md and [TRUENAS.md](TRUENAS.md) change in the same PR.
    Check first: TrueNAS takes a second service in the YAML, and the image's storage is free.
18. **Lyrics on the server** (*server*, *worker*, *TV*, *web client*). Every source of a
    song's lyrics is an artifact (LRCLIB's answer, typed by a person, a dropped `.lrc`, a
    machine's draft, a timing), and one is chosen to show, by an order of precedence that
    replaces `source`'s two values in both copies of the rule. A worker with whisper.cpp
    writes what it hears in the shape of YouTube's captions, so `fitLyrics` times LRCLIB's
    words for a video without captions with no new rule. Lyrics a machine wrote are a draft
    marked as one (about one word in five is wrong) until a person has corrected them, and
    are never sent anywhere. Loudness is measured once and kept as a number the player
    applies; the file is not changed.
19. **A door for AI agents** (*server*). Keys get scopes (`read`, `add`, `jobs`); an agent
    is a linked device of its own kind that can read, add files made from an original and
    start work, and can never delete, touch accounts or a kid profile, or hand the server
    an address. What a key wrote can be undone in one step. A skill folder the server
    serves teaches an agent with a shell the calls; a small MCP endpoint (eight tools at
    most, files as links, never as bytes) is for the ones without. Titles, captions and
    lyrics are strangers' text: the limits above are what bounds an agent that obeys them.
20. **Phones play the server's copy** (*iPhone*, *Android*, in their repositories), once
    item 15 is released.
21. **More tools, each a worker's recipe:** stems (a karaoke mix, louder vocals), a lyric
    video to take elsewhere, lyrics translated by a model in the house.

Not part of this, and why: making YouTube's sound "better" with a model (they are built for
speech or for worse sources, and add a lossy step), pictures made by a model (hours for a
song on the machines there are), an extractor of our own in place of yt-dlp (nobody keeps
one working), sending lyrics a machine wrote to LRCLIB, keeping whole channels by itself.

## Later, not ordered

Passkeys, a customizable button layout (the iPhone has one), the unlock log, an AppImage or
Flatpak, TrueNAS's app catalog.

## Not planned

- **Timing lyrics by ear** for a video played from YouTube: the player is YouTube's embed in
  its own web view, and listening to its sound would mean reaching into that page. A video
  the home server holds is another matter: item 18.
- Everything the iPhone has for being a phone: Picture in Picture, Control Center, AirPlay,
  background play, iCloud, Premium, the share extension, Guided Access, the Duo.
