use crate::*;

impl App {
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(40.0, 40.0)));
            ui.label(RichText::new(tr("GBackup")).size(20.0).strong());
        });
        ui.add_space(6.0);
        ui.label(RichText::new(tr("BACKUPS")).size(11.0).color(DIM));
        ui.add_space(4.0);
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan.clone(), r.fraction())));
        let mut pick = None;
        let mut ask_remove = None;
        let mut job_click: Option<(Plan, JobAct)> = None;
        let mut ask_rename: Option<String> = None;
        for plan in &self.config.plans {
            let (_, color) = health(&self.config, plan);
            let selected = self.form.is_none() && self.selected.as_deref() == Some(plan.name.as_str());
            let fill = if selected { Color32::from_rgb(38, 43, 54) } else { Color32::TRANSPARENT };
            let (mut trash_at, mut pencil_at): (Option<egui::Rect>, Option<egui::Rect>) = (None, None);
            let job = self.job_state(&plan.name);
            let mut job_at: Vec<(JobAct, egui::Rect)> = Vec::new();
            let resp = egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    let working = running.as_ref().filter(|(name, _)| name == &plan.name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if let Some((_, frac)) = working {
                            let t = frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "…".into());
                            // Pause and Stop right here, without opening the backup.
                            job_at = job_row_icons(ui, job);
                            ui.label(RichText::new(tr(t)).color(ACCENT).small());
                        } else {
                            // Rename and remove, on every backup in the list.
                            // Drawn here; the click is read from the row below, which
                            // covers them, by where the pointer was.
                            trash_at = Some(row_icon(ui, icon::TRASH, BAD));
                            pencil_at = Some(row_icon(ui, icon::PENCIL_SIMPLE, Color32::WHITE));
                            // Start, one click from the list.
                            job_at = job_row_icons(ui, job);
                        }
                        // The name takes what is left and is cut short rather than pushed off the edge.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&plan.name).truncate());
                        });
                    });
                });
            });
            let mut hit = resp.response.interact(egui::Sense::click());
            let at = hit.hover_pos();
            let on = |r: Option<egui::Rect>| r.zip(at).is_some_and(|(r, p)| r.contains(p));
            let job_hit = job_at.iter().find(|(_, r)| on(Some(*r))).map(|(act, _)| *act);
            if let Some(act) = job_hit {
                hit = hit.on_hover_text(tr(act.hint()));
            } else if on(trash_at) {
                hit = hit.on_hover_text(tr("Remove this backup…"));
            } else if on(pencil_at) {
                hit = hit.on_hover_text(tr("Rename this backup…"));
            }
            if hit.clicked() {
                if let Some(act) = job_hit {
                    job_click = Some((plan.clone(), act));
                } else if on(trash_at) {
                    ask_remove = Some(plan.name.clone());
                } else if on(pencil_at) {
                    ask_rename = Some(plan.name.clone());
                } else {
                    pick = Some(plan.name.clone());
                }
            }
            hit.context_menu(|ui| {
                if ui.button(ic(icon::PENCIL_SIMPLE, "Rename this backup…")).clicked() {
                    ask_rename = Some(plan.name.clone());
                    ui.close();
                }
                if ui.button(ic(icon::TRASH, "Remove this backup…")).clicked() {
                    ask_remove = Some(plan.name.clone());
                    ui.close();
                }
            });
        }
        if let Some((plan, act)) = job_click {
            self.job_act(ctx, &plan, act);
        }
        if let Some(name) = ask_rename {
            self.renaming = Some((name.clone(), name, None));
        }
        if ask_remove.is_some() {
            self.pending_remove = ask_remove;
            self.remove_files = false;
        }
        if let Some(name) = pick {
            self.form = None;
            self.connect = None;
            self.browser = None;
            self.filter_edit = None;
            self.settings_open = false;
            self.revealed = None;
            self.selected = Some(name.clone());
            self.load_info(&name, ctx);
        }
        ui.add_space(8.0);
        if side_button(ui, icon::PLUS, "New backup", false).clicked() {
            self.settings_open = false;
                self.form = Some(new_plan_form(self.config.plans.is_empty()));
        }

        // Footer: three buttons of the same kind as the rest of the column.
        // (Laid out bottom-up, so the last one added sits highest.)
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            if self.config.settings.show_donate {
                let heart = side_button(ui, icon::HEART, "Donate", false).on_hover_text(tr("GBackup is free. A donation helps keep it that way. Right-click to hide this."));
                if heart.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(DONATE_URL));
                }
                let mut hide = false;
                heart.context_menu(|ui| {
                    if ui.button(tr("Hide the Donate button")).clicked() {
                        hide = true;
                        ui.close();
                    }
                });
                if hide {
                    self.config.settings.show_donate = false;
                    self.save_settings();
                }
            }
            if side_button(ui, icon::BUG, "Report a bug", false)
                .on_hover_text(tr("Copies the version, your system and the recent log, then opens the support page so you can paste them in."))
                .clicked()
            {
                self.report_bug(ctx);
            }
            let selected = self.settings_open;
            if let Some(v) = self.update.lock().ok().and_then(|u| u.clone()) {
                let label = ic(icon::ARROW_CIRCLE_UP, &tf("Update to version {}", &[&v]));
                if ui.add(egui::Button::new(RichText::new(label).color(Color32::BLACK)).fill(ACCENT).corner_radius(8).min_size(egui::vec2(ui.available_width(), 34.0))).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::update::DOWNLOAD_URL));
                }
            }
            if side_button(ui, icon::GEAR, "Settings", selected).clicked() {
                self.settings_open = !selected;
                self.at_login = gbackup_core::autostart::enabled();
                if self.settings_open {
                    self.form = None;
                    self.browser = None;
                    self.filter_edit = None;
                }
            }
            if let Some((text, at)) = &self.toast {
                if at.elapsed().as_secs() < 8 {
                    ui.label(RichText::new(tr(text)).size(12.0).color(GOOD));
                }
            }
        });
    }
}
