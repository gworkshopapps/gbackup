//! Backup, restore and verification, on top of the restic repository format.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustic_backend::BackendOptions;
use rustic_core::repofile::{Node, SnapshotFile};
use rustic_core::{
    TreeId,
    BackupOptions, CheckOptions, ReadSubsetOption, ConfigOptions, Credentials, Excludes, KeyOptions,
    LocalDestination, LocalSourceFilterOptions, LsOptions, OpenStatus, PathList, Repository, RepositoryOptions,
    KeepOptions, PruneOptions, RepairIndexOptions, RestoreOptions, RusticError, RusticResult, SnapshotOptions,
};
use serde::Serialize;

use crate::config::{Config, Plan, Retention};
use crate::error::{Error, Result};
use crate::progress::{Bars, Event, EventSink};
use crate::{secrets, space};

/// Give a backup another name. Nothing at the destination changes: the
/// points in time stay filed under the first name, which the plan remembers.
/// The recovery password moves to the new name in the keychain.
pub fn rename_plan(config: &mut Config, old: &str, new: &str) -> Result<()> {
    if old == new {
        return Ok(());
    }
    // Before the keychain is touched: the name of another backup would have that one's password written over.
    config.name_is_free(new, Some(old))?;
    let _lock = plan_lock(config, old)?;
    // Copy the password first: a rename must never leave a backup without one.
    let moved = match secrets::keychain_password(old) {
        Ok(p) => {
            secrets::set_password(new, &p)?;
            Some(p)
        }
        // None kept there (it comes from the environment): nothing to move.
        Err(Error::NoPassword(_)) => None,
        // A keychain that is locked or says no: renaming now would leave the password behind.
        Err(e) => return Err(e),
    };
    if let Err(e) = config.rename_plan(old, new).and_then(|()| config.save()) {
        if moved.is_some() {
            let _ = secrets::delete_password(new);
        }
        return Err(e);
    }
    if let Some(p) = moved {
        let _ = secrets::delete_password(old);
        // Where the keychain takes `docs` and `Docs` for one name, that was the new one.
        if secrets::keychain_password(new).is_err() {
            secrets::set_password(new, &p)?;
        }
    }
    let _ = std::fs::remove_file(config.dir().join("state").join(format!("{old}.lock")));
    Ok(())
}

/// Tag put on every snapshot so a plan only ever sees its own backups.
fn plan_tag(plan: &str) -> String {
    format!("gbackup:{plan}")
}

/// Tag shared by the destination snapshot and the fast-restore snapshot of one
/// run, so the two copies of the same point in time can be matched up.
const RUN_PREFIX: &str = "gbackup-run:";

fn run_tag_of(snap: &SnapshotFile) -> Option<String> {
    snap.tags.iter().find(|t| t.starts_with(RUN_PREFIX)).cloned()
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

pub(crate) fn engine_err(e: Box<RusticError>) -> Error {
    if e.is_incorrect_password() {
        return Error::Invalid("wrong password for this backup".into());
    }
    let long = e.display_log();
    match plain_words(&long) {
        Some(plain) => {
            // The engine's own long words are for the log.
            crate::logfile::write(&format!("engine: {long}"));
            Error::Invalid(plain)
        }
        None => Error::Engine(long),
    }
}

const NOT_READABLE: &str = "Failed to read";
const CONFIG_GONE: &str = "the file \"config\" is missing";
const AWAY: &str = "the backup's drive or network folder is not connected, or another drive is in its place";

/// What a person can do something about, in words that say what that is.
fn plain_words(engine: &str) -> Option<String> {
    let text = engine.to_lowercase();
    let has = |k: &[&str]| k.iter().any(|k| text.contains(k));
    // The path the engine names between backticks, when it names one.
    let place = engine.split('`').nth(1).filter(|p| Path::new(p).is_absolute()).map(|p| format!(" ({p})")).unwrap_or_default();
    if has(&["no space left", "(os error 112)", "storagefull", "disk quota exceeded"]) {
        Some(format!("no space left on the drive that is written to{place}. Make room on it, then try again"))
    } else if has(&["read-only file system"]) {
        Some(format!("that drive can only be read, not written to{place}: read-only file system"))
    } else if has(&["no repository config file found"]) {
        // The drive is away or another one has its place; or only this one file is gone.
        let folder = engine.split('`').nth(1).map(|p| Path::new(p.trim_start_matches("local:")));
        Some(if folder.is_some_and(|f| f.join("keys").is_dir() && f.join("data").is_dir() && matches!(f.join("config").try_exists(), Ok(false))) {
            // (Looked at again: a share may have come back that moment.)
            "the file \"config\" is missing from the backup's folder, and without it the backup cannot be opened. Delete nothing there. Look for that file in the trash or in another copy of the folder, and make a new backup in a new folder meanwhile".into()
        } else {
            format!("{AWAY}. Connect it, then try again")
        })
    } else if has(&["no snapshots found"]) {
        Some("this backup has no points in time yet; run a backup first".into())
    } else {
        None
    }
}

/// Errors that will not get better by waiting and trying again.
/// Failures that trying again cannot fix. Everything else (a dropped
/// connection, a share that went away) is retried.
fn is_permanent(e: &Error) -> bool {
    // It can come back at any moment.
    if matches!(e, Error::Invalid(why) if why.starts_with(AWAY)) {
        return false;
    }
    if matches!(e, Error::Invalid(_) | Error::NoPassword(_) | Error::Keychain(_) | Error::NotEnoughSpace { .. } | Error::Busy(_) | Error::Stopped) {
        return true;
    }
    let text = e.to_string().to_lowercase();
    ["cryptographic", "wrong password", "no space left", "disk full", "permission denied", "access is denied", "read-only file system", "operation not permitted"]
        .iter()
        .any(|k| text.contains(k))
}

/// A backup as it is stored, also where it is damaged.
pub(crate) fn stored(
    location: &str,
    options: &BTreeMap<String, String>,
) -> Result<rustic_core::RepositoryBackends> {
    let mut opts = BackendOptions::default().repository(location);
    opts.options = options.clone();
    let backends = opts.to_backends().map_err(engine_err)?;
    // Counted, so the front end can show what is going out and what has arrived.
    // A plain folder (a drive, a network share) is also written by GBackup
    // itself, which is far faster on a share than the engine's own way.
    let folder = (options.is_empty()).then(|| local_parent(location).map(Path::to_path_buf)).flatten();
    let counted = |b: Arc<dyn rustic_core::WriteBackend>, folder: Option<std::path::PathBuf>| {
        Arc::new(crate::upload::Counted::new(b, folder)) as Arc<dyn rustic_core::WriteBackend>
    };
    Ok(rustic_core::RepositoryBackends::new(counted(backends.repository(), folder), backends.repo_hot().map(|b| counted(b, None))))
}

/// A backup as it is worked with: see [`crate::mend`].
fn open_backends(config_dir: &Path, location: &str, options: &BTreeMap<String, String>) -> Result<rustic_core::RepositoryBackends> {
    let there = stored(location, options)?;
    Ok(rustic_core::RepositoryBackends::new(crate::mend::seen_through(config_dir, location, there.repository()), there.repo_hot()))
}

const CANNOT_DECRYPT: &str = "aead::Error";

fn repo_options(config_dir: &Path) -> RepositoryOptions {
    RepositoryOptions::default().cache_dir(config_dir.join("cache"))
}

fn open(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<Repository<OpenStatus>> {
    let backends = open_backends(config_dir, location, options)?;
    Repository::new_with_progress(&repo_options(config_dir), &backends, Bars(sink.clone()))
        .map_err(engine_err)?
        .open(&Credentials::Password(password.to_string()))
        .map_err(engine_err)
}

/// Open a backup and read its lists, to take files out of it.
fn open_indexed(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>) -> Result<Repository<rustic_core::IndexedFullStatus>> {
    crate::mend::looking_around_damage(config_dir, location, options, password, sink, || open(config_dir, location, options, password, sink)?.to_indexed().map_err(engine_err))
}

/// Every point in time kept there, whoever made it.
fn all_points(config_dir: &Path, location: &str, options: &BTreeMap<String, String>, password: &str, sink: &Arc<dyn EventSink>) -> Result<Vec<SnapshotFile>> {
    crate::mend::looking_around_damage(config_dir, location, options, password, sink, || open(config_dir, location, options, password, sink)?.get_all_snapshots().map_err(engine_err))
}

fn exists(config_dir: &Path, location: &str, options: &BTreeMap<String, String>) -> Result<bool> {
    let backends = open_backends(config_dir, location, options)?;
    let repo = Repository::new(&repo_options(config_dir), &backends).map_err(engine_err)?;
    Ok(repo.config_id().map_err(engine_err)?.is_some())
}

fn init_one(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
) -> Result<()> {
    // A backup is only ever made in a folder of its own: a new one, an empty
    // one, or one that already holds a backup. Never in among other files,
    // where turning the backup off later could take those files with it.
    if local_parent(location).is_some() {
        let folder = Path::new(location);
        if folder.is_dir() && !folder_is_empty(folder) && !holds_only_a_backup(folder) {
            return Err(Error::Invalid(format!(
                "{} already has other files in it. Choose a new or empty folder for the backup, for example a folder inside it",
                folder.display()
            )));
        }
    }
    if exists(config_dir, location, options)? {
        // Already a repository: just prove the password opens it.
        let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
        open(config_dir, location, options, password, &sink)?;
        return Ok(());
    }
    let backends = open_backends(config_dir, location, options)?;
    Repository::new(&repo_options(config_dir), &backends)
        .map_err(engine_err)?
        .init(
            &Credentials::Password(password.to_string()),
            &KeyOptions::default(),
            &ConfigOptions::default(),
        )
        .map_err(engine_err)?;
    Ok(())
}

fn folder_is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut d| !d.any(|e| e.is_ok_and(|e| e.file_name() != ".DS_Store")))
}

/// True when `folder` holds a backup and nothing else: only then is it safe
/// to delete as a whole.
pub fn holds_only_a_backup(folder: &Path) -> bool {
    const PARTS: [&str; 7] = ["config", "data", "index", "keys", "snapshots", "locks", ".DS_Store"];
    folder.join("config").is_file()
        && folder.join("data").is_dir()
        && std::fs::read_dir(folder).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| e.file_name().to_str().is_some_and(|n| PARTS.contains(&n)))))
}

/// True when another backup in `config` is kept in `folder` too.
pub fn shared_with_another(config: &Config, name: &str, folder: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let folder = real(folder);
    config.plans.iter().filter(|p| p.name != name).any(|p| {
        local_parent(&p.destination).into_iter().chain(p.fast_restore.as_deref()).any(|other| real(other) == folder)
    })
}

/// Delete the folder a removed plan was backed up to. Refused when it holds
/// anything else: other files, or points in time of another backup (one made
/// by another computer, too). `config` no longer has the plan.
pub fn delete_backup(config: &Config, plan: &Plan, folder: &Path, password: Option<&str>) -> Result<()> {
    let refuse = |what: &str| Err(Error::Invalid(format!("{} was not deleted: {what}", folder.display())));
    if !holds_only_a_backup(folder) {
        return refuse("it cannot be reached or holds other files too");
    }
    if shared_with_another(config, &plan.name, folder) {
        return refuse("another backup is kept there too");
    }
    // Without the password nobody can tell whose points in time these are.
    let Some(password) = password else { return refuse("its password is not on this computer, so GBackup cannot look whether another backup is kept there too") };
    let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
    let tag = plan_tag(plan.tag_name());
    let snaps = open(config.dir(), &path_str(folder)?, &BTreeMap::new(), password, &sink)?.get_all_snapshots().map_err(engine_err)?;
    if snaps.is_empty() && config.state(&plan.name).last_success_unix.is_some() {
        return refuse("its points in time cannot be seen right now, so GBackup cannot tell whose they are");
    }
    if snaps.iter().any(|s| !s.tags.contains(&tag)) {
        return refuse("another backup is kept there too");
    }
    // Two computers may each have a backup of the same name there.
    let here = computer(&SnapshotOptions::default().to_snapshot().map_err(engine_err)?.hostname);
    if let Some(other) = snaps.iter().find(|s| computer(&s.hostname) != here) {
        return refuse(&format!("it also holds points in time of another computer ({})", other.hostname));
    }
    Ok(std::fs::remove_dir_all(folder)?)
}

/// A computer's name without the network it is on (`mac.local`, `mac.lan`).
fn computer(hostname: &str) -> String {
    hostname.split('.').next().unwrap_or_default().to_lowercase()
}

/// A fast-restore copy has a folder of its own: never the one a backup is
/// kept in, where switching the copy off would delete that backup.
pub fn fast_restore_place(config: &Config, plan: &Plan, folder: &Path) -> Result<()> {
    if config.plans.iter().filter(|p| p.name != plan.name).filter_map(|p| p.fast_restore.as_deref()).any(|other| other == folder) {
        return Err(Error::Invalid(format!("{} already holds the fast-restore copy of another backup. Choose another folder", folder.display())));
    }
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if config.plans.iter().chain([plan]).filter_map(|p| local_parent(&p.destination)).any(|d| real(d) == real(folder)) {
        return Err(Error::Invalid(format!("{} already holds a backup. Choose another folder for the fast-restore copy", folder.display())));
    }
    Ok(())
}

/// Delete the fast-restore copy a plan kept in `folder`, and only that.
pub fn delete_fast_restore(config: &Config, plan: &Plan, folder: &Path) -> Result<()> {
    fast_restore_place(config, plan, folder)?;
    delete_backup(config, plan, folder, Some(&secrets::get_password(&plan.name)?))
}

/// Create the destination (and the fast-restore copy, if the plan has one).
/// Safe to call again: an existing repository is reused, never wiped.
/// The network share a plan's destination lives on, if it is on one.
pub fn share_of(plan: &Plan) -> Option<String> {
    local_parent(&plan.destination).and_then(crate::share::address_for)
}

/// Record the share each plan lives on, while it is connected. A share
/// reached by another address than the ones already known (at home one day,
/// over a VPN the next) has that address added, so either road reconnects it
/// later. Returns true when anything was learned.
pub fn note_shares(config: &mut Config) -> Result<bool> {
    let seen = share_sightings(config);
    keep_sightings(config, &seen)
}

/// The share each connected plan sits on right now, as (plan, address).
/// This is the slow half of `note_shares`: a tired network can hold each
/// look for seconds, so a window does it away from its own thread.
pub fn share_sightings(config: &Config) -> Vec<(String, String)> {
    config
        .plans
        .iter()
        .filter(|plan| local_parent(&plan.destination).is_some() && destination_available(plan))
        .filter_map(|plan| share_of(plan).map(|address| (plan.name.clone(), address)))
        .collect()
}

/// The quick half of `note_shares`: write down the sightings that are new.
pub fn keep_sightings(config: &mut Config, seen: &[(String, String)]) -> Result<bool> {
    let mut changed = false;
    for (name, address) in seen {
        if let Ok(plan) = config.plan_mut(name) {
            changed |= plan.add_share_address(address);
        }
    }
    if changed {
        config.save()?;
    }
    Ok(changed)
}

/// How a plan's backup sits on its destination. `protected_now` is the size
/// of the folders as a backup running now has counted it, when there is one.
/// Looks at the destination, which is slow on a network share. Storage that
/// is not a folder (cloud), or a folder that is not connected, gives no
/// sizes, only what is expected.
pub fn destination_space(config: &Config, plan: &Plan, protected_now: Option<u64>) -> crate::space::DestinationSpace {
    let (used, free) = match local_parent(&plan.destination) {
        Some(folder) if destination_available(plan) => crate::space::measure_folder(folder),
        _ => (None, None),
    };
    plan_space(&config.state(&plan.name), used, free, protected_now)
}

/// `destination_space` for a quick answer: at most three seconds of looking.
/// The size of a backup on a network share is left out, because adding it up
/// means asking for every file, minutes on a slow line.
pub fn destination_space_quick(config: &Config, plan: &Plan) -> crate::space::DestinationSpace {
    let (tell, hear) = std::sync::mpsc::channel();
    let asked = plan.clone();
    std::thread::spawn(move || {
        let sizes = match local_parent(&asked.destination) {
            Some(folder) if destination_available(&asked) => {
                if asked.share.is_some() || share_of(&asked).is_some() {
                    (None, crate::space::free_space(folder).ok())
                } else {
                    crate::space::measure_folder(folder)
                }
            }
            _ => (None, None),
        };
        let _ = tell.send(sizes);
    });
    let (used, free) = hear.recv_timeout(Duration::from_secs(3)).unwrap_or_default();
    plan_space(&config.state(&plan.name), used, free, None)
}

/// Free space on a plan's destination right now, when it is a folder. One
/// quick question to the system, but a share that has gone can hold it.
pub fn destination_free(plan: &Plan) -> Option<u64> {
    local_parent(&plan.destination).and_then(|folder| crate::space::free_space(folder).ok())
}

/// `destination_space` for sizes already measured: no looking, so safe anywhere.
pub fn plan_space(state: &crate::config::PlanState, used: Option<u64>, free: Option<u64>, protected_now: Option<u64>) -> crate::space::DestinationSpace {
    let first = state.last_success_unix.is_none();
    crate::space::destination_space(used, free, protected_now.or(state.last_bytes_processed), first, state.last_bytes_added)
}

/// Try to bring a dropped share back by any of its addresses. True when the
/// destination is available afterwards.
pub fn reconnect(plan: &Plan) -> bool {
    let addresses = plan.share_addresses();
    if addresses.is_empty() {
        return false;
    }
    crate::share::reconnect_any(&addresses, local_parent(&plan.destination), &|| destination_available(plan));
    destination_available(plan)
}

/// Try one address of a backup's share. Takes up to half a minute.
pub fn try_share_address(plan: &Plan, address: &str) -> crate::home_road::Trial {
    use crate::home_road::Trial;
    match local_parent(&plan.destination) {
        Some(folder) if destination_available(plan) => crate::home_road::try_address(address, folder),
        _ => Trial::NotConnected,
    }
}

/// The home network's road to this backup, when the share is connected over a
/// VPN and its home address answers too.
fn home_road(plan: &Plan) -> Option<crate::home_road::HomeRoad> {
    let addresses = plan.share_addresses();
    if addresses.len() < 2 || !destination_available(plan) {
        return None;
    }
    crate::home_road::take(&addresses, local_parent(&plan.destination)?)
}

/// Where to find the backup: by the home road if there is one.
fn location(plan: &Plan, road: &Option<crate::home_road::HomeRoad>) -> Result<String> {
    road.as_ref().map_or(Ok(plan.destination.clone()), |r| path_str(&r.folder))
}

pub fn init_plan(config: &Config, plan: &Plan, password: &str) -> Result<()> {
    // The local copy comes first: refused after the destination was made, it
    // left a backup there whose password nobody had been shown.
    if let Some(local) = &plan.fast_restore {
        fast_restore_place(config, plan, local)?;
        init_fast_restore(config, local, password)?;
    }
    if let Some(parent) = local_parent(&plan.destination) {
        std::fs::create_dir_all(parent)?;
    }
    init_one(config.dir(), &plan.destination, &plan.destination_options, password)
}

pub fn init_fast_restore(config: &Config, local: &Path, password: &str) -> Result<()> {
    std::fs::create_dir_all(local)?;
    init_one(config.dir(), &path_str(local)?, &BTreeMap::new(), password)
}

/// Whether the destination can be reached right now. For a folder (external
/// drive, mounted network share) this means the folder is there; a drive that
/// is unplugged or a share that is not mounted is "not available". Remote
/// services are assumed reachable and left to the retry logic.
pub fn destination_available(plan: &Plan) -> bool {
    match local_parent(&plan.destination) {
        Some(path) => answers(&path.join("config")),
        None => true,
    }
}

/// `path.is_file()`, but never stuck: a network share whose machine has gone
/// (the laptop left the building) can hold a simple look for a minute or
/// more. Each look gets six seconds from the moment it starts, long enough
/// for a busy storage box; no answer in that time counts as "not there". A
/// look that is still stuck is not started a second time.
fn answers(file: &Path) -> bool {
    use std::sync::{Arc, Condvar, Mutex};
    type Look = Arc<(Mutex<Option<bool>>, Condvar)>;
    static LOOKS: Mutex<Vec<(PathBuf, std::time::Instant, Look)>> = Mutex::new(Vec::new());
    const PATIENCE: Duration = Duration::from_secs(6);

    let (started, look) = {
        let Ok(mut looks) = LOOKS.lock() else { return file.is_file() };
        match looks.iter().find(|(p, _, _)| p == file) {
            Some((_, started, look)) => (*started, look.clone()),
            None => {
                let look: Look = Arc::new((Mutex::new(None), Condvar::new()));
                let started = std::time::Instant::now();
                looks.push((file.to_path_buf(), started, look.clone()));
                let (asked, mine) = (file.to_path_buf(), look.clone());
                std::thread::spawn(move || {
                    let there = asked.is_file();
                    if let Ok(mut looks) = LOOKS.lock() {
                        looks.retain(|(p, _, _)| p != &asked);
                    }
                    if let Ok(mut answer) = mine.0.lock() {
                        *answer = Some(there);
                    }
                    mine.1.notify_all();
                });
                (started, look)
            }
        }
    };
    let left = PATIENCE.saturating_sub(started.elapsed());
    let Ok(answer) = look.0.lock() else { return false };
    let there = match look.1.wait_timeout_while(answer, left, |a| a.is_none()) {
        Ok((answer, _)) => answer.unwrap_or(false),
        Err(_) => false,
    };
    there
}

/// True when a folder destination already contains a backup repository.
pub fn destination_holds_backup(plan: &Plan) -> bool {
    local_parent(&plan.destination).is_some_and(|p| p.join("config").is_file())
}

/// Why a destination is no place for a backup. `smb://nas/Backups` would be
/// taken for a folder called `smb:` on this computer's own disk.
pub fn no_place(destination: &str) -> Option<String> {
    (local_parent(destination).is_some() && destination.contains("://"))
        .then(|| format!("{destination} is an address, not a folder. Connect the share first, then give the folder it appears as, such as /Volumes/Backups/laptop"))
}

/// For plain folder destinations, the folder that must exist first.
pub fn local_parent(destination: &str) -> Option<&Path> {
    let is_backend = ["opendal:", "rest:", "rclone:", "local:"]
        .iter()
        .any(|p| destination.starts_with(p));
    (!is_backend).then(|| Path::new(destination))
}

fn path_str(p: &Path) -> Result<String> {
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::Invalid(format!("path is not valid text: {}", p.display())))
}

#[derive(Debug, Clone, Serialize)]
pub struct CopyReport {
    pub snapshot: String,
    pub files: u64,
    pub bytes_processed: u64,
    /// New data actually written after deduplication and compression.
    pub bytes_added: u64,
    pub seconds: f64,
    /// Files and folders that could not be read (no permission, locked by
    /// another program, only in the cloud) and so are NOT in this backup.
    pub unreadable: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    pub plan: String,
    /// The main (usually off-site) backup.
    pub destination: CopyReport,
    /// The local fast-restore copy, when the plan keeps one and it succeeded.
    pub fast_restore: Option<CopyReport>,
    /// Why the fast-restore copy was skipped or failed, if it was.
    pub fast_restore_problem: Option<String>,
    /// How many times the connection had to be retried.
    pub retries_used: u32,
    /// What the keep rule removed after this backup, if anything.
    pub cleanup: Option<CleanupReport>,
}

/// Everything a backup leaves out, as the engine wants it.
pub fn left_out(plan: &Plan, config_dir: &Path) -> Excludes {
    // The engine's glob list is an allow-list unless a pattern starts with `!`,
    // so plan excludes are passed as negated patterns.
    let presets = if plan.skip_build_files { crate::config::BUILD_FILE_GLOBS } else { &[] };
    let ready_made = crate::filters::as_rules(&plan.filters, presets);
    // Looked at only where it is backed up anyway: macOS asks the person about this folder.
    let downloads = directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(Path::to_path_buf));
    let downloads = downloads.filter(|d| plan.filters.iter().any(|f| f == "downloads") && plan.sources.iter().any(|s| d.starts_with(s) || s.starts_with(d)));
    let downloads = downloads.map(|d| crate::filters::unfinished_downloads(&d)).unwrap_or_default();
    let own = plan
        .excludes
        .iter()
        .map(|g| if g.starts_with('!') { g.to_string() } else { format!("!{g}") })
        // A folder "Photos " chosen before 0.7.29 is written with a bare space, which the engine cuts off.
        .map(|g| g.trim_end_matches(' ').to_string() + &crate::filters::literal(&g[g.trim_end_matches(' ').len()..]));
    let mut globs: Vec<String> = ready_made.into_iter().chain(own).collect();
    globs.extend(downloads.iter().map(|p| format!("!{}", crate::filters::exactly(p))));
    // A backup kept inside one of the folders it protects (or its fast-restore
    // copy, or GBackup's own settings and cache) must not be backed up into
    // itself: it would grow with every run.
    globs.push(format!("!**/{}*", crate::home_road::NAME));
    let own: Vec<PathBuf> = local_parent(&plan.destination)
        .map(Path::to_path_buf)
        .into_iter()
        .chain(plan.fast_restore.clone())
        .chain(std::iter::once(config_dir.to_path_buf()))
        .collect();
    for folder in own {
        // As the engine writes it: Windows' own long form (`\\?\C:\`) would match nothing.
        let real = |p: &Path| crate::autostart::plain(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
        let folder = real(&folder);
        if plan.sources.iter().any(|s| folder.starts_with(real(s))) {
            globs.push(format!("!{}", crate::filters::exactly(&folder)));
        }
    }
    Excludes::default().globs(globs)
}

/// One attempt, which Pause holds and Stop ends.
fn backup_once(
    config_dir: &Path,
    plan: &Plan,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    run_tag: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<CopyReport> {
    crate::control::guard(|| backup_attempt(config_dir, plan, location, options, password, run_tag, sink))
}

fn backup_attempt(
    config_dir: &Path,
    plan: &Plan,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    run_tag: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<CopyReport> {
    let repo = crate::mend::around_damage(config_dir, location, options, password, sink, || {
        let repo = open(config_dir, location, options, password, sink)?;
        // The engine looks for the last one itself, and one that is damaged would stop it.
        repo.get_all_snapshots().map_err(engine_err)?;
        repo.to_indexed_ids().map_err(engine_err)
    })?;
    // So the front end can show which file is being handled.
    crate::activity::listen();
    crate::activity::clear();
    crate::upload::clear();

    let sources: Vec<String> = plan
        .sources
        .iter()
        .map(|p| path_str(p))
        .collect::<Result<_>>()?;
    let source = PathList::from_iter(sources)
        .sanitize()
        .map_err(|e| Error::Invalid(e.to_string()))?;

    let mut opts = BackupOptions::default();
    opts.excludes = left_out(plan, config_dir);
    if plan.skip_build_files {
        opts.ignore_filter_opts = LocalSourceFilterOptions::default()
            .exclude_if_present(vec![crate::config::CACHE_MARKER.to_string()]);
    }

    let mut snap_opts = SnapshotOptions::default()
        .add_tags(&format!("{},{run_tag}", plan_tag(plan.tag_name())))
        .map_err(engine_err)?;
    // Test hook: record the backup as made at another moment, so keep rules
    // can be exercised without waiting months. Not a user-facing setting.
    if let Ok(when) = std::env::var("GBACKUP_TEST_SNAPSHOT_TIME") {
        let time: rustic_core::jiff::Zoned = when
            .parse()
            .map_err(|e| Error::Invalid(format!("GBACKUP_TEST_SNAPSHOT_TIME: {e}")))?;
        snap_opts = snap_opts.time(time);
    }
    // Test hook: a backup made by another computer.
    if let Ok(host) = std::env::var("GBACKUP_TEST_HOST") {
        snap_opts = snap_opts.host(host);
    }
    let snap = snap_opts.to_snapshot().map_err(engine_err)?;

    // `config` is made once for each backup and never the same: the mark of this
    // one. Another drive or share can turn up in the same place half-way.
    let mark = |folder: &Path| std::fs::read(folder.join("config")).ok();
    let before = local_parent(location).and_then(mark);
    let snap = repo.backup(&opts, &source, snap).map_err(engine_err)?;
    // Seen there, or it is not done: the drive may have gone at the last moment.
    if let Some(folder) = local_parent(location) {
        if before.is_none() || mark(folder) != before || !folder.join("snapshots").join(snap.id.to_hex().to_string()).is_file() {
            return Err(Error::Engine("the backup's drive or network folder went away while the backup was finishing".into()));
        }
    }
    Ok(copy_report(&snap))
}


/// Take back a point in time that must not be restored from.
fn forget_point(config: &Config, location: &str, options: &BTreeMap<String, String>, password: &str, id: &str, sink: &Arc<dyn EventSink>) {
    let done = open(config.dir(), location, options, password, sink).and_then(|repo| {
        let snaps = repo.get_all_snapshots().map_err(engine_err)?;
        let ids: Vec<_> = snaps.iter().filter(|s| s.id.to_string() == id).map(|s| s.id).collect();
        repo.delete_snapshots(&ids).map_err(engine_err)
    });
    if let Err(e) = done {
        crate::logfile::write(&format!("a point in time could not be taken back: {e}"));
    }
}

/// After an interrupted backup, data that already reached the repository is
/// sitting there unlisted. Registering it lets the next attempt skip it instead
/// of sending it again.
pub(crate) fn recover_interrupted(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<()> {
    sink.emit(Event::Info { message: "Picking up where the last backup stopped".into() });
    crate::mend::around_damage(config_dir, location, options, password, sink, || {
        let repo = open(config_dir, location, options, password, sink)?;
        crate::control::guard(|| repo.repair_index(&RepairIndexOptions::default(), false).map_err(engine_err))
    })
}

fn copy_report(snap: &SnapshotFile) -> CopyReport {
    let s = snap.summary.as_ref();
    CopyReport {
        snapshot: snap.id.to_string(),
        files: s.map(|s| s.total_files_processed).unwrap_or(0),
        bytes_processed: s.map(|s| s.total_bytes_processed).unwrap_or(0),
        bytes_added: s.map(|s| s.data_added_packed).unwrap_or(0),
        seconds: s.map(|s| s.total_duration).unwrap_or(0.0),
        unreadable: s.map(|s| s.error_count).unwrap_or(0),
    }
}

/// Seconds to wait before retry number `attempt` (1-based): 5, 15, 30, 60, 120, then 300.
/// How long a running backup waits for a destination that went away before
/// it steps aside (the scheduler then starts it again when it is back).
const WAIT_FOR_DESTINATION_SECS: u64 = 10 * 60;

/// Between attempts: if the drive or share has gone, wait for it and try to
/// reconnect it by each of its addresses. False when it stayed away.
fn wait_for_destination(plan: &Plan, sink: &Arc<dyn EventSink>) -> bool {
    if destination_available(plan) {
        return true;
    }
    sink.emit(Event::Info { message: "The destination is not connected. Waiting for it to come back".into() });
    let started = std::time::Instant::now();
    let limit = std::env::var("GBACKUP_WAIT_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(WAIT_FOR_DESTINATION_SECS);
    while started.elapsed().as_secs() < limit {
        crate::share::allow_now();
        if reconnect(plan) || destination_available(plan) {
            sink.emit(Event::Info { message: "The destination is back. Carrying on".into() });
            return true;
        }
        if !crate::control::sleep(Duration::from_secs(20.min(limit.max(1)))) {
            return false;
        }
    }
    false
}

fn backoff_secs(attempt: u32) -> u64 {
    match attempt {
        0 | 1 => 5,
        2 => 15,
        3 => 30,
        4 => 60,
        5 => 120,
        _ => 300,
    }
}

// "When they were filled, he said unto his disciples, Gather up the fragments that remain, that nothing be
// lost." John 6:12 (KJV)
/// Run a plan's backup.
///
/// The fast-restore copy (if any) is written first, because it is quick and
/// protects the user even with no connection. The destination upload follows
/// and is retried with growing waits when the connection drops. Data that
/// already reached the destination is not sent again on a retry or on the
/// next run: the repository is deduplicated, so only missing pieces upload.
pub fn run_backup(config: &Config, plan: &Plan, sink: Arc<dyn EventSink>) -> Result<BackupReport> {
    let sink = crate::logfile::tee(sink, &plan.name);
    crate::logfile::record(
        &plan.name,
        &format!("backup to {}", plan.destination),
        |r: &BackupReport| {
            format!(
                "{} files, {} bytes checked, {} bytes new, {} retries{}",
                r.destination.files,
                r.destination.bytes_processed,
                r.destination.bytes_added,
                r.retries_used,
                r.fast_restore_problem.as_ref().map(|p| format!("; fast-restore copy not updated: {p}")).unwrap_or_default()
            )
        },
        || {
            // One program at a time per backup: the app, the command line, a
            // scheduled command and an assistant must never work on it together.
            let _lock = plan_lock(config, &plan.name)?;
            let _awake = config.settings.keep_awake.then(crate::awake::hold);
            let result = run_backup_inner(config, plan, sink);
            if matches!(result, Err(Error::Stopped)) {
                // Remembered, so the schedule does not start it again behind
                // the person's back, now or after the program is reopened.
                let mut state = config.state(&plan.name);
                state.stopped_by_person = true;
                config.save_state(&plan.name, &state)?;
            }
            result
        },
    )
}

/// Held for as long as one program is backing up, cleaning or copying a plan.
/// Dropping it (or the program ending for any reason) lets the next one in.
pub struct PlanLock(#[allow(dead_code)] std::fs::File);

/// Take the plan's lock, or say plainly that something else has it.
pub fn plan_lock(config: &Config, plan: &str) -> Result<PlanLock> {
    let dir = config.dir().join("state");
    std::fs::create_dir_all(&dir)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{plan}.lock")))?;
    match fs4::fs_std::FileExt::try_lock_exclusive(&file) {
        Ok(true) => Ok(PlanLock(file)),
        _ => Err(Error::Busy(plan.to_string())),
    }
}

pub(crate) fn damage_found(state: &mut crate::config::PlanState, words: String) {
    if state.check_problem.is_none() {
        state.check_problem_unix = Some(now_unix());
    }
    state.check_problem = Some(words);
}

/// Save what a run did. What a check found meanwhile (it may be made while a
/// backup runs) is newer than what the run read at its start, and is kept.
pub fn save_run(config: &Config, plan: &str, state: &mut crate::config::PlanState) -> Result<()> {
    let now = config.state(plan);
    state.check_problem = now.check_problem;
    // Found by a version that did not note when: before this run, then. Else a
    // backup made since could never be told from one made before.
    state.check_problem_unix = now.check_problem_unix.or(state.check_problem.as_ref().and(state.last_attempt_unix).map(|t| t - 1));
    state.last_check_error = now.last_check_error;
    state.last_check_unix = now.last_check_unix;
    state.last_verified_unix = now.last_verified_unix;
    config.save_state(plan, state)
}

fn run_backup_inner(config: &Config, plan: &Plan, sink: Arc<dyn EventSink>) -> Result<BackupReport> {
    let mut state = config.state(&plan.name);
    // `in_progress` still set from a previous run means that run never finished
    // (crash, power loss, closed laptop): recover its uploads before continuing.
    // (The plan's lock is held, so it cannot be another program still at work.)
    // The same look finds pieces a check missed at the destination: they are
    // struck off the list, so this backup sends them again.
    let mut needs_recovery = state.in_progress || state.unrecovered || state.check_problem.is_some();
    let fast_needs_recovery = needs_recovery;
    // Kept until a backup finishes: a run that ends early for another reason
    // (a folder that is not there) must not forget it.
    state.unrecovered = needs_recovery;
    state.last_attempt_unix = Some(now_unix());
    state.waiting_for_destination = false;
    // Starting it is the person's (or the schedule's) say-so to run again.
    state.stopped_by_person = false;
    if plan.misplaced() {
        state.last_error = Some(crate::config::MISPLACED.into());
        save_run(config, &plan.name, &mut state)?;
        return Err(Error::Invalid(crate::config::MISPLACED.into()));
    }
    // The attempt is on record before anything can fail, so a missing password
    // shows up as this backup needing attention and waits its turn like any other failure.
    let password = match secrets::get_password(&plan.name) {
        Ok(p) => p,
        Err(e) => {
            state.last_error = Some(e.to_string());
            save_run(config, &plan.name, &mut state)?;
            return Err(e);
        }
    };
    state.in_progress = true;
    save_run(config, &plan.name, &mut state)?;

    for source in &plan.sources {
        if !source.exists() {
            let msg = format!("folder not found: {}. Put it back, connect its drive, or take it out of this backup under Folders", source.display());
            state.last_error = Some(msg.clone());
            state.in_progress = false;
            save_run(config, &plan.name, &mut state)?;
            return Err(Error::Invalid(msg));
        }
    }

    // Any question macOS has about reading these folders is asked now, at
    // the start, so the backup never sits waiting on one half-way through.
    if crate::access::full_access_missing(&plan.sources) {
        sink.emit(Event::Warning { message: "Full Disk Access is off (System Settings, Privacy & Security), so macOS keeps Photos, Mail, Messages and other protected folders out of this backup".into() });
    }
    let held_back = crate::access::ask_early(&plan.sources);
    if !held_back.is_empty() {
        let names: Vec<String> = held_back.iter().map(|p| p.display().to_string()).collect();
        sink.emit(Event::Warning { message: format!("GBackup is not allowed to read: {}", names.join(", ")) });
    }

    let run_tag = format!(
        "{RUN_PREFIX}{:x}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );

    // 1. Local fast-restore copy.
    let mut fast_restore = None;
    let mut fast_restore_problem = None;
    let fast_skipped = crate::skipped::Collector::new(sink.clone());
    if let Some(local) = &plan.fast_restore {
        sink.emit(Event::Info { message: "Updating the fast-restore copy on this computer".into() });
        let result = (|| {
            init_fast_restore(config, local, &password)?;
            let preview = space::fast_restore_preview(config, plan, local)?;
            if !preview.fits {
                return Err(Error::NotEnoughSpace {
                    needed: preview.needed_bytes,
                    free: preview.free_bytes,
                    path: local.display().to_string(),
                });
            }
            if fast_needs_recovery {
                recover_interrupted(config.dir(), &path_str(local)?, &BTreeMap::new(), &password, &sink)?;
            }
            let seen: Arc<dyn EventSink> = fast_skipped.clone();
            let made = backup_once(config.dir(), plan, &path_str(local)?, &BTreeMap::new(), &password, &run_tag, &seen)?;
            Ok((made, preview.estimated_bytes))
        })();
        match result {
            Ok((made, held)) => {
                fast_restore = Some(made);
                state.fast_restore_holds = Some((local.clone(), held));
            }
            Err(Error::Stopped) => return Err(Error::Stopped),
            Err(e) => {
                sink.emit(Event::Warning { message: format!("fast-restore copy not updated: {e}") });
                fast_restore_problem = Some(e.to_string());
            }
        }
    }
    state.fast_restore_behind = plan.fast_restore.is_some() && fast_restore.is_none();

    // 2. Destination, with retries.
    sink.emit(Event::Info { message: "Backing up to the destination".into() });
    let skipped = crate::skipped::Collector::new(sink.clone());
    let sink: Arc<dyn EventSink> = skipped.clone();
    let max_attempts = plan.retries.max(1);
    let mut attempt = 0;
    let mut road = home_road(plan);
    let destination = loop {
        attempt += 1;
        skipped.clear();
        let result = (|| {
            let place = location(plan, &road)?;
            if needs_recovery {
                recover_interrupted(
                    config.dir(),
                    &place,
                    &plan.destination_options,
                    &password,
                    &sink,
                )?;
            }
            backup_once(
                config.dir(),
                plan,
                &place,
                &plan.destination_options,
                &password,
                &run_tag,
                &sink,
            )
        })();
        match result {
            Ok(r) => break r,
            // The person stopped it: not a failure, so nothing is marked as
            // needing attention. What was sent is recovered by the next run.
            Err(Error::Stopped) => return Err(Error::Stopped),
            // Nothing is final while only the home road was tried.
            Err(e) if road.is_none() && (is_permanent(&e) || attempt >= max_attempts) => {
                let err = if is_permanent(&e) {
                    e
                } else {
                    Error::RetriesExhausted { attempts: attempt, last: e.to_string() }
                };
                // Leave `in_progress` set unless nothing can have been uploaded,
                // so the next run recovers whatever did get through.
                state.last_error = Some(err.to_string());
                state.waiting_for_destination = !destination_available(plan);
                save_run(config, &plan.name, &mut state)?;
                return Err(err);
            }
            Err(e) => {
                needs_recovery = true;
                // The next attempt goes by the person's own connection, the
                // one that also works away from home.
                road = None;
                let wait_secs = backoff_secs(attempt);
                sink.emit(Event::Retrying {
                    attempt,
                    max_attempts,
                    wait_secs,
                    reason: e.to_string(),
                });
                if !crate::control::sleep(Duration::from_secs(wait_secs)) {
                    return Err(Error::Stopped);
                }
                if !wait_for_destination(plan, &sink) {
                    if crate::control::stopping() {
                        return Err(Error::Stopped);
                    }
                    // Gone for now (left the network, drive unplugged). What
                    // was sent is kept; the backup carries on when it is back.
                    let err = Error::Invalid("the backup destination is not connected. The backup will carry on by itself when it is back".into());
                    state.last_error = Some(err.to_string());
                    state.waiting_for_destination = true;
                    save_run(config, &plan.name, &mut state)?;
                    return Err(err);
                }
            }
        }
    };

    // Nothing at all could be read: that is a failure, however politely the
    // engine finished. (Typical cause: the program has no permission to read
    // the folders, as with a scheduled command on macOS.)
    if destination.files == 0 && destination.unreadable > 0 {
        let msg = format!(
            "none of the files could be read ({} items refused). GBackup may not have permission to read these folders",
            destination.unreadable
        );
        state.last_error = Some(msg.clone());
        state.in_progress = false;
        save_run(config, &plan.name, &mut state)?;
        return Err(Error::Invalid(msg));
    }
    // Restores read the copy first: one that lacks a file the destination has would leave it out without a word.
    if let (Some(copy), Some(made)) = (&plan.fast_restore, &fast_restore) {
        if fast_skipped.more_than(&skipped) {
            forget_point(config, &path_str(copy)?, &BTreeMap::new(), &password, &made.snapshot, &sink);
            let why = "a file could not be read while the copy was made. The next backup brings it up to date";
            sink.emit(Event::Warning { message: format!("fast-restore copy not updated: {why}") });
            (fast_restore, fast_restore_problem) = (None, Some(why.to_string()));
            state.fast_restore_behind = true;
        }
    }
    // A backup that suddenly holds far fewer files than the last one (an
    // unmounted disk, an emptied folder) or that had to skip more files is kept,
    // but it must not push good older points in time out: no thinning this run.
    let previous_files = state.files_before.or(state.last_files).unwrap_or(0);
    let shrank = previous_files >= 20 && destination.files * 2 < previous_files || previous_files > 0 && destination.files == 0;
    state.files_before = shrank.then_some(previous_files);
    // Files that are skipped every time (one another program always holds) say
    // nothing new: holding back for them would let the backup grow for ever.
    let own = skipped.own(destination.unreadable);
    let suspicious = shrank || own > state.last_unreadable_own.unwrap_or(0);
    if shrank {
        sink.emit(Event::Warning {
            message: format!(
                "this backup holds far fewer files than the last one ({} now, {} before). Older points in time were all kept",
                destination.files, previous_files
            ),
        });
    }
    if destination.unreadable > 0 {
        sink.emit(Event::Warning { message: format!("{} files or folders could not be read and are not in this backup", destination.unreadable) });
    }
    state.last_unreadable = destination.unreadable;
    state.last_unreadable_own = Some(own);
    skipped.save(config, &plan.name);
    state.last_success_unix = Some(now_unix());
    state.last_error = None;
    state.in_progress = false;
    state.unrecovered = false;
    state.last_snapshot = Some(destination.snapshot.clone());
    state.last_bytes_processed = Some(destination.bytes_processed);
    state.last_bytes_added = Some(destination.bytes_added);
    state.last_files = Some(destination.files);
    save_run(config, &plan.name, &mut state)?;
    let worked_around = location(plan, &road).ok().and_then(|place| crate::mend::worked_around(&place));
    if let (None, Some(words)) = (&state.check_problem, &worked_around) {
        damage_found(&mut state, words.clone());
        config.save_state(&plan.name, &state)?;
    }
    if state.check_problem.is_some() && worked_around.is_none() {
        sink.emit(Event::Warning { message: "an earlier check found damage in this backup. What was missing has been sent again where the files are still here; verify every byte to see whether all is well".into() });
    }

    // Thin out old points in time according to the plan's keep rule. A failure
    // here never fails the backup that has just succeeded.
    let cleanup = match if suspicious { Ok(CleanupReport::default()) } else { clean_up_locked(config, &Plan { destination: location(plan, &road)?, ..plan.clone() }, false, sink.clone()) } {
        Ok(report) => Some(report),
        Err(e) => {
            sink.emit(Event::Warning { message: format!("old backups were not cleaned up: {e}") });
            None
        }
    };

    Ok(BackupReport {
        plan: plan.name.clone(),
        destination,
        fast_restore,
        fast_restore_problem,
        retries_used: attempt - 1,
        cleanup,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub short_id: String,
    pub time_unix: i64,
    pub hostname: String,
    pub paths: Vec<String>,
    pub files: Option<u64>,
    pub bytes: Option<u64>,
    /// New data this backup added to the destination, after compression.
    pub bytes_added: Option<u64>,
    /// True when this point in time is also in the local fast-restore copy.
    pub fast_restore: bool,
}

fn snapshots_in(
    config_dir: &Path,
    plan: &Plan,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<Vec<SnapshotFile>> {
    let tag = plan_tag(plan.tag_name());
    let mut snaps: Vec<SnapshotFile> = all_points(config_dir, location, options, password, sink)?
        .into_iter()
        .filter(|s| s.tags.contains(&tag))
        .collect();
    snaps.sort_by_key(|s| s.time.timestamp());
    Ok(snaps)
}

/// Run tags present in the fast-restore copy.
fn fast_trees(config: &Config, plan: &Plan, password: &str, sink: &Arc<dyn EventSink>) -> Vec<String> {
    let Some(local) = plan.fast_restore.as_ref().filter(|p| p.exists()) else {
        return Vec::new();
    };
    let Ok(loc) = path_str(local) else { return Vec::new() };
    snapshots_in(config.dir(), plan, &loc, &BTreeMap::new(), password, sink)
        .map(|v| v.iter().filter_map(run_tag_of).collect())
        .unwrap_or_default()
}

/// Points in time available to restore, oldest first.
pub fn list_snapshots(config: &Config, plan: &Plan, sink: Arc<dyn EventSink>) -> Result<Vec<SnapshotInfo>> {
    let password = secrets::get_password(&plan.name)?;
    let there = if destination_available(plan) {
        snapshots_in(config.dir(), plan, &plan.destination, &plan.destination_options, &password, &sink)
    } else {
        Err(Error::Invalid("the backup's drive or network folder is not connected. Connect it to see its points in time".into()))
    };
    // Without the destination, the copy on this computer still has them, to browse and to restore.
    let snaps = match (there, plan.fast_restore.as_ref().filter(|p| p.join("config").is_file())) {
        (Err(_), Some(copy)) => snapshots_in(config.dir(), plan, &path_str(copy)?, &BTreeMap::new(), &password, &sink)?,
        (there, _) => there?,
    };
    let local = fast_trees(config, plan, &password, &sink);
    Ok(snaps
        .iter()
        .map(|s| {
            let id = s.id.to_string();
            SnapshotInfo {
                short_id: id.chars().take(8).collect(),
                id,
                time_unix: s.time.timestamp().as_second(),
                hostname: s.hostname.clone(),
                paths: s.paths.iter().cloned().collect(),
                files: s.summary.as_ref().map(|x| x.total_files_processed),
                bytes: s.summary.as_ref().map(|x| x.total_bytes_processed),
                bytes_added: s.summary.as_ref().map(|x| x.data_added_packed),
                fast_restore: run_tag_of(s).is_some_and(|t| local.contains(&t)),
            }
        })
        .collect())
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestoreSource {
    /// Read from the local fast-restore copy: no download.
    FastRestore,
    /// Downloaded from the destination.
    Destination,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    pub snapshot: String,
    pub source: RestoreSource,
    pub target: PathBuf,
    pub files: u64,
    pub dirs: u64,
    pub bytes: u64,
    /// Files and folders that got a similar name, because theirs cannot be used there.
    pub renamed: u64,
}

fn restore_from(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    snap_path: &str,
    tag: &str,
    target: &Path,
    sink: &Arc<dyn EventSink>,
) -> Result<(String, u64, u64, u64, u64)> {
    let repo = open_indexed(config_dir, location, options, password, sink)?;
    let (snap_id, _) = snap_path.split_once(':').unwrap_or((snap_path, ""));
    let snap = repo
        .get_snapshot_from_str(snap_id, |s| s.tags.contains(tag))
        .map_err(engine_err)?;
    // With no sub-path given and a single backed-up folder, restore that
    // folder's contents straight into the target instead of recreating the
    // whole original path (/Users/name/...) underneath it.
    let paths: Vec<&String> = snap.paths.iter().collect();
    let full_path = match (snap_path.contains(':'), paths.as_slice()) {
        (false, [only]) => format!("{}:{}", snap.id, tree_path(only)),
        (false, _) => snap.id.to_string(),
        (true, _) => snap_path.to_string(),
    };
    let node = repo
        .node_from_snapshot_path(&full_path, |s| s.tags.contains(tag))
        .map_err(engine_err)?;
    std::fs::create_dir_all(target)?;
    let was_empty = folder_is_empty(target);
    let limits = Limits::of(target);
    let open_folder = |id: &TreeId| repo.get_tree(id).map(|t| t.nodes);
    let ls = Walk::new(&node, &open_folder, &limits).map_err(engine_err)?;
    let mut renamed = 0u64;
    if limits.names.any() || !limits.symlinks {
        let (mut links, mut example) = (0u64, None);
        for item in ls.clone() {
            let (path, node) = item.map_err(engine_err)?;
            links += u64::from(node.is_symlink());
            if path.file_name().is_some_and(|n| n != node.name()) {
                renamed += 1;
                example.get_or_insert((node.name().to_string_lossy().into_owned(), path));
            }
        }
        if links > 0 && !limits.symlinks {
            sink.emit(Event::Warning { message: format!("{links} links to other files could not be put back here. The files themselves are restored") });
        }
        if let Some((old, new)) = example {
            sink.emit(Event::Warning {
                message: format!("{renamed} files or folders have names that cannot be used here. They were restored under a similar name, such as \"{old}\" as {}", new.display()),
            });
        }
    }
    let mut aside = Aside::default();
    if !was_empty {
        // What is there may lead out of this folder: a link where a file or a
        // folder goes, or a file that has a second name somewhere else. The
        // engine would write through it. It also leaves a link that points
        // elsewhere now as it is, without a word.
        let mut in_the_way = 0u64;
        for item in ls.clone() {
            let (path, node) = item.map_err(engine_err)?;
            let there = target.join(path);
            let Ok(found) = there.symlink_metadata() else { continue };
            #[cfg(unix)]
            let second_name = found.is_file() && std::os::unix::fs::MetadataExt::nlink(&found) > 1;
            #[cfg(not(unix))]
            let second_name = false;
            let done = if node.is_symlink() {
                if !limits.symlinks || found.is_symlink() && std::fs::read_link(&there).is_ok_and(|to| to == node.node_type.to_link()) {
                    Ok(())
                } else if found.is_dir() {
                    in_the_way += 1;
                    Ok(())
                } else {
                    aside.move_away(&there)
                }
            } else if !node.is_file() && !node.is_dir() || !found.is_symlink() && (node.is_dir() || found.is_dir()) {
                Ok(()) // the engine says so itself when one is in the way of the other
            } else if !found.is_file() {
                // A link, or a pipe: writing to that would wait for ever for somebody to read.
                aside.move_away(&there)
            } else if second_name {
                aside.on_its_own(&there)
            } else if found.permissions().readonly() {
                // It gets its own marks back with its contents.
                writable(&there, &found).map(|before| aside.opened.push((there.clone(), before)))
            } else {
                Ok(())
            };
            done.map_err(|e| Error::Invalid(format!("{} cannot be replaced: {e}. Nothing was restored", there.display())))?;
        }
        if in_the_way > 0 {
            sink.emit(Event::Warning { message: format!("{in_the_way} links to other files were not put back, because a folder with that name is in the place") });
        }
    }
    let ls = ls.map(|item| {
        item.map(|(path, mut node)| {
            if !limits.hard_links {
                // Each name gets its own copy of the contents.
                node.meta.links = 1;
            }
            (path, node)
        })
    });
    let dest = LocalDestination::new(&path_str(target)?, true, !node.is_dir()).map_err(engine_err)?;
    // A file already there with the right size and date may still be damaged:
    // it is read, not trusted.
    let opts = RestoreOptions::default().verify_existing(!was_empty);
    let plan = repo
        .prepare_restore(&opts, ls.clone(), &dest, false)
        .map_err(engine_err)?;
    let (files, dirs, bytes) = (plan.stats.files.restore + plan.stats.files.modify, plan.stats.dirs.restore, plan.restore_size);
    let free = space::free_space(target).unwrap_or(u64::MAX);
    let no_room = || Error::NotEnoughSpace { needed: bytes, free, path: target.display().to_string() };
    if was_empty && bytes > free {
        return Err(no_room());
    }
    // The engine gives up by panicking when a file cannot be written or a
    // piece of the backup is damaged. Here that is an error like any other.
    let _own_way_out = crate::report::engine_may_give_up();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repo.restore(plan, &opts, ls.clone(), &dest).map_err(engine_err))) {
        Ok(done) => done?,
        Err(fault) if crate::control::stopping() => std::panic::resume_unwind(fault),
        Err(fault) => {
            let why = fault.downcast_ref::<String>().cloned().or_else(|| fault.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            if ["StorageFull", "No space left", "code: 112"].iter().any(|k| why.contains(k)) {
                return Err(no_room());
            }
            // The engine's own long words are for the log.
            crate::logfile::write(&format!("restore ended early: {why}"));
            let cause = why.split("message: \"").nth(1).and_then(|m| m.split('"').next()).unwrap_or("a part of the backup could not be read, or a file could not be written");
            return Err(Error::Unfinished(cause.to_string()));
        }
    }
    aside.done(target);
    #[cfg(unix)]
    for item in ls {
        // Everything is restored by now: a drive that goes away here is no failure any more.
        let Ok((path, node)) = item else {
            crate::logfile::write("the marks (tags, comments) of some read-only files could not be read from the backup");
            break;
        };
        // (Only these two: opening a pipe would wait for ever for somebody to write.)
        if (node.is_file() || node.is_dir()) && !node.meta.extended_attributes.is_empty() {
            marks_on_read_only(&target.join(path), &node);
        }
    }
    Ok((snap.id.to_string(), files, dirs, bytes, renamed))
}

/// Finder's tags and comments, and a Mac file's resource fork, cannot be put on
/// something that may only be read. The engine makes it read-only first, so
/// they are put on here.
#[cfg(unix)]
fn marks_on_read_only(path: &Path, node: &Node) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = path.symlink_metadata() else { return };
    let mode = meta.permissions().mode();
    const FORK: &str = "com.apple.ResourceFork";
    let right = |name: &str, value: &Option<Vec<u8>>| xattr::get(path, name).ok().flatten().as_deref() == Some(value.as_deref().unwrap_or_default());
    // On what may be written to the engine has put them, but over a longer
    // resource fork it leaves the end of that one.
    let mixed = || node.meta.extended_attributes.iter().any(|a| a.name == FORK && !right(&a.name, &a.value));
    if !meta.is_file() && !meta.is_dir() || mode & 0o200 != 0 && !mixed() {
        return;
    }
    let done = (|| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o200))?;
        // Each for itself: one the system refuses does not keep the others off.
        let marks = node.meta.extended_attributes.iter().fold(Ok(()), |all, a| {
            if right(&a.name, &a.value) {
                return all;
            }
            if a.name == FORK {
                let _ = xattr::remove(path, &a.name);
            }
            all.and(xattr::set(path, &a.name, a.value.as_deref().unwrap_or_default()))
        });
        // A resource fork changes the date.
        if let (Some(changed), Ok(file)) = (&node.meta.mtime, std::fs::File::open(path)) {
            let _ = file.set_modified(std::time::SystemTime::from(*changed));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        marks
    })();
    if let Err(e) = done {
        crate::logfile::write(&format!("some marks (tags, comments) were not put back on {}: {e}", path.display()));
    }
}

/// Let a file or folder be written to, and say what its permissions were.
fn writable(path: &Path, now: &std::fs::Metadata) -> std::io::Result<std::fs::Permissions> {
    let before = now.permissions();
    let mut allowed = before.clone();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut allowed, std::os::unix::fs::PermissionsExt::mode(&before) | 0o200);
    #[cfg(windows)]
    allowed.set_readonly(false);
    std::fs::set_permissions(path, allowed)?;
    Ok(before)
}

/// What a restore over a folder moves out of its way. Nothing is thrown away
/// before the restore has gone well: when it does not, everything is put back.
#[derive(Default)]
struct Aside {
    /// (where it was, where it is now)
    moved: Vec<(PathBuf, PathBuf)>,
    /// Files and folders that may only be read, opened for the time being.
    opened: Vec<(PathBuf, std::fs::Permissions)>,
}

impl Aside {
    const END: &str = ".gbackup-aside";

    fn beside(&mut self, there: &Path) -> std::io::Result<PathBuf> {
        let folder = there.parent().unwrap_or(there);
        #[cfg(unix)] // (On Windows the mark on a folder does not keep anybody out.)
        {
            let now = folder.metadata()?;
            if std::os::unix::fs::PermissionsExt::mode(&now.permissions()) & 0o200 == 0 {
                let before = writable(folder, &now)?;
                self.opened.push((folder.to_path_buf(), before));
            }
        }
        // A short name of its own, never used twice: the old one may be as long as a name can be.
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Ok(folder.join(format!(".{}-{:x}-{}{}", std::process::id(), chrono::Utc::now().timestamp(), COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed), Self::END)))
    }

    fn move_away(&mut self, there: &Path) -> std::io::Result<()> {
        let to = self.beside(there)?;
        std::fs::rename(there, &to)?;
        self.moved.push((there.to_path_buf(), to));
        Ok(())
    }

    /// Part a file from its other names: a copy takes its place, in one step.
    fn on_its_own(&mut self, there: &Path) -> std::io::Result<()> {
        // Its copy would be locked too, and could not even be taken away again.
        #[cfg(target_os = "macos")]
        if std::os::macos::fs::MetadataExt::st_flags(&there.symlink_metadata()?) & libc::UF_IMMUTABLE != 0 {
            return Err(std::io::Error::other("it is locked in Finder"));
        }
        let copy = self.beside(there)?;
        let made = std::fs::copy(there, &copy).and_then(|_| writable(&copy, &copy.metadata()?)).and_then(|_| std::fs::rename(&copy, there));
        if made.is_err() {
            let _ = std::fs::remove_file(&copy);
        }
        made
    }

    /// All went well: what was in the way is not needed any more. The engine
    /// has given the folders their marks from the backup, except the top one.
    fn done(&mut self, top: &Path) {
        for (_, old) in self.moved.drain(..) {
            // (Windows removes a link to a folder as a folder.)
            let away = || std::fs::remove_file(&old).or_else(|_| std::fs::remove_dir(&old));
            if away().is_err() {
                // Its folder may only be read again by now.
                if let Some((folder, now)) = old.parent().and_then(|f| Some((f, f.metadata().ok()?))) {
                    if let Ok(before) = writable(folder, &now) {
                        let _ = away();
                        let _ = std::fs::set_permissions(folder, before);
                    }
                }
            }
        }
        self.opened.retain(|(folder, _)| folder == top);
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        for (there, old) in self.moved.drain(..).rev() {
            // Whatever is in its place was put there by this restore, and is not whole.
            let _ = match there.symlink_metadata() {
                Ok(now) if now.is_dir() => std::fs::remove_dir_all(&there),
                Ok(_) => std::fs::remove_file(&there),
                Err(e) => Err(e),
            };
            if let Err(e) = std::fs::rename(&old, &there) {
                crate::logfile::write(&format!("{} could not be put back and is now called {}: {e}", there.display(), old.display()));
            }
        }
        for (folder, before) in self.opened.drain(..).rev() {
            let _ = std::fs::set_permissions(folder, before);
        }
    }
}

/// How often a restore is taken up again after the backup could not be read.
const RESTORE_TRIES: u32 = 3;

/// What the drive a restore goes to cannot do.
struct Limits {
    hard_links: bool,
    symlinks: bool,
    names: Names,
}

/// What a drive cannot do with names.
#[derive(Clone, Copy, Default)]
struct Names {
    /// `Name.txt` and `name.txt` are the same file there, or one accent
    /// written in two ways is.
    alike: bool,
    /// Names such as `what?.txt` or `12:30.txt` cannot be used there.
    plain: bool,
    /// 255 bytes at most: about 85 Japanese characters, where a Mac takes 255.
    short: bool,
}

impl Names {
    fn any(&self) -> bool {
        self.alike || self.plain || self.short
    }
}

impl Limits {
    fn of(folder: &Path) -> Self {
        let name = |end: &str| folder.join(format!(".gbackup-try-{}{end}", std::process::id()));
        let (file, hard, soft) = (name("a"), name("b"), name("c"));
        if std::fs::write(&file, b"").is_err() {
            // Not writable: the restore itself says so.
            return Self { hard_links: true, symlinks: true, names: Names { plain: cfg!(windows), ..Names::default() } };
        }
        #[cfg(unix)]
        let symlinks = std::os::unix::fs::symlink(&file, &soft).is_ok();
        // The engine leaves links out on Windows, without a word, even where Windows allows them.
        #[cfg(windows)]
        let symlinks = false;
        let (odd, accent, long) = (name("?:"), name("\u{e9}"), name(&"\u{3042}".repeat(180)));
        // Windows takes `a:b` without a word and hides the contents, so it is not asked.
        let plain = cfg!(windows) || std::env::var_os("GBACKUP_TEST_PLAIN_NAMES").is_some() || std::fs::write(&odd, b"").is_err();
        let one_accent = std::fs::write(&accent, b"").is_ok() && name("e\u{301}").exists();
        let short = std::fs::write(&long, b"").is_err();
        let found = Self {
            hard_links: std::fs::hard_link(&file, &hard).is_ok(),
            symlinks,
            names: Names { alike: one_accent || name("A").exists(), plain, short },
        };
        for path in [soft, hard, file, odd, accent, long] {
            let _ = std::fs::remove_file(path);
        }
        found
    }
}

type OpenFolder<'a> = dyn Fn(&TreeId) -> RusticResult<Vec<Node>> + 'a;

/// Everything in a folder of the backup, folders before what is in them, each
/// with the path it gets where it is restored. The engine's own walk joins
/// names into a path first, and on Windows a name like `a:b` or `a\b` then
/// changes the folder, so names are made to fit before they are joined.
#[derive(Clone)]
struct Walk<'a> {
    open_folder: &'a OpenFolder<'a>,
    limits: &'a Limits,
    open: Vec<(PathBuf, std::vec::IntoIter<(PathBuf, Node)>)>,
}

impl<'a> Walk<'a> {
    fn new(node: &Node, open_folder: &'a OpenFolder<'a>, limits: &'a Limits) -> RusticResult<Self> {
        let first = match (node.is_dir(), &node.subtree) {
            (false, _) => vec![node.clone()],
            (true, Some(id)) => open_folder(id)?,
            (true, None) => Vec::new(),
        };
        let mut walk = Self { open_folder, limits, open: Vec::new() };
        walk.enter(PathBuf::new(), first);
        Ok(walk)
    }

    fn enter(&mut self, folder: PathBuf, nodes: Vec<Node>) {
        let names: Vec<_> = nodes.iter().map(|n| n.name().to_string_lossy().into_owned()).collect();
        let new = fitting_names(&names, self.limits.names);
        let nodes: Vec<_> = nodes.into_iter().zip(new).map(|(n, new)| (new.map_or_else(|| PathBuf::from(&*n.name()), PathBuf::from), n)).collect();
        self.open.push((folder, nodes.into_iter()));
    }
}

impl Iterator for Walk<'_> {
    type Item = RusticResult<(PathBuf, Node)>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (folder, nodes) = self.open.last_mut()?;
            let Some((name, node)) = nodes.next() else {
                self.open.pop();
                continue;
            };
            let path = folder.join(name);
            if let Some(id) = &node.subtree {
                match (self.open_folder)(id) {
                    Ok(inside) => self.enter(path.clone(), inside),
                    Err(e) => return Some(Err(e)),
                }
            }
            return Some(Ok((path, node)));
        }
    }
}

/// The new name for each name in one folder that cannot be used where the
/// folder is restored, `None` for one that stays. No two end up the same, and
/// a name that is fine is not changed to make room for one that is not.
fn fitting_names(names: &[String], drive: Names) -> Vec<Option<String>> {
    let mut new = vec![None; names.len()];
    if !drive.any() {
        return new;
    }
    // Upper and then lower case, and accents apart: rather two names too many
    // taken for the same than one too few.
    let nfd = icu_normalizer::DecomposingNormalizer::new_nfd();
    let key = |n: &str| if drive.alike { nfd.normalize(&n.to_uppercase()).to_lowercase() } else { n.to_string() };
    let fit = |n: &str| {
        let n = if drive.plain { plain_name(n) } else { n.to_string() };
        if drive.short { shortened(&n, 255) } else { n }
    };
    let mut taken = std::collections::HashSet::new();
    let fits: Vec<String> = names.iter().map(|n| fit(n)).collect();
    for odd in [false, true] {
        for i in (0..names.len()).filter(|&i| (fits[i] != names[i]) == odd) {
            let room = Path::new(&fits[i]).with_file_name(shortened(&fits[i], 240));
            let name = std::iter::once(fits[i].clone())
                .chain((2..).map(|n| numbered(if drive.short { &room } else { Path::new(&fits[i]) }, n).to_string_lossy().into_owned()))
                .find(|n| taken.insert(key(n)))
                .unwrap_or_default();
            new[i] = (name != names[i]).then_some(name);
        }
    }
    new
}

/// The name in at most `most` bytes, its extension kept.
fn shortened(name: &str, most: usize) -> String {
    if name.len() <= most {
        return name.to_string();
    }
    let end = Path::new(name).extension().map(|e| format!(".{}", e.to_string_lossy())).filter(|e| e.len() <= 20).unwrap_or_default();
    let mut cut = most - end.len();
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{end}", &name[..cut])
}

/// A name that Windows, and USB sticks made for it, can use.
fn plain_name(name: &str) -> String {
    let mut plain: String = name.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    if plain.ends_with(['.', ' ']) {
        plain.pop();
        plain.push('_');
    }
    let stem = plain.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && "123456789¹²³".contains(n));
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || port("COM") || port("LPT") {
        plain.insert(0, '_');
    }
    plain
}

/// `report.pdf` as `report (2).pdf`.
fn numbered(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem} ({n}){end}"))
}

// "He restoreth my soul: he leadeth me in the paths of righteousness for his name's sake." Psalm 23:3 (KJV)
/// Restore a point in time into `target`.
///
/// `snapshot` is an id (or `latest`), optionally followed by `:sub/path` to
/// restore just one folder or file. The local fast-restore copy is used when
/// it holds that point in time; otherwise the data is downloaded.
pub fn restore(
    config: &Config,
    plan: &Plan,
    snapshot: &str,
    target: &Path,
    sink: Arc<dyn EventSink>,
) -> Result<RestoreReport> {
    let sink = crate::logfile::tee(sink, &plan.name);
    crate::logfile::record(
        &plan.name,
        &format!("restore of {snapshot} into {}", target.display()),
        |r: &RestoreReport| format!("{} files, {} bytes, from {:?}", r.files, r.bytes, r.source),
        || restore_inner(config, plan, snapshot, target, sink),
    )
}

/// `latest` by its id: asked of the engine, it passes over a damaged one in silence.
fn newest(config: &Config, plan: &Plan, snapshot: &str, sink: &Arc<dyn EventSink>) -> String {
    let (id, sub) = snapshot.split_once(':').map_or((snapshot, None), |(id, sub)| (id, Some(sub)));
    let (true, Ok(points)) = (id == "latest", list_snapshots(config, plan, sink.clone())) else { return snapshot.into() };
    let Some(newest) = points.last() else { return snapshot.into() };
    sub.map_or(newest.id.clone(), |sub| format!("{}:{sub}", newest.id))
}

fn restore_inner(
    config: &Config,
    plan: &Plan,
    snapshot: &str,
    target: &Path,
    sink: Arc<dyn EventSink>,
) -> Result<RestoreReport> {
    let password = secrets::get_password(&plan.name)?;
    let snapshot = &newest(config, plan, snapshot, &sink);
    let tag = plan_tag(plan.tag_name());
    let _awake = config.settings.keep_awake.then(crate::awake::hold);
    let fresh = !target.exists() || folder_is_empty(target);

    if let Some(local) = plan.fast_restore.as_ref().filter(|p| p.exists()) {
        let local_snap = fast_equivalent(config, plan, &password, snapshot, &sink);
        if let Some(local_snap) = local_snap {
            sink.emit(Event::Info { message: "Restoring from the fast-restore copy (no download)".into() });
            match restore_from(
                config.dir(),
                &path_str(local)?,
                &BTreeMap::new(),
                &password,
                &local_snap,
                &tag,
                target,
                &sink,
            ) {
                Ok((id, files, dirs, bytes, renamed)) => {
                    return Ok(RestoreReport {
                        snapshot: id,
                        source: RestoreSource::FastRestore,
                        target: target.to_path_buf(),
                        files,
                        dirs,
                        bytes,
                        renamed,
                    })
                }
                Err(e @ Error::NotEnoughSpace { .. }) => return Err(e),
                Err(e) => sink.emit(Event::Warning {
                    message: format!("fast-restore copy could not be used ({e}); downloading instead"),
                }),
            }
        }
    }

    sink.emit(Event::Info { message: "Restoring from the destination".into() });
    let mut road = home_road(plan);
    let mut attempt = 0;
    let (id, files, dirs, bytes, renamed) = loop {
        attempt += 1;
        let place = location(plan, &road)?;
        let from = || restore_from(config.dir(), &place, &plan.destination_options, &password, snapshot, &tag, target, &sink);
        match crate::mend::looking_around_damage(config.dir(), &place, &plan.destination_options, &password, &sink, from) {
            // The backup's drive or the connection went away half-way. Files that
            // were being written look whole and are not, so the restore waits
            // for the destination and carries on: what is there is read, not trusted.
            Err(Error::Unfinished(why)) => {
                let wait_secs = backoff_secs(attempt);
                if attempt < RESTORE_TRIES && target.is_dir() {
                    road = None;
                    sink.emit(Event::Retrying { attempt, max_attempts: RESTORE_TRIES, wait_secs, reason: why.clone() });
                    if crate::control::sleep(Duration::from_secs(wait_secs)) && wait_for_destination(plan, &sink) {
                        sink.emit(Event::Info { message: "Restoring from the destination".into() });
                        continue;
                    }
                }
                if crate::control::stopping() {
                    return Err(Error::Stopped);
                }
                let why = if !target.is_dir() {
                    "the folder being restored into is no longer there".to_string()
                } else if !destination_available(plan) {
                    "the backup's drive or the connection went away".to_string()
                } else {
                    why
                };
                // A folder where a file goes, or the other way round: again would end the same.
                let in_the_way = why.contains("File exists") || why.contains("Is a directory") || why.contains("Not a directory");
                let next = if fresh {
                    "Delete that folder and restore again"
                } else if in_the_way {
                    "Something there is in the way of a file or folder of the same name. Restore into an empty folder"
                } else {
                    "Restore again the same way to finish it"
                };
                return Err(Error::Unfinished(format!("{why}. Some files in {} are not complete. {next}", target.display())));
            }
            other => break other?,
        }
    };
    Ok(RestoreReport {
        snapshot: id,
        source: RestoreSource::Destination,
        target: target.to_path_buf(),
        files,
        dirs,
        bytes,
        renamed,
    })
}

/// Find the fast-restore snapshot holding the same files as `snapshot` at the destination.
fn fast_equivalent(
    config: &Config,
    plan: &Plan,
    password: &str,
    snapshot: &str,
    sink: &Arc<dyn EventSink>,
) -> Option<String> {
    let (snap_id, sub) = snapshot.split_once(':').unwrap_or((snapshot, ""));
    let local = plan.fast_restore.as_ref()?;
    let local_snaps =
        snapshots_in(config.dir(), plan, &path_str(local).ok()?, &BTreeMap::new(), password, sink).ok()?;
    // The id may already belong to the fast-restore copy itself: browsing and
    // the list of file versions read from that copy when it exists, and hand
    // out its ids. Use it directly.
    if snap_id != "latest" {
        if let Some(own) = local_snaps.iter().find(|s| s.id.to_string().starts_with(snap_id)) {
            let id = own.id.to_string();
            return Some(if sub.is_empty() { id } else { format!("{id}:{sub}") });
        }
    }
    let remote_snaps = snapshots_in(
        config.dir(),
        plan,
        &plan.destination,
        &plan.destination_options,
        password,
        sink,
    )
    .ok();
    let wanted = match (&remote_snaps, snap_id) {
        (Some(remote), "latest") => run_tag_of(remote.last()?)?,
        (Some(remote), id) => run_tag_of(remote.iter().find(|s| s.id.to_string().starts_with(id))?)?,
        // Destination unreachable: fall back to the newest local copy for "latest".
        (None, "latest") => run_tag_of(local_snaps.last()?)?,
        (None, _) => return None,
    };
    let found = local_snaps
        .iter()
        .rev()
        .find(|s| run_tag_of(s).as_deref() == Some(wanted.as_str()))?;
    let id = found.id.to_string();
    Some(if sub.is_empty() { id } else { format!("{id}:{sub}") })
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    /// True when no errors were found (warnings do not put data at risk).
    pub ok: bool,
    pub destination_problems: Vec<String>,
    pub fast_restore_problems: Vec<String>,
    /// Oddities that do not affect the safety of the data.
    pub warnings: Vec<String>,
    /// True when every stored byte was read back and checked, not just the structure.
    pub read_data: bool,
}

/// How much of the stored data a check reads back.
#[derive(Clone, Copy, PartialEq)]
enum Reading {
    Nothing,
    /// Some, picked at random each time.
    Part,
    All,
}

/// What the weekly check reads back: minutes on a slow share, not hours.
const QUICK_CHECK_BYTES: u64 = 300_000_000;

fn check_one(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    read: Reading,
    sink: &Arc<dyn EventSink>,
) -> Result<(Vec<String>, Vec<String>)> {
    let opts = match read {
        Reading::Nothing => CheckOptions::default(),
        Reading::Part => CheckOptions::default().read_data(true).read_data_subset(ReadSubsetOption::Size(QUICK_CHECK_BYTES)),
        Reading::All => CheckOptions::default().read_data(true),
    };
    // A drive that is away has no damage. (Its empty place would look like a backup without a key.)
    if !exists(config_dir, location, options)? {
        match open(config_dir, location, options, password, sink) {
            Err(Error::Invalid(why)) if why.starts_with(CONFIG_GONE) => return Ok((vec![why], Vec::new())),
            opened => drop(opened?),
        }
    }
    // Read where the backup is: the engine looks at its copies on this computer.
    let bad = match crate::mend::damaged(location, options) {
        Err(Error::Invalid(why)) if why == crate::mend::NO_KEY => return Ok((vec![why], Vec::new())),
        bad => bad?,
    };
    let mut errors = crate::mend::in_words(&bad);
    let look = || open(config_dir, location, options, password, sink)?.check(opts.clone()).map_err(engine_err);
    // With one of them damaged, the rest is still looked at, as far as it can be.
    let results = match crate::mend::around_damage(config_dir, location, options, password, sink, look) {
        Err(Error::Stopped) => return Err(Error::Stopped),
        Err(e) if !bad.is_empty() => {
            errors.push(format!("the stored pieces themselves could not be checked: {e}"));
            return Ok((errors, Vec::new()));
        }
        // The one file without a checksum of its own: it says who may open the backup, and is not to be opened itself.
        Err(e) if [CANNOT_DECRYPT, "too short"].iter().any(|k| e.to_string().contains(k)) => return Ok((vec![format!("the backup cannot be opened as it is stored: {e}")], Vec::new())),
        done => done?,
    };
    let mut warnings = Vec::new();
    for (level, e) in &results.0 {
        if format!("{level:?}") == "Error" {
            errors.push(e.to_string());
        } else {
            warnings.push(e.to_string());
        }
    }
    Ok((errors, warnings))
}

// "Be thou diligent to know the state of thy flocks, and look well to thy herds." Proverbs 27:23 (KJV)
/// Verify the backup is intact. `read_data` reads every stored byte back (slow, thorough).
pub fn check(config: &Config, plan: &Plan, read_data: bool, sink: Arc<dyn EventSink>) -> Result<CheckReport> {
    check_as(config, plan, if read_data { Reading::All } else { Reading::Nothing }, sink)
}

/// The check GBackup makes by itself: is everything there, and is a part of it, read back, intact?
pub fn quick_check(config: &Config, plan: &Plan, sink: Arc<dyn EventSink>) -> Result<CheckReport> {
    // Tests with a slow destination: long enough to be seen, and to be stopped.
    for _ in 0..crate::upload::crawl().map_or(0, |_| 120) {
        if !crate::control::stopping() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    let result = check_as(config, plan, Reading::Part, sink);
    // One that was stopped is no failure; it is made another time.
    if let (Err(e), false) = (&result, crate::control::stopping()) {
        let mut state = config.state(&plan.name);
        state.last_check_error = Some(e.to_string());
        let _ = config.save_state(&plan.name, &state);
    }
    result
}

fn check_as(config: &Config, plan: &Plan, read: Reading, sink: Arc<dyn EventSink>) -> Result<CheckReport> {
    let sink = crate::logfile::tee(sink, &plan.name);
    crate::logfile::record(
        &plan.name,
        match read {
            Reading::All => "verify (every byte)",
            Reading::Part => "weekly check (all there, a part read back)",
            Reading::Nothing => "verify (structure)",
        },
        |r: &CheckReport| {
            if r.ok {
                format!("intact, {} notes", r.warnings.len())
            } else {
                format!("PROBLEMS: {}", [r.destination_problems.clone(), r.fast_restore_problems.clone()].concat().join("; "))
            }
        },
        || check_inner(config, plan, read, sink),
    )
}

/// How the engine words a piece of the backup it could not read.
pub(crate) const UNREAD: &str = "error reading pack ";

/// A piece that could not be read is not a damaged one: the drive or the
/// connection may only have gone away for a while (a laptop that slept). Once
/// the destination is back, each such piece is read again and held against its
/// checksum, which is its name. Only what is then wrong, gone, or unreadable
/// with the drive connected is a problem.
#[doc(hidden)]
pub fn read_again(plan: &Plan, problems: Vec<String>, sink: &Arc<dyn EventSink>) -> Result<Vec<String>> {
    use rustic_core::{FileType, ReadBackend};
    use sha2::{Digest, Sha256};
    let (unread, mut problems): (Vec<String>, Vec<String>) = problems.into_iter().partition(|p| p.starts_with(UNREAD));
    let unread: std::collections::BTreeSet<&str> = unread.iter().filter_map(|p| p[UNREAD.len()..].split_whitespace().next()).collect();
    if unread.is_empty() {
        return Ok(problems);
    }
    let gone = || {
        Error::Invalid(format!(
            "the check could not finish: {} stored pieces could not be read, because the backup's drive or the connection went away. Nothing was found damaged. Verify again when it is connected",
            unread.len()
        ))
    };
    let stopped = |e: Error| if crate::control::stopping() { Error::Stopped } else { e };
    sink.emit(Event::Info { message: "Reading again what could not be read".into() });
    if !wait_for_destination(plan, sink) {
        return Err(stopped(gone()));
    }
    let store = stored(&plan.destination, &plan.destination_options)?.repository();
    let stored = store.list(FileType::Pack).map_err(|_| gone())?;
    let mut seen = 0;
    for id in stored.iter().filter(|id| unread.iter().any(|short| id.to_hex().starts_with(short))) {
        if crate::control::stopping() {
            return Err(Error::Stopped);
        }
        seen += 1;
        match store.read_full(FileType::Pack, id) {
            Ok(data) if Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect::<String>() == &*id.to_hex() => {}
            Ok(_) => problems.push(format!("pack {id}: what is stored is not what was written")),
            Err(_) if !destination_available(plan) => return Err(gone()),
            Err(e) => problems.push(format!("pack {id} cannot be read although the destination is connected: {}", e.display_log())),
        }
    }
    if seen < unread.len() {
        problems.push(format!("{} stored pieces are missing", unread.len() - seen));
    }
    Ok(problems)
}

fn check_inner(config: &Config, plan: &Plan, read: Reading, sink: Arc<dyn EventSink>) -> Result<CheckReport> {
    let password = secrets::get_password(&plan.name)?;
    // Reading everything back takes hours: a computer that sleeps meanwhile loses the destination.
    let _awake = (config.settings.keep_awake && read == Reading::All).then(crate::awake::hold);
    let road = home_road(plan);
    let (destination_problems, mut warnings) = check_one(
        config.dir(),
        &location(plan, &road)?,
        &plan.destination_options,
        &password,
        read,
        &sink,
    )?;
    let mut destination_problems = read_again(plan, destination_problems, &sink)?;
    // What was called finished must be there.
    let last = || config.state(&plan.name).last_snapshot;
    if let Some(newest) = last().filter(|_| destination_problems.is_empty()) {
        let there = snapshots_in(config.dir(), plan, &location(plan, &road)?, &plan.destination_options, &password, &sink)?;
        // (A backup that ended just now has a newer one on record.)
        if !there.iter().any(|s| s.id.to_string() == newest) && last().as_ref() == Some(&newest) {
            crate::mend::readable(&location(plan, &road)?)?;
            destination_problems.push("the last backup that was called finished is not there".into());
        }
    }
    let fast_restore_problems = match plan.fast_restore.as_ref().filter(|p| p.exists()) {
        Some(local) => {
            let (errors, w) = check_one(
                config.dir(),
                &path_str(local)?,
                &BTreeMap::new(),
                &password,
                read,
                &sink,
            )?;
            warnings.extend(w);
            errors
        }
        None => Vec::new(),
    };
    let ok = destination_problems.is_empty() && fast_restore_problems.is_empty();
    let mut state = config.state(&plan.name);
    state.last_check_error = None;
    if ok {
        match read {
            Reading::All => state.last_verified_unix = Some(now_unix()),
            Reading::Part => state.last_check_unix = Some(now_unix()),
            // Nothing was read back: that proves too little to be shown as a check.
            Reading::Nothing => {}
        }
        // Only reading everything again clears what an earlier look had found.
        if read == Reading::All {
            state.check_problem = None;
            state.check_problem_unix = None;
        }
    } else {
        damage_found(&mut state, [destination_problems.clone(), fast_restore_problems.clone()].concat().join("; "));
    }
    config.save_state(&plan.name, &state)?;
    Ok(CheckReport { ok, destination_problems, fast_restore_problems, warnings, read_data: read == Reading::All })
}

// ---------------------------------------------------------------------------
// Cleaning up old points in time
// ---------------------------------------------------------------------------

/// Never fewer than this many of the newest points in time are kept, whatever
/// the rule says.
const ALWAYS_KEEP_NEWEST: i32 = 3;

fn keep_options(retention: Retention) -> Option<KeepOptions> {
    let span = |hours: i64| rustic_core::jiff::Span::new().hours(hours);
    match retention {
        Retention::KeepAll => None,
        Retention::Smart => Some(
            KeepOptions::default()
                .keep_last(ALWAYS_KEEP_NEWEST)
                .keep_within(span(48))
                .keep_daily(30)
                .keep_weekly(52)
                .keep_monthly(-1),
        ),
        Retention::Recent { days, weeks } => Some(
            KeepOptions::default()
                .keep_last(ALWAYS_KEEP_NEWEST)
                .keep_daily(days as i32)
                .keep_weekly(weeks as i32),
        ),
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CleanupReport {
    /// Points in time this plan has (before cleaning).
    pub total: usize,
    /// How many the rule keeps.
    pub kept: usize,
    /// How many the rule removes (or would remove, for a preview).
    pub removed: usize,
    /// Dates of the removed ones, newest first (unix seconds).
    pub removed_times: Vec<i64>,
    /// True when this was only a preview and nothing was changed.
    pub preview: bool,
    /// True when unused data was also cleared out of the destination.
    pub space_reclaimed: bool,
}

/// The brake on every clean-up: what this computer made last must be there to be seen.
const NOT_ON_THE_LIST: &str = "the clean-up was stopped";

fn cleanup_one(
    config_dir: &Path,
    plan: &Plan,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    preview: bool,
    reclaim: bool,
    just_made: Option<&str>,
    sink: &Arc<dyn EventSink>,
) -> Result<CleanupReport> {
    let Some(keep) = keep_options(plan.retention) else {
        return Ok(CleanupReport { preview, ..Default::default() });
    };
    let tag = plan_tag(plan.tag_name());
    let all = all_points(config_dir, location, options, password, sink)?;
    if let Some(known) = just_made.filter(|id| !preview && !all.iter().any(|s| s.id.to_string() == **id)) {
        return Err(Error::Invalid(format!("{NOT_ON_THE_LIST} and nothing was deleted: the newest point in time ({}) is not to be seen where the backup is kept. Press Verify", &known[..known.len().min(8)])));
    }
    let repo = open(config_dir, location, options, password, sink)?;
    // Only this plan's own points in time are ever considered.
    let snaps: Vec<SnapshotFile> = all
        .into_iter()
        .filter(|s| s.tags.contains(&tag))
        .collect();
    let total = snaps.len();
    let now = rustic_core::jiff::Zoned::now();
    // Dated ahead of now by a wrong clock: kept, and not counted, or they would push today's out.
    let ahead = now.timestamp().as_second() + 3600;
    // The rule is applied to each computer's points in time separately, so two
    // computers that share a backup never thin out each other's history.
    let mut by_host: BTreeMap<String, Vec<SnapshotFile>> = BTreeMap::new();
    for snap in snaps.into_iter().filter(|s| s.time.timestamp().as_second() <= ahead) {
        by_host.entry(snap.hostname.clone()).or_default().push(snap);
    }
    let mut decided = Vec::new();
    for (_, group) in by_host {
        decided.extend(keep.apply(group, &now).map_err(engine_err)?);
    }
    let mut doomed: Vec<&SnapshotFile> = decided.iter().filter(|d| !d.keep).map(|d| &d.snapshot).collect();
    doomed.sort_by_key(|s| std::cmp::Reverse(s.time.timestamp()));
    let mut report = CleanupReport {
        total,
        kept: total - doomed.len(),
        removed: doomed.len(),
        removed_times: doomed.iter().map(|s| s.time.timestamp().as_second()).collect(),
        preview,
        space_reclaimed: false,
    };
    // Belt and braces: a rule must never empty a backup.
    if report.kept == 0 && total > 0 {
        return Err(Error::Invalid("the keep rule would remove every point in time; nothing was changed".into()));
    }
    if preview {
        return Ok(report);
    }
    if !doomed.is_empty() {
        let ids: Vec<_> = doomed.iter().map(|s| s.id).collect();
        repo.delete_snapshots(&ids).map_err(engine_err)?;
    }
    // By lists that stand in for damaged ones nothing is thrown away.
    if reclaim && total > 0 && crate::mend::worked_around(location).is_none() {
        sink.emit(Event::Info { message: "Clearing out data that is no longer needed".into() });
        let opts = PruneOptions::default();
        let prune_plan = repo.prune_plan(&opts).map_err(engine_err)?;
        if prune_plan.stats.blobs_sum().used == 0 {
            return Err(Error::Invalid(format!("{NOT_ON_THE_LIST}, because it would have cleared out the data of the whole backup. Press Verify")));
        }
        repo.prune(&opts, prune_plan).map_err(engine_err)?;
        report.space_reclaimed = true;
    }
    Ok(report)
}

/// Days between passes that clear unused data out of the destination.
const RECLAIM_EVERY_DAYS: i64 = 7;

// "A time to get, and a time to lose; a time to keep, and a time to cast away;" Ecclesiastes 3:6 (KJV)
/// Apply the plan's keep rule. With `preview` nothing is changed and the
/// report says what would happen. Removal only ever touches this plan's own
/// points in time, and the newest ones are always kept.
pub fn clean_up(config: &Config, plan: &Plan, preview: bool, sink: Arc<dyn EventSink>) -> Result<CleanupReport> {
    // A preview changes nothing and needs no lock; a real clean-up does.
    let _lock = if preview { None } else { Some(plan_lock(config, &plan.name)?) };
    clean_up_locked(config, plan, preview, sink)
}

/// The clean-up itself, for callers that already hold the plan's lock.
fn clean_up_locked(config: &Config, plan: &Plan, preview: bool, sink: Arc<dyn EventSink>) -> Result<CleanupReport> {
    if plan.retention == Retention::KeepAll {
        return Ok(CleanupReport { preview, ..Default::default() });
    }
    // Two made so before 0.7.30: thinning one out would take the other's points in time.
    // (As it stands in the settings: a backup made over the home network carries another address.)
    let as_set = config.plan(&plan.name).unwrap_or(plan);
    if let Some(other) = config.plans.iter().find(|p| p.name != plan.name && p.shares_points_with(as_set)) {
        sink.emit(Event::Warning { message: format!("\"{}\" keeps its points in time under the same name in the same folder, so nothing was thinned out. Remove the newer of the two from GBackup, leave its files, and set it up again in another folder", other.name) });
        return Ok(CleanupReport { preview, ..Default::default() });
    }
    if preview {
        return clean_up_inner(config, plan, true, sink);
    }
    let sink = crate::logfile::tee(sink, &plan.name);
    crate::logfile::record(
        &plan.name,
        &format!("clean-up ({})", plan.retention.short()),
        |r: &CleanupReport| format!("removed {} of {} points in time, kept {}, space reclaimed: {}", r.removed, r.total, r.kept, r.space_reclaimed),
        || clean_up_inner(config, plan, false, sink),
    )
}

fn clean_up_inner(config: &Config, plan: &Plan, preview: bool, sink: Arc<dyn EventSink>) -> Result<CleanupReport> {
    let password = secrets::get_password(&plan.name)?;
    let state = config.state(&plan.name);
    let due = state.last_cleanup_unix.is_none_or(|t| now_unix() - t >= RECLAIM_EVERY_DAYS * 86_400);
    let report = cleanup_one(
        config.dir(),
        plan,
        &plan.destination,
        &plan.destination_options,
        &password,
        preview,
        !preview && due,
        state.last_snapshot.as_deref(),
        &sink,
    );
    let report = match report {
        Err(Error::Invalid(why)) if why.starts_with(NOT_ON_THE_LIST) && !preview => {
            // Said on the page too, not only in the log.
            let mut now = config.state(&plan.name);
            damage_found(&mut now, why.clone());
            config.save_state(&plan.name, &now)?;
            return Err(Error::Invalid(why));
        }
        report => report?,
    };
    if !preview {
        if let Some(local) = plan.fast_restore.as_ref().filter(|p| p.exists()) {
            // The local copy follows the same rule; a problem here is not fatal.
            if let Err(e) = cleanup_one(config.dir(), plan, &path_str(local)?, &BTreeMap::new(), &password, false, due, None, &sink) {
                sink.emit(Event::Warning { message: format!("fast-restore copy not cleaned up: {e}") });
            }
        }
        if report.space_reclaimed {
            // Read again: a check may have found damage meanwhile, and that must stay.
            let mut state = config.state(&plan.name);
            state.last_cleanup_unix = Some(now_unix());
            config.save_state(&plan.name, &state)?;
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// Looking inside a point in time
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub name: String,
    /// Full path inside the backup; pass it back to browse deeper or to restore.
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified_unix: Option<i64>,
}

fn entry_of(parent: &Path, node: &rustic_core::repofile::Node) -> Entry {
    Entry {
        name: node.name().to_string_lossy().into_owned(),
        path: parent.join(node.name()).to_string_lossy().into_owned(),
        is_dir: node.is_dir(),
        size: node.meta.size,
        modified_unix: node.meta.mtime.as_ref().map(|t| t.as_second()),
    }
}

/// Where a plan's points in time can be read from quickest: the local
/// fast-restore copy when it exists, otherwise the destination.
fn reading_place(plan: &Plan) -> Result<(String, BTreeMap<String, String>, bool)> {
    Ok(match plan.fast_restore.as_ref().filter(|p| p.join("config").is_file()) {
        Some(local) => (path_str(local)?, BTreeMap::new(), true),
        None => (plan.destination.clone(), plan.destination_options.clone(), false),
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Listing {
    pub snapshot: String,
    pub time_unix: i64,
    /// The folder being shown.
    pub path: String,
    /// The top folder of this backup (browsing cannot go above it).
    pub root: String,
    pub entries: Vec<Entry>,
}

/// Open the snapshot `snapshot` (id or `latest`) for a plan in whichever copy
/// is quickest to read, matching fast-restore snapshots to destination ones.
fn open_for_reading(
    config: &Config,
    plan: &Plan,
    snapshot: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<(Repository<rustic_core::IndexedFullStatus>, SnapshotFile)> {
    let password = secrets::get_password(&plan.name)?;
    let snapshot = &newest(config, plan, snapshot, sink);
    let tag = plan_tag(plan.tag_name());
    let (snap_id, _) = snapshot.split_once(':').unwrap_or((snapshot, ""));
    let (location, options, local) = reading_place(plan)?;
    if local {
        if let Some(local_id) = fast_equivalent(config, plan, &password, snap_id, sink) {
            if let Ok(repo) = open_indexed(config.dir(), &location, &options, &password, sink) {
                if let Ok(snap) = repo.get_snapshot_from_str(&local_id, |s| s.tags.contains(&tag)) {
                    return Ok((repo, snap));
                }
            }
        }
    }
    let repo = open_indexed(config.dir(), &plan.destination, &plan.destination_options, &password, sink)?;
    let snap = repo
        .get_snapshot_from_str(snap_id, |s| s.tags.contains(&tag))
        .map_err(engine_err)?;
    Ok((repo, snap))
}

fn snapshot_root(snap: &SnapshotFile) -> String {
    let paths: Vec<&String> = snap.paths.iter().collect();
    match paths.as_slice() {
        [only] => tree_path(only),
        _ => "/".to_string(),
    }
}

/// Where a backed-up folder sits inside the backup, as this computer has to
/// ask for it. A backup made on Windows records `C:\Users\Sam\Documents` and
/// keeps it as C / Users / Sam / Documents; a Mac or Linux computer reading
/// that backup must ask for `/C/Users/Sam/Documents`, or it finds nothing.
fn tree_path(stored: &str) -> String {
    let b = stored.as_bytes();
    let windows_made = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    if cfg!(windows) || !windows_made {
        return stored.to_string();
    }
    format!("/{}/{}", stored[..1].to_string(), stored[3..].replace('\\', "/"))
}

// "For this my son was dead, and is alive again; he was lost, and is found. And they began to be merry."
// Luke 15:24 (KJV)
/// List one folder inside a point in time. `path` of None starts at the top
/// folder of the backup.
pub fn browse(config: &Config, plan: &Plan, snapshot: &str, path: Option<&str>, sink: Arc<dyn EventSink>) -> Result<Listing> {
    let password = secrets::get_password(&plan.name)?;
    crate::mend::looking_around_damage(config.dir(), &plan.destination, &plan.destination_options, &password, &sink, || browse_plain(config, plan, snapshot, path, sink.clone()))
}

fn browse_plain(config: &Config, plan: &Plan, snapshot: &str, path: Option<&str>, sink: Arc<dyn EventSink>) -> Result<Listing> {
    let (repo, snap) = open_for_reading(config, plan, snapshot, &sink)?;
    let root = snapshot_root(&snap);
    let path = path.filter(|p| !p.is_empty()).map(str::to_string).unwrap_or_else(|| root.clone());
    let node = repo.node_from_snapshot_and_path(&snap, &path).map_err(engine_err)?;
    let mut entries = match node.subtree {
        Some(tree_id) => repo
            .get_tree(&tree_id)
            .map_err(engine_err)?
            .nodes
            .iter()
            .map(|n| entry_of(Path::new(&path), n))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(Listing {
        snapshot: snap.id.to_string(),
        time_unix: snap.time.timestamp().as_second(),
        path,
        root,
        entries,
    })
}

/// Find files and folders whose name contains `text` (ignoring case) inside a
/// point in time. Stops after `limit` matches.
pub fn find(config: &Config, plan: &Plan, snapshot: &str, text: &str, limit: usize, sink: Arc<dyn EventSink>) -> Result<Vec<Entry>> {
    let password = secrets::get_password(&plan.name)?;
    crate::mend::looking_around_damage(config.dir(), &plan.destination, &plan.destination_options, &password, &sink, || find_plain(config, plan, snapshot, text, limit, sink.clone()))
}

fn find_plain(config: &Config, plan: &Plan, snapshot: &str, text: &str, limit: usize, sink: Arc<dyn EventSink>) -> Result<Vec<Entry>> {
    let needle = text.to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let (repo, snap) = open_for_reading(config, plan, snapshot, &sink)?;
    let root = snapshot_root(&snap);
    let node = repo.node_from_snapshot_and_path(&snap, &root).map_err(engine_err)?;
    let mut out = Vec::new();
    for item in repo.ls(&node, &LsOptions::default()).map_err(engine_err)? {
        let (rel, node) = item.map_err(engine_err)?;
        if node.name().to_string_lossy().to_lowercase().contains(&needle) {
            let full = Path::new(&root).join(&rel);
            out.push(Entry {
                name: node.name().to_string_lossy().into_owned(),
                path: full.to_string_lossy().into_owned(),
                is_dir: node.is_dir(),
                size: node.meta.size,
                modified_unix: node.meta.mtime.as_ref().map(|t| t.as_second()),
            });
            if out.len() >= limit {
                break;
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct FileVersion {
    pub snapshot: String,
    pub time_unix: i64,
    pub size: u64,
    pub modified_unix: Option<i64>,
}

/// Every distinct version of one file across a plan's points in time, newest
/// first. Consecutive backups where the file did not change are folded into one.
pub fn file_versions(config: &Config, plan: &Plan, path: &str, sink: Arc<dyn EventSink>) -> Result<Vec<FileVersion>> {
    let password = secrets::get_password(&plan.name)?;
    crate::mend::looking_around_damage(config.dir(), &plan.destination, &plan.destination_options, &password, &sink, || file_versions_plain(config, plan, path, false, sink.clone())).or_else(|e| {
        // Gone for good, nothing can stand in for it: the versions in the other points are still shown.
        if unread(&e) { file_versions_plain(config, plan, path, true, sink.clone()) } else { Err(e) }
    })
}

/// Something of the backup could not be read, as against: is not there to be found.
fn unread(e: &Error) -> bool {
    let text = e.to_string();
    ["not found in index", "cryptographic", "aead::Error", NOT_READABLE].iter().any(|k| text.contains(k))
}

fn file_versions_plain(config: &Config, plan: &Plan, path: &str, pass_over: bool, sink: Arc<dyn EventSink>) -> Result<Vec<FileVersion>> {
    let password = secrets::get_password(&plan.name)?;
    let tag = plan_tag(plan.tag_name());
    let (mut location, mut options, local) = reading_place(plan)?;
    // The fast-restore copy may have been switched on later, or be behind:
    // then the destination knows versions it does not.
    if local && destination_available(plan) {
        let here = fast_trees(config, plan, &password, &sink);
        let all = snapshots_in(config.dir(), plan, &plan.destination, &plan.destination_options, &password, &sink);
        if all.is_ok_and(|all| all.iter().any(|s| run_tag_of(s).is_none_or(|t| !here.contains(&t)))) {
            (location, options) = (plan.destination.clone(), plan.destination_options.clone());
        }
    }
    let all = all_points(config.dir(), &location, &options, &password, &sink)?;
    let repo = open_indexed(config.dir(), &location, &options, &password, &sink)?;
    let mut snaps: Vec<SnapshotFile> = all
        .into_iter()
        .filter(|s| s.tags.contains(&tag))
        .collect();
    snaps.sort_by_key(|s| s.time.timestamp());
    let mut points_unread = 0;
    let mut versions: Vec<(FileVersion, Vec<String>)> = Vec::new();
    for snap in &snaps {
        let node = match repo.node_from_snapshot_and_path(snap, path).map_err(engine_err) {
            Ok(node) => node,
            // Not in this point: no version from then. But what cannot be read is not passed over.
            Err(e) if unread(&e) && !pass_over => return Err(e),
            Err(e) if unread(&e) => {
                points_unread += 1;
                continue;
            }
            Err(_) => continue,
        };
        if node.is_dir() {
            continue;
        }
        // The list of content pieces identifies the exact contents of the file.
        let content: Vec<String> = node.content.iter().flatten().map(|id| id.to_string()).collect();
        if versions.last().is_some_and(|(_, c)| *c == content) {
            continue;
        }
        versions.push((
            FileVersion {
                snapshot: snap.id.to_string(),
                time_unix: snap.time.timestamp().as_second(),
                size: node.meta.size,
                modified_unix: node.meta.mtime.as_ref().map(|t| t.as_second()),
            },
            content,
        ));
    }
    if points_unread > 0 {
        sink.emit(Event::Warning { message: format!("{points_unread} points in time could not be read here. Versions of the file from then are not shown") });
    }
    Ok(versions.into_iter().rev().map(|(v, _)| v).collect())
}

// "And I will restore to you the years that the locust hath eaten" Joel 2:25 (KJV)

/// The folder a recovery drive keeps everything in.
pub const RECOVERY_FOLDER: &str = "GBackup Recovery";
const RECOVERY_BACKUP: &str = "backup";
const RECOVERY_DETAILS: &str = "backup-details.json";

/// What making (or updating) a recovery drive did.
#[derive(Debug, Clone, Serialize)]
pub struct RecoveryDriveReport {
    /// The `GBackup Recovery` folder on the drive.
    pub folder: PathBuf,
    /// Points in time now on the drive.
    pub points_in_time: usize,
    /// How many of them this run added.
    pub points_added: usize,
    /// Space the copy of the backup uses on the drive.
    pub bytes: u64,
    /// Whether a copy of the GBackup app was put on the drive too.
    pub app_included: bool,
}

/// Put everything needed to get files back onto a drive: a full copy of the
/// backup with its whole history, a copy of GBackup itself, and plain
/// instructions. The drive then restores on any computer with nothing else,
/// no network and no storage box. The recovery password is never written to
/// the drive. Running it again brings the drive up to date.
pub fn make_recovery_drive(config: &Config, plan: &Plan, drive: &Path, sink: Arc<dyn EventSink>) -> Result<RecoveryDriveReport> {
    crate::logfile::record(
        &plan.name,
        &format!("recovery drive at {}", drive.display()),
        |r: &RecoveryDriveReport| format!("{} points in time on the drive ({} added), {} bytes", r.points_in_time, r.points_added, r.bytes),
        || {
            let sink = crate::logfile::tee(sink, &plan.name);
            let _lock = plan_lock(config, &plan.name)?;
            if !drive.is_dir() {
                return Err(Error::Invalid(format!("{} is not a folder that is connected right now", drive.display())));
            }
            let folder = if drive.file_name().is_some_and(|n| n == RECOVERY_FOLDER) { drive.to_path_buf() } else { drive.join(RECOVERY_FOLDER) };
            let copy = folder.join(RECOVERY_BACKUP);
            let copy_location = path_str(&copy)?;
            if Path::new(&plan.destination) == copy || Path::new(&plan.destination).starts_with(&folder) {
                return Err(Error::Invalid("that is where this backup already lives; choose a different drive".into()));
            }
            let password = secrets::get_password(&plan.name)?;

            // Read from the destination; if it cannot be reached, the
            // fast-restore copy on this computer has the same points in time.
            let (location, options) = if destination_available(plan) {
                (plan.destination.clone(), plan.destination_options.clone())
            } else if let Some(local) = plan.fast_restore.as_ref().filter(|p| p.join("config").is_file()) {
                (path_str(local)?, BTreeMap::new())
            } else {
                return Err(Error::Invalid("the backup destination is not connected, so there is nothing to copy from".into()));
            };

            // A first copy needs about as much room as the backup itself.
            if !copy.join("config").is_file() {
                if let Some(local) = local_parent(&location).map(|_| Path::new(&location)).filter(|p| p.is_dir()) {
                    let needed = space::dir_size(local);
                    let free = space::free_space(drive).unwrap_or(u64::MAX);
                    if needed.saturating_add(64 * 1024 * 1024) > free {
                        return Err(Error::Invalid(format!(
                            "not enough room on that drive: the backup is {} and the drive has {} free",
                            crate::human::bytes(needed),
                            crate::human::bytes(free)
                        )));
                    }
                }
            }

            let started = copy.join("config").is_file();
            std::fs::create_dir_all(&copy)?;
            init_one(config.dir(), &copy_location, &BTreeMap::new(), &password)?;
            if started {
                // What was lost there, or cut off half-way last time, goes off the list and is copied again.
                recover_interrupted(config.dir(), &copy_location, &BTreeMap::new(), &password, &sink)?;
            }

            sink.emit(Event::Info { message: "Reading the backup".into() });
            let tag = plan_tag(plan.tag_name());
            let copied = |all: bool| {
                let snaps = all_points(config.dir(), &location, &options, &password, &sink)?;
                let source = open_indexed(config.dir(), &location, &options, &password, &sink)?;
                let snaps: Vec<SnapshotFile> = snaps.into_iter().filter(|s| s.tags.contains(&tag)).collect();
                if snaps.is_empty() {
                    return Err(Error::Invalid("this backup has no points in time yet; run a backup first".into()));
                }
                let target = open(config.dir(), &copy_location, &BTreeMap::new(), &password, &sink)?.to_indexed_ids().map_err(engine_err)?;
                let wanted: Vec<SnapshotFile> = target
                    .relevant_copy_snapshots(|s| s.tags.contains(&tag), &snaps)
                    .map_err(engine_err)?
                    .into_iter()
                    .filter(|c| all || c.relevant)
                    .map(|c| c.sn)
                    .collect();
                if !wanted.is_empty() {
                    sink.emit(Event::Info { message: "Copying the backup to the recovery drive".into() });
                    source.copy(&target, wanted.iter()).map_err(engine_err)?;
                }
                Ok((snaps, wanted.len()))
            };
            let none = BTreeMap::new();
            let (snaps, mut added) = crate::mend::around_damage(config.dir(), &location, &options, &password, &sink, || copied(false))?;
            // "Ready" only when nothing is missing on it.
            sink.emit(Event::Info { message: "Checking the recovery drive".into() });
            let look = || -> Result<Vec<String>> {
                let there = all_points(config.dir(), &copy_location, &none, &password, &sink)?;
                let lacking = snaps.iter().filter(|n| !there.iter().any(|s| s.time == n.time && s.tree == n.tree)).count();
                if lacking > 0 {
                    return Ok(vec![format!("{lacking} points in time are not on it")]);
                }
                let trees: Vec<_> = snaps.iter().map(|s| s.tree).collect();
                let found = crate::mend::looking_around_damage(config.dir(), &copy_location, &none, &password, &sink, || {
                    open(config.dir(), &copy_location, &none, &password, &sink)?.check_with_trees(CheckOptions::default(), trees.clone()).map_err(engine_err)
                })?;
                Ok(found.0.iter().filter(|(level, _)| format!("{level:?}") == "Error").map(|(_, e)| e.to_string()).collect())
            };
            let mut problems = look()?;
            if !problems.is_empty() && started {
                // Pieces were lost there. Every point is copied again, which sends just those, and only then the old ones go.
                let old = all_points(config.dir(), &copy_location, &none, &password, &sink)?;
                let old: Vec<_> = old.iter().filter(|s| s.tags.contains(&tag) && snaps.iter().any(|n| n.time == s.time && n.tree == s.tree)).map(|s| s.id).collect();
                added = crate::mend::around_damage(config.dir(), &location, &options, &password, &sink, || copied(true))?.1;
                open(config.dir(), &copy_location, &none, &password, &sink)?.delete_snapshots(&old).map_err(engine_err)?;
                problems = look()?;
            }
            if !problems.is_empty() {
                return Err(Error::Invalid(format!("the recovery drive is not whole: {}. Use another drive, and keep this one until that is ready", problems.join("; "))));
            }
            // Older points that are only on this drive cannot be copied again. They are no reason to refuse it.
            let rest = check_one(config.dir(), &copy_location, &none, &password, Reading::Nothing, &sink).map_or_else(|e| vec![e.to_string()], |(found, _)| found);
            if !rest.is_empty() {
                sink.emit(Event::Warning { message: format!("every point in time of this backup is whole on the drive. Something else on it is damaged, most likely older points that are only there: {}", rest.join("; ")) });
            }

            sink.emit(Event::Info { message: "Adding GBackup and the instructions".into() });
            let app_included = include_app(&folder);
            let details = serde_json::json!({
                "name": plan.name,
                "folders": plan.sources,
                "made_unix": chrono::Utc::now().timestamp(),
                "made_with": env!("CARGO_PKG_VERSION"),
                "points_in_time": snaps.len(),
            });
            std::fs::write(folder.join(RECOVERY_DETAILS), serde_json::to_vec_pretty(&details).unwrap_or_default())?;
            std::fs::write(folder.join("START HERE.html"), recovery_instructions(plan, snaps.len(), app_included))?;

            Ok(RecoveryDriveReport { points_in_time: snaps.len(), points_added: added, bytes: space::dir_size(&copy), app_included, folder })
        },
    )
}

/// Put a copy of the running GBackup next to the backup, so the drive can be
/// used on a computer with no internet. Best effort: the instructions also
/// say where to download it.
fn include_app(folder: &Path) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    #[cfg(target_os = "macos")]
    {
        let Some(app) = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")) else { return false };
        let zip = folder.join("GBackup for Mac.zip");
        let _ = std::fs::remove_file(&zip);
        return std::process::Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(app)
            .arg(&zip)
            .status()
            .is_ok_and(|s| s.success());
    }
    #[cfg(target_os = "windows")]
    {
        let Some(dir) = exe.parent() else { return false };
        let out = folder.join("GBackup for Windows");
        if std::fs::create_dir_all(&out).is_err() {
            return false;
        }
        let mut copied = false;
        for name in ["GBackup-App.exe", "gbackup.exe"] {
            if dir.join(name).is_file() && std::fs::copy(dir.join(name), out.join(name)).is_ok() {
                copied = true;
            }
        }
        return copied;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let Some(dir) = exe.parent() else { return false };
        let out = folder.join("GBackup for Linux");
        if std::fs::create_dir_all(&out).is_err() {
            return false;
        }
        let mut copied = false;
        for name in ["gbackup-app", "gbackup"] {
            if dir.join(name).is_file() && std::fs::copy(dir.join(name), out.join(name)).is_ok() {
                copied = true;
            }
        }
        return copied;
    }
    #[allow(unreachable_code)]
    {
        let _ = (exe, folder);
        false
    }
}

fn recovery_instructions(plan: &Plan, points: usize, app_included: bool) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let folders = plan.sources.iter().map(|p| format!("<li>{}</li>", esc(&p.display().to_string()))).collect::<String>();
    let app = if app_included {
        "A copy of GBackup is on this drive, in this folder (<b>GBackup for Mac.zip</b>, <b>GBackup for Windows</b> or <b>GBackup for Linux</b>). You can also download the newest one from <b>gbackupapp.com</b>."
    } else {
        "Download GBackup from <b>gbackupapp.com</b>. It is free."
    };
    format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>GBackup Recovery</title>
<style>body{{font:17px/1.55 -apple-system,Segoe UI,sans-serif;max-width:720px;margin:48px auto;padding:0 24px;color:#1c2230}}
h1{{font-size:30px;margin-bottom:4px}}h2{{font-size:20px;margin-top:34px}}.sub{{color:#5b6475}}
ol li{{margin:10px 0}}.box{{border:1px solid #c9d0dc;border-radius:10px;padding:14px 18px;margin:18px 0;background:#f6f8fb}}
.line{{border-bottom:1px solid #1c2230;height:34px;margin-top:8px}}</style>
<h1>GBackup Recovery</h1>
<p class="sub">This drive holds a complete copy of the backup "{name}" with {points} points in time, made on {date}.</p>
<div class="box"><b>You need the recovery password.</b> It is not stored on this drive. Without it nobody can open the backup, including us.</div>
<h2>Get your files back on any computer</h2>
<ol>
<li>{app}</li>
<li>Open GBackup and choose <b>I already have a backup</b>.</li>
<li>Choose this drive. GBackup finds the backup on it.</li>
<li>Type the recovery password.</li>
<li>Press <b>Browse files</b> to take back single files or folders, or <b>Restore all</b> for everything. Pick a folder on the new computer to put them in.</li>
</ol>
<p>No internet and no other storage is needed. The files on this drive are never changed by restoring.</p>
<h2>What is in this backup</h2>
<ul>{folders}</ul>
<h2>If the whole computer was lost</h2>
<ol>
<li>Set up the new or repaired computer the normal way first (on a Mac, macOS Recovery reinstalls the system; on a PC, the Windows setup does).</li>
<li>Then follow the steps above to bring your files back.</li>
<li>Install your apps again from where you got them. Apps are not part of the backup; your documents and settings folders are.</li>
</ol>
<h2>Recovery password (print this page and write it here only if the drive is kept somewhere safe)</h2>
<div class="line"></div>
</html>
"#,
        name = esc(&plan.name),
        points = points,
        date = chrono::Local::now().format("%B %-d, %Y"),
        app = app,
        folders = folders,
    )
}

/// Open a plan's backup with `password`, to see whether it is the right one.
pub fn open_with(config: &Config, plan: &Plan, password: &str) -> Result<()> {
    let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
    if !destination_available(plan) {
        return Err(Error::Invalid("the backup's drive or network folder is not connected. Connect it, then try again".into()));
    }
    open(config.dir(), &plan.destination, &plan.destination_options, password, &sink).map(|_| ())
}

/// Whether `password` opens the backup in `folder`.
pub fn opens(config: &Config, folder: &Path, password: &str) -> bool {
    let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
    path_str(folder).is_ok_and(|at| open(config.dir(), &at, &BTreeMap::new(), password, &sink).is_ok())
}

/// The backup kept in `folder`, or in the `GBackup Recovery/backup` folder of
/// a recovery drive when the drive itself (or its recovery folder) is given.
/// Failing that, the only backup in the drive's `GBackup` folder. `None` when
/// there are several: `backups_in` names them.
pub fn find_backup_in(folder: &Path) -> Option<PathBuf> {
    match backups_in(folder).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// Every backup `folder` could mean: itself or a recovery drive's, or else
/// those one level down in its `GBackup` folder (where new backups are kept)
/// or in the folder itself.
pub fn backups_in(folder: &Path) -> Vec<PathBuf> {
    let direct = [folder.to_path_buf(), folder.join(RECOVERY_BACKUP), folder.join(RECOVERY_FOLDER).join(RECOVERY_BACKUP)];
    if let Some(found) = direct.into_iter().find(|p| p.join("config").is_file()) {
        return vec![found];
    }
    let mut found: Vec<PathBuf> = [folder.join("GBackup"), folder.to_path_buf()]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten().map(|e| e.path()))
        // Other things have a file called "config" too (.git, .ssh).
        .filter(|p| p.join("config").is_file() && p.join("keys").is_dir() && p.join("snapshots").is_dir())
        .collect();
    found.sort();
    found
}

/// Connect this computer to a backup that already exists (a recovery drive, or
/// the drive or storage box an older computer backed up to), so its files can
/// be browsed and restored here. Nothing in the backup is changed. Automatic
/// backups stay off: this computer's folders may be different.
///
/// Returns the plans that were added, one for each backup found there.
pub fn connect_existing(config: &mut Config, folder: &Path, password: &str) -> Result<Vec<Plan>> {
    let Some(location) = find_backup_in(folder) else {
        return Err(Error::Invalid(format!("no backup was found in {}", folder.display())));
    };
    let location = path_str(&location)?;
    let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
    let mut snaps = all_points(config.dir(), &location, &BTreeMap::new(), password, &sink)?;
    snaps.sort_by_key(|s| s.time.timestamp());
    // Newest point in time of each backup kept there.
    let mut found: BTreeMap<String, &SnapshotFile> = BTreeMap::new();
    for snap in &snaps {
        for tag in snap.tags.iter() {
            if let Some(name) = tag.strip_prefix("gbackup:") {
                let _ = found.insert(name.to_string(), snap);
            }
        }
    }
    if found.is_empty() {
        return Err(Error::Invalid("that folder holds a backup, but not one made by GBackup".into()));
    }
    let mut added = Vec::new();
    for (name, snap) in found {
        if let Some(existing) = config.plans.iter().find(|p| p.tag_name() == name && crate::config::same_place(&p.destination, &location)) {
            added.push(existing.clone());
            continue;
        }
        // Another backup here has that name (every computer has a "documents"):
        // this one gets a free one, and its points in time stay filed as they are.
        let tag = name;
        let mut name = tag.clone();
        for n in 2.. {
            if config.name_is_free(&name, None).is_ok() || n > 999 {
                break;
            }
            name = format!("{}-{n}", &tag[..tag.len().min(60)]);
        }
        let plan = Plan {
            snapshot_tag: (name != tag).then_some(tag),
            name: name.clone(),
            sources: snap.paths.iter().map(PathBuf::from).collect(),
            excludes: Vec::new(),
            filters: Vec::new(),
            share: None,
            share_also: Vec::new(),
            destination: location.clone(),
            destination_options: BTreeMap::new(),
            fast_restore: None,
            skip_build_files: false,
            schedule: crate::schedule::Schedule::Off,
            retention: Retention::KeepAll,
            retries: 8,
        };
        // Where there is no keychain (servers, tests) the password comes from
        // the environment each time, which is fine as long as it is the same.
        if let Err(e) = secrets::set_password(&name, password) {
            if secrets::get_password(&name).ok().as_deref() != Some(password) {
                return Err(e);
            }
        }
        config.add_plan(plan.clone())?;
        crate::logfile::write(&format!("[{name}] connected to the existing backup at {location}"));
        added.push(plan);
    }
    config.save()?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_drive_is_said_in_plain_words() {
        let place = if cfg!(windows) { r"E:\B\data\47\4a" } else { "/Volumes/B/data/47/4a" };
        let long = format!("Error: Failed to write `{place}` to the destination. (kind: related to input/output operations): caused by: No space left on device (os error 28)");
        let said = plain_words(&long).unwrap();
        assert!(said.contains("Make room") && said.contains(place) && !said.contains("os error"), "{said}");
        assert!(is_permanent(&Error::Invalid(said.clone())) && !crate::report::worth_reporting(&said));
        assert!(plain_words("There is not enough space on the disk. (os error 112)").is_some());
        assert!(plain_words("connection reset by peer").is_none(), "tried again, not given up");
    }


    #[test]
    fn names_are_made_to_fit_the_drive() {
        let fit = |names: &[&str], alike, plain, short| -> Vec<String> {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            fitting_names(&names, Names { alike, plain, short }).into_iter().zip(names).map(|(new, old)| new.unwrap_or(old)).collect()
        };
        let odd = ["a:b", "a_b", "what?.txt", "what:.txt", "end.", "sp ", "con.txt", "NUL", "COM1", "console.txt", "x\\y", ".."];
        assert_eq!(fit(&odd, true, true, false), ["a_b (2)", "a_b", "what_.txt", "what_ (2).txt", "end_", "sp_", "_con.txt", "_NUL", "_COM1", "console.txt", "x_y", "._"]);
        assert_eq!(fit(&odd, false, false, false), odd);
        assert_eq!(fit(&["File.txt", "file.txt", "FILE.txt"], true, false, false), ["File.txt", "file (2).txt", "FILE (3).txt"]);
        assert_eq!(fit(&["File.txt", "file.txt"], false, true, false), ["File.txt", "file.txt"]);
        // One accent, written as one character and as two.
        assert_eq!(fit(&["e\u{301}.txt", "\u{e9}.txt"], true, false, false), ["e\u{301}.txt", "\u{e9} (2).txt"]);
        let long = |end: &str| format!("{}{end}", "\u{3042}".repeat(100));
        let short = fit(&[&long("1.txt"), &long("2.txt"), "a.txt"], false, false, true);
        assert!(short.iter().all(|n| n.len() <= 255 && n.ends_with(".txt")) && short[0] != short[1] && short[2] == "a.txt", "{short:?}");
    }

    #[test]
    fn a_backup_is_found_from_the_drive_it_is_on() {
        let drive = std::env::temp_dir().join(format!("gbackup-find-{}", std::process::id()));
        let make = |at: &str| {
            for part in ["keys", "snapshots"] {
                std::fs::create_dir_all(drive.join(at).join(part)).unwrap();
            }
            std::fs::write(drive.join(at).join("config"), b"x").unwrap();
        };
        std::fs::create_dir_all(drive.join(".git")).unwrap();
        std::fs::write(drive.join(".git/config"), b"x").unwrap();
        assert_eq!(find_backup_in(&drive), None);
        make("GBackup/documents");
        let documents = drive.join("GBackup/documents");
        for chosen in [drive.clone(), drive.join("GBackup"), documents.clone()] {
            assert_eq!(find_backup_in(&chosen), Some(documents.clone()));
        }
        make("GBackup/photos");
        assert_eq!(find_backup_in(&drive), None);
        assert_eq!(backups_in(&drive).len(), 2);
        std::fs::remove_dir_all(&drive).unwrap();
    }
}
