//! Start, pause, carry on and stop: one set of controls, used on a backup's
//! own page and beside each backup in the list.

use crate::*;
use gbackup_core::control;

/// What the controls of one backup can do right now.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum JobState {
    /// Nothing is running here. `can_start` is false while another job runs.
    Idle { can_start: bool },
    /// Running. `can_stop` is false for jobs that must be left to finish.
    Running { can_stop: bool },
    Paused { can_stop: bool },
    /// Told to stop, and letting go of what it was writing.
    Stopping,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum JobAct {
    Start,
    Pause,
    Resume,
    Stop,
}

impl JobAct {
    /// Drawn as solid shapes: at this size the icon font's thin outlines of a
    /// square and two bars do not read as "stop" and "pause".
    fn paint(self, painter: &egui::Painter, c: egui::Pos2, size: f32, color: Color32) {
        let r = size / 2.0;
        match self {
            JobAct::Start | JobAct::Resume => {
                // Its weight sits left of the middle, so it is moved a little to the right.
                let c = c + egui::vec2(size * 0.06, 0.0);
                painter.add(egui::Shape::convex_polygon(vec![c + egui::vec2(-r * 0.8, -r), c + egui::vec2(r, 0.0), c + egui::vec2(-r * 0.8, r)], color, egui::Stroke::NONE));
            }
            JobAct::Pause => {
                for x in [-r * 0.55, r * 0.55] {
                    painter.rect_filled(egui::Rect::from_center_size(c + egui::vec2(x, 0.0), egui::vec2(size * 0.32, size)), size * 0.1, color);
                }
            }
            JobAct::Stop => {
                painter.rect_filled(egui::Rect::from_center_size(c, egui::vec2(size, size) * 0.92), size * 0.16, color);
            }
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            JobAct::Start => "Back Up Now",
            JobAct::Pause => "Pause",
            JobAct::Resume => "Resume",
            JobAct::Stop => "Stop",
        }
    }

    pub(crate) fn hint(self) -> &'static str {
        match self {
            JobAct::Start => "Start this backup now",
            JobAct::Pause => "Hold the backup where it is. Resume carries on from the same place",
            JobAct::Resume => "Carry on from where it was paused",
            JobAct::Stop => "Stop now. Nothing already sent is lost, and the next backup picks up from here",
        }
    }
}

impl JobState {
    /// The actions on offer, most wanted first.
    pub(crate) fn actions(self) -> Vec<JobAct> {
        match self {
            JobState::Idle { can_start: true } => vec![JobAct::Start],
            JobState::Idle { can_start: false } | JobState::Stopping => vec![],
            JobState::Running { can_stop } => [Some(JobAct::Pause), can_stop.then_some(JobAct::Stop)].into_iter().flatten().collect(),
            JobState::Paused { can_stop } => [Some(JobAct::Resume), can_stop.then_some(JobAct::Stop)].into_iter().flatten().collect(),
        }
    }
}

/// One full-size control: its solid sign, then its word.
pub(crate) fn act_button(ui: &mut egui::Ui, act: JobAct, enabled: bool) -> egui::Response {
    const SIGN: f32 = 12.0;
    const GAP: f32 = 9.0;
    let main = matches!(act, JobAct::Start | JobAct::Resume);
    let color = match act {
        _ if main => Color32::from_rgb(8, 28, 20),
        JobAct::Stop => BAD,
        _ => Color32::WHITE,
    };
    let words = tr(act.label());
    let text = egui::WidgetText::from(RichText::new(&words).strong().color(color)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
    let inside = SIGN + GAP + text.size().x;
    let size = egui::vec2((inside + 28.0).max(if main { 140.0 } else { 104.0 }), 36.0);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &words));
    let fill = match (main, enabled && response.hovered()) {
        (true, false) => ACCENT,
        (true, true) => ACCENT.lerp_to_gamma(Color32::WHITE, 0.2),
        (false, false) => Color32::from_rgb(38, 43, 54),
        (false, true) => Color32::from_rgb(54, 61, 76),
    };
    let fade = if enabled { 1.0 } else { 0.4 };
    ui.painter().rect_filled(rect, 8.0, fill.gamma_multiply(fade));
    let left = rect.center().x - inside / 2.0;
    act.paint(ui.painter(), egui::pos2(left + SIGN / 2.0, rect.center().y), SIGN, color.gamma_multiply(fade));
    ui.painter().galley(egui::pos2(left + SIGN + GAP, rect.center().y - text.size().y / 2.0), text, color);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// Full-size buttons for a page. Gives back the one that was pressed.
pub(crate) fn job_buttons(ui: &mut egui::Ui, state: JobState) -> Option<JobAct> {
    let mut pressed = None;
    for act in state.actions() {
        if act_button(ui, act, true).on_hover_text(tr(act.hint())).clicked() {
            pressed = Some(act);
        }
    }
    pressed
}

/// A small icon drawn inside a list row that is itself one big button. The
/// row reads the click; this gives back where the icon is, to tell them apart.
pub(crate) fn row_icon(ui: &mut egui::Ui, glyph: &str, quiet: Color32, lit: Color32) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
    let over = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.expand(3.0).contains(p));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), if over { lit } else { quiet });
    rect.expand(3.0)
}

/// The same controls as icons for a list row: each with where it was drawn.
pub(crate) fn job_row_icons(ui: &mut egui::Ui, state: JobState, quiet: Color32) -> Vec<(JobAct, egui::Rect)> {
    // Laid out right to left, so the first action ends up on the left.
    let mut acts = state.actions();
    acts.reverse();
    acts.into_iter()
        .map(|act| {
            let lit = match act {
                JobAct::Stop => BAD,
                JobAct::Pause => WARN,
                _ => GOOD,
            };
            let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
            let over = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.expand(3.0).contains(p));
            act.paint(ui.painter(), rect.center(), 11.0, if over { lit } else { quiet });
            (act, rect.expand(3.0))
        })
        .collect()
}

/// Jobs that are safe to cut short: what they leave behind is picked up or
/// simply done again. Anything else is left to finish.
fn stoppable(kind: &str) -> bool {
    matches!(kind, "Backing up" | "Verifying" | "Restoring")
}

impl App {
    pub(crate) fn job_state(&self, plan: &str) -> JobState {
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none() && r.kind != CHECKING).map(|r| (r.plan == plan, r.kind)));
        match running {
            Some((true, _)) if control::stopping() => JobState::Stopping,
            Some((true, kind)) if control::paused() => JobState::Paused { can_stop: stoppable(kind) },
            Some((true, kind)) => JobState::Running { can_stop: stoppable(kind) },
            Some((false, _)) => JobState::Idle { can_start: false },
            None => JobState::Idle { can_start: true },
        }
    }

    pub(crate) fn job_act(&mut self, ctx: &egui::Context, plan: &Plan, act: JobAct) {
        match act {
            JobAct::Start => self.request_backup(ctx, plan.clone(), false),
            // On record, so a quiet backup can be told from a stuck one afterwards.
            JobAct::Pause => {
                control::pause();
                gbackup_core::logfile::write(&format!("[{}] paused by the person", plan.name));
            }
            JobAct::Resume => {
                control::resume();
                gbackup_core::logfile::write(&format!("[{}] carried on after the pause", plan.name));
            }
            JobAct::Stop => {
                // The engine records that it was stopped by hand, so the
                // schedule leaves it alone until the person starts it again.
                control::stop();
            }
        }
        ctx.request_repaint();
    }
}
