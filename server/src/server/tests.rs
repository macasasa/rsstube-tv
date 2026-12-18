//! The server as its users meet it: over real HTTP, on this machine.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, Options};
use super::App;
use crate::database::Database;
use crate::library::tests_support::NoYouTube;

const PASSWORD: &str = "correct horse battery";

struct Running { app: Arc<App>, server: Arc<tiny_http::Server>, address: String, client: ureq::Agent, directory: std::path::PathBuf, github: Arc<FakeGitHub> }

/// GitHub as the tests have it: what it would answer, and how often it was asked.
#[derive(Default)]
struct FakeGitHub { answer: std::sync::Mutex<Option<String>>, asked: std::sync::atomic::AtomicUsize }

impl crate::updates::Releases for FakeGitHub {
    fn newest(&self) -> Option<String> {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.answer.lock().unwrap().clone()
    }
}

fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 }

fn start_in(directory: std::path::PathBuf, options: Options) -> Running {
    std::fs::create_dir_all(&directory).unwrap();
    let database = Arc::new(Database::open(Some(&directory.join("rsstube.db")), Arc::new(now)).unwrap());
    let github = Arc::new(FakeGitHub::default());
    let app = App::new(database, Arc::new(NoYouTube), github.clone(), Arc::new(now), Some(directory.join("media")));
    let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
    let address = format!("http://{}", server.server_addr());
    let (serving, listening, with) = (app.clone(), server.clone(), options);
    std::thread::spawn(move || http::serve(serving, listening, with));
    let client = ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(40))).build().into();
    Running { app, server, address, client, directory, github }
}

fn start() -> Running { start_in(std::env::temp_dir().join(format!("rsstube-server-test-{}", crate::library::session::uuid())), Options::default()) }

impl Drop for Running {
    fn drop(&mut self) {
        self.server.unblock();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// How a request says who it is.
enum As<'a> { Nobody, Key(&'a str), Cookie(&'a str), CookieFrom(&'a str, &'a str), CookieWithoutHeader(&'a str) }

impl Running {
    fn send(&self, method: &str, path: &str, who: As, body: Option<Value>) -> (u16, Value, Option<String>) {
        let url = format!("{}{path}", self.address);
        let with = |name: &str, value: String| (name.to_string(), value);
        let headers: Vec<(String, String)> = match who {
            As::Nobody => vec![],
            As::Key(key) => vec![with("Authorization", format!("Bearer {key}"))],
            As::Cookie(cookie) => vec![with("Cookie", format!("other=1; {cookie}")), with("X-RSSTube-Request", "1".into())],
            As::CookieFrom(cookie, origin) => vec![with("Cookie", cookie.into()), with("X-RSSTube-Request", "1".into()), with("Origin", origin.into())],
            As::CookieWithoutHeader(cookie) => vec![with("Cookie", cookie.into())],
        };
        let mut response = if method == "GET" {
            let mut request = self.client.get(&url);
            for (name, value) in &headers { request = request.header(name, value); }
            request.call().unwrap()
        } else {
            let mut request = self.client.post(&url);
            for (name, value) in &headers { request = request.header(name, value); }
            request.send(body.map(|body| body.to_string()).unwrap_or_default()).unwrap()
        };
        let cookie = response.headers().get("set-cookie").and_then(|value| value.to_str().ok()).map(|value| value.split(';').next().unwrap().to_string());
        let text = response.body_mut().read_to_string().unwrap();
        (response.status().as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null), cookie)
    }
    fn get(&self, path: &str, who: As) -> (u16, Value) { let (status, body, _) = self.send("GET", path, who, None); (status, body) }
    fn post(&self, path: &str, who: As, body: Value) -> (u16, Value) { let (status, body, _) = self.send("POST", path, who, Some(body)); (status, body) }
    /// A library call as a signed-in app makes it; the answer's `result`.
    fn library(&self, key: &str, method: &str, arguments: Value) -> Value {
        let (status, body) = self.post(&format!("/api/library/{method}"), As::Key(key), arguments);
        assert_eq!(status, 200, "{method}: {body}");
        body["result"].clone()
    }
    fn set_up(&self) -> String {
        let (status, body) = self.post("/api/setup", As::Nobody, json!({ "name": "Robin", "password": PASSWORD, "device": "Test app" }));
        assert_eq!(status, 200, "{body}");
        body["key"].as_str().unwrap().to_string()
    }
}

fn error(status: u16, word: &str) -> (u16, Value) { (status, json!({ "error": word })) }

#[test]
fn setup_happens_once_and_nothing_else_is_open() {
    let server = start();
    assert_eq!(server.get("/api/status", As::Nobody), (200, json!({ "name": "RSSTube", "version": env!("CARGO_PKG_VERSION"), "needsSetup": true, "downloads": false })));
    for path in ["/api/me", "/api/events", "/api/admin/users", "/api/library/state"] { assert_eq!(server.get(path, As::Nobody), error(401, "signIn"), "{path}"); }
    assert_eq!(server.post("/api/library/state", As::Key("made up"), json!([])), error(401, "signIn"));
    assert_eq!(server.get("/nothing-here", As::Nobody), error(404, "notFound"));
    // The server's own pages: files built into it, each under a policy that runs
    // only their own scripts and frames only YouTube's privacy-enhanced player.
    let pages = [("/", "text/html", "<div id=\"app\">"), ("/app.css", "text/css", "--red"), ("/app.js", "text/javascript", "import"),
        ("/base.js", "text/javascript", "X-RSSTube-Request"), ("/dialogs.js", "text/javascript", "showModal"), ("/gate.js", "text/javascript", "checkPIN"),
        ("/browse.js", "text/javascript", "setFilter"), ("/player.js", "text/javascript", "youtube-nocookie.com"), ("/account.js", "text/javascript", "/api/link/approve"),
        ("/add.js", "text/javascript", "subscribeReference"), ("/channels.js", "text/javascript", "unsubscribe"), ("/profiles.js", "text/javascript", "setListOption"),
        ("/updates.js", "text/javascript", "/api/admin/update"), ("/media.js", "text/javascript", "/api/admin/media"), ("/icon.svg", "image/svg+xml", "#E5312A")];
    for (path, kind, holds) in pages {
        let mut response = server.client.get(format!("{}{path}", server.address)).call().unwrap();
        assert_eq!(response.status().as_u16(), 200, "{path}");
        assert!(response.headers().get("content-type").unwrap().to_str().unwrap().starts_with(kind));
        let policy = response.headers().get("content-security-policy").unwrap().to_str().unwrap().to_string();
        assert!(policy.contains("default-src 'none'; script-src 'self'") && policy.contains("frame-src https://www.youtube-nocookie.com;") && policy.contains("connect-src 'self';"), "{policy}");
        assert_eq!(response.headers().get("x-frame-options").unwrap(), "DENY");
        assert!(response.body_mut().read_to_string().unwrap().contains(holds), "{path}");
    }
    // What the pages say in each language: there before anyone signs in, as the sign-in page is.
    for code in ["de", "es", "fr", "it", "ja", "pt"] {
        let mut response = server.client.get(format!("{}/lang/{code}.json", server.address)).call().unwrap();
        assert!(response.headers().get("content-type").unwrap().to_str().unwrap().starts_with("application/json"), "{code}");
        let table: Value = serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap();
        assert!(table.get("Sign In").is_some_and(Value::is_string), "{code}");
    }
    // The home-screen icon is a picture, not text: it arrives whole.
    let mut response = server.client.get(format!("{}/touch-icon.png", server.address)).call().unwrap();
    assert_eq!(response.headers().get("content-type").unwrap(), "image/png");
    assert_eq!(response.body_mut().read_to_vec().unwrap(), include_bytes!("pages/touch-icon.png"));
    for page in [include_str!("pages/app.js"), include_str!("pages/base.js"), include_str!("pages/dialogs.js"), include_str!("pages/gate.js"),
        include_str!("pages/browse.js"), include_str!("pages/player.js"), include_str!("pages/account.js"),
        include_str!("pages/add.js"), include_str!("pages/channels.js"), include_str!("pages/profiles.js"), include_str!("pages/updates.js")] {
        assert!(!page.contains("innerHTML") && !page.contains("outerHTML") && !page.contains("insertAdjacentHTML") && !page.contains("eval("), "pages are built from text, never from markup");
    }
    assert_eq!(server.post("/api/setup", As::Nobody, json!({ "name": "Robin", "password": "short" })), (200, json!({ "error": "weak" })));
    let key = server.set_up();
    assert_eq!(server.get("/api/status", As::Nobody).1["needsSetup"], false);
    assert_eq!(server.post("/api/setup", As::Nobody, json!({ "name": "Intruder", "password": PASSWORD })), (200, json!({ "error": "notAllowed" })));
    let (status, me) = server.get("/api/me", As::Key(&key));
    assert_eq!((status, &me["user"]["name"], &me["user"]["isAdmin"], &me["devices"][0]["name"]), (200, &json!("Robin"), &json!(true), &json!("Test app")));
    // Before sign-in only a little is read; what isn't JSON is refused.
    assert_eq!(server.post("/api/sign-in", As::Nobody, json!({ "name": "x".repeat(20_000) })), error(413, "tooBig"));
    let (status, _, _) = server.send("POST", "/api/sign-in", As::Nobody, None);
    assert_eq!(status, 200, "an empty body is no name and no password: wrong, not a crash");
    assert_eq!(server.send("GET", "/api/me", As::Key(&key), None).0, 200);
}

#[test]
fn the_interfaces_calls_work_as_they_did_in_the_app() {
    let server = start();
    let key = server.set_up();
    assert_eq!(server.library(&key, "state", json!([]))["hasChannels"], false);
    assert_eq!(server.library(&key, "importBackup", json!([include_str!("../../tests/fixtures/library-from-js.json")])), json!({}));
    let list = server.library(&key, "list", json!([{}]));
    assert_eq!((list["total"].as_u64(), list["sections"][0]["title"].as_str()), (Some(2), Some("Channel A")));
    assert_eq!(server.library(&key, "channels", json!([]))[0]["folder"], "Tech");
    server.library(&key, "setWatched", json!([["video2_____"], true]));
    assert_eq!(server.library(&key, "sidebar", json!([]))["counts"]["unwatched"], 1);
    assert_eq!(server.library(&key, "markAllWatched", json!([{ "type": "folder", "value": "Tech" }])), 1);
    server.library(&key, "saveProgress", json!(["video1_____", 42.9, 600]));
    assert_eq!(server.library(&key, "videoDTO", json!(["video1_____"]))["position"], 42.0);
    let created = server.library(&key, "createPlaylist", json!(["Evening", "music", "video1_____"]));
    assert_eq!(server.library(&key, "createPlaylist", json!(["evening"])), json!({ "error": "taken" }));
    assert_eq!(server.library(&key, "queue", json!(["video1_____", { "playlistID": created["id"] }]))["kind"], "music");
    assert_eq!(server.library(&key, "toggleItem", json!([created["id"], "video2_____"])), true);
    assert!(server.library(&key, "exportOPML", json!([])).as_str().unwrap().contains("<opml"));
    // Lyrics are asked for only once the profile says so, and only in a Music playlist.
    assert_eq!(server.library(&key, "lyricsRequest", json!(["video1_____", created["id"]])), Value::Null);
    server.library(&key, "setSettings", json!(["default", { "lyricsLookup": true }]));
    assert_eq!(server.library(&key, "lyricsRequest", json!(["video1_____", created["id"]])), json!({ "videoID": "video1_____", "title": "Video 1", "channel": "Channel A", "duration": 600.0 }));
    assert_eq!(server.library(&key, "lyricsRequest", json!(["video1_____", null])), Value::Null);
    assert_eq!(server.library(&key, "lookup", json!(["plain words"])), json!({ "error": "notYouTube" }));
    // YouTube can't be reached in this test: said as "offline", not as a failure of the call.
    assert_eq!(server.library(&key, "subscribe", json!(["@veritasium"])), json!({ "error": "offline" }));
    assert_eq!(server.library(&key, "refresh", json!([]))["offline"], true);
    assert_eq!(server.library(&key, "starterChannels", json!(["FI", "fi"])).as_array().unwrap().len(), 12);

    // A call that doesn't exist, and calls with the wrong arguments, are refused whole.
    assert_eq!(server.post("/api/library/dropEverything", As::Key(&key), json!([])), error(404, "notFound"));
    for (method, arguments) in [("setWatched", json!(["video2_____", true])), ("setWatched", json!([[1, 2], true])), ("videoDTO", json!([])), ("setKid", json!(["x", "yes"])),
        ("subscribeReference", json!([{ "page": "http://192.0.2.1/" }])), ("addVideo", json!([{ "videoID": "../x" }])), ("markAllWatched", json!(["all"])), ("state", json!({ "not": "a list" }))] {
        assert_eq!(server.post(&format!("/api/library/{method}"), As::Key(&key), arguments.clone()), error(400, "bad"), "{method} {arguments}");
    }

    // The player's rules.
    let rule = |name: &str, arguments: Value| server.post(&format!("/api/rules/{name}"), As::Key(&key), arguments).1["result"].clone();
    assert_eq!(rule("resumePosition", json!([125.7, 600])), 122.0);
    assert_eq!((rule("skipTap", json!([true])), rule("skipTap", json!([true])), rule("skipTap", json!([true]))["total"].clone()), (json!({ "seconds": 10, "total": 10 }), json!({ "seconds": 10, "total": 20 }), json!(35)));
    assert_eq!(rule("timestamps", json!(["0:00 Intro, 1:05 Next"])), json!([{ "index": 0, "length": 4, "seconds": 0 }, { "index": 12, "length": 4, "seconds": 65 }]));
    assert_eq!(rule("bestTrack", json!([[{ "languageCode": "en", "kind": "asr" }, { "languageCode": "en" }], null])), 1);
    assert_eq!(rule("bestTrack", json!([[], null])), -1);
    assert_eq!(rule("parseCaptions", json!([{ "events": [{ "tStartMs": 1000, "dDurationMs": 2000, "segs": [{ "utf8": "Hello" }] }] }])), json!([{ "start": 1.0, "end": 3.0, "text": "Hello" }]));
    assert_eq!(rule("parseCaptions", json!([{}])), Value::Null);
    // Lyrics fitted by captions: a made-up song, sung 12 s later in the video than the library has it.
    let sung = ["Paper lanterns drifting over the harbor wall", "Every window open to the evening rain", "Somebody is humming on the ferry home",
        "And the tide keeps counting what the day became", "Hold the light a little longer"];
    let lines: Vec<Value> = sung.iter().enumerate().map(|(index, text)| json!({ "start": 10.0 + index as f64 * 5.0, "end": 15.0 + index as f64 * 5.0, "text": text })).collect();
    let heard = json!({ "events": sung.iter().enumerate().map(|(index, text)| json!({ "tStartMs": 22_000 + index * 5000, "dDurationMs": 4000, "segs": [{ "utf8": text.to_lowercase() }] })).collect::<Vec<_>>() });
    let fitted = rule("fitLyrics", json!([lines, heard]));
    assert_eq!(fitted["timing"], json!({ "segments": [{ "from": 0.0, "shift": 12.0 }] }));
    assert_eq!((&fitted["lines"][0], fitted["lines"].as_array().unwrap().len()), (&json!({ "start": 22.0, "end": 27.0, "text": sung[0] }), 5));
    // The words alone get a time each; captions of something else fit nothing.
    let words: Vec<Value> = sung.iter().map(|text| json!({ "text": text })).collect();
    assert_eq!(rule("fitLyrics", json!([words, heard]))["timing"]["starts"].as_array().map(Vec::len), Some(5));
    assert_eq!(rule("fitLyrics", json!([lines, { "events": [] }])), Value::Null);
    assert_eq!(rule("lyricsTimingTracks", json!([[{ "languageCode": "de" }, { "languageCode": "en" }, { "languageCode": "en", "kind": "asr" }]])), json!([1, 2]));
    let sum = rule("mathQuestion", json!([]));
    assert_eq!(sum["answer"].as_u64(), Some(sum["a"].as_u64().unwrap() * sum["b"].as_u64().unwrap()));

    // The kid's PIN: guessed a few times, then even the right one waits.
    assert_eq!(server.library(&key, "createProfile", json!(["mia", true])), json!({ "error": "taken" }), "the library that came in already has a Mia");
    let kid = server.library(&key, "createProfile", json!(["Leo", true]))["id"].clone();
    assert_eq!(server.library(&key, "setPIN", json!([kid, "4821"])), json!({}));
    assert_eq!(server.library(&key, "checkPIN", json!(["4821", kid])), true);
    for guess in 0..5 { assert_eq!(server.library(&key, "checkPIN", json!([format!("{guess:04}"), kid])), false); }
    assert_eq!(server.library(&key, "checkPIN", json!(["4821", kid])), false);
    assert!(!server.library(&key, "state", json!([])).to_string().contains("salt"));
}

#[test]
fn a_tv_is_linked_and_keeps_its_own_place_and_screens_hear_of_changes() {
    let server = start();
    let phone = server.set_up();
    server.library(&phone, "importBackup", json!([include_str!("../../tests/fixtures/library-from-js.json")]));

    // The TV asks, shows the code; the phone approves; the TV collects its key, once.
    let (_, link) = server.post("/api/link/start", As::Nobody, json!({ "device": "Living room TV" }));
    let (code, secret) = (link["code"].as_str().unwrap(), link["secret"].as_str().unwrap());
    assert_eq!(link["expiresIn"], 600);
    assert_eq!(server.post("/api/link/collect", As::Nobody, json!({ "secret": secret })), (200, json!({ "waiting": true })));
    assert_eq!(server.post("/api/link/approve", As::Nobody, json!({ "code": code })), error(401, "signIn"));
    assert_eq!(server.post("/api/link/waiting", As::Key(&phone), json!({ "code": code })), (200, json!({ "device": "Living room TV" })));
    assert_eq!(server.post("/api/link/approve", As::Key(&phone), json!({ "code": code.to_lowercase() })), (200, json!({})));
    let (_, collected) = server.post("/api/link/collect", As::Nobody, json!({ "secret": secret }));
    let tv = collected["key"].as_str().unwrap().to_string();
    assert_eq!((&collected["user"]["name"], &collected["user"]["kind"]), (&json!("Robin"), &json!("app")));
    assert_eq!(server.post("/api/link/collect", As::Nobody, json!({ "secret": secret })), (200, json!({ "error": "expired" })));

    // One library, two places in it.
    server.library(&tv, "setFilter", json!([{ "show": "all", "layout": "grid" }]));
    assert_eq!(server.library(&phone, "state", json!([]))["filter"]["layout"], "shelves");
    assert_eq!(server.library(&tv, "list", json!([{}]))["total"], 2);

    // The TV asks what's new and waits; the phone marks a video watched; the TV hears at once.
    let (_, first) = server.get("/api/events", As::Key(&tv));
    assert_eq!(first["reset"], true);
    let cursor = first["cursor"].as_u64().unwrap();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| { let started = std::time::Instant::now(); (server.get(&format!("/api/events?after={cursor}"), As::Key(&tv)).1, started.elapsed()) });
        std::thread::sleep(Duration::from_millis(300));
        server.library(&phone, "setWatched", json!([["video2_____"], true]));
        let (heard, waited) = waiting.join().unwrap();
        assert_eq!(heard["notices"], json!([{ "name": "changed", "detail": "videos" }]));
        assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(5), "{waited:?}");
    });
    assert_eq!(server.library(&tv, "sidebar", json!([]))["counts"]["unwatched"], 1);
    // A number from another time (a restart): look at everything again.
    assert_eq!(server.get("/api/events?after=999999", As::Key(&tv)).1["reset"], true);

    // Revoked from the phone: the TV's key stops at once, and its place is forgotten.
    let (_, me) = server.get("/api/me", As::Key(&phone));
    let tv_id = me["devices"].as_array().unwrap().iter().find(|device| device["kind"] == "app" && device["name"] == "Living room TV").unwrap()["id"].clone();
    assert_eq!(server.post("/api/devices/rename", As::Key(&phone), json!({ "id": tv_id, "name": "Big TV" })), (200, json!({})));
    assert_eq!(server.post("/api/devices/remove", As::Key(&phone), json!({ "id": tv_id })), (200, json!({})));
    assert_eq!(server.get("/api/me", As::Key(&tv)), error(401, "signIn"));
    assert_eq!(server.post("/api/devices/remove", As::Key(&phone), json!({ "id": tv_id })), (200, json!({ "error": "notFound" })));
}

#[test]
fn a_browser_signs_in_with_a_cookie_no_other_site_can_use() {
    let server = start();
    server.set_up();
    let sign_in = json!({ "name": "Robin", "password": PASSWORD, "device": "Firefox", "cookie": true });
    // Asked for from somewhere that can't set the header: no cookie is made.
    assert_eq!(server.post("/api/sign-in", As::Nobody, sign_in.clone()), error(403, "notAllowed"));
    let (status, body, cookie) = server.send("POST", "/api/sign-in", As::Cookie("none=1"), Some(sign_in));
    let cookie = cookie.unwrap();
    assert_eq!((status, body.get("key"), &body["user"]["kind"]), (200, None, &json!("browser")), "the key is in the cookie only, where scripts can't read it");
    assert!(cookie.starts_with("rsstube="));

    assert_eq!(server.get("/api/me", As::Cookie(&cookie)).0, 200);
    assert_eq!(server.get("/api/me", As::CookieWithoutHeader(&cookie)).0, 200, "reading needs no header");
    // Changing does: another site's form or script has the cookie sent but can't add the header.
    assert_eq!(server.post("/api/library/clearHistory", As::CookieWithoutHeader(&cookie), json!([])), error(403, "notAllowed"));
    assert_eq!(server.post("/api/library/clearHistory", As::CookieFrom(&cookie, "https://evil.example"), json!([])), error(403, "notAllowed"));
    assert_eq!(server.post("/api/library/clearHistory", As::CookieFrom(&cookie, &server.address), json!([])).0, 200);
    assert_eq!(server.post("/api/library/clearHistory", As::Cookie(&cookie), json!([])).0, 200);

    // Changing the password needs the password, and signs the other browsers out.
    let (_, _, other) = server.send("POST", "/api/sign-in", As::Cookie("none=1"), Some(json!({ "name": "Robin", "password": PASSWORD, "cookie": true })));
    assert_eq!(server.post("/api/me/password", As::Cookie(&cookie), json!({ "current": "not it", "new": "a much better password" })), (200, json!({ "error": "wrong" })));
    assert_eq!(server.post("/api/me/password", As::Cookie(&cookie), json!({ "current": PASSWORD, "new": "a much better password" })), (200, json!({})));
    assert_eq!(server.get("/api/me", As::Cookie(&other.unwrap())), error(401, "signIn"));
    assert_eq!(server.get("/api/me", As::Cookie(&cookie)).0, 200);

    let (status, _, cleared) = server.send("POST", "/api/sign-out", As::Cookie(&cookie), Some(json!({})));
    assert_eq!((status, cleared.as_deref()), (200, Some("rsstube=")));
    assert_eq!(server.get("/api/me", As::Cookie(&cookie)), error(401, "signIn"));

    // Wrong passwords: after five from one address (the wrong "current" above was the first), it waits.
    for _ in 0..4 { assert_eq!(server.post("/api/sign-in", As::Nobody, json!({ "name": "Robin", "password": "a wrong guess" })), (200, json!({ "error": "wrong" }))); }
    let (status, body) = server.post("/api/sign-in", As::Nobody, json!({ "name": "Robin", "password": "a much better password" }));
    assert_eq!((status, &body["error"]), (429, &json!("wait")));
    assert!(body["seconds"].as_i64().unwrap() > 0);
}

#[test]
fn the_admin_manages_users_and_a_library_outlives_a_restart() {
    let directory = std::env::temp_dir().join(format!("rsstube-server-test-{}", crate::library::session::uuid()));
    let (admin_key, mia_key, mia_id);
    {
        let server = start_in(directory.clone(), Options::default());
        admin_key = server.set_up();
        let (_, created) = server.post("/api/admin/users/create", As::Key(&admin_key), json!({ "name": "Mia", "password": PASSWORD }));
        mia_id = created["id"].as_str().unwrap().to_string();
        mia_key = server.post("/api/sign-in", As::Nobody, json!({ "name": "mia", "password": PASSWORD, "device": "Tablet" })).1["key"].as_str().unwrap().to_string();
        // Mia is no admin.
        assert_eq!(server.get("/api/admin/users", As::Key(&mia_key)), error(403, "notAllowed"));
        assert_eq!(server.post("/api/admin/users/delete", As::Key(&mia_key), json!({ "id": mia_id })), error(403, "notAllowed"));
        let (_, users) = server.get("/api/admin/users", As::Key(&admin_key));
        assert_eq!(users["users"].as_array().unwrap().iter().map(|user| (user["name"].as_str().unwrap(), user["devices"].as_i64().unwrap())).collect::<Vec<_>>(), [("Robin", 1), ("Mia", 1)]);
        // Each has their own library.
        server.library(&admin_key, "importBackup", json!([include_str!("../../tests/fixtures/library-from-js.json")]));
        assert_eq!(server.library(&mia_key, "state", json!([]))["hasChannels"], false);
        server.library(&mia_key, "createPlaylist", json!(["Mia's"]));
        assert!(server.app.save().unwrap() > 8);
        assert_eq!(server.app.save().unwrap(), 0);
        std::mem::forget(server.directory.clone());
        server.server.unblock();
        // Keep the folder for the restart below.
        std::mem::forget(server);
    }
    let server = start_in(directory, Options::default());
    assert_eq!(server.library(&admin_key, "list", json!([{}]))["total"], 2, "read back from the file");
    assert_eq!(server.library(&mia_key, "sidebar", json!([]))["playlists"][0]["name"], "Mia's");

    assert_eq!(server.post("/api/admin/users/rename", As::Key(&admin_key), json!({ "id": mia_id, "name": "robin" })), (200, json!({ "error": "taken" })));
    assert_eq!(server.post("/api/admin/users/devices", As::Key(&admin_key), json!({ "id": mia_id })).1["devices"][0]["name"], "Tablet");
    assert_eq!(server.post("/api/admin/users/disabled", As::Key(&admin_key), json!({ "id": mia_id, "isDisabled": true })), (200, json!({})));
    assert_eq!(server.get("/api/me", As::Key(&mia_key)), error(401, "signIn"));
    assert_eq!(server.post("/api/admin/users/disabled", As::Key(&admin_key), json!({ "id": mia_id, "isDisabled": false })), (200, json!({})));
    // A password set by the admin: Mia's browser is out, the new password works.
    assert_eq!(server.post("/api/admin/users/password", As::Key(&admin_key), json!({ "id": mia_id, "password": "set by the admin" })), (200, json!({})));
    assert_eq!(server.get("/api/me", As::Key(&mia_key)), error(401, "signIn"));
    let mia_key = server.post("/api/sign-in", As::Nobody, json!({ "name": "Mia", "password": "set by the admin" })).1["key"].as_str().unwrap().to_string();
    server.library(&mia_key, "createPlaylist", json!(["Another"]));
    // The last admin stays; a deleted user is gone with library and devices, even with unsaved changes.
    let (_, me) = server.get("/api/me", As::Key(&admin_key));
    assert_eq!(server.post("/api/admin/users/delete", As::Key(&admin_key), json!({ "id": me["user"]["id"] })), (200, json!({ "error": "lastAdmin" })));
    assert_eq!(server.post("/api/admin/users/delete", As::Key(&admin_key), json!({ "id": mia_id })), (200, json!({})));
    assert_eq!(server.get("/api/me", As::Key(&mia_key)), error(401, "signIn"));
    assert_eq!(server.app.save().unwrap(), 0);
    assert_eq!(server.get("/api/admin/users", As::Key(&admin_key)).1["users"].as_array().unwrap().len(), 1);
}

#[test]
fn behind_a_proxy_its_word_about_the_visitor_is_believed_only_when_told_to() {
    // Wrong tries are counted per address. Not trusting the header, every visitor
    // through a proxy would share one address; trusting it without a proxy, a
    // guesser could claim a new address each time.
    let directory = std::env::temp_dir().join(format!("rsstube-server-test-{}", crate::library::session::uuid()));
    let server = start_in(directory, Options { trust_proxy: true });
    server.set_up();
    let guess = |name: &str, from: &str| {
        let mut response = server.client.post(format!("{}/api/sign-in", server.address)).header("X-Forwarded-For", from)
            .send(json!({ "name": name, "password": "a wrong guess" }).to_string()).unwrap();
        (response.status().as_u16(), response.body_mut().read_to_string().unwrap())
    };
    for n in 0..5 { assert_eq!(guess(&format!("name{n}"), "198.51.100.7").0, 200); }
    assert_eq!(guess("name9", "198.51.100.7").0, 429, "that visitor waits");
    assert_eq!(guess("name9", "198.51.100.8").0, 200, "another visitor doesn't");
    // What the visitor claims comes first in the list; the proxy's word comes last.
    assert_eq!(guess("name10", "203.0.113.1, 198.51.100.7").0, 429);
}

/// What a mirror (the iOS app) reads: every row once, then only what changed.
fn records(server: &Running, key: &str, query: &str) -> Value {
    let (status, body) = server.get(&format!("/api/library/records{query}"), As::Key(key));
    assert_eq!(status, 200, "{query}: {body}");
    body
}

fn keys(answer: &Value, list: &str) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = answer[list].as_array().unwrap().iter().map(|record| (record["kind"].as_str().unwrap().to_string(), record["id"].as_str().unwrap().to_string())).collect();
    keys.sort();
    keys
}

fn key(kind: &str, id: &str) -> (String, String) { (kind.to_string(), id.to_string()) }

#[test]
fn a_mirror_reads_every_row_once_then_only_what_changed() {
    let server = start();
    let phone = server.set_up();
    server.library(&phone, "importBackup", json!([include_str!("../../tests/fixtures/library-from-js.json")]));
    let playlist = "f4fdae52-7497-4a6e-b5cd-6abd7231442c";

    // From nothing: everything, said to be everything.
    let first = records(&server, &phone, "");
    assert_eq!(first["reset"], true);
    assert_eq!(first.get("more"), None);
    assert_eq!(keys(&first, "records").iter().map(|(kind, _)| kind.as_str()).collect::<Vec<_>>(), ["channel", "item", "playlist", "profile", "profile", "video", "video"]);
    assert_eq!(first["deleted"], json!([]));
    assert_eq!((&first["device"]["currentProfileID"], first["device"].get("filters")), (&json!("default"), None), "this device's own state, without the screens' filters");
    // The PIN's salt and hash never leave the server; whether there is one does.
    assert!(!first.to_string().contains("salt") && !first.to_string().contains("898515a3"), "{first}");
    let mia = first["records"].as_array().unwrap().iter().find(|record| record["body"]["name"] == "Mia").unwrap();
    assert_eq!((&mia["body"]["hasPIN"], &mia["body"]["isKid"], &mia["body"]["settings"]["details"]), (&json!(true), &json!(true), &json!("none")));
    let video = first["records"].as_array().unwrap().iter().find(|record| record["kind"] == "video" && record["id"] == "default|video1_____").unwrap();
    assert_eq!((&video["body"]["position"], &video["body"]["title"]), (&json!(120.0), &json!("Video 1")), "a body is the row as the library keeps it");
    let seq = first["seq"].as_i64().unwrap();
    assert_eq!(records(&server, &phone, "?since=0")["reset"], true, "0 is from the start too");

    // Nothing since: nothing.
    let none = records(&server, &phone, &format!("?since={seq}"));
    assert_eq!((none.get("reset"), &none["records"], &none["deleted"], &none["seq"]), (None, &json!([]), &json!([]), &json!(seq)));

    // One change, one row, a higher number; asked right after the call, before the
    // twice-a-second save: what is only in memory is written first.
    server.library(&phone, "saveProgress", json!(["video1_____", 200, 600]));
    let changed = records(&server, &phone, &format!("?since={seq}"));
    assert_eq!(keys(&changed, "records"), [key("video", "default|video1_____")]);
    assert_eq!(changed["records"][0]["body"]["position"], 200.0);
    let seq2 = changed["seq"].as_i64().unwrap();
    assert!(seq2 > seq);
    // Settings and order change the profile and playlist rows; the iOS app's settings ride in them.
    server.library(&phone, "setSettings", json!(["default", { "ios": { "autoPiP": true } }]));
    assert_eq!(server.library(&phone, "setSettings", json!(["default", { "ios": 7 }])), json!({ "error": "invalid" }));
    server.library(&phone, "setPlaylistOrder", json!([[playlist]]));
    let changed = records(&server, &phone, &format!("?since={seq2}"));
    assert_eq!(keys(&changed, "records"), [key("playlist", playlist), key("profile", "default")]);
    let bodies: Vec<&Value> = changed["records"].as_array().unwrap().iter().map(|record| &record["body"]).collect();
    assert!(bodies.iter().any(|body| body["settings"]["ios"] == json!({ "autoPiP": true })) && bodies.iter().any(|body| body["sortIndex"] == 0));
    // A device's own change isn't a row, but every answer has the device as it is now.
    server.library(&phone, "setDevice", json!([{ "onboarded": true }]));
    assert_eq!(records(&server, &phone, &format!("?since={seq2}"))["device"]["onboarded"], true);

    // Deleting leaves tombstones; a thing put back is a row again and no longer deleted.
    let seq3 = records(&server, &phone, "?since=1")["seq"].as_i64().unwrap();
    assert_eq!(server.library(&phone, "toggleItem", json!([playlist, "video2_____"])), false);
    let gone = records(&server, &phone, &format!("?since={seq3}"));
    assert_eq!((keys(&gone, "deleted"), gone["records"].as_array().unwrap().len()), (vec![key("item", &format!("{playlist}|video2_____"))], 0));
    assert_eq!(server.library(&phone, "toggleItem", json!([playlist, "video2_____"])), true);
    let back = records(&server, &phone, &format!("?since={seq3}"));
    assert_eq!((keys(&back, "records"), keys(&back, "deleted")), (vec![key("item", &format!("{playlist}|video2_____"))], vec![]));
    let seq4 = back["seq"].as_i64().unwrap();
    server.library(&phone, "deletePlaylist", json!([playlist]));
    assert_eq!(keys(&records(&server, &phone, &format!("?since={seq4}")), "deleted"), [key("item", &format!("{playlist}|video2_____")), key("playlist", playlist)]);

    // The library's own notices still say when to ask.
    let (_, events) = server.get("/api/events", As::Key(&phone));
    let cursor = events["cursor"].as_u64().unwrap();
    server.library(&phone, "setWatched", json!([["video2_____"], true]));
    assert_eq!(server.get(&format!("/api/events?after={cursor}"), As::Key(&phone)).1["notices"], json!([{ "name": "changed", "detail": "videos" }]));

    // A number from the future, or one that isn't a number.
    assert_eq!(records(&server, &phone, &format!("?since={}", i64::MAX / 2))["reset"], true);
    assert_eq!(server.get("/api/library/records?since=soon", As::Key(&phone)), error(400, "bad"));
    assert_eq!(server.get("/api/library/records", As::Nobody), error(401, "signIn"));
}

/// Keep Videos removes old untouched videos on the server, and an app that mirrors the
/// library hears of each one as a deleted row, so its copy shrinks with it.
#[test]
fn a_mirror_hears_of_the_videos_keep_videos_removes() {
    let server = start();
    let phone = server.set_up();
    // A library with one channel and 40 uploads, 30 days apart, kept forever so far.
    let mut library: Value = serde_json::from_str(server.library(&phone, "exportBackup", json!([])).as_str().unwrap()).unwrap();
    let channel = "UCaaaaaaaaaaaaaaaaaaaaaa";
    library["profiles"][0]["settings"]["keepVideos"] = json!("forever");
    library["channels"] = json!([{ "profileID": "default", "channelID": channel, "title": "Channel A", "addedAt": now(), "lastRefreshedAt": now() }]);
    let id = |n: i64| format!("{:_<11}", format!("video{n}"));
    library["videos"] = (0..40).map(|n| json!({ "profileID": "default", "videoID": id(n), "channelID": channel, "title": format!("Video {n}"),
        "publishedAt": now() - n * 30 * 86_400_000, "firstSeenAt": now(), "isWatched": true, "lastPlayedAt": if n == 39 { json!(now()) } else { Value::Null } })).collect();
    assert_eq!(server.library(&phone, "importBackup", json!([library.to_string()])), json!({}));
    let first = records(&server, &phone, "");
    assert_eq!(keys(&first, "records").iter().filter(|(kind, _)| kind == "video").count(), 40);
    let seq = first["seq"].as_i64().unwrap();

    // Asked first, with how many would go; then chosen: the videos past the 30 newest
    // that nobody touched are gone, and the mirror is told which.
    assert_eq!(server.library(&phone, "keepVideosCount", json!(["default", "oneYear"])), 9);
    server.library(&phone, "setSettings", json!(["default", { "keepVideos": "oneYear" }]));
    let after = records(&server, &phone, &format!("?since={seq}"));
    assert_eq!(keys(&after, "deleted"), (30..39).map(|n| key("video", &format!("default|{}", id(n)))).collect::<Vec<_>>());
    // The profile's row carries the setting; the played one is still a row somewhere, untouched.
    assert_eq!(keys(&after, "records"), [key("profile", "default")]);
    assert_eq!(after["records"][0]["body"]["settings"]["keepVideos"], "oneYear");
    let whole = records(&server, &phone, "");
    assert_eq!(keys(&whole, "records").iter().filter(|(kind, _)| kind == "video").count(), 31);
    assert!(keys(&whole, "records").contains(&key("video", &format!("default|{}", id(39)))), "a played video stays however old");
}

#[test]
fn a_photo_set_on_the_phone_reaches_the_tv_and_the_mirror() {
    let server = start();
    let phone = server.set_up();
    let (_, signed_in) = server.post("/api/sign-in", As::Nobody, json!({ "name": "Robin", "password": PASSWORD, "device": "TV" }));
    let tv = signed_in["key"].as_str().unwrap().to_string();
    let seq = records(&server, &phone, "")["seq"].as_i64().unwrap();
    let photo = "/9j/4AAQSkZJRgABAQ==";

    assert_eq!(server.library(&phone, "setProfilePhoto", json!(["default", photo])), json!({}));
    assert_eq!(server.library(&phone, "setProfilePhoto", json!(["default", "R0lGODlh"])), json!({ "error": "invalid" }));
    assert_eq!(server.post("/api/library/setProfilePhoto", As::Key(&phone), json!(["default", 5])), error(400, "bad"));

    // The TV is told something changed, then fetches the picture once, by its name.
    let state = server.library(&tv, "state", json!([]));
    assert!(state["profile"]["photoVersion"].is_string(), "{state}");
    assert_eq!(server.library(&tv, "profilePhoto", json!(["default"])), json!(format!("data:image/jpeg;base64,{photo}")));
    assert_eq!(server.library(&tv, "profilePhoto", json!(["nobody"])), Value::Null);

    // The iOS app's mirror reads it in the profile's row.
    let changed = records(&server, &phone, &format!("?since={seq}"));
    assert_eq!(keys(&changed, "records"), [key("profile", "default")]);
    assert_eq!(changed["records"][0]["body"]["photo"], photo);

    assert_eq!(server.library(&tv, "setProfilePhoto", json!(["default", null])), json!({}));
    assert_eq!(server.library(&phone, "state", json!([]))["profile"]["photoVersion"], Value::Null);
    let removed = records(&server, &phone, &format!("?since={}", changed["seq"]));
    assert_eq!(removed["records"][0]["body"].get("photo"), None, "no picture: no field");
}

#[test]
fn a_large_answer_comes_in_pages_and_a_change_meanwhile_comes_next_time() {
    let server = start();
    let phone = server.set_up();
    server.library(&phone, "importBackup", json!([include_str!("../../tests/fixtures/library-from-js.json")]));
    let everything = keys(&records(&server, &phone, ""), "records");
    assert_eq!(everything.len(), 7);

    let mut page = records(&server, &phone, "?limit=3");
    let seq = page["seq"].as_i64().unwrap();
    let mut read = keys(&page, "records");
    assert_eq!((read.len(), &page["more"]), (3, &json!(true)));
    // Changed between pages: left out of this answer (it is past `seq`), there next time.
    server.library(&phone, "setWatched", json!([["video1_____", "video2_____"], true]));
    let mut pages = 1;
    while page.get("more").is_some() {
        page = records(&server, &phone, &format!("?limit=3&upto={seq}&after={}", page["after"]));
        assert_eq!((&page["reset"], &page["seq"]), (&json!(true), &json!(seq)), "every page belongs to the same answer");
        read.extend(keys(&page, "records"));
        pages += 1;
        assert!(pages < 10);
    }
    read.sort();
    let videos: Vec<_> = everything.iter().filter(|(kind, _)| kind == "video").cloned().collect();
    assert_eq!(read, everything.iter().filter(|(kind, _)| kind != "video").cloned().collect::<Vec<_>>(), "the videos had changed by the time their page came");
    assert_eq!(keys(&records(&server, &phone, &format!("?since={seq}")), "records"), videos);
    // A later page of an answer this run never gave: start again.
    assert_eq!(records(&server, &phone, &format!("?upto={}&after=1", seq + 1_000_000)), json!({ "error": "expired" }));
}

#[test]
fn after_a_restart_a_mirror_reads_everything_again() {
    let directory = std::env::temp_dir().join(format!("rsstube-server-test-{}", crate::library::session::uuid()));
    let (key, seq);
    {
        let server = start_in(directory.clone(), Options::default());
        key = server.set_up();
        server.library(&key, "createPlaylist", json!(["Saved"]));
        seq = records(&server, &key, "")["seq"].as_i64().unwrap();
        server.server.unblock();
        std::mem::forget(server);
    }
    // The file may have been put back from a snapshot meanwhile, and a mirror can't
    // tell what that undid: its number is from before this run, so it gets everything.
    let server = start_in(directory, Options::default());
    let again = records(&server, &key, &format!("?since={seq}"));
    assert_eq!((&again["reset"], keys(&again, "records").len()), (&json!(true), 2));
    assert!(again["seq"].as_i64().unwrap() > seq, "numbers never go back");
    let seq = again["seq"].as_i64().unwrap();
    server.library(&key, "createPlaylist", json!(["Another"]));
    let next = records(&server, &key, &format!("?since={seq}"));
    assert_eq!((next.get("reset"), next["records"].as_array().unwrap().len()), (None, 1));
}

/// Tombstones are let go after a while; a mirror that last looked before then starts over.
#[test]
fn old_tombstones_are_let_go_and_a_mirror_that_missed_them_starts_over() {
    use std::sync::atomic::{AtomicI64, Ordering};
    use crate::database::TOMBSTONE_LIFETIME;
    use crate::library::remote::UserLibrary;
    use crate::library::tests_support::NOW;
    let clock = Arc::new(AtomicI64::new(NOW));
    let ticking = clock.clone();
    let database = Database::open(None, Arc::new(move || ticking.load(Ordering::SeqCst))).unwrap();
    let user = database.create_user("Robin", PASSWORD, true, false).unwrap();
    let mut library = UserLibrary::empty(NOW);
    library.data.profiles.push(crate::library::model::Profile { id: "other".into(), name: "Other".into(), is_kid: false, settings: Default::default(), created_at: NOW, sort_index: None, photo: None });
    database.save_library(&user, &library).unwrap();
    let start = database.records(&user, 0, None, None, 100).unwrap().unwrap();
    assert_eq!((start.reset, start.records.len()), (true, 2));
    library.data.profiles.pop();
    database.save_library(&user, &library).unwrap();
    let deleted = database.records(&user, start.seq, None, None, 100).unwrap().unwrap();
    assert_eq!((deleted.reset, deleted.deleted.clone()), (false, vec![("profile".to_string(), "other".to_string())]));
    clock.fetch_add(TOMBSTONE_LIFETIME - 1, Ordering::SeqCst);
    assert_eq!(database.prune_tombstones().unwrap(), 0, "not old enough yet");
    clock.fetch_add(2, Ordering::SeqCst);
    assert_eq!(database.prune_tombstones().unwrap(), 1);
    assert!(database.records(&user, start.seq, None, None, 100).unwrap().unwrap().reset, "it would have missed the deletion");
    assert!(!database.records(&user, deleted.seq, None, None, 100).unwrap().unwrap().reset, "it had heard of it");
}

#[test]
fn a_new_playlist_or_profile_takes_the_id_the_app_chose() {
    let server = start();
    let phone = server.set_up();
    let id = "7B2E7D5F-7063-4C8F-9A1D-2B3C4D5E6F70";
    assert_eq!(server.library(&phone, "createPlaylist", json!(["Songs", "music", null, id])), json!({ "id": id, "name": "Songs" }));
    assert_eq!(server.library(&phone, "createPlaylist", json!(["Other", "videos", null, id.to_lowercase()])), json!({ "error": "taken" }));
    assert_eq!(server.library(&phone, "createPlaylist", json!(["Other", "videos", null, "nope"])), json!({ "error": "invalid" }));
    assert_eq!(server.post("/api/library/createPlaylist", As::Key(&phone), json!(["Other", "videos", null, 7])), error(400, "bad"));
    let profile = "0b9f3f0e-2c55-4a3e-9d0e-6c1f3b1e2a10";
    assert_eq!(server.library(&phone, "createProfile", json!(["Sam", false, profile])), json!({ "id": profile }));
    assert_eq!(server.library(&phone, "createProfile", json!(["Ada", true, id])), json!({ "error": "taken" }));
    assert_eq!(server.library(&phone, "state", json!([]))["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(server.library(&phone, "sidebar", json!([]))["playlists"].as_array().unwrap().len(), 1);
    // The mirror reads the rows under the IDs it chose.
    let rows = records(&server, &phone, "");
    assert!(keys(&rows, "records").contains(&key("playlist", id)) && keys(&rows, "records").contains(&key("profile", profile)));

    assert_eq!(server.library(&phone, "addItem", json!([id, "video1_____"])), true);
    assert_eq!(server.library(&phone, "addItem", json!([id, "video1_____"])), true);
    assert_eq!(server.library(&phone, "playlistPicker", json!(["video1_____"]))[0]["contains"], true, "added once, never toggled off");
}

/// A newer version is said to an admin and to nobody else, GitHub is asked only
/// for an admin and not on every page, and both "not this one again" and "never
/// ask" are kept.
#[test]
fn an_admin_hears_of_a_newer_version_and_can_stop_hearing() {
    let server = start();
    let admin = server.set_up();
    let running = env!("CARGO_PKG_VERSION");
    *server.github.answer.lock().unwrap() = Some(json!({ "tag_name": "v999.0.0", "body": "- Something new\n\nBuilt by the Release workflow from 0123abc." }).to_string());
    let asked = || server.github.asked.load(std::sync::atomic::Ordering::SeqCst);

    server.post("/api/admin/users/create", As::Key(&admin), json!({ "name": "Mia", "password": PASSWORD }));
    let mia = server.post("/api/sign-in", As::Nobody, json!({ "name": "Mia", "password": PASSWORD, "device": "Tablet" })).1["key"].as_str().unwrap().to_string();
    assert_eq!(server.get("/api/admin/update", As::Nobody), error(401, "signIn"));
    assert_eq!(server.get("/api/admin/update", As::Key(&mia)), error(403, "notAllowed"));
    assert_eq!(server.post("/api/admin/update/check", As::Key(&mia), json!({ "on": false })), error(403, "notAllowed"));
    assert_eq!(server.post("/api/admin/update/dismiss", As::Key(&mia), json!({ "version": "999.0.0" })), error(403, "notAllowed"));
    assert_eq!(asked(), 0, "nobody but an admin makes the server ask");

    let newer = json!({ "version": "999.0.0", "notes": "- Something new" });
    let status = |checks: bool, checked: bool, available: Value, dismissed: bool| (200, json!({ "version": running, "checks": checks, "checked": checked, "dismissed": dismissed, "available": available }));
    assert_eq!(server.get("/api/admin/update", As::Key(&admin)), status(true, true, newer.clone(), false));
    assert_eq!(server.get("/api/admin/update", As::Key(&admin)), status(true, true, newer.clone(), false));
    assert_eq!(asked(), 1, "asked once, not on every page");
    // The newest one is only news to a server that runs an older one.
    assert_eq!(server.app.update_status("999.0.0").unwrap()["available"], Value::Null);
    assert_eq!(server.app.update_status("998.9.9").unwrap()["available"], newer);

    assert_eq!(server.post("/api/admin/update/dismiss", As::Key(&admin), json!({ "version": "the newest" })), error(400, "bad"));
    assert_eq!(server.post("/api/admin/update/dismiss", As::Key(&admin), json!({ "version": "999.0.0" })), (200, json!({})));
    assert_eq!(server.get("/api/admin/update", As::Key(&admin)), status(true, true, newer.clone(), true));

    assert_eq!(server.post("/api/admin/update/check", As::Key(&admin), json!({ "on": false })), (200, json!({})));
    assert_eq!(server.get("/api/admin/update", As::Key(&admin)), status(false, false, Value::Null, false));
    assert_eq!(server.post("/api/admin/update/check", As::Key(&admin), json!({ "on": true })), (200, json!({})));
    assert_eq!(server.get("/api/admin/update", As::Key(&admin)), status(true, true, newer, true));
    assert_eq!(asked(), 1);
}

/// What a container's health check asks: is the server on this machine answering?
#[test]
fn the_health_check_knows_a_server_that_answers_from_none() {
    let server = start();
    let listening = server.address.trim_start_matches("http://").to_string();
    assert!(http::is_answering(&listening));
    // Told to listen on every address, it is asked on this machine's own.
    assert!(http::is_answering(&format!("0.0.0.0:{}", listening.rsplit(':').next().unwrap())));
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    assert!(!http::is_answering(&free), "nothing listens there");
    assert!(!http::is_answering("not an address"));
    // Something that listens but isn't the server: it takes the question and says nothing.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = silent.local_addr().unwrap().to_string();
    let closing = std::thread::spawn(move || drop(silent.accept()));
    assert!(!http::is_answering(&address));
    closing.join().unwrap();
}

// ---- Videos kept as files

const HELD: &str = "jNQXAC9IVRw";

impl Running {
    /// Puts a small film and its captions in the import folder and has them taken in.
    fn hold_a_video(&self) -> Vec<u8> {
        let film = crate::core::media::tests::mp4(b"avc1", b"mp4a", true, &(0..50_000u32).map(|number| number as u8).collect::<Vec<u8>>());
        let import = self.directory.join("media/import");
        std::fs::write(import.join(format!("a [{HELD}].mp4")), &film).unwrap();
        std::fs::write(import.join(format!("a [{HELD}].en.json3")), r#"{"events":[{"tStartMs":500,"dDurationMs":2000,"segs":[{"utf8":"Hello"}]}]}"#).unwrap();
        // Two looks: a file is taken once it has stopped changing.
        for _ in 0..2 { self.app.tend_media().unwrap(); }
        film
    }
    fn file(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> (u16, ureq::http::HeaderMap, Vec<u8>) {
        let url = format!("{}{path}", self.address);
        let mut request = if method == "HEAD" { self.client.head(&url) } else { self.client.get(&url) };
        for (name, value) in headers { request = request.header(*name, *value); }
        let mut response = request.call().unwrap();
        (response.status().as_u16(), response.headers().clone(), response.body_mut().read_to_vec().unwrap())
    }
}

#[test]
fn a_held_video_is_served_whole_and_in_parts_to_who_has_it() {
    let server = start();
    let key = server.set_up();
    server.library(&key, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo", "authorName": "jawed" }]));
    server.app.save().unwrap();
    let cursor = server.get("/api/events", As::Key(&key)).1["cursor"].clone();
    let film = server.hold_a_video();
    let notices = server.get(&format!("/api/events?after={cursor}"), As::Key(&key)).1;
    assert!(notices["notices"].as_array().unwrap().contains(&json!({ "name": "changed", "detail": "media" })), "{notices}");

    let address = format!("/media/{HELD}/video");
    let bearer = format!("Bearer {key}");
    let who = ("Authorization", bearer.as_str());
    let (status, headers, body) = server.file("GET", &address, &[who]);
    assert_eq!((status, body.len()), (200, film.len()));
    assert!(body == film);
    let said = |headers: &ureq::http::HeaderMap, name: &str| headers.get(name).map(|value| value.to_str().unwrap().to_string()).unwrap_or_default();
    assert_eq!((said(&headers, "content-type"), said(&headers, "accept-ranges"), said(&headers, "content-length")), ("video/mp4".into(), "bytes".into(), film.len().to_string()));
    // A part, as a player that jumps asks for it: the length is said, never chunks.
    let (status, headers, body) = server.file("GET", &address, &[who, ("Range", "bytes=40000-")]);
    assert_eq!((status, said(&headers, "content-range"), said(&headers, "content-length")), (206, format!("bytes 40000-{}/{}", film.len() - 1, film.len()), (film.len() - 40000).to_string()));
    assert!(body == film[40000..]);
    let (status, headers, body) = server.file("GET", &address, &[who, ("Range", "bytes=999999999-")]);
    assert_eq!((status, said(&headers, "content-range"), body.len()), (416, format!("bytes */{}", film.len()), 0));
    let tag = said(&headers, "etag");
    assert_eq!(server.file("GET", &address, &[who, ("If-None-Match", &tag)]).0, 304);
    assert_eq!(server.file("GET", &address, &[who, ("Range", "bytes=0-9"), ("If-Range", "\"another file\"")]).0, 200, "a part of another file is no use");
    let (status, headers, body) = server.file("HEAD", &address, &[who]);
    assert_eq!((status, said(&headers, "content-length"), body.len()), (200, film.len().to_string(), 0));

    // How an app finds it, and the captions it draws.
    let sources = server.library(&key, "sources", json!([HELD]));
    assert_eq!((&sources["sources"][0]["url"], &sources["sources"][1]["kind"]), (&json!(address), &json!("youtube")));
    let captions = sources["sources"][0]["captions"][0].clone();
    assert!(server.file("GET", captions["url"].as_str().unwrap(), &[who]).2.starts_with(b"{\"events\""));
    assert_eq!(server.file("GET", captions["webVTT"].as_str().unwrap(), &[who]).2, b"WEBVTT\n\n00:00:00.500 --> 00:00:02.500\nHello\n\n");
    assert_eq!(server.file("GET", &format!("{address}.vtt"), &[who]).0, 404);
    assert_eq!(server.library(&key, "videoDTO", json!([HELD]))["onServer"], true);
    assert_eq!(server.library(&key, "queue", json!([HELD, null]))["videos"][0]["onServer"], true);
    assert_eq!(server.library(&key, "heldVideos", json!([])), json!([HELD]));

    // Nobody else: no key, a made-up one, another user who doesn't have the video.
    assert_eq!(server.file("GET", &address, &[]).0, 401);
    assert_eq!(server.file("GET", &address, &[("Authorization", "Bearer made-up")]).0, 401);
    server.post("/api/admin/users/create", As::Key(&key), json!({ "name": "Sam", "password": PASSWORD }));
    let sam = server.post("/api/sign-in", As::Nobody, json!({ "name": "Sam", "password": PASSWORD, "device": "b" })).1["key"].as_str().unwrap().to_string();
    let sams = format!("Bearer {sam}");
    assert_eq!(server.file("GET", &address, &[("Authorization", &sams)]).0, 404);
    assert_eq!(server.library(&sam, "sources", json!([HELD]))["sources"], json!([{ "kind": "youtube", "abilities": ["seek"] }]));
    assert_eq!((server.library(&sam, "heldVideos", json!([])), server.library(&sam, "mediaLink", json!([HELD]))), (json!([]), json!({ "error": "notFound" })));
    // Nothing but a video's own files is reachable, and nothing is changed here.
    for other in ["/media/", "/media/../rsstube.db", "/media/jNQXAC9IVRw/../../rsstube.db", "/media/jNQXAC9IVRw/..%2f..%2frsstube.db", "/media/aaaaaaaaaaa/video"] { assert_eq!(server.file("GET", other, &[who]).0, 404, "{other}"); }
    assert_eq!(server.post(&address, As::Key(&key), json!({})).0, 405);
}

#[test]
fn a_media_link_needs_no_key_and_ends_with_its_device() {
    let server = start();
    let key = server.set_up();
    server.library(&key, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo" }]));
    server.app.save().unwrap();
    server.hold_a_video();
    let link = server.library(&key, "mediaLink", json!([HELD]))["url"].as_str().unwrap().to_string();
    assert_eq!(server.file("GET", &link, &[("Range", "bytes=0-9")]).0, 206);
    assert_eq!(server.file("GET", &link.replace("/video", "/captions/2"), &[]).0, 401, "it opens the one file only");
    server.post("/api/sign-out", As::Key(&key), json!({}));
    assert_eq!(server.file("GET", &link, &[]).0, 401);
}

#[test]
fn only_an_admin_sees_the_folder_and_removes_from_it() {
    let server = start();
    let key = server.set_up();
    server.library(&key, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo", "authorName": "jawed" }]));
    server.app.save().unwrap();
    server.hold_a_video();
    server.post("/api/admin/users/create", As::Key(&key), json!({ "name": "Sam", "password": PASSWORD }));
    let sam = server.post("/api/sign-in", As::Nobody, json!({ "name": "Sam", "password": PASSWORD, "device": "b" })).1["key"].as_str().unwrap().to_string();
    assert_eq!(server.get("/api/admin/media", As::Key(&sam)), error(403, "notAllowed"));
    assert_eq!(server.post("/api/admin/media/remove", As::Key(&sam), json!({ "videoID": HELD })), error(403, "notAllowed"));
    let status = server.get("/api/admin/media", As::Key(&key)).1;
    assert_eq!((&status["folder"], &status["videos"][0]["title"], &status["videos"][0]["isImported"]), (&json!("ready"), &json!("Me at the zoo"), &json!(true)));
    assert_eq!(server.post("/api/admin/media/remove", As::Key(&key), json!({ "videoID": HELD })), (200, json!({})));
    assert_eq!(server.file("GET", &format!("/media/{HELD}/video"), &[("Authorization", &format!("Bearer {key}"))]).0, 404);
    // The video itself stays in the library.
    assert_eq!(server.library(&key, "videoDTO", json!([HELD]))["title"], "Me at the zoo");
    assert_eq!(server.post("/api/admin/media/remove", As::Key(&key), json!({ "videoID": HELD })), error(200, "notFound"));
}

// ---- Download to Server

impl Running {
    /// Downloads on, with a worker let in as a person would do it: the worker's key.
    fn with_worker(&self, admin: &str) -> String {
        assert_eq!(self.post("/api/admin/downloads/settings", As::Key(admin), json!({ "on": true, "limitGB": 5, "freeGB": 0 })), (200, json!({})));
        let (_, link) = self.post("/api/link/start", As::Nobody, json!({ "device": "Downloader", "kind": "worker" }));
        let waiting = self.get("/api/admin/downloads", As::Key(admin)).1["waitingWorkers"].clone();
        assert_eq!(waiting, json!([{ "code": link["code"], "name": "Downloader" }]));
        // The page that lets a TV in doesn't let a worker in by mistake.
        assert_eq!(self.post("/api/link/waiting", As::Key(admin), json!({ "code": link["code"] })), error(200, "notFound"));
        assert_eq!(self.post("/api/admin/downloads/approve", As::Key(admin), json!({ "code": link["code"] })), (200, json!({})));
        self.post("/api/link/collect", As::Nobody, json!({ "secret": link["secret"] })).1["key"].as_str().unwrap().to_string()
    }
    fn upload(&self, key: &str, path: &str, bytes: &[u8]) -> Value {
        let mut response = self.client.put(format!("{}{path}", self.address)).header("Authorization", format!("Bearer {key}")).send(bytes).unwrap();
        serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap()
    }
}

#[test]
fn a_playlist_is_downloaded_by_a_worker_and_kept_up() {
    let server = start();
    let key = server.set_up();
    assert_eq!(server.library(&key, "state", json!([]))["mayDownload"], false, "not before an admin turned it on");
    assert_eq!(server.library(&key, "download", json!([[HELD]])), json!({ "error": "notAllowed" }));
    let worker = server.with_worker(&key);
    assert_eq!(server.get("/api/status", As::Nobody).1["downloads"], true);
    assert_eq!(server.library(&key, "state", json!([]))["mayDownload"], true);

    let list = server.library(&key, "createPlaylist", json!(["Kept"]))["id"].as_str().unwrap().to_string();
    server.library(&key, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo", "authorName": "jawed" }]));
    server.library(&key, "addItem", json!([list, HELD]));
    server.library(&key, "setFilter", json!([{ "playlistID": list }]));
    assert_eq!(server.library(&key, "setKeepsDownloaded", json!([list, true])), json!({}));
    let shown = server.library(&key, "list", json!([]));
    assert_eq!((&shown["playlist"]["kept"], &shown["playlist"]["onServer"], &shown["playlist"]["keepsDownloaded"]), (&json!(1), &json!(0), &json!(true)));
    assert_eq!(shown["sections"][0]["videos"][0]["download"], "waiting");
    // The same for an app that never opens the playlist here (the iPhone's copy of the library).
    assert_eq!(server.library(&key, "playlistDownloads", json!([list])),
        json!({ "count": 1, "kept": 1, "onServer": 0, "keepsDownloaded": true, "downloadQuality": shown["playlist"]["downloadQuality"] }));
    assert_eq!(server.library(&key, "playlistDownloads", json!(["nothing"])), json!({ "error": "notFound" }));

    let claimed = server.post("/api/work/claim", As::Key(&worker), json!({ "tool": "yt-dlp 1" })).1["job"].clone();
    assert_eq!((&claimed["videoID"], &claimed["height"]), (&json!(HELD), &json!(1080)));
    let job = claimed["id"].as_i64().unwrap();
    server.post(&format!("/api/work/{job}/progress"), As::Key(&worker), json!({ "done": 5, "total": 10 }));
    let on_its_way = server.library(&key, "downloads", json!([]))["videos"][0].clone();
    assert_eq!((&on_its_way["state"], &on_its_way["done"], &on_its_way["total"]), (&json!("downloading"), &json!(5), &json!(10)));
    // The Activity screen, by playlist, and what the menu says of it.
    let activity = server.library(&key, "activity", json!([]));
    assert_eq!((&activity["now"][0]["videoID"], &activity["mayStop"], &activity["isStopped"]), (&json!(HELD), &json!(true), &json!(false)));
    assert_eq!(server.library(&key, "state", json!([]))["activity"], json!({ "downloading": 1, "waiting": 0, "failed": 0 }));
    assert_eq!(server.library(&key, "stopDownloads", json!([true])), json!({}));
    assert_eq!(server.library(&key, "activity", json!([]))["isStopped"], true);
    server.library(&key, "stopDownloads", json!([false]));
    // Larger than a request may otherwise be read whole: it goes straight to the disk.
    let film = crate::core::media::tests::mp4(b"avc1", b"mp4a", true, &vec![7; 3_000_000]);
    assert_eq!(server.upload(&worker, &format!("/api/work/{job}/video"), &film), json!({}));
    assert_eq!(server.upload(&worker, &format!("/api/work/{job}/captions?language=en&generated=1"), br#"{"events":[]}"#), json!({}));
    assert_eq!(server.post(&format!("/api/work/{job}/done"), As::Key(&worker), json!({ "title": "x" })), (200, json!({})));
    let there = server.library(&key, "activity", json!([]))["there"].clone();
    assert_eq!((&there[0]["name"], &there[0]["there"], &there[0]["total"]), (&json!("Kept"), &json!(1), &json!(1)));
    let shown = server.library(&key, "list", json!([]));
    assert_eq!((&shown["playlist"]["onServer"], &shown["sections"][0]["videos"][0]["onServer"], &shown["sections"][0]["videos"][0]["download"]), (&json!(1), &json!(true), &Value::Null));
    assert!(server.file("GET", &format!("/media/{HELD}/video"), &[("Authorization", &format!("Bearer {key}"))]).2 == film);

    // Taken off by hand it stays off, though its list is kept downloaded; what comes later is asked for.
    server.library(&key, "removeDownloads", json!([[HELD]]));
    std::thread::sleep(Duration::from_millis(5));
    server.library(&key, "addVideo", json!([{ "videoID": "bbbbbbbbbbb", "title": "Later" }]));
    server.library(&key, "addItem", json!([list, "bbbbbbbbbbb"]));
    server.app.keep_lists_downloaded().unwrap();
    let waiting: Vec<Value> = server.library(&key, "downloads", json!([]))["videos"].as_array().unwrap().iter().map(|video| video["videoID"].clone()).collect();
    assert_eq!(waiting, [json!("bbbbbbbbbbb")]);
    // A kept video outlives the list that brought it.
    server.library(&key, "deletePlaylist", json!([list]));
    assert_eq!(server.library(&key, "videoDTO", json!(["bbbbbbbbbbb"]))["title"], "Later");
}

#[test]
fn a_workers_key_opens_the_work_and_nothing_else() {
    let server = start();
    let key = server.set_up();
    let worker = server.with_worker(&key);
    for path in ["/api/me", "/api/events", "/api/library/records", "/api/admin/users", "/api/admin/downloads"] { assert_eq!(server.get(path, As::Key(&worker)), error(403, "notAllowed"), "{path}"); }
    for path in ["/api/library/state", "/api/rules/chapters", "/api/admin/users/create", "/api/me/password", "/api/link/approve", "/api/devices/remove", "/api/sign-out"] { assert_eq!(server.post(path, As::Key(&worker), json!([])), error(403, "notAllowed"), "{path}"); }
    assert_eq!(server.file("GET", &format!("/media/{HELD}/video"), &[("Authorization", &format!("Bearer {worker}"))]).0, 401);
    // And a person's key, an admin's too, does no work.
    assert_eq!(server.post("/api/work/claim", As::Key(&key), json!({})), error(403, "notAllowed"));
    assert_eq!(server.post("/api/work/1/done", As::Key(&worker), json!({})), (200, json!({ "cancelled": true })));
    assert_eq!(server.upload(&worker, "/api/work/1/video", b"x"), json!({ "cancelled": true }));
    // Removed by the admin, its key is worth nothing.
    let shown = server.get("/api/admin/downloads", As::Key(&key)).1["workers"][0].clone();
    server.post("/api/admin/users/devices/remove", As::Key(&key), json!({ "userID": shown["userID"], "id": shown["id"] }));
    assert_eq!(server.post("/api/work/claim", As::Key(&worker), json!({})), error(401, "signIn"));
}

#[test]
fn only_who_is_allowed_downloads_and_never_a_kid() {
    let server = start();
    let key = server.set_up();
    let _worker = server.with_worker(&key);
    let sam_id = server.post("/api/admin/users/create", As::Key(&key), json!({ "name": "Sam", "password": PASSWORD })).1["id"].clone();
    let sam = server.post("/api/sign-in", As::Nobody, json!({ "name": "Sam", "password": PASSWORD, "device": "b" })).1["key"].as_str().unwrap().to_string();
    let may = |key: &str| server.library(key, "state", json!([]))["mayDownload"].clone();
    assert_eq!((may(&key), may(&sam)), (json!(true), json!(false)));
    assert_eq!(server.post("/api/admin/users/downloads", As::Key(&sam), json!({ "id": sam_id, "mayDownload": true })), error(403, "notAllowed"));
    server.post("/api/admin/users/downloads", As::Key(&key), json!({ "id": sam_id, "mayDownload": true }));
    assert_eq!(may(&sam), json!(true));
    // What isn't in their library can't be asked for.
    assert_eq!(server.library(&sam, "download", json!([[HELD]])), json!({ "count": 0 }));
    server.library(&sam, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo" }]));
    assert_eq!(server.library(&sam, "download", json!([[HELD]])), json!({ "count": 1 }));
    // A kid profile asks for nothing and lets go of nothing.
    let kid = server.library(&sam, "createProfile", json!(["Kid", true]))["id"].clone();
    server.library(&sam, "switchProfile", json!([kid]));
    assert_eq!(may(&sam), json!(false));
    for (call, arguments) in [("download", json!([[HELD]])), ("removeDownloads", json!([[HELD]])), ("downloads", json!([])), ("activity", json!([])), ("tryDownloadsAgain", json!([])), ("stopDownloads", json!([true]))] { assert_eq!(server.library(&sam, call, arguments), json!({ "error": "notAllowed" }), "{call}"); }
    // With the user goes what only they kept.
    assert_eq!(server.library(&key, "downloads", json!([]))["videos"].as_array().unwrap().len(), 1);
    server.post("/api/admin/users/delete", As::Key(&key), json!({ "id": sam_id }));
    assert_eq!(server.library(&key, "downloads", json!([]))["videos"], json!([]));
}

/// An imported original that not every app plays is converted by a worker that says it can:
/// it fetches the original with its key, for its own job alone, and sends back the file
/// every app plays, which is then served.
#[test]
fn an_imported_original_is_converted_by_a_worker() {
    let server = start();
    let key = server.set_up();
    server.library(&key, "addVideo", json!([{ "videoID": HELD, "title": "Me at the zoo", "authorName": "jawed" }]));
    server.app.save().unwrap();
    let worker = server.with_worker(&key);
    let original = crate::core::media::tests::mp4(b"vp09", b"mp4a", true, b"the original picture");
    std::fs::write(server.directory.join("media/import").join(format!("phone [{HELD}].mp4")), &original).unwrap();
    for _ in 0..2 { server.app.tend_media().unwrap(); }
    assert_eq!(server.library(&key, "sources", json!([HELD]))["sources"][0]["kind"], "youtube", "not before it is converted");
    let claimed = server.post("/api/work/claim", As::Key(&worker), json!({ "tool": "yt-dlp 1", "kinds": ["download", "convert"] })).1["job"].clone();
    assert_eq!((&claimed["kind"], &claimed["videoID"], &claimed["size"]), (&json!("convert"), &json!(HELD), &json!(original.len())));
    let job = claimed["id"].as_i64().unwrap();
    let (status, _, bytes) = server.file("GET", &format!("/api/work/{job}/source"), &[("Authorization", &format!("Bearer {worker}"))]);
    assert_eq!((status, bytes), (200, original));
    assert_eq!(server.file("GET", &format!("/api/work/{job}/source"), &[("Authorization", &format!("Bearer {key}"))]).0, 401, "a person's key doesn't open it");
    assert_eq!(server.file("GET", &format!("/api/work/{}/source", job + 1), &[("Authorization", &format!("Bearer {worker}"))]).0, 404);
    let made = crate::core::media::tests::mp4(b"avc1", b"mp4a", true, b"made from it");
    assert_eq!(server.upload(&worker, &format!("/api/work/{job}/video"), &made), json!({}));
    assert_eq!(server.post(&format!("/api/work/{job}/done"), As::Key(&worker), json!({})), (200, json!({})));
    assert_eq!(server.library(&key, "sources", json!([HELD]))["sources"][0]["kind"], "server");
    assert!(server.file("GET", &format!("/media/{HELD}/video"), &[("Authorization", &format!("Bearer {key}"))]).2 == made);
}
