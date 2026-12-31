use crate::*;

const SEVERAL: &str = "There are several backups there. Choose the folder of the one you want, inside the GBackup folder.";

/// Why `folder` cannot be connected to, or nothing when one backup is there.
pub(crate) fn not_found_in(folder: &std::path::Path) -> Option<String> {
    match engine::backups_in(folder).len() {
        1 => None,
        0 => Some("No backup was found there. Choose the drive itself, or the folder the backup was kept in.".into()),
        _ => Some(SEVERAL.into()),
    }
}

impl NewPlan {
    /// The backup these answers make.
    fn plan(&self) -> Plan {
        Plan {
            snapshot_tag: None,
            name: self.name.clone(),
            sources: self.sources.clone(),
            excludes: self.excludes.clone(),
            filters: self.filters.clone(),
            share: None,
            share_also: Vec::new(),
            destination: self.destination.clone(),
            destination_options: BTreeMap::new(),
            fast_restore: self.fast.then(|| PathBuf::from(&self.fast_path)),
            skip_build_files: self.skip_build_files,
            schedule: self.schedule,
            retention: self.retention,
            retries: 8,
        }
    }
}

impl App {
    /// The walkthrough for setting up a backup: one decision per page.
    /// Ask where the existing backup is.
    pub(crate) fn pick_existing(&mut self) {
        let Some(folder) = pick_folder("Choose the drive or folder that holds the backup") else { return };
        let error = not_found_in(&folder);
        self.connect = Some(Connect { found: error.is_none(), folder, password: String::new(), error, opening: None });
    }

    // "And the LORD shall guide thee continually" Isaiah 58:11 (KJV)
    /// Connect to a backup that already exists, to take files back from it.
    pub(crate) fn connect_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(c) = self.connect.as_mut() else { return };
        let found = c.found;
        let (mut go, mut cancel, mut again) = (false, false, false);
        ui.heading(ic(icon::PLUGS_CONNECTED, "I already have a backup"));
        ui.label(RichText::new(tr("Connect this computer to a recovery drive, or to the drive an older computer backed up to, and take your files back. Nothing in the backup is changed.")).color(DIM));
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new(tr("The backup is in")).strong());
            // The button first: a long path must not push it out of the window.
            ui.horizontal(|ui| {
                again = ui.add(small(tr("Choose another folder…"))).clicked();
                ui.add(egui::Label::new(c.folder.display().to_string()).truncate());
            });
            if found {
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Recovery password")).strong());
                let field = ui.add(egui::TextEdit::singleline(&mut c.password).password(true).desired_width(360.0).hint_text(tr("Recovery password")));
                go = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !c.password.is_empty();
                ui.label(RichText::new(tr("The one you wrote down when the backup was made. It is not stored on a recovery drive.")).color(DIM).small());
            }
        });
        ui.add_space(8.0);
        if let Some(e) = &c.error {
            ui.label(RichText::new(tr(e)).color(BAD));
        }
        let opening = c.opening.is_some();
        ui.horizontal(|ui| {
            go |= primary(ui, "Connect", found && !c.password.is_empty() && !opening).clicked();
            cancel = ui.add(second(tr("Cancel"))).clicked();
            if opening {
                ui.spinner();
                ui.label(RichText::new(tr("Opening the backup…")).color(DIM));
            }
        });
        let answer = c.opening.as_ref().and_then(|o| o.lock().ok().and_then(|mut o| o.take()));
        if again {
            self.pick_existing();
        } else if cancel {
            self.connect = None;
        } else if go && !opening {
            // On a share this can take a while, and the window must not stand still.
            let slot = Arc::new(Mutex::new(None));
            c.error = None;
            c.opening = Some(slot.clone());
            let (folder, password, ctx) = (c.folder.clone(), c.password.trim().to_string(), ctx.clone());
            std::thread::spawn(move || {
                let answer = Config::load().and_then(|mut config| engine::connect_existing(&mut config, &folder, &password).map(|plans| (config, plans))).map_err(|e| e.to_string());
                if let Ok(mut s) = slot.lock() {
                    *s = Some(answer);
                }
                ctx.request_repaint();
            });
        } else if let Some(answer) = answer {
            c.opening = None;
            match answer {
                Ok((config, plans)) => {
                    self.config = config;
                    self.connect = None;
                    self.form = None;
                    if let Some(plan) = plans.first() {
                        self.selected = Some(plan.name.clone());
                        self.load_info(&plan.name, ctx);
                    }
                    self.toast = Some(("Connected. Choose a point in time to take files back.".into(), Instant::now()));
                }
                Err(e) => c.error = Some(e),
            }
        }
    }

    pub(crate) fn form_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.access_page(ui, ctx) {
            return;
        }
        let busy = self.busy();
        let existing_names: Vec<String> = self.config.plans.iter().map(|p| p.name.clone()).collect();
        let mut want_connect = false;
        let Some(form) = self.form.as_mut() else { return };
        let mut cancel = false;
        let mut create = false;
        const PAGES: [&str; 5] = ["What to protect", "What to leave out", "Where to keep it", "How often", "Check and create"];

        if form.step == 0 {
            // In a low window the button at the end must still be seen.
            let roomy = ctx.content_rect().height() > 660.0;
            ui.add_space(if roomy { 40.0 } else { 0.0 });
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::Vec2::splat(if roomy { 96.0 } else { 56.0 })));
                ui.add_space(if roomy { 10.0 } else { 0.0 });
                ui.heading(tr("Welcome to GBackup"));
                ui.label(RichText::new(tr("Let's set up your first backup. It takes about two minutes.")).color(DIM));
                ui.add_space(if roomy { 18.0 } else { 4.0 });
            });
            card(ui, |ui| {
                for (title, body) in [
                    ("You choose the folders", "Documents, photos, projects: whatever you could not replace."),
                    ("You choose where the copy lives", "An external drive or a network storage box. Anything connected now is listed for you."),
                    ("GBackup does the rest", "It encrypts the copy, keeps a history you can go back to, and carries on by itself each day. If the connection drops it picks up where it stopped."),
                ] {
                    ui.label(RichText::new(tr(title)).strong());
                    ui.label(RichText::new(tr(body)).color(DIM));
                    ui.add_space(if roomy { 6.0 } else { 0.0 });
                }
                ui.label(RichText::new(tr("Your files are only ever read, never changed.")).color(DIM).small());
            });
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                if primary(ui, "Set up my first backup", true).clicked() {
                    form.step = 1;
                }
                ui.add_space(6.0);
                // For a new or repaired computer: take files back first.
                if ui.add(egui::Button::new(ic(icon::PLUGS_CONNECTED, "I already have a backup")).min_size(egui::vec2(140.0, 34.0))).clicked() {
                    want_connect = true;
                }
            });
            if want_connect {
                self.pick_existing();
            }
            return;
        }

        // Where we are.
        ui.heading(tr(if form.first_run { "Your first backup" } else { "New backup" }));
        // Wraps to a second line where the names are too wide for the window (fonts and languages differ).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, name) in PAGES.iter().enumerate() {
                let n = i + 1;
                let (fill, text) = if n == form.step {
                    (ACCENT, Color32::from_rgb(8, 22, 34))
                } else if n < form.step {
                    (Color32::from_rgb(52, 60, 74), TEXT)
                } else {
                    (Color32::from_rgb(32, 36, 45), DIM)
                };
                let label = egui::Button::new(RichText::new(format!("{n}  {}", tr(name))).size(12.5).color(text)).fill(fill).corner_radius(14).wrap_mode(egui::TextWrapMode::Extend);
                // Earlier pages can be revisited with a click.
                if ui.add_enabled(n <= form.step, label).clicked() {
                    form.step = n;
                }
            }
        });
        ui.add_space(10.0);

        let name_taken = existing_names.iter().any(|n| n.eq_ignore_ascii_case(&form.name));
        let mut can_go_on = true;
        let mut why_not = String::new();

        match form.step {
            1 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Which folders should be protected?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Pick the ones you could not re-create. You can add more later.")).color(DIM));
                    ui.add_space(6.0);
                    for (label, path) in form.suggested.clone() {
                        let mut on = form.sources.contains(&path);
                        if ui.checkbox(&mut on, format!("{}   {}", tr(&label), path.display())).changed() {
                            if on {
                                form.sources.push(path);
                            } else {
                                form.sources.retain(|p| p != &path);
                            }
                        }
                    }
                    let suggested: Vec<PathBuf> = form.suggested.iter().map(|(_, p)| p.clone()).collect();
                    let mut drop = None;
                    for (i, p) in form.sources.iter().enumerate().filter(|(_, p)| !suggested.contains(p)) {
                        ui.horizontal(|ui| {
                            if ui.add(small(tr("Remove"))).clicked() {
                                drop = Some(i);
                            }
                            // Its own name first: of a long path only the beginning can be read.
                            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            ui.add(egui::Label::new(format!("{name}   {}", p.display())).truncate()).on_hover_text(p.display().to_string());
                        });
                    }
                    if let Some(i) = drop {
                        form.sources.remove(i);
                    }
                    ui.add_space(4.0);
                    if ui.button(ic(icon::FOLDER, "Add another folder…")).clicked() {
                        for d in pick("", Pick::Folders) {
                            if !form.sources.contains(&d) {
                                form.sources.push(d);
                            }
                        }
                    }
                });
                form.refused.ui(ui, &form.sources);
                ui.add_space(6.0);
                access_line(ui);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Give this backup a name")).strong());
                    if form.name.is_empty() && !form.name_touched {
                        if let Some(n) = form.sources.first().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                            form.name = n.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                        }
                    }
                    if ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(260.0).hint_text(tr("documents"))).changed() {
                        form.name_touched = true;
                    }
                    ui.label(RichText::new(tr("Letters, numbers and dashes. It is just a label for you.")).color(DIM).small());
                });
                let valid_name = !form.name.is_empty() && form.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if form.sources.is_empty() {
                    (can_go_on, why_not) = (false, "Choose at least one folder.".into());
                } else if !valid_name {
                    (can_go_on, why_not) = (false, "Give it a name using letters, numbers and dashes.".into());
                } else if name_taken {
                    (can_go_on, why_not) = (false, format!("There is already a backup called \"{}\".", form.name));
                }
            }
            2 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("What should be left out?")).size(16.0).strong());
                    ui.label(RichText::new(tr("These are things most people do not need in a backup. The ticked ones are our suggestion; change anything you like. Your documents, photos and other work are never left out by these.")).color(DIM));
                    ui.add_space(8.0);
                    filter_picker(ui, &mut form.skip_build_files, &mut form.filters, &mut form.excludes, &mut form.new_exclude);
                });
            }
            3 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Where should the backup be kept?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Somewhere that is not this computer's own disk. GBackup makes its own folder there and touches nothing else.")).color(DIM));
                    ui.add_space(8.0);
                    if form.places.is_empty() {
                        ui.label(RichText::new(tr("No drive or network share is connected right now. Plug one in or connect to your storage box, then press Look again.")).color(WARN));
                    } else {
                        ui.label(RichText::new(tr("Connected now")).strong());
                    }
                    for place in form.places.clone() {
                        let target = place.path.join("GBackup").join(&form.name).display().to_string();
                        let chosen = form.destination == target;
                        ui.horizontal(|ui| {
                            if ui.radio(chosen, RichText::new(ic_raw(icon::HARD_DRIVES, &place.name)).strong()).clicked() {
                                form.destination = target.clone();
                            }
                            ui.label(RichText::new(tr(format!("{} free", human::bytes(place.free_bytes)))).color(DIM));
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button(ic(icon::ARROWS_CLOCKWISE, "Look again")).clicked() {
                            form.places = space::connected_places();
                        }
                        if ui.button(ic(icon::FOLDER_OPEN, "Choose another folder…")).clicked() {
                            if let Some(d) = pick_folder("") {
                                // A folder that already is a backup is used as it is.
                                form.destination = if d.join("config").is_file() {
                                    d.display().to_string()
                                } else {
                                    d.join("GBackup").join(&form.name).display().to_string()
                                };
                            }
                        }
                    });
                    if !form.destination.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr("The backup will go to")).color(DIM).small());
                        ui.add(egui::TextEdit::singleline(&mut form.destination).desired_width(520.0));
                    }
                    if !form.destination.is_empty() {
                        match form.room.get(&ctx, &form.sources, &form.destination) {
                            Some(room) => {
                                if let Some(holds) = room.protected_bytes.filter(|h| *h > 0) {
                                    ui.label(RichText::new(tf("Your folders hold {} before anything is left out. The backup is usually smaller.", &[&human::bytes(holds)])).color(DIM));
                                }
                                room_ui(ui, &room, true);
                            }
                            None => {
                                ui.label(RichText::new(tr("Adding up your folders…")).color(DIM));
                            }
                        }
                    }
                    // Looked up when the folder changes, not on every frame: a
                    // network folder can be slow to answer.
                    if form.checked_destination.0 != form.destination {
                        let holds = !form.destination.is_empty() && std::path::Path::new(&form.destination).join("config").is_file();
                        form.checked_destination = (form.destination.clone(), holds);
                    }
                    let holds_backup = form.checked_destination.1;
                    if holds_backup {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr("This folder already holds a backup. Enter its recovery password to connect to it. Nothing in it will be erased.")).color(WARN));
                        ui.add(egui::TextEdit::singleline(&mut form.existing_password).password(true).desired_width(360.0).hint_text(tr("Recovery password")));
                        if form.existing_password.is_empty() {
                            (can_go_on, why_not) = (false, "Enter the recovery password for that backup.".into());
                        }
                    } else {
                        form.existing_password.clear();
                    }
                });
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new(tr("Not sure which to use? A short guide")).color(ACCENT)).show(ui, |ui| {
                    for (title, body) in [
                        ("An external drive", "The simplest choice. Plug in a USB drive with more free space than your folders use. Leave it plugged in, or plug it in now and then: GBackup starts by itself when it sees the drive."),
                        ("A network storage box (Synology, QNAP…)", "Connect to its shared folder first so it shows up as a drive (Finder: Go, Connect to Server. Windows: Map network drive). Good for laptops: backups wait while you are away and start when you are back."),
                        ("Somewhere outside your home", "A drive at home is lost with the computer in a fire or theft. For what you could never replace, add a second backup that lives elsewhere."),
                    ] {
                        ui.label(RichText::new(tr(title)).strong());
                        ui.label(RichText::new(tr(body)).color(DIM));
                        ui.add_space(4.0);
                    }
                });
                if form.destination.is_empty() {
                    (can_go_on, why_not) = (false, "Choose where the backup should be kept.".into());
                } else if !std::path::Path::new(&form.destination).is_absolute() {
                    // `nas/Backups` would be a folder wherever GBackup was started, on this computer's own disk.
                    (can_go_on, why_not) = (false, "Give the whole path of the folder, from the drive on. A network share has to be connected first.".into());
                }
            }
            4 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("How often should it back up?")).size(16.0).strong());
                    ui.label(RichText::new(tr("It runs by itself. If the drive is not connected at that time, it waits and starts when it is.")).color(DIM));
                    if !self.at_login {
                        // Said here, where it matters: closed means no backups.
                        ui.add_space(4.0);
                        ui.checkbox(&mut form.at_login, tr("Start GBackup when I log in"));
                        ui.label(RichText::new(tr("Backups run while GBackup is open. Ticked, it starts by itself after a restart: quietly, with only its icon.")).color(DIM).small());
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let daily = match form.schedule {
                            Schedule::Daily { hour, minute } => Schedule::Daily { hour, minute },
                            _ => Schedule::Daily { hour: 12, minute: 0 },
                        };
                        egui::ComboBox::from_id_salt("wiz-schedule").selected_text(schedule_text(form.schedule)).show_ui(ui, |ui| {
                            for option in [daily, Schedule::Every { hours: 1 }, Schedule::Every { hours: 6 }, Schedule::Every { hours: 12 }, Schedule::Off] {
                                ui.selectable_value(&mut form.schedule, option, if option == Schedule::Off { tr("Only when I press the button") } else { schedule_text(option) });
                            }
                        });
                        if let Schedule::Daily { hour, minute } = form.schedule {
                            if let Some((h, m)) = time_field(ui, egui::Id::new("wiz-time"), hour, minute) {
                                form.schedule = Schedule::Daily { hour: h, minute: m };
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("How much history should it keep?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Each backup is a moment you can go back to. Old ones are thinned out so the backup does not grow for ever.")).color(DIM));
                    ui.add_space(4.0);
                    for (option, text) in [
                        (Retention::Smart, "Smart (recommended): everything from the last 2 days, then daily for a month, weekly for a year, monthly for ever"),
                        (Retention::Recent { days: 30, weeks: 12 }, "Recent only: daily for 30 days, then weekly for 12 weeks"),
                        (Retention::KeepAll, "Keep everything: nothing is ever removed"),
                    ] {
                        ui.radio_value(&mut form.retention, option, tr(text));
                    }
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Fast restore (optional)")).size(16.0).strong());
                    ui.checkbox(&mut form.fast, tr("Also keep a copy on this computer, so restores are instant and work offline"));
                    if form.fast {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut form.fast_path).desired_width(400.0).hint_text(tr("Folder for the local copy")));
                            if ui.button(tr("Choose…")).clicked() {
                                if let Some(d) = pick_folder("") {
                                    form.fast_path = d.join(format!("GBackup-fast-restore-{}", form.name)).display().to_string();
                                }
                            }
                            if ui.add_enabled(!form.fast_path.is_empty(), egui::Button::new(tr("Check space"))).clicked() {
                                let (plan, path, out, ctx) = (form.plan(), PathBuf::from(&form.fast_path), form.preview.clone(), ctx.clone());
                                std::thread::spawn(move || {
                                    let r = Config::load().and_then(|config| space::fast_restore_preview(&config, &plan, &path)).map_err(|e| e.to_string());
                                    if let Ok(mut o) = out.lock() {
                                        *o = Some(r);
                                    }
                                    ctx.request_repaint();
                                });
                            }
                        });
                        match form.preview.lock().ok().and_then(|p| p.clone()) {
                            Some(Ok(p)) => {
                                ui.label(RichText::new(tr(format!(
                                    "This will use up to {} on this computer. {} is free now{}.",
                                    human::bytes(p.estimated_bytes),
                                    human::bytes(p.free_bytes),
                                    match p.free_after_bytes {
                                        Some(a) => format!(", about {} afterwards", human::bytes(a)),
                                        None => ", which is not enough".into(),
                                    }
                                ))).color(if p.fits { GOOD } else { BAD }));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(tr(e)).color(BAD));
                            }
                            None => {
                                ui.label(RichText::new(tr("Press Check space to see how much room it needs before you turn it on.")).color(DIM).small());
                            }
                        }
                        if form.fast_path.is_empty() {
                            (can_go_on, why_not) = (false, "Choose a folder for the local copy, or untick fast restore.".into());
                        }
                    } else {
                        ui.label(RichText::new(tr("You can turn this on later. It uses disk space on this computer.")).color(DIM).small());
                    }
                });
            }
            _ => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Ready to create")).size(16.0).strong());
                    if form.checked_destination.1 {
                        ui.label(RichText::new(tr("There is a backup in that folder already, and this connects to it as it is. The folders, the schedule and the history chosen here are not used. Afterwards you can add folders and switch on Automatic on its page.")).color(WARN));
                        ui.add_space(6.0);
                    }
                    ui.add_space(4.0);
                    let room = label_room(ui, &["Name", "Protects", "Leaves out", "Kept at", "Runs", "History", "Fast restore"]);
                    {
                        row(ui, room, "Name", form.name.clone());
                        row(ui, room, "Protects", form.sources.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
                        let mut left_out: Vec<String> = gbackup_core::filters::LIBRARY.iter().filter(|f| form.filters.iter().any(|x| x == f.id)).map(|f| tr(f.name)).collect();
                        if form.skip_build_files {
                            left_out.push(tr("Developer build files"));
                        }
                        left_out.extend(form.excludes.iter().map(|e| e.trim_start_matches("**/").to_string()));
                        row(ui, room, "Leaves out", if left_out.is_empty() { tr("Nothing") } else { left_out.join(", ") });
                        row(ui, room, "Kept at", form.destination.clone());
                        row(ui, room, "Runs", if form.schedule == Schedule::Off { tr("Only when you press the button") } else { schedule_text(form.schedule) });
                        row(ui, room, "History", tr(form.retention.short()));
                        row(ui, room, "Fast restore", if form.fast { tf("On, at {}", &[&form.fast_path]) } else { tr("Off") });
                    }
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("One thing to do after you press Create")).strong().color(WARN));
                    ui.label(RichText::new(tr("GBackup will show you a recovery password. Write it down or save it in a password manager. It is the only way to open the backup if this computer is lost, and nobody can recover it for you.")).color(DIM));
                });
            }
        }

        ui.add_space(10.0);
        if let Some(e) = &form.error {
            ui.label(RichText::new(tr(e)).color(BAD));
        }
        if !can_go_on && !why_not.is_empty() {
            ui.label(RichText::new(tr(&why_not)).color(DIM));
        }
        ui.horizontal(|ui| {
            if form.step > 1 && ui.add(second(tr("Back"))).clicked() {
                form.step -= 1;
            }
            if form.step < PAGES.len() {
                // A rule typed and not yet added is meant too; one that cannot be used stays in the box.
                if primary(ui, "Next", can_go_on).clicked() && {
                    form.new_exclude = super::filters::add_typed(&mut form.excludes, &form.new_exclude);
                    form.new_exclude.is_empty()
                } {
                    form.step += 1;
                    form.error = None;
                }
            } else {
                create = primary(ui, "Create backup", can_go_on && !busy).clicked();
            }
            cancel = ui.add(second(tr("Cancel"))).clicked();
            if form.step == 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    want_connect = ui.add(second(ic(icon::PLUGS_CONNECTED, "I already have a backup"))).clicked();
                });
            }
        });

        if want_connect {
            self.pick_existing();
            return;
        }
        if cancel {
            self.form = None;
            return;
        }
        if create {
            let plan = form.plan();
            if form.at_login && form.schedule != Schedule::Off && !self.at_login && !form.checked_destination.1 {
                self.start_at_login(true);
            }
            let Some(form) = self.form.as_ref() else { return };
            let existing = engine::destination_holds_backup(&plan);
            let given = form.existing_password.clone();
            self.setting_up = self.form.take();
            let recovery = self.recovery.clone();
            let name = plan.name.clone();
            self.start(ctx, &name, "Setting up", move |_sink| {
                let mut config = Config::load().map_err(|e| e.to_string())?;
                if existing {
                    // An existing backup is connected to under its own name, so
                    // its points in time are found. It gets no schedule: this
                    // computer's folders may not be the ones it was made from.
                    engine::connect_existing(&mut config, std::path::Path::new(&plan.destination), &given).map_err(|e| e.to_string())?;
                    return Ok(tr("Connected to the existing backup. Its points in time are listed below. Automatic backup is off for it. If this computer should back up into it, switch it on under Automatic."));
                }
                let password = if existing { given } else { secrets::generate_password() };
                let mut plan = plan;
                plan.share = engine::share_of(&plan);
                config.add_plan(plan.clone()).map_err(|e| e.to_string())?;
                // Store the password before anything is made at the destination,
                // so a failure can never leave a backup nobody can open.
                secrets::set_password(&plan.name, &password)
                    .map_err(|e| format!("The backup was not created because its password could not be saved to the keychain ({e})."))?;
                if let Err(e) = engine::init_plan(&config, &plan, &password) {
                    let _ = secrets::delete_password(&plan.name);
                    return Err(e.to_string());
                }
                config.save().map_err(|e| e.to_string())?;
                gbackup_core::logfile::write(&format!("[{}] backup created, kept at {}", plan.name, plan.destination));
                if existing {
                    return Ok(tr("Connected to the existing backup. Its points in time are listed below. Automatic backup is off for it. If this computer should back up into it, switch it on under Automatic. Automatic backup is off for it. If this computer should back up into it, switch it on under Automatic."));
                }
                if let Ok(mut r) = recovery.lock() {
                    *r = Some((plan.name.clone(), password));
                }
                Ok(tr("Ready. Save the recovery password above, then make the first backup."))
            });
        }
    }
}
