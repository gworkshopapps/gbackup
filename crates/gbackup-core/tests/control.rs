//! Pause holds a real backup where it is, and Stop ends it without marking
//! it as failed; the next run then finishes the work.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gbackup_core::config::{Config, Plan};
use gbackup_core::{control, engine, Error, Event, EventSink};

const MB: u64 = 1024 * 1024;
/// Files per round, a quarter of a megabyte each.
const FILES: u32 = 480;
const ALL: u64 = FILES as u64 * MB / 4;

/// Files that neither compress nor repeat, so every byte has to be sent.
fn fill(folder: &Path, files: u32, seed: u64) {
    std::fs::create_dir_all(folder).unwrap();
    let mut x = seed;
    for n in 0..files {
        let bytes: Vec<u8> = (0..256 * 1024)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (x >> 33) as u8
            })
            .collect();
        std::fs::write(folder.join(format!("file-{seed}-{n}.bin")), bytes).unwrap();
    }
}

struct Watch {
    done: AtomicU64,
    acted: AtomicBool,
    at: u64,
    act: Box<dyn Fn() + Send + Sync>,
}

impl EventSink for Watch {
    fn emit(&self, event: Event) {
        if let Event::Progress { done, bytes: true, .. } = event {
            self.done.store(done, Ordering::SeqCst);
            if done >= self.at && !self.acted.swap(true, Ordering::SeqCst) {
                (self.act)();
            }
        }
    }
}

#[test]
fn pause_holds_and_stop_ends_a_backup() {
    let root = std::env::temp_dir().join(format!("gbackup-control-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, source, dest) = (root.join("home"), root.join("source"), root.join("dest"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    std::env::set_var("GBACKUP_HOME", &home);
    std::env::set_var("GBACKUP_PASSWORD", "test-only-password");
    fill(&source, FILES, 1);

    let plan: Plan = toml::from_str(&format!(
        "name = \"control\"\nsources = [{:?}]\ndestination = {:?}\n",
        source.display().to_string(),
        dest.display().to_string()
    ))
    .unwrap();
    let mut config = Config::load().unwrap();
    config.add_plan(plan.clone()).unwrap();
    config.save().unwrap();
    engine::init_plan(&config, &plan, "test-only-password").unwrap();

    // Pause part way: nothing moves while paused, and it finishes after Resume.
    control::reset();
    let seen: Arc<Mutex<Option<(u64, u64)>>> = Arc::new(Mutex::new(None));
    let watch = Arc::new_cyclic(|me: &std::sync::Weak<Watch>| {
        let (me, seen) = (me.clone(), seen.clone());
        Watch {
            done: AtomicU64::new(0),
            acted: AtomicBool::new(false),
            // The first sign of progress, so a fast computer cannot finish first.
            at: 1,
            act: Box::new(move || {
                control::pause();
                let (me, seen) = (me.clone(), seen.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    let first = me.upgrade().map(|w| w.done.load(Ordering::SeqCst)).unwrap_or(0);
                    std::thread::sleep(Duration::from_millis(1500));
                    let second = me.upgrade().map(|w| w.done.load(Ordering::SeqCst)).unwrap_or(0);
                    *seen.lock().unwrap() = Some((first, second));
                    control::resume();
                });
            }),
        }
    });
    let report = engine::run_backup(&config, &plan, watch.clone()).expect("a paused backup finishes once resumed");
    let (first, second) = seen.lock().unwrap().expect("the backup was paused part way");
    assert_eq!(first, second, "progress moved while paused");
    assert!(first < ALL, "paused only after the work was done: {first}");
    assert_eq!(report.destination.files, FILES as u64);

    // Stop part way: it ends as stopped, not as a failure.
    fill(&source, FILES, 2);
    control::reset();
    let watch = Arc::new(Watch { done: AtomicU64::new(0), acted: AtomicBool::new(false), at: ALL + 1, act: Box::new(control::stop) });
    let started = std::time::Instant::now();
    let stopped = engine::run_backup(&config, &plan, watch.clone());
    assert!(matches!(stopped, Err(Error::Stopped)), "got {stopped:?}");
    assert!(started.elapsed() < Duration::from_secs(20), "stop was slow");
    // The first half is already in the backup; the stop lands in the new half.
    assert!(watch.done.load(Ordering::SeqCst) < 2 * ALL, "it ran to the end before stopping");
    let state = Config::load().unwrap().state("control");
    assert!(state.last_error.is_none(), "a stop was recorded as a failure: {:?}", state.last_error);
    assert!(state.in_progress, "what was sent must be picked up by the next run");
    assert!(state.stopped_by_person, "a stop by hand must be remembered");
    let mut scheduled = plan.clone();
    scheduled.schedule = gbackup_core::schedule::Schedule::parse("hourly").unwrap();
    assert!(
        matches!(gbackup_core::schedule::auto_status(&Config::load().unwrap(), &scheduled, i64::MAX / 2), gbackup_core::schedule::Auto::Held { hold: gbackup_core::schedule::Hold::StoppedByPerson, .. }),
        "the schedule must leave a stopped backup alone"
    );
    // The lock is free again for the next run.
    assert!(engine::plan_lock(&config, "control").is_ok());

    // The next backup picks up and completes.
    control::reset();
    let report = engine::run_backup(&config, &plan, Arc::new(gbackup_core::NullSink)).expect("the backup after a stop completes");
    assert_eq!(report.destination.files, 2 * FILES as u64);
    let state = Config::load().unwrap().state("control");
    assert!(!state.in_progress && !state.stopped_by_person);
    let _ = std::fs::remove_dir_all(&root);
}
