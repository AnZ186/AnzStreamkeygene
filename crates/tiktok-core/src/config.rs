//! `config.json` read/write with Python `json.dump` byte semantics.

use std::io;
use std::path::{Path, PathBuf};

use crate::pyjson::{self, PyValue};

/// Relative path used by the Python application (working directory).
pub const CONFIG_FILE: &str = "config.json";

/// The five persisted fields, in `dict` insertion order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub title: String,
    pub game: String,
    pub mature: bool,
    pub token: String,
    pub suppress_donation_reminder: bool,
}

impl Config {
    /// Default path: `config.json` in the current working directory.
    pub fn path() -> PathBuf {
        PathBuf::from(CONFIG_FILE)
    }

    /// `load_config()`: any failure yields defaults, never an error.
    pub fn load(path: impl AsRef<Path>) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Some(text) = decode_locale(&bytes) else {
            return Self::default();
        };
        Self::from_json_text(&text)
    }

    /// Parse the already-decoded document.
    pub fn from_json_text(text: &str) -> Self {
        let Ok(value) = pyjson::parse(text) else {
            return Self::default();
        };
        let string_of = |key: &str| -> String {
            value
                .get(key)
                .and_then(PyValue::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Self {
            title: string_of("title"),
            game: string_of("game"),
            // `data.get("audience_type", "0") == "1"`: string comparison only.
            mature: value.get("audience_type").and_then(PyValue::as_str) == Some("1"),
            token: string_of("token"),
            suppress_donation_reminder: value
                .get("suppress_donation_reminder")
                .map(PyValue::truthy)
                .unwrap_or(false),
        }
    }

    /// Exact bytes produced by `json.dump(data, file)` with default arguments.
    pub fn to_json_string(&self) -> String {
        let mut out = String::from("{\"title\": \"");
        pyjson::escape_json_string(&self.title, &mut out);
        out.push_str("\", \"game\": \"");
        pyjson::escape_json_string(&self.game, &mut out);
        out.push_str("\", \"audience_type\": \"");
        out.push_str(if self.mature { "1" } else { "0" });
        out.push_str("\", \"token\": \"");
        pyjson::escape_json_string(&self.token, &mut out);
        out.push_str("\", \"suppress_donation_reminder\": ");
        out.push_str(if self.suppress_donation_reminder {
            "true"
        } else {
            "false"
        });
        out.push('}');
        out
    }

    /// `save_config()`: write the JSON document, no trailing newline.
    pub fn save(&self, path: impl AsRef<Path>) -> io::Result<()> {
        std::fs::write(path, self.to_json_string().as_bytes())
    }
}

/// `open("config.json", "r")` uses the platform locale encoding.
#[cfg(windows)]
fn decode_locale(bytes: &[u8]) -> Option<String> {
    // `open()` does not strip a UTF-8 BOM; `decode` would, so use the variant
    // that decodes every byte (a BOM then makes `json.load` fail, as in Python).
    let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
    Some(decoded.into_owned())
}

/// On Unix the locale is overwhelmingly UTF-8; a decode failure is caught by
/// the bare `except` in `load_config`, i.e. defaults.
#[cfg(not(windows))]
fn decode_locale(bytes: &[u8]) -> Option<String> {
    String::from_utf8(bytes.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_exact_python_bytes() {
        let config = Config {
            title: "Hello".to_string(),
            game: "Just Chatting".to_string(),
            mature: true,
            token: "abc123".to_string(),
            suppress_donation_reminder: false,
        };
        assert_eq!(
            config.to_json_string(),
            r#"{"title": "Hello", "game": "Just Chatting", "audience_type": "1", "token": "abc123", "suppress_donation_reminder": false}"#
        );
    }

    #[test]
    fn escapes_non_ascii_like_python() {
        let config = Config {
            title: "café 😀".to_string(),
            ..Config::default()
        };
        assert_eq!(
            config.to_json_string(),
            r#"{"title": "caf\u00e9 \ud83d\ude00", "game": "", "audience_type": "0", "token": "", "suppress_donation_reminder": false}"#
        );
    }

    #[test]
    fn loads_missing_keys_as_defaults() {
        let config = Config::from_json_text("{}");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn audience_type_must_be_a_string() {
        assert!(!Config::from_json_text(r#"{"audience_type": 1}"#).mature);
        assert!(Config::from_json_text(r#"{"audience_type": "1"}"#).mature);
    }

    #[test]
    fn invalid_json_falls_back_to_defaults() {
        assert_eq!(Config::from_json_text("not json"), Config::default());
        assert_eq!(Config::from_json_text(""), Config::default());
    }

    #[test]
    fn suppress_uses_python_truthiness() {
        assert!(
            Config::from_json_text(r#"{"suppress_donation_reminder": 1}"#)
                .suppress_donation_reminder
        );
        assert!(
            !Config::from_json_text(r#"{"suppress_donation_reminder": 0}"#)
                .suppress_donation_reminder
        );
        assert!(
            Config::from_json_text(r#"{"suppress_donation_reminder": "no"}"#)
                .suppress_donation_reminder
        );
    }
}
