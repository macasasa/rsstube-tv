//! The web service: who is asking, and which call they mean.
//!
//! - An app sends its key in `Authorization: Bearer …`. A browser keeps it in a
//!   cookie its scripts can't read, sent only to this server and only from its own
//!   pages (`HttpOnly`, `SameSite=Strict`).
//! - A browser's changes must also carry the header `X-RSSTube-Request` and, when
//!   the browser says where the page came from, that must be this server. Another
//!   site can't set that header, so it can't act with a signed-in browser's cookie.
//! - Bodies are limited: small before sign-in, larger after (a library to import).
//! - Every answer is JSON and marked not to be stored or guessed at.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use super::calls::{self, Refused};
use super::App;
use crate::accounts::{Identity, Refusal};
use crate::core::media::{self as rules, Part};
use crate::downloads::{Outcome, Progress, Sent};
use crate::media::Artifact;

const COOKIE: &str = "rsstube";
/// Before sign-in: a name, a password, a code.
const SMALL_BODY: usize = 16 * 1024;
/// After: a whole library to import.
const LARGE_BODY: usize = 64 * 1024 * 1024;
/// How long a screen's question "anything new?" is held open.
const PATIENCE: Duration = Duration::from_secs(25);
/// Requests answered at once; more than this are turned away rather than queued.
const MAX_AT_ONCE: usize = 64;
/// Files being sent at once. Counted apart: a house full of films playing must not
/// keep anyone from opening their library.
const MAX_FILES_AT_ONCE: usize = 64;

#[derive(Clone, Default)]
pub struct Options {
    /// Behind a proxy that is the only way in (a tunnel, a reverse proxy): believe
    /// its word about the visitor's address and whether they came by HTTPS.
    pub trust_proxy: bool,
}

struct Answer { status: u16, body: Value, cookie: Option<String>, page: Option<(&'static str, &'static [u8])> }

/// The server's own pages, for a browser: built into the program, so there is no
/// folder of files to keep beside it. (address, type, contents)
const PAGES: [(&str, &str, &[u8]); 22] = [
    ("/", "text/html; charset=utf-8", include_bytes!("pages/index.html")),
    ("/app.css", "text/css; charset=utf-8", include_bytes!("pages/app.css")),
    ("/app.js", "text/javascript; charset=utf-8", include_bytes!("pages/app.js")),
    ("/base.js", "text/javascript; charset=utf-8", include_bytes!("pages/base.js")),
    ("/dialogs.js", "text/javascript; charset=utf-8", include_bytes!("pages/dialogs.js")),
    ("/gate.js", "text/javascript; charset=utf-8", include_bytes!("pages/gate.js")),
    ("/browse.js", "text/javascript; charset=utf-8", include_bytes!("pages/browse.js")),
    ("/player.js", "text/javascript; charset=utf-8", include_bytes!("pages/player.js")),
    ("/account.js", "text/javascript; charset=utf-8", include_bytes!("pages/account.js")),
    ("/add.js", "text/javascript; charset=utf-8", include_bytes!("pages/add.js")),
    ("/channels.js", "text/javascript; charset=utf-8", include_bytes!("pages/channels.js")),
    ("/profiles.js", "text/javascript; charset=utf-8", include_bytes!("pages/profiles.js")),
    ("/updates.js", "text/javascript; charset=utf-8", include_bytes!("pages/updates.js")),
    ("/media.js", "text/javascript; charset=utf-8", include_bytes!("pages/media.js")),
    // RSSTube's own icon, the iOS app's, drawn by scripts/make-art.js.
    ("/icon.svg", "image/svg+xml", include_bytes!("pages/icon.svg")),
    ("/touch-icon.png", "image/png", include_bytes!("pages/touch-icon.png")),
    // What the pages say in each language: the TV app's own tables (lang/, at the
    // top of the repository). English is in the pages themselves.
    ("/lang/de.json", "application/json; charset=utf-8", include_bytes!("../../../lang/de.json")),
    ("/lang/es.json", "application/json; charset=utf-8", include_bytes!("../../../lang/es.json")),
    ("/lang/fr.json", "application/json; charset=utf-8", include_bytes!("../../../lang/fr.json")),
    ("/lang/it.json", "application/json; charset=utf-8", include_bytes!("../../../lang/it.json")),
    ("/lang/ja.json", "application/json; charset=utf-8", include_bytes!("../../../lang/ja.json")),
    ("/lang/pt.json", "application/json; charset=utf-8", include_bytes!("../../../lang/pt.json")),
];
/// The pages run no script but their own files and can't be put in a frame on
/// another site. From elsewhere they load only what watching needs: YouTube's
/// player in a frame (the privacy-enhanced one) and the pictures of videos and
/// channels. Videos kept as files come from this server. Data goes only to this server.
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
    media-src 'self'; img-src 'self' data: https://i.ytimg.com https://yt3.ggpht.com https://yt3.googleusercontent.com; \
    frame-src https://www.youtube-nocookie.com; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

impl Answer {
    fn ok(body: Value) -> Self { Answer { status: 200, body, cookie: None, page: None } }
    fn error(status: u16, word: &str) -> Self { Answer { status, body: json!({ "error": word }), cookie: None, page: None } }
}

impl From<Refusal> for Answer {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            // Said in the body, like the library's own refusals: the screen turns the word into a sentence.
            Refusal::No(word) => Answer::ok(json!({ "error": word })),
            Refusal::Wait(seconds) => Answer { status: 429, body: json!({ "error": "wait", "seconds": seconds }), cookie: None, page: None },
            Refusal::Broken(what) => { eprintln!("Request failed: {what}"); Answer::error(500, "broken") }
        }
    }
}

fn header<'r>(request: &'r Request, name: &str) -> Option<&'r str> {
    request.headers().iter().find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|header| header.value.as_str())
}

fn key_of(request: &Request) -> Option<(String, bool)> {
    if let Some(key) = header(request, "Authorization").and_then(|value| value.strip_prefix("Bearer ")) { return Some((key.trim().to_string(), false)); }
    let cookies = header(request, "Cookie")?;
    cookies.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(name, _)| *name == COOKIE).map(|(_, key)| (key.to_string(), true))
}

fn is_https(request: &Request, options: &Options) -> bool {
    options.trust_proxy && header(request, "X-Forwarded-Proto").is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"))
}

fn address(request: &Request, options: &Options) -> String {
    // The proxy adds the visitor's address last; what came before it is the visitor's own claim.
    let forwarded = header(request, "X-Forwarded-For").filter(|_| options.trust_proxy).and_then(|list| list.rsplit(',').next()).map(|address| address.trim().to_string());
    forwarded.filter(|address| !address.is_empty()).unwrap_or_else(|| request.remote_addr().map(|address| address.ip().to_string()).unwrap_or_default())
}

fn cookie(key: &str, https: bool, lasts: i64) -> String {
    format!("{COOKIE}={key}; Path=/; HttpOnly; SameSite=Strict; Max-Age={lasts}{}", if https { "; Secure" } else { "" })
}

/// Whether a request that would change something really comes from this server's
/// own page.
fn is_own_page(request: &Request) -> bool {
    if header(request, "X-RSSTube-Request").is_none() { return false; }
    let Some(origin) = header(request, "Origin") else { return true };
    let host = header(request, "Host").unwrap_or("");
    origin.split_once("://").is_some_and(|(_, from)| from.eq_ignore_ascii_case(host))
}

// The refusal is the whole answer to send back, which is what the caller does with it.
#[allow(clippy::result_large_err)]
fn body(request: &mut Request, limit: usize) -> Result<Value, Answer> {
    if request.body_length().is_some_and(|length| length > limit) { return Err(Answer::error(413, "tooBig")); }
    let mut text = Vec::new();
    request.as_reader().take(limit as u64 + 1).read_to_end(&mut text).map_err(|_| Answer::error(400, "bad"))?;
    if text.len() > limit { return Err(Answer::error(413, "tooBig")); }
    if text.is_empty() { return Ok(Value::Null); }
    serde_json::from_slice(&text).map_err(|_| Answer::error(400, "bad"))
}

/// A value in the address's query (`?name=value&…`), as it was sent.
fn query_value<'q>(query: &'q str, name: &str) -> Option<&'q str> {
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, value)| value)
}

fn text_of<'v>(body: &'v Value, key: &str) -> &'v str { body.get(key).and_then(Value::as_str).unwrap_or("") }

fn who(identity: &Identity) -> Value {
    json!({ "id": identity.user_id, "name": identity.user_name, "isAdmin": identity.is_admin, "deviceID": identity.device_id, "kind": identity.kind })
}

fn route(app: &Arc<App>, options: &Options, request: &mut Request) -> Answer {
    let url = request.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let method = request.method().clone();
    let database = &app.database;
    let https = is_https(request, options);

    // ---- Open to anyone
    match (&method, path) {
        (Method::Get, "/api/status") => {
            return match database.needs_setup() { Ok(needs) => Answer::ok(json!({ "name": "RSSTube", "version": env!("CARGO_PKG_VERSION"), "needsSetup": needs, "downloads": app.downloads.is_on().unwrap_or(false) })), Err(refusal) => refusal.into() };
        }
        (Method::Post, "/api/setup" | "/api/sign-in" | "/api/link/start" | "/api/link/collect") => {
            let body = match body(request, SMALL_BODY) { Ok(body) => body, Err(answer) => return answer };
            // A browser asks for a cookie; an app is given the key to keep.
            let wants_cookie = body.get("cookie").and_then(Value::as_bool) == Some(true);
            if wants_cookie && !is_own_page(request) { return Answer::error(403, "notAllowed"); }
            let signed_in = |key: String, identity: Identity| -> Answer {
                if wants_cookie { Answer { status: 200, body: json!({ "user": who(&identity) }), cookie: Some(cookie(&key, https, crate::accounts::BROWSER_IDLE / 1000)), page: None } }
                else { Answer::ok(json!({ "key": key, "user": who(&identity) })) }
            };
            let from = address(request, options);
            return match path {
                "/api/setup" => match database.create_user(text_of(&body, "name"), text_of(&body, "password"), true, false)
                    .and_then(|_| database.sign_in(text_of(&body, "name"), text_of(&body, "password"), text_of(&body, "device"), &from)) {
                    Ok((key, identity)) => signed_in(key, identity),
                    Err(refusal) => refusal.into(),
                },
                "/api/sign-in" => match database.sign_in(text_of(&body, "name"), text_of(&body, "password"), text_of(&body, "device"), &from) {
                    Ok((key, identity)) => signed_in(key, identity),
                    Err(refusal) => refusal.into(),
                },
                "/api/link/start" => match database.start_link(text_of(&body, "device"), if text_of(&body, "kind") == "worker" { "worker" } else { "app" }) {
                    Ok((code, secret)) => Answer::ok(json!({ "code": code, "secret": secret, "expiresIn": crate::accounts::LINK_LIFETIME / 1000 })),
                    Err(refusal) => refusal.into(),
                },
                _ => match database.collect_link(text_of(&body, "secret")) {
                    Ok(Some((key, identity))) => Answer::ok(json!({ "key": key, "user": who(&identity) })),
                    Ok(None) => Answer::ok(json!({ "waiting": true })),
                    Err(refusal) => refusal.into(),
                },
            };
        }
        _ => {}
    }
    if !path.starts_with("/api/") {
        return match PAGES.iter().find(|(address, _, _)| *address == path && method == Method::Get) {
            Some((_, kind, text)) => Answer { status: 200, body: Value::Null, cookie: None, page: Some((kind, text)) },
            None => Answer::error(404, "notFound"),
        };
    }

    // ---- Everything else: signed in
    let Some((key, by_cookie)) = key_of(request) else { return Answer::error(401, "signIn") };
    let identity = match database.identify(&key) { Ok(Some(identity)) => identity, Ok(None) => return Answer::error(401, "signIn"), Err(refusal) => return refusal.into() };
    if by_cookie && method != Method::Get && !is_own_page(request) { return Answer::error(403, "notAllowed"); }
    // A worker's key opens the work and nothing else, whoever let it in; and nobody else's opens the work.
    if (identity.kind == "worker") != path.starts_with("/api/work/") { return Answer::error(403, "notAllowed"); }
    if identity.kind == "worker" { return work(app, &identity.device_id, path, query, request).unwrap_or_else(|error| Refusal::Broken(error.0).into()); }

    if method == Method::Get {
        return match path {
            "/api/me" => match database.devices(&identity.user_id) { Ok(devices) => Answer::ok(json!({ "user": who(&identity), "devices": devices })), Err(refusal) => refusal.into() },
            "/api/events" => {
                let after = query_value(query, "after").and_then(|number| number.parse().ok());
                match app.library(&identity.user_id) { Ok(open) => Answer::ok(open.notices.after(after, PATIENCE)), Err(error) => Refusal::Broken(error.0).into() }
            }
            "/api/library/records" => {
                // A number that is there but isn't one is a mistake, not a "from the start".
                let read = |name: &str| query_value(query, name).map(str::parse::<i64>).transpose();
                let (Ok(since), Ok(upto), Ok(after), Ok(limit)) = (read("since"), read("upto"), read("after"), read("limit")) else { return Answer::error(400, "bad") };
                let query = super::RecordsQuery { since: since.unwrap_or(0), upto, after, limit: limit.map(|limit| limit.max(1) as usize) };
                match app.records(&identity.user_id, &identity.device_id, query) {
                    Ok(Some(answer)) => Answer::ok(answer),
                    // A later page of an answer from before a restart: start again.
                    Ok(None) => Answer::ok(json!({ "error": "expired" })),
                    Err(error) => Refusal::Broken(error.0).into(),
                }
            }
            "/api/admin/users" | "/api/admin/update" | "/api/admin/media" | "/api/admin/downloads" if !identity.is_admin => Answer::error(403, "notAllowed"),
            "/api/admin/users" => match database.users() { Ok(users) => Answer::ok(json!({ "users": users })), Err(refusal) => refusal.into() },
            "/api/admin/media" => match app.media.status() { Ok(status) => Answer::ok(status), Err(error) => Refusal::Broken(error.0).into() },
            "/api/admin/downloads" => match app.downloads.status() { Ok(status) => Answer::ok(status), Err(refusal) => refusal.into() },
            "/api/admin/update" => match app.update_status(env!("CARGO_PKG_VERSION")) { Ok(status) => Answer::ok(status), Err(error) => Refusal::Broken(error.0).into() },
            _ => Answer::error(404, "notFound"),
        };
    }
    if method != Method::Post { return Answer::error(405, "notAllowed"); }
    let body = match body(request, LARGE_BODY) { Ok(body) => body, Err(answer) => return answer };
    let done = |result: Result<(), Refusal>| match result { Ok(()) => Answer::ok(json!({})), Err(refusal) => refusal.into() };

    if let Some(name) = path.strip_prefix("/api/library/").or_else(|| path.strip_prefix("/api/rules/")) {
        let arguments = match &body { Value::Array(arguments) => arguments.as_slice(), Value::Null => &[], _ => return Answer::error(400, "bad") };
        let called = if path.starts_with("/api/library/") { calls::library_call(app, &identity, name, arguments) } else { calls::rule_call(app, &identity, name, arguments) };
        return match called {
            Ok(result) => Answer::ok(json!({ "result": result })),
            Err(Refused::Unknown) => Answer::error(404, "notFound"),
            Err(Refused::Arguments) => Answer::error(400, "bad"),
            Err(Refused::Broken(what)) => Refusal::Broken(what).into(),
        };
    }

    match path {
        "/api/sign-out" => {
            let result = database.remove_device(&identity.user_id, &identity.device_id);
            app.forget_device(&identity.user_id, &identity.device_id);
            let mut answer = done(result);
            if by_cookie { answer.cookie = Some(cookie("", https, 0)); }
            answer
        }
        "/api/me/password" => {
            // Whoever holds a signed-in browser still has to know the password to change it.
            if let Err(refusal) = database.sign_in_check(&identity.user_id, text_of(&body, "current"), &address(request, options)) { return refusal.into(); }
            done(database.set_password(&identity.user_id, text_of(&body, "new"), Some(&identity.device_id)))
        }
        "/api/devices/rename" => done(database.rename_device(&identity.user_id, text_of(&body, "id"), text_of(&body, "name"))),
        "/api/devices/remove" => {
            let id = text_of(&body, "id");
            let result = database.remove_device(&identity.user_id, id);
            app.forget_device(&identity.user_id, id);
            done(result)
        }
        "/api/link/waiting" => match database.waiting_link(text_of(&body, "code")) { Ok(device) => Answer::ok(json!({ "device": device })), Err(refusal) => refusal.into() },
        "/api/link/approve" => done(database.approve_link(&identity.user_id, text_of(&body, "code"), "app")),

        _ if path.starts_with("/api/admin/") && !identity.is_admin => Answer::error(403, "notAllowed"),
        "/api/admin/users/create" => match database.create_user(text_of(&body, "name"), text_of(&body, "password"), body.get("isAdmin").and_then(Value::as_bool) == Some(true), true) {
            Ok(id) => Answer::ok(json!({ "id": id })),
            Err(refusal) => refusal.into(),
        },
        "/api/admin/users/rename" => done(database.rename_user(text_of(&body, "id"), text_of(&body, "name"))),
        // An admin sets another user's password without knowing the old one; that user's browsers are signed out.
        "/api/admin/users/password" => done(database.set_password(text_of(&body, "id"), text_of(&body, "password"), None)),
        "/api/admin/users/admin" => done(database.set_admin(text_of(&body, "id"), body.get("isAdmin").and_then(Value::as_bool) == Some(true))),
        "/api/admin/users/disabled" => {
            app.media.end_links(text_of(&body, "id"), None);
            done(database.set_disabled(text_of(&body, "id"), body.get("isDisabled").and_then(Value::as_bool) == Some(true)))
        }
        "/api/admin/users/delete" => {
            let id = text_of(&body, "id");
            // What only they kept goes with them, once they are really gone.
            let kept = match app.downloads.kept_by(id) { Ok(kept) => kept.into_iter().collect::<Vec<_>>(), Err(error) => return Refusal::Broken(error.0).into() };
            let result = database.delete_user(id);
            if result.is_ok() {
                app.close_library(id);
                if let Err(error) = app.downloads.let_go(id, &kept) { return Refusal::Broken(error.0).into(); }
            }
            done(result)
        }
        "/api/admin/users/devices" => match database.devices(text_of(&body, "id")) { Ok(devices) => Answer::ok(json!({ "devices": devices })), Err(refusal) => refusal.into() },
        "/api/admin/users/devices/remove" => {
            let (user, id) = (text_of(&body, "userID"), text_of(&body, "id"));
            let result = database.remove_device(user, id);
            app.forget_device(user, id);
            done(result)
        }
        "/api/admin/users/downloads" => {
            let result = database.set_may_download(text_of(&body, "id"), body.get("mayDownload").and_then(Value::as_bool) == Some(true));
            app.media_changed();
            done(result)
        }
        "/api/admin/downloads/settings" => match app.downloads.set_settings(&body) {
            Ok(Ok(())) => { app.media_changed(); Answer::ok(json!({})) }
            Ok(Err(word)) => Answer::ok(json!({ "error": word })),
            Err(error) => Refusal::Broken(error.0).into(),
        },
        // An admin lets a worker in, by the code it waits with.
        "/api/admin/downloads/approve" => done(database.approve_link(&identity.user_id, text_of(&body, "code"), "worker")),
        "/api/admin/media/remove" => match app.remove_media(text_of(&body, "videoID")) {
            Ok(true) => Answer::ok(json!({})),
            Ok(false) => Answer::ok(json!({ "error": "notFound" })),
            Err(error) => Refusal::Broken(error.0).into(),
        },
        "/api/admin/update/check" => match app.set_update_check(body.get("on").and_then(Value::as_bool) == Some(true)) { Ok(()) => Answer::ok(json!({})), Err(error) => Refusal::Broken(error.0).into() },
        "/api/admin/update/dismiss" => match app.dismiss_update(text_of(&body, "version")) {
            Ok(true) => Answer::ok(json!({})),
            Ok(false) => Answer::error(400, "bad"),
            Err(error) => Refusal::Broken(error.0).into(),
        },
        _ => Answer::error(404, "notFound"),
    }
}

// ---- Files

/// A file of a video, or why not. Asked with a key, for a video that user has; or
/// with a link that names this one file (`mediaLink`).
#[allow(clippy::result_large_err)]
fn media_file(app: &Arc<App>, request: &Request) -> Result<(Artifact, bool), Answer> {
    let (path, query) = request.url().split_once('?').unwrap_or((request.url(), ""));
    let not_found = || Answer::error(404, "notFound");
    // An imported original, for the worker converting it: with its key, for its own job.
    if let Some(job) = source_job(path) {
        let identity = match key_of(request) { Some((key, _)) => app.database.identify(&key).map_err(Answer::from)?, None => None };
        let Some(worker) = identity.filter(|identity| identity.kind == "worker") else { return Err(Answer::error(401, "signIn")) };
        return app.downloads.source(job, &worker.device_id).map_err(|error| Answer::from(Refusal::Broken(error.0)))?.map(|artifact| (artifact, false)).ok_or_else(not_found);
    }
    let (video_id, file) = path.strip_prefix("/media/").and_then(|rest| rest.split_once('/')).ok_or_else(not_found)?;
    // The same captions in the form a browser draws.
    let (file, as_web_captions) = match file.strip_suffix(".vtt") { Some(file) => (file, true), None => (file, false) };
    let broken = |error: crate::database::Broken| Answer::from(Refusal::Broken(error.0));
    let find = || app.media.artifact(video_id, file).map_err(broken)?.filter(|artifact| !as_web_captions || artifact.kind == "captions").ok_or_else(not_found);
    if let Some(token) = query_value(query, "link") {
        // A link that ended says the same as one that never was.
        let artifact = find()?;
        return if app.media.link_opens(token, &artifact) { Ok((artifact, as_web_captions)) } else { Err(Answer::error(401, "signIn")) };
    }
    let identity = match key_of(request) { Some((key, _)) => app.database.identify(&key).map_err(Answer::from)?, None => None };
    let Some(identity) = identity.filter(|identity| identity.kind != "worker") else { return Err(Answer::error(401, "signIn")) };
    if !app.library(&identity.user_id).map_err(broken)?.library.has_video(video_id) { return Err(not_found()); }
    Ok((find()?, as_web_captions))
}

/// `/api/work/<job>/source`: the one work address that is a file.
fn source_job(path: &str) -> Option<i64> {
    path.strip_prefix("/api/work/")?.strip_suffix("/source")?.parse().ok()
}

/// Sends a file, or the part of it that was asked for, straight from the disk.
fn serve_file(app: &Arc<App>, request: Request) {
    if !matches!(request.method(), Method::Get | Method::Head) { return respond(request, Answer::error(405, "notAllowed")); }
    let (artifact, as_web_captions) = match media_file(app, &request) { Ok(found) => found, Err(answer) => return respond(request, answer) };
    let about = |name: &str, value: &str| Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("a plain header");
    // A new file has a new checksum, so what a player kept is never mixed with it.
    let tag = format!("\"{}\"", artifact.sha256);
    let mut headers = vec![about("Cache-Control", "private, no-cache"), about("ETag", &tag), about("X-Content-Type-Options", "nosniff"), about("Cross-Origin-Resource-Policy", "same-origin"),
        about("Content-Security-Policy", "default-src 'none'"), about("Referrer-Policy", "no-referrer")];
    let unchanged = header(&request, "If-None-Match").is_some_and(|known| known == tag);
    if as_web_captions {
        let Some(text) = app.media.web_captions(&artifact) else { return respond(request, Answer::error(404, "notFound")) };
        headers.push(about("Content-Type", "text/vtt; charset=utf-8"));
        let _ = request.respond(Response::new(StatusCode(200), headers, text.as_bytes(), Some(text.len()), None).with_chunked_threshold(usize::MAX));
        return;
    }
    if unchanged { let _ = request.respond(Response::new(StatusCode(304), headers, std::io::empty(), Some(0), None)); return; }
    let Some((mut file, length)) = File::open(&artifact.path).ok().and_then(|file| { let length = file.metadata().ok()?.len(); Some((file, length)) }) else {
        app.media.noticed_missing();
        return respond(request, Answer::error(404, "notFound"));
    };
    headers.push(about("Content-Type", &artifact.media_type));
    headers.push(about("Accept-Ranges", "bytes"));
    // Part of another version of the file is no use: then the whole of this one.
    let asked = header(&request, "Range").filter(|_| header(&request, "If-Range").is_none_or(|known| known == tag));
    let (status, first, count) = match rules::part(asked, length) {
        Part::Whole => (200, 0, length),
        Part::Bytes(first, last) => { headers.push(about("Content-Range", &format!("bytes {first}-{last}/{length}"))); (206, first, last - first + 1) }
        Part::Impossible => { headers.push(about("Content-Range", &format!("bytes */{length}"))); (416, 0, 0) }
    };
    if file.seek(SeekFrom::Start(first)).is_err() { return respond(request, Answer::error(500, "broken")); }
    // The length is always said (never sent in chunks): players need it to seek. The
    // asker often goes away halfway, on every jump: nothing to do about it.
    let _ = request.respond(Response::new(StatusCode(status), headers, file.take(count), Some(count as usize), None).with_chunked_threshold(usize::MAX));
}

// ---- Work, for a worker's key alone (docs/SERVER.md, "For a worker")

fn work(app: &Arc<App>, worker: &str, path: &str, query: &str, request: &mut Request) -> Result<Answer, crate::database::Broken> {
    let method = request.method().clone();
    let told = |outcome: Outcome| match outcome {
        Outcome::Taken => Answer::ok(json!({})),
        Outcome::Cancelled => Answer::ok(json!({ "cancelled": true })),
        Outcome::No(word) => Answer::ok(json!({ "error": word })),
    };
    if method == Method::Post && path == "/api/work/claim" {
        let body = match body(request, SMALL_BODY) { Ok(body) => body, Err(answer) => return Ok(answer) };
        let tool: String = text_of(&body, "tool").chars().take(80).collect();
        // A worker that says it converts gets imported originals too; an older one never.
        let converts = body.get("kinds").and_then(Value::as_array).is_some_and(|kinds| kinds.iter().any(|kind| kind == "convert"));
        let job = app.downloads.claim(worker, &tool, converts, PATIENCE)?;
        if job.is_some() { app.media_changed(); }
        return Ok(Answer::ok(json!({ "job": job })));
    }
    let Some((job, action)) = path.strip_prefix("/api/work/").and_then(|rest| rest.split_once('/')).and_then(|(job, action)| Some((job.parse::<i64>().ok()?, action))) else { return Ok(Answer::error(404, "notFound")) };
    if method == Method::Put {
        let sent = match action {
            "video" => Sent::Video,
            "video-high" => Sent::High,
            "captions" => Sent::Captions { language: query_value(query, "language").unwrap_or("").to_string(), is_generated: query_value(query, "generated") == Some("1") },
            _ => return Ok(Answer::error(404, "notFound")),
        };
        // Its length is said first, so there is never more than there is room for.
        let Some(length) = request.body_length() else { return Ok(Answer::error(411, "bad")) };
        return Ok(told(app.downloads.receive(job, worker, sent, length as u64, request.as_reader())?));
    }
    if method != Method::Post { return Ok(Answer::error(405, "notAllowed")); }
    let body = match body(request, SMALL_BODY) { Ok(body) => body, Err(answer) => return Ok(answer) };
    let number = |name: &str| body.get(name).and_then(Value::as_u64).unwrap_or(0);
    Ok(match action {
        "progress" => told(if app.downloads.progress(job, worker, Progress::new(number("done"), number("total"), number("speed"), text_of(&body, "step")))? { Outcome::Taken } else { Outcome::Cancelled }),
        "done" => { let outcome = app.downloads.finish(job, worker, &body)?; app.media_changed(); told(outcome) }
        "failed" => {
            let outcome = app.downloads.fail(job, worker, text_of(&body, "reason"), number("needs"), number("retryAfter").min(1 << 40) as i64)?;
            // What the tool said, for whoever looks after the server.
            eprintln!("A download wasn't done ({}): {}", text_of(&body, "reason").chars().take(40).collect::<String>(), text_of(&body, "message").chars().filter(|character| !character.is_control()).take(300).collect::<String>());
            app.media_changed();
            told(outcome)
        }
        _ => Answer::error(404, "notFound"),
    })
}

fn respond(request: Request, answer: Answer) {
    let fixed = |name: &str, value: &str| Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("a fixed header");
    let (kind, contents) = match answer.page { Some((kind, contents)) => (kind, contents.to_vec()), None => ("application/json; charset=utf-8", answer.body.to_string().into_bytes()) };
    let mut response = Response::from_data(contents).with_status_code(answer.status)
        .with_header(fixed("Content-Type", kind))
        .with_header(fixed("Content-Security-Policy", PAGE_POLICY))
        .with_header(fixed("X-Frame-Options", "DENY"))
        .with_header(fixed("Cache-Control", "no-store"))
        .with_header(fixed("X-Content-Type-Options", "nosniff"))
        .with_header(fixed("Referrer-Policy", "no-referrer"));
    if let Some(cookie) = answer.cookie.and_then(|cookie| Header::from_bytes(&b"Set-Cookie"[..], cookie.as_bytes()).ok()) { response = response.with_header(cookie); }
    // The asker may have gone away: nothing to do about it.
    let _ = request.respond(response);
}

/// Whether the server listening on `listen` on this machine answers: what a
/// container's health check asks (`rsstube-server --check`), with nothing but the
/// program itself in the container. Listening on every address, it is asked on
/// this machine's own.
pub fn is_answering(listen: &str) -> bool {
    use std::io::Write;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    let Ok(mut address) = listen.parse::<SocketAddr>() else { return false };
    if address.ip().is_unspecified() { address.set_ip(if address.is_ipv4() { IpAddr::V4(Ipv4Addr::LOCALHOST) } else { IpAddr::V6(Ipv6Addr::LOCALHOST) }); }
    let patience = Duration::from_secs(3);
    let Ok(mut stream) = TcpStream::connect_timeout(&address, patience) else { return false };
    if stream.set_read_timeout(Some(patience)).is_err() || stream.set_write_timeout(Some(patience)).is_err() { return false; }
    if stream.write_all(b"GET /api/status HTTP/1.0\r\nHost: rsstube\r\n\r\n").is_err() { return false; }
    // The first line is the whole answer: "HTTP/1.1 200 OK".
    let mut start = [0u8; 12];
    stream.read_exact(&mut start).is_ok() && start.starts_with(b"HTTP/1.") && start.ends_with(b" 200")
}

/// Answers requests until the server is unblocked (`server.unblock()`).
pub fn serve(app: Arc<App>, server: Arc<Server>, options: Options) {
    let (calls, files) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    for mut request in server.incoming_requests() {
        let is_file = request.url().starts_with("/media/") || source_job(request.url().split('?').next().unwrap_or("")).is_some();
        let (busy, most) = if is_file { (&files, MAX_FILES_AT_ONCE) } else { (&calls, MAX_AT_ONCE) };
        if busy.fetch_add(1, Ordering::SeqCst) >= most {
            busy.fetch_sub(1, Ordering::SeqCst);
            respond(request, Answer::error(503, "busy"));
            continue;
        }
        let (app, options, busy) = (app.clone(), options.clone(), busy.clone());
        // Each request on its own thread: one waiting for news, or for YouTube, holds up nobody.
        std::thread::spawn(move || {
            if is_file {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve_file(&app, request)));
                busy.fetch_sub(1, Ordering::SeqCst);
                return;
            }
            let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| route(&app, &options, &mut request))).unwrap_or_else(|_| Answer::error(500, "broken"));
            respond(request, answer);
            busy.fetch_sub(1, Ordering::SeqCst);
        });
    }
}
