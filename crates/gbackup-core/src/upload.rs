// "Cast thy bread upon the waters: for thou shalt find it after many days." Ecclesiastes 11:1 (KJV)
//! How much has reached the destination in this run.
//!
//! The engine's progress counts what it has read from the folders. On a slow
//! destination that number stands still while a piece is being sent, so the
//! front end also needs to know what is going out and what has arrived.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::Bytes;
use rustic_core::{BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend};
use std::io::Write;
use std::path::{Path, PathBuf};

static ARRIVED: AtomicU64 = AtomicU64::new(0);
static GOING: AtomicU64 = AtomicU64::new(0);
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

/// A destination that counts what is written to it. For a plain folder
/// (`folder` set) it also does the writing itself; see [`write_file`].
#[derive(Debug)]
pub struct Counted {
    pub inner: Arc<dyn WriteBackend>,
    pub folder: Option<PathBuf>,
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
fn write_file(folder: &Path, tpe: FileType, id: &Id, content: BytesList) -> std::io::Result<()> {
    const PIECE: usize = 4 * 1024 * 1024;
    let to = place(folder, tpe, id);
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = to.file_name().unwrap_or_default().to_os_string();
    name.push("-tmp-");
    let tmp = to.with_file_name(name);
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().create(true).truncate(true).write(true).open(&tmp)?;
        let mut held: Vec<u8> = Vec::with_capacity(PIECE);
        for part in content.into_vec() {
            for chunk in part.chunks(PIECE) {
                if held.len() + chunk.len() > PIECE && !held.is_empty() {
                    file.write_all(&held)?;
                    held.clear();
                }
                if chunk.len() >= PIECE {
                    file.write_all(chunk)?;
                } else {
                    held.extend_from_slice(chunk);
                }
            }
        }
        file.write_all(&held)?;
        file.sync_all()?;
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
        self.inner.list_with_size(tpe)
    }
    fn list(&self, tpe: FileType) -> RusticResult<Vec<Id>> {
        self.inner.list(tpe)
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
        let result = match &self.folder {
            Some(folder) => write_file(folder, tpe, id, content).map_err(|err| {
                RusticError::with_source(ErrorKind::InputOutput, "Failed to write `{path}` to the destination.", err)
                    .attach_context("path", place(folder, tpe, id).display().to_string())
            }),
            None => self.inner.write_bytes(tpe, id, cacheable, content),
        };
        end(size, result.is_ok());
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
        end(50, false);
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
        write_file(&folder, FileType::Pack, &id, list).unwrap();
        let to = place(&folder, FileType::Pack, &id);
        assert!(to.starts_with(folder.join("data")) && to.parent().unwrap().file_name().unwrap().len() == 2);
        assert_eq!(std::fs::read(&to).unwrap(), all);
        assert!(std::fs::read_dir(to.parent().unwrap()).unwrap().count() == 1, "no temporary file left");
        write_file(&folder, FileType::Config, &id, BytesList::from(Bytes::from_static(b"cfg"))).unwrap();
        assert_eq!(std::fs::read(folder.join("config")).unwrap(), b"cfg");
        write_file(&folder, FileType::Snapshot, &id, BytesList::from(Bytes::from_static(b"s"))).unwrap();
        assert!(folder.join("snapshots").join(&*id.to_hex()).is_file());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
