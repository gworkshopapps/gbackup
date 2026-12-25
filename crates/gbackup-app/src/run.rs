use crate::*;

/// One operation in flight (or just finished).
pub(crate) struct Run {
    pub(crate) plan: String,
    pub(crate) kind: &'static str,
    pub(crate) phase: String,
    pub(crate) step: String,
    pub(crate) done: u64,
    pub(crate) total: Option<u64>,
    pub(crate) bytes: bool,
    pub(crate) step_started: Instant,
    pub(crate) started: Instant,
    /// A wait before the next try: when it ends, which try, of how many.
    pub(crate) retry: Option<(Instant, u32, u32)>,
    pub(crate) log: Vec<String>,
    pub(crate) outcome: Option<Result<String, String>>,
    /// Started by the schedule rather than by the user.
    pub(crate) automatic: bool,
    /// Recent (time, bytes done) samples, for the live speed.
    pub(crate) samples: VecDeque<(Instant, u64)>,
    /// Bytes per second right now.
    pub(crate) speed: f64,
    /// Speed over time, for the graph.
    pub(crate) speed_history: Vec<f32>,
    pub(crate) last_history: Instant,
    /// The file being handled now, and whether its data is being sent.
    pub(crate) current: Option<(String, FileState)>,
    /// The last few files that had something to send, newest first.
    pub(crate) recent: VecDeque<(String, FileState)>,
    /// Files with new data, and files checked and found unchanged, so far.
    pub(crate) sent_files: u64,
    pub(crate) same_files: u64,
}

/// The two halves of a verify, in words anyone can read.
const LOOKING: &str = "Looking whether everything is there";
const READING_BACK: &str = "Reading everything back";

impl Run {
    /// The first half of a verify: many short steps, some without an end that is
    /// known. Shown one by one they raced to 99% and then started over.
    fn looking(&self) -> bool {
        self.kind == "Verifying" && self.outcome.is_none() && self.step != READING_BACK
    }

    /// The engine's name for a step, or for a verify the half it belongs to.
    fn step_name(&self, title: String) -> String {
        match (self.kind, title.as_str()) {
            ("Verifying", "reading pack data...") => READING_BACK.into(),
            ("Verifying", _) => LOOKING.into(),
            _ => title,
        }
    }

    /// How much is done: what has been read or, in the middle of large files,
    /// what has already arrived when that is more.
    fn reached(&self) -> u64 {
        let arrived = if self.kind == "Backing up" && self.bytes { gbackup_core::upload::now().arrived } else { 0 };
        self.done.max(arrived.min(self.total.unwrap_or(0)))
    }

    pub(crate) fn fraction(&self) -> Option<f32> {
        match self.total {
            // `done` counts what has been read. The last of it may still be on its
            // way, so 100% is not said before the job is over.
            Some(t) if t > 0 => Some((self.reached() as f32 / t as f32).clamp(0.0, if self.outcome.is_some() { 1.0 } else { 0.99 })),
            _ => None,
        }
    }

    /// Everything, or as good as, has been read. What is left is sending it.
    fn ending(&self) -> bool {
        self.kind != "Verifying" && self.bytes && self.outcome.is_none() && self.total.is_some_and(|t| t > 0 && self.done as f64 >= t as f64 * 0.995)
    }
}

/// Seconds left at the end of a backup: reading the rest, and sending what is
/// on its way. None while the speed of either is not known.
fn time_to_end(unread: u64, reading: f64, going: u64, sending: f64) -> Option<u64> {
    let secs = |bytes: u64, speed: f64| if bytes == 0 { Some(0.0) } else { (speed > 1.0).then(|| bytes as f64 / speed) };
    Some((secs(unread, reading)? + secs(going, sending)?).ceil() as u64)
}

/// Bytes a second that reach the destination, over the last 20 seconds.
fn sending_speed(ctx: &egui::Context, arrived: u64) -> f64 {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let seen = d.get_temp_mut_or_default::<VecDeque<(f64, u64)>>(egui::Id::unique("sending-speed"));
        // A new run counts from nothing again.
        if seen.back().is_some_and(|(_, a)| *a > arrived) {
            seen.clear();
        }
        if seen.back().is_none_or(|(t, _)| now - t >= 0.5) {
            seen.push_back((now, arrived));
        }
        while seen.len() > 2 && now - seen[0].0 > 20.0 {
            seen.pop_front();
        }
        match (seen.front(), seen.back()) {
            (Some(a), Some(b)) if b.0 - a.0 > 1.0 => (b.1 - a.1) as f64 / (b.0 - a.0),
            _ => 0.0,
        }
    })
}

pub(crate) type Shared = Arc<Mutex<Option<Run>>>;

pub(crate) struct Sink {
    pub(crate) run: Shared,
    pub(crate) ctx: egui::Context,
}

impl EventSink for Sink {
    fn emit(&self, event: Event) {
        if let Ok(mut guard) = self.run.lock() {
            if let Some(run) = guard.as_mut() {
                match event {
                    Event::Step { title } => {
                        run.step = run.step_name(title);
                        run.done = 0;
                        run.total = None;
                        run.bytes = false;
                        run.step_started = Instant::now();
                        run.samples.clear();
                        run.speed = 0.0;
                    }
                    Event::Progress { title, done, total, bytes } => {
                        run.step = run.step_name(title);
                        // Only reading back has a percentage and a speed that mean something.
                        let looking = run.looking();
                        let bytes = bytes && !looking;
                        run.done = done;
                        run.total = total.filter(|_| !looking);
                        run.bytes = bytes;
                        run.retry = None;
                        if bytes {
                            let now = Instant::now();
                            run.samples.push_back((now, done));
                            while run.samples.len() > 2 && now.duration_since(run.samples[0].0).as_secs_f64() > 4.0 {
                                run.samples.pop_front();
                            }
                            if let (Some(first), Some(last)) = (run.samples.front(), run.samples.back()) {
                                let dt = last.0.duration_since(first.0).as_secs_f64();
                                if dt > 0.25 {
                                    run.speed = last.1.saturating_sub(first.1) as f64 / dt;
                                }
                            }
                            if now.duration_since(run.last_history).as_millis() >= 400 {
                                run.last_history = now;
                                run.speed_history.push(run.speed as f32);
                                if run.speed_history.len() > 150 {
                                    run.speed_history.remove(0);
                                }
                            }
                        }
                    }
                    Event::Retrying { attempt, max_attempts, wait_secs, reason } => {
                        run.log.push(format!(
                            "Connection problem. Trying again in {wait_secs}s (try {attempt} of {max_attempts}). {reason}"
                        ));
                        run.retry = Some((Instant::now() + std::time::Duration::from_secs(wait_secs), attempt, max_attempts));
                    }
                    Event::Warning { message } => run.log.push(format!("Warning: {message}")),
                    Event::Info { message } => {
                        run.phase = message.clone();
                        run.log.push(message);
                        run.current = None;
                    }
                    Event::File { path, state, sent_files, unchanged_files } => {
                        run.sent_files = sent_files;
                        run.same_files = unchanged_files;
                        if let Some(previous) = run.current.take().filter(|(p, s)| *s != FileState::Unchanged && p != &path) {
                            run.recent.push_front(previous);
                            run.recent.truncate(5);
                        }
                        run.current = Some((path, state));
                    }
                }
            }
        }
        self.ctx.request_repaint();
    }
}

/// The live view of a running backup, restore or verify.
pub(crate) fn running_ui(ui: &mut egui::Ui, run: &Run) {
    // Told to stop: say so at once, whatever the engine is still finishing.
    if gbackup_core::control::stopping() {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(16.0));
            ui.label(RichText::new(ic(icon::STOP, "Stopped")).strong());
        });
        ui.label(RichText::new(tr("Nothing already sent is lost, and the next backup picks up from here.")).color(DIM));
        ui.label(RichText::new(tr("Letting go of the destination. On a slow connection this can take a moment. You can quit GBackup meanwhile.")).color(DIM));
        return;
    }
    let frac = run.fraction();
    let sending = gbackup_core::upload::now();
    let sent_speed = sending_speed(ui.ctx(), sending.arrived);
    let ending = run.ending();
    // Reading stands still while the destination takes its time: then sending is what moves.
    let sending_counts = ending || (sending.going > 0 && run.speed < sent_speed);
    ui.horizontal(|ui| {
        // Smaller in a narrow window, so the figures beside it keep to one line.
        let ring = if ui.available_width() < 570.0 { 120.0 } else { 150.0 };
        gauge(ui, frac, ring);
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                if gbackup_core::control::paused() {
                    ui.label(RichText::new(ic(icon::PAUSE, "Paused")).size(16.0).strong().color(WARN));
                } else if gbackup_core::control::stopping() {
                    ui.label(RichText::new(tr("Stopping")).size(16.0).strong().color(WARN));
                } else {
                    let phase = match (ending, sending.going > 0) {
                        (true, true) => "Sending the last files",
                        (true, false) => "Finishing up",
                        _ => &run.phase,
                    };
                    ui.label(RichText::new(tr(phase)).size(16.0).strong());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !ending && !run.looking() {
                        ui.label(RichText::new(tr(&run.step)).color(DIM).small());
                    }
                });
            });
            ui.horizontal(|ui| {
                if run.bytes && gbackup_core::control::paused() {
                    // Held still: no speed to show.
                    ui.label(RichText::new("0 B/s").size(30.0).strong().color(DIM));
                    ui.label(RichText::new(tr("current speed")).color(DIM));
                } else if sending_counts {
                    // The speed of reading would say nothing about what is left.
                    ui.label(RichText::new(tr(format!("{}/s", human::bytes(sent_speed as u64)))).size(30.0).strong().color(ACCENT));
                    ui.label(RichText::new(tr("sending speed")).color(DIM));
                } else if run.bytes {
                    ui.label(RichText::new(tr(format!("{}/s", human::bytes(run.speed as u64)))).size(30.0).strong().color(ACCENT));
                    // A backup reads much faster than it sends, most of all what has not changed.
                    ui.label(RichText::new(tr(if run.kind == "Backing up" { "reading speed" } else { "current speed" })).color(DIM));
                } else {
                    // Same line height as the speed figure, so the graph below stays put.
                    ui.set_min_height(ui.fonts_mut(|f| f.row_height(&egui::FontId::proportional(30.0))));
                    ui.label(RichText::new(tr(&run.step)).size(22.0).strong());
                }
            });
            if run.looking() {
                ui.label(RichText::new(tr("GBackup goes through the list of everything stored. On a network drive this can take a while. Then it reads everything back, and you see how far it is.")).color(DIM));
            } else {
                sparkline(ui, &run.speed_history, 48.0);
            }
            // The three figures hold their places from the first moment; one
            // that is not known yet shows a dash, so nothing pops in later.
            ui.horizontal(|ui| {
                let (done, left) = match (run.bytes, run.total) {
                    (true, Some(total)) => {
                        let left = if gbackup_core::control::paused() {
                            "Paused".to_string()
                        } else if sending_counts {
                            time_to_end(total.saturating_sub(run.done), run.speed.max(sent_speed), sending.going, sent_speed).filter(|s| *s > 0).map_or("working it out".into(), |s| format!("about {}", human::duration(s)))
                        } else if run.speed > 1.0 && total > run.done {
                            format!("about {}", human::duration(((total - run.done) as f64 / run.speed) as u64))
                        } else {
                            "working it out".into()
                        };
                        (format!("{} of {}", human::bytes(run.reached()), human::bytes(total)), left)
                    }
                    (_, Some(total)) => (format!("{} of {}", run.done, total), "–".to_string()),
                    _ => ("–".to_string(), "–".to_string()),
                };
                ui.scope(|ui| {
                    ui.set_min_width(135.0);
                    stat(ui, "DONE", &done);
                });
                ui.scope(|ui| {
                    ui.set_min_width(90.0);
                    stat(ui, "TIME LEFT", &left);
                });
                stat(ui, "RUNNING FOR", &human::duration(run.started.elapsed().as_secs()));
            });
        });
    });
    if let Some((until, attempt, max_attempts)) = run.retry {
        // Counts down to the next try; gone once the try has begun.
        let left = until.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64;
        if left > 0 {
            let line = tf(
                "Connection problem. Trying again in {}s (try {} of {}).",
                &[&left.to_string(), &attempt.to_string(), &max_attempts.to_string()],
            );
            ui.label(RichText::new(line).color(WARN));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
    if ending && !gbackup_core::control::paused() {
        last_steps(ui, sending.going);
    } else {
        sending_ui(ui);
        files_now(ui, run);
    }
    // Every detail of the run is in the log.
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        if ui.add(egui::Button::new(ic(icon::FILE_TEXT, "Open the log")).corner_radius(6).min_size(egui::vec2(0.0, 28.0))).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Everything GBackup did and what went wrong, as a text file.")).clicked() {
            open_log();
        }
    });
}

/// The end of a backup in three plain steps: what is done, what is going on, what comes last.
fn last_steps(ui: &mut egui::Ui, going: u64) {
    ui.add_space(6.0);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(ic(icon::CHECK_CIRCLE, "All files read")).color(GOOD));
        ui.add_space(4.0);
        if going > 0 {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(tf("Sending the last files: {} to go", &[&human::bytes(going)])).strong());
            });
            ui.add_space(4.0);
            ui.label(RichText::new(ic(icon::CIRCLE, "Finishing up")).color(DIM));
        } else {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new(tr("Finishing up")).strong());
            });
        }
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
}

/// What is going to the destination right now and what has arrived, so a slow
/// destination never looks like a stopped backup.
fn sending_ui(ui: &mut egui::Ui) {
    let s = gbackup_core::upload::now();
    ui.add_space(4.0);
    // Both rows keep their places from the start and between pieces, so
    // nothing below them jumps.
    let row = ui.text_style_height(&egui::TextStyle::Body);
    if s.going == 0 && s.arrived == 0 {
        ui.add_space(2.0 * (row + ui.spacing().item_spacing.y));
        return;
    }
    if s.going == 0 || gbackup_core::control::paused() {
        ui.add_space(row + ui.spacing().item_spacing.y);
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(row);
            ui.add(egui::Spinner::new().size(12.0));
            let line = tf(
                "Sending {} to the destination ({}).",
                &[&human::bytes(s.going), &human::duration(s.going_secs)],
            );
            ui.label(RichText::new(line).color(DIM));
        });
    }
    if s.arrived > 0 {
        let line = tf("{} has reached the destination in this run.", &[&human::bytes(s.arrived)]);
        ui.label(RichText::new(line).color(DIM));
    } else {
        ui.add_space(row + ui.spacing().item_spacing.y);
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
}

// "Gather up the fragments that remain, that nothing be lost." John 6:12 (KJV)
/// The file being handled right now, and the last few that had data to send.
pub(crate) fn files_now(ui: &mut egui::Ui, run: &Run) {
    let Some((path, state)) = &run.current else { return };
    ui.add_space(6.0);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        let (verb, colour, mark) = match state {
            FileState::Unchanged => ("Checked", DIM, icon::MAGNIFYING_GLASS),
            _ => ("Sent", ACCENT, icon::ARROW_UP),
        };
        // While a piece is on its way out, nothing new is read: the file
        // named here is the last one read, not one it is stuck on. Say so.
        let waiting = gbackup_core::upload::now().going_secs >= 4 && !gbackup_core::control::paused();
        ui.horizontal(|ui| {
            if waiting {
                ui.label(RichText::new(ic(icon::HOURGLASS, "Waiting for the destination. Last file read:")).color(DIM));
                path_label(ui, path, 60, 12.5, Some(DIM));
            } else {
                ui.label(RichText::new(ic(mark, verb)).color(colour).strong());
                path_label(ui, path, 78, 12.5, None);
            }
        });
        if !run.recent.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Before that")).color(DIM).small());
            for (path, state) in &run.recent {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(if *state == FileState::New { "new" } else { "changed" })).color(DIM).small());
                    path_label(ui, path, 86, 11.5, Some(DIM));
                });
            }
        }
        ui.add_space(2.0);
        ui.label(RichText::new(tr(format!("{} files with new data so far, {} unchanged", run.sent_files, run.same_files))).color(DIM).small());
    });
}

// "Thy word is a lamp unto my feet, and a light unto my path." Psalm 119:105 (KJV)
/// A path in one line: where it starts and the file's name, with the whole
/// path shown when the pointer rests on it.
pub(crate) fn path_label(ui: &mut egui::Ui, path: &str, width: usize, size: f32, colour: Option<egui::Color32>) {
    let mut shown = RichText::new(middle_of(path, width)).monospace().size(size);
    if let Some(colour) = colour {
        shown = shown.color(colour);
    }
    ui.add(egui::Label::new(shown).truncate().sense(egui::Sense::hover())).on_hover_ui(|ui| {
        ui.set_max_width(520.0);
        ui.add(egui::Label::new(RichText::new(path).monospace().size(12.0)).wrap());
    });
}

/// A long path with its middle left out: the start of the path, then the
/// file's name. A name too long to fit keeps its beginning.
pub(crate) fn middle_of(path: &str, width: usize) -> String {
    let count = path.chars().count();
    if count <= width || width < 16 {
        return path.to_string();
    }
    let cut = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
    let (folder, name) = path.split_at(cut);
    let room = width * 2 / 3;
    let name: String = if name.chars().count() > room {
        name.chars().take(room - 1).chain(['…']).collect()
    } else {
        name.to_string()
    };
    let keep = width.saturating_sub(name.chars().count() + 2).max(6);
    if folder.chars().count() <= keep + 2 {
        return format!("{folder}{name}");
    }
    let head: String = folder.chars().take(keep).collect();
    let slash = folder.chars().last().unwrap_or('/');
    format!("{head}…{slash}{name}")
}

#[cfg(test)]
mod path_tests {
    use super::middle_of;

    #[test]
    fn keeps_the_start_and_the_name() {
        assert_eq!(middle_of("/a/b.txt", 40), "/a/b.txt");
        let long = "/Users/someone/Documents/Projects/2026/clients/acme/reports/final/summary.pdf";
        let shown = middle_of(long, 40);
        assert!(shown.starts_with("/Users/someone/") && shown.ends_with("…/summary.pdf"), "{shown}");
        assert!(shown.chars().count() <= 40);
        let name = format!("/x/{}", "n".repeat(200));
        let shown = middle_of(&name, 40);
        assert!(shown.starts_with("/x/nnn") && shown.ends_with('…') && shown.chars().count() <= 40, "{shown}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_counts_what_is_still_being_sent() {
        // 384 MB on its way at 1.4 MB/s: minutes, not "about 0s".
        assert_eq!(time_to_end(0, 4e9, 384_000_000, 1.4e6), Some(275));
        assert_eq!(time_to_end(100, 50.0, 0, 0.0), Some(2));
        assert_eq!(time_to_end(0, 0.0, 5, 0.0), None, "nothing arriving: not known");
        assert_eq!(time_to_end(0, 0.0, 0, 0.0), Some(0));
    }
}
