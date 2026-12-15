//! GBackup desktop app: a native window over the same engine the CLI uses.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// "And whatsoever ye do in word or deed, do all in the name of the Lord Jesus, giving thanks to God and the
// Father by him." Colossians 3:17 (KJV)
mod i18n;
mod logo;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use gbackup_core::schedule::{self, Auto, Schedule};
use gbackup_core::activity::FileState;
use gbackup_core::config::Retention;
use gbackup_core::{config::Config, engine, human, secrets, space, Entry, Event, EventSink, FileVersion, Listing, Plan, SnapshotInfo};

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
    // A crash is written to the log, and reported if the person allows reports.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        gbackup_core::report::crash(info, "desktop");
    }));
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
    // Started at login: no window, only the icon in the menu bar or tray.
    let hidden = std::env::args().any(|a| a == "--hidden");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_visible(!hidden)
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
    /// Started by the schedule rather than by the user.
    automatic: bool,
    /// Recent (time, bytes done) samples, for the live speed.
    samples: VecDeque<(Instant, u64)>,
    /// Bytes per second right now.
    speed: f64,
    /// Speed over time, for the graph.
    speed_history: Vec<f32>,
    last_history: Instant,
    /// The file being handled now, and whether its data is being sent.
    current: Option<(String, FileState)>,
    /// The last few files that had something to send, newest first.
    recent: VecDeque<(String, FileState)>,
    /// Files with new data, and files checked and found unchanged, so far.
    sent_files: u64,
    same_files: u64,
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

/// What the file browser is showing, filled in off the UI thread.
#[derive(Default)]
struct BrowseData {
    loading: bool,
    listing: Option<Result<Listing, String>>,
    /// Search results, when a search is showing instead of a folder.
    found: Option<Result<Vec<Entry>, String>>,
    /// Versions of one file: (path, versions).
    versions: Option<(String, Result<Vec<FileVersion>, String>)>,
}

/// Looking inside one point in time.
struct Browser {
    plan: Plan,
    snapshot: String,
    time_unix: i64,
    query: String,
    data: Arc<Mutex<BrowseData>>,
}

#[derive(Default, Clone)]
struct NewPlan {
    name: String,
    sources: Vec<PathBuf>,
    destination: String,
    skip_build_files: bool,
    fast: bool,
    fast_path: String,
    preview: Arc<Mutex<Option<Result<space::FastRestorePreview, String>>>>,
    /// Recovery password, asked for only when the destination already holds a backup.
    existing_password: String,
    /// Which page of the walkthrough is showing.
    step: usize,
    /// True for the very first backup: the walkthrough opens with a welcome page.
    first_run: bool,
    filters: Vec<String>,
    excludes: Vec<String>,
    new_exclude: String,
    schedule: Schedule,
    retention: Retention,
    /// Drives and shares connected right now, looked up when the walkthrough opens.
    places: Vec<space::Place>,
    suggested: Vec<(String, PathBuf)>,
    error: Option<String>,
    /// The person has typed in the name box, so it is theirs and is not filled in for them again.
    name_touched: bool,
    /// The destination last looked at, and whether it already holds a backup.
    checked_destination: (String, bool),
}

/// Connecting this computer to a backup that already exists.
struct Connect {
    folder: PathBuf,
    /// Whether a backup was found there, looked up once when the folder was chosen.
    found: bool,
    password: String,
    error: Option<String>,
}

struct App {
    config: Config,
    connect: Option<Connect>,
    /// The walkthrough's answers while its backup is being set up, to give back if that fails.
    setting_up: Option<NewPlan>,
    /// A history rule the person picked that would remove old points in time, waiting for their yes.
    pending_keep: Option<(String, Retention)>,
    /// The backup the user asked to remove, waiting for "are you sure".
    pending_remove: Option<String>,
    /// The backup being renamed: (its name, the text typed so far, what went wrong).
    renaming: Option<(String, String, Option<String>)>,
    /// Adding a network address to a backup: (backup, typed text, problem).
    adding_share: Option<(String, String, Option<String>)>,
    /// A newer version, once the check at opening has found one.
    update: Arc<Mutex<Option<String>>>,
    update_checking: Arc<std::sync::atomic::AtomicBool>,
    update_asked: bool,
    /// Ticked in that dialog: also delete the backed-up files.
    remove_files: bool,
    /// Looked up once when that dialog opens: (backup, folder can be deleted, fast-restore copy).
    remove_probe: Option<(String, bool, Option<PathBuf>)>,
    /// The last failure each backup told the person about, so the same one is said once.
    told: BTreeMap<String, String>,
    /// Whether GBackup starts at login, read when Settings opens (asking the system each frame is slow).
    at_login: bool,
    selected: Option<String>,
    run: Shared,
    info: Arc<Mutex<BTreeMap<String, Info>>>,
    form: Option<NewPlan>,
    browser: Option<Browser>,
    /// Editing what an existing backup leaves out: (plan, build files, filters, own patterns, text box).
    filter_edit: Option<(String, bool, Vec<String>, Vec<String>, String)>,
    settings_open: bool,
    /// A recovery password the person asked to see: (plan, password or the reason it could not be read).
    revealed: Option<(String, Result<String, String>)>,
    /// A short confirmation shown in the sidebar (e.g. after copying report details).
    toast: Option<(String, Instant)>,
    /// When each plan was last reported overdue, so it is said once a day at most.
    overdue_notified: BTreeMap<String, Instant>,
    /// Shown once after creating a plan.
    recovery: Arc<Mutex<Option<(String, String)>>>,
    handled_finish: bool,
    tray: Option<Tray>,
    /// Started without a window (at login). If no tray icon can be shown, the window is shown after all.
    started_hidden: bool,
    hide_frames: u8,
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
    /// Plan whose newest backup to open in the file browser (`--browse <plan>`).
    autobrowse: Option<String>,
}

use egui_phosphor::regular as icon;
use i18n::{tf, tr};

/// The icon in the menu bar or system tray.
///
/// macOS and Windows make it on the app's own thread. Linux trays are drawn by
/// GTK, which needs a thread and an event loop of its own: that thread is
/// started once, lives as long as the app, and is sent plain data only (the
/// picture, the menu wording), never anything GTK owns.
enum Tray {
    #[cfg(not(target_os = "linux"))]
    Native(tray_icon::TrayIcon),
    #[cfg(target_os = "linux")]
    Gtk(std::sync::mpsc::Sender<TrayMsg>),
}

/// The two menu items, known by name so any thread can tell which was chosen.
const TRAY_OPEN: &str = "gbackup-open";
const TRAY_QUIT: &str = "gbackup-quit";

#[cfg(target_os = "linux")]
enum TrayMsg {
    Show { rgba: Vec<u8>, size: u32, open: String, quit: String, done: std::sync::mpsc::Sender<bool> },
    Hide,
    Title(Option<String>),
}

fn tray_menu(open: &str, quit: &str) -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem};
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id(TRAY_OPEN, open, true, None));
    let _ = menu.append(&MenuItem::with_id(TRAY_QUIT, quit, true, None));
    menu
}

impl Tray {
    #[cfg(not(target_os = "linux"))]
    fn show(rgba: Vec<u8>, size: u32, open: String, quit: String) -> Result<Self, String> {
        let icon = tray_icon::Icon::from_rgba(rgba, size, size).map_err(|e| e.to_string())?;
        let builder = tray_icon::TrayIconBuilder::new();
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        builder.with_tooltip("GBackup").with_menu(Box::new(tray_menu(&open, &quit))).build().map(Tray::Native).map_err(|e| e.to_string())
    }

    #[cfg(target_os = "linux")]
    fn show(rgba: Vec<u8>, size: u32, open: String, quit: String) -> Result<Self, String> {
        use std::sync::mpsc::{channel, Sender};
        use std::sync::{Mutex, OnceLock};
        static THREAD: OnceLock<Mutex<Option<Sender<TrayMsg>>>> = OnceLock::new();
        // The tray needs a system library that not every desktop has. Without it
        // GBackup runs as a plain window: closing it then quits the app.
        let library_present = ["libayatana-appindicator3.so.1", "libappindicator3.so.1", "libayatana-appindicator3.so", "libappindicator3.so"].iter().any(|name| {
            let Ok(name) = std::ffi::CString::new(*name) else { return false };
            // Safety: dlopen with a valid C string; the handle is closed again at once.
            unsafe {
                let handle = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY);
                if handle.is_null() {
                    false
                } else {
                    libc::dlclose(handle);
                    true
                }
            }
        });
        if !library_present {
            return Err("no system tray library (libayatana-appindicator3) on this computer; GBackup runs without a tray icon".into());
        }
        let slot = THREAD.get_or_init(|| {
            let (tx, rx) = channel::<TrayMsg>();
            let (ready_tx, ready_rx) = channel::<bool>();
            let started = std::thread::Builder::new().name("gbackup-tray".into()).spawn(move || {
                if gtk::init().is_err() {
                    let _ = ready_tx.send(false);
                    return;
                }
                let _ = ready_tx.send(true);
                let mut tray: Option<tray_icon::TrayIcon> = None;
                gtk::glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
                    while let Ok(msg) = rx.try_recv() {
                        match msg {
                            TrayMsg::Show { rgba, size, open, quit, done } => {
                                let menu = tray_menu(&open, &quit);
                                match &tray {
                                    Some(t) => {
                                        t.set_menu(Some(Box::new(menu)));
                                        let _ = t.set_visible(true);
                                    }
                                    None => {
                                        tray = tray_icon::Icon::from_rgba(rgba, size, size)
                                            .ok()
                                            .and_then(|icon| tray_icon::TrayIconBuilder::new().with_icon(icon).with_tooltip("GBackup").with_menu(Box::new(menu)).build().ok());
                                    }
                                }
                                let _ = done.send(tray.is_some());
                            }
                            TrayMsg::Hide => {
                                if let Some(t) = &tray {
                                    let _ = t.set_visible(false);
                                }
                            }
                            TrayMsg::Title(title) => {
                                if let Some(t) = &tray {
                                    t.set_title(title.as_deref());
                                }
                            }
                        }
                    }
                    gtk::glib::ControlFlow::Continue
                });
                gtk::main();
            });
            let ok = started.is_ok() && ready_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false);
            Mutex::new(ok.then_some(tx))
        });
        let tx = slot.lock().ok().and_then(|s| s.clone()).ok_or("this desktop has no system tray GBackup can use")?;
        // Wait to hear whether the icon really appeared: an app that believes
        // it has a tray when it has none would hide itself with no way back.
        let (done, shown) = channel::<bool>();
        tx.send(TrayMsg::Show { rgba, size, open, quit, done }).map_err(|e| e.to_string())?;
        if shown.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false) {
            Ok(Tray::Gtk(tx))
        } else {
            Err("the system tray did not accept GBackup's icon; GBackup runs without one".into())
        }
    }

    fn set_title(&self, title: Option<&str>) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Tray::Native(t) => t.set_title(title),
            #[cfg(target_os = "linux")]
            Tray::Gtk(tx) => {
                let _ = tx.send(TrayMsg::Title(title.map(str::to_string)));
            }
        }
    }

    fn set_tooltip(&self, text: String) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Tray::Native(t) => {
                let _ = t.set_tooltip(Some(text));
            }
            // Linux trays have no tooltip; the percentage is the title.
            #[cfg(target_os = "linux")]
            Tray::Gtk(_) => drop(text),
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Tray {
    fn drop(&mut self) {
        let Tray::Gtk(tx) = self;
        let _ = tx.send(TrayMsg::Hide);
    }
}

/// A label with an icon in front of it, in the current language.
fn ic(icon: &str, text: &str) -> String {
    format!("{icon}  {}", tr(text))
}

/// The same for a name that must be shown as it is (a file, a folder, a drive).
fn ic_raw(icon: &str, name: &str) -> String {
    format!("{icon}  {name}")
}

/// A date and time. English gets the familiar form; other languages get the
/// plain year-month-day form everyone reads the same way.
fn date_text(unix: i64) -> String {
    if i18n::current() == "en" {
        human::date(unix)
    } else {
        chrono::DateTime::from_timestamp(unix, 0)
            .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d  %H:%M").to_string())
            .unwrap_or_default()
    }
}

const DONATE_URL: &str = "https://gbackupapp.com/donate/";
const SUPPORT_URL: &str = "https://gworkshop.app/support/";

fn new_plan_form(first_run: bool) -> NewPlan {
    NewPlan {
        skip_build_files: true,
        step: if first_run { 0 } else { 1 },
        first_run,
        filters: gbackup_core::filters::recommended(),
        schedule: Schedule::Daily { hour: 12, minute: 0 },
        retention: Retention::Smart,
        places: space::connected_places(),
        suggested: space::suggested_folders(),
        ..Default::default()
    }
}

/// Open a file or folder in the system's own viewer.
fn open_in_system(path: &std::path::Path) {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// What to paste into a bug report: version, system and the recent log, with
/// the home folder's name taken out.
/// Where a restore really goes. Restoring into a folder that already has
/// files in it would replace those with the older, backed-up versions, so
/// the files go into a new folder inside it instead, named for today.
/// Nothing the person has now is ever written over.
fn safe_restore_target(picked: PathBuf) -> PathBuf {
    let empty = std::fs::read_dir(&picked).is_ok_and(|mut d| !d.any(|e| e.is_ok_and(|e| e.file_name() != ".DS_Store")));
    if empty || !picked.exists() {
        return picked;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M").to_string();
    let mut target = picked.join(format!("Restored {stamp}"));
    let mut n = 2;
    while target.exists() {
        target = picked.join(format!("Restored {stamp} ({n})"));
        n += 1;
    }
    target
}

fn diagnostics() -> String {
    let mut text = format!("{}\n\nRecent activity:\n", gbackup_core::logfile::system_line());
    for line in gbackup_core::logfile::tail(80) {
        // The same scrubbing as an automatic report: no file names, folders or paths.
        text.push_str(&gbackup_core::report::scrub(&line));
        text.push('\n');
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = home.to_string_lossy().into_owned();
        if home.len() > 3 {
            text = text.replace(&home, "~");
        }
    }
    text
}

/// The tick boxes for what a backup leaves out. Shared by the walkthrough and
/// by "Change" on an existing backup.
fn filter_picker(ui: &mut egui::Ui, skip_build: &mut bool, filters: &mut Vec<String>, excludes: &mut Vec<String>, new_exclude: &mut String) {
    let toggle = |ui: &mut egui::Ui, on: &mut bool, name: &str, what: &str, examples: &str| {
        ui.checkbox(on, RichText::new(tr(name)).strong());
        ui.indent(name, |ui| {
            ui.label(RichText::new(tr(what)).color(DIM));
            ui.label(RichText::new(tr(format!("For example: {examples}"))).color(DIM).small());
        });
        ui.add_space(2.0);
    };
    ui.label(RichText::new(tr("Your own")).strong());
    ui.label(RichText::new(tr("Leave out one folder or file by choosing it, or type a name or a file type like *.psd to leave out everywhere. Several at once: separate them with commas, or paste a list.")).color(DIM).small());
    ui.add_space(2.0);
    let add = |excludes: &mut Vec<String>, text: &str| {
        // One rule per line; commas and semicolons separate rules too.
        for piece in text.split(['\n', '\r', ',', ';']) {
            if let Some(p) = gbackup_core::filters::normalize(piece) {
                if !excludes.contains(&p) {
                    excludes.push(p);
                }
            }
        }
    };
    ui.horizontal_wrapped(|ui| {
        if ui.button(ic(icon::FOLDER, "Leave out a folder…")).clicked() {
            for dir in rfd::FileDialog::new().pick_folders().unwrap_or_default() {
                add(excludes, &exact_path(&dir));
            }
        }
        if ui.button(ic(icon::FILE, "Leave out a file…")).clicked() {
            for file in rfd::FileDialog::new().pick_files().unwrap_or_default() {
                add(excludes, &exact_path(&file));
            }
        }
        if ui.button(ic(icon::CLIPBOARD_TEXT, "Paste rules")).on_hover_text(tr("Adds every line of the text you copied as a rule.")).clicked() {
            if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                add(excludes, &text);
            }
        }
        if ui.add_enabled(!excludes.is_empty(), egui::Button::new(ic(icon::COPY, "Copy rules"))).on_hover_text(tr("Copies your rules, one per line, to paste into another backup or computer.")).clicked() {
            ui.ctx().copy_text(excludes.iter().map(|p| rule_text(p)).collect::<Vec<_>>().join("\n"));
        }
    });
    ui.horizontal(|ui| {
        let field = ui.add(egui::TextEdit::singleline(new_exclude).desired_width(260.0).hint_text(tr("Old Stuff   or   *.psd")));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button(ic(icon::PLUS, "Add")).clicked() || enter {
            add(excludes, new_exclude);
            new_exclude.clear();
        }
    });
    let mut remove = None;
    for (i, pattern) in excludes.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button(ic(icon::X, "Remove")).clicked() {
                remove = Some(i);
            }
            ui.add(egui::Label::new(RichText::new(rule_text(pattern)).monospace().size(12.5)).truncate());
        });
    }
    if let Some(i) = remove {
        excludes.remove(i);
    }
    ui.add_space(6.0);
    ui.separator();
    ui.label(RichText::new(tr("Ready-made")).strong());
    for f in gbackup_core::filters::LIBRARY {
        let mut on = filters.iter().any(|x| x == f.id);
        let before = on;
        toggle(ui, &mut on, f.name, f.description, f.examples());
        if on != before {
            if on {
                filters.push(f.id.to_string());
            } else {
                filters.retain(|x| x != f.id);
            }
        }
    }
    toggle(
        ui,
        skip_build,
        "Developer build files",
        "Dependency folders and compiler output that tools rebuild. Your source code is always kept.",
        "node_modules, Rust target folders, Python virtual environments",
    );
}

/// A rule as the person wrote it: the stored pattern without its "anywhere" prefix.
fn rule_text(pattern: &str) -> String {
    pattern.trim_start_matches("**/").to_string()
}

/// A chosen folder or file as a rule that matches only that one.
fn exact_path(path: &std::path::Path) -> String {
    let full = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = full.display().to_string();
    // Windows spells canonical paths with a prefix the rules do not use.
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let config = Config::load().unwrap_or_default();
        i18n::set(if config.settings.language.is_empty() { i18n::system_language() } else { &config.settings.language });
        style(&cc.egui_ctx);
        let selected = config.plans.first().map(|p| p.name.clone());
        let app = Self {
            config,
            selected,
            run: Arc::new(Mutex::new(None)),
            info: Arc::new(Mutex::new(BTreeMap::new())),
            form: None,
            browser: None,
            filter_edit: None,
            settings_open: false,
            revealed: None,
            connect: None,
            setting_up: None,
            pending_keep: None,
            pending_remove: None,
            renaming: None,
            adding_share: None,
            update: Arc::new(Mutex::new(None)),
            update_checking: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_asked: false,
            remove_files: false,
            remove_probe: None,
            told: BTreeMap::new(),
            at_login: gbackup_core::autostart::enabled(),
            toast: None,
            overdue_notified: BTreeMap::new(),
            recovery: Arc::new(Mutex::new(None)),
            handled_finish: true,
            tray: None,
            tray_title: String::new(),
            tray_failed: false,
            started_hidden: std::env::args().any(|a| a == "--hidden"),
            hide_frames: 4,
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
            autobrowse: {
                let args: Vec<String> = std::env::args().collect();
                args.iter().position(|a| a == "--browse").and_then(|i| args.get(i + 1).cloned())
            },
        };
        if let Some(name) = app.selected.clone() {
            app.load_info(&name, &cc.egui_ctx);
        }
        // Nothing set up yet: open straight into the walkthrough.
        let mut app = app;
        if app.config.plans.is_empty() {
            app.form = Some(new_plan_form(true));
        }
        // `--connect <folder>` opens straight at "I already have a backup" for
        // that drive, as the recovery drive's instructions describe.
        {
            let args: Vec<String> = std::env::args().collect();
            if let Some(folder) = args.iter().position(|a| a == "--connect").and_then(|i| args.get(i + 1)) {
                let folder = PathBuf::from(folder);
                let error = engine::find_backup_in(&folder).is_none().then(|| "No backup was found there. Choose the drive itself, or the folder the backup was kept in.".to_string());
                app.connect = Some(Connect { found: error.is_none(), folder, password: String::new(), error });
            }
        }
        if std::env::args().any(|a| a == "--settings") {
            app.settings_open = true;
            app.form = None;
        }
                // `--walkthrough <page>` opens the walkthrough at a page with sample
        // answers filled in. Used for screenshots and the manual.
        let args: Vec<String> = std::env::args().collect();
        if let Some(page) = args.iter().position(|a| a == "--walkthrough").and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<usize>().ok()) {
            let mut form = new_plan_form(true);
            form.step = page.min(5);
            form.name = "documents".into();
            form.sources = form.suggested.iter().take(2).map(|(_, p)| p.clone()).collect();
            form.destination = form
                .places
                .first()
                .map(|p| p.path.join("GBackup").join("documents").display().to_string())
                .unwrap_or_else(|| "/Volumes/Backup Drive/GBackup/documents".into());
            app.form = Some(form);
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
                automatic: false,
                samples: VecDeque::new(),
                speed: 0.0,
                speed_history: Vec::new(),
                last_history: Instant::now(),
                current: None,
                recent: VecDeque::new(),
                sent_files: 0,
                same_files: 0,
            });
        }
        self.handled_finish = false;
        let (run, ctx) = (self.run.clone(), ctx.clone());
        std::thread::spawn(move || {
            let sink: Arc<dyn EventSink> = Arc::new(Sink { run: run.clone(), ctx: ctx.clone() });
            // A fault inside the job must end as an error on screen, never as a
            // job that looks as if it is still running for ever.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(sink)))
                .unwrap_or_else(|_| Err("GBackup hit an internal fault and stopped this job. The details are in the log.".to_string()));
            if let Err(problem) = &outcome {
                // Sent only if the person allows reports, and only for faults that are ours to fix.
                let _ = gbackup_core::report::problem(kind, problem, "desktop");
            }
            if let Ok(mut guard) = run.lock() {
                if let Some(r) = guard.as_mut() {
                    r.outcome = Some(outcome);
                }
            }
            ctx.request_repaint();
        });
    }

    /// Ask, off the interface thread, whether a newer version is out.
    /// Change a backup's network addresses and save.
    fn change_share(&mut self, name: &str, change: impl FnOnce(&mut Plan) -> bool) {
        if let Ok(mut fresh) = Config::load() {
            if fresh.plan_mut(name).map(change).unwrap_or(false) && fresh.save().is_ok() {
                self.config = fresh;
            }
        }
    }

    fn check_for_update(&self, ctx: &egui::Context) {
        use std::sync::atomic::Ordering;
        if self.update_checking.swap(true, Ordering::Relaxed) {
            return;
        }
        let (slot, flag, ctx) = (self.update.clone(), self.update_checking.clone(), ctx.clone());
        std::thread::spawn(move || {
            let found = gbackup_core::update::newer_version();
            if let Ok(mut s) = slot.lock() {
                *s = found;
            }
            flag.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    fn notify(&self, title: &str, body: &str) {
        if !self.config.settings.notify_on_problems {
            return;
        }
        let _ = notify_rust::Notification::new().appname("GBackup").summary(title).body(body).show();
    }

    fn start_backup(&mut self, ctx: &egui::Context, plan: Plan, automatic: bool) {
        let name = plan.name.clone();
        self.start(ctx, &name, "Backing up", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::run_backup(&config, &plan, sink).map_err(|e| e.to_string())?;
            // Each sentence is put into the person's language on its own, with
            // the numbers placed afterwards, so nothing in it can be mistaken
            // for part of another sentence.
            let mut msg = tf(
                "Backup complete. {} files checked ({}), {} of new data sent.",
                &[&r.destination.files.to_string(), &human::bytes(r.destination.bytes_processed), &human::bytes(r.destination.bytes_added)],
            );
            if r.destination.unreadable > 0 {
                msg.push(' ');
                msg.push_str(&tf("{} files or folders could not be read and are NOT in this backup. Open the log to see which.", &[&r.destination.unreadable.to_string()]));
            }
            if let Some(p) = r.fast_restore_problem {
                msg.push(' ');
                msg.push_str(&tf("The fast-restore copy was NOT updated: {}", &[&tr(&p)]));
            }
            if let Some(c) = r.cleanup.filter(|c| c.removed > 0) {
                msg.push(' ');
                msg.push_str(&tf("{} old points in time were thinned out; {} are kept.", &[&c.removed.to_string(), &c.kept.to_string()]));
            }
            Ok(msg)
        });
        if automatic {
            if let Ok(mut guard) = self.run.lock() {
                if let Some(run) = guard.as_mut() {
                    run.automatic = true;
                }
            }
        }
    }

    fn browse_load(&self, ctx: &egui::Context, path: Option<String>) {
        let Some(b) = &self.browser else { return };
        let (plan, snapshot, data, ctx) = (b.plan.clone(), b.snapshot.clone(), b.data.clone(), ctx.clone());
        if let Ok(mut d) = data.lock() {
            d.loading = true;
            d.found = None;
            d.versions = None;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::browse(&config, &plan, &snapshot, path.as_deref(), Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.listing = Some(result);
            }
            ctx.request_repaint();
        });
    }

    fn browse_find(&self, ctx: &egui::Context) {
        let Some(b) = &self.browser else { return };
        let (plan, snapshot, data, ctx, query) = (b.plan.clone(), b.snapshot.clone(), b.data.clone(), ctx.clone(), b.query.trim().to_string());
        if query.is_empty() {
            return;
        }
        if let Ok(mut d) = data.lock() {
            d.loading = true;
            d.versions = None;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::find(&config, &plan, &snapshot, &query, 300, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.found = Some(result);
            }
            ctx.request_repaint();
        });
    }

    fn browse_versions(&self, ctx: &egui::Context, path: String) {
        let Some(b) = &self.browser else { return };
        let (plan, data, ctx) = (b.plan.clone(), b.data.clone(), ctx.clone());
        if let Ok(mut d) = data.lock() {
            d.loading = true;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::file_versions(&config, &plan, &path, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            if let Ok(mut d) = data.lock() {
                d.loading = false;
                d.versions = Some((path, result));
            }
            ctx.request_repaint();
        });
    }

    /// Ask where to put it, then restore one file or folder from a point in time.
    fn restore_item(&mut self, ctx: &egui::Context, plan: Plan, snapshot: String, path: String) {
        let Some(target) = rfd::FileDialog::new().set_title(tr("Restore into this folder")).pick_folder().map(safe_restore_target) else { return };
        let name = plan.name.clone();
        self.browser = None;
        self.start(ctx, &name, "Restoring", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::restore(&config, &plan, &format!("{snapshot}:{path}"), &target, sink).map_err(|e| e.to_string())?;
            Ok(tf("Restored {} ({}) to {}.", &[path.rsplit('/').next().unwrap_or(&path), &human::bytes(r.bytes), &r.target.display().to_string()]))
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
            self.tray_open_id = Some(tray_icon::menu::MenuId::new(TRAY_OPEN));
            self.tray_quit_id = Some(tray_icon::menu::MenuId::new(TRAY_QUIT));
            match Tray::show(rgba, size, tr("Open GBackup"), tr("Quit GBackup")) {
                Ok(t) => self.tray = Some(t),
                Err(e) => {
                    if !self.tray_failed {
                        gbackup_core::logfile::write(&format!("tray: {e}"));
                    }
                    self.tray_failed = true;
                }
            }
        }
        if title != self.tray_title || (self.tray.is_some() && self.tray_title.is_empty() && !title.is_empty()) {
            if let Some(tray) = &self.tray {
                tray.set_title((!title.is_empty()).then_some(title.as_str()));
                tray.set_tooltip(if title.is_empty() { "GBackup".to_string() } else { tr(format!("GBackup: backing up, {title}")) });
            }
            self.tray_title = title;
        }
    }
}

/// Name of the heavier font family, used for headings.
const BOLD: &str = "bold";

/// (regular, bold) system interface font files; the first pair that can be
/// read wins. One variable font may serve both weights.
fn system_ui_font() -> Option<(Vec<u8>, Vec<u8>)> {
    let pairs: &[(&str, &str)] = &[
        ("/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNS.ttf"),
        ("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\seguisb.ttf"),
        ("C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\segoeuib.ttf"),
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/google-noto/NotoSans-Regular.ttf", "/usr/share/fonts/google-noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/cantarell/Cantarell-VF.otf", "/usr/share/fonts/cantarell/Cantarell-VF.otf"),
        ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        ("/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"),
    ];
    pairs.iter().find_map(|(r, b)| Some((std::fs::read(r).ok()?, std::fs::read(b).ok()?)))
}

/// A system font with Japanese, Chinese or Korean glyphs, for those languages.
fn system_cjk_font(lang: &str) -> Option<Vec<u8>> {
    let ja: &[&str] = &[
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "C:\\Windows\\Fonts\\meiryo.ttc",
        "C:\\Windows\\Fonts\\YuGothM.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    let zh: &[&str] = &[
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ];
    let ko: &[&str] = &[
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        "C:\\Windows\\Fonts\\malgun.ttf",
        "C:\\Windows\\Fonts\\gulim.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
    ];
    let list = match lang {
        "ja" => ja,
        "zh" => zh,
        "ko" => ko,
        _ => return None,
    };
    list.iter().chain(if lang == "ja" { zh } else { ja }).find_map(|p| std::fs::read(p).ok())
}

/// A font at a given weight. Fonts without a weight axis ignore it. Optical
/// size 17 is what the system itself uses for SF Pro at interface sizes.
fn weighted(bytes: Vec<u8>, weight: f32) -> egui::FontData {
    let mut data = egui::FontData::from_owned(bytes);
    data.tweak = egui::epaint::text::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([(b"wght", weight), (b"opsz", 17.0)]),
        ..Default::default()
    };
    data
}

fn style(ctx: &egui::Context) {
    // Text is set in the system's own interface font, as the other GWorkshop
    // apps do (SF Pro on macOS, Segoe UI on Windows, the desktop font on
    // Linux). If none can be read, the built-in font is used.
    let mut fonts = egui::FontDefinitions::default();
    if let Some((regular, bold)) = system_ui_font() {
        fonts.font_data.insert("ui".into(), std::sync::Arc::new(weighted(regular, 400.0)));
        fonts.font_data.insert("ui-bold".into(), std::sync::Arc::new(weighted(bold, 600.0)));
        if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            family.insert(0, "ui".into());
        }
        let mut bold_family = vec!["ui-bold".to_string()];
        bold_family.extend(fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
        fonts.families.insert(egui::FontFamily::Name(BOLD.into()), bold_family);
    } else {
        let fallback = fonts.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
        fonts.families.insert(egui::FontFamily::Name(BOLD.into()), fallback);
    }
    // Japanese, Chinese and Korean need a font of their own; the system has one.
    if let Some(cjk) = system_cjk_font(i18n::current()) {
        fonts.font_data.insert("cjk".into(), std::sync::Arc::new(egui::FontData::from_owned(cjk)));
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Name(BOLD.into())] {
            if let Some(list) = fonts.families.get_mut(&family) {
                list.push("cjk".into());
            }
        }
    }
    // Icons come from the Phosphor icon font, after the text fonts.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // The bold family needs the icons as well, straight after its text font
    // (never before it: the icon font also answers for ordinary letters).
    if fonts.font_data.contains_key("phosphor") {
        if let Some(bold_family) = fonts.families.get_mut(&egui::FontFamily::Name(BOLD.into())) {
            bold_family.retain(|f| f != "phosphor");
            let at = bold_family.len().min(1);
            bold_family.insert(at, "phosphor".into());
        }
    }
    ctx.set_fonts(fonts);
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
        // A scroll bar that has its own lane beside the content, so it never
        // lies on top of the cards or the buttons at the right edge.
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.bar_inner_margin = 10.0;
        s.spacing.scroll.bar_outer_margin = 0.0;
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        for (style, size) in [
            (egui::TextStyle::Body, 13.5),
            (egui::TextStyle::Button, 13.5),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Monospace, 13.0),
        ] {
            s.text_styles.insert(style, egui::FontId::proportional(size));
        }
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(22.0, egui::FontFamily::Name(BOLD.into())));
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

/// A time of day that can be typed ("1:30 PM", "13:30", "9") or picked from
/// the list beside it. Returns the new time once it is a real one: on Enter,
/// on leaving the field, or on a pick.
fn time_field(ui: &mut egui::Ui, id: egui::Id, hour: u8, minute: u8) -> Option<(u8, u8)> {
    let shown = schedule::clock(hour, minute);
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
                ui.selectable_value(&mut picked, (h, m), tr(schedule::clock(h, m)));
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
fn side_button(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let fill = if selected { Color32::from_rgb(52, 60, 74) } else { Color32::from_rgb(38, 43, 54) };
    ui.add(egui::Button::new(ic(icon, label)).fill(fill).corner_radius(8).min_size(egui::vec2(ui.available_width(), 34.0)))
}

fn primary(ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(tr(text)).color(Color32::from_rgb(8, 28, 20)).strong())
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
    ui.label(RichText::new(tr(label)).color(DIM));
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
        // Started at login but there is no tray icon to live in: show the window after all.
        if self.started_hidden && self.tray.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            self.started_hidden = false;
        } else if self.started_hidden && self.hide_frames > 0 {
            // The window library shows every window once it has drawn its first
            // frame, so the quiet start hides it again straight away.
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hide_frames -= 1;
            ctx.request_repaint();
        }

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
            let has_tray = self.config.settings.menu_bar_icon && self.tray.is_some();
            if has_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else if self.busy() {
                // No tray icon to come back through: keep the window, out of the
                // way, so the running job is neither cut off nor out of reach.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        // Scheduler: look every 20 seconds.
        let tick_due = self.last_tick.is_none_or(|t| t.elapsed().as_secs() >= 20);
        if tick_due {
            self.last_tick = Some(Instant::now());
            if !self.busy() {
                if let Ok(mut fresh) = Config::load() {
                    let _ = engine::note_shares(&mut fresh);
                    self.config = fresh;
                }
            }
            let now = chrono::Utc::now().timestamp();
            let mut start = None;
            self.auto.clear();
            for plan in &self.config.plans {
                let status = schedule::auto_status(&self.config, plan, now);
                // Due, and nobody else (another window, the command line) is on it
                // already: in that case it is simply being done, so wait quietly.
                if status == Auto::Due && start.is_none() && engine::plan_lock(&self.config, &plan.name).is_ok() {
                    start = Some(plan.clone());
                }
                self.auto.insert(plan.name.clone(), status);
            }
            if let (Some(plan), false) = (start, self.busy()) {
                self.start_backup(ctx, plan, true);
            }
            // Say so, once a day at most, when a scheduled backup has not succeeded for days.
            let overdue: Vec<String> = self
                .config
                .plans
                .iter()
                .filter(|p| p.schedule != Schedule::Off)
                .filter(|p| self.config.state(&p.name).last_success_unix.is_some_and(|t| now - t > 3 * 86_400))
                .map(|p| p.name.clone())
                .collect();
            for name in overdue {
                if self.overdue_notified.get(&name).is_none_or(|t| t.elapsed().as_secs() > 86_400) {
                    self.overdue_notified.insert(name.clone(), Instant::now());
                    self.notify(&tr("Backup is overdue"), &tf("\"{}\" has not been backed up for more than 3 days.", &[&name]));
                }
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(if self.busy() { 1 } else { 5 }));
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Once, when the app opens: is there a newer version?
        if !self.update_asked {
            self.update_asked = true;
            if self.config.settings.check_updates {
                self.check_for_update(ctx);
            }
        }
        self.background(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(name) = self.autobrowse.take() {
            if let Ok(plan) = self.config.plan(&name).cloned() {
                self.selected = Some(name);
                self.browser = Some(Browser {
                    plan,
                    snapshot: "latest".into(),
                    time_unix: 0,
                    query: String::new(),
                    data: Arc::new(Mutex::new(BrowseData::default())),
                });
                self.browse_load(&ctx, None);
            }
        }
        if let Some(name) = self.autostart.take() {
            if let Ok(plan) = self.config.plan(&name).cloned() {
                self.selected = Some(name);
                self.start_backup(&ctx, plan, false);
            }
        }

        // A run just finished: refresh what is on screen.
        let finished = self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.outcome.is_some())).unwrap_or(false);
        if finished && !self.handled_finish {
            self.handled_finish = true;
            let failed = self.run.lock().ok().and_then(|r| {
                r.as_ref().filter(|r| r.automatic).and_then(|r| match &r.outcome {
                    Some(Err(e)) => Some((r.plan.clone(), e.clone())),
                    _ => None,
                })
            });
            if let Some((plan, error)) = failed {
                // Said once per failure, not every time the same thing fails again.
                if self.told.get(&plan) != Some(&error) && !error.contains("already being worked on") {
                    self.notify(&tr("Backup did not finish"), &format!("\"{plan}\": {}", tr(&error)));
                    self.told.insert(plan, error);
                }
            }
            self.config = Config::load().unwrap_or_default();
            let ended = self.run.lock().ok().and_then(|r| r.as_ref().map(|r| (r.plan.clone(), r.automatic, r.kind, r.outcome.clone())));
            if let Some((name, automatic, kind, outcome)) = ended {
                if matches!(outcome, Some(Ok(_))) {
                    self.told.remove(&name);
                }
                if self.config.plan(&name).is_ok() {
                    self.setting_up = None;
                    // A job the person started shows its result; one that ran by
                    // itself does not pull them away from what they are reading.
                    if !automatic || self.selected.is_none() {
                        self.selected = Some(name.clone());
                    }
                    self.load_info(&name, &ctx);
                } else if kind == "Setting up" && matches!(outcome, Some(Ok(_))) {
                    // Connected to an existing backup, which keeps its own name.
                    self.setting_up = None;
                    if let Some(newest) = self.config.plans.last().map(|p| p.name.clone()) {
                        self.selected = Some(newest.clone());
                        self.load_info(&newest, &ctx);
                    }
                } else if kind == "Setting up" {
                    // Setting up failed: back to the walkthrough with every answer
                    // still there and the reason on show.
                    if let (Some(mut form), Some(Err(e))) = (self.setting_up.take(), outcome) {
                        form.error = Some(e);
                        self.form = Some(form);
                        if let Ok(mut run) = self.run.lock() {
                            *run = None;
                        }
                    }
                }
            }
        }
        if self.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }

        // Shown once, before any report can be sent: what is sent, and the switch.
        if !self.config.settings.reports_notice_seen {
            // Some(true) = send, Some(false) = opted out. Both are plain buttons of the same weight.
            let mut answer: Option<bool> = None;
            egui::Window::new(RichText::new(tr("Problem reports")).strong())
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.set_width(520.0);
                    ui.add_space(4.0);
                    ui.label(tr("To make GBackup better, it sends a short report to the GBackup team when something goes wrong: the error's wording, the app's version and your system."));
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("Never your files, file names, folder names, paths or passwords. Reports are kept for 30 days.")).color(DIM));
                    ui.label(RichText::new(tr("Reports go only to the GBackup team. We share them with no one and never sell data.")).color(DIM));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if primary(ui, "Yes, send problem reports", true).clicked() {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(ic(icon::PROHIBIT, "No, don't send")).min_size(egui::vec2(140.0, 36.0))).clicked() {
                            answer = Some(false);
                        }
                        if ui.add(egui::Button::new(ic(icon::SHIELD_CHECK, "Privacy policy")).min_size(egui::vec2(0.0, 36.0))).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::report::PRIVACY_URL));
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("You can change this at any time in Settings.")).color(DIM).small());
                });
            if let Some(send) = answer {
                self.config.settings.problem_reports = send;
                self.config.settings.reports_notice_seen = true;
                self.save_settings();
            }
        }

        // Rename a backup.
        if let Some((old, mut text, mut problem)) = self.renaming.clone() {
            let mut answer: Option<bool> = None;
            // A modal: nothing behind it can be pressed until it is answered.
            egui::Modal::new(egui::Id::new("rename-backup")).show(&ctx, |ui| {
                    ui.set_width(420.0);
                    ui.label(RichText::new(tr("Rename this backup")).size(18.0).strong());
                    ui.add_space(4.0);
                    let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY));
                    if field.changed() {
                        // Names are letters, numbers, dashes and underscores: a space becomes a dash.
                        text = text.chars().map(|c| if c == ' ' { '-' } else { c }).filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
                        problem = None;
                    }
                    field.request_focus();
                    ui.label(RichText::new(tr("Letters, numbers and dashes. Everything already backed up stays with it.")).color(DIM).small());
                    if let Some(p) = &problem {
                        ui.label(RichText::new(tr(p)).color(BAD));
                    }
                    ui.add_space(10.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.horizontal(|ui| {
                        if primary(ui, "Rename", !text.is_empty() && text != old).clicked() || (enter && !text.is_empty() && text != old) {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(tr("Cancel")).min_size(egui::vec2(100.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            answer = Some(false);
                        }
                    });
                });
            self.renaming = Some((old.clone(), text.clone(), problem));
            match answer {
                Some(false) => self.renaming = None,
                Some(true) => match Config::load().map_err(|e| e.to_string()).and_then(|mut fresh| engine::rename_plan(&mut fresh, &old, &text).map(|()| fresh).map_err(|e| e.to_string())) {
                    Ok(fresh) => {
                        self.config = fresh;
                        if self.selected.as_deref() == Some(old.as_str()) {
                            self.selected = Some(text.clone());
                        }
                        if let Ok(mut info) = self.info.lock() {
                            if let Some(i) = info.remove(&old) {
                                info.insert(text.clone(), i);
                            }
                        }
                        self.renaming = None;
                    }
                    Err(e) => self.renaming = Some((old, text, Some(e))),
                },
                None => {}
            }
        }

        // Another address for a backup's network share.
        if let Some((name, mut text, mut problem)) = self.adding_share.clone() {
            let mut answer: Option<bool> = None;
            egui::Modal::new(egui::Id::new("add-share-address")).show(&ctx, |ui| {
                ui.set_width(460.0);
                ui.label(RichText::new(tr("Add a network address")).size(18.0).strong());
                ui.add_space(4.0);
                let field = ui.add(egui::TextEdit::singleline(&mut text).hint_text("smb://192.168.0.2/Backups").desired_width(f32::INFINITY));
                if field.changed() {
                    problem = None;
                }
                field.request_focus();
                ui.label(RichText::new(tr("Another address for the same shared folder, such as the one it has at home and the one it has over a VPN. Connect to it once in Finder and save the password, so GBackup can reconnect without asking.")).color(DIM).small());
                if let Some(p) = &problem {
                    ui.label(RichText::new(tr(p)).color(BAD));
                }
                ui.add_space(10.0);
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if primary(ui, "Add", !text.trim().is_empty()).clicked() || (enter && !text.trim().is_empty()) {
                        answer = Some(true);
                    }
                    if ui.add(egui::Button::new(tr("Cancel")).min_size(egui::vec2(100.0, 36.0))).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        answer = Some(false);
                    }
                });
            });
            self.adding_share = Some((name.clone(), text.clone(), problem));
            match answer {
                Some(false) => self.adding_share = None,
                Some(true) => {
                    // "192.168.0.2/Backups" is taken as an smb address.
                    let typed = text.trim();
                    let address = if typed.contains("://") { typed.to_string() } else { format!("smb://{}", typed.trim_start_matches('/')) };
                    if !gbackup_core::share::valid(&address) {
                        self.adding_share = Some((name, text, Some("That is not a share address. It looks like smb://192.168.0.2/Backups".into())));
                    } else {
                        self.change_share(&name, |plan| plan.add_share_address(&address));
                        self.adding_share = None;
                    }
                }
                None => {}
            }
        }

        // "Are you sure?" before a backup is taken off the list.
        if let Some(name) = self.pending_remove.clone() {
            let mut answer: Option<bool> = None;
            let working = self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.plan == name && r.outcome.is_none())).unwrap_or(false);
            let plan = self.config.plans.iter().find(|p| p.name == name).cloned();
            // Only a folder on a drive or share can be deleted from here, and only
            // when it holds a backup and nothing else.
            let folder = plan.as_ref().map(|p| PathBuf::from(&p.destination)).filter(|p| p.is_absolute());
            if self.remove_probe.as_ref().is_none_or(|(n, _, _)| n != &name) {
                self.remove_probe = Some((
                    name.clone(),
                    folder.as_ref().is_some_and(|f| engine::holds_only_a_backup(f)),
                    plan.as_ref().and_then(|p| p.fast_restore.clone()).filter(|f| engine::holds_only_a_backup(f)),
                ));
            }
            let (deletable, fast) = self.remove_probe.as_ref().map(|(_, d, f)| (*d, f.clone())).unwrap_or((false, None));
            let points = self.info.lock().ok().and_then(|m| m.get(&name).and_then(|i| i.snapshots.as_ref().ok().map(|s| s.len())));
            let mut delete = self.remove_files && deletable;
            egui::Modal::new(egui::Id::new("remove-backup")).show(&ctx, |ui| {
                    ui.set_width(520.0);
                    ui.label(RichText::new(tr("Are you sure?")).size(18.0).strong());
                    // An empty tick box must still be seen against the dark panel.
                    ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, DIM);
                    ui.visuals_mut().widgets.inactive.bg_fill = Color32::from_rgb(38, 43, 54);
                    ui.add_space(4.0);
                    ui.label(tf("Remove \"{}\" from GBackup?", &[&name]));
                    ui.add_space(4.0);
                    ui.label(RichText::new(tr("It will no longer run. Your own files on this computer are never touched.")).color(DIM));
                    ui.add_space(8.0);
                    match (&folder, deletable) {
                        (Some(f), true) => {
                            ui.checkbox(&mut delete, tr("Also delete the backed-up files"));
                            if delete {
                                ui.add_space(4.0);
                                ui.label(RichText::new(tr("This will be deleted for good:")).color(BAD).strong());
                                ui.label(RichText::new(f.display().to_string()).monospace());
                                if let Some(n) = points {
                                    ui.label(RichText::new(tf("{} points in time, every version of every file in this backup.", &[&n.to_string()])).color(BAD));
                                }
                                if let Some(fr) = &fast {
                                    ui.label(RichText::new(tr("And its fast-restore copy:")).color(BAD));
                                    ui.label(RichText::new(fr.display().to_string()).monospace());
                                }
                                ui.label(RichText::new(tr("This cannot be undone. Nothing can be restored from this backup afterwards.")).color(BAD));
                            } else {
                                ui.label(RichText::new(tr("Left unticked, the backed-up files stay where they are and you can bring the backup back later with \"I already have a backup\".")).color(DIM).small());
                            }
                        }
                        (Some(f), false) => {
                            ui.label(RichText::new(tr("The backed-up files stay where they are:")).color(DIM));
                            ui.label(RichText::new(f.display().to_string()).monospace());
                            ui.label(RichText::new(tr("That folder cannot be reached right now or holds other files too, so GBackup will not delete it.")).color(DIM).small());
                        }
                        (None, _) => {
                            ui.label(RichText::new(tr("The backed-up files stay at the destination. Delete them there if you no longer want them.")).color(DIM));
                        }
                    }
                    if working {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr("This backup is working right now. Wait for it to finish first.")).color(WARN));
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let yes = if delete {
                            egui::Button::new(RichText::new(ic(icon::TRASH, "Remove it and delete the backed-up files")).color(Color32::WHITE)).fill(Color32::from_rgb(170, 44, 44))
                        } else {
                            egui::Button::new(ic(icon::TRASH, "Yes, remove it"))
                        };
                        if ui.add_enabled(!working, yes.min_size(egui::vec2(140.0, 36.0))).clicked() {
                            answer = Some(true);
                        }
                        if ui.add(egui::Button::new(tr("No, keep it")).min_size(egui::vec2(140.0, 36.0))).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            self.remove_files = delete;
            if let Some(yes) = answer {
                self.pending_remove = None;
                self.remove_files = false;
                self.remove_probe = None;
                if yes {
                    // Nothing else may be working on it while it goes.
                    let lock = engine::plan_lock(&self.config, &name);
                    if let (Ok(_lock), Ok(mut fresh)) = (&lock, Config::load()) {
                        if fresh.remove_plan(&name).is_ok() && fresh.save().is_ok() {
                            if self.selected.as_deref() == Some(name.as_str()) {
                                self.selected = fresh.plans.first().map(|p| p.name.clone());
                                self.browser = None;
                                self.filter_edit = None;
                                self.revealed = None;
                            }
                            self.config = fresh;
                            if delete {
                                let _ = secrets::delete_password(&name);
                                let targets: Vec<PathBuf> = folder.iter().chain(fast.iter()).cloned().collect();
                                std::thread::spawn(move || {
                                    for t in targets {
                                        // Checked again at the moment of deleting.
                                        if engine::holds_only_a_backup(&t) {
                                            if let Err(e) = std::fs::remove_dir_all(&t) {
                                                gbackup_core::logfile::write(&format!("could not delete {}: {e}", t.display()));
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    } else {
                        self.notify(&tr("GBackup"), &tr("This backup is working right now. Wait for it to finish first."));
                    }
                }
            }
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
                    if self.settings_open {
                        self.settings_ui(ui, &ctx);
                    } else if self.connect.is_some() {
                        self.connect_ui(ui, &ctx);
                    } else if self.form.is_some() {
                        self.form_ui(ui, &ctx);
                    } else if self.browser.is_some() {
                        self.browser_ui(ui, &ctx);
                    } else if self.filter_edit.is_some() {
                        self.filter_edit_ui(ui);
                    } else if let Some(plan) = self.selected.clone().and_then(|n| self.config.plan(&n).ok().cloned()) {
                        self.plan_ui(ui, &ctx, plan);
                    } else {
                        ui.add_space(120.0);
                        ui.vertical_centered(|ui| {
                            ui.heading(tr("Nothing is being backed up yet"));
                            ui.label(RichText::new(tr("Pick the folders you care about and where to keep the copy.")).color(DIM));
                            ui.add_space(12.0);
                            if primary(ui, "Set up a backup", true).clicked() {
                                self.settings_open = false;
                self.form = Some(new_plan_form(self.config.plans.is_empty()));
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
            ui.label(RichText::new(tr("GBackup")).size(20.0).strong());
        });
        ui.add_space(6.0);
        ui.label(RichText::new(tr("BACKUPS")).size(11.0).color(DIM));
        ui.add_space(4.0);
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan.clone(), r.fraction())));
        let mut pick = None;
        let mut ask_remove = None;
        let mut ask_rename: Option<String> = None;
        for plan in &self.config.plans {
            let (_, color) = health(&self.config, plan);
            let selected = self.form.is_none() && self.selected.as_deref() == Some(plan.name.as_str());
            let fill = if selected { Color32::from_rgb(38, 43, 54) } else { Color32::TRANSPARENT };
            let (mut trash_at, mut pencil_at): (Option<egui::Rect>, Option<egui::Rect>) = (None, None);
            let resp = egui::Frame::new().fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.5, color);
                    let working = running.as_ref().filter(|(name, _)| name == &plan.name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if let Some((_, frac)) = working {
                            let t = frac.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_else(|| "…".into());
                            ui.label(RichText::new(tr(t)).color(ACCENT).small());
                        } else {
                            // Rename and remove, on every backup in the list.
                            // Drawn here; the click is read from the row below, which
                            // covers them, by where the pointer was.
                            let pointer = ui.ctx().pointer_hover_pos();
                            let over = |r: egui::Rect| pointer.is_some_and(|p| r.expand(3.0).contains(p));
                            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon::TRASH, egui::FontId::proportional(15.0), if over(r) { BAD } else { DIM });
                            trash_at = Some(r.expand(3.0));
                            let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon::PENCIL_SIMPLE, egui::FontId::proportional(15.0), if over(r) { Color32::WHITE } else { DIM });
                            pencil_at = Some(r.expand(3.0));
                        }
                        // The name takes what is left and is cut short rather than pushed off the edge.
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&plan.name).truncate());
                        });
                    });
                });
            });
            let mut hit = resp.response.interact(egui::Sense::click());
            let at = hit.hover_pos();
            let on = |r: Option<egui::Rect>| r.zip(at).is_some_and(|(r, p)| r.contains(p));
            if on(trash_at) {
                hit = hit.on_hover_text(tr("Remove this backup…"));
            } else if on(pencil_at) {
                hit = hit.on_hover_text(tr("Rename this backup…"));
            }
            if hit.clicked() {
                if on(trash_at) {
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
        if let Some(name) = ask_rename {
            self.renaming = Some((name.clone(), name, None));
        }
        if ask_remove.is_some() {
            self.pending_remove = ask_remove;
            self.remove_files = false;
        }
        if let Some(name) = pick {
            self.form = None;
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
            self.settings_open = false;
                self.form = Some(new_plan_form(self.config.plans.is_empty()));
        }

        // Footer: three buttons of the same kind as the rest of the column.
        // (Laid out bottom-up, so the last one added sits highest.)
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(6.0);
            if self.config.settings.show_donate {
                let heart = side_button(ui, icon::HEART, "Donate", false).on_hover_text(tr("GBackup is free. A donation helps keep it that way. Right-click to hide this."));
                if heart.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(DONATE_URL));
                }
                let mut hide = false;
                heart.context_menu(|ui| {
                    if ui.button(tr("Hide the Donate button")).clicked() {
                        hide = true;
                        ui.close();
                    }
                });
                if hide {
                    self.config.settings.show_donate = false;
                    self.save_settings();
                }
            }
            if side_button(ui, icon::BUG, "Report a bug", false)
                .on_hover_text(tr("Copies the version, your system and the recent log, then opens the support page so you can paste them in."))
                .clicked()
            {
                self.report_bug(ctx);
            }
            let selected = self.settings_open;
            if let Some(v) = self.update.lock().ok().and_then(|u| u.clone()) {
                let label = ic(icon::ARROW_CIRCLE_UP, &tf("Update to version {}", &[&v]));
                if ui.add(egui::Button::new(RichText::new(label).color(Color32::BLACK)).fill(ACCENT).corner_radius(8).min_size(egui::vec2(ui.available_width(), 34.0))).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::update::DOWNLOAD_URL));
                }
            }
            if side_button(ui, icon::GEAR, "Settings", selected).clicked() {
                self.settings_open = !selected;
                self.at_login = gbackup_core::autostart::enabled();
                if self.settings_open {
                    self.form = None;
                    self.browser = None;
                    self.filter_edit = None;
                }
            }
            if let Some((text, at)) = &self.toast {
                if at.elapsed().as_secs() < 8 {
                    ui.label(RichText::new(tr(text)).size(12.0).color(GOOD));
                }
            }
        });
    }

    fn save_settings(&mut self) {
        // Re-read from disk first so plans changed by a running job are not overwritten.
        if let Ok(mut fresh) = Config::load() {
            fresh.settings = self.config.settings.clone();
            let _ = fresh.save();
            self.tray_failed = false;
        }
    }

    fn report_bug(&mut self, ctx: &egui::Context) {
        ctx.copy_text(diagnostics());
        ctx.open_url(egui::OpenUrl::new_tab(SUPPORT_URL));
        self.toast = Some(("Details copied. Paste them into the report.".into(), Instant::now()));
    }

    /// Everything adjustable about the app itself, on its own page.
    fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let before = format!("{:?}", self.config.settings);
        let mac = cfg!(target_os = "macos");
        let mut close = false;
        ui.horizontal(|ui| {
            ui.heading(ic(icon::GEAR, "Settings"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("Done")).clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(8.0);

        let section = |ui: &mut egui::Ui, title: &str| {
            ui.label(RichText::new(tr(title)).size(16.0).strong());
            ui.add_space(2.0);
        };
        let option = |ui: &mut egui::Ui, value: &mut bool, label: &str, help: &str| {
            ui.checkbox(value, tr(label));
            ui.indent(label, |ui| ui.label(RichText::new(tr(help)).color(DIM).small()));
            ui.add_space(4.0);
        };

        let mut new_language: Option<String> = None;
        card(ui, |ui| {
            section(ui, &ic(icon::GLOBE, "Language"));
            let chosen = self.config.settings.language.clone();
            let shown = if chosen.is_empty() {
                tr("Same as this computer")
            } else {
                i18n::LANGS.iter().find(|(c, _, _)| *c == chosen).map(|(_, n, _)| n.to_string()).unwrap_or(chosen.clone())
            };
            egui::ComboBox::from_id_salt("language").width(220.0).selected_text(shown).show_ui(ui, |ui| {
                if ui.selectable_label(chosen.is_empty(), tr("Same as this computer")).clicked() {
                    new_language = Some(String::new());
                }
                for (code, name, _) in i18n::LANGS {
                    if ui.selectable_label(chosen == code, name).clicked() {
                        new_language = Some(code.to_string());
                    }
                }
            });
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::PAPER_PLANE_TILT, "Problem reports"));
            option(
                ui,
                &mut self.config.settings.problem_reports,
                "Send problem reports to the GBackup team",
                "When something goes wrong, GBackup sends the error's wording, its version and your system, so we can fix it. Never your files, file names, folder names, paths or passwords. Each report is also written to the log.",
            );
            ui.label(RichText::new(tr("Reports go only to the GBackup team. We share them with no one and never sell data.")).color(DIM).small());
            ui.add_space(4.0);
            if ui.button(ic(icon::SHIELD_CHECK, "Privacy policy")).clicked() {
                ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::report::PRIVACY_URL));
            }
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::ARROW_CIRCLE_UP, "Updates"));
            option(
                ui,
                &mut self.config.settings.check_updates,
                "Look for a new version when GBackup opens",
                "GBackup asks GitHub for the number of the latest version. Nothing about you, this computer or your backups is sent. You choose when to install.",
            );
            ui.add_space(4.0);
            let found = self.update.lock().ok().and_then(|u| u.clone());
            ui.horizontal(|ui| {
                let checking = self.update_checking.load(std::sync::atomic::Ordering::Relaxed);
                if ui.add_enabled(!checking, egui::Button::new(ic(icon::ARROWS_CLOCKWISE, "Check now"))).clicked() {
                    self.check_for_update(ctx);
                }
                match &found {
                    Some(v) => {
                        if ui.button(ic(icon::ARROW_CIRCLE_UP, &tf("Get version {}", &[v]))).clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(gbackup_core::update::DOWNLOAD_URL));
                        }
                    }
                    None if checking => {
                        ui.label(RichText::new(tr("Checking…")).color(DIM));
                    }
                    None => {
                        ui.label(RichText::new(tf("This is version {}.", &[env!("CARGO_PKG_VERSION")])).color(DIM));
                    }
                }
            });
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::ARROWS_CLOCKWISE, "Automatic backups"));
            option(
                ui,
                &mut self.config.settings.wait_on_low_battery,
                "Wait for power when the battery is low",
                "Scheduled backups hold off below 30% on battery and start when you plug in. Backups you start yourself always run.",
            );
            option(
                ui,
                &mut self.config.settings.notify_on_problems,
                "Tell me when a backup fails",
                "A notification when an automatic backup fails, and once a day at most when one is more than three days overdue. Nothing for things that fix themselves, such as an unplugged drive.",
            );
            ui.label(RichText::new(tr("How often each backup runs, and how much history it keeps, are set on the backup itself.")).color(DIM).small());
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::STACK, "Where GBackup shows up"));
            let mut at_login = self.at_login;
            let was = at_login;
            option(
                ui,
                &mut at_login,
                "Start GBackup when I log in",
                "So scheduled backups run without you opening the app. It starts quietly, with only its icon in the menu bar or system tray.",
            );
            if at_login != was {
                let result = gbackup_core::autostart::app_binary().ok_or_else(|| "The GBackup app could not be found.".to_string()).and_then(|app| gbackup_core::autostart::set(at_login, &app).map_err(|e| e.to_string()));
                if let Err(e) = result {
                    self.toast = Some((e, Instant::now()));
                }
                self.at_login = gbackup_core::autostart::enabled();
            }
            option(
                ui,
                &mut self.config.settings.menu_bar_icon,
                if mac { "Show in the menu bar" } else { "Show in the system tray" },
                "With this on, closing the window keeps GBackup running so scheduled backups still happen. The percentage shows there while a backup runs.",
            );
            option(
                ui,
                &mut self.config.settings.dock_progress,
                if mac { "Show the percentage on the Dock icon" } else { "Show progress on the taskbar icon" },
                "A small number on the app's icon while a backup is running.",
            );
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::LIFEBUOY, "Help and support"));
            ui.horizontal(|ui| {
                if ui.button(ic(icon::NOTEPAD, "Open the log")).on_hover_text(tr("A plain-text record of what GBackup did and what went wrong.")).clicked() {
                    if let Some(path) = gbackup_core::logfile::path() {
                        if !path.exists() {
                            gbackup_core::logfile::write("log opened");
                        }
                        open_in_system(&path);
                    }
                }
                if ui.button(ic(icon::BUG, "Report a bug")).clicked() {
                    self.report_bug(ctx);
                }
                if ui.button(ic(icon::BOOK_OPEN, "Guides")).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab("https://gbackupapp.com/docs/"));
                }
            });
            ui.add_space(4.0);
            option(
                ui,
                &mut self.config.settings.show_donate,
                "Show the Donate link",
                "GBackup is free. The link sits at the bottom left; untick this to hide it.",
            );
        });
        ui.add_space(6.0);
        card(ui, |ui| {
            section(ui, &ic(icon::INFO, "About"));
            ui.label(format!("GBackup {}", env!("CARGO_PKG_VERSION")));
            ui.label(RichText::new(tr("Backups are stored in the open restic format. Part of GWorkshop.")).color(DIM).small());
            if let Some(path) = gbackup_core::config::home_dir().ok() {
                ui.label(RichText::new(tf("Settings and logs are kept in {}", &[&path.display().to_string()])).color(DIM).small());
            }
        });

        if let Some(code) = new_language {
            self.config.settings.language = code.clone();
            i18n::set(if code.is_empty() { i18n::system_language() } else { &code });
            // Fonts depend on the language, and the menu bar menu is rebuilt in it.
            style(ctx);
            self.tray = None;
            self.tray_title.clear();
        }
        if format!("{:?}", self.config.settings) != before {
            self.save_settings();
        }
        if close {
            self.settings_open = false;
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
                    ui.label(RichText::new(tr(label)).color(color).strong());
                    ui.label(RichText::new(tr(format!("·  last backup {}", human::ago(state.last_success_unix)))).color(DIM));
                });
                if state.last_unreadable > 0 {
                    ui.label(RichText::new(tf("{} files or folders could not be read and are NOT in this backup. Open the log to see which.", &[&state.last_unreadable.to_string()])).color(WARN));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, &ic(icon::CLOUD_ARROW_UP, "Back Up Now"), !busy).clicked() {
                    self.start_backup(ctx, plan.clone(), false);
                }
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::SHIELD_CHECK, "Verify")).min_size(egui::vec2(0.0, 36.0)))
                    .on_hover_text(tr("Read the backup back and confirm every stored byte is intact"))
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
                ui.label(RichText::new(tr(hold.describe())).color(WARN));
            }
            Some(Auto::Waiting { next_unix }) => {
                ui.label(RichText::new(tr(format!("Next automatic backup: {}", date_text(*next_unix)))).color(DIM));
            }
            Some(Auto::Due) => {
                ui.label(RichText::new(tr("Automatic backup is starting.")).color(DIM));
            }
            _ => {}
        }
        ui.add_space(10.0);

        let mut start_first = false;
        // Recovery password, shown once after setup.
        let recovery = self.recovery.lock().ok().and_then(|r| r.clone()).filter(|(p, _)| p == &plan.name);
        if let Some((_, password)) = recovery {
            card(ui, |ui| {
                ui.label(RichText::new(tr("Write down your recovery password")).strong().color(WARN));
                ui.label(RichText::new(tr("It is saved in this computer's keychain, but if this computer is lost it is the only way to open the backup.")).color(DIM));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&password).monospace().size(16.0));
                    if ui.button(tr("Copy")).clicked() {
                        ctx.copy_text(password.clone());
                    }
                    let first = state.last_success_unix.is_none();
                    if ui.button(tr(if first { "I saved it. Start the first backup" } else { "I saved it" })).clicked() {
                        if let Ok(mut r) = self.recovery.lock() {
                            *r = None;
                        }
                        start_first = first;
                    }
                });
            });
            ui.add_space(6.0);
        }
        if start_first && !self.busy() {
            if let Ok(mut guard) = self.run.lock() {
                *guard = None;
            }
            self.start_backup(ctx, plan.clone(), false);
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
                            // Already in the person's language (built with `tf` where it was made).
                            ui.label(msg.as_str());
                        });
                        dismiss = ui.small_button(tr("Dismiss")).clicked();
                    }
                    Some(Err(msg)) => {
                        ui.label(RichText::new(tr(format!("{} did not finish", run.kind))).color(BAD).strong());
                        ui.label(tr(msg));
                        ui.label(RichText::new(tr("Nothing already uploaded is lost. The next backup picks up where this one stopped.")).color(DIM));
                        dismiss = ui.small_button(tr("Dismiss")).clicked();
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
                        &state.last_success_unix.map(date_text).unwrap_or_else(|| "Run the first backup".into()),
                        // Colour only when it means something.
                        (color != GOOD).then_some(color),
                    );
                    cell(
                        &mut cols[1],
                        "Protected",
                        &state.last_bytes_processed.map(human::bytes).unwrap_or_else(|| "Nothing yet".into()),
                        &state.last_files.map(|f| if f == 1 { "1 file".to_string() } else { format!("{f} files") }).unwrap_or_default(),
                        None,
                    );
                    cell(
                        &mut cols[2],
                        "Restore points",
                        &snaps.len().to_string(),
                        &if fast > 0 { format!("{fast} with fast restore") } else { "moments to go back to".into() },
                        None,
                    );
                    cell(
                        &mut cols[3],
                        "Last verified",
                        &human::ago(state.last_verified_unix),
                        &state.last_verified_unix.map(date_text).unwrap_or_else(|| "Press Verify to prove it".into()),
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
            // Long values wrap inside the card instead of running off its edge.
            let value_width = (ui.available_width() - 250.0).max(280.0);
            egui::Grid::new("details").num_columns(2).spacing([24.0, 9.0]).max_col_width(value_width).show(ui, |ui| {
                let folders = plan.sources.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
                row(ui, if plan.sources.len() == 1 { "Folder" } else { "Folders" }, folders);
                row(ui, "Goes to", plan.destination.clone());
                if let Some(t) = state.last_success_unix {
                    let mut s = date_text(t);
                    if let (Some(b), Some(a)) = (state.last_bytes_processed, state.last_bytes_added) {
                        s.push_str(&tr(format!("   ({} checked, {} new)", human::bytes(b), human::bytes(a))));
                    }
                    row(ui, "Last backup", s);
                }
                row(ui, "Last verified", match state.last_verified_unix {
                    Some(t) => RichText::new(format!("{}  ({})", date_text(t), tr(human::ago(Some(t))))),
                    None => RichText::new(tr("never: press Verify to prove a restore would work")).color(WARN),
                });
                ui.label(RichText::new(tr("Automatic")).color(DIM));
                ui.horizontal(|ui| {
                    let mut chosen = plan.schedule;
                    egui::ComboBox::from_id_salt("schedule").selected_text(tr(chosen.describe())).show_ui(ui, |ui| {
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
                            ui.selectable_value(&mut chosen, option, tr(option.describe()));
                        }
                    });
                    if let Schedule::Daily { hour, minute } = chosen {
                        if let Some((h, m)) = time_field(ui, egui::Id::new(("schedule-time", &plan.name)), hour, minute) {
                            chosen = Schedule::Daily { hour: h, minute: m };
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
                ui.label(RichText::new(tr("History kept")).color(DIM));
                ui.vertical(|ui| {
                    let mut chosen = plan.retention;
                    egui::ComboBox::from_id_salt("retention").selected_text(tr(chosen.short())).show_ui(ui, |ui| {
                        let recent = match plan.retention {
                            Retention::Recent { days, weeks } => Retention::Recent { days, weeks },
                            _ => Retention::Recent { days: 30, weeks: 12 },
                        };
                        for option in [Retention::Smart, recent, Retention::KeepAll] {
                            ui.selectable_value(&mut chosen, option, tr(option.short()));
                        }
                    });
                    ui.label(RichText::new(tr(match chosen {
                        Retention::KeepAll => "Nothing is ever removed. The backup keeps growing.".to_string(),
                        Retention::Smart => "Everything from the last 2 days, then daily for a month, weekly for a year, monthly for ever.".to_string(),
                        Retention::Recent { days, weeks } => format!("Daily for {days} days, then weekly for {weeks} weeks. Older versions are removed."),
                    })).color(DIM).small());
                    let pending = self.pending_keep.as_ref().filter(|(name, _)| name == &plan.name).map(|(_, rule)| *rule);
                    let mut apply = None;
                    if chosen != plan.retention {
                        if chosen == Retention::KeepAll {
                            apply = Some(chosen); // keeps more, removes nothing
                        } else {
                            self.pending_keep = Some((plan.name.clone(), chosen));
                        }
                    }
                    if let Some(rule) = pending {
                        // A shorter history deletes old points in time for good at the
                        // next backup: that takes a deliberate second press.
                        ui.add_space(4.0);
                        ui.label(RichText::new(tf("Change to \"{}\"? At the next backup, points in time older than this rule keeps are removed for good.", &[&tr(rule.short())])).color(WARN));
                        ui.horizontal(|ui| {
                            if ui.button(ic(icon::CHECK, "Yes, change it")).clicked() {
                                apply = Some(rule);
                            }
                            if ui.button(tr("Keep it as it was")).clicked() {
                                self.pending_keep = None;
                            }
                        });
                    }
                    if let Some(rule) = apply {
                        self.pending_keep = None;
                        if let Ok(mut fresh) = Config::load() {
                            if let Ok(p) = fresh.plan_mut(&plan.name) {
                                p.retention = rule;
                            }
                            if fresh.save().is_ok() {
                                self.config = fresh;
                            }
                        }
                    }
                });
                ui.end_row();
                ui.label(RichText::new(tr("Left out")).color(DIM));
                ui.vertical(|ui| {
                    let mut names: Vec<String> = gbackup_core::filters::LIBRARY
                        .iter()
                        .filter(|f| plan.filters.iter().any(|x| x == f.id))
                        .map(|f| tr(f.name))
                        .collect();
                    if plan.skip_build_files {
                        names.push(tr("Developer build files"));
                    }
                    if !plan.excludes.is_empty() {
                        names.push(tr(format!("{} of your own", plan.excludes.len())));
                    }
                    ui.label(if names.is_empty() { tr("Nothing: everything in the folder is backed up") } else { names.join(", ") });
                    if ui.small_button(ic(icon::FUNNEL, "Change…")).clicked() {
                        self.filter_edit = Some((plan.name.clone(), plan.skip_build_files, plan.filters.clone(), plan.excludes.clone(), String::new()));
                    }
                });
                ui.end_row();
                match &plan.fast_restore {
                    Some(path) => {
                        let mut s = tf("On, at {}", &[&path.display().to_string()]);
                        if let Some(b) = info.fast_bytes {
                            s.push('\n');
                            s.push_str(&tr(format!("Using {} on this computer", human::bytes(b))));
                        }
                        if let Some(f) = info.fast_free {
                            s.push_str(&tr(format!(", {} still free", human::bytes(f))));
                        }
                        if state.fast_restore_behind {
                            s.push('\n');
                            s.push_str(&tr("Behind: missing the newest backup"));
                        }
                        row(ui, "Fast restore", s);
                    }
                    None => row(ui, "Fast restore", RichText::new(tr("Off. Restores download from the destination.")).color(DIM)),
                }
                ui.label(RichText::new(tr("Recovery password")).color(DIM));
                ui.vertical(|ui| {
                    let shown = self.revealed.as_ref().filter(|(p, _)| p == &plan.name).map(|(_, r)| r.clone());
                    match shown {
                        Some(Ok(password)) => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&password).monospace().size(15.0));
                                if ui.small_button(tr("Copy")).clicked() {
                                    ctx.copy_text(password.clone());
                                }
                                if ui.small_button(tr("Hide")).clicked() {
                                    self.revealed = None;
                                }
                            });
                            ui.label(RichText::new(tr("Write it down or save it in a password manager. It is the only way to open this backup if this computer is lost.")).color(DIM).small());
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(tr(e)).color(BAD));
                        }
                        None => {
                            if ui.small_button(ic(icon::SHIELD_CHECK, "Show recovery password")).clicked() {
                                self.revealed = Some((plan.name.clone(), secrets::get_password(&plan.name).map_err(|e| e.to_string())));
                            }
                        }
                    }
                });
                ui.end_row();
                ui.label(RichText::new(tr("Recovery drive")).color(DIM));
                ui.vertical(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new(ic(icon::USB, "Make a recovery drive…")).small()).clicked() {
                        if let Some(drive) = rfd::FileDialog::new().set_title(tr("Choose the drive for the recovery copy")).pick_folder() {
                            let plan = plan.clone();
                            let name = plan.name.clone();
                            self.start(ctx, &name, "Making a recovery drive", move |sink| {
                                let config = Config::load().map_err(|e| e.to_string())?;
                                let r = engine::make_recovery_drive(&config, &plan, &drive, sink).map_err(|e| e.to_string())?;
                                Ok(tf(
                                    "Recovery drive ready at {}. It holds {} points in time ({}). Keep the recovery password somewhere else: it is not on the drive.",
                                    &[&r.folder.display().to_string(), &r.points_in_time.to_string(), &human::bytes(r.bytes)],
                                ))
                            });
                        }
                    }
                    ui.label(RichText::new(tr("A full copy of this backup, GBackup itself and the steps to follow, on a USB drive. It restores on any computer with no network.")).color(DIM).small());
                });
                ui.end_row();
                let addresses = plan.share_addresses();
                if !addresses.is_empty() || (cfg!(target_os = "macos") && plan.destination.starts_with("/Volumes/")) {
                    ui.label(RichText::new(tr("Network addresses")).color(DIM));
                    ui.vertical(|ui| {
                        for address in &addresses {
                            ui.horizontal(|ui| {
                                // Shown without the user name.
                                let shown = address.split_once("://").map(|(s, r)| format!("{s}://{}", r.rsplit('@').next().unwrap_or(r))).unwrap_or_else(|| address.clone());
                                ui.label(RichText::new(shown).monospace());
                                if ui.small_button(ic(icon::X, "Forget")).clicked() {
                                    let address = address.clone();
                                    self.change_share(&plan.name, |plan| plan.remove_share_address(&address));
                                }
                            });
                        }
                        if ui.small_button(ic(icon::PLUS, "Add address…")).clicked() {
                            self.adding_share = Some((plan.name.clone(), String::new(), None));
                        }
                        ui.label(RichText::new(tr("When the share drops, GBackup reconnects it by itself and the backup carries on. Each address that answers is tried, the home network first.")).color(DIM).small());
                    });
                    ui.end_row();
                }
                ui.label(RichText::new(tr("Remove")).color(DIM));
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::TRASH, "Remove this backup…")).small()).clicked() {
                    self.pending_remove = Some(plan.name.clone());
                    self.remove_files = false;
                }
                ui.end_row();
                if let Some(e) = &state.last_error {
                    row(ui, "Last error", RichText::new(tr(e)).color(BAD));
                }
            });
        });
        ui.add_space(6.0);

        card(ui, |ui| {
            ui.label(RichText::new(tr("Points in time you can restore")).strong());
            match &info.snapshots {
                _ if info.loading => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr("Reading the backup…")).color(DIM));
                    });
                }
                Err(e) if !e.is_empty() => {
                    ui.label(RichText::new(tr(e)).color(BAD));
                }
                Ok(snaps) if snaps.is_empty() => {
                    ui.label(RichText::new(tr("None yet. Run the first backup.")).color(DIM));
                }
                Ok(snaps) => {
                    // One row per point in time: details on the left, the two buttons
                    // against the right edge, so a row never runs past the card.
                    {
                        for s in snaps.iter().rev().take(50) {
                            ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 18.0;
                            ui.label(date_text(s.time_unix));
                            ui.label(RichText::new(tr(s.files.map(|f| if f == 1 { "1 file".to_string() } else { format!("{f} files") }).unwrap_or_default())).color(DIM));
                            ui.label(RichText::new(s.bytes.map(human::bytes).unwrap_or_default()).color(DIM));
                            if s.fast_restore {
                                ui.label(RichText::new(ic(icon::LIGHTNING, "fast restore")).color(GOOD).small());
                            } else {
                                ui.label(RichText::new(tr("download")).color(DIM).small());
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore all…"))).clicked() {
                                if let Some(target) = rfd::FileDialog::new().set_title(tr("Restore into this folder")).pick_folder().map(safe_restore_target) {
                                    let (p, id) = (plan.clone(), s.id.clone());
                                    self.start(ctx, &plan.name, "Restoring", move |sink| {
                                        let config = Config::load().map_err(|e| e.to_string())?;
                                        let r = engine::restore(&config, &p, &id, &target, sink).map_err(|e| e.to_string())?;
                                        Ok(tf(
                                            "Restored {} files ({}) to {} {}.",
                                            &[
                                                &r.files.to_string(),
                                                &human::bytes(r.bytes),
                                                &r.target.display().to_string(),
                                                &tr(match r.source {
                                                    engine::RestoreSource::FastRestore => "from the fast-restore copy, no download",
                                                    engine::RestoreSource::Destination => "by downloading from the destination",
                                                }),
                                            ],
                                        ))
                                    });
                                }
                            }
                            if ui.button(ic(icon::FOLDER_OPEN, "Browse files")).clicked() {
                                self.browser = Some(Browser {
                                    plan: plan.clone(),
                                    snapshot: s.id.clone(),
                                    time_unix: s.time_unix,
                                    query: String::new(),
                                    data: Arc::new(Mutex::new(BrowseData::default())),
                                });
                                self.browse_load(ctx, None);
                            }
                            });
                            });
                        }
                    }
                }
                Err(_) => {}
            }
        });

        // Activity log for the current run.
        if let Ok(guard) = self.run.lock() {
            if let Some(run) = guard.as_ref().filter(|r| r.plan == plan.name && !r.log.is_empty()) {
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new(tr("Activity")).color(DIM)).show(ui, |ui| {
                    for line in run.log.iter().rev().take(30).rev() {
                        ui.label(RichText::new(line).color(DIM).small());
                    }
                });
            }
        }
    }

    /// The walkthrough for setting up a backup: one decision per page.
    /// Ask where the existing backup is.
    fn pick_existing(&mut self) {
        let Some(folder) = rfd::FileDialog::new().set_title(tr("Choose the drive or folder that holds the backup")).pick_folder() else { return };
        let error = engine::find_backup_in(&folder).is_none().then(|| "No backup was found there. Choose the drive itself, or the folder the backup was kept in.".to_string());
        self.connect = Some(Connect { found: error.is_none(), folder, password: String::new(), error });
    }

    // "And the LORD shall guide thee continually" Isaiah 58:11 (KJV)
    /// Connect to a backup that already exists, to take files back from it.
    fn connect_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(c) = self.connect.as_mut() else { return };
        let found = c.found;
        let (mut go, mut cancel, mut again) = (false, false, false);
        ui.heading(ic(icon::PLUGS_CONNECTED, "I already have a backup"));
        ui.label(RichText::new(tr("Connect this computer to a recovery drive, or to the drive an older computer backed up to, and take your files back. Nothing in the backup is changed.")).color(DIM));
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new(tr("The backup is in")).strong());
            ui.horizontal(|ui| {
                ui.label(c.folder.display().to_string());
                again = ui.small_button(tr("Choose another folder…")).clicked();
            });
            if found {
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Recovery password")).strong());
                let field = ui.add(egui::TextEdit::singleline(&mut c.password).password(true).desired_width(360.0).hint_text(tr("Recovery password")));
                go = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !c.password.is_empty();
                ui.label(RichText::new(tr("The one you wrote down when the backup was made. It is not stored on a recovery drive.")).color(DIM).small());
            }
        });
        ui.add_space(8.0);
        if let Some(e) = &c.error {
            ui.label(RichText::new(tr(e)).color(BAD));
        }
        ui.horizontal(|ui| {
            go |= primary(ui, "Connect", found && !c.password.is_empty()).clicked();
            cancel = ui.button(tr("Cancel")).clicked();
        });
        if again {
            self.pick_existing();
        } else if cancel {
            self.connect = None;
        } else if go {
            let mut config = Config::load().unwrap_or_default();
            match engine::connect_existing(&mut config, &c.folder, &c.password) {
                Ok(plans) => {
                    self.config = config;
                    self.connect = None;
                    self.form = None;
                    if let Some(plan) = plans.first() {
                        self.selected = Some(plan.name.clone());
                        self.load_info(&plan.name, ctx);
                    }
                    self.toast = Some(("Connected. Choose a point in time to take files back.".into(), Instant::now()));
                }
                Err(e) => c.error = Some(e.to_string()),
            }
        }
    }

    fn form_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let existing_names: Vec<String> = self.config.plans.iter().map(|p| p.name.clone()).collect();
        let mut want_connect = false;
        let Some(form) = self.form.as_mut() else { return };
        let mut cancel = false;
        let mut create = false;
        const PAGES: [&str; 5] = ["What to protect", "What to leave out", "Where to keep it", "How often", "Check and create"];

        if form.step == 0 {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(96.0, 96.0)));
                ui.add_space(10.0);
                ui.heading(tr("Welcome to GBackup"));
                ui.label(RichText::new(tr("Let's set up your first backup. It takes about two minutes.")).color(DIM));
                ui.add_space(18.0);
            });
            card(ui, |ui| {
                for (title, body) in [
                    ("You choose the folders", "Documents, photos, projects: whatever you could not replace."),
                    ("You choose where the copy lives", "An external drive or a network storage box. Anything connected now is listed for you."),
                    ("GBackup does the rest", "It encrypts the copy, keeps a history you can go back to, and carries on by itself each day. If the connection drops it picks up where it stopped."),
                ] {
                    ui.label(RichText::new(tr(title)).strong());
                    ui.label(RichText::new(tr(body)).color(DIM));
                    ui.add_space(6.0);
                }
                ui.label(RichText::new(tr("Your files are only ever read, never changed.")).color(DIM).small());
            });
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                if primary(ui, "Set up my first backup", true).clicked() {
                    form.step = 1;
                }
                ui.add_space(6.0);
                // For a new or repaired computer: take files back first.
                if ui.add(egui::Button::new(ic(icon::PLUGS_CONNECTED, "I already have a backup")).min_size(egui::vec2(140.0, 34.0))).clicked() {
                    want_connect = true;
                }
            });
            if want_connect {
                self.pick_existing();
            }
            return;
        }

        // Where we are.
        ui.heading(tr(if form.first_run { "Your first backup" } else { "New backup" }));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, name) in PAGES.iter().enumerate() {
                let n = i + 1;
                let (fill, text) = if n == form.step {
                    (ACCENT, Color32::from_rgb(8, 22, 34))
                } else if n < form.step {
                    (Color32::from_rgb(52, 60, 74), TEXT)
                } else {
                    (Color32::from_rgb(32, 36, 45), DIM)
                };
                let label = egui::Button::new(RichText::new(format!("{n}  {}", tr(name))).size(12.5).color(text)).fill(fill).corner_radius(14);
                // Earlier pages can be revisited with a click.
                if ui.add_enabled(n <= form.step, label).clicked() {
                    form.step = n;
                }
            }
        });
        ui.add_space(10.0);

        let name_taken = existing_names.iter().any(|n| n == &form.name);
        let mut can_go_on = true;
        let mut why_not = String::new();

        match form.step {
            1 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Which folders should be protected?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Pick the ones you could not re-create. You can add more later.")).color(DIM));
                    ui.add_space(6.0);
                    for (label, path) in form.suggested.clone() {
                        let mut on = form.sources.contains(&path);
                        if ui.checkbox(&mut on, format!("{}   {}", tr(&label), path.display())).changed() {
                            if on {
                                form.sources.push(path);
                            } else {
                                form.sources.retain(|p| p != &path);
                            }
                        }
                    }
                    let suggested: Vec<PathBuf> = form.suggested.iter().map(|(_, p)| p.clone()).collect();
                    let mut drop = None;
                    for (i, p) in form.sources.iter().enumerate().filter(|(_, p)| !suggested.contains(p)) {
                        ui.horizontal(|ui| {
                            ui.label(p.display().to_string());
                            if ui.small_button(tr("Remove")).clicked() {
                                drop = Some(i);
                            }
                        });
                    }
                    if let Some(i) = drop {
                        form.sources.remove(i);
                    }
                    ui.add_space(4.0);
                    if ui.button(ic(icon::FOLDER, "Add another folder…")).clicked() {
                        if let Some(dirs) = rfd::FileDialog::new().pick_folders() {
                            for d in dirs {
                                if !form.sources.contains(&d) {
                                    form.sources.push(d);
                                }
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Give this backup a name")).strong());
                    if form.name.is_empty() && !form.name_touched {
                        if let Some(n) = form.sources.first().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                            form.name = n.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                        }
                    }
                    if ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(260.0).hint_text(tr("documents"))).changed() {
                        form.name_touched = true;
                    }
                    ui.label(RichText::new(tr("Letters, numbers and dashes. It is just a label for you.")).color(DIM).small());
                });
                let valid_name = !form.name.is_empty() && form.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
                if form.sources.is_empty() {
                    (can_go_on, why_not) = (false, "Choose at least one folder.".into());
                } else if !valid_name {
                    (can_go_on, why_not) = (false, "Give it a name using letters, numbers and dashes.".into());
                } else if name_taken {
                    (can_go_on, why_not) = (false, format!("There is already a backup called \"{}\".", form.name));
                }
            }
            2 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("What should be left out?")).size(16.0).strong());
                    ui.label(RichText::new(tr("These are things most people do not need in a backup. The ticked ones are our suggestion; change anything you like. Your documents, photos and other work are never left out by these.")).color(DIM));
                    ui.add_space(8.0);
                    filter_picker(ui, &mut form.skip_build_files, &mut form.filters, &mut form.excludes, &mut form.new_exclude);
                });
            }
            3 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Where should the backup be kept?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Somewhere that is not this computer's own disk. GBackup makes its own folder there and touches nothing else.")).color(DIM));
                    ui.add_space(8.0);
                    if form.places.is_empty() {
                        ui.label(RichText::new(tr("No drive or network share is connected right now. Plug one in or connect to your storage box, then press Look again.")).color(WARN));
                    } else {
                        ui.label(RichText::new(tr("Connected now")).strong());
                    }
                    for place in form.places.clone() {
                        let target = place.path.join("GBackup").join(&form.name).display().to_string();
                        let chosen = form.destination == target;
                        ui.horizontal(|ui| {
                            if ui.radio(chosen, RichText::new(ic_raw(icon::HARD_DRIVES, &place.name)).strong()).clicked() {
                                form.destination = target.clone();
                            }
                            ui.label(RichText::new(tr(format!("{} free", human::bytes(place.free_bytes)))).color(DIM));
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button(ic(icon::ARROWS_CLOCKWISE, "Look again")).clicked() {
                            form.places = space::connected_places();
                        }
                        if ui.button(ic(icon::FOLDER_OPEN, "Choose another folder…")).clicked() {
                            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                // A folder that already is a backup is used as it is.
                                form.destination = if d.join("config").is_file() {
                                    d.display().to_string()
                                } else {
                                    d.join("GBackup").join(&form.name).display().to_string()
                                };
                            }
                        }
                    });
                    if !form.destination.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(tr("The backup will go to")).color(DIM).small());
                        ui.add(egui::TextEdit::singleline(&mut form.destination).desired_width(520.0));
                    }
                    // Looked up when the folder changes, not on every frame: a
                    // network folder can be slow to answer.
                    if form.checked_destination.0 != form.destination {
                        let holds = !form.destination.is_empty() && std::path::Path::new(&form.destination).join("config").is_file();
                        form.checked_destination = (form.destination.clone(), holds);
                    }
                    let holds_backup = form.checked_destination.1;
                    if holds_backup {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr("This folder already holds a backup. Enter its recovery password to connect to it. Nothing in it will be erased.")).color(WARN));
                        ui.add(egui::TextEdit::singleline(&mut form.existing_password).password(true).desired_width(360.0).hint_text(tr("Recovery password")));
                        if form.existing_password.is_empty() {
                            (can_go_on, why_not) = (false, "Enter the recovery password for that backup.".into());
                        }
                    } else {
                        form.existing_password.clear();
                    }
                });
                ui.add_space(6.0);
                egui::CollapsingHeader::new(RichText::new(tr("Not sure which to use? A short guide")).color(ACCENT)).show(ui, |ui| {
                    for (title, body) in [
                        ("An external drive", "The simplest choice. Plug in a USB drive with more free space than your folders use. Leave it plugged in, or plug it in now and then: GBackup starts by itself when it sees the drive."),
                        ("A network storage box (Synology, QNAP…)", "Connect to its shared folder first so it shows up as a drive (Finder: Go, Connect to Server. Windows: Map network drive). Good for laptops: backups wait while you are away and start when you are back."),
                        ("Somewhere outside your home", "A drive at home is lost with the computer in a fire or theft. For what you could never replace, add a second backup that lives elsewhere."),
                    ] {
                        ui.label(RichText::new(tr(title)).strong());
                        ui.label(RichText::new(tr(body)).color(DIM));
                        ui.add_space(4.0);
                    }
                });
                if form.destination.is_empty() {
                    (can_go_on, why_not) = (false, "Choose where the backup should be kept.".into());
                }
            }
            4 => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("How often should it back up?")).size(16.0).strong());
                    ui.label(RichText::new(tr("It runs by itself. If the drive is not connected at that time, it waits and starts when it is.")).color(DIM));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let daily = match form.schedule {
                            Schedule::Daily { hour, minute } => Schedule::Daily { hour, minute },
                            _ => Schedule::Daily { hour: 12, minute: 0 },
                        };
                        egui::ComboBox::from_id_salt("wiz-schedule").selected_text(tr(form.schedule.describe())).show_ui(ui, |ui| {
                            for option in [daily, Schedule::Every { hours: 1 }, Schedule::Every { hours: 6 }, Schedule::Every { hours: 12 }, Schedule::Off] {
                                ui.selectable_value(&mut form.schedule, option, tr(if option == Schedule::Off { "Only when I press the button".to_string() } else { option.describe() }));
                            }
                        });
                        if let Schedule::Daily { hour, minute } = form.schedule {
                            if let Some((h, m)) = time_field(ui, egui::Id::new("wiz-time"), hour, minute) {
                                form.schedule = Schedule::Daily { hour: h, minute: m };
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("How much history should it keep?")).size(16.0).strong());
                    ui.label(RichText::new(tr("Each backup is a moment you can go back to. Old ones are thinned out so the backup does not grow for ever.")).color(DIM));
                    ui.add_space(4.0);
                    for (option, text) in [
                        (Retention::Smart, "Smart (recommended): everything from the last 2 days, then daily for a month, weekly for a year, monthly for ever"),
                        (Retention::Recent { days: 30, weeks: 12 }, "Recent only: daily for 30 days, then weekly for 12 weeks"),
                        (Retention::KeepAll, "Keep everything: nothing is ever removed"),
                    ] {
                        ui.radio_value(&mut form.retention, option, tr(text));
                    }
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Fast restore (optional)")).size(16.0).strong());
                    ui.checkbox(&mut form.fast, tr("Also keep a copy on this computer, so restores are instant and work offline"));
                    if form.fast {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut form.fast_path).desired_width(400.0).hint_text(tr("Folder for the local copy")));
                            if ui.button(tr("Choose…")).clicked() {
                                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                                    form.fast_path = d.join("GBackup-fast-restore").display().to_string();
                                }
                            }
                            if ui.add_enabled(!form.fast_path.is_empty(), egui::Button::new(tr("Check space"))).clicked() {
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
                                ui.label(RichText::new(tr(format!(
                                    "This will use up to {} on this computer. {} is free now{}.",
                                    human::bytes(p.estimated_bytes),
                                    human::bytes(p.free_bytes),
                                    match p.free_after_bytes {
                                        Some(a) => format!(", about {} afterwards", human::bytes(a)),
                                        None => ", which is not enough".into(),
                                    }
                                ))).color(if p.fits { GOOD } else { BAD }));
                            }
                            Some(Err(e)) => {
                                ui.label(RichText::new(tr(e)).color(BAD));
                            }
                            None => {
                                ui.label(RichText::new(tr("Press Check space to see how much room it needs before you turn it on.")).color(DIM).small());
                            }
                        }
                        if form.fast_path.is_empty() {
                            (can_go_on, why_not) = (false, "Choose a folder for the local copy, or untick fast restore.".into());
                        }
                    } else {
                        ui.label(RichText::new(tr("You can turn this on later. It uses disk space on this computer.")).color(DIM).small());
                    }
                });
            }
            _ => {
                card(ui, |ui| {
                    ui.label(RichText::new(tr("Ready to create")).size(16.0).strong());
                    let value_width = (ui.available_width() - 220.0).max(280.0);
                    egui::Grid::new("review").num_columns(2).spacing([24.0, 8.0]).max_col_width(value_width).show(ui, |ui| {
                        row(ui, "Name", form.name.clone());
                        row(ui, "Protects", form.sources.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n"));
                        let mut left_out: Vec<String> = gbackup_core::filters::LIBRARY.iter().filter(|f| form.filters.iter().any(|x| x == f.id)).map(|f| tr(f.name)).collect();
                        if form.skip_build_files {
                            left_out.push(tr("Developer build files"));
                        }
                        left_out.extend(form.excludes.iter().map(|e| e.trim_start_matches("**/").to_string()));
                        row(ui, "Leaves out", if left_out.is_empty() { tr("Nothing") } else { left_out.join(", ") });
                        row(ui, "Kept at", form.destination.clone());
                        row(ui, "Runs", if form.schedule == Schedule::Off { tr("Only when you press the button") } else { tr(form.schedule.describe()) });
                        row(ui, "History", tr(form.retention.short()));
                        row(ui, "Fast restore", if form.fast { tf("On, at {}", &[&form.fast_path]) } else { tr("Off") });
                    });
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(tr("One thing to do after you press Create")).strong().color(WARN));
                    ui.label(RichText::new(tr("GBackup will show you a recovery password. Write it down or save it in a password manager. It is the only way to open the backup if this computer is lost, and nobody can recover it for you.")).color(DIM));
                });
            }
        }

        ui.add_space(10.0);
        if let Some(e) = &form.error {
            ui.label(RichText::new(tr(e)).color(BAD));
        }
        if !can_go_on && !why_not.is_empty() {
            ui.label(RichText::new(tr(&why_not)).color(DIM));
        }
        ui.horizontal(|ui| {
            if form.step > 1 && ui.button(tr("Back")).clicked() {
                form.step -= 1;
            }
            if form.step < PAGES.len() {
                if primary(ui, "Next", can_go_on).clicked() {
                    form.step += 1;
                    form.error = None;
                }
            } else {
                create = primary(ui, "Create backup", can_go_on && !busy).clicked();
            }
            cancel = ui.button(tr("Cancel")).clicked();
            if form.step == 1 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    want_connect = ui.button(ic(icon::PLUGS_CONNECTED, "I already have a backup")).clicked();
                });
            }
        });

        if want_connect {
            self.pick_existing();
            return;
        }
        if cancel {
            self.form = None;
            return;
        }
        if create {
            let plan = Plan {
                snapshot_tag: None,
                name: form.name.clone(),
                sources: form.sources.clone(),
                excludes: form.excludes.clone(),
                filters: form.filters.clone(),
                share: None,
                share_also: Vec::new(),
                destination: form.destination.clone(),
                destination_options: BTreeMap::new(),
                fast_restore: form.fast.then(|| PathBuf::from(&form.fast_path)),
                skip_build_files: form.skip_build_files,
                schedule: form.schedule,
                retention: form.retention,
                retries: 8,
            };
            let existing = engine::destination_holds_backup(&plan);
            let given = form.existing_password.clone();
            self.setting_up = self.form.take();
            let recovery = self.recovery.clone();
            let name = plan.name.clone();
            self.start(ctx, &name, "Setting up", move |_sink| {
                let mut config = Config::load().map_err(|e| e.to_string())?;
                if existing {
                    // An existing backup is connected to under its own name, so
                    // its points in time are found. It gets no schedule: this
                    // computer's folders may not be the ones it was made from.
                    engine::connect_existing(&mut config, std::path::Path::new(&plan.destination), &given).map_err(|e| e.to_string())?;
                    return Ok(tr("Connected to the existing backup. Its points in time are listed below."));
                }
                let password = if existing { given } else { secrets::generate_password() };
                let mut plan = plan;
                plan.share = engine::share_of(&plan);
                config.add_plan(plan.clone()).map_err(|e| e.to_string())?;
                // Store the password before anything is made at the destination,
                // so a failure can never leave a backup nobody can open.
                secrets::set_password(&plan.name, &password)
                    .map_err(|e| format!("The backup was not created because its password could not be saved to the keychain ({e})."))?;
                if let Err(e) = engine::init_plan(&config, &plan, &password) {
                    let _ = secrets::delete_password(&plan.name);
                    return Err(e.to_string());
                }
                config.save().map_err(|e| e.to_string())?;
                gbackup_core::logfile::write(&format!("[{}] backup created, kept at {}", plan.name, plan.destination));
                if existing {
                    return Ok("Connected to the existing backup. Its points in time are listed below.".into());
                }
                if let Ok(mut r) = recovery.lock() {
                    *r = Some((plan.name.clone(), password));
                }
                Ok("Ready. Save the recovery password above, then make the first backup.".into())
            });
        }
    }

    /// Change what an existing backup leaves out.
    fn filter_edit_ui(&mut self, ui: &mut egui::Ui) {
        let Some((plan, skip_build, filters, excludes, new_exclude)) = self.filter_edit.as_mut() else { return };
        let mut done = None;
        ui.heading(tf("What \"{}\" leaves out", &[&plan]));
        ui.label(RichText::new(tr("Changes apply from the next backup. Files already backed up stay in the older points in time.")).color(DIM));
        ui.add_space(8.0);
        card(ui, |ui| filter_picker(ui, skip_build, filters, excludes, new_exclude));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary(ui, "Save", true).clicked() {
                done = Some(true);
            }
            if ui.button(tr("Cancel")).clicked() {
                done = Some(false);
            }
        });
        if let Some(save) = done {
            if save {
                if let Ok(mut fresh) = Config::load() {
                    if let Ok(p) = fresh.plan_mut(plan) {
                        p.skip_build_files = *skip_build;
                        p.filters = filters.clone();
                        p.excludes = excludes.clone();
                    }
                    if fresh.save().is_ok() {
                        self.config = fresh;
                    }
                }
            }
            self.filter_edit = None;
        }
    }
}

/// One headline figure. Plain by default; coloured only when it needs attention.
fn cell(ui: &mut egui::Ui, label: &str, big: &str, small: &str, attention: Option<Color32>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(tr(label)).size(12.0).color(DIM));
        ui.label(RichText::new(tr(big)).size(21.0).strong().color(attention.unwrap_or(TEXT)));
        ui.label(RichText::new(tr(small)).size(12.0).color(DIM));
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
fn sparkline(ui: &mut egui::Ui, values: &[f32], height: f32) {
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

fn stat(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(tr(label)).size(10.5).color(DIM));
        ui.label(RichText::new(tr(value)).size(15.0).strong());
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
                ui.label(RichText::new(tr(&run.phase)).size(16.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr(&run.step)).color(DIM).small());
                });
            });
            ui.horizontal(|ui| {
                if run.bytes {
                    ui.label(RichText::new(tr(format!("{}/s", human::bytes(run.speed as u64)))).size(30.0).strong().color(ACCENT));
                    ui.label(RichText::new(tr("current speed")).color(DIM));
                } else {
                    ui.label(RichText::new(tr(&run.step)).size(22.0).strong());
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
        ui.label(RichText::new(tr(retry)).color(WARN));
    }
    files_now(ui, run);
}

// "Gather up the fragments that remain, that nothing be lost." John 6:12 (KJV)
/// The file being handled right now, and the last few that had data to send.
fn files_now(ui: &mut egui::Ui, run: &Run) {
    let Some((path, state)) = &run.current else { return };
    ui.add_space(6.0);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        let (verb, colour, mark) = match state {
            FileState::Unchanged => ("Checked", DIM, icon::MAGNIFYING_GLASS),
            _ => ("Sent", ACCENT, icon::ARROW_UP),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(ic(mark, verb)).color(colour).strong());
            ui.add(egui::Label::new(RichText::new(tail_of(path, 78)).monospace().size(12.5)).truncate());
        });
        if !run.recent.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Before that")).color(DIM).small());
            for (path, state) in &run.recent {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(if *state == FileState::New { "new" } else { "changed" })).color(DIM).small());
                    ui.add(egui::Label::new(RichText::new(tail_of(path, 86)).monospace().size(11.5).color(DIM)).truncate());
                });
            }
        }
        ui.add_space(2.0);
        ui.label(RichText::new(tr(format!("{} files with new data so far, {} unchanged", run.sent_files, run.same_files))).color(DIM).small());
    });
}

/// The end of a long path, which is the part that tells files apart.
fn tail_of(path: &str, width: usize) -> String {
    let count = path.chars().count();
    if count <= width {
        return path.to_string();
    }
    let tail: String = path.chars().skip(count - (width - 1)).collect();
    format!("…{tail}")
}

/// Bars of new data added by each recent backup.
fn history_chart(ui: &mut egui::Ui, snaps: &[SnapshotInfo]) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Backup history")).strong());
        ui.label(RichText::new(tr("new data sent each time")).color(DIM).small());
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
                ui.label(date_text(s.time_unix));
                ui.label(tf("{} new data", &[&human::bytes(s.bytes_added.unwrap_or(0))]));
            });
        }
    }
}

impl App {
    /// The file browser: look inside one point in time, search it, restore one item.
    fn browser_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let busy = self.busy();
        let Some(b) = self.browser.as_mut() else { return };
        // Once the first folder has loaded, pin the view to that exact point in
        // time (so "latest" cannot shift under the user) and take its date.
        if let Ok(d) = b.data.lock() {
            if let Some(Ok(l)) = &d.listing {
                b.snapshot = l.snapshot.clone();
                b.time_unix = l.time_unix;
            }
        }
        let (plan, snapshot, time_unix) = (b.plan.clone(), b.snapshot.clone(), b.time_unix);
        let mut go: Option<Option<String>> = None; // Some(None) = top folder
        let mut search = false;
        let mut close = false;
        let mut restore: Option<(String, String)> = None; // (snapshot, path)
        let mut versions_of: Option<String> = None;
        let mut clear_versions = false;

        ui.horizontal(|ui| {
            if ui.button(ic(icon::ARROW_LEFT, "Back")).clicked() {
                close = true;
            }
            ui.vertical(|ui| {
                ui.heading(tf("Files in {}", &[&plan.name]));
                if time_unix > 0 {
                    ui.label(RichText::new(tf("As they were on {}", &[&date_text(time_unix)])).color(DIM));
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut b.query).desired_width(320.0).hint_text(tr("Find a file or folder by name")));
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(ic(icon::MAGNIFYING_GLASS, "Find")).clicked() || enter {
                search = true;
            }
        });
        ui.add_space(6.0);

        let (loading, listing, found, versions) = match b.data.lock() {
            Ok(d) => (d.loading, d.listing.clone(), d.found.clone(), d.versions.clone()),
            Err(_) => (false, None, None, None),
        };

        // Versions of one file take over the view until dismissed.
        if let Some((path, result)) = versions {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Saved versions")).strong());
                    if ui.small_button(tr("Close")).clicked() {
                        clear_versions = true;
                    }
                });
                ui.label(RichText::new(&path).color(DIM).small());
                match result {
                    Err(e) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                    Ok(list) if list.is_empty() => {
                        ui.label(RichText::new(tr("No saved versions found.")).color(DIM));
                    }
                    Ok(list) => {
                        egui::Grid::new("versions").num_columns(3).spacing([22.0, 8.0]).striped(true).show(ui, |ui| {
                            for v in &list {
                                ui.label(date_text(v.time_unix));
                                ui.label(RichText::new(human::bytes(v.size)).color(DIM));
                                if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore this version…"))).clicked() {
                                    restore = Some((v.snapshot.clone(), path.clone()));
                                }
                                ui.end_row();
                            }
                        });
                        ui.label(RichText::new(tr("Each row is a different version. Backups where the file did not change are folded together.")).color(DIM).small());
                    }
                }
            });
            ui.add_space(6.0);
        }

        let mut acts: Vec<RowAct> = Vec::new();

        card(ui, |ui| {
            if loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(tr("Reading the backup…")).color(DIM));
                });
            } else if let Some(found) = found {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Search results")).strong());
                    if ui.small_button(tr("Back to folders")).clicked() {
                        go = Some(listing.as_ref().and_then(|l| l.as_ref().ok()).map(|l| l.path.clone()));
                    }
                });
                match found {
                    Ok(list) => {
                        if list.len() >= 300 {
                            ui.label(RichText::new(tr("Showing the first 300 matches. Type more of the name to narrow it.")).color(WARN).small());
                        }
                        acts.extend(file_rows(ui, &list, true, busy));
                    }
                    Err(e) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                }
            } else {
                match listing {
                    Some(Ok(l)) => {
                        // Breadcrumb from the top of the backup down to here.
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let top = l.root.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("Backup");
                            if ui.small_button(if top == "Backup" { tr(top) } else { top.to_string() }).clicked() {
                                go = Some(None);
                            }
                            let below = l.path.strip_prefix(&l.root).unwrap_or("").trim_start_matches('/');
                            let mut so_far = l.root.clone();
                            for part in below.split('/').filter(|p| !p.is_empty()) {
                                so_far = format!("{}/{}", so_far.trim_end_matches('/'), part);
                                ui.label(RichText::new("/").color(DIM));
                                if ui.small_button(part).clicked() {
                                    go = Some(Some(so_far.clone()));
                                }
                            }
                        });
                        ui.add_space(4.0);
                        acts.extend(file_rows(ui, &l.entries, false, busy));
                    }
                    Some(Err(e)) => {
                        ui.label(RichText::new(tr(e)).color(BAD));
                    }
                    None => {}
                }
            }
        });

        for act in acts {
            match act {
                RowAct::Open(path) => go = Some(Some(path)),
                RowAct::Restore(path) => restore = Some((snapshot.clone(), path)),
                RowAct::Versions(path) => versions_of = Some(path),
            }
        }
        if close {
            self.browser = None;
            return;
        }
        if clear_versions {
            if let Some(b) = &self.browser {
                if let Ok(mut d) = b.data.lock() {
                    d.versions = None;
                }
            }
        }
        if search {
            self.browse_find(ctx);
        }
        if let Some(path) = go {
            self.browse_load(ctx, path);
        }
        if let Some(path) = versions_of {
            self.browse_versions(ctx, path);
        }
        if let Some((snap, path)) = restore {
            self.restore_item(ctx, plan, snap, path);
        }
    }
}

enum RowAct {
    Open(String),
    Restore(String),
    Versions(String),
}

/// One table of files and folders; returns what the user clicked.
fn file_rows(ui: &mut egui::Ui, entries: &[Entry], show_path: bool, busy: bool) -> Vec<RowAct> {
    let mut acts = Vec::new();
    if entries.is_empty() {
        ui.label(RichText::new(tr("Nothing here.")).color(DIM));
        return acts;
    }
    egui::Grid::new("files").num_columns(5).spacing([20.0, 7.0]).striped(true).show(ui, |ui| {
        for e in entries {
            if e.is_dir {
                if ui.button(ic_raw(icon::FOLDER, &e.name)).on_hover_text(tr("Open this folder")).clicked() {
                    acts.push(RowAct::Open(e.path.clone()));
                }
            } else {
                ui.label(ic_raw(icon::FILE, &e.name));
            }
            ui.label(RichText::new(if e.is_dir { String::new() } else { human::bytes(e.size) }).color(DIM));
            ui.label(RichText::new(e.modified_unix.map(date_text).unwrap_or_default()).color(DIM));
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy, egui::Button::new(ic(icon::ARROW_COUNTER_CLOCKWISE, "Restore…"))).clicked() {
                    acts.push(RowAct::Restore(e.path.clone()));
                }
                if !e.is_dir && ui.button(ic(icon::CLOCK_COUNTER_CLOCKWISE, "Versions")).clicked() {
                    acts.push(RowAct::Versions(e.path.clone()));
                }
            });
            if show_path {
                let parent = e.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
                ui.label(RichText::new(parent).color(DIM).small());
            }
            ui.end_row();
        }
    });
    acts
}
