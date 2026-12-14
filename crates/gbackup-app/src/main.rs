//! GBackup desktop app: a native window over the same engine the CLI uses.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use gbackup_core::{config::Config, engine, human, secrets, space, Event, EventSink, Plan, SnapshotInfo};

const BG: Color32 = Color32::from_rgb(15, 17, 21);
const PANEL: Color32 = Color32::from_rgb(21, 24, 30);
const CARD: Color32 = Color32::from_rgb(28, 32, 40);
const LINE: Color32 = Color32::from_rgb(44, 50, 62);
const TEXT: Color32 = Color32::from_rgb(228, 232, 240);
const DIM: Color32 = Color32::from_rgb(138, 146, 162);
const ACCENT: Color32 = Color32::from_rgb(52, 199, 148);
const WARN: Color32 = Color32::from_rgb(240, 180, 70);
const BAD: Color32 = Color32::from_rgb(240, 98, 98);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 680.0])
            .with_min_inner_size([760.0, 520.0])
            .with_title("GBackup"),
        ..Default::default()
    };
    eframe::run_native("GBackup", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// One operation in flight (or just finished).
struct Run {
    plan: String,
    kind: &'static str,
    phase: String,
    step: String,
    done: u64,
    total: Option<u64>,
    bytes: bool,
    step_started: Instant,
    started: Instant,
    retry: Option<String>,
    log: Vec<String>,
    outcome: Option<Result<String, String>>,
}

impl Run {
    fn fraction(&self) -> Option<f32> {
        match self.total {
            Some(t) if t > 0 => Some((self.done as f32 / t as f32).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

type Shared = Arc<Mutex<Option<Run>>>;

struct Sink {
    run: Shared,
    ctx: egui::Context,
}

impl EventSink for Sink {
    fn emit(&self, event: Event) {
        if let Ok(mut guard) = self.run.lock() {
            if let Some(run) = guard.as_mut() {
                match event {
                    Event::Step { title } => {
                        run.step = title;
                        run.done = 0;
                        run.total = None;
                        run.step_started = Instant::now();
                    }
                    Event::Progress { title, done, total, bytes } => {
                        run.step = title;
                        run.done = done;
                        run.total = total;
                        run.bytes = bytes;
                        run.retry = None;
                    }
                    Event::Retrying { attempt, max_attempts, wait_secs, reason } => {
                        let msg = format!(
                            "Connection problem. Trying again in {wait_secs}s (try {attempt} of {max_attempts})."
                        );
                        run.log.push(format!("{msg} {reason}"));
                        run.retry = Some(msg);
                    }
                    Event::Warning { message } => run.log.push(format!("Warning: {message}")),
                    Event::Info { message } => {
                        run.phase = message.clone();
                        run.log.push(message);
                    }
                }
            }
        }
        self.ctx.request_repaint();
    }
}

/// Slow-to-fetch facts about a plan, loaded off the UI thread.
#[derive(Clone)]
struct Info {
    loading: bool,
    snapshots: Result<Vec<SnapshotInfo>, String>,
    fast_bytes: Option<u64>,
    fast_free: Option<u64>,
}

impl Default for Info {
    fn default() -> Self {
        Self { loading: false, snapshots: Ok(Vec::new()), fast_bytes: None, fast_free: None }
    }
}

#[derive(Default)]
struct NewPlan {
    name: String,
    sources: Vec<PathBuf>,
    destination: String,
    skip_build_files: bool,
    fast: bool,
    fast_path: String,
    preview: Arc<Mutex<Option<Result<space::FastRestorePreview, String>>>>,
    error: Option<String>,
}

struct App {
    config: Config,
    selected: Option<String>,
    run: Shared,
    info: Arc<Mutex<BTreeMap<String, Info>>>,
    form: Option<NewPlan>,
    /// Shown once after creating a plan.
    recovery: Arc<Mutex<Option<(String, String)>>>,
    handled_finish: bool,
    tray: Option<tray_icon::TrayIcon>,
    tray_title: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style(&cc.egui_ctx);
        let config = Config::load().unwrap_or_default();
        let selected = config.plans.first().map(|p| p.name.clone());
        let app = Self {
            config,
            selected,
            run: Arc::new(Mutex::new(None)),
            info: Arc::new(Mutex::new(BTreeMap::new())),
            form: None,
            recovery: Arc::new(Mutex::new(None)),
            handled_finish: true,
            tray: None,
            tray_title: String::new(),
        };
        if let Some(name) = app.selected.clone() {
            app.load_info(&name, &cc.egui_ctx);
        }
        app
    }

    fn busy(&self) -> bool {
        self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.outcome.is_none())).unwrap_or(false)
    }

    fn load_info(&self, plan: &str, ctx: &egui::Context) {
        let Ok(plan) = self.config.plan(plan).cloned() else { return };
        let (info, ctx) = (self.info.clone(), ctx.clone());
        if let Ok(mut map) = info.lock() {
            map.entry(plan.name.clone()).or_default().loading = true;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::list_snapshots(&config, &plan, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            let fast_bytes = plan.fast_restore.as_ref().map(|p| space::dir_size(p));
            let fast_free = plan.fast_restore.as_ref().and_then(|p| space::free_space(p).ok());
            if let Ok(mut map) = info.lock() {
                map.insert(plan.name.clone(), Info { loading: false, snapshots: result, fast_bytes, fast_free });
            }
            ctx.request_repaint();
        });
    }

    /// Run `work` on a background thread, reporting through the shared run state.
    fn start<F>(&mut self, ctx: &egui::Context, plan: &str, kind: &'static str, work: F)
    where
        F: FnOnce(Arc<dyn EventSink>) -> Result<String, String> + Send + 'static,
    {
        if self.busy() {
            return;
        }
        if let Ok(mut guard) = self.run.lock() {
            *guard = Some(Run {
                plan: plan.to_string(),
                kind,
                phase: kind.to_string(),
                step: "Starting".into(),
                done: 0,
                total: None,
                bytes: false,
                step_started: Instant::now(),
                started: Instant::now(),
                retry: None,
                log: Vec::new(),
                outcome: None,
            });
        }
        self.handled_finish = false;
        let (run, ctx) = (self.run.clone(), ctx.clone());
        std::thread::spawn(move || {
            let sink: Arc<dyn EventSink> = Arc::new(Sink { run: run.clone(), ctx: ctx.clone() });
            let outcome = work(sink);
            if let Ok(mut guard) = run.lock() {
                if let Some(r) = guard.as_mut() {
                    r.outcome = Some(outcome);
                }
            }
            ctx.request_repaint();
        });
    }

    fn start_backup(&mut self, ctx: &egui::Context, plan: Plan) {
        let name = plan.name.clone();
        self.start(ctx, &name, "Backing up", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::run_backup(&config, &plan, sink).map_err(|e| e.to_string())?;
            let mut msg = format!(
                "Backup complete. {} files checked ({}), {} of new data sent.",
                r.destination.files,
                human::bytes(r.destination.bytes_processed),
                human::bytes(r.destination.bytes_added)
            );
            if let Some(p) = r.fast_restore_problem {
                msg.push_str(&format!(" The fast-restore copy was NOT updated: {p}"));
            }
            Ok(msg)
        });
    }

    fn update_tray(&mut self) {
        if self.tray.is_none() {
            let size = 32u32;
            let mut rgba = Vec::with_capacity((size * size * 4) as usize);
            for y in 0..size {
                for x in 0..size {
                    let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
                    let d = (dx * dx + dy * dy).sqrt();
                    let inside = d < 13.0 && d > 7.0 || d < 3.5;
                    rgba.extend_from_slice(&[0, 0, 0, if inside { 255 } else { 0 }]);
                }
            }
            if let Ok(icon) = tray_icon::Icon::from_rgba(rgba, size, size) {
                self.tray = tray_icon::TrayIconBuilder::new()
                    .with_icon_templated(icon)
                    .with_tooltip("GBackup")
                    .build()
                    .ok();
            }
        }
        let title = match self.run.lock().ok().as_deref() {
            Some(Some(run)) if run.outcome.is_none() => match run.fraction() {
                Some(f) => format!("{:.0}%", f * 100.0),
                None => "…".to_string(),
            },
            _ => String::new(),
        };
        if title != self.tray_title {
            if let Some(tray) = &self.tray {
                tray.set_title((!title.is_empty()).then_some(title.as_str()));
                let _ = tray.set_tooltip(Some(if title.is_empty() {
                    "GBackup".to_string()
                } else {
                    format!("GBackup: backing up, {title}")
                }));
            }
            self.tray_title = title;
        }
    }
}

fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(11, 13, 16);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
    v.widgets.inactive.bg_fill = Color32::from_rgb(38, 43, 54);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(38, 43, 54);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 57, 71);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(58, 66, 82);
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        for (style, size) in [
            (egui::TextStyle::Body, 14.5),
            (egui::TextStyle::Button, 14.5),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Heading, 24.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            s.text_styles.insert(style, egui::FontId::proportional(size));
        }
    });
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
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

fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).color(Color32::from_rgb(8, 28, 20)).strong())
            .fill(ACCENT)
            .corner_radius(8)
            .min_size(egui::vec2(140.0, 36.0)),
    )
}

fn health(config: &Config, plan: &Plan) -> (&'static str, Color32) {
    let s = config.state(&plan.name);
    match (&s.last_error, s.last_success_unix) {
        (Some(_), _) => ("Needs attention", BAD),
        (None, None) => ("Not backed up yet", WARN),
        (None, Some(t)) if chrono::Utc::now().timestamp() - t > 3 * 86_400 => ("Backup is getting old", WARN),
        _ => ("Protected", ACCENT),
    }
}

fn row(ui: &mut egui::Ui, label: &str, value: impl Into<egui::WidgetText>) {
    ui.label(RichText::new(label).color(DIM));
    ui.label(value);
    ui.end_row();
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.update_tray();

        // A run just finished: refresh what is on screen.
        let finished = self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.outcome.is_some())).unwrap_or(false);
        if finished && !self.handled_finish {
            self.handled_finish = true;
            self.config = Config::load().unwrap_or_default();
            if let Some(name) = self.run.lock().ok().and_then(|r| r.as_ref().map(|r| r.plan.clone())) {
                if self.config.plan(&name).is_ok() {
                    self.selected = Some(name.clone());
                    self.load_info(&name, &ctx);
                }
            }
        }
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        egui::Panel::left("plans")
            .exact_size(230.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(PANEL).inner_margin(14))
            .show(ui, |ui| self.sidebar(ui, &ctx));

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(24))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    if self.form.is_some() {
                        self.form_ui(ui, &ctx);
                    } else if let Some(plan) = self.selected.clone().and_then(|n| self.config.plan(&n).ok().cloned()) {
                        self.plan_ui(ui, &ctx, plan);
                    } else {
                        ui.add_space(120.0);
                        ui.vertical_centered(|ui| {
                            ui.heading("Nothing is being backed up yet");
                            ui.label(RichText::new("Pick the folders you care about and where to keep the copy.").color(DIM));
                            ui.add_space(12.0);
                            if primary(ui, "Set up a backup", true).clicked() {
                                self.form = Some(NewPlan { skip_build_files: true, ..Default::default() });
                            }
                        });
                    }
                });
            });
    }
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(22.0);
        ui.label(RichText::new("GBackup").size(20.0).strong());
        ui.label(RichText::new("BACKUPS").size(11.0).color(DIM));
        ui.add_space(4.0);
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan.clone(), r.fraction())));
        let mut pick = None;
        for plan in &self.config.plans {
            let (_, color) = health(&self.config, plan);
            let selected = self.form.is_none() && self.selected.as_deref() == Some(plan.name.as_str());
            let fill = if selected { Color32::from_rgb(38, 43, 54) } else { Color32::TRANSPARENT };
            let resp = egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    ui.label(&plan.name);
                    if let Some((name, frac)) = &running {
                        if name == &plan.name {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let t = frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "…".into());
                                ui.label(RichText::new(t).color(ACCENT).small());
                            });
                        }
                    }
                });
            });
            if resp.response.interact(egui::Sense::click()).clicked() {
                pick = Some(plan.name.clone());
            }
        }
        if let Some(name) = pick {
            self.form = None;
            self.selected = Some(name.clone());
            self.load_info(&name, ctx);
        }
        ui.add_space(8.0);
        if ui.button("+  New backup").clicked() {
            self.form = Some(NewPlan { skip_build_files: true, ..Default::default() });
        }
    }

    fn plan_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, plan: Plan) {
        let state = self.config.state(&plan.name);
        let (label, color) = health(&self.config, &plan);
        let busy = self.busy();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(&plan.name);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 5.0, color);
                    ui.label(RichText::new(label).color(color).strong());
                    ui.label(RichText::new(format!("·  last backup {}", human::ago(state.last_success_unix))).color(DIM));
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, "Back Up Now", !busy).clicked() {
                    self.start_backup(ctx, plan.clone());
                }
                if ui.add_enabled(!busy, egui::Button::new("Verify").min_size(egui::vec2(0.0, 36.0)))
                    .on_hover_text("Read the backup back and confirm every stored byte is intact")
                    .clicked()
                {
                    let p = plan.clone();
                    self.start(ctx, &plan.name, "Verifying", move |sink| {
                        let config = Config::load().map_err(|e| e.to_string())?;
                        let r = engine::check(&config, &p, true, sink).map_err(|e| e.to_string())?;
                        if r.ok {
                            Ok("Verified. Every stored byte was read back and is intact.".into())
                        } else {
                            Err(format!("Problems found: {}", [r.destination_problems, r.fast_restore_problems].concat().join("; ")))
                        }
                    });
                }
            });
        });
        ui.add_space(10.0);

        // Recovery password, shown once after setup.
        let recovery = self.recovery.lock().ok().and_then(|r| r.clone()).filter(|(p, _)| p == &plan.name);
        if let Some((_, password)) = recovery {
            card(ui, |ui| {
                ui.label(RichText::new("Write down your recovery password").strong().color(WARN));
                ui.label(RichText::new("It is saved in this computer's keychain, but if this computer is lost it is the only way to open the backup.").color(DIM));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&password).monospace().size(16.0));
                    if ui.button("Copy").clicked() {
                        ctx.copy_text(password.clone());
                    }
                    if ui.button("I saved it").clicked() {
                        if let Ok(mut r) = self.recovery.lock() {
                            *r = None;
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }

        // Live progress / last result.
        let mut dismiss = false;
        if let Ok(guard) = self.run.lock() {
            if let Some(run) = guard.as_ref().filter(|r| r.plan == plan.name) {
                card(ui, |ui| match &run.outcome {
                    None => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&run.phase).strong());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format!("running {}", human::duration(run.started.elapsed().as_secs()))).color(DIM).small());
                            });
                        });
                        let frac = run.fraction();
                        let bar = egui::ProgressBar::new(frac.unwrap_or(0.0)).desired_height(18.0).fill(ACCENT).corner_radius(6).animate(frac.is_none());
                        ui.add(match frac {
                            Some(f) => bar.text(RichText::new(format!("{:.0}%", f * 100.0)).color(Color32::WHITE).strong()),
                            None => bar,
                        });
                        let mut detail = run.step.clone();
                        if let (true, Some(total)) = (run.bytes, run.total) {
                            let secs = run.step_started.elapsed().as_secs_f64().max(0.5);
                            let rate = run.done as f64 / secs;
                            detail = format!("{}  ·  {} of {}  ·  {}/s", run.step, human::bytes(run.done), human::bytes(total), human::bytes(rate as u64));
                            if rate > 1.0 && total > run.done {
                                detail.push_str(&format!("  ·  about {} left", human::duration(((total - run.done) as f64 / rate) as u64)));
                            }
                        } else if let Some(total) = run.total {
                            detail = format!("{}  ·  {} of {}", run.step, run.done, total);
                        }
                        ui.label(RichText::new(detail).color(DIM));
                        if let Some(retry) = &run.retry {
                            ui.label(RichText::new(retry).color(WARN));
                        }
                    }
                    Some(Ok(msg)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("✔").color(ACCENT).strong());
                            ui.label(msg);
                        });
                        dismiss = ui.small_button("Dismiss").clicked();
                    }
                    Some(Err(msg)) => {
                        ui.label(RichText::new(format!("{} did not finish", run.kind)).color(BAD).strong());
                        ui.label(msg);
                        ui.label(RichText::new("Nothing already uploaded is lost. The next backup picks up where this one stopped.").color(DIM));
                        dismiss = ui.small_button("Dismiss").clicked();
                    }
                });
                ui.add_space(6.0);
            }
        }
        if dismiss {
            if let Ok(mut guard) = self.run.lock() {
                *guard = None;
            }
        }

        let info = self.info.lock().ok().and_then(|m| m.get(&plan.name).cloned()).unwrap_or_default();

        card(ui, |ui| {
            egui::Grid::new("details").num_columns(2).spacing([24.0, 9.0]).show(ui, |ui| {
                let folders = plan.sources.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
                row(ui, if plan.sources.len() == 1 { "Folder" } else { "Folders" }, folders);
                row(ui, "Goes to", plan.destination.clone());
                if let Some(t) = state.last_success_unix {
                    let mut s = human::date(t);
                    if let (Some(b), Some(a)) = (state.last_bytes_processed, state.last_bytes_added) {
                        s.push_str(&format!("   ({} checked, {} new)", human::bytes(b), human::bytes(a)));
                    }
                    row(ui, "Last backup", s);
                }
                row(ui, "Last verified", match state.last_verified_unix {
                    Some(t) => RichText::new(format!("{}  ({})", human::date(t), human::ago(Some(t)))),
                    None => RichText::new("never: press Verify to prove a restore would work").color(WARN),
                });
                row(ui, "Build files", if plan.skip_build_files {
                    "Skipped (dependencies, compiler output, caches). Source code is kept."
                } else {
                    "Included"
                });
                match &plan.fast_restore {
                    Some(path) => {
                        let mut s = format!("On, at {}", path.display());
                        if let Some(b) = info.fast_bytes {
                            s.push_str(&format!("\nUsing {} on this computer", human::bytes(b)));
                        }
                        if let Some(f) = info.fast_free {
                            s.push_str(&format!(", {} still free", human::bytes(f)));
                        }
                        if state.fast_restore_behind {
                            s.push_str("\nBehind: missing the newest backup");
                        }
                        row(ui, "Fast restore", s);
                    }
                    None => row(ui, "Fast restore", RichText::new("Off. Restores download from the destination.").color(DIM)),
                }
                if let Some(e) = &state.last_error {
                    row(ui, "Last error", RichText::new(e).color(BAD));
                }
            });
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.label(RichText::new("Points in time you can restore").strong());
            match &info.snapshots {
                _ if info.loading => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Reading the backup…").color(DIM));
                    });
                }
                Err(e) if !e.is_empty() => {
                    ui.label(RichText::new(e).color(BAD));
                }
                Ok(snaps) if snaps.is_empty() => {
                    ui.label(RichText::new("None yet. Run the first backup.").color(DIM));
                }
                Ok(snaps) => {
                    egui::Grid::new("snaps").num_columns(5).spacing([22.0, 8.0]).striped(true).show(ui, |ui| {
                        for s in snaps.iter().rev().take(50) {
                            ui.label(human::date(s.time_unix));
                            ui.label(RichText::new(s.files.map(|f| format!("{f} files")).unwrap_or_default()).color(DIM));
                            ui.label(RichText::new(s.bytes.map(human::bytes).unwrap_or_default()).color(DIM));
                            if s.fast_restore {
                                ui.label(RichText::new("⚡ fast restore").color(ACCENT).small());
                            } else {
                                ui.label(RichText::new("download").color(DIM).small());
                            }
                            if ui.add_enabled(!busy, egui::Button::new("Restore…")).clicked() {
                                if let Some(target) = rfd::FileDialog::new().set_title("Restore into this folder").pick_folder() {
                                    let (p, id) = (plan.clone(), s.id.clone());
                                    self.start(ctx, &plan.name, "Restoring", move |sink| {
                                        let config = Config::load().map_err(|e| e.to_string())?;
                                        let r = engine::restore(&config, &p, &id, &target, sink).map_err(|e| e.to_string())?;
                                        Ok(format!(
                                            "Restored {} files ({}) to {} {}.",
                                            r.files,
                                            human::bytes(r.bytes),
                                            r.target.display(),
                                            match r.source {
                                                engine::RestoreSource::FastRestore => "from the fast-restore copy, no download",
                                                engine::RestoreSource::Destination => "by downloading from the destination",
                                            }
                                        ))
                                    });
                                }
                            }
                            ui.end_row();
                        }
                    });
                }
                Err(_) => {}
            }
        });

        // Activity log for the current run.
        if let Ok(guard) = self.run.lock() {
            if let Some(run) = guard.as_ref().filter(|r| r.plan == plan.name && !r.log.is_empty()) {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new("Activity").color(DIM)).show(ui, |ui| {
                    for line in run.log.iter().rev().take(30).rev() {
                        ui.label(RichText::new(line).color(DIM).small());
                    }
                });
            }
        }
    }

    fn form_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let Some(form) = self.form.as_mut() else { return };
        let mut cancel = false;
        let mut create = false;

        ui.heading("New backup");
        ui.label(RichText::new("Three choices: what to protect, where the copy lives, and whether to keep a fast local copy.").color(DIM));
        ui.add_space(8.0);

        card(ui, |ui| {
            ui.label(RichText::new("1.  What to back up").strong());
            for p in &form.sources {
                ui.label(p.display().to_string());
            }
            ui.horizontal(|ui| {
                if ui.button("Add folder…").clicked() {
                    if let Some(dirs) = rfd::FileDialog::new().pick_folders() {
                        for d in dirs {
                            if !form.sources.contains(&d) {
                                form.sources.push(d);
                            }
                        }
                        if form.name.is_empty() {
                            if let Some(n) = form.sources.first().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                                form.name = n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                            }
                        }
                    }
                }
                if !form.sources.is_empty() && ui.button("Clear").clicked() {
                    form.sources.clear();
                }
            });
            ui.checkbox(&mut form.skip_build_files, "Skip files that can be re-created (dependencies, compiler output, caches)");
            ui.horizontal(|ui| {
                ui.label(RichText::new("Name").color(DIM));
                ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(240.0).hint_text("documents"));
            });
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.label(RichText::new("2.  Where the backup goes").strong());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut form.destination).desired_width(430.0).hint_text("A folder on a drive or NAS"));
                if ui.button("Choose…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        let sub = if form.name.is_empty() { "backup".to_string() } else { form.name.clone() };
                        form.destination = d.join("GBackup").join(sub).display().to_string();
                    }
                }
            });
            ui.label(RichText::new("The backup is encrypted. Only someone with the recovery password can read it.").color(DIM).small());
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.label(RichText::new("3.  Fast restore (optional)").strong());
            ui.checkbox(&mut form.fast, "Also keep a copy on this computer, so restores are instant and work offline");
            if form.fast {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut form.fast_path).desired_width(430.0).hint_text("Folder for the local copy"));
                    if ui.button("Choose…").clicked() {
                        if let Some(d) = rfd::FileDialog::new().pick_folder() {
                            form.fast_path = d.join("GBackup-fast-restore").display().to_string();
                        }
                    }
                    if ui.add_enabled(!form.sources.is_empty() && !form.fast_path.is_empty(), egui::Button::new("Check space")).clicked() {
                        let (sources, path, out, ctx) = (form.sources.clone(), PathBuf::from(&form.fast_path), form.preview.clone(), ctx.clone());
                        std::thread::spawn(move || {
                            let r = space::fast_restore_preview(&sources, &path).map_err(|e| e.to_string());
                            if let Ok(mut o) = out.lock() {
                                *o = Some(r);
                            }
                            ctx.request_repaint();
                        });
                    }
                });
                match form.preview.lock().ok().and_then(|p| p.clone()) {
                    Some(Ok(p)) => {
                        let color = if p.fits { ACCENT } else { BAD };
                        ui.label(RichText::new(format!(
                            "This will use up to {} on this computer. {} is free now{}.",
                            human::bytes(p.estimated_bytes),
                            human::bytes(p.free_bytes),
                            match p.free_after_bytes {
                                Some(a) => format!(", about {} afterwards", human::bytes(a)),
                                None => ", which is not enough".into(),
                            }
                        )).color(color));
                        ui.label(RichText::new("The copy is compressed, so it is usually smaller, and grows slowly as history builds up.").color(DIM).small());
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(e).color(BAD));
                    }
                    None => {
                        ui.label(RichText::new("Press Check space to see exactly how much room it needs before you turn it on.").color(DIM).small());
                    }
                }
            }
        });
        ui.add_space(10.0);

        if let Some(e) = &form.error {
            ui.label(RichText::new(e).color(BAD));
        }
        ui.horizontal(|ui| {
            let ready = !form.name.is_empty() && !form.sources.is_empty() && !form.destination.is_empty() && (!form.fast || !form.fast_path.is_empty());
            create = primary(ui, "Create backup", ready && !busy).clicked();
            cancel = ui.button("Cancel").clicked();
        });

        if cancel {
            self.form = None;
            return;
        }
        if create {
            let plan = Plan {
                name: form.name.clone(),
                sources: form.sources.clone(),
                excludes: Vec::new(),
                destination: form.destination.clone(),
                destination_options: BTreeMap::new(),
                fast_restore: form.fast.then(|| PathBuf::from(&form.fast_path)),
                skip_build_files: form.skip_build_files,
                retries: 8,
            };
            if self.config.plan(&plan.name).is_ok() {
                form.error = Some(format!("There is already a backup called \"{}\".", plan.name));
                return;
            }
            self.form = None;
            let recovery = self.recovery.clone();
            let name = plan.name.clone();
            self.start(ctx, &name, "Setting up", move |_sink| {
                let mut config = Config::load().map_err(|e| e.to_string())?;
                let password = secrets::generate_password();
                config.add_plan(plan.clone()).map_err(|e| e.to_string())?;
                engine::init_plan(&config, &plan, &password).map_err(|e| e.to_string())?;
                secrets::set_password(&plan.name, &password).map_err(|e| e.to_string())?;
                config.save().map_err(|e| e.to_string())?;
                if let Ok(mut r) = recovery.lock() {
                    *r = Some((plan.name.clone(), password));
                }
                Ok("Ready. Press Back Up Now to make the first backup.".into())
            });
        }
    }
}
