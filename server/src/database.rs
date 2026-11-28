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

use rusqlite::{Connection, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::library::model::{Data, Device, VERSION};
use crate::library::remote::{Clock, UserLibrary};

/// Each step takes the file from one version to the next; a file is never edited
/// by hand, and a step, once released, is never changed.
const MIGRATIONS: [&str; 1] = ["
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
"];

/// A library's rows as last written: (position, body) by (kind, id).
type Rows = HashMap<(&'static str, String), (i64, String)>;

pub struct Database {
    pub(crate) connection: Mutex<Connection>,
    pub(crate) clock: Clock,
    /// Per user: what is in the file now, as (position, body) by (kind, id).
    written: Mutex<HashMap<String, Rows>>,
    pub(crate) throttle: Mutex<crate::accounts::Throttle>,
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
        Ok(Database { connection: Mutex::new(connection), clock, written: Mutex::new(HashMap::new()), throttle: Mutex::new(Default::default()) })
    }

    pub(crate) fn now(&self) -> i64 { (self.clock)() }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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
        {
            let mut upsert = transaction.prepare("INSERT INTO records (user_id, kind, id, position, body) VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT (user_id, kind, id) DO UPDATE SET body = excluded.body")?;
            for (key, body) in current {
                // The same thing twice (it shouldn't be): the first one stands.
                if after.contains_key(&key) { continue; }
                let position = match known.get(&key) {
                    Some((position, old)) if *old == body => { after.insert(key, (*position, body)); continue; }
                    Some((position, _)) => *position,
                    None => { next_position += 1; next_position - 1 }
                };
                upsert.execute(params![user_id, key.0, key.1, position, body])?;
                changed += 1;
                after.insert(key, (position, body));
            }
            let mut delete = transaction.prepare("DELETE FROM records WHERE user_id = ?1 AND kind = ?2 AND id = ?3")?;
            for key in known.keys().filter(|key| !after.contains_key(*key)) {
                delete.execute(params![user_id, key.0, key.1])?;
                changed += 1;
            }
            // A device that was revoked meanwhile has no row any more: nothing is written for it.
            let mut state = transaction.prepare("UPDATE devices SET state = ?1 WHERE id = ?2 AND user_id = ?3 AND state <> ?1")?;
            for (id, device) in &library.devices { changed += state.execute(params![body(device), id, user_id])?; }
        }
        transaction.commit()?;
        *known = after;
        Ok(changed)
    }

    /// Forgets what is known of a user's rows, when their library is closed.
    pub fn forget(&self, user_id: &str) { self.written.lock().unwrap().remove(user_id); }

    /// A copy of the whole file, safe to take while the server runs.
    pub fn backup_to(&self, file: &Path) -> Result<(), Broken> {
        self.lock().execute("VACUUM INTO ?1", params![file.to_string_lossy()])?;
        Ok(())
    }
}
