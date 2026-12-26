use crate::*;

pub(crate) const DONATE_URL: &str = "https://gbackupapp.com/donate/";
pub(crate) const SUPPORT_URL: &str = "https://gworkshop.app/support/";

/// Open a file or folder in the system's own viewer.
/// Open the plain-text log in whatever the system reads text with.
pub(crate) fn open_log() {
    if let Some(path) = gbackup_core::logfile::path() {
        if !path.exists() {
            gbackup_core::logfile::write("log opened");
        }
        open_in_system(&path);
    }
}

pub(crate) fn open_in_system(path: &std::path::Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    if cfg!(test) {
        return;
    }
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// What the system's own window asks for.
pub(crate) enum Pick {
    Folder,
    Folders,
    Files,
}

/// Ask with the system's own window. Nothing when the person cancels.
pub(crate) fn pick(title: &str, what: Pick) -> Vec<PathBuf> {
    #[cfg(test)]
    {
        let _ = (title, what);
        return crate::everyday::picked();
    }
    #[cfg(not(test))]
    {
        let mut window = rfd::FileDialog::new();
        if !title.is_empty() {
            window = window.set_title(tr(title));
        }
        match what {
            Pick::Folder => window.pick_folder().map(|f| vec![f]),
            Pick::Folders => window.pick_folders(),
            Pick::Files => window.pick_files(),
        }
        .unwrap_or_default()
    }
}

pub(crate) fn pick_folder(title: &str) -> Option<PathBuf> {
    pick(title, Pick::Folder).into_iter().next()
}

/// What to paste into a bug report: version, system and the recent log, with
/// the home folder's name taken out.
/// Where a restore really goes. Restoring into a folder that already has
/// files in it would replace those with the older, backed-up versions, so
/// the files go into a new folder inside it instead, named for today.
/// Nothing the person has now is ever written over.
pub(crate) fn safe_restore_target(picked: PathBuf) -> PathBuf {
    let empty = std::fs::read_dir(&picked).is_ok_and(|mut d| !d.any(|e| e.is_ok_and(|e| e.file_name() != ".DS_Store")));
    if empty || !picked.exists() {
        return picked;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M").to_string();
    let mut target = picked.join(format!("Restored {stamp}"));
    let mut n = 2;
    while target.exists() {
        target = picked.join(format!("Restored {stamp} ({n})"));
        n += 1;
    }
    target
}

pub(crate) fn diagnostics() -> String {
    let mut text = format!("{}\n\nRecent activity:\n", gbackup_core::logfile::system_line());
    for line in gbackup_core::logfile::tail(80) {
        // The same scrubbing as an automatic report: no file names, folders or paths.
        text.push_str(&gbackup_core::report::scrub(&line));
        text.push('\n');
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = home.to_string_lossy().into_owned();
        if home.len() > 3 {
            text = text.replace(&home, "~");
        }
    }
    text
}

/// Whether GBackup may read everything, looked up at most every few seconds
/// (it is asked for on every frame the backup's page is drawn).
pub(crate) fn full_access() -> Option<bool> {
    if cfg!(test) {
        return None;
    }
    static SEEN: Mutex<Option<(Instant, Option<bool>)>> = Mutex::new(None);
    let mut seen = SEEN.lock().ok()?;
    if let Some((when, answer)) = *seen {
        if when.elapsed().as_secs() < 5 {
            return answer;
        }
    }
    let answer = gbackup_core::access::full_access();
    *seen = Some((Instant::now(), answer));
    answer
}

/// System Settings, at Full Disk Access. Since macOS 27 this goes only as far
/// as that row on the Privacy page (tried with every address it knows; Apple
/// opens Camera and others all the way, not this one), so the helper beside
/// it starts with "click Full Disk Access".
pub(crate) fn open_full_access_settings() {
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles").spawn();
}
