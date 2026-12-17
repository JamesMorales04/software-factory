//! In-Compose E2E coordinator.
//!
//! This binary runs on the Compose control network and owns HTTP-level
//! coordination only: readiness, JSON projection checks, bounded waits and
//! explicit failure. It never invokes Podman/Compose, never receives a socket
//! and never replaces the independent Python stage oracles.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, SecondsFormat, Utc};
use futures_util::StreamExt;
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

const CASSETTE_SCHEMA: &str = "factory-provider-cassette-v1";
const MAX_CASSETTE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TURN_BYTES: usize = 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const SECRET_KEYS: &str = r"^(authorization|proxy-authorization|cookie|set-cookie|password|secret|credential|api[_-]?key|x[_-]?api[_-]?key|access[_-]?token|refresh[_-]?token|id[_-]?token|token|client[_-]?secret|aws[_-]?secret[_-]?access[_-]?key|secret[_-]?access[_-]?key|private[_-]?key[a-z0-9_-]*|signing[_-]?key|encryption[_-]?key|webhook[_-]?secret|session[_-]?key|master[_-]?key|x[_-]?(auth|access|api|github|gitlab|token|key|secret)[a-z0-9_-]*)$";
const SECRET_VALUES: &str = r"(-----BEGIN [A-Z ]*PRIVATE KEY-----|bearer\s+[a-z0-9._~+/=-]{12,}|sk-[a-z0-9]{12,}|gh[pousr]_[a-z0-9]{12,}|github_pat_[a-z0-9_]{20,}|glpat-[a-z0-9_-]{20,}|xox[baprs]-[a-z0-9-]{10,}|AKIA[0-9A-Z]{16})";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Common {
    url: String,
    bearer: Option<String>,
}

struct Api {
    base: String,
    bearer: Option<String>,
    timeout: Duration,
}

impl Api {
    fn new(common: &Common, timeout: Duration) -> Self {
        Self {
            base: common.url.trim_end_matches('/').to_string(),
            bearer: common.bearer.clone(),
            timeout,
        }
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        if method != reqwest::Method::GET
            && self
                .bearer
                .as_deref()
                .is_none_or(|token| token.trim().is_empty())
        {
            return Err(format!(
                "mutating request {path} requires a non-empty operator token from env/file before network"
            ));
        }
        let mut request = client_timeout(self.timeout)?
            .request(method, format!("{}{}", self.base, path))
            .header("content-type", "application/json");
        if let Some(token) = &self.bearer {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(|error| {
            if error.is_timeout() {
                format!("HTTP {path} TIMEOUT")
            } else {
                format!("HTTP {path} failed: {error}")
            }
        })?;
        let status = response.status();
        let bytes = read_bounded_response(response, path).await?;
        if !status.is_success() {
            return Err(api_error_message(status.as_u16(), path, &bytes));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice::<Value>(&bytes)
            .map_err(|error| format!("HTTP {path} returned invalid JSON: {error}"))
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        self.request(reqwest::Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.request(reqwest::Method::POST, path, Some(body)).await
    }

    async fn put(&self, path: &str, body: Value) -> Result<Value, String> {
        self.request(reqwest::Method::PUT, path, Some(body)).await
    }

    async fn bootstrap(&self, code: &str) -> Result<Value, String> {
        let path = "/auth/bootstrap";
        let response = client_timeout(self.timeout)?
            .post(format!("{}{path}", self.base))
            .json(&serde_json::json!({"code": code, "deviceName": "Compose E2E"}))
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    format!("HTTP {path} TIMEOUT")
                } else {
                    format!("HTTP {path} failed: {error}")
                }
            })?;
        let status = response.status();
        let bytes = read_bounded_response(response, path).await?;
        if !status.is_success() {
            return Err(api_error_message(status.as_u16(), path, &bytes));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice::<Value>(&bytes)
            .map_err(|error| format!("HTTP {path} returned invalid JSON: {error}"))
    }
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
            reject_unknown_flags(&args[1..], &["--url", "--timeout-secs"])?;
            let common = parse_common(&args[1..])?;
            let deadline = deadline(&args[1..], 120)?;
            wait_health(&common, deadline).await
        }
        Some("get") => {
            reject_unknown_flags(&args[1..], &["--url", "--json-path", "--expect"])?;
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
            reject_unknown_flags(
                &args[1..],
                &[
                    "--url",
                    "--json-path",
                    "--expect",
                    "--timeout-secs",
                    "--interval-ms",
                ],
            )?;
            let common = parse_common(&args[1..])?;
            let path = flag(&args[1..], "--json-path")?;
            let expected = flag(&args[1..], "--expect")?;
            let limit = deadline(&args[1..], 120)?;
            let interval = Duration::from_millis(parse_u64_flag(&args[1..], "--interval-ms", 250)?);
            let mut last_error;
            loop {
                match get_json(&common).await {
                    Ok(value) => {
                        if let Some(observed) = json_path(&value, &path)
                            && matches_expected(observed, &expected)
                        {
                            println!("e2e-core: PASS {path}={expected}");
                            return Ok(());
                        }
                        last_error = Some(format!("{path} has not reached {expected:?}"));
                    }
                    Err(error) => last_error = Some(error),
                }
                if Instant::now() >= limit {
                    return Err(format!(
                        "timed out waiting for {path}={expected}: {}",
                        last_error.unwrap_or_else(|| "no observation".into())
                    ));
                }
                tokio::time::sleep(interval).await;
            }
        }
        Some("cassette") => {
            reject_unknown_flags(&args[1..], &["--path"])?;
            validate_cassette_file(&flag(&args[1..], "--path")?)
        }
        Some("prepare") => {
            reject_unknown_flags(&args[1..], &["--run-dir", "--cassette"])?;
            prepare_stage(
                &PathBuf::from(flag(&args[1..], "--run-dir")?),
                optional_flag(&args[1..], "--cassette").as_deref(),
            )
        }
        Some("import") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            import_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("enroll") => {
            reject_unknown_flags(
                &args[1..],
                &["--state", "--url", "--code-file", "--timeout-secs"],
            )?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            enroll_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                &PathBuf::from(flag(&args[1..], "--code-file")?),
                timeout,
            )
            .await
        }
        Some("freeze") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            freeze_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("delegate") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            delegate_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("settings") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            settings_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("intake") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            intake_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("assess") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            assess_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("approve") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            approve_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("gate") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 300)?);
            gate_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("restart") => {
            reject_unknown_flags(&args[1..], &["--state", "--url", "--timeout-secs"])?;
            let timeout = Duration::from_secs(timeout_secs(&args[1..], 60)?);
            restart_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &parse_common(&args[1..])?,
                timeout,
            )
            .await
        }
        Some("summary") => {
            reject_unknown_flags(&args[1..], &["--state", "--artifacts"])?;
            summary_stage(
                &PathBuf::from(flag(&args[1..], "--state")?),
                &PathBuf::from(flag(&args[1..], "--artifacts")?),
            )
        }
        Some(other) => Err(format!("unknown command {other:?}")),
    }
}

fn print_help() {
    println!(
        "factory-e2e-core — in-Compose HTTP coordinator

Usage:
  factory-e2e-core health --url URL [--timeout-secs N]
  factory-e2e-core get    --url URL --json-path dotted.path --expect VALUE
  factory-e2e-core wait   --url URL --json-path dotted.path --expect VALUE
                           [--timeout-secs N] [--interval-ms N]
  factory-e2e-core cassette --path FILE
  factory-e2e-core prepare --run-dir DIR [--cassette FILE]
  factory-e2e-core import  --state FILE --url URL [--timeout-secs N]
  factory-e2e-core enroll   --state FILE --url URL --code-file FILE [--timeout-secs N]
  factory-e2e-core freeze   --state FILE --url URL [--timeout-secs N]
  factory-e2e-core delegate --state FILE --url URL [--timeout-secs N]
  factory-e2e-core settings --state FILE --url URL [--timeout-secs N]
  factory-e2e-core intake   --state FILE --url URL [--timeout-secs N]
  factory-e2e-core assess   --state FILE --url URL [--timeout-secs N]
  factory-e2e-core approve  --state FILE --url URL [--timeout-secs N]
  factory-e2e-core gate     --state FILE --url URL [--timeout-secs N]
  factory-e2e-core restart  --state FILE --url URL [--timeout-secs N]
  factory-e2e-core summary  --state FILE --artifacts DIR

Tokens come only from FACTORY_OPERATOR_TOKEN or FACTORY_E2E_TOKEN_FILE mode 0600;
never from argv. This binary runs inside Compose. It has no Podman/Compose client
and no socket."
    );
}

fn parse_common(args: &[String]) -> Result<Common, String> {
    let url = flag(args, "--url")?;
    let parsed = reqwest::Url::parse(&url).map_err(|error| format!("invalid URL: {error}"))?;
    if parsed.scheme() != "http" || parsed.username() != "" || parsed.password().is_some() {
        return Err(
            "only plain HTTP Compose/loopback URLs without credentials are supported".into(),
        );
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL must include a host".to_string())?;
    if !matches!(
        host,
        "core-control"
            | "core"
            | "supervisor"
            | "worker"
            | "model-fixture"
            | "localhost"
            | "127.0.0.1"
            | "::1"
    ) {
        return Err(format!(
            "URL host {host:?} is not an allowed Compose/loopback host"
        ));
    }
    Ok(Common {
        url,
        bearer: credential_token()?,
    })
}

fn credential_token() -> Result<Option<String>, String> {
    if let Ok(token) = env::var("FACTORY_OPERATOR_TOKEN")
        && !token.trim().is_empty()
    {
        return Ok(Some(token));
    }
    let Ok(path) = env::var("FACTORY_E2E_TOKEN_FILE") else {
        return Ok(None);
    };
    let metadata =
        fs::metadata(&path).map_err(|error| format!("cannot stat token file: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o600 {
            return Err("token file must have mode exactly 0600".into());
        }
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
    }
    let token = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read token file: {error}"))?
        .trim()
        .to_string();
    if token.is_empty() {
        return Err("token file is empty".into());
    }
    Ok(Some(token))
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

fn reject_unknown_flags(args: &[String], allowed: &[&str]) -> Result<(), String> {
    for argument in args.iter().filter(|argument| argument.starts_with("--")) {
        if !allowed.contains(&argument.as_str()) {
            return Err(format!("unknown option: {argument:?}"));
        }
    }
    Ok(())
}

fn timeout_secs(args: &[String], default_secs: u64) -> Result<u64, String> {
    let value = parse_u64_flag(args, "--timeout-secs", default_secs)?;
    if value == 0 || value > 3600 {
        return Err("--timeout-secs must be 1..=3600".into());
    }
    Ok(value)
}

fn deadline(args: &[String], default_secs: u64) -> Result<Instant, String> {
    let secs = timeout_secs(args, default_secs)?;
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
    client_timeout(Duration::from_secs(10))
}

fn client_timeout(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| format!("cannot build HTTP client: {error}"))
}

fn api_error_message(status: u16, path: &str, body: &[u8]) -> String {
    let code = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .get("code")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value.chars().all(|character| {
                    character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
                })
        })
        .unwrap_or_else(|| "UNKNOWN".into());
    format!("HTTP {path} returned {status} code={code}")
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
    let status = response.status();
    let bytes = read_bounded_response(response, &common.url).await?;
    if !status.is_success() {
        return Err(api_error_message(status.as_u16(), &common.url, &bytes));
    }
    serde_json::from_slice::<Value>(&bytes)
        .map_err(|error| format!("invalid JSON response: {error}"))
}

async fn read_bounded_response(response: reqwest::Response, path: &str) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length()
        && length > MAX_RESPONSE_BYTES as u64
    {
        return Err(format!(
            "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes before parse"
        ));
    }
    let mut bytes = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| format!("HTTP {path} read failed: {error}"))?;
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err(format!(
                "HTTP {path} response exceeds {MAX_RESPONSE_BYTES} bytes while streaming"
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn safe_identifier(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok()
        || (!value.is_empty()
            && value.len() <= 128
            && value
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-_".contains(character)))
}

async fn import_stage(state_path: &Path, common: &Common, timeout: Duration) -> Result<(), String> {
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project = api
        .post(
            "/projects",
            serde_json::json!({
                "repository": "http://git-fixture:8080/repo.git",
                "idempotency_key": "e2e-project"
            }),
        )
        .await?;
    let project_id = project
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "project import returned no id".to_string())?
        .to_string();
    if !safe_identifier(&project_id) {
        return Err("project import returned an unsafe project id".into());
    }
    let config = api.get(&format!("/projects/{project_id}/config")).await?;
    let revision = config
        .get("revision")
        .ok_or_else(|| "project config returned no revision".to_string())?
        .clone();
    let updated = api
        .put(
            &format!("/projects/{project_id}/config"),
            serde_json::json!({
                "expectedRevision": revision,
                "allowedPaths": ["src"],
                "capabilities": ["repository-edit", "generic-toolchain"],
                "qualityProfile": "generic",
                "active": true
            }),
        )
        .await?;
    let object = state
        .as_object_mut()
        .ok_or_else(|| "state root is not an object".to_string())?;
    object.insert("project_id".into(), Value::String(project_id));
    object.insert(
        "project_config_hash".into(),
        updated
            .get("configHash")
            .cloned()
            .ok_or_else(|| "project config update returned no configHash".to_string())?,
    );
    object.insert(
        "project_base_commit".into(),
        updated
            .get("baseCommit")
            .cloned()
            .ok_or_else(|| "project config update returned no baseCommit".to_string())?,
    );
    write_json(state_path, &state)?;
    println!("e2e-core: shadow import DONE");
    Ok(())
}

fn state_string(state: &Value, key: &str) -> Result<String, String> {
    state
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("state is missing {key}"))
}

fn state_set(state: &mut Value, key: &str, value: Value) -> Result<(), String> {
    state
        .as_object_mut()
        .ok_or_else(|| "state root is not an object".to_string())?
        .insert(key.into(), value);
    Ok(())
}

fn path_id(value: &str) -> Result<String, String> {
    if safe_identifier(value) {
        Ok(value.to_string())
    } else {
        Err("unsafe identifier in state path".into())
    }
}

fn require_fixture_mode() -> Result<(), String> {
    let fixture = env::var("FACTORY_E2E_PROVIDER").as_deref() == Ok("fixture")
        || env::var("FACTORY_PROVIDER_KIND").as_deref() == Ok("fixture");
    if fixture {
        Ok(())
    } else {
        Err("stage requires an explicitly identified fixture mode".into())
    }
}

async fn admit_scope(api: &Api, scope: &str) -> Result<(), String> {
    require_fixture_mode()?;
    api.post(
        "/test-support/subscription-dispatch-admissions",
        serde_json::json!({"scope": scope}),
    )
    .await
    .map(|_| ())
}

#[cfg(unix)]
fn read_bootstrap_code(
    state_path: &Path,
    code_file: &Path,
) -> Result<(String, fs::Metadata), String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    let run_dir = state_path
        .parent()
        .ok_or_else(|| "state file has no parent run directory".to_string())?;
    let expected = run_dir.join("bootstrap-code");
    if code_file != expected.as_path()
        || code_file.file_name().and_then(|name| name.to_str()) != Some("bootstrap-code")
    {
        return Err("bootstrap code file must be exactly <run-dir>/bootstrap-code".into());
    }
    if !run_dir.join("run.json").is_file() {
        return Err("bootstrap code requires an owned run marker".into());
    }
    let link = fs::symlink_metadata(code_file)
        .map_err(|error| format!("cannot inspect bootstrap code: {error}"))?;
    if link.file_type().is_symlink() || !link.is_file() {
        return Err("bootstrap code must be a regular file, not a symlink".into());
    }
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(code_file)
        .map_err(|error| format!("cannot open bootstrap code without following links: {error}"))?;
    let metadata = file
        .metadata()
        .map_err(|error| format!("cannot stat opened bootstrap code: {error}"))?;
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.permissions().mode() & 0o777 != 0o600
        || metadata.len() > 4096
    {
        return Err("bootstrap code must be regular, owned, mode 0600 and <=4096 bytes".into());
    }
    let mut code = String::new();
    file.read_to_string(&mut code)
        .map_err(|error| format!("cannot read bootstrap code: {error}"))?;
    Ok((code.trim().to_string(), metadata))
}

#[cfg(unix)]
fn remove_bootstrap_code(
    state_path: &Path,
    code_file: &Path,
    opened: &fs::Metadata,
) -> Result<(), String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::AsRawFd;

    let run_dir = state_path
        .parent()
        .ok_or_else(|| "state file has no parent run directory".to_string())?;
    let current = fs::symlink_metadata(code_file)
        .map_err(|error| format!("cannot re-inspect bootstrap code: {error}"))?;
    if !current.file_type().is_file()
        || current.dev() != opened.dev()
        || current.ino() != opened.ino()
        || current.nlink() != opened.nlink()
    {
        return Err("bootstrap code path changed before safe unlink; left in place".into());
    }
    let parent = fs::File::open(run_dir)
        .map_err(|error| format!("cannot open owned run directory: {error}"))?;
    let name = CString::new(
        code_file
            .file_name()
            .ok_or_else(|| "bootstrap code has no file name".to_string())?
            .as_bytes(),
    )
    .map_err(|_| "bootstrap code name contains NUL".to_string())?;
    let result = unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), 0) };
    if result == 0 {
        Ok(())
    } else {
        Err(format!(
            "safe bootstrap code unlink failed: {}",
            std::io::Error::last_os_error()
        ))
    }
}

async fn enroll_stage(
    state_path: &Path,
    common: &Common,
    code_file: &Path,
    timeout: Duration,
) -> Result<(), String> {
    require_fixture_mode()?;
    #[cfg(not(unix))]
    {
        let _ = (state_path, common, code_file, timeout);
        return Err("secure bootstrap code channel requires unix".into());
    }
    #[cfg(unix)]
    {
        let (code, metadata) = read_bootstrap_code(state_path, code_file)?;
        if code.is_empty() || code == "OWNER_ALREADY_ENROLLED" {
            return Err("bootstrap code is empty or the owner is already enrolled".into());
        }
        let mut state = read_json(state_path)?;
        let api = Api::new(common, timeout);
        api.bootstrap(&code).await?;
        let setup = api.get("/setup/status").await?;
        if setup.get("required").and_then(Value::as_bool) != Some(false) {
            return Err("enrollment did not clear the setup requirement".into());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let workers = api.get("/workers").await?;
            if workers.as_array().is_some_and(|items| {
                items
                    .iter()
                    .any(|worker| worker.to_string().contains("compose-worker"))
            }) {
                break;
            }
            if Instant::now() >= deadline {
                return Err("Compose Worker did not register before the deadline".into());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        remove_bootstrap_code(state_path, code_file, &metadata)?;
        state_set(&mut state, "enrolled_at", Value::Number(timestamp().into()))?;
        write_json(state_path, &state)?;
        println!("e2e-core: shadow enroll DONE");
        Ok(())
    }
}

async fn freeze_stage(state_path: &Path, common: &Common, timeout: Duration) -> Result<(), String> {
    require_fixture_mode()?;
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project_id = path_id(&state_string(&state, "project_id")?)?;
    let _base_commit = state_string(&state, "project_base_commit")?;
    let _config_hash = state_string(&state, "project_config_hash")?;
    let action = api
        .post(
            "/actions",
            serde_json::json!({
                "project_id": project_id,
                "objective": "compose deterministic candidate",
                "provider": "opencode",
                "model": "deepseek-v4.1-flash",
                "idempotency_key": "e2e-action",
                "allowed_paths": ["src"],
                "checks": [
                    {"id":"functional","kind":"functional","description":"candidate content present","command":["grep","-q","provider candidate","src/provider.txt"],"expectExit":0,"timeoutSecs":30},
                    {"id":"negative","kind":"negative","description":"absent content rejected","command":["grep","-q","absent","src/provider.txt"],"expectExit":1,"timeoutSecs":30}
                ]
            }),
        )
        .await?;
    let action_id = path_id(&state_string(&action, "id")?)?;
    state_set(&mut state, "action_id", Value::String(action_id))?;
    write_json(state_path, &state)?;
    println!("e2e-core: shadow freeze DONE");
    Ok(())
}

fn delegate_expiry() -> String {
    (Utc::now() + ChronoDuration::days(1)).to_rfc3339_opts(SecondsFormat::Micros, true)
}

async fn delegate_stage(
    state_path: &Path,
    common: &Common,
    timeout: Duration,
) -> Result<(), String> {
    require_fixture_mode()?;
    let state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project_id = path_id(&state_string(&state, "project_id")?)?;
    let expires = delegate_expiry();
    api.post(
        "/delegations",
        serde_json::json!({
            "delegation": {
                "id": "e2e-grant",
                "principalId": "owner",
                "auditId": "e2e",
                "projectId": project_id,
                "revision": 1,
                "contentHash": "",
                "objectiveClasses": ["feature"],
                "allowedPaths": ["src"],
                "capabilities": ["repository-edit", "generic-toolchain"],
                "riskClasses": ["R0", "R1"],
                "autonomousStart": false,
                "autonomousRiskClasses": [],
                "route": {"provider": "opencode", "model": "deepseek-v4.1-flash", "mode": "build"},
                "maxAttempts": 2,
                "maxTimeoutSecs": 300,
                "maxRepairCycles": 0,
                "maxWallClockSecs": 1800,
                "maxParallel": 1,
                "maxSessions": 16,
                "maxRequests": 4,
                "maxCumulativeSessions": 32,
                "maxCumulativeAttempts": 32,
                "expiresAt": expires
            },
            "idempotency_key": "e2e-delegation"
        }),
    )
    .await?;
    write_json(state_path, &state)?;
    println!("e2e-core: shadow delegate DONE");
    Ok(())
}

async fn settings_stage(
    state_path: &Path,
    common: &Common,
    timeout: Duration,
) -> Result<(), String> {
    require_fixture_mode()?;
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project_id = path_id(&state_string(&state, "project_id")?)?;
    let config_hash = state_string(&state, "project_config_hash")?;
    let role = serde_json::json!({
        "provider": "opencode-go",
        "model": "deepseek-v4.1-flash",
        "reasoning": "medium"
    });
    for (provider, base, default) in [
        (
            "opencode",
            "https://opencode.ai/inference/go/openai/v1",
            false,
        ),
        ("opencode-go", "http://model-fixture:8080/v1", true),
    ] {
        api.put(
            &format!("/settings/providers/{provider}"),
            serde_json::json!({
                "model": "deepseek-v4.1-flash",
                "baseUrl": base,
                "credential": "compose-fixture-credential-0123456789",
                "enabled": true,
                "isDefault": default
            }),
        )
        .await?;
    }
    api.put(
        "/settings/runtime",
        serde_json::json!({"semanticReviewEnabled": true}),
    )
    .await?;
    let profile = api
        .post(
            "/execution-profiles",
            serde_json::json!({
                "name": "Compose Intake Balanced",
                "description": "Deterministic Compose intake profile",
                "category": "BALANCED",
                "roles": {"lead": role.clone(), "implementer": role.clone(), "semanticReviewer": role},
                "operations": {
                    "modelRequestTimeoutSecs": 300,
                    "toolCallTimeoutSecs": 600,
                    "maxRequestBytes": 2097152,
                    "maxResponseBytes": 2097152,
                    "maxGenerationTokens": 32768,
                    "maxInFlightOperations": 2
                },
                "progress": {
                    "diagnoseAfterStagnantCheckpoints": 2,
                    "escalateAfterUnsuccessfulReplans": 1,
                    "observationTimeoutSecs": 300
                },
                "auto_start": {"enabled": false, "risk_classes": []}
            }),
        )
        .await?;
    let profile_id = path_id(&state_string(&profile, "id")?)?;
    if profile.get("executable").and_then(Value::as_bool) != Some(true) {
        return Err("execution profile is not executable".into());
    }
    api.post(
        &format!("/execution-profiles/{profile_id}/default"),
        serde_json::json!({"scope": "global"}),
    )
    .await?;
    api.post(
        &format!("/projects/{project_id}/execution-policy"),
        serde_json::json!({
            "execution_profile_id": profile_id,
            "expected_revision": profile.get("revision"),
            "expected_revision_hash": profile.get("contentHash"),
            "project_config_hash": config_hash,
            "acknowledge": true,
            "idempotency_key": "e2e-intake-policy"
        }),
    )
    .await?;
    for (key, value) in [
        ("profile_id", profile.get("id")),
        ("profile_revision", profile.get("revision")),
        ("profile_revision_id", profile.get("revisionId")),
        ("profile_hash", profile.get("contentHash")),
    ] {
        state_set(
            &mut state,
            key,
            value
                .cloned()
                .ok_or_else(|| format!("execution profile missing {key}"))?,
        )?;
    }
    write_json(state_path, &state)?;
    println!("e2e-core: shadow settings DONE");
    Ok(())
}

async fn intake_stage(state_path: &Path, common: &Common, timeout: Duration) -> Result<(), String> {
    require_fixture_mode()?;
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project_id = path_id(&state_string(&state, "project_id")?)?;
    let profile_id = path_id(&state_string(&state, "profile_id")?)?;
    let objective =
        "Add the deterministic Compose fixture candidate and cover it with frozen checks.";
    let created = api
        .post(
            "/intake/requests",
            serde_json::json!({
                "project_id": project_id,
                "objective": objective,
                "execution_profile_id": profile_id,
                "mode": "REVIEW_PLAN",
                "idempotency_key": "e2e-intake-request",
                "authorized_micros": 5000000
            }),
        )
        .await?;
    let intake_id = path_id(&state_string(&created, "id")?)?;
    let action_id = path_id(&state_string(&created, "actionId")?)?;
    let lead_request_id = path_id(&state_string(&created, "leadRequestId")?)?;
    for scope in [intake_id.as_str(), lead_request_id.as_str(), "*"] {
        admit_scope(&api, scope).await?;
    }
    let model_dir = PathBuf::from(state_string(&state, "model_dir")?);
    let context = serde_json::json!({
        "schema": "factory-compose-model-fixture-v1",
        "projectId": project_id.clone(),
        "intakeRequestId": intake_id.clone(),
        "requestId": lead_request_id.clone(),
        "actionId": action_id.clone(),
        "objective": objective,
        "baseRevision": state_string(&state, "project_base_commit")?,
        "projectConfigHash": state_string(&state, "project_config_hash")?,
        "qualityProfile": "generic",
        "allowedPaths": ["src"],
        "capabilities": ["repository-edit", "generic-toolchain"],
        "provider": "opencode-go",
        "model": "deepseek-v4.1-flash",
        "checks": [
            {"id":"build","kind":"build","description":"deterministic build","command":["true"],"expectExit":0,"timeoutSecs":30},
            {"id":"test","kind":"test","description":"deterministic test","command":["true"],"expectExit":0,"timeoutSecs":30},
            {"id":"functional","kind":"functional","description":"provider candidate content exists","command":["grep","-q","provider candidate","src/provider.txt"],"expectExit":0,"timeoutSecs":30},
            {"id":"negative","kind":"negative","description":"absent content is rejected","command":["grep","-q","absent","src/provider.txt"],"expectExit":1,"timeoutSecs":30}
        ]
    });
    fs::create_dir_all(&model_dir).map_err(|error| format!("cannot create model dir: {error}"))?;
    write_json(&model_dir.join("context.json"), &context)?;
    for (key, value) in [
        ("intake_id", Value::String(intake_id)),
        ("intake_action_id", Value::String(action_id)),
        ("intake_lead_request_id", Value::String(lead_request_id)),
        ("intake_objective", Value::String(objective.into())),
        (
            "model_context",
            Value::String(
                model_dir
                    .join("context.json")
                    .to_string_lossy()
                    .into_owned(),
            ),
        ),
    ] {
        state_set(&mut state, key, value)?;
    }
    write_json(state_path, &state)?;
    println!("e2e-core: shadow intake DONE");
    Ok(())
}

async fn assess_stage(state_path: &Path, common: &Common, timeout: Duration) -> Result<(), String> {
    require_fixture_mode()?;
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let intake_id = path_id(&state_string(&state, "intake_id")?)?;
    let assessed = api
        .post(&format!("/intake/requests/{intake_id}/assess"), Value::Null)
        .await?;
    if assessed.get("state").and_then(Value::as_str) != Some("AWAITING_APPROVAL") {
        return Err("intake assessment did not reach AWAITING_APPROVAL".into());
    }
    let plan_hash = assessed
        .get("plan")
        .and_then(|plan| plan.get("plan_hash"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "intake assessment produced no plan hash".to_string())?
        .to_string();
    state_set(&mut state, "plan_hash", Value::String(plan_hash))?;
    state_set(
        &mut state,
        "assessment_state",
        Value::String("AWAITING_APPROVAL".into()),
    )?;
    write_json(state_path, &state)?;
    println!("e2e-core: shadow assess DONE");
    Ok(())
}

async fn approve_stage(
    state_path: &Path,
    common: &Common,
    timeout: Duration,
) -> Result<(), String> {
    require_fixture_mode()?;
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let intake_id = path_id(&state_string(&state, "intake_id")?)?;
    let plan_hash = state_string(&state, "plan_hash")?;
    let expected_profile = state_string(&state, "profile_revision_id")?;
    let approved = api
        .post(
            &format!("/intake/requests/{intake_id}/approve"),
            serde_json::json!({
                "expected_plan_hash": plan_hash,
                "rationale": "Reviewed the exact frozen Compose intake plan.",
                "idempotency_key": "e2e-intake-approve",
                "authorized_micros": 5000000
            }),
        )
        .await?;
    let campaign_id = path_id(&state_string(&approved, "campaignId")?)?;
    let tasks = approved
        .get("campaign")
        .and_then(|campaign| campaign.get("tasks"))
        .and_then(Value::as_array)
        .filter(|tasks| !tasks.is_empty())
        .ok_or_else(|| "intake approval returned no tasks".to_string())?;
    let attempt_id = path_id(&state_string(&tasks[0], "attempt_id")?)?;
    let profile_revision = approved
        .get("profile")
        .and_then(|profile| profile.get("revisionId"))
        .and_then(Value::as_str)
        .ok_or_else(|| "intake approval returned no profile revision".to_string())?;
    if profile_revision != expected_profile {
        return Err("intake Campaign profile revision mismatch".into());
    }
    admit_scope(&api, &campaign_id).await?;
    state_set(&mut state, "campaign_id", Value::String(campaign_id))?;
    state_set(&mut state, "attempt_id", Value::String(attempt_id))?;
    write_json(state_path, &state)?;
    println!("e2e-core: shadow approve DONE");
    Ok(())
}

async fn gate_stage(state_path: &Path, common: &Common, timeout: Duration) -> Result<(), String> {
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let attempt_id = state_string(&state, "attempt_id")?;
    let intake_id = path_id(&state_string(&state, "intake_id")?)?;
    let campaign_id = path_id(&state_string(&state, "campaign_id")?)?;
    let plan_hash = state_string(&state, "plan_hash")?;
    let deadline = Instant::now() + timeout;
    let mut candidate_id = None;
    let mut gate = Value::Null;
    while Instant::now() < deadline {
        if let Ok(candidates) = api.get("/candidates").await
            && let Some(items) = candidates.as_array()
            && let Some(candidate) = items.iter().find(|candidate| {
                candidate.get("attempt_id").and_then(Value::as_str) == Some(attempt_id.as_str())
            })
        {
            let id = state_string(candidate, "id")?;
            if let Ok(payload) = api.get(&format!("/quality/candidates/{id}/gate")).await
                && payload.get("outcome").and_then(Value::as_str) == Some("ACCEPTED")
            {
                candidate_id = Some(id);
                gate = payload;
                break;
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let candidate_id =
        path_id(&candidate_id.ok_or_else(|| "no candidate was produced".to_string())?)?;
    if gate.get("outcome").and_then(Value::as_str) != Some("ACCEPTED") {
        return Err("intake Quality Gate is not ACCEPTED".into());
    }
    let receipts = api
        .get(&format!("/quality/candidates/{candidate_id}/receipts"))
        .await?;
    let receipts = receipts
        .as_array()
        .ok_or_else(|| "receipts are not an array".to_string())?;
    let verifier = receipts
        .iter()
        .find(|r| r.get("role").and_then(Value::as_str) == Some("verifier"))
        .ok_or_else(|| "verifier receipt is missing".to_string())?;
    let reviewer = receipts
        .iter()
        .find(|r| r.get("role").and_then(Value::as_str) == Some("reviewer"))
        .ok_or_else(|| "reviewer receipt is missing".to_string())?;
    if reviewer.get("mechanism").and_then(Value::as_str) != Some("MODEL") {
        return Err("reviewer provenance is not MODEL".into());
    }
    let candidates = api.get("/candidates").await?;
    let candidate = candidates
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|c| c.get("id").and_then(Value::as_str) == Some(candidate_id.as_str()))
        })
        .ok_or_else(|| "candidate disappeared".to_string())?;
    let candidate_commit = state_string(candidate, "commit_sha")?;
    let verifier_commit = state_string(verifier, "commit_sha")?;
    let reviewer_commit = state_string(reviewer, "commit_sha")?;
    if verifier_commit != candidate_commit || reviewer_commit != candidate_commit {
        return Err("independent receipts are not bound to the exact candidate commit".into());
    }
    let diff = api
        .get(&format!(
            "/campaigns/{campaign_id}/candidates/{candidate_id}/diff"
        ))
        .await?;
    if diff.get("changed_paths") != Some(&serde_json::json!(["src/provider.txt"])) {
        return Err("candidate changed paths mismatch".into());
    }
    let campaign = api.get(&format!("/campaigns/{campaign_id}")).await?;
    let task = campaign
        .get("tasks")
        .and_then(Value::as_array)
        .and_then(|tasks| tasks.first())
        .ok_or_else(|| "Campaign has no tasks".to_string())?;
    if task.get("status").and_then(Value::as_str) != Some("SUCCEEDED")
        || task.get("candidate_id").and_then(Value::as_str) != Some(candidate_id.as_str())
        || task.get("candidate_commit").and_then(Value::as_str) != Some(candidate_commit.as_str())
    {
        return Err("Campaign task/candidate binding mismatch".into());
    }
    let projection = api.get(&format!("/intake/requests/{intake_id}")).await?;
    if projection.get("state").and_then(Value::as_str) != Some("COMPLETED")
        || projection.get("gateOutcome").and_then(Value::as_str) != Some("ACCEPTED")
        || projection.get("campaignId").and_then(Value::as_str) != Some(campaign_id.as_str())
        || projection
            .get("plan")
            .and_then(|plan| plan.get("planHash"))
            .and_then(Value::as_str)
            != Some(plan_hash.as_str())
    {
        return Err("intake projection persistence/binding mismatch".into());
    }
    for (key, value) in [
        ("candidate_id", Value::String(candidate_id)),
        ("candidate_commit", Value::String(candidate_commit)),
        ("gate_outcome", Value::String("ACCEPTED".into())),
        ("verifier_candidate_commit", Value::String(verifier_commit)),
        ("reviewer_candidate_commit", Value::String(reviewer_commit)),
        (
            "verifier_receipt_id",
            verifier
                .get("receipt_id")
                .cloned()
                .ok_or_else(|| "verifier receipt id missing".to_string())?,
        ),
        (
            "reviewer_receipt_id",
            reviewer
                .get("receipt_id")
                .cloned()
                .ok_or_else(|| "reviewer receipt id missing".to_string())?,
        ),
        ("candidate_diff", diff),
    ] {
        state_set(&mut state, key, value)?;
    }
    write_json(state_path, &state)?;
    println!("e2e-core: shadow gate DONE");
    Ok(())
}

async fn restart_stage(
    state_path: &Path,
    common: &Common,
    timeout: Duration,
) -> Result<(), String> {
    let mut state = read_json(state_path)?;
    let api = Api::new(common, timeout);
    let project_id = path_id(&state_string(&state, "project_id")?)?;
    let campaign_id = path_id(&state_string(&state, "campaign_id")?)?;
    let candidate_id = path_id(&state_string(&state, "candidate_id")?)?;
    let intake_id = path_id(&state_string(&state, "intake_id")?)?;
    let candidate_commit = state_string(&state, "candidate_commit")?;
    let verifier_receipt = state_string(&state, "verifier_receipt_id")?;
    let reviewer_receipt = state_string(&state, "reviewer_receipt_id")?;
    let projects = api.get("/projects").await?;
    if !projects.as_array().is_some_and(|items| {
        items
            .iter()
            .any(|p| p.get("id").and_then(Value::as_str) == Some(project_id.as_str()))
    }) {
        return Err("project persistence lost the exact project".into());
    }
    let gate = api
        .get(&format!("/quality/candidates/{candidate_id}/gate"))
        .await?;
    if gate.get("outcome").and_then(Value::as_str) != Some("ACCEPTED") {
        return Err("gate persistence lost ACCEPTED".into());
    }
    let projection = api.get(&format!("/intake/requests/{intake_id}")).await?;
    if projection.get("state").and_then(Value::as_str) != Some("COMPLETED")
        || projection.get("gateOutcome").and_then(Value::as_str) != Some("ACCEPTED")
        || projection.get("campaignId").and_then(Value::as_str) != Some(campaign_id.as_str())
    {
        return Err("intake persistence/binding mismatch".into());
    }
    let campaign = api.get(&format!("/campaigns/{campaign_id}")).await?;
    let task = campaign
        .get("tasks")
        .and_then(Value::as_array)
        .and_then(|tasks| tasks.first())
        .ok_or_else(|| "Campaign persistence has no tasks".to_string())?;
    if task.get("candidate_id").and_then(Value::as_str) != Some(candidate_id.as_str())
        || task.get("candidate_commit").and_then(Value::as_str) != Some(candidate_commit.as_str())
    {
        return Err("Campaign candidate persistence mismatch".into());
    }
    let receipts = api
        .get(&format!("/quality/candidates/{candidate_id}/receipts"))
        .await?;
    let receipts = receipts
        .as_array()
        .ok_or_else(|| "receipts are not an array".to_string())?;
    let verifier = receipts
        .iter()
        .find(|r| r.get("receipt_id").and_then(Value::as_str) == Some(verifier_receipt.as_str()));
    let reviewer = receipts
        .iter()
        .find(|r| r.get("receipt_id").and_then(Value::as_str) == Some(reviewer_receipt.as_str()));
    if verifier.and_then(|r| r.get("role")).and_then(Value::as_str) != Some("verifier")
        || reviewer.and_then(|r| r.get("role")).and_then(Value::as_str) != Some("reviewer")
    {
        return Err("receipt persistence mismatch".into());
    }
    state_set(&mut state, "restart_persistence", Value::Bool(true))?;
    write_json(state_path, &state)?;
    println!("e2e-core: shadow restart DONE");
    Ok(())
}

fn prepare_stage(run_dir: &Path, cassette: Option<&str>) -> Result<(), String> {
    let git_dir = run_dir.join("git");
    let model_dir = run_dir.join("model");
    for directory in [
        run_dir.to_path_buf(),
        run_dir.join("artifacts"),
        git_dir.join("source/src"),
        git_dir.join("server"),
        model_dir.clone(),
        run_dir.join("tmp"),
    ] {
        fs::create_dir_all(&directory)
            .map_err(|error| format!("cannot create {}: {error}", directory.display()))?;
    }
    if let Some(path) = cassette {
        fs::copy(path, model_dir.join("cassette.json"))
            .map_err(|error| format!("cannot copy cassette: {error}"))?;
    }
    let source = git_dir.join("source");
    if !source.join(".git").exists() {
        git(&source, &["init", "-q"])?;
        git(&source, &["config", "user.name", "Compose E2E"])?;
        git(
            &source,
            &["config", "user.email", "compose-e2e@example.invalid"],
        )?;
        fs::write(source.join("src/seed.txt"), "seed\n")
            .map_err(|error| format!("cannot seed Git fixture: {error}"))?;
        git(&source, &["add", "src/seed.txt"])?;
        git(&source, &["commit", "-qm", "seed"])?;
    }
    let server = git_dir.join("server");
    let repository = server.join("repo.git");
    if !repository.exists() {
        git(
            &server,
            &[
                "clone",
                "-q",
                "--bare",
                source.to_string_lossy().as_ref(),
                "repo.git",
            ],
        )?;
        git(&repository, &["update-server-info"])?;
    }
    let state_path = run_dir.join("state.json");
    let mut state = if state_path.exists() {
        read_json(&state_path)?
    } else {
        serde_json::json!({
            "schema": "factory-e2e-state-v1",
            "createdAt": timestamp()
        })
    };
    if let Some(object) = state.as_object_mut() {
        object.insert(
            "git_server".into(),
            Value::String(repository.to_string_lossy().into_owned()),
        );
        object.insert(
            "model_dir".into(),
            Value::String(model_dir.to_string_lossy().into_owned()),
        );
        object.insert(
            "run_dir".into(),
            Value::String(run_dir.to_string_lossy().into_owned()),
        );
        object.insert("updatedAt".into(), Value::Number(timestamp().into()));
    }
    write_json(&state_path, &state)?;
    println!("e2e-core: PASS prepare");
    Ok(())
}

fn summary_stage(state_path: &Path, artifacts: &Path) -> Result<(), String> {
    let mut state = read_json(state_path)?;
    let required = [
        "project_id",
        "campaign_id",
        "candidate_id",
        "candidate_commit",
        "intake_id",
        "plan_hash",
        "profile_revision_id",
        "verifier_receipt_id",
        "reviewer_receipt_id",
        "gate_outcome",
    ];
    for key in required {
        if state.get(key).is_none_or(|value| value.is_null()) {
            return Err(format!("resume state is incomplete; missing {key}"));
        }
    }
    let clean = state.get("dirty") == Some(&Value::Bool(false));
    let candidate = state
        .get("candidate_commit")
        .and_then(Value::as_str)
        .filter(|value| value.len() == 40 && value.chars().all(|c| c.is_ascii_hexdigit()));
    let accepted = state.get("gate_outcome").and_then(Value::as_str) == Some("ACCEPTED");
    let receipts_bound = candidate.is_some_and(|candidate| {
        state
            .get("verifier_receipt_id")
            .and_then(Value::as_str)
            .is_some_and(|v| !v.is_empty())
            && state
                .get("reviewer_receipt_id")
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
            && state
                .get("verifier_candidate_commit")
                .and_then(Value::as_str)
                == Some(candidate)
            && state
                .get("reviewer_candidate_commit")
                .and_then(Value::as_str)
                == Some(candidate)
    });
    let paid_ok = state.get("paid_inference") == Some(&Value::Bool(false));
    // This Rust summary is a shadow/diagnostic projection. It never grants
    // Quality Gate acceptance from editable local state; Python remains the
    // canonical summary authority until an atomic cutover verifies Core receipts.
    let status = "PARTIAL";
    let summary = serde_json::json!({
        "status": status,
        "acceptance": "DIAGNOSTIC_ONLY_NOT_QUALITY_GATE",
        "observedGateAccepted": accepted,
        "receiptsBoundInState": receipts_bound,
        "paidInferenceObserved": paid_ok,
        "diagnosticOnly": !clean,
        "project_id": state.get("project_id"),
        "action_id": state.get("action_id"),
        "intake_request_id": state.get("intake_id"),
        "intake_campaign_id": state.get("campaign_id"),
        "intake_attempt_id": state.get("attempt_id"),
        "intake_candidate_id": state.get("candidate_id"),
        "intake_candidate_commit": state.get("candidate_commit"),
        "intake_plan_hash": state.get("plan_hash"),
        "intake_profile_revision_id": state.get("profile_revision_id"),
        "intake_verifier_receipt_id": state.get("verifier_receipt_id"),
        "intake_reviewer_receipt_id": state.get("reviewer_receipt_id"),
        "gate": state.get("gate_outcome"),
        "model_mechanism": state.get("model_mechanism").cloned().unwrap_or_else(|| Value::String("NOT_RECORDED".into())),
        "restart_persistence": state.get("restart_persistence").cloned().unwrap_or(Value::Bool(false)),
        "browser": state.get("browser_office").cloned().unwrap_or_else(|| Value::String("NOT_RUN".into())),
        "paid_inference": state.get("paid_inference").cloned().unwrap_or_else(|| Value::String("NOT_RECORDED".into()))
    });
    fs::create_dir_all(artifacts)
        .map_err(|error| format!("cannot create artifacts directory: {error}"))?;
    write_json(&artifacts.join("summary.json"), &summary)?;
    if let Some(object) = state.as_object_mut() {
        object.insert("summary".into(), summary);
    }
    write_json(state_path, &state)?;
    println!("e2e-core: summary status={status} diagnostic-only");
    Ok(())
}

fn git(cwd: &Path, arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(cwd)
        .output()
        .map_err(|error| format!("git {:?} failed: {error}", arguments))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git {:?} failed: {}",
            arguments,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&raw)
        .map_err(|error| format!("invalid JSON in {}: {error}", path.display()))
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let encoded = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("cannot encode {}: {error}", path.display()))?;
    fs::write(path, encoded).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn validate_cassette_file(path: &str) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("cannot stat cassette: {error}"))?;
    if metadata.len() > MAX_CASSETTE_BYTES {
        return Err(format!(
            "cassette exceeds {MAX_CASSETTE_BYTES} bytes: {}",
            metadata.len()
        ));
    }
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
    reject_ambiguous_numbers(payload)?;
    for (position, turn) in turns.iter().enumerate() {
        let turn = turn
            .as_object()
            .ok_or_else(|| format!("turn {position} must be an object"))?;
        if serde_json::to_vec(&Value::Object(turn.clone()))
            .map_or(true, |encoded| encoded.len() > MAX_TURN_BYTES)
        {
            return Err(format!("turn {position} exceeds {MAX_TURN_BYTES} bytes"));
        }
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
    let mut encoded = String::new();
    write_python_json(request, &mut encoded)?;
    let mut digest = Sha256::new();
    digest.update(encoded.as_bytes());
    Ok(format!("{:x}", digest.finalize()))
}

fn write_python_json(value: &Value, output: &mut String) -> Result<(), String> {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => write_python_number(value, output),
        Value::String(value) => write_python_string(value, output),
        Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_python_json(item, output)?;
            }
            output.push(']');
        }
        Value::Object(map) => {
            output.push('{');
            let mut keys = map.keys().collect::<Vec<_>>();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_python_string(key, output);
                output.push(':');
                let value = map
                    .get(key)
                    .ok_or_else(|| format!("cannot read JSON key {key:?}"))?;
                write_python_json(value, output)?;
            }
            output.push('}');
        }
    }
    Ok(())
}

fn write_python_number(value: &serde_json::Number, output: &mut String) {
    if let Some(integer) = value.as_i64() {
        output.push_str(&integer.to_string());
    } else if let Some(integer) = value.as_u64() {
        output.push_str(&integer.to_string());
    } else if let Some(float) = value.as_f64() {
        output.push_str(&python_float(float));
    } else {
        output.push_str(&value.to_string());
    }
}

fn python_float(value: f64) -> String {
    let absolute = value.abs();
    let mut encoded = if absolute != 0.0 && !(1e-4..1e16).contains(&absolute) {
        format!("{value:e}")
    } else {
        format!("{value}")
    };
    if let Some((mantissa, exponent)) = encoded.split_once('e') {
        let exponent = exponent.parse::<i32>().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        encoded = format!("{mantissa}e{sign}{:02}", exponent.abs());
    } else if !encoded.contains('.') {
        encoded.push_str(".0");
    }
    encoded
}

fn write_python_string(value: &str, output: &mut String) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{08}' => output.push_str("\\b"),
            '\u{0c}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character < ' ' => {
                output.push_str(&format!("\\u{:04x}", character as u32));
            }
            character if character.is_ascii() && character != '\u{7f}' => {
                output.push(character);
            }
            character => {
                let code = character as u32;
                if code <= 0xffff {
                    output.push_str(&format!("\\u{code:04x}"));
                } else {
                    let adjusted = code - 0x10000;
                    let high = 0xd800 + (adjusted >> 10);
                    let low = 0xdc00 + (adjusted & 0x3ff);
                    output.push_str(&format!("\\u{high:04x}\\u{low:04x}"));
                }
            }
        }
    }
    output.push('"');
}

fn reject_ambiguous_numbers(value: &Value) -> Result<(), String> {
    match value {
        Value::Number(number) => {
            if let Some(float) = number.as_f64()
                && float.is_finite()
                && float.fract() == 0.0
                && float.abs() >= 1e16
            {
                return Err(
                    "cassette has an ambiguous large numeric literal; encode it as a string".into(),
                );
            }
        }
        Value::Array(items) => {
            for item in items {
                reject_ambiguous_numbers(item)?;
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                reject_ambiguous_numbers(item)?;
            }
        }
        _ => {}
    }
    Ok(())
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
        let mut wrong_digest = valid.clone();
        wrong_digest["turns"][0]["requestSha256"] = serde_json::json!("0".repeat(64));
        assert!(validate_cassette(&wrong_digest).is_err());
        let mut bad_tool = valid.clone();
        bad_tool["turns"][0]["toolCalls"] = serde_json::json!([{"id": "missing-name"}]);
        assert!(validate_cassette(&bad_tool).is_err());
        let mut bad_schema = valid.clone();
        bad_schema["schema"] = serde_json::json!("wrong");
        assert!(validate_cassette(&bad_schema).is_err());
        let mut bad_index = valid.clone();
        bad_index["turns"][0]["index"] = serde_json::json!(2);
        assert!(validate_cassette(&bad_index).is_err());
        let mut missing_response = valid.clone();
        missing_response["turns"][0]
            .as_object_mut()
            .unwrap()
            .remove("response");
        assert!(validate_cassette(&missing_response).is_err());
    }

    #[test]
    fn canonical_hash_matches_python_for_float_exponents() {
        let request = serde_json::json!({"big": 1e20, "small": 1e-7, "x": 1.0, "n": 3});
        assert_eq!(
            canonical_request_sha256(&request).unwrap(),
            "6e5af7e14e1c7c37582682290fe092864d3b97f682cdb113233590cdf139d285"
        );
    }

    #[test]
    fn canonical_hash_matches_python_for_non_ascii_and_escapes() {
        let request = serde_json::json!({
            "prompt": "café",
            "nested": {"é": "café"},
            "emoji": "😀",
            "newline": "a\nb"
        });
        assert_eq!(
            canonical_request_sha256(&request).unwrap(),
            "939176089dd609646de3db703c7bb0b3ef0a50a4bfd75ea73238dbf5e088ad43"
        );
    }

    #[test]
    fn summary_is_diagnostic_only_and_handles_missing_dirty() {
        let root = env::temp_dir().join(format!("factory-e2e-summary-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let state_path = root.join("state.json");
        let state = serde_json::json!({
            "project_id": "p", "campaign_id": "c", "candidate_id": "cand",
            "candidate_commit": "a".repeat(40), "intake_id": "i", "plan_hash": "h",
            "profile_revision_id": "r", "verifier_receipt_id": "v",
            "reviewer_receipt_id": "rev", "verifier_candidate_commit": "a".repeat(40),
            "reviewer_candidate_commit": "a".repeat(40), "gate_outcome": "ACCEPTED",
            "paid_inference": false, "restart_persistence": true, "dirty": false
        });
        write_json(&state_path, &state).unwrap();
        summary_stage(&state_path, &root.join("artifacts")).unwrap();
        let summary = read_json(&root.join("artifacts/summary.json")).unwrap();
        assert_eq!(summary["status"].as_str(), Some("PARTIAL"));
        assert_eq!(
            summary["acceptance"].as_str(),
            Some("DIAGNOSTIC_ONLY_NOT_QUALITY_GATE")
        );
        assert_eq!(summary["paid_inference"].as_bool(), Some(false));

        let mut missing_dirty = state;
        missing_dirty.as_object_mut().unwrap().remove("dirty");
        write_json(&state_path, &missing_dirty).unwrap();
        summary_stage(&state_path, &root.join("artifacts-missing-dirty")).unwrap();
        let summary = read_json(&root.join("artifacts-missing-dirty/summary.json")).unwrap();
        assert_eq!(summary["status"].as_str(), Some("PARTIAL"));
        assert_eq!(summary["diagnosticOnly"].as_bool(), Some(true));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn identifiers_and_api_errors_are_bounded_and_typed() {
        assert!(safe_identifier("550e8400-e29b-41d4-a716-446655440000"));
        assert!(safe_identifier("project_1"));
        assert!(!safe_identifier("../../etc/passwd"));
        assert!(!safe_identifier("project/1"));
        assert_eq!(
            api_error_message(
                401,
                "/projects",
                br#"{"code":"UNAUTHORIZED","error":"secret"}"#
            ),
            "HTTP /projects returned 401 code=UNAUTHORIZED"
        );
    }

    #[test]
    fn rejects_unknown_flags_and_invalid_timeouts() {
        assert!(
            reject_unknown_flags(
                &[
                    "--url".into(),
                    "http://core-control:8765".into(),
                    "--bearer".into()
                ],
                &["--url"]
            )
            .is_err()
        );
        assert!(timeout_secs(&["--timeout-secs".into(), "0".into()], 60).is_err());
        assert!(timeout_secs(&["--timeout-secs".into(), "3601".into()], 60).is_err());
        assert_eq!(
            timeout_secs(&["--timeout-secs".into(), "60".into()], 60).unwrap(),
            60
        );
    }

    fn mock_server(response: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(&response);
            }
        });
        (format!("http://{address}"), handle)
    }

    fn mock_server_capture(
        response: Vec<u8>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<String>>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let observed = captured.clone();
        let handle = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let read = stream.read(&mut request).unwrap_or(0);
                *observed.lock().unwrap() = String::from_utf8_lossy(&request[..read]).into_owned();
                let _ = stream.write_all(&response);
            }
        });
        (format!("http://{address}"), captured, handle)
    }

    #[tokio::test]
    async fn mock_http_success_and_authorization_header() {
        let body = br#"{"ok":true}"#;
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        let (url, captured, server) = mock_server_capture(response);
        let api = Api::new(
            &Common {
                url,
                bearer: Some("top-secret".into()),
            },
            Duration::from_secs(2),
        );
        assert_eq!(api.get("/x").await.unwrap()["ok"].as_bool(), Some(true));
        let request = captured.lock().unwrap().to_lowercase();
        assert!(request.contains("authorization: bearer top-secret"));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn mock_http_chunked_response_is_bounded() {
        let chunk = "x".repeat(MAX_RESPONSE_BYTES + 1);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
            chunk.len(),
            chunk
        )
        .into_bytes();
        let (url, server) = mock_server(response);
        let api = Api::new(&Common { url, bearer: None }, Duration::from_secs(2));
        let error = api.get("/x").await.unwrap_err();
        assert!(error.contains("exceeds"));
        server.join().unwrap();
    }

    #[derive(Debug, Clone)]
    struct CapturedRequest {
        method: String,
        path: String,
        headers: String,
        body: String,
    }

    fn read_http_request(stream: &mut std::net::TcpStream) -> Option<CapturedRequest> {
        use std::io::Read;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let read = stream.read(&mut buffer).ok()?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..read]);
            if bytes.len() > 2 * 1024 * 1024 {
                return None;
            }
            if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let header_text = String::from_utf8_lossy(&bytes[..header_end]).to_string();
                let content_length = header_text
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if bytes.len() >= header_end + 4 + content_length {
                    break;
                }
            }
        }
        let header_end = bytes.windows(4).position(|window| window == b"\r\n\r\n")?;
        let headers = String::from_utf8_lossy(&bytes[..header_end]).to_string();
        let body = String::from_utf8_lossy(&bytes[header_end + 4..]).to_string();
        let mut first = headers.lines().next()?.split_whitespace();
        Some(CapturedRequest {
            method: first.next()?.to_string(),
            path: first.next()?.to_string(),
            headers: headers.to_ascii_lowercase(),
            body,
        })
    }

    fn route_server<F>(
        count: usize,
        route: F,
    ) -> (
        String,
        std::sync::mpsc::Receiver<Vec<CapturedRequest>>,
        std::thread::JoinHandle<()>,
    )
    where
        F: Fn(&CapturedRequest) -> (u16, &'static str) + Send + 'static,
    {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            use std::io::Write;
            let mut captures = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(5);
            while captures.len() < count && Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        if let Some(request) = read_http_request(&mut stream) {
                            let (status, body) = route(&request);
                            let reason = match status {
                                200 => "OK",
                                401 => "Unauthorized",
                                500 => "Internal Server Error",
                                _ => "Error",
                            };
                            let _ = write!(
                                stream,
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            captures.push(request);
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            let _ = sender.send(captures);
        });
        (format!("http://{address}"), receiver, handle)
    }

    fn import_state_path(label: &str) -> (PathBuf, PathBuf, Vec<u8>) {
        let root =
            env::temp_dir().join(format!("factory-e2e-import-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let state_path = root.join("state.json");
        let initial = br#"{"schema":"factory-e2e-state-v1"}"#.to_vec();
        fs::write(&state_path, &initial).unwrap();
        (root, state_path, initial)
    }

    #[tokio::test]
    async fn mock_http_import_uses_discriminating_responses_and_writes_put_state() {
        let (root, state_path, _) = import_state_path("positive");
        let (url, captured, server) = route_server(3, |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/projects") => (200, r#"{"id":"550e8400-e29b-41d4-a716-446655440000"}"#),
                ("GET", path) if path.ends_with("/config") => (
                    200,
                    r#"{"revision":7,"configHash":"old-hash","baseCommit":"old-base"}"#,
                ),
                ("PUT", path) if path.ends_with("/config") => {
                    (200, r#"{"configHash":"new-hash","baseCommit":"new-base"}"#)
                }
                _ => (500, r#"{"code":"UNEXPECTED_REQUEST"}"#),
            }
        });
        let common = Common {
            url,
            bearer: Some("test-token".into()),
        };
        import_stage(&state_path, &common, Duration::from_secs(2))
            .await
            .unwrap();
        let requests = captured
            .recv_timeout(Duration::from_secs(6))
            .expect("mock server captures");
        server.join().unwrap();
        assert_eq!(
            requests
                .iter()
                .map(|request| request.method.as_str())
                .collect::<Vec<_>>(),
            vec!["POST", "GET", "PUT"]
        );
        assert_eq!(requests[0].path, "/projects");
        assert!(requests[1].path.ends_with("/config"));
        assert!(requests[2].path.ends_with("/config"));
        assert!(requests[0].body.contains("git-fixture:8080/repo.git"));
        assert!(requests[0].body.contains("e2e-project"));
        assert!(requests[2].body.contains("\"expectedRevision\":7"));
        assert!(requests[2].body.contains("\"allowedPaths\":[\"src\"]"));
        for request in &requests {
            assert!(request.headers.contains("authorization: bearer test-token"));
        }
        let state = read_json(&state_path).unwrap();
        assert_eq!(
            state["project_id"].as_str(),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(state["project_config_hash"].as_str(), Some("new-hash"));
        assert_eq!(state["project_base_commit"].as_str(), Some("new-base"));
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn mock_http_import_put_failure_leaves_state_bytes_unchanged() {
        let (root, state_path, initial) = import_state_path("negative");
        let (url, captured, server) = route_server(3, |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/projects") => (200, r#"{"id":"550e8400-e29b-41d4-a716-446655440000"}"#),
                ("GET", path) if path.ends_with("/config") => (
                    200,
                    r#"{"revision":7,"configHash":"old-hash","baseCommit":"old-base"}"#,
                ),
                ("PUT", path) if path.ends_with("/config") => (500, r#"{"code":"PUT_FAILED"}"#),
                _ => (500, r#"{"code":"UNEXPECTED_REQUEST"}"#),
            }
        });
        let common = Common {
            url,
            bearer: Some("test-token".into()),
        };
        let error = import_stage(&state_path, &common, Duration::from_secs(2))
            .await
            .unwrap_err();
        assert!(error.contains("code=PUT_FAILED"));
        let requests = captured
            .recv_timeout(Duration::from_secs(6))
            .expect("mock server captures");
        server.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests.last().unwrap().method, "PUT");
        assert_eq!(fs::read(&state_path).unwrap(), initial);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn mock_http_401_is_code_only_and_never_echoes_raw_body() {
        let body = br#"{"code":"UNAUTHORIZED","error":"secret body"}"#;
        let mut response = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        let (url, server) = mock_server(response);
        let api = Api::new(
            &Common {
                url: url.clone(),
                bearer: None,
            },
            Duration::from_secs(2),
        );
        let error = api.get("/x").await.unwrap_err();
        assert!(error.contains("401 code=UNAUTHORIZED"));
        assert!(!error.contains("secret body"));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn mock_http_oversized_response_is_rejected_before_parse() {
        let body = vec![b'x'; MAX_RESPONSE_BYTES + 1];
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(&body);
        let (url, server) = mock_server(response);
        let api = Api::new(&Common { url, bearer: None }, Duration::from_secs(2));
        let error = api.get("/x").await.unwrap_err();
        assert!(error.contains("exceeds"));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn mutating_request_without_token_fails_before_network() {
        let api = Api::new(
            &Common {
                url: "http://127.0.0.1:9".into(),
                bearer: None,
            },
            Duration::from_secs(1),
        );
        let error = api
            .post("/projects", serde_json::json!({"x": 1}))
            .await
            .unwrap_err();
        assert!(error.contains("before network"));
    }

    #[tokio::test]
    async fn mock_http_redirect_is_not_followed() {
        let response = b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        let (url, server) = mock_server(response);
        let api = Api::new(&Common { url, bearer: None }, Duration::from_secs(2));
        let error = api.get("/x").await.unwrap_err();
        assert!(error.contains("302"));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn mock_http_timeout_is_reported() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                std::thread::sleep(Duration::from_millis(200));
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                );
            }
        });
        let api = Api::new(
            &Common {
                url: format!("http://{address}"),
                bearer: None,
            },
            Duration::from_millis(20),
        );
        let error = api.get("/x").await.unwrap_err();
        assert!(error.contains("TIMEOUT"));
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn bootstrap_code_channel_rejects_symlink_mode_and_outside_paths() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = env::temp_dir().join(format!("factory-bootstrap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("run.json"),
            "project=factory-e2e-test\nport=19091\n",
        )
        .unwrap();
        let state = root.join("state.json");
        fs::write(&state, "{}").unwrap();
        let code_path = root.join("bootstrap-code");
        fs::write(&code_path, "ABC123").unwrap();
        fs::set_permissions(&code_path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_bootstrap_code(&state, &code_path).unwrap().0, "ABC123");

        fs::set_permissions(&code_path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_bootstrap_code(&state, &code_path).is_err());

        let outside = root.join("outside-code");
        fs::write(&outside, "OUTSIDE").unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read_bootstrap_code(&state, &outside).is_err());

        fs::remove_file(&code_path).unwrap();
        symlink(&outside, &code_path).unwrap();
        assert!(read_bootstrap_code(&state, &code_path).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn bootstrap_code_unlink_is_inode_bound() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = env::temp_dir().join(format!("factory-bootstrap-unlink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("run.json"),
            "project=factory-e2e-test\nport=19091\n",
        )
        .unwrap();
        let state = root.join("state.json");
        fs::write(&state, "{}").unwrap();
        let code_path = root.join("bootstrap-code");
        let victim = root.join("victim");
        fs::write(&code_path, "ABC123").unwrap();
        fs::write(&victim, "KEEP").unwrap();
        fs::set_permissions(&code_path, fs::Permissions::from_mode(0o600)).unwrap();
        let (_, opened) = read_bootstrap_code(&state, &code_path).unwrap();
        fs::remove_file(&code_path).unwrap();
        symlink(&victim, &code_path).unwrap();
        assert!(remove_bootstrap_code(&state, &code_path, &opened).is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "KEEP");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn delegate_expiry_is_rfc3339_with_microseconds() {
        let expires = delegate_expiry();
        let parsed = chrono::DateTime::parse_from_rfc3339(&expires).unwrap();
        assert!(parsed.with_timezone(&Utc) > Utc::now());
        assert!(expires.ends_with('Z'));
        assert!(expires.contains('.'));
    }

    #[test]
    fn endpoint_allowlist_and_no_redirects() {
        let args = vec!["--url".into(), "http://evil.example/".into()];
        assert!(parse_common(&args).is_err());
        let args = vec!["--url".into(), "http://core-control:8765/".into()];
        assert!(parse_common(&args).is_ok());
    }

    #[tokio::test]
    async fn mock_http_gate_binds_receipt_commit_and_summary_reports_it() {
        const CANDIDATE: &str = "11111111-1111-4111-8111-111111111111";
        const CAMPAIGN: &str = "22222222-2222-4222-8222-222222222222";
        const INTAKE: &str = "33333333-3333-4333-8333-333333333333";
        const ATTEMPT: &str = "44444444-4444-4444-8444-444444444444";
        const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let root = env::temp_dir().join(format!("factory-e2e-gate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("artifacts")).unwrap();
        let state_path = root.join("state.json");
        write_json(
            &state_path,
            &serde_json::json!({
                "attempt_id": ATTEMPT,
                "intake_id": INTAKE,
                "campaign_id": CAMPAIGN,
                "plan_hash": "plan-hash",
                "profile_revision_id": "profile-revision-1",
                "project_id": CANDIDATE,
                "paid_inference": false,
                "dirty": false
            }),
        )
        .unwrap();
        let (url, captured, server) = route_server(7, |request| {
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/candidates") => (
                    200,
                    r#"[{"id":"11111111-1111-4111-8111-111111111111","attempt_id":"44444444-4444-4444-8444-444444444444","commit_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]"#,
                ),
                ("GET", "/quality/candidates/11111111-1111-4111-8111-111111111111/gate") => {
                    (200, r#"{"outcome":"ACCEPTED"}"#)
                }
                ("GET", "/quality/candidates/11111111-1111-4111-8111-111111111111/receipts") => (
                    200,
                    r#"[{"receipt_id":"verifier-receipt","role":"verifier","mechanism":"MODEL","commit_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","tree_sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"},{"receipt_id":"reviewer-receipt","role":"reviewer","mechanism":"MODEL","commit_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","tree_sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}]"#,
                ),
                (
                    "GET",
                    "/campaigns/22222222-2222-4222-8222-222222222222/candidates/11111111-1111-4111-8111-111111111111/diff",
                ) => (200, r#"{"changed_paths":["src/provider.txt"]}"#),
                ("GET", "/campaigns/22222222-2222-4222-8222-222222222222") => (
                    200,
                    r#"{"tasks":[{"status":"SUCCEEDED","candidate_id":"11111111-1111-4111-8111-111111111111","candidate_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#,
                ),
                ("GET", "/intake/requests/33333333-3333-4333-8333-333333333333") => (
                    200,
                    r#"{"state":"COMPLETED","gateOutcome":"ACCEPTED","campaignId":"22222222-2222-4222-8222-222222222222","plan":{"planHash":"plan-hash"}}"#,
                ),
                _ => (500, r#"{"code":"UNEXPECTED_REQUEST"}"#),
            }
        });
        let common = Common { url, bearer: None };
        gate_stage(&state_path, &common, Duration::from_secs(2))
            .await
            .unwrap();
        let requests = captured
            .recv_timeout(Duration::from_secs(6))
            .expect("mock server captures");
        server.join().unwrap();
        assert_eq!(requests.len(), 7);
        assert_eq!(
            requests
                .iter()
                .filter(|request| request.path.ends_with("/receipts"))
                .count(),
            1
        );
        let state = read_json(&state_path).unwrap();
        assert_eq!(state["verifier_candidate_commit"].as_str(), Some(COMMIT));
        assert_eq!(state["reviewer_candidate_commit"].as_str(), Some(COMMIT));
        summary_stage(&state_path, &root.join("artifacts")).unwrap();
        let summary = read_json(&root.join("artifacts/summary.json")).unwrap();
        assert_eq!(summary["receiptsBoundInState"].as_bool(), Some(true));
        assert_eq!(summary["status"].as_str(), Some("PARTIAL"));
        let _ = fs::remove_dir_all(root);
    }
}
