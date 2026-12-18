//! Videos kept as files on a home server: one copy for the whole house.
//!
//! The folder (`--media`) is its own setting, so it can be another disk or dataset:
//!
//!   .rsstube-media            says the folder is there: without it nothing is touched
//!   library/Channel [ID]/…    originals and what lies beside them, for people and other players
//!   derived/<videoID>/<kind>/ made from an original, and can be made again
//!   import/                   files put here by hand are taken in
//!   tmp/                      what is still arriving
//!
//! - Every file is a row in the database, and only rows are served. A name on the
//!   disk is never trusted beyond the video ID in its brackets, and never rewritten.
//! - A disk that isn't mounted looks like an empty folder. The marker tells them
//!   apart: while it is missing nothing is scanned, cleaned or called gone.
//! - A file that went away marks its video missing and deletes nothing; it comes
//!   back when the file does.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;

use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::core::media::{self as rules, Details, Film};
use crate::core::rules::transcript;
use crate::database::{Broken, Database};
use crate::youtube::{Failure, YouTube};

const MARKER: &str = ".rsstube-media";
/// The settings table's name for "this folder was set up once": from then on a
/// missing marker means a missing disk, not a new folder.
const SET_UP: &str = "mediaSetUp";
const HOUR: i64 = 60 * 60 * 1000;
/// A picture that YouTube didn't give is asked for again after this long.
const THUMBNAIL_AGAIN: i64 = 6 * HOUR;
/// A link to one file ends by itself: long enough for a long film with pauses.
pub const LINK_LIFETIME: i64 = 12 * HOUR;
const MAX_LINKS: usize = 2000;
const LARGEST_CAPTIONS: u64 = 20 * 1024 * 1024;

/// Whether the folder can be used now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Folder {
    /// No folder was named: this server keeps no videos.
    None,
    Ready,
    /// It was set up once and isn't there now: an unmounted disk.
    Missing,
    /// It can't be written to.
    Refused,
}

impl Folder {
    pub fn as_str(self) -> &'static str { match self { Folder::None => "none", Folder::Ready => "ready", Folder::Missing => "missing", Folder::Refused => "refused" } }
}

/// The sharper file's kind, and how its name ends.
const HIGH: &str = "videoHigh";
const HIGH_ENDING: &str = ".high.mp4";
/// An imported original that not every app plays (another codec, another container): kept
/// as it came, in library/, while a worker makes the file every app plays from it, into
/// derived/ (`keep_derived`). One already sharp and in an MP4 is served as the sharper file.
pub const SOURCE: &str = "source";
/// What a video put in import/ may come in, by how its name ends, and what it is served as.
const FILM_TYPES: [(&str, &str); 5] = [(".mp4", "video/mp4"), (".m4v", "video/mp4"), (".mov", "video/quicktime"), (".mkv", "video/x-matroska"), (".webm", "video/webm")];

/// A file as it is served.
#[derive(Debug, Clone, PartialEq)]
pub struct Artifact { pub id: i64, pub video_id: String, pub kind: String, pub media_type: String, pub path: PathBuf, pub size: u64, pub sha256: String }

/// A file to be put beside an original.
pub struct Beside<'a> { pub kind: &'a str, pub media_type: &'a str, pub language: Option<&'a str>, pub is_generated: bool, pub ending: String }

struct Link { artifact: i64, user_id: String, device_id: String, ends_at: i64 }

pub struct Media {
    pub(crate) database: Arc<Database>,
    youtube: Arc<dyn YouTube>,
    root: Option<PathBuf>,
    /// The videos that can be played from here now. Empty while the folder is away.
    held: RwLock<HashSet<String>>,
    folder: RwLock<Folder>,
    links: Mutex<HashMap<String, Link>>,
    /// Held while files are taken in, checked or removed: one hand at a time.
    tending: Mutex<Tending>,
    /// Why a file in import/ wasn't taken in, by its name.
    refused: Mutex<HashMap<String, &'static str>>,
}

#[derive(Default)]
struct Tending {
    /// Files in import/ as last seen: one that still grows isn't taken.
    seen: HashMap<PathBuf, (u64, Option<SystemTime>)>,
    /// tmp/ was emptied since the server started.
    cleaned: bool,
    checked_at: Option<i64>,
    thumbnails_tried: HashMap<String, i64>,
}

fn io_failed(error: io::Error) -> Broken { Broken(error.to_string()) }

fn checksum(path: &Path) -> io::Result<String> {
    let (mut file, mut hash, mut buffer) = (File::open(path)?, Sha256::new(), vec![0u8; 1024 * 1024]);
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        hash.update(&buffer[..read]);
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Everything in a folder, no error when it can't be read: the next look may.
fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder).map(|entries| entries.filter_map(|entry| Some(entry.ok()?.path())).collect()).unwrap_or_default();
    found.sort();
    found
}

/// A plain file's name: never a link's, which could lead out of the folder.
fn plain_name(path: &Path) -> Option<String> {
    if !fs::symlink_metadata(path).ok()?.is_file() { return None; }
    Some(path.file_name()?.to_str()?.to_string()).filter(|name| !name.starts_with('.'))
}

impl Media {
    pub fn new(database: Arc<Database>, youtube: Arc<dyn YouTube>, root: Option<PathBuf>) -> Media {
        let media = Media { database, youtube, root, held: RwLock::new(HashSet::new()), folder: RwLock::new(Folder::None), links: Mutex::new(HashMap::new()), tending: Mutex::new(Tending::default()), refused: Mutex::new(HashMap::new()) };
        if let Err(error) = media.look() { eprintln!("The videos couldn't be read: {}", error.0); }
        media
    }

    pub fn folder(&self) -> Folder { *self.folder.read().unwrap_or_else(|poisoned| poisoned.into_inner()) }
    pub fn holds(&self, video_id: &str) -> bool { self.held.read().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(video_id) }
    pub fn held(&self) -> HashSet<String> { self.held.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone() }

    pub(crate) fn root(&self) -> Option<&Path> { self.root.as_deref().filter(|_| self.folder() == Folder::Ready) }

    /// Whether the folder is there, setting it up the very first time.
    fn find_folder(&self) -> Result<Folder, Broken> {
        let Some(root) = &self.root else { return Ok(Folder::None) };
        let marker = root.join(MARKER);
        if !marker.is_file() {
            if self.database.setting(SET_UP)?.is_some() { return Ok(Folder::Missing); }
            let made = ["library", "derived", "import", "tmp"].iter().try_for_each(|folder| fs::create_dir_all(root.join(folder)))
                .and_then(|()| fs::write(&marker, "RSSTube keeps its videos here. While this file is missing, the server takes the disk for unmounted and touches nothing.\n"));
            if let Err(error) = made { eprintln!("The folder for videos can't be used: {}: {error}", root.display()); return Ok(Folder::Refused); }
        }
        if self.database.setting(SET_UP)?.is_none() { self.database.set_setting(SET_UP, Some("1"))?; }
        Ok(Folder::Ready)
    }

    /// Looks whether the folder is there and what can be played from it. True when
    /// that is different from before.
    pub(crate) fn look(&self) -> Result<bool, Broken> {
        let folder = self.find_folder()?;
        let held: HashSet<String> = if folder == Folder::Ready {
            let connection = self.database.lock();
            let mut rows = connection.prepare("SELECT video_id FROM media WHERE state = 'present'")?;
            rows.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?
        } else { HashSet::new() };
        let mut known = self.held.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut was = self.folder.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = *known != held || *was != folder;
        *known = held;
        *was = folder;
        Ok(changed)
    }

    /// One round of looking after the folder: what was put in import/ is taken in,
    /// once an hour every file is looked for, and a picture is fetched for a video
    /// that has none. True when what is held changed.
    pub fn tend(&self) -> Result<bool, Broken> {
        if self.root.is_none() { return Ok(false); }
        let mut tending = self.tending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut changed = self.look()?;
        let Some(root) = self.root().map(Path::to_path_buf) else { return Ok(changed) };
        // Arrived halfway when the server last stopped: whoever sent it sends it again.
        if !tending.cleaned { tending.cleaned = true; for path in entries(&root.join("tmp")) { let _ = fs::remove_file(path); } }
        self.import(&root, &mut tending)?;
        let now = self.database.now();
        if tending.checked_at.is_none_or(|at| now - at >= HOUR) {
            tending.checked_at = Some(now);
            self.check(&root)?;
        }
        changed |= self.look()?;
        changed |= self.fetch_thumbnail(&mut tending)?;
        Ok(changed)
    }

    // ---- Taking files in

    fn import(&self, root: &Path, tending: &mut Tending) -> Result<(), Broken> {
        let mut seen = HashMap::new();
        let before = self.refused.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let mut refused = HashMap::new();
        let (mut films, mut others) = (Vec::new(), Vec::new());
        for path in entries(&root.join("import")) {
            let Some(name) = plain_name(&path) else { continue };
            let Ok(about) = fs::metadata(&path) else { continue };
            let looks = (about.len(), about.modified().ok());
            // Still being copied: it is taken once two looks in a row see the same.
            let settled = tending.seen.get(&path) == Some(&looks);
            seen.insert(path.clone(), looks);
            if !settled { if let Some(reason) = before.get(&name) { refused.insert(name, *reason); } continue; }
            if film_type(&name).is_some() { films.push((path, name)); } else { others.push((path, name)); }
        }
        // Videos first, so what lies beside one finds it.
        for (path, name) in films {
            if let Err(reason) = self.import_film(&path, &name)? { refused.insert(name, reason); }
        }
        for (path, name) in others {
            if let Err(reason) = self.import_beside(&path, &name)? { refused.insert(name, reason); }
        }
        tending.seen = seen;
        *self.refused.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = refused;
        Ok(())
    }

    /// The word says why not; the file then stays where it is. One every app plays is taken
    /// as it is; any other is kept as the original, and a worker makes that one from it.
    fn import_film(&self, path: &Path, name: &str) -> Result<Result<(), &'static str>, Broken> {
        let Some((video_id, _)) = rules::video_of(name) else { return Ok(Err("noID")) };
        let state: Option<String> = self.database.lock().query_row("SELECT state FROM media WHERE video_id = ?1", [video_id], |row| row.get(0)).optional()?;
        if matches!(state.as_deref(), Some("present" | "converting")) { return Ok(Err("held")); }
        let inspected = match File::open(path) { Ok(mut file) => rules::inspect(&mut file), Err(_) => return Ok(Err("unreadable")) };
        let details = match self.details(video_id, name)? { Some(details) => details, None => return Ok(Err("noDetails")) };
        match inspected {
            Ok(film) if name.to_lowercase().ends_with(".mp4") => self.keep_film(path, video_id, &details, &film, true, None)?,
            _ => self.keep_source(path, name, video_id, &details)?,
        }
        Ok(Ok(()))
    }

    /// An original not every app plays, kept as it came until a worker made the file that
    /// they do (`keep_derived`): the video is `converting` till then, and plays from YouTube.
    fn keep_source(&self, from: &Path, name: &str, video_id: &str, details: &Details) -> Result<(), Broken> {
        let Some(root) = self.root() else { return Err(Broken("the folder for videos is away".into())) };
        let (ending, media_type) = film_type(name).ok_or_else(|| Broken("not a video file".into()))?;
        // Its own ending, which a `.mp4` of the same video made later never meets: `.source.mp4`.
        let path = format!("library/{}.source{ending}", rules::place(video_id, details));
        // What a sharp MP4 says of itself, should it be the sharper file once there is the other.
        let sharp = File::open(from).ok().and_then(|mut file| rules::inspect_sharp(&mut file).ok());
        let (size, sha256) = (fs::metadata(from).map_err(io_failed)?.len(), checksum(from).map_err(io_failed)?);
        let to = root.join(&path);
        fs::create_dir_all(to.parent().expect("a folder")).map_err(io_failed)?;
        fs::rename(from, &to).map_err(io_failed)?;
        let now = self.database.now();
        let film = sharp.as_ref().map(|(film, _)| film.clone()).unwrap_or(Film { duration: 0.0, width: 0, height: 0 });
        let written = (|| -> Result<(), Broken> {
            let mut connection = self.database.lock();
            let transaction = connection.transaction()?;
            transaction.execute("INSERT INTO media (video_id, state, title, channel_title, duration, width, height, is_imported, added_at) VALUES (?1, 'converting', ?2, ?3, ?4, ?5, ?6, 1, ?7)
                ON CONFLICT (video_id) DO UPDATE SET state = 'converting', is_imported = 1",
                params![video_id, details.title, details.channel_title, film.duration, film.width, film.height, now])?;
            transaction.execute("DELETE FROM artifacts WHERE (video_id = ?1 AND kind = ?2) OR path = ?3", params![video_id, SOURCE, path])?;
            transaction.execute("INSERT INTO artifacts (video_id, kind, role, media_type, path, size, sha256, created_at, width, height, codecs) VALUES (?1, ?2, 'original', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![video_id, SOURCE, media_type, path, size as i64, sha256, now, sharp.as_ref().map(|(film, _)| film.width), sharp.as_ref().map(|(film, _)| film.height), sharp.as_ref().map(|(_, codecs)| codecs.clone())])?;
            // A job of the house's own, beside the queue that asks YouTube.
            transaction.execute("INSERT INTO jobs (kind, queue, video_id, title, channel_title, state, created_at, height) VALUES ('convert', 'local', ?1, ?2, ?3, 'queued', ?4, 1080)
                ON CONFLICT (kind, video_id) DO UPDATE SET state = 'queued', reason = NULL, attempts = 0, run_after = 0, needs = 0, claimed_by = NULL",
                params![video_id, details.title, details.channel_title, now])?;
            Ok(transaction.commit()?)
        })();
        if written.is_err() { let _ = fs::rename(&to, from); }
        written
    }

    /// The original of a video being converted, for the worker converting it.
    pub fn source(&self, video_id: &str) -> Result<Option<Artifact>, Broken> {
        let Some(root) = self.root() else { return Ok(None) };
        Ok(self.database.lock().query_row("SELECT id, media_type, path, size, sha256 FROM artifacts WHERE video_id = ?1 AND kind = ?2", params![video_id, SOURCE],
            |row| Ok(Artifact { id: row.get(0)?, video_id: video_id.into(), kind: SOURCE.into(), media_type: row.get(1)?, path: root.join(row.get::<_, String>(2)?), size: row.get::<_, i64>(3)? as u64, sha256: row.get(4)? })).optional()?)
    }

    /// The file every app plays, made by a worker from an original (`keep_source`): into
    /// derived/, since it can be made again. An original that is sharper, in an MP4 and a
    /// codec a browser is asked about, is served as the sharper file from where it lies.
    pub fn keep_derived(&self, from: &Path, video_id: &str, film: &Film, sha256: String) -> Result<(), Broken> {
        let Some(root) = self.root() else { return Err(Broken("the folder for videos is away".into())) };
        let path = format!("derived/{video_id}/video/video.mp4");
        let size = fs::metadata(from).map_err(io_failed)?.len();
        let to = root.join(&path);
        fs::create_dir_all(to.parent().expect("a folder")).map_err(io_failed)?;
        fs::rename(from, &to).map_err(io_failed)?;
        let now = self.database.now();
        let written = (|| -> Result<(), Broken> {
            let mut connection = self.database.lock();
            let transaction = connection.transaction()?;
            transaction.execute("UPDATE media SET state = 'present', duration = ?2, width = ?3, height = ?4 WHERE video_id = ?1", params![video_id, film.duration, film.width, film.height])?;
            transaction.execute("DELETE FROM artifacts WHERE (video_id = ?1 AND kind = 'video') OR path = ?2", params![video_id, path])?;
            transaction.execute("INSERT INTO artifacts (video_id, kind, role, media_type, path, size, sha256, created_at) VALUES (?1, 'video', 'derived', 'video/mp4', ?2, ?3, ?4, ?5)",
                params![video_id, path, size as i64, sha256, now])?;
            transaction.execute("UPDATE artifacts SET kind = ?2 WHERE video_id = ?1 AND kind = ?3 AND media_type IN ('video/mp4', 'video/quicktime') AND codecs IS NOT NULL AND MIN(width, height) > ?4",
                params![video_id, HIGH, SOURCE, film.width.min(film.height)])?;
            Ok(transaction.commit()?)
        })();
        if written.is_err() { let _ = fs::rename(&to, from); }
        written
    }

    /// Captions (`….en.json3`) and a picture (`….jpg`) of a video that is held.
    fn import_beside(&self, path: &Path, name: &str) -> Result<Result<(), &'static str>, Broken> {
        let Some((video_id, rest)) = rules::video_of(name) else { return Ok(Err("noID")) };
        let language = rest.strip_prefix('.').and_then(|rest| rest.strip_suffix(".json3"));
        let is_picture = rest == ".jpg";
        if !is_picture && !language.is_some_and(is_language) { return Ok(Err("unknownKind")); }
        if !self.is_known(video_id)? { return Ok(Err("noVideo")); }
        let kind = if is_picture { "thumbnail" } else { "captions" };
        if self.has_beside(video_id, kind, language)? { return Ok(Err("held")); }
        if language.is_some() && read_captions(path).is_none() { return Ok(Err("unreadable")); }
        let beside = Beside { kind, media_type: if is_picture { "image/jpeg" } else { "application/json" }, language, is_generated: false, ending: rest.to_string() };
        self.keep_beside(path, video_id, &beside)?;
        Ok(Ok(()))
    }

    /// What a video's files are named after: what a library knows, else YouTube. None
    /// while YouTube can't be asked; a video it no longer has is named by its file.
    pub fn details(&self, video_id: &str, file_name: &str) -> Result<Option<Details>, Broken> {
        if let Some(details) = self.database.details_of(video_id)? { return Ok(Some(details)); }
        Ok(match self.youtube.watch_page(video_id) {
            Ok(page) => Some(match page.video {
                Some(video) => Details { title: video.title, channel_id: video.author_channel_id, channel_title: video.author_name.unwrap_or_default(), published_at: None },
                None => Details { title: file_name.split(&format!("[{video_id}]")).next().unwrap_or("").to_string(), ..Details::default() },
            }),
            Err(Failure::NotThere) => Some(Details { title: file_name.split(&format!("[{video_id}]")).next().unwrap_or("").to_string(), ..Details::default() }),
            Err(Failure::Offline | Failure::Busy) => None,
        })
    }

    fn is_known(&self, video_id: &str) -> Result<bool, Broken> {
        Ok(self.database.lock().query_row("SELECT EXISTS(SELECT 1 FROM media WHERE video_id = ?1)", [video_id], |row| row.get(0))?)
    }

    fn has_beside(&self, video_id: &str, kind: &str, language: Option<&str>) -> Result<bool, Broken> {
        Ok(self.database.lock().query_row("SELECT EXISTS(SELECT 1 FROM artifacts WHERE video_id = ?1 AND kind = ?2 AND language IS ?3)", params![video_id, kind, language], |row| row.get(0))?)
    }

    /// Keeps a sharper file beside the video every app plays.
    pub fn keep_high(&self, from: &Path, video_id: &str, film: &Film, codecs: &str) -> Result<(), Broken> {
        // One that was there is replaced where it lies.
        self.keep_beside(from, video_id, &Beside { kind: HIGH, media_type: "video/mp4", language: None, is_generated: false, ending: HIGH_ENDING.into() })?;
        self.database.lock().execute("UPDATE artifacts SET width = ?2, height = ?3, codecs = ?4 WHERE video_id = ?1 AND kind = ?5", params![video_id, film.width, film.height, codecs, HIGH])?;
        Ok(())
    }

    /// Up to which height a sharper file was looked for, whether there is one or not.
    pub fn high_asked(&self, video_id: &str) -> Result<u64, Broken> {
        Ok(self.database.lock().query_row("SELECT high_asked FROM media WHERE video_id = ?1", [video_id], |row| row.get::<_, i64>(0)).optional()?.unwrap_or(0) as u64)
    }
    pub fn set_high_asked(&self, video_id: &str, height: u64) -> Result<(), Broken> {
        self.database.lock().execute("UPDATE media SET high_asked = MAX(high_asked, ?2) WHERE video_id = ?1", params![video_id, height as i64])?;
        Ok(())
    }

    /// Moves a file that was looked at (`rules::inspect`) into the library and
    /// writes it down. One that was there before and went missing is replaced.
    /// `sha256` when it is known from its arrival: reading gigabytes again takes a while.
    pub fn keep_film(&self, from: &Path, video_id: &str, details: &Details, film: &Film, is_imported: bool, sha256: Option<String>) -> Result<(), Broken> {
        let Some(root) = self.root() else { return Err(Broken("the folder for videos is away".into())) };
        let path = format!("library/{}.mp4", rules::place(video_id, details));
        let size = fs::metadata(from).map_err(io_failed)?.len();
        let sha256 = match sha256 { Some(sha256) => sha256, None => checksum(from).map_err(io_failed)? };
        let to = root.join(&path);
        fs::create_dir_all(to.parent().expect("a folder")).map_err(io_failed)?;
        fs::rename(from, &to).map_err(io_failed)?;
        let now = self.database.now();
        let written = (|| -> Result<(), Broken> {
            let mut connection = self.database.lock();
            let transaction = connection.transaction()?;
            transaction.execute("INSERT INTO media (video_id, state, title, channel_title, duration, width, height, is_imported, added_at) VALUES (?1, 'present', ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT (video_id) DO UPDATE SET state = 'present', duration = excluded.duration, width = excluded.width, height = excluded.height, is_imported = MAX(is_imported, excluded.is_imported)",
                params![video_id, details.title, details.channel_title, film.duration, film.width, film.height, is_imported, now])?;
            transaction.execute("DELETE FROM artifacts WHERE (video_id = ?1 AND kind = 'video') OR path = ?2", params![video_id, path])?;
            transaction.execute("INSERT INTO artifacts (video_id, kind, role, media_type, path, size, sha256, created_at) VALUES (?1, 'video', 'original', 'video/mp4', ?2, ?3, ?4, ?5)",
                params![video_id, path, size as i64, sha256, now])?;
            Ok(transaction.commit()?)
        })();
        // Not written down: back where it came from, to be tried again.
        if written.is_err() { let _ = fs::rename(&to, from); }
        written
    }

    /// Moves a file to beside its video's original, under the same name.
    pub fn keep_beside(&self, from: &Path, video_id: &str, beside: &Beside) -> Result<(), Broken> {
        let Some(root) = self.root() else { return Err(Broken("the folder for videos is away".into())) };
        // Beside the original: the one that came, or what a worker made from it.
        let film: String = self.database.lock().query_row("SELECT path FROM artifacts WHERE video_id = ?1 AND kind IN ('video', ?2, ?3) AND role = 'original' ORDER BY kind = 'video' DESC LIMIT 1",
            params![video_id, SOURCE, HIGH], |row| row.get(0))?;
        let stem = FILM_TYPES.iter().find_map(|(ending, _)| film.strip_suffix(&format!(".source{ending}")).or_else(|| film.strip_suffix(ending))).unwrap_or(&film);
        let path = format!("{stem}{}", beside.ending);
        let (size, sha256) = (fs::metadata(from).map_err(io_failed)?.len(), checksum(from).map_err(io_failed)?);
        fs::rename(from, root.join(&path)).map_err(io_failed)?;
        self.database.lock().execute("INSERT INTO artifacts (video_id, kind, role, media_type, language, is_generated, path, size, sha256, created_at) VALUES (?1, ?2, 'original', ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT (path) DO UPDATE SET size = excluded.size, sha256 = excluded.sha256, is_generated = excluded.is_generated",
            params![video_id, beside.kind, beside.media_type, beside.language, beside.is_generated, path, size as i64, sha256, self.database.now()])?;
        Ok(())
    }

    /// A picture for one held video that has none, so its list shows without the
    /// internet. One per round: the disk and YouTube are both left room.
    fn fetch_thumbnail(&self, tending: &mut Tending) -> Result<bool, Broken> {
        let Some(root) = self.root() else { return Ok(false) };
        let now = self.database.now();
        let without: Vec<String> = {
            let connection = self.database.lock();
            let mut rows = connection.prepare("SELECT video_id FROM media WHERE state = 'present' AND NOT EXISTS (SELECT 1 FROM artifacts WHERE video_id = media.video_id AND kind = 'thumbnail') ORDER BY added_at DESC")?;
            rows.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?
        };
        tending.thumbnails_tried.retain(|_, at| now - *at < THUMBNAIL_AGAIN);
        let Some(video_id) = without.into_iter().find(|id| !tending.thumbnails_tried.contains_key(id)) else { return Ok(false) };
        tending.thumbnails_tried.insert(video_id.clone(), now);
        let Ok(picture) = self.youtube.thumbnail(&video_id) else { return Ok(false) };
        if !picture.starts_with(&[0xff, 0xd8]) { return Ok(false); }
        let arriving = root.join("tmp").join(format!("{video_id}.jpg"));
        fs::write(&arriving, &picture).map_err(io_failed)?;
        self.keep_beside(&arriving, &video_id, &Beside { kind: "thumbnail", media_type: "image/jpeg", language: None, is_generated: false, ending: ".jpg".into() })?;
        Ok(true)
    }

    /// Looks for every video's file, and for files nothing is written down about (a
    /// library file put back from an older snapshot): those are taken as imported,
    /// so nothing removes them but an admin.
    fn check(&self, root: &Path) -> Result<(), Broken> {
        let films: Vec<(String, String, String)> = {
            let connection = self.database.lock();
            let mut rows = connection.prepare("SELECT media.video_id, media.state, artifacts.path FROM media JOIN artifacts ON artifacts.video_id = media.video_id AND artifacts.kind = 'video'")?;
            rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?
        };
        let gone = |path: &str| matches!(fs::metadata(root.join(path)), Err(error) if error.kind() == io::ErrorKind::NotFound);
        for (video_id, state, path) in &films {
            let now = if gone(path) { "missing" } else { "present" };
            // The disk may have gone away while it was being looked at.
            if now != state && root.join(MARKER).is_file() { self.database.lock().execute("UPDATE media SET state = ?1 WHERE video_id = ?2", params![now, video_id])?; }
        }
        let known: HashSet<&str> = films.iter().map(|(video_id, _, _)| video_id.as_str()).collect();
        // A sharper file that went away is forgotten: the other one plays.
        let sharper: Vec<(i64, String, String)> = {
            let connection = self.database.lock();
            let mut rows = connection.prepare("SELECT id, video_id, path FROM artifacts WHERE kind = ?1")?;
            rows.query_map([HIGH], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?
        };
        for (id, video_id, path) in &sharper {
            if !gone(path) || !root.join(MARKER).is_file() { continue; }
            let connection = self.database.lock();
            connection.execute("DELETE FROM artifacts WHERE id = ?1", [id])?;
            connection.execute("UPDATE media SET high_asked = 0 WHERE video_id = ?1", [video_id])?;
        }
        let mut high: Vec<(PathBuf, String)> = Vec::new();
        for season in entries(&root.join("library")).iter().flat_map(|channel| entries(channel)) {
            for path in entries(&season) {
                let Some(name) = plain_name(&path).filter(|name| name.ends_with(".mp4")) else { continue };
                let Some((video_id, ending)) = rules::video_of(&name) else { continue };
                if ending == HIGH_ENDING { high.push((path, video_id.to_string())); continue; }
                if ending != ".mp4" { continue; }
                if known.contains(video_id) { continue; }
                let Some(film) = File::open(&path).ok().and_then(|mut file| rules::inspect(&mut file).ok()) else { continue };
                self.adopt(root, &path, video_id, &film)?;
            }
        }
        for (path, video_id) in high {
            if self.has_beside(&video_id, HIGH, None)? || !self.is_known(&video_id)? { continue; }
            let Some((film, codecs)) = File::open(&path).ok().and_then(|mut file| rules::inspect_sharp(&mut file).ok()) else { continue };
            self.keep_high(&path, &video_id, &film, &codecs)?;
            self.set_high_asked(&video_id, u64::from(film.width.min(film.height)))?;
        }
        Ok(())
    }

    /// Writes a file down where it lies.
    fn adopt(&self, root: &Path, path: &Path, video_id: &str, film: &Film) -> Result<(), Broken> {
        let Some(inside) = path.strip_prefix(root).ok().and_then(Path::to_str) else { return Ok(()) };
        let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or("");
        let details = self.database.details_of(video_id)?.unwrap_or_else(|| Details { title: name.replace(&format!(" [{video_id}]"), ""),
            channel_title: path.ancestors().nth(2).and_then(Path::file_name).and_then(|name| name.to_str()).and_then(|name| name.split(" [").next()).unwrap_or("").to_string(), ..Details::default() });
        let (size, sha256, now) = (fs::metadata(path).map_err(io_failed)?.len(), checksum(path).map_err(io_failed)?, self.database.now());
        let mut connection = self.database.lock();
        let transaction = connection.transaction()?;
        transaction.execute("INSERT OR IGNORE INTO media (video_id, state, title, channel_title, duration, width, height, is_imported, added_at) VALUES (?1, 'present', ?2, ?3, ?4, ?5, ?6, 1, ?7)",
            params![video_id, details.title, details.channel_title, film.duration, film.width, film.height, now])?;
        transaction.execute("INSERT OR IGNORE INTO artifacts (video_id, kind, role, media_type, path, size, sha256, created_at) VALUES (?1, 'video', 'original', 'video/mp4', ?2, ?3, ?4, ?5)", params![video_id, inside, size as i64, sha256, now])?;
        Ok(transaction.commit()?)
    }

    // ---- Playing

    /// How a video can be played, in the order to try: {sources: [{kind, abilities, …}]}.
    /// An app skips a kind or an ability it doesn't know, and puts its own copy first.
    /// `youtube_first`: the admin's choice; the copy is then what YouTube falls back to.
    pub fn sources(&self, video_id: &str, youtube_first: bool) -> Result<Value, Broken> {
        let mut sources = Vec::new();
        if self.holds(video_id) {
            let connection = self.database.lock();
            let film = connection.query_row("SELECT artifacts.media_type, artifacts.size, media.duration, media.width, media.height FROM media JOIN artifacts ON artifacts.video_id = media.video_id AND artifacts.kind = 'video' WHERE media.video_id = ?1",
                [video_id], |row| Ok(json!({ "kind": "server", "url": format!("/media/{video_id}/video"), "mediaType": row.get::<_, String>(0)?, "size": row.get::<_, i64>(1)?,
                    "duration": row.get::<_, f64>(2)?, "width": row.get::<_, i64>(3)?, "height": row.get::<_, i64>(4)?, "abilities": ["seek", "airplay", "save"] }))).optional()?;
            if let Some(mut film) = film {
                let mut rows = connection.prepare("SELECT id, language, is_generated FROM artifacts WHERE video_id = ?1 AND kind = 'captions' ORDER BY is_generated, language")?;
                film["captions"] = rows.query_map([video_id], |row| {
                    let (id, generated) = (row.get::<_, i64>(0)?, row.get::<_, bool>(2)?);
                    // As YouTube names its tracks, so `bestTrack` takes them as they are.
                    Ok(json!({ "languageCode": row.get::<_, String>(1)?, "kind": if generated { json!("asr") } else { Value::Null }, "url": format!("/media/{video_id}/captions/{id}"), "webVTT": format!("/media/{video_id}/captions/{id}.vtt") }))
                })?.collect::<Result<Vec<_>, _>>()?.into();
                let mut rows = connection.prepare("SELECT size, width, height, codecs, media_type FROM artifacts WHERE video_id = ?1 AND kind = ?2")?;
                let high = rows.query_row(params![video_id, HIGH], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?, row.get::<_, String>(4)?))).optional()?;
                // A kind of its own: an app that doesn't know it, or a device that can't play
                // it, goes on to the one every app plays.
                if let Some((size, width, height, codecs, container)) = high {
                    let mut sharper = film.clone();
                    // An imported original may be a phone's QuickTime file: said as it is.
                    for (name, value) in [("kind", json!("serverHigh")), ("url", json!(format!("/media/{video_id}/video-high"))), ("mediaType", json!(format!("{container}; codecs=\"{codecs}\""))),
                        ("size", json!(size)), ("width", json!(width)), ("height", json!(height)), ("abilities", json!(["seek"]))] { sharper[name] = value; }
                    sources.push(sharper);
                }
                sources.push(film);
            }
        }
        sources.insert(if youtube_first { 0 } else { sources.len() }, json!({ "kind": "youtube", "abilities": ["seek"] }));
        Ok(json!({ "sources": sources }))
    }

    /// The file at `/media/<videoID>/<rest>`, when the folder is there and has it.
    pub fn artifact(&self, video_id: &str, rest: &str) -> Result<Option<Artifact>, Broken> {
        let Some(root) = self.root() else { return Ok(None) };
        let (kind, id) = match rest.split_once('/') {
            Some(("captions", id)) => match id.parse::<i64>() { Ok(id) => ("captions", Some(id)), Err(_) => return Ok(None) },
            None if rest == "video" || rest == "thumbnail" => (rest, None),
            None if rest == "video-high" => (HIGH, None),
            _ => return Ok(None),
        };
        Ok(self.database.lock().query_row("SELECT id, media_type, path, size, sha256 FROM artifacts WHERE video_id = ?1 AND kind = ?2 AND (?3 IS NULL OR id = ?3)", params![video_id, kind, id],
            |row| Ok(Artifact { id: row.get(0)?, video_id: video_id.into(), kind: kind.into(), media_type: row.get(1)?, path: root.join(row.get::<_, String>(2)?), size: row.get::<_, i64>(3)? as u64, sha256: row.get(4)? })).optional()?)
    }

    /// Captions as WebVTT, for a browser's own player.
    pub fn web_captions(&self, artifact: &Artifact) -> Option<String> { read_captions(&artifact.path).map(|lines| rules::webvtt(&lines)) }

    /// A file that was asked for wasn't there: looked into on the next round, at once.
    pub fn noticed_missing(&self) { if let Ok(mut tending) = self.tending.try_lock() { tending.checked_at = None; } }

    // ---- A link to one file, for a player that can't send a key (an Apple TV)

    /// A name for one file that works by itself for `LINK_LIFETIME`, or until the
    /// device that asked is signed out. Kept only in memory: a restart ends them all.
    pub fn link(&self, artifact: &Artifact, user_id: &str, device_id: &str) -> String {
        let now = self.database.now();
        let token = crate::accounts::random_key();
        let mut links = self.links.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        links.retain(|_, link| link.ends_at > now);
        // Nobody needs this many: the one that ends first makes room.
        if links.len() >= MAX_LINKS { if let Some(oldest) = links.iter().min_by_key(|(_, link)| link.ends_at).map(|(token, _)| token.clone()) { links.remove(&oldest); } }
        links.insert(token.clone(), Link { artifact: artifact.id, user_id: user_id.into(), device_id: device_id.into(), ends_at: now + LINK_LIFETIME });
        token
    }

    pub fn link_opens(&self, token: &str, artifact: &Artifact) -> bool {
        let links = self.links.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        links.get(token).is_some_and(|link| link.artifact == artifact.id && link.ends_at > self.database.now())
    }

    /// A device signed out, or (with no device) a user disabled or deleted.
    pub fn end_links(&self, user_id: &str, device_id: Option<&str>) {
        self.links.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|_, link| link.user_id != user_id || device_id.is_some_and(|device| link.device_id != device));
    }

    // ---- For the admin

    /// {folder, videos: [{videoID, title, channelTitle, size, height, state, isImported, addedAt}], size, refused: [{name, reason}]}
    pub fn status(&self) -> Result<Value, Broken> {
        let mut refused: Vec<(String, &str)> = self.refused.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().map(|(name, reason)| (name.clone(), *reason)).collect();
        refused.sort();
        let connection = self.database.lock();
        let mut rows = connection.prepare("SELECT video_id, title, channel_title, height, state, is_imported, added_at, (SELECT COALESCE(SUM(size), 0) FROM artifacts WHERE video_id = media.video_id) FROM media ORDER BY added_at DESC, video_id")?;
        let videos = rows.query_map([], |row| Ok((row.get::<_, i64>(7)?, json!({ "videoID": row.get::<_, String>(0)?, "title": row.get::<_, String>(1)?, "channelTitle": row.get::<_, String>(2)?, "height": row.get::<_, i64>(3)?,
            "state": row.get::<_, String>(4)?, "isImported": row.get::<_, bool>(5)?, "addedAt": row.get::<_, i64>(6)?, "size": row.get::<_, i64>(7)? }))))?.collect::<Result<Vec<_>, _>>()?;
        Ok(json!({ "folder": self.folder().as_str(), "size": videos.iter().map(|(size, _)| size).sum::<i64>(), "videos": videos.into_iter().map(|(_, video)| video).collect::<Vec<_>>(),
            "refused": refused.into_iter().map(|(name, reason)| json!({ "name": name, "reason": reason })).collect::<Vec<_>>() }))
    }

    /// The bytes all files take, and those still free on the disk (none when the
    /// system doesn't say).
    pub fn space(&self) -> Result<(u64, Option<u64>), Broken> {
        let used: i64 = self.database.lock().query_row("SELECT COALESCE(SUM(size), 0) FROM artifacts", [], |row| row.get(0))?;
        let free = self.root().and_then(|root| rustix::fs::statvfs(root).ok()).map(|disk| disk.f_bavail.saturating_mul(disk.f_frsize));
        Ok((used as u64, free))
    }

    /// Whether only an admin takes it away: it was put in by hand.
    pub fn is_imported(&self, video_id: &str) -> Result<bool, Broken> {
        Ok(self.database.lock().query_row("SELECT is_imported FROM media WHERE video_id = ?1", [video_id], |row| row.get(0)).optional()?.unwrap_or(false))
    }

    /// Deletes a video's files and forgets it. Its place in anyone's library stays:
    /// it plays from YouTube again. False: not held, or the folder is away.
    pub fn remove(&self, video_id: &str) -> Result<bool, Broken> {
        let _tending = self.tending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.look()?;
        let Some(root) = self.root().map(Path::to_path_buf) else { return Ok(false) };
        let paths: Vec<String> = {
            let connection = self.database.lock();
            let mut rows = connection.prepare("SELECT path FROM artifacts WHERE video_id = ?1")?;
            rows.query_map([video_id], |row| row.get(0))?.collect::<Result<_, _>>()?
        };
        if !self.is_known(video_id)? { return Ok(false); }
        for path in &paths {
            let file = root.join(path);
            match fs::remove_file(&file) { Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(io_failed(error)), _ => {} }
            // The season's and the channel's folders, once nothing is left in them.
            for folder in file.ancestors().skip(1).take(2) { if folder.starts_with(root.join("library")) && folder != root.join("library") { let _ = fs::remove_dir(folder); } }
        }
        let _ = fs::remove_dir_all(root.join("derived").join(video_id));
        self.database.lock().execute("DELETE FROM media WHERE video_id = ?1", [video_id])?;
        self.look()?;
        Ok(true)
    }
}

/// How a film's name ends and what it is served as, when it is one the import takes.
fn film_type(name: &str) -> Option<(&'static str, &'static str)> {
    let lower = name.to_lowercase();
    FILM_TYPES.iter().find(|(ending, _)| lower.ends_with(ending)).copied()
}

/// A language tag as YouTube writes them (`en`, `pt-BR`, `zh-Hans`), and so a safe part of a name.
pub fn is_language(text: &str) -> bool { (2..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') }

fn read_captions(path: &Path) -> Option<Vec<crate::core::rules::Line>> {
    if fs::metadata(path).ok()?.len() > LARGEST_CAPTIONS { return None; }
    transcript::parse(&serde_json::from_slice(&fs::read(path).ok()?).ok()?)
}
