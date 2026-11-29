//! `Stream` — the Streamlabs REST client, ported from `Stream.py`.

use reqwest::blocking::{Client, Response};
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, CONTENT_TYPE, USER_AGENT,
};
use serde_json::Value;

use crate::error::CoreError;
use crate::pyrepr;
use crate::requote::prepare_url;
use crate::{multipart, STREAM_USER_AGENT};

/// Outcome of `Stream.start`.
#[derive(Debug, Clone, PartialEq)]
pub enum StartOutcome {
    /// `id`, `rtmp` and `key` were all present.
    Started { id: Value, rtmp: Value, key: Value },
    /// A key was missing; Python prints the response and returns `(None, None)`.
    MissingKeys(Value),
}

/// Streamlabs REST client. One instance == one `requests.Session`.
pub struct Stream {
    client: Client,
    base: String,
    token: String,
    /// `self.id`, set by `start` and required by `end`.
    pub id: Option<Value>,
}

impl Stream {
    /// Session against the production Streamlabs API (or `SL_TIKTOK_BASE_URL`).
    pub fn new(token: &str) -> Result<Self, CoreError> {
        Self::with_base(token, &crate::streamlabs_base())
    }

    /// Session against an explicit base URL (used by the differential harness).
    pub fn with_base(token: &str, base: &str) -> Result<Self, CoreError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            USER_AGENT,
            HeaderValue::from_str(STREAM_USER_AGENT)
                .map_err(|error| CoreError::Message(error.to_string()))?,
        );
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|error| CoreError::Message(error.to_string()))?,
        );
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
        let client = Client::builder()
            .default_headers(headers)
            .build()
            .map_err(CoreError::Http)?;
        Ok(Self {
            client,
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            id: None,
        })
    }

    /// The bearer token, for callers that need to rebuild a session.
    pub fn token(&self) -> &str {
        &self.token
    }

    fn get_json(&self, url: &str) -> Result<Value, CoreError> {
        let response = self.client.get(url).send()?;
        parse_json(response)
    }

    /// `Stream.search`: categories for a game name, with `Other` appended.
    pub fn search(&self, game: &str) -> Result<Vec<Value>, CoreError> {
        if game.is_empty() {
            return Ok(Vec::new());
        }
        // `game[:25]` — Python slices by code point.
        let truncated: String = game.chars().take(25).collect();
        let raw = format!(
            "{}/api/v5/slobs/tiktok/info?category={}",
            self.base, truncated
        );
        let info = self.get_json(&prepare_url(&raw))?;

        let categories = info.get("categories").ok_or(CoreError::Key("categories"))?;
        let Some(mut list) = categories.as_array().cloned() else {
            return Err(CoreError::Attribute(format!(
                "'{}' object has no attribute 'append'",
                python_type_name(categories)
            )));
        };
        list.push(serde_json::json!({"full_name": "Other", "game_mask_id": ""}));
        Ok(list)
    }

    /// `Stream.start`: multipart POST, then `rtmp`/`key`.
    pub fn start(
        &mut self,
        title: &str,
        category: &str,
        audience_type: &str,
    ) -> Result<StartOutcome, CoreError> {
        let boundary = multipart::choose_boundary();
        let body = multipart::build_body(
            &boundary,
            &[
                ("title", title),
                ("device_platform", "win32"),
                ("category", category),
                ("audience_type", audience_type),
            ],
        );
        let url = format!("{}/api/v5/slobs/tiktok/stream/start", self.base);
        let response = self
            .client
            .post(prepare_url(&url))
            .header(CONTENT_TYPE, multipart::content_type(&boundary))
            .body(body)
            .send()?;
        let value = parse_json(response)?;

        match (value.get("id"), value.get("rtmp"), value.get("key")) {
            (Some(id), Some(rtmp), Some(key)) => {
                self.id = Some(id.clone());
                Ok(StartOutcome::Started {
                    id: id.clone(),
                    rtmp: rtmp.clone(),
                    key: key.clone(),
                })
            }
            _ => {
                // `print("Error: ", response)` — two spaces from print's separator.
                println!("Error:  {}", pyrepr::py_repr(&value));
                Ok(StartOutcome::MissingKeys(value))
            }
        }
    }

    /// `Stream.end`: requires a prior `start`.
    pub fn end(&mut self) -> Result<Value, CoreError> {
        let Some(id) = self.id.clone() else {
            return Err(CoreError::Attribute(
                "'Stream' object has no attribute 'id'".to_string(),
            ));
        };
        let id_text = match &id {
            Value::String(text) => text.clone(),
            other => pyrepr::py_str(other),
        };
        let url = format!("{}/api/v5/slobs/tiktok/stream/{}/end", self.base, id_text);
        let response = self.client.post(prepare_url(&url)).send()?;
        let value = parse_json(response)?;
        value
            .get("success")
            .cloned()
            .ok_or(CoreError::Key("success"))
    }

    /// `Stream.getInfo`: the raw parsed `/info` document.
    pub fn get_info(&self) -> Result<Value, CoreError> {
        self.get_json(&prepare_url(&format!(
            "{}/api/v5/slobs/tiktok/info",
            self.base
        )))
    }
}

fn parse_json(response: Response) -> Result<Value, CoreError> {
    let text = response.text()?;
    serde_json::from_str(&text).map_err(CoreError::Json)
}

fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_kept_verbatim() {
        let stream = Stream::new("abc").unwrap();
        assert_eq!(stream.token(), "abc");
    }

    #[test]
    fn search_of_empty_name_does_not_hit_the_network() {
        // Base points nowhere: any request attempt would fail the test.
        let stream = Stream::with_base("t", "http://127.0.0.1:1").unwrap();
        assert_eq!(stream.search("").unwrap(), Vec::<Value>::new());
    }

    #[test]
    fn end_without_start_matches_python_attribute_error() {
        let mut stream = Stream::new("t").unwrap();
        let error = stream.end().unwrap_err();
        assert_eq!(error.to_string(), "'Stream' object has no attribute 'id'");
    }
}
