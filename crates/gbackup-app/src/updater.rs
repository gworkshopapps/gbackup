//! A newer version: finding it, installing it, and the one button that
//! shows where that stands, used in the side column and in Settings.

use crate::*;
use gbackup_core::install;
use gbackup_core::update::Release;

/// How far along an update is.
#[derive(Clone)]
pub(crate) enum UpdateStep {
    /// Out, and not fetched yet.
    Found,
    /// Being fetched or installed; the words say which.
    Working(String),
    /// In place: opening what is at this path runs the new version.
    Ready(PathBuf),
    /// Could not be installed by GBackup itself; the download page still works.
    Failed(String),
}

#[derive(Clone)]
pub(crate) struct Update {
    pub(crate) release: Release,
    pub(crate) step: UpdateStep,
}

/// How often a GBackup that stays open looks again.
const LOOK_EVERY_SECS: u64 = 6 * 3600;

impl App {
    /// Ask, off the interface thread, whether a newer version is out. With
    /// "install updates by themselves" on, it is fetched and put in place too.
    pub(crate) fn check_for_update(&mut self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering;
        self.update_looked = Some(Instant::now());
        if self.update_checking.swap(true, Ordering::Relaxed) {
            return;
        }
        let (slot, flag, failed, ctx) = (self.update.clone(), self.update_checking.clone(), self.update_failed.clone(), ctx.clone());
        let by_itself = self.config.settings.auto_update;
        std::thread::spawn(move || {
            let looked = gbackup_core::update::look();
            failed.store(looked.is_err(), Ordering::Relaxed);
            let found = looked.ok().flatten();
            let mut start = false;
            if let (Some(release), Ok(mut s)) = (found, slot.lock()) {
                // Something already under way, or done, for this version is left as it is.
                let same = s.as_ref().is_some_and(|u| u.release.version == release.version && !matches!(u.step, UpdateStep::Found));
                if !same {
                    *s = Some(Update { release, step: UpdateStep::Found });
                    start = by_itself;
                }
            }
            flag.store(false, Ordering::Relaxed);
            ctx.request_repaint();
            if start {
                install_found(&slot, &ctx);
            }
        });
    }

    /// Look again now and then while GBackup stays open.
    pub(crate) fn look_for_updates(&mut self, ctx: &egui::Context) {
        if self.config.settings.check_updates && self.update_looked.is_none_or(|t| t.elapsed().as_secs() >= LOOK_EVERY_SECS) {
            self.check_for_update(ctx);
        }
    }

    // "Watch therefore: for ye know not what hour your Lord doth come." Matthew 24:42 (KJV)
    /// An urgent update also says so by itself, once per run; for any other the
    /// button in the side column is enough. Held back while something else is asked.
    pub(crate) fn update_notice(&mut self, ctx: &egui::Context) {
        let Some(update) = self.update.lock().ok().and_then(|u| u.clone()) else { return };
        let version = update.release.version.clone();
        if !update.release.urgent || self.update_told.as_deref() == Some(version.as_str()) || gbackup_core::daily::to_ask(&self.config) || self.confirm_quit || self.ask_access.is_some() || self.pending_remove.is_some() || self.renaming.is_some() {
            return;
        }
        let mut close = false;
        dialog(ctx, "update-out", |ui| {
            ui.set_width(420.0);
            close = dialog_x(ui);
            ui.label(RichText::new(ic(icon::ARROW_CIRCLE_UP, "A newer GBackup is out")).size(18.0).strong());
            ui.add_space(6.0);
            ui.label(RichText::new(tf("Version {} is ready. You have version {}.", &[&version, env!("CARGO_PKG_VERSION")])).color(DIM));
            ui.label(tr("This update fixes something important. Please install it soon."));
            if self.busy() {
                ui.label(RichText::new(tr("A backup is running. Updating waits until it has finished; nothing is interrupted.")).color(DIM));
            }
            ui.add_space(14.0);
            self.update_problem(ui);
            // One row: "Later" as wide as it needs, the update button the rest, so
            // the longest translations fit.
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close |= ui.add(egui::Button::new(tr("Later")).corner_radius(8).min_size(egui::vec2(110.0, 34.0))).clicked();
                self.update_press(ui, ctx);
            });
        });
        // Pressing the update button also puts the notice away: the side column shows how it goes.
        let moved_on = self.update.lock().ok().and_then(|u| u.as_ref().map(|u| !matches!(u.step, UpdateStep::Found | UpdateStep::Failed(_)) && matches!(update.step, UpdateStep::Found))).unwrap_or(false);
        if close || moved_on {
            self.update_told = Some(version);
        }
    }

    /// The button was pressed and the new version is in place: open it. While a
    /// backup runs or something is being filled in, the button stays instead.
    pub(crate) fn finish_update(&mut self, ctx: &egui::Context) {
        if !self.update_wanted {
            return;
        }
        let step = self.update.lock().ok().and_then(|u| u.as_ref().map(|u| u.step.clone()));
        if matches!(step, Some(UpdateStep::Found | UpdateStep::Working(_))) {
            return;
        }
        self.update_wanted = false;
        if let Some(UpdateStep::Ready(place)) = step {
            if (!self.busy() || self.checking()) && self.form.is_none() && self.connect.is_none() && self.filter_edit.is_none() {
                self.restart_into(&place, ctx);
            }
        }
    }

    fn restart_into(&mut self, place: &std::path::Path, ctx: &egui::Context) {
        install::relaunch(place);
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The update button, as wide as the room it is given. Nothing is drawn
    /// when this is the newest version.
    pub(crate) fn update_button(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.update_problem(ui);
        self.update_press(ui, ctx);
    }

    /// Why the update could not be installed, when it could not.
    fn update_problem(&self, ui: &mut egui::Ui) {
        if let Some(UpdateStep::Failed(why)) = self.update.lock().ok().and_then(|u| u.as_ref().map(|u| u.step.clone())) {
            ui.label(RichText::new(tf("The update could not be installed: {}", &[&tr(why)])).size(11.0).color(WARN));
        }
    }

    fn update_press(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(update) = self.update.lock().ok().and_then(|u| u.clone()) else { return };
        let version = update.release.version.clone();
        // Exactly as wide as its room; wording too long for it is cut short, never spilled.
        let wide = egui::vec2(ui.available_width(), 34.0);
        let button = |text: String| egui::Button::new(RichText::new(text).size(12.5).strong().color(Color32::BLACK)).fill(ACCENT).corner_radius(8).min_size(wide).wrap_mode(egui::TextWrapMode::Truncate);
        match update.step {
            UpdateStep::Found | UpdateStep::Failed(_) => {
                if ui.add(button(ic(icon::ARROW_CIRCLE_UP, &tf("Update to version {}", &[&version])))).clicked() {
                    let here = install::target().filter(|exe| install::can_install(exe));
                    if here.is_some() && matches!(update.step, UpdateStep::Found) {
                        self.update_wanted = true;
                        let (slot, ctx) = (self.update.clone(), ctx.clone());
                        std::thread::spawn(move || install_found(&slot, &ctx));
                    } else {
                        // Looked after by the system's installer, or our own try failed.
                        ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::update::DOWNLOAD_URL));
                    }
                }
            }
            UpdateStep::Working(words) => {
                ui.add_enabled(false, button(tr(&words)));
            }
            UpdateStep::Ready(place) => {
                if ui.add(button(ic(icon::ARROW_CLOCKWISE, "Restart to update"))).on_hover_text(tf("Version {} is in place and is used the next time GBackup opens.", &[&version])).clicked() {
                    // Never out from under a running job.
                    if self.busy() && !self.checking() && !gbackup_core::control::stopping() {
                        self.toast = Some(("A backup is running. Restart when it has finished, or stop it first.".into(), Instant::now()));
                    } else {
                        self.restart_into(&place, ctx);
                    }
                }
            }
        }
    }
}

/// Fetch and install the release in `slot`, keeping its step up to date.
fn install_found(slot: &Arc<Mutex<Option<Update>>>, ctx: &egui::Context) {
    let set = |step: UpdateStep| {
        if let Ok(mut s) = slot.lock() {
            if let Some(u) = s.as_mut() {
                u.step = step;
            }
        }
        ctx.request_repaint();
    };
    let release = {
        let Ok(mut s) = slot.lock() else { return };
        let Some(u) = s.as_mut() else { return };
        // One at a time.
        if !matches!(u.step, UpdateStep::Found) {
            return;
        }
        u.step = UpdateStep::Working("Checking the download".into());
        u.release.clone()
    };
    let Some(exe) = install::target().filter(|exe| install::can_install(exe)) else {
        // Not ours to replace: the button leads to the download page.
        set(UpdateStep::Found);
        return;
    };
    match install::install(&release, &exe, &|words| set(UpdateStep::Working(words))) {
        Ok(place) => set(UpdateStep::Ready(place)),
        Err(why) => set(UpdateStep::Failed(why)),
    }
}
