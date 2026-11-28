//! A person's library: what it holds (`model`), everything it can do on its own
//! (`session`), and what it does by asking YouTube (`remote`).

pub mod model;
pub mod remote;
pub mod session;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub mod tests_support;

pub use model::{Data, Device, MAIN_PROFILE};
pub use remote::{Event, Handle, UserLibrary};
pub use session::{Filter, Incoming, Members, Scope, Session};
