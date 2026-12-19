//! The scheduler's look at the plans, kept away from the window.
//!
//! Looking at a network share can take seconds, and bringing one back longer
//! still. Done on the window's own thread that held up the first frame and
//! froze the window every 20 seconds, so the look runs on a thread of its
//! own and the window only picks up what it found.

use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Seconds between two looks.
const EVERY: u64 = 20;

/// What one look found.
pub(crate) struct Found {
    pub(crate) auto: BTreeMap<String, Auto>,
    /// The first plan that is due and that nobody else is working on.
    pub(crate) due: Option<String>,
    /// Free space on the destination of the backup running now: (plan, bytes).
    pub(crate) free: Option<(String, u64)>,
}

#[derive(Default)]
pub(crate) struct Watch {
    found: Arc<Mutex<Option<Found>>>,
    looking: Arc<AtomicBool>,
}

/// Look over every plan. Slow when a share is: never call it from the window's thread.
pub(crate) fn look(running: Option<String>) -> Option<Found> {
    let busy = running.is_some();
    let mut config = Config::load().ok()?;
    if !busy {
        // The slow looking first, then read, change and write the file in one
        // go, so an edit made in the window meanwhile is not lost.
        let seen = engine::share_sightings(&config);
        if let Ok(mut fresh) = Config::load() {
            let _ = engine::keep_sightings(&mut fresh, &seen);
            config = fresh;
        }
    }
    let now = chrono::Utc::now().timestamp();
    let free = running.and_then(|name| config.plan(&name).ok().and_then(engine::destination_free).map(|f| (name, f)));
    let mut found = Found { auto: BTreeMap::new(), due: None, free };
    for plan in &config.plans {
        let status = schedule::auto_status(&config, plan, now);
        // Due, and nobody else (another window, the command line) is on it
        // already: in that case it is simply being done, so wait quietly.
        if status == Auto::Due && found.due.is_none() && engine::plan_lock(&config, &plan.name).is_ok() {
            found.due = Some(plan.name.clone());
        }
        found.auto.insert(plan.name.clone(), status);
    }
    Some(found)
}

impl App {
    /// The scheduler: a look every 20 seconds, and one straight away at opening.
    pub(crate) fn watch_schedule(&mut self, ctx: &egui::Context) {
        let due = self.last_tick.is_none_or(|t| t.elapsed().as_secs() >= EVERY);
        if due && !self.watch.looking.swap(true, Ordering::SeqCst) {
            self.last_tick = Some(Instant::now());
            let (found, looking, ctx, running) = (self.watch.found.clone(), self.watch.looking.clone(), ctx.clone(), self.running_plan());
            std::thread::spawn(move || {
                let result = look(running);
                if let Ok(mut slot) = found.lock() {
                    *slot = result;
                }
                looking.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            });
        }
        let Some(found) = self.watch.found.lock().ok().and_then(|mut slot| slot.take()) else { return };
        if !self.busy() {
            if let Ok(fresh) = Config::load() {
                self.config = fresh;
            }
        }
        self.auto = found.auto;
        if let (Some((plan, free)), Ok(mut info)) = (found.free, self.info.lock()) {
            info.entry(plan).or_default().dest_free = Some(free);
        }
        if let (Some(plan), false) = (found.due.and_then(|name| self.config.plan(&name).ok().cloned()), self.busy()) {
            self.request_backup(ctx, plan, true);
        }
        self.say_overdue();
    }

    /// Say so, once a day at most, when a scheduled backup has not succeeded for days.
    fn say_overdue(&mut self) {
        let now = chrono::Utc::now().timestamp();
        let overdue: Vec<String> = self
            .config
            .plans
            .iter()
            .filter(|p| p.schedule != Schedule::Off)
            .filter(|p| self.config.state(&p.name).last_success_unix.is_some_and(|t| now - t > 3 * 86_400))
            .map(|p| p.name.clone())
            .collect();
        for name in overdue {
            if self.overdue_notified.get(&name).is_none_or(|t| t.elapsed().as_secs() > 86_400) {
                self.overdue_notified.insert(name.clone(), Instant::now());
                self.notify(&tr("Backup is overdue"), &tf("\"{}\" has not been backed up for more than 3 days.", &[&name]));
            }
        }
    }

    /// Write once how long the window took to open, so a slow start can be found in the log.
    pub(crate) fn log_opening(&mut self, ctx: &egui::Context) {
        // The second pass: by then the first frame is on screen.
        if self.open_logged || ctx.cumulative_pass_nr() < 1 {
            return;
        }
        self.open_logged = true;
        if let Some(started) = STARTED.get() {
            gbackup_core::logfile::write(&format!("window open after {} ms", started.elapsed().as_millis()));
        }
    }
}

static STARTED: OnceLock<Instant> = OnceLock::new();

/// Called first thing in `main`: the moment the app was started.
pub(crate) fn mark_start() {
    let _ = STARTED.set(Instant::now());
}
