//! Room on the destination, in words: what the backup takes there, what is
//! free, and whether what is still to come fits. One wording for the plan
//! page and the walkthrough.

use crate::*;
use gbackup_core::space::DestinationSpace;

/// The lines to show for a destination, each with its colour.
/// `still_coming` is true while the backup is not all there yet (the first
/// backup, or one running now): then the expected size is what is left to
/// send, otherwise it is what a run usually adds.
pub(crate) fn room_lines(s: &DestinationSpace, still_coming: bool) -> Vec<(String, Color32)> {
    let b = human::bytes;
    let mut lines = Vec::new();
    // A backup folder that was only just made holds a few hundred bytes: not worth a sentence.
    let used = s.used_bytes.filter(|u| *u >= 1 << 20);
    match (used, s.free_bytes) {
        (Some(used), Some(free)) => lines.push((tf("The backup takes {} there. {} is free.", &[&b(used), &b(free)]), TEXT)),
        (None, Some(free)) => lines.push((tf("{} is free there.", &[&b(free)]), TEXT)),
        (Some(used), None) => lines.push((tf("The backup takes {} there.", &[&b(used)]), TEXT)),
        (None, None) => {}
    }
    match (s.expected_more_bytes.filter(|m| *m > 0 || !still_coming), s.fits, s.free_bytes, s.free_after_bytes) {
        (Some(more), Some(false), Some(free), _) => {
            lines.push((tf("Not enough room: up to {} is still to come and only {} is free.", &[&b(more), &b(free)]), BAD));
        }
        (Some(more), _, _, Some(after)) if still_coming => {
            lines.push((tf("Still to come: up to {}. About {} will be left.", &[&b(more), &b(after)]), DIM));
        }
        (Some(more), _, _, None) if still_coming => lines.push((tf("Still to come: up to {}.", &[&b(more)]), DIM)),
        (Some(more), _, _, _) => lines.push((tf("A backup usually adds about {}.", &[&b(more)]), DIM)),
        (None, ..) if still_coming && s.protected_bytes.is_none() => lines.push((tr("How big it will be is worked out when the backup runs."), DIM)),
        _ => {}
    }
    lines
}

/// Draw those lines one under the other.
pub(crate) fn room_ui(ui: &mut egui::Ui, s: &DestinationSpace, still_coming: bool) {
    ui.vertical(|ui| {
        for (text, colour) in room_lines(s, still_coming) {
            ui.label(RichText::new(text).color(colour));
        }
    });
}

/// The walkthrough's look at the chosen folders and destination: how much
/// the folders hold and how much is free where the backup will go.
#[derive(Default, Clone)]
pub(crate) struct RoomCheck {
    asked: (Vec<PathBuf>, String),
    found: Arc<Mutex<Option<((Vec<PathBuf>, String), DestinationSpace)>>>,
}

impl RoomCheck {
    /// The answer for these folders and this destination, once it is known.
    /// Asking starts the looking, on a thread of its own (a home folder takes a while to add up).
    pub(crate) fn get(&mut self, ctx: &egui::Context, sources: &[PathBuf], destination: &str) -> Option<DestinationSpace> {
        let key = (sources.to_vec(), destination.to_string());
        if self.asked != key {
            self.asked = key.clone();
            let (found, ctx, key) = (self.found.clone(), ctx.clone(), key.clone());
            std::thread::spawn(move || {
                let holds = space::estimate_sources(&key.0).bytes;
                let free = space::free_space(std::path::Path::new(&key.1)).ok();
                if let Ok(mut slot) = found.lock() {
                    *slot = Some((key, space::destination_space(None, free, Some(holds), true, None)));
                }
                ctx.request_repaint();
            });
        }
        self.found.lock().ok().and_then(|f| f.as_ref().filter(|(k, _)| *k == key).map(|(_, s)| s.clone()))
    }
}
