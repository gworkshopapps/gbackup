//! What people do most, done in the real window code without a screen: every
//! button is found by its words and pressed, every result is looked up on disk.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use eframe::egui;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use gbackup_core::{config::Config, control, secrets};

use crate::App;

static ONE: Mutex<()> = Mutex::new(());
static PICKED: Mutex<VecDeque<Vec<PathBuf>>> = Mutex::new(VecDeque::new());

/// Settings folder, passwords and the stop switch belong to the whole program: one test at a time.
pub(crate) fn alone() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The answer of the system's "choose a folder" window. Nothing queued: Cancel.
pub(crate) fn picked() -> Vec<PathBuf> {
    PICKED.lock().unwrap().pop_front().unwrap_or_default()
}

/// Something to press, not the words beside it.
fn pressable(node: &egui_kittest::Node<'_>) -> bool {
    use egui::accesskit::Role;
    !matches!(node.accesskit_node().role(), Role::Label | Role::Window | Role::TextInput | Role::PasswordInput)
}

/// A file that cannot be made smaller, so sending it slowly takes its time.
/// Slowness (`SLOW`) counts from 4 MB on: 2 seconds for each 4 MB.
const SLOW: &str = "2000";

fn noise(megabytes: usize) -> Vec<u8> {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    (0..megabytes * 125_000)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect()
}

struct Person {
    window: Harness<'static, App>,
    root: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

impl Person {
    fn new(name: &str) -> Self {
        let _alone = alone();
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("gbackup-everyday-{name}-{}", std::process::id()));
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs/letters")).unwrap();
        std::fs::write(root.join("docs/a.txt"), "first").unwrap();
        std::fs::write(root.join("docs/letters/b.txt"), "dear").unwrap();
        for (k, v) in [("GBACKUP_HOME", root.join("home").to_str().unwrap()), ("GBACKUP_NO_REPORTS", "1"), ("GBACKUP_NO_UPDATE_CHECK", "1"), ("GBACKUP_WAIT_SECS", "1")] {
            std::env::set_var(k, v);
        }
        for k in ["GBACKUP_PASSWORD", "GBACKUP_NO_KEYCHAIN", "GBACKUP_SLOW_KBS"] {
            std::env::remove_var(k);
        }
        secrets::keep_in_memory_for_tests();
        PICKED.lock().unwrap().clear();
        control::reset();
        // No icon in the menu bar or on the Dock of the computer that tests.
        let mut config = Config::load().unwrap();
        config.settings.menu_bar_icon = false;
        config.settings.dock_progress = false;
        config.settings.reports_notice_seen = true;
        config.settings.problem_reports = false;
        config.settings.daily_check = Some(false);
        config.settings.language = "en".into();
        config.save().unwrap();
        Self { window: Self::open(), root, _alone }
    }

    fn open() -> Harness<'static, App> {
        let mut window = Harness::builder().with_size([980.0, 1400.0]).with_accessibility_check(false).build_eframe(|cc| App::new(cc));
        window.run_steps(3);
        window
    }

    /// GBackup is closed and opened again.
    fn reopen(&mut self) {
        self.window = Self::open();
    }

    fn at(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::create_dir_all(self.at(path).parent().unwrap()).unwrap();
        std::fs::write(self.at(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn will_pick(&self, path: &str) {
        PICKED.lock().unwrap().push_back(vec![self.at(path)]);
    }

    fn sees(&self, words: &str) -> bool {
        self.window.query_all_by_label_contains(words).next().is_some()
    }

    fn all_words(&self) -> String {
        let mut words = Vec::new();
        let mut nodes = vec![self.window.root()];
        while let Some(n) = nodes.pop() {
            words.extend(n.accesskit_node().label().or(n.accesskit_node().value()).map(|w| w.to_string()));
            nodes.extend(n.children());
        }
        words.join(" | ")
    }

    /// Wait for words to be on show, and say what is there when they do not come.
    #[track_caller]
    fn wait(&mut self, words: &str) {
        self.wait_until(words, |p| p.sees(words));
    }

    #[track_caller]
    fn wait_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            if started.elapsed() > Duration::from_secs(60) {
                if let Ok(folder) = std::env::var("GBACKUP_SHOTS") {
                    picture(&mut self.window, &PathBuf::from(folder).join("in-vain.png"));
                }
                panic!("waited in vain for: {what}\non show: {}", self.all_words());
            }
            self.window.step();
            std::thread::sleep(Duration::from_millis(15));
        }
        self.window.run_steps(2);
    }

    /// Press the first button with these words, as a person does: only one that can be pressed.
    #[track_caller]
    fn press(&mut self, words: &str) {
        self.press_nth(words, 0);
    }

    #[track_caller]
    fn press_nth(&mut self, words: &str, n: usize) {
        // Into view first, and pressed once it stands still: scrolling glides, and
        // a list that has just been read moves what is below or above it.
        let (mut at, mut press) = (egui::Pos2::ZERO, false);
        for round in 0..40 {
            {
                let node = self.window.query_all_by_label_contains(words).filter(|n| pressable(n)).nth(n);
                let node = node.unwrap_or_else(|| panic!("no button {words:?}; on show: {}", self.all_words()));
                assert!(!node.accesskit_node().is_disabled(), "{words:?} cannot be pressed now");
                press = node.rect().min == at;
                at = node.rect().min;
                if press {
                    node.click();
                } else if round == 0 {
                    node.scroll_to_me();
                }
            }
            self.window.run_steps(if press { 3 } else if round == 0 { 30 } else { 5 });
            if press {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{words:?} never stands still");
    }

    /// Open a drop-down list that shows `now`, and choose `new`.
    fn choose(&mut self, now: &str, new: &str) {
        {
            let list = self.window.query_all_by_role(egui::accesskit::Role::ComboBox).find(|n| n.value().is_some_and(|v| v == now));
            let list = list.unwrap_or_else(|| panic!("no list that shows {now:?}; on show: {}", self.all_words()));
            list.scroll_to_me();
        }
        self.window.run_steps(30);
        self.window.query_all_by_role(egui::accesskit::Role::ComboBox).find(|n| n.value().is_some_and(|v| v == now)).unwrap().click();
        self.window.run_steps(3);
        // The open list needs no scrolling: it is where it is, a moment after it opens.
        self.window.run_steps(12);
        self.window.query_all_by_label_contains(new).find(pressable).unwrap_or_else(|| panic!("{new:?} is not in the list")).click();
        self.window.run_steps(3);
    }

    fn can_press(&self, words: &str) -> bool {
        self.window.query_all_by_label_contains(words).any(|n| pressable(&n) && !n.accesskit_node().is_disabled())
    }

    fn type_into(&mut self, nth: usize, text: &str) {
        {
            let field = self.window.query_all_by_role(egui::accesskit::Role::TextInput).chain(self.window.query_all_by_role(egui::accesskit::Role::PasswordInput)).nth(nth).unwrap_or_else(|| panic!("no text field {nth}"));
            field.click();
        }
        self.window.run_steps(2);
        self.window.event(egui::Event::Text(text.into()));
        self.window.run_steps(2);
    }

    fn idle(&mut self) {
        self.wait_until("the job to end", |p| !p.window.state().busy());
    }

    fn points(&self) -> usize {
        self.window.query_all_by_label_contains("Restore all…").count()
    }

    /// The list of points in time has the newest backup in it.
    fn listed(&mut self) {
        self.wait_until("the newest point in time", |p| {
            let newest = p.config().state("docs").last_snapshot;
            let info = p.window.state().info.lock().unwrap();
            info.get("docs").is_some_and(|i| !i.loading && i.snapshots.as_ref().is_ok_and(|s| s.last().map(|s| &s.id) == newest.as_ref()))
        });
    }

    fn config(&self) -> Config {
        Config::load().unwrap()
    }

    /// Through the walkthrough, page by page, and the first backup.
    fn set_up(&mut self) {
        if self.sees("Set up my first backup") {
            self.press("Set up my first backup");
        }
        self.will_pick("docs");
        self.press("Add another folder…");
        self.press("Next");
        self.press("Next");
        self.will_pick("drive");
        self.press("Choose another folder…");
        // Until the folders are added up: the answer moves the buttons below it,
        // and a press at that very moment would miss.
        self.wait_until("the size of the folders", |p| !p.sees("Adding up your folders"));
        self.press("Next");
        self.press("Next");
        self.press("Create backup");
        self.wait("Write down your recovery password");
        assert!(self.sees("None yet") && self.sees("no backup yet") && self.sees("Next backup"), "{}", self.all_words());
        self.press("I saved it. Start the first backup");
        self.wait("Backup complete");
        self.wait("Restore all…");
    }

    fn back_up(&mut self) {
        let before = self.config().state("docs").last_snapshot;
        self.press("Back Up Now");
        self.wait_until("the backup", |p| !p.window.state().busy() && p.config().state("docs").last_snapshot != before);
        self.listed();
    }
}

fn picture(window: &mut Harness<'static, App>, to: &Path) {
    let picture = window.render().unwrap();
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let mut png = png::Encoder::new(std::fs::File::create(to).unwrap(), picture.width(), picture.height());
    png.set_color(png::ColorType::Rgba);
    png.write_header().unwrap().write_image_data(picture.as_raw()).unwrap();
}

fn same(a: &Path, b: &Path) {
    let list = |root: &Path| {
        let mut found = std::collections::BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(f) = folders.pop() {
            for e in std::fs::read_dir(&f).unwrap().flatten() {
                if e.path().is_dir() {
                    folders.push(e.path());
                } else {
                    use std::hash::{Hash, Hasher};
                    let (bytes, mut sum) = (std::fs::read(e.path()).unwrap(), std::hash::DefaultHasher::new());
                    bytes.hash(&mut sum);
                    found.insert(e.path().strip_prefix(root).unwrap().to_path_buf(), (bytes.len(), sum.finish()));
                }
            }
        }
        found
    };
    assert_eq!(list(a), list(b));
}

#[test]
fn first_backup_then_back_again() {
    let mut p = Person::new("first");
    assert!(p.sees("Welcome to GBackup"));
    p.set_up();
    assert!(p.sees("2 files"), "{}", p.all_words());
    // The status of the last backup, when it was and when the next one is stand at the top; its age in the side list too.
    let newest = p.config().state("docs").last_success_unix.unwrap();
    assert!(p.sees("Worked") && p.sees("When it was") && p.sees("just now") && p.sees(&crate::day_text(newest)) && p.sees("Next backup") && p.sees("12:00 PM"), "{}", p.all_words());
    let set_back = |p: &Person, secs: i64| {
        let mut state = p.config().state("docs");
        state.last_success_unix = Some(newest - secs);
        p.config().save_state("docs", &state).unwrap();
    };
    for (secs, words) in [(11 * 3600, "11 h ago"), (30 * 3600, "1 day ago"), (5 * 86_400, "5 days ago")] {
        set_back(&p, secs);
        p.window.run_steps(3);
        assert!(p.sees(&crate::day_text(newest - secs)), "{}", p.all_words());
        assert!(p.window.query_all_by_label(words).count() >= 2, "{words}: {}", p.all_words());
    }
    set_back(&p, 0);

    // Run now, pressed twice fast: one backup, no error.
    p.write("docs/a.txt", "second");
    p.press("Back Up Now");
    if p.can_press("Back Up Now") {
        p.press("Back Up Now");
    }
    p.idle();
    p.wait_until("two points in time", |p| p.points() == 2);
    assert!(!p.sees("did not finish"), "{}", p.all_words());

    // Verify.
    p.press("Verify");
    p.wait("Every stored byte was read back and is intact");

    p.wait("Restore all…");
    // Restore everything into an empty folder, and into one that has files.
    std::fs::create_dir_all(p.at("empty")).unwrap();
    p.will_pick("empty");
    p.press("Restore all…");
    p.wait("Restored 2 files");
    same(&p.at("docs"), &p.at("empty"));
    p.write("full/a.txt", "mine, newer");
    p.will_pick("full");
    p.press("Restore all…");
    p.wait_until("the restore", |p| !p.window.state().busy() && std::fs::read_dir(p.at("full")).unwrap().count() == 2);
    assert_eq!(p.read("full/a.txt"), "mine, newer", "a file that was there was overwritten");
    let new = std::fs::read_dir(p.at("full")).unwrap().flatten().find(|e| e.path().is_dir()).unwrap().path();
    same(&p.at("docs"), &new);

    p.idle();
    p.wait("Restore all…");
    // "Restore all" and then Cancel: nothing happens.
    p.press("Restore all…");
    assert!(!p.window.state().busy());

    // Browse, look at the versions of one file, take the old one back.
    p.press("Browse files");
    p.wait("a.txt");
    p.press("letters");
    p.wait("b.txt");
    assert!(!p.sees("a.txt"));
    // The path line leads back up. (The side list has a "docs, Protected" too.)
    p.window.query_all_by_label("docs").find(pressable).expect("no way back up").click();
    p.window.run_steps(3);
    p.wait("a.txt");
    p.press("Versions");
    p.wait_until("two versions", |p| p.window.query_all_by_label_contains("Restore this version…").count() == 2);
    std::fs::create_dir_all(p.at("one")).unwrap();
    p.will_pick("one");
    p.press_nth("Restore this version…", 1);
    p.idle();
    assert_eq!(p.read("one/a.txt"), "first");
    // Find by name.
    p.press("Browse files");
    p.wait("a.txt");
    p.type_into(0, "b.t");
    p.press("Find");
    p.wait("Search results");
    p.wait("b.txt");
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn folders_schedule_history_and_left_out() {
    let mut p = Person::new("change");
    p.set_up();
    // Add a folder, back up, take it out again.
    p.write("photos/p.jpg", "jpg");
    p.will_pick("photos");
    p.press("Add another folder…");
    p.back_up();
    assert_eq!(p.config().state("docs").last_files, Some(3));
    p.press_nth("Remove", 1);
    assert_eq!(p.config().plans[0].sources.len(), 2, "taken out without being asked");
    p.press("Stop backing up this folder");
    assert_eq!(p.config().plans[0].sources, [p.at("docs")]);

    // A folder with a comma in its name is left out, and no other.
    p.write("docs/Smith, John/x.txt", "x");
    p.write("docs/Smith/y.txt", "y");
    p.write("docs/letters/John/z.txt", "z");
    p.press("Change…");
    p.will_pick("docs/Smith, John");
    p.press("Leave out a folder…");
    p.press("Save");
    p.back_up();
    p.wait_until("the list", |p| p.points() == 3);
    std::fs::create_dir_all(p.at("out")).unwrap();
    p.will_pick("out");
    p.press("Restore all…");
    p.idle();
    assert!(p.at("out/Smith/y.txt").is_file() && p.at("out/letters/John/z.txt").is_file() && !p.at("out/Smith, John").exists());

    // The schedule.
    p.choose("Every day at 12:00 PM", "Every 6 hours");
    assert_eq!(p.config().plans[0].schedule, gbackup_core::schedule::Schedule::Every { hours: 6 });
    // A shorter history takes a second press, and "Keep it as it was" keeps it.
    p.choose("Smart (recommended)", "Recent only");
    assert_eq!(p.config().plans[0].retention, gbackup_core::config::Retention::Smart);
    p.press("Keep it as it was");
    assert_eq!(p.config().plans[0].retention, gbackup_core::config::Retention::Smart);

    // An emptied folder is never green, until the person says it is right.
    std::fs::rename(p.at("docs"), p.at("docs-full")).unwrap();
    std::fs::create_dir_all(p.at("docs")).unwrap();
    p.back_up();
    p.wait("Far fewer files than before");
    assert!(!p.sees("Your files are safe") && !p.sees("Backup complete"));
    p.press("That is right, I removed them");
    p.window.run_steps(3);
    assert!(!p.sees("A folder may have been emptied"));
    // The folder is gone altogether: said, with what to do.
    std::fs::remove_dir_all(p.at("docs")).unwrap();
    p.press("Back Up Now");
    p.wait("take it out of this backup under Folders");
    // Opened again later: "Failed", with the reason right under it and not only at the end of the page.
    p.reopen();
    p.wait("Failed");
    assert!(p.sees("the last good one: ") && p.window.query_all_by_label_contains("take it out of this backup under Folders").any(|n| n.rect().min.y < 300.0), "{}", p.all_words());
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn pause_stop_and_a_drive_that_goes_away() {
    let mut p = Person::new("stop");
    p.set_up();
    for i in 0..6 {
        p.write(&format!("docs/big{i}.bin"), &"0123456789abcdef".repeat(1000).chars().map(|c| ((c as u8) + i) as char).collect::<String>());
        std::fs::write(p.at(&format!("docs/r{i}.bin")), noise(12)).unwrap();
    }
    std::env::set_var("GBACKUP_SLOW_KBS", SLOW);
    p.press("Back Up Now");
    assert!(p.window.state().busy());
    p.press("Pause");
    assert!(control::paused());
    // Looking through an older point in time works while the backup is paused.
    p.press("Browse files");
    p.wait("a.txt");
    p.press("Back");
    p.press("Resume");
    assert!(!control::paused());
    // A second backup cannot be started on top, and removing waits.
    assert!(!p.can_press("Verify"));
    p.press("Stop");
    p.idle();
    p.wait("Stopped");
    assert!(p.config().state("docs").stopped_by_person);
    std::env::remove_var("GBACKUP_SLOW_KBS");
    p.back_up();
    // Stopped while its last piece was going out, the backup may still have become whole: then there are three.
    p.wait_until("the list", |p| (2..=3).contains(&p.points()));

    // The drive is pulled out during a backup: said in plain words, and it goes on once it is back.
    p.write("docs/new.txt", "new");
    std::env::set_var("GBACKUP_SLOW_KBS", SLOW);
    std::fs::write(p.at("docs/r9.bin"), noise(72)).unwrap();
    p.press("Back Up Now");
    p.window.run_steps(10);
    std::fs::rename(p.at("drive"), p.at("drive-away")).unwrap();
    p.wait("not connected");
    assert!(!p.sees("Your files are safe") && !p.sees("Backup complete"));
    std::env::remove_var("GBACKUP_SLOW_KBS");
    p.idle();
    // With the drive away the page says so, and not "0 restore points".
    p.reopen();
    p.wait("Connect it to see its points in time");
    let _ = std::fs::remove_dir_all(p.at("drive"));
    std::fs::rename(p.at("drive-away"), p.at("drive")).unwrap();
    p.press("Look again");
    p.wait("Restore all…");
    p.back_up();
    std::fs::create_dir_all(p.at("all")).unwrap();
    p.wait("Restore all…");
    p.will_pick("all");
    p.press("Restore all…");
    p.idle();
    same(&p.at("docs"), &p.at("all"));
    let _ = std::fs::remove_dir_all(&p.root);
}

#[test]
fn rename_remove_and_connect_again() {
    let mut p = Person::new("remove");
    p.set_up();
    let password = secrets::keychain_password("docs").unwrap();
    // A walkthrough left half-way is still there, and Cancel ends it.
    p.press("New backup");
    p.will_pick("docs");
    p.press("Add another folder…");
    p.press("Settings");
    p.press("Done");
    assert!(p.sees("Which folders should be protected?"), "the answers are gone");
    p.press("Cancel");

    // Remove, and "No, keep it".
    p.press("Remove this backup…");
    p.wait("Also delete the backed-up files");
    p.press("No, keep it");
    assert_eq!(p.config().plans.len(), 1);
    // Remove it: what is backed up stays, and so does its password.
    p.press("Remove this backup…");
    p.wait("Also delete the backed-up files");
    p.press("Yes, remove it");
    assert!(p.config().plans.is_empty() && p.at("drive/GBackup/docs/config").is_file());
    assert_eq!(secrets::keychain_password("docs").unwrap(), password);

    // "I already have a backup": a wrong password says so, the right one opens it.
    p.press("Set up a backup");
    p.will_pick("drive");
    p.press("I already have a backup");
    p.type_into(0, "not-it");
    p.press("Connect");
    p.wait("wrong password");
    p.press("Cancel");
    p.will_pick("drive");
    p.press("I already have a backup");
    p.type_into(0, &password);
    p.press("Connect");
    p.wait("Restore all…");
    std::fs::create_dir_all(p.at("back")).unwrap();
    p.will_pick("back");
    p.press("Restore all…");
    p.idle();
    same(&p.at("docs"), &p.at("back"));

    // The keychain lost the password: it can be typed again.
    secrets::delete_password("docs").unwrap();
    p.reopen();
    p.wait("The recovery password is needed");
    p.type_into(0, &password);
    p.press("Save");
    p.wait("Backups and restores work again");
    p.wait("Restore all…");
    assert_eq!(secrets::keychain_password("docs").unwrap(), password);

    // Remove it with its files: this backup's folder goes, what lies beside it stays.
    p.write("drive/GBackup/other/keep.txt", "keep");
    p.press("Remove this backup…");
    p.wait("Also delete the backed-up files");
    p.press("Also delete the backed-up files");
    p.press("Remove it and delete the backed-up files");
    p.wait_until("the backup to go", |p| p.config().plans.is_empty());
    assert!(!p.at("drive/GBackup/docs").exists());
    assert_eq!(p.read("drive/GBackup/other/keep.txt"), "keep");
    assert_eq!(p.read("docs/a.txt"), "first", "the person's own files");
    let _ = std::fs::remove_dir_all(&p.root);
}

/// With a question open, no key takes the answer that cannot be undone, and none reaches what lies behind.
#[test]
fn keys_never_answer_a_question_that_destroys() {
    use egui::Key;
    let mut p = Person::new("keys");
    p.set_up();
    let twice = |p: &mut Person, key: Key| {
        for _ in 0..2 {
            p.window.key_press(key);
            p.window.run_steps(2);
        }
        std::thread::sleep(Duration::from_millis(50));
        p.window.run_steps(3);
        // (GBackup's own weekly check may begin meanwhile: no key did that.)
        let job = p.window.state().run.lock().unwrap().as_ref().filter(|r| r.outcome.is_none() && r.kind != crate::watch::CHECKING).map(|r| r.kind);
        assert_eq!(job, None, "{key:?} started a job behind the question");
        assert_eq!(p.config().plans.len(), 1, "{key:?} removed the backup");
        assert!(p.at("drive/GBackup/docs/config").is_file(), "{key:?} deleted the backed-up files");
    };
    let keys = [Key::Enter, Key::Delete, Key::Backspace, Key::Space, Key::Escape];
    for with_files in [false, true] {
        for key in keys {
            // Asked for with the keyboard, so the button behind holds the focus.
            p.window.query_all_by_label_contains("Remove this backup…").next().unwrap().focus();
            p.window.run_steps(2);
            p.window.key_press(Key::Enter);
            p.window.run_steps(2);
            p.wait("Also delete the backed-up files");
            if with_files {
                p.press("Also delete the backed-up files");
                assert!(p.sees("This will be deleted for good:"));
            }
            twice(&mut p, key);
            if p.sees("Are you sure?") {
                // Space on the tick box may untick it; the question itself is still open.
                p.press("No, keep it");
            }
            assert!(!p.sees("Are you sure?"));
        }
    }
    // Shorter history, asked in the page.
    for key in keys {
        p.choose("Smart (recommended)", "Recent only");
        twice(&mut p, key);
        assert_eq!(p.config().plans[0].retention, gbackup_core::config::Retention::Smart, "{key:?} shortened the history");
        if p.sees("Keep it as it was") {
            p.press("Keep it as it was");
        }
    }
    // Quit while a backup runs: only Escape and the button answer, and Escape stays.
    std::env::set_var("GBACKUP_SLOW_KBS", SLOW);
    std::fs::write(p.at("docs/r.bin"), noise(72)).unwrap();
    p.press("Back Up Now");
    for key in keys {
        let ctx = p.window.ctx.clone();
        p.window.state_mut().quit(&ctx);
        p.window.run_steps(2);
        assert!(p.sees("A backup is running"));
        for _ in 0..2 {
            p.window.key_press(key);
            p.window.run_steps(2);
        }
        assert!(!p.window.state().quitting, "{key:?} quit in the middle of a backup");
        assert!(p.window.state().busy() && !control::stopping() && !control::paused(), "{key:?} reached the backup behind the question");
        if p.sees("Keep running") {
            p.press("Keep running");
        }
    }
    p.press("Stop");
    p.idle();
    std::env::remove_var("GBACKUP_SLOW_KBS");
    let _ = std::fs::remove_dir_all(&p.root);
}

/// Quitting stops the backups that run by themselves, and a restart does too
/// unless GBackup starts at login: both are said, with the way out beside it.
#[test]
fn quitting_and_restarting_never_stop_backups_unsaid() {
    use egui::Key;
    let mut p = Person::new("quit");
    p.set_up();
    let quit = |p: &mut Person| {
        let ctx = p.window.ctx.clone();
        p.window.state_mut().quit(&ctx);
        p.window.run_steps(3);
    };
    quit(&mut p);
    assert!(p.sees("Your scheduled backups will stop") && p.sees("docs:  Every day at 12:00 PM"), "{}", p.all_words());
    assert!(!p.window.state().quitting);
    for key in [Key::Enter, Key::Delete, Key::Backspace, Key::Space, Key::Escape] {
        for _ in 0..2 {
            p.window.key_press(key);
            p.window.run_steps(2);
        }
        assert!(!p.window.state().quitting, "{key:?} quit");
        quit(&mut p);
    }
    p.press("Keep running");
    assert!(!p.window.state().quitting && !p.sees("Your scheduled backups will stop"));

    // After a restart: offered on the page, turned on with one press.
    p.window.state_mut().at_login = false;
    p.window.run_steps(3);
    assert!(p.sees("After a restart this backup does not run"));
    p.press("Start GBackup when I log in");
    assert!(p.window.state().at_login && !p.sees("After a restart this backup does not run"));
    // "No" is remembered.
    p.window.state_mut().at_login = false;
    p.window.run_steps(3);
    p.press("No, I open it myself");
    assert!(!p.sees("After a restart this backup does not run") && p.config().settings.no_login_start);

    quit(&mut p);
    p.press("Quit and stop the backups");
    assert!(p.window.state().quitting);

    // Nothing scheduled: nothing to say, it just quits.
    p.window.state_mut().quitting = false;
    p.choose("Every day at 12:00 PM", "Off");
    quit(&mut p);
    assert!(p.window.state().quitting && !p.sees("Your scheduled backups will stop"));
    let _ = std::fs::remove_dir_all(&p.root);
}

/// The alarm of an old version that had only lost its connection is gone when
/// GBackup opens. A real one ticks off its first step once a backup is made,
/// and Verify ends it.
#[test]
fn an_alarm_ends_the_way_the_page_says() {
    let mut p = Person::new("alarm");
    p.set_up();
    let mut state = p.config().state("docs");
    let lost = "error reading pack 0819397b : `rustic_core` experienced an error related to `the backend`.";
    state.check_problem = Some(format!("{lost}; {lost}"));
    p.config().save_state("docs", &state).unwrap();
    p.reopen();
    assert!(p.sees("Your files are safe") && !p.sees("The backup has a problem"), "{}", p.all_words());

    // Found by a version that did not note when.
    state.check_problem = Some("pack 12 is missing".into());
    p.config().save_state("docs", &state).unwrap();
    p.reopen();
    p.wait("The backup has a problem");
    std::thread::sleep(Duration::from_millis(1100));
    p.back_up();
    let steps = p.window.query_all_by_label_contains("Back Up Now").filter(pressable).count();
    assert_eq!(steps, 1, "step 1 is not ticked off after a backup: {}", p.all_words());
    assert!(p.sees("Found on"));
    p.press_nth("Verify", 1);
    p.wait("Every stored byte was read back and is intact");
    assert!(!p.sees("The backup has a problem"));
    let _ = std::fs::remove_dir_all(&p.root);
}

/// The dot, the start sign, the pencil and the bin of a backup in the list all sit in the middle of its row.
#[test]
fn the_icons_of_a_row_sit_in_its_middle() {
    let mut p = Person::new("row");
    p.set_up();
    let name = p.window.query_all_by_label_contains("docs, ").next().expect("the row").rect();
    let mut middles = Vec::new();
    for shape in &p.window.output().shapes {
        let (what, drawn) = match &shape.shape {
            egui::Shape::Text(t) if [crate::icon::TRASH, crate::icon::PENCIL_SIMPLE].contains(&t.galley.text()) => (t.galley.text().to_string(), t.galley.mesh_bounds.translate(t.pos.to_vec2())),
            egui::Shape::Path(s) if s.points.len() == 3 => ("start".into(), s.visual_bounding_rect()),
            egui::Shape::Circle(c) if c.radius == 4.5 => ("dot".into(), c.visual_bounding_rect()),
            _ => continue,
        };
        if name.contains(drawn.center()) {
            middles.push((what, drawn.center().y - name.center().y));
        }
    }
    assert_eq!(middles.len(), 4, "{middles:?}");
    assert!(middles.iter().all(|(_, off)| off.abs() <= 0.75), "not in the middle of the row: {middles:?}");
    let _ = std::fs::remove_dir_all(&p.root);
}

/// Words broken in two, and words that run out of the place they are drawn in.
/// (Paths may break anywhere; Japanese, Chinese and Korean do.)
fn broken(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    let mut faults = Vec::new();
    for shape in shapes {
        let egui::Shape::Text(t) = &shape.shape else { continue };
        let place = t.galley.rect.translate(t.pos.to_vec2());
        if t.galley.text().contains(['/', '\\']) || !shape.clip_rect.intersects(place) {
            continue;
        }
        if place.right() > shape.clip_rect.right() + 1.0 {
            faults.push(format!("runs out at the right: {:?}", t.galley.text()));
        }
        let rows: Vec<String> = t.galley.rows.iter().map(|r| r.text()).collect();
        let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() && (c as u32) < 0x2e80);
        for (row, next) in t.galley.rows.iter().zip(&rows).zip(rows.iter().skip(1)) {
            if !row.0.ends_with_newline && letter(row.1.chars().last()) && letter(next.chars().next()) {
                faults.push(format!("a word is broken: {:?} | {next:?}", row.1));
            }
        }
    }
    faults
}

/// Pictures of every page in the smallest window, to look at: drawn without a screen.
/// `GBACKUP_SHOTS=<folder> GBACKUP_SHOT_LANGS=de,pl cargo test -p gbackup-app shots -- --ignored`
#[test]
#[ignore]
fn shots() {
    let out = PathBuf::from(std::env::var("GBACKUP_SHOTS").expect("GBACKUP_SHOTS"));
    std::fs::create_dir_all(&out).unwrap();
    every_page(Some(out), std::env::var("GBACKUP_SHOT_LANGS").unwrap_or("en,de".into()).split(',').collect());
}

/// The same pages without pictures: in every language, and in the letters of this system.
#[test]
fn no_word_is_broken_or_cut_off_in_any_language() {
    // First that such faults are seen at all.
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        ui.set_max_width(60.0);
        ui.label("Fehlgeschlagen");
        ui.set_clip_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(60.0, 60.0)));
        ui.add(egui::Label::new("goes on and on and on").extend());
    });
    out.textures_delta.clear();
    assert_eq!(broken(&out.shapes).len(), 2, "{:?}", broken(&out.shapes));
    every_page(None, crate::i18n::LANGS.iter().map(|(code, ..)| *code).collect());
}

/// Goes through every page and dialog. `out`: where pictures are wanted.
fn every_page(out: Option<PathBuf>, langs: Vec<&str>) {
    let mut p = Person::new("shots");
    p.set_up();
    std::fs::create_dir_all(p.at("A second folder with quite a long name/photos of the summer")).unwrap();
    let mut config = p.config();
    let second = p.at("A second folder with quite a long name/photos of the summer");
    config.plans[0].sources.push(second);
    config.save().unwrap();
    let faults = std::cell::RefCell::new(Vec::new());
    for lang in langs {
        let mut config = p.config();
        config.settings.language = lang.into();
        config.save().unwrap();
        let builder = Harness::builder().with_size([820.0, 560.0]).with_accessibility_check(false).allow_missing_glyphs();
        let mut window = if out.is_some() { builder.wgpu() } else { builder }.build_eframe(|cc| App::new(cc));
        let snap = |window: &mut Harness<'static, App>, name: &str| {
            for _ in 0..12 {
                window.step();
                std::thread::sleep(Duration::from_millis(if out.is_some() { 20 } else { 1 }));
            }
            if let Some(out) = &out {
                picture(window, &out.join(format!("{lang}-{name}.png")));
            }
            // After a change of size the scroll bar takes a few frames to find its place: only what stays counts.
            for _ in 0..40 {
                if broken(&window.output().shapes).is_empty() {
                    break;
                }
                window.step();
            }
            faults.borrow_mut().extend(broken(&window.output().shapes).into_iter().map(|f| format!("{lang}-{name}: {f}")));
        };
        snap(&mut window, "plan");
        let mut state = p.config().state("docs");
        state.files_before = Some(12_345);
        p.config().save_state("docs", &state).unwrap();
        snap(&mut window, "fewer");
        state.files_before = None;
        state.last_unreadable = 3;
        state.last_error = Some(format!("folder not found: {}. Put it back, connect its drive, or take it out of this backup under Folders", p.at("docs").display()));
        p.config().save_state("docs", &state).unwrap();
        window.set_size(egui::vec2(820.0, 1500.0));
        snap(&mut window, "error-whole-page");
        window.set_size(egui::vec2(820.0, 560.0));
        state.last_error = None;
        p.config().save_state("docs", &state).unwrap();
        window.state_mut().pending_remove = Some("docs".into());
        snap(&mut window, "remove");
        window.state_mut().pending_remove = None;
        window.state_mut().confirm_stop = true;
        window.state_mut().at_login = false;
        snap(&mut window, "quit");
        window.state_mut().confirm_stop = false;
        snap(&mut window, "restart-card");
        window.state_mut().settings_open = true;
        snap(&mut window, "settings");
        window.state_mut().settings_open = false;
        for step in 0..=5 {
            let mut form = crate::app::new_plan_form(true);
            form.step = step;
            form.name = "documents".into();
            form.sources = vec![p.at("docs"), p.at("A second folder with quite a long name/photos of the summer")];
            form.destination = p.at("drive/GBackup/docs").display().to_string();
            window.state_mut().form = Some(form);
            snap(&mut window, &format!("walk{step}"));
        }
        window.state_mut().form = None;
        // The rest: dialogs, a job at work, what went wrong, and the lists people change.
        let plan = p.config().plan("docs").unwrap().clone();
        window.state_mut().renaming = Some(("docs".into(), "docs".into(), Some("There is already a backup called \"docs\".".into())));
        snap(&mut window, "rename");
        window.state_mut().renaming = None;
        window.state_mut().adding_share = Some(("docs".into(), String::new(), None));
        snap(&mut window, "address");
        window.state_mut().adding_share = None;
        window.state_mut().open_skipped(&plan);
        snap(&mut window, "skipped");
        window.state_mut().skipped = None;
        window.state_mut().filter_edit = Some(("docs".into(), true, plan.filters.clone(), vec!["**/*.psd".into(), "/Users/sam/Old Stuff".into()], String::new()));
        snap(&mut window, "leave-out");
        window.state_mut().filter_edit = None;
        window.state_mut().connect = Some(crate::Connect { folder: p.at("drive"), found: true, password: String::new(), error: Some("wrong password".into()), opening: None });
        snap(&mut window, "connect");
        window.state_mut().connect = None;
        let sound = state.clone();
        state.check_problem = Some("x".into());
        state.check_problem_unix = Some(chrono::Utc::now().timestamp());
        p.config().save_state("docs", &state).unwrap();
        window.state_mut().config = p.config();
        snap(&mut window, "problem");
        state = sound;
        state.last_unreadable = 3;
        state.last_unreadable_own = Some(0);
        state.last_files = Some(705_198);
        state.last_check_error = Some("the check could not finish, because the backup's drive or the connection went away. Nothing was found damaged".into());
        p.config().save_state("docs", &state).unwrap();
        window.state_mut().config = p.config();
        window.state_mut().at_login = true;
        window.set_size(egui::vec2(980.0, 1500.0));
        snap(&mut window, "well-whole-page");
        window.set_size(egui::vec2(820.0, 560.0));
        *window.state().recovery.lock().unwrap() = Some(("docs".into(), "abcd-efgh-jkmn-pqrs-tuvw".into()));
        snap(&mut window, "recovery");
        *window.state().recovery.lock().unwrap() = None;
        for (kind, outcome) in [("Backing up", None), ("Verifying", None), (crate::CHECKING, None), ("Restoring", Some(Err("the drive is full".to_string()))), ("Backing up", Some(Err(crate::STOPPED.to_string())))] {
            let now = Instant::now();
            let name = format!("job-{}-{}", kind.to_lowercase().replace(' ', "-"), if outcome.is_some() { "over" } else { "on" });
            window.state_mut().handled_finish = true;
            *window.state().run.lock().unwrap() = Some(crate::Run {
                plan: "docs".into(), kind, phase: kind.into(), step: "Reading everything back".into(), done: 41_000_000_000, total: Some(326_800_000_000), bytes: true,
                step_started: now, started: now, retry: None, log: Vec::new(), outcome, automatic: false, samples: Default::default(), speed: 84e6,
                speed_history: (0..60).map(|n| 60e6 + (n * 7919 % 40) as f32 * 1e6).collect(), last_history: now, current: None, recent: Default::default(), sent_files: 412, same_files: 88_310,
            });
            snap(&mut window, &name);
        }
        *window.state().run.lock().unwrap() = None;
        window.state_mut().autobrowse = Some("docs".into());
        window.run_steps(3);
        std::thread::sleep(Duration::from_millis(900));
        snap(&mut window, "browse");
    }
    assert!(faults.borrow().is_empty(), "{}", faults.borrow().join("\n"));
    let _ = std::fs::remove_dir_all(&p.root);
}

/// The pictures for the website and the README: made-up names, paths and numbers only.
/// `GBACKUP_SHOTS=<folder> cargo test -p gbackup-app site_pictures -- --ignored` (before 6 PM, so the next backup is still to come)
#[test]
#[ignore]
fn site_pictures() {
    use crate::{Browser, BrowseData, Connect, Info};
    use gbackup_core::{config::PlanState, Entry, FileVersion, Listing, SnapshotInfo};
    use std::sync::Arc;
    let out = PathBuf::from(std::env::var("GBACKUP_SHOTS").expect("GBACKUP_SHOTS"));
    let p = Person::new("site");
    let now = chrono::Utc::now().timestamp();
    let (hour, day) = (3600, 86_400);
    let mut config = p.config();
    for (name, files, bytes, added, ago) in [("Pictures", 12_480u64, 86_400_000_000u64, 212_000_000u64, 2 * hour), ("Documents", 3_215, 4_800_000_000, 18_000_000, 2 * hour - 240)] {
        let plan = toml_plan(name);
        config.add_plan(plan).unwrap();
        let state = PlanState {
            last_success_unix: Some(now - ago),
            last_attempt_unix: Some(now - ago - 60),
            last_files: Some(files),
            last_bytes_processed: Some(bytes),
            last_bytes_added: Some(added),
            last_unreadable_own: Some(0),
            last_check_unix: Some(now - 2 * day),
            ..Default::default()
        };
        config.save_state(name, &state).unwrap();
    }
    config.save().unwrap();
    let mut window = Harness::builder().with_size([1200.0, 872.0]).with_pixels_per_point(2.0).with_accessibility_check(false).wgpu().build_eframe(|cc| App::new(cc));
    let settle = |window: &mut Harness<'static, App>| {
        for _ in 0..25 {
            window.step();
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    settle(&mut window);
    window.state_mut().at_login = true;
    let points: Vec<SnapshotInfo> = (0..14i64)
        .rev()
        .map(|n| SnapshotInfo {
            id: format!("{n:064}"),
            short_id: format!("{n:08}"),
            time_unix: now - 2 * hour - n * day,
            hostname: "sams-mac".into(),
            paths: vec!["/Users/sam/Pictures".into()],
            files: Some(12_480 - 9 * n as u64),
            bytes: Some(86_400_000_000 - 210_000_000 * n as u64),
            bytes_added: Some(if n == 13 { 1_400_000_000 } else { 90_000_000 + (n as u64 * 7919 % 11) * 41_000_000 }),
            fast_restore: false,
        })
        .collect();
    window.state().info.lock().unwrap().insert("Pictures".into(), Info { loading: false, snapshots: Ok(points), fast_bytes: None, fast_free: None, dest_used: Some(91_300_000_000), dest_free: Some(1_640_000_000_000) });
    settle(&mut window);
    picture(&mut window, &out.join("gbackup-main-dark@2x.png"));

    let plan = window.state().config.plan("Documents").unwrap().clone();
    let entry = |name: &str, kb: u64, ago: i64| Entry { name: name.into(), path: format!("/Users/sam/Documents/Letters/{name}"), is_dir: false, size: kb * 1000, modified_unix: Some(now - ago) };
    let data = BrowseData {
        loading: false,
        listing: Some(Ok(Listing {
            snapshot: "latest".into(),
            time_unix: now - 2 * hour,
            path: "/Users/sam/Documents/Letters".into(),
            root: "/Users/sam/Documents".into(),
            entries: vec![entry("Garden plan.docx", 300, 40 * day), entry("Letter to the bank.docx", 212, 9 * day), entry("Recipe book.docx", 460, 3 * hour)],
        })),
        found: None,
        versions: Some((
            "/Users/sam/Documents/Letters/Recipe book.docx".into(),
            Ok([(460, 2 * hour), (420, day + 2 * hour), (380, 4 * day + 2 * hour), (340, 12 * day + 2 * hour)].map(|(kb, ago)| FileVersion { snapshot: "latest".into(), time_unix: now - ago, size: kb * 1000, modified_unix: Some(now - ago) }).to_vec()),
        )),
    };
    window.state_mut().selected = Some("Documents".into());
    window.state_mut().browser = Some(Browser { plan, snapshot: "latest".into(), time_unix: now - 2 * hour, query: String::new(), data: Arc::new(Mutex::new(data)) });
    settle(&mut window);
    picture(&mut window, &out.join("gbackup-versions-dark@2x.png"));

    window.state_mut().browser = None;
    window.state_mut().connect = Some(Connect { folder: "/Volumes/Backup Drive/GBackup/documents".into(), found: true, password: String::new(), error: None, opening: None });
    settle(&mut window);
    picture(&mut window, &out.join("gbackup-existing-backup-dark@2x.png"));
    let _ = std::fs::remove_dir_all(&p.root);
}

fn toml_plan(name: &str) -> gbackup_core::Plan {
    gbackup_core::Plan {
        snapshot_tag: None,
        name: name.into(),
        sources: vec![format!("/Users/sam/{name}").into()],
        excludes: Vec::new(),
        filters: gbackup_core::filters::recommended(),
        share: None,
        share_also: Vec::new(),
        destination: format!("/Volumes/Backup Drive/GBackup/{}", name.to_lowercase()),
        destination_options: Default::default(),
        fast_restore: None,
        skip_build_files: true,
        schedule: gbackup_core::schedule::Schedule::Daily { hour: 18, minute: 0 },
        retention: gbackup_core::config::Retention::Smart,
        retries: 8,
    }
}
