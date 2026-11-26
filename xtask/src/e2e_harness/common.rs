//! Shared host-side primitives for the Rust E2E harness.
//!
//! This module is development/test infrastructure. It mirrors the canonical
//! Python helpers in `scripts/e2e/common.py` where parity is required, but it
//! never becomes a product runtime dependency and never grants authority.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{Local, SecondsFormat, Utc};
use regex::Regex;
use serde_json::{Map, Value};

pub const RUN_SCHEMA: &str = "factory-e2e-run-v1";
pub const STATE_SCHEMA: &str = "factory-e2e-state-v1";
pub const DEFAULT_RUN_ROOT: &str = "/var/tmp/factory-e2e";
pub const DEFAULT_OPERATION_TIMEOUT_SECS: u64 = 120;
pub const DEFAULT_READINESS_TIMEOUT_SECS: u64 = 300;
pub const MAX_JSON_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_RUN_MARKER_BYTES: u64 = 64 * 1024;
pub const MAX_CAPTURE_BYTES: u64 = 16 * 1024 * 1024;

pub type Result<T> = std::result::Result<T, String>;

pub fn now_utc() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Micros, true)
}

pub fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

pub fn log(message: &str) {
    eprintln!("[{}] {message}", Local::now().format("%H:%M:%S"));
}

pub fn ensure_dir(path: &Path) -> Result<PathBuf> {
    fs::create_dir_all(path)
        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    Ok(path.to_path_buf())
}

pub fn set_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .map_err(|error| format!("cannot chmod {}: {error}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

pub fn read_json(path: &Path) -> Result<Value> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("required JSON file is missing: {error}"))?;
    if metadata.len() > MAX_JSON_BYTES {
        return Err(format!(
            "JSON file {} exceeds {MAX_JSON_BYTES} bytes",
            path.display()
        ));
    }
    let raw = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&raw)
        .map_err(|error| format!("invalid JSON in {}: {error}", path.display()))
}

pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    write_json_mode(path, value, 0o600)
}

pub fn write_json_mode(path: &Path, value: &Value, mode: u32) -> Result<()> {
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    let encoded = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("cannot encode {}: {error}", path.display()))?;
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
    ));
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    let mut file = options
        .open(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    file.write_all(&encoded)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    set_mode(&temporary, mode)?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("cannot replace {}: {error}", path.display()))
}

pub fn tail(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_string();
    }
    let mut start = value.len() - limit;
    while !value.is_char_boundary(start) {
        start += 1;
    }
    value[start..].to_string()
}

pub fn strip_control_characters(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(
            text.chars()
                .filter(|character| *character == '\n' || *character == '\t' || *character >= ' ')
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(strip_control_characters).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), strip_control_characters(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn redact_text(value: &str) -> String {
    let assignment = Regex::new(
        r"(?i)(authorization|cookie|password|passwd|secret|token|api[_-]?key)\s*[:=]\s*\S+",
    )
    .expect("static redaction regex");
    let bearer = Regex::new(r"(?i)\bbearer\s+\S+").expect("static bearer redaction regex");
    // Redact the bearer value before the key=value pass: otherwise
    // `Authorization: Bearer <secret>` would only redact the word `Bearer` and
    // leave the actual token behind.
    let redacted = bearer.replace_all(value, "Bearer [REDACTED]");
    assignment
        .replace_all(&redacted, "$1=[REDACTED]")
        .to_string()
}

pub fn redact_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(redact_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(redact_value).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), redact_value(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn free_port() -> Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| format!("cannot allocate a free port: {error}"))?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| format!("cannot read the allocated port: {error}"))
}

pub fn port_is_free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

pub fn project_name(value: &str) -> Result<String> {
    let normalized = value.trim();
    if normalized.is_empty() || normalized == "software-factory" || !normalized.contains("e2e") {
        return Err(format!(
            "the Compose project must be dedicated, non-empty, contain 'e2e' and must not be \
             'software-factory': {value:?}"
        ));
    }
    if !normalized
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-_".contains(character))
    {
        return Err(format!(
            "the Compose project contains invalid characters: {value:?}"
        ));
    }
    let lower = normalized.to_ascii_lowercase();
    if (lower.starts_with("software-factory-") || lower.starts_with("software-factory_"))
        && !lower.contains("e2e")
    {
        return Err(format!(
            "refusing a product-like project without the dedicated e2e marker: {value:?}"
        ));
    }
    if lower.contains("-uat") || lower.contains("_uat") || lower == "uat" {
        return Err(format!(
            "refusing a UAT project in the E2E harness: {value:?}"
        ));
    }
    Ok(normalized.to_string())
}

pub fn validate_recovery_project(value: &str) -> Result<String> {
    let normalized = value.trim();
    if normalized.is_empty() {
        return Err("the recovery project must not be empty".into());
    }
    let lower = normalized.to_ascii_lowercase();
    if lower == "software-factory"
        || lower.starts_with("software-factory-")
        || lower.starts_with("software-factory_")
    {
        return Err("refusing to provision the installed product project".into());
    }
    if lower.contains("uat") {
        return Err("refusing a UAT project for the recovery provisioner".into());
    }
    if !lower.contains("recovery") && !lower.contains("e2e") {
        return Err("the project must contain 'recovery' or 'e2e'".into());
    }
    if normalized.len() > 63
        || !normalized.is_ascii()
        || !normalized
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        || normalized.starts_with('-')
        || normalized.ends_with('-')
        || normalized.contains("..")
    {
        return Err(format!(
            "the recovery project must be a bounded ASCII name using only alphanumerics, '-' and '_': {value:?}"
        ));
    }
    Ok(normalized.to_string())
}

pub fn git_output(root: &Path, arguments: &[&str]) -> String {
    match Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
    {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }
        _ => "unknown".to_string(),
    }
}

pub fn git_status(root: &Path) -> Result<String> {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("git status failed: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git status failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn git_head(root: &Path) -> Result<String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("git rev-parse failed: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git rev-parse failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn git_tree(root: &Path) -> Result<String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD^{tree}"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("git rev-parse tree failed: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git rev-parse tree failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn file_sha256(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut file =
        File::open(path).map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[derive(Debug, Clone)]
pub struct Config {
    pub root: PathBuf,
    pub run_id: String,
    pub run_dir: PathBuf,
    pub artifacts_dir: PathBuf,
    pub snapshot_dir: PathBuf,
    pub project: String,
    pub port: u16,
    pub provider: String,
    pub github: String,
    pub browser: String,
    pub scenario: String,
    pub from_stage: String,
    pub to_stage: String,
    pub keep: bool,
    pub keep_snapshots: bool,
    pub allow_credential_restore: bool,
    pub allow_credential_snapshot: bool,
    pub no_build: bool,
    pub operation_timeout: Duration,
    pub readiness_timeout: Option<Duration>,
    pub run_timeout: Option<Duration>,
}

impl Config {
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn git_dir(&self) -> PathBuf {
        self.run_dir.join("git")
    }

    pub fn model_dir(&self) -> PathBuf {
        self.run_dir.join("model")
    }

    pub fn cookie_jar(&self) -> PathBuf {
        self.run_dir.join("cookies.txt")
    }

    pub fn state_path(&self) -> PathBuf {
        self.run_dir.join("state.json")
    }

    pub fn run_marker_path(&self) -> PathBuf {
        self.run_dir.join("run.json")
    }

    pub fn environment(&self) -> BTreeMap<String, String> {
        let mut environment = std::env::vars().collect::<BTreeMap<_, _>>();
        sanitize_podman_environment(&mut environment);
        sanitize_secret_environment(&mut environment);
        if let Ok(provider) = std::env::var("PODMAN_COMPOSE_PROVIDER") {
            environment.insert("PODMAN_COMPOSE_PROVIDER".into(), provider);
        } else {
            environment.insert(
                "PODMAN_COMPOSE_PROVIDER".into(),
                "/usr/bin/podman-compose".into(),
            );
        }
        environment.insert("COMPOSE_PROJECT_NAME".into(), self.project.clone());
        environment.insert("FACTORY_PORT".into(), self.port.to_string());
        environment.insert(
            "FACTORY_E2E_RUN_DIR".into(),
            self.run_dir.to_string_lossy().into_owned(),
        );
        environment.insert(
            "FACTORY_E2E_GIT_DIR".into(),
            self.git_dir().join("server").to_string_lossy().into_owned(),
        );
        environment.insert(
            "FACTORY_E2E_MODEL_DIR".into(),
            self.model_dir().to_string_lossy().into_owned(),
        );
        environment.insert("FACTORY_PROVIDER_KIND".into(), "fixture".into());
        environment.insert(
            "TMPDIR".into(),
            self.run_dir.join("tmp").to_string_lossy().into_owned(),
        );
        // Compose/build needs a real temporary directory even after a cleanup
        // removed the per-run tmp tree. Python's Config.environment did the
        // same, and a missing TMPDIR makes Podman fail before the build starts.
        let _ = std::fs::create_dir_all(self.run_dir.join("tmp"));
        environment.insert(
            "FACTORY_TEST_ENVIRONMENT_BINDING".into(),
            if self.scenario == "autonomous-intake" {
                "0".into()
            } else {
                "1".into()
            },
        );
        environment
    }
}

pub fn sanitize_podman_environment(environment: &mut BTreeMap<String, String>) {
    // Podman exports these to child processes. Passing them into Compose makes
    // the nested runtime engine believe it is already inside a user namespace
    // and fail closed. The harness owns the ids explicitly through DEV_UID and
    // DEV_GID, so host podman internals must not leak into scenario services.
    for key in [
        "_CONTAINERS_USERNS_CONFIGURED",
        "CONTAINER_HOST",
        "CONTAINERS_CONF",
        "CONTAINERS_STORAGE_CONF",
        "CONTAINERS_REGISTRIES_CONF",
    ] {
        environment.remove(key);
    }
}

pub fn sanitize_secret_environment(environment: &mut BTreeMap<String, String>) {
    environment.retain(|key, _| {
        let upper = key.to_ascii_uppercase();
        !(upper == "FACTORY_OPERATOR_TOKEN"
            || upper == "GITHUB_TOKEN"
            || upper == "GH_TOKEN"
            || upper == "OPENAI_API_KEY"
            || upper.ends_with("_TOKEN")
            || upper.ends_with("_KEY")
            || upper.ends_with("_SECRET")
            || upper.ends_with("_PASSWORD")
            || upper.ends_with("_CREDENTIAL")
            || upper.starts_with("AWS_")
            || upper.starts_with("OPENAI_")
            || upper.starts_with("ANTHROPIC_")
            || upper.starts_with("FACTORY_PROVIDER_"))
    });
}

pub fn validate_tool_image(image: &str) -> Result<String> {
    let allowed_tag = image == "localhost/software-factory-dev:local";
    let digest = image.contains("@sha256:")
        && image.split("@sha256:").nth(1).is_some_and(|digest| {
            digest.len() == 64 && digest.chars().all(|ch| ch.is_ascii_hexdigit())
        });
    if allowed_tag || digest {
        Ok(image.to_string())
    } else {
        Err(format!(
            "tool image {image:?} is not the pinned dev image or a sha256 digest"
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMarker {
    pub schema: Option<String>,
    pub run_id: Option<String>,
    pub project: String,
    pub port: u16,
}

pub fn parse_run_marker(content: &str) -> Result<RunMarker> {
    let trimmed = content.trim();
    if trimmed.starts_with('{') {
        let payload: Value = serde_json::from_str(trimmed)
            .map_err(|error| format!("run ownership marker is not valid JSON: {error}"))?;
        let schema = payload
            .get("schema")
            .and_then(Value::as_str)
            .map(str::to_string);
        if schema.as_deref() != Some(RUN_SCHEMA) {
            return Err("run ownership marker has an invalid schema".into());
        }
        let run_id = payload
            .get("runId")
            .and_then(Value::as_str)
            .map(str::to_string);
        let project = payload
            .get("project")
            .and_then(Value::as_str)
            .ok_or_else(|| "run ownership marker missing project".to_string())?
            .to_string();
        let port = payload
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|value| u16::try_from(value).ok())
            .ok_or_else(|| "run ownership marker missing port".to_string())?;
        return Ok(RunMarker {
            schema,
            run_id,
            project,
            port,
        });
    }
    let mut project = None;
    let mut port = None;
    for line in content.lines().filter(|line| !line.trim().is_empty()) {
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("invalid ownership line: {line:?}"))?;
        match key {
            "project" => {
                if project.replace(value.to_string()).is_some() {
                    return Err("duplicate project in ownership marker".into());
                }
            }
            "port" => {
                let parsed = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid ownership port: {value:?}"))?;
                if port.replace(parsed).is_some() {
                    return Err("duplicate port in ownership marker".into());
                }
            }
            "created" => {}
            other => return Err(format!("unknown ownership key: {other:?}")),
        }
    }
    Ok(RunMarker {
        schema: None,
        run_id: None,
        project: project.ok_or_else(|| "ownership marker missing project".to_string())?,
        port: port.ok_or_else(|| "ownership marker missing port".to_string())?,
    })
}

pub fn ensure_run_identity(config: &Config, state: &mut State) -> Result<Value> {
    let sentinel = config.run_marker_path();
    if sentinel.exists() {
        let metadata = fs::metadata(&sentinel)
            .map_err(|error| format!("cannot stat {}: {error}", sentinel.display()))?;
        if metadata.len() > MAX_RUN_MARKER_BYTES {
            return Err(format!(
                "run ownership marker exceeds {MAX_RUN_MARKER_BYTES} bytes"
            ));
        }
        let content = fs::read_to_string(&sentinel)
            .map_err(|error| format!("cannot read run ownership marker: {error}"))?;
        let marker = parse_run_marker(&content)?;
        if let Some(run_id) = &marker.run_id
            && run_id != &config.run_id
        {
            return Err(format!(
                "run ownership marker mismatch for runId: {run_id:?} != {:?}",
                config.run_id
            ));
        }
        if marker.project != config.project {
            return Err(format!(
                "run ownership marker mismatch for project: {:?} != {:?}",
                marker.project, config.project
            ));
        }
        if marker.port != config.port {
            return Err(format!(
                "run ownership marker mismatch for port: {} != {}",
                marker.port, config.port
            ));
        }
        state.set(
            "run_sentinel",
            Value::String(sentinel.to_string_lossy().into_owned()),
        );
        return Ok(serde_json::json!({
            "schema": marker.schema,
            "runId": marker.run_id,
            "project": marker.project,
            "port": marker.port,
        }));
    }
    if config.run_dir.exists() {
        let mut entries = fs::read_dir(&config.run_dir)
            .map_err(|error| format!("cannot inspect {}: {error}", config.run_dir.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "run directory is not owned by this harness: {}. Use a new --run-dir or remove it \
                 manually.",
                config.run_dir.display()
            ));
        }
    }
    ensure_dir(&config.run_dir)?;
    set_mode(&config.run_dir, 0o700)?;
    let marker = serde_json::json!({
        "schema": RUN_SCHEMA,
        "runId": config.run_id,
        "project": config.project,
        "port": config.port,
        "scenario": config.scenario,
        "createdAt": now_utc(),
    });
    write_json_mode(&sentinel, &marker, 0o600)?;
    state.set(
        "run_sentinel",
        Value::String(sentinel.to_string_lossy().into_owned()),
    );
    Ok(marker)
}

pub fn require_owned_run(config: &Config) -> Result<RunMarker> {
    let sentinel = config.run_marker_path();
    if !sentinel.is_file() {
        return Err(format!(
            "refusing destructive cleanup: {} has no run.json marker",
            config.run_dir.display()
        ));
    }
    let content = fs::read_to_string(&sentinel)
        .map_err(|error| format!("cannot read run ownership marker: {error}"))?;
    let marker = parse_run_marker(&content)?;
    if let Some(run_id) = &marker.run_id
        && run_id != &config.run_id
    {
        return Err(format!(
            "refusing destructive cleanup: invalid run marker in {}",
            config.run_dir.display()
        ));
    }
    if marker.project != config.project || marker.port != config.port {
        return Err(format!(
            "refusing destructive cleanup: run directory belongs to {}:{}",
            marker.project, marker.port
        ));
    }
    Ok(marker)
}

pub fn value_is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

#[derive(Debug, Clone)]
pub struct State {
    path: PathBuf,
    data: Value,
}

impl State {
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            return Ok(Self {
                path: path.to_path_buf(),
                data: read_json(path)?,
            });
        }
        Ok(Self {
            path: path.to_path_buf(),
            data: serde_json::json!({
                "schema": STATE_SCHEMA,
                "createdAt": now_utc(),
            }),
        })
    }

    pub fn data(&self) -> &Value {
        &self.data
    }

    pub fn data_mut(&mut self) -> &mut Value {
        &mut self.data
    }

    pub fn save(&mut self) -> Result<()> {
        self.set("updatedAt", Value::String(now_utc()));
        write_json(&self.path, &self.data)
    }

    pub fn require(&self, keys: &[&str]) -> Result<()> {
        let missing = keys
            .iter()
            .filter(|key| {
                self.data
                    .get(**key)
                    .is_none_or(|value| !value_is_truthy(value))
            })
            .copied()
            .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "resume state is incomplete; missing {}. Run the earlier stage first or use a \
                 complete --run-dir ({}).",
                missing.join(", "),
                self.path.display()
            ))
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    pub fn get_string(&self, key: &str) -> Option<String> {
        self.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|value| !value.is_empty())
    }

    pub fn set(&mut self, key: &str, value: Value) {
        if let Some(object) = self.data.as_object_mut() {
            object.insert(key.to_string(), value);
        }
    }

    pub fn append(&mut self, key: &str, value: Value) -> Result<()> {
        let object = self
            .data
            .as_object_mut()
            .ok_or_else(|| "state root is not an object".to_string())?;
        let entry = object
            .entry(key.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        let array = entry
            .as_array_mut()
            .ok_or_else(|| format!("state key {key:?} is not a list"))?;
        array.push(value);
        Ok(())
    }

    pub fn object(&self) -> Option<&Map<String, Value>> {
        self.data.as_object()
    }
}

#[derive(Debug, Clone, Default)]
pub struct CommandOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

#[derive(Clone)]
pub struct RunRequest {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub timeout: Option<Duration>,
    pub input: Option<Vec<u8>>,
    pub log: Option<PathBuf>,
    pub label: String,
}

impl RunRequest {
    pub fn new(program: &str, cwd: &Path, label: &str) -> Self {
        Self {
            program: program.to_string(),
            args: Vec::new(),
            cwd: cwd.to_path_buf(),
            env: BTreeMap::new(),
            timeout: None,
            input: None,
            log: None,
            label: label.to_string(),
        }
    }

    pub fn arg(mut self, value: impl Into<String>) -> Self {
        self.args.push(value.into());
        self
    }

    pub fn args<I, S>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(values.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, key: &str, value: impl Into<String>) -> Self {
        self.env.insert(key.to_string(), value.into());
        self
    }

    pub fn envs(mut self, values: BTreeMap<String, String>) -> Self {
        self.env.extend(values);
        self
    }

    pub fn timeout(mut self, value: Duration) -> Self {
        self.timeout = Some(value);
        self
    }

    pub fn input(mut self, value: Vec<u8>) -> Self {
        self.input = Some(value);
        self
    }

    pub fn log(mut self, path: &Path) -> Self {
        self.log = Some(path.to_path_buf());
        self
    }

    pub fn rendered(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, request: &RunRequest) -> Result<CommandOutput>;
}

pub struct RealRunner;

impl CommandRunner for RealRunner {
    fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
        if let Some(log_path) = &request.log
            && let Some(parent) = log_path.parent()
        {
            ensure_dir(parent)?;
        }
        let mut command = Command::new(&request.program);
        command
            .args(&request.args)
            .current_dir(&request.cwd)
            .envs(&request.env)
            .stdin(if request.input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let started = Instant::now();
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", request.program))?;
        let pid = child.id();
        if let Some(input) = request.input.clone() {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| "child stdin is unavailable".to_string())?;
            thread::spawn(move || {
                let _ = stdin.write_all(&input);
            });
        }
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "child stdout is unavailable".to_string())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "child stderr is unavailable".to_string())?;
        let (sender, receiver) = mpsc::channel();
        let stdout_sender = sender.clone();
        let stdout_thread = thread::spawn(move || {
            let mut reader = stdout;
            let result = read_stream(&mut reader, MAX_CAPTURE_BYTES);
            let _ = stdout_sender.send(("stdout", result));
        });
        let stderr_thread = thread::spawn(move || {
            let mut reader = stderr;
            let result = read_stream(&mut reader, MAX_CAPTURE_BYTES);
            let _ = sender.send(("stderr", result));
        });
        let deadline = request.timeout.map(|timeout| started + timeout);
        let mut timed_out = false;
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {
                    if let Some(deadline) = deadline
                        && Instant::now() >= deadline
                    {
                        timed_out = true;
                        terminate_process_group(pid);
                        let _ = child.wait();
                        break None;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(format!("cannot wait for child: {error}")),
            }
        };
        let mut stdout = String::new();
        let mut stderr = String::new();
        for _ in 0..2 {
            let (stream, text) = receiver
                .recv_timeout(Duration::from_secs(10))
                .map_err(|error| format!("cannot read child output: {error}"))?;
            if stream == "stdout" {
                stdout = text;
            } else {
                stderr = text;
            }
        }
        let _ = stdout_thread.join();
        let _ = stderr_thread.join();
        let elapsed = started.elapsed();
        if let Some(log_path) = &request.log {
            let mut handle = OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
                .map_err(|error| format!("cannot open {}: {error}", log_path.display()))?;
            writeln!(handle, "$ {}", request.rendered())
                .and_then(|()| writeln!(handle, "{stdout}"))
                .and_then(|()| writeln!(handle, "STDERR\n{stderr}"))
                .and_then(|()| {
                    writeln!(
                        handle,
                        "# exit={:?} elapsed={:.3}s timed_out={timed_out}",
                        code,
                        elapsed.as_secs_f64()
                    )
                })
                .map_err(|error| format!("cannot write {}: {error}", log_path.display()))?;
        }
        Ok(CommandOutput {
            success: code == Some(0) && !timed_out,
            code,
            stdout,
            stderr,
            timed_out,
        })
    }
}

fn read_stream<R: Read>(reader: &mut R, limit: u64) -> String {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if bytes.len() as u64 + read as u64 <= limit {
                    bytes.extend_from_slice(&buffer[..read]);
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn terminate_process_group(pid: u32) {
    #[cfg(unix)]
    unsafe {
        let group = -(pid as i32);
        let _ = libc::kill(group, libc::SIGTERM);
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(100));
            if libc::kill(group, 0) != 0 {
                return;
            }
        }
        let _ = libc::kill(group, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

#[cfg(unix)]
pub fn host_identity() -> (u32, u32) {
    unsafe { (libc::geteuid(), libc::getegid()) }
}

#[cfg(not(unix))]
pub fn host_identity() -> (u32, u32) {
    (0, 0)
}

pub fn reject_root_identity(uid: u32) -> Result<()> {
    if uid == 0 {
        return Err(
            "refusing lifecycle command as root: bootstrap code and run directories must be owned \
             by the invoking non-root developer user"
                .into(),
        );
    }
    Ok(())
}

pub fn validate_dev_identity_values(
    host_uid: u32,
    host_gid: u32,
    dev_uid: Option<&str>,
    dev_gid: Option<&str>,
) -> Result<()> {
    for (name, observed, expected) in [
        ("DEV_UID", dev_uid, host_uid),
        ("DEV_GID", dev_gid, host_gid),
    ] {
        if let Some(observed) = observed {
            let parsed = observed
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("{name} must be numeric: {observed:?}"))?;
            if parsed != expected {
                return Err(format!(
                    "{name}={parsed} does not match the invoking host id {expected}; refusing to \
                     map a different container user"
                ));
            }
        }
    }
    Ok(())
}

pub fn require_non_root_identity() -> Result<()> {
    let (uid, gid) = host_identity();
    validate_dev_identity_values(
        uid,
        gid,
        std::env::var("DEV_UID").ok().as_deref(),
        std::env::var("DEV_GID").ok().as_deref(),
    )?;
    reject_root_identity(uid)
}

pub fn e2e_run_root() -> PathBuf {
    std::env::var_os("FACTORY_E2E_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_RUN_ROOT))
}

pub fn resolve_allow_missing(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err("path is empty".into());
    }
    if path
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(format!("path must not contain '..': {}", path.display()));
    }
    let mut current = path.to_path_buf();
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match current.canonicalize() {
            Ok(mut resolved) => {
                for component in suffix.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = current
                    .file_name()
                    .ok_or_else(|| {
                        format!("cannot resolve {}: no existing ancestor", path.display())
                    })?
                    .to_os_string();
                suffix.push(name);
                if !current.pop() {
                    return Err(format!(
                        "cannot resolve {}: reached the filesystem root",
                        path.display()
                    ));
                }
            }
            Err(error) => return Err(format!("cannot resolve {}: {error}", path.display())),
        }
    }
}

pub fn validate_run_root(run_dir: &Path, root: &Path) -> Result<()> {
    let canonical_root = resolve_allow_missing(root)
        .map_err(|error| format!("cannot resolve E2E run root {}: {error}", root.display()))?;
    let canonical_run = resolve_allow_missing(run_dir).map_err(|error| {
        format!(
            "cannot resolve run directory {} before use: {error}",
            run_dir.display()
        )
    })?;
    if canonical_run == canonical_root || !canonical_run.starts_with(&canonical_root) {
        return Err(format!(
            "refusing run directory outside the E2E run root: {} (root {})",
            canonical_run.display(),
            canonical_root.display()
        ));
    }
    Ok(())
}

pub fn canonical_under(path: &Path, root: &Path, label: &str) -> Result<PathBuf> {
    let canonical_root = resolve_allow_missing(root)?;
    let canonical_path =
        resolve_allow_missing(path).map_err(|error| format!("cannot resolve {label}: {error}"))?;
    if canonical_path != canonical_root && !canonical_path.starts_with(&canonical_root) {
        return Err(format!(
            "{label} escapes {}: {}",
            canonical_root.display(),
            canonical_path.display()
        ));
    }
    Ok(canonical_path)
}

pub fn remove_known_child(parent: &Path, child: &Path) -> Result<()> {
    if !child.exists() {
        return Ok(());
    }
    canonical_under(child, parent, "cleanup target")?;
    match fs::symlink_metadata(child) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(format!(
                "refusing to recursively remove symlink {}",
                child.display()
            ));
        }
        Ok(_) => {}
        Err(error) => return Err(format!("cannot inspect {}: {error}", child.display())),
    }
    if child.is_dir() {
        fs::remove_dir_all(child)
            .map_err(|error| format!("cannot remove {}: {error}", child.display()))
    } else {
        fs::remove_file(child)
            .map_err(|error| format!("cannot remove {}: {error}", child.display()))
    }
}

pub fn wait_url(url: &str, timeout: Option<Duration>) -> Result<()> {
    let deadline = timeout.map(|timeout| Instant::now() + timeout);
    let mut last_error: String;
    let mut last_heartbeat = Instant::now();
    loop {
        match http_status(url) {
            Ok(status) if status < 400 => return Ok(()),
            Ok(status) => last_error = format!("HTTP {status}"),
            Err(error) => last_error = error,
        }
        if let Some(deadline) = deadline
            && Instant::now() >= deadline
        {
            return Err(format!(
                "explicit readiness deadline {}s reached for {url}: {last_error}",
                timeout.unwrap_or_default().as_secs()
            ));
        }
        if last_heartbeat.elapsed() >= Duration::from_secs(30) {
            log(&format!(
                "waiting for {url}: activity=undetermined last_error={last_error}"
            ));
            last_heartbeat = Instant::now();
        }
        thread::sleep(Duration::from_millis(500));
    }
}

fn http_status(url: &str) -> Result<u16> {
    let parsed = url::Url::parse(url).map_err(|error| format!("invalid URL {url:?}: {error}"))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("URL {url:?} has no host"))?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let address = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("cannot resolve {host}:{port}: {error}"))?
        .next()
        .ok_or_else(|| format!("no address for {host}:{port}"))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|error| format!("cannot connect to {address}: {error}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let path = if parsed.path().is_empty() {
        "/"
    } else {
        parsed.path()
    };
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| format!("cannot send request: {error}"))?;
    let mut response = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = stream
            .read(&mut buffer)
            .map_err(|error| format!("cannot read response: {error}"))?;
        if read == 0 || response.len() > 64 * 1024 {
            break;
        }
        response.extend_from_slice(&buffer[..read]);
    }
    let text = String::from_utf8_lossy(&response);
    let status = text
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| "response has no HTTP status".to_string())?;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn config(label: &str) -> Config {
        let root =
            env::temp_dir().join(format!("factory-e2e-common-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Config {
            root: root.clone(),
            run_id: format!("run-{label}"),
            run_dir: root.join("run"),
            artifacts_dir: root.join("artifacts"),
            snapshot_dir: root.join("run/snapshots"),
            project: "software-factory-e2e-test".into(),
            port: 19091,
            provider: "fixture".into(),
            github: "fake".into(),
            browser: "none".into(),
            scenario: "compose-intake".into(),
            from_stage: "prepare".into(),
            to_stage: "summary".into(),
            keep: false,
            keep_snapshots: false,
            allow_credential_restore: false,
            allow_credential_snapshot: false,
            no_build: false,
            operation_timeout: Duration::from_secs(5),
            readiness_timeout: Some(Duration::from_secs(5)),
            run_timeout: Some(Duration::from_secs(5)),
        }
    }

    #[test]
    fn ownership_marker_is_json_and_project_port_scoped() {
        let config = config("marker");
        fs::create_dir_all(&config.run_dir).unwrap();
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        let marker = ensure_run_identity(&config, &mut state).unwrap();
        assert_eq!(marker["schema"], RUN_SCHEMA);
        assert_eq!(marker["runId"], config.run_id);
        let raw = fs::read_to_string(config.run_marker_path()).unwrap();
        assert!(raw.trim_start().starts_with('{'));
        assert!(require_owned_run(&config).is_ok());
        let mut other = config.clone();
        other.project = "software-factory-e2e-other".into();
        assert!(require_owned_run(&other).is_err());
        let mut other_port = config.clone();
        other_port.port = 19092;
        assert!(require_owned_run(&other_port).is_err());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn legacy_text_marker_is_accepted_for_host_compatibility() {
        let marker = parse_run_marker("project=factory-e2e-test\nport=19091\ncreated=1\n").unwrap();
        assert_eq!(marker.project, "factory-e2e-test");
        assert_eq!(marker.port, 19091);
        assert!(marker.run_id.is_none());
        assert!(parse_run_marker("project=a\nport=nope\n").is_err());
    }

    #[test]
    fn an_existing_unowned_directory_is_refused() {
        let config = config("unowned");
        fs::create_dir_all(&config.run_dir).unwrap();
        fs::write(config.run_dir.join("unrelated"), "keep").unwrap();
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        let error = ensure_run_identity(&config, &mut state).unwrap_err();
        assert!(error.contains("not owned"), "{error}");
        assert_eq!(
            fs::read_to_string(config.run_dir.join("unrelated")).unwrap(),
            "keep"
        );
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn state_require_and_append_match_python_truthiness() {
        let config = config("state");
        fs::create_dir_all(&config.run_dir).unwrap();
        let mut state = State::load_or_create(&config.state_path()).unwrap();
        state.set("present", Value::String("x".into()));
        state.set("empty", Value::String(String::new()));
        assert!(state.require(&["present"]).is_ok());
        assert!(state.require(&["empty"]).is_err());
        state
            .append("stage_results", Value::String("a".into()))
            .unwrap();
        state
            .append("stage_results", Value::String("b".into()))
            .unwrap();
        assert_eq!(
            state
                .get("stage_results")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        state.save().unwrap();
        let loaded = State::load_or_create(&config.state_path()).unwrap();
        assert!(loaded.get("updatedAt").is_some());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn e2e_project_name_rejects_product_like_and_uat_names() {
        assert!(project_name("software-factory-e2e-test").is_ok());
        assert!(project_name("e2e-recovery").is_ok());
        assert!(project_name("software-factory-product").is_err());
        assert!(project_name("software-factory_other").is_err());
        assert!(project_name("e2e-uat-demo").is_err());
        assert!(project_name("software-factory-e2e-uat").is_err());
    }

    #[test]
    fn run_root_containment_rejects_siblings_and_parent_components() {
        let root = env::temp_dir().join(format!("factory-e2e-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("owned")).unwrap();
        assert!(validate_run_root(&root.join("owned"), &root).is_ok());
        assert!(validate_run_root(&root.join("created-later"), &root).is_ok());
        assert!(validate_run_root(&root, &root).is_err());
        assert!(validate_run_root(&root.join("../outside"), &root).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cleanup_refuses_a_symlinked_child() {
        let config = config("symlink");
        fs::create_dir_all(config.run_dir.join("git")).unwrap();
        let victim = config.root.join("victim");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("keep"), "keep").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&victim, config.run_dir.join("git/escape")).unwrap();
        let error =
            remove_known_child(&config.run_dir, &config.run_dir.join("git/escape")).unwrap_err();
        assert!(error.contains("symlink"), "{error}");
        assert!(victim.join("keep").is_file());
        let _ = fs::remove_dir_all(config.root);
    }

    #[test]
    fn redaction_bounds_secret_shaped_values() {
        let redacted = redact_text("authorization: bearer-secret\npassword=hunter2\nok");
        assert!(!redacted.contains("bearer-secret"));
        assert!(!redacted.contains("hunter2"));
        assert!(redacted.contains("authorization=[REDACTED]"));
        let bearer = redact_text("proxy says Bearer abc.def.ghi failed");
        assert!(!bearer.contains("abc.def.ghi"));
        assert!(bearer.contains("Bearer [REDACTED]"));
    }

    #[test]
    fn host_podman_internals_do_not_leak_into_scenario_services() {
        let mut environment = BTreeMap::new();
        environment.insert("_CONTAINERS_USERNS_CONFIGURED".into(), String::new());
        environment.insert(
            "CONTAINER_HOST".into(),
            "unix:///run/podman/podman.sock".into(),
        );
        environment.insert("PATH".into(), "/usr/bin".into());
        sanitize_podman_environment(&mut environment);
        assert!(!environment.contains_key("_CONTAINERS_USERNS_CONFIGURED"));
        assert!(!environment.contains_key("CONTAINER_HOST"));
        assert_eq!(
            environment.get("PATH").map(String::as_str),
            Some("/usr/bin")
        );
    }

    #[test]
    fn secret_environment_is_scrubbed_before_compose() {
        let mut environment = BTreeMap::new();
        for key in [
            "FACTORY_OPERATOR_TOKEN",
            "GITHUB_TOKEN",
            "OPENAI_API_KEY",
            "MY_SECRET",
            "AWS_ACCESS_KEY_ID",
            "FACTORY_PROVIDER_KIND",
            "PATH",
        ] {
            environment.insert(key.into(), "value".into());
        }
        sanitize_secret_environment(&mut environment);
        assert!(!environment.contains_key("FACTORY_OPERATOR_TOKEN"));
        assert!(!environment.contains_key("GITHUB_TOKEN"));
        assert!(!environment.contains_key("OPENAI_API_KEY"));
        assert!(!environment.contains_key("MY_SECRET"));
        assert!(!environment.contains_key("AWS_ACCESS_KEY_ID"));
        assert!(!environment.contains_key("FACTORY_PROVIDER_KIND"));
        assert_eq!(environment.get("PATH").map(String::as_str), Some("value"));
    }

    #[test]
    fn tool_image_is_pinned_or_digest_only() {
        assert!(validate_tool_image("localhost/software-factory-dev:local").is_ok());
        assert!(
            validate_tool_image(&format!("quay.io/example/tool@sha256:{}", "a".repeat(64))).is_ok()
        );
        assert!(validate_tool_image("docker.io/library/alpine:latest").is_err());
        assert!(validate_tool_image("localhost/software-factory-dev:other").is_err());
    }

    #[test]
    fn recovery_project_names_are_bounded_ascii() {
        assert!(validate_recovery_project("sfe2e-recovery-1").is_ok());
        for value in [
            "software-factory",
            "software-factory_factory-data",
            "software-factory-product",
            "e2e-uat-recovery",
            "e2e/../escape",
            "e2e project",
            "e2e-recoveryñ",
            "-e2e-recovery",
            "e2e-recovery-",
        ] {
            assert!(validate_recovery_project(value).is_err(), "{value}");
        }
    }

    #[test]
    fn environment_recreates_the_run_tmp_directory_after_cleanup() {
        let config = config("tmpdir");
        fs::create_dir_all(&config.run_dir).unwrap();
        let tmp = config.run_dir.join("tmp");
        assert!(!tmp.exists());
        let environment = config.environment();
        assert_eq!(
            environment.get("TMPDIR").map(String::as_str),
            Some(tmp.to_string_lossy().as_ref())
        );
        assert!(tmp.is_dir());
        let _ = fs::remove_dir_all(config.root);
    }
}
