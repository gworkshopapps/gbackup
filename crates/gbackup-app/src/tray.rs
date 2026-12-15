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

#[cfg(target_os = "linux")]
pub(crate) enum TrayMsg {
    Show { rgba: Vec<u8>, size: u32, open: String, quit: String, done: std::sync::mpsc::Sender<bool> },
    Hide,
    Title(Option<String>),
}

pub(crate) fn tray_menu(open: &str, quit: &str) -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem};
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id(TRAY_OPEN, open, true, None));
    let _ = menu.append(&MenuItem::with_id(TRAY_QUIT, quit, true, None));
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
    pub(crate) fn show(rgba: Vec<u8>, size: u32, open: String, quit: String) -> Result<Self, String> {
        let icon = tray_icon::Icon::from_rgba(rgba, size, size).map_err(|e| e.to_string())?;
        let builder = tray_icon::TrayIconBuilder::new();
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        builder.with_tooltip("GBackup").with_menu(Box::new(tray_menu(&open, &quit))).build().map(Tray::Native).map_err(|e| e.to_string())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn show(rgba: Vec<u8>, size: u32, open: String, quit: String) -> Result<Self, String> {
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
