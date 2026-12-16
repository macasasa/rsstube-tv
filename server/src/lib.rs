//! RSSTube's server: the library (channels, videos, playlists, profiles), the code
//! that reads YouTube's feeds and pages, and the web service the apps talk to.
//!
//! `core` is pure logic: no network, no clock of its own, no files. Everything in it
//! has tests, and those tests are the JavaScript app's, carried over one for one, so
//! the two can't drift apart unnoticed.

pub mod accounts;
#[cfg(test)]
mod accounts_tests;
pub mod core;
pub mod database;
pub mod downloads;
#[cfg(test)]
mod downloads_tests;
pub mod fetch;
pub mod library;
pub mod media;
#[cfg(test)]
mod media_tests;
pub mod server;
pub mod updates;
pub mod youtube;
