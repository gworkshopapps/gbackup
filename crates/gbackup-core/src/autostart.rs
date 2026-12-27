// "Behold, he that keepeth Israel shall neither slumber nor sleep." Psalm 121:4 (KJV)
//! Starting GBackup when the person logs in, so scheduled backups happen
//! without anyone opening the app. It starts quietly (`--hidden`): no window,
//! only the icon in the menu bar or system tray.
//!
//! Each system has its own ordinary, visible place for this, and that place is
//! the only record: a LaunchAgent on macOS, the user's Run key on Windows, an
//! autostart entry on Linux. Nothing needs administrator rights.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// A path the way people and other programs write it: Windows gives back
/// `\\?\C:\...` for a real path, which not every part of it can start.
pub(crate) fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(rest) if cfg!(windows) && !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path,
    }
}

/// The app (not the command line) that belongs to the running program.
pub fn app_binary() -> Option<PathBuf> {
    let exe = plain(std::env::current_exe().ok()?.canonicalize().ok()?);
    let dir = exe.parent()?;
    let name = exe.file_name()?.to_str()?.to_lowercase();
    // Asked from the app itself. (Not decided by name alone on a Mac, where the
    // disk ignores letter case: "GBackup" and "gbackup" are one file there.)
    if name.starts_with("gbackup-app") || (cfg!(target_os = "macos") && dir.ends_with("Contents/MacOS")) {
        return Some(exe);
    }
    // Asked from the command line: the app that came with it.
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        // Installed: GBackup.app/Contents/Resources/bin/gbackup next to Contents/MacOS/GBackup.
        if let Some(bundle) = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")) {
            candidates.push(bundle.join("Contents/MacOS/GBackup"));
        }
        candidates.push(dir.join("gbackup-app"));
    } else if cfg!(target_os = "windows") {
        candidates.push(dir.join("GBackup-App.exe"));
        candidates.push(dir.join("gbackup-app.exe"));
    } else {
        candidates.push(dir.join("gbackup-app"));
    }
    candidates
        .into_iter()
        .filter_map(|p| p.canonicalize().ok().map(plain))
        // Never the running program itself: starting the command line at login does nothing.
        .find(|p| p.is_file() && *p != exe)
}

/// Whether GBackup is open (maybe only as its icon). `lock` is the file it
/// holds locked, which this takes for a moment only.
pub fn app_open(lock: &Path) -> bool {
    std::fs::File::open(lock).is_ok_and(|f| !fs4::fs_std::FileExt::try_lock_shared(&f).unwrap_or(true))
}

#[cfg(target_os = "macos")]
fn entry() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or_else(|| Error::Invalid("no home folder".into()))?;
    Ok(PathBuf::from(home).join("Library/LaunchAgents/io.gworkshop.gbackup.plist"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn entry() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    Ok(base.ok_or_else(|| Error::Invalid("no home folder".into()))?.join("autostart/gbackup.desktop"))
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// A helper program run from a windowed app must not flash a console window.
#[cfg(windows)]
fn quiet(command: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
}

/// Whether GBackup is set to start at login.
pub fn enabled() -> bool {
    #[cfg(unix)]
    {
        entry().is_ok_and(|p| p.is_file())
    }
    #[cfg(windows)]
    {
        quiet(std::process::Command::new("reg").args(["query", RUN_KEY, "/v", "GBackup"])).output().is_ok_and(|o| o.status.success())
    }
}

/// What the entry says, as the system keeps it.
fn written() -> Option<String> {
    #[cfg(unix)]
    {
        std::fs::read_to_string(entry().ok()?).ok()
    }
    #[cfg(windows)]
    {
        let out = quiet(std::process::Command::new("reg").args(["query", RUN_KEY, "/v", "GBackup"])).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// The program an entry starts: what stands between the marks around it.
fn program_in(entry: &str) -> Option<PathBuf> {
    let (open, close) = if entry.contains("<array>") { ("<array><string>", "</string>") } else { ("\"", "\" --hidden") };
    let text = entry.split_once(open)?.1.split_once(close)?.0;
    Some(PathBuf::from(text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("\\\"", "\"")))
}

/// An app that was moved or renamed would silently not start any more: an entry
/// whose program is gone is pointed at this one. Another copy's entry stays.
pub fn repair() {
    let gone = written().and_then(|e| program_in(&e)).is_some_and(|p| !p.exists());
    let Some(app) = app_binary().filter(|_| gone) else { return };
    // Not from the disk image, or from where macOS puts unopened downloads: gone tomorrow.
    if app.starts_with("/Volumes") || app.to_string_lossy().contains("/AppTranslocation/") {
        return;
    }
    crate::logfile::write(&format!("start at login: pointed at {} again ({})", app.display(), if set(true, &app).is_ok() { "done" } else { "failed" }));
}

/// Turn starting at login on or off. `app` is the GBackup app to start.
pub fn set(on: bool, app: &Path) -> Result<()> {
    let app_text = app.to_str().ok_or_else(|| Error::Invalid("the app's path is not plain text".into()))?;
    #[cfg(target_os = "macos")]
    {
        let path = entry()?;
        if !on {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            return Ok(());
        }
        let esc = app_text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>io.gworkshop.gbackup</string>
  <key>ProgramArguments</key><array><string>{esc}</string><string>--hidden</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict></plist>
"#
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, plist)?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let path = entry()?;
        if !on {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            return Ok(());
        }
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=GBackup\nComment=Starts GBackup quietly so scheduled backups run\nExec=\"{}\" --hidden\nIcon=gbackup\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            app_text.replace('"', "\\\"")
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, text)?;
        Ok(())
    }
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("reg");
        if on {
            command.args(["add", RUN_KEY, "/v", "GBackup", "/t", "REG_SZ", "/d", &format!("\"{app_text}\" --hidden"), "/f"]);
        } else {
            if !enabled() {
                return Ok(());
            }
            command.args(["delete", RUN_KEY, "/v", "GBackup", "/f"]);
        }
        let done = quiet(&mut command).output()?;
        if done.status.success() {
            Ok(())
        } else {
            Err(Error::Invalid(format!("Windows would not change the start-up entry: {}", String::from_utf8_lossy(&done.stderr).trim())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::program_in;

    #[test]
    fn the_program_of_an_entry_is_read_back() {
        let mac = "<key>ProgramArguments</key><array><string>/Applications/A &amp; B.app/Contents/MacOS/GBackup</string><string>--hidden</string></array>";
        assert_eq!(program_in(mac).unwrap().to_str(), Some("/Applications/A & B.app/Contents/MacOS/GBackup"));
        assert_eq!(program_in("Exec=\"/opt/g b/gbackup-app\" --hidden\nIcon=gbackup").unwrap().to_str(), Some("/opt/g b/gbackup-app"));
        assert_eq!(program_in("    GBackup    REG_SZ    \"C:\\Users\\Sam\\GBackup-App.exe\" --hidden\r\n").unwrap().to_str(), Some("C:\\Users\\Sam\\GBackup-App.exe"));
        assert_eq!(program_in("something else"), None);
    }
}
