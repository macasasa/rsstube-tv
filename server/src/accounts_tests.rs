//! Users, sign-in, devices and linking, and libraries surviving a restart.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::json;

use crate::accounts::{BROWSER_IDLE, LINK_LIFETIME, Refusal, hash_password, verify_password};
use crate::database::Database;
use crate::library::model::Device;
use crate::library::remote::{Event, Handle, UserLibrary};
use crate::library::tests_support::{NOW, NoYouTube};

const PASSWORD: &str = "correct horse battery";

fn database(file: Option<&std::path::Path>) -> (Database, Arc<AtomicI64>) {
    let clock = Arc::new(AtomicI64::new(NOW));
    let ticking = clock.clone();
    (Database::open(file, Arc::new(move || ticking.load(Ordering::SeqCst))).unwrap(), clock)
}

fn no(word: &'static str) -> Refusal { Refusal::No(word) }

#[test]
fn passwords_are_kept_as_hashes_that_only_the_password_opens() {
    let stored = hash_password(PASSWORD);
    assert!(stored.starts_with("argon2id$19456,2,1$") && !stored.contains(PASSWORD));
    assert!(verify_password(PASSWORD, &stored));
    assert!(!verify_password("correct horse batterx", &stored));
    assert!(!verify_password("", &stored));
    // The same password twice is two different hashes.
    assert_ne!(stored, hash_password(PASSWORD));
    for damaged in ["", "argon2id$19456,2,1$salt", "bcrypt$1,2,3$c2FsdA$aGFzaA", "argon2id$0,0,0$c2FsdHNhbHQ$aGFzaA", "argon2id$x$!$!"] {
        assert!(!verify_password(PASSWORD, damaged), "{damaged}");
    }
}

#[test]
fn the_first_user_is_the_admin_and_only_admins_make_more() {
    let (db, _) = database(None);
    assert!(db.needs_setup().unwrap());
    assert_eq!(db.create_user("  ", PASSWORD, false, false), Err(no("empty")));
    assert_eq!(db.create_user("Robin", "short", false, false), Err(no("weak")));
    assert_eq!(db.create_user("Robin", "password", false, false), Err(no("weak")));
    assert_eq!(db.create_user("correct horse battery", PASSWORD, false, false), Err(no("weak")), "the name as the password");
    assert_eq!(db.create_user(&"n".repeat(41), PASSWORD, false, false), Err(no("long")));
    assert!(db.needs_setup().unwrap());
    let admin = db.create_user("  Robin   B ", PASSWORD, false, false).unwrap();
    assert!(!db.needs_setup().unwrap());
    // The setup page works once.
    assert_eq!(db.create_user("Intruder", PASSWORD, true, false), Err(no("notAllowed")));
    assert_eq!(db.create_user("ROBIN b", PASSWORD, false, true), Err(no("taken")));
    let kid = db.create_user("Mia", PASSWORD, false, true).unwrap();
    let users = db.users().unwrap();
    assert_eq!(users.as_array().unwrap().iter().map(|user| (user["name"].as_str().unwrap(), user["isAdmin"].as_bool().unwrap())).collect::<Vec<_>>(), [("Robin B", true), ("Mia", false)]);

    assert_eq!(db.rename_user(&kid, "robin b"), Err(no("taken")));
    assert_eq!(db.rename_user(&kid, "Mia M"), Ok(()));
    assert_eq!(db.rename_user("nobody", "X"), Err(no("notFound")));
    // There is always an admin who can sign in.
    assert_eq!(db.set_admin(&admin, false), Err(no("lastAdmin")));
    assert_eq!(db.set_disabled(&admin, true), Err(no("lastAdmin")));
    assert_eq!(db.delete_user(&admin), Err(no("lastAdmin")));
    db.set_admin(&kid, true).unwrap();
    db.set_disabled(&kid, true).unwrap();
    assert_eq!(db.set_admin(&admin, false), Err(no("lastAdmin")), "a disabled admin doesn't count");
    db.set_disabled(&kid, false).unwrap();
    assert_eq!(db.set_admin(&admin, false), Ok(()));
    assert_eq!(db.delete_user(&kid), Err(no("lastAdmin")));
    assert_eq!(db.delete_user(&admin), Ok(()));
    assert_eq!(db.users().unwrap().as_array().unwrap().len(), 1);
}

#[test]
fn signing_in_gives_a_key_and_guessing_is_slowed() {
    let (db, clock) = database(None);
    let admin = db.create_user("Robin", PASSWORD, false, false).unwrap();
    let (key, who) = db.sign_in("robin", PASSWORD, "  Firefox on the laptop ", "203.0.113.5").unwrap();
    assert_eq!((who.user_id.as_str(), who.is_admin, who.kind.as_str()), (admin.as_str(), true, "browser"));
    assert_eq!(db.identify(&key).unwrap(), Some(who.clone()));
    assert_eq!(db.identify("not a key").unwrap(), None);
    assert_eq!(db.identify(&"k".repeat(5000)).unwrap(), None);
    assert_eq!(db.devices(&admin).unwrap()[0]["name"], "Firefox on the laptop");
    // The key is nowhere in the file.
    let stored: String = db.lock().query_row("SELECT key_hash FROM devices", [], |row| row.get(0)).unwrap();
    assert!(stored != key && stored.len() == 64);

    // Wrong password and unknown name are told apart by nothing.
    assert_eq!(db.sign_in("Robin", "wrong password", "x", "203.0.113.6").unwrap_err(), no("wrong"));
    assert_eq!(db.sign_in("Nobody", PASSWORD, "x", "203.0.113.7").unwrap_err(), no("wrong"));
    // Five wrong tries for a name, then it waits, even with the right password.
    for _ in 0..4 { assert_eq!(db.sign_in("Robin", "wrong password", "x", "203.0.113.6").unwrap_err(), no("wrong")); }
    assert_eq!(db.sign_in("Robin", PASSWORD, "x", "203.0.113.9").unwrap_err(), Refusal::Wait(30));
    clock.fetch_add(31_000, Ordering::SeqCst);
    assert!(db.sign_in("Robin", PASSWORD, "x", "203.0.113.9").is_ok());
    // One address trying many names waits too; each further miss doubles the wait.
    for n in 0..5 { assert_eq!(db.sign_in(&format!("guess{n}"), "wrong password", "x", "198.51.100.9").unwrap_err(), no("wrong")); }
    assert_eq!(db.sign_in("Robin", PASSWORD, "x", "198.51.100.9").unwrap_err(), Refusal::Wait(30));
    clock.fetch_add(30_000, Ordering::SeqCst);
    assert_eq!(db.sign_in("guess5", "wrong password", "x", "198.51.100.9").unwrap_err(), no("wrong"));
    clock.fetch_add(30_000, Ordering::SeqCst);
    assert_eq!(db.sign_in("Robin", PASSWORD, "x", "198.51.100.9").unwrap_err(), Refusal::Wait(30));

    // A disabled user's password is as good as wrong, and their devices stop at once.
    let mia = db.create_user("Mia", PASSWORD, false, true).unwrap();
    let (mia_key, _) = db.sign_in("Mia", PASSWORD, "Tablet", "203.0.113.8").unwrap();
    db.set_disabled(&mia, true).unwrap();
    assert_eq!(db.identify(&mia_key).unwrap(), None);
    assert_eq!(db.sign_in("Mia", PASSWORD, "Tablet", "203.0.113.8").unwrap_err(), no("wrong"));
    db.set_disabled(&mia, false).unwrap();
    assert!(db.identify(&mia_key).unwrap().is_some());
}

#[test]
fn a_browser_left_unused_is_signed_out_and_a_new_password_signs_the_others_out() {
    let (db, clock) = database(None);
    let admin = db.create_user("Robin", PASSWORD, false, false).unwrap();
    let (laptop, laptop_id) = db.sign_in("Robin", PASSWORD, "Laptop", "a").map(|(key, who)| (key, who.device_id)).unwrap();
    let (phone, _) = db.sign_in("Robin", PASSWORD, "Phone", "a").unwrap();
    // Used within the month: still in. Each use counts.
    clock.fetch_add(BROWSER_IDLE - 1000, Ordering::SeqCst);
    assert!(db.identify(&laptop).unwrap().is_some());
    clock.fetch_add(2000, Ordering::SeqCst);
    assert!(db.identify(&laptop).unwrap().is_some());
    assert_eq!(db.identify(&phone).unwrap(), None, "unused for a month");
    assert_eq!(db.devices(&admin).unwrap().as_array().unwrap().len(), 1);

    let (phone, _) = db.sign_in("Robin", PASSWORD, "Phone", "a").unwrap();
    assert_eq!(db.set_password(&admin, "short", Some(&laptop_id)), Err(no("weak")));
    db.set_password(&admin, "a much better password", Some(&laptop_id)).unwrap();
    assert!(db.identify(&laptop).unwrap().is_some(), "the browser that changed it stays in");
    assert_eq!(db.identify(&phone).unwrap(), None);
    assert_eq!(db.sign_in("Robin", PASSWORD, "x", "b").unwrap_err(), no("wrong"));
    assert!(db.sign_in("Robin", "a much better password", "x", "b").is_ok());

    assert_eq!(db.rename_device(&admin, &laptop_id, "  Work laptop "), Ok(()));
    assert_eq!(db.rename_device(&admin, &laptop_id, " "), Err(no("empty")));
    assert_eq!(db.rename_device("someone else", &laptop_id, "Mine now"), Err(no("notFound")));
    assert_eq!(db.remove_device("someone else", &laptop_id), Err(no("notFound")));
    assert_eq!(db.remove_device(&admin, &laptop_id), Ok(()));
    assert_eq!(db.identify(&laptop).unwrap(), None);
}

#[test]
fn a_tv_is_linked_by_a_code_someone_signed_in_approves() {
    let (db, clock) = database(None);
    let admin = db.create_user("Robin", PASSWORD, false, false).unwrap();
    let (code, secret) = db.start_link("Living room TV", "app").unwrap();
    assert!(code.len() == 8 && code.chars().all(|character| "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(character)));
    assert_eq!(db.collect_link(&secret).unwrap(), None, "not approved yet");
    assert_eq!(db.collect_link("someone else's secret"), Err(no("expired")));
    // The code can't collect the key: only the device that asked can.
    assert_eq!(db.collect_link(&code), Err(no("expired")));
    assert_eq!(db.waiting_link(&code).unwrap(), "Living room TV");
    assert_eq!(db.approve_link(&admin, "AAAAAAAA", "app"), Err(no("notFound")));
    // As typed off the screen: lower case, with a dash.
    let typed = format!("{}-{}", code[..4].to_lowercase(), &code[4..]);
    assert_eq!(db.approve_link(&admin, &typed, "app"), Ok(()));
    assert_eq!(db.approve_link(&admin, &code, "app"), Err(no("notFound")), "a code is approved once");
    let (key, who) = db.collect_link(&secret).unwrap().unwrap();
    assert_eq!((who.user_id.as_str(), who.kind.as_str()), (admin.as_str(), "app"));
    assert_eq!(db.collect_link(&secret), Err(no("expired")), "and its key is handed out once");
    // A linked device doesn't end with time; it ends when revoked.
    clock.fetch_add(BROWSER_IDLE * 12, Ordering::SeqCst);
    assert_eq!(db.identify(&key).unwrap().map(|who| who.device_id), Some(who.device_id.clone()));
    db.remove_device(&admin, &who.device_id).unwrap();
    assert_eq!(db.identify(&key).unwrap(), None);

    // A code not approved in ten minutes is gone; approving it then is refused.
    let (late, late_secret) = db.start_link("Bedroom TV", "app").unwrap();
    clock.fetch_add(LINK_LIFETIME + 1, Ordering::SeqCst);
    assert_eq!(db.approve_link(&admin, &late, "app"), Err(no("notFound")));
    assert_eq!(db.collect_link(&late_secret), Err(no("expired")));
    // Approved by someone since disabled: no key.
    let mia = db.create_user("Mia", PASSWORD, false, true).unwrap();
    let (code, secret) = db.start_link("Tablet", "app").unwrap();
    db.approve_link(&mia, &code, "app").unwrap();
    db.set_disabled(&mia, true).unwrap();
    assert_eq!(db.collect_link(&secret), Err(no("expired")));
    // Strangers can ask for codes, but only so many wait at once, and guessing codes is slowed.
    clock.fetch_add(LINK_LIFETIME + 1, Ordering::SeqCst);
    for _ in 0..20 { db.start_link("x", "app").unwrap(); }
    assert_eq!(db.start_link("one too many", "app").unwrap_err(), no("tooMany"));
    for _ in 0..4 { let _ = db.approve_link(&admin, "ZZZZZZZZ", "app"); }
    assert!(matches!(db.approve_link(&admin, "ZZZZZZZZ", "app"), Err(Refusal::Wait(_))));
}

#[test]
fn a_library_is_written_row_by_row_and_survives_a_restart() {
    let directory = std::env::temp_dir().join(format!("rsstube-test-{}", crate::library::session::uuid()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("rsstube.db");
    let (user, tv);
    {
        let (db, _) = database(Some(&file));
        user = db.create_user("Robin", PASSWORD, false, false).unwrap();
        tv = db.sign_in("Robin", PASSWORD, "TV", "a").unwrap().1.device_id;
        let library = Handle::new(db.load_library(&user).unwrap(), Arc::new(NoYouTube), Arc::new(|| NOW), Arc::new(|_: &Event| {}));
        library.with(&tv, |session| {
            session.import_backup(include_str!("../tests/fixtures/library-from-js.json")).unwrap();
            session.set_filter(&json!({ "show": "all", "layout": "grid" }));
        });
        // Everything is new: two profiles, a channel, two videos, a playlist, its item, and the TV's place.
        assert_eq!(db.save_library(&user, &library.snapshot()).unwrap(), 8);
        assert_eq!(db.save_library(&user, &library.snapshot()).unwrap(), 0, "nothing changed, nothing written");
        // One video watched is one row.
        library.with(&tv, |session| session.set_watched(&["video2_____".to_string()], true));
        assert_eq!(db.save_library(&user, &library.snapshot()).unwrap(), 1);
        // A playlist deleted takes its item with it: two rows gone.
        let playlist = library.snapshot().data.playlists[0].id.clone();
        library.with(&tv, |session| session.delete_playlist(&playlist));
        assert_eq!(db.save_library(&user, &library.snapshot()).unwrap(), 2);
        db.backup_to(&directory.join("copy.db")).unwrap();
    }
    for name in ["rsstube.db", "copy.db"] {
        let (db, _) = database(Some(&directory.join(name)));
        let loaded = db.load_library(&user).unwrap();
        assert_eq!(loaded.data.profiles.iter().map(|profile| profile.name.as_str()).collect::<Vec<_>>(), ["", "Mia"], "in the order they were made");
        assert_eq!((loaded.data.channels.len(), loaded.data.videos.len(), loaded.data.playlists.len(), loaded.data.items.len()), (1, 2, 0, 0));
        assert!(loaded.data.videos.iter().find(|video| video.video_id == "video2_____").unwrap().is_watched);
        assert_eq!(loaded.devices[&tv].filters["default"]["layout"], "grid");
        assert_eq!(db.save_library(&user, &loaded).unwrap(), 0, "what was read is what is there");
    }
    // A user who never had a library gets an empty one; one deleted while open saves nothing.
    let (db, _) = database(Some(&file));
    let mia = db.create_user("Mia", PASSWORD, false, true).unwrap();
    let empty = db.load_library(&mia).unwrap();
    assert_eq!((empty.data.profiles.len(), empty.devices.len()), (1, 0));
    assert_eq!(db.save_library(&mia, &empty).unwrap(), 1);
    db.delete_user(&mia).unwrap();
    assert_eq!(db.save_library(&mia, &empty).unwrap(), 0);
    assert_eq!(db.lock().query_row("SELECT COUNT(*) FROM records WHERE user_id = ?1", [&mia], |row| row.get::<_, i64>(0)).unwrap(), 0, "the library went with the user");
    // A device revoked while its library is open isn't written back.
    let mut library = db.load_library(&user).unwrap();
    library.devices.insert("gone".into(), Device::default());
    db.save_library(&user, &library).unwrap();
    assert!(!db.load_library(&user).unwrap().devices.contains_key("gone"));
    // A file from a newer server is refused rather than guessed at.
    db.lock().pragma_update(None, "user_version", 99).unwrap();
    drop(db);
    assert!(Database::open(Some(&file), Arc::new(|| NOW)).is_err());
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_row_this_server_cannot_read_is_left_alone() {
    let (db, _) = database(None);
    let user = db.create_user("Robin", PASSWORD, false, false).unwrap();
    db.save_library(&user, &UserLibrary::empty(NOW)).unwrap();
    db.lock().execute("INSERT INTO records (user_id, kind, id, position, body) VALUES (?1, 'video', 'default|broken', 5, 'not json'), (?1, 'future', 'x', 6, '{}')", [&user]).unwrap();
    let loaded = db.load_library(&user).unwrap();
    assert_eq!(loaded.data.videos.len(), 0);
    db.save_library(&user, &loaded).unwrap();
    assert_eq!(db.lock().query_row("SELECT COUNT(*) FROM records WHERE user_id = ?1", [&user], |row| row.get::<_, i64>(0)).unwrap(), 3);
}

#[test]
fn the_servers_own_settings_are_kept_and_put_back() {
    let (db, _) = database(None);
    assert_eq!(db.setting("updateCheck").unwrap(), None);
    db.set_setting("updateCheck", Some("off")).unwrap();
    db.set_setting("updateCheck", Some("off")).unwrap();
    assert_eq!(db.setting("updateCheck").unwrap().as_deref(), Some("off"));
    db.set_setting("updateCheck", None).unwrap();
    assert_eq!(db.setting("updateCheck").unwrap(), None);
}

/// A file written before change numbers existed is upgraded in place, and a mirror
/// gets all of it.
#[test]
fn a_file_from_before_change_numbers_is_upgraded_and_read_whole() {
    let directory = std::env::temp_dir().join(format!("rsstube-upgrade-{}", crate::library::session::uuid()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("rsstube.db");
    {
        let connection = rusqlite::Connection::open(&file).unwrap();
        connection.execute_batch(crate::database::MIGRATIONS[0]).unwrap();
        connection.pragma_update(None, "user_version", 1).unwrap();
        connection.execute("INSERT INTO users (id, name, name_key, is_admin, created_at) VALUES ('u', 'Robin', 'robin', 1, 0)", []).unwrap();
        connection.execute(r#"INSERT INTO records (user_id, kind, id, position, body) VALUES ('u', 'profile', 'default', 1, '{"id":"default","name":"","isKid":false,"settings":{"pin":{"salt":"s","hash":"h"}},"createdAt":0}')"#, []).unwrap();
    }
    let (db, _) = database(Some(&file));
    assert_eq!(db.lock().query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), crate::database::MIGRATIONS.len() as i64);
    let all = db.records("u", 0, None, None, 10).unwrap().unwrap();
    assert_eq!((all.reset, all.records.len()), (true, 1));
    assert_eq!(db.load_library("u").unwrap().data.profiles[0].sort_index, None);
    drop(db);
    std::fs::remove_dir_all(&directory).unwrap();
}
