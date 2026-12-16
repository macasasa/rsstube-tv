//! Who may come in: users, how they sign in, and the devices that act for them.
//!
//! - The first user made is the admin. Admins make the other users; nobody signs
//!   themselves up.
//! - A browser signs in with a name and password and gets a key that ends when it
//!   hasn't been used for a while.
//! - A TV or an app is linked instead: it shows a code, someone signed in
//!   approves it, and it gets its own key, which lasts until it is revoked. So a
//!   password is never typed with a controller, and losing a device means
//!   revoking that one key.
//! - Keys are long random numbers. Only a hash of each is stored, so the file
//!   alone lets nobody in.
//! - Passwords are stored as Argon2id hashes, and guessing is slowed: after a few
//!   wrong tries a name, and an address, must wait, longer each time.

use std::collections::HashMap;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::core::rules::names;
use crate::database::{Broken, Database};
use crate::library::session::uuid;

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;
/// A browser's sign-in ends after this long without use.
pub const BROWSER_IDLE: i64 = 30 * DAY;
/// A code on a TV's screen is good for this long.
pub const LINK_LIFETIME: i64 = 10 * MINUTE;
/// How many codes may wait at once: a stranger on the network can ask for codes.
const MAX_WAITING_LINKS: i64 = 20;
const MAX_DEVICES_PER_USER: i64 = 50;
/// Wrong tries allowed before waiting begins.
const FREE_TRIES: u32 = 5;
const LONGEST_WAIT: i64 = 15 * MINUTE;
/// Letters and digits that can't be mistaken for each other on a TV across a room.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Why something was refused, as a word the interface turns into a sentence.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// "empty", "taken", "weak", "wrong", "wait", "lastAdmin", "notFound", "tooMany", "notAllowed", "expired".
    No(&'static str),
    /// Too many wrong tries: how many seconds to wait.
    Wait(i64),
    Broken(String),
}

impl From<Broken> for Refusal { fn from(error: Broken) -> Self { Refusal::Broken(error.0) } }
impl From<rusqlite::Error> for Refusal { fn from(error: rusqlite::Error) -> Self { Refusal::Broken(error.to_string()) } }

/// Who a request is from.
#[derive(Debug, Clone, PartialEq)]
pub struct Identity {
    pub user_id: String,
    pub user_name: String,
    pub is_admin: bool,
    pub device_id: String,
    /// "browser", "app", or "worker": a program that does work for the server and
    /// can do nothing else with its key.
    pub kind: String,
}

/// Wrong tries per name and per address, forgotten when the server restarts.
#[derive(Default)]
pub struct Throttle { tries: HashMap<String, (u32, i64)> }

impl Throttle {
    /// Seconds still to wait, if any.
    pub(crate) fn waiting(&self, key: &str, now: i64) -> Option<i64> {
        let (count, last) = self.tries.get(key)?;
        let wait = Self::wait_after(*count);
        (now < last + wait).then(|| ((last + wait - now) as f64 / 1000.0).ceil() as i64)
    }
    fn wait_after(count: u32) -> i64 {
        if count < FREE_TRIES { return 0; }
        // 30 s, 1 min, 2 min … up to the longest.
        (30_000i64.saturating_mul(1 << (count - FREE_TRIES).min(10))).min(LONGEST_WAIT)
    }
    pub(crate) fn failed(&mut self, key: &str, now: i64) {
        // A stranger can't fill memory with names: old entries go first.
        if self.tries.len() > 10_000 { self.tries.retain(|_, (_, last)| now - *last < LONGEST_WAIT); }
        let entry = self.tries.entry(key.to_string()).or_insert((0, now));
        // Long ago: start over.
        if now - entry.1 > LONGEST_WAIT * 2 { entry.0 = 0; }
        *entry = (entry.0 + 1, now);
    }
    pub(crate) fn succeeded(&mut self, key: &str) { self.tries.remove(key); }
}

// ---- Secrets

pub(crate) fn random_key() -> String { URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>()) }
fn hash_key(key: &str) -> String { Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect() }

/// Memory in KiB, passes, lanes: OWASP's recommendation for Argon2id.
const ARGON: (u32, u32, u32) = (19_456, 2, 1);

fn argon(memory: u32, passes: u32, lanes: u32, password: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut hash = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(memory, passes, lanes, Some(32)).ok()?).hash_password_into(password.as_bytes(), salt, &mut hash).ok()?;
    Some(hash)
}

/// What is stored for a password: the recipe, a salt and the hash, so the recipe can
/// be made stronger later without locking anyone out.
pub fn hash_password(password: &str) -> String {
    let salt: [u8; 16] = rand::random();
    let hash = argon(ARGON.0, ARGON.1, ARGON.2, password, &salt).expect("argon2 with fixed parameters");
    format!("argon2id${},{},{}${}${}", ARGON.0, ARGON.1, ARGON.2, URL_SAFE_NO_PAD.encode(salt), URL_SAFE_NO_PAD.encode(hash))
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    let [recipe, cost, salt, hash] = parts.as_slice() else { return false };
    let cost: Vec<u32> = cost.split(',').filter_map(|number| number.parse().ok()).collect();
    let (Ok(salt), Ok(hash)) = (URL_SAFE_NO_PAD.decode(salt), URL_SAFE_NO_PAD.decode(hash)) else { return false };
    if *recipe != "argon2id" || cost.len() != 3 { return false; }
    argon(cost[0], cost[1], cost[2], password, &salt).is_some_and(|computed| computed.ct_eq(&hash).into())
}

fn link_code() -> String {
    let bytes: [u8; 8] = rand::random();
    bytes.iter().map(|byte| CODE_ALPHABET[(*byte as usize) % CODE_ALPHABET.len()] as char).collect()
}

/// A code as typed: spaces and dashes dropped, lower case accepted.
fn clean_code(code: &str) -> String { code.chars().filter(|character| character.is_ascii_alphanumeric()).collect::<String>().to_uppercase() }

fn check_name(name: &str) -> Result<String, Refusal> {
    let trimmed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() { return Err(Refusal::No("empty")); }
    if trimmed.chars().count() > 40 { return Err(Refusal::No("long")); }
    Ok(trimmed)
}

/// Long enough to resist guessing at the speed the throttle allows, and not one of
/// the passwords everybody tries first.
fn check_password(password: &str, name: &str) -> Result<(), Refusal> {
    let length = password.chars().count();
    let common = ["password", "12345678", "123456789", "1234567890", "qwertyui", "qwerty123", "letmein1", "11111111", "rsstube1", "rsstube123"];
    if !(8..=200).contains(&length) || common.contains(&password.to_lowercase().as_str()) || names::fold(password) == names::fold(name) { return Err(Refusal::No("weak")); }
    Ok(())
}

fn device_name(name: &str, otherwise: &str) -> String {
    let cleaned: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
    if cleaned.is_empty() { otherwise.to_string() } else { cleaned }
}

impl Database {
    // ---- Users

    /// True until the first user is made: the server then shows its setup page.
    pub fn needs_setup(&self) -> Result<bool, Refusal> {
        Ok(self.lock().query_row("SELECT COUNT(*) FROM users", [], |row| row.get::<_, i64>(0))? == 0)
    }

    /// Makes a user. With `by_admin` false it is the setup page asking, and that
    /// only works while there is no user at all: the first one is the admin.
    pub fn create_user(&self, name: &str, password: &str, is_admin: bool, by_admin: bool) -> Result<String, Refusal> {
        let name = check_name(name)?;
        check_password(password, &name)?;
        // Hashed before the file is locked: it takes a moment on purpose.
        let stored = hash_password(password);
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let users: i64 = transaction.query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))?;
        if !by_admin && users > 0 { return Err(Refusal::No("notAllowed")); }
        let taken: bool = transaction.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE name_key = ?1)", params![names::fold(&name)], |row| row.get(0))?;
        if taken { return Err(Refusal::No("taken")); }
        let id = uuid();
        transaction.execute("INSERT INTO users (id, name, name_key, is_admin, password, created_at, may_download) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?4)",
            params![id, name, names::fold(&name), is_admin || users == 0, stored, self.now()])?;
        transaction.commit()?;
        Ok(id)
    }

    /// Every user, for the admin: [{id, name, isAdmin, isDisabled, mayDownload, devices, createdAt}].
    pub fn users(&self) -> Result<Value, Refusal> {
        let connection = self.lock();
        let mut rows = connection.prepare("SELECT id, name, is_admin, is_disabled, created_at, (SELECT COUNT(*) FROM devices WHERE user_id = users.id), may_download FROM users ORDER BY created_at, rowid")?;
        let users = rows.query_map([], |row| Ok(json!({ "id": row.get::<_, String>(0)?, "name": row.get::<_, String>(1)?, "isAdmin": row.get::<_, bool>(2)?,
            "isDisabled": row.get::<_, bool>(3)?, "createdAt": row.get::<_, i64>(4)?, "devices": row.get::<_, i64>(5)?, "mayDownload": row.get::<_, bool>(6)? })))?.collect::<Result<Vec<_>, _>>()?;
        Ok(json!(users))
    }

    pub fn rename_user(&self, user_id: &str, name: &str) -> Result<(), Refusal> {
        let name = check_name(name)?;
        let connection = self.lock();
        let taken: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE name_key = ?1 AND id <> ?2)", params![names::fold(&name), user_id], |row| row.get(0))?;
        if taken { return Err(Refusal::No("taken")); }
        match connection.execute("UPDATE users SET name = ?1, name_key = ?2 WHERE id = ?3", params![name, names::fold(&name), user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    /// A new password signs the user's browsers out everywhere but on `keep`, the
    /// device that changed it: whoever knew the old one is out. Linked devices stay.
    pub fn set_password(&self, user_id: &str, password: &str, keep: Option<&str>) -> Result<(), Refusal> {
        let name: Option<String> = self.lock().query_row("SELECT name FROM users WHERE id = ?1", params![user_id], |row| row.get(0)).optional()?;
        let Some(name) = name else { return Err(Refusal::No("notFound")) };
        check_password(password, &name)?;
        let stored = hash_password(password);
        let connection = self.lock();
        connection.execute("UPDATE users SET password = ?1 WHERE id = ?2", params![stored, user_id])?;
        connection.execute("DELETE FROM devices WHERE user_id = ?1 AND kind = 'browser' AND id <> ?2", params![user_id, keep.unwrap_or("")])?;
        Ok(())
    }

    fn other_admins(connection: &rusqlite::Connection, user_id: &str) -> Result<i64, rusqlite::Error> {
        connection.query_row("SELECT COUNT(*) FROM users WHERE is_admin = 1 AND is_disabled = 0 AND id <> ?1", params![user_id], |row| row.get(0))
    }

    /// There is always an admin who can sign in: the last one can't be demoted,
    /// disabled or deleted.
    pub fn set_admin(&self, user_id: &str, is_admin: bool) -> Result<(), Refusal> {
        let connection = self.lock();
        if !is_admin && Self::other_admins(&connection, user_id)? == 0 { return Err(Refusal::No("lastAdmin")); }
        match connection.execute("UPDATE users SET is_admin = ?1 WHERE id = ?2", params![is_admin, user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    /// A disabled user can't sign in and their devices stop working at once; their
    /// library is kept.
    pub fn set_disabled(&self, user_id: &str, is_disabled: bool) -> Result<(), Refusal> {
        let connection = self.lock();
        if is_disabled && Self::other_admins(&connection, user_id)? == 0 { return Err(Refusal::No("lastAdmin")); }
        match connection.execute("UPDATE users SET is_disabled = ?1 WHERE id = ?2", params![is_disabled, user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    /// Whether a user may have videos downloaded to the server.
    pub fn set_may_download(&self, user_id: &str, may: bool) -> Result<(), Refusal> {
        match self.lock().execute("UPDATE users SET may_download = ?1 WHERE id = ?2", params![may, user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    pub fn may_download(&self, user_id: &str) -> Result<bool, Broken> {
        Ok(self.lock().query_row("SELECT may_download FROM users WHERE id = ?1 AND is_disabled = 0", params![user_id], |row| row.get(0)).optional()?.unwrap_or(false))
    }

    /// Deletes the user with their library and devices. It can't be undone.
    pub fn delete_user(&self, user_id: &str) -> Result<(), Refusal> {
        let connection = self.lock();
        if Self::other_admins(&connection, user_id)? == 0 { return Err(Refusal::No("lastAdmin")); }
        match connection.execute("DELETE FROM users WHERE id = ?1", params![user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    // ---- Signing in

    /// A name and password for a browser: (the key the browser keeps, who it is).
    /// `address` is where the request came from, so one machine can't try many names.
    pub fn sign_in(&self, name: &str, password: &str, device: &str, address: &str) -> Result<(String, Identity), Refusal> {
        let now = self.now();
        let (by_name, by_address) = (format!("name:{}", names::fold(name)), format!("address:{address}"));
        {
            let throttle = self.throttle.lock().unwrap();
            if let Some(seconds) = [&by_name, &by_address].iter().filter_map(|key| throttle.waiting(key, now)).max() { return Err(Refusal::Wait(seconds)); }
        }
        let found: Option<(String, String, bool, bool, Option<String>)> = self.lock().query_row(
            "SELECT id, name, is_admin, is_disabled, password FROM users WHERE name_key = ?1", params![names::fold(name)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).optional()?;
        // The same work whether or not the name exists, so the time taken says nothing.
        let stored = found.as_ref().and_then(|user| user.4.clone());
        let matches = match &stored { Some(stored) => verify_password(password, stored), None => { hash_password(password); false } };
        let Some((user_id, user_name, is_admin, _, _)) = found.filter(|user| matches && !user.3) else {
            let mut throttle = self.throttle.lock().unwrap();
            throttle.failed(&by_name, now);
            throttle.failed(&by_address, now);
            return Err(Refusal::No("wrong"));
        };
        self.throttle.lock().unwrap().succeeded(&by_name);
        let (key, device_id) = self.add_device(&user_id, &device_name(device, "Browser"), "browser")?;
        Ok((key, Identity { user_id, user_name, is_admin, device_id, kind: "browser".into() }))
    }

    /// Checks a signed-in user's password again, before something that needs it
    /// (changing the password). Wrong tries count like wrong sign-ins.
    pub fn sign_in_check(&self, user_id: &str, password: &str, address: &str) -> Result<(), Refusal> {
        let now = self.now();
        let (by_user, by_address) = (format!("user:{user_id}"), format!("address:{address}"));
        {
            let throttle = self.throttle.lock().unwrap();
            if let Some(seconds) = [&by_user, &by_address].iter().filter_map(|key| throttle.waiting(key, now)).max() { return Err(Refusal::Wait(seconds)); }
        }
        let stored: Option<Option<String>> = self.lock().query_row("SELECT password FROM users WHERE id = ?1 AND is_disabled = 0", params![user_id], |row| row.get(0)).optional()?;
        if stored.flatten().is_some_and(|stored| verify_password(password, &stored)) {
            self.throttle.lock().unwrap().succeeded(&by_user);
            return Ok(());
        }
        let mut throttle = self.throttle.lock().unwrap();
        throttle.failed(&by_user, now);
        throttle.failed(&by_address, now);
        Err(Refusal::No("wrong"))
    }

    fn add_device(&self, user_id: &str, name: &str, kind: &str) -> Result<(String, String), Refusal> {
        let (key, id, now) = (random_key(), uuid(), self.now());
        let connection = self.lock();
        // Browsers left signed in and forgotten make room first.
        connection.execute("DELETE FROM devices WHERE user_id = ?1 AND kind = 'browser' AND last_seen_at < ?2", params![user_id, now - BROWSER_IDLE])?;
        let count: i64 = connection.query_row("SELECT COUNT(*) FROM devices WHERE user_id = ?1", params![user_id], |row| row.get(0))?;
        if count >= MAX_DEVICES_PER_USER { return Err(Refusal::No("tooMany")); }
        connection.execute("INSERT INTO devices (id, user_id, name, kind, key_hash, created_at, last_seen_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![id, user_id, name, kind, hash_key(&key), now])?;
        Ok((key, id))
    }

    /// Who holds this key, if anyone still does.
    pub fn identify(&self, key: &str) -> Result<Option<Identity>, Refusal> {
        // Nothing that long is a key; don't hash a megabyte for a stranger.
        if key.len() > 100 { return Ok(None); }
        let now = self.now();
        let connection = self.lock();
        let found: Option<(String, String, bool, bool, String, String, i64)> = connection.query_row(
            "SELECT users.id, users.name, users.is_admin, users.is_disabled, devices.id, devices.kind, devices.last_seen_at
             FROM devices JOIN users ON users.id = devices.user_id WHERE devices.key_hash = ?1", params![hash_key(key)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?))).optional()?;
        let Some((user_id, user_name, is_admin, is_disabled, device_id, kind, last_seen)) = found else { return Ok(None) };
        if is_disabled { return Ok(None); }
        if kind == "browser" && now - last_seen > BROWSER_IDLE {
            connection.execute("DELETE FROM devices WHERE id = ?1", params![device_id])?;
            return Ok(None);
        }
        // Noted at most once a minute: not a write per request.
        if now - last_seen > MINUTE { connection.execute("UPDATE devices SET last_seen_at = ?1 WHERE id = ?2", params![now, device_id])?; }
        Ok(Some(Identity { user_id, user_name, is_admin, device_id, kind }))
    }

    /// A user's devices: [{id, name, kind, createdAt, lastSeenAt}].
    pub fn devices(&self, user_id: &str) -> Result<Value, Refusal> {
        let connection = self.lock();
        let mut rows = connection.prepare("SELECT id, name, kind, created_at, last_seen_at FROM devices WHERE user_id = ?1 ORDER BY last_seen_at DESC, created_at DESC")?;
        let devices = rows.query_map(params![user_id], |row| Ok(json!({ "id": row.get::<_, String>(0)?, "name": row.get::<_, String>(1)?, "kind": row.get::<_, String>(2)?,
            "createdAt": row.get::<_, i64>(3)?, "lastSeenAt": row.get::<_, i64>(4)? })))?.collect::<Result<Vec<_>, _>>()?;
        Ok(json!(devices))
    }

    /// Signs a device out, or revokes it: its key stops working at once. Only the
    /// user's own devices; an admin revokes another user's by passing that user.
    pub fn remove_device(&self, user_id: &str, device_id: &str) -> Result<(), Refusal> {
        match self.lock().execute("DELETE FROM devices WHERE id = ?1 AND user_id = ?2", params![device_id, user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    pub fn rename_device(&self, user_id: &str, device_id: &str, name: &str) -> Result<(), Refusal> {
        let name = device_name(name, "");
        if name.is_empty() { return Err(Refusal::No("empty")); }
        match self.lock().execute("UPDATE devices SET name = ?1 WHERE id = ?2 AND user_id = ?3", params![name, device_id, user_id])? { 0 => Err(Refusal::No("notFound")), _ => Ok(()) }
    }

    // ---- Linking a device

    /// A TV or app asks to be let in: (the code to show, the secret it keeps to
    /// collect its key). Anyone on the network can ask; only a signed-in person
    /// can approve, and only an admin a `worker`.
    pub fn start_link(&self, device: &str, kind: &str) -> Result<(String, String), Refusal> {
        let now = self.now();
        let connection = self.lock();
        connection.execute("DELETE FROM links WHERE created_at < ?1", params![now - LINK_LIFETIME])?;
        let waiting: i64 = connection.query_row("SELECT COUNT(*) FROM links", [], |row| row.get(0))?;
        if waiting >= MAX_WAITING_LINKS { return Err(Refusal::No("tooMany")); }
        let secret = random_key();
        // Eight of 32 characters: a code is guessed once in a trillion tries, and
        // there are at most twenty to guess, for ten minutes.
        for _ in 0..5 {
            let code = link_code();
            let inserted = connection.execute("INSERT OR IGNORE INTO links (secret_hash, code, device_name, created_at, kind) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![hash_key(&secret), code, device_name(device, "Device"), now, kind])?;
            if inserted == 1 { return Ok((code, secret)); }
        }
        Err(Refusal::Broken("no free code".into()))
    }

    /// What the approving person is shown before saying yes: the waiting device's name.
    pub fn waiting_link(&self, code: &str) -> Result<String, Refusal> {
        let now = self.now();
        self.lock().query_row("SELECT device_name FROM links WHERE code = ?1 AND created_at >= ?2 AND approved_by IS NULL AND kind = 'app'", params![clean_code(code), now - LINK_LIFETIME], |row| row.get(0))
            .optional()?.ok_or(Refusal::No("notFound"))
    }

    /// The workers that wait to be let in: [{code, name}].
    pub fn waiting_workers(&self) -> Result<Value, Refusal> {
        let connection = self.lock();
        let mut rows = connection.prepare("SELECT code, device_name FROM links WHERE kind = 'worker' AND approved_by IS NULL AND created_at >= ?1 ORDER BY created_at")?;
        let waiting = rows.query_map(params![self.now() - LINK_LIFETIME], |row| Ok(json!({ "code": row.get::<_, String>(0)?, "name": row.get::<_, String>(1)? })))?.collect::<Result<Vec<_>, _>>()?;
        Ok(json!(waiting))
    }

    /// The workers let in, whoever did it: [{id, userID, name, lastSeenAt}].
    pub fn workers(&self) -> Result<Vec<Value>, Refusal> {
        let connection = self.lock();
        let mut rows = connection.prepare("SELECT id, user_id, name, last_seen_at FROM devices WHERE kind = 'worker' ORDER BY created_at")?;
        let workers = rows.query_map([], |row| Ok(json!({ "id": row.get::<_, String>(0)?, "userID": row.get::<_, String>(1)?, "name": row.get::<_, String>(2)?, "lastSeenAt": row.get::<_, i64>(3)? })))?.collect::<Result<Vec<_>, _>>()?;
        Ok(workers)
    }

    /// A signed-in person says yes to the code on the TV. Wrong codes are counted
    /// like wrong passwords, per person.
    pub fn approve_link(&self, user_id: &str, code: &str, kind: &str) -> Result<(), Refusal> {
        let now = self.now();
        let by_user = format!("link:{user_id}");
        if let Some(seconds) = self.throttle.lock().unwrap().waiting(&by_user, now) { return Err(Refusal::Wait(seconds)); }
        let approved = self.lock().execute("UPDATE links SET approved_by = ?1 WHERE code = ?2 AND created_at >= ?3 AND approved_by IS NULL AND kind = ?4",
            params![user_id, clean_code(code), now - LINK_LIFETIME, kind])?;
        if approved == 0 {
            self.throttle.lock().unwrap().failed(&by_user, now);
            return Err(Refusal::No("notFound"));
        }
        Ok(())
    }

    /// The waiting device asks whether it was approved. `Ok(None)`: not yet. Once it
    /// was, it gets its key, exactly once.
    pub fn collect_link(&self, secret: &str) -> Result<Option<(String, Identity)>, Refusal> {
        if secret.len() > 100 { return Err(Refusal::No("expired")); }
        let now = self.now();
        let found: Option<(Option<String>, String, i64, String)> = self.lock().query_row("SELECT approved_by, device_name, created_at, kind FROM links WHERE secret_hash = ?1",
            params![hash_key(secret)], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).optional()?;
        let Some((approved_by, name, created_at, kind)) = found else { return Err(Refusal::No("expired")) };
        if now - created_at > LINK_LIFETIME {
            self.lock().execute("DELETE FROM links WHERE secret_hash = ?1", params![hash_key(secret)])?;
            return Err(Refusal::No("expired"));
        }
        let Some(user_id) = approved_by else { return Ok(None) };
        // Taken out first: two askers can't both get a key.
        if self.lock().execute("DELETE FROM links WHERE secret_hash = ?1", params![hash_key(secret)])? == 0 { return Err(Refusal::No("expired")); }
        let user: Option<(String, bool, bool)> = self.lock().query_row("SELECT name, is_admin, is_disabled FROM users WHERE id = ?1", params![user_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
        let Some((user_name, is_admin, false)) = user else { return Err(Refusal::No("expired")) };
        let (key, device_id) = self.add_device(&user_id, &name, &kind)?;
        Ok(Some((key, Identity { user_id, user_name, is_admin, device_id, kind })))
    }
}
