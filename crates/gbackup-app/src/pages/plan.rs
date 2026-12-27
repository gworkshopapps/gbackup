use crate::*;
use super::browser::{permissions_note, renamed_note};

impl App {
    /// Read everything stored back, and say what was found.
    fn verify(&mut self, ctx: &egui::Context, plan: &Plan) {
        let p = plan.clone();
        self.start(ctx, &plan.name, "Verifying", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::check(&config, &p, true, sink).map_err(|e| e.to_string())?;
            if r.ok {
                Ok(tr("Verified. Every stored byte was read back and is intact."))
            } else {
                Err(format!("Problems found: {}", [r.destination_problems, r.fast_restore_problems].concat().join("; ")))
            }
        });
    }

    pub(crate) fn plan_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, plan: Plan) {
        let state = self.config.state(&plan.name);
        let (_, color) = health(&self.config, &plan);
        let busy = self.busy();

        // The name and the buttons share a line; the status has one of its own, so
        // in a narrow window nothing lies over anything else.
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Start, or Pause and Stop while it runs: always in the same place.
                let job = self.job_state(&plan.name);
                if matches!(job, JobState::Idle { can_start: false } | JobState::Stopping) {
                    act_button(ui, JobAct::Start, false);
                } else if let Some(act) = job_buttons(ui, job) {
                    self.job_act(ctx, &plan, act);
                }
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::SHIELD_CHECK, "Verify")).min_size(egui::vec2(0.0, 36.0)))
                    .on_hover_text(tr("Read the backup back and confirm every stored byte is intact"))
                    .clicked()
                {
                    self.verify(ctx, &plan);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(&plan.name).heading()).truncate());
                });
            });
        });
        // Status, when, next: before anything else.
        let running = self.run.lock().ok().is_some_and(|r| r.as_ref().is_some_and(|r| r.plan == plan.name && r.kind == "Backing up" && r.outcome.is_none()));
        let facts = glance(&state, plan.schedule, self.auto.get(&plan.name), running, chrono::Utc::now().timestamp());
        ui.add_space(6.0);
        glance_ui(ui, &facts);
        // Why it failed, right here. (While its own card below still tells it, once is enough.)
        let told_below = self.run.lock().ok().is_some_and(|r| r.as_ref().is_some_and(|r| r.plan == plan.name && matches!(r.outcome, Some(Err(_)))));
        if let (Some(why), false, false) = (&state.last_error, running, told_below) {
            ui.add_space(6.0);
            card(ui, |ui| ui.label(RichText::new(tr(why)).size(15.0).color(if state.waiting_for_destination { WARN } else { BAD })));
        }
        // Why it waits, in a full sentence.
        if let Some(Auto::Held { hold, .. }) = self.auto.get(&plan.name) {
            ui.add_space(4.0);
            ui.label(RichText::new(tr(hold.describe())).color(WARN));
        }
        ui.add_space(6.0);
        // Scheduled, and yet nothing would run after a restart: offered here, once answered it is gone.
        if plan.schedule != Schedule::Off && !self.at_login && !self.config.settings.no_login_start {
            card(ui, |ui| {
                ui.label(RichText::new(ic(icon::WARNING, "After a restart this backup does not run")).size(16.0).strong().color(WARN));
                ui.label(tr("Scheduled backups run while GBackup is open, and it does not open by itself yet. Let it start when you log in: quietly, with only its icon."));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, "Start GBackup when I log in", true).clicked() {
                        self.start_at_login(true);
                    }
                    if ui.add(egui::Button::new(tr("No, I open it myself")).min_size(egui::vec2(100.0, 36.0))).clicked() {
                        self.config.settings.no_login_start = true;
                        self.save_settings();
                    }
                });
            });
            ui.add_space(6.0);
        }
        self.access_notice(ui, ctx, &plan);

        // The keychain has no password for it (a new or repaired computer): it can be typed here.
        if state.last_error.as_deref().is_some_and(no_password) || info_error(&self.info, &plan.name).as_deref().is_some_and(no_password) {
            card(ui, |ui| {
                ui.label(RichText::new(tr("The recovery password is needed")).size(18.0).strong().color(WARN));
                ui.label(tr("This computer's keychain does not have it any more. Type the one you wrote down when the backup was made."));
                let slot = ui.id().with(("typed-password", &plan.name));
                let mut typed: String = ui.data(|d| d.get_temp(slot)).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut typed).password(true).desired_width(320.0).hint_text(tr("Recovery password")));
                    if primary(ui, "Save", !typed.trim().is_empty() && !busy).clicked() {
                        let (p, password) = (plan.clone(), std::mem::take(&mut typed).trim().to_string());
                        self.start(ctx, &plan.name, "Opening the backup", move |_sink| {
                            let config = Config::load().map_err(|e| e.to_string())?;
                            // Never one that does not open the backup.
                            engine::open_with(&config, &p, &password).map_err(|e| e.to_string())?;
                            secrets::set_password(&p.name, &password).map_err(|e| e.to_string())?;
                            let mut state = config.state(&p.name);
                            state.last_error = None;
                            config.save_state(&p.name, &state).map_err(|e| e.to_string())?;
                            Ok(tr("The recovery password is saved. Backups and restores work again."))
                        });
                    }
                });
                ui.data_mut(|d| d.insert_temp(slot, typed));
            });
            ui.add_space(6.0);
        }

        let mut start_first = false;
        // Recovery password, shown once after setup.
        let recovery = self.recovery.lock().ok().and_then(|r| r.clone()).filter(|(p, _)| p == &plan.name);
        if let Some((_, password)) = recovery {
            card(ui, |ui| {
                ui.spacing_mut().interact_size.y = LIST; // the password level with its buttons
                ui.label(RichText::new(tr("Write down your recovery password")).strong().color(WARN));
                ui.label(RichText::new(tr("It is saved in this computer's keychain, but if this computer is lost it is the only way to open the backup.")).color(DIM));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&password).monospace().size(16.0));
                    if ui.button(tr("Copy")).clicked() {
                        ctx.copy_text(password.clone());
                    }
                    let first = state.last_success_unix.is_none();
                    if ui.button(tr(if first { "I saved it. Start the first backup" } else { "I saved it" })).clicked() {
                        if let Ok(mut r) = self.recovery.lock() {
                            *r = None;
                        }
                        start_first = first;
                    }
                });
            });
            ui.add_space(6.0);
        }
        if start_first && !self.busy() {
            if let Ok(mut guard) = self.run.lock() {
                *guard = None;
            }
            self.request_backup(ctx, plan.clone(), false);
        }

        // The good news first: big, green, before any figures.
        let (mut dismiss, mut stop_check) = (false, false);
        let (backing_up, news) = self.run.lock().ok().map_or((false, None), |r| match r.as_ref().filter(|r| r.plan == plan.name && r.kind == "Backing up") {
            Some(r) => (r.outcome.is_none(), r.outcome.clone().and_then(|o| o.ok())),
            None => (false, None),
        });
        let mut told = false; // the green card already says what was skipped
        if state.check_problem.is_some() {
            card(ui, |ui| {
                ui.spacing_mut().interact_size.y = LIST; // each step level with its button
                ui.label(RichText::new(ic(icon::WARNING, "The backup has a problem")).size(18.0).strong().color(BAD));
                if let Some(t) = state.check_problem_unix {
                    ui.label(RichText::new(tf("Found on {}.", &[&date_text(t)])).color(DIM));
                }
                ui.label(tr("Some of what is stored at the destination is damaged or missing. Keep the files on this computer. Two steps put it right:"));
                ui.add_space(4.0);
                // The way out, step by step, each with its own button. A backup made
                // since the problem was found is ticked off: then only Verify is left.
                let backed_up = state.check_problem_unix.zip(state.last_success_unix).is_some_and(|(found, done)| done > found);
                ui.horizontal_wrapped(|ui| {
                    if backed_up {
                        ui.label(RichText::new(ic(icon::CHECK_CIRCLE, "1. Back up again, so that what is missing is sent again.")).color(GOOD));
                    } else {
                        ui.label(tr("1. Back up again, so that what is missing is sent again."));
                        if ui.add_enabled(!busy, egui::Button::new(ic(icon::PLAY, "Back Up Now"))).clicked() {
                            self.request_backup(ctx, plan.clone(), false);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("2. Verify, so that everything stored is read back. This can take an hour or more: keep the computer awake and connected."));
                    if ui.add_enabled(!busy, egui::Button::new(ic(icon::SHIELD_CHECK, "Verify"))).clicked() {
                        self.verify(ctx, &plan);
                    }
                });
                ui.add_space(4.0);
                if ui.button(ic(icon::FILE_TEXT, "Open the log")).clicked() {
                    open_log();
                }
            });
            ui.add_space(6.0);
        } else if let (false, Some(before)) = (backing_up, state.files_before) {
            // Never green: something may have emptied the folders.
            card(ui, |ui| {
                ui.label(RichText::new(ic(icon::WARNING, "Far fewer files than before")).size(18.0).strong().color(WARN));
                ui.label(tf("The last backup holds {} files, the one before held {}. A folder may have been emptied, or its drive was not connected. Older points in time still have the files, and none are thinned out until this is settled.", &[&grouped(state.last_files.unwrap_or(0)), &grouped(before)]));
                ui.add_space(4.0);
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::CHECK, "That is right, I removed them"))).clicked() {
                    let mut state = state.clone();
                    state.files_before = None;
                    if let Err(e) = self.config.save_state(&plan.name, &state) {
                        self.toast = Some((tf("Not saved: {}", &[&e.to_string()]), Instant::now()));
                    }
                }
            });
            ui.add_space(6.0);
        } else if !backing_up && state.last_success_unix.is_some() && (color == GOOD || news.is_some() && state.health(chrono::Utc::now().timestamp()) == gbackup_core::config::Health::SomeSkipped) {
            told = true;
            if safe_card(ui, &state, news.as_deref()) {
                self.open_skipped(&plan);
            }
            ui.add_space(6.0);
        }

        // Live progress / last result.
        if let Ok(guard) = self.run.lock() {
            // (A backup that went well is told by the card above.)
            if let Some(run) = guard.as_ref().filter(|r| r.plan == plan.name && news.is_none() && !(state.check_problem.is_some() && r.kind == CHECKING && r.outcome.is_some())) {
                card(ui, |ui| match &run.outcome {
                    None if run.kind == CHECKING => stop_check = checking_ui(ui),
                    None => running_ui(ui, run),
                    Some(Ok(msg)) => {
                        ui.horizontal_wrapped(|ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 8.0, GOOD);
                            let c = rect.center();
                            ui.painter().line(
                                vec![c + egui::vec2(-4.0, 0.0), c + egui::vec2(-1.0, 3.0), c + egui::vec2(4.5, -3.5)],
                                egui::Stroke::new(2.0, BG),
                            );
                            // Already in the person's language (built with `tf` where it was made).
                            ui.label(msg.as_str());
                        });
                        dismiss = ui.add(small(tr("Dismiss"))).clicked();
                    }
                    Some(Err(msg)) if msg == STOPPED => {
                        ui.label(RichText::new(ic(icon::STOP, "Stopped")).strong());
                        ui.label(RichText::new(tr(match run.kind {
                            "Restoring" => "The restore was stopped. The files in the folder you chose are not complete.",
                            "Verifying" => "The check was stopped. Nothing was changed.",
                            _ => "Nothing already sent is lost, and the next backup picks up from here.",
                        })).color(DIM));
                        dismiss = ui.add(small(tr("Dismiss"))).clicked();
                    }
                    Some(Err(msg)) => {
                        ui.label(RichText::new(tr(format!("{} did not finish", run.kind))).color(BAD).strong());
                        ui.label(tr(msg));
                        // True of a backup only: a restore or a check sends nothing.
                        if run.kind == "Backing up" {
                            ui.label(RichText::new(tr("Nothing already uploaded is lost. The next backup picks up where this one stopped.")).color(DIM));
                        }
                        dismiss = ui.add(small(tr("Dismiss"))).clicked();
                    }
                });
                ui.add_space(6.0);
            }
        }
        if stop_check {
            gbackup_core::control::stop();
        }
        if dismiss {
            if let Ok(mut guard) = self.run.lock() {
                *guard = None;
            }
        }

        let info = self.info.lock().ok().and_then(|m| m.get(&plan.name).cloned()).unwrap_or_default();

        if !self.busy() || self.checking() || self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.plan != plan.name)).unwrap_or(false) {
            let snaps = info.snapshots.clone().unwrap_or_default();
            let fast = snaps.iter().filter(|s| s.fast_restore).count();
            let mut show_skipped = false;
            card(ui, |ui| {
                let skipped = state.last_unreadable > 0 && !told;
                let by_itself = self.config.settings.auto_check && plan.schedule != Schedule::Off;
                let checked = state.last_check_unix.max(state.last_verified_unix);
                // Not wanted and never done: not mentioned.
                let show_checked = (by_itself || checked.is_some()) && state.check_problem.is_none();
                figures(ui, 2 + usize::from(show_checked) + usize::from(skipped), |ui, i| match i {
                    0 => cell(
                        ui,
                        "Protected",
                        &state.last_bytes_processed.map(human::bytes).unwrap_or_else(|| "Nothing yet".into()),
                        &state.last_files.map(|f| if f == 1 { tr("1 file") } else { tf("{} files", &[&grouped(f)]) }).unwrap_or_default(),
                        None,
                    ),
                    1 => cell(
                        ui,
                        "Restore points",
                        // Not read yet, or out of reach: that is not none.
                        &if info.snapshots.is_err() || info.loading && snaps.is_empty() { "–".to_string() } else { grouped(snaps.len() as u64) },
                        &if fast > 0 { format!("{fast} with fast restore") } else { "to go back to".into() },
                        None,
                    ),
                    2 if show_checked => {
                        let (when, how) = match checked {
                            Some(t) => (human::ago(Some(t)), if state.last_verified_unix == checked { "every byte" } else { "by itself" }),
                            None => (tr("soon"), "by itself"),
                        };
                        // One that broke off says so, and why when pointed at. It is made again by
                        // itself, so it only asks for attention once the last good one is old.
                        let missed = state.last_check_error.as_ref().filter(|_| by_itself);
                        let old = checked.is_none_or(|t| chrono::Utc::now().timestamp() - t > 14 * 86_400);
                        let shown = ui.scope(|ui| cell(ui, "Backup checked", &when, if missed.is_some() { "the newest check did not finish" } else { how }, (missed.is_some() && old).then_some(WARN))).response;
                        if let Some(why) = missed {
                            shown.on_hover_text(tr(why));
                        }
                    }
                    _ => show_skipped = cell_button(ui, "Skipped", &grouped(state.last_unreadable), "See why", color != GOOD),
                });
            });
            if show_skipped {
                self.open_skipped(&plan);
            }
            ui.add_space(6.0);
            if snaps.len() > 1 {
                card(ui, |ui| history_chart(ui, &snaps));
                ui.add_space(6.0);
            }
        }

        card(ui, |ui| {
            // Long values wrap inside the card instead of running off its edge.
            {
                ui.spacing_mut().item_spacing.y = 10.0;
                let one = plan.sources.len() == 1;
                let label_width = label_room(ui, &["Folders", "Goes to", "Room there", "Last backup", "Last verified", "Automatic", "History kept", "Left out", "Fast restore", "Recovery password", "Recovery drive", "Network addresses", "Remove"]);
                detail(ui, label_width, if one { "Folder" } else { "Folders" }, if one { WORDS } else { SMALL }, |ui| {
                    for folder in &plan.sources {
                        ui.horizontal_top(|ui| {
                            if one {
                                ui.add(egui::Label::new(folder.display().to_string()).wrap());
                                return;
                            }
                            // Asked again inside the little menu: a slip must not leave a folder unprotected.
                            ui.allocate_ui_with_layout(egui::vec2(0.0, SMALL), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if busy {
                                    ui.disable();
                                }
                                egui::containers::menu::MenuButton::from_button(small(tr("Remove"))).ui(ui, |ui| {
                                    ui.set_max_width(300.0);
                                    ui.label(RichText::new(tr("Changes apply from the next backup. Files already backed up stay in the older points in time.")).color(DIM));
                                    if ui.button(tr("Stop backing up this folder")).clicked() {
                                        ui.close();
                                        if let Ok(mut fresh) = Config::load() {
                                            if fresh.plan_mut(&plan.name).is_ok_and(|p| p.remove_source(folder)) {
                                                self.keep(fresh);
                                            }
                                        }
                                    }
                                });
                            });
                            // After the button, so a long path cannot push it away or break it.
                            ui.vertical(|ui| {
                                ui.add_space((SMALL - WORDS) / 2.0);
                                ui.add(egui::Label::new(folder.display().to_string()).wrap());
                            });
                        });
                    }
                    // One more folder, from the next backup on. One that is already protected changes nothing.
                    let add = ui.add_enabled(!busy, small(ic(icon::FOLDER, "Add another folder…")));
                    if add.on_hover_text(tr("Changes apply from the next backup. Files already backed up stay in the older points in time.")).clicked() {
                        if let (folders, Ok(mut fresh)) = (pick("", Pick::Folders), Config::load()) {
                            let added = fresh.plan_mut(&plan.name).map(|p| folders.iter().filter(|f| p.add_source(f)).count()).unwrap_or(0);
                            if added > 0 {
                                self.keep(fresh);
                            }
                        }
                    }
                });
                row(ui, label_width, "Goes to", plan.destination.clone());
                {
                    // A backup running now knows how big the folders are and how far it is.
                    let live = self.run.lock().ok().and_then(|r| {
                        r.as_ref().filter(|r| r.plan == plan.name && r.kind == "Backing up" && r.bytes && r.outcome.is_none()).and_then(|r| r.total.map(|t| t.saturating_sub(r.done)))
                    });
                    let (room, still_coming) = match live {
                        Some(left) => (space::destination_space(info.dest_used, info.dest_free, None, false, Some(left)), true),
                        None => (engine::plan_space(&state, info.dest_used, info.dest_free, None), state.last_success_unix.is_none()),
                    };
                    if !room_lines(&room, still_coming).is_empty() {
                        detail(ui, label_width, "Room there", WORDS, |ui| room_ui(ui, &room, still_coming));
                    }
                }
                if let Some(t) = state.last_success_unix {
                    let mut s = date_text(t);
                    if let (Some(b), Some(a)) = (state.last_bytes_processed, state.last_bytes_added) {
                        s.push_str(&tr(format!("   ({} checked, {} new)", human::bytes(b), human::bytes(a))));
                    }
                    row(ui, label_width, "Last backup", s);
                }
                if let Some(t) = state.last_verified_unix {
                    row(ui, label_width, "Last verified", format!("{}  ({})", date_text(t), tr(human::ago(Some(t)))));
                }
                // Side by side where there is room, else one above the other.
                let narrow = ui.available_width() - label_width < 380.0;
                let mut when = |ui: &mut egui::Ui| {
                    let mut chosen = plan.schedule;
                    egui::ComboBox::from_id_salt("schedule").selected_text(schedule_text(chosen)).show_ui(ui, |ui| {
                        let daily = match plan.schedule {
                            Schedule::Daily { hour, minute } => Schedule::Daily { hour, minute },
                            _ => Schedule::Daily { hour: 12, minute: 0 },
                        };
                        for option in [
                            Schedule::Off,
                            Schedule::Every { hours: 1 },
                            Schedule::Every { hours: 6 },
                            Schedule::Every { hours: 12 },
                            daily,
                        ] {
                            ui.selectable_value(&mut chosen, option, schedule_text(option));
                        }
                    });
                    if let Schedule::Daily { hour, minute } = chosen {
                        let mut time = |ui: &mut egui::Ui| {
                            if let Some((h, m)) = time_field(ui, egui::Id::new(("schedule-time", &plan.name)), hour, minute) {
                                chosen = Schedule::Daily { hour: h, minute: m };
                            }
                        };
                        if narrow {
                            ui.horizontal(time);
                        } else {
                            time(ui);
                        }
                    }
                    if chosen != plan.schedule {
                        if let Ok(mut fresh) = Config::load() {
                            if let Ok(p) = fresh.plan_mut(&plan.name) {
                                p.schedule = chosen;
                            }
                            if self.keep(fresh) {
                                self.last_tick = None;
                            }
                        }
                    }
                };
                detail(ui, label_width, "Automatic", LIST, |ui| if narrow { when(ui) } else { ui.horizontal(when).inner });
                detail(ui, label_width, "History kept", LIST, |ui| {
                    let mut chosen = plan.retention;
                    egui::ComboBox::from_id_salt("retention").selected_text(tr(chosen.short())).show_ui(ui, |ui| {
                        let recent = match plan.retention {
                            Retention::Recent { days, weeks } => Retention::Recent { days, weeks },
                            _ => Retention::Recent { days: 30, weeks: 12 },
                        };
                        for option in [Retention::Smart, recent, Retention::KeepAll] {
                            ui.selectable_value(&mut chosen, option, tr(option.short()));
                        }
                    });
                    ui.label(RichText::new(tr(match chosen {
                        Retention::KeepAll => "Nothing is ever removed. The backup keeps growing.".to_string(),
                        Retention::Smart => "Everything from the last 2 days, then daily for a month, weekly for a year, monthly for ever.".to_string(),
                        Retention::Recent { days, weeks } => format!("Daily for {days} days, then weekly for {weeks} weeks. Older versions are removed."),
                    })).color(DIM).small());
                    let pending = self.pending_keep.as_ref().filter(|(name, _)| name == &plan.name).map(|(_, rule)| *rule);
                    let mut apply = None;
                    if chosen != plan.retention {
                        if chosen == Retention::KeepAll {
                            apply = Some(chosen); // keeps more, removes nothing
                        } else {
                            self.pending_keep = Some((plan.name.clone(), chosen));
                        }
                    }
                    if let Some(rule) = pending {
                        // A shorter history deletes old points in time for good at the
                        // next backup: that takes a deliberate second press.
                        ui.add_space(4.0);
                        ui.label(RichText::new(tf("Change to \"{}\"? At the next backup, points in time older than this rule keeps are removed for good.", &[&tr(rule.short())])).color(WARN));
                        ui.horizontal(|ui| {
                            if ui.button(ic(icon::CHECK, "Yes, change it")).clicked() {
                                apply = Some(rule);
                            }
                            if ui.button(tr("Keep it as it was")).clicked() {
                                self.pending_keep = None;
                            }
                        });
                    }
                    if let Some(rule) = apply {
                        self.pending_keep = None;
                        if let Ok(mut fresh) = Config::load() {
                            if let Ok(p) = fresh.plan_mut(&plan.name) {
                                p.retention = rule;
                            }
                            self.keep(fresh);
                        }
                    }
                });
                detail(ui, label_width, "Left out", WORDS, |ui| {
                    let mut names: Vec<String> = gbackup_core::filters::LIBRARY
                        .iter()
                        .filter(|f| plan.filters.iter().any(|x| x == f.id))
                        .map(|f| tr(f.name))
                        .collect();
                    if plan.skip_build_files {
                        names.push(tr("Developer build files"));
                    }
                    if !plan.excludes.is_empty() {
                        names.push(tr(format!("{} of your own", plan.excludes.len())));
                    }
                    ui.label(if names.is_empty() { tr("Nothing: everything in the folder is backed up") } else { names.join(", ") });
                    if ui.add(small(ic(icon::FUNNEL, "Change…"))).clicked() {
                        self.filter_edit = Some((plan.name.clone(), plan.skip_build_files, plan.filters.clone(), plan.excludes.clone(), String::new()));
                    }
                });
                match &plan.fast_restore {
                    Some(path) => {
                        let mut s = tf("On, at {}", &[&path.display().to_string()]);
                        if let Some(b) = info.fast_bytes {
                            s.push('\n');
                            s.push_str(&tr(format!("Using {} on this computer", human::bytes(b))));
                        }
                        if let Some(f) = info.fast_free {
                            s.push_str(&tr(format!(", {} still free", human::bytes(f))));
                        }
                        if state.fast_restore_behind {
                            s.push('\n');
                            s.push_str(&tr("Behind: missing the newest backup"));
                        }
                        row(ui, label_width, "Fast restore", s);
                    }
                    None => row(ui, label_width, "Fast restore", RichText::new(tr("Off. Restores download from the destination.")).color(DIM)),
                }
                detail(ui, label_width, "Recovery password", SMALL, |ui| {
                    let shown = self.revealed.as_ref().filter(|(p, _)| p == &plan.name).map(|(_, r)| r.clone());
                    match shown {
                        Some(Ok(password)) => {
                            ui.horizontal(|ui| {
                                ui.set_min_height(SMALL);
                                ui.label(RichText::new(&password).monospace().size(15.0));
                                if ui.add(small(tr("Copy"))).clicked() {
                                    ctx.copy_text(password.clone());
                                }
                                if ui.add(small(tr("Hide"))).clicked() {
                                    self.revealed = None;
                                }
                            });
                            ui.label(RichText::new(tr("Write it down or save it in a password manager. It is the only way to open this backup if this computer is lost.")).color(DIM).small());
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(tr(e)).color(BAD));
                        }
                        None => {
                            if ui.add(small(ic(icon::SHIELD_CHECK, "Show recovery password"))).clicked() {
                                self.revealed = Some((plan.name.clone(), secrets::get_password(&plan.name).map_err(|e| e.to_string())));
                            }
                        }
                    }
                });
                detail(ui, label_width, "Recovery drive", SMALL, |ui| {
                    if ui.add_enabled(!busy, small(ic(icon::USB, "Make a recovery drive…"))).clicked() {
                        if let Some(drive) = pick_folder("Choose the drive for the recovery copy") {
                            let plan = plan.clone();
                            let name = plan.name.clone();
                            self.start(ctx, &name, "Making a recovery drive", move |sink| {
                                let config = Config::load().map_err(|e| e.to_string())?;
                                let r = engine::make_recovery_drive(&config, &plan, &drive, sink).map_err(|e| e.to_string())?;
                                Ok(tf(
                                    "Recovery drive ready at {}. It holds {} points in time ({}). Keep the recovery password somewhere else: it is not on the drive.",
                                    &[&r.folder.display().to_string(), &r.points_in_time.to_string(), &human::bytes(r.bytes)],
                                ))
                            });
                        }
                    }
                    ui.label(RichText::new(tr("A full copy of this backup, GBackup itself and the steps to follow, on a USB drive. It restores on any computer with no network.")).color(DIM).small());
                });
                let addresses = plan.share_addresses();
                if !addresses.is_empty() || (cfg!(target_os = "macos") && plan.destination.starts_with("/Volumes/")) {
                    detail(ui, label_width, "Network addresses", SMALL, |ui| {
                        for address in &addresses {
                            let trial = self.share_trials.lock().ok().and_then(|t| t.get(&(plan.name.clone(), address.clone())).copied());
                            ui.horizontal(|ui| {
                                ui.set_min_height(SMALL);
                                // Shown without the user name.
                                let shown = address.split_once("://").map(|(s, r)| format!("{s}://{}", r.rsplit('@').next().unwrap_or(r))).unwrap_or_else(|| address.clone());
                                ui.label(RichText::new(shown).monospace());
                                if ui.add(small(ic(icon::X, "Forget"))).clicked() {
                                    let address = address.clone();
                                    self.change_share(&plan.name, |plan| plan.remove_share_address(&address));
                                }
                                if cfg!(target_os = "macos") && ui.add_enabled(trial != Some(None), small(tr("Check"))).clicked() {
                                    self.try_share(ui.ctx(), &plan.name, address);
                                }
                            });
                            // "Checking…" stands where the answer will, so no row moves when it comes.
                            use gbackup_core::home_road::Trial;
                            if let Some(trial) = trial {
                                let color = match trial {
                                    Some(Trial::Works) => ACCENT,
                                    Some(Trial::AnotherPlace | Trial::NoSignIn) => WARN,
                                    _ => DIM,
                                };
                                ui.label(RichText::new(tr(trial.map_or("Checking…", Trial::words))).color(color).small());
                            }
                        }
                        if ui.add(small(ic(icon::PLUS, "Add address…"))).clicked() {
                            self.adding_share = Some((plan.name.clone(), String::new(), None));
                        }
                        ui.label(RichText::new(tr("When the share drops, GBackup reconnects it by itself and the backup carries on. Each address that answers is tried, the home network first.")).color(DIM).small());
                    });
                }
                detail(ui, label_width, "Remove", SMALL, |ui| {
                    if ui.add_enabled(!busy, small(ic(icon::TRASH, "Remove this backup…"))).clicked() {
                        self.pending_remove = Some(plan.name.clone());
                        self.remove_files = false;
                    }
                });
            }
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.label(RichText::new(tr("Points in time you can restore")).strong());
            permissions_note(ui);
            match &info.snapshots {
                // Read again after every job: what is known stays on show meanwhile.
                known if info.loading && !known.as_ref().is_ok_and(|s| !s.is_empty()) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr("Reading the backup…")).color(DIM));
                    });
                }
                Err(e) if !e.is_empty() => {
                    ui.label(RichText::new(tr(e)).color(BAD));
                    if ui.button(ic(icon::ARROWS_CLOCKWISE, "Look again")).clicked() {
                        self.load_info(&plan.name, ctx);
                    }
                }
                Ok(snaps) if snaps.is_empty() => {
                    ui.label(RichText::new(tr("None yet. Run the first backup.")).color(DIM));
                }
                Ok(snaps) => {
                    // One row per point in time: details on the left in two lines, the
                    // two buttons against the right edge, so a row never runs past the card.
                    {
                        let more = ui.id().with(("older", &plan.name));
                        let shown: usize = ui.data(|d| d.get_temp(more)).unwrap_or(50);
                        for s in snaps.iter().rev().take(shown) {
                            let about = |ui: &mut egui::Ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(egui::Label::new(date_text(s.time_unix)).truncate());
                                let files = s.files.map(|f| if f == 1 { tr("1 file") } else { tf("{} files", &[&grouped(f)]) });
                                let fast = s.fast_restore.then(|| tr("fast restore"));
                                let about = [files, s.bytes.map(human::bytes), fast].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                                ui.add(egui::Label::new(RichText::new(about).color(DIM).small()).truncate());
                            };
                            // Long words in a small window: the date gets a line of its own rather than being cut.
                            let narrow = ui.available_width() < 560.0;
                            if narrow {
                                ui.vertical(about);
                            }
                            ui.horizontal(|ui| {
                            ui.set_min_height(if narrow { 34.0 } else { ui.text_style_height(&egui::TextStyle::Body) + 2.0 + ui.text_style_height(&egui::TextStyle::Small) });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore all…"))).clicked() {
                                if let Some(target) = pick_folder("Restore into this folder").map(safe_restore_target) {
                                    let (p, id) = (plan.clone(), s.id.clone());
                                    self.start(ctx, &plan.name, "Restoring", move |sink| {
                                        let config = Config::load().map_err(|e| e.to_string())?;
                                        let r = engine::restore(&config, &p, &id, &target, sink).map_err(|e| e.to_string())?;
                                        Ok(renamed_note(&r) + &tf(
                                            "Restored {} files ({}) to {} {}.",
                                            &[
                                                &r.files.to_string(),
                                                &human::bytes(r.bytes),
                                                &r.target.display().to_string(),
                                                &tr(match r.source {
                                                    engine::RestoreSource::FastRestore => "from the fast-restore copy, no download",
                                                    engine::RestoreSource::Destination => "by downloading from the destination",
                                                }),
                                            ],
                                        ))
                                    });
                                }
                            }
                            if ui.button(ic(icon::FOLDER_OPEN, "Browse files")).clicked() {
                                self.browser = Some(Browser {
                                    plan: plan.clone(),
                                    snapshot: s.id.clone(),
                                    time_unix: s.time_unix,
                                    query: String::new(),
                                    data: Arc::new(Mutex::new(BrowseData::default())),
                                });
                                self.browse_load(ctx, None);
                            }
                            // Last, so the text gets the room the buttons leave and never lies under them.
                            if !narrow {
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.vertical(about));
                            }
                            });
                            });
                        }
                        if snaps.len() > shown && ui.button(tf("Show older ones ({} more)", &[&grouped((snaps.len() - shown) as u64)])).clicked() {
                            ui.data_mut(|d| d.insert_temp(more, shown + 200));
                        }
                    }
                }
                Err(_) => {}
            }
        });

        // Activity log for the current run.
        if let Ok(guard) = self.run.lock() {
            if let Some(run) = guard.as_ref().filter(|r| r.plan == plan.name && !r.log.is_empty()) {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new(tr("Activity")).color(DIM)).show(ui, |ui| {
                    for line in run.log.iter().rev().take(30).rev() {
                        ui.label(RichText::new(line).color(DIM).small());
                    }
                });
            }
        }
    }
}

/// What a person wants to know first: it worked, and this much is safe.
/// `news` is the outcome of the backup that has just finished.
/// True when the person wants to see what was skipped.
fn safe_card(ui: &mut egui::Ui, state: &gbackup_core::config::PlanState, news: Option<&str>) -> bool {
    let mut see = false;
    egui::Frame::new().fill(GOOD.gamma_multiply(0.10)).stroke(egui::Stroke::new(1.0, GOOD.gamma_multiply(0.5))).corner_radius(12).inner_margin(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
            let c = rect.center();
            ui.painter().circle_filled(c, 21.0, GOOD);
            ui.painter().line(vec![c + egui::vec2(-9.5, 0.5), c + egui::vec2(-3.0, 7.0), c + egui::vec2(10.0, -7.5)], egui::Stroke::new(4.0, BG));
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(tr(if news.is_some() { "Backup complete" } else { "Your files are safe" })).size(21.0).strong().color(GOOD));
                if let (Some(files), Some(bytes)) = (state.last_files, state.last_bytes_processed) {
                    ui.label(if files == 1 { tf("1 file ({}) is backed up.", &[&human::bytes(bytes)]) } else { tf("{} files ({}) are backed up.", &[&grouped(files), &human::bytes(bytes)]) });
                }
                match news {
                    // Already in the person's language.
                    Some(text) if !text.is_empty() => {
                        ui.label(RichText::new(text).color(DIM));
                    }
                    _ => {}
                }
                if let Some(t) = state.last_check_unix.max(state.last_verified_unix) {
                    ui.label(RichText::new(tf("Checked {}: everything is there.", &[&tr(human::ago(Some(t)))])).color(DIM));
                }
            });
        });
        if state.last_unreadable > 0 {
            ui.add_space(8.0);
            see = skipped_strip(ui, state);
        }
    });
    see
}

/// What was skipped, on a band of its own with a real button. Always said; in
/// yellow when something of the person's own is among them.
fn skipped_strip(ui: &mut egui::Ui, state: &gbackup_core::config::PlanState) -> bool {
    let own = state.own_files_skipped();
    let words = if state.last_unreadable == 1 { tr("1 item skipped") } else { tf("{} items skipped", &[&grouped(state.last_unreadable)]) };
    egui::Frame::new().fill(if own { WARN.gamma_multiply(0.16) } else { Color32::from_rgb(30, 35, 45) }).corner_radius(8).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(LIST);
            let (at, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            paint_icon(ui.painter(), at.center(), if own { icon::WARNING } else { icon::INFO }, 20.0, if own { WARN } else { TEXT });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pressed = see_button(ui, "See why", own);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(words).size(15.0).strong()).wrap());
                });
                pressed
            })
            .inner
        })
        .inner
    })
    .inner
}

/// The weekly check while it runs: one quiet line, not a screen to wait at.
/// True when the person wants it stopped.
fn checking_ui(ui: &mut egui::Ui) -> bool {
    ui.set_width(ui.available_width());
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(18.0));
        ui.add_space(4.0);
        let stop = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let stop = ui.add(egui::Button::new(tr("Stop")).corner_radius(6)).clicked();
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.label(RichText::new(tr(CHECKING)).strong());
                ui.label(RichText::new(tr("This happens by itself once a week and takes a few minutes. You can keep working; a backup you start goes first.")).color(DIM).small());
            });
            stop
        });
        stop.inner
    })
    .inner
}

fn no_password(error: &str) -> bool {
    error.contains("no password stored")
}

fn info_error(info: &Mutex<BTreeMap<String, Info>>, plan: &str) -> Option<String> {
    info.lock().ok()?.get(plan)?.snapshots.as_ref().err().cloned()
}
