# Roadmap

What comes next, in order: what the iPhone app has that the server and the TV don't yet, so the
server becomes the one complete RSSTube library for every app in the house, and the TV gets
the iPhone's polish. Remove an item when it ships; its commit and PR are the record.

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

## Next: 1.0.0

Everything numbered on this roadmap is in `master`. The last piece, the iPhone's six
languages for the TV and the server's pages ([LANGUAGES.md](LANGUAGES.md)), is what 1.0.0
adds over 0.9.0: the version and the release are what is left
([PUBLISHING.md](PUBLISHING.md)).

## Later, not ordered

Passkeys, a customizable button layout (the iPhone has one), the unlock log, an AppImage or
Flatpak, TrueNAS's app catalog.

## Not planned

- **Timing lyrics by ear** for videos without captions: the player is YouTube's embed in its
  own web view, and listening to its sound would mean reaching into that page. Revisit only
  if Electron offers a clean, public way to capture a web view's audio.
- Everything the iPhone has for being a phone: Picture in Picture, Control Center, AirPlay,
  background play, iCloud, Premium, the share extension, Guided Access, the Duo.
