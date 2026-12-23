//! Network shares: working out which share a folder lives on, and
//! reconnecting it when it has dropped (a laptop waking up, or coming home).
//!
//! Only the address is kept. The sign-in for the share stays where the
//! operating system put it when the user first connected.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Every network share connected right now, as (address, where it is mounted).
fn mounts() -> Vec<(String, String)> {
    #[cfg(target_os = "macos")]
    {
        let Ok(out) = std::process::Command::new("mount").output() else { return Vec::new() };
        let text = String::from_utf8_lossy(&out.stdout);
        // Lines look like: //user@host/Share on /Volumes/Share (smbfs, nodev, ...)
        let mut found = Vec::new();
        for line in text.lines() {
            let Some((source, rest)) = line.split_once(" on ") else { continue };
            let Some((mount_point, kind)) = rest.rsplit_once(" (") else { continue };
            // GBackup's own short-lived connections are not the person's.
            if mount_point.contains(crate::home_road::NAME) {
                continue;
            }
            let address = if kind.starts_with("smbfs") {
                format!("smb:{source}")
            } else if kind.starts_with("afpfs") {
                format!("afp:{source}")
            } else if kind.starts_with("nfs") {
                // nfs sources are host:/export
                format!("nfs://{}", source.replacen(":/", "/", 1))
            } else {
                continue;
            };
            found.push((address, mount_point.to_string()));
        }
        found
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

fn holds(mount_point: &str, path: &Path) -> bool {
    let path = path.to_string_lossy();
    path == mount_point || path.starts_with(&format!("{mount_point}/"))
}

/// The network share a folder lives on, as (address, where it is mounted).
pub fn mounted_under(path: &Path) -> Option<(String, String)> {
    mounts().into_iter().filter(|(_, m)| holds(m, path)).max_by_key(|(_, m)| m.len())
}

/// The share address (`smb://user@host/Share`) for a folder on a mounted
/// network share, or None for local disks.
pub fn address_for(path: &Path) -> Option<String> {
    mounted_under(path).map(|(address, _)| address)
}

/// True when the text is a share address GBackup can reconnect:
/// `smb://host/Share`, also afp and nfs.
pub fn valid(address: &str) -> bool {
    host_and_port(address).is_some_and(|(host, _)| !host.is_empty())
        && address.split_once("://").is_some_and(|(_, rest)| rest.split('/').nth(1).is_some_and(|share| !share.is_empty()))
        && !address.chars().any(|c| c.is_control())
}

/// Two addresses for the same place, whatever the user name or letter case.
pub fn same(a: &str, b: &str) -> bool {
    without_user(a).trim_end_matches('/').eq_ignore_ascii_case(without_user(b).trim_end_matches('/'))
}

/// True for an address on the local network (192.168.x.x, 10.x.x.x,
/// 172.16-31.x.x, a `.local` name): the fast road, tried before a VPN's.
pub fn on_home_network(address: &str) -> bool {
    let Some((host, _)) = host_and_port(address) else { return false };
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_private(),
        Err(_) => host.to_ascii_lowercase().ends_with(".local") || !host.contains('.'),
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

/// True only when the machine has really gone: it is asked three times over
/// some ten seconds, and one answer is enough to say it is still there. A
/// busy storage box or a weak wireless signal can miss a single knock.
fn gone(address: &str) -> bool {
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        if reachable(address) {
            return false;
        }
    }
    true
}

/// True when the connected share itself still answers: a look at its top
/// folder, given twenty seconds. A share whose machine has gone hangs here;
/// one that is only busy answers in the end. This is the word that counts,
/// because the operating system may keep a program from knocking on the
/// local network at all, and the knock then says "gone" for a healthy box.
fn alive(mount_point: &str) -> bool {
    let (tell, hear) = std::sync::mpsc::channel();
    let place = std::path::PathBuf::from(mount_point);
    std::thread::spawn(move || {
        let _ = tell.send(std::fs::read_dir(&place).is_ok());
    });
    hear.recv_timeout(Duration::from_secs(20)).unwrap_or(false)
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
/// A share may be known by several addresses (at home, over a VPN):
/// each one that answers is tried in turn until `connected` says the
/// destination is there. `folder` is the destination.
///
/// A share that is still connected is never touched, however slowly it
/// answers: something may be writing to it. Only a connection whose machine
/// has really gone (the laptop left that network) is cleared away, so the
/// new one lands in the same place.
pub fn reconnect_any(addresses: &[String], folder: Option<&Path>, connected: &dyn Fn() -> bool) -> bool {
    {
        let Ok(mut last) = LAST_TRY.lock() else { return false };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(120)) {
            return false;
        }
        *last = Some(Instant::now());
    }
    if let Some((old, mount_point)) = folder.and_then(mounted_under) {
        if !gone(&old) || alive(&mount_point) {
            // Connected, only slow. Leave it be.
            return false;
        }
        if !addresses.iter().any(|a| reachable(a)) {
            return false;
        }
        crate::logfile::write(&format!("clearing the dead connection to {}", without_user(&old)));
        let _ = std::process::Command::new("umount").args(["-f", &mount_point]).output();
    }
    let answering: Vec<&String> = addresses.iter().filter(|a| reachable(a)).collect();
    if answering.is_empty() {
        crate::logfile::write("the share is not connected, and none of its addresses answers");
    }
    let mut tried = false;
    for address in answering {
        let before = mounts();
        crate::logfile::write(&format!("reconnecting the share {}", without_user(address)));
        tried |= mount(address);
        if connected() {
            break;
        }
        // A connection that landed somewhere other than the destination's
        // place is of no use: take it away again (gently; never by force).
        for (source, mount_point) in mounts() {
            let new = !before.iter().any(|(_, m)| m == &mount_point);
            if new && same(&source, address) && !folder.is_some_and(|f| holds(&mount_point, f)) {
                let _ = std::process::Command::new("umount").arg(&mount_point).output();
            }
        }
    }
    tried
}

fn mount(address: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        // Finder's own mount, which uses the sign-in saved in the keychain.
        // The address is passed as an argument, never spliced into the script.
        let script = "on run argv\ntry\nwith timeout of 25 seconds\nmount volume (item 1 of argv)\nend timeout\nend try\nend run";
        let Ok(mut child) = std::process::Command::new("osascript").args(["-e", script, address]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() else { return false };
        // A question from macOS (a sign-in, "connect to this server?") holds
        // it beyond its own timeout, so it is given forty seconds and no more.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(40) {
            if !matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = child.kill();
        let _ = child.wait();
        crate::logfile::write(&format!("connecting {} took too long (macOS may be asking a question on screen)", without_user(address)));
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = address;
        false
    }
}

/// The address without the user name, for the log.
pub(crate) fn without_user(address: &str) -> String {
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
    fn knows_addresses() {
        assert!(valid("smb://greg@192.168.0.2/Backups"));
        assert!(valid("smb://nas.local/Backups/sub"));
        assert!(!valid("smb://192.168.0.2"));
        assert!(!valid("smb://192.168.0.2/"));
        assert!(!valid("http://host/Share"));
        assert!(!valid("/Volumes/Backups"));
        assert!(same("smb://greg@NAS/Backups", "smb://nas/backups/"));
        assert!(!same("smb://192.168.0.2/Backups", "smb://100.79.0.1/Backups"));
        assert!(on_home_network("smb://192.168.0.2/Backups"));
        assert!(on_home_network("smb://u@10.0.0.9/Share"));
        assert!(on_home_network("smb://nas.local/Share"));
        assert!(on_home_network("smb://nas/Share"));
        assert!(!on_home_network("smb://100.79.0.1/Backups"));
        assert!(!on_home_network("smb://nas.example.com/Backups"));
    }

    #[test]
    fn knows_what_a_mount_point_holds() {
        assert!(holds("/Volumes/Backups", Path::new("/Volumes/Backups")));
        assert!(holds("/Volumes/Backups", Path::new("/Volumes/Backups/Mac/repo")));
        assert!(!holds("/Volumes/Backups", Path::new("/Volumes/Backups-1/Mac/repo")));
        assert!(!holds("/Volumes/Backups-1", Path::new("/Volumes/Backups/Mac")));
    }

    #[test]
    fn log_form_drops_the_user() {
        assert_eq!(without_user("smb://greg@nas/Backups"), "smb://nas/Backups");
        assert_eq!(without_user("smb://nas/Backups"), "smb://nas/Backups");
    }
}
