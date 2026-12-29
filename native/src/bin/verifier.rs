//! Independent verifier process.
//!
//! Fetches a candidate inspection from Core, re-verifies Git identity and
//! candidate scope in a clean worktree, executes the frozen ActionSpec checks
//! with a cleared environment and submits a candidate-bound verifier receipt.
//! It does not trust the Worker's claim and does not start a provider session.
//!
//! This is TRUSTED_LOCAL verification. It is not process, filesystem, network or
//! credential isolation and does not provide independent certification.

use std::{
    collections::HashSet, env, ffi::OsString, fmt, io, path::Path, process::Stdio, time::Duration,
};

#[cfg(debug_assertions)]
use std::path::PathBuf;

use factory_native::db::CandidateInspection;
use factory_native::execution::{
    BoundedOutput, BrokerVolumes, RootlessPodmanVolumes, VolumeBackend,
};
use factory_native::lead::SpecCheck;
use factory_native::runtime_broker::{
    EnvironmentCheckRequest, EnvironmentCheckResult, EnvironmentCheckSpec, ResourceOwner,
};
#[cfg(all(debug_assertions, feature = "test-support"))]
use factory_native::runtime_broker::{EnvironmentCheckStatus, bounded_check_diagnostic};
use factory_native::workspace::{self, AttemptWorkspace, WorkspaceAllocator, WorkspaceError};
use factory_native::workspace_archive;
use serde_json::json;
#[cfg(test)]
use tokio::io::{AsyncRead, AsyncReadExt};
use uuid::Uuid;

macro_rules! log_line {
    ($($arg:tt)*) => {
        eprintln!("{}", factory_native::telemetry::redact(&format!($($arg)*)));
    };
}

const MAX_GIT_STREAM_BYTES: usize = 1024 * 1024;

const GIT_CONTEXT_VARIABLES: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
];

const GIT_OVERRIDES: [&str; 6] = [
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "commit.gpgsign=false",
];

const GIT_ENVIRONMENT: [(&str, &str); 12] = [
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_GRAFT_FILE", "/dev/null"),
    ("GIT_CONFIG_COUNT", "3"),
    ("GIT_CONFIG_KEY_0", "core.hooksPath"),
    ("GIT_CONFIG_VALUE_0", "/dev/null"),
    ("GIT_CONFIG_KEY_1", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_1", "false"),
    ("GIT_CONFIG_KEY_2", "commit.gpgsign"),
    ("GIT_CONFIG_VALUE_2", "false"),
    ("GIT_TERMINAL_PROMPT", "0"),
];

#[derive(Debug)]
enum VerificationError {
    Infrastructure(String),
    Check(String),
}

impl fmt::Display for VerificationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Infrastructure(message) | Self::Check(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for VerificationError {}

/// Validate the frozen acceptance oracle carried by an inspection and return
/// its canonical digest. An invalid, empty or mismatched oracle fails closed.
fn oracle_digest_for_inspection(inspection: &CandidateInspection) -> Result<String, String> {
    let Some(oracle) = inspection.acceptance_oracle.as_ref() else {
        return Ok(String::new());
    };
    if oracle.digest.trim().is_empty() {
        return Err("acceptance oracle is missing its digest".into());
    }
    oracle
        .validate()
        .map_err(|error| format!("acceptance oracle is invalid: {error}"))?;
    if oracle.action_id != inspection.action_id
        || !oracle
            .base_commit
            .eq_ignore_ascii_case(&inspection.base_commit)
        || oracle.project_id != inspection.action_spec.project_id
    {
        return Err("acceptance oracle identity does not match the candidate".into());
    }
    oracle
        .frozen_digest()
        .map_err(|error| format!("acceptance oracle digest is invalid: {error}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangedPathModes {
    path: String,
    old_mode: String,
    new_mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ScopeViolation {
    Empty,
    Inconsistent,
    UnsafePath(String),
    TypeChange(String),
    OutsideAllowedPaths(String),
    ExcludedPath(String),
}

impl fmt::Display for ScopeViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("candidate contains no changed paths"),
            Self::Inconsistent => formatter.write_str("candidate diff metadata is inconsistent"),
            Self::UnsafePath(path) => {
                write!(formatter, "candidate changed an unsafe path: {path:?}")
            }
            Self::TypeChange(path) => write!(
                formatter,
                "candidate changed a symlink or gitlink path: {path:?}"
            ),
            Self::OutsideAllowedPaths(path) => write!(
                formatter,
                "candidate changed a path outside the frozen allowed paths: {path:?}"
            ),
            Self::ExcludedPath(path) => write!(
                formatter,
                "candidate changed a path excluded by the project path policy: {path:?}"
            ),
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    harden_process_git_environment();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

struct VerifierConfig {
    core: reqwest::Url,
    token: String,
    principal: String,
    workspace_root: String,
    client: reqwest::Client,
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let core = env::var("FACTORY_CORE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into());
    let config = VerifierConfig {
        core: validated_core_url(&core)?,
        token: factory_native::secrets::required("FACTORY_VERIFIER_TOKEN")?,
        principal: env::var("FACTORY_VERIFIER_PRINCIPAL")
            .unwrap_or_else(|_| "verifier-process".into()),
        workspace_root: env::var("FACTORY_VERIFIER_WORKSPACE")
            .map_err(|_| "FACTORY_VERIFIER_WORKSPACE required")?,
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?,
    };
    if env::var("FACTORY_VERIFIER_WATCH").as_deref() == Ok("1") {
        return watch(&config).await;
    }
    let candidate_id =
        env::var("FACTORY_CANDIDATE_ID").map_err(|_| "FACTORY_CANDIDATE_ID required")?;
    run_candidate(&config, &candidate_id).await
}

async fn watch(config: &VerifierConfig) -> Result<(), Box<dyn std::error::Error>> {
    log_line!("verifier watch mode: polling Core for candidate-bound verification work");
    loop {
        let response = config
            .client
            .get(config.core.join("quality/pending")?)
            .bearer_auth(&config.token)
            .query(&[("role", "verifier")])
            .send()
            .await;
        let candidates = match response {
            Ok(response) if response.status().is_success() => {
                match response.json::<serde_json::Value>().await {
                    Ok(body) => body
                        .get("candidates")
                        .and_then(serde_json::Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(serde_json::Value::as_str)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                    Err(error) => {
                        log_line!("verifier watch: unreadable pending response: {error}");
                        Vec::new()
                    }
                }
            }
            Ok(response) => {
                log_line!(
                    "verifier watch: Core pending query returned {}",
                    response.status()
                );
                Vec::new()
            }
            Err(error) => {
                log_line!("verifier watch: Core is unavailable: {error}");
                Vec::new()
            }
        };
        if candidates.is_empty() {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        for candidate_id in candidates {
            match run_candidate(config, &candidate_id).await {
                Ok(()) => {}
                Err(error) => {
                    log_line!("verifier watch: candidate {candidate_id} failed: {error}");
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
        }
    }
}

async fn run_candidate(
    config: &VerifierConfig,
    candidate_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let inspection: CandidateInspection = config
        .client
        .get(
            config
                .core
                .join(&format!("quality/candidates/{candidate_id}/inspection"))?,
        )
        .bearer_auth(&config.token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let oracle_digest = match oracle_digest_for_inspection(&inspection) {
        Ok(digest) => digest,
        Err(message) => {
            return Err(
                format!("acceptance oracle rejected; no receipt submitted: {message}").into(),
            );
        }
    };
    let oracle_has_checks = inspection
        .acceptance_oracle
        .as_ref()
        .is_some_and(|oracle| !oracle.checks.is_empty());
    if inspection.action_spec.checks.is_empty() && !oracle_has_checks {
        return Err("candidate ActionSpec has no executable checks; refusing PASS".into());
    }
    let (outcome, failure) =
        match verify_candidate(&inspection, Path::new(&config.workspace_root)).await {
            Ok(()) => ("PASS", None),
            Err(VerificationError::Check(message)) => ("FAIL", Some(message)),
            Err(VerificationError::Infrastructure(message)) => {
                return Err(format!(
                    "verifier infrastructure failure; no receipt submitted: {message}"
                )
                .into());
            }
        };
    let receipt = config
        .client
        .post(config.core.join("quality/deterministic-receipts")?)
        .bearer_auth(&config.token)
        .json(&json!({
            "candidate_id": candidate_id,
            "receipt_id": Uuid::new_v4().to_string(),
            "principal_id": config.principal,
            "actionSpecSha256": inspection.action_spec_sha256,
            "commitSha": inspection.candidate.commit_sha,
            "treeSha": inspection.candidate.tree_sha,
            "result": outcome,
            "evidence": "EXECUTED",
            "oracleDigest": oracle_digest,
            "environmentRevisionSha256": inspection
                .active_environment_revision
                .as_ref()
                .map(|revision| revision.revision_sha256.clone())
                .unwrap_or_default(),
            "environmentRevisionSeq": inspection
                .active_environment_revision
                .as_ref()
                .map(|revision| revision.seq)
                .unwrap_or(0),
            "findings": failure.as_deref().map(failure_findings).unwrap_or_default()
        }))
        .send()
        .await?;
    if !receipt.status().is_success() {
        return Err(format!(
            "Core rejected verifier receipt: {} {}",
            receipt.status(),
            receipt.text().await.unwrap_or_default()
        )
        .into());
    }
    if let Some(message) = failure {
        return Err(format!("verifier checks failed; FAIL receipt submitted: {message}").into());
    }
    println!("verifier PASS for {}", inspection.candidate.commit_sha);
    Ok(())
}

async fn verify_candidate(
    inspection: &CandidateInspection,
    workspace_root: &Path,
) -> Result<(), VerificationError> {
    let repository = Path::new(&inspection.repository);
    if inspection.integration {
        let expected: Vec<String> = inspection
            .lineage
            .iter()
            .filter(|parent| !parent.eq_ignore_ascii_case(&inspection.base_commit))
            .cloned()
            .collect();
        if expected.len() < 2 {
            return Err(VerificationError::Check(
                "integrated candidate has insufficient parent evidence".into(),
            ));
        }
        workspace::verify_integrated_candidate(
            repository,
            &inspection.base_commit,
            &inspection.candidate.commit_sha,
            &inspection.candidate.tree_sha,
            &expected,
        )
        .map_err(|error| {
            VerificationError::Check(format!("integration lineage rejected: {error}"))
        })?;
    } else {
        verify_git_identity(
            repository,
            &inspection.base_commit,
            &inspection.candidate.commit_sha,
            &inspection.candidate.tree_sha,
        )?;
    }
    oracle_digest_for_inspection(inspection).map_err(|message| {
        VerificationError::Infrastructure(format!("{message}; refusing PASS"))
    })?;
    enforce_candidate_scope(inspection)?;
    let oracle_has_checks = inspection
        .acceptance_oracle
        .as_ref()
        .is_some_and(|oracle| !oracle.checks.is_empty());
    if inspection.action_spec.checks.is_empty() && !oracle_has_checks {
        return Err(VerificationError::Infrastructure(
            "candidate ActionSpec has no executable checks; refusing PASS".into(),
        ));
    }
    sandboxed_checks(inspection, workspace_root).await
}

async fn sandboxed_checks(
    inspection: &CandidateInspection,
    workspace_root: &Path,
) -> Result<(), VerificationError> {
    let image = if let Some(execution) = inspection.environment_execution.as_ref() {
        execution.validate().map_err(|error| {
            VerificationError::Infrastructure(format!("{}: {}", error.code_str(), error.message))
        })?;
        if execution.spec.builder_image.is_empty()
            || !execution.spec.builder_image_digest.starts_with("sha256:")
        {
            return Err(VerificationError::Infrastructure(
                "ENVIRONMENT_BUILDER_UNAVAILABLE: the frozen environment has no digest-pinned builder image"
                    .into(),
            ));
        }
        format!(
            "{}@{}",
            execution.spec.builder_image, execution.spec.builder_image_digest
        )
    } else {
        #[cfg(all(feature = "test-support", not(test)))]
        {
            env::var("FACTORY_VERIFIER_IMAGE").map_err(|_| {
                VerificationError::Infrastructure("FACTORY_VERIFIER_IMAGE required".into())
            })?
        }
        #[cfg(not(all(feature = "test-support", not(test))))]
        {
            return Err(require_environment_execution(inspection).unwrap_err());
        }
    };
    let test_backend = env::var("FACTORY_VERIFIER_TEST_BACKEND").ok().as_deref() == Some("local");
    if test_backend && !cfg!(debug_assertions) {
        return Err(VerificationError::Infrastructure(
            "the local verifier backend is not available in release builds".into(),
        ));
    }
    let backend = if test_backend {
        #[cfg(debug_assertions)]
        {
            let root =
                PathBuf::from(env::var("FACTORY_VERIFIER_TEST_VOLUME_ROOT").map_err(|_| {
                    VerificationError::Infrastructure(
                        "FACTORY_VERIFIER_TEST_VOLUME_ROOT required".into(),
                    )
                })?);
            VerifierBackend::Local(
                LocalVolumeBackend::new(root).map_err(VerificationError::Infrastructure)?,
            )
        }
        #[cfg(not(debug_assertions))]
        unreachable!("release builds reject the local backend")
    } else if let (Ok(url), Ok(token)) = (
        env::var("FACTORY_RUNTIME_BROKER_URL"),
        factory_native::secrets::required("FACTORY_RUNTIME_BROKER_TOKEN"),
    ) {
        let backend =
            BrokerVolumes::new(&url, token, ResourceOwner::Verifier).map_err(|error| {
                VerificationError::Infrastructure(format!("verifier broker configuration: {error}"))
            })?;
        backend.preflight().await.map_err(|error| {
            VerificationError::Infrastructure(format!("verifier broker unavailable: {error}"))
        })?;
        VerifierBackend::Broker(backend)
    } else {
        let backend = RootlessPodmanVolumes::new([image.clone()], ResourceOwner::Verifier)
            .map_err(|error| {
                VerificationError::Infrastructure(format!(
                    "verifier sandbox configuration: {error}"
                ))
            })?;
        backend.preflight().await.map_err(|error| {
            VerificationError::Infrastructure(format!("verifier sandbox unavailable: {error}"))
        })?;
        VerifierBackend::Podman(backend)
    };
    std::fs::create_dir_all(workspace_root).map_err(|error| {
        VerificationError::Infrastructure(format!(
            "verifier workspace could not be created: {error}"
        ))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(workspace_root, std::fs::Permissions::from_mode(0o700)).map_err(
            |error| {
                VerificationError::Infrastructure(format!(
                    "verifier workspace permissions: {error}"
                ))
            },
        )?;
    }
    let allocator = WorkspaceAllocator::new(Path::new(&inspection.repository), workspace_root)
        .map_err(|error| {
            VerificationError::Infrastructure(format!("verifier workspace setup: {error}"))
        })?;
    let mut workspace = allocate_verifier_workspace(
        &allocator,
        &inspection.candidate.id,
        &inspection.candidate.commit_sha,
    )?;
    let mut suites: Vec<&[SpecCheck]> = vec![inspection.action_spec.checks.as_slice()];
    if let Some(oracle) = inspection.acceptance_oracle.as_ref() {
        suites.push(oracle.checks.as_slice());
    }
    let mut result = Ok(());
    for checks in suites {
        if checks.is_empty() {
            continue;
        }
        let outcome = if let Some(execution) = inspection.environment_execution.as_ref() {
            run_sandboxed_checks(&backend, workspace.path(), execution, checks).await
        } else {
            #[cfg(all(feature = "test-support", not(test)))]
            {
                run_generic_sandboxed_checks(&backend, workspace.path(), &image, checks).await
            }
            #[cfg(not(all(feature = "test-support", not(test))))]
            {
                unreachable!("the environment execution was required above")
            }
        };
        if result.is_ok() {
            result = outcome;
        }
    }
    let cleanup = workspace.cleanup();
    combine_verification_cleanup(result, cleanup)
}

/// Allocate the verifier's deterministic `verify-<candidate>` worktree,
/// recovering the exact path and Git registration left behind by an
/// interrupted verification. Unrelated worktrees are never touched.
fn allocate_verifier_workspace(
    allocator: &WorkspaceAllocator,
    candidate_id: &str,
    commit_sha: &str,
) -> Result<AttemptWorkspace, VerificationError> {
    allocator
        .allocate_recovering(&format!("verify-{candidate_id}"), commit_sha)
        .map_err(|error| {
            VerificationError::Infrastructure(format!("verifier worktree allocation: {error}"))
        })
}

fn combine_verification_cleanup(
    result: Result<(), VerificationError>,
    cleanup: Result<(), WorkspaceError>,
) -> Result<(), VerificationError> {
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => Err(error),
        (Ok(()), Err(error)) => Err(VerificationError::Infrastructure(format!(
            "verifier workspace cleanup failed: {error}"
        ))),
        (Err(error), Err(cleanup)) => Err(VerificationError::Infrastructure(format!(
            "{error}; verifier workspace cleanup failed: {cleanup}"
        ))),
    }
}

/// Resolve the exact environment target for one verifier check. Missing,
/// stale or mismatched plan/spec/receipt identity is a typed infrastructure
/// refusal; there is no global verifier image fallback.
fn select_verifier_check(
    check: &SpecCheck,
    execution: &factory_native::planning::environment::EnvironmentExecutionBinding,
) -> Result<EnvironmentCheckSpec, VerificationError> {
    require_complete_environment_binding(check)?;
    let target = factory_native::planning::environment::select_check_execution(
        check,
        &execution.plan,
        &execution.spec,
        &execution.receipt,
    )
    .map_err(|error| {
        VerificationError::Infrastructure(format!("{}: {}", error.code_str(), error.message))
    })?;
    if target.builder_image.is_empty() || !target.builder_image_digest.starts_with("sha256:") {
        return Err(VerificationError::Infrastructure(
            "ENVIRONMENT_BUILDER_UNAVAILABLE: the frozen environment has no digest-pinned builder image"
                .into(),
        ));
    }
    Ok(EnvironmentCheckSpec {
        check_id: target.check_id,
        description: target.description,
        argv: target.argv,
        cwd: target.cwd,
        timeout_secs: target.timeout_secs,
        expect_exit: target.expect_exit,
    })
}

/// A partial environment binding is refused. The exact plan/spec execution
/// target is selected by the environment runner (WP1-B); this process must
/// never silently treat a partially bound check as an unbound legacy check.
fn require_complete_environment_binding(check: &SpecCheck) -> Result<(), VerificationError> {
    match (
        check.environment_plan_id.as_deref(),
        check.environment_spec_sha256.as_deref(),
    ) {
        (None, None) | (Some(_), Some(_)) => Ok(()),
        _ => Err(VerificationError::Infrastructure(format!(
            "ENVIRONMENT_PLAN_REQUIRED: check {} has a partial environment binding",
            check.id
        ))),
    }
}

#[cfg_attr(feature = "test-support", allow(dead_code))]
fn require_environment_execution(
    inspection: &CandidateInspection,
) -> Result<&factory_native::planning::environment::EnvironmentExecutionBinding, VerificationError>
{
    inspection.environment_execution.as_ref().ok_or_else(|| {
        VerificationError::Infrastructure(
            "ENVIRONMENT_PLAN_REQUIRED: the verifier refuses to run checks without the Campaign's frozen environment plan/spec/receipt"
                .into(),
        )
    })
}

async fn run_sandboxed_checks(
    backend: &VerifierBackend,
    worktree: &Path,
    execution: &factory_native::planning::environment::EnvironmentExecutionBinding,
    checks: &[SpecCheck],
) -> Result<(), VerificationError> {
    let snapshot = workspace_archive::snapshot(worktree).map_err(|error| {
        VerificationError::Infrastructure(format!("verifier snapshot failed: {error}"))
    })?;
    let volume = format!("factory-ws-{}", Uuid::new_v4());
    backend
        .create_volume(&volume, &Uuid::new_v4().to_string())
        .await
        .map_err(|error| {
            VerificationError::Infrastructure(format!("verifier volume create failed: {error}"))
        })?;
    let result = async {
        backend
            .import_volume(&volume, &snapshot.bytes)
            .await
            .map_err(|error| {
                VerificationError::Infrastructure(format!("verifier volume import failed: {error}"))
            })?;
        for check in checks {
            let check_spec = select_verifier_check(check, execution)?;
            let request = EnvironmentCheckRequest {
                schema_version: 1,
                image: execution.spec.builder_image.clone(),
                digest: execution.spec.builder_image_digest.clone(),
                plan: execution.plan.clone(),
                spec: execution.spec.clone(),
                receipt: execution.receipt.clone(),
                check: check_spec,
                workspace_volume: volume.clone(),
                check_token: Uuid::new_v4().to_string(),
                environment_revision_sha256: execution
                    .revision
                    .as_ref()
                    .map(|revision| revision.revision_sha256.clone())
                    .unwrap_or_default(),
                environment_revision_seq: execution
                    .revision
                    .as_ref()
                    .map(|revision| revision.seq)
                    .unwrap_or(0),
                tool_store_paths: execution
                    .revision
                    .as_ref()
                    .map(|revision| revision.tool_store_paths())
                    .unwrap_or_default(),
            };
            let output = backend.environment_check(&request).await.map_err(|error| {
                VerificationError::Infrastructure(format!(
                    "check {} frozen environment failed: {error}",
                    check.id
                ))
            })?;
            let code = output.exit_code.unwrap_or(-1);
            if code != check.expect_exit {
                let detail = if output.diagnostic.is_empty() {
                    check_diagnostic(
                        output.stdout.as_bytes(),
                        output.stdout_truncated,
                        output.stderr.as_bytes(),
                        output.stderr_truncated,
                    )
                } else {
                    output.diagnostic
                };
                return Err(VerificationError::Check(format!(
                    "check {} ({}) exited {code}, expected {}: {detail}",
                    check.id, check.description, check.expect_exit
                )));
            }
        }
        Ok(())
    }
    .await;
    let cleanup = backend.remove_volume(&volume).await;
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => Err(error),
        (Ok(()), Err(error)) => Err(VerificationError::Infrastructure(format!(
            "verifier volume cleanup failed: {error}"
        ))),
        (Err(error), Err(cleanup)) => Err(VerificationError::Infrastructure(format!(
            "{error}; verifier volume cleanup failed: {cleanup}"
        ))),
    }
}

/// Debug-only generic check runner for deterministic binary test harnesses
/// that use a fixture image without a real environment plan/spec/receipt.
/// Production verification always uses the frozen environment path above.
#[cfg(all(feature = "test-support", not(test)))]
async fn run_generic_sandboxed_checks(
    backend: &VerifierBackend,
    worktree: &Path,
    image: &str,
    checks: &[SpecCheck],
) -> Result<(), VerificationError> {
    let snapshot = workspace_archive::snapshot(worktree).map_err(|error| {
        VerificationError::Infrastructure(format!("verifier snapshot failed: {error}"))
    })?;
    let volume = format!("factory-ws-{}", Uuid::new_v4());
    backend
        .create_volume(&volume, &Uuid::new_v4().to_string())
        .await
        .map_err(|error| {
            VerificationError::Infrastructure(format!("verifier volume create failed: {error}"))
        })?;
    let result = async {
        backend
            .import_volume(&volume, &snapshot.bytes)
            .await
            .map_err(|error| {
                VerificationError::Infrastructure(format!("verifier volume import failed: {error}"))
            })?;
        for check in checks {
            require_complete_environment_binding(check)?;
            let container = format!("factory-exec-{}", Uuid::new_v4());
            let output: BoundedOutput = backend
                .run(
                    &volume,
                    &container,
                    image,
                    &check.command,
                    Duration::from_secs(u64::from(check.timeout_secs)),
                )
                .await
                .map_err(|error| {
                    VerificationError::Infrastructure(format!(
                        "check {} sandbox failed: {error}",
                        check.id
                    ))
                })?;
            let code = output.exit_code.unwrap_or(-1);
            if code != check.expect_exit {
                return Err(VerificationError::Check(format!(
                    "check {} exited {code}, expected {}: {}",
                    check.id,
                    check.expect_exit,
                    check_diagnostic(
                        &output.stdout,
                        output.stdout_truncated,
                        &output.stderr,
                        output.stderr_truncated
                    )
                )));
            }
        }
        Ok(())
    }
    .await;
    let cleanup = backend.remove_volume(&volume).await;
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) => Err(error),
        (Ok(()), Err(error)) => Err(VerificationError::Infrastructure(format!(
            "verifier volume cleanup failed: {error}"
        ))),
        (Err(error), Err(cleanup)) => Err(VerificationError::Infrastructure(format!(
            "{error}; verifier volume cleanup failed: {cleanup}"
        ))),
    }
}

enum VerifierBackend {
    Podman(RootlessPodmanVolumes),
    Broker(BrokerVolumes),
    #[cfg(debug_assertions)]
    Local(LocalVolumeBackend),
}

impl VerifierBackend {
    /// Environment-bound checks must run through the runtime broker and the
    /// frozen builder image. The direct Podman/local development backends have
    /// no builder-check route and fail closed instead of running the generic
    /// verifier image.
    async fn environment_check(
        &self,
        request: &EnvironmentCheckRequest,
    ) -> Result<EnvironmentCheckResult, VerificationError> {
        match self {
            Self::Broker(backend) => backend
                .client()
                .environment_check(
                    request,
                    Duration::from_secs(u64::from(request.check.timeout_secs) + 180),
                )
                .await
                .map_err(|error| VerificationError::Infrastructure(error.to_string())),
            Self::Podman(_) => Err(VerificationError::Infrastructure(
                "environment checks require the runtime broker and frozen builder image; the direct verifier backend has no generic fallback"
                    .into(),
            )),
            #[cfg(debug_assertions)]
            Self::Local(backend) => {
                #[cfg(feature = "test-support")]
                {
                    run_local_environment_check(backend, request).await
                }
                #[cfg(not(feature = "test-support"))]
                {
                    let _ = backend;
                    Err(VerificationError::Infrastructure(
                        "environment checks require the runtime broker and frozen builder image; the local verifier backend has no generic fallback"
                            .into(),
                    ))
                }
            }
        }
    }
}

/// Test-support-only environment-check execution for deterministic browser
/// journeys.
///
/// It runs the frozen check argv against the already-imported local candidate
/// volume with a cleared environment. It is selected only by the explicit
/// `FACTORY_VERIFIER_LOCAL_ENVIRONMENT_CHECKS=1` opt-in in a debug binary built
/// with `test-support`, never by release or production builds, and it never
/// substitutes a generic image. The receipt-shaped result is labelled by its
/// checks and exit codes; production verification continues to require the
/// runtime broker.
#[cfg(all(debug_assertions, feature = "test-support"))]
async fn run_local_environment_check(
    backend: &LocalVolumeBackend,
    request: &EnvironmentCheckRequest,
) -> Result<EnvironmentCheckResult, VerificationError> {
    if env::var("FACTORY_VERIFIER_LOCAL_ENVIRONMENT_CHECKS")
        .ok()
        .as_deref()
        != Some("1")
    {
        return Err(VerificationError::Infrastructure(
            "environment checks require the runtime broker and frozen builder image; the local verifier backend has no generic fallback"
                .into(),
        ));
    }
    request
        .validate_shape()
        .map_err(VerificationError::Infrastructure)?;
    let cwd = Path::new(&request.check.cwd);
    if cwd.is_absolute()
        || cwd
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(VerificationError::Infrastructure(
            "local environment check cwd escapes its candidate volume".into(),
        ));
    }
    let root = backend
        .path(&request.workspace_volume)
        .map_err(VerificationError::Infrastructure)?
        .join(cwd);
    if request.check.argv.is_empty() {
        return Err(VerificationError::Infrastructure(
            "frozen environment check has no argv".into(),
        ));
    }
    let argv = request.check.argv.clone();
    let timeout = Duration::from_secs(u64::from(request.check.timeout_secs));
    let started = std::time::Instant::now();
    let environment = vec![
        (OsString::from("PATH"), command_path()),
        (
            OsString::from("HOME"),
            std::env::temp_dir().into_os_string(),
        ),
        (
            OsString::from("TMPDIR"),
            std::env::temp_dir().into_os_string(),
        ),
    ];
    let output = process_runner::run(&argv, &root, &environment, timeout)
        .await
        .map_err(|error| {
            VerificationError::Infrastructure(format!(
                "local environment check failed to start: {error}"
            ))
        })?
        .ok_or_else(|| {
            VerificationError::Infrastructure("local environment check timed out".into())
        })?;
    let exit_code = output.status.code().unwrap_or(-1);
    let passed = exit_code == request.check.expect_exit;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout_truncated = output.stdout_truncated || stdout.chars().count() > 4096;
    let stderr_truncated = output.stderr_truncated || stderr.chars().count() > 4096;
    Ok(EnvironmentCheckResult {
        check_id: request.check.check_id.clone(),
        spec_sha256: request.spec.spec_sha256.clone(),
        environment_revision_sha256: request.environment_revision_sha256.clone(),
        environment_revision_seq: request.environment_revision_seq,
        description: request.check.description.clone(),
        status: if passed {
            EnvironmentCheckStatus::Passed
        } else {
            EnvironmentCheckStatus::Failed
        },
        exit_code: Some(exit_code),
        expect_exit: request.check.expect_exit,
        passed,
        diagnostic: if passed {
            String::new()
        } else {
            bounded_check_diagnostic(
                &request.check.description,
                exit_code,
                request.check.expect_exit,
                &stderr,
            )
        },
        logs: String::new(),
        logs_truncated: false,
        stdout: stdout.chars().take(4096).collect(),
        stderr: stderr.chars().take(4096).collect(),
        stdout_truncated,
        stderr_truncated,
        cleanup_confirmed: true,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

impl VolumeBackend for VerifierBackend {
    fn owner(&self) -> ResourceOwner {
        ResourceOwner::Verifier
    }
    async fn create_volume(
        &self,
        name: &str,
        workspace_id: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.create_volume(name, workspace_id).await,
            Self::Broker(backend) => backend.create_volume(name, workspace_id).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.create_volume(name, workspace_id).await,
        }
    }
    async fn remove_volume(
        &self,
        name: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.remove_volume(name).await,
            Self::Broker(backend) => backend.remove_volume(name).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.remove_volume(name).await,
        }
    }
    async fn import_volume(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<(), factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.import_volume(name, bytes).await,
            Self::Broker(backend) => backend.import_volume(name, bytes).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.import_volume(name, bytes).await,
        }
    }
    async fn export_volume(
        &self,
        name: &str,
    ) -> Result<Vec<u8>, factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.export_volume(name).await,
            Self::Broker(backend) => backend.export_volume(name).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.export_volume(name).await,
        }
    }
    async fn run(
        &self,
        volume: &str,
        container: &str,
        image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<BoundedOutput, factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.run(volume, container, image, argv, timeout).await,
            Self::Broker(backend) => backend.run(volume, container, image, argv, timeout).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.run(volume, container, image, argv, timeout).await,
        }
    }
    async fn acquire_dependencies(
        &self,
        volume: &str,
        container: &str,
        request: &factory_native::dependency_service::DependencyAcquireRequest,
    ) -> Result<
        factory_native::dependency_service::DependencyAcquireReceipt,
        factory_native::execution::ExecutionError,
    > {
        match self {
            Self::Podman(backend) => {
                backend
                    .acquire_dependencies(volume, container, request)
                    .await
            }
            Self::Broker(backend) => {
                backend
                    .acquire_dependencies(volume, container, request)
                    .await
            }
            #[cfg(debug_assertions)]
            Self::Local(backend) => {
                backend
                    .acquire_dependencies(volume, container, request)
                    .await
            }
        }
    }
    async fn remove_container(
        &self,
        name: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        match self {
            Self::Podman(backend) => backend.remove_container(name).await,
            Self::Broker(backend) => backend.remove_container(name).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.remove_container(name).await,
        }
    }
}

#[cfg(debug_assertions)]
struct LocalVolumeBackend {
    root: PathBuf,
    volumes: std::sync::Mutex<std::collections::HashMap<String, PathBuf>>,
}

#[cfg(debug_assertions)]
impl LocalVolumeBackend {
    fn new(root: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| error.to_string())?;
        }
        Ok(Self {
            root,
            volumes: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }
    fn path(&self, name: &str) -> Result<PathBuf, String> {
        self.volumes
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .ok_or_else(|| "missing verifier test volume".into())
    }
}

#[cfg(debug_assertions)]
impl VolumeBackend for LocalVolumeBackend {
    fn owner(&self) -> ResourceOwner {
        ResourceOwner::Verifier
    }
    async fn create_volume(
        &self,
        name: &str,
        _workspace_id: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        let path = self.root.join(name);
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir(&path)?;
        self.volumes.lock().unwrap().insert(name.into(), path);
        Ok(())
    }
    async fn remove_volume(
        &self,
        name: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        if let Some(path) = self.volumes.lock().unwrap().remove(name) {
            let _ = std::fs::remove_dir_all(path);
        }
        Ok(())
    }
    async fn import_volume(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<(), factory_native::execution::ExecutionError> {
        let path = self
            .path(name)
            .map_err(factory_native::execution::ExecutionError::Volume)?;
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        workspace_archive::extract(bytes, &path)?;
        self.volumes.lock().unwrap().insert(name.into(), path);
        Ok(())
    }
    async fn export_volume(
        &self,
        name: &str,
    ) -> Result<Vec<u8>, factory_native::execution::ExecutionError> {
        Ok(workspace_archive::snapshot(
            &self
                .path(name)
                .map_err(factory_native::execution::ExecutionError::Volume)?,
        )?
        .bytes)
    }
    async fn run(
        &self,
        volume: &str,
        _container: &str,
        _image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<BoundedOutput, factory_native::execution::ExecutionError> {
        let path = self
            .path(volume)
            .map_err(factory_native::execution::ExecutionError::Volume)?;
        let argv = argv.to_vec();
        let output = tokio::time::timeout(
            timeout,
            tokio::task::spawn_blocking(move || {
                std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .current_dir(path)
                    .env_clear()
                    .env("PATH", command_path())
                    .env("HOME", "/tmp")
                    .output()
            }),
        )
        .await
        .map_err(|_| {
            factory_native::execution::ExecutionError::Volume(
                "local verifier check timed out".into(),
            )
        })?
        .map_err(|error| {
            factory_native::execution::ExecutionError::Volume(format!(
                "local verifier runner: {error}"
            ))
        })??;
        Ok(BoundedOutput {
            exit_code: output.status.code(),
            stdout: output.stdout,
            stderr: output.stderr,
            stdout_truncated: false,
            stderr_truncated: false,
        })
    }
    async fn acquire_dependencies(
        &self,
        _volume: &str,
        _container: &str,
        _request: &factory_native::dependency_service::DependencyAcquireRequest,
    ) -> Result<
        factory_native::dependency_service::DependencyAcquireReceipt,
        factory_native::execution::ExecutionError,
    > {
        Err(factory_native::execution::ExecutionError::Dependency(
            "local verifier backend does not support dependency acquisition".into(),
        ))
    }
    async fn remove_container(
        &self,
        _name: &str,
    ) -> Result<(), factory_native::execution::ExecutionError> {
        Ok(())
    }
}

#[cfg(test)]
async fn run_checks(
    worktree: &Path,
    checks: &[SpecCheck],
    check_home: &Path,
) -> Result<(), VerificationError> {
    for check in checks {
        require_complete_environment_binding(check)?;
        if check.command.is_empty() {
            return Err(VerificationError::Infrastructure(format!(
                "check {} has no executable",
                check.id
            )));
        }
        let output = process_runner::run(
            &check.command,
            worktree,
            &safe_check_environment(check_home),
            Duration::from_secs(u64::from(check.timeout_secs)),
        )
        .await
        .map_err(|error| {
            VerificationError::Infrastructure(format!(
                "check {} could not be started or read: {error}",
                check.id
            ))
        })?
        .ok_or_else(|| {
            VerificationError::Check(format!(
                "check {} timed out after {}s",
                check.id, check.timeout_secs
            ))
        })?;
        let code = output.status.code().unwrap_or(-1);
        if code != check.expect_exit {
            return Err(VerificationError::Check(format!(
                "check {} exited {code}, expected {}: {}",
                check.id,
                check.expect_exit,
                check_diagnostic(
                    &output.stdout,
                    output.stdout_truncated,
                    &output.stderr,
                    output.stderr_truncated
                )
            )));
        }
    }
    Ok(())
}

/// Bounded process execution with an owned process group.
///
/// This is compiled only for the deterministic test-support check runner and
/// the verifier's unit tests, never for the production broker path. On Unix the
/// command becomes its own process group (`process-wrap`); a timeout kills the
/// whole group before waiting. A descendant that deliberately creates a new
/// session can still escape the group: this is lifecycle bounding, not OS
/// isolation. Windows is `NOT_TESTED` and uses a plain direct-child fallback.
#[cfg(any(test, all(debug_assertions, feature = "test-support")))]
mod process_runner {
    use std::{
        ffi::OsString,
        io,
        path::Path,
        process::{ExitStatus, Stdio},
        time::Duration,
    };

    use tokio::io::{AsyncRead, AsyncReadExt};

    pub(super) const MAX_STREAM_BYTES: usize = 1024 * 1024;
    const KILL_GRACE: Duration = Duration::from_secs(2);

    pub(super) struct Output {
        pub status: ExitStatus,
        pub stdout: Vec<u8>,
        pub stdout_truncated: bool,
        pub stderr: Vec<u8>,
        pub stderr_truncated: bool,
    }

    async fn read_stream<R>(mut reader: R, limit: usize) -> io::Result<(Vec<u8>, bool)>
    where
        R: AsyncRead + Unpin,
    {
        let mut captured = Vec::new();
        let mut truncated = false;
        let mut chunk = [0_u8; 8 * 1024];
        loop {
            let read = reader.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            let remaining = limit.saturating_sub(captured.len());
            if read > remaining {
                captured.extend_from_slice(&chunk[..remaining]);
                truncated = true;
            } else {
                captured.extend_from_slice(&chunk[..read]);
            }
        }
        Ok((captured, truncated))
    }

    #[cfg(unix)]
    pub(super) async fn run(
        argv: &[String],
        cwd: &Path,
        environment: &[(OsString, OsString)],
        timeout: Duration,
    ) -> io::Result<Option<Output>> {
        use process_wrap::tokio::*;

        let Some(executable) = argv.first() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "process argv is empty",
            ));
        };
        let mut command = CommandWrap::with_new(executable, |command| {
            command
                .args(&argv[1..])
                .current_dir(cwd)
                .env_clear()
                .envs(environment.iter().map(|(key, value)| (key, value)))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        });
        command.wrap(ProcessGroup::leader());
        command.wrap(KillOnDrop);
        let mut child = command.spawn()?;
        let stdout = child
            .stdout()
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stdout pipe unavailable"))?;
        let stderr = child
            .stderr()
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stderr pipe unavailable"))?;
        let run = async {
            tokio::join!(
                child.wait(),
                read_stream(stdout, MAX_STREAM_BYTES),
                read_stream(stderr, MAX_STREAM_BYTES)
            )
        };
        match tokio::time::timeout(timeout, run).await {
            Ok((status, stdout, stderr)) => {
                let status = status?;
                let (stdout, stdout_truncated) = stdout?;
                let (stderr, stderr_truncated) = stderr?;
                Ok(Some(Output {
                    status,
                    stdout,
                    stdout_truncated,
                    stderr,
                    stderr_truncated,
                }))
            }
            Err(_) => {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(KILL_GRACE, child.wait()).await;
                Ok(None)
            }
        }
    }

    #[cfg(not(unix))]
    pub(super) async fn run(
        argv: &[String],
        cwd: &Path,
        environment: &[(OsString, OsString)],
        timeout: Duration,
    ) -> io::Result<Option<Output>> {
        let Some(executable) = argv.first() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "process argv is empty",
            ));
        };
        let mut command = tokio::process::Command::new(executable);
        command
            .args(&argv[1..])
            .current_dir(cwd)
            .env_clear()
            .envs(environment.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn()?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stdout pipe unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "stderr pipe unavailable"))?;
        let run = async {
            tokio::join!(
                child.wait(),
                read_stream(stdout, MAX_STREAM_BYTES),
                read_stream(stderr, MAX_STREAM_BYTES)
            )
        };
        match tokio::time::timeout(timeout, run).await {
            Ok((status, stdout, stderr)) => {
                let status = status?;
                let (stdout, stdout_truncated) = stdout?;
                let (stderr, stderr_truncated) = stderr?;
                Ok(Some(Output {
                    status,
                    stdout,
                    stdout_truncated,
                    stderr,
                    stderr_truncated,
                }))
            }
            Err(_) => {
                let _ = child.start_kill();
                let _ = tokio::time::timeout(KILL_GRACE, child.wait()).await;
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
async fn read_bounded<R>(mut reader: R, limit: usize) -> io::Result<(Vec<u8>, bool)>
where
    R: AsyncRead + Unpin,
{
    let mut captured = Vec::new();
    let mut truncated = false;
    let mut chunk = [0_u8; 8 * 1024];
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        let remaining = limit.saturating_sub(captured.len());
        if read > remaining {
            captured.extend_from_slice(&chunk[..remaining]);
            truncated = true;
        } else {
            captured.extend_from_slice(&chunk[..read]);
        }
    }
    Ok((captured, truncated))
}

fn failure_findings(message: &str) -> Vec<serde_json::Value> {
    vec![json!({
        "id": "verifier-check-failure",
        "severity": "blocking",
        "category": "functional",
        "message": bounded_finding_text(message),
        "points": 5,
        "rationale": "The independent verifier executed the frozen acceptance checks against the exact candidate and at least one check did not produce its expected outcome.",
        "evidenceRefs": ["verifier:executed-check"]
    })]
}

fn bounded_finding_text(message: &str) -> String {
    const LIMIT: usize = 1_900;
    let mut text = message
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t' | '\r'))
        .take(LIMIT)
        .collect::<String>();
    if text.is_empty() {
        text.push_str("verification failed without a diagnostic");
    }
    if message.chars().count() > LIMIT {
        text.push_str(" [truncated]");
    }
    text
}

fn check_diagnostic(
    stdout: &[u8],
    stdout_truncated: bool,
    stderr: &[u8],
    stderr_truncated: bool,
) -> String {
    let stderr = rendered_stream(stderr, stderr_truncated);
    if stderr.is_empty() {
        rendered_stream(stdout, stdout_truncated)
    } else {
        stderr
    }
}

fn rendered_stream(bytes: &[u8], truncated: bool) -> String {
    let mut text = String::from_utf8_lossy(bytes).trim().to_owned();
    if truncated {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str("[truncated]");
    }
    text
}

#[cfg(test)]
fn safe_check_environment(check_home: &Path) -> Vec<(OsString, OsString)> {
    vec![
        (OsString::from("PATH"), command_path()),
        (OsString::from("HOME"), check_home.as_os_str().to_owned()),
        (OsString::from("TMPDIR"), check_home.as_os_str().to_owned()),
    ]
}

fn enforce_candidate_scope(inspection: &CandidateInspection) -> Result<(), VerificationError> {
    let repository = Path::new(&inspection.repository);
    let changed = workspace::changed_paths(
        repository,
        &inspection.base_commit,
        &inspection.candidate.commit_sha,
    )
    .map_err(|error| match error {
        WorkspaceError::Invalid(message) => {
            VerificationError::Check(format!("candidate scope rejected: {message}"))
        }
        other => {
            VerificationError::Infrastructure(format!("candidate scope inspection failed: {other}"))
        }
    })?;
    let modes = changed_path_modes(
        repository,
        &inspection.base_commit,
        &inspection.candidate.commit_sha,
    )?;
    let candidate_scope = inspection.action_spec.candidate_scope_paths();
    if let Some(violation) = scope_violation(
        &changed,
        &candidate_scope,
        &inspection.action_spec.excluded_paths,
        &modes,
    ) {
        return Err(VerificationError::Check(format!(
            "candidate scope rejected: {violation}"
        )));
    }
    Ok(())
}

fn scope_violation(
    paths: &[String],
    allowed: &[String],
    excluded: &[String],
    modes: &[ChangedPathModes],
) -> Option<ScopeViolation> {
    if paths.is_empty() {
        return Some(ScopeViolation::Empty);
    }
    let mut mode_paths = HashSet::new();
    for entry in modes {
        if !mode_paths.insert(entry.path.as_str()) {
            return Some(ScopeViolation::Inconsistent);
        }
        if matches!(entry.old_mode.as_str(), "120000" | "160000")
            || matches!(entry.new_mode.as_str(), "120000" | "160000")
        {
            return Some(ScopeViolation::TypeChange(entry.path.clone()));
        }
    }
    if mode_paths.len() != paths.len() {
        return Some(ScopeViolation::Inconsistent);
    }
    for path in paths {
        if !mode_paths.contains(path.as_str()) {
            return Some(ScopeViolation::Inconsistent);
        }
        if !workspace::is_safe_repository_path(path) {
            return Some(ScopeViolation::UnsafePath(path.clone()));
        }
        if !workspace::path_covered(path, allowed) {
            return Some(ScopeViolation::OutsideAllowedPaths(path.clone()));
        }
        if !factory_native::project_policy::path_write_allowed(path, excluded) {
            return Some(ScopeViolation::ExcludedPath(path.clone()));
        }
    }
    None
}

fn changed_path_modes(
    repository: &Path,
    base: &str,
    commit: &str,
) -> Result<Vec<ChangedPathModes>, VerificationError> {
    let output = run_git(
        repository,
        &[
            "diff",
            "--raw",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "-z",
            base,
            commit,
        ],
    )?;
    parse_raw_diff(&output).map_err(|message| {
        VerificationError::Infrastructure(format!("candidate diff metadata is invalid: {message}"))
    })
}

fn parse_raw_diff(output: &[u8]) -> Result<Vec<ChangedPathModes>, String> {
    let mut entries = Vec::new();
    let mut records = output.split(|byte| *byte == 0);
    while let Some(header) = records.next() {
        if header.is_empty() {
            break;
        }
        let header = header
            .strip_prefix(b":")
            .ok_or("raw diff record has no mode header")?;
        let path = records.next().ok_or("raw diff record has no path")?;
        let path = std::str::from_utf8(path).map_err(|_| "raw diff path is not UTF-8")?;
        let header = std::str::from_utf8(header).map_err(|_| "raw diff header is not UTF-8")?;
        let mut fields = header.split(' ');
        let old_mode = fields.next().ok_or("raw diff record has no old mode")?;
        let new_mode = fields.next().ok_or("raw diff record has no new mode")?;
        let _old_id = fields.next().ok_or("raw diff record has no old object")?;
        let _new_id = fields.next().ok_or("raw diff record has no new object")?;
        let _status = fields.next().ok_or("raw diff record has no status")?;
        if fields.next().is_some() {
            return Err("raw diff record has extra fields".into());
        }
        entries.push(ChangedPathModes {
            path: path.to_owned(),
            old_mode: old_mode.to_owned(),
            new_mode: new_mode.to_owned(),
        });
    }
    Ok(entries)
}

fn verify_git_identity(
    repository: &Path,
    base: &str,
    commit: &str,
    tree: &str,
) -> Result<(), VerificationError> {
    let actual_tree = git(repository, &["show", "-s", "--format=%T", commit])?;
    if actual_tree != tree {
        return Err(VerificationError::Check(
            "candidate tree does not match the claimed commit".into(),
        ));
    }
    let parents = git(repository, &["show", "-s", "--format=%P", commit])?;
    let mut parents = parents.split_whitespace();
    if parents.next() != Some(base) || parents.next().is_some() {
        return Err(VerificationError::Check(
            "candidate is not a single-parent child of the frozen base".into(),
        ));
    }
    Ok(())
}

fn hardened_git() -> std::process::Command {
    let mut command = std::process::Command::new("git");
    command.args(GIT_OVERRIDES).env_clear();
    command.env("PATH", command_path());
    for (key, value) in GIT_ENVIRONMENT {
        command.env(key, value);
    }
    command
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<Vec<u8>, VerificationError> {
    let mut child = hardened_git()
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            VerificationError::Infrastructure(format!(
                "git {} could not run: {error}",
                args.join(" ")
            ))
        })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| VerificationError::Infrastructure("git has no stdout pipe".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| VerificationError::Infrastructure("git has no stderr pipe".into()))?;
    let stdout_reader =
        std::thread::spawn(move || read_bounded_blocking(stdout, MAX_GIT_STREAM_BYTES));
    let stderr_reader =
        std::thread::spawn(move || read_bounded_blocking(stderr, MAX_GIT_STREAM_BYTES));
    let status = child.wait().map_err(|error| {
        VerificationError::Infrastructure(format!(
            "git {} could not be waited for: {error}",
            args.join(" ")
        ))
    })?;
    let (stdout, stdout_truncated) = stdout_reader
        .join()
        .map_err(|_| VerificationError::Infrastructure("git stdout reader panicked".into()))?
        .map_err(|error| {
            VerificationError::Infrastructure(format!(
                "git {} stdout could not be read: {error}",
                args.join(" ")
            ))
        })?;
    let (stderr, stderr_truncated) = stderr_reader
        .join()
        .map_err(|_| VerificationError::Infrastructure("git stderr reader panicked".into()))?
        .map_err(|error| {
            VerificationError::Infrastructure(format!(
                "git {} stderr could not be read: {error}",
                args.join(" ")
            ))
        })?;
    if !status.success() {
        return Err(VerificationError::Infrastructure(format!(
            "git {} failed: {}",
            args.join(" "),
            rendered_stream(&stderr, stderr_truncated)
        )));
    }
    if stdout_truncated {
        return Err(VerificationError::Infrastructure(format!(
            "git {} output exceeded {MAX_GIT_STREAM_BYTES} bytes",
            args.join(" ")
        )));
    }
    Ok(stdout)
}

fn read_bounded_blocking<R>(mut reader: R, limit: usize) -> io::Result<(Vec<u8>, bool)>
where
    R: io::Read,
{
    let mut captured = Vec::new();
    let mut truncated = false;
    let mut chunk = [0_u8; 8 * 1024];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        let remaining = limit.saturating_sub(captured.len());
        if read > remaining {
            captured.extend_from_slice(&chunk[..remaining]);
            truncated = true;
        } else {
            captured.extend_from_slice(&chunk[..read]);
        }
    }
    Ok((captured, truncated))
}

fn git(cwd: &Path, args: &[&str]) -> Result<String, VerificationError> {
    let output = run_git(cwd, args)?;
    let output = String::from_utf8(output).map_err(|error| {
        VerificationError::Infrastructure(format!(
            "git {} returned non-UTF-8 output: {error}",
            args.join(" ")
        ))
    })?;
    Ok(output.trim().to_owned())
}

fn command_path() -> OsString {
    env::var_os("PATH")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/bin:/usr/bin:/bin"))
}

fn harden_process_git_environment() {
    // SAFETY: called from `main` before the async runtime or any other thread
    // is started, so no concurrent environment access can occur.
    unsafe {
        for variable in GIT_CONTEXT_VARIABLES {
            env::remove_var(variable);
        }
        for (key, value) in GIT_ENVIRONMENT {
            env::set_var(key, value);
        }
    }
}

fn validated_core_url(raw: &str) -> Result<reqwest::Url, Box<dyn std::error::Error>> {
    let container_mode = env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
    let url = factory_native::service_network::validate_http_origin(
        raw,
        "FACTORY_CORE_URL",
        container_mode,
        &["core-control"],
    )?;
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use factory_native::planning::environment::{
        DEFAULT_PLATFORM, ENVIRONMENT_POLICY_REVISION, EnvironmentBuildReceipt,
        EnvironmentBuilderDescriptor, EnvironmentBuilderStatus, EnvironmentExecutionBinding,
        EnvironmentFile, EnvironmentFileOrigin, EnvironmentNixPolicy, EnvironmentPlan,
        EnvironmentPlanSource, EnvironmentPlanStatus, EnvironmentSpec, EnvironmentSpecStatus,
        ExistingEnvironmentKind, LicenseInventory, NetworkPolicy, ProjectConventions,
        ResourceLimits, SandboxAttestation, SandboxPolicy,
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    fn check(id: &str, command: Vec<&str>, expect_exit: i32) -> SpecCheck {
        SpecCheck {
            id: id.into(),
            kind: "functional".into(),

            tags: Vec::new(),
            description: id.into(),
            command: command.into_iter().map(str::to_owned).collect(),
            expect_exit,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    fn valid_environment_execution() -> EnvironmentExecutionBinding {
        let base_commit = "b".repeat(40);
        let project_id = "project-1";
        let request_id = "request-1";
        let action_id = "action-1";
        let plan_id = "plan-1";
        let mut conventions = ProjectConventions {
            schema_version: 1,
            project_id: project_id.into(),
            base_commit: base_commit.clone(),
            conventions_sha256: String::new(),
            scanned_at: "2026-11-10T00:00:00Z".into(),
            files: Vec::new(),
            commands: Vec::new(),
            conflicts: Vec::new(),
            truncated: false,
            skipped_entries: 0,
            provenance: "test".into(),
            existing_environment: ExistingEnvironmentKind::None,
        };
        conventions.conventions_sha256 = conventions.compute_sha256();
        let content = "{\n  outputs = { self }: { default = builtins.currentSystem; };\n}\n";
        let license_policy = factory_native::planning::license_policy::LicensePolicySnapshot::from(
            &factory_native::lead::LicensePolicy::default(),
        );
        let mut inventory = LicenseInventory::new(license_policy);
        inventory.refresh_hashes(plan_id);
        let mut plan = EnvironmentPlan {
            schema_version: 1,
            plan_id: plan_id.into(),
            project_id: project_id.into(),
            request_id: request_id.into(),
            action_id: action_id.into(),
            campaign_id: None,
            base_commit: base_commit.clone(),
            conventions_sha256: conventions.conventions_sha256.clone(),
            conventions,
            risk_class: "R0".into(),
            status: EnvironmentPlanStatus::Frozen,
            revision: 1,
            source: EnvironmentPlanSource::Generated,
            toolchains: Vec::new(),
            packages: Vec::new(),
            services: Vec::new(),
            commands: std::collections::BTreeMap::new(),
            browsers: Vec::new(),
            files: vec![EnvironmentFile {
                path: "flake.nix".into(),
                sha256: factory_native::planning::environment::sha256_hex(content.as_bytes()),
                origin: EnvironmentFileOrigin::Generated,
                content: Some(content.into()),
            }],
            nix: EnvironmentNixPolicy {
                nixpkgs: format!("github:NixOS/nixpkgs/{}", "a".repeat(40)),
                inputs: Vec::new(),
                allow_unfree: false,
                sandbox: SandboxPolicy {
                    sandbox: true,
                    impure: false,
                    host_mounts: Vec::new(),
                    privileged: false,
                    host_network: false,
                    host_sockets: Vec::new(),
                },
            },
            resources: ResourceLimits::default(),
            network: NetworkPolicy::default(),
            license_inventory: inventory.clone(),
            license_inventory_sha256: inventory.inventory_sha256.clone(),
            builder: EnvironmentBuilderDescriptor {
                image: "localhost/software-factory-environment-builder:dev".into(),
                digest: format!("sha256:{}", "1".repeat(64)),
                platform: DEFAULT_PLATFORM.into(),
                platforms: Vec::new(),
                policy_revision: ENVIRONMENT_POLICY_REVISION.into(),
                default_nixpkgs: String::new(),
                status: EnvironmentBuilderStatus::Ready,
            },
            resolution: None,
            lead_review: None,
            blockers: Vec::new(),
            commands_rationale: "test".into(),
            plan_sha256: String::new(),
            created_at: "2026-11-10T00:00:00Z".into(),
        };
        plan.refresh_hash();
        plan.validate(chrono::Utc::now()).unwrap();
        let mut spec = EnvironmentSpec {
            schema_version: 1,
            spec_id: "spec-1".into(),
            spec_sha256: String::new(),
            project_id: project_id.into(),
            request_id: request_id.into(),
            action_id: action_id.into(),
            campaign_id: None,
            base_commit,
            plan_id: plan_id.into(),
            plan_sha256: plan.plan_sha256.clone(),
            conventions_sha256: plan.conventions_sha256.clone(),
            review_id: "review-1".into(),
            platform: DEFAULT_PLATFORM.into(),
            nix_version: "2.28.3".into(),
            devenv_version: "1.11.2".into(),
            flake_lock_sha256: "e".repeat(64),
            devenv_lock_sha256: String::new(),
            license_inventory_sha256: plan.license_inventory_sha256.clone(),
            license_policy: plan.license_inventory.license_policy.clone(),
            license_policy_sha256: plan.license_inventory.policy_sha256.clone(),
            license_catalog_sha256: plan.license_inventory.catalog_sha256.clone(),
            sbom_sha256: plan.license_inventory.sbom_sha256.clone(),
            builder_image: plan.builder.image.clone(),
            builder_image_digest: plan.builder.digest.clone(),
            resource_policy: plan.resources,
            network_policy: plan.network.clone(),
            status: EnvironmentSpecStatus::Frozen,
            frozen_at: "2026-11-10T00:00:00Z".into(),
        };
        spec.spec_sha256 = spec.compute_sha256();
        spec.validate().unwrap();
        let receipt = EnvironmentBuildReceipt {
            schema_version: 1,
            receipt_id: "receipt-1".into(),
            spec_sha256: spec.spec_sha256.clone(),
            platform: spec.platform.clone(),
            builder_image: spec.builder_image.clone(),
            builder_image_digest: spec.builder_image_digest.clone(),
            builder_policy_revision: ENVIRONMENT_POLICY_REVISION.into(),
            status: EnvironmentBuilderStatus::Succeeded,
            store_path: "/nix/store/fixture".into(),
            output_sha256: "5".repeat(64),
            sbom_sha256: spec.sbom_sha256.clone(),
            log_ref: "build.log".into(),
            sandbox_attestation: SandboxAttestation {
                non_root: true,
                no_secrets: true,
                no_host_network: true,
                no_host_socket: true,
                no_host_mount: true,
                sandbox: true,
                impure: false,
                bounded_resources: true,
            },
            blockers: Vec::new(),
            duration_ms: 1,
            created_at: "2026-11-10T00:00:00Z".into(),
        };
        receipt.validate_for(&spec).unwrap();
        EnvironmentExecutionBinding {
            plan,
            spec,
            receipt,

            revision: None,
        }
    }

    fn environment_bound_check(binding: &EnvironmentExecutionBinding) -> SpecCheck {
        SpecCheck {
            id: "test".into(),
            kind: "functional".into(),

            tags: Vec::new(),
            description: "frozen environment test".into(),
            command: vec!["cargo".into(), "test".into()],
            expect_exit: 0,
            timeout_secs: 30,
            environment_plan_id: Some(binding.plan.plan_id.clone()),
            environment_spec_sha256: Some(binding.spec.spec_sha256.clone()),
        }
    }

    struct FakeBroker {
        url: String,
        requests: Arc<Mutex<Vec<serde_json::Value>>>,
        deletes: Arc<AtomicUsize>,
        server: tokio::task::JoinHandle<()>,
    }

    impl Drop for FakeBroker {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    async fn fake_broker(
        status: axum::http::StatusCode,
        response: serde_json::Value,
    ) -> FakeBroker {
        use axum::routing::{delete, post};
        #[derive(Clone)]
        struct State {
            requests: Arc<Mutex<Vec<serde_json::Value>>>,
            deletes: Arc<AtomicUsize>,
            status: axum::http::StatusCode,
            response: serde_json::Value,
        }
        async fn environment_check(
            axum::extract::State(state): axum::extract::State<State>,
            axum::Json(body): axum::Json<serde_json::Value>,
        ) -> axum::response::Response {
            use axum::response::IntoResponse;
            state.requests.lock().unwrap().push(body);
            (state.status, axum::Json(state.response.clone())).into_response()
        }
        async fn accepted() -> axum::http::StatusCode {
            axum::http::StatusCode::NO_CONTENT
        }
        async fn removed(
            axum::extract::State(state): axum::extract::State<State>,
        ) -> axum::http::StatusCode {
            state.deletes.fetch_add(1, Ordering::SeqCst);
            axum::http::StatusCode::NO_CONTENT
        }
        let requests = Arc::new(Mutex::new(Vec::new()));
        let deletes = Arc::new(AtomicUsize::new(0));
        let state = State {
            requests: Arc::clone(&requests),
            deletes: Arc::clone(&deletes),
            status,
            response,
        };
        let router = axum::Router::new()
            .route("/v1/volumes", post(accepted))
            .route("/v1/volumes/{volume}/import", post(accepted))
            .route("/v1/volumes/{volume}", delete(removed))
            .route("/v1/environments/check", post(environment_check))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        FakeBroker {
            url: format!("http://{address}"),
            requests,
            deletes,
            server,
        }
    }

    const TEST_BROKER_TOKEN: &str = "verifier-broker-token-0123456789abcdef012345678";

    #[test]
    fn partial_environment_binding_is_refused() {
        let mut bound = check("test", vec!["cargo", "test"], 0);
        bound.environment_plan_id = Some("plan-1".into());
        assert!(require_complete_environment_binding(&bound).is_err());
        bound.environment_spec_sha256 = Some("a".repeat(64));
        assert!(require_complete_environment_binding(&bound).is_ok());
    }

    #[test]
    fn verifier_requires_a_campaign_environment_before_selecting_a_check_image() {
        let inspection = CandidateInspection {
            candidate: factory_native::db::CandidateRecord {
                id: "candidate-1".into(),
                attempt_id: "attempt-1".into(),
                action_spec_sha256: "a".repeat(64),
                commit_sha: "b".repeat(40),
                tree_sha: "c".repeat(40),
                implementer_id: "worker-1".into(),
                integration: false,
                lineage: Vec::new(),
                final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
                created_at: "2026-11-10T12:00:00Z".into(),

                environment_revision_sha256: String::new(),
                environment_revision_seq: 0,
            },
            action_id: "action-1".into(),
            action_spec: factory_native::db::ActionSpec {
                schema_version: 1,
                project_id: "project-1".into(),
                repository: "/tmp/repo".into(),
                base_commit: "d".repeat(40),
                objective: "test".into(),
                objective_sha256: "e".repeat(64),
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                allowed_paths: vec!["src".into()],
                excluded_paths: Vec::new(),
                checks: Vec::new(),
                dependency_plan: None,
                dependencies_required: false,
                environment_plan_id: None,
                environment_plan_sha256: None,
                environment_spec_sha256: None,
                environment_builder_image: None,
                environment_builder_image_digest: None,
                environment_required: true,

                environment_spec_id: None,
            },
            action_spec_sha256: "a".repeat(64),
            repository: "/tmp/repo".into(),
            base_commit: "d".repeat(40),
            integration: false,
            lineage: Vec::new(),
            acceptance_oracle: None,
            environment_execution: None,

            active_environment_revision: None,
            candidate_environment_revision_sha256: String::new(),
            candidate_environment_revision_seq: 0,
        };
        let error = require_environment_execution(&inspection).unwrap_err();
        assert!(error.to_string().contains("ENVIRONMENT_PLAN_REQUIRED"));
    }

    fn modes(path: &str, old_mode: &str, new_mode: &str) -> ChangedPathModes {
        ChangedPathModes {
            path: path.into(),
            old_mode: old_mode.into(),
            new_mode: new_mode.into(),
        }
    }

    #[test]
    fn failed_check_finding_is_bounded_and_valid() {
        let message = format!(
            "check build exited 101, expected 0: \u{1b}[31m{}\u{1b}[0m",
            "compiler error ".repeat(300)
        );
        let finding = failure_findings(&message).pop().unwrap();
        assert_eq!(finding["severity"], "blocking");
        assert_eq!(finding["points"], 5);
        assert_eq!(finding["id"], "verifier-check-failure");
        let text = finding["message"].as_str().unwrap();
        assert!(!text.contains('\u{1b}'));
        assert!(text.ends_with("[truncated]"));
        assert!(text.chars().count() <= 2_000);
        let parsed: factory_native::review::ReviewFinding =
            serde_json::from_value(finding).unwrap();
        factory_native::review_roles::validate_findings(&[parsed]).unwrap();
    }

    #[tokio::test]
    async fn checks_execute_argv_and_honor_expected_exit() {
        let root = std::env::temp_dir().join(format!("factory-verifier-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let home = root.join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::write(root.join("candidate.txt"), "expected content\n").unwrap();
        run_checks(
            &root,
            &[check(
                "present",
                vec!["grep", "-q", "expected content", "candidate.txt"],
                0,
            )],
            &home,
        )
        .await
        .unwrap();
        run_checks(
            &root,
            &[check(
                "no-factory-environment",
                vec!["sh", "-c", "env | grep -q '^FACTORY_'"],
                1,
            )],
            &home,
        )
        .await
        .unwrap();
        assert!(
            run_checks(
                &root,
                &[check(
                    "wrong-exit",
                    vec!["grep", "-q", "expected content", "candidate.txt"],
                    1,
                )],
                &home,
            )
            .await
            .is_err()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn check_timeout_kills_the_owned_process_group() {
        fn live(pid: u32) -> bool {
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                return false;
            };
            let state = stat
                .rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().next());
            !matches!(state, Some("Z" | "X" | "x"))
        }

        let root = std::env::temp_dir().join(format!("factory-verifier-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let home = root.join("home");
        std::fs::create_dir(&home).unwrap();
        let mut timed_out = check(
            "group-timeout",
            vec!["sh", "-c", "sleep 60 & echo $! > child.pid; wait"],
            0,
        );
        timed_out.timeout_secs = 1;
        let result = run_checks(&root, &[timed_out], &home).await;
        assert!(matches!(result, Err(VerificationError::Check(_))));
        let pid: u32 = std::fs::read_to_string(root.join("child.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        for _ in 0..50 {
            if !live(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // A reparented group member may remain as a zombie until PID 1 reaps
        // it; that is not a running process. The group signal is the assertion.
        assert!(
            !live(pid),
            "process-group timeout left the grandchild running"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn bounded_reader_truncates_and_drains() {
        let (captured, truncated) = read_bounded(&b"abcdefghij"[..], 4).await.unwrap();
        assert_eq!(captured, b"abcd");
        assert!(truncated);
        let (captured, truncated) = read_bounded(&b"abcdef"[..], 6).await.unwrap();
        assert_eq!(captured, b"abcdef");
        assert!(!truncated);
        let (captured, truncated) = read_bounded(&b"abcdef"[..], 0).await.unwrap();
        assert!(captured.is_empty());
        assert!(truncated);
        let (captured, truncated) = read_bounded(&b""[..], 4).await.unwrap();
        assert!(captured.is_empty());
        assert!(!truncated);
    }

    #[test]
    fn check_environment_is_an_allowlist() {
        let home = Path::new("/tmp/factory-check-home");
        let environment = safe_check_environment(home);
        let keys: Vec<&str> = environment
            .iter()
            .map(|(key, _)| key.to_str().unwrap())
            .collect();
        assert_eq!(keys, ["PATH", "HOME", "TMPDIR"]);
        assert!(
            environment
                .iter()
                .all(|(key, _)| !key.to_string_lossy().starts_with("FACTORY_"))
        );
        assert_eq!(environment[1].1, OsString::from("/tmp/factory-check-home"));
        assert_eq!(environment[2].1, OsString::from("/tmp/factory-check-home"));
    }

    #[test]
    fn scope_decision_rejects_empty_unsafe_out_of_scope_and_links() {
        let allowed = vec!["src".to_string()];
        let none: Vec<String> = Vec::new();
        assert_eq!(
            scope_violation(
                &["src/a.rs".to_string()],
                &allowed,
                &none,
                &[modes("src/a.rs", "100644", "100644")]
            ),
            None
        );
        assert_eq!(
            scope_violation(&[], &allowed, &none, &[]),
            Some(ScopeViolation::Empty)
        );
        assert_eq!(
            scope_violation(
                &["docs/a.md".to_string()],
                &allowed,
                &none,
                &[modes("docs/a.md", "100644", "100644")]
            ),
            Some(ScopeViolation::OutsideAllowedPaths("docs/a.md".into()))
        );
        assert_eq!(
            scope_violation(
                &["src/link".to_string()],
                &allowed,
                &none,
                &[modes("src/link", "100644", "120000")]
            ),
            Some(ScopeViolation::TypeChange("src/link".into()))
        );
        assert_eq!(
            scope_violation(
                &["src/gitlink".to_string()],
                &allowed,
                &none,
                &[modes("src/gitlink", "160000", "160000")]
            ),
            Some(ScopeViolation::TypeChange("src/gitlink".into()))
        );
        assert_eq!(
            scope_violation(
                &["../escape".to_string()],
                &allowed,
                &none,
                &[modes("../escape", "100644", "100644")]
            ),
            Some(ScopeViolation::UnsafePath("../escape".into()))
        );
        assert_eq!(
            scope_violation(
                &["src/a.rs".to_string()],
                &allowed,
                &none,
                &[modes("src/b.rs", "100644", "100644")]
            ),
            Some(ScopeViolation::Inconsistent)
        );
        assert_eq!(
            scope_violation(
                &["src/a.rs".to_string()],
                &[],
                &none,
                &[modes("src/a.rs", "100644", "100644")]
            ),
            Some(ScopeViolation::OutsideAllowedPaths("src/a.rs".into()))
        );
    }

    #[test]
    fn scope_decision_enforces_allow_all_with_exclusions_and_hard_secrets() {
        let allow_all = vec![".".to_string()];
        let none: Vec<String> = Vec::new();
        assert_eq!(
            scope_violation(
                &["src/lib.rs".to_string()],
                &allow_all,
                &none,
                &[modes("src/lib.rs", "100644", "100644")]
            ),
            None
        );
        let excluded = vec!["generated".to_string(), "*.snap".to_string()];
        assert_eq!(
            scope_violation(
                &["generated/output.rs".to_string()],
                &allow_all,
                &excluded,
                &[modes("generated/output.rs", "100644", "100644")]
            ),
            Some(ScopeViolation::ExcludedPath("generated/output.rs".into()))
        );
        assert_eq!(
            scope_violation(
                &["ui/main.snap".to_string()],
                &allow_all,
                &excluded,
                &[modes("ui/main.snap", "100644", "100644")]
            ),
            Some(ScopeViolation::ExcludedPath("ui/main.snap".into()))
        );
        assert_eq!(
            scope_violation(
                &["config/.env.production".to_string()],
                &allow_all,
                &none,
                &[modes("config/.env.production", "100644", "100644")]
            ),
            Some(ScopeViolation::ExcludedPath(
                "config/.env.production".into()
            ))
        );
        assert_eq!(
            scope_violation(
                &["certs/server.key".to_string()],
                &allow_all,
                &none,
                &[modes("certs/server.key", "100644", "100644")]
            ),
            Some(ScopeViolation::ExcludedPath("certs/server.key".into()))
        );
    }

    #[test]
    fn parses_raw_diff_modes_and_paths() {
        let output = b":100644 100644 \
1111111111111111111111111111111111111111 \
2222222222222222222222222222222222222222 M\0src/a.rs\0\
:000000 120000 0000000000000000000000000000000000000000 \
3333333333333333333333333333333333333333 A\0src/link\0";
        let entries = parse_raw_diff(output).unwrap();
        assert_eq!(
            entries,
            vec![
                modes("src/a.rs", "100644", "100644"),
                modes("src/link", "000000", "120000"),
            ]
        );
        assert_eq!(
            parse_raw_diff(b"100644 100644 a b M\0src/a.rs\0"),
            Err("raw diff record has no mode header".into())
        );
    }

    #[test]
    fn git_identity_requires_single_parent_on_frozen_base() {
        let root = std::env::temp_dir().join(format!("factory-verifier-git-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for arguments in [
            vec!["init", "-q"],
            vec!["config", "user.name", "Verifier Test"],
            vec!["config", "user.email", "verifier@example.invalid"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(root.join("seed"), "base\n").unwrap();
        for arguments in [vec!["add", "seed"], vec!["commit", "-qm", "base"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let base = git(&root, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(root.join("seed"), "candidate\n").unwrap();
        for arguments in [vec!["add", "seed"], vec!["commit", "-qm", "candidate"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let commit = git(&root, &["rev-parse", "HEAD"]).unwrap();
        let tree = git(&root, &["show", "-s", "--format=%T", &commit]).unwrap();
        verify_git_identity(&root, &base, &commit, &tree).unwrap();
        assert!(verify_git_identity(&root, &commit, &commit, &tree).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    fn brokered_dependency_plan() -> factory_native::dependencies::DependencyPlan {
        let mut planning = factory_native::planning::DependencyPlan::default();
        planning.strategy = factory_native::planning::DependencyStrategy::BrokeredFetch;
        planning.adapter = "cargo".into();
        planning.adapters = vec!["cargo".into()];
        planning.adapter_inputs = vec![factory_native::planning::DependencyAdapterInput {
            adapter: "cargo".into(),
            manifests: vec!["Cargo.toml".into()],
            lockfile_path: "Cargo.lock".into(),
            lockfile_sha256: "b".repeat(64),
            vendor_path: "vendor".into(),
            registry: "registry+https://github.com/rust-lang/crates.io-index".into(),
            allowed_registries: vec![
                "registry+https://github.com/rust-lang/crates.io-index".into(),
            ],
        }];
        planning.manifests = vec![
            factory_native::planning::DependencyManifestRecord {
                path: "Cargo.toml".into(),
                adapter: "cargo".into(),
                ecosystem: "rust".into(),
                kind: "manifest".into(),
                sha256: "a".repeat(64),
            },
            factory_native::planning::DependencyManifestRecord {
                path: "Cargo.lock".into(),
                adapter: "cargo".into(),
                ecosystem: "rust".into(),
                kind: "lockfile".into(),
                sha256: "b".repeat(64),
            },
        ];
        planning.cache_ref = "vendor".into();
        planning.lockfile_path = "Cargo.lock".into();
        planning.lockfile_sha256 = "b".repeat(64);
        planning.vendor_path = "vendor".into();
        planning.registry = "registry+https://github.com/rust-lang/crates.io-index".into();
        planning.allowed_registries =
            vec!["registry+https://github.com/rust-lang/crates.io-index".into()];
        planning.sbom_ref = "artifacts/sbom.json".into();
        planning.evidence_refs = vec!["Cargo.lock".into()];
        factory_native::dependencies::from_frozen_planning(&planning, "artifacts/sbom.json")
            .unwrap()
            .expect("brokered dependency plan")
    }

    #[test]
    fn candidate_scope_admits_brokered_dependency_vendor_output() {
        let root = std::env::temp_dir().join(format!("factory-verifier-dep-{}", Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        for arguments in [
            vec!["init", "-q"],
            vec!["config", "user.name", "Verifier Test"],
            vec!["config", "user.email", "verifier@example.invalid"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/keep.txt"), "base\n").unwrap();
        for arguments in [vec!["add", "."], vec!["commit", "-qm", "base"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let base = git(&root, &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(root.join("src/keep.txt"), "changed\n").unwrap();
        std::fs::create_dir_all(root.join("vendor/.factory-supply-chain")).unwrap();
        std::fs::write(
            root.join("vendor/.factory-supply-chain/advisories.json"),
            "{}\n",
        )
        .unwrap();
        for arguments in [vec!["add", "."], vec!["commit", "-qm", "candidate"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let commit = git(&root, &["rev-parse", "HEAD"]).unwrap();
        let tree = git(&root, &["show", "-s", "--format=%T", &commit]).unwrap();
        let mut inspection = oracle_test_inspection(None);
        inspection.repository = root.to_string_lossy().into_owned();
        inspection.base_commit = base.clone();
        inspection.candidate.commit_sha = commit;
        inspection.candidate.tree_sha = tree;
        inspection.action_spec.dependency_plan = Some(brokered_dependency_plan());
        assert!(enforce_candidate_scope(&inspection).is_ok());

        std::fs::create_dir(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/out.md"), "outside\n").unwrap();
        for arguments in [vec!["add", "."], vec!["commit", "-qm", "outside scope"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let commit = git(&root, &["rev-parse", "HEAD"]).unwrap();
        let tree = git(&root, &["show", "-s", "--format=%T", &commit]).unwrap();
        inspection.candidate.commit_sha = commit;
        inspection.candidate.tree_sha = tree;
        let error = enforce_candidate_scope(&inspection).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("outside the frozen allowed paths"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn verifier_uses_the_frozen_builder_check_path() {
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        let broker = fake_broker(
            axum::http::StatusCode::OK,
            serde_json::json!({
                "checkId": "test",
                "description": "frozen environment test",
                "specSha256": binding.spec.spec_sha256,
                "status": "PASSED",
                "exitCode": 0,
                "expectExit": 0,
                "passed": true,
                "diagnostic": "frozen environment test (exit 0, expected 0)",
                "logs": "ok\n",
                "logsTruncated": false,
                "stdout": "ok\n",
                "stderr": "",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "cleanupConfirmed": true,
                "durationMs": 2
            }),
        )
        .await;
        let backend = VerifierBackend::Broker(
            BrokerVolumes::new(
                &broker.url,
                TEST_BROKER_TOKEN.into(),
                ResourceOwner::Verifier,
            )
            .unwrap(),
        );
        let worktree =
            std::env::temp_dir().join(format!("factory-verifier-env-{}", Uuid::new_v4()));
        std::fs::create_dir(&worktree).unwrap();
        std::fs::write(worktree.join("candidate.txt"), "content\n").unwrap();
        let result =
            run_sandboxed_checks(&backend, &worktree, &binding, std::slice::from_ref(&check)).await;
        assert!(result.is_ok(), "{result:?}");
        let requests = broker.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request["check"]["checkId"], "test");
        assert_eq!(request["check"]["description"], "frozen environment test");
        assert_eq!(
            request["check"]["argv"],
            serde_json::json!(["cargo", "test"])
        );
        assert_eq!(request["check"]["timeoutSecs"], 30);
        assert_eq!(request["image"], binding.spec.builder_image);
        assert_eq!(request["digest"], binding.spec.builder_image_digest);
        assert_eq!(request["spec"]["specSha256"], binding.spec.spec_sha256);
        assert_eq!(request["plan"]["planSha256"], binding.plan.plan_sha256);
        assert!(
            request["workspaceVolume"]
                .as_str()
                .is_some_and(|volume| volume.starts_with("factory-ws-"))
        );
        drop(requests);
        assert_eq!(broker.deletes.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(worktree);
    }

    #[tokio::test]
    async fn verifier_fails_closed_on_builder_refusal_and_missing_binding() {
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        let broker = fake_broker(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({
                "code": "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "error": "the environment builder is not ready"
            }),
        )
        .await;
        let backend = VerifierBackend::Broker(
            BrokerVolumes::new(
                &broker.url,
                TEST_BROKER_TOKEN.into(),
                ResourceOwner::Verifier,
            )
            .unwrap(),
        );
        let worktree =
            std::env::temp_dir().join(format!("factory-verifier-refusal-{}", Uuid::new_v4()));
        std::fs::create_dir(&worktree).unwrap();
        std::fs::write(worktree.join("candidate.txt"), "content\n").unwrap();
        let error = run_sandboxed_checks(&backend, &worktree, &binding, &[check])
            .await
            .expect_err("builder refusal must fail closed");
        assert!(
            error
                .to_string()
                .contains("ENVIRONMENT_BUILDER_UNAVAILABLE"),
            "{error}"
        );
        assert_eq!(broker.deletes.load(Ordering::SeqCst), 1);

        let mut unbound = environment_bound_check(&binding);
        unbound.environment_spec_sha256 = None;
        let error = require_complete_environment_binding(&unbound)
            .expect_err("partial binding must be refused");
        assert!(error.to_string().contains("ENVIRONMENT_PLAN_REQUIRED"));
        let _ = std::fs::remove_dir_all(worktree);
    }

    fn oracle_test_inspection(
        oracle: Option<factory_native::acceptance_oracle::AcceptanceOracle>,
    ) -> CandidateInspection {
        CandidateInspection {
            candidate: factory_native::db::CandidateRecord {
                id: "candidate-1".into(),
                attempt_id: "attempt-1".into(),
                action_spec_sha256: "a".repeat(64),
                commit_sha: "b".repeat(40),
                tree_sha: "c".repeat(40),
                implementer_id: "worker-1".into(),
                integration: false,
                lineage: Vec::new(),
                final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
                created_at: "2026-11-10T12:00:00Z".into(),

                environment_revision_sha256: String::new(),
                environment_revision_seq: 0,
            },
            action_id: "action-1".into(),
            action_spec: factory_native::db::ActionSpec {
                schema_version: 1,
                project_id: "project-1".into(),
                repository: "/tmp/repo".into(),
                base_commit: "d".repeat(40),
                objective: "test".into(),
                objective_sha256: "e".repeat(64),
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                allowed_paths: vec!["src".into()],
                excluded_paths: Vec::new(),
                checks: vec![check("action", vec!["cargo", "check"], 0)],
                dependency_plan: None,
                dependencies_required: false,
                environment_plan_id: None,
                environment_plan_sha256: None,
                environment_spec_sha256: None,
                environment_builder_image: None,
                environment_builder_image_digest: None,
                environment_required: false,
                environment_spec_id: None,
            },
            action_spec_sha256: "a".repeat(64),
            repository: "/tmp/repo".into(),
            base_commit: "d".repeat(40),
            integration: false,
            lineage: Vec::new(),
            acceptance_oracle: oracle,
            environment_execution: None,

            active_environment_revision: None,
            candidate_environment_revision_sha256: String::new(),
            candidate_environment_revision_seq: 0,
        }
    }

    #[test]
    fn oracle_digest_is_validated_and_required_for_inspection() {
        let checks = vec![
            SpecCheck {
                id: "build".into(),
                kind: "build".into(),

                tags: Vec::new(),
                description: "build".into(),
                command: vec!["cargo".into(), "build".into()],
                expect_exit: 0,
                timeout_secs: 30,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "test".into(),
                kind: "test".into(),

                tags: Vec::new(),
                description: "test".into(),
                command: vec!["cargo".into(), "test".into()],
                expect_exit: 0,
                timeout_secs: 30,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "functional".into(),
                kind: "functional".into(),

                tags: Vec::new(),
                description: "functional".into(),
                command: vec!["cargo".into(), "test".into(), "acceptance".into()],
                expect_exit: 0,
                timeout_secs: 30,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "negative".into(),
                kind: "negative".into(),

                tags: Vec::new(),
                description: "negative".into(),
                command: vec!["cargo".into(), "test".into(), "rejects".into()],
                expect_exit: 1,
                timeout_secs: 30,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
        ];
        let oracle = factory_native::acceptance_oracle::AcceptanceOracle::new(
            "action-1",
            "project-1",
            None,
            None,
            &"d".repeat(40),
            &"e".repeat(64),
            factory_native::lead::QualityPolicy {
                required_kinds: vec![
                    "build".into(),
                    "test".into(),
                    "functional".into(),
                    "negative".into(),
                ],
                required_tags: Vec::new(),
            },
            factory_native::acceptance_oracle::OracleSource::Owner,
            checks,
            "2026-12-22T00:00:00Z",
        )
        .unwrap();
        let digest = oracle.digest.clone();
        let mut inspection = oracle_test_inspection(Some(oracle));
        assert_eq!(oracle_digest_for_inspection(&inspection).unwrap(), digest);
        inspection
            .acceptance_oracle
            .as_mut()
            .unwrap()
            .digest
            .clear();
        assert!(oracle_digest_for_inspection(&inspection).is_err());
        inspection.acceptance_oracle.as_mut().unwrap().digest = digest;
        inspection.acceptance_oracle.as_mut().unwrap().action_id = "other-action".into();
        assert!(oracle_digest_for_inspection(&inspection).is_err());
        let no_oracle = oracle_test_inspection(None);
        assert_eq!(oracle_digest_for_inspection(&no_oracle).unwrap(), "");
    }

    #[test]
    fn verifier_workspace_allocation_recovers_stale_candidate_worktree() {
        let root =
            std::env::temp_dir().join(format!("factory-verifier-recovery-{}", Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for arguments in [
            vec!["init", "-q"],
            vec!["config", "user.name", "Verifier Test"],
            vec!["config", "user.email", "verifier@example.invalid"],
        ] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(repo.join("seed"), "base\n").unwrap();
        for arguments in [vec!["add", "seed"], vec!["commit", "-qm", "base"]] {
            assert!(
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(arguments)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let base = git(&repo, &["rev-parse", "HEAD"]).unwrap();
        let workspace_root = root.join("workspaces");
        let allocator = WorkspaceAllocator::new(&repo, &workspace_root).unwrap();
        let stale = allocator.allocate("verify-candidate-1", &base).unwrap();
        let stale_path = stale.path().to_path_buf();
        std::fs::write(stale_path.join("stale.txt"), "stale\n").unwrap();
        let mut recovered = allocate_verifier_workspace(&allocator, "candidate-1", &base).unwrap();
        assert_eq!(recovered.path(), stale_path.as_path());
        assert!(!recovered.path().join("stale.txt").exists());
        assert_eq!(
            std::fs::read_to_string(recovered.path().join("seed")).unwrap(),
            "base\n"
        );
        recovered.cleanup().unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn verifier_cleanup_failure_is_infrastructure_and_blocks_any_receipt() {
        let cleanup_error = || WorkspaceError::Cleanup("worktree registration remains".into());
        let ok = combine_verification_cleanup(Ok(()), Ok(()));
        assert!(ok.is_ok());

        let check_failure = || VerificationError::Check("check failed".into());
        let preserved = combine_verification_cleanup(Err(check_failure()), Ok(()));
        assert!(matches!(preserved, Err(VerificationError::Check(_))));

        let cleanup_only = combine_verification_cleanup(Ok(()), Err(cleanup_error()));
        assert!(matches!(
            cleanup_only,
            Err(VerificationError::Infrastructure(_))
        ));
        assert!(
            cleanup_only
                .unwrap_err()
                .to_string()
                .contains("workspace cleanup failed")
        );

        let both = combine_verification_cleanup(Err(check_failure()), Err(cleanup_error()));
        assert!(
            matches!(both, Err(VerificationError::Infrastructure(_))),
            "cleanup failure must invalidate PASS/FAIL receipt submission"
        );
        let message = both.unwrap_err().to_string();
        assert!(message.contains("check failed"));
        assert!(message.contains("worktree registration remains"));
    }
}
