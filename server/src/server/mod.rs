//! The running server: every signed-in user's library held open, what changed told
//! to their screens, and changes written to the file a moment after they happen.

pub mod calls;
pub mod http;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::rules::SkipAcceleration;
use crate::database::{Broken, Database};
use crate::library::remote::{Clock, Event, Handle};
use crate::youtube::YouTube;

/// How many notices are kept for screens that were away for a moment.
const KEPT_NOTICES: usize = 200;

/// What changed in one user's library, numbered, so each screen can ask for what it
/// hasn't heard yet and wait when there is nothing.
pub struct Notices { log: Mutex<(u64, VecDeque<(u64, Value)>)>, arrived: Condvar }

impl Notices {
    fn new() -> Self { Notices { log: Mutex::new((0, VecDeque::new())), arrived: Condvar::new() } }

    fn tell(&self, notice: Value) {
        let mut log = self.log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        log.0 += 1;
        let number = log.0;
        log.1.push_back((number, notice));
        while log.1.len() > KEPT_NOTICES { log.1.pop_front(); }
        self.arrived.notify_all();
    }

    /// The notices after number `after`, waiting up to `patience` for the first one:
    /// {cursor, notices}. A screen that asks without a number, or with one from
    /// before what is still kept (or from before a restart), is told to look at
    /// everything again: {cursor, reset: true}.
    pub fn after(&self, after: Option<u64>, patience: Duration) -> Value {
        let mut log = self.log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let oldest_kept = log.1.front().map_or(log.0 + 1, |(number, _)| *number);
        let Some(after) = after.filter(|after| *after <= log.0 && *after + 1 >= oldest_kept) else {
            return json!({ "cursor": log.0, "reset": true, "notices": [] });
        };
        if log.0 == after {
            log = self.arrived.wait_timeout_while(log, patience, |log| log.0 == after).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
        let notices: Vec<&Value> = log.1.iter().filter(|(number, _)| *number > after).map(|(_, notice)| notice).collect();
        json!({ "cursor": log.0, "notices": notices })
    }
}

pub struct Open { pub library: Handle, pub notices: Arc<Notices> }

pub struct App {
    pub database: Arc<Database>,
    youtube: Arc<dyn YouTube>,
    clock: Clock,
    libraries: Mutex<HashMap<String, Arc<Open>>>,
    /// Each device's run of quick skip presses.
    pub(crate) skips: Mutex<HashMap<String, SkipAcceleration>>,
    stopping: AtomicBool,
}

impl App {
    pub fn new(database: Arc<Database>, youtube: Arc<dyn YouTube>, clock: Clock) -> Arc<App> {
        Arc::new(App { database, youtube, clock, libraries: Mutex::new(HashMap::new()), skips: Mutex::new(HashMap::new()), stopping: AtomicBool::new(false) })
    }

    pub fn now(&self) -> i64 { (self.clock)() }

    /// A user's library, read from the file the first time it is asked for.
    pub fn library(&self, user_id: &str) -> Result<Arc<Open>, Broken> {
        let mut libraries = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(open) = libraries.get(user_id) { return Ok(open.clone()); }
        let notices = Arc::new(Notices::new());
        let telling = notices.clone();
        let listener = Arc::new(move |event: &Event| telling.tell(match event {
            Event::Changed(what) => json!({ "name": "changed", "detail": what }),
            Event::Refresh { done, total } => json!({ "name": "refresh", "detail": { "done": done, "total": total } }),
        }));
        let open = Arc::new(Open { library: Handle::new(self.database.load_library(user_id)?, self.youtube.clone(), self.clock.clone(), listener), notices });
        libraries.insert(user_id.to_string(), open.clone());
        Ok(open)
    }

    /// Writes every library that changed since it was last written. Returns how many rows.
    pub fn save(&self) -> Result<usize, Broken> {
        let open: Vec<(String, Arc<Open>)> = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().map(|(id, open)| (id.clone(), open.clone())).collect();
        let mut rows = 0;
        for (user_id, open) in open {
            if !open.library.dirty.swap(false, Ordering::SeqCst) { continue; }
            match self.database.save_library(&user_id, &open.library.snapshot()) {
                Ok(written) => rows += written,
                // Not written: still to be written.
                Err(error) => { open.library.dirty.store(true, Ordering::SeqCst); return Err(error); }
            }
        }
        Ok(rows)
    }

    /// A user was deleted: their open library is dropped, unsaved.
    pub fn close_library(&self, user_id: &str) {
        self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(user_id);
        self.database.forget(user_id);
    }

    /// A device was signed out or revoked: its place in the library goes with it.
    pub fn forget_device(&self, user_id: &str, device_id: &str) {
        if let Some(open) = self.libraries.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(user_id) { open.library.remove_device(device_id); }
        self.skips.lock().unwrap().remove(device_id);
    }

    /// Saves twice a second until `stop` is called, then once more.
    pub fn keep_saving(self: &Arc<Self>) -> std::thread::JoinHandle<()> {
        let app = self.clone();
        std::thread::spawn(move || {
            while !app.stopping.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
                if let Err(error) = app.save() { eprintln!("Saving failed, will try again: {}", error.0); }
            }
            if let Err(error) = app.save() { eprintln!("The last save failed: {}", error.0); }
        })
    }

    pub fn stop(&self) { self.stopping.store(true, Ordering::SeqCst); }
}
