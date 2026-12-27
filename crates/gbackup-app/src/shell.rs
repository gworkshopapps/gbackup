use crate::*;

impl eframe::App for App {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // The system kept the mouse during a drag out of the window: say that it was let go.
        if access_mac::drag_ended() {
            input.events.push(egui::Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
            input.events.push(egui::Event::PointerGone);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Once, when the app opens: is there a newer version?
        if !self.update_asked {
            self.update_asked = true;
            self.keep_daily_check();
            // Moved since it was set to start at login? A test's copy never touches that.
            if std::env::var_os("GBACKUP_HOME").is_none() {
                std::thread::spawn(gbackup_core::autostart::repair);
            }
            if self.config.settings.check_updates {
                self.check_for_update(ctx);
            }
        }
        // Here and not in `ui`, which is not called while the window is closed to the menu bar.
        self.finish_job(ctx);
        self.background(ctx);
        self.log_opening(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(problem) = &self.settings_problem {
            // Nothing else is on show, so nothing can be saved over the file.
            egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(24)).show(ui, |ui| {
                card(ui, |ui| {
                    ui.label(RichText::new(ic(icon::WARNING, "GBackup cannot read its settings")).size(18.0).strong().color(BAD));
                    ui.label(tr("Nothing has been changed, and your backups and their passwords are untouched. Until the file below is put right, GBackup shows no backups and runs none. Correct the file, or move it away to start with empty settings, then open GBackup again."));
                    ui.add_space(4.0);
                    ui.label(RichText::new(problem).monospace().small());
                    ui.add_space(4.0);
                    if let (true, Ok(dir)) = (ui.button(ic(icon::FOLDER_OPEN, "Show the file")).clicked(), gbackup_core::config::home_dir()) {
                        open_in_system(&dir);
                    }
                });
            });
            return;
        }
        if let Some(name) = self.autobrowse.take() {
            if let Ok(plan) = self.config.plan(&name).cloned() {
                self.selected = Some(name);
                self.browser = Some(Browser {
                    plan,
                    snapshot: "latest".into(),
                    time_unix: 0,
                    query: String::new(),
                    data: Arc::new(Mutex::new(BrowseData::default())),
                });
                self.browse_load(&ctx, None);
            }
        }
        if let Some(name) = self.autostart.take() {
            if let Ok(plan) = self.config.plan(&name).cloned() {
                self.selected = Some(name);
                self.request_backup(&ctx, plan, false);
            }
        }

        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        // Shown once, before any report can be sent: what is sent, and the switch.
        if !self.config.settings.reports_notice_seen {
            // Some(true) = send, Some(false) = opted out. Both are plain buttons of the same weight.
            let mut answer: Option<bool> = None;
            egui::Window::new(RichText::new(tr("Problem reports")).strong())
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(dialog_frame(&ctx))
                .show(&ctx, |ui| {
                    ui.set_width(520.0);
                    ui.add_space(4.0);
                    ui.label(tr("To make GBackup better, it sends a short report to the GBackup team when something goes wrong: the error's wording, the app's version and your system."));
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("Never your files, file names, folder names, paths or passwords. Reports are kept for 30 days.")).color(DIM));
                    ui.label(RichText::new(tr("Reports go only to the GBackup team. We share them with no one and never sell data.")).color(DIM));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if primary(ui, "Yes, send problem reports", true).clicked() {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(ic(icon::PROHIBIT, "No, don't send")).min_size(egui::vec2(140.0, 36.0))).clicked() {
                            answer = Some(false);
                        }
                        if ui.add(egui::Button::new(ic(icon::SHIELD_CHECK, "Privacy policy")).min_size(egui::vec2(0.0, 36.0))).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::report::PRIVACY_URL));
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("You can change this at any time in Settings.")).color(DIM).small());
                });
            if let Some(send) = answer {
                self.config.settings.problem_reports = send;
                self.config.settings.reports_notice_seen = true;
                self.save_settings();
            }
        }

        if self.config.settings.reports_notice_seen {
            self.access_dialog(&ctx);
        }
        self.access_help(&ctx);
        self.skipped_dialog(&ctx);
        self.finish_update(&ctx);
        self.ask_daily_check(&ctx);
        self.update_notice(&ctx);

        // Quit in the middle of a job: asked once, then done.
        if self.confirm_quit {
            let mut answer: Option<bool> = None;
            // Only a backup carries on by itself the next time.
            let kind = self.run.lock().ok().and_then(|r| r.as_ref().map(|r| r.kind)).unwrap_or_default();
            let (title, text) = match kind {
                "Restoring" => ("A restore is running", "Quit anyway? The files in the folder you chose are then not complete, and the restore has to be started again."),
                "Backing up" | "Setting up" => ("A backup is running", "Quit anyway? Nothing already sent is lost, and the backup carries on the next time GBackup opens."),
                _ => ("GBackup is still working", "Quit anyway? What it is doing now is cut off and has to be started again."),
            };
            dialog(&ctx, "quit-while-busy", |ui| {
                ui.set_width(440.0);
                ui.label(RichText::new(tr(title)).size(18.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(tr(text)).color(DIM));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    // The safe answer is the one that stands out.
                    if primary(ui, "Keep running", true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(false);
                    }
                    if ui.add(egui::Button::new(tr("Quit GBackup")).min_size(egui::vec2(120.0, 36.0))).clicked() {
                        answer = Some(true);
                    }
                });
            });
            match answer {
                Some(true) => {
                    self.confirm_quit = false;
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(false) => self.confirm_quit = false,
                None if !self.busy() || self.checking() => self.confirm_quit = false,
                None => {}
            }
        }

        // Quit with backups scheduled: they run only while GBackup is open.
        if self.confirm_stop {
            let mut answer: Option<bool> = None;
            let (mut login, was) = (self.at_login, self.at_login);
            let icon_there = self.config.settings.menu_bar_icon && !self.tray_failed;
            let planned: Vec<String> = self.config.plans.iter().filter(|p| p.schedule != Schedule::Off).map(|p| format!("{}:  {}", p.name, schedule_text(p.schedule))).collect();
            dialog(&ctx, "quit-with-schedule", |ui| {
                ui.set_width(480.0);
                ui.label(RichText::new(ic(icon::WARNING, "Your scheduled backups will stop")).size(18.0).strong().color(WARN));
                ui.add_space(4.0);
                ui.label(tr("While GBackup is not running, these do not run either:"));
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    for line in &planned {
                        ui.label(RichText::new(line).strong());
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(tr(if icon_there { "Keep it running, and the window closes while GBackup goes on quietly behind its icon." } else { "Keep it running, and GBackup stays open out of the way." })).color(DIM));
                ui.add_space(8.0);
                ui.checkbox(&mut login, tr("Start GBackup when I log in"));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if primary(ui, "Keep running", true).clicked() {
                        answer = Some(false);
                    }
                    if ui.add(egui::Button::new(tr("Quit and stop the backups")).min_size(egui::vec2(120.0, 36.0))).clicked() {
                        answer = Some(true);
                    }
                    if ui.add(egui::Button::new(tr("Cancel")).min_size(egui::vec2(100.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.confirm_stop = false;
                    }
                });
            });
            if login != was {
                self.start_at_login(login);
            }
            match answer {
                Some(true) => {
                    self.confirm_stop = false;
                    self.quitting = true;
                    gbackup_core::logfile::write("quit by the person, with backups scheduled");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Some(false) => {
                    self.confirm_stop = false;
                    ctx.send_viewport_cmd(if self.tray.is_some() { egui::ViewportCommand::Visible(false) } else { egui::ViewportCommand::Minimized(true) });
                }
                None => {}
            }
        }

        // Rename a backup.
        if let Some((old, mut text, mut problem)) = self.renaming.clone() {
            let mut answer: Option<bool> = None;
            // A modal: nothing behind it can be pressed until it is answered.
            dialog(&ctx, "rename-backup", |ui| {
                    ui.set_width(420.0);
                    ui.label(RichText::new(tr("Rename this backup")).size(18.0).strong());
                    ui.add_space(4.0);
                    let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY));
                    if field.changed() {
                        // Names are letters, numbers, dashes and underscores: a space becomes a dash.
                        text = text.chars().map(|c| if c == ' ' { '-' } else { c }).filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
                        problem = None;
                    }
                    field.request_focus();
                    ui.label(RichText::new(tr("Letters, numbers and dashes. Everything already backed up stays with it.")).color(DIM).small());
                    if let Some(p) = &problem {
                        ui.label(RichText::new(tr(p)).color(BAD));
                    }
                    ui.add_space(10.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if primary(ui, "Rename", !text.is_empty() && text != old).clicked() || (enter && !text.is_empty() && text != old) {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(tr("Cancel")).min_size(egui::vec2(100.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            answer = Some(false);
                        }
                    });
                });
            self.renaming = Some((old.clone(), text.clone(), problem));
            match answer {
                Some(false) => self.renaming = None,
                // The running job works under the old name, so the rename waits for it.
                Some(true) if self.running_plan().as_deref() == Some(old.as_str()) => {
                    self.renaming = Some((old, text, Some("This backup is running. It can be renamed as soon as it has finished or been stopped.".into())));
                }
                Some(true) => match Config::load().map_err(|e| e.to_string()).and_then(|mut fresh| engine::rename_plan(&mut fresh, &old, &text).map(|()| fresh).map_err(|e| e.to_string())) {
                    Ok(fresh) => {
                        self.config = fresh;
                        if self.selected.as_deref() == Some(old.as_str()) {
                            self.selected = Some(text.clone());
                        }
                        if let Ok(mut info) = self.info.lock() {
                            if let Some(i) = info.remove(&old) {
                                info.insert(text.clone(), i);
                            }
                        }
                        // What was open or waiting under the old name.
                        self.browser = None;
                        self.filter_edit = None;
                        self.revealed = None;
                        self.after_check = None;
                        self.renaming = None;
                    }
                    Err(e) => self.renaming = Some((old, text, Some(e))),
                },
                None => {}
            }
        }

        // Another address for a backup's network share.
        if let Some((name, mut text, mut problem)) = self.adding_share.clone() {
            let mut answer: Option<bool> = None;
            dialog(&ctx, "add-share-address", |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new(tr("Add a network address")).size(18.0).strong());
                ui.add_space(4.0);
                let field = ui.add(egui::TextEdit::singleline(&mut text).hint_text("smb://192.168.0.2/Backups").desired_width(f32::INFINITY));
                if field.changed() {
                    problem = None;
                }
                field.request_focus();
                ui.label(RichText::new(tr("Another address for the same shared folder, such as the one it has at home and the one it has over a VPN.")).color(DIM).small());
                if let Some(p) = &problem {
                    ui.label(RichText::new(tr(p)).color(BAD));
                }
                ui.add_space(10.0);
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if primary(ui, "Add", !text.trim().is_empty()).clicked() || (enter && !text.trim().is_empty()) {
                        answer = Some(true);
                    }
                    if ui.add(egui::Button::new(tr("Cancel")).min_size(egui::vec2(100.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(false);
                    }
                });
            });
            self.adding_share = Some((name.clone(), text.clone(), problem));
            match answer {
                Some(false) => self.adding_share = None,
                Some(true) => {
                    // "192.168.0.2/Backups" is taken as an smb address.
                    let typed = text.trim();
                    let address = if typed.contains("://") { typed.to_string() } else { format!("smb://{}", typed.trim_start_matches('/')) };
                    if !gbackup_core::share::valid(&address) {
                        self.adding_share = Some((name, text, Some("That is not a share address. It looks like smb://192.168.0.2/Backups".into())));
                    } else {
                        self.change_share(&name, |plan| plan.add_share_address(&address));
                        self.adding_share = None;
                        if cfg!(target_os = "macos") {
                            self.try_share(&ctx, &name, &address);
                        }
                    }
                }
                None => {}
            }
        }

        // "Are you sure?" before a backup is taken off the list.
        if let Some(name) = self.pending_remove.clone() {
            let mut answer: Option<bool> = None;
            let working = self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.plan == name && r.outcome.is_none())).unwrap_or(false);
            let plan = self.config.plans.iter().find(|p| p.name == name).cloned();
            // Only a folder on a drive or share can be deleted from here, and only
            // when it holds a backup and nothing else.
            let folder = plan.as_ref().map(|p| PathBuf::from(&p.destination)).filter(|p| p.is_absolute());
            // Looked up away from the window's thread: a drive or share that has gone can hold the answer for a minute.
            if self.remove_probe.as_ref().is_none_or(|(n, _)| n != &name) {
                let slot = Arc::new(Mutex::new(None));
                self.remove_probe = Some((name.clone(), slot.clone()));
                let (config, name, folder, fast, ctx) = (self.config.clone(), name.clone(), folder.clone(), plan.as_ref().and_then(|p| p.fast_restore.clone()), ctx.clone());
                std::thread::spawn(move || {
                    let ours = |f: &PathBuf| engine::holds_only_a_backup(f) && !engine::shared_with_another(&config, &name, f);
                    let answer = (folder.as_ref().is_some_and(ours), fast.filter(ours));
                    if let Ok(mut s) = slot.lock() {
                        *s = Some(answer);
                    }
                    ctx.request_repaint();
                });
            }
            let probe = self.remove_probe.as_ref().and_then(|(_, s)| s.lock().ok().and_then(|s| s.clone()));
            let looking = probe.is_none();
            let (deletable, fast) = probe.unwrap_or((false, None));
            let points = self.info.lock().ok().and_then(|m| m.get(&name).and_then(|i| i.snapshots.as_ref().ok().map(|s| s.len())));
            let mut delete = self.remove_files && deletable;
            dialog(&ctx, "remove-backup", |ui| {
                    ui.set_width(520.0);
                    ui.label(RichText::new(tr("Are you sure?")).size(18.0).strong());
                    // An empty tick box must still be seen against the dark panel.
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, DIM);
                    ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_rgb(38, 43, 54);
                    ui.add_space(4.0);
                    ui.label(tf("Remove \"{}\" from GBackup?", &[&name]));
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("It will no longer run. Your own files on this computer are never touched.")).color(DIM));
                    ui.add_space(8.0);
                    match (&folder, deletable) {
                        (Some(f), true) => {
                            ui.checkbox(&mut delete, tr("Also delete the backed-up files"));
                            if delete {
                                ui.add_space(4.0);
                                ui.label(RichText::new(tr("This will be deleted for good:")).color(BAD).strong());
                                ui.label(RichText::new(f.display().to_string()).monospace());
                                if let Some(n) = points {
                                    ui.label(RichText::new(tf("{} points in time, every version of every file in this backup.", &[&n.to_string()])).color(BAD));
                                }
                                if let Some(fr) = &fast {
                                    ui.label(RichText::new(tr("And its fast-restore copy:")).color(BAD));
                                    ui.label(RichText::new(fr.display().to_string()).monospace());
                                }
                                ui.label(RichText::new(tr("This cannot be undone. Nothing can be restored from this backup afterwards.")).color(BAD));
                            } else {
                                ui.label(RichText::new(tr("Left unticked, the backed-up files stay where they are and you can bring the backup back later with \"I already have a backup\".")).color(DIM).small());
                            }
                        }
                        (Some(f), false) if looking => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(f.display().to_string()).monospace());
                            });
                        }
                        (Some(f), false) => {
                            ui.label(RichText::new(tr("The backed-up files stay where they are:")).color(DIM));
                            ui.label(RichText::new(f.display().to_string()).monospace());
                            ui.label(RichText::new(tr("That folder cannot be reached right now or holds other files too, so GBackup will not delete it.")).color(DIM).small());
                        }
                        (None, _) => {
                            ui.label(RichText::new(tr("The backed-up files stay at the destination. Delete them there if you no longer want them.")).color(DIM));
                        }
                    }
                    if working {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr("This backup is working right now. Wait for it to finish first.")).color(WARN));
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let yes = if delete {
                            egui::Button::new(RichText::new(ic(icon::TRASH, "Remove it and delete the backed-up files")).color(Color32::WHITE)).fill(Color32::from_rgb(170, 44, 44))
                        } else {
                            egui::Button::new(ic(icon::TRASH, "Yes, remove it"))
                        };
                        if ui.add_enabled(!working, yes.min_size(egui::vec2(140.0, 36.0))).clicked() {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(tr("No, keep it")).min_size(egui::vec2(140.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            answer = Some(false);
                        }
                    });
                });
            self.remove_files = delete;
            if let Some(yes) = answer {
                self.pending_remove = None;
                self.remove_files = false;
                self.remove_probe = None;
                if let (true, true, Some(plan)) = (yes, delete, plan.clone()) {
                    // A job like any other: seen while it runs, asked about before
                    // quitting, and the backup stays on the list if it goes wrong.
                    let targets: Vec<PathBuf> = fast.iter().chain(folder.iter()).cloned().collect();
                    self.selected = Some(name.clone());
                    self.start(&ctx, &name.clone(), DELETING, move |_sink| {
                        let mut config = Config::load().map_err(|e| e.to_string())?;
                        let _lock = engine::plan_lock(&config, &name).map_err(|e| e.to_string())?;
                        let password = secrets::get_password(&name).ok();
                        for t in &targets {
                            // Checked again at the moment of deleting. The copy on this computer may be gone already.
                            engine::delete_backup(&config, &plan, t, password.as_deref()).map_err(|e| e.to_string())?;
                        }
                        config.remove_plan(&name).and_then(|_| config.save()).map_err(|e| e.to_string())?;
                        let _ = secrets::delete_password(&name);
                        Ok(String::new())
                    });
                } else if yes {
                    // Nothing else may be working on it while it goes.
                    let lock = engine::plan_lock(&self.config, &name);
                    if let (Ok(_lock), Ok(mut fresh)) = (&lock, Config::load()) {
                        if fresh.remove_plan(&name).is_ok() && self.keep(fresh) && self.selected.as_deref() == Some(name.as_str()) {
                            self.selected = self.config.plans.first().map(|p| p.name.clone());
                            self.browser = None;
                            self.filter_edit = None;
                            self.revealed = None;
                        }
                    } else {
                        self.toast = Some(("This backup is working right now. Wait for it to finish first.".into(), Instant::now()));
                    }
                }
            }
        }

        #[cfg(not(target_os = "macos"))]
        self.menu_bar_ui(ui, &ctx);

        egui::Panel::left("plans")
            .exact_size(230.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(14))
            .show(ui, |ui| self.sidebar(ui, &ctx));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(24))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    if self.settings_open {
                        self.settings_ui(ui, &ctx);
                    } else if self.connect.is_some() {
                        self.connect_ui(ui, &ctx);
                    } else if self.form.is_some() {
                        self.form_ui(ui, &ctx);
                    } else if self.browser.is_some() {
                        self.browser_ui(ui, &ctx);
                    } else if self.filter_edit.is_some() {
                        self.filter_edit_ui(ui);
                    } else if let Some(plan) = self.selected.clone().and_then(|n| self.config.plan(&n).ok().cloned()) {
                        self.plan_ui(ui, &ctx, plan);
                    } else {
                        ui.add_space(120.0);
                        ui.vertical_centered(|ui| {
                            ui.heading(tr("Nothing is being backed up yet"));
                            ui.label(RichText::new(tr("Pick the folders you care about and where to keep the copy.")).color(DIM));
                            ui.add_space(12.0);
                            if primary(ui, "Set up a backup", true).clicked() {
                                self.run_cmd(&ctx, Cmd::NewBackup);
                            }
                        });
                    }
                });
            });
    }
}

impl App {
    /// A job that has just ended: say what must be said, and refresh what is on screen.
    fn finish_job(&mut self, ctx: &egui::Context) {
        // A run just finished: refresh what is on screen.
        let finished = self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.outcome.is_some())).unwrap_or(false);
        if finished && !self.handled_finish {
            self.handled_finish = true;
            let failed = self.run.lock().ok().and_then(|r| {
                r.as_ref().filter(|r| r.automatic).and_then(|r| match &r.outcome {
                    Some(Err(e)) if e != STOPPED => Some((r.plan.clone(), e.clone())),
                    _ => None,
                })
            });
            if let Some((plan, error)) = failed {
                // Said once per failure, not every time the same thing fails again.
                if self.told.get(&plan) != Some(&error) && !error.contains("already being worked on") {
                    let checked = error.starts_with("Problems found");
                    self.notify(&tr(if checked { "The backup has a problem" } else { "Backup did not finish" }), &format!("\"{plan}\": {}", tr(&error)));
                    self.told.insert(plan, error);
                }
            }
            // A weekly check that went well says so in the page's own words.
            if let Ok(mut r) = self.run.lock() {
                if r.as_ref().is_some_and(|r| r.kind == CHECKING && matches!(&r.outcome, Some(o) if o.as_ref().err().is_none_or(|e| e == STOPPED))) {
                    *r = None;
                }
            }
            // One that cannot be read just now leaves what is known in place.
            if let Ok(fresh) = Config::load() {
                self.config = fresh;
            }
            if let (Some((plan, automatic)), false) = (self.after_check.take(), self.busy()) {
                self.request_backup(ctx, plan, automatic);
            }
            let ended = self.run.lock().ok().and_then(|r| r.as_ref().map(|r| (r.plan.clone(), r.automatic, r.kind, r.outcome.clone())));
            if let Some((name, automatic, kind, outcome)) = ended {
                if matches!(outcome, Some(Ok(_))) {
                    self.told.remove(&name);
                }
                if self.config.plan(&name).is_ok() {
                    self.setting_up = None;
                    // A job the person started shows its result; one that ran by
                    // itself does not pull them away from what they are reading.
                    if !automatic || self.selected.is_none() {
                        self.selected = Some(name.clone());
                    }
                    self.load_info(&name, ctx);
                } else if kind == DELETING {
                    self.selected = self.config.plans.first().map(|p| p.name.clone());
                    self.toast = Some(("The backup and its files were deleted.".into(), Instant::now()));
                    if let Ok(mut run) = self.run.lock() {
                        *run = None;
                    }
                } else if kind == "Setting up" && matches!(outcome, Some(Ok(_))) {
                    // Connected to an existing backup, which keeps its own name.
                    self.setting_up = None;
                    if let Some(newest) = self.config.plans.last().map(|p| p.name.clone()) {
                        self.selected = Some(newest.clone());
                        self.load_info(&newest, ctx);
                    }
                } else if kind == "Setting up" {
                    // Setting up failed: back to the walkthrough with every answer
                    // still there and the reason on show.
                    if let (Some(mut form), Some(Err(e))) = (self.setting_up.take(), outcome) {
                        form.error = Some(e);
                        self.form = Some(form);
                        if let Ok(mut run) = self.run.lock() {
                            *run = None;
                        }
                    }
                }
            }
        }
    }
}
