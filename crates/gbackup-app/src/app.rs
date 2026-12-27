use crate::*;

/// Slow-to-fetch facts about a plan, loaded off the UI thread.
#[derive(Clone)]
pub(crate) struct Info {
    pub(crate) loading: bool,
    pub(crate) snapshots: Result<Vec<SnapshotInfo>, String>,
    pub(crate) fast_bytes: Option<u64>,
    pub(crate) fast_free: Option<u64>,
    /// What the backup takes on its destination and what is free there, when it is a folder that is connected.
    pub(crate) dest_used: Option<u64>,
    pub(crate) dest_free: Option<u64>,
}

impl Default for Info {
    fn default() -> Self {
        Self { loading: false, snapshots: Ok(Vec::new()), fast_bytes: None, fast_free: None, dest_used: None, dest_free: None }
    }
}

/// What the file browser is showing, filled in off the UI thread.
#[derive(Default)]
pub(crate) struct BrowseData {
    pub(crate) loading: bool,
    pub(crate) listing: Option<Result<Listing, String>>,
    /// Search results, when a search is showing instead of a folder.
    pub(crate) found: Option<Result<Vec<Entry>, String>>,
    /// Versions of one file: (path, versions).
    pub(crate) versions: Option<(String, Result<Vec<FileVersion>, String>)>,
}

/// Looking inside one point in time.
pub(crate) struct Browser {
    pub(crate) plan: Plan,
    pub(crate) snapshot: String,
    pub(crate) time_unix: i64,
    pub(crate) query: String,
    pub(crate) data: Arc<Mutex<BrowseData>>,
}

#[derive(Default, Clone)]
pub(crate) struct NewPlan {
    pub(crate) name: String,
    pub(crate) sources: Vec<PathBuf>,
    pub(crate) destination: String,
    pub(crate) skip_build_files: bool,
    pub(crate) fast: bool,
    pub(crate) fast_path: String,
    pub(crate) preview: Arc<Mutex<Option<Result<space::FastRestorePreview, String>>>>,
    /// Recovery password, asked for only when the destination already holds a backup.
    pub(crate) existing_password: String,
    /// Which page of the walkthrough is showing.
    pub(crate) step: usize,
    /// True for the very first backup: the walkthrough opens with a welcome page.
    pub(crate) first_run: bool,
    pub(crate) filters: Vec<String>,
    pub(crate) excludes: Vec<String>,
    pub(crate) new_exclude: String,
    pub(crate) schedule: Schedule,
    pub(crate) retention: Retention,
    /// Drives and shares connected right now, looked up when the walkthrough opens.
    pub(crate) places: Vec<space::Place>,
    pub(crate) suggested: Vec<(String, PathBuf)>,
    pub(crate) error: Option<String>,
    /// The person has typed in the name box, so it is theirs and is not filled in for them again.
    pub(crate) name_touched: bool,
    /// The destination last looked at, and whether it already holds a backup.
    pub(crate) checked_destination: (String, bool),
    /// How much the chosen folders hold and how much room the destination has.
    pub(crate) room: RoomCheck,
    /// Chosen folders that may not be read.
    pub(crate) refused: RefusedCheck,
    /// Start GBackup at login: ticked, and there to be unticked.
    pub(crate) at_login: bool,
    /// The person chose to go on without full access (macOS).
    pub(crate) access_answered: bool,
}

/// Connecting this computer to a backup that already exists.
pub(crate) struct Connect {
    pub(crate) folder: PathBuf,
    /// Whether a backup was found there, looked up once when the folder was chosen.
    pub(crate) found: bool,
    pub(crate) password: String,
    pub(crate) error: Option<String>,
    /// The backup is being opened, away from the window's thread; the answer comes here.
    pub(crate) opening: Option<Arc<Mutex<Option<Result<(Config, Vec<Plan>), String>>>>>,
}

pub(crate) type ShareTrials = Arc<Mutex<std::collections::HashMap<(String, String), Option<gbackup_core::home_road::Trial>>>>;

pub(crate) struct App {
    pub(crate) config: Config,
    pub(crate) connect: Option<Connect>,
    /// The walkthrough's answers while its backup is being set up, to give back if that fails.
    pub(crate) setting_up: Option<NewPlan>,
    /// A history rule the person picked that would remove old points in time, waiting for their yes.
    pub(crate) pending_keep: Option<(String, Retention)>,
    /// The backup the user asked to remove, waiting for "are you sure".
    pub(crate) pending_remove: Option<String>,
    /// The backup being renamed: (its name, the text typed so far, what went wrong).
    pub(crate) renaming: Option<(String, String, Option<String>)>,
    /// Adding a network address to a backup: (backup, typed text, problem).
    pub(crate) adding_share: Option<(String, String, Option<String>)>,
    /// What a try of a network address said: (backup, address) to the answer, None while trying.
    pub(crate) share_trials: ShareTrials,
    /// A newer version, once the check at opening has found one.
    pub(crate) update: Arc<Mutex<Option<Update>>>,
    /// When a newer version was last looked for.
    pub(crate) update_looked: Option<Instant>,
    /// When a backup's weekly check was last tried, so one that cannot be made is not tried all day.
    pub(crate) check_tried: BTreeMap<String, Instant>,
    /// A backup asked for during the weekly check: it starts once that has let go.
    pub(crate) after_check: Option<(Plan, bool)>,
    /// The urgent version that has been announced in this run, so it is said once.
    pub(crate) update_told: Option<String>,
    /// The update button was pressed: GBackup opens again by itself once the new version is in place.
    pub(crate) update_wanted: bool,
    pub(crate) update_checking: Arc<std::sync::atomic::AtomicBool>,
    /// The last look for a newer version could not be made.
    pub(crate) update_failed: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) update_asked: bool,
    /// Ticked in that dialog: also delete the backed-up files.
    pub(crate) remove_files: bool,
    /// Looked up once when that dialog opens: (backup, folder can be deleted, fast-restore copy).
    pub(crate) remove_probe: Option<(String, Arc<Mutex<Option<(bool, Option<PathBuf>)>>>)>,
    /// A walkthrough left half-way for another page: "New backup" goes on with it.
    pub(crate) draft: Option<NewPlan>,
    /// The last failure each backup told the person about, so the same one is said once.
    pub(crate) told: BTreeMap<String, String>,
    /// Whether GBackup starts at login, read when Settings opens (asking the system each frame is slow).
    pub(crate) at_login: bool,
    pub(crate) selected: Option<String>,
    pub(crate) run: Shared,
    pub(crate) info: Arc<Mutex<BTreeMap<String, Info>>>,
    pub(crate) form: Option<NewPlan>,
    pub(crate) browser: Option<Browser>,
    /// Editing what an existing backup leaves out: (plan, build files, filters, own patterns, text box).
    pub(crate) filter_edit: Option<(String, bool, Vec<String>, Vec<String>, String)>,
    pub(crate) settings_open: bool,
    /// A recovery password the person asked to see: (plan, password or the reason it could not be read).
    pub(crate) revealed: Option<(String, Result<String, String>)>,
    /// A short confirmation shown in the sidebar (e.g. after copying report details).
    pub(crate) toast: Option<(String, Instant)>,
    /// When each plan was last reported overdue, so it is said once a day at most.
    pub(crate) overdue_notified: BTreeMap<String, Instant>,
    /// Shown once after creating a plan.
    pub(crate) recovery: Arc<Mutex<Option<(String, String)>>>,
    pub(crate) handled_finish: bool,
    /// The settings file is there and cannot be read: nothing is shown or saved until it is put right.
    pub(crate) settings_problem: Option<String>,
    /// The system menu bar (macOS), and the language it was written in.
    pub(crate) menu_bar: Option<MenuBar>,
    pub(crate) menu_lang: &'static str,
    pub(crate) tray: Option<Tray>,
    /// Started without a window (at login). If no tray icon can be shown, the window is shown after all.
    pub(crate) started_hidden: bool,
    pub(crate) hide_frames: u8,
    pub(crate) tray_title: String,
    pub(crate) tray_failed: bool,
    /// What the icon's menu says, and when it was last looked over.
    pub(crate) tray_lines: Vec<TrayLine>,
    pub(crate) tray_menu_at: Option<Instant>,
    /// Asked to quit while a job runs: the person is asked once more.
    pub(crate) confirm_quit: bool,
    /// Asked to quit while backups are scheduled: they stop with GBackup, so that is said first.
    pub(crate) confirm_stop: bool,
    pub(crate) dock_badge: String,
    /// What each plan's automatic schedule is doing, refreshed by the scheduler tick.
    pub(crate) auto: BTreeMap<String, Auto>,
    pub(crate) last_tick: Option<Instant>,
    /// The scheduler's look at the plans, done away from the window.
    pub(crate) watch: Watch,
    /// Whether the time the window took to open has been written to the log.
    pub(crate) open_logged: bool,
    pub(crate) quitting: bool,
    pub(crate) tray_open_id: Option<tray_icon::menu::MenuId>,
    pub(crate) tray_quit_id: Option<tray_icon::menu::MenuId>,
    pub(crate) logo: egui::TextureHandle,
    /// Plan to start backing up as soon as the window opens (`--backup <plan>`).
    pub(crate) autostart: Option<String>,
    /// Plan whose newest backup to open in the file browser (`--browse <plan>`).
    pub(crate) autobrowse: Option<String>,
    /// A backup waiting for the person to give GBackup full access.
    pub(crate) ask_access: Option<AskAccess>,
    /// A scheduled backup has already asked for it since GBackup opened.
    pub(crate) access_asked: bool,
    /// The helper beside System Settings, while it is up.
    pub(crate) access_help: Option<AccessHelp>,
    /// The list of what a backup skipped, while it is open.
    pub(crate) skipped: Option<Skipped>,
}

pub(crate) fn new_plan_form(first_run: bool) -> NewPlan {
    NewPlan {
        skip_build_files: true,
        at_login: true,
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

pub(crate) fn health(config: &Config, plan: &Plan) -> (&'static str, Color32) {
    health_of(&config.state(&plan.name), chrono::Utc::now().timestamp(), || access_missing(plan))
}

fn health_of(s: &gbackup_core::config::PlanState, now: i64, locked: impl Fn() -> bool) -> (&'static str, Color32) {
    use gbackup_core::config::Health;
    match s.health(now) {
        Health::Damaged => ("The backup has a problem", BAD),
        Health::NeedsAttention => ("Needs attention", BAD),
        Health::NeverBackedUp => ("Not backed up yet", WARN),
        Health::GettingOld => ("Backup is getting old", WARN),
        Health::FarFewerFiles => ("Far fewer files than before", WARN),
        Health::Empty => ("The folders were empty", WARN),
        Health::SomeSkipped => ("Backed up, some items skipped", WARN),
        Health::Protected if locked() => ("Backed up, some items skipped", WARN),
        Health::Protected => ("Protected", GOOD),
    }
}

/// The job that deletes a backup with its files.
pub(crate) const DELETING: &str = "Deleting";

/// The outcome of a job the person stopped.
pub(crate) const STOPPED: &str = "Stopped. Nothing already sent is lost, and the next backup picks up from here.";

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (config, settings_problem) = load_settings();
        i18n::set(if config.settings.language.is_empty() { i18n::system_language() } else { &config.settings.language });
        style(&cc.egui_ctx);
        #[cfg(not(test))]
        tray::watch_dock_clicks(&cc.egui_ctx);
        // Said before the first notification: left unsaid, the library asks macOS for
        // an app called "use_default", and a "Choose Application" window comes up.
        #[cfg(all(target_os = "macos", not(test)))]
        let _ = notify_rust::set_application("io.gworkshop.gbackup");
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
            share_trials: Arc::default(),
            update: Arc::new(Mutex::new(None)),
            update_looked: None,
            check_tried: BTreeMap::new(),
            after_check: None,
            update_told: None,
            update_wanted: false,
            update_checking: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            update_failed: Default::default(),
            update_asked: false,
            remove_files: false,
            remove_probe: None,
            draft: None,
            told: BTreeMap::new(),
            at_login: gbackup_core::autostart::enabled(),
            toast: None,
            overdue_notified: BTreeMap::new(),
            recovery: Arc::new(Mutex::new(None)),
            handled_finish: true,
            settings_problem,
            menu_bar: None,
            menu_lang: "",
            tray: None,
            tray_title: String::new(),
            tray_failed: false,
            tray_lines: Vec::new(),
            tray_menu_at: None,
            confirm_quit: false,
            confirm_stop: false,
            started_hidden: std::env::args().any(|a| a == "--hidden"),
            hide_frames: 4,
            dock_badge: String::new(),
            auto: BTreeMap::new(),
            last_tick: None,
            watch: Watch::default(),
            open_logged: false,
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
                args.iter().position(|a| a == "--backup").and_then(|i| args.get(i + 1).cloned()).or_else(take_waiting_backup)
            },
            autobrowse: {
                let args: Vec<String> = std::env::args().collect();
                args.iter().position(|a| a == "--browse").and_then(|i| args.get(i + 1).cloned())
            },
            ask_access: None,
            access_asked: false,
            access_help: None,
            skipped: None,
        };
        // A record of sleep and of quiet spells, for when a backup stops moving.
        stall::keep_watch(app.run.clone());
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
                let error = pages::setup::not_found_in(&folder);
                app.connect = Some(Connect { found: error.is_none(), folder, password: String::new(), error, opening: None });
            }
        }
        if std::env::args().any(|a| a == "--settings") {
            app.settings_open = true;
            app.form = None;
        }
        // `--skipped <plan>` opens the list of what its last backup skipped, and
        // `--access-help` the helper beside System Settings, `--update-out` the
        // button for a newer version (with `--urgent`, the box too). All for screenshots.
        {
            let args: Vec<String> = std::env::args().collect();
            if let Some(plan) = args.iter().position(|a| a == "--skipped").and_then(|i| args.get(i + 1)).and_then(|n| app.config.plan(n).ok().cloned()) {
                app.open_skipped(&plan);
            }
            if args.iter().any(|a| a == "--update-out") {
                let release = gbackup_core::update::Release { version: "9.9.9".into(), assets: Vec::new(), urgent: args.iter().any(|a| a == "--urgent") };
                *app.update.lock().unwrap() = Some(Update { release, step: UpdateStep::Found });
            }
            if args.iter().any(|a| a == "--access-help") {
                app.access_help = Some(AccessHelp::new());
            }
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

    /// The plan a job is running for right now.
    pub(crate) fn running_plan(&self) -> Option<String> {
        self.run.lock().ok().and_then(|r| r.as_ref().filter(|r| r.outcome.is_none()).map(|r| r.plan.clone()))
    }

    pub(crate) fn busy(&self) -> bool {
        self.run.lock().map(|r| r.as_ref().is_some_and(|r| r.outcome.is_none())).unwrap_or(false)
    }

    /// Backups that run by themselves, which they do only while GBackup is open.
    pub(crate) fn has_schedule(&self) -> bool {
        self.settings_problem.is_none() && self.config.plans.iter().any(|p| p.schedule != Schedule::Off)
    }

    /// Start GBackup at login, or not, and say so when the system refuses.
    pub(crate) fn start_at_login(&mut self, on: bool) {
        // A copy with its own settings folder is a test, never the person's GBackup.
        if std::env::var_os("GBACKUP_HOME").is_some() {
            self.at_login = on;
            return;
        }
        let result = gbackup_core::autostart::app_binary().ok_or_else(|| "The GBackup app could not be found.".to_string()).and_then(|app| gbackup_core::autostart::set(on, &app).map_err(|e| e.to_string()));
        if let Err(e) = result {
            self.toast = Some((e, Instant::now()));
        }
        self.at_login = gbackup_core::autostart::enabled();
    }

    /// The weekly check is what is running: it gives way to anything else.
    pub(crate) fn checking(&self) -> bool {
        self.run.lock().is_ok_and(|r| r.as_ref().is_some_and(|r| r.kind == CHECKING && r.outcome.is_none()))
    }

    pub(crate) fn load_info(&self, plan: &str, ctx: &egui::Context) {
        let Ok(plan) = self.config.plan(plan).cloned() else { return };
        let (info, ctx) = (self.info.clone(), ctx.clone());
        if let Ok(mut map) = info.lock() {
            map.entry(plan.name.clone()).or_default().loading = true;
        }
        std::thread::spawn(move || {
            let result = Config::load().map_err(|e| e.to_string()).and_then(|config| {
                engine::list_snapshots(&config, &plan, Arc::new(gbackup_core::NullSink)).map_err(|e| e.to_string())
            });
            // On show at once: adding up the sizes below can take minutes on a share.
            if let Ok(mut map) = info.lock() {
                let info = map.entry(plan.name.clone()).or_default();
                info.snapshots = result.clone();
                info.loading = false;
            }
            ctx.request_repaint();
            let fast_bytes = plan.fast_restore.as_ref().map(|p| space::dir_size(p));
            let fast_free = plan.fast_restore.as_ref().and_then(|p| space::free_space(p).ok());
            let room = Config::load().map(|config| engine::destination_space(&config, &plan, None)).unwrap_or_default();
            if let Ok(mut map) = info.lock() {
                map.insert(plan.name.clone(), Info { loading: false, snapshots: result, fast_bytes, fast_free, dest_used: room.used_bytes, dest_free: room.free_bytes });
            }
            ctx.request_repaint();
        });
    }

    /// Run `work` on a background thread, reporting through the shared run state.
    pub(crate) fn start<F>(&mut self, ctx: &egui::Context, plan: &str, kind: &'static str, work: F)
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
        gbackup_core::control::reset();
        // What the last job sent is not this one's news.
        gbackup_core::upload::clear();
        let (run, ctx) = (self.run.clone(), ctx.clone());
        std::thread::spawn(move || {
            let sink: Arc<dyn EventSink> = Arc::new(Sink { run: run.clone(), ctx: ctx.clone() });
            let (outcome, stopped) = job_outcome(|| work(sink));
            if let (Err(problem), false) = (&outcome, stopped) {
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

    /// Save changed settings and show them. When they cannot be saved (a full
    /// disk), nothing changes on screen either, and that is said.
    pub(crate) fn keep(&mut self, fresh: Config) -> bool {
        match fresh.save() {
            Ok(()) => {
                self.config = fresh;
                true
            }
            Err(e) => {
                self.toast = Some((tf("Not saved: {}", &[&e.to_string()]), Instant::now()));
                false
            }
        }
    }

    /// Change a backup's network addresses and save.
    pub(crate) fn change_share(&mut self, name: &str, change: impl FnOnce(&mut Plan) -> bool) {
        if let Ok(mut fresh) = Config::load() {
            if fresh.plan_mut(name).map(change).unwrap_or(false) {
                self.keep(fresh);
            }
        }
    }

    /// Try a network address, away from the window's own thread.
    pub(crate) fn try_share(&self, ctx: &egui::Context, name: &str, address: &str) {
        let Some(plan) = self.config.plans.iter().find(|p| p.name == name).cloned() else { return };
        let (trials, ctx, key) = (self.share_trials.clone(), ctx.clone(), (name.to_string(), address.to_string()));
        if let Ok(mut t) = trials.lock() {
            t.insert(key.clone(), None);
        }
        std::thread::spawn(move || {
            let answer = engine::try_share_address(&plan, &key.1);
            if let Ok(mut t) = trials.lock() {
                t.insert(key, Some(answer));
            }
            ctx.request_repaint();
        });
    }

    pub(crate) fn notify(&self, title: &str, body: &str) {
        if !self.config.settings.notify_on_problems {
            return;
        }
        let (title, body) = (title.to_string(), body.to_string());
        gbackup_core::logfile::write(&format!("told the person: {title}"));
        if cfg!(test) {
            return;
        }
        // Never on the window's own thread: on a Mac, showing one there runs the
        // window's events inside the event being handled, and the app is ended.
        std::thread::spawn(move || notify_rust::Notification::new().appname("GBackup").summary(&title).body(&body).show().map(|_| ()));
    }

    pub(crate) fn start_backup(&mut self, ctx: &egui::Context, plan: Plan, automatic: bool) {
        let name = plan.name.clone();
        self.start(ctx, &name, "Backing up", move |sink| {
            let config = Config::load().map_err(|e| e.to_string())?;
            let r = engine::run_backup(&config, &plan, sink).map_err(|e| e.to_string())?;
            // Each sentence is put into the person's language on its own, with
            // the numbers placed afterwards, so nothing in it can be mistaken
            // for part of another sentence.
            let mut msg = tf("{} of new data sent.", &[&human::bytes(r.destination.bytes_added)]);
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

    pub(crate) fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Work that must keep going while the window is hidden.
    pub(crate) fn background(&mut self, ctx: &egui::Context) {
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

        // The File, Edit, View and Help menus, rewritten when the language changes.
        if self.menu_lang != i18n::current() {
            self.menu_lang = i18n::current();
            self.menu_bar = if cfg!(test) { None } else { MenuBar::install() };
        }

        // Menu bar / tray menu.
        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            if Some(&event.id) == self.tray_open_id.as_ref() {
                self.show_window(ctx);
            } else if Some(&event.id) == self.tray_quit_id.as_ref() {
                // Never quit in the middle of a backup: show the window instead.
                self.quit(ctx);
            } else if let Some(cmd) = Cmd::from_id(&event.id.0) {
                self.run_cmd(ctx, cmd);
            }
        }

        // "Quit" in the Dock's own menu.
        if tray::dock_quit_asked() {
            self.quit(ctx);
        }

        // The Dock icon was clicked while the window was closed to the menu bar.
        if tray::dock_clicked() {
            self.show_window(ctx);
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
            } else if self.busy() && !self.checking() {
                // No tray icon to come back through: keep the window, out of the
                // way, so the running job is neither cut off nor out of reach.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            } else if self.has_schedule() {
                // Without the icon, closing the window is quitting.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.quit(ctx);
            }
        }

        // A GBackup left open for days still hears of new versions.
        if self.update_asked {
            self.look_for_updates(ctx);
        }

        self.watch_access(ctx);
        self.watch_schedule(ctx);
        ctx.request_repaint_after(std::time::Duration::from_secs(if self.busy() { 1 } else { 5 }));
    }
}

/// Run a job to its end. A fault inside it ends as an error on screen, never
/// as a job that looks as if it is still running for ever. True when the
/// person stopped it: that is then the outcome, whatever the job said on its way out.
fn job_outcome(work: impl FnOnce() -> Result<String, String>) -> (Result<String, String>, bool) {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err("GBackup hit an internal fault and stopped this job. The details are in the log.".to_string()));
    let stopped = gbackup_core::control::stopping();
    // The switch is for this job only. Left on, it would end whatever reads the
    // backup next (the list of points in time, browsing) without a word.
    gbackup_core::control::reset();
    (if stopped && outcome.is_err() { Err(STOPPED.to_string()) } else { outcome }, stopped)
}

/// The settings, or why they cannot be read. A file that is damaged is never
/// taken for "no backups yet": that looked like a new installation, and the
/// first thing saved then wrote over the person's backups list.
fn load_settings() -> (Config, Option<String>) {
    match Config::load() {
        Ok(config) => (config, None),
        Err(e) => (Config::default(), Some(e.to_string())),
    }
}

#[cfg(test)]
mod settings_tests {
    #[test]
    fn settings_that_cannot_be_read_are_a_problem_not_a_fresh_start() {
        let _alone = crate::everyday::alone();
        let dir = std::env::temp_dir().join(format!("gbackup-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("GBACKUP_HOME", &dir);
        assert!(super::load_settings().1.is_none(), "no file yet is a fresh start");
        std::fs::write(dir.join("config.toml"), "plans = [ this is not what GBackup wrote").unwrap();
        let (config, problem) = super::load_settings();
        assert!(config.plans.is_empty() && problem.is_some_and(|p| p.contains("config.toml")));
        std::env::remove_var("GBACKUP_HOME");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod job_tests {
    #[test]
    fn a_stopped_or_paused_job_leaves_no_switch_behind() {
        let _alone = crate::everyday::alone();
        use gbackup_core::control;
        let (outcome, stopped) = super::job_outcome(|| {
            control::stop();
            Err("on its way out".into())
        });
        assert!(stopped && outcome == Err(super::STOPPED.to_string()) && !control::stopping());
        let _ = super::job_outcome(|| {
            control::pause();
            Ok(String::new())
        });
        assert!(!control::paused());
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;
    use gbackup_core::config::PlanState;

    #[test]
    fn green_never_hides_a_skipped_file_of_the_persons_own() {
        let good = PlanState { last_success_unix: Some(1000), last_files: Some(1_000_000), last_unreadable_own: Some(0), ..Default::default() };
        let colour = |s: &PlanState, locked: bool| health_of(s, 2000, || locked).1;
        assert_eq!(colour(&good, false), GOOD);
        // System files alone, however many.
        assert_eq!(colour(&PlanState { last_unreadable: 5000, ..good.clone() }, false), GOOD);
        // One file of their own among a million.
        assert_eq!(colour(&PlanState { last_unreadable: 1, last_unreadable_own: Some(1), ..good.clone() }, false), WARN);
        // From before it was counted: not known, so not green.
        assert_eq!(colour(&PlanState { last_unreadable: 1, last_unreadable_own: None, ..good.clone() }, false), WARN);
        // Photos, Mail and Messages without access.
        assert_eq!(colour(&good, true), WARN);
        assert_eq!(colour(&PlanState { check_problem: Some("x".into()), ..good.clone() }, false), BAD);
        assert_eq!(colour(&PlanState { last_error: Some("x".into()), ..good }, false), BAD);
    }
}
