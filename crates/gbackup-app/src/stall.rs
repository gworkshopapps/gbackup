// "Watchman, what of the night?" Isaiah 21:11 (KJV)
//! A record of the quiet times, so they can be explained afterwards.
//!
//! A backup that stops moving, with nothing in the log, cannot be told from
//! one that was paused or one the computer slept through. This thread looks
//! every few seconds and writes down what it sees: that the computer slept,
//! and that a running job has made no headway, with the state it is in.

use crate::*;
use std::time::{Duration, SystemTime};

const EVERY: Duration = Duration::from_secs(5);
/// A job with no headway for this long is written down (once, then every ten minutes).
const QUIET: Duration = Duration::from_secs(120);

/// Start the recorder. Called once as the app opens.
pub(crate) fn keep_watch(run: Arc<Mutex<Option<Run>>>) {
    std::thread::spawn(move || {
        let mut clock = SystemTime::now();
        let mut mark: (String, u64) = (String::new(), 0);
        let mut moved = Instant::now();
        let mut said = None::<Instant>;
        loop {
            std::thread::sleep(EVERY);
            // The wall clock runs on through sleep; a thread's nap does not.
            let now = SystemTime::now();
            let gap = now.duration_since(clock).unwrap_or_default();
            clock = now;
            if gap > EVERY + Duration::from_secs(20) {
                gbackup_core::logfile::write(&format!("the computer was asleep for about {}", human::duration(gap.as_secs())));
                moved = Instant::now();
                said = None;
                continue;
            }
            let state = run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan.clone(), r.done, r.step.clone())));
            let Some((plan, done, step)) = state else {
                mark = (String::new(), 0);
                said = None;
                continue;
            };
            let sending = gbackup_core::upload::now();
            let seen = done.wrapping_add(sending.arrived);
            if mark != (plan.clone(), seen) {
                if said.take().is_some() {
                    gbackup_core::logfile::write(&format!("[{plan}] moving again"));
                }
                mark = (plan, seen);
                moved = Instant::now();
                continue;
            }
            let quiet = moved.elapsed();
            if quiet >= QUIET && said.is_none_or(|t| t.elapsed() >= Duration::from_secs(600)) {
                said = Some(Instant::now());
                let how = if gbackup_core::control::paused() {
                    "paused"
                } else if gbackup_core::control::stopping() {
                    "stopping"
                } else if sending.going > 0 {
                    "waiting for the destination to take a piece"
                } else {
                    "not paused and nothing being sent"
                };
                gbackup_core::logfile::write(&format!(
                    "[{}] no headway for {}: {how}; step \"{step}\", sending {} for {}s",
                    mark.0,
                    human::duration(quiet.as_secs()),
                    human::bytes(sending.going),
                    sending.going_secs
                ));
            }
        }
    });
}
