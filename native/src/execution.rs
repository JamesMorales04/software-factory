//! Durable per-Attempt workspaces and sandbox volume execution.
//!
//! The trusted Supervisor owns the Git worktree. The sandbox never receives a
//! host pathname: the snapshot is imported into a Podman named volume, the
//! container mounts only that volume, and the exported volume is validated
//! before it can replace worktree contents. This removes the former same-UID
//! pathname-to-mount race. It is not a complete isolation or credential
//! certification.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time,
};
use uuid::Uuid;

use crate::{
    runtime_broker::{self, ManagedResources, ResourceOwner},
    sandbox::SandboxError,
    workspace::{CandidateRevision, WorkspaceAllocator, WorkspaceError},
    workspace_archive::{self, ArchiveError},
};

pub const STATE_SCHEMA_VERSION: u32 = 1;
pub const MAX_EXECUTION_RUNTIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const OUTPUT_LIMIT: usize = 1024 * 1024;
pub const MAX_WORKSPACE_READ_BYTES: usize = 64 * 1024;
pub const MAX_WORKSPACE_FILE_BYTES: usize = 256 * 1024;
const MAX_LIST_ENTRIES: usize = 500;
const MAX_GREP_FILES: usize = 512;
const MAX_GREP_TOTAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_GREP_MATCHES: usize = 50;
const MAX_GREP_LINE_CHARS: usize = 300;
const MAX_REPOSITORY_ROOTS: usize = 32;
const MAX_STATE_RECORDS: usize = 4096;
const STATE_PREFIX: &str = "workspace-";
const VOLUME_PREFIX: &str = "factory-ws-";
const CONTAINER_PREFIX: &str = "factory-exec-";
const DEPENDENCY_CONTAINER_PREFIX: &str = "factory-deps-";

#[derive(Debug, thiserror::Error)]
pub enum ExecutionError {
    #[error("workspace state is invalid: {0}")]
    Invalid(String),
    #[error("workspace state I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("workspace state archive: {0}")]
    Archive(#[from] ArchiveError),
    #[error("workspace Git operation failed: {0}")]
    Workspace(#[from] WorkspaceError),
    #[error("workspace volume operation failed: {0}")]
    Volume(String),
    #[error("dependency acquisition failed: {0}")]
    Dependency(String),
    #[error("sandbox operation failed: {0}")]
    Sandbox(#[from] SandboxError),
    #[error("workspace already has a different identity")]
    Conflict,
    /// A rejected workspace allocation with a bounded, non-secret reason used
    /// by the Supervisor response and the next real-lifecycle probe.
    #[error("workspace allocation conflict: {0}")]
    ConflictReason(&'static str),
    #[error("workspace not found")]
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WorkspaceAllocation {
    pub attempt_id: String,
    pub repository: String,
    pub base_commit: String,
    #[serde(default)]
    pub generation: i64,
    #[serde(default)]
    pub action_spec_sha256: String,
    /// Core-signed Attempt grant. The Supervisor rejects allocation without a
    /// valid, unexpired grant.
    #[serde(default)]
    pub attempt_grant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceHandle {
    pub workspace_id: String,
    pub attempt_id: String,
    pub base_commit: String,
    #[serde(default)]
    pub generation: i64,
    pub status: WorkspaceStatus,
    pub candidate: Option<CandidateRevision>,
    #[serde(default)]
    pub capability: String,
    #[serde(default)]
    pub capability_expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkspaceStatus {
    Allocated,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRecord {
    pub schema_version: u32,
    pub workspace_id: String,
    pub attempt_id: String,
    pub repository: String,
    pub base_commit: String,
    pub generation: i64,
    pub worktree: String,
    pub worktree_device: u64,
    pub worktree_inode: u64,
    pub volume: String,
    pub container: Option<String>,
    pub status: WorkspaceStatus,
    pub candidate: Option<CandidateRevision>,
    pub snapshot_sha256: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
    #[serde(default)]
    pub capability_expires_at_ms: i64,
}

impl WorkspaceRecord {
    fn handle(&self) -> WorkspaceHandle {
        WorkspaceHandle {
            workspace_id: self.workspace_id.clone(),
            attempt_id: self.attempt_id.clone(),
            base_commit: self.base_commit.clone(),
            generation: self.generation,
            status: self.status.clone(),
            candidate: self.candidate.clone(),
            capability: String::new(),
            capability_expires_at_ms: self.capability_expires_at_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecuteWorkspace {
    pub image: String,
    pub argv: Vec<String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AppliedFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ApplyFilesRequest {
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    pub files: Vec<AppliedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct WriteFilesRequest {
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    pub files: Vec<AppliedFile>,
    #[serde(default = "default_true")]
    pub reset: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReadFileRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFileResult {
    pub path: String,
    pub content: String,
    pub bytes: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ListDirRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDirEntry {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDirResult {
    pub path: String,
    pub entries: Vec<ListDirEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GrepRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub path: String,
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepMatch {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepResult {
    pub query: String,
    pub matches: Vec<GrepMatch>,
    pub truncated: bool,
    pub files_scanned: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PatchFileRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub path: String,
    pub edits: Vec<crate::tool_registry::PatchEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchFileResult {
    pub path: String,
    pub bytes_written: usize,
    pub content_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DeleteFileRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFileResult {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RenameFileRequest {
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameFileResult {
    pub from: String,
    pub to: String,
    pub content_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolRunRequest {
    pub image: String,
    pub argv: Vec<String>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub candidate: Option<CandidateRevision>,
    pub snapshot_sha256: String,
    pub workspace: WorkspaceHandle,
    pub confinement: ConfinementEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfinementEvidence {
    pub mount_kind: String,
    pub host_workspace_mounted: bool,
    pub network: String,
    pub read_only_root: bool,
    pub capabilities_dropped: bool,
    pub no_new_privileges: bool,
    pub image: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedOutput {
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// Narrow asynchronous volume/container port. Production uses rootless Podman.
pub trait VolumeBackend: Send + Sync {
    /// Service that owns resources created by this backend. Orphan
    /// reconciliation removes only resources carrying this owner label.
    fn owner(&self) -> ResourceOwner;
    fn create_volume(
        &self,
        name: &str,
        workspace_id: &str,
    ) -> impl std::future::Future<Output = Result<(), ExecutionError>> + Send;
    fn remove_volume(
        &self,
        name: &str,
    ) -> impl std::future::Future<Output = Result<(), ExecutionError>> + Send;
    fn import_volume(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> impl std::future::Future<Output = Result<(), ExecutionError>> + Send;
    fn export_volume(
        &self,
        name: &str,
    ) -> impl std::future::Future<Output = Result<Vec<u8>, ExecutionError>> + Send;
    fn run(
        &self,
        volume: &str,
        container: &str,
        image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> impl std::future::Future<Output = Result<BoundedOutput, ExecutionError>> + Send;
    fn acquire_dependencies(
        &self,
        volume: &str,
        container: &str,
        request: &crate::dependency_service::DependencyAcquireRequest,
    ) -> impl std::future::Future<
        Output = Result<crate::dependency_service::DependencyAcquireReceipt, ExecutionError>,
    > + Send;
    fn remove_container(
        &self,
        name: &str,
    ) -> impl std::future::Future<Output = Result<(), ExecutionError>> + Send;

    /// Cancel one in-flight frozen environment check for `volume`, if the
    /// backend owns a builder-check route. The default is "no active check" so
    /// local/direct backends keep their existing fail-closed behavior.
    fn cancel_environment_check(
        &self,
        _volume: &str,
        _check_token: &str,
    ) -> impl std::future::Future<Output = Result<bool, ExecutionError>> + Send {
        async { Ok(false) }
    }
    /// Read-only managed-resource inventory used by startup reconciliation.
    /// Backends that cannot enumerate return `None` and the sweep is skipped.
    fn list_managed(
        &self,
    ) -> impl std::future::Future<Output = Result<Option<ManagedResources>, ExecutionError>> + Send
    {
        async { Ok(None) }
    }
}

/// Outcome of one idempotent reconciliation pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconcileReport {
    pub recovered_running: usize,
    pub removed_records: usize,
    pub removed_orphan_volumes: usize,
    pub removed_orphan_containers: usize,
    pub preserved_managed: usize,
    pub cleanup_failures: usize,
    pub sweep_supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sweep_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RootlessPodmanVolumes {
    executable: OsString,
    allowed_images: BTreeSet<String>,
    max_runtime: Duration,
    owner: ResourceOwner,
}

impl RootlessPodmanVolumes {
    pub fn new(
        allowed_images: impl IntoIterator<Item = String>,
        owner: ResourceOwner,
    ) -> Result<Self, ExecutionError> {
        let allowed_images: BTreeSet<String> = allowed_images.into_iter().collect();
        if allowed_images.is_empty()
            || allowed_images.iter().any(|image| {
                image.is_empty() || image.starts_with('-') || image.chars().any(char::is_whitespace)
            })
        {
            return Err(ExecutionError::Invalid(
                "an exact non-empty image allowlist is required".into(),
            ));
        }
        Ok(Self {
            executable: OsString::from("podman"),
            allowed_images,
            max_runtime: MAX_EXECUTION_RUNTIME,
            owner,
        })
    }

    pub async fn preflight(&self) -> Result<(), ExecutionError> {
        let output = time::timeout(
            Duration::from_secs(10),
            Command::new(&self.executable)
                .arg("--remote=false")
                .args(["info", "--format", "json"])
                .env_remove("CONTAINER_HOST")
                .env_remove("CONTAINER_CONNECTION")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| ExecutionError::Volume("podman info timed out".into()))??;
        if !output.status.success() {
            return Err(ExecutionError::Volume(format!(
                "podman info failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let info: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|error| ExecutionError::Volume(format!("invalid podman info: {error}")))?;
        if info
            .pointer("/host/security/rootless")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        {
            return Err(ExecutionError::Volume(
                "Podman did not confirm rootless mode".into(),
            ));
        }
        Ok(())
    }

    async fn podman<I, S>(&self, args: I) -> Result<std::process::Output, ExecutionError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let output = time::timeout(
            Duration::from_secs(30),
            Command::new(&self.executable)
                .args(args)
                .env_remove("CONTAINER_HOST")
                .env_remove("CONTAINER_CONNECTION")
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| ExecutionError::Volume("Podman command timed out".into()))??;
        Ok(output)
    }

    async fn volume_labels(
        &self,
        name: &str,
    ) -> Result<Option<BTreeMap<String, String>>, ExecutionError> {
        let output = self
            .podman([
                "--remote=false",
                "volume",
                "inspect",
                "--format",
                "json",
                name,
            ])
            .await?;
        if !output.status.success() {
            let exists = self
                .podman(["--remote=false", "volume", "exists", name])
                .await?;
            if exists.status.code() == Some(1) {
                return Ok(None);
            }
            return Err(ExecutionError::Volume(format!(
                "volume inspect failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        runtime_broker::parse_volume_labels(&output.stdout)
            .map(Some)
            .map_err(ExecutionError::Volume)
    }

    async fn container_labels(
        &self,
        name: &str,
    ) -> Result<Option<BTreeMap<String, String>>, ExecutionError> {
        let output = self
            .podman(["--remote=false", "inspect", "--format", "json", name])
            .await?;
        if !output.status.success() {
            let exists = self
                .podman(["--remote=false", "container", "exists", name])
                .await?;
            if exists.status.code() == Some(1) {
                return Ok(None);
            }
            return Err(ExecutionError::Volume(format!(
                "container inspect failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        runtime_broker::parse_container_labels(&output.stdout)
            .map(Some)
            .map_err(ExecutionError::Volume)
    }
}

impl RootlessPodmanVolumes {
    fn container_args(
        &self,
        volume: &str,
        image: &str,
        argv: &[String],
        timeout: Duration,
        container: &str,
    ) -> Result<Vec<OsString>, ExecutionError> {
        validate_volume_name(volume)?;
        validate_container_name(container)?;
        if !self.allowed_images.contains(image) {
            return Err(ExecutionError::Invalid(format!(
                "image is not allowlisted: {image}"
            )));
        }
        if argv.is_empty() || argv[0].is_empty() {
            return Err(ExecutionError::Invalid(
                "execution argv must contain an executable".into(),
            ));
        }
        let seconds = timeout.as_secs().max(1).to_string();
        let mut args: Vec<OsString> = vec![
            "--remote=false".into(),
            "run".into(),
            "--rm".into(),
            format!("--name={container}").into(),
            "--label=io.software-factory.managed=true".into(),
            format!("--label=io.software-factory.workspace={volume}").into(),
            format!("--label=io.software-factory.owner={}", self.owner.as_str()).into(),
            "--pull=never".into(),
            "--network=none".into(),
            "--read-only".into(),
            "--tmpfs=/tmp:rw,noexec,nosuid,size=512m".into(),
            "--tmpfs=/cargo-target:rw,nodev,nosuid,size=512m".into(),
            "--cap-drop=all".into(),
            "--security-opt=no-new-privileges".into(),
            "--userns=keep-id".into(),
            "--pids-limit=128".into(),
            "--memory=1g".into(),
            "--cpus=2".into(),
            format!("--timeout={seconds}").into(),
            "--workdir=/workspace".into(),
            "--env=HOME=/tmp".into(),
            "--env=TMPDIR=/tmp".into(),
            "--env=CARGO_TARGET_DIR=/cargo-target".into(),
            format!("--volume={volume}:/workspace:rw").into(),
            image.into(),
        ];
        args.extend(argv.iter().map(OsString::from));
        Ok(args)
    }

    async fn remove_volume_unchecked(&self, name: &str) -> Result<(), ExecutionError> {
        let output = self
            .podman(["--remote=false", "volume", "rm", "--force", name])
            .await?;
        if !output.status.success() {
            let exists = self
                .podman(["--remote=false", "volume", "exists", name])
                .await?;
            if exists.status.code() == Some(1) {
                return Ok(());
            }
            return Err(ExecutionError::Volume(format!(
                "volume removal failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }
}

/// Broker-backed execution backend used by containerized trusted services.
#[derive(Clone)]
pub struct BrokerVolumes {
    client: crate::runtime_broker::RuntimeBrokerClient,
    max_runtime: Duration,
    owner: ResourceOwner,
}

impl BrokerVolumes {
    pub fn new(base: &str, token: String, owner: ResourceOwner) -> Result<Self, ExecutionError> {
        let client = crate::runtime_broker::RuntimeBrokerClient::new(base, token, owner)
            .map_err(|error| ExecutionError::Volume(error.to_string()))?;
        Ok(Self {
            client,
            max_runtime: MAX_EXECUTION_RUNTIME,
            owner,
        })
    }

    pub async fn preflight(&self) -> Result<(), ExecutionError> {
        self.client
            .preflight()
            .await
            .map_err(|error| ExecutionError::Volume(error.to_string()))
    }

    pub fn client(&self) -> &crate::runtime_broker::RuntimeBrokerClient {
        &self.client
    }
}

impl VolumeBackend for BrokerVolumes {
    fn owner(&self) -> ResourceOwner {
        self.owner
    }

    async fn create_volume(&self, name: &str, workspace_id: &str) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        validate_workspace_id(workspace_id)?;
        self.client
            .create_volume(&crate::runtime_broker::NewVolume {
                volume: name.to_owned(),
                workspace_id: workspace_id.to_owned(),
            })
            .await
            .map_err(ExecutionError::from)
    }

    async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        self.client
            .remove_volume(name)
            .await
            .map_err(ExecutionError::from)
    }

    async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        self.client
            .import_volume(name, bytes.to_vec())
            .await
            .map_err(ExecutionError::from)
    }

    async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
        validate_volume_name(name)?;
        self.client
            .export_volume(name)
            .await
            .map_err(ExecutionError::from)
    }

    async fn cancel_environment_check(
        &self,
        volume: &str,
        check_token: &str,
    ) -> Result<bool, ExecutionError> {
        validate_volume_name(volume)?;
        self.client
            .cancel_environment_check(volume, check_token)
            .await
            .map_err(ExecutionError::from)
    }

    async fn run(
        &self,
        volume: &str,
        container: &str,
        image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<BoundedOutput, ExecutionError> {
        validate_volume_name(volume)?;
        validate_container_name(container)?;
        if argv.is_empty() || argv[0].is_empty() {
            return Err(ExecutionError::Invalid(
                "execution argv must contain an executable".into(),
            ));
        }
        if timeout < Duration::from_secs(1) || timeout > self.max_runtime {
            return Err(ExecutionError::Invalid(
                "execution timeout is outside the configured bound".into(),
            ));
        }
        let result = self
            .client
            .run_container(&crate::runtime_broker::RunContainer {
                volume,
                container,
                image,
                argv,
                timeout_secs: timeout.as_secs(),
            })
            .await
            .map_err(ExecutionError::from)?;
        Ok(crate::runtime_broker::run_result(result))
    }

    async fn acquire_dependencies(
        &self,
        volume: &str,
        container: &str,
        request: &crate::dependency_service::DependencyAcquireRequest,
    ) -> Result<crate::dependency_service::DependencyAcquireReceipt, ExecutionError> {
        validate_volume_name(volume)?;
        validate_container_name(container)?;
        if !container.starts_with(DEPENDENCY_CONTAINER_PREFIX) {
            return Err(ExecutionError::Invalid(
                "dependency acquisition requires a dependency container identity".into(),
            ));
        }
        let wire = crate::dependency_service::DependencyAcquireWireRequest {
            volume: volume.to_owned(),
            adapter: request.adapter.clone(),
            container: container.to_owned(),
            workdir: request.workdir.clone(),
            lockfile_path: request.lockfile_path.clone(),
            lockfile_sha256: request.lockfile_sha256.clone(),
            vendor_path: request.vendor_path.clone(),
            registry: request.registry.clone(),
            timeout_secs: request.timeout_secs,
        };
        self.client
            .acquire_dependencies(&wire)
            .await
            .map_err(|error| ExecutionError::Dependency(error.to_string()))
    }

    async fn remove_container(&self, name: &str) -> Result<(), ExecutionError> {
        validate_container_name(name)?;
        self.client
            .remove_container(name)
            .await
            .map_err(ExecutionError::from)
    }

    async fn list_managed(&self) -> Result<Option<ManagedResources>, ExecutionError> {
        self.client
            .list_managed_resources()
            .await
            .map(Some)
            .map_err(ExecutionError::from)
    }
}

impl VolumeBackend for RootlessPodmanVolumes {
    fn owner(&self) -> ResourceOwner {
        self.owner
    }

    async fn create_volume(&self, name: &str, workspace_id: &str) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        validate_workspace_id(workspace_id)?;
        if let Some(labels) = self.volume_labels(name).await? {
            if runtime_broker::volume_identity_matches(&labels, self.owner, workspace_id) {
                self.remove_volume_unchecked(name).await?;
            } else if runtime_broker::legacy_workspace_identity_matches(&labels, workspace_id) {
                tracing::info!(
                    volume = name,
                    workspace = workspace_id,
                    owner = self.owner.as_str(),
                    "adopted legacy workspace volume"
                );
                self.remove_volume_unchecked(name).await?;
            } else {
                return Err(ExecutionError::Conflict);
            }
        }
        let output = self
            .podman([
                "--remote=false",
                "volume",
                "create",
                "--label",
                "io.software-factory.managed=true",
                "--label",
                &format!("io.software-factory.workspace={workspace_id}"),
                "--label",
                &format!("io.software-factory.owner={}", self.owner.as_str()),
                name,
            ])
            .await?;
        if !output.status.success() {
            return Err(ExecutionError::Volume(format!(
                "volume create failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }

    async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        if let Some(labels) = self.volume_labels(name).await? {
            if !runtime_broker::resource_owner_matches(&labels, self.owner) {
                return Err(ExecutionError::Conflict);
            }
            self.remove_volume_unchecked(name).await?;
        }
        Ok(())
    }

    async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
        validate_volume_name(name)?;
        let mut child = Command::new(&self.executable)
            .args(["--remote=false", "volume", "import", name, "-"])
            .env_remove("CONTAINER_HOST")
            .env_remove("CONTAINER_CONNECTION")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(ExecutionError::Io)?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| ExecutionError::Volume("volume import stdin unavailable".into()))?;
        let bytes = bytes.to_vec();
        let writer = tokio::spawn(async move {
            stdin.write_all(&bytes).await?;
            stdin.shutdown().await
        });
        let output = time::timeout(Duration::from_secs(60), child.wait_with_output())
            .await
            .map_err(|_| ExecutionError::Volume("volume import timed out".into()))??;
        writer
            .await
            .map_err(|error| ExecutionError::Volume(format!("volume import writer: {error}")))??;
        if !output.status.success() {
            return Err(ExecutionError::Volume(format!(
                "volume import failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        Ok(())
    }

    async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
        validate_volume_name(name)?;
        let mut child = Command::new(&self.executable)
            .args(["--remote=false", "volume", "export", name])
            .env_remove("CONTAINER_HOST")
            .env_remove("CONTAINER_CONNECTION")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(ExecutionError::Io)?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ExecutionError::Volume("volume export stdout unavailable".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| ExecutionError::Volume("volume export stderr unavailable".into()))?;
        let stdout_task = tokio::spawn(read_bounded(stdout, 64 * 1024 * 1024));
        let status = time::timeout(Duration::from_secs(60), child.wait())
            .await
            .map_err(|_| ExecutionError::Volume("volume export timed out".into()))??;
        let (bytes, truncated) = stdout_task
            .await
            .map_err(|error| ExecutionError::Volume(format!("volume export reader: {error}")))??;
        let stderr = read_bounded(stderr, OUTPUT_LIMIT).await?.0;
        if !status.success() {
            return Err(ExecutionError::Volume(format!(
                "volume export failed: {}",
                String::from_utf8_lossy(&stderr).trim()
            )));
        }
        if truncated {
            return Err(ExecutionError::Volume(
                "volume export exceeded the archive bound".into(),
            ));
        }
        Ok(bytes)
    }

    async fn run(
        &self,
        volume: &str,
        container: &str,
        image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<BoundedOutput, ExecutionError> {
        validate_volume_name(volume)?;
        validate_container_name(container)?;
        if !self.allowed_images.contains(image) {
            return Err(ExecutionError::Invalid(format!(
                "image is not allowlisted: {image}"
            )));
        }
        if argv.is_empty() || argv[0].is_empty() {
            return Err(ExecutionError::Invalid(
                "execution argv must contain an executable".into(),
            ));
        }
        if timeout < Duration::from_secs(1) || timeout > self.max_runtime {
            return Err(ExecutionError::Invalid(
                "execution timeout is outside the configured bound".into(),
            ));
        }
        let args = self.container_args(volume, image, argv, timeout, container)?;
        let mut child = Command::new(&self.executable)
            .args(&args)
            .env_remove("CONTAINER_HOST")
            .env_remove("CONTAINER_CONNECTION")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(ExecutionError::Io)?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ExecutionError::Volume("container stdout unavailable".into()))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| ExecutionError::Volume("container stderr unavailable".into()))?;
        let stdout_task = tokio::spawn(read_bounded(stdout, OUTPUT_LIMIT));
        let stderr_task = tokio::spawn(read_bounded(stderr, OUTPUT_LIMIT));
        let lifetime = timeout + Duration::from_secs(15);
        let status = match time::timeout(lifetime, child.wait()).await {
            Ok(result) => result?,
            Err(_) => {
                let _ = self.remove_container(container).await;
                stdout_task.abort();
                stderr_task.abort();
                return Err(ExecutionError::Volume("sandbox execution timed out".into()));
            }
        };
        let _ = self.remove_container(container).await;
        let (stdout, stdout_truncated) = stdout_task
            .await
            .map_err(|error| ExecutionError::Volume(format!("stdout reader: {error}")))??;
        let (stderr, stderr_truncated) = stderr_task
            .await
            .map_err(|error| ExecutionError::Volume(format!("stderr reader: {error}")))??;
        Ok(BoundedOutput {
            exit_code: status.code(),
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
        })
    }

    async fn acquire_dependencies(
        &self,
        _volume: &str,
        _container: &str,
        _request: &crate::dependency_service::DependencyAcquireRequest,
    ) -> Result<crate::dependency_service::DependencyAcquireReceipt, ExecutionError> {
        // Host-only development must not acquire dependencies outside the
        // runtime broker. The installed product fails closed rather than
        // falling back to a host Cargo/network path.
        Err(ExecutionError::Dependency(
            "dependency acquisition requires the runtime broker".into(),
        ))
    }

    async fn remove_container(&self, name: &str) -> Result<(), ExecutionError> {
        validate_container_name(name)?;
        if let Some(labels) = self.container_labels(name).await? {
            if !runtime_broker::resource_owner_matches(&labels, self.owner) {
                return Err(ExecutionError::Conflict);
            }
            let output = self
                .podman(["--remote=false", "rm", "--force", "--time=0", name])
                .await?;
            if !output.status.success() {
                let exists = self
                    .podman(["--remote=false", "container", "exists", name])
                    .await?;
                if exists.status.code() == Some(1) {
                    return Ok(());
                }
                return Err(ExecutionError::Volume(format!(
                    "container removal failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )));
            }
        }
        Ok(())
    }

    async fn list_managed(&self) -> Result<Option<ManagedResources>, ExecutionError> {
        let filter = "label=io.software-factory.managed=true";
        let volumes = self
            .podman([
                "--remote=false",
                "volume",
                "ls",
                "--filter",
                filter,
                "--format",
                "json",
            ])
            .await?;
        if !volumes.status.success() {
            return Err(ExecutionError::Volume(format!(
                "managed volume listing failed: {}",
                String::from_utf8_lossy(&volumes.stderr).trim()
            )));
        }
        let containers = self
            .podman([
                "--remote=false",
                "ps",
                "-a",
                "--filter",
                filter,
                "--format",
                "json",
            ])
            .await?;
        if !containers.status.success() {
            return Err(ExecutionError::Volume(format!(
                "managed container listing failed: {}",
                String::from_utf8_lossy(&containers.stderr).trim()
            )));
        }
        Ok(Some(ManagedResources {
            volumes: runtime_broker::parse_volume_inventory(&volumes.stdout)
                .map_err(ExecutionError::Volume)?,
            containers: runtime_broker::parse_container_inventory(&containers.stdout)
                .map_err(ExecutionError::Volume)?,
        }))
    }
}

/// One in-flight Supervisor-proxied environment check.
///
/// The lease is the check's only finalization identity: it carries the
/// workspace volume and the unguessable check token, so a stale generation can
/// neither cancel nor release a newer registration. `orphaned` is set only when
/// the task that owns the check disappears without finalizing, which lets a
/// newer generation ask the backend that owns the check whether any live
/// container remains before takeover.
/// Cancellation is requested first and only becomes confirmed once the backend
/// that owns the check reports it gone.
const CHECK_CANCEL_NONE: u8 = 0;
const CHECK_CANCEL_REQUESTED: u8 = 1;
const CHECK_CANCEL_CONFIRMED: u8 = 2;

#[derive(Clone)]
pub struct EnvironmentCheckLease {
    workspace_id: String,
    generation: i64,
    volume: String,
    token: String,
    orphaned: Arc<AtomicBool>,
    /// Cancellation state lives in the lease, not in a process-wide token map,
    /// so an aborted task cannot leave orphaned tokens behind.
    cancellation: Arc<AtomicU8>,
}

impl EnvironmentCheckLease {
    pub fn workspace_id(&self) -> &str {
        &self.workspace_id
    }

    pub fn generation(&self) -> i64 {
        self.generation
    }

    pub fn volume(&self) -> &str {
        &self.volume
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// True only when the owning task is gone. A check that is merely
    /// unresponsive is still owned and must stay fail-closed.
    pub fn is_orphaned(&self) -> bool {
        self.orphaned.load(Ordering::SeqCst)
    }

    pub fn mark_orphaned(&self) {
        self.orphaned.store(true, Ordering::SeqCst);
    }

    /// True once cancellation was requested for this exact check.
    pub fn cancellation_requested(&self) -> bool {
        self.cancellation.load(Ordering::SeqCst) != CHECK_CANCEL_NONE
    }

    /// True only once the owning backend confirmed the check is gone.
    pub fn cancellation_confirmed(&self) -> bool {
        self.cancellation.load(Ordering::SeqCst) == CHECK_CANCEL_CONFIRMED
    }

    fn mark_cancel_requested(&self) {
        self.cancellation
            .fetch_max(CHECK_CANCEL_REQUESTED, Ordering::SeqCst);
    }

    fn mark_cancel_confirmed(&self) {
        self.cancellation
            .fetch_max(CHECK_CANCEL_CONFIRMED, Ordering::SeqCst);
    }
}

pub struct WorkspaceManager<B: VolumeBackend> {
    workspace_root: PathBuf,
    state_root: PathBuf,
    project_roots: Vec<PathBuf>,
    backend: B,
    lock: Arc<tokio::sync::Mutex<()>>,
    operation_locks:
        Arc<std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    active: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    /// In-flight Supervisor-proxied environment checks, keyed by workspace. The
    /// broker owns the check container, so cancellation is addressed by the
    /// lease volume and token rather than a guessed container name.
    active_checks: Arc<std::sync::Mutex<std::collections::HashMap<String, EnvironmentCheckLease>>>,
    /// Check-token cancellations. A check token is unguessable and unique per
    /// check, so a late cancellation of an older check can never block a newer
    /// Generation of the last revocation observed for a workspace. A check may
    /// only start for a generation that has not been revoked, and a revocation
    /// of an older generation can never block a newer one.
    check_revocations: Arc<std::sync::Mutex<std::collections::HashMap<String, i64>>>,
    cancelled: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl<B: VolumeBackend> WorkspaceManager<B> {
    pub fn new(
        workspace_root: impl AsRef<Path>,
        state_root: impl AsRef<Path>,
        project_roots: impl IntoIterator<Item = PathBuf>,
        backend: B,
    ) -> Result<Self, ExecutionError> {
        let workspace_root = prepare_private_directory(workspace_root.as_ref())?;
        let state_root = prepare_private_directory(state_root.as_ref())?;
        let project_roots: Vec<PathBuf> = project_roots
            .into_iter()
            .map(|root| canonical_repository_root(&root))
            .collect::<Result<_, _>>()?;
        if project_roots.is_empty() {
            return Err(ExecutionError::Invalid(
                "at least one explicit project root is required".into(),
            ));
        }
        if project_roots.len() > MAX_REPOSITORY_ROOTS {
            return Err(ExecutionError::Invalid(
                "too many project roots are configured".into(),
            ));
        }
        Ok(Self {
            workspace_root,
            state_root,
            project_roots,
            backend,
            lock: Arc::new(tokio::sync::Mutex::new(())),
            operation_locks: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            active: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            active_checks: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            check_revocations: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            cancelled: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
        })
    }

    pub async fn allocate(
        &self,
        input: &WorkspaceAllocation,
    ) -> Result<WorkspaceHandle, ExecutionError> {
        validate_attempt_id(&input.attempt_id)?;
        let _write = self.lock.lock().await;
        if let Some(mut record) = self.load_record(&input.attempt_id)? {
            let authorized = self.authorize_repository(&record.repository)?;
            if !record.base_commit.eq_ignore_ascii_case(&input.base_commit)
                || !authorized
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&input.repository)
            {
                return Err(ExecutionError::ConflictReason(
                    "repository_or_base_mismatch",
                ));
            }
            let recovering_generation = record.generation != input.generation;
            if recovering_generation {
                // A restart can leave the durable workspace record under the
                // previous lease generation while Core legitimately issues a
                // newer generation for the same Attempt. Recover only a newer
                // lease whose older generation is no longer live; a live
                // execution, an older lease, or a completed candidate remains a
                // conflict. Updating the generation invalidates the old
                // workspace capability.
                let active = self
                    .active
                    .lock()
                    .unwrap()
                    .contains_key(&record.workspace_id);
                let check = self
                    .active_checks
                    .lock()
                    .unwrap()
                    .get(&record.workspace_id)
                    .cloned();
                if input.generation <= record.generation {
                    return Err(ExecutionError::ConflictReason("generation_not_newer"));
                }
                if record.status == WorkspaceStatus::Completed {
                    return Err(ExecutionError::ConflictReason("completed_workspace"));
                }
                if active {
                    return Err(ExecutionError::ConflictReason("active_execution"));
                }
                if let Some(check) = check {
                    if !check.is_orphaned() {
                        return Err(ExecutionError::ConflictReason("active_environment_check"));
                    }
                    // The task that owned this check is gone, so no handler can
                    // finalize it. Release the registration only after the
                    // backend that owns the check confirms that no live check
                    // container remains; an unreachable or ambiguous backend
                    // stays fail-closed under the same typed reason.
                    if self.cancel_environment_check(&check).await.is_err() {
                        return Err(ExecutionError::ConflictReason("active_environment_check"));
                    }
                }
                if record.container.is_some() {
                    return Err(ExecutionError::ConflictReason("stale_container_reference"));
                }
                // The record carries no live container reference and no
                // operation/check is registered. Remove any stale volume before
                // recreating it under the newer generation.
                self.backend.remove_volume(&record.volume).await?;
                record.generation = input.generation;
                record.status = WorkspaceStatus::Allocated;
                record.candidate = None;
                record.snapshot_sha256 = None;
                record.error = None;
                record.updated_at_ms = now_ms();
                record.capability_expires_at_ms = (now_ms() as i64)
                    .saturating_add(MAX_EXECUTION_RUNTIME.as_millis() as i64 + 60_000);
            }
            if record.status == WorkspaceStatus::Completed {
                let candidate = record.candidate.clone().ok_or_else(|| {
                    ExecutionError::Invalid("completed workspace has no candidate".into())
                })?;
                crate::workspace::verify_candidate_commit(
                    &authorized,
                    &record.base_commit,
                    &candidate.commit_sha,
                    &candidate.tree_sha,
                )?;
                record.capability_expires_at_ms = (now_ms() as i64)
                    .saturating_add(MAX_EXECUTION_RUNTIME.as_millis() as i64 + 60_000);
                self.write_record(&record)?;
                return Ok(record.handle());
            }
            if let Ok(mut workspace) = self.open_existing(&record) {
                if let Err(error) = workspace.reset_to_base() {
                    let _ = workspace.cleanup();
                    if recovering_generation {
                        let _ = self.remove_record(&record.attempt_id);
                    }
                    return Err(error.into());
                }
                record.status = WorkspaceStatus::Allocated;
                record.candidate = None;
                record.snapshot_sha256 = None;
                record.container = None;
                record.error = None;
                record.updated_at_ms = now_ms();
                record.capability_expires_at_ms = (now_ms() as i64)
                    .saturating_add(MAX_EXECUTION_RUNTIME.as_millis() as i64 + 60_000);
                if let Err(error) = self.write_record(&record) {
                    if recovering_generation {
                        let _ = self.remove_record(&record.attempt_id);
                    }
                    return Err(error);
                }
                if let Err(error) = self
                    .backend
                    .create_volume(&record.volume, &record.workspace_id)
                    .await
                {
                    if recovering_generation {
                        let _ = self.remove_record(&record.attempt_id);
                    }
                    return Err(error);
                }
                return Ok(record.handle());
            }
            let _ = self.backend.remove_volume(&record.volume).await;
            self.remove_record(&record.attempt_id)?;
        }
        let repository = self.authorize_repository(&input.repository)?;
        let allocator = WorkspaceAllocator::new(&repository, &self.workspace_root)?;
        let mut workspace = allocator.allocate(&input.attempt_id, &input.base_commit)?;
        let identity = workspace.identity()?;
        let workspace_id = Uuid::new_v4().to_string();
        let volume = format!("{VOLUME_PREFIX}{workspace_id}");
        let record = WorkspaceRecord {
            schema_version: STATE_SCHEMA_VERSION,
            workspace_id: workspace_id.clone(),
            attempt_id: input.attempt_id.clone(),
            repository: repository.to_string_lossy().into_owned(),
            base_commit: input.base_commit.to_lowercase(),
            generation: input.generation,
            worktree: workspace.path().to_string_lossy().into_owned(),
            worktree_device: identity.0,
            worktree_inode: identity.1,
            volume: volume.clone(),
            container: None,
            status: WorkspaceStatus::Allocated,
            candidate: None,
            snapshot_sha256: None,
            created_at_ms: now_ms(),
            updated_at_ms: now_ms(),
            error: None,
            capability_expires_at_ms: (now_ms() as i64)
                .saturating_add(MAX_EXECUTION_RUNTIME.as_millis() as i64 + 60_000),
        };
        if let Err(error) = self.write_record(&record) {
            let _ = workspace.cleanup();
            return Err(error);
        }
        if let Err(error) = self.backend.create_volume(&volume, &workspace_id).await {
            let _ = workspace.cleanup();
            let _ = self.remove_record(&input.attempt_id);
            return Err(error);
        }
        Ok(record.handle())
    }

    pub async fn write_files(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &WriteFilesRequest,
    ) -> Result<WorkspaceHandle, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_files(&input.allowed_paths, &input.excluded_paths, &input.files)?;
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        if input.reset {
            workspace.reset_to_base()?;
        }
        write_files_to_workspace(&workspace, &input.files)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(record.handle())
    }

    pub async fn read_file(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &ReadFileRequest,
    ) -> Result<ReadFileResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.path,
            &input.allowed_paths,
            &input.excluded_paths,
            false,
        )?;
        let _write = self.lock.lock().await;
        let record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let target = workspace_existing_file(&root, &input.path)?;
        let metadata = fs::metadata(&target)?;
        if !metadata.is_file() {
            return Err(ExecutionError::Invalid(
                "read path is not a regular file".into(),
            ));
        }
        let file = fs::File::open(&target)?;
        let mut buffer = Vec::new();
        file.take((MAX_WORKSPACE_READ_BYTES + 1) as u64)
            .read_to_end(&mut buffer)?;
        let truncated = buffer.len() > MAX_WORKSPACE_READ_BYTES;
        buffer.truncate(MAX_WORKSPACE_READ_BYTES);
        if buffer.contains(&0) {
            return Err(ExecutionError::Invalid(
                "read target is binary, not UTF-8 text".into(),
            ));
        }
        let content = String::from_utf8_lossy(&buffer).into_owned();
        Ok(ReadFileResult {
            path: input.path.clone(),
            bytes: content.len(),
            content,
            truncated,
        })
    }

    pub async fn list_dir(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &ListDirRequest,
    ) -> Result<ListDirResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.path,
            &input.allowed_paths,
            &input.excluded_paths,
            true,
        )?;
        let _write = self.lock.lock().await;
        let record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let target = if input.path == "." {
            root.clone()
        } else {
            workspace_existing_directory(&root, &input.path)?
        };
        let mut raw = Vec::new();
        for entry in fs::read_dir(&target)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.is_empty() || name == "." || name == ".." {
                continue;
            }
            let absolute = entry.path();
            let relative = absolute
                .strip_prefix(&root)
                .map_err(|_| ExecutionError::Invalid("path escapes the workspace".into()))?
                .to_string_lossy()
                .replace('\\', "/");
            if !scope_allows_relative(&relative, &input.allowed_paths, &input.excluded_paths) {
                continue;
            }
            let metadata = fs::symlink_metadata(&absolute)?;
            let kind = if metadata.file_type().is_symlink() {
                "symlink"
            } else if metadata.is_dir() {
                "directory"
            } else if metadata.is_file() {
                "file"
            } else {
                "other"
            };
            raw.push(ListDirEntry {
                name,
                kind: kind.into(),
            });
        }
        raw.sort_by(|left, right| left.name.cmp(&right.name));
        let truncated = raw.len() > MAX_LIST_ENTRIES;
        raw.truncate(MAX_LIST_ENTRIES);
        Ok(ListDirResult {
            path: input.path.clone(),
            entries: raw,
            truncated,
        })
    }

    pub async fn grep(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &GrepRequest,
    ) -> Result<GrepResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.path,
            &input.allowed_paths,
            &input.excluded_paths,
            true,
        )?;
        let query = input.query.trim();
        if query.is_empty() || query.len() > 200 {
            return Err(ExecutionError::Invalid(
                "grep query must be between 1 and 200 bytes".into(),
            ));
        }
        let _write = self.lock.lock().await;
        let record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let target = if input.path == "." {
            root.clone()
        } else {
            workspace_existing(&root, &input.path)?
        };
        let metadata = fs::symlink_metadata(&target)?;
        let mut files = Vec::new();
        if metadata.is_file() {
            files.push(target);
        } else if metadata.is_dir() {
            let mut stack = vec![target];
            while let Some(directory) = stack.pop() {
                if files.len() >= MAX_GREP_FILES {
                    break;
                }
                let mut entries = fs::read_dir(&directory)?
                    .filter_map(Result::ok)
                    .collect::<Vec<_>>();
                entries.sort_by_key(|entry| entry.file_name());
                for entry in entries.into_iter().rev() {
                    let absolute = entry.path();
                    let relative = absolute
                        .strip_prefix(&root)
                        .map_err(|_| ExecutionError::Invalid("path escapes the workspace".into()))?
                        .to_string_lossy()
                        .replace('\\', "/");
                    if !scope_allows_relative(
                        &relative,
                        &input.allowed_paths,
                        &input.excluded_paths,
                    ) {
                        continue;
                    }
                    let metadata = match fs::symlink_metadata(&absolute) {
                        Ok(metadata) => metadata,
                        Err(_) => continue,
                    };
                    if metadata.file_type().is_symlink() {
                        continue;
                    }
                    if metadata.is_dir() {
                        stack.push(absolute);
                    } else if metadata.is_file() {
                        files.push(absolute);
                    }
                }
            }
        } else {
            return Err(ExecutionError::Invalid(
                "grep path is not a regular file or directory".into(),
            ));
        }
        files.sort();
        let mut matches = Vec::new();
        let mut truncated = files.len() > MAX_GREP_FILES;
        files.truncate(MAX_GREP_FILES);
        let mut files_scanned = 0usize;
        let mut total_bytes = 0usize;
        'outer: for file in files {
            if files_scanned >= MAX_GREP_FILES || total_bytes >= MAX_GREP_TOTAL_BYTES {
                truncated = true;
                break;
            }
            let metadata = match fs::metadata(&file) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.len() > MAX_WORKSPACE_FILE_BYTES as u64 {
                continue;
            }
            let mut bytes = Vec::new();
            if fs::File::open(&file)
                .and_then(|file| {
                    file.take((MAX_WORKSPACE_FILE_BYTES + 1) as u64)
                        .read_to_end(&mut bytes)
                })
                .is_err()
            {
                continue;
            }
            if bytes.len() > MAX_WORKSPACE_FILE_BYTES
                || bytes.contains(&0)
                || total_bytes.saturating_add(bytes.len()) > MAX_GREP_TOTAL_BYTES
            {
                continue;
            }
            total_bytes = total_bytes.saturating_add(bytes.len());
            files_scanned = files_scanned.saturating_add(1);
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let relative = file
                .strip_prefix(&root)
                .map_err(|_| ExecutionError::Invalid("path escapes the workspace".into()))?
                .to_string_lossy()
                .replace('\\', "/");
            for (line_index, line) in text.lines().enumerate() {
                if let Some(column) = line.find(query) {
                    matches.push(GrepMatch {
                        path: relative.clone(),
                        line: line_index + 1,
                        column: char_column(line, column),
                        text: line.chars().take(MAX_GREP_LINE_CHARS).collect(),
                    });
                    if matches.len() >= MAX_GREP_MATCHES {
                        truncated = true;
                        break 'outer;
                    }
                }
            }
        }
        Ok(GrepResult {
            query: query.to_owned(),
            matches,
            truncated,
            files_scanned,
        })
    }

    pub async fn patch_file(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &PatchFileRequest,
    ) -> Result<PatchFileResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.path,
            &input.allowed_paths,
            &input.excluded_paths,
            false,
        )?;
        if input.edits.is_empty() || input.edits.len() > crate::tool_registry::MAX_PATCH_EDITS {
            return Err(ExecutionError::Invalid(
                "patch requires 1..=64 exact-match edits".into(),
            ));
        }
        for edit in &input.edits {
            if edit.old_text.is_empty()
                || edit.old_text.len() > MAX_WORKSPACE_FILE_BYTES
                || edit.new_text.len() > MAX_WORKSPACE_FILE_BYTES
            {
                return Err(ExecutionError::Invalid(
                    "patch edit text is empty or exceeds the bound".into(),
                ));
            }
        }
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let target = workspace_existing_file(&root, &input.path)?;
        let bytes = fs::read(&target)?;
        if bytes.len() > MAX_WORKSPACE_FILE_BYTES {
            return Err(ExecutionError::Invalid(
                "patch target exceeds the per-file bound".into(),
            ));
        }
        if bytes.contains(&0) {
            return Err(ExecutionError::Invalid(
                "patch target is binary, not UTF-8 text".into(),
            ));
        }
        let mut content = String::from_utf8(bytes)
            .map_err(|_| ExecutionError::Invalid("patch target is not valid UTF-8".into()))?;
        let mut ranges = Vec::with_capacity(input.edits.len());
        for edit in &input.edits {
            let matches = content
                .match_indices(&edit.old_text)
                .map(|(start, matched)| (start, start + matched.len()))
                .collect::<Vec<_>>();
            if matches.is_empty() {
                return Err(ExecutionError::Invalid(
                    "patch hunk did not match the file content".into(),
                ));
            }
            if matches.len() > 1 {
                return Err(ExecutionError::Invalid(format!(
                    "patch hunk is ambiguous ({} matches)",
                    matches.len()
                )));
            }
            ranges.push((matches[0].0, matches[0].1, edit));
        }
        ranges.sort_by_key(|(start, _, _)| *start);
        for pair in ranges.windows(2) {
            if pair[1].0 < pair[0].1 {
                return Err(ExecutionError::Invalid("patch hunks overlap".into()));
            }
        }
        for (start, end, edit) in ranges.into_iter().rev() {
            content.replace_range(start..end, &edit.new_text);
        }
        if content.len() > MAX_WORKSPACE_FILE_BYTES {
            return Err(ExecutionError::Invalid(
                "patched file exceeds the per-file bound".into(),
            ));
        }
        write_workspace_file(&root, &target, &content)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(PatchFileResult {
            path: input.path.clone(),
            bytes_written: content.len(),
            content_sha256: crate::hashing::sha256_hex(&content),
        })
    }

    pub async fn delete_file(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &DeleteFileRequest,
    ) -> Result<DeleteFileResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.path,
            &input.allowed_paths,
            &input.excluded_paths,
            false,
        )?;
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let target = workspace_existing_file(&root, &input.path)?;
        fs::remove_file(&target)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(DeleteFileResult {
            path: input.path.clone(),
        })
    }

    pub async fn rename_file(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &RenameFileRequest,
    ) -> Result<RenameFileResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_scope_path(
            &input.from,
            &input.allowed_paths,
            &input.excluded_paths,
            false,
        )?;
        validate_scope_path(
            &input.to,
            &input.allowed_paths,
            &input.excluded_paths,
            false,
        )?;
        if input.from == input.to {
            return Err(ExecutionError::Invalid(
                "rename source and destination are identical".into(),
            ));
        }
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let root = workspace
            .path()
            .canonicalize()
            .map_err(ExecutionError::Io)?;
        let source = workspace_existing_file(&root, &input.from)?;
        let destination = root.join(&input.to);
        let parent = destination
            .parent()
            .ok_or_else(|| ExecutionError::Invalid("rename destination has no parent".into()))?;
        ensure_no_symlink_components(&root, parent)?;
        fs::create_dir_all(parent)?;
        ensure_no_symlink_components(&root, parent)?;
        let canonical_parent = parent.canonicalize()?;
        if !canonical_parent.starts_with(&root) {
            return Err(ExecutionError::Invalid(
                "rename destination escapes the workspace".into(),
            ));
        }
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(ExecutionError::Invalid(
                "rename destination already exists".into(),
            ));
        }
        let content_sha256 = workspace_file_sha256(&source)?;
        fs::rename(&source, &destination)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(RenameFileResult {
            from: input.from.clone(),
            to: input.to.clone(),
            content_sha256,
        })
    }

    /// Register one in-flight environment check and return its finalization
    /// lease. A second check for the same workspace conflicts instead of
    /// replacing the volume another builder check is currently reading.
    pub async fn begin_environment_check(
        &self,
        workspace_id: &str,
        generation: i64,
        volume: &str,
        check_token: &str,
    ) -> Result<EnvironmentCheckLease, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        let _write = self.lock.lock().await;
        self.find_by_id_fenced(workspace_id, generation)?;
        validate_volume_name(volume)?;
        if !crate::runtime_broker::is_valid_check_token(check_token) {
            return Err(ExecutionError::Invalid(
                "environment check token is invalid".into(),
            ));
        }
        if self.check_generation_cancelled(workspace_id, generation) {
            return Err(ExecutionError::Conflict);
        }
        let existing = self
            .active_checks
            .lock()
            .unwrap()
            .get(workspace_id)
            .cloned();
        if let Some(existing) = existing {
            if !existing.is_orphaned() {
                return Err(ExecutionError::Conflict);
            }
            // The owning task is gone, so this registration can never be
            // finalized by a handler. Release it only after the backend that
            // owns the check confirms there is no live container; otherwise the
            // registration stays and the retry remains fail-closed.
            if self.cancel_environment_check(&existing).await.is_err() {
                return Err(ExecutionError::Conflict);
            }
        }
        let mut checks = self.active_checks.lock().unwrap();
        if checks.contains_key(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        let lease = EnvironmentCheckLease {
            workspace_id: workspace_id.to_owned(),
            generation,
            volume: volume.to_owned(),
            token: check_token.to_owned(),
            orphaned: Arc::new(AtomicBool::new(false)),
            cancellation: Arc::new(AtomicU8::new(CHECK_CANCEL_NONE)),
        };
        checks.insert(workspace_id.to_owned(), lease.clone());
        Ok(lease)
    }

    /// Finalize the check that `lease` identifies. Returns true when that exact
    /// check was cancelled.
    ///
    /// A cancellation is only honoured once the backend that owns the check has
    /// confirmed termination. If cancellation was requested but never confirmed,
    /// the registration is kept fail-closed and marked orphaned so a later
    /// allocation or same-generation registration can retry the same
    /// authority-backed cancellation. A stale lease cannot release a newer
    /// registration for the same workspace.
    pub fn end_environment_check(&self, lease: &EnvironmentCheckLease) -> bool {
        if lease.cancellation_requested() && !lease.cancellation_confirmed() {
            lease.mark_orphaned();
            return true;
        }
        self.remove_check_registration(lease);
        lease.cancellation_requested()
    }

    fn remove_check_registration(&self, lease: &EnvironmentCheckLease) -> bool {
        let mut checks = self.active_checks.lock().unwrap();
        match checks.get(lease.workspace_id()) {
            Some(current) if current.token() == lease.token() => {
                checks.remove(lease.workspace_id());
                true
            }
            _ => false,
        }
    }

    fn check_generation_cancelled(&self, workspace_id: &str, generation: i64) -> bool {
        self.check_revocations
            .lock()
            .unwrap()
            .get(workspace_id)
            .is_some_and(|revoked| *revoked == generation)
    }

    /// Cancel one environment check through the backend that owns its container
    /// and release the registration only after that backend reports the check
    /// as gone. Any error leaves the registration in place, so allocation keeps
    /// returning the typed conflict instead of taking over a volume that may
    /// still be in use.
    pub async fn cancel_environment_check(
        &self,
        lease: &EnvironmentCheckLease,
    ) -> Result<(), ExecutionError> {
        validate_workspace_id(lease.workspace_id())?;
        validate_volume_name(lease.volume())?;
        lease.mark_cancel_requested();
        self.backend
            .cancel_environment_check(lease.volume(), lease.token())
            .await?;
        lease.mark_cancel_confirmed();
        self.remove_check_registration(lease);
        Ok(())
    }

    /// Replace a workspace volume with an exact snapshot. `podman volume
    /// import` merges into an existing volume and leaves files that are absent
    /// from the archive, so staging must remove and recreate the volume before
    /// importing. The backend `create_volume` re-applies the owner/workspace
    /// labels; the manager lock serializes this with allocation and runs.
    async fn replace_workspace_volume(
        &self,
        workspace_id: &str,
        volume: &str,
        bytes: &[u8],
    ) -> Result<(), ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_volume_name(volume)?;
        self.backend.remove_volume(volume).await?;
        self.backend.create_volume(volume, workspace_id).await?;
        self.backend.import_volume(volume, bytes).await
    }

    /// Materialize the exact current host worktree into the workspace volume
    /// before a Supervisor-proxied frozen environment check.
    ///
    /// Allocation creates an empty volume and only `run_tool` or
    /// `acquire_dependencies` refresh it. A frozen check may be the first
    /// operation on an Attempt (or may follow `write_files`), so reusing the
    /// volume without staging would run the check against stale or empty
    /// content. The snapshot excludes `.git`, matching the archive contract.
    pub async fn stage_workspace_for_check(
        &self,
        workspace_id: &str,
        generation: i64,
        check: Option<&EnvironmentCheckLease>,
    ) -> Result<(), ExecutionError> {
        validate_workspace_id(workspace_id)?;
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if check.is_some_and(|lease| lease.cancellation_requested())
            || self.check_generation_cancelled(workspace_id, generation)
        {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let snapshot = tokio::task::spawn_blocking({
            let path = workspace.path().to_owned();
            move || workspace_archive::snapshot(&path)
        })
        .await
        .map_err(|error| ExecutionError::Invalid(format!("snapshot task: {error}")))??;
        self.replace_workspace_volume(&record.workspace_id, &record.volume, &snapshot.bytes)
            .await?;
        if check.is_some_and(|lease| lease.cancellation_requested())
            || self.check_generation_cancelled(workspace_id, generation)
        {
            return Err(ExecutionError::Conflict);
        }
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(())
    }

    pub async fn run_tool(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &ToolRunRequest,
    ) -> Result<ExecutionResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        if input.timeout_secs == 0
            || Duration::from_secs(input.timeout_secs) > MAX_EXECUTION_RUNTIME
        {
            return Err(ExecutionError::Invalid(
                "tool timeout is outside the configured bound".into(),
            ));
        }
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let snapshot = tokio::task::spawn_blocking({
            let path = workspace.path().to_owned();
            move || workspace_archive::snapshot(&path)
        })
        .await
        .map_err(|error| ExecutionError::Invalid(format!("snapshot task: {error}")))??;
        self.replace_workspace_volume(&record.workspace_id, &record.volume, &snapshot.bytes)
            .await?;
        let container = format!("{CONTAINER_PREFIX}{}", Uuid::new_v4());
        record.status = WorkspaceStatus::Running;
        record.container = Some(container.clone());
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        self.active
            .lock()
            .unwrap()
            .insert(workspace_id.to_owned(), container.clone());
        let result = self
            .backend
            .run(
                &record.volume,
                &container,
                &input.image,
                &input.argv,
                Duration::from_secs(input.timeout_secs),
            )
            .await;
        self.active.lock().unwrap().remove(workspace_id);
        let exported = self.backend.export_volume(&record.volume).await;
        let _ = self.backend.remove_container(&container).await;
        // Keep the workspace transfer volume alive for subsequent checks and
        // writes. Cleanup and reconciliation remove it when the workspace is
        // terminal; deleting it here made every check after the first one fail
        // at volume import.
        record.container = None;
        record.updated_at_ms = now_ms();
        let (result, exported) = match (result, exported) {
            (Ok(result), Ok(exported)) => (result, exported),
            (Err(error), _) | (_, Err(error)) => {
                // A provider check is not the candidate-producing execution
                // path. Keep the host worktree (and therefore the applied
                // writes) available after an infrastructure/command error so
                // the model can continue or finalize under independent review.
                record.status = WorkspaceStatus::Allocated;
                record.error = Some(error.to_string());
                let _ = self.write_record(&record);
                return Err(error);
            }
        };
        let staging = self
            .workspace_root
            .join(format!("stage-{}", Uuid::new_v4()));
        let extracted = tokio::task::spawn_blocking({
            let bytes = exported;
            let staging = staging.clone();
            move || workspace_archive::extract(&bytes, &staging)
        })
        .await
        .map_err(|error| ExecutionError::Invalid(format!("extract task: {error}")))?;
        if let Err(error) = extracted {
            record.status = WorkspaceStatus::Allocated;
            record.error = Some(error.to_string());
            let _ = self.write_record(&record);
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Archive(error));
        }
        if let Err(error) = workspace
            .verify_identity((record.worktree_device, record.worktree_inode))
            .and_then(|()| workspace.replace_contents(&staging))
            .and_then(|()| {
                workspace.verify_identity((record.worktree_device, record.worktree_inode))
            })
        {
            record.status = WorkspaceStatus::Allocated;
            record.error = Some(error.to_string());
            let _ = self.write_record(&record);
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Workspace(error));
        }
        record.status = WorkspaceStatus::Allocated;
        record.error = if result.exit_code == Some(0) {
            None
        } else {
            Some(format!("tool exited with {:?}", result.exit_code))
        };
        self.write_record(&record)?;
        Ok(ExecutionResult {
            exit_code: result.exit_code,
            stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
            stdout_truncated: result.stdout_truncated,
            stderr_truncated: result.stderr_truncated,
            candidate: None,
            snapshot_sha256: snapshot.sha256,
            workspace: record.handle(),
            confinement: confinement(&input.image),
        })
    }

    /// Acquire dependencies for an allocated workspace through the trusted
    /// backend. The host worktree and the workspace volume are reconciled in
    /// both directions so the vendor tree and evidence survive the next check
    /// snapshot. The broker remains the only network-enabled step; the check
    /// container stays offline.
    ///
    /// A per-workspace lock serializes acquisition for one workspace while the
    /// global state lock is held only for short record transitions. The record
    /// state is revalidated after every external call, so a concurrent
    /// cancellation or reconciliation cannot publish a stale result.
    pub async fn acquire_dependencies(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &crate::dependency_service::DependencyAcquireRequest,
    ) -> Result<crate::dependency_service::DependencyAcquireReceipt, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        crate::dependency_service::validate_request_shape(input)
            .map_err(ExecutionError::Invalid)?;
        let operation_lock = {
            let mut locks = self.operation_locks.lock().unwrap();
            locks
                .entry(workspace_id.to_owned())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        let _operation = operation_lock.lock().await;
        let container = format!("{DEPENDENCY_CONTAINER_PREFIX}{}", Uuid::new_v4());
        let (workspace, volume) = {
            let _write = self.lock.lock().await;
            let mut record = self.find_by_id_fenced(workspace_id, generation)?;
            if self.cancelled.lock().unwrap().remove(workspace_id) {
                return Err(ExecutionError::Conflict);
            }
            if record.status != WorkspaceStatus::Allocated {
                return Err(ExecutionError::Conflict);
            }
            let workspace = self.open_existing(&record)?;
            workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
            record.status = WorkspaceStatus::Running;
            record.container = Some(container.clone());
            record.updated_at_ms = now_ms();
            self.write_record(&record)?;
            (workspace, record.volume)
        };
        self.active
            .lock()
            .unwrap()
            .insert(workspace_id.to_owned(), container.clone());
        let result: Result<
            (crate::dependency_service::DependencyAcquireReceipt, Vec<u8>),
            ExecutionError,
        > = async {
            let snapshot = tokio::task::spawn_blocking({
                let path = workspace.path().to_owned();
                move || workspace_archive::snapshot(&path)
            })
            .await
            .map_err(|error| ExecutionError::Invalid(format!("snapshot task: {error}")))??;
            self.replace_workspace_volume(workspace_id, &volume, &snapshot.bytes)
                .await?;
            let receipt = self
                .backend
                .acquire_dependencies(&volume, &container, input)
                .await?;
            let exported = self.backend.export_volume(&volume).await?;
            Ok((receipt, exported))
        }
        .await;
        self.active.lock().unwrap().remove(workspace_id);
        let _ = self.backend.remove_container(&container).await;
        let cancelled = {
            let _write = self.lock.lock().await;
            self.find_by_id_fenced(workspace_id, generation)?;
            self.cancelled.lock().unwrap().remove(workspace_id)
        };
        if cancelled {
            self.fail_dependency_acquisition(
                workspace_id,
                &container,
                "dependency acquisition was cancelled",
            )
            .await;
            return Err(ExecutionError::Conflict);
        }
        let (receipt, exported) = match result {
            Ok(value) => value,
            Err(error) => {
                self.fail_dependency_acquisition(workspace_id, &container, &error.to_string())
                    .await;
                return Err(error);
            }
        };
        {
            let _write = self.lock.lock().await;
            let record = self.find_by_id_unfenced(workspace_id)?;
            if record.status != WorkspaceStatus::Running
                || record.container.as_deref() != Some(container.as_str())
            {
                return Err(ExecutionError::Conflict);
            }
        }
        let staging = self
            .workspace_root
            .join(format!("stage-{}", Uuid::new_v4()));
        let extracted = tokio::task::spawn_blocking({
            let bytes = exported;
            let staging = staging.clone();
            move || workspace_archive::extract(&bytes, &staging)
        })
        .await
        .map_err(|error| ExecutionError::Invalid(format!("extract task: {error}")))?;
        if let Err(error) = extracted {
            self.fail_dependency_acquisition(workspace_id, &container, &error.to_string())
                .await;
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Archive(error));
        }
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Running
            || record.container.as_deref() != Some(container.as_str())
        {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        if let Err(error) = workspace
            .verify_identity((record.worktree_device, record.worktree_inode))
            .and_then(|()| workspace.replace_contents(&staging))
            .and_then(|()| {
                workspace.verify_identity((record.worktree_device, record.worktree_inode))
            })
        {
            record.status = WorkspaceStatus::Allocated;
            record.container = None;
            record.error = Some(error.to_string());
            record.updated_at_ms = now_ms();
            let _ = self.write_record(&record);
            let _ = std::fs::remove_dir_all(&staging);
            return Err(ExecutionError::Workspace(error));
        }
        record.status = WorkspaceStatus::Allocated;
        record.container = None;
        record.error = None;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        Ok(receipt)
    }

    async fn fail_dependency_acquisition(&self, workspace_id: &str, container: &str, error: &str) {
        let _write = self.lock.lock().await;
        let Ok(mut record) = self.find_by_id_unfenced(workspace_id) else {
            return;
        };
        if record.status == WorkspaceStatus::Running
            && record.container.as_deref() == Some(container)
        {
            record.status = WorkspaceStatus::Allocated;
            record.container = None;
            record.error = Some(error.to_owned());
            record.updated_at_ms = now_ms();
            let _ = self.write_record(&record);
        }
    }

    /// Restore workspace paths outside the verified allowed scope after a
    /// validation command. Core remains the candidate-scope authority; this
    /// prevents incidental build artifacts from becoming candidate edits.
    pub async fn discard_outside_scope(
        &self,
        workspace_id: &str,
        generation: i64,
        allowed_paths: &[String],
    ) -> Result<usize, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        let _write = self.lock.lock().await;
        let record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status != WorkspaceStatus::Allocated {
            return Ok(0);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let discarded = workspace.discard_changes_outside(allowed_paths)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        Ok(discarded)
    }

    pub async fn finalize_workspace(
        &self,
        workspace_id: &str,
        generation: i64,
    ) -> Result<CandidateRevision, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status == WorkspaceStatus::Completed {
            return record.candidate.ok_or_else(|| {
                ExecutionError::Invalid("completed workspace has no candidate".into())
            });
        }
        if record.status != WorkspaceStatus::Allocated {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        let candidate =
            workspace.commit_all(&format!("factory provider attempt {}", record.attempt_id))?;
        record.status = WorkspaceStatus::Completed;
        record.candidate = Some(candidate.clone());
        record.error = None;
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        let _ = self.backend.remove_volume(&record.volume).await;
        Ok(candidate)
    }

    pub async fn apply_files(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &ApplyFilesRequest,
    ) -> Result<CandidateRevision, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        validate_files(&input.allowed_paths, &input.excluded_paths, &input.files)?;
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status == WorkspaceStatus::Completed {
            return record.candidate.ok_or_else(|| {
                ExecutionError::Invalid("completed workspace has no candidate".into())
            });
        }
        if record.status == WorkspaceStatus::Failed {
            return Err(ExecutionError::Conflict);
        }
        let workspace = self.open_existing(&record)?;
        workspace.reset_to_base()?;
        let result = (|| -> Result<CandidateRevision, ExecutionError> {
            write_files_to_workspace(&workspace, &input.files)?;
            workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
            Ok(workspace.commit_all(&format!("factory provider attempt {}", record.attempt_id))?)
        })();
        record.updated_at_ms = now_ms();
        match result {
            Ok(candidate) => {
                record.status = WorkspaceStatus::Completed;
                record.candidate = Some(candidate.clone());
                record.error = None;
                self.write_record(&record)?;
                let _ = self.backend.remove_volume(&record.volume).await;
                Ok(candidate)
            }
            Err(error) => {
                record.status = WorkspaceStatus::Failed;
                record.error = Some(error.to_string());
                let _ = self.write_record(&record);
                Err(error)
            }
        }
    }

    pub async fn execute(
        &self,
        workspace_id: &str,
        generation: i64,
        input: &ExecuteWorkspace,
        max_runtime: Duration,
    ) -> Result<ExecutionResult, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        if input.timeout_secs == 0 || Duration::from_secs(input.timeout_secs) > max_runtime {
            return Err(ExecutionError::Invalid(
                "execution timeout is outside the configured bound".into(),
            ));
        }
        let _write = self.lock.lock().await;
        let mut record = self.find_by_id_fenced(workspace_id, generation)?;
        if self.cancelled.lock().unwrap().remove(workspace_id) {
            return Err(ExecutionError::Conflict);
        }
        if record.status == WorkspaceStatus::Completed {
            let candidate = record.candidate.clone().ok_or_else(|| {
                ExecutionError::Invalid("completed workspace has no candidate".into())
            })?;
            return Ok(ExecutionResult {
                exit_code: Some(0),
                stdout: String::new(),
                stderr: String::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                candidate: Some(candidate),
                snapshot_sha256: record.snapshot_sha256.clone().unwrap_or_default(),
                workspace: record.handle(),
                confinement: confinement(&input.image),
            });
        }
        let mut workspace = self.open_existing(&record)?;
        workspace.reset_to_base()?;
        let snapshot = tokio::task::spawn_blocking({
            let path = workspace.path().to_owned();
            move || workspace_archive::snapshot(&path)
        })
        .await
        .map_err(|error| ExecutionError::Invalid(format!("snapshot task: {error}")))??;
        if let Err(error) = self
            .backend
            .import_volume(&record.volume, &snapshot.bytes)
            .await
        {
            record.status = WorkspaceStatus::Failed;
            record.error = Some(error.to_string());
            record.updated_at_ms = now_ms();
            let _ = self.write_record(&record);
            let _ = self.backend.remove_volume(&record.volume).await;
            return Err(error);
        }
        let container = format!("{CONTAINER_PREFIX}{}", Uuid::new_v4());
        record.status = WorkspaceStatus::Running;
        record.container = Some(container.clone());
        record.snapshot_sha256 = Some(snapshot.sha256.clone());
        record.updated_at_ms = now_ms();
        self.write_record(&record)?;
        self.active
            .lock()
            .unwrap()
            .insert(workspace_id.to_owned(), container.clone());
        let outcome = async {
            let result = self
                .backend
                .run(
                    &record.volume,
                    &container,
                    &input.image,
                    &input.argv,
                    Duration::from_secs(input.timeout_secs),
                )
                .await?;
            let exported = self.backend.export_volume(&record.volume).await?;
            let staging = self
                .workspace_root
                .join(format!("stage-{}", Uuid::new_v4()));
            tokio::task::spawn_blocking({
                let bytes = exported;
                let staging = staging.clone();
                move || workspace_archive::extract(&bytes, &staging)
            })
            .await
            .map_err(|error| ExecutionError::Invalid(format!("extract task: {error}")))??;
            if result.exit_code != Some(0) {
                let _ = fs::remove_dir_all(&staging);
                return Ok::<_, ExecutionError>((result, None));
            }
            workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
            workspace.replace_contents(&staging)?;
            workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
            let message = format!("factory attempt {}", record.attempt_id);
            let candidate = workspace.commit_all(&message)?;
            Ok((result, Some(candidate)))
        }
        .await;
        self.active.lock().unwrap().remove(workspace_id);
        record.container = None;
        record.updated_at_ms = now_ms();
        let outcome = match outcome {
            Ok((result, candidate)) => {
                if let Some(candidate) = &candidate {
                    record.status = WorkspaceStatus::Completed;
                    record.candidate = Some(candidate.clone());
                    record.error = None;
                } else {
                    record.status = WorkspaceStatus::Failed;
                    record.error = Some(format!("sandbox exited with {:?}", result.exit_code));
                }
                self.write_record(&record)?;
                self.backend.remove_volume(&record.volume).await?;
                let _ = workspace.cleanup();
                (result, candidate)
            }
            Err(error) => {
                record.status = WorkspaceStatus::Failed;
                record.error = Some(error.to_string());
                let _ = self.write_record(&record);
                let _ = self.backend.remove_container(&container).await;
                let _ = self.backend.remove_volume(&record.volume).await;
                if workspace
                    .verify_identity((record.worktree_device, record.worktree_inode))
                    .is_ok()
                {
                    let _ = workspace.cleanup();
                }
                return Err(error);
            }
        };
        Ok(ExecutionResult {
            exit_code: outcome.0.exit_code,
            stdout: String::from_utf8_lossy(&outcome.0.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&outcome.0.stderr).into_owned(),
            stdout_truncated: outcome.0.stdout_truncated,
            stderr_truncated: outcome.0.stderr_truncated,
            candidate: outcome.1,
            snapshot_sha256: snapshot.sha256,
            workspace: record.handle(),
            confinement: confinement(&input.image),
        })
    }

    pub async fn cancel_active(
        &self,
        workspace_id: &str,
        generation: i64,
    ) -> Result<bool, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        self.find_by_id_fenced(workspace_id, generation)?;
        // Record the revocation against this generation. A later generation is
        // unaffected, so a stale revocation can neither block a newer check nor
        // be cleared by a stale finalizer.
        self.check_revocations
            .lock()
            .unwrap()
            .insert(workspace_id.to_owned(), generation);
        let check = self
            .active_checks
            .lock()
            .unwrap()
            .get(workspace_id)
            .cloned();
        if let Some(check) = check {
            // Check cancellation is scoped to its unguessable token and may
            // release the registration only after the owning backend confirms
            // the check container is gone. It deliberately does not arm the
            // workspace-wide revocation marker used by execution cancellation:
            // that marker would otherwise leak into the next generation.
            self.cancel_environment_check(&check).await?;
            return Ok(true);
        }
        self.cancelled
            .lock()
            .unwrap()
            .insert(workspace_id.to_owned());
        let container = self.active.lock().unwrap().get(workspace_id).cloned();
        if let Some(container) = container {
            self.backend.remove_container(&container).await?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub async fn cleanup(&self, workspace_id: &str, generation: i64) -> Result<(), ExecutionError> {
        validate_workspace_id(workspace_id)?;
        let _write = self.lock.lock().await;
        let record = self.find_by_id_fenced(workspace_id, generation)?;
        // Teardown is only allowed once the backend that owns an outstanding
        // check confirms it is gone. An unconfirmed cancellation refuses the
        // cleanup instead of deleting a volume that may still be in use.
        let check = self
            .active_checks
            .lock()
            .unwrap()
            .get(workspace_id)
            .cloned();
        if let Some(check) = check {
            self.cancel_environment_check(&check)
                .await
                .map_err(|_| ExecutionError::Conflict)?;
        }
        self.cancelled.lock().unwrap().remove(workspace_id);
        // The workspace is gone, so its revocation bookkeeping goes with it.
        self.check_revocations.lock().unwrap().remove(workspace_id);
        if let Some(container) = &record.container {
            self.backend.remove_container(container).await?;
        }
        self.backend.remove_volume(&record.volume).await?;
        if let Ok(mut workspace) = self.open_existing(&record) {
            let _ = workspace.cleanup();
        }
        self.remove_record(&record.attempt_id)?;
        Ok(())
    }

    /// Idempotent restart reconciliation.
    ///
    /// The manager lock serializes this pass with allocation, execution and
    /// cleanup, so an in-process active execution cannot have its volume or
    /// container removed underneath it. Across a Supervisor restart no
    /// execution is live; durable `Running` records are failed closed. After
    /// the durable records are reconciled, the read-only managed inventory is
    /// swept: only resources labelled with this backend's owner and absent from
    /// every durable record are removed. Foreign, unlabelled and provider
    /// resources are preserved.
    pub async fn reconcile(&self) -> Result<ReconcileReport, ExecutionError> {
        let _write = self.lock.lock().await;
        let mut report = ReconcileReport::default();
        let mut referenced_volumes = BTreeSet::new();
        let mut referenced_containers = BTreeSet::new();
        for mut record in self.records()? {
            match record.status {
                WorkspaceStatus::Running => {
                    // The process that owned this execution is gone. Remove the
                    // external resources, then record the failure so an
                    // idempotent re-allocation can recover the worktree. If a
                    // container cannot be removed, retain its exact reference so
                    // recovery stays fail-closed instead of assuming it is dead.
                    let mut container_removed = true;
                    if let Some(container) = &record.container
                        && self.backend.remove_container(container).await.is_err()
                    {
                        report.cleanup_failures = report.cleanup_failures.saturating_add(1);
                        container_removed = false;
                    }
                    if let Some(container) = &record.container {
                        referenced_containers.insert(container.clone());
                    }
                    if self.backend.remove_volume(&record.volume).await.is_err() {
                        report.cleanup_failures = report.cleanup_failures.saturating_add(1);
                    } else {
                        referenced_volumes.insert(record.volume.clone());
                    }
                    record.status = WorkspaceStatus::Failed;
                    record.error = Some("Supervisor restarted during execution".into());
                    if container_removed {
                        record.container = None;
                    }
                    record.updated_at_ms = now_ms();
                    self.write_record(&record)?;
                    report.recovered_running = report.recovered_running.saturating_add(1);
                }
                WorkspaceStatus::Failed => {
                    // A failed record is removable only after its external
                    // container and volume are confirmed gone. A failed removal
                    // keeps the record and its exact references for the next
                    // pass; recovery will reject it while the container is live.
                    if let Some(container) = &record.container
                        && self.backend.remove_container(container).await.is_err()
                    {
                        report.cleanup_failures = report.cleanup_failures.saturating_add(1);
                        referenced_containers.insert(container.clone());
                        referenced_volumes.insert(record.volume.clone());
                        continue;
                    }
                    if self.backend.remove_volume(&record.volume).await.is_err() {
                        report.cleanup_failures = report.cleanup_failures.saturating_add(1);
                        referenced_volumes.insert(record.volume.clone());
                        continue;
                    }
                    if let Ok(mut workspace) = self.open_existing(&record) {
                        let _ = workspace.cleanup();
                    }
                    self.remove_record(&record.attempt_id)?;
                    report.removed_records = report.removed_records.saturating_add(1);
                }
                WorkspaceStatus::Completed => {
                    // The candidate commit is durable in Git; the transfer
                    // volume is disposable. Keep the record for idempotent
                    // reopen.
                    if self.backend.remove_volume(&record.volume).await.is_err() {
                        report.cleanup_failures = report.cleanup_failures.saturating_add(1);
                    }
                }
                WorkspaceStatus::Allocated => {
                    // A stale record with a missing volume is repaired here.
                    // An existing volume is re-imported before the next run.
                    self.backend
                        .create_volume(&record.volume, &record.workspace_id)
                        .await?;
                    referenced_volumes.insert(record.volume);
                    if let Some(container) = record.container {
                        referenced_containers.insert(container);
                    }
                }
            }
        }
        // Defense in depth: never delete a container this process still tracks
        // as active, even if a future state transition were to leave a gap.
        referenced_containers.extend(self.active.lock().unwrap().values().cloned());
        self.sweep_orphans(&mut report, &referenced_volumes, &referenced_containers)
            .await;
        Ok(report)
    }

    async fn sweep_orphans(
        &self,
        report: &mut ReconcileReport,
        referenced_volumes: &BTreeSet<String>,
        referenced_containers: &BTreeSet<String>,
    ) {
        let inventory = match self.backend.list_managed().await {
            Ok(Some(inventory)) => inventory,
            Ok(None) => return,
            Err(error) => {
                report.sweep_supported = true;
                report.sweep_error = Some(error.to_string());
                return;
            }
        };
        report.sweep_supported = true;
        let owner = self.backend.owner();
        let owner_label = owner.as_str();
        for container in &inventory.containers {
            if container.owner.as_deref() != Some(owner_label)
                || !runtime_broker::is_valid_exec_container_name(&container.name)
                || referenced_containers.contains(&container.name)
            {
                report.preserved_managed = report.preserved_managed.saturating_add(1);
                continue;
            }
            match self.backend.remove_container(&container.name).await {
                Ok(()) => {
                    report.removed_orphan_containers =
                        report.removed_orphan_containers.saturating_add(1);
                }
                Err(_) => report.cleanup_failures = report.cleanup_failures.saturating_add(1),
            }
        }
        for volume in &inventory.volumes {
            if volume.owner.as_deref() != Some(owner_label)
                || !runtime_broker::is_valid_volume_name(&volume.name)
                || referenced_volumes.contains(&volume.name)
            {
                report.preserved_managed = report.preserved_managed.saturating_add(1);
                continue;
            }
            match self.backend.remove_volume(&volume.name).await {
                Ok(()) => {
                    report.removed_orphan_volumes = report.removed_orphan_volumes.saturating_add(1);
                }
                Err(_) => report.cleanup_failures = report.cleanup_failures.saturating_add(1),
            }
        }
    }

    pub fn status(&self, workspace_id: &str) -> Result<WorkspaceHandle, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        self.find_by_id_unfenced(workspace_id)
            .map(|record| record.handle())
    }

    /// Narrow accessor for the trusted Supervisor only: resolve the exact
    /// broker-managed volume that belongs to an authorized workspace record.
    /// The volume name is never accepted from an HTTP client.
    pub fn workspace_volume(&self, workspace_id: &str) -> Result<String, ExecutionError> {
        validate_workspace_id(workspace_id)?;
        self.find_by_id_unfenced(workspace_id)
            .map(|record| record.volume)
    }

    fn authorize_repository(&self, value: &str) -> Result<PathBuf, ExecutionError> {
        let path = Path::new(value);
        if !path.is_absolute() {
            return Err(ExecutionError::Invalid(
                "repository must be an absolute path".into(),
            ));
        }
        let canonical = path.canonicalize()?;
        if !self
            .project_roots
            .iter()
            .any(|root| canonical.starts_with(root))
        {
            return Err(ExecutionError::Invalid(
                "repository is outside the configured project roots".into(),
            ));
        }
        Ok(canonical)
    }

    fn open_existing(
        &self,
        record: &WorkspaceRecord,
    ) -> Result<crate::workspace::AttemptWorkspace, ExecutionError> {
        let path = Path::new(&record.worktree);
        if path.parent() != Some(self.workspace_root.as_path()) {
            return Err(ExecutionError::Invalid(
                "stored worktree is outside the workspace root".into(),
            ));
        }
        let workspace = crate::workspace::AttemptWorkspace::open(
            Path::new(&record.repository),
            path.to_path_buf(),
            record.attempt_id.clone(),
            record.base_commit.clone(),
        )?;
        workspace.verify_identity((record.worktree_device, record.worktree_inode))?;
        Ok(workspace)
    }

    fn state_path(&self, attempt_id: &str) -> Result<PathBuf, ExecutionError> {
        validate_attempt_id(attempt_id)?;
        Ok(self
            .state_root
            .join(format!("{STATE_PREFIX}{attempt_id}.json")))
    }

    fn load_record(&self, attempt_id: &str) -> Result<Option<WorkspaceRecord>, ExecutionError> {
        let path = self.state_path(attempt_id)?;
        match fs::read(&path) {
            Ok(bytes) => {
                let record: WorkspaceRecord = serde_json::from_slice(&bytes)
                    .map_err(|error| ExecutionError::Invalid(format!("state JSON: {error}")))?;
                validate_record(&record)?;
                Ok(Some(record))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn find_by_id_fenced(
        &self,
        workspace_id: &str,
        generation: i64,
    ) -> Result<WorkspaceRecord, ExecutionError> {
        let record = self.find_by_id_unfenced(workspace_id)?;
        if record.generation != generation {
            return Err(ExecutionError::Conflict);
        }
        Ok(record)
    }

    fn find_by_id_unfenced(&self, workspace_id: &str) -> Result<WorkspaceRecord, ExecutionError> {
        for record in self.records()? {
            if record.workspace_id == workspace_id {
                return Ok(record);
            }
        }
        Err(ExecutionError::NotFound)
    }

    fn records(&self) -> Result<Vec<WorkspaceRecord>, ExecutionError> {
        let mut records = Vec::new();
        for entry in fs::read_dir(&self.state_root)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return Err(ExecutionError::Invalid("non-UTF-8 state filename".into()));
            };
            if name.starts_with('.') || !name.starts_with(STATE_PREFIX) {
                continue;
            }
            if records.len() >= MAX_STATE_RECORDS {
                return Err(ExecutionError::Invalid(
                    "too many durable workspace records".into(),
                ));
            }
            let bytes = fs::read(entry.path())?;
            let record: WorkspaceRecord = serde_json::from_slice(&bytes)
                .map_err(|error| ExecutionError::Invalid(format!("state JSON: {error}")))?;
            validate_record(&record)?;
            records.push(record);
        }
        Ok(records)
    }

    fn write_record(&self, record: &WorkspaceRecord) -> Result<(), ExecutionError> {
        validate_record(record)?;
        let path = self.state_path(&record.attempt_id)?;
        let pending = self.state_root.join(format!(".pending-{}", Uuid::new_v4()));
        let bytes = serde_json::to_vec(record)
            .map_err(|error| ExecutionError::Invalid(format!("state encoding: {error}")))?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&pending)?;
        use std::io::Write;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&pending, &path)?;
        let directory = fs::File::open(&self.state_root)?;
        directory.sync_all()?;
        Ok(())
    }

    fn remove_record(&self, attempt_id: &str) -> Result<(), ExecutionError> {
        let path = self.state_path(attempt_id)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

fn validate_scope_path(
    path: &str,
    allowed_paths: &[String],
    excluded_paths: &[String],
    allow_root: bool,
) -> Result<(), ExecutionError> {
    if allowed_paths.is_empty() {
        return Err(ExecutionError::Invalid(
            "workspace operation requires an explicit allowed-path scope".into(),
        ));
    }
    if crate::project_policy::validate_excluded_paths(excluded_paths).is_err() {
        return Err(ExecutionError::Invalid(
            "workspace excluded-path scope is invalid".into(),
        ));
    }
    if path == "." {
        if allow_root && allowed_paths.iter().any(|allowed| allowed == ".") {
            return Ok(());
        }
        return Err(ExecutionError::Invalid(
            "path is outside the allowed scope".into(),
        ));
    }
    if !crate::lead::is_safe_relative_path(path) {
        return Err(ExecutionError::Invalid(
            "path is not a safe relative repository path".into(),
        ));
    }
    if !crate::workspace::path_covered(path, allowed_paths) {
        return Err(ExecutionError::Invalid(
            "path is outside the allowed scope".into(),
        ));
    }
    if !crate::project_policy::path_write_allowed(path, excluded_paths) {
        return Err(ExecutionError::Invalid(
            "path is excluded by the project policy".into(),
        ));
    }
    Ok(())
}

fn scope_allows_relative(path: &str, allowed_paths: &[String], excluded_paths: &[String]) -> bool {
    path != "."
        && crate::lead::is_safe_relative_path(path)
        && crate::workspace::path_covered(path, allowed_paths)
        && crate::project_policy::path_write_allowed(path, excluded_paths)
}

fn workspace_existing(root: &Path, path: &str) -> Result<PathBuf, ExecutionError> {
    if !crate::lead::is_safe_relative_path(path) {
        return Err(ExecutionError::Invalid(
            "path is not a safe relative repository path".into(),
        ));
    }
    let target = root.join(path);
    ensure_no_symlink_components(root, &target)?;
    let canonical = target.canonicalize().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ExecutionError::Invalid("path does not exist in the workspace".into())
        } else {
            ExecutionError::Io(error)
        }
    })?;
    if !canonical.starts_with(root) {
        return Err(ExecutionError::Invalid("path escapes the workspace".into()));
    }
    let metadata = fs::symlink_metadata(&canonical)?;
    if metadata.file_type().is_symlink() {
        return Err(ExecutionError::Invalid(
            "path contains a symlink component".into(),
        ));
    }
    Ok(canonical)
}

fn workspace_existing_file(root: &Path, path: &str) -> Result<PathBuf, ExecutionError> {
    let target = workspace_existing(root, path)?;
    let metadata = fs::symlink_metadata(&target)?;
    if !metadata.is_file() {
        return Err(ExecutionError::Invalid("path is not a regular file".into()));
    }
    Ok(target)
}

fn workspace_existing_directory(root: &Path, path: &str) -> Result<PathBuf, ExecutionError> {
    let target = workspace_existing(root, path)?;
    let metadata = fs::symlink_metadata(&target)?;
    if !metadata.is_dir() {
        return Err(ExecutionError::Invalid("path is not a directory".into()));
    }
    Ok(target)
}

fn write_workspace_file(root: &Path, target: &Path, content: &str) -> Result<(), ExecutionError> {
    if !target.starts_with(root) {
        return Err(ExecutionError::Invalid(
            "write target escapes the workspace".into(),
        ));
    }
    ensure_no_symlink_components(root, target)?;
    if let Ok(metadata) = fs::symlink_metadata(target)
        && (metadata.file_type().is_symlink() || !metadata.is_file())
    {
        return Err(ExecutionError::Invalid(
            "patch target is not a regular file".into(),
        ));
    }
    fs::write(target, content)?;
    Ok(())
}

fn workspace_file_sha256(path: &Path) -> Result<String, ExecutionError> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn char_column(line: &str, byte_index: usize) -> usize {
    line.get(..byte_index)
        .map(|prefix| prefix.chars().count() + 1)
        .unwrap_or(1)
}

fn validate_files(
    allowed_paths: &[String],
    excluded_paths: &[String],
    files: &[AppliedFile],
) -> Result<(), ExecutionError> {
    if allowed_paths.is_empty() {
        return Err(ExecutionError::Invalid(
            "provider files require an explicit allowed-path scope".into(),
        ));
    }
    if crate::project_policy::validate_excluded_paths(excluded_paths).is_err() {
        return Err(ExecutionError::Invalid(
            "provider excluded-path scope is invalid".into(),
        ));
    }
    if files.is_empty() || files.len() > 64 {
        return Err(ExecutionError::Invalid(
            "provider files require 1..=64 entries".into(),
        ));
    }
    let mut total = 0usize;
    for file in files {
        if !crate::workspace::is_safe_repository_path(&file.path)
            || !crate::workspace::path_covered(&file.path, allowed_paths)
            || !crate::project_policy::path_write_allowed(&file.path, excluded_paths)
        {
            return Err(ExecutionError::Invalid(format!(
                "provider file path {:?} is outside the allowed scope",
                file.path
            )));
        }
        if file.content.len() > 256 * 1024 {
            return Err(ExecutionError::Invalid(
                "provider file exceeds the per-file bound".into(),
            ));
        }
        total = total.saturating_add(file.content.len());
    }
    if total > 1024 * 1024 {
        return Err(ExecutionError::Invalid(
            "provider files exceed the total bound".into(),
        ));
    }
    Ok(())
}

fn write_files_to_workspace(
    workspace: &crate::workspace::AttemptWorkspace,
    files: &[AppliedFile],
) -> Result<(), ExecutionError> {
    for file in files {
        let target = workspace.path().join(&file.path);
        let parent = target
            .parent()
            .ok_or_else(|| ExecutionError::Invalid("file path has no parent".into()))?;
        ensure_no_symlink_components(workspace.path(), parent)?;
        std::fs::create_dir_all(parent)?;
        if let Ok(metadata) = std::fs::symlink_metadata(&target)
            && (metadata.file_type().is_symlink() || !metadata.is_file())
        {
            return Err(ExecutionError::Invalid(
                "provider target is not a regular file".into(),
            ));
        }
        std::fs::write(&target, &file.content)?;
    }
    Ok(())
}

fn ensure_no_symlink_components(root: &Path, path: &Path) -> Result<(), ExecutionError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| ExecutionError::Invalid("path escapes the workspace".into()))?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ExecutionError::Invalid(
                    "path contains a symlink component".into(),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(ExecutionError::Io(error)),
        }
    }
    Ok(())
}

fn confinement(image: &str) -> ConfinementEvidence {
    ConfinementEvidence {
        mount_kind: "NAMED_VOLUME".into(),
        host_workspace_mounted: false,
        network: "NONE".into(),
        read_only_root: true,
        capabilities_dropped: true,
        no_new_privileges: true,
        image: image.into(),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64)
}

fn prepare_private_directory(path: &Path) -> Result<PathBuf, ExecutionError> {
    if !path.is_absolute() {
        return Err(ExecutionError::Invalid(
            "Supervisor directories must be absolute".into(),
        ));
    }
    fs::create_dir_all(path)?;
    let canonical = path.canonicalize()?;
    let metadata = fs::symlink_metadata(&canonical)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(ExecutionError::Invalid(
            "Supervisor directory must be a real directory".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.uid() != effective_uid() {
            return Err(ExecutionError::Invalid(
                "Supervisor directory must be owned by this user".into(),
            ));
        }
        if metadata.mode() & 0o077 != 0 {
            fs::set_permissions(&canonical, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(canonical)
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

fn canonical_repository_root(path: &Path) -> Result<PathBuf, ExecutionError> {
    if !path.is_absolute() {
        return Err(ExecutionError::Invalid(
            "project roots must be absolute".into(),
        ));
    }
    let canonical = path.canonicalize()?;
    if !canonical.is_dir() {
        return Err(ExecutionError::Invalid(
            "project root is not a directory".into(),
        ));
    }
    Ok(canonical)
}

fn validate_attempt_id(value: &str) -> Result<(), ExecutionError> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(ExecutionError::Invalid(
            "attempt ID must contain only ASCII letters, digits, '-' or '_'".into(),
        ));
    }
    Ok(())
}

fn validate_workspace_id(value: &str) -> Result<(), ExecutionError> {
    Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| ExecutionError::Invalid("workspace ID must be a UUID".into()))
}

fn validate_volume_name(value: &str) -> Result<(), ExecutionError> {
    if runtime_broker::is_valid_volume_name(value) {
        Ok(())
    } else {
        Err(ExecutionError::Invalid(
            "workspace volume has an invalid name".into(),
        ))
    }
}

fn validate_container_name(value: &str) -> Result<(), ExecutionError> {
    if runtime_broker::is_valid_exec_container_name(value)
        || runtime_broker::is_valid_dependency_container_name(value)
    {
        Ok(())
    } else {
        Err(ExecutionError::Invalid(
            "sandbox container has an invalid name".into(),
        ))
    }
}

fn validate_record(record: &WorkspaceRecord) -> Result<(), ExecutionError> {
    if record.schema_version != STATE_SCHEMA_VERSION {
        return Err(ExecutionError::Invalid(
            "unsupported workspace state schema".into(),
        ));
    }
    validate_workspace_id(&record.workspace_id)?;
    validate_attempt_id(&record.attempt_id)?;
    validate_volume_name(&record.volume)?;
    if let Some(container) = &record.container {
        validate_container_name(container)?;
    }
    if record.worktree_device == 0 || record.worktree_inode == 0 {
        return Err(ExecutionError::Invalid(
            "stored worktree identity is invalid".into(),
        ));
    }
    if !record
        .base_commit
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit())
        || !matches!(record.base_commit.len(), 40 | 64)
    {
        return Err(ExecutionError::Invalid(
            "stored base commit is not a full object ID".into(),
        ));
    }
    Ok(())
}

async fn read_bounded<R: AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> Result<(Vec<u8>, bool), std::io::Error> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 8192];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        let remaining = limit.saturating_sub(output.len());
        if remaining == 0 {
            truncated = true;
            continue;
        }
        let take = remaining.min(read);
        output.extend_from_slice(&buffer[..take]);
        if take < read {
            truncated = true;
        }
    }
    Ok((output, truncated))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime_broker::ManagedResource;
    use std::{collections::HashMap, process::Command as StdCommand, sync::Mutex};

    static REAL_PODMAN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum InventoryMode {
        Supported,
        Unsupported,
        Failing,
    }

    struct LocalBackend {
        volumes: Mutex<HashMap<String, PathBuf>>,
        volume_meta: Mutex<HashMap<String, ManagedResource>>,
        containers: Mutex<HashMap<String, ManagedResource>>,
        root: Mutex<Option<PathBuf>>,
        children: Arc<Mutex<HashMap<String, u32>>>,
        inventory: Mutex<InventoryMode>,
        corrupt_export: Mutex<bool>,
        owner: ResourceOwner,
        dependency_barrier: Option<Arc<tokio::sync::Barrier>>,
        remove_volume_gate: Option<(Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>)>,
    }

    impl LocalBackend {
        fn new(root: PathBuf) -> Self {
            Self {
                volumes: Mutex::new(HashMap::new()),
                volume_meta: Mutex::new(HashMap::new()),
                containers: Mutex::new(HashMap::new()),
                root: Mutex::new(Some(root)),
                children: Arc::new(Mutex::new(HashMap::new())),
                inventory: Mutex::new(InventoryMode::Supported),
                corrupt_export: Mutex::new(false),
                owner: ResourceOwner::Supervisor,
                dependency_barrier: None,
                remove_volume_gate: None,
            }
        }
        fn with_dependency_barrier(root: PathBuf, barrier: Arc<tokio::sync::Barrier>) -> Self {
            Self {
                volumes: Mutex::new(HashMap::new()),
                volume_meta: Mutex::new(HashMap::new()),
                containers: Mutex::new(HashMap::new()),
                root: Mutex::new(Some(root)),
                children: Arc::new(Mutex::new(HashMap::new())),
                inventory: Mutex::new(InventoryMode::Supported),
                corrupt_export: Mutex::new(false),
                owner: ResourceOwner::Supervisor,
                dependency_barrier: Some(barrier),
                remove_volume_gate: None,
            }
        }
        fn with_remove_volume_gate(
            root: PathBuf,
            started: Arc<tokio::sync::Notify>,
            release: Arc<tokio::sync::Notify>,
        ) -> Self {
            Self {
                volumes: Mutex::new(HashMap::new()),
                volume_meta: Mutex::new(HashMap::new()),
                containers: Mutex::new(HashMap::new()),
                root: Mutex::new(Some(root)),
                children: Arc::new(Mutex::new(HashMap::new())),
                inventory: Mutex::new(InventoryMode::Supported),
                corrupt_export: Mutex::new(false),
                owner: ResourceOwner::Supervisor,
                dependency_barrier: None,
                remove_volume_gate: Some((started, release)),
            }
        }
        fn volume_path(&self, name: &str) -> Result<PathBuf, ExecutionError> {
            self.volumes
                .lock()
                .unwrap()
                .get(name)
                .cloned()
                .ok_or_else(|| ExecutionError::Volume("missing test volume".into()))
        }
        fn insert_volume(
            &self,
            name: &str,
            owner: Option<ResourceOwner>,
            workspace: Option<&str>,
        ) -> PathBuf {
            let root = self.root.lock().unwrap().clone().unwrap();
            let path = root.join(name);
            fs::create_dir_all(&path).unwrap();
            self.volumes
                .lock()
                .unwrap()
                .insert(name.into(), path.clone());
            self.volume_meta.lock().unwrap().insert(
                name.into(),
                ManagedResource {
                    name: name.into(),
                    workspace: workspace.map(str::to_owned),
                    owner: owner.map(|owner| owner.as_str().to_owned()),
                },
            );
            path
        }
        fn insert_container(
            &self,
            name: &str,
            owner: Option<ResourceOwner>,
            workspace: Option<&str>,
        ) {
            self.containers.lock().unwrap().insert(
                name.into(),
                ManagedResource {
                    name: name.into(),
                    workspace: workspace.map(str::to_owned),
                    owner: owner.map(|owner| owner.as_str().to_owned()),
                },
            );
        }
        fn set_inventory(&self, mode: InventoryMode) {
            *self.inventory.lock().unwrap() = mode;
        }
        fn set_corrupt_export(&self, corrupt: bool) {
            *self.corrupt_export.lock().unwrap() = corrupt;
        }
        fn has_volume(&self, name: &str) -> bool {
            self.volumes.lock().unwrap().contains_key(name)
        }
        fn has_container(&self, name: &str) -> bool {
            self.containers.lock().unwrap().contains_key(name)
        }
    }

    impl VolumeBackend for LocalBackend {
        fn owner(&self) -> ResourceOwner {
            self.owner
        }

        async fn create_volume(
            &self,
            name: &str,
            workspace_id: &str,
        ) -> Result<(), ExecutionError> {
            validate_volume_name(name)?;
            if let Some(existing) = self.volume_meta.lock().unwrap().get(name).cloned() {
                let same_owner = existing.owner.as_deref() == Some(self.owner.as_str());
                let same_workspace = existing.workspace.as_deref() == Some(workspace_id);
                if !same_owner || !same_workspace {
                    return Err(ExecutionError::Conflict);
                }
            }
            let root = self.root.lock().unwrap().clone().unwrap();
            let path = root.join(name);
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }
            fs::create_dir(&path)?;
            self.volumes.lock().unwrap().insert(name.into(), path);
            self.volume_meta.lock().unwrap().insert(
                name.into(),
                ManagedResource {
                    name: name.into(),
                    workspace: Some(workspace_id.to_owned()),
                    owner: Some(self.owner.as_str().to_owned()),
                },
            );
            Ok(())
        }

        async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
            if let Some((started, release)) = &self.remove_volume_gate {
                started.notify_one();
                release.notified().await;
            }
            if let Some(existing) = self.volume_meta.lock().unwrap().get(name)
                && existing.owner.as_deref() != Some(self.owner.as_str())
            {
                return Err(ExecutionError::Conflict);
            }
            self.volume_meta.lock().unwrap().remove(name);
            if let Some(path) = self.volumes.lock().unwrap().remove(name) {
                let _ = fs::remove_dir_all(path);
            }
            Ok(())
        }

        async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
            let path = self.volume_path(name)?;
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }
            workspace_archive::extract(bytes, &path)?;
            self.volumes.lock().unwrap().insert(name.into(), path);
            Ok(())
        }

        async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
            let path = self.volume_path(name)?;
            let mut bytes = workspace_archive::snapshot(&path)?.bytes;
            if *self.corrupt_export.lock().unwrap() {
                let keep = bytes.len().min(16);
                bytes.truncate(keep);
            }
            Ok(bytes)
        }

        async fn run(
            &self,
            volume: &str,
            container: &str,
            image: &str,
            argv: &[String],
            _timeout: Duration,
        ) -> Result<BoundedOutput, ExecutionError> {
            assert_eq!(image, "test/image:1");
            let path = self.volume_path(volume)?;
            self.containers.lock().unwrap().insert(
                container.into(),
                ManagedResource {
                    name: container.into(),
                    workspace: Some(volume.into()),
                    owner: Some(self.owner.as_str().to_owned()),
                },
            );
            let argv = argv.to_vec();
            let container_name = container.to_owned();
            let container_for_task = container_name.clone();
            let children = self.children.clone();
            let output = tokio::task::spawn_blocking(move || {
                let child = StdCommand::new(&argv[0])
                    .args(&argv[1..])
                    .current_dir(path)
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .spawn()?;
                if let Some(pid) = Some(child.id()) {
                    children
                        .lock()
                        .unwrap()
                        .insert(container_for_task.clone(), pid);
                }
                let output = child.wait_with_output();
                children.lock().unwrap().remove(&container_for_task);
                output
            })
            .await
            .map_err(|error| ExecutionError::Volume(format!("test runner: {error}")))??;
            self.containers.lock().unwrap().remove(&container_name);
            Ok(BoundedOutput {
                exit_code: output.status.code(),
                stdout: output.stdout,
                stderr: output.stderr,
                stdout_truncated: false,
                stderr_truncated: false,
            })
        }

        async fn remove_container(&self, name: &str) -> Result<(), ExecutionError> {
            if let Some(existing) = self.containers.lock().unwrap().get(name)
                && existing.owner.as_deref() != Some(self.owner.as_str())
            {
                return Err(ExecutionError::Conflict);
            }
            self.containers.lock().unwrap().remove(name);
            if let Some(pid) = self.children.lock().unwrap().get(name).copied() {
                #[cfg(unix)]
                unsafe {
                    libc::kill(pid as i32, libc::SIGKILL);
                }
            }
            Ok(())
        }
        async fn list_managed(&self) -> Result<Option<ManagedResources>, ExecutionError> {
            match *self.inventory.lock().unwrap() {
                InventoryMode::Supported => {}
                InventoryMode::Unsupported => return Ok(None),
                InventoryMode::Failing => {
                    return Err(ExecutionError::Volume(
                        "test inventory is unavailable".into(),
                    ));
                }
            }
            let mut volumes: Vec<_> = self.volume_meta.lock().unwrap().values().cloned().collect();
            volumes.sort_by(|left, right| left.name.cmp(&right.name));
            let mut containers: Vec<_> =
                self.containers.lock().unwrap().values().cloned().collect();
            containers.sort_by(|left, right| left.name.cmp(&right.name));
            Ok(Some(ManagedResources {
                volumes,
                containers,
            }))
        }

        async fn acquire_dependencies(
            &self,
            volume: &str,
            _container: &str,
            request: &crate::dependency_service::DependencyAcquireRequest,
        ) -> Result<crate::dependency_service::DependencyAcquireReceipt, ExecutionError> {
            use sha2::{Digest, Sha256};
            if let Some(barrier) = &self.dependency_barrier {
                barrier.wait().await;
            }
            let path = self.volume_path(volume)?;
            let vendor = path.join(&request.vendor_path);
            let evidence = vendor.join(crate::dependency_broker::EVIDENCE_DIR);
            fs::create_dir_all(&evidence)?;
            fs::write(vendor.join("vendor.txt"), "vendored")?;
            for (name, body) in [
                (crate::dependency_broker::SBOM_FILE, b"sbom".as_slice()),
                (
                    crate::dependency_broker::LICENSE_FILE,
                    b"licenses".as_slice(),
                ),
                (
                    crate::dependency_broker::ADVISORY_FILE,
                    b"advisories".as_slice(),
                ),
            ] {
                fs::write(evidence.join(name), body)?;
            }
            let hex = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
            Ok(crate::dependency_service::DependencyAcquireReceipt {
                image: "test/dependency:1".into(),
                adapter: request.adapter.clone(),
                lockfile_sha256: request.lockfile_sha256.clone(),
                vendor_sha256: hex(b"vendor"),
                vendor_entries: 2,
                sbom_path: format!(
                    "{}/{}/{}",
                    request.vendor_path,
                    crate::dependency_broker::EVIDENCE_DIR,
                    crate::dependency_broker::SBOM_FILE
                ),
                sbom_sha256: hex(b"sbom"),
                license_path: format!(
                    "{}/{}/{}",
                    request.vendor_path,
                    crate::dependency_broker::EVIDENCE_DIR,
                    crate::dependency_broker::LICENSE_FILE
                ),
                license_sha256: hex(b"licenses"),
                advisory_path: format!(
                    "{}/{}/{}",
                    request.vendor_path,
                    crate::dependency_broker::EVIDENCE_DIR,
                    crate::dependency_broker::ADVISORY_FILE
                ),
                advisory_sha256: hex(b"advisories"),
                staging_cleaned: true,
            })
        }
    }

    struct Fixture {
        root: PathBuf,
        repository: PathBuf,
        manager: Arc<WorkspaceManager<LocalBackend>>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("factory-execution-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).unwrap();
            let repository = root.join("repo");
            fs::create_dir(&repository).unwrap();
            git_test(&repository, &["init", "-q"]);
            git_test(
                &repository,
                &["config", "user.email", "test@example.invalid"],
            );
            git_test(&repository, &["config", "user.name", "Test"]);
            fs::write(repository.join("seed.txt"), "base\n").unwrap();
            git_test(&repository, &["add", "seed.txt"]);
            git_test(&repository, &["commit", "-qm", "base"]);
            let volume_root = root.join("volumes");
            fs::create_dir(&volume_root).unwrap();
            let manager = Arc::new(
                WorkspaceManager::new(
                    root.join("work"),
                    root.join("state"),
                    [repository.clone()],
                    LocalBackend::new(volume_root),
                )
                .unwrap(),
            );
            Self {
                root,
                repository,
                manager,
            }
        }
        fn new_with_remove_volume_gate(
            started: Arc<tokio::sync::Notify>,
            release: Arc<tokio::sync::Notify>,
        ) -> Self {
            let root = std::env::temp_dir().join(format!("factory-execution-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).unwrap();
            let repository = root.join("repo");
            fs::create_dir(&repository).unwrap();
            git_test(&repository, &["init", "-q"]);
            git_test(
                &repository,
                &["config", "user.email", "test@example.invalid"],
            );
            git_test(&repository, &["config", "user.name", "Test"]);
            fs::write(repository.join("seed.txt"), "base\n").unwrap();
            git_test(&repository, &["add", "seed.txt"]);
            git_test(&repository, &["commit", "-qm", "base"]);
            let volume_root = root.join("volumes");
            fs::create_dir(&volume_root).unwrap();
            let manager = Arc::new(
                WorkspaceManager::new(
                    root.join("work"),
                    root.join("state"),
                    [repository.clone()],
                    LocalBackend::with_remove_volume_gate(volume_root, started, release),
                )
                .unwrap(),
            );
            Self {
                root,
                repository,
                manager,
            }
        }

        fn base(&self) -> String {
            String::from_utf8(
                StdCommand::new("git")
                    .args(["-C", self.repository.to_str().unwrap(), "rev-parse", "HEAD"])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap()
            .trim()
            .to_owned()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn git_test(root: &Path, args: &[&str]) {
        let output = StdCommand::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[tokio::test]
    async fn cancellation_kills_a_running_execution_and_blocks_a_late_retry() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "cancel-run".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            generation: 1,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let input = ExecuteWorkspace {
            image: "test/image:1".into(),
            argv: vec!["/bin/sh".into(), "-c".into(), "sleep 30".into()],
            timeout_secs: 30,
        };
        let execution = fixture.manager.execute(
            &handle.workspace_id,
            handle.generation,
            &input,
            Duration::from_secs(30),
        );
        tokio::pin!(execution);
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            result = &mut execution => panic!("execution completed before cancellation: {result:?}"),
        }
        assert!(
            fixture
                .manager
                .cancel_active(&handle.workspace_id, handle.generation)
                .await
                .unwrap()
        );
        let result = execution.await.unwrap();
        assert!(result.candidate.is_none());
        assert_eq!(result.workspace.status, WorkspaceStatus::Failed);
        let retry = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec!["/bin/true".into()],
                    timeout_secs: 5,
                },
                Duration::from_secs(5),
            )
            .await;
        assert!(
            matches!(retry, Err(ExecutionError::Conflict)),
            "retry was {retry:?}"
        );
        let _ = fixture
            .manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await;
    }

    #[tokio::test]
    async fn executes_snapshot_volume_and_commits_candidate() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "attempt-1".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base.clone(),
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let result = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'sandbox\\n' > result.txt; rm seed.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(result.confinement.mount_kind, "NAMED_VOLUME");
        assert!(!result.confinement.host_workspace_mounted);
        let parent = StdCommand::new("git")
            .args([
                "-C",
                fixture.repository.to_str().unwrap(),
                "rev-parse",
                &format!("{}^", result.candidate.as_ref().unwrap().commit_sha),
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&parent.stdout).trim(), base);
        assert_eq!(
            StdCommand::new("git")
                .args([
                    "-C",
                    fixture.repository.to_str().unwrap(),
                    "show",
                    &format!(
                        "{}:result.txt",
                        result.candidate.as_ref().unwrap().commit_sha
                    )
                ])
                .output()
                .unwrap()
                .stdout,
            b"sandbox\n"
        );
        assert_eq!(
            fixture.manager.status(&handle.workspace_id).unwrap().status,
            WorkspaceStatus::Completed
        );
        let again = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec!["/bin/false".into()],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert_eq!(again.candidate, result.candidate);
        fixture
            .manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
        assert!(fixture.manager.status(&handle.workspace_id).is_err());
    }

    #[tokio::test]
    async fn rejects_foreign_repositories_and_mismatched_reuse() {
        let fixture = Fixture::new();
        let outside = fixture.root.join("outside");
        fs::create_dir(&outside).unwrap();
        let error = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "outside".into(),
                repository: outside.to_string_lossy().into_owned(),
                base_commit: fixture.base(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap_err();
        assert!(matches!(error, ExecutionError::Invalid(_)));
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "conflict".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        let mut changed = allocation;
        changed.base_commit = "0".repeat(40);
        assert!(is_allocation_conflict(
            fixture.manager.allocate(&changed).await
        ));
    }

    #[tokio::test]
    #[ignore = "requires rootless Podman and a cached alpine:3.20 image"]
    async fn real_podman_refuses_foreign_volume_reuse_and_deletion() {
        let _serial = REAL_PODMAN_LOCK.lock().await;
        let verifier =
            RootlessPodmanVolumes::new(["alpine:3.20".to_owned()], ResourceOwner::Verifier)
                .unwrap();
        let supervisor =
            RootlessPodmanVolumes::new(["alpine:3.20".to_owned()], ResourceOwner::Supervisor)
                .unwrap();
        verifier.preflight().await.unwrap();
        let volume = format!("factory-ws-{}", Uuid::new_v4());
        let workspace = Uuid::new_v4().to_string();
        verifier.create_volume(&volume, &workspace).await.unwrap();
        assert!(matches!(
            supervisor.create_volume(&volume, &workspace).await,
            Err(ExecutionError::Conflict)
        ));
        assert!(matches!(
            supervisor.remove_volume(&volume).await,
            Err(ExecutionError::Conflict)
        ));
        let inventory = supervisor.list_managed().await.unwrap().unwrap();
        assert!(
            inventory
                .volumes
                .iter()
                .any(|resource| resource.name == volume
                    && resource.owner.as_deref() == Some(ResourceOwner::Verifier.as_str()))
        );
        verifier.remove_volume(&volume).await.unwrap();
        let inventory = supervisor.list_managed().await.unwrap().unwrap();
        assert!(
            !inventory
                .volumes
                .iter()
                .any(|resource| resource.name == volume)
        );
    }

    #[tokio::test]
    #[ignore = "requires rootless Podman and a cached alpine:3.20 image"]
    async fn real_podman_reconcile_removes_only_its_orphan_volume() {
        let _serial = REAL_PODMAN_LOCK.lock().await;
        let fixture = Fixture::new();
        let backend =
            RootlessPodmanVolumes::new(["alpine:3.20".to_owned()], ResourceOwner::Supervisor)
                .unwrap();
        backend.preflight().await.unwrap();
        let manager = WorkspaceManager::new(
            fixture.root.join("podman-orphan-work"),
            fixture.root.join("podman-orphan-state"),
            [fixture.repository.clone()],
            backend,
        )
        .unwrap();
        let orphan = format!("factory-ws-{}", Uuid::new_v4());
        let orphan_workspace = Uuid::new_v4().to_string();
        manager
            .backend
            .create_volume(&orphan, &orphan_workspace)
            .await
            .unwrap();
        let handle = manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "real-podman-orphan".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: fixture.base(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let referenced = format!("factory-ws-{}", handle.workspace_id);
        let inventory = manager.backend.list_managed().await.unwrap().unwrap();
        let unexpected: Vec<_> = inventory
            .volumes
            .iter()
            .filter(|resource| resource.name != orphan && resource.name != referenced)
            .map(|resource| resource.name.clone())
            .collect();
        assert!(
            unexpected.is_empty(),
            "refusing a destructive sweep with unrelated managed volumes: {unexpected:?}"
        );
        assert!(
            inventory.containers.is_empty(),
            "refusing a destructive sweep with unrelated managed containers"
        );
        let report = manager.reconcile().await.unwrap();
        assert!(report.sweep_supported);
        assert_eq!(report.removed_orphan_volumes, 1);
        assert_eq!(report.removed_orphan_containers, 0);
        let inventory = manager.backend.list_managed().await.unwrap().unwrap();
        assert!(
            inventory
                .volumes
                .iter()
                .any(|resource| resource.name == referenced)
        );
        assert!(
            !inventory
                .volumes
                .iter()
                .any(|resource| resource.name == orphan)
        );
        manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
        let inventory = manager.backend.list_managed().await.unwrap().unwrap();
        assert!(
            !inventory
                .volumes
                .iter()
                .any(|resource| resource.name == referenced)
        );
    }

    #[tokio::test]
    #[ignore = "requires rootless Podman and a cached alpine:3.20 image"]
    async fn real_podman_named_volume_execution_produces_candidate() {
        let _serial = REAL_PODMAN_LOCK.lock().await;
        let fixture = Fixture::new();
        let base = fixture.base();
        let backend =
            RootlessPodmanVolumes::new(["alpine:3.20".to_owned()], ResourceOwner::Supervisor)
                .unwrap();
        backend.preflight().await.unwrap();
        let manager = WorkspaceManager::new(
            fixture.root.join("podman-work"),
            fixture.root.join("podman-state"),
            [fixture.repository.clone()],
            backend,
        )
        .unwrap();
        let handle = manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "real-podman".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base.clone(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let result = manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "alpine:3.20".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'podman\\n' > result.txt && rm seed.txt && test \"$HOME\" = /tmp"
                            .into(),
                    ],
                    timeout_secs: 60,
                },
                Duration::from_secs(120),
            )
            .await
            .unwrap();
        assert_eq!(result.exit_code, Some(0));
        assert_eq!(
            StdCommand::new("git")
                .args([
                    "-C",
                    fixture.repository.to_str().unwrap(),
                    "show",
                    &format!(
                        "{}:result.txt",
                        result.candidate.as_ref().unwrap().commit_sha
                    )
                ])
                .output()
                .unwrap()
                .stdout,
            b"podman\n"
        );
        let parent = StdCommand::new("git")
            .args([
                "-C",
                fixture.repository.to_str().unwrap(),
                "rev-parse",
                &format!("{}^", result.candidate.as_ref().unwrap().commit_sha),
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&parent.stdout).trim(), base);
        manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn completed_workspace_reopens_after_worktree_cleanup() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "completed-reopen".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let result = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'done\\n' > result.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert!(result.candidate.is_some());
        let reopened = fixture.manager.allocate(&allocation).await.unwrap();
        assert_eq!(reopened.status, WorkspaceStatus::Completed);
        assert_eq!(reopened.candidate, result.candidate);
    }

    #[tokio::test]
    async fn newer_generation_recovers_a_stale_allocated_workspace() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-recovery".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        let recovered = fixture
            .manager
            .allocate(&next)
            .await
            .expect("a newer lease must recover the stale workspace record");
        assert_eq!(recovered.generation, 2);
        assert_eq!(recovered.workspace_id, first.workspace_id);
        assert_eq!(recovered.status, WorkspaceStatus::Allocated);
    }

    #[tokio::test]
    async fn newer_generation_recovers_after_restart_reconcile() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-restart".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        record.status = WorkspaceStatus::Running;
        record.container = Some(format!("factory-exec-{}", Uuid::new_v4()));
        fixture.manager.write_record(&record).unwrap();
        fixture.manager.reconcile().await.unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        let recovered = fixture
            .manager
            .allocate(&next)
            .await
            .expect("a reconciled record must be recoverable by the next lease");
        assert_eq!(recovered.generation, 2);
        assert_eq!(recovered.workspace_id, first.workspace_id);
    }

    #[tokio::test]
    async fn older_generation_cannot_replace_a_newer_record() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-newer-record".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 2,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        let mut stale = allocation.clone();
        stale.generation = 1;
        assert!(is_allocation_conflict(
            fixture.manager.allocate(&stale).await
        ));
    }

    #[tokio::test]
    async fn a_live_old_generation_blocks_takeover() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-live".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        fixture
            .manager
            .active
            .lock()
            .unwrap()
            .insert(first.workspace_id.clone(), "live-container".into());
        let mut next = allocation.clone();
        next.generation = 2;
        assert!(
            is_allocation_conflict(fixture.manager.allocate(&next).await),
            "a live old generation must not be replaced"
        );
        fixture
            .manager
            .active
            .lock()
            .unwrap()
            .remove(&first.workspace_id);
        let recovered = fixture.manager.allocate(&next).await.unwrap();
        assert_eq!(recovered.generation, 2);
    }

    #[tokio::test]
    async fn newer_generation_does_not_reset_a_completed_candidate() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-completed".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let completed = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'completed\\n' > completed.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert!(completed.candidate.is_some());
        let mut next = allocation.clone();
        next.generation = 2;
        assert!(is_allocation_conflict(
            fixture.manager.allocate(&next).await
        ));
        let record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        assert_eq!(record.generation, 1);
        assert_eq!(record.status, WorkspaceStatus::Completed);
        assert_eq!(record.candidate, completed.candidate);
    }

    #[tokio::test]
    async fn newer_generation_still_requires_the_same_repository_and_base() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-binding".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        let mut wrong_base = allocation.clone();
        wrong_base.generation = 2;
        wrong_base.base_commit = "0".repeat(40);
        assert!(is_allocation_conflict(
            fixture.manager.allocate(&wrong_base).await
        ));
        let mut wrong_repository = allocation.clone();
        wrong_repository.generation = 2;
        wrong_repository.repository = "/tmp/not-the-registered-repository".into();
        assert!(is_allocation_conflict(
            fixture.manager.allocate(&wrong_repository).await
        ));
    }

    #[tokio::test]
    async fn concurrent_newer_leases_keep_one_record_and_one_volume() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-concurrent".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut second = allocation.clone();
        second.generation = 2;
        let mut third = allocation.clone();
        third.generation = 3;
        let (two, three) = tokio::join!(
            fixture.manager.allocate(&second),
            fixture.manager.allocate(&third)
        );
        assert!(
            three.is_ok(),
            "the newest lease must be accepted: {three:?}"
        );
        if let Ok(handle) = two {
            assert_eq!(handle.generation, 2);
        }
        let record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        assert_eq!(record.generation, 3);
        assert_eq!(record.workspace_id, first.workspace_id);
        assert_eq!(
            fixture.manager.backend.volumes.lock().unwrap().len(),
            1,
            "concurrent recovery must not leave two workspace volumes"
        );
    }

    #[tokio::test]
    async fn stale_generation_does_not_clear_the_newer_cancellation_marker() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-cancel".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        fixture.manager.allocate(&next).await.unwrap();
        fixture
            .manager
            .cancel_active(&first.workspace_id, 2)
            .await
            .unwrap();
        let execution = ExecuteWorkspace {
            image: "test/image:1".into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                "printf 'stale\n' > stale.txt".into(),
            ],
            timeout_secs: 30,
        };
        assert!(matches!(
            fixture
                .manager
                .execute(&first.workspace_id, 1, &execution, Duration::from_secs(30))
                .await,
            Err(ExecutionError::Conflict)
        ));
        assert!(
            fixture
                .manager
                .cancelled
                .lock()
                .unwrap()
                .contains(&first.workspace_id),
            "a stale generation must not clear the newer cancellation marker"
        );
        assert!(matches!(
            fixture
                .manager
                .execute(&first.workspace_id, 2, &execution, Duration::from_secs(30))
                .await,
            Err(ExecutionError::Conflict)
        ));
        assert!(
            !fixture
                .manager
                .cancelled
                .lock()
                .unwrap()
                .contains(&first.workspace_id),
            "the current generation must consume its revocation marker"
        );

        fixture
            .manager
            .cancel_active(&first.workspace_id, 2)
            .await
            .unwrap();
        assert!(matches!(
            fixture.manager.cleanup(&first.workspace_id, 1).await,
            Err(ExecutionError::Conflict)
        ));
        assert!(
            fixture
                .manager
                .cancelled
                .lock()
                .unwrap()
                .contains(&first.workspace_id),
            "a stale cleanup must not clear the newer cancellation marker"
        );
        fixture
            .manager
            .cleanup(&first.workspace_id, 2)
            .await
            .unwrap();
        assert!(
            !fixture
                .manager
                .cancelled
                .lock()
                .unwrap()
                .contains(&first.workspace_id)
        );
    }

    #[tokio::test]
    async fn stale_generation_cleanup_waits_and_is_rejected_after_recovery() {
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let fixture = Fixture::new_with_remove_volume_gate(started.clone(), release.clone());
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-barrier".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        let recovery = tokio::spawn({
            let manager = Arc::clone(&fixture.manager);
            async move { manager.allocate(&next).await }
        });
        started.notified().await;
        assert_eq!(
            fixture
                .manager
                .status(&first.workspace_id)
                .unwrap()
                .generation,
            1,
            "the durable record must still be generation 1 while recovery waits"
        );
        let stale = tokio::spawn({
            let manager = Arc::clone(&fixture.manager);
            let workspace_id = first.workspace_id.clone();
            async move { manager.cleanup(&workspace_id, 1).await }
        });
        release.notify_one();
        assert!(recovery.await.unwrap().is_ok());
        assert!(matches!(
            stale.await.unwrap(),
            Err(ExecutionError::Conflict)
        ));
        let recovered = fixture.manager.status(&first.workspace_id).unwrap();
        assert_eq!(recovered.generation, 2);
        let volume = fixture
            .manager
            .workspace_volume(&first.workspace_id)
            .unwrap();
        assert!(
            fixture.manager.backend.has_volume(&volume),
            "the recovered generation 2 volume must survive the stale cleanup"
        );
    }

    #[tokio::test]
    async fn old_generation_write_is_rejected_without_mutating_recovered_data() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-write".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        fixture.manager.allocate(&next).await.unwrap();
        let write = WriteFilesRequest {
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            files: vec![AppliedFile {
                path: "src/generation.txt".into(),
                content: "old\n".into(),
            }],
            reset: true,
        };
        assert!(matches!(
            fixture
                .manager
                .write_files(&first.workspace_id, 1, &write)
                .await,
            Err(ExecutionError::Conflict)
        ));
        let record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        assert!(
            !Path::new(&record.worktree)
                .join("src/generation.txt")
                .exists(),
            "a stale generation must not write into the recovered worktree"
        );
        assert!(
            fixture
                .manager
                .write_files(&first.workspace_id, 2, &write)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn active_environment_check_blocks_generation_recovery() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-check".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let volume = fixture
            .manager
            .workspace_volume(&first.workspace_id)
            .unwrap();
        let lease = fixture
            .manager
            .begin_environment_check(&first.workspace_id, 1, &volume, "check-token-123456")
            .await
            .unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        assert!(
            is_allocation_conflict(fixture.manager.allocate(&next).await),
            "an active environment check must block recovery"
        );
        assert!(!fixture.manager.end_environment_check(&lease));
        assert!(fixture.manager.allocate(&next).await.is_ok());
    }

    #[tokio::test]
    async fn stale_check_lease_cannot_release_a_newer_registration() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-stale-lease".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let volume = fixture
            .manager
            .workspace_volume(&first.workspace_id)
            .unwrap();
        let stale = fixture
            .manager
            .begin_environment_check(&first.workspace_id, 1, &volume, "check-token-123456")
            .await
            .unwrap();
        assert!(!fixture.manager.end_environment_check(&stale));
        let mut next = allocation.clone();
        next.generation = 2;
        fixture.manager.allocate(&next).await.unwrap();
        let newer = fixture
            .manager
            .begin_environment_check(&first.workspace_id, 2, &volume, "check-token-654321")
            .await
            .unwrap();
        assert!(
            !fixture.manager.end_environment_check(&stale),
            "a stale generation lease must not release the newer registration"
        );
        assert!(
            matches!(
                fixture
                    .manager
                    .begin_environment_check(&first.workspace_id, 2, &volume, "check-token-777777")
                    .await,
                Err(ExecutionError::Conflict)
            ),
            "the newer registration must remain in place"
        );
        assert!(!fixture.manager.end_environment_check(&newer));
        assert!(
            fixture
                .manager
                .begin_environment_check(&first.workspace_id, 2, &volume, "check-token-777777")
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn reconcile_retains_a_container_it_could_not_remove() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "generation-container".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let first = fixture.manager.allocate(&allocation).await.unwrap();
        let mut record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        record.status = WorkspaceStatus::Running;
        let container = format!("factory-exec-{}", Uuid::new_v4());
        record.container = Some(container.clone());
        fixture.manager.write_record(&record).unwrap();
        fixture
            .manager
            .backend
            .insert_container(&container, None, Some(&first.workspace_id));
        let report = fixture.manager.reconcile().await.unwrap();
        assert!(report.cleanup_failures >= 1);
        let retained = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        assert_eq!(retained.container.as_deref(), Some(container.as_str()));
        let mut next = allocation.clone();
        next.generation = 2;
        assert!(
            is_allocation_conflict(fixture.manager.allocate(&next).await),
            "recovery must fail closed while a container reference is live"
        );
        fixture
            .manager
            .backend
            .containers
            .lock()
            .unwrap()
            .remove(&container);
        fixture.manager.reconcile().await.unwrap();
        assert!(
            fixture
                .manager
                .load_record(&allocation.attempt_id)
                .unwrap()
                .is_none(),
            "the failed record must be removed only after cleanup succeeds"
        );
        assert!(fixture.manager.allocate(&next).await.is_ok());
    }

    fn is_allocation_conflict<T>(result: Result<T, ExecutionError>) -> bool {
        matches!(
            result,
            Err(ExecutionError::Conflict | ExecutionError::ConflictReason(_))
        )
    }

    async fn allocation_conflict_reason(
        manager: &Arc<WorkspaceManager<LocalBackend>>,
        allocation: &WorkspaceAllocation,
    ) -> &'static str {
        match manager.allocate(allocation).await {
            Err(ExecutionError::ConflictReason(reason)) => reason,
            other => panic!("expected a typed allocation conflict, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn allocation_guards_have_distinct_redacted_reasons() {
        // repository/base mismatch
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "reason-binding".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base.clone(),
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        let mut wrong = allocation.clone();
        wrong.generation = 2;
        wrong.base_commit = "0".repeat(40);
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &wrong).await,
            "repository_or_base_mismatch"
        );

        // older generation
        let fixture = Fixture::new();
        let base = fixture.base();
        let mut allocation = WorkspaceAllocation {
            attempt_id: "reason-generation".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 2,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        allocation.generation = 1;
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &allocation).await,
            "generation_not_newer"
        );

        // completed candidate
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "reason-completed".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'completed\n' > completed.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &next).await,
            "completed_workspace"
        );

        // live in-process execution
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "reason-active".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        fixture
            .manager
            .active
            .lock()
            .unwrap()
            .insert(handle.workspace_id.clone(), "factory-exec-test".into());
        let mut next = allocation.clone();
        next.generation = 2;
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &next).await,
            "active_execution"
        );

        // live environment check
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "reason-check".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let volume = fixture
            .manager
            .workspace_volume(&handle.workspace_id)
            .unwrap();
        fixture
            .manager
            .begin_environment_check(&handle.workspace_id, 1, &volume, "check-token-123456")
            .await
            .unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &next).await,
            "active_environment_check"
        );

        // retained stale container reference
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "reason-container".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        fixture.manager.allocate(&allocation).await.unwrap();
        let mut record = fixture
            .manager
            .load_record(&allocation.attempt_id)
            .unwrap()
            .unwrap();
        record.container = Some(format!("factory-exec-{}", Uuid::new_v4()));
        fixture.manager.write_record(&record).unwrap();
        let mut next = allocation.clone();
        next.generation = 2;
        assert_eq!(
            allocation_conflict_reason(&fixture.manager, &next).await,
            "stale_container_reference"
        );
    }

    #[tokio::test]
    async fn failed_workspace_can_be_reallocated_and_retried() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let allocation = WorkspaceAllocation {
            attempt_id: "failed-retry".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
            generation: 1,
        };
        let handle = fixture.manager.allocate(&allocation).await.unwrap();
        let failed = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec!["/bin/sh".into(), "-c".into(), "exit 3".into()],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert_eq!(failed.exit_code, Some(3));
        assert!(failed.candidate.is_none());
        let reallocated = fixture.manager.allocate(&allocation).await.unwrap();
        assert_eq!(reallocated.status, WorkspaceStatus::Allocated);
        let retried = fixture
            .manager
            .execute(
                &reallocated.workspace_id,
                reallocated.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'retry\\n' > retry.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap();
        assert!(retried.candidate.is_some());
    }

    #[tokio::test]
    async fn create_and_remove_refuse_foreign_or_unlabelled_resources() {
        let fixture = Fixture::new();
        let backend = &fixture.manager.backend;
        let foreign = format!("factory-ws-{}", Uuid::new_v4());
        let foreign_workspace = Uuid::new_v4().to_string();
        let foreign_path = backend.insert_volume(
            &foreign,
            Some(ResourceOwner::Verifier),
            Some(&foreign_workspace),
        );
        fs::write(foreign_path.join("keep.txt"), "foreign\n").unwrap();
        assert!(matches!(
            backend
                .create_volume(&foreign, &Uuid::new_v4().to_string())
                .await,
            Err(ExecutionError::Conflict)
        ));
        assert_eq!(
            fs::read_to_string(foreign_path.join("keep.txt")).unwrap(),
            "foreign\n"
        );
        assert!(matches!(
            backend.remove_volume(&foreign).await,
            Err(ExecutionError::Conflict)
        ));
        assert!(backend.has_volume(&foreign));

        let unlabelled = format!("factory-ws-{}", Uuid::new_v4());
        let unlabelled_path = backend.insert_volume(&unlabelled, None, Some("legacy"));
        fs::write(unlabelled_path.join("keep.txt"), "legacy\n").unwrap();
        assert!(matches!(
            backend
                .create_volume(&unlabelled, &Uuid::new_v4().to_string())
                .await,
            Err(ExecutionError::Conflict)
        ));
        assert!(matches!(
            backend.remove_volume(&unlabelled).await,
            Err(ExecutionError::Conflict)
        ));
        assert_eq!(
            fs::read_to_string(unlabelled_path.join("keep.txt")).unwrap(),
            "legacy\n"
        );

        let foreign_container = format!("factory-exec-{}", Uuid::new_v4());
        backend.insert_container(
            &foreign_container,
            Some(ResourceOwner::Verifier),
            Some(&foreign),
        );
        assert!(matches!(
            backend.remove_container(&foreign_container).await,
            Err(ExecutionError::Conflict)
        ));
        assert!(backend.has_container(&foreign_container));

        let owned = format!("factory-ws-{}", Uuid::new_v4());
        let owned_path = backend.insert_volume(&owned, Some(ResourceOwner::Supervisor), Some("ws"));
        fs::write(owned_path.join("stale.txt"), "stale\n").unwrap();
        backend.create_volume(&owned, "ws").await.unwrap();
        assert!(backend.has_volume(&owned));
        assert!(!owned_path.join("stale.txt").exists());
    }

    #[tokio::test]
    async fn reconcile_removes_only_owned_unreferenced_managed_resources() {
        let fixture = Fixture::new();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "reconcile-owned".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: fixture.base(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let referenced_volume = format!("factory-ws-{}", handle.workspace_id);
        let orphan_volume = format!("factory-ws-{}", Uuid::new_v4());
        let foreign_volume = format!("factory-ws-{}", Uuid::new_v4());
        let unlabelled_volume = format!("factory-ws-{}", Uuid::new_v4());
        let orphan_container = format!("factory-exec-{}", Uuid::new_v4());
        let foreign_container = format!("factory-exec-{}", Uuid::new_v4());
        let provider_container = format!("factory-provider-{}", Uuid::new_v4());
        let unlabelled_container = format!("factory-exec-{}", Uuid::new_v4());
        {
            let backend = &fixture.manager.backend;
            backend.insert_volume(
                &orphan_volume,
                Some(ResourceOwner::Supervisor),
                Some("orphan-attempt"),
            );
            backend.insert_volume(
                &foreign_volume,
                Some(ResourceOwner::Verifier),
                Some("verify-attempt"),
            );
            backend.insert_volume(&unlabelled_volume, None, Some("legacy-attempt"));
            backend.insert_container(
                &orphan_container,
                Some(ResourceOwner::Supervisor),
                Some(&orphan_volume),
            );
            backend.insert_container(
                &foreign_container,
                Some(ResourceOwner::Verifier),
                Some(&foreign_volume),
            );
            backend.insert_container(&provider_container, Some(ResourceOwner::Provider), None);
            backend.insert_container(&unlabelled_container, None, None);
        }
        let report = fixture.manager.reconcile().await.unwrap();
        assert!(report.sweep_supported);
        assert_eq!(report.sweep_error, None);
        assert_eq!(report.removed_orphan_volumes, 1);
        assert_eq!(report.removed_orphan_containers, 1);
        assert_eq!(report.preserved_managed, 6);
        assert_eq!(report.cleanup_failures, 0);
        {
            let backend = &fixture.manager.backend;
            assert!(backend.has_volume(&referenced_volume));
            assert!(!backend.has_volume(&orphan_volume));
            assert!(backend.has_volume(&foreign_volume));
            assert!(backend.has_volume(&unlabelled_volume));
            assert!(!backend.has_container(&orphan_container));
            assert!(backend.has_container(&foreign_container));
            assert!(backend.has_container(&provider_container));
            assert!(backend.has_container(&unlabelled_container));
        }
        let second = fixture.manager.reconcile().await.unwrap();
        assert_eq!(second.removed_orphan_volumes, 0);
        assert_eq!(second.removed_orphan_containers, 0);
        fixture
            .manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reconcile_repairs_missing_volume_and_recovers_running_record() {
        let fixture = Fixture::new();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "reconcile-restart".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: fixture.base(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let volume = format!("factory-ws-{}", handle.workspace_id);
        fixture
            .manager
            .backend
            .remove_volume(&volume)
            .await
            .unwrap();
        assert!(!fixture.manager.backend.has_volume(&volume));

        let repaired = fixture.manager.reconcile().await.unwrap();
        assert_eq!(repaired.recovered_running, 0);
        assert!(fixture.manager.backend.has_volume(&volume));

        let mut record = fixture
            .manager
            .load_record("reconcile-restart")
            .unwrap()
            .unwrap();
        let container = format!("factory-exec-{}", Uuid::new_v4());
        record.status = WorkspaceStatus::Running;
        record.container = Some(container.clone());
        fixture.manager.write_record(&record).unwrap();
        fixture.manager.backend.insert_container(
            &container,
            Some(ResourceOwner::Supervisor),
            Some(&volume),
        );

        let recovered = fixture.manager.reconcile().await.unwrap();
        assert_eq!(recovered.recovered_running, 1);
        assert!(!fixture.manager.backend.has_container(&container));
        assert!(!fixture.manager.backend.has_volume(&volume));
        let record = fixture
            .manager
            .load_record("reconcile-restart")
            .unwrap()
            .unwrap();
        assert_eq!(record.status, WorkspaceStatus::Failed);
        assert_eq!(record.container, None);
        assert!(record.error.as_deref().unwrap_or("").contains("restarted"));

        let cleaned = fixture.manager.reconcile().await.unwrap();
        assert_eq!(cleaned.removed_records, 1);
        assert!(
            fixture
                .manager
                .load_record("reconcile-restart")
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn duplicate_concurrent_reconciliation_is_idempotent() {
        let fixture = Fixture::new();
        let orphans: Vec<String> = (0..3)
            .map(|_| format!("factory-ws-{}", Uuid::new_v4()))
            .collect();
        for orphan in &orphans {
            fixture.manager.backend.insert_volume(
                orphan,
                Some(ResourceOwner::Supervisor),
                Some("orphan"),
            );
        }
        let (first, second) =
            tokio::join!(fixture.manager.reconcile(), fixture.manager.reconcile());
        let first = first.unwrap();
        let second = second.unwrap();
        assert_eq!(
            first.removed_orphan_volumes + second.removed_orphan_volumes,
            orphans.len()
        );
        assert_eq!(first.cleanup_failures + second.cleanup_failures, 0);
        let third = fixture.manager.reconcile().await.unwrap();
        assert_eq!(third.removed_orphan_volumes, 0);
        for orphan in &orphans {
            assert!(!fixture.manager.backend.has_volume(orphan));
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn active_execution_outlives_concurrent_reconciliation() {
        let fixture = Fixture::new();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "reconcile-active".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: fixture.base(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let volume = format!("factory-ws-{}", handle.workspace_id);
        let release = fixture
            .manager
            .backend
            .volume_path(&volume)
            .unwrap()
            .join("release");
        let input = ExecuteWorkspace {
            image: "test/image:1".into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                "while [ ! -f release ]; do sleep 0.05; done; printf 'live\\n' > live.txt".into(),
            ],
            timeout_secs: 30,
        };
        let execute = fixture.manager.execute(
            &handle.workspace_id,
            handle.generation,
            &input,
            Duration::from_secs(60),
        );
        let reconcile = fixture.manager.reconcile();
        tokio::pin!(execute);
        tokio::pin!(reconcile);
        tokio::select! {
            biased;
            _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            result = &mut execute => panic!("execution completed before reconciliation: {result:?}"),
            _ = &mut reconcile => panic!("reconciliation did not wait for the active execution"),
        }
        fs::write(&release, "go").unwrap();
        let (execution, reconciliation) = tokio::join!(&mut execute, &mut reconcile);
        let result = execution.unwrap();
        assert!(result.candidate.is_some());
        assert_eq!(
            fs::read_to_string(fixture.repository.join("seed.txt")).unwrap_or_default(),
            "base\n"
        );
        let report = reconciliation.unwrap();
        assert_eq!(report.removed_orphan_volumes, 0);
        assert_eq!(report.removed_orphan_containers, 0);
        assert_eq!(report.cleanup_failures, 0);
        fixture
            .manager
            .cleanup(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn reconcile_handles_unsupported_and_failed_inventory() {
        let fixture = Fixture::new();
        let orphan = format!("factory-ws-{}", Uuid::new_v4());
        fixture.manager.backend.insert_volume(
            &orphan,
            Some(ResourceOwner::Supervisor),
            Some("orphan"),
        );
        fixture
            .manager
            .backend
            .set_inventory(InventoryMode::Unsupported);
        let unsupported = fixture.manager.reconcile().await.unwrap();
        assert!(!unsupported.sweep_supported);
        assert_eq!(unsupported.sweep_error, None);
        assert!(fixture.manager.backend.has_volume(&orphan));

        fixture
            .manager
            .backend
            .set_inventory(InventoryMode::Failing);
        let failed = fixture.manager.reconcile().await.unwrap();
        assert!(failed.sweep_supported);
        assert!(failed.sweep_error.is_some());
        assert!(fixture.manager.backend.has_volume(&orphan));

        fixture
            .manager
            .backend
            .set_inventory(InventoryMode::Supported);
        let swept = fixture.manager.reconcile().await.unwrap();
        assert_eq!(swept.removed_orphan_volumes, 1);
        assert!(!fixture.manager.backend.has_volume(&orphan));
    }

    #[tokio::test]
    async fn corrupt_exported_archive_fails_closed_without_replacing_the_worktree() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "corrupt-export".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base.clone(),
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        fixture.manager.backend.set_corrupt_export(true);
        let error = fixture
            .manager
            .execute(
                &handle.workspace_id,
                handle.generation,
                &ExecuteWorkspace {
                    image: "test/image:1".into(),
                    argv: vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        "printf 'candidate\\n' > result.txt".into(),
                    ],
                    timeout_secs: 30,
                },
                Duration::from_secs(60),
            )
            .await
            .unwrap_err();
        assert!(matches!(error, ExecutionError::Archive(_)), "{error:?}");
        assert_eq!(
            fixture.manager.status(&handle.workspace_id).unwrap().status,
            WorkspaceStatus::Failed
        );
        let head = StdCommand::new("git")
            .args([
                "-C",
                fixture.repository.to_str().unwrap(),
                "rev-parse",
                "HEAD",
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&head.stdout).trim(), base);
        let status = StdCommand::new("git")
            .args([
                "-C",
                fixture.repository.to_str().unwrap(),
                "status",
                "--porcelain",
            ])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&status.stdout).trim().is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn path_replacement_during_execution_fails_closed() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let repository = fixture.repository.to_string_lossy().into_owned();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "replace-race".into(),
                repository,
                base_commit: base,
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
                generation: 1,
            })
            .await
            .unwrap();
        let state_path = fixture
            .root
            .join("state")
            .join("workspace-replace-race.json");
        let workspace_id = handle.workspace_id.clone();
        let input = ExecuteWorkspace {
            image: "test/image:1".into(),
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                "sleep 1; printf 'candidate\\n' > result.txt".into(),
            ],
            timeout_secs: 30,
        };
        let execute = fixture.manager.execute(
            &workspace_id,
            handle.generation,
            &input,
            Duration::from_secs(60),
        );
        let replace = async {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                if let Ok(bytes) = fs::read(&state_path)
                    && let Ok(value) = serde_json::from_slice::<WorkspaceRecord>(&bytes)
                    && value.status == WorkspaceStatus::Running
                {
                    let moved = PathBuf::from(format!("{}-moved", value.worktree));
                    fs::rename(&value.worktree, &moved).unwrap();
                    fs::create_dir(&value.worktree).unwrap();
                    fs::write(Path::new(&value.worktree).join("decoy.txt"), "decoy\\n").unwrap();
                    return value;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "never reached RUNNING"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let (result, record) = tokio::join!(execute, replace);
        assert!(result.is_err(), "path replacement must fail closed");
        assert_eq!(
            fs::read_to_string(Path::new(&record.worktree).join("decoy.txt")).unwrap(),
            "decoy\\n"
        );
        assert_eq!(
            fixture.manager.status(&handle.workspace_id).unwrap().status,
            WorkspaceStatus::Failed
        );
    }

    #[test]
    fn podman_arguments_mount_only_the_named_volume() {
        let backend =
            RootlessPodmanVolumes::new(["alpine:3.20".to_owned()], ResourceOwner::Supervisor)
                .unwrap();
        let volume = format!("factory-ws-{}", Uuid::new_v4());
        let container = format!("factory-exec-{}", Uuid::new_v4());
        let args = backend
            .container_args(
                &volume,
                "alpine:3.20",
                &["/bin/echo".into(), "hello".into()],
                Duration::from_secs(30),
                &container,
            )
            .unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().into())
            .collect();
        for required in [
            "--network=none".to_owned(),
            "--read-only".to_owned(),
            "--cap-drop=all".to_owned(),
            "--security-opt=no-new-privileges".to_owned(),
            "--userns=keep-id".to_owned(),
            format!("--volume={volume}:/workspace:rw"),
        ] {
            assert!(args.contains(&required), "missing {required}");
        }
        assert_eq!(
            args.iter()
                .filter(|arg| arg.starts_with("--volume="))
                .count(),
            1
        );
        assert!(
            args.iter().all(
                |arg| !arg.starts_with("--volume=/") || arg.starts_with("--volume=factory-ws-")
            )
        );
        assert!(!args.iter().any(|arg| arg == "--privileged"
            || arg == "--network=host"
            || arg.contains("podman.sock")));
    }

    #[tokio::test]
    async fn dependency_acquisition_does_not_serialize_other_workspaces() {
        let root = std::env::temp_dir().join(format!(
            "factory-execution-deps-concurrency-{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&root).unwrap();
        let repository = root.join("repo");
        fs::create_dir(&repository).unwrap();
        git_test(&repository, &["init", "-q"]);
        git_test(
            &repository,
            &["config", "user.email", "test@example.invalid"],
        );
        git_test(&repository, &["config", "user.name", "Test"]);
        fs::write(repository.join("seed.txt"), "base\n").unwrap();
        git_test(&repository, &["add", "seed.txt"]);
        git_test(&repository, &["commit", "-qm", "base"]);
        let base = String::from_utf8(
            StdCommand::new("git")
                .args(["-C", repository.to_str().unwrap(), "rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        let volume_root = root.join("volumes");
        fs::create_dir(&volume_root).unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let manager = Arc::new(
            WorkspaceManager::new(
                root.join("work"),
                root.join("state"),
                [repository.clone()],
                LocalBackend::with_dependency_barrier(volume_root, barrier),
            )
            .unwrap(),
        );
        let mut handles = Vec::new();
        for attempt in ["attempt-a", "attempt-b"] {
            handles.push(
                manager
                    .allocate(&WorkspaceAllocation {
                        attempt_id: attempt.into(),
                        repository: repository.to_string_lossy().into_owned(),
                        base_commit: base.clone(),
                        generation: 1,
                        action_spec_sha256: "a".repeat(64),
                        attempt_grant: String::new(),
                    })
                    .await
                    .unwrap(),
            );
        }
        let request = crate::dependency_service::DependencyAcquireRequest {
            adapter: "cargo".into(),
            workdir: ".".into(),
            lockfile_path: "Cargo.lock".into(),
            lockfile_sha256: "a".repeat(64),
            vendor_path: "vendor".into(),
            registry: "sparse+https://index.crates.io/".into(),
            timeout_secs: 60,
        };
        let first = tokio::spawn({
            let manager = manager.clone();
            let workspace = handles[0].workspace_id.clone();
            let generation = handles[0].generation;
            let request = request.clone();
            async move {
                manager
                    .acquire_dependencies(&workspace, generation, &request)
                    .await
            }
        });
        let second = tokio::spawn({
            let manager = manager.clone();
            let workspace = handles[1].workspace_id.clone();
            let generation = handles[1].generation;
            let request = request.clone();
            async move {
                manager
                    .acquire_dependencies(&workspace, generation, &request)
                    .await
            }
        });
        let (first, second) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(first, second)
        })
        .await
        .expect("both dependency acquisitions should reach the backend concurrently");
        assert!(first.unwrap().is_ok());
        assert!(second.unwrap().is_ok());
        for handle in &handles {
            let worktree = manager.status(&handle.workspace_id).unwrap();
            assert_eq!(worktree.status, WorkspaceStatus::Allocated);
        }
        drop(manager);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn workspace_read_list_grep_enforce_scope_exclusions_symlinks_and_bounds() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "read-sandbox".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base,
                generation: 1,
                action_spec_sha256: "a".repeat(64),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        fixture
            .manager
            .write_files(
                &handle.workspace_id,
                handle.generation,
                &WriteFilesRequest {
                    allowed_paths: vec!["src".into()],
                    excluded_paths: Vec::new(),
                    files: vec![
                        AppliedFile {
                            path: "src/lib.rs".into(),
                            content: "fn hello() {}\nneedle line\n".into(),
                        },
                        AppliedFile {
                            path: "src/sub/data.txt".into(),
                            content: "needle in sub\n".into(),
                        },
                        AppliedFile {
                            path: "src/generated/out.rs".into(),
                            content: "needle generated\n".into(),
                        },
                    ],
                    reset: false,
                },
            )
            .await
            .unwrap();
        let allowed = vec!["src".to_string()];
        let excluded = vec!["src/generated".to_string()];
        let read = |path: &str| ReadFileRequest {
            allowed_paths: allowed.clone(),
            excluded_paths: excluded.clone(),
            path: path.into(),
        };
        let result = fixture
            .manager
            .read_file(&handle.workspace_id, handle.generation, &read("src/lib.rs"))
            .await
            .unwrap();
        assert!(result.content.contains("needle line"));
        assert!(!result.truncated);
        for unsafe_path in [
            "docs/guide.md",
            "../escape",
            "/etc/passwd",
            "src/generated/out.rs",
            "src/secrets/key.txt",
        ] {
            assert!(
                fixture
                    .manager
                    .read_file(&handle.workspace_id, handle.generation, &read(unsafe_path))
                    .await
                    .is_err(),
                "{unsafe_path} must be refused"
            );
        }

        let list = |path: &str| ListDirRequest {
            allowed_paths: allowed.clone(),
            excluded_paths: excluded.clone(),
            path: path.into(),
        };
        let listing = fixture
            .manager
            .list_dir(&handle.workspace_id, handle.generation, &list("src"))
            .await
            .unwrap();
        let names = listing
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["lib.rs", "sub"]);
        assert!(
            fixture
                .manager
                .list_dir(&handle.workspace_id, handle.generation, &list("."))
                .await
                .is_err()
        );

        let grep = |path: &str, query: &str| GrepRequest {
            allowed_paths: allowed.clone(),
            excluded_paths: excluded.clone(),
            path: path.into(),
            query: query.into(),
        };
        let found = fixture
            .manager
            .grep(
                &handle.workspace_id,
                handle.generation,
                &grep("src", "needle"),
            )
            .await
            .unwrap();
        assert_eq!(found.files_scanned, 2);
        assert_eq!(found.matches.len(), 2);
        assert!(
            found
                .matches
                .iter()
                .all(|entry| entry.path.starts_with("src/"))
        );
        assert!(
            fixture
                .manager
                .grep(&handle.workspace_id, handle.generation, &grep("src", ""))
                .await
                .is_err()
        );
        assert!(
            fixture
                .manager
                .grep(
                    &handle.workspace_id,
                    handle.generation,
                    &grep("src/generated", "needle")
                )
                .await
                .is_err()
        );

        let record = fixture
            .manager
            .load_record("read-sandbox")
            .unwrap()
            .unwrap();
        let worktree = PathBuf::from(&record.worktree);
        fs::write(fixture.root.join("outside.txt"), "needle outside\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            fixture.root.join("outside.txt"),
            worktree.join("src/link.txt"),
        )
        .unwrap();
        assert!(
            fixture
                .manager
                .read_file(
                    &handle.workspace_id,
                    handle.generation,
                    &read("src/link.txt")
                )
                .await
                .is_err()
        );
        let listing = fixture
            .manager
            .list_dir(&handle.workspace_id, handle.generation, &list("src"))
            .await
            .unwrap();
        assert!(
            listing
                .entries
                .iter()
                .any(|entry| entry.name == "link.txt" && entry.kind == "symlink")
        );
        let found = fixture
            .manager
            .grep(
                &handle.workspace_id,
                handle.generation,
                &grep("src", "outside"),
            )
            .await
            .unwrap();
        assert!(
            found.matches.is_empty(),
            "grep must never follow symlinks out"
        );
        let large = "x".repeat(MAX_WORKSPACE_READ_BYTES + 32);
        fs::write(worktree.join("src/large.txt"), &large).unwrap();
        let result = fixture
            .manager
            .read_file(
                &handle.workspace_id,
                handle.generation,
                &read("src/large.txt"),
            )
            .await
            .unwrap();
        assert!(result.truncated);
        assert_eq!(result.bytes, MAX_WORKSPACE_READ_BYTES);
    }

    #[tokio::test]
    async fn workspace_patch_delete_rename_are_bounded_and_feed_candidate_diff() {
        let fixture = Fixture::new();
        let base = fixture.base();
        let handle = fixture
            .manager
            .allocate(&WorkspaceAllocation {
                attempt_id: "mutate-sandbox".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base.clone(),
                generation: 1,
                action_spec_sha256: "a".repeat(64),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        fixture
            .manager
            .write_files(
                &handle.workspace_id,
                handle.generation,
                &WriteFilesRequest {
                    allowed_paths: vec!["src".into()],
                    excluded_paths: vec!["generated".into()],
                    files: vec![
                        AppliedFile {
                            path: "src/lib.rs".into(),
                            content: "alpha\nbeta\nbeta\n".into(),
                        },
                        AppliedFile {
                            path: "src/other.txt".into(),
                            content: "delete me\n".into(),
                        },
                        AppliedFile {
                            path: "src/sub/nested.txt".into(),
                            content: "nested\n".into(),
                        },
                    ],
                    reset: false,
                },
            )
            .await
            .unwrap();
        let patch = |path: &str, edits: Vec<crate::tool_registry::PatchEdit>| PatchFileRequest {
            allowed_paths: vec!["src".into()],
            excluded_paths: vec!["generated".into()],
            path: path.into(),
            edits,
        };
        let applied = fixture
            .manager
            .patch_file(
                &handle.workspace_id,
                handle.generation,
                &patch(
                    "src/lib.rs",
                    vec![crate::tool_registry::PatchEdit {
                        old_text: "alpha".into(),
                        new_text: "ALPHA".into(),
                    }],
                ),
            )
            .await
            .unwrap();
        assert_eq!(applied.bytes_written, "ALPHA\nbeta\nbeta\n".len());
        assert_eq!(
            fixture
                .manager
                .read_file(
                    &handle.workspace_id,
                    handle.generation,
                    &ReadFileRequest {
                        allowed_paths: vec!["src".into()],
                        excluded_paths: vec!["generated".into()],
                        path: "src/lib.rs".into(),
                    }
                )
                .await
                .unwrap()
                .content,
            "ALPHA\nbeta\nbeta\n"
        );
        assert!(
            fixture
                .manager
                .patch_file(
                    &handle.workspace_id,
                    handle.generation,
                    &patch(
                        "src/lib.rs",
                        vec![crate::tool_registry::PatchEdit {
                            old_text: "beta".into(),
                            new_text: "BETA".into(),
                        }],
                    ),
                )
                .await
                .is_err(),
            "ambiguous hunks must be refused"
        );
        assert!(
            fixture
                .manager
                .patch_file(
                    &handle.workspace_id,
                    handle.generation,
                    &patch(
                        "src/lib.rs",
                        vec![crate::tool_registry::PatchEdit {
                            old_text: "missing".into(),
                            new_text: "x".into(),
                        }],
                    ),
                )
                .await
                .is_err()
        );
        assert!(
            fixture
                .manager
                .patch_file(
                    &handle.workspace_id,
                    handle.generation,
                    &patch(
                        "src/lib.rs",
                        vec![
                            crate::tool_registry::PatchEdit {
                                old_text: "ALPHA".into(),
                                new_text: "one".into(),
                            },
                            crate::tool_registry::PatchEdit {
                                old_text: "ALPHA".into(),
                                new_text: "two".into(),
                            },
                        ],
                    ),
                )
                .await
                .is_err(),
            "duplicate overlapping hunks must be refused"
        );
        assert!(
            fixture
                .manager
                .patch_file(
                    &handle.workspace_id,
                    handle.generation,
                    &patch(
                        "docs/outside.md",
                        vec![crate::tool_registry::PatchEdit {
                            old_text: "x".into(),
                            new_text: "y".into(),
                        }],
                    ),
                )
                .await
                .is_err()
        );

        let delete = |path: &str| DeleteFileRequest {
            allowed_paths: vec!["src".into()],
            excluded_paths: vec!["generated".into()],
            path: path.into(),
        };
        fixture
            .manager
            .delete_file(
                &handle.workspace_id,
                handle.generation,
                &delete("src/other.txt"),
            )
            .await
            .unwrap();
        assert!(
            fixture
                .manager
                .delete_file(
                    &handle.workspace_id,
                    handle.generation,
                    &delete("src/other.txt")
                )
                .await
                .is_err()
        );
        assert!(
            fixture
                .manager
                .delete_file(&handle.workspace_id, handle.generation, &delete("src/sub"))
                .await
                .is_err(),
            "delete must not recursively remove a directory"
        );

        let rename = |from: &str, to: &str| RenameFileRequest {
            allowed_paths: vec!["src".into()],
            excluded_paths: vec!["generated".into()],
            from: from.into(),
            to: to.into(),
        };
        fixture
            .manager
            .rename_file(
                &handle.workspace_id,
                handle.generation,
                &rename("src/lib.rs", "src/moved.rs"),
            )
            .await
            .unwrap();
        assert!(
            fixture
                .manager
                .read_file(
                    &handle.workspace_id,
                    handle.generation,
                    &ReadFileRequest {
                        allowed_paths: vec!["src".into()],
                        excluded_paths: vec!["generated".into()],
                        path: "src/moved.rs".into(),
                    }
                )
                .await
                .unwrap()
                .content
                .starts_with("ALPHA")
        );
        assert!(
            fixture
                .manager
                .rename_file(
                    &handle.workspace_id,
                    handle.generation,
                    &rename("src/moved.rs", "src/moved.rs")
                )
                .await
                .is_err()
        );
        assert!(
            fixture
                .manager
                .rename_file(
                    &handle.workspace_id,
                    handle.generation,
                    &rename("src/moved.rs", "docs/out.md")
                )
                .await
                .is_err()
        );
        assert!(
            fixture
                .manager
                .rename_file(
                    &handle.workspace_id,
                    handle.generation,
                    &rename("src/moved.rs", "src/secrets/key.txt")
                )
                .await
                .is_err()
        );
        let candidate = fixture
            .manager
            .finalize_workspace(&handle.workspace_id, handle.generation)
            .await
            .unwrap();
        let changed =
            crate::workspace::changed_paths(&fixture.repository, &base, &candidate.commit_sha)
                .unwrap();
        assert!(changed.contains(&"src/moved.rs".to_string()));
        assert!(!changed.contains(&"src/other.txt".to_string()));
    }
}
