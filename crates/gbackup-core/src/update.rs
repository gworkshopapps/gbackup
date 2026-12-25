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

/// One file of a release.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
}

/// A release that is later than this program, with the files it offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub assets: Vec<Asset>,
    /// This program is older than the version the release calls urgent.
    pub urgent: bool,
}

/// The line `<!-- urgent-since: 0.7.13 -->` in a release's text: whoever has an
/// older version should not wait. No such line, or an unreadable one: not urgent.
fn urgent_since(text: &str) -> Option<&str> {
    text.split_once("<!-- urgent-since:")?.1.split_once("-->").map(|(version, _)| version.trim())
}

/// What GitHub says about a release, as far as it is needed here.
fn read_release(body: &serde_json::Value) -> Option<Release> {
    let version = body.get("tag_name")?.as_str()?.trim_start_matches('v').to_string();
    let assets = body
        .get("assets")
        .and_then(|a| a.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset { name: a.get("name")?.as_str()?.to_string(), url: a.get("browser_download_url")?.as_str()?.to_string(), size: a.get("size").and_then(|s| s.as_u64()) })
                })
                .collect()
        })
        .unwrap_or_default();
    let urgent = body.get("body").and_then(|b| b.as_str()).and_then(urgent_since).is_some_and(|since| is_newer(since, env!("CARGO_PKG_VERSION")));
    Some(Release { version, assets, urgent })
}

/// The newest release, when it is later than this program.
/// `None` when this one is current, the check is off, or the network is not there.
pub fn newer_release() -> Option<Release> {
    look().ok().flatten()
}

/// `newer_release`, for whoever must tell "this is the newest" from "could not look".
pub fn look() -> Result<Option<Release>, String> {
    if std::env::var_os(OFF_ENV).is_some() {
        return Ok(None);
    }
    let url = std::env::var(URL_ENV).unwrap_or_else(|_| LATEST.to_string());
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(8)).user_agent("GBackup").build().map_err(|e| e.to_string())?;
    let answer = client.get(url).header("Accept", "application/vnd.github+json").send().and_then(|r| r.error_for_status()).and_then(|r| r.json::<serde_json::Value>());
    let release = read_release(&answer.map_err(|e| e.to_string())?).ok_or("the answer was not a release")?;
    Ok(Some(release).filter(|r| is_newer(&r.version, env!("CARGO_PKG_VERSION"))))
}

/// The version of the newest release, when it is later than this program.
pub fn newer_version() -> Option<String> {
    newer_release().map(|r| r.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_release_and_its_files() {
        let body = serde_json::json!({"tag_name": "v1.2.3", "assets": [{"name": "a.dmg", "browser_download_url": "https://example.com/a.dmg", "size": 5}, {"name": "broken"}]});
        let release = read_release(&body).unwrap();
        assert_eq!(release.version, "1.2.3");
        assert_eq!(release.assets, vec![Asset { name: "a.dmg".into(), url: "https://example.com/a.dmg".into(), size: Some(5) }]);
        assert!(read_release(&serde_json::json!({"name": "no tag"})).is_none());
    }

    #[test]
    fn only_an_older_version_is_told_to_hurry() {
        let urgent = |text: &str| read_release(&serde_json::json!({"tag_name": "v9.9.9", "body": text})).unwrap().urgent;
        assert!(urgent("Notes\n\n<!-- urgent-since: 9.0.0 -->"));
        assert!(!urgent(concat!("<!-- urgent-since: ", env!("CARGO_PKG_VERSION"), " -->")));
        assert!(!urgent("<!-- urgent-since: 0.0.1 -->"));
        assert!(!urgent("Notes only"));
        assert!(!urgent("<!-- urgent-since: soon -->"));
        assert!(!urgent("<!-- urgent-since: 9.0.0"));
    }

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
