//! What a library holds. The shape and the names are the JavaScript app's library
//! file, so a library exported there (Settings, Export Library) is read here as it
//! is, and one exported here is read there.
//!
//! One library belongs to one user of the server and holds that user's profiles.
//! What belongs to a machine rather than to a person (the open profile, where each
//! list was left, the picture quality) is a `Device`, one per linked device.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const VERSION: u32 = 1;
pub const MAIN_PROFILE: &str = "default";

pub type Settings = Map<String, Value>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "isKid")]
    pub is_kid: bool,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default, rename = "createdAt")]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Channel {
    #[serde(rename = "profileID")]
    pub profile_id: String,
    #[serde(rename = "channelID")]
    pub channel_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "avatarURL")]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default, rename = "addedAt")]
    pub added_at: Option<i64>,
    #[serde(default, rename = "lastRefreshedAt")]
    pub last_refreshed_at: Option<i64>,
    /// When the channel was last found to have no members-only list.
    #[serde(default, rename = "noMembersAt", skip_serializing_if = "Option::is_none")]
    pub no_members_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Video {
    #[serde(rename = "profileID")]
    pub profile_id: String,
    #[serde(rename = "videoID")]
    pub video_id: String,
    /// The followed channel it belongs to. `None` for a video that came with a
    /// playlist: its uploader is then in `author_name`.
    #[serde(default, rename = "channelID")]
    pub channel_id: Option<String>,
    #[serde(default, rename = "authorName", skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    #[serde(default, rename = "authorChannelID", skip_serializing_if = "Option::is_none")]
    pub author_channel_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub details: String,
    #[serde(default, rename = "publishedAt")]
    pub published_at: Option<i64>,
    #[serde(default, rename = "firstSeenAt")]
    pub first_seen_at: Option<i64>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default, rename = "viewCount")]
    pub view_count: Option<u64>,
    #[serde(default, rename = "isShort")]
    pub is_short: bool,
    #[serde(default, rename = "isApproximate")]
    pub is_approximate: bool,
    #[serde(default, rename = "isMembersOnly")]
    pub is_members_only: Option<bool>,
    #[serde(default, rename = "isWatched")]
    pub is_watched: bool,
    #[serde(default)]
    pub position: f64,
    #[serde(default, rename = "lastPlayedAt")]
    pub last_played_at: Option<i64>,
    #[serde(default, rename = "watchLaterAt")]
    pub watch_later_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Playlist {
    pub id: String,
    #[serde(rename = "profileID")]
    pub profile_id: String,
    #[serde(default)]
    pub name: String,
    /// The YouTube playlist it follows, when it follows one.
    #[serde(default, rename = "sourceListID")]
    pub source_list_id: Option<String>,
    /// kind, shuffles, repeatMode, and for a followed one seenVideoIDs and fullReadTotal.
    #[serde(default)]
    pub settings: Settings,
    #[serde(default, rename = "createdAt")]
    pub created_at: i64,
    #[serde(default, rename = "lastReadAt")]
    pub last_read_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Item {
    #[serde(rename = "playlistID")]
    pub playlist_id: String,
    #[serde(rename = "videoID")]
    pub video_id: String,
    #[serde(default, rename = "sortKey")]
    pub sort_key: f64,
    #[serde(default, rename = "addedAt")]
    pub added_at: i64,
}

/// What belongs to a machine rather than to a person.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Device {
    #[serde(default = "main_profile", rename = "currentProfileID")]
    pub current_profile_id: String,
    /// Where the list was left, per profile.
    #[serde(default)]
    pub filters: Map<String, Value>,
    #[serde(default)]
    pub quality: Value,
    #[serde(default, rename = "transcriptLanguage")]
    pub transcript_language: Value,
    #[serde(default)]
    pub onboarded: bool,
    #[serde(default, rename = "lastRefreshAt", skip_serializing_if = "Option::is_none")]
    pub last_refresh_at: Option<i64>,
}

fn main_profile() -> String { MAIN_PROFILE.to_string() }

impl Default for Device {
    fn default() -> Self {
        Device { current_profile_id: main_profile(), filters: Map::new(), quality: Value::Null, transcript_language: Value::Null, onboarded: false, last_refresh_at: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Data {
    pub version: u32,
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub channels: Vec<Channel>,
    #[serde(default)]
    pub videos: Vec<Video>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub items: Vec<Item>,
}

impl Data {
    /// A new library: the main profile and nothing else.
    pub fn empty(now: i64) -> Self {
        Data {
            version: VERSION,
            profiles: vec![Profile { id: main_profile(), name: String::new(), is_kid: false, settings: Settings::new(), created_at: now }],
            channels: vec![], videos: vec![], playlists: vec![], items: vec![],
        }
    }
}
