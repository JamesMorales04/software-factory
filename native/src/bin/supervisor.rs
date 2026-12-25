//! Trusted local Sandbox Supervisor HTTP service.
//!
//! This is a candidate `TRUSTED_LOCAL` boundary, not certified isolation. It
//! owns durable per-Attempt Git worktrees and executes project code only in an
//! allowlisted rootless Podman image with a named volume. No host workspace
//! pathname is passed to Podman, so replacing the host path cannot redirect the
//! sandbox mount. The service never exposes the Podman socket, provider
//! credentials, Core tokens or host HOME. Failures are closed.

use std::{
    collections::{BTreeSet, HashMap},
    env,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use factory_native::{
    execution::{
        ApplyFilesRequest, BoundedOutput, BrokerVolumes, DeleteFileRequest, ExecuteWorkspace,
        ExecutionError, GrepRequest, ListDirRequest, MAX_EXECUTION_RUNTIME, PatchFileRequest,
        ReadFileRequest, ReconcileReport, RenameFileRequest, RootlessPodmanVolumes, ToolRunRequest,
        VolumeBackend, WorkspaceAllocation, WorkspaceManager, WriteFilesRequest,
    },
    runtime_broker::{
        BrokerError, EnvironmentCheckExecutionRequest, EnvironmentCheckRequest,
        MAX_ENVIRONMENT_REQUEST_BYTES, ManagedResources, ResourceOwner, RuntimeBrokerClient,
    },
    secure_compare::constant_time_eq,
    workspace::WorkspaceError,
    workspace_archive::ArchiveError,
};
use serde_json::json;

const DEFAULT_BIND: &str = "127.0.0.1:8766";
const MIN_TOKEN_BYTES: usize = 32;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_ARGV_ITEMS: usize = 256;
const MAX_ARG_BYTES: usize = 16 * 1024;
const MAX_ARGV_BYTES: usize = 64 * 1024;

const OTHER_SECRET_VARIABLES: [&str; 6] = [
    "FACTORY_WORKER_BOOTSTRAP_TOKEN",
    "FACTORY_WORKER_REGISTRATION_KEY",
    "FACTORY_VERIFIER_TOKEN",
    "FACTORY_REVIEWER_TOKEN",
    "FACTORY_SUPERVISOR_TOKEN",
    "FACTORY_SUPERVISOR_WORKER_TOKEN",
];

enum SupervisorBackend {
    Podman(RootlessPodmanVolumes),
    Broker(BrokerVolumes),
    #[cfg(debug_assertions)]
    Local(LocalVolumeBackend),
}

impl VolumeBackend for SupervisorBackend {
    fn owner(&self) -> ResourceOwner {
        match self {
            Self::Podman(backend) => backend.owner(),
            Self::Broker(backend) => backend.owner(),
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.owner(),
        }
    }
    async fn create_volume(&self, name: &str, workspace_id: &str) -> Result<(), ExecutionError> {
        match self {
            Self::Podman(backend) => backend.create_volume(name, workspace_id).await,
            Self::Broker(backend) => backend.create_volume(name, workspace_id).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.create_volume(name, workspace_id).await,
        }
    }
    async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
        match self {
            Self::Podman(backend) => backend.remove_volume(name).await,
            Self::Broker(backend) => backend.remove_volume(name).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.remove_volume(name).await,
        }
    }
    async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
        match self {
            Self::Podman(backend) => backend.import_volume(name, bytes).await,
            Self::Broker(backend) => backend.import_volume(name, bytes).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.import_volume(name, bytes).await,
        }
    }
    async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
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
    ) -> Result<BoundedOutput, ExecutionError> {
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
    ) -> Result<factory_native::dependency_service::DependencyAcquireReceipt, ExecutionError> {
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
    async fn remove_container(&self, name: &str) -> Result<(), ExecutionError> {
        match self {
            Self::Podman(backend) => backend.remove_container(name).await,
            Self::Broker(backend) => backend.remove_container(name).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.remove_container(name).await,
        }
    }

    async fn cancel_environment_check(
        &self,
        volume: &str,
        check_token: &str,
    ) -> Result<bool, ExecutionError> {
        match self {
            Self::Podman(backend) => backend.cancel_environment_check(volume, check_token).await,
            Self::Broker(backend) => backend.cancel_environment_check(volume, check_token).await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.cancel_environment_check(volume, check_token).await,
        }
    }
    async fn list_managed(&self) -> Result<Option<ManagedResources>, ExecutionError> {
        match self {
            Self::Podman(backend) => backend.list_managed().await,
            Self::Broker(backend) => backend.list_managed().await,
            #[cfg(debug_assertions)]
            Self::Local(backend) => backend.list_managed().await,
        }
    }
}

#[cfg(debug_assertions)]
struct LocalVolumeBackend {
    root: PathBuf,
    volumes: std::sync::Mutex<std::collections::HashMap<String, PathBuf>>,
    meta: std::sync::Mutex<
        std::collections::HashMap<String, factory_native::runtime_broker::ManagedResource>,
    >,
}

#[cfg(debug_assertions)]
impl LocalVolumeBackend {
    fn new(root: PathBuf) -> Result<Self, ExecutionError> {
        std::fs::create_dir_all(&root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self {
            root,
            volumes: std::sync::Mutex::new(std::collections::HashMap::new()),
            meta: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }

    fn path(&self, name: &str) -> Result<PathBuf, ExecutionError> {
        self.volumes
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .ok_or_else(|| ExecutionError::Volume("missing test volume".into()))
    }
}

#[cfg(debug_assertions)]
impl VolumeBackend for LocalVolumeBackend {
    fn owner(&self) -> ResourceOwner {
        ResourceOwner::Supervisor
    }
    async fn create_volume(&self, name: &str, workspace_id: &str) -> Result<(), ExecutionError> {
        if let Some(existing) = self.meta.lock().unwrap().get(name).cloned() {
            let same_owner = existing.owner.as_deref() == Some(ResourceOwner::Supervisor.as_str());
            let same_workspace = existing.workspace.as_deref() == Some(workspace_id);
            let legacy = !workspace_id.is_empty()
                && same_workspace
                && existing.owner.as_deref().is_none_or(str::is_empty);
            if !(legacy || (same_owner && same_workspace)) {
                return Err(ExecutionError::Conflict);
            }
        }
        let path = self.root.join(name);
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir(&path)?;
        self.volumes.lock().unwrap().insert(name.into(), path);
        self.meta.lock().unwrap().insert(
            name.into(),
            factory_native::runtime_broker::ManagedResource {
                name: name.into(),
                workspace: Some(workspace_id.to_owned()),
                owner: Some(ResourceOwner::Supervisor.as_str().to_owned()),
            },
        );
        Ok(())
    }
    async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
        if let Some(existing) = self.meta.lock().unwrap().get(name)
            && existing.owner.as_deref() != Some(ResourceOwner::Supervisor.as_str())
        {
            return Err(ExecutionError::Conflict);
        }
        self.meta.lock().unwrap().remove(name);
        if let Some(path) = self.volumes.lock().unwrap().remove(name) {
            let _ = std::fs::remove_dir_all(path);
        }
        Ok(())
    }
    async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
        let path = self.path(name)?;
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        factory_native::workspace_archive::extract(bytes, &path)?;
        self.volumes.lock().unwrap().insert(name.into(), path);
        Ok(())
    }
    async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
        Ok(factory_native::workspace_archive::snapshot(&self.path(name)?)?.bytes)
    }
    async fn run(
        &self,
        volume: &str,
        _container: &str,
        _image: &str,
        argv: &[String],
        timeout: Duration,
    ) -> Result<BoundedOutput, ExecutionError> {
        let path = self.path(volume)?;
        let argv = argv.to_vec();
        let output = tokio::time::timeout(
            timeout,
            tokio::task::spawn_blocking(move || {
                std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .current_dir(path)
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin")
                    .env("HOME", "/tmp")
                    .output()
            }),
        )
        .await
        .map_err(|_| ExecutionError::Volume("local test execution timed out".into()))?
        .map_err(|error| ExecutionError::Volume(format!("local test runner: {error}")))??;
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
    ) -> Result<factory_native::dependency_service::DependencyAcquireReceipt, ExecutionError> {
        Err(ExecutionError::Dependency(
            "local Supervisor backend does not support dependency acquisition".into(),
        ))
    }
    async fn remove_container(&self, _name: &str) -> Result<(), ExecutionError> {
        Ok(())
    }
    async fn list_managed(&self) -> Result<Option<ManagedResources>, ExecutionError> {
        let mut volumes: Vec<_> = self.meta.lock().unwrap().values().cloned().collect();
        volumes.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(Some(ManagedResources {
            volumes,
            containers: Vec::new(),
        }))
    }
}

#[derive(Clone)]
struct EnvironmentBuilderAllowlist {
    image: String,
    digest_file: PathBuf,
}

impl EnvironmentBuilderAllowlist {
    fn from_environment() -> Option<Self> {
        let image = env::var("FACTORY_SUPERVISOR_ENVIRONMENT_BUILDER_IMAGE")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())?;
        let digest_file = env::var("FACTORY_SUPERVISOR_ENVIRONMENT_BUILDER_DIGEST_FILE")
            .ok()
            .map(PathBuf::from)?;
        if !digest_file.is_absolute() {
            return None;
        }
        Some(Self { image, digest_file })
    }

    fn validate(&self, image: &str, digest: &str) -> Result<(), (StatusCode, String, String)> {
        if image != self.image {
            return Err((
                StatusCode::BAD_REQUEST,
                "ENVIRONMENT_HASH_MISMATCH".into(),
                "the requested image is not the configured environment builder".into(),
            ));
        }
        let configured = std::fs::read_to_string(&self.digest_file)
            .map_err(|_| {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "ENVIRONMENT_BUILDER_UNAVAILABLE".into(),
                    "the environment builder digest is unavailable".into(),
                )
            })?
            .trim()
            .to_owned();
        if !configured.eq_ignore_ascii_case(digest) {
            return Err((
                StatusCode::BAD_REQUEST,
                "ENVIRONMENT_HASH_MISMATCH".into(),
                "the requested digest is not the configured environment builder".into(),
            ));
        }
        Ok(())
    }
}

struct App<B: factory_native::execution::VolumeBackend> {
    /// Operator/admin credential for `/v1/reconcile` only.
    admin_token: String,
    /// Worker credential for allocation and Worker operation endpoints.
    worker_token: String,
    manager: WorkspaceManager<B>,
    max_runtime: Duration,
    allowed_images: BTreeSet<String>,
    project_roots: Vec<PathBuf>,
    workspace_root: PathBuf,
    attempt_grant_key: Vec<u8>,
    capability_key: Vec<u8>,
    operation_nonces: Mutex<HashMap<String, i64>>,
    core_url: reqwest::Url,
    environment_broker: Option<RuntimeBrokerClient>,
    environment_builder: Option<EnvironmentBuilderAllowlist>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("factory_native=info,factory_supervisor=info")
            }),
        )
        .with_writer(factory_native::telemetry::RedactingMakeWriter)
        .init();
    let admin_token = factory_native::secrets::required("FACTORY_SUPERVISOR_TOKEN")?;
    let worker_token = factory_native::secrets::required("FACTORY_SUPERVISOR_WORKER_TOKEN")?;
    validate_supervisor_tokens(&admin_token, &worker_token)?;
    ensure_distinct_from_other_roles("FACTORY_SUPERVISOR_TOKEN", &admin_token)?;
    ensure_distinct_from_other_roles("FACTORY_SUPERVISOR_WORKER_TOKEN", &worker_token)?;
    factory_native::telemetry::register_secret(&admin_token);
    factory_native::telemetry::register_secret(&worker_token);
    let attempt_grant_key = factory_native::secrets::required("FACTORY_ATTEMPT_GRANT_KEY")?;
    let capability_key = factory_native::secrets::required("FACTORY_SUPERVISOR_CAPABILITY_KEY")?;
    if attempt_grant_key.len() < factory_native::attempt_grant::MIN_KEY_BYTES
        || capability_key.len() < factory_native::attempt_grant::MIN_KEY_BYTES
    {
        return Err("Attempt grant and capability keys must be at least 32 bytes".into());
    }
    factory_native::telemetry::register_secret(&attempt_grant_key);
    factory_native::telemetry::register_secret(&capability_key);
    let container_mode = env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
    let core_url = factory_native::service_network::validate_http_origin(
        &env::var("FACTORY_CORE_URL").map_err(|_| "FACTORY_CORE_URL required")?,
        "FACTORY_CORE_URL",
        container_mode,
        &["core-control"],
    )?;
    let workspace_root = required_path("FACTORY_SUPERVISOR_WORKSPACE_ROOT")?;
    let state_root = required_path("FACTORY_SUPERVISOR_STATE_ROOT")?;
    let images = parse_images(
        &env::var("FACTORY_SUPERVISOR_IMAGES").map_err(|_| "FACTORY_SUPERVISOR_IMAGES required")?,
    )?;
    let project_roots = parse_project_roots(
        &env::var("FACTORY_SUPERVISOR_PROJECT_ROOTS")
            .map_err(|_| "FACTORY_SUPERVISOR_PROJECT_ROOTS required")?,
    )?;
    let max_runtime = match env::var("FACTORY_SUPERVISOR_MAX_RUNTIME_SECS") {
        Ok(value) => Duration::from_secs(value.parse::<u64>()?),
        Err(_) => MAX_EXECUTION_RUNTIME,
    };
    if max_runtime < Duration::from_secs(1) || max_runtime > MAX_EXECUTION_RUNTIME {
        return Err("FACTORY_SUPERVISOR_MAX_RUNTIME_SECS is outside the allowed bound".into());
    }
    let broker_url = env::var("FACTORY_RUNTIME_BROKER_URL").ok();
    let broker_token = factory_native::secrets::optional("FACTORY_RUNTIME_BROKER_TOKEN")?;
    let backend = if env::var("FACTORY_SUPERVISOR_TEST_BACKEND").ok().as_deref() == Some("local") {
        if !cfg!(debug_assertions) {
            return Err("the local Supervisor backend is not available in release builds".into());
        }
        #[cfg(debug_assertions)]
        {
            SupervisorBackend::Local(LocalVolumeBackend::new(required_path(
                "FACTORY_SUPERVISOR_TEST_VOLUME_ROOT",
            )?)?)
        }
        #[cfg(not(debug_assertions))]
        unreachable!("release builds reject the local backend above")
    } else if let (Some(url), Some(token)) = (broker_url.as_deref(), broker_token.as_deref()) {
        let backend = BrokerVolumes::new(url, token.to_owned(), ResourceOwner::Supervisor)?;
        backend.preflight().await?;
        SupervisorBackend::Broker(backend)
    } else if broker_url.is_some() || broker_token.is_some() {
        return Err(
            "FACTORY_RUNTIME_BROKER_URL and FACTORY_RUNTIME_BROKER_TOKEN must be set together"
                .into(),
        );
    } else if container_mode {
        return Err(
            "containerized Supervisor requires FACTORY_RUNTIME_BROKER_URL and FACTORY_RUNTIME_BROKER_TOKEN"
                .into(),
        );
    } else {
        let backend =
            RootlessPodmanVolumes::new(images.iter().cloned(), ResourceOwner::Supervisor)?;
        backend.preflight().await?;
        SupervisorBackend::Podman(backend)
    };
    let manager =
        WorkspaceManager::new(&workspace_root, &state_root, project_roots.clone(), backend)?;
    let report = manager.reconcile().await?;
    log_reconcile(&report);
    let environment_broker = match (broker_url.as_deref(), broker_token.as_deref()) {
        (Some(url), Some(token)) => Some(RuntimeBrokerClient::new(
            url,
            token.to_owned(),
            ResourceOwner::Supervisor,
        )?),
        _ => None,
    };
    let environment_builder = EnvironmentBuilderAllowlist::from_environment();
    let bind = env::var("FACTORY_SUPERVISOR_BIND").unwrap_or_else(|_| DEFAULT_BIND.into());
    let addr = factory_native::service_network::validate_bind(&bind, container_mode)?;
    let app = Arc::new(App {
        admin_token,
        worker_token,
        manager,
        max_runtime,
        allowed_images: images,
        project_roots,
        workspace_root,
        attempt_grant_key: attempt_grant_key.into_bytes(),
        capability_key: capability_key.into_bytes(),
        operation_nonces: Mutex::new(HashMap::new()),
        core_url,
        environment_broker,
        environment_builder,
    });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "Factory sandbox supervisor listening");
    axum::serve(listener, build_router(app)).await?;
    Ok(())
}

fn build_router<B: factory_native::execution::VolumeBackend + 'static>(app: Arc<App<B>>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/workspaces", post(allocate))
        .route("/v1/workspaces/{workspace_id}", get(status).delete(cleanup))
        .route("/v1/workspaces/{workspace_id}/execute", post(execute))
        .route("/v1/workspaces/{workspace_id}/apply", post(apply_files))
        .route("/v1/workspaces/{workspace_id}/write", post(write_files))
        .route("/v1/workspaces/{workspace_id}/read", post(read_file))
        .route("/v1/workspaces/{workspace_id}/list", post(list_dir))
        .route("/v1/workspaces/{workspace_id}/grep", post(grep_files))
        .route("/v1/workspaces/{workspace_id}/patch", post(patch_file))
        .route("/v1/workspaces/{workspace_id}/delete", post(delete_file))
        .route("/v1/workspaces/{workspace_id}/rename", post(rename_file))
        .route("/v1/workspaces/{workspace_id}/run", post(run_tool))
        .route(
            "/v1/workspaces/{workspace_id}/environment-check",
            post(environment_check).layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            "/v1/workspaces/{workspace_id}/dependencies",
            post(acquire_dependencies),
        )
        .route("/v1/workspaces/{workspace_id}/finalize", post(finalize))
        .route("/v1/integrate", post(integrate))
        .route("/v1/reconcile", post(reconcile))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(app)
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "healthy": true,
        "isolation_certified": false,
        "mount": "named-volume",
        "host_workspace_mounted": false
    }))
}

fn log_reconcile(report: &ReconcileReport) {
    tracing::info!(
        recovered_running = report.recovered_running,
        removed_records = report.removed_records,
        removed_orphan_volumes = report.removed_orphan_volumes,
        removed_orphan_containers = report.removed_orphan_containers,
        preserved_managed = report.preserved_managed,
        cleanup_failures = report.cleanup_failures,
        sweep_supported = report.sweep_supported,
        "workspace reconciliation finished"
    );
    if let Some(error) = &report.sweep_error {
        tracing::warn!(%error, "managed resource sweep did not complete");
    }
}

async fn allocate<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Json(input): Json<WorkspaceAllocation>,
) -> Response {
    if !authorized(&headers, &app.worker_token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if let Err(message) = verify_allocation_grant(&app, &input) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": message}))).into_response();
    }
    match app.manager.allocate(&input).await {
        Ok(mut handle) => {
            match factory_native::attempt_grant::workspace_capability(
                &app.capability_key,
                &handle.workspace_id,
                &handle.attempt_id,
                handle.generation,
                handle.capability_expires_at_ms,
            ) {
                Ok(capability) => {
                    handle.capability = capability;
                    (StatusCode::CREATED, Json(handle)).into_response()
                }
                Err(message) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": message})),
                )
                    .into_response(),
            }
        }
        Err(error) => execution_error(error),
    }
}

async fn execute<B: factory_native::execution::VolumeBackend + 'static>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<ExecuteWorkspace>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "image": &input.image,
        "argv": &input.argv,
        "timeout_secs": input.timeout_secs,
        "operation": "execute"
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if operation_grant(&headers, &app, &handle, "execute", &digest).is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Err(message) = validate_execute(&app, &input) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": message}))).into_response();
    }
    let Some(grant) = headers
        .get("x-factory-operation-grant")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let fence = spawn_operation_fence(
        app.clone(),
        Some((workspace_id.clone(), handle.generation)),
        grant,
    );
    let result = app
        .manager
        .execute(&workspace_id, handle.generation, &input, app.max_runtime)
        .await;
    fence.abort();
    match result {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn apply_files<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<ApplyFilesRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "files": &input.files,
        "operation": "apply"
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "apply", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut input = input;
    input.allowed_paths = grant.allowed_paths;
    input.excluded_paths = grant.excluded_paths;
    match app
        .manager
        .apply_files(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(candidate) => (StatusCode::OK, Json(candidate)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn write_files<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<WriteFilesRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "files": &input.files,
        "reset": input.reset
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "write", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut input = input;
    input.allowed_paths = grant.allowed_paths;
    input.excluded_paths = grant.excluded_paths;
    match app
        .manager
        .write_files(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(handle) => (StatusCode::OK, Json(handle)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn read_file<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<ReadFileRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "path": &input.path
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "read", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .read_file(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn list_dir<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<ListDirRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "path": &input.path
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "list", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .list_dir(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn grep_files<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<GrepRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "path": &input.path,
        "query": &input.query
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "grep", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .grep(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn patch_file<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<PatchFileRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "path": &input.path,
        "edits": &input.edits
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "patch", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .patch_file(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn delete_file<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<DeleteFileRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "path": &input.path
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "delete", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .delete_file(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn rename_file<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<RenameFileRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "from": &input.from,
        "to": &input.to
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "rename", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if input.allowed_paths != grant.allowed_paths || input.excluded_paths != grant.excluded_paths {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .rename_file(&workspace_id, handle.generation, &input)
        .await
    {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn run_tool<B: factory_native::execution::VolumeBackend + 'static>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<ToolRunRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "image": &input.image,
        "argv": &input.argv,
        "timeout_secs": input.timeout_secs
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "run", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if !grant.checks.iter().any(|check| check == &input.argv) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let allowed_paths = grant.allowed_paths.clone();
    if !app.allowed_images.contains(&input.image) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"image is not allowlisted"})),
        )
            .into_response();
    }
    if input.argv.is_empty() || input.argv.len() > MAX_ARGV_ITEMS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"invalid tool argv"})),
        )
            .into_response();
    }
    let mut total = 0usize;
    for argument in &input.argv {
        if argument.len() > MAX_ARG_BYTES || argument.as_bytes().contains(&0) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":"invalid tool argument"})),
            )
                .into_response();
        }
        total = total.saturating_add(argument.len());
    }
    if total > MAX_ARGV_BYTES
        || input.timeout_secs == 0
        || Duration::from_secs(input.timeout_secs) > app.max_runtime
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"tool request exceeds bounds"})),
        )
            .into_response();
    }
    let Some(grant) = headers
        .get("x-factory-operation-grant")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let fence = spawn_operation_fence(
        app.clone(),
        Some((workspace_id.clone(), handle.generation)),
        grant,
    );
    let result = app
        .manager
        .run_tool(&workspace_id, handle.generation, &input)
        .await;
    let discarded = app
        .manager
        .discard_outside_scope(&workspace_id, handle.generation, &allowed_paths)
        .await;
    fence.abort();
    if let Err(error) = discarded {
        return execution_error(error);
    }
    match result {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn environment_check<B: factory_native::execution::VolumeBackend + 'static>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<EnvironmentCheckExecutionRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if let Err(error) = input.check.validate_shape() {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": error}))).into_response();
    }
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "image": &input.image,
        "digest": &input.digest,
        "argv": &input.check.argv,
        "timeout_secs": input.check.timeout_secs
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant) = operation_grant(&headers, &app, &handle, "run", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if !grant.checks.iter().any(|check| check == &input.check.argv) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(grant_token) = headers
        .get("x-factory-operation-grant")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if Duration::from_secs(u64::from(input.check.timeout_secs)) > app.max_runtime {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"environment check timeout exceeds the supervisor bound"})),
        )
            .into_response();
    }
    let Some(builder) = &app.environment_builder else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "error": "the supervisor has no configured environment builder"
            })),
        )
            .into_response();
    };
    if let Err((status, code, message)) = builder.validate(&input.image, &input.digest) {
        return (status, Json(json!({"code": code, "error": message}))).into_response();
    }
    if app.environment_broker.is_none() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "error": "the supervisor has no runtime broker for environment checks"
            })),
        )
            .into_response();
    }
    let workspace_volume = match app.manager.workspace_volume(&workspace_id) {
        Ok(volume) => volume,
        Err(error) => return execution_error(error),
    };
    let check_token = uuid::Uuid::new_v4().to_string();
    let lease = match app
        .manager
        .begin_environment_check(
            &workspace_id,
            handle.generation,
            &workspace_volume,
            &check_token,
        )
        .await
    {
        Ok(lease) => lease,
        Err(error) => return execution_error(error),
    };
    // The registration must outlive this request future: a client that
    // disconnects mid-check can otherwise drop the only code path that removes
    // it, leaving an orphaned registration that blocks every newer generation.
    // The task therefore owns the lease, the broker call and the operation
    // fence, and the request only waits for its result. Dropping the request
    // closes the cancellation channel, which makes the task cancel the check
    // through the backend that owns it and release the registration only after
    // that backend confirms the check container is gone.
    let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let request = EnvironmentCheckRequest {
        schema_version: 1,
        image: input.image,
        digest: input.digest,
        plan: input.plan,
        spec: input.spec,
        receipt: input.receipt,
        check: input.check,
        workspace_volume,
        check_token,
        environment_revision_sha256: input.environment_revision_sha256,
        environment_revision_seq: input.environment_revision_seq,
        tool_store_paths: input.tool_store_paths,
    };
    let timeout = Duration::from_secs(u64::from(request.check.timeout_secs) + 180);
    let mut task = tokio::spawn(run_environment_check(
        app.clone(),
        lease,
        request,
        grant_token,
        cancel_rx,
        timeout,
    ));
    let _cancel_on_drop = cancel_tx;
    match (&mut task).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "the environment check task failed"})),
        )
            .into_response(),
    }
}

/// Marks the check lease orphaned if the owning task disappears without
/// finalizing it (panic or runtime abort). A registration that still exists
/// with the orphan flag set may be reclaimed by a newer generation only after
/// the backend that owns the check confirms there is no live check container.
///
/// The only path this guard cannot cover is a spawned task discarded before its
/// first poll. Tokio only drops a task that way while the runtime is shutting
/// down, and the registration is in-process state that disappears with the
/// Supervisor, so it cannot outlive that case.
struct OrphanCheckOnDrop(factory_native::execution::EnvironmentCheckLease);

impl Drop for OrphanCheckOnDrop {
    fn drop(&mut self) {
        self.0.mark_orphaned();
    }
}

fn environment_check_cancelled_response() -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({
            "code": "ENVIRONMENT_CHECK_CANCELLED",
            "error": "the environment check was cancelled or its operation grant was revoked"
        })),
    )
        .into_response()
}

/// Resolves when the requester signals cancellation or disappears.
async fn await_check_cancellation(cancel: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        if *cancel.borrow() {
            return;
        }
        if cancel.changed().await.is_err() {
            return;
        }
    }
}

/// Own the full lifecycle of one environment check: stage, broker call, fence
/// and finalization. The task, not the HTTP request, decides when the
/// registration is released.
async fn run_environment_check<B: factory_native::execution::VolumeBackend + 'static>(
    app: Arc<App<B>>,
    lease: factory_native::execution::EnvironmentCheckLease,
    request: EnvironmentCheckRequest,
    grant_token: String,
    mut cancel: tokio::sync::watch::Receiver<bool>,
    timeout: Duration,
) -> Response {
    let workspace_id = lease.workspace_id().to_owned();
    let generation = lease.generation();
    let _orphan_on_drop = OrphanCheckOnDrop(lease.clone());
    // Snapshot and replace the exact current worktree. `podman volume
    // import` merges into an existing volume, so the manager removes and
    // recreates it before importing; stale files cannot survive a check.
    if let Err(error) = app
        .manager
        .stage_workspace_for_check(&workspace_id, generation, Some(&lease))
        .await
    {
        let _ = app.manager.end_environment_check(&lease);
        return execution_error(error);
    }
    if lease.cancellation_requested() {
        let _ = app.manager.end_environment_check(&lease);
        return environment_check_cancelled_response();
    }
    // The fence revokes a builder check that outlives its operation grant.
    // `cancel_active` addresses the broker-owned check container by workspace
    // volume and token; the Supervisor never guesses a container name.
    let fence = spawn_operation_fence(
        app.clone(),
        Some((workspace_id.clone(), generation)),
        grant_token,
    );
    let Some(broker) = app.environment_broker.clone() else {
        fence.abort();
        let _ = fence.await;
        let _ = app.manager.end_environment_check(&lease);
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "error": "the supervisor has no runtime broker for environment checks"
            })),
        )
            .into_response();
    };
    // The broker future is only polled after the cancellation branch, so a
    // requester that vanishes before the check starts leaves no broker
    // operation to reconcile.
    let check = broker.environment_check(&request, timeout);
    tokio::pin!(check);
    let outcome = tokio::select! {
        biased;
        _ = await_check_cancellation(&mut cancel) => None,
        result = &mut check => Some(result),
    };
    fence.abort();
    let _ = fence.await;
    match outcome {
        None => {
            // The requester is gone. Only the backend that owns the check may
            // release the registration, and only after it confirms the check
            // container is gone. A failed confirmation leaves the registration
            // fail-closed; the lease guard marks it orphaned so a later
            // allocation can retry the same verification.
            if app.manager.cancel_environment_check(&lease).await.is_ok() {
                let _ = app.manager.end_environment_check(&lease);
            }
            environment_check_cancelled_response()
        }
        Some(Ok(result)) => {
            if app.manager.end_environment_check(&lease) {
                environment_check_cancelled_response()
            } else {
                (StatusCode::OK, Json(result)).into_response()
            }
        }
        Some(Err(error)) => {
            if app.manager.end_environment_check(&lease) {
                environment_check_cancelled_response()
            } else {
                broker_error_response(error)
            }
        }
    }
}

fn broker_error_response(error: BrokerError) -> Response {
    match error {
        BrokerError::RefusedCode {
            status,
            code,
            message,
        } => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            (status, Json(json!({"code": code, "error": message}))).into_response()
        }
        error => (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

async fn acquire_dependencies<B: factory_native::execution::VolumeBackend + 'static>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(input): Json<factory_native::dependency_service::DependencyAcquireRequest>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if let Err(message) = factory_native::dependency_service::validate_request_shape(&input) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": message}))).into_response();
    }
    let Ok(digest) = input.digest() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if operation_grant(&headers, &app, &handle, "dependencies", &digest).is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    let fence = spawn_operation_fence(
        app.clone(),
        Some((workspace_id.clone(), handle.generation)),
        headers
            .get("x-factory-operation-grant")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned(),
    );
    let result = app
        .manager
        .acquire_dependencies(&workspace_id, handle.generation, &input)
        .await;
    fence.abort();
    match result {
        Ok(receipt) => (StatusCode::OK, Json(receipt)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn finalize<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "operation": "finalize",
        "workspace_id": workspace_id
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if operation_grant(&headers, &app, &handle, "finalize", &digest).is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    match app
        .manager
        .finalize_workspace(&workspace_id, handle.generation)
        .await
    {
        Ok(candidate) => (StatusCode::OK, Json(candidate)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn status<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    if authorized_workspace(&headers, &app, &workspace_id).is_none() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match app.manager.status(&workspace_id) {
        Ok(handle) => (StatusCode::OK, Json(handle)).into_response(),
        Err(error) => execution_error(error),
    }
}

async fn cleanup<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    let Some(handle) = authorized_workspace(&headers, &app, &workspace_id) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match app.manager.cleanup(&workspace_id, handle.generation).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => execution_error(error),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct IntegrateRequest {
    repository: String,
    base_commit: String,
    candidate_commits: Vec<String>,
}

async fn integrate<B: factory_native::execution::VolumeBackend + 'static>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
    Json(input): Json<IntegrateRequest>,
) -> Response {
    if !authorized(&headers, &app.worker_token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(digest) = factory_native::attempt_grant::request_digest(&json!({
        "repository": &input.repository,
        "baseCommit": &input.base_commit,
        "candidateCommits": &input.candidate_commits,
        "operation": "integrate"
    })) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(grant_token) = header_text(&headers, "x-factory-operation-grant") else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Some(claims) = verify_operation_grant(&app, grant_token, "integrate", &digest) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if !consume_operation_nonce(&app, &claims) {
        return StatusCode::FORBIDDEN.into_response();
    }
    tracing::info!(base = %input.base_commit, candidates = input.candidate_commits.len(), "integration request");
    if input.candidate_commits.len() < 2 || input.candidate_commits.len() > 8 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"integration requires 2..=8 candidates"})),
        )
            .into_response();
    }
    let repository = match std::path::Path::new(&input.repository).canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error":error.to_string()})),
            )
                .into_response();
        }
    };
    if !app
        .project_roots
        .iter()
        .any(|root| repository.starts_with(root))
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"repository is outside configured project roots"})),
        )
            .into_response();
    }
    let workspace_root = app.workspace_root.clone();
    let base = input.base_commit;
    let candidates = input.candidate_commits;
    let fence = spawn_operation_fence(app.clone(), None, grant_token.to_owned());
    let result = tokio::task::spawn_blocking(move || {
        factory_native::workspace::integrate_candidates(
            &repository,
            &base,
            &candidates,
            &workspace_root,
        )
    })
    .await;
    fence.abort();
    match result {
        Ok(Ok(integrated)) => (StatusCode::OK, Json(integrated)).into_response(),
        Ok(Err(error)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":error.to_string()})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":error.to_string()})),
        )
            .into_response(),
    }
}

async fn reconcile<B: factory_native::execution::VolumeBackend>(
    State(app): State<Arc<App<B>>>,
    headers: HeaderMap,
) -> Response {
    if !authorized(&headers, &app.admin_token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match app.manager.reconcile().await {
        Ok(report) => {
            log_reconcile(&report);
            (StatusCode::OK, Json(report)).into_response()
        }
        Err(error) => execution_error(error),
    }
}

fn verify_allocation_grant<B: factory_native::execution::VolumeBackend>(
    app: &App<B>,
    input: &WorkspaceAllocation,
) -> Result<(), String> {
    let claims = factory_native::attempt_grant::AttemptGrantClaims {
        attempt_id: input.attempt_id.clone(),
        worker_id: String::new(),
        generation: 0,
        repository: input.repository.clone(),
        base_commit: input.base_commit.clone(),
        action_spec_sha256: input.action_spec_sha256.clone(),
        expires_at_ms: 0,
    };
    // The grant is verified against its own signed claims; the allocation fields
    // must match the signed attempt, repository, base commit and spec digest.
    let grant = factory_native::attempt_grant::parse(&input.attempt_grant)?;
    if grant.attempt_id != claims.attempt_id
        || grant.generation != input.generation
        || grant.repository != claims.repository
        || !grant.base_commit.eq_ignore_ascii_case(&claims.base_commit)
        || grant.action_spec_sha256 != claims.action_spec_sha256
    {
        return Err("Attempt grant does not match the allocation".into());
    }
    factory_native::attempt_grant::verify(
        &app.attempt_grant_key,
        &input.attempt_grant,
        &grant,
        chrono::Utc::now().timestamp_millis(),
    )
}

fn authorized_workspace<B: factory_native::execution::VolumeBackend>(
    headers: &HeaderMap,
    app: &App<B>,
    workspace_id: &str,
) -> Option<factory_native::execution::WorkspaceHandle> {
    let token = bearer_token(headers)?;
    let handle = app.manager.status(workspace_id).ok()?;
    factory_native::attempt_grant::verify_workspace_capability(
        &app.capability_key,
        token,
        &handle.workspace_id,
        &handle.attempt_id,
        handle.generation,
        handle.capability_expires_at_ms,
        chrono::Utc::now().timestamp_millis(),
    )
    .ok()?;
    Some(handle)
}

fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

fn verify_operation_grant<B: factory_native::execution::VolumeBackend>(
    app: &App<B>,
    token: &str,
    operation: &str,
    request_sha256: &str,
) -> Option<factory_native::attempt_grant::OperationGrantClaims> {
    let claims = factory_native::attempt_grant::parse_operation(token).ok()?;
    if claims.operation != operation || claims.request_sha256 != request_sha256 {
        return None;
    }
    factory_native::attempt_grant::verify_operation(
        &app.attempt_grant_key,
        token,
        &claims,
        chrono::Utc::now().timestamp_millis(),
    )
    .ok()?;
    Some(claims)
}

fn consume_operation_nonce<B: factory_native::execution::VolumeBackend>(
    app: &App<B>,
    claims: &factory_native::attempt_grant::OperationGrantClaims,
) -> bool {
    let now = chrono::Utc::now().timestamp_millis();
    let Ok(mut nonces) = app.operation_nonces.lock() else {
        return false;
    };
    nonces.retain(|_, expiry| *expiry > now);
    nonces
        .insert(claims.nonce.clone(), claims.expires_at_ms)
        .is_none()
}

fn operation_grant<B: factory_native::execution::VolumeBackend>(
    headers: &HeaderMap,
    app: &App<B>,
    handle: &factory_native::execution::WorkspaceHandle,
    operation: &str,
    request_sha256: &str,
) -> Option<factory_native::attempt_grant::OperationGrantClaims> {
    let token = header_text(headers, "x-factory-operation-grant")?;
    let claims = verify_operation_grant(app, token, operation, request_sha256)?;
    if claims.attempt_id != handle.attempt_id
        || claims.generation != handle.generation
        || claims.workspace_id != handle.workspace_id
    {
        return None;
    }
    if !consume_operation_nonce(app, &claims) {
        return None;
    }
    Some(claims)
}

async fn cancel_fenced_workspace<B: factory_native::execution::VolumeBackend>(
    app: &App<B>,
    workspace: Option<&(String, i64)>,
) {
    let Some((workspace_id, generation)) = workspace else {
        return;
    };
    // Revocation can land between staging and the broker registering the
    // check container. Retry briefly so a container that appears during that
    // window is still cancelled, then stop. The cancellation marker also makes
    // the handler refuse to start a later check.
    for _ in 0..20 {
        match app.manager.cancel_active(workspace_id, *generation).await {
            Ok(true) => return,
            Ok(false) | Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
    let _ = app.manager.cancel_active(workspace_id, *generation).await;
}

fn spawn_operation_fence<B: factory_native::execution::VolumeBackend + 'static>(
    app: Arc<App<B>>,
    workspace: Option<(String, i64)>,
    grant: String,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .no_proxy()
            .build()
        {
            Ok(client) => client,
            Err(_) => {
                cancel_fenced_workspace(&app, workspace.as_ref()).await;
                return;
            }
        };
        let url = match app.core_url.join("supervisor/workspace_operation_valid") {
            Ok(url) => url,
            Err(_) => {
                cancel_fenced_workspace(&app, workspace.as_ref()).await;
                return;
            }
        };
        let mut failures = 0u8;
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let valid = match client
                .post(url.clone())
                .json(&json!({"grant": &grant}))
                .send()
                .await
            {
                Ok(response) => response.status().is_success(),
                Err(_) => false,
            };
            if valid {
                failures = 0;
            } else {
                failures = failures.saturating_add(1);
                if failures >= 2 {
                    cancel_fenced_workspace(&app, workspace.as_ref()).await;
                    return;
                }
            }
        }
    })
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    let expected = format!("Bearer {token}");
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| constant_time_eq(value.as_bytes(), expected.as_bytes()))
}

fn validate_execute<B: factory_native::execution::VolumeBackend>(
    app: &App<B>,
    input: &ExecuteWorkspace,
) -> Result<(), String> {
    if !app.allowed_images.contains(&input.image) {
        return Err("image is not in the configured exact allowlist".into());
    }
    if input.argv.is_empty() || input.argv[0].is_empty() {
        return Err("argv must contain an executable".into());
    }
    if input.argv.len() > MAX_ARGV_ITEMS {
        return Err(format!("argv must contain at most {MAX_ARGV_ITEMS} items"));
    }
    let mut total_bytes = 0usize;
    for argument in &input.argv {
        if argument.len() > MAX_ARG_BYTES {
            return Err(format!(
                "each argv item must be at most {MAX_ARG_BYTES} bytes"
            ));
        }
        if argument.as_bytes().contains(&0) {
            return Err("argv must not contain NUL bytes".into());
        }
        total_bytes = total_bytes.saturating_add(argument.len());
    }
    if total_bytes > MAX_ARGV_BYTES {
        return Err(format!("argv must total at most {MAX_ARGV_BYTES} bytes"));
    }
    if input.timeout_secs == 0 || Duration::from_secs(input.timeout_secs) > app.max_runtime {
        return Err(format!(
            "timeout_secs must be between 1 and {}",
            app.max_runtime.as_secs()
        ));
    }
    Ok(())
}

fn execution_error(error: ExecutionError) -> Response {
    tracing::warn!(error = %error, "sandbox supervisor request failed");
    let status = match &error {
        ExecutionError::Invalid(_) => StatusCode::BAD_REQUEST,
        ExecutionError::NotFound => StatusCode::NOT_FOUND,
        ExecutionError::Conflict | ExecutionError::ConflictReason(_) => StatusCode::CONFLICT,
        ExecutionError::Archive(ArchiveError::Invalid(_)) => StatusCode::BAD_REQUEST,
        ExecutionError::Archive(ArchiveError::TooLarge(_)) => StatusCode::PAYLOAD_TOO_LARGE,
        ExecutionError::Workspace(WorkspaceError::Invalid(_)) => StatusCode::BAD_REQUEST,
        ExecutionError::Volume(_) | ExecutionError::Sandbox(_) => StatusCode::SERVICE_UNAVAILABLE,
        ExecutionError::Dependency(_) => StatusCode::BAD_GATEWAY,
        ExecutionError::Io(_) | ExecutionError::Archive(_) | ExecutionError::Workspace(_) => {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    };
    (status, Json(json!({"error": error.to_string()}))).into_response()
}

fn required_path(variable: &str) -> Result<PathBuf, String> {
    let value = env::var(variable).map_err(|_| format!("{variable} required"))?;
    let path = PathBuf::from(&value);
    if !path.is_absolute() {
        return Err(format!("{variable} must be an absolute path"));
    }
    Ok(path)
}

fn parse_project_roots(raw: &str) -> Result<Vec<PathBuf>, String> {
    let mut roots = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("FACTORY_SUPERVISOR_PROJECT_ROOTS must be a comma-separated list".into());
        }
        let path = PathBuf::from(part);
        if !path.is_absolute() || path == PathBuf::from("/") {
            return Err("project roots must be absolute and must not be /".into());
        }
        roots.push(path);
    }
    if roots.is_empty() {
        return Err("FACTORY_SUPERVISOR_PROJECT_ROOTS must not be empty".into());
    }
    Ok(roots)
}

fn validate_supervisor_tokens(admin: &str, worker: &str) -> Result<(), String> {
    validate_supervisor_token("FACTORY_SUPERVISOR_TOKEN", admin)?;
    validate_supervisor_token("FACTORY_SUPERVISOR_WORKER_TOKEN", worker)?;
    if constant_time_eq(admin.as_bytes(), worker.as_bytes()) {
        return Err(
            "FACTORY_SUPERVISOR_TOKEN must differ from FACTORY_SUPERVISOR_WORKER_TOKEN".into(),
        );
    }
    Ok(())
}

fn validate_supervisor_token(variable: &str, token: &str) -> Result<(), String> {
    if token.len() < MIN_TOKEN_BYTES {
        return Err(format!(
            "{variable} must be at least {MIN_TOKEN_BYTES} bytes"
        ));
    }
    Ok(())
}

fn ensure_distinct_from_other_roles(variable: &str, token: &str) -> Result<(), String> {
    for other in OTHER_SECRET_VARIABLES {
        if other == variable {
            continue;
        }
        if env::var(other).is_ok_and(|value| constant_time_eq(value.as_bytes(), token.as_bytes())) {
            return Err(format!("{variable} must differ from {other}"));
        }
    }
    Ok(())
}

fn parse_images(raw: &str) -> Result<BTreeSet<String>, String> {
    let mut images = BTreeSet::new();
    for part in raw.split(',') {
        let image = part.trim();
        if image.is_empty() {
            return Err(
                "FACTORY_SUPERVISOR_IMAGES must be a non-empty comma-separated allowlist".into(),
            );
        }
        images.insert(image.to_owned());
    }
    Ok(images)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use factory_native::execution::{BoundedOutput, VolumeBackend};
    use std::{collections::HashMap, fs, path::Path, process::Command, sync::Mutex};
    use tower::ServiceExt;
    use uuid::Uuid;

    type CapturedRequests = std::sync::Arc<Mutex<Vec<serde_json::Value>>>;
    type TestVolumes = std::sync::Arc<Mutex<HashMap<String, PathBuf>>>;
    type StartedSignal = std::sync::Arc<Mutex<Option<tokio::sync::oneshot::Sender<()>>>>;
    type CancelSignal = std::sync::Arc<Mutex<Option<tokio::sync::oneshot::Receiver<()>>>>;

    const TEST_TOKEN: &str = "supervisor-token-0123456789abcdef0123456789abcdef";
    const TEST_WORKER_TOKEN: &str = "supervisor-worker-token-0123456789abcdef01234567";
    const TEST_GRANT_KEY: &[u8] = b"attempt-grant-key-0123456789abcdef";
    const TEST_CAPABILITY_KEY: &[u8] = b"capability-key-0123456789abcdef0";

    #[derive(Clone)]
    struct TestBackend {
        volumes: TestVolumes,
        cancel_calls: std::sync::Arc<Mutex<Vec<String>>>,
        cancel_tx: StartedSignal,
        cancel_fails: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Default for TestBackend {
        fn default() -> Self {
            Self {
                volumes: TestVolumes::default(),
                cancel_calls: std::sync::Arc::new(Mutex::new(Vec::new())),
                cancel_tx: std::sync::Arc::new(Mutex::new(None)),
                cancel_fails: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            }
        }
    }

    impl TestBackend {
        fn path(&self, volume: &str) -> PathBuf {
            self.volumes.lock().unwrap().get(volume).cloned().unwrap()
        }
    }

    impl VolumeBackend for TestBackend {
        fn owner(&self) -> ResourceOwner {
            ResourceOwner::Supervisor
        }
        async fn create_volume(
            &self,
            name: &str,
            _workspace_id: &str,
        ) -> Result<(), ExecutionError> {
            let path = std::env::temp_dir().join(format!("factory-test-volume-{}", Uuid::new_v4()));
            fs::create_dir(&path)?;
            self.volumes.lock().unwrap().insert(name.into(), path);
            Ok(())
        }
        async fn remove_volume(&self, name: &str) -> Result<(), ExecutionError> {
            if let Some(path) = self.volumes.lock().unwrap().remove(name) {
                let _ = fs::remove_dir_all(path);
            }
            Ok(())
        }
        async fn import_volume(&self, name: &str, bytes: &[u8]) -> Result<(), ExecutionError> {
            let path = self.path(name);
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }
            factory_native::workspace_archive::extract(bytes, &path)?;
            Ok(())
        }
        async fn export_volume(&self, name: &str) -> Result<Vec<u8>, ExecutionError> {
            Ok(factory_native::workspace_archive::snapshot(&self.path(name))?.bytes)
        }
        async fn run(
            &self,
            volume: &str,
            _container: &str,
            _image: &str,
            argv: &[String],
            _timeout: Duration,
        ) -> Result<BoundedOutput, ExecutionError> {
            let path = self.path(volume);
            let output = Command::new(&argv[0])
                .args(&argv[1..])
                .current_dir(path)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()?;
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
            volume: &str,
            _container: &str,
            request: &factory_native::dependency_service::DependencyAcquireRequest,
        ) -> Result<factory_native::dependency_service::DependencyAcquireReceipt, ExecutionError>
        {
            use sha2::{Digest, Sha256};
            let path = self.path(volume);
            let evidence = path
                .join(&request.vendor_path)
                .join(factory_native::dependency_broker::EVIDENCE_DIR);
            fs::create_dir_all(&evidence)?;
            for (name, body) in [
                (
                    factory_native::dependency_broker::SBOM_FILE,
                    b"sbom".as_slice(),
                ),
                (
                    factory_native::dependency_broker::LICENSE_FILE,
                    b"licenses".as_slice(),
                ),
                (
                    factory_native::dependency_broker::ADVISORY_FILE,
                    b"advisories".as_slice(),
                ),
            ] {
                fs::write(evidence.join(name), body)?;
            }
            let hex = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
            Ok(
                factory_native::dependency_service::DependencyAcquireReceipt {
                    image: "localhost/software-factory-dependency:dev".into(),
                    adapter: request.adapter.clone(),
                    lockfile_sha256: request.lockfile_sha256.clone(),
                    vendor_sha256: hex(b"vendor"),
                    vendor_entries: 1,
                    sbom_path: format!(
                        "{}/{}/{}",
                        request.vendor_path,
                        factory_native::dependency_broker::EVIDENCE_DIR,
                        factory_native::dependency_broker::SBOM_FILE
                    ),
                    sbom_sha256: hex(b"sbom"),
                    license_path: format!(
                        "{}/{}/{}",
                        request.vendor_path,
                        factory_native::dependency_broker::EVIDENCE_DIR,
                        factory_native::dependency_broker::LICENSE_FILE
                    ),
                    license_sha256: hex(b"licenses"),
                    advisory_path: format!(
                        "{}/{}/{}",
                        request.vendor_path,
                        factory_native::dependency_broker::EVIDENCE_DIR,
                        factory_native::dependency_broker::ADVISORY_FILE
                    ),
                    advisory_sha256: hex(b"advisories"),
                    staging_cleaned: true,
                },
            )
        }
        async fn remove_container(&self, _name: &str) -> Result<(), ExecutionError> {
            Ok(())
        }
        async fn cancel_environment_check(
            &self,
            volume: &str,
            check_token: &str,
        ) -> Result<bool, ExecutionError> {
            self.cancel_calls
                .lock()
                .unwrap()
                .push(format!("{volume}:{check_token}"));
            if let Some(tx) = self.cancel_tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
            if self.cancel_fails.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(ExecutionError::Invalid(
                    "environment check cancellation could not be confirmed".into(),
                ));
            }
            Ok(true)
        }
    }

    struct TestFixture {
        app: Arc<App<TestBackend>>,
        root: PathBuf,
        repository: PathBuf,
        volumes: TestVolumes,
        cancel_calls: std::sync::Arc<Mutex<Vec<String>>>,
        cancel_tx: StartedSignal,
        cancel_fails: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    impl Drop for TestFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn fixture() -> TestFixture {
        let root = std::env::temp_dir().join(format!("factory-supervisor-test-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let repository = root.join("repo");
        fs::create_dir(&repository).unwrap();
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["config", "user.email", "test@example.invalid"],
        );
        git(&repository, &["config", "user.name", "Test"]);
        fs::write(repository.join("seed.txt"), "base\n").unwrap();
        fs::write(
            repository.join("package.json"),
            "{\"name\":\"fixture\",\"version\":\"1.0.0\",\"scripts\":{\"test\":\"node -e \\\"process.exit(0)\\\"\"}}\n",
        )
        .unwrap();
        git(&repository, &["add", "seed.txt", "package.json"]);
        git(&repository, &["commit", "-qm", "base"]);
        let images: BTreeSet<String> = ["test/image:1".to_owned()].into();
        let backend = TestBackend::default();
        let volumes = std::sync::Arc::clone(&backend.volumes);
        let cancel_calls = std::sync::Arc::clone(&backend.cancel_calls);
        let cancel_tx = std::sync::Arc::clone(&backend.cancel_tx);
        let cancel_fails = std::sync::Arc::clone(&backend.cancel_fails);
        let manager = WorkspaceManager::new(
            root.join("work"),
            root.join("state"),
            [repository.clone()],
            backend,
        )
        .unwrap();
        TestFixture {
            app: Arc::new(App {
                admin_token: TEST_TOKEN.into(),
                worker_token: TEST_WORKER_TOKEN.into(),
                manager,
                max_runtime: MAX_EXECUTION_RUNTIME,
                allowed_images: images,
                project_roots: vec![repository.clone()],
                workspace_root: root.join("integration-work"),
                attempt_grant_key: TEST_GRANT_KEY.to_vec(),
                capability_key: TEST_CAPABILITY_KEY.to_vec(),
                operation_nonces: Mutex::new(HashMap::new()),
                core_url: reqwest::Url::parse("http://127.0.0.1:1").unwrap(),
                environment_broker: None,
                environment_builder: None,
            }),
            root,
            repository,
            volumes,
            cancel_calls,
            cancel_tx,
            cancel_fails,
        }
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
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

    fn base(repository: &Path) -> String {
        String::from_utf8(
            Command::new("git")
                .args(["-C", repository.to_str().unwrap(), "rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .into()
    }

    fn allocation_body(attempt_id: &str, repository: &Path) -> serde_json::Value {
        allocation_body_for_generation(attempt_id, repository, 1)
    }

    fn allocation_body_for_generation(
        attempt_id: &str,
        repository: &Path,
        generation: i64,
    ) -> serde_json::Value {
        let base = base(repository);
        let spec_sha256 = "a".repeat(64);
        let claims = factory_native::attempt_grant::AttemptGrantClaims {
            attempt_id: attempt_id.into(),
            worker_id: "worker-test".into(),
            generation,
            repository: repository.to_string_lossy().into_owned(),
            base_commit: base.clone(),
            action_spec_sha256: spec_sha256.clone(),
            expires_at_ms: chrono::Utc::now().timestamp_millis() + 60_000,
        };
        let grant = factory_native::attempt_grant::sign(TEST_GRANT_KEY, &claims).unwrap();
        json!({
            "attemptId": attempt_id,
            "repository": repository,
            "baseCommit": base,
            "generation": generation,
            "actionSpecSha256": spec_sha256,
            "attemptGrant": grant
        })
    }

    fn json_request(uri: &str, token: Option<&str>, body: &serde_json::Value) -> Request<Body> {
        let mut builder = Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json");
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        builder.body(Body::from(body.to_string())).unwrap()
    }

    fn operation_grant(
        handle: &serde_json::Value,
        operation: &str,
        body: &serde_json::Value,
    ) -> String {
        let request_sha256 = match operation {
            "execute" => factory_native::attempt_grant::request_digest(&json!({
                "image": &body["image"],
                "argv": &body["argv"],
                "timeout_secs": body["timeoutSecs"],
                "operation": "execute"
            }))
            .unwrap(),
            "write" => factory_native::attempt_grant::request_digest(&json!({
                "files": &body["files"],
                "reset": true
            }))
            .unwrap(),
            "run" => {
                let (argv, timeout) = match body.get("check") {
                    Some(check) => (&check["argv"], &check["timeoutSecs"]),
                    None => (&body["argv"], &body["timeoutSecs"]),
                };
                let bound = match body.get("check") {
                    Some(_) => json!({
                        "image": &body["image"],
                        "digest": &body["digest"],
                        "argv": argv,
                        "timeout_secs": timeout
                    }),
                    None => json!({
                        "image": &body["image"],
                        "argv": argv,
                        "timeout_secs": timeout
                    }),
                };
                factory_native::attempt_grant::request_digest(&bound).unwrap()
            }
            "dependencies" => {
                let request: factory_native::dependency_service::DependencyAcquireRequest =
                    serde_json::from_value(body.clone()).unwrap();
                request.digest().unwrap()
            }
            _ => "b".repeat(64),
        };
        let claims = factory_native::attempt_grant::OperationGrantClaims {
            attempt_id: handle["attemptId"].as_str().unwrap().into(),
            worker_id: "worker-test".into(),
            generation: handle["generation"].as_i64().unwrap_or(1),
            workspace_id: handle["workspaceId"].as_str().unwrap().into(),
            operation: operation.into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            checks: vec![vec![
                "/bin/sh".into(),
                "-c".into(),
                "printf 'http\\n' > result.txt".into(),
            ]],
            request_sha256,
            nonce: uuid::Uuid::new_v4().to_string(),
            expires_at_ms: chrono::Utc::now().timestamp_millis() + 60_000,
        };
        factory_native::attempt_grant::sign_operation(TEST_GRANT_KEY, &claims).unwrap()
    }

    fn integrate_grant(repository: &str, base_commit: &str, candidates: &[String]) -> String {
        let digest = factory_native::attempt_grant::request_digest(&json!({
            "repository": repository,
            "baseCommit": base_commit,
            "candidateCommits": candidates,
            "operation": "integrate"
        }))
        .unwrap();
        let claims = factory_native::attempt_grant::OperationGrantClaims {
            attempt_id: "attempt-integration".into(),
            worker_id: "worker-test".into(),
            generation: 1,
            workspace_id: "integration".into(),
            operation: "integrate".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            checks: Vec::new(),
            request_sha256: digest,
            nonce: uuid::Uuid::new_v4().to_string(),
            expires_at_ms: chrono::Utc::now().timestamp_millis() + 60_000,
        };
        factory_native::attempt_grant::sign_operation(TEST_GRANT_KEY, &claims).unwrap()
    }

    fn operation_request(
        uri: &str,
        capability: &str,
        grant: &str,
        body: &serde_json::Value,
    ) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {capability}"))
            .header("x-factory-operation-grant", grant)
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    const TEST_ENV_BUILDER_IMAGE: &str = "localhost/software-factory-environment-builder:dev";
    const TEST_ENV_BUILDER_DIGEST: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";

    fn environment_check_body() -> serde_json::Value {
        json!({
            "image": TEST_ENV_BUILDER_IMAGE,
            "digest": TEST_ENV_BUILDER_DIGEST,
            "plan": {
                "schemaVersion": 1,
                "planId": "plan-1",
                "projectId": "project-1",
                "requestId": "request-1",
                "actionId": "action-1",
                "baseCommit": "b".repeat(40),
                "conventionsSha256": "c".repeat(64),
                "conventions": {
                    "schemaVersion": 1,
                    "projectId": "project-1",
                    "baseCommit": "b".repeat(40),
                    "conventionsSha256": "c".repeat(64),
                    "scannedAt": "2026-11-10T00:00:00Z",
                    "files": [],
                    "commands": [],
                    "conflicts": [],
                    "truncated": false,
                    "skippedEntries": 0,
                    "provenance": "test",
                    "existingEnvironment": "NONE"
                },
                "riskClass": "R0",
                "status": "FROZEN",
                "revision": 1,
                "source": "GENERATED",
                "files": [],
                "nix": {
                    "nixpkgs": "github:NixOS/nixpkgs/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "inputs": [],
                    "allowUnfree": false,
                    "sandbox": {
                        "sandbox": true,
                        "impure": false,
                        "hostMounts": [],
                        "privileged": false,
                        "hostNetwork": false,
                        "hostSockets": []
                    }
                },
                "resources": {
                    "cpu": 2,
                    "memoryMiB": 4096,
                    "diskMiB": 10240,
                    "pids": 512,
                    "timeoutSecs": 1800
                },
                "network": {
                    "build": "NONE",
                    "fetch": "BROKER",
                    "fetchAllowlist": []
                },
                "builder": {
                    "image": TEST_ENV_BUILDER_IMAGE,
                    "digest": TEST_ENV_BUILDER_DIGEST,
                    "platform": "x86_64-linux",
                    "policyRevision": "nix-devenv-environment-v1",
                    "status": "READY"
                },
                "licenseInventory": {
                    "schemaVersion": 1,
                    "policyRevision": "nix-devenv-license-v1",
                    "catalogSha256": "edef68e16ad7c465eb8a263d5a74e23c361b8aa7a7eb9186197699265c1e9a49",
                    "policySha256": "725a9208ac901a7f5b4f51e9671174be456033a296daea59a578dec2f41bac54",
                    "licensePolicy": {
                        "allowed": ["Apache-2.0", "BSD-3-Clause", "MIT"],
                        "denied": [],
                        "allowUnfree": false
                    },
                    "entries": [],
                    "overrides": [],
                    "blockers": [],
                    "inventorySha256": "f".repeat(64),
                    "sbomSha256": "1".repeat(64)
                },
                "licenseInventorySha256": "f".repeat(64),
                "planSha256": "4".repeat(64),
                "createdAt": "2026-11-10T00:00:00Z"
            },
            "spec": {
                "schemaVersion": 1,
                "specId": "spec-1",
                "specSha256": "3".repeat(64),
                "projectId": "project-1",
                "requestId": "request-1",
                "actionId": "action-1",
                "baseCommit": "b".repeat(40),
                "planId": "plan-1",
                "planSha256": "4".repeat(64),
                "conventionsSha256": "c".repeat(64),
                "reviewId": "review-1",
                "platform": "x86_64-linux",
                "nixVersion": "2.28.3",
                "devenvVersion": "1.11.2",
                "flakeLockSha256": "e".repeat(64),
                "devenvLockSha256": "",
                "licenseInventorySha256": "f".repeat(64),
                "licensePolicy": {
                    "allowed": ["Apache-2.0", "BSD-3-Clause", "MIT"],
                    "denied": [],
                    "allowUnfree": false
                },
                "licensePolicySha256": "725a9208ac901a7f5b4f51e9671174be456033a296daea59a578dec2f41bac54",
                "licenseCatalogSha256": "edef68e16ad7c465eb8a263d5a74e23c361b8aa7a7eb9186197699265c1e9a49",
                "sbomSha256": "1".repeat(64),
                "builderImage": TEST_ENV_BUILDER_IMAGE,
                "builderImageDigest": TEST_ENV_BUILDER_DIGEST,
                "resourcePolicy": {
                    "cpu": 2,
                    "memoryMiB": 4096,
                    "diskMiB": 10240,
                    "pids": 512,
                    "timeoutSecs": 1800
                },
                "networkPolicy": {
                    "build": "NONE",
                    "fetch": "BROKER",
                    "fetchAllowlist": []
                },
                "status": "FROZEN",
                "frozenAt": "2026-11-10T00:00:00Z"
            },
            "receipt": {
                "schemaVersion": 1,
                "receiptId": "receipt-1",
                "specSha256": "3".repeat(64),
                "platform": "x86_64-linux",
                "builderImage": TEST_ENV_BUILDER_IMAGE,
                "builderImageDigest": TEST_ENV_BUILDER_DIGEST,
                "builderPolicyRevision": "nix-devenv-environment-v1",
                "status": "SUCCEEDED",
                "storePath": "/nix/store/fixture",
                "outputSha256": "5".repeat(64),
                "sbomSha256": "1".repeat(64),
                "logRef": "build.log",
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
                "blockers": [],
                "durationMs": 1,
                "createdAt": "2026-11-10T00:00:00Z"
            },
            "check": {
                "checkId": "check-1",
                "description": "fixture environment check",
                "argv": ["/bin/sh", "-c", "printf 'http\\n' > result.txt"],
                "cwd": ".",
                "timeoutSecs": 30,
                "expectExit": 0
            }
        })
    }

    async fn fake_environment_broker() -> (
        String,
        std::sync::Arc<Mutex<Vec<serde_json::Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use axum::routing::post;
        let captured = std::sync::Arc::new(Mutex::new(Vec::new()));
        let state = std::sync::Arc::clone(&captured);
        let router = axum::Router::new()
            .route(
                "/v1/environments/check",
                post(
                    |axum::extract::State(captured): axum::extract::State<
                        std::sync::Arc<Mutex<Vec<serde_json::Value>>>,
                    >,
                     axum::Json(body): axum::Json<serde_json::Value>| async move {
                        captured.lock().unwrap().push(body.clone());
                        axum::Json(json!({
                            "checkId": body["check"]["checkId"],
                            "description": body["check"]["description"],
                            "specSha256": body["spec"]["specSha256"],
                            "status": "PASSED",
                            "exitCode": 0,
                            "expectExit": body["check"]["expectExit"],
                            "passed": true,
                            "diagnostic": "fixture environment check (exit 0, expected 0)",
                            "logs": "ok\n",
                            "logsTruncated": false,
                            "stdout": "ok\n",
                            "stderr": "",
                            "stdoutTruncated": false,
                            "stderrTruncated": false,
                            "cleanupConfirmed": true,
                            "durationMs": 3
                        }))
                    },
                ),
            )
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{address}"), captured, server)
    }

    /// Fake broker that reproduces `npm test`'s real exit 254 when the staged
    /// candidate workspace has no `package.json`. A correctly staged git
    /// worktree passes; an empty or stale volume fails exactly as the live
    /// campaign did.
    async fn fake_environment_broker_checking_workspace(
        volumes: TestVolumes,
    ) -> (String, CapturedRequests, tokio::task::JoinHandle<()>) {
        use axum::routing::post;
        let captured = std::sync::Arc::new(Mutex::new(Vec::new()));
        let state = (std::sync::Arc::clone(&captured), volumes);
        let router = axum::Router::new()
            .route(
                "/v1/environments/check",
                post(
                    |axum::extract::State((captured, volumes)): axum::extract::State<(
                        CapturedRequests,
                        TestVolumes,
                    )>,
                     axum::Json(body): axum::Json<serde_json::Value>| async move {
                        captured.lock().unwrap().push(body.clone());
                        let volume = body["workspaceVolume"].as_str().unwrap_or("");
                        let path = volumes.lock().unwrap().get(volume).cloned();
                        let fresh = path.as_ref().is_some_and(|path| {
                            std::fs::read_to_string(path.join("package.json"))
                                .is_ok_and(|body| body.contains("\"fresh\""))
                        });
                        let (exit, status, stderr) = if fresh {
                            (0, "PASSED", "")
                        } else {
                            (
                                254,
                                "FAILED",
                                "npm error code ENOENT\nnpm error path /cache/check-workspace/package.json\n",
                            )
                        };
                        axum::Json(json!({
                            "checkId": body["check"]["checkId"],
                            "description": body["check"]["description"],
                            "specSha256": body["spec"]["specSha256"],
                            "status": status,
                            "exitCode": exit,
                            "expectExit": body["check"]["expectExit"],
                            "passed": exit == 0,
                            "diagnostic": format!(
                                "{} (exit {exit}, expected 0): npm error path /cache/check-workspace/package.json",
                                body["check"]["description"].as_str().unwrap_or("")
                            ),
                            "logs": stderr,
                            "logsTruncated": false,
                            "stdout": "",
                            "stderr": stderr,
                            "stdoutTruncated": false,
                            "stderrTruncated": false,
                            "cleanupConfirmed": true,
                            "durationMs": 3
                        }))
                    },
                ),
            )
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{address}"), captured, server)
    }

    /// Fake broker that holds a check in flight until the Supervisor's
    /// operation fence propagates cancellation. This models a revoked grant
    /// while the builder is still running.
    async fn fake_environment_broker_until_cancelled(
        started_tx: tokio::sync::oneshot::Sender<()>,
        cancel_rx: tokio::sync::oneshot::Receiver<()>,
    ) -> (String, CapturedRequests, tokio::task::JoinHandle<()>) {
        use axum::routing::post;
        let captured = std::sync::Arc::new(Mutex::new(Vec::new()));
        let state = (
            std::sync::Arc::clone(&captured),
            std::sync::Arc::new(Mutex::new(Some(started_tx))),
            std::sync::Arc::new(Mutex::new(Some(cancel_rx))),
        );
        let router = axum::Router::new()
            .route(
                "/v1/environments/check",
                post(
                    |axum::extract::State((captured, started, cancel)): axum::extract::State<(
                        CapturedRequests,
                        StartedSignal,
                        CancelSignal,
                    )>,
                     axum::Json(body): axum::Json<serde_json::Value>| async move {
                        captured.lock().unwrap().push(body);
                        if let Some(tx) = started.lock().unwrap().take() {
                            let _ = tx.send(());
                        }
                        let receiver = cancel.lock().unwrap().take();
                        if let Some(receiver) = receiver {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(15),
                                receiver,
                            )
                            .await;
                        }
                        (
                            StatusCode::CONFLICT,
                            axum::Json(json!({
                                "code": "ENVIRONMENT_CHECK_CANCELLED",
                                "error": "the operation grant was revoked while the check was running"
                            })),
                        )
                    },
                ),
            )
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        (format!("http://{address}"), captured, server)
    }

    async fn status(router: &Router, request: Request<Body>) -> StatusCode {
        router.clone().oneshot(request).await.unwrap().status()
    }

    async fn body_json(response: axum::response::Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn allocation_http_conflict_carries_typed_reason() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let attempt = "attempt-http-conflict";
        let first = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body_for_generation(attempt, &fixture.repository, 1),
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = first["workspaceId"].as_str().unwrap();
        let volume = fixture.app.manager.workspace_volume(workspace_id).unwrap();
        fixture
            .app
            .manager
            .begin_environment_check(workspace_id, 1, &volume, "check-token-123456")
            .await
            .unwrap();
        let response = router
            .oneshot(json_request(
                "/v1/workspaces",
                Some(TEST_WORKER_TOKEN),
                &allocation_body_for_generation(attempt, &fixture.repository, 2),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = body_json(response).await;
        assert_eq!(
            body["error"],
            "workspace allocation conflict: active_environment_check"
        );
        let rendered = body.to_string();
        assert!(!rendered.contains("/state"));
        assert!(!rendered.contains("canary"));
    }

    #[tokio::test]
    async fn allocation_conflict_reasons_return_409_without_secrets() {
        let response = execution_error(ExecutionError::ConflictReason("active_environment_check"));
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = body_json(response).await;
        assert_eq!(
            body["error"],
            "workspace allocation conflict: active_environment_check"
        );
    }

    #[tokio::test]
    async fn health_is_public_and_does_not_claim_certification() {
        let fixture = fixture();
        let response = build_router(fixture.app.clone())
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["healthy"], true);
        assert_eq!(value["isolation_certified"], false);
    }

    #[tokio::test]
    async fn workspace_routes_require_the_exact_bearer_token() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let body = json!({
            "attemptId": "attempt-1",
            "repository": fixture.repository,
            "baseCommit": base(&fixture.repository)
        });
        for token in [None, Some("wrong")] {
            assert_eq!(
                status(&router, json_request("/v1/workspaces", token, &body)).await,
                StatusCode::UNAUTHORIZED
            );
        }
        let wrong_scheme = Request::builder()
            .method("POST")
            .uri("/v1/workspaces")
            .header("content-type", "application/json")
            .header("authorization", format!("Token {TEST_WORKER_TOKEN}"))
            .body(Body::from(body.to_string()))
            .unwrap();
        assert_eq!(
            status(&router, wrong_scheme).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_TOKEN), &body)
            )
            .await,
            StatusCode::UNAUTHORIZED,
            "the admin/operator token must not allocate Worker workspaces"
        );
        let reconcile = Request::builder()
            .method("POST")
            .uri("/v1/reconcile")
            .body(Body::empty())
            .unwrap();
        assert_eq!(status(&router, reconcile).await, StatusCode::UNAUTHORIZED);
        let worker_reconcile = Request::builder()
            .method("POST")
            .uri("/v1/reconcile")
            .header("authorization", format!("Bearer {TEST_WORKER_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            status(&router, worker_reconcile).await,
            StatusCode::UNAUTHORIZED,
            "the Worker token must not authorize reconciliation"
        );
    }

    #[tokio::test]
    async fn reconcile_reports_durable_and_sweep_state() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let request = Request::builder()
            .method("POST")
            .uri("/v1/reconcile")
            .header("authorization", format!("Bearer {TEST_TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value = body_json(response).await;
        assert_eq!(value["recoveredRunning"], 0);
        assert_eq!(value["removedOrphanVolumes"], 0);
        assert_eq!(value["removedOrphanContainers"], 0);
        assert_eq!(value["sweepSupported"], false);
    }

    #[tokio::test]
    async fn dependency_acquisition_requires_capability_and_operation_grant() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("attempt-deps", &fixture.repository);
        let response = router
            .clone()
            .oneshot(json_request(
                "/v1/workspaces",
                Some(TEST_WORKER_TOKEN),
                &allocate,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let handle = body_json(response).await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let request = json!({
            "adapter": "cargo",
            "workdir": ".",
            "lockfilePath": "Cargo.lock",
            "lockfileSha256": "a".repeat(64),
            "vendorPath": "vendor",
            "registry": "sparse+https://index.crates.io/",
            "timeoutSecs": 600
        });
        let uri = format!("/v1/workspaces/{workspace_id}/dependencies");

        let unauthorized = Request::builder()
            .method("POST")
            .uri(&uri)
            .header("content-type", "application/json")
            .body(Body::from(request.to_string()))
            .unwrap();
        assert_eq!(
            status(&router, unauthorized).await,
            StatusCode::UNAUTHORIZED
        );

        let missing_grant = Request::builder()
            .method("POST")
            .uri(&uri)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {capability}"))
            .body(Body::from(request.to_string()))
            .unwrap();
        assert_eq!(status(&router, missing_grant).await, StatusCode::FORBIDDEN);

        let response = router
            .clone()
            .oneshot(operation_request(
                &uri,
                &capability,
                &operation_grant(&handle, "dependencies", &request),
                &request,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let receipt = body_json(response).await;
        assert_eq!(receipt["lockfileSha256"], "a".repeat(64));
        assert_eq!(receipt["stagingCleaned"], true);
        assert_eq!(
            receipt["sbomPath"],
            "vendor/.factory-supply-chain/sbom.cdx.json"
        );
        let stale_grant = operation_grant(&handle, "dependencies", &request);
        let mut changed = request;
        changed["lockfileSha256"] = json!("b".repeat(64));
        let response = router
            .oneshot(operation_request(&uri, &capability, &stale_grant, &changed))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn allocates_executes_and_cleans_a_workspace_over_http() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("attempt-1", &fixture.repository);
        let response = router
            .clone()
            .oneshot(json_request(
                "/v1/workspaces",
                Some(TEST_WORKER_TOKEN),
                &allocate,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let handle = body_json(response).await;
        assert_eq!(handle["status"], "ALLOCATED");
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();

        let execution = json!({
            "image": "test/image:1",
            "argv": ["/bin/sh", "-c", "printf 'http\\n' > result.txt"],
            "timeoutSecs": 30
        });
        let response = router
            .clone()
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/execute"),
                &capability,
                &operation_grant(&handle, "execute", &execution),
                &execution,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value = body_json(response).await;
        assert_eq!(value["exitCode"], 0);
        assert_eq!(value["confinement"]["mountKind"], "NAMED_VOLUME");
        assert_eq!(value["confinement"]["hostWorkspaceMounted"], false);
        let commit = value["candidate"]["commitSha"].as_str().unwrap();
        assert_eq!(
            String::from_utf8(
                Command::new("git")
                    .args([
                        "-C",
                        fixture.repository.to_str().unwrap(),
                        "show",
                        &format!("{commit}:result.txt")
                    ])
                    .output()
                    .unwrap()
                    .stdout
            )
            .unwrap(),
            "http\n"
        );

        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/v1/workspaces/{workspace_id}"))
                    .header("authorization", format!("Bearer {capability}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn workspace_capability_is_bound_to_one_attempt_and_expiry() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let first = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body("attempt-cap-a", &fixture.repository),
                ))
                .await
                .unwrap(),
        )
        .await;
        let second = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body("attempt-cap-b", &fixture.repository),
                ))
                .await
                .unwrap(),
        )
        .await;
        let first_id = first["workspaceId"].as_str().unwrap();
        let second_id = second["workspaceId"].as_str().unwrap();
        let first_capability = first["capability"].as_str().unwrap();
        let second_capability = second["capability"].as_str().unwrap();
        assert_ne!(first_capability, second_capability);

        let status_request = |id: &str, token: &str| {
            Request::builder()
                .uri(format!("/v1/workspaces/{id}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            status(&router, status_request(first_id, first_capability)).await,
            StatusCode::OK
        );
        assert_eq!(
            status(&router, status_request(second_id, first_capability)).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(&router, status_request(first_id, TEST_TOKEN)).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(&router, status_request(first_id, "tampered")).await,
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn newer_generation_lease_recovers_and_invalidates_the_old_capability() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let attempt = "attempt-generation-recovery";
        let first = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body_for_generation(attempt, &fixture.repository, 1),
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = first["workspaceId"].as_str().unwrap().to_owned();
        let old_capability = first["capability"].as_str().unwrap().to_owned();

        // A larger body generation alone is not authority: the signed grant
        // must bind that exact generation.
        let next = allocation_body_for_generation(attempt, &fixture.repository, 2);
        let mut forged = next.clone();
        forged["attemptGrant"] =
            allocation_body_for_generation(attempt, &fixture.repository, 3)["attemptGrant"].clone();
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_WORKER_TOKEN), &forged)
            )
            .await,
            StatusCode::FORBIDDEN
        );

        let response = router
            .clone()
            .oneshot(json_request(
                "/v1/workspaces",
                Some(TEST_WORKER_TOKEN),
                &next,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let recovered = body_json(response).await;
        assert_eq!(recovered["workspaceId"], workspace_id);
        assert_eq!(recovered["generation"], 2);
        let new_capability = recovered["capability"].as_str().unwrap().to_owned();

        let status_request = |id: &str, token: &str| {
            Request::builder()
                .uri(format!("/v1/workspaces/{id}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            status(&router, status_request(&workspace_id, &old_capability)).await,
            StatusCode::UNAUTHORIZED,
            "the old generation capability must be invalidated"
        );
        assert_eq!(
            status(&router, status_request(&workspace_id, &new_capability)).await,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn workspace_mutations_require_a_matching_unexpired_operation_grant() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body("attempt-op", &fixture.repository),
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap();
        let capability = handle["capability"].as_str().unwrap();
        let mismatched_scope = json!({
            "allowedPaths": ["README.md"],
            "files": [{"path":"README.md","content":"x"}]
        });
        let write_digest = factory_native::attempt_grant::request_digest(&json!({
            "files": &mismatched_scope["files"],
            "reset": true
        }))
        .unwrap();
        let mut claims = factory_native::attempt_grant::OperationGrantClaims {
            attempt_id: "attempt-op".into(),
            worker_id: "worker-test".into(),
            generation: 1,
            workspace_id: workspace_id.into(),
            operation: "write".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            checks: vec![vec!["/bin/true".into()]],
            request_sha256: write_digest,
            nonce: uuid::Uuid::new_v4().to_string(),
            expires_at_ms: chrono::Utc::now().timestamp_millis() + 60_000,
        };
        let grant = factory_native::attempt_grant::sign_operation(TEST_GRANT_KEY, &claims).unwrap();
        assert_eq!(
            status(
                &router,
                operation_request(
                    &format!("/v1/workspaces/{workspace_id}/write"),
                    capability,
                    &grant,
                    &mismatched_scope,
                ),
            )
            .await,
            StatusCode::FORBIDDEN
        );
        let run = json!({"image":"test/image:1","argv":["/bin/false"],"timeoutSecs":30});
        let run_grant = operation_grant(&handle, "run", &run);
        assert_eq!(
            status(
                &router,
                operation_request(
                    &format!("/v1/workspaces/{workspace_id}/run"),
                    capability,
                    &run_grant,
                    &run,
                ),
            )
            .await,
            StatusCode::FORBIDDEN
        );
        claims.expires_at_ms = 1;
        let expired =
            factory_native::attempt_grant::sign_operation(TEST_GRANT_KEY, &claims).unwrap();
        let write = json!({
            "allowedPaths": ["src"],
            "files": [{"path":"src/ok.txt","content":"ok"}]
        });
        assert_eq!(
            status(
                &router,
                operation_request(
                    &format!("/v1/workspaces/{workspace_id}/write"),
                    capability,
                    &expired,
                    &write,
                ),
            )
            .await,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn allocation_requires_a_grant_for_that_exact_attempt() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let mut wrong = allocation_body("attempt-grant-a", &fixture.repository);
        let signed_for_other = allocation_body("attempt-grant-b", &fixture.repository);
        wrong["attemptGrant"] = signed_for_other["attemptGrant"].clone();
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_WORKER_TOKEN), &wrong)
            )
            .await,
            StatusCode::FORBIDDEN
        );
        let mut stale_generation = allocation_body("attempt-grant-a", &fixture.repository);
        stale_generation["generation"] = json!(2);
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_WORKER_TOKEN), &stale_generation)
            )
            .await,
            StatusCode::FORBIDDEN
        );
        let mut expired = allocation_body("attempt-grant-expired", &fixture.repository);
        let claims = factory_native::attempt_grant::AttemptGrantClaims {
            attempt_id: "attempt-grant-expired".into(),
            worker_id: "worker-test".into(),
            generation: 1,
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base(&fixture.repository),
            action_spec_sha256: expired["actionSpecSha256"].as_str().unwrap().into(),
            expires_at_ms: 1,
        };
        expired["attemptGrant"] =
            json!(factory_native::attempt_grant::sign(TEST_GRANT_KEY, &claims).unwrap());
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_WORKER_TOKEN), &expired)
            )
            .await,
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn environment_check_proxies_typed_binding_with_the_recorded_volume() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (broker_url, captured, server) = fake_environment_broker().await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let response = router
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/environment-check"),
                &capability,
                &grant,
                &body,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let result = body_json(response).await;
        assert_eq!(result["checkId"], "check-1");
        assert_eq!(result["status"], "PASSED");
        assert_eq!(result["passed"], true);
        assert_eq!(result["cleanupConfirmed"], true);
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let forwarded = &requests[0];
        assert_eq!(forwarded["schemaVersion"], 1);
        assert_eq!(forwarded["image"], TEST_ENV_BUILDER_IMAGE);
        assert_eq!(forwarded["digest"], TEST_ENV_BUILDER_DIGEST);
        assert_eq!(forwarded["check"]["checkId"], "check-1");
        assert_eq!(
            forwarded["workspaceVolume"],
            fixture.app.manager.workspace_volume(&workspace_id).unwrap()
        );
        server.abort();
    }

    #[tokio::test]
    async fn environment_check_stages_the_git_worktree_before_the_broker() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (broker_url, captured, server) =
            fake_environment_broker_checking_workspace(std::sync::Arc::clone(&fixture.volumes))
                .await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-staging", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let mut volume_path = fixture
            .volumes
            .lock()
            .unwrap()
            .get(&volume)
            .cloned()
            .unwrap();
        assert!(
            !volume_path.join("package.json").is_file(),
            "allocation must start with an empty broker volume"
        );
        fs::write(volume_path.join("stale.txt"), "must disappear\n").unwrap();
        // A write after allocation only changes the host worktree. The check
        // must see this exact content, not the empty or stale volume.
        fs::write(
            fixture
                .root
                .join("work")
                .join("environment-check-staging")
                .join("package.json"),
            "{\"name\":\"fresh\",\"version\":\"1.0.0\",\"scripts\":{\"test\":\"node -e \\\"process.exit(0)\\\"\"}}\n",
        )
        .unwrap();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let response = router
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/environment-check"),
                &capability,
                &grant,
                &body,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let result = body_json(response).await;
        assert_eq!(result["status"], "PASSED", "{result}");
        assert_eq!(result["description"], "fixture environment check");
        volume_path = fixture
            .volumes
            .lock()
            .unwrap()
            .get(&volume)
            .cloned()
            .unwrap();
        assert!(
            fs::read_to_string(volume_path.join("package.json"))
                .is_ok_and(|body| body.contains("\"fresh\"")),
            "the Supervisor must stage the current git worktree into the check volume"
        );
        assert!(
            !volume_path.join(".git").exists(),
            "the workspace archive excludes Git metadata"
        );
        assert!(
            !volume_path.join("stale.txt").exists(),
            "staging must replace the volume, not merge into it"
        );
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0]["check"]["description"],
            "fixture environment check"
        );
        server.abort();
    }

    #[tokio::test]
    async fn concurrent_environment_check_registration_keeps_the_first_token() {
        let fixture = fixture();
        let handle = fixture
            .app
            .manager
            .allocate(&factory_native::execution::WorkspaceAllocation {
                attempt_id: "check-registration".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base(&fixture.repository),
                generation: 1,
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        let workspace_id = handle.workspace_id.clone();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let first_token = uuid::Uuid::new_v4().to_string();
        let second_token = uuid::Uuid::new_v4().to_string();
        let first = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 1, &volume, &first_token)
            .await
            .unwrap();
        assert!(matches!(
            fixture
                .app
                .manager
                .begin_environment_check(&workspace_id, 1, &volume, &second_token)
                .await,
            Err(ExecutionError::Conflict)
        ));
        assert!(
            fixture
                .app
                .manager
                .cancel_active(&workspace_id, 1)
                .await
                .unwrap(),
            "the first registration must remain cancellable"
        );
        {
            let calls = fixture.cancel_calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert!(
                calls[0].ends_with(&first_token),
                "cancellation must use the first check token, got {}",
                calls[0]
            );
        }
        assert!(
            fixture.app.manager.end_environment_check(&first),
            "finalizing the cancelled lease reports the cancellation it observed"
        );
        assert!(
            matches!(
                fixture
                    .app
                    .manager
                    .begin_environment_check(&workspace_id, 1, &volume, &second_token)
                    .await,
                Err(ExecutionError::Conflict)
            ),
            "a revoked generation cannot register a new check"
        );
    }

    #[tokio::test]
    async fn environment_check_fence_cancels_an_active_check_on_revocation() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (cancel_tx, cancel_rx) = tokio::sync::oneshot::channel();
        *fixture.cancel_tx.lock().unwrap() = Some(cancel_tx);
        let (broker_url, _captured, server) =
            fake_environment_broker_until_cancelled(started_tx, cancel_rx).await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-cancel", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let request = operation_request(
            &format!("/v1/workspaces/{workspace_id}/environment-check"),
            &capability,
            &grant,
            &body,
        );
        let pending = tokio::spawn(async move { router.oneshot(request).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(10), started_rx)
            .await
            .expect("the broker must receive the active check")
            .unwrap();
        let response = tokio::time::timeout(Duration::from_secs(15), pending)
            .await
            .expect("the fence must cancel the active check")
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let result = body_json(response).await;
        assert_eq!(result["code"], "ENVIRONMENT_CHECK_CANCELLED");
        let cancel_calls = fixture.cancel_calls.lock().unwrap();
        assert_eq!(cancel_calls.len(), 1);
        let (cancelled_volume, cancelled_token) = cancel_calls[0].split_once(':').unwrap();
        assert_eq!(cancelled_volume, volume);
        assert!(
            uuid::Uuid::parse_str(cancelled_token).is_ok(),
            "the per-check cancellation token must be carried to the broker"
        );
        server.abort();
    }

    /// Dropping the HTTP request must not orphan the check registration. The
    /// owning task cancels through the backend that owns the check and releases
    /// the registration only after that backend confirms termination.
    #[tokio::test]
    async fn environment_check_requester_drop_releases_the_registration() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (broker_cancel_tx, broker_cancel_rx) = tokio::sync::oneshot::channel();
        *fixture.cancel_tx.lock().unwrap() = Some(broker_cancel_tx);
        let (broker_url, captured, server) =
            fake_environment_broker_until_cancelled(started_tx, broker_cancel_rx).await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-drop", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let request = operation_request(
            &format!("/v1/workspaces/{workspace_id}/environment-check"),
            &capability,
            &grant,
            &body,
        );
        let pending_router = router.clone();
        let pending = tokio::spawn(async move { pending_router.oneshot(request).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(10), started_rx)
            .await
            .expect("the broker must receive the active check")
            .unwrap();
        // The requester disappears while the check is in flight.
        pending.abort();
        let _ = pending.await;
        let recovery =
            allocation_body_for_generation("environment-check-drop", &fixture.repository, 2);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let response = router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &recovery,
                ))
                .await
                .unwrap();
            if response.status().is_success() {
                break;
            }
            assert_eq!(
                response.status(),
                StatusCode::CONFLICT,
                "allocation must stay a typed conflict until the check is confirmed gone"
            );
            assert!(
                tokio::time::Instant::now() < deadline,
                "a dropped requester must not orphan the environment check registration"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            captured.lock().unwrap().len(),
            1,
            "the broker must receive exactly one check"
        );
        assert!(
            !fixture.cancel_calls.lock().unwrap().is_empty(),
            "cancellation must go through the backend that owns the check"
        );
        server.abort();
    }

    /// While the backend cannot confirm termination the registration stays, so
    /// a newer generation keeps receiving the typed conflict. Once the backend
    /// confirms, the orphaned registration is reclaimed through that authority.
    #[tokio::test]
    async fn environment_check_stays_fail_closed_until_cancellation_is_confirmed() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (broker_cancel_tx, broker_cancel_rx) = tokio::sync::oneshot::channel();
        *fixture.cancel_tx.lock().unwrap() = Some(broker_cancel_tx);
        let (broker_url, _captured, server) =
            fake_environment_broker_until_cancelled(started_tx, broker_cancel_rx).await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        fixture
            .cancel_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-unconfirmed", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let request = operation_request(
            &format!("/v1/workspaces/{workspace_id}/environment-check"),
            &capability,
            &grant,
            &body,
        );
        let pending_router = router.clone();
        let pending = tokio::spawn(async move { pending_router.oneshot(request).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(10), started_rx)
            .await
            .expect("the broker must receive the active check")
            .unwrap();
        pending.abort();
        let _ = pending.await;
        let recovery =
            allocation_body_for_generation("environment-check-unconfirmed", &fixture.repository, 2);
        for _ in 0..8 {
            let response = router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &recovery,
                ))
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::CONFLICT,
                "an unconfirmed cancellation must stay fail-closed"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        fixture
            .cancel_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let response = router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &recovery,
                ))
                .await
                .unwrap();
            if response.status().is_success() {
                break;
            }
            assert_eq!(response.status(), StatusCode::CONFLICT);
            assert!(
                tokio::time::Instant::now() < deadline,
                "a confirmed cancellation must let the newer generation recover"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        server.abort();
    }

    /// A fence cancellation that the owning backend cannot confirm must not
    /// release the registration when the broker later completes. The workspace
    /// stays fail-closed until a backend confirmation actually exists.
    #[tokio::test]
    async fn unconfirmed_fence_cancellation_keeps_the_registration_until_confirmed() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (broker_cancel_tx, broker_cancel_rx) = tokio::sync::oneshot::channel();
        *fixture.cancel_tx.lock().unwrap() = Some(broker_cancel_tx);
        let (broker_url, _captured, server) =
            fake_environment_broker_until_cancelled(started_tx, broker_cancel_rx).await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        fixture
            .cancel_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-fence-failure", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let request = operation_request(
            &format!("/v1/workspaces/{workspace_id}/environment-check"),
            &capability,
            &grant,
            &body,
        );
        let pending_router = router.clone();
        let pending = tokio::spawn(async move { pending_router.oneshot(request).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(10), started_rx)
            .await
            .expect("the broker must receive the active check")
            .unwrap();
        // The operation fence revokes the grant, cannot confirm the
        // cancellation, and the broker then reports the check as failed.
        let response = tokio::time::timeout(Duration::from_secs(15), pending)
            .await
            .expect("the fence must attempt the cancellation")
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(
            !fixture.cancel_calls.lock().unwrap().is_empty(),
            "the fence must go through the backend that owns the check"
        );
        let recovery = allocation_body_for_generation(
            "environment-check-fence-failure",
            &fixture.repository,
            2,
        );
        let blocked = router
            .clone()
            .oneshot(json_request(
                "/v1/workspaces",
                Some(TEST_WORKER_TOKEN),
                &recovery,
            ))
            .await
            .unwrap();
        assert_eq!(
            blocked.status(),
            StatusCode::CONFLICT,
            "a broker completion must not release an unconfirmed cancellation"
        );
        fixture
            .cancel_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let response = router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &recovery,
                ))
                .await
                .unwrap();
            if response.status().is_success() {
                break;
            }
            assert_eq!(response.status(), StatusCode::CONFLICT);
            assert!(
                tokio::time::Instant::now() < deadline,
                "a confirmed cancellation must let the newer generation recover"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        server.abort();
    }

    /// An orphaned registration in the same generation must not block the next
    /// registration forever: it is reclaimed through backend confirmation only.
    #[tokio::test]
    async fn same_generation_orphan_is_reclaimed_by_the_next_registration() {
        let fixture = fixture();
        let allocate = allocation_body("environment-check-same-generation", &fixture.repository);
        let handle = body_json(
            build_router(fixture.app.clone())
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let abandoned_token = uuid::Uuid::new_v4().to_string();
        let abandoned = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 1, &volume, &abandoned_token)
            .await
            .unwrap();
        abandoned.mark_orphaned();
        fixture
            .cancel_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            matches!(
                fixture
                    .app
                    .manager
                    .begin_environment_check(
                        &workspace_id,
                        1,
                        &volume,
                        &uuid::Uuid::new_v4().to_string()
                    )
                    .await,
                Err(ExecutionError::Conflict)
            ),
            "an unconfirmed orphan must keep the workspace fail-closed"
        );
        fixture
            .cancel_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let reclaimed_token = uuid::Uuid::new_v4().to_string();
        let reclaimed = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 1, &volume, &reclaimed_token)
            .await
            .expect("a confirmed orphan must be reclaimed");
        assert!(
            fixture
                .cancel_calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call.ends_with(&abandoned_token)),
            "reclamation must cancel the abandoned check through the backend"
        );
        assert!(
            fixture.app.manager.end_environment_check(&abandoned),
            "the stale lease only reports its own confirmed cancellation"
        );
        assert!(
            matches!(
                fixture
                    .app
                    .manager
                    .begin_environment_check(
                        &workspace_id,
                        1,
                        &volume,
                        &uuid::Uuid::new_v4().to_string()
                    )
                    .await,
                Err(ExecutionError::Conflict)
            ),
            "the reclaimed registration must stay in place"
        );
        assert!(!fixture.app.manager.end_environment_check(&reclaimed));
    }

    /// A task aborted after a confirmed cancellation must not leave a token
    /// behind that blocks a newer check. Cancellation state lives in the lease,
    /// so only the abandoned lease observes it.
    #[tokio::test]
    async fn confirmed_cancellation_leaves_no_residue_after_an_aborted_task() {
        let fixture = fixture();
        let handle = fixture
            .app
            .manager
            .allocate(&factory_native::execution::WorkspaceAllocation {
                attempt_id: "environment-check-aborted-task".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base(&fixture.repository),
                generation: 1,
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        let workspace_id = handle.workspace_id.clone();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let abandoned = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 1, &volume, &uuid::Uuid::new_v4().to_string())
            .await
            .unwrap();
        assert!(
            fixture
                .app
                .manager
                .cancel_active(&workspace_id, 1)
                .await
                .unwrap(),
            "the fence must cancel the registered check"
        );
        assert!(abandoned.cancellation_requested());
        assert!(abandoned.cancellation_confirmed());
        // The owning task is aborted here: no finalization follows.
        let next = factory_native::execution::WorkspaceAllocation {
            attempt_id: "environment-check-aborted-task".into(),
            repository: fixture.repository.to_string_lossy().into_owned(),
            base_commit: base(&fixture.repository),
            generation: 2,
            action_spec_sha256: String::new(),
            attempt_grant: String::new(),
        };
        fixture
            .app
            .manager
            .allocate(&next)
            .await
            .expect("a confirmed cancellation must not block the newer generation");
        let fresh = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 2, &volume, &uuid::Uuid::new_v4().to_string())
            .await
            .expect("no token from the aborted task may block a fresh registration");
        fixture
            .app
            .manager
            .stage_workspace_for_check(&workspace_id, 2, Some(&fresh))
            .await
            .expect("the fresh check must stage");
        assert!(
            fixture
                .app
                .manager
                .stage_workspace_for_check(&workspace_id, 2, Some(&abandoned))
                .await
                .is_err(),
            "the abandoned lease keeps only its own cancellation state"
        );
        assert!(!fixture.app.manager.end_environment_check(&fresh));
    }

    /// Teardown must not delete a workspace volume under an unconfirmed check.
    #[tokio::test]
    async fn cleanup_refuses_an_unconfirmed_check_and_clears_after_confirmation() {
        let fixture = fixture();
        let handle = fixture
            .app
            .manager
            .allocate(&factory_native::execution::WorkspaceAllocation {
                attempt_id: "environment-check-cleanup".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base(&fixture.repository),
                generation: 1,
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        let workspace_id = handle.workspace_id.clone();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let token = uuid::Uuid::new_v4().to_string();
        let lease = fixture
            .app
            .manager
            .begin_environment_check(&workspace_id, 1, &volume, &token)
            .await
            .unwrap();
        fixture
            .cancel_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(
            matches!(
                fixture.app.manager.cleanup(&workspace_id, 1).await,
                Err(ExecutionError::Conflict)
            ),
            "an unconfirmed check must refuse teardown"
        );
        assert!(
            matches!(
                fixture
                    .app
                    .manager
                    .begin_environment_check(
                        &workspace_id,
                        1,
                        &volume,
                        &uuid::Uuid::new_v4().to_string()
                    )
                    .await,
                Err(ExecutionError::Conflict)
            ),
            "the registration must survive the refused teardown"
        );
        fixture
            .cancel_fails
            .store(false, std::sync::atomic::Ordering::SeqCst);
        fixture
            .app
            .manager
            .cleanup(&workspace_id, 1)
            .await
            .expect("a confirmed cancellation must allow teardown");
        assert!(
            fixture.app.manager.end_environment_check(&lease),
            "teardown reports the confirmed cancellation it performed"
        );
    }

    /// A late revocation of an older generation must not poison the newer
    /// generation's check.
    #[tokio::test]
    async fn revocation_of_an_older_generation_does_not_block_the_newer_check() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (broker_url, _captured, server) = fake_environment_broker().await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let attempt = "environment-check-stale-revocation";
        let first = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body_for_generation(attempt, &fixture.repository, 1),
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = first["workspaceId"].as_str().unwrap().to_owned();
        // The revocation of generation 1 lands before any check registers.
        assert!(
            !fixture
                .app
                .manager
                .cancel_active(&workspace_id, 1)
                .await
                .unwrap(),
            "no check or execution was registered yet"
        );
        let second = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body_for_generation(attempt, &fixture.repository, 2),
                ))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(second["generation"], 2);
        let capability = second["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&second, "run", &body);
        let response = router
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/environment-check"),
                &capability,
                &grant,
                &body,
            ))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "a revocation recorded for generation 1 must not block generation 2"
        );
        server.abort();
    }

    #[tokio::test]
    async fn environment_check_requires_grant_exact_image_and_configured_builder() {
        let mut fixture = fixture();
        let digest_file = fixture.root.join("environment-builder.digest");
        fs::write(&digest_file, format!("{TEST_ENV_BUILDER_DIGEST}\n")).unwrap();
        let (broker_url, _captured, server) = fake_environment_broker().await;
        {
            let app = Arc::get_mut(&mut fixture.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
            app.environment_builder = Some(EnvironmentBuilderAllowlist {
                image: TEST_ENV_BUILDER_IMAGE.into(),
                digest_file,
            });
        }
        let router = build_router(fixture.app.clone());
        let allocate = allocation_body("environment-check-refusal", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let uri = format!("/v1/workspaces/{workspace_id}/environment-check");
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let unauthenticated = router
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(&uri)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        let ungranted = router
            .clone()
            .oneshot(json_request(&uri, Some(&capability), &body))
            .await
            .unwrap();
        assert_eq!(ungranted.status(), StatusCode::FORBIDDEN);

        let mut wrong_argv = body.clone();
        wrong_argv["check"]["argv"] = json!(["/bin/sh", "-c", "printf 'other\\n'"]);
        let response = router
            .clone()
            .oneshot(operation_request(&uri, &capability, &grant, &wrong_argv))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let mut wrong_image = body.clone();
        wrong_image["image"] = json!("localhost/other-builder:dev");
        let response = router
            .clone()
            .oneshot(operation_request(&uri, &capability, &grant, &wrong_image))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "a valid grant for one image must not authorize another image"
        );
        let wrong_grant = operation_grant(&handle, "run", &wrong_image);
        let response = router
            .clone()
            .oneshot(operation_request(
                &uri,
                &capability,
                &wrong_grant,
                &wrong_image,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            body_json(response).await["code"],
            "ENVIRONMENT_HASH_MISMATCH"
        );
        server.abort();

        let mut unconfigured = self::fixture();
        let (broker_url, _captured, broker_server) = fake_environment_broker().await;
        {
            let app = Arc::get_mut(&mut unconfigured.app).unwrap();
            app.environment_broker = Some(
                RuntimeBrokerClient::new(
                    &broker_url,
                    TEST_TOKEN.to_owned(),
                    ResourceOwner::Supervisor,
                )
                .unwrap(),
            );
        }
        let router = build_router(unconfigured.app.clone());
        let allocate = allocation_body("environment-check-unconfigured", &unconfigured.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let body = environment_check_body();
        let grant = operation_grant(&handle, "run", &body);
        let response = router
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/environment-check"),
                &capability,
                &grant,
                &body,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        broker_server.abort();
    }

    #[tokio::test]
    async fn rejects_invalid_input_and_unknown_fields() {
        let fixture = fixture();
        let router = build_router(fixture.app.clone());
        let outside = fixture.root.join("outside");
        fs::create_dir(&outside).unwrap();
        let outside_body = allocation_body("outside", &outside);
        assert_eq!(
            status(
                &router,
                json_request("/v1/workspaces", Some(TEST_WORKER_TOKEN), &outside_body)
            )
            .await,
            StatusCode::BAD_REQUEST
        );
        let allocate = allocation_body("attempt-2", &fixture.repository);
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocate,
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap();
        let capability = handle["capability"].as_str().unwrap();
        for execution in [
            json!({"image": "test/image:1", "argv": [], "timeoutSecs": 30}),
            json!({"image": "other/image:1", "argv": ["/bin/true"], "timeoutSecs": 30}),
            json!({"image": "test/image:1", "argv": ["/bin/true"], "timeoutSecs": 0}),
            json!({"image": "test/image:1", "argv": ["/bin/true"], "timeoutSecs": MAX_EXECUTION_RUNTIME.as_secs() + 1}),
            json!({"image": "test/image:1", "argv": ["/bin/true"], "timeoutSecs": 30, "network": "host"}),
        ] {
            assert!(
                status(
                    &router,
                    json_request(
                        &format!("/v1/workspaces/{workspace_id}/execute"),
                        Some(capability),
                        &execution
                    )
                )
                .await
                .is_client_error(),
                "unexpected status for {execution}"
            );
        }
    }

    #[test]
    fn supervisor_tokens_are_bounded_distinct_and_separate_from_other_roles() {
        let admin = "a".repeat(32);
        let worker = "b".repeat(32);
        assert!(validate_supervisor_tokens(&admin, &worker).is_ok());
        assert!(validate_supervisor_tokens("short", &worker).is_err());
        assert!(validate_supervisor_tokens(&admin, "short").is_err());
        assert!(validate_supervisor_tokens(&admin, &admin).is_err());

        let variable = "FACTORY_REVIEWER_TOKEN";
        let previous = env::var(variable).ok();
        unsafe { env::set_var(variable, &worker) };
        let result = ensure_distinct_from_other_roles("FACTORY_SUPERVISOR_WORKER_TOKEN", &worker);
        match previous {
            Some(previous) => unsafe { env::set_var(variable, previous) },
            None => unsafe { env::remove_var(variable) },
        }
        assert!(result.is_err());
        assert!(
            result.unwrap_err().contains(
                "FACTORY_SUPERVISOR_WORKER_TOKEN must differ from FACTORY_REVIEWER_TOKEN"
            )
        );
    }

    #[tokio::test]
    async fn run_operation_grant_binds_the_exact_image() {
        let mut fixture = fixture();
        Arc::get_mut(&mut fixture.app)
            .unwrap()
            .allowed_images
            .insert("test/image:2".into());
        let router = build_router(fixture.app.clone());
        let handle = body_json(
            router
                .clone()
                .oneshot(json_request(
                    "/v1/workspaces",
                    Some(TEST_WORKER_TOKEN),
                    &allocation_body("attempt-run-image", &fixture.repository),
                ))
                .await
                .unwrap(),
        )
        .await;
        let workspace_id = handle["workspaceId"].as_str().unwrap().to_owned();
        let capability = handle["capability"].as_str().unwrap().to_owned();
        let run = json!({
            "image": "test/image:1",
            "argv": ["/bin/sh", "-c", "printf 'http\\n' > result.txt"],
            "timeoutSecs": 30
        });
        let grant = operation_grant(&handle, "run", &run);
        let mut changed = run.clone();
        changed["image"] = json!("test/image:2");
        let response = router
            .clone()
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/run"),
                &capability,
                &grant,
                &changed,
            ))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "changing the allowlisted image under a valid grant must be rejected"
        );
        let response = router
            .oneshot(operation_request(
                &format!("/v1/workspaces/{workspace_id}/run"),
                &capability,
                &grant,
                &run,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn integrate_requires_worker_token_and_matching_core_grant() {
        let fixture = fixture();
        let repository = &fixture.repository;
        let base_commit = base(repository);
        git(
            repository,
            &["checkout", "-q", "-b", "candidate-a", &base_commit],
        );
        fs::write(repository.join("a.txt"), "a\n").unwrap();
        git(repository, &["add", "a.txt"]);
        git(repository, &["commit", "-qm", "candidate a"]);
        let candidate_a = base(repository);
        git(repository, &["checkout", "-q", &base_commit]);
        git(
            repository,
            &["checkout", "-q", "-b", "candidate-b", &base_commit],
        );
        fs::write(repository.join("b.txt"), "b\n").unwrap();
        git(repository, &["add", "b.txt"]);
        git(repository, &["commit", "-qm", "candidate b"]);
        let candidate_b = base(repository);
        git(repository, &["checkout", "-q", &base_commit]);

        let candidates = vec![candidate_a.clone(), candidate_b.clone()];
        let body = json!({
            "repository": repository.to_string_lossy(),
            "baseCommit": base_commit,
            "candidateCommits": candidates
        });
        let grant = integrate_grant(&repository.to_string_lossy(), &base_commit, &candidates);
        let request = |token: &str, grant: Option<&str>| {
            let mut builder = Request::builder()
                .method("POST")
                .uri("/v1/integrate")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"));
            if let Some(grant) = grant {
                builder = builder.header("x-factory-operation-grant", grant);
            }
            builder.body(Body::from(body.to_string())).unwrap()
        };
        let router = build_router(fixture.app.clone());
        assert_eq!(
            status(&router, request(TEST_WORKER_TOKEN, None)).await,
            StatusCode::FORBIDDEN,
            "a Worker token alone cannot integrate"
        );
        assert_eq!(
            status(&router, request(TEST_TOKEN, Some(&grant))).await,
            StatusCode::UNAUTHORIZED,
            "the admin token cannot call the Worker integration endpoint"
        );
        let mut reordered = body.clone();
        reordered["candidateCommits"] = json!([candidate_b, candidate_a]);
        let reordered_request = Request::builder()
            .method("POST")
            .uri("/v1/integrate")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {TEST_WORKER_TOKEN}"))
            .header("x-factory-operation-grant", &grant)
            .body(Body::from(reordered.to_string()))
            .unwrap();
        assert_eq!(
            status(&router, reordered_request).await,
            StatusCode::FORBIDDEN,
            "the grant digest must bind the exact candidate list"
        );
        let response = router
            .clone()
            .oneshot(request(TEST_WORKER_TOKEN, Some(&grant)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let integrated = body_json(response).await;
        assert!(integrated["commit_sha"].as_str().is_some());
        assert_eq!(
            status(&router, request(TEST_WORKER_TOKEN, Some(&grant))).await,
            StatusCode::FORBIDDEN,
            "an integration grant nonce cannot be replayed"
        );
    }

    #[tokio::test]
    async fn fence_client_or_url_failure_cancels_active_check() {
        let mut fixture = fixture();
        let handle = fixture
            .app
            .manager
            .allocate(&factory_native::execution::WorkspaceAllocation {
                attempt_id: "fence-url-failure".into(),
                repository: fixture.repository.to_string_lossy().into_owned(),
                base_commit: base(&fixture.repository),
                generation: 1,
                action_spec_sha256: String::new(),
                attempt_grant: String::new(),
            })
            .await
            .unwrap();
        let workspace_id = handle.workspace_id.clone();
        let volume = fixture.app.manager.workspace_volume(&workspace_id).unwrap();
        let _lease = fixture
            .app
            .manager
            .begin_environment_check(
                &workspace_id,
                handle.generation,
                &volume,
                "fence-token-123456",
            )
            .await
            .unwrap();
        Arc::get_mut(&mut fixture.app).unwrap().core_url =
            reqwest::Url::parse("mailto:fence@example.invalid").unwrap();
        let fence = spawn_operation_fence(
            fixture.app.clone(),
            Some((workspace_id, handle.generation)),
            "grant".into(),
        );
        tokio::time::timeout(Duration::from_secs(5), fence)
            .await
            .expect("fence task exits without panic")
            .unwrap();
        assert!(
            !fixture.cancel_calls.lock().unwrap().is_empty(),
            "a fence that cannot join the Core validation URL must still cancel actively"
        );
    }
}
