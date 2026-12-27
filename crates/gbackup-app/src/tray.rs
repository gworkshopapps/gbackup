use crate::*;

/// Put a short label (the running percentage) on the Dock icon, or clear it.
#[cfg(target_os = "macos")]
pub(crate) fn set_dock_badge(label: Option<&str>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let text = label.map(NSString::from_str);
    app.dockTile().setBadgeLabel(text.as_deref());
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn set_dock_badge(_label: Option<&str>) {}

/// Set when the person clicks the Dock icon (or opens the app again) while GBackup is running.
#[cfg(target_os = "macos")]
static DOCK_CLICK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(target_os = "macos")]
static DOCK_CLICK_WAKES: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// True once after each click on the Dock icon.
#[cfg(target_os = "macos")]
pub(crate) fn dock_clicked() -> bool {
    DOCK_CLICK.swap(false, std::sync::atomic::Ordering::Relaxed)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn dock_clicked() -> bool {
    false
}

/// Set when "Quit" is chosen in the Dock's own menu, which goes past GBackup's.
#[cfg(target_os = "macos")]
static DOCK_QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn dock_quit_asked() -> bool {
    #[cfg(target_os = "macos")]
    return DOCK_QUIT.swap(false, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(target_os = "macos"))]
    false
}

/// macOS tells a running app "open again" when its Dock icon is clicked. The
/// window library does not listen for that, so a window closed to the menu bar
/// stayed away. This teaches the app's delegate to answer it.
#[cfg(target_os = "macos")]
pub(crate) fn watch_dock_clicks(ctx: &egui::Context) {
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{msg_send, sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;

    unsafe extern "C-unwind" fn reopen(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject, _has_windows: Bool) -> Bool {
        DOCK_CLICK.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(ctx) = DOCK_CLICK_WAKES.get() {
            ctx.request_repaint();
        }
        Bool::YES
    }

    /// Asked by macOS before it ends the app. Logging out, restarting and shutting
    /// down say so in the event they send ('why?') and are never held up; a plain
    /// "Quit" from the Dock is answered in GBackup's own way instead.
    unsafe extern "C-unwind" fn may_end(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject) -> usize {
        const NOW: usize = 1;
        const NOT_YET: usize = 0;
        let Some(ctx) = DOCK_CLICK_WAKES.get() else { return NOW };
        unsafe {
            let manager: *mut AnyObject = msg_send![objc2::class!(NSAppleEventManager), sharedAppleEventManager];
            let event: *mut AnyObject = msg_send![manager, currentAppleEvent];
            if event.is_null() {
                return NOW;
            }
            let why: *mut AnyObject = msg_send![event, attributeDescriptorForKeyword: u32::from_be_bytes(*b"why?")];
            if !why.is_null() {
                return NOW;
            }
        }
        DOCK_QUIT.store(true, std::sync::atomic::Ordering::Relaxed);
        ctx.request_repaint();
        NOT_YET
    }

    let Some(mtm) = MainThreadMarker::new() else { return };
    if DOCK_CLICK_WAKES.set(ctx.clone()).is_err() {
        return;
    }
    let app = NSApplication::sharedApplication(mtm);
    unsafe {
        let delegate: *mut AnyObject = msg_send![&*app, delegate];
        if delegate.is_null() {
            return;
        }
        let class = objc2::ffi::object_getClass(delegate.cast_const()) as *mut AnyClass;
        // BOOL is a real bool on Apple chips and a signed char on Intel.
        let types: &std::ffi::CStr = if cfg!(target_arch = "aarch64") { c"B@:@B" } else { c"c@:@c" };
        let imp: Imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, Bool) -> Bool, Imp>(reopen);
        let _ = objc2::ffi::class_addMethod(class, sel!(applicationShouldHandleReopen:hasVisibleWindows:), imp, types.as_ptr());
        let imp: Imp = std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(may_end);
        let _ = objc2::ffi::class_addMethod(class, sel!(applicationShouldTerminate:), imp, c"Q@:@".as_ptr());
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn watch_dock_clicks(_ctx: &egui::Context) {}

/// The icon in the menu bar or system tray.
///
/// macOS and Windows make it on the app's own thread. Linux trays are drawn by
/// GTK, which needs a thread and an event loop of its own: that thread is
/// started once, lives as long as the app, and is sent plain data only (the
/// picture, the menu wording), never anything GTK owns.
pub(crate) enum Tray {
    #[cfg(not(target_os = "linux"))]
    Native(tray_icon::TrayIcon),
    #[cfg(target_os = "linux")]
    Gtk(std::sync::mpsc::Sender<TrayMsg>),
}

/// The two menu items, known by name so any thread can tell which was chosen.
pub(crate) const TRAY_OPEN: &str = "gbackup-open";
pub(crate) const TRAY_QUIT: &str = "gbackup-quit";

/// One line of the icon's menu, as plain data any thread may hold.
#[derive(Clone, PartialEq)]
pub(crate) enum TrayLine {
    /// Something to read: what is running and how far along it is.
    Info(String),
    /// Something to press, known by its id.
    Item(String, String),
    Sep,
}

#[cfg(target_os = "linux")]
pub(crate) enum TrayMsg {
    Show { rgba: Vec<u8>, size: u32, lines: Vec<TrayLine>, done: std::sync::mpsc::Sender<bool> },
    Hide,
    Title(Option<String>),
    Menu(Vec<TrayLine>),
}

pub(crate) fn tray_menu(lines: &[TrayLine]) -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    for line in lines {
        let _ = match line {
            TrayLine::Info(text) => menu.append(&MenuItem::new(text, false, None)),
            TrayLine::Item(id, text) => menu.append(&MenuItem::with_id(id.as_str(), text, true, None)),
            TrayLine::Sep => menu.append(&PredefinedMenuItem::separator()),
        };
    }
    menu
}

/// The percentage beside the menu bar icon, in small even-width digits so it
/// sits quietly next to the clock and does not shift as the numbers change.
#[cfg(target_os = "macos")]
fn small_menu_bar_text(tray: &tray_icon::TrayIcon) {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    let Some(item) = tray.ns_status_item() else { return };
    unsafe {
        let button: *mut AnyObject = msg_send![&*item, button];
        if button.is_null() {
            return;
        }
        let font: *mut AnyObject = msg_send![class!(NSFont), monospacedDigitSystemFontOfSize: 10.0f64, weight: 0.0f64];
        let _: () = msg_send![button, setFont: font];
    }
}

impl Tray {
    #[cfg(not(target_os = "linux"))]
    pub(crate) fn show(rgba: Vec<u8>, size: u32, lines: Vec<TrayLine>) -> Result<Self, String> {
        let icon = tray_icon::Icon::from_rgba(rgba, size, size).map_err(|e| e.to_string())?;
        let builder = tray_icon::TrayIconBuilder::new();
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        builder.with_tooltip("GBackup").with_menu(Box::new(tray_menu(&lines))).build().map(Tray::Native).map_err(|e| e.to_string())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn show(rgba: Vec<u8>, size: u32, lines: Vec<TrayLine>) -> Result<Self, String> {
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
                            TrayMsg::Show { rgba, size, lines, done } => {
                                let menu = tray_menu(&lines);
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
                            TrayMsg::Menu(lines) => {
                                if let Some(t) = &tray {
                                    t.set_menu(Some(Box::new(tray_menu(&lines))));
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
        tx.send(TrayMsg::Show { rgba, size, lines, done }).map_err(|e| e.to_string())?;
        if shown.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false) {
            Ok(Tray::Gtk(tx))
        } else {
            Err("the system tray did not accept GBackup's icon; GBackup runs without one".into())
        }
    }

    /// Rewrite the menu under the icon.
    pub(crate) fn set_menu(&self, lines: &[TrayLine]) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Tray::Native(t) => t.set_menu(Some(Box::new(tray_menu(lines)))),
            #[cfg(target_os = "linux")]
            Tray::Gtk(tx) => {
                let _ = tx.send(TrayMsg::Menu(lines.to_vec()));
            }
        }
    }

    pub(crate) fn set_title(&self, title: Option<&str>) {
        match self {
            #[cfg(not(target_os = "linux"))]
            Tray::Native(t) => {
                t.set_title(title);
                #[cfg(target_os = "macos")]
                small_menu_bar_text(t);
            }
            #[cfg(target_os = "linux")]
            Tray::Gtk(tx) => {
                let _ = tx.send(TrayMsg::Title(title.map(str::to_string)));
            }
        }
    }

    pub(crate) fn set_tooltip(&self, text: String) {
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

impl App {
    /// What the icon's menu says right now: the job that is running with how
    /// far along it is and its Pause and Stop, or when each backup last ran.
    fn tray_lines(&self) -> Vec<TrayLine> {
        let mut lines = Vec::new();
        let running = self.run.lock().ok().and_then(|r| {
            r.as_ref().filter(|r| r.outcome.is_none()).map(|r| (r.plan.clone(), r.phase.clone(), r.fraction(), r.bytes, r.done, r.total, r.speed))
        });
        if let Some((plan, phase, fraction, bytes, done, total, speed)) = running {
            let percent = fraction.map(|f| format!("  {:.0}%", f * 100.0)).unwrap_or_default();
            lines.push(TrayLine::Info(format!("{plan}{percent}")));
            let job = self.job_state(&plan);
            lines.push(TrayLine::Info(match job {
                JobState::Paused { .. } => tr("Paused"),
                JobState::Stopping => tr("Stopped"),
                _ => tr(&phase),
            }));
            if let (true, Some(total)) = (bytes, total) {
                let moving = matches!(job, JobState::Running { .. });
                let rate = if moving { format!("  ·  {}/s", human::bytes(speed as u64)) } else { String::new() };
                lines.push(TrayLine::Info(format!("{} / {}{rate}", human::bytes(done), human::bytes(total))));
                if moving && speed > 1.0 && total > done {
                    lines.push(TrayLine::Info(tf("Time left: {}", &[&tr(format!("about {}", human::duration(((total - done) as f64 / speed) as u64)))])));
                }
            }
            let acts: Vec<TrayLine> = job
                .actions()
                .into_iter()
                .filter_map(|act| match act {
                    JobAct::Pause | JobAct::Resume => Some(TrayLine::Item(Cmd::PauseResume.id(), tr(act.label()))),
                    JobAct::Stop => Some(TrayLine::Item(Cmd::Stop.id(), tr(act.label()))),
                    JobAct::Start => None,
                })
                .collect();
            if !acts.is_empty() {
                lines.push(TrayLine::Sep);
                lines.extend(acts);
            }
            lines.push(TrayLine::Sep);
        } else if !self.config.plans.is_empty() {
            for plan in self.config.plans.iter().take(5) {
                let [status, when, next] = glance(&self.config.state(&plan.name), plan.schedule, self.auto.get(&plan.name), false, chrono::Utc::now().timestamp());
                lines.push(TrayLine::Info(format!("{}:  {}, {}", plan.name, tr(status.big), tr(when.big))));
                lines.push(TrayLine::Info(format!("      {}:  {}", tr("Next backup"), tr(next.big))));
            }
            lines.push(TrayLine::Sep);
        }
        lines.push(TrayLine::Item(TRAY_OPEN.into(), tr("Open GBackup")));
        lines.push(TrayLine::Item(TRAY_QUIT.into(), tr("Quit GBackup")));
        lines
    }

    pub(crate) fn update_tray(&mut self) {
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
            let lines = self.tray_lines();
            match Tray::show(rgba, size, lines.clone()) {
                Ok(t) => {
                    self.tray = Some(t);
                    self.tray_lines = lines;
                    self.tray_menu_at = Some(Instant::now());
                }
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
        // The menu under the icon, rewritten when what it says has changed,
        // and no more often than every few seconds so an open menu stays steady.
        if self.tray.is_some() && self.tray_menu_at.is_none_or(|t| t.elapsed().as_secs() >= 3) {
            let lines = self.tray_lines();
            if lines != self.tray_lines {
                if let Some(tray) = &self.tray {
                    tray.set_menu(&lines);
                }
                self.tray_lines = lines;
            }
            self.tray_menu_at = Some(Instant::now());
        }
    }
}
