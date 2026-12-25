use crate::*;

pub(crate) enum RowAct {
    Open(String),
    Restore(String),
    Versions(String),
}

/// One table of files and folders; returns what the user clicked.
pub(crate) fn file_rows(ui: &mut egui::Ui, entries: &[Entry], show_path: bool, busy: bool) -> Vec<RowAct> {
    let mut acts = Vec::new();
    if entries.is_empty() {
        ui.label(RichText::new(tr("Nothing here.")).color(DIM));
        return acts;
    }
    // A long name is cut short (the whole of it shows when the pointer rests on
    // it): left to its full length, one such name pushed the size, the date and
    // the Restore button of every row out of the window.
    let name_room = (ui.available_width() - 520.0).max(160.0);
    // As high as the buttons from the start, so names, sizes and dates sit on their line.
    let high = (ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y).max(ui.spacing().interact_size.y);
    egui::Grid::new("files").num_columns(5).spacing([20.0, 7.0]).min_row_height(high).striped(true).show(ui, |ui| {
        for e in entries {
            // Laid out like the buttons beside it, so the name sits on their line.
            ui.horizontal(|ui| {
                ui.set_max_width(name_room);
                ui.set_min_height(high);
                if e.is_dir {
                    if ui.add(egui::Button::new(ic_raw(icon::FOLDER, &e.name)).truncate()).on_hover_text(tr("Open this folder")).clicked() {
                        acts.push(RowAct::Open(e.path.clone()));
                    }
                } else {
                    ui.add(egui::Label::new(ic_raw(icon::FILE, &e.name)).truncate()).on_hover_text(&e.name);
                }
            });
            // The buttons come straight after the name: in a narrow window it is the date that is cut off, never a button.
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore…"))).clicked() {
                    acts.push(RowAct::Restore(e.path.clone()));
                }
                if !e.is_dir && ui.button(ic(icon::CLOCK_COUNTER_CLOCKWISE, "Versions")).clicked() {
                    acts.push(RowAct::Versions(e.path.clone()));
                }
            });
            for text in [if e.is_dir { String::new() } else { human::bytes(e.size) }, e.modified_unix.map(date_text).unwrap_or_default()] {
                ui.horizontal(|ui| {
                    ui.set_min_height(high);
                    ui.label(RichText::new(text).color(DIM));
                });
            }
            if show_path {
                let parent = e.path.rsplit_once(['/', '\\']).map(|(p, _)| p).unwrap_or("");
                ui.label(RichText::new(parent).color(DIM).small());
            }
            ui.end_row();
        }
    });
    acts
}

impl App {
    pub(crate) fn browse_load(&self, ctx: &egui::Context, path: Option<String>) {
        let Some(b) = &self.browser else { return };
        let (plan, snapshot, data, ctx) = (b.plan.clone(), b.snapshot.clone(), b.data.clone(), ctx.clone());
        if let Ok(mut d) = data.lock() {
            d.loading = true;
            d.found = None;
            d.versions = None;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::browse(&config, &plan, &snapshot, path.as_deref(), Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.listing = Some(result);
            }
            ctx.request_repaint();
        });
    }

    pub(crate) fn browse_find(&self, ctx: &egui::Context) {
        let Some(b) = &self.browser else { return };
        let (plan, snapshot, data, ctx, query) = (b.plan.clone(), b.snapshot.clone(), b.data.clone(), ctx.clone(), b.query.trim().to_string());
        if query.is_empty() {
            return;
        }
        if let Ok(mut d) = data.lock() {
            d.loading = true;
            d.versions = None;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::find(&config, &plan, &snapshot, &query, 300, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.found = Some(result);
            }
            ctx.request_repaint();
        });
    }

    pub(crate) fn browse_versions(&self, ctx: &egui::Context, path: String) {
        let Some(b) = &self.browser else { return };
        let (plan, data, ctx) = (b.plan.clone(), b.data.clone(), ctx.clone());
        if let Ok(mut d) = data.lock() {
            d.loading = true;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::file_versions(&config, &plan, &path, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.versions = Some((path, result));
            }
            ctx.request_repaint();
        });
    }

    /// Ask where to put it, then restore one file or folder from a point in time.
    pub(crate) fn restore_item(&mut self, ctx: &egui::Context, plan: Plan, snapshot: String, path: String) {
        let Some(target) = rfd::FileDialog::new().set_title(tr("Restore into this folder")).pick_folder().map(safe_restore_target) else { return };
        let name = plan.name.clone();
        self.browser = None;
        self.start(ctx, &name, "Restoring", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::restore(&config, &plan, &format!("{snapshot}:{path}"), &target, sink).map_err(|e| e.to_string())?;
            Ok(renamed_note(&r) + &tf("Restored {} ({}) to {}.", &[path.rsplit(['/', '\\']).next().unwrap_or(&path), &human::bytes(r.bytes), &r.target.display().to_string()]))
        });
    }

    /// The file browser: look inside one point in time, search it, restore one item.
    pub(crate) fn browser_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let Some(b) = self.browser.as_mut() else { return };
        // Once the first folder has loaded, pin the view to that exact point in
        // time (so "latest" cannot shift under the user) and take its date.
        if let Ok(d) = b.data.lock() {
            if let Some(Ok(l)) = &d.listing {
                b.snapshot = l.snapshot.clone();
                b.time_unix = l.time_unix;
            }
        }
        let (plan, snapshot, time_unix) = (b.plan.clone(), b.snapshot.clone(), b.time_unix);
        let mut go: Option<Option<String>> = None; // Some(None) = top folder
        let mut search = false;
        let mut close = false;
        let mut restore: Option<(String, String)> = None; // (snapshot, path)
        let mut versions_of: Option<String> = None;
        let mut clear_versions = false;

        ui.horizontal(|ui| {
            if ui.button(ic(icon::ARROW_LEFT, "Back")).clicked() {
                close = true;
            }
            ui.vertical(|ui| {
                ui.heading(tf("Files in {}", &[&plan.name]));
                if time_unix > 0 {
                    ui.label(RichText::new(tf("As they were on {}", &[&date_text(time_unix)])).color(DIM));
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut b.query).desired_width(320.0).hint_text(tr("Find a file or folder by name")));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(ic(icon::MAGNIFYING_GLASS, "Find")).clicked() || enter {
                search = true;
            }
        });
        permissions_note(ui);
        ui.add_space(6.0);

        let (loading, listing, found, versions) = match b.data.lock() {
            Ok(d) => (d.loading, d.listing.clone(), d.found.clone(), d.versions.clone()),
            Err(_) => (false, None, None, None),
        };

        // Versions of one file take over the view until dismissed.
        if let Some((path, result)) = versions {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Saved versions")).strong());
                    if ui.small_button(tr("Close")).clicked() {
                        clear_versions = true;
                    }
                });
                ui.label(RichText::new(&path).color(DIM).small());
                match result {
                    Err(e) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                    Ok(list) if list.is_empty() => {
                        ui.label(RichText::new(tr("No saved versions found.")).color(DIM));
                    }
                    Ok(list) => {
                        egui::Grid::new("versions").num_columns(3).spacing([22.0, 8.0]).striped(true).show(ui, |ui| {
                            for v in &list {
                                ui.label(date_text(v.time_unix));
                                ui.label(RichText::new(human::bytes(v.size)).color(DIM));
                                if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore this version…"))).clicked() {
                                    restore = Some((v.snapshot.clone(), path.clone()));
                                }
                                ui.end_row();
                            }
                        });
                        ui.label(RichText::new(tr("Each row is a different version. Backups where the file did not change are folded together.")).color(DIM).small());
                    }
                }
            });
            ui.add_space(6.0);
        }

        let mut acts: Vec<RowAct> = Vec::new();

        card(ui, |ui| {
            if loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr("Reading the backup…")).color(DIM));
                });
            } else if let Some(found) = found {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Search results")).strong());
                    if ui.small_button(tr("Back to folders")).clicked() {
                        go = Some(listing.as_ref().and_then(|l| l.as_ref().ok()).map(|l| l.path.clone()));
                    }
                });
                match found {
                    Ok(list) => {
                        if list.len() >= 300 {
                            ui.label(RichText::new(tr("Showing the first 300 matches. Type more of the name to narrow it.")).color(WARN).small());
                        }
                        acts.extend(file_rows(ui, &list, true, busy));
                    }
                    Err(e) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                }
            } else {
                match listing {
                    Some(Ok(l)) => {
                        // Breadcrumb from the top of the backup down to here.
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let top = l.root.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()).unwrap_or("Backup");
                            if ui.small_button(if top == "Backup" { tr(top) } else { top.to_string() }).clicked() {
                                go = Some(None);
                            }
                            let below = l.path.strip_prefix(&l.root).unwrap_or("").trim_start_matches(['/', '\\']);
                            let mut so_far = l.root.clone();
                            // Windows writes them with the other slash. On a Mac that can be part of a name.
                            let slash = if l.root.contains('\\') && !l.root.starts_with('/') { '\\' } else { '/' };
                            for part in below.split(slash).filter(|p| !p.is_empty()) {
                                so_far = format!("{}{slash}{}", so_far.trim_end_matches(slash), part);
                                ui.label(RichText::new("/").color(DIM));
                                if ui.small_button(part).clicked() {
                                    go = Some(Some(so_far.clone()));
                                }
                            }
                        });
                        ui.add_space(4.0);
                        acts.extend(file_rows(ui, &l.entries, false, busy));
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                    None => {}
                }
            }
        });

        for act in acts {
            match act {
                RowAct::Open(path) => go = Some(Some(path)),
                RowAct::Restore(path) => restore = Some((snapshot.clone(), path)),
                RowAct::Versions(path) => versions_of = Some(path),
            }
        }
        if close {
            self.browser = None;
            return;
        }
        if clear_versions {
            if let Some(b) = &self.browser {
                if let Ok(mut d) = b.data.lock() {
                    d.versions = None;
                }
            }
        }
        if search {
            self.browse_find(ctx);
        }
        if let Some(path) = go {
            self.browse_load(ctx, path);
        }
        if let Some(path) = versions_of {
            self.browse_versions(ctx, path);
        }
        if let Some((snap, path)) = restore {
            self.restore_item(ctx, plan, snap, path);
        }
    }
}

/// Windows only: said before a restore, not after it.
pub(crate) fn permissions_note(ui: &mut egui::Ui) {
    if cfg!(windows) {
        ui.label(RichText::new(tr("Windows: restored files get the permissions of the folder you put them in. A file only you could open may then be open to others who use this computer.")).color(DIM).small());
    }
}

/// What a restore says first when some names had to change.
pub(crate) fn renamed_note(r: &engine::RestoreReport) -> String {
    if r.renamed == 0 { String::new() } else { tf("{} files or folders got a similar name, because theirs cannot be used here.", &[&r.renamed.to_string()]) + " " }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_name_sits_on_the_line_of_its_buttons() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|s| s.spacing.button_padding = egui::vec2(14.0, 8.0));
        let entry = Entry { name: "f1.bin".into(), path: "/f1.bin".into(), is_dir: false, size: 8_000_000, modified_unix: None };
        let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), ..Default::default() };
        let mut middle = std::collections::BTreeMap::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input(), |ui| {
                file_rows(ui, std::slice::from_ref(&entry), false, false);
            });
            for shape in &out.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    for what in ["f1.bin", "Versions", "8.0 MB"] {
                        if t.galley.text().contains(what) {
                            middle.insert(what, t.pos.y + t.galley.rect.center().y);
                        }
                    }
                }
            }
            out.textures_delta.clear();
        }
        assert_eq!(middle.len(), 3, "{middle:?}");
        assert!(middle.values().all(|y| (y - middle["Versions"]).abs() < 2.0), "not on one line: {middle:?}");
    }
}
