//! The queue and who keeps what, with the test playing the worker.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::media::tests::{mp4, sharp};
use crate::database::Database;
use crate::downloads::{BUSY_PAUSES, Downloads, LEASE, Outcome, Progress, Sent};
use crate::library::session::uuid;
use crate::library::tests_support::{NOW, NoYouTube};
use crate::media::Media;

const A: &str = "aaaaaaaaaaa";
const B: &str = "bbbbbbbbbbb";
const TOOL: &str = "yt-dlp 2026.12.14";
const HOUR: i64 = 60 * 60 * 1000;

struct House { root: PathBuf, database: Arc<Database>, now: Arc<AtomicI64>, media: Arc<Media>, downloads: Downloads, robin: String, sam: String }

impl House {
    fn new() -> House {
        let now = Arc::new(AtomicI64::new(NOW));
        let clock = now.clone();
        let database = Arc::new(Database::open(None, Arc::new(move || clock.load(Ordering::SeqCst))).unwrap());
        let root = std::env::temp_dir().join(format!("rsstube-downloads-test-{}", uuid()));
        let media = Arc::new(Media::new(database.clone(), Arc::new(NoYouTube), Some(root.clone())));
        let downloads = Downloads::new(database.clone(), media.clone());
        let robin = database.create_user("Robin", "correct horse battery", true, false).unwrap();
        let sam = database.create_user("Sam", "correct horse battery", false, true).unwrap();
        let house = House { root, database, now, media, downloads, robin, sam };
        // The room a test has shouldn't hang on the disk it runs on.
        assert_eq!(house.downloads.set_settings(&json!({ "on": true, "limitGB": 5, "freeGB": 0 })).unwrap(), Ok(()));
        house
    }
    fn later(&self, time: i64) { self.now.fetch_add(time, Ordering::SeqCst); }
    fn want(&self, user: &str, ids: &[&str]) { self.downloads.keep(user, &ids.iter().map(|id| (id.to_string(), format!("Title {id}"), "Channel".to_string())).collect::<Vec<_>>(), 0).unwrap(); }
    fn claim_with(&self, worker: &str, tool: &str) -> Option<(i64, String)> {
        self.downloads.claim(worker, tool, false, Duration::ZERO).unwrap().map(|job| (job["id"].as_i64().unwrap(), job["videoID"].as_str().unwrap().to_string()))
    }
    fn claim(&self) -> Option<(i64, String)> { self.claim_with("worker", TOOL) }
    fn send(&self, job: i64, kind: Sent, bytes: &[u8]) -> Outcome { self.downloads.receive(job, "worker", kind, bytes.len() as u64, &mut &bytes[..]).unwrap() }
    /// Does the next job as a worker would.
    fn download(&self) -> String {
        let (job, id) = self.claim().expect("a job");
        assert_eq!(self.send(job, Sent::Video, &good()), Outcome::Taken);
        assert_eq!(self.downloads.finish(job, "worker", &Value::Null).unwrap(), Outcome::Taken);
        self.later(60_000);
        id
    }
    fn fail(&self, reason: &str) -> Outcome { let (job, _) = self.claim().expect("a job"); let outcome = self.downloads.fail(job, "worker", reason, 0, 0).unwrap(); self.later(60_000); outcome }
    fn states(&self, user: &str) -> Vec<(String, String, Value)> {
        self.downloads.list(user, false).unwrap()["videos"].as_array().unwrap().iter().map(|video| (video["videoID"].as_str().unwrap().into(), video["state"].as_str().unwrap().into(), video["reason"].clone())).collect()
    }
    fn holds(&self) -> Value { self.downloads.list(&self.robin, false).unwrap()["holds"]["reason"].clone() }
}

impl Drop for House { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

fn good() -> Vec<u8> { mp4(b"avc1", b"mp4a", true, b"picture") }
fn state(id: &str, state: &str, reason: Value) -> (String, String, Value) { (id.into(), state.into(), reason) }

#[test]
fn a_video_is_asked_for_downloaded_and_there() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    let (job, id) = house.claim().unwrap();
    assert_eq!(id, A, "in the order they were asked for");
    assert_eq!(house.claim_with("another", TOOL), None, "one at a time, whoever asks");
    assert!(house.downloads.progress(job, "worker", Progress::new(50, 100, 0, "")).unwrap());
    assert_eq!(house.downloads.list(&house.robin, false).unwrap()["videos"][0]["done"], 50);
    assert_eq!(house.send(job, Sent::Video, &good()), Outcome::Taken);
    let captions = br#"{"events":[{"tStartMs":0,"dDurationMs":2000,"segs":[{"utf8":"Hello"}]}]}"#;
    assert_eq!(house.send(job, Sent::Captions { language: "en".into(), is_generated: false }, captions), Outcome::Taken);
    assert_eq!(house.send(job, Sent::Captions { language: "en".into(), is_generated: true }, captions), Outcome::Taken);
    assert_eq!(house.send(job, Sent::Captions { language: "../../x".into(), is_generated: true }, captions), Outcome::No("bad"));
    let said = json!({ "title": "From the tool", "channelTitle": "Channel", "channelID": "UC4QobU6STFB0P71PMvOGN5A", "publishedAt": 1_773_446_400_000i64 });
    assert_eq!(house.downloads.finish(job, "worker", &said).unwrap(), Outcome::Taken);
    assert!(house.media.holds(A));
    assert!(house.media.artifact(A, "video").unwrap().unwrap().path.ends_with(format!("Channel [UC4QobU6STFB0P71PMvOGN5A]/Season 2026/2026-03-14 - From the tool [{A}].mp4")));
    let sources = house.media.sources(A, false).unwrap();
    let kinds: Vec<&Value> = sources["sources"][0]["captions"].as_array().unwrap().iter().map(|track| &track["kind"]).collect();
    assert_eq!(kinds, [&Value::Null, &json!("asr")]);
    assert_eq!(std::fs::read_dir(house.root.join("tmp")).unwrap().count(), 0);
    // YouTube gets a moment's rest before the next one.
    assert_eq!(house.claim(), None);
    house.later(60_000);
    assert_eq!(house.claim().unwrap().1, B);
    assert_eq!(house.states(&house.robin), [state(B, "downloading", Value::Null), state(A, "onServer", Value::Null)]);
}

#[test]
fn one_copy_goes_when_nobody_keeps_it_any_more() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    house.want(&house.sam, &[A]);
    house.download();
    assert_eq!(house.claim(), None, "asked for twice, downloaded once");
    let film = house.media.artifact(A, "video").unwrap().unwrap().path;
    house.downloads.let_go(&house.robin, &[A.into()]).unwrap();
    assert!(house.media.holds(A) && film.is_file(), "Sam keeps it");
    assert_eq!((house.states(&house.robin).len(), house.states(&house.sam).len()), (0, 1));
    house.downloads.let_go(&house.sam, &[A.into()]).unwrap();
    assert!(!house.media.holds(A) && !film.exists());
    // One asked for and let go of again before its turn is never fetched.
    house.want(&house.robin, &[B]);
    house.downloads.let_go(&house.robin, &[B.into()]).unwrap();
    assert_eq!(house.claim(), None);
}

#[test]
fn a_worker_that_goes_quiet_loses_its_job_and_one_that_returns_starts_it_again() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    let (first, _) = house.claim().unwrap();
    house.later(LEASE - 1);
    assert_eq!(house.claim_with("another", TOOL), None);
    house.downloads.progress(first, "worker", Progress::new(1, 2, 0, "")).unwrap();
    house.later(LEASE - 1);
    assert_eq!(house.claim_with("another", TOOL), None, "it was heard from since");
    house.later(2);
    assert_eq!(house.claim_with("another", TOOL).unwrap().1, A);
    // The first one comes back late: what it did counts for nothing.
    assert!(!house.downloads.progress(first, "worker", Progress::new(2, 2, 0, "")).unwrap());
    assert_eq!(house.send(first, Sent::Video, &good()), Outcome::Cancelled);
    assert_eq!(house.downloads.finish(first, "worker", &Value::Null).unwrap(), Outcome::Cancelled);
    // Restarted, a worker has nothing running: it gets its job again at once.
    assert_eq!(house.claim_with("another", TOOL).unwrap().1, A);
}

#[test]
fn a_video_let_go_of_while_it_downloads_stops_the_worker() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    let (job, _) = house.claim().unwrap();
    house.send(job, Sent::Video, &good());
    house.downloads.let_go(&house.robin, &[A.into()]).unwrap();
    assert!(!house.downloads.progress(job, "worker", Progress::new(1, 2, 0, "")).unwrap());
    assert_eq!(house.downloads.finish(job, "worker", &Value::Null).unwrap(), Outcome::Cancelled);
    assert!(!house.media.holds(A));
    assert_eq!(std::fs::read_dir(house.root.join("tmp")).unwrap().count(), 0);
}

#[test]
fn youtube_saying_no_stops_the_queue_longer_each_time() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    house.fail("busy");
    assert_eq!((house.claim(), house.holds()), (None, json!("busy")));
    // `fail` lets a minute go by.
    for pause in [BUSY_PAUSES[0], BUSY_PAUSES[1], BUSY_PAUSES[2], BUSY_PAUSES[2]] {
        house.later(pause - 60_001);
        assert_eq!(house.claim(), None);
        house.later(2);
        house.fail("busy");
    }
    house.later(BUSY_PAUSES[2]);
    assert_eq!(house.download(), A, "it goes on where it was, and no try was used up");
    // One that came: the next refusal is a first one again.
    house.fail("busy");
    house.later(BUSY_PAUSES[0] - 60_000);
    assert_eq!(house.download(), B);
}

#[test]
fn one_that_cant_be_had_is_said_and_the_rest_goes_on() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    house.fail("gone");
    assert_eq!(house.download(), B);
    assert_eq!(house.states(&house.robin), [state(A, "failed", json!("gone")), state(B, "onServer", Value::Null)]);
    assert_eq!(house.claim(), None, "it isn't tried again by itself");
    house.want(&house.robin, &[A]);
    assert_eq!(house.claim().unwrap().1, A, "asked for again, it is");
}

#[test]
fn a_change_at_youtube_waits_for_a_newer_tool() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    house.fail("update");
    assert_eq!(house.states(&house.robin), [state(A, "waiting", json!("update"))]);
    house.later(48 * HOUR);
    assert_eq!(house.claim(), None, "the same tool would fail the same way");
    assert_eq!(house.claim_with("worker", "yt-dlp 2026.12.15").unwrap().1, A);
}

#[test]
fn a_failure_nobody_knows_is_tried_a_few_times() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    for _ in 0..2 { house.fail("something new"); assert_eq!(house.claim(), None); house.later(2 * HOUR); }
    house.fail("something new");
    assert_eq!(house.states(&house.robin), [state(A, "failed", json!("tool"))]);
    // No network is nobody's fault: that can go on for as long as it takes.
    house.want(&house.robin, &[B]);
    for _ in 0..10 { house.fail("offline"); house.later(HOUR); }
    assert_eq!(house.claim().unwrap().1, B);
}

#[test]
fn nothing_is_added_past_the_limit() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    let (job, _) = house.claim().unwrap();
    assert_eq!(house.downloads.receive(job, "worker", Sent::Video, 5_000_000_001, &mut &b""[..]).unwrap(), Outcome::No("full"));
    house.downloads.fail(job, "worker", "full", 6_000_000_000, 0).unwrap();
    house.later(60_000);
    assert_eq!(house.download(), B, "a smaller one still fits");
    assert_eq!((house.claim(), house.states(&house.robin)[0].2.clone()), (None, json!("full")));
    house.downloads.set_settings(&json!({ "limitGB": 7 })).unwrap().unwrap();
    // The disk the test runs on may be fuller than that.
    if house.media.space().unwrap().1.is_none_or(|free| free > 7_000_000_000) { assert_eq!(house.claim().unwrap().1, A); }
}

#[test]
fn a_file_cut_off_or_not_for_every_app_is_never_kept() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    let (job, _) = house.claim().unwrap();
    assert_eq!(house.downloads.receive(job, "worker", Sent::Video, 5000, &mut &good()[..]).unwrap(), Outcome::No("cutOff"));
    house.send(job, Sent::Video, &mp4(b"av01", b"mp4a", true, b""));
    assert_eq!(house.downloads.finish(job, "worker", &Value::Null).unwrap(), Outcome::No("codec"));
    assert_eq!(house.states(&house.robin), [state(A, "failed", json!("unplayable"))]);
    assert_eq!((house.media.holds(A), std::fs::read_dir(house.root.join("tmp")).unwrap().count()), (false, 0));
}

#[test]
fn settings_are_set_whole_and_downloads_need_a_limit() {
    let house = House::new();
    for wrong in [json!({ "height": 2000 }), json!({ "limitGB": 0 }), json!({ "limitGB": -1 }), json!({ "freeGB": "much" })] { assert_eq!(house.downloads.set_settings(&wrong).unwrap(), Err("invalid"), "{wrong}"); }
    house.downloads.set_settings(&json!({ "on": false, "youtubeFirst": true, "height": 720 })).unwrap().unwrap();
    house.want(&house.robin, &[A]);
    assert_eq!((house.claim(), house.holds(), house.downloads.youtube_first().unwrap()), (None, json!("off"), true));
    assert_eq!(house.media.sources(A, true).unwrap()["sources"][0]["kind"], "youtube");
    let fresh = Arc::new(Database::open(None, Arc::new(|| NOW)).unwrap());
    let bare = Downloads::new(fresh.clone(), Arc::new(Media::new(fresh.clone(), Arc::new(NoYouTube), None)));
    assert_eq!(bare.set_settings(&json!({ "on": true, "limitGB": 5 })).unwrap(), Err("noFolder"));
    let root = std::env::temp_dir().join(format!("rsstube-downloads-test-{}", uuid()));
    let unlimited = Downloads::new(fresh.clone(), Arc::new(Media::new(fresh, Arc::new(NoYouTube), Some(root.clone()))));
    assert_eq!(unlimited.set_settings(&json!({ "on": true })).unwrap(), Err("noLimit"));
    let _ = std::fs::remove_dir_all(root);
    let _ = &house.database;
}

#[test]
fn a_screen_hears_how_fast_it_goes_and_when_the_next_one_comes() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    // A worker that was let in: without one nothing comes next.
    house.database.lock().execute("INSERT INTO devices (id, user_id, name, kind, key_hash, created_at, last_seen_at) VALUES ('worker', ?1, 'Downloader', 'worker', x'00', ?2, ?2)", rusqlite::params![house.robin, NOW]).unwrap();
    let list = || house.downloads.list(&house.robin, false).unwrap();
    let (job, _) = house.claim().unwrap();
    assert_eq!((&list()["videos"][0]["step"], &list()["nextIn"]), (&json!("asking"), &Value::Null), "nothing said yet");
    assert_eq!(list()["videos"][1]["step"], Value::Null, "the one that waits");
    house.downloads.progress(job, "worker", Progress::new(50, 100, 7, "downloading")).unwrap();
    let video = list()["videos"][0].clone();
    assert_eq!((&video["step"], &video["done"], &video["total"], &video["speed"]), (&json!("downloading"), &json!(50), &json!(100), &json!(7)));
    house.downloads.progress(job, "worker", Progress::new(50, 100, 7, "<b>")).unwrap();
    assert_eq!(list()["videos"][0]["step"], Value::Null, "only words the screens know");
    assert_eq!(house.send(job, Sent::Video, &good()), Outcome::Taken);
    assert_eq!(house.downloads.finish(job, "worker", &Value::Null).unwrap(), Outcome::Taken);
    // The pause between two videos has an end to show, and only while one waits for it.
    assert!((10_000..20_000).contains(&list()["nextIn"].as_i64().expect("a pause")));
    house.later(60_000);
    assert_eq!(list()["nextIn"], Value::Null);
    house.download();
    house.now.fetch_sub(60_000, Ordering::SeqCst);
    assert_eq!(list()["nextIn"], Value::Null, "nothing left to wait for");
}

#[test]
fn a_worker_that_keeps_saying_how_far_it_is_keeps_its_job() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    let (job, _) = house.claim().unwrap();
    for _ in 0..200 { house.later(1000); assert!(house.downloads.progress(job, "worker", Progress::new(1, 2, 1, "downloading")).unwrap()); }
    assert_eq!(house.claim_with("another", TOOL), None);
    house.later(LEASE + 1);
    assert!(house.claim_with("another", TOOL).is_some(), "silent for too long");
}

#[test]
fn stopped_by_hand_nothing_new_starts_until_it_goes_on() {
    let house = House::new();
    house.want(&house.robin, &[A, B]);
    let (job, _) = house.claim().unwrap();
    house.downloads.stop(true).unwrap();
    assert!(house.downloads.progress(job, "worker", Progress::new(1, 2, 0, "")).unwrap(), "what is on its way is finished");
    assert_eq!(house.send(job, Sent::Video, &good()), Outcome::Taken);
    assert_eq!(house.downloads.finish(job, "worker", &Value::Null).unwrap(), Outcome::Taken);
    house.later(HOUR);
    assert_eq!((house.claim(), house.holds()), (None, json!("stopped")));
    assert_eq!(house.downloads.counts(&house.robin, false).unwrap(), json!({ "downloading": 0, "waiting": 1, "failed": 0 }));
    assert_eq!(house.downloads.counts(&house.sam, false).unwrap()["waiting"], 0, "what others keep is theirs to know");
    assert_eq!(house.downloads.counts(&house.sam, true).unwrap()["waiting"], 1);
    house.downloads.stop(false).unwrap();
    assert_eq!(house.claim().unwrap().1, B);
}

const FOUR_K: u64 = 2160;

impl House {
    fn want_in(&self, user: &str, id: &str, height: u64) { self.downloads.keep(user, &[(id.into(), format!("Title {id}"), "Channel".into())], height).unwrap(); }
    fn job(&self) -> Value { self.downloads.claim("worker", TOOL, false, Duration::ZERO).unwrap().expect("a job") }
    fn kinds(&self, id: &str) -> Vec<String> { self.media.sources(id, false).unwrap()["sources"].as_array().unwrap().iter().map(|source| source["kind"].as_str().unwrap().to_string()).collect() }
}

#[test]
fn a_sharper_file_lies_beside_the_one_every_app_plays() {
    let house = House::new();
    house.want_in(&house.robin, A, FOUR_K);
    let job = house.job();
    assert_eq!((&job["height"], &job["high"], &job["has"]), (&json!(1080), &json!(2160), &json!(false)));
    let id = job["id"].as_i64().unwrap();
    assert_eq!(house.send(id, Sent::Video, &good()), Outcome::Taken);
    assert_eq!(house.send(id, Sent::High, &sharp()), Outcome::Taken);
    assert_eq!(house.downloads.finish(id, "worker", &json!({ "high": "here" })).unwrap(), Outcome::Taken);
    assert_eq!(house.kinds(A), ["serverHigh", "server", "youtube"]);
    let source = house.media.sources(A, false).unwrap()["sources"][0].clone();
    assert_eq!((&source["url"], &source["mediaType"], &source["height"]), (&json!(format!("/media/{A}/video-high")), &json!("video/mp4; codecs=\"av01.0.12M.08, mp4a.40.2\""), &json!(2160)));
    assert_eq!(house.downloads.list(&house.robin, false).unwrap()["videos"][0]["height"], 2160);
    assert!(house.media.artifact(A, "video-high").unwrap().is_some());
    // Asked for again it is there; and with nobody left, both files go.
    house.later(60_000);
    house.want_in(&house.robin, A, FOUR_K);
    assert_eq!(house.claim(), None);
    let path = house.media.artifact(A, "video-high").unwrap().unwrap().path;
    house.downloads.let_go(&house.robin, &[A.into()]).unwrap();
    assert!(!path.exists() && !house.media.holds(A));
}

#[test]
fn a_video_that_is_there_gets_only_the_sharper_file() {
    let house = House::new();
    house.want(&house.robin, &[A]);
    assert_eq!(house.download(), A);
    house.want(&house.robin, &[A]);
    assert_eq!(house.claim(), None, "in the server's own quality it is there");
    house.want_in(&house.robin, A, FOUR_K);
    let job = house.job();
    assert_eq!(job["has"], true);
    assert!(house.media.holds(A), "it plays meanwhile");
    // YouTube has none: said once, and never asked again.
    assert_eq!(house.downloads.finish(job["id"].as_i64().unwrap(), "worker", &json!({ "high": "none" })).unwrap(), Outcome::Taken);
    assert_eq!((house.kinds(A), house.states(&house.robin)[0].1.as_str()), (vec!["server".to_string(), "youtube".to_string()], "onServer"));
    house.later(60_000);
    house.want_in(&house.robin, A, FOUR_K);
    assert_eq!(house.claim(), None);
}

#[test]
fn what_stops_the_sharper_file_keeps_the_other_one() {
    let house = House::new();
    house.want_in(&house.robin, A, FOUR_K);
    let id = house.job()["id"].as_i64().unwrap();
    house.send(id, Sent::Video, &good());
    house.downloads.finish(id, "worker", &json!({ "high": "busy" })).unwrap();
    assert_eq!((house.media.holds(A), house.holds()), (true, json!("busy")), "YouTube's no counts for the whole queue");
    house.later(BUSY_PAUSES[0] + 60_000);
    let job = house.job();
    assert_eq!((&job["has"], &job["high"]), (&json!(true), &json!(2160)), "only what is missing");
    // A file that isn't what it should be is left out, and the job is done.
    let id = job["id"].as_i64().unwrap();
    house.send(id, Sent::High, b"not a video");
    house.downloads.finish(id, "worker", &json!({ "high": "here" })).unwrap();
    assert_eq!((house.kinds(A).len(), house.claim()), (2, None));
}

#[test]
fn the_best_anyone_asked_for_is_what_is_brought() {
    let house = House::new();
    house.want_in(&house.robin, A, 1440);
    house.want_in(&house.sam, A, FOUR_K);
    house.want(&house.robin, &[A]);
    assert_eq!(house.job()["high"], 2160);
    assert!(!house.downloads.set_list_quality(&house.robin, "list", 999).unwrap());
    assert!(house.downloads.set_list_quality(&house.robin, "list", FOUR_K).unwrap());
    assert_eq!((house.downloads.list_quality(&house.robin, "list").unwrap(), house.downloads.list_quality(&house.sam, "list").unwrap()), (2160, 0));
    house.downloads.set_list_quality(&house.robin, "list", 0).unwrap();
    assert_eq!(house.downloads.list_quality(&house.robin, "list").unwrap(), 0);
}

/// Converting an imported original is the house's own work, beside the queue that asks
/// YouTube: it waits for none of YouTube's pauses, stops none of them, and goes only to a
/// worker that says it converts.
#[test]
fn a_conversion_goes_to_a_worker_that_converts_and_never_waits_for_youtube() {
    let house = House::new();
    house.database.lock().execute("INSERT INTO jobs (kind, queue, video_id, title, channel_title, state, created_at, height) VALUES ('convert', 'local', ?1, 'Mine', '', 'queued', ?2, 1080)", rusqlite::params![A, NOW]).unwrap();
    house.want(&house.robin, &[B]);
    let (job, id) = house.claim().expect("the download");
    assert_eq!(id, B);
    // YouTube said no: its queue stops for a while.
    assert_eq!(house.downloads.fail(job, "worker", "busy", 0, 0).unwrap(), Outcome::Taken);
    assert_eq!(house.claim(), None, "an older worker gets nothing, and YouTube's queue waits");
    let job = house.downloads.claim("worker", TOOL, true, Duration::ZERO).unwrap().expect("the conversion");
    assert_eq!((&job["kind"], &job["videoID"], &job["height"]), (&json!("convert"), &json!(A), &json!(1080)));
    // A word from YouTube can't come from a conversion: it is a failed try, and pauses nothing more.
    let paused = house.database.setting("downloadsPausedUntil").unwrap();
    assert_eq!(house.downloads.fail(job["id"].as_i64().unwrap(), "worker", "busy", 0, 0).unwrap(), Outcome::Taken);
    assert_eq!(house.database.setting("downloadsPausedUntil").unwrap(), paused);
    let reason: String = house.database.lock().query_row("SELECT reason FROM jobs WHERE video_id = ?1", [A], |row| row.get(0)).unwrap();
    assert_eq!(reason, "tool");
}
