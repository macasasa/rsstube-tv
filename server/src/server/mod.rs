//! The running server: every signed-in user's library held open, what changed told
//! to their screens, and changes written to the file a moment after they happen.

pub mod calls;
pub mod http;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::rules::SkipAcceleration;
use crate::database::{Broken, Database};
use crate::library::remote::{Clock, Event, Handle};
use crate::downloads::Downloads;
use crate::media::Media;
use crate::updates::{self, Releases, Updates};
use crate::youtube::YouTube;

/// How many notices are kept for screens that were away for a moment.
const KEPT_NOTICES: usize = 200;
/// How often the folder of videos is looked after.
const TEND_EVERY: Duration = Duration::from_secs(5);
/// How often old tombstones are let go.
const PRUNE_EVERY: i64 = 60 * 60 * 1000;
/// Rows in one page of `/api/library/records`, unless the asker wants fewer.
pub const RECORDS_PAGE: usize = 2000;

/// What changed in one user's library, numbered, so each screen can ask for what it
/// hasn't heard yet and wait when there is nothing.
pub struct Notices { log: Mutex<(u64, VecDeque<(u64, Value)>)>, arrived: Condvar }

impl Notices {
    fn new() -> Self { Notices { log: Mutex::new((0, VecDeque::new())), arrived: Condvar::new() } }

    fn tell(&self, notice: Value) {
        let mut log = self.log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        log.0 += 1;
        let number = log.0;
        log.1.push_back((number, notice));
        while log.1.len() > KEPT_NOTICES { log.1.pop_front(); }
        self.arrived.notify_all();
    }

    /// The notices after number `after`, waiting up to `patience` for the first one:
    /// {cursor, notices}. A screen that asks without a number, or with one from
    /// before what is still kept (or from before a restart), is told to look at
    /// everything again: {cursor, reset: true}.
    pub fn after(&self, after: Option<u64>, patience: Duration) -> Value {
        let mut log = self.log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let oldest_kept = log.1.front().map_or(log.0 + 1, |(number, _)| *number);
        let Some(after) = after.filter(|after| *after <= log.0 && *after + 1 >= oldest_kept) else {
            return json!({ "cursor": log.0, "reset": true, "notices": [] });
        };
        if log.0 == after {
            log = self.arrived.wait_timeout_while(log, patience, |log| log.0 == after).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
        let notices: Vec<&Value> = log.1.iter().filter(|(number, _)| *number > after).map(|(_, notice)| notice).collect();
        json!({ "cursor": log.0, "notices": notices })
    }
}

pub struct Open { pub library: Handle, pub notices: Arc<Notices> }

/// A profile as a mirror gets it: the stored row without the PIN's salt and hash.
/// Done on the JSON itself, so a row this server can't read is cleaned too.
fn profile_for_mirror(mut body: Value) -> Value {
    let pin = body.get_mut("settings").and_then(Value::as_object_mut).and_then(|settings| settings.remove("pin"));
    if let Some(profile) = body.as_object_mut() { profile.insert("hasPIN".into(), json!(pin.is_some_and(|pin| !pin.is_null()))); }
    body
}

pub struct App {
    pub database: Arc<Database>,
    /// The videos kept as files.
    pub media: Arc<Media>,
    /// What is still to be downloaded, and who keeps what.
    pub downloads: Downloads,
    youtube: Arc<dyn YouTube>,
    clock: Clock,
    libraries: Mutex<HashMap<String, Arc<Open>>>,
    /// Each device's run of quick skip presses.
    pub(crate) skips: Mutex<HashMap<String, SkipAcceleration>>,
    stopping: AtomicBool,
    /// Held while saving: two saves at once could write an older snapshot last.
    saving: Mutex<()>,
    /// When tombstones were last pruned.
    pruned_at: AtomicI64,
    /// The newest published release, as last heard.
    updates: Updates,
}

/// The settings table's names for the new-version check: `off` when an admin
/// turned it off, and the version an admin said not to show again.
const UPDATE_CHECK: &str = "updateCheck";
const UPDATE_DISMISSED: &str = "updateDismissed";

/// What a mirroring app asks for: `GET /api/library/records`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RecordsQuery { pub since: i64, pub upto: Option<i64>, pub after: Option<i64>, pub limit: Option<usize> }

impl App {
    /// `media`: the folder for videos kept as files; none keeps none.
    pub fn new(database: Arc<Database>, youtube: Arc<dyn YouTube>, releases: Arc<dyn Releases>, clock: Clock, media: Option<PathBuf>) -> Arc<App> {
        let media = Arc::new(Media::new(database.clone(), youtube.clone(), media));
        Arc::new(App { downloads: Downloads::new(database.clone(), media.clone()), media, database, youtube, clock, libraries: Mutex::new(HashMap::new()), skips: Mutex::new(HashMap::new()), stopping: AtomicBool::new(false),
            saving: Mutex::new(()), pruned_at: AtomicI64::new(0), updates: Updates::new(releases) })
    }

    pub fn now(&self) -> i64 { (self.clock)() }

    /// A user's library, read from the file the first time it is asked for.
    pub fn library(&self, user_id: &str) -> Result<Arc<Open>, Broken> {
        let mut libraries = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(open) = libraries.get(user_id) { return Ok(open.clone()); }
        let notices = Arc::new(Notices::new());
        let telling = notices.clone();
        let listener = Arc::new(move |event: &Event| telling.tell(match event {
            Event::Changed(what) => json!({ "name": "changed", "detail": what }),
            Event::Refresh { done, total } => json!({ "name": "refresh", "detail": { "done": done, "total": total } }),
        }));
        let kept = self.downloads.kept_by(user_id)?;
        let open = Arc::new(Open { library: Handle::new(self.database.load_library(user_id)?, self.youtube.clone(), self.clock.clone(), listener), notices });
        open.library.set_kept(kept);
        libraries.insert(user_id.to_string(), open.clone());
        Ok(open)
    }

    /// Writes every library that changed since it was last written. Returns how many rows.
    pub fn save(&self) -> Result<usize, Broken> {
        let _saving = self.saving.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let open: Vec<(String, Arc<Open>)> = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().map(|(id, open)| (id.clone(), open.clone())).collect();
        let mut rows = 0;
        for (user_id, open) in open { rows += self.save_one(&user_id, &open)?; }
        if self.now() - self.pruned_at.load(Ordering::SeqCst) >= PRUNE_EVERY {
            self.pruned_at.store(self.now(), Ordering::SeqCst);
            self.database.prune_tombstones()?;
        }
        Ok(rows)
    }

    /// Call with `saving` held.
    fn save_one(&self, user_id: &str, open: &Open) -> Result<usize, Broken> {
        if !open.library.dirty.swap(false, Ordering::SeqCst) { return Ok(0); }
        self.database.save_library(user_id, &open.library.snapshot()).inspect_err(|_| {
            // Not written: still to be written.
            open.library.dirty.store(true, Ordering::SeqCst);
        })
    }

    /// What changed in a user's library since `query.since`, for an app that keeps
    /// a copy (the iOS app): {seq, records: [{kind, id, body}], deleted: [{kind, id}],
    /// device, reset?, more?, after?}. Bodies are the rows as stored, except that a
    /// profile's PIN hash never leaves the server (`hasPIN` says whether it has one).
    /// `None`: a later page asked of a run that didn't start it.
    pub fn records(&self, user_id: &str, device_id: &str, query: RecordsQuery) -> Result<Option<Value>, Broken> {
        let open = self.library(user_id)?;
        // What is still only in memory is written first, so the answer is everything.
        {
            let _saving = self.saving.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            self.save_one(user_id, &open)?;
        }
        let limit = query.limit.unwrap_or(RECORDS_PAGE).clamp(1, RECORDS_PAGE);
        let Some(changes) = self.database.records(user_id, query.since, query.upto, query.after, limit)? else { return Ok(None) };
        let records: Vec<Value> = changes.records.into_iter().map(|(kind, id, body)| {
            let mut body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            if kind == "profile" { body = profile_for_mirror(body); }
            json!({ "kind": kind, "id": id, "body": body })
        }).collect();
        let mut answer = json!({
            "seq": changes.seq,
            "records": records,
            "deleted": changes.deleted.into_iter().map(|(kind, id)| json!({ "kind": kind, "id": id })).collect::<Vec<_>>(),
            "device": open.library.with(device_id, |session| session.device_state()),
        });
        if changes.reset { answer["reset"] = json!(true); }
        if let Some(after) = changes.after { answer["more"] = json!(true); answer["after"] = json!(after); }
        Ok(Some(answer))
    }

    /// For an admin: which version runs (`running`), whether newer ones are looked
    /// for, and the newest one when it is newer: {version, checks, checked,
    /// available: {version, notes} | null, dismissed}. `checked` is false while
    /// GitHub hasn't answered (or isn't asked). This is where GitHub is asked, so
    /// a server whose admin never opens its page asks nobody.
    pub fn update_status(&self, running: &str) -> Result<Value, Broken> {
        let checks = self.database.setting(UPDATE_CHECK)?.as_deref() != Some("off");
        let newest = if checks { self.updates.newest(self.now()) } else { None };
        let checked = newest.is_some();
        let available = newest.filter(|release| updates::is_newer(&release.version, running));
        let dismissed = match &available { Some(release) => self.database.setting(UPDATE_DISMISSED)?.as_deref() == Some(&release.version), None => false };
        Ok(json!({ "version": running, "checks": checks, "checked": checked, "dismissed": dismissed,
            "available": available.map(|release| json!({ "version": release.version, "notes": release.notes })) }))
    }

    pub fn set_update_check(&self, on: bool) -> Result<(), Broken> { self.database.set_setting(UPDATE_CHECK, if on { None } else { Some("off") }) }

    /// An admin has seen that `version` is out: it isn't pointed at again, for any
    /// admin. The next version is. False: not a version.
    pub fn dismiss_update(&self, version: &str) -> Result<bool, Broken> {
        if updates::numbers(version).is_none() { return Ok(false); }
        self.database.set_setting(UPDATE_DISMISSED, Some(version.trim_start_matches('v')))?;
        Ok(true)
    }

    /// One round of looking after the videos kept as files; every screen hears of a change.
    pub fn tend_media(&self) -> Result<(), Broken> {
        if self.media.tend()? { self.media_changed(); }
        self.keep_lists_downloaded()
    }

    /// Videos came, went, or are on their way: every screen looks again.
    pub fn media_changed(&self) { self.tell_everyone(&json!({ "name": "changed", "detail": "media" })); }

    /// Whether this user may ask for downloads, in the profile this device has open.
    /// Never in a kid profile.
    pub fn may_download(&self, user_id: &str, device: &str) -> Result<bool, Broken> {
        if !self.downloads.is_on()? || !self.database.may_download(user_id)? { return Ok(false); }
        Ok(!self.library(user_id)?.library.with(device, |session| session.profile(session.profile_id()).is_kid))
    }

    /// A user asks for videos of their library.
    /// `height`: the quality asked for, 0 for the server's own.
    pub fn download(&self, user_id: &str, video_ids: &[String], height: u64) -> Result<usize, Broken> {
        let open = self.library(user_id)?;
        let videos = open.library.named(video_ids);
        if videos.is_empty() { return Ok(0); }
        self.downloads.keep(user_id, &videos, height)?;
        open.library.set_kept(self.downloads.kept_by(user_id)?);
        self.media_changed();
        Ok(videos.len())
    }

    pub fn remove_downloads(&self, user_id: &str, video_ids: &[String]) -> Result<(), Broken> {
        self.downloads.let_go(user_id, video_ids)?;
        self.library(user_id)?.library.set_kept(self.downloads.kept_by(user_id)?);
        self.media_changed();
        Ok(())
    }

    /// Asks for what was put in a playlist that is kept downloaded. Only of libraries
    /// that are open: nothing is added to one that isn't.
    pub fn keep_lists_downloaded(&self) -> Result<(), Broken> {
        if !self.downloads.is_on()? { return Ok(()); }
        let open: Vec<(String, Arc<Open>)> = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().map(|(id, open)| (id.clone(), open.clone())).collect();
        for (user_id, open) in open {
            let lists = self.downloads.kept_lists(&user_id)?;
            if lists.is_empty() || !self.database.may_download(&user_id)? { continue; }
            for (playlist_id, handled) in lists {
                let Some(added) = open.library.added_to_playlist(&playlist_id, handled) else { self.downloads.set_keeps_list(&user_id, &playlist_id, false)?; continue };
                let Some(newest) = added.iter().map(|(_, at)| *at).max() else { continue };
                self.download(&user_id, &added.into_iter().map(|(id, _)| id).collect::<Vec<_>>(), self.downloads.list_quality(&user_id, &playlist_id)?)?;
                self.downloads.list_handled(&user_id, &playlist_id, newest)?;
            }
        }
        Ok(())
    }

    /// An admin takes a video's files away. False: there were none.
    pub fn remove_media(&self, video_id: &str) -> Result<bool, Broken> {
        let removed = self.downloads.remove(video_id)?;
        if removed {
            let open: Vec<(String, Arc<Open>)> = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().map(|(id, open)| (id.clone(), open.clone())).collect();
            for (user_id, open) in open { open.library.set_kept(self.downloads.kept_by(&user_id)?); }
            self.media_changed();
        }
        Ok(removed)
    }

    /// A notice that is no one library's.
    fn tell_everyone(&self, notice: &Value) {
        for open in self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).values() { open.notices.tell(notice.clone()); }
    }

    /// A user was deleted: their open library is dropped, unsaved.
    pub fn close_library(&self, user_id: &str) {
        self.media.end_links(user_id, None);
        self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(user_id);
        self.database.forget(user_id);
    }

    /// A device was signed out or revoked: its place in the library goes with it.
    pub fn forget_device(&self, user_id: &str, device_id: &str) {
        self.media.end_links(user_id, Some(device_id));
        if let Some(open) = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(user_id) { open.library.remove_device(device_id); }
        self.skips.lock().unwrap().remove(device_id);
    }

    /// Saves twice a second until `stop` is called, then once more.
    pub fn keep_saving(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let app = self.clone();
        std::thread::spawn(move || {
            while !app.stopping.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
                if let Err(error) = app.save() { eprintln!("Saving failed, will try again: {}", error.0); }
            }
            if let Err(error) = app.save() { eprintln!("The last save failed: {}", error.0); }
        })
    }

    /// Looks after the folder of videos until `stop` is called.
    pub fn keep_media(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let app = self.clone();
        std::thread::spawn(move || {
            while !app.stopping.load(Ordering::SeqCst) {
                if let Err(error) = app.tend_media() { eprintln!("The videos couldn't be looked after, will try again: {}", error.0); }
                // Woken by `stop`: stopping doesn't wait for the next round.
                std::thread::park_timeout(TEND_EVERY);
            }
        })
    }

    /// A worker's question may be waiting for work: it is answered, not waited for.
    pub fn stop(&self) { self.stopping.store(true, Ordering::SeqCst); self.downloads.wake(); }
}
