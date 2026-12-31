//! Backup plans and their last-known state, stored as plain TOML/JSON on disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// One backup plan: which folders, where they go, and whether a local fast-restore copy is kept.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    /// Folders (or files) to protect.
    pub sources: Vec<PathBuf>,
    /// Glob patterns to leave out, e.g. `**/node_modules`.
    #[serde(default)]
    pub excludes: Vec<String>,
    /// Where backups go. A folder path, or a backend address such as
    /// `opendal:s3`, `rest:https://host/repo`, `rclone:remote:path`.
    pub destination: String,
    /// The network share the destination lives on (e.g. `smb://user@nas/Backups`),
    /// noted when the plan is made so the share can be reconnected by itself.
    /// The address only: the password stays in the system's own keychain.
    #[serde(default)]
    pub share: Option<String>,
    /// Other addresses for the same share: the storage box as it is reached
    /// at home, over a VPN and so on. Each is tried when the share has dropped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub share_also: Vec<String>,
    /// Ready-made filters from the library that are switched on (see `filters`).
    #[serde(default)]
    pub filters: Vec<String>,
    /// Extra backend settings (bucket, region, endpoint, ...).
    #[serde(default)]
    pub destination_options: BTreeMap<String, String>,
    /// Optional local copy of the backup for fast restores without downloading.
    #[serde(default)]
    pub fast_restore: Option<PathBuf>,
    /// Leave out files that can be re-created and are not worth backing up:
    /// dependency folders, compiler output, caches. Source code is always kept.
    #[serde(default = "default_true")]
    pub skip_build_files: bool,
    /// Which old points in time are kept. Plans made before this setting
    /// existed keep everything until the user chooses otherwise.
    #[serde(default)]
    pub retention: Retention,
    /// When this plan runs by itself.
    #[serde(default)]
    pub schedule: crate::schedule::Schedule,
    /// How many times to retry when the connection drops mid-backup.
    #[serde(default = "default_retries")]
    pub retries: u32,
    /// The name this backup's points in time are filed under at the
    /// destination. Set when the backup is renamed, so the renamed backup
    /// still finds everything it made under its first name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_tag: Option<String>,
}

impl Plan {
    /// Protect one more folder, from the next backup on. False when it already
    /// is protected: itself, or inside a folder that is. A folder that holds
    /// ones already protected takes their place, so nothing is backed up twice.
    pub fn add_source(&mut self, folder: &Path) -> bool {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let new = real(folder);
        if self.sources.iter().any(|s| new.starts_with(real(s))) {
            return false;
        }
        self.sources.retain(|s| !real(s).starts_with(&new));
        self.sources.push(folder.to_path_buf());
        true
    }

    /// Stop protecting a folder, from the next backup on. False when it was not
    /// one of them, or is the only one: a backup of nothing protects nothing.
    pub fn remove_source(&mut self, folder: &Path) -> bool {
        let at = self.sources.iter().position(|s| s == folder);
        match at {
            Some(i) if self.sources.len() > 1 => {
                self.sources.remove(i);
                true
            }
            _ => false,
        }
    }

    /// The name its points in time are filed under: the first name it had.
    pub fn tag_name(&self) -> &str {
        self.snapshot_tag.as_deref().unwrap_or(&self.name)
    }

    /// Whether the points in time of both cannot be told apart: one mark, one folder.
    pub fn shares_points_with(&self, other: &Plan) -> bool {
        self.tag_name() == other.tag_name() && same_place(&self.destination, &other.destination)
    }

    /// Every address this backup's share is known by, the home network first
    /// (it is the faster road when both answer).
    pub fn share_addresses(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for a in self.share.iter().chain(self.share_also.iter()) {
            if !all.iter().any(|b| crate::share::same(a, b)) {
                all.push(a.clone());
            }
        }
        all.sort_by_key(|a| !crate::share::on_home_network(a));
        all
    }

    /// Add an address for the share. False when it was already known.
    pub fn add_share_address(&mut self, address: &str) -> bool {
        if self.share_addresses().iter().any(|a| crate::share::same(a, address)) {
            return false;
        }
        match self.share {
            None => self.share = Some(address.to_string()),
            Some(_) => self.share_also.push(address.to_string()),
        }
        true
    }

    /// Before 0.7.28 `smb://nas/Backups` or `nas/Backups` was taken for a folder
    /// of that name, wherever GBackup had been started: on the computer's own disk.
    pub fn misplaced(&self) -> bool {
        const ADDRESS: [&str; 8] = ["smb:", "afp:", "nfs:", "cifs:", "http:", "https:", "ftp:", "sftp:"];
        crate::engine::local_parent(&self.destination).is_some_and(|p| {
            !p.is_absolute() || p.components().any(|c| c.as_os_str().to_str().is_some_and(|c| ADDRESS.contains(&c.to_lowercase().as_str())))
        })
    }

    /// Forget an address. False when it was not known.
    pub fn remove_share_address(&mut self, address: &str) -> bool {
        let before = self.share_addresses().len();
        self.share_also.retain(|a| !crate::share::same(a, address));
        if self.share.as_deref().is_some_and(|a| crate::share::same(a, address)) {
            self.share = if self.share_also.is_empty() { None } else { Some(self.share_also.remove(0)) };
        }
        self.share_addresses().len() != before
    }
}

/// What is said about a backup that is not where the person thinks.
pub const MISPLACED: &str = "This backup is on this computer's own disk, not on a drive or storage box: its place was given as an address or only a part of a path. Connect the share, then make a new backup and choose the folder it appears as. What was saved so far stays where it is.";

fn default_true() -> bool {
    true
}

/// How much history a backup keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Retention {
    /// Never remove anything.
    #[default]
    KeepAll,
    /// Dense recent history that thins out with age: every backup from the
    /// last two days, then one a day for a month, one a week for a year, and
    /// one a month for ever.
    Smart,
    /// Only the most recent N days, then one a week for `weeks` weeks.
    Recent { days: u32, weeks: u32 },
}

impl Retention {
    /// Whether this rule keeps everything that `other` would, for ever.
    pub fn keeps_as_much_as(&self, other: &Retention) -> bool {
        match (*self, *other) {
            (Retention::KeepAll, _) => true,
            (a, b) if a == b => true,
            (Retention::Smart, Retention::Recent { days, weeks }) => days <= 30 && weeks <= 52,
            (Retention::Recent { days, weeks }, Retention::Recent { days: d, weeks: w }) => days >= d && weeks >= w,
            _ => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Retention::KeepAll => "Keep everything".into(),
            Retention::Smart => "Smart: all of the last 2 days, daily for a month, weekly for a year, monthly for ever".into(),
            Retention::Recent { days, weeks } => format!("Recent only: daily for {days} days, weekly for {weeks} weeks"),
        }
    }

    pub fn short(&self) -> &'static str {
        match self {
            Retention::KeepAll => "Keep everything",
            Retention::Smart => "Smart (recommended)",
            Retention::Recent { .. } => "Recent only",
        }
    }

    /// Parse `all`, `smart`, `recent`, `recent:30d:12w`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        match s.as_str() {
            "all" | "keep-all" | "everything" => return Some(Retention::KeepAll),
            "smart" => return Some(Retention::Smart),
            "recent" => return Some(Retention::Recent { days: 30, weeks: 12 }),
            _ => {}
        }
        let rest = s.strip_prefix("recent:")?;
        let (d, w) = rest.split_once(':')?;
        let days: u32 = d.trim_end_matches('d').parse().ok()?;
        let weeks: u32 = w.trim_end_matches('w').parse().ok()?;
        (days >= 1 && days <= 3650 && weeks <= 520).then_some(Retention::Recent { days, weeks })
    }
}

/// Whether two destinations are one folder, however they are written (a link, a slash at the end).
pub(crate) fn same_place(a: &str, b: &str) -> bool {
    let real = |p: &str| Path::new(p).canonicalize().unwrap_or_else(|_| PathBuf::from(p));
    a == b || real(a) == real(b)
}

/// Folders and files that tools re-create on demand. Only names that are
/// unmistakable are listed: generic names such as `build` or `dist` are left
/// alone because they can hold real work.
pub const BUILD_FILE_GLOBS: &[&str] = &[
    "**/node_modules",
    "**/bower_components",
    "**/.next",
    "**/.nuxt",
    "**/.svelte-kit",
    "**/.angular",
    "**/.turbo",
    "**/.parcel-cache",
    "**/.vite",
    "**/__pycache__",
    "**/*.pyc",
    "**/.venv",
    // Not the whole folder: a person may have named one of their own so.
    "**/venv/lib/python3*",
    "**/venv/Lib/site-packages",
    "**/.tox",
    "**/.pytest_cache",
    "**/.mypy_cache",
    "**/.ruff_cache",
    "**/.gradle",
    "**/Library/Developer/Xcode/DerivedData",
    "**/Pods/Pods.xcodeproj",
    "**/Pods/Target Support Files",
    "**/.terraform",
    "**/.cache",
    "**/.DS_Store",
    "**/Thumbs.db",
    "**/*.tmp",
];

/// Folders holding this marker file declare themselves a cache (Rust's
/// `target` folder does, as do many other tools), so they are skipped too.
pub const CACHE_MARKER: &str = "CACHEDIR.TAG";

fn default_retries() -> u32 {
    8
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanState {
    pub last_success_unix: Option<i64>,
    pub last_attempt_unix: Option<i64>,
    pub last_error: Option<String>,
    pub last_snapshot: Option<String>,
    pub last_bytes_processed: Option<u64>,
    pub last_bytes_added: Option<u64>,
    pub last_files: Option<u64>,
    /// When a restore from this plan was last proven to work.
    pub last_verified_unix: Option<i64>,
    /// When GBackup last checked the backup by itself: all there, and a part read back.
    #[serde(default)]
    pub last_check_unix: Option<i64>,
    /// The last weekly check could not be made, and why.
    #[serde(default)]
    pub last_check_error: Option<String>,
    /// A check found stored data damaged or missing. Stays until everything has been read back and is intact.
    #[serde(default)]
    pub check_problem: Option<String>,
    /// When it was found, so a backup made since can be told from one made before.
    #[serde(default)]
    pub check_problem_unix: Option<i64>,
    /// When old points in time were last cleaned up and space reclaimed.
    #[serde(default)]
    pub last_cleanup_unix: Option<i64>,
    /// True when the fast-restore copy is missing the newest backup.
    #[serde(default)]
    pub fast_restore_behind: bool,
    /// Where the fast-restore copy was last updated, and what the folders held
    /// then, by the same sum that says how much room the next update needs.
    #[serde(default)]
    pub fast_restore_holds: Option<(PathBuf, u64)>,
    /// Set while a backup runs. Still set at the next start means it was cut short.
    #[serde(default)]
    pub in_progress: bool,
    /// An earlier run was cut short, and what it sent has not been picked up yet.
    #[serde(default)]
    pub unrecovered: bool,
    /// Files and folders the last backup could not read, and so does not hold.
    #[serde(default)]
    pub last_unreadable: u64,
    /// How many of those are not on the list of known system files (see
    /// `skipped::is_system`). None: a backup from before this was counted.
    #[serde(default)]
    pub last_unreadable_own: Option<u64>,
    /// How many files the backup held before the last one came out with far
    /// fewer (an emptied folder, a disk that was not there). Set until the
    /// files are back, or the person says that it is right.
    #[serde(default)]
    pub files_before: Option<u64>,
    /// The last run stopped because the destination went away (left the
    /// network, drive unplugged). It carries on as soon as it is back.
    #[serde(default)]
    pub waiting_for_destination: bool,
    /// The person stopped this backup. The schedule leaves it alone, across
    /// restarts too, until they start it again themselves.
    #[serde(default)]
    pub stopped_by_person: bool,
}

/// How a backup is doing, as every front end shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// A check found damaged or missing data.
    Damaged,
    NeedsAttention,
    NeverBackedUp,
    GettingOld,
    /// The last backup holds far fewer files than the one before.
    FarFewerFiles,
    /// The folders were empty.
    Empty,
    SomeSkipped,
    Protected,
}

impl PlanState {
    /// Before 0.7.19 a check that lost its connection (a laptop that slept) put
    /// every piece it could not read down as damage. A record of that kind, and
    /// of nothing else, is no finding: the check did not finish. The weekly
    /// check then looks again by itself.
    fn drop_false_alarm(&mut self) {
        let unread = |piece: &str| piece.starts_with(crate::engine::UNREAD) && piece.contains("the backend");
        // Since then the time is noted with every finding, and each unread piece is read again first.
        if self.check_problem_unix.is_none() && self.check_problem.as_ref().is_some_and(|p| p.split("; ").all(unread)) {
            self.check_problem = None;
            self.last_check_error = Some("the check could not finish, because the backup's drive or the connection went away. Nothing was found damaged".into());
        }
    }

    pub fn health(&self, now: i64) -> Health {
        match (&self.last_error, self.last_success_unix) {
            _ if self.check_problem.is_some() => Health::Damaged,
            (Some(_), _) => Health::NeedsAttention,
            (None, None) => Health::NeverBackedUp,
            // (Dated in the future: made with a wrong clock, so nobody knows how old it is.)
            (None, Some(t)) if now - t > 3 * 86_400 || t > now + 3600 => Health::GettingOld,
            _ if self.files_before.is_some() => Health::FarFewerFiles,
            _ if self.last_files == Some(0) => Health::Empty,
            // Known system files are no cause for alarm, whatever their number. Anything else is, if only one.
            _ if self.own_files_skipped() => Health::SomeSkipped,
            _ => Health::Protected,
        }
    }

    /// Something of the person's own may be missing from the last backup. Only
    /// what is known to be the system's is left out; what is not known counts.
    pub fn own_files_skipped(&self) -> bool {
        self.last_unreadable_own.unwrap_or(self.last_unreadable) > 0
    }
}

/// App-wide preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Show GBackup (and the running percentage) in the menu bar / system tray.
    #[serde(default = "default_true")]
    pub menu_bar_icon: bool,
    /// Show the running percentage on the Dock / taskbar icon.
    #[serde(default = "default_true")]
    pub dock_progress: bool,
    /// Show a system notification when an automatic backup fails or goes overdue.
    #[serde(default = "default_true")]
    pub notify_on_problems: bool,
    /// Interface language code ("de", "ja"…). Empty means "same as this computer".
    #[serde(default)]
    pub language: String,
    /// Show the Donate link. People can hide it.
    #[serde(default = "default_true")]
    pub show_donate: bool,
    /// Automatic backups wait for power when the battery is low.
    #[serde(default = "default_true")]
    pub wait_on_low_battery: bool,
    /// Keep the computer from sleeping while a backup runs and it is plugged in.
    #[serde(default)]
    pub keep_awake: bool,
    /// Check each scheduled backup once a week, after a backup.
    #[serde(default = "default_true")]
    pub auto_check: bool,
    /// Send a short report to the team when something goes wrong.
    #[serde(default = "default_true")]
    pub problem_reports: bool,
    /// Look for a newer GBackup when the app opens.
    #[serde(default = "default_true")]
    pub check_updates: bool,
    /// Fetch and install a newer version in the background.
    #[serde(default = "default_true")]
    pub auto_update: bool,
    /// The system's daily look whether backups still happen. None: not asked yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_check: Option<bool>,
    /// The person has been told about problem reports. Nothing is sent before.
    #[serde(default)]
    pub reports_notice_seen: bool,
    /// The person does not want GBackup to start at login, so the page no longer offers it.
    #[serde(default)]
    pub no_login_start: bool,
    /// The person chose to back up without Full Disk Access (macOS), so
    /// scheduled backups no longer stop to ask. One started by hand still does.
    #[serde(default)]
    pub without_full_access: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { menu_bar_icon: true, dock_progress: true, notify_on_problems: true, language: String::new(), show_donate: true, wait_on_low_battery: true, keep_awake: false, auto_check: true, problem_reports: true, check_updates: true, auto_update: true, daily_check: None, reports_notice_seen: false, no_login_start: false, without_full_access: false }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default, rename = "plan")]
    pub plans: Vec<Plan>,
    #[serde(skip)]
    dir: PathBuf,
    /// As read from the disk, so `save` can tell what was changed here.
    #[serde(skip)]
    read: (Settings, Vec<Plan>),
}

/// Folder holding config and state. `GBACKUP_HOME` overrides the platform default.
pub fn home_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("GBACKUP_HOME") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    directories::ProjectDirs::from("io", "gworkshop", "gbackup")
        .map(|d| d.config_dir().to_path_buf())
        .ok_or_else(|| Error::Config("could not find a home folder for settings".into()))
}

impl Config {
    pub fn load() -> Result<Self> {
        Self::load_from(&home_dir()?)
    }

    pub fn load_from(dir: &Path) -> Result<Self> {
        let file = dir.join("config.toml");
        let mut config: Config = if file.exists() {
            let text = std::fs::read_to_string(&file)?;
            // GBackup never writes an empty one: that is a damaged file, not "no backups yet".
            if text.trim_matches(|c: char| c.is_whitespace() || c == '\0').is_empty() {
                return Err(Error::Config(format!("{} is empty: it was damaged", file.display())));
            }
            toml::from_str(&text).map_err(|e| Error::Config(format!("{}: {e}", file.display())))?
        } else {
            Config::default()
        };
        config.dir = dir.to_path_buf();
        config.read = (config.settings.clone(), config.plans.clone());
        config.plans.iter().for_each(|p| crate::logfile::hide(&p.destination));
        Ok(config)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Write down what was changed here since it was read. The window, the
    /// command line and the schedule are programs of their own: what another
    /// one saved meanwhile stays, and is taken over into this copy.
    pub fn save(&mut self) -> Result<()> {
        if self.dir.as_os_str().is_empty() {
            return Err(Error::Config("the settings were not read, so they are not written".into()));
        }
        private_dir(&self.dir)?;
        let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.dir.join("config.lock"))?;
        // (Some network homes know no locks: then as well as it goes.)
        let _ = fs4::fs_std::FileExt::lock_exclusive(&lock);
        if self.dir.join("config.toml").exists() {
            let disk = Self::load_from(&self.dir)?;
            self.settings = merged(&self.read.0, &self.settings, &disk.settings)?;
            self.plans = self.plans_onto(disk.plans)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| Error::Config(e.to_string()))?;
        write_atomic(&self.dir.join("config.toml"), text.as_bytes())?;
        self.read = (self.settings.clone(), self.plans.clone());
        Ok(())
    }

    /// The plans on the disk with this copy's changes made to them.
    fn plans_onto(&self, mut disk: Vec<Plan>) -> Result<Vec<Plan>> {
        let named = |plans: &[Plan], name: &str| plans.iter().position(|p| p.name == name);
        disk.retain(|p| named(&self.read.1, &p.name).is_none() || named(&self.plans, &p.name).is_some());
        for mine in &self.plans {
            match (named(&self.read.1, &mine.name).map(|i| &self.read.1[i]), named(&disk, &mine.name)) {
                (Some(before), Some(at)) => disk[at] = merged(before, mine, &disk[at])?,
                // Taken off the list by another program: only a change made to it here has nowhere to go.
                (Some(before), None) if table(before)? == table(mine)? => {}
                (Some(_), None) => return Err(Error::PlanNotFound(mine.name.clone())),
                (None, _) => match disk.iter().find(|p| p.name.eq_ignore_ascii_case(&mine.name)) {
                    Some(taken) => return Err(Error::PlanExists(taken.name.clone())),
                    None => disk.push(mine.clone()),
                },
            }
        }
        Ok(disk)
    }

    pub fn plan(&self, name: &str) -> Result<&Plan> {
        self.plans
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| Error::PlanNotFound(name.to_string()))
    }

    pub fn plan_mut(&mut self, name: &str) -> Result<&mut Plan> {
        self.plans
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or_else(|| Error::PlanNotFound(name.to_string()))
    }

    /// Whether a backup may be called this. `Docs` beside `docs` may not: most
    /// Mac and Windows disks take them for one name, so the two would share
    /// one record. `mine` is the name of the backup that asks, for a rename.
    pub fn name_is_free(&self, name: &str, mine: Option<&str>) -> Result<()> {
        validate_name(name)?;
        match self.plans.iter().find(|p| p.name.eq_ignore_ascii_case(name) && Some(p.name.as_str()) != mine) {
            Some(taken) => Err(Error::PlanExists(taken.name.clone())),
            None => Ok(()),
        }
    }

    pub fn add_plan(&mut self, plan: Plan) -> Result<()> {
        crate::logfile::hide(&plan.destination);
        validate_name(&plan.name)?;
        self.name_is_free(&plan.name, None)?;
        if plan.sources.is_empty() {
            return Err(Error::Invalid("a plan needs at least one folder to back up".into()));
        }
        // A renamed backup keeps the mark its points in time were made with. Two with
        // one mark in one folder would thin out, and restore, each other's.
        if let Some(other) = self.plans.iter().find(|p| p.shares_points_with(&plan)) {
            return Err(Error::Invalid(format!("\"{}\" was called that before and keeps its points in time in the same folder. Choose another name or another folder", other.name)));
        }
        self.plans.push(plan);
        Ok(())
    }

    /// Give a backup another name. Its settings, its record of past runs and
    /// its points in time all stay with it. The password is moved by the caller.
    pub fn rename_plan(&mut self, old: &str, new: &str) -> Result<()> {
        if old == new {
            return Ok(());
        }
        self.name_is_free(new, Some(old))?;
        let (from, to) = (self.state_file(old), self.state_file(new));
        let plan = self.plan_mut(old)?;
        if plan.snapshot_tag.is_none() {
            plan.snapshot_tag = Some(old.to_string());
        }
        plan.name = new.to_string();
        if from.exists() {
            std::fs::rename(from, to)?;
        }
        let skipped = |name: &str| self.dir.join("state").join(format!("{name}.skipped.json"));
        let _ = std::fs::rename(skipped(old), skipped(new));
        Ok(())
    }

    pub fn remove_plan(&mut self, name: &str) -> Result<Plan> {
        let idx = self
            .plans
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| Error::PlanNotFound(name.to_string()))?;
        let _ = std::fs::remove_file(self.state_file(name));
        let _ = std::fs::remove_file(self.dir.join("state").join(format!("{name}.skipped.json")));
        Ok(self.plans.remove(idx))
    }

    fn state_file(&self, plan: &str) -> PathBuf {
        self.dir.join("state").join(format!("{plan}.json"))
    }

    pub fn state(&self, plan: &str) -> PlanState {
        let mut state: PlanState = std::fs::read_to_string(self.state_file(plan)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        state.drop_false_alarm();
        // Said wherever a backup is shown or started, until a real place is chosen.
        if self.plans.iter().any(|p| p.name == plan && p.misplaced()) {
            state.last_error = Some(MISPLACED.into());
        }
        state
    }



    pub fn save_state(&self, plan: &str, state: &PlanState) -> Result<()> {
        let file = self.state_file(plan);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_vec_pretty(state).map_err(|e| Error::Config(e.to_string()))?;
        write_atomic(&file, &text)
    }
}

fn table<T: Serialize>(value: &T) -> Result<toml::Table> {
    toml::Table::try_from(value).map_err(|e| Error::Config(e.to_string()))
}

/// `disk` with every field that differs between `before` and `mine` taken from `mine`.
fn merged<T: Serialize + serde::de::DeserializeOwned>(before: &T, mine: &T, disk: &T) -> Result<T> {
    let (before, mine, mut disk) = (table(before)?, table(mine)?, table(disk)?);
    for key in before.keys().chain(mine.keys()).filter(|k| before.get(*k) != mine.get(*k)) {
        match mine.get(key) {
            Some(value) => disk.insert(key.clone(), value.clone()),
            None => disk.remove(key),
        };
    }
    disk.try_into().map_err(|e: toml::de::Error| Error::Config(e.to_string()))
}

fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(
            "plan names use letters, numbers, dashes and underscores only".into(),
        ))
    }
}

/// Make the settings folder if it is not there. The log and the list of
/// skipped files in it name the person's files: a new one is for their eyes only.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write to a temp file then rename, so a crash never leaves a half-written file.
fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write;
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // A temporary name for this one write, so two programs, or a job and the window
    // of one, saving at the same moment cannot take each other's file; flushed to the disk
    // before it replaces the real one, so a power cut leaves the old file whole.
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    {
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600); // settings can hold storage sign-in details: the person's eyes only
        }
        let mut file = options.open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_and_the_window_can_save_at_the_same_moment() {
        let dir = std::env::temp_dir().join(format!("gbackup-both-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.json");
        std::thread::scope(|s| {
            for n in 0..4u8 {
                let file = &file;
                s.spawn(move || {
                    for _ in 0..25 {
                        // (Windows may refuse to replace a file in the middle of being replaced: `rename` says so.)
                        match write_atomic(file, &[b'0' + n; 64]) {
                            Err(Error::Io(e)) if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied => {}
                            other => other.unwrap(),
                        }
                    }
                });
            }
        });
        let kept = std::fs::read(&file).unwrap();
        assert!(kept.len() == 64 && kept.iter().all(|b| *b == kept[0]), "two saves were mixed: {kept:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "a temporary file was left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_programs_changing_the_settings_keep_each_others_changes() {
        let dir = std::env::temp_dir().join(format!("gbackup-two-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plan = |name: &str| toml::from_str::<Plan>(&format!("name = {name:?}\nsources = [\"/a\"]\ndestination = \"/b\"")).unwrap();
        let read = || Config::load_from(&dir).unwrap();
        let mut first = read();
        first.add_plan(plan("a")).unwrap();
        first.add_plan(plan("gone")).unwrap();
        first.save().unwrap();
        // All read at the same moment, saved one after the other.
        let (mut window, mut command, mut schedule, mut late) = (read(), read(), read(), read());
        window.add_plan(plan("b")).unwrap();
        window.settings.language = "de".into();
        window.save().unwrap();
        command.plan_mut("a").unwrap().schedule = crate::schedule::Schedule::Every { hours: 1 };
        command.settings.keep_awake = true;
        command.remove_plan("gone").unwrap();
        command.save().unwrap();
        schedule.plan_mut("a").unwrap().share = Some("smb://nas/B".into());
        schedule.save().unwrap();
        schedule.save().unwrap();
        let now = read();
        assert_eq!(now.plans.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(now.plans[0].schedule == crate::schedule::Schedule::Every { hours: 1 } && now.plans[0].share.is_some());
        assert!(now.settings.language == "de" && now.settings.keep_awake);
        assert_eq!(schedule.plans.len(), 2, "what others saved is taken over");
        // A name taken meanwhile is refused; a change to a plan that is gone is not lost without a word.
        late.add_plan(plan("B")).unwrap();
        assert!(matches!(late.save(), Err(Error::PlanExists(n)) if n == "b"));
        late.remove_plan("B").unwrap();
        late.plan_mut("gone").unwrap().retries = 1;
        assert!(matches!(late.save(), Err(Error::PlanNotFound(_))));
        // Many at once.
        std::thread::scope(|s| {
            for n in 0..8 {
                let (read, plan) = (&read, &plan);
                s.spawn(move || {
                    let mut c = read();
                    c.add_plan(plan(&format!("n{n}"))).unwrap();
                    c.save().unwrap();
                });
            }
        });
        assert_eq!(read().plans.len(), 10);
        // An emptied file is damage, not "no backups yet".
        std::fs::write(dir.join("config.toml"), "").unwrap();
        assert!(Config::load_from(&dir).is_err() && first.save().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_backup_kept_in_a_folder_named_like_an_address_is_never_called_good() {
        let dir = std::env::temp_dir().join(format!("gbackup-misplaced-{}", std::process::id()));
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let mut config = Config::load_from(&dir).unwrap();
        let good = PlanState { last_success_unix: Some(1000), last_unreadable_own: Some(0), ..Default::default() };
        for (n, (place, wrong)) in [("smb://nas/Backups".to_string(), true), ("nas/Backups".into(), true), (format!("{root}home/sam/smb:/nas/Backups"), true), (format!("{root}mnt/nas/Backups"), false), ("rest:https://nas/repo".into(), false), ("rclone:nas:Backups".into(), false)].into_iter().enumerate() {
            let name = format!("p{n}");
            config.plans.push(toml::from_str(&format!("name = {name:?}\nsources = []\ndestination = {place:?}")).unwrap());
            config.save_state(&name, &good).unwrap();
            assert_eq!(config.state(&name).health(1000) == Health::NeedsAttention, wrong, "{place}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lost_connection_noted_as_damage_is_no_alarm() {
        let lost = "error reading pack 0819397b : `rustic_core` experienced an error related to `the backend`.\n\nMessage:\nFailed to open the file";
        let after = |problem: &str, when: Option<i64>| {
            let mut s = PlanState { check_problem: Some(problem.into()), check_problem_unix: when, last_success_unix: Some(1000), last_unreadable_own: Some(0), ..Default::default() };
            s.drop_false_alarm();
            s
        };
        let s = after(&format!("{lost}; {lost}"), None);
        assert!(s.check_problem.is_none() && s.last_check_error.is_some() && s.health(1000) == Health::Protected);
        // Anything else found with it, or found by a version that reads twice, stays.
        assert_eq!(after(&format!("{lost}; pack 12 is missing"), None).health(1000), Health::Damaged);
        assert_eq!(after("error reading pack 0819397b : the data does not match its checksum", None).health(1000), Health::Damaged);
        assert_eq!(after(lost, Some(900)).health(1000), Health::Damaged);
    }

    #[test]
    fn a_folder_is_added_once_and_never_inside_another() {
        let root = std::env::temp_dir().join(format!("gbackup-add-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/docs/letters", "home/photos", "other"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let mut plan: Plan = toml::from_str(&format!("name = \"a\"\nsources = [{:?}]\ndestination = \"/nowhere\"", root.join("home/docs").display().to_string())).unwrap();
        assert!(plan.add_source(&root.join("other")));
        assert!(!plan.add_source(&root.join("other")), "added twice");
        assert!(!plan.add_source(&root.join("home/docs/letters")), "a folder inside one that is protected");
        assert!(plan.add_source(&root.join("home/photos")));
        // The folder above two that are protected takes their place.
        assert!(plan.add_source(&root.join("home")));
        assert_eq!(plan.sources, [root.join("other"), root.join("home")]);
        // One that is gone from the disk can be taken out; the last one never.
        std::fs::remove_dir_all(root.join("other")).unwrap();
        assert!(plan.remove_source(&root.join("other")) && !plan.remove_source(&root.join("other")));
        assert!(!plan.remove_source(&root.join("home")), "a backup of nothing");
        let _ = std::fs::remove_dir_all(&root);
    }
}
