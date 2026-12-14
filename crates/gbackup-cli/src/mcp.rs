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
                    let health = match (&state.last_error, state.last_success_unix) {
                        (Some(_), _) => "needs_attention",
                        (None, None) => "never_backed_up",
                        (None, Some(t)) if now - t > 3 * 86_400 => "getting_old",
                        _ => "protected",
                    };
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
                        "destination": p.destination,
                        "destination_connected": engine::destination_available(p),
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
            let snapshot = args.get("snapshot").and_then(Value::as_str).unwrap_or("latest");
            let report = engine::restore(&config, plan, snapshot, &target, sink()).map_err(e)?;
            Ok(json!({ "restore": report }))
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
            let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "gbackup", "title": "GBackup", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "GBackup manages encrypted, versioned backups on this computer. Call `status` first. `backup`, `run_due` and `verify` are safe to run at any time. `restore` only writes into a new or empty folder."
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
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(request) => handle(&request),
            Err(e) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": format!("parse error: {e}") } })),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
