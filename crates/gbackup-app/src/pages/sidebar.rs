use crate::*;

impl App {
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(40.0, 40.0)));
            ui.label(RichText::new(tr("GBackup")).size(20.0).strong());
        });
        ui.add_space(12.0);
        ui.label(RichText::new(tr("BACKUPS")).size(11.0).color(DIM));
        ui.add_space(4.0);
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none() && r.kind != CHECKING).map(|r| (r.plan.clone(), r.fraction())));
        let mut pick = None;
        let mut ask_remove = None;
        let mut job_click: Option<(Plan, JobAct)> = None;
        let mut ask_rename: Option<String> = None;
        // Many backups scroll; the buttons below stay in the window.
        egui::ScrollArea::vertical().max_height((ui.available_height() - 210.0).max(110.0)).show(ui, |ui| {
        for plan in &self.config.plans {
            let (_, color) = health(&self.config, plan);
            // Marked only while its own page (or its file browser) is what the right side shows.
            let selected = self.form.is_none() && self.connect.is_none() && !self.settings_open && self.selected.as_deref() == Some(plan.name.as_str());
            // Painted once the pointer's place is known: a row looks pressable,
            // lights up under the pointer, and the open one is marked.
            let backdrop = ui.painter().add(egui::Shape::Noop);
            let quiet = if selected { Color32::from_rgb(190, 214, 238) } else { DIM };
            let (mut trash_at, mut pencil_at): (Option<egui::Rect>, Option<egui::Rect>) = (None, None);
            let job = self.job_state(&plan.name);
            let mut job_at: Vec<(JobAct, egui::Rect)> = Vec::new();
            let resp = egui::Frame::new().corner_radius(8).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // As high as its two lines from the start: the dot and the icons then sit in the middle of the row.
                    ui.set_min_height(ui.text_style_height(&egui::TextStyle::Body) + 1.0 + ui.fonts_mut(|f| f.row_height(&egui::FontId::proportional(11.0))));
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    let working = running.as_ref().filter(|(name, _)| name == &plan.name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if let Some((_, frac)) = working {
                            let t = frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "…".into());
                            // Pause and Stop right here, without opening the backup.
                            job_at = job_row_icons(ui, job, quiet);
                            ui.label(RichText::new(tr(t)).color(if selected { Color32::WHITE } else { ACCENT }).small());
                        } else {
                            // Rename and remove, on every backup in the list.
                            // Drawn here; the click is read from the row below, which
                            // covers them, by where the pointer was.
                            trash_at = Some(row_icon(ui, icon::TRASH, quiet, if selected { Color32::from_rgb(255, 170, 170) } else { BAD }));
                            pencil_at = Some(row_icon(ui, icon::PENCIL_SIMPLE, quiet, Color32::WHITE));
                            // Start, one click from the list.
                            job_at = job_row_icons(ui, job, quiet);
                        }
                        // The name takes what is left and is cut short rather than pushed off the edge.
                        // Under it, how long ago its last backup was.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let name = RichText::new(&plan.name);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add(egui::Label::new(if selected { name.strong().color(Color32::WHITE) } else { name }).truncate().selectable(false));
                                let ago = match self.config.state(&plan.name).last_success_unix {
                                    Some(t) => tr(human::ago(Some(t))),
                                    None => tr("no backup yet"),
                                };
                                ui.add(egui::Label::new(RichText::new(ago).size(11.0).color(quiet)).truncate().selectable(false));
                            });
                        });
                    });
                });
            });
            let mut hit = resp.response.interact(egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            row_backdrop(ui, backdrop, hit.rect, selected, hit.hovered());
            ui.add_space(2.0);
            // For who cannot see the row: its name and how the backup is doing.
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{}, {}", plan.name, tr(health(&self.config, plan).0))));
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
        });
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
            self.leave_form();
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
            self.run_cmd(ctx, Cmd::NewBackup);
        }

        // Footer, laid out bottom-up (the last one added sits highest):
        // Settings at the very bottom, then Report a bug and Donate side by
        // side and smaller, then news of an update.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            let selected = self.settings_open;
            if side_button(ui, icon::GEAR, "Settings", selected).clicked() {
                if selected {
                    self.settings_open = false;
                } else {
                    self.run_cmd(ctx, Cmd::Settings);
                }
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().button_padding = egui::vec2(5.0, 3.0);
                let bug = ui
                    .add(egui::Button::new(RichText::new(ic(icon::BUG, "Report a bug")).size(11.5)).corner_radius(6))
                    .on_hover_text(tr("Copies the version, your system and the recent log, then opens the support page so you can paste them in."));
                if bug.clicked() {
                    self.report_bug(ctx);
                }
                if self.config.settings.show_donate {
                    let (donate, closed) = callout_closable(
                        ui,
                        ic(icon::HEART, "Donate"),
                        DONATE,
                        &tr("GBackup is free. A donation helps keep it that way."),
                        &tr("Hide the Donate button. Donating stays in the Help menu."),
                    );
                    if donate.clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(DONATE_URL));
                    }
                    if closed {
                        self.config.settings.show_donate = false;
                        self.save_settings();
                    }
                }
            });
            self.update_button(ui, ctx);
            if let Some((text, at)) = &self.toast {
                if at.elapsed().as_secs() < 8 {
                    ui.label(RichText::new(tr(text)).size(12.0).color(TEXT));
                }
            }
        });
    }
}
