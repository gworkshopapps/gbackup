//! The menu bar: File, Edit, View and Help.
//!
//! One list of commands feeds both forms of it: the system menu bar at the
//! top of the screen on macOS, and a bar inside the window on Windows and
//! Linux. What a command does lives in one place, `App::run_cmd`.

use crate::*;
use gbackup_core::control;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Cmd {
    NewBackup,
    OpenExisting,
    BackUpNow,
    PauseResume,
    Stop,
    Settings,
    Quit,
    Cut,
    Copy,
    Paste,
    SelectAll,
    ShowBackups,
    ShowLog,
    Guides,
    ReportBug,
    Donate,
    CheckUpdates,
}

/// A menu's entries; `None` is a dividing line.
type Entries = &'static [Option<Cmd>];

const FILE: Entries = &[
    Some(Cmd::NewBackup),
    Some(Cmd::OpenExisting),
    None,
    Some(Cmd::BackUpNow),
    Some(Cmd::PauseResume),
    Some(Cmd::Stop),
    None,
    Some(Cmd::Settings),
];
const EDIT: Entries = &[Some(Cmd::Cut), Some(Cmd::Copy), Some(Cmd::Paste), None, Some(Cmd::SelectAll)];
const VIEW: Entries = &[Some(Cmd::ShowBackups), Some(Cmd::Settings), None, Some(Cmd::ShowLog)];
const HELP: Entries = &[Some(Cmd::Guides), Some(Cmd::ReportBug), Some(Cmd::CheckUpdates), None, Some(Cmd::Donate)];

/// The menus in order. Edit is for the system menu bar only: a bar inside the
/// window takes the typing place away from the field being edited.
const MENUS: &[(&str, Entries, bool)] = &[("File", FILE, false), ("Edit", EDIT, true), ("View", VIEW, false), ("Help", HELP, false)];

const ALL: &[Cmd] = &[
    Cmd::NewBackup,
    Cmd::OpenExisting,
    Cmd::BackUpNow,
    Cmd::PauseResume,
    Cmd::Stop,
    Cmd::Settings,
    Cmd::Quit,
    Cmd::Cut,
    Cmd::Copy,
    Cmd::Paste,
    Cmd::SelectAll,
    Cmd::ShowBackups,
    Cmd::ShowLog,
    Cmd::Guides,
    Cmd::ReportBug,
    Cmd::Donate,
    Cmd::CheckUpdates,
];

impl Cmd {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Cmd::NewBackup => "New backup…",
            Cmd::OpenExisting => "Open an existing backup…",
            Cmd::BackUpNow => "Back Up Now",
            Cmd::PauseResume => "Pause or resume",
            Cmd::Stop => "Stop",
            Cmd::Settings => "Settings…",
            Cmd::Quit => "Quit GBackup",
            Cmd::Cut => "Cut",
            Cmd::Copy => "Copy",
            Cmd::Paste => "Paste",
            Cmd::SelectAll => "Select All",
            Cmd::ShowBackups => "Show backups",
            Cmd::ShowLog => "Open the log",
            Cmd::Guides => "Guides",
            Cmd::ReportBug => "Report a bug",
            Cmd::Donate => "Donate",
            Cmd::CheckUpdates => "Check for updates",
        }
    }

    pub(crate) fn id(self) -> String {
        format!("gbackup-menu-{self:?}")
    }

    /// The command a pressed menu item stands for.
    pub(crate) fn from_id(id: &str) -> Option<Cmd> {
        ALL.iter().copied().find(|c| c.id() == id)
    }

    /// The key that goes with it (with Command on macOS).
    #[cfg(target_os = "macos")]
    fn key(self) -> Option<tray_icon::menu::accelerator::Code> {
        use tray_icon::menu::accelerator::Code;
        match self {
            Cmd::NewBackup => Some(Code::KeyN),
            Cmd::OpenExisting => Some(Code::KeyO),
            Cmd::BackUpNow => Some(Code::KeyB),
            Cmd::Settings => Some(Code::Comma),
            Cmd::Quit => Some(Code::KeyQ),
            _ => None,
        }
    }
}

/// The system menu bar. Kept for as long as the app runs.
#[cfg(target_os = "macos")]
pub(crate) struct MenuBar(#[allow(dead_code)] tray_icon::menu::Menu);
#[cfg(not(target_os = "macos"))]
pub(crate) struct MenuBar;

impl MenuBar {
    /// Put the menus in the system menu bar, in the language in use.
    #[cfg(target_os = "macos")]
    pub(crate) fn install() -> Option<MenuBar> {
        use tray_icon::menu::accelerator::{Accelerator, Modifiers};
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
        let item = |cmd: Cmd| MenuItem::with_id(cmd.id(), tr(cmd.label()), true, cmd.key().map(|k| Accelerator::new(Modifiers::SUPER, k)));
        let menu = Menu::new();
        // The first menu is the one under the app's own name.
        let app = Submenu::new("GBackup", true);
        app.append(&PredefinedMenuItem::about(None, None)).ok()?;
        app.append(&PredefinedMenuItem::separator()).ok()?;
        app.append(&item(Cmd::Settings)).ok()?;
        app.append(&PredefinedMenuItem::separator()).ok()?;
        app.append(&PredefinedMenuItem::hide(None)).ok()?;
        app.append(&PredefinedMenuItem::hide_others(None)).ok()?;
        app.append(&PredefinedMenuItem::separator()).ok()?;
        // Our own Quit, so a running backup is never cut off by it.
        app.append(&item(Cmd::Quit)).ok()?;
        menu.append(&app).ok()?;
        for (title, entries, _) in MENUS {
            let sub = Submenu::new(tr(title), true);
            // Settings sits under the app's name here, as on every Mac app.
            let mut shown: Vec<Option<Cmd>> = entries.iter().copied().filter(|e| !(*title == "File" && *e == Some(Cmd::Settings))).collect();
            while shown.last() == Some(&None) {
                shown.pop();
            }
            for entry in shown {
                match entry {
                    Some(cmd) => sub.append(&item(cmd)).ok()?,
                    None => sub.append(&PredefinedMenuItem::separator()).ok()?,
                }
            }
            menu.append(&sub).ok()?;
        }
        menu.init_for_nsapp();
        Some(MenuBar(menu))
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn install() -> Option<MenuBar> {
        None
    }
}

impl App {
    /// The menu bar inside the window, where the system has none of its own.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn menu_bar_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut chosen = None;
        egui::Panel::top("menu-bar").frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::symmetric(8, 3))).show_inside(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                for (title, entries, system_only) in MENUS {
                    if *system_only {
                        continue;
                    }
                    ui.menu_button(tr(title), |ui| {
                        for entry in entries.iter() {
                            match entry {
                                Some(cmd) => {
                                    if ui.button(tr(cmd.label())).clicked() {
                                        chosen = Some(*cmd);
                                        ui.close();
                                    }
                                }
                                None => {
                                    ui.separator();
                                }
                            }
                        }
                        if *title == "File" {
                            ui.separator();
                            if ui.button(tr(Cmd::Quit.label())).clicked() {
                                chosen = Some(Cmd::Quit);
                                ui.close();
                            }
                        }
                    });
                }
            });
        });
        if let Some(cmd) = chosen {
            self.run_cmd(ctx, cmd);
        }
    }

    /// Leave every side page and show the list of backups again.
    fn show_backups(&mut self) {
        self.settings_open = false;
        self.leave_form();
        self.connect = None;
        self.browser = None;
        self.filter_edit = None;
    }

    /// Put a walkthrough with something in it aside, for "New backup" to go on with.
    pub(crate) fn leave_form(&mut self) {
        if let Some(form) = self.form.take().filter(|f| !f.sources.is_empty()) {
            self.draft = Some(form);
        }
    }

    /// Quit. With a job running the person is asked once more, because the
    /// job ends with the app; it picks up where it was the next time. With
    /// backups scheduled too: none runs until GBackup is opened again.
    pub(crate) fn quit(&mut self, ctx: &egui::Context) {
        if self.busy() && !self.checking() && !control::stopping() {
            self.show_window(ctx);
            self.confirm_quit = true;
        } else if self.has_schedule() {
            self.show_window(ctx);
            self.confirm_stop = true;
        } else {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Do what a menu command asks.
    pub(crate) fn run_cmd(&mut self, ctx: &egui::Context, cmd: Cmd) {
        // The backup the job commands act on: the one running, else the one on show.
        let running = self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| r.plan.clone()));
        let target = running.or_else(|| self.selected.clone()).and_then(|n| self.config.plan(&n).ok().cloned());
        let job = target.as_ref().map(|p| self.job_state(&p.name));
        match cmd {
            Cmd::NewBackup => {
                self.show_window(ctx);
                self.show_backups();
                self.form = Some(self.draft.take().unwrap_or_else(|| new_plan_form(self.config.plans.is_empty())));
            }
            Cmd::OpenExisting => {
                self.show_window(ctx);
                self.show_backups();
                self.pick_existing();
            }
            Cmd::BackUpNow => {
                if let (Some(plan), Some(JobState::Idle { can_start: true })) = (&target, job) {
                    self.job_act(ctx, plan, JobAct::Start);
                }
            }
            Cmd::PauseResume => match (&target, job) {
                (Some(plan), Some(JobState::Running { .. })) => self.job_act(ctx, plan, JobAct::Pause),
                (Some(plan), Some(JobState::Paused { .. })) => self.job_act(ctx, plan, JobAct::Resume),
                _ => {}
            },
            Cmd::Stop => {
                if let (Some(plan), Some(JobState::Running { can_stop: true } | JobState::Paused { can_stop: true })) = (&target, job) {
                    self.job_act(ctx, plan, JobAct::Stop);
                }
            }
            Cmd::Settings => {
                // Over whatever is open: closing it leads back there.
                self.show_window(ctx);
                self.settings_open = true;
                self.at_login = gbackup_core::autostart::enabled();
            }
            Cmd::Quit => self.quit(ctx),
            Cmd::Cut => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCut),
            Cmd::Copy => ctx.send_viewport_cmd(egui::ViewportCommand::RequestCopy),
            Cmd::Paste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Cmd::SelectAll => ctx.input_mut(|i| {
                i.events.push(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND });
            }),
            Cmd::ShowBackups => {
                self.show_window(ctx);
                self.show_backups();
            }
            Cmd::ShowLog => open_log(),
            Cmd::Guides => ctx.open_url(egui::OpenUrl::new_tab("https://gbackupapp.com/docs/")),
            Cmd::ReportBug => self.report_bug(ctx),
            Cmd::Donate => ctx.open_url(egui::OpenUrl::new_tab(DONATE_URL)),
            Cmd::CheckUpdates => {
                // The answer is shown in Settings.
                self.run_cmd(ctx, Cmd::Settings);
                self.check_for_update(ctx);
            }
        }
        ctx.request_repaint();
    }
}
