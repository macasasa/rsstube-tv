//! yt-dlp: the options it is always given, what it says while it works, and what its
//! refusals mean. It gets a video's ID and nothing else from outside; no settings
//! file, plugin or update of its own is ever used.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// H.264 with AAC in an MP4: the one file every app plays (docs/SERVER.md).
const FORMATS: &str = "bv*[vcodec^=avc1]+ba[acodec^=mp4a]/b[vcodec^=avc1][acodec^=mp4a]";
/// The sharper one, of more than 1080p, which YouTube has only in AV1 and VP9: both sides
/// count, so an upright 1080p video isn't one. Not in HDR, which few screens show right.
const SHARPER: &str = "bv*[vcodec~='^(av01|vp0?9)'][height>1080][width>1080][dynamic_range=SDR]+ba[acodec^=mp4a]";
const PROGRESS: &str = "RSSTUBE|%(info.format_id)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s";
/// Captions kept of one video: an uploader may add dozens.
const MOST_CAPTIONS: usize = 8;
/// Silent for this long, it hangs: its own pauses are seconds.
const SILENCE: Duration = Duration::from_secs(15 * 60);
/// How often the server is told, at most, and at least.
const TELL_EVERY: Duration = Duration::from_secs(1);
/// The speed is what came in over the last few seconds: each moment by itself jumps about.
const SPEED_OVER: Duration = Duration::from_secs(3);
const KEPT_OUTPUT: usize = 60_000;

/// Where the tools and the files are.
#[derive(Clone)]
pub struct Tool { pub program: PathBuf, pub cache: PathBuf }

/// What a run came to.
pub struct Run { pub worked: bool, pub said: String, pub cancelled: bool }

/// A video that is there: its file, the captions beside it, and what is known of it.
pub struct Fetched { pub video: PathBuf, pub captions: Vec<Captions>, pub details: Value }
#[derive(Debug, PartialEq)]
pub struct Captions { pub file: PathBuf, pub language: String, pub is_generated: bool }

/// Why there is none: a word the server knows, the room it needs, and what the tool said.
#[derive(Debug, PartialEq)]
pub struct Failure { pub reason: &'static str, pub needs: u64, pub message: String }
#[derive(Debug, PartialEq)]
pub enum Stopped { Cancelled, Failed(Failure) }

/// What it is busy with, for a screen to say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step { Asking, Downloading, Sharper, Finishing, Converting }
impl Step { pub fn as_str(self) -> &'static str { match self { Step::Asking => "asking", Step::Downloading => "downloading", Step::Sharper => "sharper", Step::Finishing => "finishing", Step::Converting => "converting" } } }

/// How far one video is: bytes so far and in all, and bytes a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Report { pub step: Step, pub done: u64, pub total: u64, pub speed: u64 }

impl Tool {
    pub fn version(&self) -> Option<String> {
        let answer = Command::new(&self.program).args(["--ignore-config", "--version"]).output().ok()?;
        let version = String::from_utf8_lossy(&answer.stdout).trim().to_string();
        (answer.status.success() && !version.is_empty()).then(|| format!("yt-dlp {version}"))
    }

    /// What every run has in common. The pauses between requests and captions are
    /// yt-dlp's own advice for being a polite guest (`-t sleep`). The one between videos
    /// is the server's: yt-dlp's would come twice for each, before the picture and the sound.
    fn options(&self, folder: &Path) -> Vec<String> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        ["--ignore-config", "--no-plugin-dirs", "--no-update", "--no-remote-components", "--no-playlist", "--no-colors", "--newline", "--js-runtimes", "deno", "--socket-timeout", "30", "--sleep-requests", "0.75", "--sleep-subtitles", "5"]
            .iter().map(|option| option.to_string()).chain(["--cache-dir".into(), text(&self.cache), "--paths".into(), text(folder)]).collect()
    }

    fn video_options(&self, video_id: &str, height: u64, room: u64, folder: &Path) -> Vec<String> {
        let mut options = self.options(folder);
        options.extend(["--format".into(), FORMATS.into(),
            // `res` is the smaller side, so an upright video isn't taken for a tall one.
            "--format-sort".into(), format!("res:{height}"), "--merge-output-format".into(), "mp4".into(),
            "--match-filters".into(), "!is_live".into(), "--max-filesize".into(), room.to_string(), "--write-info-json".into(),
            "--progress".into(), "--progress-template".into(), format!("download:{PROGRESS}"), "--output".into(), "%(id)s.%(ext)s".into(),
            "--".into(), format!("https://www.youtube.com/watch?v={video_id}")]);
        options
    }

    /// `info`: what the first run wrote down, so YouTube isn't asked again; none when the
    /// sharper file is all that is wanted.
    fn sharper_options(&self, video_id: &str, height: u64, room: u64, folder: &Path, info: Option<&Path>) -> Vec<String> {
        let mut options = self.options(folder);
        options.extend(["--format".into(), SHARPER.into(), "--format-sort".into(), format!("res:{height},fps,vcodec"), "--merge-output-format".into(), "mp4".into(),
            "--max-filesize".into(), room.to_string(), "--progress".into(), "--progress-template".into(), format!("download:{PROGRESS}"), "--output".into(), "%(id)s.high.%(ext)s".into()]);
        match info {
            Some(info) => options.extend(["--load-info-json".into(), info.to_string_lossy().into_owned()]),
            None => options.extend(["--match-filters".into(), "!is_live".into(), "--".into(), format!("https://www.youtube.com/watch?v={video_id}")]),
        }
        options
    }

    fn caption_options(&self, languages: &[String], folder: &Path, info: &Path) -> Vec<String> {
        let mut options = self.options(folder);
        options.extend(["--load-info-json".into(), info.to_string_lossy().into_owned(), "--skip-download".into(), "--write-subs".into(), "--write-auto-subs".into(),
            "--sub-langs".into(), languages.join(","), "--sub-format".into(), "json3".into(), "--output".into(), "%(id)s.%(ext)s".into()]);
        options
    }

    /// Runs it. `tell` is called every second, whatever it does, and answers whether to go on.
    fn run(&self, options: &[String], tell: &mut dyn FnMut(&mut Progress) -> bool) -> Result<Run, Failure> {
        let mut child = Command::new(&self.program).args(options).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
            .map_err(|error| Failure { reason: "tool", needs: 0, message: format!("yt-dlp doesn't start: {error}") })?;
        let (send, lines) = channel();
        let outputs: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().expect("its output")), Box::new(child.stderr.take().expect("its errors"))];
        for output in outputs {
            let send = send.clone();
            std::thread::spawn(move || {
                // Bytes, not text: a title in an odd encoding must not end the reading.
                let mut output = BufReader::new(output);
                let mut line = Vec::new();
                while output.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                    if send.send(String::from_utf8_lossy(&line).trim_end().to_string()).is_err() { break; }
                    line.clear();
                }
            });
        }
        drop(send);
        let (mut said, mut progress, mut cancelled) = (String::new(), Progress::default(), false);
        let (mut told, mut heard) = (Instant::now(), Instant::now());
        loop {
            match lines.recv_timeout(TELL_EVERY) {
                Ok(line) => { heard = Instant::now(); if !progress.read(&line) && said.len() < KEPT_OUTPUT { said.push_str(&line); said.push('\n'); } }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if told.elapsed() >= TELL_EVERY {
                told = Instant::now();
                cancelled = !tell(&mut progress);
            }
            let hangs = heard.elapsed() > SILENCE;
            if hangs { said.push_str("ERROR: timed out: it said nothing for too long\n"); }
            if cancelled || hangs { let _ = child.kill(); break; }
        }
        let worked = child.wait().is_ok_and(|status| status.success()) && !cancelled;
        Ok(Run { worked, said, cancelled })
    }

    /// Brings the sharper file of a video into `folder`: None when YouTube has none. `asked`:
    /// the first run was just now, and what it wrote down still holds.
    pub fn fetch_sharper(&self, video_id: &str, height: u64, room: u64, folder: &Path, asked: bool, tell: &mut dyn FnMut(Report) -> bool) -> Result<Option<PathBuf>, Stopped> {
        let (video, info) = (folder.join(format!("{video_id}.high.mp4")), folder.join(format!("{video_id}.info.json")));
        let run = self.run(&self.sharper_options(video_id, height, room, folder, asked.then_some(info.as_path())), &mut |progress| {
            let report = progress.report(0, Instant::now());
            tell(Report { step: match report.step { Step::Downloading => Step::Sharper, step => step }, ..report })
        }).map_err(Stopped::Failed)?;
        if run.cancelled { return Err(Stopped::Cancelled); }
        if run.worked && video.is_file() { return Ok(Some(video)); }
        if run.said.to_lowercase().contains("requested format is not available") { return Ok(None); }
        Err(Stopped::Failed(failure(&run.said, &Value::Null, room)))
    }

    /// Brings one video into `folder`. What an earlier try left there is gone on with.
    pub fn fetch(&self, video_id: &str, height: u64, room: u64, folder: &Path, tell: &mut dyn FnMut(Report) -> bool) -> Result<Fetched, Stopped> {
        let (video, info) = (folder.join(format!("{video_id}.mp4")), folder.join(format!("{video_id}.info.json")));
        let (mut expected, mut last) = (None, Report { step: Step::Asking, done: 0, total: 0, speed: 0 });
        let run = self.run(&self.video_options(video_id, height, room, folder), &mut |progress| {
            // Written before the first byte comes. The sound's size is in it, so the whole is
            // known from the start, and a picture that is there isn't taken for everything.
            if expected.is_none() && progress.total() > 0 { expected = Some(expected_size(&info)); }
            last = progress.report(expected.unwrap_or(0), Instant::now());
            tell(last)
        }).map_err(Stopped::Failed)?;
        if run.cancelled { return Err(Stopped::Cancelled); }
        let details = std::fs::read(&info).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()).unwrap_or(Value::Null);
        if !run.worked || !video.is_file() { return Err(Stopped::Failed(failure(&run.said, &details, room))); }
        // Captions are an extra: a video without them is still the video.
        let wanted = languages(&details);
        if !wanted.is_empty() {
            let finishing = Report { step: Step::Finishing, speed: 0, ..last };
            let run = self.run(&self.caption_options(&wanted, folder, &info), &mut |_| tell(finishing)).map_err(Stopped::Failed)?;
            if run.cancelled { return Err(Stopped::Cancelled); }
        }
        let captions = wanted.iter().filter_map(|name| captions(folder, video_id, name, &details)).collect();
        Ok(Fetched { video, captions, details: about(&details) })
    }
}

/// How far it is: the picture and the sound are two files, one after the other.
#[derive(Default)]
struct Progress { files: HashMap<String, (u64, u64)>, seen: VecDeque<(Instant, u64)> }

impl Progress {
    /// Whether the line was about progress.
    fn read(&mut self, line: &str) -> bool {
        let Some(rest) = line.strip_prefix("RSSTUBE|") else { return false };
        let parts: Vec<&str> = rest.split('|').collect();
        let number = |at: usize| parts.get(at).and_then(|text| text.parse::<f64>().ok()).filter(|number| number.is_finite() && *number >= 0.0).map(|number| number as u64);
        if let (Some(file), Some(done)) = (parts.first(), number(1)) { self.files.insert(file.to_string(), (done, number(2).or(number(3)).unwrap_or(done).max(done))); }
        true
    }
    fn done(&self) -> u64 { self.files.values().map(|(done, _)| done).sum() }
    fn total(&self) -> u64 { self.files.values().map(|(_, total)| total).sum() }

    /// As it is `now`, out of `expected` bytes when that is more than it knows of by itself.
    fn report(&mut self, expected: u64, now: Instant) -> Report {
        let (done, total) = (self.done(), self.total().max(expected));
        self.seen.push_back((now, done));
        // One from before the window stays, to count from.
        while self.seen.get(1).is_some_and(|(at, _)| now.duration_since(*at) >= SPEED_OVER) { self.seen.pop_front(); }
        let (since, before) = self.seen[0];
        let time = now.duration_since(since).as_secs_f64();
        let step = if total == 0 { Step::Asking } else if done >= total { Step::Finishing } else { Step::Downloading };
        let speed = if step == Step::Downloading && time > 0.0 { (done.saturating_sub(before) as f64 / time) as u64 } else { 0 };
        Report { step, done, total, speed }
    }
}

/// The size of the picture and the sound together, as YouTube says it; 0 when it doesn't.
fn expected_size(info: &Path) -> u64 {
    let details = std::fs::read(info).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()).unwrap_or(Value::Null);
    let size = |file: &Value| file["filesize"].as_f64().or(file["filesize_approx"].as_f64()).filter(|size| *size >= 0.0).map(|size| size as u64);
    match details["requested_formats"].as_array() {
        // One of them unknown: the sum would be too little, and is worked out as they come.
        Some(files) => files.iter().map(size).sum::<Option<u64>>().unwrap_or(0),
        None => size(&details).unwrap_or(0),
    }
}

/// The caption tracks to fetch, by yt-dlp's names: the uploader's own, and what
/// YouTube heard in the video's own language (never its translations).
fn languages(details: &Value) -> Vec<String> {
    let names = |key: &str| details.get(key).and_then(Value::as_object).map(|tracks| tracks.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let plain = |name: &String| (2..=20).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    let spoken = details.get("language").and_then(Value::as_str).unwrap_or("");
    let mut own: Vec<String> = names("subtitles").into_iter().filter(|name| name != "live_chat").filter(plain).collect();
    // The spoken language and English first, should there be more than are kept.
    own.sort_by_key(|name| (name.split('-').next() != spoken.split('-').next(), !name.starts_with("en"), name.clone()));
    own.truncate(MOST_CAPTIONS - 1);
    let heard = names("automatic_captions");
    let generated = heard.iter().find(|name| name.ends_with("-orig")).or_else(|| heard.iter().find(|name| !spoken.is_empty() && *name == spoken)).filter(|name| plain(name) && !own.contains(name)).cloned();
    own.extend(generated);
    own
}

fn captions(folder: &Path, video_id: &str, name: &str, details: &Value) -> Option<Captions> {
    let file = folder.join(format!("{video_id}.{name}.json3"));
    if !file.is_file() { return None; }
    let is_own = details.get("subtitles").and_then(|tracks| tracks.get(name)).is_some();
    Some(Captions { file, language: name.strip_suffix("-orig").unwrap_or(name).to_string(), is_generated: !is_own })
}

/// What the server names the file after when no library knows the video.
fn about(details: &Value) -> Value {
    let text = |key: &str| details.get(key).and_then(Value::as_str);
    json!({ "title": text("title"), "channelTitle": text("channel").or(text("uploader")), "channelID": text("channel_id"),
        "publishedAt": details.get("timestamp").and_then(Value::as_i64).map(|seconds| seconds * 1000) })
}

/// What its refusal means. The first line that says something known decides, the
/// causes that concern everything before those of one video.
fn failure(said: &str, details: &Value, room: u64) -> Failure {
    let errors: Vec<&str> = said.lines().filter(|line| line.starts_with("ERROR") || line.starts_with("WARNING") || line.contains("max-filesize") || line.contains("does not pass filter")).collect();
    let low = errors.join("\n").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| low.contains(word));
    let size = details.get("filesize_approx").or(details.get("filesize")).and_then(Value::as_f64).unwrap_or(0.0) as u64;
    let reason = if has(&["not a bot", "http error 429", "too many requests", "rate-limited", "try again later"]) { "busy" }
        else if has(&["no space left"]) { "workerDisk" }
        else if has(&["larger than max-filesize"]) { "full" }
        else if has(&["confirm your age", "age-restricted"]) { "signIn" }
        else if has(&["members-only", "join this channel", "members on level"]) { "members" }
        else if has(&["premieres in", "live event will begin", "does not pass filter", "this live event"]) { "later" }
        else if has(&["private video", "video unavailable", "video is unavailable", "video is not available", "has been removed", "been terminated", "not made this video available in your country", "copyright", "no longer available", "video is private"]) { "gone" }
        else if has(&["requested format is not available", "unable to extract", "failed to extract", "http error 403", "signature", "challenge solving failed", "only images are available"]) { "update" }
        else if has(&["name resolution", "getaddrinfo", "timed out", "connection refused", "connection reset", "network is unreachable", "unable to download webpage", "unable to connect", "remote end closed"]) { "offline" }
        else { "tool" };
    let message = errors.iter().rev().find(|line| line.starts_with("ERROR")).or(errors.last()).map(|line| line.chars().take(300).collect()).unwrap_or_else(|| "yt-dlp ended without a file".into());
    Failure { reason, needs: if reason == "full" { size.max(room.saturating_add(1)) } else { 0 }, message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn reason(said: &str) -> &'static str { failure(said, &Value::Null, 0).reason }

    #[test]
    fn its_refusals_are_told_apart() {
        for (said, means) in [
            ("ERROR: [youtube] x: Sign in to confirm you’re not a bot. Use --cookies-from-browser", "busy"),
            ("ERROR: [youtube] x: Unable to download webpage: HTTP Error 429: Too Many Requests", "busy"),
            ("ERROR: [youtube] x: Video unavailable. This content isn't available, try again later. The current session has been rate-limited by YouTube", "busy"),
            ("ERROR: [youtube] x: This video is unavailable", "gone"),
            ("ERROR: [youtube] x: Private video. Sign in if you've been granted access to this video", "gone"),
            ("ERROR: [youtube] x: The uploader has not made this video available in your country", "gone"),
            ("WARNING: [youtube] x: This video is age-restricted; some formats may be missing\nERROR: [youtube] x: Requested format is not available.", "signIn"),
            ("ERROR: [youtube] x: Sign in to confirm your age.", "signIn"),
            ("ERROR: [youtube] x: Join this channel to get access to members-only content", "members"),
            ("ERROR: [youtube] x: Premieres in 3 hours", "later"),
            ("[download] x does not pass filter (!is_live), skipping ..", "later"),
            ("ERROR: [youtube] x: Requested format is not available. Use --list-formats", "update"),
            ("ERROR: unable to download video data: HTTP Error 403: Forbidden", "update"),
            ("ERROR: [youtube] x: Unable to download API page: [Errno -3] Temporary failure in name resolution", "offline"),
            ("ERROR: unable to write data: [Errno 28] No space left on device", "workerDisk"),
            ("ERROR: something nobody has seen before", "tool"),
            ("[download] a title with Private video in it", "tool"),
            ("", "tool"),
        ] { assert_eq!(reason(said), means, "{said}"); }
        let large = failure("[download] File is larger than max-filesize (900 bytes > 500 bytes). Aborting.", &json!({ "filesize_approx": 1200.5 }), 500);
        assert_eq!((large.reason, large.needs), ("full", 1200));
        assert_eq!(failure("File is larger than max-filesize", &Value::Null, 500).needs, 501, "never the same try again");
    }

    #[test]
    fn captions_are_the_uploaders_and_what_was_heard_never_translations() {
        let tracks = |names: &[&str]| Value::Object(names.iter().map(|name| (name.to_string(), json!([]))).collect());
        assert_eq!(languages(&json!({ "language": "en", "subtitles": tracks(&["fi", "en", "live_chat", "de", "../x"]), "automatic_captions": tracks(&["af", "en", "en-orig", "zu"]) })), ["en", "de", "fi", "en-orig"]);
        assert_eq!(languages(&json!({ "language": "fi", "subtitles": {}, "automatic_captions": tracks(&["af", "fi"]) })), ["fi"]);
        assert_eq!(languages(&json!({ "automatic_captions": tracks(&["af", "fi"]) })), Vec::<String>::new());
        let many: Vec<String> = (0..50).map(|number| format!("x{number:02}")).collect();
        assert_eq!(languages(&json!({ "subtitles": tracks(&many.iter().map(String::as_str).collect::<Vec<_>>()) })).len(), MOST_CAPTIONS - 1);
    }

    #[test]
    fn the_picture_and_the_sound_count_as_one() {
        let mut progress = Progress::default();
        assert!(progress.read("RSSTUBE|299|50|100|NA") && progress.read("RSSTUBE|299|100|100|NA") && progress.read("RSSTUBE|140|5|NA|10.6"));
        assert_eq!((progress.done(), progress.total()), (105, 110));
        assert!(!progress.read("[download] Destination: x") && progress.read("RSSTUBE|140|NA|NA|NA"));
    }

    #[test]
    fn it_says_how_fast_it_goes_and_never_ends_twice() {
        let (mut progress, start) = (Progress::default(), Instant::now());
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        assert_eq!(progress.report(0, at(0)), Report { step: Step::Asking, done: 0, total: 0, speed: 0 });
        progress.read("RSSTUBE|299|40|100|NA");
        assert_eq!(progress.report(120, at(2)), Report { step: Step::Downloading, done: 40, total: 120, speed: 20 });
        progress.read("RSSTUBE|299|100|100|NA");
        assert_eq!(progress.report(120, at(4)), Report { step: Step::Downloading, done: 100, total: 120, speed: 25 }, "the picture is there, the sound isn't");
        // Nothing for a while is no speed, not the last one kept.
        assert_eq!(progress.report(120, at(8)).speed, 0);
        progress.read("RSSTUBE|140|20|20|NA");
        assert_eq!(progress.report(120, at(9)), Report { step: Step::Finishing, done: 120, total: 120, speed: 0 });
    }

    #[test]
    fn the_whole_size_is_known_from_the_start() {
        let info = std::env::temp_dir().join(format!("rsstube-worker-info-{}.json", std::process::id()));
        let size = |details: Value| { std::fs::write(&info, details.to_string()).unwrap(); expected_size(&info) };
        assert_eq!(size(json!({ "requested_formats": [{ "filesize": 100 }, { "filesize": null, "filesize_approx": 20.5 }] })), 120);
        assert_eq!(size(json!({ "requested_formats": [{ "filesize": 100 }, {}] })), 0);
        assert_eq!(size(json!({ "filesize_approx": 70 })), 70);
        let _ = std::fs::remove_file(&info);
        assert_eq!(expected_size(&info), 0);
    }

    /// A stand-in for yt-dlp: a script that does as told.
    fn pretend(script: &str) -> (Tool, PathBuf) {
        let folder = std::env::temp_dir().join(format!("rsstube-worker-test-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("yt-dlp");
        std::fs::write(&program, format!("#!/bin/sh\n[ \"$1\" = --probe ] && exit 0\ncd '{}'\n{script}\n", folder.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Another test's thread may fork while this file is still open for writing, and the
        // copy keeps it open until it starts its own program: Linux then refuses to start
        // this one ("Text file busy") for a moment. Waited out here, not in the worker.
        for _ in 0..100 {
            if std::process::Command::new(&program).arg("--probe").status().is_ok() { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        (Tool { program, cache: folder.join("cache") }, folder)
    }

    #[test]
    fn a_video_comes_with_its_captions_and_what_is_known_of_it() {
        let (tool, folder) = pretend(r#"case "$*" in
            *--skip-download*) echo '{}' > x.en.json3; echo '{}' > x.en-orig.json3;;
            *) echo "$@" > options; echo 'RSSTUBE|1|10|10|NA'; echo film > x.mp4
               echo '{"title":"T","channel":"C","channel_id":"UC1","timestamp":5,"language":"en","subtitles":{"en":[]},"automatic_captions":{"en-orig":[],"fi":[]}}' > x.info.json;;
            esac"#);
        let fetched = match tool.fetch("x", 720, 1000, &folder, &mut |_| true) { Ok(fetched) => fetched, Err(stopped) => panic!("{stopped:?}") };
        assert_eq!(fetched.details, json!({ "title": "T", "channelTitle": "C", "channelID": "UC1", "publishedAt": 5000 }));
        assert_eq!(fetched.captions.iter().map(|track| (track.language.as_str(), track.is_generated)).collect::<Vec<_>>(), [("en", false), ("en", true)]);
        let options = std::fs::read_to_string(folder.join("options")).unwrap();
        assert!(!options.contains("-t sleep") && !options.contains("--sleep-interval"), "the pause between videos is the server's: {options}");
        for fixed in ["--ignore-config", "--no-plugin-dirs", "--no-update", "res:720", "--max-filesize 1000", "-- https://www.youtube.com/watch?v=x"] { assert!(options.contains(fixed), "{fixed}: {options}"); }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_sharper_one_comes_from_the_same_question() {
        let (tool, folder) = pretend(r#"echo "$@" > options; echo 'RSSTUBE|1|10|10|NA'; echo film > x.high.mp4"#);
        let options = || std::fs::read_to_string(folder.join("options")).unwrap();
        assert_eq!(tool.fetch_sharper("x", 2160, 1000, &folder, true, &mut |_| true).unwrap(), Some(folder.join("x.high.mp4")));
        for fixed in ["--load-info-json", "res:2160,fps,vcodec", "--max-filesize 1000", "--ignore-config"] { assert!(options().contains(fixed), "{fixed}: {}", options()); }
        assert!(!options().contains("https://"), "YouTube isn't asked twice");
        tool.fetch_sharper("x", 2160, 1000, &folder, false, &mut |_| true).unwrap();
        assert!(options().contains("-- https://www.youtube.com/watch?v=x") && !options().contains("--load-info-json"));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_video_without_a_sharper_one_is_no_failure() {
        let (tool, folder) = pretend("echo 'ERROR: [youtube] x: Requested format is not available. Use --list-formats' >&2; exit 1");
        assert_eq!(tool.fetch_sharper("x", 2160, 1000, &folder, true, &mut |_| true).unwrap(), None);
        let (tool, folder) = pretend("echo 'ERROR: [youtube] x: Sign in to confirm you are not a bot' >&2; exit 1");
        assert!(matches!(tool.fetch_sharper("x", 2160, 1000, &folder, true, &mut |_| true), Err(Stopped::Failed(Failure { reason: "busy", .. }))));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn one_nobody_wants_any_more_is_stopped() {
        let (tool, folder) = pretend("exec sleep 60");
        let started = Instant::now();
        assert!(matches!(tool.fetch("x", 720, 1000, &folder, &mut |_| false), Err(Stopped::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(20));
        let _ = std::fs::remove_dir_all(folder);
    }
}
