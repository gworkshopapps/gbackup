//! Repository passwords live in the operating system keychain, never in the config file.

use crate::error::{Error, Result};

// "Keep thy heart with all diligence; for out of it are the issues of life." Proverbs 4:23 (KJV)
const SERVICE: &str = "gbackup";

/// Environment override, used by scripts, CI and headless servers with no keychain.
pub const PASSWORD_ENV: &str = "GBACKUP_PASSWORD";

/// Tests keep passwords here, in memory: never in this computer's own keychain.
static IN_MEMORY: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);

#[doc(hidden)]
pub fn keep_in_memory_for_tests() {
    *IN_MEMORY.lock().unwrap() = Some(Default::default());
}

struct Entry(String);

fn entry(plan: &str) -> Result<Entry> {
    Ok(Entry(plan.to_string()))
}

impl Entry {
    fn real(&self) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, &self.0)
    }

    fn get_password(&self) -> keyring::Result<String> {
        if let Some(kept) = IN_MEMORY.lock().ok().as_deref().and_then(Option::as_ref) {
            return kept.get(&self.0).cloned().ok_or(keyring::Error::NoEntry);
        }
        self.real()?.get_password()
    }

    fn set_password(&self, password: &str) -> keyring::Result<()> {
        if let Some(kept) = IN_MEMORY.lock().ok().as_deref_mut().and_then(Option::as_mut) {
            kept.insert(self.0.clone(), password.to_string());
            return Ok(());
        }
        self.real()?.set_password(password)
    }

    fn delete_credential(&self) -> keyring::Result<()> {
        if let Some(kept) = IN_MEMORY.lock().ok().as_deref_mut().and_then(Option::as_mut) {
            return kept.remove(&self.0).map(|_| ()).ok_or(keyring::Error::NoEntry);
        }
        self.real()?.delete_credential()
    }
}

/// Set to skip the keychain entirely (tests, headless machines).
pub const NO_KEYCHAIN_ENV: &str = "GBACKUP_NO_KEYCHAIN";

fn keychain_off() -> bool {
    std::env::var(NO_KEYCHAIN_ENV).map(|v| !v.is_empty()).unwrap_or(false)
}

pub fn set_password(plan: &str, password: &str) -> Result<()> {
    if keychain_off() {
        return Err(Error::Keychain(format!("skipped because {NO_KEYCHAIN_ENV} is set")));
    }
    let entry = entry(plan)?;
    // A backup that was removed leaves its password here, and it may be the only
    // copy. A new backup of the same name must not write over it.
    if let Some(old) = entry.get_password().ok().filter(|old| old != password) {
        let kept = format!("{plan} (until {})", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
        self::entry(&kept)?.set_password(&old).map_err(|e| Error::Keychain(e.to_string()))?;
        crate::logfile::write(&format!("[{plan}] an earlier password with this name is kept in the keychain as \"{kept}\""));
    }
    entry
        .set_password(password)
        .map_err(|e| Error::Keychain(e.to_string()))
}

pub fn get_password(plan: &str) -> Result<String> {
    if let Ok(p) = std::env::var(PASSWORD_ENV) {
        if !p.is_empty() {
            return Ok(p);
        }
    }
    if keychain_off() {
        return Err(Error::NoPassword(plan.to_string()));
    }
    match entry(plan)?.get_password() {
        Ok(p) => Ok(p),
        Err(keyring::Error::NoEntry) => Err(Error::NoPassword(plan.to_string())),
        Err(e) => Err(Error::Keychain(e.to_string())),
    }
}

/// The password as the keychain holds it, ignoring the environment override.
/// This is the one to show a person who wants to write it down: the override
/// is the same for every backup and may belong to none of them.
pub fn keychain_password(plan: &str) -> Result<String> {
    if keychain_off() {
        return Err(Error::NoPassword(plan.to_string()));
    }
    match entry(plan)?.get_password() {
        Ok(p) => Ok(p),
        Err(keyring::Error::NoEntry) => Err(Error::NoPassword(plan.to_string())),
        Err(e) => Err(Error::Keychain(e.to_string())),
    }
}

pub fn delete_password(plan: &str) -> Result<()> {
    if keychain_off() {
        return Ok(());
    }
    match entry(plan)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(Error::Keychain(e.to_string())),
    }
}

/// A random, human-typable recovery password: 6 groups of 5 characters.
pub fn generate_password() -> String {
    // Unambiguous alphabet (no 0/O, 1/l/I).
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 30];
    fill_random(&mut bytes);
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect();
    chars
        .chunks(5)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

fn fill_random(buf: &mut [u8]) {
    getrandom::fill(buf).expect("operating system random source unavailable");
}
