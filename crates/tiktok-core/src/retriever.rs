//! `TokenRetriever` — PKCE verifier/challenge, localhost OAuth callback, and
//! the code→token exchange.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tiny_http::{Header, Response, Server};
use url::form_urlencoded;

use crate::error::CoreError;
use crate::pyrepr;
use crate::{STREAMLABS_BASE, TOKEN_USER_AGENT};

const SUCCESS_BODY: &str = "<h2>Authentication successful! You can close this tab.</h2>";
const FAILURE_BODY: &str = "<h2>Authentication failed. Please try again.</h2>";

/// What happened while waiting for the browser callback.
pub enum CallbackOutcome {
    TimedOut,
    /// A GET arrived; `Some(code)` when a non-empty code was present.
    Received(Option<String>),
}

/// PKCE state and the OAuth flow.
pub struct TokenRetriever {
    pub code_verifier: String,
    pub code_challenge: String,
}

impl Default for TokenRetriever {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenRetriever {
    /// Fresh random verifier and its challenge.
    pub fn new() -> Self {
        let verifier = generate_code_verifier();
        let challenge = generate_code_challenge(&verifier);
        Self {
            code_verifier: verifier,
            code_challenge: challenge,
        }
    }

    /// A deterministic instance for protocol tests.
    pub fn with_verifier(verifier: &str) -> Self {
        Self {
            code_verifier: verifier.to_string(),
            code_challenge: generate_code_challenge(verifier),
        }
    }

    /// Full `retrieve_token`: pick a port, serve the callback, open the
    /// browser, wait, then exchange the code.
    pub fn retrieve_token(&self, timeout: Duration) -> Result<Option<String>, CoreError> {
        self.retrieve_token_with(timeout, true)
    }

    /// Same, with the browser launch controllable (differential harness).
    pub fn retrieve_token_with(
        &self,
        timeout: Duration,
        open_browser: bool,
    ) -> Result<Option<String>, CoreError> {
        let deadline = Instant::now() + timeout;
        let port = find_free_port()?;
        let server = Server::http(("127.0.0.1", port))
            .map_err(|error| CoreError::Message(error.to_string()))?;
        let auth_url = build_auth_url(port, &self.code_challenge);

        println!("Opening browser for Streamlabs login (callback on port {port})…");
        if open_browser {
            let _ = webbrowser::open(&auth_url);
        }

        match wait_for_callback(server, deadline)? {
            CallbackOutcome::TimedOut => {
                println!("Timed out waiting for the user to complete login.");
                Ok(None)
            }
            CallbackOutcome::Received(None) => {
                println!("Callback received but no auth code was present.");
                Ok(None)
            }
            CallbackOutcome::Received(Some(code)) => self.exchange_code(&code),
        }
    }

    /// `_exchange_code_for_token` against the production API.
    pub fn exchange_code(&self, code: &str) -> Result<Option<String>, CoreError> {
        self.exchange_code_with_base(STREAMLABS_BASE, code)
    }

    /// `_exchange_code_for_token` against an explicit API base.
    pub fn exchange_code_with_base(
        &self,
        base: &str,
        code: &str,
    ) -> Result<Option<String>, CoreError> {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("code_verifier", &self.code_verifier)
            .append_pair("code", code)
            .finish();
        let url = format!(
            "{}/api/v5/slobs/auth/data?{query}",
            base.trim_end_matches('/')
        );

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(CoreError::Http)?;
        let response = match client
            .get(crate::requote::prepare_url(&url))
            .header(reqwest::header::USER_AGENT, TOKEN_USER_AGENT)
            .header(reqwest::header::ACCEPT, "*/*")
            .header(reqwest::header::ACCEPT_LANGUAGE, "en-US")
            .header(reqwest::header::ACCEPT_ENCODING, "gzip, deflate")
            .header("Sec-Fetch-Site", "cross-site")
            .header("Sec-Fetch-Mode", "cors")
            .header("Sec-Fetch-Dest", "empty")
            .send()
        {
            Ok(response) => response,
            Err(error) => {
                println!("Network error during token exchange: {error}");
                return Ok(None);
            }
        };

        let status = response.status();
        let text = response.text().unwrap_or_default();
        if status.as_u16() != 200 {
            println!("Token exchange failed: HTTP {} — {}", status.as_u16(), text);
            return Ok(None);
        }

        let data: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(_) => {
                println!("Token exchange returned non-JSON response.");
                return Ok(None);
            }
        };

        if !data.get("success").map(pyrepr::py_truthy).unwrap_or(false) {
            println!("Streamlabs reported failure: {}", pyrepr::py_repr(&data));
            return Ok(None);
        }

        // Python: `data["data"].get("oauth_token")` — a missing "data" is a
        // KeyError that escapes to the GUI's generic error handler.
        let payload = data.get("data").ok_or(CoreError::Key("data"))?;
        let Some(token) = payload.get("oauth_token") else {
            return Ok(None);
        };
        // Python: `get` returns None, which is printed and returned as failure.
        if token.is_null() {
            println!("Got Streamlabs OAuth token: None");
            return Ok(None);
        }
        let token = match token {
            Value::String(text) => text.clone(),
            other => pyrepr::py_str(other),
        };
        println!("Got Streamlabs OAuth token: {token}");
        Ok(Some(token))
    }
}

/// `_generate_code_verifier`: 64 random bytes as lowercase hex.
pub fn generate_code_verifier() -> String {
    let mut bytes = [0u8; 64];
    getrandom::getrandom(&mut bytes).expect("operating system random source");
    let mut out = String::with_capacity(128);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// `_generate_code_challenge`: unpadded base64url of SHA-256(verifier).
pub fn generate_code_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

/// `_find_free_port`: bind port 0 and take what the OS gives.
pub fn find_free_port() -> Result<u16, CoreError> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

/// The exact login URL built by `TokenRetriever.retrieve_token`.
pub fn build_auth_url(port: u16, code_challenge: &str) -> String {
    format!(
        "https://streamlabs.com/slobs/login?\
         skip_splash=true&external=electron&tiktok&force_verify\
         &origin=slobs&port={port}\
         &code_challenge={code_challenge}&code_flow=true"
    )
}

/// Serve exactly one callback on a known port, for protocol tests.
pub fn serve_callback_on(port: u16, timeout: Duration) -> Result<CallbackOutcome, CoreError> {
    let deadline = Instant::now() + timeout;
    let server =
        Server::http(("127.0.0.1", port)).map_err(|error| CoreError::Message(error.to_string()))?;
    wait_for_callback(server, deadline)
}

fn wait_for_callback(server: Server, deadline: Instant) -> Result<CallbackOutcome, CoreError> {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Ok(CallbackOutcome::TimedOut);
        }
        let remaining = deadline.saturating_duration_since(now);
        match server.recv_timeout(remaining) {
            Ok(Some(request)) => {
                let method = request.method().as_str().to_string();
                if method != "GET" {
                    respond_501(request, &method);
                    continue;
                }
                let query = request
                    .url()
                    .split_once('?')
                    .map(|(_, query)| query.to_string())
                    .unwrap_or_default();
                let code = callback_code(&query);
                let success = has_success_true(&query) && code.is_some();
                respond_html(request, success);
                // Python only stores `_auth_code` on success; a failed callback
                // leaves it `None`.
                return Ok(CallbackOutcome::Received(if success { code } else { None }));
            }
            Ok(None) => continue,
            Err(error) => return Err(CoreError::Io(error)),
        }
    }
}

fn has_success_true(query: &str) -> bool {
    form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "success")
        .map(|(_, value)| value == "true")
        .unwrap_or(false)
}

/// First non-empty `code` value, mirroring `parse_qs`'s blank-value dropping.
fn callback_code(query: &str) -> Option<String> {
    form_urlencoded::parse(query.as_bytes())
        .find(|(key, value)| key == "code" && !value.is_empty())
        .map(|(_, value)| value.into_owned())
}

fn text_html() -> Header {
    Header::from_bytes(&b"Content-Type"[..], &b"text/html"[..]).expect("static header is valid")
}

fn respond_html(request: tiny_http::Request, success: bool) {
    let (body, status) = if success {
        (SUCCESS_BODY, 200)
    } else {
        (FAILURE_BODY, 400)
    };
    let response = Response::from_string(body)
        .with_status_code(status)
        .with_header(text_html());
    let _ = request.respond(response);
}

fn respond_501(request: tiny_http::Request, method: &str) {
    let body = format!(
        "<!DOCTYPE HTML>\n\
         <html lang=\"en\">\n\
         \x20   <head>\n\
         \x20       <meta charset=\"utf-8\">\n\
         \x20       <title>Error response</title>\n\
         \x20   </head>\n\
         \x20   <body>\n\
         \x20       <h1>Error response</h1>\n\
         \x20       <p>Error code: 501</p>\n\
         \x20       <p>Message: Unsupported method ('{method}').</p>\n\
         \x20       <p>Error code explanation: 501 - Server does not support this operation.</p>\n\
         \x20   </body>\n\
         </html>\n"
    );
    let content_type = Header::from_bytes(&b"Content-Type"[..], &b"text/html;charset=utf-8"[..])
        .expect("static header is valid");
    let response = Response::from_string(body)
        .with_status_code(501)
        .with_header(content_type);
    let _ = request.respond(response);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_python_vector() {
        // hashlib.sha256(b"abc").digest() -> base64url no padding
        assert_eq!(
            generate_code_challenge("abc"),
            "ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0"
        );
    }

    #[test]
    fn verifier_is_128_lowercase_hex_characters() {
        let verifier = generate_code_verifier();
        assert_eq!(verifier.len(), 128);
        assert!(verifier
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()));
        assert_ne!(verifier, generate_code_verifier());
    }

    #[test]
    fn auth_url_parameter_order_is_stable() {
        let url = build_auth_url(5555, "challenge");
        assert_eq!(
            url,
            "https://streamlabs.com/slobs/login?skip_splash=true&external=electron&tiktok&force_verify&origin=slobs&port=5555&code_challenge=challenge&code_flow=true"
        );
    }

    #[test]
    fn blank_code_counts_as_absent() {
        assert_eq!(callback_code("success=true&code="), None);
        assert_eq!(callback_code("success=true&code"), None);
        assert_eq!(
            callback_code("success=true&code=abc").as_deref(),
            Some("abc")
        );
    }

    #[test]
    fn success_requires_exact_lowercase_true() {
        assert!(has_success_true("success=true"));
        assert!(!has_success_true("success=True"));
        assert!(!has_success_true("success=1"));
        assert!(!has_success_true(""));
    }
}
