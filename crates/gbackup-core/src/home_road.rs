//! The home road: a share that is connected over a VPN, reached for the
//! length of one run by its address on the home network instead.
//!
//! The person's own connection is never touched. GBackup makes a second one in
//! a private folder, hidden from Finder, and takes it away when the run ends.
//! While the share is connected, macOS uses that same sign-in for the home
//! address too, so nothing has to be saved first; nothing is ever asked on screen. Whenever anything is not as it should be, the run simply
//! uses the connection that is already there.

use std::path::{Path, PathBuf};

/// How the private folders are named, so no backup ever takes one in.
pub const NAME: &str = "gbackup-home-road-";

/// The private connection. Dropping it disconnects.
pub struct HomeRoad {
    mount_point: PathBuf,
    /// The backup's folder, as seen through this connection.
    pub folder: PathBuf,
}

impl Drop for HomeRoad {
    fn drop(&mut self) {
        disconnect(&self.mount_point);
    }
}

fn disconnect(mount_point: &Path) {
    let umount = |force: bool| std::process::Command::new("umount").args(force.then_some("-f")).arg(mount_point).output().is_ok_and(|o| o.status.success());
    if !umount(false) {
        umount(true);
    }
    // Only ever an empty folder: were it still connected, this does nothing.
    let _ = std::fs::remove_dir(mount_point);
}

/// What a try of one address says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trial {
    Works,
    /// Nothing answers there from this network: normal when away from it.
    NoAnswer,
    /// Something answers, but it is not this backup's shared folder.
    AnotherPlace,
    NoSignIn,
    /// The backup itself is not connected, so there is nothing to compare with.
    NotConnected,
}

impl Trial {
    /// In plain words, for the window and the command line.
    pub fn words(self) -> &'static str {
        match self {
            Trial::Works => "Works. Nothing more to do.",
            Trial::NoAnswer => "Does not answer from here. It is used when you are on its network.",
            Trial::AnotherPlace => "Answers, but this backup is not there. Check the address.",
            Trial::NoSignIn => "Answers, but GBackup could not connect. Check the folder's name, or connect to it once in Finder and save the password.",
            Trial::NotConnected => "Connect to the backup first, then check again.",
        }
    }
}

/// Try one address of the share that holds `folder`, changing nothing.
#[cfg(target_os = "macos")]
pub fn try_address(address: &str, folder: &Path) -> Trial {
    let Some((current, mounted_at)) = crate::share::mounted_under(folder) else { return Trial::NotConnected };
    if crate::share::same(&current, address) {
        return Trial::Works;
    }
    if !crate::share::reachable(address) {
        return Trial::NoAnswer;
    }
    let (Ok(inside), Ok(known)) = (folder.strip_prefix(&mounted_at), std::fs::read(folder.join("config"))) else { return Trial::NotConnected };
    match connect(&as_same_user(address, &current), inside) {
        Ok(road) if std::fs::read(road.folder.join("config")).is_ok_and(|c| c == known) => Trial::Works,
        // ENOENT: the machine has no shared folder by that name.
        Ok(_) | Err(2) => Trial::AnotherPlace,
        Err(why) => {
            crate::logfile::write(&format!("could not connect {} (error {why})", crate::share::without_user(address)));
            Trial::NoSignIn
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn try_address(_address: &str, _folder: &Path) -> Trial {
    Trial::NotConnected
}

/// Connect by the home address, when `folder` is on a share that is connected
/// by another one. None when there is nothing to gain or it does not work.
#[cfg(target_os = "macos")]
pub fn take(addresses: &[String], folder: &Path) -> Option<HomeRoad> {
    clear_leftovers();
    let (current, mounted_at) = crate::share::mounted_under(folder)?;
    if crate::share::on_home_network(&current) {
        return None;
    }
    let inside = folder.strip_prefix(&mounted_at).ok()?.to_path_buf();
    let known = std::fs::read(folder.join("config")).ok()?;
    for address in addresses.iter().filter(|a| a.starts_with("smb://") && crate::share::on_home_network(a) && crate::share::reachable(a)) {
        let shown = crate::share::without_user(address);
        match connect(&as_same_user(address, &current), &inside) {
            // Another box may have the same address on another network: only
            // the very same backup will do.
            Ok(road) if std::fs::read(road.folder.join("config")).is_ok_and(|c| c == known) => {
                crate::logfile::write(&format!("using the home network for this run: {shown}"));
                return Some(road);
            }
            Ok(_) => crate::logfile::write(&format!("{shown} does not hold this backup. Staying with the connection that is there")),
            Err(why) => crate::logfile::write(&format!("could not connect {shown} quietly (error {why}). Staying with the connection that is there")),
        }
    }
    None
}

/// `address` with the sign-in name of the connection that is there, so what
/// is written by either road belongs to the same person.
#[cfg(any(target_os = "macos", test))]
fn as_same_user(address: &str, current: &str) -> String {
    let bare = crate::share::without_user(address);
    let user = current.split_once("://").and_then(|(_, rest)| rest.split('/').next()).and_then(|a| a.rsplit_once('@')).map(|(user, _)| user);
    match (bare.split_once("://"), user) {
        (Some((scheme, rest)), Some(user)) => format!("{scheme}://{user}@{rest}"),
        _ => address.to_string(),
    }
}

#[cfg(not(target_os = "macos"))]
pub fn take(_addresses: &[String], _folder: &Path) -> Option<HomeRoad> {
    None
}

/// Connections left by a GBackup that ended without tidying up.
#[cfg(target_os = "macos")]
fn clear_leftovers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(NAME)).and_then(|n| n.split('-').next()).and_then(|p| p.parse::<i32>().ok()) else { continue };
        // SAFETY: signal 0 sends nothing; it only asks whether the process is there.
        if pid > 0 && unsafe { libc::kill(pid, 0) } != 0 {
            disconnect(&entry.path());
        }
    }
}

#[cfg(target_os = "macos")]
fn connect(address: &str, inside: &Path) -> Result<HomeRoad, i32> {
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    let os = |e: std::io::Error| e.raw_os_error().unwrap_or(-1);
    static COUNT: AtomicU32 = AtomicU32::new(0);
    // The real path: macOS connects nothing through a link, and /var is one.
    let temp = std::env::temp_dir().canonicalize().map_err(os)?;
    let mount_point = temp.join(format!("{NAME}{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    // Not writable: should the share drop away, a write still on its way must
    // fail, not land on this computer's own disk.
    std::fs::DirBuilder::new().mode(0o500).create(&mount_point).map_err(os)?;
    let road = HomeRoad { folder: mount_point.join(inside), mount_point };
    let address = address.to_string();
    let (tell, hear) = std::sync::mpsc::channel();
    // On its own thread, so a network that never answers cannot hold the run.
    // A connection that arrives too late finds nobody listening, and is dropped.
    std::thread::spawn(move || {
        let result = match netfs::mount(&address, &road.mount_point) {
            0 => Ok(road),
            code => {
                // Tidied before the answer goes out: the program may end right after it.
                drop(road);
                Err(code)
            }
        };
        let _ = tell.send(result);
    });
    hear.recv_timeout(std::time::Duration::from_secs(30)).unwrap_or_else(|_| Err(libc::ETIMEDOUT))
}

/// Finder's own way of connecting, with every question on screen turned off.
#[cfg(target_os = "macos")]
mod netfs {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::{CFDictionaryRef, CFMutableDictionary, CFMutableDictionaryRef};
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::{CFURLCreateWithString, CFURLRef, CFURL};
    use std::path::Path;

    #[link(name = "NetFS", kind = "framework")]
    extern "C" {
        fn NetFSMountURLSync(
            url: CFURLRef,
            mount_path: CFURLRef,
            user: CFStringRef,
            password: CFStringRef,
            open_options: CFMutableDictionaryRef,
            mount_options: CFMutableDictionaryRef,
            mount_points: *mut CFDictionaryRef,
        ) -> i32;
    }

    /// Not shown in Finder (MNT_DONTBROWSE).
    const HIDDEN: i32 = 0x0010_0000;

    pub fn mount(address: &str, at: &Path) -> i32 {
        let Some(at) = CFURL::from_path(at, true) else { return libc::EINVAL };
        let text = CFString::new(address);
        // SAFETY: `text` outlives the call; the result is checked before use.
        let url = unsafe { CFURLCreateWithString(std::ptr::null(), text.as_concrete_TypeRef(), std::ptr::null()) };
        if url.is_null() {
            return libc::EINVAL;
        }
        // SAFETY: a new object we own, not null.
        let url = unsafe { CFURL::wrap_under_create_rule(url) };
        let mut open: CFMutableDictionary<CFString, CFType> = CFMutableDictionary::new();
        open.set(CFString::new("UIOption"), CFString::new("NoUI").as_CFType());
        let mut options: CFMutableDictionary<CFString, CFType> = CFMutableDictionary::new();
        options.set(CFString::new("MountAtMountDir"), CFBoolean::true_value().as_CFType());
        // A machine that goes away gives an error, not an endless wait.
        options.set(CFString::new("SoftMount"), CFBoolean::true_value().as_CFType());
        options.set(CFString::new("MountFlags"), CFNumber::from(HIDDEN).as_CFType());
        // SAFETY: all objects live until the call returns; user, password and
        // the list of mount points may be null.
        unsafe {
            NetFSMountURLSync(
                url.as_concrete_TypeRef(),
                at.as_concrete_TypeRef(),
                std::ptr::null(),
                std::ptr::null(),
                open.as_concrete_TypeRef(),
                options.as_concrete_TypeRef(),
                std::ptr::null_mut(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::as_same_user;

    #[test]
    fn signs_in_as_the_same_person() {
        assert_eq!(as_same_user("smb://192.168.0.2/Backups", "smb://greg@100.79.0.1/Backups"), "smb://greg@192.168.0.2/Backups");
        assert_eq!(as_same_user("smb://other@192.168.0.2/Backups", "smb://greg@100.79.0.1/Backups"), "smb://greg@192.168.0.2/Backups");
        assert_eq!(as_same_user("smb://192.168.0.2/Backups", "smb://100.79.0.1/Backups"), "smb://192.168.0.2/Backups");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_failed_connection_leaves_no_folder() {
        assert!(super::connect("smb://nobody@127.0.0.1:1/none", std::path::Path::new("x")).is_err());
        let mine = format!("{}{}-", super::NAME, std::process::id());
        let left = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&mine));
        assert!(!left);
    }
}
