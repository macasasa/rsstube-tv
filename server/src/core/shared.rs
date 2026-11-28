//! A playlist sent from one RSSTube to another, iPhone and iPad included: everything
//! travels in the link itself (`https://myhappy.work/rsstube/playlist/#v=1&d=…`), so
//! receiving it needs no server and no account. `d` is JSON, raw-deflated and
//! base64url-encoded. The format is the iOS app's; all of them must read each
//! other's links.
//!
//! A link is read as a stranger's text: only up to MAX_LINK, inflated only up to
//! MAX_PAYLOAD, and every ID in it is checked.

use std::collections::HashSet;
use std::io::{Read, Write};

use base64::Engine;
use serde::Serialize;
use serde_json::Value;

use super::ids::{is_channel_id, is_video_id};

pub const MAX_VIDEOS: usize = 500;
const MAX_LINK: usize = 200_000;
const MAX_PAYLOAD: u64 = 1_000_000;
const MAX_TEXT: usize = 300;
const WEB_PAGE: &str = "https://myhappy.work/rsstube/playlist/";
const STARTS: [&str; 3] = ["rsstube://playlist", "myhappy.work/rsstube/playlist", "www.myhappy.work/rsstube/playlist"];

#[derive(Debug, Clone, PartialEq)]
pub struct SharedVideo {
    pub video_id: String,
    pub title: String,
    pub author_name: Option<String>,
    pub author_channel_id: Option<String>,
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharedPlaylist {
    pub title: String,
    /// "videos" or "music".
    pub is_music: bool,
    /// The YouTube playlist it follows, when it follows one.
    pub list_id: Option<String>,
    pub videos: Vec<SharedVideo>,
}

/// Text that is meant as one of these links, read or not: a damaged one is told
/// apart from "Not a YouTube link".
pub fn is_link(text: &str) -> bool {
    let lowered = text.trim().to_lowercase();
    let lowered = lowered.strip_prefix("https://").or_else(|| lowered.strip_prefix("http://")).unwrap_or(&lowered);
    STARTS.iter().any(|start| lowered.starts_with(start))
}

/// Trimmed, single-line and not endless; `None` when nothing is left.
fn clean(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let line = text.split('\n').map(|part| part.strip_suffix('\r').unwrap_or(part)).collect::<Vec<_>>().join(" ");
    let line = line.trim();
    (!line.is_empty()).then(|| line.chars().take(MAX_TEXT).collect())
}

/// Only a list that can be followed: a mix or an account's list never is.
fn followable_list_id(value: Option<&Value>) -> Option<String> {
    let id = value?.as_str()?;
    let fits = (10..=64).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    (fits && !id.starts_with("RD") && !id.starts_with("UU")).then(|| id.to_string())
}

/// The link's `v` and `d`: in the fragment of the web form, in the query of the
/// app scheme's.
fn parameters(link: &str) -> Option<Vec<(String, String)>> {
    let encoded = if link.to_lowercase().starts_with("rsstube://") {
        link.split_once('?').map(|(_, query)| query).unwrap_or("")
    } else {
        link.split_once('#')?.1
    };
    Some(url::form_urlencoded::parse(encoded.as_bytes()).into_owned().collect())
}

/// The playlist a link carries, or `None` when the text isn't such a link, is
/// damaged, or names no usable video.
pub fn read(text: &str) -> Option<SharedPlaylist> {
    let link = text.trim();
    if !is_link(link) || link.len() > MAX_LINK { return None; }
    let parameters = parameters(link)?;
    let get = |name: &str| parameters.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
    if get("v") != Some("1") { return None; }
    let data = get("d").filter(|data| !data.is_empty())?;

    // Either base64 alphabet, padded or not: the iOS app and browsers differ.
    let cleaned: String = data.chars().filter_map(|character| match character {
        '+' => Some('-'),
        '/' => Some('_'),
        'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' => Some(character),
        _ => None,
    }).collect();
    let engine = base64::engine::GeneralPurpose::new(&base64::alphabet::URL_SAFE,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true));
    let deflated = engine.decode(cleaned).ok()?;
    // Reading one byte past the limit makes a crafted link fail instead of allocating.
    let mut json = Vec::new();
    flate2::read::DeflateDecoder::new(deflated.as_slice()).take(MAX_PAYLOAD + 1).read_to_end(&mut json).ok()?;
    if json.len() as u64 > MAX_PAYLOAD { return None; }
    let payload: Value = serde_json::from_slice(&json).ok()?;

    let mut seen = HashSet::new();
    let mut videos = Vec::new();
    for item in payload.get("v")?.as_array()? {
        let Some(id) = item.get("i").and_then(Value::as_str) else { continue };
        if !is_video_id(id) || !seen.insert(id.to_string()) { continue; }
        let channel = item.get("c").and_then(Value::as_str).filter(|channel| is_channel_id(channel)).map(str::to_string);
        let duration = item.get("d").and_then(Value::as_f64).filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < 1_000_000.0);
        videos.push(SharedVideo {
            video_id: id.to_string(),
            title: clean(item.get("t")).unwrap_or_default(),
            author_name: clean(item.get("a")),
            author_channel_id: channel,
            duration,
        });
    }
    if videos.is_empty() { return None; }
    videos.truncate(MAX_VIDEOS);
    Some(SharedPlaylist {
        title: clean(payload.get("t")).unwrap_or_default(),
        is_music: payload.get("k").and_then(Value::as_str) == Some("music"),
        list_id: followable_list_id(payload.get("l")),
        videos,
    })
}

// The payload, with the short keys and the key order the iOS app writes.
#[derive(Serialize)]
struct Payload<'a> {
    t: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    k: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    l: Option<&'a str>,
    v: Vec<Item<'a>>,
}

#[derive(Serialize)]
struct Item<'a> {
    i: &'a str,
    t: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    a: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    c: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    d: Option<i64>,
}

fn link_for(playlist: &SharedPlaylist, count: usize) -> Option<String> {
    let items: Vec<Item> = playlist.videos.iter().take(count).map(|video| Item {
        i: &video.video_id,
        t: &video.title,
        a: video.author_name.as_deref().filter(|name| !name.is_empty()),
        c: video.author_channel_id.as_deref().filter(|id| !id.is_empty()),
        d: video.duration.filter(|seconds| *seconds != 0.0 && !seconds.is_nan()).map(|seconds| seconds.round() as i64),
    }).collect();
    if items.is_empty() { return None; }
    let payload = Payload { t: &playlist.title, k: playlist.is_music.then_some("music"), l: playlist.list_id.as_deref().filter(|id| !id.is_empty()), v: items };
    let json = serde_json::to_vec(&payload).ok()?;
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&json).ok()?;
    let deflated = encoder.finish().ok()?;
    Some(format!("{WEB_PAGE}#v=1&d={}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(deflated)))
}

/// The link and how many videos, from the first, it carries. Fewer than MAX_VIDEOS
/// when long titles would make a link no RSSTube accepts.
pub fn write(playlist: &SharedPlaylist) -> Option<(String, usize)> {
    let mut count = playlist.videos.len().min(MAX_VIDEOS);
    while count > 0 {
        let link = link_for(playlist, count)?;
        if link.len() <= MAX_LINK { return Some((link, count)); }
        // Proportionally fewer, with a twentieth to spare, and always at least one fewer.
        let fewer = (count as f64 * MAX_LINK as f64 / link.len() as f64 * 19.0 / 20.0).floor() as usize;
        count = (count - 1).min(fewer);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str, title: &str) -> SharedVideo {
        SharedVideo { video_id: id.into(), title: title.into(), author_name: None, author_channel_id: None, duration: None }
    }

    #[test]
    fn a_shared_playlist_round_trips_and_reads_the_ios_forms() {
        let playlist = SharedPlaylist {
            title: "Road Trip".into(), is_music: true, list_id: Some("PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr".into()),
            videos: vec![
                SharedVideo { video_id: "CpD0CIuIlR8".into(), title: "Tonttukaruselli".into(), author_name: Some("Someone".into()),
                    author_channel_id: Some("UCGy7SkBjcIAgTiwkXEtPnYg".into()), duration: Some(194.0) },
                video("kM7a7rajhJQ", "Zweites — ünïcode 日本"),
            ],
        };
        let (link, count) = write(&playlist).unwrap();
        assert_eq!(count, 2);
        assert!(link.starts_with("https://myhappy.work/rsstube/playlist/#v=1&d="));
        assert_eq!(read(&link), Some(playlist.clone()));
        // The app scheme's form carries the same parameters in its query.
        assert_eq!(read(&format!("rsstube://playlist?{}", link.split_once('#').unwrap().1)), Some(playlist.clone()));
        // Damaged: still meant as one of these links, but not read.
        let damaged = &link[..link.len() - 20];
        assert!(is_link(damaged));
        assert_eq!(read(damaged), None);
        assert_eq!(read("https://example.com/rsstube/playlist/#v=1&d=abc"), None);
        assert_eq!(read("https://myhappy.work/rsstube/playlist/#v=2&d=abc"), None);
        assert_eq!(read("https://myhappy.work/rsstube/playlist/"), None);
        assert!(is_link("  HTTP://WWW.MyHappy.work/rsstube/playlist/#x"));
        assert!(!is_link("https://youtu.be/CpD0CIuIlR8"));
        // A mix is never followed, and a title is one line.
        let odd = SharedPlaylist { title: "x".into(), is_music: false, list_id: Some("RDEMhmb8DugJKooMDZh4c1I59g".into()), videos: vec![video("CpD0CIuIlR8", "a\r\nb")] };
        let read_back = read(&write(&odd).unwrap().0).unwrap();
        assert_eq!(read_back.list_id, None);
        assert_eq!(read_back.videos[0].title, "a b");
        assert_eq!(write(&SharedPlaylist { title: "empty".into(), is_music: false, list_id: None, videos: vec![] }), None);
    }

    /// A link exactly as the JavaScript app writes it (Node's zlib, padded base64
    /// stripped), so the two are known to read each other.
    #[test]
    fn reads_a_link_written_by_the_javascript_app() {
        let link = include_str!("../../tests/fixtures/shared-link-from-js.txt");
        let playlist = read(link).expect("the JavaScript app's link");
        assert_eq!(playlist.title, "Road Trip");
        assert!(playlist.is_music);
        assert_eq!(playlist.list_id.as_deref(), Some("PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr"));
        assert_eq!(playlist.videos.len(), 2);
        assert_eq!(playlist.videos[0].duration, Some(194.0));
        assert_eq!(playlist.videos[1].title, "Zweites — ünïcode 日本");
    }

    #[test]
    fn bad_entries_are_dropped_not_trusted() {
        let json = br#"{"t":"  T  ","l":"WL","v":[{"i":"short"},{"i":"CpD0CIuIlR8","t":5,"c":"nope","d":-3},{"i":"CpD0CIuIlR8","t":"twice"},{"i":"kM7a7rajhJQ","d":12.5},"x",null]}"#;
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(json).unwrap();
        // Padded, standard alphabet: the form a browser's btoa gives.
        let data = base64::engine::general_purpose::STANDARD.encode(encoder.finish().unwrap());
        let playlist = read(&format!("https://myhappy.work/rsstube/playlist/#v=1&d={}", data.replace('+', "%2B"))).unwrap();
        assert_eq!(playlist.title, "T");
        assert_eq!(playlist.list_id, None);
        assert_eq!(playlist.videos, vec![video("CpD0CIuIlR8", ""), SharedVideo { duration: Some(12.5), ..video("kM7a7rajhJQ", "") }]);
    }

    #[test]
    fn a_link_stays_under_the_length_every_rsstube_reads_and_a_bomb_is_refused() {
        // Titles that don't compress, so the length limit is what decides.
        let mut seed = 0x2545F4914F6CDD1Du64;
        let videos: Vec<SharedVideo> = (0..700).map(|index| {
            let noise: String = (0..180).map(|_| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; char::from_u32(0x4E00 + (seed % 5000) as u32).unwrap() }).collect();
            video(&format!("{:x<11}", format!("v{index}")), &noise)
        }).collect();
        let (link, count) = write(&SharedPlaylist { title: "Long".into(), is_music: false, list_id: None, videos }).unwrap();
        assert!(link.len() <= 200_000);
        assert!(count > 0 && count < 500);
        assert_eq!(read(&link).unwrap().videos.len(), count);

        // Two megabytes of zeros deflate to a couple of kilobytes: refused, not inflated.
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(&vec![b' '; 2_000_000]).unwrap();
        let bomb = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(encoder.finish().unwrap());
        assert_eq!(read(&format!("https://myhappy.work/rsstube/playlist/#v=1&d={bomb}")), None);
    }
}
