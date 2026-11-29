//! `VersionChecker.check_update` — GitHub latest-release check.

use std::time::Duration;

use serde_json::Value;

use crate::version;
use crate::REPO;

/// What the update prompt needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub url: String,
    pub notes: String,
}

/// `VersionChecker.check_update()`; `None` for any failure or when up to date.
pub fn check_update(current: &str) -> Option<UpdateInfo> {
    check_update_with_base(&crate::github_api_base(), current)
}

/// Same, against an explicit API base (differential harness).
pub fn check_update_with_base(base: &str, current: &str) -> Option<UpdateInfo> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent(format!("StreamLabsTikTokStreamKeyGenerator/{current}"))
        .build()
        .ok()?;
    let url = format!(
        "{}/repos/{REPO}/releases/latest",
        base.trim_end_matches('/')
    );
    let response = client.get(url).send().ok()?;
    let text = response.text().ok()?;
    let release: Value = serde_json::from_str(&text).ok()?;

    // `release["tag_name"].lstrip("v")`
    let tag = release.get("tag_name")?.as_str()?;
    let latest = version::strip_v(tag);

    if !version::is_newer(latest, current) {
        return None;
    }

    Some(UpdateInfo {
        current: current.to_string(),
        latest: latest.to_string(),
        url: release.get("html_url")?.as_str()?.to_string(),
        notes: release
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_api_is_a_silent_none() {
        assert_eq!(check_update_with_base("http://127.0.0.1:1", "2.0.9"), None);
    }
}
