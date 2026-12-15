// "They are new every morning: great is thy faithfulness." Lamentations 3:23 (KJV)
//! Looks for a newer GBackup when the app opens. It asks GitHub for the number
//! of the latest release and nothing else: no account, no identifier and
//! nothing about this computer or its backups is sent. One switch in Settings
//! turns it off. Installing stays the person's choice.

use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/gworkshopapps/gbackup/releases/latest";
/// Where a person gets the new version.
pub const DOWNLOAD_URL: &str = "https://github.com/gworkshopapps/gbackup/releases/latest";
/// Tests and people who never want the check set this to anything.
pub const OFF_ENV: &str = "GBACKUP_NO_UPDATE_CHECK";
/// Tests point this at a local listener.
pub const URL_ENV: &str = "GBACKUP_UPDATE_URL";

/// "0.7.1" or "v0.7.1" as numbers; `None` for anything else.
fn parts(version: &str) -> Option<Vec<u64>> {
    let v = version.trim().trim_start_matches('v');
    let nums: Option<Vec<u64>> = v.split('.').map(|p| p.parse().ok()).collect();
    nums.filter(|n| !n.is_empty() && n.len() <= 4)
}

/// Whether `latest` is a later version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parts(latest), parts(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// The version of the newest release, when it is later than this program.
/// `None` when this one is current, the check is off, or the network is not there.
pub fn newer_version() -> Option<String> {
    if std::env::var_os(OFF_ENV).is_some() {
        return None;
    }
    let url = std::env::var(URL_ENV).unwrap_or_else(|_| LATEST.to_string());
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(8)).user_agent("GBackup").build().ok()?;
    let body: serde_json::Value = client.get(url).header("Accept", "application/vnd.github+json").send().ok()?.error_for_status().ok()?.json().ok()?;
    let tag = body.get("tag_name")?.as_str()?.trim_start_matches('v').to_string();
    is_newer(&tag, env!("CARGO_PKG_VERSION")).then_some(tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0.0", "0.7.0"));
        assert!(is_newer("0.7.1", "0.7.0"));
        assert!(!is_newer("0.7.0", "0.7.0"));
        assert!(!is_newer("0.6.9", "0.7.0"));
        assert!(!is_newer("nightly", "0.7.0"));
        assert!(!is_newer("", "0.7.0"));
    }
}
