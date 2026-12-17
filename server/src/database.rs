//! Everything the server keeps: one SQLite file. Who may come in (users, their
//! devices, links waiting to be approved) and each user's library.
//!
//! Why SQLite: it is one file on a dataset, so a snapshot of the dataset is a
//! backup, and it survives a power cut mid-write (journal in WAL mode).
//!
//! A library is kept as one row per thing (a profile, a channel, a video, a
//! playlist, a playlist's item), each holding that thing as JSON in the shape the
//! library uses in memory. Saving compares every thing with what was last written
//! and writes only what differs, so marking one video watched writes one row, and
//! nothing has to remember what it touched.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use rusqlite::{Connection, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::library::model::{Data, Device, VERSION};
use crate::library::remote::{Clock, UserLibrary};

/// Each step takes the file from one version to the next; a file is never edited
/// by hand, and a step, once released, is never changed.
pub(crate) const MIGRATIONS: [&str; 6] = ["
    CREATE TABLE users (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        -- The name as people mean it (case and accents ignored): no two alike.
        name_key TEXT NOT NULL UNIQUE,
        is_admin INTEGER NOT NULL,
        is_disabled INTEGER NOT NULL DEFAULT 0,
        -- How the password is checked; never the password.
        password TEXT,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        -- 'browser': signed in with a password, ends when unused. 'app': linked, lasts until revoked.
        kind TEXT NOT NULL,
        -- A hash of the key the device holds; the key itself is nowhere here.
        key_hash TEXT NOT NULL UNIQUE,
        created_at INTEGER NOT NULL,
        last_seen_at INTEGER NOT NULL,
        -- The device's own place in the library: open profile, filters, quality.
        state TEXT NOT NULL DEFAULT '{}'
    );
    CREATE TABLE links (
        -- A hash of what the waiting device holds to collect its key.
        secret_hash TEXT PRIMARY KEY,
        -- What a person reads off the screen or scans.
        code TEXT NOT NULL UNIQUE,
        device_name TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        approved_by TEXT REFERENCES users(id) ON DELETE CASCADE
    );
    CREATE TABLE records (
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        id TEXT NOT NULL,
        -- Keeps things in the order they were added.
        position INTEGER NOT NULL,
        body TEXT NOT NULL,
        PRIMARY KEY (user_id, kind, id)
    ) WITHOUT ROWID;
", "
    -- A mirroring app (the iOS app) asks what changed since the last number it saw.
    -- Every save that touches a library's rows takes the next number; each row
    -- carries the number of its last write.
    ALTER TABLE records ADD COLUMN seq INTEGER NOT NULL DEFAULT 0;
    -- A deleted row leaves its key and number behind, so a mirror hears it went.
    CREATE TABLE tombstones (
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        id TEXT NOT NULL,
        seq INTEGER NOT NULL,
        deleted_at INTEGER NOT NULL,
        PRIMARY KEY (user_id, kind, id)
    ) WITHOUT ROWID;
    -- The last number handed out, so the next run starts above it.
    CREATE TABLE counters (name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
", "
    -- What an admin chose for the server itself, not for a library: a row only for
    -- what was changed from how it comes.
    CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
", "
    -- Videos kept as files (media.rs), one copy for the whole house: beside the
    -- libraries, never inside them, so nothing here makes a library look changed.
    CREATE TABLE media (
        video_id TEXT PRIMARY KEY,
        -- 'present', or 'missing': its file went away without the server's doing.
        state TEXT NOT NULL,
        title TEXT NOT NULL,
        channel_title TEXT NOT NULL,
        duration REAL NOT NULL,
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        -- Put in the import folder by hand: kept until an admin removes it.
        is_imported INTEGER NOT NULL DEFAULT 0,
        added_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    -- Every file there is of a video.
    CREATE TABLE artifacts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        video_id TEXT NOT NULL REFERENCES media(video_id) ON DELETE CASCADE,
        -- 'video', 'thumbnail', 'captions'; more kinds come without a new table.
        kind TEXT NOT NULL,
        -- 'original': as it came. 'derived': made from one, and can be made again.
        role TEXT NOT NULL,
        media_type TEXT NOT NULL,
        -- For captions: the language, and whether YouTube wrote them by ear.
        language TEXT,
        is_generated INTEGER NOT NULL DEFAULT 0,
        -- Inside the media folder, never an address outside it.
        path TEXT NOT NULL UNIQUE,
        size INTEGER NOT NULL,
        sha256 TEXT NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE INDEX artifacts_of ON artifacts (video_id, kind);
", "
    -- Download to Server (downloads.rs). Which user keeps which video: its files go
    -- when nobody does any more.
    CREATE TABLE keeps (
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        video_id TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        PRIMARY KEY (user_id, video_id)
    ) WITHOUT ROWID;
    -- The playlists whose new videos are downloaded too. What was put in a list up to
    -- `handled_until` has been asked for already, so a video taken off the server by
    -- hand doesn't come back.
    CREATE TABLE keep_lists (
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        playlist_id TEXT NOT NULL,
        handled_until INTEGER NOT NULL,
        PRIMARY KEY (user_id, playlist_id)
    ) WITHOUT ROWID;
    -- Work for a worker, taken away once it is done.
    CREATE TABLE jobs (
        -- Never used twice, so a worker that comes back late can't finish another job.
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL,
        -- What it needs to itself: everything that asks YouTube is one queue.
        queue TEXT NOT NULL,
        video_id TEXT NOT NULL,
        title TEXT NOT NULL,
        channel_title TEXT NOT NULL,
        -- 'queued', 'running', 'waiting' (for a newer tool) or 'failed'.
        state TEXT NOT NULL,
        -- Why it isn't done yet, as a word.
        reason TEXT,
        attempts INTEGER NOT NULL DEFAULT 0,
        run_after INTEGER NOT NULL DEFAULT 0,
        -- The room it turned out to need, when there was too little.
        needs INTEGER NOT NULL DEFAULT 0,
        claimed_by TEXT,
        heartbeat_at INTEGER,
        -- The tool that tried it last, with its version.
        tool TEXT,
        created_at INTEGER NOT NULL,
        UNIQUE (kind, video_id)
    );
    ALTER TABLE users ADD COLUMN may_download INTEGER NOT NULL DEFAULT 0;
    UPDATE users SET may_download = 1 WHERE is_admin = 1;
    -- What asks to be let in: 'app', or 'worker', which only an admin lets in.
    ALTER TABLE links ADD COLUMN kind TEXT NOT NULL DEFAULT 'app';
", "
    -- A sharper file beside the one every app plays ('videoHigh'): what it is, so an app
    -- can tell whether it plays it. Null for everything else.
    ALTER TABLE artifacts ADD COLUMN width INTEGER;
    ALTER TABLE artifacts ADD COLUMN height INTEGER;
    ALTER TABLE artifacts ADD COLUMN codecs TEXT;
    -- Up to which height a sharper one was looked for: what YouTube doesn't have isn't
    -- asked for again.
    ALTER TABLE media ADD COLUMN high_asked INTEGER NOT NULL DEFAULT 0;
    -- The height someone asked for; 0 is the server's own setting.
    ALTER TABLE jobs ADD COLUMN height INTEGER NOT NULL DEFAULT 0;
    -- The quality a user chose for one playlist.
    CREATE TABLE list_quality (
        user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        playlist_id TEXT NOT NULL,
        height INTEGER NOT NULL,
        PRIMARY KEY (user_id, playlist_id)
    ) WITHOUT ROWID;
"];

/// A library's rows as last written: (position, body) by (kind, id).
type Rows = HashMap<(&'static str, String), (i64, String)>;

pub struct Database {
    pub(crate) connection: Mutex<Connection>,
    pub(crate) clock: Clock,
    /// Per user: what is in the file now, as (position, body) by (kind, id).
    written: Mutex<HashMap<String, Rows>>,
    pub(crate) throttle: Mutex<crate::accounts::Throttle>,
    /// The last change number handed out (all users share one counter).
    seq: AtomicI64,
    /// A mirror that last saw a number below this has missed something (a restart,
    /// tombstones gone) and is sent everything again.
    floor: AtomicI64,
}

/// How long a deleted row's tombstone is kept within one run of the server.
pub const TOMBSTONE_LIFETIME: i64 = 30 * 24 * 60 * 60 * 1000;

/// A page of a library's rows changed since a number: see `Database::records`.
#[derive(Debug, PartialEq)]
pub struct Changes {
    /// Everything is in `records` (over all pages): the mirror replaces what it has.
    pub reset: bool,
    /// The number this answer brings the mirror up to, once every page is read.
    pub seq: i64,
    /// (kind, id, body) in the order the rows were first written.
    pub records: Vec<(String, String, String)>,
    /// (kind, id) of rows deleted since; only on the first page.
    pub deleted: Vec<(String, String)>,
    /// More pages: ask again with `upto: seq` and `after: this`.
    pub after: Option<i64>,
}

#[derive(Debug)]
pub struct Broken(pub String);

impl From<rusqlite::Error> for Broken {
    fn from(error: rusqlite::Error) -> Self { Broken(error.to_string()) }
}

impl Database {
    /// Opens the file, creating or upgrading it. `None` keeps everything in memory,
    /// for trying things out and for tests.
    pub fn open(file: Option<&Path>, clock: Clock) -> Result<Database, Broken> {
        let mut connection = match file { Some(file) => Connection::open(file)?, None => Connection::open_in_memory()? };
        // WAL: readers never wait for a writer, and a crash mid-write loses at most
        // that write. NORMAL: safe against a crash of the program; a power cut can
        // lose the last moments, never corrupt the file.
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.busy_timeout(std::time::Duration::from_secs(10))?;
        let version = connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? as usize;
        if version > MIGRATIONS.len() { return Err(Broken("This library was written by a newer RSSTube server.".into())); }
        for (step, migration) in MIGRATIONS.iter().enumerate().skip(version) {
            let transaction = connection.transaction()?;
            transaction.execute_batch(migration)?;
            transaction.pragma_update(None, "user_version", step as i64 + 1)?;
            transaction.commit()?;
        }
        // Change numbers start above anything an earlier run handed out, and above
        // the time in milliseconds: a file put back from a snapshot has an older
        // counter, and a mirror that saw numbers from after the snapshot would miss
        // what the snapshot undid. Starting from the clock, any number from an
        // earlier run is below this run's floor, so every mirror is sent everything
        // once after a restart. Numbers stay far below 2^53, exact in JSON.
        let last: i64 = connection.query_row("SELECT COALESCE((SELECT value FROM counters WHERE name = 'seq'), 0)", [], |row| row.get(0))?;
        let start = (last + 1).max(clock());
        // Tombstones from an earlier run can't be needed: every mirror starts over.
        connection.execute("DELETE FROM tombstones", [])?;
        Ok(Database { connection: Mutex::new(connection), clock, written: Mutex::new(HashMap::new()), throttle: Mutex::new(Default::default()),
            seq: AtomicI64::new(start), floor: AtomicI64::new(start) })
    }

    pub(crate) fn now(&self) -> i64 { (self.clock)() }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---- The server's own settings

    pub fn setting(&self, name: &str) -> Result<Option<String>, Broken> {
        use rusqlite::OptionalExtension;
        Ok(self.lock().query_row("SELECT value FROM settings WHERE name = ?1", [name], |row| row.get(0)).optional()?)
    }

    /// `None` puts it back to how it comes.
    pub fn set_setting(&self, name: &str, value: Option<&str>) -> Result<(), Broken> {
        match value {
            Some(value) => self.lock().execute("INSERT INTO settings (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = excluded.value", params![name, value])?,
            None => self.lock().execute("DELETE FROM settings WHERE name = ?1", [name])?,
        };
        Ok(())
    }

    // ---- Libraries

    /// A user's library and their devices' states. A user who has none yet gets an
    /// empty one (not written until something changes).
    pub fn load_library(&self, user_id: &str) -> Result<UserLibrary, Broken> {
        let connection = self.lock();
        let mut known = HashMap::new();
        let mut data = Data { version: VERSION, profiles: vec![], channels: vec![], videos: vec![], playlists: vec![], items: vec![] };
        {
            let mut rows = connection.prepare("SELECT kind, id, position, body FROM records WHERE user_id = ?1 ORDER BY position")?;
            let mut rows = rows.query(params![user_id])?;
            while let Some(row) = rows.next()? {
                let (kind, id, position, body): (String, String, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
                // A row that can't be read is left where it is, not loaded and not
                // deleted: a newer server may have written it.
                fn read<T: DeserializeOwned>(body: &str, into: &mut Vec<T>) -> bool { serde_json::from_str(body).map(|thing| into.push(thing)).is_ok() }
                let (kind, read) = match kind.as_str() {
                    "profile" => ("profile", read(&body, &mut data.profiles)),
                    "channel" => ("channel", read(&body, &mut data.channels)),
                    "video" => ("video", read(&body, &mut data.videos)),
                    "playlist" => ("playlist", read(&body, &mut data.playlists)),
                    "item" => ("item", read(&body, &mut data.items)),
                    _ => continue,
                };
                if read { known.insert((kind, id), (position, body)); }
            }
        }
        if data.profiles.is_empty() { data = Data::empty(self.now()); }
        let mut devices = HashMap::new();
        let mut rows = connection.prepare("SELECT id, state FROM devices WHERE user_id = ?1")?;
        let mut rows = rows.query(params![user_id])?;
        while let Some(row) = rows.next()? {
            let (id, state): (String, String) = (row.get(0)?, row.get(1)?);
            devices.insert(id, serde_json::from_str::<Device>(&state).unwrap_or_default());
        }
        self.written.lock().unwrap().insert(user_id.to_string(), known);
        Ok(UserLibrary { data, devices })
    }

    /// What anyone's library says of a video, for naming its files: the row with a
    /// real date before one whose date was estimated or is missing.
    pub fn details_of(&self, video_id: &str) -> Result<Option<crate::core::media::Details>, Broken> {
        use crate::library::model::{Channel, Video};
        let connection = self.lock();
        let mut rows = connection.prepare("SELECT user_id, body FROM records WHERE kind = 'video' AND substr(id, -11) = ?1")?;
        let found = rows.query_map([video_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
        let read = found.iter().filter_map(|(user, body)| Some((user, serde_json::from_str::<Video>(body).ok()?)));
        let Some((user, video)) = read.max_by_key(|(_, video)| (video.published_at.is_some(), !video.is_approximate, video.channel_id.is_some())) else { return Ok(None) };
        let mut channel_title = video.author_name.clone().unwrap_or_default();
        if let Some(channel_id) = &video.channel_id {
            let mut rows = connection.prepare("SELECT body FROM records WHERE user_id = ?1 AND kind = 'channel' AND id = ?2")?;
            let body: Option<String> = rows.query_map(params![user, format!("{}|{channel_id}", video.profile_id)], |row| row.get(0))?.next().transpose()?;
            if let Some(channel) = body.and_then(|body| serde_json::from_str::<Channel>(&body).ok()) { channel_title = channel.title; }
        }
        Ok(Some(crate::core::media::Details { title: video.title, channel_id: video.channel_id.or(video.author_channel_id), channel_title, published_at: video.published_at.filter(|at| *at != 0) }))
    }

    /// Writes what differs from the file, in one transaction: all of it or none.
    /// Returns how many rows that was.
    pub fn save_library(&self, user_id: &str, library: &UserLibrary) -> Result<usize, Broken> {
        fn body<T: Serialize>(thing: &T) -> String { serde_json::to_string(thing).expect("a library record") }
        let data = &library.data;
        let mut current: Vec<((&'static str, String), String)> = Vec::with_capacity(data.videos.len() + data.channels.len() + data.items.len() + 16);
        current.extend(data.profiles.iter().map(|profile| (("profile", profile.id.clone()), body(profile))));
        current.extend(data.channels.iter().map(|channel| (("channel", format!("{}|{}", channel.profile_id, channel.channel_id)), body(channel))));
        current.extend(data.videos.iter().map(|video| (("video", format!("{}|{}", video.profile_id, video.video_id)), body(video))));
        current.extend(data.playlists.iter().map(|playlist| (("playlist", playlist.id.clone()), body(playlist))));
        current.extend(data.items.iter().map(|item| (("item", format!("{}|{}", item.playlist_id, item.video_id)), body(item))));

        let mut written = self.written.lock().unwrap();
        let known = written.entry(user_id.to_string()).or_default();
        let mut connection = self.lock();
        // The user may have been deleted while their library was open: nothing to save to.
        let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1)", params![user_id], |row| row.get(0))?;
        if !exists { known.clear(); return Ok(0); }
        let transaction = connection.transaction()?;
        let mut changed = 0;
        let mut next_position = known.values().map(|(position, _)| *position).max().unwrap_or(0) + 1;
        let mut after: Rows = HashMap::with_capacity(current.len());
        // One number for everything this save writes, taken only if it writes a row.
        // Saves take turns (the `written` lock), so numbers are written in order.
        let mut seq = None;
        let mut take_seq = || *seq.get_or_insert_with(|| self.seq.fetch_add(1, Ordering::SeqCst) + 1);
        let now = self.now();
        {
            let mut upsert = transaction.prepare("INSERT INTO records (user_id, kind, id, position, body, seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT (user_id, kind, id) DO UPDATE SET body = excluded.body, seq = excluded.seq")?;
            let mut revive = transaction.prepare("DELETE FROM tombstones WHERE user_id = ?1 AND kind = ?2 AND id = ?3")?;
            for (key, body) in current {
                // The same thing twice (it shouldn't be): the first one stands.
                if after.contains_key(&key) { continue; }
                let position = match known.get(&key) {
                    Some((position, old)) if *old == body => { after.insert(key, (*position, body)); continue; }
                    Some((position, _)) => *position,
                    None => { next_position += 1; next_position - 1 }
                };
                let number = take_seq();
                upsert.execute(params![user_id, key.0, key.1, position, body, number])?;
                // Back after being deleted: no longer gone.
                if !known.contains_key(&key) { revive.execute(params![user_id, key.0, key.1])?; }
                changed += 1;
                after.insert(key, (position, body));
            }
            let mut delete = transaction.prepare("DELETE FROM records WHERE user_id = ?1 AND kind = ?2 AND id = ?3")?;
            let mut bury = transaction.prepare("INSERT INTO tombstones (user_id, kind, id, seq, deleted_at) VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT (user_id, kind, id) DO UPDATE SET seq = excluded.seq, deleted_at = excluded.deleted_at")?;
            for key in known.keys().filter(|key| !after.contains_key(*key)) {
                delete.execute(params![user_id, key.0, key.1])?;
                bury.execute(params![user_id, key.0, key.1, take_seq(), now])?;
                changed += 1;
            }
            if let Some(number) = seq {
                transaction.execute("INSERT INTO counters (name, value) VALUES ('seq', ?1) ON CONFLICT (name) DO UPDATE SET value = excluded.value", params![number])?;
            }
            // A device that was revoked meanwhile has no row any more: nothing is written for it.
            let mut state = transaction.prepare("UPDATE devices SET state = ?1 WHERE id = ?2 AND user_id = ?3 AND state <> ?1")?;
            for (id, device) in &library.devices { changed += state.execute(params![body(device), id, user_id])?; }
        }
        transaction.commit()?;
        *known = after;
        Ok(changed)
    }

    /// A page of what changed in a user's library after number `since`, as written
    /// (save first for what is only in memory). `since` 0, or one this run can't
    /// answer for (from before a restart, before tombstones were let go, or from
    /// the future), is answered with everything: `reset`. A later page passes the
    /// first page's `seq` as `upto` and the last page's `after`; a page is at most
    /// `limit` rows. `None` when `upto` isn't one this run handed out: start over.
    pub fn records(&self, user_id: &str, since: i64, upto: Option<i64>, after: Option<i64>, limit: usize) -> Result<Option<Changes>, Broken> {
        let connection = self.lock();
        // Read under the lock: every number up to here is committed.
        let (current, floor) = (self.seq.load(Ordering::SeqCst), self.floor.load(Ordering::SeqCst));
        if upto.is_some_and(|upto| upto < floor || upto > current) { return Ok(None); }
        let upto = upto.unwrap_or(current);
        let reset = since <= 0 || since < floor || since > upto;
        let lower = if reset { i64::MIN } else { since };
        let mut records = Vec::new();
        let mut last_position = None;
        {
            let mut rows = connection.prepare("SELECT position, kind, id, body FROM records
                WHERE user_id = ?1 AND seq > ?2 AND seq <= ?3 AND position > ?4 ORDER BY position LIMIT ?5")?;
            let mut rows = rows.query(params![user_id, lower, upto, after.unwrap_or(i64::MIN), limit as i64 + 1])?;
            while let Some(row) = rows.next()? {
                if records.len() == limit { break; }
                last_position = Some(row.get::<_, i64>(0)?);
                records.push((row.get(1)?, row.get(2)?, row.get(3)?));
            }
        }
        let more = records.len() == limit && {
            let mut rest = connection.prepare("SELECT EXISTS(SELECT 1 FROM records WHERE user_id = ?1 AND seq > ?2 AND seq <= ?3 AND position > ?4)")?;
            rest.query_row(params![user_id, lower, upto, last_position.unwrap_or(i64::MAX)], |row| row.get::<_, bool>(0))?
        };
        let mut deleted = Vec::new();
        // A reset replaces everything, so it needs no deletions; a later page has had them.
        if !reset && after.is_none() {
            let mut rows = connection.prepare("SELECT kind, id FROM tombstones WHERE user_id = ?1 AND seq > ?2 AND seq <= ?3 ORDER BY seq")?;
            let mut rows = rows.query(params![user_id, since, upto])?;
            while let Some(row) = rows.next()? { deleted.push((row.get(0)?, row.get(1)?)); }
        }
        Ok(Some(Changes { reset, seq: upto, records, deleted, after: if more { last_position } else { None } }))
    }

    /// Lets go of tombstones older than `TOMBSTONE_LIFETIME`. A mirror that last
    /// looked before the newest of them is sent everything next time.
    pub fn prune_tombstones(&self) -> Result<usize, Broken> {
        let connection = self.lock();
        let before = self.now() - TOMBSTONE_LIFETIME;
        let newest: Option<i64> = connection.query_row("SELECT MAX(seq) FROM tombstones WHERE deleted_at < ?1", params![before], |row| row.get(0))?;
        let Some(newest) = newest else { return Ok(0) };
        let pruned = connection.execute("DELETE FROM tombstones WHERE deleted_at < ?1", params![before])?;
        self.floor.fetch_max(newest, Ordering::SeqCst);
        Ok(pruned)
    }

    /// Forgets what is known of a user's rows, when their library is closed.
    pub fn forget(&self, user_id: &str) { self.written.lock().unwrap().remove(user_id); }

    /// A copy of the whole file, safe to take while the server runs.
    pub fn backup_to(&self, file: &Path) -> Result<(), Broken> {
        self.lock().execute("VACUUM INTO ?1", params![file.to_string_lossy()])?;
        Ok(())
    }
}
