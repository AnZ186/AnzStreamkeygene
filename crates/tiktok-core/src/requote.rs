//! Reproduction of `urllib3.util.url.requote_uri`, which is what `requests`
//! applies to a URL before sending it.
//!
//! This matters for parity: a category containing `%`, `[`, `]`, `^`, `{`,
//! `|`, a space, or non-ASCII text is encoded differently by the `url` crate.
//! `Stream.search` interpolates the raw category into the URL, so the exact
//! requests normalisation is observable on the wire.

/// Safe set used by `requote_uri`'s primary path (note: contains `%`).
const SAFE_WITH_PERCENT: &str = "!#$%&'()*+,/:;=?@[]~";
/// Safe set used when the URI has an invalid percent escape.
const SAFE_WITHOUT_PERCENT: &str = "!#$&'()*+,/:;=?@[]~";

/// `urllib3.util.url.requote_uri`.
pub fn requote_uri(uri: &str) -> String {
    match unquote_unreserved(uri) {
        Some(unescaped) => quote(&unescaped, SAFE_WITH_PERCENT),
        None => quote(uri, SAFE_WITHOUT_PERCENT),
    }
}

/// Characters urllib3 allows verbatim in a path (`_PATH_CHARS` minus the
/// percent-encoded handling, which is separate).
const PATH_CHARS: &str = "!$&'()*+,;=:@/";
/// `_QUERY_CHARS` = path characters plus `?`.
const QUERY_CHARS: &str = "!$&'()*+,;=:@/?";

/// `requests.PreparedRequest.prepare_url` for an http(s) URL.
///
/// requests first runs urllib3's `parse_url`, which percent-encodes invalid
/// characters in the path and query (a lone `%` becomes `%25`), then applies
/// `requote_uri` to the rebuilt URL. `requote_uri` alone is not enough: it
/// leaves a literal `%` untouched, while the wire target does not.
pub fn prepare_url(url: &str) -> String {
    let url = url.trim_start();
    if !url.to_ascii_lowercase().starts_with("http") {
        return url.to_string();
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(authority_end);

    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let (raw_path, after_path) = tail.split_at(path_end);
    let raw_path = if raw_path.is_empty() { "/" } else { raw_path };

    let (raw_query, raw_fragment) = if let Some(rest) = after_path.strip_prefix('?') {
        match rest.split_once('#') {
            Some((query, fragment)) => (Some(query), Some(fragment)),
            None => (Some(rest), None),
        }
    } else if let Some(fragment) = after_path.strip_prefix('#') {
        (None, Some(fragment))
    } else {
        (None, None)
    };

    let path = encode_invalid_chars(raw_path, PATH_CHARS);
    let mut rebuilt = format!("{scheme}://{authority}{path}");
    if let Some(query) = raw_query {
        rebuilt.push('?');
        rebuilt.push_str(&encode_invalid_chars(query, QUERY_CHARS));
    }
    if let Some(fragment) = raw_fragment {
        rebuilt.push('#');
        rebuilt.push_str(&encode_invalid_chars(fragment, QUERY_CHARS));
    }
    requote_uri(&rebuilt)
}

/// `urllib3.util.url._encode_invalid_chars`.
///
/// A component is considered "already percent-encoded" only when *every* `%`
/// starts a valid `%XX` escape; otherwise every `%` is encoded to `%25`.
fn encode_invalid_chars(component: &str, allowed: &str) -> String {
    if !component.contains('%')
        && component.is_ascii()
        && component.chars().all(|ch| allowed.contains(ch))
    {
        return component.to_string();
    }

    let bytes = component.as_bytes();
    let mut valid_escapes = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && bytes.len() >= index + 3
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            valid_escapes += 1;
            index += 3;
        } else {
            index += 1;
        }
    }
    let percent_count = bytes.iter().filter(|byte| **byte == b'%').count();
    let already_encoded = valid_escapes == percent_count;

    let mut out = String::with_capacity(component.len());
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%' && already_encoded {
            out.push('%');
            out.push_str(&component[index + 1..index + 3].to_ascii_uppercase());
            index += 3;
            continue;
        }
        if byte < 0x80 && (allowed.contains(byte as char) || is_unreserved(byte as char)) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        index += 1;
    }
    if already_encoded {
        // Uppercase any `%XX` that was already present (urllib3 normalises the
        // whole component with `_PERCENT_RE.subn(str.upper, ...)`).
        return out;
    }
    out
}

/// Returns `None` where CPython would raise `InvalidURL`.
fn unquote_unreserved(uri: &str) -> Option<String> {
    if !uri.contains('%') {
        return Some(uri.to_string());
    }
    let mut out = String::with_capacity(uri.len());
    let mut parts = uri.split('%');
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let mut chars = part.chars();
        let first = chars.next();
        let second = chars.next();
        let head: String = first.into_iter().chain(second).collect();
        if head.chars().count() == 2 && head.chars().all(char::is_alphanumeric) {
            match u8::from_str_radix(&head, 16) {
                Ok(byte) => {
                    let decoded = char::from(byte);
                    if is_unreserved(decoded) {
                        out.push(decoded);
                        out.extend(chars);
                    } else {
                        out.push('%');
                        out.push_str(part);
                    }
                }
                // `int(head, 16)` raises ValueError -> InvalidURL.
                Err(_) => return None,
            }
        } else {
            out.push('%');
            out.push_str(part);
        }
    }
    Some(out)
}

fn is_unreserved(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '~')
}

/// `urllib.parse.quote(string, safe=safe)`, UTF-8, uppercase hex.
fn quote(value: &str, safe: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | '~') || safe.contains(ch) {
            out.push(ch);
        } else {
            let mut buffer = [0u8; 4];
            for byte in ch.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(category: &str) -> String {
        requote_uri(&format!(
            "https://streamlabs.com/api/v5/slobs/tiktok/info?category={category}"
        ))
    }

    #[test]
    fn leaves_plain_categories_alone() {
        assert_eq!(
            base("Just Chatting"),
            "https://streamlabs.com/api/v5/slobs/tiktok/info?category=Just%20Chatting"
        );
    }

    #[test]
    fn encodes_non_ascii_as_utf8() {
        assert!(base("Cinéma").ends_with("category=Cin%C3%A9ma"));
    }

    #[test]
    fn keeps_existing_percent_escapes() {
        assert!(base("a%20b").ends_with("category=a%20b"));
        assert!(base("a%2Fb").ends_with("category=a%2Fb"));
    }

    #[test]
    fn encodes_literal_percent_and_reserved_lookalikes() {
        // `%` is in requests' safe set, so a literal percent survives unescaped
        // while the space is encoded.
        assert!(base("50% off").ends_with("category=50%%20off"));
        assert!(base("a^b").ends_with("category=a%5Eb"));
        assert!(base("a{b}").ends_with("category=a%7Bb%7D"));
        assert!(base("a|b").ends_with("category=a%7Cb"));
    }

    #[test]
    fn leaves_query_syntax_characters_unescaped() {
        // requests' safe set keeps these, so they can alter the query string.
        assert!(base("a&b=c").ends_with("category=a&b=c"));
        assert!(base("a#b").ends_with("category=a#b"));
        assert!(base("a+b").ends_with("category=a+b"));
        assert!(base("a[b]").ends_with("category=a[b]"));
    }

    #[test]
    fn invalid_escape_falls_back_without_percent_safe() {
        assert!(base("100%zz").ends_with("category=100%25zz"));
    }

    #[test]
    fn decodes_unreserved_escapes() {
        assert!(base("a%41b").ends_with("category=aAb"));
    }

    fn prepared(category: &str) -> String {
        prepare_url(&format!(
            "https://streamlabs.com/api/v5/slobs/tiktok/info?category={category}"
        ))
    }

    #[test]
    fn prepare_url_matches_requests_wire_format() {
        // Observed with requests 2.34.2 / urllib3 2.8.0:
        //   Request("GET", url).prepare().url
        assert!(prepared("50% off").ends_with("category=50%25%20off"));
        assert!(prepared("100%zz").ends_with("category=100%25zz"));
        assert!(prepared("a%20b").ends_with("category=a%20b"));
        assert!(prepared("a%2fb").ends_with("category=a%2Fb"));
        assert!(prepared("a[b]").ends_with("category=a%5Bb%5D"));
        assert!(prepared("café ☕ & 50% off")
            .ends_with("category=caf%C3%A9%20%E2%98%95%20&%2050%25%20off"));
        assert!(prepared("a&b=c").ends_with("category=a&b=c"));
        assert!(prepared("a#b").ends_with("category=a#b"));
    }

    #[test]
    fn prepare_url_keeps_the_paths_slashes() {
        let url = prepare_url("https://streamlabs.com/api/v5/slobs/tiktok/info");
        assert_eq!(url, "https://streamlabs.com/api/v5/slobs/tiktok/info");
    }
}
