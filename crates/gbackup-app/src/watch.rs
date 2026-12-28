//! The scheduler's look at the plans, kept away from the window.
//!
//! Looking at a network share can take seconds, and bringing one back longer
//! still. Done on the window's own thread that held up the first frame and
//! froze the window every 20 seconds, so the look runs on a thread of its
//! own and the window only picks up what it found.

use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// What the daily check does, in the question and in Settings.
pub(crate) const DAILY_CHECK: &str = "Once a day, also soon after the computer starts, GBackup looks for a moment without opening a window. If a scheduled backup is more than 3 days old, it tells you, even when GBackup is closed.";

/// The weekly check, as a job.
pub(crate) const CHECKING: &str = "Checking the backup";

/// Seconds between two looks.
const EVERY: u64 = 20;

/// What one look found.
pub(crate) struct Found {
    pub(crate) auto: BTreeMap<String, Auto>,
    /// The first plan that is due and that nobody else is working on.
    pub(crate) due: Option<String>,
    /// Running on battery.
    pub(crate) unplugged: bool,
    /// The first plan whose weekly check is due.
    pub(crate) check: Option<String>,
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
    let mut found = Found { auto: BTreeMap::new(), due: None, unplugged: schedule::on_battery_percent().is_some(), check: None, free };
    for plan in &config.plans {
        let status = schedule::auto_status(&config, plan, now);
        // Due, and nobody else (another window, the command line) is on it
        // already: in that case it is simply being done, so wait quietly.
        if status == Auto::Due && found.due.is_none() && engine::plan_lock(&config, &plan.name).is_ok() {
            found.due = Some(plan.name.clone());
        }
        if !busy && found.check.is_none() && status != Auto::Due && schedule::check_due(&config, plan, now) && engine::plan_lock(&config, &plan.name).is_ok() {
            found.check = Some(plan.name.clone());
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
        if let (Some(plan), false) = (found.due.and_then(|name| self.config.plan(&name).ok().cloned()), self.busy() && !self.checking()) {
            self.request_backup(ctx, plan, true);
        }
        // The weekly check is for when there is power to spare.
        if self.checking() && found.unplugged {
            gbackup_core::control::stop();
            self.check_tried.clear();
        }
        if let (Some(plan), false) = (found.check.and_then(|name| self.config.plan(&name).ok().cloned()), self.busy()) {
            if self.check_tried.get(&plan.name).is_none_or(|t| t.elapsed().as_secs() > 6 * 3600) {
                self.check_tried.insert(plan.name.clone(), Instant::now());
                self.check_by_itself(ctx, plan);
            }
        }
        self.say_overdue();
    }

    /// The weekly check. Only a fault in the backup itself is worth telling; a
    /// check that could not be made is tried again later.
    fn check_by_itself(&mut self, ctx: &egui::Context, plan: Plan) {
        self.start(ctx, &plan.name.clone(), CHECKING, move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            match engine::quick_check(&config, &plan, sink) {
                Ok(r) if !r.ok => Err(format!("Problems found: {}", [r.destination_problems, r.fast_restore_problems].concat().join("; "))),
                _ => Ok(String::new()),
            }
        });
        if let Some(run) = self.run.lock().ok().as_mut().and_then(|r| r.as_mut()) {
            run.automatic = true;
        }
    }

    /// Say so, once a day at most, when a scheduled backup has not succeeded for days.
    fn say_overdue(&mut self) {
        let overdue = schedule::overdue(&self.config, chrono::Utc::now().timestamp());
        for name in overdue {
            // One being made this moment is no news.
            if self.running_plan().as_deref() == Some(name.as_str()) {
                continue;
            }
            if self.overdue_notified.get(&name).is_none_or(|t| t.elapsed().as_secs() > 86_400) {
                self.overdue_notified.insert(name.clone(), Instant::now());
                self.notify(&tr("Backup is overdue"), &tf("\"{}\" has not been backed up for more than 3 days.", &[&name]));
            }
        }
    }

    /// Keep the system's daily check as the settings ask, away from the window's thread.
    pub(crate) fn keep_daily_check(&self) {
        let config = self.config.clone();
        std::thread::spawn(move || gbackup_core::daily::keep(&config));
    }

    /// Asked once, when there is a backup with a schedule. Nothing is put in place before the answer.
    pub(crate) fn ask_daily_check(&mut self, ctx: &egui::Context) {
        if !gbackup_core::daily::to_ask(&self.config) || !self.config.settings.reports_notice_seen || self.form.is_some() || self.confirm_quit || self.confirm_stop || self.ask_access.is_some() || self.pending_remove.is_some() || self.renaming.is_some() {
            return;
        }
        let mut answer = None;
        dialog(ctx, "daily-check", |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(ic(icon::SHIELD_CHECK, "A daily check on your backups")).size(18.0).strong());
            ui.add_space(6.0);
            ui.label(tr(DAILY_CHECK));
            ui.add_space(4.0);
            ui.label(RichText::new(tr("You can change this at any time in Settings.")).color(DIM).small());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if primary(ui, "Keep it on", true).clicked() {
                    answer = Some(true);
                }
                if ui.add(egui::Button::new(tr("Turn it off")).min_size(egui::vec2(120.0, 36.0))).clicked() {
                    answer = Some(false);
                }
            });
        });
        if answer.is_some() {
            self.config.settings.daily_check = answer;
            self.save_settings();
            // The first notification makes macOS ask whether GBackup may show any.
            // Better now, while the person is here, than in place of the warning.
            if answer == Some(true) {
                std::thread::spawn(|| say(&tr("A daily check on your backups"), &tr("You can change this at any time in Settings.")));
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

/// The daily check, run by the system's timer: no window. Says so when backups have stopped.
pub(crate) fn check_overdue(lock: &std::path::Path) {
    // At login GBackup itself may be starting too: let it go first.
    if std::env::var_os("GBACKUP_HOME").is_none() {
        std::thread::sleep(std::time::Duration::from_secs(120));
    }
    // GBackup is open: it says so itself. (Held for a moment only, so an opening GBackup is not turned away.)
    let open = gbackup_core::autostart::app_open(lock);
    let Ok(config) = Config::load() else { return };
    if open {
        return;
    }
    gbackup_core::daily::keep(&config);
    i18n::set(if config.settings.language.is_empty() { i18n::system_language() } else { &config.settings.language });
    for name in gbackup_core::daily::to_say(&config, chrono::Utc::now().timestamp()) {
        gbackup_core::logfile::write(&format!("[{name}] daily check: overdue, and GBackup is not open"));
        say(&tr("Backup is overdue"), &tf("\"{}\" has not been backed up for more than 3 days.", &[&name]));
    }
}

#[cfg(windows)]
const APP_ID: &str = "io.gworkshop.gbackup";

/// Tell Windows the name and icon for our notifications. Without it they come
/// from "Windows PowerShell"; with an unknown name they are not shown at all.
#[cfg(windows)]
fn known_to_windows() -> bool {
    use std::os::windows::process::CommandExt;
    let Ok(icon) = gbackup_core::config::home_dir().map(|d| d.join("icon.png")) else { return false };
    if std::fs::write(&icon, include_bytes!("../../../assets/icon-64.png")).is_err() {
        return false;
    }
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{APP_ID}");
    [("DisplayName", "GBackup".into()), ("IconUri", icon.to_string_lossy().into_owned())].iter().all(|(name, value): &(&str, String)| {
        let mut reg = std::process::Command::new("reg");
        reg.args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", value, "/f"]).creation_flags(0x0800_0000); // no console window
        reg.output().is_ok_and(|o| o.status.success())
    })
}

/// Show a notification and wait until it is delivered.
pub(crate) fn say(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    let _ = notify_rust::set_application("io.gworkshop.gbackup");
    let mut note = notify_rust::Notification::new();
    note.appname("GBackup").summary(title).body(body);
    #[cfg(target_os = "linux")]
    note.icon("gbackup");
    #[cfg(windows)]
    if known_to_windows() {
        note.app_id(APP_ID);
    }
    if let Err(e) = note.show() {
        gbackup_core::logfile::write(&format!("the notification could not be shown: {e}"));
    }
}
