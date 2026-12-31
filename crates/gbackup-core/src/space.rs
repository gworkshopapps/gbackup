//! Honest numbers about disk space, shown before anything is switched on.

use std::path::{Path, PathBuf};

use serde::Serialize;
use walkdir::WalkDir;

use crate::config::{Config, Plan};
use crate::error::{Error, Result};

#[derive(Debug, Clone, Default, Serialize)]
pub struct SourceEstimate {
    pub files: u64,
    pub bytes: u64,
    /// Items we could not read (permissions etc).
    pub unreadable: u64,
}

/// Total size of the folders a plan would back up.
pub fn estimate_sources(sources: &[PathBuf]) -> SourceEstimate {
    add_up(sources, |_| true, |m| m.len())
}

fn add_up(sources: &[PathBuf], wanted: impl Fn(&walkdir::DirEntry) -> bool, size: impl Fn(&std::fs::Metadata) -> u64) -> SourceEstimate {
    let mut est = SourceEstimate::default();
    for source in sources {
        for entry in WalkDir::new(source).follow_links(false).into_iter().filter_entry(&wanted) {
            match entry {
                Ok(e) => {
                    if e.file_type().is_file() {
                        match e.metadata() {
                            Ok(m) => {
                                est.files += 1;
                                est.bytes += size(&m);
                            }
                            Err(_) => est.unreadable += 1,
                        }
                    }
                }
                Err(_) => est.unreadable += 1,
            }
        }
    }
    est
}

/// What a file really holds: the holes of a virtual machine's disk take no room.
/// One that is only in iCloud has no room here either, but the backup fetches it.
fn held(m: &std::fs::Metadata) -> u64 {
    #[cfg(target_os = "macos")]
    if std::os::macos::fs::MetadataExt::st_flags(m) & 0x4000_0000 != 0 {
        return m.len(); // SF_DATALESS
    }
    #[cfg(unix)]
    return m.len().min(std::os::unix::fs::MetadataExt::blocks(m) * 512);
    #[cfg(not(unix))]
    m.len()
}

/// Bytes on disk under a folder (used for the size of a local repository).
pub fn dir_size(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// Free space on the volume holding `path` (walks up to the nearest existing folder).
pub fn free_space(path: &Path) -> Result<u64> {
    let mut p = path;
    loop {
        if p.exists() {
            return Ok(fs4::available_space(p)?);
        }
        match p.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => p = parent,
            _ => return Ok(fs4::available_space(Path::new("."))?),
        }
    }
}

/// How a backup sits on its destination: what it takes there, what is
/// still free, and whether what is still to come will fit. Every number is
/// `None` when it cannot be known (cloud storage does not say how much is
/// free; a size is only known once a backup has looked at the folders).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DestinationSpace {
    /// What the backup takes on the destination now.
    pub used_bytes: Option<u64>,
    /// Free space on the destination now.
    pub free_bytes: Option<u64>,
    /// Size of the folders being protected. A backup is never bigger than
    /// this on its first run, and usually smaller (it is compressed).
    pub protected_bytes: Option<u64>,
    /// What the next run is expected to add, at most.
    pub expected_more_bytes: Option<u64>,
    /// Free space expected once that has been added.
    pub free_after_bytes: Option<u64>,
    /// Whether what is still to come fits in the free space.
    pub fits: Option<bool>,
}

/// The arithmetic behind `DestinationSpace`, apart from the looking.
///
/// `protected` is the size of the folders (from the last backup, or from the
/// one running now). Before the first backup has finished, everything not
/// yet on the destination is still to come; after it, a run adds about what
/// the last one did (`usual_growth`).
pub fn destination_space(used: Option<u64>, free: Option<u64>, protected: Option<u64>, first_backup: bool, usual_growth: Option<u64>) -> DestinationSpace {
    let expected_more = if first_backup { protected.map(|p| p.saturating_sub(used.unwrap_or(0))) } else { usual_growth };
    let free_after = match (free, expected_more) {
        (Some(f), Some(m)) => Some(f.saturating_sub(m)),
        _ => None,
    };
    let fits = match (free, expected_more) {
        (Some(f), Some(m)) => Some(f >= m),
        _ => None,
    };
    DestinationSpace { used_bytes: used, free_bytes: free, protected_bytes: protected, expected_more_bytes: expected_more, free_after_bytes: free_after, fits }
}

/// What a backup folder takes and what is free beside it. Slow on a network
/// share (every file of the backup is asked its size): not for a window's
/// own thread.
pub fn measure_folder(folder: &Path) -> (Option<u64>, Option<u64>) {
    (folder.is_dir().then(|| dir_size(folder)), free_space(folder).ok())
}

/// A place a backup could go: an attached drive or connected network share.
#[derive(Debug, Clone, Serialize)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub free_bytes: u64,
}

/// Drives and shares connected right now, other than the system disk.
pub fn connected_places() -> Vec<Place> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Ok(dir) = std::fs::read_dir("/Volumes") {
            for entry in dir.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                // The startup disk appears in /Volumes as a link back to "/".
                let is_system = std::fs::canonicalize(&path).map(|p| p == Path::new("/")).unwrap_or(true);
                if is_system || name.starts_with('.') || name == "Recovery" || !path.is_dir() {
                    continue;
                }
                if let Ok(free) = fs4::available_space(&path) {
                    out.push(Place { name, path, free_bytes: free });
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        for letter in b'D'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            let path = PathBuf::from(&root);
            if path.is_dir() {
                if let Ok(free) = fs4::available_space(&path) {
                    out.push(Place { name: format!("Drive {}:", letter as char), path, free_bytes: free });
                }
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for base in ["/media", "/run/media", "/mnt"] {
            let Ok(dir) = std::fs::read_dir(base) else { continue };
            for entry in dir.flatten() {
                let mut candidates = vec![entry.path()];
                // /media/<user>/<drive> and /run/media/<user>/<drive>
                if let Ok(inner) = std::fs::read_dir(entry.path()) {
                    candidates.extend(inner.flatten().map(|e| e.path()));
                }
                for path in candidates {
                    if path.is_dir() && std::fs::read_dir(&path).map(|mut d| d.next().is_some()).unwrap_or(false) {
                        if let Ok(free) = fs4::available_space(&path) {
                            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            out.push(Place { name, path, free_bytes: free });
                        }
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// The folders most people want protected, if they exist on this computer.
pub fn suggested_folders() -> Vec<(String, PathBuf)> {
    let Some(dirs) = directories::UserDirs::new() else { return Vec::new() };
    [
        ("Documents", dirs.document_dir()),
        ("Desktop", dirs.desktop_dir()),
        ("Pictures", dirs.picture_dir()),
    ]
    .into_iter()
    .filter_map(|(name, path)| path.filter(|p| p.is_dir()).map(|p| (name.to_string(), p.to_path_buf())))
    .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct FastRestorePreview {
    pub path: PathBuf,
    /// Size of the data being protected. The local copy is compressed and
    /// deduplicated, so it normally lands at or below this number, and grows
    /// slowly as file history accumulates.
    pub estimated_bytes: u64,
    /// Space the local copy uses right now (0 if not created yet).
    pub current_bytes: u64,
    /// Room the next backup may still take there.
    pub needed_bytes: u64,
    pub free_bytes: u64,
    /// Free space left after the copy is made, if it fits.
    pub free_after_bytes: Option<u64>,
    pub fits: bool,
}

pub fn fast_restore_preview(config: &Config, plan: &Plan, path: &Path) -> Result<FastRestorePreview> {
    let rules = crate::engine::left_out(plan, config.dir()).as_override().map_err(|e| Error::Invalid(e.to_string()))?;
    // The folders chosen are backed up whatever their own name is.
    let wanted = |e: &walkdir::DirEntry| {
        let folder = e.file_type().is_dir();
        e.depth() == 0 || !rules.matched(e.path(), folder).is_ignore() && !(folder && plan.skip_build_files && e.path().join(crate::config::CACHE_MARKER).exists())
    };
    let estimated_bytes = add_up(&plan.sources, wanted, held).bytes;
    let current_bytes = if path.exists() { dir_size(path) } else { 0 };
    let free_bytes = free_space(path)?;
    // The copy is compressed, so its size says little about what is still to
    // come. Once it holds a backup, that is what has been added since the last
    // one that reached it (not since the last one at the destination).
    let made = plan.fast_restore.as_deref() == Some(path) && std::fs::read_dir(path.join("snapshots")).is_ok_and(|mut d| d.next().is_some());
    let state = config.state(&plan.name);
    let there = match state.fast_restore_holds {
        _ if !made => 0,
        Some((at, bytes)) if at == path => bytes,
        // Made by a version before 0.7.29.
        _ if !state.fast_restore_behind => state.last_bytes_processed.unwrap_or(0),
        _ => 0,
    };
    let needed_bytes = estimated_bytes.saturating_sub(current_bytes.max(there));
    let fits = free_bytes > needed_bytes;
    Ok(FastRestorePreview {
        path: path.to_path_buf(),
        estimated_bytes,
        current_bytes,
        needed_bytes,
        free_bytes,
        free_after_bytes: fits.then(|| free_bytes - needed_bytes),
        fits,
    })
}

#[cfg(test)]
mod space_tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn a_first_backup_still_needs_what_is_not_there_yet() {
        let s = destination_space(Some(100 * GB), Some(500 * GB), Some(300 * GB), true, None);
        assert_eq!(s.expected_more_bytes, Some(200 * GB));
        assert_eq!(s.free_after_bytes, Some(300 * GB));
        assert_eq!(s.fits, Some(true));
    }

    #[test]
    fn a_first_backup_that_will_not_fit_says_so() {
        let s = destination_space(None, Some(50 * GB), Some(300 * GB), true, None);
        assert_eq!(s.expected_more_bytes, Some(300 * GB));
        assert_eq!(s.free_after_bytes, Some(0));
        assert_eq!(s.fits, Some(false));
    }

    #[test]
    fn later_backups_add_about_what_the_last_one_did() {
        let s = destination_space(Some(280 * GB), Some(500 * GB), Some(300 * GB), false, Some(2 * GB));
        assert_eq!(s.expected_more_bytes, Some(2 * GB));
        assert_eq!(s.free_after_bytes, Some(498 * GB));
        assert_eq!(s.fits, Some(true));
    }

    #[test]
    fn unknown_stays_unknown() {
        let s = destination_space(None, None, None, true, None);
        assert_eq!(s, DestinationSpace::default());
        let cloud = destination_space(None, None, Some(GB), true, None);
        assert_eq!((cloud.expected_more_bytes, cloud.free_after_bytes, cloud.fits), (Some(GB), None, None));
    }

    #[test]
    fn a_folder_is_measured() {
        let dir = std::env::temp_dir().join(format!("gbackup-space-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), vec![0u8; 1000]).unwrap();
        let (used, free) = measure_folder(&dir);
        assert_eq!(used, Some(1000));
        assert!(free.is_some_and(|f| f > 0));
        assert_eq!(measure_folder(&dir.join("missing")).0, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
