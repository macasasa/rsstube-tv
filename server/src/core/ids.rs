//! YouTube's public identifiers and the URLs built from them.
//!
//! Everything RSSTube knows about a channel starts from its `UC…` channel ID: it is
//! the only identifier the public RSS feed accepts, and unlike handles it never changes.

use super::text::encode_uri_component;

fn is_id_text(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

pub fn is_channel_id(value: &str) -> bool {
    value.len() == 24 && value.starts_with("UC") && is_id_text(value)
}

pub fn is_video_id(value: &str) -> bool {
    value.len() == 11 && is_id_text(value)
}

/// Handles allow letters of any script, which YouTube permits. Three to thirty of
/// them, counted the way JavaScript counts (UTF-16 units), as the other apps do.
pub fn is_handle(value: &str) -> bool {
    let length = value.encode_utf16().count();
    (3..=30).contains(&length) && value.chars().all(|character| character.is_alphabetic() || character.is_numeric() || "_.-".contains(character))
}

/// List IDs are base64url too, from two characters (`WL`) to well over 34.
pub fn is_list_id(value: &str) -> bool {
    (2..=64).contains(&value.len()) && is_id_text(value)
}

/// Upload playlists share the channel ID's suffix: `UU…` is every upload, `UULF…`
/// only long-form videos (no Shorts, no live streams).
pub fn channel_id_from_uploads_playlist(list_id: &str) -> Option<String> {
    for prefix in ["UULF", "UULV", "UUSH", "UUMO", "UUMF", "UUMS", "UUPV", "UU"] {
        if let Some(rest) = list_id.strip_prefix(prefix) {
            let candidate = format!("UC{rest}");
            // The first prefix that fits decides, as in the other apps.
            return is_channel_id(&candidate).then_some(candidate);
        }
    }
    None
}

pub mod urls {
    use super::encode_uri_component;

    /// The feed of a channel's latest 15 uploads. With `long_form_only` it reads the
    /// long-form uploads playlist, so Shorts never take one of the 15 slots.
    pub fn feed(channel_id: &str, long_form_only: bool) -> String {
        if long_form_only {
            format!("https://www.youtube.com/feeds/videos.xml?playlist_id=UULF{}", &channel_id[2..])
        } else {
            format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel_id}")
        }
    }
    /// The channel's members-only uploads. A channel without memberships has none (404).
    pub fn members_only_feed(channel_id: &str) -> String {
        format!("https://www.youtube.com/feeds/videos.xml?playlist_id=UUMO{}", &channel_id[2..])
    }
    pub fn channel(channel_id: &str) -> String { format!("https://www.youtube.com/channel/{channel_id}") }
    pub fn channel_videos(channel_id: &str) -> String { format!("https://www.youtube.com/channel/{channel_id}/videos") }
    /// A video's picture: `hq720`, or `hqdefault`, which every video has.
    pub fn thumbnail(video_id: &str, size: &str) -> String { format!("https://i.ytimg.com/vi/{video_id}/{size}.jpg") }
    pub fn watch(video_id: &str, start: f64) -> String {
        let time = if start > 0.0 { format!("&t={}s", start.floor() as i64) } else { String::new() };
        format!("https://www.youtube.com/watch?v={video_id}{time}")
    }
    pub fn playlist(list_id: &str) -> String { format!("https://www.youtube.com/playlist?list={list_id}") }
    pub fn mix(list_id: &str, video_id: Option<&str>) -> String {
        let video = video_id.map(|id| format!("v={id}&")).unwrap_or_default();
        format!("https://www.youtube.com/watch?{video}list={list_id}")
    }
    pub const BROWSE_CONTINUATION: &str = "https://www.youtube.com/youtubei/v1/browse?prettyPrint=false";
    pub fn oembed(video_id: &str) -> String {
        format!("https://www.youtube.com/oembed?url={}&format=json", encode_uri_component(&format!("https://www.youtube.com/watch?v={video_id}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers() {
        assert!(is_channel_id("UCXuqSBlHAE6Xw-yeJA0Tunw"));
        assert!(!is_channel_id("UCshort"));
        assert!(is_video_id("CpD0CIuIlR8"));
        assert!(!is_video_id("CpD0CIuIlR"));
        assert!(!is_video_id("CpD0CIuIlRé"));
        assert!(is_handle("Привет_мир"));
        assert!(!is_handle("ab") && !is_handle("has space") && !is_handle(&"a".repeat(31)));
        assert!(is_list_id("WL") && !is_list_id("W") && !is_list_id(&"a".repeat(65)));
        assert_eq!(channel_id_from_uploads_playlist("UULFXuqSBlHAE6Xw-yeJA0Tunw").as_deref(), Some("UCXuqSBlHAE6Xw-yeJA0Tunw"));
        assert_eq!(channel_id_from_uploads_playlist("UUXuqSBlHAE6Xw-yeJA0Tunw").as_deref(), Some("UCXuqSBlHAE6Xw-yeJA0Tunw"));
        assert_eq!(channel_id_from_uploads_playlist("PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr"), None);
        assert!(urls::feed("UCXuqSBlHAE6Xw-yeJA0Tunw", true).ends_with("playlist_id=UULFXuqSBlHAE6Xw-yeJA0Tunw"));
        assert_eq!(urls::watch("CpD0CIuIlR8", 12.9), "https://www.youtube.com/watch?v=CpD0CIuIlR8&t=12s");
        assert_eq!(urls::mix("RDx", None), "https://www.youtube.com/watch?list=RDx");
        assert!(urls::oembed("CpD0CIuIlR8").contains("url=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DCpD0CIuIlR8&format=json"));
    }
}
