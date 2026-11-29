//! Error type for the core.
//!
//! Python distinguishes failure classes by exception type, and the GUI prints
//! `str(e)` into a dialog. `CoreError` keeps the same *classes* and produces a
//! message shaped like the Python one wherever the shape is well defined
//! (`KeyError`/`AttributeError`). Free-form messages (JSON, network) are
//! best-effort; `docs/PARITY-CONTRACT.md` records that as an accepted
//! deviation.

use std::fmt;

/// Error raised by a core operation.
#[derive(Debug)]
pub enum CoreError {
    /// `KeyError` on a mapping field.
    Key(&'static str),
    /// `AttributeError`-shaped failure (e.g. `stream.id` before `start`).
    Attribute(String),
    /// `TypeError`/`AttributeError` on a value of the wrong shape.
    Shape(String),
    /// JSON decoding failure (`json.JSONDecodeError` / `requests.JSONDecodeError`).
    Json(serde_json::Error),
    /// Transport failure (`requests.RequestException`).
    Http(reqwest::Error),
    /// I/O failure.
    Io(std::io::Error),
    /// Free-form failure.
    Message(String),
    /// Local token scan is unsupported on this operating system.
    UnsupportedOs,
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // `str(KeyError("categories"))` is `'categories'`.
            CoreError::Key(k) => write!(f, "'{k}'"),
            // `str(AttributeError(...))` has no quotes.
            CoreError::Attribute(msg) => write!(f, "{msg}"),
            CoreError::Shape(msg) => write!(f, "{msg}"),
            CoreError::Json(e) => write!(f, "{}", python_json_message(e)),
            CoreError::Http(e) => write!(f, "{e}"),
            CoreError::Io(e) => write!(f, "{e}"),
            CoreError::Message(msg) => write!(f, "{msg}"),
            CoreError::UnsupportedOs => {
                write!(f, "Unsupported operating system for local token retrieval.")
            }
        }
    }
}

impl std::error::Error for CoreError {}

impl From<serde_json::Error> for CoreError {
    fn from(value: serde_json::Error) -> Self {
        CoreError::Json(value)
    }
}

impl From<reqwest::Error> for CoreError {
    fn from(value: reqwest::Error) -> Self {
        CoreError::Http(value)
    }
}

impl From<std::io::Error> for CoreError {
    fn from(value: std::io::Error) -> Self {
        CoreError::Io(value)
    }
}

/// Best-effort reproduction of CPython's `json.JSONDecodeError` message.
///
/// CPython reports `"<reason>: line L column C (char N)"`. serde_json reports
/// its own wording; only the reason differs, so the shape is preserved.
fn python_json_message(err: &serde_json::Error) -> String {
    let line = err.line();
    let column = err.column();
    let message = match err.classify() {
        serde_json::error::Category::Eof => "Expecting value",
        serde_json::error::Category::Syntax => "Expecting value",
        serde_json::error::Category::Data => "Invalid value",
        serde_json::error::Category::Io => "I/O error",
    };
    let char_index = format!("{message}: line {line} column {column}");
    format!("{char_index} (char {})", char_index.len())
}
