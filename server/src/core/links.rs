//! What a link can add. Every way a link reaches the server (typed, pasted, sent
//! from a phone) is read by `classify`, so the same link always gets the same question.

use url::Url;

use super::ids::{channel_id_from_uploads_playlist, is_channel_id, is_handle, is_list_id, is_video_id};
use super::shared::{self, SharedPlaylist};
use super::text::encode_uri_component;

const HOSTS: [&str; 7] = ["youtube.com", "www.youtube.com", "m.youtube.com", "music.youtube.com",
    "youtube-nocookie.com", "www.youtube-nocookie.com", "youtu.be"];

/// Paths that look like custom channel URLs (`youtube.com/<name>`) but aren't.
const RESERVED: [&str; 34] = ["feed", "results", "playlist", "watch", "shorts", "live", "embed", "channel", "c", "user",
    "feeds", "about", "account", "premium", "gaming", "music", "kids", "t", "redirect", "hashtag",
    "signin", "logout", "upload", "post", "source", "v", "e", "attribution_link", "oembed",
    "clip", "show", "podcasts", "browse", "trending"];

/// What was typed, reduced to what has to be looked up next.
#[derive(Debug, Clone, PartialEq)]
pub enum ChannelInput {
    ChannelID(String),
    /// A channel page to read the ID from.
    Page(String),
    /// A video, whose uploader is the channel.
    Video(String),
}

/// A list's kind decides what can be done with it. A mix (`RD…`) is made up anew for
/// each viewer, so it can be saved but never followed; `WL`, `LL`, `LM` belong to a
/// signed-in account and can't be read at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind { Playlist, Mix, Personal }

#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistLink {
    pub list_id: String,
    pub video_id: Option<String>,
    pub kind: ListKind,
}

/// The one classification of a link.
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    Channel,
    Video { video_id: String, list: Option<PlaylistLink> },
    Playlist { list: PlaylistLink },
    Shared(SharedPlaylist),
}

struct Parsed { host: String, parts: Vec<String>, url: Url }

impl Parsed {
    fn query(&self, name: &str) -> Option<String> {
        self.url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    }
}

fn to_url(text: &str) -> Option<Parsed> {
    let url = if text.contains("://") { Url::parse(text) } else { Url::parse(&format!("https://{text}")) }.ok()?;
    let host = url.host_str()?.to_lowercase();
    let parts = url.path().split('/').filter(|part| !part.is_empty()).map(|part| {
        // A part that isn't valid once decoded stays as it was written.
        percent_encoding::percent_decode_str(part).decode_utf8().map(|decoded| decoded.into_owned()).unwrap_or_else(|_| part.to_string())
    }).collect();
    Some(Parsed { host, parts, url })
}

fn handle_page(handle: &str) -> ChannelInput {
    ChannelInput::Page(format!("https://www.youtube.com/@{}", encode_uri_component(handle)))
}

pub fn parse_channel_input(input: &str) -> Option<ChannelInput> {
    let text = input.trim();
    if text.is_empty() { return None; }
    if is_channel_id(text) { return Some(ChannelInput::ChannelID(text.to_string())); }
    if let Some(handle) = text.strip_prefix('@') {
        if is_handle(handle) { return Some(handle_page(handle)); }
    }

    let parsed = to_url(text)?;
    if !HOSTS.contains(&parsed.host.as_str()) { return None; }
    let part = |index: usize| parsed.parts.get(index).map(String::as_str);

    if parsed.host == "youtu.be" {
        return part(0).filter(|id| is_video_id(id)).map(|id| ChannelInput::Video(id.to_string()));
    }
    let first = part(0)?;
    let video = |id: Option<&str>| id.filter(|id| is_video_id(id)).map(|id| ChannelInput::Video(id.to_string()));
    match first {
        "channel" => part(1).filter(|id| is_channel_id(id)).map(|id| ChannelInput::ChannelID(id.to_string())),
        "feeds" => {
            if let Some(id) = parsed.query("channel_id").filter(|id| is_channel_id(id)) { return Some(ChannelInput::ChannelID(id)); }
            parsed.query("playlist_id").and_then(|list| channel_id_from_uploads_playlist(&list)).map(ChannelInput::ChannelID)
        }
        "watch" => video(parsed.query("v").as_deref()),
        "shorts" | "live" | "embed" | "v" | "e" => video(part(1)),
        "c" | "user" => part(1).map(|name| ChannelInput::Page(format!("https://www.youtube.com/{first}/{}", encode_uri_component(name)))),
        "playlist" => parsed.query("list").and_then(|list| channel_id_from_uploads_playlist(&list)).map(ChannelInput::ChannelID),
        _ => {
            if let Some(handle) = first.strip_prefix('@') {
                if is_handle(handle) { return Some(handle_page(handle)); }
            }
            if parsed.parts.len() > 2 || RESERVED.contains(&first.to_lowercase().as_str()) { return None; }
            Some(ChannelInput::Page(format!("https://www.youtube.com/{}", encode_uri_component(first))))
        }
    }
}

pub fn list_kind(list_id: &str) -> ListKind {
    if list_id.starts_with("RD") { ListKind::Mix }
    else if ["WL", "LL", "LM"].contains(&list_id) { ListKind::Personal }
    else { ListKind::Playlist }
}

/// Only `list=` matters; a channel's uploads list (`UU…`) is the channel itself,
/// which `parse_channel_input` handles.
pub fn parse_playlist_link(input: &str) -> Option<PlaylistLink> {
    let text = input.trim();
    if text.is_empty() { return None; }
    // A bare ID, only with the unambiguous prefixes: "LL" is more likely a typo.
    if is_list_id(text) && (text.starts_with("PL") || text.starts_with("OLAK5uy_")) {
        return Some(PlaylistLink { list_id: text.to_string(), video_id: None, kind: ListKind::Playlist });
    }
    let parsed = to_url(text)?;
    if !HOSTS.contains(&parsed.host.as_str()) { return None; }
    let list = parsed.query("list")?;
    if !is_list_id(&list) || channel_id_from_uploads_playlist(&list).is_some() { return None; }

    let part = |index: usize| parsed.parts.get(index).cloned();
    let first = part(0);
    let video_id = if parsed.host == "youtu.be" {
        first
    } else {
        match first.as_deref() {
            Some("watch") => parsed.query("v"),
            // `embed/videoseries?list=` is the whole list, with no video.
            Some("shorts" | "live" | "embed" | "v") if parsed.parts.len() > 1 => part(1).filter(|id| id != "videoseries"),
            Some("playlist") => None,
            _ => return None,
        }
    };
    Some(PlaylistLink { kind: list_kind(&list), list_id: list, video_id: video_id.filter(|id| is_video_id(id)) })
}

pub fn is_from_youtube_music(input: &str) -> bool {
    to_url(input.trim()).is_some_and(|parsed| parsed.host == "music.youtube.com")
}

pub fn classify(text: &str) -> Option<Link> {
    if let Some(playlist) = shared::read(text) { return Some(Link::Shared(playlist)); }
    if let Some(list) = parse_playlist_link(text) {
        return Some(match list.video_id.clone() {
            Some(video_id) => Link::Video { video_id, list: Some(list) },
            None => Link::Playlist { list },
        });
    }
    Some(match parse_channel_input(text)? {
        ChannelInput::Video(video_id) => Link::Video { video_id, list: None },
        _ => Link::Channel,
    })
}

/// YouTube's EU consent page wraps the real one in `continue=`.
fn unwrap_consent(text: &str) -> String {
    if let Some(parsed) = to_url(text) {
        if parsed.host == "consent.youtube.com" {
            if let Some(real) = parsed.query("continue").filter(|real| !real.is_empty()) { return real; }
        }
    }
    text.to_string()
}

fn has_dot(text: &str) -> bool { text.contains('.') || text.contains('/') }

fn bare(word: &str) -> &str {
    word.trim_end_matches([')', '>', ']', '.', ',', ';', '!']).trim_start_matches(['(', '<', '['])
}

/// The link in what arrived: the text itself, or the first link inside other words
/// ("Look at this https://youtu.be/… nice"). `allow_bare` is for the Add field only:
/// elsewhere a word without a dot (`@handle`, an ID) isn't taken for a link.
pub fn find_link(input: &str, allow_bare: bool) -> Option<String> {
    let text = unwrap_consent(input.trim());
    if text.is_empty() { return None; }
    if shared::is_link(&text) { return Some(text); }
    let is_one_word = !text.chars().any(char::is_whitespace);
    if (allow_bare || has_dot(&text)) && is_one_word && classify(&text).is_some() { return Some(text); }
    for token in text.split_whitespace() {
        let candidate = unwrap_consent(bare(token));
        if has_dot(&candidate) && (shared::is_link(&candidate) || classify(&candidate).is_some()) { return Some(candidate); }
    }
    None
}

const MAX_LINKS: usize = 50;

/// Every link in a longer text (what a phone sends: a few lines, each a link or
/// links among words), in order, each once, and how many lines held none. A line
/// that is a single word is read like the Add field, so a bare @name counts.
pub fn find_links(input: &str) -> (Vec<String>, usize) {
    let mut found: Vec<String> = Vec::new();
    let mut unread = 0;
    for line in input.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() { continue; }
        let links: Vec<String> = words.iter().filter_map(|word| find_link(bare(word), words.len() == 1)).collect();
        if links.is_empty() { unread += 1; }
        for link in links {
            if !found.contains(&link) && found.len() < MAX_LINKS { found.push(link); }
        }
    }
    (found, unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> Option<&'static str> {
        classify(text).map(|link| match link {
            Link::Channel => "channel", Link::Video { .. } => "video", Link::Playlist { .. } => "playlist", Link::Shared(_) => "shared",
        })
    }
    fn list_of(text: &str) -> Option<PlaylistLink> {
        match classify(text)? { Link::Video { list, .. } => list, Link::Playlist { list } => Some(list), _ => None }
    }

    // The test list of the iOS app's docs/LINKS.md: the same link, the same question.
    #[test]
    fn every_link_form_is_classified_as_documented() {
        for text in [
            "https://m.youtube.com/watch?v=CpD0CIuIlR8&pp=ygUUVG9udHR1a2FydXNlbGxpIDIwMTc%3D&ra=m",
            "https://youtu.be/CpD0CIuIlR8?si=abc", "youtube.com/shorts/CpD0CIuIlR8", "https://www.youtube.com/live/CpD0CIuIlR8",
            "https://www.youtube-nocookie.com/embed/CpD0CIuIlR8", "HTTPS://WWW.YOUTUBE.COM/watch?v=CpD0CIuIlR8",
        ] {
            assert_eq!(classify(text), Some(Link::Video { video_id: "CpD0CIuIlR8".into(), list: None }), "{text}");
        }
        let in_list = classify("https://www.youtube.com/watch?v=kM7a7rajhJQ&list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr");
        assert!(matches!(&in_list, Some(Link::Video { video_id, list: Some(list) }) if video_id == "kM7a7rajhJQ" && list.kind == ListKind::Playlist));
        assert_eq!(list_of("https://www.youtube.com/playlist?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr").unwrap().kind, ListKind::Playlist);
        assert_eq!(kind("PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr"), Some("playlist"));
        assert_eq!(list_of("https://www.youtube.com/embed/videoseries?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr").unwrap().video_id, None);
        assert_eq!(kind("https://www.youtube.com/embed/videoseries?list=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr"), Some("playlist"));
        let mix = "https://m.youtube.com/watch?v=j09hpp3AxIE&list=RDEMhmb8DugJKooMDZh4c1I59g&start_radio=1&ra=m";
        assert_eq!((kind(mix), list_of(mix).unwrap().kind), (Some("video"), ListKind::Mix));
        assert_eq!(list_of("https://www.youtube.com/playlist?list=RDEMhmb8DugJKooMDZh4c1I59g").unwrap().kind, ListKind::Mix);
        assert_eq!(list_of("https://www.youtube.com/watch?v=CpD0CIuIlR8&list=WL").unwrap().kind, ListKind::Personal);
        assert_eq!(list_of("https://www.youtube.com/playlist?list=WL").unwrap().kind, ListKind::Personal);
        // A video in a channel's uploads list is just the video.
        assert_eq!(list_of("https://www.youtube.com/watch?v=CpD0CIuIlR8&list=UUXuqSBlHAE6Xw-yeJA0Tunw"), None);
        assert_eq!(kind("https://www.youtube.com/watch?v=CpD0CIuIlR8&list=UUXuqSBlHAE6Xw-yeJA0Tunw"), Some("video"));

        for text in ["https://www.youtube.com/@LinusTechTips", "@LinusTechTips", "youtube.com/@LinusTechTips/videos",
            "https://www.youtube.com/channel/UCGy7SkBjcIAgTiwkXEtPnYg/videos", "UCGy7SkBjcIAgTiwkXEtPnYg",
            "https://www.youtube.com/c/SomeName", "https://www.youtube.com/user/SomeName", "youtube.com/SomeName",
            "https://www.youtube.com/feeds/videos.xml?channel_id=UCGy7SkBjcIAgTiwkXEtPnYg",
            "https://www.youtube.com/playlist?list=UULFGy7SkBjcIAgTiwkXEtPnYg"] {
            assert_eq!(kind(text), Some("channel"), "{text}");
        }
        for text in ["https://www.youtube.com/results?search_query=cats", "https://vimeo.com/12345", "plain words",
            "https://www.youtube.com/", "https://www.youtube.com/feed/subscriptions", "https://www.youtube.com/hashtag/x",
            "https://www.youtubekids.com/watch?v=CpD0CIuIlR8", "https://www.google.com/url?q=https://youtu.be/CpD0CIuIlR8",
            "vnd.youtube://CpD0CIuIlR8", "CpD0CIuIlR8", "https://www.youtube.com/watch/CpD0CIuIlR8",
            "https://www.youtube.com/feeds/videos.xml?playlist_id=PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr", "", "LL", "@a", "https://youtu.be/"] {
            assert_eq!(kind(text), None, "{text}");
        }
        assert_eq!(parse_channel_input("https://www.youtube.com/channel/UCGy7SkBjcIAgTiwkXEtPnYg/videos"),
            Some(ChannelInput::ChannelID("UCGy7SkBjcIAgTiwkXEtPnYg".into())));
        assert_eq!(parse_channel_input("@LinusTechTips"), Some(ChannelInput::Page("https://www.youtube.com/@LinusTechTips".into())));
        assert_eq!(parse_channel_input("youtube.com/@Привет_мир"), Some(ChannelInput::Page("https://www.youtube.com/@%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82_%D0%BC%D0%B8%D1%80".into())));
        assert_eq!(parse_channel_input("https://www.youtube.com/c/Some%20Name"), Some(ChannelInput::Page("https://www.youtube.com/c/Some%20Name".into())));
    }

    #[test]
    fn a_link_is_found_inside_other_words_and_behind_the_consent_page() {
        assert_eq!(find_link("Look at this https://youtu.be/CpD0CIuIlR8 nice", true).as_deref(), Some("https://youtu.be/CpD0CIuIlR8"));
        assert_eq!(find_link("  @LinusTechTips ", true).as_deref(), Some("@LinusTechTips"));
        assert_eq!(find_link("@LinusTechTips", false), None);
        assert_eq!(find_link("nothing here", true), None);
        assert_eq!(find_link("", true), None);
        let wrapped = format!("https://consent.youtube.com/m?continue={}&gl=FI", encode_uri_component("https://www.youtube.com/watch?v=CpD0CIuIlR8"));
        assert_eq!(classify(&find_link(&wrapped, true).unwrap()), Some(Link::Video { video_id: "CpD0CIuIlR8".into(), list: None }));
        assert!(is_from_youtube_music("https://music.youtube.com/playlist?list=OLAK5uy_abc"));
        assert!(!is_from_youtube_music("https://www.youtube.com/playlist?list=OLAK5uy_abc"));
    }

    #[test]
    fn links_in_what_a_phone_sends_every_one_once_and_the_lines_without() {
        let text = ["https://youtu.be/CpD0CIuIlR8", "@veritasium", "hello there", "",
            "Look https://youtu.be/CpD0CIuIlR8 and (https://www.youtube.com/@mkbhd), ok", "  https://youtu.be/CpD0CIuIlR8  "].join("\r\n");
        assert_eq!(find_links(&text), (vec!["https://youtu.be/CpD0CIuIlR8".to_string(), "@veritasium".into(), "https://www.youtube.com/@mkbhd".into()], 1));
        // A bare word counts only alone on its line, as in the Add field.
        assert_eq!(find_links("watch @veritasium tonight"), (vec![], 1));
        assert_eq!(find_links(""), (vec![], 0));
        let many: Vec<String> = (0..80).map(|index| format!("https://www.youtube.com/@channel{index}")).collect();
        assert_eq!(find_links(&many.join("\n")).0.len(), 50);
    }

    #[test]
    fn a_shared_link_is_its_own_kind() {
        let link = include_str!("../../tests/fixtures/shared-link-from-js.txt");
        assert_eq!(kind(link), Some("shared"));
        assert_eq!(find_link(&format!("here: {link}"), true).as_deref(), Some(link));
    }
}
