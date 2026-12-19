//! The small helper that stands next to System Settings while the person
//! switches Full Disk Access on: macOS does not put an app in that list by
//! itself, so it offers GBackup's own icon to drag in, and says what is next.

use crate::*;
use gbackup_core::install;

pub(crate) const HELP_TITLE: &str = "GBackup helper";
const SIZE: egui::Vec2 = egui::vec2(500.0, 160.0);
/// System Settings can take a while to come up.
const PATIENCE_SECS: u64 = 20;

pub(crate) struct AccessHelp {
    since: Instant,
    /// System Settings has been seen: when it goes, so does the helper.
    seen: bool,
    looked: Option<Instant>,
    place: Option<egui::Pos2>,
}

impl AccessHelp {
    pub(crate) fn new() -> Self {
        Self { since: Instant::now(), seen: false, looked: None, place: None }
    }
}

/// Where the helper goes: under the window, beside it, or at the foot of the
/// screen, wherever it covers the least of the list.
pub(crate) fn beside(window: egui::Rect, screen: egui::Rect) -> egui::Pos2 {
    const GAP: f32 = 10.0;
    let x = (window.center().x - SIZE.x / 2.0).clamp(screen.left(), (screen.right() - SIZE.x).max(screen.left()));
    let y = window.center().y - SIZE.y / 2.0;
    if window.bottom() + GAP + SIZE.y <= screen.bottom() {
        egui::pos2(x, window.bottom() + GAP)
    } else if window.right() + GAP + SIZE.x <= screen.right() {
        egui::pos2(window.right() + GAP, y)
    } else if window.left() - GAP - SIZE.x >= screen.left() {
        egui::pos2(window.left() - GAP - SIZE.x, y)
    } else if window.top() - GAP - SIZE.y >= screen.top() {
        egui::pos2(x, window.top() - GAP - SIZE.y)
    } else {
        egui::pos2(x, screen.bottom() - SIZE.y)
    }
}

#[cfg(target_os = "macos")]
use crate::access_mac::{drag_out, settings_window};
#[cfg(not(target_os = "macos"))]
fn settings_window() -> Option<(egui::Rect, egui::Rect)> {
    None
}
#[cfg(not(target_os = "macos"))]
fn drag_out(_title: &str, _file: &std::path::Path) -> bool {
    false
}

/// A numbered step in a few words.
fn step(ui: &mut egui::Ui, n: u8, words: &str) {
    let (dot, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
    ui.painter().circle_filled(dot.center(), 11.0, ACCENT);
    ui.painter().text(dot.center(), egui::Align2::CENTER_CENTER, n.to_string(), egui::FontId::proportional(13.0), BG);
    ui.label(RichText::new(tr(words)).size(15.0).strong());
}

/// The row to click, looking as it does in System Settings.
fn settings_row(ui: &mut egui::Ui) {
    egui::Frame::new().fill(Color32::from_rgb(44, 44, 46)).corner_radius(7).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (tile, _) = ui.allocate_exact_size(egui::vec2(19.0, 19.0), egui::Sense::hover());
        ui.painter().rect_filled(tile, 5.0, Color32::from_rgb(142, 142, 147));
        ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, icon::HARD_DRIVE, egui::FontId::proportional(13.0), Color32::WHITE);
        ui.label(RichText::new(tr("Full Disk Access")).color(Color32::WHITE));
        ui.label(RichText::new(icon::CARET_RIGHT).color(DIM).small());
    });
}

/// GBackup's icon as something to pick up. True when a drag starts on it.
fn app_tile(ui: &mut egui::Ui, logo: &egui::TextureHandle) -> bool {
    let (rect, tile) = ui.allocate_exact_size(egui::vec2(112.0, 112.0), egui::Sense::drag());
    let hot = tile.hovered() || tile.dragged();
    ui.painter().rect(rect, 12.0, if hot { Color32::from_rgb(30, 46, 68) } else { CARD }, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
    let image = egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 10.0), egui::vec2(64.0, 64.0));
    egui::Image::new(logo).paint_at(ui, image);
    ui.painter().text(egui::pos2(rect.center().x, rect.bottom() - 15.0), egui::Align2::CENTER_CENTER, "GBackup", egui::FontId::proportional(13.0), TEXT);
    tile.on_hover_cursor(egui::CursorIcon::Grab).drag_started()
}

impl App {
    /// Draws the helper while it is wanted. Gives back true when the person says it is done.
    pub(crate) fn access_help_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(help) = self.access_help.as_mut() else { return false };
        if full_access() == Some(true) {
            self.access_help = None;
            self.show_window(ctx);
            return false;
        }
        if help.looked.is_none_or(|t| t.elapsed().as_millis() >= 400) {
            help.looked = Some(Instant::now());
            match settings_window() {
                Some((window, screen)) => {
                    help.seen = true;
                    help.place = Some(beside(window, screen));
                }
                None if help.seen || help.since.elapsed().as_secs() > PATIENCE_SECS => {
                    self.access_help = None;
                    return false;
                }
                None => {}
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
        // Nothing to stand beside yet.
        let Some(place) = help.place else { return false };
        let (mut done, mut close) = (false, false);
        let logo = self.logo.clone();
        let look = egui::ViewportBuilder::default()
            .with_title(HELP_TITLE)
            .with_inner_size(SIZE)
            .with_position(place)
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_active(false)
            .with_always_on_top();
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("access-help"), look, |ui, _class| {
            let frame = egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.5, ACCENT)).corner_radius(14).inner_margin(18);
            egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if app_tile(ui, &logo) {
                        if let Some(app) = install::target().and_then(|exe| install::bundle_of(&exe)) {
                            drag_out(HELP_TITLE, &app);
                        }
                    }
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 9.0;
                        ui.horizontal(|ui| {
                            step(ui, 1, "Click");
                            settings_row(ui);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                close = ui.add(egui::Button::new(icon::X).frame(false)).on_hover_text(tr("Close")).clicked();
                            });
                        });
                        ui.horizontal(|ui| {
                            step(ui, 2, "Drag this icon into the list");
                            ui.label(RichText::new(tr("or press +")).color(DIM));
                        });
                        done = primary(ui, &ic(icon::ARROW_CLOCKWISE, "Done. Reopen GBackup"), true).on_hover_text(tr("Already there? Just switch it on.")).clicked();
                    });
                });
            });
        });
        if close || done {
            self.access_help = None;
        }
        done
    }
}

#[cfg(test)]
mod help_tests {
    use super::*;

    #[test]
    fn stands_clear_of_the_list_where_there_is_room() {
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 25.0), egui::vec2(1512.0, 900.0));
        let at = |x: f32, y: f32, w: f32, h: f32| {
            let window = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
            let helper = egui::Rect::from_min_size(beside(window, screen), SIZE);
            assert!(screen.contains_rect(helper), "{helper:?} is off the screen");
            (helper, window)
        };
        let (helper, window) = at(400.0, 60.0, 740.0, 600.0);
        assert!(helper.top() > window.bottom());
        let (helper, window) = at(20.0, 60.0, 740.0, 820.0);
        assert!(helper.left() > window.right());
        let (helper, window) = at(760.0, 60.0, 740.0, 820.0);
        assert!(helper.right() < window.left());
        // No room anywhere: still on the screen.
        at(400.0, 40.0, 740.0, 870.0);
    }
}
