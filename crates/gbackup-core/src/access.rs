// "Ask, and it shall be given you; seek, and ye shall find; knock, and it shall be opened unto you:" Matthew 7:7 (KJV)
//! Permission to read the folders, asked for before the backup starts.
//!
//! macOS keeps some folders (Desktop, Documents, Downloads, iCloud Drive,
//! Pictures, other drives) behind a question the person must answer, and
//! asks it the first time a program reads there. Left alone, that question
//! pops up in the middle of a backup and the backup waits on it, perhaps for
//! hours while nobody is looking. So every such folder is touched once at the
//! start: the questions all come at once, while the person is still there.

use std::path::{Path, PathBuf};

/// Folders under a home folder that macOS asks about one by one.
const ASKED_ABOUT: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Pictures",
    "Movies",
    "Music",
    "Library/Mobile Documents",
    "Library/CloudStorage",
];

/// The places inside `sources` that macOS may ask about.
fn guarded(sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for source in sources {
        for name in ASKED_ABOUT {
            // A source that is the folder itself, lies inside it, or holds it.
            let inside = source.join(name);
            if inside.is_dir() {
                all.push(inside);
            }
        }
        if source.components().any(|c| ASKED_ABOUT.iter().any(|n| c.as_os_str() == *n)) || source.starts_with("/Volumes") {
            all.push(source.clone());
        }
    }
    all.sort();
    all.dedup();
    all
}

/// Reads one entry of each chosen folder, and on macOS of each guarded one
/// inside it, which is what makes macOS ask. Returns the places that may not
/// be read. On Windows and Linux there is no question to bring up: a folder
/// is refused when it belongs to somebody else, and that is worth saying
/// before a backup is set up rather than after. Can wait on the person's
/// answer, so never call it from a window's own thread.
pub fn ask_early(sources: &[PathBuf]) -> Vec<PathBuf> {
    let mut places = if cfg!(target_os = "macos") { guarded(sources) } else { Vec::new() };
    places.extend(sources.iter().cloned());
    places.sort();
    places.dedup();
    places.into_iter().filter(|place| refused(place)).collect()
}

fn refused(folder: &Path) -> bool {
    if folder.is_file() {
        return matches!(std::fs::File::open(folder), Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied);
    }
    match std::fs::read_dir(folder) {
        Ok(mut entries) => matches!(entries.next(), Some(Err(e)) if e.kind() == std::io::ErrorKind::PermissionDenied),
        Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

/// Whether GBackup may read everything (macOS "Full Disk Access"). With it
/// there are no questions at all, and Mail, Messages, Safari and the like
/// are backed up too. `None` where the idea does not exist.
pub fn full_access() -> Option<bool> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    // For tests and screenshots: pretend it is "on" or "off".
    match std::env::var("GBACKUP_FULL_ACCESS").as_deref() {
        Ok("on") => return Some(true),
        Ok("off") => return Some(false),
        _ => {}
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    // Readable only with Full Disk Access. Trying asks nothing, and puts
    // GBackup in the list in System Settings, ready to be switched on.
    // More than one, because they move: macOS 27 no longer has the first.
    let probes = [
        home.join("Library/Application Support/com.apple.TCC/TCC.db"),
        PathBuf::from("/Library/Application Support/com.apple.TCC/TCC.db"),
        home.join("Library/Safari"),
    ];
    for probe in probes {
        match std::fs::File::open(probe) {
            Ok(_) => return Some(true),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Some(false),
            Err(_) => {}
        }
    }
    None
}

/// Places in a home folder that macOS opens only to a program with Full Disk
/// Access: it never asks about these, it just refuses.
const NEVER_ASKED: &[&str] = &["Library", "Pictures/Photos Library.photoslibrary"];

/// Whether a backup of `sources` would miss things without Full Disk Access.
fn needs_full_access(sources: &[PathBuf], home: &Path) -> bool {
    sources.iter().any(|source| NEVER_ASKED.iter().map(|name| home.join(name)).any(|place| place.starts_with(source) || source.starts_with(&place)))
}

/// Whether Full Disk Access is off and a backup of `sources` needs it.
/// Always false on Windows and Linux, which have no such switch.
pub fn full_access_missing(sources: &[PathBuf]) -> bool {
    full_access() == Some(false) && std::env::var_os("HOME").is_some_and(|home| needs_full_access(sources, Path::new(&home)))
}

#[cfg(test)]
mod access_tests {
    use super::*;

    #[test]
    fn finds_the_guarded_folders_inside_a_source() {
        let home = std::env::temp_dir().join(format!("gbackup-access-{}", std::process::id()));
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        std::fs::create_dir_all(home.join("Documents/Work")).unwrap();
        std::fs::create_dir_all(home.join("Other")).unwrap();
        let found = guarded(&[home.clone()]);
        assert_eq!(found, vec![home.join("Desktop"), home.join("Documents")]);
        // A source inside a guarded folder is itself asked about.
        assert_eq!(guarded(&[home.join("Documents/Work")]), vec![home.join("Documents/Work")]);
        assert!(guarded(&[home.join("Other")]).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn knows_which_backups_need_full_access() {
        let home = Path::new("/Users/someone");
        let needs = |p: &str| needs_full_access(&[PathBuf::from(p)], home);
        assert!(needs("/Users/someone"));
        assert!(needs("/Users"));
        assert!(needs("/Users/someone/Library/Mail"));
        assert!(needs("/Users/someone/Pictures"));
        assert!(!needs("/Users/someone/Documents"));
        assert!(!needs("/Users/someone/Projects"));
        assert!(!needs("/Volumes/Work"));
    }

    #[cfg(unix)]
    #[test]
    fn names_a_chosen_folder_that_may_not_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("gbackup-refused-{}", std::process::id()));
        let (open, shut) = (base.join("open"), base.join("shut"));
        std::fs::create_dir_all(&open).unwrap();
        std::fs::create_dir_all(&shut).unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root may read anything, so there is nothing to see when run as root.
        let root = std::fs::read_dir(&shut).is_ok();
        let found = ask_early(&[open, shut.clone()]);
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(found, if root { vec![] } else { vec![shut] });
    }
}
