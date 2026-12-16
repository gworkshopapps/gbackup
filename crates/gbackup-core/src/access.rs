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

/// Reads one entry of each guarded folder, which is what makes macOS ask.
/// Returns the folders it would not let be read. Does nothing elsewhere.
pub fn ask_early(sources: &[PathBuf]) -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    guarded(sources).into_iter().filter(|folder| refused(folder)).collect()
}

fn refused(folder: &Path) -> bool {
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
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    // Readable only with Full Disk Access; reading it asks nothing.
    let probe = home.join("Library/Application Support/com.apple.TCC/TCC.db");
    Some(std::fs::File::open(probe).is_ok())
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
}
