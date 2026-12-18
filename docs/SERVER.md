# The RSSTube server

One program (`server/`, Rust) that holds every user's library and is the only thing that talks
to YouTube. Apps and browsers talk to it over HTTP with JSON. This page is the contract: what an
app may ask and what it gets back.

## Running it

```sh
rsstube-server --data <folder> --listen <address:port> [--media <folder>] [--trust-proxy]
```

- Everything is kept in `<folder>/rsstube.db` (SQLite). A snapshot of the folder is a backup.
- `--media` is where it keeps videos as files ([below](#held-videos)); without it, it keeps none.
- The same from the environment: `RSSTUBE_DATA`, `RSSTUBE_MEDIA`, `RSSTUBE_LISTEN`, `RSSTUBE_TRUST_PROXY=1`.
- It speaks plain HTTP. Reach it from outside the home network through a VPN, a tunnel or a
  reverse proxy that adds HTTPS; never forward a port to it.
- `--trust-proxy` only when a proxy is the only way in: its `X-Forwarded-For` (last entry) and
  `X-Forwarded-Proto` are then believed, for counting wrong sign-ins per visitor and marking the
  cookie `Secure`.
- Stopped with Ctrl-C or SIGTERM, it finishes what it is doing and writes what isn't written.
- `rsstube-server --check [--listen <address:port>]` starts nothing: it asks the server running
  on this machine whether it answers and ends with 0 or 1. It is the health check of the
  container image ([deploy/Dockerfile](../deploy/Dockerfile)), which holds only the program.

On TrueNAS: [TRUENAS.md](TRUENAS.md).

Opened in a browser, the server is a client of its own (built into the program, in
`server/src/server/pages/`): setting it up and signing in, then the library as on the TV (the
lists, playlists, folders, search, profiles and kid mode) and a player. Add from YouTube takes
any link, as on the TV, and an empty library offers the starter channels. Channels has
unsubscribing and folders; a playlist's More menu has sharing, its order, renaming, how it
plays and deleting it; Profiles has making them, their photos and everything kid mode sets. It makes the same
calls as the apps below, so it decides nothing itself. Settings has the open profile's settings
(each other profile's are on its card in Profiles), letting a device in by its code, devices,
the library as a file in and out, the password, for the admin users, and the version. An admin
is also told when a newer version is out: a line in the side menu until it is waved away, and
in Settings always. The pages speak the browser's language where RSSTube has it, from
`GET /lang/<code>.json` (the TV app's own tables, open to anyone as the sign-in page is), and
English otherwise ([LANGUAGES.md](LANGUAGES.md)). The server's answers are never sentences:
an error is a word (`{"error": "taken"}`), which each app says in its own language.

A video the server holds plays in the browser's own player. For any other, the player is YouTube's privacy-enhanced embed (`youtube-nocookie.com`) in a frame, talked to by
its documented messages. A web page can't reach into YouTube's frame, so the TV app's ad
blocking isn't there: a browser's own ad blocker is. The pages' policy lets them run only their
own scripts, frame only that player, load pictures only from YouTube's image hosts, and send
data only to this server. The frame alone gets the server's address as its referrer, which
YouTube needs to play an embed. The profile's Captions setting is the embed's `cc_load_policy`
when on, and a `setOption` of no captions track when off (the CC button still works). Its
Beside the Video shows the description under the player, its times playing from there; a
transcript and lyrics are the TV app's. A video whose description lists chapters has them
under the player whatever that setting is: the one that plays stands out, and each plays from
its start.

## Who is asking

- **The first user is the admin**, made on the setup page while there is no user. Admins make
  the others. The last admin can't be demoted, disabled or deleted.
- **An app** sends `Authorization: Bearer <key>`.
- **A browser** signs in with `"cookie": true` and gets the key in a cookie (`HttpOnly`,
  `SameSite=Strict`). Every request of its that changes something must carry the header
  `X-RSSTube-Request: 1`, and its `Origin`, when sent, must be the server.
- **An app signs in too** (the iOS app, the TV app): `POST /api/sign-in` without `cookie` trades
  the name and password for the device's own key, and the app keeps only the key. It counts as
  a browser.
- **Or a TV or app is linked, with no password typed on it:** it asks for a code, shows it, and
  collects its key once someone signed in has approved the code. That key lasts until revoked.
- A browser's key ends after 30 days unused. A new password signs the user's other browsers out.
  So a device that signed in asks for the password again then; a linked one never does.
- Wrong passwords, wrong link codes and wrong kid PINs make the asker wait, longer each time.

## Answers

Always JSON. A refusal the person should read comes with status 200 as `{"error": "<word>"}`
(`empty`, `taken`, `weak`, `wrong`, `lastAdmin`, `notFound`, `expired`, `tooMany`, …).
Other statuses: 400 `bad` (wrong arguments), 401 `signIn`, 403 `notAllowed`, 404 `notFound`,
413 `tooBig`, 429 `wait` with `seconds`, 500 `broken`, 503 `busy`.

## Open to anyone

| Request | Body | Answer |
| --- | --- | --- |
| `GET /api/status` | | `{name, version, needsSetup, downloads}`; `downloads`: an admin turned them on |
| `POST /api/setup` | `{name, password, device, cookie?}` | as sign-in; works once |
| `POST /api/sign-in` | `{name, password, device, cookie?}` | `{key, user}`, or `{user}` and a cookie |
| `POST /api/link/start` | `{device}` | `{code, secret, expiresIn}` |
| `POST /api/link/collect` | `{secret}` | `{waiting: true}`, then once `{key, user}` |

## Signed in

| Request | Body | Answer |
| --- | --- | --- |
| `GET /api/me` | | `{user, devices}` |
| `POST /api/me/password` | `{current, new}` | `{}` |
| `POST /api/sign-out` | | `{}` |
| `POST /api/devices/rename`, `/remove` | `{id, name?}` | `{}` |
| `POST /api/link/waiting` | `{code}` | `{device}`: what is about to be let in |
| `POST /api/link/approve` | `{code}` | `{}` |
| `GET /api/events?after=<cursor>` | | `{cursor, notices}`; held open up to 25 s |
| `GET /api/library/records?since=<seq>` | | the library's rows changed since `seq`: [below](#for-a-mirroring-client) |
| `POST /api/library/<call>` | a list of arguments | `{result}` |
| `POST /api/rules/<call>` | a list of arguments | `{result}` |

`/api/events` without `after`, or with a cursor the server no longer has (it restarted), answers
`{cursor, reset: true}`: redraw everything and carry on from that cursor. A notice is
`{name: "changed", detail: "media" | "videos" | "channels" | "playlists" | "profiles" | "settings" | "filter" | "progress" | "refresh"}`
or `{name: "refresh", detail: {done, total}}`.

**Library calls** are the ones the interface has always made, with the same arguments and
answers (`server/src/server/calls.rs` is the list): `state`, `sidebar`, `list`, `channels`,
`subscribe`, `refresh`, `setWatched`, `saveProgress`, `createPlaylist`, `lookup`, `queue` and
the rest, plus `importOPML`, `exportOPML`, `importBackup`, `exportBackup`, which take and give
the file's text. Each user has one library; each device has its own place in it (the open
profile, each list's filter, the picture quality).

`list` `[{search, searchAll}]` with a search finds the videos that have every one of its words,
in any order, each in the title or in the channel's name, case and accents ignored
(`core::rules::search`: at most 12 words, the rest left out). Only spaces is no search.

`lookup` `[text]` says what a link is, for the question Add asks and the card above it, as the
iOS app draws one. Its `type` is `channel`, `video`, `playlist`, `mix` or `shared`, or there is
an `error`. A card's picture is a video's thumbnail (`firstVideoID`) or a channel's `avatarURL`:

- `channel`: `link`, and when YouTube could be asked, `channel` `{channelID, title, avatarURL,
  handle}` (`handle` like `@veritasium`) and `following`: null, or `{title, folder}` when the
  open profile follows it (`folder` null for none). Without them, follow it by `link` as before.
- `video`: `link`, `video` `{videoID, title, authorName, authorChannelID, duration}`,
  `description`, and `list` when it was opened in one: `{listID, kind}` (`playlist`, `mix` or
  `personal`). For a playlist the open profile follows, `existing` too; otherwise, when YouTube
  could be read, `title`, `count`, `ownerName`, `ownerChannelID`, `firstVideoID` (for a mix,
  the video itself) and `existing: null`. The video is what was being watched in that list.
- `playlist`: `link`, `listID`, `title`, and either `existing` or `count`, `ownerName`,
  `ownerChannelID`, `firstVideoID` and `existing: null`. `mix`: `link`, `listID`, `title`,
  `count`, `firstVideoID`. `shared`: `link`, `title`, `count`, `kind`, `existing`,
  `profileName` (only with several profiles), `firstVideoID`.
- `existing` is a followed playlist: `{id, name, count, firstVideoID}`.

**Where a list was left** is each device's own, per profile, and never mirrored. `state`,
`sidebar` and `list` give it as `filter`: `{show, layout, scope, playlistID, mix}`, the same in every
list, and the open Show list's own `{grouping, sort, perGroup, folds}`. Each of Unwatched, Watch
Later, History and All Videos keeps those four for itself (a playlist, a search and a list
without groups are one ungrouped list and have none). `setFilter` `[patch]` sets any of them;
`grouping`, `sort` and `perGroup` go to the list that shows once the patch is in, and a value
that is none of the choices changes nothing.

- `perGroup`, Videos per Group, is `"5"`, `"10"`, `"25"` or `"all"`: how many videos a group
  shows before its Show More. All Videos and History start at 10, Unwatched and Watch Later at
  all.
- `folds` is `{foldedByDefault, exceptions}`: every group open or every group folded, plus the
  groups (a channel's ID, a folder's name) turned the other way since, so a channel followed
  after Collapse All arrives folded. Kept per grouping. `foldGroup` `[group]` turns one group,
  `foldAllGroups` `[isFolded]` is Collapse All or Expand All; both answer the filter.
- `list` `[{search, searchAll, columns, more}]` takes how the asking screen shows it: `columns`,
  a grid's (1 when left out), and `more`, how often Show More was pressed in each group,
  `{<group>: <times>}`, which the screen keeps and the server never saves. A grouped list
  answers `grouped: true`, `limit` (null for all) and `oneGroup`: narrowed to one channel, or
  grouped by folder and narrowed to that folder, it has no limit and no fold. Each section has
  `count`, all the group holds, `folded`, and in `videos` only what shows: the limit, again for
  each Show More, rounded up to a full row of `columns`, none when folded.

**Lyrics** are looked up by an app, never by the server, and only what `lyricsRequest` allows.
`lyricsRequest` `[videoID, playlistID]` answers `{videoID, title, channel, duration}` for a
video in a Music playlist of a profile that turned Lyrics from LRCLIB on, else null. With a
third argument `{song: true}` the answer also has `song`: the song YouTube's own Music card
names on the video's watch page, `{title, artist}` as the card shows them, or null when the
page has no such card (YouTube leaves the cards out of some answers, so the server reads a page
without one a second time before saying so). A page that couldn't be read is `songError` (`"offline"` or `"busy"`)
and no `song`: nothing was learned, so an app keeps no "not found". The page is read only then,
so an app asks for it last, once the title found nothing.

**Many playlists.** `sidebar` has every playlist in `playlists`, and for a menu with little
room `shownPlaylists`: the IDs to list, all of them up to five, otherwise the five opened last
on this device, in the order they are listed in (`core::rules::recent`). `offersAllPlaylists`
says whether the menu ends in All Playlists: from two playlists up. A playlist counts as opened
when `setFilter` makes it the list, so there is no call for it. `allPlaylists` `[search]`
answers `{playlists, total, mix, playlistID, shuffles, repeatMode}`: every playlist, or those
whose name has every word of the search, with what is open and the mix's Shuffle and Repeat.

**A mix** is several playlists shown and played as one. `setFilter` `[{mix: [playlistIDs]}]`
opens it, and it lasts until another list is chosen (a patch with `show`, `scope` or
`playlistID`). The filter's `mix` is its playlists that still exist, in the order they are
listed in; one left opens as that playlist, none is no mix. It is this device's and is never
mirrored, as are its Shuffle and Repeat: `setMixSettings` `[{shuffles, repeatMode}]`.

- `list` answers it like a playlist, one section, with `mix` in place of `playlist`:
  `{playlists: [{id, name, kind, count}], count, duration, kind, sharedKind, shuffles, repeatMode}`.
  The videos come playlist by playlist, each once, where it comes first
  (`core::rules::combined`). `kind` is `music` only when every playlist is Music.
- Each video has `isSong`, and a song has `fromPlaylistID`, the Music playlist it comes from.
  In a mix of both kinds a song stays a song: no watched mark, no place kept, lyrics asked by
  its playlist. A video that is also in a video playlist of the mix is a video.
- `queue` `[videoID, {mix: true}]` plays what the open mix shows, by the mix's Shuffle and
  Repeat. The answer has `mix`, the playlist IDs, and no `playlistID` or `title`.
- `saveAsPlaylist` `[name, kind?]` keeps the open mix: a new playlist of that name with the
  mix's videos, Shuffle and Repeat, opened in its place. The answer is `{id, name}`, or
  `{error: "empty" | "taken" | "kind" | "notFound"}`. `kind` is needed only when `sharedKind`
  is null, a mix of both kinds. A copy: what its playlists get later stays theirs. With a
  playlist open instead, it copies that playlist.

Calls added for the iOS app: `setProfileOrder` `[ids]` and `setPlaylistOrder` `[ids]` (the open
profile's playlists) put them in that order, by setting each one's `sortIndex`; any left out
follow in the order they had. Things with a `sortIndex` come first in `state`, `sidebar` and
the playlist picker; the rest follow as before (profiles as made, playlists by name). A new
profile or playlist goes last.

An app that shows a new playlist or profile at once (the iOS app) names it itself:
`createPlaylist` `[name, kind, video, id]` and `createProfile` `[name, isKid, id]` take its UUID
as the last argument (36 characters, any case, kept as sent). The answer echoes it as `id`. An ID
that isn't a UUID answers `{error: "invalid"}`, and one that any of the user's profiles or
playlists already has, in any profile and any case, `{error: "taken"}`; then nothing is made.
The server never swaps in another ID. Without `id` the server makes one, as before.

`addItem` `[playlistID, videoID]` adds a video to a playlist of the open profile and does
nothing when it is already there (`toggleItem` would take it out). The answer is whether the
video is in the playlist now: false only when there is no such playlist.

**Profile settings** (`setSettings` `[profileID, patch]`) take only the keys the server knows,
plus each app's own object: `ios`, which the iOS app keeps there (its button layout, picture
in picture, Hide YouTube Controls, …), and `android`, the Android app's (its button layout,
Picture in Picture When Leaving, a kid's unlock methods, …). The server never reads them, but
for the one key of `ios` under [Folder icons](#folder-icons). Each is kept apart: its keys
are merged into what is kept, a key set to null is removed, `ios: null` (or `android: null`)
removes it all, and it may be at most 64 KB as JSON. The answer is null, or
`{error: "invalid" | "tooBig"}` for one that isn't an object or is too large (then nothing of
the patch is set). They come back in the profile's `settings` and go with the library in
`exportBackup` and `importBackup`.

<a id="folder-icons"></a>**Folder icons** are a profile setting every app shares: `folderIcons`,
an object of folder name to icon name, in the profile's `settings`. The names are fixed and
never renamed (`server/src/core/folder_icons.rs` lists them: `star`, `music`, `tech`, …);
`folder`, the plain one, is no entry. A name a version doesn't know shows as the plain folder
and is kept as written.

- The server keeps them in step with the folders: renaming a folder moves its icon, a folder
  merged into one that exists keeps that one's, and removing a folder drops its icon.
- `setFolderIcon` `[folder, icon]` sets one for the open profile; `folder` or null is the plain
  one. The answer is `{}`, or `{error: "empty" | "invalid"}`. The folder may be one that a
  channel is about to get.
- An app that mirrors the library may write them whole: `setSettings` with `folderIcons` as the
  complete object, or null for none. Anything that isn't an object answers `{error: "invalid"}`.
- `sidebar` has `folderIcons` for the folders that exist, and a folder group in `list` has `icon`.
- **Before this**, the iOS app kept them inside `ios`, as `ios.folderIcons`. While a profile has
  no `folderIcons` of its own, that copy is what counts, so those icons show everywhere. The
  first icon set through the server writes `folderIcons`, which counts from then on; `ios` is
  left as the app wrote it. An app should read `folderIcons` when the profile's settings have
  it, and write it.
- The rule call `folderIcons` gives every icon in groups, each with RSSTube's own drawing of it:
  `[{title, icons: [{name, path}]}]`, `path` an SVG path on a 24 by 24 grid, drawn as a line.
  The TV and the web client draw from it; the iOS app has its own symbols.

<a id="keep-videos"></a>**Keep Videos** keeps a library small: the profile setting `keepVideos` is `"threeMonths"`,
`"oneYear"` or `"forever"`, and null, until one is chosen, is a year. A name the server doesn't
know (a later version's) is kept as written and removes nothing. A video stays if any one holds
(`core::rules::keep`):

- it is the person's: played, in Watch Later, in a playlist, or stopped partway;
- it is among its channel's 30 newest of its kind, Shorts counted apart, every video tied with
  the 30th included (a refresh can return those);
- it is newer than the period;
- it has no date.

The rest of a followed channel's videos are removed, and so is a video of no channel that is in
nothing and was never played, a day after it arrived. The server does this after every refresh
of the profile and at once when `keepVideos` is set; History, Watch Later and playlists never
change. `keepVideosCount` `[profileID, period]` says how many videos choosing `period` would
remove now, for the question an app asks first. A mirror hears of each removal as a `deleted`
video row, so its copy shrinks too, and it never removes by itself. A refresh never brings one
back as new: a video older than the period that a source still lists arrives watched.

**Older videos**, past what the library keeps, are read live from YouTube and never saved by
being looked at. `olderVideos` `[channelID, next]` answers `{videos, next}` for a channel the
open profile follows: `videos` are its uploads the library doesn't hold, newest first, each as a
list's video with `isOlder: true`, an estimated `publishedAt` and `isWatched: true`; `next` is
what to send back for the page after, null at the end. It is `{token, clientVersion}`, both
YouTube's own, sent back to YouTube and nowhere else. Pages that hold only what the library has
are passed over, four at most for one answer, so `videos` may be empty while `next` is not.
`{error: "notFound" | "offline" | "busy"}` when the channel isn't followed or YouTube didn't
answer. A video is saved only when the person plays it or puts it in a list: the app then calls
`addVideo` `[{videoID, title, authorName, authorChannelID, duration, approximateAge}]`, where
`authorChannelID` is the followed channel (so it is saved as that channel's, watched) and
`approximateAge` is how many seconds ago it was uploaded. This reads YouTube's Videos page and
its "more" answers, so it is the first thing to look at when YouTube changes that format:
`cargo test live -- --ignored` asks the real YouTube for two pages.

**A profile's photo** lives in the library, so every device shows the same one.
`setProfilePhoto` `[profileID, photo]` sets it: `photo` is base64 (standard alphabet) of a JPEG
or PNG of at most 64 KB, ideally a 256-pixel square (the iOS app's picker makes one), or null
to take it away. The answer is `{}`, or `{error: "tooBig"}` over 64 KB and `{error: "invalid"}`
for anything that isn't base64 of a JPEG or PNG; then the photo stays as it was. In the state,
each profile has `photoVersion`: null without a photo, else a short name for that exact
picture, so the answer stays small. When it changes, `profilePhoto` `[profileID]` gives the
picture as `data:image/jpeg;base64,…` (or `image/png`), null without one. A mirror finds it in
the profile record's body as `photo`, the base64 itself, with no field when there is none; it
goes with the library in `exportBackup` and `importBackup`, and a backup's photo that isn't one
is let go without refusing the backup.

<a id="held-videos"></a>**Videos kept as files.** A home server started with `--media` can hold copies of videos, one
for the whole house. They are downloaded by its worker ([below](#downloads))
or put by hand in its `import/` folder, named with `[videoID]` (beside it `… [videoID].en.json3`
captions and `… [videoID].jpg`). An MP4 every app plays (H.264 with AAC, its index first) is taken
as it is. Anything else (`.mp4`, `.m4v`, `.mov`, `.mkv`, `.webm`: another codec, HDR, its index
last) is kept as it came, as the original, beside the library's other originals (`… .source.mkv`),
and the video is `converting` until a worker made the file every app plays from it, into
`derived/` (a `convert` job, [below](#for-a-worker)). An original in an MP4 or QuickTime file whose
picture is sharper than that one and in a codec a device can be asked about (AV1, VP9, HEVC as
`hvc1`) is then served as the sharper file itself (`serverHigh`): a phone's 4K HDR video plays as it
was recorded on a device that decodes it, and as 1080p everywhere else, with no second 4K copy.
In `list`, `queue`, `videoDTO` and `fillDetails` a held video has `onServer: true`.

- `sources` `[videoID]` says how a video can be played: `{sources: [{kind, abilities, …}]}`, in
  the order to try. Skip a `kind` or an ability you don't know, put your own saved copy first,
  and go to the next one at the same place when one fails. `youtube`
  is always there, last unless the admin wants it first.
- `kind: "server"` has `url`, `mediaType`, `size`, `duration`, `width`, `height` and `captions`
  `[{languageCode, kind, url, webVTT}]`, named as YouTube names its tracks (`kind` is `"asr"`
  for generated ones), so `bestTrack` takes them; `url` is json3, `webVTT` the same for a
  browser's own player.
- `kind: "serverHigh"` is a sharper file of the same video (1440p and up, in AV1 or VP9, or an imported
  original's HEVC, in an MP4 or a QuickTime file), before the `server` one. It has the same fields,
  with the container and codecs in `mediaType`. Take it only when the device
  plays that well (a browser's `mediaCapabilities`, AVFoundation's support for AV1); if not, go on to
  `server`, which every app plays. There is none without a `server` source beside it.
- `GET /media/<videoID>/video`, `/video-high`, `/thumbnail` and `/captions/<n>` (`.vtt` for WebVTT) answer with
  the key or cookie of a user who has the video in any profile, 404 for anyone else. One byte
  range at a time (206, 416), `HEAD`, and an `ETag` with `If-None-Match` and `If-Range`.
- `mediaLink` `[videoID, "video"]` answers `{url, expiresIn}`: an address for that one file that
  needs no key, for a player that can't send one (AirPlay). It ends by itself, when the device
  that asked is signed out, and when the server restarts.
- `heldVideos` `[]` is the IDs of every held video in this library, for an app that keeps a
  copy: ask again after a `media` notice. They are never in the library's records.

<a id="downloads"></a>**Download to Server.** Offered where `state` has `mayDownload: true`: an admin turned
downloads on, this user may, and the open profile isn't a kid's. Anywhere else these calls answer
`{error: "notAllowed"}` and an app shows nothing about downloads.

- `download` `[[videoIDs]]` and `downloadPlaylist` `[playlistID]` have videos of the library
  downloaded, and kept by this user: `{count}`. Asked for again, one that failed is tried again.
- `setKeepsDownloaded` `[playlistID, on]`: everything in the playlist, and what is put in it later.
- `setDownloadQuality` `[playlistID, height]`: the most this playlist's downloads take, one of 480, 720,
  1080, 1440, 2160 and 4320, or 0 for the server's own. What this user keeps of it already gets a
  sharper file beside it, `{count}`; nothing is taken away. A playlist's header has `downloadQuality`.
- `playlistDownloads` `[playlistID]`: what a playlist's header says of downloads, for an app that
  keeps a copy of the library and never opens a playlist with `list`: `{count, kept, onServer,
  keepsDownloaded, downloadQuality}`, or `{error: "notFound"}`. A server before 0.12.2 doesn't know it.
- `removeDownloads` `[[videoIDs]]`: this user keeps them no more. The files go when nobody does.
- `activity` `[]` is the Activity screen: `{now, attention, waiting, there, used, limit, holds, nextIn,
  isStopped, mayStop}`. `now` (on its way) and `attention` (failed, or its file is missing) are videos as
  in `downloads`; `waiting` and `there` are groups, one per playlist: `{id, name, isMusic, there, total,
  size, videos}`, with `id` and `name` null for the videos of no playlist. A server before 0.12.0
  doesn't know this call.
- `tryDownloadsAgain` `[]`: everything of this user's that failed, `{count}`. `stopDownloads` `[on]`, for
  an admin: nothing new is started until it is turned off; `holds.reason` is then `stopped`.
- `state` has `activity: {downloading, waiting, failed}` beside `mayDownload`, for a line in a menu.
- `downloads` `[]` is the same as one list: `{videos: [{videoID, title, channelTitle, state,
  reason, step, done, total, speed, size, height, isKept}], used, limit, holds, nextIn}`, for an admin
  everyone's.
  `state` is `downloading`, `waiting`, `failed`, `onServer` or `missing`; `reason` a word:
  `update` (YouTube changed: waiting for a newer downloader), `busy`, `full`, `later`, `offline`,
  `workerDisk`, `gone`, `signIn`, `members`, `unplayable`, `tool`. `holds` says why nothing moves:
  `{reason: "noWorker" | "full" | "busy" | "noFolder" | "stopped" | "off", until?}`, or null. A change of state
  is a `media` notice; how far a download is comes only by asking, every second at most and only
  while a screen shows it: `done` and `total` in bytes, `speed` in bytes a second, and `step`
  (`asking`, `downloading`, `sharper` for the sharper file, `finishing`, or null when the downloader doesn't say). `nextIn` is what
  is left of the pause between two videos, in milliseconds, or null.
- In a list a video the user keeps has `isKept: true`, and `download: "waiting" | "downloading" |
  "failed"` until it is there. A playlist's header has `kept`, `onServer` (how many) and
  `keepsDownloaded`. A kept video stays in the library, whatever Keep Videos says.

**Rule calls**: `resumePosition`, `skipTap`, `timestamps`, `mathQuestion`, `parseCaptions`,
`bestTrack`, `chapters`, and `rowInClearView` `[rowTop, rowBottom, {offset, height, coveredTop, coveredBottom}]`:
whether a row of a scrolling list shows whole, clear of what covers the list's ends, all in the
list's own coordinates. A screen asks it when its player closes, to move the list to the video
that played only when that video isn't in view already.

`songBreaks` `[lines]` takes a song's timed lines, `[{start, end, text}]`, and gives them back
with a row for every instrumental break: `[{start, end, text, isBreak}]`, a break with no text.
A break is the intro before the first line and every silence of five seconds or more left once
the line before stopped being the current one (four seconds after it ends); it runs until the
next line starts. A caption that is only music notes is a break, however short.

`fitLyrics` `[lines, captions]` puts a song's lyrics in step with the video by one of its caption
tracks (YouTube's json3, as `parseCaptions` takes it), as the TV does (`core/lyrics.js`, the same
rule): lines whose words are found together in the captions say when they are sung here.
`lines` are `[{start, end, text}]`: timed (each line with words has a `start`), for this
recording or another, or the words alone (`[{text}]`, blank lines allowed). The answer is
`{lines: [{start, end, text}], timing}`, `timing` either `{segments: [{from, shift}]}` (timed
lyrics moved: from `from` on, by `shift` seconds; none when in step already) or `{starts}` (a
time for each line with words). Null when the captions say too little (another language, too
few words, something else said) or contradict themselves: then show the lyrics as they came.
`lyricsTimingTracks` `[tracks]` (`[{languageCode, kind}]`, `kind` `"asr"` for YouTube's own)
says which tracks to try, in order, as places in the list: the written ones in the sung
language, then the generated one; with none generated, up to five, English first.

`chapters` `[description, duration]` reads a video's chapters from its description the way
YouTube does: lines that each start or end with a time, the first at 0:00, at least three, in
order, each at least 10 seconds long. The answer is `[{title, start, end}]` in seconds, empty
when the description lists none (a time in a sentence, a tracklist that starts later). `duration`
is the video's length, 0 while it isn't known: with it a time past the end closes the list and
the last chapter ends there; without it the last `end` is null. A player asks once it has the
description and again once it knows the real length. A chapter is the one playing from its
start until the next one starts.

## Admin

`GET /api/admin/users`, and `POST /api/admin/users/create` `{name, password, isAdmin?}`,
`/rename` `{id, name}`, `/password` `{id, password}`, `/admin` `{id, isAdmin}`, `/disabled`
`{id, isDisabled}`, `/delete` `{id}`, `/devices` `{id}`, `/devices/remove` `{userID, id}`.
Deleting a user deletes their library and devices.

`GET /api/admin/media` answers `{folder, size, videos, refused}`: `folder` is `ready`, `none` (none
was named), `missing` (its disk isn't there) or `refused` (it can't be written to), `refused`
the files in `import/` that weren't taken in, `[{name, reason}]`. `POST /api/admin/media/remove`
`{videoID}` deletes a video's files; it stays in every library.

`GET /api/admin/downloads` answers `{on, folder, height, youtubeFirst, limitGB, freeGB, used, free,
holds, workers: [{id, userID, name, lastSeenAt, tool}], waitingWorkers: [{code, name}]}`.
`POST /api/admin/downloads/settings` takes any of `{on, height, youtubeFirst, limitGB, freeGB}`
(`{error: "noLimit" | "noFolder" | "invalid"}`: turning downloads on needs a limit), `/approve`
`{code}` lets a worker in, and `/api/admin/users/downloads` `{id, mayDownload}` says who may
download. A worker is removed as a device is.

In the folder, `library/` is readable to people and other players, `Channel [channelID]/Season
YYYY/date - Title [videoID].mp4` with everything else of the video beside it under the same name.
Only the ID in brackets is trusted and a name is never rewritten. `.rsstube-media` marks the
folder: once it was set up, a missing marker means a missing disk, and nothing is scanned,
removed or called gone until it is back (`server/src/media.rs`). A held video's picture comes from
YouTube's own image host, `i.ytimg.com`, and is kept too, so a list shows without the internet.

`GET /api/admin/update` answers `{version, checks, checked, available, dismissed}`: the version
that runs, whether newer ones are looked for, whether GitHub has answered, the newest release
when it is newer (`{version, notes}`, else null), and whether an admin said not to show that one
again. `POST /api/admin/update/check` `{on}` turns looking on or off, and
`/api/admin/update/dismiss` `{version}` stops that version being pointed at, for every admin.

This is the server's one request that isn't to YouTube: the newest published release, asked of
GitHub at a fixed address that carries nothing (`server/src/updates.rs`). It is asked only when
an admin's page asks for the status, at most once a day, and not at all once turned off. So the
app's own server, whose page nobody opens, never asks. The server never updates itself: what
installed it does.

## For a mirroring client

An app that keeps its own copy of the library (the iOS app keeps one in Core Data, so its
screens work as they always have) reads it with `GET /api/library/records` and changes it only
with library calls. **The copy never writes a record.** Every change is a call; the server
decides, then the copy reads what that made of the rows. There is nothing to merge and no
conflict to settle.

This arrived in version 0.2.0, with client-chosen IDs; `GET /api/status` gives the version, and the
iOS app refuses an older server with a request to update it.

`GET /api/library/records?since=<seq>[&limit=<n>]` answers

```json
{"seq": 1795885189801, "records": [{"kind": "video", "id": "default|video1_____", "body": {…}}],
 "deleted": [{"kind": "item", "id": "<playlistID>|<videoID>"}], "device": {…}, "reset": true, "more": true, "after": 812}
```

- A record is one row as the library keeps it: `kind` is `profile`, `channel`, `video`,
  `playlist` or `item`, `id` is its key (`<id>` for a profile or playlist,
  `<profileID>|<channelID>`, `<profileID>|<videoID>`, `<playlistID>|<videoID>`), and `body` is
  the thing in the backup file's shape. A profile's body has no `settings.pin`; `hasPIN` says
  whether it has one, and `checkPIN` checks one. Its `photo`, when it has one, is the
  picture as base64. Skip a kind you don't know.
- `device` is the asking device's own state (`currentProfileID`, `onboarded`, `quality`,
  `transcriptLanguage`), in every answer.
- Keep `seq` and send it as `since` next time: the answer is every row written since and every
  key deleted since. Ask again when `/api/events` has a notice.
- **`reset: true`**: the answer holds every row, so replace the copy with it. It comes for
  `since` missing or 0, and for any `seq` this run of the server can't answer for: from before
  it restarted (the file may have been put back from a snapshot), from before deletions older
  than 30 days were let go, or larger than any it gave. So after a server restart every copy
  is read once in full.
- **Pages**: an answer is at most `limit` rows (2000 at most and by default). With `more: true`,
  ask `?since=<the same since>&upto=<seq>&after=<after>` for the next page; every page has the
  same `seq` and `reset`, and `deleted` comes on the first. Keep the new `seq` only once the last
  page is in. A row that changes while the pages are read is left out of them and comes next
  time. `{error: "expired"}` for a page means the server restarted meanwhile: start over from
  your last `seq`.
- Rows are written twice a second, but this request writes what is waiting first, so an answer
  asked right after a call already has its change.

## For a worker

The server runs no other program and downloads no video. What needs one is work for a **worker**
(`worker/`), in its own container or on another machine, which asks the server for it; the server
never calls a worker. `worker/` does two kinds of work: `download`, with yt-dlp and ffmpeg, and
`convert`, the file every app plays made from an imported original, with ffmpeg.

A worker is linked like an app, with `"kind": "worker"` in `POST /api/link/start`; only an admin can
let it in, on the server's page. Its key opens the calls below and nothing else (403).

| Request | Body | Answer |
| --- | --- | --- |
| `POST /api/work/claim` | `{tool, kinds?}`: the tool with its version, and the kinds of work it does (`["download", "convert"]`; without it, `download` only) | `{job: {id, kind, videoID, height, room, high?, has?, size?}}` or `{job: null}`; held open up to 25 s |
| `GET /api/work/<id>/source` | | a `convert` job's original, `size` bytes, ranges as for any file |
| `POST /api/work/<id>/progress` | `{step, done, total, speed}`: `asking`, `downloading`, `sharper`, `finishing` or `converting`, bytes, bytes a second | `{}` |
| `PUT /api/work/<id>/video` | the file, with its `Content-Length` | `{}` |
| `PUT /api/work/<id>/video-high` | the sharper file | `{}` |
| `PUT /api/work/<id>/captions?language=<tag>[&generated=1]` | json3 | `{}` |
| `POST /api/work/<id>/done` | `{title, channelTitle, channelID, publishedAt, high?, highNeeds?}`, as far as known | `{}` |
| `POST /api/work/<id>/failed` | `{reason, needs?, retryAfter?, message}` | `{}` |

- `{cancelled: true}` to any of them: the job isn't this worker's any more. Stop, and throw away
  what there is. A job not heard of for two minutes is given out again, so say something at
  least every few seconds; a claim gives up whatever job the worker had.
- `{error: "full"}` to a file: there is no room for it. `failed` with `"full"` and the size in
  `needs` then waits for room.
- **Everything that asks YouTube is one queue**: one job at a time, 10 to 20
  seconds between two, so a worker adds no pause of its own there. `failed`
  with `"busy"` (HTTP 429, "confirm you're not a bot") stops the whole queue for 15 minutes,
  then an hour, then four hours each time until a video comes again, or
  `retryAfter` seconds, whichever is longer. `"update"` (the tool can't read YouTube any more) waits
  until a claim names another `tool`. The reasons are in `server/src/downloads.rs`, `fail`.
- The video has to be H.264 with AAC in an MP4 whose index comes first; anything else is refused.
- **A `convert` job** is the house's own work, beside YouTube's queue: none of its pauses hold it up,
  and none of its refusals come from it. Fetch the original from `source`, make the file every app
  plays (H.264 with AAC, the index first, the shorter side at most 1080, HDR brought to standard
  colour and tagged so), send it as `video`, then `done` `{}`. `failed` with `"unplayable"` (nothing
  reads the original) leaves it; anything else is tried again a few times. The worker reports its
  progress in the original's bytes, so a screen says how far it is the same way.
- A job with `high` wants a sharper file too, up to that height, AV1 or VP9 with AAC in an MP4; `has:
  true` says the first is there and only this one is missing. `done` then says in `high` what became of
  it: `here`, `none` (YouTube has nothing sharper: it isn't asked for again), or a reason as `failed`
  has them, with `highNeeds` for `full`. The first file is kept whatever it says.
