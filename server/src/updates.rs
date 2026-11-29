//! Whether a newer RSSTube has been published.
//!
//! The one question the server asks anyone but YouTube: GitHub, for the newest
//! release of this program. The address is fixed here and nothing is put into it,
//! so it says nothing about the library or who uses it, and nobody can point the
//! request anywhere else. It is asked only when an admin's page asks for it, at
//! most once a day, and never once an admin has turned the check off.
//!
//! The server never updates itself: whatever installed it (TrueNAS, Docker) does.
//! It only says that there is something to update to.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The newest published release: never a draft, never a pre-release.
pub const NEWEST_RELEASE: &str = "https://api.github.com/repos/macasasa/rsstube-tv/releases/latest";
/// A day between questions, however often the page is opened.
const ASK_EVERY: i64 = 24 * 60 * 60 * 1000;
/// After no answer (offline, GitHub busy): sooner, but not on every page.
const ASK_AGAIN_AFTER_FAILURE: i64 = 60 * 60 * 1000;
/// Release notes are a few lines; a page of them is cut here.
const LONGEST_NOTES: usize = 4000;
/// GitHub's answer for one release is a few kilobytes.
const LARGEST_ANSWER: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// "0.3.0", without the tag's "v".
    pub version: String,
    /// What is new, as plain text. Empty when the release says nothing.
    pub notes: String,
}

/// Where the newest release is asked for: GitHub's answer as text, or nothing.
pub trait Releases: Send + Sync {
    fn newest(&self) -> Option<String>;
}

/// The real GitHub.
pub struct GitHub { agent: ureq::Agent }

impl Default for GitHub {
    fn default() -> Self { Self::new() }
}

impl GitHub {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .http_status_as_error(false)
            // GitHub refuses a request without one. The name alone: not the version, not the system.
            .user_agent("RSSTube")
            .build().into();
        GitHub { agent }
    }
}

impl Releases for GitHub {
    fn newest(&self) -> Option<String> {
        let mut response = self.agent.get(NEWEST_RELEASE).header("Accept", "application/vnd.github+json").call().ok()?;
        if response.status().as_u16() != 200 { return None; }
        response.body_mut().with_config().limit(LARGEST_ANSWER).read_to_string().ok()
    }
}

/// Asks nobody: for the tests, and for a program that should never ask.
pub struct Nowhere;

impl Releases for Nowhere {
    fn newest(&self) -> Option<String> { None }
}

/// "0.3.0" or "v0.3.0" as numbers. Anything else (a name, a pre-release's
/// "0.3.0-beta") is not a version this server compares.
pub fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut number = || parts.next().filter(|part| !part.is_empty() && part.len() <= 9 && part.bytes().all(|byte| byte.is_ascii_digit())).and_then(|part| part.parse().ok());
    let numbers = [number()?, number()?, number()?];
    parts.next().is_none().then_some(numbers)
}

/// Whether `candidate` is a later version than `running`. Not a version: not newer.
pub fn is_newer(candidate: &str, running: &str) -> bool {
    matches!((numbers(candidate), numbers(running)), (Some(candidate), Some(running)) if candidate > running)
}

/// The release in GitHub's answer.
pub fn read(answer: &str) -> Option<Release> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
    if answer["draft"] == true || answer["prerelease"] == true { return None; }
    let version = answer["tag_name"].as_str().filter(|tag| numbers(tag).is_some())?.trim_start_matches('v').to_string();
    Some(Release { version, notes: notes(answer["body"].as_str().unwrap_or("")) })
}

/// A release's text as an admin reads it: without the line the Release workflow
/// signs every draft with, and no longer than a screen or two.
fn notes(body: &str) -> String {
    let kept: Vec<&str> = body.lines().map(str::trim_end).filter(|line| !line.trim_start().starts_with("Built by the Release workflow")).collect();
    let text = kept.join("\n");
    let text = text.trim();
    if text.chars().count() <= LONGEST_NOTES { return text.to_string(); }
    format!("{}…", text.chars().take(LONGEST_NOTES).collect::<String>().trim_end())
}

struct Known { ask_after: i64, newest: Option<Release> }

/// What was last heard, and when to ask again.
pub struct Updates { source: Arc<dyn Releases>, known: Mutex<Known> }

impl Updates {
    pub fn new(source: Arc<dyn Releases>) -> Self { Updates { source, known: Mutex::new(Known { ask_after: i64::MIN, newest: None }) } }

    /// The newest release as last heard, asking again when that was long ago.
    /// Held while asking: two pages opened at once are one question.
    pub fn newest(&self, now: i64) -> Option<Release> {
        let mut known = self.known.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if now >= known.ask_after {
            match self.source.newest().as_deref().and_then(read) {
                Some(release) => { known.newest = Some(release); known.ask_after = now + ASK_EVERY; }
                // What was heard before still stands.
                None => known.ask_after = now + ASK_AGAIN_AFTER_FAILURE,
            }
        }
        known.newest.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn versions_are_compared_as_numbers() {
        assert_eq!(numbers("0.3.0"), Some([0, 3, 0]));
        assert_eq!(numbers("v12.0.7"), Some([12, 0, 7]));
        for not_one in ["", "v", "1.2", "1.2.3.4", "1.2.x", "0.3.0-beta", "latest", "1..3", " 1.2.3", "1.2.99999999999999999999"] { assert_eq!(numbers(not_one), None, "{not_one}"); }
        assert!(is_newer("0.10.0", "0.9.9"), "by number, not by letter");
        assert!(is_newer("v1.0.0", "0.99.99") && is_newer("0.2.1", "0.2.0"));
        assert!(!is_newer("0.2.0", "0.2.0") && !is_newer("0.1.9", "0.2.0"));
        assert!(!is_newer("nightly", "0.2.0") && !is_newer("9.9.9", "a build of my own"));
    }

    #[test]
    fn a_release_is_read_from_githubs_answer() {
        let answer = r#"{"tag_name":"v0.3.0","draft":false,"prerelease":false,"body":"- The server tells an admin about a new version\r\n- Faster refresh\r\n\r\nBuilt by the Release workflow from 0123abc.\r\n"}"#;
        assert_eq!(read(answer), Some(Release { version: "0.3.0".into(), notes: "- The server tells an admin about a new version\n- Faster refresh".into() }));
        assert_eq!(read(r#"{"tag_name":"v0.3.0","body":null}"#).unwrap().notes, "", "a release that says nothing");
        assert_eq!(read(r#"{"tag_name":"v0.3.0","body":"Built by the Release workflow from 0123abc."}"#).unwrap().notes, "");
        for refused in [r#"{"tag_name":"v0.4.0","prerelease":true}"#, r#"{"tag_name":"v0.4.0","draft":true}"#, r#"{"tag_name":"nightly"}"#, r#"{"message":"Not Found"}"#, "<html>", ""] {
            assert_eq!(read(refused), None, "{refused}");
        }
        let long = read(&serde_json::json!({ "tag_name": "v1.0.0", "body": "é".repeat(LONGEST_NOTES + 500) }).to_string()).unwrap().notes;
        assert_eq!(long.chars().count(), LONGEST_NOTES + 1, "cut at a letter, with a mark that it was");
    }

    struct Counted { asked: AtomicUsize, answers: Mutex<Vec<Option<String>>> }

    impl Releases for Counted {
        fn newest(&self) -> Option<String> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.answers.lock().unwrap().remove(0)
        }
    }

    #[test]
    fn github_is_asked_once_a_day_and_sooner_only_after_no_answer() {
        let release = |tag: &str| Some(format!(r#"{{"tag_name":"{tag}","body":""}}"#));
        let source = Arc::new(Counted { asked: AtomicUsize::new(0), answers: Mutex::new(vec![None, release("v0.3.0"), None, release("v0.4.0")]) });
        let updates = Updates::new(source.clone());
        let asked = || source.asked.load(Ordering::SeqCst);
        let hour = 60 * 60 * 1000;
        assert_eq!((updates.newest(0), asked()), (None, 1), "no answer");
        assert_eq!((updates.newest(hour - 1), asked()), (None, 1), "not again on the next page");
        assert_eq!((updates.newest(hour).map(|release| release.version), asked()), (Some("0.3.0".into()), 2));
        assert_eq!((updates.newest(24 * hour).map(|release| release.version), asked()), (Some("0.3.0".into()), 2), "a day hasn't passed");
        assert_eq!((updates.newest(25 * hour).map(|release| release.version), asked()), (Some("0.3.0".into()), 3), "no answer: what was heard still stands");
        assert_eq!((updates.newest(26 * hour).map(|release| release.version), asked()), (Some("0.4.0".into()), 4));
    }

    /// The real GitHub. Not run by `cargo test`; ask for it:
    ///   cargo test live -- --ignored --nocapture
    #[test]
    #[ignore = "needs the network"]
    fn live_the_newest_release_from_the_real_github() {
        let release = GitHub::new().newest().as_deref().and_then(read).expect("a published release");
        println!("newest    {} ({} characters of notes)", release.version, release.notes.len());
        assert!(numbers(&release.version).is_some());
    }
}
