//! In-Compose E2E coordinator.
//!
//! This binary runs on the Compose control network and owns HTTP-level
//! coordination only: readiness, JSON projection checks, bounded waits and
//! explicit failure. It never invokes Podman/Compose, never receives a socket
//! and never replaces the independent Python stage oracles.

use std::env;
use std::fs;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

const CASSETTE_SCHEMA: &str = "factory-provider-cassette-v1";
const SECRET_KEYS: &str = r"^(authorization|proxy-authorization|cookie|set-cookie|password|secret|credential|api[_-]?key|x[_-]?api[_-]?key|access[_-]?token|refresh[_-]?token|id[_-]?token|token|client[_-]?secret|aws[_-]?secret[_-]?access[_-]?key|secret[_-]?access[_-]?key|private[_-]?key[a-z0-9_-]*|signing[_-]?key|encryption[_-]?key|webhook[_-]?secret|session[_-]?key|master[_-]?key|x[_-]?(auth|access|api|github|gitlab|token|key|secret)[a-z0-9_-]*)$";
const SECRET_VALUES: &str = r"(-----BEGIN [A-Z ]*PRIVATE KEY-----|bearer\s+[a-z0-9._~+/=-]{12,}|sk-[a-z0-9]{12,}|gh[pousr]_[a-z0-9]{12,}|github_pat_[a-z0-9_]{20,}|glpat-[a-z0-9_-]{20,}|xox[baprs]-[a-z0-9-]{10,}|AKIA[0-9A-Z]{16})";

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
        Some("cassette") => validate_cassette_file(&flag(&args[1..], "--path")?),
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
  factory-e2e-core cassette --path FILE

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

fn validate_cassette_file(path: &str) -> Result<(), String> {
    let raw = fs::read_to_string(path).map_err(|error| format!("cannot read cassette: {error}"))?;
    let payload = serde_json::from_str::<Value>(&raw)
        .map_err(|error| format!("cassette is not valid JSON: {error}"))?;
    let turns = validate_cassette(&payload)?;
    println!("e2e-core: PASS cassette turns={turns}");
    Ok(())
}

fn validate_cassette(payload: &Value) -> Result<usize, String> {
    let object = payload
        .as_object()
        .ok_or_else(|| "cassette root must be an object".to_string())?;
    if object.get("schema").and_then(Value::as_str) != Some(CASSETTE_SCHEMA) {
        return Err(format!("cassette schema must be {CASSETTE_SCHEMA}"));
    }
    for field in ["provider", "model", "mode", "recordedAt"] {
        if object
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(|value| value.trim().is_empty())
        {
            return Err(format!(
                "cassette field {field:?} must be a non-empty string"
            ));
        }
    }
    let turns = object
        .get("turns")
        .and_then(Value::as_array)
        .ok_or_else(|| "cassette.turns must be a non-empty array".to_string())?;
    if turns.is_empty() || turns.len() > 256 {
        return Err("cassette.turns must contain 1..=256 turns".into());
    }
    let secrets = scan_secrets(payload, "", &secret_patterns()?)?;
    if !secrets.is_empty() {
        return Err(format!(
            "cassette contains secret-shaped material: {}",
            secrets.join("; ")
        ));
    }
    for (position, turn) in turns.iter().enumerate() {
        let turn = turn
            .as_object()
            .ok_or_else(|| format!("turn {position} must be an object"))?;
        if turn.get("index").and_then(Value::as_u64) != Some(position as u64 + 1) {
            return Err(format!(
                "turn {position} has an invalid or non-sequential index"
            ));
        }
        let digest = turn
            .get("requestSha256")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("turn {position} has an invalid requestSha256"))?;
        if digest.len() != 64
            || !digest
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            return Err(format!("turn {position} has an invalid requestSha256"));
        }
        let request = turn
            .get("request")
            .ok_or_else(|| format!("turn {position} is missing request"))?;
        if canonical_request_sha256(request)? != digest {
            return Err(format!(
                "turn {position} requestSha256 does not match request"
            ));
        }
        if turn.get("response").is_none() {
            return Err(format!("turn {position} is missing response"));
        }
        let tool_calls = turn
            .get("toolCalls")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("turn {position} toolCalls must be an array"))?;
        for call in tool_calls {
            if call
                .as_object()
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
                .is_none()
            {
                return Err(format!("turn {position} has an invalid tool call"));
            }
        }
    }
    Ok(turns.len())
}

fn canonical_request_sha256(request: &Value) -> Result<String, String> {
    let payload =
        serde_json::to_vec(request).map_err(|error| format!("cannot encode request: {error}"))?;
    let mut digest = Sha256::new();
    digest.update(payload);
    Ok(format!("{:x}", digest.finalize()))
}

fn secret_patterns() -> Result<(Regex, Regex), String> {
    let keys = Regex::new(&format!("(?i){SECRET_KEYS}"))
        .map_err(|error| format!("secret-key regex: {error}"))?;
    let values = Regex::new(&format!("(?i){SECRET_VALUES}"))
        .map_err(|error| format!("secret-value regex: {error}"))?;
    Ok((keys, values))
}

fn scan_secrets(
    value: &Value,
    path: &str,
    patterns: &(Regex, Regex),
) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                let child = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if patterns.0.is_match(key) {
                    findings.push(format!("secret-shaped key at {child}"));
                }
                findings.extend(scan_secrets(item, &child, patterns)?);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                findings.extend(scan_secrets(item, &format!("{path}[{index}]"), patterns)?);
            }
        }
        Value::String(value) if patterns.1.is_match(value) => {
            findings.push(format!("secret-shaped value at {}", path_or_root(path)));
        }
        _ => {}
    }
    Ok(findings)
}

fn path_or_root(path: &str) -> &str {
    if path.is_empty() { "<root>" } else { path }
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

    #[test]
    fn cassette_validation_checks_schema_digest_and_secrets() {
        let request = serde_json::json!({"prompt": "hello"});
        let digest = canonical_request_sha256(&request).unwrap();
        let valid = serde_json::json!({
            "schema": CASSETTE_SCHEMA,
            "provider": "fixture",
            "model": "fixture",
            "mode": "deterministic",
            "recordedAt": "2026-11-24T00:00:00Z",
            "turns": [{"index": 1, "requestSha256": digest, "request": request, "response": {"ok": true}, "toolCalls": []}]
        });
        assert_eq!(validate_cassette(&valid).unwrap(), 1);
        let mut secret = valid.clone();
        secret["turns"][0]["response"]["authorization"] = serde_json::json!("secret");
        assert!(validate_cassette(&secret).is_err());
    }
}
