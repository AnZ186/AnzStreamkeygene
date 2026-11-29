//! PEP 440 comparison, matching `packaging.version.parse`.
//!
//! `Updater.py` does `version.parse(latest) > version.parse(__version__)` and
//! lets `InvalidVersion` escape into a bare `except`. This module reproduces
//! both the ordering and the "invalid means not newer" outcome.

use std::str::FromStr;

use pep440_rs::Version;

/// `tag_name.lstrip('v')` from `Updater.py`.
///
/// Note: `str.lstrip("v")` removes *every* leading `v`, not one.
pub fn strip_v(tag: &str) -> &str {
    tag.trim_start_matches('v')
}

/// `packaging.version.parse`, including its tolerance for surrounding space.
pub fn parse(raw: &str) -> Option<Version> {
    Version::from_str(raw.trim()).ok()
}

/// `version.parse(latest) > version.parse(current)`, `false` if either is invalid.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse(latest), parse(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_every_leading_v() {
        assert_eq!(strip_v("v2.0.9"), "2.0.9");
        assert_eq!(strip_v("vv2.0.9"), "2.0.9");
        assert_eq!(strip_v("V2.0.9"), "V2.0.9");
        assert_eq!(strip_v("2.0.9"), "2.0.9");
    }

    #[test]
    fn orders_pep440_versions() {
        assert!(is_newer("2.0.10", "2.0.9"));
        assert!(is_newer("2.0.0", "2.0.0rc1"));
        assert!(is_newer("2.0.0.post1", "2.0.0"));
        assert!(!is_newer("2.0.0.dev1", "2.0.0"));
        assert!(!is_newer("2.0.9", "2.0.9"));
    }

    #[test]
    fn invalid_versions_are_never_newer() {
        assert!(!is_newer("not-a-version", "2.0.9"));
        assert!(!is_newer("2.1.0", "not-a-version"));
        assert!(!is_newer("", "2.0.9"));
    }
}
