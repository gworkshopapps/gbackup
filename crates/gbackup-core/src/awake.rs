//! Keeps the computer from going to sleep by itself while a backup runs, if
//! the person switched that on. Only when plugged in and not while paused.
//! Closing the lid still puts a laptop to sleep.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::Duration;

/// Awake for as long as this is held.
pub struct Awake(#[allow(dead_code)] Sender<()>);

/// Start keeping the computer awake. Best effort: a system that offers no way
/// to do it simply sleeps as it always did.
pub fn hold() -> Awake {
    let (awake, over) = channel::<()>();
    std::thread::spawn(move || {
        let mut held = None;
        loop {
            // Looked at again and again: the plug may be pulled half-way.
            if crate::schedule::on_battery_percent().is_none() && !crate::control::paused() {
                held.get_or_insert_with(Hold::new);
            } else {
                held = None;
            }
            if over.recv_timeout(Duration::from_secs(10)) != Err(RecvTimeoutError::Timeout) {
                break;
            }
        }
    });
    Awake(awake)
}

/// The system's own helper, which also ends by itself when this program does.
#[cfg(unix)]
struct Hold(Option<std::process::Child>);

#[cfg(unix)]
impl Hold {
    fn new() -> Self {
        use std::process::{Command, Stdio};
        let mut command;
        if cfg!(target_os = "macos") {
            command = Command::new("/usr/bin/caffeinate");
            command.args(["-s", "-w", &std::process::id().to_string()]);
        } else {
            // GNOME goes by its own list, everything else by the system's.
            let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_lowercase().contains("gnome"));
            command = Command::new(if gnome { "gnome-session-inhibit" } else { "systemd-inhibit" });
            command.args(if gnome { ["--app-id", "GBackup", "--inhibit", "idle", "--reason", "A backup is running"] } else { ["--who", "GBackup", "--what", "idle", "--why", "A backup is running"] });
            // Ends when our side of its input closes, whatever closes it.
            command.arg("cat");
        }
        Self(command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok())
    }
}

#[cfg(unix)]
impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            drop(child.stdin.take());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Windows remembers the wish for the thread that made it.
#[cfg(windows)]
struct Hold;

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

#[cfg(windows)]
const CONTINUOUS: u32 = 0x8000_0000;

#[cfg(windows)]
impl Hold {
    fn new() -> Self {
        const SYSTEM_REQUIRED: u32 = 1;
        // SAFETY: takes and returns plain numbers, and may be called from any thread.
        unsafe { SetThreadExecutionState(CONTINUOUS | SYSTEM_REQUIRED) };
        Self
    }
}

#[cfg(windows)]
impl Drop for Hold {
    fn drop(&mut self) {
        // SAFETY: as above.
        unsafe { SetThreadExecutionState(CONTINUOUS) };
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn holds_while_wanted_and_lets_go() {
        if crate::schedule::on_battery_percent().is_some() {
            return;
        }
        let me = format!("caffeinate -s -w {}$", std::process::id());
        let there = || std::process::Command::new("pgrep").args(["-f", &me]).output().unwrap().status.success();
        let becomes = |wanted: bool| (0..100).any(|_| there() == wanted || { std::thread::sleep(Duration::from_millis(100)); false });
        let awake = hold();
        assert!(becomes(true), "nothing keeps the computer awake");
        drop(awake);
        assert!(becomes(false), "still held after the backup");
    }
}
