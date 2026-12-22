// "Be sober, be vigilant." 1 Peter 5:8 (KJV)
//! The daily check: the system's own timer starts GBackup once a day in a small
//! way (`--check-overdue`: no window, a few seconds) to say so when backups have
//! stopped happening. It works while GBackup is closed, and when its window
//! cannot open. The person is asked first; nothing is put in place before that.
//!
//! macOS: a LaunchAgent. Windows: a scheduled task. Linux: a systemd timer of
//! the person's own. Nothing needs administrator rights.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::schedule::Schedule;

/// What the system runs GBackup with.
pub const ARG: &str = "--check-overdue";

/// The person was asked and has not answered yet, and there is something to check.
pub fn to_ask(config: &Config) -> bool {
    config.settings.daily_check.is_none() && scheduled(config)
}

fn scheduled(config: &Config) -> bool {
    config.plans.iter().any(|p| p.schedule != Schedule::Off)
}

fn mark(config: &Config) -> PathBuf {
    config.dir().join("state").join("daily-check")
}

/// Whether the timer has been put in place.
pub fn enabled(config: &Config) -> bool {
    mark(config).is_file()
}

/// Windows cannot look whether GBackup is still there before starting it, so
/// its task ends by itself after 30 days and is made to last longer each week.
const RENEW_SECS: i64 = 7 * 86_400;

/// Put the timer in place, or take it away, when what is there is not what the
/// person asked for. Slow (it asks the system): not for the window's thread.
/// Done once per change: a timer the person removed themselves stays away.
pub fn keep(config: &Config) {
    // A copy with its own settings folder is a test, never the person's GBackup.
    if std::env::var_os("GBACKUP_HOME").is_some() {
        return;
    }
    if let Err(e) = apply(config) {
        crate::logfile::write(&format!("daily check: could not be changed: {e}"));
    }
}

/// `keep`, for whoever wants to hear what went wrong.
pub fn apply(config: &Config) -> Result<()> {
    let mark = mark(config);
    let there = std::fs::read_to_string(&mark).ok();
    if config.settings.daily_check != Some(true) || !scheduled(config) {
        if there.is_some() {
            remove()?;
            std::fs::remove_file(&mark)?;
            crate::logfile::write("daily check: off");
        }
        return Ok(());
    }
    let app = crate::autostart::app_binary().ok_or_else(|| Error::Invalid("the GBackup app was not found next to this command".into()))?;
    // Run from the disk image, or from where macOS puts unopened downloads: gone tomorrow.
    if app.starts_with("/Volumes") || app.to_string_lossy().contains("/AppTranslocation/") {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp();
    let (path, since) = there.as_deref().and_then(|t| t.split_once('\n')).map(|(p, t)| (p, t.trim().parse().unwrap_or(0))).unwrap_or(("", 0));
    let same = path == app.to_string_lossy();
    if same && (!cfg!(windows) || now - since < RENEW_SECS) {
        return Ok(());
    }
    put(&app, &mark, same)?;
    std::fs::create_dir_all(config.dir().join("state"))?;
    std::fs::write(&mark, format!("{}\n{now}", app.display()))?;
    if !same {
        crate::logfile::write("daily check: on");
    }
    Ok(())
}

/// Starts the check. When GBackup is gone ($0), the timer clears itself away:
/// nobody else would. Looked at twice, as an update moves the app for a moment.
#[cfg(unix)]
const START: &str = r#"[ -x "$0" ] || sleep 60; if [ -x "$0" ]; then exec "$0" --check-overdue; fi; rm -f "$1" "$2" "$3"; "#;

fn run(command: &mut Command) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = command.output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(Error::Invalid(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

#[cfg(target_os = "macos")]
const LABEL: &str = "io.gworkshop.gbackup.daily";

/// The LaunchAgent's file, and the person's part of launchd.
#[cfg(target_os = "macos")]
fn place() -> Result<(PathBuf, String)> {
    use std::os::unix::fs::MetadataExt;
    let home = PathBuf::from(std::env::var_os("HOME").ok_or_else(|| Error::Invalid("no home folder".into()))?);
    Ok((home.join(format!("Library/LaunchAgents/{LABEL}.plist")), format!("gui/{}", std::fs::metadata(&home)?.uid())))
}

#[cfg(target_os = "macos")]
fn put(app: &Path, mark: &Path, _renew: bool) -> Result<()> {
    let (file, mine) = place()?;
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let script = format!("{START}launchctl bootout {mine}/{LABEL}");
    let words: String = ["/bin/sh", "-c", &script, &app.to_string_lossy(), &mark.to_string_lossy(), &file.to_string_lossy()].iter().map(|w| format!("<string>{}</string>", esc(w))).collect();
    // AssociatedBundleIdentifiers: System Settings then lists it as GBackup, not as "sh".
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>{LABEL}</string>
  <key>AssociatedBundleIdentifiers</key><string>io.gworkshop.gbackup</string>
  <key>ProgramArguments</key><array>{words}</array>
  <key>RunAtLoad</key><true/>
  <key>StartCalendarInterval</key><dict><key>Hour</key><integer>10</integer><key>Minute</key><integer>0</integer></dict>
</dict></plist>
"#
    );
    // Not there yet is fine.
    let _ = run(Command::new("launchctl").args(["bootout", &format!("{mine}/{LABEL}")]));
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(&file, plist)?;
    run(Command::new("launchctl").args(["bootstrap", &mine]).arg(&file))
}

#[cfg(target_os = "macos")]
fn remove() -> Result<()> {
    let (file, mine) = place()?;
    let _ = run(Command::new("launchctl").args(["bootout", &format!("{mine}/{LABEL}")]));
    if file.exists() {
        std::fs::remove_file(&file)?;
    }
    Ok(())
}

#[cfg(windows)]
fn put(app: &Path, _mark: &Path, renew: bool) -> Result<()> {
    // The program's path as Windows shows it, without the \\?\ in front.
    let app = app.to_string_lossy().trim_start_matches(r"\\?\").replace('\'', "''");
    // One the person deleted is not brought back by making it last longer.
    let only = if renew { "if (-not (Get-ScheduledTask -TaskName 'GBackup daily check' -ErrorAction SilentlyContinue)) { exit 0 }; " } else { "" };
    // StartWhenAvailable: a day missed because the computer was off is made up for.
    run(Command::new("powershell").args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!(
            "$ErrorActionPreference='Stop'; {only}$t = New-ScheduledTaskTrigger -Daily -At '10:00'; $t.EndBoundary = (Get-Date).AddDays(30).ToString('s'); \
             Register-ScheduledTask -TaskName 'GBackup daily check' -Force -Trigger $t \
             -Action (New-ScheduledTaskAction -Execute '\"{app}\"' -Argument '{ARG}') \
             -Settings (New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -DeleteExpiredTaskAfter (New-TimeSpan -Seconds 0)) | Out-Null"
        ),
    ]))
}

#[cfg(windows)]
fn remove() -> Result<()> {
    run(Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", "Unregister-ScheduledTask -TaskName 'GBackup daily check' -Confirm:$false -ErrorAction SilentlyContinue; exit 0"]))
}

/// The service and the timer that starts it.
#[cfg(all(unix, not(target_os = "macos")))]
fn place() -> Result<(PathBuf, PathBuf)> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    let folder = base.ok_or_else(|| Error::Invalid("no home folder".into()))?.join("systemd/user");
    Ok((folder.join("gbackup-daily.service"), folder.join("gbackup-daily.timer")))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn put(app: &Path, mark: &Path, _renew: bool) -> Result<()> {
    let (service, timer) = place()?;
    // systemd reads \ " % and $ as its own.
    let word = |t: &str| format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%").replace('$', "$$"));
    let script = format!("{START}rm -f \"${{XDG_CONFIG_HOME:-$HOME/.config}}/systemd/user/timers.target.wants/gbackup-daily.timer\"; systemctl --user stop gbackup-daily.timer; systemctl --user daemon-reload");
    let words = [script.as_str(), &app.to_string_lossy(), &mark.to_string_lossy(), &service.to_string_lossy(), &timer.to_string_lossy()].map(word).join(" ");
    if let Some(folder) = service.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(&service, format!("[Unit]\nDescription=GBackup: says so when backups have stopped\n\n[Service]\nType=oneshot\nExecStart=/bin/sh -c {words}\n"))?;
    // Persistent: a day missed because the computer was off is made up for.
    std::fs::write(&timer, "[Unit]\nDescription=GBackup: daily check\n\n[Timer]\nOnCalendar=*-*-* 10:00:00\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n")?;
    run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
    run(Command::new("systemctl").args(["--user", "enable", "--now", "gbackup-daily.timer"]))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn remove() -> Result<()> {
    let _ = run(Command::new("systemctl").args(["--user", "disable", "--now", "gbackup-daily.timer"]));
    let (service, timer) = place()?;
    for file in [service, timer] {
        if file.exists() {
            std::fs::remove_file(file)?;
        }
    }
    run(Command::new("systemctl").args(["--user", "daemon-reload"]))
}

/// The backups to speak up about now, and note that it was done, so it is
/// said once a day at most however often the system runs the check.
pub fn to_say(config: &Config, now: i64) -> Vec<String> {
    if config.settings.daily_check != Some(true) {
        return Vec::new();
    }
    let mut late = crate::schedule::overdue(config, now);
    // One being made this moment is no news.
    late.retain(|name| crate::engine::plan_lock(config, name).is_ok());
    let mark = config.dir().join("state").join("daily-check-said");
    let said: Option<i64> = std::fs::read_to_string(&mark).ok().and_then(|t| t.trim().parse().ok());
    if late.is_empty() || said.is_some_and(|t| (0..20 * 3600).contains(&(now - t))) {
        return Vec::new();
    }
    let _ = std::fs::write(&mark, now.to_string());
    late
}
