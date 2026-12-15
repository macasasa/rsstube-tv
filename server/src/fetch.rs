//! The real network: one request to YouTube, as a desktop browser that sends no
//! cookies but the consent choice.
//!
//! The server only ever requests YouTube's own addresses. That is checked here, at
//! the last step, whatever asked for the request: a server that fetches any address
//! it is handed can be pointed at the home network it sits in. (The one request
//! that isn't YouTube's doesn't come through here and is handed no address: see
//! `updates.rs`.)

use std::time::Duration;

use crate::youtube::{Failure, Fetch};

/// Channel pages only contain the channel ID for desktop browsers.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
/// "Reject all" on YouTube's EU consent page; without it European requests are
/// redirected to consent.youtube.com instead of the page.
const CONSENT: &str = "SOCS=CAI";
/// A channel page is a megabyte or two; nothing asked for here is near this.
const LARGEST_ANSWER: u64 = 20 * 1024 * 1024;

pub struct Network { agent: ureq::Agent }

impl Default for Network {
    fn default() -> Self { Self::new() }
}

/// YouTube's own host for videos' pictures, the only one asked for a picture.
const PICTURES: &str = "i.ytimg.com";

/// Whether the server may request this address at all.
pub fn is_youtube(address: &str) -> bool {
    let Ok(url) = url::Url::parse(address) else { return false };
    let host = url.host_str().unwrap_or("").to_lowercase();
    url.scheme() == "https" && url.port().is_none() && url.username().is_empty()
        && (host == "youtu.be" || host == PICTURES || ["youtube.com", "youtube-nocookie.com"].iter().any(|site| host == *site || host.ends_with(&format!(".{site}"))))
}

impl Network {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(5)
            // A 404 is an answer to read, not a failure of the request.
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .build().into();
        Network { agent }
    }

    fn read(&self, sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<String, Failure> {
        // An answer cut off mid-way is no answer.
        Self::answered(sent)?.body_mut().with_config().limit(LARGEST_ANSWER).read_to_string().map_err(|_| Failure::Offline)
    }

    fn answered(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<ureq::http::Response<ureq::Body>, Failure> {
        let response = sent.map_err(|_| Failure::Offline)?;
        let status = response.status().as_u16();
        if status == 429 || status >= 500 { return Err(Failure::Busy); }
        if !(200..300).contains(&status) { return Err(Failure::NotThere); }
        Ok(response)
    }
}

impl Fetch for Network {
    fn get(&self, url: &str) -> Result<String, Failure> {
        if !is_youtube(url) { return Err(Failure::NotThere); }
        self.read(self.agent.get(url).header("Accept-Language", "en").header("Cookie", CONSENT).call())
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, Failure> {
        if !is_youtube(url) { return Err(Failure::NotThere); }
        Self::answered(self.agent.get(url).call())?.body_mut().with_config().limit(LARGEST_ANSWER).read_to_vec().map_err(|_| Failure::Offline)
    }

    fn post_json(&self, url: &str, body: &str) -> Result<String, Failure> {
        if !is_youtube(url) { return Err(Failure::NotThere); }
        self.read(self.agent.post(url).header("Accept-Language", "en").header("Cookie", CONSENT).header("Content-Type", "application/json").send(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ids::urls;
    use crate::youtube::{Web, YouTube};

    #[test]
    fn only_youtubes_own_addresses_are_ever_requested() {
        for allowed in ["https://www.youtube.com/watch?v=x", "https://youtube.com/@a", "https://m.youtube.com/", "https://youtu.be/x",
            "https://www.youtube-nocookie.com/embed/x", "https://i.ytimg.com/vi/x/hqdefault.jpg", &urls::oembed("CpD0CIuIlR8"), urls::BROWSE_CONTINUATION] {
            assert!(is_youtube(allowed), "{allowed}");
        }
        for refused in ["http://www.youtube.com/", "https://127.0.0.1/", "https://[::1]/", "https://printer.local/", "https://localhost/", "https://youtube.com.evil.example/",
            "https://evilyoutube.com/", "https://evil.i.ytimg.com/", "https://www.youtube.com:8443/", "https://user@www.youtube.com/", "file:///etc/passwd", "https://", "not an address"] {
            assert!(!is_youtube(refused), "{refused}");
        }
        assert_eq!(Network::new().get("https://router.home/admin"), Err(Failure::NotThere));
        assert_eq!(Network::new().post_json("http://localhost:8080/", "{}"), Err(Failure::NotThere));
    }

    /// The real YouTube. Not run by `cargo test`; ask for it:
    ///   cargo test live -- --ignored --nocapture
    #[test]
    #[ignore = "needs the network"]
    fn live_a_channel_a_video_and_a_playlist_from_the_real_site() {
        let youtube = Web { fetch: Network::new(), now: || 1_800_000_000_000 };
        let channel = youtube.resolve_channel(&crate::core::links::ChannelInput::Page("https://www.youtube.com/@veritasium".into())).unwrap().unwrap();
        assert_eq!(channel.handle.as_deref(), Some("@veritasium"));
        println!("channel   {} {} avatar {}", channel.channel_id, channel.title, channel.avatar_url.is_some());
        let feed = youtube.channel_videos(&channel.channel_id, true, false).unwrap();
        println!("feed      {} videos, from the page: {}", feed.feed.videos.len(), feed.from_page);
        let page = youtube.channel_videos(&channel.channel_id, true, true).unwrap();
        println!("page      {} videos, with a length: {}", page.feed.videos.len(), page.feed.videos.iter().filter(|video| video.duration.is_some()).count());
        let watch = youtube.watch_page("jNQXAC9IVRw").unwrap();
        println!("watch     {:?}, description {}", watch.video.as_ref().map(|video| (&video.title, video.duration)), watch.description.is_some());
        let list = youtube.playlist("PLwaRFOcaS4Dbj3M3VHJv-0vAxn8nFqIFr", None, false).unwrap();
        // This list states more videos than it shows (some are private); the JavaScript
        // client reads the same number. Batches past the first are tested from a fixture.
        println!("playlist  {:?}: {} of {:?} videos, whole: {}", list.title, list.videos.len(), list.total_videos, list.is_complete);
        assert!(!feed.feed.videos.is_empty() && !page.feed.videos.is_empty() && watch.video.is_some() && list.videos.len() >= 50);
        // A channel's older videos: its Videos tab, and the page after it.
        let first = youtube.videos_page(&channel.channel_id, None).unwrap();
        let after = first.next.as_deref().zip(first.client_version.as_deref());
        println!("videos    {} on the first page, more to ask for: {}", first.videos.len(), after.is_some());
        let second = youtube.videos_page(&channel.channel_id, after).unwrap();
        println!("videos    {} on the page after, more: {}", second.videos.len(), second.next.is_some());
        assert!(first.videos.len() >= 20 && second.videos.len() >= 20 && second.videos.iter().all(|video| !first.videos.iter().any(|other| other.video_id == video.video_id)));
        let mix = youtube.mix("RDEMhmb8DugJKooMDZh4c1I59g", None);
        println!("mix       {:?}", mix.as_ref().map(|mix| (mix.title.clone(), mix.videos.len())));
        println!("missing   {:?}", youtube.playlist("PLxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", None, false).map(|list| list.videos.len()));
        assert_eq!(youtube.playlist("PLxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", None, false).map(|list| list.videos.len()), Err(Failure::NotThere));
        assert_eq!(youtube.watch_page("aaaaaaaaaaa").map(|page| page.video), Ok(None));
    }
}
