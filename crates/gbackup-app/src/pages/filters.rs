use crate::*;

/// The tick boxes for what a backup leaves out. Shared by the walkthrough and
/// by "Change" on an existing backup.
pub(crate) fn filter_picker(ui: &mut egui::Ui, skip_build: &mut bool, filters: &mut Vec<String>, excludes: &mut Vec<String>, new_exclude: &mut String) {
    let toggle = |ui: &mut egui::Ui, on: &mut bool, name: &str, what: &str, examples: &str| {
        ui.checkbox(on, RichText::new(tr(name)).strong());
        ui.indent(name, |ui| {
            ui.label(RichText::new(tr(what)).color(DIM));
            ui.label(RichText::new(tr(format!("For example: {examples}"))).color(DIM).small());
        });
        ui.add_space(2.0);
    };
    ui.label(RichText::new(tr("Your own")).strong());
    ui.label(RichText::new(tr("Leave out one folder or file by choosing it, or type a name or a file type like *.psd to leave out everywhere. Several at once: separate them with commas, or paste a list.")).color(DIM).small());
    ui.add_space(2.0);
    let add = |excludes: &mut Vec<String>, text: &str| {
        // One rule per line; commas and semicolons separate rules too.
        for piece in text.split(['\n', '\r', ',', ';']) {
            if let Some(p) = gbackup_core::filters::normalize(piece) {
                if !excludes.contains(&p) {
                    excludes.push(p);
                }
            }
        }
    };
    ui.horizontal_wrapped(|ui| {
        if ui.button(ic(icon::FOLDER, "Leave out a folder…")).clicked() {
            for dir in rfd::FileDialog::new().pick_folders().unwrap_or_default() {
                add(excludes, &exact_path(&dir));
            }
        }
        if ui.button(ic(icon::FILE, "Leave out a file…")).clicked() {
            for file in rfd::FileDialog::new().pick_files().unwrap_or_default() {
                add(excludes, &exact_path(&file));
            }
        }
        if ui.button(ic(icon::CLIPBOARD_TEXT, "Paste rules")).on_hover_text(tr("Adds every line of the text you copied as a rule.")).clicked() {
            if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                add(excludes, &text);
            }
        }
        if ui.add_enabled(!excludes.is_empty(), egui::Button::new(ic(icon::COPY, "Copy rules"))).on_hover_text(tr("Copies your rules, one per line, to paste into another backup or computer.")).clicked() {
            ui.ctx().copy_text(excludes.iter().map(|p| rule_text(p)).collect::<Vec<_>>().join("\n"));
        }
    });
    ui.horizontal(|ui| {
        let field = ui.add(egui::TextEdit::singleline(new_exclude).desired_width(260.0).hint_text(tr("Old Stuff   or   *.psd")));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button(ic(icon::PLUS, "Add")).clicked() || enter {
            add(excludes, new_exclude);
            new_exclude.clear();
        }
    });
    let mut remove = None;
    for (i, pattern) in excludes.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button(ic(icon::X, "Remove")).clicked() {
                remove = Some(i);
            }
            ui.add(egui::Label::new(RichText::new(rule_text(pattern)).monospace().size(12.5)).truncate());
        });
    }
    if let Some(i) = remove {
        excludes.remove(i);
    }
    ui.add_space(6.0);
    ui.separator();
    ui.label(RichText::new(tr("Ready-made")).strong());
    for f in gbackup_core::filters::LIBRARY {
        let mut on = filters.iter().any(|x| x == f.id);
        let before = on;
        toggle(ui, &mut on, f.name, f.description, f.examples());
        if on != before {
            if on {
                filters.push(f.id.to_string());
            } else {
                filters.retain(|x| x != f.id);
            }
        }
    }
    toggle(
        ui,
        skip_build,
        "Developer build files",
        "Dependency folders and compiler output that tools rebuild. Your source code is always kept.",
        "node_modules, Rust target folders, Python virtual environments",
    );
}

/// A rule as the person wrote it: the stored pattern without its "anywhere" prefix.
pub(crate) fn rule_text(pattern: &str) -> String {
    pattern.trim_start_matches("**/").to_string()
}

/// A chosen folder or file as a rule that matches only that one.
pub(crate) fn exact_path(path: &std::path::Path) -> String {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = full.display().to_string();
    // Windows spells canonical paths with a prefix the rules do not use.
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

impl App {
    /// Change what an existing backup leaves out.
    pub(crate) fn filter_edit_ui(&mut self, ui: &mut egui::Ui) {
        let Some((plan, skip_build, filters, excludes, new_exclude)) = self.filter_edit.as_mut() else { return };
        let mut done = None;
        ui.heading(tf("What \"{}\" leaves out", &[&plan]));
        ui.label(RichText::new(tr("Changes apply from the next backup. Files already backed up stay in the older points in time.")).color(DIM));
        ui.add_space(8.0);
        card(ui, |ui| filter_picker(ui, skip_build, filters, excludes, new_exclude));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary(ui, "Save", true).clicked() {
                done = Some(true);
            }
            if ui.button(tr("Cancel")).clicked() {
                done = Some(false);
            }
        });
        if let Some(save) = done {
            if save {
                if let Ok(mut fresh) = Config::load() {
                    if let Ok(p) = fresh.plan_mut(plan) {
                        p.skip_build_files = *skip_build;
                        p.filters = filters.clone();
                        p.excludes = excludes.clone();
                    }
                    if fresh.save().is_ok() {
                        self.config = fresh;
                    }
                }
            }
            self.filter_edit = None;
        }
    }
}
