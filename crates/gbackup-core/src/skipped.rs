// "I have gone astray like a lost sheep; seek thy servant" Psalm 119:176 (KJV)
//! What a backup had to skip, kept so it can be shown: which files and
//! folders could not be read, gathered into a few names a person knows
//! ("Photos", "Mail") instead of a thousand paths.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::config::Config;
use crate::progress::{Event, EventSink};

/// The engine's words for the two passes in which reading can fail.
const PASSES: [&str; 2] = ["scan ", "archival "];

/// The path in one of the engine's warnings about something it could not read.
pub(crate) fn path_in(message: &str) -> Option<&str> {
    let rest = PASSES.iter().find_map(|pass| message.strip_prefix(pass))?;
    let end = rest.find(": Error").or_else(|| rest.find(": "))?;
    Some(&rest[..end]).filter(|p| Path::new(p).is_absolute())
}

/// Passes everything on and remembers each path that could not be read.
pub struct Collector {
    inner: Arc<dyn EventSink>,
    paths: Mutex<BTreeSet<String>>,
}

impl Collector {
    pub fn new(inner: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self { inner, paths: Mutex::new(BTreeSet::new()) })
    }

    /// Start again: an attempt that is repeated reports everything anew.
    pub fn clear(&self) {
        if let Ok(mut p) = self.paths.lock() {
            p.clear();
        }
    }

    /// Whether something was skipped here that `other` did read. What has been deleted since is not missing.
    pub fn more_than(&self, other: &Self) -> bool {
        let there = other.paths.lock().map(|p| p.clone()).unwrap_or_default();
        self.paths.lock().is_ok_and(|p| p.iter().any(|p| !there.contains(p) && Path::new(p).symlink_metadata().is_ok()))
    }

    /// How many of `unreadable` are not known to be the system's own files.
    /// Counted down from the engine's number, so one without a path counts too.
    pub fn own(&self, unreadable: u64) -> u64 {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        let system = self.paths.lock().map_or(0, |p| p.iter().filter(|p| is_system(p, &home)).count() as u64);
        unreadable.saturating_sub(system)
    }

    pub fn save(&self, config: &Config, plan: &str) {
        let Ok(paths) = self.paths.lock() else { return };
        let file = file(config, plan);
        if let (Some(dir), Ok(text)) = (file.parent(), serde_json::to_vec(&*paths)) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(file, text);
        }
    }
}

impl EventSink for Collector {
    fn emit(&self, event: Event) {
        if let Event::Warning { message } = &event {
            if let (Some(path), Ok(mut paths)) = (path_in(message), self.paths.lock()) {
                paths.insert(path.to_string());
            }
        }
        self.inner.emit(event);
    }
}

fn file(config: &Config, plan: &str) -> PathBuf {
    config.dir().join("state").join(format!("{plan}.skipped.json"))
}

/// What the last finished backup of `plan` skipped. A backup made before
/// this list was kept is looked up in the log.
pub fn load(config: &Config, plan: &str) -> Vec<String> {
    if let Some(list) = std::fs::read_to_string(file(config, plan)).ok().and_then(|t| serde_json::from_str(&t).ok()) {
        return list;
    }
    let Some(log) = crate::logfile::path() else { return Vec::new() };
    let mut text = String::new();
    for old in [log.with_extension("log.3"), log.with_extension("log.2"), log.with_extension("log.1"), log] {
        text.push_str(&String::from_utf8_lossy(&std::fs::read(old).unwrap_or_default()));
    }
    from_log(&text, plan)
}

/// The paths the last backup that finished warned about.
fn from_log(text: &str, plan: &str) -> Vec<String> {
    let tag = format!("[{plan}] ");
    let (mut now, mut last) = (BTreeSet::new(), BTreeSet::new());
    for line in text.lines().filter_map(|l| l.split_once(&tag).map(|(_, rest)| rest)) {
        if let Some(path) = line.strip_prefix("warning: ").and_then(path_in) {
            now.insert(path.to_string());
        } else if line.starts_with("backup to ") && line.contains(" started (") {
            now.clear();
        } else if line.starts_with("backup to ") && line.contains(" finished in ") {
            last = std::mem::take(&mut now);
        }
    }
    last.into_iter().collect()
}

/// Files the system keeps for itself inside a home folder and makes anew: locked
/// for every program, and of no use in a backup. Each one is named here; a
/// whole family ("everything of Apple's") would take Notes and Reminders with it.
const SYSTEM: &[&str] = if cfg!(target_os = "macos") {
    &[
        "Library/Group Containers/group.com.apple.CoreSpeech",
        "Library/Group Containers/group.com.apple.secure-control-center-preferences",
        "Library/Application Support/com.apple.TCC",
        "Library/Metadata/CoreSpotlight",
        "Library/Biome",
        "Library/Daemon Containers",
        "Library/Caches",
    ]
} else if cfg!(windows) {
    &["NTUSER.DAT", "ntuser.dat.LOG1", "ntuser.dat.LOG2", "AppData/Local/Microsoft/Windows/UsrClass.dat", "AppData/Local/Microsoft/Windows/UsrClass.dat.LOG1", "AppData/Local/Microsoft/Windows/UsrClass.dat.LOG2", "AppData/Local/Microsoft/WindowsApps"]
} else {
    &[".gvfs", ".cache/doc", ".dbus"]
};

/// Whether `path` is one of the known system files, by its place in `home` alone.
pub fn is_system(path: &str, home: &Path) -> bool {
    // Windows' long form of a path (\\?\C:\...) is the same place.
    let path = Path::new(path.trim_start_matches(r"\\?\"));
    let Ok(inside) = path.strip_prefix(home) else { return false };
    if home.as_os_str().is_empty() {
        return false;
    }
    SYSTEM.iter().any(|s| inside.starts_with(s)) || cfg!(target_os = "macos") && inside.starts_with("Library/Containers") && inside.file_name().is_some_and(|n| n == ".com.apple.containermanagerd.metadata.plist")
}

/// What something that was skipped belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Photos,
    Messages,
    Mail,
    Notes,
    Contacts,
    CallHistory,
    PhoneBackups,
    WhatsApp,
    Browsers,
    OtherApps,
    Files,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Photos => "Photos",
            Kind::Messages => "Messages",
            Kind::Mail => "Mail",
            Kind::Notes => "Notes",
            Kind::Contacts => "Contacts",
            Kind::CallHistory => "Call history",
            Kind::PhoneBackups => "iPhone backups",
            Kind::WhatsApp => "WhatsApp",
            Kind::Browsers => "Web browsers",
            Kind::OtherApps => "Other apps",
            Kind::Files => "Other files",
        }
    }

    fn of(path: &str, home: &Path) -> Kind {
        let Ok(inside) = Path::new(path).strip_prefix(home) else { return Kind::Files };
        let p = inside.to_string_lossy().to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| p.contains(w));
        if p.starts_with("pictures/photos library") || p == "library/photos" || has(&["com.apple.photos", "com.apple.photolibrary"]) {
            Kind::Photos
        } else if !p.starts_with("library/") {
            Kind::Files
        } else if has(&["whatsapp"]) {
            Kind::WhatsApp
        } else if p.starts_with("library/messages") || has(&["com.apple.mobilesms", "com.apple.messages"]) {
            Kind::Messages
        } else if p == "library/mail" || p.starts_with("library/mail/") || has(&["com.apple.mail"]) {
            Kind::Mail
        } else if has(&["com.apple.notes"]) {
            Kind::Notes
        } else if has(&["addressbook", "com.apple.contacts"]) {
            Kind::Contacts
        } else if has(&["callhistory"]) {
            Kind::CallHistory
        } else if has(&["mobilesync"]) {
            Kind::PhoneBackups
        } else if has(&["library/safari", "com.apple.safari", "google/chrome", "firefox", "bravesoftware", "microsoft edge"]) {
            Kind::Browsers
        } else {
            Kind::OtherApps
        }
    }
}

/// The skipped paths by what they belong to, best known first.
pub fn groups(paths: &[String], home: &Path) -> Vec<(Kind, Vec<String>)> {
    let mut all: std::collections::BTreeMap<Kind, Vec<String>> = Default::default();
    for path in paths {
        all.entry(Kind::of(path, home)).or_default().push(path.clone());
    }
    all.into_iter().collect()
}

/// Whether that backup ran without Full Disk Access: then even these were closed.
pub fn was_locked_out(paths: &[String], home: &Path) -> bool {
    ["Library/Safari", "Library/Mail", "Library/Messages"].iter().map(|n| home.join(n)).any(|p| paths.iter().any(|q| Path::new(q) == p))
}

#[cfg(all(test, unix))]
mod skipped_tests {
    use super::*;

    const LOG: &str = "2026-12-18 06:17:41  [Mac] backup to /v started (GBackup)
2026-12-18 06:18:00  [Mac] warning: scan /Users/a/Library/Mail: Error: Failed to read
2026-12-18 06:18:01  [Other] warning: scan /Users/a/elsewhere: Error: no
2026-12-18 06:19:00  [Mac] warning: archival /Users/a/Library/Mail: Error: Failed to read
2026-12-18 06:19:01  [Mac] warning: archival /Users/a/odd: name/x: Error: no
2026-12-18 06:20:00  [Mac] warning: 2 files or folders could not be read and are not in this backup
2026-12-18 06:20:01  [Mac] backup to /v finished in 9s: 5 files
2026-12-19 07:30:31  [Mac] backup to /v started (GBackup)
2026-12-19 07:30:32  [Mac] warning: scan /Users/a/new: Error: no";

    #[test]
    fn finds_what_the_last_finished_backup_skipped() {
        assert_eq!(from_log(LOG, "Mac"), vec!["/Users/a/Library/Mail", "/Users/a/odd: name/x"]);
        assert!(from_log(LOG, "Nothing").is_empty());
    }

    #[test]
    fn groups_by_names_people_know() {
        let home = Path::new("/Users/a");
        let paths: Vec<String> = ["/Users/a/Pictures/Photos Library.photoslibrary", "/Users/a/Library/Mail", "/Users/a/Library/Containers/com.apple.mail.x", "/Users/a/Library/Containers/com.foo", "/Users/a/old/log", "/etc/x"].map(String::from).to_vec();
        let found: Vec<(Kind, usize)> = groups(&paths, home).into_iter().map(|(k, p)| (k, p.len())).collect();
        assert_eq!(found, vec![(Kind::Photos, 1), (Kind::Mail, 2), (Kind::OtherApps, 1), (Kind::Files, 2)]);
        assert!(was_locked_out(&paths, home));
        assert!(!was_locked_out(&paths[3..], home));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod system_tests {
    use super::*;

    #[test]
    fn only_named_system_files_are_no_cause_for_alarm() {
        let home = Path::new("/Users/sam");
        for path in ["Library/Group Containers/group.com.apple.CoreSpeech/Caches/x.bnnsir", "Library/Group Containers/group.com.apple.secure-control-center-preferences/Library/Preferences/a.plist", "Library/Containers/com.foo/.com.apple.containermanagerd.metadata.plist"] {
            assert!(is_system(&format!("/Users/sam/{path}"), home), "{path}");
        }
        for path in [
            "Documents/letter.docx",
            "old/NoMachine.app/Contents/etc/keys/node.localhost.id_rsa",
            "Pictures/Photos Library.photoslibrary",
            "Library/Mail",
            "Library/Messages/chat.db",
            "Library/Group Containers/group.com.apple.notes/NoteStore.sqlite",
            "Library/Group Containers/group.com.apple.reminders",
            "Library/Containers/com.apple.mail/Data",
            "Library/Group Containers/group.com.apple.CoreSpeechX/a",
            "Documents/Library/Biome/a",
        ] {
            assert!(!is_system(&format!("/Users/sam/{path}"), home), "{path}");
        }
        assert!(!is_system("/Users/other/Library/Biome/a", home) && !is_system("/etc/x", home) && !is_system("/Library/Biome", Path::new("")));
    }

    #[test]
    fn what_cannot_be_named_counts_as_the_persons_own() {
        let home = std::env::var("HOME").unwrap();
        let c = Collector::new(Arc::new(crate::NullSink));
        for p in ["Library/Biome/a", "Library/Biome/b", "Documents/a"] {
            c.emit(Event::Warning { message: format!("archival {home}/{p}: Error: no") });
        }
        assert_eq!(c.own(3), 1);
        assert_eq!(c.own(5), 3, "two more without a path");
        assert_eq!(c.own(1), 0);
    }
}
