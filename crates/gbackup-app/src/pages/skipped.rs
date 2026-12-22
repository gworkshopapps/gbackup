//! "Skipped": what the last backup could not read, in a few names a person
//! knows, with the one thing to do about it.

use crate::*;
use gbackup_core::skipped::{self, Kind};

pub(crate) struct Skipped {
    plan: Plan,
    groups: Vec<(Kind, Vec<String>)>,
    total: usize,
    /// They were skipped because full access was off when that backup ran.
    locked_out: bool,
    /// The group whose paths are showing.
    open: Option<Kind>,
}

/// 1764 as "1,764", which is easier to take in.
pub(crate) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    digits.chars().enumerate().flat_map(|(i, c)| (i > 0 && (digits.len() - i) % 3 == 0).then_some(',').into_iter().chain([c])).collect()
}

fn look(kind: Kind) -> (&'static str, Color32) {
    let violet = Color32::from_rgb(170, 140, 255);
    match kind {
        Kind::Photos => (icon::IMAGES, Color32::from_rgb(255, 170, 70)),
        Kind::Messages | Kind::WhatsApp => (icon::CHAT_CIRCLE, GOOD),
        Kind::Mail => (icon::ENVELOPE_SIMPLE, ACCENT),
        Kind::Notes => (icon::NOTE, Color32::from_rgb(240, 205, 90)),
        Kind::Contacts => (icon::ADDRESS_BOOK, Color32::from_rgb(214, 160, 110)),
        Kind::CallHistory => (icon::PHONE, GOOD),
        Kind::PhoneBackups => (icon::DEVICE_MOBILE, violet),
        Kind::Browsers => (icon::COMPASS, Color32::from_rgb(110, 150, 255)),
        Kind::OtherApps => (icon::SQUARES_FOUR, violet),
        Kind::Files => (icon::FILE, DIM),
    }
}

impl App {
    pub(crate) fn open_skipped(&mut self, plan: &Plan) {
        let paths = skipped::load(&self.config, &plan.name);
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default();
        self.skipped = Some(Skipped { plan: plan.clone(), total: paths.len(), locked_out: skipped::was_locked_out(&paths, &home), groups: skipped::groups(&paths, &home), open: None });
    }

    pub(crate) fn skipped_dialog(&mut self, ctx: &egui::Context) {
        let Some(view) = &self.skipped else { return };
        let count = if view.total > 0 { view.total as u64 } else { self.config.state(&view.plan.name).last_unreadable };
        let access = full_access();
        let (reason, colour) = match (view.locked_out, access) {
            (true, Some(true)) => ("Access is on now. The next backup includes them.", GOOD),
            (_, Some(false)) => ("macOS keeps them locked until you turn on access.", WARN),
            _ => ("They were in use, or belong to the system or another user.", DIM),
        };
        let idle = !self.busy();
        let (mut close, mut turn_on, mut run, mut log) = (false, false, false, false);
        let mut open = view.open;
        dialog(ctx, "skipped", |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(if count == 1 { tr("1 item skipped") } else { tf("{} items skipped", &[&grouped(count)]) }).size(19.0).strong());
            ui.label(RichText::new(tr("Everything else is safely backed up.")).color(DIM));
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                for (kind, paths) in &view.groups {
                    let (rect, row) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
                    if row.hovered() {
                        ui.painter().rect_filled(rect, 8.0, Color32::from_rgb(38, 43, 54));
                    }
                    let (glyph, color) = look(*kind);
                    icon_tile(ui, egui::Rect::from_center_size(rect.left_center() + egui::vec2(22.0, 0.0), egui::vec2(30.0, 30.0)), glyph, color);
                    let text = |at: egui::Pos2, align, words: String, color| {
                        ui.painter().text(at, align, words, egui::FontId::proportional(14.0), color);
                    };
                    text(rect.left_center() + egui::vec2(50.0, 0.0), egui::Align2::LEFT_CENTER, tr(kind.name()), TEXT);
                    let shown = open == Some(*kind);
                    text(rect.right_center() - egui::vec2(12.0, 0.0), egui::Align2::RIGHT_CENTER, if shown { icon::CARET_DOWN } else { icon::CARET_RIGHT }.into(), DIM);
                    if paths.len() > 1 {
                        text(rect.right_center() - egui::vec2(34.0, 0.0), egui::Align2::RIGHT_CENTER, grouped(paths.len() as u64), DIM);
                    }
                    if row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        open = if shown { None } else { Some(*kind) };
                    }
                    if shown {
                        const MOST: usize = 100;
                        ui.indent(kind.name(), |ui| {
                            for path in paths.iter().take(MOST) {
                                ui.add(egui::Label::new(RichText::new(path).color(DIM).small()).truncate()).on_hover_text(path);
                            }
                            if paths.len() > MOST {
                                log |= ui.small_button(tr("The rest is in the log")).clicked();
                            }
                        });
                    }
                }
                if view.groups.is_empty() {
                    log |= ui.button(ic(icon::NOTEPAD, "Open the log")).clicked();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new(tr(reason)).color(colour));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if access == Some(false) {
                    turn_on = primary(ui, &ic(icon::LOCK_OPEN, "Turn on access"), true).clicked();
                } else if idle {
                    run = primary(ui, &ic(icon::PLAY, "Back Up Now"), true).clicked();
                }
                close = ui.add(egui::Button::new(tr("Close")).min_size(egui::vec2(90.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        if log {
            open_log();
        }
        if let Some(view) = self.skipped.as_mut() {
            view.open = open;
        }
        if close || turn_on || run {
            if let Some(view) = self.skipped.take() {
                if turn_on {
                    self.turn_on_access(ctx);
                } else if run {
                    self.request_backup(ctx, view.plan, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod skipped_tests {
    #[test]
    fn numbers_are_easy_to_read() {
        assert_eq!(["0", "999", "1,764", "1,234,567"], [0, 999, 1764, 1_234_567].map(super::grouped).each_ref().map(String::as_str));
    }
}
