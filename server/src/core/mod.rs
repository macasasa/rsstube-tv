//! Rules and parsers, decidable without the network or the disk.

pub mod activity;
pub mod feed;
pub mod folder_icons;
pub mod ids;
pub mod links;
pub mod lyrics;
pub mod media;
pub mod pages;
pub mod qr;
pub mod rules;
pub mod shared;
pub mod starter;
pub mod text;

/// A video as a feed or a page describes it, before it meets the library.
#[derive(Debug, Clone, PartialEq)]
pub struct FetchedVideo {
    pub video_id: String,
    pub channel_id: String,
    pub title: String,
    /// Milliseconds since 1970, like every time in the library.
    pub published_at: i64,
    pub updated_at: Option<i64>,
    pub details: String,
    pub view_count: Option<u64>,
    pub is_short: bool,
    /// True for a video read off a page: its date comes from "3 days ago" and it
    /// has no description, so it must never overwrite what a feed said.
    pub is_approximate: bool,
    pub duration: Option<f64>,
    /// `None` means the source can't tell, which is not "no".
    pub is_members_only: Option<bool>,
}
