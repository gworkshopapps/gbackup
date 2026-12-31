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
    static CLEANED: std::sync::Once = std::sync::Once::new();
    CLEANED.call_once(|| clean_once(&path));
    rotate(&path);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        for part in line.lines() {
            let _ = writeln!(file, "{stamp}  {}", without_sign_in(part));
        }
    }
}

/// Addresses with a sign-in in them, as they are in the settings, and how they are shown.
static KNOWN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Remember a backup's address. With a space in the password nobody could tell in a line where it ends.
pub(crate) fn hide(address: &str) {
    let Some((start, sign)) = address.find("://").map(|at| at + 3).zip(address.rfind('@')).filter(|(start, sign)| start < sign) else { return };
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if !known.iter().any(|(a, _)| a == address) {
        // The engine names it without what comes before the web address itself.
        let hidden = format!("{}…{}", &address[..start], &address[sign..]);
        let web = address[..start - 3].rfind(':').map_or(0, |at| at + 1);
        known.push((address.to_string(), hidden.clone()));
        known.push((address[web..].to_string(), hidden[web..].to_string()));
    }
}

/// A line with any `user:password@` taken out of web addresses in it
/// (`rest:https://sam:secret@host/` becomes `rest:https://…@host/`), so sign-in
/// details for a storage service never reach the log. A password may hold
/// quotation marks, and by mistake a slash: then rather a part of the address
/// is hidden too.
pub fn without_sign_in(line: &str) -> String {
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let line = &known.iter().fold(line.to_string(), |line, (address, hidden)| line.replace(address, hidden));
    drop(known);
    let mut out = String::with_capacity(line.len());
    let mut rest = line.as_str();
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let word = &after[..after.find(char::is_whitespace).unwrap_or(after.len())];
        let host = &word[..word.find('/').unwrap_or(word.len())];
        match host.rfind('@').or_else(|| word.rfind('@').filter(|sign| word[..*sign].contains(':'))) {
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

/// Versions before 0.7.30 left some of them in: the logs kept are gone over once.
fn clean_once(path: &std::path::Path) {
    let done = path.with_file_name("signed-in-removed");
    if done.exists() {
        return;
    }
    let mut all_well = true;
    for file in std::fs::read_dir(path.parent().unwrap_or(path)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()) {
        let Ok(bytes) = std::fs::read(&file) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let clean: String = text.split_inclusive('\n').map(without_sign_in).collect();
        if clean != text {
            let new = file.with_extension("new");
            all_well &= std::fs::write(&new, clean).and_then(|()| std::fs::rename(&new, &file)).is_ok();
        }
    }
    if all_well {
        let _ = std::fs::write(done, b"");
    }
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_sign_in_never_stays_whatever_the_password_holds() {
        for password in ["secret", "it'sSECRET", "a\"SECRET", "p@SECRET", "a`SECRET", "a/SECRET", "a:SECRET", "SECRET'"] {
            for line in ["backup to rest:http://sam:PW@host:1/far started", "found for `rest:http://sam:PW@host/r`. Please", "(http://sam:PW@host): refused", "\"smb://sam:PW@nas/x\" and http://sam:PW@b/"] {
                let line = super::without_sign_in(&line.replace("PW", password));
                assert!(!line.to_lowercase().contains("secret") && line.contains("…@"), "{line}");
            }
        }
        super::hide("rest:http://sam:my long SECRET@host/r");
        for line in ["to rest:http://sam:my long SECRET@host/r started", "url `http://sam:my long SECRET@host/r/keys`"] {
            assert!(!super::without_sign_in(line).contains("SECRET"), "{line}");
        }
        for plain in ["see \"https://host/a@b\" now", "rest:http://host:8000/far", "smb://sam@nas/x is mail@x"] {
            assert_eq!(super::without_sign_in(plain), plain.replace("smb://sam@", "smb://…@"));
        }
    }

    #[test]
    fn old_logs_are_cleaned_once() {
        let dir = std::env::temp_dir().join(format!("gbackup-old-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (log, older) = (dir.join("gbackup.log"), dir.join("gbackup.log.1"));
        std::fs::write(&log, "one\nto rest:http://sam:it'sSECRET@h/ started\ntwo\n").unwrap();
        std::fs::write(&older, b"\xff http://sam:'SECRET@h/x\r\nlast").unwrap();
        super::clean_once(&log);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "one\nto rest:http://…@h/ started\ntwo\n");
        assert!(!String::from_utf8_lossy(&std::fs::read(&older).unwrap()).contains("SECRET"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3, "nothing half made is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
