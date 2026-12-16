//! yt-dlp: the options it is always given, what it says while it works, and what its
//! refusals mean. It gets a video's ID and nothing else from outside; no settings
//! file, plugin or update of its own is ever used.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// H.264 with AAC in an MP4: the one file every app plays (docs/SERVER.md).
const FORMATS: &str = "bv*[vcodec^=avc1]+ba[acodec^=mp4a]/b[vcodec^=avc1][acodec^=mp4a]";
const PROGRESS: &str = "RSSTUBE|%(info.format_id)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s";
/// Captions kept of one video: an uploader may add dozens.
const MOST_CAPTIONS: usize = 8;
/// Silent for this long, it hangs: its own pauses are seconds.
const SILENCE: Duration = Duration::from_secs(15 * 60);
/// How often the server is told, at most, and at least.
const TELL_EVERY: Duration = Duration::from_secs(3);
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

impl Tool {
    pub fn version(&self) -> Option<String> {
        let answer = Command::new(&self.program).args(["--ignore-config", "--version"]).output().ok()?;
        let version = String::from_utf8_lossy(&answer.stdout).trim().to_string();
        (answer.status.success() && !version.is_empty()).then(|| format!("yt-dlp {version}"))
    }

    /// What every run has in common. `-t sleep` is yt-dlp's own advice for being a
    /// polite guest: pauses between requests, downloads and captions.
    fn options(&self, folder: &Path) -> Vec<String> {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        ["--ignore-config", "--no-plugin-dirs", "--no-update", "--no-remote-components", "--no-playlist", "--no-colors", "--newline", "--js-runtimes", "deno", "--socket-timeout", "30", "-t", "sleep"]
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

    fn caption_options(&self, languages: &[String], folder: &Path, info: &Path) -> Vec<String> {
        let mut options = self.options(folder);
        options.extend(["--load-info-json".into(), info.to_string_lossy().into_owned(), "--skip-download".into(), "--write-subs".into(), "--write-auto-subs".into(),
            "--sub-langs".into(), languages.join(","), "--sub-format".into(), "json3".into(), "--output".into(), "%(id)s.%(ext)s".into()]);
        options
    }

    /// Runs it. `tell(done, total)` is called every few seconds, whatever it does, and
    /// answers whether to go on.
    fn run(&self, options: &[String], tell: &mut dyn FnMut(u64, u64) -> bool) -> Result<Run, Failure> {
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
                cancelled = !tell(progress.done(), progress.total());
            }
            let hangs = heard.elapsed() > SILENCE;
            if hangs { said.push_str("ERROR: timed out: it said nothing for too long\n"); }
            if cancelled || hangs { let _ = child.kill(); break; }
        }
        let worked = child.wait().is_ok_and(|status| status.success()) && !cancelled;
        Ok(Run { worked, said, cancelled })
    }

    /// Brings one video into `folder`. What an earlier try left there is gone on with.
    pub fn fetch(&self, video_id: &str, height: u64, room: u64, folder: &Path, tell: &mut dyn FnMut(u64, u64) -> bool) -> Result<Fetched, Stopped> {
        let (video, info) = (folder.join(format!("{video_id}.mp4")), folder.join(format!("{video_id}.info.json")));
        let run = self.run(&self.video_options(video_id, height, room, folder), tell).map_err(Stopped::Failed)?;
        if run.cancelled { return Err(Stopped::Cancelled); }
        let details = std::fs::read(&info).ok().and_then(|text| serde_json::from_slice::<Value>(&text).ok()).unwrap_or(Value::Null);
        if !run.worked || !video.is_file() { return Err(Stopped::Failed(failure(&run.said, &details, room))); }
        // Captions are an extra: a video without them is still the video.
        let wanted = languages(&details);
        if !wanted.is_empty() {
            let run = self.run(&self.caption_options(&wanted, folder, &info), &mut |_, _| tell(1, 1)).map_err(Stopped::Failed)?;
            if run.cancelled { return Err(Stopped::Cancelled); }
        }
        let captions = wanted.iter().filter_map(|name| captions(folder, video_id, name, &details)).collect();
        Ok(Fetched { video, captions, details: about(&details) })
    }
}

/// How far it is: the picture and the sound are two files, one after the other.
#[derive(Default)]
struct Progress { files: HashMap<String, (u64, u64)> }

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

    /// A stand-in for yt-dlp: a script that does as told.
    fn pretend(script: &str) -> (Tool, PathBuf) {
        let folder = std::env::temp_dir().join(format!("rsstube-worker-test-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("yt-dlp");
        std::fs::write(&program, format!("#!/bin/sh\ncd '{}'\n{script}\n", folder.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (Tool { program, cache: folder.join("cache") }, folder)
    }

    #[test]
    fn a_video_comes_with_its_captions_and_what_is_known_of_it() {
        let (tool, folder) = pretend(r#"case "$*" in
            *--skip-download*) echo '{}' > x.en.json3; echo '{}' > x.en-orig.json3;;
            *) echo "$@" > options; echo 'RSSTUBE|1|10|10|NA'; echo film > x.mp4
               echo '{"title":"T","channel":"C","channel_id":"UC1","timestamp":5,"language":"en","subtitles":{"en":[]},"automatic_captions":{"en-orig":[],"fi":[]}}' > x.info.json;;
            esac"#);
        let fetched = match tool.fetch("x", 720, 1000, &folder, &mut |_, _| true) { Ok(fetched) => fetched, Err(stopped) => panic!("{stopped:?}") };
        assert_eq!(fetched.details, json!({ "title": "T", "channelTitle": "C", "channelID": "UC1", "publishedAt": 5000 }));
        assert_eq!(fetched.captions.iter().map(|track| (track.language.as_str(), track.is_generated)).collect::<Vec<_>>(), [("en", false), ("en", true)]);
        let options = std::fs::read_to_string(folder.join("options")).unwrap();
        for fixed in ["--ignore-config", "--no-plugin-dirs", "--no-update", "res:720", "--max-filesize 1000", "-- https://www.youtube.com/watch?v=x"] { assert!(options.contains(fixed), "{fixed}: {options}"); }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn one_nobody_wants_any_more_is_stopped() {
        let (tool, folder) = pretend("exec sleep 60");
        let started = Instant::now();
        assert!(matches!(tool.fetch("x", 720, 1000, &folder, &mut |_, _| false), Err(Stopped::Cancelled)));
        assert!(started.elapsed() < Duration::from_secs(20));
        let _ = std::fs::remove_dir_all(folder);
    }
}
