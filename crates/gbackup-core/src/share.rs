//! Network shares: working out which share a folder lives on, and
//! reconnecting it when it has dropped (a laptop waking up, or coming home).
//!
//! Only the address is kept. The sign-in for the share stays where the
//! operating system put it when the user first connected.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The share address (`smb://user@host/Share`) for a folder on a mounted
/// network share, or None for local disks.
pub fn address_for(path: &Path) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let text = String::from_utf8(std::process::Command::new("mount").output().ok()?.stdout).ok()?;
        let path = path.to_string_lossy();
        // Lines look like: //user@host/Share on /Volumes/Share (smbfs, nodev, ...)
        let mut best: Option<(usize, String)> = None;
        for line in text.lines() {
            let Some((source, rest)) = line.split_once(" on ") else { continue };
            let Some((mount_point, kind)) = rest.rsplit_once(" (") else { continue };
            let scheme = if kind.starts_with("smbfs") {
                "smb"
            } else if kind.starts_with("afpfs") {
                "afp"
            } else if kind.starts_with("nfs") {
                "nfs"
            } else {
                continue;
            };
            let under = path == mount_point || path.starts_with(&format!("{mount_point}/"));
            if under && best.as_ref().is_none_or(|(len, _)| mount_point.len() > *len) {
                let address = match scheme {
                    // nfs sources are host:/export
                    "nfs" => format!("nfs://{}", source.replacen(":/", "/", 1)),
                    _ => format!("{scheme}:{source}"),
                };
                best = Some((mount_point.len(), address));
            }
        }
        best.map(|(_, a)| a)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        None
    }
}

fn host_and_port(address: &str) -> Option<(String, u16)> {
    let (scheme, rest) = address.split_once("://")?;
    let authority = rest.split('/').next()?;
    let host = authority.rsplit('@').next()?;
    let default = match scheme {
        "smb" => 445,
        "afp" => 548,
        "nfs" => 2049,
        _ => return None,
    };
    match host.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => Some((h.to_string(), p.parse().ok()?)),
        _ => Some((host.to_string(), default)),
    }
}

/// True when the machine holding the share answers on the network.
pub fn reachable(address: &str) -> bool {
    let Some((host, port)) = host_and_port(address) else { return false };
    let Ok(mut addrs) = (host.as_str(), port).to_socket_addrs() else { return false };
    addrs.any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok())
}

static LAST_TRY: Mutex<Option<Instant>> = Mutex::new(None);

/// Forget when the last attempt was, so the next `reconnect` tries at once
/// (used when the user asks for it by hand).
pub fn allow_now() {
    if let Ok(mut last) = LAST_TRY.lock() {
        *last = None;
    }
}

// "The LORD shall preserve thy going out and thy coming in from this time forth, and even for evermore."
// Psalm 121:8 (KJV)
/// Try to reconnect a share that has dropped. Quiet and polite: it only
/// tries when the machine answers, at most once every two minutes, and it
/// never asks the user for anything (a share needing a password it does not
/// have is simply left alone). Returns true when a connect was attempted.
pub fn reconnect(address: &str) -> bool {
    {
        let Ok(mut last) = LAST_TRY.lock() else { return false };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(120)) {
            return false;
        }
        *last = Some(Instant::now());
    }
    if !reachable(address) {
        return false;
    }
    crate::logfile::write(&format!("reconnecting the share {}", without_user(address)));
    #[cfg(target_os = "macos")]
    {
        // Finder's own mount, which uses the sign-in saved in the keychain.
        // The address is passed as an argument, never spliced into the script.
        let script = "on run argv\ntry\nwith timeout of 25 seconds\nmount volume (item 1 of argv)\nend timeout\nend try\nend run";
        let _ = std::process::Command::new("osascript").args(["-e", script, address]).output();
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// The address without the user name, for the log.
fn without_user(address: &str) -> String {
    match address.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((_, after)) => format!("{scheme}://{after}"),
            None => address.to_string(),
        },
        None => address.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_host_and_port() {
        assert_eq!(host_and_port("smb://greg@nas.local/Backups"), Some(("nas.local".into(), 445)));
        assert_eq!(host_and_port("smb://10.0.0.2/Backups"), Some(("10.0.0.2".into(), 445)));
        assert_eq!(host_and_port("smb://u@host:4450/Share/sub"), Some(("host".into(), 4450)));
        assert_eq!(host_and_port("afp://host/Share"), Some(("host".into(), 548)));
        assert_eq!(host_and_port("/Volumes/Drive"), None);
    }

    #[test]
    fn log_form_drops_the_user() {
        assert_eq!(without_user("smb://greg@nas/Backups"), "smb://nas/Backups");
        assert_eq!(without_user("smb://nas/Backups"), "smb://nas/Backups");
    }
}
