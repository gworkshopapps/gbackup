use crate::*;

/// A label with an icon in front of it, in the current language.
pub(crate) fn ic(icon: &str, text: &str) -> String {
    format!("{icon}  {}", tr(text))
}

/// The same for a name that must be shown as it is (a file, a folder, a drive).
pub(crate) fn ic_raw(icon: &str, name: &str) -> String {
    format!("{icon}  {name}")
}

/// A date and time. English gets the familiar form; other languages get the
/// plain year-month-day form everyone reads the same way.
pub(crate) fn date_text(unix: i64) -> String {
    if i18n::current() == "en" {
        human::date(unix)
    } else {
        chrono::DateTime::from_timestamp(unix, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d  %H:%M").to_string())
            .unwrap_or_default()
    }
}

/// "today 8:14 AM", "yesterday 11:50 PM", and from then on the date. By the
/// calendar of this computer: ten minutes after midnight, 11:50 PM was yesterday.
pub(crate) fn day_text(unix: i64) -> String {
    day_text_at(unix, chrono::Local::now())
}

fn day_text_at<Z: chrono::TimeZone>(unix: i64, now: chrono::DateTime<Z>) -> String
where
    Z::Offset: std::fmt::Display,
{
    let Some(then) = chrono::DateTime::from_timestamp(unix, 0).map(|t| t.with_timezone(&now.timezone())) else { return String::new() };
    let time = then.format(if i18n::current() == "en" { "%-I:%M %p" } else { "%H:%M" }).to_string();
    match (now.date_naive() - then.date_naive()).num_days() {
        0 => tf("today {}", &[&time]),
        1 => tf("yesterday {}", &[&time]),
        -1 => tf("tomorrow {}", &[&time]),
        _ => date_text(unix),
    }
}

/// The same without the year when it is this one, for narrow places.
pub(crate) fn short_date(unix: i64) -> String {
    let year = chrono::Local::now().format("%Y").to_string();
    let full = date_text(unix);
    full.strip_prefix(&format!("{year}-")).map(str::to_string).unwrap_or_else(|| full.replace(&format!(", {year}"), ""))
}

pub(crate) fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0, LINE))
        .corner_radius(10)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A time of day that can be typed ("1:30 PM", "13:30", "9") or picked from
/// the list beside it. Returns the new time once it is a real one: on Enter,
/// on leaving the field, or on a pick.
pub(crate) fn time_field(ui: &mut egui::Ui, id: egui::Id, hour: u8, minute: u8) -> Option<(u8, u8)> {
    let shown = clock_text(hour, minute);
    // What is being typed lives here until it is accepted or abandoned.
    let mut text: String = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| shown.clone());
    let unreadable = schedule::parse_clock(&text).is_none();
    let field = ui.add(
        egui::TextEdit::singleline(&mut text).desired_width(92.0).text_color(if unreadable { BAD } else { Color32::WHITE }),
    ).on_hover_text(tr("Type a time, such as 1:30 PM or 13:30"));
    let mut result = None;
    if field.lost_focus() {
        // Enter or clicking away: take it if it is a time, otherwise put the old one back.
        result = schedule::parse_clock(&text).filter(|t| *t != (hour, minute));
        ui.data_mut(|d| d.remove::<String>(id));
    } else if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    let mut picked = (hour, minute);
    egui::ComboBox::from_id_salt(id.with("list")).width(18.0).selected_text("").show_ui(ui, |ui| {
        for h in 0..24u8 {
            for m in [0u8, 30] {
                ui.selectable_value(&mut picked, (h, m), clock_text(h, m));
            }
        }
    });
    if picked != (hour, minute) {
        result = Some(picked);
    }
    result
}

/// The one button used down the left column: full width, icon then label,
/// lit when it is the page being shown.
pub(crate) fn side_button(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let fill = if selected { OPEN_ROW } else { Color32::from_rgb(38, 43, 54) };
    ui.add(egui::Button::new(ic(icon, label)).fill(fill).corner_radius(8).min_size(egui::vec2(ui.available_width(), 34.0)))
}

pub(crate) fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(tr(text)).color(Color32::from_rgb(8, 28, 20)).strong())
            .fill(ACCENT)
            .corner_radius(8)
            .min_size(egui::vec2(140.0, 36.0)),
    )
}

/// The room the widest of these labels needs, so that the values beside them start on one line.
pub(crate) fn label_room(ui: &egui::Ui, labels: &[&str]) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    labels.iter().map(|l| ui.painter().layout_no_wrap(tr(l), font.clone(), DIM).size().x.ceil()).fold(0.0, f32::max)
}

/// How high the first line of a value is, for `detail`: words, a small button, a list to choose from.
pub(crate) const WORDS: f32 = 16.0;
pub(crate) const SMALL: f32 = 26.0;
pub(crate) const LIST: f32 = 30.0;

/// One line of a list of facts: the label at the left, level with the first
/// line of its value however long that is, and the value over all the room left.
pub(crate) fn detail<R>(ui: &mut egui::Ui, room: f32, label: &str, high: f32, value: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(room, high), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_size(egui::vec2(room, high));
            ui.label(RichText::new(tr(label)).color(DIM));
        });
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            value(ui)
        })
        .inner
    })
    .inner
}

pub(crate) fn row(ui: &mut egui::Ui, room: f32, label: &str, value: impl Into<egui::WidgetText>) {
    detail(ui, room, label, WORDS, |ui| ui.label(value));
}

/// A button for use among text: lower than the others, never flat.
pub(crate) fn small(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).size(12.5)).small().corner_radius(6).min_size(egui::vec2(0.0, SMALL))
}

/// The quieter button beside the main one (Cancel, Back), as high as that.
pub(crate) fn second(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(text.into()).corner_radius(8).min_size(egui::vec2(90.0, 36.0))
}

/// Words that must stay on one line: set smaller where they are too long for it, never broken in two.
pub(crate) fn fitted(ui: &mut egui::Ui, words: &str, size: f32, color: Color32) {
    let (wide, room) = (ui.painter().layout_no_wrap(words.to_string(), egui::FontId::proportional(size), color).size().x, ui.available_width());
    let fits = if wide > room { (size * room / wide * 0.99).max(12.0) } else { size };
    // The line keeps its height, so what is under it stays level with its neighbours.
    ui.allocate_ui_with_layout(egui::vec2(room, size * 1.2), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_height(size * 1.2);
        ui.label(RichText::new(words).size(fits).strong().color(color));
    });
}

/// An icon with the middle of what is drawn at `center`. (Set as text it hangs
/// a little low: the line it stands on is made for letters.)
pub(crate) fn paint_icon(painter: &egui::Painter, center: egui::Pos2, glyph: &str, size: f32, color: Color32) {
    let drawn = painter.layout_no_wrap(glyph.into(), egui::FontId::proportional(size), color);
    painter.galley(center - drawn.mesh_bounds.center().to_vec2(), drawn, color);
}

/// A time of day: "6:00 PM" in English, "18:00" everywhere else.
pub(crate) fn clock_text(hour: u8, minute: u8) -> String {
    if i18n::current() == "en" { schedule::clock(hour, minute) } else { format!("{hour:02}:{minute:02}") }
}

/// How often a backup runs, in the current language.
pub(crate) fn schedule_text(s: Schedule) -> String {
    match s {
        Schedule::Daily { hour, minute } => tf("Every day at {}", &[&clock_text(hour, minute)]),
        _ => tr(s.describe()),
    }
}

/// `n` figures side by side, or two by two where each would get too little room for its words.
pub(crate) fn figures(ui: &mut egui::Ui, n: usize, mut one: impl FnMut(&mut egui::Ui, usize)) {
    let across = if ui.available_width() / (n as f32) < 145.0 { 2 } else { n };
    for first in (0..n).step_by(across) {
        ui.add_space(if first > 0 { 8.0 } else { 0.0 });
        ui.columns(across, |cols| {
            for (i, col) in cols.iter_mut().enumerate().take(n - first) {
                one(col, first + i);
            }
        });
    }
}

/// One headline figure. Plain by default; coloured only when it needs attention.
pub(crate) fn cell(ui: &mut egui::Ui, label: &str, big: &str, small: &str, attention: Option<Color32>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(tr(label)).size(12.0).color(DIM));
        fitted(ui, &tr(big), 21.0, attention.unwrap_or(TEXT));
        ui.label(RichText::new(tr(small)).size(12.0).color(DIM));
    });
}

/// A rounded, softly coloured square with an icon in it.
pub(crate) fn icon_tile(ui: &egui::Ui, rect: egui::Rect, glyph: &str, color: Color32) {
    ui.painter().rect(rect, rect.width() * 0.24, color.gamma_multiply(0.16), egui::Stroke::new(1.0, color.gamma_multiply(0.45)), egui::StrokeKind::Inside);
    paint_icon(ui.painter(), rect.center(), glyph, rect.width() * 0.52, color);
}

/// A solid button that opens an explanation; yellow when it matters to the person.
pub(crate) fn see_button(ui: &mut egui::Ui, words: &str, attention: bool) -> bool {
    let (fill, ink) = if attention { (WARN, BG) } else { (Color32::from_rgb(54, 61, 76), Color32::WHITE) };
    let text = RichText::new(format!("{}  {}", tr(words), icon::CARET_RIGHT)).strong().color(ink);
    ui.add(egui::Button::new(text).fill(fill).corner_radius(7).wrap_mode(egui::TextWrapMode::Extend)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A figure with a button under it.
pub(crate) fn cell_button(ui: &mut egui::Ui, label: &str, big: &str, small: &str, attention: bool) -> bool {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(tr(label)).size(12.0).color(DIM));
        fitted(ui, &tr(big), 21.0, if attention { WARN } else { TEXT });
        see_button(ui, small, attention)
    })
    .inner
}

/// A lit blue dot with a soft haze, used to mark "now" on the gauge and the graph.
pub(crate) fn glow_dot(painter: &egui::Painter, at: egui::Pos2, radius: f32) {
    for (scale, alpha) in [(3.2, 0.07), (2.4, 0.12), (1.7, 0.22)] {
        painter.circle_filled(at, radius * scale, ACCENT.gamma_multiply(alpha));
    }
    painter.circle_filled(at, radius, ACCENT);
    painter.circle_filled(at, radius * 0.45, Color32::from_rgb(214, 240, 255));
}

/// Ring gauge with the percentage in the middle (or a sweeping arc while the size is unknown).
pub(crate) fn gauge(ui: &mut egui::Ui, fraction: Option<f32>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let painter = ui.painter();
    // The track is a wide dark channel; the progress line is narrower and
    // sits inside it, with rounded ends, so it never spills past the ring.
    const TRACK: f32 = 14.0;
    const LINE: f32 = 7.0;
    let (c, r) = (rect.center(), size / 2.0 - 12.0);
    let point = |angle: f32| {
        let a = angle - std::f32::consts::FRAC_PI_2;
        c + egui::vec2(a.cos(), a.sin()) * r
    };
    // Both rings are built as filled bands between an inner and an outer
    // radius, measured from the same centre line. Stroked lines are not used
    // here: a stroke can sit to one side of its path, which left the progress
    // line off-centre in the track.
    // A hand-built mesh gets no smoothing from the painter, so each band
    // fades out over one screen pixel at its inner and outer edge.
    let feather = 1.0 / ui.ctx().pixels_per_point();
    let band = |from: f32, to: f32, width: f32, color: Color32| {
        let n = (((to - from).abs() * r / 1.5) as usize).max(4);
        let half = width / 2.0;
        let rings = [
            (r - half - feather / 2.0, Color32::TRANSPARENT),
            (r - half + feather / 2.0, color),
            (r + half - feather / 2.0, color),
            (r + half + feather / 2.0, Color32::TRANSPARENT),
        ];
        let mut mesh = egui::Mesh::default();
        for i in 0..=n {
            let a = from + (to - from) * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
            let dir = egui::vec2(a.cos(), a.sin());
            for (radius, shade) in rings {
                mesh.colored_vertex(c + dir * radius, shade);
            }
            if i > 0 {
                let k = (i as u32) * 4;
                for ring in 0..3 {
                    let (a0, a1, b0, b1) = (k - 4 + ring, k - 3 + ring, k + ring, k + 1 + ring);
                    mesh.add_triangle(a0, a1, b0);
                    mesh.add_triangle(a1, b0, b1);
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    };
    band(0.0, std::f32::consts::TAU, TRACK, Color32::from_rgb(43, 49, 63));
    let arc = |from: f32, to: f32| {
        band(from, to, LINE, ACCENT);
        // Rounded ends.
        painter.circle_filled(point(from), LINE / 2.0, ACCENT);
        painter.circle_filled(point(to), LINE / 2.0, ACCENT);
    };
    let tau = std::f32::consts::TAU;
    match fraction {
        Some(f) => {
            if f > 0.0 {
                arc(0.0, tau * f);
                glow_dot(painter, point(tau * f), 5.0);
            }
            painter.text(
                c + egui::vec2(0.0, -4.0),
                egui::Align2::CENTER_CENTER,
                format!("{:.0}%", f * 100.0),
                egui::FontId::proportional(size * 0.27),
                TEXT,
            );
            painter.text(c + egui::vec2(0.0, size * 0.19), egui::Align2::CENTER_CENTER, tr("complete"), egui::FontId::proportional(12.0), DIM);
        }
        None => {
            let t = ui.input(|i| i.time) as f32 * 2.4;
            arc(t, t + 1.5);
            painter.text(c, egui::Align2::CENTER_CENTER, tr("working"), egui::FontId::proportional(14.0), DIM);
        }
    }
}

/// Filled line graph of recent speed.
pub(crate) fn sparkline(ui: &mut egui::Ui, values: &[f32], height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, Color32::from_rgb(20, 23, 29));
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, Color32::from_rgb(30, 35, 44)));
    }
    if values.len() < 2 {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, tr("measuring speed"), egui::FontId::proportional(12.0), DIM);
        return;
    }
    let max = values.iter().cloned().fold(1.0f32, f32::max) * 1.15;
    let n = values.len();
    let pts: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| egui::pos2(rect.left() + (rect.width() - 10.0) * i as f32 / (n - 1) as f32, rect.bottom() - 3.0 - (rect.height() - 8.0) * (v / max)))
        .collect();
    for w in pts.windows(2) {
        painter.add(egui::Shape::convex_polygon(
            vec![w[0], w[1], egui::pos2(w[1].x, rect.bottom()), egui::pos2(w[0].x, rect.bottom())],
            ACCENT.gamma_multiply(0.16),
            egui::Stroke::NONE,
        ));
    }
    painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(2.0, ACCENT)));
    if let Some(last) = pts.last() {
        glow_dot(painter, *last, 3.5);
    }
}

pub(crate) fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(tr(label)).size(10.5).color(DIM));
        fitted(ui, &tr(value), 15.0, TEXT);
    });
}

/// Bars of new data added by each recent backup.
pub(crate) fn history_chart(ui: &mut egui::Ui, snaps: &[SnapshotInfo]) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Backup history")).strong());
        ui.label(RichText::new(tr("new data sent each time")).color(DIM).small());
    });
    let recent: Vec<&SnapshotInfo> = snaps.iter().rev().take(40).rev().collect();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 64.0), egui::Sense::hover());
    let max = recent.iter().filter_map(|s| s.bytes_added).max().unwrap_or(1).max(1) as f32;
    let slot = (rect.width() / recent.len().max(12) as f32).min(44.0);
    let hover = ui.input(|i| i.pointer.hover_pos());
    for (i, s) in recent.iter().enumerate() {
        let added = s.bytes_added.unwrap_or(0) as f32;
        // Square-root scale keeps small backups visible next to a big first one.
        let h = 6.0 + (rect.height() - 8.0) * (added / max).sqrt();
        let x = rect.left() + slot * i as f32;
        let bar = egui::Rect::from_min_max(egui::pos2(x + 3.0, rect.bottom() - h), egui::pos2(x + slot - 3.0, rect.bottom()));
        let hot = hover.is_some_and(|p| p.x >= x && p.x < x + slot && rect.contains(p));
        ui.painter().rect_filled(bar, 3.0, if hot { Color32::WHITE } else if s.fast_restore { GOOD } else { ACCENT });
        if hot {
            egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), egui::Id::unique("gbackup-history"), egui::PopupAnchor::Pointer).show(|ui| {
                ui.label(date_text(s.time_unix));
                ui.label(tf("{} new data", &[&human::bytes(s.bytes_added.unwrap_or(0))]));
            });
        }
    }
}

/// Something asking for attention (Donate, an update is out): solid colour,
/// dark bold text. The same component as in the other GWorkshop apps.
pub(crate) fn callout(text: impl Into<String>, fill: Color32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).strong().size(11.5).color(Color32::from_gray(16))).fill(fill)
}

/// A callout that can be put away: one solid button with a small x at its
/// right end (two halves drawn flush). Gives back the callout's response and
/// whether the x was pressed. `tip` and `close_tip` are their hover words.
pub(crate) fn callout_closable(ui: &mut egui::Ui, text: impl Into<String>, fill: Color32, tip: &str, close_tip: &str) -> (egui::Response, bool) {
    let round = 6;
    let left = egui::CornerRadius { nw: round, sw: round, ne: 0, se: 0 };
    let right = egui::CornerRadius { nw: 0, sw: 0, ne: round, se: round };
    let text = text.into();
    let gap = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;
    let main = ui.add(callout(text, fill).corner_radius(left)).on_hover_text(tip);
    let pad = ui.spacing().button_padding;
    ui.spacing_mut().button_padding.x = 4.0;
    let closed = ui
        .add(egui::Button::new(RichText::new(icon::X).size(11.0).color(Color32::from_gray(16))).fill(fill).corner_radius(right).min_size(egui::vec2(0.0, main.rect.height())))
        .on_hover_text(close_tip)
        .clicked();
    ui.spacing_mut().button_padding = pad;
    ui.spacing_mut().item_spacing.x = gap;
    (main, closed)
}

/// Room between a dialog's edge and what is in it.
pub(crate) const DIALOG_PAD: i8 = 24;

/// The frame every dialog and pop-up window shares: the same padding, corners and edge.
pub(crate) fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(DIALOG_PAD)).corner_radius(12)
}

/// A dialog over the window, asked and answered before anything else.
pub(crate) fn dialog<R>(ctx: &egui::Context, id: &'static str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Modal::new(egui::Id::new(id)).frame(dialog_frame(ctx)).show(ctx, content).inner
}

/// The X in a dialog's upper right corner. Drawn over the padding, so it takes
/// no room from what the dialog says. True when it, or Esc, was pressed.
pub(crate) fn dialog_x(ui: &mut egui::Ui) -> bool {
    let corner = ui.max_rect().right_top() + egui::vec2(6.0, -6.0);
    let place = egui::Rect::from_center_size(corner, egui::vec2(26.0, 26.0));
    // A child of its own: `put` would push down everything after it.
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place));
    child.spacing_mut().button_padding = egui::Vec2::ZERO;
    let x = child.add(egui::Button::new(RichText::new(icon::X).size(15.0).color(DIM)).frame_when_inactive(false).min_size(place.size()));
    x.on_hover_text(tr("Close")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

/// The open entry of the side list.
pub(crate) const OPEN_ROW: Color32 = Color32::from_rgb(33, 84, 134);

/// The backdrop of a row in the side list: a quiet card that lights up under
/// the pointer, and one solid colour when it is the open one.
pub(crate) fn row_backdrop(ui: &egui::Ui, slot: egui::layers::ShapeIdx, rect: egui::Rect, selected: bool, hovered: bool) {
    let fill = match (selected, hovered) {
        (true, _) => OPEN_ROW,
        (false, true) => Color32::from_rgb(38, 43, 54),
        (false, false) => Color32::from_rgb(26, 30, 38),
    };
    ui.painter().set(slot, egui::Shape::rect_filled(rect, 8.0, fill));
}

#[cfg(test)]
mod day_tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    #[test]
    fn days_are_told_by_the_calendar_of_the_viewer() {
        let _alone = crate::everyday::alone();
        i18n::set("en");
        // Texas in winter, and a place where it is already the next day.
        let (here, there) = (FixedOffset::west_opt(6 * 3600).unwrap(), FixedOffset::east_opt(9 * 3600).unwrap());
        let at = |z: FixedOffset, d, h, m| z.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap();
        let backup = at(here, 26, 23, 50).timestamp();
        assert_eq!(day_text_at(backup, at(here, 26, 23, 58)), "today 11:50 PM");
        assert_eq!(day_text_at(backup, at(here, 27, 0, 10)), "yesterday 11:50 PM");
        assert_eq!(day_text_at(backup, at(there, 27, 15, 10)), "today 2:50 PM");
        // Neither today nor yesterday, and a clock that was wrong: the date itself.
        for later in [at(here, 28, 0, 10), at(here, 31, 12, 0), at(here, 24, 12, 0)] {
            assert_eq!(day_text_at(backup, later), date_text(backup));
        }
        assert_eq!(day_text_at(backup, at(here, 25, 23, 0)), "tomorrow 11:50 PM");
        i18n::set("de");
        assert_eq!(day_text_at(backup, at(here, 27, 0, 10)), "gestern 23:50");
        i18n::set("en");
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::*;

    #[test]
    fn the_x_and_esc_close_a_dialog() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let run = |ctx: &egui::Context, events: Vec<egui::Event>| {
            let (mut closed, mut corner) = (false, egui::Pos2::ZERO);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                dialog(ui.ctx(), "test", |ui| {
                    ui.set_width(420.0);
                    corner = ui.max_rect().right_top() + egui::vec2(6.0, -6.0);
                    closed = dialog_x(ui);
                    ui.label("words");
                });
            });
            out.textures_delta.clear();
            (closed, corner)
        };
        let ctx = egui::Context::default();
        run(&ctx, vec![]);
        let (closed, at) = run(&ctx, vec![]);
        assert!(!closed);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        run(&ctx, vec![egui::Event::PointerMoved(at)]);
        run(&ctx, vec![press(true)]);
        assert!(run(&ctx, vec![press(false)]).0, "the X does not close it");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        assert!(run(&ctx, vec![esc]).0, "Esc does not close it");
    }
}
