//! GBackup desktop app: a native window over the same engine the CLI uses.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod logo;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use gbackup_core::schedule::{self, Auto, Schedule};
use gbackup_core::{config::Config, engine, human, secrets, space, Event, EventSink, Plan, SnapshotInfo};

const BG: Color32 = Color32::from_rgb(15, 17, 21);
const PANEL: Color32 = Color32::from_rgb(21, 24, 30);
const CARD: Color32 = Color32::from_rgb(28, 32, 40);
const LINE: Color32 = Color32::from_rgb(44, 50, 62);
const TEXT: Color32 = Color32::from_rgb(228, 232, 240);
const DIM: Color32 = Color32::from_rgb(138, 146, 162);
const ACCENT: Color32 = Color32::from_rgb(64, 186, 255);
const GOOD: Color32 = Color32::from_rgb(52, 199, 148);
const WARN: Color32 = Color32::from_rgb(240, 180, 70);
const BAD: Color32 = Color32::from_rgb(240, 98, 98);

/// Put a short label (the running percentage) on the Dock icon, or clear it.
#[cfg(target_os = "macos")]
fn set_dock_badge(label: Option<&str>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let text = label.map(NSString::from_str);
    app.dockTile().setBadgeLabel(text.as_deref());
}

#[cfg(not(target_os = "macos"))]
fn set_dock_badge(_label: Option<&str>) {}

fn main() -> eframe::Result {
    // Only one copy of the app at a time: a second launch just exits.
    let lock_path = gbackup_core::config::home_dir().map(|d| d.join("app.lock")).unwrap_or_else(|_| std::env::temp_dir().join("gbackup-app.lock"));
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let lock_file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path).ok();
    if let Some(file) = &lock_file {
        if !fs4::fs_std::FileExt::try_lock_exclusive(file).unwrap_or(true) {
            // Already running (maybe hidden in the menu bar): ask it to show itself.
            let _ = std::fs::write(lock_path.with_file_name("show.request"), b"");
            return Ok(());
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 680.0])
            .with_min_inner_size([820.0, 560.0])
            .with_icon(egui::IconData { rgba: logo::render(256), width: 256, height: 256 })
            .with_title("GBackup"),
        ..Default::default()
    };
    let result = eframe::run_native("GBackup", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
    drop(lock_file);
    result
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
    /// Recent (time, bytes done) samples, for the live speed.
    samples: VecDeque<(Instant, u64)>,
    /// Bytes per second right now.
    speed: f64,
    /// Speed over time, for the graph.
    speed_history: Vec<f32>,
    last_history: Instant,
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
                        run.bytes = false;
                        run.step_started = Instant::now();
                        run.samples.clear();
                        run.speed = 0.0;
                    }
                    Event::Progress { title, done, total, bytes } => {
                        run.step = title;
                        run.done = done;
                        run.total = total;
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
    tray_failed: bool,
    dock_badge: String,
    /// What each plan's automatic schedule is doing, refreshed by the scheduler tick.
    auto: BTreeMap<String, Auto>,
    last_tick: Option<Instant>,
    quitting: bool,
    tray_open_id: Option<tray_icon::menu::MenuId>,
    tray_quit_id: Option<tray_icon::menu::MenuId>,
    logo: egui::TextureHandle,
    /// Plan to start backing up as soon as the window opens (`--backup <plan>`).
    autostart: Option<String>,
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
            tray_failed: false,
            dock_badge: String::new(),
            auto: BTreeMap::new(),
            last_tick: None,
            quitting: false,
            tray_open_id: None,
            tray_quit_id: None,
            logo: cc.egui_ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([160, 160], &logo::render(160)),
                egui::TextureOptions::LINEAR,
            ),
            autostart: {
                let args: Vec<String> = std::env::args().collect();
                args.iter().position(|a| a == "--backup").and_then(|i| args.get(i + 1).cloned())
            },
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
                samples: VecDeque::new(),
                speed: 0.0,
                speed_history: Vec::new(),
                last_history: Instant::now(),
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
        let title = match self.run.lock().ok().as_deref() {
            Some(Some(run)) if run.outcome.is_none() => match run.fraction() {
                Some(f) => format!("{:.0}%", f * 100.0),
                None => "…".to_string(),
            },
            _ => String::new(),
        };

        // Dock icon badge.
        let badge = if self.config.settings.dock_progress { title.clone() } else { String::new() };
        if badge != self.dock_badge {
            set_dock_badge((!badge.is_empty()).then_some(badge.as_str()));
            self.dock_badge = badge;
        }

        // Menu bar / tray icon.
        if !self.config.settings.menu_bar_icon {
            self.tray = None;
            self.tray_title.clear();
            return;
        }
        if self.tray.is_none() && !self.tray_failed {
            // macOS tints a one-colour "template" icon itself; Windows and Linux
            // trays show the icon as drawn, so they get the full-colour mark.
            let size = if cfg!(target_os = "macos") { 44u32 } else { 32u32 };
            let rgba = if cfg!(target_os = "macos") { logo::render_template(size) } else { logo::render(size) };
            if let Ok(icon) = tray_icon::Icon::from_rgba(rgba, size, size) {
                use tray_icon::menu::{Menu, MenuItem};
                let menu = Menu::new();
                let open = MenuItem::new("Open GBackup", true, None);
                let quit = MenuItem::new("Quit GBackup", true, None);
                let _ = menu.append(&open);
                let _ = menu.append(&quit);
                self.tray_open_id = Some(open.id().clone());
                self.tray_quit_id = Some(quit.id().clone());
                let builder = tray_icon::TrayIconBuilder::new();
                #[cfg(target_os = "macos")]
                let builder = builder.with_icon_templated(icon);
                #[cfg(not(target_os = "macos"))]
                let builder = builder.with_icon(icon);
                match builder
                    .with_tooltip("GBackup")
                    .with_menu(Box::new(menu))
                    .build()
                {
                    Ok(t) => self.tray = Some(t),
                    Err(e) => {
                        if !self.tray_failed {
                            eprintln!("tray: {e}");
                        }
                        self.tray_failed = true;
                    }
                }
            }
        }
        if title != self.tray_title || (self.tray.is_some() && self.tray_title.is_empty() && !title.is_empty()) {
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
        _ => ("Protected", GOOD),
    }
}

fn row(ui: &mut egui::Ui, label: &str, value: impl Into<egui::WidgetText>) {
    ui.label(RichText::new(label).color(DIM));
    ui.label(value);
    ui.end_row();
}

impl App {
    fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Work that must keep going while the window is hidden.
    fn background(&mut self, ctx: &egui::Context) {
        self.update_tray();

        // Menu bar / tray menu.
        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            if Some(&event.id) == self.tray_open_id.as_ref() {
                self.show_window(ctx);
            } else if Some(&event.id) == self.tray_quit_id.as_ref() {
                // Never quit in the middle of a backup: show the window instead.
                if self.busy() {
                    self.show_window(ctx);
                } else {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // A second launch asked us to show the window.
        if let Ok(dir) = gbackup_core::config::home_dir() {
            let request = dir.join("show.request");
            if request.exists() {
                let _ = std::fs::remove_file(&request);
                self.show_window(ctx);
            }
        }

        // Closing the window keeps GBackup running in the menu bar, so
        // scheduled backups still happen. A running backup is never cut off.
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            let stay = self.busy() || (self.config.settings.menu_bar_icon && self.tray.is_some());
            if stay {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        // Scheduler: look every 20 seconds.
        let tick_due = self.last_tick.is_none_or(|t| t.elapsed().as_secs() >= 20);
        if tick_due {
            self.last_tick = Some(Instant::now());
            if !self.busy() {
                if let Ok(fresh) = Config::load() {
                    self.config = fresh;
                }
            }
            let now = chrono::Utc::now().timestamp();
            let mut start = None;
            self.auto.clear();
            for plan in &self.config.plans {
                let status = schedule::auto_status(&self.config, plan, now);
                if status == Auto::Due && start.is_none() {
                    start = Some(plan.clone());
                }
                self.auto.insert(plan.name.clone(), status);
            }
            if let (Some(plan), false) = (start, self.busy()) {
                self.start_backup(ctx, plan);
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(if self.busy() { 1 } else { 5 }));
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.background(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(name) = self.autostart.take() {
            if let Ok(plan) = self.config.plan(&name).cloned() {
                self.selected = Some(name);
                self.start_backup(&ctx, plan);
            }
        }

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
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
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
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(40.0, 40.0)));
            ui.label(RichText::new("GBackup").size(20.0).strong());
        });
        ui.add_space(6.0);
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

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            let before = (
                self.config.settings.menu_bar_icon,
                self.config.settings.dock_progress,
                self.config.settings.wait_on_low_battery,
            );
            let (bar, dock) = if cfg!(target_os = "macos") {
                ("Show in menu bar", "Percentage on Dock icon")
            } else {
                ("Show in system tray", "Progress on taskbar icon")
            };
            ui.checkbox(&mut self.config.settings.wait_on_low_battery, RichText::new("Wait for power on low battery").size(12.5));
            ui.checkbox(&mut self.config.settings.dock_progress, RichText::new(dock).size(12.5));
            ui.checkbox(&mut self.config.settings.menu_bar_icon, RichText::new(bar).size(12.5));
            ui.label(RichText::new("SETTINGS").size(11.0).color(DIM));
            if before
                != (
                    self.config.settings.menu_bar_icon,
                    self.config.settings.dock_progress,
                    self.config.settings.wait_on_low_battery,
                )
            {
                // Re-read from disk first so plans changed by a running job are not overwritten.
                if let Ok(mut fresh) = Config::load() {
                    fresh.settings = self.config.settings.clone();
                    let _ = fresh.save();
                    self.tray_failed = false;
                }
            }
        });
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
        // One quiet line about the automatic schedule. No pop-ups, no nagging.
        match self.auto.get(&plan.name) {
            Some(Auto::Held { hold, .. }) => {
                ui.label(RichText::new(hold.describe()).color(WARN));
            }
            Some(Auto::Waiting { next_unix }) => {
                ui.label(RichText::new(format!("Next automatic backup: {}", human::date(*next_unix))).color(DIM));
            }
            Some(Auto::Due) => {
                ui.label(RichText::new("Automatic backup is starting.").color(DIM));
            }
            _ => {}
        }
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
                    None => running_ui(ui, run),
                    Some(Ok(msg)) => {
                        ui.horizontal_wrapped(|ui| {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 8.0, GOOD);
                            let c = rect.center();
                            ui.painter().line(
                                vec![c + egui::vec2(-4.0, 0.0), c + egui::vec2(-1.0, 3.0), c + egui::vec2(4.5, -3.5)],
                                egui::Stroke::new(2.0, BG),
                            );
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

        if !self.busy() || self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.plan != plan.name)).unwrap_or(false) {
            let snaps = info.snapshots.clone().unwrap_or_default();
            let fast = snaps.iter().filter(|s| s.fast_restore).count();
            card(ui, |ui| {
                ui.columns(4, |cols| {
                    cell(
                        &mut cols[0],
                        "Last successful backup",
                        &human::ago(state.last_success_unix),
                        &state.last_success_unix.map(human::date).unwrap_or_else(|| "Run the first backup".into()),
                        // Colour only when it means something.
                        (color != GOOD).then_some(color),
                    );
                    cell(
                        &mut cols[1],
                        "Protected",
                        &state.last_bytes_processed.map(human::bytes).unwrap_or_else(|| "Nothing yet".into()),
                        &state.last_files.map(|f| format!("{f} files")).unwrap_or_default(),
                        None,
                    );
                    cell(
                        &mut cols[2],
                        "Restore points",
                        &snaps.len().to_string(),
                        &if fast > 0 { format!("{fast} with fast restore") } else { "moments you can go back to".into() },
                        None,
                    );
                    cell(
                        &mut cols[3],
                        "Last verified",
                        &human::ago(state.last_verified_unix),
                        &state.last_verified_unix.map(human::date).unwrap_or_else(|| "Press Verify to prove it".into()),
                        state.last_verified_unix.is_none().then_some(WARN),
                    );
                });
            });
            ui.add_space(6.0);
            if snaps.len() > 1 {
                card(ui, |ui| history_chart(ui, &snaps));
                ui.add_space(6.0);
            }
        }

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
                ui.label(RichText::new("Automatic").color(DIM));
                ui.horizontal(|ui| {
                    let mut chosen = plan.schedule;
                    egui::ComboBox::from_id_salt("schedule").selected_text(chosen.describe()).show_ui(ui, |ui| {
                        let daily = match plan.schedule {
                            Schedule::Daily { hour, minute } => Schedule::Daily { hour, minute },
                            _ => Schedule::Daily { hour: 12, minute: 0 },
                        };
                        for option in [
                            Schedule::Off,
                            Schedule::Every { hours: 1 },
                            Schedule::Every { hours: 6 },
                            Schedule::Every { hours: 12 },
                            daily,
                        ] {
                            ui.selectable_value(&mut chosen, option, option.describe());
                        }
                    });
                    if let Schedule::Daily { hour, minute } = chosen {
                        let mut h = hour;
                        egui::ComboBox::from_id_salt("schedule-hour").width(96.0).selected_text(schedule::clock(h, minute)).show_ui(ui, |ui| {
                            for candidate in 0..24u8 {
                                ui.selectable_value(&mut h, candidate, schedule::clock(candidate, 0));
                            }
                        });
                        if h != hour {
                            chosen = Schedule::Daily { hour: h, minute: 0 };
                        }
                    }
                    if chosen != plan.schedule {
                        if let Ok(mut fresh) = Config::load() {
                            if let Ok(p) = fresh.plan_mut(&plan.name) {
                                p.schedule = chosen;
                            }
                            if fresh.save().is_ok() {
                                self.config = fresh;
                                self.last_tick = None;
                            }
                        }
                    }
                });
                ui.end_row();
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
                                ui.label(RichText::new("fast restore").color(GOOD).small());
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
            egui::CollapsingHeader::new(RichText::new("Not sure where? A short guide").color(ACCENT)).show(ui, |ui| {
                for (title, body) in [
                    ("An external drive", "The simplest choice. Plug in a USB drive with more free space than your folders use, then press Choose and pick it. Leave it plugged in, or plug it in now and then: GBackup starts by itself when it sees the drive."),
                    ("A NAS (Synology, QNAP…)", "Connect to the NAS share first so it shows up as a drive (Finder: Go, Connect to Server. Windows: Map network drive). Then press Choose and pick it. Good for laptops: backups wait while you are away and start when the share is connected again."),
                    ("Somewhere outside your home", "A drive at home is lost with the computer in a fire or theft. For the things you could never replace, add a second backup that lives elsewhere: a drive kept at work, a NAS at a relative's house, or cloud storage."),
                ] {
                    ui.label(RichText::new(title).strong());
                    ui.label(RichText::new(body).color(DIM));
                    ui.add_space(4.0);
                }
                ui.label(RichText::new("GBackup makes its own folder at the place you choose and does not touch anything else there.").color(DIM).small());
            });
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
                schedule: Schedule::Daily { hour: 12, minute: 0 },
                retention: gbackup_core::config::Retention::Smart,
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

/// One headline figure. Plain by default; coloured only when it needs attention.
fn cell(ui: &mut egui::Ui, label: &str, big: &str, small: &str, attention: Option<Color32>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(label).size(12.0).color(DIM));
        ui.label(RichText::new(big).size(21.0).strong().color(attention.unwrap_or(TEXT)));
        ui.label(RichText::new(small).size(12.0).color(DIM));
    });
}

/// A lit blue dot with a soft haze, used to mark "now" on the gauge and the graph.
fn glow_dot(painter: &egui::Painter, at: egui::Pos2, radius: f32) {
    for (scale, alpha) in [(3.2, 0.07), (2.4, 0.12), (1.7, 0.22)] {
        painter.circle_filled(at, radius * scale, ACCENT.gamma_multiply(alpha));
    }
    painter.circle_filled(at, radius, ACCENT);
    painter.circle_filled(at, radius * 0.45, Color32::from_rgb(214, 240, 255));
}

/// Ring gauge with the percentage in the middle (or a sweeping arc while the size is unknown).
fn gauge(ui: &mut egui::Ui, fraction: Option<f32>, size: f32) {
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
    let band = |from: f32, to: f32, width: f32, color: Color32| {
        let n = (((to - from).abs() * 60.0) as usize).max(2);
        let mut mesh = egui::Mesh::default();
        for i in 0..=n {
            let a = from + (to - from) * i as f32 / n as f32 - std::f32::consts::FRAC_PI_2;
            let dir = egui::vec2(a.cos(), a.sin());
            mesh.colored_vertex(c + dir * (r - width / 2.0), color);
            mesh.colored_vertex(c + dir * (r + width / 2.0), color);
            if i > 0 {
                let k = (i as u32) * 2;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k, k + 1);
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
            painter.text(c + egui::vec2(0.0, size * 0.19), egui::Align2::CENTER_CENTER, "complete", egui::FontId::proportional(12.0), DIM);
        }
        None => {
            let t = ui.input(|i| i.time) as f32 * 2.4;
            arc(t, t + 1.5);
            painter.text(c, egui::Align2::CENTER_CENTER, "working", egui::FontId::proportional(14.0), DIM);
        }
    }
}

/// Filled line graph of recent speed.
fn sparkline(ui: &mut egui::Ui, values: &[f32], height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, Color32::from_rgb(20, 23, 29));
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], egui::Stroke::new(1.0, Color32::from_rgb(30, 35, 44)));
    }
    if values.len() < 2 {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "measuring speed", egui::FontId::proportional(12.0), DIM);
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

fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(label).size(10.5).color(DIM));
        ui.label(RichText::new(value).size(15.0).strong());
    });
    ui.add_space(14.0);
}

/// The live view of a running backup, restore or verify.
fn running_ui(ui: &mut egui::Ui, run: &Run) {
    let frac = run.fraction();
    ui.horizontal(|ui| {
        gauge(ui, frac, 150.0);
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&run.phase).size(16.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&run.step).color(DIM).small());
                });
            });
            ui.horizontal(|ui| {
                if run.bytes {
                    ui.label(RichText::new(format!("{}/s", human::bytes(run.speed as u64))).size(30.0).strong().color(ACCENT));
                    ui.label(RichText::new("current speed").color(DIM));
                } else {
                    ui.label(RichText::new(&run.step).size(22.0).strong());
                }
            });
            sparkline(ui, &run.speed_history, 48.0);
            ui.horizontal(|ui| {
                if let (true, Some(total)) = (run.bytes, run.total) {
                    stat(ui, "DONE", &format!("{} of {}", human::bytes(run.done), human::bytes(total)));
                    let left = if run.speed > 1.0 && total > run.done {
                        format!("about {}", human::duration(((total - run.done) as f64 / run.speed) as u64))
                    } else {
                        "working it out".into()
                    };
                    stat(ui, "TIME LEFT", &left);
                } else if let Some(total) = run.total {
                    stat(ui, "DONE", &format!("{} of {}", run.done, total));
                }
                stat(ui, "RUNNING FOR", &human::duration(run.started.elapsed().as_secs()));
            });
        });
    });
    if let Some(retry) = &run.retry {
        ui.label(RichText::new(retry).color(WARN));
    }
}

/// Bars of new data added by each recent backup.
fn history_chart(ui: &mut egui::Ui, snaps: &[SnapshotInfo]) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Backup history").strong());
        ui.label(RichText::new("new data sent each time").color(DIM).small());
    });
    let recent: Vec<&SnapshotInfo> = snaps.iter().rev().take(40).rev().collect();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 64.0), egui::Sense::hover());
    let max = recent.iter().filter_map(|s| s.bytes_added).max().unwrap_or(1).max(1) as f32;
    let slot = (rect.width() / recent.len().max(12) as f32).min(34.0);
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
                ui.label(human::date(s.time_unix));
                ui.label(format!("{} new data", human::bytes(s.bytes_added.unwrap_or(0))));
            });
        }
    }
}
