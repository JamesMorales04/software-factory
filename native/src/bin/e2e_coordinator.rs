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
        let response = request
            .send()
            .await
            .map_err(|error| format!("HTTP {path} failed: {error}"))?;
        let status = response.status();
        let bytes = read_bounded_response(response, path).await?;
        if !status.is_success() {
            return Err(api_error_message(status.as_u16(), path, &bytes));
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
            let mut last_error = None;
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
  factory-e2e-core summary --state FILE --artifacts DIR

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
        fs::create_dir_all(directory)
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
        if !state.get(key).is_some_and(|value| !value.is_null()) {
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
        if serde_json::to_vec(Value::Object(turn.clone()))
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
    let mut encoded = if absolute != 0.0 && (absolute < 1e-4 || absolute >= 1e16) {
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

    #[test]
    fn endpoint_allowlist_and_no_redirects() {
        let args = vec!["--url".into(), "http://evil.example/".into()];
        assert!(parse_common(&args).is_err());
        let args = vec!["--url".into(), "http://core-control:8765/".into()];
        assert!(parse_common(&args).is_ok());
    }
}
