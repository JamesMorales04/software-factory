//! Nix/devenv execution helpers for the environment builder.
//!
//! Behavior-preserving port of the retired Python builder's `nix.py`. The
//! builder runs
//! offline for build/check, uses a narrow child environment and records bounded,
//! redacted logs. A container is not isolation certification.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::planning::environment::{EnvironmentBlockerCode, EnvironmentError, ResourceLimits};

use super::disk::DiskBudget;
use super::policy::EnvironmentFile;
use super::process::{CaptureLimits, CommandSpec, run_captured};
use super::util::{
    builder_error, canonical_json, child_environment as filtered_child_environment, redact,
    sha256_json, sha256_text,
};

pub const MAX_LOG_BYTES: usize = 1024 * 1024;
pub const MAX_TAIL_BYTES: usize = 64 * 1024;
pub const MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_CLOSURE_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_CHECK_STREAM_BYTES: usize = 256 * 1024;

const DEFAULT_PATH: &str = "/home/factory/.nix-profile/bin:/nix/var/nix/profiles/default/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

const OFFLINE_MARKERS: &[&str] = &[
    "unable to download",
    "could not resolve host",
    "network is unreachable",
    "temporary failure in name resolution",
    "unable to start any build",
    "cannot fetch",
    "unable to fetch",
];

const SANDBOX_MARKERS: &[&str] = &[
    "auto-disabling sandboxing",
    "kernel namespaces that are required for sandboxing",
    "sandbox-fallback",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosureEntry {
    pub path: String,
    pub nar_hash: String,
    pub nar_size: u64,
    pub deriver: String,
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutput {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Bounded, redacted log with a separately retained diagnostic tail.
pub struct BuildLog {
    path: PathBuf,
    file: fs::File,
    written: usize,
    tail: String,
    truncated: bool,
}

impl BuildLog {
    pub fn new(path: &Path) -> Result<Self, EnvironmentError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot create the build log directory: {error}"),
                )
            })?;
        }
        let file = fs::File::create(path).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot create the build log: {error}"),
            )
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
            written: 0,
            tail: String::new(),
            truncated: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&mut self, text: &str) {
        self.tail.push_str(text);
        if self.tail.len() > MAX_TAIL_BYTES {
            let excess = self.tail.len() - MAX_TAIL_BYTES;
            let mut boundary = excess;
            while boundary < self.tail.len() && !self.tail.is_char_boundary(boundary) {
                boundary += 1;
            }
            self.tail.drain(..boundary);
        }
        if self.written >= MAX_LOG_BYTES {
            self.truncated = true;
            return;
        }
        let encoded = redact(text);
        let remaining = MAX_LOG_BYTES - self.written;
        let data = truncate_utf8(&encoded, remaining);
        let _ = self.file.write_all(data.as_bytes());
        self.written += data.len();
        if data.len() < encoded.len() {
            self.truncated = true;
        }
    }

    pub fn close(&mut self) {
        if self.truncated {
            let _ = self
                .file
                .write_all(b"\n[build log truncated by the Factory builder]\n");
            self.truncated = false;
        }
        let _ = self.file.flush();
    }

    pub fn diagnostic(&self) -> String {
        last_lines(&self.tail, 80, 12_000)
    }
}

impl Drop for BuildLog {
    fn drop(&mut self) {
        self.close();
    }
}

fn truncate_utf8(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut boundary = max_bytes.min(value.len());
    while boundary > 0 && !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    value[..boundary].to_owned()
}

pub fn tail(value: &str, limit: usize) -> String {
    let redacted = redact(value);
    if redacted.len() <= limit {
        return redacted;
    }
    let mut boundary = redacted.len() - limit;
    while boundary < redacted.len() && !redacted.is_char_boundary(boundary) {
        boundary += 1;
    }
    format!("…{}", &redacted[boundary..])
}

pub fn last_lines(value: &str, lines: usize, limit: usize) -> String {
    let redacted = redact(value);
    let selected: Vec<&str> = redacted.lines().rev().take(lines).collect();
    let selected = selected.into_iter().rev().collect::<Vec<_>>().join("\n");
    tail(&selected, limit)
}

pub fn last_nonempty_line(value: &str) -> String {
    for line in redact(value).lines().rev() {
        let line = line.trim();
        if !line.is_empty() {
            return line.chars().take(512).collect();
        }
    }
    String::new()
}

pub fn nix_config(offline: bool, resources: &ResourceLimits) -> String {
    let mut lines = vec![
        "experimental-features = nix-command flakes".to_owned(),
        "sandbox = true".to_owned(),
        "sandbox-fallback = false".to_owned(),
        "build-users-group =".to_owned(),
        "accept-flake-config = false".to_owned(),
        format!("max-jobs = {}", resources.cpu.clamp(1, 8)),
        format!("cores = {}", resources.cpu),
        "warn-dirty = false".to_owned(),
        "keep-going = false".to_owned(),
        "http-connections = 8".to_owned(),
        "trusted-public-keys = cache.nixos.org-1:6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY= devenv.cachix.org-1:w1cLUi8dv3hnoSPGAuibQv+f9TZLr6cv/Hm9XgU50cw=".to_owned(),
    ];
    if offline {
        lines.push("substituters =".to_owned());
        lines.push("connect-timeout = 1".to_owned());
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

pub fn child_environment(
    workspace: &Path,
    cache: &Path,
    offline: bool,
    resources: &ResourceLimits,
    proxy: Option<&str>,
) -> Vec<(String, String)> {
    let home = cache.join("home");
    let tmp = cache.join("tmp");
    let _ = fs::create_dir_all(&home);
    let _ = fs::create_dir_all(&tmp);
    let mut environment: BTreeMap<String, String> = BTreeMap::new();
    environment.insert("PATH".into(), DEFAULT_PATH.into());
    environment.insert("HOME".into(), path_string(&home));
    environment.insert("TMPDIR".into(), path_string(&tmp));
    environment.insert("TMP".into(), path_string(&tmp));
    environment.insert("LANG".into(), "C.UTF-8".into());
    environment.insert("LC_ALL".into(), "C.UTF-8".into());
    environment.insert("NIX_CONFIG".into(), nix_config(offline, resources));
    environment.insert("NIX_PATH".into(), String::new());
    environment.insert("NIX_REMOTE".into(), String::new());
    environment.insert(
        "XDG_CACHE_HOME".into(),
        path_string(&cache.join("xdg-cache")),
    );
    environment.insert(
        "XDG_CONFIG_HOME".into(),
        path_string(&cache.join("xdg-config")),
    );
    environment.insert("XDG_DATA_HOME".into(), path_string(&cache.join("xdg-data")));
    environment.insert(
        "XDG_STATE_HOME".into(),
        path_string(&cache.join("xdg-state")),
    );
    environment.insert("DEVENV_ROOT".into(), path_string(workspace));
    environment.insert(
        "DEVENV_STATE".into(),
        path_string(&workspace.join(".devenv")),
    );
    environment.insert(
        "DEVENV_DOTFILE".into(),
        path_string(&workspace.join(".devenv")),
    );
    environment.insert(
        "DEVENV_OFFLINE".into(),
        if offline { "1" } else { "0" }.into(),
    );
    environment.insert("npm_config_cache".into(), path_string(&cache.join("npm")));
    environment.insert(
        "npm_config_offline".into(),
        if offline { "true" } else { "false" }.into(),
    );
    for name in [
        "FACTORY_ENVIRONMENT_BUILDER_IMAGE",
        "FACTORY_ENVIRONMENT_BUILDER_DIGEST",
        "FACTORY_ENVIRONMENT_BUILDER_PLATFORM",
        "FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION",
        "FACTORY_ENVIRONMENT_NIX_VERSION",
        "FACTORY_ENVIRONMENT_DEVENV_VERSION",
        "FACTORY_ENVIRONMENT_BUILDER_REQUEST_ID",
        "CHROMIUM_EXE",
        "FACTORY_PLAYWRIGHT_CORE",
    ] {
        if let Ok(value) = std::env::var(name) {
            environment.insert(name.to_owned(), value);
        }
    }
    if let Some(proxy) = proxy {
        for name in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            environment.insert(name.to_owned(), proxy.to_owned());
        }
        environment.insert("NO_PROXY".into(), "127.0.0.1,localhost".into());
        environment.insert("no_proxy".into(), "127.0.0.1,localhost".into());
        environment.insert("npm_config_proxy".into(), proxy.to_owned());
        environment.insert("npm_config_https_proxy".into(), proxy.to_owned());
    }
    if !environment
        .get("PATH")
        .is_some_and(|path| path.contains("/home/factory/.nix-profile/bin"))
    {
        let path = environment.get("PATH").cloned().unwrap_or_default();
        environment.insert(
            "PATH".into(),
            format!("/home/factory/.nix-profile/bin:{path}"),
        );
    }
    environment.into_iter().collect()
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn command_spec<'a>(
    argv: &'a [String],
    cwd: Option<&'a Path>,
    env: Option<&'a [(String, String)]>,
    timeout: Duration,
    limits: CaptureLimits,
) -> CommandSpec<'a> {
    CommandSpec {
        argv,
        cwd,
        env,
        timeout,
        limits,
    }
}

fn failure_reason(diagnostics: &str) -> String {
    for line in diagnostics.lines() {
        if let Some(rest) = line.strip_prefix("error:") {
            return rest.trim().to_owned();
        }
    }
    let line = last_nonempty_line(diagnostics);
    if line.is_empty() {
        "no diagnostic was emitted".into()
    } else {
        line
    }
}

fn read_cgroup_oom_kills() -> Option<u64> {
    let text = fs::read_to_string("/sys/fs/cgroup/memory.events").ok()?;
    for line in text.lines() {
        let (key, value) = line.split_once(' ')?;
        if key == "oom_kill" {
            return value.trim().parse().ok();
        }
    }
    None
}

pub fn nix_eval_json(
    expression: &str,
    env: &[(String, String)],
    timeout: Duration,
    log: &mut BuildLog,
    failure_code: EnvironmentBlockerCode,
) -> Result<Value, EnvironmentError> {
    let argv = vec![
        "nix".to_owned(),
        "eval".to_owned(),
        "--json".to_owned(),
        "--expr".to_owned(),
        expression.to_owned(),
    ];
    let oom_before = read_cgroup_oom_kills();
    let captured = run_captured(&command_spec(
        &argv,
        None,
        Some(env),
        timeout,
        CaptureLimits {
            stdout: MAX_CLOSURE_OUTPUT_BYTES,
            stderr: MAX_TOOL_OUTPUT_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    ))
    .map_err(|error| builder_error(failure_code, format!("cannot start nix eval: {error}")))?;
    let oom_after = read_cgroup_oom_kills();
    let rendered = String::from_utf8_lossy(&captured.stdout).into_owned();
    let diagnostics = String::from_utf8_lossy(&captured.stderr).into_owned();
    log.write(&format!(
        "$ nix eval --json --expr <package metadata>\n[stdout]\n{rendered}\n[stderr]\n{diagnostics}"
    ));
    if captured.stdout_truncated {
        return Err(builder_error(
            failure_code,
            "package metadata evaluation output exceeds its bound",
        ));
    }
    if captured.returncode < 0 {
        let signal = -captured.returncode;
        let reason = failure_reason(&diagnostics);
        let detail = if reason == "no diagnostic was emitted" {
            String::new()
        } else {
            format!("; diagnostic: {reason}")
        };
        let oom_confirmed = signal == libc::SIGKILL
            && oom_before.is_some()
            && oom_after.is_some()
            && oom_after > oom_before;
        if oom_confirmed {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentResourceLimit,
                format!(
                    "package metadata evaluation was terminated by signal {signal} (exit {}) after cgroup oom_kill{detail}",
                    captured.returncode
                ),
            ));
        }
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!(
                "package metadata evaluation was terminated by signal {signal} (exit {}) without OOM evidence{detail}",
                captured.returncode
            ),
        ));
    }
    if captured.returncode != 0 {
        return Err(builder_error(
            failure_code,
            format!(
                "package metadata evaluation exited {}: {}",
                captured.returncode,
                failure_reason(&diagnostics)
            ),
        ));
    }
    serde_json::from_str(&rendered).map_err(|error| {
        builder_error(
            failure_code,
            format!("package metadata evaluation returned invalid JSON: {error}"),
        )
    })
}

pub fn nix_parse(
    content: &str,
    filename: &str,
    timeout: Duration,
) -> Result<String, EnvironmentError> {
    let path = std::env::temp_dir().join(format!("factory-parse-{}.nix", uuid::Uuid::new_v4()));
    fs::write(&path, content).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("cannot write the Nix parse input: {error}"),
        )
    })?;
    let result = (|| {
        let argv = vec![
            "nix-instantiate".to_owned(),
            "--parse".to_owned(),
            path_string(&path),
        ];
        let environment = filtered_child_environment();
        let captured = run_captured(&command_spec(
            &argv,
            None,
            Some(environment.as_slice()),
            timeout,
            CaptureLimits {
                stdout: MAX_CLOSURE_OUTPUT_BYTES,
                stderr: MAX_TOOL_OUTPUT_BYTES,
                stderr_retain_tail: true,
                ..CaptureLimits::default()
            },
        ))
        .map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("cannot start nix-instantiate: {error}"),
            )
        })?;
        let diagnostics = String::from_utf8_lossy(&captured.stderr).into_owned();
        if captured.stdout_truncated || captured.stderr_truncated {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!("{filename} parse output exceeds its bound"),
            ));
        }
        if captured.returncode != 0 {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                format!(
                    "{filename} does not parse as Nix: {}",
                    tail(&diagnostics, 2_000)
                ),
            ));
        }
        Ok(String::from_utf8_lossy(&captured.stdout).into_owned())
    })();
    let _ = fs::remove_file(&path);
    result
}

pub fn closure_manifest(roots: &[String]) -> Result<Vec<ClosureEntry>, EnvironmentError> {
    if roots.is_empty() {
        return Ok(Vec::new());
    }
    let mut argv = vec![
        "nix".to_owned(),
        "path-info".to_owned(),
        "--json".to_owned(),
        "--recursive".to_owned(),
        "--offline".to_owned(),
    ];
    argv.extend(roots.iter().cloned());
    let environment = filtered_child_environment();
    let captured = run_captured(&command_spec(
        &argv,
        None,
        Some(environment.as_slice()),
        Duration::from_secs(300),
        CaptureLimits {
            stdout: MAX_CLOSURE_OUTPUT_BYTES,
            stderr: MAX_TOOL_OUTPUT_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    ))
    .map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot start nix path-info: {error}"),
        )
    })?;
    if captured.stdout_truncated {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "environment closure manifest exceeds its bound",
        ));
    }
    if captured.returncode != 0 {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!(
                "cannot read the environment closure: {}",
                tail(&String::from_utf8_lossy(&captured.stderr), 2_000)
            ),
        ));
    }
    let raw: Value = serde_json::from_slice(&captured.stdout).map_err(|_| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "nix path-info returned invalid JSON",
        )
    })?;
    let Some(object) = raw.as_object() else {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            "nix path-info returned an invalid closure document",
        ));
    };
    let mut entries = Vec::with_capacity(object.len());
    let mut sorted: Vec<(&String, &Value)> = object.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(right.0));
    for (path, info) in sorted {
        let Some(info) = info.as_object() else {
            continue;
        };
        let references = info
            .get("references")
            .and_then(Value::as_array)
            .map(|references| {
                let mut values: Vec<String> = references
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                values.sort();
                values
            })
            .unwrap_or_default();
        entries.push(ClosureEntry {
            path: path.clone(),
            nar_hash: info
                .get("narHash")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            nar_size: info.get("narSize").and_then(Value::as_u64).unwrap_or(0),
            deriver: info
                .get("deriver")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            references,
        });
    }
    Ok(entries)
}

pub fn closure_manifest_sha256(manifest: &[ClosureEntry]) -> Result<String, EnvironmentError> {
    sha256_json(manifest).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot hash the environment closure: {error}"),
        )
    })
}

pub fn environment_digest(
    spec_sha256: &str,
    platform: &str,
    root: &str,
    manifest: &[ClosureEntry],
    sbom_sha256: &str,
) -> Result<String, EnvironmentError> {
    let content = serde_json::json!({
        "specSha256": spec_sha256,
        "platform": platform,
        "storePath": root,
        "closure": manifest,
        "sbomSha256": sbom_sha256,
    });
    sha256_json(&content).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot hash the environment output: {error}"),
        )
    })
}

pub fn environment_command(workspace: &Path, argv: &[String], offline: bool) -> Vec<String> {
    let devenv = workspace.join("devenv.nix").is_file() || workspace.join("devenv.yaml").is_file();
    let mut command = if devenv {
        let mut command = vec!["devenv".to_owned(), "shell".to_owned()];
        if offline {
            command.push("--offline".to_owned());
        }
        command.push("--".to_owned());
        command
    } else {
        let mut command = vec!["nix".to_owned(), "develop".to_owned()];
        if offline {
            command.push("--offline".to_owned());
        }
        command.push(".#default".to_owned());
        command.push("--command".to_owned());
        command
    };
    command.extend(argv.iter().cloned());
    command
}

// Command context is an explicit, frozen parameter list mirrored from the Python
// builder contract; grouping it into a struct would obscure the parity mapping.
#[allow(clippy::too_many_arguments)]
pub fn run_logged(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    timeout: Duration,
    log: &mut BuildLog,
    failure_code: EnvironmentBlockerCode,
    offline: bool,
    allow_exit: &[i32],
    disk_budget: Option<&DiskBudget>,
) -> Result<(), EnvironmentError> {
    log.write(&format!("$ {}\n", argv.join(" ")));
    let captured = run_captured(&command_spec(
        argv,
        Some(cwd),
        Some(env),
        timeout,
        CaptureLimits {
            stdout: MAX_LOG_BYTES,
            stderr: MAX_LOG_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    ))
    .map_err(|error| {
        builder_error(
            failure_code,
            format!(
                "cannot start {}: {error}",
                argv.first().map(String::as_str).unwrap_or("command")
            ),
        )
    })?;
    let stdout = String::from_utf8_lossy(&captured.stdout);
    let stderr = String::from_utf8_lossy(&captured.stderr);
    log.write(&stdout);
    log.write(&stderr);
    if let Some(budget) = disk_budget {
        budget.check()?;
    }
    if captured.timed_out {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildTimeout,
            format!(
                "environment command exceeded its {}s wall-clock bound",
                timeout.as_secs()
            ),
        ));
    }
    if captured.returncode != 0 && !allow_exit.contains(&captured.returncode) {
        let diagnostic = log.diagnostic();
        let lowered = diagnostic.to_lowercase();
        if offline
            && OFFLINE_MARKERS
                .iter()
                .any(|marker| lowered.contains(*marker))
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentNetworkDenied,
                "the offline build needs a store path that the broker did not prefetch",
            ));
        }
        return Err(builder_error(
            failure_code,
            format!(
                "environment command exited {}: {diagnostic}",
                captured.returncode
            ),
        ));
    }
    Ok(())
}

pub fn check_command_available(
    workspace: &Path,
    cache: &Path,
    executable: &str,
    offline: bool,
    resources: &ResourceLimits,
    timeout: Duration,
    proxy: Option<&str>,
) -> Result<(bool, String), EnvironmentError> {
    let env = child_environment(workspace, cache, offline, resources, proxy);
    let script = "p=$(command -v \"$1\") || exit 1; case \"$p\" in /*) ;; *) exit 1;; esac; test -x \"$p\" && printf \"%s\" \"$p\"";
    let argv = environment_command(
        workspace,
        &[
            "sh".to_owned(),
            "-c".to_owned(),
            script.to_owned(),
            "sh".to_owned(),
            executable.to_owned(),
        ],
        offline,
    );
    let captured = run_captured(&command_spec(
        &argv,
        Some(workspace),
        Some(env.as_slice()),
        timeout,
        CaptureLimits {
            stdout: MAX_TOOL_OUTPUT_BYTES,
            stderr: MAX_TOOL_OUTPUT_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    ))
    .map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentPlanInvalid,
            format!("cannot start the executable probe: {error}"),
        )
    })?;
    let stdout = String::from_utf8_lossy(&captured.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&captured.stderr).into_owned();
    let output = format!("{stdout}{stderr}");
    if captured.stdout_truncated || captured.stderr_truncated {
        return Ok((false, tail(&output, 2_000)));
    }
    Ok((
        captured.returncode == 0 && !stdout.trim().is_empty(),
        tail(&output, 2_000),
    ))
}

// Command context is an explicit, frozen parameter list mirrored from the Python
// builder contract; grouping it into a struct would obscure the parity mapping.
#[allow(clippy::too_many_arguments)]
pub fn realize_environment(
    workspace: &Path,
    cache: &Path,
    offline: bool,
    resources: &ResourceLimits,
    timeout: Duration,
    log: &mut BuildLog,
    proxy: Option<&str>,
    disk_budget: Option<&DiskBudget>,
) -> Result<String, EnvironmentError> {
    let env = child_environment(workspace, cache, offline, resources, proxy);
    let devenv = workspace.join("devenv.nix").is_file() || workspace.join("devenv.yaml").is_file();
    let command = if devenv {
        environment_command(workspace, &["true".to_owned()], offline)
    } else {
        let mut command = vec!["nix".to_owned(), "develop".to_owned()];
        if offline {
            command.push("--offline".to_owned());
        }
        command.extend([
            ".#default".to_owned(),
            "--profile".to_owned(),
            path_string(&cache.join("profile")),
            "--command".to_owned(),
            "true".to_owned(),
        ]);
        command
    };
    run_logged(
        &command,
        workspace,
        &env,
        timeout,
        log,
        EnvironmentBlockerCode::EnvironmentBuildFailed,
        offline,
        &[],
        disk_budget,
    )?;
    for candidate in [
        workspace.join(".devenv/gc/shell"),
        workspace.join(".devenv/profile"),
        cache.join("profile"),
    ] {
        if candidate.exists() || candidate.symlink_metadata().is_ok() {
            let resolved = fs::canonicalize(&candidate).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot resolve the realised environment: {error}"),
                )
            })?;
            let resolved = path_string(&resolved);
            if resolved.starts_with("/nix/store/") {
                let diagnostic = log.diagnostic();
                if SANDBOX_MARKERS
                    .iter()
                    .any(|marker| diagnostic.contains(*marker))
                {
                    return Err(builder_error(
                        EnvironmentBlockerCode::EnvironmentSandboxDenied,
                        "Nix disabled or bypassed its sandbox",
                    ));
                }
                return Ok(resolved);
            }
        }
    }
    Err(builder_error(
        EnvironmentBlockerCode::EnvironmentBuildFailed,
        "the environment did not produce a content-addressed store path",
    ))
}

// Command context is an explicit, frozen parameter list mirrored from the Python
// builder contract; grouping it into a struct would obscure the parity mapping.
#[allow(clippy::too_many_arguments)]
fn check_command_argv(workspace: &Path, cwd: &Path, argv: &[String]) -> Vec<String> {
    let mut command_argv = argv.to_vec();
    if fs::canonicalize(cwd).ok() != fs::canonicalize(workspace).ok() {
        let mut prefixed = vec!["env".to_owned(), "-C".to_owned(), path_string(cwd)];
        prefixed.extend(command_argv);
        command_argv = prefixed;
    }
    command_argv
}

#[allow(clippy::too_many_arguments)]
fn execute_check(
    command: &[String],
    env: &[(String, String)],
    workspace: &Path,
    timeout: Duration,
    log: &mut BuildLog,
    expect_exit: i32,
    disk_budget: Option<&DiskBudget>,
) -> Result<CheckOutput, EnvironmentError> {
    log.write(&format!("$ {}\n", command.join(" ")));
    let captured = run_captured(&command_spec(
        command,
        Some(workspace),
        Some(env),
        timeout,
        CaptureLimits {
            stdout: MAX_CHECK_STREAM_BYTES,
            stderr: MAX_CHECK_STREAM_BYTES,
            stderr_retain_tail: true,
            ..CaptureLimits::default()
        },
    ))
    .map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!(
                "cannot start {}: {error}",
                command.first().map(String::as_str).unwrap_or("check")
            ),
        )
    })?;
    if let Some(budget) = disk_budget {
        budget.check()?;
    }
    if captured.timed_out {
        return Err(builder_error(
            EnvironmentBlockerCode::EnvironmentBuildTimeout,
            format!(
                "environment check exceeded its {}s wall-clock bound",
                timeout.as_secs()
            ),
        ));
    }
    let stdout = String::from_utf8_lossy(&captured.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&captured.stderr).into_owned();
    log.write(&stdout);
    if !stderr.is_empty() {
        log.write(&stderr);
    }
    if captured.returncode != 0 && captured.returncode != expect_exit {
        let diagnostic = log.diagnostic().to_lowercase();
        if OFFLINE_MARKERS
            .iter()
            .any(|marker| diagnostic.contains(*marker))
        {
            return Err(builder_error(
                EnvironmentBlockerCode::EnvironmentNetworkDenied,
                "the offline check needs a store path that the broker did not prefetch",
            ));
        }
    }
    Ok(CheckOutput {
        returncode: captured.returncode,
        stdout,
        stderr,
        stdout_truncated: captured.stdout_truncated,
        stderr_truncated: captured.stderr_truncated,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn run_check(
    workspace: &Path,
    cache: &Path,
    cwd: &Path,
    argv: &[String],
    timeout: Duration,
    resources: &ResourceLimits,
    log: &mut BuildLog,
    expect_exit: i32,
    disk_budget: Option<&DiskBudget>,
) -> Result<CheckOutput, EnvironmentError> {
    run_check_with_path(
        workspace,
        cache,
        cwd,
        argv,
        timeout,
        resources,
        log,
        expect_exit,
        disk_budget,
        &[],
    )
}

#[allow(clippy::too_many_arguments)]
pub fn run_check_with_path(
    workspace: &Path,
    cache: &Path,
    cwd: &Path,
    argv: &[String],
    timeout: Duration,
    resources: &ResourceLimits,
    log: &mut BuildLog,
    expect_exit: i32,
    disk_budget: Option<&DiskBudget>,
    tool_bin_paths: &[String],
) -> Result<CheckOutput, EnvironmentError> {
    let mut env = child_environment(workspace, cache, true, resources, None);
    if !tool_bin_paths.is_empty()
        && let Some((_, path)) = env.iter_mut().find(|(name, _)| name == "PATH")
    {
        let overlay = tool_bin_paths.join(":");
        *path = format!("{overlay}:{path}");
    }
    let command_argv = check_command_argv(workspace, cwd, argv);
    let command = environment_command(workspace, &command_argv, true);
    execute_check(
        &command,
        env.as_slice(),
        workspace,
        timeout,
        log,
        expect_exit,
        disk_budget,
    )
}

const WORKSPACE_IGNORE: &[&str] = &[
    ".git",
    ".devenv",
    ".devenv.flake.nix",
    "devenv.local.nix",
    "devenv.local.yaml",
    "devenv.local.yml",
    "flake.local.nix",
    ".envrc",
];

pub fn prepare_workspace(
    source: &Path,
    destination: &Path,
    reuse: bool,
) -> Result<(), EnvironmentError> {
    if reuse && destination.is_dir() && destination.join(".devenv").exists() {
        return Ok(());
    }
    if destination.exists() {
        fs::remove_dir_all(destination).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot replace the build workspace: {error}"),
            )
        })?;
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot create the build workspace parent: {error}"),
            )
        })?;
    }
    copy_tree(source, destination)?;
    Ok(())
}

fn copy_tree(source: &Path, destination: &Path) -> Result<(), EnvironmentError> {
    fs::create_dir_all(destination).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot create the build workspace: {error}"),
        )
    })?;
    let entries = fs::read_dir(source).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot read the project workspace: {error}"),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot read the project workspace: {error}"),
            )
        })?;
        let name = entry.file_name();
        let name_text = name.to_string_lossy();
        if WORKSPACE_IGNORE
            .iter()
            .any(|ignored| name_text.as_ref() == *ignored)
        {
            continue;
        }
        let source_path = entry.path();
        let destination_path = destination.join(&name);
        let metadata = fs::symlink_metadata(&source_path).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot inspect {}: {error}", source_path.display()),
            )
        })?;
        if metadata.file_type().is_symlink() {
            let target = fs::read_link(&source_path).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot read workspace symlink: {error}"),
                )
            })?;
            std::os::unix::fs::symlink(target, &destination_path).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot copy workspace symlink: {error}"),
                )
            })?;
        } else if metadata.is_dir() {
            copy_tree(&source_path, &destination_path)?;
        } else {
            fs::copy(&source_path, &destination_path).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot copy workspace file: {error}"),
                )
            })?;
        }
    }
    Ok(())
}

pub fn write_environment_files(
    workspace: &Path,
    files: &[EnvironmentFile],
) -> Result<(), EnvironmentError> {
    for file in files {
        let target = workspace.join(&file.path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                builder_error(
                    EnvironmentBlockerCode::EnvironmentBuildFailed,
                    format!("cannot create environment file directory: {error}"),
                )
            })?;
        }
        fs::write(&target, &file.content).map_err(|error| {
            builder_error(
                EnvironmentBlockerCode::EnvironmentBuildFailed,
                format!("cannot write environment file {}: {error}", file.path),
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o644));
        }
    }
    for name in [
        "devenv.local.nix",
        "devenv.local.yaml",
        "devenv.local.yml",
        "flake.local.nix",
    ] {
        let candidate = workspace.join(name);
        if candidate.exists() || candidate.symlink_metadata().is_ok() {
            let _ = fs::remove_file(candidate);
        }
    }
    Ok(())
}

pub fn canonical_manifest_text(manifest: &[ClosureEntry]) -> Result<String, EnvironmentError> {
    canonical_json(manifest).map_err(|error| {
        builder_error(
            EnvironmentBlockerCode::EnvironmentBuildFailed,
            format!("cannot serialize the environment closure: {error}"),
        )
    })
}

pub fn manifest_path(manifest: &[ClosureEntry]) -> Result<String, EnvironmentError> {
    Ok(sha256_text(&canonical_manifest_text(manifest)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nix_config_is_offline_and_bounded() {
        let resources = ResourceLimits::default();
        let online = nix_config(false, &resources);
        assert!(online.contains("sandbox = true"));
        assert!(online.contains("max-jobs = 2"));
        assert!(!online.contains("substituters ="));
        let offline = nix_config(true, &resources);
        assert!(offline.contains("substituters ="));
        assert!(offline.contains("connect-timeout = 1"));
    }

    #[test]
    fn environment_command_uses_devenv_when_present() {
        let directory = std::env::temp_dir().join(format!("factory-nix-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("devenv.nix"), "{}").unwrap();
        let command = environment_command(&directory, &["true".to_owned()], true);
        assert_eq!(command[0], "devenv");
        assert_eq!(command[1], "shell");
        assert_eq!(command[2], "--offline");
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn digest_is_deterministic() {
        let manifest = vec![ClosureEntry {
            path: "/nix/store/a".into(),
            nar_hash: "sha256-a".into(),
            nar_size: 1,
            deriver: String::new(),
            references: Vec::new(),
        }];
        let first =
            environment_digest("a", "x86_64-linux", "/nix/store/a", &manifest, "b").unwrap();
        let second =
            environment_digest("a", "x86_64-linux", "/nix/store/a", &manifest, "b").unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
    }

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("factory-nix-{label}-{}", uuid::Uuid::new_v4()))
    }

    fn test_environment(workspace: &Path, cache: &Path) -> Vec<(String, String)> {
        child_environment(workspace, cache, true, &ResourceLimits::default(), None)
    }

    #[test]
    fn check_preserves_exit_code_and_streams() {
        let root = test_root("check-streams");
        let workspace = root.join("workspace");
        let cache = root.join("cache");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let command = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "printf 'compile failed\\n'; printf 'compiler error\\n' >&2; exit 101".to_owned(),
        ];
        let mut log = BuildLog::new(&cache.join("check.log")).unwrap();
        let output = execute_check(
            &command,
            &test_environment(&workspace, &cache),
            &workspace,
            Duration::from_secs(10),
            &mut log,
            0,
            None,
        )
        .unwrap();
        assert_eq!(output.returncode, 101);
        assert_eq!(output.stdout, "compile failed\n");
        assert_eq!(output.stderr, "compiler error\n");
        assert!(!output.stdout_truncated);
        assert!(!output.stderr_truncated);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn check_runs_in_the_requested_working_directory() {
        let root = test_root("check-cwd");
        let workspace = root.join("workspace");
        let subdir = workspace.join("projects/node");
        let cache = root.join("cache");
        fs::create_dir_all(&subdir).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let argv = check_command_argv(
            &workspace,
            &subdir,
            &["sh".to_owned(), "-c".to_owned(), "pwd".to_owned()],
        );
        assert_eq!(argv[0], "env");
        assert_eq!(argv[1], "-C");
        assert_eq!(argv[2], subdir.to_string_lossy());
        let mut log = BuildLog::new(&cache.join("check.log")).unwrap();
        let output = execute_check(
            &argv,
            &test_environment(&workspace, &cache),
            &workspace,
            Duration::from_secs(10),
            &mut log,
            0,
            None,
        )
        .unwrap();
        let expected_cwd = fs::canonicalize(&subdir)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(output.stdout.trim(), expected_cwd);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn check_timeout_is_a_typed_builder_error() {
        let root = test_root("check-timeout");
        let workspace = root.join("workspace");
        let cache = root.join("cache");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let command = vec!["sleep".to_owned(), "5".to_owned()];
        let mut log = BuildLog::new(&cache.join("check.log")).unwrap();
        let error = execute_check(
            &command,
            &test_environment(&workspace, &cache),
            &workspace,
            Duration::from_millis(50),
            &mut log,
            0,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, EnvironmentBlockerCode::EnvironmentBuildTimeout);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn offline_check_sets_the_npm_offline_cache() {
        let root = test_root("check-offline");
        let workspace = root.join("workspace");
        let cache = root.join("cache");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let offline = test_environment(&workspace, &cache)
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            offline.get("npm_config_offline").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            offline.get("npm_config_cache").map(String::as_str),
            Some(cache.join("npm").to_string_lossy().as_ref())
        );
        assert_eq!(
            offline.get("HOME").map(String::as_str),
            Some(cache.join("home").to_string_lossy().as_ref())
        );
        assert!(
            offline
                .get("NIX_CONFIG")
                .unwrap()
                .contains("substituters =\n")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn offline_check_maps_a_fetch_failure_to_network_denied() {
        let root = test_root("check-network");
        let workspace = root.join("workspace");
        let cache = root.join("cache");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let command = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "printf 'error: unable to download source\\n' >&2; exit 1".to_owned(),
        ];
        let mut log = BuildLog::new(&cache.join("check.log")).unwrap();
        let error = execute_check(
            &command,
            &test_environment(&workspace, &cache),
            &workspace,
            Duration::from_secs(10),
            &mut log,
            0,
            None,
        )
        .unwrap_err();
        assert_eq!(error.code, EnvironmentBlockerCode::EnvironmentNetworkDenied);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn prepare_workspace_copies_the_candidate_and_drops_build_state() {
        let root = test_root("prepare-workspace");
        let source = root.join("candidate");
        let destination = root.join("run/check-workspace");
        fs::create_dir_all(source.join(".git")).unwrap();
        fs::create_dir_all(source.join("projects/node")).unwrap();
        fs::write(source.join("package.json"), "{}\n").unwrap();
        fs::write(source.join("projects/node/index.js"), "ok\n").unwrap();
        fs::write(source.join("devenv.local.nix"), "stale\n").unwrap();
        fs::create_dir_all(destination.join(".devenv")).unwrap();
        fs::write(destination.join("stale.txt"), "stale\n").unwrap();
        prepare_workspace(&source, &destination, false).unwrap();
        assert!(destination.join("package.json").is_file());
        assert!(destination.join("projects/node/index.js").is_file());
        assert!(!destination.join(".git").exists());
        assert!(!destination.join("devenv.local.nix").exists());
        assert!(!destination.join("stale.txt").exists());
        let _ = fs::remove_dir_all(root);
    }
}
