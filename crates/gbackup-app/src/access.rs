// "Behold, I have set before thee an open door, and no man can shut it" Revelation 3:8 (KJV)
//! Getting the access a backup needs before it starts: the page in the
//! walkthrough, the question before a backup runs, and the notice that stays
//! on a backup's page until it is given.
//!
//! Only macOS has one switch for this (Full Disk Access), and a program may
//! not flip it or bring up a question for it: it can only open System
//! Settings at the right list. Windows and Linux have no such switch. There,
//! and for single folders on a Mac, chosen folders that may not be read are
//! named as soon as they are chosen.

use crate::*;
use gbackup_core::{access, install};

/// How long a question stands before the backup goes ahead without an answer.
/// A backup with some folders missing beats no backup because nobody was there.
const WAIT_SECS: u64 = 10 * 60;

/// A backup that is waiting for the person to give GBackup full access.
pub(crate) struct AskAccess {
    plan: Plan,
    automatic: bool,
    since: Instant,
}

/// What the person pressed under the steps.
#[derive(Clone, Copy, PartialEq)]
enum Pressed {
    Settings,
    Reopen,
}

/// Whether this backup would miss things because full access is off.
pub(crate) fn access_missing(plan: &Plan) -> bool {
    full_access() == Some(false) && access::full_access_missing(&plan.sources)
}

/// Why it is needed, the steps, and the buttons that help with them.
fn steps_ui(ui: &mut egui::Ui) -> Option<Pressed> {
    let mut pressed = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon::X_CIRCLE).size(18.0).color(WARN));
        ui.label(RichText::new(tr("Full Disk Access is off")).strong().color(WARN));
    });
    ui.label(tr("macOS keeps Photos, Mail, Messages, Safari and other apps' data closed until you allow GBackup to read them. Without it they are left out of your backup."));
    ui.add_space(8.0);
    for (n, step) in ["Open System Settings with the button below.", "Find GBackup in the list and switch it on. If it is not in the list, drag it in from Finder.", "Let macOS quit and reopen GBackup, or use the button here."].iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}", n + 1)).strong().color(ACCENT));
            ui.add(egui::Label::new(tr(step)).wrap());
        });
    }
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        if primary(ui, &ic(icon::LOCK_OPEN, "Open System Settings"), true).clicked() {
            pressed = Some(Pressed::Settings);
        }
        if ui.add(egui::Button::new(ic(icon::ARROW_CLOCKWISE, "I switched it on. Reopen GBackup")).min_size(egui::vec2(0.0, 36.0))).clicked() {
            pressed = Some(Pressed::Reopen);
        }
        if let Some(app) = install::target().and_then(|exe| install::bundle_of(&exe)) {
            if ui.add(egui::Button::new(ic(icon::FOLDER_OPEN, "Show GBackup in Finder")).min_size(egui::vec2(0.0, 36.0))).clicked() {
                let _ = std::process::Command::new("open").arg("-R").arg(app).spawn();
            }
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(tr("Your files are only ever read, never changed.")).color(DIM).small());
    pressed
}

/// One line that says where full access stands. Nothing where there is no such thing.
pub(crate) fn access_line(ui: &mut egui::Ui) {
    let (glyph, text, color) = match full_access() {
        Some(true) => (icon::CHECK_CIRCLE, "Full Disk Access is on", GOOD),
        Some(false) => (icon::X_CIRCLE, "Full Disk Access is off", WARN),
        None => return,
    };
    ui.label(RichText::new(ic(glyph, text)).color(color));
}

/// What to do about a folder that may not be read, on this system.
fn refused_help() -> &'static str {
    if cfg!(target_os = "macos") {
        "Allow GBackup in System Settings, Privacy & Security, or leave this folder out."
    } else {
        "It belongs to another user or to the system. Give your account permission to read it, or leave it out."
    }
}

/// Chosen folders that may not be read, looked up away from the window: on a
/// Mac the looking brings up macOS's own questions, now and not mid-backup.
#[derive(Default, Clone)]
pub(crate) struct RefusedCheck {
    asked: Vec<PathBuf>,
    found: Arc<Mutex<(Vec<PathBuf>, Vec<PathBuf>)>>,
}

impl RefusedCheck {
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, sources: &[PathBuf]) {
        if self.asked != sources {
            self.asked = sources.to_vec();
            let (found, ctx, sources) = (self.found.clone(), ui.ctx().clone(), sources.to_vec());
            std::thread::spawn(move || {
                let refused = access::ask_early(&sources);
                if let Ok(mut slot) = found.lock() {
                    *slot = (sources, refused);
                }
                ctx.request_repaint();
            });
        }
        let refused = self.found.lock().ok().filter(|f| f.0 == sources).map(|f| f.1.clone()).unwrap_or_default();
        if refused.is_empty() {
            return;
        }
        ui.add_space(6.0);
        card(ui, |ui| {
            ui.label(RichText::new(ic(icon::LOCK, "GBackup is not allowed to read:")).strong().color(WARN));
            for place in &refused {
                ui.label(place.display().to_string());
            }
            ui.label(RichText::new(tr(refused_help())).color(DIM));
        });
    }
}

/// The note that a backup was waiting when GBackup closed to pick up its new access.
fn note() -> Option<PathBuf> {
    gbackup_core::config::home_dir().ok().map(|d| d.join("access.pending"))
}

/// The backup to carry on with after reopening, if one was waiting within the last hour.
pub(crate) fn take_waiting_backup() -> Option<String> {
    let path = note()?;
    let fresh = path.metadata().and_then(|m| m.modified()).ok()?.elapsed().is_ok_and(|t| t.as_secs() < 3600);
    let name = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    name.filter(|n| fresh && !n.is_empty())
}

fn forget_waiting() {
    if let Some(path) = note() {
        let _ = std::fs::remove_file(path);
    }
}

impl App {
    fn access_pressed(&mut self, ctx: &egui::Context, pressed: Pressed, plan: Option<&str>) {
        // Both end in GBackup closing (macOS offers it too), so what was about to run is noted.
        if let (Some(path), Some(plan)) = (note(), plan) {
            let _ = std::fs::write(path, plan);
        }
        match pressed {
            Pressed::Settings => {
                gbackup_core::logfile::write("opened System Settings at Full Disk Access");
                open_full_access_settings();
            }
            Pressed::Reopen => {
                let Some(exe) = install::target() else { return };
                install::relaunch(&install::bundle_of(&exe).unwrap_or(exe));
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Every backup starts here. If it needs full access and does not have
    /// it, the person is asked first; otherwise it starts straight away.
    pub(crate) fn request_backup(&mut self, ctx: &egui::Context, plan: Plan, automatic: bool) {
        if self.ask_access.is_some() || self.busy() {
            return;
        }
        let asked_before = automatic && (self.access_asked || self.config.settings.without_full_access);
        if !access_missing(&plan) || asked_before {
            self.start_backup(ctx, plan, automatic);
            return;
        }
        gbackup_core::logfile::write(&format!("[{}] Full Disk Access is off: asking before the backup starts", plan.name));
        if automatic {
            self.access_asked = true;
            self.started_hidden = false;
            self.show_window(ctx);
            self.notify(&tr("GBackup needs your permission"), &tf("\"{}\" is waiting for Full Disk Access.", &[&plan.name]));
        }
        self.ask_access = Some(AskAccess { plan, automatic, since: Instant::now() });
        ctx.request_repaint();
    }

    /// Carries on once access is there, or when nobody answers. Runs with the window hidden too.
    pub(crate) fn watch_access(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask_access else { return };
        let given = full_access() == Some(true);
        if !given && ask.since.elapsed().as_secs() < WAIT_SECS {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            return;
        }
        gbackup_core::logfile::write(if given { "Full Disk Access is on" } else { "nobody answered about Full Disk Access: backing up without it" });
        self.go_on(ctx);
    }

    fn go_on(&mut self, ctx: &egui::Context) {
        forget_waiting();
        if let Some(ask) = self.ask_access.take() {
            self.start_backup(ctx, ask.plan, ask.automatic);
        }
    }

    /// The question before a backup.
    pub(crate) fn access_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.ask_access else { return };
        let (name, automatic) = (ask.plan.name.clone(), ask.automatic);
        let left = WAIT_SECS.saturating_sub(ask.since.elapsed().as_secs());
        let (mut pressed, mut without, mut cancel) = (None, false, false);
        dialog(ctx, "full-access", |ui| {
            ui.set_width(540.0);
            ui.label(RichText::new(tr("GBackup needs your permission first")).size(18.0).strong());
            ui.label(RichText::new(tf("Before \"{}\" is backed up", &[&name])).color(DIM));
            ui.add_space(8.0);
            pressed = steps_ui(ui);
            ui.add_space(10.0);
            ui.separator();
            ui.horizontal(|ui| {
                without = ui.button(tr("Back up without those folders")).clicked();
                // A scheduled one would only come straight back.
                if !automatic {
                    cancel = ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
                }
            });
            ui.label(RichText::new(tf("With no answer, the backup starts without them in {}.", &[&format!("{}:{:02}", left / 60, left % 60)])).color(DIM).small());
        });
        if let Some(pressed) = pressed {
            self.access_pressed(ctx, pressed, Some(&name));
        } else if without {
            self.config.settings.without_full_access = true;
            self.save_settings();
            self.go_on(ctx);
        } else if cancel {
            forget_waiting();
            self.ask_access = None;
        }
    }

    /// The walkthrough's first page on a Mac where full access is still off.
    /// True while it is what should be shown.
    pub(crate) fn access_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> bool {
        let waiting = self.form.as_ref().is_some_and(|f| f.step == 1 && !f.access_answered);
        if !waiting || full_access() != Some(false) {
            return false;
        }
        ui.heading(tr("First, let GBackup read your files"));
        ui.add_space(10.0);
        let mut pressed = None;
        card(ui, |ui| pressed = steps_ui(ui));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button(tr("Go on without it")).on_hover_text(tr("GBackup asks again before a backup that needs it.")).clicked() {
                if let Some(form) = self.form.as_mut() {
                    form.access_answered = true;
                }
            }
            if ui.button(tr("Cancel")).clicked() {
                self.form = None;
            }
        });
        if let Some(pressed) = pressed {
            self.access_pressed(ctx, pressed, None);
        }
        // Looks again by itself, so the page moves on once it is switched on.
        ctx.request_repaint_after(std::time::Duration::from_secs(2));
        true
    }

    /// The notice on a backup's own page, there until access is given.
    pub(crate) fn access_notice(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, plan: &Plan) {
        if !access_missing(plan) {
            return;
        }
        let mut pressed = None;
        card(ui, |ui| pressed = steps_ui(ui));
        ui.add_space(6.0);
        if let Some(pressed) = pressed {
            // Nothing is waiting to run, so nothing starts by itself on reopening.
            if pressed == Pressed::Reopen && self.busy() {
                self.toast = Some(("A backup is running. Reopen GBackup when it has finished, or stop it first.".into(), Instant::now()));
            } else {
                self.access_pressed(ctx, pressed, None);
            }
        }
    }

    /// Where it stands, in Settings.
    pub(crate) fn access_setting(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        access_line(ui);
        ui.label(RichText::new(tr("Lets GBackup back up Photos, Mail, Messages, Safari and other apps' data.")).color(DIM).small());
        ui.add_space(4.0);
        if ui.button(ic(icon::LOCK_OPEN, "Open System Settings")).clicked() {
            self.access_pressed(ctx, Pressed::Settings, None);
        }
    }
}
