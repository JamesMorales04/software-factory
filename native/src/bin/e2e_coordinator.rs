//! In-Compose E2E coordinator.
//!
//! This binary runs on the Compose control network and owns HTTP-level
//! coordination only: readiness, JSON projection checks, bounded waits and
//! explicit failure. It never invokes Podman/Compose, never receives a socket
//! and never replaces the independent Python stage oracles.

use std::env;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Common {
    url: String,
    bearer: Option<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("factory-e2e-core: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            print_help();
            Ok(())
        }
        Some("health") => {
            let common = parse_common(&args[1..])?;
            let deadline = deadline(&args[1..], 120)?;
            wait_health(&common, deadline).await
        }
        Some("get") => {
            let common = parse_common(&args[1..])?;
            let path = flag(&args[1..], "--json-path")?;
            let expected = flag(&args[1..], "--expect")?;
            let value = get_json(&common).await?;
            let observed =
                json_path(&value, &path).ok_or_else(|| format!("JSON path not found: {path}"))?;
            if !matches_expected(observed, &expected) {
                return Err(format!(
                    "JSON path {path} expected {expected:?}, observed {observed}"
                ));
            }
            println!("e2e-core: PASS {path}={expected}");
            Ok(())
        }
        Some("wait") => {
            let common = parse_common(&args[1..])?;
            let path = flag(&args[1..], "--json-path")?;
            let expected = flag(&args[1..], "--expect")?;
            let limit = deadline(&args[1..], 120)?;
            let interval = Duration::from_millis(parse_u64_flag(&args[1..], "--interval-ms", 250)?);
            loop {
                let value = get_json(&common).await?;
                if let Some(observed) = json_path(&value, &path)
                    && matches_expected(observed, &expected)
                {
                    println!("e2e-core: PASS {path}={expected}");
                    return Ok(());
                }
                if Instant::now() >= limit {
                    return Err(format!("timed out waiting for {path}={expected}"));
                }
                tokio::time::sleep(interval).await;
            }
        }
        Some(other) => Err(format!("unknown command {other:?}")),
    }
}

fn print_help() {
    println!(
        "factory-e2e-core — in-Compose HTTP coordinator

Usage:
  factory-e2e-core health --url URL [--bearer TOKEN] [--timeout-secs N]
  factory-e2e-core get    --url URL --json-path dotted.path --expect VALUE [--bearer TOKEN]
  factory-e2e-core wait   --url URL --json-path dotted.path --expect VALUE [--bearer TOKEN]
                           [--timeout-secs N] [--interval-ms N]

This binary runs inside Compose. It has no Podman/Compose client and no socket."
    );
}

fn parse_common(args: &[String]) -> Result<Common, String> {
    let url = flag(args, "--url")?;
    if !url.starts_with("http://") {
        return Err("only loopback/Compose HTTP URLs are supported".into());
    }
    Ok(Common {
        url,
        bearer: optional_flag(args, "--bearer"),
    })
}

fn flag(args: &[String], name: &str) -> Result<String, String> {
    optional_flag(args, name).ok_or_else(|| format!("missing {name}"))
}

fn optional_flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn parse_u64_flag(args: &[String], name: &str, default: u64) -> Result<u64, String> {
    optional_flag(args, name)
        .map(|raw| {
            raw.parse::<u64>()
                .map_err(|_| format!("invalid {name}: {raw:?}"))
        })
        .unwrap_or(Ok(default))
}

fn deadline(args: &[String], default_secs: u64) -> Result<Instant, String> {
    let secs = parse_u64_flag(args, "--timeout-secs", default_secs)?;
    Ok(Instant::now() + Duration::from_secs(secs))
}

fn json_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in path.split('.').filter(|part| !part.is_empty()) {
        current = match current {
            Value::Object(map) => map.get(part)?,
            Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn matches_expected(observed: &Value, expected: &str) -> bool {
    match observed {
        Value::String(value) => value == expected,
        Value::Bool(value) => value.to_string() == expected,
        Value::Number(value) => value.to_string() == expected,
        Value::Null => expected == "null",
        Value::Array(_) | Value::Object(_) => {
            serde_json::to_string(observed).is_ok_and(|serialized| serialized == expected)
        }
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| format!("cannot build HTTP client: {error}"))
}

fn request(common: &Common) -> Result<reqwest::RequestBuilder, String> {
    let mut builder = client()?.get(&common.url);
    if let Some(token) = &common.bearer {
        builder = builder.bearer_auth(token);
    }
    Ok(builder)
}

async fn wait_health(common: &Common, deadline: Instant) -> Result<(), String> {
    while Instant::now() < deadline {
        if client()?
            .get(format!("{}/health", common.url.trim_end_matches('/')))
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
        {
            println!("e2e-core: PASS health");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("health wait timed out".into())
}

async fn get_json(common: &Common) -> Result<Value, String> {
    let response = request(common)?
        .send()
        .await
        .map_err(|error| format!("HTTP request failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP status {}", response.status()));
    }
    response
        .json::<Value>()
        .await
        .map_err(|error| format!("invalid JSON response: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_json_path_reads_objects_and_arrays() {
        let value = serde_json::json!({
            "request": {"state": "AWAITING_APPROVAL", "items": [{"id": "a"}, {"id": "b"}]}
        });
        assert_eq!(
            json_path(&value, "request.state").unwrap(),
            &Value::String("AWAITING_APPROVAL".into())
        );
        assert_eq!(
            json_path(&value, "request.items.1.id").unwrap(),
            &Value::String("b".into())
        );
        assert!(json_path(&value, "request.missing").is_none());
    }

    #[test]
    fn expected_values_are_typed_strings() {
        assert!(matches_expected(&Value::String("x".into()), "x"));
        assert!(matches_expected(&Value::Bool(true), "true"));
        assert!(matches_expected(&serde_json::json!(3), "3"));
        assert!(!matches_expected(&Value::String("x".into()), "y"));
    }

    #[test]
    fn rejects_non_http_urls() {
        let args = vec!["--url".into(), "file:///etc/passwd".into()];
        assert!(parse_common(&args).is_err());
        let args = vec!["--url".into(), "http://core-control:8765".into()];
        assert!(parse_common(&args).is_ok());
    }
}
