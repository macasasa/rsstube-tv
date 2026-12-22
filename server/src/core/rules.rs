//! The rules of the library and the player, free of storage and screens so they can
//! be tested on their own. They match the iOS app's, so every RSSTube behaves alike.
//!
//! Anything random takes its randomness as a parameter (a function giving a number
//! from 0 up to, not including, 1), so a test can say what "random" is.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::FetchedVideo;
use super::text::folded;

pub const DAY: i64 = 24 * 60 * 60 * 1000;

/// A random number from 0 up to, not including, 1.
pub fn random() -> f64 { rand::random::<f64>() }

// ---- Folding a feed into the library

pub mod merge {
    use super::*;

    /// A new subscription would otherwise flood Unwatched with years of uploads. Only
    /// the week before following counts as new; older videos arrive watched.
    pub const INITIAL_BACKLOG: i64 = 7 * DAY;

    /// Videos published before this arrive watched. It holds on every refresh, not
    /// only the first: the feed lists 15 uploads and the Videos page 30, so a later
    /// refresh can find older videos the first one never saw.
    pub fn backlog_cutoff(followed_at: Option<i64>, is_first_sync: bool, now: i64) -> Option<i64> {
        followed_at.or(is_first_sync.then_some(now)).map(|start| start - INITIAL_BACKLOG)
    }

    #[derive(Debug, Default, PartialEq)]
    pub struct Plan {
        /// New videos, each with whether it arrives watched.
        pub inserts: Vec<(FetchedVideo, bool)>,
        pub updates: Vec<FetchedVideo>,
    }

    pub fn plan(feed: &[FetchedVideo], existing: &HashSet<String>, backlog_cutoff: Option<i64>) -> Plan {
        let mut seen = HashSet::new();
        let mut plan = Plan::default();
        for video in feed {
            if !seen.insert(video.video_id.as_str()) { continue; }
            if existing.contains(&video.video_id) { plan.updates.push(video.clone()); }
            else { plan.inserts.push((video.clone(), backlog_cutoff.is_some_and(|cutoff| video.published_at < cutoff))); }
        }
        plan
    }

    /// Watched once this close to the end: end screens and outros are commonly skipped. The
    /// last 30 seconds, but never more than the last quarter: in a clip or a Short 30 seconds
    /// are most of it, or all, and it was watched as it started. The iOS app has the same rule.
    pub fn is_finished(position: f64, duration: f64) -> bool {
        // Written this way round so "not a number" is never finished.
        if !(duration > 0.0) { return false; }
        position >= duration * 0.92 || duration - position < (duration / 4.0).min(30.0)
    }

    /// Where to start playback. Restarting near the very end is never useful.
    pub fn resume_position(position: f64, duration: f64) -> f64 {
        if !(position >= 10.0) || is_finished(position, duration) { return 0.0; }
        position.floor() - 3.0
    }
}

// ---- Playlists

/// Which videos a library keeps. One that keeps every video of every followed channel
/// grows forever, on the server and in every app that mirrors it. A video stays if any
/// one of these holds:
///
/// - **It's yours:** played (History), in Watch Later, in a playlist, or stopped
///   partway (a resume position). Kept forever. A video open in a player was played,
///   and a queue is a playlist or Watch Later, so both are covered.
/// - **It's among its channel's 30 newest of its kind,** Shorts counted apart from the
///   rest. A refresh can bring those back, and one removed would return as new. The
///   sources reach 15 (the feed) and 30 (the Videos page, no Shorts) back, so 30 of
///   each kind covers what any of them returns. Videos tied with the 30th newest all
///   count as among them.
/// - **It's newer than the profile's Keep Videos.** Forever removes nothing.
/// - **It has no date,** so its age is unknown: the safe side.
///
/// Everything else of a followed channel is removed, which also takes an untouched old
/// video out of All Videos. So is a video of no followed channel that is in nothing and
/// was never played, a day after it arrived: no list shows it.
pub mod keep {
    use std::collections::HashMap;

    use serde_json::Value;
    use time::{Date, OffsetDateTime};

    use super::DAY;

    /// How many of each channel's newest videos of each kind always stay.
    pub const NEWEST_PER_CHANNEL: usize = 30;
    /// A video of no followed channel and in nothing is left this long: one added
    /// by a link is played, or put in a list, a moment later.
    pub const FORGOTTEN_AFTER: i64 = DAY;

    /// How long a video nobody touched stays in a profile's library: its `keepVideos`
    /// setting, synced, so every app removes the same ones.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Period { ThreeMonths, OneYear, Forever }

    impl Period {
        /// A profile that never chose one.
        pub const STANDARD: Period = Period::OneYear;

        /// The setting as kept: one of the three names. A name a later version added
        /// keeps everything (a rule this version doesn't know removes nothing), and
        /// anything that isn't a name is none chosen.
        pub fn from_setting(value: Option<&Value>) -> Period {
            match value.and_then(Value::as_str) {
                Some("threeMonths") => Period::ThreeMonths,
                Some("oneYear") => Period::OneYear,
                Some(_) => Period::Forever,
                None => Period::STANDARD,
            }
        }

        /// Videos published before this may go; none keeps every one. Calendar months
        /// and years in UTC, the same wherever the server and the apps are.
        pub fn cutoff(self, now: i64) -> Option<i64> {
            let months_back = match self { Period::ThreeMonths => 3, Period::OneYear => 12, Period::Forever => return None };
            let moment = OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000).ok()?;
            let months = i64::from(moment.year()) * 12 + i64::from(u8::from(moment.month())) - 1 - months_back;
            let (year, month) = (i32::try_from(months.div_euclid(12)).ok()?, time::Month::try_from(u8::try_from(months.rem_euclid(12) + 1).ok()?).ok()?);
            // The 31st of a month that has no 31st is its last day.
            let day = moment.day().min(time::util::days_in_month(month, year));
            let then = moment.replace_date(Date::from_calendar_date(year, month, day).ok()?);
            i64::try_from(then.unix_timestamp_nanos() / 1_000_000).ok()
        }

        /// Whether choosing this instead of `other` removes videos, which is asked first.
        pub fn keeps_less_than(self, other: Period) -> bool {
            match (self.cutoff(0), other.cutoff(0)) { (Some(mine), Some(theirs)) => mine > theirs, (Some(_), None) => true, (None, _) => false }
        }
    }

    /// A video as the rule sees it.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Video<'a> {
        /// The followed channel it belongs to; none for a video of no followed channel.
        pub channel: Option<&'a str>,
        pub is_short: bool,
        pub published_at: Option<i64>,
        pub is_yours: bool,
    }

    /// Something the person did keeps it. A position that is no number counts as one.
    pub fn is_yours(was_played: bool, is_saved_for_later: bool, is_in_playlist: bool, position: f64) -> bool {
        was_played || is_saved_for_later || is_in_playlist || !(position <= 0.0)
    }

    /// The places in `videos` to remove, in order. `videos` is a profile's whole library.
    pub fn removable(videos: &[Video], period: Period, now: i64) -> Vec<usize> {
        let Some(cutoff) = period.cutoff(now) else { return Vec::new() };
        let mut dates: HashMap<(&str, bool), Vec<i64>> = HashMap::new();
        for video in videos {
            if let (Some(channel), Some(published)) = (video.channel, video.published_at) { dates.entry((channel, video.is_short)).or_default().push(published); }
        }
        // The 30th newest date of each kind that has more than 30: a video at or after
        // it has fewer than 30 newer than itself.
        let oldest_of_newest: HashMap<(&str, bool), i64> = dates.into_iter().filter(|(_, list)| list.len() > NEWEST_PER_CHANNEL).map(|(kind, mut list)| {
            list.sort_unstable_by(|a, b| b.cmp(a));
            (kind, list[NEWEST_PER_CHANNEL - 1])
        }).collect();
        (0..videos.len()).filter(|index| {
            let video = &videos[*index];
            let (Some(channel), Some(published)) = (video.channel, video.published_at) else { return false };
            !video.is_yours && published < cutoff && oldest_of_newest.get(&(channel, video.is_short)).is_some_and(|oldest| published < *oldest)
        }).collect()
    }

    /// A video of no followed channel that nothing shows: not yours, and here longer
    /// than a link's video needs to be played or listed. One with no arrival time is old.
    pub fn is_forgotten(has_channel: bool, is_yours: bool, first_seen_at: Option<i64>, now: i64) -> bool {
        !has_channel && !is_yours && first_seen_at.is_none_or(|seen| now - seen > FORGOTTEN_AFTER)
    }

    /// Videos a refresh finds that were published before this arrive watched: a new
    /// channel's backlog, and what the profile no longer keeps. A source can reach
    /// further back than the 30 newest of a kind, and a video the cleanup may have
    /// removed must never come back as new.
    pub fn watched_cutoff(backlog: Option<i64>, kept_since: Option<i64>) -> Option<i64> {
        match (backlog, kept_since) { (Some(backlog), Some(kept)) => Some(backlog.max(kept)), (one, other) => one.or(other) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistKind { Videos, Music }

impl PlaylistKind {
    pub fn as_str(self) -> &'static str { if self == PlaylistKind::Music { "music" } else { "videos" } }
    /// Anything that isn't "music" is videos, as the other apps read it.
    pub fn from_text(text: &str) -> Self { if text == "music" { PlaylistKind::Music } else { PlaylistKind::Videos } }
}

pub mod playlists {
    use super::*;

    pub const MAXIMUM_VIDEOS: usize = 500;
    pub const STEP: f64 = 1024.0;
    pub const MINIMUM_GAP: f64 = 1e-6;

    /// Order is a sort key with gaps, so adding or moving one video writes one row.
    pub fn key_after(last: Option<f64>) -> f64 { last.unwrap_or(0.0) + STEP }

    /// The key for a place between two neighbours; `None` when they are too close
    /// to fit one, and the list has to be renumbered.
    pub fn key_between(above: Option<f64>, below: Option<f64>) -> Option<f64> {
        match (above, below) {
            (None, None) => Some(STEP),
            (Some(above), None) => Some(above + STEP),
            (None, Some(below)) => Some(below - STEP),
            (Some(above), Some(below)) => (below - above > MINIMUM_GAP).then(|| above + (below - above) / 2.0),
        }
    }

    /// A followed playlist is add-only: videos new on YouTube are appended, and one
    /// the person removed (it's in `seen`) doesn't come back.
    pub fn additions(youtube_order: &[String], seen: &HashSet<String>, in_playlist: &HashSet<String>) -> Vec<String> {
        let mut taken: HashSet<&str> = seen.iter().chain(in_playlist).map(String::as_str).collect();
        youtube_order.iter().filter(|id| taken.insert(id.as_str())).cloned().collect()
    }

    /// Whether a refresh has to read past the first page. When the count YouTube
    /// states is the one the last full read saw and the first page holds nothing
    /// new, one request was enough.
    pub fn needs_more_pages(first_page: &[String], has_continuation: bool, stated_total: Option<u64>, last_full_read_total: Option<u64>, seen: &HashSet<String>) -> bool {
        if !has_continuation { return false; }
        if first_page.iter().any(|id| !seen.contains(id)) { return true; }
        match (stated_total, last_full_read_total) {
            (Some(stated), Some(last)) => stated != last,
            _ => true,
        }
    }

    /// Only a sure sign makes a list from YouTube music: an album, an artist's mix,
    /// a YouTube Music list or link. Guessing from lengths would turn a list of
    /// short lessons into music and quietly lose their progress.
    pub fn guess_kind(list_id: &str, from_youtube_music: bool) -> PlaylistKind {
        let sure = list_id.starts_with("OLAK5uy_") || list_id.starts_with("RDCLAK5uy_") || (list_id.starts_with("RDEM") && list_id.len() > 13);
        if sure || from_youtube_music { PlaylistKind::Music } else { PlaylistKind::Videos }
    }
}

/// The playlists opened last: what the side menu lists when there are more playlists
/// than it has room for. The rest are one step further, in All Playlists. Kept per
/// profile on the device, never mirrored: each device is used for different things.
pub mod recent {
    /// How many playlists the menu lists before All Playlists takes the rest.
    pub const LIMIT: usize = 5;

    /// Newest first, each once, at most `LIMIT`: what is kept, whatever was saved
    /// (another version's list, a hostile one). A deleted playlist's ID stays until
    /// it is pushed out: `shown` skips what no longer exists, so nothing cleans up.
    pub fn kept(ids: &[String]) -> Vec<String> {
        let mut kept: Vec<String> = Vec::new();
        for id in ids {
            if kept.len() == LIMIT { break; }
            if !kept.contains(id) { kept.push(id.clone()); }
        }
        kept
    }

    /// `id` became what the list shows.
    pub fn opened(ids: &[String], id: &str) -> Vec<String> {
        let mut next = vec![id.to_string()];
        next.extend(ids.iter().cloned());
        kept(&next)
    }

    /// Which of `all`, the profile's playlists in the order they're listed, the menu
    /// shows: every one while they fit, otherwise the ones opened last, topped up with
    /// the first of the others (a new device, a new profile). In `all`'s order, not by
    /// recency: a row keeps its place in the menu from one visit to the next.
    pub fn shown(ids: &[String], all: &[String]) -> Vec<String> {
        if all.len() <= LIMIT { return all.to_vec(); }
        let mut picked: Vec<&String> = kept(ids).iter().filter_map(|id| all.iter().find(|other| *other == id)).collect();
        for id in all {
            if picked.len() >= LIMIT { break; }
            if !picked.contains(&id) { picked.push(id); }
        }
        all.iter().filter(|id| picked.contains(id)).cloned().collect()
    }

    /// Whether the menu ends in All Playlists: from two playlists up. With more than
    /// fit it is where the rest are, and from two it is where several are picked to
    /// play as one. One playlist has nothing to find or combine.
    pub fn offers_all(count: usize) -> bool { count > 1 }
}

/// Several playlists played as one, a mix: "all of one band", "rock, metal and techno
/// for a workout", with nothing to organise first.
pub mod combined {
    use std::collections::HashSet;

    use super::PlaylistKind;

    /// The videos of `playlists`, each given in its own order: playlist by playlist,
    /// each video once, where it comes first. A song on two albums plays once.
    pub fn video_ids(playlists: &[Vec<String>]) -> Vec<String> {
        let mut seen = HashSet::new();
        playlists.iter().flatten().filter(|id| seen.insert(id.as_str())).cloned().collect()
    }

    /// Whether all of it plays as music (from the start, nothing marked watched):
    /// only when every playlist picked is Music. With a video playlist among them,
    /// each video goes by the playlist it came from (`song_ids`).
    pub fn plays_as_music(kinds: &[PlaylistKind]) -> bool {
        !kinds.is_empty() && kinds.iter().all(|kind| *kind == PlaylistKind::Music)
    }

    /// What a mix saved as a playlist plays as, when its playlists agree. None for a
    /// mix of both kinds (or of nothing): a playlist is one or the other, so the
    /// person is asked.
    pub fn shared_kind(kinds: &[PlaylistKind]) -> Option<PlaylistKind> {
        let first = *kinds.first()?;
        kinds.iter().all(|kind| *kind == first).then_some(first)
    }

    /// The songs of a mix: the videos of its Music playlists. They start at 0:00, are
    /// never watched or unwatched and keep no place, as in their own playlist, while
    /// the videos beside them keep theirs. A video that is also in a video playlist
    /// picked is a video: losing a place in a long video costs more than a song
    /// starting where it stopped.
    pub fn song_ids(playlists: &[(PlaylistKind, Vec<String>)]) -> HashSet<String> {
        let videos: HashSet<&String> = playlists.iter().filter(|(kind, _)| *kind != PlaylistKind::Music).flat_map(|(_, ids)| ids).collect();
        playlists.iter().filter(|(kind, _)| *kind == PlaylistKind::Music).flat_map(|(_, ids)| ids).filter(|id| !videos.contains(id)).cloned().collect()
    }
}

/// What a search looks for. A video is found when every word appears in it, in any
/// order and anywhere (its title, its channel's name), as on the iPhone: "radio night"
/// finds "Night Radio", "godot ios" finds "One year of shipping Godot on iOS".
pub mod search {
    use super::folded;

    /// Past this many words the rest are left out, which only widens what is found: a
    /// pasted paragraph stays a handful of comparisons per video.
    pub const LIMIT: usize = 12;

    /// `text`'s words, split at spaces and line breaks, each once, at most `LIMIT`,
    /// folded for comparing (case and accents ignored). None for text that is only
    /// spaces: no search at all.
    pub fn words(text: &str) -> Vec<String> {
        let mut words: Vec<String> = Vec::new();
        for word in text.split_whitespace().map(folded) {
            if !word.is_empty() && !words.contains(&word) { words.push(word); }
        }
        words.truncate(LIMIT);
        words
    }

    /// Whether every word is in the title or in the name of who made it.
    pub fn finds(words: &[String], title: &str, by: &str) -> bool {
        let (title, by) = (folded(title), folded(by));
        words.iter().all(|word| title.contains(word.as_str()) || by.contains(word.as_str()))
    }
}

/// Whether the playing video's row can be seen where the list is.
///
/// After a Next or Previous the list brings the playing row to its middle, wherever
/// it was. Coming back to a list (the player closes) it moves only when the row
/// isn't in clear view already: a list left a moment ago shouldn't shift under the
/// person. This is that test; the scroll itself is the screen's.
pub mod reveal {
    /// The list's geometry along its scrolling axis, in the scrolling area's own
    /// coordinates: how far it is scrolled, how much of it shows, and what covers
    /// its top and its bottom (a bar over the list, the button hints).
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct List {
        pub offset: f64,
        pub height: f64,
        pub covered_top: f64,
        pub covered_bottom: f64,
    }

    /// Whether the whole row shows, clear of what covers the list's ends.
    pub fn is_in_clear_view(row_top: f64, row_bottom: f64, list: &List) -> bool {
        let top = list.offset + list.covered_top;
        let bottom = list.offset + list.height - list.covered_bottom;
        // Written so that a number that isn't one (a screen not laid out yet) is "no".
        if !(bottom - top > 0.0) || !(row_bottom > row_top) { return false; }
        row_top >= top - 0.5 && row_bottom <= bottom + 0.5
    }
}

/// A grouped list's groups: how many videos each shows, and which are folded away.
pub mod groups {
    use std::collections::BTreeSet;

    use serde::{Deserialize, Serialize};

    /// Videos per Group, as saved: how many of a group's videos the list shows before
    /// its Show More row, so a channel with 800 videos is a few rows rather than 800.
    pub const PER_GROUP: [&str; 4] = ["5", "10", "25", "all"];

    /// How many a group shows at first, and how many each Show More adds; none for All.
    pub fn limit(per_group: &str) -> Option<usize> {
        match per_group { "5" => Some(5), "10" => Some(10), "25" => Some(25), _ => None }
    }

    /// What a list starts with, as on the iPhone: All Videos and History at 10 (both
    /// only grow); Unwatched at All, since hiding new videos defeats it, and Watch
    /// Later at All, a queue filled one video at a time.
    pub fn default_per_group(show: &str) -> &'static str {
        match show { "all" | "history" => "10", _ => "all" }
    }

    /// How many of a group's `count` videos show after `taps` of Show More: the limit,
    /// and the limit again for each tap, rounded up to a full row of a grid's `columns`
    /// (10 in three columns is 12, so no row ends half empty), never more than the
    /// group holds. Every video with no limit.
    pub fn shown(count: usize, limit: Option<usize>, taps: u64, columns: usize) -> usize {
        let Some(limit) = limit.filter(|limit| *limit > 0) else { return count };
        let columns = columns.max(1);
        // Saturating: a huge number of taps (or a hostile one) never wraps around.
        let wanted = usize::try_from(taps).unwrap_or(usize::MAX).saturating_add(1).saturating_mul(limit);
        let rows = wanted / columns + usize::from(wanted % columns != 0);
        count.min(rows.saturating_mul(columns))
    }

    /// Which groups of one list are folded away, by group (a channel's ID, a folder's
    /// name). Kept as every group open or every group folded, plus the groups turned
    /// the other way since. A plain set of folded groups couldn't say what Collapse
    /// All means for a channel followed afterwards: here it arrives folded too.
    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    pub struct Folds {
        /// Collapse All was the last word for every group, rather than Expand All.
        #[serde(default, rename = "foldedByDefault")]
        pub folded_by_default: bool,
        /// The groups the person turned the other way afterwards, one at a time.
        #[serde(default)]
        pub exceptions: BTreeSet<String>,
    }

    impl Folds {
        pub fn is_folded(&self, group: &str) -> bool { self.folded_by_default != self.exceptions.contains(group) }

        pub fn toggle(&mut self, group: &str) {
            if !self.exceptions.remove(group) { self.exceptions.insert(group.to_string()); }
        }

        /// Every group folded (or open), those that arrive later too.
        pub fn set_all(&mut self, folded: bool) {
            self.folded_by_default = folded;
            self.exceptions.clear();
        }
    }
}

/// Names are unique ignoring case and accents, for playlists, folders and profiles.
pub mod names {
    use super::folded;

    pub fn fold(text: &str) -> String { folded(text).trim().to_string() }

    /// The name among `among` that is this one to a person, if any.
    pub fn existing<'a>(name: &str, among: &'a [String]) -> Option<&'a str> {
        let wanted = fold(name);
        among.iter().find(|other| fold(other) == wanted).map(String::as_str)
    }

    /// The name itself, or with the first number that makes it new ("Music 3").
    pub fn unique(name: &str, among: &[String]) -> String {
        if existing(name, among).is_none() { return name.to_string(); }
        let mut number = 2;
        while existing(&format!("{name} {number}"), among).is_some() { number += 1; }
        format!("{name} {number}")
    }
}

// ---- The queue

pub fn shuffled<T: Clone>(items: &[T], random: &mut dyn FnMut() -> f64) -> Vec<T> {
    let mut result = items.to_vec();
    for i in (1..result.len()).rev() {
        let j = (random() * (i as f64 + 1.0)).floor() as usize;
        result.swap(i, j.min(i));
    }
    result
}

pub mod queue {
    use super::shuffled;

    /// As listed, the queue is the list itself. Shuffled, the opened video plays
    /// first (the person picked it) and the rest follow at random. The video after
    /// it is never the one listed after it while another could be: otherwise, in a
    /// short playlist, Shuffle often looked like it did nothing.
    pub fn order<T: Clone>(items: &[T], opened: Option<usize>, shuffles: bool, random: &mut dyn FnMut() -> f64) -> Vec<T> {
        let Some(opened) = opened.filter(|opened| shuffles && *opened < items.len()) else { return items.to_vec() };
        let others: Vec<usize> = (0..items.len()).filter(|index| *index != opened).collect();
        let mut rest = shuffled(&others, random);
        if rest.len() > 1 && rest[0] == opened + 1 {
            let other = 1 + (random() * (rest.len() as f64 - 1.0)).floor() as usize;
            let last = rest.len() - 1;
            rest.swap(0, other.min(last));
        }
        std::iter::once(opened).chain(rest).map(|index| items[index].clone()).collect()
    }

    /// The place `offset` steps away, or `None` past an end. Repeat wraps, but only
    /// in a queue of two or more: one video "next" to itself would restart with no
    /// way out.
    pub fn step(index: usize, offset: i64, count: usize, repeats: bool) -> Option<usize> {
        let (next, count) = (index as i64 + offset, count as i64);
        if next >= 0 && next < count { return Some(next as usize); }
        if !repeats || count <= 1 { return None; }
        Some(next.rem_euclid(count) as usize)
    }

    pub fn next_repeat_mode(mode: &str) -> &'static str {
        match mode { "all" => "one", "one" => "off", _ => "all" }
    }

    /// Previous works like a music app: a few seconds in it starts the video over,
    /// right at the start it goes to the one before.
    pub const RESTART_AFTER: f64 = 3.0;
    pub fn previous_action(seconds: f64, has_previous: bool) -> &'static str {
        if has_previous && seconds <= RESTART_AFTER { "previous" } else { "restart" }
    }
}

/// Quick presses of a skip button grow the step, so a long jump takes a few presses.
#[derive(Debug, Default)]
pub struct SkipAcceleration { forward: Option<bool>, taps: usize, total: i64, last: Option<i64> }

impl SkipAcceleration {
    const STEPS: [i64; 6] = [10, 10, 15, 30, 45, 60];
    const WINDOW: i64 = 1000;

    /// (the seconds this press skips, the sum since the presses began).
    pub fn tap(&mut self, forward: bool, now: i64) -> (i64, i64) {
        let continues = self.forward == Some(forward) && self.last.is_some_and(|last| now - last < Self::WINDOW);
        if !continues { self.forward = Some(forward); self.taps = 0; self.total = 0; }
        let step = Self::STEPS[self.taps.min(Self::STEPS.len() - 1)];
        let seconds = if forward { step } else { -step };
        self.taps += 1;
        self.last = Some(now);
        self.total += seconds;
        (seconds, self.total)
    }
}

pub mod sleep_timer {
    /// As Apple Podcasts offers them, in minutes; besides these, End of Video.
    pub const MINUTES: [u32; 6] = [5, 10, 15, 30, 45, 60];
    pub fn minutes_left(deadline: i64, now: i64) -> i64 { (((deadline - now) as f64) / 60000.0).ceil().max(1.0) as i64 }
}

// ---- Description and transcript

#[derive(Debug, Clone, PartialEq)]
pub struct Timestamp {
    /// Where it is in the text and how long, counted the way JavaScript counts
    /// (UTF-16 units), because the interface cuts the text there.
    pub index: usize,
    pub length: usize,
    pub seconds: u32,
}

/// Chapter timestamps like `08:08` or `1:02:03`.
pub fn timestamps(text: &str) -> Vec<Timestamp> {
    let characters: Vec<char> = text.chars().collect();
    // The UTF-16 position of every character, and of the end.
    let mut positions = Vec::with_capacity(characters.len() + 1);
    let mut position = 0;
    for character in &characters { positions.push(position); position += character.len_utf16(); }
    positions.push(position);

    let part_of_time = |at: usize| characters.get(at).is_some_and(|character| character.is_ascii_digit() || *character == ':');
    // One or two digits at `at`, longest first: (value, where it ends).
    let digits = |at: usize, minimum: usize| -> Vec<(u32, usize)> {
        (minimum..=2).rev().filter_map(|length| {
            let run = characters.get(at..at + length)?;
            run.iter().all(char::is_ascii_digit).then(|| (run.iter().collect::<String>().parse().unwrap(), at + length))
        }).collect()
    };
    let colon = |at: usize| characters.get(at) == Some(&':');
    // h:mm:ss or m:ss starting exactly at `at`, with nothing time-like after it.
    let read = |at: usize| -> Option<(u32, u32, u32, usize)> {
        for (first, after_first) in digits(at, 1) {
            if !colon(after_first) { continue; }
            // With hours first, as the longer reading.
            for (second, after_second) in digits(after_first + 1, 1) {
                if !colon(after_second) { continue; }
                if let Some(&(seconds, end)) = digits(after_second + 1, 2).first() {
                    if !part_of_time(end) { return Some((first, second, seconds, end)); }
                }
            }
            if let Some(&(seconds, end)) = digits(after_first + 1, 2).first() {
                if !part_of_time(end) { return Some((0, first, seconds, end)); }
            }
        }
        None
    };

    let mut result = Vec::new();
    let mut at = 0;
    while at < characters.len() {
        if (at > 0 && part_of_time(at - 1)) || !characters[at].is_ascii_digit() { at += 1; continue; }
        let Some((hours, minutes, seconds, end)) = read(at) else { at += 1; continue };
        // Minutes over 59 only make sense without an hour part (75:10 in a long stream).
        if seconds < 60 && !(hours > 0 && minutes >= 60) {
            result.push(Timestamp { index: positions[at], length: positions[end] - positions[at], seconds: hours * 3600 + minutes * 60 + seconds });
        }
        at = end;
    }
    result
}

/// A video's chapters, read from its description the way YouTube reads them: a list
/// of lines that each start (or end) with a time, the first at 0:00, at least three,
/// in order, each at least 10 seconds long. Anything else isn't a chapter list (a time
/// mentioned in a sentence, a tracklist that starts later) and gives none.
pub mod chapters {
    use super::timestamps;

    /// One part of a video, as its uploader listed it in the description.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Chapter {
        pub title: String,
        /// Seconds into the video.
        pub start: f64,
    }

    /// YouTube's own rules for a description's chapters.
    pub const MINIMUM_COUNT: usize = 3;
    pub const SHORTEST: f64 = 10.0;

    /// The chapters `description` lists, or none. `duration` is the video's length in
    /// seconds, 0 when it isn't known: then a time past the end can't be told apart.
    pub fn parse(description: &str, duration: f64) -> Vec<Chapter> {
        let known = if duration.is_finite() && duration > 0.0 { duration } else { 0.0 };
        let mut found: Vec<Chapter> = Vec::new();
        for line in description.lines() {
            let Some(chapter) = chapter(line) else { continue };
            let Some(last) = found.last() else {
                // The list starts at the line for 0:00; times before it are something else.
                if chapter.start == 0.0 { found.push(chapter); }
                continue;
            };
            // Out of order: the list ended, and a second one (a tracklist of a part) began.
            if chapter.start <= last.start { break; }
            // Past the end of the video: a time from some other context.
            if known > 0.0 && chapter.start >= known { break; }
            found.push(chapter);
        }
        if found.len() < MINIMUM_COUNT { return Vec::new(); }
        // A chapter too short to be one means the list isn't one, as on YouTube.
        let too_short = (0..found.len()).any(|index| end(&found, index, known).is_some_and(|end| end - found[index].start < SHORTEST));
        if too_short { Vec::new() } else { found }
    }

    /// Where chapter `index` ends: where the next starts, or the video's end. None for
    /// the last one while the length isn't known.
    pub fn end(chapters: &[Chapter], index: usize, duration: f64) -> Option<f64> {
        let chapter = chapters.get(index)?;
        match chapters.get(index + 1) {
            Some(next) => Some(next.start),
            None => (duration > chapter.start).then_some(duration),
        }
    }

    /// What sits between a time and its title: "0:00 - Intro", "Intro | 0:00", "0:00: Intro".
    fn joins(character: char) -> bool { "-–—:|•·".contains(character) || character.is_whitespace() }

    /// "1." or "12)" before a time: a numbered list.
    fn is_list_number(text: &str) -> bool {
        let digits = text.trim_matches(|character| character == '.' || character == ')');
        !digits.is_empty() && digits.chars().count() <= 3 && digits.chars().all(char::is_numeric)
    }

    /// A line that is a chapter: a time at its start or its end, and a title beside it.
    /// "0:00 Intro", "00:00 - Intro", "(1:02:03) Outro", "Intro - 0:00", "1. Intro 0:00".
    fn chapter(line: &str) -> Option<Chapter> {
        let text = line.trim();
        let marks = timestamps(text);
        let first = marks.first()?;
        // The marks count as JavaScript does, so the line is cut the same way.
        let units: Vec<u16> = text.encode_utf16().collect();
        let piece = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
        let (before, after) = (piece(0, first.index), piece(first.index + first.length, units.len()));
        let (mut before, mut after) = (before.trim_end(), after.trim_start());
        // "(24:15)" or "[1:02:03]": brackets around the time are the time's. Any others
        // are the title's own: "Installing (on Windows/Linux)" keeps its last bracket.
        if matches!((before.chars().last(), after.chars().next()), (Some('('), Some(')')) | (Some('['), Some(']'))) {
            before = &before[..before.len() - 1];
            after = &after[1..];
        }
        // Only what joins the time to the title goes, on the time's side.
        let (before, after) = (before.trim_end_matches(joins), after.trim_start_matches(joins));
        let title = if before.is_empty() || is_list_number(before) {
            // "0:00 - 1:30 Intro": a range, whose end is part of the time, not the title.
            let second = marks.get(1).map(|second| piece(second.index, second.index + second.length));
            match second.and_then(|second| after.strip_prefix(second.as_str())) {
                Some(rest) => rest.trim_start_matches(joins).trim(),
                None => after.trim(),
            }
        } else if after.is_empty() {
            before.trim()
        } else {
            // A time in the middle of a sentence isn't a chapter.
            return None;
        };
        if !title.chars().any(char::is_alphanumeric) { return None; }
        Some(Chapter { title: title.to_string(), start: f64::from(first.seconds) })
    }
}

fn is_note(character: char) -> bool { "♪♫♬♩".contains(character) }
// What JavaScript's \s matches beyond Unicode white space.
fn is_space(character: char) -> bool { character.is_whitespace() || character == '\u{FEFF}' }

/// One line of plain text: captions break lines for the video's width, and lyrics
/// come wrapped in music notes.
pub fn clean_caption(raw: &str) -> String {
    // Zero-width spaces are invisible and would keep "equal" lines apart.
    let text = raw.replace('\u{200B}', "").split(is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    let stripped = text.trim_matches(|character| is_note(character) || is_space(character));
    let says_nothing = stripped.chars().all(|character| "[]()".contains(character) || is_note(character) || is_space(character));
    if says_nothing { return if text.is_empty() { String::new() } else { "♪".to_string() }; }
    stripped.to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line { pub start: f64, pub end: f64, pub text: String }

#[derive(Debug, Clone, PartialEq)]
pub struct Track { pub language_code: String, pub is_generated: bool }

pub mod transcript {
    use super::*;

    pub const LINGER_AFTER_LINE: f64 = 4.0;
    /// A silence shorter than this between two lines is a breath, not a break.
    pub const SHORTEST_BREAK: f64 = 5.0;
    /// What captions say where there is music and no words (`clean_caption`).
    const MUSIC_ONLY: &str = "♪";

    /// A song's timed lines with a row for every instrumental break, in the place and
    /// at the time it happens: the intro before the first line, and every silence of
    /// `SHORTEST_BREAK` or more left once the line before stopped being the current
    /// one. A break runs until the next line starts, so its row is the current one all
    /// the way through and can count down to that line. Each row comes with whether it
    /// is a break; a break has no text.
    ///
    /// Only what the lyrics say is used: a break exists where a line has an end well
    /// before the next begins (an LRC time with no words, a caption's length). Lyrics
    /// that only give each line a start have none, apart from the intro.
    ///
    /// A caption that is only music notes says the same in its own way, so it becomes
    /// the break, however short, instead of a line reading "♪".
    pub fn with_breaks(lines: &[Line]) -> Vec<(Line, bool)> {
        let mut rows: Vec<(Line, bool)> = Vec::new();
        // When the line before stops being the current one; 0 before the first.
        let mut quiet = 0.0_f64;
        // Where music-only captions since the last words began, and ended.
        let mut notes: Option<(f64, f64)> = None;
        let pause = |quiet: f64, notes: Option<(f64, f64)>, end: f64| -> Option<(Line, bool)> {
            let start = notes.map_or(quiet, |(start, _)| quiet.min(start));
            (end > start && (notes.is_some() || end - start >= SHORTEST_BREAK)).then(|| (Line { start, end, text: String::new() }, true))
        };
        for line in lines {
            if line.text == MUSIC_ONLY {
                notes = Some(notes.map_or((line.start, line.end), |(start, end)| (start, end.max(line.end))));
                continue;
            }
            rows.extend(pause(quiet, notes, line.start));
            rows.push((line.clone(), false));
            quiet = line.end + LINGER_AFTER_LINE;
            notes = None;
        }
        // After the last words nothing says how long the music goes on, unless a caption does.
        if let Some((_, end)) = notes { rows.extend(pause(quiet, notes, end)); }
        rows
    }

    /// YouTube's json3 captions, one line per caption event; `None` when there are none.
    pub fn parse(json: &Value) -> Option<Vec<Line>> {
        let events = json.get("events")?.as_array()?;
        let mut lines: Vec<Line> = Vec::new();
        for event in events {
            let (Some(segments), Some(start_ms)) = (event.get("segs").and_then(Value::as_array), event.get("tStartMs").and_then(Value::as_f64)) else { continue };
            let text = clean_caption(&segments.iter().map(|segment| segment.get("utf8").and_then(Value::as_str).unwrap_or("")).collect::<String>());
            // Auto-generated captions put a line break in an event of its own.
            if text.is_empty() { continue; }
            let start = start_ms / 1000.0;
            let end = start + event.get("dDurationMs").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
            // The same words twice in a row: a caption held on screen, one line here.
            if let Some(last) = lines.last_mut() {
                if last.text == text && start <= last.end + 0.5 { last.end = last.end.max(end); continue; }
            }
            lines.push(Line { start, end, text });
        }
        if lines.is_empty() { return None; }
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        // Generated lines stay up while the next is spoken; here a line ends where
        // the next begins.
        for index in 0..lines.len() {
            let next = lines.get(index + 1).map(|next| next.start);
            if let Some(next) = next { lines[index].end = lines[index].end.min(next); }
            if lines[index].end <= lines[index].start { lines[index].end = next.unwrap_or(lines[index].start + 2.0).max(lines[index].start); }
        }
        Some(lines)
    }

    /// The last line that started, for a few seconds after it ended: an
    /// instrumental break has none.
    pub fn current_index(lines: &[Line], time: f64) -> Option<usize> {
        let found = lines.partition_point(|line| line.start <= time).checked_sub(1)?;
        (time <= lines[found].end + LINGER_AFTER_LINE).then_some(found)
    }

    /// Which caption track to show: the language picked last when the video has it,
    /// otherwise the language spoken (the one YouTube generated captions for); a
    /// written track beats a generated one. The answer is the track's place in `tracks`.
    pub fn best_track(tracks: &[Track], preferred_language: Option<&str>) -> Option<usize> {
        if tracks.is_empty() { return None; }
        let written = |language: Option<&str>| -> Option<usize> {
            let mut fitting = tracks.iter().enumerate().filter(|(_, track)| language.is_none_or(|language| track.language_code == language));
            let first = fitting.clone().next()?.0;
            Some(fitting.find(|(_, track)| !track.is_generated).map_or(first, |(index, _)| index))
        };
        if let Some(found) = preferred_language.filter(|language| !language.is_empty()).and_then(|language| written(Some(language))) { return Some(found); }
        match tracks.iter().find(|track| track.is_generated) {
            Some(generated) => written(Some(&generated.language_code)),
            None => written(None),
        }
    }
}

// ---- Kid mode

pub mod kid {
    use super::*;

    /// What a kid can pick in the list's options, by section.
    pub type ListOptions = BTreeMap<String, Vec<String>>;

    /// At least one per section stays on.
    pub fn default_list_options() -> ListOptions {
        [("show", vec!["unwatched", "all"]), ("grouping", vec!["channel"]), ("layout", vec!["shelves", "grid"]), ("sort", vec!["newest"])]
            .into_iter().map(|(section, values)| (section.to_string(), values.into_iter().map(str::to_string).collect())).collect()
    }

    /// The new options, or `None` when it would switch off a section's last one.
    pub fn set_list_option(options: &ListOptions, section: &str, value: &str, is_on: bool) -> Option<ListOptions> {
        let values = options.get(section).cloned().unwrap_or_default();
        let has = values.iter().any(|other| other == value);
        if is_on == has { return Some(options.clone()); }
        if !is_on && values.len() <= 1 { return None; }
        let mut changed = options.clone();
        let entry = changed.entry(section.to_string()).or_default();
        if is_on { entry.push(value.to_string()); } else { entry.retain(|other| other != value); }
        Some(changed)
    }

    /// A saved choice that was switched off falls back to the first one allowed.
    pub fn resolve(options: &ListOptions, section: &str, value: &str, order: &[&str]) -> String {
        let allowed = |candidate: &str| options.get(section).is_some_and(|values| values.iter().any(|other| other == candidate));
        if allowed(value) { return value.to_string(); }
        order.iter().find(|candidate| allowed(candidate)).unwrap_or(&value).to_string()
    }

    /// A product of two numbers from 2 to 9: a wall for a young child, easy for a
    /// parent. (a, b, their product)
    pub fn math_question(random: &mut dyn FnMut() -> f64) -> (u32, u32, u32) {
        let mut number = || 2 + ((random() * 8.0).floor() as u32).min(7);
        let (a, b) = (number(), number());
        (a, b, a * b)
    }

    pub fn is_valid_pin(pin: &str) -> bool { (4..=6).contains(&pin.len()) && pin.bytes().all(|byte| byte.is_ascii_digit()) }

    /// The PIN is kept only as a salted hash: never readable from the library.
    #[derive(Debug, Clone, PartialEq)]
    pub struct StoredPIN { pub salt: String, pub hash: String }

    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

    pub fn hash_pin(pin: &str, salt: Option<&str>) -> StoredPIN {
        let salt = salt.map(str::to_string).unwrap_or_else(|| hex(&rand::random::<[u8; 16]>()));
        // The same recipe as the JavaScript app, so a library moved over keeps its PIN.
        let hash = hex(&Sha256::digest(format!("{salt}:{pin}").as_bytes()));
        StoredPIN { salt, hash }
    }

    pub fn matches_pin(pin: &str, stored: Option<&StoredPIN>) -> bool {
        stored.is_some_and(|stored| !stored.hash.is_empty() && hash_pin(pin, Some(&stored.salt)).hash == stored.hash)
    }

    /// An unlocked kid profile locks again after this long without any input.
    pub const IDLE_LIMIT: i64 = 2 * 60 * 1000;
}

/// A profile's picture: a small square image the iOS app makes (256 points, JPEG),
/// kept in the library as base64 so it travels with the profile to every device.
pub mod photo {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use sha2::{Digest, Sha256};

    /// Far more than the iOS app's 256-pixel JPEG needs, and small enough that a
    /// profile row stays a small row.
    pub const LIMIT: usize = 64 * 1024;

    /// The photo as it is kept (base64, padded), or why not: `tooBig` over the limit,
    /// `invalid` for anything that isn't base64 of a JPEG or PNG.
    pub fn check(text: &str) -> Result<String, &'static str> {
        // Checked before decoding, so a huge text is never decoded.
        if text.len() > LIMIT.div_ceil(3) * 4 + 1024 { return Err("tooBig"); }
        // Line breaks are what some encoders add every 76 characters: never part of the data.
        let compact: String = text.chars().filter(|character| !character.is_ascii_whitespace()).collect();
        let bytes = STANDARD.decode(&compact).map_err(|_| "invalid")?;
        if bytes.len() > LIMIT { return Err("tooBig"); }
        let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
        let is_png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        if !is_jpeg && !is_png { return Err("invalid"); }
        Ok(STANDARD.encode(&bytes))
    }

    /// What the picture is, as a data address an image can show.
    pub fn kind(text: &str) -> &'static str { if text.starts_with("iVBOR") { "image/png" } else { "image/jpeg" } }

    /// A short name for this exact picture: a screen fetches the picture again only
    /// when it changes, so the profiles in every state answer stay small.
    pub fn version(text: &str) -> String {
        Sha256::digest(text.as_bytes()).iter().take(6).map(|byte| format!("{byte:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str, published_at: i64) -> FetchedVideo {
        FetchedVideo { video_id: id.into(), channel_id: String::new(), title: String::new(), published_at, updated_at: None, details: String::new(),
            view_count: None, is_short: false, is_approximate: false, duration: None, is_members_only: None }
    }
    fn set(ids: &[&str]) -> HashSet<String> { ids.iter().map(|id| id.to_string()).collect() }
    fn list(ids: &[&str]) -> Vec<String> { ids.iter().map(|id| id.to_string()).collect() }

    // Which videos a library keeps: what's yours, each channel's 30 newest of each
    // kind, the period, Forever, and what a refresh may find again.
    const KEEP_NOW: i64 = 1_797_066_000_000; // 12 December 2026, 09:00 UTC

    fn days_ago(days: f64) -> i64 { KEEP_NOW - (days * DAY as f64) as i64 }
    /// One channel's uploads, one every `every` days back from `from` days ago, newest first.
    fn uploads(count: usize, channel: &'static str, every: f64, from: f64, short: bool) -> Vec<keep::Video<'static>> {
        (0..count).map(|index| keep::Video { channel: Some(channel), is_short: short, published_at: Some(days_ago(from + index as f64 * every)), is_yours: false }).collect()
    }
    fn removed(videos: &[keep::Video], period: keep::Period) -> Vec<usize> { keep::removable(videos, period, KEEP_NOW) }
    fn range(from: usize, to: usize) -> Vec<usize> { (from..to).collect() }

    #[test]
    fn keep_videos_a_year_is_the_standard_and_cutoffs_are_calendar_months_and_years() {
        use keep::Period::{Forever, OneYear, ThreeMonths};
        assert_eq!(keep::Period::STANDARD, OneYear);
        assert!(ThreeMonths.keeps_less_than(OneYear) && OneYear.keeps_less_than(Forever) && ThreeMonths.keeps_less_than(Forever));
        assert!(!Forever.keeps_less_than(ThreeMonths) && !OneYear.keeps_less_than(OneYear) && !OneYear.keeps_less_than(ThreeMonths));
        let at = |text: &str| (time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339).unwrap().unix_timestamp_nanos() / 1_000_000) as i64;
        let now = at("2026-12-07T09:00:00Z");
        assert_eq!(ThreeMonths.cutoff(now), Some(at("2026-09-07T09:00:00Z")));
        assert_eq!(OneYear.cutoff(now), Some(at("2025-12-07T09:00:00Z")));
        assert_eq!(Forever.cutoff(now), None);
        // Across a year's end, and from a day the earlier month doesn't have.
        assert_eq!(ThreeMonths.cutoff(at("2027-02-10T00:00:00Z")), Some(at("2026-11-10T00:00:00Z")));
        assert_eq!(ThreeMonths.cutoff(at("2026-05-31T12:00:00Z")), Some(at("2026-02-28T12:00:00Z")));
        assert_eq!(OneYear.cutoff(at("2024-02-29T12:00:00Z")), Some(at("2023-02-28T12:00:00Z")));
        // The setting: a year until chosen, a later version's name keeps everything, anything else is none chosen.
        let setting = |value: serde_json::Value| keep::Period::from_setting(Some(&value));
        assert_eq!([setting(serde_json::json!("threeMonths")), setting(serde_json::json!("oneYear")), setting(serde_json::json!("forever"))], [ThreeMonths, OneYear, Forever]);
        assert_eq!((keep::Period::from_setting(None), setting(serde_json::Value::Null), setting(serde_json::json!(5)), setting(serde_json::json!("twoYears"))), (OneYear, OneYear, OneYear, Forever));
    }

    #[test]
    fn keep_videos_untouched_ones_older_than_the_period_go_but_never_the_thirty_newest() {
        use keep::Period::{Forever, OneYear, ThreeMonths};
        assert!(removed(&uploads(200, "a", 10.0, 0.0, false), Forever).is_empty());
        // 100 uploads a month apart: the newest 30 stay whatever their age, so the
        // period only reaches past them.
        assert_eq!(removed(&uploads(100, "a", 30.0, 0.0, false), OneYear), range(30, 100));
        // A video a week apart: the period keeps more than the 30 newest.
        let weekly = uploads(100, "a", 7.0, 0.0, false);
        let year = OneYear.cutoff(KEEP_NOW).unwrap();
        assert_eq!(removed(&weekly, OneYear), (0..100).filter(|index| weekly[*index].published_at.unwrap() < year).collect::<Vec<_>>());
        assert_eq!(removed(&weekly, ThreeMonths), range(30, 100));
        // Newer than the period: two months of daily uploads all stay.
        assert!(removed(&uploads(60, "a", 1.0, 0.0, false), ThreeMonths).is_empty());
        // A channel that stopped uploading years ago keeps its last 30; another channel's videos don't count against it.
        let quiet = uploads(45, "a", 60.0, 2000.0, false);
        assert_eq!(removed(&quiet, ThreeMonths), range(30, 45));
        assert_eq!(removed(&[quiet, uploads(10, "b", 1.0, 0.0, false)].concat(), ThreeMonths), range(30, 45));
        // Shorts are counted apart from the rest: the 30 newest of each stay.
        let both = [uploads(40, "a", 0.5, 400.0, true), uploads(40, "a", 30.0, 400.0, false)].concat();
        assert_eq!(removed(&both, ThreeMonths), [range(30, 40), range(70, 80)].concat());
        // Videos tied with the thirtieth newest all stay: a page only estimates dates.
        let mut tied = uploads(28, "a", 1.0, 500.0, false);
        tied.extend((0..5).map(|_| keep::Video { channel: Some("a"), is_short: false, published_at: Some(days_ago(600.0)), is_yours: false }));
        tied.extend(uploads(5, "a", 1.0, 700.0, false));
        assert_eq!(removed(&tied, OneYear), range(33, 38));
        // Thirty or fewer all stay.
        assert!(removed(&uploads(30, "a", 100.0, 0.0, false), ThreeMonths).is_empty());
        assert_eq!(removed(&uploads(31, "a", 100.0, 0.0, false), ThreeMonths), [30]);
        assert!(removed(&[], ThreeMonths).is_empty());
    }

    #[test]
    fn keep_videos_what_is_yours_stays_and_so_does_a_video_without_a_date() {
        use keep::Period::ThreeMonths;
        let old = Some(days_ago(3000.0));
        let mut videos = uploads(40, "a", 30.0, 0.0, false);
        // Played, saved for later, in a playlist, stopped partway, a position that is no number; then an untouched one.
        for yours in [keep::is_yours(true, false, false, 0.0), keep::is_yours(false, true, false, 0.0), keep::is_yours(false, false, true, 0.0),
            keep::is_yours(false, false, false, 125.0), keep::is_yours(false, false, false, f64::NAN), keep::is_yours(false, false, false, 0.0)] {
            videos.push(keep::Video { channel: Some("a"), is_short: false, published_at: old, is_yours: yours });
        }
        assert_eq!(removed(&videos, ThreeMonths), [range(30, 40), vec![45]].concat());
        // Yours still counts toward the thirty newest: the refresh that returns it counts it.
        let mut counted = uploads(40, "a", 30.0, 0.0, false);
        counted[0].is_yours = true;
        counted[5].is_yours = true;
        assert_eq!(removed(&counted, ThreeMonths), range(30, 40));
        // No channel, or no date: never by age.
        let mut safe = uploads(40, "a", 30.0, 0.0, false);
        safe.push(keep::Video { channel: None, is_short: false, published_at: old, is_yours: false });
        safe.push(keep::Video { channel: Some("a"), is_short: false, published_at: None, is_yours: false });
        assert_eq!(removed(&safe, ThreeMonths), range(30, 40));
        // A video of no followed channel that nothing shows goes a day after it arrived, whatever the period.
        assert!(keep::is_forgotten(false, false, Some(KEEP_NOW - 2 * DAY), KEEP_NOW) && keep::is_forgotten(false, false, None, KEEP_NOW));
        assert!(!keep::is_forgotten(false, false, Some(KEEP_NOW - DAY / 2), KEEP_NOW), "added by a link a moment ago");
        assert!(!keep::is_forgotten(false, true, None, KEEP_NOW) && !keep::is_forgotten(true, false, None, KEEP_NOW));
    }

    #[test]
    fn keep_videos_a_video_older_than_the_period_arrives_watched() {
        let (backlog, kept) = (days_ago(30.0), days_ago(365.0));
        // A new channel: the week before following. Followed long ago: what the profile keeps.
        assert_eq!(keep::watched_cutoff(Some(backlog), Some(kept)), Some(backlog));
        assert_eq!(keep::watched_cutoff(Some(days_ago(800.0)), Some(kept)), Some(kept));
        assert_eq!((keep::watched_cutoff(None, Some(kept)), keep::watched_cutoff(Some(backlog), None), keep::watched_cutoff(None, None)), (Some(kept), Some(backlog), None));
        // A video the cleanup may have removed never comes back as new.
        let plan = merge::plan(&[video("aaaaaaaaaaa", days_ago(400.0))], &HashSet::new(), keep::watched_cutoff(Some(days_ago(800.0)), Some(kept)));
        assert_eq!(plan.inserts.iter().map(|(_, is_watched)| *is_watched).collect::<Vec<_>>(), [true]);
    }

    #[test]
    fn merge_only_the_week_before_following_is_new() {
        let now = 1_793_491_200_000;
        let at = |id: &str, days_ago: i64| video(id, now - days_ago * DAY);
        let cutoff = merge::backlog_cutoff(None, true, now);
        let plan = merge::plan(&[at("a", 1), at("b", 30), at("a", 1)], &set(&[]), cutoff);
        assert_eq!(plan.inserts.iter().map(|(video, watched)| (video.video_id.as_str(), *watched)).collect::<Vec<_>>(), [("a", false), ("b", true)]);
        // A later refresh still files old uploads as watched, and updates what it has.
        let later = merge::plan(&[at("c", 40), at("d", 0), at("a", 1)], &set(&["a"]), merge::backlog_cutoff(Some(now - 20 * DAY), false, now));
        assert_eq!(later.inserts.iter().map(|(_, watched)| *watched).collect::<Vec<_>>(), [true, false]);
        assert_eq!(later.updates.iter().map(|video| video.video_id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!(merge::backlog_cutoff(None, false, now), None);
        // Exactly a week old is still new.
        assert!(!merge::plan(&[at("e", 7)], &set(&[]), cutoff).inserts[0].1);
    }

    #[test]
    fn finishing_and_resuming() {
        assert!(merge::is_finished(560.0, 600.0));
        assert!(merge::is_finished(100.0, 120.0));
        assert!(!merge::is_finished(300.0, 600.0));
        // Short ones: not as they start, nor halfway.
        assert!(!merge::is_finished(0.0, 25.0));
        assert!(!merge::is_finished(10.0, 40.0));
        assert!(!merge::is_finished(31.0, 60.0));
        assert!(merge::is_finished(46.0, 60.0));
        assert!(!merge::is_finished(10.0, 0.0));
        assert!(!merge::is_finished(10.0, f64::NAN));
        assert_eq!(merge::resume_position(5.0, 600.0), 0.0);
        assert_eq!(merge::resume_position(125.7, 600.0), 122.0);
        assert_eq!(merge::resume_position(590.0, 600.0), 0.0);
        assert_eq!(merge::resume_position(f64::NAN, 600.0), 0.0);
        // A length nobody knows yet: resume anyway.
        assert_eq!(merge::resume_position(50.0, 0.0), 47.0);
    }

    #[test]
    fn playlist_order_follow_rules_and_names() {
        assert_eq!(playlists::key_after(None), 1024.0);
        assert_eq!(playlists::key_after(Some(2048.0)), 3072.0);
        assert_eq!(playlists::key_between(Some(1024.0), Some(2048.0)), Some(1536.0));
        assert_eq!(playlists::key_between(None, Some(1024.0)), Some(0.0));
        assert_eq!(playlists::key_between(Some(1024.0), None), Some(2048.0));
        assert_eq!(playlists::key_between(None, None), Some(1024.0));
        assert_eq!(playlists::key_between(Some(1.0), Some(1.0 + 1e-9)), None);
        assert_eq!(playlists::additions(&list(&["a", "b", "b", "c", "d"]), &set(&["a"]), &set(&["c"])), list(&["b", "d"]));
        assert!(!playlists::needs_more_pages(&list(&["a"]), false, Some(5), Some(5), &set(&[])));
        assert!(!playlists::needs_more_pages(&list(&["a"]), true, Some(5), Some(5), &set(&["a"])));
        assert!(playlists::needs_more_pages(&list(&["a"]), true, Some(6), Some(5), &set(&["a"])));
        assert!(playlists::needs_more_pages(&list(&["a", "x"]), true, Some(5), Some(5), &set(&["a"])));
        assert!(playlists::needs_more_pages(&list(&["a"]), true, None, Some(5), &set(&["a"])));
        assert_eq!(playlists::guess_kind("OLAK5uy_abc", false), PlaylistKind::Music);
        assert_eq!(playlists::guess_kind("RDEMhmb8DugJKooMDZh4c1I59g", false), PlaylistKind::Music);
        assert_eq!(playlists::guess_kind("RDEMabcdefghi", false), PlaylistKind::Videos);
        assert_eq!(playlists::guess_kind("PLabc", true), PlaylistKind::Music);
        assert_eq!(names::existing("MÜSIC", &list(&["Road", "music"])), Some("music"));
        assert_eq!(names::existing(" road ", &list(&["Road", "music"])), Some("Road"));
        assert_eq!(names::unique("Music", &list(&["music", "Music 2"])), "Music 3");
        assert_eq!(names::unique("New", &list(&["music"])), "New");
    }

    #[test]
    fn a_search_is_its_words_each_once_and_at_most_twelve() {
        let words = |text: &str| search::words(text);
        assert_eq!(words("godot ios"), ["godot", "ios"]);
        assert_eq!(words("  blender\tcharge \n"), ["blender", "charge"]);
        // Compared as names are: case and accents ignored.
        assert_eq!(words("Café"), ["cafe"]);
        assert!(words("").is_empty());
        assert!(words("   \n\t").is_empty());
        // The same word again asks nothing more, whatever its case or accents.
        assert_eq!(words("night Night NIGHT drive"), ["night", "drive"]);
        assert_eq!(words("cafe Café"), ["cafe"]);
        assert_eq!(words(&"long ".repeat(200)), ["long"]);
        // A pasted paragraph is cut to the limit.
        let many: Vec<String> = (1..=40).map(|number| format!("word{number}")).collect();
        assert_eq!(words(&many.join(" ")), many[..search::LIMIT]);
    }

    #[test]
    fn a_search_finds_every_word_in_any_order_in_the_title_or_the_channel() {
        let finds = |text: &str, title: &str, by: &str| search::finds(&search::words(text), title, by);
        assert!(finds("radio night", "Night Radio", "Somebody"));
        assert!(finds("godot ios", "One year of shipping Godot on iOS", "Somebody"));
        // One word from the title, one from the channel.
        assert!(finds("blender charge", "CHARGE", "Blender Studio"));
        assert!(finds("arviz gep", "Árvíztűrő gép", ""));
        // Part of a word is enough, as before.
        assert!(finds("ship", "One year of shipping", ""));
        // Every word, not any.
        assert!(!finds("godot android", "One year of shipping Godot on iOS", "Somebody"));
        assert!(!finds("night", "Day Radio", "Somebody"));
    }

    #[test]
    fn the_playlists_opened_last_fill_the_menu_in_listed_order() {
        let list = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let eight = list(&["a", "b", "c", "d", "e", "f", "g", "h"]);
        // Few enough to fit: the menu lists them all, whatever was opened.
        let five = eight[..recent::LIMIT].to_vec();
        assert_eq!(recent::shown(&[], &five), five);
        assert_eq!(recent::shown(&list(&["e", "zzz"]), &five), five);
        assert!(recent::shown(&[], &[]).is_empty());
        // All Playlists from two up: it is also where several are picked to play as one.
        assert_eq!([0, 1, 2].map(recent::offers_all), [false, false, true]);
        // The opened one is in the menu at once, and the rows keep the order they're listed in.
        let mut recents = Vec::new();
        for id in ["h", "c", "f", "a", "g"] { recents = recent::opened(&recents, id); }
        assert_eq!(recents, list(&["g", "a", "f", "c", "h"]));
        assert_eq!(recent::shown(&recents, &eight), list(&["a", "c", "f", "g", "h"]));
        // A sixth pushes out the one opened longest ago; opening one again only moves it up.
        let recents = recent::opened(&list(&["a", "b", "c", "d", "e"]), "h");
        assert_eq!(recents, list(&["h", "a", "b", "c", "d"]));
        let recents = recent::opened(&recents, "c");
        assert_eq!(recents, list(&["c", "h", "a", "b", "d"]));
        assert_eq!(recent::shown(&recents, &eight).len(), recent::LIMIT);
        // A new device or profile has opened nothing: the first playlists fill the menu.
        assert_eq!(recent::shown(&[], &eight), list(&["a", "b", "c", "d", "e"]));
        assert_eq!(recent::shown(&list(&["h"]), &eight), list(&["a", "b", "c", "d", "h"]));
        // A deleted playlist is skipped, and its place goes to another.
        assert_eq!(recent::shown(&list(&["gone", "h", "g", "f", "e"]), &eight), list(&["a", "e", "f", "g", "h"]));
        // A saved list longer than the limit or with repeats is cut to the rule.
        assert_eq!(recent::kept(&list(&["a", "a", "b", "c", "d", "e", "f"])), list(&["a", "b", "c", "d", "e"]));
    }

    #[test]
    fn several_playlists_play_as_one_with_each_video_once_and_know_their_songs() {
        use PlaylistKind::{Music, Videos};
        let list = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        // Playlist by playlist, a video on two of them once, where it came first.
        assert_eq!(combined::video_ids(&[list(&["a", "b", "c"]), list(&["c", "d", "a"]), vec![], list(&["e"])]), list(&["a", "b", "c", "d", "e"]));
        assert_eq!(combined::video_ids(&[list(&["a", "a", "b"])]), list(&["a", "b"]));
        assert!(combined::video_ids(&[]).is_empty() && combined::video_ids(&[vec![], vec![]]).is_empty());
        // Music only when every playlist picked is: one of videos and progress is kept.
        assert!(combined::plays_as_music(&[Music, Music]));
        assert!(!combined::plays_as_music(&[Music, Videos]) && !combined::plays_as_music(&[Videos]) && !combined::plays_as_music(&[]));
        // In a mix of both kinds a song stays a song and a video a video; one in both
        // a Music and a video playlist is a video.
        let songs = |playlists: &[(PlaylistKind, &[&str])]| {
            let mut songs: Vec<String> = combined::song_ids(&playlists.iter().map(|(kind, ids)| (*kind, list(ids))).collect::<Vec<_>>()).into_iter().collect();
            songs.sort();
            songs
        };
        assert_eq!(songs(&[(Music, &["a", "b"]), (Videos, &["c", "d"])]), list(&["a", "b"]));
        assert_eq!(songs(&[(Music, &["a", "b"]), (Videos, &["b", "c"])]), list(&["a"]));
        assert_eq!(songs(&[(Music, &["a"]), (Music, &["b"])]), list(&["a", "b"]));
        assert!(songs(&[(Videos, &["a"]), (Videos, &["b"])]).is_empty() && songs(&[]).is_empty());
        // A mix saved as a playlist takes the kind its playlists share; a mix of both has none.
        assert_eq!(combined::shared_kind(&[Music, Music]), Some(Music));
        assert_eq!(combined::shared_kind(&[Videos, Videos, Videos]), Some(Videos));
        assert_eq!((combined::shared_kind(&[Music, Videos]), combined::shared_kind(&[])), (None, None));
    }

    #[test]
    fn the_playing_row_is_in_clear_view_only_whole_and_between_what_covers_the_list() {
        // A list 874 tall, 150 covered at its top and 34 at its bottom. At rest at
        // its top (scrolled to -150, as the iPhone counts), rows 0 to 690 show.
        let clear = |top: f64, bottom: f64, offset: f64| reveal::is_in_clear_view(top, bottom, &reveal::List { offset, height: 874.0, covered_top: 150.0, covered_bottom: 34.0 });
        // Between the bars, and the first and the last rows that fit whole.
        assert!(clear(300.0, 400.0, -150.0) && clear(0.0, 100.0, -150.0) && clear(590.0, 690.0, -150.0));
        // Off screen.
        assert!(!clear(2000.0, 2100.0, -150.0) && !clear(100.0, 200.0, 2000.0));
        // Cut by what covers the top, and by what covers the bottom.
        assert!(!clear(1000.0, 1100.0, 900.0) && !clear(640.0, 740.0, -150.0));
        // Nothing showing is never clear, nor a row with no height, nor a number that isn't one.
        let hidden = reveal::List { offset: 0.0, height: 100.0, covered_top: 80.0, covered_bottom: 40.0 };
        assert!(!reveal::is_in_clear_view(20.0, 60.0, &hidden));
        assert!(!clear(300.0, 300.0, -150.0) && !clear(f64::NAN, 400.0, -150.0) && !clear(300.0, 400.0, f64::NAN));
        // A TV's list: nothing over its top, the button hints over its bottom.
        let tv = reveal::List { offset: 1200.0, height: 900.0, covered_top: 0.0, covered_bottom: 60.0 };
        assert!(reveal::is_in_clear_view(1200.0, 1400.0, &tv) && reveal::is_in_clear_view(1840.0, 2040.0, &tv));
        assert!(!reveal::is_in_clear_view(1900.0, 2100.0, &tv) && !reveal::is_in_clear_view(1100.0, 1300.0, &tv));
    }

    #[test]
    fn videos_per_group_the_limit_show_more_and_a_grids_full_rows() {
        use groups::shown;
        // The limit is what a group shows first.
        assert_eq!(shown(800, Some(10), 0, 1), 10);
        assert_eq!(shown(800, groups::limit("5"), 0, 1), 5);
        assert_eq!(shown(800, groups::limit("25"), 0, 1), 25);
        // All shows every video.
        assert_eq!(groups::limit("all"), None);
        assert_eq!(shown(800, None, 0, 3), 800);
        // Show More adds the limit again each time.
        assert_eq!(shown(800, Some(10), 1, 1), 20);
        assert_eq!(shown(800, Some(10), 2, 1), 30);
        // A short group shows what it has; the last Show More shows the rest.
        assert_eq!(shown(7, Some(10), 0, 1), 7);
        assert_eq!(shown(25, Some(10), 2, 1), 25);
        assert_eq!(shown(0, Some(10), 0, 1), 0);
        // A grid rounds up to a full row.
        assert_eq!(shown(800, Some(10), 0, 3), 12);
        assert_eq!(shown(800, Some(10), 0, 2), 10);
        assert_eq!(shown(800, Some(5), 0, 4), 8);
        assert_eq!(shown(800, Some(10), 1, 3), 21);
        assert_eq!(shown(11, Some(10), 0, 3), 11);
        // No number breaks it: taps that would overflow, no columns, a limit of nothing.
        assert_eq!(shown(800, Some(10), u64::MAX, 3), 800);
        assert_eq!(shown(800, Some(10), 0, 0), 10);
        assert_eq!(shown(800, Some(0), 0, 1), 800);
        // Saved by its number, and each list's start.
        assert_eq!(groups::PER_GROUP, ["5", "10", "25", "all"]);
        assert_eq!(["unwatched", "watchLater", "history", "all"].map(groups::default_per_group), ["all", "all", "10", "10"]);
    }

    #[test]
    fn folded_groups_one_at_a_time_all_at_once_and_those_that_arrive_later() {
        use groups::Folds;
        // A new list has every group open, Not in a Folder too.
        let mut folds = Folds::default();
        assert!(!folds.is_folded("UCa") && !folds.is_folded(""));
        // Toggling folds one group and opens it again, with nothing left over.
        folds.toggle("UCa");
        assert!(folds.is_folded("UCa") && !folds.is_folded("UCb"));
        folds.toggle("UCa");
        assert_eq!(folds, Folds::default());
        // Collapse All folds the groups that arrive later.
        folds.toggle("UCa");
        folds.set_all(true);
        assert!(folds.is_folded("UCa") && folds.is_folded("UCb") && folds.is_folded("UCfollowedTomorrow"));
        folds.toggle("UCb");
        assert!(!folds.is_folded("UCb") && folds.is_folded("UCa"));
        // Saved and read back unchanged.
        let read: Folds = serde_json::from_value(serde_json::to_value(&folds).unwrap()).unwrap();
        assert_eq!(read, folds);
        assert!(!read.is_folded("UCb") && read.is_folded("UCa"));
        folds.toggle("UCb");
        assert!(folds.is_folded("UCb"));
        // Expand All opens every group and forgets the exceptions.
        folds.toggle("UCa");
        folds.set_all(false);
        assert_eq!(folds, Folds::default());
    }

    #[test]
    fn queue_shuffle_keeps_the_opened_video_first_and_changes_what_plays_next() {
        let items = list(&["a", "b", "c", "d", "e"]);
        assert_eq!(queue::order(&items, Some(2), false, &mut random), items);
        assert_eq!(queue::order(&items, None, true, &mut random), items);
        assert_eq!(queue::order(&items, Some(9), true, &mut random), items);
        for _ in 0..200 {
            let order = queue::order(&items, Some(1), true, &mut random);
            assert_eq!(order[0], "b");
            assert_ne!(order[1], "c");
            let mut sorted = order.clone();
            sorted.sort();
            assert_eq!(sorted, items);
        }
        // The same "random" numbers give the JavaScript app's order.
        let mut fixed = [0.9, 0.1, 0.5, 0.3].into_iter().cycle();
        assert_eq!(queue::order(&items, Some(0), true, &mut || fixed.next().unwrap()), list(&["a", "d", "c", "b", "e"]));
        // Two videos: the other one is all that can follow.
        assert_eq!(queue::order(&list(&["a", "b"]), Some(0), true, &mut random), list(&["a", "b"]));
        assert_eq!(queue::step(4, 1, 5, false), None);
        assert_eq!(queue::step(4, 1, 5, true), Some(0));
        assert_eq!(queue::step(0, -1, 5, true), Some(4));
        assert_eq!(queue::step(0, 1, 1, true), None);
        assert_eq!(queue::step(2, -1, 5, false), Some(1));
        assert_eq!(queue::previous_action(10.0, true), "restart");
        assert_eq!(queue::previous_action(2.0, true), "previous");
        assert_eq!(queue::previous_action(2.0, false), "restart");
        assert_eq!(["off", "all", "one", "?"].map(queue::next_repeat_mode), ["all", "one", "off", "all"]);
        assert_eq!(sleep_timer::minutes_left(90_001, 0), 2);
        assert_eq!(sleep_timer::minutes_left(0, 500), 1);
    }

    #[test]
    fn skip_quick_presses_speed_up_a_pause_or_a_turn_starts_over() {
        let mut skip = SkipAcceleration::default();
        let seconds: Vec<i64> = [0, 300, 600, 900, 1200, 1500, 1800].into_iter().map(|at| skip.tap(true, at).0).collect();
        assert_eq!(seconds, [10, 10, 15, 30, 45, 60, 60]);
        assert_eq!(skip.tap(true, 5000).0, 10);
        assert_eq!(skip.tap(false, 5100), (-10, -10));
        assert_eq!(skip.tap(false, 5200), (-10, -20));
    }

    #[test]
    fn chapters_are_read_from_a_description_the_way_youtube_reads_them() {
        let parse = |text: &str, duration: f64| chapters::parse(text, duration);
        let titles = |found: &[chapters::Chapter]| found.iter().map(|chapter| chapter.title.clone()).collect::<Vec<_>>();
        let podcast = "In this episode we talk about building a cabin in one winter.\nRecorded at 7:30 in the morning, believe it or not.\n\nChapters\n00:00 - Intro\n6:40 Why we left the city\n(24:15) Finding the land\n51:30 – The first winter\n1:22:05 | Building with logs\n\nFollow the show at example.com";
        let found = parse(podcast, 11_528.0);
        assert_eq!(titles(&found), ["Intro", "Why we left the city", "Finding the land", "The first winter", "Building with logs"]);
        assert_eq!(found.iter().map(|chapter| chapter.start).collect::<Vec<_>>(), [0.0, 400.0, 1455.0, 3090.0, 4925.0]);
        // Where each ends: where the next starts, the last at the video's end.
        assert_eq!((chapters::end(&found, 0, 11_528.0), chapters::end(&found, 4, 11_528.0), chapters::end(&found, 5, 11_528.0)), (Some(400.0), Some(11_528.0), None));

        // Titles before the time, numbered lists, and a range, whose end is part of the time.
        assert_eq!(titles(&parse("Intro - 0:00\nSetup - 1:10\nOutro 2:20", 300.0)), ["Intro", "Setup", "Outro"]);
        assert_eq!(titles(&parse("1. 0:00 Intro\n2. 1:10 Setup\n3. 2:20 Outro", 300.0)), ["Intro", "Setup", "Outro"]);
        assert_eq!(titles(&parse("0:00 - 1:10 Intro\n1:10 - 2:20 Setup\n2:20 - 5:00 Outro", 300.0)), ["Intro", "Setup", "Outro"]);
        // Brackets that belong to the title stay; only those around the time go.
        let brackets = "00:00 Weapon of choice\n03:50 Installing (on Windows/Linux)\n13:03 Big city performance (Orgrimmar)\n(14:00) [Live] Questions\nOutro [15:10]";
        assert_eq!(titles(&parse(brackets, 1000.0)), ["Weapon of choice", "Installing (on Windows/Linux)", "Big city performance (Orgrimmar)", "[Live] Questions", "Outro"]);
        // Letters that aren't Latin count as a title, and the line is cut right around them.
        assert_eq!(titles(&parse("0:00 Árvíztűrő 🎬\n1:10 東京\n2:20 Конец", 300.0)), ["Árvíztűrő 🎬", "東京", "Конец"]);

        // None unless YouTube would show them: not from 0:00, fewer than three, one
        // shorter than 10 seconds (the last one included), times in sentences, just times.
        for text in ["0:30 Intro\n1:10 Setup\n2:20 Outro", "0:00 Intro\n1:10 Outro", "0:00 Intro\n0:05 Setup\n2:20 Outro", "0:00 Intro\n1:10 Setup\n4:55 Outro",
            "We start at 0:00 sharp, then at 1:10 we eat, and 2:20 is the end", "0:00\n1:10\n2:20", ""] {
            assert!(parse(text, 300.0).is_empty(), "{text}");
        }
        // A second list, or times past the end, are left out.
        assert_eq!(titles(&parse("0:00 Intro\n1:10 Setup\n2:20 Outro\n\nSongs\n0:00 First song\n1:30 Second song\n9:00 Bonus", 300.0)), ["Intro", "Setup", "Outro"]);
        assert_eq!(parse("0:00 Intro\n1:10 Setup\n2:20 Outro\n9:00 Bonus", 300.0).len(), 3);
        // Without a length the last chapter has no end, and a late time can't be ruled out.
        let unknown = parse("0:00 Intro\n1:10 Setup\n2:20 Outro", 0.0);
        assert_eq!((unknown.len(), chapters::end(&unknown, 2, 0.0), chapters::end(&unknown, 0, 0.0)), (3, None, Some(70.0)));
        assert_eq!(parse("0:00 Intro\n1:10 Setup\n2:20 Outro", f64::NAN).len(), 3);
    }

    #[test]
    fn a_songs_instrumental_breaks_are_rows_of_their_own() {
        let line = |start: f64, end: f64, text: &str| Line { start, end, text: text.into() };
        let rows = |lines: &[Line]| transcript::with_breaks(lines).iter().map(|(line, is_break)| (line.start, line.end, if *is_break { "…".to_string() } else { line.text.clone() })).collect::<Vec<_>>();
        let row = |start: f64, end: f64, text: &str| (start, end, text.to_string());
        // The intro before the first line, and a silence of five seconds or more left
        // once the line before stopped being the current one (four seconds after it ends).
        assert_eq!(rows(&[line(12.0, 15.0, "First"), line(15.0, 18.0, "Second"), line(40.0, 44.0, "After the solo")]),
            [row(0.0, 12.0, "…"), row(12.0, 15.0, "First"), row(15.0, 18.0, "Second"), row(22.0, 40.0, "…"), row(40.0, 44.0, "After the solo")]);
        // A breath is no break: the silence must be five seconds past the linger.
        assert_eq!(rows(&[line(0.0, 3.0, "First"), line(11.0, 14.0, "Second")]).len(), 2);
        assert_eq!(rows(&[line(0.0, 3.0, "First"), line(12.0, 14.0, "Second")]), [row(0.0, 3.0, "First"), row(7.0, 12.0, "…"), row(12.0, 14.0, "Second")]);
        // A short intro is none either; lines that only have a start (each ends where
        // the next begins) have no break but a long intro.
        assert_eq!(rows(&[line(3.0, 6.0, "First"), line(6.0, 30.0, "Second"), line(30.0, 35.0, "Third")]).len(), 3);
        // A caption that is only music notes is the break, however short, and after
        // the last words it says how long the music goes on.
        assert_eq!(rows(&[line(0.0, 4.0, "First"), line(5.0, 7.0, "♪"), line(7.0, 9.0, "♪"), line(9.0, 12.0, "Second"), line(13.0, 20.0, "♪")]),
            [row(0.0, 4.0, "First"), row(5.0, 9.0, "…"), row(9.0, 12.0, "Second"), row(13.0, 20.0, "…")]);
        // Nothing after the last words without one; no lines, no rows.
        assert_eq!(rows(&[line(0.0, 4.0, "Only")]), [row(0.0, 4.0, "Only")]);
        assert!(rows(&[]).is_empty());
    }

    #[test]
    fn chapter_marks_in_a_description() {
        let marks = timestamps("0:00 Intro\n08:08 Part\n1:02:03 End, at 99:99 no, 1:75:00 no, 75:10 yes 12:3");
        assert_eq!(marks.iter().map(|mark| mark.seconds).collect::<Vec<_>>(), [0, 488, 3723, 4510]);
        assert_eq!((marks[1].index, marks[1].length), (11, 5));
        // Not inside a longer number or time, and positions count as JavaScript does.
        assert_eq!(timestamps("1:02:034 and 123:45 and :12:34 and 12:345"), vec![]);
        assert_eq!(timestamps("😀 1:05"), vec![Timestamp { index: 3, length: 4, seconds: 65 }]);
        assert_eq!(timestamps("(2:30)"), vec![Timestamp { index: 1, length: 4, seconds: 150 }]);
    }

    #[test]
    fn transcript_lines_the_current_one_and_the_best_track() {
        let lines = transcript::parse(&serde_json::json!({ "events": [
            { "tStartMs": 1000, "dDurationMs": 3000, "segs": [{ "utf8": "♪ Never gonna\n" }, { "utf8": "give you up ♪" }] },
            { "tStartMs": 2000, "dDurationMs": 100, "segs": [{ "utf8": "\n" }] },
            { "tStartMs": 3500, "dDurationMs": 4000, "segs": [{ "utf8": "Second line" }] },
            { "tStartMs": 7000, "dDurationMs": 2000, "segs": [{ "utf8": "Second\u{200B} line" }] },
            { "tStartMs": 30000, "dDurationMs": 2000, "segs": [{ "utf8": "[♪♪]" }] },
            { "tStartMs": 40000 },
            { "segs": [{ "utf8": "no time" }] }
        ] })).unwrap();
        assert_eq!(lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["Never gonna give you up", "Second line", "♪"]);
        assert_eq!(lines[0].end, 3.5);
        assert_eq!(lines[1].end, 9.0);
        assert_eq!(transcript::current_index(&lines, 0.5), None);
        assert_eq!(transcript::current_index(&lines, 5.0), Some(1));
        assert_eq!(transcript::current_index(&lines, 12.0), Some(1));
        assert_eq!(transcript::current_index(&lines, 20.0), None);
        assert_eq!(transcript::parse(&serde_json::json!({})), None);
        assert_eq!(transcript::parse(&serde_json::json!({ "events": [] })), None);
        assert_eq!(clean_caption("  "), "");
        assert_eq!(clean_caption("(♪)"), "♪");

        let track = |language: &str, is_generated: bool| Track { language_code: language.into(), is_generated };
        let tracks = [track("en", true), track("en", false), track("de", false)];
        assert_eq!(transcript::best_track(&tracks, None), Some(1));
        assert_eq!(transcript::best_track(&tracks, Some("de")), Some(2));
        assert_eq!(transcript::best_track(&tracks, Some("fr")), Some(1));
        assert_eq!(transcript::best_track(&[], None), None);
        // Nothing generated: the first written one. Only generated: that one.
        assert_eq!(transcript::best_track(&[track("de", false), track("en", false)], None), Some(0));
        assert_eq!(transcript::best_track(&[track("fi", true)], Some("fi")), Some(0));
    }

    #[test]
    fn kid_mode_list_options_the_sum_and_the_pin() {
        let mut options = kid::default_list_options();
        assert!(!options["show"].contains(&"watchLater".to_string()) && !options["show"].contains(&"history".to_string()));
        assert_eq!(kid::set_list_option(&options, "grouping", "channel", false), None);
        options = kid::set_list_option(&options, "show", "watchLater", true).unwrap();
        assert!(options["show"].contains(&"watchLater".to_string()));
        assert_eq!(kid::set_list_option(&options, "show", "watchLater", true).unwrap(), options);
        options = kid::set_list_option(&options, "show", "unwatched", false).unwrap();
        assert_eq!(kid::resolve(&options, "show", "unwatched", &["unwatched", "watchLater", "history", "all"]), "watchLater");
        assert_eq!(kid::resolve(&options, "show", "all", &["unwatched", "all"]), "all");

        for _ in 0..200 {
            let (a, b, answer) = kid::math_question(&mut random);
            assert_eq!(answer, a * b);
            assert!((2..=9).contains(&a) && (2..=9).contains(&b));
        }
        assert!(kid::is_valid_pin("1234") && kid::is_valid_pin("123456"));
        assert!(!kid::is_valid_pin("123") && !kid::is_valid_pin("1234567") && !kid::is_valid_pin("12a4"));
        let stored = kid::hash_pin("4821", None);
        assert!(!stored.hash.contains("4821") && stored.salt.len() == 32 && stored.hash.len() == 64);
        assert!(kid::matches_pin("4821", Some(&stored)));
        assert!(!kid::matches_pin("4822", Some(&stored)));
        assert!(!kid::matches_pin("4821", None));
        // The JavaScript app's hash of the same PIN and salt.
        assert_eq!(kid::hash_pin("4821", Some("00112233445566778899aabbccddeeff")).hash, include_str!("../../tests/fixtures/pin-hash-from-js.txt").trim());
    }

    #[test]
    fn a_photo_is_a_small_jpeg_or_png_in_base64() {
        use base64::Engine;
        let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let jpeg = encode(&[0xFF, 0xD8, 0xFF, 0xDB, 0, 0]);
        assert_eq!(photo::check(&jpeg), Ok(jpeg.clone()));
        // Line breaks some encoders add are let go.
        assert_eq!(photo::check(&format!("{}\r\n{}", &jpeg[..4], &jpeg[4..])), Ok(jpeg.clone()));
        assert_eq!(photo::kind(&jpeg), "image/jpeg");
        let png = encode(b"\x89PNG\r\n\x1a\nIHDR");
        assert_eq!(photo::kind(&photo::check(&png).unwrap()), "image/png");
        assert_eq!(photo::check(&encode(b"<svg></svg>")), Err("invalid"));
        assert_eq!(photo::check(""), Err("invalid"));
        assert_eq!(photo::check("%%%"), Err("invalid"));
        let mut big = vec![0xFF, 0xD8, 0xFF];
        big.resize(photo::LIMIT, 0);
        assert!(photo::check(&encode(&big)).is_ok(), "the limit itself is fine");
        big.push(0);
        assert_eq!(photo::check(&encode(&big)), Err("tooBig"));
        assert_eq!(photo::version(&jpeg), photo::version(&jpeg));
        assert_ne!(photo::version(&jpeg), photo::version(&png));
    }
}
