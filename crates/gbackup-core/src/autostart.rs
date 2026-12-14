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

/// The app (not the command line) that belongs to the running program.
pub fn app_binary() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidates: Vec<PathBuf> = if cfg!(target_os = "macos") {
        // The command line lives in GBackup.app/Contents/Resources/bin.
        vec![dir.join("GBackup"), dir.join("../../MacOS/GBackup"), dir.join("gbackup-app")]
    } else if cfg!(target_os = "windows") {
        vec![dir.join("GBackup-App.exe"), dir.join("gbackup-app.exe")]
    } else {
        vec![dir.join("gbackup-app")]
    };
    let is_app = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_lowercase().contains("app") || n == "GBackup");
    if is_app(&exe) {
        return Some(exe);
    }
    candidates.into_iter().find(|p| p.is_file()).and_then(|p| p.canonicalize().ok())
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

/// Whether GBackup is set to start at login.
pub fn enabled() -> bool {
    #[cfg(unix)]
    {
        entry().is_ok_and(|p| p.is_file())
    }
    #[cfg(windows)]
    {
        std::process::Command::new("reg").args(["query", RUN_KEY, "/v", "GBackup"]).output().is_ok_and(|o| o.status.success())
    }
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
        let done = command.output()?;
        if done.status.success() {
            Ok(())
        } else {
            Err(Error::Invalid(format!("Windows would not change the start-up entry: {}", String::from_utf8_lossy(&done.stderr).trim())))
        }
    }
}
