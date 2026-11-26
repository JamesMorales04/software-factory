//! Narrow credential provisioning for the real generation-2 recovery scenario.
//!
//! Mirrors `scripts/e2e/real-recovery-provision.sh`: it copies exactly one
//! `provider_settings` row for `opencode-go` and the Core `master.key` into a
//! new disposable project. It never prints secrets, never copies product
//! identity, never starts inference and never runs the scenario itself.

#![allow(dead_code)] // Parity surface ported incrementally; unused helpers are exercised by focused tests and the next milestone.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::common::{
    CommandOutput, CommandRunner, Result, ensure_dir, set_mode, tail, validate_recovery_project,
    validate_tool_image,
};
use super::host::COMPOSE_FILES;

pub const PROVIDER: &str = "opencode-go";
pub const MODEL: &str = "deepseek-v4.1-flash";
pub const BASE_URL: &str = "https://opencode.ai/inference/go/openai/v1";
pub const TOOL_USER: &str = "10001:10001";

#[derive(Debug, Clone)]
pub struct ProvisionOptions {
    pub project: String,
    pub root: PathBuf,
    pub run_base: PathBuf,
    pub run_root: PathBuf,
    pub source_data_volume: String,
    pub source_config_volume: String,
    pub tool_image: String,
    pub apply: bool,
    pub acknowledge_credential_copy: bool,
    pub tool_user: String,
}

impl ProvisionOptions {
    pub fn from_env(args: &[String]) -> Result<Self> {
        let mut apply = false;
        let mut check = false;
        let mut acknowledge_credential_copy = false;
        for argument in args {
            match argument.as_str() {
                "--apply" => apply = true,
                "--check" => check = true,
                "--acknowledge-credential-copy" => acknowledge_credential_copy = true,
                other => return Err(format!("unknown option: {other:?}")),
            }
        }
        if apply && check {
            return Err("use --check or --apply, not both".into());
        }
        let project = std::env::var("FACTORY_RECOVERY_PROJECT").unwrap_or_default();
        let root = std::env::var_os("FACTORY_RECOVERY_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        if apply {
            return Err(
                "provision --apply is BLOCKED: it requires a separate owner authorization \
                 envelope and is not implemented in this slice"
                    .into(),
            );
        }
        let run_base = std::env::var_os("FACTORY_RECOVERY_RUN_BASE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/opencode"));
        let run_root = std::env::var_os("FACTORY_RECOVERY_RUN_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| run_base.join("real-recovery-provision"));
        let source_data_volume = std::env::var("FACTORY_RECOVERY_SOURCE_DATA_VOLUME")
            .map_err(|_| "FACTORY_RECOVERY_SOURCE_DATA_VOLUME is required; there is no default product source".to_string())?;
        let source_config_volume = std::env::var("FACTORY_RECOVERY_SOURCE_CONFIG_VOLUME")
            .map_err(|_| "FACTORY_RECOVERY_SOURCE_CONFIG_VOLUME is required; there is no default product source".to_string())?;
        Ok(Self {
            project: validate_recovery_project(&project)?,
            root,
            run_base,
            run_root,
            source_data_volume,
            source_config_volume,
            tool_image: std::env::var("FACTORY_RECOVERY_TOOL_IMAGE")
                .unwrap_or_else(|_| "localhost/software-factory-dev:local".into()),
            apply: false,
            acknowledge_credential_copy,
            tool_user: TOOL_USER.into(),
        })
    }
}

struct ProvisionHost<'a> {
    options: &'a ProvisionOptions,
    runner: &'a dyn CommandRunner,
    environment: BTreeMap<String, String>,
}

impl<'a> ProvisionHost<'a> {
    fn new(options: &'a ProvisionOptions, runner: &'a dyn CommandRunner) -> Self {
        let mut environment: BTreeMap<String, String> = std::env::vars().collect();
        super::common::sanitize_podman_environment(&mut environment);
        super::common::sanitize_secret_environment(&mut environment);
        Self {
            options,
            runner,
            environment,
        }
    }

    fn podman(&self, arguments: Vec<String>, label: &str) -> Result<CommandOutput> {
        let request = super::common::RunRequest::new("podman", &self.options.root, label)
            .args(arguments)
            .envs(self.environment.clone())
            .timeout(Duration::from_secs(600));
        self.runner.run(&request)
    }

    fn podman_input(
        &self,
        arguments: Vec<String>,
        input: Vec<u8>,
        label: &str,
    ) -> Result<CommandOutput> {
        let request = super::common::RunRequest::new("podman", &self.options.root, label)
            .args(arguments)
            .envs(self.environment.clone())
            .input(input)
            .timeout(Duration::from_secs(600));
        self.runner.run(&request)
    }

    fn compose(&self, arguments: &[String], log_name: &str) -> Result<CommandOutput> {
        let mut args = vec![
            "compose".to_string(),
            "-p".to_string(),
            self.options.project.clone(),
            "-f".to_string(),
            format!("{}/{}", self.options.root.display(), COMPOSE_FILES[0]),
            "-f".to_string(),
            format!(
                "{}/compose.real-provider-uat.yaml",
                self.options.root.display()
            ),
        ];
        args.extend(arguments.iter().cloned());
        let log = self.options.run_root.join(format!("{log_name}.log"));
        let request =
            super::common::RunRequest::new("podman", &self.options.root, "podman compose")
                .args(args)
                .envs(self.environment.clone())
                .timeout(Duration::from_secs(600))
                .log(&log);
        self.runner.run(&request)
    }

    fn remove_volume_if_owned(&self, name: &str) {
        let inspected = match self.podman(
            vec!["volume".into(), "inspect".into(), name.to_string()],
            "provision rollback inspect",
        ) {
            Ok(output) if output.success => output,
            _ => return,
        };
        let labels = inspected
            .stdout
            .parse::<Value>()
            .ok()
            .and_then(|value| {
                value
                    .as_array()
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("Labels"))
                    .cloned()
            })
            .unwrap_or_else(|| Value::Object(Default::default()));
        let owned = labels
            .get("io.factory.e2e.provision")
            .and_then(Value::as_str)
            == Some(self.options.project.as_str())
            || labels
                .get("com.docker.compose.project")
                .and_then(Value::as_str)
                == Some(self.options.project.as_str());
        if !owned {
            return;
        }
        if let Ok(output) = self.podman(
            vec![
                "volume".into(),
                "rm".into(),
                "--force".into(),
                name.to_string(),
            ],
            "provision rollback remove",
        ) && !output.success
        {
            eprintln!("provision rollback could not remove {name}");
        }
    }

    fn service_state(&self, service: &str) -> Result<String> {
        let filter = format!("label=com.docker.compose.project={}", self.options.project);
        let listed = self.podman(
            vec![
                "ps".into(),
                "-a".into(),
                "--filter".into(),
                filter,
                "--filter".into(),
                format!("label=com.docker.compose.service={service}"),
                "--format".into(),
                "{{.Names}}".into(),
            ],
            "provision service lookup",
        )?;
        let name = listed
            .stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            return Ok("missing".into());
        }
        let inspected = self.podman(
            vec![
                "inspect".into(),
                name,
                "--format".into(),
                "{{.State.Status}}:{{.State.ExitCode}}".into(),
            ],
            "provision service inspect",
        )?;
        Ok(inspected.stdout.trim().to_string())
    }

    fn core_container(&self) -> Result<String> {
        let filter = format!("label=com.docker.compose.project={}", self.options.project);
        let listed = self.podman(
            vec![
                "ps".into(),
                "--filter".into(),
                filter,
                "--filter".into(),
                "label=com.docker.compose.service=core".into(),
                "--format".into(),
                "{{.Names}}".into(),
            ],
            "provision core lookup",
        )?;
        Ok(listed
            .stdout
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string())
    }
}

struct ProvisionRollback<'a, 'b> {
    host: &'a ProvisionHost<'b>,
    names: Vec<String>,
    armed: bool,
}

impl ProvisionRollback<'_, '_> {
    fn add(&mut self, name: &str) {
        self.names.push(name.to_string());
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProvisionRollback<'_, '_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        for name in self.names.iter().rev() {
            self.host.remove_volume_if_owned(name);
        }
        let _ = self
            .host
            .compose(&["down".into(), "-v".into()], "provision-rollback");
        let token = self.host.options.run_root.join("operator.token");
        if token.exists() {
            let _ = fs::remove_file(&token);
        }
        for name in ["operator.token", "master.key"] {
            if self.host.options.run_root.join(name).exists() {
                eprintln!("provision rollback left a credential artifact: {name}");
            }
        }
    }
}

fn require_success(result: CommandOutput, label: &str) -> Result<CommandOutput> {
    if result.success {
        Ok(result)
    } else {
        Err(format!(
            "{label} failed ({:?}): {}",
            result.code,
            tail(&result.stderr, 4000)
        ))
    }
}

fn source_check(host: &ProvisionHost<'_>) -> Result<()> {
    let script = r#"set -eu
key=$(cat /src-config/master.key)
printf '%s' "$key" | grep -Eq '^[0-9a-f]{64}$' || { echo MASTER_KEY_INVALID; exit 1; }
echo SOURCE_CHECK_BEGIN
sqlite3 -batch -noheader 'file:/src-data/factory.sqlite?mode=ro&immutable=1' "SELECT count(*) FROM provider_settings WHERE provider='opencode-go';"
sqlite3 -batch -noheader -separator '|' 'file:/src-data/factory.sqlite?mode=ro&immutable=1' "SELECT model,base_url,enabled,is_default,length(credential_ciphertext),length(credential_fingerprint) FROM provider_settings WHERE provider='opencode-go';"
sqlite3 -batch -noheader 'file:/src-data/factory.sqlite?mode=ro&immutable=1' "PRAGMA integrity_check;"
"#;
    let result = host.podman(
        vec![
            "run".into(),
            "--rm".into(),
            "--pull=never".into(),
            "--network".into(),
            "none".into(),
            "--read-only".into(),
            "--user".into(),
            "0:0".into(),
            "--cap-drop".into(),
            "ALL".into(),
            "--cap-add".into(),
            "DAC_OVERRIDE".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--entrypoint".into(),
            "/bin/sh".into(),
            "-v".into(),
            format!("{}:/src-data:ro", host.options.source_data_volume),
            "-v".into(),
            format!("{}:/src-config:ro", host.options.source_config_volume),
            host.options.tool_image.clone(),
            "-c".into(),
            script.into(),
        ],
        "provision source check",
    )?;
    let result = require_success(result, "source preflight")?;
    let lines = result
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    let row = lines
        .iter()
        .position(|line| *line == "SOURCE_CHECK_BEGIN")
        .and_then(|position| lines.get(position + 1..))
        .ok_or_else(|| "source preflight returned no marker".to_string())?;
    if row.len() < 3 {
        return Err("source preflight returned an incomplete projection".into());
    }
    let count = row[0]
        .parse::<i64>()
        .map_err(|_| "source preflight returned a non-numeric row count".to_string())?;
    if count != 1 {
        return Err(format!("SOURCE_ROW_COUNT={count}"));
    }
    let parts = row[1].split('|').collect::<Vec<_>>();
    if parts.len() != 6 {
        return Err("source provider row is malformed".into());
    }
    if parts[0] != MODEL || parts[1] != BASE_URL || parts[2] != "1" || parts[3] != "1" {
        return Err("SOURCE_ROUTE_MISMATCH".into());
    }
    if parts[4].parse::<i64>().unwrap_or(0) <= 0 || parts[5].parse::<i64>().unwrap_or(0) <= 0 {
        return Err("SOURCE_PROVIDER_STATE_INVALID".into());
    }
    if row[2] != "ok" {
        return Err("SOURCE_INTEGRITY_FAILED".into());
    }
    Ok(())
}

fn copy_master_key(host: &ProvisionHost<'_>, destination: &str) -> Result<()> {
    require_success(
        host.podman(
            vec![
                "run".into(),
                "--rm".into(),
                "--pull=never".into(),
                "--network".into(),
                "none".into(),
                "--read-only".into(),
                "--user".into(),
                "0:0".into(),
                "--cap-drop".into(),
                "ALL".into(),
                "--cap-add".into(),
                "DAC_OVERRIDE".into(),
                "--security-opt".into(),
                "no-new-privileges".into(),
                "--entrypoint".into(),
                "/bin/sh".into(),
                "-v".into(),
                format!("{}:/src-config:ro", host.options.source_config_volume),
                "-v".into(),
                format!("{destination}:/dst-config"),
                host.options.tool_image.clone(),
                "-c".into(),
                "install -m 0600 /src-config/master.key /dst-config/master.key".into(),
            ],
            "provision master key",
        )?,
        "master key copy",
    )?;
    Ok(())
}

fn wait_bundles(host: &ProvisionHost<'_>, bundle_volume: &str) -> Result<()> {
    for _ in 0..300 {
        let mut all_exited = true;
        for service in [
            "init",
            "provider-bundle",
            "dependency-bundle",
            "environment-builder-bundle",
        ] {
            let state = host.service_state(service)?;
            match state.as_str() {
                "exited:0" => {}
                value if value.starts_with("exited:") => {
                    return Err(format!(
                        "image bundle {service} failed before Core started: {value}"
                    ));
                }
                _ => all_exited = false,
            }
        }
        if all_exited {
            let digest = host.podman(
                vec![
                    "run".into(),
                    "--rm".into(),
                    "--pull=never".into(),
                    "--network".into(),
                    "none".into(),
                    "--read-only".into(),
                    "--user".into(),
                    "0:0".into(),
                    "--cap-drop".into(),
                    "ALL".into(),
                    "--cap-add".into(),
                    "DAC_OVERRIDE".into(),
                    "--security-opt".into(),
                    "no-new-privileges".into(),
                    "--entrypoint".into(),
                    "/bin/sh".into(),
                    "-v".into(),
                    format!("{bundle_volume}:/bundles:ro"),
                    host.options.tool_image.clone(),
                    "-c".into(),
                    "test -s /bundles/environment-builder.digest".into(),
                ],
                "provision bundle digest",
            )?;
            if digest.success {
                return Ok(());
            }
            return Err(
                "image bundles exited cleanly but environment-builder.digest is missing".into(),
            );
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err("image bundles did not become ready; Core cannot migrate on a fresh bundle volume".into())
}

fn wait_core_health(host: &ProvisionHost<'_>, core: &str) -> Result<()> {
    for _ in 0..300 {
        let result = host.podman(
            vec![
                "exec".into(),
                core.to_string(),
                "curl".into(),
                "-fsS".into(),
                "--max-time".into(),
                "5".into(),
                "-H".into(),
                "Host: localhost:8765".into(),
                "http://core-control:8765/health".into(),
            ],
            "provision core health",
        )?;
        if result.success {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err("Core did not become healthy after the image bundles completed".into())
}

fn row_copy(host: &ProvisionHost<'_>, destination_volume: &str) -> Result<()> {
    let columns = "provider,kind,model,base_url,auth_mode,credential_ciphertext,credential_nonce,credential_fingerprint,enabled,is_default,max_turns,max_input_tokens,max_output_tokens,max_cost_micros,input_micros_per_million,output_micros_per_million,revision,updated_at";
    let sql = format!(
        "ATTACH 'file:/src-data/factory.sqlite?mode=ro&immutable=1' AS src;\n\
         INSERT INTO provider_settings ({columns}) SELECT {columns} FROM src.provider_settings WHERE provider='opencode-go';\n\
         PRAGMA wal_checkpoint(TRUNCATE);\n\
         PRAGMA integrity_check;\n"
    );
    let result = host.podman_input(
        vec![
            "run".into(),
            "--rm".into(),
            "-i".into(),
            "--pull=never".into(),
            "--network".into(),
            "none".into(),
            "--read-only".into(),
            "--user".into(),
            "0:0".into(),
            "--cap-drop".into(),
            "ALL".into(),
            "--cap-add".into(),
            "DAC_OVERRIDE".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--entrypoint".into(),
            "sqlite3".into(),
            "-v".into(),
            format!("{}:/src-data:ro", host.options.source_data_volume),
            "-v".into(),
            format!("{destination_volume}:/dst-data"),
            host.options.tool_image.clone(),
            "-batch".into(),
            "/dst-data/factory.sqlite".into(),
        ],
        sql.into_bytes(),
        "provision row copy",
    )?;
    let result = require_success(result, "destination provider row copy")?;
    if !result.stdout.contains("ok") {
        return Err(format!(
            "destination integrity check did not pass: {}",
            tail(&result.stdout, 2000)
        ));
    }
    Ok(())
}

fn destination_preflight(host: &ProvisionHost<'_>, destination_volume: &str) -> Result<()> {
    let script = r#"set -eu
sqlite3 -batch -noheader 'file:/dst-data/factory.sqlite?mode=ro&immutable=1' "SELECT count(*)||'|'||model||'|'||base_url||'|'||enabled||'|'||is_default||'|'||length(credential_ciphertext)||'|'||length(credential_fingerprint) FROM provider_settings WHERE provider='opencode-go';"
sqlite3 -batch -noheader 'file:/dst-data/factory.sqlite?mode=ro&immutable=1' "SELECT count(*) FROM pragma_table_info('provider_settings') WHERE name IN ('credential_plaintext','api_key','plaintext','secret');"
sqlite3 -batch -noheader 'file:/dst-data/factory.sqlite?mode=ro&immutable=1' "PRAGMA integrity_check;"
"#;
    let result = host.podman(
        vec![
            "run".into(),
            "--rm".into(),
            "--pull=never".into(),
            "--network".into(),
            "none".into(),
            "--read-only".into(),
            "--user".into(),
            "0:0".into(),
            "--cap-drop".into(),
            "ALL".into(),
            "--cap-add".into(),
            "DAC_OVERRIDE".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--entrypoint".into(),
            "/bin/sh".into(),
            "-v".into(),
            format!("{destination_volume}:/dst-data:ro"),
            host.options.tool_image.clone(),
            "-c".into(),
            script.into(),
        ],
        "provision destination preflight",
    )?;
    let result = require_success(result, "destination preflight")?;
    let lines = result
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    if lines.len() < 3 {
        return Err("destination preflight returned an incomplete projection".into());
    }
    let parts = lines[0].split('|').collect::<Vec<_>>();
    if parts.len() != 7 {
        return Err("destination provider row is malformed".into());
    }
    let ok = parts[0] == "1"
        && parts[1] == MODEL
        && parts[2] == BASE_URL
        && parts[3] == "1"
        && parts[4] == "1"
        && parts[5].parse::<i64>().unwrap_or(0) > 0
        && parts[6].parse::<i64>().unwrap_or(0) > 0
        && lines[1] == "0"
        && lines[2] == "ok";
    if !ok {
        return Err("DEST_PREFLIGHT_INVALID".into());
    }
    Ok(())
}

fn lead_fixture_value(host: &ProvisionHost<'_>) -> Result<String> {
    let output = require_success(
        host.compose(&["config".into()], "provision-compose-config")?,
        "compose config",
    )?;
    for line in output.stdout.lines() {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("FACTORY_LEAD_FIXTURE_ASSESSOR:") {
            return Ok(value.trim().trim_matches(['\'', '"']).to_string());
        }
    }
    Err("compose config has no FACTORY_LEAD_FIXTURE_ASSESSOR".into())
}

fn write_operator_token(host: &ProvisionHost<'_>, core: &str, path: &Path) -> Result<()> {
    let output = require_success(
        host.podman(
            vec![
                "exec".into(),
                core.to_string(),
                "cat".into(),
                "/config/operator.token".into(),
            ],
            "provision operator token",
        )?,
        "operator token read",
    )?;
    let token = output.stdout.trim();
    if token.is_empty() {
        return Err("destination operator token is empty".into());
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path).map_err(|error| {
        format!(
            "cannot create operator token file securely (create_new, O_NOFOLLOW, 0600): {error}"
        )
    })?;
    use std::io::Write;
    let written = file
        .write_all(token.as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(error) = written {
        let _ = fs::remove_file(path);
        return Err(format!("cannot write operator token file: {error}"));
    }
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot stat operator token file: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() == 0 {
        let _ = fs::remove_file(path);
        return Err("operator token file is not a regular non-empty file".into());
    }
    if metadata.len() > 4096 {
        let _ = fs::remove_file(path);
        return Err("operator token file exceeds 4096 bytes".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.permissions().mode() & 0o777 != 0o600
            || metadata.uid() != unsafe { libc::geteuid() }
        {
            let _ = fs::remove_file(path);
            return Err(
                "operator token file must be owned by the invoking user and mode 0600".into(),
            );
        }
    }
    Ok(())
}

fn validate_source_binding(options: &ProvisionOptions) -> Result<String> {
    let source_project = options
        .source_data_volume
        .strip_suffix("_factory-data")
        .ok_or_else(|| "source data volume must end with _factory-data".to_string())?;
    let config_project = options
        .source_config_volume
        .strip_suffix("_factory-config-core")
        .ok_or_else(|| "source config volume must end with _factory-config-core".to_string())?;
    if source_project != config_project {
        return Err("source data and config volumes belong to different projects".into());
    }
    if source_project == "software-factory" {
        return Err(
            "the installed software-factory source is not an allowed provision source".into(),
        );
    }
    validate_recovery_project(source_project)?;
    Ok(source_project.to_string())
}

fn validate_run_root(path: &Path, base: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || !base.is_absolute() {
        return Err("provision run root and base must be absolute".into());
    }
    if path
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return Err("provision run root must not contain '..'".into());
    }
    let canonical_base = base.canonicalize().map_err(|error| {
        format!(
            "cannot resolve provision run base {}: {error}",
            base.display()
        )
    })?;
    let canonical_path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .ok_or_else(|| "provision run root has no parent".to_string())?;
            let canonical_parent = parent.canonicalize().map_err(|error| {
                format!(
                    "cannot resolve provision run root parent {}: {error}",
                    parent.display()
                )
            })?;
            canonical_parent.join(
                path.file_name()
                    .ok_or_else(|| "provision run root has no name".to_string())?,
            )
        }
        Err(error) => {
            return Err(format!(
                "cannot resolve provision run root {}: {error}",
                path.display()
            ));
        }
    };
    if canonical_path == canonical_base || !canonical_path.starts_with(&canonical_base) {
        return Err(format!(
            "provision run root must be a strict child of {}: {}",
            canonical_base.display(),
            canonical_path.display()
        ));
    }
    let mut current = PathBuf::new();
    for component in canonical_path.components() {
        current.push(component);
        if current.exists() {
            let metadata = fs::symlink_metadata(&current)
                .map_err(|error| format!("cannot inspect {}: {error}", current.display()))?;
            if metadata.file_type().is_symlink() {
                return Err(format!(
                    "provision run root must not traverse symlinks: {}",
                    current.display()
                ));
            }
        }
    }
    ensure_dir(&canonical_path)?;
    set_mode(&canonical_path, 0o700)?;
    let metadata = fs::symlink_metadata(&canonical_path)
        .map_err(|error| format!("cannot inspect provision run root: {error}"))?;
    if !metadata.is_dir() {
        return Err("provision run root is not a directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            return Err("provision run root mode must be 0700".into());
        }
    }
    Ok(canonical_path)
}

pub fn run(options: &ProvisionOptions, runner: &dyn CommandRunner) -> Result<Value> {
    let host = ProvisionHost::new(options, runner);
    validate_recovery_project(&options.project)?;
    let source_project = validate_source_binding(options)?;
    validate_tool_image(&options.tool_image)?;
    let _run_root = validate_run_root(&options.run_root, &options.run_base)?;
    if !options.run_root.is_absolute()
        || !options.run_root.to_string_lossy().contains("real-recovery")
    {
        return Err("FACTORY_RECOVERY_RUN_ROOT must be absolute and contain real-recovery".into());
    }
    for file in [COMPOSE_FILES[0], "compose.real-provider-uat.yaml"] {
        if !options.root.join(file).is_file() {
            return Err(format!(
                "compose files are missing under {}",
                options.root.display()
            ));
        }
    }
    if options.apply && !options.acknowledge_credential_copy {
        return Err(
            "refusing --apply without --acknowledge-credential-copy: the command copies the \
             encrypted provider row and master.key into a disposable project"
                .into(),
        );
    }
    for volume in [&options.source_data_volume, &options.source_config_volume] {
        let result = host.podman(
            vec!["volume".into(), "exists".into(), volume.clone()],
            "provision volume exists",
        )?;
        if !result.success {
            return Err(format!("source volume missing: {volume}"));
        }
    }
    let image = host.podman(
        vec!["image".into(), "exists".into(), options.tool_image.clone()],
        "provision image exists",
    )?;
    if !image.success {
        return Err(format!("tool image {} is missing", options.tool_image));
    }
    for volume in [&options.source_data_volume, &options.source_config_volume] {
        let running = host.podman(
            vec![
                "ps".into(),
                "-a".into(),
                "--filter".into(),
                format!("volume={volume}"),
                "--format".into(),
                "{{.Names}}".into(),
            ],
            "provision source volume quiescence",
        )?;
        if running.timed_out || !running.success {
            return Err(format!(
                "cannot verify source volume {volume} quiescence: podman ps failed \
                 (code={:?}, timed_out={})",
                running.code, running.timed_out
            ));
        }
        if !running.stdout.trim().is_empty() {
            return Err(format!(
                "source volume {volume} is mounted by running container(s): {}; stop them so the \
                 read-only snapshot is consistent",
                running.stdout.trim()
            ));
        }
    }
    let _ = source_project;
    ensure_dir(&options.run_root)?;
    set_mode(&options.run_root, 0o700)?;
    source_check(&host)?;
    if !options.apply {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "status": "CHECK",
                "project": options.project,
                "dataVolume": format!("{}_factory-data", options.project),
                "configVolume": format!("{}_factory-config-core", options.project),
                "sourceDataVolume": options.source_data_volume,
                "sourceConfigVolume": options.source_config_volume,
                "toolImage": options.tool_image,
                "sourcePreflight": "PASS",
                "copy": format!("provider_settings({PROVIDER}) one row + master.key (0600, opaque)"),
                "note": "read-only source mounts; no host copy; no product identity copied",
            }))
            .unwrap_or_default()
        );
        return Ok(serde_json::json!({"status": "CHECK"}));
    }
    let data_volume = format!("{}_factory-data", options.project);
    let config_volume = format!("{}_factory-config-core", options.project);
    let bundle_volume = format!("{}_factory-image-bundle", options.project);
    for volume in [&data_volume, &config_volume] {
        let result = host.podman(
            vec!["volume".into(), "exists".into(), volume.clone()],
            "provision destination exists",
        )?;
        if result.success {
            return Err(format!(
                "destination volume {volume} already exists; remove only the disposable copy first"
            ));
        }
    }
    let mut rollback = ProvisionRollback {
        host: &host,
        names: Vec::new(),
        armed: true,
    };
    for (volume, role) in [(&data_volume, "data"), (&config_volume, "config")] {
        require_success(
            host.podman(
                vec![
                    "volume".into(),
                    "create".into(),
                    volume.clone(),
                    "--label".into(),
                    format!("io.factory.e2e.provision={}", options.project),
                    "--label".into(),
                    format!("io.factory.e2e.role={role}"),
                ],
                "provision volume create",
            )?,
            "destination volume create",
        )?;
        rollback.add(volume);
    }
    copy_master_key(&host, &config_volume)?;
    require_success(
        host.compose(
            &[
                "up".into(),
                "-d".into(),
                "init".into(),
                "provider-bundle".into(),
                "dependency-bundle".into(),
                "environment-builder-bundle".into(),
            ],
            "provision-bundles",
        )?,
        "image bundle start",
    )?;
    wait_bundles(&host, &bundle_volume)?;
    require_success(
        host.compose(&["up".into(), "-d".into(), "core".into()], "provision-core")?,
        "Core start",
    )?;
    let mut core = String::new();
    for _ in 0..60 {
        core = host.core_container()?;
        if !core.is_empty() {
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }
    if core.is_empty() {
        return Err("Core container did not start".into());
    }
    wait_core_health(&host, &core)?;
    require_success(
        host.compose(&["stop".into(), "core".into()], "provision-core-stop")?,
        "Core stop",
    )?;
    row_copy(&host, &data_volume)?;
    let stack = [
        "core",
        "runtime",
        "supervisor",
        "worker",
        "verifier",
        "reviewer-functional",
        "reviewer-architecture",
        "reviewer-code-quality",
        "reviewer-security",
        "reviewer-testing",
        "reviewer-operability",
        "git-fixture",
    ];
    let mut up = vec!["up".into(), "-d".into()];
    up.extend(stack.iter().map(|service| service.to_string()));
    require_success(host.compose(&up, "provision-stack")?, "stack start")?;
    core = host.core_container()?;
    if core.is_empty() {
        return Err("Core container did not start".into());
    }
    wait_core_health(&host, &core)?;
    let operator_token = options.run_root.join("operator.token");
    write_operator_token(&host, &core, &operator_token)?;
    destination_preflight(&host, &data_volume)?;
    let lead_fixture = lead_fixture_value(&host)?;
    if lead_fixture != "0" {
        return Err("FACTORY_LEAD_FIXTURE_ASSESSOR must be 0 for the real route".into());
    }
    println!(
        "disposable stack ready: project={} operator_token={}",
        options.project,
        operator_token.display()
    );
    println!("source volumes unchanged. Remove the disposable copy with:");
    println!(
        "  podman compose -p {} -f {}/{} -f {}/compose.real-provider-uat.yaml down -v",
        options.project,
        options.root.display(),
        COMPOSE_FILES[0],
        options.root.display()
    );
    rollback.disarm();
    Ok(serde_json::json!({
        "status": "READY",
        "project": options.project,
        "operatorToken": operator_token.to_string_lossy(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::common::RunRequest;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRunner {
        calls: Mutex<Vec<RunRequest>>,
        fail_bundles: bool,
        digest_missing: bool,
        db_not_migrated: bool,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
            self.calls.lock().unwrap().push(request.clone());
            let joined = request.args.join(" ");
            let stdout = if joined.starts_with("volume exists") {
                if joined.contains("sfe2e-provision-src_") {
                    String::new()
                } else {
                    return Ok(CommandOutput {
                        success: false,
                        code: Some(1),
                        ..CommandOutput::default()
                    });
                }
            } else if joined.starts_with("image exists") {
                String::new()
            } else if joined.starts_with("ps ") && joined.contains("com.docker.compose.service=") {
                let service = joined
                    .split("com.docker.compose.service=")
                    .nth(1)
                    .unwrap_or_default()
                    .split_whitespace()
                    .next()
                    .unwrap_or_default();
                format!("fake_{service}\n")
            } else if joined.starts_with("ps ") {
                String::new()
            } else if joined.starts_with("inspect ") {
                if self.fail_bundles && joined.contains("bundle") {
                    "exited:1\n".to_string()
                } else {
                    "exited:0\n".to_string()
                }
            } else if joined.contains(" config ") || joined.ends_with(" config") {
                "services:\n  core:\n    image: core\nFACTORY_LEAD_FIXTURE_ASSESSOR: '0'\n"
                    .to_string()
            } else if joined.contains("environment-builder.digest") {
                if self.digest_missing {
                    return Ok(CommandOutput {
                        success: false,
                        code: Some(1),
                        ..CommandOutput::default()
                    });
                }
                String::new()
            } else if joined.contains("/src-data") && joined.contains("SOURCE_CHECK_BEGIN") {
                "SOURCE_CHECK_BEGIN\n1\ndeepseek-v4.1-flash|https://opencode.ai/inference/go/openai/v1|1|1|10|10\nok\n".to_string()
            } else if joined.contains("/dst-data") && joined.contains(" sqlite3 ") {
                if self.db_not_migrated {
                    return Ok(CommandOutput {
                        success: false,
                        code: Some(1),
                        stdout: "DEST_SCHEMA_MISSING provider_settings\n".into(),
                        ..CommandOutput::default()
                    });
                }
                "ROW_COPY_OK\nok\n".to_string()
            } else if joined.contains("/dst-data") && joined.contains("pragma_table_info") {
                "1|deepseek-v4.1-flash|https://opencode.ai/inference/go/openai/v1|1|1|10|10\n0\nok\n".to_string()
            } else if joined.contains(" cat /config/operator.token") {
                "test-operator-token\n".to_string()
            } else {
                String::new()
            };
            Ok(CommandOutput {
                success: true,
                code: Some(0),
                stdout,
                stderr: String::new(),
                timed_out: false,
            })
        }
    }

    fn options(label: &str) -> ProvisionOptions {
        let root = std::env::temp_dir().join(format!(
            "factory-provision-root-{label}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("compose.yaml"), "services: {}\n").unwrap();
        fs::write(
            root.join("compose.real-provider-uat.yaml"),
            "services: {}\n",
        )
        .unwrap();
        let run_root = root.join("real-recovery-run");
        ProvisionOptions {
            project: "sfe2e-recovery".into(),
            root: root.clone(),
            run_base: root.clone(),
            run_root,
            source_data_volume: "sfe2e-provision-src_factory-data".into(),
            source_config_volume: "sfe2e-provision-src_factory-config-core".into(),
            tool_image: "localhost/software-factory-dev:local".into(),
            apply: true,
            acknowledge_credential_copy: true,
            tool_user: TOOL_USER.into(),
        }
    }

    fn joined(calls: &[RunRequest]) -> Vec<String> {
        calls.iter().map(|call| call.args.join(" ")).collect()
    }

    #[test]
    fn quiescence_probe_failure_aborts_before_source_check() {
        struct QuiescenceFailRunner {
            calls: Mutex<Vec<String>>,
            timed_out: bool,
        }
        impl CommandRunner for QuiescenceFailRunner {
            fn run(&self, request: &RunRequest) -> Result<CommandOutput> {
                let joined = request.args.join(" ");
                self.calls.lock().unwrap().push(joined.clone());
                if joined.contains("ps") && joined.contains("volume=") {
                    return Ok(CommandOutput {
                        success: false,
                        code: Some(125),
                        stdout: String::new(),
                        stderr: "ps failed".into(),
                        timed_out: self.timed_out,
                    });
                }
                Ok(CommandOutput {
                    success: true,
                    code: Some(0),
                    stdout: String::new(),
                    stderr: String::new(),
                    timed_out: false,
                })
            }
        }
        for timed_out in [false, true] {
            let options = options("quiescence");
            let runner = QuiescenceFailRunner {
                calls: Mutex::new(Vec::new()),
                timed_out,
            };
            let error = run(&options, &runner).unwrap_err();
            assert!(error.contains("cannot verify source volume"), "{error}");
            let calls = runner.calls.lock().unwrap().clone();
            assert!(!calls.iter().any(|call| call.contains("SOURCE_CHECK_BEGIN")));
            assert!(!calls.iter().any(|call| call.contains("/src-data")));
            let _ = fs::remove_dir_all(options.root);
        }
    }

    #[test]
    fn source_binding_rejects_product_and_mismatched_volumes() {
        let mut options = options("source-binding");
        assert_eq!(
            validate_source_binding(&options).unwrap(),
            "sfe2e-provision-src"
        );
        options.source_data_volume = "software-factory_factory-data".into();
        options.source_config_volume = "software-factory_factory-config-core".into();
        assert!(validate_source_binding(&options).is_err());
        options.source_data_volume = "sfe2e-src-a_factory-data".into();
        options.source_config_volume = "sfe2e-src-b_factory-config-core".into();
        assert!(validate_source_binding(&options).is_err());
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn provision_run_root_is_a_strict_non_symlink_child() {
        let base = std::env::temp_dir().join(format!("provision-base-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let child = base.join("real-recovery-run");
        assert_eq!(
            validate_run_root(&child, &base).unwrap(),
            child.canonicalize().unwrap()
        );
        assert!(validate_run_root(&base, &base).is_err());
        let outside = std::env::temp_dir().join("outside-provision-run");
        assert!(validate_run_root(&outside, &base).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, base.join("link")).unwrap();
            assert!(validate_run_root(&base.join("link/child"), &base).is_err());
        }
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn check_is_read_only_and_never_copies_a_row() {
        let mut options = options("check");
        options.apply = false;
        let runner = FakeRunner::default();
        run(&options, &runner).unwrap();
        let calls = joined(&runner.calls.lock().unwrap());
        assert!(
            calls
                .iter()
                .any(|call| call.contains("SOURCE_CHECK_BEGIN") || call.contains("/src-data"))
        );
        assert!(!calls.iter().any(|call| call.contains("/dst-data")));
        assert!(!calls.iter().any(|call| call.contains("up -d init")));
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn apply_runs_bundles_before_core_and_copies_after_migration() {
        let options = options("apply");
        let runner = FakeRunner::default();
        run(&options, &runner).unwrap();
        let calls = joined(&runner.calls.lock().unwrap());
        let bundle = calls
            .iter()
            .position(|call| {
                call.contains(
                    "up -d init provider-bundle dependency-bundle environment-builder-bundle",
                )
            })
            .expect("bundle up");
        let core = calls
            .iter()
            .position(|call| call.contains("up -d core") && !call.contains("runtime"))
            .expect("core up");
        let stop = calls
            .iter()
            .position(|call| call.contains("stop core"))
            .expect("core stop");
        let row = calls
            .iter()
            .position(|call| call.contains("/dst-data") && call.contains("sqlite3"))
            .expect("row copy");
        let stack = calls
            .iter()
            .position(|call| call.contains("up -d core runtime supervisor"))
            .expect("stack up");
        assert!(bundle < core);
        assert!(core < stop);
        assert!(stop < row);
        assert!(row < stack);
        assert!(!calls.iter().any(|call| call.contains("up -d init core")));
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn apply_requires_explicit_credential_copy_acknowledgement() {
        let mut options = options("no-ack");
        options.acknowledge_credential_copy = false;
        let runner = FakeRunner::default();
        let error = run(&options, &runner).unwrap_err();
        assert!(error.contains("--acknowledge-credential-copy"), "{error}");
        assert!(runner.calls.lock().unwrap().is_empty());
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn operator_token_file_is_created_new_and_never_overwritten() {
        let options = options("token-no-overwrite");
        let runner = FakeRunner::default();
        let host = ProvisionHost::new(&options, &runner);
        let path = options.run_root.join("operator.token");
        fs::create_dir_all(&options.run_root).unwrap();
        fs::write(&path, "KEEP").unwrap();
        let error = write_operator_token(&host, "core", &path).unwrap_err();
        assert!(error.contains("create_new"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "KEEP");
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn failed_bundle_aborts_before_core() {
        let options = options("bundle-fail");
        fs::create_dir_all(&options.run_root).unwrap();
        fs::write(options.run_root.join("operator.token"), "synthetic").unwrap();
        let runner = FakeRunner {
            fail_bundles: true,
            ..FakeRunner::default()
        };
        let error = run(&options, &runner).unwrap_err();
        assert!(!options.run_root.join("operator.token").exists());
        assert!(error.contains("image bundle"), "{error}");
        let calls = joined(&runner.calls.lock().unwrap());
        assert!(
            !calls
                .iter()
                .any(|call| call.contains("up -d core") && !call.contains("runtime"))
        );
        assert!(!calls.iter().any(|call| call.contains("/dst-data")));
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn missing_digest_aborts_before_core() {
        let options = options("digest-missing");
        let runner = FakeRunner {
            digest_missing: true,
            ..FakeRunner::default()
        };
        let error = run(&options, &runner).unwrap_err();
        assert!(
            error.contains("environment-builder.digest is missing"),
            "{error}"
        );
        let calls = joined(&runner.calls.lock().unwrap());
        assert!(
            !calls
                .iter()
                .any(|call| call.contains("up -d core") && !call.contains("runtime"))
        );
        let _ = fs::remove_dir_all(options.root);
    }

    #[test]
    fn unmigrated_database_aborts_before_the_stack_starts() {
        let options = options("db");
        let runner = FakeRunner {
            db_not_migrated: true,
            ..FakeRunner::default()
        };
        let error = run(&options, &runner).unwrap_err();
        assert!(
            error.contains("destination provider row copy failed"),
            "{error}"
        );
        let calls = joined(&runner.calls.lock().unwrap());
        assert!(calls.iter().any(|call| call.contains("sqlite3")));
        assert!(!calls.iter().any(|call| call.contains("up -d core runtime")));
        let _ = fs::remove_dir_all(options.root);
    }
}
