//! Progress events, bridged from the engine to whatever front end is listening.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rustic_core::{Progress, ProgressBars, ProgressType, RusticProgress};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// A new step began (e.g. "scanning", "uploading").
    Step { title: String },
    /// Progress within the current step. `total` is None while unknown.
    Progress { title: String, done: u64, total: Option<u64>, bytes: bool },
    /// The connection or the destination failed; we are waiting before trying again.
    Retrying { attempt: u32, max_attempts: u32, wait_secs: u64, reason: String },
    /// A non-fatal problem with one item.
    Warning { message: String },
    /// Plain-language status line.
    Info { message: String },
    /// The file the backup has just dealt with, and what it found.
    /// `sent_files` and `unchanged_files` count every file so far in this run.
    File { path: String, state: crate::activity::FileState, sent_files: u64, unchanged_files: u64 },
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: Event);
    /// Whether Pause and Stop hold this work too. Not when it only looks
    /// something up beside a job: a paused backup must not hold the file browser.
    fn is_job(&self) -> bool {
        true
    }
}

pub struct NullSink;
impl EventSink for NullSink {
    fn emit(&self, _event: Event) {}
    fn is_job(&self) -> bool {
        false
    }
}

impl<F: Fn(Event) + Send + Sync + 'static> EventSink for F {
    fn emit(&self, event: Event) {
        self(event)
    }
}

#[derive(Clone)]
pub(crate) struct Bars(pub Arc<dyn EventSink>);

impl std::fmt::Debug for Bars {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bars")
    }
}

impl ProgressBars for Bars {
    fn progress(&self, progress_type: ProgressType, prefix: &str) -> Progress {
        self.0.emit(Event::Step { title: prefix.to_string() });
        Progress::new(Bar {
            sink: self.0.clone(),
            title: Mutex::new(prefix.to_string()),
            done: AtomicU64::new(0),
            total: AtomicU64::new(u64::MAX),
            bytes: matches!(progress_type, ProgressType::Bytes),
            last_emit: AtomicU64::new(0),
        })
    }
}

struct Bar {
    sink: Arc<dyn EventSink>,
    title: Mutex<String>,
    done: AtomicU64,
    total: AtomicU64,
    bytes: bool,
    last_emit: AtomicU64,
}

impl std::fmt::Debug for Bar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Bar")
    }
}

impl Bar {
    fn send(&self, force: bool) {
        if !self.sink.is_job() {
            return;
        }
        crate::control::checkpoint();
        // Throttle to roughly 10 events a second so front ends are not flooded.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let last = self.last_emit.load(Ordering::Relaxed);
        if !force && now.saturating_sub(last) < 100 {
            return;
        }
        self.last_emit.store(now, Ordering::Relaxed);
        let total = self.total.load(Ordering::Relaxed);
        self.sink.emit(Event::Progress {
            title: self.title.lock().map(|t| t.clone()).unwrap_or_default(),
            done: self.done.load(Ordering::Relaxed),
            total: (total != u64::MAX).then_some(total),
            bytes: self.bytes,
        });
        if let Some((path, state)) = crate::activity::take() {
            let (sent_files, unchanged_files) = crate::activity::counts();
            self.sink.emit(Event::File { path, state, sent_files, unchanged_files });
        }
    }
}

impl RusticProgress for Bar {
    fn is_hidden(&self) -> bool {
        false
    }
    fn set_length(&self, len: u64) {
        self.total.store(len, Ordering::Relaxed);
        self.send(true);
    }
    fn set_title(&self, title: &str) {
        if let Ok(mut t) = self.title.lock() {
            *t = title.to_string();
        }
        self.send(true);
    }
    fn inc(&self, inc: u64) {
        self.done.fetch_add(inc, Ordering::Relaxed);
        self.send(false);
    }
    fn finish(&self) {
        self.send(true);
    }
    fn error(&self, item: Option<&str>, during: &str, message: &str) {
        let message = match item {
            Some(item) => format!("{during} {item}: {message}"),
            None => format!("{during}: {message}"),
        };
        self.sink.emit(Event::Warning { message });
    }
}
