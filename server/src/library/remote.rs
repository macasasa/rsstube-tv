//! What the library does by asking YouTube: subscribing, refreshing, looking a link
//! up, following a playlist. Also the door every call comes through: `Handle`.
//!
//! A `Handle` is one user's library, shared by all of that user's devices and
//! requests. A request to YouTube can take seconds, and a refresh makes hundreds, so
//! none is ever made while the library is locked: each operation here reads what it
//! needs, lets go, asks YouTube, and locks again to store the answer. In between,
//! anything may have changed (the channel unfollowed, the profile switched), so the
//! storing step checks again and quietly does nothing for what is gone.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::model::{Data, Device};
use super::session::{Incoming, Members, Session};
use crate::core::feed::parse_opml;
use crate::core::ids::{is_channel_id, is_list_id, is_video_id};
use crate::core::links::{self, ChannelInput, Link, ListKind};
use crate::core::rules::{self, names};
use crate::core::{shared, starter};
use crate::youtube::{ChannelInfo, Failure, Known, YouTube};

const HOUR: i64 = 60 * 60 * 1000;
/// Most channels have no members-only list, so that's asked again only weekly.
const MEMBERS_RECHECK: i64 = 7 * 24 * HOUR;
/// How many channels are read at once.
const PARALLEL: usize = 6;

/// A user's library and every linked device's own state.
#[derive(Debug, Clone, PartialEq)]
pub struct UserLibrary { pub data: Data, pub devices: HashMap<String, Device> }

impl UserLibrary {
    pub fn empty(now: i64) -> Self { UserLibrary { data: Data::empty(now), devices: HashMap::new() } }
}

/// What the screens are told while the library works.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Something changed: "videos", "channels", "playlists", "profiles", "settings",
    /// "filter", "progress" or "refresh".
    Changed(&'static str),
    /// A refresh has read this many of its channels.
    Refresh { done: usize, total: usize },
}

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

pub struct Handle {
    state: Mutex<UserLibrary>,
    youtube: Arc<dyn YouTube>,
    clock: Clock,
    listener: Listener,
    /// One refresh at a time per library.
    refreshing: Mutex<()>,
    /// The number of whole refreshes finished, and what the last one answered: a
    /// second device asking while one runs gets that answer instead of a second run.
    finished: Mutex<(u64, Value)>,
    /// Set by every change; whoever saves the library clears it.
    pub dirty: AtomicBool,
    /// The videos this user keeps on the server (`downloads.rs`), which stay in the library.
    kept: Mutex<Arc<HashSet<String>>>,
}

/// The most pages of a channel's videos one request for older ones reads.
const OLDER_PAGES_AT_ONCE: usize = 4;

/// How to ask for the page after one, as an app hands it back; null at the end.
fn next_page(after: &Option<(String, String)>) -> Value {
    after.as_ref().map_or(Value::Null, |(token, version)| json!({ "token": token, "clientVersion": version }))
}

fn failure(error: Failure, not_found: &str) -> Value {
    json!({ "error": match error { Failure::Offline => "offline", Failure::Busy => "busy", Failure::NotThere => not_found } })
}

impl Handle {
    pub fn new(state: UserLibrary, youtube: Arc<dyn YouTube>, clock: Clock, listener: Listener) -> Self {
        Handle { state: Mutex::new(state), youtube, clock, listener, refreshing: Mutex::new(()), finished: Mutex::new((0, Value::Null)), dirty: AtomicBool::new(false), kept: Default::default() }
    }

    /// One call on the library, as `device`. Everything that doesn't need YouTube
    /// goes through here directly.
    pub fn with<R>(&self, device: &str, call: impl FnOnce(&mut Session) -> R) -> R {
        let (answer, changes) = {
            // A panic in an earlier call must not lock the library for good.
            let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let UserLibrary { data, devices } = &mut *state;
            let own = devices.entry(device.to_string()).or_default();
            let mut session = Session::new(data, own, (self.clock)());
            session.kept = self.kept();
            let answer = call(&mut session);
            (answer, session.changes)
        };
        if !changes.is_empty() { self.dirty.store(true, Ordering::SeqCst); }
        // Told after the lock is released, so a listener may call back in.
        for what in changes { (self.listener)(&Event::Changed(what)); }
        answer
    }

    /// The whole state, for saving.
    pub fn snapshot(&self) -> UserLibrary { self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone() }

    pub fn kept(&self) -> Arc<HashSet<String>> { self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone() }
    pub fn set_kept(&self, kept: HashSet<String>) { *self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Arc::new(kept); }

    /// Every playlist of every profile with its videos, as the menus order them: the open
    /// profile's first.
    pub fn lists(&self, device: &str) -> Vec<crate::core::activity::List> {
        let open = self.with(device, |session| session.profile_id().to_string());
        let state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut playlists: Vec<_> = state.data.playlists.iter().collect();
        playlists.sort_by_key(|playlist| (playlist.profile_id != open, playlist.sort_index.unwrap_or(i64::MAX), playlist.created_at));
        let mut items: HashMap<&str, Vec<(f64, &str)>> = HashMap::new();
        for item in &state.data.items { items.entry(&item.playlist_id).or_default().push((item.sort_key, &item.video_id)); }
        playlists.into_iter().map(|playlist| {
            let mut own = items.remove(playlist.id.as_str()).unwrap_or_default();
            own.sort_by(|a, b| a.0.total_cmp(&b.0));
            crate::core::activity::List { id: playlist.id.clone(), name: playlist.name.clone(), is_music: playlist.settings.get("kind").and_then(Value::as_str) == Some("music"), videos: own.into_iter().map(|(_, id)| id.to_string()).collect() }
        }).collect()
    }

    /// Those of `video_ids` that are in this library: (videoID, title, channel).
    pub fn named(&self, video_ids: &[String]) -> Vec<(String, String, String)> {
        let state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let wanted: HashSet<&str> = video_ids.iter().map(String::as_str).collect();
        let mut found: HashMap<&str, (String, String)> = HashMap::new();
        for video in state.data.videos.iter().filter(|video| wanted.contains(video.video_id.as_str())) {
            let channel = state.data.channels.iter().find(|channel| channel.profile_id == video.profile_id && Some(&channel.channel_id) == video.channel_id.as_ref()).map(|channel| channel.title.clone());
            found.entry(&video.video_id).or_insert_with(|| (video.title.clone(), channel.or_else(|| video.author_name.clone()).unwrap_or_default()));
        }
        // In the order they were asked for, which is the order they come in.
        video_ids.iter().filter_map(|id| found.remove(id.as_str()).map(|(title, channel)| (id.clone(), title, channel))).collect()
    }

    /// The videos put in a playlist after `after`, in its order, with when; none
    /// when there is no such playlist, or it is a kid profile's.
    pub fn added_to_playlist(&self, playlist_id: &str, after: i64) -> Option<Vec<(String, i64)>> {
        let state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let playlist = state.data.playlists.iter().find(|playlist| playlist.id == playlist_id)?;
        if state.data.profiles.iter().any(|profile| profile.id == playlist.profile_id && profile.is_kid) { return None; }
        let mut items: Vec<_> = state.data.items.iter().filter(|item| item.playlist_id == playlist_id && item.added_at > after).collect();
        items.sort_by(|a, b| a.sort_key.total_cmp(&b.sort_key));
        Some(items.into_iter().map(|item| (item.video_id.clone(), item.added_at)).collect())
    }

    /// Whether the video is in this library, in any of its profiles.
    pub fn has_video(&self, video_id: &str) -> bool {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).data.videos.iter().any(|video| video.video_id == video_id)
    }

    /// Forgets a device that was unlinked.
    pub fn remove_device(&self, device: &str) {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).devices.remove(device);
        self.dirty.store(true, Ordering::SeqCst);
    }

    // ---- Lyrics

    /// What a lyrics library may be asked about a video (`Session::lyrics_request`),
    /// or null. With `with_song`, also the song YouTube's own Music card names on the
    /// video's watch page, as `song`: {title, artist}, or null when the page names
    /// none. A page that couldn't be read is `songError`, never "none". The page is
    /// read only for a video that may be asked about, and only when asked for: it is
    /// large, so an app wants it last.
    pub fn lyrics_request(&self, device: &str, video_id: &str, playlist_id: Option<&str>, with_song: bool) -> Value {
        let Some(mut request) = self.with(device, |library| library.lyrics_request(video_id, playlist_id)) else { return Value::Null };
        if with_song {
            match self.youtube.named_song(video_id) {
                Ok(song) => request["song"] = song.map_or(Value::Null, |song| json!({ "title": song.title, "artist": song.artist })),
                Err(failure) => request["songError"] = json!(match failure { Failure::Offline => "offline", _ => "busy" }),
            }
        }
        request
    }

    // ---- Details

    /// A video the player opens that came without a description (the page fallback,
    /// a playlist) gets it from its watch page, once.
    pub fn fill_details(&self, device: &str, video_id: &str) -> Value {
        let needs = self.with(device, |library| library.video(video_id).is_some_and(|video| video.details.is_empty()));
        if needs {
            // A failure leaves it without one; it's asked again next time.
            if let Ok(page) = self.youtube.watch_page(video_id) {
                self.with(device, |library| library.set_details(video_id, page.description.as_deref(), page.is_members_only));
            }
        }
        self.with(device, |library| library.video_dto(video_id))
    }

    // ---- Older videos, on demand

    /// A channel's older videos, live from its Videos page and never saved: {videos,
    /// next}. `after` is the `next` of the answer before, none for the start. Pages
    /// that hold only what the library has are passed over, a few at most for one
    /// answer, so `videos` may be empty while `next` says there is more to ask for.
    /// A video is saved only when the person plays it or puts it in a list (`addVideo`).
    pub fn older_videos(&self, device: &str, channel_id: &str, after: Option<(&str, &str)>) -> Value {
        if self.with(device, |library| library.older_videos(channel_id, &[])).is_none() { return json!({ "error": "notFound" }); }
        let mut after = after.map(|(token, version)| (token.to_string(), version.to_string()));
        for _ in 0..OLDER_PAGES_AT_ONCE {
            let page = match self.youtube.videos_page(channel_id, after.as_ref().map(|(token, version)| (token.as_str(), version.as_str()))) {
                Ok(page) => page,
                Err(error) => return failure(error, "notFound"),
            };
            after = page.next.zip(page.client_version);
            let videos = self.with(device, |library| library.older_videos(channel_id, &page.videos)).unwrap_or_default();
            if !videos.is_empty() || after.is_none() { return json!({ "videos": videos, "next": next_page(&after) }); }
        }
        json!({ "videos": [], "next": next_page(&after) })
    }

    // ---- Channels

    pub fn subscribe(&self, device: &str, text: &str, folder: Option<&str>) -> Value {
        let link = links::find_link(text, true).unwrap_or_else(|| text.to_string());
        match links::parse_channel_input(&link) {
            Some(reference) => self.subscribe_reference(device, &reference, folder),
            None => json!({ "error": "notYouTube" }),
        }
    }

    pub fn subscribe_reference(&self, device: &str, reference: &ChannelInput, folder: Option<&str>) -> Value {
        if let ChannelInput::ChannelID(id) = reference {
            let existing = self.with(device, |library| library.channels_of(library.profile_id()).find(|channel| &channel.channel_id == id).map(|channel| channel.title.clone()));
            if let Some(title) = existing { return json!({ "status": "already", "channelID": id, "title": title }); }
        }
        let info = match self.youtube.resolve_channel(reference) {
            Ok(Some(info)) => info,
            Ok(None) => return json!({ "error": "notFound" }),
            Err(error) => return failure(error, "notFound"),
        };
        let (is_new, title) = self.with(device, |library| library.add_channel(&info, folder));
        if is_new { self.refresh(device, Some(vec![info.channel_id.clone()]), false); }
        json!({ "status": if is_new { "added" } else { "already" }, "channelID": info.channel_id, "title": title })
    }

    // ---- Refreshing

    /// Reads the channels' latest videos, six at a time: {added, failed, offline,
    /// busy, total}. One refresh runs at a time; a whole refresh asked for while
    /// another whole one runs gets that one's answer.
    pub fn refresh(&self, device: &str, channel_ids: Option<Vec<String>>, force_page: bool) -> Value {
        let seen = self.finished.lock().unwrap().0;
        let _turn = self.refreshing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if channel_ids.is_none() && !force_page {
            let finished = self.finished.lock().unwrap();
            if finished.0 != seen { return finished.1.clone(); }
        }
        let answer = self.run_refresh(device, channel_ids.as_deref(), force_page);
        if channel_ids.is_none() {
            let mut finished = self.finished.lock().unwrap();
            *finished = (finished.0 + 1, answer.clone());
        }
        answer
    }

    fn run_refresh(&self, device: &str, channel_ids: Option<&[String]>, force_page: bool) -> Value {
        struct Job { channel_id: String, needs_members: bool, needs_avatar: bool }
        let now = (self.clock)();
        // The profile is the one open when the refresh began, wherever the device goes meanwhile.
        let (profile, long_form_only, jobs) = self.with(device, |library| {
            let profile = library.profile_id().to_string();
            let long_form_only = library.settings(&profile).get("hideShorts").and_then(Value::as_bool) == Some(true);
            let jobs: VecDeque<Job> = library.channels_of(&profile).filter(|channel| channel_ids.is_none_or(|ids| ids.contains(&channel.channel_id)))
                .map(|channel| Job { channel_id: channel.channel_id.clone(),
                    needs_members: !channel.no_members_at.is_some_and(|at| now - at < MEMBERS_RECHECK),
                    needs_avatar: channel.avatar_url.as_deref().is_none_or(str::is_empty) }).collect();
            (profile, long_form_only, jobs)
        });
        let total = jobs.len();
        #[derive(Default)]
        struct Tally { added: usize, failed: usize, offline: bool, busy: bool, done: usize }
        let (queue, tally) = (Mutex::new(jobs), Mutex::new(Tally::default()));

        let work = || loop {
            let Some(job) = queue.lock().unwrap().pop_front() else { break };
            let outcome = self.youtube.channel_videos(&job.channel_id, long_form_only, force_page).and_then(|fetched| {
                // The feed doesn't mark members-only videos; the channel's
                // members-only list does. The page marks them itself.
                let members = if !fetched.from_page && job.needs_members {
                    match self.youtube.members_only_ids(&job.channel_id)? { Some(ids) => Members::List(ids), None => Members::NoList }
                } else { Members::NotAsked };
                // The avatar is decoration: a failure to get it fails nothing.
                let avatar = if job.needs_avatar {
                    self.youtube.resolve_channel(&ChannelInput::ChannelID(job.channel_id.clone())).ok().flatten().and_then(|info| info.avatar_url)
                } else { None };
                Ok((fetched, members, avatar))
            });
            let added = outcome.as_ref().ok().map(|(fetched, members, avatar)| self.with(device, |library| {
                if let Some(avatar) = avatar {
                    if let Some(channel) = library.data.channels.iter_mut().find(|channel| channel.profile_id == profile && channel.channel_id == job.channel_id) {
                        channel.avatar_url = Some(avatar.clone());
                    }
                }
                library.store_feed(&profile, &job.channel_id, fetched, members)
            }));
            let done = {
                let mut tally = tally.lock().unwrap();
                match (&outcome, added) {
                    (Ok(_), Some(added)) => tally.added += added,
                    (Err(error), _) => {
                        tally.offline |= *error == Failure::Offline;
                        tally.busy |= *error == Failure::Busy;
                        tally.failed += 1;
                    }
                    _ => {}
                }
                tally.done += 1;
                tally.done
            };
            (self.listener)(&Event::Refresh { done, total });
        };
        std::thread::scope(|scope| { for _ in 0..PARALLEL.min(total) { scope.spawn(work); } });

        self.with(device, |library| library.device.last_refresh_at = Some(now));
        self.refresh_playlists(device, HOUR);
        // What the profile no longer keeps goes once the refresh has brought what is new.
        self.with(device, |library| library.clean_up(&profile));
        self.dirty.store(true, Ordering::SeqCst);
        (self.listener)(&Event::Changed("refresh"));
        let tally = tally.into_inner().unwrap();
        let mut answer = json!({ "added": tally.added, "failed": tally.failed, "offline": tally.offline, "total": total });
        if tally.busy { answer["busy"] = json!(true); }
        answer
    }

    // ---- Playlists

    /// Reads a followed playlist again unless it was read within `older_than`
    /// milliseconds; how many videos were new.
    pub fn refresh_playlist(&self, device: &str, id: &str, older_than: i64) -> usize {
        let now = (self.clock)();
        let wanted = self.with(device, |library| {
            let playlist = library.playlist(id)?;
            let source = playlist.source_list_id.clone()?;
            if playlist.last_read_at.is_some_and(|at| at != 0 && now - at < older_than) { return None; }
            let seen: HashSet<String> = playlist.settings.get("seenVideoIDs").and_then(Value::as_array)
                .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            Some((source, Known { seen, full_read_total: playlist.settings.get("fullReadTotal").and_then(Value::as_u64) }))
        });
        let Some((source, known)) = wanted else { return 0 };
        // Fail soft: nothing changes, the next refresh reads again.
        let Ok(fetched) = self.youtube.playlist(&source, Some(&known), false) else { return 0 };
        self.with(device, |library| library.apply_playlist_read(id, &fetched))
    }

    fn refresh_playlists(&self, device: &str, older_than: i64) {
        let ids: Vec<String> = self.with(device, |library| library.playlists_of().iter().filter(|playlist| playlist.source_list_id.is_some()).map(|playlist| playlist.id.clone()).collect());
        for id in ids { self.refresh_playlist(device, &id, older_than); }
    }

    // ---- Adding from a link: look it up, so the question names what was found

    pub fn lookup(&self, device: &str, text: &str) -> Value {
        let damaged = |text: &str| json!({ "error": if shared::is_link(text.trim()) { "damagedShared" } else { "notYouTube" } });
        let Some(link) = links::find_link(text, true) else { return damaged(text) };
        let Some(kind) = links::classify(&link) else { return damaged(&link) };
        let existing_of = |list_id: &str| self.followed_card(device, list_id);
        match kind {
            Link::Channel => self.channel_card(device, &link),
            Link::Shared(playlist) => {
                let existing = playlist.list_id.as_deref().and_then(existing_of);
                // Said only when there is more than one profile to wonder about.
                let profile_name = self.with(device, |library| (library.data.profiles.len() > 1).then(|| library.profile(library.profile_id()).name.clone()));
                json!({ "type": "shared", "link": link, "title": playlist.title, "count": playlist.videos.len(),
                    "kind": if playlist.is_music { "music" } else { "videos" }, "existing": existing, "profileName": profile_name,
                    "firstVideoID": playlist.videos.first().map(|video| &video.video_id) })
            }
            Link::Video { video_id, list } => match self.youtube.watch_page(&video_id) {
                Err(error) => failure(error, "videoNotFound"),
                Ok(page) => match page.video {
                    None => json!({ "error": "videoNotFound" }),
                    Some(video) => {
                        let list = list.map(|list| self.list_card(device, &list, &video.video_id));
                        json!({ "type": "video", "link": link,
                            "video": { "videoID": video.video_id, "title": video.title, "authorName": video.author_name, "authorChannelID": video.author_channel_id, "duration": video.duration },
                            "description": page.description, "list": list })
                    }
                },
            },
            Link::Playlist { list } => match list.kind {
                ListKind::Personal => json!({ "error": "personalList" }),
                ListKind::Mix => match self.youtube.mix(&list.list_id, None) {
                    Ok(fetched) => json!({ "type": "mix", "link": link, "listID": list.list_id, "title": fetched.title, "count": fetched.videos.len(),
                        "firstVideoID": list.video_id.as_ref().or(fetched.videos.first().map(|video| &video.video_id)) }),
                    Err(error) => failure(error, "mixNotFound"),
                },
                ListKind::Playlist => {
                    if let Some(existing) = existing_of(&list.list_id) {
                        return json!({ "type": "playlist", "link": link, "listID": list.list_id, "title": existing["name"], "existing": existing });
                    }
                    match self.youtube.playlist(&list.list_id, None, true) {
                        Ok(fetched) => json!({ "type": "playlist", "link": link, "listID": list.list_id, "title": fetched.title,
                            "count": fetched.total_videos.unwrap_or(fetched.videos.len() as u64), "ownerName": fetched.owner_name,
                            "ownerChannelID": fetched.owner_channel_id, "firstVideoID": fetched.videos.first().map(|video| &video.video_id), "existing": null }),
                        Err(error) => failure(error, "playlistNotFound"),
                    }
                }
            },
        }
    }

    /// A channel link's card, as the iOS app draws it: the channel's picture and handle,
    /// and whether this profile follows it, in which folder. YouTube is asked only for
    /// the card: when it can't be, the question is asked as before, and following the
    /// channel says why it fails.
    fn channel_card(&self, device: &str, link: &str) -> Value {
        let mut answer = json!({ "type": "channel", "link": link });
        let Some(reference) = links::parse_channel_input(link) else { return answer };
        let Ok(Some(info)) = self.youtube.resolve_channel(&reference) else { return answer };
        let following = self.with(device, |library| library.channels_of(library.profile_id()).find(|channel| channel.channel_id == info.channel_id)
            .map(|channel| json!({ "title": channel.title, "folder": channel.folder.as_deref().map(str::trim).filter(|folder| !folder.is_empty()) })));
        answer["channel"] = json!({ "channelID": info.channel_id, "title": info.title, "avatarURL": info.avatar_url, "handle": info.handle });
        answer["following"] = following.unwrap_or(Value::Null);
        answer
    }

    /// A followed playlist, for a card: its name, how many videos, and the first one for its picture.
    fn followed_card(&self, device: &str, list_id: &str) -> Option<Value> {
        self.with(device, |library| library.followed(list_id).map(|playlist| {
            let videos = library.playlist_videos(&playlist.id);
            json!({ "id": playlist.id, "name": playlist.name, "count": videos.len(), "firstVideoID": videos.first().map(|video| &video.video_id) })
        }))
    }

    /// The list a video was opened in, for the card that names it ("You were watching"
    /// on iOS): a followed playlist as `existing`, else what YouTube says of the list.
    /// When YouTube can't say, the list is only its ID and kind, as before.
    fn list_card(&self, device: &str, list: &links::PlaylistLink, video_id: &str) -> Value {
        let kind = match list.kind { ListKind::Mix => "mix", ListKind::Personal => "personal", ListKind::Playlist => "playlist" };
        let mut card = json!({ "listID": list.list_id, "kind": kind });
        let fetched = match list.kind {
            ListKind::Personal => return card,
            ListKind::Playlist => {
                if let Some(existing) = self.followed_card(device, &list.list_id) {
                    card["existing"] = existing;
                    return card;
                }
                self.youtube.playlist(&list.list_id, None, true)
            }
            ListKind::Mix => self.youtube.mix(&list.list_id, Some(video_id)),
        };
        if let Ok(fetched) = fetched {
            card["title"] = json!(fetched.title);
            card["count"] = json!(fetched.total_videos.unwrap_or(fetched.videos.len() as u64));
            card["ownerName"] = json!(fetched.owner_name);
            card["ownerChannelID"] = json!(fetched.owner_channel_id);
            // A mix starts with the video it was opened from.
            card["firstVideoID"] = json!(if list.kind == ListKind::Mix { Some(video_id) } else { fetched.videos.first().map(|video| video.video_id.as_str()) });
            card["existing"] = Value::Null;
        }
        card
    }

    pub fn follow_playlist(&self, device: &str, list_id: &str, link: Option<&str>) -> Value {
        if !is_list_id(list_id) || links::list_kind(list_id) != ListKind::Playlist { return json!({ "error": "playlistNotFound" }); }
        let already = |library: &Session| library.followed(list_id).map(|playlist| json!({ "status": "already", "id": playlist.id, "name": playlist.name }));
        if let Some(answer) = self.with(device, |library| already(library)) { return answer; }
        let fetched = match self.youtube.playlist(list_id, None, false) {
            Ok(fetched) => fetched,
            Err(error) => return failure(error, "playlistNotFound"),
        };
        self.with(device, |library| {
            // Another device may have followed it while YouTube was answering.
            if let Some(answer) = already(library) { return answer; }
            let taken: Vec<String> = library.playlists_of().iter().map(|playlist| playlist.name.clone()).collect();
            let title = fetched.title.as_deref().map(str::trim).filter(|title| !title.is_empty()).unwrap_or("Playlist");
            let name = names::unique(title, &taken);
            let kind = rules::playlists::guess_kind(list_id, link.is_some_and(links::is_from_youtube_music));
            let Ok((id, name)) = library.create_playlist(&name, kind, None, Some(list_id)) else { return json!({ "error": "playlistNotFound" }) };
            let count = library.apply_playlist_read(&id, &fetched);
            json!({ "status": "added", "id": id, "name": name, "count": count })
        })
    }

    /// A mix is saved as a playlist of the person's own, never followed: YouTube
    /// makes one up anew each time it plays. The linked video comes first.
    pub fn save_mix(&self, device: &str, list_id: &str, video_id: Option<&str>) -> Value {
        if !is_list_id(list_id) || video_id.is_some_and(|id| !is_video_id(id)) { return json!({ "error": "mixNotFound" }); }
        match self.youtube.mix(list_id, video_id) {
            Err(error) => failure(error, "mixNotFound"),
            Ok(fetched) => {
                let videos: Vec<Incoming> = fetched.videos.iter().map(Incoming::from).collect();
                let title = fetched.title.as_deref().map(str::trim).filter(|title| !title.is_empty()).unwrap_or("Mix").to_string();
                self.with(device, |library| library.add_playlist_copy(&title, rules::playlists::guess_kind(list_id, false), &videos, None))
            }
        }
    }

    // ---- Moving a library in

    /// Channels from any reader's OPML: only YouTube feeds count, folders are kept.
    pub fn import_opml(&self, device: &str, xml: &str) -> Value {
        let Ok(feeds) = parse_opml(xml) else { return json!({ "error": "malformed" }) };
        let total = feeds.len();
        let (added, skipped) = self.with(device, |library| {
            let (mut added, mut skipped) = (Vec::new(), 0);
            for feed in &feeds {
                let Some(ChannelInput::ChannelID(channel_id)) = links::parse_channel_input(&feed.feed_url) else { skipped += 1; continue };
                let info = ChannelInfo { channel_id: channel_id.clone(), title: feed.title.chars().take(300).collect(), avatar_url: None, handle: None };
                if library.add_channel(&info, feed.category.as_deref()).0 { added.push(channel_id); }
            }
            (added, skipped)
        });
        let count = added.len();
        if count > 0 { self.refresh(device, Some(added), false); }
        json!({ "added": count, "skipped": skipped, "total": total })
    }

    // ---- First run

    pub fn starter_channels(&self, country: Option<&str>, language: Option<&str>) -> Value {
        starter::suggestions(country, language, &mut rules::random).iter()
            .map(|channel| json!({ "channelID": channel.channel_id, "name": channel.name, "topic": channel.topic })).collect()
    }

    /// `picked` is what the interface sends back: [{channelID, name}, …].
    pub fn add_starter_channels(&self, device: &str, picked: &Value) -> Value {
        let added = self.with(device, |library| {
            let mut added = Vec::new();
            for channel in picked.as_array().into_iter().flatten() {
                let Some(channel_id) = channel.get("channelID").and_then(Value::as_str).filter(|id| is_channel_id(id)) else { continue };
                let title: String = channel.get("name").and_then(Value::as_str).unwrap_or("").chars().take(300).collect();
                if library.add_channel(&ChannelInfo { channel_id: channel_id.to_string(), title, avatar_url: None, handle: None }, None).0 { added.push(channel_id.to_string()); }
            }
            library.device.onboarded = true;
            library.changes.push("channels");
            added
        });
        let count = added.len();
        if count > 0 { self.refresh(device, Some(added), false); }
        json!({ "added": count })
    }
}
