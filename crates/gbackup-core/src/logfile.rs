//! A plain-text log of what GBackup did and what went wrong, kept on this
//! computer so a failure can be looked into afterwards. Passwords and storage
//! credentials are never written to it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::progress::{Event, EventSink};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const KEEP_OLD: u32 = 3;

static LOCK: Mutex<()> = Mutex::new(());

/// Where the log lives.
pub fn path() -> Option<PathBuf> {
    crate::config::home_dir().ok().map(|d| d.join("logs").join("gbackup.log"))
}

fn rotate(path: &std::path::Path) {
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) < MAX_BYTES {
        return;
    }
    for n in (1..KEEP_OLD).rev() {
        let _ = std::fs::rename(path.with_extension(format!("log.{n}")), path.with_extension(format!("log.{}", n + 1)));
    }
    let _ = std::fs::rename(path, path.with_extension("log.1"));
}

/// Add one line. Failing to log is never allowed to break a backup.
pub fn write(line: &str) {
    let Some(path) = path() else { return };
    let Ok(_guard) = LOCK.lock() else { return };
    if let Some(parent) = path.parent() {
        if let Some(home) = parent.parent() {
            let _ = crate::config::private_dir(home);
        }
        let _ = std::fs::create_dir_all(parent);
    }
    rotate(&path);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        for part in line.lines() {
            let _ = writeln!(file, "{stamp}  {}", without_sign_in(part));
        }
    }
}

/// A line with any `user:password@` taken out of web addresses in it
/// (`rest:https://sam:secret@host/` becomes `rest:https://…@host/`), so sign-in
/// details for a storage service never reach the log.
pub fn without_sign_in(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after.find(|c: char| c.is_whitespace() || c == '/' || c == '"' || c == '\'').unwrap_or(after.len());
        match after[..end].rfind('@') {
            Some(sign) => {
                out.push('…');
                rest = &after[sign..];
            }
            None => rest = after,
        }
    }
    out.push_str(rest);
    out
}

/// The last `lines` lines of the log, oldest first.
pub fn tail(lines: usize) -> Vec<String> {
    let Some(path) = path() else { return Vec::new() };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].iter().map(|s| s.to_string()).collect()
}

/// A short description of this program and computer, for the top of a report.
pub fn system_line() -> String {
    format!("GBackup {} on {} {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH)
}

const UNREADABLE_LOGGED: u32 = 20;

struct Tee {
    inner: Arc<dyn EventSink>,
    plan: String,
    unreadable: std::sync::atomic::AtomicU32,
}

impl EventSink for Tee {
    fn emit(&self, event: Event) {
        match &event {
            Event::Step { title } => write(&format!("[{}] step: {title}", self.plan)),
            Event::Retrying { attempt, max_attempts, wait_secs, reason } => write(&format!(
                "[{}] connection problem, retry {attempt}/{max_attempts} in {wait_secs}s: {reason}",
                self.plan
            )),
            // Something unreadable is logged by name a few times only: the
            // full list is kept beside the backup (see `skipped`).
            Event::Warning { message } if crate::skipped::path_in(message).is_some() => {
                let n = self.unreadable.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if n < UNREADABLE_LOGGED {
                    write(&format!("[{}] warning: {message}", self.plan));
                } else if n == UNREADABLE_LOGGED {
                    write(&format!("[{}] more could not be read; the backup's Skipped list has them all", self.plan));
                }
            }
            Event::Warning { message } => write(&format!("[{}] warning: {message}", self.plan)),
            Event::Info { message } => write(&format!("[{}] {message}", self.plan)),
            Event::Progress { .. } | Event::File { .. } => {}
        }
        self.inner.emit(event);
    }
}

/// Wrap a sink so that everything except per-byte progress is also logged.
pub fn tee(inner: Arc<dyn EventSink>, plan: &str) -> Arc<dyn EventSink> {
    Arc::new(Tee { inner, plan: plan.to_string(), unreadable: Default::default() })
}

/// Log the start and the outcome of one operation around `work`.
pub fn record<T, E: std::fmt::Display>(plan: &str, what: &str, done: impl Fn(&T) -> String, work: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    write(&format!("[{plan}] {what} started ({})", system_line()));
    let started = std::time::Instant::now();
    let result = work();
    let took = started.elapsed().as_secs();
    match &result {
        Ok(value) => write(&format!("[{plan}] {what} finished in {took}s: {}", done(value))),
        // Stopped by the person is not a failure.
        Err(_) if crate::control::stopping() => write(&format!("[{plan}] {what} stopped by the person after {took}s")),
        Err(e) => write(&format!("[{plan}] {what} FAILED after {took}s: {e}")),
    }
    result
}
