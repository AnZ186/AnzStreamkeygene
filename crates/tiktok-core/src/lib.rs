//! Behaviour-preserving port of the StreamLabs TikTok Stream Key Generator
//! v2.0.9 (Python/PySide6) to Rust.
//!
//! The crate is the *core* of the port: it contains every piece of behaviour
//! that can be tested without a GUI. The GUI crate is a thin state machine on
//! top of it.
//!
//! Parity notes live in `docs/PARITY-CONTRACT.md`; this crate is written to
//! satisfy it clause by clause.

pub mod config;
pub mod error;
pub mod local_token;
pub mod multipart;
pub mod pyjson;
pub mod pyrepr;
pub mod requote;
pub mod retriever;
pub mod stream;
pub mod updater;
pub mod version;

/// Application version, matching the Python release this port tracks.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Base used by every Streamlabs API call.
pub const STREAMLABS_BASE: &str = "https://streamlabs.com";

/// Base used by the GitHub release check.
pub const GITHUB_API_BASE: &str = "https://api.github.com";

/// Runtime override for the Streamlabs base, used by the differential harness.
///
/// The production default is unchanged; setting `SL_TIKTOK_BASE_URL` is the
/// only way to redirect traffic, and the GUI never sets it.
pub fn streamlabs_base() -> String {
    std::env::var("SL_TIKTOK_BASE_URL").unwrap_or_else(|_| STREAMLABS_BASE.to_string())
}

/// Runtime override for the GitHub API base (differential harness only).
pub fn github_api_base() -> String {
    std::env::var("SL_GITHUB_API_BASE").unwrap_or_else(|_| GITHUB_API_BASE.to_string())
}

/// Repository whose latest release is checked.
pub const REPO: &str = "Loukious/StreamlabsTikTokStreamKeyGenerator";

/// Session user agent used by `Stream` (verbatim from `Stream.py`).
pub const STREAM_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
AppleWebKit/537.36 (KHTML, like Gecko) StreamlabsDesktop/1.17.0 \
Chrome/122.0.6261.156 Electron/29.3.1 Safari/537.36";

/// User agent used by the OAuth token exchange (verbatim from `TokenRetriever.py`).
pub const TOKEN_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
AppleWebKit/537.36 (KHTML, like Gecko) StreamlabsDesktop/1.20.4 \
Chrome/122.0.6261.156 Electron/29.3.1 Safari/537.36";
