//! Backup, restore and verification, on top of the restic repository format.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustic_backend::BackendOptions;
use rustic_core::repofile::SnapshotFile;
use rustic_core::{
    BackupOptions, CheckOptions, ConfigOptions, Credentials, Excludes, KeyOptions,
    LocalDestination, LocalSourceFilterOptions, LsOptions, OpenStatus, PathList, Repository, RepositoryOptions,
    RepairIndexOptions, RestoreOptions, RusticError, SnapshotOptions,
};
use serde::Serialize;

use crate::config::{Config, Plan};
use crate::error::{Error, Result};
use crate::progress::{Bars, Event, EventSink};
use crate::{secrets, space};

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

fn engine_err(e: Box<RusticError>) -> Error {
    if e.is_incorrect_password() {
        Error::Invalid("wrong password for this backup".into())
    } else {
        Error::Engine(e.display_log())
    }
}

/// Errors that will not get better by waiting and trying again.
fn is_permanent(e: &Error) -> bool {
    matches!(
        e,
        Error::Invalid(_) | Error::NoPassword(_) | Error::Keychain(_) | Error::NotEnoughSpace { .. }
    )
}

fn open_backends(
    location: &str,
    options: &BTreeMap<String, String>,
) -> Result<rustic_core::RepositoryBackends> {
    let mut opts = BackendOptions::default().repository(location);
    opts.options = options.clone();
    opts.to_backends().map_err(engine_err)
}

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
    let backends = open_backends(location, options)?;
    Repository::new_with_progress(&repo_options(config_dir), &backends, Bars(sink.clone()))
        .map_err(engine_err)?
        .open(&Credentials::Password(password.to_string()))
        .map_err(engine_err)
}

fn exists(config_dir: &Path, location: &str, options: &BTreeMap<String, String>) -> Result<bool> {
    let backends = open_backends(location, options)?;
    let repo = Repository::new(&repo_options(config_dir), &backends).map_err(engine_err)?;
    Ok(repo.config_id().map_err(engine_err)?.is_some())
}

fn init_one(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
) -> Result<()> {
    if exists(config_dir, location, options)? {
        // Already a repository: just prove the password opens it.
        let sink: Arc<dyn EventSink> = Arc::new(crate::progress::NullSink);
        open(config_dir, location, options, password, &sink)?;
        return Ok(());
    }
    let backends = open_backends(location, options)?;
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

/// Create the destination (and the fast-restore copy, if the plan has one).
/// Safe to call again: an existing repository is reused, never wiped.
pub fn init_plan(config: &Config, plan: &Plan, password: &str) -> Result<()> {
    if let Some(parent) = local_parent(&plan.destination) {
        std::fs::create_dir_all(parent)?;
    }
    init_one(config.dir(), &plan.destination, &plan.destination_options, password)?;
    if let Some(local) = &plan.fast_restore {
        init_fast_restore(config, local, password)?;
    }
    Ok(())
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
        Some(path) => path.join("config").is_file(),
        None => true,
    }
}

/// True when a folder destination already contains a backup repository.
pub fn destination_holds_backup(plan: &Plan) -> bool {
    local_parent(&plan.destination).is_some_and(|p| p.join("config").is_file())
}

/// For plain folder destinations, the folder that must exist first.
fn local_parent(destination: &str) -> Option<&Path> {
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
}

fn backup_once(
    config_dir: &Path,
    plan: &Plan,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    run_tag: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<CopyReport> {
    let repo = open(config_dir, location, options, password, sink)?
        .to_indexed_ids()
        .map_err(engine_err)?;

    let sources: Vec<String> = plan
        .sources
        .iter()
        .map(|p| path_str(p))
        .collect::<Result<_>>()?;
    let source = PathList::from_iter(sources)
        .sanitize()
        .map_err(|e| Error::Invalid(e.to_string()))?;

    let mut opts = BackupOptions::default();
    // The engine's glob list is an allow-list unless a pattern starts with `!`,
    // so plan excludes are passed as negated patterns.
    let presets = if plan.skip_build_files { crate::config::BUILD_FILE_GLOBS } else { &[] };
    let globs: Vec<String> = plan
        .excludes
        .iter()
        .map(String::as_str)
        .chain(presets.iter().copied())
        .map(|g| if g.starts_with('!') { g.to_string() } else { format!("!{g}") })
        .collect();
    opts.excludes = Excludes::default().globs(globs);
    if plan.skip_build_files {
        opts.ignore_filter_opts = LocalSourceFilterOptions::default()
            .exclude_if_present(vec![crate::config::CACHE_MARKER.to_string()]);
    }

    let snap = SnapshotOptions::default()
        .add_tags(&format!("{},{run_tag}", plan_tag(&plan.name)))
        .map_err(engine_err)?
        .to_snapshot()
        .map_err(engine_err)?;

    let snap = repo.backup(&opts, &source, snap).map_err(engine_err)?;
    Ok(copy_report(&snap))
}

/// After an interrupted backup, data that already reached the repository is
/// sitting there unlisted. Registering it lets the next attempt skip it instead
/// of sending it again.
fn recover_interrupted(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    sink: &Arc<dyn EventSink>,
) -> Result<()> {
    sink.emit(Event::Info { message: "Picking up where the last backup stopped".into() });
    let repo = open(config_dir, location, options, password, sink)?;
    repo.repair_index(&RepairIndexOptions::default(), false)
        .map_err(engine_err)
}

fn copy_report(snap: &SnapshotFile) -> CopyReport {
    let s = snap.summary.as_ref();
    CopyReport {
        snapshot: snap.id.to_string(),
        files: s.map(|s| s.total_files_processed).unwrap_or(0),
        bytes_processed: s.map(|s| s.total_bytes_processed).unwrap_or(0),
        bytes_added: s.map(|s| s.data_added_packed).unwrap_or(0),
        seconds: s.map(|s| s.total_duration).unwrap_or(0.0),
    }
}

/// Seconds to wait before retry number `attempt` (1-based): 5, 15, 30, 60, 120, then 300.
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

/// Run a plan's backup.
///
/// The fast-restore copy (if any) is written first, because it is quick and
/// protects the user even with no connection. The destination upload follows
/// and is retried with growing waits when the connection drops. Data that
/// already reached the destination is not sent again on a retry or on the
/// next run: the repository is deduplicated, so only missing pieces upload.
pub fn run_backup(config: &Config, plan: &Plan, sink: Arc<dyn EventSink>) -> Result<BackupReport> {
    let password = secrets::get_password(&plan.name)?;
    let mut state = config.state(&plan.name);
    // `in_progress` still set from a previous run means that run never finished
    // (crash, power loss, closed laptop): recover its uploads before continuing.
    let mut needs_recovery = state.in_progress;
    let fast_needs_recovery = state.in_progress;
    state.last_attempt_unix = Some(now_unix());
    state.in_progress = true;
    config.save_state(&plan.name, &state)?;

    for source in &plan.sources {
        if !source.exists() {
            let msg = format!("folder not found: {}", source.display());
            state.last_error = Some(msg.clone());
            state.in_progress = false;
            config.save_state(&plan.name, &state)?;
            return Err(Error::Invalid(msg));
        }
    }

    let run_tag = format!(
        "{RUN_PREFIX}{:x}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );

    // 1. Local fast-restore copy.
    let mut fast_restore = None;
    let mut fast_restore_problem = None;
    if let Some(local) = &plan.fast_restore {
        sink.emit(Event::Info { message: "Updating the fast-restore copy on this computer".into() });
        let result = (|| {
            init_fast_restore(config, local, &password)?;
            let preview = space::fast_restore_preview(&plan.sources, local)?;
            if !preview.fits {
                return Err(Error::NotEnoughSpace {
                    needed: preview.estimated_bytes.saturating_sub(preview.current_bytes),
                    free: preview.free_bytes,
                    path: local.display().to_string(),
                });
            }
            if fast_needs_recovery {
                recover_interrupted(config.dir(), &path_str(local)?, &BTreeMap::new(), &password, &sink)?;
            }
            backup_once(config.dir(), plan, &path_str(local)?, &BTreeMap::new(), &password, &run_tag, &sink)
        })();
        match result {
            Ok(r) => fast_restore = Some(r),
            Err(e) => {
                sink.emit(Event::Warning { message: format!("fast-restore copy not updated: {e}") });
                fast_restore_problem = Some(e.to_string());
            }
        }
    }
    state.fast_restore_behind = plan.fast_restore.is_some() && fast_restore.is_none();

    // 2. Destination, with retries.
    sink.emit(Event::Info { message: "Backing up to the destination".into() });
    let max_attempts = plan.retries.max(1);
    let mut attempt = 0;
    let destination = loop {
        attempt += 1;
        let result = (|| {
            if needs_recovery {
                recover_interrupted(
                    config.dir(),
                    &plan.destination,
                    &plan.destination_options,
                    &password,
                    &sink,
                )?;
            }
            backup_once(
                config.dir(),
                plan,
                &plan.destination,
                &plan.destination_options,
                &password,
                &run_tag,
                &sink,
            )
        })();
        match result {
            Ok(r) => break r,
            Err(e) if is_permanent(&e) || attempt >= max_attempts => {
                let err = if is_permanent(&e) {
                    e
                } else {
                    Error::RetriesExhausted { attempts: attempt, last: e.to_string() }
                };
                // Leave `in_progress` set unless nothing can have been uploaded,
                // so the next run recovers whatever did get through.
                state.last_error = Some(err.to_string());
                config.save_state(&plan.name, &state)?;
                return Err(err);
            }
            Err(e) => {
                needs_recovery = true;
                let wait_secs = backoff_secs(attempt);
                sink.emit(Event::Retrying {
                    attempt,
                    max_attempts,
                    wait_secs,
                    reason: e.to_string(),
                });
                std::thread::sleep(Duration::from_secs(wait_secs));
            }
        }
    };

    state.last_success_unix = Some(now_unix());
    state.last_error = None;
    state.in_progress = false;
    state.last_snapshot = Some(destination.snapshot.clone());
    state.last_bytes_processed = Some(destination.bytes_processed);
    state.last_bytes_added = Some(destination.bytes_added);
    state.last_files = Some(destination.files);
    config.save_state(&plan.name, &state)?;

    Ok(BackupReport {
        plan: plan.name.clone(),
        destination,
        fast_restore,
        fast_restore_problem,
        retries_used: attempt - 1,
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
    let tag = plan_tag(&plan.name);
    let repo = open(config_dir, location, options, password, sink)?;
    let mut snaps: Vec<SnapshotFile> = repo
        .get_all_snapshots()
        .map_err(engine_err)?
        .into_iter()
        .filter(|s| s.tags.contains(&tag))
        .collect();
    snaps.sort_by_key(|s| s.time.timestamp().as_second());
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
    let snaps = snapshots_in(
        config.dir(),
        plan,
        &plan.destination,
        &plan.destination_options,
        &password,
        &sink,
    )?;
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
) -> Result<(String, u64, u64, u64)> {
    let repo = open(config_dir, location, options, password, sink)?
        .to_indexed()
        .map_err(engine_err)?;
    let (snap_id, _) = snap_path.split_once(':').unwrap_or((snap_path, ""));
    let snap = repo
        .get_snapshot_from_str(snap_id, |s| s.tags.contains(tag))
        .map_err(engine_err)?;
    // With no sub-path given and a single backed-up folder, restore that
    // folder's contents straight into the target instead of recreating the
    // whole original path (/Users/name/...) underneath it.
    let paths: Vec<&String> = snap.paths.iter().collect();
    let full_path = match (snap_path.contains(':'), paths.as_slice()) {
        (false, [only]) => format!("{}:{}", snap.id, only),
        (false, _) => snap.id.to_string(),
        (true, _) => snap_path.to_string(),
    };
    let node = repo
        .node_from_snapshot_path(&full_path, |s| s.tags.contains(tag))
        .map_err(engine_err)?;
    let ls = repo.ls(&node, &LsOptions::default()).map_err(engine_err)?;
    std::fs::create_dir_all(target)?;
    let dest = LocalDestination::new(&path_str(target)?, true, !node.is_dir()).map_err(engine_err)?;
    let opts = RestoreOptions::default();
    let plan = repo
        .prepare_restore(&opts, ls.clone(), &dest, false)
        .map_err(engine_err)?;
    let (files, dirs, bytes) = (plan.stats.files.restore, plan.stats.dirs.restore, plan.restore_size);
    repo.restore(plan, &opts, ls, &dest).map_err(engine_err)?;
    Ok((snap.id.to_string(), files, dirs, bytes))
}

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
    let password = secrets::get_password(&plan.name)?;
    let tag = plan_tag(&plan.name);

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
                Ok((id, files, dirs, bytes)) => {
                    return Ok(RestoreReport {
                        snapshot: id,
                        source: RestoreSource::FastRestore,
                        target: target.to_path_buf(),
                        files,
                        dirs,
                        bytes,
                    })
                }
                Err(e) => sink.emit(Event::Warning {
                    message: format!("fast-restore copy could not be used ({e}); downloading instead"),
                }),
            }
        }
    }

    sink.emit(Event::Info { message: "Restoring from the destination".into() });
    let (id, files, dirs, bytes) = restore_from(
        config.dir(),
        &plan.destination,
        &plan.destination_options,
        &password,
        snapshot,
        &tag,
        target,
        &sink,
    )?;
    Ok(RestoreReport {
        snapshot: id,
        source: RestoreSource::Destination,
        target: target.to_path_buf(),
        files,
        dirs,
        bytes,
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

fn check_one(
    config_dir: &Path,
    location: &str,
    options: &BTreeMap<String, String>,
    password: &str,
    read_data: bool,
    sink: &Arc<dyn EventSink>,
) -> Result<(Vec<String>, Vec<String>)> {
    let repo = open(config_dir, location, options, password, sink)?;
    let opts = CheckOptions::default().read_data(read_data);
    let results = repo.check(opts).map_err(engine_err)?;
    let (mut errors, mut warnings) = (Vec::new(), Vec::new());
    for (level, e) in &results.0 {
        if format!("{level:?}") == "Error" {
            errors.push(e.to_string());
        } else {
            warnings.push(e.to_string());
        }
    }
    Ok((errors, warnings))
}

/// Verify the backup is intact. `read_data` reads every stored byte back (slow, thorough).
pub fn check(config: &Config, plan: &Plan, read_data: bool, sink: Arc<dyn EventSink>) -> Result<CheckReport> {
    let password = secrets::get_password(&plan.name)?;
    let (destination_problems, mut warnings) = check_one(
        config.dir(),
        &plan.destination,
        &plan.destination_options,
        &password,
        read_data,
        &sink,
    )?;
    let fast_restore_problems = match plan.fast_restore.as_ref().filter(|p| p.exists()) {
        Some(local) => {
            let (errors, w) = check_one(
                config.dir(),
                &path_str(local)?,
                &BTreeMap::new(),
                &password,
                read_data,
                &sink,
            )?;
            warnings.extend(w);
            errors
        }
        None => Vec::new(),
    };
    let ok = destination_problems.is_empty() && fast_restore_problems.is_empty();
    if ok {
        let mut state = config.state(&plan.name);
        state.last_verified_unix = Some(now_unix());
        config.save_state(&plan.name, &state)?;
    }
    Ok(CheckReport { ok, destination_problems, fast_restore_problems, warnings, read_data })
}
