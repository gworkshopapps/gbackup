//! Honest numbers about disk space, shown before anything is switched on.

use std::path::{Path, PathBuf};

use serde::Serialize;
use walkdir::WalkDir;

use crate::error::Result;

#[derive(Debug, Clone, Default, Serialize)]
pub struct SourceEstimate {
    pub files: u64,
    pub bytes: u64,
    /// Items we could not read (permissions etc).
    pub unreadable: u64,
}

/// Total size of the folders a plan would back up.
pub fn estimate_sources(sources: &[PathBuf]) -> SourceEstimate {
    let mut est = SourceEstimate::default();
    for source in sources {
        for entry in WalkDir::new(source).follow_links(false) {
            match entry {
                Ok(e) => {
                    if e.file_type().is_file() {
                        match e.metadata() {
                            Ok(m) => {
                                est.files += 1;
                                est.bytes += m.len();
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
    pub free_bytes: u64,
    /// Free space left after the copy is made, if it fits.
    pub free_after_bytes: Option<u64>,
    pub fits: bool,
}

pub fn fast_restore_preview(sources: &[PathBuf], path: &Path) -> Result<FastRestorePreview> {
    let estimated_bytes = estimate_sources(sources).bytes;
    let current_bytes = if path.exists() { dir_size(path) } else { 0 };
    let free_bytes = free_space(path)?;
    let still_needed = estimated_bytes.saturating_sub(current_bytes);
    let fits = free_bytes > still_needed;
    Ok(FastRestorePreview {
        path: path.to_path_buf(),
        estimated_bytes,
        current_bytes,
        free_bytes,
        free_after_bytes: fits.then(|| free_bytes - still_needed),
        fits,
    })
}
