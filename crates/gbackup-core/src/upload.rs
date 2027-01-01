// "Cast thy bread upon the waters: for thou shalt find it after many days." Ecclesiastes 11:1 (KJV)
//! How much has reached the destination in this run.
//!
//! The engine's progress counts what it has read from the folders. On a slow
//! destination that number stands still while a piece is being sent, so the
//! front end also needs to know what is going out and what has arrived.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::Bytes;
use rustic_core::{BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend};
use std::io::Write;
use std::path::{Path, PathBuf};

static ARRIVED: AtomicU64 = AtomicU64::new(0);
static GOING: AtomicU64 = AtomicU64::new(0);
/// The last sizeable file went out slowly.
static SLOW: AtomicBool = AtomicBool::new(false);
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

/// What the front end shows about sending.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sending {
    /// Bytes that have reached the destination in this run.
    pub arrived: u64,
    /// Bytes being sent right now.
    pub going: u64,
    /// For how many seconds the pieces now going out have been on their way.
    pub going_secs: u64,
}

/// Starts the count again, for a new run.
pub fn clear() {
    ARRIVED.store(0, Ordering::Relaxed);
    GOING.store(0, Ordering::Relaxed);
    *SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn now() -> Sending {
    let going = GOING.load(Ordering::Relaxed);
    let since = *SINCE.lock().unwrap_or_else(|e| e.into_inner());
    Sending {
        arrived: ARRIVED.load(Ordering::Relaxed),
        going,
        going_secs: if going > 0 { since.map_or(0, |s| s.elapsed().as_secs()) } else { 0 },
    }
}

fn begin(size: u64) {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    if GOING.fetch_add(size, Ordering::Relaxed) == 0 {
        *since = Some(Instant::now());
    }
}

fn end(size: u64, arrived: bool) {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    if arrived {
        ARRIVED.fetch_add(size, Ordering::Relaxed);
    }
    // Others still going: their wait is counted from now.
    *since = (GOING.fetch_sub(size, Ordering::Relaxed) > size).then(Instant::now);
}

/// Part of a piece has arrived: counted at once, so a slow line is seen to move.
fn moved(part: u64) {
    let mut since = SINCE.lock().unwrap_or_else(|e| e.into_inner());
    ARRIVED.fetch_add(part, Ordering::Relaxed);
    GOING.fetch_sub(part, Ordering::Relaxed);
    *since = Some(Instant::now());
}

/// A destination that counts what is written to it. For a plain folder
/// (`folder` set) it also does the writing itself; see [`write_file`].
#[derive(Debug)]
pub struct Counted {
    pub inner: Arc<dyn WriteBackend>,
    pub folder: Option<PathBuf>,
    /// The folder's `config` file as it was when the backup was opened. Every
    /// backup has its own, so another drive in the same place shows by it.
    config: std::sync::Mutex<Option<Vec<u8>>>,
}

impl Counted {
    pub fn new(inner: Arc<dyn WriteBackend>, folder: Option<PathBuf>) -> Self {
        let config = folder.as_ref().and_then(|f| std::fs::read(f.join("config")).ok());
        Self { inner, folder, config: std::sync::Mutex::new(config) }
    }

    /// What is in the folder, or why that cannot be said. `None` where the engine has to look itself.
    fn listed(&self, tpe: FileType, sizes: bool) -> Option<RusticResult<Vec<(Id, u32)>>> {
        let folder = self.folder.as_ref().filter(|_| tpe != FileType::Config)?;
        let opened = self.config.lock().ok().and_then(|c| c.clone());
        Some(list_folder(folder, opened.as_deref(), tpe, sizes).map_err(|err| {
            RusticError::with_source(ErrorKind::InputOutput, "The folder `{path}` of the backup cannot be read.", err).attach_context("path", folder.join(tpe.dirname()).display().to_string())
        }))
    }
}

/// Where a file of the repository lives inside a folder destination (the
/// restic layout: `config`, `data/ab/<id>`, `keys/<id>`, and so on).
fn place(folder: &Path, tpe: FileType, id: &Id) -> PathBuf {
    let hex = id.to_hex();
    match tpe {
        FileType::Config => folder.join("config"),
        FileType::Pack => folder.join("data").join(&hex[0..2]).join(&*hex),
        _ => folder.join(tpe.dirname()).join(&*hex),
    }
}

// "Whatsoever thy hand findeth to do, do it with thy might;" Ecclesiastes 9:10 (KJV)
/// Writes one repository file into a folder destination: to a temporary
/// name first, in large pieces, made safe on disk, then given its real name.
///
/// The engine's own way sets the file's full length first and then writes
/// 8 KB at a time. On a network share that is some twenty times slower
/// (measured: 0.35 MB/s against 6 to 9), because every small write into the
/// pre-sized file is sent and answered on its own.
///
/// On a slow line (`slow`) each piece is made safe before the next one goes
/// out and `arrived` is told, so the count moves within a file. On a fast one
/// that waiting would only cost time.
/// Tests set `GBACKUP_SLOW_KBS` to see a destination that takes this many kB a second.
pub(crate) fn crawl() -> Option<f64> {
    std::env::var("GBACKUP_SLOW_KBS").ok()?.parse().ok().filter(|kb| *kb > 0.0)
}

/// The same backup as the one that was opened is still there.
fn still_there(folder: &Path, opened: Option<&[u8]>) -> std::io::Result<()> {
    let gone = |why| std::io::Error::new(std::io::ErrorKind::NotFound, why);
    let there = std::fs::read(folder.join("config")).map_err(|_| gone("the backup is not there any more: its drive or network folder went away"))?;
    // Pieces of this backup would spoil the one on the other drive.
    if opened.is_some_and(|o| o != there) {
        return Err(gone("another drive with another backup is in its place now"));
    }
    Ok(())
}

/// The files of one kind in a folder destination. The engine's own list leaves out
/// what it cannot read: for a moment of trouble on a share, a full backup looks like
/// an empty one, and the clean-up throws away what "no point in time" needs.
fn list_folder(folder: &Path, opened: Option<&[u8]>, tpe: FileType, sizes: bool) -> std::io::Result<Vec<(Id, u32)>> {
    let hex = |name: &std::ffi::OsStr, len| name.to_str().is_some_and(|n| n.len() == len && n.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut found = Vec::new();
    // Not there at all: right in a backup that is still empty. In one that holds something, it is trouble.
    // (A missing key is found, and said, by the check.)
    let top = folder.join(tpe.dirname());
    if opened.is_some() && tpe != FileType::Key && matches!(top.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        let holds = |kind: FileType| walkdir::WalkDir::new(folder.join(kind.dirname())).into_iter().flatten().any(|e| e.file_type().is_file() && hex(e.file_name(), 64));
        if [FileType::Snapshot, FileType::Index, FileType::Pack].into_iter().any(holds) {
            return Err(std::io::Error::other("it is not there, though the rest of the backup is"));
        }
    }
    let there = top.symlink_metadata().is_ok();
    // Only GBackup's own folders are looked into: a storage box puts others beside them (`@eaDir`).
    let walk = walkdir::WalkDir::new(&top).into_iter().filter_entry(|e| e.depth() == 0 || !e.file_type().is_dir() || hex(e.file_name(), 2));
    for entry in walk {
        // Gone since (another one cleans up) is no trouble. A whole drive that went is found below.
        let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        let entry = match entry.map_err(std::io::Error::from) {
            Ok(entry) => entry,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(e),
        };
        if !entry.file_type().is_file() || !hex(entry.file_name(), 64) {
            continue;
        }
        let size = match sizes.then(|| entry.metadata().map_err(std::io::Error::from)) {
            Some(Err(e)) if gone(&e) => continue,
            Some(meta) => u32::try_from(meta?.len()).unwrap_or(u32::MAX),
            None => 0,
        };
        if let Some(Ok(id)) = entry.file_name().to_str().map(str::parse::<Id>) {
            found.push((id, size));
        }
    }
    if opened.is_some() {
        still_there(folder, opened)?;
        // It went while it was being read.
        if there && top.symlink_metadata().is_err() {
            return Err(std::io::Error::other("it went away while it was being read"));
        }
    }
    Ok(found)
}

/// Made safe on the disk. Some shares (Samba without Apple's extensions)
/// refuse the full flush a Mac asks for; closing the file then sends it.
fn settle(file: &std::fs::File) -> std::io::Result<()> {
    match file.sync_all() {
        // ENOTSUP is 45 on macOS, and the standard library names it no kind.
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported || (cfg!(target_os = "macos") && e.raw_os_error() == Some(45)) => Ok(()),
        done => done,
    }
}

fn write_file(folder: &Path, opened: Option<&[u8]>, tpe: FileType, id: &Id, content: BytesList, slow: bool, arrived: &mut dyn FnMut(u64)) -> std::io::Result<()> {
    const PIECE: usize = 4 * 1024 * 1024;
    let to = place(folder, tpe, id);
    // A drive that has gone can leave its empty folder behind (`/mnt/nas`).
    // Written there, the backup would land on this computer's own disk and
    // pass for a good one. Only a new backup starts in an empty folder.
    if !matches!(tpe, FileType::Config | FileType::Key) {
        still_there(folder, opened)?;
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push("-tmp-");
    let tmp = to.with_file_name(name);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().create(true).truncate(true).write(true).open(&tmp)?;
        let mut held: Vec<u8> = Vec::with_capacity(PIECE);
        let mut put = |file: &mut std::fs::File, piece: &[u8]| -> std::io::Result<()> {
            file.write_all(piece)?;
            if slow {
                settle(file)?;
                if let Some(kb) = crawl() {
                    std::thread::sleep(std::time::Duration::from_secs_f64(piece.len() as f64 / 1000.0 / kb));
                }
                arrived(piece.len() as u64);
            }
            Ok(())
        };
        for part in content.into_vec() {
            for chunk in part.chunks(PIECE) {
                if held.len() + chunk.len() > PIECE && !held.is_empty() {
                    put(&mut file, &held)?;
                    held.clear();
                }
                if chunk.len() >= PIECE {
                    put(&mut file, chunk)?;
                } else {
                    held.extend_from_slice(chunk);
                }
            }
        }
        file.write_all(&held)?;
        settle(&file)?;
        drop(file);
        std::fs::rename(&tmp, &to)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

impl ReadBackend for Counted {
    fn location(&self) -> String {
        self.inner.location()
    }
    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.listed(tpe, true).unwrap_or_else(|| self.inner.list_with_size(tpe))
    }
    fn list(&self, tpe: FileType) -> RusticResult<Vec<Id>> {
        self.listed(tpe, false).map(|l| l.map(|l| l.into_iter().map(|(id, _)| id).collect())).unwrap_or_else(|| self.inner.list(tpe))
    }
    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        self.inner.read_full(tpe, id)
    }
    fn read_partial(&self, tpe: FileType, id: &Id, cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        self.inner.read_partial(tpe, id, cacheable, offset, length)
    }
    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.inner.warmup_path(tpe, id)
    }
    fn needs_warm_up(&self) -> bool {
        self.inner.needs_warm_up()
    }
    fn warm_up(&self, tpe: FileType, id: &Id) -> RusticResult<()> {
        self.inner.warm_up(tpe, id)
    }
}

impl WriteBackend for Counted {
    fn create(&self) -> RusticResult<()> {
        self.inner.create()
    }
    fn write_bytes(&self, tpe: FileType, id: &Id, cacheable: bool, content: BytesList) -> RusticResult<()> {
        let size = content.size() as u64;
        begin(size);
        let started = Instant::now();
        let mut part = 0;
        let opened = self.config.lock().ok().and_then(|c| c.clone());
        let result = match &self.folder {
            Some(folder) => write_file(folder, opened.as_deref(), tpe, id, content, SLOW.load(Ordering::Relaxed) || crawl().is_some(), &mut |n| {
                part += n;
                moved(n);
            })
            .map_err(|err| {
                RusticError::with_source(ErrorKind::InputOutput, "Failed to write `{path}` to the destination.", err)
                    .attach_context("path", place(folder, tpe, id).display().to_string())
            }),
            None => self.inner.write_bytes(tpe, id, cacheable, content),
        };
        if size >= 4 * 1024 * 1024 {
            // Under some 2 MB/s: the next file is counted piece by piece.
            SLOW.store(started.elapsed().as_secs_f64() * 2e6 > size as f64, Ordering::Relaxed);
        }
        if let (FileType::Config, Some(folder), Ok(mut config)) = (tpe, &self.folder, self.config.lock()) {
            *config = std::fs::read(folder.join("config")).ok();
        }
        if result.is_err() {
            // The file as a whole did not make it, so neither did its parts.
            ARRIVED.fetch_sub(part, Ordering::Relaxed);
        }
        end(size - part, result.is_ok());
        result
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.inner.remove(tpe, id, cacheable)
    }
}

#[cfg(test)]
mod upload_tests {
    use super::*;

    #[test]
    fn counts_what_goes_and_what_arrives() {
        clear();
        begin(100);
        begin(50);
        assert_eq!((now().going, now().arrived), (150, 0));
        end(100, true);
        assert_eq!((now().going, now().arrived), (50, 100));
        moved(20);
        assert_eq!((now().going, now().arrived), (30, 120));
        ARRIVED.fetch_sub(20, Ordering::Relaxed);
        end(30, false);
        assert_eq!(now(), Sending { arrived: 100, going: 0, going_secs: 0 });
    }
    #[test]
    fn writes_a_file_where_the_engine_expects_it() {
        let folder = std::env::temp_dir().join(format!("gbackup-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let id = Id::default();
        let parts: Vec<Bytes> = vec![Bytes::from(vec![1u8; 10]), Bytes::from(vec![7u8; 9 * 1024 * 1024 + 123]), Bytes::from(vec![2u8; 5])];
        let mut all = Vec::new();
        for p in &parts {
            all.extend_from_slice(p);
        }
        let list = BytesList::from(Bytes::from(all.clone()));
        let mut told = 0;
        // The empty folder of a drive that has gone: nothing is written, not even a folder.
        assert!(write_file(&folder, None, FileType::Pack, &id, list.clone(), true, &mut |_| ()).is_err() && !folder.exists());
        write_file(&folder, None, FileType::Config, &id, BytesList::from(Bytes::from_static(b"cfg")), false, &mut |_| ()).unwrap();
        assert_eq!(std::fs::read(folder.join("config")).unwrap(), b"cfg");
        write_file(&folder, None, FileType::Pack, &id, list, true, &mut |n| told += n).unwrap();
        assert!(told > 0 && told <= all.len() as u64, "a slow line is told about parts");
        let to = place(&folder, FileType::Pack, &id);
        assert!(to.starts_with(folder.join("data")) && to.parent().unwrap().file_name().unwrap().len() == 2);
        assert_eq!(std::fs::read(&to).unwrap(), all);
        assert!(std::fs::read_dir(to.parent().unwrap()).unwrap().count() == 1, "no temporary file left");
        write_file(&folder, None, FileType::Snapshot, &id, BytesList::from(Bytes::from_static(b"s")), false, &mut |_| ()).unwrap();
        assert!(folder.join("snapshots").join(&*id.to_hex()).is_file());
        // Another drive is in its place: not one piece goes there.
        let other = Id::random();
        assert!(write_file(&folder, Some(b"its own"), FileType::Pack, &other, BytesList::from(Bytes::from_static(b"p")), false, &mut |_| ()).is_err());
        assert!(!place(&folder, FileType::Pack, &other).exists());
        write_file(&folder, Some(b"cfg"), FileType::Pack, &other, BytesList::from(Bytes::from_static(b"p")), false, &mut |_| ()).unwrap();
        let _ = std::fs::remove_dir_all(&folder);
    }
}
