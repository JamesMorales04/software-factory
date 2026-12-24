//! Trusted Worker: Core lease coordination and Supervisor-mediated execution.
//!
//! The Worker never mounts or executes a project directly. It asks the trusted
//! Supervisor for a durable per-Attempt workspace, sends a bounded command into
//! an allowlisted rootless Podman sandbox, and reports the exact candidate. No
//! provider credentials, Podman socket or host workspace path reach the
//! sandbox.

use std::{env, time::Duration};

use chrono::Utc;
use factory_native::db::{
    ActionSpec, AssignmentSkill, ExecutionCheckReceiptRecord, ProviderTerminal,
    ProviderToolEventRecord, ProviderTurnAuthorization, WorkerPromptBundle,
};
use factory_native::execution::{
    ApplyFilesRequest, DeleteFileRequest, DeleteFileResult, ExecuteWorkspace, ExecutionResult,
    GrepRequest, GrepResult, ListDirRequest, ListDirResult, PatchFileRequest, PatchFileResult,
    ReadFileRequest, ReadFileResult, RenameFileRequest, RenameFileResult, ToolRunRequest,
    WorkspaceAllocation, WorkspaceHandle, WorkspaceStatus, WriteFilesRequest,
};
use factory_native::execution_policy::{
    ContinuationDecision, FrozenExecutionPolicy, OperationLimits, ProgressCheckpoint,
    ProgressEvidence, ProgressKind,
};
use factory_native::progress::ProgressCheckpointRequest;
const ALLOCATION_CONFLICT_PREFIX: &str = "workspace allocation conflict: ";
const ALLOCATION_CONFLICT_REASONS: [&str; 6] = [
    "repository_or_base_mismatch",
    "generation_not_newer",
    "completed_workspace",
    "active_execution",
    "active_environment_check",
    "stale_container_reference",
];

/// Read at most `limit` bytes from a response so a hostile/large error body is
/// never materialized in full. Only a bounded prefix is parsed as JSON.
async fn bounded_response_body(mut response: reqwest::Response, limit: usize) -> String {
    let mut bytes = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let remaining = limit.saturating_sub(bytes.len());
        if remaining == 0 {
            break;
        }
        if chunk.len() > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Translate a failed workspace allocation without copying an arbitrary body.
/// Only a 409 with the exact typed prefix and one of the six known reasons is
/// surfaced; everything else is reduced to the status code.
async fn supervisor_allocation_error(
    response: reqwest::Response,
    label: &str,
    attempt_id: &str,
) -> String {
    let status = response.status();
    if status == reqwest::StatusCode::CONFLICT {
        let body = bounded_response_body(response, 4096).await;
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body)
            && let Some(error) = value.get("error").and_then(serde_json::Value::as_str)
            && let Some(reason) = error.strip_prefix(ALLOCATION_CONFLICT_PREFIX)
            && ALLOCATION_CONFLICT_REASONS.contains(&reason)
        {
            return format!("Supervisor refused {label}: 409 {error} attempt={attempt_id}");
        }
        return format!("Supervisor refused {label}: 409 attempt={attempt_id}");
    }
    format!("Supervisor refused {label}: {status} attempt={attempt_id}")
}

use factory_native::agentic::{ContextPolicy, HandoffSummary};
use factory_native::context::{
    ContextBudget, ContextError, ContextFacts, ContextHandler, ContextProbe, ContextStep,
    ToolResultEntry, probes_for_handoff,
};
use factory_native::protocol::{
    DynamicToolCallParams, DynamicToolCallResult, DynamicToolContentItem, DynamicToolSpec, JsonRpc,
    RpcEvent, ThreadStartParams, ThreadTokenUsageUpdatedParams, TurnSandboxPolicy, TurnStartParams,
    UserInput,
};
use factory_native::provider_adapter::ProviderAdapter;
use factory_native::provider_egress::{EgressConfig, SharedTurnPolicy, TurnPolicy};
use factory_native::provider_patch::{
    ProviderAction, ProviderUsage, extract_action, extract_action_text, extract_plan, extract_usage,
};
use factory_native::provider_reliability::{
    MAX_STRUCTURED_REPAIRS, SseReconnectPolicy, StructuredOutputError, StructuredOutputRepair,
    TerminalCompletion, candidate_allowed, decode_structured_output,
};
use factory_native::provider_sandbox::{
    ContainerProviderSandbox, ContainerSandboxConfig, ProviderSandbox, ProviderSandboxConfig,
    SandboxTransport,
};
use factory_native::provider_stream::{
    EventStreamConnector, ProviderStreamError, ReconnectWaiter, SystemClock, TerminalDecision,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

macro_rules! log_line {
    ($($arg:tt)*) => {
        eprintln!("{}", factory_native::telemetry::redact(&format!($($arg)*)));
    };
}

const CORE_TIMEOUT: Duration = Duration::from_secs(30);
const SUPERVISOR_TIMEOUT: Duration = Duration::from_secs(900);

#[derive(Debug, Deserialize)]
struct ClaimResponse {
    dispatch_supported: bool,
    assignment: Option<Assignment>,
}

#[derive(Debug, Deserialize)]
struct Assignment {
    lease: Lease,
    #[serde(default)]
    campaign_id: String,
    #[serde(default)]
    work_item_id: String,
    #[serde(default)]
    progress_last_sequence: u64,
    action_id: String,
    action_spec: ActionSpec,
    action_spec_sha256: String,
    repository: String,
    execution_mode: String,
    kind: String,
    integration_candidates: Vec<String>,
    #[serde(default)]
    provider: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    provider_mode: String,
    #[serde(default)]
    delegation_id: String,
    #[serde(default)]
    execution_policy: Option<FrozenExecutionPolicy>,
    #[serde(default)]
    allowed_tools: Vec<String>,
    #[serde(default)]
    tool_definitions: Vec<factory_native::tool_registry::ToolDefinition>,
    #[serde(default)]
    gateway_tools: Vec<factory_native::tool_gateway::GatewayToolSummary>,
    /// Exact Core grants bound to this attempt. A V3 assignment must present
    /// one before every local or gateway tool execution.
    #[serde(default)]
    tool_grants: Vec<factory_native::agent_tools::AgentToolGrantProjection>,
    #[serde(default)]
    tool_grant_required: bool,
    #[serde(default)]
    agent_session_id: String,
    #[serde(default)]
    attempt_grant: String,
    #[serde(default)]
    skills: Vec<AssignmentSkill>,
    /// Frozen Core prompt bundle and output schema for this assignment. The
    /// Worker consumes it as-is and never composes role prompts locally.
    prompt_bundle: WorkerPromptBundle,
    #[serde(default)]
    environment_execution:
        Option<factory_native::planning::environment::EnvironmentExecutionBinding>,
    /// Optional Core assignment override for deterministic context handling.
    #[serde(default)]
    context_policy: Option<ContextPolicy>,
    /// Optional model context window override. Falls back to
    /// `FACTORY_PROVIDER_MODEL_CONTEXT`, then the conservative 128k default.
    #[serde(default)]
    context_window_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderProfile {
    provider: String,
    kind: String,
    model: String,
    base_url: String,
    credential: String,
}

/// The deterministic fixture transport is a test-only seam. It is never an
/// implemented `ProviderAdapter`.
const FIXTURE_PROVIDER_KIND: &str = "fixture";

/// Validate that a stored provider profile belongs to the exact assignment and
/// names an implemented adapter compatible with the selected transport.
fn validate_provider_profile(
    profile: &ProviderProfile,
    assignment: &Assignment,
    transport_adapter: ProviderAdapter,
) -> Result<(), Box<dyn std::error::Error>> {
    if profile.provider != assignment.provider {
        return Err(format!(
            "Factory provider profile is for provider {:?} but the authorized assignment is {:?}",
            profile.provider, assignment.provider
        )
        .into());
    }
    if profile.model != assignment.model {
        return Err(format!(
            "Factory provider profile is for model {:?} but the authorized assignment is {:?}",
            profile.model, assignment.model
        )
        .into());
    }
    let adapter = ProviderAdapter::from_adapter_id(&profile.kind).ok_or_else(|| {
        format!(
            "Factory provider profile adapter {:?} is not an implemented adapter",
            profile.kind
        )
    })?;
    if !adapter.supports_provider_session() {
        return Err(format!(
            "provider adapter {:?} cannot serve a Worker provider session",
            profile.kind
        )
        .into());
    }
    if adapter != transport_adapter {
        return Err(format!(
            "provider adapter {:?} is incompatible with the {:?} transport",
            profile.kind,
            transport_adapter.adapter_id()
        )
        .into());
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct Lease {
    attempt_id: String,
    generation: i64,
}

struct Supervisor {
    client: reqwest::Client,
    base: reqwest::Url,
    token: String,
    image: String,
    timeout_secs: u64,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bootstrap_token = factory_native::secrets::required("FACTORY_WORKER_BOOTSTRAP_TOKEN")?;
    let worker_id = env::var("FACTORY_WORKER_ID").map_err(|_| "FACTORY_WORKER_ID required")?;
    let registration_key = factory_native::secrets::required("FACTORY_WORKER_REGISTRATION_KEY")?;
    if bootstrap_token.is_empty() || worker_id.trim().is_empty() || registration_key.is_empty() {
        return Err(
            "Worker bootstrap token, identity and registration key must not be empty".into(),
        );
    }
    let core = validated_loopback_url(
        &env::var("FACTORY_CORE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into()),
        "FACTORY_CORE_URL",
        &["core-control"],
    )?;
    let supervisor = Supervisor {
        client: reqwest::Client::builder()
            .timeout(SUPERVISOR_TIMEOUT)
            .build()?,
        base: validated_loopback_url(
            &env::var("FACTORY_SUPERVISOR_URL").map_err(|_| "FACTORY_SUPERVISOR_URL required")?,
            "FACTORY_SUPERVISOR_URL",
            &["supervisor"],
        )?,
        token: factory_native::secrets::required("FACTORY_SUPERVISOR_WORKER_TOKEN")?,
        image: env::var("FACTORY_WORKER_FIXTURE_IMAGE").unwrap_or_else(|_| "alpine:3.20".into()),
        timeout_secs: env::var("FACTORY_WORKER_FIXTURE_TIMEOUT_SECS")
            .unwrap_or_else(|_| "120".into())
            .parse()?,
    };
    if supervisor.token.len() < 32 {
        return Err("FACTORY_SUPERVISOR_WORKER_TOKEN must be at least 32 bytes".into());
    }
    if supervisor.timeout_secs == 0 || supervisor.timeout_secs > 600 {
        return Err("FACTORY_WORKER_FIXTURE_TIMEOUT_SECS must be between 1 and 600".into());
    }
    factory_native::telemetry::register_secret(&bootstrap_token);
    factory_native::telemetry::register_secret(&registration_key);
    factory_native::telemetry::register_secret(&supervisor.token);
    let once = env::var("FACTORY_WORKER_ONCE").ok().as_deref() == Some("1");
    let client = reqwest::Client::builder().timeout(CORE_TIMEOUT).build()?;
    let response = client
        .post(core.join("worker/register")?)
        .bearer_auth(bootstrap_token)
        .json(&json!({"worker_id":worker_id,"registration_key":registration_key}))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("Core refused Worker registration: {}", response.status()).into());
    }
    let body: serde_json::Value = response.json().await?;
    let session_token = body
        .get("session_token")
        .and_then(serde_json::Value::as_str)
        .ok_or("Core did not return a Worker session credential")?
        .to_owned();
    if body.get("worker_id").and_then(serde_json::Value::as_str) != Some(worker_id.as_str()) {
        return Err("Core returned a different Worker identity".into());
    }

    if env::var("FACTORY_WORKER_RECOVER").ok().as_deref() == Some("1") {
        recover_provider_sessions(&client, &core, &session_token, &worker_id).await?;
        return Ok(());
    }
    if env::var("FACTORY_WORKER_RECOVER_ON_START").as_deref() == Ok("1")
        && let Err(error) =
            recover_provider_sessions(&client, &core, &session_token, &worker_id).await
    {
        log_line!("worker startup provider recovery: {error}");
    }

    loop {
        let response = client
            .post(core.join("worker/claim")?)
            .bearer_auth(&session_token)
            .json(&json!({"worker_id":worker_id}))
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(format!("Core refused Worker claim: {}", response.status()).into());
        }
        let claim: ClaimResponse = response.json().await?;
        if !claim.dispatch_supported {
            return Err("Core reports dispatch unsupported for this Worker".into());
        }
        let Some(assignment) = claim.assignment else {
            if once {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        if !matches!(
            assignment.execution_mode.as_str(),
            "FIXTURE" | "TRUSTED_LOCAL_PROVIDER"
        ) {
            return Err(format!(
                "Worker refuses unverified execution mode {}",
                assignment.execution_mode
            )
            .into());
        }
        if assignment.execution_mode == "FIXTURE"
            && let Some(reason) = fixture_dependency_blocker(&assignment.action_spec)
        {
            return Err(reason.into());
        }
        validate_assignment_contract(&assignment)?;
        let heartbeat_client = client.clone();
        let heartbeat_url = core.join("worker/heartbeat")?;
        let heartbeat_token = session_token.clone();
        let heartbeat_worker = worker_id.clone();
        let heartbeat_attempt = assignment.lease.attempt_id.clone();
        let heartbeat_generation = assignment.lease.generation;
        let heartbeat = tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(15));
            ticker.tick().await;
            let mut consecutive_failures = 0_u32;
            loop {
                ticker.tick().await;
                let response = heartbeat_client
                    .post(heartbeat_url.clone())
                    .bearer_auth(&heartbeat_token)
                    .json(&json!({
                        "attempt_id": heartbeat_attempt,
                        "worker_id": heartbeat_worker,
                        "generation": heartbeat_generation
                    }))
                    .send()
                    .await;
                match response {
                    Ok(value) if value.status().is_success() => {
                        if consecutive_failures > 0 {
                            log_line!(
                                "worker heartbeat recovered after {consecutive_failures} failed renewal(s)"
                            );
                        }
                        consecutive_failures = 0;
                    }
                    Ok(value) => {
                        let status = value.status();
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        if heartbeat_failure_action(status.as_u16()) == HeartbeatFailureAction::Stop
                        {
                            log_line!(
                                "worker heartbeat rejected status={status}; lease renewal stopped"
                            );
                            return;
                        }
                        if consecutive_failures == 1 || consecutive_failures.is_multiple_of(4) {
                            log_line!(
                                "worker heartbeat non-success status={status} consecutive_failures={consecutive_failures}; retrying"
                            );
                        }
                    }
                    Err(error) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        if consecutive_failures == 1 || consecutive_failures.is_multiple_of(4) {
                            log_line!(
                                "worker heartbeat request failed: {error} consecutive_failures={consecutive_failures}; retrying"
                            );
                        }
                    }
                }
            }
        });
        let execution = if assignment.kind == "INTEGRATION" {
            execute_assignment(
                &client,
                &core,
                &session_token,
                &worker_id,
                &assignment,
                &supervisor,
            )
            .await
            .map(FinalizedCandidate::model_final)
        } else if assignment.execution_mode == "TRUSTED_LOCAL_PROVIDER" {
            execute_provider_assignment(
                &client,
                &core,
                &session_token,
                &worker_id,
                &assignment,
                &supervisor,
            )
            .await
        } else {
            execute_assignment(
                &client,
                &core,
                &session_token,
                &worker_id,
                &assignment,
                &supervisor,
            )
            .await
            .map(FinalizedCandidate::model_final)
        };
        heartbeat.abort();
        match execution {
            Ok(finalized) => {
                let endpoint = if assignment.kind == "INTEGRATION" {
                    "worker/integrated_candidate"
                } else {
                    "worker/candidate"
                };
                let mut payload = json!({
                    "attempt_id": assignment.lease.attempt_id,
                    "worker_id": worker_id,
                    "generation": assignment.lease.generation,
                    "action_spec_sha256": assignment.action_spec_sha256,
                    "commit_sha": finalized.candidate.commit_sha,
                    "tree_sha": finalized.candidate.tree_sha
                });
                if assignment.kind != "INTEGRATION" {
                    payload["final_source"] = json!(finalized.final_source);
                    if let Some(salvage) = &finalized.salvage {
                        payload["salvage"] = json!(salvage);
                    }
                }
                let response = client
                    .post(core.join(endpoint)?)
                    .bearer_auth(&session_token)
                    .json(&payload)
                    .send()
                    .await?;
                if !response.status().is_success() {
                    let message = format!(
                        "Core rejected candidate: {} {}",
                        response.status(),
                        response.text().await.unwrap_or_default()
                    );
                    // A policy rejection is terminal for this Attempt. Leaving
                    // the lease and Run behind made the Worker restart loop
                    // re-execute the same rejected candidate indefinitely.
                    report_terminal_failure(
                        &client,
                        &core,
                        &session_token,
                        &worker_id,
                        &assignment,
                        "FAILED",
                        &message,
                    )
                    .await?;
                    log_line!("sandbox candidate rejected: {message}");
                    if once {
                        return Ok(());
                    }
                    continue;
                }
                println!(
                    "sandbox candidate accepted for action {}",
                    assignment.action_id
                );
            }
            Err(error) => {
                let message = error.to_string();
                // A deterministic progress hold or a progress-transport failure
                // is a control state, never a generic failed attempt. Core
                // records BLOCKED and refuses redispatch until operator or
                // verified-change resolution.
                let terminal_status = if error.downcast_ref::<WorkerProgressHalt>().is_some()
                    || error.downcast_ref::<ProgressTransportError>().is_some()
                {
                    "BLOCKED"
                } else {
                    "FAILED"
                };
                report_terminal_failure(
                    &client,
                    &core,
                    &session_token,
                    &worker_id,
                    &assignment,
                    terminal_status,
                    &message,
                )
                .await?;
                log_line!("sandbox execution failed: {message}");
                if once {
                    return Err(error);
                }
            }
        }
        if once {
            return Ok(());
        }
    }
}

async fn report_terminal_failure(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
    assignment: &Assignment,
    terminal_status: &str,
    message: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let response = client
        .post(core.join("worker/report")?)
        .bearer_auth(session_token)
        .json(&json!({
            "attempt_id": assignment.lease.attempt_id,
            "worker_id": worker_id,
            "generation": assignment.lease.generation,
            "receipt_id": Uuid::new_v4().to_string(),
            "result_sha256": sha256_hex(message.as_bytes()),
            "terminal_status": terminal_status,
            "reason": message.chars().take(4_096).collect::<String>()
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!(
            "Core refused terminal report: {} {}",
            response.status(),
            response.text().await.unwrap_or_default()
        )
        .into());
    }
    Ok(())
}

async fn recover_provider_sessions(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mode = env::var("FACTORY_PROVIDER_SANDBOX").unwrap_or_default();
    factory_native::provider_lifecycle::recover_unresolved_provider_sessions(
        client,
        core,
        session_token,
        worker_id,
        |session| {
            let mode = mode.clone();
            let directory = session.provider_directory.clone();
            let provider_session_id = session.provider_session_id.clone();
            async move {
                match mode.as_str() {
                    "bwrap" => confined_recovery_receipt(&directory, &provider_session_id)
                        .map(str::to_owned),
                    "container" => container_recovery_receipt(&directory)
                        .await
                        .map(str::to_owned),
                    "unconfined" => unconfined_recovery_receipt(&directory, &provider_session_id)
                        .await
                        .map(str::to_owned),
                    _ => Err("provider sandbox is not configured for recovery".into()),
                }
            }
        },
    )
    .await?;
    Ok(())
}

fn confined_recovery_receipt(
    directory: &str,
    provider_session_id: &str,
) -> Result<&'static str, String> {
    let root = env::var("FACTORY_PROVIDER_SESSION_ROOT")
        .map_err(|_| "FACTORY_PROVIDER_SESSION_ROOT required for confined recovery")?;
    factory_native::provider_sandbox::confined_recovery_receipt(
        directory,
        provider_session_id,
        std::path::Path::new(&root),
    )
}

async fn container_recovery_receipt(directory: &str) -> Result<&'static str, String> {
    let root = env::var("FACTORY_PROVIDER_SESSION_ROOT")
        .map_err(|_| "FACTORY_PROVIDER_SESSION_ROOT required for container recovery")?;
    let root = std::path::Path::new(&root)
        .canonicalize()
        .map_err(|error| format!("provider session root is unavailable: {error}"))?;
    let path = std::path::Path::new(directory);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("provider session directory is missing")?;
    if name.len() != 36
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return Err("provider session directory is not a UUID".into());
    }
    let parent_matches = path
        .parent()
        .and_then(|parent| parent.canonicalize().ok())
        .is_some_and(|parent| parent == root);
    if !parent_matches {
        return Err("provider session directory is outside the configured root".into());
    }
    let existed = path.is_dir();
    if existed
        && path
            .canonicalize()
            .map(|canonical| canonical.parent() != Some(root.as_path()))
            .unwrap_or(true)
    {
        return Err("provider session directory escaped the configured root".into());
    }
    let container = format!("factory-provider-{name}");
    let url = env::var("FACTORY_RUNTIME_BROKER_URL")
        .map_err(|_| "FACTORY_RUNTIME_BROKER_URL required for container recovery")?;
    let token = factory_native::secrets::required("FACTORY_RUNTIME_BROKER_TOKEN")?;
    let broker = factory_native::runtime_broker::RuntimeBrokerClient::new(
        &url,
        token,
        factory_native::runtime_broker::ResourceOwner::Provider,
    )
    .map_err(|error| error.to_string())?;
    broker
        .remove_container(&container)
        .await
        .map_err(|error| format!("provider container removal failed: {error}"))?;
    match broker.container_status(&container).await {
        Ok(status) if status.status == "running" => {
            return Err("provider container survived reconciliation".into());
        }
        Ok(_) => {}
        Err(factory_native::runtime_broker::BrokerError::RefusedCode { status: 404, .. }) => {}
        Err(factory_native::runtime_broker::BrokerError::Refused(message))
            if message.starts_with("HTTP 404 ") || message.starts_with("HTTP 404:") => {}
        Err(error) => {
            return Err(format!(
                "provider container absence could not be confirmed: {error}"
            ));
        }
    }
    if existed {
        let _ = std::fs::remove_dir_all(path);
    }
    Ok("container_removed_verified_absent")
}

async fn unconfined_recovery_receipt(
    directory: &str,
    provider_session_id: &str,
) -> Result<&'static str, String> {
    if provider_session_id.is_empty() {
        return Ok("no_external_session");
    }
    let base_url = validated_loopback_url(
        &env::var("FACTORY_PROVIDER_BASE_URL")
            .map_err(|_| "FACTORY_PROVIDER_BASE_URL required for recovery")?,
        "FACTORY_PROVIDER_BASE_URL",
        &[],
    )
    .map_err(|error| error.to_string())?;
    let password = env::var("FACTORY_PROVIDER_PASSWORD")
        .map_err(|_| "FACTORY_PROVIDER_PASSWORD required for recovery")?;
    if password.len() < 16 {
        return Err("FACTORY_PROVIDER_PASSWORD must be at least 16 bytes".into());
    }
    factory_native::telemetry::register_secret(&password);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|error| error.to_string())?;
    factory_native::runtime::delete_opencode_session(
        &client,
        base_url.as_str(),
        &password,
        directory,
        provider_session_id,
    )
    .await
    .map_err(|error| error.to_string())?;
    Ok("session_delete_verified_absent")
}

fn provider_session_lifetime() -> Result<Duration, Box<dyn std::error::Error>> {
    let seconds = match env::var("FACTORY_PROVIDER_MAX_LIFETIME_SECS") {
        Ok(value) => value
            .parse::<u64>()
            .map_err(|_| "FACTORY_PROVIDER_MAX_LIFETIME_SECS must be an integer")?,
        Err(_) => 3_600,
    };
    if !(1..=3_600).contains(&seconds) {
        return Err("FACTORY_PROVIDER_MAX_LIFETIME_SECS must be between 1 and 3600".into());
    }
    Ok(Duration::from_secs(seconds))
}

fn load_source_context(
    repository: &str,
    base_commit: &str,
    allowed_paths: &[String],
    excluded_paths: &[String],
    objective: &str,
    checks: &[factory_native::lead::SpecCheck],
) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let listing = std::process::Command::new("git")
        .args([
            "-C",
            repository,
            "ls-tree",
            "-r",
            "--name-only",
            base_commit,
        ])
        .output()?;
    if !listing.status.success() {
        return Err("source context Git listing failed".into());
    }
    let candidates: Vec<String> = String::from_utf8_lossy(&listing.stdout)
        .lines()
        .filter(|path| {
            factory_native::lead::is_safe_relative_path(path)
                && factory_native::workspace::path_covered(path, allowed_paths)
                && factory_native::project_policy::path_write_allowed(path, excluded_paths)
                && !is_sensitive_source_path(path)
        })
        .map(str::to_owned)
        .collect();
    let ranked = factory_native::context::rank_repo_paths(
        &candidates,
        objective,
        checks,
        &[],
        candidates.len().max(1),
    );
    let mut files = Vec::new();
    let mut total = 0usize;
    for path in ranked {
        if files.len() >= 16 || total >= 64 * 1024 {
            break;
        }
        let output = std::process::Command::new("git")
            .args(["-C", repository, "show", &format!("{base_commit}:{path}")])
            .output()?;
        if !output.status.success() || output.stdout.len() > 16 * 1024 {
            continue;
        }
        let Ok(content) = String::from_utf8(output.stdout) else {
            continue;
        };
        if is_sensitive_source_content(&content) {
            continue;
        }
        total = total.saturating_add(content.len());
        files.push(json!({"path": path, "content": content}));
    }
    Ok(files)
}

fn is_sensitive_source_content(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    [
        "api_key",
        "apikey",
        "api_token",
        "github_token",
        "gh_token",
        "token=",
        "token:",
        "secret",
        "password",
        "private_key",
        "authorization:",
        "bearer ",
        "-----begin ",
        "access_token",
        "client_secret",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "akia",
        "eyjhbgcio",
        "-----begin rsa private key",
        "-----begin openssh private key",
        "-----begin ec private key",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_sensitive_source_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.split('/').any(|component| {
        matches!(
            component,
            ".git" | ".ssh" | ".aws" | ".kube" | ".docker" | ".gnupg"
        )
    }) {
        return true;
    }
    let base = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    matches!(
        base.as_str(),
        ".env" | ".npmrc" | ".netrc" | "id_rsa" | "id_ed25519" | "credentials"
    ) || base.starts_with(".env.")
        || base.contains("secret")
        || base.contains("credential")
        || base.contains("password")
        || base.ends_with(".pem")
        || base.ends_with(".key")
        || base.ends_with(".p12")
        || base.ends_with(".pfx")
}

enum SandboxHandle {
    Bwrap(ProviderSandbox),
    Container(ContainerProviderSandbox),
}

impl SandboxHandle {
    async fn stop(self) -> Result<(), String> {
        match self {
            Self::Bwrap(sandbox) => sandbox.stop().await.map_err(|error| error.to_string()),
            Self::Container(sandbox) => sandbox.stop().await.map_err(|error| error.to_string()),
        }
    }
}

enum ProviderRuntime {
    Http {
        base_url: String,
        password: String,
        sandbox: Option<SandboxHandle>,
        turn_policy: Option<SharedTurnPolicy>,
    },
    Codex {
        sandbox: ProviderSandbox,
        rpc: JsonRpc<tokio::process::ChildStdout, tokio::process::ChildStdin>,
        turn_policy: Option<SharedTurnPolicy>,
    },
}

struct ProviderRun {
    candidate: factory_native::workspace::CandidateRevision,
    provider_session_id: String,
    turn_id: String,
    usage: ProviderUsage,
    final_source: factory_native::quality::CandidateFinalSource,
    salvage: Option<factory_native::db::CandidateSalvageClaim>,
}

/// The exact Candidate submission plus its durable provenance. The normal
/// provider final path carries `MODEL_FINAL`; only the deterministic stagnation
/// helper carries salvage evidence.
struct FinalizedCandidate {
    candidate: factory_native::workspace::CandidateRevision,
    final_source: factory_native::quality::CandidateFinalSource,
    salvage: Option<factory_native::db::CandidateSalvageClaim>,
}

impl FinalizedCandidate {
    fn model_final(candidate: factory_native::workspace::CandidateRevision) -> Self {
        Self {
            candidate,
            final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
            salvage: None,
        }
    }
}

struct ProviderContext<'a> {
    client: &'a reqwest::Client,
    core: &'a reqwest::Url,
    session_token: &'a str,
    worker_id: &'a str,
    session_record_id: &'a str,
    base_url: &'a str,
    password: &'a str,
    directory: &'a str,
    api_directory: &'a str,
    provider_kind: &'a str,
    provider_session: &'a std::sync::Arc<std::sync::Mutex<Option<String>>>,
    usage_tracker: &'a std::sync::Arc<std::sync::Mutex<ProviderUsage>>,
    turn_policy: Option<&'a SharedTurnPolicy>,
    assignment: &'a Assignment,
    supervisor: &'a Supervisor,
    enforce_check_completion: bool,
    /// Active environment revision, updated in memory after a successful
    /// install_tool without restarting the attempt/lease/session.
    environment_revision: std::sync::Mutex<
        Option<factory_native::planning::environment_revision::EnvironmentRevision>,
    >,
}

fn current_environment_revision(
    context: &ProviderContext<'_>,
) -> Option<factory_native::planning::environment_revision::EnvironmentRevision> {
    context
        .environment_revision
        .lock()
        .ok()
        .and_then(|revision| revision.clone())
        .or_else(|| {
            context
                .assignment
                .environment_execution
                .as_ref()
                .and_then(|execution| execution.revision.clone())
        })
}

/// Per-attempt dependency acquisition state. Acquisition runs at most once,
/// lazily after provider writes and before the first offline check/finalize.
#[derive(Default)]
struct DependencyAcquisitionState {
    attempted: bool,
    receipt: Option<factory_native::dependency_service::DependencyAcquireReceipt>,
}

/// Fixture execution writes a deterministic file, executes it once and returns
/// a candidate without running the provider dependency/check pipeline. A frozen
/// dependency plan therefore cannot be satisfied in this mode; fail closed
/// before workspace allocation or candidate submission.
fn fixture_dependency_blocker(spec: &ActionSpec) -> Option<&'static str> {
    let acquisition_required = spec.dependency_plan.as_ref().is_some_and(|plan| {
        matches!(
            plan.acquisition,
            factory_native::dependencies::DependencyAcquisition::VendorCache
                | factory_native::dependencies::DependencyAcquisition::BrokeredFetch
                | factory_native::dependencies::DependencyAcquisition::Both
                | factory_native::dependencies::DependencyAcquisition::Unsupported
        )
    });
    (spec.dependencies_required || acquisition_required).then_some(
        "FIXTURE execution cannot satisfy a frozen dependency plan; no candidate was created. Use TRUSTED_LOCAL_PROVIDER or remove the dependency plan",
    )
}

fn dependency_acquisition_request(
    action_spec: &ActionSpec,
    _directory: &str,
) -> Result<Option<factory_native::dependency_service::DependencyAcquireRequest>, String> {
    if action_spec.dependencies_required && action_spec.dependency_plan.is_none() {
        return Err(
            "the frozen assignment requires dependency acquisition but no dependency plan was attached"
                .into(),
        );
    }
    let Some(plan) = action_spec.dependency_plan.as_ref() else {
        return Ok(None);
    };
    plan.validate()
        .map_err(|error| format!("frozen dependency plan is invalid: {error}"))?;
    if plan.acquisition == factory_native::dependencies::DependencyAcquisition::Unsupported {
        return Err(
            "the frozen dependency plan contains an unsupported manifest adapter and cannot proceed without explicit dependency evidence"
                .into(),
        );
    }
    if !plan.acquisition.uses_broker() {
        return Ok(None);
    }
    let contract = plan
        .contract
        .as_ref()
        .ok_or_else(|| "brokered dependency plan has no frozen adapter contract".to_string())?;
    let input = plan
        .planning
        .adapter_inputs
        .iter()
        .find(|input| input.adapter == plan.adapter);
    if let Some(input) = input
        && (input.lockfile_path != contract.lockfile_path
            || input.lockfile_sha256 != contract.lockfile_sha256
            || input.vendor_path != contract.vendor_path
            || input.registry != contract.registry)
    {
        return Err("frozen dependency plan adapter input does not match its contract".into());
    }
    Ok(Some(
        factory_native::dependency_service::DependencyAcquireRequest {
            adapter: contract.adapter.clone(),
            workdir: ".".into(),
            lockfile_path: contract.lockfile_path.clone(),
            lockfile_sha256: contract.lockfile_sha256.clone(),
            vendor_path: contract.vendor_path.clone(),
            registry: contract.registry.clone(),
            timeout_secs: 600,
        },
    ))
}

async fn supervisor_acquire_dependencies(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    request: &factory_native::dependency_service::DependencyAcquireRequest,
) -> Result<factory_native::dependency_service::DependencyAcquireReceipt, Box<dyn std::error::Error>>
{
    let digest = request.digest()?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "dependencies",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/dependencies"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(request)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let body = body.chars().take(1_000).collect::<String>();
        return Err(format!("Supervisor dependency acquisition failed: {status}: {body}").into());
    }
    Ok(response.json().await?)
}

async fn ensure_dependencies(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    state: &mut DependencyAcquisitionState,
) -> Result<(), Box<dyn std::error::Error>> {
    if state.attempted {
        return Ok(());
    }
    state.attempted = true;
    let request =
        match dependency_acquisition_request(&context.assignment.action_spec, context.directory) {
            Ok(request) => request,
            Err(error) => {
                return Err(
                    format!("dependency acquisition blocked the candidate: {error}").into(),
                );
            }
        };
    let Some(request) = request else {
        return Ok(());
    };
    let receipt = supervisor_acquire_dependencies(
        context,
        &handle.workspace_id,
        &handle.capability,
        &request,
    )
    .await
    .map_err(|error| format!("dependency acquisition blocked the candidate: {error}"))?;
    let acquisition = context
        .assignment
        .action_spec
        .dependency_plan
        .as_ref()
        .map(|plan| plan.acquisition)
        .unwrap_or(factory_native::dependencies::DependencyAcquisition::NotRequired);
    receipt.evidence().validate(acquisition).map_err(|error| {
        format!("dependency acquisition evidence is invalid; candidate blocked: {error}")
    })?;
    if receipt.lockfile_sha256 != request.lockfile_sha256 {
        return Err(
            "dependency acquisition receipt does not bind the frozen lockfile; candidate blocked"
                .into(),
        );
    }
    if receipt.adapter != request.adapter {
        return Err(
            "dependency acquisition receipt does not bind the frozen adapter; candidate blocked"
                .into(),
        );
    }
    let summary = serde_json::to_string(&receipt)?;
    post_tool_event(
        context,
        "dependency-acquisition",
        "dependencies",
        "RESULT",
        &bounded_tool_text(&summary),
    )
    .await?;
    state.receipt = Some(receipt);
    Ok(())
}

async fn finalize_candidate(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
) -> Result<factory_native::workspace::CandidateRevision, Box<dyn std::error::Error>> {
    ensure_dependencies(context, handle, dependencies).await?;
    supervisor_finalize(context, &handle.workspace_id, &handle.capability).await
}

async fn execute_provider_assignment(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
    assignment: &Assignment,
    supervisor: &Supervisor,
) -> Result<FinalizedCandidate, Box<dyn std::error::Error>> {
    validate_assignment_contract(assignment)?;
    let definitions = assignment_tool_definitions(assignment)
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
    validate_provider_tools(&definitions)
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
    if assignment_has_write_effect(&definitions)
        && !assignment.action_spec.checks.is_empty()
        && !definitions.iter().any(|definition| {
            matches!(
                definition.kind,
                factory_native::tool_registry::ToolKind::RunCommand
            )
        })
    {
        return Err(
            "provider assignment has frozen checks but no run_command permission; refusing a partial candidate"
                .into(),
        );
    }
    let subscription = assignment
        .execution_policy
        .as_ref()
        .and_then(FrozenExecutionPolicy::v3);
    if assignment
        .execution_policy
        .as_ref()
        .and_then(FrozenExecutionPolicy::v2)
        .is_none()
        && subscription.is_none()
    {
        return Err("provider assignment has no Execution Policy V2/V3".into());
    }
    if assignment.delegation_id.is_empty() && subscription.is_none() {
        return Err("provider assignment has no delegation identity".into());
    }
    let configured_kind = env::var("FACTORY_PROVIDER_KIND").unwrap_or_default();
    let sandbox_mode = env::var("FACTORY_PROVIDER_SANDBOX").unwrap_or_default();
    // An explicit deterministic fixture kind is test-only and must not be
    // silently upgraded to a stored live provider profile.
    let fixture_override = configured_kind == FIXTURE_PROVIDER_KIND;
    let provider_profile = if !fixture_override && sandbox_mode == "container" {
        let profile = client
            .get(core.join("worker/provider_profile")?)
            .bearer_auth(session_token)
            .query(&[
                ("provider", assignment.provider.as_str()),
                ("model", assignment.model.as_str()),
                ("worker_id", worker_id),
                ("attempt_id", assignment.lease.attempt_id.as_str()),
                (
                    "generation",
                    assignment.lease.generation.to_string().as_str(),
                ),
            ])
            .send()
            .await?;
        let status = profile.status();
        if !status.is_success() {
            let body = profile.text().await.unwrap_or_default();
            return Err(format!(
                "Factory provider settings refused the route: HTTP {status} {}",
                body.chars().take(512).collect::<String>()
            )
            .into());
        }
        let profile = profile.json::<ProviderProfile>().await?;
        // The container transport is the HTTP OpenAI-compatible adapter.
        validate_provider_profile(&profile, assignment, ProviderAdapter::OpenAiChatCompletions)?;
        Some(profile)
    } else {
        None
    };
    let provider_kind = provider_profile
        .as_ref()
        .map(|profile| profile.kind.clone())
        .unwrap_or_else(|| {
            if configured_kind.is_empty() && sandbox_mode == "bwrap" {
                FIXTURE_PROVIDER_KIND.to_owned()
            } else {
                configured_kind.clone()
            }
        });
    let provider_adapter = ProviderAdapter::from_adapter_id(&provider_kind);
    if provider_adapter.is_none() && provider_kind != FIXTURE_PROVIDER_KIND {
        return Err(format!(
            "provider adapter {provider_kind:?} is not implemented; refusing the assignment"
        )
        .into());
    }
    let provider_root = env::var_os("FACTORY_PROVIDER_SESSION_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("factory-provider-sessions-{}", std::process::id()))
        });
    std::fs::create_dir_all(&provider_root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&provider_root, std::fs::Permissions::from_mode(0o700))?;
    }
    let provider_dir = provider_root.join(Uuid::new_v4().to_string());
    std::fs::create_dir(&provider_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&provider_dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let directory = provider_dir.canonicalize()?.to_string_lossy().to_string();
    let intent_url = core.join("worker/provider_intent")?;
    let intent_result = match client
        .post(intent_url)
        .bearer_auth(session_token)
        .json(&json!({
            "attempt_id": assignment.lease.attempt_id,
            "worker_id": worker_id,
            "generation": assignment.lease.generation,
            "provider": assignment.provider,
            "model": assignment.model,
            "provider_mode": assignment.provider_mode,
            "provider_directory": directory
        }))
        .send()
        .await
    {
        Ok(response) => match response.error_for_status() {
            Ok(response) => response.json().await,
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    let intent: serde_json::Value = match intent_result {
        Ok(intent) => intent,
        Err(error) => {
            return match std::fs::remove_dir_all(&provider_dir) {
                Ok(()) => Err(error.into()),
                Err(cleanup_error) => Err(format!(
                    "{error}; provider directory cleanup pending reconciliation: {cleanup_error}"
                )
                .into()),
            };
        }
    };
    let session_record_id = intent
        .get("session_record_id")
        .and_then(serde_json::Value::as_str)
        .ok_or("Core provider intent returned no record id")?
        .to_owned();

    let turn_policy: SharedTurnPolicy = std::sync::Arc::new(std::sync::Mutex::new(None));
    let provider_session: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let usage_tracker: std::sync::Arc<std::sync::Mutex<ProviderUsage>> =
        std::sync::Arc::new(std::sync::Mutex::new(ProviderUsage::default()));
    if let Some(profile) = &provider_profile {
        factory_native::telemetry::register_secret(&profile.credential);
    }
    let turn_binder = if provider_adapter.is_some() {
        Some(factory_native::provider_egress::TurnBinder::new(
            client.clone(),
            core.clone(),
            session_token.to_owned(),
            session_record_id.clone(),
            worker_id.to_owned(),
            assignment.lease.generation,
            env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1"),
        )?)
    } else {
        None
    };
    let runtime = match start_provider_runtime(
        &provider_dir,
        assignment,
        turn_binder,
        &turn_policy,
        provider_profile,
    )
    .await
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let terminal = ProviderTerminal {
                session_record_id: session_record_id.clone(),
                worker_id: worker_id.into(),
                generation: assignment.lease.generation,
                state: "FAILED".into(),
                provider_session_id: String::new(),
                turn_id: String::new(),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_micros: 0,
                usage_known: false,
                cleanup_receipt: "no_external_session".into(),
                error: error.to_string(),
            };
            let terminal_error = post_provider_terminal(client, core, session_token, &terminal)
                .await
                .err();
            let directory_removed = std::fs::remove_dir_all(&provider_dir).is_ok();
            if let Some(terminal_error) = terminal_error {
                return Err(format!(
                    "{error}; provider terminal pending reconciliation: {terminal_error}"
                )
                .into());
            }
            if !directory_removed {
                return Err(
                    format!("{error}; provider directory cleanup pending reconciliation").into(),
                );
            }
            return Err(error);
        }
    };
    let mut sandbox_clean = true;
    let enforce_check_completion = !fixture_provider_route();
    let confined = matches!(
        &runtime,
        ProviderRuntime::Http {
            sandbox: Some(_),
            ..
        } | ProviderRuntime::Codex { .. }
    );
    let result = match runtime {
        ProviderRuntime::Http {
            base_url,
            password,
            sandbox,
            turn_policy: egress_turn_policy,
        } => {
            let api_directory = if sandbox.is_some() {
                "/session"
            } else {
                directory.as_str()
            };
            let context = ProviderContext {
                client,
                core,
                session_token,
                worker_id,
                session_record_id: &session_record_id,
                base_url: base_url.as_str(),
                password: &password,
                directory: &directory,
                api_directory,
                provider_kind: provider_kind.as_str(),
                provider_session: &provider_session,
                usage_tracker: &usage_tracker,
                turn_policy: egress_turn_policy.as_ref(),
                assignment,
                supervisor,
                enforce_check_completion,
                environment_revision: std::sync::Mutex::new(
                    assignment
                        .environment_execution
                        .as_ref()
                        .and_then(|execution| execution.revision.clone()),
                ),
            };
            let result = if assignment.allowed_tools.is_empty() {
                run_provider_patch(&context).await
            } else {
                run_provider_tool_loop(&context).await
            };
            if let Some(sandbox) = sandbox {
                sandbox_clean = sandbox.stop().await.is_ok();
            }
            result
        }
        ProviderRuntime::Codex {
            sandbox,
            mut rpc,
            turn_policy: egress_turn_policy,
        } => {
            let context = ProviderContext {
                client,
                core,
                session_token,
                worker_id,
                session_record_id: &session_record_id,
                base_url: "",
                password: "",
                directory: &directory,
                api_directory: "/session",
                provider_kind: provider_kind.as_str(),
                provider_session: &provider_session,
                usage_tracker: &usage_tracker,
                turn_policy: egress_turn_policy.as_ref(),
                assignment,
                supervisor,
                enforce_check_completion,
                environment_revision: std::sync::Mutex::new(
                    assignment
                        .environment_execution
                        .as_ref()
                        .and_then(|execution| execution.revision.clone()),
                ),
            };
            let result = run_codex_tool_loop(&context, &mut rpc).await;
            sandbox_clean = sandbox.stop().await.is_ok();
            result
        }
    };
    let provider_session_id = provider_session
        .lock()
        .ok()
        .and_then(|session| session.clone())
        .unwrap_or_default();
    let container_provider = env::var("FACTORY_PROVIDER_SANDBOX").as_deref() == Ok("container");
    let result_succeeded = result.is_ok();
    let cleanup_receipt = if provider_session_id.is_empty() {
        "no_external_session".to_owned()
    } else if container_provider {
        if sandbox_clean {
            "container_removed_verified_absent".to_owned()
        } else {
            "container_cleanup_unconfirmed".to_owned()
        }
    } else if confined {
        factory_native::provider_sandbox::confined_recovery_receipt(
            &directory,
            &provider_session_id,
            provider_root.as_path(),
        )
        .unwrap_or("sandbox_stopped_cleanup_unconfirmed")
        .to_owned()
    } else if result_succeeded {
        "session_delete_verified_absent".to_owned()
    } else {
        "unconfined_cleanup_unconfirmed".to_owned()
    };
    let keep_session = cfg!(debug_assertions)
        && env::var("FACTORY_PROVIDER_KEEP_SESSION").ok().as_deref() == Some("1");
    let directory_removed = if keep_session {
        true
    } else {
        std::fs::remove_dir_all(&provider_dir).is_ok()
    };
    let cleanup_confirmed =
        confirmed_cleanup_receipt(&cleanup_receipt) && directory_removed && sandbox_clean;
    match result {
        Ok(run) => {
            if !cleanup_confirmed {
                return Err(format!(
                    "provider cleanup was not confirmed ({cleanup_receipt}); provider session {session_record_id} remains pending reconciliation"
                )
                .into());
            }
            if !run.usage.known {
                let terminal = ProviderTerminal {
                    session_record_id: session_record_id.clone(),
                    worker_id: worker_id.into(),
                    generation: assignment.lease.generation,
                    state: "FAILED".into(),
                    provider_session_id: run.provider_session_id.clone(),
                    turn_id: run.turn_id.clone(),
                    input_tokens: run.usage.input_tokens,
                    output_tokens: run.usage.output_tokens,
                    total_tokens: run.usage.total_tokens,
                    cost_micros: run.usage.cost_micros,
                    usage_known: run.usage.known,
                    cleanup_receipt: cleanup_receipt.clone(),
                    error: "provider usage was not measurable".into(),
                };
                post_provider_terminal(client, core, session_token, &terminal)
                    .await
                    .map_err(|error| {
                        format!("provider terminal pending reconciliation: {error}")
                    })?;
                return Err(
                    "provider usage was not measurable; refusing an unaccounted candidate".into(),
                );
            }
            let terminal = ProviderTerminal {
                session_record_id: session_record_id.clone(),
                worker_id: worker_id.into(),
                generation: assignment.lease.generation,
                state: "COMPLETED".into(),
                provider_session_id: run.provider_session_id.clone(),
                turn_id: run.turn_id.clone(),
                input_tokens: run.usage.input_tokens,
                output_tokens: run.usage.output_tokens,
                total_tokens: run.usage.total_tokens,
                cost_micros: run.usage.cost_micros,
                usage_known: run.usage.known,
                cleanup_receipt: cleanup_receipt.clone(),
                error: String::new(),
            };
            post_provider_terminal(client, core, session_token, &terminal)
                .await
                .map_err(|error| format!("provider terminal pending reconciliation: {error}"))?;
            Ok(FinalizedCandidate {
                candidate: run.candidate,
                final_source: run.final_source,
                salvage: run.salvage,
            })
        }
        Err(error) => {
            if !cleanup_confirmed {
                return Err(format!(
                    "{error}; provider cleanup was not confirmed ({cleanup_receipt}); provider session {session_record_id} remains pending reconciliation"
                )
                .into());
            }
            let tracked_usage = usage_tracker.lock().map(|usage| *usage).unwrap_or_default();
            let terminal = ProviderTerminal {
                session_record_id: session_record_id.clone(),
                worker_id: worker_id.into(),
                generation: assignment.lease.generation,
                state: "FAILED".into(),
                provider_session_id: provider_session_id.clone(),
                turn_id: String::new(),
                input_tokens: tracked_usage.input_tokens,
                output_tokens: tracked_usage.output_tokens,
                total_tokens: tracked_usage.total_tokens,
                cost_micros: tracked_usage.cost_micros,
                usage_known: tracked_usage.known,
                cleanup_receipt: cleanup_receipt.clone(),
                error: error.to_string(),
            };
            if let Err(terminal_error) =
                post_provider_terminal(client, core, session_token, &terminal).await
            {
                return Err(format!(
                    "{error}; provider terminal pending reconciliation: {terminal_error}"
                )
                .into());
            }
            Err(error)
        }
    }
}

async fn start_provider_runtime(
    session_dir: &std::path::Path,
    assignment: &Assignment,
    turn_binder: Option<factory_native::provider_egress::TurnBinder>,
    turn_policy: &SharedTurnPolicy,
    provider_profile: Option<ProviderProfile>,
) -> Result<ProviderRuntime, Box<dyn std::error::Error>> {
    let provider = assignment.provider.as_str();
    let model = assignment.model.as_str();
    let _policy = assignment
        .execution_policy
        .as_ref()
        .filter(|policy| policy.v2().is_some() || policy.v3().is_some())
        .ok_or("provider runtime requires Execution Policy V2/V3")?;
    // Request count is telemetry and binding, not a per-turn productivity cap.
    let max_requests = 0;
    let mode = env::var("FACTORY_PROVIDER_SANDBOX").unwrap_or_default();
    match mode.as_str() {
        "bwrap" => {
            let binary = env::var("FACTORY_PROVIDER_BINARY")
                .map_err(|_| "FACTORY_PROVIDER_BINARY required for sandboxed provider")?;
            let kind =
                env::var("FACTORY_PROVIDER_KIND").unwrap_or_else(|_| FIXTURE_PROVIDER_KIND.into());
            let fixture = kind == FIXTURE_PROVIDER_KIND;
            let adapter = ProviderAdapter::from_adapter_id(&kind);
            if !fixture && adapter.is_none() {
                return Err(format!("unsupported FACTORY_PROVIDER_KIND {kind:?}").into());
            }
            if let Some(profile) = &provider_profile {
                let profile_adapter =
                    ProviderAdapter::from_adapter_id(&profile.kind).ok_or_else(|| {
                        format!(
                            "Factory provider profile adapter {:?} is not implemented",
                            profile.kind
                        )
                    })?;
                validate_provider_profile(profile, assignment, profile_adapter)?;
                if !fixture && Some(profile_adapter) != adapter {
                    return Err(
                        "Factory provider settings do not match the selected provider transport"
                            .into(),
                    );
                }
            }
            let opencode = adapter == Some(ProviderAdapter::OpenAiChatCompletions);
            let codex = adapter == Some(ProviderAdapter::CodexAppServer);
            let tool_definitions = assignment_tool_definitions(assignment)?;
            let tcp_port = env::var("FACTORY_PROVIDER_TCP_PORT")
                .unwrap_or_else(|_| "18081".into())
                .parse::<u16>()
                .map_err(|_| "FACTORY_PROVIDER_TCP_PORT must be a port number")?;
            if tcp_port == 0 || tcp_port == 18080 {
                return Err(
                    "FACTORY_PROVIDER_TCP_PORT must be a non-zero port other than 18080".into(),
                );
            }
            let args: Vec<String> = if codex {
                vec![
                    "app-server".into(),
                    "--listen".into(),
                    "stdio://".into(),
                    "-c".into(),
                    "model_provider=factory".into(),
                    "-c".into(),
                    "model_providers.factory={name=\"Factory\",base_url=\"http://127.0.0.1:18080/v1\",env_key=\"OPENAI_API_KEY\",wire_api=\"responses\"}".into(),
                    "-c".into(),
                    "approval_policy=never".into(),
                    "-c".into(),
                    "sandbox_mode=read-only".into(),
                    "-c".into(),
                    format!("model={model}"),
                    "-c".into(),
                    "features.shell_tool=false".into(),
                    "-c".into(),
                    "features.unified_exec=false".into(),
                    "-c".into(),
                    "features.unified_exec_tty=false".into(),
                    "-c".into(),
                    "features.view_image=false".into(),
                    "-c".into(),
                    "features.browser_use=false".into(),
                    "-c".into(),
                    "features.in_app_browser=false".into(),
                    "-c".into(),
                    "features.multi_agent=false".into(),
                    "-c".into(),
                    "features.multi_agent_v2=false".into(),
                    "-c".into(),
                    "features.code_mode=false".into(),
                    "-c".into(),
                    "features.code_mode_host=false".into(),
                    "-c".into(),
                    "features.code_mode_only=false".into(),
                    "-c".into(),
                    "features.code_mode_interrupt=false".into(),
                    "-c".into(),
                    "features.code_mode_prewarm=false".into(),
                    "-c".into(),
                    "features.code_mode_buffered_exec=false".into(),
                    "-c".into(),
                    "features.sleep_tool=false".into(),
                    "-c".into(),
                    "features.request_permissions_tool=false".into(),
                    "-c".into(),
                    "features.tool_suggest=false".into(),
                    "-c".into(),
                    "features.goals=false".into(),
                    "-c".into(),
                    "features.default_mode_request_user_input=false".into(),
                    "-c".into(),
                    "features.standalone_web_search=false".into(),
                    "-c".into(),
                    "features.web_search_request=false".into(),
                    "-c".into(),
                    "features.apps=false".into(),
                    "-c".into(),
                    "features.plugins=false".into(),
                    "-c".into(),
                    "web_search=\"disabled\"".into(),
                ]
            } else {
                match env::var("FACTORY_PROVIDER_ARGS") {
                    Ok(value) => serde_json::from_str(&value)
                        .map_err(|_| "FACTORY_PROVIDER_ARGS must be a JSON string array")?,
                    Err(_) if opencode => vec![
                        "serve".into(),
                        "--hostname".into(),
                        "127.0.0.1".into(),
                        "--port".into(),
                        tcp_port.to_string(),
                        "--pure".into(),
                    ],
                    Err(_) => Vec::new(),
                }
            };
            let max_session_bytes = env::var("FACTORY_PROVIDER_SESSION_MAX_BYTES")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(64 * 1024 * 1024);
            let lifetime = provider_session_lifetime()?;
            let (egress, egress_bridge) = match env::var("FACTORY_PROVIDER_UPSTREAM_URL") {
                Ok(upstream) => {
                    let credential =
                        factory_native::secrets::required("FACTORY_PROVIDER_UPSTREAM_TOKEN")?;
                    if credential.len() < 16 {
                        return Err(
                            "FACTORY_PROVIDER_UPSTREAM_TOKEN must be at least 16 bytes".into()
                        );
                    }
                    factory_native::telemetry::register_secret(&credential);
                    let token = env::var("FACTORY_PROVIDER_EGRESS_TOKEN").unwrap_or_else(|_| {
                        format!("{}.{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
                    });
                    let bridge = env::var("FACTORY_PROVIDER_EGRESS_BRIDGE").map_err(
                        |_| "FACTORY_PROVIDER_EGRESS_BRIDGE required for provider egress",
                    )?;
                    let allow_test_upstream =
                        env::var("FACTORY_ALLOW_TEST_UPSTREAM").ok().as_deref() == Some("1");
                    let mut config = factory_native::provider_egress::EgressConfig::new(
                        &upstream,
                        credential,
                        token,
                        allow_test_upstream,
                    )?
                    .with_model(model.to_owned())
                    .with_max_requests(max_requests)
                    .with_turn_policy(turn_policy.clone());
                    if codex {
                        config =
                            config.with_upstream_tools(codex_upstream_tools(&tool_definitions));
                    }
                    if (opencode || codex)
                        && let Some(binder) = turn_binder
                    {
                        config = config.with_turn_binder(binder);
                    }
                    (Some(config), Some(std::path::PathBuf::from(bridge)))
                }
                Err(_) if opencode || codex => {
                    return Err(format!(
                        "provider adapter {kind} requires FACTORY_PROVIDER_UPSTREAM_URL and egress"
                    )
                    .into());
                }
                Err(_) => (None, None),
            };
            let mut sandbox_env = vec![(
                // Generated bytecode is not candidate source. This applies to
                // every provider sandbox so Python projects cannot commit
                // __pycache__/*.pyc under an authorized src/ or tests/ path.
                "PYTHONDONTWRITEBYTECODE".to_owned(),
                "1".to_owned(),
            )];
            let mut provider_bridge = None;
            let mut provider_tcp = None;
            if opencode {
                let egress_config = egress
                    .as_ref()
                    .ok_or("openai-chat-completions provider requires provider egress")?;
                let bridge = match env::var("FACTORY_PROVIDER_BRIDGE") {
                    Ok(value) => std::path::PathBuf::from(value),
                    Err(_) => std::env::current_exe()?
                        .parent()
                        .map(|parent| parent.join("factory-provider-bridge"))
                        .ok_or("cannot locate factory-provider-bridge")?,
                };
                if !bridge.is_absolute() || !bridge.is_file() {
                    return Err(format!(
                        "factory-provider-bridge is not an absolute file: {}",
                        bridge.display()
                    )
                    .into());
                }
                let context_limit = env::var("FACTORY_PROVIDER_MODEL_CONTEXT")
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| *value > 0)
                    .unwrap_or(128_000);
                let output_limit = env::var("FACTORY_PROVIDER_MODEL_OUTPUT")
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| *value > 0)
                    .unwrap_or(8_192);
                let config = opencode_sandbox_config(
                    provider,
                    model,
                    egress_config.token(),
                    context_limit,
                    output_limit,
                );
                sandbox_env.push((
                    "OPENCODE_CONFIG_CONTENT".into(),
                    serde_json::to_string(&config)?,
                ));
                provider_bridge = Some(bridge);
                provider_tcp = Some(format!("127.0.0.1:{tcp_port}"));
            }
            let mut transport = SandboxTransport::HttpSocket;
            if codex {
                transport = SandboxTransport::Stdio;
                let codex_home = session_dir.join(".codex");
                std::fs::create_dir_all(&codex_home)?;
                let git_init = std::process::Command::new("git")
                    .args(["init", "--quiet"])
                    .arg(session_dir)
                    .status()?;
                if !git_init.success() {
                    return Err("failed to initialize the Codex session repository".into());
                }
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(session_dir)
                    .args(["config", "user.name", "Software Factory"])
                    .status()?;
                std::process::Command::new("git")
                    .arg("-C")
                    .arg(session_dir)
                    .args(["config", "user.email", "factory@localhost.invalid"])
                    .status()?;
                let empty_commit = std::process::Command::new("git")
                    .arg("-C")
                    .arg(session_dir)
                    .args([
                        "commit",
                        "--allow-empty",
                        "--quiet",
                        "-m",
                        "factory provider session",
                    ])
                    .status()?;
                if !empty_commit.success() {
                    return Err("failed to initialize the Codex session commit".into());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&codex_home, std::fs::Permissions::from_mode(0o700))?;
                }
                sandbox_env.push(("CODEX_HOME".into(), "/session/.codex".into()));
            }
            if env::var("FACTORY_FIXTURE_CODEX_GATEWAY").ok().as_deref() == Some("1") {
                sandbox_env.push(("FACTORY_FIXTURE_CODEX_GATEWAY".into(), "1".into()));
            }
            if env::var("FACTORY_FIXTURE_PROVIDER_USE_EGRESS")
                .ok()
                .as_deref()
                == Some("1")
            {
                sandbox_env.push(("FACTORY_FIXTURE_PROVIDER_USE_EGRESS".into(), "1".into()));
                sandbox_env.push(("FACTORY_FIXTURE_PROVIDER_MODEL".into(), model.to_owned()));
            }
            let mut sandbox = ProviderSandbox::start(ProviderSandboxConfig {
                binary: std::path::PathBuf::from(binary),
                session_dir: session_dir.to_path_buf(),
                args,
                ready_timeout: Duration::from_secs(30),
                max_session_bytes,
                max_lifetime: lifetime,
                bridge_timeout: lifetime,
                address_space_bytes: env::var("FACTORY_PROVIDER_MEMORY_LIMIT_BYTES")
                    .ok()
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(if opencode {
                        16 * 1024 * 1024 * 1024
                    } else {
                        4 * 1024 * 1024 * 1024
                    }),
                egress,
                egress_bridge,
                provider_bridge,
                provider_tcp,
                env: sandbox_env,
                transport,
                ..Default::default()
            })
            .await?;
            if opencode {
                wait_for_opencode_health(
                    sandbox.base_url(),
                    sandbox.password(),
                    Duration::from_secs(30),
                )
                .await?;
            }
            if codex {
                let (stdin, stdout) = sandbox.take_stdio()?;
                let rpc = JsonRpc::new(stdout, stdin);
                return Ok(ProviderRuntime::Codex {
                    sandbox,
                    rpc,
                    turn_policy: Some(turn_policy.clone()),
                });
            }
            Ok(ProviderRuntime::Http {
                base_url: sandbox.base_url().to_owned(),
                password: sandbox.password().to_owned(),
                sandbox: Some(SandboxHandle::Bwrap(sandbox)),
                turn_policy: Some(turn_policy.clone()),
            })
        }
        "container" => {
            let kind = provider_profile
                .as_ref()
                .map(|profile| profile.kind.clone())
                .unwrap_or_else(|| {
                    env::var("FACTORY_PROVIDER_KIND")
                        .unwrap_or_else(|_| FIXTURE_PROVIDER_KIND.into())
                });
            let fixture = kind == FIXTURE_PROVIDER_KIND;
            let adapter = ProviderAdapter::from_adapter_id(&kind);
            if !fixture && adapter.is_none() {
                return Err(format!(
                    "container provider runtime does not support adapter {kind:?}"
                )
                .into());
            }
            let (egress, env) = if fixture {
                let mut env = vec![
                    (
                        "FACTORY_PROVIDER_KIND".into(),
                        FIXTURE_PROVIDER_KIND.to_owned(),
                    ),
                    ("FACTORY_PROVIDER_MODEL".into(), model.to_owned()),
                    ("FACTORY_FIXTURE_PROVIDER_DIR".into(), "/session".into()),
                    ("HOME".into(), "/tmp".into()),
                    ("TMPDIR".into(), "/tmp".into()),
                    ("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into()),
                ];
                for key in [
                    "FACTORY_FIXTURE_FILE",
                    "FACTORY_FIXTURE_CONTENT",
                    "FACTORY_FIXTURE_PROVIDER_MODEL",
                    "FACTORY_FIXTURE_PROVIDER_USE_EGRESS",
                ] {
                    if let Ok(value) = env::var(key) {
                        env.push((key.to_owned(), value));
                    }
                }
                (None, env)
            } else {
                let adapter = adapter.expect("validated implemented adapter");
                if adapter != ProviderAdapter::OpenAiChatCompletions {
                    return Err(format!(
                        "container provider transport does not implement adapter {}",
                        adapter.adapter_id()
                    )
                    .into());
                }
                let profile = provider_profile.as_ref().ok_or(
                    "Factory provider settings are required for the container provider route",
                )?;
                validate_provider_profile(profile, assignment, adapter)?;
                let upstream = profile.base_url.clone();
                let credential = profile.credential.clone();
                if credential.len() < 16 {
                    return Err("provider credential is too short".into());
                }
                factory_native::telemetry::register_secret(&credential);
                let token = env::var("FACTORY_PROVIDER_EGRESS_TOKEN").unwrap_or_else(|_| {
                    format!("{}.{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
                });
                let allow_test_upstream =
                    env::var("FACTORY_ALLOW_TEST_UPSTREAM").ok().as_deref() == Some("1");
                let mut egress =
                    EgressConfig::new(&upstream, credential, token.clone(), allow_test_upstream)?
                        .with_model(model.to_owned())
                        .with_max_requests(max_requests)
                        .with_turn_policy(turn_policy.clone());
                if let Some(binder) = turn_binder {
                    egress = egress.with_turn_binder(binder);
                }
                let context_limit = env::var("FACTORY_PROVIDER_MODEL_CONTEXT")
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| *value > 0)
                    .unwrap_or(128_000);
                let output_limit = env::var("FACTORY_PROVIDER_MODEL_OUTPUT")
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| *value > 0)
                    .unwrap_or(8_192);
                let opencode_config = opencode_sandbox_config(
                    provider,
                    model,
                    egress.token(),
                    context_limit,
                    output_limit,
                );
                let env = vec![
                    ("OPENAI_API_KEY".into(), egress.token().to_owned()),
                    (
                        "OPENCODE_CONFIG_CONTENT".into(),
                        serde_json::to_string(&opencode_config)?,
                    ),
                    (
                        "FACTORY_PROVIDER_KIND".into(),
                        adapter.adapter_id().to_owned(),
                    ),
                    ("FACTORY_PROVIDER_MODEL".into(), model.to_owned()),
                    ("HOME".into(), "/tmp".into()),
                    ("TMPDIR".into(), "/tmp".into()),
                    ("PATH".into(), "/usr/local/bin:/usr/bin:/bin".into()),
                ];
                (Some(egress), env)
            };
            let lifetime = provider_session_lifetime()?;
            let sandbox = ContainerProviderSandbox::start(ContainerSandboxConfig {
                session_dir: session_dir.to_path_buf(),
                broker_base: env::var("FACTORY_RUNTIME_BROKER_URL")
                    .map_err(|_| "FACTORY_RUNTIME_BROKER_URL required for container provider")?,
                broker_token: factory_native::secrets::required("FACTORY_RUNTIME_BROKER_TOKEN")?,
                max_lifetime: lifetime,
                ready_timeout: Duration::from_secs(30),
                bridge_timeout: lifetime,
                max_connections: 16,
                env,
                egress,
            })
            .await?;
            if let Err(error) = wait_for_opencode_health(
                sandbox.base_url(),
                sandbox.password(),
                Duration::from_secs(30),
            )
            .await
            {
                return match sandbox.stop().await {
                    Ok(()) => Err(error),
                    Err(stop_error) => Err(format!(
                        "{error}; provider container cleanup pending reconciliation: {stop_error}"
                    )
                    .into()),
                };
            }
            Ok(ProviderRuntime::Http {
                base_url: sandbox.base_url().to_owned(),
                password: sandbox.password().to_owned(),
                sandbox: Some(SandboxHandle::Container(sandbox)),
                turn_policy: Some(turn_policy.clone()),
            })
        }
        "unconfined" => {
            if env::var("FACTORY_ALLOW_UNCONFINED_PROVIDER")
                .ok()
                .as_deref()
                != Some("1")
            {
                return Err(
                    "unconfined provider requires explicit FACTORY_ALLOW_UNCONFINED_PROVIDER=1"
                        .into(),
                );
            }
            let base_url = validated_loopback_url(
                &env::var("FACTORY_PROVIDER_BASE_URL")
                    .map_err(|_| "FACTORY_PROVIDER_BASE_URL required for unconfined provider")?,
                "FACTORY_PROVIDER_BASE_URL",
                &[],
            )?;
            let password = env::var("FACTORY_PROVIDER_PASSWORD")
                .map_err(|_| "FACTORY_PROVIDER_PASSWORD required for unconfined provider")?;
            if password.len() < 16 {
                return Err("FACTORY_PROVIDER_PASSWORD must be at least 16 bytes".into());
            }
            factory_native::telemetry::register_secret(&password);
            Ok(ProviderRuntime::Http {
                base_url: base_url.to_string(),
                password,
                sandbox: None,
                turn_policy: None,
            })
        }
        _ => Err("provider sandbox is not configured; refusing an unconfined provider".into()),
    }
}

fn assignment_tool_definitions(
    assignment: &Assignment,
) -> Result<Vec<factory_native::tool_registry::ToolDefinition>, String> {
    let mut seen = std::collections::BTreeSet::new();
    for tool in &assignment.allowed_tools {
        if tool.is_empty() || !seen.insert(tool.as_str()) {
            return Err("provider assignment has a duplicate or empty tool permission".into());
        }
    }
    let definitions = if assignment.tool_definitions.is_empty() {
        assignment
            .allowed_tools
            .iter()
            .map(|tool| {
                factory_native::tool_registry::builtin_definition(tool)
                    .ok_or_else(|| format!("provider assignment has an unknown tool {tool}"))
            })
            .collect::<Result<Vec<_>, _>>()?
    } else {
        assignment.tool_definitions.clone()
    };
    validate_provider_tools(&definitions)?;
    let mut by_id = std::collections::BTreeMap::new();
    for definition in definitions {
        if !seen.contains(definition.id.as_str()) {
            return Err(format!(
                "provider tool definition {} is not authorized",
                definition.id
            ));
        }
        if by_id.insert(definition.id.clone(), definition).is_some() {
            return Err("provider assignment has a duplicate tool definition".into());
        }
    }
    let mut ordered = Vec::with_capacity(assignment.allowed_tools.len());
    for tool in &assignment.allowed_tools {
        ordered.push(
            by_id
                .remove(tool)
                .ok_or_else(|| format!("provider tool {tool} has no frozen definition"))?,
        );
    }
    Ok(ordered)
}

fn validate_provider_tools(
    definitions: &[factory_native::tool_registry::ToolDefinition],
) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for definition in definitions {
        definition.validate().map_err(|reason| {
            format!(
                "provider assignment tool {} is invalid: {reason}",
                definition.id
            )
        })?;
        if !definition.enabled {
            return Err(format!("provider tool {} is disabled", definition.id));
        }
        if !definition.kind.is_local_worker_tool() {
            return Err(format!(
                "provider tool {} is not a local Worker tool",
                definition.id
            ));
        }
        if !seen.insert(definition.id.as_str()) {
            return Err(format!(
                "provider assignment has a duplicate tool {}",
                definition.id
            ));
        }
    }
    Ok(())
}

fn assignment_has_write_effect(
    definitions: &[factory_native::tool_registry::ToolDefinition],
) -> bool {
    definitions
        .iter()
        .any(|definition| definition.is_write_effect())
}

fn opencode_first_action_instruction(
    definitions: &[factory_native::tool_registry::ToolDefinition],
) -> String {
    let has_write = assignment_has_write_effect(definitions);
    let has_gateway = definitions.iter().any(|definition| {
        matches!(
            definition.kind,
            factory_native::tool_registry::ToolKind::GatewayCall
        )
    });
    let has_read = definitions.iter().any(|definition| {
        matches!(
            definition.kind,
            factory_native::tool_registry::ToolKind::ReadFile
                | factory_native::tool_registry::ToolKind::ListDir
                | factory_native::tool_registry::ToolKind::Grep
        )
    });
    if has_write && has_gateway {
        "Your FIRST response MUST be exactly one tool_request JSON object: use an authorized write/patch/delete/rename tool to change an authorized file, or gateway_call to inspect authorized MCP context. Read/list/grep tools may be used for inspection. Do not return a final response and do not describe intended work before at least one authorized file change has been applied.".into()
    } else if has_write {
        "Your FIRST response MUST be exactly one tool_request JSON object using an authorized write/patch/delete/rename tool. Read/list/grep tools may be used for inspection. Do not return a final response and do not describe intended work before at least one authorized file change has been applied.".into()
    } else if has_read || has_gateway {
        "This is a read-only assignment. Use only the authorized read/list/grep or gateway tools as needed to inspect the repository, then return final when your analysis is complete. No file change is required.".into()
    } else {
        "Use only the authorized tools and stay within the frozen scope.".into()
    }
}

#[allow(dead_code)]
fn tool_example_for(definition: &factory_native::tool_registry::ToolDefinition) -> String {
    use factory_native::tool_registry::ToolKind;
    let id = &definition.id;
    match definition.kind {
        ToolKind::ReadFile | ToolKind::ListDir | ToolKind::DeleteFile => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"path\":\"relative/path\"}}"
        ),
        ToolKind::Grep => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"path\":\"relative/path\",\"query\":\"text\"}}"
        ),
        ToolKind::WriteFile => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"path\":\"relative/path\",\"content\":\"...full file...\"}}"
        ),
        ToolKind::PatchFile => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"path\":\"relative/path\",\"edits\":[{{\"old_text\":\"exact unique text\",\"new_text\":\"replacement\"}}]}}"
        ),
        ToolKind::RenameFile => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"from\":\"relative/old\",\"to\":\"relative/new\"}}"
        ),
        ToolKind::RunCommand => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"argv\":[\"program\",\"arg\"],\"timeout_secs\":30}}"
        ),
        ToolKind::InstallTool => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"arguments\":{{\"package\":\"ripgrep\",\"version\":\"14.1\",\"reason\":\"search files\"}}}}"
        ),
        ToolKind::GatewayCall => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"{id}\",\"arguments\":{{\"tool\":\"<id>\",\"arguments\":<JSON object>}}}}"
        ),
        ToolKind::McpTool => format!(
            "{{\"type\":\"tool_request\",\"call_id\":\"unique\",\"tool\":\"gateway_call\",\"arguments\":{{\"tool\":\"{id}\",\"arguments\":<JSON object>}}}}"
        ),
    }
}

#[allow(dead_code)]
fn tool_prompt_instructions(
    definitions: &[factory_native::tool_registry::ToolDefinition],
) -> Result<String, String> {
    let mut instructions = String::new();
    for definition in definitions {
        instructions.push_str(&format!(
            "\n- {} ({}): {} Example: {}",
            definition.id,
            definition.kind.as_str(),
            definition.description,
            tool_example_for(definition)
        ));
    }
    Ok(instructions)
}

fn gateway_prompt_instruction(assignment: &Assignment) -> String {
    if !assignment
        .allowed_tools
        .iter()
        .any(|tool| tool == "gateway_call")
        || assignment.gateway_tools.is_empty()
    {
        return String::new();
    }
    let available = assignment
        .gateway_tools
        .iter()
        .map(|tool| (tool.id.clone(), tool.read_only, tool.hint.clone()))
        .collect::<Vec<_>>();
    factory_native::worker_protocol::gateway_instruction(&available)
}

fn provider_allowed_tools(assignment: &Assignment) -> Vec<String> {
    assignment
        .allowed_tools
        .iter()
        .filter(|tool| tool.as_str() != "gateway_call" || !assignment.gateway_tools.is_empty())
        .cloned()
        .collect()
}

fn validate_assignment_contract(assignment: &Assignment) -> Result<(), Box<dyn std::error::Error>> {
    factory_native::worker_protocol::verify_worker_bundle(&assignment.prompt_bundle)?;
    factory_native::worker_protocol::validate_worker_skills(
        &assignment.skills,
        &assignment.prompt_bundle,
    )?;
    Ok(())
}

fn operational_context(
    assignment: &Assignment,
    provider_tools: &[String],
    source_context: &[serde_json::Value],
) -> serde_json::Value {
    json!({
        "role": assignment.prompt_bundle.role,
        "action": assignment.prompt_bundle.action,
        "objective": assignment.action_spec.objective,
        "baseCommit": assignment.action_spec.base_commit,
        "allowedPaths": assignment.action_spec.allowed_paths,
        "excludedPaths": assignment.action_spec.excluded_paths,
        "frozenChecks": assignment
            .action_spec
            .checks
            .iter()
            .map(|check| json!({
                "id": check.id,
                "description": check.description,
                "command": check.command,
                "expectExit": check.expect_exit,
                "timeoutSecs": check.timeout_secs,
            }))
            .collect::<Vec<_>>(),
        "requestedTools": provider_tools,
        "gatewayTools": assignment
            .gateway_tools
            .iter()
            .map(|tool| json!({
                "id": tool.id,
                "server": tool.server,
                "readOnly": tool.read_only,
                "hint": tool.hint,
            }))
            .collect::<Vec<_>>(),
        "advisorySkills": assignment
            .skills
            .iter()
            .map(|skill| json!({
                "skillId": skill.skill_id,
                "revisionId": skill.revision_id,
                "name": skill.name,
                "contentSha256": skill.content_sha256,
                "advisory": true,
            }))
            .collect::<Vec<_>>(),
        "sourceContext": source_context,
    })
}

fn opencode_disabled_tools() -> serde_json::Value {
    json!({
        "bash": false,
        "edit": false,
        "write": false,
        "patch": false,
        "multiedit": false,
        "read": false,
        "grep": false,
        "glob": false,
        "list": false,
        "lsp": false,
        "question": false,
        "skill": false,
        "task": false,
        "todowrite": false,
        "todoread": false,
        "webfetch": false
    })
}

fn opencode_sandbox_config(
    provider: &str,
    model: &str,
    egress_token: &str,
    context_limit: u64,
    output_limit: u64,
) -> serde_json::Value {
    json!({
        "$schema": "https://opencode.ai/config.json",
        "provider": {
            provider: {
                "npm": "@ai-sdk/openai-compatible",
                "name": format!("Factory {provider}"),
                "options": {
                    "baseURL": "http://127.0.0.1:18080/v1",
                    "apiKey": egress_token
                },
                "models": {
                    model: {
                        "name": model,
                        "limit": {
                            "context": context_limit,
                            "output": output_limit
                        }
                    }
                }
            }
        },
        "model": format!("{provider}/{model}"),
        "autoupdate": false,
        "share": "disabled",
        "instructions": [],
        "agent": {"plan": {"tools": opencode_disabled_tools()}}
    })
}

async fn wait_for_opencode_health(
    base_url: &str,
    password: &str,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let http = factory_native::runtime::opencode_http_client(Duration::from_secs(10))?;
        let response = http
            .get(format!("{base_url}/global/health"))
            .basic_auth("opencode", Some(password))
            .send()
            .await;
        if let Ok(response) = response
            && response.status().is_success()
        {
            let value: serde_json::Value = response.json().await?;
            if value.get("healthy").and_then(serde_json::Value::as_bool) == Some(true) {
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("OpenCode provider did not become healthy inside the sandbox".into());
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeartbeatFailureAction {
    Retry,
    Stop,
}

fn heartbeat_failure_action(status: u16) -> HeartbeatFailureAction {
    if matches!(status, 401 | 403) {
        HeartbeatFailureAction::Stop
    } else {
        HeartbeatFailureAction::Retry
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OperationLimitsError {
    MissingPolicy,
    UnsupportedPolicy,
}

impl std::fmt::Display for OperationLimitsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingPolicy => {
                formatter.write_str("provider assignment has no Execution Policy")
            }
            Self::UnsupportedPolicy => {
                formatter.write_str("provider assignment has no Execution Policy V2/V3")
            }
        }
    }
}

impl std::error::Error for OperationLimitsError {}

fn operation_limits(
    context: &ProviderContext<'_>,
) -> Result<OperationLimits, OperationLimitsError> {
    let policy = context
        .assignment
        .execution_policy
        .as_ref()
        .ok_or(OperationLimitsError::MissingPolicy)?;
    if let Some(v2) = policy.v2() {
        return Ok(v2.operations);
    }
    if let Some(v3) = policy.v3() {
        return Ok(v3.operations);
    }
    Err(OperationLimitsError::UnsupportedPolicy)
}

/// Typed Worker outcome when deterministic progress supervision stops an
/// Implementer. This is a diagnosis/escalation request to Core, not a new cap:
/// Core may authorize a replan, a new observation, or a linked V2 request.
#[derive(Debug)]
struct WorkerProgressHalt {
    decision: ContinuationDecision,
    work_item_id: String,
    stagnant_checkpoints: u32,
    unsuccessful_replans: u32,
}

impl std::fmt::Display for WorkerProgressHalt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "IMPLEMENTER_PROGRESS_{:?}: work item {} has {} stagnant checkpoint(s) and {} unsuccessful replan(s); Core diagnosis is required",
            self.decision, self.work_item_id, self.stagnant_checkpoints, self.unsuccessful_replans
        )
    }
}

impl std::error::Error for WorkerProgressHalt {}

/// Worker-side evidence collection for one Implementer session.
///
/// The Supervisor is authoritative in Core. The Worker derives only durable
/// observations (workspace writes and frozen-check outcomes) and submits them
/// with the stable Campaign/work-item identity; restart and repair attempts
/// therefore reuse the same progress counters.
struct TurnProgress {
    campaign_id: String,
    work_item_id: String,
    attempt_id: String,
    /// Attempt/run-scoped prefix keeps checkpoint/operation ids unique across
    /// repair attempts and Worker restarts while progress counters remain
    /// work-item scoped.
    operation_prefix: String,
    run_identity: String,
    turn: u64,
    final_nudges: u64,
    sequence: u64,
    evidence: Vec<ProgressEvidence>,
    last_content: std::collections::BTreeMap<String, String>,
    last_check: std::collections::BTreeMap<String, String>,
    check_outcomes: std::collections::BTreeMap<String, String>,
}

impl TurnProgress {
    fn new(context: &ProviderContext<'_>) -> Self {
        Self::from_identity(
            context.assignment.campaign_id.clone(),
            context.assignment.work_item_id.clone(),
            context.assignment.lease.attempt_id.clone(),
            context.assignment.lease.generation,
            Uuid::new_v4().simple().to_string(),
            context.assignment.progress_last_sequence,
        )
    }

    fn from_identity(
        campaign_id: String,
        work_item_id: String,
        attempt_id: String,
        generation: i64,
        run_id: String,
        initial_sequence: u64,
    ) -> Self {
        let run_identity = format!("{attempt_id}-g{generation}-{run_id}");
        let operation_prefix = format!("{work_item_id}/{run_identity}");
        Self {
            campaign_id,
            work_item_id,
            attempt_id,
            operation_prefix,
            run_identity,
            turn: 0,
            final_nudges: 0,
            sequence: initial_sequence,
            evidence: Vec::new(),
            last_content: std::collections::BTreeMap::new(),
            last_check: std::collections::BTreeMap::new(),
            check_outcomes: std::collections::BTreeMap::new(),
        }
    }

    fn begin_turn(&mut self) {
        self.turn += 1;
    }

    /// A deterministic final-specific nudge is proof that the Worker asked the
    /// model to finish before Core diagnosed stagnation. Salvage requires at
    /// least one; unrelated structured-output repair prompts do not count.
    fn observe_final_nudge(&mut self) {
        self.final_nudges = self.final_nudges.saturating_add(1);
    }

    fn next_sequence(&mut self) -> u64 {
        // Epoch microseconds plus a durable seed from Core's last accepted
        // sequence: later runs and restarts cannot fall below prior evidence.
        let now = u64::try_from(Utc::now().timestamp_micros()).unwrap_or(0);
        self.sequence = if now > self.sequence {
            now
        } else {
            self.sequence.saturating_add(1)
        };
        self.sequence
    }

    fn observe_write(&mut self, path: &str, content: &str) {
        let artifact = sha256_hex(content.as_bytes());
        self.observe_write_artifact(path, artifact);
    }

    fn observe_write_artifact(&mut self, path: &str, artifact: String) {
        let baseline = self
            .last_content
            .get(path)
            .cloned()
            .unwrap_or_else(|| sha256_hex(b""));
        self.last_content.insert(path.to_owned(), artifact.clone());
        let sequence = self.next_sequence();
        self.evidence.push(ProgressEvidence {
            evidence_id: format!("{}-write-{sequence}", self.run_identity),
            campaign_id: self.campaign_id.clone(),
            work_item_id: self.work_item_id.clone(),
            attempt_id: self.attempt_id.clone(),
            kind: ProgressKind::CandidateChanged,
            artifact_ref: path.to_owned(),
            artifact_sha256: artifact,
            baseline_ref: baseline,
            observed_sequence: sequence,
            execution_receipt_id: String::new(),
        });
    }

    fn content_unchanged(&self, path: &str, content: &str) -> bool {
        self.last_content
            .get(path)
            .is_some_and(|sha| sha == &sha256_hex(content.as_bytes()))
    }

    fn candidate_digest(&self) -> String {
        let mut parts = Vec::with_capacity(self.last_content.len());
        for (path, sha) in &self.last_content {
            parts.push(format!("{path}:{sha}"));
        }
        sha256_hex(parts.join("\n").as_bytes())
    }

    /// Record every fresh check result from the immutable Core execution
    /// receipt. A first-time PASS is verified progress: greenfield acceptance
    /// checks often start from "not yet executed" rather than an earlier FAIL.
    /// An unchanged repeat of the same suite and result is not new progress.
    /// The receipt binds the exact suite, candidate and result digest; the
    /// Worker cannot relabel a check by choosing its own identity.
    fn observe_check(&mut self, receipt: &ExecutionCheckReceiptRecord) {
        self.check_outcomes
            .insert(receipt.suite.clone(), receipt.outcome.clone());
        if self.last_check.get(&receipt.suite) == Some(&receipt.result_sha256) {
            return;
        }
        self.last_check
            .insert(receipt.suite.clone(), receipt.result_sha256.clone());
        let sequence = self.next_sequence();
        self.evidence.push(ProgressEvidence {
            evidence_id: format!("{}-check-{sequence}", self.run_identity),
            campaign_id: self.campaign_id.clone(),
            work_item_id: self.work_item_id.clone(),
            attempt_id: self.attempt_id.clone(),
            kind: ProgressKind::TestsImproved,
            artifact_ref: format!(
                "suite:{}|{}|{}",
                receipt.suite, receipt.outcome, receipt.call_id
            ),
            artifact_sha256: receipt.result_sha256.clone(),
            baseline_ref: receipt.suite.clone(),
            observed_sequence: sequence,
            execution_receipt_id: receipt.receipt_id.clone(),
        });
    }

    /// Build the checkpoint for the completed turn. The evidence is cleared so
    /// each terminal operation is submitted exactly once.
    fn checkpoint_request(&mut self) -> Option<ProgressCheckpointRequest> {
        if self.turn == 0 {
            return None;
        }
        let checkpoint_id = format!("{}-turn-{}", self.operation_prefix, self.turn);
        let operation_id = checkpoint_id.clone();
        let outcome = serde_json::json!({
            "workItemId": self.work_item_id,
            "operation": self.operation_prefix,
            "turn": self.turn,
            "evidence": self.evidence.iter().map(|item| item.evidence_id.clone()).collect::<Vec<_>>(),
        });
        let outcome_sha256 = sha256_hex(serde_json::to_string(&outcome).ok()?.as_bytes());
        let checkpoint = ProgressCheckpoint {
            checkpoint_id,
            work_item_id: self.work_item_id.clone(),
            operation_id,
            evidence_ids: self
                .evidence
                .iter()
                .map(|item| item.evidence_id.clone())
                .collect(),
            outcome_sha256,
        };
        let request = ProgressCheckpointRequest {
            campaign_id: self.campaign_id.clone(),
            work_item_id: self.work_item_id.clone(),
            checkpoint,
            evidence: self.evidence.clone(),
            gate: None,
        };
        self.evidence.clear();
        Some(request)
    }
}

#[derive(Debug)]
struct ProgressTransportError {
    detail: String,
}

impl std::fmt::Display for ProgressTransportError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "PROGRESS_TRANSPORT_FAILURE: {}", self.detail)
    }
}

impl std::error::Error for ProgressTransportError {}

impl WorkerProgressHalt {
    fn from_response(
        work_item_id: &str,
        response: &factory_native::progress::ProgressCheckpointResponse,
    ) -> Option<Self> {
        match response.decision {
            ContinuationDecision::Diagnose
            | ContinuationDecision::Escalate
            | ContinuationDecision::Pause
            | ContinuationDecision::AwaitAuthorization
            | ContinuationDecision::AwaitReconciliation
            | ContinuationDecision::Cancel => Some(Self {
                decision: response.decision,
                work_item_id: work_item_id.to_owned(),
                stagnant_checkpoints: response.stagnant_checkpoints,
                unsuccessful_replans: response.unsuccessful_replans,
            }),
            ContinuationDecision::Continue
            | ContinuationDecision::Replan
            | ContinuationDecision::Complete => None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn submit_progress_checkpoint(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
    assignment: &Assignment,
    request: &factory_native::progress::ProgressCheckpointRequest,
) -> Result<factory_native::progress::ProgressCheckpointResponse, ProgressTransportError> {
    let response = client
        .post(
            core.join("worker/progress_checkpoint")
                .map_err(|error| ProgressTransportError {
                    detail: format!("progress endpoint URL: {error}"),
                })?,
        )
        .bearer_auth(session_token)
        .json(&serde_json::json!({
            "attempt_id": assignment.lease.attempt_id,
            "worker_id": worker_id,
            "generation": assignment.lease.generation,
            "campaign_id": assignment.campaign_id,
            "work_item_id": assignment.work_item_id,
            "checkpoint": request.checkpoint,
            "evidence": request.evidence,
            "gate": request.gate,
        }))
        .send()
        .await
        .map_err(|error| ProgressTransportError {
            detail: format!("progress checkpoint request failed: {error}"),
        })?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(ProgressTransportError {
            detail: format!(
                "Core refused progress checkpoint: HTTP {status} {}",
                body.chars().take(512).collect::<String>()
            ),
        });
    }
    response
        .json::<factory_native::progress::ProgressCheckpointResponse>()
        .await
        .map_err(|error| ProgressTransportError {
            detail: format!("progress checkpoint response: {error}"),
        })
}

async fn persist_progress_checkpoint(
    context: &ProviderContext<'_>,
    request: Option<ProgressCheckpointRequest>,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(request) = request {
        let _ = submit_progress_checkpoint(
            context.client,
            context.core,
            context.session_token,
            context.worker_id,
            context.assignment,
            &request,
        )
        .await?;
    }
    Ok(())
}

/// Persist the final terminal operation before the candidate is reported. The
/// Quality Gate remains independent; an open progress hold blocks the next
/// attempt, not the gate for this candidate.
async fn persist_final_progress_checkpoint(
    context: &ProviderContext<'_>,
    progress: &mut TurnProgress,
) -> Result<(), Box<dyn std::error::Error>> {
    persist_progress_checkpoint(context, progress.checkpoint_request()).await
}

enum ProviderSessionCleanup<'a> {
    OpenCode {
        http: &'a reqwest::Client,
        base_url: &'a str,
        password: &'a str,
        api_directory: &'a str,
        session_id: &'a str,
    },
    Codex {
        rpc: &'a mut JsonRpc<tokio::process::ChildStdout, tokio::process::ChildStdin>,
        thread_id: &'a str,
    },
}

impl ProviderSessionCleanup<'_> {
    async fn close(self) -> Result<(), Box<dyn std::error::Error>> {
        match self {
            Self::OpenCode {
                http,
                base_url,
                password,
                api_directory,
                session_id,
            } => {
                factory_native::runtime::delete_opencode_session(
                    http,
                    base_url,
                    password,
                    api_directory,
                    session_id,
                )
                .await?;
            }
            Self::Codex { rpc, thread_id } => {
                let _ = tokio::time::timeout(Duration::from_secs(5), rpc.archive_thread(thread_id))
                    .await;
            }
        }
        Ok(())
    }
}

enum StagnationSalvage {
    Finalized(Box<ProviderRun>),
    Halted(WorkerProgressHalt),
}

/// Deterministically finish an Implementer that Core diagnosed as stagnant
/// only when it already changed the candidate, the Worker already asked the
/// model to finalize at least once, and every remaining frozen check passes.
/// The model loop has already stopped: this submits the same workspace the
/// normal final path would submit, with the same frozen checks, budgets and
/// independent Quality Gate. Any other decision, a missing write, a missing
/// final nudge, an empty diff or a failing check returns the original progress
/// halt unchanged.
#[allow(clippy::too_many_arguments)]
async fn finalize_stagnant_candidate(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
    progress: &mut TurnProgress,
    passed_checks: &mut std::collections::BTreeSet<String>,
    written: bool,
    halt: WorkerProgressHalt,
    usage: ProviderUsage,
    provider_session_id: String,
    turn_id: String,
    session: ProviderSessionCleanup<'_>,
) -> Result<StagnationSalvage, Box<dyn std::error::Error>> {
    if halt.decision != ContinuationDecision::Diagnose || !written || progress.final_nudges == 0 {
        return Ok(StagnationSalvage::Halted(halt));
    }
    session.close().await?;
    let candidate = finalize_candidate(context, handle, dependencies).await?;
    let changed = match factory_native::workspace::changed_paths(
        std::path::Path::new(&context.assignment.repository),
        &context.assignment.action_spec.base_commit,
        &candidate.commit_sha,
    ) {
        Ok(changed) if !changed.is_empty() => changed,
        _ => {
            cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
            return Ok(StagnationSalvage::Halted(halt));
        }
    };
    let executions = execute_all_frozen_checks_for_candidate(
        context,
        handle,
        dependencies,
        progress,
        passed_checks,
        &candidate,
    )
    .await?;
    if frozen_check_failure_summary(&executions).is_some() {
        cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
        return Ok(StagnationSalvage::Halted(halt));
    }
    let executed_checks = executions.len();
    cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
    log_line!(
        "{}",
        json!({
            "event": "worker.stagnation_finalized",
            "work_item_id": progress.work_item_id,
            "attempt_id": progress.attempt_id,
            "decision": "DIAGNOSE",
            "final_nudges": progress.final_nudges,
            "executed_checks": executed_checks,
            "frozen_checks": context.assignment.action_spec.checks.len(),
            "changed_files": changed.len(),
            "candidate_commit": candidate.commit_sha.as_str(),
        })
    );
    Ok(StagnationSalvage::Finalized(Box::new(ProviderRun {
        candidate,
        provider_session_id,
        turn_id,
        usage,
        final_source: factory_native::quality::CandidateFinalSource::StagnationSalvage,
        salvage: Some(factory_native::db::CandidateSalvageClaim {
            work_item_id: progress.work_item_id.clone(),
        }),
    })))
}

type ProviderEventStream = factory_native::provider_stream::BoxEventStream;
type ProviderWaiter = ReconnectWaiter<factory_native::runtime::OpenCodeEventConnector>;

/// Wait for a provider terminal event with bounded SSE reconnect. A reconnect
/// reopens the same session stream from the last complete event id; it never
/// creates a second provider session and never treats an HTTP reconnect as task
/// success.
async fn wait_for_provider_terminal(
    waiter: &mut ProviderWaiter,
    session_id: &str,
    cancel_requested: bool,
) -> Result<factory_native::runtime::OpenCodePromptTerminal, Box<dyn std::error::Error>> {
    let clock = SystemClock;
    let terminal = waiter
        .wait(
            &clock,
            |event| match factory_native::runtime::classify_opencode_terminal_event(
                event,
                session_id,
                cancel_requested,
            ) {
                Ok(Some(terminal)) => TerminalDecision::Terminal(terminal),
                Ok(None) => TerminalDecision::Continue,
                Err(error) => {
                    TerminalDecision::Fatal(ProviderStreamError::Protocol(error.to_string()))
                }
            },
        )
        .await?;
    Ok(terminal)
}

fn provider_context_policy(assignment: &Assignment) -> ContextPolicy {
    assignment.context_policy.clone().unwrap_or_default()
}

fn provider_context_window_tokens(assignment: &Assignment) -> u64 {
    const DEFAULT_CONTEXT_WINDOW_TOKENS: u64 = 128_000;
    const MAX_CONTEXT_WINDOW_TOKENS: u64 = 10_000_000;
    assignment
        .context_window_tokens
        .filter(|value| (1..=MAX_CONTEXT_WINDOW_TOKENS).contains(value))
        .or_else(|| {
            env::var("FACTORY_PROVIDER_MODEL_CONTEXT")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|value| (1..=MAX_CONTEXT_WINDOW_TOKENS).contains(value))
        })
        .unwrap_or(DEFAULT_CONTEXT_WINDOW_TOKENS)
}

fn git_branch_name(repository: &str) -> String {
    std::process::Command::new("git")
        .args(["-C", repository, "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|branch| !branch.is_empty() && branch.len() <= 128)
        .unwrap_or_default()
}

fn git_commit_object_exists(repository: &str, commit: &str) -> bool {
    if repository.trim().is_empty()
        || !matches!(commit.len(), 40 | 64)
        || !commit.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return false;
    }
    std::process::Command::new("git")
        .args([
            "-C",
            repository,
            "cat-file",
            "-e",
            &format!("{commit}^{{commit}}"),
        ])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Build deterministic context facts only from Worker/Core observable state.
/// Model prose is never copied into compact notes or the handoff summary.
fn worker_context_facts(
    assignment: &Assignment,
    progress: &TurnProgress,
    handle: &WorkspaceHandle,
    passed_checks: &std::collections::BTreeSet<String>,
) -> ContextFacts {
    let spec = &assignment.action_spec;
    let commit = if handle.base_commit.trim().is_empty() {
        spec.base_commit.clone()
    } else {
        handle.base_commit.clone()
    };
    let changed_files: Vec<String> = progress.last_content.keys().cloned().collect();
    let checks_run: Vec<String> = progress
        .last_check
        .keys()
        .map(|suite| suite.replace('\0', " "))
        .collect();
    let failed_attempts: Vec<String> = progress
        .check_outcomes
        .iter()
        .filter(|(_, outcome)| outcome.as_str() != "PASS")
        .map(|(suite, outcome)| format!("{}: {outcome}", suite.replace('\0', " ")))
        .collect();
    let completed: Vec<String> = passed_checks
        .iter()
        .map(|id| format!("frozen check {id} passed"))
        .collect();
    let remaining: Vec<String> = spec
        .checks
        .iter()
        .filter(|check| !passed_checks.contains(&check.id))
        .map(|check| format!("frozen check {} not passed", check.id))
        .collect();
    let missing_ids = spec
        .checks
        .iter()
        .filter(|check| !passed_checks.contains(&check.id))
        .map(|check| check.id.clone())
        .take(8)
        .collect::<Vec<_>>();
    let next_actions = if !missing_ids.is_empty() {
        vec![format!(
            "repair and pass frozen checks: {}",
            missing_ids.join(", ")
        )]
    } else if changed_files.is_empty() && !spec.checks.is_empty() {
        vec!["run the frozen acceptance checks and return final".into()]
    } else if changed_files.is_empty() {
        vec!["write the authorized file before returning final".into()]
    } else {
        vec!["return final with an empty files array after frozen checks pass".into()]
    };
    let candidate_tree = handle
        .candidate
        .as_ref()
        .map(|candidate| candidate.tree_sha.clone())
        .or_else(|| (!changed_files.is_empty()).then(|| progress.candidate_digest()));
    let mut evidence_refs = vec![format!("action-spec:{}", assignment.action_spec_sha256)];
    evidence_refs.extend(
        progress
            .last_check
            .iter()
            .map(|(suite, digest)| format!("check:{}:{digest}", suite.replace('\0', " "))),
    );
    if !changed_files.is_empty() {
        evidence_refs.push(format!("candidate:{}", progress.candidate_digest()));
    }
    evidence_refs.truncate(16);
    let acceptance_criteria = spec
        .checks
        .iter()
        .map(|check| {
            format!(
                "{}: {}",
                check.id,
                check.description.chars().take(240).collect::<String>()
            )
        })
        .collect();
    let constraints = vec![
        format!("allowed_paths={}", spec.allowed_paths.join(",")),
        format!("excluded_paths={}", spec.excluded_paths.join(",")),
    ];
    let facts = vec![
        format!("frozen_base_commit={}", spec.base_commit),
        format!("allowed_paths={}", spec.allowed_paths.join(",")),
        format!("excluded_paths={}", spec.excluded_paths.join(",")),
        format!("changed_files={}", changed_files.len()),
        format!("checks_passed={}", passed_checks.len()),
        format!("checks_total={}", spec.checks.len()),
    ];
    ContextFacts {
        objective: spec.objective.clone(),
        acceptance_criteria,
        constraints,
        repo: spec.repository.clone(),
        branch: git_branch_name(&spec.repository),
        commit,
        candidate_commit: handle
            .candidate
            .as_ref()
            .map(|candidate| candidate.commit_sha.clone()),
        candidate_tree,
        completed,
        in_progress: if changed_files.is_empty() {
            Vec::new()
        } else {
            vec![format!(
                "workspace edits applied for {} file(s)",
                changed_files.len()
            )]
        },
        remaining,
        decisions: Vec::new(),
        changed_files,
        checks_run,
        failed_attempts,
        risks: Vec::new(),
        next_actions,
        evidence_refs,
        facts,
        hypotheses: Vec::new(),
        unverified: Vec::new(),
        budgets: vec![format!(
            "window_tokens={}",
            provider_context_window_tokens(assignment)
        )],
    }
}

/// Check every handoff probe against fresh deterministic Worker facts and the
/// actual Git object store. A failed or unknown probe fails closed.
fn validate_worker_context_probes(probes: &[ContextProbe], actual: &ContextFacts) -> Vec<bool> {
    probes
        .iter()
        .map(|probe| match probe.name.as_str() {
            "git_commit" => {
                probe.expected == actual.commit
                    && actual
                        .facts
                        .iter()
                        .any(|fact| fact == &format!("frozen_base_commit={}", probe.expected))
                    && git_commit_object_exists(&actual.repo, &probe.expected)
            }
            "candidate_tree" => actual.candidate_tree.as_deref() == Some(probe.expected.as_str()),
            "evidence_ref" => actual
                .evidence_refs
                .iter()
                .any(|reference| reference == &probe.expected),
            _ => false,
        })
        .collect()
}

fn handoff_prompt_note(summary: &HandoffSummary) -> String {
    let bounded = |value: &str, limit: usize| -> String { value.chars().take(limit).collect() };
    let list = |values: &[String], limit: usize| -> String {
        values
            .iter()
            .filter(|value| !value.trim().is_empty())
            .take(limit)
            .map(|value| value.trim().chars().take(240).collect::<String>())
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let mut note = String::from(
        "Deterministic context handoff (probes validated against Worker facts; continue under the same frozen lease and attempt):\n",
    );
    note.push_str(&format!(
        "objective: {}\n",
        bounded(&summary.objective, 400)
    ));
    note.push_str(&format!("commit: {}\n", bounded(&summary.commit, 128)));
    if let Some(tree) = &summary.candidate_tree {
        note.push_str(&format!("candidate_tree: {}\n", bounded(tree, 128)));
    }
    let completed = list(&summary.completed, 6);
    if !completed.is_empty() {
        note.push_str(&format!("completed: {completed}\n"));
    }
    let remaining = list(&summary.remaining, 6);
    if !remaining.is_empty() {
        note.push_str(&format!("remaining: {remaining}\n"));
    }
    let changed = list(&summary.changed_files, 8);
    if !changed.is_empty() {
        note.push_str(&format!("changed_files: {changed}\n"));
    }
    note.push_str(&format!(
        "next_actions: {}\n",
        list(&summary.next_actions, 6)
    ));
    note.push_str(&format!(
        "evidence_refs: {}\n",
        list(&summary.evidence_refs, 6)
    ));
    note
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkerContextEvent {
    call_id: String,
    decision: &'static str,
    detail: String,
}

#[derive(Debug, Default)]
struct WorkerContextObservation {
    events: Vec<WorkerContextEvent>,
    error: Option<ContextError>,
}

/// Worker-side state around `ContextHandler`. It owns the bounded tool result
/// ledger and the deterministic runtime note injected into the next prompt.
struct WorkerContextRuntime {
    policy: ContextPolicy,
    handler: ContextHandler,
    tool_results: Vec<ToolResultEntry>,
    cleared_calls: std::collections::BTreeSet<String>,
    active_note: Option<String>,
    event_sequence: u64,
    compactions: u32,
    handoffs: u32,
    clears: u32,
}

impl WorkerContextRuntime {
    fn new(policy: ContextPolicy, facts: ContextFacts) -> Self {
        Self {
            handler: ContextHandler::new(policy.clone(), facts),
            policy,
            tool_results: Vec::new(),
            cleared_calls: std::collections::BTreeSet::new(),
            active_note: None,
            event_sequence: 0,
            compactions: 0,
            handoffs: 0,
            clears: 0,
        }
    }

    fn push_tool_result(&mut self, call_id: &str, content: &str) {
        let bounded: String = content.chars().take(4_000).collect();
        self.tool_results
            .push(ToolResultEntry::new(call_id, &bounded));
    }

    fn active_prompt_note(&self) -> Option<&str> {
        self.active_note.as_deref()
    }

    fn event(&mut self, kind: &str, decision: &'static str, detail: String) -> WorkerContextEvent {
        self.event_sequence = self.event_sequence.saturating_add(1);
        WorkerContextEvent {
            call_id: format!("context.{kind}-{}", self.event_sequence),
            decision,
            detail: format!("kind=context.{kind} {detail}"),
        }
    }

    fn observe_turn(
        &mut self,
        actual_facts: ContextFacts,
        window_tokens: u64,
        observed_input_tokens: Option<u64>,
        fallback_bytes: usize,
    ) -> WorkerContextObservation {
        let mut events = Vec::new();
        self.handler.update_facts(actual_facts.clone());
        let budget = match ContextBudget::new(window_tokens, observed_input_tokens) {
            Ok(budget) => budget
                .with_policy(self.policy.clone())
                .with_fallback_bytes(fallback_bytes),
            Err(error) => {
                return WorkerContextObservation {
                    events,
                    error: Some(error),
                };
            }
        };
        let mut cycle_notes: Vec<String> = Vec::new();
        let mut cleared_this_turn = 0usize;
        loop {
            let step = match self.handler.observe(&budget, &mut self.tool_results) {
                Ok(step) => step,
                Err(error) => {
                    events.push(self.event(
                        "handoff",
                        "ERROR",
                        format!("status=failed reason={error}"),
                    ));
                    return WorkerContextObservation {
                        events,
                        error: Some(error),
                    };
                }
            };
            match step {
                ContextStep::Keep => break,
                ContextStep::ClearToolResults(cleared) => {
                    self.clears = self.clears.saturating_add(1);
                    cleared_this_turn = cleared_this_turn.saturating_add(cleared.len());
                    for call_id in &cleared {
                        if let Some(entry) = self
                            .tool_results
                            .iter_mut()
                            .find(|entry| &entry.call_id == call_id)
                        {
                            entry.content = "[cleared]".into();
                        }
                        self.cleared_calls.insert(call_id.clone());
                    }
                    let digest = sha256_hex(cleared.join("\n").as_bytes());
                    cycle_notes.push(format!(
                        "Cleared {} old tool result(s); their content in later context is replaced with [cleared] (cleared_ref={digest}).",
                        cleared.len()
                    ));
                    events.push(self.event(
                        "cleared",
                        "RESULT",
                        format!(
                            "cleared={} total_cleared={} cleared_ref={digest}",
                            cleared.len(),
                            self.cleared_calls.len()
                        ),
                    ));
                }
                ContextStep::Compact(notes) => {
                    self.compactions = self.compactions.saturating_add(1);
                    let digest = sha256_hex(notes.join("\n").as_bytes());
                    let consecutive = self.handler.consecutive_compactions();
                    cycle_notes.push(format!(
                        "Deterministic context compaction (Worker facts only):\n{}",
                        notes.join("\n")
                    ));
                    events.push(self.event(
                        "compacted",
                        "RESULT",
                        format!(
                            "notes={} consecutive={} compactions={} digest={digest}",
                            notes.len(),
                            consecutive,
                            self.compactions
                        ),
                    ));
                }
                ContextStep::Handoff(summary) => {
                    let probes = self
                        .handler
                        .pending_probes()
                        .map(|probes| probes.to_vec())
                        .unwrap_or_else(|| probes_for_handoff(&summary));
                    let results = validate_worker_context_probes(&probes, &actual_facts);
                    let passed = results.iter().filter(|result| **result).count();
                    if passed != results.len() {
                        events.push(self.event(
                            "handoff",
                            "ERROR",
                            format!(
                                "status=probe_failed probes={} passed={passed}",
                                results.len()
                            ),
                        ));
                        return WorkerContextObservation {
                            events,
                            error: Some(ContextError::ProbeFailed),
                        };
                    }
                    if let Err(error) = self
                        .handler
                        .confirm_probes(self.policy.require_probe_after_handoff, &results)
                    {
                        events.push(self.event(
                            "handoff",
                            "ERROR",
                            format!(
                                "status=probe_failed probes={} passed={passed}",
                                results.len()
                            ),
                        ));
                        return WorkerContextObservation {
                            events,
                            error: Some(error),
                        };
                    }
                    self.handoffs = self.handoffs.saturating_add(1);
                    let summary_digest = sha256_hex(
                        serde_json::to_string(&*summary)
                            .unwrap_or_default()
                            .as_bytes(),
                    );
                    let commit_digest = sha256_hex(summary.commit.as_bytes());
                    let mut note = String::new();
                    if cleared_this_turn > 0 {
                        note.push_str(&format!(
                            "Cleared {cleared_this_turn} old tool result(s); their content in later context was replaced with [cleared].\n"
                        ));
                    }
                    note.push_str(&handoff_prompt_note(&summary));
                    cycle_notes = vec![note];
                    events.push(self.event(
                        "handoff",
                        "RESULT",
                        format!(
                            "status=validated probes={} passed={passed} commit_digest={commit_digest} candidate_tree={} evidence_refs={} handoffs={} summary_digest={summary_digest}",
                            probes.len(),
                            summary.candidate_tree.is_some(),
                            summary.evidence_refs.len(),
                            self.handoffs
                        ),
                    ));
                    break;
                }
                ContextStep::Probe(_) => break,
            }
        }
        if !cycle_notes.is_empty() {
            self.active_note = Some(cycle_notes.join("\n"));
        }
        WorkerContextObservation {
            events,
            error: None,
        }
    }
}

async fn post_worker_context_events(
    context: &ProviderContext<'_>,
    events: &[WorkerContextEvent],
) -> Result<(), Box<dyn std::error::Error>> {
    for event in events {
        post_tool_event(
            context,
            &event.call_id,
            "context",
            event.decision,
            &event.detail,
        )
        .await?;
    }
    Ok(())
}

fn append_legacy_context_note(prompt: &mut serde_json::Value, note: Option<&str>) {
    if let Some(note) = note
        && let Some(parts) = prompt
            .get_mut("parts")
            .and_then(serde_json::Value::as_array_mut)
    {
        parts.push(json!({"type": "text", "text": format!("\n\n{note}")}));
    }
}

fn append_codex_context_note(prompt: &mut String, note: Option<&str>) {
    if let Some(note) = note {
        prompt.push_str("\n\n");
        prompt.push_str(note);
    }
}

#[derive(Debug, Clone, Default)]
struct ToolCallInput {
    path: String,
    content: String,
    argv: Vec<String>,
    timeout_secs: u64,
    query: String,
    edits: Vec<factory_native::tool_registry::PatchEdit>,
    from: String,
    to: String,
    arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ToolCall {
    ReadFile {
        path: String,
    },
    ListDir {
        path: String,
    },
    Grep {
        path: String,
        query: String,
    },
    WriteFile {
        path: String,
        content: String,
    },
    PatchFile {
        path: String,
        edits: Vec<factory_native::tool_registry::PatchEdit>,
    },
    DeleteFile {
        path: String,
    },
    RenameFile {
        from: String,
        to: String,
    },
    RunCommand {
        argv: Vec<String>,
        timeout_secs: u64,
    },
    InstallTool {
        request: factory_native::planning::environment_revision::InstallToolRequest,
    },
    GatewayCall {
        arguments: Value,
    },
}

#[derive(Debug, Clone)]
struct ToolCallOutcome {
    success: bool,
    status: &'static str,
    result: String,
    exit_code: Option<i32>,
}

impl ToolCallOutcome {
    fn ok(result: String) -> Self {
        Self {
            success: true,
            status: "ok",
            result,
            exit_code: None,
        }
    }

    fn denied(reason: String) -> Self {
        Self {
            success: false,
            status: "denied",
            result: reason,
            exit_code: None,
        }
    }

    fn failed(result: String) -> Self {
        Self {
            success: false,
            status: "failed",
            result,
            exit_code: None,
        }
    }
}

fn normalize_tool_path(value: &str) -> String {
    value.strip_prefix("./").unwrap_or(value).to_owned()
}

fn normalize_tool_call(
    definition: &factory_native::tool_registry::ToolDefinition,
    input: &ToolCallInput,
) -> Result<ToolCall, String> {
    use factory_native::tool_registry::ToolKind;
    if definition.kind == ToolKind::GatewayCall {
        if !input.arguments.is_object() {
            return Err("gateway_call requires an arguments JSON object".into());
        }
        return Ok(ToolCall::GatewayCall {
            arguments: input.arguments.clone(),
        });
    }
    let mut map = Map::new();
    if input.arguments != Value::Null {
        let object = input
            .arguments
            .as_object()
            .ok_or("tool arguments must be a JSON object")?;
        for (key, value) in object {
            map.insert(key.clone(), value.clone());
        }
    }
    let put_string = |map: &mut Map<String, Value>, key: &str, value: &str| -> Result<(), String> {
        if value.is_empty() {
            return Ok(());
        }
        match map.get(key) {
            Some(Value::String(existing)) if existing == value => Ok(()),
            Some(_) => Err(format!(
                "tool argument {key} conflicts with top-level field"
            )),
            None => {
                map.insert(key.to_owned(), Value::String(value.to_owned()));
                Ok(())
            }
        }
    };
    put_string(&mut map, "path", &input.path)?;
    put_string(&mut map, "content", &input.content)?;
    put_string(&mut map, "query", &input.query)?;
    put_string(&mut map, "from", &input.from)?;
    put_string(&mut map, "to", &input.to)?;
    if !input.argv.is_empty() {
        let value = json!(input.argv);
        if map.get("argv").is_some_and(|existing| existing != &value) {
            return Err("tool argument argv conflicts with top-level field".into());
        }
        map.insert("argv".into(), value);
    }
    if !input.edits.is_empty() {
        let value = serde_json::to_value(&input.edits)
            .map_err(|_| "tool argument edits could not be encoded".to_string())?;
        if map.get("edits").is_some_and(|existing| existing != &value) {
            return Err("tool argument edits conflicts with top-level field".into());
        }
        map.insert("edits".into(), value);
    }
    if input.timeout_secs != 0 && input.timeout_secs != 60 {
        let value = json!(input.timeout_secs);
        if map
            .get("timeout_secs")
            .is_some_and(|existing| existing != &value)
        {
            return Err("tool argument timeout_secs conflicts with top-level field".into());
        }
        map.insert("timeout_secs".into(), value);
    }
    match definition.kind {
        ToolKind::WriteFile => {
            map.entry("content".to_owned())
                .or_insert_with(|| Value::String(String::new()));
        }
        ToolKind::RunCommand => {
            map.entry("timeout_secs".to_owned())
                .or_insert_with(|| json!(60));
        }
        _ => {}
    }
    for key in map.keys() {
        if !definition
            .allowed_arguments
            .iter()
            .any(|allowed| allowed == key)
        {
            return Err(format!(
                "tool {} does not accept argument {key}",
                definition.id
            ));
        }
    }
    for key in &definition.required_arguments {
        if !map.contains_key(key) {
            return Err(format!("tool {} requires argument {key}", definition.id));
        }
    }
    let string_field = |map: &Map<String, Value>, key: &str| -> Result<String, String> {
        map.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("tool {} requires {key} as a string", definition.id))
    };
    let require_non_empty = |value: String, key: &str| -> Result<String, String> {
        if value.is_empty() {
            Err(format!("tool {} requires non-empty {key}", definition.id))
        } else {
            Ok(value)
        }
    };
    match definition.kind {
        ToolKind::ReadFile => Ok(ToolCall::ReadFile {
            path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
        }),
        ToolKind::ListDir => Ok(ToolCall::ListDir {
            path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
        }),
        ToolKind::Grep => Ok(ToolCall::Grep {
            path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
            query: require_non_empty(string_field(&map, "query")?, "query")?,
        }),
        ToolKind::WriteFile => Ok(ToolCall::WriteFile {
            path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
            content: string_field(&map, "content")?,
        }),
        ToolKind::PatchFile => {
            let edits: Vec<factory_native::tool_registry::PatchEdit> =
                serde_json::from_value(map.get("edits").cloned().unwrap_or(Value::Null))
                    .map_err(|_| "tool patch_file edits are malformed".to_string())?;
            Ok(ToolCall::PatchFile {
                path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
                edits,
            })
        }
        ToolKind::DeleteFile => Ok(ToolCall::DeleteFile {
            path: normalize_tool_path(&require_non_empty(string_field(&map, "path")?, "path")?),
        }),
        ToolKind::RenameFile => Ok(ToolCall::RenameFile {
            from: normalize_tool_path(&require_non_empty(string_field(&map, "from")?, "from")?),
            to: normalize_tool_path(&require_non_empty(string_field(&map, "to")?, "to")?),
        }),
        ToolKind::RunCommand => {
            let values = map
                .get("argv")
                .and_then(Value::as_array)
                .ok_or_else(|| "tool run_command requires argv as string array".to_string())?;
            let argv = values
                .iter()
                .map(|value| value.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| "tool run_command requires argv as string array".to_string())?;
            let timeout_secs = map
                .get("timeout_secs")
                .and_then(Value::as_u64)
                .unwrap_or(60);
            Ok(ToolCall::RunCommand { argv, timeout_secs })
        }
        ToolKind::InstallTool => {
            let request = factory_native::planning::environment_revision::InstallToolRequest {
                package: require_non_empty(string_field(&map, "package")?, "package")?,
                attr: map
                    .get("attr")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                version: map
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                reason: map
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            };
            request.validate().map_err(|error| error.message)?;
            Ok(ToolCall::InstallTool { request })
        }
        ToolKind::GatewayCall | ToolKind::McpTool => {
            Err("gateway_call must use its structured arguments object".into())
        }
    }
}

fn authorize_tool_path(
    path: &str,
    allowed_paths: &[String],
    excluded_paths: &[String],
    allow_root: bool,
) -> Result<(), String> {
    if path == "." {
        if allow_root && allowed_paths.iter().any(|allowed| allowed == ".") {
            return Ok(());
        }
        return Err("path is outside the allowed scope".into());
    }
    if !factory_native::lead::is_safe_relative_path(path) {
        return Err("path is not a safe relative repository path".into());
    }
    if !factory_native::workspace::path_covered(path, allowed_paths) {
        return Err("path is outside the allowed scope".into());
    }
    if !factory_native::project_policy::path_write_allowed(path, excluded_paths) {
        return Err("path is excluded by the project policy".into());
    }
    Ok(())
}

fn authorize_write_path(
    path: &str,
    allowed_paths: &[String],
    excluded_paths: &[String],
) -> Result<(), String> {
    authorize_tool_path(path, allowed_paths, excluded_paths, false).map_err(|reason| {
        match reason.as_str() {
            "path is outside the allowed scope" => "write path is outside the allowed scope".into(),
            "path is excluded by the project policy" => {
                "write path is excluded by the project policy".into()
            }
            "path is not a safe relative repository path" => {
                "write path is outside the allowed scope".into()
            }
            _ => reason,
        }
    })
}

fn validate_tool_call(
    context: &ProviderContext<'_>,
    definition: &factory_native::tool_registry::ToolDefinition,
    input: &ToolCallInput,
) -> Result<ToolCall, String> {
    use factory_native::tool_registry::ToolKind;
    if !context
        .assignment
        .allowed_tools
        .iter()
        .any(|allowed| allowed == &definition.id)
    {
        return Err(format!("tool {} is not authorized", definition.id));
    }
    let call = normalize_tool_call(definition, input)?;
    let allowed_paths = &context.assignment.action_spec.allowed_paths;
    let excluded_paths = &context.assignment.action_spec.excluded_paths;
    let mut grant_paths: Vec<String> = Vec::new();
    let mut grant_argv: Vec<String> = Vec::new();
    match &call {
        ToolCall::ReadFile { path } => {
            authorize_tool_path(path, allowed_paths, excluded_paths, false)
                .map_err(|_| "read path is outside the allowed scope".to_string())?;
            grant_paths.push(path.clone());
        }
        ToolCall::ListDir { path } => {
            authorize_tool_path(path, allowed_paths, excluded_paths, true)
                .map_err(|_| "read path is outside the allowed scope".to_string())?;
            grant_paths.push(path.clone());
        }
        ToolCall::Grep { path, query } => {
            authorize_tool_path(path, allowed_paths, excluded_paths, true)
                .map_err(|_| "read path is outside the allowed scope".to_string())?;
            let query = query.trim();
            if query.is_empty() || query.len() > 200 {
                return Err("grep query must be between 1 and 200 bytes".into());
            }
            grant_paths.push(path.clone());
        }
        ToolCall::WriteFile { path, content } => {
            authorize_write_path(path, allowed_paths, excluded_paths)?;
            if content.len() > 256 * 1024 {
                return Err("write content exceeds the per-file bound".into());
            }
            grant_paths.push(path.clone());
        }
        ToolCall::PatchFile { path, edits } => {
            authorize_write_path(path, allowed_paths, excluded_paths)?;
            if edits.is_empty() || edits.len() > factory_native::tool_registry::MAX_PATCH_EDITS {
                return Err("patch requires 1..=64 exact-match edits".into());
            }
            if edits.iter().any(|edit| {
                edit.old_text.is_empty()
                    || edit.old_text.len() > 256 * 1024
                    || edit.new_text.len() > 256 * 1024
            }) {
                return Err("patch edit text is empty or exceeds the bound".into());
            }
            grant_paths.push(path.clone());
        }
        ToolCall::DeleteFile { path } => {
            authorize_write_path(path, allowed_paths, excluded_paths)?;
            grant_paths.push(path.clone());
        }
        ToolCall::RenameFile { from, to } => {
            authorize_write_path(from, allowed_paths, excluded_paths)?;
            authorize_write_path(to, allowed_paths, excluded_paths)?;
            if from == to {
                return Err("rename source and destination are identical".into());
            }
            grant_paths.push(from.clone());
            grant_paths.push(to.clone());
        }
        ToolCall::RunCommand { argv, timeout_secs } => {
            let check = context
                .assignment
                .action_spec
                .checks
                .iter()
                .find(|check| check.command == *argv)
                .ok_or_else(|| "command does not match a frozen acceptance check".to_string())?;
            if *timeout_secs == 0
                || *timeout_secs > u64::from(check.timeout_secs.min(300))
                || *timeout_secs
                    > u64::from(
                        operation_limits(context)
                            .map_err(|error| error.to_string())?
                            .tool_call_timeout_secs
                            .get(),
                    )
            {
                return Err("command timeout exceeds the frozen check or assignment bound".into());
            }
            grant_argv = argv.clone();
        }
        ToolCall::InstallTool { request } => {
            request.validate().map_err(|error| error.message)?;
            if context.assignment.environment_execution.is_none() {
                return Err(
                    "ENVIRONMENT_PLAN_REQUIRED: install_tool requires a frozen environment binding"
                        .into(),
                );
            }
            grant_argv = vec!["install_tool".to_owned()];
        }
        ToolCall::GatewayCall { .. } => {}
    }
    if context.assignment.tool_grant_required
        && !matches!(definition.kind, ToolKind::GatewayCall | ToolKind::McpTool)
    {
        let paths = grant_paths.iter().map(String::as_str).collect::<Vec<_>>();
        validate_assignment_tool_grant(context.assignment, &definition.id, &paths, &grant_argv)
            .map_err(|error| format!("tool grant rejected: {error}"))?;
    }
    Ok(call)
}

#[allow(clippy::too_many_arguments)]
async fn execute_workspace_tool_call(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    call_id: &str,
    tool: &str,
    call: &ToolCall,
    progress: &mut TurnProgress,
    written: &mut bool,
    passed_checks: &mut std::collections::BTreeSet<String>,
) -> Result<ToolCallOutcome, Box<dyn std::error::Error>> {
    let allowed_paths = context.assignment.action_spec.allowed_paths.clone();
    let excluded_paths = context.assignment.action_spec.excluded_paths.clone();
    let event_error = |detail: String| -> String { detail.chars().take(800).collect() };
    match call {
        ToolCall::ReadFile { path } => {
            post_tool_event(context, call_id, tool, "ALLOW", "read path authorized").await?;
            match supervisor_read(
                context,
                &handle.workspace_id,
                &handle.capability,
                ReadFileRequest {
                    allowed_paths,
                    excluded_paths,
                    path: path.clone(),
                },
            )
            .await
            {
                Ok(result) => {
                    let summary = format!(
                        "read {} bytes{}",
                        result.bytes,
                        if result.truncated { " (truncated)" } else { "" }
                    );
                    post_tool_event(context, call_id, tool, "RESULT", &summary).await?;
                    let encoded = serde_json::to_string(&result)?;
                    Ok(ToolCallOutcome::ok(bounded_tool_text(&encoded)))
                }
                Err(error) => {
                    let detail = event_error(format!("read failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::ListDir { path } => {
            post_tool_event(context, call_id, tool, "ALLOW", "list path authorized").await?;
            match supervisor_list_dir(
                context,
                &handle.workspace_id,
                &handle.capability,
                ListDirRequest {
                    allowed_paths,
                    excluded_paths,
                    path: path.clone(),
                },
            )
            .await
            {
                Ok(result) => {
                    let summary = format!(
                        "listed {} entries{}",
                        result.entries.len(),
                        if result.truncated { " (truncated)" } else { "" }
                    );
                    post_tool_event(context, call_id, tool, "RESULT", &summary).await?;
                    let encoded = serde_json::to_string(&result)?;
                    Ok(ToolCallOutcome::ok(bounded_tool_text(&encoded)))
                }
                Err(error) => {
                    let detail = event_error(format!("list failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::Grep { path, query } => {
            post_tool_event(context, call_id, tool, "ALLOW", "grep path authorized").await?;
            match supervisor_grep(
                context,
                &handle.workspace_id,
                &handle.capability,
                GrepRequest {
                    allowed_paths,
                    excluded_paths,
                    path: path.clone(),
                    query: query.clone(),
                },
            )
            .await
            {
                Ok(result) => {
                    let summary = format!(
                        "grep returned {} match(es) across {} file(s){}",
                        result.matches.len(),
                        result.files_scanned,
                        if result.truncated { " (truncated)" } else { "" }
                    );
                    post_tool_event(context, call_id, tool, "RESULT", &summary).await?;
                    let encoded = serde_json::to_string(&result)?;
                    Ok(ToolCallOutcome::ok(bounded_tool_text(&encoded)))
                }
                Err(error) => {
                    let detail = event_error(format!("grep failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::WriteFile { path, content } => {
            if progress.content_unchanged(path, content) {
                post_tool_event(context, call_id, tool, "DENY", "identical content").await?;
                return Ok(ToolCallOutcome::denied(
                    "identical content: the file is unchanged; a frozen check failed, so change the content to satisfy it".into(),
                ));
            }
            post_tool_event(context, call_id, tool, "ALLOW", "path authorized").await?;
            let file = factory_native::execution::AppliedFile {
                path: path.clone(),
                content: content.clone(),
            };
            match supervisor_write(
                context,
                &handle.workspace_id,
                &handle.capability,
                vec![file],
                !*written,
            )
            .await
            {
                Ok(()) => {
                    *written = true;
                    progress.observe_write(path, content);
                    passed_checks.clear();
                    post_tool_event(context, call_id, tool, "RESULT", "write applied").await?;
                    Ok(ToolCallOutcome::ok("write applied".into()))
                }
                Err(error) => {
                    post_tool_event(context, call_id, tool, "ERROR", "write failed").await?;
                    Ok(ToolCallOutcome::failed(format!("write failed: {error}")))
                }
            }
        }
        ToolCall::PatchFile { path, edits } => {
            post_tool_event(context, call_id, tool, "ALLOW", "path authorized").await?;
            match supervisor_patch(
                context,
                &handle.workspace_id,
                &handle.capability,
                PatchFileRequest {
                    allowed_paths,
                    excluded_paths,
                    path: path.clone(),
                    edits: edits.clone(),
                },
            )
            .await
            {
                Ok(result) => {
                    *written = true;
                    progress.observe_write_artifact(path, result.content_sha256.clone());
                    passed_checks.clear();
                    let summary = format!("patch applied ({} bytes)", result.bytes_written);
                    post_tool_event(context, call_id, tool, "RESULT", &summary).await?;
                    Ok(ToolCallOutcome::ok(summary))
                }
                Err(error) => {
                    let detail = event_error(format!("patch failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::DeleteFile { path } => {
            post_tool_event(context, call_id, tool, "ALLOW", "path authorized").await?;
            match supervisor_delete(
                context,
                &handle.workspace_id,
                &handle.capability,
                DeleteFileRequest {
                    allowed_paths,
                    excluded_paths,
                    path: path.clone(),
                },
            )
            .await
            {
                Ok(_) => {
                    *written = true;
                    progress.observe_write_artifact(
                        path,
                        sha256_hex(format!("deleted:{path}").as_bytes()),
                    );
                    passed_checks.clear();
                    post_tool_event(context, call_id, tool, "RESULT", "file deleted").await?;
                    Ok(ToolCallOutcome::ok("file deleted".into()))
                }
                Err(error) => {
                    let detail = event_error(format!("delete failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::RenameFile { from, to } => {
            post_tool_event(context, call_id, tool, "ALLOW", "path authorized").await?;
            match supervisor_rename(
                context,
                &handle.workspace_id,
                &handle.capability,
                RenameFileRequest {
                    allowed_paths,
                    excluded_paths,
                    from: from.clone(),
                    to: to.clone(),
                },
            )
            .await
            {
                Ok(result) => {
                    *written = true;
                    progress.observe_write_artifact(
                        from,
                        sha256_hex(format!("deleted:{from}").as_bytes()),
                    );
                    progress.observe_write_artifact(to, result.content_sha256.clone());
                    passed_checks.clear();
                    let summary = format!("file renamed {from} -> {to}");
                    post_tool_event(context, call_id, tool, "RESULT", &summary).await?;
                    Ok(ToolCallOutcome::ok(summary))
                }
                Err(error) => {
                    let detail = event_error(format!("rename failed: {error}"));
                    post_tool_event(context, call_id, tool, "ERROR", &detail).await?;
                    Ok(ToolCallOutcome::failed(detail))
                }
            }
        }
        ToolCall::InstallTool { .. } => Ok(ToolCallOutcome::failed(
            "install_tool is handled by another Worker path".into(),
        )),
        ToolCall::RunCommand { .. } | ToolCall::GatewayCall { .. } => Ok(ToolCallOutcome::failed(
            "tool is handled by another Worker path".into(),
        )),
    }
}

async fn run_provider_tool_loop(
    context: &ProviderContext<'_>,
) -> Result<ProviderRun, Box<dyn std::error::Error>> {
    validate_assignment_contract(context.assignment)?;
    let directory = context.directory.to_owned();
    let http = factory_native::runtime::opencode_http_client(Duration::ZERO)?;
    let mut connector = factory_native::runtime::OpenCodeEventConnector::new(
        http.clone(),
        context.base_url,
        context.password,
        context.api_directory,
    )?;
    let mut event_stream: ProviderEventStream = EventStreamConnector::connect(&mut connector, None)
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })?;
    let mut parser = factory_native::sse::SseParser::new(1_048_576);
    let created = factory_native::runtime::create_opencode_session(
        &http,
        context.base_url,
        context.password,
        context.api_directory,
        &format!(
            "Factory provider attempt {}",
            context.assignment.lease.attempt_id
        ),
    )
    .await?;
    let session_id = created
        .get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or("OpenCode session/create returned no id")?
        .to_owned();
    if let Ok(mut provider_session) = context.provider_session.lock() {
        *provider_session = Some(session_id.clone());
    }
    let _: serde_json::Value = context
        .client
        .post(context.core.join("worker/provider_active")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "provider_session_id": session_id,
            "provider_directory": directory
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    factory_native::runtime::wait_for_session_created_event(
        &mut event_stream,
        &mut parser,
        &session_id,
    )
    .await?;
    let mut waiter =
        ReconnectWaiter::new(connector, SseReconnectPolicy::default()).with_stream(event_stream);

    let allocation = WorkspaceAllocation {
        attempt_id: context.assignment.lease.attempt_id.clone(),
        repository: context.assignment.repository.clone(),
        base_commit: context.assignment.action_spec.base_commit.clone(),
        generation: context.assignment.lease.generation,
        action_spec_sha256: context.assignment.action_spec_sha256.clone(),
        attempt_grant: context.assignment.attempt_grant.clone(),
    };
    let response = context
        .supervisor
        .client
        .post(context.supervisor.base.join("v1/workspaces")?)
        .bearer_auth(&context.supervisor.token)
        .json(&allocation)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(supervisor_allocation_error(
            response,
            "provider workspace allocation",
            &context.assignment.lease.attempt_id,
        )
        .await
        .into());
    }
    let handle: WorkspaceHandle = response.json().await?;

    let source_context = load_source_context(
        &context.assignment.repository,
        &context.assignment.action_spec.base_commit,
        &context.assignment.action_spec.allowed_paths,
        &context.assignment.action_spec.excluded_paths,
        &context.assignment.action_spec.objective,
        &context.assignment.action_spec.checks,
    )?;
    let definitions = assignment_tool_definitions(context.assignment)?;
    let read_only = !assignment_has_write_effect(&definitions);
    let provider_tools = provider_allowed_tools(context.assignment);
    let window_context = operational_context(
        context.assignment,
        &provider_tools,
        source_context.as_slice(),
    );
    let mut system_prompt = factory_native::worker_protocol::tool_loop_system_prompt(
        &context.assignment.prompt_bundle,
        &window_context,
    )?;
    system_prompt.push_str("\n\n");
    system_prompt.push_str(&opencode_first_action_instruction(&definitions));
    system_prompt.push_str(&gateway_prompt_instruction(context.assignment));
    let mut prompt = json!({
        "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
        "agent": "plan",
        "tools": opencode_disabled_tools(),
        "parts": [{"type": "text", "text": system_prompt}]
    });
    let mut usage = ProviderUsage::default();
    let mut written = false;
    let mut passed_checks = std::collections::BTreeSet::new();
    let mut dependencies = DependencyAcquisitionState::default();
    let mut last_message_id = String::new();
    let mut call_ids = std::collections::BTreeSet::new();
    let mut structured_output = StructuredOutputRepair::new(MAX_STRUCTURED_REPAIRS)?;
    let mut progress = TurnProgress::new(context);
    let mut context_runtime = WorkerContextRuntime::new(
        provider_context_policy(context.assignment),
        worker_context_facts(context.assignment, &progress, &handle, &passed_checks),
    );
    loop {
        if let Some(request) = progress.checkpoint_request() {
            let response = submit_progress_checkpoint(
                context.client,
                context.core,
                context.session_token,
                context.worker_id,
                context.assignment,
                &request,
            )
            .await?;
            if let Some(halt) = WorkerProgressHalt::from_response(&progress.work_item_id, &response)
            {
                match finalize_stagnant_candidate(
                    context,
                    &handle,
                    &mut dependencies,
                    &mut progress,
                    &mut passed_checks,
                    written,
                    halt,
                    usage,
                    session_id.clone(),
                    last_message_id.clone(),
                    ProviderSessionCleanup::OpenCode {
                        http: &http,
                        base_url: context.base_url,
                        password: context.password,
                        api_directory: context.api_directory,
                        session_id: &session_id,
                    },
                )
                .await?
                {
                    StagnationSalvage::Finalized(run) => return Ok(*run),
                    StagnationSalvage::Halted(halt) => return Err(Box::new(halt)),
                }
            }
        }
        progress.begin_turn();
        let mut outbound_prompt = prompt.clone();
        append_legacy_context_note(&mut outbound_prompt, context_runtime.active_prompt_note());
        let turn = if context.turn_policy.is_some() {
            Some(authorize_provider_turn(context, &outbound_prompt).await?)
        } else {
            None
        };
        if let Err(error) = factory_native::runtime::submit_opencode_prompt(
            &http,
            context.base_url,
            context.password,
            context.api_directory,
            &session_id,
            &outbound_prompt,
        )
        .await
        {
            if let Some(turn) = &turn {
                release_provider_turn(context, &turn.reservation_id).await;
            }
            return Err(error.into());
        }
        // No total model-request deadline. The provider may take as long as
        // it needs; latency and progress are telemetry.
        let terminal = match wait_for_provider_terminal(&mut waiter, &session_id, false).await {
            Ok(terminal) => terminal,
            Err(error) => {
                if let Some(turn) = &turn {
                    release_provider_turn(context, &turn.reservation_id).await;
                }
                return Err(error);
            }
        };
        let message = match &terminal {
            factory_native::runtime::OpenCodePromptTerminal::Idle {
                cancel_requested: false,
                ..
            } => match factory_native::runtime::read_opencode_assistant_message(
                &http,
                context.base_url,
                context.password,
                context.api_directory,
                &session_id,
            )
            .await
            {
                Ok(message) => message,
                Err(error) => {
                    if let Some(turn) = &turn {
                        release_provider_turn(context, &turn.reservation_id).await;
                    }
                    return Err(error.into());
                }
            },
            _ => {
                if let Some(turn) = &turn {
                    release_provider_turn(context, &turn.reservation_id).await;
                }
                let detail = match &terminal {
                    factory_native::runtime::OpenCodePromptTerminal::Failed { error, .. } => {
                        error.to_string()
                    }
                    factory_native::runtime::OpenCodePromptTerminal::Idle {
                        cancel_requested: true,
                        ..
                    } => "provider cancellation was requested".into(),
                    _ => "provider turn did not complete normally".into(),
                };
                return Err(detail.into());
            }
        };
        let outcome =
            factory_native::runtime::reconcile_opencode_prompt(&session_id, terminal, &message)?;
        let message_id = match outcome {
            factory_native::runtime::OpenCodePromptOutcome::Completed { message_id, .. } => {
                message_id
            }
            _ => {
                if let Some(turn) = &turn {
                    release_provider_turn(context, &turn.reservation_id).await;
                }
                return Err("provider turn failed".into());
            }
        };
        last_message_id = message_id;
        let turn_usage = extract_usage(&message);
        if let Some(turn) = &turn {
            settle_provider_turn(context, &turn.reservation_id, &turn_usage).await?;
        }
        usage.input_tokens = usage.input_tokens.saturating_add(turn_usage.input_tokens);
        usage.output_tokens = usage.output_tokens.saturating_add(turn_usage.output_tokens);
        usage.total_tokens = usage.total_tokens.saturating_add(turn_usage.total_tokens);
        usage.cost_micros = usage.cost_micros.saturating_add(turn_usage.cost_micros);
        usage.known = usage.known || turn_usage.known;
        if let Ok(mut tracker) = context.usage_tracker.lock() {
            *tracker = usage;
        }
        let context_observation = context_runtime.observe_turn(
            worker_context_facts(context.assignment, &progress, &handle, &passed_checks),
            provider_context_window_tokens(context.assignment),
            (turn_usage.input_tokens > 0).then_some(turn_usage.input_tokens),
            serde_json::to_string(&outbound_prompt)
                .map(|value| value.len())
                .unwrap_or(0)
                .saturating_add(
                    serde_json::to_string(&message)
                        .map(|value| value.len())
                        .unwrap_or(0),
                ),
        );
        post_worker_context_events(context, &context_observation.events).await?;
        if let Some(error) = context_observation.error {
            return Err(format!("context handler: {error}").into());
        }
        let action = match decode_structured_output(&mut structured_output, || {
            extract_action(&message).map_err(|error| error.to_string())
        }) {
            Ok(action) => action,
            Err(StructuredOutputError::Repair {
                attempt,
                max_repairs,
                detail,
            }) => {
                post_tool_event(
                    context,
                    "invalid-action",
                    "final",
                    "ERROR",
                    &format!("invalid provider action (repair {attempt}/{max_repairs}): {detail}"),
                )
                .await?;
                prompt = json!({
                    "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
                    "parts": [{"type": "text", "text": factory_native::worker_protocol::structured_repair_message(&detail)}]
                });
                continue;
            }
            Err(error @ StructuredOutputError::Exhausted { .. }) => {
                return Err(format!(
                    "AGENT_OUTPUT_INVALID: provider structured output rejected: {error}"
                )
                .into());
            }
        };
        match action {
            ProviderAction::Final { files, explanation } => {
                if !read_only && !written && files.is_empty() {
                    post_final_nudge(
                        context,
                        "empty-final",
                        "no file has been written; an empty final response cannot create a candidate",
                    )
                    .await?;
                    progress.observe_final_nudge();
                    prompt = json!({
                        "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
                        "parts": [{"type": "text", "text": factory_native::worker_protocol::empty_final_message()}]
                    });
                    continue;
                }
                if !explanation.trim().is_empty() {
                    let bounded: String = explanation.chars().take(4_000).collect();
                    post_tool_event(context, "final-explanation", "final", "RESULT", &bounded)
                        .await?;
                }
                if !files.is_empty() {
                    // Final-file vectors bypass the dynamic-write duplicate
                    // guard and success-first evidence ordering. The provider
                    // contract requires tool requests instead.
                    post_final_nudge(
                        context,
                        "final-files",
                        "final responses must use an empty files array",
                    )
                    .await?;
                    progress.observe_final_nudge();
                    prompt = json!({
                        "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
                        "parts": [{"type": "text", "text": factory_native::worker_protocol::final_files_message()}]
                    });
                    continue;
                }
                if context.enforce_check_completion
                    && let Some(failure) = complete_missing_frozen_checks(
                        context,
                        &handle,
                        &mut dependencies,
                        &mut progress,
                        &mut passed_checks,
                    )
                    .await?
                {
                    log_line!(
                        "worker: deterministic frozen check failed; feeding the failure back to the provider"
                    );
                    post_final_nudge(
                        context,
                        "incomplete-final",
                        "frozen acceptance checks failed; the Worker executed them automatically",
                    )
                    .await?;
                    progress.observe_final_nudge();
                    let instructions = missing_check_instructions(
                        &context.assignment.action_spec.checks,
                        &context.assignment.allowed_tools,
                        &passed_checks,
                    )
                    .unwrap_or_default();
                    prompt = json!({
                        "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
                        "parts": [{"type": "text", "text": format!("{failure}\n\n{instructions}")}]
                    });
                    continue;
                }
                let all_checks_passed = !context.enforce_check_completion
                    || missing_frozen_checks(
                        &context.assignment.action_spec.checks,
                        &passed_checks,
                    )
                    .is_empty();
                let candidate_ok = if read_only {
                    true
                } else {
                    candidate_allowed(TerminalCompletion::Completed, written, all_checks_passed)
                };
                if !candidate_ok {
                    return Err(
                        "provider final lacks completed terminal, write or check evidence; no candidate was created"
                            .into(),
                    );
                }
                persist_final_progress_checkpoint(context, &mut progress).await?;
                factory_native::runtime::delete_opencode_session(
                    &http,
                    context.base_url,
                    context.password,
                    context.api_directory,
                    &session_id,
                )
                .await?;
                let candidate = finalize_candidate(context, &handle, &mut dependencies).await?;
                cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
                return Ok(ProviderRun {
                    candidate,
                    provider_session_id: session_id,
                    turn_id: last_message_id,
                    usage,
                    final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
                    salvage: None,
                });
            }
            ProviderAction::ToolRequest {
                call_id,
                tool,
                path,
                content,
                argv,
                timeout_secs,
                query,
                edits,
                from,
                to,
                arguments,
            } => {
                if call_id.trim().is_empty() || !call_ids.insert(call_id.clone()) {
                    return Err("provider tool call id is empty or duplicated".into());
                }
                post_tool_event(context, &call_id, &tool, "REQUEST", "tool requested").await?;
                let state = provider_state(context).await?;
                if state == "CANCEL_REQUESTED" {
                    let _ = factory_native::runtime::request_opencode_abort(
                        &http,
                        context.base_url,
                        context.password,
                        context.api_directory,
                        &session_id,
                    )
                    .await;
                    let _ = factory_native::runtime::delete_opencode_session(
                        &http,
                        context.base_url,
                        context.password,
                        context.api_directory,
                        &session_id,
                    )
                    .await;
                    return Err("provider cancellation was requested".into());
                }
                let Some(definition) = definitions.iter().find(|definition| definition.id == tool)
                else {
                    let reason = format!("tool {tool} is not authorized");
                    post_tool_event(context, &call_id, &tool, "DENY", &reason).await?;
                    context_runtime.push_tool_result(&call_id, &reason);
                    prompt = tool_result(
                        context.assignment.provider.as_str(),
                        context.assignment.model.as_str(),
                        &call_id,
                        "denied",
                        &reason,
                        None,
                    );
                    continue;
                };
                if definition.kind == factory_native::tool_registry::ToolKind::GatewayCall {
                    let (success, result) =
                        call_gateway_tool(context, &call_id, &arguments).await?;
                    context_runtime.push_tool_result(&call_id, &result);
                    prompt = tool_result(
                        context.assignment.provider.as_str(),
                        context.assignment.model.as_str(),
                        &call_id,
                        if success { "ok" } else { "error" },
                        &result,
                        None,
                    );
                    continue;
                }
                let input = ToolCallInput {
                    path,
                    content,
                    argv,
                    timeout_secs,
                    query,
                    edits,
                    from,
                    to,
                    arguments: *arguments,
                };
                let call = match validate_tool_call(context, definition, &input) {
                    Ok(call) => call,
                    Err(reason) => {
                        post_tool_event(context, &call_id, &tool, "DENY", &reason).await?;
                        context_runtime.push_tool_result(&call_id, &reason);
                        prompt = tool_result(
                            context.assignment.provider.as_str(),
                            context.assignment.model.as_str(),
                            &call_id,
                            "denied",
                            &reason,
                            None,
                        );
                        continue;
                    }
                };
                match call {
                    ToolCall::RunCommand { argv, .. } => {
                        let check = context
                            .assignment
                            .action_spec
                            .checks
                            .iter()
                            .find(|check| check.command == argv)
                            .ok_or_else(|| {
                                "command does not match a frozen acceptance check".to_string()
                            })?;
                        let check_id = check.id.clone();
                        let timeout_secs = effective_check_timeout(context, check)?;
                        post_tool_event(
                            context,
                            &call_id,
                            &tool,
                            "ALLOW",
                            "frozen check authorized",
                        )
                        .await?;
                        ensure_dependencies(context, &handle, &mut dependencies).await?;
                        let target = check_execution_target(context, check)?;
                        let result = if let (Some(target), Some(execution)) = (
                            target.as_ref(),
                            context.assignment.environment_execution.as_ref(),
                        ) {
                            let environment_check =
                                factory_native::runtime_broker::EnvironmentCheckSpec {
                                    check_id: target.check_id.clone(),
                                    description: target.description.clone(),
                                    argv: target.argv.clone(),
                                    cwd: target.cwd.clone(),
                                    timeout_secs: target.timeout_secs,
                                    expect_exit: target.expect_exit,
                                };
                            match supervisor_environment_check(
                                context,
                                &handle.workspace_id,
                                &handle.capability,
                                execution,
                                &environment_check,
                                &target.environment_revision_sha256,
                                target.environment_revision_seq,
                                &target.tool_store_paths,
                            )
                            .await
                            {
                                Ok(result) => Ok((
                                    result.exit_code,
                                    result.stdout,
                                    result.stderr,
                                    result.stdout_truncated || result.stderr_truncated,
                                )),
                                Err(error) => Err(error),
                            }
                        } else if target.is_some() {
                            #[cfg(all(feature = "test-support", not(test)))]
                            {
                                supervisor_run(
                                    context,
                                    &handle.workspace_id,
                                    &handle.capability,
                                    None,
                                    &argv,
                                    timeout_secs,
                                )
                                .await
                                .map(|result| {
                                    (
                                        result.exit_code,
                                        result.stdout,
                                        result.stderr,
                                        result.stdout_truncated || result.stderr_truncated,
                                    )
                                })
                            }
                            #[cfg(not(all(feature = "test-support", not(test))))]
                            {
                                Err(format!(
                                    "ENVIRONMENT_PLAN_REQUIRED: check {check_id} requires the Campaign environment binding"
                                )
                                .into())
                            }
                        } else {
                            supervisor_run(
                                context,
                                &handle.workspace_id,
                                &handle.capability,
                                None,
                                &argv,
                                timeout_secs,
                            )
                            .await
                            .map(|result| {
                                (
                                    result.exit_code,
                                    result.stdout,
                                    result.stderr,
                                    result.stdout_truncated || result.stderr_truncated,
                                )
                            })
                        };
                        match result {
                            Ok((exit_code, stdout, stderr, output_truncated)) => {
                                let receipt = post_check_result(
                                    context,
                                    &call_id,
                                    &argv,
                                    &progress.candidate_digest(),
                                    exit_code,
                                    None,
                                )
                                .await?;
                                progress.observe_check(&receipt);
                                if receipt.outcome == "PASS" {
                                    passed_checks.insert(check_id);
                                }
                                let status = if receipt.outcome == "PASS" {
                                    "ok"
                                } else {
                                    "failed"
                                };
                                let diagnostic = frozen_check_tool_diagnostic(
                                    &check.description,
                                    exit_code,
                                    check.expect_exit,
                                    &stdout,
                                    &stderr,
                                    output_truncated,
                                );
                                context_runtime.push_tool_result(&call_id, &diagnostic);
                                prompt = tool_result(
                                    context.assignment.provider.as_str(),
                                    context.assignment.model.as_str(),
                                    &call_id,
                                    status,
                                    &diagnostic,
                                    exit_code,
                                );
                            }
                            Err(error) => {
                                let detail = format!("command failed: {error}");
                                post_tool_event(
                                    context,
                                    &call_id,
                                    &tool,
                                    "ERROR",
                                    &detail.chars().take(800).collect::<String>(),
                                )
                                .await?;
                                context_runtime.push_tool_result(&call_id, &detail);
                                prompt = tool_result(
                                    context.assignment.provider.as_str(),
                                    context.assignment.model.as_str(),
                                    &call_id,
                                    "failed",
                                    &error.to_string(),
                                    None,
                                );
                            }
                        }
                    }
                    ToolCall::InstallTool { request } => {
                        post_tool_event(
                            context,
                            &call_id,
                            &tool,
                            "ALLOW",
                            "bounded environment tool install requested",
                        )
                        .await?;
                        let outcome =
                            match install_environment_tool(context, &call_id, &request).await {
                                Ok(outcome) => outcome,
                                Err(error) => ToolCallOutcome::failed(format!(
                                    "ENVIRONMENT_TOOL_INSTALL_FAILED: {error}"
                                )),
                            };
                        if outcome.success {
                            passed_checks.clear();
                            post_tool_event(
                                context,
                                &call_id,
                                &tool,
                                "RESULT",
                                &outcome.result.chars().take(800).collect::<String>(),
                            )
                            .await?;
                        }
                        context_runtime.push_tool_result(&call_id, &outcome.result);
                        prompt = tool_result(
                            context.assignment.provider.as_str(),
                            context.assignment.model.as_str(),
                            &call_id,
                            outcome.status,
                            &outcome.result,
                            outcome.exit_code,
                        );
                    }
                    ToolCall::GatewayCall { .. } => unreachable!("gateway_call handled above"),
                    other => {
                        let outcome = execute_workspace_tool_call(
                            context,
                            &handle,
                            &call_id,
                            &tool,
                            &other,
                            &mut progress,
                            &mut written,
                            &mut passed_checks,
                        )
                        .await?;
                        context_runtime.push_tool_result(&call_id, &outcome.result);
                        prompt = tool_result(
                            context.assignment.provider.as_str(),
                            context.assignment.model.as_str(),
                            &call_id,
                            outcome.status,
                            &outcome.result,
                            outcome.exit_code,
                        );
                    }
                }
            }
        }
    }
}

fn codex_upstream_tools(
    definitions: &[factory_native::tool_registry::ToolDefinition],
) -> Vec<Value> {
    definitions
        .iter()
        .map(|definition| {
            json!({
                "type": "function",
                "name": definition.id,
                "description": definition.description,
                "parameters": definition.argument_schema,
                "strict": false
            })
        })
        .collect()
}

fn codex_dynamic_tools(context: &ProviderContext<'_>) -> Result<Vec<DynamicToolSpec>, String> {
    let definitions = assignment_tool_definitions(context.assignment)?;
    let available_gateway = context
        .assignment
        .gateway_tools
        .iter()
        .map(|tool| format!("{} (read-only={}): {}", tool.id, tool.read_only, tool.hint))
        .collect::<Vec<_>>()
        .join("; ");
    Ok(definitions
        .into_iter()
        .map(|definition| {
            let description =
                if definition.kind == factory_native::tool_registry::ToolKind::GatewayCall {
                    format!(
                        "{} Available gateway tools: {available_gateway}",
                        definition.description
                    )
                } else {
                    definition.description.clone()
                };
            DynamicToolSpec::Function {
                name: definition.id,
                description,
                input_schema: definition.argument_schema,
            }
        })
        .collect())
}

fn codex_prompt(context: &ProviderContext<'_>) -> Result<String, Box<dyn std::error::Error>> {
    validate_assignment_contract(context.assignment)?;
    let source_context = load_source_context(
        &context.assignment.repository,
        &context.assignment.action_spec.base_commit,
        &context.assignment.action_spec.allowed_paths,
        &context.assignment.action_spec.excluded_paths,
        &context.assignment.action_spec.objective,
        &context.assignment.action_spec.checks,
    )?;
    let provider_tools = provider_allowed_tools(context.assignment);
    let operational = operational_context(
        context.assignment,
        &provider_tools,
        source_context.as_slice(),
    );
    let mut prompt = factory_native::worker_protocol::codex_system_prompt(
        &context.assignment.prompt_bundle,
        &operational,
    )?;
    let gateway = gateway_prompt_instruction(context.assignment);
    if !gateway.is_empty() {
        prompt.push_str(&gateway);
    }
    Ok(prompt)
}

fn codex_usage(total: &factory_native::protocol::TokenUsageBreakdown) -> ProviderUsage {
    let input = total.input_tokens;
    let output = total.output_tokens;
    let total_tokens = total.total_tokens.max(input.saturating_add(output));
    let input_rate = env::var("FACTORY_PROVIDER_CODEX_INPUT_COST_MICROS_PER_MILLION")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0);
    let output_rate = env::var("FACTORY_PROVIDER_CODEX_OUTPUT_COST_MICROS_PER_MILLION")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0);
    let (cost_micros, known) = match (input_rate, output_rate) {
        (Some(input_rate), Some(output_rate)) => (
            input
                .saturating_mul(input_rate)
                .saturating_div(1_000_000)
                .saturating_add(output.saturating_mul(output_rate).saturating_div(1_000_000)),
            true,
        ),
        _ => (0, false),
    };
    ProviderUsage {
        input_tokens: input,
        output_tokens: output,
        total_tokens,
        cost_micros,
        known,
    }
}

fn bounded_tool_text(value: &str) -> String {
    value.chars().take(8_000).collect()
}

/// The tool result an Implementer sees. The frozen check description is always
/// present, even when the command writes nothing to stdout/stderr.
fn frozen_check_tool_diagnostic(
    description: &str,
    exit_code: Option<i32>,
    expect_exit: i32,
    stdout: &str,
    stderr: &str,
    truncated: bool,
) -> String {
    let description: String = description.chars().take(500).collect();
    let mut text = format!(
        "check: {description}\nexit={exit_code:?} (expected {expect_exit}){}",
        if truncated { "\noutput truncated" } else { "" }
    );
    text.push_str(&format!("\nstdout:\n{stdout}\nstderr:\n{stderr}"));
    bounded_tool_text(&text)
}

struct CodexToolState {
    call_ids: std::collections::BTreeSet<String>,
    passed_checks: std::collections::BTreeSet<String>,
    written: bool,
    dependencies: DependencyAcquisitionState,
}

#[allow(clippy::too_many_arguments)]
async fn execute_codex_tool(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    call_id: &str,
    tool: &str,
    input: &ToolCallInput,
    tool_state: &mut CodexToolState,
    progress: &mut TurnProgress,
    deadline: tokio::time::Instant,
) -> Result<(bool, String), Box<dyn std::error::Error>> {
    if call_id.trim().is_empty() || !tool_state.call_ids.insert(call_id.to_owned()) {
        return Ok((false, "duplicate or empty dynamic tool call id".into()));
    }
    let definitions = assignment_tool_definitions(context.assignment)
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
    let Some(definition) = definitions.iter().find(|definition| definition.id == tool) else {
        let reason = format!("tool {tool} is not authorized");
        post_tool_event(context, call_id, tool, "DENY", &reason).await?;
        return Ok((false, reason));
    };
    if definition.kind == factory_native::tool_registry::ToolKind::GatewayCall {
        post_tool_event(context, call_id, tool, "REQUEST", "dynamic tool requested").await?;
        let state = provider_state(context).await?;
        if state == "CANCEL_REQUESTED" {
            post_tool_event(
                context,
                call_id,
                tool,
                "DENY",
                "provider cancellation was requested",
            )
            .await?;
            return Ok((false, "provider cancellation was requested".into()));
        }
        return call_gateway_tool(context, call_id, &input.arguments).await;
    }
    if definition.kind == factory_native::tool_registry::ToolKind::InstallTool {
        let call = match validate_tool_call(context, definition, input) {
            Ok(call) => call,
            Err(reason) => {
                post_tool_event(context, call_id, tool, "DENY", &reason).await?;
                return Ok((false, reason));
            }
        };
        post_tool_event(context, call_id, tool, "REQUEST", "dynamic tool requested").await?;
        let ToolCall::InstallTool { request } = call else {
            return Ok((false, "install_tool arguments are invalid".into()));
        };
        if provider_state(context).await? == "CANCEL_REQUESTED" {
            post_tool_event(
                context,
                call_id,
                tool,
                "DENY",
                "provider cancellation was requested",
            )
            .await?;
            return Ok((false, "provider cancellation was requested".into()));
        }
        post_tool_event(
            context,
            call_id,
            tool,
            "ALLOW",
            "bounded environment tool install requested",
        )
        .await?;
        let outcome = match install_environment_tool(context, call_id, &request).await {
            Ok(outcome) => outcome,
            Err(error) => {
                ToolCallOutcome::failed(format!("ENVIRONMENT_TOOL_INSTALL_FAILED: {error}"))
            }
        };
        if outcome.success {
            tool_state.passed_checks.clear();
            post_tool_event(
                context,
                call_id,
                tool,
                "RESULT",
                &outcome.result.chars().take(800).collect::<String>(),
            )
            .await?;
        }
        return Ok((outcome.success, outcome.result));
    }
    if definition.kind == factory_native::tool_registry::ToolKind::RunCommand {
        let call = match validate_tool_call(context, definition, input) {
            Ok(call) => call,
            Err(reason) => {
                post_tool_event(context, call_id, tool, "DENY", &reason).await?;
                return Ok((false, reason));
            }
        };
        post_tool_event(context, call_id, tool, "REQUEST", "dynamic tool requested").await?;
        let ToolCall::RunCommand { argv, .. } = call else {
            return Ok((false, "run_command arguments are invalid".into()));
        };
        let state = provider_state(context).await?;
        if state == "CANCEL_REQUESTED" {
            post_tool_event(
                context,
                call_id,
                tool,
                "DENY",
                "provider cancellation was requested",
            )
            .await?;
            return Ok((false, "provider cancellation was requested".into()));
        }
        let check = context
            .assignment
            .action_spec
            .checks
            .iter()
            .find(|check| check.command == argv)
            .ok_or_else(|| "command does not match a frozen acceptance check".to_string())?;
        let check_id = check.id.clone();
        let timeout_secs = effective_check_timeout(context, check)?;
        post_tool_event(context, call_id, tool, "ALLOW", "frozen check authorized").await?;
        ensure_dependencies(context, handle, &mut tool_state.dependencies).await?;
        let target = check_execution_target(context, check)?;
        let run = tokio::time::timeout_at(deadline, async {
            if let (Some(target), Some(execution)) = (
                target.as_ref(),
                context.assignment.environment_execution.as_ref(),
            ) {
                let environment_check =
                    factory_native::runtime_broker::EnvironmentCheckSpec {
                        check_id: target.check_id.clone(),
                        description: target.description.clone(),
                        argv: target.argv.clone(),
                        cwd: target.cwd.clone(),
                        timeout_secs: target.timeout_secs,
                        expect_exit: target.expect_exit,
                    };
                let result = supervisor_environment_check(
                    context,
                    &handle.workspace_id,
                    &handle.capability,
                    execution,
                    &environment_check,
                    &target.environment_revision_sha256,
                    target.environment_revision_seq,
                    &target.tool_store_paths,
                )
                .await?;
                Ok::<_, Box<dyn std::error::Error>>((
                    result.exit_code,
                    result.stdout,
                    result.stderr,
                    result.stdout_truncated || result.stderr_truncated,
                ))
            } else if target.is_some() {
                #[cfg(all(feature = "test-support", not(test)))]
                {
                    let result = supervisor_run(
                        context,
                        &handle.workspace_id,
                        &handle.capability,
                        None,
                        &argv,
                        timeout_secs,
                    )
                    .await?;
                    Ok::<_, Box<dyn std::error::Error>>((
                        result.exit_code,
                        result.stdout,
                        result.stderr,
                        result.stdout_truncated || result.stderr_truncated,
                    ))
                }
                #[cfg(not(all(feature = "test-support", not(test))))]
                {
                    Err(format!(
                        "ENVIRONMENT_PLAN_REQUIRED: check {check_id} requires the Campaign environment binding"
                    )
                    .into())
                }
            } else {
                let result = supervisor_run(
                    context,
                    &handle.workspace_id,
                    &handle.capability,
                    None,
                    &argv,
                    timeout_secs,
                )
                .await?;
                Ok::<_, Box<dyn std::error::Error>>((
                    result.exit_code,
                    result.stdout,
                    result.stderr,
                    result.stdout_truncated || result.stderr_truncated,
                ))
            }
        })
        .await;
        return match run {
            Ok(Ok((exit_code, stdout, stderr, truncated))) => {
                let receipt = post_check_result(
                    context,
                    call_id,
                    &argv,
                    &progress.candidate_digest(),
                    exit_code,
                    None,
                )
                .await?;
                progress.observe_check(&receipt);
                if receipt.outcome == "PASS" {
                    tool_state.passed_checks.insert(check_id);
                }
                Ok((
                    receipt.outcome == "PASS",
                    frozen_check_tool_diagnostic(
                        &check.description,
                        exit_code,
                        check.expect_exit,
                        &stdout,
                        &stderr,
                        truncated,
                    ),
                ))
            }
            Ok(Err(error)) => {
                post_tool_event(context, call_id, tool, "ERROR", "command failed").await?;
                Ok((
                    false,
                    bounded_tool_text(&format!("command failed: {error}")),
                ))
            }
            Err(_) => {
                post_tool_event(context, call_id, tool, "ERROR", "tool operation timed out")
                    .await?;
                Err("provider deadline exceeded".into())
            }
        };
    }
    post_tool_event(context, call_id, tool, "REQUEST", "dynamic tool requested").await?;
    let state = provider_state(context).await?;
    if state == "CANCEL_REQUESTED" {
        post_tool_event(
            context,
            call_id,
            tool,
            "DENY",
            "provider cancellation was requested",
        )
        .await?;
        return Ok((false, "provider cancellation was requested".into()));
    }
    let call = match validate_tool_call(context, definition, input) {
        Ok(call) => call,
        Err(reason) => {
            post_tool_event(context, call_id, tool, "DENY", &reason).await?;
            return Ok((false, bounded_tool_text(&reason)));
        }
    };
    let outcome = execute_workspace_tool_call(
        context,
        handle,
        call_id,
        tool,
        &call,
        progress,
        &mut tool_state.written,
        &mut tool_state.passed_checks,
    )
    .await?;
    Ok((outcome.success, outcome.result))
}

fn dynamic_tool_input(arguments: &Value) -> Result<ToolCallInput, String> {
    let normalized = match arguments {
        Value::Object(_) => arguments.clone(),
        Value::String(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| "dynamic tool arguments must be a JSON object".to_string())?,
        _ => return Err("dynamic tool arguments must be a JSON object".into()),
    };
    Ok(ToolCallInput {
        arguments: normalized,
        ..ToolCallInput::default()
    })
}

async fn run_codex_tool_loop(
    context: &ProviderContext<'_>,
    rpc: &mut JsonRpc<tokio::process::ChildStdout, tokio::process::ChildStdin>,
) -> Result<ProviderRun, Box<dyn std::error::Error>> {
    validate_assignment_contract(context.assignment)?;
    rpc.initialize("software_factory", "Software Factory", "0.1.0", true)
        .await?;
    if env::var("FACTORY_CODEX_REQUIRE_MODEL_LIST").ok().as_deref() != Some("0") {
        let models = rpc.request("model/list", json!({})).await?;
        let available = models
            .get("data")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.iter().any(|item| {
                    item.get("id").and_then(Value::as_str)
                        == Some(context.assignment.model.as_str())
                })
            });
        if !available {
            return Err(format!(
                "Codex model {:?} is not available in model/list",
                context.assignment.model
            )
            .into());
        }
    }
    let allocation = WorkspaceAllocation {
        attempt_id: context.assignment.lease.attempt_id.clone(),
        repository: context.assignment.repository.clone(),
        base_commit: context.assignment.action_spec.base_commit.clone(),
        generation: context.assignment.lease.generation,
        action_spec_sha256: context.assignment.action_spec_sha256.clone(),
        attempt_grant: context.assignment.attempt_grant.clone(),
    };
    let response = context
        .supervisor
        .client
        .post(context.supervisor.base.join("v1/workspaces")?)
        .bearer_auth(&context.supervisor.token)
        .json(&allocation)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(supervisor_allocation_error(
            response,
            "provider workspace allocation",
            &context.assignment.lease.attempt_id,
        )
        .await
        .into());
    }
    let handle: WorkspaceHandle = response.json().await?;
    let prompt_text = match codex_prompt(context) {
        Ok(prompt) => prompt,
        Err(error) => {
            return Err(cleanup_after_failure(
                context.supervisor,
                &handle.workspace_id,
                &handle.capability,
                error.to_string(),
            )
            .await);
        }
    };
    let definitions = assignment_tool_definitions(context.assignment)
        .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
    let read_only = !assignment_has_write_effect(&definitions);
    let thread = match rpc
        .start_thread(ThreadStartParams {
            cwd: "/session".into(),
            approval_policy: factory_native::protocol::DenyApprovalPolicy::Never,
            sandbox: Some(factory_native::protocol::ReadOnlySandbox::ReadOnly),
            permissions: None,
            model: Some(context.assignment.model.clone()),
            model_provider: Some("factory".into()),
            ephemeral: Some(true),
            dynamic_tools: Some(
                codex_dynamic_tools(context)
                    .map_err(|error| -> Box<dyn std::error::Error> { error.into() })?,
            ),
            base_instructions: Some(
                factory_native::worker_protocol::codex_base_instructions().into(),
            ),
            developer_instructions: None,
            allow_provider_model_fallback: Some(false),
        })
        .await
    {
        Ok(thread) => thread,
        Err(error) => {
            return Err(cleanup_after_failure(
                context.supervisor,
                &handle.workspace_id,
                &handle.capability,
                error.to_string(),
            )
            .await);
        }
    };
    let thread_id = thread.thread.id.clone();
    if let Some(model) = thread.model.as_deref()
        && model != context.assignment.model
    {
        return Err(cleanup_after_failure(
            context.supervisor,
            &handle.workspace_id,
            &handle.capability,
            format!(
                "Codex thread model mismatch: requested {:?}, received {model:?}",
                context.assignment.model
            ),
        )
        .await);
    }
    if let Some(provider) = thread.model_provider.as_deref()
        && provider != "factory"
    {
        return Err(cleanup_after_failure(
            context.supervisor,
            &handle.workspace_id,
            &handle.capability,
            format!("Codex thread provider mismatch: {provider:?}"),
        )
        .await);
    }
    if let Ok(mut session) = context.provider_session.lock() {
        *session = Some(thread_id.clone());
    }
    let active_result: Result<Value, Box<dyn std::error::Error>> = async {
        Ok(context
            .client
            .post(context.core.join("worker/provider_active")?)
            .bearer_auth(context.session_token)
            .json(&json!({
                "session_record_id": context.session_record_id,
                "worker_id": context.worker_id,
                "generation": context.assignment.lease.generation,
                "provider_session_id": thread_id,
                "provider_directory": context.directory
            }))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    .await;
    let active = match active_result {
        Ok(active) => active,
        Err(error) => {
            return Err(cleanup_after_failure(
                context.supervisor,
                &handle.workspace_id,
                &handle.capability,
                error.to_string(),
            )
            .await);
        }
    };
    if active.get("state").and_then(Value::as_str) != Some("ACTIVE") {
        return Err(cleanup_after_failure(
            context.supervisor,
            &handle.workspace_id,
            &handle.capability,
            "Core did not bind the Codex provider session as ACTIVE".into(),
        )
        .await);
    }
    let mut prompt = prompt_text;
    let operations = operation_limits(context)?;
    let tool_timeout = Duration::from_secs(u64::from(operations.tool_call_timeout_secs.get()));
    let mut usage = ProviderUsage::default();
    let mut usage_before = factory_native::protocol::TokenUsageBreakdown {
        cached_input_tokens: 0,
        input_tokens: 0,
        output_tokens: 0,
        reasoning_output_tokens: 0,
        total_tokens: 0,
    };
    let mut tool_state = CodexToolState {
        call_ids: std::collections::BTreeSet::new(),
        passed_checks: std::collections::BTreeSet::new(),
        written: false,
        dependencies: DependencyAcquisitionState::default(),
    };
    let mut last_turn_id = String::new();
    let mut active_reservation: Option<String> = None;
    let mut structured_output = StructuredOutputRepair::new(MAX_STRUCTURED_REPAIRS)?;
    let mut progress = TurnProgress::new(context);
    let mut context_runtime = WorkerContextRuntime::new(
        provider_context_policy(context.assignment),
        worker_context_facts(
            context.assignment,
            &progress,
            &handle,
            &tool_state.passed_checks,
        ),
    );
    let result: Result<ProviderRun, Box<dyn std::error::Error>> = async {
        loop {
            if let Some(request) = progress.checkpoint_request() {
                let response = submit_progress_checkpoint(
                    context.client,
                    context.core,
                    context.session_token,
                    context.worker_id,
                    context.assignment,
                    &request,
                )
                .await?;
                if let Some(halt) =
                    WorkerProgressHalt::from_response(&progress.work_item_id, &response)
                {
                    match finalize_stagnant_candidate(
                        context,
                        &handle,
                        &mut tool_state.dependencies,
                        &mut progress,
                        &mut tool_state.passed_checks,
                        tool_state.written,
                        halt,
                        usage,
                        thread_id.clone(),
                        last_turn_id.clone(),
                        ProviderSessionCleanup::Codex {
                            rpc,
                            thread_id: &thread_id,
                        },
                    )
                    .await?
                    {
                        StagnationSalvage::Finalized(run) => return Ok(*run),
                        StagnationSalvage::Halted(halt) => {
                            return Err(Box::new(halt) as Box<dyn std::error::Error>);
                        }
                    }
                }
            }
            progress.begin_turn();
            let mut outbound_prompt = prompt.clone();
            append_codex_context_note(&mut outbound_prompt, context_runtime.active_prompt_note());
            let turn = if context.turn_policy.is_some() {
                let turn = authorize_provider_turn(context, &json!({"text": outbound_prompt.clone()}))
                    .await?;
                active_reservation = Some(turn.reservation_id.clone());
                Some(turn)
            } else {
                None
            };
            if provider_state(context).await? == "CANCEL_REQUESTED" {
                if let Some(turn) = &turn {
                    release_provider_turn(context, &turn.reservation_id).await;
                }
                return Err("provider cancellation was requested".into());
            }
            let started = match rpc
                .start_turn(TurnStartParams {
                    thread_id: thread_id.clone(),
                    input: vec![UserInput::Text {
                        text: outbound_prompt.clone(),
                    }],
                    approval_policy: factory_native::protocol::DenyApprovalPolicy::Never,
                    sandbox_policy: TurnSandboxPolicy::ReadOnly { network_access: false },
                    model: Some(context.assignment.model.clone()),
                    effort: Some("medium".into()),
                    output_schema: None,
                })
                .await
            {
                Ok(started) => started,
                Err(error) => {
                    if let Some(turn) = &turn {
                        release_provider_turn(context, &turn.reservation_id).await;
                    }
                    return Err(error.into());
                }
            };
            let turn_id = started.turn.id.clone();
            last_turn_id = turn_id.clone();
            let mut final_text: Option<String> = None;
            let mut usage_after: Option<factory_native::protocol::TokenUsageBreakdown> = None;
            let mut last_state_check = tokio::time::Instant::now();
            loop {
                // One-second polling is a cancellation/liveness check, not a
                // total turn deadline. A healthy slow provider keeps running.
                let event = match tokio::time::timeout(
                    Duration::from_secs(1),
                    rpc.next_event(),
                )
                .await
                {
                    Ok(Ok(event)) => event,
                    Ok(Err(error)) => {
                        if let Some(turn) = &turn {
                            release_provider_turn(context, &turn.reservation_id).await;
                        }
                        return Err(error.into());
                    }
                    Err(_) => {
                        if provider_state(context).await? == "CANCEL_REQUESTED" {
                            let _ = rpc.interrupt_turn(&thread_id, &turn_id).await;
                            if let Some(turn) = &turn {
                                release_provider_turn(context, &turn.reservation_id).await;
                            }
                            return Err("provider cancellation was requested".into());
                        }
                        continue;
                    }
                };
                if last_state_check.elapsed() >= Duration::from_secs(1) {
                    last_state_check = tokio::time::Instant::now();
                    if provider_state(context).await? == "CANCEL_REQUESTED" {
                        let _ = rpc.interrupt_turn(&thread_id, &turn_id).await;
                        if let Some(turn) = &turn {
                            release_provider_turn(context, &turn.reservation_id).await;
                        }
                        return Err("provider cancellation was requested".into());
                    }
                }
                match event {
                    RpcEvent::ServerRequest(request) => {
                        let factory_native::protocol::RpcServerRequest { id, method, params } =
                            request;
                        if method == "item/tool/call" {
                            let call: DynamicToolCallParams = serde_json::from_value(params)?;
                            if call.thread_id != thread_id
                                || call.turn_id != turn_id
                                || call.namespace.is_some()
                            {
                                rpc.respond_error(id, -32602, "dynamic tool identity mismatch")
                                    .await?;
                                return Err("Codex dynamic tool identity mismatch".into());
                            }
                            let input = dynamic_tool_input(&call.arguments).map_err(
                                |error| -> Box<dyn std::error::Error> { error.into() },
                            )?;
                            let (success, text) = execute_codex_tool(
                                context,
                                &handle,
                                &call.call_id,
                                &call.tool,
                                &input,
                                &mut tool_state,
                                &mut progress,
                                tokio::time::Instant::now() + tool_timeout,
                            )
                            .await?;
                            context_runtime.push_tool_result(&call.call_id, &text);
                            rpc.respond(
                                id,
                                serde_json::to_value(DynamicToolCallResult {
                                    content_items: vec![DynamicToolContentItem::InputText {
                                        text,
                                    }],
                                    success,
                                })?,
                            )
                            .await?;
                        } else {
                            rpc.respond_error(id, -32601, "unsupported server request")
                                .await?;
                            return Err(format!(
                                "Codex requested unsupported server method {method:?}"
                            )
                            .into());
                        }
                    }
                    RpcEvent::Notification(notification) => match notification.method.as_str() {
                        "item/started" | "item/completed" => {
                            if notification
                                .params
                                .get("threadId")
                                .and_then(Value::as_str)
                                != Some(thread_id.as_str())
                                || notification
                                    .params
                                    .get("turnId")
                                    .and_then(Value::as_str)
                                    != Some(turn_id.as_str())
                            {
                                continue;
                            }
                            let item_type = notification
                                .params
                                .pointer("/item/type")
                                .and_then(Value::as_str)
                                .unwrap_or_default();
                            if !matches!(
                                item_type,
                                "agentMessage" | "reasoning" | "plan" | "dynamicToolCall" | "userMessage"
                            ) {
                                return Err(format!(
                                    "Codex emitted non-mediated item type {item_type:?}; failing closed"
                                )
                                .into());
                            }
                            if notification.method == "item/completed"
                                && notification
                                    .params
                                    .pointer("/item/type")
                                    .and_then(Value::as_str)
                                    == Some("agentMessage")
                                && let Some(text) = notification
                                    .params
                                    .pointer("/item/text")
                                    .and_then(Value::as_str)
                            {
                                final_text = Some(text.to_owned());
                            }
                        }
                        "thread/tokenUsage/updated" => {
                            let usage: ThreadTokenUsageUpdatedParams =
                                serde_json::from_value(notification.params)?;
                            if usage.thread_id != thread_id
                                || usage
                                    .turn_id
                                    .as_deref()
                                    .is_some_and(|notification_turn| notification_turn != turn_id)
                            {
                                continue;
                            }
                            usage_after = Some(usage.token_usage.total().clone());
                        }
                        "turn/completed" => {
                            let thread = notification
                                .params
                                .get("threadId")
                                .and_then(Value::as_str);
                            let turn_identity = notification
                                .params
                                .pointer("/turn/id")
                                .and_then(Value::as_str);
                            let status = notification
                                .params
                                .pointer("/turn/status")
                                .and_then(Value::as_str);
                            if thread != Some(thread_id.as_str())
                                || turn_identity != Some(turn_id.as_str())
                            {
                                return Err("Codex turn completion identity mismatch".into());
                            }
                            if let Some(items) = notification
                                .params
                                .pointer("/turn/items")
                                .and_then(Value::as_array)
                            {
                                for item in items {
                                    let item_type = item
                                        .get("type")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default();
                                    if !matches!(
                                        item_type,
                                        "agentMessage"
                                            | "reasoning"
                                            | "plan"
                                            | "dynamicToolCall"
                                            | "userMessage"
                                    ) {
                                        return Err(format!(
                                            "Codex turn contained non-mediated item type {item_type:?}; failing closed"
                                        )
                                        .into());
                                    }
                                }
                            }
                            if status != Some("completed") {
                                if let Some(turn) = &turn {
                                    release_provider_turn(context, &turn.reservation_id).await;
                                }
                                let detail = notification
                                    .params
                                    .pointer("/turn/error")
                                    .map(Value::to_string)
                                    .map(|detail| detail.chars().take(512).collect::<String>())
                                    .unwrap_or_default();
                                return Err(format!(
                                    "Codex turn terminal status is {status:?}: {detail}"
                                )
                                .into());
                            }
                            break;
                        }
                        _ => {}
                    },
                }
            }
            let turn_usage = match usage_after {
                Some(after) => {
                    let input = after.input_tokens.saturating_sub(usage_before.input_tokens);
                    let output = after.output_tokens.saturating_sub(usage_before.output_tokens);
                    let total = after.total_tokens.saturating_sub(usage_before.total_tokens);
                    usage_before = after;
                    codex_usage(&factory_native::protocol::TokenUsageBreakdown {
                        cached_input_tokens: 0,
                        input_tokens: input,
                        output_tokens: output,
                        reasoning_output_tokens: 0,
                        total_tokens: total,
                    })
                }
                None => ProviderUsage::default(),
            };
            if let Some(turn) = &turn {
                settle_provider_turn(context, &turn.reservation_id, &turn_usage).await?;
                active_reservation = None;
            }
            usage.input_tokens = usage.input_tokens.saturating_add(turn_usage.input_tokens);
            usage.output_tokens = usage.output_tokens.saturating_add(turn_usage.output_tokens);
            usage.total_tokens = usage.total_tokens.saturating_add(turn_usage.total_tokens);
            usage.cost_micros = usage.cost_micros.saturating_add(turn_usage.cost_micros);
            usage.known = usage.known || turn_usage.known;
            if let Ok(mut tracker) = context.usage_tracker.lock() {
                *tracker = usage;
            }
            let context_observation = context_runtime.observe_turn(
                worker_context_facts(
                    context.assignment,
                    &progress,
                    &handle,
                    &tool_state.passed_checks,
                ),
                provider_context_window_tokens(context.assignment),
                (turn_usage.input_tokens > 0).then_some(turn_usage.input_tokens),
                outbound_prompt
                    .len()
                    .saturating_add(final_text.as_ref().map_or(0, String::len)),
            );
            post_worker_context_events(context, &context_observation.events).await?;
            if let Some(error) = context_observation.error {
                return Err(format!("context handler: {error}").into());
            }
            let Some(text) = final_text else {
                post_final_nudge(
                    context,
                    "missing-codex-final",
                    "Codex returned no final JSON object",
                )
                .await?;
                progress.observe_final_nudge();
                prompt = factory_native::worker_protocol::missing_final_message().into();
                continue;
            };
            let action = match decode_structured_output(&mut structured_output, || {
                extract_action_text(&text).map_err(|error| error.to_string())
            }) {
                Ok(action) => action,
                Err(StructuredOutputError::Repair {
                    attempt,
                    max_repairs,
                    detail,
                }) => {
                    post_final_nudge(
                        context,
                        "invalid-codex-final",
                        &format!(
                            "invalid Codex final action (repair {attempt}/{max_repairs}): {detail}"
                        ),
                    )
                    .await?;
                    progress.observe_final_nudge();
                    prompt = factory_native::worker_protocol::structured_repair_message(&detail);
                    continue;
                }
                Err(error @ StructuredOutputError::Exhausted { .. }) => {
                    return Err(format!(
                        "AGENT_OUTPUT_INVALID: provider structured output rejected: {error}"
                    )
                    .into());
                }
            };
            match action {
                ProviderAction::Final { files, explanation } => {
                    if !read_only && !tool_state.written && files.is_empty() {
                        post_final_nudge(
                            context,
                            "empty-codex-final",
                            "no file has been written; an empty final response cannot create a candidate",
                        )
                        .await?;
                        progress.observe_final_nudge();
                        prompt = factory_native::worker_protocol::empty_final_message().into();
                        continue;
                    }
                    if !explanation.trim().is_empty() {
                        let bounded: String = explanation.chars().take(4_000).collect();
                        post_tool_event(context, "final-explanation", "final", "RESULT", &bounded)
                            .await?;
                    }
                    if !files.is_empty() {
                        prompt = factory_native::worker_protocol::final_files_message().into();
                        continue;
                    }
                    if context.enforce_check_completion
                        && let Some(failure) = complete_missing_frozen_checks(
                            context,
                            &handle,
                            &mut tool_state.dependencies,
                            &mut progress,
                            &mut tool_state.passed_checks,
                        )
                        .await?
                    {
                        post_final_nudge(
                            context,
                            "incomplete-final",
                            "frozen acceptance checks failed; the Worker executed them automatically",
                        )
                        .await?;
                        progress.observe_final_nudge();
                        let instructions = missing_check_instructions(
                            &context.assignment.action_spec.checks,
                            &context.assignment.allowed_tools,
                            &tool_state.passed_checks,
                        )
                        .unwrap_or_default();
                        prompt = format!("{failure}\n\n{instructions}");
                        continue;
                    }
                    persist_final_progress_checkpoint(context, &mut progress).await?;
                    let _ = tokio::time::timeout(
                        Duration::from_secs(5),
                        rpc.archive_thread(&thread_id),
                    )
                    .await;
                    let candidate = finalize_candidate(
                        context,
                        &handle,
                        &mut tool_state.dependencies,
                    )
                    .await?;
                    cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
                    return Ok(ProviderRun {
                        candidate,
                        provider_session_id: thread_id,
                        turn_id: last_turn_id.clone(),
                        usage,
                        final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
                        salvage: None,
                    });
                }
                ProviderAction::ToolRequest {
                    call_id,
                    tool,
                    path,
                    content,
                    argv,
                    timeout_secs,
                    query,
                    edits,
                    from,
                    to,
                    arguments,
                } => {
                    let input = ToolCallInput {
                        path,
                        content,
                        argv,
                        timeout_secs,
                        query,
                        edits,
                        from,
                        to,
                        arguments: *arguments,
                    };
                    let (success, result) = execute_codex_tool(
                        context,
                        &handle,
                        &call_id,
                        &tool,
                        &input,
                        &mut tool_state,
                        &mut progress,
                        tokio::time::Instant::now() + tool_timeout,
                    )
                    .await?;
                    context_runtime.push_tool_result(&call_id, &result);
                    prompt = factory_native::worker_protocol::tool_result_message(success, &result);
                }
            }
        }
    }
    .await;
    match result {
        Ok(run) => Ok(run),
        Err(error) => {
            if let Some(reservation_id) = active_reservation.as_deref() {
                release_provider_turn(context, reservation_id).await;
            }
            Err(cleanup_after_failure(
                context.supervisor,
                &handle.workspace_id,
                &handle.capability,
                error.to_string(),
            )
            .await)
        }
    }
}

fn gateway_call_arguments(arguments: &Value) -> Result<(String, Value), String> {
    let object = arguments
        .as_object()
        .ok_or("gateway_call arguments must be a JSON object")?;
    let tool = object
        .get("tool")
        .and_then(Value::as_str)
        .ok_or("gateway_call requires a tool string")?;
    if tool.trim().is_empty() || tool.len() > 128 {
        return Err("gateway_call tool identity is invalid".into());
    }
    if object.len() != 2 || !object.contains_key("arguments") {
        return Err("gateway_call requires exactly tool and arguments".into());
    }
    let tool_arguments = object
        .get("arguments")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or("gateway_call.arguments must be a JSON object")?;
    Ok((tool.to_owned(), tool_arguments))
}

async fn call_gateway_tool(
    context: &ProviderContext<'_>,
    call_id: &str,
    arguments: &Value,
) -> Result<(bool, String), Box<dyn std::error::Error>> {
    if !context
        .assignment
        .allowed_tools
        .iter()
        .any(|tool| tool == "gateway_call")
    {
        return Ok((false, "gateway_call is not authorized".into()));
    }
    let (tool, tool_arguments) = match gateway_call_arguments(arguments) {
        Ok(value) => value,
        Err(error) => {
            post_tool_event(context, call_id, "gateway_call", "DENY", &error).await?;
            return Ok((false, error));
        }
    };
    if !context
        .assignment
        .gateway_tools
        .iter()
        .any(|available| available.id == tool)
    {
        let error = format!("gateway tool {tool} is not available to this assignment");
        post_tool_event(context, call_id, "gateway_call", "DENY", &error).await?;
        return Ok((false, error));
    }
    let grant_id = if context.assignment.tool_grant_required {
        let Some(grant) = context
            .assignment
            .tool_grants
            .iter()
            .find(|grant| grant.tool_id == tool)
        else {
            let error = format!("gateway tool {tool} has no exact Core grant");
            post_tool_event(context, call_id, "gateway_call", "DENY", &error).await?;
            return Ok((false, error));
        };
        if grant.expires_at_ms <= Utc::now().timestamp_millis() {
            let error = format!("gateway tool {tool} grant has expired");
            post_tool_event(context, call_id, "gateway_call", "DENY", &error).await?;
            return Ok((false, error));
        }
        Some(grant.grant_id.clone())
    } else {
        None
    };
    let timeout_secs =
        u64::from(operation_limits(context)?.tool_call_timeout_secs.get()).clamp(1, 300);
    let response = context
        .client
        .post(context.core.join("worker/tool_gateway")?)
        .bearer_auth(context.session_token)
        .timeout(Duration::from_secs(timeout_secs))
        .json(&json!({
            "workerId": context.worker_id,
            "attemptId": context.assignment.lease.attempt_id,
            "generation": context.assignment.lease.generation,
            "grantId": grant_id,
            "sessionId": context.assignment.agent_session_id,
            "tool": tool,
            "arguments": tool_arguments,
        }))
        .send()
        .await;
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            let detail = bounded_tool_text(&format!("tool gateway transport failed: {error}"));
            post_tool_event(context, call_id, "gateway_call", "ERROR", &detail).await?;
            return Ok((false, detail));
        }
    };
    let status = response.status();
    let bytes = response.bytes().await?;
    if bytes.len() > 512 * 1024 {
        let detail = "tool gateway response exceeded the Worker bound".to_string();
        post_tool_event(context, call_id, "gateway_call", "ERROR", &detail).await?;
        return Ok((false, detail));
    }
    if !status.is_success() {
        let detail = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "tool gateway request failed".into());
        let detail = bounded_tool_text(&detail);
        post_tool_event(context, call_id, "gateway_call", "ERROR", &detail).await?;
        return Ok((false, detail));
    }
    let response: factory_native::tool_gateway::WorkerToolGatewayResponse =
        serde_json::from_slice(&bytes)?;
    let tool_error = response.content.get("isError").and_then(Value::as_bool) == Some(true);
    let text = bounded_tool_text(&serde_json::to_string(&response.content)?);
    post_tool_event(
        context,
        call_id,
        "gateway_call",
        "RESULT",
        "MCP result returned",
    )
    .await?;
    Ok((!tool_error, text))
}

fn validate_assignment_tool_grant(
    assignment: &Assignment,
    tool: &str,
    paths: &[&str],
    argv: &[String],
) -> Result<(), String> {
    let grant = assignment
        .tool_grants
        .iter()
        .find(|grant| grant.tool_id == tool)
        .ok_or_else(|| format!("tool {tool} has no exact Core grant"))?;
    let now_ms = Utc::now().timestamp_millis();
    if paths.is_empty() {
        factory_native::agent_tools::validate_worker_local_grant_call(
            grant,
            &assignment.lease.attempt_id,
            &assignment.agent_session_id,
            Some(assignment.work_item_id.as_str()),
            now_ms,
            None,
            argv,
        )
        .map_err(|error| error.to_string())?;
        return Ok(());
    }
    for path in paths {
        factory_native::agent_tools::validate_worker_local_grant_call(
            grant,
            &assignment.lease.attempt_id,
            &assignment.agent_session_id,
            Some(assignment.work_item_id.as_str()),
            now_ms,
            Some(path),
            argv,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn check_environment_binding_error(check: &factory_native::lead::SpecCheck) -> Option<String> {
    match (
        check.environment_plan_id.as_deref(),
        check.environment_spec_sha256.as_deref(),
    ) {
        (None, None) | (Some(_), Some(_)) => None,
        _ => Some(format!(
            "ENVIRONMENT_PLAN_REQUIRED: check {} has a partial environment binding",
            check.id
        )),
    }
}

fn check_execution_target(
    context: &ProviderContext<'_>,
    check: &factory_native::lead::SpecCheck,
) -> Result<Option<factory_native::planning::environment::CheckExecutionTarget>, String> {
    if check.environment_plan_id.is_none() && check.environment_spec_sha256.is_none() {
        if context.assignment.action_spec.environment_required {
            return Err(format!(
                "ENVIRONMENT_PLAN_REQUIRED: check {} has no environment plan; a production check may not fall back to a generic image",
                check.id
            ));
        }
        return Ok(None);
    }
    let execution = match context.assignment.environment_execution.as_ref() {
        Some(execution) => execution,
        None => {
            #[cfg(all(feature = "test-support", not(test)))]
            return Ok(None);
            #[cfg(not(all(feature = "test-support", not(test))))]
            return Err(format!(
                "ENVIRONMENT_PLAN_REQUIRED: check {} requires the Campaign environment binding",
                check.id
            ));
        }
    };
    let revision = current_environment_revision(context);
    let target = factory_native::planning::environment::select_check_execution_for_revision(
        check,
        &execution.plan,
        &execution.spec,
        &execution.receipt,
        revision.as_ref(),
    )
    .map_err(|error| format!("{}: {}", error.code_str(), error.message))?;
    if target.builder_image.is_empty() || !target.builder_image_digest.starts_with("sha256:") {
        return Err(
            "ENVIRONMENT_BUILDER_UNAVAILABLE: the environment has no digest-pinned builder image"
                .into(),
        );
    }
    Ok(Some(target))
}

fn effective_check_timeout(
    context: &ProviderContext<'_>,
    check: &factory_native::lead::SpecCheck,
) -> Result<u64, String> {
    // The model-supplied `timeout_secs` argument is advisory and remains
    // schema-bound; the frozen check owns the real execution budget up to the
    // assignment policy's tool-call timeout (600s default, 600s max check).
    Ok(bounded_check_timeout(
        check.timeout_secs,
        operation_limits(context)
            .map_err(|error| error.to_string())?
            .tool_call_timeout_secs
            .get(),
    ))
}

fn bounded_check_timeout(check_timeout_secs: u32, policy_timeout_secs: u32) -> u64 {
    u64::from(check_timeout_secs)
        .min(u64::from(policy_timeout_secs))
        .max(1)
}

fn missing_frozen_checks<'a>(
    checks: &'a [factory_native::lead::SpecCheck],
    passed: &std::collections::BTreeSet<String>,
) -> Vec<&'a factory_native::lead::SpecCheck> {
    checks
        .iter()
        .filter(|check| !passed.contains(&check.id))
        .collect()
}

#[derive(Debug)]
struct FrozenCheckExecution {
    check_id: String,
    description: String,
    exit_code: Option<i32>,
    expected_exit: i32,
    passed: bool,
    stdout: String,
    stderr: String,
    output_truncated: bool,
}

/// Execute every frozen check that has not passed yet. This is deterministic
/// Worker completion policy: the model may run checks itself, but it cannot
/// finish a candidate by omitting them. Only the exact frozen argv and the
/// frozen timeout are used through the existing Supervisor operation path.
/// Test-only fixture transports keep their documented exemption from checks.
async fn execute_missing_frozen_checks(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
    progress: &mut TurnProgress,
    passed_checks: &mut std::collections::BTreeSet<String>,
) -> Result<Vec<FrozenCheckExecution>, Box<dyn std::error::Error>> {
    if !context.enforce_check_completion {
        return Ok(Vec::new());
    }
    let missing = missing_frozen_checks(&context.assignment.action_spec.checks, passed_checks);
    execute_frozen_checks(
        context,
        handle,
        dependencies,
        progress,
        passed_checks,
        missing,
        None,
    )
    .await
}

/// Re-execute every frozen check against the exact finalized candidate. Core
/// requires one PASS receipt per check bound to that commit/tree before it will
/// accept a stagnation salvage.
async fn execute_all_frozen_checks_for_candidate(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
    progress: &mut TurnProgress,
    passed_checks: &mut std::collections::BTreeSet<String>,
    candidate: &factory_native::workspace::CandidateRevision,
) -> Result<Vec<FrozenCheckExecution>, Box<dyn std::error::Error>> {
    if !context.enforce_check_completion {
        return Ok(Vec::new());
    }
    let checks = context
        .assignment
        .action_spec
        .checks
        .iter()
        .collect::<Vec<_>>();
    execute_frozen_checks(
        context,
        handle,
        dependencies,
        progress,
        passed_checks,
        checks,
        Some((candidate.commit_sha.as_str(), candidate.tree_sha.as_str())),
    )
    .await
}

async fn execute_frozen_checks(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
    progress: &mut TurnProgress,
    passed_checks: &mut std::collections::BTreeSet<String>,
    checks: Vec<&factory_native::lead::SpecCheck>,
    candidate: Option<(&str, &str)>,
) -> Result<Vec<FrozenCheckExecution>, Box<dyn std::error::Error>> {
    if checks.is_empty() {
        return Ok(Vec::new());
    }
    // Dependency acquisition is a prerequisite for offline checks and stays
    // attempt-scoped; it runs at most once before the first check or finalize.
    ensure_dependencies(context, handle, dependencies).await?;
    let mut executions = Vec::with_capacity(checks.len());
    for (index, check) in checks.into_iter().enumerate() {
        if let Some(error) = check_environment_binding_error(check) {
            return Err(error.into());
        }
        let call_id = format!(
            "worker-check-{}-{}-{}",
            progress.turn,
            index + 1,
            Uuid::new_v4().simple()
        );
        post_tool_event(
            context,
            &call_id,
            "run_command",
            "REQUEST",
            &format!(
                "Worker executing frozen check {} after final was requested",
                check.id
            ),
        )
        .await?;
        post_tool_event(
            context,
            &call_id,
            "run_command",
            "ALLOW",
            "exact frozen acceptance check",
        )
        .await?;
        let timeout_secs = effective_check_timeout(context, check)?;
        let target = check_execution_target(context, check)?;
        let (exit_code, stdout, stderr, output_truncated) = if let Some(target) = target {
            let execution = context
                .assignment
                .environment_execution
                .as_ref()
                .ok_or_else(|| {
                    format!(
                        "ENVIRONMENT_PLAN_REQUIRED: check {} requires the Campaign environment binding",
                        check.id
                    )
                })?;
            let environment_check = factory_native::runtime_broker::EnvironmentCheckSpec {
                check_id: target.check_id.clone(),
                description: target.description.clone(),
                argv: target.argv.clone(),
                cwd: target.cwd.clone(),
                timeout_secs: target.timeout_secs,
                expect_exit: target.expect_exit,
            };
            let result = supervisor_environment_check(
                context,
                &handle.workspace_id,
                &handle.capability,
                execution,
                &environment_check,
                &target.environment_revision_sha256,
                target.environment_revision_seq,
                &target.tool_store_paths,
            )
            .await
            .map_err(|error| {
                format!(
                    "Worker could not execute frozen check {} in the frozen environment; no candidate was created: {error}",
                    check.id
                )
            })?;
            let exit_code = result.exit_code.ok_or_else(|| {
                format!(
                    "Worker environment check {} returned no exit code; no candidate was created",
                    check.id
                )
            })?;
            (
                Some(exit_code),
                result.stdout,
                result.stderr,
                result.stdout_truncated || result.stderr_truncated,
            )
        } else {
            let image = None;
            let result = supervisor_run(
                context,
                &handle.workspace_id,
                &handle.capability,
                image,
                &check.command,
                timeout_secs,
            )
            .await
            .map_err(|error| {
                format!(
                    "Worker could not execute frozen check {}; no candidate was created: {error}",
                    check.id
                )
            })?;
            (
                result.exit_code,
                result.stdout,
                result.stderr,
                result.stdout_truncated || result.stderr_truncated,
            )
        };
        let receipt = post_check_result(
            context,
            &call_id,
            &check.command,
            &progress.candidate_digest(),
            exit_code,
            candidate,
        )
        .await?;
        progress.observe_check(&receipt);
        let passed = receipt.outcome == "PASS";
        if passed {
            passed_checks.insert(check.id.clone());
        }
        executions.push(FrozenCheckExecution {
            check_id: check.id.clone(),
            description: check.description.clone(),
            exit_code,
            expected_exit: check.expect_exit,
            passed,
            stdout,
            stderr,
            output_truncated,
        });
    }
    Ok(executions)
}

fn frozen_check_failure_summary(executions: &[FrozenCheckExecution]) -> Option<String> {
    let failed = executions
        .iter()
        .filter(|execution| !execution.passed)
        .collect::<Vec<_>>();
    if failed.is_empty() {
        return None;
    }
    let passed = executions.len().saturating_sub(failed.len());
    let mut summary = factory_native::worker_protocol::check_failure_header(passed, failed.len());
    for execution in failed {
        summary.push_str(&format!(
            "\nFrozen check {} FAILED: {}\nexit={:?}, expected={}{}:\nstdout:\n{}\nstderr:\n{}\n",
            execution.check_id,
            bounded_tool_text(&execution.description),
            execution.exit_code,
            execution.expected_exit,
            if execution.output_truncated {
                " (output truncated by the Supervisor)"
            } else {
                ""
            },
            bounded_tool_text(&execution.stdout),
            bounded_tool_text(&execution.stderr)
        ));
    }
    Some(summary.chars().take(16_000).collect())
}

/// Run unfinished frozen checks when the model requests final. All pass means
/// the caller may finalize immediately with real receipts; any failure returns
/// a bounded observation for the next model turn. Execution errors fail closed.
async fn complete_missing_frozen_checks(
    context: &ProviderContext<'_>,
    handle: &WorkspaceHandle,
    dependencies: &mut DependencyAcquisitionState,
    progress: &mut TurnProgress,
    passed_checks: &mut std::collections::BTreeSet<String>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let executions =
        execute_missing_frozen_checks(context, handle, dependencies, progress, passed_checks)
            .await?;
    Ok(frozen_check_failure_summary(&executions))
}

fn missing_check_instructions(
    checks: &[factory_native::lead::SpecCheck],
    allowed_tools: &[String],
    passed: &std::collections::BTreeSet<String>,
) -> Option<String> {
    factory_native::worker_protocol::missing_check_instructions(checks, allowed_tools, passed)
}

fn tool_result(
    provider: &str,
    model: &str,
    call_id: &str,
    status: &str,
    output: &str,
    exit_code: Option<i32>,
) -> serde_json::Value {
    json!({
        "model": {"providerID": provider, "modelID": model},
        "parts": [{"type": "text", "text": serde_json::to_string(&json!({
            "type": "tool_result",
            "call_id": call_id,
            "status": status,
            "output": output,
            "exit_code": exit_code
        })).unwrap_or_default()}]
    })
}

async fn provider_state(
    context: &ProviderContext<'_>,
) -> Result<String, Box<dyn std::error::Error>> {
    let state: serde_json::Value = context
        .client
        .post(context.core.join("worker/provider_state")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(state
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("UNKNOWN")
        .to_owned())
}

async fn post_tool_event(
    context: &ProviderContext<'_>,
    call_id: &str,
    tool: &str,
    decision: &str,
    detail: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let response = context
        .client
        .post(context.core.join("worker/provider_tool_event")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "call_id": call_id,
            "tool": tool,
            "decision": decision,
            "detail": detail
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("Core rejected provider tool event: {}", response.status()).into());
    }
    Ok(())
}

async fn post_final_nudge(
    context: &ProviderContext<'_>,
    call_id: &str,
    detail: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    post_tool_event(context, call_id, "final_nudge", "ERROR", detail).await
}

async fn install_environment_tool(
    context: &ProviderContext<'_>,
    call_id: &str,
    request: &factory_native::planning::environment_revision::InstallToolRequest,
) -> Result<ToolCallOutcome, Box<dyn std::error::Error>> {
    let response = context
        .client
        .post(context.core.join("worker/install_tool")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "attempt_id": context.assignment.lease.attempt_id,
            "call_id": call_id,
            "tool": request,
        }))
        .send()
        .await?;
    let status = response.status();
    let body = bounded_response_body(response, 64 * 1024).await;
    if !status.is_success() {
        let (code, message) = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| {
                let code = value.get("code").and_then(Value::as_str)?.to_owned();
                let message = value
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("environment tool install refused")
                    .to_owned();
                Some((code, message))
            })
            .unwrap_or_else(|| {
                (
                    "ENVIRONMENT_TOOL_INSTALL_FAILED".into(),
                    bounded_tool_text(&body),
                )
            });
        return Ok(ToolCallOutcome::failed(format!(
            "{code}: {message}; the existing environment revision and attempt continue unchanged"
        )));
    }
    let revision: factory_native::planning::environment_revision::EnvironmentRevision =
        serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| value.get("revision").cloned())
            .and_then(|value| serde_json::from_value(value).ok())
            .ok_or("Core returned no active environment revision for install_tool")?;
    if let Ok(mut current) = context.environment_revision.lock() {
        *current = Some(revision.clone());
    }
    Ok(ToolCallOutcome::ok(format!(
        "installed {} {} ({}); active environment revision seq {} sha256 {}; passed checks were cleared and will rerun against the new revision",
        request.package,
        revision
            .installed_tools
            .iter()
            .find(|tool| tool.name == request.package && tool.attr == request.attr())
            .map(|tool| tool.version.as_str())
            .unwrap_or("?"),
        revision
            .installed_tools
            .iter()
            .find(|tool| tool.name == request.package && tool.attr == request.attr())
            .map(|tool| tool.license.as_str())
            .unwrap_or("?"),
        revision.seq,
        revision.revision_sha256
    )))
}

async fn post_check_result(
    context: &ProviderContext<'_>,
    call_id: &str,
    command: &[String],
    candidate_sha256: &str,
    exit_code: Option<i32>,
    candidate: Option<(&str, &str)>,
) -> Result<ExecutionCheckReceiptRecord, Box<dyn std::error::Error>> {
    let revision = current_environment_revision(context);
    let mut check = json!({
        "command": command,
        "candidate_sha256": candidate_sha256,
        "exit_code": exit_code,
        "environment_revision_sha256": revision
            .as_ref()
            .map(|revision| revision.revision_sha256.clone())
            .unwrap_or_default(),
        "environment_revision_seq": revision.as_ref().map(|revision| revision.seq).unwrap_or(0)
    });
    if let Some((commit_sha, tree_sha)) = candidate {
        check["candidate_commit_sha"] = json!(commit_sha);
        check["candidate_tree_sha"] = json!(tree_sha);
    }
    let response = context
        .client
        .post(context.core.join("worker/provider_tool_event")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "call_id": call_id,
            "tool": "run_command",
            "decision": "RESULT",
            "detail": format!("exit={exit_code:?}"),
            "check": check
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("Core rejected execution receipt: {}", response.status()).into());
    }
    let record: ProviderToolEventRecord = response.json().await?;
    record
        .execution_check
        .ok_or_else(|| "Core did not return an execution receipt".into())
}

struct WorkspaceOperation<'a> {
    client: &'a reqwest::Client,
    core: &'a reqwest::Url,
    session_token: &'a str,
    worker_id: &'a str,
    attempt_id: &'a str,
    generation: i64,
    workspace_id: &'a str,
    operation: &'a str,
    request_sha256: String,
}

fn request_digest(value: &serde_json::Value) -> Result<String, Box<dyn std::error::Error>> {
    factory_native::attempt_grant::request_digest(value).map_err(Into::into)
}

/// Only the deterministic fixture transport sends the exact canonical request
/// body authorized by Core. Implemented adapters build provider-specific
/// bodies, so the egress broker must rely on the reservation, model and token
/// bounds rather than byte equality. An unknown adapter stays strict.
fn strict_request_digest(provider_kind: &str) -> bool {
    ProviderAdapter::from_adapter_id(provider_kind).is_none()
}

/// Test-only provider transports simulate a model turn and do not execute the
/// frozen checks. Production routes must satisfy every check before final.
fn fixture_provider_route() -> bool {
    match env::var("FACTORY_PROVIDER_KIND") {
        Ok(kind) => kind == FIXTURE_PROVIDER_KIND,
        Err(_) => env::var("FACTORY_PROVIDER_BINARY").is_ok(),
    }
}

async fn authorize_provider_turn(
    context: &ProviderContext<'_>,
    prompt: &serde_json::Value,
) -> Result<ProviderTurnAuthorization, Box<dyn std::error::Error>> {
    let Some(policy) = context.turn_policy else {
        return Err("provider turn authorization requires an egress policy".into());
    };
    let canonical = json!({"model": context.assignment.model, "input": prompt});
    let digest = request_digest(&canonical)?;
    // Zero means "provider default / uncapped" for subscription routes. Every
    // egress request is still bound to this Core reservation and recorded.
    let response = context
        .client
        .post(context.core.join("worker/provider_turn_authorize")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "requested_output_tokens": 0,
            "request_sha256": digest,
            "max_requests": 0
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!(
            "Core refused provider turn authorization: {} {}",
            response.status(),
            response.text().await.unwrap_or_default()
        )
        .into());
    }
    let authorization: ProviderTurnAuthorization = response.json().await?;
    *policy.lock().map_err(|_| "provider turn policy lock")? = Some(TurnPolicy {
        reservation_id: authorization.reservation_id.clone(),
        max_input_tokens: authorization.max_input_tokens,
        max_output_tokens: authorization.max_output_tokens,
        max_total_tokens: authorization.max_total_tokens,
        max_cost_micros: authorization.max_cost_micros,
        model: authorization.model.clone(),
        request_sha256: authorization.request_sha256.clone(),
        expires_at_ms: authorization.expires_at_ms,
        requests: 0,
        max_requests: authorization.max_requests as usize,
        strict_request_digest: strict_request_digest(context.provider_kind),
        last_upstream_status: None,
        last_upstream_error: String::new(),
    });
    Ok(authorization)
}

async fn settle_provider_turn(
    context: &ProviderContext<'_>,
    reservation_id: &str,
    usage: &ProviderUsage,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(policy) = context.turn_policy {
        *policy.lock().map_err(|_| "provider turn policy lock")? = None;
    }
    factory_native::provider_lifecycle::settle_provider_turn(
        context.client,
        context.core,
        context.session_token,
        context.worker_id,
        reservation_id,
        usage,
    )
    .await?;
    Ok(())
}

async fn release_provider_turn(context: &ProviderContext<'_>, reservation_id: &str) {
    if let Some(policy) = context.turn_policy
        && let Ok(mut policy) = policy.lock()
    {
        *policy = None;
    }
    let _ = factory_native::provider_lifecycle::release_provider_turn(
        context.client,
        context.core,
        context.session_token,
        reservation_id,
        context.session_record_id,
        context.worker_id,
        context.assignment.lease.generation,
    )
    .await;
}

async fn request_workspace_operation(
    request: WorkspaceOperation<'_>,
) -> Result<String, Box<dyn std::error::Error>> {
    let response = request
        .client
        .post(request.core.join("worker/workspace_operation")?)
        .bearer_auth(request.session_token)
        .json(&json!({
            "attempt_id": request.attempt_id,
            "worker_id": request.worker_id,
            "generation": request.generation,
            "workspace_id": request.workspace_id,
            "operation": request.operation,
            "request_sha256": request.request_sha256
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let body = body.chars().take(500).collect::<String>();
        return Err(format!(
            "Core refused workspace operation {}: {status}: {body}",
            request.operation
        )
        .into());
    }
    let value: serde_json::Value = response.json().await?;
    value
        .get("grant")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "Core returned no workspace operation grant".into())
}

async fn supervisor_write(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    files: Vec<factory_native::execution::AppliedFile>,
    reset: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"files": &files, "reset": reset}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "write",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/write"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&WriteFilesRequest {
            allowed_paths: context.assignment.action_spec.allowed_paths.clone(),
            excluded_paths: context.assignment.action_spec.excluded_paths.clone(),
            files,
            reset,
        })
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("Supervisor write failed: {}", response.status()).into());
    }
    Ok(())
}

async fn supervisor_read(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: ReadFileRequest,
) -> Result<ReadFileResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"path": &input.path}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "read",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/read"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor read failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_list_dir(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: ListDirRequest,
) -> Result<ListDirResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"path": &input.path}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "list",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/list"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor list failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_grep(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: GrepRequest,
) -> Result<GrepResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"path": &input.path, "query": &input.query}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "grep",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/grep"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor grep failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_patch(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: PatchFileRequest,
) -> Result<PatchFileResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"path": &input.path, "edits": &input.edits}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "patch",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/patch"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor patch failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_delete(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: DeleteFileRequest,
) -> Result<DeleteFileResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"path": &input.path}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "delete",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/delete"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor delete failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_rename(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    input: RenameFileRequest,
) -> Result<RenameFileResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"from": &input.from, "to": &input.to}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "rename",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/rename"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&input)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Supervisor rename failed: {status}: {}",
            body.chars().take(500).collect::<String>()
        )
        .into());
    }
    Ok(response.json().await?)
}

async fn supervisor_run(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    image: Option<&str>,
    argv: &[String],
    timeout_secs: u64,
) -> Result<ExecutionResult, Box<dyn std::error::Error>> {
    let image = image
        .map(str::to_owned)
        .unwrap_or_else(|| context.supervisor.image.clone());
    let digest = request_digest(&json!({
        "image": &image,
        "argv": argv,
        "timeout_secs": timeout_secs
    }))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "run",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/run"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(&ToolRunRequest {
            image,
            argv: argv.to_vec(),
            timeout_secs,
        })
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let body = body.chars().take(500).collect::<String>();
        return Err(format!("Supervisor run failed: {status}: {body}").into());
    }
    Ok(response.json().await?)
}

#[allow(clippy::too_many_arguments)]
async fn supervisor_environment_check(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
    execution: &factory_native::planning::environment::EnvironmentExecutionBinding,
    check: &factory_native::runtime_broker::EnvironmentCheckSpec,
    environment_revision_sha256: &str,
    environment_revision_seq: u32,
    tool_store_paths: &[String],
) -> Result<factory_native::runtime_broker::EnvironmentCheckResult, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({
        "image": &execution.spec.builder_image,
        "digest": &execution.spec.builder_image_digest,
        "argv": &check.argv,
        "timeout_secs": check.timeout_secs
    }))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "run",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/environment-check"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .json(
            &factory_native::runtime_broker::EnvironmentCheckExecutionRequest {
                image: execution.spec.builder_image.clone(),
                digest: execution.spec.builder_image_digest.clone(),
                plan: execution.plan.clone(),
                spec: execution.spec.clone(),
                receipt: execution.receipt.clone(),
                check: check.clone(),
                environment_revision_sha256: environment_revision_sha256.to_owned(),
                environment_revision_seq,
                tool_store_paths: tool_store_paths.to_vec(),
            },
        )
        .timeout(Duration::from_secs(u64::from(check.timeout_secs) + 180))
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let body = body.chars().take(1_000).collect::<String>();
        return Err(format!("Supervisor environment check failed: {status}: {body}").into());
    }
    let result: factory_native::runtime_broker::EnvironmentCheckResult = response.json().await?;
    result
        .validate_for_check(
            &check.check_id,
            &check.description,
            &execution.spec.spec_sha256,
            check.expect_exit,
        )
        .map_err(|error| format!("Supervisor environment check result is invalid: {error}"))?;
    if result.environment_revision_sha256 != environment_revision_sha256
        || result.environment_revision_seq != environment_revision_seq
    {
        return Err(
            "ENVIRONMENT_REVISION_STALE: Supervisor environment check result is bound to a different revision"
                .into(),
        );
    }
    Ok(result)
}

async fn supervisor_finalize(
    context: &ProviderContext<'_>,
    workspace_id: &str,
    capability: &str,
) -> Result<factory_native::workspace::CandidateRevision, Box<dyn std::error::Error>> {
    let digest = request_digest(&json!({"operation": "finalize", "workspace_id": workspace_id}))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id,
        operation: "finalize",
        request_sha256: digest,
    })
    .await?;
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}/finalize"))?,
        )
        .bearer_auth(capability)
        .header("x-factory-operation-grant", operation)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("Supervisor finalize failed: {}", response.status()).into());
    }
    Ok(response.json().await?)
}

async fn run_provider_patch(
    context: &ProviderContext<'_>,
) -> Result<ProviderRun, Box<dyn std::error::Error>> {
    validate_assignment_contract(context.assignment)?;
    let directory = context.directory.to_owned();
    let source_context = load_source_context(
        &context.assignment.repository,
        &context.assignment.action_spec.base_commit,
        &context.assignment.action_spec.allowed_paths,
        &context.assignment.action_spec.excluded_paths,
        &context.assignment.action_spec.objective,
        &context.assignment.action_spec.checks,
    )?;
    let provider_tools = provider_allowed_tools(context.assignment);
    let operational = operational_context(
        context.assignment,
        &provider_tools,
        source_context.as_slice(),
    );
    let prompt = json!({
        "model": {"providerID": context.assignment.provider, "modelID": context.assignment.model},
        "agent": "plan",
        "tools": opencode_disabled_tools(),
        "parts": [{
            "type": "text",
            "text": factory_native::worker_protocol::patch_system_prompt(
                &context.assignment.prompt_bundle,
                &operational,
            )?
        }]
    });
    let http = factory_native::runtime::opencode_http_client(Duration::ZERO)?;
    let mut connector = factory_native::runtime::OpenCodeEventConnector::new(
        http.clone(),
        context.base_url,
        context.password,
        context.api_directory,
    )?;
    let mut event_stream: ProviderEventStream = EventStreamConnector::connect(&mut connector, None)
        .await
        .map_err(|error| -> Box<dyn std::error::Error> { Box::new(error) })?;
    let mut parser = factory_native::sse::SseParser::new(1_048_576);
    let created = factory_native::runtime::create_opencode_session(
        &http,
        context.base_url,
        context.password,
        context.api_directory,
        &format!(
            "Factory provider attempt {}",
            context.assignment.lease.attempt_id
        ),
    )
    .await?;
    let provider_session_id = created
        .get("id")
        .and_then(serde_json::Value::as_str)
        .ok_or("OpenCode session/create returned no id")?
        .to_owned();
    if let Ok(mut provider_session) = context.provider_session.lock() {
        *provider_session = Some(provider_session_id.clone());
    }
    let active: serde_json::Value = context
        .client
        .post(context.core.join("worker/provider_active")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation,
            "provider_session_id": provider_session_id,
            "provider_directory": directory
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if active.get("state").and_then(serde_json::Value::as_str) != Some("ACTIVE") {
        let _ = factory_native::runtime::delete_opencode_session(
            &http,
            context.base_url,
            context.password,
            context.api_directory,
            &provider_session_id,
        )
        .await;
        return Err("Core did not bind the provider session as ACTIVE".into());
    }
    factory_native::runtime::wait_for_session_created_event(
        &mut event_stream,
        &mut parser,
        &provider_session_id,
    )
    .await?;
    let mut waiter =
        ReconnectWaiter::new(connector, SseReconnectPolicy::default()).with_stream(event_stream);
    let turn = if context.turn_policy.is_some() {
        Some(authorize_provider_turn(context, &prompt).await?)
    } else {
        None
    };
    if let Err(error) = factory_native::runtime::submit_opencode_prompt(
        &http,
        context.base_url,
        context.password,
        context.api_directory,
        &provider_session_id,
        &prompt,
    )
    .await
    {
        if let Some(turn) = &turn {
            release_provider_turn(context, &turn.reservation_id).await;
        }
        return Err(error.into());
    }
    let terminal = match wait_for_provider_terminal(&mut waiter, &provider_session_id, false).await
    {
        Ok(terminal) => terminal,
        Err(error) => {
            if let Some(turn) = &turn {
                release_provider_turn(context, &turn.reservation_id).await;
            }
            return Err(error);
        }
    };
    let response = match &terminal {
        factory_native::runtime::OpenCodePromptTerminal::Idle {
            cancel_requested: false,
            ..
        } => {
            factory_native::runtime::read_opencode_assistant_message(
                &http,
                context.base_url,
                context.password,
                context.api_directory,
                &provider_session_id,
            )
            .await?
        }
        _ => serde_json::Value::Null,
    };
    let outcome = factory_native::runtime::reconcile_opencode_prompt(
        &provider_session_id,
        terminal,
        &response,
    )?;
    let (session_id, turn_id) = match outcome {
        factory_native::runtime::OpenCodePromptOutcome::Completed {
            session_id,
            message_id,
        } => (session_id, message_id),
        factory_native::runtime::OpenCodePromptOutcome::Failed { session_id, error } => {
            if let Some(turn) = &turn {
                release_provider_turn(context, &turn.reservation_id).await;
            }
            let _ = factory_native::runtime::delete_opencode_session(
                &http,
                context.base_url,
                context.password,
                context.api_directory,
                &session_id,
            )
            .await;
            return Err(format!("provider session {session_id} failed: {error}").into());
        }
        factory_native::runtime::OpenCodePromptOutcome::AbortRequestedAndIdle { session_id } => {
            if let Some(turn) = &turn {
                release_provider_turn(context, &turn.reservation_id).await;
            }
            let _ = factory_native::runtime::delete_opencode_session(
                &http,
                context.base_url,
                context.password,
                context.api_directory,
                &session_id,
            )
            .await;
            return Err(format!("provider session {session_id} was aborted").into());
        }
    };
    let state: serde_json::Value = context
        .client
        .post(context.core.join("worker/provider_state")?)
        .bearer_auth(context.session_token)
        .json(&json!({
            "session_record_id": context.session_record_id,
            "worker_id": context.worker_id,
            "generation": context.assignment.lease.generation
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if state.get("state").and_then(serde_json::Value::as_str) == Some("CANCEL_REQUESTED") {
        let _ = factory_native::runtime::request_opencode_abort(
            &http,
            context.base_url,
            context.password,
            context.api_directory,
            &session_id,
        )
        .await;
        let _ = factory_native::runtime::delete_opencode_session(
            &http,
            context.base_url,
            context.password,
            context.api_directory,
            &session_id,
        )
        .await;
        return Err("provider cancellation was requested".into());
    }
    factory_native::runtime::delete_opencode_session(
        &http,
        context.base_url,
        context.password,
        context.api_directory,
        &session_id,
    )
    .await?;
    let plan = extract_plan(&response, &context.assignment.action_spec.allowed_paths)
        .map_err(|error| format!("AGENT_OUTPUT_INVALID: provider plan rejected: {error}"))?;
    for file in &plan.files {
        authorize_write_path(
            &file.path,
            &context.assignment.action_spec.allowed_paths,
            &context.assignment.action_spec.excluded_paths,
        )
        .map_err(|error| format!("provider plan rejected: {error}"))?;
    }
    if plan.files.is_empty() {
        return Err("provider plan has no files".into());
    }
    let definitions = assignment_tool_definitions(context.assignment)?;
    if !definitions
        .iter()
        .any(|definition| definition.kind == factory_native::tool_registry::ToolKind::WriteFile)
    {
        return Err("provider returned files without an authorized write tool".into());
    }
    if !plan.commands.is_empty()
        && !definitions.iter().any(|definition| {
            definition.kind == factory_native::tool_registry::ToolKind::RunCommand
        })
    {
        return Err("provider returned commands without an authorized run tool".into());
    }
    for command in &plan.commands {
        if !factory_native::provider_patch::command_matches_frozen_check(
            &command.argv,
            &context.assignment.action_spec.checks,
        ) {
            return Err(format!(
                "provider command is not an authorized frozen check: {:?}",
                command.argv
            )
            .into());
        }
    }
    let usage = extract_usage(&response);
    if let Ok(mut tracker) = context.usage_tracker.lock() {
        *tracker = usage;
    }
    if let Some(turn) = &turn {
        settle_provider_turn(context, &turn.reservation_id, &usage).await?;
    }
    let allocation = WorkspaceAllocation {
        attempt_id: context.assignment.lease.attempt_id.clone(),
        repository: context.assignment.repository.clone(),
        base_commit: context.assignment.action_spec.base_commit.clone(),
        generation: context.assignment.lease.generation,
        action_spec_sha256: context.assignment.action_spec_sha256.clone(),
        attempt_grant: context.assignment.attempt_grant.clone(),
    };
    let response = context
        .supervisor
        .client
        .post(context.supervisor.base.join("v1/workspaces")?)
        .bearer_auth(&context.supervisor.token)
        .json(&allocation)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(supervisor_allocation_error(
            response,
            "provider workspace allocation",
            &context.assignment.lease.attempt_id,
        )
        .await
        .into());
    }
    let handle: WorkspaceHandle = response.json().await?;
    let files = plan
        .files
        .into_iter()
        .map(|file| factory_native::execution::AppliedFile {
            path: file.path,
            content: file.content,
        })
        .collect::<Vec<_>>();
    if context.assignment.allowed_tools.is_empty() {
        if dependency_acquisition_request(&context.assignment.action_spec, context.directory)?
            .is_some()
        {
            let _ = cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await;
            return Err(
                "brokered dependency acquisition requires the write/run/finalize path; refusing an apply-only candidate"
                    .into(),
            );
        }
        let apply = ApplyFilesRequest {
            allowed_paths: context.assignment.action_spec.allowed_paths.clone(),
            excluded_paths: context.assignment.action_spec.excluded_paths.clone(),
            files,
        };
        let digest = request_digest(&json!({"files": &apply.files, "operation": "apply"}))?;
        let operation = request_workspace_operation(WorkspaceOperation {
            client: context.client,
            core: context.core,
            session_token: context.session_token,
            worker_id: context.worker_id,
            attempt_id: &context.assignment.lease.attempt_id,
            generation: context.assignment.lease.generation,
            workspace_id: &handle.workspace_id,
            operation: "apply",
            request_sha256: digest,
        })
        .await?;
        let response = context
            .supervisor
            .client
            .post(
                context
                    .supervisor
                    .base
                    .join(&format!("v1/workspaces/{}/apply", handle.workspace_id))?,
            )
            .bearer_auth(&handle.capability)
            .header("x-factory-operation-grant", operation)
            .json(&apply)
            .send()
            .await?;
        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            let _ = cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await;
            return Err(format!("Supervisor provider apply failed: {status} {body}").into());
        }
        let candidate: factory_native::workspace::CandidateRevision = response.json().await?;
        cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
        return Ok(ProviderRun {
            candidate,
            provider_session_id: session_id,
            turn_id,
            usage,
            final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
            salvage: None,
        });
    }
    if dependency_acquisition_request(&context.assignment.action_spec, context.directory)?.is_some()
    {
        return Err(cleanup_after_failure(
            context.supervisor,
            &handle.workspace_id,
            &handle.capability,
            "brokered dependency acquisition requires the write/run/finalize path; refusing an apply-only candidate"
                .into(),
        )
        .await);
    }
    let apply = ApplyFilesRequest {
        allowed_paths: context.assignment.action_spec.allowed_paths.clone(),
        excluded_paths: context.assignment.action_spec.excluded_paths.clone(),
        files,
    };
    let digest = request_digest(&json!({"files": &apply.files, "operation": "apply"}))?;
    let operation = match request_workspace_operation(WorkspaceOperation {
        client: context.client,
        core: context.core,
        session_token: context.session_token,
        worker_id: context.worker_id,
        attempt_id: &context.assignment.lease.attempt_id,
        generation: context.assignment.lease.generation,
        workspace_id: &handle.workspace_id,
        operation: "apply",
        request_sha256: digest,
    })
    .await
    {
        Ok(operation) => operation,
        Err(error) => {
            return Err(cleanup_after_failure(
                context.supervisor,
                &handle.workspace_id,
                &handle.capability,
                format!("Core refused workspace apply grant: {error}"),
            )
            .await);
        }
    };
    let response = context
        .supervisor
        .client
        .post(
            context
                .supervisor
                .base
                .join(&format!("v1/workspaces/{}/apply", handle.workspace_id))?,
        )
        .bearer_auth(&handle.capability)
        .header("x-factory-operation-grant", operation)
        .json(&apply)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(cleanup_after_failure(
            context.supervisor,
            &handle.workspace_id,
            &handle.capability,
            format!("Supervisor provider apply failed: {status} {body}"),
        )
        .await);
    }
    let candidate: factory_native::workspace::CandidateRevision = response.json().await?;
    cleanup(context.supervisor, &handle.workspace_id, &handle.capability).await?;
    Ok(ProviderRun {
        candidate,
        provider_session_id: session_id,
        turn_id,
        usage,
        final_source: factory_native::quality::CandidateFinalSource::ModelFinal,
        salvage: None,
    })
}

const CONFIRMED_CLEANUP_RECEIPTS: &[&str] = &[
    "no_external_session",
    "session_delete_verified_absent",
    "container_removed_verified_absent",
    "sandbox_process_identity_absent",
    "sandbox_process_terminated_verified",
];

fn confirmed_cleanup_receipt(receipt: &str) -> bool {
    CONFIRMED_CLEANUP_RECEIPTS.contains(&receipt)
}

async fn post_provider_terminal(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    terminal: &ProviderTerminal,
) -> Result<(), Box<dyn std::error::Error>> {
    factory_native::provider_lifecycle::post_provider_terminal(
        client,
        core,
        session_token,
        terminal,
    )
    .await?;
    Ok(())
}

async fn cleanup_after_failure(
    supervisor: &Supervisor,
    workspace_id: &str,
    capability: &str,
    original: String,
) -> Box<dyn std::error::Error> {
    match cleanup(supervisor, workspace_id, capability).await {
        Ok(()) => original.into(),
        Err(cleanup_error) => {
            format!("{original}; workspace cleanup pending reconciliation: {cleanup_error}").into()
        }
    }
}

async fn execute_assignment(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
    assignment: &Assignment,
    supervisor: &Supervisor,
) -> Result<factory_native::workspace::CandidateRevision, Box<dyn std::error::Error>> {
    validate_assignment_contract(assignment)?;
    if assignment.kind == "INTEGRATION" {
        return integrate_assignment(
            client,
            core,
            session_token,
            worker_id,
            assignment,
            supervisor,
        )
        .await;
    }
    if assignment.execution_mode == "FIXTURE"
        && let Some(reason) = fixture_dependency_blocker(&assignment.action_spec)
    {
        return Err(reason.into());
    }
    let map = env::var("FACTORY_FIXTURE_MAP")
        .ok()
        .and_then(|value| serde_json::from_str::<serde_json::Value>(&value).ok());
    let mapped = map
        .as_ref()
        .and_then(|value| value.get(&assignment.action_spec.objective));
    let file = mapped
        .and_then(|value| value.get("file"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            env::var("FACTORY_FIXTURE_FILE").unwrap_or_else(|_| "factory-fixture-change.txt".into())
        });
    if !factory_native::lead::is_safe_relative_path(&file) {
        return Err("fixture file path is unsafe".into());
    }
    let content = mapped
        .and_then(|value| value.get("content"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            env::var("FACTORY_FIXTURE_CONTENT").unwrap_or_else(|_| {
                format!(
                    "fixture candidate\nobjective: {}\n",
                    assignment.action_spec.objective
                )
            })
        });
    let allocation = WorkspaceAllocation {
        attempt_id: assignment.lease.attempt_id.clone(),
        repository: assignment.repository.clone(),
        base_commit: assignment.action_spec.base_commit.clone(),
        generation: assignment.lease.generation,
        action_spec_sha256: assignment.action_spec_sha256.clone(),
        attempt_grant: assignment.attempt_grant.clone(),
    };
    let response = supervisor
        .client
        .post(supervisor.base.join("v1/workspaces")?)
        .bearer_auth(&supervisor.token)
        .json(&allocation)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(supervisor_allocation_error(
            response,
            "workspace allocation",
            &assignment.lease.attempt_id,
        )
        .await
        .into());
    }
    let handle: WorkspaceHandle = response.json().await?;
    if handle.status == WorkspaceStatus::Completed {
        return handle
            .candidate
            .ok_or_else(|| "completed workspace has no candidate".into());
    }
    let request = ExecuteWorkspace {
        image: supervisor.image.clone(),
        argv: vec![
            "/bin/sh".into(),
            "-c".into(),
            "mkdir -p \"$(dirname \"$2\")\" && printf '%s' \"$1\" > \"$2\"".into(),
            "factory-fixture".into(),
            content,
            file,
        ],
        timeout_secs: supervisor.timeout_secs,
    };
    let digest = request_digest(&json!({
        "image": &request.image,
        "argv": &request.argv,
        "timeout_secs": request.timeout_secs,
        "operation": "execute"
    }))?;
    let operation = request_workspace_operation(WorkspaceOperation {
        client,
        core,
        session_token,
        worker_id,
        attempt_id: &assignment.lease.attempt_id,
        generation: assignment.lease.generation,
        workspace_id: &handle.workspace_id,
        operation: "execute",
        request_sha256: digest,
    })
    .await?;
    let response = supervisor
        .client
        .post(
            supervisor
                .base
                .join(&format!("v1/workspaces/{}/execute", handle.workspace_id))?,
        )
        .bearer_auth(&handle.capability)
        .header("x-factory-operation-grant", operation)
        .json(&request)
        .send()
        .await?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(cleanup_after_failure(
            supervisor,
            &handle.workspace_id,
            &handle.capability,
            format!("Supervisor execution failed: {status} {body}"),
        )
        .await);
    }
    let result: ExecutionResult = response.json().await?;
    let cleanup_result = cleanup(supervisor, &handle.workspace_id, &handle.capability).await;
    let Some(candidate) = result.candidate else {
        let stderr = result
            .stderr
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join(" | ");
        let failure = format!("sandbox exited with {:?}: {stderr}", result.exit_code);
        return Err(match cleanup_result {
            Ok(()) => failure.into(),
            Err(error) => {
                format!("{failure}; workspace cleanup pending reconciliation: {error}").into()
            }
        });
    };
    cleanup_result.map_err(|error| {
        format!("workspace cleanup pending reconciliation after candidate finalize: {error}")
    })?;
    Ok(candidate)
}

async fn integrate_assignment(
    client: &reqwest::Client,
    core: &reqwest::Url,
    session_token: &str,
    worker_id: &str,
    assignment: &Assignment,
    supervisor: &Supervisor,
) -> Result<factory_native::workspace::CandidateRevision, Box<dyn std::error::Error>> {
    if assignment.integration_candidates.len() < 2 {
        return Err("integration assignment has fewer than two candidates".into());
    }
    let repository = assignment.repository.clone();
    let base_commit = assignment.action_spec.base_commit.clone();
    let candidate_commits = assignment.integration_candidates.clone();
    let request = json!({
        "repository": &repository,
        "baseCommit": &base_commit,
        "candidateCommits": &candidate_commits,
        "operation": "integrate"
    });
    let digest = request_digest(&request)?;
    let workspace_id = if assignment.work_item_id.trim().is_empty() {
        "integration".to_owned()
    } else {
        assignment.work_item_id.clone()
    };
    let operation = request_workspace_operation(WorkspaceOperation {
        client,
        core,
        session_token,
        worker_id,
        attempt_id: &assignment.lease.attempt_id,
        generation: assignment.lease.generation,
        workspace_id: &workspace_id,
        operation: "integrate",
        request_sha256: digest,
    })
    .await?;
    let response = supervisor
        .client
        .post(supervisor.base.join("v1/integrate")?)
        .bearer_auth(&supervisor.token)
        .header("x-factory-operation-grant", operation)
        .json(&json!({
            "repository": repository,
            "baseCommit": base_commit,
            "candidateCommits": candidate_commits
        }))
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!(
            "Supervisor integration failed: {} {}",
            response.status(),
            response.text().await.unwrap_or_default()
        )
        .into());
    }
    let value: serde_json::Value = response.json().await?;
    let commit_sha = value
        .get("commit_sha")
        .and_then(serde_json::Value::as_str)
        .ok_or("integration response has no commit")?;
    let tree_sha = value
        .get("tree_sha")
        .and_then(serde_json::Value::as_str)
        .ok_or("integration response has no tree")?;
    Ok(factory_native::workspace::CandidateRevision {
        commit_sha: commit_sha.into(),
        tree_sha: tree_sha.into(),
    })
}

async fn cleanup(
    supervisor: &Supervisor,
    workspace_id: &str,
    capability: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let response = supervisor
        .client
        .delete(
            supervisor
                .base
                .join(&format!("v1/workspaces/{workspace_id}"))?,
        )
        .bearer_auth(capability)
        .send()
        .await?;
    if response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    Err(format!("Supervisor cleanup returned {}", response.status()).into())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn validated_loopback_url(
    raw: &str,
    variable: &str,
    allowed_service_hosts: &[&str],
) -> Result<reqwest::Url, Box<dyn std::error::Error>> {
    let container_mode = env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
    let url = factory_native::service_network::validate_http_origin(
        raw,
        variable,
        container_mode,
        allowed_service_hosts,
    )?;
    Ok(url)
}

#[cfg(test)]
fn decide_tool(
    context: &ProviderContext<'_>,
    tool: &str,
    path: &str,
    content: &str,
    argv: &[String],
    timeout_secs: u64,
) -> Result<(), String> {
    let definitions = assignment_tool_definitions(context.assignment)?;
    let definition = definitions
        .iter()
        .find(|definition| definition.id == tool)
        .ok_or_else(|| format!("tool {tool} is not authorized"))?;
    let input = ToolCallInput {
        path: path.to_owned(),
        content: content.to_owned(),
        argv: argv.to_vec(),
        timeout_secs,
        ..ToolCallInput::default()
    };
    validate_tool_call(context, definition, &input).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::{execute_assignment, opencode_sandbox_config, operation_limits};
    use factory_native::execution_policy::FrozenExecutionPolicy;

    #[derive(Clone)]
    struct AllocationErrorResponse(axum::http::StatusCode, &'static str);

    async fn allocation_error_handler(
        axum::extract::State(AllocationErrorResponse(status, body)): axum::extract::State<
            AllocationErrorResponse,
        >,
    ) -> axum::response::Response {
        (status, body).into_response()
    }

    async fn allocation_error_from_http(
        status: axum::http::StatusCode,
        body: &'static str,
    ) -> String {
        let router = axum::Router::new()
            .route("/error", axum::routing::get(allocation_error_handler))
            .with_state(AllocationErrorResponse(status, body));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let response = reqwest::Client::new()
            .get(format!("http://{address}/error"))
            .send()
            .await
            .unwrap();
        let error = super::supervisor_allocation_error(
            response,
            "provider workspace allocation",
            "attempt-1",
        )
        .await;
        server.abort();
        error
    }

    #[tokio::test]
    async fn worker_allocation_error_surfaces_only_allowlisted_409_reason() {
        let reason = allocation_error_from_http(
            axum::http::StatusCode::CONFLICT,
            r#"{"error":"workspace allocation conflict: active_environment_check"}"#,
        )
        .await;
        assert_eq!(
            reason,
            "Supervisor refused provider workspace allocation: 409 workspace allocation conflict: active_environment_check attempt=attempt-1"
        );

        let unknown = allocation_error_from_http(
            axum::http::StatusCode::CONFLICT,
            r#"{"error":"workspace allocation conflict: /state/workspace-canary"}"#,
        )
        .await;
        assert_eq!(
            unknown,
            "Supervisor refused provider workspace allocation: 409 attempt=attempt-1"
        );
        assert!(!unknown.contains("canary"));
        assert!(!unknown.contains("/state"));

        let malformed = allocation_error_from_http(
            axum::http::StatusCode::CONFLICT,
            r#"{"error":"workspace allocation conflict: stale_container_reference"#,
        )
        .await;
        assert_eq!(
            malformed,
            "Supervisor refused provider workspace allocation: 409 attempt=attempt-1"
        );

        let server_error = allocation_error_from_http(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"/state/workspace-123 canary"}"#,
        )
        .await;
        assert_eq!(
            server_error,
            "Supervisor refused provider workspace allocation: 500 Internal Server Error attempt=attempt-1"
        );
        assert!(!server_error.contains("canary"));
        assert!(!server_error.contains("/state"));

        // The bounded reader stops before the reason when it is beyond 4096 B.
        let padding = format!(
            r#"{{"padding":"{}", "error":"workspace allocation conflict: active_execution"}}"#,
            "x".repeat(5000)
        );
        let oversized_reason = allocation_error_from_http(
            axum::http::StatusCode::CONFLICT,
            Box::leak(padding.into_boxed_str()),
        )
        .await;
        assert_eq!(
            oversized_reason,
            "Supervisor refused provider workspace allocation: 409 attempt=attempt-1"
        );
    }
    use axum::response::IntoResponse;
    use factory_native::provider_patch::ProviderUsage;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn frozen_check_tool_diagnostic_always_carries_the_description() {
        let diagnostic = super::frozen_check_tool_diagnostic(
            "missing Delivery acceptance heading",
            Some(1),
            0,
            "",
            "",
            false,
        );
        assert!(
            diagnostic.starts_with(
                "check: missing Delivery acceptance heading\nexit=Some(1) (expected 0)"
            ),
            "{diagnostic}"
        );
        let bounded = super::frozen_check_tool_diagnostic(
            &"d".repeat(20_000),
            Some(254),
            0,
            "",
            "npm error enoent",
            true,
        );
        assert!(bounded.chars().count() <= 8_000);
        assert!(bounded.contains("output truncated"));
    }

    #[test]
    fn opencode_provider_config_applies_model_token_limits() {
        let config = opencode_sandbox_config(
            "opencode-go",
            "deepseek-v4.1-flash",
            "test-egress-token",
            128_000,
            8_192,
        );
        assert_eq!(
            config.pointer("/provider/opencode-go/options/maxRetries"),
            None
        );
        assert_eq!(
            config.pointer("/provider/opencode-go/models/deepseek-v4.1-flash/limit/context"),
            Some(&json!(128_000))
        );
        assert_eq!(
            config.pointer("/provider/opencode-go/models/deepseek-v4.1-flash/limit/output"),
            Some(&json!(8_192))
        );
    }

    #[test]
    fn only_confirmed_cleanup_receipts_satisfy_the_worker_allowlist() {
        for receipt in [
            "no_external_session",
            "session_delete_verified_absent",
            "container_removed_verified_absent",
            "sandbox_process_identity_absent",
            "sandbox_process_terminated_verified",
        ] {
            assert!(super::confirmed_cleanup_receipt(receipt), "{receipt}");
        }
        for receipt in [
            "",
            "container_cleanup_unconfirmed",
            "sandbox_stopped_cleanup_unconfirmed",
            "unconfined_cleanup_unconfirmed",
            "session_delete_verified_absent ",
            "unknown_cleanup_receipt",
        ] {
            assert!(!super::confirmed_cleanup_receipt(receipt), "{receipt}");
        }
    }

    #[tokio::test]
    async fn integrate_assignment_requests_and_sends_the_core_operation_grant() {
        use axum::{Json, extract::State, http::HeaderMap, routing::post};
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct IntegrationMock {
            operations: Arc<Mutex<Vec<serde_json::Value>>>,
            supervisor_auth: Arc<Mutex<Vec<String>>>,
            integration_grants: Arc<Mutex<Vec<String>>>,
            integration_bodies: Arc<Mutex<Vec<serde_json::Value>>>,
        }
        async fn workspace_operation(
            State(state): State<IntegrationMock>,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            state.operations.lock().unwrap().push(body);
            Json(json!({"grant": "signed-integration-grant"}))
        }
        async fn integrate(
            State(state): State<IntegrationMock>,
            headers: HeaderMap,
            Json(body): Json<serde_json::Value>,
        ) -> Json<serde_json::Value> {
            if let Some(auth) = headers
                .get("authorization")
                .and_then(|value| value.to_str().ok())
            {
                state.supervisor_auth.lock().unwrap().push(auth.to_owned());
            }
            if let Some(grant) = headers
                .get("x-factory-operation-grant")
                .and_then(|value| value.to_str().ok())
            {
                state
                    .integration_grants
                    .lock()
                    .unwrap()
                    .push(grant.to_owned());
            }
            state.integration_bodies.lock().unwrap().push(body);
            Json(json!({
                "commit_sha": "f".repeat(40),
                "tree_sha": "e".repeat(40),
                "parent_shas": ["a".repeat(40), "b".repeat(40), "c".repeat(40)]
            }))
        }
        let state = IntegrationMock::default();
        let router = axum::Router::new()
            .route("/worker/workspace_operation", post(workspace_operation))
            .route("/v1/integrate", post(integrate))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let client = reqwest::Client::new();
        let supervisor = Supervisor {
            client: client.clone(),
            base: base.clone(),
            token: "supervisor-worker-token-0123456789abcdef".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let mut assignment = assignment_for_progress();
        assignment.kind = "INTEGRATION".into();
        assignment.work_item_id = "integration-work-item".into();
        assignment.repository = "/projects/alpha".into();
        assignment.action_spec.base_commit = "1".repeat(40);
        assignment.integration_candidates = vec!["2".repeat(40), "3".repeat(40)];
        let candidate = super::execute_assignment(
            &client,
            &base,
            "worker-session-token",
            "worker-1",
            &assignment,
            &supervisor,
        )
        .await
        .expect("integration assignment returns candidate");
        assert_eq!(candidate.commit_sha, "f".repeat(40));
        assert_eq!(candidate.tree_sha, "e".repeat(40));

        let operations = state.operations.lock().unwrap();
        assert_eq!(operations.len(), 1);
        assert_eq!(operations[0]["operation"], "integrate");
        assert_eq!(operations[0]["attempt_id"], assignment.lease.attempt_id);
        assert_eq!(operations[0]["worker_id"], "worker-1");
        assert_eq!(operations[0]["generation"], assignment.lease.generation);
        assert_eq!(operations[0]["workspace_id"], "integration-work-item");
        let expected_digest = factory_native::attempt_grant::request_digest(&json!({
            "repository": "/projects/alpha",
            "baseCommit": "1".repeat(40),
            "candidateCommits": ["2".repeat(40), "3".repeat(40)],
            "operation": "integrate"
        }))
        .unwrap();
        assert_eq!(operations[0]["request_sha256"], expected_digest);
        assert_eq!(
            state.supervisor_auth.lock().unwrap().as_slice(),
            ["Bearer supervisor-worker-token-0123456789abcdef"]
        );
        assert_eq!(
            state.integration_grants.lock().unwrap().as_slice(),
            ["signed-integration-grant"]
        );
        let bodies = state.integration_bodies.lock().unwrap();
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["repository"], "/projects/alpha");
        assert_eq!(bodies[0]["baseCommit"], "1".repeat(40));
        assert_eq!(bodies[0]["candidateCommits"][0], "2".repeat(40));
        drop(operations);
        drop(bodies);
        server.abort();
    }

    #[tokio::test]
    async fn cleanup_after_failure_reports_pending_reconciliation() {
        use axum::http::StatusCode;
        let router = axum::Router::new().route(
            "/v1/workspaces/ws",
            axum::routing::delete(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = reqwest::Client::new();
        let supervisor = Supervisor {
            client,
            base: reqwest::Url::parse(&format!("http://{address}")).unwrap(),
            token: "supervisor-worker-token-0123456789abcdef".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let error = super::cleanup_after_failure(
            &supervisor,
            "ws",
            "capability",
            "original provider failure".into(),
        )
        .await;
        let message = error.to_string();
        assert!(message.contains("original provider failure"), "{message}");
        assert!(
            message.contains("workspace cleanup pending reconciliation"),
            "{message}"
        );
        server.abort();
    }

    use super::{
        ActionSpec, Assignment, ContinuationDecision, DependencyAcquisitionState, Lease,
        ProgressKind, ProviderContext, Supervisor, ToolCall, ToolCallInput, TurnProgress,
        WorkerContextRuntime, WorkerProgressHalt, WorkspaceHandle, WorkspaceStatus,
        assignment_tool_definitions, decide_tool, finalize_candidate, gateway_call_arguments,
        missing_check_instructions, opencode_first_action_instruction, provider_allowed_tools,
        provider_context_window_tokens, sha256_hex, strict_request_digest,
        submit_progress_checkpoint, validate_assignment_contract, validate_assignment_tool_grant,
        validate_provider_tools, validate_tool_call, validate_worker_context_probes,
        validated_loopback_url,
    };
    use chrono::Utc;
    use factory_native::agentic::ContextPolicy;
    use factory_native::context::{ContextError, ContextFacts, ContextProbe};
    use factory_native::db::ExecutionCheckReceiptRecord;
    use factory_native::lead::SpecCheck;
    use factory_native::planning::environment::{
        DEFAULT_PLATFORM, ENVIRONMENT_POLICY_REVISION, EnvironmentBuildReceipt,
        EnvironmentBuilderDescriptor, EnvironmentBuilderStatus, EnvironmentExecutionBinding,
        EnvironmentFile, EnvironmentFileOrigin, EnvironmentNixPolicy, EnvironmentPlan,
        EnvironmentPlanSource, EnvironmentPlanStatus, EnvironmentSpec, EnvironmentSpecStatus,
        ExistingEnvironmentKind, LicenseInventory, NetworkPolicy, ProjectConventions,
        ResourceLimits, SandboxAttestation, SandboxPolicy,
    };

    fn auto_check_policy() -> factory_native::execution_policy::FrozenExecutionPolicy {
        use std::num::NonZeroU32;
        factory_native::execution_policy::FrozenExecutionPolicy::V2(
            factory_native::execution_policy::ExecutionPolicyV2 {
                policy_id: "policy".into(),
                authorization_id: "authorization".into(),
                monetary_envelope_id: "envelope".into(),
                scope_sha256: "a".repeat(64),
                progress: factory_native::execution_policy::ProgressPolicy {
                    enabled: true,
                    identical_failure_threshold: NonZeroU32::new(3).unwrap(),
                    no_delta_threshold: NonZeroU32::new(2).unwrap(),
                    action: factory_native::execution_policy::ProgressAction::Diagnose,
                    autonomy: Default::default(),
                },
                operations: factory_native::execution_policy::OperationLimits {
                    model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
                    tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
                    max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                    max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                    max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
                    max_in_flight_operations: NonZeroU32::new(4).unwrap(),
                },
            },
        )
    }

    fn auto_check_write_action() -> serde_json::Value {
        serde_json::json!({
            "type": "tool_request",
            "call_id": "write-1",
            "tool": "write_file",
            "path": "src/lib.rs",
            "content": "fixed\n"
        })
    }

    fn auto_check_final_action() -> serde_json::Value {
        serde_json::json!({
            "type": "final",
            "files": [],
            "explanation": "implemented"
        })
    }

    #[derive(Clone)]
    struct AutoCheckProviderState {
        session: String,
        actions: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        prompts: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        events: tokio::sync::broadcast::Sender<String>,
    }

    async fn auto_check_provider_events(
        axum::extract::State(state): axum::extract::State<AutoCheckProviderState>,
    ) -> axum::response::sse::Sse<
        impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
    > {
        use futures_util::StreamExt;
        let created = format!(
            "{{\"id\":\"evt-created\",\"type\":\"session.created\",\"properties\":{{\"sessionID\":\"{}\",\"info\":{{\"id\":\"{}\"}}}}}}",
            state.session, state.session
        );
        let receiver = state.events.subscribe();
        let initial = futures_util::stream::once(async move {
            Ok::<_, std::convert::Infallible>(axum::response::sse::Event::default().data(created))
        });
        let rest = futures_util::stream::unfold(receiver, |mut receiver| async move {
            loop {
                match receiver.recv().await {
                    Ok(data) => {
                        return Some((
                            Ok::<_, std::convert::Infallible>(
                                axum::response::sse::Event::default().data(data),
                            ),
                            receiver,
                        ));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                }
            }
        });
        axum::response::sse::Sse::new(initial.chain(rest))
            .keep_alive(axum::response::sse::KeepAlive::default())
    }

    async fn auto_check_provider_create_session(
        axum::extract::State(state): axum::extract::State<AutoCheckProviderState>,
    ) -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({"id": state.session}))
    }

    async fn auto_check_provider_prompt(
        axum::extract::State(state): axum::extract::State<AutoCheckProviderState>,
        axum::Json(body): axum::Json<serde_json::Value>,
    ) -> axum::http::StatusCode {
        state.prompts.lock().unwrap().push(body);
        let provider_error = {
            let mut actions = state.actions.lock().unwrap();
            if actions.first().is_some_and(|action| {
                action.get("type").and_then(serde_json::Value::as_str) == Some("provider_error")
            }) {
                actions.remove(0);
                true
            } else {
                false
            }
        };
        let frame = if provider_error {
            format!(
                "{{\"type\":\"session.error\",\"properties\":{{\"sessionID\":\"{}\",\"error\":{{\"name\":\"ProviderError\"}}}}}}",
                state.session
            )
        } else {
            format!(
                "{{\"type\":\"session.idle\",\"properties\":{{\"sessionID\":\"{}\"}}}}",
                state.session
            )
        };
        let _ = state.events.send(frame);
        axum::http::StatusCode::NO_CONTENT
    }

    async fn auto_check_provider_message(
        axum::extract::State(state): axum::extract::State<AutoCheckProviderState>,
    ) -> axum::Json<serde_json::Value> {
        let mut actions = state.actions.lock().unwrap();
        let action = if actions.is_empty() {
            serde_json::json!({
                "type": "final",
                "files": [],
                "explanation": "unexpected extra provider turn"
            })
        } else {
            actions.remove(0)
        };
        drop(actions);
        axum::Json(serde_json::json!([{
            "info": {
                "id": "msg-1",
                "sessionID": state.session,
                "role": "assistant",
                "tokens": {"input": 1, "output": 1, "total": 2},
                "cost": 0.0
            },
            "parts": [{"type": "text", "text": action.to_string()}]
        }]))
    }

    async fn auto_check_provider_delete() -> axum::Json<bool> {
        axum::Json(true)
    }

    async fn auto_check_provider_missing() -> axum::http::StatusCode {
        axum::http::StatusCode::NOT_FOUND
    }

    type AutoCheckRuns = std::sync::Arc<std::sync::Mutex<Vec<(Vec<String>, u64)>>>;
    type AutoCheckRunResults =
        std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(Option<i32>, String, String)>>>;

    #[derive(Clone)]
    struct AutoCheckBackendState {
        base: String,
        root: std::path::PathBuf,
        checks: Vec<SpecCheck>,
        runs: AutoCheckRuns,
        run_results: AutoCheckRunResults,
        finalize_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        write_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        checkpoint_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        progress_decisions:
            std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<ContinuationDecision>>>,
        progress_checkpoint_hashes:
            std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, String>>>,
        progress_requests: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        progress_rejections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        receipts: std::sync::Arc<std::sync::Mutex<Vec<ExecutionCheckReceiptRecord>>>,
        environment_checks: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        environment_check_response:
            std::sync::Arc<std::sync::Mutex<Option<(axum::http::StatusCode, serde_json::Value)>>>,
        tool_events:
            std::sync::Arc<std::sync::Mutex<Vec<factory_native::db::ProviderToolEventInput>>>,
        install_tool_revision: std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>>,
        sequence: std::sync::Arc<std::sync::atomic::AtomicI64>,
    }

    async fn auto_check_provider_active() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({}))
    }

    async fn auto_check_agent_state() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({"state": "RUNNING"}))
    }

    async fn auto_check_tool_event(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(input): axum::Json<factory_native::db::ProviderToolEventInput>,
    ) -> axum::Json<factory_native::db::ProviderToolEventRecord> {
        use std::sync::atomic::Ordering;
        state.tool_events.lock().unwrap().push(input.clone());
        let execution_check = input.check.as_ref().map(|check| {
            let frozen = state
                .checks
                .iter()
                .find(|frozen| frozen.command == check.command);
            let expected_exit = frozen.map(|frozen| frozen.expect_exit).unwrap_or(0);
            let check_id = frozen.map(|frozen| frozen.id.clone()).unwrap_or_default();
            let outcome = if check.exit_code == Some(expected_exit) {
                "PASS"
            } else {
                "FAIL"
            };
            let sequence = state.sequence.fetch_add(1, Ordering::SeqCst);
            ExecutionCheckReceiptRecord {
                receipt_id: format!("receipt-{sequence}"),
                campaign_id: "campaign".into(),
                work_item_id: "unit-1".into(),
                attempt_id: "attempt".into(),
                session_record_id: input.session_record_id.clone(),
                sequence,
                call_id: input.call_id.clone(),
                check_id,
                suite: format!("check:{}", check.command.join("\u{0}")),
                candidate_sha256: check.candidate_sha256.clone(),
                candidate_commit_sha: check.candidate_commit_sha.clone().unwrap_or_default(),
                candidate_tree_sha: check.candidate_tree_sha.clone().unwrap_or_default(),
                exit_code: check.exit_code,
                expected_exit,
                outcome: outcome.into(),
                result_sha256: sha256_hex(
                    format!(
                        "{}:{}:{}",
                        input.call_id,
                        check.candidate_sha256,
                        check.exit_code.unwrap_or(-1)
                    )
                    .as_bytes(),
                ),
                fail_to_pass: false,

                environment_revision_sha256: String::new(),
                environment_revision_seq: 0,
            }
        });
        if let Some(receipt) = &execution_check {
            state.receipts.lock().unwrap().push(receipt.clone());
        }
        axum::Json(factory_native::db::ProviderToolEventRecord {
            session_record_id: input.session_record_id,
            sequence: state.sequence.fetch_add(1, Ordering::SeqCst),
            call_id: input.call_id,
            tool: input.tool,
            decision: input.decision,
            detail: input.detail,
            created_at: "test".into(),
            execution_check,
        })
    }

    async fn auto_check_progress_checkpoint(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(input): axum::Json<serde_json::Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        use std::sync::atomic::Ordering;
        state.checkpoint_calls.fetch_add(1, Ordering::SeqCst);
        let Some(checkpoint) = input.get("checkpoint") else {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({"error": "missing checkpoint"})),
            )
                .into_response();
        };
        let Some(checkpoint_id) = checkpoint
            .get("checkpointId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
        else {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(serde_json::json!({"error": "missing checkpoint id"})),
            )
                .into_response();
        };
        let checkpoint_sha256 = sha256_hex(
            serde_json::to_string(checkpoint)
                .unwrap_or_default()
                .as_bytes(),
        );
        {
            let mut stored = state.progress_checkpoint_hashes.lock().unwrap();
            if let Some(existing) = stored.get(&checkpoint_id) {
                if existing != &checkpoint_sha256 {
                    state.progress_rejections.fetch_add(1, Ordering::SeqCst);
                    return (
                        axum::http::StatusCode::CONFLICT,
                        axum::Json(serde_json::json!({
                            "error": "progress checkpoint id was reused with different content"
                        })),
                    )
                        .into_response();
                }
            } else {
                stored.insert(checkpoint_id.to_owned(), checkpoint_sha256);
            }
        }
        state.progress_requests.lock().unwrap().push(input);
        let decision = state
            .progress_decisions
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(ContinuationDecision::Continue);
        let (classification, stagnant_checkpoints, hold_open) = match decision {
            ContinuationDecision::Diagnose => ("STAGNANT", 2, true),
            ContinuationDecision::Escalate => ("STAGNANT", 3, true),
            _ => ("PROVISIONAL", 0, false),
        };
        axum::Json(serde_json::json!({
            "checkpointId": checkpoint_id,
            "decision": decision,
            "classification": classification,
            "stagnantCheckpoints": stagnant_checkpoints,
            "unsuccessfulReplans": 0,
            "holdOpen": hold_open
        }))
        .into_response()
    }

    async fn auto_check_workspace_operation() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({"grant": "grant"}))
    }

    async fn auto_check_environment_check(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(body): axum::Json<serde_json::Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        state.environment_checks.lock().unwrap().push(body.clone());
        if let Some((status, body)) = state.environment_check_response.lock().unwrap().take() {
            return (status, axum::Json(body)).into_response();
        }
        axum::Json(serde_json::json!({
            "checkId": body["check"]["checkId"],
            "description": body["check"]["description"],
            "specSha256": body["spec"]["specSha256"],
            "environmentRevisionSha256": body["environmentRevisionSha256"].clone(),
            "environmentRevisionSeq": body["environmentRevisionSeq"].clone(),
            "status": "PASSED",
            "exitCode": 0,
            "expectExit": body["check"]["expectExit"],
            "passed": true,
            "diagnostic": format!("{} (exit 0, expected 0)", body["check"]["description"].as_str().unwrap_or("")),
            "logs": "environment check passed\n",
            "logsTruncated": false,
            "stdout": "environment check passed\n",
            "stderr": "",
            "stdoutTruncated": false,
            "stderrTruncated": false,
            "cleanupConfirmed": true,
            "durationMs": 5
        }))
        .into_response()
    }

    async fn auto_check_install_tool(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(_body): axum::Json<serde_json::Value>,
    ) -> axum::Json<serde_json::Value> {
        if let Some(revision) = state.install_tool_revision.lock().unwrap().clone() {
            return axum::Json(revision);
        }
        axum::Json(serde_json::json!({
            "replayed": false,
            "revision": {
                "schemaVersion": 1,
                "revisionId": "rev-2",
                "revisionSha256": "f".repeat(64),
                "seq": 1,
                "scopeKind": "CAMPAIGN",
                "scopeId": "campaign",
                "projectId": "project-1",
                "requestId": "request-1",
                "actionId": "action-1",
                "campaignId": "campaign",
                "parentRevisionSha256": "e".repeat(64),
                "basePlanSha256": "a".repeat(64),
                "baseSpecSha256": "b".repeat(64),
                "installedTools": [],
                "licensePolicy": {"allowed": ["MIT"], "denied": [], "allowUnfree": false},
                "licensePolicySha256": "c".repeat(64),
                "licenseCatalogSha256": "d".repeat(64),
                "platform": "x86_64-linux",
                "nixVersion": "2.28.3",
                "devenvVersion": "1.11.2",
                "builderImage": "fixture/environment-builder",
                "builderImageDigest": format!("sha256:{}", "a".repeat(64)),
                "builderPolicyRevision": "nix-devenv-environment-v1",
                "sandboxAttestation": {
                    "nonRoot": true,
                    "noSecrets": true,
                    "noHostNetwork": true,
                    "noHostSocket": true,
                    "noHostMount": true,
                    "sandbox": true,
                    "impure": false,
                    "boundedResources": true
                },
                "createdAt": "2026-11-10T00:00:00Z"
            }
        }))
    }

    async fn auto_check_allocate(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
    ) -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({
            "workspaceId": "ws",
            "attemptId": "attempt",
            "baseCommit": state.base,
            "generation": 1,
            "status": "ALLOCATED",
            "candidate": null,
            "capability": "capability"
        }))
    }

    async fn auto_check_write(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(request): axum::Json<factory_native::execution::WriteFilesRequest>,
    ) -> axum::http::StatusCode {
        state
            .write_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        for file in request.files {
            let path = state.root.join(&file.path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, &file.content).unwrap();
        }
        axum::http::StatusCode::NO_CONTENT
    }

    async fn auto_check_read(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(request): axum::Json<factory_native::execution::ReadFileRequest>,
    ) -> axum::Json<serde_json::Value> {
        let content = std::fs::read_to_string(state.root.join(&request.path)).unwrap_or_default();
        axum::Json(serde_json::json!({
            "path": request.path,
            "bytes": content.len(),
            "content": content,
            "truncated": false
        }))
    }

    async fn auto_check_list(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(request): axum::Json<factory_native::execution::ListDirRequest>,
    ) -> axum::Json<serde_json::Value> {
        let directory = if request.path == "." {
            state.root.clone()
        } else {
            state.root.join(&request.path)
        };
        let mut entries = std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let kind = if entry.path().is_dir() {
                    "directory"
                } else {
                    "file"
                };
                serde_json::json!({"name": name, "kind": kind})
            })
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        axum::Json(serde_json::json!({
            "path": request.path,
            "entries": entries,
            "truncated": false
        }))
    }

    async fn auto_check_grep(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(request): axum::Json<factory_native::execution::GrepRequest>,
    ) -> axum::Json<serde_json::Value> {
        let content = std::fs::read_to_string(state.root.join("src/lib.rs")).unwrap_or_default();
        let mut matches = Vec::new();
        for (index, line) in content.lines().enumerate() {
            if let Some(column) = line.find(&request.query) {
                matches.push(serde_json::json!({
                    "path": "src/lib.rs",
                    "line": index + 1,
                    "column": line[..column].chars().count() + 1,
                    "text": line
                }));
            }
        }
        axum::Json(serde_json::json!({
            "query": request.query,
            "matches": matches,
            "truncated": false,
            "filesScanned": 1
        }))
    }

    async fn auto_check_run(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
        axum::Json(request): axum::Json<factory_native::execution::ToolRunRequest>,
    ) -> axum::Json<serde_json::Value> {
        state
            .runs
            .lock()
            .unwrap()
            .push((request.argv.clone(), request.timeout_secs));
        let (exit_code, stdout, stderr) = state
            .run_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or((Some(0), String::new(), String::new()));
        axum::Json(serde_json::json!({
            "exitCode": exit_code,
            "stdout": stdout,
            "stderr": stderr,
            "stdoutTruncated": false,
            "stderrTruncated": false,
            "candidate": null,
            "snapshotSha256": "e".repeat(64),
            "workspace": {
                "workspaceId": "ws",
                "attemptId": "attempt",
                "baseCommit": state.base,
                "generation": 1,
                "status": "RUNNING",
                "candidate": null,
                "capability": "capability",
                "capabilityExpiresAtMs": 0
            },
            "confinement": {
                "mountKind": "volume",
                "hostWorkspaceMounted": false,
                "network": "none",
                "readOnlyRoot": true,
                "capabilitiesDropped": true,
                "noNewPrivileges": true,
                "image": "test/image:1"
            }
        }))
    }

    async fn auto_check_finalize(
        axum::extract::State(state): axum::extract::State<AutoCheckBackendState>,
    ) -> axum::Json<serde_json::Value> {
        state
            .finalize_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let git = |arguments: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&state.root)
                .args(arguments)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {arguments:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        git(&["add", "-A"]);
        git(&["commit", "--allow-empty", "-qm", "candidate"]);
        let commit = git(&["rev-parse", "HEAD"]);
        let tree = git(&["rev-parse", "HEAD^{tree}"]);
        axum::Json(serde_json::json!({
            "commitSha": commit,
            "treeSha": tree
        }))
    }

    async fn auto_check_cleanup() -> axum::http::StatusCode {
        axum::http::StatusCode::NO_CONTENT
    }

    struct AutoCheckHarness {
        core: reqwest::Url,
        provider_url: String,
        directory: String,
        client: reqwest::Client,
        supervisor: Supervisor,
        provider_session: std::sync::Arc<std::sync::Mutex<Option<String>>>,
        usage_tracker: std::sync::Arc<std::sync::Mutex<ProviderUsage>>,
        assignment: Assignment,
        prompts: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        runs: AutoCheckRuns,
        finalize_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        checkpoint_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        progress_requests: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        progress_rejections: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        receipts: std::sync::Arc<std::sync::Mutex<Vec<ExecutionCheckReceiptRecord>>>,
        environment_checks: std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        environment_check_response:
            std::sync::Arc<std::sync::Mutex<Option<(axum::http::StatusCode, serde_json::Value)>>>,
        tool_events:
            std::sync::Arc<std::sync::Mutex<Vec<factory_native::db::ProviderToolEventInput>>>,
        install_tool_revision: std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>>,
        provider_server: tokio::task::JoinHandle<()>,
        backend_server: tokio::task::JoinHandle<()>,
        root: std::path::PathBuf,
    }

    impl Drop for AutoCheckHarness {
        fn drop(&mut self) {
            self.provider_server.abort();
            self.backend_server.abort();
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl AutoCheckHarness {
        async fn start(
            actions: Vec<serde_json::Value>,
            run_results: Vec<(Option<i32>, String, String)>,
            checks: Vec<SpecCheck>,
        ) -> Self {
            Self::start_with_decisions(actions, run_results, checks, Vec::new()).await
        }

        async fn start_with_decisions(
            actions: Vec<serde_json::Value>,
            run_results: Vec<(Option<i32>, String, String)>,
            checks: Vec<SpecCheck>,
            progress_decisions: Vec<ContinuationDecision>,
        ) -> Self {
            use axum::routing::{delete, get, post};
            use std::sync::atomic::AtomicUsize;
            use std::sync::{Arc, Mutex};
            use tokio::sync::broadcast;

            let root = std::env::temp_dir().join(format!(
                "factory-worker-auto-check-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(root.join("src")).unwrap();
            std::fs::write(root.join("src/lib.rs"), "base\n").unwrap();
            let git = |args: &[&str]| {
                let output = std::process::Command::new("git")
                    .current_dir(&root)
                    .args(args)
                    .env("GIT_AUTHOR_NAME", "Test")
                    .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                    .env("GIT_COMMITTER_NAME", "Test")
                    .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                    .output()
                    .unwrap();
                assert!(output.status.success(), "git {args:?}: {:?}", output);
                String::from_utf8_lossy(&output.stdout).trim().to_owned()
            };
            git(&["init", "-q"]);
            git(&["add", "src/lib.rs"]);
            git(&["commit", "-qm", "base"]);
            let base = git(&["rev-parse", "HEAD"]);

            let prompts = Arc::new(Mutex::new(Vec::new()));
            let provider_state = AutoCheckProviderState {
                session: "ses_auto_check".into(),
                actions: Arc::new(Mutex::new(actions)),
                prompts: Arc::clone(&prompts),
                events: broadcast::channel(16).0,
            };
            let provider_router = axum::Router::new()
                .route("/event", get(auto_check_provider_events))
                .route("/session", post(auto_check_provider_create_session))
                .route(
                    "/session/{session}/prompt_async",
                    post(auto_check_provider_prompt),
                )
                .route(
                    "/session/{session}/message",
                    get(auto_check_provider_message),
                )
                .route(
                    "/session/{session}",
                    delete(auto_check_provider_delete).get(auto_check_provider_missing),
                )
                .with_state(provider_state);
            let provider_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let provider_addr = provider_listener.local_addr().unwrap();
            let provider_server = tokio::spawn(async move {
                axum::serve(provider_listener, provider_router)
                    .await
                    .unwrap();
            });

            let runs = Arc::new(Mutex::new(Vec::new()));
            let finalize_calls = Arc::new(AtomicUsize::new(0));
            let checkpoint_calls = Arc::new(AtomicUsize::new(0));
            let progress_requests = Arc::new(Mutex::new(Vec::new()));
            let progress_rejections = Arc::new(AtomicUsize::new(0));
            let receipts = Arc::new(Mutex::new(Vec::new()));
            let environment_checks = Arc::new(Mutex::new(Vec::new()));
            let environment_check_response = Arc::new(Mutex::new(None));
            let tool_events = Arc::new(Mutex::new(Vec::new()));
            let install_tool_revision = Arc::new(Mutex::new(None));
            let backend_state = AutoCheckBackendState {
                base: base.clone(),
                root: root.clone(),
                checks: checks.clone(),
                runs: Arc::clone(&runs),
                run_results: Arc::new(Mutex::new(run_results.into())),
                finalize_calls: Arc::clone(&finalize_calls),
                write_calls: Arc::new(AtomicUsize::new(0)),
                checkpoint_calls: Arc::clone(&checkpoint_calls),
                progress_decisions: Arc::new(Mutex::new(progress_decisions.into())),
                progress_checkpoint_hashes: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
                progress_requests: Arc::clone(&progress_requests),
                progress_rejections: Arc::clone(&progress_rejections),
                receipts: Arc::clone(&receipts),
                environment_checks: Arc::clone(&environment_checks),
                environment_check_response: Arc::clone(&environment_check_response),
                tool_events: Arc::clone(&tool_events),
                install_tool_revision: Arc::clone(&install_tool_revision),
                sequence: Arc::new(std::sync::atomic::AtomicI64::new(1)),
            };
            let backend_router = axum::Router::new()
                .route("/worker/provider_active", post(auto_check_provider_active))
                .route("/worker/provider_state", post(auto_check_agent_state))
                .route("/worker/provider_tool_event", post(auto_check_tool_event))
                .route("/worker/install_tool", post(auto_check_install_tool))
                .route(
                    "/worker/progress_checkpoint",
                    post(auto_check_progress_checkpoint),
                )
                .route(
                    "/worker/workspace_operation",
                    post(auto_check_workspace_operation),
                )
                .route("/v1/workspaces", post(auto_check_allocate))
                .route("/v1/workspaces/ws/write", post(auto_check_write))
                .route("/v1/workspaces/ws/read", post(auto_check_read))
                .route("/v1/workspaces/ws/list", post(auto_check_list))
                .route("/v1/workspaces/ws/grep", post(auto_check_grep))
                .route("/v1/workspaces/ws/run", post(auto_check_run))
                .route(
                    "/v1/workspaces/ws/environment-check",
                    post(auto_check_environment_check),
                )
                .route("/v1/workspaces/ws/finalize", post(auto_check_finalize))
                .route("/v1/workspaces/ws", delete(auto_check_cleanup))
                .with_state(backend_state);
            let backend_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let backend_addr = backend_listener.local_addr().unwrap();
            let backend_server = tokio::spawn(async move {
                axum::serve(backend_listener, backend_router).await.unwrap();
            });

            let client = reqwest::Client::new();
            let core = reqwest::Url::parse(&format!("http://{backend_addr}")).unwrap();
            let supervisor = Supervisor {
                client: client.clone(),
                base: core.clone(),
                token: "supervisor-token".into(),
                image: "test/image:1".into(),
                timeout_secs: 30,
            };
            let mut assignment = assignment_for_progress();
            let directory = root.to_string_lossy().into_owned();
            assignment.repository = directory.clone();
            assignment.action_spec.repository = directory.clone();
            assignment.action_spec.base_commit = base;
            assignment.action_spec.allowed_paths = vec!["src".into()];
            assignment.action_spec.checks = checks;
            assignment.allowed_tools = vec!["write_file".into(), "run_command".into()];
            assignment.lease.attempt_id = "attempt".into();
            assignment.execution_policy = Some(auto_check_policy());

            Self {
                core,
                provider_url: format!("http://{provider_addr}"),
                directory,
                client,
                supervisor,
                provider_session: Arc::new(Mutex::new(None)),
                usage_tracker: Arc::new(Mutex::new(ProviderUsage::default())),
                assignment,
                prompts,
                runs,
                finalize_calls,
                checkpoint_calls,
                progress_requests,
                progress_rejections,
                receipts,
                environment_checks,
                environment_check_response,
                tool_events,
                install_tool_revision,
                provider_server,
                backend_server,
                root,
            }
        }

        fn context<'a>(&'a self) -> ProviderContext<'a> {
            ProviderContext {
                client: &self.client,
                core: &self.core,
                session_token: "session-token",
                worker_id: "worker",
                session_record_id: "session-record",
                base_url: &self.provider_url,
                password: "provider-password",
                directory: &self.directory,
                api_directory: "",
                provider_kind: "openai-chat-completions",
                provider_session: &self.provider_session,
                usage_tracker: &self.usage_tracker,
                turn_policy: None,
                assignment: &self.assignment,
                supervisor: &self.supervisor,
                enforce_check_completion: true,
                environment_revision: std::sync::Mutex::new(None),
            }
        }

        async fn execute_checks(
            &self,
            checks: Vec<SpecCheck>,
        ) -> Result<Vec<super::FrozenCheckExecution>, String> {
            let context = self.context();
            let handle = WorkspaceHandle {
                workspace_id: "ws".into(),
                attempt_id: "attempt".into(),
                base_commit: "a".repeat(40),
                generation: 1,
                status: WorkspaceStatus::Allocated,
                candidate: None,
                capability: "capability".into(),
                capability_expires_at_ms: 0,
            };
            let mut dependencies = super::DependencyAcquisitionState {
                attempted: false,
                receipt: None,
            };
            let mut progress = super::TurnProgress::from_identity(
                "campaign".into(),
                "unit-1".into(),
                "attempt".into(),
                1,
                "run-test".into(),
                0,
            );
            let mut passed = std::collections::BTreeSet::new();
            let check_refs = checks.iter().collect::<Vec<_>>();
            super::execute_frozen_checks(
                &context,
                &handle,
                &mut dependencies,
                &mut progress,
                &mut passed,
                check_refs,
                None,
            )
            .await
            .map_err(|error| error.to_string())
        }

        async fn run(
            &self,
        ) -> Result<factory_native::workspace::CandidateRevision, Box<dyn std::error::Error>>
        {
            Ok(self.run_with_provenance().await?.candidate)
        }

        async fn run_with_provenance(
            &self,
        ) -> Result<super::ProviderRun, Box<dyn std::error::Error>> {
            super::run_provider_tool_loop(&self.context()).await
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
                sha256: sha256_hex(content.as_bytes()),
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
            id: "build".into(),
            kind: "build".into(),

            tags: Vec::new(),
            description: "frozen environment build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 30,
            environment_plan_id: Some(binding.plan.plan_id.clone()),
            environment_spec_sha256: Some(binding.spec.spec_sha256.clone()),
        }
    }

    #[tokio::test]
    async fn install_tool_parse_is_bounded_and_worker_clears_checks_and_reruns_on_new_revision() {
        use factory_native::planning::environment_revision::{
            InstallToolRequest, SCOPE_CAMPAIGN, base_environment_revision,
        };
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        // Parse validation: bounded request only; arbitrary expressions/URLs
        // and missing environment binding are rejected.
        let mut harness =
            AutoCheckHarness::start(Vec::new(), Vec::new(), vec![check.clone()]).await;
        let definition = factory_native::tool_registry::builtin_definition("install_tool").unwrap();
        harness.assignment.allowed_tools = vec![
            "write_file".into(),
            "run_command".into(),
            "install_tool".into(),
        ];
        harness.assignment.environment_execution = Some(binding.clone());
        let input = ToolCallInput {
            arguments: json!({"package":"ripgrep","version":"14","reason":"search"}),
            ..Default::default()
        };
        let context = harness.context();
        let call = super::validate_tool_call(&context, &definition, &input).unwrap();
        match call {
            ToolCall::InstallTool { request } => {
                assert_eq!(request.package, "ripgrep");
                assert_eq!(request.version, "14");
            }
            other => panic!("unexpected call {other:?}"),
        }
        for bad in [
            json!({"package":"nixpkgs#ripgrep"}),
            json!({"package":"/nix/store/abc"}),
            json!({"package":"https://example.invalid/x"}),
            json!({"package":"ripgrep","network":true}),
        ] {
            let bad_input = ToolCallInput {
                arguments: bad,
                ..Default::default()
            };
            assert!(super::validate_tool_call(&context, &definition, &bad_input).is_err());
        }
        drop(context);
        drop(harness);

        // End-to-end loop: a passing check is cleared by a successful
        // install_tool and the final nudge reruns it against the new revision.
        let mut binding = valid_environment_execution();
        let base_revision = base_environment_revision(
            &binding.plan,
            &binding.spec,
            SCOPE_CAMPAIGN,
            "campaign",
            "rev-1",
            "2026-11-10T00:00:00Z",
        )
        .unwrap();
        let base_sha = base_revision.revision_sha256.clone();
        binding.revision = Some(base_revision.clone());
        let check = environment_bound_check(&binding);
        let mut harness = AutoCheckHarness::start(
            vec![
                auto_check_write_action(),
                json!({
                    "type":"tool_request",
                    "call_id":"check-before-install",
                    "tool":"run_command",
                    "argv":["cargo","build"],
                    "timeout_secs":30
                }),
                json!({
                    "type":"tool_request",
                    "call_id":"install-1",
                    "tool":"install_tool",
                    "arguments":{"package":"ripgrep","version":"14","reason":"search"}
                }),
                auto_check_final_action(),
            ],
            vec![(
                Some(0),
                "ok
"
                .into(),
                String::new(),
            )],
            vec![check],
        )
        .await;
        let installed_tool =
            factory_native::planning::environment_revision::InstalledEnvironmentTool {
                name: "ripgrep".into(),
                attr: "ripgrep".into(),
                version_constraint: "14".into(),
                version: "14.1.0".into(),
                license: "MIT".into(),
                unfree: false,
                store_path: format!("/nix/store/{}-ripgrep", "c".repeat(32)),
                closure_sha256: "d".repeat(64),
                closure_paths: vec![format!("/nix/store/{}-ripgrep", "c".repeat(32))],
                attribution: "fixture".into(),
                request_sha256: InstallToolRequest {
                    package: "ripgrep".into(),
                    attr: String::new(),
                    version: "14".into(),
                    reason: "search".into(),
                }
                .request_sha256(),
                sandbox_attestation: factory_native::planning::environment::SandboxAttestation {
                    non_root: true,
                    no_secrets: true,
                    no_host_network: true,
                    no_host_socket: true,
                    no_host_mount: true,
                    sandbox: true,
                    impure: false,
                    bounded_resources: true,
                },
            };
        let next_revision = base_revision
            .with_installed_tool("rev-2", 1, installed_tool, "2026-11-10T00:00:01Z")
            .unwrap();
        let next_sha = next_revision.revision_sha256.clone();
        *harness.install_tool_revision.lock().unwrap() = Some(json!({
            "replayed": false,
            "revision": next_revision,
        }));
        harness.assignment.environment_execution = Some(binding);
        harness.assignment.action_spec.environment_required = true;
        harness.assignment.allowed_tools = vec![
            "write_file".into(),
            "run_command".into(),
            "install_tool".into(),
        ];
        let run = harness.run_with_provenance().await.expect("loop completes");
        assert_eq!(run.candidate.commit_sha.len(), 40);
        let requests = harness.environment_checks.lock().unwrap();
        assert_eq!(requests.len(), 2, "check must rerun after install_tool");
        assert_eq!(requests[0]["environmentRevisionSha256"], base_sha);
        assert_eq!(requests[0]["environmentRevisionSeq"], 0);
        assert_eq!(requests[1]["environmentRevisionSha256"], next_sha);
        assert_eq!(requests[1]["environmentRevisionSeq"], 1);
        let check_events = harness
            .tool_events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| event.tool == "run_command" && event.decision == "RESULT")
            .count();
        assert_eq!(check_events, 2);
        let install_request = harness
            .tool_events
            .lock()
            .unwrap()
            .iter()
            .find(|event| event.tool == "install_tool" && event.decision == "REQUEST")
            .cloned()
            .expect("install tool request event");
        assert_eq!(install_request.call_id, "install-1");
        let _ = InstallToolRequest {
            package: "ripgrep".into(),
            attr: String::new(),
            version: "14".into(),
            reason: "search".into(),
        };
    }

    #[tokio::test]
    async fn worker_uses_the_frozen_builder_check_path_instead_of_generic_run() {
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        let mut harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            Vec::new(),
            vec![check.clone()],
        )
        .await;
        harness.assignment.environment_execution = Some(binding.clone());
        harness.assignment.action_spec.environment_required = true;
        let executions = harness
            .execute_checks(vec![check.clone()])
            .await
            .expect("environment check executed");
        assert_eq!(executions.len(), 1);
        assert!(executions[0].passed);
        assert_eq!(executions[0].stdout, "environment check passed\n");
        assert!(
            harness.runs.lock().unwrap().is_empty(),
            "the generic supervisor run route must not be used for an environment-bound check"
        );
        let requests = harness.environment_checks.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request["check"]["checkId"], "build");
        assert_eq!(request["check"]["description"], check.description);
        assert_eq!(
            request["check"]["argv"],
            serde_json::json!(["cargo", "build"])
        );
        assert_eq!(request["check"]["timeoutSecs"], 30);
        assert_eq!(request["check"]["expectExit"], 0);
        assert_eq!(request["image"], binding.spec.builder_image);
        assert_eq!(request["digest"], binding.spec.builder_image_digest);
        assert_eq!(request["spec"]["specSha256"], binding.spec.spec_sha256);
        assert_eq!(request["plan"]["planSha256"], binding.plan.plan_sha256);
        assert!(
            request.get("workspaceVolume").is_none(),
            "the Worker must never send a workspace volume"
        );
    }

    #[tokio::test]
    async fn worker_refuses_an_environment_bound_check_without_the_campaign_binding() {
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        let mut harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            Vec::new(),
            vec![check.clone()],
        )
        .await;
        harness.assignment.action_spec.environment_required = true;
        let error = harness
            .execute_checks(vec![check])
            .await
            .expect_err("missing environment binding must fail closed");
        assert!(error.contains("ENVIRONMENT_PLAN_REQUIRED"), "{error}");
        assert!(harness.environment_checks.lock().unwrap().is_empty());
        assert!(harness.runs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn worker_surfaces_environment_check_failure_and_timeout() {
        let binding = valid_environment_execution();
        let check = environment_bound_check(&binding);
        let mut harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            Vec::new(),
            vec![check.clone()],
        )
        .await;
        harness.assignment.environment_execution = Some(binding.clone());
        harness.assignment.action_spec.environment_required = true;
        *harness.environment_check_response.lock().unwrap() = Some((
            axum::http::StatusCode::OK,
            serde_json::json!({
                "checkId": "build",
                "description": check.description,
                "specSha256": binding.spec.spec_sha256,
                "status": "FAILED",
                "exitCode": 2,
                "expectExit": 0,
                "passed": false,
                "diagnostic": "build the frozen workspace (exit 2, expected 0): error[E0001]",
                "logs": "compile failed\n",
                "logsTruncated": false,
                "stdout": "compile failed\n",
                "stderr": "error[E0001]\n",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "cleanupConfirmed": true,
                "durationMs": 9
            }),
        ));
        let executions = harness
            .execute_checks(vec![check.clone()])
            .await
            .expect("a failed check is a typed result, not an execution error");
        assert!(!executions[0].passed);
        assert_eq!(executions[0].exit_code, Some(2));
        assert_eq!(executions[0].stdout, "compile failed\n");
        assert_eq!(executions[0].stderr, "error[E0001]\n");

        *harness.environment_check_response.lock().unwrap() = Some((
            axum::http::StatusCode::GATEWAY_TIMEOUT,
            serde_json::json!({
                "code": "ENVIRONMENT_BUILD_TIMEOUT",
                "error": "the environment check exceeded its wall-clock bound"
            }),
        ));
        let error = harness
            .execute_checks(vec![check])
            .await
            .expect_err("timeout must fail closed");
        assert!(error.contains("ENVIRONMENT_BUILD_TIMEOUT"), "{error}");
        assert!(error.contains("504"), "{error}");
    }

    #[tokio::test]
    async fn worker_executes_missing_frozen_checks_and_finalizes_without_extra_model_turn() {
        let check = SpecCheck {
            id: "build".into(),
            kind: "build".into(),

            tags: Vec::new(),
            description: "cargo build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 120,
            environment_plan_id: None,
            environment_spec_sha256: None,
        };
        let harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![check.clone()],
        )
        .await;
        let run = harness
            .run_with_provenance()
            .await
            .expect("candidate was finalized");
        assert_eq!(run.candidate.commit_sha.len(), 40);
        assert_eq!(
            run.final_source,
            factory_native::quality::CandidateFinalSource::ModelFinal,
            "a normal provider final is never relabelled as salvage"
        );
        assert!(
            run.salvage.is_none(),
            "a normal model final must not emit stagnation evidence"
        );
        assert_eq!(
            harness.prompts.lock().unwrap().len(),
            2,
            "passing deterministic checks must not require another model turn"
        );
        assert_eq!(
            harness
                .finalize_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)],
            "only the exact frozen argv and timeout may be executed"
        );
    }

    fn stagnation_check() -> SpecCheck {
        SpecCheck {
            id: "build".into(),
            kind: "build".into(),

            tags: Vec::new(),
            description: "cargo build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 120,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    #[test]
    fn partial_environment_binding_is_refused_before_execution() {
        let mut check = stagnation_check();
        assert!(super::check_environment_binding_error(&check).is_none());
        check.environment_plan_id = Some("plan-1".into());
        assert!(
            super::check_environment_binding_error(&check)
                .is_some_and(|error| error.contains("ENVIRONMENT_PLAN_REQUIRED"))
        );
        check.environment_spec_sha256 = Some("a".repeat(64));
        assert!(super::check_environment_binding_error(&check).is_none());
    }

    #[tokio::test]
    async fn worker_salvages_a_changed_candidate_after_diagnose_when_all_frozen_checks_pass() {
        use std::sync::atomic::Ordering;

        let check = stagnation_check();
        let harness = AutoCheckHarness::start_with_decisions(
            vec![auto_check_final_action(), auto_check_write_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![check.clone()],
            vec![
                ContinuationDecision::Continue,
                ContinuationDecision::Diagnose,
            ],
        )
        .await;
        let run = harness
            .run_with_provenance()
            .await
            .expect("a changed candidate with passing frozen checks is salvageable");
        assert_eq!(run.candidate.commit_sha.len(), 40);
        assert_eq!(
            run.final_source,
            factory_native::quality::CandidateFinalSource::StagnationSalvage
        );
        let salvage = run
            .salvage
            .as_ref()
            .expect("salvage must carry the work-item claim");
        assert_eq!(salvage.work_item_id, "unit-1");
        assert_eq!(
            harness.prompts.lock().unwrap().len(),
            2,
            "the salvage itself must not request another model turn"
        );
        assert_eq!(
            harness.finalize_calls.load(Ordering::SeqCst),
            1,
            "the worker must submit exactly one candidate"
        );
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)],
            "salvage may only execute each missing frozen check once"
        );
        let receipts = harness.receipts.lock().unwrap();
        assert_eq!(receipts.len(), 1, "a check receipt must be recorded");
        assert_eq!(receipts[0].outcome, "PASS");
        assert_eq!(
            harness.checkpoint_calls.load(Ordering::SeqCst),
            2,
            "the provisional and Diagnose checkpoints are submitted; salvage must not add a later progress decision"
        );
        assert_eq!(
            harness.progress_rejections.load(Ordering::SeqCst),
            0,
            "checkpoint ids must not be reused with different content"
        );
        let requests = harness.progress_requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let diagnose_id = requests[1]
            .pointer("/checkpoint/checkpointId")
            .and_then(serde_json::Value::as_str)
            .expect("diagnose checkpoint id");
        assert!(
            !diagnose_id.ends_with("-salvage"),
            "salvage must not submit a later checkpoint that supersedes the Diagnose decision: {diagnose_id}"
        );
    }

    #[tokio::test]
    async fn worker_diagnose_without_a_final_nudge_returns_the_original_halt() {
        use std::sync::atomic::Ordering;

        let harness = AutoCheckHarness::start_with_decisions(
            vec![auto_check_write_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![stagnation_check()],
            vec![ContinuationDecision::Diagnose],
        )
        .await;
        let error = harness
            .run()
            .await
            .expect_err("salvage requires at least one deterministic final nudge");
        let halt = error
            .downcast_ref::<WorkerProgressHalt>()
            .expect("the original progress halt must be returned");
        assert_eq!(halt.decision, ContinuationDecision::Diagnose);
        assert!(
            harness.runs.lock().unwrap().is_empty(),
            "no frozen check may run before the final-nudge prerequisite is met"
        );
        assert!(harness.receipts.lock().unwrap().is_empty());
        assert_eq!(harness.finalize_calls.load(Ordering::SeqCst), 0);
        assert_eq!(harness.checkpoint_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn worker_diagnose_with_a_failing_frozen_check_returns_the_original_halt() {
        use std::sync::atomic::Ordering;

        let check = stagnation_check();
        let harness = AutoCheckHarness::start_with_decisions(
            vec![auto_check_final_action(), auto_check_write_action()],
            vec![(Some(1), String::new(), "compile error\n".into())],
            vec![check.clone()],
            vec![
                ContinuationDecision::Continue,
                ContinuationDecision::Diagnose,
            ],
        )
        .await;
        let error = harness
            .run()
            .await
            .expect_err("a failing frozen check must not produce a candidate");
        let halt = error
            .downcast_ref::<WorkerProgressHalt>()
            .expect("the original progress halt must be returned");
        assert_eq!(halt.decision, ContinuationDecision::Diagnose);
        assert_eq!(halt.work_item_id, "unit-1");
        assert_eq!(
            harness.finalize_calls.load(Ordering::SeqCst),
            1,
            "the workspace is finalized only to bind exact-candidate check receipts; no candidate is submitted after a failed check"
        );
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)]
        );
        assert_eq!(harness.prompts.lock().unwrap().len(), 2);
        let receipts = harness.receipts.lock().unwrap();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].outcome, "FAIL");
        assert_eq!(harness.checkpoint_calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn worker_diagnose_without_a_write_returns_the_original_halt() {
        use std::sync::atomic::Ordering;

        let harness = AutoCheckHarness::start_with_decisions(
            vec![auto_check_final_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![stagnation_check()],
            vec![ContinuationDecision::Diagnose],
        )
        .await;
        let error = harness
            .run()
            .await
            .expect_err("an unchanged workspace must not be salvaged");
        let halt = error
            .downcast_ref::<WorkerProgressHalt>()
            .expect("the original progress halt must be returned");
        assert_eq!(halt.decision, ContinuationDecision::Diagnose);
        assert!(
            harness.runs.lock().unwrap().is_empty(),
            "no frozen check may run when nothing was written"
        );
        assert!(harness.receipts.lock().unwrap().is_empty());
        assert_eq!(harness.finalize_calls.load(Ordering::SeqCst), 0);
        assert_eq!(harness.prompts.lock().unwrap().len(), 1);
        assert_eq!(harness.checkpoint_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn worker_escalate_is_never_salvaged_even_with_passing_checks() {
        use std::sync::atomic::Ordering;

        let harness = AutoCheckHarness::start_with_decisions(
            vec![auto_check_write_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![stagnation_check()],
            vec![ContinuationDecision::Escalate],
        )
        .await;
        let error = harness
            .run()
            .await
            .expect_err("only a Diagnose decision may be salvaged");
        let halt = error
            .downcast_ref::<WorkerProgressHalt>()
            .expect("the original progress halt must be returned");
        assert_eq!(halt.decision, ContinuationDecision::Escalate);
        assert!(
            harness.runs.lock().unwrap().is_empty(),
            "an escalation must not run or accept frozen checks"
        );
        assert!(harness.receipts.lock().unwrap().is_empty());
        assert_eq!(harness.finalize_calls.load(Ordering::SeqCst), 0);
        assert_eq!(harness.prompts.lock().unwrap().len(), 1);
        assert_eq!(harness.checkpoint_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn worker_never_executes_a_model_command_that_is_not_the_exact_frozen_argv() {
        let check = SpecCheck {
            id: "build".into(),
            kind: "build".into(),

            tags: Vec::new(),
            description: "cargo build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 120,
            environment_plan_id: None,
            environment_spec_sha256: None,
        };
        let harness = AutoCheckHarness::start(
            vec![
                auto_check_write_action(),
                serde_json::json!({
                    "type": "tool_request",
                    "call_id": "run-1",
                    "tool": "run_command",
                    "argv": ["cargo", "test"],
                    "timeout_secs": 60
                }),
                auto_check_final_action(),
            ],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![check.clone()],
        )
        .await;
        let candidate = harness.run().await.expect("candidate was finalized");
        assert_eq!(candidate.commit_sha.len(), 40);
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)],
            "an unauthorized model command must never reach the Supervisor"
        );
        assert_eq!(
            harness
                .finalize_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[test]
    fn worker_refuses_a_local_tool_without_the_exact_live_core_grant() {
        let now = Utc::now().timestamp_millis();
        let projection = |attempt: &str,
                          work_unit: &str,
                          expires_at_ms: i64|
         -> factory_native::agent_tools::AgentToolGrantProjection {
            factory_native::agent_tools::AgentToolGrantProjection {
                grant_id: "grant-write".into(),
                attempt_id: attempt.into(),
                session_id: attempt.into(),
                work_unit_id: Some(work_unit.into()),
                tool_id: "write_file".into(),
                source_id: "workspace".into(),
                capability_class: factory_native::agent_tools::ToolCapabilityClass::WriteScoped,
                scope: factory_native::agent_tools::ToolGrantScope {
                    paths: vec!["src".into()],
                    argv: Vec::new(),
                    urls: Vec::new(),
                    lease_id: Some(work_unit.into()),
                    network: false,
                },
                expires_at: "2026-11-25T00:00:00Z".into(),
                expires_at_ms,
            }
        };
        let mut assignment = assignment_for_progress();
        assignment.tool_grant_required = true;
        assignment.allowed_tools = vec!["write_file".into()];
        assert!(
            validate_assignment_tool_grant(&assignment, "write_file", &["src/lib.rs"], &[])
                .is_err()
        );

        assignment.tool_grants = vec![projection("other-attempt", "unit-1", now + 60_000)];
        assert!(
            validate_assignment_tool_grant(&assignment, "write_file", &["src/lib.rs"], &[])
                .is_err()
        );

        assignment.tool_grants = vec![projection("attempt", "unit-1", now + 60_000)];
        validate_assignment_tool_grant(&assignment, "write_file", &["src/lib.rs"], &[]).unwrap();
        assert!(
            validate_assignment_tool_grant(&assignment, "write_file", &["outside.txt"], &[])
                .is_err()
        );

        assignment.tool_grants = vec![projection("attempt", "unit-1", now - 1)];
        assert!(
            validate_assignment_tool_grant(&assignment, "write_file", &["src/lib.rs"], &[])
                .is_err()
        );
    }

    #[tokio::test]
    async fn worker_reruns_a_check_after_a_later_write_changes_the_candidate() {
        let check = SpecCheck {
            id: "build".into(),
            kind: "build".into(),

            tags: Vec::new(),
            description: "cargo build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 120,
            environment_plan_id: None,
            environment_spec_sha256: None,
        };
        let harness = AutoCheckHarness::start(
            vec![
                auto_check_write_action(),
                serde_json::json!({
                    "type": "tool_request",
                    "call_id": "run-1",
                    "tool": "run_command",
                    "argv": ["cargo", "build"],
                    "timeout_secs": 120
                }),
                serde_json::json!({
                    "type": "tool_request",
                    "call_id": "write-2",
                    "tool": "write_file",
                    "path": "src/lib.rs",
                    "content": "changed again\n"
                }),
                auto_check_final_action(),
            ],
            vec![
                (Some(0), "first build\n".into(), String::new()),
                (Some(0), "second build\n".into(), String::new()),
            ],
            vec![check.clone()],
        )
        .await;
        let candidate = harness.run().await.expect("candidate was finalized");
        assert_eq!(candidate.commit_sha.len(), 40);
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![
                (check.command.clone(), check.timeout_secs as u64),
                (check.command.clone(), check.timeout_secs as u64)
            ],
            "a check receipt for an older candidate must not accept the final tree"
        );
        assert_eq!(
            harness
                .finalize_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn worker_feeds_failed_frozen_check_back_and_never_finalizes_failed_candidate() {
        let check = SpecCheck {
            id: "test".into(),
            kind: "test".into(),

            tags: Vec::new(),
            description: "cargo test".into(),
            command: vec!["cargo".into(), "test".into()],
            expect_exit: 0,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        };
        let noisy = "x".repeat(20_000);
        let harness = AutoCheckHarness::start(
            vec![
                auto_check_write_action(),
                auto_check_final_action(),
                serde_json::json!({"type": "provider_error"}),
            ],
            vec![(Some(1), noisy.clone(), noisy.clone())],
            vec![check.clone()],
        )
        .await;
        let result = harness.run().await;
        assert!(result.is_err(), "a failed frozen check must not finalize");
        assert_eq!(
            harness
                .finalize_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            0,
            "no candidate may be submitted on a failing check"
        );
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)]
        );
        let prompts = harness.prompts.lock().unwrap();
        assert_eq!(
            prompts.len(),
            3,
            "the worker must continue with the check failure observation"
        );
        let failure_prompt = prompts[2]
            .pointer("/parts/0/text")
            .and_then(serde_json::Value::as_str)
            .expect("failure observation text");
        assert!(failure_prompt.contains("Frozen check test FAILED"));
        assert!(failure_prompt.contains("expected=0"));
        assert!(
            failure_prompt.len() < 20_000,
            "check output must stay bounded: {} bytes",
            failure_prompt.len()
        );
    }

    fn check_receipt(
        call_id: &str,
        outcome: &str,
        result: &str,
        fail_to_pass: bool,
    ) -> ExecutionCheckReceiptRecord {
        ExecutionCheckReceiptRecord {
            receipt_id: format!("receipt-{call_id}"),
            campaign_id: "campaign".into(),
            work_item_id: "unit-1".into(),
            attempt_id: "attempt-1".into(),
            session_record_id: "session".into(),
            sequence: 1,
            call_id: call_id.into(),
            check_id: "build".into(),
            suite: "check:cargo\u{0}test".into(),
            candidate_sha256: "c".repeat(64),
            candidate_commit_sha: String::new(),
            candidate_tree_sha: String::new(),
            exit_code: Some(if outcome == "PASS" { 0 } else { 1 }),
            expected_exit: 0,
            outcome: outcome.into(),
            result_sha256: sha256_hex(result.as_bytes()),
            fail_to_pass,

            environment_revision_sha256: String::new(),
            environment_revision_seq: 0,
        }
    }

    #[test]
    fn first_action_instruction_requires_a_write_only_when_authorized() {
        let write = vec![
            factory_native::tool_registry::builtin_definition("write_file").unwrap(),
            factory_native::tool_registry::builtin_definition("run_command").unwrap(),
        ];
        let instruction = opencode_first_action_instruction(&write);
        assert!(instruction.contains("FIRST response MUST be exactly one tool_request"));
        assert!(!instruction.contains("tool\":\"write_file"));
        let with_gateway = vec![
            factory_native::tool_registry::builtin_definition("write_file").unwrap(),
            factory_native::tool_registry::builtin_definition("gateway_call").unwrap(),
        ];
        assert!(opencode_first_action_instruction(&with_gateway).contains("gateway_call"));
        let read_only = vec![
            factory_native::tool_registry::builtin_definition("read_file").unwrap(),
            factory_native::tool_registry::builtin_definition("list_dir").unwrap(),
            factory_native::tool_registry::builtin_definition("grep").unwrap(),
        ];
        let instruction = opencode_first_action_instruction(&read_only);
        assert!(instruction.contains("read-only"));
        assert!(!instruction.contains("FIRST response MUST"));
        assert!(!instruction.contains("write_file"));
    }

    #[test]
    fn final_requires_every_frozen_check_to_pass() {
        let checks = vec![
            SpecCheck {
                id: "build".into(),
                kind: "build".into(),

                tags: Vec::new(),
                description: "build".into(),
                command: vec!["cargo".into(), "build".into()],
                expect_exit: 0,
                timeout_secs: 120,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "negative".into(),
                kind: "negative".into(),

                tags: Vec::new(),
                description: "reject empty name".into(),
                command: vec!["gym".into(), "member".into(), "add".into()],
                expect_exit: 1,
                timeout_secs: 30,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
        ];
        let tools = vec!["write_file".to_string(), "run_command".to_string()];
        let mut passed = std::collections::BTreeSet::new();
        let message = missing_check_instructions(&checks, &tools, &passed).unwrap();
        assert!(message.contains("build (build)"));
        assert!(message.contains("negative (reject empty name)"));
        assert!(message.contains("expected exit 1"));
        passed.insert("build".into());
        let message = missing_check_instructions(&checks, &tools, &passed).unwrap();
        assert!(!message.contains("build (build)"));
        assert!(message.contains("negative (reject empty name)"));
        passed.insert("negative".into());
        assert!(missing_check_instructions(&checks, &tools, &passed).is_none());
        assert!(
            missing_check_instructions(&checks, &["write_file".to_string()], &passed).is_none()
        );
    }

    fn context_test_repo() -> (std::path::PathBuf, String) {
        let root = std::env::temp_dir().join(format!(
            "factory-worker-context-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "fn base() {}\n").unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["add", "src/lib.rs"]);
        git(&["commit", "-qm", "base"]);
        let commit = git(&["rev-parse", "HEAD"]);
        (root, commit)
    }

    fn context_test_facts(repo: &std::path::Path, commit: &str) -> ContextFacts {
        ContextFacts {
            objective: "SENSITIVE_OBJECTIVE_BODY".into(),
            acceptance_criteria: vec!["tests pass".into()],
            constraints: vec!["allowed_paths=src".into()],
            repo: repo.to_string_lossy().into_owned(),
            branch: "main".into(),
            commit: commit.into(),
            candidate_tree: Some("c".repeat(40)),
            changed_files: vec!["src/lib.rs".into()],
            next_actions: vec!["fix and rerun frozen checks".into()],
            evidence_refs: vec!["action-spec:evidence".into()],
            facts: vec![format!("frozen_base_commit={commit}")],
            ..Default::default()
        }
    }

    #[test]
    fn context_runtime_clears_compacts_hands_off_and_validates_probes() {
        let (repo, commit) = context_test_repo();
        let facts = context_test_facts(&repo, &commit);
        let mut runtime = WorkerContextRuntime::new(ContextPolicy::default(), facts.clone());
        runtime.push_tool_result("call-1", "TOP_SECRET_TOOL_RESULT_BODY");
        let observation = runtime.observe_turn(facts.clone(), 1_000, Some(900), 0);
        assert!(observation.error.is_none());
        let kinds: Vec<String> = observation
            .events
            .iter()
            .map(|event| {
                event
                    .detail
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "kind=context.cleared",
                "kind=context.compacted",
                "kind=context.compacted",
                "kind=context.handoff",
            ]
        );
        assert!(observation.events.iter().all(|event| {
            event.call_id.starts_with("context.")
                && !event.detail.contains("TOP_SECRET_TOOL_RESULT_BODY")
                && !event.detail.contains("SENSITIVE_OBJECTIVE_BODY")
                && !event.detail.contains(&repo.to_string_lossy().to_string())
                && !event.detail.contains(&commit)
                && !event.detail.contains("fix and rerun frozen checks")
        }));
        assert_eq!(runtime.clears, 1);
        assert_eq!(runtime.compactions, 2);
        assert_eq!(runtime.handoffs, 1);
        assert!(runtime.tool_results[0].cleared);
        assert_eq!(runtime.tool_results[0].content, "[cleared]");
        assert_eq!(runtime.handler.consecutive_compactions(), 0);
        assert!(runtime.handler.pending_probes().is_none());
        let note = runtime.active_prompt_note().expect("handoff note");
        assert!(note.contains("Deterministic context handoff"));
        assert!(note.contains("fix and rerun frozen checks"));
        assert!(note.contains("[cleared]"));
        assert!(!note.contains("TOP_SECRET_TOOL_RESULT_BODY"));
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn context_handoff_probe_mismatch_fails_closed() {
        let repo = std::env::temp_dir().join(format!(
            "factory-worker-context-probe-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&repo).unwrap();
        let fake_commit = "a".repeat(40);
        let facts = context_test_facts(&repo, &fake_commit);
        let mut runtime = WorkerContextRuntime::new(ContextPolicy::default(), facts.clone());
        let observation = runtime.observe_turn(facts.clone(), 1_000, Some(900), 0);
        assert!(matches!(observation.error, Some(ContextError::ProbeFailed)));
        assert!(observation.events.iter().any(|event| {
            event.detail.contains("kind=context.handoff")
                && event.detail.contains("status=probe_failed")
        }));
        assert_eq!(runtime.handler.consecutive_compactions(), 2);
        assert!(runtime.handler.pending_probes().is_some());
        let probes = vec![
            ContextProbe {
                name: "candidate_tree".into(),
                expected: "d".repeat(40),
            },
            ContextProbe {
                name: "evidence_ref".into(),
                expected: "missing-evidence".into(),
            },
            ContextProbe {
                name: "unknown_probe".into(),
                expected: "value".into(),
            },
        ];
        assert_eq!(
            validate_worker_context_probes(&probes, &facts),
            vec![false, false, false]
        );
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn context_window_prefers_assignment_then_positive_override() {
        let mut assignment = assignment_for_progress();
        assert_eq!(provider_context_window_tokens(&assignment), 128_000);
        assignment.context_window_tokens = Some(64_000);
        assert_eq!(provider_context_window_tokens(&assignment), 64_000);
        assignment.context_window_tokens = Some(0);
        assert_eq!(provider_context_window_tokens(&assignment), 128_000);
    }

    #[test]
    fn read_only_tools_validate_scope_and_deny_without_host_access() {
        let mut assignment = assignment_for_progress();
        assignment.allowed_tools = vec![
            "write_file".into(),
            "read_file".into(),
            "list_dir".into(),
            "grep".into(),
        ];
        assignment.action_spec.excluded_paths = vec!["generated".into()];
        let client = reqwest::Client::new();
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: core.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let provider_session = std::sync::Arc::new(std::sync::Mutex::new(None));
        let usage_tracker = std::sync::Arc::new(std::sync::Mutex::new(
            factory_native::provider_patch::ProviderUsage::default(),
        ));
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session-token",
            worker_id: "worker",
            session_record_id: "session-record",
            base_url: "",
            password: "",
            directory: "",
            api_directory: "",
            provider_kind: "openai-chat-completions",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: true,
            environment_revision: std::sync::Mutex::new(None),
        };
        let definitions = assignment_tool_definitions(&assignment).unwrap();
        validate_provider_tools(&definitions).unwrap();
        let call = |tool: &str, input: ToolCallInput| {
            let definition = definitions
                .iter()
                .find(|definition| definition.id == tool)
                .unwrap();
            validate_tool_call(&context, definition, &input)
        };
        assert_eq!(
            call(
                "read_file",
                ToolCallInput {
                    path: "src/lib.rs".into(),
                    ..ToolCallInput::default()
                }
            ),
            Ok(ToolCall::ReadFile {
                path: "src/lib.rs".into()
            })
        );
        assert_eq!(
            call(
                "list_dir",
                ToolCallInput {
                    path: "src".into(),
                    ..ToolCallInput::default()
                }
            ),
            Ok(ToolCall::ListDir { path: "src".into() })
        );
        assert_eq!(
            call(
                "grep",
                ToolCallInput {
                    path: "src".into(),
                    query: "needle".into(),
                    ..ToolCallInput::default()
                }
            ),
            Ok(ToolCall::Grep {
                path: "src".into(),
                query: "needle".into()
            })
        );
        assert!(
            call(
                "read_file",
                ToolCallInput {
                    path: "docs/guide.md".into(),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        assert!(
            call(
                "read_file",
                ToolCallInput {
                    path: "../escape".into(),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        assert!(
            call(
                "read_file",
                ToolCallInput {
                    path: "/etc/passwd".into(),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        assert!(
            call(
                "read_file",
                ToolCallInput {
                    path: "generated/out.rs".into(),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        assert!(
            call(
                "grep",
                ToolCallInput {
                    path: "src".into(),
                    query: String::new(),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        assert!(
            call(
                "read_file",
                ToolCallInput {
                    path: "src/lib.rs".into(),
                    arguments: json!({"query": "unexpected"}),
                    ..ToolCallInput::default()
                }
            )
            .is_err()
        );
        let patch_definition =
            factory_native::tool_registry::builtin_definition("patch_file").unwrap();
        assert!(
            super::normalize_tool_call(
                &patch_definition,
                &ToolCallInput {
                    path: "src/lib.rs".into(),
                    edits: vec![factory_native::tool_registry::PatchEdit {
                        old_text: "a".into(),
                        new_text: "b".into(),
                    }],
                    ..ToolCallInput::default()
                }
            )
            .is_ok()
        );
    }

    #[test]
    fn read_only_tools_are_removed_from_the_provider_catalog_and_denied() {
        let mut assignment = assignment_for_progress();
        assignment.allowed_tools = vec!["write_file".into()];
        let client = reqwest::Client::new();
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: core.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let provider_session = std::sync::Arc::new(std::sync::Mutex::new(None));
        let usage_tracker = std::sync::Arc::new(std::sync::Mutex::new(
            factory_native::provider_patch::ProviderUsage::default(),
        ));
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session-token",
            worker_id: "worker",
            session_record_id: "session-record",
            base_url: "",
            password: "",
            directory: "",
            api_directory: "",
            provider_kind: "openai-chat-completions",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: true,
            environment_revision: std::sync::Mutex::new(None),
        };
        let definitions = assignment_tool_definitions(&assignment).unwrap();
        validate_provider_tools(&definitions).unwrap();
        assert_eq!(
            definitions
                .iter()
                .map(|definition| definition.id.as_str())
                .collect::<Vec<_>>(),
            vec!["write_file"]
        );
        for tool in ["read_file", "list_dir", "grep"] {
            assert!(!definitions.iter().any(|definition| definition.id == tool));
            assert!(decide_tool(&context, tool, "src/lib.rs", "", &[], 60).is_err());
        }
        let dynamic = super::codex_dynamic_tools(&context).unwrap();
        assert!(dynamic.iter().all(|tool| {
            !matches!(
                tool,
                factory_native::protocol::DynamicToolSpec::Function { name, .. }
                    if matches!(name.as_str(), "read_file" | "list_dir" | "grep")
            )
        }));
        let upstream = super::codex_upstream_tools(&definitions);
        assert!(upstream.iter().all(|tool| {
            !matches!(
                tool.get("name").and_then(serde_json::Value::as_str),
                Some("read_file" | "list_dir" | "grep")
            )
        }));
    }

    #[tokio::test]
    async fn provider_read_only_tools_execute_and_final_without_write_is_allowed() {
        let mut harness = AutoCheckHarness::start(
            vec![
                json!({
                    "type": "tool_request",
                    "call_id": "read-1",
                    "tool": "read_file",
                    "path": "src/lib.rs"
                }),
                json!({
                    "type": "tool_request",
                    "call_id": "list-1",
                    "tool": "list_dir",
                    "path": "src"
                }),
                json!({
                    "type": "tool_request",
                    "call_id": "grep-1",
                    "tool": "grep",
                    "path": "src",
                    "query": "base"
                }),
                auto_check_final_action(),
            ],
            Vec::new(),
            Vec::new(),
        )
        .await;
        harness.assignment.allowed_tools =
            vec!["read_file".into(), "list_dir".into(), "grep".into()];
        harness.assignment.action_spec.allowed_paths = vec!["src".into()];
        harness.assignment.action_spec.checks.clear();
        let run = harness
            .run()
            .await
            .expect("a read-only final with no writes must be accepted");
        assert_eq!(run.commit_sha.len(), 40);
        let prompts = harness.prompts.lock().unwrap();
        assert_eq!(
            prompts.len(),
            4,
            "no final nudge is added for a read-only pack"
        );
        let first_prompt = prompts[0]
            .get("parts")
            .and_then(serde_json::Value::as_array)
            .expect("prompt parts")
            .iter()
            .filter_map(|part| part.get("text").and_then(serde_json::Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(first_prompt.contains("read-only assignment"));
        assert!(first_prompt.contains("No file change is required"));
        assert!(!first_prompt.contains("MUST change the authorized source"));
        assert!(!first_prompt.contains("FIRST response MUST be exactly one write_file"));
        assert!(!first_prompt.contains("read-only tool read_file is validated but unavailable"));
        drop(prompts);
        let events = harness.tool_events.lock().unwrap();
        for tool in ["read_file", "list_dir", "grep"] {
            assert!(
                events
                    .iter()
                    .any(|event| event.tool == tool && event.decision == "RESULT"),
                "missing RESULT event for {tool}"
            );
            assert!(
                events
                    .iter()
                    .any(|event| event.tool == tool && event.decision == "ALLOW"),
                "missing ALLOW event for {tool}"
            );
        }
        assert!(
            events
                .iter()
                .all(|event| !event.detail.contains("needle") && !event.detail.contains("base\n")),
            "tool events must not copy source bodies"
        );
    }

    #[tokio::test]
    async fn provider_loop_integrates_context_handler_without_event_leak() {
        let mut harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            Vec::new(),
            Vec::new(),
        )
        .await;
        harness.assignment.context_window_tokens = Some(1);
        let candidate = harness.run().await.expect("candidate finalized");
        assert_eq!(candidate.commit_sha.len(), 40);
        let prompts = harness.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 2);
        let second_prompt = prompts[1]
            .get("parts")
            .and_then(serde_json::Value::as_array)
            .expect("prompt parts")
            .iter()
            .filter_map(|part| part.get("text").and_then(serde_json::Value::as_str))
            .collect::<Vec<_>>()
            .join("\n");
        drop(prompts);
        assert!(second_prompt.contains("Deterministic context handoff"));
        assert!(second_prompt.contains("next_actions"));
        let events = harness.tool_events.lock().unwrap();
        let context_events = events
            .iter()
            .filter(|event| event.tool == "context")
            .collect::<Vec<_>>();
        assert!(context_events.iter().any(|event| {
            event.decision == "RESULT" && event.detail.starts_with("kind=context.compacted")
        }));
        assert!(context_events.iter().any(|event| {
            event.decision == "RESULT"
                && event
                    .detail
                    .starts_with("kind=context.handoff status=validated")
        }));
        assert!(context_events.iter().all(|event| {
            !event.detail.contains("fixed")
                && !event.detail.contains("objective")
                && !event.detail.contains("src/lib.rs")
        }));
    }

    #[test]
    fn provider_tool_sets_are_bounded_and_allow_read_only_packs() {
        let builtin = |ids: &[&str]| {
            ids.iter()
                .map(|id| factory_native::tool_registry::builtin_definition(id).unwrap())
                .collect::<Vec<_>>()
        };
        assert!(validate_provider_tools(&builtin(&[])).is_ok());
        assert!(validate_provider_tools(&builtin(&["write_file", "run_command"])).is_ok());
        assert!(validate_provider_tools(&builtin(&["write_file", "gateway_call"])).is_ok());
        assert!(validate_provider_tools(&builtin(&["gateway_call"])).is_ok());
        assert!(validate_provider_tools(&builtin(&["run_command"])).is_ok());
        assert!(validate_provider_tools(&builtin(&["write_file", "write_file"])).is_err());
        assert!(validate_provider_tools(&builtin(&["read_file", "list_dir", "grep"])).is_ok());
        let mut duplicate = builtin(&["write_file"]);
        duplicate.push(duplicate[0].clone());
        assert!(validate_provider_tools(&duplicate).is_err());
        let mut assignment = assignment_for_progress();
        assignment.allowed_tools = vec!["write_file".into(), "unknown_tool".into()];
        assert!(assignment_tool_definitions(&assignment).is_err());
        let mut read_only = assignment_for_progress();
        read_only.allowed_tools = vec!["read_file".into(), "list_dir".into(), "grep".into()];
        let definitions = assignment_tool_definitions(&read_only).unwrap();
        assert!(validate_provider_tools(&definitions).is_ok());
        assert!(!super::assignment_has_write_effect(&definitions));
    }

    #[test]
    fn provider_tool_schemas_are_data_driven_for_read_only_and_workspace_tools() {
        let read_only = vec![
            factory_native::tool_registry::builtin_definition("read_file").unwrap(),
            factory_native::tool_registry::builtin_definition("list_dir").unwrap(),
            factory_native::tool_registry::builtin_definition("grep").unwrap(),
        ];
        let upstream = super::codex_upstream_tools(&read_only);
        let names = upstream
            .iter()
            .filter_map(|tool| tool.get("name").and_then(serde_json::Value::as_str))
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["read_file", "list_dir", "grep"]);
        assert!(upstream.iter().all(|tool| {
            tool.get("parameters")
                .is_some_and(serde_json::Value::is_object)
        }));
        let patch = factory_native::tool_registry::builtin_definition("patch_file").unwrap();
        let tool_name = "repo.patch";
        let custom = factory_native::tool_registry::ToolDefinition {
            id: tool_name.into(),
            ..patch
        };
        let upstream = super::codex_upstream_tools(std::slice::from_ref(&custom));
        assert_eq!(upstream[0]["name"], serde_json::json!(tool_name));
        assert_eq!(
            upstream[0]["parameters"], custom.argument_schema,
            "custom bounded tool ids keep the data contract"
        );
        let prompts = super::tool_prompt_instructions(&[
            factory_native::tool_registry::builtin_definition("read_file").unwrap(),
            custom,
        ])
        .unwrap();
        assert!(prompts.contains("repo.patch"));
        assert!(prompts.contains("old_text"));
        assert!(!prompts.contains("write_file"));
    }

    #[test]
    fn gateway_call_arguments_require_the_exact_bound_shape() {
        let (tool, arguments) = gateway_call_arguments(&json!({
            "tool": "context7.query-docs",
            "arguments": {"query": "hooks"}
        }))
        .expect("valid gateway call");
        assert_eq!(tool, "context7.query-docs");
        assert_eq!(arguments, json!({"query": "hooks"}));
        for invalid in [
            json!({}),
            json!({"tool": "context7.query-docs"}),
            json!({"tool": "", "arguments": {}}),
            json!({"tool": "context7.query-docs", "arguments": "bad"}),
            json!({"tool": "context7.query-docs", "arguments": {}, "extra": true}),
        ] {
            assert!(gateway_call_arguments(&invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn gateway_call_is_hidden_when_the_assignment_has_no_catalog() {
        let mut assignment = assignment_for_progress();
        assignment.allowed_tools = vec!["write_file".into(), "gateway_call".into()];
        assert_eq!(provider_allowed_tools(&assignment), vec!["write_file"]);
        assignment
            .gateway_tools
            .push(factory_native::tool_gateway::GatewayToolSummary {
                id: "context7.query-docs".into(),
                server: "context7".into(),
                read_only: true,
                hint: "{\"query\": string}".into(),
            });
        assert_eq!(
            provider_allowed_tools(&assignment),
            vec!["write_file", "gateway_call"]
        );
    }

    #[test]
    fn only_fixture_requires_exact_egress_body_digest() {
        assert!(strict_request_digest("fixture"));
        assert!(!strict_request_digest("openai-chat-completions"));
        assert!(!strict_request_digest("codex-app-server"));
        assert!(strict_request_digest("unknown"));
    }

    #[test]
    fn provider_profile_must_match_the_assignment_and_transport_adapter() {
        let mut assignment = assignment_for_progress();
        assignment.provider = "acme-local".into();
        let profile = |provider: &str, kind: &str, model: &str| super::ProviderProfile {
            provider: provider.into(),
            kind: kind.into(),
            model: model.into(),
            base_url: "http://127.0.0.1:9/v1".into(),
            credential: "x".repeat(32),
        };
        let http = factory_native::provider_adapter::ProviderAdapter::OpenAiChatCompletions;
        assert!(
            super::validate_provider_profile(
                &profile(
                    &assignment.provider,
                    "openai-chat-completions",
                    &assignment.model
                ),
                &assignment,
                http,
            )
            .is_ok()
        );
        assert!(
            super::validate_provider_profile(
                &profile(&assignment.provider, "codex-app-server", &assignment.model),
                &assignment,
                factory_native::provider_adapter::ProviderAdapter::CodexAppServer,
            )
            .is_ok()
        );
        for invalid in [
            profile("opencode", "openai-chat-completions", &assignment.model),
            profile(
                &assignment.provider,
                "openai-chat-completions",
                "other-model",
            ),
            profile(&assignment.provider, "codex-app-server", &assignment.model),
            profile(&assignment.provider, "opencode", &assignment.model),
            profile(&assignment.provider, "fixture", &assignment.model),
        ] {
            assert!(
                super::validate_provider_profile(&invalid, &assignment, http).is_err(),
                "{invalid:?}"
            );
        }
    }

    fn fixture_prompt_bundle() -> factory_native::db::WorkerPromptBundle {
        factory_native::worker_protocol::compose_worker_bundle(
            "implementer",
            "implement",
            &factory_native::agent_assets::BundleOptions {
                repo_operations: true,
                context_json: "{\"objective\":\"objective\",\"allowedPaths\":[\"src\"]}".into(),
                ..factory_native::agent_assets::BundleOptions::default()
            },
            1,
            1,
        )
        .expect("fixture worker prompt bundle")
    }

    fn assignment_for_progress() -> Assignment {
        Assignment {
            lease: Lease {
                attempt_id: "attempt".into(),
                generation: 1,
            },
            campaign_id: "campaign".into(),
            work_item_id: "unit-1".into(),
            agent_session_id: "attempt".into(),
            progress_last_sequence: 0,
            action_id: "action".into(),
            action_spec: ActionSpec {
                schema_version: 1,
                project_id: "project".into(),
                repository: "/repo".into(),
                base_commit: "a".repeat(40),
                objective: "objective".into(),
                objective_sha256: "b".repeat(64),
                provider: "opencode".into(),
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
                environment_required: false,

                environment_spec_id: None,
            },
            action_spec_sha256: "c".repeat(64),
            repository: "/repo".into(),
            execution_mode: "TRUSTED_LOCAL_PROVIDER".into(),
            kind: "UNIT".into(),
            integration_candidates: Vec::new(),
            provider: "opencode".into(),
            model: "deepseek-v4.1-flash".into(),
            provider_mode: "build".into(),
            delegation_id: "grant".into(),
            execution_policy: None,
            allowed_tools: Vec::new(),
            tool_definitions: Vec::new(),
            gateway_tools: Vec::new(),
            tool_grants: Vec::new(),
            tool_grant_required: false,
            attempt_grant: String::new(),
            skills: Vec::new(),
            prompt_bundle: fixture_prompt_bundle(),
            environment_execution: None,
            context_policy: None,
            context_window_tokens: None,
        }
    }

    #[test]
    fn identical_content_is_detected() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        progress.observe_write("README.md", "same content");
        assert!(progress.content_unchanged("README.md", "same content"));
        assert!(!progress.content_unchanged("README.md", "different content"));
        assert!(!progress.content_unchanged("other.md", "same content"));
    }

    #[test]
    fn twelve_turns_build_stable_campaign_checkpoints() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        for turn in 0..12 {
            progress.begin_turn();
            progress.observe_write("src/lib.rs", &format!("candidate-{turn}"));
            progress.observe_check(&check_receipt(
                &format!("call-{turn}"),
                "PASS",
                &format!("pass-{turn}"),
                true,
            ));
            let request = progress.checkpoint_request().expect("checkpoint request");
            assert_eq!(request.campaign_id, "campaign");
            assert_eq!(request.work_item_id, "unit-1");
            assert_eq!(request.checkpoint.work_item_id, "unit-1");
            assert!(!request.evidence.is_empty());
            assert!(
                request.evidence.iter().all(|item| {
                    item.campaign_id == "campaign" && item.work_item_id == "unit-1"
                })
            );
        }
        assert_eq!(progress.turn, 12);
        assert!(progress.checkpoint_request().is_none() || progress.evidence.is_empty());
    }

    #[test]
    fn first_time_pass_emits_tests_improved_evidence() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        progress.begin_turn();
        progress.observe_write("src/lib.rs", "candidate");
        progress.observe_check(&check_receipt(
            "call-first-pass",
            "PASS",
            "first-pass",
            false,
        ));
        let request = progress.checkpoint_request().expect("checkpoint request");
        assert!(
            request
                .evidence
                .iter()
                .any(|item| item.kind == ProgressKind::CandidateChanged),
            "candidate-change evidence must still carry a first-time PASS turn"
        );
        assert!(
            request
                .evidence
                .iter()
                .any(|item| item.kind == ProgressKind::TestsImproved
                    && item.artifact_ref.contains("|PASS|")),
            "a first-time PASS of a frozen check is verified progress"
        );
    }

    #[test]
    fn check_observations_encode_suite_and_pass_fail_outcomes() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        progress.begin_turn();
        progress.observe_write("src/lib.rs", "candidate");
        progress.observe_check(&check_receipt("call-fail", "FAIL", "fail-result", false));
        progress.observe_check(&check_receipt("call-pass", "PASS", "pass-result", true));
        let request = progress.checkpoint_request().unwrap();
        let outcomes: Vec<_> = request
            .evidence
            .iter()
            .filter(|item| item.kind == ProgressKind::TestsImproved)
            .map(|item| item.artifact_ref.as_str())
            .collect();
        assert_eq!(outcomes.len(), 2, "{outcomes:?}");
        assert!(outcomes.iter().any(|value| value.contains("|FAIL|")));
        assert!(outcomes.iter().any(|value| value.contains("|PASS|")));
        assert!(
            outcomes
                .iter()
                .all(|value| value.starts_with("suite:check:"))
        );
    }

    #[test]
    fn duplicate_identical_checks_do_not_duplicate_evidence() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        progress.begin_turn();
        progress.observe_write("src/lib.rs", "same");
        progress.observe_check(&check_receipt("call-1", "PASS", "same-pass", true));
        let first = progress.checkpoint_request().unwrap();
        let first_checks = first
            .evidence
            .iter()
            .filter(|item| item.kind == ProgressKind::TestsImproved)
            .count();
        assert_eq!(first_checks, 1);
        progress.begin_turn();
        progress.observe_write("src/lib.rs", "same");
        progress.observe_check(&check_receipt("call-2", "PASS", "same-pass", true));
        let second = progress.checkpoint_request().unwrap();
        assert!(
            second
                .evidence
                .iter()
                .all(|item| item.kind != ProgressKind::TestsImproved),
            "identical check replay must not create new evidence"
        );
    }

    #[test]
    fn repair_attempts_share_work_item_but_not_checkpoint_ids() {
        let mut first = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        first.begin_turn();
        first.observe_write("src/lib.rs", "attempt-1-candidate");
        let first_request = first.checkpoint_request().unwrap();
        let mut second = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-2".into(),
            1,
            "run-2".into(),
            0,
        );
        second.begin_turn();
        let second_request = second.checkpoint_request().unwrap();
        assert_eq!(first_request.work_item_id, second_request.work_item_id);
        assert_eq!(first_request.campaign_id, second_request.campaign_id);
        assert_ne!(
            first_request.checkpoint.checkpoint_id, second_request.checkpoint.checkpoint_id,
            "a repair attempt must not reuse the prior attempt's operation identity"
        );
    }

    #[test]
    fn observation_sequences_are_strictly_increasing_within_a_run() {
        let mut progress = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-1".into(),
            0,
        );
        let first = progress.next_sequence();
        let second = progress.next_sequence();
        let third = progress.next_sequence();
        assert!(first > 0);
        assert!(second > first);
        assert!(third > second);
        // Production seeds a later run from Core's durable last accepted
        // sequence, so it must stay above older observations even when the
        // process clock has not advanced beyond that microsecond.
        let mut later = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-2".into(),
            third,
        );
        assert!(later.next_sequence() > third);
    }

    #[test]
    fn restarted_run_never_reuses_evidence_or_checkpoint_ids() {
        let mut first = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-before".into(),
            0,
        );
        first.begin_turn();
        first.observe_write("src/lib.rs", "before-restart");
        let first_request = first.checkpoint_request().unwrap();
        let mut restarted = TurnProgress::from_identity(
            "campaign".into(),
            "unit-1".into(),
            "attempt-1".into(),
            1,
            "run-after".into(),
            0,
        );
        restarted.begin_turn();
        restarted.observe_write("src/lib.rs", "after-restart");
        let restarted_request = restarted.checkpoint_request().unwrap();
        assert_ne!(
            first_request.checkpoint.checkpoint_id,
            restarted_request.checkpoint.checkpoint_id
        );
        assert_ne!(
            first_request.evidence[0].evidence_id,
            restarted_request.evidence[0].evidence_id
        );
        assert_eq!(restarted_request.work_item_id, "unit-1");
    }

    #[test]
    fn progress_response_maps_to_typed_halt() {
        let response = factory_native::progress::ProgressCheckpointResponse {
            checkpoint_id: "checkpoint".into(),
            decision: ContinuationDecision::Diagnose,
            classification: factory_native::progress::CheckpointClassification::Stagnant,
            stagnant_checkpoints: 2,
            unsuccessful_replans: 0,
            hold_open: true,
        };
        let halt = WorkerProgressHalt::from_response("unit-1", &response).unwrap();
        assert_eq!(halt.decision, ContinuationDecision::Diagnose);
        assert!(halt.to_string().contains("IMPLEMENTER_PROGRESS_Diagnose"));

        let continue_response = factory_native::progress::ProgressCheckpointResponse {
            decision: ContinuationDecision::Continue,
            ..response
        };
        assert!(WorkerProgressHalt::from_response("unit-1", &continue_response).is_none());
    }

    #[tokio::test]
    async fn worker_submits_progress_checkpoint_to_core_contract() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let body = serde_json::to_string(&factory_native::progress::ProgressCheckpointResponse {
            checkpoint_id: "unit-1-turn-1".into(),
            decision: ContinuationDecision::Diagnose,
            classification: factory_native::progress::CheckpointClassification::Stagnant,
            stagnant_checkpoints: 2,
            unsuccessful_replans: 0,
            hold_open: true,
        })
        .unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let assignment = assignment_for_progress();
        let request = factory_native::progress::ProgressCheckpointRequest {
            campaign_id: assignment.campaign_id.clone(),
            work_item_id: assignment.work_item_id.clone(),
            checkpoint: factory_native::execution_policy::ProgressCheckpoint {
                checkpoint_id: "unit-1-turn-1".into(),
                work_item_id: assignment.work_item_id.clone(),
                operation_id: "unit-1-turn-1".into(),
                evidence_ids: Vec::new(),
                outcome_sha256: sha256_hex(b"turn-1"),
            },
            evidence: Vec::new(),
            gate: None,
        };
        let client = reqwest::Client::new();
        let core = reqwest::Url::parse(&format!("http://{addr}")).unwrap();
        let response = submit_progress_checkpoint(
            &client,
            &core,
            "session-token",
            "worker",
            &assignment,
            &request,
        )
        .await
        .unwrap();
        assert_eq!(response.decision, ContinuationDecision::Diagnose);
        assert!(response.hold_open);
        server.await.unwrap();
    }

    #[test]
    fn rejects_userinfo_host_bypass() {
        assert!(
            validated_loopback_url("http://127.0.0.1:x@attacker.example", "TEST", &[]).is_err()
        );
        assert!(validated_loopback_url("http://localhost:8765", "TEST", &[]).is_ok());
        assert!(validated_loopback_url("http://127.0.0.1:8765/path", "TEST", &[]).is_err());
    }

    #[tokio::test]
    async fn provider_failure_after_write_and_passing_checks_does_not_submit_candidate() {
        use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
        use axum::routing::{delete, get, post};
        use axum::{Json, Router};
        use futures_util::StreamExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use tokio::sync::broadcast;

        #[derive(Clone)]
        struct ProviderState {
            session: String,
            prompts: Arc<AtomicUsize>,
            events: broadcast::Sender<String>,
        }

        async fn events(
            axum::extract::State(state): axum::extract::State<ProviderState>,
        ) -> Sse<impl futures_util::Stream<Item = Result<SseEvent, std::convert::Infallible>>>
        {
            let created = format!(
                "{{\"id\":\"evt-created\",\"type\":\"session.created\",\"properties\":{{\"sessionID\":\"{}\",\"info\":{{\"id\":\"{}\"}}}}}}",
                state.session, state.session
            );
            let receiver = state.events.subscribe();
            let initial = futures_util::stream::once(async move {
                Ok::<_, std::convert::Infallible>(SseEvent::default().data(created))
            });
            let rest = futures_util::stream::unfold(receiver, |mut receiver| async move {
                loop {
                    match receiver.recv().await {
                        Ok(data) => {
                            return Some((
                                Ok::<_, std::convert::Infallible>(SseEvent::default().data(data)),
                                receiver,
                            ));
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => return None,
                    }
                }
            });
            Sse::new(initial.chain(rest)).keep_alive(KeepAlive::default())
        }

        async fn create_session(
            axum::extract::State(state): axum::extract::State<ProviderState>,
        ) -> Json<serde_json::Value> {
            Json(serde_json::json!({"id": state.session}))
        }

        async fn prompt(
            axum::extract::State(state): axum::extract::State<ProviderState>,
        ) -> axum::http::StatusCode {
            let turn = state.prompts.fetch_add(1, Ordering::SeqCst) + 1;
            let frame = if turn == 1 {
                format!(
                    "{{\"type\":\"session.idle\",\"properties\":{{\"sessionID\":\"{}\"}}}}",
                    state.session
                )
            } else {
                format!(
                    "{{\"type\":\"session.error\",\"properties\":{{\"sessionID\":\"{}\",\"error\":{{\"name\":\"ProviderError\"}}}}}}",
                    state.session
                )
            };
            let _ = state.events.send(frame);
            axum::http::StatusCode::NO_CONTENT
        }

        async fn assistant_message(
            axum::extract::State(state): axum::extract::State<ProviderState>,
        ) -> Json<serde_json::Value> {
            let action = serde_json::json!({
                "type": "tool_request",
                "call_id": "call-1",
                "tool": "write_file",
                "path": "src/lib.rs",
                "content": "fixed\n"
            });
            Json(serde_json::json!([{
                "info": {
                    "id": "msg-1",
                    "sessionID": state.session,
                    "role": "assistant",
                    "tokens": {"input": 1, "output": 1, "total": 2},
                    "cost": 0.0
                },
                "parts": [{"type": "text", "text": action.to_string()}]
            }]))
        }

        let prompts = Arc::new(AtomicUsize::new(0));
        let provider_state = ProviderState {
            session: "ses_failure".into(),
            prompts: Arc::clone(&prompts),
            events: broadcast::channel(16).0,
        };
        let provider_router = Router::new()
            .route("/event", get(events))
            .route("/session", post(create_session))
            .route("/session/{session}/prompt_async", post(prompt))
            .route("/session/{session}/message", get(assistant_message))
            .with_state(provider_state);
        let provider_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_addr = provider_listener.local_addr().unwrap();
        let provider_server = tokio::spawn(async move {
            axum::serve(provider_listener, provider_router)
                .await
                .unwrap();
        });

        #[derive(Clone)]
        struct BackendState {
            finalize_calls: Arc<AtomicUsize>,
            write_calls: Arc<AtomicUsize>,
            base: String,
        }

        async fn provider_active() -> Json<serde_json::Value> {
            Json(serde_json::json!({}))
        }
        async fn agent_state() -> Json<serde_json::Value> {
            Json(serde_json::json!({"state": "RUNNING"}))
        }
        async fn tool_event() -> axum::http::StatusCode {
            axum::http::StatusCode::NO_CONTENT
        }
        async fn progress_checkpoint() -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "checkpointId": "checkpoint",
                "decision": "CONTINUE",
                "classification": "PROVISIONAL",
                "stagnantCheckpoints": 0,
                "unsuccessfulReplans": 0,
                "holdOpen": false
            }))
        }
        async fn workspace_operation() -> Json<serde_json::Value> {
            Json(serde_json::json!({"grant": "grant"}))
        }
        async fn allocate(
            axum::extract::State(state): axum::extract::State<BackendState>,
        ) -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "workspaceId": "ws",
                "attemptId": "attempt-failure",
                "baseCommit": state.base,
                "generation": 1,
                "status": "ALLOCATED",
                "candidate": null,
                "capability": "capability"
            }))
        }
        async fn write(
            axum::extract::State(state): axum::extract::State<BackendState>,
        ) -> axum::http::StatusCode {
            state.write_calls.fetch_add(1, Ordering::SeqCst);
            axum::http::StatusCode::NO_CONTENT
        }
        async fn finalize(
            axum::extract::State(state): axum::extract::State<BackendState>,
        ) -> Json<serde_json::Value> {
            state.finalize_calls.fetch_add(1, Ordering::SeqCst);
            Json(serde_json::json!({
                "commitSha": "c".repeat(40),
                "treeSha": "d".repeat(40)
            }))
        }
        async fn cleanup_workspace() -> axum::http::StatusCode {
            axum::http::StatusCode::NO_CONTENT
        }

        let root = std::env::temp_dir().join(format!(
            "factory-worker-provider-failure-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "base\n").unwrap();
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(&root)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {:?}", output);
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["add", "src/lib.rs"]);
        git(&["commit", "-qm", "base"]);
        let base = git(&["rev-parse", "HEAD"]);

        let backend_state = BackendState {
            finalize_calls: Arc::new(AtomicUsize::new(0)),
            write_calls: Arc::new(AtomicUsize::new(0)),
            base: base.clone(),
        };
        let backend_router = Router::new()
            .route("/worker/provider_active", post(provider_active))
            .route("/worker/provider_state", post(agent_state))
            .route("/worker/provider_tool_event", post(tool_event))
            .route("/worker/progress_checkpoint", post(progress_checkpoint))
            .route("/worker/workspace_operation", post(workspace_operation))
            .route("/v1/workspaces", post(allocate))
            .route("/v1/workspaces/ws/write", post(write))
            .route("/v1/workspaces/ws/finalize", post(finalize))
            .route("/v1/workspaces/ws", delete(cleanup_workspace))
            .with_state(backend_state.clone());
        let backend_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap();
        let backend_server = tokio::spawn(async move {
            axum::serve(backend_listener, backend_router).await.unwrap();
        });

        let client = reqwest::Client::new();
        let backend_url = reqwest::Url::parse(&format!("http://{backend_addr}")).unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: backend_url.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let provider_session = Arc::new(Mutex::new(None));
        let usage_tracker = Arc::new(Mutex::new(ProviderUsage::default()));
        let mut assignment = assignment_for_progress();
        assignment.repository = root.to_string_lossy().into_owned();
        assignment.action_spec.repository = assignment.repository.clone();
        assignment.action_spec.base_commit = base;
        assignment.action_spec.allowed_paths = vec!["src".into()];
        // The old salvage path finalized a candidate whenever all frozen
        // checks passed. With an empty check set, `missing_check_instructions`
        // reports every frozen check as satisfied while completion enforcement
        // stays on, which is exactly the regression condition.
        assignment.action_spec.checks.clear();
        assignment.allowed_tools = vec!["write_file".into(), "run_command".into()];
        assignment.lease.attempt_id = "attempt-failure".into();
        let directory = root.to_string_lossy().into_owned();
        let provider_url = format!("http://{provider_addr}");
        let context = ProviderContext {
            client: &client,
            core: &backend_url,
            session_token: "session-token",
            worker_id: "worker",
            session_record_id: "session-record",
            base_url: &provider_url,
            password: "provider-password",
            directory: &directory,
            api_directory: "",
            provider_kind: "openai-chat-completions",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: true,
            environment_revision: std::sync::Mutex::new(None),
        };
        let result = super::run_provider_tool_loop(&context).await;
        assert!(result.is_err(), "provider failure must not produce a run");
        assert_eq!(
            backend_state.write_calls.load(Ordering::SeqCst),
            1,
            "the provider must have applied a write before the failing terminal"
        );
        assert_eq!(
            backend_state.finalize_calls.load(Ordering::SeqCst),
            0,
            "a provider failure must not submit a candidate"
        );
        assert_eq!(prompts.load(Ordering::SeqCst), 2);
        provider_server.abort();
        backend_server.abort();
        let _ = std::fs::remove_dir_all(root);
    }

    fn v3_subscription_policy() -> FrozenExecutionPolicy {
        use factory_native::execution_policy::{
            ExecutionPolicyV3, FundingPolicy, OperationLimits, ProgressPolicy, ProviderEntitlement,
            QuotaObservation, SubscriptionAdmissionBasis, SubscriptionBinding, SubscriptionRoute,
        };
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("opencode-go"),
            entitlement: ProviderEntitlement::Unknown {
                reason: "worker test".into(),
            },
            provider_account_id: String::new(),
            plan_id: "OWNER_CONFIRMED".into(),
            model_id: "model".into(),
            settings_revision: "1".into(),
            entitlement_verified: false,
            no_charge_route_verified: false,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota: QuotaObservation::Unknown {
                observed_at_ms: 1,
                reason: "worker test".into(),
            },
            admission_basis: SubscriptionAdmissionBasis::ProviderVerified,
        };
        let binding_json = serde_json::to_string(&binding).unwrap();
        FrozenExecutionPolicy::V3(Box::new(ExecutionPolicyV3 {
            policy_id: "subscription:test".into(),
            authorization_id: "subscription-auth".into(),
            authorization_revision: 1,
            funding: FundingPolicy::Subscription {
                grant_id: "owner-admission:test".into(),
                binding_sha256: super::sha256_hex(binding_json.as_bytes()),
                binding: Box::new(binding),
            },
            scope_sha256: "a".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: factory_native::execution_policy::ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(123).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(456).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(2048).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(4096).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        }))
    }

    #[test]
    fn v3_subscription_assignment_uses_v3_operation_limits_and_no_delegation() {
        let mut assignment = assignment_for_progress();
        assignment.execution_policy = Some(v3_subscription_policy());
        assignment.delegation_id = String::new();
        assignment.provider_mode = "SUBSCRIPTION".into();
        let client = reqwest::Client::new();
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: core.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let provider_session = std::sync::Arc::new(std::sync::Mutex::new(None));
        let usage_tracker = std::sync::Arc::new(std::sync::Mutex::new(ProviderUsage::default()));
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let limits = operation_limits(&context).expect("v3 operations");
        assert_eq!(limits.max_generation_tokens.get(), 4096);
        assert_eq!(limits.model_request_timeout_secs.get(), 123);
    }

    #[cfg(feature = "test-support")]
    #[tokio::test]
    async fn worker_claims_v3_bridge_assignment_and_executes_fixture_candidate() {
        use axum::Json;
        use axum::routing::post;
        async fn operation() -> Json<serde_json::Value> {
            Json(serde_json::json!({"grant": "grant"}))
        }
        async fn allocate() -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "workspaceId": "ws",
                "attemptId": "attempt",
                "baseCommit": "a".repeat(40),
                "generation": 1,
                "status": "ALLOCATED",
                "candidate": null,
                "capability": "capability"
            }))
        }
        async fn execute() -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "exitCode": 0,
                "stdout": "",
                "stderr": "",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "candidate": {"commitSha": "c".repeat(40), "treeSha": "d".repeat(40)},
                "snapshotSha256": "e".repeat(64),
                "workspace": {
                    "workspaceId": "ws",
                    "attemptId": "attempt",
                    "baseCommit": "a".repeat(40),
                    "generation": 1,
                    "status": "COMPLETED",
                    "candidate": {"commitSha": "c".repeat(40), "treeSha": "d".repeat(40)},
                    "capability": "capability"
                },
                "confinement": {
                    "mountKind": "test",
                    "hostWorkspaceMounted": false,
                    "network": "none",
                    "readOnlyRoot": true,
                    "capabilitiesDropped": true,
                    "noNewPrivileges": true,
                    "image": "test/image:1"
                }
            }))
        }
        async fn cleanup() -> axum::http::StatusCode {
            axum::http::StatusCode::NO_CONTENT
        }
        let router = axum::Router::new()
            .route("/worker/workspace_operation", post(operation))
            .route("/v1/workspaces", post(allocate))
            .route("/v1/workspaces/ws/execute", post(execute))
            .route("/v1/workspaces/ws", axum::routing::delete(cleanup));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let db_path = std::env::temp_dir().join(format!(
            "factory-worker-v3-e2e-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = factory_native::db::Database::open(&db_path).await.unwrap();
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let claimed = db
            .claim_assignment(
                "worker-v3-e2e",
                chrono::Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("V3 bridge assignment");
        assert_eq!(claimed.work_item_id, "unit-v3-e2e");
        assert!(matches!(
            claimed.execution_policy,
            Some(FrozenExecutionPolicy::V3(_))
        ));
        let mut assignment: Assignment =
            serde_json::from_value(serde_json::to_value(&claimed).unwrap()).unwrap();
        // The deterministic fake transport is the Worker's fixture execution
        // path; it still carries the claimed V3 policy and exact unit spec.
        assignment.execution_mode = "FIXTURE".into();
        assert!(assignment.allowed_tools.contains(&"write_file".into()));
        assert!(assignment.allowed_tools.contains(&"run_command".into()));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: base.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let candidate = execute_assignment(
            &client,
            &base,
            "session-token",
            "worker-v3-e2e",
            &assignment,
            &supervisor,
        )
        .await
        .expect("claimed V3 assignment produces a fixture candidate");
        assert_eq!(candidate.commit_sha, "c".repeat(40));
        assert_eq!(
            assignment.action_spec.allowed_paths,
            vec!["native/src/v3_e2e.rs"]
        );
        server.abort();
        let _ = std::fs::remove_file(db_path);
    }

    #[tokio::test]
    async fn v3_subscription_assignment_runs_write_and_frozen_check_to_a_candidate() {
        use std::sync::atomic::Ordering;
        let check = stagnation_check();
        let mut harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            vec![(Some(0), "built\n".into(), String::new())],
            vec![check.clone()],
        )
        .await;
        harness.assignment.execution_policy = Some(v3_subscription_policy());
        harness.assignment.delegation_id.clear();
        harness.assignment.provider_mode = "SUBSCRIPTION".into();
        let run = harness
            .run_with_provenance()
            .await
            .expect("a V3 subscription assignment writes and runs its frozen check");
        assert_eq!(run.candidate.commit_sha.len(), 40);
        assert_eq!(
            run.final_source,
            factory_native::quality::CandidateFinalSource::ModelFinal
        );
        assert_eq!(
            *harness.runs.lock().unwrap(),
            vec![(check.command.clone(), check.timeout_secs as u64)],
            "V3 may execute only the exact frozen check argv"
        );
        assert_eq!(harness.finalize_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn provider_tools_reject_an_unauthorized_tool_and_allow_a_read_only_pack() {
        let mut assignment = assignment_for_progress();
        assignment.allowed_tools = vec![
            "write_file".into(),
            "run_command".into(),
            "delete_all".into(),
        ];
        assert!(super::assignment_tool_definitions(&assignment).is_err());
        let mut read_only = assignment_for_progress();
        read_only.allowed_tools = vec!["read_file".into(), "list_dir".into(), "grep".into()];
        let definitions = super::assignment_tool_definitions(&read_only).unwrap();
        assert!(super::validate_provider_tools(&definitions).is_ok());
        let mut write = assignment_for_progress();
        write.allowed_tools = vec![
            "write_file".into(),
            "run_command".into(),
            "gateway_call".into(),
        ];
        let definitions = super::assignment_tool_definitions(&write).unwrap();
        assert!(super::validate_provider_tools(&definitions).is_ok());
    }

    #[tokio::test]
    async fn v3_assignment_fixture_execution_produces_a_candidate() {
        use axum::Json;
        use axum::routing::post;
        async fn operation() -> Json<serde_json::Value> {
            Json(serde_json::json!({"grant": "grant"}))
        }
        async fn allocate() -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "workspaceId": "ws",
                "attemptId": "attempt",
                "baseCommit": "a".repeat(40),
                "generation": 1,
                "status": "ALLOCATED",
                "candidate": null,
                "capability": "capability"
            }))
        }
        async fn execute() -> Json<serde_json::Value> {
            Json(serde_json::json!({
                "exitCode": 0,
                "stdout": "",
                "stderr": "",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "candidate": {"commitSha": "c".repeat(40), "treeSha": "d".repeat(40)},
                "snapshotSha256": "e".repeat(64),
                "workspace": {
                    "workspaceId": "ws",
                    "attemptId": "attempt",
                    "baseCommit": "a".repeat(40),
                    "generation": 1,
                    "status": "COMPLETED",
                    "candidate": {"commitSha": "c".repeat(40), "treeSha": "d".repeat(40)},
                    "capability": "capability"
                },
                "confinement": {
                    "mountKind": "test",
                    "hostWorkspaceMounted": false,
                    "network": "none",
                    "readOnlyRoot": true,
                    "capabilitiesDropped": true,
                    "noNewPrivileges": true,
                    "image": "test/image:1"
                }
            }))
        }
        async fn cleanup() -> axum::http::StatusCode {
            axum::http::StatusCode::NO_CONTENT
        }
        let router = axum::Router::new()
            .route("/worker/workspace_operation", post(operation))
            .route("/v1/workspaces", post(allocate))
            .route("/v1/workspaces/ws/execute", post(execute))
            .route("/v1/workspaces/ws", axum::routing::delete(cleanup));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: base.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let mut assignment = assignment_for_progress();
        assignment.execution_mode = "FIXTURE".into();
        assignment.execution_policy = Some(v3_subscription_policy());
        assignment.delegation_id = String::new();
        assignment.action_spec.checks.clear();
        let candidate = execute_assignment(
            &client,
            &base,
            "session-token",
            "worker",
            &assignment,
            &supervisor,
        )
        .await
        .expect("V3 fixture assignment produces a candidate");
        assert_eq!(candidate.commit_sha, "c".repeat(40));
        server.abort();
    }

    #[tokio::test]
    async fn fixture_execution_with_a_dependency_plan_submits_no_candidate() {
        let client = reqwest::Client::new();
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: reqwest::Url::parse("http://127.0.0.1:9").unwrap(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 30,
        };
        let mut assignment = assignment_for_progress();
        assignment.execution_mode = "FIXTURE".into();
        assignment.action_spec.dependencies_required = true;
        assignment.action_spec.dependency_plan = Some(dependency_plan());
        let error = super::execute_assignment(
            &client,
            &core,
            "session-token",
            "worker",
            &assignment,
            &supervisor,
        )
        .await
        .expect_err("FIXTURE must not submit a candidate for a dependency plan");
        assert!(
            error
                .to_string()
                .contains("FIXTURE execution cannot satisfy"),
            "error: {error}"
        );

        assignment.action_spec.dependencies_required = false;
        assignment.action_spec.dependency_plan = None;
        assert!(super::fixture_dependency_blocker(&assignment.action_spec).is_none());
    }

    fn dependency_plan() -> factory_native::dependencies::DependencyPlan {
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
        planning.items = vec![factory_native::planning::DependencyItem {
            name: "itoa".into(),
            version: "1.0.17".into(),
            source: "registry+https://github.com/rust-lang/crates.io-index".into(),
            license: "MIT OR Apache-2.0".into(),
            checksum: "a".repeat(64),
            advisory_status: "no-known-advisories".into(),
            sbom_ref: "artifacts/sbom.json".into(),
            adapter: "cargo".into(),
            manifest: "Cargo.lock".into(),
            section: "lockfile".into(),
            version_constraint: "1.0.17".into(),
            pinned: true,
        }];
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
            .expect("fixture dependency plan")
    }

    #[derive(Clone)]
    struct DependencyFixture {
        fail: bool,
        paths: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    fn dependency_fixture_router(fixture: DependencyFixture) -> axum::Router {
        use axum::{Json, extract::State, routing::post};
        async fn operation() -> Json<serde_json::Value> {
            Json(serde_json::json!({"grant": "test-grant"}))
        }
        async fn dependencies(
            State(fixture): State<DependencyFixture>,
            Json(body): Json<serde_json::Value>,
        ) -> axum::response::Response {
            fixture.paths.lock().unwrap().push("/dependencies".into());
            if fixture.fail {
                return (
                    axum::http::StatusCode::BAD_GATEWAY,
                    Json(serde_json::json!({"error": "egress proxy unavailable"})),
                )
                    .into_response();
            }
            let lockfile = body["lockfileSha256"].as_str().unwrap().to_owned();
            Json(serde_json::json!({
                "image": "localhost/software-factory-dependency:dev",
                "adapter": body["adapter"].as_str().unwrap_or("cargo"),
                "lockfileSha256": lockfile,
                "vendorSha256": "c".repeat(64),
                "vendorEntries": 1,
                "sbomPath": "vendor/.factory-supply-chain/sbom.cdx.json",
                "sbomSha256": "d".repeat(64),
                "licensePath": "vendor/.factory-supply-chain/licenses.json",
                "licenseSha256": "e".repeat(64),
                "advisoryPath": "vendor/.factory-supply-chain/advisories.json",
                "advisorySha256": "f".repeat(64),
                "stagingCleaned": true
            }))
            .into_response()
        }
        async fn finalize(State(fixture): State<DependencyFixture>) -> Json<serde_json::Value> {
            fixture.paths.lock().unwrap().push("/finalize".into());
            Json(serde_json::json!({
                "commitSha": "c".repeat(40),
                "treeSha": "d".repeat(40)
            }))
        }
        axum::Router::new()
            .route("/worker/workspace_operation", post(operation))
            .route(
                "/worker/provider_tool_event",
                post(|| async { axum::http::StatusCode::NO_CONTENT }),
            )
            .route("/v1/workspaces/ws/dependencies", post(dependencies))
            .route("/v1/workspaces/ws/finalize", post(finalize))
            .with_state(fixture)
    }

    async fn dependency_context(
        _assignment: &Assignment,
        base: reqwest::Url,
    ) -> (
        reqwest::Client,
        std::sync::Arc<std::sync::Mutex<Option<String>>>,
        std::sync::Arc<std::sync::Mutex<ProviderUsage>>,
        Supervisor,
    ) {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let supervisor = Supervisor {
            client: client.clone(),
            base: base.clone(),
            token: "supervisor-token".into(),
            image: "test/image:1".into(),
            timeout_secs: 60,
        };
        (
            client,
            std::sync::Arc::new(std::sync::Mutex::new(None)),
            std::sync::Arc::new(std::sync::Mutex::new(ProviderUsage::default())),
            supervisor,
        )
    }

    #[tokio::test]
    async fn dependency_fixture_assignment_acquires_before_finalize_and_blocks_on_failure() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let fixture = DependencyFixture {
            fail: false,
            paths: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let paths = fixture.paths.clone();
        let server = tokio::spawn(async move {
            axum::serve(listener, dependency_fixture_router(fixture))
                .await
                .unwrap();
        });
        let mut assignment = assignment_for_progress();
        assignment.action_spec.dependency_plan = Some(dependency_plan());
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&assignment, base.clone()).await;
        let handle = WorkspaceHandle {
            workspace_id: "ws".into(),
            attempt_id: "attempt".into(),
            base_commit: "a".repeat(40),
            generation: 1,
            status: WorkspaceStatus::Allocated,
            candidate: None,
            capability: "capability".into(),
            capability_expires_at_ms: 0,
        };
        let context = ProviderContext {
            client: &client,
            core: &base,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let mut state = DependencyAcquisitionState::default();
        let candidate = finalize_candidate(&context, &handle, &mut state)
            .await
            .expect("fixture dependency candidate");
        assert_eq!(candidate.commit_sha, "c".repeat(40));
        assert_eq!(
            *paths.lock().unwrap(),
            vec!["/dependencies".to_string(), "/finalize".to_string()]
        );
        server.abort();

        // A failed acquisition must block finalization with an explicit
        // blocker and must never reach the finalize endpoint.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let failed = DependencyFixture {
            fail: true,
            paths: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let failed_paths = failed.paths.clone();
        let server = tokio::spawn(async move {
            axum::serve(listener, dependency_fixture_router(failed))
                .await
                .unwrap();
        });
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&assignment, base.clone()).await;
        let context = ProviderContext {
            client: &client,
            core: &base,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let mut state = DependencyAcquisitionState::default();
        let error = finalize_candidate(&context, &handle, &mut state)
            .await
            .expect_err("failed dependency acquisition must block finalize");
        assert!(
            error.to_string().contains("dependency acquisition blocked"),
            "error: {error}"
        );
        assert_eq!(
            *failed_paths.lock().unwrap(),
            vec!["/dependencies".to_string()]
        );
        server.abort();
    }

    #[tokio::test]
    async fn dependency_requirement_without_plan_blocks_and_no_requirement_proceeds() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let fixture = DependencyFixture {
            fail: false,
            paths: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        };
        let paths = fixture.paths.clone();
        let server = tokio::spawn(async move {
            axum::serve(listener, dependency_fixture_router(fixture))
                .await
                .unwrap();
        });
        let assignment = assignment_for_progress();
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&assignment, base.clone()).await;
        let handle = WorkspaceHandle {
            workspace_id: "ws".into(),
            attempt_id: "attempt".into(),
            base_commit: "a".repeat(40),
            generation: 1,
            status: WorkspaceStatus::Allocated,
            candidate: None,
            capability: "capability".into(),
            capability_expires_at_ms: 0,
        };
        let context = ProviderContext {
            client: &client,
            core: &base,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let mut state = DependencyAcquisitionState::default();
        finalize_candidate(&context, &handle, &mut state)
            .await
            .expect("no-dependency assignment proceeds");
        assert_eq!(*paths.lock().unwrap(), vec!["/finalize".to_string()]);
        server.abort();

        let mut missing = assignment_for_progress();
        missing.action_spec.dependencies_required = true;
        missing.action_spec.dependency_plan = None;
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&missing, reqwest::Url::parse("http://127.0.0.1:9").unwrap()).await;
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &missing,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let mut state = DependencyAcquisitionState::default();
        let error = finalize_candidate(&context, &handle, &mut state)
            .await
            .expect_err("missing dependency plan must block");
        assert!(
            error
                .to_string()
                .contains("requires dependency acquisition"),
            "error: {error}"
        );
    }

    fn assignment_with_advisory_skill(content: &str) -> Assignment {
        let revision_id = "rev-advisory-1";
        let input = factory_native::agent_assets::DomainSkillInput::new(
            "advisory-skill",
            revision_id,
            content,
        );
        let bundle = factory_native::worker_protocol::compose_worker_bundle(
            "implementer",
            "implement",
            &factory_native::agent_assets::BundleOptions {
                repo_operations: true,
                domain_skills: vec![input],
                context_json: "{\"objective\":\"objective\",\"allowedPaths\":[\"src\"]}".into(),
                ..factory_native::agent_assets::BundleOptions::default()
            },
            1,
            1,
        )
        .expect("advisory skill bundle");
        let mut assignment = assignment_for_progress();
        assignment.prompt_bundle = bundle;
        assignment.skills = vec![factory_native::db::AssignmentSkill {
            revision_id: revision_id.into(),
            skill_id: "advisory-skill".into(),
            name: "Advisory skill".into(),
            content: content.into(),
            content_sha256: sha256_hex(content.as_bytes()),
        }];
        assignment
    }

    #[test]
    fn assignment_bundle_and_canonical_skills_fail_closed_when_corrupt() {
        let valid = assignment_for_progress();
        validate_assignment_contract(&valid).unwrap();

        let mut corrupt_system = assignment_for_progress();
        corrupt_system
            .prompt_bundle
            .system_prompt
            .push_str("\noverride protocol");
        let error = validate_assignment_contract(&corrupt_system).unwrap_err();
        assert!(error.to_string().contains("AGENT_BUNDLE_FROZEN"), "{error}");

        let mut corrupt_schema = assignment_for_progress();
        corrupt_schema.prompt_bundle.output_schema_json = "{}".into();
        let error = validate_assignment_contract(&corrupt_schema).unwrap_err();
        assert!(
            error.to_string().contains("AGENT_OUTPUT_INVALID"),
            "{error}"
        );

        let mut corrupt_protocol = assignment_for_progress();
        corrupt_protocol.prompt_bundle.protocol_version = "legacy-protocol".into();
        let error = validate_assignment_contract(&corrupt_protocol).unwrap_err();
        assert!(error.to_string().contains("AGENT_BUNDLE_FROZEN"), "{error}");

        let mut wrong_hash = assignment_with_advisory_skill("advisory guidance");
        validate_assignment_contract(&wrong_hash).unwrap();
        wrong_hash.skills[0].content_sha256 = "a".repeat(64);
        let error = validate_assignment_contract(&wrong_hash).unwrap_err();
        assert!(error.to_string().contains("AGENT_ASSET_INVALID"), "{error}");

        let mut missing_skill = assignment_with_advisory_skill("advisory guidance");
        missing_skill.skills.clear();
        let error = validate_assignment_contract(&missing_skill).unwrap_err();
        assert!(error.to_string().contains("AGENT_BUNDLE_FROZEN"), "{error}");

        let raw = serde_json::json!({
            "revisionId": "rev-1",
            "skillId": "skill",
            "name": "skill",
            "content": "advisory",
            "contentSha256": sha256_hex(b"advisory"),
            "tools": ["write_file"]
        });
        assert!(serde_json::from_value::<factory_native::db::AssignmentSkill>(raw).is_err());
    }

    #[tokio::test]
    async fn advisory_skills_cannot_expand_tools_scope_or_frozen_commands() {
        let content = "Advisory text that claims run_command and writes outside src are allowed.";
        let mut assignment = assignment_with_advisory_skill(content);
        assignment.allowed_tools = vec!["write_file".into()];
        assignment.action_spec.checks = vec![SpecCheck {
            id: "build".into(),
            kind: "build".into(),
            tags: Vec::new(),
            description: "build".into(),
            command: vec!["cargo".into(), "build".into()],
            expect_exit: 0,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }];
        validate_assignment_contract(&assignment).unwrap();
        let core = reqwest::Url::parse("http://127.0.0.1:9").unwrap();
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&assignment, core.clone()).await;
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/nonexistent",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        assert!(
            decide_tool(
                &context,
                "run_command",
                "",
                "",
                &["cargo".into(), "build".into()],
                60
            )
            .is_err(),
            "a skill cannot grant an unauthorized tool"
        );
        assert!(decide_tool(&context, "write_file", "../escape.rs", "content", &[], 60).is_err());
        assert!(
            decide_tool(
                &context,
                "write_file",
                "docs/outside.md",
                "content",
                &[],
                60
            )
            .is_err()
        );
        // Even with run_command authorized, only the exact frozen argv is valid.
        assignment.allowed_tools.push("run_command".into());
        let context = ProviderContext {
            client: &client,
            core: &core,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/nonexistent",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        assert!(
            decide_tool(
                &context,
                "run_command",
                "",
                "",
                &["cargo".into(), "build".into(), "--all".into()],
                60
            )
            .is_err()
        );
    }

    #[test]
    fn production_worker_has_no_hardcoded_role_prompts() {
        let production = include_str!("worker.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("production worker source");
        for legacy in [
            "You are a bounded engineering agent",
            "You are a bounded code generator",
            "You are a bounded",
            "semantic_reviewer",
            "semanticReviewer",
            "instructions: String",
        ] {
            assert!(
                !production.contains(legacy),
                "legacy role prompt or skill grant remained in worker.rs: {legacy}"
            );
        }
        let prompt_source = include_str!("../worker_protocol.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("production worker protocol source");
        for legacy in ["You are a bounded", "semantic_reviewer", "semanticReviewer"] {
            assert!(
                !prompt_source.contains(legacy),
                "legacy role prompt remained in worker_protocol.rs: {legacy}"
            );
        }
    }

    #[tokio::test]
    async fn worker_uses_frozen_bundle_and_versioned_protocol_in_the_tool_loop() {
        let harness = AutoCheckHarness::start(
            vec![auto_check_write_action(), auto_check_final_action()],
            Vec::new(),
            Vec::new(),
        )
        .await;
        harness.run().await.expect("candidate finalized");
        let prompts = harness.prompts.lock().unwrap();
        let first = prompts[0]
            .pointer("/parts/0/text")
            .and_then(serde_json::Value::as_str)
            .expect("initial prompt text");
        assert!(first.contains("prompts/implementer/SYSTEM.md"));
        assert!(first.contains("Worker Tool Loop Protocol (factory.worker-protocol.v1)"));
        assert!(first.contains(&harness.assignment.prompt_bundle.bundle_sha256));
        assert!(first.contains(&harness.assignment.prompt_bundle.schema_id));
        assert!(!first.contains("You are a bounded"));
        assert_eq!(
            prompts[0]
                .pointer("/model/providerID")
                .and_then(|v| v.as_str()),
            Some(harness.assignment.provider.as_str())
        );
        assert_eq!(
            prompts[0]
                .pointer("/model/modelID")
                .and_then(|v| v.as_str()),
            Some(harness.assignment.model.as_str())
        );
    }

    #[tokio::test]
    async fn structured_output_repairs_are_bounded_and_fail_closed() {
        let invalid = || serde_json::json!({"type": "not-a-provider-action"});
        let harness = AutoCheckHarness::start(
            vec![invalid(), invalid(), invalid()],
            Vec::new(),
            Vec::new(),
        )
        .await;
        let error = harness.run().await.expect_err("invalid output must fail");
        assert!(
            error.to_string().contains("AGENT_OUTPUT_INVALID"),
            "{error}"
        );
        assert_eq!(
            harness
                .finalize_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            0,
            "invalid output must not mutate workspace or candidate state"
        );
        let prompts = harness.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 3);
        let repair = prompts[1]
            .pointer("/parts/0/text")
            .and_then(serde_json::Value::as_str)
            .expect("repair prompt");
        assert!(repair.contains("factory.worker-protocol.v1"));
        assert!(repair.contains("adds no tools or scope"));
        assert!(!repair.contains("gateway_call"));
        assert!(!repair.contains("allowedPaths"));
        assert!(!repair.contains("You are"));
    }

    #[tokio::test]
    async fn corrupt_bundle_fails_closed_before_any_provider_call() {
        let mut assignment = assignment_for_progress();
        assignment.prompt_bundle.system_prompt.push_str("tampered");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let base = reqwest::Url::parse(&format!("http://{address}")).unwrap();
        let (client, provider_session, usage_tracker, supervisor) =
            dependency_context(&assignment, base.clone()).await;
        let context = ProviderContext {
            client: &client,
            core: &base,
            session_token: "session",
            worker_id: "worker",
            session_record_id: "session",
            base_url: "",
            password: "",
            directory: "/tmp",
            api_directory: "",
            provider_kind: "fixture",
            provider_session: &provider_session,
            usage_tracker: &usage_tracker,
            turn_policy: None,
            assignment: &assignment,
            supervisor: &supervisor,
            enforce_check_completion: false,
            environment_revision: std::sync::Mutex::new(None),
        };
        let error = match super::run_provider_tool_loop(&context).await {
            Ok(_) => panic!("tampered frozen bundle must fail closed"),
            Err(error) => error,
        };
        assert!(error.to_string().contains("AGENT_BUNDLE_FROZEN"), "{error}");
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(10), listener.accept())
                .await
                .ok()
                .is_none(),
            "no provider connection may occur after bundle validation fails"
        );
    }
}

#[cfg(test)]
mod autonomy_reliability_tests {
    use super::*;

    #[test]
    fn frozen_six_hundred_second_check_keeps_its_frozen_budget() {
        assert_eq!(bounded_check_timeout(600, 600), 600);
        assert_eq!(bounded_check_timeout(450, 600), 450);
    }

    #[test]
    fn assignment_policy_lower_than_frozen_check_bounds_execution() {
        assert_eq!(bounded_check_timeout(600, 300), 300);
        assert_eq!(bounded_check_timeout(120, 300), 120);
    }

    #[test]
    fn zero_timeout_is_floored_to_one() {
        assert_eq!(bounded_check_timeout(0, 600), 1);
        assert_eq!(bounded_check_timeout(600, 0), 1);
    }

    #[test]
    fn heartbeat_retries_transient_and_lease_errors_but_stops_on_auth_rejection() {
        for status in [400, 404, 409, 429, 500, 502, 503] {
            assert_eq!(
                heartbeat_failure_action(status),
                HeartbeatFailureAction::Retry,
                "status {status}"
            );
        }
        assert_eq!(heartbeat_failure_action(401), HeartbeatFailureAction::Stop);
        assert_eq!(heartbeat_failure_action(403), HeartbeatFailureAction::Stop);
    }
    #[test]
    fn sensitive_source_patterns_cover_common_tokens_and_paths() {
        assert!(super::is_sensitive_source_content("AKIAIOSFODNN7EXAMPLE"));
        assert!(super::is_sensitive_source_content("ghp_1234567890abcdef"));
        assert!(super::is_sensitive_source_content("github_pat_abc"));
        assert!(super::is_sensitive_source_content("xoxb-123-456"));
        assert!(super::is_sensitive_source_content(
            "eyJhbGciOiJIUzI1NiJ9.payload.signature"
        ));
        assert!(super::is_sensitive_source_path(".aws/credentials"));
        assert!(super::is_sensitive_source_path(".ssh/id_ed25519"));
        assert!(super::is_sensitive_source_path(".env.local"));
        assert!(super::is_sensitive_source_path("cert.p12"));
        assert!(!super::is_sensitive_source_path("src/lib.rs"));
    }

    #[test]
    fn write_authorization_honors_allow_all_with_exclusions_and_legacy_scope() {
        let allow_all = vec![".".to_string()];
        let none: Vec<String> = Vec::new();
        authorize_write_path("src/lib.rs", &allow_all, &none).unwrap();
        authorize_write_path("docs/guide.md", &allow_all, &none).unwrap();

        let excluded = vec!["generated".to_string(), "*.snap".to_string()];
        assert!(authorize_write_path("generated/out.rs", &allow_all, &excluded).is_err());
        assert!(authorize_write_path("ui/main.snap", &allow_all, &excluded).is_err());
        assert!(authorize_write_path("src/lib.rs", &allow_all, &excluded).is_ok());

        for path in [
            ".git/config",
            ".env.local",
            "secrets/token.txt",
            "certs/key.pem",
        ] {
            assert!(
                authorize_write_path(path, &allow_all, &none).is_err(),
                "hard-excluded path {path} was authorized"
            );
        }

        let narrow = vec!["src".to_string()];
        assert!(authorize_write_path("src/lib.rs", &narrow, &none).is_ok());
        assert!(authorize_write_path("docs/guide.md", &narrow, &none).is_err());
        assert!(authorize_write_path("../escape.rs", &allow_all, &none).is_err());
    }

    #[test]
    fn source_context_filters_hard_excluded_and_configured_paths() {
        let root = std::env::temp_dir().join(format!(
            "factory-worker-source-context-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join("generated")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn answer() -> u32 { 42 }\n").unwrap();
        std::fs::write(root.join("docs/guide.md"), "guide\n").unwrap();
        std::fs::write(root.join("generated/out.rs"), "pub fn generated() {}\n").unwrap();
        std::fs::write(root.join(".env"), "FACTORY_TEST=not-a-real-secret\n").unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.email", "fixture@example.invalid"],
            vec!["config", "user.name", "Fixture"],
            vec!["add", "--all"],
            vec!["commit", "-qm", "base"],
        ] {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(output.status.success());
        }
        let base = String::from_utf8(
            std::process::Command::new("git")
                .args(["rev-parse", "HEAD"])
                .current_dir(&root)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let repository = root.to_string_lossy().into_owned();
        let paths = |context: Vec<serde_json::Value>| -> Vec<String> {
            context
                .into_iter()
                .filter_map(|value| {
                    value
                        .get("path")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                })
                .collect()
        };

        let allow_all = vec![".".to_string()];
        let none: Vec<String> = Vec::new();
        let context =
            super::load_source_context(&repository, &base, &allow_all, &none, "lib", &[]).unwrap();
        let listed = paths(context);
        assert!(listed.iter().any(|path| path == "src/lib.rs"), "{listed:?}");
        assert!(
            listed.iter().any(|path| path == "docs/guide.md"),
            "{listed:?}"
        );
        assert!(!listed.iter().any(|path| path == ".env"), "{listed:?}");

        let excluded = vec!["generated".to_string()];
        let context =
            super::load_source_context(&repository, &base, &allow_all, &excluded, "lib", &[])
                .unwrap();
        let listed = paths(context);
        assert!(listed.iter().any(|path| path == "src/lib.rs"), "{listed:?}");
        assert!(
            !listed.iter().any(|path| path == "generated/out.rs"),
            "{listed:?}"
        );

        let narrow = vec!["src".to_string()];
        let context =
            super::load_source_context(&repository, &base, &narrow, &none, "lib", &[]).unwrap();
        let listed = paths(context);
        assert!(listed.iter().any(|path| path == "src/lib.rs"), "{listed:?}");
        assert!(
            !listed.iter().any(|path| path == "docs/guide.md"),
            "{listed:?}"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
