//! The small files that hold a backup together: the lists of its pieces
//! (`index`), its points in time (`snapshots`) and its `keys`.
//!
//! The engine keeps copies of the first two on this computer and reads those.
//! One that is damaged on the drive goes unnoticed that way, until another
//! computer cannot open the backup. So a check reads them where the backup is.
//! Each is named by its own checksum, which tells whether it is sound.
//!
//! One damaged file must not close all the rest. For reading, it is worked
//! around in memory: a sound copy on this computer stands in for it, or else a
//! list is made anew from the pieces, and of the points in time only that one
//! is missing. Nothing of this is written to the backup, which may be the only
//! one there is: it also works on a drive that is full or can only be read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use bytes::Bytes;
use rustic_core::{BytesList, FileType, Id, ReadBackend, RusticResult, WriteBackend};
use sha2::{Digest, Sha256};

use crate::engine::{engine_err, recover_interrupted, stored};
use crate::error::{Error, Result};
use crate::progress::{Event, EventSink};

/// What stands in for the files of one backup: their contents, or nothing for one that is hidden.
type Instead = BTreeMap<(&'static str, Id), Option<Bytes>>;

#[derive(Debug, Default)]
struct Patch {
    instead: Mutex<Instead>,
    /// While lists are made anew, they come here and not to the backup.
    catching: AtomicBool,
    /// The backup's `config`, never the same twice: another drive may turn up in the same place.
    of: Bytes,
    /// What is damaged, for the person.
    words: String,
}

impl Patch {
    fn instead(&self) -> MutexGuard<'_, Instead> {
        self.instead.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The backups that are read with something standing in, for as long as this program runs.
static PATCHES: Mutex<BTreeMap<String, Arc<Patch>>> = Mutex::new(BTreeMap::new());

fn patches() -> MutexGuard<'static, BTreeMap<String, Arc<Patch>>> {
    PATCHES.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is damaged of this backup and worked around, if anything. Nothing may be cleared out by such lists.
pub(crate) fn worked_around(location: &str) -> Option<String> {
    patches().get(location).map(|patch| patch.words.clone())
}

/// The backup at `location`, with what stands in for its damaged files.
pub(crate) fn seen_through(location: &str, inner: Arc<dyn WriteBackend>) -> Arc<dyn WriteBackend> {
    let patch = patches().get(location).cloned();
    match patch {
        Some(patch) if inner.read_full(FileType::Config, &Id::default()).is_ok_and(|now| now != patch.of) => {
            patches().remove(location);
            inner
        }
        Some(patch) => Arc::new(Patched { inner, patch }),
        None => inner,
    }
}

#[derive(Debug)]
struct Patched {
    inner: Arc<dyn WriteBackend>,
    patch: Arc<Patch>,
}

impl ReadBackend for Patched {
    fn location(&self) -> String {
        self.inner.location()
    }
    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        let mut list = self.inner.list_with_size(tpe)?;
        let instead = self.patch.instead();
        list.retain(|(id, _)| !instead.contains_key(&(tpe.dirname(), *id)));
        list.extend(instead.iter().filter(|((kind, _), _)| *kind == tpe.dirname()).filter_map(|((_, id), data)| Some((*id, data.as_ref()?.len() as u32))));
        Ok(list)
    }
    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        let instead = self.patch.instead().get(&(tpe.dirname(), *id)).cloned().flatten();
        instead.map_or_else(|| self.inner.read_full(tpe, id), Ok)
    }
    fn read_partial(&self, tpe: FileType, id: &Id, cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        let instead = self.patch.instead().get(&(tpe.dirname(), *id)).cloned().flatten();
        let (from, to) = (offset as usize, offset as usize + length as usize);
        match instead {
            Some(data) if to <= data.len() => Ok(data.slice(from..to)),
            _ => self.inner.read_partial(tpe, id, cacheable, offset, length),
        }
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

impl WriteBackend for Patched {
    fn create(&self) -> RusticResult<()> {
        self.inner.create()
    }
    fn write_bytes(&self, tpe: FileType, id: &Id, cacheable: bool, content: BytesList) -> RusticResult<()> {
        if self.patch.catching.load(Ordering::SeqCst) {
            let whole: Vec<u8> = content.into_vec().iter().flat_map(|part| part.iter().copied()).collect();
            self.patch.instead().insert((tpe.dirname(), *id), Some(whole.into()));
            return Ok(());
        }
        self.inner.write_bytes(tpe, id, cacheable, content)
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        if self.patch.catching.load(Ordering::SeqCst) {
            self.patch.instead().insert((tpe.dirname(), *id), None);
            return Ok(());
        }
        self.inner.remove(tpe, id, cacheable)
    }
}

fn sound(name: &str, data: &[u8]) -> bool {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>() == name
}

/// The damaged ones, read from the backup itself. An error when it cannot be read at all.
pub(crate) fn damaged(location: &str, options: &BTreeMap<String, String>) -> Result<Vec<(FileType, Id)>> {
    let store = stored(location, options)?.repository();
    let mut bad = Vec::new();
    for kind in [FileType::Key, FileType::Index, FileType::Snapshot] {
        for id in store.list(kind).map_err(engine_err)? {
            if crate::control::stopping() {
                return Err(Error::Stopped);
            }
            let good = || store.read_full(kind, &id).is_ok_and(|data| sound(&id.to_hex(), &data));
            // Twice, for a line that dropped a byte. And if nothing else can be read
            // either, the drive has gone and says nothing about its files.
            if !good() && !good() {
                store.read_full(FileType::Config, &Id::default()).map_err(engine_err)?;
                bad.push((kind, id));
            }
        }
    }
    Ok(bad)
}

/// How a check says it.
pub(crate) fn in_words(bad: &[(FileType, Id)]) -> Vec<String> {
    let what = |kind: FileType| match kind {
        FileType::Snapshot => "a point in time",
        FileType::Key => "a key",
        _ => "a list of the stored pieces",
    };
    bad.iter().map(|(kind, id)| format!("{} is damaged where the backup is kept ({}/{id})", what(*kind), kind.dirname())).collect()
}

/// The engine's copies on this computer, by their names.
fn copies(config_dir: &Path) -> impl Iterator<Item = (String, PathBuf)> {
    let files = walkdir::WalkDir::new(config_dir.join("cache")).into_iter().flatten().filter(|e| e.file_type().is_file());
    files.filter_map(|e| Some((e.file_name().to_str().filter(|n| n.len() == 64)?.to_string(), e.path().to_path_buf())))
}

/// A damaged copy on this computer would pass for damage of the backup: it is
/// taken away, and read from the backup again. True when there was one.
pub(crate) fn clean_copies(config_dir: &Path) -> bool {
    let mut any = false;
    for (name, path) in copies(config_dir) {
        if std::fs::read(&path).is_ok_and(|data| !sound(&name, &data)) {
            any |= std::fs::remove_file(&path).is_ok();
        }
    }
    any
}

/// Work around what is damaged. True when something was, so that what failed is worth another try.
fn work_around(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>) -> Result<bool> {
    let cleaned = clean_copies(config_dir);
    if worked_around(location).is_some() {
        return Ok(cleaned);
    }
    let bad: Vec<_> = damaged(location, options)?.into_iter().filter(|(kind, _)| *kind != FileType::Key).collect();
    if bad.is_empty() {
        return Ok(cleaned);
    }
    let of = stored(location, options)?.repository().read_full(FileType::Config, &Id::default()).map_err(engine_err)?;
    let patch = Arc::new(Patch { of, words: in_words(&bad).join("; "), ..Default::default() });
    let (mut lists_gone, mut points_gone) = (false, 0);
    for (kind, id) in &bad {
        let name = id.to_hex().to_string();
        let copy = copies(config_dir).filter(|(n, _)| *n == name).find_map(|(_, p)| std::fs::read(p).ok().filter(|data| sound(&name, data)));
        crate::logfile::write(&format!("{}/{name} is damaged where the backup is kept; {}", kind.dirname(), if copy.is_some() { "a copy on this computer stands in for it" } else { "it is left out" }));
        lists_gone |= copy.is_none() && *kind == FileType::Index;
        points_gone += usize::from(copy.is_none() && *kind == FileType::Snapshot);
        patch.instead().insert((kind.dirname(), *id), copy.map(Bytes::from));
    }
    patches().insert(location.to_string(), patch.clone());
    if lists_gone {
        patch.catching.store(true, Ordering::SeqCst);
        sink.emit(Event::Info { message: "A list of the stored pieces is damaged. Looking at the pieces themselves".into() });
        let made = recover_interrupted(config_dir, location, options, password, &(Arc::new(crate::progress::NullSink) as Arc<dyn EventSink>));
        patch.catching.store(false, Ordering::SeqCst);
        if let Err(e) = made {
            patches().remove(location);
            return Err(e);
        }
    }
    let lost = if points_gone > 0 { format!(". {points_gone} points in time cannot be read any more") } else { String::new() };
    sink.emit(Event::Warning { message: format!("a part of the backup is damaged where it is kept. What can still be read is shown{lost}. Verify says more") });
    Ok(true)
}

/// Do this, and when it fails for such damage, once more working around it.
pub(crate) fn around_damage<T>(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>, work: impl Fn() -> Result<T>) -> Result<T> {
    let e = match work() {
        Err(e) if may_help(&e) && !crate::control::stopping() => e,
        done => return done,
    };
    match work_around(config_dir, location, options, password, sink) {
        Ok(true) => work(),
        Ok(false) => Err(e),
        Err(why) => {
            crate::logfile::write(&format!("what is damaged could not be worked around: {why}"));
            Err(e)
        }
    }
}

/// Whether an error may come from such damage.
pub(crate) fn may_help(e: &Error) -> bool {
    matches!(e, Error::Engine(_))
}
