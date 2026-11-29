//! `multipart/form-data` body, byte-compatible with `requests`/`urllib3`.
//!
//! `Stream.start` passes four `(None, value)` tuples as `files=`, which
//! requests renders as ordinary form fields (no filename, no part
//! `Content-Type`). The boundary is random in both implementations and is
//! normalised by the differential harness.

use uuid::Uuid;

/// Ring order used by `Stream.start`.
pub const STREAM_START_FIELDS: [&str; 4] =
    ["title", "device_platform", "category", "audience_type"];

/// `urllib3.filepost.choose_boundary()`.
pub fn choose_boundary() -> String {
    format!(
        "{}.{}.{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

/// `Content-Type` header value for a multipart body.
pub fn content_type(boundary: &str) -> String {
    format!("multipart/form-data; boundary={boundary}")
}

/// Build the body exactly as urllib3's `encode_multipart_formdata` does.
pub fn build_body(boundary: &str, fields: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(value.as_bytes());
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_matches_urllib3_layout() {
        let body = build_body("BOUNDARY", &[("title", "hello"), ("audience_type", "0")]);
        let text = String::from_utf8(body).unwrap();
        assert_eq!(
            text,
            "--BOUNDARY\r\n\
             Content-Disposition: form-data; name=\"title\"\r\n\r\n\
             hello\r\n\
             --BOUNDARY\r\n\
             Content-Disposition: form-data; name=\"audience_type\"\r\n\r\n\
             0\r\n\
             --BOUNDARY--\r\n"
        );
    }

    #[test]
    fn boundary_has_three_uuid_hex_groups() {
        let boundary = choose_boundary();
        let groups: Vec<&str> = boundary.split('.').collect();
        assert_eq!(groups.len(), 3);
        assert!(groups.iter().all(|group| group.len() == 32));
    }
}
