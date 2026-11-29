//! Headless command surface.
//!
//! The differential harness runs these commands and compares the final stdout
//! line (a JSON envelope) with the Python reference result. Application console
//! messages (the ones the release build discards because it has no console) are
//! printed before the envelope, exactly like the Python `print` calls.

use std::process::ExitCode;

use serde_json::{json, Value};
use tiktok_core::config::Config;
use tiktok_core::error::CoreError;
use tiktok_core::local_token;
use tiktok_core::pyrepr;
use tiktok_core::requote;
use tiktok_core::retriever::{self, CallbackOutcome, TokenRetriever};
use tiktok_core::stream::{StartOutcome, Stream};
use tiktok_core::updater;
use tiktok_core::version;
use tiktok_core::VERSION;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(value) => {
            println!("{}", json!({ "ok": true, "value": value }));
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!(
                "{}",
                json!({
                    "ok": false,
                    "kind": error_kind(&error),
                    "error": error.to_string(),
                })
            );
            ExitCode::from(1)
        }
    }
}

fn error_kind(error: &CoreError) -> &'static str {
    match error {
        CoreError::Key(_) => "key",
        CoreError::Attribute(_) => "attribute",
        CoreError::Shape(_) => "shape",
        CoreError::Json(_) => "json",
        CoreError::Http(_) => "http",
        CoreError::Io(_) => "io",
        CoreError::Message(_) => "message",
        CoreError::UnsupportedOs => "unsupported_os",
    }
}

fn run(args: &[String]) -> Result<Value, CoreError> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(CoreError::Message("missing command".to_string()));
    };
    let rest = &args[1..];
    match command {
        "version" => Ok(json!(VERSION)),
        "config-load" => {
            let config = Config::load(required(rest, 0, "path")?);
            Ok(config_json(&config))
        }
        "config-save" => {
            let config = Config {
                title: required(rest, 1, "title")?.to_string(),
                game: required(rest, 2, "game")?.to_string(),
                mature: flag(required(rest, 3, "mature")?),
                token: required(rest, 4, "token")?.to_string(),
                suppress_donation_reminder: flag(required(rest, 5, "suppress")?),
            };
            config.save(required(rest, 0, "path")?)?;
            Ok(Value::Null)
        }
        "config-roundtrip" => {
            let config = Config::load(required(rest, 0, "input")?);
            config.save(required(rest, 1, "output")?)?;
            Ok(config_json(&config))
        }
        "requote" => Ok(json!(requote::requote_uri(required(rest, 0, "text")?))),
        "prepare-url" => Ok(json!(requote::prepare_url(required(rest, 0, "text")?))),
        "pep440" => {
            let latest = required(rest, 0, "latest")?;
            let current = required(rest, 1, "current")?;
            Ok(json!({ "newer": version::is_newer(latest, current) }))
        }
        "strip-v" => Ok(json!(version::strip_v(required(rest, 0, "tag")?))),
        "py-str" => {
            let value: Value =
                serde_json::from_str(required(rest, 0, "json")?).map_err(CoreError::Json)?;
            Ok(json!(pyrepr::py_str(&value)))
        }
        "py-repr" => {
            let value: Value =
                serde_json::from_str(required(rest, 0, "json")?).map_err(CoreError::Json)?;
            Ok(json!(pyrepr::py_repr(&value)))
        }
        "search" => {
            let stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            let categories = stream.search(required(rest, 2, "game")?)?;
            Ok(json!({ "categories": categories }))
        }
        "info" => {
            let stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            Ok(stream.get_info()?)
        }
        "start" => {
            let mut stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            let outcome = stream.start(
                required(rest, 2, "title")?,
                required(rest, 3, "category")?,
                required(rest, 4, "audience")?,
            )?;
            Ok(start_json(&outcome))
        }
        "start-end" => {
            let mut stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            let outcome = stream.start(
                required(rest, 2, "title")?,
                required(rest, 3, "category")?,
                required(rest, 4, "audience")?,
            )?;
            let start = start_json(&outcome);
            let end = stream.end()?;
            Ok(json!({ "start": start, "end": end }))
        }
        "end" => {
            let mut stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            stream.id = Some(Value::String(required(rest, 2, "id")?.to_string()));
            Ok(stream.end()?)
        }
        "end-without-start" => {
            let mut stream =
                Stream::with_base(required(rest, 1, "token")?, required(rest, 0, "base")?)?;
            Ok(stream.end()?)
        }
        "update" => {
            let info = updater::check_update_with_base(
                required(rest, 0, "base")?,
                required(rest, 1, "current")?,
            );
            Ok(match info {
                Some(info) => json!({
                    "current": info.current,
                    "latest": info.latest,
                    "url": info.url,
                    "notes": info.notes,
                }),
                None => Value::Null,
            })
        }
        "local-token" => {
            let token = match rest.first() {
                Some(directory) => {
                    local_token::find_local_token_in(std::path::Path::new(directory))
                }
                None => local_token::find_local_token()?,
            };
            Ok(json!(token))
        }
        "challenge" => Ok(json!(retriever::generate_code_challenge(required(
            rest, 0, "verifier"
        )?))),
        "auth-url" => {
            let port: u16 = required(rest, 0, "port")?
                .parse()
                .map_err(|_| CoreError::Message("invalid port".to_string()))?;
            Ok(json!(retriever::build_auth_url(
                port,
                required(rest, 1, "challenge")?
            )))
        }
        "oauth-callback" => {
            let port: u16 = required(rest, 0, "port")?
                .parse()
                .map_err(|_| CoreError::Message("invalid port".to_string()))?;
            let seconds: u64 = required(rest, 1, "timeout")?
                .parse()
                .map_err(|_| CoreError::Message("invalid timeout".to_string()))?;
            match retriever::serve_callback_on(port, std::time::Duration::from_secs(seconds))? {
                CallbackOutcome::TimedOut => Ok(json!({ "outcome": "timed_out" })),
                CallbackOutcome::Received(code) => {
                    Ok(json!({ "outcome": "received", "code": code }))
                }
            }
        }
        "token-exchange" => {
            let retriever = TokenRetriever::with_verifier(required(rest, 1, "verifier")?);
            let token = retriever
                .exchange_code_with_base(required(rest, 0, "base")?, required(rest, 2, "code")?)?;
            Ok(json!(token))
        }
        other => Err(CoreError::Message(format!("unknown command: {other}"))),
    }
}

fn required<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, CoreError> {
    args.get(index)
        .map(String::as_str)
        .ok_or_else(|| CoreError::Message(format!("missing argument: {name}")))
}

fn flag(value: &str) -> bool {
    value == "1"
}

fn config_json(config: &Config) -> Value {
    json!({
        "title": config.title,
        "game": config.game,
        "mature": config.mature,
        "token": config.token,
        "suppress": config.suppress_donation_reminder,
    })
}

fn start_json(outcome: &StartOutcome) -> Value {
    match outcome {
        StartOutcome::Started { id, rtmp, key } => json!({
            "status": "started",
            "id": id,
            "rtmp": rtmp,
            "key": key,
        }),
        StartOutcome::MissingKeys(response) => json!({
            "status": "missing_keys",
            "response": response,
        }),
    }
}
