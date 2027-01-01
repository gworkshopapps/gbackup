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

    // A look whether everything is there reads nothing back, and is not shown as a check.
    assert!(engine::check(&config, &two, false, Arc::new(NullSink)).unwrap().ok);
    assert!(config.state("two").last_verified_unix.is_none(), "a quick look is called verified");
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
    // A piece that could not be read, because the drive went away for a while, is
    // read again: sound is sound, and only what is then wrong or gone is a problem.
    let sink: Arc<dyn gbackup_core::EventSink> = Arc::new(NullSink);
    let unread = || vec![format!("error reading pack {} : the drive went away", &pack.file_name().unwrap().to_string_lossy()[..8])];
    let sound = std::fs::read(&pack).unwrap();
    assert!(engine::read_again(&two, unread(), &sink).unwrap().is_empty(), "a sound piece is called damaged");
    let mut bytes = sound.clone();
    bytes[10] ^= 1;
    std::fs::write(&pack, bytes).unwrap();
    assert_eq!(engine::read_again(&two, unread(), &sink).unwrap().len(), 1, "a changed piece passes");
    std::fs::remove_file(&pack).unwrap();
    assert_eq!(engine::read_again(&two, unread(), &sink).unwrap().len(), 1, "a missing piece passes");
    std::fs::write(&pack, &sound).unwrap();
    // The drive stays away: the check did not finish, which is not damage.
    std::env::set_var("GBACKUP_WAIT_SECS", "1");
    std::fs::rename(&dest, root.join("gone")).unwrap();
    assert!(engine::read_again(&two, unread(), &sink).is_err_and(|e| e.to_string().contains("could not finish")));
    std::fs::rename(root.join("gone"), &dest).unwrap();
    std::env::remove_var("GBACKUP_WAIT_SECS");

    // What is stored is out of reach while a restore runs, and comes back: the restore carries on by itself.
    let (data, away) = (dest.join("data"), root.join("data-away"));
    std::fs::rename(&data, &away).unwrap();
    let back = {
        let (away, data) = (away.clone(), data.clone());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            std::fs::rename(away, data).unwrap();
        })
    };
    engine::restore(&config, &two, "latest", &root.join("late"), sink.clone()).unwrap();
    back.join().unwrap();
    assert_eq!(std::fs::read(root.join("late/a.txt")).unwrap(), std::fs::read(source.join("a.txt")).unwrap());
    // Restored over files that are there: a link is replaced, what it points to is left alone.
    #[cfg(unix)]
    {
        let (over, precious) = (root.join("over"), root.join("precious"));
        std::fs::create_dir_all(&over).unwrap();
        std::fs::write(&precious, "not in the backup").unwrap();
        std::os::unix::fs::symlink(&precious, over.join("a.txt")).unwrap();
        engine::restore(&config, &two, "latest", &over, sink.clone()).unwrap();
        assert_eq!(std::fs::read(&precious).unwrap(), b"not in the backup", "a file outside the folder was overwritten");
        assert_eq!(std::fs::read(over.join("a.txt")).unwrap(), std::fs::read(source.join("a.txt")).unwrap());
    }
    // It stays out of reach: an error in plain words that says the files there are not whole.
    std::fs::rename(&data, &away).unwrap();
    let said = engine::restore(&config, &two, "latest", &root.join("never"), sink.clone()).unwrap_err().to_string();
    assert!(said.contains("are not complete") && said.contains("Delete that folder") && !said.contains("unwrap"), "{said}");
    std::fs::rename(&away, &data).unwrap();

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

    // Its points in time cannot be seen for a moment: nobody can tell whose they are, so nothing is deleted.
    let three = Plan { name: "three".into(), destination: root.join("dest3").display().to_string(), fast_restore: None, ..one.clone() };
    config.add_plan(three.clone()).unwrap();
    engine::init_plan(&config, &three, "test-only-password").unwrap();
    engine::run_backup(&config, &three, Arc::new(NullSink)).unwrap();
    let (at, aside) = (root.join("dest3"), root.join("aside"));
    let points = at.join("snapshots");
    let refused = || engine::delete_backup(&config, &three, &at, Some("test-only-password")).is_err();
    std::fs::rename(&points, &aside).unwrap();
    assert!(refused(), "the folder is not there");
    std::fs::create_dir(&points).unwrap();
    assert!(refused(), "the folder is empty");
    std::fs::remove_dir(&points).unwrap();
    std::fs::rename(&aside, &points).unwrap();
    // What a killed backup left behind is no reason to refuse.
    std::fs::write(at.join("data/00").join("0".repeat(64)), b"half a piece").unwrap();
    engine::delete_backup(&config, &three, &at, Some("test-only-password")).unwrap();
    assert!(!at.exists());
    let _ = std::fs::remove_dir_all(&root);
}
