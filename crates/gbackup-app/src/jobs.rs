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
    pub(crate) fn icon(self) -> &'static str {
        match self {
            JobAct::Start | JobAct::Resume => icon::PLAY,
            JobAct::Pause => icon::PAUSE,
            JobAct::Stop => icon::STOP,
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

/// Full-size buttons for a page. Gives back the one that was pressed.
pub(crate) fn job_buttons(ui: &mut egui::Ui, state: JobState) -> Option<JobAct> {
    let mut pressed = None;
    for act in state.actions() {
        let text = ic(act.icon(), act.label());
        let button = match act {
            JobAct::Start | JobAct::Resume => primary(ui, &text, true),
            JobAct::Pause => ui.add(egui::Button::new(RichText::new(tr(&text)).strong()).corner_radius(8).min_size(egui::vec2(110.0, 36.0))),
            JobAct::Stop => ui.add(egui::Button::new(RichText::new(tr(&text)).strong().color(BAD)).corner_radius(8).min_size(egui::vec2(110.0, 36.0))),
        };
        if button.on_hover_text(tr(act.hint())).clicked() {
            pressed = Some(act);
        }
    }
    pressed
}

/// A small icon drawn inside a list row that is itself one big button. The
/// row reads the click; this gives back where the icon is, to tell them apart.
pub(crate) fn row_icon(ui: &mut egui::Ui, glyph: &str, lit: Color32) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
    let over = ui.ctx().pointer_hover_pos().is_some_and(|p| rect.expand(3.0).contains(p));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(16.0), if over { lit } else { DIM });
    rect.expand(3.0)
}

/// The same controls as icons for a list row: each with where it was drawn.
pub(crate) fn job_row_icons(ui: &mut egui::Ui, state: JobState) -> Vec<(JobAct, egui::Rect)> {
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
            (act, row_icon(ui, act.icon(), lit))
        })
        .collect()
}

/// Jobs that are safe to cut short: what they leave behind is picked up or
/// simply done again. Anything else is left to finish.
fn stoppable(kind: &str) -> bool {
    matches!(kind, "Backing up" | "Verifying" | "Checking the backup" | "Restoring")
}

impl App {
    pub(crate) fn job_state(&self, plan: &str) -> JobState {
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan == plan, r.kind)));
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
