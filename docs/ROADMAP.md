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
  a controller), `data-key` on redrawn controls, `rem` sizes, every string through `t()`,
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

## 1. Search and lists (0.9.0)

1. **Search finds every word, in any order** (*server*; TV and web client get it free).
   "radio night" finds "Night Radio"; "godot ios" finds "One year of shipping Godot on iOS".
   Port `SearchWords` (at most 12 words, duplicates dropped, each must appear in the title or
   the channel's name) into `Session` where `needle` is matched today (`library/session.rs`,
   `names::fold` stays the comparison: case and accents ignored). Tests from
   `SearchWordsTests`.
2. **Each Show list keeps its own Group By, Sort, folds and Videos per Group** (*server*,
   *TV*, *web client*). Today one filter per profile per device (`device.filters`) holds
   show, grouping, layout and sort, and Show More adds a fixed page. Make the filter keep
   grouping, sort, folds and Videos per Group per Show list (Unwatched, Watch Later,
   History, All Videos, a playlist), still per device and profile, never mirrored. Port
   `VideosPerGroup` (5, 10, 25, All; Show More reveals the same count again, rounded up to
   full rows in a grid) and `GroupFolds` (all open or all folded, plus the groups turned
   the other way, so a channel followed after Collapse All arrives folded). TV: Videos per
   Group, Collapse All and Expand All in the list's options; kid list options still decide
   what a kid may change.
3. **Next and Previous bring the playing video to the middle of the list** (*TV*). Coming
   back to a list, it moves only when the row isn't in clear view. `PlayingRowReveal`
   without its Picture in Picture part.
## 2. Playlists: finding one, playing several (0.10.0)

The iOS decision (its ROADMAP, "Many playlists") applies as written: find one among many,
play several as one; no tags, no playlist folders.

4. **The five playlists opened last, and All Playlists** (*server*, *TV*, *web client*). The
   side menu lists the recent five and an **All Playlists** item that opens in the content
   area beside the menu (no dialog: the menu stays), searchable, with chips to select as a
   playlist's own. Port `RecentPlaylists` (newest first, a deleted playlist drops out). Kept
   per device and profile with the filter, never mirrored: opening a playlist through
   `setFilter` records it, so no new call.
5. **Play several playlists as one** (*server*, *TV*, *web client*). Select in All Playlists,
   then Play or Shuffle: the list shows them as one mix, playlist by playlist, each video
   once, and the queue plays exactly what the list shows. It stays until another list is
   chosen. Port `CombinedPlaylists`: which videos and in what order, whether it plays as
   Music (`playsAsMusic`), and that a video from a Music playlist stays a song in a mixed
   mix (no unwatched dot, no place kept: `songIDs`). Server: a filter scope of several
   playlist IDs, so the list, the queue and Next all come from one rule.
6. **Save as Playlist** (*server*, *TV*, *web client*). In a mix's options, a copy of what it
   holds as a new playlist, named like any new one. One call (`saveAsPlaylist [name,
   videoIDs]` or the existing create and add calls, whichever keeps a mirror's records
   simplest). It works for this mix and for a YouTube mix already saved by `saveMix`.

## 3. Folders (0.11.0)

7. **Folder icons, shared by every app** (*server*, *TV*, *web client*; then *iPhone*). Today
   the iPhone keeps them inside its private `ios` settings (`folderIconNames`), so the TV
   can't see them ([SERVER.md](SERVER.md), "Profile settings"). Make them a top-level profile
   setting, `folderIcons` (folder name to icon name), that the server understands: renaming a
   folder moves its icon, removing it drops it, and a folder merged into one that exists keeps
   that one's (`ProfileSettings.moveFolderIcon`). The names are `FolderIcon`'s, saved and
   shared, never renamed; an unknown name shows as the plain folder and is kept as written.
   The TV draws its own icon for every name (its own line drawings, nothing resembling another
   brand), chosen on one New Folder and Edit Folder screen with the name. Once, the server
   copies an `ios.folderIconNames` it finds into `folderIcons`. *iPhone:* read and write the
   top-level key in server mode (`Core/ServerFormat`).
8. **A group's header shows the channel's picture or the folder's icon** (*TV*, *web
   client*). Selecting the header shows only that group (the channel or folder scope that
   exists today).

## 4. Chapters (0.12.0)

9. **Chapters from the description** (*server*, *TV*, *web client*). Port `VideoChapters`:
    the lines that start or end with a time, the first at 0:00, at least three, in order,
    each at least 10 seconds; anything else (a time in a sentence, a tracklist starting
    later) is no chapter list. Titles keep their brackets ("Installing (on Windows/Linux)").
    The server returns them with the video's description (the place `rules.rs` already reads
    chapter marks from). TV: the transcript shows each chapter as a heading with its time;
    the player shows the current chapter; a Chapters list jumps to one. A chapter is
    current from its start until the next one starts (the iPhone's reading line is a phone
    thing). Kid profiles see them too: nothing leads out.

## 5. Lyrics (0.13.0)

10. **Lyrics when the title doesn't name the song plainly** (*server*, *TV*). Two more ways,
    tried only when the title's searches find nothing (`Lyrics.swift`, its commit "Lyrics
    for songs whose video titles don't say the song plainly"):
    - LRCLIB by the song's name alone, keeping records whose artist appears in what the title
      gave as the artist (`records.isSong` in `core/lyrics.js` already allows that).
    - The song YouTube names in the watch page's "Music" card (only a card headed "Music",
      the page asked for in English). Reading the page is the server's job: a parser in
      `core/pages.rs` with fixture tests, and `lyricsRequest` (still the only judge of what
      may be asked) returns the card's song and artist as one more query.
    Raise `kept.rules` so earlier "not found" answers are asked again. CLAUDE.md's lyrics
    rule names the new source: it is still the song's title and artist, nothing else.
11. **An instrumental break is three dots that fill until the next line** (*TV*), in both
    placements (over the picture and beside it).

## 6. A library that stays small (0.14.0)

12. **Keep Videos** (*server*, *TV*, *web client*; then *iPhone*). The server keeps every video
    of every followed channel forever; the iPhone removes old untouched ones in iCloud mode
    and can't in server mode. Port `KeptVideos` and `KeepPeriod` (`docs/CLOUDKIT.md`, "What
    each device keeps", in the iOS repository). A video stays if any one holds: it is yours
    (played, Watch Later, in a playlist, stopped partway, open in a player or a queue), it is
    among its channel's 30 newest of its kind (Shorts counted apart, ties with the 30th kept),
    it is newer than the profile's Keep Videos (`keepVideos`: `threeMonths`, `oneYear`,
    `forever`; unset is one year, as on the iPhone), or it has no channel or no date. Also
    removed: a video of a channel nobody follows that is in no playlist and not yours (today
    it stays forever, with no call to remove it). Removal runs after a refresh and when the
    setting changes, writes the mirror's `deleted` rows so every iPhone's copy shrinks, and a
    refresh never brings one back as new (`rules::merge::backlog_cutoff` learns the keep
    cutoff). Settings on the TV: Keep Videos, per profile. Tests from `KeptVideosTests`, and
    one for a mirror reading the deletions. The release notes say a year is the default.
    *iPhone:* show Keep Videos in server mode, and stop refusing the cleanup there.
13. **Older videos on demand** (*server*, *TV*). Past what is kept, a channel's older videos
    shown live from its Videos page, a page at a time, never saved unless played or put in a
    list. Last, because it depends on YouTube's page format; with Forever it is never needed.

## 7. In every language (1.0.0)

14. **Translations** (*TV*, *web client*). The iPhone's six languages (German, Spanish,
    French, Italian, Portuguese, Japanese): a table per language for `t()`, chosen by the
    system's language, English when there is none. The iPhone's `Localizable.xcstrings` is
    the reference for phrases both apps share. A test fails a string missing from any table
    and an em dash in any. Starter channels' topics too (`StarterChannels.englishTopics`).

## Later, not ordered

Passkeys, a customizable button layout (the iPhone has one), the unlock log, an AppImage or
Flatpak, TrueNAS's app catalog.

## Not planned

- **Timing lyrics by ear** for videos without captions: the player is YouTube's embed in its
  own web view, and listening to its sound would mean reaching into that page. Revisit only
  if Electron offers a clean, public way to capture a web view's audio.
- Everything the iPhone has for being a phone: Picture in Picture, Control Center, AirPlay,
  background play, iCloud, Premium, the share extension, Guided Access, the Duo.
