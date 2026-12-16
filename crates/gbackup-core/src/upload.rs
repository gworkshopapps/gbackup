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
use rustic_core::{BytesList, FileType, Id, ReadBackend, RusticResult, WriteBackend};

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

/// A destination that counts what is written to it.
#[derive(Debug)]
pub struct Counted(pub Arc<dyn WriteBackend>);

impl ReadBackend for Counted {
    fn location(&self) -> String {
        self.0.location()
    }
    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        self.0.list_with_size(tpe)
    }
    fn list(&self, tpe: FileType) -> RusticResult<Vec<Id>> {
        self.0.list(tpe)
    }
    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        self.0.read_full(tpe, id)
    }
    fn read_partial(&self, tpe: FileType, id: &Id, cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        self.0.read_partial(tpe, id, cacheable, offset, length)
    }
    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.0.warmup_path(tpe, id)
    }
    fn needs_warm_up(&self) -> bool {
        self.0.needs_warm_up()
    }
    fn warm_up(&self, tpe: FileType, id: &Id) -> RusticResult<()> {
        self.0.warm_up(tpe, id)
    }
}

impl WriteBackend for Counted {
    fn create(&self) -> RusticResult<()> {
        self.0.create()
    }
    fn write_bytes(&self, tpe: FileType, id: &Id, cacheable: bool, content: BytesList) -> RusticResult<()> {
        let size = content.size() as u64;
        begin(size);
        let result = self.0.write_bytes(tpe, id, cacheable, content);
        end(size, result.is_ok());
        result
    }
    fn remove(&self, tpe: FileType, id: &Id, cacheable: bool) -> RusticResult<()> {
        self.0.remove(tpe, id, cacheable)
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
}
