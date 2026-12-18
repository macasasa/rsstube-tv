//! The calls the interface makes, by name, with their arguments as a JSON list:
//! the same names and the same answers the Electron app's interface was written
//! against (`host.library(...)` and the rule calls of `host.app(...)`).
//!
//! Arguments are a stranger's: each is read as the type it should be, and a call
//! with the wrong ones is refused whole rather than run with guesses.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Value, json};

use super::{App, Open};
use crate::accounts::Identity;
use crate::core::activity;
use crate::core::ids::{is_channel_id, is_video_id};
use crate::core::links::ChannelInput;
use crate::core::lyrics::{self, LyricLine, Timing};
use crate::core::rules::{self, Line, PlaylistKind, Track, kid, transcript};
use crate::library::session::{Incoming, Scope, Showing, scope_from};

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// No call of that name.
    Unknown,
    /// Arguments of the wrong kind.
    Arguments,
    /// The library couldn't be opened or the file is in trouble.
    Broken(String),
}

struct Arguments<'a>(&'a [Value]);

impl<'a> Arguments<'a> {
    fn value(&self, index: usize) -> &'a Value { self.0.get(index).unwrap_or(&Value::Null) }
    fn text(&self, index: usize) -> Result<&'a str, Refused> { self.value(index).as_str().ok_or(Refused::Arguments) }
    /// A text that may be left out or null.
    fn maybe_text(&self, index: usize) -> Result<Option<&'a str>, Refused> {
        match self.value(index) { Value::Null => Ok(None), Value::String(text) => Ok(Some(text)), _ => Err(Refused::Arguments) }
    }
    fn flag(&self, index: usize) -> Result<bool, Refused> { self.value(index).as_bool().ok_or(Refused::Arguments) }
    fn flag_or(&self, index: usize, otherwise: bool) -> Result<bool, Refused> {
        match self.value(index) { Value::Null => Ok(otherwise), Value::Bool(flag) => Ok(*flag), _ => Err(Refused::Arguments) }
    }
    fn number_or(&self, index: usize, otherwise: f64) -> Result<f64, Refused> {
        match self.value(index) { Value::Null => Ok(otherwise), other => other.as_f64().ok_or(Refused::Arguments) }
    }
    fn texts(&self, index: usize) -> Result<Vec<String>, Refused> {
        self.value(index).as_array().ok_or(Refused::Arguments)?.iter().map(|item| item.as_str().map(str::to_string).ok_or(Refused::Arguments)).collect()
    }
}

/// {} when it worked, {error: word} when the library said no.
fn outcome(result: Result<(), &'static str>) -> Value { match result { Ok(()) => json!({}), Err(word) => json!({ "error": word }) } }

fn broken(error: crate::database::Broken) -> Refused { Refused::Broken(error.0) }

/// What the server has and this user keeps, for marking the videos of an answer.
struct Marks { held: HashSet<String>, kept: Arc<HashSet<String>>, unfinished: HashMap<String, &'static str> }

/// Marks the videos of an answer: `onServer: true` for one held as a file, and for one
/// this user keeps `isKept: true`, with `download` while it isn't there yet.
fn mark(answer: &mut Value, marks: &Marks) {
    match answer {
        Value::Array(items) => items.iter_mut().for_each(|item| mark(item, marks)),
        Value::Object(fields) => {
            if let Some(id) = fields.get("videoID").and_then(Value::as_str).map(str::to_string) {
                if marks.held.contains(&id) { fields.insert("onServer".into(), json!(true)); }
                if marks.kept.contains(&id) {
                    fields.insert("isKept".into(), json!(true));
                    if let Some(state) = marks.unfinished.get(&id) { fields.insert("download".into(), json!(state)); }
                }
            }
            fields.values_mut().filter(|value| value.is_array() || value.is_object()).for_each(|value| mark(value, marks));
        }
        _ => {}
    }
}

pub fn library_call(app: &Arc<App>, who: &Identity, method: &str, arguments: &[Value]) -> Result<Value, Refused> {
    let mut answer = answer_call(app, who, method, arguments)?;
    if matches!(method, "list" | "queue" | "videoDTO" | "fillDetails") {
        let marks = Marks { held: app.media.held(), kept: app.library(&who.user_id).map_err(broken)?.library.kept(), unfinished: app.downloads.unfinished().map_err(broken)? };
        if !marks.held.is_empty() || !marks.kept.is_empty() { mark(&mut answer, &marks); }
        // A playlist says how many of its videos are there, and whether new ones follow.
        if let Some(id) = answer.get("playlist").and_then(|playlist| playlist.get("id")).and_then(Value::as_str).map(str::to_string) {
            let videos = app.library(&who.user_id).map_err(broken)?.library.with(&who.device_id, |session| session.playlist_videos(&id).iter().map(|video| video.video_id.clone()).collect::<Vec<_>>());
            answer["playlist"]["onServer"] = json!(videos.iter().filter(|id| marks.held.contains(*id)).count());
            answer["playlist"]["kept"] = json!(videos.iter().filter(|id| marks.kept.contains(*id)).count());
            answer["playlist"]["downloadQuality"] = json!(app.downloads.list_quality(&who.user_id, &id).map_err(broken)?);
            answer["playlist"]["keepsDownloaded"] = json!(app.downloads.keeps_list(&who.user_id, &id).map_err(broken)?);
        }
    }
    // Whether this profile is offered downloads at all: an app shows nothing of them otherwise.
    if method == "state" {
        let may = app.may_download(&who.user_id, &who.device_id).map_err(broken)?;
        answer["mayDownload"] = json!(may);
        if may { answer["activity"] = app.downloads.counts(&who.user_id, who.is_admin).map_err(broken)?; }
    }
    Ok(answer)
}

fn answer_call(app: &Arc<App>, who: &Identity, method: &str, arguments: &[Value]) -> Result<Value, Refused> {
    let open: Arc<Open> = app.library(&who.user_id).map_err(|error| Refused::Broken(error.0))?;
    let (library, device, a) = (&open.library, who.device_id.as_str(), Arguments(arguments));
    Ok(match method {
        // ---- Reading
        "state" => library.with(device, |session| session.state()),
        "sidebar" => library.with(device, |session| session.sidebar()),
        "list" => {
            let options = a.value(0);
            let search: String = options.get("search").and_then(Value::as_str).unwrap_or("").chars().take(200).collect();
            let search_all = options.get("searchAll").and_then(Value::as_bool).unwrap_or(false);
            // How the asking screen shows it: a grid's columns, and Show More presses by group.
            let showing = Showing {
                columns: options.get("columns").and_then(Value::as_u64).map_or(1, |columns| columns.clamp(1, 100) as usize),
                more: options.get("more").and_then(Value::as_object).map(|more| more.iter().take(5000)
                    .filter_map(|(group, taps)| Some((group.clone(), taps.as_u64()?))).collect()).unwrap_or_default(),
            };
            library.with(device, |session| session.list_showing(&search, search_all, &showing))
        }
        "allPlaylists" => {
            let search: String = a.maybe_text(0)?.unwrap_or("").chars().take(200).collect();
            library.with(device, |session| session.all_playlists(&search))
        }
        "channels" => library.with(device, |session| session.channels()),
        // A followed channel's older videos, live from YouTube: [channelID, next], where
        // `next` is what the answer before gave, or nothing for the start.
        "olderVideos" => {
            let (channel, next) = (a.text(0)?, a.value(1));
            if !is_channel_id(channel) { return Err(Refused::Arguments); }
            let text = |key: &str, longest: usize| next.get(key).and_then(Value::as_str).filter(|text| !text.is_empty() && text.len() <= longest);
            // YouTube's own token and page version: sent back to YouTube and nowhere else.
            let after = text("token", 64_000).zip(text("clientVersion", 40).filter(|version| version.chars().all(|character| character.is_ascii_digit() || character == '.')));
            if !next.is_null() && after.is_none() { return Err(Refused::Arguments); }
            library.older_videos(device, channel, after)
        }
        "folders" => library.with(device, |session| json!(session.folders())),
        "videoDTO" => { let id = a.text(0)?; library.with(device, |session| session.video_dto(id)) }
        "playlistPicker" => { let id = a.text(0)?; library.with(device, |session| session.playlist_picker(id)) }
        "shareLink" => { let id = a.text(0)?; library.with(device, |session| session.share_link(id)) }
        // What a lyrics library may be asked about this video, or null: the profile's
        // setting and the playlist's kind decide here, not in the app.
        // With {song: true} as a third argument, also the song YouTube's Music card names.
        "lyricsRequest" => {
            let (id, playlist, with_song) = (a.text(0)?, a.maybe_text(1)?, a.value(2).get("song").and_then(Value::as_bool) == Some(true));
            library.lyrics_request(device, id, playlist, with_song)
        }
        "queue" => { let (id, source) = (a.text(0)?, a.value(1)); library.with(device, |session| session.queue(id, source)) }

        // ---- Videos kept as files. Only of a video this user has: what others keep is theirs to know.
        // How a video can be played, in the order to try.
        "sources" => {
            let id = a.text(0)?;
            if library.has_video(id) { app.media.sources(id, app.downloads.youtube_first().map_err(broken)?).map_err(|error| Refused::Broken(error.0))? } else { json!({ "sources": [{ "kind": "youtube", "abilities": ["seek"] }] }) }
        }
        // A link to one of those files that needs no key and ends by itself, for a
        // player that can't send one (AirPlay): [videoID, "video" or "captions/<n>"].
        "mediaLink" => {
            let (id, file) = (a.text(0)?, a.maybe_text(1)?.unwrap_or("video"));
            let found = if library.has_video(id) { app.media.artifact(id, file).map_err(|error| Refused::Broken(error.0))? } else { None };
            match found {
                Some(artifact) => json!({ "url": format!("/media/{id}/{file}?link={}", app.media.link(&artifact, &who.user_id, &who.device_id)), "expiresIn": crate::media::LINK_LIFETIME / 1000 }),
                None => json!({ "error": "notFound" }),
            }
        }
        // Every video of this library the server holds, for an app that keeps a copy
        // of the library: asked for again after a "media" notice.
        "heldVideos" => {
            let mut held: Vec<String> = app.media.held().into_iter().filter(|id| library.has_video(id)).collect();
            held.sort();
            json!(held)
        }

        // ---- Download to Server (`downloads.rs`), for a user an admin allowed it, never in a kid profile
        "download" | "downloadPlaylist" | "playlistDownloads" | "setKeepsDownloaded" | "removeDownloads" | "downloads" | "activity" | "tryDownloadsAgain" | "setDownloadQuality" if !app.may_download(&who.user_id, device).map_err(broken)? => json!({ "error": "notAllowed" }),
        "download" => { let ids = a.texts(0)?; json!({ "count": app.download(&who.user_id, &ids, 0).map_err(broken)? }) }
        // Every video of a playlist of the open profile.
        "downloadPlaylist" => {
            let id = a.text(0)?;
            let ids = library.with(device, |session| session.playlist_videos(id).iter().map(|video| video.video_id.clone()).collect::<Vec<_>>());
            json!({ "count": app.download(&who.user_id, &ids, app.downloads.list_quality(&who.user_id, id).map_err(broken)?).map_err(broken)? })
        }
        // What `list` says of an open playlist, for an app that keeps a copy of the library
        // and so never opens one here: its videos, how many this user keeps and the server
        // holds, and the playlist's two settings.
        "playlistDownloads" => {
            let id = a.text(0)?;
            let Some(ids) = library.with(device, |session| session.playlist(id).is_some().then(|| session.playlist_videos(id).iter().map(|video| video.video_id.clone()).collect::<Vec<_>>())) else { return Ok(json!({ "error": "notFound" })) };
            let (held, kept) = (app.media.held(), library.kept());
            json!({
                "count": ids.len(),
                "kept": ids.iter().filter(|id| kept.contains(*id)).count(),
                "onServer": ids.iter().filter(|id| held.contains(*id)).count(),
                "keepsDownloaded": app.downloads.keeps_list(&who.user_id, id).map_err(broken)?,
                "downloadQuality": app.downloads.list_quality(&who.user_id, id).map_err(broken)?,
            })
        }
        // The quality of one playlist's downloads, null for the server's own. Those this user
        // keeps already get a sharper file beside them; nothing is taken away.
        "setDownloadQuality" => {
            let (id, height) = (a.text(0)?, a.number_or(1, 0.0)? as u64);
            let Some(ids) = library.with(device, |session| session.playlist(id).is_some().then(|| session.playlist_videos(id).iter().map(|video| video.video_id.clone()).collect::<Vec<_>>())) else { return Ok(json!({ "error": "notFound" })) };
            if !app.downloads.set_list_quality(&who.user_id, id, height).map_err(broken)? { return Ok(json!({ "error": "invalid" })); }
            let kept = app.downloads.kept_by(&who.user_id).map_err(broken)?;
            let count = app.download(&who.user_id, &ids.into_iter().filter(|id| kept.contains(id)).collect::<Vec<_>>(), height).map_err(broken)?;
            app.media_changed();
            json!({ "count": count })
        }
        // Keep Downloaded: what is in the playlist, and what is put in it later.
        "setKeepsDownloaded" => {
            let (id, on) = (a.text(0)?, a.flag(1)?);
            if !library.with(device, |session| session.playlist(id).is_some()) { return Ok(json!({ "error": "notFound" })); }
            app.downloads.set_keeps_list(&who.user_id, id, on).map_err(broken)?;
            if on { app.keep_lists_downloaded().map_err(broken)?; }
            app.media_changed();
            json!({})
        }
        "removeDownloads" => { app.remove_downloads(&who.user_id, &a.texts(0)?).map_err(broken)?; json!({}) }
        "downloads" => app.downloads.list(&who.user_id, who.is_admin).map_err(broken)?,
        // The same, sorted for a screen: now, needs someone, waiting and there, by playlist.
        "activity" => {
            let list = app.downloads.list(&who.user_id, who.is_admin).map_err(broken)?;
            let mut shown = activity::organise(list["videos"].as_array().map_or(&[], Vec::as_slice), &library.lists(device));
            for name in ["used", "limit", "holds", "nextIn"] { shown[name] = list[name].clone(); }
            shown["isStopped"] = json!(app.downloads.is_stopped().map_err(broken)?);
            shown["mayStop"] = json!(who.is_admin);
            shown
        }
        "tryDownloadsAgain" => {
            let list = app.downloads.list(&who.user_id, false).map_err(broken)?;
            json!({ "count": app.download(&who.user_id, &activity::to_try_again(list["videos"].as_array().map_or(&[], Vec::as_slice)), 0).map_err(broken)? })
        }
        // The whole house's queue, so an admin's to stop.
        "stopDownloads" if !who.is_admin || !app.may_download(&who.user_id, device).map_err(broken)? => json!({ "error": "notAllowed" }),
        "stopDownloads" => { app.downloads.stop(a.flag(0)?).map_err(broken)?; app.media_changed(); json!({}) }

        // ---- Settings, profiles, kid mode
        "setFilter" => { let patch = a.value(0); library.with(device, |session| json!(session.set_filter(patch))) }
        "foldGroup" => { let group = a.text(0)?; library.with(device, |session| json!(session.fold_group(group))) }
        "foldAllGroups" => { let folded = a.flag(0)?; library.with(device, |session| json!(session.fold_all_groups(folded))) }
        "setSettings" => {
            // Null when it worked, as it always answered; {error} only for the iOS app's own settings.
            let (id, patch) = (a.text(0)?, a.value(1));
            library.with(device, |session| session.set_settings(id, patch)).err().map_or(Value::Null, |word| json!({ "error": word }))
        }
        // How many videos a Keep Videos period would remove now: [profileID, period].
        "keepVideosCount" => { let (id, period) = (a.text(0)?, a.value(1)); library.with(device, |session| json!(session.keep_videos_count(id, period))) }
        "setDevice" => { let patch = a.value(0); library.with(device, |session| session.set_device(patch)); Value::Null }
        "createProfile" => {
            // The ID, when the app chose it (the iOS app shows the new profile at once).
            let (name, is_kid, id) = (a.text(0)?, a.flag_or(1, false)?, a.maybe_text(2)?);
            library.with(device, |session| match session.create_profile_with_id(name, is_kid, id) { Ok(id) => json!({ "id": id }), Err(word) => json!({ "error": word }) })
        }
        "renameProfile" => { let (id, name) = (a.text(0)?, a.text(1)?); library.with(device, |session| outcome(session.rename_profile(id, name))) }
        "deleteProfile" => { let id = a.text(0)?; library.with(device, |session| session.delete_profile(id)); Value::Null }
        // The order the person put them in (the iOS app lets them be dragged).
        "setProfileOrder" => { let ids = a.texts(0)?; library.with(device, |session| session.set_profile_order(&ids)); Value::Null }
        "switchProfile" => { let id = a.text(0)?; library.with(device, |session| session.switch_profile(id)); Value::Null }
        // The picture as base64 of a JPEG or PNG, or null to take it away.
        "setProfilePhoto" => { let (id, photo) = (a.text(0)?, a.maybe_text(1)?); library.with(device, |session| outcome(session.set_profile_photo(id, photo))) }
        "profilePhoto" => { let id = a.text(0)?; library.with(device, |session| json!(session.profile_photo(id))) }
        "setKid" => { let (id, is_kid) = (a.text(0)?, a.flag(1)?); library.with(device, |session| session.set_kid(id, is_kid)); Value::Null }
        "setPIN" => {
            // The pad sends digits as text; a number is taken too.
            let pin = match a.value(1) { Value::String(pin) => pin.clone(), Value::Number(pin) => pin.to_string(), _ => return Err(Refused::Arguments) };
            let id = a.text(0)?;
            library.with(device, |session| outcome(session.set_pin(id, &pin)))
        }
        "removePIN" => { let id = a.text(0)?; library.with(device, |session| session.remove_pin(id)); Value::Null }
        "checkPIN" => {
            let pin = match a.value(0) { Value::String(pin) => pin.clone(), Value::Number(pin) => pin.to_string(), _ => return Err(Refused::Arguments) };
            let profile = a.maybe_text(1)?.map(str::to_string);
            // A four-digit PIN is ten thousand guesses: after a few wrong ones the
            // device waits, as a wrong password does.
            let (key, now) = (format!("pin:{device}"), app.now());
            if app.database.throttle.lock().unwrap().waiting(&key, now).is_some() { return Ok(json!(false)); }
            let opens = library.with(device, |session| { let id = profile.unwrap_or_else(|| session.profile_id().to_string()); session.check_pin(&pin, &id) });
            let mut throttle = app.database.throttle.lock().unwrap();
            if opens { throttle.succeeded(&key); } else { throttle.failed(&key, now); }
            json!(opens)
        }
        "setListOption" => {
            let (id, section, value, is_on) = (a.text(0)?, a.text(1)?, a.text(2)?, a.flag(3)?);
            library.with(device, |session| outcome(session.set_list_option(id, section, value, is_on)))
        }

        // ---- Videos
        "setWatched" => { let (ids, is_watched) = (a.texts(0)?, a.flag(1)?); library.with(device, |session| session.set_watched(&ids, is_watched)); Value::Null }
        "markAllWatched" => {
            let scope: Option<Scope> = match a.value(0) { Value::Null => None, value => Some(scope_from(value).ok_or(Refused::Arguments)?) };
            library.with(device, |session| json!(session.mark_all_watched(scope.as_ref())))
        }
        "setWatchLater" => { let (id, is_on) = (a.text(0)?, a.flag(1)?); library.with(device, |session| session.set_watch_later(id, is_on)); Value::Null }
        "saveProgress" => {
            let (id, position, duration, ended) = (a.text(0)?, a.number_or(1, 0.0)?, a.number_or(2, 0.0)?, a.flag_or(3, false)?);
            library.with(device, |session| session.save_progress(id, position, duration, ended));
            Value::Null
        }
        "notePlayed" => { let id = a.text(0)?; library.with(device, |session| session.note_played(id)); Value::Null }
        "removeFromHistory" => { let id = a.text(0)?; library.with(device, |session| session.remove_from_history(id)); Value::Null }
        "clearHistory" => { library.with(device, |session| session.clear_history()); Value::Null }
        "fillDetails" => library.fill_details(device, a.text(0)?),

        // ---- Channels and folders
        "subscribe" => library.subscribe(device, a.text(0)?, a.maybe_text(1)?),
        "subscribeReference" => {
            // Only by ID or by video: never by an address for the server to fetch.
            let reference = a.value(0);
            let reference = if let Some(id) = reference.get("channelID").and_then(Value::as_str).filter(|id| is_channel_id(id)) { ChannelInput::ChannelID(id.to_string()) }
                else if let Some(id) = reference.get("video").and_then(Value::as_str).filter(|id| is_video_id(id)) { ChannelInput::Video(id.to_string()) }
                else { return Err(Refused::Arguments) };
            library.subscribe_reference(device, &reference, a.maybe_text(1)?)
        }
        "unsubscribe" => { let id = a.text(0)?; library.with(device, |session| session.unsubscribe(id)); Value::Null }
        "setFolder" => { let (id, folder) = (a.text(0)?, a.maybe_text(1)?); library.with(device, |session| session.set_folder(id, folder)); Value::Null }
        "renameFolder" => { let (from, to) = (a.text(0)?, a.maybe_text(1)?.unwrap_or("")); library.with(device, |session| outcome(session.rename_folder(from, to))) }
        "setFolderIcon" => { let (folder, icon) = (a.text(0)?, a.maybe_text(1)?); library.with(device, |session| outcome(session.set_folder_icon(folder, icon))) }
        "removeFolder" => { let name = a.text(0)?; library.with(device, |session| session.remove_folder(name)); Value::Null }
        "refresh" => {
            let options = a.value(0);
            let ids = match options.get("channelIDs") { None | Some(Value::Null) => None, Some(_) => Some(Arguments(std::slice::from_ref(&options["channelIDs"])).texts(0)?) };
            library.refresh(device, ids, options.get("forcePage").and_then(Value::as_bool).unwrap_or(false))
        }

        // ---- Playlists
        "createPlaylist" => {
            let (name, kind, video, id) = (a.text(0)?, PlaylistKind::from_text(a.maybe_text(1)?.unwrap_or("videos")), a.maybe_text(2)?, a.maybe_text(3)?);
            library.with(device, |session| match session.create_playlist_with_id(name, kind, video, None, id) { Ok((id, name)) => json!({ "id": id, "name": name }), Err(word) => json!({ "error": word }) })
        }
        "renamePlaylist" => { let (id, name) = (a.text(0)?, a.text(1)?); library.with(device, |session| outcome(session.rename_playlist(id, name))) }
        "setPlaylistSettings" => { let (id, patch) = (a.text(0)?, a.value(1)); library.with(device, |session| session.set_playlist_settings(id, patch)); Value::Null }
        "setMixSettings" => { let patch = a.value(0); library.with(device, |session| session.set_mix_settings(patch)); Value::Null }
        "saveAsPlaylist" => {
            let (name, kind) = (a.text(0)?, a.maybe_text(1)?.map(PlaylistKind::from_text));
            library.with(device, |session| match session.save_as_playlist(name, kind) { Ok((id, name)) => json!({ "id": id, "name": name }), Err(word) => json!({ "error": word }) })
        }
        "deletePlaylist" => { let id = a.text(0)?; library.with(device, |session| session.delete_playlist(id)); Value::Null }
        "addItem" => { let (playlist, video) = (a.text(0)?, a.text(1)?); library.with(device, |session| json!(session.add_item(playlist, video))) }
        "toggleItem" => { let (playlist, video) = (a.text(0)?, a.text(1)?); library.with(device, |session| json!(session.toggle_item(playlist, video))) }
        "removeItem" => { let (playlist, video) = (a.text(0)?, a.text(1)?); library.with(device, |session| session.remove_item(playlist, video)); Value::Null }
        "moveItem" => { let (playlist, video, to) = (a.text(0)?, a.text(1)?, a.text(2)?); library.with(device, |session| session.move_item(playlist, video, to)); Value::Null }
        "setPlaylistOrder" => { let ids = a.texts(0)?; library.with(device, |session| session.set_playlist_order(&ids)); Value::Null }
        "refreshPlaylist" => json!(library.refresh_playlist(device, a.text(0)?, 0)),

        // ---- Adding from a link
        "lookup" => library.lookup(device, a.text(0)?),
        "addVideo" => {
            let video = Incoming::from_json(a.value(0)).ok_or(Refused::Arguments)?;
            let description = a.maybe_text(1)?;
            library.with(device, |session| json!(session.add_video(&video, description)))
        }
        "followPlaylist" => library.follow_playlist(device, a.text(0)?, a.maybe_text(1)?),
        "saveMix" => library.save_mix(device, a.text(0)?, a.maybe_text(1)?),
        "addShared" => { let link = a.text(0)?; library.with(device, |session| session.add_shared(link)) }

        // ---- First run. The country and language are the screen's, not the server's.
        "starterChannels" => library.starter_channels(a.maybe_text(0)?, a.maybe_text(1)?),
        "addStarterChannels" => library.add_starter_channels(device, a.value(0)),

        // ---- Moving a library. Files are the app's business; the text is ours.
        "importOPML" => library.import_opml(device, a.text(0)?),
        "exportOPML" => library.with(device, |session| json!(session.export_opml())),
        "importBackup" => { let text = a.text(0)?; library.with(device, |session| outcome(session.import_backup(text))) }
        "exportBackup" => library.with(device, |session| json!(session.export_backup())),
        _ => return Err(Refused::Unknown),
    })
}

/// The rules the player asks about. They need no library, only the device (for the
/// run of skip presses).
pub fn rule_call(app: &Arc<App>, who: &Identity, method: &str, arguments: &[Value]) -> Result<Value, Refused> {
    let a = Arguments(arguments);
    Ok(match method {
        "resumePosition" => json!(rules::merge::resume_position(a.number_or(0, 0.0)?, a.number_or(1, 0.0)?)),
        "skipTap" => {
            let forward = a.flag_or(0, true)?;
            let (seconds, total) = app.skips.lock().unwrap().entry(who.device_id.clone()).or_default().tap(forward, app.now());
            json!({ "seconds": seconds, "total": total })
        }
        // Whether a row of the list shows whole: [rowTop, rowBottom, {offset, height, coveredTop, coveredBottom}].
        "rowInClearView" => {
            let side = |key: &str| a.value(2).get(key).and_then(Value::as_f64).unwrap_or(0.0);
            let list = rules::reveal::List { offset: side("offset"), height: side("height"), covered_top: side("coveredTop"), covered_bottom: side("coveredBottom") };
            json!(rules::reveal::is_in_clear_view(a.number_or(0, 0.0)?, a.number_or(1, 0.0)?, &list))
        }
        // Every folder icon there is, in groups, each with its drawing: a path on a 24
        // by 24 grid, drawn as a line.
        "folderIcons" => crate::core::folder_icons::GROUPS.iter().map(|(title, icons)| json!({ "title": title,
            "icons": icons.iter().map(|(name, path)| json!({ "name": name, "path": path })).collect::<Vec<_>>() })).collect(),
        // The chapters a description lists: [text, the video's length in seconds or 0]
        // → [{title, start, end}], `end` null for the last while the length isn't known.
        "chapters" => {
            let text: String = a.maybe_text(0)?.unwrap_or("").chars().take(50_000).collect();
            let duration = a.number_or(1, 0.0)?;
            let found = rules::chapters::parse(&text, duration);
            let known = if duration.is_finite() && duration > 0.0 { duration } else { 0.0 };
            found.iter().enumerate().map(|(index, chapter)| json!({ "title": chapter.title, "start": chapter.start, "end": rules::chapters::end(&found, index, known) })).collect()
        }
        "timestamps" => {
            // A description is a few thousand characters; nothing longer is worth scanning.
            let text: String = a.maybe_text(0)?.unwrap_or("").chars().take(50_000).collect();
            rules::timestamps(&text).iter().map(|mark| json!({ "index": mark.index, "length": mark.length, "seconds": mark.seconds })).collect()
        }
        "mathQuestion" => { let (first, second, answer) = kid::math_question(&mut rules::random); json!({ "a": first, "b": second, "answer": answer }) }
        "parseCaptions" => match transcript::parse(a.value(0)) {
            Some(lines) => lines.iter().map(|line| json!({ "start": line.start, "end": line.end, "text": line.text })).collect(),
            None => Value::Null,
        },
        // A song's timed lines with a row for every instrumental break: [lines] →
        // [{start, end, text, isBreak}], a break with no text.
        "songBreaks" => {
            let lines: Vec<Line> = a.value(0).as_array().ok_or(Refused::Arguments)?.iter().take(5000).filter_map(|line| Some(Line {
                start: line.get("start")?.as_f64()?, end: line.get("end")?.as_f64()?, text: line.get("text")?.as_str()?.to_string() })).collect();
            transcript::with_breaks(&lines).iter().map(|(line, is_break)| json!({ "start": line.start, "end": line.end, "text": line.text, "isBreak": is_break })).collect()
        }
        // A song's lyrics put in step with the video by one of its caption tracks:
        // [lines, captions (json3)] → {lines: [{start, end, text}], timing}, or null when
        // the captions say too little. Lines with a start each are timed (for this
        // recording or another); without, they are the words alone.
        "fitLyrics" => {
            let given = a.value(0).as_array().ok_or(Refused::Arguments)?;
            let given: Vec<&Value> = given.iter().take(5000).filter(|line| line.get("text").and_then(Value::as_str).is_some()).collect();
            let number = |line: &Value, key: &str| line.get(key).and_then(Value::as_f64).filter(|value| value.is_finite());
            let worded: Vec<&&Value> = given.iter().filter(|line| line["text"].as_str().is_some_and(|text| !text.is_empty())).collect();
            let is_timed = !worded.is_empty() && worded.iter().all(|line| number(line, "start").is_some());
            let lines: Vec<LyricLine> = given.iter().map(|line| {
                let start = number(line, "start").unwrap_or(0.0);
                LyricLine { start, end: number(line, "end").unwrap_or(start), text: line["text"].as_str().unwrap_or("").to_string() }
            }).collect();
            let words = lyrics::caption_words(a.value(1));
            let fitted = lyrics::timing(&lines, is_timed, &words).and_then(|timing| lyrics::apply(&timing, &lines, is_timed).map(|moved| (timing, moved)));
            match fitted {
                None => Value::Null,
                Some((timing, moved)) => json!({
                    "lines": moved.iter().map(|line| json!({ "start": line.start, "end": line.end, "text": line.text })).collect::<Vec<_>>(),
                    "timing": match timing {
                        Timing::Segments(segments) => json!({ "segments": segments.iter().map(|segment| json!({ "from": segment.from, "shift": segment.shift })).collect::<Vec<_>>() }),
                        Timing::Starts(starts) => json!({ "starts": starts }),
                    },
                }),
            }
        }
        // Which caption tracks to fit lyrics to, in order: [tracks] → [index].
        "lyricsTimingTracks" => {
            let tracks: Vec<(String, bool)> = a.value(0).as_array().ok_or(Refused::Arguments)?.iter().take(200).map(|track| (
                track.get("languageCode").and_then(Value::as_str).unwrap_or("").to_string(),
                track.get("kind").and_then(Value::as_str) == Some("asr"))).collect();
            json!(lyrics::timing_tracks(&tracks))
        }
        "bestTrack" => {
            let tracks: Vec<Track> = a.value(0).as_array().ok_or(Refused::Arguments)?.iter().map(|track| Track {
                language_code: track.get("languageCode").and_then(Value::as_str).unwrap_or("").to_string(),
                is_generated: track.get("kind").and_then(Value::as_str) == Some("asr"),
            }).collect();
            // -1 for "none", as the interface expects of a place in a list.
            json!(transcript::best_track(&tracks, a.maybe_text(1)?).map_or(-1, |index| index as i64))
        }
        _ => return Err(Refused::Unknown),
    })
}
