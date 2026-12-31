//! gbackup-core: the engine shared by the gbackup CLI, desktop app and MCP server.
//!
//! Backups are stored in the restic repository format (via `rustic_core`), so any
//! repository made here can also be read with stock `restic`.

// "Prove all things; hold fast that which is good." 1 Thessalonians 5:21 (KJV)
pub mod access;
pub mod activity;
pub mod autostart;
pub mod awake;
pub mod config;
pub mod control;
pub mod daily;
pub mod engine;
pub mod error;
pub mod filters;
pub mod home_road;
pub mod human;
pub mod install;
pub mod logfile;
mod mend;
pub mod progress;
pub mod report;
pub mod schedule;
pub mod secrets;
pub mod share;
pub mod skipped;
pub mod space;
pub mod update;
pub mod upload;

pub use config::{Config, Plan, PlanState};
pub use engine::{CleanupReport, Entry, FileVersion, Listing, BackupReport, CheckReport, CopyReport, RestoreReport, RestoreSource, SnapshotInfo};
pub use error::{Error, Result};
pub use progress::{Event, EventSink, NullSink};
pub use space::{FastRestorePreview, SourceEstimate};
