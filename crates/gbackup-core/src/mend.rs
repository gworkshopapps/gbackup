//! The small files that hold a backup together: the lists of its pieces
//! (`index`), its points in time (`snapshots`) and its `keys`.
//!
//! The engine keeps copies of the first two on this computer and reads those.
//! One that is damaged on the drive goes unnoticed that way, until another
//! computer cannot open the backup. So a check reads them where the backup is.
//! Each is named by its own checksum, which tells whether it is sound.
//!
//! One damaged file must not close all the rest. It is worked around in memory:
//! a sound copy on this computer stands in for it, or else a list is made anew
//! from the pieces, and of the points in time only that one is missing. Nothing
//! of this is written to the backup, which may be the only one there is: it
//! also works on a drive that is full or can only be read.
//!
//! What stands in belongs to the one piece of work that needs it and to its
//! thread. Shared, a backup made meanwhile would be written into it and be lost.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
}

impl Patch {
    fn instead(&self) -> MutexGuard<'_, Instead> {
        self.instead.lock().unwrap_or_else(|e| e.into_inner())
    }
}

thread_local! {
    /// The backup this thread works on with something standing in, and what does.
    static WITH: RefCell<Option<(String, Arc<Patch>)>> = const { RefCell::new(None) };
}

/// Whether something stands in already: what fails now cannot be helped.
pub(crate) fn standing_in() -> bool {
    WITH.with(|w| w.borrow().is_some())
}

/// Until it is dropped, this thread opens the backup with `patch`.
struct With;

impl With {
    fn new(location: &str, patch: &Arc<Patch>) -> With {
        WITH.with(|w| *w.borrow_mut() = Some((location.to_string(), patch.clone())));
        With
    }
}

impl Drop for With {
    fn drop(&mut self) {
        WITH.with(|w| *w.borrow_mut() = None);
    }
}

/// Damage that was worked around, by where the backup is kept.
static KNOWN: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn known() -> MutexGuard<'static, BTreeMap<String, String>> {
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is damaged of this backup and had to be worked around when it was last
/// opened, if anything. By such lists nothing may be thrown away.
pub(crate) fn worked_around(location: &str) -> Option<String> {
    known().get(location).cloned()
}

/// The backup at `location` as this thread is to see it.
pub(crate) fn seen_through(config_dir: &Path, location: &str, inner: Arc<dyn WriteBackend>) -> Arc<dyn WriteBackend> {
    let patch = WITH.with(|w| w.borrow().as_ref().filter(|(at, _)| at == location).map(|(_, patch)| patch.clone()));
    Arc::new(Seen { inner, patch, config_dir: config_dir.to_path_buf() })
}

#[derive(Debug)]
struct Seen {
    inner: Arc<dyn WriteBackend>,
    patch: Option<Arc<Patch>>,
    config_dir: PathBuf,
}

impl Seen {
    fn instead_of(&self, tpe: FileType, id: &Id) -> Option<Bytes> {
        self.patch.as_ref()?.instead().get(&(tpe.dirname(), *id)).cloned().flatten()
    }
    fn catching(&self) -> Option<&Arc<Patch>> {
        self.patch.as_ref().filter(|patch| patch.catching.load(Ordering::SeqCst))
    }
}

impl ReadBackend for Seen {
    fn location(&self) -> String {
        self.inner.location()
    }
    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        let mut list = self.inner.list_with_size(tpe)?;
        if matches!(tpe, FileType::Index | FileType::Snapshot) {
            keep_copies(&self.config_dir, tpe, &list);
        }
        let Some(patch) = &self.patch else { return Ok(list) };
        let instead = patch.instead();
        list.retain(|(id, _)| !instead.contains_key(&(tpe.dirname(), *id)));
        list.extend(instead.iter().filter(|((kind, _), _)| *kind == tpe.dirname()).filter_map(|((_, id), data)| Some((*id, data.as_ref()?.len() as u32))));
        Ok(list)
    }
    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        let instead = self.instead_of(tpe, id);
        instead.map_or_else(|| self.inner.read_full(tpe, id), Ok)
    }
    fn read_partial(&self, tpe: FileType, id: &Id, cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        let instead = self.instead_of(tpe, id);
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

impl WriteBackend for Seen {
    fn create(&self) -> RusticResult<()> {
        self.inner.create()
    }
    fn write_bytes(&self, tpe: FileType, id: &Id, cacheable: bool, content: BytesList) -> RusticResult<()> {
        if let Some(patch) = self.catching() {
            let whole: Vec<u8> = content.into_vec().iter().flat_map(|part| part.iter().copied()).collect();
            patch.instead().insert((tpe.dirname(), *id), Some(whole.into()));
            return Ok(());
        }
        self.inner.write_bytes(tpe, id, cacheable, content)
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        if let Some(patch) = self.catching() {
            patch.instead().insert((tpe.dirname(), *id), None);
            return Ok(());
        }
        self.inner.remove(tpe, id, cacheable)
    }
}

fn sound(name: &str, data: &[u8]) -> bool {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>() == name
}

/// The engine takes a folder that cannot be listed for an empty one. Then nothing
/// may be called missing: it may be a share that stumbled, or a right that is gone.
pub(crate) fn readable(location: &str) -> Result<()> {
    let Some(folder) = crate::engine::local_parent(location) else { return Ok(()) };
    for part in ["keys", "index", "snapshots"] {
        match std::fs::read_dir(folder.join(part)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound || !folder.join("config").is_file() => return Err(Error::Engine(format!("the folder {part} of the backup cannot be read: {e}"))),
            _ => {}
        }
    }
    Ok(())
}

/// The damaged ones, read from the backup itself. An error when it cannot be read at all.
pub(crate) fn damaged(location: &str, options: &BTreeMap<String, String>) -> Result<Vec<(FileType, Id)>> {
    const AT_ONCE: usize = 8; // each is small, and on a share the waiting is what takes time
    readable(location)?;
    let store = stored(location, options)?.repository();
    let mut bad = Vec::new();
    for kind in [FileType::Key, FileType::Index, FileType::Snapshot] {
        let all = store.list(kind).map_err(engine_err)?;
        let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        std::thread::scope(|threads| {
            for _ in 0..AT_ONCE.min(all.len()) {
                threads.spawn(|| {
                    while let Some(id) = all.get(next.fetch_add(1, Ordering::SeqCst)).filter(|_| !crate::control::stopping()) {
                        let good = || store.read_full(kind, id).is_ok_and(|data| sound(&id.to_hex(), &data));
                        // Twice, for a line that dropped a byte.
                        if !good() && !good() {
                            found.lock().unwrap_or_else(|e| e.into_inner()).push(*id);
                        }
                    }
                });
            }
        });
        if crate::control::stopping() {
            return Err(Error::Stopped);
        }
        // Once more, one by one: a weak server refuses some of several at a time.
        let mut found = found.into_inner().unwrap_or_else(|e| e.into_inner());
        found.sort();
        found.retain(|id| !store.read_full(kind, id).is_ok_and(|data| sound(&id.to_hex(), &data)));
        if !found.is_empty() {
            // If nothing else can be read either, the drive has gone and says nothing about its files.
            store.read_full(FileType::Config, &Id::default()).map_err(engine_err)?;
            // And what is not there any more was cleared out meanwhile.
            let still: BTreeSet<Id> = store.list(kind).map_err(engine_err)?.into_iter().collect();
            bad.extend(found.into_iter().filter(|id| still.contains(id)).map(|id| (kind, id)));
        }
        if kind == FileType::Key && all.is_empty() {
            readable(location)?;
            store.read_full(FileType::Config, &Id::default()).map_err(engine_err)?;
            return Err(Error::Invalid(NO_KEY.into()));
        }
    }
    Ok(bad)
}

pub(crate) const NO_KEY: &str = "the key of the backup is missing where it is kept, and without it nothing can be opened";

/// How a check says it.
pub(crate) fn in_words(bad: &[(FileType, Id)]) -> Vec<String> {
    let what = |kind: FileType| match kind {
        FileType::Snapshot => "a point in time",
        FileType::Key => "a key",
        _ => "a list of the stored pieces",
    };
    bad.iter().map(|(kind, id)| format!("{} is damaged where the backup is kept ({}/{id})", what(*kind), kind.dirname())).collect()
}

/// Where a sound copy is put when the engine is about to drop it.
const KEPT: &str = "kept";

/// The engine drops its copy of a file whose size has changed: the very copy
/// that could stand in for one cut short. It is set aside before.
fn keep_copies(config_dir: &Path, kind: FileType, list: &[(Id, u32)]) {
    let cache = config_dir.join("cache");
    let of: Vec<PathBuf> = std::fs::read_dir(&cache).into_iter().flatten().flatten().map(|e| e.path().join(kind.dirname())).filter(|p| p.is_dir()).collect();
    for (id, size) in list {
        let name = id.to_hex().to_string();
        for copy in of.iter().map(|dir| dir.join(&name[..2]).join(&name)) {
            let other = copy.metadata().is_ok_and(|m| m.len() != u64::from(*size));
            if other && std::fs::read(&copy).is_ok_and(|data| sound(&name, &data)) {
                let _ = std::fs::create_dir_all(cache.join(KEPT)).and_then(|()| std::fs::copy(&copy, cache.join(KEPT).join(&name)));
            }
        }
    }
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

/// What stood in when somebody last looked into a damaged backup: made anew for
/// every folder that is opened, it would take minutes each time. Only for looking.
/// A backup must not count on pieces that may have been cleared out since.
struct Made {
    location: String,
    bad: Vec<(FileType, Id)>,
    at: std::time::Instant,
    patch: Arc<Patch>,
    words: String,
}

static MADE: Mutex<Option<Made>> = Mutex::new(None);
const GOOD_FOR: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// What can stand in for the damage that made `why`. `None` when there is none to be found.
fn stand_in(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, why: &Error, looking: bool, sink: &Arc<dyn EventSink>) -> Result<Option<(Arc<Patch>, String)>> {
    let bad: Vec<_> = damaged(location, options)?.into_iter().filter(|(kind, _)| *kind != FileType::Key).collect();
    // A piece that is on no list, though it may be there: a list is missing.
    let list_missing = bad.is_empty() && why.to_string().contains("not found in index");
    if bad.is_empty() && !list_missing {
        return Ok(None);
    }
    if let Some(made) = MADE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|m| looking && m.location == location && m.bad == bad && m.at.elapsed() < GOOD_FOR) {
        return Ok(Some((made.patch.clone(), made.words.clone())));
    }
    let patch = Arc::new(Patch::default());
    let (mut lists_gone, mut points_gone) = (list_missing, 0);
    for (kind, id) in &bad {
        let name = id.to_hex().to_string();
        let copy = copies(config_dir).filter(|(n, _)| *n == name).find_map(|(_, p)| std::fs::read(p).ok().filter(|data| sound(&name, data)));
        crate::logfile::write(&format!("{}/{name} is damaged where the backup is kept; {}", kind.dirname(), if copy.is_some() { "a copy on this computer stands in for it" } else { "it is left out" }));
        lists_gone |= copy.is_none() && *kind == FileType::Index;
        points_gone += usize::from(copy.is_none() && *kind == FileType::Snapshot);
        patch.instead().insert((kind.dirname(), *id), copy.map(Bytes::from));
    }
    if lists_gone {
        sink.emit(Event::Info { message: "A list of the stored pieces is damaged. Looking at the pieces themselves".into() });
        let _with = With::new(location, &patch);
        patch.catching.store(true, Ordering::SeqCst);
        let made = recover_interrupted(config_dir, location, options, password, &(Arc::new(crate::progress::NullSink) as Arc<dyn EventSink>));
        patch.catching.store(false, Ordering::SeqCst);
        made?;
        // Every piece that is there was on a list: it is a piece that is missing, not a list.
        if list_missing && patch.instead().is_empty() {
            return Ok(None);
        }
    }
    let words = if list_missing { "a list of the stored pieces is missing where the backup is kept".into() } else { in_words(&bad).join("; ") };
    let lost = if points_gone > 0 { format!(". {points_gone} points in time cannot be read any more") } else { String::new() };
    sink.emit(Event::Warning { message: format!("a part of the backup is damaged where it is kept. What can still be read is shown{lost}. Verify says more") });
    if looking {
        *MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Made { location: location.into(), bad, at: std::time::Instant::now(), patch: patch.clone(), words: words.clone() });
    }
    Ok(Some((patch, words)))
}

/// The page of a backup kept at `location` turns red, and stays so until Verify has passed.
fn tell(config_dir: &Path, location: &str, words: &str) {
    let Ok(config) = crate::config::Config::load_from(config_dir) else { return };
    let here = |p: &crate::config::Plan| p.destination == location || p.fast_restore.as_ref().is_some_and(|f| f.to_str() == Some(location));
    for plan in config.plans.iter().filter(|p| here(p)) {
        let mut state = config.state(&plan.name);
        if state.check_problem.is_none() {
            crate::engine::damage_found(&mut state, words.into());
            let _ = config.save_state(&plan.name, &state);
        }
    }
}

/// Do this, and when it fails for such damage, once more working around it.
pub(crate) fn around_damage<T>(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>, work: impl Fn() -> Result<T>) -> Result<T> {
    around(config_dir, location, options, password, false, sink, work)
}

/// The same for work that only looks into the backup.
pub(crate) fn looking_around_damage<T>(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>, work: impl Fn() -> Result<T>) -> Result<T> {
    around(config_dir, location, options, password, true, sink, work)
}

fn around<T>(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, looking: bool, sink: &Arc<dyn EventSink>, work: impl Fn() -> Result<T>) -> Result<T> {
    // Part of a piece of work that has something standing in already.
    if standing_in() {
        return work();
    }
    let why = match work() {
        Err(e) if may_help(&e) && !crate::control::stopping() => e,
        done => {
            if done.is_ok() {
                known().remove(location);
            }
            return done;
        }
    };
    let cleaned = clean_copies(config_dir);
    match stand_in(config_dir, location, options, password, &why, looking, sink) {
        Ok(Some((patch, words))) => {
            known().insert(location.to_string(), words.clone());
            tell(config_dir, location, &words);
            let _with = With::new(location, &patch);
            work()
        }
        Ok(None) if cleaned => work(),
        Ok(None) => Err(why),
        Err(e) => {
            crate::logfile::write(&format!("what is damaged could not be worked around: {e}"));
            Err(why)
        }
    }
}

/// Whether an error may come from such damage.
pub(crate) fn may_help(e: &Error) -> bool {
    matches!(e, Error::Engine(_))
}
