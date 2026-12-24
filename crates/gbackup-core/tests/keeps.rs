//! What a review in December 2026 found: ways a backup could be deleted by
//! mistake, stay damaged while every run says it is done, or hide versions.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gbackup_core::config::{Config, Plan};
use gbackup_core::{engine, NullSink};

const PASS: &str = "test-only-password";

fn sink() -> Arc<NullSink> {
    Arc::new(NullSink)
}

/// The largest stored piece: it holds file contents.
fn piece(repo: &Path) -> PathBuf {
    std::fs::read_dir(repo.join("data")).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).max_by_key(|p| p.metadata().unwrap().len()).unwrap().path()
}

// One test: the settings folder and the password are the whole program's.
#[test]
fn backups_are_kept_and_repaired() {
    let root = std::env::temp_dir().join(format!("gbackup-keeps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::env::set_var("GBACKUP_HOME", root.join("home"));
    std::env::set_var("GBACKUP_PASSWORD", PASS);
    let mut config = Config::load().unwrap();
    let mut make = |name: &str| -> Plan {
        let source = root.join(format!("{name}-files"));
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("a.txt"), "worth keeping ".repeat(5000)).unwrap();
        let plan: Plan = toml::from_str(&format!("name = {name:?}\nsources = [{:?}]\ndestination = {:?}", source.display().to_string(), root.join(name).display().to_string())).unwrap();
        config.add_plan(plan.clone()).unwrap();
        engine::init_plan(&config, &plan, PASS).unwrap();
        engine::run_backup(&config, &plan, sink()).unwrap();
        plan
    };
    let (one, two) = (make("one"), make("two"));
    let (home, away) = (root.join("one"), root.join("two"));

    // A fast-restore copy never goes where a backup is kept, its own or another,
    // and one that was put there earlier does not take the backup with it.
    for folder in [&home, &away] {
        let wrong = Plan { fast_restore: Some(folder.clone()), ..one.clone() };
        assert!(engine::init_plan(&config, &wrong, PASS).is_err());
        assert!(engine::delete_fast_restore(&config, &wrong, folder).is_err());
        assert!(folder.join("config").is_file());
    }

    // A stored piece goes missing. The check says so, and the next backup sends it again.
    let gone = piece(&home);
    std::fs::remove_file(&gone).unwrap();
    assert!(!engine::check(&config, &one, false, sink()).unwrap().ok);
    engine::run_backup(&config, &one, sink()).unwrap();
    engine::restore(&config, &one, "latest", &root.join("out"), sink()).unwrap();
    assert_eq!(std::fs::read(root.join("out/a.txt")).unwrap(), std::fs::read(one.sources[0].join("a.txt")).unwrap());
    assert!(config.state("one").check_problem.is_some(), "only reading everything clears it");
    assert!(engine::check(&config, &one, true, sink()).unwrap().ok);

    // Restoring over a damaged file of the same size and date puts it right.
    let file = root.join("out/a.txt");
    let (good, date) = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
    let mut bad = good.clone();
    bad[100] ^= 1;
    std::fs::write(&file, bad).unwrap();
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_modified(date).unwrap();
    assert_eq!(engine::restore(&config, &one, "latest", &root.join("out"), sink()).unwrap().files, 1);
    assert_eq!(std::fs::read(&file).unwrap(), good);

    // A fast-restore copy switched on later does not hide what was there before.
    let source = one.sources[0].canonicalize().unwrap().join("a.txt");
    let fast = Plan { fast_restore: Some(root.join("fast")), sources: vec![one.sources[0].canonicalize().unwrap()], ..one.clone() };
    let recorded = |p: &Plan| engine::browse(&config, p, "latest", None, sink()).unwrap().entries.into_iter().find(|e| e.name == "a.txt").unwrap().path;
    std::fs::write(&source, "first").unwrap();
    engine::run_backup(&config, &fast.clone(), sink()).unwrap();
    let before = {
        // The history from before the copy: switched off for one run.
        std::fs::write(&source, "second one").unwrap();
        let plain = Plan { fast_restore: None, ..fast.clone() };
        engine::run_backup(&config, &plain, sink()).unwrap();
        engine::file_versions(&config, &plain, &recorded(&plain), sink()).unwrap().len()
    };
    assert_eq!(engine::file_versions(&config, &fast, &recorded(&fast), sink()).unwrap().len(), before);

    // Another computer's backup of the same name in the same folder is not deleted.
    std::env::set_var("GBACKUP_TEST_HOST", "somebody-elses-computer");
    engine::run_backup(&config, &two, sink()).unwrap();
    std::env::remove_var("GBACKUP_TEST_HOST");
    config.remove_plan("two").unwrap();
    assert!(engine::delete_backup(&config, &two, &away, Some(PASS)).is_err());
    assert!(engine::delete_backup(&config, &two, &away, None).is_err(), "nobody can tell without the password");
    assert!(away.join("config").is_file());
    config.remove_plan("one").unwrap();
    engine::delete_backup(&config, &one, &home, Some(PASS)).unwrap();
    assert!(!home.exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// A check may be made while a backup runs: what it finds must outlive that run.
#[test]
fn what_a_check_finds_during_a_backup_is_kept() {
    let dir = std::env::temp_dir().join(format!("gbackup-found-{}", std::process::id()));
    let config = Config::load_from(&dir).unwrap();
    let mut run = config.state("a");
    let mut check = config.state("a");
    check.check_problem = Some("a piece is gone".into());
    config.save_state("a", &check).unwrap();
    run.last_files = Some(3);
    engine::save_run(&config, "a", &mut run).unwrap();
    let after = config.state("a");
    assert_eq!((after.check_problem.as_deref(), after.last_files), (Some("a piece is gone"), Some(3)));
    let _ = std::fs::remove_dir_all(&dir);
}
