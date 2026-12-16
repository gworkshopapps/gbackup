//! Pause, carry on and stop for the job this program is running.
//!
//! One program runs one job on a backup at a time, so one switch is enough.
//! The engine looks at it each time it reports progress: paused, it waits
//! there; told to stop, it leaves at once. What was already sent stays, and
//! the next backup picks up from it.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use crate::error::{Error, Result};

const RUNNING: u8 = 0;
const PAUSED: u8 = 1;
const STOPPING: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(RUNNING);

/// What unwinds the engine when the person presses Stop.
struct Stopped;

/// A new job starts neither paused nor stopping.
pub fn reset() {
    STATE.store(RUNNING, Ordering::SeqCst);
}

/// Hold the job where it is. Does nothing once a stop was asked for.
pub fn pause() {
    // On record, so a quiet backup can be told from a stuck one afterwards.
    if STATE.compare_exchange(RUNNING, PAUSED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        crate::logfile::write("paused by the person");
    }
}

/// Carry on after a pause.
pub fn resume() {
    if STATE.compare_exchange(PAUSED, RUNNING, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        crate::logfile::write("carried on after the pause");
    }
}

/// End the job. A paused job is stopped too.
pub fn stop() {
    STATE.store(STOPPING, Ordering::SeqCst);
}

pub fn paused() -> bool {
    STATE.load(Ordering::SeqCst) == PAUSED
}

pub fn stopping() -> bool {
    STATE.load(Ordering::SeqCst) == STOPPING
}

/// Called by the engine as it works: waits out a pause, leaves on a stop.
pub(crate) fn checkpoint() {
    while paused() {
        std::thread::sleep(Duration::from_millis(200));
    }
    if stopping() {
        // Not a fault, so it goes round the fault reporting.
        std::panic::resume_unwind(Box::new(Stopped));
    }
}

/// A wait between attempts that a pause lengthens and a stop cuts short.
/// False when the job was told to stop.
pub(crate) fn sleep(duration: Duration) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < duration || paused() {
        if stopping() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200).min(duration));
    }
    !stopping()
}

/// Run a piece of engine work that `checkpoint` may leave early. A stop comes
/// back as `Error::Stopped`, whichever thread of the engine noticed it first.
pub fn guard<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) if stopping() => Err(Error::Stopped),
        Ok(Err(e)) => Err(e),
        Err(_) if stopping() => Err(Error::Stopped),
        Err(fault) => std::panic::resume_unwind(fault),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test, because the switch is shared by the whole program.
    #[test]
    fn pause_waits_and_stop_leaves() {
        reset();
        assert!(guard(|| { checkpoint(); Ok(1) }).is_ok());

        pause();
        assert!(paused());
        let waited = std::thread::spawn(|| { let t = std::time::Instant::now(); checkpoint(); t.elapsed() });
        std::thread::sleep(Duration::from_millis(500));
        resume();
        assert!(waited.join().unwrap() >= Duration::from_millis(400));

        pause();
        stop();
        assert!(!paused() && stopping());
        resume();
        assert!(stopping(), "carrying on must not undo a stop");
        assert!(matches!(guard(|| { checkpoint(); Ok(1) }), Err(Error::Stopped)));
        assert!(matches!(guard(|| Err::<u8, _>(Error::Engine("pipe closed".into()))), Err(Error::Stopped)));
        assert!(!sleep(Duration::from_secs(30)));

        reset();
        assert!(sleep(Duration::from_millis(10)));
    }
}
