//! The folder of videos: taking files in, a disk that goes away, and letting go.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::core::links::ChannelInput;
use crate::core::media::tests::mp4;
use crate::core::pages::{NamedSong, VideosPage, WatchVideo};
use crate::database::Database;
use crate::library::session::uuid;
use crate::library::tests_support::NOW;
use crate::media::{Folder, Media};
use crate::youtube::{ChannelInfo, ChannelVideos, Failure, FetchedPlaylist, Known, WatchPage, YouTube};

const VIDEO: &str = "jNQXAC9IVRw";
const CHANNEL: &str = "UC4QobU6STFB0P71PMvOGN5A";

/// A YouTube that knows one video and its picture, when it answers at all.
struct OneVideo(Mutex<Result<(), Failure>>);

impl YouTube for OneVideo {
    fn watch_page(&self, id: &str) -> Result<WatchPage, Failure> {
        (*self.0.lock().unwrap())?;
        Ok(WatchPage { video: (id == VIDEO).then(|| WatchVideo { video_id: id.into(), title: "Me at the zoo".into(), author_name: Some("jawed".into()), author_channel_id: Some(CHANNEL.into()), duration: Some(19.0) }), description: None, is_members_only: false })
    }
    fn thumbnail(&self, _: &str) -> Result<Vec<u8>, Failure> { (*self.0.lock().unwrap())?; Ok(vec![0xff, 0xd8, 1, 2, 3]) }
    fn channel_videos(&self, _: &str, _: bool, _: bool) -> Result<ChannelVideos, Failure> { Err(Failure::Offline) }
    fn members_only_ids(&self, _: &str) -> Result<Option<Vec<String>>, Failure> { Err(Failure::Offline) }
    fn resolve_channel(&self, _: &ChannelInput) -> Result<Option<ChannelInfo>, Failure> { Err(Failure::Offline) }
    fn named_song(&self, _: &str) -> Result<Option<NamedSong>, Failure> { Err(Failure::Offline) }
    fn playlist(&self, _: &str, _: Option<&Known>, _: bool) -> Result<FetchedPlaylist, Failure> { Err(Failure::Offline) }
    fn mix(&self, _: &str, _: Option<&str>) -> Result<FetchedPlaylist, Failure> { Err(Failure::Offline) }
    fn videos_page(&self, _: &str, _: Option<(&str, &str)>) -> Result<VideosPage, Failure> { Err(Failure::Offline) }
}

struct House { root: PathBuf, database: Arc<Database>, youtube: Arc<OneVideo>, now: Arc<AtomicI64>, media: Media }

impl House {
    fn new() -> House {
        let now = Arc::new(AtomicI64::new(NOW));
        let clock = now.clone();
        let database = Arc::new(Database::open(None, Arc::new(move || clock.load(Ordering::SeqCst))).unwrap());
        let root = std::env::temp_dir().join(format!("rsstube-media-test-{}", uuid()));
        let youtube = Arc::new(OneVideo(Mutex::new(Ok(()))));
        let media = Media::new(database.clone(), youtube.clone(), Some(root.clone()));
        House { root, database, youtube, now, media }
    }
    fn put(&self, name: &str, bytes: &[u8]) { fs::write(self.root.join("import").join(name), bytes).unwrap(); }
    /// Two rounds: a file is taken once it has stopped changing.
    fn settle(&self) { self.media.tend().unwrap(); self.media.tend().unwrap(); }
    fn refused(&self) -> Value { self.media.status().unwrap()["refused"].clone() }
    fn film(&self) -> PathBuf { self.media.artifact(VIDEO, "video").unwrap().unwrap().path }
}

impl Drop for House { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.root); } }

fn good() -> Vec<u8> { mp4(b"avc1", b"mp4a", true, b"picture") }

#[test]
fn a_file_put_in_import_is_taken_in_with_what_lies_beside_it() {
    let house = House::new();
    assert_eq!(house.media.folder(), Folder::Ready);
    house.put(&format!("whatever [{VIDEO}].mp4"), &good());
    house.put(&format!("whatever [{VIDEO}].en.json3"), json!({ "events": [{ "tStartMs": 0, "dDurationMs": 2000, "segs": [{ "utf8": "Hello" }] }] }).to_string().as_bytes());
    house.media.tend().unwrap();
    assert!(!house.media.holds(VIDEO), "it may still be copied");
    assert!(house.media.tend().unwrap());
    assert!(house.media.holds(VIDEO));
    let film = house.film();
    assert!(film.ends_with(format!("library/jawed [{CHANNEL}]/Season Unknown/Me at the zoo [{VIDEO}].mp4")), "{film:?}");
    assert_eq!(fs::read(&film).unwrap(), good());
    assert!(film.with_extension("en.json3").is_file() && film.with_extension("jpg").is_file(), "captions, and the picture from YouTube");
    assert_eq!(fs::read_dir(house.root.join("import")).unwrap().count(), 0);
    let sources = house.media.sources(VIDEO, false).unwrap();
    assert_eq!((sources["sources"][0]["kind"].as_str(), sources["sources"][1]["kind"].as_str()), (Some("server"), Some("youtube")));
    assert_eq!((&sources["sources"][0]["height"], &sources["sources"][0]["duration"], &sources["sources"][0]["captions"][0]["languageCode"]), (&json!(1080), &json!(90.5), &json!("en")));
    // A second one of the same video waits where it is and says so.
    house.put(&format!("again [{VIDEO}].mp4"), &good());
    house.settle();
    assert_eq!(house.refused(), json!([{ "name": format!("again [{VIDEO}].mp4"), "reason": "held" }]));
}

#[test]
fn a_file_that_cant_be_kept_stays_and_says_why() {
    let house = House::new();
    house.put("no id.mp4", &good());
    house.put(&format!("a [{VIDEO}].mp4"), &mp4(b"av01", b"mp4a", true, b""));
    house.put(&format!("b [{VIDEO}].mp4"), &mp4(b"avc1", b"mp4a", false, b"x"));
    house.put(&format!("c [{VIDEO}].mp4"), b"not a film");
    house.put(&format!("d [{VIDEO}].mkv"), b"another kind");
    house.put(&format!("e [{VIDEO}].en.json3"), b"{}");
    house.put(".hidden", b"");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", house.root.join("import").join(format!("link [{VIDEO}].mp4"))).unwrap();
    house.settle();
    let refused = house.refused();
    let reasons: Vec<&str> = refused.as_array().unwrap().iter().map(|file| file["reason"].as_str().unwrap()).collect();
    assert_eq!(reasons, ["codec", "indexLast", "notVideo", "unknownKind", "noVideo", "noID"]);
    assert!(!house.media.holds(VIDEO));
    assert_eq!(fs::read_dir(house.root.join("import")).unwrap().count(), 8, "nothing was moved or deleted");
}

#[test]
fn a_video_nobody_can_name_yet_waits_and_one_youtube_lost_is_named_by_its_file() {
    let house = House::new();
    *house.youtube.0.lock().unwrap() = Err(Failure::Offline);
    house.put(&format!("Old one [{VIDEO}].mp4"), &good());
    house.settle();
    assert_eq!(house.refused()[0]["reason"], "noDetails");
    *house.youtube.0.lock().unwrap() = Err(Failure::NotThere);
    house.settle();
    assert!(house.film().ends_with(format!("library/Unknown Channel/Season Unknown/Old one [{VIDEO}].mp4")));
    assert_eq!(house.refused(), json!([]));
}

#[test]
fn a_disk_that_goes_away_is_not_taken_for_an_empty_one() {
    let house = House::new();
    house.put(&format!("a [{VIDEO}].mp4"), &good());
    house.settle();
    let away = house.root.with_extension("away");
    fs::rename(&house.root, &away).unwrap();
    // What an unmounted disk leaves: an empty folder.
    fs::create_dir_all(&house.root).unwrap();
    house.now.fetch_add(2 * 60 * 60 * 1000, Ordering::SeqCst);
    assert!(house.media.tend().unwrap());
    assert_eq!((house.media.folder(), house.media.holds(VIDEO)), (Folder::Missing, false));
    assert_eq!(house.media.sources(VIDEO, false).unwrap(), json!({ "sources": [{ "kind": "youtube", "abilities": ["seek"] }] }));
    assert!(!house.media.remove(VIDEO).unwrap(), "nothing is removed from a disk that isn't there");
    assert_eq!(fs::read_dir(&house.root).unwrap().count(), 0, "and nothing is made in its place");
    // Nor after a restart.
    let restarted = Media::new(house.database.clone(), house.youtube.clone(), Some(house.root.clone()));
    assert_eq!(restarted.folder(), Folder::Missing);
    fs::remove_dir(&house.root).unwrap();
    fs::rename(&away, &house.root).unwrap();
    assert!(house.media.tend().unwrap());
    assert!(house.media.holds(VIDEO));
    assert_eq!(house.media.status().unwrap()["videos"][0]["state"], "present");
}

#[test]
fn a_lost_file_is_called_missing_and_comes_back_with_the_file() {
    let house = House::new();
    house.put(&format!("a [{VIDEO}].mp4"), &good());
    house.settle();
    let (film, aside) = (house.film(), house.root.join("aside.mp4"));
    fs::rename(&film, &aside).unwrap();
    house.media.noticed_missing();
    assert!(house.media.tend().unwrap());
    assert!(!house.media.holds(VIDEO));
    assert_eq!(house.media.status().unwrap()["videos"][0]["state"], "missing");
    fs::rename(&aside, &film).unwrap();
    house.now.fetch_add(2 * 60 * 60 * 1000, Ordering::SeqCst);
    assert!(house.media.tend().unwrap() && house.media.holds(VIDEO));
    // Or with a new one, put in import.
    fs::remove_file(&film).unwrap();
    house.media.noticed_missing();
    house.media.tend().unwrap();
    house.put(&format!("b [{VIDEO}].mp4"), &good());
    house.settle();
    assert!(house.media.holds(VIDEO) && house.film().is_file());
}

#[test]
fn files_an_older_library_file_knows_nothing_of_are_found_again() {
    let house = House::new();
    house.put(&format!("a [{VIDEO}].mp4"), &good());
    house.settle();
    let film = house.film();
    // The library file was put back from before: the folder is there, the rows aren't.
    let older = Arc::new(Database::open(None, Arc::new(|| NOW)).unwrap());
    let media = Media::new(older, house.youtube.clone(), Some(house.root.clone()));
    media.tend().unwrap();
    assert!(media.holds(VIDEO));
    assert_eq!(media.artifact(VIDEO, "video").unwrap().unwrap().path, film, "where it lay, under the name it had");
    let status = media.status().unwrap();
    assert_eq!((&status["videos"][0]["title"], &status["videos"][0]["channelTitle"], &status["videos"][0]["isImported"]), (&json!("Me at the zoo"), &json!("jawed"), &json!(true)));
}

#[test]
fn removing_a_video_takes_its_files_and_folders_and_nothing_else() {
    let house = House::new();
    house.put(&format!("a [{VIDEO}].mp4"), &good());
    house.settle();
    let film = house.film();
    let channel = film.ancestors().nth(2).unwrap().to_path_buf();
    fs::write(channel.join("notes.txt"), "someone's own").unwrap();
    assert!(house.media.remove(VIDEO).unwrap());
    assert!(!film.exists() && !film.parent().unwrap().exists());
    assert!(channel.join("notes.txt").is_file(), "a file that isn't the server's keeps its folder");
    assert!(!house.media.holds(VIDEO) && !house.media.remove(VIDEO).unwrap());
    assert_eq!(house.media.status().unwrap()["size"], 0);
}

#[test]
fn a_link_opens_one_file_until_it_ends() {
    let house = House::new();
    house.put(&format!("a [{VIDEO}].mp4"), &good());
    house.settle();
    let (film, picture) = (house.media.artifact(VIDEO, "video").unwrap().unwrap(), house.media.artifact(VIDEO, "thumbnail").unwrap().unwrap());
    let link = house.media.link(&film, "robin", "phone");
    assert!(house.media.link_opens(&link, &film));
    assert!(!house.media.link_opens(&link, &picture) && !house.media.link_opens("made up", &film));
    house.media.end_links("robin", Some("another"));
    assert!(house.media.link_opens(&link, &film));
    house.media.end_links("robin", Some("phone"));
    assert!(!house.media.link_opens(&link, &film));
    let link = house.media.link(&film, "robin", "phone");
    house.now.fetch_add(crate::media::LINK_LIFETIME, Ordering::SeqCst);
    assert!(!house.media.link_opens(&link, &film));
    for outside in ["../rsstube.db", "captions/../video", "captions/1x", "other", ""] { assert!(house.media.artifact(VIDEO, outside).unwrap().is_none(), "{outside}"); }
}
