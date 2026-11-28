//! YouTube's Atom feed (`/feeds/videos.xml`) and OPML subscription files.
//!
//! Both have a fixed, machine-written shape, so they're read by looking for their
//! tags rather than with a full XML parser, exactly as the other apps read them:
//! the same input must give the same answer everywhere.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::FetchedVideo;
use super::ids::is_video_id;
use super::text::natural_order;

#[derive(Debug, PartialEq)]
pub struct Malformed;

#[derive(Debug, Clone, PartialEq)]
pub struct Feed {
    pub channel_id: Option<String>,
    pub title: Option<String>,
    pub videos: Vec<FetchedVideo>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OPMLFeed {
    pub title: String,
    pub feed_url: String,
    /// The enclosing folder outline.
    pub category: Option<String>,
}

static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-z]+);").unwrap());
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static ENTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<entry>(.*?)</entry>").unwrap());
static OUTLINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<outline\b([^>]*?)(/?)>|</outline>").unwrap());

pub fn decode_entities(text: &str) -> String {
    if !text.contains('&') { return text.to_string(); }
    ENTITY.replace_all(text, |found: &regex::Captures| {
        let name = &found[1];
        let code = if let Some(hex) = name.strip_prefix("#x") { u32::from_str_radix(hex, 16).ok() }
            else if let Some(decimal) = name.strip_prefix('#') { decimal.parse().ok() }
            else {
                return match name { "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", _ => return found[0].to_string() }.to_string();
            };
        // A number that is no character stays as it was written.
        code.and_then(char::from_u32).map(String::from).unwrap_or_else(|| found[0].to_string())
    }).into_owned()
}

pub fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Where the first `<name>` or `<name …>` tag opens in `xml`: (start of the tag, end
/// of the tag). A longer name (`<titles>`) is not a match.
fn open_tag(xml: &str, name: &str, boundary_only: bool) -> Option<(usize, usize)> {
    let needle = format!("<{name}");
    let mut from = 0;
    while let Some(found) = xml[from..].find(&needle) {
        let start = from + found;
        let after = start + needle.len();
        let next = xml[after..].chars().next();
        let fits = match next {
            Some('>') => true,
            Some(character) if character.is_whitespace() => true,
            // `<link …/>` and the like: any non-word character ends the name.
            Some(character) if boundary_only => !(character.is_alphanumeric() || character == '_'),
            _ => false,
        };
        if fits {
            if let Some(close) = xml[after..].find('>') { return Some((start, after + close + 1)); }
            return None;
        }
        from = after;
    }
    None
}

/// The text of the first `<name>…</name>` in `xml`.
fn element(xml: &str, name: &str) -> Option<String> {
    let (_, content) = open_tag(xml, name, false)?;
    let length = xml[content..].find(&format!("</{name}>"))?;
    let inner = &xml[content..content + length];
    let text = inner.strip_prefix("<![CDATA[").and_then(|rest| rest.strip_suffix("]]>")).unwrap_or(inner);
    Some(decode_entities(text).trim().to_string())
}

fn attributes(tag: &str) -> BTreeMap<String, String> {
    ATTRIBUTE.captures_iter(tag).map(|found| {
        let value = found.get(2).or(found.get(3)).map(|value| value.as_str()).unwrap_or("");
        (found[1].to_string(), decode_entities(value))
    }).collect()
}

fn first_tag(xml: &str, name: &str) -> Option<BTreeMap<String, String>> {
    open_tag(xml, name, true).map(|(start, end)| attributes(&xml[start..end]))
}

fn timestamp(text: Option<String>) -> Option<i64> {
    let parsed = OffsetDateTime::parse(text?.trim(), &Rfc3339).ok()?;
    Some((parsed.unix_timestamp_nanos() / 1_000_000) as i64)
}

/// Fails for anything that isn't a YouTube feed, so a consent page or an error page
/// never reads as "no videos".
pub fn parse_feed(xml: &str) -> Result<Feed, Malformed> {
    let opens = xml.find("<feed").is_some_and(|at| xml[at + 5..].chars().next().is_some_and(|next| next == '>' || next.is_whitespace()));
    if !opens || !xml.contains("</feed>") { return Err(Malformed); }
    let header = xml.find("<entry>").map_or(xml, |first| &xml[..first]);

    // The header's `yt:channelId` omits the `UC` prefix; entries carry it in full.
    let channel_id = element(header, "yt:channelId").filter(|id| !id.is_empty())
        .map(|id| if id.starts_with("UC") { id } else { format!("UC{id}") });
    // The header's author is the channel in every feed type; its <title> is just
    // "Videos" for the long-form playlist feed.
    let author = header.find("<author>").and_then(|start| {
        let rest = &header[start + 8..];
        rest.find("</author>").map(|end| &rest[..end])
    });
    let title = author.and_then(|author| element(author, "name")).filter(|name| !name.is_empty())
        .or_else(|| element(header, "title")).filter(|title| !title.is_empty());

    let mut videos = Vec::new();
    for found in ENTRY.captures_iter(xml) {
        let entry = &found[1];
        let Some(video_id) = element(entry, "yt:videoId").filter(|id| is_video_id(id)) else { continue };
        let Some(published) = timestamp(element(entry, "published")) else { continue };
        let href = first_alternate_link(entry).unwrap_or_default();
        let views = first_tag(entry, "media:statistics").and_then(|stats| stats.get("views").cloned())
            .filter(|views| !views.is_empty() && views.bytes().all(|byte| byte.is_ascii_digit())).and_then(|views| views.parse().ok());
        videos.push(FetchedVideo {
            video_id,
            channel_id: element(entry, "yt:channelId").filter(|id| !id.is_empty()).or_else(|| channel_id.clone()).unwrap_or_default(),
            title: element(entry, "title").unwrap_or_default(),
            published_at: published,
            updated_at: timestamp(element(entry, "updated")),
            details: element(entry, "media:description").unwrap_or_default(),
            view_count: views,
            // The feed links Shorts to `/shorts/<id>` and everything else to `/watch`.
            is_short: href.contains("/shorts/"),
            is_approximate: false,
            duration: None,
            is_members_only: None,
        });
    }
    Ok(Feed { channel_id, title, videos })
}

/// The `href` of the entry's first `<link … rel="alternate" …>`.
fn first_alternate_link(entry: &str) -> Option<String> {
    let mut from = 0;
    while let Some((start, end)) = open_tag(&entry[from..], "link", true).map(|(start, end)| (from + start, from + end)) {
        let tag = &entry[start..end];
        if tag.contains("rel=\"alternate\"") { return Some(attributes(tag).get("href").cloned().unwrap_or_default()); }
        from = end;
    }
    None
}

/// OPML, as exported by FreshRSS, NetNewsWire, Feedly and the iOS app.
pub fn parse_opml(xml: &str) -> Result<Vec<OPMLFeed>, Malformed> {
    let lowered = xml.to_ascii_lowercase();
    let opens = lowered.find("<opml").is_some_and(|at| lowered[at + 5..].chars().next().is_some_and(|next| next == '>' || next.is_whitespace()));
    if !opens { return Err(Malformed); }
    let mut feeds = Vec::new();
    // One entry per open <outline>: its title if it's a folder, None for a feed.
    let mut stack: Vec<Option<String>> = Vec::new();
    for found in OUTLINE.captures_iter(xml) {
        if &found[0] == "</outline>" { stack.pop(); continue; }
        let attrs = attributes(&found[0]);
        let title = attrs.get("title").or(attrs.get("text")).cloned().unwrap_or_default();
        let self_closing = found.get(2).is_some_and(|slash| slash.as_str() == "/");
        match attrs.get("xmlUrl").filter(|url| !url.is_empty()) {
            Some(feed_url) => {
                // A folder with an empty name is no folder.
                let category = stack.iter().rev().flatten().find(|name| !name.is_empty()).cloned();
                feeds.push(OPMLFeed { title, feed_url: feed_url.clone(), category });
                if !self_closing { stack.push(None); }
            }
            None if !self_closing => stack.push(Some(title)),
            None => {}
        }
    }
    Ok(feeds)
}

/// Folders become category outlines so other readers keep them.
pub fn write_opml(feeds: &[OPMLFeed], title: &str) -> String {
    let mut lines = vec!["<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_string(), "<opml version=\"2.0\">".to_string(),
        format!("  <head><title>{}</title></head>", escape_xml(title)), "  <body>".to_string()];
    let mut groups: BTreeMap<&str, Vec<&OPMLFeed>> = BTreeMap::new();
    for feed in feeds { groups.entry(feed.category.as_deref().unwrap_or("")).or_default().push(feed); }
    for (category, mut members) in groups {
        let indent = if category.is_empty() { "    " } else { "      " };
        if !category.is_empty() { lines.push(format!("    <outline text=\"{0}\" title=\"{0}\">", escape_xml(category))); }
        members.sort_by(|a, b| natural_order(&a.title, &b.title));
        for feed in members {
            lines.push(format!("{indent}<outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"/>", escape_xml(&feed.title), escape_xml(&feed.feed_url)));
        }
        if !category.is_empty() { lines.push("    </outline>".to_string()); }
    }
    lines.extend(["  </body>".to_string(), "</opml>".to_string(), String::new()]);
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ids::is_channel_id;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn feed_header_and_entries() {
        let parsed = parse_feed(&fixture("feed.xml")).unwrap();
        assert!(is_channel_id(parsed.channel_id.as_deref().unwrap()));
        assert_eq!(parsed.title.as_deref(), Some("Example Channel & Friends"));
        assert_eq!(parsed.videos.len(), 2);
        for video in &parsed.videos {
            assert!(is_video_id(&video.video_id));
            assert!(video.published_at > 0);
            assert!(!video.is_approximate);
        }
        // 2026-10-28T18:31:44+00:00, in milliseconds.
        assert_eq!(parsed.videos[0].published_at, 1_793_212_304_000);
        assert_eq!(parse_feed("<html>consent</html>"), Err(Malformed));
        assert_eq!(parse_feed(""), Err(Malformed));
        assert_eq!(parse_feed("<feeds></feeds></feed>"), Err(Malformed));
    }

    #[test]
    fn the_long_form_feed_takes_the_channel_name_not_videos() {
        let xml = r#"<?xml version="1.0"?><feed xmlns:yt="http://www.youtube.com/xml/schemas/2015"><title>Videos</title>
    <author><name>Tom &amp; Jerry</name></author><yt:channelId>XuqSBlHAE6Xw-yeJA0Tunw</yt:channelId>
    <entry><yt:videoId>CpD0CIuIlR8</yt:videoId><yt:channelId>UCXuqSBlHAE6Xw-yeJA0Tunw</yt:channelId><title>A &lt;b&gt; &#39;q&#39; &#x1F600; &bogus; &#xFFFFFFF;</title>
    <link rel="alternate" href="https://www.youtube.com/shorts/CpD0CIuIlR8"/><author><name>Tom</name></author>
    <published>2024-05-01T10:00:00+00:00</published><updated>not a date</updated>
    <media:group><media:description><![CDATA[Line 1
Line 2 & more]]></media:description><media:community><media:statistics views="1234"/></media:community></media:group></entry>
    <entry><yt:videoId>bad</yt:videoId><published>2024-05-01T10:00:00+00:00</published></entry>
    <entry><yt:videoId>kM7a7rajhJQ</yt:videoId><published>never</published></entry>
    <entry><yt:videoId>kM7a7rajhJQ</yt:videoId><published>2024-05-02T10:00:00+02:00</published><media:statistics views="many"/></entry></feed>"#;
        let parsed = parse_feed(xml).unwrap();
        assert_eq!(parsed.channel_id.as_deref(), Some("UCXuqSBlHAE6Xw-yeJA0Tunw"));
        assert_eq!(parsed.title.as_deref(), Some("Tom & Jerry"));
        assert_eq!(parsed.videos.len(), 2);
        let first = &parsed.videos[0];
        assert_eq!(first.title, "A <b> 'q' 😀 &bogus; &#xFFFFFFF;");
        assert!(first.is_short);
        assert_eq!(first.view_count, Some(1234));
        assert_eq!(first.details, "Line 1\nLine 2 & more");
        assert_eq!(first.updated_at, None);
        assert_eq!(first.published_at, 1_714_557_600_000);
        let second = &parsed.videos[1];
        // No channel of its own: the header's. An offset is honoured.
        assert_eq!(second.channel_id, "UCXuqSBlHAE6Xw-yeJA0Tunw");
        assert_eq!(second.published_at, 1_714_636_800_000);
        assert_eq!((second.view_count, second.is_short), (None, false));
    }

    #[test]
    fn opml_reads_folders_and_writes_them_back() {
        let feeds = parse_opml(&fixture("freshrss.opml")).unwrap();
        assert_eq!(feeds.len(), 4);
        assert_eq!(feeds[0], OPMLFeed { title: "Ars Technica".into(), feed_url: "https://feeds.arstechnica.com/arstechnica/index".into(), category: Some("Tech News".into()) });
        assert_eq!(feeds[2].title, "Linus & Tech Tips");
        assert_eq!(feeds[2].category.as_deref(), Some("YouTube"));
        assert_eq!(feeds[3].category, None);
        assert_eq!(parse_opml("<html></html>"), Err(Malformed));
        // Nested folders: the nearest named one; a feed outline that isn't self-closed still closes.
        let nested = r#"<OPML><body><outline text="A"><outline title="B"><outline text="one" xmlUrl="u1"></outline><outline text="two" xmlUrl='u2'/></outline>
            <outline text="three" xmlUrl="u3"/></outline><outline text="four" xmlUrl="u4"/></body></OPML>"#;
        let read: Vec<(String, Option<String>)> = parse_opml(nested).unwrap().into_iter().map(|feed| (feed.title, feed.category)).collect();
        assert_eq!(read, vec![("one".into(), Some("B".into())), ("two".into(), Some("B".into())), ("three".into(), Some("A".into())), ("four".into(), None)]);

        let written = write_opml(&[
            OPMLFeed { title: "b <2>".into(), feed_url: "https://x/?a=1&b=2".into(), category: Some("Tech".into()) },
            OPMLFeed { title: "Zed".into(), feed_url: "u".into(), category: None },
            OPMLFeed { title: "A 10".into(), feed_url: "u".into(), category: Some("Tech".into()) },
            OPMLFeed { title: "a 9".into(), feed_url: "u".into(), category: Some("Tech".into()) },
        ], "RSSTube subscriptions");
        let back = parse_opml(&written).unwrap();
        assert_eq!(back.iter().map(|feed| feed.title.as_str()).collect::<Vec<_>>(), ["Zed", "a 9", "A 10", "b <2>"]);
        assert_eq!(back[3].feed_url, "https://x/?a=1&b=2");
        assert_eq!(back[1].category.as_deref(), Some("Tech"));
        assert!(written.ends_with("</opml>\n"));
    }
}
