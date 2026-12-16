//! Shared by tests outside the library: a fixed time and a YouTube that is never there.

use crate::core::links::ChannelInput;
use crate::core::pages::NamedSong;
use crate::youtube::{ChannelInfo, ChannelVideos, Failure, FetchedPlaylist, Known, WatchPage, YouTube};
use crate::core::pages::VideosPage;

pub const NOW: i64 = 1_793_491_200_000;

pub struct NoYouTube;

impl YouTube for NoYouTube {
    fn channel_videos(&self, _: &str, _: bool, _: bool) -> Result<ChannelVideos, Failure> { Err(Failure::Offline) }
    fn members_only_ids(&self, _: &str) -> Result<Option<Vec<String>>, Failure> { Err(Failure::Offline) }
    fn resolve_channel(&self, _: &ChannelInput) -> Result<Option<ChannelInfo>, Failure> { Err(Failure::Offline) }
    fn watch_page(&self, _: &str) -> Result<WatchPage, Failure> { Err(Failure::Offline) }
    fn named_song(&self, _: &str) -> Result<Option<NamedSong>, Failure> { Err(Failure::Offline) }
    fn playlist(&self, _: &str, _: Option<&Known>, _: bool) -> Result<FetchedPlaylist, Failure> { Err(Failure::Offline) }
    fn mix(&self, _: &str, _: Option<&str>) -> Result<FetchedPlaylist, Failure> { Err(Failure::Offline) }
    fn videos_page(&self, _: &str, _: Option<(&str, &str)>) -> Result<VideosPage, Failure> { Err(Failure::Offline) }
    fn thumbnail(&self, _: &str) -> Result<Vec<u8>, Failure> { Err(Failure::Offline) }
}
