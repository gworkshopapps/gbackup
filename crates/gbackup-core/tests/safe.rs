//! A damaged fast copy never stands in the way of a restore, a removed backup
//! never takes another one with it, and a cut-short run is not forgotten.

use std::sync::Arc;

use gbackup_core::config::{Config, Plan};
use gbackup_core::{engine, NullSink};

#[test]
fn restore_falls_back_and_deleting_spares_other_backups() {
    let root = std::env::temp_dir().join(format!("gbackup-safe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (source, dest, fast) = (root.join("source"), root.join("dest"), root.join("fast"));
    std::fs::create_dir_all(&source).unwrap();
    std::env::set_var("GBACKUP_HOME", root.join("home"));
    std::env::set_var("GBACKUP_PASSWORD", "test-only-password");
    std::fs::write(source.join("a.txt"), "worth keeping ".repeat(5000)).unwrap();
    let plan = |name: &str, more: &str| -> Plan { toml::from_str(&format!("name = {name:?}\nsources = [{:?}]\ndestination = {:?}\n{more}", source.display().to_string(), dest.display().to_string())).unwrap() };
    let one = plan("one", &format!("fast_restore = {:?}\n", fast.display().to_string()));
    let two = plan("two", "");
    let mut config = Config::load().unwrap();
    for p in [&one, &two] {
        config.add_plan(p.clone()).unwrap();
        engine::init_plan(&config, p, "test-only-password").unwrap();
        engine::run_backup(&config, p, Arc::new(NullSink)).unwrap();
    }

    // The weekly check: a sound backup passes and is noted; one changed byte is found.
    assert!(engine::quick_check(&config, &two, Arc::new(NullSink)).unwrap().ok);
    let state = config.state("two");
    assert!(state.last_check_unix.is_some() && state.last_verified_unix.is_none());
    let pack = std::fs::read_dir(dest.join("data")).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).max_by_key(|p| p.metadata().unwrap().len()).unwrap().path();
    let sound = std::fs::read(&pack).unwrap();
    let mut bytes = sound.clone();
    bytes[10] ^= 1;
    std::fs::write(&pack, bytes).unwrap();
    assert!(!engine::quick_check(&config, &two, Arc::new(NullSink)).unwrap().ok, "damage goes unnoticed");
    assert!(config.state("two").check_problem.is_some(), "and it is remembered");
    std::fs::write(&pack, sound).unwrap();
    assert!(engine::quick_check(&config, &two, Arc::new(NullSink)).unwrap().ok);
    assert!(config.state("two").check_problem.is_some(), "a part read back does not clear it");
    assert!(engine::check(&config, &two, true, Arc::new(NullSink)).unwrap().ok);
    assert!(config.state("two").check_problem.is_none(), "reading everything does");
    // One that cannot be made is no problem of the backup, but it is said.
    std::fs::rename(&dest, root.join("gone")).unwrap();
    assert!(engine::quick_check(&config, &two, Arc::new(NullSink)).is_err());
    assert!(config.state("two").last_check_error.is_some() && config.state("two").check_problem.is_none());
    std::fs::rename(root.join("gone"), &dest).unwrap();
    assert!(engine::quick_check(&config, &two, Arc::new(NullSink)).unwrap().ok);
    assert!(config.state("two").last_check_error.is_none());

    // Every piece of the fast copy is damaged: the destination is used.
    for pack in std::fs::read_dir(fast.join("data")).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()) {
        let mut bytes = std::fs::read(pack.path()).unwrap();
        bytes[..40].fill(0);
        std::fs::write(pack.path(), bytes).unwrap();
    }
    let report = engine::restore(&config, &one, "latest", &root.join("out"), Arc::new(NullSink)).unwrap();
    assert_eq!(report.source, engine::RestoreSource::Destination);
    assert_eq!(std::fs::read(root.join("out/a.txt")).unwrap(), std::fs::read(source.join("a.txt")).unwrap());

    // A folder that is not there ends the run early; what a cut-short run sent is still picked up later.
    let mut state = config.state("one");
    state.in_progress = true;
    config.save_state("one", &state).unwrap();
    std::fs::rename(&source, root.join("away")).unwrap();
    assert!(engine::run_backup(&config, &one, Arc::new(NullSink)).is_err());
    assert!(config.state("one").unrecovered);
    std::fs::rename(root.join("away"), &source).unwrap();
    engine::run_backup(&config, &one, Arc::new(NullSink)).unwrap();
    assert!(!config.state("one").unrecovered);

    // Two backups in one folder: neither can be deleted with the other's files.
    assert!(engine::shared_with_another(&config, "one", &dest) && !engine::shared_with_another(&config, "one", &fast));
    config.remove_plan("one").unwrap();
    assert!(engine::delete_backup(&config, &one, &dest, Some("test-only-password")).is_err());
    // The same when the other one belongs to another computer.
    config.remove_plan("two").unwrap();
    assert!(engine::delete_backup(&config, &one, &dest, Some("test-only-password")).is_err());
    assert!(dest.join("config").is_file());
    engine::delete_backup(&config, &one, &fast, Some("test-only-password")).unwrap();
    assert!(!fast.exists());
    let _ = std::fs::remove_dir_all(&root);
}
