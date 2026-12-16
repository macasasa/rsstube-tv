//! The RSSTube worker: asks an RSSTube server for work, does it, and sends the result.
//! Today the work is downloading a video with yt-dlp; the server itself runs no other
//! program and downloads nothing (docs/SERVER.md, "For a worker").
//!
//!   rsstube-worker         RSSTUBE_SERVER=http://nas.local:8787  RSSTUBE_WORK=/work
//!   rsstube-worker --check whether one is running and heard from its server lately
//!
//! It opens no port and needs to be reached by nobody. The first time, it shows a code
//! and waits for an admin to let it in on the server's page; then it keeps its key.
//! yt-dlp, deno and ffmpeg are found on the PATH (RSSTUBE_YTDLP names another yt-dlp).

mod server;
mod tool;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use server::{Server, Trouble};
use tool::{Failure, Fetched, Report, Step, Stopped, Tool};

const AGAIN: Duration = Duration::from_secs(10);
/// Touched whenever the server answered; read by `--check`.
const ALIVE: &str = "alive";
const LONGEST_SILENCE: Duration = Duration::from_secs(5 * 60);

fn setting(name: &str, otherwise: &str) -> String { std::env::var(name).ok().filter(|value| !value.is_empty()).unwrap_or_else(|| otherwise.into()) }

struct Worker { server: Server, tool: Tool, name: String, folder: PathBuf, stopping: Arc<AtomicBool> }

fn main() {
    let folder = PathBuf::from(setting("RSSTUBE_WORK", "work"));
    if std::env::args().any(|argument| argument == "--check") {
        let heard = std::fs::metadata(folder.join(ALIVE)).and_then(|file| file.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok());
        std::process::exit(if heard.is_some_and(|silence| silence < LONGEST_SILENCE) { 0 } else { 1 });
    }
    let address = setting("RSSTUBE_SERVER", "http://127.0.0.1:8787");
    if let Err(error) = std::fs::create_dir_all(folder.join("jobs")) { eprintln!("Can't use the folder {}: {error}", folder.display()); std::process::exit(1); }
    let tool = Tool { program: setting("RSSTUBE_YTDLP", "yt-dlp").into(), cache: folder.join("cache") };
    let Some(version) = tool.version() else { eprintln!("yt-dlp isn't here: install it, or name it with RSSTUBE_YTDLP."); std::process::exit(1) };
    println!("RSSTube worker {} with {version}, for {address}", env!("CARGO_PKG_VERSION"));
    let stopping = Arc::new(AtomicBool::new(false));
    let stop = stopping.clone();
    // Asked to stop: the server gives the job out again, and what is here is gone on with.
    ctrlc::set_handler(move || { if stop.swap(true, Ordering::SeqCst) { std::process::exit(1); } }).expect("the stop signal");
    let mut worker = Worker { server: Server::new(&address, &folder), tool, name: setting("RSSTUBE_WORKER_NAME", "Downloader"), folder, stopping };
    let mut away = false;
    while !worker.stops() {
        match worker.turn(&version) {
            Ok(()) => { if away { println!("The server answers again."); } away = false; }
            Err(Trouble::NotLetIn) => { if worker.server.is_let_in() { println!("The server doesn't know this worker any more."); } worker.server.forget(); }
            // Said once: a server that restarts would fill the log.
            Err(Trouble::Away(why)) => { if !away { println!("No answer from {address}: {why}. Trying again every {} seconds.", AGAIN.as_secs()); } away = true; worker.pause(AGAIN); }
        }
    }
    println!("Stopped.");
}

impl Worker {
    fn stops(&self) -> bool { self.stopping.load(Ordering::SeqCst) }
    fn pause(&self, time: Duration) { for _ in 0..time.as_millis() / 200 { if self.stops() { return; } std::thread::sleep(Duration::from_millis(200)); } }
    fn alive(&self) { let _ = std::fs::write(self.folder.join(ALIVE), ""); }

    /// Being let in, or one question for work and the work itself.
    fn turn(&mut self, version: &str) -> Result<(), Trouble> {
        if !self.server.is_let_in() { return self.be_let_in(); }
        let answer = self.server.post("/api/work/claim", json!({ "tool": version }))?;
        self.alive();
        let job = &answer["job"];
        // A pause in case the server answers at once: never a loop that floods it.
        let (Some(id), Some(video_id)) = (job["id"].as_i64(), job["videoID"].as_str().filter(|id| id.len() == 11 && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'))) else { self.pause(Duration::from_secs(1)); return Ok(()) };
        if job["kind"] != "download" { self.server.post(&format!("/api/work/{id}/failed"), json!({ "reason": "tool", "message": "this worker doesn't know that kind of work" }))?; return Ok(()); }
        println!("Downloading {video_id}.");
        let folder = self.folder.join("jobs").join(video_id);
        self.clear_others(&folder);
        let result = self.fetch(id, video_id, job, &folder);
        if self.stops() { return Ok(()); }
        match result {
            Ok(fetched) => self.deliver(id, video_id, &fetched, &folder),
            Err(Stopped::Cancelled) => { println!("{video_id} isn't wanted any more."); let _ = std::fs::remove_dir_all(folder); Ok(()) }
            Err(Stopped::Failed(failure)) => {
                println!("{video_id} wasn't downloaded ({}): {}", failure.reason, failure.message);
                self.server.post(&format!("/api/work/{id}/failed"), json!({ "reason": failure.reason, "needs": failure.needs, "message": failure.message }))?;
                // What is half here is kept for the next try, unless there is none.
                if !["busy", "offline", "update", "tool"].contains(&failure.reason) { let _ = std::fs::remove_dir_all(folder); }
                Ok(())
            }
        }
    }

    fn be_let_in(&mut self) -> Result<(), Trouble> {
        let (code, secret) = self.server.ask(&self.name)?;
        println!("Waiting to be let in: on the server's page, signed in as an admin, open Settings, Server Downloads and allow the code {code}.");
        loop {
            self.alive();
            self.pause(Duration::from_secs(3));
            if self.stops() { return Ok(()); }
            match self.server.collect(&secret) {
                Ok(true) => { println!("Let in."); return Ok(()); }
                Ok(false) => {}
                // Codes end after ten minutes: a new one is asked for.
                Err(Trouble::NotLetIn) => return Ok(()),
                Err(away) => return Err(away),
            }
        }
    }

    fn fetch(&self, id: i64, video_id: &str, job: &Value, folder: &Path) -> Result<Fetched, Stopped> {
        std::fs::create_dir_all(folder).map_err(|error| Stopped::Failed(Failure { reason: "workerDisk", needs: 0, message: error.to_string() }))?;
        let (height, room) = (job["height"].as_u64().unwrap_or(1080), job["room"].as_u64().unwrap_or(u64::MAX / 2));
        let mut tell = |report: Report| {
            if self.stops() { return false; }
            match self.server.post(&format!("/api/work/{id}/progress"), json!({ "step": report.step.as_str(), "done": report.done, "total": report.total, "speed": report.speed })) {
                Ok(answer) => { self.alive(); answer["cancelled"] != true }
                Err(Trouble::NotLetIn) => false,
                // The server restarts, or Wi-Fi hiccups: the work goes on and it is told later.
                Err(Trouble::Away(_)) => true,
            }
        };
        match self.tool.fetch(video_id, height, room, folder, &mut tell) {
            // One address that YouTube refused says little: asked afresh once before it
            // counts as "YouTube changed".
            Err(Stopped::Failed(Failure { reason: "update", .. })) => { self.pause(Duration::from_secs(30)); self.tool.fetch(video_id, height, room, folder, &mut tell) }
            result => result,
        }
    }

    fn deliver(&self, id: i64, video_id: &str, fetched: &Fetched, folder: &Path) -> Result<(), Trouble> {
        // Handing it over says nothing by itself, and takes a while over Wi-Fi.
        let size = std::fs::metadata(&fetched.video).map(|file| file.len()).unwrap_or(0);
        self.server.post(&format!("/api/work/{id}/progress"), json!({ "step": Step::Finishing.as_str(), "done": size, "total": size }))?;
        for attempt in 0.. {
            let answer = self.server.put(&format!("/api/work/{id}/video"), &fetched.video)?;
            if answer["cancelled"] == true { let _ = std::fs::remove_dir_all(folder); return Ok(()); }
            match answer["error"].as_str() {
                None => break,
                Some("full") => {
                    self.server.post(&format!("/api/work/{id}/failed"), json!({ "reason": "full", "needs": size }))?;
                    let _ = std::fs::remove_dir_all(folder);
                    return Ok(());
                }
                Some(_) if attempt < 2 => self.pause(AGAIN),
                // Left as it is: the server gives it out again, and it is here already.
                Some(word) => { self.server.post(&format!("/api/work/{id}/failed"), json!({ "reason": "offline", "message": format!("the server didn't take the file: {word}") }))?; return Ok(()); }
            }
        }
        for track in &fetched.captions {
            let path = format!("/api/work/{id}/captions?language={}{}", track.language, if track.is_generated { "&generated=1" } else { "" });
            if let Err(Trouble::Away(why)) = self.server.put(&path, &track.file) { println!("The captions in {} didn't arrive: {why}", track.language); }
        }
        let answer = self.server.post(&format!("/api/work/{id}/done"), fetched.details.clone())?;
        println!("{}", match answer["error"].as_str() { None => format!("{video_id} is on the server."), Some(word) => format!("The server didn't keep {video_id}: {word}") });
        let _ = std::fs::remove_dir_all(folder);
        Ok(())
    }

    /// Half a video nobody asks for any more only takes room.
    fn clear_others(&self, keep: &Path) {
        for entry in std::fs::read_dir(self.folder.join("jobs")).into_iter().flatten().flatten() { if entry.path() != keep { let _ = std::fs::remove_dir_all(entry.path()); } }
    }
}
