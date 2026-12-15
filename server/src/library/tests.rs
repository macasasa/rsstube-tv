//! The JavaScript app's library tests, carried over, against a YouTube that answers
//! from memory. Plus what only a server has: several devices on one library.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::remote::{Event, Handle, UserLibrary};
use super::session::{Incoming, Scope, Showing};
use crate::core::FetchedVideo;
use crate::core::pages::VideosPage;
use crate::core::feed::Feed;
use crate::core::links::ChannelInput;
use crate::core::pages::{NamedSong, PlaylistVideo, WatchVideo};
use crate::core::rules::{DAY, PlaylistKind};
use crate::youtube::{ChannelInfo, ChannelVideos, Failure, FetchedPlaylist, Known, WatchPage, YouTube};

const A: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "UCbbbbbbbbbbbbbbbbbbbbbb";
const NOW: i64 = 1_793_491_200_000;
const TV: &str = "tv";

fn vid(n: u32) -> String { format!("{:_<11}", format!("video{n}")) }

/// What each channel and playlist holds right now.
#[derive(Default)]
struct World {
    feeds: HashMap<String, Vec<FetchedVideo>>,
    /// A channel's Videos tab, page by page.
    pages: HashMap<String, Vec<Vec<FetchedVideo>>>,
    members: HashMap<String, Vec<String>>,
    playlists: HashMap<String, (String, Vec<PlaylistVideo>)>,
    mixes: HashMap<String, Vec<PlaylistVideo>>,
    /// The song each video's watch page names in its Music card: (title, artist).
    songs: HashMap<String, (String, String)>,
    calls: Vec<(String, String, bool)>,
    offline: bool,
    from_page: bool,
}

#[derive(Default)]
struct FakeYouTube { world: Mutex<World> }

fn channel_title(channel_id: &str) -> String { format!("Channel {}", channel_id[2..3].to_uppercase()) }

impl FakeYouTube {
    fn check(&self) -> Result<(), Failure> { if self.world.lock().unwrap().offline { Err(Failure::Offline) } else { Ok(()) } }
}

impl YouTube for FakeYouTube {
    fn channel_videos(&self, channel_id: &str, long_form_only: bool, _force_page: bool) -> Result<ChannelVideos, Failure> {
        self.check()?;
        let mut world = self.world.lock().unwrap();
        world.calls.push(("feed".into(), channel_id.into(), long_form_only));
        let videos = world.feeds.get(channel_id).cloned().ok_or(Failure::NotThere)?;
        Ok(ChannelVideos { feed: Feed { channel_id: Some(channel_id.into()), title: Some(channel_title(channel_id)), videos }, from_page: world.from_page })
    }
    fn members_only_ids(&self, channel_id: &str) -> Result<Option<Vec<String>>, Failure> {
        self.check()?;
        let mut world = self.world.lock().unwrap();
        world.calls.push(("members".into(), channel_id.into(), false));
        Ok(world.members.get(channel_id).cloned())
    }
    fn resolve_channel(&self, reference: &ChannelInput) -> Result<Option<ChannelInfo>, Failure> {
        self.check()?;
        let channel_id = match reference {
            ChannelInput::ChannelID(id) => Some(id.clone()),
            ChannelInput::Page(page) => page.ends_with("@aaa").then(|| A.to_string()),
            ChannelInput::Video(_) => Some(B.to_string()),
        };
        Ok(channel_id.map(|id| ChannelInfo { title: channel_title(&id), avatar_url: Some(format!("https://img/{id}")), handle: Some(format!("@{}", id[2..3].to_lowercase())), channel_id: id }))
    }
    fn watch_page(&self, video_id: &str) -> Result<WatchPage, Failure> {
        self.check()?;
        Ok(WatchPage { video: Some(WatchVideo { video_id: video_id.into(), title: format!("Watch {video_id}"), author_name: Some("Uploader".into()),
            author_channel_id: Some(B.into()), duration: Some(100.0) }), description: Some("About".into()), is_members_only: false })
    }
    fn named_song(&self, video_id: &str) -> Result<Option<NamedSong>, Failure> {
        self.check()?;
        Ok(self.world.lock().unwrap().songs.get(video_id).map(|(title, artist)| NamedSong { title: title.clone(), artist: artist.clone() }))
    }
    fn playlist(&self, list_id: &str, _known: Option<&Known>, _first_page_only: bool) -> Result<FetchedPlaylist, Failure> {
        self.check()?;
        let world = self.world.lock().unwrap();
        let (title, videos) = world.playlists.get(list_id).cloned().ok_or(Failure::NotThere)?;
        Ok(FetchedPlaylist { list_id: list_id.into(), title: Some(title), owner_name: Some("Owner".into()), owner_channel_id: Some(A.into()),
            total_videos: Some(videos.len() as u64), videos, is_complete: true })
    }
    fn thumbnail(&self, _: &str) -> Result<Vec<u8>, Failure> { Err(Failure::NotThere) }
    fn videos_page(&self, channel_id: &str, after: Option<(&str, &str)>) -> Result<VideosPage, Failure> {
        self.check()?;
        let world = self.world.lock().unwrap();
        let pages = world.pages.get(channel_id).ok_or(Failure::NotThere)?;
        // The token is the page's number, as this YouTube counts them.
        let at: usize = after.map_or(0, |(token, _)| token.parse().unwrap());
        Ok(VideosPage { videos: pages[at].clone(), next: (at + 1 < pages.len()).then(|| (at + 1).to_string()), client_version: Some("1.0".into()) })
    }
    fn mix(&self, list_id: &str, _video_id: Option<&str>) -> Result<FetchedPlaylist, Failure> {
        self.check()?;
        let videos = self.world.lock().unwrap().mixes.get(list_id).cloned().ok_or(Failure::NotThere)?;
        Ok(FetchedPlaylist { list_id: list_id.into(), title: Some("Mix - Band".into()), owner_name: None, owner_channel_id: None, total_videos: None, videos, is_complete: true })
    }
}

fn feed_video(n: u32, days_ago: i64) -> FetchedVideo {
    FetchedVideo { video_id: vid(n), channel_id: A.into(), title: format!("Video {n}"), published_at: NOW - days_ago * DAY, updated_at: None,
        details: format!("Description {n}"), view_count: Some(10), is_short: false, is_approximate: false, duration: None, is_members_only: None }
}
fn list_video(n: u32, author: Option<&str>) -> PlaylistVideo {
    PlaylistVideo { video_id: vid(n), title: format!("Listed {n}"), author_name: Some("Someone".into()), author_channel_id: author.map(str::to_string),
        duration: Some(60.0), approximate_age: Some(86_400) }
}

struct Setup { youtube: Arc<FakeYouTube>, library: Handle, clock: Arc<AtomicI64>, events: Arc<Mutex<Vec<Event>>> }

impl Setup {
    fn world(&self) -> std::sync::MutexGuard<'_, World> { self.youtube.world.lock().unwrap() }
    fn feed(&self, channel: &str, videos: Vec<FetchedVideo>) { self.world().feeds.insert(channel.into(), videos); }
    fn list(&self) -> Value { self.library.with(TV, |library| library.list("", false)) }
    fn ids(&self) -> Vec<String> { ids(&self.list()) }
    fn filter(&self, patch: Value) { self.library.with(TV, |library| { library.set_filter(&patch); }); }
    fn video(&self, n: u32) -> Option<super::model::Video> { self.library.with(TV, |library| library.video(&vid(n)).cloned()) }
    fn pass(&self, milliseconds: i64) { self.clock.fetch_add(milliseconds, Ordering::SeqCst); }
}

fn setup() -> Setup {
    let youtube = Arc::new(FakeYouTube::default());
    let clock = Arc::new(AtomicI64::new(NOW));
    let events = Arc::new(Mutex::new(Vec::new()));
    let (ticking, heard) = (clock.clone(), events.clone());
    let library = Handle::new(UserLibrary::empty(NOW), youtube.clone(), Arc::new(move || ticking.load(Ordering::SeqCst)),
        Arc::new(move |event: &Event| heard.lock().unwrap().push(event.clone())));
    Setup { youtube, library, clock, events }
}

fn ids(list: &Value) -> Vec<String> {
    list["sections"].as_array().unwrap().iter().flat_map(|section| section["videos"].as_array().unwrap().iter().map(|video| video["videoID"].as_str().unwrap().to_string())).collect()
}
fn vids(numbers: &[u32]) -> Vec<String> { numbers.iter().map(|n| vid(*n)).collect() }

#[test]
fn subscribing_brings_the_last_week_as_unwatched_and_files_the_rest_as_watched() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 3), feed_video(3, 40), feed_video(4, 400)]);
    let result = s.library.subscribe(TV, "@aaa", Some("Tech"));
    assert_eq!(result, json!({ "status": "added", "channelID": A, "title": "Channel A" }));
    assert_eq!(s.ids(), vids(&[1, 2]));
    s.filter(json!({ "show": "all" }));
    assert_eq!(s.ids().len(), 4);
    assert_eq!(s.library.with(TV, |library| library.folders()), ["Tech"]);
    assert_eq!(s.library.subscribe(TV, "@aaa", None)["status"], "already");
    assert_eq!(s.library.subscribe(TV, "https://vimeo.com/1", None)["error"], "notYouTube");
    // A later refresh still files an old upload as watched, and a new one as unwatched.
    let mut more = vec![feed_video(5, 0), feed_video(6, 90)];
    more.extend(s.world().feeds[A].clone());
    s.feed(A, more);
    s.pass(1000);
    let refreshed = s.library.refresh(TV, None, false);
    assert_eq!(refreshed, json!({ "added": 1, "failed": 0, "offline": false, "total": 1 }));
    s.filter(json!({ "show": "unwatched" }));
    assert_eq!(s.ids(), vids(&[5, 1, 2]));
    assert_eq!(s.library.with(TV, |library| library.sidebar())["counts"]["unwatched"], 3);
    assert!(s.events.lock().unwrap().contains(&Event::Refresh { done: 1, total: 1 }));
    // The avatar came with the channel, so the refresh didn't ask for it again.
    assert_eq!(s.library.with(TV, |library| library.channels())[0]["avatarURL"], format!("https://img/{A}"));
}

#[test]
fn hide_shorts_and_members_only_per_profile() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), FetchedVideo { is_short: true, ..feed_video(2, 1) }, feed_video(3, 1)]);
    s.world().members.insert(A.into(), vec![vid(3)]);
    s.library.subscribe(TV, A, None);
    assert!(s.world().calls.iter().any(|call| call.0 == "feed" && call.2), "reads the long-form feed while Shorts are hidden");
    assert_eq!(s.ids(), vids(&[1]));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "hideShorts": false, "hideMembersOnly": false, "pin": { "salt": "x", "hash": "y" }, "bogus": 1 }))).unwrap();
    assert_eq!(s.ids().len(), 3);
    // The PIN has its own door, and unknown settings are not stored.
    assert_eq!(s.library.with(TV, |library| library.profile("default").settings.len()), 2);
    // Early access ends: a known false clears the flag.
    s.world().members.insert(A.into(), vec![]);
    s.library.refresh(TV, None, false);
    s.library.with(TV, |library| library.set_settings("default", &json!({ "hideMembersOnly": true }))).unwrap();
    assert!(s.ids().contains(&vid(3)));
    // A channel without a members-only list is asked again only after a week.
    s.world().members.remove(A);
    s.library.refresh(TV, None, false);
    let asked = |s: &Setup| s.world().calls.iter().filter(|call| call.0 == "members").count();
    let before = asked(&s);
    s.pass(6 * DAY);
    s.library.refresh(TV, None, false);
    assert_eq!(asked(&s), before);
    s.pass(2 * DAY);
    s.library.refresh(TV, None, false);
    assert_eq!(asked(&s), before + 1);
}

#[test]
fn page_videos_never_overwrite_what_the_feed_stored() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.library.subscribe(TV, A, None);
    let before = s.video(1).unwrap().published_at;
    s.world().from_page = true;
    s.feed(A, vec![
        FetchedVideo { is_approximate: true, details: String::new(), duration: Some(321.0), title: "Other".into(), ..feed_video(1, 5) },
        FetchedVideo { is_approximate: true, details: String::new(), ..feed_video(2, 0) },
    ]);
    s.library.refresh(TV, None, false);
    let video = s.video(1).unwrap();
    assert_eq!((video.published_at, video.details.as_str(), video.title.as_str(), video.duration), (before, "Description 1", "Video 1", Some(321.0)));
    assert!(s.video(2).unwrap().is_approximate);
    // The feed is back: it overwrites the page's estimate.
    s.world().from_page = false;
    s.feed(A, vec![FetchedVideo { details: "Real".into(), ..feed_video(2, 0) }]);
    s.library.refresh(TV, None, false);
    let video = s.video(2).unwrap();
    assert_eq!((video.is_approximate, video.details.as_str()), (false, "Real"));
}

#[test]
fn a_refresh_that_cannot_reach_youtube_changes_nothing_and_says_so() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.library.subscribe(TV, A, None);
    s.world().offline = true;
    let result = s.library.refresh(TV, None, false);
    assert_eq!(result, json!({ "added": 0, "failed": 1, "offline": true, "total": 1 }));
    assert_eq!(s.ids(), vids(&[1]));
    assert_eq!(s.library.subscribe(TV, B, None)["error"], "offline");
    assert_eq!(s.library.lookup(TV, &format!("https://youtu.be/{}", vid(1)))["error"], "offline");
    // A channel YouTube no longer has fails by itself, without failing the others.
    s.world().offline = false;
    s.feed(B, vec![]);
    s.library.subscribe(TV, B, None);
    s.world().feeds.remove(A);
    assert_eq!(s.library.refresh(TV, None, false), json!({ "added": 0, "failed": 1, "offline": false, "total": 2 }));
}

#[test]
fn watched_watch_later_progress_and_history() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 2)]);
    s.library.subscribe(TV, A, None);
    s.library.with(TV, |library| { library.set_watch_later(&vid(2), true); library.save_progress(&vid(1), 120.7, 600.0, false); });
    let first = s.video(1).unwrap();
    assert_eq!((first.position, first.is_watched, first.duration), (120.0, false, Some(600.0)));
    s.pass(5);
    s.library.with(TV, |library| library.save_progress(&vid(2), 590.0, 600.0, false));
    let finished = s.video(2).unwrap();
    assert_eq!((finished.is_watched, finished.watch_later_at, finished.position), (true, None, 0.0));
    s.filter(json!({ "show": "history" }));
    assert_eq!(s.ids(), vids(&[2, 1]));
    s.library.with(TV, |library| library.remove_from_history(&vid(2)));
    assert_eq!(s.ids(), vids(&[1]));
    s.library.with(TV, |library| { library.set_settings("default", &json!({ "markWatchedWhenEnded": false })).unwrap(); library.save_progress(&vid(1), 0.0, 600.0, true); });
    assert!(!s.video(1).unwrap().is_watched);
    s.filter(json!({ "show": "unwatched" }));
    assert_eq!(s.library.with(TV, |library| library.mark_all_watched(Some(&Scope { kind: "channel".into(), value: A.into() }))), 1);
    assert_eq!(s.ids(), Vec::<String>::new());
    // Unwatched again means from the start; a position that isn't a number is no position.
    s.library.with(TV, |library| { library.save_progress(&vid(2), 50.0, 600.0, false); library.set_watched(&[vid(2)], false); });
    assert_eq!(s.video(2).unwrap().position, 0.0);
    s.library.with(TV, |library| library.save_progress(&vid(2), f64::NAN, 600.0, false));
    assert_eq!(s.video(2).unwrap().position, 0.0);
    s.library.with(TV, |library| { library.save_progress("nosuchvideo", 5.0, 9.0, false); library.clear_history(); });
    s.filter(json!({ "show": "history" }));
    assert_eq!(s.ids(), Vec::<String>::new());
}

#[test]
fn each_list_keeps_its_own_grouping_sort_videos_per_group_and_folds() {
    let s = setup();
    s.feed(A, (1..=30).map(|n| feed_video(n, 1)).collect());
    s.feed(B, (31..=33).map(|n| FetchedVideo { channel_id: B.into(), ..feed_video(n, 2) }).collect());
    s.library.subscribe(TV, A, Some("Tech"));
    s.library.subscribe(TV, B, None);
    let showing = |columns: usize, more: &[(&str, u64)]| {
        let showing = Showing { columns, more: more.iter().map(|(group, taps)| (group.to_string(), *taps)).collect() };
        s.library.with(TV, |library| library.list_showing("", false, &showing))
    };
    let shape = |list: &Value| list["sections"].as_array().unwrap().iter()
        .map(|section| (section["key"].as_str().unwrap().to_string(), section["videos"].as_array().unwrap().len(), section["count"].as_u64().unwrap(), section["folded"] == json!(true))).collect::<Vec<_>>();
    let (a, b) = (A.to_string(), B.to_string());
    let filter = || s.library.with(TV, |library| library.filter());

    // Unwatched starts at All, All Videos at 10: hiding new videos would defeat Unwatched.
    assert_eq!((filter().per_group.as_str(), shape(&s.list())), ("all", vec![(a.clone(), 30, 30, false), (b.clone(), 3, 3, false)]));
    s.filter(json!({ "show": "all" }));
    assert_eq!((filter().per_group.as_str(), shape(&s.list())), ("10", vec![(a.clone(), 10, 30, false), (b.clone(), 3, 3, false)]));
    assert_eq!((s.list()["total"].as_u64(), s.list()["limit"].as_u64()), (Some(33), Some(10)));
    // Show More adds the limit again, in that group; a grid rounds up to full rows.
    assert_eq!(shape(&showing(1, &[(A, 1)]))[0], (a.clone(), 20, 30, false));
    assert_eq!(shape(&showing(3, &[]))[0], (a.clone(), 12, 30, false));
    assert_eq!(shape(&showing(3, &[(A, 1)]))[0], (a.clone(), 21, 30, false));
    assert_eq!(shape(&showing(3, &[(A, 99)]))[0], (a.clone(), 30, 30, false));

    // What All Videos is given, Unwatched doesn't get, and the other way round.
    s.filter(json!({ "perGroup": "5", "sort": "oldest", "grouping": "folder" }));
    assert_eq!(shape(&s.list()), vec![("Tech".to_string(), 5, 30, false), (String::new(), 3, 3, false)]);
    s.filter(json!({ "show": "unwatched" }));
    let unwatched = filter();
    assert_eq!((unwatched.per_group.as_str(), unwatched.sort.as_str(), unwatched.grouping.as_str()), ("all", "newest", "channel"));
    s.filter(json!({ "show": "all" }));
    let all = filter();
    assert_eq!((all.per_group.as_str(), all.sort.as_str(), all.grouping.as_str()), ("5", "oldest", "folder"));
    // A value that is none of the choices changes nothing.
    s.filter(json!({ "perGroup": "7", "sort": "sideways" }));
    assert_eq!(filter(), all);

    // One group folded: its videos stay away, its count stays. Folds are kept per
    // grouping, so the channels are open while the folder is folded.
    s.library.with(TV, |library| library.fold_group("Tech"));
    assert_eq!(shape(&s.list()), vec![("Tech".to_string(), 0, 30, true), (String::new(), 3, 3, false)]);
    s.filter(json!({ "grouping": "channel" }));
    assert_eq!(shape(&s.list()), vec![(a.clone(), 5, 30, false), (b.clone(), 3, 3, false)]);
    // Collapse All, then one opened again; a channel followed afterwards arrives folded.
    s.library.with(TV, |library| { library.fold_all_groups(true); library.fold_group(B); });
    assert_eq!(shape(&s.list()), vec![(a.clone(), 0, 30, true), (b.clone(), 3, 3, false)]);
    assert!(filter().folds.is_folded("UCfollowedTomorrow"));
    // Unwatched is still open, and still shows everything.
    s.filter(json!({ "show": "unwatched" }));
    assert_eq!(shape(&s.list()), vec![(a.clone(), 30, 30, false), (b.clone(), 3, 3, false)]);
    s.filter(json!({ "show": "all" }));
    // Narrowed to one channel, the list is one group: no limit and no fold.
    s.filter(json!({ "scope": { "type": "channel", "value": A } }));
    assert_eq!(shape(&s.list()), vec![(a.clone(), 30, 30, false)]);
    assert_eq!(s.list()["oneGroup"], json!(true));
    s.filter(json!({ "scope": null }));
    // Expand All opens every group and forgets the exceptions.
    s.library.with(TV, |library| library.fold_all_groups(false));
    assert_eq!((shape(&s.list()), filter().folds), (vec![(a.clone(), 5, 30, false), (b.clone(), 3, 3, false)], Default::default()));

    // A filter saved before each list had its own gives its one choice to every list.
    s.library.with(TV, |library| {
        let profile = library.state()["profile"]["id"].as_str().unwrap().to_string();
        library.device.filters.insert(profile, json!({ "show": "all", "grouping": "none", "layout": "grid", "sort": "oldest" }));
    });
    let old = filter();
    assert_eq!((old.grouping.as_str(), old.sort.as_str(), old.per_group.as_str(), old.layout.as_str()), ("none", "oldest", "10", "grid"));
    s.filter(json!({ "show": "unwatched" }));
    assert_eq!((filter().grouping.as_str(), filter().sort.as_str()), ("none", "oldest"));
    s.filter(json!({ "grouping": "channel" }));
    s.filter(json!({ "show": "all" }));
    assert_eq!(filter().grouping.as_str(), "none");
}

#[test]
fn folder_icons_are_the_profiles_and_follow_their_folders() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.feed(B, vec![FetchedVideo { channel_id: B.into(), ..feed_video(2, 2) }]);
    s.library.subscribe(TV, A, Some("Tech"));
    s.library.subscribe(TV, B, Some("News"));
    let icons = || s.library.with(TV, |library| library.sidebar())["folderIcons"].clone();
    let kept = || s.library.with(TV, |library| library.state())["profile"]["settings"]["folderIcons"].clone();
    assert_eq!((icons(), kept()), (json!({}), json!({})));

    // By the folder's name, in whatever case it is typed; the plain folder is no entry.
    s.library.with(TV, |library| { library.set_folder_icon("tech", Some("tech")).unwrap(); library.set_folder_icon("News", Some("news")).unwrap(); });
    assert_eq!(icons(), json!({ "News": "news", "Tech": "tech" }));
    s.library.with(TV, |library| library.set_folder_icon("News", Some("folder")).unwrap());
    assert_eq!(icons(), json!({ "Tech": "tech" }));
    assert_eq!(s.library.with(TV, |library| library.set_folder_icon("  ", Some("star"))), Err("empty"));
    // A name from a later version is kept as written; one too long to be a name is refused.
    s.library.with(TV, |library| library.set_folder_icon("News", Some("hologram")).unwrap());
    assert_eq!(icons()["News"], json!("hologram"));
    assert_eq!(s.library.with(TV, |library| library.set_folder_icon("News", Some(&"x".repeat(41)))), Err("invalid"));
    // The list's folder groups carry it.
    s.filter(json!({ "show": "all", "grouping": "folder" }));
    let sections = s.list()["sections"].as_array().unwrap().iter().map(|section| (section["title"].as_str().unwrap().to_string(), section["icon"].clone())).collect::<Vec<_>>();
    assert_eq!(sections, vec![("News".to_string(), json!("hologram")), ("Tech".to_string(), json!("tech"))]);

    // A rename takes the icon along; onto a folder that is there, that one keeps its own.
    s.library.with(TV, |library| library.rename_folder("Tech", "Technology").unwrap());
    assert_eq!(icons(), json!({ "News": "hologram", "Technology": "tech" }));
    s.library.with(TV, |library| library.rename_folder("Technology", "news").unwrap());
    assert_eq!((icons(), s.library.with(TV, |library| library.folders())), (json!({ "News": "hologram" }), vec!["News".to_string()]));
    // A removed folder's icon goes, and a folder of that name made later starts plain.
    s.library.with(TV, |library| library.remove_folder("News"));
    assert_eq!((icons(), kept()), (json!({}), json!({})));
    s.library.with(TV, |library| library.set_folder(A, Some("News")));
    assert_eq!(icons(), json!({}));
    // An icon given before the folder exists waits for it: New Folder sets both.
    s.library.with(TV, |library| { library.set_folder_icon("Films", Some("film")).unwrap(); library.set_folder(B, Some("Films")); });
    assert_eq!(icons(), json!({ "Films": "film" }));
    // Each profile has its own.
    let other = s.library.with(TV, |library| library.create_profile("Sam", false)).unwrap();
    s.library.with(TV, |library| library.switch_profile(&other));
    assert_eq!(icons(), json!({}));
    s.library.with(TV, |library| library.switch_profile("default"));

    // An app that mirrors the library writes them whole through the settings: text
    // to text. Anything else is refused, and null is no icons.
    assert_eq!(s.library.with(TV, |library| library.set_settings("default", &json!({ "folderIcons": ["film"], "hideShorts": false }))), Err("invalid"));
    assert_eq!(kept(), json!({ "Films": "film" }));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "folderIcons": { "Films": "camera", "News": "folder", "Gone": "star" } })).unwrap());
    assert_eq!((kept(), icons()), (json!({ "Films": "camera", "Gone": "star" }), json!({ "Films": "camera" })));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "folderIcons": null })).unwrap());
    assert_eq!(kept(), json!({}));
}

#[test]
fn folder_icons_the_ios_app_kept_for_itself_count_until_one_is_set_here() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.feed(B, vec![FetchedVideo { channel_id: B.into(), ..feed_video(2, 2) }]);
    s.library.subscribe(TV, A, Some("Tech"));
    s.library.subscribe(TV, B, Some("News"));
    let icons = || s.library.with(TV, |library| library.sidebar())["folderIcons"].clone();
    let stored = || s.library.with(TV, |library| library.profile("default").settings.clone());
    // The iOS app's own copy, as its builds from before the shared key send it.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "ios": { "folderIcons": { "Tech": "tech", "News": "news" }, "buttons": [1, 2] } })).unwrap());
    assert_eq!(icons(), json!({ "News": "news", "Tech": "tech" }));
    assert!(stored().get("folderIcons").is_none());
    // It still counts while it is the only one: a change on the phone shows here.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "ios": { "folderIcons": { "Tech": "code", "News": "news" } } })).unwrap());
    assert_eq!(icons()["Tech"], json!("code"));
    // One set here: the shared key holds them all from then on, and the phone's old
    // copy is left as the phone wrote it.
    s.library.with(TV, |library| library.set_folder_icon("News", Some("world")).unwrap());
    assert_eq!((icons(), stored()["folderIcons"].clone()), (json!({ "News": "world", "Tech": "code" }), json!({ "News": "world", "Tech": "code" })));
    assert_eq!(stored()["ios"], json!({ "folderIcons": { "Tech": "code", "News": "news" }, "buttons": [1, 2] }));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "ios": { "folderIcons": { "Tech": "star" } } })).unwrap());
    assert_eq!(icons(), json!({ "News": "world", "Tech": "code" }));
    // Taking the last one away here doesn't bring the phone's copy back.
    s.library.with(TV, |library| { library.set_folder_icon("News", None).unwrap(); library.set_folder_icon("Tech", None).unwrap(); });
    assert_eq!(icons(), json!({}));
    // It goes with the library in a backup and comes back.
    s.library.with(TV, |library| library.set_folder_icon("Tech", Some("tech")).unwrap());
    let backup = s.library.with(TV, |library| library.export_backup());
    s.library.with(TV, |library| { library.remove_folder("Tech"); library.import_backup(&backup).unwrap(); });
    assert_eq!(icons(), json!({ "Tech": "tech" }));
}

#[test]
fn a_lyrics_request_names_the_song_youtube_does_only_where_lyrics_may_be_asked() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 1)]);
    s.library.subscribe(TV, A, None);
    let (music, _) = s.library.with(TV, |library| library.create_playlist("Songs", PlaylistKind::Music, Some(&vid(1)), None)).unwrap();
    let (videos, _) = s.library.with(TV, |library| library.create_playlist("Clips", PlaylistKind::Videos, Some(&vid(2)), None)).unwrap();
    s.world().songs.insert(vid(1), ("Paper Lanterns (Live)".into(), "The Harbor Lights".into()));
    let request = |video: u32, playlist: &str, with_song: bool| s.library.lyrics_request(TV, &vid(video), Some(playlist), with_song);
    // Lyrics from LRCLIB are off until the profile turns them on: nothing, and no page is read.
    assert_eq!(request(1, &music, true), Value::Null);
    s.library.with(TV, |library| library.set_settings("default", &json!({ "lyricsLookup": true })).unwrap());
    // The title and the uploader, as before; the song only when it is asked for.
    let plain = request(1, &music, false);
    assert_eq!((plain["title"].as_str(), plain["channel"].as_str(), plain.get("song")), (Some("Video 1"), Some("Channel A"), None));
    assert_eq!(request(1, &music, true)["song"], json!({ "title": "Paper Lanterns (Live)", "artist": "The Harbor Lights" }));
    // A video that isn't in a Music playlist is never asked about, whatever its page names.
    s.world().songs.insert(vid(2), ("Low Tide".into(), "The Harbor Lights".into()));
    assert_eq!(request(2, &videos, true), Value::Null);
    assert_eq!(request(2, &music, true), Value::Null);
    // A page with no Music card names none; a page that can't be read is not "none".
    s.library.with(TV, |library| library.add_items(&music, &vids(&[2])));
    s.world().songs.remove(&vid(2));
    let none = request(2, &music, true);
    assert_eq!((none["song"].clone(), none.get("songError")), (Value::Null, None));
    s.world().offline = true;
    let unread = request(1, &music, true);
    assert_eq!((unread.get("song"), unread["songError"].as_str(), unread["title"].as_str()), (None, Some("offline"), Some("Video 1")));
}

#[test]
fn grouping_scope_and_search() {
    let s = setup();
    s.feed(A, vec![FetchedVideo { title: "Árvíztűrő gép".into(), ..feed_video(1, 1) }]);
    s.feed(B, vec![FetchedVideo { channel_id: B.into(), ..feed_video(2, 2) }]);
    s.library.subscribe(TV, A, Some("Tech"));
    s.library.subscribe(TV, B, None);
    let titles = |s: &Setup| s.list()["sections"].as_array().unwrap().iter().map(|section| section["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(titles(&s), ["Channel A", "Channel B"]);
    s.filter(json!({ "grouping": "folder" }));
    assert_eq!(titles(&s), ["Tech", ""]);
    s.filter(json!({ "grouping": "none", "sort": "oldest" }));
    assert_eq!(s.ids(), vids(&[2, 1]));
    s.filter(json!({ "scope": { "type": "folder", "value": "Tech" } }));
    let list = s.list();
    assert_eq!((ids(&list), list["scopeTitle"].as_str()), (vids(&[1]), Some("Tech")));
    // Each list's count inside the folder: what its tabs show.
    assert_eq!(list["scopeCounts"], json!({ "unwatched": 1, "all": 1, "watchLater": 0, "history": 0 }));
    s.library.with(TV, |library| library.set_watched(&vids(&[1]), true));
    assert_eq!(s.list()["scopeCounts"], json!({ "unwatched": 0, "all": 1, "watchLater": 0, "history": 0 }));
    s.library.with(TV, |library| library.set_watched(&vids(&[1]), false));
    let search = |text: &str| ids(&s.library.with(TV, |library| library.list(text, false)));
    assert_eq!(search("arvizturo"), vids(&[1]));
    assert_eq!(search("channel b"), vids(&[2]));
    // Every word, in any order, each in the title or in the channel's name.
    assert_eq!(search("B  CHANNEL"), vids(&[2]));
    assert_eq!(search("gep arviz"), vids(&[1]));
    assert_eq!(search("gép channel a"), vids(&[1]));
    assert_eq!(search("gep channel b"), Vec::<String>::new());
    // Only spaces is no search: the list as it is.
    assert_eq!(search("   "), vids(&[1]));
    assert_eq!(search("nothing like it"), Vec::<String>::new());
    // Renaming onto another folder merges; the scope follows the name.
    s.library.with(TV, |library| { library.set_folder(B, Some("News")); library.rename_folder("Tech", "news").unwrap(); });
    assert_eq!(s.library.with(TV, |library| library.folders()), ["News"]);
    assert_eq!(s.library.with(TV, |library| library.filter().scope), Some(Scope { kind: "folder".into(), value: "News".into() }));
    assert_eq!(s.library.with(TV, |library| library.rename_folder("News", "  ")), Err("empty"));
    s.library.with(TV, |library| library.unsubscribe(A));
    assert_eq!(s.video(1), None);
    // A filter value that isn't one is not taken; a scope that is gone is dropped.
    s.filter(json!({ "show": "everything", "scope": { "type": "channel", "value": A } }));
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.show.as_str(), filter.scope), ("unwatched", None));
}

#[test]
fn the_playlists_opened_last_all_playlists_and_several_played_as_one() {
    let s = setup();
    s.feed(A, (1..=9).map(|n| feed_video(n, 1)).collect());
    s.library.subscribe(TV, A, None);
    let make = |name: &str, kind: PlaylistKind, videos: &[u32]| {
        let (id, _) = s.library.with(TV, |library| library.create_playlist(name, kind, None, None)).unwrap();
        s.library.with(TV, |library| library.add_items(&id, &vids(videos)));
        id
    };
    let names = ["Ambient", "Blues", "Cooking", "Drone", "Electro", "Folk Night", "Guitar"];
    let made: Vec<String> = names.iter().map(|name| make(name, PlaylistKind::Videos, &[])).collect();
    let sidebar = || s.library.with(TV, |library| library.sidebar());
    let shown = || sidebar()["shownPlaylists"].as_array().unwrap().iter().map(|id| names[made.iter().position(|other| other == id.as_str().unwrap()).unwrap()]).collect::<Vec<_>>();

    // More than fit: the first five by name until something is opened, then the ones
    // opened last, still in the order they are listed in.
    assert_eq!((shown(), &sidebar()["offersAllPlaylists"]), (vec!["Ambient", "Blues", "Cooking", "Drone", "Electro"], &json!(true)));
    s.filter(json!({ "playlistID": made[6] }));
    s.filter(json!({ "playlistID": made[5] }));
    assert_eq!(shown(), ["Ambient", "Blues", "Cooking", "Folk Night", "Guitar"]);
    // Every way of opening one counts, and a deleted one gives its place away.
    s.filter(json!({ "show": "all", "playlistID": null }));
    assert_eq!(shown(), ["Ambient", "Blues", "Cooking", "Folk Night", "Guitar"]);
    s.library.with(TV, |library| library.delete_playlist(&made[5]));
    assert_eq!(shown(), ["Ambient", "Blues", "Cooking", "Drone", "Guitar"]);
    // What one device opened is its own.
    assert_eq!(s.library.with("phone", |library| library.sidebar())["shownPlaylists"].as_array().unwrap().len(), 5);
    assert_eq!(s.library.with("phone", |library| library.sidebar())["shownPlaylists"][3], json!(made[3]));

    // All Playlists finds by every word of the name, in any order.
    let found = |text: &str| s.library.with(TV, |library| library.all_playlists(text))["playlists"].as_array().unwrap().iter().map(|playlist| playlist["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(found("").len(), 6);
    assert_eq!(found("gui"), ["Guitar"]);
    let night = make("Night Radio", PlaylistKind::Music, &[7, 8]);
    assert_eq!(found("radio NIGHT"), ["Night Radio"]);
    assert!(found("radio day").is_empty());

    // A mix: playlist by playlist as listed, whatever the order of ticking, each video once.
    s.library.with(TV, |library| { library.add_items(&made[0], &vids(&[1, 2, 3])); library.add_items(&made[2], &vids(&[3, 4, 1])); });
    s.filter(json!({ "mix": [made[2], made[0]] }));
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.mix.clone(), filter.playlist_id.clone()), (Some(vec![made[0].clone(), made[2].clone()]), None));
    let list = s.list();
    assert_eq!((ids(&list), list["mix"]["count"].as_u64(), list["mix"]["kind"].as_str(), list["mix"]["sharedKind"].as_str()), (vids(&[1, 2, 3, 4]), Some(4), Some("videos"), Some("videos")));
    assert_eq!(list["mix"]["playlists"].as_array().unwrap().iter().map(|playlist| playlist["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Ambient", "Cooking"]);
    assert!(list["playlist"].is_null());
    // A search within it, like a playlist's.
    assert_eq!(ids(&s.library.with(TV, |library| library.list("video 4", false))), vids(&[4]));
    // It plays what it shows, by its own Shuffle and Repeat, which are this device's.
    let queue = |video: u32| s.library.with(TV, |library| library.queue(&vid(video), &json!({ "mix": true })));
    let played = |queue: &Value| queue["videos"].as_array().unwrap().iter().map(|video| video["videoID"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!((played(&queue(3)), queue(3)["index"].as_u64(), queue(3)["repeatMode"].as_str(), queue(3)["playlistID"].is_null()), (vids(&[1, 2, 3, 4]), Some(2), Some("off"), true));
    assert_eq!(queue(3)["mix"], json!([made[0], made[2]]));
    s.library.with(TV, |library| library.set_mix_settings(&json!({ "shuffles": true, "repeatMode": "all", "kind": "music" })));
    assert_eq!((queue(3)["videos"][0]["videoID"].as_str().map(str::to_string), queue(3)["index"].as_u64(), queue(3)["repeatMode"].as_str(), queue(3)["kind"].as_str()), (Some(vid(3)), Some(0), Some("all"), Some("videos")));
    assert_eq!(s.library.with(TV, |library| library.playlist(&made[0]).unwrap().settings.get("shuffles").cloned()), None);
    s.library.with(TV, |library| library.set_mix_settings(&json!({ "shuffles": false, "repeatMode": "sideways" })));
    assert_eq!((s.list()["mix"]["shuffles"].as_bool(), s.list()["mix"]["repeatMode"].as_str()), (Some(false), Some("all")));

    // A mix of both kinds: a song stays a song, by the Music playlist it is from; a
    // video that is also in a video playlist of the mix is a video.
    s.library.with(TV, |library| library.add_items(&night, &vids(&[1])));
    s.filter(json!({ "mix": [night, made[0]] }));
    let list = s.list();
    let songs: Vec<(String, bool, Value)> = list["sections"][0]["videos"].as_array().unwrap().iter()
        .map(|video| (video["videoID"].as_str().unwrap().to_string(), video["isSong"] == json!(true), video["fromPlaylistID"].clone())).collect();
    assert_eq!(songs, vec![(vid(1), false, Value::Null), (vid(2), false, Value::Null), (vid(3), false, Value::Null), (vid(7), true, json!(night)), (vid(8), true, json!(night))]);
    assert_eq!((list["mix"]["kind"].as_str(), list["mix"]["sharedKind"].as_str()), (Some("videos"), None));
    assert_eq!(queue(7)["videos"][3]["isSong"], json!(true));

    // Save as Playlist: a mix of both kinds must be told what it plays as; then a
    // copy with the mix's videos, Shuffle and Repeat opens in its place.
    assert_eq!(s.library.with(TV, |library| library.save_as_playlist("Workout", None)), Err("kind"));
    assert_eq!(s.library.with(TV, |library| library.save_as_playlist("ambient", Some(PlaylistKind::Music))), Err("taken"));
    let (saved, _) = s.library.with(TV, |library| library.save_as_playlist(" Workout ", Some(PlaylistKind::Music))).unwrap();
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.playlist_id.as_deref(), filter.mix), (Some(saved.as_str()), None));
    let list = s.list();
    assert_eq!((ids(&list), list["playlist"]["name"].as_str(), list["playlist"]["kind"].as_str(), list["playlist"]["repeatMode"].as_str()), (vids(&[1, 2, 3, 7, 8]), Some("Workout"), Some("music"), Some("all")));
    // A copy: what its playlists get later stays theirs.
    s.library.with(TV, |library| library.add_items(&night, &vids(&[9])));
    assert_eq!(s.ids(), vids(&[1, 2, 3, 7, 8]));
    // Every playlist of a mix Music: it is music, and is saved as Music without a question.
    let more = make("More Music", PlaylistKind::Music, &[5]);
    s.filter(json!({ "mix": [night, more] }));
    assert_eq!((s.list()["mix"]["kind"].as_str(), s.list()["mix"]["sharedKind"].as_str()), (Some("music"), Some("music")));
    assert!(s.library.with(TV, |library| library.save_as_playlist("All of It", None)).is_ok());

    // Until another list is chosen: a layout keeps the mix, a list ends it.
    s.filter(json!({ "mix": [night, more] }));
    s.filter(json!({ "layout": "list" }));
    assert!(s.library.with(TV, |library| library.filter()).mix.is_some());
    // A playlist deleted meanwhile leaves the mix; one left is that playlist; none is no mix.
    s.library.with(TV, |library| library.delete_playlist(&more));
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.mix, filter.playlist_id.as_deref()), (None, Some(night.as_str())));
    s.filter(json!({ "mix": [made[0]] }));
    assert_eq!(s.library.with(TV, |library| library.filter()).playlist_id.as_deref(), Some(made[0].as_str()));
    s.filter(json!({ "mix": [made[0], made[2]] }));
    s.filter(json!({ "show": "all" }));
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.mix, filter.playlist_id), (None, None));
    // With nothing of the kind open there is nothing to save.
    assert_eq!(s.library.with(TV, |library| library.save_as_playlist("Nothing", None)), Err("notFound"));
}

#[test]
fn keep_videos_removes_old_untouched_videos_after_a_refresh_and_when_the_setting_changes() {
    let s = setup();
    // A channel that uploads every 30 days, 45 videos back: the feed lists them all once.
    s.feed(A, (1..=45).map(|n| feed_video(n, i64::from(n - 1) * 30)).collect());
    s.library.subscribe(TV, A, None);
    let all = || { s.filter(json!({ "show": "all", "grouping": "none", "perGroup": "all" })); s.ids() };
    // A year until one is chosen: the 30 newest stay however old, the 15 past them go.
    assert_eq!(s.library.with(TV, |library| library.state())["profile"]["settings"]["keepVideos"], Value::Null);
    assert_eq!(all(), vids(&(1..=30).collect::<Vec<_>>()));

    // What is yours stays forever: played, saved for later, in a playlist, stopped partway.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "forever" })).unwrap());
    s.library.refresh(TV, None, false);
    assert_eq!(all().len(), 45, "Forever removes nothing, and the feed brought them back");
    assert!(s.video(40).unwrap().is_watched, "older than the channel was followed: watched");
    let (playlist, _) = s.library.with(TV, |library| library.create_playlist("Kept", PlaylistKind::Videos, Some(&vid(41)), None)).unwrap();
    s.library.with(TV, |library| { library.note_played(&vid(42)); library.set_watch_later(&vid(43), true); library.save_progress(&vid(44), 30.0, 600.0, false); });
    // Choosing a shorter period is asked first, with how many would go, and removes at once.
    let count = |period: &str| s.library.with(TV, |library| library.keep_videos_count("default", &json!(period)));
    assert_eq!((count("forever"), count("oneYear"), count("threeMonths"), count("twoYears")), (0, 11, 11, 0));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "oneYear" })).unwrap());
    assert_eq!(all(), vids(&(1..=30).chain(41..=44).collect::<Vec<_>>()));
    assert_eq!(s.library.with(TV, |library| library.playlist_videos(&playlist).len()), 1, "playlists never change");
    // A period that is no name is none chosen; a later version's name is kept as written and removes nothing.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": 5 })).unwrap());
    assert_eq!(s.library.with(TV, |library| library.profile("default").settings.get("keepVideos").cloned()), Some(json!("oneYear")));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "twoYears" })).unwrap());
    assert_eq!(s.library.with(TV, |library| library.profile("default").settings.get("keepVideos").cloned()), Some(json!("twoYears")));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "oneYear" })).unwrap());

    // A refresh never brings one back as new: the feed still lists the old ones, they
    // arrive watched and go again, and nothing shows in Unwatched.
    let refreshed = s.library.refresh(TV, None, false);
    assert_eq!(refreshed["added"], 0);
    assert_eq!(all(), vids(&(1..=30).chain(41..=44).collect::<Vec<_>>()));
    // Three months keeps the 30 newest too: 91 days hold four of these.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "threeMonths" })).unwrap());
    assert_eq!(all().len(), 34);
    // Another profile keeps its own: nothing of it is touched.
    let other = s.library.with(TV, |library| library.create_profile("Sam", false)).unwrap();
    s.library.with(TV, |library| library.switch_profile(&other));
    s.library.subscribe(TV, A, None);
    assert_eq!(all().len(), 30);
    s.library.with(TV, |library| library.switch_profile("default"));
    assert_eq!(all().len(), 34);
}

#[test]
fn a_video_of_no_followed_channel_that_nothing_shows_goes_a_day_later() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.library.subscribe(TV, A, None);
    let link = |n: u32| Incoming { video_id: vid(n), title: format!("Linked {n}"), author_name: Some("Someone".into()), author_channel_id: None, duration: None, approximate_age: None };
    let has = |n: u32| s.video(n).is_some();
    // Four videos from links: one played, one in a playlist, one saved for later, one left alone.
    s.library.with(TV, |library| { for n in 2..=5 { library.add_video(&link(n), None); } });
    let (playlist, _) = s.library.with(TV, |library| library.create_playlist("Linked", PlaylistKind::Videos, Some(&vid(3)), None)).unwrap();
    s.library.with(TV, |library| { library.note_played(&vid(2)); library.set_watch_later(&vid(4), true); });
    // Added a moment ago: it may be about to be played or listed, so a refresh leaves it.
    s.library.refresh(TV, None, false);
    assert!((2..=5).all(has));
    // A day later nothing shows it: it goes, whatever the period, and what is yours stays.
    s.pass(2 * DAY);
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "forever" })).unwrap());
    assert_eq!((has(2), has(3), has(4), has(5), has(1)), (true, true, true, false, true));
    // Taken out of its playlist and never played, a video is nobody's: it goes with the next refresh.
    s.library.with(TV, |library| library.remove_item(&playlist, &vid(3)));
    s.library.refresh(TV, None, false);
    assert_eq!((has(2), has(3), has(4)), (true, false, true));
    // A video whose channel was unfollowed while it was in Watch Later stays; out of it, it goes.
    s.library.with(TV, |library| { library.set_watch_later(&vid(1), true); library.unsubscribe(A); });
    s.library.refresh(TV, None, false);
    assert!(has(1));
    s.library.with(TV, |library| library.set_watch_later(&vid(1), false));
    s.library.refresh(TV, None, false);
    assert!(!has(1));
}

#[test]
fn a_channels_older_videos_come_live_and_are_saved_only_when_played_or_listed() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 2)]);
    s.library.subscribe(TV, A, None);
    let page_video = |n: u32, days_ago: i64| FetchedVideo { is_approximate: true, details: String::new(), duration: Some(600.0), ..feed_video(n, days_ago) };
    // The channel's Videos tab: what the library has, then two pages of older uploads.
    s.world().pages.insert(A.into(), vec![vec![page_video(1, 1), page_video(2, 2)], vec![page_video(3, 400), page_video(4, 500)], vec![page_video(5, 900)]]);
    let ids = |answer: &Value| answer["videos"].as_array().unwrap().iter().map(|video| video["videoID"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let after = |answer: &Value| answer["next"]["token"].as_str().map(str::to_string).zip(answer["next"]["clientVersion"].as_str().map(str::to_string));
    let older = |next: &Option<(String, String)>| s.library.older_videos(TV, A, next.as_ref().map(|(token, version)| (token.as_str(), version.as_str())));

    // The first page holds only what the library has: it is passed over, and the answer is the next.
    let first = older(&None);
    assert_eq!((ids(&first), after(&first)), (vids(&[3, 4]), Some(("2".to_string(), "1.0".to_string()))));
    let video = &first["videos"][0];
    assert_eq!((&video["channelTitle"], &video["isOlder"], &video["isWatched"], &video["duration"]), (&json!("Channel A"), &json!(true), &json!(true), &json!(600.0)));
    // Shown, not saved: the library is as it was.
    assert!(s.video(3).is_none());
    let last = older(&after(&first));
    assert_eq!((ids(&last), last["next"].clone()), (vids(&[5]), Value::Null));

    // Played: it is saved as the channel's, watched, and is the person's from then on.
    s.library.with(TV, |library| {
        library.add_video(&Incoming { video_id: vid(3), title: "Video 3".into(), author_name: Some("Channel A".into()), author_channel_id: Some(A.into()), duration: Some(600.0), approximate_age: Some(400 * 86_400) }, None);
        library.note_played(&vid(3));
    });
    let saved = s.video(3).unwrap();
    assert_eq!((saved.channel_id.as_deref(), saved.is_watched, saved.is_approximate), (Some(A), true, true));
    // It shows in the channel's own list now, and no longer among the older ones.
    assert_eq!(ids(&older(&None)), vids(&[4]));
    // Keep Videos leaves it: it was played. One only looked at was never there to remove.
    s.library.with(TV, |library| library.set_settings("default", &json!({ "keepVideos": "threeMonths" })).unwrap());
    assert!(s.video(3).is_some());

    // A profile that hides members-only videos isn't shown them here either.
    s.world().pages.insert(A.into(), vec![vec![FetchedVideo { is_members_only: Some(true), ..page_video(6, 600) }, page_video(7, 700)]]);
    assert_eq!(ids(&older(&None)), vids(&[7]));
    // Every page holds only what the library has: nothing, and nothing more to ask for.
    s.world().pages.insert(A.into(), vec![vec![page_video(1, 1)], vec![page_video(2, 2)]]);
    let none = older(&None);
    assert_eq!((ids(&none), none["next"].clone()), (Vec::<String>::new(), Value::Null));
    // More such pages than one answer reads: none yet, and where to go on from.
    s.world().pages.insert(A.into(), (0..6).map(|_| vec![page_video(1, 1)]).collect());
    let passed = older(&None);
    assert_eq!((ids(&passed), after(&passed)), (Vec::<String>::new(), Some(("4".to_string(), "1.0".to_string()))));
    // A channel the profile doesn't follow, and YouTube not answering.
    assert_eq!(s.library.older_videos(TV, B, None), json!({ "error": "notFound" }));
    s.world().offline = true;
    assert_eq!(older(&None), json!({ "error": "offline" }));
}

#[test]
fn playlists_own_ordered_shared_and_the_queue_they_play_as() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 2), feed_video(3, 3)]);
    s.library.subscribe(TV, A, None);
    let (id, _) = s.library.with(TV, |library| library.create_playlist("Road Trip", PlaylistKind::Videos, Some(&vid(1)), None)).unwrap();
    assert_eq!(s.library.with(TV, |library| library.create_playlist("road trip", PlaylistKind::Videos, None, None)), Err("taken"));
    assert_eq!(s.library.with(TV, |library| library.create_playlist("  ", PlaylistKind::Videos, None, None)), Err("empty"));
    s.library.with(TV, |library| library.add_items(&id, &vids(&[2, 3, 2])));
    s.filter(json!({ "playlistID": id }));
    assert_eq!(s.ids(), vids(&[1, 2, 3]));
    s.library.with(TV, |library| { library.move_item(&id, &vid(3), "top"); library.move_item(&id, &vid(1), "down"); });
    assert_eq!(s.ids(), vids(&[3, 2, 1]));
    // Eighty moves use up every gap between the keys: the list renumbers and stays in order.
    s.library.with(TV, |library| for i in 0..80 { library.move_item(&id, &vid(1), if i % 2 == 1 { "down" } else { "up" }); });
    assert_eq!(s.ids(), vids(&[3, 2, 1]));
    s.library.with(TV, |library| { library.move_item(&id, &vid(3), "up"); library.move_item(&id, &vid(1), "bottom"); library.move_item(&id, &vid(2), "sideways"); });
    assert_eq!(s.ids(), vids(&[3, 2, 1]));
    assert_eq!(s.library.with(TV, |library| library.playlist_picker(&vid(2)))[0]["contains"], true);
    assert_eq!(s.list()["playlist"]["count"], 3);

    let queue = s.library.with(TV, |library| library.queue(&vid(2), &json!({ "playlistID": id })));
    assert_eq!((ids(&json!({ "sections": [{ "videos": queue["videos"] }] })), queue["index"].as_u64()), (vids(&[3, 2, 1]), Some(1)));
    s.library.with(TV, |library| library.set_playlist_settings(&id, &json!({ "shuffles": true, "repeatMode": "all", "kind": "music", "seenVideoIDs": ["x"] })));
    let queue = s.library.with(TV, |library| library.queue(&vid(2), &json!({ "playlistID": id })));
    assert_eq!((queue["videos"][0]["videoID"].as_str().unwrap(), &queue["index"], &queue["repeatMode"], &queue["kind"], &queue["title"]), (vid(2).as_str(), &json!(0), &json!("all"), &json!("music"), &json!("Road Trip")));
    assert_eq!(s.library.with(TV, |library| library.queue(&vid(2), &Value::Null))["videos"].as_array().unwrap().len(), 1);
    assert_eq!(s.library.with(TV, |library| library.queue("nosuchvideo", &Value::Null))["videos"], json!([]));
    // Watch Later plays on like a playlist, in the order things were saved.
    s.library.with(TV, |library| library.set_watch_later(&vid(3), true));
    s.pass(10);
    s.library.with(TV, |library| library.set_watch_later(&vid(1), true));
    let later = s.library.with(TV, |library| library.queue(&vid(1), &json!({ "watchLater": true })));
    assert_eq!((later["videos"].as_array().unwrap().len(), &later["index"], &later["playlistID"]), (2, &json!(1), &Value::Null));

    let sent = s.library.with(TV, |library| library.share_link(&id));
    assert_eq!((&sent["count"], &sent["total"]), (&json!(3), &json!(3)));
    let link = sent["link"].as_str().unwrap().to_string();
    let other = s.library.with(TV, |library| library.create_profile("Kid", true)).unwrap();
    s.library.with(TV, |library| library.switch_profile(&other));
    let question = s.library.lookup(TV, &link);
    assert_eq!(question, json!({ "type": "shared", "link": link, "title": "Road Trip", "count": 3, "kind": "music", "existing": null, "profileName": "Kid", "firstVideoID": vid(3) }));
    let added = s.library.with(TV, |library| library.add_shared(&link));
    s.filter(json!({ "playlistID": added["id"], "show": "all" }));
    let copy = s.list();
    assert_eq!(ids(&copy), vids(&[3, 2, 1]));
    assert_eq!(copy["sections"][0]["videos"][0]["channelTitle"], "Channel A");
    // Channel-less videos stay out of the person's channel lists.
    s.filter(json!({ "playlistID": null }));
    assert_eq!(s.ids(), Vec::<String>::new());
    assert_eq!(s.library.lookup(TV, &link[..link.len() - 9])["error"], "damagedShared");
    assert_eq!(s.library.with(TV, |library| library.add_shared("https://youtu.be/x"))["error"], "damagedShared");
}

#[test]
fn following_a_youtube_playlist_is_add_only() {
    let s = setup();
    let list = "PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr";
    let link = format!("https://www.youtube.com/playlist?list={list}");
    s.world().playlists.insert(list.into(), ("Songs".into(), vec![list_video(1, None), list_video(2, None), list_video(3, None)]));
    let question = s.library.lookup(TV, &link);
    assert_eq!((&question["type"], &question["title"], &question["count"], &question["ownerChannelID"]), (&json!("playlist"), &json!("Songs"), &json!(3), &json!(A)));
    let followed = s.library.follow_playlist(TV, list, Some(&format!("https://music.youtube.com/playlist?list={list}")));
    assert_eq!((&followed["status"], &followed["count"]), (&json!("added"), &json!(3)));
    let id = followed["id"].as_str().unwrap().to_string();
    assert_eq!(s.library.with(TV, |library| library.sidebar())["playlists"][0], json!({ "id": id, "name": "Songs", "kind": "music", "count": 3, "isFollowed": true }));
    assert_eq!(s.library.follow_playlist(TV, list, None)["status"], "already");
    assert_eq!(s.library.lookup(TV, &link)["existing"]["id"], id.as_str());

    s.library.with(TV, |library| library.remove_item(&id, &vid(2)));
    s.world().playlists.get_mut(list).unwrap().1 = vec![list_video(4, None), list_video(1, None), list_video(2, None), list_video(3, None)];
    assert_eq!(s.library.refresh_playlist(TV, &id, 0), 1);
    s.filter(json!({ "playlistID": id }));
    assert_eq!(s.ids(), vids(&[1, 3, 4]), "new ones land at the end, a removed one stays removed");
    assert_eq!(s.library.refresh_playlist(TV, &id, 60_000), 0, "read moments ago: not asked again");

    // Following the uploader later adopts the rows.
    s.world().playlists.get_mut(list).unwrap().1.push(list_video(5, Some(B)));
    s.library.refresh_playlist(TV, &id, 0);
    assert_eq!(s.video(5).unwrap().channel_id, None);
    s.feed(B, vec![]);
    s.library.subscribe(TV, B, None);
    assert_eq!(s.video(5).unwrap().channel_id.as_deref(), Some(B));

    s.library.with(TV, |library| { library.save_progress(&vid(1), 10.0, 60.0, false); library.delete_playlist(&id); });
    assert!(s.video(1).is_some(), "played is kept");
    assert_eq!(s.video(3), None);
    assert!(s.video(5).is_some(), "a followed channel keeps its video");
    assert_eq!(s.library.with(TV, |library| library.filter().playlist_id), None);
    assert_eq!(s.library.lookup(TV, "https://www.youtube.com/playlist?list=PLxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx")["error"], "playlistNotFound");
    assert_eq!(s.library.lookup(TV, "https://www.youtube.com/playlist?list=WL")["error"], "personalList");
    // What can't be followed isn't asked of YouTube at all.
    for bad in ["WL", "RDEMhmb8DugJKooMDZh4c1I59g", "not a list!"] { assert_eq!(s.library.follow_playlist(TV, bad, None)["error"], "playlistNotFound"); }
}

/// What a link's card shows, as the iOS app draws it: a channel's picture, handle and
/// folder; the list a video was opened in; a picture for every list.
#[test]
fn a_links_card_names_what_was_found_as_on_ios() {
    let s = setup();
    let card = s.library.lookup(TV, "@aaa");
    assert_eq!(card["channel"], json!({ "channelID": A, "title": channel_title(A), "avatarURL": format!("https://img/{A}"), "handle": format!("@{}", A[2..3].to_lowercase()) }));
    assert_eq!(card["following"], Value::Null);
    s.feed(A, vec![]);
    s.library.subscribe(TV, A, Some("Tech"));
    assert_eq!(s.library.lookup(TV, "@aaa")["following"], json!({ "title": channel_title(A), "folder": "Tech" }));
    // YouTube out of reach: the question is asked as before, without a card.
    s.world().offline = true;
    assert_eq!(s.library.lookup(TV, "@aaa"), json!({ "type": "channel", "link": "@aaa" }));
    s.world().offline = false;

    // A video opened in a playlist: the playlist around it, the likely answer.
    let list = "PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr";
    s.world().playlists.insert(list.into(), ("Songs".into(), vec![list_video(1, None), list_video(2, None)]));
    let link = format!("https://www.youtube.com/watch?v={}&list={list}", vid(2));
    assert_eq!(s.library.lookup(TV, &link)["list"], json!({ "listID": list, "kind": "playlist", "title": "Songs", "count": 2, "ownerName": "Owner",
        "ownerChannelID": A, "firstVideoID": vid(1), "existing": null }));
    // Once followed, the playlist as the library has it.
    let followed = s.library.follow_playlist(TV, list, None);
    let existing = json!({ "id": followed["id"], "name": "Songs", "count": 2, "firstVideoID": vid(1) });
    assert_eq!(s.library.lookup(TV, &link)["list"], json!({ "listID": list, "kind": "playlist", "existing": existing }));
    assert_eq!(s.library.lookup(TV, &format!("https://www.youtube.com/playlist?list={list}"))["existing"], existing);
    let fresh = s.library.lookup(TV, "https://www.youtube.com/playlist?list=PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(fresh["error"], "playlistNotFound");
    s.world().playlists.insert("PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(), ("More".into(), vec![list_video(5, None)]));
    assert_eq!(s.library.lookup(TV, "https://www.youtube.com/playlist?list=PLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")["firstVideoID"], json!(vid(5)));

    // In a mix: the video it was opened from is the mix's first.
    let mix = "RDEMhmb8DugJKooMDZh4c1I59g";
    s.world().mixes.insert(mix.into(), vec![list_video(3, None), list_video(4, None)]);
    let card = s.library.lookup(TV, &format!("https://www.youtube.com/watch?v={}&list={mix}", vid(4)));
    assert_eq!((&card["list"]["title"], &card["list"]["count"], &card["list"]["firstVideoID"]), (&json!("Mix - Band"), &json!(2), &json!(vid(4))));
    // A list YouTube can't read now, or an account's: only its ID and kind, as before.
    let unread = "PLbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    assert_eq!(s.library.lookup(TV, &format!("https://www.youtube.com/watch?v={}&list={unread}", vid(1)))["list"], json!({ "listID": unread, "kind": "playlist" }));
    assert_eq!(s.library.lookup(TV, &format!("https://www.youtube.com/watch?v={}&list=WL", vid(1)))["list"], json!({ "listID": "WL", "kind": "personal" }));
}

#[test]
fn a_mix_is_saved_as_a_copy_a_video_link_asks_a_channel_link_waits() {
    let s = setup();
    let mix = "RDEMhmb8DugJKooMDZh4c1I59g";
    s.world().mixes.insert(mix.into(), vec![list_video(1, None), list_video(2, None)]);
    let question = s.library.lookup(TV, &format!("https://www.youtube.com/watch?v={}&list={mix}", vid(1)));
    assert_eq!((&question["type"], &question["list"]["kind"], question["video"]["title"].as_str().unwrap()), (&json!("video"), &json!("mix"), format!("Watch {}", vid(1)).as_str()));
    let first = s.library.save_mix(TV, mix, Some(&vid(1)));
    let second = s.library.save_mix(TV, mix, Some(&vid(1)));
    assert_eq!((&first["name"], &second["name"], &first["count"]), (&json!("Mix - Band"), &json!("Mix - Band 2"), &json!(2)));
    let saved = s.library.with(TV, |library| library.playlist(first["id"].as_str().unwrap()).cloned()).unwrap();
    assert_eq!((saved.settings["kind"].as_str(), saved.source_list_id), (Some("music"), None));
    let channel = s.library.lookup(TV, "@aaa");
    assert_eq!((&channel["type"], &channel["link"], &channel["channel"]["channelID"]), (&json!("channel"), &json!("@aaa"), &json!(A)));
    assert_eq!(s.library.lookup(TV, &format!("https://www.youtube.com/playlist?list={mix}")), json!({ "type": "mix", "link": format!("https://www.youtube.com/playlist?list={mix}"), "listID": mix, "title": "Mix - Band", "count": 2, "firstVideoID": vid(1) }));
    assert_eq!(s.library.lookup(TV, "plain words")["error"], "notYouTube");
    assert_eq!(s.library.save_mix(TV, "RDnosuchmix00", None)["error"], "mixNotFound");
    // "This Video to a Playlist": what the screen sends back is checked, then stored once.
    let incoming = Incoming::from_json(&question["video"]).unwrap();
    let stored = s.library.with(TV, |library| library.add_video(&incoming, question["description"].as_str()));
    let video = s.library.with(TV, |library| library.video(&stored).cloned()).unwrap();
    // It was already here, from the saved mix: reused, not copied, and given its description.
    assert_eq!((video.details.as_str(), video.channel_id, video.author_name.as_deref()), ("About", None, Some("Someone")));
    assert_eq!(s.library.snapshot().data.videos.iter().filter(|other| other.video_id == stored).count(), 1);
    assert_eq!(Incoming::from_json(&json!({ "videoID": "../../etc", "title": "x" })), None);
    assert_eq!(Incoming::from_json(&json!({ "videoID": vid(9), "authorChannelID": "nope", "duration": -5 })).map(|video| (video.author_channel_id, video.duration)), Some((None, None)));
    // The description of a video that came without one is fetched once, when it plays.
    s.feed(A, vec![FetchedVideo { details: String::new(), ..feed_video(7, 1) }]);
    s.library.subscribe(TV, A, None);
    assert_eq!(s.library.fill_details(TV, &vid(7))["details"], "About");
    assert_eq!(s.library.fill_details(TV, "nosuchvideo"), Value::Null);
}

#[test]
fn profiles_keep_their_own_libraries_kid_mode_and_the_pin() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.library.subscribe(TV, A, None);
    s.filter(json!({ "show": "history", "layout": "list" }));
    let kid = s.library.with(TV, |library| library.create_profile("Mia", true)).unwrap();
    assert_eq!(s.library.with(TV, |library| library.create_profile("mia", false)), Err("taken"));
    assert_eq!(s.library.with(TV, |library| library.rename_profile(&kid, " ")), Err("empty"));
    s.library.with(TV, |library| library.switch_profile(&kid));
    assert_eq!(s.ids(), Vec::<String>::new());
    let state = s.library.with(TV, |library| library.state());
    assert_eq!((&state["profile"]["isKid"], &state["profile"]["showsSearch"], &state["profile"]["settings"]["details"]), (&json!(true), &json!(false), &json!("none")));
    // A choice the kid isn't allowed falls back to the first allowed one.
    s.filter(json!({ "show": "history", "layout": "list", "grouping": "folder" }));
    let filter = s.library.with(TV, |library| library.filter());
    assert_eq!((filter.show.as_str(), filter.layout.as_str(), filter.grouping.as_str()), ("unwatched", "shelves", "channel"));
    assert_eq!(s.library.with(TV, |library| library.set_list_option(&kid, "sort", "newest", false)), Err("last"));
    assert_eq!(s.library.with(TV, |library| library.set_list_option(&kid, "show", "everything", true)), Err("invalid"));
    s.library.with(TV, |library| library.set_list_option(&kid, "show", "history", true)).unwrap();
    assert_eq!(s.library.with(TV, |library| library.filter().show), "history");

    assert_eq!(s.library.with(TV, |library| library.set_pin(&kid, "12")), Err("invalid"));
    s.library.with(TV, |library| library.set_pin(&kid, "4821")).unwrap();
    assert!(s.library.with(TV, |library| library.check_pin("4821", &kid) && !library.check_pin("0000", &kid)));
    let state = s.library.with(TV, |library| library.state());
    assert!(!state.to_string().contains("salt"), "the PIN hash never reaches the screens");
    assert_eq!(state["profile"]["hasPIN"], true);
    s.library.with(TV, |library| library.remove_pin(&kid));
    assert!(!s.library.with(TV, |library| library.check_pin("4821", &kid)));
    s.library.with(TV, |library| { library.set_kid("default", true); library.delete_profile("default"); });
    assert_eq!(s.library.with(TV, |library| (library.profile("default").is_kid, library.data.profiles.len())), (false, 2), "the main profile is the parent's");
    s.library.with(TV, |library| library.delete_profile(&kid));
    assert_eq!(s.library.with(TV, |library| (library.profile_id().to_string(), library.filter().show)), ("default".to_string(), "history".to_string()));
}

#[test]
fn opml_and_backup_move_a_library() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.feed(B, vec![]);
    let opml = format!(r#"<opml version="2.0"><body><outline text="Tech"><outline type="rss" text="A &amp; Co" xmlUrl="https://www.youtube.com/feeds/videos.xml?channel_id={A}"/></outline>
    <outline type="rss" text="Bee" xmlUrl="https://www.youtube.com/feeds/videos.xml?channel_id={B}"/><outline type="rss" text="Blog" xmlUrl="https://example.com/feed"/></body></opml>"#);
    assert_eq!(s.library.import_opml(TV, &opml), json!({ "added": 2, "skipped": 1, "total": 3 }));
    let channels = s.library.with(TV, |library| library.channels());
    assert_eq!(channels.as_array().unwrap().iter().map(|channel| (channel["title"].as_str().unwrap(), channel["folder"].as_str(), channel["unwatched"].as_u64().unwrap())).collect::<Vec<_>>(),
        [("Channel A", Some("Tech"), 1), ("Channel B", None, 0)], "the feed names the channel, whatever the file called it");
    let exported = s.library.with(TV, |library| library.export_opml());
    assert_eq!(s.library.import_opml(TV, &exported)["added"], 0);
    assert_eq!(s.library.import_opml(TV, "nope")["error"], "malformed");

    let backup = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    for bad in ["{\"version\":99}", "not json", r#"{"version":1,"profiles":[],"channels":[],"videos":[],"playlists":[],"items":[]}"#,
        r#"{"version":1,"profiles":[{"id":"default"}],"channels":[{"profileID":"default","channelID":"nope"}],"videos":[],"playlists":[],"items":[]}"#] {
        assert_eq!(fresh.library.with(TV, |library| library.import_backup(bad)), Err("malformed"), "{bad}");
    }
    assert_eq!(fresh.library.with(TV, |library| library.import_backup(&backup)), Ok(()));
    assert_eq!(fresh.ids(), vids(&[1]));
    assert_eq!(fresh.library.with(TV, |library| library.export_backup()), backup, "what went in comes out the same");
}

/// A library file written by the JavaScript app is read as it is.
#[test]
fn a_library_exported_by_the_javascript_app_is_read_as_it_is() {
    let s = setup();
    let backup = include_str!("../../tests/fixtures/library-from-js.json");
    assert_eq!(s.library.with(TV, |library| library.import_backup(backup)), Ok(()));
    let state = s.library.with(TV, |library| library.state());
    assert_eq!(state["profiles"].as_array().unwrap().iter().map(|profile| profile["name"].as_str().unwrap()).collect::<Vec<_>>(), ["", "Mia"]);
    assert_eq!(state["profiles"][1]["hasPIN"], true);
    assert!(s.library.with(TV, |library| library.check_pin("4821", state["profiles"][1]["id"].as_str().unwrap())), "the PIN set in the JavaScript app still opens it");
    assert_eq!(s.library.with(TV, |library| library.folders()), ["Tech"]);
    assert_eq!(s.library.with(TV, |library| library.sidebar())["playlists"][0]["name"], "Road Trip");
    s.filter(json!({ "show": "all" }));
    assert_eq!(s.ids().len(), 2);
    let saved = s.library.with(TV, |library| library.video(&vid(1)).cloned()).unwrap();
    assert_eq!((saved.position, saved.is_watched), (120.0, false));
}

#[test]
fn only_a_music_playlist_of_a_profile_that_turned_lyrics_on_asks_the_lyrics_library() {
    let s = setup();
    let song = Incoming { video_id: vid(1), title: "The Harbor Lights - Paper Lanterns".into(), author_name: Some("The Harbor Lights".into()), author_channel_id: None, duration: Some(201.0), approximate_age: None };
    let (music, videos) = s.library.with(TV, |library| {
        library.add_video(&song, None);
        let music = library.create_playlist("Songs", PlaylistKind::Music, Some(&vid(1)), None).unwrap().0;
        let videos = library.create_playlist("Clips", PlaylistKind::Videos, Some(&vid(1)), None).unwrap().0;
        (music, videos)
    });
    let request = |playlist: Option<&str>, video: &str| s.library.with(TV, |library| library.lyrics_request(video, playlist));
    // Not asked yet: nothing is sent anywhere.
    assert_eq!(s.library.with(TV, |library| library.state())["profile"]["settings"]["lyricsLookup"], Value::Null);
    assert_eq!(request(Some(&music), &vid(1)), None);
    s.library.with(TV, |library| library.set_settings("default", &json!({ "lyricsLookup": true }))).unwrap();
    assert_eq!(request(Some(&music), &vid(1)), Some(json!({ "videoID": vid(1), "title": "The Harbor Lights - Paper Lanterns", "channel": "The Harbor Lights", "duration": 201.0 })));
    assert_eq!(request(Some(&videos), &vid(1)), None, "not a Music playlist");
    assert_eq!(request(None, &vid(1)), None, "not playing from a playlist");
    assert_eq!(request(Some(&music), &vid(2)), None, "not in that playlist");
    assert_eq!(request(Some("no such playlist"), &vid(1)), None);
    s.library.with(TV, |library| library.set_settings("default", &json!({ "lyricsLookup": false }))).unwrap();
    assert_eq!(request(Some(&music), &vid(1)), None);
}

#[test]
fn lyrics_show_on_the_picture_until_moved_beside_it() {
    let s = setup();
    let placement = || s.library.with(TV, |library| library.state())["profile"]["settings"]["lyricsPlacement"].clone();
    assert_eq!(placement(), json!("picture"));
    s.library.with(TV, |library| library.set_settings("default", &json!({ "lyricsPlacement": "side" }))).unwrap();
    assert_eq!(placement(), json!("side"));
}

#[test]
fn first_run_picked_starter_channels_are_followed() {
    let s = setup();
    let suggestions = s.library.starter_channels(Some("FI"), Some("fi"));
    assert_eq!(suggestions.as_array().unwrap().len(), 12);
    s.feed(suggestions[0]["channelID"].as_str().unwrap(), vec![]);
    assert_eq!(s.library.add_starter_channels(TV, &json!([suggestions[0], { "channelID": "nope" }, "junk"])), json!({ "added": 1 }));
    let state = s.library.with(TV, |library| library.state());
    assert_eq!((&state["device"]["onboarded"], &state["hasChannels"]), (&json!(true), &json!(true)));
    assert!(state["device"].get("filters").is_none());
}

// ---- What only a server has

#[test]
fn each_device_keeps_its_own_place_in_one_shared_library() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 2)]);
    s.library.subscribe(TV, A, None);
    // The phone opens the same library and sees the same videos, with its own filter.
    let phone = |call: &dyn Fn(&mut super::Session) -> Value| s.library.with("phone", |library| call(library));
    assert_eq!(ids(&phone(&|library| library.list("", false))), vids(&[1, 2]));
    phone(&|library| { library.set_filter(&json!({ "show": "all", "layout": "list" })); Value::Null });
    assert_eq!(s.library.with(TV, |library| library.filter().layout), "shelves");
    // Watched on the phone is watched on the TV.
    phone(&|library| { library.set_watched(&[vid(1)], true); Value::Null });
    assert_eq!(s.ids(), vids(&[2]));
    // A profile deleted from the phone while the TV is in it: the TV lands in the main one.
    let kid = s.library.with(TV, |library| { let id = library.create_profile("Mia", true).unwrap(); library.switch_profile(&id); id });
    phone(&|library| { library.delete_profile(&kid); Value::Null });
    assert_eq!(s.library.with(TV, |library| library.profile_id().to_string()), "default");
    assert_eq!(s.library.snapshot().devices.len(), 2);
    s.library.remove_device("phone");
    assert_eq!(s.library.snapshot().devices.keys().collect::<Vec<_>>(), [TV]);
}

#[test]
fn a_channel_unfollowed_while_youtube_was_answering_stays_unfollowed() {
    // What a refresh stores for a channel that is gone by then: nothing.
    let s = setup();
    s.feed(A, vec![feed_video(1, 1)]);
    s.library.subscribe(TV, A, None);
    let fetched = s.youtube.channel_videos(A, true, false).unwrap();
    s.library.with(TV, |library| library.unsubscribe(A));
    assert_eq!(s.library.with(TV, |library| library.store_feed("default", A, &fetched, &super::Members::NotAsked)), 0);
    assert_eq!(s.library.snapshot().data.videos.len(), 0);
    // And a playlist deleted while it was being read.
    let list = "PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr";
    s.world().playlists.insert(list.into(), ("Songs".into(), vec![list_video(1, None)]));
    let id = s.library.follow_playlist(TV, list, None)["id"].as_str().unwrap().to_string();
    let read = s.youtube.playlist(list, None, false).unwrap();
    s.library.with(TV, |library| library.delete_playlist(&id));
    assert_eq!(s.library.with(TV, |library| library.apply_playlist_read(&id, &read)), 0);
}

#[test]
fn many_devices_at_once_never_lose_a_change() {
    let s = setup();
    s.feed(A, (1..=40).map(|n| feed_video(n, 1)).collect());
    s.library.subscribe(TV, A, None);
    std::thread::scope(|scope| {
        for device in 0..8u32 {
            let library = &s.library;
            scope.spawn(move || for n in 1..=40u32 {
                if n % 8 == device { library.with(&format!("device{device}"), |session| session.set_watched(&[vid(n)], true)); }
                if device == 0 && n % 10 == 0 { library.refresh("device0", None, false); }
            });
        }
    });
    assert_eq!(s.library.with(TV, |library| library.sidebar())["counts"]["unwatched"], 0);
    assert!(s.library.dirty.load(Ordering::SeqCst));
}

/// The iOS app's own settings: kept and given back as they are, never read.
#[test]
fn the_ios_apps_own_settings_are_kept_as_they_are_and_move_with_a_backup() {
    let s = setup();
    let set = |patch: Value| s.library.with(TV, |library| library.set_settings("default", &patch));
    set(json!({ "ios": { "buttonLayout": ["play", "skipForward"], "autoPiP": true }, "hideShorts": false })).unwrap();
    // Merged key by key, so two phones setting different things both keep theirs; null removes one.
    set(json!({ "ios": { "autoPiP": null, "hideYouTubeControls": true } })).unwrap();
    let state = s.library.with(TV, |library| library.state());
    assert_eq!(state["profile"]["settings"]["ios"], json!({ "buttonLayout": ["play", "skipForward"], "hideYouTubeControls": true }));
    assert_eq!(state["profile"]["settings"]["hideShorts"], false, "the rest of the patch is set as before");
    // Refused whole: nothing of the patch is set.
    assert_eq!(set(json!({ "ios": "not an object", "hideShorts": true })), Err("invalid"));
    assert_eq!(set(json!({ "ios": { "huge": "x".repeat(super::session::APP_SETTINGS_LIMIT) }, "hideShorts": true })), Err("tooBig"));
    assert_eq!(s.library.with(TV, |library| library.settings("default"))["hideShorts"], false);

    let backup = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    fresh.library.with(TV, |library| library.import_backup(&backup)).unwrap();
    assert_eq!(fresh.library.with(TV, |library| library.settings("default"))["ios"], json!({ "buttonLayout": ["play", "skipForward"], "hideYouTubeControls": true }));
    assert_eq!(fresh.library.with(TV, |library| library.export_backup()), backup);

    set(json!({ "ios": null })).unwrap();
    assert!(s.library.with(TV, |library| library.settings("default")).get("ios").is_none());
    // A profile that never had any: nothing new in the file the Electron app reads.
    assert!(!s.library.with(TV, |library| library.export_backup()).contains("\"ios\""));
}

/// The Android app's own settings, kept as the iOS app's are and apart from them: a phone
/// of each kind sets its own without touching the other's.
#[test]
fn the_android_apps_own_settings_are_kept_apart_from_the_ios_apps() {
    let s = setup();
    let set = |patch: Value| s.library.with(TV, |library| library.set_settings("default", &patch));
    set(json!({ "ios": { "autoPiP": true } })).unwrap();
    set(json!({ "android": { "buttons": { "row": ["Restart"], "menu": [] }, "pipWhenLeaving": true } })).unwrap();
    set(json!({ "android": { "pipWhenLeaving": null, "unlockMethods": ["math"] } })).unwrap();
    let settings = s.library.with(TV, |library| library.settings("default"));
    assert_eq!(settings["android"], json!({ "buttons": { "row": ["Restart"], "menu": [] }, "unlockMethods": ["math"] }));
    assert_eq!(settings["ios"], json!({ "autoPiP": true }), "the other app's are untouched");
    assert_eq!(set(json!({ "android": [1, 2] })), Err("invalid"));
    assert_eq!(set(json!({ "android": { "huge": "x".repeat(super::session::APP_SETTINGS_LIMIT) } })), Err("tooBig"));

    let backup = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    fresh.library.with(TV, |library| library.import_backup(&backup)).unwrap();
    assert_eq!(fresh.library.with(TV, |library| library.settings("default"))["android"], settings["android"]);

    set(json!({ "android": null })).unwrap();
    let settings = s.library.with(TV, |library| library.settings("default"));
    assert!(settings.get("android").is_none());
    assert_eq!(settings["ios"], json!({ "autoPiP": true }));
}

/// A profile's picture lives in the library, so every device shows the same one.
#[test]
fn a_profiles_photo_is_kept_checked_and_moves_with_a_backup() {
    use base64::Engine;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let jpeg = encode(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]);
    let s = setup();
    let set = |id: &str, photo: Option<&str>| s.library.with(TV, |library| library.set_profile_photo(id, photo));
    let state = |s: &Setup| s.library.with(TV, |library| library.state());
    assert_eq!(state(&s)["profile"]["photoVersion"], Value::Null, "no picture: the initial");

    assert_eq!(set("default", Some(&jpeg)), Ok(()));
    let version = state(&s)["profile"]["photoVersion"].clone();
    assert_eq!(version.as_str().map(str::len), Some(12), "a short name, not the picture: {version}");
    assert_eq!(state(&s)["profiles"][0]["photoVersion"], version);
    assert!(!state(&s).to_string().contains(&jpeg), "the state answer never carries the picture itself");
    assert_eq!(s.library.with(TV, |library| library.profile_photo("default")), Some(format!("data:image/jpeg;base64,{jpeg}")));

    // Refused whole, and what was there stays.
    let png = encode(b"\x89PNG\r\n\x1a\n....");
    assert_eq!(set("default", Some(&encode(b"GIF89a...."))), Err("invalid"));
    assert_eq!(set("default", Some("not base64!")), Err("invalid"));
    assert_eq!(set("default", Some(&encode(&[[0xFF, 0xD8, 0xFF].as_slice(), &vec![0; crate::core::rules::photo::LIMIT]].concat()))), Err("tooBig"));
    assert_eq!(set("default", Some(&"A".repeat(10 * 1024 * 1024))), Err("tooBig"));
    assert_eq!(state(&s)["profile"]["photoVersion"], version);
    // A new picture is a new name, so every screen fetches it again.
    assert_eq!(set("default", Some(&png)), Ok(()));
    assert_ne!(state(&s)["profile"]["photoVersion"], version);
    assert_eq!(set("default", Some(&jpeg)), Ok(()));

    // In the backup, and back from it; one that isn't a picture is let go, not the backup.
    let backup = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    fresh.library.with(TV, |library| library.import_backup(&backup)).unwrap();
    assert_eq!(state(&fresh)["profile"]["photoVersion"], version);
    let broken = backup.replace(&jpeg, &encode(b"not a picture"));
    fresh.library.with(TV, |library| library.import_backup(&broken)).unwrap();
    assert_eq!(state(&fresh)["profile"]["photoVersion"], Value::Null);

    // Null takes it away; a profile that never had one adds nothing to the file.
    assert_eq!(set("default", None), Ok(()));
    assert_eq!(state(&s)["profile"]["photoVersion"], Value::Null);
    assert!(!s.library.with(TV, |library| library.export_backup()).contains("\"photo\""));
    assert_eq!(set("no such profile", Some(&jpeg)), Ok(()), "nothing to set, as for settings");
}

#[test]
fn profiles_and_playlists_keep_the_order_they_were_put_in() {
    let s = setup();
    let names = |state: &Value| state["profiles"].as_array().unwrap().iter().map(|profile| profile["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let playlists = |s: &Setup| s.library.with(TV, |library| library.sidebar())["playlists"].as_array().unwrap().iter().map(|playlist| playlist["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let sam = s.library.with(TV, |library| library.create_profile("Sam", false)).unwrap();
    let ada = s.library.with(TV, |library| library.create_profile("Ada", false)).unwrap();
    // No order set: the order they were made in.
    assert_eq!(names(&s.library.with(TV, |library| library.state())), ["", "Sam", "Ada"]);
    s.library.with(TV, |library| library.set_profile_order(&[ada.clone(), "nobody".into(), sam.clone(), ada.clone()]));
    assert_eq!(names(&s.library.with(TV, |library| library.state())), ["Ada", "Sam", ""], "those left out follow; unknown and repeated IDs are passed over");
    s.library.with(TV, |library| library.create_profile("Zoe", false)).unwrap();
    assert_eq!(names(&s.library.with(TV, |library| library.state())), ["Ada", "Sam", "", "Zoe"], "a new one goes last");
    assert!(s.events.lock().unwrap().contains(&Event::Changed("profiles")));

    let mut ids = HashMap::new();
    for name in ["Beta", "Alpha", "Gamma"] { ids.insert(name, s.library.with(TV, |library| library.create_playlist(name, PlaylistKind::Videos, None, None)).unwrap().0); }
    assert_eq!(playlists(&s), ["Alpha", "Beta", "Gamma"], "by name until an order is set");
    s.library.with(TV, |library| library.set_playlist_order(&[ids["Gamma"].clone(), ids["Alpha"].clone()]));
    assert_eq!(playlists(&s), ["Gamma", "Alpha", "Beta"]);
    s.library.with(TV, |library| library.create_playlist("Aardvark", PlaylistKind::Videos, None, None)).unwrap();
    assert_eq!(playlists(&s), ["Gamma", "Alpha", "Beta", "Aardvark"]);
    assert_eq!(s.library.with(TV, |library| library.playlist_picker(&vid(1))).as_array().unwrap()[0]["name"], "Gamma");
    // Another profile's playlists are another order.
    s.library.with(TV, |library| { library.switch_profile(&sam); library.set_playlist_order(&[ids["Beta"].clone()]); library.switch_profile("default"); });
    assert_eq!(playlists(&s), ["Gamma", "Alpha", "Beta", "Aardvark"]);

    let backup = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    fresh.library.with(TV, |library| library.import_backup(&backup)).unwrap();
    assert_eq!(names(&fresh.library.with(TV, |library| library.state())), ["Ada", "Sam", "", "Zoe"]);
    assert_eq!(playlists(&fresh), ["Gamma", "Alpha", "Beta", "Aardvark"]);
}

/// The JavaScript app's file has neither field: it loads, and goes back out without them.
#[test]
fn a_library_from_before_the_order_and_ios_settings_reads_and_writes_as_it_did() {
    let s = setup();
    let backup = include_str!("../../tests/fixtures/library-from-js.json");
    s.library.with(TV, |library| library.import_backup(backup)).unwrap();
    assert!(s.library.with(TV, |library| library.data.profiles.iter().all(|profile| profile.sort_index.is_none()) && library.data.playlists.iter().all(|playlist| playlist.sort_index.is_none())));
    let exported: Value = serde_json::from_str(&s.library.with(TV, |library| library.export_backup())).unwrap();
    let original: Value = serde_json::from_str(backup).unwrap();
    let keys = |records: &Value| records.as_array().unwrap().iter().map(|record| record.as_object().unwrap().keys().cloned().collect::<Vec<_>>()).collect::<Vec<_>>();
    for key in ["profiles", "channels", "videos", "playlists", "items"] { assert_eq!(keys(&exported[key]), keys(&original[key]), "{key} have the fields they came with"); }
    // Whole numbers come back as 600.0 where the file said 600, which JavaScript reads the same.
    for key in ["profiles", "channels", "playlists"] { assert_eq!(exported[key], original[key], "{key} come out as they went in"); }
}

/// A backup as the iOS app will write one: the same format, with its own fields, a
/// key this server doesn't know and no device.
#[test]
fn a_backup_with_the_ios_apps_fields_is_read_with_them() {
    let s = setup();
    s.library.with(TV, |library| library.import_backup(include_str!("../../tests/fixtures/library-with-ios-fields.json"))).unwrap();
    let state = s.library.with(TV, |library| library.state());
    assert_eq!(state["profiles"].as_array().unwrap().iter().map(|profile| profile["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Sam", ""]);
    assert_eq!(state["profile"]["id"], "default", "no device in the file: this one stays where it was");
    assert_eq!(state["profile"]["settings"]["ios"]["buttonLayout"], json!(["skipBack", "play", "skipForward"]));
    let sidebar = s.library.with(TV, |library| library.sidebar());
    assert_eq!(sidebar["playlists"].as_array().unwrap().iter().map(|playlist| (playlist["name"].as_str().unwrap(), playlist["count"].as_u64().unwrap())).collect::<Vec<_>>(), [("Beta", 0), ("Alpha", 1)]);
    let again = s.library.with(TV, |library| library.export_backup());
    let fresh = setup();
    fresh.library.with(TV, |library| library.import_backup(&again)).unwrap();
    assert_eq!(fresh.library.with(TV, |library| library.export_backup()), again);
}

/// The iOS app shows a new profile or playlist at once, under its own ID: the
/// server's row has that ID or isn't made.
#[test]
fn an_app_may_name_a_new_profile_or_playlist_itself() {
    let s = setup();
    const PROFILE: &str = "0B9F3F0E-2C55-4A3E-9D0E-6C1F3B1E2A10";
    const PLAYLIST: &str = "6a1d6c4e-6f52-4b7e-8f0c-1a2b3c4d5e6f";
    let profile = |name: &str, id: Option<&str>| s.library.with(TV, |library| library.create_profile_with_id(name, false, id));
    let playlist = |name: &str, id: Option<&str>| s.library.with(TV, |library| library.create_playlist_with_id(name, PlaylistKind::Videos, None, None, id).map(|(id, _)| id));
    let count = || s.library.with(TV, |library| (library.data.profiles.len(), library.data.playlists.len()));

    assert_eq!(profile("Sam", Some(PROFILE)), Ok(PROFILE.to_string()), "kept as it was sent, capitals and all");
    assert_eq!(playlist("Songs", Some(PLAYLIST)), Ok(PLAYLIST.to_string()));
    for bad in ["", "default", "not-a-uuid", "6a1d6c4e6f524b7e8f0c1a2b3c4d5e6f", "6a1d6c4e-6f52-4b7e-8f0c-1a2b3c4d5e6g", "{6a1d6c4e-6f52-4b7e-8f0c-1a2b3c4d5e6}", " 6a1d6c4e-6f52-4b7e-8f0c-1a2b3c4d5e6"] {
        assert_eq!(profile("Ada", Some(bad)), Err("invalid"), "{bad:?}");
        assert_eq!(playlist("Clips", Some(bad)), Err("invalid"), "{bad:?}");
    }
    // Taken in any case, and by either kind: a profile's ID can't name a playlist.
    assert_eq!(profile("Ada", Some(&PROFILE.to_lowercase())), Err("taken"));
    assert_eq!(profile("Ada", Some(PLAYLIST)), Err("taken"));
    assert_eq!(playlist("Clips", Some(PROFILE)), Err("taken"));
    // In another profile too: playlist IDs are the user's, not the profile's.
    s.library.with(TV, |library| library.switch_profile(PROFILE));
    assert_eq!(playlist("Clips", Some(&PLAYLIST.to_uppercase())), Err("taken"));
    assert_eq!(count(), (2, 1), "nothing was made for a refused ID");
    // A name refused as before, with a good ID: nothing made either.
    assert_eq!(profile("sam", Some("11111111-2222-4333-8444-555555555555")), Err("taken"));
    assert_eq!(count(), (2, 1));
    // Without one, as always.
    let made = playlist("Clips", None).unwrap();
    assert!(super::session::is_uuid(&made) && made != PLAYLIST);
    assert_eq!(s.library.with(TV, |library| library.sidebar())["playlists"][0]["id"], made);
}

#[test]
fn add_item_only_ever_adds() {
    let s = setup();
    s.feed(A, vec![feed_video(1, 1), feed_video(2, 2)]);
    s.library.subscribe(TV, A, None);
    let (id, _) = s.library.with(TV, |library| library.create_playlist("Later", PlaylistKind::Videos, Some(&vid(1)), None)).unwrap();
    s.filter(json!({ "playlistID": id }));
    s.events.lock().unwrap().clear();
    assert!(s.library.with(TV, |library| library.add_item(&id, &vid(1))), "already there: still there");
    assert_eq!(s.ids(), vids(&[1]));
    assert!(s.events.lock().unwrap().is_empty(), "nothing changed, nothing told");
    assert!(s.library.with(TV, |library| library.add_item(&id, &vid(2))));
    assert!(s.library.with(TV, |library| library.add_item(&id, &vid(2))));
    assert_eq!(s.ids(), vids(&[1, 2]), "added at the end, once");
    assert_eq!(*s.events.lock().unwrap(), [Event::Changed("playlists")]);
    assert!(!s.library.with(TV, |library| library.add_item("no-such-playlist", &vid(2))));
}
