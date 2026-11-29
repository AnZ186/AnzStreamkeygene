# Dependency map — Python → Rust

Only what is actually imported by v2.0.9 is mapped. Versions are the current
stable releases at the time of the audit; pins are conservative where a major
API change was recent.

## Runtime libraries

| Python | Used for | Rust crate | Notes / parity risk |
|---|---|---|---|
| `requests` 2.32 | HTTP session, multipart, JSON | `reqwest` 0.12 (`blocking`, `rustls-tls`, `gzip`, `deflate`, `multipart`, `json`) | requests' `requote_uri` and multipart layout must be reproduced manually; see PARITY-CONTRACT §3.2 |
| `certifi` | CA bundle | `rustls-tls` + `rustls-native-certs` (via reqwest) | different trust store; accepted deviation |
| `PySide6` 6.9 | GUI | `eframe`/`egui` 0.31 | no Qt; state-machine parity only (PARITY-CONTRACT §6) |
| `packaging.version` | PEP 440 compare | `pep440_rs` 0.7 | closest available PEP 440 implementation; corpus-tested against Python |
| `hashlib.sha256` | PKCE challenge | `sha2` 0.10 | byte-identical |
| `base64.urlsafe_b64encode` | PKCE challenge | `base64` 0.22 (`URL_SAFE_NO_PAD`) | byte-identical |
| `os.urandom` | PKCE verifier | `getrandom` 0.2 | same entropy source; value itself is random by design |
| `json` | config + API bodies | `serde_json` 1 (`preserve_order`) | Python `json.dump` spacing/escaping is hand-written to match exactly |
| `re` | apiToken scan | `regex` 1 | pattern is simple and ASCII; `IGNORECASE` parity verified |
| `glob` | leveldb `*.log` | `glob` 0.3 | Windows case-insensitivity comes from the filesystem |
| `os.path.getmtime` | newest-first sort | `std::fs::metadata().modified()` | tie order unspecified (accepted) |
| `socket` | free port | `std::net::TcpListener` | bind `127.0.0.1:0` |
| `http.server` | OAuth callback server | `tiny_http` 0.12 | exact status/body/content-type reproduced; `Server`/`Date` headers accepted as different |
| `urllib.parse` | query parsing | `url` 2 | `parse_qs` blank-value dropping must be reproduced manually |
| `webbrowser` | open login / donate / monitor | `webbrowser` 1.2 | same shell-open semantics |
| `threading` + Qt signals | worker threads, marshalled callbacks | `std::thread` + `std::sync::mpsc` + `egui::Context::request_repaint` | signal→channel mapping documented in code |
| `traceback` | error print | `std::backtrace` | accepted deviation |
| `platform` | OS branch | `std::env::consts::OS` | identical branch selection |
| `os.path.expandvars` | `%appdata%` | `std::env::var("APPDATA")` | Python leaves unknown `%VAR%` literal; Windows path only |
| locale text I/O | config decode | `encoding_rs` 0.8 (CP1252 on Windows, UTF-8 elsewhere) | Python `open()` with no `encoding=` uses the locale |

## GUI-specific replacements

| Qt | egui replacement |
|---|---|
| `QMainWindow`, `setMinimumSize(800, 600)` | `ViewportBuilder::with_inner_size/min_inner_size` |
| `QGroupBox` | `egui::Frame::group` + heading |
| `QLineEdit` (password echo) | `TextEdit::singleline().password(true)` |
| `QLineEdit` read-only | `TextEdit::singleline().interactive(false)` |
| `QListWidget` suggestions | scrollable list of selectable labels |
| `QCheckBox` | `Checkbox` |
| `QPushButton` | `Button`, `add_enabled` |
| `QMessageBox` information/critical/warning/question | custom modal `egui::Window` with identical text and buttons |
| `QMessageBox` checkbox (donation reminder) | modal window with checkbox + two buttons |
| `QDesktopServices.openUrl` | `webbrowser::open` |
| `QApplication.clipboard().setText` | `egui::Context::copy_text` |
| `QTimer.singleShot` | frame-time deadline scheduler |
| `Signal` cross-thread | `mpsc` + repaint request |
| Emoji labels (`👁️`, `☕`) | same UTF-8 strings; glyph coverage is an accepted deviation |

## Deliberately not ported

| Item | Why |
|---|---|
| `nuitka`, `clang` | build tooling, not application behaviour; replaced by `cargo` |
| `_version.py` generation | replaced by `env!("CARGO_PKG_VERSION")` + a checked-in version constant |
| `handle_ui_update` / `update_ui` signal | never emitted in v2.0.9 (dead) |
| `binary_location_entry` (Linux Chrome path) | created and never read in v2.0.9 (dead UI; kept visually, no behaviour) |

## Toolchain

| Need | Provided by |
|---|---|
| Rust | rustup `x86_64-pc-windows-gnu` (no MSVC on this machine) |
| Linker / C compiler for `ring`/`rustls` | `C:\w64devkit\bin\gcc.exe` (already installed) |
| Differential Python side | CPython 3.13 + `requests` + `packaging` (+ `PySide6` for the GUI-embedded `_find_local_token`) |
