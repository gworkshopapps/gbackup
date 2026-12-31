//! gbackup command line.

// "And whatsoever ye do in word or deed, do all in the name of the Lord Jesus, giving thanks to God and the
// Father by him." Colossians 3:17 (KJV)
mod mcp;

use std::collections::BTreeMap;
use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use gbackup_core::logfile::without_sign_in;
use gbackup_core::{config::Config, engine, secrets, space, Event, EventSink, Plan};
use indicatif::{ProgressBar, ProgressStyle};

#[derive(Parser)]
#[command(name = "gbackup", version, about = "Simple, reliable backups. Restic-compatible format.")]
struct Cli {
    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,
    /// No progress display.
    #[arg(long, short, global = true)]
    quiet: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create and manage backup plans.
    #[command(subcommand)]
    Plan(PlanCmd),
    /// Run a backup now.
    Backup {
        /// Plan name (omit with --all).
        plan: Option<String>,
        /// Back up every plan.
        #[arg(long)]
        all: bool,
    },
    /// List the points in time you can restore.
    Snapshots { plan: String },
    /// Restore files from a backup.
    Restore {
        plan: String,
        /// Snapshot id or `latest`. Add `:sub/path` to restore one folder or file.
        #[arg(default_value = "latest")]
        snapshot: String,
        /// Folder to restore into. A new or empty folder, unless --overwrite is given.
        #[arg(long)]
        to: PathBuf,
        /// Restore into a folder that already has files. Files there with the
        /// same names are replaced by the backed-up versions.
        #[arg(long)]
        overwrite: bool,
    },
    /// List a folder inside a backup. Add `:path` to the snapshot to look deeper.
    Ls {
        plan: String,
        /// Snapshot id or `latest`, optionally followed by `:/path/inside/backup`.
        #[arg(default_value = "latest")]
        snapshot: String,
    },
    /// Find files and folders by name inside a backup.
    Find {
        plan: String,
        /// Part of the name to look for (letter case is ignored).
        text: String,
        #[arg(long, default_value = "latest")]
        snapshot: String,
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },
    /// Show every saved version of one file.
    Versions {
        plan: String,
        /// Full path of the file as it was backed up.
        path: String,
    },
    /// Remove old points in time according to the plan's keep rule.
    Cleanup {
        plan: String,
        /// Only show what would be removed.
        #[arg(long)]
        preview: bool,
    },
    /// Verify a backup is intact.
    Check {
        plan: String,
        /// Read back and verify every stored byte (slow, thorough).
        #[arg(long)]
        full: bool,
    },
    /// Show every plan and how healthy it is.
    Status,
    /// Show the log of what GBackup did and what went wrong.
    Logs {
        /// How many lines from the end.
        #[arg(long, short = 'n', default_value_t = 60)]
        lines: usize,
        /// Only print where the log file is.
        #[arg(long)]
        path: bool,
    },
    /// List the ready-made filters.
    Filters,
    /// Reconnect the network share a plan's backup lives on, if it has dropped.
    Reconnect { plan: String },
    /// Start GBackup when you log in, so scheduled backups run without opening
    /// the app: `on`, `off` or `status` (the default). It starts quietly, with
    /// only its icon in the menu bar or system tray.
    Autostart {
        #[arg(value_parser = ["on", "off", "status"], default_value = "status")]
        action: String,
    },
    /// The system's daily look whether scheduled backups still happen: `on`, `off`
    /// or `status` (the default). It speaks up when one is more than 3 days old,
    /// even while GBackup is closed.
    DailyCheck {
        #[arg(value_parser = ["on", "off", "status"], default_value = "status")]
        action: String,
    },
    /// Problem reports to the GBackup team: `on`, `off`, `status` (the default)
    /// or `test`. A report is the error's wording, the app version and your
    /// system. Never file names, folder names, paths or passwords.
    Reports {
        #[arg(value_parser = ["on", "off", "status", "test"], default_value = "status")]
        action: String,
    },
    /// Make (or bring up to date) a recovery drive: a full copy of the backup,
    /// a copy of GBackup and instructions, on a drive you can restore from
    /// anywhere. The recovery password is never written to it.
    RecoveryDrive {
        plan: String,
        /// The drive or folder to put it on, e.g. /Volumes/USB or E:\
        drive: PathBuf,
    },
    /// Connect this computer to a backup that already exists (a recovery
    /// drive, or the drive an older computer backed up to) so its files can be
    /// restored here. Asks for the recovery password.
    Connect {
        /// The drive or folder that holds the backup.
        folder: PathBuf,
    },
    /// Run every scheduled plan that is due (for cron, Task Scheduler, or an agent).
    /// Plans whose destination is not connected are skipped quietly.
    RunDue,
    /// Look for a newer GBackup and install it over this one.
    Update {
        /// Only say whether a newer version is out.
        #[arg(long)]
        check: bool,
    },
    /// Used by the Windows installer: the daily check follows the program, and
    /// `open` says by its exit code (1) whether the app is open.
    #[cfg(windows)]
    #[command(hide = true)]
    Setup {
        #[arg(value_parser = ["installed", "removed", "open"])]
        step: String,
    },
    /// Serve the Model Context Protocol on standard input/output, for AI assistants.
    Mcp,
    /// Local copy for restores without downloading.
    #[command(subcommand, name = "fast-restore")]
    FastRestore(FastCmd),
}

#[derive(Subcommand)]
enum PlanCmd {
    /// Create a plan and its destination.
    Add(AddArgs),
    /// List plans.
    List,
    /// Show one plan.
    Show { name: String },
    /// Remove a plan. The backed-up data is left untouched, and so is its
    /// recovery password in the keychain, so the backup can be connected again.
    Remove {
        name: String,
        /// Also delete the recovery password from the keychain. Without it the
        /// backup can never be opened again unless you wrote the password down.
        #[arg(long)]
        forget_password: bool,
    },
    /// Give a backup another name. Everything it has backed up stays with it.
    Rename { name: String, new_name: String },
    /// The addresses a backup's network share is reached by (at home, over a
    /// VPN). With no options, shows them. Each is tried when the share drops.
    Share {
        name: String,
        /// Add an address, e.g. smb://192.168.0.2/Backups. Repeatable.
        #[arg(long)]
        add: Vec<String>,
        /// Forget an address. Repeatable.
        #[arg(long)]
        remove: Vec<String>,
    },
    /// Store the password for an existing backup in the system keychain.
    Password { name: String },
    /// Show a backup's recovery password, so you can write it down.
    Recovery { name: String },
    /// The folders a plan protects. --add protects more, --remove fewer, from the next backup on. Older points in time stay as they are.
    Folders {
        name: String,
        /// A folder to add. Repeatable.
        #[arg(long)]
        add: Vec<PathBuf>,
        /// A folder to stop protecting, written as it is listed. Repeatable.
        #[arg(long)]
        remove: Vec<PathBuf>,
    },
    /// Set when a plan runs by itself: off, hourly, every:6h, daily@14:30.
    Schedule { name: String, when: String },
    /// Set how much history is kept: all, smart, recent, recent:30d:12w.
    Keep { name: String, rule: String },
    /// Choose what a plan leaves out. With no options, shows the current choices.
    Filter {
        name: String,
        /// Switch a ready-made filter on (see `gbackup filters`). Repeatable.
        #[arg(long)]
        on: Vec<String>,
        /// Switch a ready-made filter off. Repeatable.
        #[arg(long)]
        off: Vec<String>,
        /// Skip a name or file type of your own, e.g. '*.psd' or 'Old Stuff'. Repeatable.
        #[arg(long)]
        skip: Vec<String>,
        /// Stop skipping one of your own patterns. Repeatable.
        #[arg(long)]
        unskip: Vec<String>,
    },
}

#[derive(Args)]
struct AddArgs {
    name: String,
    /// Folder to back up (repeat for more).
    #[arg(long = "source", short, required = true)]
    sources: Vec<PathBuf>,
    /// Where backups go: a folder, or opendal:<service>, rest:<url>, rclone:<remote:path>.
    #[arg(long)]
    to: String,
    /// Backend setting as key=value (repeatable), e.g. --option bucket=my-bucket.
    #[arg(long = "option", short = 'o')]
    options: Vec<String>,
    /// Pattern to leave out (repeatable), e.g. '**/node_modules'.
    #[arg(long = "exclude", short)]
    excludes: Vec<String>,
    /// Also back up dependency folders, compiler output and caches (skipped by default).
    #[arg(long)]
    keep_build_files: bool,
    /// Keep a local copy here for fast restores.
    #[arg(long)]
    fast_restore: Option<PathBuf>,
    /// Run by itself: off, hourly, every:6h, daily@14:30.
    #[arg(long)]
    schedule: Option<String>,
    /// Ready-made filter to switch on (repeatable). Default: the recommended ones. See `gbackup filters`.
    #[arg(long = "filter")]
    filters: Vec<String>,
    /// Start with no ready-made filters at all.
    #[arg(long)]
    no_filters: bool,
    /// How much history to keep: smart (default), all, recent, recent:30d:12w.
    #[arg(long, default_value = "smart")]
    keep: String,
    /// Read the password from standard input instead of generating one.
    #[arg(long)]
    password_stdin: bool,
}

#[derive(Subcommand)]
enum FastCmd {
    /// Show how much space a local copy would use, before turning it on.
    Preview { plan: String, path: Option<PathBuf> },
    /// Turn on the local copy at this folder.
    Enable {
        plan: String,
        path: PathBuf,
        /// Turn it on even when the space check says it may not fit.
        #[arg(long)]
        force: bool,
    },
    /// Turn off the local copy (files are left in place unless --delete).
    Disable {
        plan: String,
        /// Also delete the local copy to free its space.
        #[arg(long)]
        delete: bool,
    },
}

fn main() {
    // Let `gbackup ... | head` end quietly instead of failing with "broken pipe".
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    // A crash is written to the log, and reported if the person allows reports.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The engine giving up where that is expected ends as a plain error, not as a wall of text.
        if !gbackup_core::report::expected() {
            default_hook(info);
        }
        gbackup_core::report::crash(info, "cli");
    }));
    // 2 is what a check answers when it finds damage: a typing mistake is not that.
    let cli = Cli::try_parse().unwrap_or_else(|e| {
        let _ = e.print();
        std::process::exit(i32::from(e.use_stderr()));
    });
    if let Err(e) = run(&cli) {
        if let Some(sending) = gbackup_core::report::problem("command line", &format!("{e:#}"), "cli") {
            let _ = sending.join();
        }
        if cli.json {
            println!("{}", serde_json::json!({ "ok": false, "error": format!("{e:#}") }));
        } else {
            eprintln!("error: {e:#}");
        }
        std::process::exit(1);
    }
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

fn when(unix: Option<i64>) -> String {
    let Some(t) = unix else { return "never".into() };
    let secs = (chrono::Utc::now().timestamp() - t).max(0);
    let ago = match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    };
    let local = chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default();
    format!("{local} ({ago})")
}

/// Progress display: a bar on a terminal, JSON lines with --json, nothing with --quiet.
struct Ui {
    json: bool,
    quiet: bool,
    bar: Mutex<Option<ProgressBar>>,
    /// True once file names are being shown in the progress line.
    naming: std::sync::atomic::AtomicBool,
}

impl Ui {
    fn clear(&self) {
        if let Ok(mut b) = self.bar.lock() {
            if let Some(bar) = b.take() {
                bar.finish_and_clear();
            }
        }
    }
}

/// A file's name, cut to fit the progress line.
fn short_name(path: &str, width: usize) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if name.chars().count() <= width {
        return name.to_string();
    }
    let tail: String = name.chars().rev().take(width - 1).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

impl EventSink for Ui {
    fn emit(&self, event: Event) {
        if self.quiet {
            return;
        }
        if self.json {
            if !matches!(event, Event::Progress { .. } | Event::File { .. }) {
                eprintln!("{}", serde_json::to_string(&event).unwrap_or_default());
            }
            return;
        }
        let tty = std::io::stderr().is_terminal();
        match event {
            Event::Step { .. } => {
                self.naming.store(false, std::sync::atomic::Ordering::Relaxed);
                self.clear()
            }
            Event::Progress { title, done, total, bytes } => {
                if !tty {
                    return;
                }
                let Ok(mut guard) = self.bar.lock() else { return };
                let bar = guard.get_or_insert_with(|| {
                    let bar = ProgressBar::new_spinner();
                    bar.set_message(title.clone());
                    bar
                });
                match total {
                    Some(total) if total > 0 => {
                        bar.set_length(total);
                        let tpl = if bytes {
                            "  {msg:28} [{bar:30}] {bytes}/{total_bytes} {bytes_per_sec} eta {eta}"
                        } else {
                            "  {msg:28} [{bar:30}] {pos}/{len}"
                        };
                        if let Ok(style) = ProgressStyle::with_template(tpl) {
                            bar.set_style(style.progress_chars("=> "));
                        }
                    }
                    _ => {}
                }
                // Once file names arrive they are the message; keep the title until then.
                if bar.message().is_empty() || !self.naming.load(std::sync::atomic::Ordering::Relaxed) {
                    bar.set_message(title);
                }
                bar.set_position(done);
            }
            Event::File { path, .. } => {
                if !tty {
                    return;
                }
                if let Ok(guard) = self.bar.lock() {
                    if let Some(bar) = guard.as_ref() {
                        self.naming.store(true, std::sync::atomic::Ordering::Relaxed);
                        bar.set_message(short_name(&path, 28));
                    }
                }
            }
            Event::Retrying { attempt, max_attempts, wait_secs, reason } => {
                self.clear();
                eprintln!(
                    "  connection problem (try {attempt} of {max_attempts}), trying again in {wait_secs}s\n    {reason}"
                );
            }
            Event::Warning { message } => {
                self.clear();
                eprintln!("  warning: {message}");
            }
            Event::Info { message } => {
                self.clear();
                eprintln!("{message}");
            }
        }
    }
}

fn run(cli: &Cli) -> Result<()> {
    if matches!(cli.command, Command::Mcp) {
        return mcp::serve();
    }
    let mut config = Config::load()?;
    let ui = Arc::new(Ui { json: cli.json, quiet: cli.quiet, bar: Mutex::new(None), naming: std::sync::atomic::AtomicBool::new(false) });
    let sink: Arc<dyn EventSink> = ui.clone();
    let out = |v: serde_json::Value| println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());

    match &cli.command {
        Command::Plan(PlanCmd::Add(a)) => {
            let mut destination_options = BTreeMap::new();
            for o in &a.options {
                let (k, v) = o.split_once('=').context("--option needs key=value")?;
                destination_options.insert(k.to_string(), v.to_string());
            }
            let sources = a
                .sources
                .iter()
                .map(|s| std::fs::canonicalize(s).with_context(|| format!("folder not found: {}", s.display())))
                .collect::<Result<Vec<_>>>()?;
            let plan = Plan {
                snapshot_tag: None,
                name: a.name.clone(),
                sources,
                excludes: a.excludes.iter().filter_map(|e| gbackup_core::filters::normalize(e)).collect(),
                share: None,
                share_also: Vec::new(),
                filters: if a.no_filters {
                    Vec::new()
                } else if a.filters.is_empty() {
                    gbackup_core::filters::recommended()
                } else {
                    for id in &a.filters {
                        if gbackup_core::filters::get(id).is_none() {
                            bail!("no filter called `{id}` (see `gbackup filters`)");
                        }
                    }
                    a.filters.clone()
                },
                // A folder is kept by its full path: the next run may start elsewhere.
                destination: match engine::no_place(&a.to).or_else(|| probably_elsewhere(&a.to)) {
                    Some(why) => bail!("{why}"),
                    None => match engine::local_parent(&a.to) {
                    Some(folder) => absolute(folder.to_path_buf())?.to_str().context("the destination's path is not valid text")?.to_string(),
                    None => a.to.clone(),
                    },
                },
                destination_options,
                fast_restore: a.fast_restore.clone().map(absolute).transpose()?,
                skip_build_files: !a.keep_build_files && !a.no_filters,
                retention: gbackup_core::config::Retention::parse(&a.keep)
                    .with_context(|| format!("unknown keep rule `{}` (use smart, all, recent, recent:30d:12w)", a.keep))?,
                schedule: match &a.schedule {
                    Some(s) => gbackup_core::schedule::Schedule::parse(s)
                        .with_context(|| format!("unknown schedule `{s}` (use off, hourly, every:6h, daily@14:30)"))?,
                    None => Default::default(),
                },
                retries: 8,
            };
            for rule in &plan.excludes {
                if let Some(why) = gbackup_core::filters::refusal(rule, &plan.sources) {
                    bail!("{why}");
                }
            }
            if let Some(local) = &plan.fast_restore {
                let p = space::fast_restore_preview(&plan.sources, local)?;
                if !p.fits {
                    bail!(
                        "the fast-restore copy needs about {} but only {} is free at {}",
                        human(p.estimated_bytes),
                        human(p.free_bytes),
                        local.display()
                    );
                }
            }
            let (password, generated) = if a.password_stdin {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                (s.trim_end_matches(['\r', '\n']).to_string(), false)
            } else if std::env::var(secrets::PASSWORD_ENV).map(|p| !p.is_empty()).unwrap_or(false) {
                (std::env::var(secrets::PASSWORD_ENV)?, false)
            } else if engine::destination_holds_backup(&plan) {
                // Connecting to a backup that already exists: it has a password already.
                if !std::io::stdin().is_terminal() {
                    bail!("{} already holds a backup; give its recovery password with --password-stdin or {}", plan.destination, secrets::PASSWORD_ENV);
                }
                eprintln!("{} already holds a backup.", plan.destination);
                (rpassword::prompt_password("Its recovery password: ")?, false)
            } else {
                (secrets::generate_password(), true)
            };
            if password.is_empty() {
                bail!("the password cannot be empty");
            }
            let mut plan = plan;
            plan.share = engine::share_of(&plan);
            // Read again: the app may have saved something while a password was typed here.
            config = Config::load()?;
            config.add_plan(plan.clone())?;
            // The password is kept before anything is made at the destination, so a
            // failure can never leave a backup nobody can open.
            let stored = secrets::set_password(&plan.name, &password);
            // A password GBackup made up is shown to a person at a terminal, never
            // into a pipe, a script's output or JSON.
            let show = generated && std::io::stdout().is_terminal() && !cli.json;
            if generated && stored.is_err() && !show {
                bail!("the new backup's recovery password could not be saved to the keychain, and there is no terminal to show it on, so the backup was not created. Run this at a terminal, or give your own password with --password-stdin");
            }
            if let Err(e) = engine::init_plan(&config, &plan, &password) {
                if stored.is_ok() {
                    let _ = secrets::delete_password(&plan.name);
                }
                return Err(e.into());
            }
            config.save()?;
            if cli.json {
                out(serde_json::json!({
                    "ok": true, "plan": shown(&plan),
                    "password_generated": generated,
                    "password_in_keychain": stored.is_ok(),
                    "see_the_password": generated.then(|| format!("at a terminal: gbackup plan recovery {}", plan.name)),
                }));
            } else {
                println!("Plan \"{}\" is ready.", plan.name);
                if show {
                    println!("\nRecovery password (write it down, it is the only way to open this backup):\n\n    {password}\n");
                } else if generated {
                    println!("A recovery password was made and saved in the keychain. See it at a terminal with:  gbackup plan recovery {}", plan.name);
                }
                match stored {
                    Ok(()) => println!("The password is saved in this computer's keychain."),
                    Err(e) => println!("Could not save the password to the keychain ({e}).\nSet {} when running gbackup.", secrets::PASSWORD_ENV),
                }
                println!("Run your first backup:  gbackup backup {}", plan.name);
            }
        }
        Command::Plan(PlanCmd::List) => {
            if cli.json {
                out(serde_json::json!({ "ok": true, "plans": config.plans.iter().map(shown).collect::<Vec<_>>() }));
            } else if config.plans.is_empty() {
                println!("No plans yet. Create one:\n  gbackup plan add documents --source ~/Documents --to /Volumes/Backup/documents");
            } else {
                for p in &config.plans {
                    println!("{}  ->  {}", p.name, without_sign_in(&p.destination));
                }
            }
        }
        Command::Plan(PlanCmd::Show { name }) => {
            let plan = config.plan(name)?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "plan": shown(plan), "state": config.state(name) }));
            } else {
                print_plan(&config, plan);
            }
        }
        Command::Plan(PlanCmd::Share { name, add, remove }) => {
            for address in add {
                if !gbackup_core::share::valid(address) {
                    return Err(gbackup_core::Error::Invalid(format!("\"{address}\" is not a share address. It looks like smb://192.168.0.2/Backups")).into());
                }
            }
            let plan = config.plan_mut(name)?;
            let mut changed = false;
            for address in add {
                changed |= plan.add_share_address(address);
            }
            for address in remove {
                changed |= plan.remove_share_address(address);
            }
            let addresses = plan.share_addresses();
            if changed {
                config.save()?;
            }
            if cli.json {
                out(serde_json::json!({ "ok": true, "plan": name, "addresses": addresses }));
            } else if addresses.is_empty() {
                println!("\"{name}\" has no network address noted. Add one with: gbackup plan share {name} --add smb://192.168.0.2/Backups");
            } else {
                println!("\"{name}\" reaches its share by:");
                for a in &addresses {
                    println!("  {a}");
                }
                if cfg!(target_os = "macos") {
                    for address in add {
                        println!("Checked {address}: {}", engine::try_share_address(config.plan(name)?, address).words());
                    }
                }
                println!("When the share drops, each one that answers is tried, the home network first.");
            }
        }
        Command::Plan(PlanCmd::Rename { name, new_name }) => {
            engine::rename_plan(&mut config, name, new_name)?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "renamed": name, "to": new_name }));
            } else {
                println!("\"{name}\" is now called \"{new_name}\". Its backups and its recovery password stay with it.");
            }
        }
        Command::Plan(PlanCmd::Remove { name, forget_password }) => {
            let plan = config.remove_plan(name)?;
            config.save()?;
            if *forget_password {
                secrets::delete_password(name)?;
            }
            if cli.json {
                out(serde_json::json!({ "ok": true, "removed": plan.name, "password_forgotten": forget_password }));
            } else {
                println!("Removed plan \"{name}\". The backup data at {} was not touched.", plan.destination);
                if *forget_password {
                    println!("Its recovery password was deleted from the keychain. Only a copy you wrote down can open that backup now.");
                } else {
                    println!("Its recovery password is still in the keychain, so you can connect to it again with:  gbackup connect <folder>");
                }
            }
        }
        Command::Plan(PlanCmd::Password { name }) => {
            config.plan(name)?;
            let password = if std::io::stdin().is_terminal() {
                rpassword::prompt_password("Backup password: ")?
            } else {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s.trim_end_matches(['\r', '\n']).to_string()
            };
            if password.is_empty() {
                bail!("the password cannot be empty; nothing was changed");
            }
            // Never replace a working password with one that does not open the backup.
            let plan = config.plan(name)?;
            if engine::destination_holds_backup(plan) {
                engine::init_plan(&config, plan, &password).context("that password does not open this backup; the saved one was not changed")?;
            }
            secrets::set_password(name, &password)?;
            if cli.json {
                out(serde_json::json!({ "ok": true }));
            } else {
                println!("Password saved to the keychain.");
            }
        }
        Command::Plan(PlanCmd::Recovery { name }) => {
            config.plan(name)?;
            // Shown to a person at a terminal only: never into a pipe, a log or a script.
            if !std::io::stdout().is_terminal() || cli.json {
                bail!("the recovery password is only shown at a terminal, to a person");
            }
            // From the keychain only: the environment override is one value for
            // every backup and may not be this backup's password at all.
            let password = secrets::keychain_password(name).context("this backup's recovery password is not in the keychain on this computer")?;
            println!("Recovery password for \"{name}\":\n\n    {password}\n");
            println!("Write it down or save it in a password manager. It is the only way to open\nthis backup if this computer is lost.");
        }
        Command::Plan(PlanCmd::Folders { name, add, remove }) => {
            let folders = add.iter().map(|s| std::fs::canonicalize(s).with_context(|| format!("folder not found: {}", s.display()))).collect::<Result<Vec<_>>>()?;
            let plan = config.plan_mut(name)?;
            let added: Vec<String> = folders.iter().filter(|f| plan.add_source(f)).map(|f| f.display().to_string()).collect();
            for f in remove {
                // Often it is gone from the disk, so it is taken as written too.
                if !plan.remove_source(f) && !std::fs::canonicalize(f).is_ok_and(|real| plan.remove_source(&real)) {
                    if plan.sources.len() == 1 {
                        bail!("{} is not taken out: a backup needs at least one folder", f.display());
                    }
                    bail!("{} is not one of the folders of \"{name}\"", f.display());
                }
            }
            let all: Vec<String> = plan.sources.iter().map(|p| p.display().to_string()).collect();
            if !added.is_empty() || !remove.is_empty() {
                config.save()?;
            }
            if cli.json {
                out(serde_json::json!({ "ok": true, "folders": all, "added": added, "removed": remove }));
            } else {
                for f in &all {
                    println!("{f}{}", if added.contains(f) { "   (added: in the backup from the next one on)" } else { "" });
                }
                if added.len() < add.len() {
                    println!("A folder that is already protected was not added again.");
                }
            }
        }
        Command::Plan(PlanCmd::Schedule { name, when }) => {
            let schedule = gbackup_core::schedule::Schedule::parse(when)
                .with_context(|| format!("unknown schedule `{when}` (use off, hourly, every:6h, daily@14:30)"))?;
            config.plan_mut(name)?.schedule = schedule;
            config.save()?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "schedule": schedule }));
            } else {
                println!("\"{name}\" automatic backups: {}", schedule.describe());
            }
        }
        Command::Plan(PlanCmd::Filter { name, on, off, skip, unskip }) => {
            const BUILD: &str = "build-files"; // not in the library: a switch of its own
            for id in on.iter().chain(off.iter()) {
                if gbackup_core::filters::get(id).is_none() && id != BUILD {
                    bail!("no filter called `{id}` (see `gbackup filters`)");
                }
            }
            let plan = config.plan_mut(name)?;
            for rule in skip.iter().filter_map(|s| gbackup_core::filters::normalize(s)) {
                if let Some(why) = gbackup_core::filters::refusal(&rule, &plan.sources) {
                    bail!("{why}");
                }
            }
            if on.iter().chain(off).any(|id| id == BUILD) {
                plan.skip_build_files = on.iter().any(|id| id == BUILD);
            }
            for id in on.iter().filter(|id| *id != BUILD) {
                if !plan.filters.contains(id) {
                    plan.filters.push(id.clone());
                }
            }
            plan.filters.retain(|f| !off.contains(f));
            for s in skip {
                if let Some(p) = gbackup_core::filters::normalize(s) {
                    if !plan.excludes.contains(&p) {
                        plan.excludes.push(p);
                    }
                }
            }
            let drop: Vec<String> = unskip.iter().filter_map(|s| gbackup_core::filters::normalize(s)).collect();
            plan.excludes.retain(|e| !drop.contains(e) && !unskip.contains(e));
            let plan = plan.clone();
            config.save()?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "filters": plan.filters, "skip": plan.excludes, "skip_build_files": plan.skip_build_files }));
            } else {
                println!("\"{name}\" leaves out:");
                if plan.skip_build_files {
                    println!("  [on]  Developer build files (dependencies, compiler output)");
                }
                for f in gbackup_core::filters::LIBRARY {
                    println!("  [{}] {}", if plan.filters.iter().any(|x| x == f.id) { "on" } else { "  " }, f.name);
                }
                for e in &plan.excludes {
                    println!("  [on]  your own: {e}");
                }
                println!("Changes apply from the next backup. Files already backed up stay in older points in time.");
            }
        }
        Command::Plan(PlanCmd::Keep { name, rule }) => {
            let retention = gbackup_core::config::Retention::parse(rule)
                .with_context(|| format!("unknown keep rule `{rule}` (use smart, all, recent, recent:30d:12w)"))?;
            config.plan_mut(name)?.retention = retention;
            config.save()?;
            let plan = config.plan(name)?.clone();
            // Show the effect before the next backup applies it.
            let preview = engine::clean_up(&config, &plan, true, sink.clone());
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "retention": retention, "preview": preview.as_ref().ok() }));
            } else {
                println!("\"{name}\" keeps: {}", retention.describe());
                if let Ok(p) = preview {
                    if p.removed > 0 {
                        println!("The next backup will remove {} of {} points in time and keep {}.", p.removed, p.total, p.kept);
                    } else if p.total > 0 {
                        println!("Nothing to remove right now: all {} points in time are kept.", p.total);
                    }
                }
            }
        }
        Command::Cleanup { plan, preview } => {
            let plan = config.plan(plan)?;
            let r = engine::clean_up(&config, plan, *preview, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "cleanup": r }));
            } else if plan.retention == gbackup_core::config::Retention::KeepAll {
                println!("\"{}\" keeps everything, so there is nothing to clean up.\nChange that with: gbackup plan keep {} smart", plan.name, plan.name);
            } else {
                println!(
                    "{} {} of {} points in time, keeping {}.",
                    if r.preview { "Would remove" } else { "Removed" },
                    r.removed,
                    r.total,
                    r.kept
                );
                for t in r.removed_times.iter().take(20) {
                    println!("  {}", when(Some(*t)));
                }
                if r.space_reclaimed {
                    println!("Unused data was cleared out. Storage is released over about a day, as a safety margin.");
                }
            }
        }
        Command::Ls { plan, snapshot } => {
            let plan = config.plan(plan)?;
            let (id, path) = match snapshot.split_once(':') {
                Some((id, path)) => (id, Some(path)),
                None => (snapshot.as_str(), None),
            };
            let listing = engine::browse(&config, plan, id, path, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "listing": listing }));
            } else {
                println!("{}  ({})", listing.path, when(Some(listing.time_unix)));
                for e in &listing.entries {
                    if e.is_dir {
                        println!("  {:>10}  {}/", "", e.name);
                    } else {
                        println!("  {:>10}  {}", human(e.size), e.name);
                    }
                }
                if listing.entries.is_empty() {
                    println!("  (empty)");
                }
            }
        }
        Command::Find { plan, text, snapshot, limit } => {
            let plan = config.plan(plan)?;
            let found = engine::find(&config, plan, snapshot, text, *limit, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "matches": found }));
            } else if found.is_empty() {
                println!("Nothing named like \"{text}\" in that backup.");
            } else {
                for e in &found {
                    println!("{:>10}  {}{}", if e.is_dir { String::new() } else { human(e.size) }, e.path, if e.is_dir { "/" } else { "" });
                }
                if found.len() >= *limit {
                    println!("(first {limit} shown; narrow the search or raise --limit)");
                }
            }
        }
        Command::Versions { plan, path } => {
            let plan = config.plan(plan)?;
            let versions = engine::file_versions(&config, plan, path, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "versions": versions }));
            } else if versions.is_empty() {
                println!("No backup holds a file at {path}");
            } else {
                println!("{} version(s) of {path}", versions.len());
                for v in &versions {
                    let id: String = v.snapshot.chars().take(8).collect();
                    println!("  {id}  {:<34} {:>10}", when(Some(v.time_unix)), human(v.size));
                }
                println!("Restore one with:  gbackup restore {} \"<id>:{path}\" --to <folder>", plan.name);
            }
        }
        Command::RunDue => {
            use gbackup_core::schedule::{auto_status, Auto};
            let _ = engine::note_shares(&mut config);
            let now = chrono::Utc::now().timestamp();
            let mut results = Vec::new();
            let mut failed = false;
            for plan in config.plans.clone() {
                match auto_status(&config, &plan, now) {
                    Auto::Due => match engine::run_backup(&config, &plan, sink.clone()) {
                        Ok(r) => {
                            ui.clear();
                            if !cli.json {
                                println!("Backed up \"{}\": {} new data sent.", plan.name, human(r.destination.bytes_added));
                            }
                            results.push(serde_json::json!({ "plan": plan.name, "result": "backed_up", "report": r }));
                        }
                        // Still being made by the app or an earlier run: that is no failure.
                        Err(e @ gbackup_core::Error::Busy(_)) => {
                            if !cli.json {
                                println!("{e}");
                            }
                            results.push(serde_json::json!({ "plan": plan.name, "result": "running" }));
                        }
                        Err(e) => {
                            ui.clear();
                            failed = true;
                            if !cli.json {
                                eprintln!("Backup of \"{}\" FAILED: {e}", plan.name);
                            }
                            results.push(serde_json::json!({ "plan": plan.name, "result": "failed", "error": e.to_string() }));
                        }
                    },
                    Auto::Held { hold, .. } => {
                        if !cli.json {
                            println!("\"{}\": {}", plan.name, hold.describe());
                        }
                        results.push(serde_json::json!({ "plan": plan.name, "result": "held", "hold": hold }));
                    }
                    Auto::Waiting { next_unix } => {
                        results.push(serde_json::json!({ "plan": plan.name, "result": "not_due", "next_unix": next_unix }));
                    }
                    Auto::NotScheduled => {}
                }
            }
            if cli.json {
                out(serde_json::json!({ "ok": !failed, "plans": results }));
            } else if results.is_empty() {
                println!("No plans are scheduled. Set one with: gbackup plan schedule <name> daily@02:00");
            }
            if failed {
                std::process::exit(1);
            }
        }
        Command::Backup { plan, all } => {
            let names: Vec<String> = match (plan, all) {
                (Some(p), false) => vec![p.clone()],
                (None, true) => config.plans.iter().map(|p| p.name.clone()).collect(),
                _ => bail!("name a plan, or use --all"),
            };
            if names.is_empty() {
                bail!("there are no plans to back up");
            }
            let mut reports = Vec::new();
            let mut failures = Vec::new();
            for name in &names {
                let plan = config.plan(name)?.clone();
                match engine::run_backup(&config, &plan, sink.clone()) {
                    Ok(r) => {
                        ui.clear();
                        if !cli.json {
                            println!(
                                "Backed up \"{}\": {} files, {} checked, {} new data sent{}.",
                                r.plan,
                                r.destination.files,
                                human(r.destination.bytes_processed),
                                human(r.destination.bytes_added),
                                if r.retries_used > 0 { format!(" ({} retries)", r.retries_used) } else { String::new() },
                            );
                            match (&r.fast_restore, &r.fast_restore_problem) {
                                (Some(_), _) => println!("  Fast-restore copy is up to date."),
                                (None, Some(p)) => println!("  Fast-restore copy NOT updated: {p}"),
                                _ => {}
                            }
                            // The result, not progress: said with --quiet too.
                            if cli.quiet && r.destination.unreadable > 0 {
                                println!("  {} files or folders could not be read and are not in this backup.", r.destination.unreadable);
                            }
                        }
                        reports.push(r);
                    }
                    Err(e) => {
                        ui.clear();
                        if !cli.json {
                            eprintln!("Backup of \"{name}\" FAILED: {e}");
                        }
                        failures.push(serde_json::json!({ "plan": name, "error": e.to_string() }));
                    }
                }
            }
            if cli.json {
                out(serde_json::json!({ "ok": failures.is_empty(), "backups": reports, "failures": failures }));
            }
            if !failures.is_empty() {
                std::process::exit(1);
            }
        }
        Command::Snapshots { plan } => {
            let plan = config.plan(plan)?;
            let snaps = engine::list_snapshots(&config, plan, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "snapshots": snaps }));
            } else if snaps.is_empty() {
                println!("No backups yet for \"{}\".", plan.name);
            } else {
                println!("{:<10} {:<34} {:>9} {:>10}  {}", "ID", "WHEN", "FILES", "SIZE", "FAST RESTORE");
                for s in &snaps {
                    println!(
                        "{:<10} {:<34} {:>9} {:>10}  {}",
                        s.short_id,
                        when(Some(s.time_unix)),
                        s.files.map(|f| f.to_string()).unwrap_or_default(),
                        s.bytes.map(human).unwrap_or_default(),
                        if s.fast_restore { "yes" } else { "-" }
                    );
                }
            }
        }
        Command::Restore { plan, snapshot, to, overwrite } => {
            let plan = config.plan(plan)?;
            let target = absolute(to.clone())?;
            // Restoring over a folder replaces newer files with the backed-up ones.
            let has_files = std::fs::read_dir(&target).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.file_name() != ".DS_Store")));
            if has_files && !overwrite {
                bail!("{} already has files in it. Restore into a new or empty folder, or add --overwrite to replace files there with the backed-up versions", target.display());
            }
            let r = engine::restore(&config, plan, snapshot, &target, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": true, "restore": r }));
            } else {
                println!(
                    "Restored {} files ({}) to {}\nSource: {}",
                    r.files,
                    human(r.bytes),
                    r.target.display(),
                    match r.source {
                        engine::RestoreSource::FastRestore => "fast-restore copy on this computer (no download)",
                        engine::RestoreSource::Destination => "downloaded from the destination",
                    }
                );
            }
        }
        Command::Check { plan, full } => {
            let plan = config.plan(plan)?;
            let r = engine::check(&config, plan, *full, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::json!({ "ok": r.ok, "check": r }));
            } else if r.ok {
                for w in &r.warnings {
                    println!("  note: {w}");
                }
                println!(
                    "Backup \"{}\" is intact ({}).",
                    plan.name,
                    if r.read_data { "every stored byte verified" } else { "structure verified; use --full to verify every byte" }
                );
            } else {
                println!("Problems found in \"{}\":", plan.name);
                for p in r.destination_problems.iter() {
                    println!("  destination: {p}");
                }
                for p in r.fast_restore_problems.iter() {
                    println!("  fast-restore copy: {p}");
                }
            }
            if !r.ok {
                std::process::exit(2);
            }
        }
        Command::Update { check } => {
            let found = gbackup_core::update::look().map_err(|e| anyhow::anyhow!("could not look for a newer version, because the network connection to the release page failed: {e}"))?;
            let Some(release) = found else {
                if cli.json {
                    println!("{}", serde_json::json!({ "ok": true, "current": env!("CARGO_PKG_VERSION"), "newer": null }));
                } else {
                    println!("GBackup {} is the newest version.", env!("CARGO_PKG_VERSION"));
                }
                return Ok(());
            };
            if *check {
                if cli.json {
                    println!("{}", serde_json::json!({ "ok": true, "current": env!("CARGO_PKG_VERSION"), "newer": release.version }));
                } else {
                    println!("Version {} is out (this is {}). Install it with: gbackup update", release.version, env!("CARGO_PKG_VERSION"));
                }
                return Ok(());
            }
            let exe = gbackup_core::install::target().context("could not tell where GBackup is installed")?;
            let quiet = cli.quiet || cli.json;
            let place = gbackup_core::install::install(&release, &exe, &|words| {
                if !quiet {
                    eprintln!("{words}");
                }
            })
            .map_err(|e| anyhow::anyhow!("{e}. Download page: {}", gbackup_core::update::DOWNLOAD_URL))?;
            if cli.json {
                println!("{}", serde_json::json!({ "ok": true, "installed": release.version, "at": place.display().to_string() }));
            } else {
                println!("Version {} is installed at {}. An open GBackup window uses it after a restart.", release.version, place.display());
            }
        }
        #[cfg(windows)]
        Command::Setup { step } => match step.as_str() {
            "installed" => gbackup_core::daily::apply(&config)?,
            "removed" => gbackup_core::daily::uninstalled(&config, &gbackup_core::autostart::app_binary().context("the GBackup app was not found")?)?,
            _ => {
                if gbackup_core::autostart::app_open(&config.dir().join("app.lock")) {
                    std::process::exit(1);
                }
            }
        },
        Command::Mcp => {}
        Command::Logs { lines, path } => {
            let file = gbackup_core::logfile::path();
            if *path {
                println!("{}", file.map(|p| p.display().to_string()).unwrap_or_default());
            } else if cli.json {
                out(serde_json::json!({ "ok": true, "path": file, "lines": gbackup_core::logfile::tail(*lines) }));
            } else {
                let tail = gbackup_core::logfile::tail(*lines);
                if tail.is_empty() {
                    println!("The log is empty. It fills in as backups run.");
                }
                for line in tail {
                    println!("{line}");
                }
            }
        }
        Command::RecoveryDrive { plan, drive } => {
            let plan = config.plan(plan)?;
            let report = engine::make_recovery_drive(&config, plan, drive, sink.clone())?;
            ui.clear();
            if cli.json {
                out(serde_json::to_value(&report)?);
            } else {
                println!(
                    "Recovery drive ready at {}\n{} points in time ({} added now), {} on the drive.{}\nOpen \"START HERE.html\" on the drive for the steps. Keep your recovery password somewhere else: it is not on the drive.",
                    report.folder.display(),
                    report.points_in_time,
                    report.points_added,
                    human(report.bytes),
                    if report.app_included { " A copy of GBackup is on it too." } else { "" },
                );
            }
        }
        Command::Connect { folder } => {
            let folder = &absolute(folder.clone())?;
            let there = engine::backups_in(folder);
            if there.len() > 1 {
                bail!("there are {} backups in {}. Give the folder of the one you want: {}", there.len(), folder.display(), there.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
            }
            if there.is_empty() {
                bail!("no backup was found in {}", folder.display());
            }
            let password = match std::env::var(gbackup_core::secrets::PASSWORD_ENV) {
                Ok(p) if !p.is_empty() => p,
                _ => {
                    // A backup removed here left its password in the keychain, under its name (the folder's, as a rule).
                    let kept = there[0].file_name().and_then(|n| n.to_str()).filter(|n| config.plan(n).is_err()).and_then(|n| secrets::keychain_password(n).ok());
                    match kept.filter(|p| engine::opens(&config, &there[0], p)) {
                        Some(p) => p,
                        None => rpassword::prompt_password("Recovery password of that backup: ")?,
                    }
                }
            };
            config = Config::load()?;
            let plans = engine::connect_existing(&mut config, folder, &password)?;
            if cli.json {
                out(serde_json::json!({ "connected": plans.iter().map(|p| &p.name).collect::<Vec<_>>() }));
            } else {
                for plan in &plans {
                    println!("Connected to \"{}\". See its points in time with:  gbackup snapshots {}", plan.name, plan.name);
                }
                println!("Nothing in the backup was changed. Restore with:  gbackup restore <name> --to <folder>");
            }
        }
        Command::DailyCheck { action } => {
            use gbackup_core::daily;
            if action != "status" {
                config.settings.daily_check = Some(action == "on");
                config.save()?;
                daily::apply(&config)?;
            }
            let on = daily::enabled(&config);
            if cli.json {
                out(serde_json::json!({ "daily_check": on }));
            } else if on {
                println!("The daily check is on. Turn it off with: gbackup daily-check off");
            } else if config.settings.daily_check == Some(true) {
                println!("The daily check starts once a backup has a schedule.");
            } else {
                println!("The daily check is off. Turn it on with: gbackup daily-check on");
            }
        }
        Command::Autostart { action } => {
            use gbackup_core::autostart;
            if action != "status" {
                let app = autostart::app_binary().context("the GBackup app was not found next to this command, so there is nothing to start at login")?;
                autostart::set(action == "on", &app)?;
            }
            let on = autostart::enabled();
            if cli.json {
                out(serde_json::json!({ "start_at_login": on }));
            } else if on {
                println!("GBackup starts when you log in, quietly, so scheduled backups run. Turn it off with: gbackup autostart off");
            } else {
                println!("GBackup does not start by itself. Scheduled backups only run while the app is open.\nTurn it on with: gbackup autostart on");
            }
        }
        Command::Reports { action } => {
            use gbackup_core::report;
            if action == "on" || action == "off" {
                config.settings.problem_reports = action == "on";
                // Turning them on here is the person saying yes; the app's notice is not needed again.
                config.settings.reports_notice_seen = true;
                config.save()?;
            }
            let on = report::enabled(&config);
            if action == "test" {
                if !on {
                    bail!("problem reports are off, so nothing was sent. Turn them on with: gbackup reports on");
                }
                let sent = report::send("test", "a test report asked for with `gbackup reports test`", "cli");
                if cli.json {
                    out(serde_json::json!({ "sent": sent }));
                } else {
                    println!("{}", if sent { "Test report sent. Thank you." } else { "The test report could not be sent. Check the internet connection." });
                }
                if !sent {
                    std::process::exit(1);
                }
            } else if cli.json {
                out(serde_json::json!({ "problem_reports": on }));
            } else if on {
                println!("Problem reports are on. When something goes wrong, GBackup sends the error's wording, its version and your system to the GBackup team.\nNever file names, folder names, paths or passwords. Reports go only to the GBackup team and are never shared or sold.\nEach one is also written to the log (gbackup logs).\nTurn them off with: gbackup reports off     Privacy: {}", report::PRIVACY_URL);
            } else if config.settings.problem_reports && std::env::var_os(report::OFF_ENV).is_none() {
                println!("Problem reports are waiting for your say. Nothing has been sent.\nA report is the error's wording, GBackup's version and your system. Never file names, folder names, paths or passwords.\nTurn them on with: gbackup reports on     or off with: gbackup reports off     Privacy: {}", report::PRIVACY_URL);
            } else {
                println!("Problem reports are off. Nothing is sent.\nTurn them on with: gbackup reports on");
            }
        }
        Command::Reconnect { plan } => {
            let _ = engine::note_shares(&mut config);
            let plan = config.plan(plan)?;
            let connected = engine::destination_available(plan);
            let result = if connected {
                "already_connected"
            } else {
                let addresses = plan.share_addresses();
                if addresses.is_empty() {
                    "no_share_known"
                } else if !addresses.iter().any(|a| gbackup_core::share::reachable(a)) {
                    "not_reachable"
                } else {
                    gbackup_core::share::allow_now();
                    if engine::reconnect(plan) { "reconnected" } else { "could_not_connect" }
                }
            };
            if cli.json {
                out(serde_json::json!({ "ok": matches!(result, "already_connected" | "reconnected"), "result": result }));
            } else {
                println!("{}", match result {
                    "already_connected" => "The destination is connected.",
                    "reconnected" => "Reconnected. The destination is available again.",
                    "no_share_known" => "This backup is not on a network share GBackup knows about. Connect the drive and try again.",
                    "not_reachable" => "The storage box is not answering on this network. Backups will start by themselves when it is.",
                    _ => "The storage box answers, but the share would not connect. Open it once in Finder so the sign-in is saved.",
                });
            }
            if !matches!(result, "already_connected" | "reconnected") {
                std::process::exit(1);
            }
        }
        Command::Filters => {
            if cli.json {
                out(serde_json::json!({ "ok": true, "filters": gbackup_core::filters::LIBRARY }));
            } else {
                for f in gbackup_core::filters::LIBRARY {
                    println!("{:<18} {}{}", f.id, f.name, if f.recommended { "  (on for new backups)" } else { "" });
                    println!("{:<18} {}", "", f.description);
                    println!("{:<18} e.g. {}\n", "", f.examples());
                }
                println!("Switch them per backup:  gbackup plan filter <name> --on videos --off apps");
                println!("Add your own pattern:    gbackup plan filter <name> --skip '*.psd' --skip 'Old Stuff'");
            }
        }
        Command::Status => {
            if cli.json {
                let plans: Vec<_> = config
                    .plans
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "plan": shown(p),
                            "health": config.state(&p.name).health(chrono::Utc::now().timestamp()),
                            "state": config.state(&p.name),
                            "fast_restore_bytes": p.fast_restore.as_ref().map(|l| space::dir_size(l)),
                            "destination_space": engine::destination_space_quick(&config, p),
                        })
                    })
                    .collect();
                out(serde_json::json!({ "ok": true, "plans": plans }));
            } else if config.plans.is_empty() {
                println!("No plans yet. Create one with `gbackup plan add`.");
            } else {
                for p in &config.plans {
                    print_plan(&config, p);
                    println!();
                }
            }
        }
        Command::FastRestore(FastCmd::Preview { plan, path }) => {
            let plan = config.plan(plan)?;
            let path = match (path, &plan.fast_restore) {
                (Some(p), _) => absolute(p.clone())?,
                (None, Some(p)) => p.clone(),
                (None, None) => bail!("give a folder to preview, e.g. gbackup fast-restore preview {} ~/gbackup-local", plan.name),
            };
            let p = space::fast_restore_preview(&plan.sources, &path)?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "preview": p }));
            } else {
                print_preview(&p);
            }
        }
        Command::FastRestore(FastCmd::Enable { plan, path, force }) => {
            let path = absolute(path.clone())?;
            let current = config.plan(plan)?.clone();
            let p = space::fast_restore_preview(&current.sources, &path)?;
            if !cli.json {
                print_preview(&p);
            }
            if !p.fits && !force {
                bail!("not enough free space for the local copy (use --force to turn it on anyway)");
            }
            engine::fast_restore_place(&config, &current, &path)?;
            let password = secrets::get_password(plan)?;
            engine::init_fast_restore(&config, &path, &password)?;
            // Read again: adding up the folders took a while, and the app may have saved something.
            config = Config::load()?;
            config.plan_mut(plan)?.fast_restore = Some(path.clone());
            config.save()?;
            let mut state = config.state(plan);
            state.fast_restore_behind = true;
            config.save_state(plan, &state)?;
            if cli.json {
                out(serde_json::json!({ "ok": true, "preview": p }));
            } else {
                println!("\nFast restore is on. The local copy fills in on the next backup:\n  gbackup backup {plan}");
            }
        }
        Command::FastRestore(FastCmd::Disable { plan, delete }) => {
            let old = config.plan_mut(plan)?.fast_restore.take();
            config.save()?;
            let mut freed = None;
            if let (Some(path), true) = (&old, delete) {
                // Only ever delete a folder that holds a backup and nothing else.
                let size = space::dir_size(path);
                engine::delete_fast_restore(&config, config.plan(plan)?, path).context("fast restore is off, but its copy was not deleted; remove it by hand if you want the space back")?;
                freed = Some(size);
            }
            if cli.json {
                out(serde_json::json!({ "ok": true, "freed_bytes": freed }));
            } else {
                match (old, freed) {
                    (None, _) => println!("Fast restore was already off."),
                    (Some(_), Some(f)) => println!("Fast restore is off. Freed {}.", human(f)),
                    (Some(p), None) => println!("Fast restore is off. The local copy is still at {} (use --delete to free the space).", p.display()),
                }
            }
        }
    }
    Ok(())
}

/// A backup as it may be printed: a storage address or option can hold a sign-in.
pub(crate) fn shown(plan: &Plan) -> Plan {
    let mut plan = plan.clone();
    plan.destination = without_sign_in(&plan.destination);
    plan.destination_options.values_mut().for_each(|v| *v = "(set)".into());
    plan
}

/// `nas/Backups`, `\\nas\share` or a quoted `~/Backups` would become a folder
/// right here, on this computer's own disk. `backup`, `./nas/Backups` and
/// anything inside a folder that is here are meant as they are written.
fn probably_elsewhere(to: &str) -> Option<String> {
    let folder = engine::local_parent(to).filter(|f| !f.is_absolute())?;
    let first = folder.components().next()?;
    let plain = matches!(first, std::path::Component::Normal(_));
    let parts = to.trim_end_matches(['/', '\\']).contains(['/', '\\']) || to.starts_with('~');
    (plain && parts && !std::path::Path::new(first.as_os_str()).exists())
        .then(|| format!("{to} would be a new folder here, on this computer's own disk. Give the whole path, such as /Volumes/Backups/laptop. If you do mean a folder here, write ./{to}"))
}

fn absolute(p: PathBuf) -> Result<PathBuf> {
    Ok(std::path::absolute(&p).with_context(|| format!("bad path: {}", p.display()))?)
}

fn print_preview(p: &space::FastRestorePreview) {
    println!("Fast-restore copy at {}", p.path.display());
    println!("  Data being protected:  {}", human(p.estimated_bytes));
    println!("  Local copy uses now:   {}", human(p.current_bytes));
    println!("  Free on that drive:    {}", human(p.free_bytes));
    match p.free_after_bytes {
        Some(after) => println!("  Free afterwards:       about {}", human(after)),
        None => println!("  It does NOT fit: about {} more is needed.", human(p.estimated_bytes.saturating_sub(p.current_bytes).saturating_sub(p.free_bytes))),
    }
    println!("  The copy is compressed and deduplicated, so it is usually smaller than the data,\n  and it grows slowly as file history builds up.");
}

fn print_plan(config: &Config, p: &Plan) {
    let s = config.state(&p.name);
    use gbackup_core::config::Health;
    let health = match s.health(chrono::Utc::now().timestamp()) {
        Health::Damaged => "THE BACKUP HAS A PROBLEM",
        Health::NeedsAttention => "NEEDS ATTENTION",
        Health::NeverBackedUp => "never backed up",
        Health::GettingOld => "getting old",
        Health::FarFewerFiles => "FAR FEWER FILES THAN BEFORE",
        Health::Empty => "EMPTY: the folders held no files",
        Health::SomeSkipped => "backed up, some items skipped",
        Health::Protected => "protected",
    };
    println!("{}  [{health}]", p.name);
    for src in &p.sources {
        println!("  folder:        {}", src.display());
    }
    println!("  destination:   {}", without_sign_in(&p.destination));
    let shares = p.share_addresses();
    for (i, share) in shares.iter().enumerate() {
        // Shown without the user name.
        let shown = share.split_once("://").map(|(s, r)| format!("{s}://{}", r.rsplit('@').next().unwrap_or(r))).unwrap_or_default();
        let note = if i == 0 { " (reconnected by itself when it drops)" } else { "" };
        println!("  network share: {shown}{note}");
    }
    println!(
        "  build files:   {}",
        if p.skip_build_files { "skipped (dependencies, compiler output, caches)" } else { "included" }
    );
    println!("  last backup:   {}", when(s.last_success_unix));
    if let (Some(b), Some(a)) = (s.last_bytes_processed, s.last_bytes_added) {
        println!("  last run:      {} checked, {} new", human(b), human(a));
    }
    let room = engine::destination_space_quick(config, p);
    match (room.used_bytes, room.free_bytes) {
        (Some(used), Some(free)) => println!("  room there:    backup takes {}, {} free", human(used), human(free)),
        (None, Some(free)) => println!("  room there:    {} free", human(free)),
        _ => {}
    }
    match (room.expected_more_bytes, room.fits, s.last_success_unix) {
        (Some(more), Some(false), _) => println!("  NOT ENOUGH ROOM: up to {} still to come", human(more)),
        (Some(more), _, None) => println!("  still to come: up to {}", human(more)),
        (Some(more), _, Some(_)) => println!("  usually adds:  about {} a backup", human(more)),
        _ => {}
    }
    println!("  last verified: {}", when(s.last_verified_unix));
    println!("  history kept:  {}", p.retention.describe());
    {
        use gbackup_core::schedule::{auto_status, Auto};
        let line = match auto_status(config, p, chrono::Utc::now().timestamp()) {
            Auto::NotScheduled => "off (runs only when asked)".to_string(),
            Auto::Waiting { next_unix } => format!("{}, next {}", p.schedule.describe(), when(Some(next_unix)).split(" (").next().unwrap_or_default()),
            Auto::Due => format!("{}, due now", p.schedule.describe()),
            Auto::Held { hold, .. } => format!("{}. {}", p.schedule.describe(), hold.describe()),
        };
        println!("  automatic:     {line}");
    }
    match &p.fast_restore {
        Some(local) => println!(
            "  fast restore:  on, using {} at {}{}",
            human(space::dir_size(local)),
            local.display(),
            if s.fast_restore_behind { " (behind: missing the newest backup)" } else { "" }
        ),
        None => println!("  fast restore:  off (restores download from the destination)"),
    }
    if s.last_unreadable > 0 {
        println!("  skipped:       {} files or folders could not be read (gbackup logs)", s.last_unreadable);
    }
    if let (Some(before), Some(now)) = (s.files_before, s.last_files) {
        println!("  files:         {now} now, {before} before. Older points in time are all kept");
    }
    if s.check_problem.is_some() {
        println!("  problem:       stored data is damaged or missing. Back up again, then: gbackup check {} --full", p.name);
    }
    if let Some(e) = &s.last_error {
        println!("  last error:    {e}");
    }
}
