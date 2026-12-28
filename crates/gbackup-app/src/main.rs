//! GBackup desktop app: a native window over the same engine the CLI uses.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod access;
mod access_help;
#[cfg(target_os = "macos")]
mod access_mac;
mod app;
#[cfg(test)]
mod everyday;
mod glance;
mod i18n;
mod jobs;
mod logo;
mod menu;
mod pages;
mod room;
mod run;
mod shell;
mod system;
mod stall;
mod theme;
mod tray;
mod updater;
mod watch;
mod widgets;

pub(crate) use std::collections::{BTreeMap, VecDeque};
pub(crate) use std::path::PathBuf;
pub(crate) use std::sync::{Arc, Mutex};
pub(crate) use std::time::Instant;
pub(crate) use eframe::egui::{self, Color32, RichText};
pub(crate) use gbackup_core::schedule::{self, Auto, Schedule};
pub(crate) use gbackup_core::activity::FileState;
pub(crate) use gbackup_core::config::Retention;
pub(crate) use gbackup_core::{config::Config, engine, human, secrets, space, Entry, Event, EventSink, FileVersion, Listing, Plan, SnapshotInfo};
pub(crate) use egui_phosphor::regular as icon;
pub(crate) use i18n::{tf, tr};
pub(crate) use access::*;
pub(crate) use access_help::*;
pub(crate) use app::*;
pub(crate) use jobs::*;
pub(crate) use glance::*;
pub(crate) use menu::*;
pub(crate) use room::*;
pub(crate) use run::*;
pub(crate) use system::*;
pub(crate) use theme::*;
pub(crate) use tray::*;
pub(crate) use updater::*;
pub(crate) use watch::*;
pub(crate) use widgets::*;
pub(crate) use pages::*;

fn main() -> eframe::Result {
    watch::mark_start();
    // A crash is written to the log, and reported if the person allows reports.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The engine giving up where that is expected ends as a plain error, not as a wall of text.
        if !gbackup_core::report::expected() {
            default_hook(info);
        }
        gbackup_core::report::crash(info, "desktop");
    }));
    #[cfg(target_os = "macos")]
    access_mac::no_window_restoring();
    // Only one copy of the app at a time: a second launch just exits.
    let lock_path = gbackup_core::config::home_dir().map(|d| d.join("app.lock")).unwrap_or_else(|_| std::env::temp_dir().join("gbackup-app.lock"));
    if std::env::args().any(|a| a == gbackup_core::daily::ARG) {
        check_overdue(&lock_path);
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    if let Some(what) = std::env::args().skip_while(|a| a != gbackup_core::daily::REGISTER_ARG).nth(1) {
        if let Err(e) = access_mac::register_daily_check(what == "on") {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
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
    // On the Mac an empty one leaves the bundle's own icon in the Dock.
    let icon = if cfg!(target_os = "macos") {
        egui::IconData::default()
    } else {
        egui::IconData { rgba: logo::render(256), width: 256, height: 256 }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_visible(!hidden)
            .with_inner_size([980.0, 680.0])
            .with_min_inner_size([820.0, 560.0])
            .with_icon(icon)
            // Wayland finds the icon by this name: StartupWMClass in the menu entry.
            .with_app_id("gbackup-app")
            .with_title("GBackup"),
        ..Default::default()
    };
    let result = eframe::run_native("GBackup", options, Box::new(|cc| Ok(Box::new(App::new(cc)))));
    drop(lock_file);
    result
}
