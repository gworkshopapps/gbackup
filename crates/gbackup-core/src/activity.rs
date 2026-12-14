// "But the very hairs of your head are all numbered." Matthew 10:30 (KJV)
//! Which file the backup is on right now.
//!
//! The engine reports byte counts through its progress bars but names files
//! only in its debug log. This listens to that log and keeps the newest name,
//! which the progress bridge then passes on as an [`Event::File`](crate::Event).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::sync::Once;

use serde::Serialize;

/// What the backup found about a file.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Not in the backup before: its data is sent.
    New,
    /// Changed since the last backup: the changed parts are sent.
    Changed,
    /// Same as last time: checked, nothing to send.
    Unchanged,
}

static LATEST: Mutex<Option<(String, FileState)>> = Mutex::new(None);
static INSTALL: Once = Once::new();
/// Files with data to send, and files found unchanged, in this run.
static SENT: AtomicU64 = AtomicU64::new(0);
static SAME: AtomicU64 = AtomicU64::new(0);

struct Listener;

impl log::Log for Listener {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Debug && metadata.target().ends_with("tree_archiver")
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = record.args().to_string();
        let found = [("new       file: ", FileState::New), ("changed   file: ", FileState::Changed), ("unchanged file: ", FileState::Unchanged)]
            .into_iter()
            .find_map(|(prefix, state)| line.strip_prefix(prefix).map(|path| (path.to_string(), state)));
        if let Some((_, state)) = &found {
            let counter = if *state == FileState::Unchanged { &SAME } else { &SENT };
            counter.fetch_add(1, Ordering::Relaxed);
        }
        if let (Some(found), Ok(mut latest)) = (found, LATEST.lock()) {
            // A file being sent is worth showing longer than one that was only
            // checked, so an unchanged file never replaces one still waiting.
            let waiting_is_sent = latest.as_ref().is_some_and(|(_, s)| *s != FileState::Unchanged);
            if found.1 != FileState::Unchanged || !waiting_is_sent {
                *latest = Some(found);
            }
        }
    }
    fn flush(&self) {}
}

/// Start listening. Safe to call many times; does nothing if the program
/// already has a logger of its own.
pub fn listen() {
    INSTALL.call_once(|| {
        if log::set_logger(&Listener).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }
    });
}

/// The newest file since the last call, if there is one.
pub fn take() -> Option<(String, FileState)> {
    LATEST.lock().ok().and_then(|mut l| l.take())
}

/// How many files had data to send, and how many were unchanged, so far.
pub fn counts() -> (u64, u64) {
    (SENT.load(Ordering::Relaxed), SAME.load(Ordering::Relaxed))
}

/// Forget anything left over from an earlier run.
pub fn clear() {
    let _ = take();
    SENT.store(0, Ordering::Relaxed);
    SAME.store(0, Ordering::Relaxed);
}
