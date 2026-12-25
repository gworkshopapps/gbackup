//! `gbackup mcp`: a Model Context Protocol server over standard input/output,
//! so AI assistants can check on, run and restore backups.
//!
//! The protocol here is small (JSON-RPC 2.0, one message per line), so it is
//! implemented directly rather than through an SDK.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use gbackup_core::schedule::{auto_status, Auto};
use gbackup_core::{config::Config, engine, space, NullSink};
use serde_json::{json, Value};

const PROTOCOL_VERSION: &str = "2025-06-18";

fn tools() -> Value {
    let plan = json!({ "type": "string", "description": "Name of the backup plan" });
    json!([
        {
            "name": "status",
            "description": "List every backup plan with its health: last successful backup, last error, last verification, schedule, and whether an automatic backup is waiting on something. Start here.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "backup",
            "description": "Run a backup plan now and wait for it to finish. Safe to repeat: only changed data is sent, and an interrupted run continues where it stopped. Can take a long time for a first backup.",
            "inputSchema": { "type": "object", "properties": { "plan": plan }, "required": ["plan"] }
        },
        {
            "name": "run_due",
            "description": "Run every scheduled plan that is due right now. Plans whose destination is not connected, or that are waiting for power, are reported as held and skipped.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "snapshots",
            "description": "List the points in time that can be restored for a plan, oldest first, with ids, sizes and whether each is available for fast (no-download) restore.",
            "inputSchema": { "type": "object", "properties": { "plan": plan }, "required": ["plan"] }
        },
        {
            "name": "restore",
            "description": "Restore a point in time into a folder. The target must be a new or empty folder: this tool refuses to write into a folder that already has files, so it can never overwrite existing work. Use snapshot 'latest' or an id from `snapshots`; append ':/path/inside/backup' to restore one file or folder.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": plan,
                    "snapshot": { "type": "string", "description": "Snapshot id or 'latest' (default), optionally followed by ':/sub/path'" },
                    "target": { "type": "string", "description": "Absolute path of a new or empty folder to restore into" }
                },
                "required": ["plan", "target"]
            }
        },
        {
            "name": "list_places",
            "description": "Drives and network shares connected to this computer right now, with free space: the places a backup could be kept. Also returns the folders most people protect (Documents, Desktop, Pictures) that exist here. Read-only. Use it when helping someone set up a backup.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_filters",
            "description": "The library of ready-made filters (what a backup can leave out: installed software, caches, temporary files, videos and so on), each with a plain description, examples for this computer, and whether it is recommended. Read-only.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "create_backup",
            "description": "Set up a new backup. Agree the folders and the destination with the person first (use list_places). The destination should be a drive or share other than the computer's own disk; GBackup makes its own folder there. A recovery password is generated and saved in this computer's keychain: it is NOT returned to you. Afterwards, tell the person to open GBackup, select the backup and press 'Show recovery password', and write it down, because it is the only way to open the backup if this computer is lost. Never ask them to tell you the password. Does not run the first backup: call `backup` next.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Short label: letters, numbers, dashes" },
                    "folders": { "type": "array", "items": { "type": "string" }, "description": "Absolute paths of the folders to protect" },
                    "destination": { "type": "string", "description": "Absolute path of the folder to keep the backup in, e.g. /Volumes/Drive/GBackup/documents" },
                    "filters": { "type": "array", "items": { "type": "string" }, "description": "Filter ids to switch on (see list_filters). Omit for the recommended set." },
                    "skip": { "type": "array", "items": { "type": "string" }, "description": "The person's own names or file types to leave out, e.g. '*.psd', 'Old Stuff'" },
                    "schedule": { "type": "string", "description": "off, hourly, every:6h, or daily@HH:MM (24-hour). Default daily@12:00." },
                    "keep": { "type": "string", "description": "History kept: smart (default), recent, or all" }
                },
                "required": ["name", "folders", "destination"]
            }
        },
        {
            "name": "change_backup",
            "description": "Change how an existing backup behaves: its schedule, how much history it keeps, and what it leaves out. Only the fields you pass are changed. Nothing already backed up is removed by this call; a shorter history takes effect at the next clean-up, so describe that to the person first (see cleanup_preview). Folders and destination cannot be changed here.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": plan,
                    "schedule": { "type": "string", "description": "off, hourly, every:6h, or daily@HH:MM" },
                    "keep": { "type": "string", "description": "smart, recent, recent:30d:12w, or all" },
                    "filters_on": { "type": "array", "items": { "type": "string" } },
                    "filters_off": { "type": "array", "items": { "type": "string" } },
                    "skip": { "type": "array", "items": { "type": "string" }, "description": "Add the person's own names or file types to leave out" },
                    "unskip": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["plan"]
            }
        },
        {
            "name": "cleanup_preview",
            "description": "Show which old points in time the backup's history rule would remove, without removing anything. Read-only.",
            "inputSchema": { "type": "object", "properties": { "plan": plan }, "required": ["plan"] }
        },
        {
            "name": "recovery_drive",
            "description": "Make, or bring up to date, a recovery drive for a backup: a full copy of the backup with all its history, a copy of GBackup and plain instructions, in a 'GBackup Recovery' folder on the given drive. The person can then restore on any computer with no network. Needs about as much free room as the backup uses. The recovery password is never written to the drive: remind the person to keep it somewhere else. Use list_places to find connected drives. Can take a long time for a large backup.",
            "inputSchema": { "type": "object", "properties": { "plan": plan, "drive": { "type": "string", "description": "The drive or folder to put it on" } }, "required": ["plan", "drive"] }
        },
        {
            "name": "reconnect",
            "description": "If a backup's network share has dropped, try to reconnect it (uses the sign-in the system already saved; never prompts). Reports whether the destination is available.",
            "inputSchema": { "type": "object", "properties": { "plan": plan }, "required": ["plan"] }
        },
        {
            "name": "logs",
            "description": "The recent log of what GBackup did and what went wrong: starts, steps, connection retries, warnings and full errors. Use it to explain a failure. Contains file paths but never passwords. Read-only.",
            "inputSchema": { "type": "object", "properties": { "lines": { "type": "integer", "description": "How many lines from the end, default 80" } } }
        },
        {
            "name": "browse",
            "description": "List the files and folders inside one folder of a point in time. Omit `path` to start at the top of the backup; pass an entry's `path` back to go deeper. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": plan,
                    "snapshot": { "type": "string", "description": "Snapshot id or 'latest' (default)" },
                    "path": { "type": "string", "description": "Folder inside the backup. Default: the top folder." }
                },
                "required": ["plan"]
            }
        },
        {
            "name": "find",
            "description": "Find files and folders by part of their name inside a point in time (letter case ignored). Returns full paths that can be given to `restore` as 'snapshot:/path'. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": plan,
                    "text": { "type": "string", "description": "Part of the file or folder name" },
                    "snapshot": { "type": "string", "description": "Snapshot id or 'latest' (default)" },
                    "limit": { "type": "integer", "description": "Maximum matches, default 100" }
                },
                "required": ["plan", "text"]
            }
        },
        {
            "name": "file_versions",
            "description": "List every distinct saved version of one file across all points in time, newest first, with the snapshot id to restore each from. Read-only.",
            "inputSchema": {
                "type": "object",
                "properties": { "plan": plan, "path": { "type": "string", "description": "Full path of the file as backed up" } },
                "required": ["plan", "path"]
            }
        },
        {
            "name": "verify",
            "description": "Check that a backup is intact. With full=true every stored byte is read back and checked (slow, thorough); otherwise only the structure is checked.",
            "inputSchema": {
                "type": "object",
                "properties": { "plan": plan, "full": { "type": "boolean", "description": "Read back every stored byte. Default false." } },
                "required": ["plan"]
            }
        },
        {
            "name": "fast_restore_preview",
            "description": "Report how much disk space a local fast-restore copy would use at a given folder, how much is free, and whether it fits. Changes nothing.",
            "inputSchema": {
                "type": "object",
                "properties": { "plan": plan, "path": { "type": "string", "description": "Folder for the local copy. Defaults to the plan's current fast-restore folder." } },
                "required": ["plan"]
            }
        }
    ])
}

fn arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("missing argument: {key}"))
}

fn call(name: &str, args: &Value) -> Result<Value, String> {
    let config = Config::load().map_err(|e| e.to_string())?;
    let sink = || Arc::new(NullSink) as Arc<dyn gbackup_core::EventSink>;
    let e = |e: gbackup_core::Error| e.to_string();
    match name {
        "status" => {
            let now = chrono::Utc::now().timestamp();
            let plans: Vec<Value> = config
                .plans
                .iter()
                .map(|p| {
                    let state = config.state(&p.name);
                    let health = state.health(now);
                    let automatic = match auto_status(&config, p, now) {
                        Auto::NotScheduled => json!({ "state": "off" }),
                        Auto::Waiting { next_unix } => json!({ "state": "scheduled", "next_unix": next_unix }),
                        Auto::Due => json!({ "state": "due" }),
                        Auto::Held { hold, .. } => json!({ "state": "held", "reason": hold.describe() }),
                    };
                    json!({
                        "plan": p.name,
                        "health": health,
                        "sources": p.sources,
                        "destination": crate::shown(p).destination,
                        "destination_connected": engine::destination_available(p),
                        "destination_space": engine::destination_space_quick(&config, p),
                        "schedule": p.schedule.describe(),
                        "automatic": automatic,
                        "fast_restore": p.fast_restore,
                        "state": state,
                    })
                })
                .collect();
            Ok(json!({ "plans": plans }))
        }
        "backup" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?.clone();
            let report = engine::run_backup(&config, &plan, sink()).map_err(e)?;
            Ok(json!({ "backup": report }))
        }
        "run_due" => {
            let now = chrono::Utc::now().timestamp();
            let mut results = Vec::new();
            for plan in config.plans.clone() {
                results.push(match auto_status(&config, &plan, now) {
                    Auto::Due => match engine::run_backup(&config, &plan, sink()) {
                        Ok(r) => json!({ "plan": plan.name, "result": "backed_up", "report": r }),
                        Err(gbackup_core::Error::Busy(_)) => json!({ "plan": plan.name, "result": "running" }),
                        Err(err) => json!({ "plan": plan.name, "result": "failed", "error": err.to_string() }),
                    },
                    Auto::Held { hold, .. } => json!({ "plan": plan.name, "result": "held", "reason": hold.describe() }),
                    Auto::Waiting { next_unix } => json!({ "plan": plan.name, "result": "not_due", "next_unix": next_unix }),
                    Auto::NotScheduled => json!({ "plan": plan.name, "result": "not_scheduled" }),
                });
            }
            Ok(json!({ "plans": results }))
        }
        "snapshots" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let snaps = engine::list_snapshots(&config, plan, sink()).map_err(e)?;
            Ok(json!({ "snapshots": snaps }))
        }
        "restore" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let target = PathBuf::from(arg(args, "target")?);
            if !target.is_absolute() {
                return Err("target must be an absolute path".into());
            }
            if target.exists() {
                let empty = std::fs::read_dir(&target).map(|mut d| d.next().is_none()).unwrap_or(false);
                if !empty {
                    return Err(format!(
                        "{} already has files in it. Choose a new or empty folder so nothing is overwritten.",
                        target.display()
                    ));
                }
            }
            // Not into a folder that is being backed up, nor into a backup itself,
            // whichever way the path is written (`..`, links, another letter case).
            let real = {
                let there = target.ancestors().find(|p| p.exists()).unwrap_or(&target);
                let rest = target.strip_prefix(there).unwrap_or(std::path::Path::new(""));
                if rest.components().any(|c| c == std::path::Component::ParentDir) {
                    return Err("target must be a plain path, without `..`".into());
                }
                let there = there.canonicalize().unwrap_or_else(|_| there.to_path_buf());
                if rest.as_os_str().is_empty() { there } else { there.join(rest) }
            };
            let inside = |outer: &std::path::Path| target.starts_with(outer) || real.starts_with(outer.canonicalize().unwrap_or_else(|_| outer.to_path_buf()));
            if config.plans.iter().any(|p| p.sources.iter().any(|s| inside(s)) || inside(std::path::Path::new(&p.destination)) || p.fast_restore.as_deref().is_some_and(inside)) {
                return Err("Choose a folder outside the folders being backed up and outside the backup itself.".into());
            }
            // The restored files are the person's own: private to them from the start.
            std::fs::create_dir_all(&target).map_err(|err| err.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700));
            }
            let snapshot = args.get("snapshot").and_then(Value::as_str).unwrap_or("latest");
            let report = engine::restore(&config, plan, snapshot, &target, sink()).map_err(e)?;
            Ok(json!({ "restore": report }))
        }
        "list_places" => Ok(json!({
            "places": space::connected_places(),
            "suggested_folders": space::suggested_folders().into_iter().map(|(name, path)| json!({ "name": name, "path": path })).collect::<Vec<_>>(),
        })),
        "list_filters" => Ok(json!({
            "filters": gbackup_core::filters::LIBRARY.iter().map(|f| json!({
                "id": f.id, "name": f.name, "description": f.description, "examples": f.examples(), "recommended": f.recommended,
            })).collect::<Vec<_>>(),
            "also": "Developer build files (dependency folders, compiler output) are left out by default for every backup.",
        })),
        "create_backup" => {
            use gbackup_core::config::Retention;
            use gbackup_core::schedule::Schedule;
            // With the override set, every backup would be opened with that one
            // password instead of its own, and the new backup could never be opened.
            if std::env::var(gbackup_core::secrets::PASSWORD_ENV).is_ok_and(|p| !p.is_empty()) {
                return Err(format!("{} is set for this program, so a new backup cannot be given its own password safely. Unset it and try again.", gbackup_core::secrets::PASSWORD_ENV));
            }
            let mut config = config;
            let name = arg(args, "name")?.to_string();
            let strings = |key: &str| -> Vec<String> {
                args.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
            };
            let folders = strings("folders");
            if folders.is_empty() {
                return Err("give at least one folder to protect".into());
            }
            let mut sources = Vec::new();
            for f in &folders {
                let p = PathBuf::from(f);
                if !p.is_absolute() {
                    return Err(format!("{f}: folders must be absolute paths"));
                }
                sources.push(std::fs::canonicalize(&p).map_err(|_| format!("folder not found: {f}"))?);
            }
            let destination = arg(args, "destination")?.to_string();
            if !std::path::Path::new(&destination).is_absolute() {
                return Err("destination must be an absolute path to a folder".into());
            }
            let filters = match args.get("filters").and_then(Value::as_array) {
                Some(_) => {
                    let ids = strings("filters");
                    for id in &ids {
                        if gbackup_core::filters::get(id).is_none() {
                            return Err(format!("no filter called `{id}` (see list_filters)"));
                        }
                    }
                    ids
                }
                None => gbackup_core::filters::recommended(),
            };
            let schedule = match args.get("schedule").and_then(Value::as_str) {
                Some(s) => Schedule::parse(s).ok_or_else(|| format!("unknown schedule `{s}`"))?,
                None => Schedule::Daily { hour: 12, minute: 0 },
            };
            let retention = match args.get("keep").and_then(Value::as_str) {
                Some(s) => Retention::parse(s).ok_or_else(|| format!("unknown history rule `{s}`"))?,
                None => Retention::Smart,
            };
            let mut plan = gbackup_core::Plan {
                snapshot_tag: None,
                name: name.clone(),
                sources,
                excludes: strings("skip").iter().filter_map(|x| gbackup_core::filters::normalize(x)).collect(),
                share: None,
                share_also: Vec::new(),
                filters,
                destination,
                destination_options: Default::default(),
                fast_restore: None,
                skip_build_files: true,
                retention,
                schedule,
                retries: 8,
            };
            if let Some(why) = plan.excludes.iter().find_map(|r| gbackup_core::filters::refusal(r, &plan.sources)) {
                return Err(format!("{why}. Nothing was created."));
            }
            if engine::destination_holds_backup(&plan) {
                return Err("that folder already holds a backup. Connecting to it needs its recovery password, which only the person should type: ask them to use New backup in the GBackup app and choose that folder.".into());
            }
            plan.share = engine::share_of(&plan);
            let password = gbackup_core::secrets::generate_password();
            config.add_plan(plan.clone()).map_err(e)?;
            // The password is stored before anything is made at the destination:
            // a backup whose password nobody has is worse than no backup, and
            // would leave that folder unusable for the next attempt.
            gbackup_core::secrets::set_password(&plan.name, &password).map_err(|err| format!("the backup was not created because its password could not be saved to the keychain: {err}"))?;
            if let Err(err) = engine::init_plan(&config, &plan, &password) {
                let _ = gbackup_core::secrets::delete_password(&plan.name);
                return Err(err.to_string());
            }
            config.save().map_err(e)?;
            gbackup_core::logfile::write(&format!("[{}] backup created through an assistant, kept at {}", plan.name, plan.destination));
            Ok(json!({
                "created": crate::shown(&plan),
                "recovery_password": "saved in this computer's keychain; not shown to assistants",
                "tell_the_person": format!("Open GBackup, select \"{name}\" and press \"Show recovery password\". Write it down or save it in a password manager: it is the only way to open this backup if this computer is lost."),
                "next": "Call `backup` to make the first backup.",
            }))
        }
        "change_backup" => {
            use gbackup_core::config::Retention;
            use gbackup_core::schedule::Schedule;
            let mut config = config;
            let name = arg(args, "plan")?.to_string();
            let strings = |key: &str| -> Vec<String> {
                args.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
            };
            for id in strings("filters_on").iter().chain(strings("filters_off").iter()) {
                if gbackup_core::filters::get(id).is_none() {
                    return Err(format!("no filter called `{id}` (see list_filters)"));
                }
            }
            let schedule = match args.get("schedule").and_then(Value::as_str) {
                Some(s) => Some(Schedule::parse(s).ok_or_else(|| format!("unknown schedule `{s}`"))?),
                None => None,
            };
            let retention = match args.get("keep").and_then(Value::as_str) {
                Some(s) => Some(Retention::parse(s).ok_or_else(|| format!("unknown history rule `{s}`"))?),
                None => None,
            };
            // An assistant may never cause backed-up history to be removed, now or
            // months from now. A rule that keeps less than the one in place is the
            // person's own decision, made in the app or at a terminal.
            let current = config.plan(&name).map_err(e)?;
            if retention.as_ref().is_some_and(|rule| !rule.keeps_as_much_as(&current.retention)) {
                return Err("That history rule keeps less than the one in place, so in time it would remove points in time. It was not applied. Shortening history is for the person to do themselves: in GBackup under \"History kept\", or with `gbackup plan keep`. Nothing was changed.".into());
            }
            // Nor may a rule leave out everything, which would empty every new backup.
            if let Some(why) = strings("skip").iter().filter_map(|x| gbackup_core::filters::normalize(x)).find_map(|r| gbackup_core::filters::refusal(&r, &current.sources)) {
                return Err(format!("{why}. Nothing was changed."));
            }
            let plan = config.plan_mut(&name).map_err(e)?;
            if let Some(s) = schedule {
                plan.schedule = s;
            }
            if let Some(r) = retention {
                plan.retention = r;
            }
            for id in strings("filters_on") {
                if !plan.filters.contains(&id) {
                    plan.filters.push(id);
                }
            }
            let off = strings("filters_off");
            plan.filters.retain(|f| !off.contains(f));
            for x in strings("skip") {
                if let Some(p) = gbackup_core::filters::normalize(&x) {
                    if !plan.excludes.contains(&p) {
                        plan.excludes.push(p);
                    }
                }
            }
            let drop: Vec<String> = strings("unskip").iter().filter_map(|x| gbackup_core::filters::normalize(x)).collect();
            plan.excludes.retain(|x| !drop.contains(x));
            let plan = plan.clone();
            config.save().map_err(e)?;
            gbackup_core::logfile::write(&format!("[{}] settings changed through an assistant", plan.name));
            Ok(json!({
                "plan": plan.name,
                "schedule": plan.schedule.describe(),
                "history_kept": plan.retention.describe(),
                "filters": plan.filters,
                "own_patterns": plan.excludes,
                "note": "Filter changes apply from the next backup. A shorter history removes old points in time at the next clean-up; use cleanup_preview to see which.",
            }))
        }
        "cleanup_preview" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let report = engine::clean_up(&config, plan, true, sink()).map_err(e)?;
            Ok(json!({ "history_kept": plan.retention.describe(), "preview": report }))
        }
        "recovery_drive" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let report = engine::make_recovery_drive(&config, plan, std::path::Path::new(arg(args, "drive")?), sink()).map_err(e)?;
            Ok(json!({
                "report": report,
                "note": "The drive restores on any computer: open START HERE.html on it. The recovery password is not on the drive. To use it on another computer the person runs GBackup there and chooses 'I already have a backup' (or `gbackup connect <drive>`), then types the password themselves.",
            }))
        }
        "reconnect" => {
            let mut config = config;
            let _ = engine::note_shares(&mut config);
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let result = if engine::destination_available(plan) {
                "already_connected"
            } else {
                let addresses = plan.share_addresses();
                if addresses.is_empty() {
                    "not_on_a_known_network_share"
                } else if !addresses.iter().any(|a| gbackup_core::share::reachable(a)) {
                    "storage_not_answering_on_this_network"
                } else {
                    gbackup_core::share::allow_now();
                    if engine::reconnect(plan) { "reconnected" } else { "could_not_connect" }
                }
            };
            Ok(json!({ "result": result, "destination_connected": engine::destination_available(plan) }))
        }
        "logs" => {
            let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(80).min(1000) as usize;
            Ok(json!({ "lines": gbackup_core::logfile::tail(lines) }))
        }
        "browse" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let snapshot = args.get("snapshot").and_then(Value::as_str).unwrap_or("latest");
            let path = args.get("path").and_then(Value::as_str);
            let listing = engine::browse(&config, plan, snapshot, path, sink()).map_err(e)?;
            Ok(json!({ "listing": listing }))
        }
        "find" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let snapshot = args.get("snapshot").and_then(Value::as_str).unwrap_or("latest");
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100).min(1000) as usize;
            let matches = engine::find(&config, plan, snapshot, arg(args, "text")?, limit, sink()).map_err(e)?;
            Ok(json!({ "matches": matches }))
        }
        "file_versions" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let versions = engine::file_versions(&config, plan, arg(args, "path")?, sink()).map_err(e)?;
            Ok(json!({ "versions": versions }))
        }
        "verify" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let full = args.get("full").and_then(Value::as_bool).unwrap_or(false);
            let report = engine::check(&config, plan, full, sink()).map_err(e)?;
            Ok(json!({ "verify": report }))
        }
        "fast_restore_preview" => {
            let plan = config.plan(arg(args, "plan")?).map_err(e)?;
            let path = match (args.get("path").and_then(Value::as_str), &plan.fast_restore) {
                (Some(p), _) => PathBuf::from(p),
                (None, Some(p)) => p.clone(),
                (None, None) => return Err("give a path: this plan has no fast-restore folder yet".into()),
            };
            let preview = space::fast_restore_preview(&plan.sources, &path).map_err(e)?;
            Ok(json!({ "preview": preview }))
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

fn handle(request: &Value) -> Option<Value> {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    // Notifications carry no id and get no reply.
    let id = id?;
    let result = match method {
        "initialize" => {
            // Answer with the client's version when this server speaks it, else with the newest it does.
            const SPOKEN: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
            let version = if SPOKEN.contains(&asked) { asked } else { PROTOCOL_VERSION };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "gbackup", "title": "GBackup", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "GBackup manages encrypted, versioned backups on this computer. You are helping a person who may know nothing about backups: use plain words, and say what you are about to do before you change anything.\n\nStart with `status`. To set up a first backup, use `list_places` and `list_filters`, agree the folders and the destination with the person, then `create_backup` and `backup`. After creating a backup, always tell them to open GBackup and write down the recovery password: you are never shown it, and must not ask for it.\n\nSafe at any time: status, backup, run_due, verify, snapshots, browse, find, file_versions, logs, list_places, list_filters, cleanup_preview, reconnect. `restore` only writes into a new or empty folder, so it can never overwrite work. `change_backup` alters schedule, history and filters; explain the effect first. It refuses a history rule that would remove any existing point in time, and a rule that leaves out everything: those are the person's own to make in the app. Nothing here deletes backed-up data except the automatic thinning of old history according to the rule the person chose. If something fails, read `logs` and explain the cause in one or two sentences.\n\nTo be ready for a lost computer, offer `recovery_drive`: it puts a full copy of the backup, the app and the steps on a USB drive. On a new computer the person opens GBackup and chooses 'I already have a backup' themselves, because that asks for the recovery password."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, is_error) = match call(name, &args) {
                Ok(v) => (serde_json::to_string_pretty(&v).unwrap_or_default(), false),
                Err(e) => (e, true),
            };
            Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
        }
        _ => Err(json!({ "code": -32601, "message": format!("method not found: {method}") })),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

pub fn serve() -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    // One bad message, or a fault inside one tool, must not end the session.
    for line in stdin.lock().split(b'\n') {
        let line = String::from_utf8_lossy(&line?).into_owned();
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) if request.is_object() => {
                let id = request.get("id").cloned();
                std::panic::catch_unwind(|| handle(&request)).unwrap_or_else(|_| {
                    id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": "GBackup hit an internal fault handling that request; it is in the log" } }))
                })
            }
            Ok(_) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32600, "message": "a request must be a JSON object" } })),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
