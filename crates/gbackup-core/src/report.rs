// "A prudent man foreseeth the evil, and hideth himself; but the simple pass on, and are punished." Proverbs 27:12 (KJV)
//! Problem reports to the team, the same way the other GWorkshop apps send
//! them: a short line to the shared error log when something goes wrong, so it
//! can be fixed. One switch turns it off, and the app tells people about it
//! before the first report is ever sent.
//!
//! A report carries the error's wording, the app version and the platform.
//! It never carries file names, folder names, paths or passwords: every
//! message goes through [`scrub`] first. What was sent is written to the
//! local log, so anyone can see it.

use std::time::Duration;

use crate::config::Config;

const ENDPOINT: &str = "https://gworkshop.app/api/error";
/// Tests and people who never want a report sent set this to anything.
pub const OFF_ENV: &str = "GBACKUP_NO_REPORTS";
/// Tests point this at a local listener.
pub const URL_ENV: &str = "GBACKUP_REPORT_URL";
pub const PRIVACY_URL: &str = "https://gworkshop.app/privacy/";

/// Whether reports may be sent: the person has seen the notice, the switch is
/// on, and nothing in the environment turns them off.
pub fn enabled(config: &Config) -> bool {
    config.settings.problem_reports && config.settings.reports_notice_seen && std::env::var_os(OFF_ENV).is_none()
}

/// A message without file names or paths: any word with a slash in it, or that
/// looks like `name.ext`, becomes "file". Places in GBackup's own source
/// (`crates/gbackup-core/src/engine.rs:120:9`) and version numbers are kept.
pub fn scrub(message: &str) -> String {
    // Anything in double quotes is a name somebody chose (a backup, a folder): it stays here.
    let mut one_line = String::new();
    let mut quoted = false;
    for c in message.chars() {
        match c {
            '"' => {
                if !quoted {
                    one_line.push_str("(name)");
                }
                quoted = !quoted;
            }
            '\n' | '\r' | '\t' if !quoted => one_line.push(' '),
            c if !quoted => one_line.push(c),
            _ => {}
        }
    }
    // A path may hold spaces, commas, colons and quotes ("Sam's Papers: old/a.txt"),
    // so once one starts nothing after it is trusted: everything is dropped up
    // to the closing backtick when the engine quoted the path, otherwise all
    // the rest but the system's number for the error.
    let mut out: Vec<String> = Vec::new();
    let number = one_line.rfind("(os error ").and_then(|at| one_line[at + 10..].split_once(')')).and_then(|(n, _)| n.parse::<i32>().ok());
    let mut until: Option<char> = None;
    // One whole word in backticks is a name too: `Taxes`.
    let one_line = one_line.split(' ').map(|w| if w.matches('`').count() >= 2 { "(name)" } else { w }).collect::<Vec<_>>().join(" ");
    for word in one_line.split(' ').filter(|w| !w.is_empty()) {
        if let Some(mark) = until {
            if mark == '`' && word.contains(mark) {
                until = None;
            }
            continue;
        }
        let core = word.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '/' | '\\' | '.' | '~'));
        let ours = core.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':').ends_with(".rs")
            && !core.starts_with(['/', '\\', '~'])
            && !core.contains(":\\")
            && !core.contains("Users/")
            && !core.contains("home/");
        let version = core.trim_start_matches('v').split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())) && core.split('.').count() <= 3;
        let link = core.starts_with("https://gworkshop.app") || core.starts_with("https://gbackupapp.com");
        let named = core.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.chars().all(char::is_alphanumeric) && ext.chars().any(char::is_alphabetic));
        let address = core.split('.').count() == 4 && core.split('.').all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()));
        let plain = matches!(core.to_lowercase().as_str(), "input/output" | "read/write" | "and/or");
        let path = !plain && (core.contains('/') || core.contains('\\') || core.starts_with('~'));
        let quoted = word.matches('`').count() == 1 || word.matches('\'').count() == 1;
        if ours || link || (version && !address) || !(path || named || address || quoted) {
            out.push(word.to_string());
        } else {
            out.push("file".to_string());
            let opener = word.chars().find(|c| matches!(c, '`' | '\''));
            // 'plan.txt' is over with the word; O'Brien's may go on.
            let closed = opener.is_some_and(|q| word.starts_with(q) && word.trim_end_matches(['.', ',', ':', ';', ')']).ends_with(q));
            until = match opener {
                Some(_) if closed => None,
                Some(q) => Some(q),
                None if path && !address => Some(' '),
                None => None,
            };
            if word.ends_with(':') {
                if let Some(last) = out.last_mut() {
                    last.push(':');
                }
            }
        }
    }
    if let (Some(_), Some(n)) = (until, number) {
        out.push(format!("(os error {n})"));
    }
    let text = out.join(" ");
    // The engine's hint about backtraces says nothing about the fault.
    let text = text.split(" Backtrace:").next().unwrap_or(&text).trim_end();
    text.chars().take(380).collect()
}

/// Things that go wrong on the person's side and are not ours to fix: an
/// unplugged drive, a wrong password, a full disk. These are never reported.
pub fn worth_reporting(message: &str) -> bool {
    let m = message.to_lowercase();
    ![
        "wrong password",
        "not connected",
        "not enough room",
        "not enough free space",
        "no backup was found",
        "already exists",
        "already being worked on",
        "already holds a backup",
        "already has files",
        "is not a folder",
        "no password stored",
        "keychain",
        "choose a different drive",
        "no points in time yet",
        "no backup plan named",
        "not one made by gbackup",
        "folder not found",
        "permission denied",
        "operation not permitted",
        "no space left",
        "connection",
        "timed out",
        "network",
    ]
    .iter()
    .any(|k| m.contains(k))
}

fn where_line(place: &str) -> String {
    format!("GBackup v{} {} {} {place}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH)
}

/// Send one line now, waiting a few seconds at most. True when the server took it.
pub fn send(kind: &str, message: &str, place: &str) -> bool {
    let text = format!("GBackup: {kind}: {}", scrub(message));
    let url = std::env::var(URL_ENV).unwrap_or_else(|_| ENDPOINT.to_string());
    let body = serde_json::json!({ "source": "app", "message": text, "where": where_line(place) });
    let sent = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .and_then(|client| client.post(url).json(&body).send())
        .is_ok_and(|r| r.status().is_success());
    crate::logfile::write(&format!("problem report {}: {text}", if sent { "sent to the GBackup team" } else { "could not be sent" }));
    sent
}

/// Report a failure if the person allows reports and it is ours to fix. The
/// same message is sent once an hour at most. Returns the sending thread, for
/// a program that is about to exit and wants to wait for it.
pub fn problem(kind: &str, message: &str, place: &str) -> Option<std::thread::JoinHandle<bool>> {
    if message.trim().is_empty() || !worth_reporting(message) {
        return None;
    }
    let config = Config::load().ok()?;
    if !enabled(&config) {
        return None;
    }
    let text = scrub(message);
    // Once an hour for the same thing: a schedule that fails every time must not flood the log.
    let stamp = config.dir().join("state").join("last-report");
    let now = chrono::Utc::now().timestamp();
    let key = format!("{kind}: {text}");
    if let Ok(previous) = std::fs::read_to_string(&stamp) {
        if let Some((at, what)) = previous.split_once('\n') {
            if what == key && now - at.trim().parse::<i64>().unwrap_or(0) < 3600 {
                return None;
            }
        }
    }
    let _ = std::fs::create_dir_all(stamp.parent()?);
    let _ = std::fs::write(&stamp, format!("{now}\n{key}"));
    let (kind, place) = (kind.to_string(), place.to_string());
    Some(std::thread::spawn(move || send(&kind, &text, &place)))
}

/// While this is held, the engine's way of giving up (a panic) is expected
/// and turned into an error by the caller: no crash, nothing to report.
pub fn engine_may_give_up() -> impl Drop {
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            EXPECTED.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
    EXPECTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Held
}

static EXPECTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// True while a caller is ready to turn the engine's panic into an error.
pub fn expected() -> bool {
    EXPECTED.load(std::sync::atomic::Ordering::SeqCst) > 0
}

/// Report a crash from a panic hook: where in GBackup's own code it happened
/// and what it said. Waits for the send, because the program is going down.
pub fn crash(info: &std::panic::PanicHookInfo<'_>, place: &str) {
    // The engine leaving because the person pressed Stop is not a crash.
    if crate::control::stopping() || expected() {
        return;
    }
    let what = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default();
    let at = info.location().map(|l| format!("{}:{}:{}", l.file().rsplit("crates/").next().map(|p| format!("crates/{p}")).unwrap_or_default(), l.line(), l.column())).unwrap_or_default();
    crate::logfile::write(&format!("crash at {at}: {what}"));
    if let Ok(config) = Config::load() {
        if enabled(&config) && worth_reporting(&what) {
            let _ = send("crash", &format!("panicked at {at}: {what}"), place);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_paths_never_leave() {
        assert_eq!(scrub("could not read /Users/sam/Documents/Taxes 2025.pdf"), "could not read file");
        assert_eq!(scrub("open /Users/sam/My Secret Project/plan.txt: denied"), "open file");
        assert_eq!(scrub(r"open C:\Users\Sam\secret.docx failed"), "open file");
        assert_eq!(scrub("budget.xlsx is locked"), "file is locked");
        assert_eq!(scrub("(kind: related to input/output operations): caused by: Input/output error"), "(kind: related to input/output operations): caused by: Input/output error");
        assert_eq!(scrub("Node `Taxes` not found in tree."), "Node (name) not found in tree.");
        assert_eq!(scrub("--option needs key=value, got `sEcret123`"), "--option needs key=value, got (name)");
        assert_eq!(scrub("2025.pdf is locked"), "file is locked");
        assert_eq!(scrub("stat ~/Desktop: Input/output error (os error 5)"), "stat file: (os error 5)");
        assert_eq!(scrub("backup \"sam taxes\" failed after 8 attempts"), "backup (name) failed after 8 attempts");
        for name in ["Sam's and Mom's Divorce Papers", "Smith : Divorce Papers", "Re: Divorce Papers", "O'Brien's Divorce Papers"] {
            let s = scrub(&format!("the restore did not finish: a piece is damaged. Some files in /Volumes/Out/{name} are not complete. Try again"));
            assert!(s.starts_with("the restore did not finish: a piece is damaged. Some files in file") && !s.contains("Divorce"), "{s}");
        }
        // Brackets, commas and semicolons inside a name must not switch the dropping off.
        let s = scrub("Failed to read source path `/Users/sam/Docs (old) Jane Doe Records, final; v2/scan.pdf`. Please check");
        assert!(!s.contains("Jane") && !s.contains("Doe") && !s.contains("Records") && !s.contains("final"), "{s}");
        assert!(s.contains("Please check"), "{s}");
        let s = scrub("cannot open /Volumes/Backup Drive/Jane (work), 2024/data");
        assert!(!s.contains("Jane") && !s.contains("2024") && !s.contains("Drive"), "{s}");
        assert_eq!(scrub("connect to 192.168.1.20 refused"), "connect to file refused");
        let s = scrub("file 'Jane Doe notes' missing here");
        assert!(!s.contains("Jane") && !s.contains("Doe"), "{s}");
        let s = scrub("snapshot `/Volumes/Backups/me/repo` broken\nsecond line");
        assert!(!s.contains("Volumes") && s.contains("broken"), "{s}");
    }

    #[test]
    fn our_own_places_and_versions_stay() {
        let kept = "panicked at crates/gbackup-core/src/engine.rs:120:9: index out of range, v0.5.1";
        assert_eq!(scrub(kept), kept);
    }

    #[test]
    fn peoples_own_troubles_are_not_reported() {
        assert!(!worth_reporting("wrong password for this backup"));
        assert!(!worth_reporting("the backup destination is not connected, so there is nothing to copy from"));
        assert!(!worth_reporting("Permission denied (os error 13)"));
        assert!(worth_reporting("backup engine: tree blob missing from index"));
    }
}
