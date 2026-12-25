use crate::*;

impl App {
    pub(crate) fn save_settings(&mut self) {
        // Re-read from disk first so plans changed by a running job are not overwritten.
        if let Ok(mut fresh) = Config::load() {
            fresh.settings = self.config.settings.clone();
            self.keep(fresh);
            self.tray_failed = false;
            self.keep_daily_check();
        }
    }

    pub(crate) fn report_bug(&mut self, ctx: &egui::Context) {
        ctx.copy_text(diagnostics());
        ctx.open_url(egui::OpenUrl::new_tab(SUPPORT_URL));
        self.toast = Some(("Details copied. Paste them into the report.".into(), Instant::now()));
    }

    /// Everything adjustable about the app itself, on its own page.
    pub(crate) fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let before = format!("{:?}", self.config.settings);
        let mac = cfg!(target_os = "macos");
        let mut close = false;
        ui.horizontal(|ui| {
            ui.heading(ic(icon::GEAR, "Settings"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Done")).clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(8.0);

        let section = |ui: &mut egui::Ui, title: &str| {
            ui.label(RichText::new(tr(title)).size(16.0).strong());
            ui.add_space(2.0);
        };
        let option = |ui: &mut egui::Ui, value: &mut bool, label: &str, help: &str| {
            ui.checkbox(value, tr(label));
            ui.indent(label, |ui| ui.label(RichText::new(tr(help)).color(DIM).small()));
            ui.add_space(4.0);
        };

        let mut new_language: Option<String> = None;
        card(ui, |ui| {
            section(ui, &ic(icon::GLOBE, "Language"));
            let chosen = self.config.settings.language.clone();
            let shown = if chosen.is_empty() {
                tr("Same as this computer")
            } else {
                i18n::LANGS.iter().find(|(c, _, _)| *c == chosen).map(|(_, n, _)| n.to_string()).unwrap_or(chosen.clone())
            };
            egui::ComboBox::from_id_salt("language").width(220.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_empty(), tr("Same as this computer")).clicked() {
                    new_language = Some(String::new());
                }
                for (code, name, _) in i18n::LANGS {
                    if ui.selectable_label(chosen == code, name).clicked() {
                        new_language = Some(code.to_string());
                    }
                }
            });
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::PAPER_PLANE_TILT, "Problem reports"));
            option(
                ui,
                &mut self.config.settings.problem_reports,
                "Send problem reports to the GBackup team",
                "When something goes wrong, GBackup sends the error's wording, its version and your system, so we can fix it. Never your files, file names, folder names, paths or passwords. Each report is also written to the log.",
            );
            ui.label(RichText::new(tr("Reports go only to the GBackup team. We share them with no one and never sell data.")).color(DIM).small());
            ui.add_space(4.0);
            if ui.button(ic(icon::SHIELD_CHECK, "Privacy policy")).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::report::PRIVACY_URL));
            }
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::ARROW_CIRCLE_UP, "Updates"));
            option(
                ui,
                &mut self.config.settings.check_updates,
                "Look for new versions",
                "GBackup asks GitHub for the number of the latest version. Nothing about you, this computer or your backups is sent.",
            );
            ui.add_space(4.0);
            option(
                ui,
                &mut self.config.settings.auto_update,
                "Install updates by themselves",
                "A newer version is downloaded, checked and put in place in the background. It is used the next time GBackup opens. Off: you press the button when you want it.",
            );
            ui.add_space(4.0);
            let found = self.update.lock().ok().is_some_and(|u| u.is_some());
            ui.horizontal(|ui| {
                let checking = self.update_checking.load(std::sync::atomic::Ordering::Relaxed);
                if ui.add_enabled(!checking, egui::Button::new(ic(icon::ARROWS_CLOCKWISE, "Check now"))).clicked() {
                    self.check_for_update(ctx);
                }
                if found {
                    ui.scope(|ui| {
                        ui.set_max_width(300.0);
                        self.update_button(ui, ctx);
                    });
                } else if checking {
                    ui.label(RichText::new(tr("Checking…")).color(DIM));
                } else if self.update_failed.load(std::sync::atomic::Ordering::Relaxed) {
                    ui.label(RichText::new(tr("Could not look for a newer version. Is the internet connection working?")).color(WARN));
                } else {
                    ui.label(RichText::new(tf("This is version {}.", &[env!("CARGO_PKG_VERSION")])).color(DIM));
                }
            });
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::ARROWS_CLOCKWISE, "Automatic backups"));
            option(
                ui,
                &mut self.config.settings.wait_on_low_battery,
                "Wait for power when the battery is low",
                "Scheduled backups hold off below 30% on battery and start when you plug in. Backups you start yourself always run.",
            );
            option(
                ui,
                &mut self.config.settings.keep_awake,
                "Keep the computer awake during a backup",
                "Only while a backup runs and the computer is plugged in. Closing the lid of a laptop still puts it to sleep.",
            );
            option(
                ui,
                &mut self.config.settings.auto_check,
                "Check the backup by itself",
                "Once a week, after a backup, GBackup looks whether everything is there and reads a part of it back. The Verify button reads all of it, which can take hours.",
            );
            option(
                ui,
                &mut self.config.settings.notify_on_problems,
                "Tell me when a backup fails",
                "A notification when an automatic backup fails, and once a day at most when one is more than three days overdue. Nothing for things that fix themselves, such as an unplugged drive.",
            );
            let mut daily = self.config.settings.daily_check == Some(true);
            let was = daily;
            if gbackup_core::daily::possible() {
                option(ui, &mut daily, "Check every day that backups still happen", DAILY_CHECK);
            }
            if daily != was {
                self.config.settings.daily_check = Some(daily);
            }
            ui.label(RichText::new(tr("How often each backup runs, and how much history it keeps, are set on the backup itself.")).color(DIM).small());
        });
        ui.add_space(6.0);
        if full_access().is_some() {
            card(ui, |ui| {
                section(ui, &ic(icon::LOCK_OPEN, "Access to your files"));
                self.access_setting(ui, ctx);
            });
            ui.add_space(6.0);
        }
        card(ui, |ui| {
            section(ui, &ic(icon::STACK, "Where GBackup shows up"));
            let mut at_login = self.at_login;
            let was = at_login;
            option(
                ui,
                &mut at_login,
                "Start GBackup when I log in",
                "So scheduled backups run without you opening the app. It starts quietly, with only its icon in the menu bar or system tray.",
            );
            if at_login != was {
                let result = gbackup_core::autostart::app_binary().ok_or_else(|| "The GBackup app could not be found.".to_string()).and_then(|app| gbackup_core::autostart::set(at_login, &app).map_err(|e| e.to_string()));
                if let Err(e) = result {
                    self.toast = Some((e, Instant::now()));
                }
                self.at_login = gbackup_core::autostart::enabled();
            }
            option(
                ui,
                &mut self.config.settings.menu_bar_icon,
                if mac { "Show in the menu bar" } else { "Show in the system tray" },
                "With this on, closing the window keeps GBackup running so scheduled backups still happen. The percentage shows there while a backup runs.",
            );
            // Only the Mac's Dock can show it.
            if mac {
            option(
                ui,
                &mut self.config.settings.dock_progress,
                "Show the percentage on the Dock icon",
                "A small number on the app's icon while a backup is running.",
            );
            }
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::LIFEBUOY, "Help and support"));
            ui.horizontal(|ui| {
                if ui.button(ic(icon::NOTEPAD, "Open the log")).on_hover_text(tr("A plain-text record of what GBackup did and what went wrong.")).clicked() {
                    open_log();
                }
                if ui.button(ic(icon::BUG, "Report a bug")).clicked() {
                    self.report_bug(ctx);
                }
                if ui.button(ic(icon::BOOK_OPEN, "Guides")).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab("https://gbackupapp.com/docs/"));
                }
            });
            ui.add_space(4.0);
            option(
                ui,
                &mut self.config.settings.show_donate,
                "Show the Donate link",
                "GBackup is free. The link sits at the bottom left; untick this to hide it.",
            );
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::INFO, "About"));
            ui.label(format!("GBackup {}", env!("CARGO_PKG_VERSION")));
            ui.label(RichText::new(tr("Backups are stored in the open restic format. Part of GWorkshop.")).color(DIM).small());
            if let Some(path) = gbackup_core::config::home_dir().ok() {
                ui.label(RichText::new(tf("Settings and logs are kept in {}", &[&path.display().to_string()])).color(DIM).small());
            }
        });

        if let Some(code) = new_language {
            self.config.settings.language = code.clone();
            i18n::set(if code.is_empty() { i18n::system_language() } else { &code });
            // Fonts depend on the language, and the menu bar menu is rebuilt in it.
            style(ctx);
            self.tray = None;
            self.tray_title.clear();
        }
        if format!("{:?}", self.config.settings) != before {
            self.save_settings();
        }
        if close {
            self.settings_open = false;
        }
    }
}
