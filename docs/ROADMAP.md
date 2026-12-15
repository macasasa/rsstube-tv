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

A home server can keep copies of the videos its people choose. Every app then plays the copy
where there is one and YouTube where there isn't, and whatever needs the file itself (AirPlay
in full HD, saving to a phone, lyrics timed by ear) is built on that copy. It is optional:
with downloads off, RSSTube is what it is today. Here the iPhone app is not the
specification: these rules are, and they hold for every item.

### What people see

- **Two steps, two names, two screens.** *Download to Server*, on any video in any list and on
  a whole playlist, puts a copy on the server. *Save to This Device* (Save to iPhone, Save to
  Phone) copies it from the server to a phone, and is offered only once the server has it. No
  app ever downloads from YouTube by itself.
- **Server Downloads** lists what the server holds and is working on: waiting, downloading, on
  server, failed and why; retry, remove, space used. **On This Device** is a separate screen
  on a phone. Removing in one never touches the other.
- **A playlist** shows its count ("34 of 40 on server"). One failed video doesn't stop the
  rest, and what is ready can be saved without waiting. *Keep Downloaded*, a switch on each
  playlist and off until turned on, also downloads what is added to it later.
- **The player says where the picture comes from:** YouTube, My Server or On This Device.
- **Offline mode**, on a phone: on, it shows only what is saved on the device and uses no
  network. Off, it shows everything and picks the source. With no connection the app offers
  to turn it on. Played marks and places are kept, and sent to the server later.

### Settings, on the server's page, for an admin

| Setting | As it comes |
|---|---|
| Downloads | Off; with no worker connected, the page says how to add one |
| Quality | Up to 1080p |
| Play first | The server's copy (or YouTube, and the copy is then the fallback) |
| Storage limit, and free space to leave | A limit has to be chosen when downloads are turned on |
| Who may download | Each user, allowed or not. Never a kid profile, which does play what is held |

### Rules

- **A download problem never stops playback.** Device, then server, then YouTube; a source
  that fails hands over to the next one at the same place in the video.
- **One copy for the house.** Each user who asked for a video keeps it; the file goes when
  nobody keeps it any more. Nothing is removed by itself, played or not, nor when a video
  leaves a playlist. At the limit new downloads wait, and the screen says why.
- **Free in every app,** downloading and saving both.
- **The server program stays what it is:** one program that needs nothing installed, in an
  empty image, asking YouTube's own addresses and nothing else. It gains three abilities:
  holding files, serving them, and handing out work.
- **Everything that needs another program is a worker** (yt-dlp, ffmpeg, a model): a second
  program in `worker/` in this repository, with its own image, on the server's machine or
  on another one in the house. A worker asks the server for work; the server never calls a
  worker and never needs its address.
- **A home server only.** The TV's own server keeps no files and runs no worker.
- **No account with anyone, still:** no cookies, no sign-in, no token service. Everything
  that asks YouTube shares one queue, one request at a time with pauses, and a refusal
  (HTTP 429, "sign in to confirm") stops the queue for hours instead of trying again.
- **An original is never replaced or deleted by a worker or an agent.** Every file made
  from one records what made it (tool, version, model, settings), and can be undone.
- **One file every app plays:** H.264 with AAC in an MP4 whose index comes first, 1080p at
  most. No transcoding and no HLS.
- **Only free tools,** and no model whose licence forbids it is put in an image.

### How it grows

Two contracts carry every later feature, so a new one adds to them and changes nothing else:

- **Sources.** An app asks the server one thing, "how can this video be played?", and gets an
  ordered list: each source with its kind, address, size and what it can do (seek, AirPlay,
  audio only, save to a device). An app skips a kind or an ability it doesn't know, so an old
  app keeps working. The app puts its own saved copy first.
- **Jobs and artifacts.** Work on a file is a job of some kind; its result is an artifact
  beside the original. Lyrics, loudness, previews and stems are each a job kind and an
  artifact kind, not a new table or a new service.

### Check before building

Throwaway code, nothing merged. An answer of no changes the item named.

- The packaged TV app plays H.264 with AAC and seeks in it through the main process (item 16).
- TrueNAS installs the server and a worker from one YAML, and the worker's image is stored
  for free (item 17).
- An iPhone plays a file from the server over AirPlay in full HD, when the server's address
  is plain HTTP and when it is HTTPS, and a saved file with no connection (items 18 and 19).

### The items, in order

15. **Hold and serve** (*server*, *web client*). A media folder beside the library (its own
    setting, so it can be another dataset), with a marker file: when the marker is missing
    nothing is scanned or cleaned. Originals in a tree other players can read,
    `Channel [channelID]/Season YYYY/date - Title [videoID].mp4` with its thumbnail,
    captions and lyrics beside it; only the IDs in brackets are trusted and a name is never
    rewritten. Files made from an original go in `derived/<videoID>/<kind>/`. New tables in
    the same database, beside `records` and never inside it: `media` (a row per held video,
    read by change number like records), `keeps` (which user keeps which video) and
    `artifacts` (every file: kind, original or derived, checksum, size). A file put in
    `import/` with `[videoID]` in its name is taken in, and kept until an admin removes it. The sources call above, and
    `GET /media/...` with byte ranges, for a user who has the video: by the device's key, or
    by a link that names one file and ends by itself, because an Apple TV fetches an
    AirPlay video without the phone's key. Thumbnails are held too, so a list shows offline.
    The web client plays a held video and keeps its place.
    *Done when* an imported file plays in a browser, seeks, and resumes on another device.
16. **The TV plays a held video** (*TV*). A second player beside YouTube's embed: a `<video>`
    fed through the main process, which adds the key, so the interface still has no network
    of its own. Chapters, resume, the queue and the lyrics panel are the ones there are;
    captions are drawn by the app. The player names its source.
    *Done when* a held video plays with the internet unplugged, and taking the file away
    in the middle carries on from YouTube at the same place.
17. **Download to Server** (*server*, *worker*, *TV*, *web client*). A `jobs` table
    (kind, queue, state, attempts, a lease and its heartbeat) and one thread that hands
    work out; progress goes out as notices, never as rows. A worker is a linked device of
    its own kind whose key can only claim work, report on it, send a file in and finish.
    `worker/` drives yt-dlp one video at a time with fixed options. Its image carries
    yt-dlp, the JavaScript runtime yt-dlp needs and ffmpeg, and a daily workflow rebuilds it
    when yt-dlp has a new build, so "the server never updates itself" stays true: what
    installed it updates it. The settings, the menu items, the Server Downloads screen and
    Keep Downloaded, as above. "YouTube changed" is a state the screen names ("Waiting for a
    downloader update"), tried again when the worker is newer. `GET /api/status` says
    whether downloads are on, and an app shows nothing about them when they aren't. README,
    SECURITY.md, CLAUDE.md and [TRUENAS.md](TRUENAS.md) change in the same PR.
    *Done when* a playlist downloads with one broken video in it, the worker stopped halfway
    picks up again, and the queue has run for two weeks on a real server.
18. **Phones play the server's copy** (*iPhone*, *Android*, in their repositories, from here
    to item 20). The system's own player, with AirPlay in full HD on the iPhone, and
    YouTube's player as the fallback. Needs item 15 released.
19. **Save to the device, and offline mode** (*iPhone*, *Android*). The On This Device screen,
    a video or a playlist at a time, going on in the background. Places and played marks made
    offline are merged by when they happened, so an old one never undoes a newer one. The
    kid lock and a kid profile's limits hold with no network.
    *Done when* a kid profile plays a saved playlist in airplane mode and its places reach
    the server afterwards.
20. **Download to Server on the phones** (*iPhone*, *Android*). The menu items and the Server
    Downloads screen, shown only when the server says downloads are on. The last of the phone
    work and an update of its own, described openly to each store's reviewers, so that a
    store that refuses it costs this item and not 18 and 19.
21. **Lyrics on the server** (*server*, *worker*, *TV*, *web client*). Every source of a
    song's lyrics is an artifact (LRCLIB's answer, typed by a person, a dropped `.lrc`, a
    machine's draft, a timing), and one is chosen to show, by an order of precedence that
    replaces `source`'s two values in both copies of the rule. A worker with whisper.cpp
    writes what it hears in the shape of YouTube's captions, so `fitLyrics` times LRCLIB's
    words for a video without captions with no new rule (not tried yet: try it on ten songs
    first). Lyrics a machine wrote are a draft marked as one (about one word in five is
    wrong) until a person has corrected them, and are never sent anywhere. Loudness is
    measured once and kept as a number the player applies; the file is not changed.
22. **A door for AI agents** (*server*). Keys get scopes (`read`, `add`, `jobs`); an agent
    is a linked device of its own kind that can read, add files made from an original and
    start work, and can never delete, touch accounts or a kid profile, or hand the server
    an address. What a key wrote can be undone in one step. A skill folder the server
    serves teaches an agent with a shell the calls; a small MCP endpoint (eight tools at
    most, files as links, never as bytes) is for the ones without. Titles, captions and
    lyrics are strangers' text: the limits above are what bounds an agent that obeys them.
23. **More tools, each a job of its own kind:** search inside videos by what is said, pictures
    while seeking, skipping silence, stems (a karaoke mix, louder vocals), a lyric video to
    take elsewhere, lyrics translated by a model in the house.

Later: whole channels downloaded by themselves, and 4K.

Not part of this, and why: making YouTube's sound "better" with a model (they are built for
speech or for worse sources, and add a lossy step), pictures made by a model (hours for a
song on the machines there are), an extractor of our own in place of yt-dlp (nobody keeps
one working), sending lyrics a machine wrote to LRCLIB.

## Later, not ordered

Passkeys, a customizable button layout (the iPhone has one), the unlock log, an AppImage or
Flatpak, TrueNAS's app catalog.

## Not planned

- **Timing lyrics by ear** for a video played from YouTube: the player is YouTube's embed in
  its own web view, and listening to its sound would mean reaching into that page. A video
  the home server holds is another matter: item 21.
- Everything the iPhone has for being a phone: Picture in Picture, Control Center, AirPlay,
  background play, iCloud, Premium, the share extension, Guided Access, the Duo.
