//! Download to Server: who keeps which video, the queue of what is still to come, and
//! the workers that fetch it.
//!
//! The server itself never downloads a video and runs no other program. It writes
//! down what is wanted; a worker (`worker/`), let in by an admin, asks for work,
//! does it and sends the file. The server never calls a worker.
//!
//! - One copy for the house. Each user who asked for a video keeps it, and its files
//!   go when nobody keeps it any more. Nothing is removed by itself.
//! - Everything that asks YouTube is one queue: one video at a time, a pause after
//!   each, and when YouTube turns the worker away the whole queue stops, longer each time.
//! - A worker's claim on a job ends when it isn't heard from. What it did then counts
//!   for nothing: the job has been given out again.
//! - A download that can't be done never stops a video from playing: it plays from
//!   YouTube as it always did.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::core::ids::is_channel_id;
use crate::core::media::{self as rules, Details};
use crate::database::{Broken, Database};
use crate::media::{Beside, Folder, Media, is_language};

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const GIGABYTE: u64 = 1_000_000_000;
/// A worker not heard from for this long has lost its job.
pub const LEASE: i64 = 2 * MINUTE;
/// YouTube turned the worker away: how long everything stops, the first time, the second,
/// and from then on, until a video comes again. One refusal alone is often over within
/// minutes; one after another means it is meant.
pub const BUSY_PAUSES: [i64; 3] = [15 * MINUTE, HOUR, 4 * HOUR];
/// Between two videos, at least this and up to `SPREAD` more: about a hundred an hour.
/// yt-dlp's guide says 5 to 10 seconds, and that YouTube's limit for a home without an
/// account is about 300 an hour. All the waiting is here, where a screen can show it, and
/// one video by itself doesn't wait at all.
const BETWEEN: i64 = 10 * 1000;
const SPREAD: i64 = 10 * 1000;
/// A worker says how far it is every second; that it is there is written this often.
const HEARTBEAT: i64 = 10 * 1000;
/// With less room than this no video is started: an hour in full HD is one or two gigabytes.
const LEAST_ROOM: u64 = GIGABYTE / 2;
/// Tries at a job that fails for no known reason.
const MOST_ATTEMPTS: i64 = 3;
const DEFAULT_FREE: u64 = 10;
const HEIGHTS: [u64; 6] = [480, 720, 1080, 1440, 2160, 4320];
/// The most H.264 YouTube has, and so the most of the file every app plays.
const EVERYWHERE: u64 = 1080;
const LARGEST_CAPTIONS: u64 = 20 * 1024 * 1024;
const MOST_CAPTIONS: usize = 40;

/// The settings table's names.
const ON: &str = "downloads";
const HEIGHT: &str = "downloadHeight";
const YOUTUBE_FIRST: &str = "playYouTubeFirst";
const LIMIT: &str = "mediaLimitGB";
const FREE: &str = "mediaFreeGB";
const PAUSED: &str = "downloadsPausedUntil";
/// An admin stopped the queue by hand: nothing new is given out until it goes on.
const STOPPED: &str = "downloadsStopped";
/// Refusals since the last video that came.
const REFUSALS: &str = "downloadsRefused";

/// A file a worker sent for a job it hasn't finished yet.
struct Arrived { path: PathBuf, kind: Sent, sha256: String }
/// What a worker may send.
#[derive(Debug, Clone, PartialEq)]
pub enum Sent { Video, High, Captions { language: String, is_generated: bool } }

/// What became of what a worker said.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Taken,
    /// The job isn't this worker's any more: given out again, or nobody wants it now.
    Cancelled,
    /// Refused, as a word.
    No(&'static str),
}

/// How far a video is, as its worker last said: bytes so far and in all, bytes a second,
/// and what it is doing (`asking`, `downloading`, `sharper`, `finishing`, `converting`;
/// nothing from an older worker).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress { pub done: u64, pub total: u64, pub speed: u64, pub step: Option<&'static str> }

impl Progress {
    /// Only words the screens know: the rest is as if it said none.
    pub fn new(done: u64, total: u64, speed: u64, step: &str) -> Progress {
        Progress { done, total, speed, step: ["asking", "downloading", "sharper", "finishing", "converting"].into_iter().find(|known| *known == step) }
    }
}

#[derive(Default)]
struct State {
    /// By video: told, never written down.
    progress: HashMap<String, Progress>,
    arrived: HashMap<i64, Vec<Arrived>>,
    /// Each worker's tool as it last named it.
    tools: HashMap<String, String>,
    /// Nothing is given out before this: the pause after each video.
    not_before: i64,
}

pub struct Downloads {
    database: Arc<Database>,
    media: Arc<Media>,
    state: Mutex<State>,
    /// Counts up when there may be work: a worker that waits looks again.
    woken: Mutex<u64>,
    wake: Condvar,
}

fn failed(error: std::io::Error) -> Broken { Broken(error.to_string()) }

impl Downloads {
    pub fn new(database: Arc<Database>, media: Arc<Media>) -> Downloads {
        Downloads { database, media, state: Mutex::new(State::default()), woken: Mutex::new(0), wake: Condvar::new() }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> { self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) }
    /// Work may have come: whoever waits for it looks again. Also when stopping.
    pub fn wake(&self) { *self.woken.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) += 1; self.wake.notify_all(); }

    // ---- Settings, an admin's

    fn number(&self, name: &str) -> Result<Option<u64>, Broken> { Ok(self.database.setting(name)?.and_then(|value| value.parse().ok())) }
    /// Turned on by an admin, on a server with a folder for videos.
    pub fn is_on(&self) -> Result<bool, Broken> { Ok(self.media.folder() != Folder::None && self.database.setting(ON)?.as_deref() == Some("on")) }
    pub fn youtube_first(&self) -> Result<bool, Broken> { Ok(self.database.setting(YOUTUBE_FIRST)?.is_some()) }
    fn height(&self) -> Result<u64, Broken> { Ok(self.number(HEIGHT)?.filter(|height| HEIGHTS.contains(height)).unwrap_or(1080)) }

    /// Bytes that may still be added: up to the limit, and leaving free what is to be left free.
    fn room(&self) -> Result<u64, Broken> {
        let (used, free) = self.media.space()?;
        let limit = self.number(LIMIT)?.unwrap_or(0).saturating_mul(GIGABYTE).saturating_sub(used);
        let spare = self.number(FREE)?.unwrap_or(DEFAULT_FREE).saturating_mul(GIGABYTE);
        Ok(free.map_or(limit, |free| limit.min(free.saturating_sub(spare))))
    }

    /// {on?, height?, youtubeFirst?, limitGB?, freeGB?}: what is there is set, all of it
    /// or none. Turning downloads on needs a limit: nobody's disk fills by surprise.
    pub fn set_settings(&self, patch: &Value) -> Result<Result<(), &'static str>, Broken> {
        let whole = |name: &str| match patch.get(name) { None | Some(Value::Null) => Ok(None), Some(value) => value.as_u64().filter(|number| *number <= 1_000_000).map(Some).ok_or("invalid") };
        let (height, limit, free) = match (whole("height"), whole("limitGB"), whole("freeGB")) { (Ok(height), Ok(limit), Ok(free)) => (height, limit, free), _ => return Ok(Err("invalid")) };
        if height.is_some_and(|height| !HEIGHTS.contains(&height)) || limit == Some(0) { return Ok(Err("invalid")); }
        let on = patch.get("on").and_then(Value::as_bool);
        if on == Some(true) {
            if self.media.folder() != Folder::Ready { return Ok(Err("noFolder")); }
            if limit.is_none() && self.number(LIMIT)?.is_none() { return Ok(Err("noLimit")); }
        }
        for (name, value) in [(HEIGHT, height), (LIMIT, limit), (FREE, free)] { if let Some(value) = value { self.database.set_setting(name, Some(&value.to_string()))?; } }
        if let Some(first) = patch.get("youtubeFirst").and_then(Value::as_bool) { self.database.set_setting(YOUTUBE_FIRST, first.then_some("1"))?; }
        if let Some(on) = on { self.database.set_setting(ON, on.then_some("on"))?; }
        self.wake();
        Ok(Ok(()))
    }

    /// For the admin's page: the settings, the room there is, and the workers.
    pub fn status(&self) -> Result<Value, crate::accounts::Refusal> {
        let (used, free) = self.media.space()?;
        let tools = self.state().tools.clone();
        let workers: Vec<Value> = self.database.workers()?.into_iter().map(|mut worker| { worker["tool"] = json!(worker["id"].as_str().and_then(|id| tools.get(id))); worker }).collect();
        Ok(json!({ "on": self.is_on()?, "folder": self.media.folder().as_str(), "height": self.height()?, "youtubeFirst": self.youtube_first()?, "limitGB": self.number(LIMIT)?,
            "freeGB": self.number(FREE)?.unwrap_or(DEFAULT_FREE), "used": used, "free": free, "holds": self.holds()?, "workers": workers, "waitingWorkers": self.database.waiting_workers()? }))
    }

    /// Why nothing is being downloaded although something waits, as a word with its
    /// time when it has one; null when nothing is in the way.
    fn holds(&self) -> Result<Value, Broken> {
        let now = self.database.now();
        Ok(if !self.is_on()? { json!({ "reason": "off" }) }
            else if self.media.folder() != Folder::Ready { json!({ "reason": "noFolder" }) }
            else if self.is_stopped()? { json!({ "reason": "stopped" }) }
            else if let Some(until) = self.paused_until()? { json!({ "reason": "busy", "until": until }) }
            else if self.room()? < LEAST_ROOM { json!({ "reason": "full" }) }
            else if !self.database.lock().query_row("SELECT EXISTS(SELECT 1 FROM devices WHERE kind = 'worker' AND last_seen_at > ?1)", [now - 5 * MINUTE], |row| row.get::<_, bool>(0))? { json!({ "reason": "noWorker" }) }
            else { Value::Null })
    }

    pub fn is_stopped(&self) -> Result<bool, Broken> { Ok(self.database.setting(STOPPED)?.is_some()) }

    /// What is being downloaded now is finished; nothing new starts.
    pub fn stop(&self, on: bool) -> Result<(), Broken> {
        self.database.set_setting(STOPPED, on.then_some("on"))?;
        self.wake();
        Ok(())
    }

    /// How many are on their way, wait or need someone: what a menu says without the list.
    pub fn counts(&self, user_id: &str, everyone: bool) -> Result<Value, Broken> {
        let connection = self.database.lock();
        let count = |states: &str| connection.query_row(&format!("SELECT COUNT(*) FROM jobs WHERE state IN ({states}) AND (?1 OR video_id IN (SELECT video_id FROM keeps WHERE user_id = ?2))"), params![everyone, user_id], |row| row.get::<_, i64>(0));
        Ok(json!({ "downloading": count("'running'")?, "waiting": count("'queued', 'waiting'")?, "failed": count("'failed'")? }))
    }

    fn paused_until(&self) -> Result<Option<i64>, Broken> {
        Ok(self.database.setting(PAUSED)?.and_then(|until| until.parse::<i64>().ok()).filter(|until| *until > self.database.now()))
    }

    // ---- What a user keeps

    /// Every video a user keeps.
    pub fn kept_by(&self, user_id: &str) -> Result<HashSet<String>, Broken> {
        let connection = self.database.lock();
        let mut rows = connection.prepare("SELECT video_id FROM keeps WHERE user_id = ?1")?;
        Ok(rows.query_map([user_id], |row| row.get(0))?.collect::<Result<_, _>>()?)
    }

    /// The state of every download that isn't done: "waiting", "downloading" or "failed", by video.
    pub fn unfinished(&self) -> Result<HashMap<String, &'static str>, Broken> {
        let connection = self.database.lock();
        let mut rows = connection.prepare("SELECT video_id, state FROM jobs")?;
        Ok(rows.query_map([], |row| Ok((row.get(0)?, shown(&row.get::<_, String>(1)?))))?.collect::<Result<_, _>>()?)
    }

    /// A user wants these videos on the server: [(videoID, title, channel)]. One that is
    /// there is only kept, unless `height` asks for a sharper one than was looked for; one
    /// that failed is tried again. A `height` of 0 is the server's own setting.
    pub fn keep(&self, user_id: &str, videos: &[(String, String, String)], height: u64) -> Result<(), Broken> {
        let wanted = if height == 0 { self.height()? } else { height };
        let now = self.database.now();
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        for (video_id, title, channel) in videos {
            transaction.execute("INSERT OR IGNORE INTO keeps (user_id, video_id, added_at) VALUES (?1, ?2, ?3)", params![user_id, video_id, now])?;
            if self.media.holds(video_id) {
                let asked: i64 = transaction.query_row("SELECT high_asked FROM media WHERE video_id = ?1", [video_id], |row| row.get(0)).optional()?.unwrap_or(0);
                let has_job: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE video_id = ?1)", [video_id], |row| row.get(0))?;
                if !has_job && (wanted <= EVERYWHERE || asked as u64 >= wanted) { continue; }
            }
            transaction.execute("INSERT INTO jobs (kind, queue, video_id, title, channel_title, state, created_at, height) VALUES ('download', 'youtube', ?1, ?2, ?3, 'queued', ?4, ?5)
                ON CONFLICT (kind, video_id) DO UPDATE SET state = 'queued', reason = NULL, attempts = 0, run_after = 0, needs = 0 WHERE state = 'failed'", params![video_id, title, channel, now, height as i64])?;
            transaction.execute("UPDATE jobs SET height = ?2 WHERE video_id = ?1 AND ?2 > height", params![video_id, height as i64])?;
        }
        transaction.commit()?;
        drop(connection);
        self.wake();
        Ok(())
    }

    /// A user doesn't keep these any more. What nobody keeps is deleted, unless it was
    /// put in by hand.
    pub fn let_go(&self, user_id: &str, video_ids: &[String]) -> Result<(), Broken> {
        for video_id in video_ids { self.database.lock().execute("DELETE FROM keeps WHERE user_id = ?1 AND video_id = ?2", params![user_id, video_id])?; }
        self.drop_unkept(video_ids)
    }

    fn drop_unkept(&self, video_ids: &[String]) -> Result<(), Broken> {
        for video_id in video_ids {
            let is_kept: bool = self.database.lock().query_row("SELECT EXISTS(SELECT 1 FROM keeps WHERE video_id = ?1)", [video_id], |row| row.get(0))?;
            if is_kept { continue; }
            // A worker busy with it hears so when it next says how far it is.
            self.forget_job(video_id)?;
            if !self.media.is_imported(video_id)? { self.media.remove(video_id)?; }
        }
        Ok(())
    }

    /// An admin takes a video away, whoever keeps it.
    pub fn remove(&self, video_id: &str) -> Result<bool, Broken> {
        if !self.media.remove(video_id)? { return Ok(false); }
        self.database.lock().execute("DELETE FROM keeps WHERE video_id = ?1", [video_id])?;
        self.forget_job(video_id)?;
        Ok(true)
    }

    fn forget_job(&self, video_id: &str) -> Result<(), Broken> {
        let job: Option<i64> = self.database.lock().query_row("DELETE FROM jobs WHERE video_id = ?1 RETURNING id", [video_id], |row| row.get(0)).optional()?;
        let mut state = self.state();
        state.progress.remove(video_id);
        if let Some(job) = job { clear(state.arrived.remove(&job)); }
        Ok(())
    }

    /// Every download, for the Activity screen (`core/activity.rs`): {videos: [{videoID, title, channelTitle, state, reason,
    /// step, done, total, speed, size, isKept}], used, limit, holds, nextIn}. An admin sees
    /// everyone's. `nextIn` is what is left of the pause between two videos, in milliseconds
    /// (a screen's clock may differ from this one), null outside one.
    pub fn list(&self, user_id: &str, everyone: bool) -> Result<Value, Broken> {
        let kept = self.kept_by(user_id)?;
        let (progress, not_before) = { let state = self.state(); (state.progress.clone(), state.not_before) };
        let holds = self.holds()?;
        let now = self.database.now();
        let mut next_in = None;
        let mut videos: Vec<Value> = Vec::new();
        {
            let connection = self.database.lock();
            if holds.is_null() && not_before > now {
                let waits: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE state = 'queued' AND queue = 'youtube' AND run_after <= ?1) AND NOT EXISTS(SELECT 1 FROM jobs WHERE state = 'running' AND queue = 'youtube')", [not_before], |row| row.get(0))?;
                if waits { next_in = Some(not_before - now); }
            }
            let mut jobs = connection.prepare("SELECT video_id, title, channel_title, state, reason, run_after, tool FROM jobs ORDER BY CASE state WHEN 'running' THEN 0 WHEN 'failed' THEN 2 ELSE 1 END, id")?;
            for row in jobs.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, Option<String>>(4)?)))? {
                let (video_id, title, channel, state, reason) = row?;
                if !everyone && !kept.contains(&video_id) { continue; }
                let Progress { done, total, speed, step } = progress.get(&video_id).cloned()
                    // Just given out: looking it up is what any worker does first.
                    .unwrap_or_else(|| Progress { step: (state == "running").then_some("asking"), ..Progress::default() });
                videos.push(json!({ "videoID": video_id, "title": title, "channelTitle": channel, "state": shown(&state), "reason": reason, "step": step, "done": done, "total": total, "speed": speed, "isKept": kept.contains(&video_id) }));
            }
            let mut held = connection.prepare("SELECT video_id, title, channel_title, state, is_imported, (SELECT COALESCE(SUM(size), 0) FROM artifacts WHERE video_id = media.video_id), COALESCE((SELECT MIN(width, height) FROM artifacts WHERE video_id = media.video_id AND kind = 'videoHigh'), MIN(width, height)) FROM media
                WHERE video_id NOT IN (SELECT video_id FROM jobs) ORDER BY added_at DESC, video_id")?;
            for row in held.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(4)?, json!({ "title": row.get::<_, String>(1)?, "channelTitle": row.get::<_, String>(2)?,
                "state": if row.get::<_, String>(3)? == "present" { "onServer" } else { "missing" }, "isImported": row.get::<_, bool>(4)?, "size": row.get::<_, i64>(5)?, "height": row.get::<_, i64>(6)? }))))? {
                let (video_id, _, mut video) = row?;
                if !everyone && !kept.contains(&video_id) { continue; }
                video["isKept"] = json!(kept.contains(&video_id));
                video["onServer"] = json!(video["state"] == "onServer");
                video["videoID"] = json!(video_id);
                videos.push(video);
            }
        }
        Ok(json!({ "videos": videos, "used": self.media.space()?.0, "limit": self.number(LIMIT)?.map(|limit| limit * GIGABYTE), "holds": holds, "nextIn": next_in }))
    }

    // ---- Playlists kept downloaded

    pub fn keeps_list(&self, user_id: &str, playlist_id: &str) -> Result<bool, Broken> {
        Ok(self.database.lock().query_row("SELECT EXISTS(SELECT 1 FROM keep_lists WHERE user_id = ?1 AND playlist_id = ?2)", params![user_id, playlist_id], |row| row.get(0))?)
    }

    /// Turned on, everything in the list now is asked for on the next round, and so is
    /// what comes later. Turned off, what was downloaded stays.
    pub fn set_keeps_list(&self, user_id: &str, playlist_id: &str, on: bool) -> Result<(), Broken> {
        if on { self.database.lock().execute("INSERT OR IGNORE INTO keep_lists (user_id, playlist_id, handled_until) VALUES (?1, ?2, 0)", params![user_id, playlist_id])?; }
        else { self.database.lock().execute("DELETE FROM keep_lists WHERE user_id = ?1 AND playlist_id = ?2", params![user_id, playlist_id])?; }
        Ok(())
    }

    /// A user's lists that are kept downloaded, each with how far it was seen to.
    pub fn kept_lists(&self, user_id: &str) -> Result<Vec<(String, i64)>, Broken> {
        let connection = self.database.lock();
        let mut rows = connection.prepare("SELECT playlist_id, handled_until FROM keep_lists WHERE user_id = ?1")?;
        Ok(rows.query_map([user_id], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?)
    }

    /// The quality a user chose for a playlist, or 0 for the server's own.
    pub fn list_quality(&self, user_id: &str, playlist_id: &str) -> Result<u64, Broken> {
        Ok(self.database.lock().query_row("SELECT height FROM list_quality WHERE user_id = ?1 AND playlist_id = ?2", params![user_id, playlist_id], |row| row.get::<_, i64>(0)).optional()?.unwrap_or(0) as u64)
    }

    /// False: not one that is offered.
    pub fn set_list_quality(&self, user_id: &str, playlist_id: &str, height: u64) -> Result<bool, Broken> {
        if height == 0 { self.database.lock().execute("DELETE FROM list_quality WHERE user_id = ?1 AND playlist_id = ?2", params![user_id, playlist_id])?; return Ok(true); }
        if !HEIGHTS.contains(&height) { return Ok(false); }
        self.database.lock().execute("INSERT INTO list_quality (user_id, playlist_id, height) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET height = excluded.height", params![user_id, playlist_id, height as i64])?;
        Ok(true)
    }

    /// The height a job is to bring.
    fn wanted_of(&self, job: i64) -> Result<u64, Broken> {
        let asked: i64 = self.database.lock().query_row("SELECT height FROM jobs WHERE id = ?1", [job], |row| row.get(0))?;
        if asked > 0 { Ok(asked as u64) } else { self.height() }
    }

    pub fn list_handled(&self, user_id: &str, playlist_id: &str, until: i64) -> Result<(), Broken> {
        self.database.lock().execute("UPDATE keep_lists SET handled_until = ?3 WHERE user_id = ?1 AND playlist_id = ?2", params![user_id, playlist_id, until])?;
        Ok(())
    }

    // ---- The worker's side

    /// The next job for a worker with this tool, waiting up to `patience` for one:
    /// {id, kind, videoID, height, room, high?, has?}: `high` asks for a sharper file too, up to
    /// that height, and `has` says the one every app plays is here already. `converts`: the
    /// worker said it makes that file from an imported original too (kind `convert`, with
    /// the original's `size`); one that didn't is never given that.
    pub fn claim(&self, worker: &str, tool: &str, converts: bool, patience: Duration) -> Result<Option<Value>, Broken> {
        let until = Instant::now() + patience;
        // Whatever it was doing, it isn't any more: it was started again.
        let abandoned = self.database.lock().execute("UPDATE jobs SET state = 'queued', claimed_by = NULL WHERE claimed_by = ?1 AND state = 'running'", [worker])?;
        self.state().tools.insert(worker.into(), tool.into());
        if abandoned > 0 { self.state().progress.clear(); }
        loop {
            let seen = *self.woken.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(job) = self.next(worker, tool, converts)? { return Ok(Some(job)); }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() { return Ok(None); }
            // A pause ends and a lease runs out without anyone saying so: looked at every few seconds.
            let woken = self.woken.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = self.wake.wait_timeout_while(woken, left.min(Duration::from_secs(3)), |now| *now == seen);
        }
    }

    fn next(&self, worker: &str, tool: &str, converts: bool) -> Result<Option<Value>, Broken> {
        let now = self.database.now();
        if !self.is_on()? || self.media.folder() != Folder::Ready || self.is_stopped()? { return Ok(None); }
        // YouTube's pauses hold up only what asks YouTube.
        let youtube_waits = self.paused_until()?.is_some() || now < self.state().not_before;
        let (room, height) = (self.room()?, self.height()?);
        if room < LEAST_ROOM { return Ok(None); }
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        transaction.execute("UPDATE jobs SET state = 'queued', claimed_by = NULL WHERE state = 'running' AND heartbeat_at < ?1", [now - LEASE])?;
        // YouTube changed and the tool didn't know how: a newer one may.
        transaction.execute("UPDATE jobs SET state = 'queued', reason = NULL, attempts = 0 WHERE state = 'waiting' AND tool IS NOT ?1", [tool])?;
        let busy: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE queue = 'youtube' AND state = 'running')", [], |row| row.get(0))?;
        let take = |queue: &str| transaction.query_row("UPDATE jobs SET state = 'running', reason = NULL, claimed_by = ?1, heartbeat_at = ?2, tool = ?3, attempts = attempts + 1
                WHERE id = (SELECT id FROM jobs WHERE state = 'queued' AND queue = ?5 AND run_after <= ?2 AND needs <= ?4 ORDER BY id LIMIT 1) RETURNING id, video_id, height",
                params![worker, now, tool, room as i64, queue], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))).optional();
        let found = if busy || youtube_waits { None } else { take("youtube")? };
        // An imported original to convert, beside the queue that asks YouTube.
        let converting = if found.is_none() && converts { take("local")? } else { None };
        transaction.commit()?;
        // Media asks the database too: the lock is let go first.
        drop(connection);
        if let Some((id, video_id, _)) = converting {
            let size = self.media.source(&video_id)?.map_or(0, |source| source.size);
            return Ok(Some(json!({ "id": id, "kind": "convert", "videoID": video_id, "height": EVERYWHERE, "room": room, "size": size })));
        }
        Ok(found.map(|(id, video_id, asked)| {
            let wanted = if asked > 0 { asked as u64 } else { height };
            let mut job = json!({ "id": id, "kind": "download", "videoID": video_id, "height": wanted.min(EVERYWHERE), "room": room });
            if wanted > EVERYWHERE { job["high"] = json!(wanted); job["has"] = json!(self.media.holds(&video_id)); }
            job
        }))
    }

    /// The video of a job that is still this worker's.
    fn mine(connection: &Connection, job: i64, worker: &str) -> Result<Option<String>, Broken> {
        Ok(connection.query_row("SELECT video_id FROM jobs WHERE id = ?1 AND claimed_by = ?2 AND state = 'running'", params![job, worker], |row| row.get(0)).optional()?)
    }

    /// How far a worker is, which also says it is there. False: the job isn't its any more.
    pub fn progress(&self, job: i64, worker: &str, progress: Progress) -> Result<bool, Broken> {
        let video = {
            let connection = self.database.lock();
            let video = Self::mine(&connection, job, worker)?;
            if video.is_some() { connection.execute("UPDATE jobs SET heartbeat_at = ?1 WHERE id = ?2 AND heartbeat_at <= ?1 - ?3", params![self.database.now(), job, HEARTBEAT])?; }
            video
        };
        // A screen that shows it asks every few seconds: no notice, which every app would hear.
        Ok(video.map(|video| self.state().progress.insert(video, progress)).is_some())
    }

    /// A file of a job, as it comes over the line: `length` bytes of it.
    pub fn receive(&self, job: i64, worker: &str, sent: Sent, length: u64, from: &mut dyn Read) -> Result<Outcome, Broken> {
        if Self::mine(&self.database.lock(), job, worker)?.is_none() { return Ok(Outcome::Cancelled); }
        match &sent {
            Sent::Video | Sent::High => if length > self.room()? { return Ok(Outcome::No("full")); },
            Sent::Captions { language, .. } => {
                if length > LARGEST_CAPTIONS || !is_language(language) { return Ok(Outcome::No("bad")); }
                if self.state().arrived.get(&job).is_some_and(|files| files.len() > MOST_CAPTIONS) { return Ok(Outcome::No("bad")); }
            }
        }
        let Some(root) = self.media.root().map(|root| root.to_path_buf()) else { return Ok(Outcome::No("noFolder")) };
        let path = root.join("tmp").join(format!("job-{job}-{:08x}", rand::random::<u32>()));
        let arrived = (|| -> std::io::Result<(u64, String)> {
            let (mut file, mut hash, mut buffer, mut count) = (File::create(&path)?, Sha256::new(), vec![0u8; 1024 * 1024], 0u64);
            let mut from = from.take(length);
            let mut heard = Instant::now();
            loop {
                let read = from.read(&mut buffer)?;
                if read == 0 { break; }
                hash.update(&buffer[..read]);
                file.write_all(&buffer[..read])?;
                count += read as u64;
                // Gigabytes over Wi-Fi take longer than a lease: what arrives is a sign of life.
                if heard.elapsed() > Duration::from_secs(20) { heard = Instant::now(); let _ = self.database.lock().execute("UPDATE jobs SET heartbeat_at = ?1 WHERE id = ?2 AND claimed_by = ?3", params![self.database.now(), job, worker]); }
            }
            file.sync_all()?;
            Ok((count, hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()))
        })();
        match arrived {
            Ok((count, sha256)) if count == length => {
                let mut state = self.state();
                let files = state.arrived.entry(job).or_default();
                // Sent again: the later one counts.
                if let Some(at) = files.iter().position(|file| file.kind == sent) { let _ = fs::remove_file(files.remove(at).path); }
                files.push(Arrived { path, kind: sent, sha256 });
                Ok(Outcome::Taken)
            }
            // Cut off on the way; or the disk ran full, which the next claim sees.
            other => { let _ = fs::remove_file(&path); if let Err(error) = other { eprintln!("A file of a download didn't arrive: {error}"); } Ok(Outcome::No("cutOff")) }
        }
    }

    /// All files of a job are here: they are looked at and put in the library. `said`
    /// is what the tool knows of the video, for one no library knows.
    pub fn finish(&self, job: i64, worker: &str, said: &Value) -> Result<Outcome, Broken> {
        let Some(video_id) = Self::mine(&self.database.lock(), job, worker)? else { clear(self.state().arrived.remove(&job)); return Ok(Outcome::Cancelled) };
        let files = self.state().arrived.remove(&job).unwrap_or_default();
        if self.kind_of(job)? == "convert" { return self.finish_converting(job, &video_id, files); }
        let result = self.take_in(&video_id, &files, said);
        // What was moved to its place isn't here any more; the rest is of no use.
        clear(Some(files));
        self.state().progress.remove(&video_id);
        self.state().not_before = self.database.now() + BETWEEN + i64::from(rand::random::<u16>()) % SPREAD;
        match result? {
            Ok(()) => {
                // The sharper one is looked into once it was brought, or said not to be there.
                // Anything else in its way is the job's, which goes on: the other file is here.
                match said.get("high").and_then(Value::as_str) {
                    Some("none" | "here") => self.media.set_high_asked(&video_id, self.wanted_of(job)?)?,
                    Some(reason) => { self.media.look()?; return self.fail(job, worker, reason, said.get("highNeeds").and_then(Value::as_u64).unwrap_or(0), 0); }
                    None => {}
                }
                self.database.lock().execute("DELETE FROM jobs WHERE id = ?1", [job])?; self.database.set_setting(REFUSALS, None)?; self.media.look()?; Ok(Outcome::Taken) }
            Err(word) => {
                self.database.lock().execute("UPDATE jobs SET state = 'failed', reason = 'unplayable', claimed_by = NULL WHERE id = ?1", [job])?;
                eprintln!("The download of {video_id} isn't a file every app plays: {word}");
                Ok(Outcome::No(word))
            }
        }
    }

    fn kind_of(&self, job: i64) -> Result<String, Broken> {
        Ok(self.database.lock().query_row("SELECT kind FROM jobs WHERE id = ?1", [job], |row| row.get(0)).optional()?.unwrap_or_default())
    }

    /// The file every app plays, made from an imported original. One that isn't that is
    /// refused as a download's is: it is no use to anyone.
    fn finish_converting(&self, job: i64, video_id: &str, files: Vec<Arrived>) -> Result<Outcome, Broken> {
        self.state().progress.remove(video_id);
        let result = match files.iter().find(|file| file.kind == Sent::Video) {
            None => Err("noVideo"),
            Some(video) => match rules::inspect(&mut File::open(&video.path).map_err(failed)?) {
                Ok(film) => { self.media.keep_derived(&video.path, video_id, &film, video.sha256.clone())?; Ok(()) }
                Err(word) => Err(word),
            },
        };
        clear(Some(files));
        match result {
            Ok(()) => { self.database.lock().execute("DELETE FROM jobs WHERE id = ?1", [job])?; self.media.look()?; Ok(Outcome::Taken) }
            Err(word) => {
                self.database.lock().execute("UPDATE jobs SET state = 'failed', reason = 'unplayable', claimed_by = NULL WHERE id = ?1", [job])?;
                eprintln!("The converted file of {video_id} isn't one every app plays: {word}");
                Ok(Outcome::No(word))
            }
        }
    }

    /// The original a worker converts, while the job is its own.
    pub fn source(&self, job: i64, worker: &str) -> Result<Option<crate::media::Artifact>, Broken> {
        let Some(video_id) = Self::mine(&self.database.lock(), job, worker)? else { return Ok(None) };
        if self.kind_of(job)? != "convert" { return Ok(None); }
        self.media.source(&video_id)
    }

    fn take_in(&self, video_id: &str, files: &[Arrived], said: &Value) -> Result<Result<(), &'static str>, Broken> {
        let high = match files.iter().find(|file| file.kind == Sent::High) {
            Some(file) => match rules::inspect_sharp(&mut File::open(&file.path).map_err(failed)?) { Ok((film, codecs)) => Some((file, film, codecs)),
                // The one every app plays is worth keeping without it.
                Err(word) => { eprintln!("The sharper file of {video_id} can't be used: {word}"); None } },
            None => None,
        };
        let keep_high = || -> Result<(), Broken> { if let Some((file, film, codecs)) = &high { self.media.keep_high(&file.path, video_id, film, codecs)?; } Ok(()) };
        let Some(video) = files.iter().find(|file| file.kind == Sent::Video) else {
            // Only the sharper one was asked for, or YouTube has none: the other is here.
            if !self.media.holds(video_id) { return Ok(Err("noVideo")); }
            keep_high()?;
            return Ok(Ok(()));
        };
        let film = match rules::inspect(&mut File::open(&video.path).map_err(failed)?) { Ok(film) => film, Err(word) => return Ok(Err(word)) };
        let text = |name: &str| said.get(name).and_then(Value::as_str).unwrap_or("").chars().take(500).collect::<String>();
        let published = said.get("publishedAt").and_then(Value::as_i64).filter(|at| *at > 0);
        let told = Details { title: text("title"), channel_id: Some(text("channelID")).filter(|id| is_channel_id(id)), channel_title: text("channelTitle"), published_at: published };
        // What the library says comes first; a gap in it is filled with what the tool says.
        let details = match self.database.details_of(video_id)? {
            Some(known) => Details { title: known.title, channel_id: known.channel_id.or(told.channel_id), channel_title: if known.channel_title.is_empty() { told.channel_title } else { known.channel_title }, published_at: known.published_at.or(told.published_at) },
            None => told,
        };
        self.media.keep_film(&video.path, video_id, &details, &film, false, Some(video.sha256.clone()))?;
        keep_high()?;
        for file in files {
            let Sent::Captions { language, is_generated } = &file.kind else { continue };
            // Both an uploader's captions and YouTube's own may be in one language.
            let ending = if *is_generated { format!(".{language}.auto.json3") } else { format!(".{language}.json3") };
            let beside = Beside { kind: "captions", media_type: "application/json", language: Some(language), is_generated: *is_generated, ending };
            if let Err(error) = self.media.keep_beside(&file.path, video_id, &beside) { eprintln!("Captions of {video_id} couldn't be kept: {}", error.0); }
        }
        Ok(Ok(()))
    }

    /// A job that wasn't done, and why:
    /// - `busy`: YouTube turned the worker away. The whole queue stops, longer each time.
    /// - `update`: the tool can't read YouTube any more. Tried again with a newer one.
    /// - `full`: `needs` bytes is more than there is room for. Waits for room.
    /// - `later`: not out yet, or live now. `offline`, `workerDisk`: the worker's trouble.
    /// - `gone`, `signIn`, `members`, `noFormat`: it can't be had.
    /// - anything else: tried a few times, then left.
    pub fn fail(&self, job: i64, worker: &str, reason: &str, needs: u64, retry_after: i64) -> Result<Outcome, Broken> {
        let now = self.database.now();
        // Only a refusal by YouTube stops the queue that asks it.
        let pauses = {
            let connection = self.database.lock();
            let Some(video_id) = Self::mine(&connection, job, worker)? else { return Ok(Outcome::Cancelled) };
            let (attempts, queue): (i64, String) = connection.query_row("SELECT attempts, queue FROM jobs WHERE id = ?1", [job], |row| Ok((row.get(0)?, row.get(1)?)))?;
            // A conversion that can't be done (an original nothing reads) isn't tried again;
            // YouTube's words never come from one.
            let reason = if queue == "local" && !matches!(reason, "full" | "workerDisk" | "unplayable") { "tool" } else { reason };
            // (state, the reason as kept, when again, whether this counts as a try)
            let (state, reason, again, counts) = match reason {
                "busy" => ("queued", "busy", 0, false),
                "update" => ("waiting", "update", 0, false),
                "full" => ("queued", "full", 0, false),
                "later" => ("queued", "later", 6 * HOUR, false),
                "offline" => ("queued", "offline", 10 * MINUTE, false),
                "workerDisk" => ("queued", "workerDisk", HOUR, false),
                "gone" => ("failed", "gone", 0, true),
                "signIn" => ("failed", "signIn", 0, true),
                "members" => ("failed", "members", 0, true),
                "noFormat" => ("failed", "noFormat", 0, true),
                "unplayable" => ("failed", "unplayable", 0, true),
                _ if attempts < MOST_ATTEMPTS => ("queued", "tool", attempts * 30 * MINUTE, true),
                _ => ("failed", "tool", 0, true),
            };
            connection.execute("UPDATE jobs SET state = ?2, reason = ?3, run_after = ?4, needs = ?5, claimed_by = NULL, attempts = attempts - ?6 WHERE id = ?1",
                params![job, state, reason, if again > 0 { now + again } else { 0 }, if reason == "full" { needs.min(i64::MAX as u64) as i64 } else { 0 }, i64::from(!counts)])?;
            let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            state.progress.remove(&video_id);
            if queue == "youtube" { state.not_before = now + BETWEEN; }
            clear(state.arrived.remove(&job));
            reason == "busy"
        };
        if pauses {
            let refusals = self.database.setting(REFUSALS)?.and_then(|count| count.parse::<usize>().ok()).unwrap_or(0);
            let pause = BUSY_PAUSES[refusals.min(BUSY_PAUSES.len() - 1)].max(retry_after.clamp(0, 48 * 3600) * 1000);
            self.database.set_setting(PAUSED, Some(&(now + pause).to_string()))?;
            self.database.set_setting(REFUSALS, Some(&(refusals.min(BUSY_PAUSES.len()) + 1).to_string()))?;
        }
        Ok(Outcome::Taken)
    }
}

/// A job's state as the screens know it.
fn shown(state: &str) -> &'static str { match state { "running" => "downloading", "failed" => "failed", _ => "waiting" } }

fn clear(files: Option<Vec<Arrived>>) { for file in files.unwrap_or_default() { let _ = fs::remove_file(file.path); } }
