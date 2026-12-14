//! YouTube's web pages, read for what the feed doesn't say: a channel's ID and avatar,
//! its Videos tab (the fallback when the feed is down), a playlist's videos, a mix, and
//! the video a watch page plays.
//!
//! Pages embed their data as JSON (`ytInitialData`). It's read by walking the JSON for
//! known item names rather than by fixed paths: YouTube moves things around, but names
//! like `lockupViewModel` last. Pages must be requested with a desktop user agent: the
//! mobile site's canonical link is the handle, not the ID.
//!
//! The JSON is kept in the order the page wrote it (serde_json's `preserve_order`),
//! because "the first one found" is part of several rules here.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::FetchedVideo;
use super::feed::{Feed, decode_entities};
use super::ids::{is_channel_id, is_video_id};

type Object = Map<String, Value>;

// ---- JSON helpers

pub fn initial_data(html: &str) -> Option<Value> {
    for marker in ["var ytInitialData = ", "window[\"ytInitialData\"] = "] {
        let Some(start) = html.find(marker) else { continue };
        let Some(length) = html[start..].find(";</script>") else { continue };
        // Not JSON after all: try the next marker.
        if let Ok(value) = serde_json::from_str::<Value>(&html[start + marker.len()..start + length]) {
            if value.is_object() || value.is_array() { return Some(value); }
        }
    }
    None
}

/// Calls `visit(key, object)` for every object in the tree, parents before
/// children; array elements get "".
pub fn walk<'a>(value: &'a Value, visit: &mut dyn FnMut(&'a str, &'a Object)) {
    match value {
        Value::Array(items) => for child in items {
            if let Value::Object(object) = child { visit("", object); }
            walk(child, visit);
        },
        Value::Object(object) => for (key, child) in object {
            if let Value::Object(inner) = child { visit(key, inner); }
            walk(child, visit);
        },
        _ => {}
    }
}

/// The string at a path of keys and indexes, written like "/title/runs/0/text".
fn text_at<'a>(value: &'a Value, path: &str) -> Option<&'a str> {
    value.pointer(path)?.as_str()
}

fn trimmed(text: Option<&str>) -> Option<String> {
    text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_string)
}

/// What JavaScript calls truthy: there, and not null, false, 0 or "".
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|number| number != 0.0),
        Some(_) => true,
    }
}

/// The JSON object that starts at or after `index`, read by matching braces outside
/// strings: the watch page's player response has no end marker.
pub fn object_at(text: &str, index: usize) -> Option<Value> {
    let open = index + text.get(index..)?.find('{')?;
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    // Bytes are enough: the quotes and braces are ASCII, and no byte of a longer
    // character can be mistaken for one.
    for (offset, byte) in text.as_bytes()[open..].iter().enumerate() {
        if in_string {
            if escaped { escaped = false; }
            else if *byte == b'\\' { escaped = true; }
            else if *byte == b'"' { in_string = false; }
        } else if *byte == b'"' { in_string = true; }
        else if *byte == b'{' { depth += 1; }
        else if *byte == b'}' {
            depth -= 1;
            if depth == 0 { return serde_json::from_str(&text[open..=open + offset]).ok(); }
        }
    }
    None
}

// ---- Small text formats (pages are requested with Accept-Language: en)

// "11 hours ago", "11h ago", "Streamed 2 days ago" → seconds. Longer unit names come
// first in each alternation, so "mo" isn't read as minutes.
static AGE_UNITS: LazyLock<Vec<(Regex, i64)>> = LazyLock::new(|| {
    [("seconds?|secs?|s", 1), ("minutes?|mins?|m", 60), ("hours?|hrs?|h", 3600), ("days?|d", 86_400),
        ("weeks?|wks?|w", 604_800), ("months?|mos?", 2_629_800), ("years?|yrs?|y", 31_557_600)]
        .into_iter().map(|(pattern, seconds)| (Regex::new(&format!(r"(\d+)\s*(?:{pattern})\b")).unwrap(), seconds)).collect()
});

pub fn relative_age(text: &str) -> Option<i64> {
    let lower = text.to_lowercase();
    if !lower.contains("ago") { return None; }
    AGE_UNITS.iter().find_map(|(pattern, seconds)| {
        let count: i64 = pattern.captures(&lower)?[1].parse().ok()?;
        count.checked_mul(*seconds)
    })
}

static COMPACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?)([KMB]?)$").unwrap());

/// "18K", "1.2M views", "934 views" → a count.
pub fn compact_number(text: &str) -> Option<u64> {
    let value = text.replacen(" views", "", 1).replace(',', "");
    let found = COMPACT.captures(value.trim())?;
    let multiplier = match &found[2] { "K" => 1e3, "M" => 1e6, "B" => 1e9, _ => 1.0 };
    Some((found[1].parse::<f64>().ok()? * multiplier).floor() as u64)
}

/// "14:38", "1:02:03" → seconds.
pub fn duration_text(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit())) { return None; }
    parts.iter().try_fold(0f64, |total, part| Some(total * 60.0 + part.parse::<f64>().ok()?))
}

// ---- Channel page

fn first(pattern: &Regex, text: &str) -> Option<String> {
    pattern.captures(text).map(|found| found[1].to_string()).filter(|found| !found.is_empty())
}

macro_rules! pattern {
    ($name:ident, $source:expr) => { static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($source).unwrap()); };
}
pattern!(CANONICAL, r#"<link rel="canonical" href="https://www\.youtube\.com/channel/(UC[A-Za-z0-9_-]{22})""#);
pattern!(EXTERNAL_ID, r#""externalId":"(UC[A-Za-z0-9_-]{22})""#);
// The channel's own address by its handle, in its metadata (a featured channel's is elsewhere).
pattern!(VANITY, r#""vanityChannelUrl":"https?://www\.youtube\.com/(@[^"/?]+)""#);
pattern!(OG_TITLE, r#"<meta property="og:title" content="([^"]*)""#);
pattern!(OG_IMAGE, r#"<meta property="og:image" content="([^"]*)""#);
pattern!(AVATAR_SIZE, r"=s\d+");
pattern!(DETAILS_CHANNEL, r#""videoDetails":\{[^{}]*?"channelId":"(UC[A-Za-z0-9_-]{22})""#);
pattern!(META_CHANNEL, r#"<meta itemprop="channelId" content="(UC[A-Za-z0-9_-]{22})""#);
pattern!(BROWSE_CHANNEL, r#""browseId":"(UC[A-Za-z0-9_-]{22})""#);
pattern!(SHORT_DESCRIPTION, r#""shortDescription":("(?:[^"\\]|\\.)*")"#);
pattern!(MEMBERS_OFFER, r#""playabilityStatus":\{"status":"UNPLAYABLE"[^{}]*"errorScreen":\{"playerLegacyDesktopYpcOfferRenderer""#);
pattern!(CLIENT_VERSION, r#""INNERTUBE_CLIENT_VERSION":"([0-9.]+)""#);
pattern!(LEADING_COUNT, r"^[\d,. ]*");

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelPage {
    pub channel_id: Option<String>,
    pub title: Option<String>,
    pub avatar_url: Option<String>,
    /// `@veritasium`: how the channel names itself, decoded where YouTube escaped it.
    pub handle: Option<String>,
}

pub fn parse_channel_page(html: &str) -> ChannelPage {
    ChannelPage {
        // `externalId` belongs to the channel; a plain `channelId` on the page can be
        // a featured channel, so it's never used.
        channel_id: first(&CANONICAL, html).or_else(|| first(&EXTERNAL_ID, html)),
        title: first(&OG_TITLE, html).map(|title| decode_entities(&title)),
        avatar_url: first(&OG_IMAGE, html).map(|image| resized_avatar(&decode_entities(&image), 176)),
        handle: first(&VANITY, html).map(|handle| percent_encoding::percent_decode_str(&handle).decode_utf8_lossy().into_owned()),
    }
}

/// YouTube hands out a 900 px avatar; 176 px is plenty and a fraction of the bytes.
pub fn resized_avatar(url: &str, pixels: u32) -> String {
    AVATAR_SIZE.replace(url, format!("=s{pixels}")).into_owned()
}

pub fn channel_id_from_watch_page(html: &str) -> Option<String> {
    first(&DETAILS_CHANNEL, html).or_else(|| first(&META_CHANNEL, html)).or_else(|| first(&BROWSE_CHANNEL, html))
}

/// The full description, for videos that came from the page fallback (which has none).
pub fn description_from_watch_page(html: &str) -> Option<String> {
    let literal = first(&SHORT_DESCRIPTION, html)?;
    trimmed(serde_json::from_str::<String>(&literal).ok().as_deref())
}

/// The song YouTube itself names on a watch page: the "Music" card under the
/// description, which it fills in for music it recognises. It knows the song where
/// the title doesn't say it plainly ("Lantern Quest (#3) The Harbor Lights - Paper
/// Lanterns" reads as an artist nobody knows).
#[derive(Debug, Clone, PartialEq)]
pub struct NamedSong {
    /// As the card shows them: the recording's name and its artist.
    pub title: String,
    pub artist: String,
}

/// The first song of the card headed "Music". The page must be asked for in English,
/// as every page here is: a card headed "Gaming" names a game, not a song.
pub fn named_song_from_watch_page(html: &str) -> Option<NamedSong> {
    let data = initial_data(html)?;
    let mut found: Option<NamedSong> = None;
    walk(&data, &mut |key, object| {
        if found.is_some() || key != "horizontalCardListRenderer" { return; }
        if object.get("header").and_then(|header| text_at(header, "/richListHeaderRenderer/title/simpleText")) != Some("Music") { return; }
        let card = object.get("cards").and_then(Value::as_array).and_then(|cards| cards.iter().find_map(|card| card.get("videoAttributeViewModel")));
        let text = |key: &str| trimmed(card.and_then(|card| card.get(key)).and_then(Value::as_str));
        if let (Some(title), Some(artist)) = (text("title"), text("subtitle")) { found = Some(NamedSong { title, artist }); }
    });
    found
}

/// Unplayable with YouTube's join-the-channel offer, plus the badge under the title.
pub fn is_members_only_watch_page(html: &str) -> bool {
    MEMBERS_OFFER.is_match(html) && html.contains("BADGE_STYLE_TYPE_MEMBERS_ONLY")
}

#[derive(Debug, Clone, PartialEq)]
pub struct WatchVideo {
    pub video_id: String,
    pub title: String,
    pub author_name: Option<String>,
    pub author_channel_id: Option<String>,
    pub duration: Option<f64>,
}

/// The video a watch page plays, from its `videoDetails`.
pub fn parse_watch_page(html: &str) -> Option<WatchVideo> {
    let details = object_at(html, html.find("\"videoDetails\":")?)?;
    let video_id = details.get("videoId")?.as_str().filter(|id| is_video_id(id))?;
    let title = trimmed(details.get("title").and_then(Value::as_str))?;
    // The page writes the length as text ("194").
    let seconds = match details.get("lengthSeconds") {
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        Some(Value::Number(number)) => number.as_f64(),
        _ => None,
    };
    Some(WatchVideo {
        video_id: video_id.to_string(),
        title,
        author_name: trimmed(details.get("author").and_then(Value::as_str)),
        author_channel_id: details.get("channelId").and_then(Value::as_str).filter(|id| is_channel_id(id)).map(str::to_string),
        duration: seconds.filter(|seconds| *seconds > 0.0),
    })
}

// ---- Channel Videos page (the feed's fallback)

fn badge_duration(item: &Object) -> Option<f64> {
    let mut duration = None;
    if let Some(image) = item.get("contentImage") {
        walk(image, &mut |key, value| {
            if duration.is_none() && key == "thumbnailBadgeViewModel" {
                if let Some(text) = value.get("text").and_then(Value::as_str) { duration = duration_text(text); }
            }
        });
    }
    duration
}

#[allow(clippy::too_many_arguments)]
fn page_video(video_id: &str, channel_id: &str, title: &str, age: i64, views: Option<u64>, duration: Option<f64>, members_only: bool, now: i64) -> FetchedVideo {
    FetchedVideo {
        video_id: video_id.to_string(), channel_id: channel_id.to_string(), title: title.to_string(),
        published_at: now - age * 1000,
        updated_at: None,
        details: String::new(),
        view_count: views,
        is_short: false,
        // Dates here come from "3 days ago": these must never overwrite feed data.
        is_approximate: true,
        duration,
        is_members_only: Some(members_only),
    }
}

fn videos_page_lockup(item: &Object, channel_id: &str, now: i64) -> Option<FetchedVideo> {
    let metadata = item.get("metadata")?.get("lockupMetadataViewModel")?;
    let title = text_at(metadata, "/title/content").filter(|title| !title.is_empty())?;
    let video_id = item.get("contentId")?.as_str().filter(|id| is_video_id(id))?;
    if item.get("contentType").and_then(Value::as_str) != Some("LOCKUP_CONTENT_TYPE_VIDEO") { return None; }
    let (mut labels, mut texts, mut members_only) = (Vec::new(), Vec::new(), false);
    walk(metadata, &mut |key, value| {
        if key == "badgeViewModel" && value.get("badgeStyle").and_then(Value::as_str) == Some("BADGE_MEMBERS_ONLY") { members_only = true; }
        let Some(text) = value.get("text") else { return };
        if let Some(label) = value.get("accessibilityLabel").and_then(Value::as_str) { labels.push(label); }
        if let Some(content) = text.get("content").and_then(Value::as_str).filter(|content| !content.is_empty()) { texts.push(content); }
    });
    let age = labels.iter().chain(texts.iter()).find_map(|text| relative_age(text))?;
    let views = texts.iter().find_map(|text| compact_number(text));
    Some(page_video(video_id, channel_id, title, age, views, badge_duration(item), members_only, now))
}

fn videos_page_renderer(item: &Object, channel_id: &str, now: i64) -> Option<FetchedVideo> {
    let item_value = Value::Object(item.clone());
    let at = |path: &str| text_at(&item_value, path).filter(|text| !text.is_empty());
    let title = at("/title/runs/0/text").or_else(|| at("/title/simpleText"))?;
    let age = relative_age(at("/publishedTimeText/simpleText").unwrap_or(""))?;
    let video_id = item.get("videoId")?.as_str().filter(|id| is_video_id(id))?;
    let views = compact_number(at("/viewCountText/simpleText").unwrap_or(""));
    let duration = duration_text(at("/lengthText/simpleText").unwrap_or(""));
    let mut members_only = false;
    if let Some(badges) = item.get("badges") {
        walk(badges, &mut |key, value| {
            if key == "metadataBadgeRenderer" && value.get("style").and_then(Value::as_str) == Some("BADGE_STYLE_TYPE_MEMBERS_ONLY") { members_only = true; }
        });
    }
    Some(page_video(video_id, channel_id, title, age, views, duration, members_only, now))
}

/// The latest uploads from `/channel/<id>/videos`, in the feed's shape, or `None`
/// when the page isn't one. The Videos tab never lists Shorts.
pub fn parse_channel_videos_page(html: &str, channel_id: &str, now: i64) -> Option<Feed> {
    let json = initial_data(html)?;
    let (mut videos, mut seen) = (Vec::new(), HashSet::new());
    walk(&json, &mut |key, value| {
        let video = match key {
            "lockupViewModel" => videos_page_lockup(value, channel_id, now),
            "videoRenderer" => videos_page_renderer(value, channel_id, now),
            _ => None,
        };
        if let Some(video) = video {
            if seen.insert(video.video_id.clone()) { videos.push(video); }
        }
    });
    let metadata = |name: &str| text_at(&json, &format!("/metadata/channelMetadataRenderer/{name}")).filter(|text| !text.is_empty()).map(str::to_string);
    videos.truncate(30);
    Some(Feed { channel_id: Some(metadata("externalId").unwrap_or_else(|| channel_id.to_string())), title: metadata("title"), videos })
}

/// One page of a channel's Videos tab, newest first, and how to ask for the page
/// after it: YouTube's own token, and the version of its page the token came with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VideosPage {
    pub videos: Vec<FetchedVideo>,
    pub next: Option<String>,
    pub client_version: Option<String>,
}

/// The videos anywhere in `json`, and the token of the continuation item that ends
/// their list. A page has other continuations (the About panel's): only the one in
/// the array that holds the videos counts.
fn videos_and_next(json: &Value, channel_id: &str, now: i64) -> (Vec<FetchedVideo>, Option<String>) {
    let (mut videos, mut seen) = (Vec::new(), HashSet::new());
    walk(json, &mut |key, value| {
        let video = match key {
            "lockupViewModel" => videos_page_lockup(value, channel_id, now),
            "videoRenderer" => videos_page_renderer(value, channel_id, now),
            _ => None,
        };
        if let Some(video) = video {
            if seen.insert(video.video_id.clone()) { videos.push(video); }
        }
    });
    let mut next = None;
    visit_arrays(json, &mut |items| {
        if next.is_some() { return; }
        let holds_videos = items.iter().any(|item| item.get("richItemRenderer").is_some() || item.get("lockupViewModel").is_some() || item.get("videoRenderer").is_some() || item.get("gridVideoRenderer").is_some());
        if !holds_videos { return; }
        next = items.iter().find_map(|item| text_at(item, "/continuationItemRenderer/continuationEndpoint/continuationCommand/token")).filter(|token| !token.is_empty()).map(str::to_string);
    });
    (videos, next)
}

/// The first page of a channel's Videos tab, whole: for the channel's older videos,
/// where `parse_channel_videos_page` stops at what a refresh needs.
pub fn parse_videos_first_page(html: &str, channel_id: &str, now: i64) -> Option<VideosPage> {
    let json = initial_data(html)?;
    let (videos, next) = videos_and_next(&json, channel_id, now);
    Some(VideosPage { videos, next, client_version: first(&CLIENT_VERSION, html) })
}

/// The answer to asking for the page after one: more videos, maybe another token.
pub fn parse_videos_continuation(text: &str, channel_id: &str, now: i64) -> Option<VideosPage> {
    let json: Value = serde_json::from_str(text).ok().filter(Value::is_object)?;
    let (videos, next) = videos_and_next(&json, channel_id, now);
    Some(VideosPage { videos, next, client_version: None })
}

// ---- Playlist page

/// Why a playlist couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistPageError {
    /// A mix: YouTube shows it only beside a playing video.
    Unviewable,
    /// Private, deleted or mistyped.
    NotFound,
    /// Not a page this code understands.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistVideo {
    pub video_id: String,
    pub title: String,
    pub author_name: Option<String>,
    pub author_channel_id: Option<String>,
    pub duration: Option<f64>,
    /// Seconds since it was uploaded, as far as "3 days ago" says.
    pub approximate_age: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlaylistPage {
    pub title: Option<String>,
    pub owner_name: Option<String>,
    pub owner_channel_id: Option<String>,
    pub total_videos: Option<u64>,
    pub videos: Vec<PlaylistVideo>,
    /// Tokens for the next batch.
    pub continuations: Vec<String>,
    pub client_version: Option<String>,
}

fn visit_arrays<'a>(value: &'a Value, visit: &mut dyn FnMut(&'a Vec<Value>)) {
    match value {
        Value::Array(items) => {
            visit(items);
            for child in items { visit_arrays(child, visit); }
        }
        Value::Object(object) => for child in object.values() { visit_arrays(child, visit); },
        _ => {}
    }
}

fn playlist_lockup(item: &Object) -> Option<PlaylistVideo> {
    let metadata = item.get("metadata")?.get("lockupMetadataViewModel")?;
    let title = trimmed(text_at(metadata, "/title/content"))?;
    let video_id = item.get("contentId")?.as_str().filter(|id| is_video_id(id))?;
    if item.get("contentType").and_then(Value::as_str) != Some("LOCKUP_CONTENT_TYPE_VIDEO") { return None; }
    // The first metadata part is the uploader, linking to their channel; then views
    // and age, which accessibility labels spell out.
    let mut author: Option<(&str, &str)> = None;
    let mut labels = Vec::new();
    if let Some(parts) = metadata.get("metadata") {
        walk(parts, &mut |_, value| {
            let Some(text) = value.get("text").and_then(|text| text.get("content")).and_then(Value::as_str).filter(|text| !text.is_empty()) else { return };
            if let Some(label) = value.get("accessibilityLabel").and_then(Value::as_str) { labels.push(label); }
            labels.push(text);
            let Some(runs @ Value::Array(_)) = value.get("text").and_then(|text| text.get("commandRuns")) else { return };
            if author.is_some() { return; }
            // Only the first link in the part counts, whatever it points at.
            let mut browse: Option<Option<&str>> = None;
            walk(runs, &mut |key, inner| {
                if key == "browseEndpoint" && browse.is_none() { browse = Some(inner.get("browseId").and_then(Value::as_str)); }
            });
            if let Some(Some(id)) = browse {
                if is_channel_id(id) { author = Some((text, id)); }
            }
        });
    }
    Some(PlaylistVideo {
        video_id: video_id.to_string(), title,
        author_name: trimmed(author.map(|(name, _)| name)),
        author_channel_id: author.map(|(_, id)| id.to_string()),
        duration: badge_duration(item),
        approximate_age: labels.iter().find_map(|label| relative_age(label)),
    })
}

/// The array with the most video lockups is the list itself; its continuation item,
/// at the end, is the token for the next batch. Lockups elsewhere (a sidebar) and the
/// page's other tokens (sorting) are not.
fn playlist_batch(json: &Value) -> PlaylistPage {
    let (mut best, mut best_count): (Option<&Vec<Value>>, usize) = (None, 0);
    visit_arrays(json, &mut |array| {
        let count = array.iter().filter(|element| truthy(element.as_object().and_then(|object| object.get("lockupViewModel")))).count();
        if count > best_count { best = Some(array); best_count = count; }
    });
    let (mut videos, mut seen, mut tokens) = (Vec::new(), HashSet::new(), Vec::<String>::new());
    for element in best.map(Vec::as_slice).unwrap_or_default() {
        let Some(object) = element.as_object() else { continue };
        if truthy(object.get("lockupViewModel")) {
            if let Some(video) = object.get("lockupViewModel").and_then(Value::as_object).and_then(playlist_lockup) {
                if seen.insert(video.video_id.clone()) { videos.push(video); }
            }
        } else if truthy(object.get("continuationItemViewModel")) || truthy(object.get("continuationItemRenderer")) {
            walk(element, &mut |key, value| {
                if key == "continuationCommand" {
                    if let Some(token) = value.get("token").and_then(Value::as_str) {
                        if !tokens.iter().any(|known| known == token) { tokens.push(token.to_string()); }
                    }
                }
            });
        }
    }
    PlaylistPage { videos, continuations: tokens, ..PlaylistPage::default() }
}

fn runs_text(value: Option<&Value>) -> Option<String> {
    let value = value?;
    match value.get("runs") {
        Some(Value::Array(runs)) => Some(runs.iter().map(|run| run.get("text").and_then(Value::as_str).unwrap_or("")).collect()),
        _ => value.get("simpleText").and_then(Value::as_str).map(str::to_string),
    }
}

fn playlist_alert(json: &Value) -> Option<PlaylistPageError> {
    let texts: Vec<String> = json.get("alerts")?.as_array()?.iter().filter_map(|alert| {
        let renderer = [alert.get("alertRenderer"), alert.get("alertWithButtonRenderer")].into_iter().find(|renderer| truthy(*renderer)).flatten()?;
        runs_text(renderer.get("text")).filter(|text| !text.is_empty())
    }).collect();
    if texts.is_empty() { return None; }
    Some(if texts.iter().any(|text| text.to_lowercase().contains("unviewable")) { PlaylistPageError::Unviewable } else { PlaylistPageError::NotFound })
}

/// "113 videos", "1,234 videos", "No videos".
fn video_count(text: &str) -> Option<u64> {
    if text.to_lowercase().contains("no videos") { return Some(0); }
    let digits: String = LEADING_COUNT.find(text)?.as_str().chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn parse_playlist_page(html: &str) -> Result<PlaylistPage, PlaylistPageError> {
    let json = initial_data(html).ok_or(PlaylistPageError::Unreadable)?;
    let mut page = playlist_batch(&json);
    if page.videos.is_empty() {
        if let Some(refusal) = playlist_alert(&json) { return Err(refusal); }
    }
    page.title = trimmed(text_at(&json, "/metadata/playlistMetadataRenderer/title"));
    let mut primary: Option<&Object> = None;
    let (mut owner, mut owner_id): (Option<&str>, Option<&str>) = (None, None);
    walk(&json, &mut |key, value| {
        if key == "playlistSidebarPrimaryInfoRenderer" && primary.is_none() { primary = Some(value); }
        if key == "videoOwnerRenderer" && owner.is_none() {
            let run = value.get("title").and_then(|title| title.get("runs")).and_then(|runs| runs.get(0));
            owner = run.and_then(|run| run.get("text")).and_then(Value::as_str);
            owner_id = run.and_then(|run| run.pointer("/navigationEndpoint/browseEndpoint/browseId")).and_then(Value::as_str);
        }
    });
    page.owner_name = trimmed(owner);
    page.owner_channel_id = owner_id.filter(|id| is_channel_id(id)).map(str::to_string);
    if let Some(stat) = primary.and_then(|primary| primary.get("stats")).and_then(Value::as_array).and_then(|stats| stats.first()).filter(|stat| truthy(Some(stat))) {
        page.total_videos = video_count(&runs_text(Some(stat)).unwrap_or_default());
    }
    page.client_version = first(&CLIENT_VERSION, html);
    // An empty list that exists (all its videos deleted) is still a playlist.
    if page.videos.is_empty() && page.title.is_none() { return Err(PlaylistPageError::Unreadable); }
    Ok(page)
}

/// The answer to a continuation request: more videos, maybe another token.
pub fn parse_playlist_continuation(text: &str) -> Result<PlaylistPage, PlaylistPageError> {
    match serde_json::from_str::<Value>(text) {
        Ok(json @ Value::Object(_)) => Ok(playlist_batch(&json)),
        _ => Err(PlaylistPageError::Unreadable),
    }
}

/// A mix as its watch page lists it beside the video: the 25 or so videos YouTube made
/// up for this request. No playlist page, no count, no further batches.
pub fn parse_mix_page(html: &str) -> Result<PlaylistPage, PlaylistPageError> {
    let json = initial_data(html).ok_or(PlaylistPageError::Unreadable)?;
    let mut panel: Option<&Object> = None;
    walk(&json, &mut |key, value| {
        if key == "playlist" && panel.is_none() && value.get("playlistId").is_some_and(Value::is_string) && value.get("contents").is_some_and(Value::is_array) {
            panel = Some(value);
        }
    });
    let panel = panel.ok_or(PlaylistPageError::NotFound)?;
    let (mut videos, mut seen) = (Vec::new(), HashSet::new());
    for element in panel["contents"].as_array().into_iter().flatten() {
        let Some(item) = element.get("playlistPanelVideoRenderer").filter(|item| item.is_object()) else { continue };
        let at = |path: &str| text_at(item, path).filter(|text| !text.is_empty());
        let Some(title) = trimmed(at("/title/simpleText").or_else(|| at("/title/runs/0/text"))) else { continue };
        let Some(video_id) = item.get("videoId").and_then(Value::as_str).filter(|id| is_video_id(id)) else { continue };
        if !seen.insert(video_id) { continue; }
        // The long byline is the uploader alone; the short one can add views.
        let byline = [item.get("longBylineText"), item.get("shortBylineText")].into_iter().find(|byline| truthy(*byline)).flatten();
        let byline_text = |path: &str| byline.and_then(|byline| text_at(byline, path));
        videos.push(PlaylistVideo {
            video_id: video_id.to_string(), title,
            author_name: trimmed(byline_text("/runs/0/text")),
            author_channel_id: byline_text("/runs/0/navigationEndpoint/browseEndpoint/browseId").filter(|id| is_channel_id(id)).map(str::to_string),
            duration: duration_text(at("/lengthText/simpleText").unwrap_or("")),
            approximate_age: None,
        });
    }
    if videos.is_empty() { return Err(PlaylistPageError::NotFound); }
    let title = trimmed(panel.get("title").and_then(Value::as_str)).or_else(|| trimmed(panel.get("titleText").and_then(|title| title.get("simpleText")).and_then(Value::as_str)));
    Ok(PlaylistPage { title, videos, ..PlaylistPage::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// A video whose title hides the song: YouTube's Music card names it (fixture: a
    /// made-up page shaped as the real one, with a Gaming card before the Music card).
    #[test]
    fn the_watch_pages_music_card_names_the_song() {
        let named = |title: &str, artist: &str| Some(NamedSong { title: title.into(), artist: artist.into() });
        assert_eq!(named_song_from_watch_page(&fixture("music-card-watch-page.html")), named("Paper Lanterns", "The Harbor Lights"));
        let card = |title: &str, artist: &str, heading: &str| format!("var ytInitialData = {};</script>", serde_json::json!({ "items": [{ "horizontalCardListRenderer": {
            "header": { "richListHeaderRenderer": { "title": { "simpleText": heading } } }, "cards": [{ "videoAttributeViewModel": { "title": title, "subtitle": artist } }] } }] }));
        // As the card shows it: tidying the recording's name is the lyrics rules' job.
        assert_eq!(named_song_from_watch_page(&card("Paper Lanterns (7\" Mix)", " The Harbor Lights ", "Music")), named("Paper Lanterns (7\" Mix)", "The Harbor Lights"));
        // Only a card headed "Music", with a song and an artist.
        assert_eq!(named_song_from_watch_page(&card("Lantern Quest", "2011", "Gaming")), None);
        assert_eq!(named_song_from_watch_page(&card("", "The Harbor Lights", "Music")), None);
        assert_eq!(named_song_from_watch_page(&card("Paper Lanterns", " ", "Music")), None);
        assert_eq!(named_song_from_watch_page("<html>consent wall</html>"), None);
        // A video YouTube names no song for.
        assert_eq!(named_song_from_watch_page(&fixture("watch-page.html")), None);
    }

    #[test]
    fn channel_and_watch_pages() {
        let channel = parse_channel_page(&fixture("channel-page.html"));
        assert!(is_channel_id(channel.channel_id.as_deref().unwrap()));
        assert!(channel.title.is_some());
        if let Some(avatar) = &channel.avatar_url { assert!(!avatar.contains("=s900")); }
        assert_eq!(channel.handle.as_deref(), Some("@LinusTechTips"));
        assert_eq!(parse_channel_page("<html>no handle</html>").handle, None);
        assert_eq!(parse_channel_page("\"externalId\":\"UCXuqSBlHAE6Xw-yeJA0Tunw\"").channel_id.as_deref(), Some("UCXuqSBlHAE6Xw-yeJA0Tunw"));
        // A featured channel's plain "channelId" is never taken for the page's own.
        assert_eq!(parse_channel_page("\"channelId\":\"UCXuqSBlHAE6Xw-yeJA0Tunw\"").channel_id, None);
        assert_eq!(resized_avatar("https://yt3.ggpht.com/abc=s900-c-k", 176), "https://yt3.ggpht.com/abc=s176-c-k");

        let watch = fixture("watch-page.html");
        assert!(is_channel_id(&channel_id_from_watch_page(&watch).unwrap()));
        let video = parse_watch_page(&watch).unwrap();
        assert!(is_video_id(&video.video_id) && !video.title.is_empty());
        assert!(description_from_watch_page(&watch).is_some());
        assert!(!is_members_only_watch_page(&watch));
        assert!(is_members_only_watch_page(&fixture("members-watch-page.html")));

        // Braces and quotes inside the title don't end the object early.
        let tricky = r#"x "videoDetails":{"videoId":"CpD0CIuIlR8","title":" A } \" { title ","lengthSeconds":"194","channelId":"nope","author":"  "} tail"#;
        assert_eq!(parse_watch_page(tricky), Some(WatchVideo { video_id: "CpD0CIuIlR8".into(), title: "A } \" { title".into(), author_name: None, author_channel_id: None, duration: Some(194.0) }));
        assert_eq!(parse_watch_page(r#""videoDetails":{"videoId":"CpD0CIuIlR8","title":"cut"#), None);
        assert_eq!(parse_watch_page(r#""videoDetails":{"videoId":"bad","title":"t"}"#), None);
        assert_eq!(parse_watch_page("nothing"), None);
        assert_eq!(description_from_watch_page(r#""shortDescription":"Line\n\"two\" ä""#).as_deref(), Some("Line\n\"two\" ä"));
        assert_eq!(description_from_watch_page(r#""shortDescription":"  ""#), None);
    }

    #[test]
    fn the_videos_page_stands_in_for_the_feed() {
        let now = 1_793_491_200_000; // 2026-11-01
        let parsed = parse_channel_videos_page(&fixture("videos-page.html"), "UCXuqSBlHAE6Xw-yeJA0Tunw", now).unwrap();
        assert!(!parsed.videos.is_empty() && parsed.videos.len() <= 30);
        for video in &parsed.videos {
            assert!(is_video_id(&video.video_id));
            assert!(video.is_approximate);
            assert!(video.published_at <= now);
            assert_eq!(video.details, "");
        }
        assert!(parsed.videos.iter().any(|video| video.duration.is_some_and(|seconds| seconds > 0.0)));
        assert_eq!(parse_channel_videos_page("<html></html>", "UCXuqSBlHAE6Xw-yeJA0Tunw", now), None);

        // The older renderer, a members-only badge, a repeat, and one without an age.
        let page = r#"<script>var ytInitialData = {"contents":[
            {"videoRenderer":{"videoId":"AAAAAAAAAA1","title":{"runs":[{"text":"Old shape"}]},"publishedTimeText":{"simpleText":"Streamed 2 days ago"},
              "viewCountText":{"simpleText":"1,234 views"},"lengthText":{"simpleText":"1:02:03"},"badges":[{"metadataBadgeRenderer":{"style":"BADGE_STYLE_TYPE_MEMBERS_ONLY"}}]}},
            {"videoRenderer":{"videoId":"AAAAAAAAAA1","title":{"simpleText":"Again"},"publishedTimeText":{"simpleText":"1 day ago"}}},
            {"videoRenderer":{"videoId":"AAAAAAAAAA2","title":{"simpleText":"No age"}}}],
            "metadata":{"channelMetadataRenderer":{"externalId":"UCabcdefghijklmnopqrstuv","title":"The Channel"}}};</script>"#;
        let parsed = parse_channel_videos_page(page, "UCXuqSBlHAE6Xw-yeJA0Tunw", now).unwrap();
        assert_eq!((parsed.channel_id.as_deref(), parsed.title.as_deref()), (Some("UCabcdefghijklmnopqrstuv"), Some("The Channel")));
        assert_eq!(parsed.videos.len(), 1);
        let video = &parsed.videos[0];
        assert_eq!((video.title.as_str(), video.published_at, video.view_count, video.duration, video.is_members_only),
            ("Old shape", now - 2 * 86_400_000, Some(1234), Some(3723.0), Some(true)));
    }

    /// A channel's older videos, a page at a time (fixtures: made-up pages shaped as the
    /// real ones, read 12 December 2026: a grid of videos ending in a continuation
    /// item, another continuation in the header, and the answers to asking for more).
    #[test]
    fn a_channels_videos_are_read_a_page_at_a_time() {
        let now = 1_797_066_000_000;
        let ids = |page: &VideosPage| page.videos.iter().map(|video| video.video_id.clone()).collect::<Vec<_>>();
        let first = parse_videos_first_page(&fixture("videos-page-with-more.html"), "UCaaaaaaaaaaaaaaaaaaaaaa", now).unwrap();
        assert_eq!(ids(&first), ["older1_____", "older2_____", "older3_____"]);
        // The grid's own continuation, not the About panel's; and the page's version to ask with.
        assert_eq!((first.next.as_deref(), first.client_version.as_deref()), (Some("token-for-page-two"), Some("2.20261210.10.00")));
        let video = &first.videos[2];
        assert_eq!((video.title.as_str(), video.channel_id.as_str(), video.is_approximate, video.view_count), ("Older upload 3", "UCaaaaaaaaaaaaaaaaaaaaaa", true, Some(3000)));
        assert!(video.published_at < now - 2 * 365 * 86_400_000 && video.duration.is_some());
        let second = parse_videos_continuation(&fixture("videos-continuation.json"), "UCaaaaaaaaaaaaaaaaaaaaaa", now).unwrap();
        assert_eq!((ids(&second), second.next.as_deref()), (vec!["older4_____".to_string(), "older5_____".to_string()], Some("token-for-page-three")));
        // The last page has no continuation: nothing more to ask for.
        let last = parse_videos_continuation(&fixture("videos-continuation-last.json"), "UCaaaaaaaaaaaaaaaaaaaaaa", now).unwrap();
        assert_eq!((ids(&last), last.next), (vec!["older6_____".to_string()], None));
        // Not a page, not an answer.
        assert_eq!(parse_videos_first_page("<html>consent wall</html>", "UCaaaaaaaaaaaaaaaaaaaaaa", now), None);
        assert_eq!(parse_videos_continuation("not json", "UCaaaaaaaaaaaaaaaaaaaaaa", now), None);
        assert_eq!(parse_videos_continuation("[1,2]", "UCaaaaaaaaaaaaaaaaaaaaaa", now), None);
        // A page with no videos has nothing to continue either.
        assert_eq!(parse_videos_continuation("{}", "UCaaaaaaaaaaaaaaaaaaaaaa", now), Some(VideosPage::default()));
        // The real, trimmed first page still reads.
        assert!(!parse_videos_first_page(&fixture("videos-page.html"), "UCXuqSBlHAE6Xw-yeJA0Tunw", now).unwrap().videos.is_empty());
    }

    #[test]
    fn small_text_formats() {
        assert_eq!(relative_age("11 hours ago"), Some(11 * 3600));
        assert_eq!(relative_age("Streamed 2 days ago"), Some(2 * 86_400));
        assert_eq!(relative_age("1 month ago"), Some(2_629_800));
        assert_eq!(relative_age("3mo ago"), Some(3 * 2_629_800));
        assert_eq!(relative_age("9y ago"), Some(9 * 31_557_600));
        assert_eq!(relative_age("5 MINUTES AGO"), Some(300));
        assert_eq!(relative_age("11 hours"), None);
        assert_eq!(relative_age("ago"), None);
        assert_eq!(compact_number("18K"), Some(18_000));
        assert_eq!(compact_number("1.2M views"), Some(1_200_000));
        assert_eq!(compact_number("934 views"), Some(934));
        assert_eq!(compact_number("2B"), Some(2_000_000_000));
        assert_eq!(compact_number("11h ago"), None);
        assert_eq!(compact_number(""), None);
        assert_eq!(duration_text("14:38"), Some(878.0));
        assert_eq!(duration_text("1:02:03"), Some(3723.0));
        assert_eq!(duration_text("LIVE"), None);
        assert_eq!(duration_text("12"), None);
        assert_eq!(duration_text("1::3"), None);
        assert_eq!(duration_text("1:2:3:4"), None);
    }

    #[test]
    fn playlist_page_its_continuation_and_what_youtube_refuses() {
        let page = parse_playlist_page(&fixture("playlist-page.html")).unwrap();
        assert!(page.title.is_some());
        // The fixture is the iOS app's, trimmed to three videos of a list stating 113.
        assert_eq!(page.videos.len(), 3);
        assert_eq!(page.total_videos, Some(113));
        assert_eq!(page.continuations.len(), 1);
        assert_eq!(page.videos.iter().map(|video| &video.video_id).collect::<HashSet<_>>().len(), 3);
        assert!(page.videos.iter().any(|video| video.author_name.is_some() && video.author_channel_id.is_some()));
        assert!(page.videos.iter().any(|video| video.duration.is_some_and(|seconds| seconds > 0.0)));
        assert!(page.client_version.is_some());

        let more = parse_playlist_continuation(&fixture("playlist-continuation.json")).unwrap();
        assert!(!more.videos.is_empty());
        assert_eq!(parse_playlist_continuation("not json"), Err(PlaylistPageError::Unreadable));
        assert_eq!(parse_playlist_continuation("[1,2]"), Err(PlaylistPageError::Unreadable));

        assert_eq!(parse_playlist_page(&fixture("playlist-mix.html")), Err(PlaylistPageError::Unviewable));
        assert_eq!(parse_playlist_page(&fixture("playlist-bogus.html")), Err(PlaylistPageError::NotFound));
        assert_eq!(parse_playlist_page("<html></html>"), Err(PlaylistPageError::Unreadable));
        // A list that exists with every video deleted is still a playlist.
        let empty = r#"<script>var ytInitialData = {"metadata":{"playlistMetadataRenderer":{"title":"Gone"}},
            "sidebar":{"playlistSidebarPrimaryInfoRenderer":{"stats":[{"simpleText":"No videos"}]}}};</script>"#;
        let page = parse_playlist_page(empty).unwrap();
        assert_eq!((page.title.as_deref(), page.total_videos, page.videos.len()), (Some("Gone"), Some(0), 0));
        assert_eq!(video_count("1,234 videos"), Some(1234));
        assert_eq!(video_count("videos"), None);
    }

    #[test]
    fn a_mix_is_read_from_its_watch_page() {
        let mix = parse_mix_page(&fixture("mix-watch-page.html")).unwrap();
        assert_eq!(mix.videos.len(), 4);
        assert_eq!(mix.title.as_deref(), Some("Mix - Die Toten Hosen"));
        assert!(mix.videos.iter().all(|video| is_video_id(&video.video_id) && !video.title.is_empty()));
        assert!(mix.continuations.is_empty());
        assert_eq!(parse_mix_page(&fixture("playlist-page.html")), Err(PlaylistPageError::NotFound));
        assert_eq!(parse_mix_page("<html></html>"), Err(PlaylistPageError::Unreadable));
    }
}
