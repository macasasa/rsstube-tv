//! Everything a person's library can do without asking YouTube: every query the
//! screens show and every change they make. What needs the network is in `remote`.
//!
//! A `Session` is one call's view of a library: the user's data, the calling
//! device's own state, and the time. Each profile has its own channels, videos and
//! playlists; every query filters by the device's open profile.
//!
//! Answers are JSON in exactly the shape the interface was written against.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::model::*;
use crate::core::feed::{self, OPMLFeed};
use crate::core::folder_icons::{self, Icons};
use crate::core::ids::{is_channel_id, is_video_id, urls};
use crate::core::pages::PlaylistVideo;
use crate::core::rules::groups::{self, Folds};
use crate::core::rules::{self, PlaylistKind, combined, keep, kid, names, recent};
use crate::core::shared::{self, SharedPlaylist, SharedVideo};
use crate::core::text::natural_order;
use crate::youtube::{ChannelInfo, ChannelVideos, FetchedPlaylist};

pub fn default_settings() -> Settings {
    json!({
        "hideShorts": true,
        // Members-only videos need a paid membership and there is no account, so they never play.
        "hideMembersOnly": true,
        "markWatchedWhenEnded": true,
        "captionsOn": null,            // null: whatever YouTube does
        "details": "description",      // under the player: none | description | transcript
        "showsSearch": null,           // null: on, except in a kid profile
        // Lyrics from LRCLIB for songs in Music playlists. It tells a third party the
        // song's title and artist, so it's off until turned on; null: not asked yet.
        "lyricsLookup": null,
        // Where a song's lyrics show: "picture" (over the video, at the bottom, as in
        // karaoke) or "side" (beside it, a list to read and scroll).
        "lyricsPlacement": "picture",
        // Each folder's icon, folder name to icon name (core::folder_icons); null
        // until one is set here, and then the iOS app's own copy is what counts.
        "folderIcons": null,
        // Keep Videos: how long a video nobody touched stays (`rules::keep`):
        // "threeMonths", "oneYear" or "forever"; null is a year, until one is chosen.
        "keepVideos": null,
        "pin": null,                   // {salt, hash}
        "listOptions": null            // a kid profile's allowed list options
    }).as_object().unwrap().clone()
}

/// The iOS app's own settings in a profile.
pub const IOS_SETTINGS: &str = "ios";
/// Each app's own settings in a profile (the iOS app's, the Android app's), kept and given
/// back as they are, and how large each may grow.
pub const APP_SETTINGS: [&str; 2] = [IOS_SETTINGS, "android"];
pub const APP_SETTINGS_LIMIT: usize = 64 * 1024;
/// Every folder's icon, in a profile's settings and inside the iOS app's own.
pub const FOLDER_ICONS: &str = "folderIcons";

pub const SHOWS: [&str; 4] = ["unwatched", "watchLater", "history", "all"];
pub const GROUPINGS: [&str; 3] = ["channel", "none", "folder"];
pub const LAYOUTS: [&str; 3] = ["shelves", "grid", "list"];
pub const SORTS: [&str; 2] = ["newest", "oldest"];

fn order(section: &str) -> &'static [&'static str] {
    match section { "show" => &SHOWS, "grouping" => &GROUPINGS, "layout" => &LAYOUTS, _ => &SORTS }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Scope {
    /// "channel" or "folder".
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

/// Where the list was left: which list, how it's laid out, narrowed to one channel or
/// folder, or showing a playlist. And that list's own: how it's grouped and sorted,
/// how many videos a group shows, and which groups are folded. Each Show list
/// (Unwatched, Watch Later, History, All Videos) keeps those for itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Filter {
    pub show: String,
    pub grouping: String,
    pub layout: String,
    pub sort: String,
    /// Videos per Group: "5", "10", "25" or "all".
    #[serde(rename = "perGroup")]
    pub per_group: String,
    /// The folded groups of this list under this grouping.
    pub folds: Folds,
    pub scope: Option<Scope>,
    #[serde(rename = "playlistID")]
    pub playlist_id: Option<String>,
    /// Several playlists shown and played as one, in the order they're listed; null
    /// when the list is anything else. It reads like a playlist but is none.
    pub mix: Option<Vec<String>>,
}

impl Default for Filter {
    fn default() -> Self {
        Filter { show: "unwatched".into(), grouping: "channel".into(), layout: "shelves".into(), sort: "newest".into(),
            per_group: groups::default_per_group("unwatched").into(), folds: Folds::default(), scope: None, playlist_id: None, mix: None }
    }
}

/// How the screen that asks for the list shows it, which decides how much of each
/// group it gets: a grid's columns, and how often Show More was pressed in a group.
#[derive(Debug, Clone, Default)]
pub struct Showing {
    pub columns: usize,
    pub more: HashMap<String, u64>,
}

/// The most playlists one mix holds.
const MAX_MIX: usize = 500;
/// The most groups one list remembers as turned the other way.
const MAX_FOLD_EXCEPTIONS: usize = 5000;

/// A video that arrives from outside a channel's feed: a playlist's, a mix's, a
/// shared playlist's, or one a link named.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub video_id: String,
    pub title: String,
    pub author_name: Option<String>,
    pub author_channel_id: Option<String>,
    pub duration: Option<f64>,
    /// Seconds since it was uploaded, as far as known.
    pub approximate_age: Option<i64>,
}

impl From<&PlaylistVideo> for Incoming {
    fn from(video: &PlaylistVideo) -> Self {
        Incoming { video_id: video.video_id.clone(), title: video.title.clone(), author_name: video.author_name.clone(),
            author_channel_id: video.author_channel_id.clone(), duration: video.duration, approximate_age: video.approximate_age }
    }
}

impl From<&SharedVideo> for Incoming {
    fn from(video: &SharedVideo) -> Self {
        Incoming { video_id: video.video_id.clone(), title: video.title.clone(), author_name: video.author_name.clone(),
            author_channel_id: video.author_channel_id.clone(), duration: video.duration, approximate_age: None }
    }
}

impl Incoming {
    /// From what the interface sends back after a lookup. It is read as a
    /// stranger's text: IDs are checked and texts are cut to a sane length.
    pub fn from_json(value: &Value) -> Option<Incoming> {
        let text = |key: &str, limit: usize| value.get(key).and_then(Value::as_str).map(|text| text.chars().take(limit).collect::<String>());
        Some(Incoming {
            video_id: text("videoID", 11).filter(|id| is_video_id(id))?,
            title: text("title", 500).unwrap_or_default(),
            author_name: text("authorName", 300).filter(|name| !name.is_empty()),
            author_channel_id: text("authorChannelID", 24).filter(|id| is_channel_id(id)),
            duration: value.get("duration").and_then(Value::as_f64).filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < 1_000_000.0),
            // How long ago it was uploaded, in seconds, when a page said so ("2 years ago").
            approximate_age: value.get("approximateAge").and_then(Value::as_f64).filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < 100.0 * 365.0 * 86_400.0).map(|seconds| seconds as i64),
        })
    }
}

/// What a channel's members-only list said, when it was asked.
pub enum Members { NotAsked, NoList, List(Vec<String>) }

/// Why a name or a PIN was refused: "empty", "taken", "invalid", "last".
pub type Refusal = &'static str;

/// 8-4-4-4-12 hexadecimal digits, in either case.
pub fn is_uuid(text: &str) -> bool {
    text.len() == 36 && text.char_indices().all(|(index, character)| if [8, 13, 18, 23].contains(&index) { character == '-' } else { character.is_ascii_hexdigit() })
}

pub fn uuid() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn flag(settings: &Settings, key: &str) -> bool { settings.get(key).and_then(Value::as_bool) == Some(true) }

pub struct Session<'a> {
    pub data: &'a mut Data,
    pub device: &'a mut Device,
    /// Milliseconds since 1970: one moment for the whole call.
    pub now: i64,
    /// What this call changed ("videos", "channels", …), for telling the screens.
    pub changes: Vec<&'static str>,
    pub random: fn() -> f64,
    /// The videos this user keeps on the server: they stay in the library.
    pub kept: std::sync::Arc<HashSet<String>>,
}

impl<'a> Session<'a> {
    pub fn new(data: &'a mut Data, device: &'a mut Device, now: i64) -> Self {
        // A device may still point at a profile deleted from another one.
        if !data.profiles.iter().any(|profile| profile.id == device.current_profile_id) {
            device.current_profile_id = data.profiles.first().map(|profile| profile.id.clone()).unwrap_or_else(|| MAIN_PROFILE.to_string());
        }
        Session { data, device, now, changes: Vec::new(), random: rules::random, kept: Default::default() }
    }

    fn changed(&mut self, what: &'static str) { if !self.changes.contains(&what) { self.changes.push(what); } }

    pub fn profile_id(&self) -> &str { &self.device.current_profile_id }

    // ---- Profiles and settings

    pub fn profile(&self, id: &str) -> &Profile {
        self.data.profiles.iter().find(|profile| profile.id == id).unwrap_or(&self.data.profiles[0])
    }

    fn profile_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.data.profiles.iter_mut().find(|profile| profile.id == id)
    }

    pub fn settings(&self, id: &str) -> Settings {
        let mut settings = default_settings();
        for (key, value) in &self.profile(id).settings { settings.insert(key.clone(), value.clone()); }
        settings
    }

    fn current_settings(&self) -> Settings { self.settings(&self.device.current_profile_id.clone()) }

    fn list_options(settings: &Settings) -> kid::ListOptions {
        settings.get("listOptions").and_then(|value| serde_json::from_value::<kid::ListOptions>(value.clone()).ok())
            .filter(|options| !options.is_empty()).unwrap_or_else(kid::default_list_options)
    }

    fn profile_summary(&self, profile: &Profile) -> Value {
        let mut settings = self.settings(&profile.id);
        let has_pin = settings.get("pin").is_some_and(|pin| !pin.is_null());
        // The PIN's hash never leaves the server.
        settings.remove("pin");
        let shows_search = settings.get("showsSearch").and_then(Value::as_bool).unwrap_or(!profile.is_kid);
        // What counts, wherever it is kept.
        settings.insert(FOLDER_ICONS.into(), json!(Self::folder_icons_of(profile)));
        json!({
            "id": profile.id, "name": profile.name, "isKid": profile.is_kid, "isMain": profile.id == MAIN_PROFILE,
            "hasPIN": has_pin, "showsSearch": shows_search,
            // The picture itself is asked for by `profilePhoto`, only when this changes.
            "photoVersion": profile.photo.as_deref().map(rules::photo::version),
            "listOptions": if profile.is_kid { json!(Self::list_options(&settings)) } else { Value::Null },
            "settings": settings
        })
    }

    /// This device's own state, without where each list was left.
    pub fn device_state(&self) -> Value {
        let mut device = serde_json::to_value(&*self.device).unwrap();
        device.as_object_mut().unwrap().remove("filters");
        device
    }

    pub fn state(&self) -> Value {
        let device = self.device_state();
        json!({
            "profile": self.profile_summary(self.profile(self.profile_id())),
            "profiles": self.profiles().into_iter().map(|profile| self.profile_summary(profile)).collect::<Vec<_>>(),
            "device": device,
            "filter": self.filter(),
            "hasChannels": self.channels_of(self.profile_id()).next().is_some()
        })
    }

    /// A profile's folder icons. Its own `folderIcons` once there is one; until then
    /// the copy the iOS app keeps inside its own settings, which is where it kept them
    /// before every app shared them. That copy is the one thing of `ios` read here.
    fn folder_icons_of(profile: &Profile) -> Icons {
        let kept = profile.settings.get(FOLDER_ICONS).filter(|icons| icons.is_object())
            .or_else(|| profile.settings.get(IOS_SETTINGS).and_then(|ios| ios.get(FOLDER_ICONS)));
        kept.and_then(folder_icons::cleaned).unwrap_or_default()
    }

    /// The open profile's folders that have an icon of their own, by the icon's name.
    pub fn folder_icons(&self) -> Icons {
        let folders = self.folders();
        Self::folder_icons_of(self.profile(self.profile_id())).into_iter().filter(|(folder, _)| folders.contains(folder)).collect()
    }

    fn write_folder_icons(&mut self, icons: Icons) {
        let id = self.profile_id().to_string();
        if let Some(profile) = self.profile_mut(&id) { profile.settings.insert(FOLDER_ICONS.into(), json!(icons)); }
        self.changed("settings");
    }

    /// Gives a folder of the open profile an icon; "folder" or none is the plain one.
    /// The name may be a folder that is about to be made (a channel gets it next).
    /// Icons of folders that are gone are let go on the way.
    pub fn set_folder_icon(&mut self, folder: &str, icon: Option<&str>) -> Result<(), Refusal> {
        let Some(folder) = self.folder_name(Some(folder)) else { return Err("empty") };
        if icon.is_some_and(|icon| icon.chars().count() > 40) { return Err("invalid"); }
        let mut icons = self.folder_icons();
        if let Some(kept) = Self::folder_icons_of(self.profile(self.profile_id())).remove(&folder) { icons.insert(folder.clone(), kept); }
        folder_icons::set(&mut icons, &folder, icon);
        self.write_folder_icons(icons);
        Ok(())
    }

    /// Sets the settings named in `patch`; any other key is dropped. `ios` and `android`
    /// are those apps' own (a button layout, picture in picture, …): each an object kept
    /// and given back as it is, never read here. Its keys are merged into what is kept,
    /// a key set to null is removed, and `ios: null` removes it all.
    pub fn set_settings(&mut self, id: &str, patch: &Value) -> Result<(), Refusal> {
        let defaults = default_settings();
        let Some(patch) = patch.as_object() else { return Ok(()) };
        let Some(profile) = self.profile_mut(id) else { return Ok(()) };
        // Checked before anything is set, so a refused patch sets nothing.
        let mut apps = Vec::new();
        for app in APP_SETTINGS {
            match patch.get(app) {
                None => {}
                Some(Value::Null) => apps.push((app, Value::Null)),
                Some(Value::Object(changes)) => {
                    let mut kept = profile.settings.get(app).and_then(Value::as_object).cloned().unwrap_or_default();
                    for (key, value) in changes {
                        if value.is_null() { kept.remove(key); } else { kept.insert(key.clone(), value.clone()); }
                    }
                    if Value::Object(kept.clone()).to_string().len() > APP_SETTINGS_LIMIT { return Err("tooBig"); }
                    apps.push((app, if kept.is_empty() { Value::Null } else { Value::Object(kept) }));
                }
                Some(_) => return Err("invalid"),
            }
        }
        // Folder icons whole, as an app that mirrors the library sends them: text to
        // text. Null is no icons, which is kept, so the iOS app's old copy stays out.
        let icons = match patch.get(FOLDER_ICONS) {
            None => None,
            Some(Value::Null) => Some(Icons::new()),
            Some(given) => Some(folder_icons::cleaned(given).ok_or("invalid")?),
        };
        for (key, value) in patch {
            // A period is a name (one from a later version is kept as written) or none chosen.
            if key == "keepVideos" && !(value.is_null() || value.as_str().is_some_and(|name| name.chars().count() <= 40)) { continue; }
            // The PIN has its own door, which hashes it.
            if defaults.contains_key(key) && key != "pin" && key != FOLDER_ICONS { profile.settings.insert(key.clone(), value.clone()); }
        }
        if let Some(icons) = icons { profile.settings.insert(FOLDER_ICONS.into(), json!(icons)); }
        for (app, kept) in apps {
            if kept.is_null() { profile.settings.remove(app); } else { profile.settings.insert(app.into(), kept); }
        }
        self.changed("settings");
        // A shorter period removes what it no longer keeps at once.
        if patch.contains_key("keepVideos") { self.clean_up(id); }
        Ok(())
    }

    // ---- Keep Videos: a library that stays small (`rules::keep`)

    fn keep_period(&self, profile_id: &str) -> keep::Period {
        keep::Period::from_setting(self.profile(profile_id).settings.get("keepVideos"))
    }

    /// The videos of a profile that `period` no longer keeps, and those of no followed
    /// channel that nothing shows any more.
    fn removable_videos(&self, profile_id: &str, period: keep::Period) -> HashSet<String> {
        let followed: HashSet<&str> = self.channels_of(profile_id).map(|channel| channel.channel_id.as_str()).collect();
        let playlists: HashSet<&str> = self.data.playlists.iter().filter(|playlist| playlist.profile_id == profile_id).map(|playlist| playlist.id.as_str()).collect();
        let listed: HashSet<&str> = self.data.items.iter().filter(|item| playlists.contains(item.playlist_id.as_str())).map(|item| item.video_id.as_str()).collect();
        let videos: Vec<&Video> = self.videos_of(profile_id).collect();
        let seen: Vec<keep::Video> = videos.iter().map(|video| keep::Video {
            channel: video.channel_id.as_deref().filter(|id| followed.contains(id)),
            is_short: video.is_short,
            published_at: video.published_at.filter(|at| *at != 0),
            is_yours: self.kept.contains(&video.video_id) || keep::is_yours(video.last_played_at.is_some(), video.watch_later_at.is_some(), listed.contains(video.video_id.as_str()), video.position),
        }).collect();
        let mut gone: HashSet<String> = keep::removable(&seen, period, self.now).into_iter().map(|index| videos[index].video_id.clone()).collect();
        for (video, seen) in videos.iter().zip(&seen) {
            // Only a video that names no channel at all: one whose channel isn't followed
            // any more still shows in All Videos, and stays.
            let has_channel = video.channel_id.as_deref().is_some_and(|id| !id.is_empty());
            if keep::is_forgotten(has_channel, seen.is_yours, video.first_seen_at, self.now) { gone.insert(video.video_id.clone()); }
        }
        gone
    }

    /// How many videos choosing `period` would remove now: asked before a shorter one is chosen.
    pub fn keep_videos_count(&self, profile_id: &str, period: &Value) -> usize {
        self.removable_videos(profile_id, keep::Period::from_setting(Some(period))).len()
    }

    /// Removes what the profile no longer keeps, and says how many went. History,
    /// Watch Later and playlists never change. An app that mirrors the library hears
    /// of each removal as a deleted row.
    pub fn clean_up(&mut self, profile_id: &str) -> usize {
        let gone = self.removable_videos(profile_id, self.keep_period(profile_id));
        if gone.is_empty() { return 0; }
        self.data.videos.retain(|video| !(video.profile_id == profile_id && gone.contains(&video.video_id)));
        self.changed("videos");
        gone.len()
    }

    pub fn set_device(&mut self, patch: &Value) {
        if let Some(value) = patch.get("quality") { self.device.quality = value.clone(); }
        if let Some(value) = patch.get("transcriptLanguage") { self.device.transcript_language = value.clone(); }
        if let Some(value) = patch.get("onboarded").and_then(Value::as_bool) { self.device.onboarded = value; }
        self.changed("settings");
    }

    /// Names are never empty and never almost the same as another profile's.
    fn check_profile_name(&self, name: &str, except: Option<&str>) -> Result<String, Refusal> {
        let trimmed = name.trim();
        if trimmed.is_empty() { return Err("empty"); }
        let others: Vec<String> = self.data.profiles.iter().filter(|profile| Some(profile.id.as_str()) != except).map(|profile| profile.name.clone()).collect();
        if names::existing(trimmed, &others).is_some() { return Err("taken"); }
        Ok(trimmed.to_string())
    }

    pub fn create_profile(&mut self, name: &str, is_kid: bool) -> Result<String, Refusal> { self.create_profile_with_id(name, is_kid, None) }

    /// With `id`, the new profile has that ID (see `chosen_id`); without, a new one.
    pub fn create_profile_with_id(&mut self, name: &str, is_kid: bool, id: Option<&str>) -> Result<String, Refusal> {
        let id = self.chosen_id(id)?;
        let name = self.check_profile_name(name, None)?;
        let sort_index = next_index(self.data.profiles.iter().map(|profile| profile.sort_index));
        self.data.profiles.push(Profile { id: id.clone(), name, is_kid: false, settings: Settings::new(), created_at: self.now, sort_index, photo: None });
        if is_kid { self.set_kid(&id, true); }
        self.changed("profiles");
        Ok(id)
    }

    /// The ID for a new profile or playlist. An app that shows the new one at once
    /// (the iOS app) names it itself, so the server's row lands on the app's own:
    /// a UUID, kept as it was sent, that no profile or playlist of this user has in
    /// any case, in any profile. Never swapped for another: the app relies on it.
    fn chosen_id(&self, id: Option<&str>) -> Result<String, Refusal> {
        let Some(id) = id else { return Ok(uuid()) };
        if !is_uuid(id) { return Err("invalid"); }
        let taken = self.data.profiles.iter().map(|profile| &profile.id).chain(self.data.playlists.iter().map(|playlist| &playlist.id))
            .any(|existing| existing.eq_ignore_ascii_case(id));
        if taken { Err("taken") } else { Ok(id.to_string()) }
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), Refusal> {
        let name = self.check_profile_name(name, Some(id))?;
        if let Some(profile) = self.profile_mut(id) { profile.name = name; }
        self.changed("profiles");
        Ok(())
    }

    /// Sets the profile's picture (base64 of a JPEG or PNG), or takes it away with `None`.
    pub fn set_profile_photo(&mut self, id: &str, photo: Option<&str>) -> Result<(), Refusal> {
        let photo = photo.map(rules::photo::check).transpose()?;
        let Some(profile) = self.profile_mut(id) else { return Ok(()) };
        if profile.photo == photo { return Ok(()); }
        profile.photo = photo;
        self.changed("profiles");
        Ok(())
    }

    /// The profile's picture as an address an image shows (`data:`), for a screen
    /// whose `photoVersion` changed.
    pub fn profile_photo(&self, id: &str) -> Option<String> {
        let photo = self.data.profiles.iter().find(|profile| profile.id == id)?.photo.as_deref()?;
        Some(format!("data:{};base64,{photo}", rules::photo::kind(photo)))
    }

    /// The main profile is the parent's and can never be a kid's or be deleted.
    pub fn set_kid(&mut self, id: &str, is_kid: bool) {
        if id == MAIN_PROFILE { return; }
        let Some(profile) = self.profile_mut(id) else { return };
        profile.is_kid = is_kid;
        if is_kid {
            profile.settings.insert("details".into(), json!("none"));
            profile.settings.insert("showsSearch".into(), Value::Null);
            if profile.settings.get("listOptions").is_none_or(Value::is_null) {
                profile.settings.insert("listOptions".into(), json!(kid::default_list_options()));
            }
        }
        self.changed("profiles");
    }

    pub fn delete_profile(&mut self, id: &str) {
        if id == MAIN_PROFILE || !self.data.profiles.iter().any(|profile| profile.id == id) { return; }
        let playlists: HashSet<String> = self.data.playlists.iter().filter(|playlist| playlist.profile_id == id).map(|playlist| playlist.id.clone()).collect();
        self.data.profiles.retain(|profile| profile.id != id);
        self.data.channels.retain(|channel| channel.profile_id != id);
        self.data.videos.retain(|video| video.profile_id != id);
        self.data.playlists.retain(|playlist| playlist.profile_id != id);
        self.data.items.retain(|item| !playlists.contains(&item.playlist_id));
        self.device.filters.remove(id);
        if self.device.current_profile_id == id { self.device.current_profile_id = MAIN_PROFILE.to_string(); }
        self.changed("profiles");
    }

    /// In the order the person set, else the order they were made in.
    pub fn profiles(&self) -> Vec<&Profile> {
        let mut profiles: Vec<&Profile> = self.data.profiles.iter().collect();
        sort_by_index(&mut profiles, |profile| profile.sort_index);
        profiles
    }

    /// The profiles in the order of `ids`; any left out follow, as they were.
    pub fn set_profile_order(&mut self, ids: &[String]) {
        let current: Vec<String> = self.profiles().iter().map(|profile| profile.id.clone()).collect();
        for (id, index) in numbered(&current, ids) {
            if let Some(profile) = self.profile_mut(&id) { profile.sort_index = Some(index); }
        }
        self.changed("profiles");
    }

    pub fn switch_profile(&mut self, id: &str) {
        if !self.data.profiles.iter().any(|profile| profile.id == id) { return; }
        self.device.current_profile_id = id.to_string();
        self.changed("profiles");
    }

    pub fn set_pin(&mut self, id: &str, pin: &str) -> Result<(), Refusal> {
        if !kid::is_valid_pin(pin) { return Err("invalid"); }
        let stored = kid::hash_pin(pin, None);
        if let Some(profile) = self.profile_mut(id) { profile.settings.insert("pin".into(), json!({ "salt": stored.salt, "hash": stored.hash })); }
        self.changed("settings");
        Ok(())
    }

    pub fn remove_pin(&mut self, id: &str) {
        if let Some(profile) = self.profile_mut(id) { profile.settings.insert("pin".into(), Value::Null); }
        self.changed("settings");
    }

    pub fn check_pin(&self, pin: &str, id: &str) -> bool {
        let settings = self.settings(id);
        let text = |key: &str| settings.get("pin").and_then(|pin| pin.get(key)).and_then(Value::as_str).map(str::to_string);
        let stored = text("salt").zip(text("hash")).map(|(salt, hash)| kid::StoredPIN { salt, hash });
        kid::matches_pin(pin, stored.as_ref())
    }

    pub fn set_list_option(&mut self, id: &str, section: &str, value: &str, is_on: bool) -> Result<(), Refusal> {
        // Only the sections and choices there are: nothing else can be switched on.
        if !["show", "grouping", "layout", "sort"].contains(&section) || !order(section).contains(&value) { return Err("invalid"); }
        let current = Self::list_options(&self.settings(id));
        let next = kid::set_list_option(&current, section, value, is_on).ok_or("last")?;
        // listOptions is always taken: only an app's own settings can be refused.
        let _ = self.set_settings(id, &json!({ "listOptions": next }));
        Ok(())
    }

    // ---- The list's filter (where the list was left, per profile on this device)

    pub fn filter(&self) -> Filter {
        let mut saved = Filter::default();
        let stored = self.device.filters.get(self.profile_id());
        let text = |from: Option<&Value>, key: &str| from.and_then(|from| from.get(key)).and_then(Value::as_str).map(str::to_string);
        let known = |section: &str, value: Option<String>| value.filter(|value| order(section).contains(&value.as_str()));
        let options = self.profile(self.profile_id()).is_kid.then(|| Self::list_options(&self.current_settings()));
        let allowed = |section: &str, value: String| match &options { Some(options) => kid::resolve(options, section, &value, order(section)), None => value };

        if let Some(value) = known("show", text(stored, "show")) { saved.show = value; }
        saved.show = allowed("show", saved.show);
        if let Some(value) = known("layout", text(stored, "layout")) { saved.layout = value; }
        saved.layout = allowed("layout", saved.layout);
        // The open list's own. A filter saved before each list had its own gives its
        // one choice to every list.
        let list = stored.and_then(|stored| stored.get("lists")).and_then(|lists| lists.get(saved.show.as_str()));
        for (section, place) in [("grouping", &mut saved.grouping), ("sort", &mut saved.sort)] {
            if let Some(value) = known(section, text(list, section)).or_else(|| known(section, text(stored, section))) { *place = value; }
            *place = allowed(section, std::mem::take(place));
        }
        saved.per_group = text(list, "perGroup").filter(|value| groups::PER_GROUP.contains(&value.as_str()))
            .unwrap_or_else(|| groups::default_per_group(&saved.show).to_string());
        saved.folds = list.and_then(|list| list.get("folds")).and_then(|folds| folds.get(saved.grouping.as_str()))
            .and_then(|folds| serde_json::from_value(folds.clone()).ok()).unwrap_or_default();

        saved.playlist_id = text(stored, "playlistID").filter(|id| self.playlist(id).is_some());
        // A mix is its playlists that still exist, as they're listed. One left is that
        // playlist; none left is no mix.
        let picked: Vec<&str> = stored.and_then(|stored| stored.get("mix")).and_then(Value::as_array).map(|ids| ids.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if !picked.is_empty() {
            let mut mix: Vec<String> = self.playlists_of().iter().filter(|playlist| picked.contains(&playlist.id.as_str())).map(|playlist| playlist.id.clone()).collect();
            match mix.len() {
                0 => {}
                1 => saved.playlist_id = mix.pop(),
                _ => { saved.playlist_id = None; saved.mix = Some(mix); }
            }
        }
        saved.scope = stored.and_then(|stored| stored.get("scope")).and_then(|scope| serde_json::from_value::<Scope>(scope.clone()).ok()).filter(|scope| match scope.kind.as_str() {
            "channel" => self.channels_of(self.profile_id()).any(|channel| channel.channel_id == scope.value),
            "folder" => self.folders().contains(&scope.value),
            _ => false,
        });
        saved
    }

    /// `show`, `layout`, `scope`, `playlistID` and `mix` are the screen's; `grouping`,
    /// `sort` and `perGroup` are set for the list that shows once the patch is in.
    /// `mix` is the playlists to show as one; it lasts until another list is chosen
    /// (a patch with `show`, `scope` or `playlistID`). A playlist that opens this way,
    /// alone or as a mix of one, is noted as opened last.
    pub fn set_filter(&mut self, patch: &Value) -> Filter {
        let profile = self.profile_id().to_string();
        let mut next = self.device.filters.get(&profile).and_then(Value::as_object).cloned().unwrap_or_default();
        for key in ["show", "layout", "scope", "playlistID"] {
            if let Some(value) = patch.get(key) { next.insert(key.to_string(), value.clone()); }
        }
        let chooses_a_list = ["show", "scope", "playlistID"].iter().any(|key| patch.get(key).is_some());
        match patch.get("mix").and_then(Value::as_array) {
            Some(ids) => {
                let ids: Vec<&str> = ids.iter().filter_map(Value::as_str).take(MAX_MIX).collect();
                next.insert("mix".into(), json!(ids));
                next.insert("playlistID".into(), Value::Null);
            }
            None if chooses_a_list || patch.get("mix").is_some() => { next.remove("mix"); }
            None => {}
        }
        self.device.filters.insert(profile.clone(), Value::Object(next));
        if patch.get("playlistID").is_some() || patch.get("mix").is_some() {
            if let Some(opened) = self.filter().playlist_id { self.note_opened(&opened); }
        }
        let own: Vec<(&str, &Value)> = ["grouping", "sort", "perGroup"].into_iter().filter_map(|key| {
            let value = patch.get(key)?;
            let known = if key == "perGroup" { &groups::PER_GROUP[..] } else { order(key) };
            value.as_str().is_some_and(|value| known.contains(&value)).then_some((key, value))
        }).collect();
        if !own.is_empty() { self.change_list(|list| for (key, value) in &own { list.insert(key.to_string(), (*value).clone()); }); }
        self.changed("filter");
        self.filter()
    }

    /// The playlists opened last on this device, newest first (`rules::recent`).
    fn recent_playlists(&self) -> Vec<String> {
        let saved: Vec<String> = self.device.filters.get(self.profile_id()).and_then(|stored| stored.get("recentPlaylists")).and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        recent::kept(&saved)
    }

    fn note_opened(&mut self, playlist_id: &str) {
        let next = recent::opened(&self.recent_playlists(), playlist_id);
        let profile = self.profile_id().to_string();
        if let Some(stored) = self.device.filters.get_mut(&profile).and_then(Value::as_object_mut) { stored.insert("recentPlaylists".into(), json!(next)); }
    }

    /// A mix's Shuffle and Repeat: this device's, kept with the filter, where a
    /// playlist's are the library's.
    fn mix_settings(&self) -> (bool, String) {
        let stored = self.device.filters.get(self.profile_id()).and_then(|stored| stored.get("mixSettings"));
        let mode = stored.and_then(|settings| settings.get("repeatMode")).and_then(Value::as_str).filter(|mode| ["off", "all", "one"].contains(mode)).unwrap_or("off");
        (stored.and_then(|settings| settings.get("shuffles")).and_then(Value::as_bool) == Some(true), mode.to_string())
    }

    pub fn set_mix_settings(&mut self, patch: &Value) {
        let (mut shuffles, mut mode) = self.mix_settings();
        if let Some(value) = patch.get("shuffles").and_then(Value::as_bool) { shuffles = value; }
        if let Some(value) = patch.get("repeatMode").and_then(Value::as_str).filter(|mode| ["off", "all", "one"].contains(mode)) { mode = value.to_string(); }
        let profile = self.profile_id().to_string();
        let stored = self.device.filters.entry(profile).or_insert_with(|| json!({}));
        if let Some(stored) = stored.as_object_mut() { stored.insert("mixSettings".into(), json!({ "shuffles": shuffles, "repeatMode": mode })); }
        self.changed("filter");
    }

    /// Changes what the open list keeps for itself.
    fn change_list(&mut self, change: impl FnOnce(&mut Map<String, Value>)) {
        let (profile, show) = (self.profile_id().to_string(), self.filter().show);
        let object = |value: Option<Value>| match value { Some(Value::Object(map)) => map, _ => Map::new() };
        let mut stored = object(self.device.filters.remove(&profile));
        let mut lists = object(stored.remove("lists"));
        let mut list = object(lists.remove(&show));
        change(&mut list);
        lists.insert(show, Value::Object(list));
        stored.insert("lists".into(), Value::Object(lists));
        self.device.filters.insert(profile, Value::Object(stored));
    }

    fn change_folds(&mut self, change: impl FnOnce(&mut Folds)) -> Filter {
        let filter = self.filter();
        let mut folds = filter.folds;
        change(&mut folds);
        self.change_list(|list| {
            let mut by_grouping = match list.remove("folds") { Some(Value::Object(map)) => map, _ => Map::new() };
            by_grouping.insert(filter.grouping, json!(folds));
            list.insert("folds".into(), Value::Object(by_grouping));
        });
        self.changed("filter");
        self.filter()
    }

    /// Folds one group of the open list away, or opens it again. `group` is its key
    /// in the list: a channel's ID, a folder's name.
    pub fn fold_group(&mut self, group: &str) -> Filter {
        self.change_folds(|folds| {
            // A list that already remembers this many takes no more: a group can still be opened.
            if folds.exceptions.len() < MAX_FOLD_EXCEPTIONS || folds.exceptions.contains(group) { folds.toggle(group); }
        })
    }

    /// Collapse All or Expand All: every group of the open list, those that arrive later too.
    pub fn fold_all_groups(&mut self, folded: bool) -> Filter {
        self.change_folds(|folds| folds.set_all(folded))
    }

    // ---- Reading

    pub fn channels_of<'s>(&'s self, profile_id: &'s str) -> impl Iterator<Item = &'s Channel> + 's {
        self.data.channels.iter().filter(move |channel| channel.profile_id == profile_id)
    }

    pub fn videos_of<'s>(&'s self, profile_id: &'s str) -> impl Iterator<Item = &'s Video> + 's {
        self.data.videos.iter().filter(move |video| video.profile_id == profile_id)
    }

    pub fn video(&self, video_id: &str) -> Option<&Video> {
        self.videos_of(self.profile_id()).find(|video| video.video_id == video_id)
    }

    fn video_mut(&mut self, video_id: &str) -> Option<&mut Video> {
        let profile = self.device.current_profile_id.clone();
        self.data.videos.iter_mut().find(|video| video.profile_id == profile && video.video_id == video_id)
    }

    /// The open profile's videos by ID, for calls that look up many.
    fn video_index(&self) -> HashMap<&str, &Video> {
        self.videos_of(self.profile_id()).map(|video| (video.video_id.as_str(), video)).collect()
    }

    pub fn folders(&self) -> Vec<String> {
        let mut folders: Vec<String> = self.channels_of(self.profile_id()).filter_map(|channel| channel.folder.clone()).filter(|folder| !folder.is_empty())
            .collect::<HashSet<_>>().into_iter().collect();
        folders.sort_by(|a, b| natural_order(a, b).then_with(|| a.cmp(b)));
        folders
    }

    pub fn channels(&self) -> Value {
        let mut unwatched: HashMap<&str, usize> = HashMap::new();
        for video in self.visible_videos() {
            if !video.is_watched { *unwatched.entry(video.channel_id.as_deref().unwrap_or("")).or_default() += 1; }
        }
        let mut channels: Vec<&Channel> = self.channels_of(self.profile_id()).collect();
        channels.sort_by(|a, b| natural_order(&a.title, &b.title));
        channels.into_iter().map(|channel| json!({
            "channelID": channel.channel_id, "title": channel.title, "avatarURL": channel.avatar_url,
            "folder": channel.folder.as_deref().filter(|folder| !folder.is_empty()),
            "unwatched": unwatched.get(channel.channel_id.as_str()).copied().unwrap_or(0)
        })).collect()
    }

    /// The person's channels' videos, minus what the profile hides.
    fn visible_videos(&self) -> Vec<&Video> {
        let settings = self.current_settings();
        let (hide_shorts, hide_members) = (flag(&settings, "hideShorts"), flag(&settings, "hideMembersOnly"));
        self.videos_of(self.profile_id()).filter(|video| video.channel_id.as_deref().is_some_and(|id| !id.is_empty())
            && !(hide_shorts && video.is_short) && !(hide_members && video.is_members_only == Some(true))).collect()
    }

    fn channel_map(&self) -> HashMap<&str, &Channel> {
        self.channels_of(self.profile_id()).map(|channel| (channel.channel_id.as_str(), channel)).collect()
    }

    fn dto(video: &Video, channels: &HashMap<&str, &Channel>) -> Value {
        let channel = video.channel_id.as_deref().and_then(|id| channels.get(id));
        json!({
            "videoID": video.video_id, "title": video.title,
            "channelID": channel.map(|channel| &channel.channel_id),
            "channelTitle": channel.map(|channel| channel.title.clone()).unwrap_or_else(|| video.author_name.clone().unwrap_or_default()),
            "folder": channel.and_then(|channel| channel.folder.as_deref().filter(|folder| !folder.is_empty())),
            "publishedAt": video.published_at.filter(|at| *at != 0),
            "duration": video.duration.filter(|seconds| *seconds != 0.0),
            "position": video.position,
            "isWatched": video.is_watched, "watchLater": video.watch_later_at.is_some_and(|at| at != 0),
            "lastPlayedAt": video.last_played_at.filter(|at| *at != 0),
            "isMembersOnly": video.is_members_only == Some(true)
        })
    }

    /// A channel's videos read live from YouTube, as a list shows them: those the
    /// library doesn't hold and the profile doesn't hide. They are nobody's yet: each
    /// arrives watched, with the date its page estimated, and `isOlder` says it is
    /// not saved. Null when the profile doesn't follow the channel.
    pub fn older_videos(&self, channel_id: &str, fetched: &[crate::core::FetchedVideo]) -> Option<Vec<Value>> {
        let channel = self.channels_of(self.profile_id()).find(|channel| channel.channel_id == channel_id)?;
        let held: HashSet<&str> = self.videos_of(self.profile_id()).map(|video| video.video_id.as_str()).collect();
        let hides_members = flag(&self.current_settings(), "hideMembersOnly");
        Some(fetched.iter().filter(|video| !held.contains(video.video_id.as_str()) && !(hides_members && video.is_members_only == Some(true))).map(|video| json!({
            "videoID": video.video_id, "title": video.title, "channelID": channel.channel_id, "channelTitle": channel.title,
            "folder": channel.folder.as_deref().filter(|folder| !folder.is_empty()),
            "publishedAt": video.published_at, "duration": video.duration.filter(|seconds| *seconds != 0.0),
            "position": 0.0, "isWatched": true, "watchLater": false, "lastPlayedAt": null,
            "isMembersOnly": video.is_members_only == Some(true), "isOlder": true
        })).collect())
    }

    pub fn video_dto(&self, video_id: &str) -> Value {
        let Some(video) = self.video(video_id) else { return Value::Null };
        let mut dto = Self::dto(video, &self.channel_map());
        dto["details"] = json!(video.details);
        dto
    }

    pub fn sidebar(&self) -> Value {
        let index = self.video_index();
        let listed: Vec<String> = self.playlists_of().iter().map(|playlist| playlist.id.clone()).collect();
        let mut item_counts: HashMap<&str, usize> = HashMap::new();
        for item in &self.data.items {
            if index.contains_key(item.video_id.as_str()) { *item_counts.entry(item.playlist_id.as_str()).or_default() += 1; }
        }
        json!({
            "counts": {
                "unwatched": self.visible_videos().iter().filter(|video| !video.is_watched).count(),
                "watchLater": self.videos_of(self.profile_id()).filter(|video| video.watch_later_at.is_some()).count()
            },
            "playlists": self.playlists_of().iter().map(|playlist| json!({ "id": playlist.id, "name": playlist.name,
                "kind": Self::playlist_kind(playlist).as_str(), "count": item_counts.get(playlist.id.as_str()).copied().unwrap_or(0),
                "isFollowed": playlist.source_list_id.is_some() })).collect::<Vec<_>>(),
            // What a menu with little room lists of them: the ones opened last, and
            // whether it ends in All Playlists.
            "shownPlaylists": recent::shown(&self.recent_playlists(), &listed),
            "offersAllPlaylists": recent::offers_all(listed.len()),
            "folders": self.folders(),
            // The folders that have an icon of their own; the rest show the plain folder.
            "folderIcons": self.folder_icons(),
            "filter": self.filter()
        })
    }

    /// All Playlists: every playlist by name with its kind and count, or with a
    /// search those whose name has every word of it (as the video search), and the
    /// open mix's playlists, which a screen ticks to start with.
    pub fn all_playlists(&self, search: &str) -> Value {
        let words = rules::search::words(search);
        let sidebar = self.sidebar();
        let all = sidebar["playlists"].as_array().cloned().unwrap_or_default();
        let found: Vec<&Value> = all.iter().filter(|playlist| words.is_empty() || rules::search::finds(&words, playlist["name"].as_str().unwrap_or(""), "")).collect();
        let filter = self.filter();
        json!({ "playlists": found, "total": all.len(), "mix": filter.mix, "playlistID": filter.playlist_id,
            "shuffles": self.mix_settings().0, "repeatMode": self.mix_settings().1 })
    }

    // ---- A mix: several playlists as one

    /// The mix's videos: playlist by playlist as listed, each once, where it comes first.
    fn mix_videos(&self, mix: &[String]) -> Vec<&Video> {
        let index = self.video_index();
        let ids = combined::video_ids(&mix.iter().map(|id| self.playlist_videos(id).iter().map(|video| video.video_id.clone()).collect()).collect::<Vec<_>>());
        ids.iter().filter_map(|id| index.get(id.as_str()).copied()).collect()
    }

    /// The mix's songs, each with the Music playlist it comes from (the first that
    /// holds it): a song keeps no place and no watched mark, and lyrics are asked
    /// for by that playlist.
    fn mix_songs(&self, mix: &[String]) -> HashMap<String, String> {
        let playlists: Vec<(PlaylistKind, Vec<String>)> = mix.iter().filter_map(|id| self.playlist(id))
            .map(|playlist| (Self::playlist_kind(playlist), self.playlist_videos(&playlist.id).iter().map(|video| video.video_id.clone()).collect())).collect();
        let songs = combined::song_ids(&playlists);
        let mut from: HashMap<String, String> = HashMap::new();
        for (id, (kind, videos)) in mix.iter().zip(&playlists) {
            if *kind != PlaylistKind::Music { continue; }
            for video in videos.iter().filter(|video| songs.contains(*video)) { from.entry(video.clone()).or_insert_with(|| id.clone()); }
        }
        from
    }

    /// A video of a mix as the screens get it: a song says so, and which playlist it is from.
    fn mix_dto(video: &Video, channels: &HashMap<&str, &Channel>, songs: &HashMap<String, String>) -> Value {
        let mut dto = Self::dto(video, channels);
        dto["isSong"] = json!(songs.contains_key(&video.video_id));
        dto["fromPlaylistID"] = json!(songs.get(&video.video_id));
        dto
    }

    fn mix_header(&self, mix: &[String]) -> Value {
        let videos = self.mix_videos(mix);
        let kinds: Vec<PlaylistKind> = mix.iter().filter_map(|id| self.playlist(id)).map(Self::playlist_kind).collect();
        let duration = (!videos.is_empty() && videos.iter().all(|video| video.duration.is_some_and(|seconds| seconds != 0.0)))
            .then(|| videos.iter().filter_map(|video| video.duration).sum::<f64>());
        let (shuffles, repeat_mode) = self.mix_settings();
        json!({
            "playlists": mix.iter().filter_map(|id| self.playlist(id)).map(|playlist| json!({ "id": playlist.id, "name": playlist.name,
                "kind": Self::playlist_kind(playlist).as_str(), "count": self.playlist_videos(&playlist.id).len() })).collect::<Vec<_>>(),
            "count": videos.len(), "duration": duration,
            // Music only when every playlist in it is; else each video goes by `isSong`.
            "kind": if combined::plays_as_music(&kinds) { "music" } else { "videos" },
            // What it would be saved as; null for both kinds, when the person is asked.
            "sharedKind": combined::shared_kind(&kinds).map(PlaylistKind::as_str),
            "shuffles": shuffles, "repeatMode": repeat_mode
        })
    }

    /// Save as Playlist: a copy of what the open mix holds, each video once in the
    /// mix's order, with its Shuffle and Repeat, opened in the mix's place. `kind` is
    /// asked of the person only for a mix of both kinds. Also copies an open playlist.
    pub fn save_as_playlist(&mut self, name: &str, kind: Option<PlaylistKind>) -> Result<(String, String), Refusal> {
        let filter = self.filter();
        let (ids, kind, shuffles, repeat_mode): (Vec<String>, PlaylistKind, bool, String) = if let Some(mix) = &filter.mix {
            let header = self.mix_header(mix);
            let shared = header["sharedKind"].as_str().map(PlaylistKind::from_text);
            (self.mix_videos(mix).iter().map(|video| video.video_id.clone()).collect(), shared.or(kind).ok_or("kind")?,
                header["shuffles"] == json!(true), header["repeatMode"].as_str().unwrap_or("off").to_string())
        } else if let Some(playlist) = filter.playlist_id.as_deref().and_then(|id| self.playlist(id)) {
            let header = self.playlist_header(playlist);
            (self.playlist_videos(&playlist.id).iter().map(|video| video.video_id.clone()).collect(), Self::playlist_kind(playlist),
                header["shuffles"] == json!(true), header["repeatMode"].as_str().unwrap_or("off").to_string())
        } else {
            return Err("notFound");
        };
        let (id, name) = self.create_playlist(name, kind, None, None)?;
        self.add_items(&id, &ids);
        self.set_playlist_settings(&id, &json!({ "shuffles": shuffles, "repeatMode": repeat_mode }));
        self.set_filter(&json!({ "playlistID": id }));
        Ok((id, name))
    }

    /// The whole list, as a screen with one column that never pressed Show More sees it.
    pub fn list(&self, search: &str, search_all: bool) -> Value { self.list_showing(search, search_all, &Showing::default()) }

    /// What the list shows: its sections of videos, the playlist's header when it
    /// shows one, and the total. A grouped list's section has `count`, all the group
    /// holds, and in `videos` only as many as Videos per Group shows (none when
    /// `folded`).
    pub fn list_showing(&self, search: &str, search_all: bool, showing: &Showing) -> Value {
        let filter = self.filter();
        let channels = self.channel_map();
        let words = rules::search::words(search);
        let matches = |video: &&Video| -> bool {
            if words.is_empty() { return true; }
            let channel = video.channel_id.as_deref().and_then(|id| channels.get(id));
            let by = channel.map(|channel| channel.title.as_str()).unwrap_or_else(|| video.author_name.as_deref().unwrap_or(""));
            rules::search::finds(&words, &video.title, by)
        };
        let oldest = filter.sort == "oldest";
        let by_date = |a: &&Video, b: &&Video| {
            let order = a.published_at.unwrap_or(0).cmp(&b.published_at.unwrap_or(0));
            if oldest { order } else { order.reverse() }
        };
        let single = |videos: Vec<&Video>, extra: Value| -> Value {
            let sections = if videos.is_empty() { json!([]) } else {
                json!([{ "key": "all", "title": "", "videos": videos.iter().map(|video| Self::dto(video, &channels)).collect::<Vec<_>>() }])
            };
            let mut answer = json!({ "filter": filter, "total": videos.len(), "sections": sections });
            for (key, value) in extra.as_object().unwrap() { answer[key.as_str()] = value.clone(); }
            answer
        };

        // A mix reads like a playlist: its videos as one list, a search within it.
        if let Some(mix) = filter.mix.as_ref().filter(|_| !(!words.is_empty() && search_all)) {
            let videos: Vec<&Video> = self.mix_videos(mix).into_iter().filter(matches).collect();
            let songs = self.mix_songs(mix);
            let mut answer = single(Vec::new(), json!({ "mix": self.mix_header(mix) }));
            answer["total"] = json!(videos.len());
            if !videos.is_empty() {
                answer["sections"] = json!([{ "key": "all", "title": "", "videos": videos.iter().map(|video| Self::mix_dto(video, &channels, &songs)).collect::<Vec<_>>() }]);
            }
            return answer;
        }
        if let Some(playlist) = filter.playlist_id.as_deref().filter(|_| !(!words.is_empty() && search_all)).and_then(|id| self.playlist(id)) {
            let videos: Vec<&Video> = self.playlist_videos(&playlist.id).into_iter().filter(matches).collect();
            return single(videos, json!({ "playlist": self.playlist_header(playlist) }));
        }
        // Search looks through every video of the person's channels, whatever the filter.
        if !words.is_empty() {
            let mut found: Vec<&Video> = self.visible_videos().into_iter().filter(matches).collect();
            found.sort_by(by_date);
            found.truncate(300);
            return single(found, json!({ "searching": true }));
        }

        let mut videos: Vec<&Video> = match filter.show.as_str() {
            // Watch Later is a playlist in all but name: in the order things were saved.
            "watchLater" => {
                let mut saved: Vec<&Video> = self.videos_of(self.profile_id()).filter(|video| video.watch_later_at.is_some()).collect();
                saved.sort_by_key(|video| video.watch_later_at);
                saved
            }
            // Played is played, channel or not.
            "history" => {
                let mut played: Vec<&Video> = self.videos_of(self.profile_id()).filter(|video| video.last_played_at.is_some()).collect();
                played.sort_by_key(|video| std::cmp::Reverse(video.last_played_at));
                played
            }
            show => {
                let mut listed: Vec<&Video> = self.visible_videos().into_iter().filter(|video| show == "all" || !video.is_watched).collect();
                listed.sort_by(by_date);
                listed
            }
        };
        let in_scope = |video: &&Video| -> bool {
            let Some(scope) = &filter.scope else { return true };
            let Some(channel) = video.channel_id.as_deref().and_then(|id| channels.get(id)) else { return false };
            if scope.kind == "channel" { channel.channel_id == scope.value } else { channel.folder.as_deref() == Some(scope.value.as_str()) }
        };
        videos.retain(&in_scope);
        let scope_title = filter.scope.as_ref().map(|scope| {
            if scope.kind == "channel" { channels.get(scope.value.as_str()).map(|channel| channel.title.clone()).unwrap_or_default() } else { scope.value.clone() }
        });
        // A folder or a channel shows every list of its own, each with how many it
        // holds, so an empty Unwatched says at once that All Videos has some.
        let scope_counts = filter.scope.as_ref().map(|_| {
            let listed: Vec<&Video> = self.visible_videos().into_iter().filter(&in_scope).collect();
            let mine = || self.videos_of(self.profile_id()).filter(|video| in_scope(video));
            json!({
                "unwatched": listed.iter().filter(|video| !video.is_watched).count(), "all": listed.len(),
                "watchLater": mine().filter(|video| video.watch_later_at.is_some()).count(),
                "history": mine().filter(|video| video.last_played_at.is_some()).count()
            })
        });
        // History and Watch Later are one ordered list: grouping would break the order.
        let grouping = if ["history", "watchLater"].contains(&filter.show.as_str()) { "none" } else { filter.grouping.as_str() };
        if grouping == "none" { return single(videos, json!({ "scopeTitle": scope_title, "scopeCounts": scope_counts })); }

        // No limit and no fold where the list is one group already: narrowed to one
        // channel, or grouped by folder and narrowed to that folder.
        let one_group = filter.scope.as_ref().is_some_and(|scope| scope.kind == "channel" || grouping == "folder");
        let limit = groups::limit(&filter.per_group).filter(|_| !one_group);
        let icons = self.folder_icons();
        struct Group<'g> { key: String, title: String, channel: Option<&'g Channel>, videos: Vec<&'g Video> }
        let mut groups: Vec<Group> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        let total = videos.len();
        for video in videos {
            let Some(channel) = video.channel_id.as_deref().and_then(|id| channels.get(id)) else { continue };
            let folder = channel.folder.clone().unwrap_or_default();
            let key = if grouping == "channel" { channel.channel_id.clone() } else { folder.clone() };
            let place = *places.entry(key.clone()).or_insert_with(|| {
                groups.push(Group { key, title: if grouping == "channel" { channel.title.clone() } else { folder.clone() }, channel: Some(channel), videos: Vec::new() });
                groups.len() - 1
            });
            groups[place].videos.push(video);
        }
        // Channels without a folder come last.
        groups.sort_by(|a, b| a.title.is_empty().cmp(&b.title.is_empty()).then_with(|| natural_order(&a.title, &b.title)));
        let sections: Vec<Value> = groups.into_iter().map(|group| {
            let channel = group.channel.filter(|_| grouping == "channel");
            let folded = !one_group && filter.folds.is_folded(&group.key);
            let shown = if folded { 0 } else { groups::shown(group.videos.len(), limit, showing.more.get(&group.key).copied().unwrap_or(0), showing.columns) };
            json!({ "key": group.key, "title": group.title, "channelID": channel.map(|channel| &channel.channel_id),
                "avatarURL": channel.and_then(|channel| channel.avatar_url.as_ref()),
                "folder": if grouping == "folder" { json!(group.title) } else { Value::Null },
                "icon": if grouping == "folder" { json!(icons.get(&group.title)) } else { Value::Null },
                "count": group.videos.len(), "folded": folded,
                "videos": group.videos[..shown].iter().map(|video| Self::dto(video, &channels)).collect::<Vec<_>>() })
        }).collect();
        json!({ "filter": filter, "sections": sections, "total": total, "scopeTitle": scope_title, "scopeCounts": scope_counts,
            "grouped": true, "oneGroup": one_group, "limit": limit })
    }

    // ---- Changing videos

    pub fn set_watched(&mut self, video_ids: &[String], is_watched: bool) {
        let wanted: HashSet<&str> = video_ids.iter().map(String::as_str).collect();
        let profile = self.device.current_profile_id.clone();
        for video in self.data.videos.iter_mut().filter(|video| video.profile_id == profile && wanted.contains(video.video_id.as_str())) {
            if video.is_watched == is_watched { continue; }
            video.is_watched = is_watched;
            // Unwatched means from the start again.
            if !is_watched { video.position = 0.0; }
        }
        self.changed("videos");
    }

    /// Everything unwatched in a channel, a folder, or the whole list; how many that was.
    pub fn mark_all_watched(&mut self, scope: Option<&Scope>) -> usize {
        let channels = self.channel_map();
        let ids: Vec<String> = self.visible_videos().into_iter().filter(|video| {
            if video.is_watched { return false; }
            let Some(scope) = scope else { return true };
            if scope.kind == "channel" { return video.channel_id.as_deref() == Some(scope.value.as_str()); }
            video.channel_id.as_deref().and_then(|id| channels.get(id)).is_some_and(|channel| channel.folder.as_deref().unwrap_or("") == scope.value)
        }).map(|video| video.video_id.clone()).collect();
        self.set_watched(&ids, true);
        ids.len()
    }

    pub fn set_watch_later(&mut self, video_id: &str, is_on: bool) {
        let now = self.now;
        let Some(video) = self.video_mut(video_id) else { return };
        video.watch_later_at = if is_on { video.watch_later_at.or(Some(now)) } else { None };
        self.changed("videos");
    }

    /// Called by the player. Finishing marks the video watched and takes it out of
    /// Watch Later, unless the profile turned that off.
    pub fn save_progress(&mut self, video_id: &str, position: f64, duration: f64, ended: bool) {
        let marks = flag(&self.current_settings(), "markWatchedWhenEnded");
        let now = self.now;
        let Some(video) = self.video_mut(video_id) else { return };
        if duration > 0.0 && video.duration.is_none_or(|known| known == 0.0) { video.duration = Some(duration.round()); }
        video.last_played_at = Some(now);
        let length = if duration > 0.0 { duration } else { video.duration.unwrap_or(0.0) };
        let finished = ended || rules::merge::is_finished(position, length);
        video.position = if finished || !position.is_finite() { 0.0 } else { position.floor().max(0.0) };
        if finished && marks {
            video.is_watched = true;
            video.watch_later_at = None;
        }
        self.changed("progress");
    }

    /// Marks a video as opened, so History has it from the first second.
    pub fn note_played(&mut self, video_id: &str) {
        let now = self.now;
        let Some(video) = self.video_mut(video_id) else { return };
        video.last_played_at = Some(now);
        self.changed("progress");
    }

    pub fn remove_from_history(&mut self, video_id: &str) {
        let Some(video) = self.video_mut(video_id) else { return };
        video.last_played_at = None;
        self.changed("videos");
    }

    pub fn clear_history(&mut self) {
        let profile = self.device.current_profile_id.clone();
        for video in self.data.videos.iter_mut().filter(|video| video.profile_id == profile) { video.last_played_at = None; }
        self.changed("videos");
    }

    pub fn set_details(&mut self, video_id: &str, details: Option<&str>, is_members_only: bool) {
        let Some(video) = self.video_mut(video_id) else { return };
        if let Some(details) = details.filter(|details| !details.is_empty()) {
            if video.details.is_empty() { video.details = details.to_string(); }
        }
        if is_members_only { video.is_members_only = Some(true); }
        self.changed("videos");
    }

    /// What a lyrics library may be asked about a video playing from a playlist.
    /// `None` unless this profile turned Lyrics from LRCLIB on and the video is in
    /// that playlist, a Music one: nothing else is ever sent to a third party.
    pub fn lyrics_request(&self, video_id: &str, playlist_id: Option<&str>) -> Option<Value> {
        if !flag(&self.current_settings(), "lyricsLookup") { return None; }
        let playlist = self.playlist(playlist_id?)?;
        if Self::playlist_kind(playlist) != PlaylistKind::Music { return None; }
        let video = self.playlist_videos(&playlist.id).into_iter().find(|video| video.video_id == video_id)?;
        let channel = video.channel_id.as_deref().and_then(|id| self.channels_of(self.profile_id()).find(|channel| channel.channel_id == id));
        Some(json!({ "videoID": video_id, "title": video.title,
            "channel": channel.map(|channel| channel.title.clone()).or_else(|| video.author_name.clone().filter(|name| !name.is_empty())),
            "duration": video.duration.unwrap_or(0.0) }))
    }

    // ---- Channels and folders

    /// Folder names are never empty and unique ignoring case and accents: typing an
    /// existing folder's name in another case means that folder.
    fn folder_name(&self, name: Option<&str>) -> Option<String> {
        let trimmed = name?.trim();
        if trimmed.is_empty() { return None; }
        Some(names::existing(trimmed, &self.folders()).unwrap_or(trimmed).to_string())
    }

    /// Follows a channel in the open profile. (whether it was new, its title here)
    pub fn add_channel(&mut self, info: &ChannelInfo, folder: Option<&str>) -> (bool, String) {
        if let Some(existing) = self.channels_of(self.profile_id()).find(|channel| channel.channel_id == info.channel_id) {
            return (false, existing.title.clone());
        }
        let profile = self.device.current_profile_id.clone();
        let title = if info.title.is_empty() { info.channel_id.clone() } else { info.title.clone() };
        let channel = Channel { profile_id: profile.clone(), channel_id: info.channel_id.clone(), title: title.clone(), avatar_url: info.avatar_url.clone(),
            folder: self.folder_name(folder), added_at: Some(self.now), last_refreshed_at: None, no_members_at: None };
        self.data.channels.push(channel);
        // A playlist's videos from this channel were kept without one; they're its now.
        for video in self.data.videos.iter_mut().filter(|video| video.profile_id == profile) {
            if video.channel_id.is_none() && video.author_channel_id.as_deref() == Some(info.channel_id.as_str()) { video.channel_id = Some(info.channel_id.clone()); }
        }
        self.changed("channels");
        (true, title)
    }

    /// Unfollowing removes the channel's videos, except the ones a playlist holds or
    /// that are saved for later or kept on the server: those stay, without a channel.
    pub fn unsubscribe(&mut self, channel_id: &str) {
        let profile = self.device.current_profile_id.clone();
        let Some(title) = self.channels_of(&profile).find(|channel| channel.channel_id == channel_id).map(|channel| channel.title.clone()) else { return };
        let playlists: HashSet<&str> = self.data.playlists.iter().filter(|playlist| playlist.profile_id == profile).map(|playlist| playlist.id.as_str()).collect();
        let kept: HashSet<String> = self.data.items.iter().filter(|item| playlists.contains(item.playlist_id.as_str())).map(|item| item.video_id.clone()).collect();
        self.data.channels.retain(|channel| !(channel.profile_id == profile && channel.channel_id == channel_id));
        let on_server = self.kept.clone();
        self.data.videos.retain_mut(|video| {
            if video.profile_id != profile || video.channel_id.as_deref() != Some(channel_id) { return true; }
            if !kept.contains(&video.video_id) && !on_server.contains(&video.video_id) && video.watch_later_at.is_none() { return false; }
            video.channel_id = None;
            video.author_name = Some(title.clone());
            video.author_channel_id = Some(channel_id.to_string());
            true
        });
        self.changed("channels");
    }

    pub fn set_folder(&mut self, channel_id: &str, folder: Option<&str>) {
        let folder = self.folder_name(folder);
        let profile = self.device.current_profile_id.clone();
        let Some(channel) = self.data.channels.iter_mut().find(|channel| channel.profile_id == profile && channel.channel_id == channel_id) else { return };
        channel.folder = folder;
        self.changed("channels");
    }

    /// Renaming onto another folder's name merges the two.
    pub fn rename_folder(&mut self, from: &str, to: &str) -> Result<(), Refusal> {
        let name = to.trim();
        if name.is_empty() { return Err("empty"); }
        let others: Vec<String> = self.folders().into_iter().filter(|folder| folder != from).collect();
        let target = names::existing(name, &others).unwrap_or(name).to_string();
        // The icon goes with the name; a folder merged into keeps its own.
        let (before, mut icons) = (self.folder_icons(), self.folder_icons());
        folder_icons::moved(&mut icons, from, &target, others.contains(&target));
        if icons != before { self.write_folder_icons(icons); }
        let profile = self.device.current_profile_id.clone();
        for channel in self.data.channels.iter_mut().filter(|channel| channel.profile_id == profile) {
            if channel.folder.as_deref() == Some(from) { channel.folder = Some(target.clone()); }
        }
        // The list may be showing that folder.
        if let Some(scope) = self.device.filters.get_mut(&profile).and_then(|filter| filter.get_mut("scope")) {
            if scope.get("type").and_then(Value::as_str) == Some("folder") && scope.get("value").and_then(Value::as_str) == Some(from) { scope["value"] = json!(target); }
        }
        self.changed("channels");
        Ok(())
    }

    /// A folder is only a name on its channels: removing it leaves them without one.
    pub fn remove_folder(&mut self, name: &str) {
        let mut icons = self.folder_icons();
        if icons.remove(name).is_some() { self.write_folder_icons(icons); }
        let profile = self.device.current_profile_id.clone();
        for channel in self.data.channels.iter_mut().filter(|channel| channel.profile_id == profile) {
            if channel.folder.as_deref() == Some(name) { channel.folder = None; }
        }
        self.changed("channels");
    }

    /// Folds one channel's fetched videos into `profile_id`'s library; returns how
    /// many are new and unwatched. The channel may have been unfollowed while the
    /// request was out: then nothing happens.
    pub fn store_feed(&mut self, profile_id: &str, channel_id: &str, fetched: &ChannelVideos, members: &Members) -> usize {
        let now = self.now;
        let Some(place) = self.data.channels.iter().position(|channel| channel.profile_id == profile_id && channel.channel_id == channel_id) else { return 0 };
        let (added_at, is_first) = (self.data.channels[place].added_at, self.data.channels[place].last_refreshed_at.is_none());
        let existing: HashSet<String> = self.videos_of(profile_id).map(|video| video.video_id.clone()).collect();
        // New videos from before the channel was followed arrive watched, and so do
        // those older than the profile keeps: one the cleanup removed never returns as new.
        let cutoff = keep::watched_cutoff(rules::merge::backlog_cutoff(added_at, is_first, now), self.keep_period(profile_id).cutoff(now));
        let plan = rules::merge::plan(&fetched.feed.videos, &existing, cutoff);
        let member_set: Option<HashSet<&str>> = match members { Members::List(ids) => Some(ids.iter().map(String::as_str).collect()), _ => None };
        // What is known about a video: its own answer first, then the list's.
        let members_only = |item: &crate::core::FetchedVideo| item.is_members_only.or(member_set.as_ref().map(|set| set.contains(item.video_id.as_str())));
        let mut added = 0;

        for (item, is_watched) in &plan.inserts {
            self.data.videos.push(Video {
                profile_id: profile_id.to_string(), video_id: item.video_id.clone(), channel_id: Some(channel_id.to_string()),
                author_name: None, author_channel_id: None, title: item.title.clone(), details: item.details.clone(),
                published_at: Some(item.published_at), first_seen_at: Some(now), duration: item.duration.filter(|seconds| *seconds != 0.0),
                view_count: item.view_count, is_short: item.is_short, is_approximate: item.is_approximate, is_members_only: members_only(item),
                is_watched: *is_watched, position: 0.0, last_played_at: None, watch_later_at: None,
            });
            if !is_watched { added += 1; }
        }
        for item in &plan.updates {
            let known = members_only(item);
            let Some(video) = self.data.videos.iter_mut().find(|video| video.profile_id == profile_id && video.video_id == item.video_id) else { continue };
            // A playlist's video whose channel is now followed.
            if video.channel_id.is_none() { video.channel_id = Some(channel_id.to_string()); }
            if video.channel_id.as_deref() != Some(channel_id) { continue; }
            // Unknown never overwrites; early access ends, so a known false clears it.
            if known.is_some() { video.is_members_only = known; }
            if let Some(duration) = item.duration.filter(|seconds| *seconds != 0.0) {
                if video.duration.is_none_or(|known| known == 0.0) { video.duration = Some(duration); }
            }
            if item.view_count.is_some() { video.view_count = item.view_count; }
            // Page videos have estimated dates and no description: they never
            // overwrite what the feed stored.
            if item.is_approximate && !video.is_approximate { continue; }
            if !item.title.is_empty() { video.title = item.title.clone(); }
            if !item.is_approximate {
                video.published_at = Some(item.published_at);
                video.is_approximate = false;
                video.is_short = item.is_short;
                if !item.details.is_empty() { video.details = item.details.clone(); }
            }
        }
        let channel = &mut self.data.channels[place];
        match members {
            Members::NoList => channel.no_members_at = Some(now),
            Members::List(_) => channel.no_members_at = None,
            Members::NotAsked => {}
        }
        // The long-form feed's own title is just "Videos".
        if let Some(title) = fetched.feed.title.as_deref().filter(|title| !title.is_empty() && *title != "Videos") {
            if channel.title != title { channel.title = title.to_string(); }
        }
        channel.last_refreshed_at = Some(now);
        self.changed("refresh");
        added
    }

    // ---- Playlists

    pub fn playlists_of(&self) -> Vec<&Playlist> {
        let mut playlists: Vec<&Playlist> = self.data.playlists.iter().filter(|playlist| playlist.profile_id == self.profile_id()).collect();
        playlists.sort_by(|a, b| natural_order(&a.name, &b.name));
        sort_by_index(&mut playlists, |playlist| playlist.sort_index);
        playlists
    }

    /// The open profile's playlists in the order of `ids`; any left out follow, as they were.
    pub fn set_playlist_order(&mut self, ids: &[String]) {
        let current: Vec<String> = self.playlists_of().iter().map(|playlist| playlist.id.clone()).collect();
        for (id, index) in numbered(&current, ids) {
            if let Some(playlist) = self.playlist_mut(&id) { playlist.sort_index = Some(index); }
        }
        self.changed("playlists");
    }

    pub fn playlist(&self, id: &str) -> Option<&Playlist> {
        self.data.playlists.iter().find(|playlist| playlist.id == id && playlist.profile_id == self.profile_id())
    }

    fn playlist_mut(&mut self, id: &str) -> Option<&mut Playlist> {
        let profile = self.device.current_profile_id.clone();
        self.data.playlists.iter_mut().find(|playlist| playlist.id == id && playlist.profile_id == profile)
    }

    pub fn playlist_kind(playlist: &Playlist) -> PlaylistKind {
        PlaylistKind::from_text(playlist.settings.get("kind").and_then(Value::as_str).unwrap_or(""))
    }

    fn items_of(&self, playlist_id: &str) -> Vec<&Item> {
        let mut items: Vec<&Item> = self.data.items.iter().filter(|item| item.playlist_id == playlist_id).collect();
        items.sort_by(|a, b| a.sort_key.total_cmp(&b.sort_key));
        items
    }

    /// In the playlist's order. An item whose video isn't in the library isn't shown.
    pub fn playlist_videos(&self, playlist_id: &str) -> Vec<&Video> {
        let index = self.video_index();
        self.items_of(playlist_id).into_iter().filter_map(|item| index.get(item.video_id.as_str()).copied()).collect()
    }

    fn playlist_header(&self, playlist: &Playlist) -> Value {
        let videos = self.playlist_videos(&playlist.id);
        // The length only when every video has one.
        let duration = (!videos.is_empty() && videos.iter().all(|video| video.duration.is_some_and(|seconds| seconds != 0.0)))
            .then(|| videos.iter().filter_map(|video| video.duration).sum::<f64>());
        json!({
            "id": playlist.id, "name": playlist.name, "kind": Self::playlist_kind(playlist).as_str(), "count": videos.len(), "duration": duration,
            "shuffles": flag(&playlist.settings, "shuffles"),
            "repeatMode": playlist.settings.get("repeatMode").and_then(Value::as_str).filter(|mode| !mode.is_empty()).unwrap_or("off"),
            "isFollowed": playlist.source_list_id.is_some()
        })
    }

    /// Every playlist, with whether `video_id` is in it: the Add to Playlist picker.
    pub fn playlist_picker(&self, video_id: &str) -> Value {
        self.playlists_of().iter().map(|playlist| json!({ "id": playlist.id, "name": playlist.name, "kind": Self::playlist_kind(playlist).as_str(),
            "contains": self.data.items.iter().any(|item| item.playlist_id == playlist.id && item.video_id == video_id) })).collect()
    }

    fn check_playlist_name(&self, name: &str, except: Option<&str>) -> Result<String, Refusal> {
        let trimmed = name.trim();
        if trimmed.is_empty() { return Err("empty"); }
        let others: Vec<String> = self.playlists_of().iter().filter(|playlist| Some(playlist.id.as_str()) != except).map(|playlist| playlist.name.clone()).collect();
        if names::existing(trimmed, &others).is_some() { return Err("taken"); }
        Ok(trimmed.to_string())
    }

    fn playlist_names(&self) -> Vec<String> { self.playlists_of().iter().map(|playlist| playlist.name.clone()).collect() }

    /// (the new playlist's ID, its name)
    pub fn create_playlist(&mut self, name: &str, kind: PlaylistKind, video_id: Option<&str>, source_list_id: Option<&str>) -> Result<(String, String), Refusal> {
        self.create_playlist_with_id(name, kind, video_id, source_list_id, None)
    }

    /// With `id`, the new playlist has that ID (see `chosen_id`); without, a new one.
    pub fn create_playlist_with_id(&mut self, name: &str, kind: PlaylistKind, video_id: Option<&str>, source_list_id: Option<&str>, id: Option<&str>) -> Result<(String, String), Refusal> {
        let id = self.chosen_id(id)?;
        let name = self.check_playlist_name(name, None)?;
        let mut settings = Settings::new();
        settings.insert("kind".into(), json!(kind.as_str()));
        let sort_index = next_index(self.playlists_of().iter().map(|playlist| playlist.sort_index));
        self.data.playlists.push(Playlist { id: id.clone(), profile_id: self.device.current_profile_id.clone(), name: name.clone(),
            source_list_id: source_list_id.filter(|list| !list.is_empty()).map(str::to_string), settings, created_at: self.now, last_read_at: None, sort_index });
        if let Some(video_id) = video_id { self.add_items(&id, &[video_id.to_string()]); }
        self.changed("playlists");
        Ok((id, name))
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str) -> Result<(), Refusal> {
        let name = self.check_playlist_name(name, Some(id))?;
        if let Some(playlist) = self.playlist_mut(id) { playlist.name = name; }
        self.changed("playlists");
        Ok(())
    }

    pub fn set_playlist_settings(&mut self, id: &str, patch: &Value) {
        let Some(playlist) = self.playlist_mut(id) else { return };
        // Only what a person sets, and only values that mean something.
        if let Some(kind) = patch.get("kind").and_then(Value::as_str) { playlist.settings.insert("kind".into(), json!(PlaylistKind::from_text(kind).as_str())); }
        if let Some(shuffles) = patch.get("shuffles").and_then(Value::as_bool) { playlist.settings.insert("shuffles".into(), json!(shuffles)); }
        if let Some(mode) = patch.get("repeatMode").and_then(Value::as_str).filter(|mode| ["off", "all", "one"].contains(mode)) { playlist.settings.insert("repeatMode".into(), json!(mode)); }
        self.changed("playlists");
    }

    /// Deleting keeps the videos in the library, except a followed playlist's that
    /// nothing else shows: no channel, in no other playlist, never played.
    pub fn delete_playlist(&mut self, id: &str) {
        if self.playlist(id).is_none() { return; }
        let profile = self.device.current_profile_id.clone();
        let ids: HashSet<String> = self.data.items.iter().filter(|item| item.playlist_id == id).map(|item| item.video_id.clone()).collect();
        self.data.playlists.retain(|playlist| playlist.id != id);
        self.data.items.retain(|item| item.playlist_id != id);
        let mine: HashSet<&str> = self.data.playlists.iter().filter(|playlist| playlist.profile_id == profile).map(|playlist| playlist.id.as_str()).collect();
        let elsewhere: HashSet<String> = self.data.items.iter().filter(|item| mine.contains(item.playlist_id.as_str())).map(|item| item.video_id.clone()).collect();
        let on_server = self.kept.clone();
        self.data.videos.retain(|video| !(video.profile_id == profile && ids.contains(&video.video_id) && video.channel_id.is_none() && !on_server.contains(&video.video_id)
            && !elsewhere.contains(&video.video_id) && video.last_played_at.is_none() && video.watch_later_at.is_none()));
        if self.device.filters.get(&profile).and_then(|filter| filter.get("playlistID")).and_then(Value::as_str) == Some(id) {
            self.device.filters.get_mut(&profile).unwrap()["playlistID"] = Value::Null;
        }
        self.changed("playlists");
    }

    pub fn add_items(&mut self, playlist_id: &str, video_ids: &[String]) {
        if self.playlist(playlist_id).is_none() { return; }
        let items = self.items_of(playlist_id);
        let mut has: HashSet<String> = items.iter().map(|item| item.video_id.clone()).collect();
        let mut last = items.last().map(|item| item.sort_key);
        for video_id in video_ids {
            if !has.insert(video_id.clone()) { continue; }
            let key = rules::playlists::key_after(last);
            last = Some(key);
            self.data.items.push(Item { playlist_id: playlist_id.to_string(), video_id: video_id.clone(), sort_key: key, added_at: self.now });
        }
        self.changed("playlists");
    }

    pub fn remove_item(&mut self, playlist_id: &str, video_id: &str) {
        if self.playlist(playlist_id).is_none() { return; }
        self.data.items.retain(|item| !(item.playlist_id == playlist_id && item.video_id == video_id));
        self.changed("playlists");
    }

    /// Adds the video when it isn't in the playlist and does nothing when it is: an
    /// app that says "Add to Playlist" can't know what a toggle would do. Whether the
    /// video is in the playlist now (false: no such playlist in the open profile).
    pub fn add_item(&mut self, playlist_id: &str, video_id: &str) -> bool {
        if self.playlist(playlist_id).is_none() { return false; }
        if !self.data.items.iter().any(|item| item.playlist_id == playlist_id && item.video_id == video_id) { self.add_items(playlist_id, &[video_id.to_string()]); }
        true
    }

    /// Adds the video when it isn't in the playlist, removes it when it is; whether it is in now.
    pub fn toggle_item(&mut self, playlist_id: &str, video_id: &str) -> bool {
        let contains = self.data.items.iter().any(|item| item.playlist_id == playlist_id && item.video_id == video_id);
        if contains { self.remove_item(playlist_id, video_id); } else { self.add_items(playlist_id, &[video_id.to_string()]); }
        !contains
    }

    /// where: up, down, top or bottom. One row is written per move; only when a gap
    /// between two keys is used up is the playlist renumbered.
    pub fn move_item(&mut self, playlist_id: &str, video_id: &str, to_where: &str) {
        if self.playlist(playlist_id).is_none() { return; }
        let index = self.video_index();
        // Only what the screen shows takes part: an item without its video has no row.
        let mut shown: Vec<(String, f64)> = self.items_of(playlist_id).into_iter().filter(|item| index.contains_key(item.video_id.as_str()))
            .map(|item| (item.video_id.clone(), item.sort_key)).collect();
        drop(index);
        let Some(from) = shown.iter().position(|(id, _)| id == video_id) else { return };
        let to = match to_where {
            "up" => from.checked_sub(1), "down" => Some(from + 1), "top" => Some(0), "bottom" => shown.len().checked_sub(1), _ => None,
        };
        let Some(to) = to.filter(|to| *to < shown.len() && *to != from) else { return };
        let moved = shown.remove(from);
        shown.insert(to, moved);
        let above = (to > 0).then(|| shown[to - 1].1);
        let below = shown.get(to + 1).map(|(_, key)| *key);
        let mut keys: HashMap<String, f64> = HashMap::new();
        match rules::playlists::key_between(above, below) {
            Some(key) => { keys.insert(video_id.to_string(), key); }
            None => for (place, (id, _)) in shown.iter().enumerate() { keys.insert(id.clone(), (place as f64 + 1.0) * rules::playlists::STEP); },
        }
        for item in self.data.items.iter_mut().filter(|item| item.playlist_id == playlist_id) {
            if let Some(key) = keys.get(&item.video_id) { item.sort_key = *key; }
        }
        self.changed("playlists");
    }

    /// A playlist's video that the library doesn't have becomes one without a
    /// channel (its uploader in `author_name`), unless its channel is followed. One
    /// already in the profile is reused, never copied.
    pub fn ensure_video(&mut self, item: &Incoming) {
        let now = self.now;
        if let Some(existing) = self.video_mut(&item.video_id) {
            if let Some(duration) = item.duration.filter(|seconds| *seconds != 0.0) {
                if existing.duration.is_none_or(|known| known == 0.0) { existing.duration = Some(duration); }
            }
            return;
        }
        let followed = item.author_channel_id.as_deref().is_some_and(|id| self.channels_of(self.profile_id()).any(|channel| channel.channel_id == id));
        self.data.videos.push(Video {
            profile_id: self.device.current_profile_id.clone(), video_id: item.video_id.clone(),
            channel_id: if followed { item.author_channel_id.clone() } else { None },
            author_name: Some(item.author_name.clone().unwrap_or_default()), author_channel_id: item.author_channel_id.clone(),
            title: item.title.clone(), details: String::new(),
            published_at: item.approximate_age.filter(|age| *age != 0).map(|age| now - age * 1000), first_seen_at: Some(now),
            duration: item.duration.filter(|seconds| *seconds != 0.0), view_count: None, is_short: false, is_approximate: true, is_members_only: None,
            // Channel videos met this way are old uploads: they don't belong in Unwatched.
            is_watched: followed, position: 0.0, last_played_at: None, watch_later_at: None,
        });
    }

    /// Adds what a read of the followed YouTube list brought: add-only. Returns how many were new.
    pub fn apply_playlist_read(&mut self, playlist_id: &str, fetched: &FetchedPlaylist) -> usize {
        let Some(playlist) = self.playlist(playlist_id) else { return 0 };
        let seen_before: Vec<String> = playlist.settings.get("seenVideoIDs").and_then(Value::as_array)
            .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        let total_before = playlist.settings.get("fullReadTotal").and_then(Value::as_u64);
        let seen: HashSet<String> = seen_before.iter().cloned().collect();
        let in_playlist: HashSet<String> = self.items_of(playlist_id).iter().map(|item| item.video_id.clone()).collect();
        let order: Vec<String> = fetched.videos.iter().map(|video| video.video_id.clone()).collect();
        let additions: HashSet<String> = rules::playlists::additions(&order, &seen, &in_playlist).into_iter().collect();
        for video in &fetched.videos {
            if additions.contains(&video.video_id) || in_playlist.contains(&video.video_id) { self.ensure_video(&Incoming::from(video)); }
        }
        let new: Vec<String> = order.iter().filter(|id| additions.contains(*id)).cloned().collect();
        self.add_items(playlist_id, &new);
        let mut all_seen = seen_before;
        let mut known = seen;
        for id in order { if known.insert(id.clone()) { all_seen.push(id); } }
        let now = self.now;
        let playlist = self.playlist_mut(playlist_id).unwrap();
        playlist.settings.insert("seenVideoIDs".into(), json!(all_seen));
        playlist.settings.insert("fullReadTotal".into(), json!(if fetched.is_complete { fetched.total_videos } else { total_before }));
        playlist.last_read_at = Some(now);
        self.changed("playlists");
        additions.len()
    }

    /// The link that carries a whole playlist to another RSSTube, iPhone and iPad
    /// included: {link, count, total}.
    pub fn share_link(&self, id: &str) -> Value {
        let Some(playlist) = self.playlist(id) else { return Value::Null };
        let videos = self.playlist_videos(id);
        let channels = self.channel_map();
        let written = shared::write(&SharedPlaylist {
            title: playlist.name.clone(), is_music: Self::playlist_kind(playlist) == PlaylistKind::Music, list_id: playlist.source_list_id.clone(),
            videos: videos.iter().map(|video| {
                let channel = video.channel_id.as_deref().and_then(|id| channels.get(id));
                SharedVideo { video_id: video.video_id.clone(), title: video.title.clone(),
                    author_name: channel.map(|channel| channel.title.clone()).or_else(|| video.author_name.clone().filter(|name| !name.is_empty())),
                    author_channel_id: channel.map(|channel| channel.channel_id.clone()).or_else(|| video.author_channel_id.clone()),
                    duration: video.duration.filter(|seconds| *seconds != 0.0) }
            }).collect(),
        });
        match written { Some((link, count)) => json!({ "link": link, "count": count, "total": videos.len() }), None => Value::Null }
    }

    /// "This Video to a Playlist": the video joins the library without its channel.
    pub fn add_video(&mut self, video: &Incoming, description: Option<&str>) -> String {
        self.ensure_video(video);
        if let (Some(description), Some(stored)) = (description.filter(|text| !text.is_empty()), self.video_mut(&video.video_id)) {
            if stored.details.is_empty() { stored.details = description.chars().take(20_000).collect(); }
        }
        self.changed("videos");
        video.video_id.clone()
    }

    /// A playlist of the person's own from a list of videos: {status, id, name, count}.
    pub fn add_playlist_copy(&mut self, title: &str, kind: PlaylistKind, videos: &[Incoming], source_list_id: Option<&str>) -> Value {
        let name = names::unique(if title.trim().is_empty() { "Playlist" } else { title.trim() }, &self.playlist_names());
        let Ok((id, name)) = self.create_playlist(&name, kind, None, source_list_id) else { return json!({ "error": "empty" }) };
        for video in videos { self.ensure_video(video); }
        let ids: Vec<String> = videos.iter().map(|video| video.video_id.clone()).collect();
        self.add_items(&id, &ids);
        if source_list_id.is_some() {
            if let Some(playlist) = self.playlist_mut(&id) { playlist.settings.insert("seenVideoIDs".into(), json!(ids)); }
        }
        json!({ "status": "added", "id": id, "name": name, "count": videos.len() })
    }

    /// A playlist shared from RSSTube: a copy, following its YouTube list when it did.
    pub fn add_shared(&mut self, link: &str) -> Value {
        let Some(playlist) = shared::read(link) else { return json!({ "error": "damagedShared" }) };
        if let Some(existing) = playlist.list_id.as_deref().and_then(|list| self.followed(list)) {
            return json!({ "status": "already", "id": existing.id, "name": existing.name });
        }
        let videos: Vec<Incoming> = playlist.videos.iter().map(Incoming::from).collect();
        let kind = if playlist.is_music { PlaylistKind::Music } else { PlaylistKind::Videos };
        self.add_playlist_copy(&playlist.title, kind, &videos, playlist.list_id.as_deref())
    }

    /// The open profile's playlist that follows this YouTube list, if one does.
    pub fn followed(&self, list_id: &str) -> Option<&Playlist> {
        self.playlists_of().into_iter().find(|playlist| playlist.source_list_id.as_deref() == Some(list_id))
    }

    // ---- The queue: what plays after the opened video

    /// Opening a video from a playlist plays the rest after it, and so does Watch
    /// Later. Anywhere else a video plays alone.
    /// What plays after `video_id`: the rest of `source`, a playlist ({playlistID}),
    /// Watch Later ({watchLater}) or the open mix ({mix: true}); the video alone
    /// when it is in none of them.
    pub fn queue(&self, video_id: &str, source: &Value) -> Value {
        let channels = self.channel_map();
        let mix = (source.get("mix").and_then(Value::as_bool) == Some(true)).then(|| self.filter().mix).flatten();
        let playlist = source.get("playlistID").and_then(Value::as_str).and_then(|id| self.playlist(id)).filter(|_| mix.is_none());
        let header = match &mix { Some(mix) => Some(self.mix_header(mix)), None => playlist.map(|playlist| self.playlist_header(playlist)) };
        let videos: Vec<&Video> = match (&mix, playlist) {
            (Some(mix), _) => self.mix_videos(mix),
            (None, Some(playlist)) => self.playlist_videos(&playlist.id),
            (None, None) if source.get("watchLater").and_then(Value::as_bool) == Some(true) => {
                let mut saved: Vec<&Video> = self.videos_of(self.profile_id()).filter(|video| video.watch_later_at.is_some()).collect();
                saved.sort_by_key(|video| video.watch_later_at);
                saved
            }
            (None, None) => Vec::new(),
        };
        let Some(opened) = videos.iter().position(|video| video.video_id == video_id) else {
            let alone: Vec<Value> = self.video(video_id).map(|video| Self::dto(video, &channels)).into_iter().collect();
            return json!({ "videos": alone, "index": 0, "repeatMode": "off", "kind": "videos", "playlistID": null });
        };
        let shuffles = header.as_ref().is_some_and(|header| header["shuffles"] == json!(true));
        let mut random = self.random;
        let ordered = rules::queue::order(&videos, Some(opened), shuffles, &mut random);
        let of_header = |key: &str, otherwise: Value| header.as_ref().and_then(|header| header.get(key)).cloned().unwrap_or(otherwise);
        // In a mix each video says whether it is a song, whatever the mix plays as.
        let songs = mix.as_ref().map(|mix| self.mix_songs(mix));
        json!({
            "videos": ordered.iter().map(|video| match &songs { Some(songs) => Self::mix_dto(video, &channels, songs), None => Self::dto(video, &channels) }).collect::<Vec<_>>(),
            "index": if shuffles { 0 } else { opened },
            "repeatMode": of_header("repeatMode", json!("off")),
            "kind": of_header("kind", json!("videos")),
            "playlistID": of_header("id", Value::Null),
            "title": of_header("name", Value::Null),
            "mix": mix
        })
    }

    // ---- Moving a library in and out

    pub fn export_opml(&self) -> String {
        let feeds: Vec<OPMLFeed> = self.channels_of(self.profile_id()).map(|channel| OPMLFeed { title: channel.title.clone(),
            feed_url: urls::feed(&channel.channel_id, false), category: channel.folder.clone().filter(|folder| !folder.is_empty()) }).collect();
        feed::write_opml(&feeds, "RSSTube subscriptions")
    }

    /// The whole library as one document, in the JavaScript app's file format.
    pub fn export_backup(&self) -> String {
        let mut document = serde_json::to_value(&*self.data).unwrap();
        document["device"] = serde_json::to_value(&*self.device).unwrap();
        document.to_string()
    }

    /// Replaces the whole library with a backup made by Export Library.
    pub fn import_backup(&mut self, json: &str) -> Result<(), Refusal> {
        let parsed: Value = serde_json::from_str(json).map_err(|_| "malformed")?;
        let is_list = |key: &str| parsed.get(key).is_some_and(Value::is_array);
        if parsed.get("version").and_then(Value::as_u64) != Some(VERSION as u64) || !["profiles", "channels", "videos", "playlists", "items"].iter().all(|key| is_list(key))
            || parsed["profiles"].as_array().is_none_or(Vec::is_empty) { return Err("malformed"); }
        let mut data: Data = serde_json::from_value(parsed.clone()).map_err(|_| "malformed")?;
        // A profile, channel or video without its ID can't be found again: refused whole.
        if data.profiles.iter().any(|profile| profile.id.is_empty()) || data.channels.iter().any(|channel| !is_channel_id(&channel.channel_id))
            || data.videos.iter().any(|video| !is_video_id(&video.video_id)) { return Err("malformed"); }
        // A picture that isn't one is let go, not the whole backup.
        for profile in &mut data.profiles { profile.photo = profile.photo.take().and_then(|photo| rules::photo::check(&photo).ok()); }
        // The main profile is the one that can never be deleted: there is always one.
        if !data.profiles.iter().any(|profile| profile.id == MAIN_PROFILE) { data.profiles[0].is_kid = false; }
        if let Some(device) = parsed.get("device").filter(|device| device.is_object()) {
            let mut merged = serde_json::to_value(&*self.device).unwrap();
            for (key, value) in device.as_object().unwrap() { merged[key.as_str()] = value.clone(); }
            if let Ok(device) = serde_json::from_value::<Device>(merged) { *self.device = device; }
        }
        if !data.profiles.iter().any(|profile| profile.id == self.device.current_profile_id) { self.device.current_profile_id = data.profiles[0].id.clone(); }
        *self.data = data;
        self.changed("profiles");
        Ok(())
    }
}

/// A scope from what the interface sends: {type, value}, or nothing.
pub fn scope_from(value: &Value) -> Option<Scope> { serde_json::from_value(value.clone()).ok() }

/// Used by `Map` lookups in `remote`.
pub fn text_of<'v>(map: &'v Map<String, Value>, key: &str) -> Option<&'v str> { map.get(key).and_then(Value::as_str) }
