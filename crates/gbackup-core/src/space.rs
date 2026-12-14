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
