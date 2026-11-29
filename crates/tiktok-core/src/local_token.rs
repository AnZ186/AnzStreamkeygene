//! `StreamApp._find_local_token` — scan Streamlabs desktop `leveldb` logs.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use regex::Regex;

use crate::error::CoreError;

/// `"apiToken":"([a-f0-9]+)"`, case-insensitive.
const TOKEN_PATTERN: &str = r#"(?i)"apiToken":"([a-f0-9]+)""#;

/// Blocking scan on the platform's Streamlabs directory.
pub fn find_local_token() -> Result<Option<String>, CoreError> {
    let Some(directory) = leveldb_directory()? else {
        return Ok(None);
    };
    Ok(find_local_token_in(&directory))
}

/// The directory the Python glob pattern points at, or `Ok(None)` when the
/// environment variable is missing (Python would glob a literal `%appdata%`
/// path and find nothing).
fn leveldb_directory() -> Result<Option<PathBuf>, CoreError> {
    match std::env::consts::OS {
        "windows" => {
            let Some(appdata) = std::env::var_os("APPDATA") else {
                return Ok(None);
            };
            Ok(Some(
                PathBuf::from(appdata)
                    .join("slobs-client")
                    .join("Local Storage")
                    .join("leveldb"),
            ))
        }
        "macos" => {
            let Some(home) = std::env::var_os("HOME") else {
                return Ok(None);
            };
            Ok(Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("slobs-client")
                    .join("Local Storage")
                    .join("leveldb"),
            ))
        }
        _ => Err(CoreError::UnsupportedOs),
    }
}

/// Scan one directory; `None` when no file contains a token.
pub fn find_local_token_in(directory: &Path) -> Option<String> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return None;
    };

    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        })
        .map(|entry| entry.path())
        .filter(|path| is_log_file(path))
        .map(|path| {
            let modified = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (modified, path)
        })
        .collect();

    // `sorted(..., key=os.path.getmtime, reverse=True)` — stable for ties.
    files.sort_by_key(|entry| std::cmp::Reverse(entry.0));

    let pattern = Regex::new(TOKEN_PATTERN).expect("token pattern is valid");
    for (_, path) in files {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let text = decode_utf8_ignore(&bytes).replace('\0', "");
                if let Some(captures) = pattern.captures_iter(&text).last() {
                    return Some(captures[1].to_string());
                }
            }
            Err(error) => println!("Error reading {}: {error}", path.display()),
        }
    }
    None
}

fn is_log_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    // Python's glob is case-insensitive on Windows and case-sensitive elsewhere.
    if cfg!(windows) {
        name.to_ascii_lowercase().ends_with(".log")
    } else {
        name.ends_with(".log")
    }
}

/// `bytes.decode("utf-8", errors="ignore")`.
pub fn decode_utf8_ignore(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                out.push_str(
                    std::str::from_utf8(&rest[..valid]).expect("valid_up_to is a valid boundary"),
                );
                match error.error_len() {
                    Some(skip) => rest = &rest[valid + skip..],
                    None => break,
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_invalid_utf8_instead_of_replacing() {
        // "a", invalid byte 0xFF, "b" -> Python gives "ab", not "a\u{fffd}b".
        assert_eq!(decode_utf8_ignore(b"a\xFFb"), "ab");
    }

    #[test]
    fn keeps_replacement_for_truncated_sequences_at_end() {
        // A truncated sequence at the end is dropped by errors="ignore".
        assert_eq!(decode_utf8_ignore(b"ok\xE2\x82"), "ok");
    }

    #[test]
    fn detects_log_files_case_insensitively_on_windows() {
        assert!(is_log_file(Path::new("000003.LOG")));
        assert!(is_log_file(Path::new("000003.log")));
        assert!(!is_log_file(Path::new("000003.ldb")));
    }
}
