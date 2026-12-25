// "Be renewed in the spirit of your mind" Ephesians 4:23 (KJV)
//! Puts a newer GBackup in the place of this one.
//!
//! The download comes from the project's own release page, is checked
//! against the release's list of checksums, and on macOS must also be signed
//! by the same developer as the copy that is running. Only then is anything
//! replaced, and the old copy comes back if the new one cannot be put in.
//! The method is the one the other GWorkshop apps update themselves with.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::update::Release;

/// The file of a release that is the right one for this computer.
pub fn asset_name(version: &str) -> Option<String> {
    let arch = std::env::consts::ARCH;
    match (std::env::consts::OS, arch) {
        ("macos", "aarch64") => Some(format!("GBackup-{version}-macOS.dmg")),
        ("windows", "x86_64") => Some(format!("GBackup-{version}-Windows-x64.zip")),
        ("linux", "x86_64" | "aarch64") => Some(format!("GBackup-{version}-Linux-{arch}.tar.gz")),
        _ => None,
    }
}

/// The program this one would replace: itself, unless a test aims elsewhere.
pub fn target() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("GBACKUP_UPDATE_TARGET") {
        return Some(PathBuf::from(path));
    }
    std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).map(crate::autostart::plain)
}

/// The .app a program sits inside, on macOS.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app") && p.join("Contents").is_dir()).map(Path::to_path_buf)
}

/// What gets replaced: the whole app on macOS, the folder's programs elsewhere.
fn install_place(exe: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        bundle_of(exe)
    } else {
        exe.parent().map(Path::to_path_buf)
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".gbackup-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Whether this copy can be replaced from inside the program. A copy put in
/// place by the system's package manager (a .deb) or sitting somewhere this
/// person may not write is left to that tool, and the download page is shown.
pub fn can_install(exe: &Path) -> bool {
    let Some(place) = install_place(exe) else { return false };
    let folder = if cfg!(target_os = "macos") { place.parent().map(Path::to_path_buf) } else { Some(place.clone()) };
    let managed = cfg!(target_os = "linux") && (place.starts_with("/usr") || place.starts_with("/opt") || place.starts_with("/bin"));
    !managed && folder.is_some_and(|f| writable(&f))
}

fn command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        // No console window flashing up behind the app.
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(60 * 60)).user_agent("GBackup").build().map_err(|e| e.to_string())
}

/// The checksum a release lists for one of its files.
fn listed_sum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let (sum, file) = (parts.next()?, parts.next()?);
        (file.trim_start_matches('*') == name && sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit())).then(|| sum.to_lowercase())
    })
}

/// Whose signature a release's list of checksums must carry: either of these.
/// The other halves are not on GitHub, so whoever gets in there still cannot
/// make an update that GBackup installs. The second is a spare, kept offline
/// for the day the first is lost: without it nobody could update any more.
const UPDATE_KEYS: [[u8; 32]; 2] = [
    [0x64, 0x86, 0x42, 0x34, 0x59, 0x71, 0x69, 0x97, 0x6f, 0x62, 0x03, 0x92, 0xda, 0x47, 0x7b, 0xe1, 0x54, 0x94, 0xad, 0xa4, 0x6a, 0xb4, 0x80, 0x38, 0x9f, 0x8d, 0x74, 0x21, 0x08, 0x37, 0x5e, 0x35],
    [0x98, 0xb6, 0x67, 0x59, 0x08, 0xdb, 0x57, 0xc7, 0x1a, 0x77, 0xb3, 0x5d, 0x7d, 0xd6, 0x27, 0x65, 0xae, 0xd7, 0x5b, 0xfe, 0x03, 0x61, 0xc3, 0xab, 0xc4, 0xb2, 0x85, 0x0b, 0x05, 0x11, 0x95, 0xdc],
];

fn signed(list: &[u8], signature: &[u8]) -> bool {
    UPDATE_KEYS.iter().any(|key| ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key).verify(list, signature).is_ok())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1_048_576.0)
}

/// Download to `to`, saying how far along it is, and give back its checksum.
fn fetch(url: &str, to: &Path, size: Option<u64>, say: &dyn Fn(String)) -> Result<String, String> {
    let mut response = client()?.get(url).send().and_then(|r| r.error_for_status()).map_err(|e| format!("the download did not start: {e}"))?;
    let total = size.or(response.content_length());
    let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let (mut got, mut said) = (0u64, std::time::Instant::now());
    loop {
        let n = response.read(&mut buffer).map_err(|e| format!("the download broke off: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        hasher.update(&buffer[..n]);
        got += n as u64;
        if said.elapsed() > Duration::from_millis(300) {
            said = std::time::Instant::now();
            say(match total {
                Some(t) => format!("Downloading {} of {}", megabytes(got), megabytes(t)),
                None => format!("Downloading {}", megabytes(got)),
            });
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// A download that fails is tried again by itself: a slow moment at the server
/// should not cost the person a second press.
fn fetch_patiently(url: &str, to: &Path, size: Option<u64>, say: &dyn Fn(String)) -> Result<String, String> {
    let mut tries = 1;
    loop {
        match fetch(url, to, size, say) {
            Err(why) if tries < 3 => {
                log::warn!("update download, try {tries}: {why}");
                say("Trying the download again".into());
                std::thread::sleep(Duration::from_secs(if cfg!(test) { 0 } else { 5 * tries }));
                tries += 1;
            }
            done => return done,
        }
    }
}

/// The developer team an app is signed by (None: unsigned, or signed without a certificate).
fn signing_team(app: &Path) -> Option<String> {
    let out = command("codesign").arg("-dv").arg(app).output().ok()?;
    team_in(&String::from_utf8_lossy(&out.stderr))
}

fn team_in(codesign_words: &str) -> Option<String> {
    let team = codesign_words.lines().find_map(|l| l.strip_prefix("TeamIdentifier="))?.trim();
    (!team.is_empty() && team != "not set").then(|| team.to_string())
}

/// What codesign must find: a certificate Apple gave to `team`. The team name
/// written in an app proves nothing by itself; anyone can write one there.
fn signed_by(team: &str) -> String {
    format!("-R=anchor apple generic and certificate leaf[subject.OU] = \"{team}\"")
}

/// macOS: the download must be signed, unbroken, and from the same developer
/// team as the app it replaces, or it is not installed. An app with no team
/// (built on this Mac without a certificate) has nothing to compare.
fn same_signer(running: &Path, new_app: &Path) -> Result<(), String> {
    let Some(ours) = signing_team(running) else { return Ok(()) };
    let checked = command("codesign").args(["--verify", "--deep", "--strict"]).arg(signed_by(&ours)).arg(new_app).output().map_err(|e| format!("codesign: {e}"))?;
    if checked.status.success() {
        Ok(())
    } else {
        Err("the download is not signed by GBackup's developer, so it was not installed".into())
    }
}

/// Put `new_app` at `dest`. The whole new app is copied beside the old one
/// first, so what a power cut or a full disk can interrupt is two renames, not
/// a copy: the app in place is always a whole one. The old one comes back if
/// the last step fails.
fn replace_app(dest: &Path, new_app: &Path) -> Result<(), String> {
    let (old, fresh) = (dest.with_extension("old.app"), dest.with_extension("new.app"));
    let _ = std::fs::remove_dir_all(&fresh);
    let copied = command("ditto").arg(new_app).arg(&fresh).output().map_err(|e| e.to_string())?;
    if !copied.status.success() {
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(format!("the new version could not be put in place: {}", String::from_utf8_lossy(&copied.stderr).trim()));
    }
    let _ = command("xattr").args(["-dr", "com.apple.quarantine"]).arg(&fresh).output();
    swap_in(dest, &fresh, &old, |p| std::fs::remove_dir_all(p))
}

/// Put the file `new` at `dest`, in the same way. A program that is running
/// cannot be written over but can be renamed, so the one there steps aside to
/// "<name>.old" (the next update clears it).
fn replace_file(dest: &Path, new: &Path) -> Result<(), String> {
    let beside = |end: &str| {
        let mut name = dest.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let (old, fresh) = (beside(".old"), beside(".new"));
    if let Err(e) = std::fs::copy(new, &fresh) {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("the new version could not be put in place: {e}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o755));
    }
    swap_in(dest, &fresh, &old, |p| std::fs::remove_file(p))
}

/// `fresh`, whole and beside `dest`, takes its place; what was there steps aside to `old`.
fn swap_in(dest: &Path, fresh: &Path, old: &Path, remove: impl Fn(&Path) -> std::io::Result<()>) -> Result<(), String> {
    let _ = remove(old);
    let had = dest.exists();
    let moved = if had { std::fs::rename(dest, old) } else { Ok(()) };
    if let Err(e) = moved.and_then(|()| std::fs::rename(fresh, dest)) {
        if had && !dest.exists() {
            let _ = std::fs::rename(old, dest);
        }
        let _ = remove(fresh);
        return Err(format!("could not replace {}: {e}", dest.display()));
    }
    // Gone at once where the system allows it; otherwise at the next update.
    let _ = remove(old);
    Ok(())
}

/// The first file called `name` under `dir`.
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

fn install_mac(dmg: &Path, work: &Path, exe: &Path) -> Result<PathBuf, String> {
    let running = bundle_of(exe).ok_or("this copy of GBackup is not an app that can be replaced")?;
    let mount = work.join("image");
    std::fs::create_dir_all(&mount).map_err(|e| e.to_string())?;
    let attached = command("hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(dmg).output().map_err(|e| format!("hdiutil: {e}"))?;
    if !attached.status.success() {
        return Err(format!("the download could not be opened: {}", String::from_utf8_lossy(&attached.stderr).trim()));
    }
    let result = (|| {
        let new_app = mount.join("GBackup.app");
        if !new_app.join("Contents/MacOS/GBackup").exists() {
            return Err("the download has no GBackup in it".to_string());
        }
        same_signer(&running, &new_app)?;
        replace_app(&running, &new_app)
    })();
    let _ = command("hdiutil").args(["detach", "-quiet"]).arg(&mount).output();
    result.map(|()| running)
}

fn install_folder(archive: &Path, work: &Path, exe: &Path, version: &str) -> Result<PathBuf, String> {
    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    // Windows' own tar reads zips; the Linux package is a .tar.gz.
    let flag = if cfg!(windows) { "-xf" } else { "-xzf" };
    let out = command("tar").arg(flag).arg(archive).arg("-C").arg(&unpacked).output().map_err(|e| format!("unpack: {e}"))?;
    if !out.status.success() {
        return Err(format!("the download could not be unpacked: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let folder = exe.parent().ok_or("no folder to install into")?;
    let (app, cli) = if cfg!(windows) { ("GBackup-App.exe", "gbackup.exe") } else { ("gbackup-app", "gbackup") };
    let new_app = find_file(&unpacked, app).ok_or("the download has no GBackup in it")?;
    // The app goes where the running one is, whatever it was renamed to.
    let app_dest = if exe.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(cli)) { folder.join(app) } else { exe.to_path_buf() };
    replace_file(&app_dest, &new_app)?;
    if let Some(new_cli) = find_file(&unpacked, cli) {
        // The command line beside it, when this copy has one there.
        if folder.join(cli).exists() {
            replace_file(&folder.join(cli), &new_cli)?;
        }
    }
    // Put there by the Windows installer: Windows lists the version it wrote.
    if cfg!(windows) && folder.join("uninstall.exe").exists() {
        let _ = command("reg").args(["add", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\GBackup", "/v", "DisplayVersion", "/d", version, "/f"]).output();
    }
    Ok(app_dest)
}

/// Download `release`, check it, and put it in the place of the program at
/// `exe`. Gives back what to open to run the new version.
pub fn install(release: &Release, exe: &Path, say: &dyn Fn(String)) -> Result<PathBuf, String> {
    if !can_install(exe) {
        return Err("this copy of GBackup is looked after by the system's installer. Get the new version from the download page".into());
    }
    let name = asset_name(&release.version).ok_or("there is no download for this kind of computer")?;
    let asset = release.assets.iter().find(|a| a.name == name).ok_or_else(|| format!("the release has no {name}"))?;
    let sums = release.assets.iter().find(|a| a.name == "SHA256SUMS.txt").ok_or("the release has no list of checksums, so it was not installed")?;
    let signature = release.assets.iter().find(|a| a.name == "SHA256SUMS.txt.sig").ok_or("the release is not signed, so it was not installed")?;

    let work = std::env::temp_dir().join(format!("gbackup-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    // Made here and now, or not at all: a folder somebody else put there first
    // (the temporary folder is everyone's on Linux) could be changed under us.
    std::fs::create_dir(&work).map_err(|e| e.to_string())?;
    let result = (|| {
        say("Checking the download".into());
        let listed = client()?.get(&sums.url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| format!("the list of checksums could not be read: {e}"))?;
        let mark = client()?.get(&signature.url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| format!("the release's signature could not be read: {e}"))?;
        if !signed(&listed, &mark) {
            return Err("the release is not signed by GBackup's developer, so it was not installed".to_string());
        }
        let listed = String::from_utf8_lossy(&listed);
        let expected = listed_sum(&listed, &name).ok_or_else(|| format!("the list of checksums does not name {name}, so it was not installed"))?;
        let file = work.join(&name);
        let got = fetch_patiently(&asset.url, &file, asset.size, say)?;
        if got != expected {
            return Err("the download does not match its checksum, so it was not installed".to_string());
        }
        say("Installing".into());
        if cfg!(target_os = "macos") {
            install_mac(&file, &work, exe)
        } else {
            install_folder(&file, &work, exe, &release.version)
        }
    })();
    let _ = std::fs::remove_dir_all(&work);
    match &result {
        Ok(place) => crate::logfile::write(&format!("update: version {} installed at {}", release.version, place.display())),
        Err(e) => crate::logfile::write(&format!("update: version {} not installed: {e}", release.version)),
    }
    result
}

/// Start the newly installed program a moment from now, so this one can close first.
pub fn relaunch(place: &Path) {
    #[cfg(windows)]
    let path = place.display();
    #[cfg(windows)]
    {
        // ping is cmd's portable "wait a moment". Handed over raw: Rust would
        // put a \ before each quote, which cmd does not take away again.
        use std::os::windows::process::CommandExt;
        let _ = command("cmd").raw_arg(format!("/S /C \"ping -n 3 127.0.0.1 >nul & start \"\" \"{path}\"\"")).spawn();
    }
    #[cfg(not(windows))]
    {
        // Once this one has closed: opening it earlier only brings the old one to
        // the front. After 30 seconds, opened all the same. The path goes in as
        // an argument, never into the command's words.
        let open = if cfg!(target_os = "macos") { "open \"$0\"" } else { "exec \"$0\" >/dev/null 2>&1" };
        let wait = format!("i=0; while kill -0 $1 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done; sleep 0.5; {open}");
        let _ = command("sh").args(["-c", &wait]).arg(place).arg(std::process::id().to_string()).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that hangs up in the middle of the first download.
    #[test]
    fn a_download_that_breaks_off_is_tried_again() {
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for (n, stream) in server.incoming().enumerate() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0u8; 2048]);
                let body: &[u8] = if n == 0 { b"half" } else { b"the whole file" };
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 14\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(body);
            }
        });
        let to = std::env::temp_dir().join(format!("gbackup-fetch-test-{}", std::process::id()));
        let sum = fetch_patiently(&url, &to, None, &|_| {}).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"the whole file");
        assert_eq!(sum.len(), 64);
        let _ = std::fs::remove_file(&to);
    }

    /// "Restart to update" on Windows, from a folder with spaces in its name.
    #[cfg(windows)]
    #[test]
    fn relaunch_starts_the_program() {
        let dir = std::env::temp_dir().join(format!("gbackup relaunch test {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("go.cmd"), "@echo started> \"%~dp0started.txt\"\r\n@exit\r\n").unwrap();
        relaunch(&dir.join("go.cmd"));
        let began = (0..60).any(|_| {
            std::thread::sleep(Duration::from_millis(250));
            dir.join("started.txt").exists()
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(began);
    }

    #[test]
    fn finds_a_files_checksum_in_the_list() {
        let a = "a".repeat(64);
        let sums = format!("{a}  GBackup-1.2.3-macOS.dmg\n{}  *GBackup-1.2.3-Windows-x64.zip\nshort  other\n", "B".repeat(64));
        assert_eq!(listed_sum(&sums, "GBackup-1.2.3-macOS.dmg"), Some(a));
        assert_eq!(listed_sum(&sums, "GBackup-1.2.3-Windows-x64.zip"), Some("b".repeat(64)));
        assert_eq!(listed_sum(&sums, "other"), None);
        assert_eq!(listed_sum(&sums, "missing"), None);
    }

    #[test]
    fn only_our_own_signature_counts() {
        // Made with the real key and with the spare; one letter changed, or no signature, is refused.
        for made in ["f322d45fb0d5cc3ef6ee3764434a4ff34e31b4229deb82bcaddb92c4fce01625061df7bcf9b358b56ab39e9e079c8938df1c8caec86269b10714d1b1758d8a01", "b1bcfd9c90d8326abba28c7718c246ca3871129bab89a086205e66faad2f005fd0b8c2269938783e3be7230b051ccec41d925322cb6be134d2eb7e3e15bbaf03"] {
            let sig: Vec<u8> = (0..128).step_by(2).map(|i| u8::from_str_radix(&made[i..i + 2], 16).unwrap()).collect();
            assert!(signed(b"GBackup update key check\n", &sig));
            assert!(!signed(b"GBackup update key Check\n", &sig));
        }
        assert!(!signed(b"GBackup update key check\n", b""));
    }

    #[test]
    fn reads_the_signing_team() {
        assert_eq!(team_in("Identifier=io.gworkshop.gbackup\nTeamIdentifier=ABCDE12345\n"), Some("ABCDE12345".into()));
        assert_eq!(team_in("TeamIdentifier=not set\n"), None);
        assert_eq!(team_in("Identifier=x\n"), None);
    }

    /// An app that only says it is ours, signed by nobody, is refused.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_team_name_alone_is_not_a_signature() {
        let program = std::env::temp_dir().join(format!("gbackup-sign-test-{}", std::process::id()));
        std::fs::copy("/bin/echo", &program).unwrap();
        assert!(command("codesign").args(["-f", "-s", "-", "--team-identifier", "ABCDE12345"]).arg(&program).output().unwrap().status.success());
        assert_eq!(signing_team(&program), Some("ABCDE12345".into()));
        assert!(same_signer(&program, &program).is_err());
        let _ = std::fs::remove_file(&program);
    }

    #[test]
    fn a_replaced_file_comes_back_when_the_new_one_is_missing() {
        let dir = std::env::temp_dir().join(format!("gbackup-install-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (dest, new) = (dir.join("program"), dir.join("new"));
        std::fs::write(&dest, b"old").unwrap();
        assert!(replace_file(&dest, &dir.join("not-there")).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"old");
        std::fs::write(&new, b"new").unwrap();
        replace_file(&dest, &new).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        // Nothing is left beside it, and a first install has nothing to move aside.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        replace_file(&dir.join("first"), &new).unwrap();
        assert_eq!(std::fs::read(dir.join("first")).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_the_download_for_this_computer() {
        let name = asset_name("1.2.3");
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(name.as_deref(), Some("GBackup-1.2.3-macOS.dmg"));
        }
        if cfg!(target_os = "linux") {
            assert!(name.is_some_and(|n| n.starts_with("GBackup-1.2.3-Linux-") && n.ends_with(".tar.gz")));
        }
    }
}
