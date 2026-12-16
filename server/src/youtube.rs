//! Every request to YouTube. To YouTube the server looks like a desktop browser that
//! never sends cookies but the consent choice; there is no account and no key.
//!
//! `YouTube` is what the library asks for, so tests can answer from memory. `Web`
//! answers from the real site, through a `Fetch` (one function per kind of request),
//! so its fallbacks can be tested without the network too.

use std::collections::HashSet;

use crate::core::feed::{Feed, parse_feed};
use crate::core::ids::{is_channel_id, urls};
use crate::core::links::ChannelInput;
use crate::core::pages::{self, NamedSong, PlaylistVideo, WatchVideo};
use crate::core::rules::playlists as playlist_rules;
use crate::core::pages::VideosPage;

/// What went wrong, as far as the screens need to tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// No answer at all.
    Offline,
    /// YouTube is throttling or failing (429, 5xx).
    Busy,
    /// YouTube answered that it isn't there, or with something unreadable.
    NotThere,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelVideos { pub feed: Feed, pub from_page: bool }

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelInfo { pub channel_id: String, pub title: String, pub avatar_url: Option<String>, pub handle: Option<String> }

#[derive(Debug, Clone, PartialEq)]
pub struct WatchPage { pub video: Option<WatchVideo>, pub description: Option<String>, pub is_members_only: bool }

/// What a followed playlist's last reads saw, so a refresh can stop after one request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known { pub seen: HashSet<String>, pub full_read_total: Option<u64> }

#[derive(Debug, Clone, PartialEq)]
pub struct FetchedPlaylist {
    pub list_id: String,
    pub title: Option<String>,
    pub owner_name: Option<String>,
    pub owner_channel_id: Option<String>,
    pub total_videos: Option<u64>,
    pub videos: Vec<PlaylistVideo>,
    /// Whether the read reached the list's end.
    pub is_complete: bool,
}

pub trait YouTube: Send + Sync {
    /// A channel's latest videos: the feed when it answers, the Videos page when it doesn't.
    fn channel_videos(&self, channel_id: &str, long_form_only: bool, force_page: bool) -> Result<ChannelVideos, Failure>;
    /// The IDs of a channel's members-only uploads, or `None` when the channel has no such list.
    fn members_only_ids(&self, channel_id: &str) -> Result<Option<Vec<String>>, Failure>;
    /// What was typed, as a channel; `None` when it leads to none.
    fn resolve_channel(&self, reference: &ChannelInput) -> Result<Option<ChannelInfo>, Failure>;
    fn watch_page(&self, video_id: &str) -> Result<WatchPage, Failure>;
    /// The song the watch page's Music card names, `None` when it has no such card.
    /// A throttled page is a failure here, not "none": nothing was learned.
    fn named_song(&self, video_id: &str) -> Result<Option<NamedSong>, Failure>;
    /// A playlist's videos, up to the first 500.
    fn playlist(&self, list_id: &str, known: Option<&Known>, first_page_only: bool) -> Result<FetchedPlaylist, Failure>;
    /// A mix as its watch page lists it now, about 25 videos. Each read is a new mix.
    fn mix(&self, list_id: &str, video_id: Option<&str>) -> Result<FetchedPlaylist, Failure>;
    /// A page of a channel's uploads from its Videos tab, newest first: the first one,
    /// or the one `after` leads to (a page's `next` and `client_version`).
    fn videos_page(&self, channel_id: &str, after: Option<(&str, &str)>) -> Result<VideosPage, Failure>;
    /// A video's picture as a JPEG, the largest there is.
    fn thumbnail(&self, video_id: &str) -> Result<Vec<u8>, Failure>;
}

/// One request: the page's text, or why not.
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str) -> Result<String, Failure>;
    fn post_json(&self, url: &str, body: &str) -> Result<String, Failure>;
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, Failure>;
}

/// YouTube, from the real site.
pub struct Web<F: Fetch> { pub fetch: F, pub now: fn() -> i64 }

struct Oembed { title: String, author_name: String, author_url: Option<String> }

impl<F: Fetch> Web<F> {
    /// A few hundred bytes about a video: its title and uploader. `None` when
    /// YouTube doesn't know the video.
    fn oembed(&self, video_id: &str) -> Result<Option<Oembed>, Failure> {
        let text = match self.fetch.get(&urls::oembed(video_id)) {
            Ok(text) => text,
            Err(Failure::NotThere) => return Ok(None),
            Err(other) => return Err(other),
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Ok(None) };
        let text_of = |key: &str| json.get(key).and_then(|value| value.as_str()).unwrap_or("").to_string();
        // Only YouTube's own pages are ever requested, whatever the answer names.
        let author_url = Some(text_of("author_url")).filter(|url| url.starts_with("https://www.youtube.com/"));
        Ok(Some(Oembed { title: text_of("title"), author_name: text_of("author_name"), author_url }))
    }
}

impl<F: Fetch> YouTube for Web<F> {
    // The feed has outages where every channel is 404 for hours while the pages keep
    // working, so a refresh never depends on it alone.
    fn channel_videos(&self, channel_id: &str, long_form_only: bool, force_page: bool) -> Result<ChannelVideos, Failure> {
        if !force_page {
            match self.fetch.get(&urls::feed(channel_id, long_form_only)) {
                Ok(xml) => if let Ok(feed) = parse_feed(&xml) { return Ok(ChannelVideos { feed, from_page: false }); },
                Err(Failure::Offline) => return Err(Failure::Offline),
                Err(_) => {}
            }
        }
        let html = self.fetch.get(&urls::channel_videos(channel_id))?;
        let feed = pages::parse_channel_videos_page(&html, channel_id, (self.now)()).ok_or(Failure::NotThere)?;
        Ok(ChannelVideos { feed, from_page: true })
    }

    fn videos_page(&self, channel_id: &str, after: Option<(&str, &str)>) -> Result<VideosPage, Failure> {
        let now = (self.now)();
        let Some((token, client_version)) = after else {
            return pages::parse_videos_first_page(&self.fetch.get(&urls::channel_videos(channel_id))?, channel_id, now).ok_or(Failure::NotThere);
        };
        let body = serde_json::json!({ "context": { "client": { "clientName": "WEB", "clientVersion": client_version, "hl": "en" } }, "continuation": token }).to_string();
        let mut page = pages::parse_videos_continuation(&self.fetch.post_json(urls::BROWSE_CONTINUATION, &body)?, channel_id, now).ok_or(Failure::NotThere)?;
        // The next page is asked with the same version of YouTube's page.
        page.client_version = Some(client_version.to_string());
        Ok(page)
    }

    fn thumbnail(&self, video_id: &str) -> Result<Vec<u8>, Failure> {
        // The large one is missing for some old uploads; the other always exists.
        match self.fetch.get_bytes(&urls::thumbnail(video_id, "hq720")) {
            Err(Failure::NotThere) => self.fetch.get_bytes(&urls::thumbnail(video_id, "hqdefault")),
            answer => answer,
        }
    }

    fn members_only_ids(&self, channel_id: &str) -> Result<Option<Vec<String>>, Failure> {
        match self.fetch.get(&urls::members_only_feed(channel_id)) {
            Ok(xml) => Ok(parse_feed(&xml).ok().map(|feed| feed.videos.into_iter().map(|video| video.video_id).collect())),
            Err(Failure::Offline) => Err(Failure::Offline),
            Err(_) => Ok(None),
        }
    }

    // Reads only web pages, never the feed, so subscribing works through a feed outage.
    fn resolve_channel(&self, reference: &ChannelInput) -> Result<Option<ChannelInfo>, Failure> {
        let mut info: Option<pages::ChannelPage> = None;
        let channel_id = match reference {
            ChannelInput::ChannelID(id) => Some(id.clone()),
            ChannelInput::Page(page) => {
                let read = pages::parse_channel_page(&self.fetch.get(page)?);
                let id = read.channel_id.clone();
                info = Some(read);
                id
            }
            ChannelInput::Video(video_id) => match self.fetch.get(&urls::watch(video_id, 0.0)) {
                Ok(html) => pages::channel_id_from_watch_page(&html),
                // Watch pages are the first thing YouTube throttles. oEmbed names the
                // uploader's page, and that page names the channel.
                Err(Failure::Busy) => {
                    let author = self.oembed(video_id)?.and_then(|answer| answer.author_url).ok_or(Failure::Busy)?;
                    let read = pages::parse_channel_page(&self.fetch.get(&author)?);
                    let id = read.channel_id.clone();
                    info = Some(read);
                    id
                }
                Err(other) => return Err(other),
            },
        };
        let Some(channel_id) = channel_id.filter(|id| is_channel_id(id)) else { return Ok(None) };
        let info = match info.filter(|info| info.title.as_deref().is_some_and(|title| !title.is_empty())) {
            Some(info) => info,
            None => pages::parse_channel_page(&self.fetch.get(&urls::channel(&channel_id))?),
        };
        let title = info.title.filter(|title| !title.is_empty()).unwrap_or_else(|| channel_id.clone());
        Ok(Some(ChannelInfo { channel_id, title, avatar_url: info.avatar_url, handle: info.handle }))
    }

    fn named_song(&self, video_id: &str) -> Result<Option<NamedSong>, Failure> {
        let read = || self.fetch.get(&urls::watch(video_id, 0.0)).map(|html| pages::named_song_from_watch_page(&html));
        // YouTube leaves the cards out of some of its answers for the very same page
        // (about one in six, seen December 2026), so a page without one is read once
        // more before it counts as naming no song: that answer is kept for weeks.
        match read()? {
            Some(song) => Ok(Some(song)),
            None => read(),
        }
    }

    fn watch_page(&self, video_id: &str) -> Result<WatchPage, Failure> {
        match self.fetch.get(&urls::watch(video_id, 0.0)) {
            Ok(html) => Ok(WatchPage {
                video: pages::parse_watch_page(&html),
                description: pages::description_from_watch_page(&html),
                is_members_only: pages::is_members_only_watch_page(&html),
            }),
            // Throttled: the title and uploader are enough to ask the question and to
            // add the video; its length and description come when it plays.
            Err(Failure::Busy) => {
                let video = self.oembed(video_id)?.map(|basic| WatchVideo {
                    video_id: video_id.to_string(), title: basic.title, author_name: Some(basic.author_name).filter(|name| !name.is_empty()),
                    author_channel_id: None, duration: None,
                });
                Ok(WatchPage { video, description: None, is_members_only: false })
            }
            Err(other) => Err(other),
        }
    }

    // A first page that fails is an error; a later batch that fails keeps what arrived.
    fn playlist(&self, list_id: &str, known: Option<&Known>, first_page_only: bool) -> Result<FetchedPlaylist, Failure> {
        let page = pages::parse_playlist_page(&self.fetch.get(&urls::playlist(list_id))?).map_err(|_| Failure::NotThere)?;
        let mut videos = page.videos.clone();
        let mut ids: HashSet<String> = videos.iter().map(|video| video.video_id.clone()).collect();
        let mut tokens = page.continuations.clone();
        let read_on = if first_page_only { false } else {
            match known {
                Some(known) => {
                    let first: Vec<String> = videos.iter().map(|video| video.video_id.clone()).collect();
                    playlist_rules::needs_more_pages(&first, !tokens.is_empty(), page.total_videos, known.full_read_total, &known.seen)
                }
                None => true,
            }
        };
        let mut is_complete = !read_on || tokens.is_empty();
        if let (true, false, Some(client_version)) = (read_on, tokens.is_empty(), page.client_version.as_deref()) {
            let mut requests = 0;
            // Each batch is about 100 entries. A token that brings none is skipped for
            // the next one offered; the list ends when a batch offers no token.
            'batches: while !tokens.is_empty() && requests < 12 {
                if videos.len() >= playlist_rules::MAXIMUM_VIDEOS { is_complete = true; break; }
                for token in tokens.clone() {
                    requests += 1;
                    let body = serde_json::json!({ "context": { "client": { "clientName": "WEB", "clientVersion": client_version, "hl": "en" } }, "continuation": token }).to_string();
                    let Ok(batch) = self.fetch.post_json(urls::BROWSE_CONTINUATION, &body).map_err(|_| ()).and_then(|text| pages::parse_playlist_continuation(&text).map_err(|_| ())) else { break 'batches };
                    if batch.videos.is_empty() { continue; }
                    for video in batch.videos { if ids.insert(video.video_id.clone()) { videos.push(video); } }
                    tokens = batch.continuations;
                    if tokens.is_empty() { is_complete = true; }
                    continue 'batches;
                }
                is_complete = true;
                break;
            }
        }
        videos.truncate(playlist_rules::MAXIMUM_VIDEOS);
        Ok(FetchedPlaylist { list_id: list_id.to_string(), title: page.title, owner_name: page.owner_name, owner_channel_id: page.owner_channel_id,
            total_videos: page.total_videos, videos, is_complete })
    }

    fn mix(&self, list_id: &str, video_id: Option<&str>) -> Result<FetchedPlaylist, Failure> {
        let page = pages::parse_mix_page(&self.fetch.get(&urls::mix(list_id, video_id))?).map_err(|_| Failure::NotThere)?;
        Ok(FetchedPlaylist { list_id: list_id.to_string(), title: page.title, owner_name: None, owner_channel_id: None, total_videos: None, videos: page.videos, is_complete: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// A web that answers from a table, and remembers what was asked.
    #[derive(Default)]
    struct Table { pages: HashMap<String, Result<String, Failure>>, asked: Mutex<Vec<String>> }

    impl Table {
        fn with(mut self, url: &str, answer: Result<&str, Failure>) -> Self { self.pages.insert(url.to_string(), answer.map(str::to_string)); self }
        fn asked(&self) -> Vec<String> { self.asked.lock().unwrap().clone() }
    }
    impl Fetch for Table {
        fn get(&self, url: &str) -> Result<String, Failure> {
            self.asked.lock().unwrap().push(url.to_string());
            self.pages.get(url).cloned().unwrap_or(Err(Failure::NotThere))
        }
        fn post_json(&self, url: &str, body: &str) -> Result<String, Failure> {
            let token = serde_json::from_str::<serde_json::Value>(body).unwrap()["continuation"].as_str().unwrap().to_string();
            self.get(&format!("{url}#{token}"))
        }
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, Failure> { self.get(url).map(String::into_bytes) }
    }
    fn web(table: Table) -> Web<Table> { Web { fetch: table, now: || 1_793_491_200_000 } }
    fn fixture(name: &str) -> String { std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap() }

    const CHANNEL: &str = "UCabcdefghijklmnopqrstuv";
    const VIDEO: &str = "CpD0CIuIlR8";

    #[test]
    fn a_channels_older_videos_are_asked_for_a_page_at_a_time() {
        let (first, second) = (fixture("videos-page-with-more.html"), fixture("videos-continuation.json"));
        let table = Table::default().with(&urls::channel_videos(CHANNEL), Ok(&first)).with(&format!("{}#token-for-page-two", urls::BROWSE_CONTINUATION), Ok(&second))
            .with(&format!("{}#token-for-page-three", urls::BROWSE_CONTINUATION), Err(Failure::Busy));
        let youtube = web(table);
        let page = youtube.videos_page(CHANNEL, None).unwrap();
        assert_eq!((page.videos.len(), page.next.as_deref(), page.client_version.as_deref()), (3, Some("token-for-page-two"), Some("2.20261210.10.00")));
        // The page after it, asked with the first page's token and version, which it hands on.
        let more = youtube.videos_page(CHANNEL, Some(("token-for-page-two", "2.20261210.10.00"))).unwrap();
        assert_eq!((more.videos.len(), more.next.as_deref(), more.client_version.as_deref()), (2, Some("token-for-page-three"), Some("2.20261210.10.00")));
        assert_eq!(youtube.fetch.asked(), [urls::channel_videos(CHANNEL), format!("{}#token-for-page-two", urls::BROWSE_CONTINUATION)]);
        // Throttled is busy, a channel that isn't there is not there: never an empty page.
        assert_eq!(youtube.videos_page(CHANNEL, Some(("token-for-page-three", "2.20261210.10.00"))), Err(Failure::Busy));
        assert_eq!(web(Table::default()).videos_page(CHANNEL, None), Err(Failure::NotThere));
        assert_eq!(web(Table::default().with(&urls::channel_videos(CHANNEL), Ok("<html>consent wall</html>"))).videos_page(CHANNEL, None), Err(Failure::NotThere));
    }

    #[test]
    fn the_videos_page_stands_in_when_the_feed_is_down_but_not_when_offline() {
        let feed = fixture("feed.xml");
        let page = fixture("videos-page.html");
        let healthy = web(Table::default().with(&urls::feed(CHANNEL, true), Ok(&feed)));
        let read = healthy.channel_videos(CHANNEL, true, false).unwrap();
        assert!(!read.from_page && read.feed.videos.len() == 2);
        assert_eq!(healthy.fetch.asked().len(), 1);

        // The feed 404s, 500s, or answers with a consent page: the Videos page is read.
        for broken in [Err(Failure::NotThere), Err(Failure::Busy), Ok("<html>consent</html>")] {
            let outage = web(Table::default().with(&urls::feed(CHANNEL, false), broken).with(&urls::channel_videos(CHANNEL), Ok(&page)));
            let read = outage.channel_videos(CHANNEL, false, false).unwrap();
            assert!(read.from_page && !read.feed.videos.is_empty() && read.feed.videos.iter().all(|video| video.is_approximate));
        }
        let offline = web(Table::default().with(&urls::feed(CHANNEL, false), Err(Failure::Offline)).with(&urls::channel_videos(CHANNEL), Ok(&page)));
        assert_eq!(offline.channel_videos(CHANNEL, false, false), Err(Failure::Offline));
        assert_eq!(offline.fetch.asked().len(), 1);
        // Asked to read the page: the feed isn't touched. A page that isn't one is "not there".
        let forced = web(Table::default().with(&urls::channel_videos(CHANNEL), Ok(&page)));
        assert!(forced.channel_videos(CHANNEL, false, true).unwrap().from_page);
        assert_eq!(forced.fetch.asked(), [urls::channel_videos(CHANNEL)]);
        assert_eq!(web(Table::default().with(&urls::channel_videos(CHANNEL), Ok("<html></html>"))).channel_videos(CHANNEL, false, true), Err(Failure::NotThere));
    }

    #[test]
    fn members_only_lists_most_channels_have_none() {
        let feed = fixture("feed.xml");
        assert_eq!(web(Table::default().with(&urls::members_only_feed(CHANNEL), Ok(&feed))).members_only_ids(CHANNEL).unwrap().unwrap().len(), 2);
        assert_eq!(web(Table::default()).members_only_ids(CHANNEL), Ok(None));
        assert_eq!(web(Table::default().with(&urls::members_only_feed(CHANNEL), Err(Failure::Busy))).members_only_ids(CHANNEL), Ok(None));
        assert_eq!(web(Table::default().with(&urls::members_only_feed(CHANNEL), Err(Failure::Offline))).members_only_ids(CHANNEL), Err(Failure::Offline));
    }

    #[test]
    fn a_channel_is_resolved_from_pages_and_through_a_throttled_watch_page() {
        let page = format!(r#"<link rel="canonical" href="https://www.youtube.com/channel/{CHANNEL}"><meta property="og:title" content="Tom &amp; Jerry"><meta property="og:image" content="https://yt3.ggpht.com/a=s900-c">{{"vanityChannelUrl":"http://www.youtube.com/@tom%C3%A9"}}"#);
        let expected = Some(ChannelInfo { channel_id: CHANNEL.into(), title: "Tom & Jerry".into(), avatar_url: Some("https://yt3.ggpht.com/a=s176-c".into()),
            handle: Some("@tomé".into()) });

        let by_page = web(Table::default().with("https://www.youtube.com/@tom", Ok(&page)));
        assert_eq!(by_page.resolve_channel(&ChannelInput::Page("https://www.youtube.com/@tom".into())).unwrap(), expected);
        assert_eq!(by_page.fetch.asked().len(), 1);

        let by_id = web(Table::default().with(&urls::channel(CHANNEL), Ok(&page)));
        assert_eq!(by_id.resolve_channel(&ChannelInput::ChannelID(CHANNEL.into())).unwrap(), expected);

        let watch = format!(r#""videoDetails":{{"videoId":"{VIDEO}","channelId":"{CHANNEL}"}}"#);
        let by_video = web(Table::default().with(&urls::watch(VIDEO, 0.0), Ok(&watch)).with(&urls::channel(CHANNEL), Ok(&page)));
        assert_eq!(by_video.resolve_channel(&ChannelInput::Video(VIDEO.into())).unwrap(), expected);

        // Throttled: oEmbed names the uploader's page, and that page names the channel.
        let oembed = r#"{"title":"T","author_name":"Tom","author_url":"https://www.youtube.com/@tom"}"#;
        let throttled = web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Busy)).with(&urls::oembed(VIDEO), Ok(oembed)).with("https://www.youtube.com/@tom", Ok(&page)));
        assert_eq!(throttled.resolve_channel(&ChannelInput::Video(VIDEO.into())).unwrap(), expected);
        // An uploader page anywhere but YouTube is never requested.
        let elsewhere = web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Busy)).with(&urls::oembed(VIDEO), Ok(r#"{"author_url":"https://evil.example/@tom"}"#)));
        assert_eq!(elsewhere.resolve_channel(&ChannelInput::Video(VIDEO.into())), Err(Failure::Busy));
        assert_eq!(elsewhere.fetch.asked().len(), 2);

        // A page that names no channel leads to none; no title falls back to the ID.
        assert_eq!(web(Table::default().with("https://www.youtube.com/@nobody", Ok("<html></html>"))).resolve_channel(&ChannelInput::Page("https://www.youtube.com/@nobody".into())), Ok(None));
        let bare = web(Table::default().with(&urls::channel(CHANNEL), Ok("<html></html>")));
        assert_eq!(bare.resolve_channel(&ChannelInput::ChannelID(CHANNEL.into())).unwrap().unwrap().title, CHANNEL);
        assert_eq!(web(Table::default()).resolve_channel(&ChannelInput::Page("https://www.youtube.com/@gone".into())), Err(Failure::NotThere));
    }

    #[test]
    fn a_throttled_watch_page_still_gives_a_title_to_ask_about() {
        let page = fixture("watch-page.html");
        let read = web(Table::default().with(&urls::watch(VIDEO, 0.0), Ok(&page))).watch_page(VIDEO).unwrap();
        assert!(read.video.is_some() && read.description.is_some() && !read.is_members_only);

        let throttled = web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Busy)).with(&urls::oembed(VIDEO), Ok(r#"{"title":"The Title","author_name":"Tom"}"#)));
        let read = throttled.watch_page(VIDEO).unwrap();
        assert_eq!(read.video, Some(WatchVideo { video_id: VIDEO.into(), title: "The Title".into(), author_name: Some("Tom".into()), author_channel_id: None, duration: None }));
        assert_eq!(read.description, None);
        // Throttled and unknown to oEmbed: no video. Throttled twice: busy, not "not found".
        assert_eq!(web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Busy))).watch_page(VIDEO).unwrap().video, None);
        let twice = web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Busy)).with(&urls::oembed(VIDEO), Err(Failure::Busy)));
        assert_eq!(twice.watch_page(VIDEO), Err(Failure::Busy));
        assert_eq!(web(Table::default().with(&urls::watch(VIDEO, 0.0), Err(Failure::Offline))).watch_page(VIDEO), Err(Failure::Offline));
    }

    /// A web that gives its answers in turn, whatever is asked.
    struct Turns(Mutex<Vec<Result<String, Failure>>>);
    impl Fetch for Turns {
        fn get(&self, _: &str) -> Result<String, Failure> { self.0.lock().unwrap().remove(0) }
        fn post_json(&self, _: &str, _: &str) -> Result<String, Failure> { Err(Failure::NotThere) }
        fn get_bytes(&self, _: &str) -> Result<Vec<u8>, Failure> { Err(Failure::NotThere) }
    }

    #[test]
    fn a_page_that_names_no_song_is_read_once_more_before_it_counts() {
        let (with_card, without) = (fixture("music-card-watch-page.html"), fixture("watch-page.html"));
        let turns = |answers: Vec<Result<&str, Failure>>| Web { fetch: Turns(Mutex::new(answers.into_iter().map(|answer| answer.map(str::to_string)).collect())), now: || 0 };
        let song = Some(NamedSong { title: "Paper Lanterns".into(), artist: "The Harbor Lights".into() });
        // The card is there: one read.
        let web = turns(vec![Ok(&with_card)]);
        assert_eq!((web.named_song(VIDEO), web.fetch.0.lock().unwrap().len()), (Ok(song.clone()), 0));
        // YouTube left it out of the first answer: the second has it.
        assert_eq!(turns(vec![Ok(&without), Ok(&with_card)]).named_song(VIDEO), Ok(song));
        // Twice without: the page names no song.
        let web = turns(vec![Ok(&without), Ok(&without)]);
        assert_eq!((web.named_song(VIDEO), web.fetch.0.lock().unwrap().len()), (Ok(None), 0));
        // A page that can't be read is never "none", the first time or the second.
        assert_eq!(turns(vec![Err(Failure::Busy)]).named_song(VIDEO), Err(Failure::Busy));
        assert_eq!(turns(vec![Ok(&without), Err(Failure::Offline)]).named_song(VIDEO), Err(Failure::Offline));
    }

    #[test]
    fn a_playlist_is_read_in_batches_and_only_as_far_as_needed() {
        let list = "PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr";
        let page = fixture("playlist-page.html");
        let token = pages::parse_playlist_page(&page).unwrap().continuations[0].clone();
        let more = fixture("playlist-continuation.json");
        let table = || Table::default().with(&urls::playlist(list), Ok(&page)).with(&format!("{}#{token}", urls::BROWSE_CONTINUATION), Ok(&more));

        let whole = web(table());
        let read = whole.playlist(list, None, false).unwrap();
        assert!(read.videos.len() > 3 && read.total_videos == Some(113));
        assert_eq!(read.videos.iter().map(|video| &video.video_id).collect::<HashSet<_>>().len(), read.videos.len());

        // Only the first page, for the question "add this playlist?".
        let first = web(table());
        let read = first.playlist(list, None, true).unwrap();
        assert_eq!((read.videos.len(), read.is_complete), (3, true));
        assert_eq!(first.fetch.asked().len(), 1);

        // A refresh that finds nothing new and the same count stops after one request.
        let seen: HashSet<String> = read.videos.iter().map(|video| video.video_id.clone()).collect();
        let unchanged = web(table());
        unchanged.playlist(list, Some(&Known { seen: seen.clone(), full_read_total: Some(113) }), false).unwrap();
        assert_eq!(unchanged.fetch.asked().len(), 1);
        // A different count, or a first page with something new: it reads on.
        let grown = web(table());
        grown.playlist(list, Some(&Known { seen, full_read_total: Some(112) }), false).unwrap();
        assert!(grown.fetch.asked().len() > 1);

        // A batch that fails keeps what the first page brought, and says it isn't the whole list.
        let cut = web(Table::default().with(&urls::playlist(list), Ok(&page)));
        let read = cut.playlist(list, None, false).unwrap();
        assert_eq!((read.videos.len(), read.is_complete), (3, false));

        assert_eq!(web(Table::default()).playlist(list, None, false), Err(Failure::NotThere));
        assert_eq!(web(Table::default().with(&urls::playlist(list), Ok(&fixture("playlist-bogus.html")))).playlist(list, None, false), Err(Failure::NotThere));
        assert_eq!(web(Table::default().with(&urls::playlist(list), Err(Failure::Offline))).playlist(list, None, false), Err(Failure::Offline));

        let mix = web(Table::default().with(&urls::mix("RDEMx", Some(VIDEO)), Ok(&fixture("mix-watch-page.html"))));
        assert_eq!(mix.mix("RDEMx", Some(VIDEO)).unwrap().videos.len(), 4);
        assert_eq!(mix.mix("RDEMx", None), Err(Failure::NotThere));
    }
}
