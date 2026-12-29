//! Narrow trusted runtime broker for the dedicated Factory execution engine.
//!
//! The broker owns the only interface to the nested Podman engine. It accepts
//! typed, policy-bounded operations from the trusted Supervisor, verifier and
//! provider runtime: create/remove named volumes, import/export workspace
//! archives, run an ephemeral network-disabled child container, and manage a
//! provider session container. It never exposes the Podman socket or CLI and
//! never accepts arbitrary Podman arguments, host paths or images.
//!
//! The nested engine runs inside the rootless outer container's user
//! namespace. It is a candidate TRUSTED_LOCAL boundary, not certified
//! isolation. See docs/security/container-runtime.md.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    io::Cursor,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use factory_native::dependency_egress::{self, EgressAllowlist, PeerSubnet};
use factory_native::podman_adapter::{self, DiscoveryEnv, EngineApi, PodmanEngine};
use factory_native::secure_compare::constant_time_eq;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time,
};

use factory_native::planning::identity_facts::{
    IDENTITY_FACTS_CONTEXT, IDENTITY_FACTS_SCHEMA_VERSION, IdentityFactsChallenge,
    IdentityFactsEnvelope, IdentityFactsManifest, IdentityFactsReceipt, validate_manifest,
};
#[cfg(test)]
use factory_native::planning::identity_facts::{IdentityFactsMode, OperationRoot};
use factory_native::runtime_broker::{
    ENVIRONMENT_BUILD_ROUTE, ENVIRONMENT_CHECK_CANCEL_ROUTE, ENVIRONMENT_CHECK_ROUTE,
    ENVIRONMENT_IDENTITY_FACTS_ROUTE, ENVIRONMENT_INSTALL_ROUTE, ENVIRONMENT_RESOLVE_ROUTE,
    EnvironmentBrokerOperation, EnvironmentBrokerRequest, EnvironmentCheckRequest,
    EnvironmentCheckStatus, MAX_ENVIRONMENT_REQUEST_BYTES, MAX_ENVIRONMENT_WORKSPACE_BYTES,
    MAX_ENVIRONMENT_WORKSPACE_FILE_BYTES, MAX_ENVIRONMENT_WORKSPACE_FILES,
    MAX_RESOURCE_INVENTORY_BYTES, ManagedResources, ResourceOwner, is_valid_check_token,
    is_valid_container_name, is_valid_exec_container_name, is_valid_provider_container_name,
    is_valid_volume_name, legacy_workspace_identity_matches, parse_container_inventory,
    parse_container_labels, parse_volume_inventory, parse_volume_labels, resource_owner_matches,
    volume_identity_matches,
};

const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: usize = 128 * 1024 * 1024;
const MAX_STREAM_BYTES: usize = 1024 * 1024;
const MAX_ARGV_ITEMS: usize = 256;
const MAX_ARG_BYTES: usize = 16 * 1024;
const MAX_ARGV_BYTES: usize = 64 * 1024;
const MAX_ENV_ITEMS: usize = 32;
const MAX_ENV_BYTES: usize = 64 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_EXECUTION_RUNTIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAX_PROVIDER_RUNTIME: Duration = Duration::from_secs(60 * 60);
const MANAGED_LABEL: &str = "io.software-factory.managed=true";
const WORKSPACE_LABEL: &str = "io.software-factory.workspace";
const OWNER_LABEL: &str = "io.software-factory.owner";
const RESOURCE_LOCK_ENTRIES: usize = 4096;
const MAX_ACTIVE_EXECUTIONS: usize = 4096;
const DEPENDENCY_EGRESS_UNAVAILABLE: &str = "DEPENDENCY_EGRESS_UNAVAILABLE";
const DEPENDENCY_RUNTIME_UNAVAILABLE: &str = "DEPENDENCY_RUNTIME_UNAVAILABLE";
const MAX_DEPENDENCY_HEALTH_REASON: usize = 512;
const OWNER_TOKEN_FILES: [(ResourceOwner, &str); 4] = [
    (ResourceOwner::Supervisor, "runtime-broker-supervisor.token"),
    (ResourceOwner::Verifier, "runtime-broker-verifier.token"),
    (ResourceOwner::Provider, "runtime-broker-provider.token"),
    (
        ResourceOwner::Environment,
        "runtime-broker-environment.token",
    ),
];
const ENVIRONMENT_MAX_LOG_BYTES: usize = 1024 * 1024;
const ENVIRONMENT_EGRESS_PORT: u16 = 18081;
const ENVIRONMENT_EGRESS_SLOTS: u8 = 64;

/// Each concurrent environment fetch slot listens on its own gateway port.
/// The fallback listener is wildcard-bound inside the runtime container, so a
/// shared port would make a second concurrent environment build fail with
/// `EADDRINUSE` even though it has its own isolated bridge subnet and slot.
fn environment_egress_port(slot: u8) -> u16 {
    ENVIRONMENT_EGRESS_PORT.saturating_add(u16::from(slot.saturating_sub(1)))
}
const ENVIRONMENT_NETWORK_PREFIX: &str = "factory-env-egress-";
const ENVIRONMENT_NIX_STORE_VOLUME: &str = "factory-env-nix-store";
const ENVIRONMENT_BUILDER_LABEL: &str = "io.software-factory.environment-builder.source-digest";
const ENVIRONMENT_CACHE_LABEL: &str = "io.software-factory.environment-cache";
const ENVIRONMENT_CACHE_QUARANTINE_SUFFIX: &str = "-quarantine";
const ENVIRONMENT_FETCH_RECOVERY_REQUEST_FILE: &str = "request-fetch-recovery.json";
const MAX_ENVIRONMENT_CACHE_VOLUMES: usize = 8;
const MAX_ENVIRONMENT_DISK_MIB: u32 = 262_144;
const ENVIRONMENT_BUILDER_POLICY_LABEL: &str =
    "io.software-factory.environment-builder.policy-revision";

const PROVIDER_ENV_KEYS: [&str; 19] = [
    "FACTORY_PROVIDER_SOCKET",
    "FACTORY_PROVIDER_TCP",
    "FACTORY_EGRESS_LISTEN_PORT",
    "FACTORY_EGRESS_SOCKET",
    "OPENAI_API_KEY",
    "OPENCODE_CONFIG_CONTENT",
    "OPENCODE_SERVER_PASSWORD",
    "CODEX_HOME",
    "HOME",
    "TMPDIR",
    "PATH",
    "FACTORY_PROVIDER_KIND",
    "FACTORY_PROVIDER_MODEL",
    "FACTORY_FIXTURE_PROVIDER_DIR",
    "FACTORY_FIXTURE_FILE",
    "FACTORY_FIXTURE_CONTENT",
    "FACTORY_FIXTURE_PROVIDER_MODEL",
    "FACTORY_FIXTURE_PROVIDER_USE_EGRESS",
    "LANG",
];

#[derive(Clone)]
struct OwnerTokens {
    entries: Vec<(ResourceOwner, String)>,
}

/// Implemented provider adapters plus the deterministic fixture test seam.
fn provider_kind_supported(kind: &str) -> bool {
    kind.is_empty()
        || kind == "fixture"
        || factory_native::provider_adapter::ProviderAdapter::from_adapter_id(kind).is_some()
}

impl OwnerTokens {
    fn from_directory(directory: &Path) -> Result<Self, String> {
        let mut entries: Vec<(ResourceOwner, String)> = Vec::new();
        for (owner, file) in OWNER_TOKEN_FILES {
            let path = directory.join(file);
            let token = std::fs::read_to_string(&path)
                .map_err(|_| format!("runtime broker owner token {} is unavailable", file))?
                .trim_end_matches(['\r', '\n'])
                .to_owned();
            if token.len() < 32 || token.len() > 4096 || token.contains('\0') {
                return Err(format!("runtime broker owner token {file} is invalid"));
            }
            if entries
                .iter()
                .any(|(_, existing)| constant_time_eq(existing.as_bytes(), token.as_bytes()))
            {
                return Err("runtime broker owner tokens must be distinct".into());
            }
            entries.push((owner, token));
        }
        Ok(Self { entries })
    }

    fn authenticate(&self, headers: &HeaderMap) -> Option<ResourceOwner> {
        let value = headers
            .get("authorization")?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")?;
        let mut matched = None;
        for (owner, token) in &self.entries {
            if constant_time_eq(value.as_bytes(), token.as_bytes()) {
                matched = Some(*owner);
            }
        }
        matched
    }

    fn token(&self, owner: ResourceOwner) -> Option<&str> {
        self.entries
            .iter()
            .find(|(candidate, _)| *candidate == owner)
            .map(|(_, token)| token.as_str())
    }
}

enum MutationError {
    Conflict(&'static str),
    Failed(String),
}

/// Active execution identity, registered under the volume lock for the short
/// validation window and removed only after confirmed container cleanup. The
/// registry reserves both the volume and the container name atomically. Volume
/// delete/reset/import/export checks this registry instead of holding a lock
/// across the execution lifetime.
struct ActiveExecutions {
    entries: std::sync::Mutex<ActiveEntries>,
}

struct ActiveEntry {
    container: String,
    check_token: Option<String>,
}

#[derive(Default)]
struct ActiveEntries {
    volumes: HashMap<String, ActiveEntry>,
    containers: std::collections::HashSet<String>,
}

enum ActiveCheckLookup {
    Matching(String),
    OtherCheck,
    NotCheck,
}

impl ActiveExecutions {
    fn new() -> Self {
        Self {
            entries: std::sync::Mutex::new(ActiveEntries::default()),
        }
    }

    fn register(&self, volume: &str, container: &str) -> bool {
        self.register_entry(volume, container, None)
    }

    fn register_check(&self, volume: &str, container: &str, check_token: &str) -> bool {
        self.register_entry(volume, container, Some(check_token.to_owned()))
    }

    fn register_entry(&self, volume: &str, container: &str, check_token: Option<String>) -> bool {
        let mut entries = self.entries.lock().unwrap();
        if entries.volumes.len() >= MAX_ACTIVE_EXECUTIONS
            || entries.volumes.contains_key(volume)
            || entries.containers.contains(container)
        {
            return false;
        }
        entries.volumes.insert(
            volume.to_owned(),
            ActiveEntry {
                container: container.to_owned(),
                check_token,
            },
        );
        entries.containers.insert(container.to_owned());
        true
    }

    fn remove(&self, volume: &str, container: &str) {
        let mut entries = self.entries.lock().unwrap();
        if entries
            .volumes
            .get(volume)
            .map(|entry| entry.container.as_str())
            == Some(container)
        {
            entries.volumes.remove(volume);
            entries.containers.remove(container);
        }
    }

    fn is_active(&self, volume: &str) -> bool {
        self.entries.lock().unwrap().volumes.contains_key(volume)
    }

    /// Look up the active check for this exact volume and token. A token that
    /// belongs to a different check must never select or remove this entry.
    fn check_for(&self, volume: &str, check_token: &str) -> Option<ActiveCheckLookup> {
        self.entries
            .lock()
            .unwrap()
            .volumes
            .get(volume)
            .map(|entry| match entry.check_token.as_deref() {
                Some(token) if token == check_token => {
                    ActiveCheckLookup::Matching(entry.container.clone())
                }
                Some(_) => ActiveCheckLookup::OtherCheck,
                None => ActiveCheckLookup::NotCheck,
            })
    }
}

const CHECK_CANCELLATION_TTL: std::time::Duration = std::time::Duration::from_secs(600);
const MAX_CHECK_CANCELLATIONS: usize = 100_000;

/// Cancellation tombstones for environment check tokens. A revocation can
/// arrive before the broker has validated and registered the check; recording
/// the token here lets the check handler refuse to start even though no
/// container exists yet.
struct CheckCancellations {
    entries: std::sync::Mutex<std::collections::HashMap<String, (String, std::time::Instant)>>,
}

impl CheckCancellations {
    fn new() -> Self {
        Self {
            entries: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Record a cancellation. Returns false only when the bounded table is
    /// full of live tokens; the caller must then fail closed rather than
    /// pretending the check was cancelled.
    fn cancel(&self, check_token: &str, workspace_volume: &str) -> bool {
        let now = std::time::Instant::now();
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|_, (_, expiry)| *expiry > now);
        if !entries.contains_key(check_token) && entries.len() >= MAX_CHECK_CANCELLATIONS {
            return false;
        }
        entries.insert(
            check_token.to_owned(),
            (workspace_volume.to_owned(), now + CHECK_CANCELLATION_TTL),
        );
        true
    }

    fn is_cancelled(&self, check_token: &str, workspace_volume: &str) -> bool {
        let now = std::time::Instant::now();
        let mut entries = self.entries.lock().unwrap();
        match entries.get(check_token) {
            Some((volume, expiry)) if *expiry > now => volume == workspace_volume,
            Some(_) => {
                entries.remove(check_token);
                false
            }
            None => false,
        }
    }
}

/// Exact per-resource-name async locks. The exact table is permanently bounded.
/// Entries are never reclaimed: a name that once fell back to the overflow lock
/// must keep that identity forever, because reclaiming an idle exact entry could
/// later create a second lock for the same overflowed name. Names beyond the
/// table capacity intentionally serialize on one overflow lock. Locks are never
/// held across a long execution; the active-execution registry provides volume
/// exclusion for the run lifetime.
struct ResourceLocks {
    entries: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    overflow: Arc<tokio::sync::Mutex<()>>,
}

impl ResourceLocks {
    fn new() -> Self {
        Self {
            entries: std::sync::Mutex::new(HashMap::new()),
            overflow: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    fn acquire_with_limit(&self, name: &str, limit: usize) -> Arc<tokio::sync::Mutex<()>> {
        let mut entries = self.entries.lock().unwrap();
        if let Some(lock) = entries.get(name) {
            return Arc::clone(lock);
        }
        if entries.len() >= limit {
            return Arc::clone(&self.overflow);
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        entries.insert(name.to_owned(), Arc::clone(&lock));
        lock
    }
}

impl std::fmt::Display for MutationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict(message) => formatter.write_str(message),
            Self::Failed(message) => formatter.write_str(message),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DependencyAcquisitionState {
    Enabled {
        network: String,
        proxy_url: String,
        binding: &'static str,
    },
    Disabled {
        code: &'static str,
        reason: String,
    },
}

impl DependencyAcquisitionState {
    fn enabled(network: String, proxy_url: String, binding: &'static str) -> Self {
        Self::Enabled {
            network,
            proxy_url,
            binding,
        }
    }

    fn disabled(code: &'static str, reason: impl Into<String>) -> Self {
        Self::Disabled {
            code,
            reason: bounded_dependency_reason(&reason.into()),
        }
    }

    fn health_projection(&self) -> serde_json::Value {
        match self {
            Self::Enabled {
                network,
                proxy_url,
                binding,
            } => json!({
                "enabled": true,
                "network": network,
                "proxy": proxy_url,
                "binding": binding,
            }),
            Self::Disabled { code, reason } => json!({
                "enabled": false,
                "code": code,
                "reason": reason,
            }),
        }
    }
}

struct DependencySetup {
    state: DependencyAcquisitionState,
    service: Option<Arc<factory_native::dependency_service::DependencyService>>,
    proxy: Option<dependency_egress::RunningProxy>,
}

struct DependencySetupFailure {
    code: &'static str,
    reason: String,
}

impl DependencySetupFailure {
    fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
        }
    }
}

#[derive(Clone, Debug)]
struct EnvironmentBuilderRuntime {
    status: &'static str,
    image: String,
    digest: String,
    image_id: String,
    platform: String,
    policy_revision: String,
    reason: String,
}

impl EnvironmentBuilderRuntime {
    fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            status: "UNAVAILABLE",
            image: String::new(),
            digest: String::new(),
            image_id: String::new(),
            platform: String::new(),
            policy_revision: String::new(),
            reason: bounded_dependency_reason(&reason.into()),
        }
    }

    fn ready(
        image: String,
        digest: String,
        image_id: String,
        platform: String,
        policy_revision: String,
    ) -> Self {
        Self {
            status: "READY",
            image,
            digest,
            image_id,
            platform,
            policy_revision,
            reason: String::new(),
        }
    }

    fn health_projection(&self) -> Value {
        json!({
            "status": self.status,
            "image": self.image,
            "digest": self.digest,
            "platform": self.platform,
            "policyRevision": self.policy_revision,
            "reason": self.reason,
        })
    }
}

/// Durable broker-side blocklist for per-spec caches whose resource-limit
/// purge could not be confirmed. The ledger is the source of truth; an
/// in-memory set makes the block effective immediately. If the ledger cannot
/// be read or written, all cache reuse is denied until the broker restarts.
const MAX_ENVIRONMENT_CACHE_QUARANTINE_ENTRIES: usize = 64;

struct EnvironmentCacheQuarantine {
    path: PathBuf,
    blocked: std::sync::Mutex<BTreeSet<String>>,
    ledger_failed: AtomicBool,
    max_entries: usize,
}

impl EnvironmentCacheQuarantine {
    fn load(path: PathBuf) -> Self {
        Self::load_with_limit(path, MAX_ENVIRONMENT_CACHE_QUARANTINE_ENTRIES)
    }

    fn load_with_limit(path: PathBuf, max_entries: usize) -> Self {
        let mut ledger_failed = false;
        let blocked = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Vec<String>>(&bytes) {
                Ok(entries) if entries.len() > max_entries => {
                    tracing::error!(
                        entries = entries.len(),
                        max_entries,
                        "environment cache quarantine ledger exceeds its bound"
                    );
                    ledger_failed = true;
                    BTreeSet::new()
                }
                Ok(entries) => entries
                    .into_iter()
                    .filter(|name| name.starts_with("factory-env-cache-"))
                    .collect(),
                Err(error) => {
                    tracing::error!(%error, "environment cache quarantine ledger is invalid");
                    ledger_failed = true;
                    BTreeSet::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => {
                tracing::error!(%error, "environment cache quarantine ledger is unreadable");
                ledger_failed = true;
                BTreeSet::new()
            }
        };
        Self {
            path,
            blocked: std::sync::Mutex::new(blocked),
            ledger_failed: AtomicBool::new(ledger_failed),
            max_entries,
        }
    }

    fn is_blocked(&self, cache: &str) -> bool {
        self.ledger_failed.load(AtomicOrdering::SeqCst)
            || self
                .blocked
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .contains(cache)
    }

    fn reuse_denied(&self) -> bool {
        self.ledger_failed.load(AtomicOrdering::SeqCst)
    }

    fn deny_all(&self) {
        self.ledger_failed.store(true, AtomicOrdering::SeqCst);
    }

    fn block(&self, cache: &str) -> Result<(), String> {
        let mut blocked = self
            .blocked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if blocked.len() >= self.max_entries && !blocked.contains(cache) {
            self.ledger_failed.store(true, AtomicOrdering::SeqCst);
            return Err("quarantine ledger is at capacity; all cache reuse is denied".into());
        }
        blocked.insert(cache.to_owned());
        self.persist_locked(&blocked).map_err(|error| {
            self.ledger_failed.store(true, AtomicOrdering::SeqCst);
            format!("quarantine ledger write failed: {error}")
        })
    }

    fn clear(&self, cache: &str) {
        let mut blocked = self
            .blocked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if blocked.remove(cache)
            && let Err(error) = self.persist_locked(&blocked)
        {
            self.ledger_failed.store(true, AtomicOrdering::SeqCst);
            tracing::error!(%cache, %error, "quarantine ledger clear failed; denying cache reuse");
        }
    }

    fn clear_all(&self) -> Result<(), String> {
        let mut blocked = self
            .blocked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        blocked.clear();
        self.persist_locked(&blocked).map_err(|error| {
            self.ledger_failed.store(true, AtomicOrdering::SeqCst);
            format!("quarantine ledger clear failed: {error}")
        })
    }

    fn persist_locked(&self, blocked: &BTreeSet<String>) -> Result<(), String> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "quarantine ledger path has no parent".to_owned())?;
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("quarantine ledger directory: {error}"))?;
        let temporary = self.path.with_extension("tmp");
        let bytes = serde_json::to_vec(blocked)
            .map_err(|error| format!("quarantine ledger encoding: {error}"))?;
        std::fs::write(&temporary, bytes)
            .map_err(|error| format!("quarantine ledger write: {error}"))?;
        std::fs::rename(&temporary, &self.path)
            .map_err(|error| format!("quarantine ledger rename: {error}"))?;
        Ok(())
    }

    #[cfg(test)]
    fn entries(&self) -> Vec<String> {
        self.blocked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .cloned()
            .collect()
    }
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum TestEnvironmentEgressMode {
    Real,
    Fake,
}

#[cfg(test)]
struct TestEnvironmentEgressState {
    mode: TestEnvironmentEgressMode,
    acquires: usize,
}

#[cfg(test)]
impl Default for TestEnvironmentEgressState {
    fn default() -> Self {
        Self {
            mode: TestEnvironmentEgressMode::Real,
            acquires: 0,
        }
    }
}

struct App {
    tokens: Arc<OwnerTokens>,
    resource_locks: Arc<ResourceLocks>,
    lock_limit: usize,
    active: Arc<ActiveExecutions>,
    check_cancellations: Arc<CheckCancellations>,
    podman: PathBuf,
    engine: Arc<dyn EngineApi>,
    images: Arc<BTreeSet<String>>,
    provider_images: Arc<BTreeSet<String>>,
    provider_kind: String,
    provider_session_root: PathBuf,
    import_images: Vec<(String, PathBuf)>,
    dependency_acquisition: Arc<RwLock<DependencyAcquisitionState>>,
    environment_builder: Arc<RwLock<EnvironmentBuilderRuntime>>,
    environment_egress_slots: Arc<tokio::sync::Mutex<BTreeSet<u8>>>,
    #[cfg(test)]
    environment_egress_test: Arc<std::sync::Mutex<TestEnvironmentEgressState>>,
    environment_store_init: Arc<tokio::sync::Mutex<()>>,
    environment_cache_quarantine: Arc<EnvironmentCacheQuarantine>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new(
                    "factory_native=info,factory_runtime_broker=info",
                )
            }),
        )
        .with_writer(factory_native::telemetry::RedactingMakeWriter)
        .init();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run())
}

/// Connect the narrowed typed engine client once at startup. Discovery is
/// fail-closed: an unavailable private socket never falls back to a host
/// socket, Docker, TCP, SSH or a rootful endpoint.
fn connect_private_engine() -> Result<PodmanEngine, Box<dyn std::error::Error>> {
    let env = DiscoveryEnv::from_process()
        .map_err(|error| format!("private podman engine discovery failed: {error}"))?;
    let endpoint = podman_adapter::discover(&env)
        .map_err(|error| format!("private podman engine endpoint rejected: {error}"))?;
    PodmanEngine::connect(&endpoint)
        .map_err(|error| format!("private podman engine connection failed: {error}").into())
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let token_dir = PathBuf::from(
        env::var("FACTORY_RUNTIME_BROKER_TOKEN_DIR").unwrap_or_else(|_| "/config".into()),
    );
    if !token_dir.is_absolute() {
        return Err("FACTORY_RUNTIME_BROKER_TOKEN_DIR must be absolute".into());
    }
    let tokens = OwnerTokens::from_directory(&token_dir)?;
    for (_, token) in &tokens.entries {
        factory_native::telemetry::register_secret(token);
    }
    let podman = env::var("FACTORY_PODMAN_BIN").unwrap_or_else(|_| "/usr/bin/podman".into());
    let podman = PathBuf::from(podman);
    if !podman.is_absolute() || !podman.is_file() {
        return Err("FACTORY_PODMAN_BIN must be an absolute existing file".into());
    }
    let images = parse_images(
        env::var("FACTORY_RUNTIME_IMAGES").map_err(|_| "FACTORY_RUNTIME_IMAGES required")?,
    )?;
    let provider_images = match env::var("FACTORY_RUNTIME_PROVIDER_IMAGES") {
        Ok(value) if !value.trim().is_empty() => parse_images(value)?,
        _ => BTreeSet::new(),
    };
    let provider_kind = env::var("FACTORY_RUNTIME_PROVIDER_KIND").unwrap_or_default();
    if !provider_kind_supported(&provider_kind) {
        return Err("FACTORY_RUNTIME_PROVIDER_KIND is unsupported".into());
    }
    if provider_kind.is_empty() != provider_images.is_empty() {
        return Err(
            "FACTORY_RUNTIME_PROVIDER_IMAGES and FACTORY_RUNTIME_PROVIDER_KIND must be set together"
                .into(),
        );
    }
    let provider_session_root = PathBuf::from(
        env::var("FACTORY_RUNTIME_PROVIDER_SESSION_ROOT")
            .unwrap_or_else(|_| "/provider-sessions".into()),
    );
    if !provider_session_root.is_absolute() {
        return Err("FACTORY_RUNTIME_PROVIDER_SESSION_ROOT must be absolute".into());
    }
    let import_images =
        parse_import_images(env::var("FACTORY_RUNTIME_IMPORT_IMAGES").unwrap_or_default())?;
    let environment_builder = load_environment_builder_runtime();
    let quarantine_path = PathBuf::from(
        env::var("FACTORY_RUNTIME_ENVIRONMENT_CACHE_QUARANTINE_FILE")
            .unwrap_or_else(|_| "/var/lib/containers/environment-cache-quarantine.json".into()),
    );
    if !quarantine_path.is_absolute() {
        return Err("environment cache quarantine ledger path must be absolute".into());
    }
    let environment_cache_quarantine = Arc::new(EnvironmentCacheQuarantine::load(quarantine_path));
    let bind = env::var("FACTORY_BIND").unwrap_or_else(|_| "0.0.0.0:8770".into());
    let addr: std::net::SocketAddr = bind.parse()?;
    let container_mode = env::var("FACTORY_CONTAINER_MODE").as_deref() == Ok("1");
    if !(addr.ip().is_loopback()
        || (container_mode && addr.ip().is_unspecified() && addr.is_ipv4()))
    {
        return Err("runtime broker requires loopback or explicit container IPv4 binding".into());
    }

    let engine = connect_private_engine()?;
    let app = Arc::new(App {
        tokens: Arc::new(tokens),
        resource_locks: Arc::new(ResourceLocks::new()),
        lock_limit: RESOURCE_LOCK_ENTRIES,
        active: Arc::new(ActiveExecutions::new()),
        check_cancellations: Arc::new(CheckCancellations::new()),
        podman,
        engine: Arc::new(engine),
        images: Arc::new(images),
        provider_images: Arc::new(provider_images),
        provider_kind,
        provider_session_root,
        import_images,
        dependency_acquisition: Arc::new(RwLock::new(DependencyAcquisitionState::disabled(
            DEPENDENCY_RUNTIME_UNAVAILABLE,
            "dependency acquisition setup has not completed",
        ))),
        environment_builder: Arc::new(RwLock::new(environment_builder)),
        environment_cache_quarantine,
        environment_egress_slots: Arc::new(tokio::sync::Mutex::new(BTreeSet::new())),
        #[cfg(test)]
        environment_egress_test: Arc::new(std::sync::Mutex::new(
            TestEnvironmentEgressState::default(),
        )),
        environment_store_init: Arc::new(tokio::sync::Mutex::new(())),
    });
    app.preflight().await?;
    app.prepull_images().await?;
    match app.sweep_environment_caches().await {
        Ok(removed) => {
            tracing::info!(removed, "environment cache epoch sweep finished");
            if let Err(error) = app.environment_cache_quarantine.clear_all() {
                tracing::error!(%error, "environment cache quarantine ledger could not be pruned");
            }
        }
        Err(error) => {
            tracing::error!(%error, "environment cache epoch sweep failed; denying cache reuse");
            app.environment_cache_quarantine.deny_all();
        }
    }
    match app.sweep_environment_containers().await {
        Ok(removed) => {
            tracing::info!(removed, "environment container epoch sweep finished");
        }
        Err(error) => {
            tracing::error!(%error, "environment container epoch sweep failed; refusing startup");
            return Err(error.into());
        }
    }
    match app.sweep_provider_containers().await {
        Ok(removed) => {
            tracing::info!(removed, "provider container epoch sweep finished");
        }
        Err(error) => {
            tracing::error!(%error, "provider container epoch sweep failed; refusing startup");
            return Err(error.into());
        }
    }
    app.prepare_environment_builder().await;

    let dependency_setup = setup_dependency_acquisition(&app).await;
    app.set_dependency_acquisition(dependency_setup.state.clone());

    let mut base_router = Router::new()
        .route("/health", get(health))
        .route("/v1/resources", get(list_resources))
        .route("/v1/volumes", post(create_volume))
        .route("/v1/volumes/{volume}", axum::routing::delete(remove_volume))
        .route(
            "/v1/volumes/{volume}/import",
            post(import_volume).layer(DefaultBodyLimit::max(MAX_ARCHIVE_BYTES)),
        )
        .route("/v1/volumes/{volume}/export", get(export_volume))
        .route("/v1/containers/run", post(run_container))
        .route(
            "/v1/containers/{container}",
            axum::routing::delete(remove_container),
        )
        .route("/v1/containers/{container}/status", get(container_status))
        .route("/v1/providers/start", post(start_provider))
        .route(
            &format!("/{ENVIRONMENT_BUILD_ROUTE}"),
            post(build_environment).layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            &format!("/{ENVIRONMENT_RESOLVE_ROUTE}"),
            post(resolve_environment).layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            &format!("/{ENVIRONMENT_INSTALL_ROUTE}"),
            post(install_environment).layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            &format!("/{ENVIRONMENT_IDENTITY_FACTS_ROUTE}"),
            post(identity_facts_environment)
                .layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            &format!("/{ENVIRONMENT_CHECK_ROUTE}"),
            post(check_environment).layer(DefaultBodyLimit::max(MAX_ENVIRONMENT_REQUEST_BYTES)),
        )
        .route(
            &format!("/{ENVIRONMENT_CHECK_CANCEL_ROUTE}"),
            post(cancel_environment_check).layer(DefaultBodyLimit::max(MAX_JSON_BYTES)),
        );
    if dependency_setup.service.is_none() {
        base_router = base_router.route(
            factory_native::dependency_service::DEPENDENCY_ACQUIRE_ROUTE,
            post(dependency_unavailable),
        );
    }
    let mut router = base_router
        .layer(DefaultBodyLimit::max(MAX_JSON_BYTES))
        .with_state(Arc::clone(&app));
    if let Some(service) = dependency_setup.service {
        router = router.merge(service.router());
    }
    let _keep_dependency_proxy = dependency_setup.proxy;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "Factory runtime broker listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

fn parse_images(raw: String) -> Result<BTreeSet<String>, String> {
    let mut images = BTreeSet::new();
    for image in raw.split(',') {
        let image = image.trim();
        if image.is_empty()
            || image.starts_with('-')
            || image.chars().any(char::is_whitespace)
            || image.contains("://")
        {
            return Err("image allowlist contains an invalid reference".into());
        }
        images.insert(image.to_owned());
    }
    if images.is_empty() {
        return Err("image allowlist must not be empty".into());
    }
    Ok(images)
}

fn parse_registries(raw: String) -> Result<Vec<String>, String> {
    let mut registries = Vec::new();
    for registry in raw.split(',') {
        let registry = registry.trim();
        if registry.is_empty() || registry.chars().any(char::is_whitespace) {
            return Err("dependency registry allowlist contains an invalid entry".into());
        }
        registries.push(registry.to_owned());
    }
    if registries.is_empty() {
        return Err("dependency registry allowlist must not be empty".into());
    }
    Ok(registries)
}

fn is_sha256_digest(value: &str) -> bool {
    value.len() == 71
        && value.starts_with("sha256:")
        && value[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn normalize_digest(value: &str) -> Result<String, String> {
    let value = value.trim();
    let hex = value.strip_prefix("sha256:").unwrap_or(value);
    if hex.len() != 64 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{value:?} is not a sha256 digest"));
    }
    Ok(format!("sha256:{}", hex.to_ascii_lowercase()))
}

fn normalize_image_id(value: &str) -> Option<String> {
    let value = value.trim();
    let hex = value.strip_prefix("sha256:").unwrap_or(value);
    (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("sha256:{}", hex.to_ascii_lowercase()))
}

fn valid_environment_image(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && !value.starts_with('-')
        && !value.contains('@')
        && !value.contains("://")
        && !value.chars().any(char::is_whitespace)
        && !value.chars().any(char::is_control)
}

fn parse_environment_builder_images(raw: String) -> Result<BTreeSet<String>, String> {
    let mut images = BTreeSet::new();
    for entry in raw.split(',') {
        let entry = entry.trim();
        if entry.is_empty() || !valid_environment_image(entry) {
            return Err(
                "FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGES contains an invalid reference".into(),
            );
        }
        images.insert(entry.to_owned());
    }
    if images.is_empty() {
        return Err("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGES must not be empty".into());
    }
    Ok(images)
}

fn load_environment_builder_runtime() -> EnvironmentBuilderRuntime {
    let image = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGE").unwrap_or_default();
    let image = image.trim().to_owned();
    if image.is_empty() {
        return EnvironmentBuilderRuntime::unavailable(
            "no environment-builder image is configured",
        );
    }
    if !valid_environment_image(&image) {
        return EnvironmentBuilderRuntime::unavailable(
            "FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGE is invalid",
        );
    }
    let allowlist = match env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGES") {
        Ok(value) if !value.trim().is_empty() => match parse_environment_builder_images(value) {
            Ok(images) => images,
            Err(reason) => return EnvironmentBuilderRuntime::unavailable(reason),
        },
        _ => BTreeSet::from([image.clone()]),
    };
    if !allowlist.contains(&image) {
        return EnvironmentBuilderRuntime::unavailable(
            "the configured environment-builder image is not in its dedicated allowlist",
        );
    }
    let bundle = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_BUNDLE").unwrap_or_default();
    let bundle = PathBuf::from(bundle.trim());
    if !bundle.is_absolute() || !bundle.is_file() {
        return EnvironmentBuilderRuntime::unavailable(
            "FACTORY_RUNTIME_ENVIRONMENT_BUILDER_BUNDLE must be an absolute existing file",
        );
    }
    let digest_file = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_DIGEST_FILE")
        .unwrap_or_else(|_| "/bundles/environment-builder.digest".into());
    let digest_file = PathBuf::from(digest_file);
    if !digest_file.is_absolute() {
        return EnvironmentBuilderRuntime::unavailable(
            "FACTORY_RUNTIME_ENVIRONMENT_BUILDER_DIGEST_FILE must be absolute",
        );
    }
    let digest = match std::fs::read_to_string(&digest_file) {
        Ok(value) => value.trim().to_owned(),
        Err(_) => {
            return EnvironmentBuilderRuntime::unavailable(format!(
                "environment-builder digest file {} is unavailable",
                digest_file.display()
            ));
        }
    };
    let digest = match normalize_digest(&digest) {
        Ok(digest) => digest,
        Err(_) => {
            return EnvironmentBuilderRuntime::unavailable(
                "environment-builder digest file does not contain a sha256 digest",
            );
        }
    };
    let platform = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_PLATFORM")
        .unwrap_or_else(|_| "x86_64-linux".into());
    if factory_native::runtime_config::validate_platform_token(&platform).is_err() {
        return EnvironmentBuilderRuntime::unavailable("environment-builder platform is invalid");
    }
    let policy_revision = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_POLICY_REVISION")
        .unwrap_or_else(|_| "nix-devenv-environment-v1".into());
    if policy_revision.trim().is_empty() || policy_revision.len() > 128 {
        return EnvironmentBuilderRuntime::unavailable(
            "environment-builder policy revision is invalid",
        );
    }
    EnvironmentBuilderRuntime {
        status: "IMPORTING",
        image,
        digest,
        image_id: String::new(),
        platform,
        policy_revision,
        reason: format!("importing {}", bundle.display()),
    }
}

impl App {
    fn environment_builder(&self) -> EnvironmentBuilderRuntime {
        self.environment_builder
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_environment_builder(&self, value: EnvironmentBuilderRuntime) {
        *self
            .environment_builder
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = value;
    }

    async fn prepare_environment_builder(&self) {
        let runtime = self.environment_builder();
        if runtime.status == "UNAVAILABLE" {
            tracing::info!(
                reason = %runtime.reason,
                "environment builder disabled at startup; runtime broker remains available"
            );
            return;
        }
        // Compose may start the runtime while a one-shot bundle job is still
        // finalizing the multi-gigabyte rootfs tar. Retry the exact-digest import
        // for a bounded window instead of reporting a transient digest mismatch
        // as a permanent outage. The broker still fails closed at the deadline.
        let mut last_reason = String::new();
        for attempt in 0..120u32 {
            // Re-read the sidecar each attempt: the one-shot bundle service may
            // still be replacing the multi-gigabyte tar after a restart, so the
            // digest observed at process start is not authoritative yet.
            let runtime = load_environment_builder_runtime();
            if runtime.status == "UNAVAILABLE" {
                last_reason = runtime.reason;
                if attempt < 119 {
                    time::sleep(Duration::from_secs(5)).await;
                }
                continue;
            }
            match self.import_environment_builder(&runtime).await {
                Ok(image_id) => {
                    let ready = EnvironmentBuilderRuntime::ready(
                        runtime.image.clone(),
                        runtime.digest.clone(),
                        image_id,
                        runtime.platform.clone(),
                        runtime.policy_revision.clone(),
                    );
                    tracing::info!(
                        image = %ready.image,
                        digest = %ready.digest,
                        image_id = %ready.image_id,
                        "environment builder ready"
                    );
                    self.set_environment_builder(ready);
                    return;
                }
                Err(reason) => {
                    last_reason = reason;
                    if attempt < 119 {
                        time::sleep(Duration::from_secs(5)).await;
                    }
                }
            }
        }
        let reason = bounded_dependency_reason(&last_reason);
        tracing::warn!(
            reason = %reason,
            "environment builder unavailable; environment operations fail closed"
        );
        self.set_environment_builder(EnvironmentBuilderRuntime::unavailable(reason));
    }

    async fn import_environment_builder(
        &self,
        runtime: &EnvironmentBuilderRuntime,
    ) -> Result<String, String> {
        let inspect = self
            .podman_output([
                "image",
                "inspect",
                "--format",
                &format!(
                    "{{{{.Id}}}}\t{{{{ index .Labels \"{ENVIRONMENT_BUILDER_LABEL}\" }}}}\t{{{{ index .Labels \"{ENVIRONMENT_BUILDER_POLICY_LABEL}\" }}}}"
                ),
                runtime.image.as_str(),
            ])
            .await;
        if let Ok(output) = inspect
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            let mut fields = text.trim().split('\t');
            let image_id = fields.next().and_then(normalize_image_id);
            let digest = fields.next().unwrap_or_default();
            let policy = fields.next().unwrap_or_default();
            if let Some(image_id) = image_id
                && digest == runtime.digest
                && policy == runtime.policy_revision
            {
                let version = self
                    .podman_output([
                        "image",
                        "inspect",
                        "--format",
                        "{{.Version}}",
                        image_id.as_str(),
                    ])
                    .await;
                let _ = version;
                return Ok(image_id);
            }
            if !digest.is_empty() {
                let _ = self
                    .podman_output(["rmi", "--force", runtime.image.as_str()])
                    .await;
            }
        }
        let bundle = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_BUNDLE")
            .map_err(|_| "environment-builder bundle is not configured".to_owned())?;
        let bundle = PathBuf::from(bundle);
        if !bundle.is_absolute() || !bundle.is_file() {
            return Err("environment-builder bundle is unavailable".into());
        }
        let actual_digest = tokio::task::spawn_blocking({
            let bundle = bundle.clone();
            move || bundle_digest(&bundle)
        })
        .await
        .map_err(|error| format!("environment-builder bundle hash task failed: {error}"))??;
        let actual_digest = normalize_digest(&actual_digest)?;
        let configured_digest = normalize_digest(&runtime.digest)?;
        if actual_digest != configured_digest {
            return Err(format!(
                "environment-builder bundle digest {actual_digest} does not match configured {configured_digest}"
            ));
        }
        let digest_label = format!("LABEL {ENVIRONMENT_BUILDER_LABEL}={}", runtime.digest);
        let policy_label = format!(
            "LABEL {ENVIRONMENT_BUILDER_POLICY_LABEL}={}",
            runtime.policy_revision
        );
        let image_change = format!("ENV FACTORY_ENVIRONMENT_BUILDER_IMAGE={}", runtime.image);
        let digest_change = format!("ENV FACTORY_ENVIRONMENT_BUILDER_DIGEST={}", runtime.digest);
        let platform_change = format!(
            "ENV FACTORY_ENVIRONMENT_BUILDER_PLATFORM={}",
            runtime.platform
        );
        let policy_change = format!(
            "ENV FACTORY_ENVIRONMENT_BUILDER_POLICY_REVISION={}",
            runtime.policy_revision
        );
        let output = time::timeout(
            Duration::from_secs(3_600),
            self.podman_command([
                "import",
                "--change",
                "ENV PATH=/home/factory/.nix-profile/bin:/nix/var/nix/profiles/default/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
                "--change",
                "ENV HOME=/home/factory",
                "--change",
                "ENV NIX_CONFIG=experimental-features = nix-command flakes",
                "--change",
                "ENV FACTORY_PLAYWRIGHT_CORE=/opt/factory-browser/node_modules/playwright-core",
                "--change",
                "ENV CHROMIUM_EXE=/home/factory/.nix-profile/bin/chromium",
                "--change",
                "ENV PYTHONDONTWRITEBYTECODE=1",
                "--change",
                image_change.as_str(),
                "--change",
                digest_change.as_str(),
                "--change",
                platform_change.as_str(),
                "--change",
                policy_change.as_str(),
                "--change",
                digest_label.as_str(),
                "--change",
                policy_label.as_str(),
                "--change",
                "ENTRYPOINT [\"/usr/local/bin/factory-environment-builder\"]",
                "--change",
                "WORKDIR /cache",
                "--change",
                "USER 10001:10001",
                bundle.to_string_lossy().as_ref(),
                runtime.image.as_str(),
            ])
            .output(),
        )
        .await
        .map_err(|_| "environment-builder import timed out".to_owned())?
        .map_err(|error| format!("environment-builder import failed: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "environment-builder import failed: {}",
                stderr(&output)
            ));
        }
        let output = self
            .podman_output([
                "image",
                "inspect",
                "--format",
                "{{.Id}}",
                runtime.image.as_str(),
            ])
            .await?;
        if !output.status.success() {
            return Err("environment-builder image is unavailable after import".into());
        }
        let image_id = normalize_image_id(&String::from_utf8_lossy(&output.stdout))
            .ok_or_else(|| "environment-builder image returned an invalid identity".to_owned())?;
        let labels = self
            .podman_output([
                "image",
                "inspect",
                "--format",
                &format!(
                    "{{{{ index .Labels \"{ENVIRONMENT_BUILDER_LABEL}\" }}}}\t{{{{ index .Labels \"{ENVIRONMENT_BUILDER_POLICY_LABEL}\" }}}}"
                ),
                image_id.as_str(),
            ])
            .await?;
        if !labels.status.success() {
            return Err("environment-builder labels could not be inspected".into());
        }
        let text = String::from_utf8_lossy(&labels.stdout);
        let mut fields = text.trim().split('\t');
        if fields.next().unwrap_or_default() != runtime.digest
            || fields.next().unwrap_or_default() != runtime.policy_revision
        {
            return Err("environment-builder image digest label does not match".into());
        }
        Ok(image_id)
    }

    async fn resolve_environment_builder_image(
        &self,
        image: &str,
        digest: &str,
    ) -> Result<String, EnvironmentBrokerFailure> {
        let runtime = self.environment_builder();
        if runtime.status != "READY" {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                if runtime.reason.is_empty() {
                    "the environment builder is not ready".to_owned()
                } else {
                    runtime.reason.clone()
                },
            ));
        }
        if image != runtime.image || digest != runtime.digest {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_HASH_MISMATCH",
                "the requested builder image/digest is not the configured environment builder",
            ));
        }
        let output = self
            .podman_output(["image", "inspect", "--format", "{{.Id}}", image])
            .await
            .map_err(|error| {
                EnvironmentBrokerFailure::new("ENVIRONMENT_BUILDER_UNAVAILABLE", error)
            })?;
        if !output.status.success() {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "the configured environment builder image is not present",
            ));
        }
        let image_id =
            normalize_image_id(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    "the configured environment builder image has an invalid identity",
                )
            })?;
        if image_id != runtime.image_id {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_HASH_MISMATCH",
                "the configured environment builder image identity changed",
            ));
        }
        Ok(image_id)
    }

    fn dependency_acquisition(&self) -> DependencyAcquisitionState {
        self.dependency_acquisition
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_dependency_acquisition(&self, state: DependencyAcquisitionState) {
        *self
            .dependency_acquisition
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = state;
    }

    async fn sweep_environment_caches(&self) -> Result<usize, String> {
        let bytes = self
            .run_bounded(
                [
                    "volume",
                    "ls",
                    "--filter",
                    "label=io.software-factory.owner=environment",
                    "--format",
                    "json",
                ],
                "environment cache epoch sweep",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await?;
        let entries: Vec<Value> = serde_json::from_slice(&bytes)
            .map_err(|error| format!("environment cache epoch inventory is invalid: {error}"))?;
        let mut removed = 0usize;
        let mut failures = 0usize;
        for entry in entries {
            let Some(name) = entry.get("Name").and_then(Value::as_str) else {
                continue;
            };
            if !name.starts_with("factory-env-cache-") {
                continue;
            }
            let labels = entry.get("Labels");
            let managed = labels
                .and_then(|labels| labels.get("io.software-factory.managed"))
                .and_then(Value::as_str)
                == Some("true");
            let owner = labels
                .and_then(|labels| labels.get(OWNER_LABEL))
                .and_then(Value::as_str)
                == Some("environment");
            if !managed || !owner {
                continue;
            }
            let lock = self.resource_lock(name);
            let _guard = lock.lock().await;
            let output = self.podman_output(["volume", "rm", "--force", name]).await;
            if !output.is_ok_and(|output| output.status.success()) {
                failures = failures.saturating_add(1);
                continue;
            }
            match self.volume_present(name).await {
                Ok(false) => {
                    removed = removed.saturating_add(1);
                }
                _ => failures = failures.saturating_add(1),
            }
        }
        if failures > 0 {
            return Err(format!(
                "environment cache epoch sweep could not remove {failures} volume(s)"
            ));
        }
        Ok(removed)
    }

    /// Remove environment containers left behind by an abrupt broker stop.
    /// Containers are normally removed by the operation cleanup guard; this
    /// startup reconciliation closes the hard-kill gap. A failure is logged
    /// but does not deny future runs because every new container name is a
    /// fresh UUID and the leftover cannot be reused.
    async fn sweep_environment_containers(&self) -> Result<usize, String> {
        let bytes = self
            .run_bounded(
                [
                    "ps",
                    "-a",
                    "--filter",
                    "label=io.software-factory.owner=environment",
                    "--format",
                    "{{.Names}}",
                ],
                "environment container epoch sweep",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await?;
        let mut removed = 0usize;
        let mut failures = 0usize;
        for name in String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::trim)
            .filter(|name| name.starts_with("factory-env-"))
        {
            let output = self
                .podman_output(["rm", "--force", "--time=0", name])
                .await;
            if output.is_ok_and(|output| output.status.success()) {
                removed = removed.saturating_add(1);
            } else {
                failures = failures.saturating_add(1);
            }
        }
        if failures > 0 {
            return Err(format!(
                "environment container epoch sweep could not remove {failures} container(s)"
            ));
        }
        Ok(removed)
    }

    /// Remove provider containers left behind by an abrupt broker stop. The
    /// provider reaper owns normal lifetime cleanup; this startup sweep closes
    /// the hard-kill gap before any new provider session can start.
    async fn sweep_provider_containers(&self) -> Result<usize, String> {
        let bytes = self
            .run_bounded(
                [
                    "ps",
                    "-a",
                    "--filter",
                    "label=io.software-factory.owner=provider",
                    "--format",
                    "{{.Names}}",
                ],
                "provider container epoch sweep",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await?;
        let mut removed = 0usize;
        let mut failures = 0usize;
        for name in String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::trim)
            .filter(|name| name.starts_with("factory-provider-"))
        {
            let output = self
                .podman_output(["rm", "--force", "--time=0", name])
                .await;
            if output.is_ok_and(|output| output.status.success()) {
                removed = removed.saturating_add(1);
            } else {
                failures = failures.saturating_add(1);
            }
        }
        if failures > 0 {
            return Err(format!(
                "provider container epoch sweep could not remove {failures} container(s)"
            ));
        }
        Ok(removed)
    }

    async fn preflight(&self) -> Result<(), Box<dyn std::error::Error>> {
        let uid_map = std::fs::read_to_string("/proc/self/uid_map").unwrap_or_default();
        if has_host_root_mapping(&uid_map) {
            return Err("runtime broker must run inside a rootless outer user namespace".into());
        }
        self.engine
            .version()
            .await
            .map_err(|error| format!("podman API version failed: {error}"))?;
        let info = self
            .engine
            .info()
            .await
            .map_err(|error| format!("podman API info failed: {error}"))?;
        if !engine_is_rootful_inside_rootless_outer(&info) {
            return Err(
                "nested runtime engine must be a rootful engine inside the rootless outer container"
                    .into(),
            );
        }
        Ok(())
    }

    async fn prepull_images(&self) -> Result<(), Box<dyn std::error::Error>> {
        // Read the configured image rather than the runtime status: when the
        // bundle is missing the builder is UNAVAILABLE and its runtime image is
        // empty, but a missing bundle must still disable only environment
        // operations rather than make the whole broker fail pulling the tag.
        let environment_image = env::var("FACTORY_RUNTIME_ENVIRONMENT_BUILDER_IMAGE")
            .unwrap_or_default()
            .trim()
            .to_owned();
        for image in self.images.iter() {
            // The environment builder is imported from its bundle by
            // `prepare_environment_builder`; a missing bundle must disable only
            // environment operations, never make the whole broker try to pull
            // a mutable tag or fail startup.
            if !environment_image.is_empty() && image == &environment_image {
                continue;
            }
            if self.image_present(image).await? {
                continue;
            }
            let output = time::timeout(
                Duration::from_secs(900),
                self.podman_command(["pull", "--quiet", image.as_str()])
                    .output(),
            )
            .await
            .map_err(|_| format!("pulling {image} timed out"))??;
            if !output.status.success() {
                return Err(format!("pulling {image} failed: {}", stderr(&output)).into());
            }
        }
        for (tag, path) in &self.import_images {
            self.import_bundle_image(
                tag,
                path,
                "/usr/local/bin/factory-provider-entrypoint",
                "/session",
                "provider-bundle.tar",
            )
            .await?;
        }
        for image in self.provider_images.iter() {
            if !self.image_present(image).await? {
                return Err(format!("provider image {image} is not available").into());
            }
        }
        Ok(())
    }

    async fn import_bundle_image(
        &self,
        tag: &str,
        path: &std::path::Path,
        entrypoint: &str,
        workdir: &str,
        stable_name: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if !path.is_file() {
            return Err(format!("image bundle {} is missing", path.display()).into());
        }
        let bundle_path = path.to_owned();
        let digest = tokio::task::spawn_blocking(move || bundle_digest(&bundle_path))
            .await
            .map_err(|error| format!("bundle hash task failed: {error}"))??;
        let existing = self
            .podman_output([
                "image",
                "inspect",
                "--format",
                "{{ index .Labels \"io.software-factory.bundle-sha256\" }}",
                tag,
            ])
            .await;
        if let Ok(existing) = existing
            && existing.status.success()
            && String::from_utf8_lossy(&existing.stdout).trim() == digest
        {
            return Ok(());
        }
        let label = format!("LABEL io.software-factory.bundle-sha256={digest}");
        let stable = PathBuf::from("/var/lib/containers/tmp").join(stable_name);
        let source = path.to_owned();
        let stable_for_copy = stable.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            std::fs::copy(&source, &stable_for_copy)?;
            Ok(())
        })
        .await
        .map_err(|error| format!("bundle copy task failed: {error}"))?
        .map_err(|error| format!("bundle copy failed: {error}"))?;
        let entrypoint_change = format!("ENTRYPOINT [\"{entrypoint}\"]");
        let workdir_change = format!("WORKDIR {workdir}");
        let output = time::timeout(
            Duration::from_secs(900),
            self.podman_command([
                "import",
                "--change",
                "ENV PATH=/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin",
                "--change",
                entrypoint_change.as_str(),
                "--change",
                workdir_change.as_str(),
                "--change",
                label.as_str(),
                stable.to_string_lossy().as_ref(),
                tag,
            ])
            .output(),
        )
        .await
        .map_err(|_| format!("importing {tag} timed out"))??;
        let _ = std::fs::remove_file(&stable);
        if !output.status.success() {
            let existing = self
                .podman_output([
                    "image",
                    "inspect",
                    "--format",
                    "{{ index .Labels \"io.software-factory.bundle-sha256\" }}",
                    tag,
                ])
                .await;
            if !existing.is_ok_and(|existing| {
                existing.status.success()
                    && String::from_utf8_lossy(&existing.stdout).trim() == digest
            }) {
                return Err(format!("importing {tag} failed: {}", stderr(&output)).into());
            }
        }
        Ok(())
    }

    fn owner(&self, headers: &HeaderMap) -> Option<ResourceOwner> {
        self.tokens.authenticate(headers)
    }

    fn resource_lock(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.resource_locks
            .acquire_with_limit(name, self.lock_limit)
    }

    async fn managed_resources(&self, owner: ResourceOwner) -> Result<ManagedResources, String> {
        let volumes = self
            .run_bounded(
                [
                    "volume",
                    "ls",
                    "--filter",
                    &format!("label={MANAGED_LABEL}"),
                    "--format",
                    "json",
                ],
                "managed volume listing",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await?;
        let containers = self
            .run_bounded(
                [
                    "ps",
                    "-a",
                    "--filter",
                    &format!("label={MANAGED_LABEL}"),
                    "--format",
                    "json",
                ],
                "managed container listing",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await?;
        let owned = owner.as_str();
        Ok(ManagedResources {
            volumes: parse_volume_inventory(&volumes)?
                .into_iter()
                .filter(|resource| resource.owner.as_deref() == Some(owned))
                .collect(),
            containers: parse_container_inventory(&containers)?
                .into_iter()
                .filter(|resource| resource.owner.as_deref() == Some(owned))
                .collect(),
        })
    }

    async fn remove_volume_locked(
        &self,
        volume: &str,
        owner: ResourceOwner,
    ) -> Result<(), MutationError> {
        let Some(labels) = self
            .volume_labels(volume)
            .await
            .map_err(MutationError::Failed)?
        else {
            return Ok(());
        };
        if !resource_owner_matches(&labels, owner) {
            return Err(MutationError::Conflict(
                "volume is not owned by the authenticated service",
            ));
        }
        self.remove_volume_checked_locked(volume).await
    }

    /// One-time migration for a managed workspace volume created before owner
    /// labels existed. The caller holds the volume lock and has already checked
    /// that the volume is not active. Labels are re-read immediately before
    /// removal so an owner, workspace or managed-label change is still a
    /// conflict.
    async fn remove_legacy_volume_locked(
        &self,
        volume: &str,
        workspace_id: &str,
    ) -> Result<(), MutationError> {
        if self.active.is_active(volume) {
            return Err(MutationError::Conflict("volume has an active execution"));
        }
        let Some(labels) = self
            .volume_labels(volume)
            .await
            .map_err(MutationError::Failed)?
        else {
            return Ok(());
        };
        if !legacy_workspace_identity_matches(&labels, workspace_id) {
            return Err(MutationError::Conflict(
                "volume exists with a different owner or workspace",
            ));
        }
        self.remove_volume_checked_locked(volume).await
    }

    async fn remove_volume_checked_locked(&self, volume: &str) -> Result<(), MutationError> {
        let output = self
            .podman_output(["volume", "rm", "--force", volume])
            .await
            .map_err(MutationError::Failed)?;
        if !output.status.success() {
            if !self
                .volume_present(volume)
                .await
                .map_err(MutationError::Failed)?
            {
                return Ok(());
            }
            return Err(MutationError::Failed(format!(
                "volume removal failed: {}",
                stderr(&output)
            )));
        }
        Ok(())
    }

    async fn remove_container_locked(
        &self,
        container: &str,
        owner: ResourceOwner,
    ) -> Result<(), MutationError> {
        self.remove_container_matching_locked(container, owner, None)
            .await
    }

    async fn remove_execution_container_locked(
        &self,
        container: &str,
        owner: ResourceOwner,
        volume: &str,
    ) -> Result<(), MutationError> {
        self.remove_container_matching_locked(container, owner, Some(volume))
            .await
    }

    async fn remove_container_matching_locked(
        &self,
        container: &str,
        owner: ResourceOwner,
        expected_workspace: Option<&str>,
    ) -> Result<(), MutationError> {
        let Some(labels) = self
            .container_labels(container)
            .await
            .map_err(MutationError::Failed)?
        else {
            return Ok(());
        };
        let legacy_adoption = owner == ResourceOwner::Supervisor
            && is_valid_exec_container_name(container)
            && expected_workspace
                .map(str::to_owned)
                .or_else(|| labels.get(WORKSPACE_LABEL).cloned())
                .filter(|workspace| is_valid_volume_name(workspace))
                .as_deref()
                .is_some_and(|workspace| legacy_workspace_identity_matches(&labels, workspace));
        if !resource_owner_matches(&labels, owner) && !legacy_adoption {
            return Err(MutationError::Conflict(
                "container is not owned by the authenticated service",
            ));
        }
        if let Some(workspace) = expected_workspace
            && labels.get(WORKSPACE_LABEL).map(String::as_str) != Some(workspace)
        {
            return Err(MutationError::Conflict(
                "container does not belong to the execution workspace",
            ));
        }
        if legacy_adoption && !resource_owner_matches(&labels, owner) {
            tracing::info!(
                %container,
                workspace = labels.get(WORKSPACE_LABEL).map(String::as_str).unwrap_or_default(),
                owner = owner.as_str(),
                "adopted legacy execution container"
            );
        }
        let output = self
            .podman_output(["rm", "--force", "--time=0", container])
            .await
            .map_err(MutationError::Failed)?;
        if !output.status.success() {
            if !self
                .container_present(container)
                .await
                .map_err(MutationError::Failed)?
            {
                return Ok(());
            }
            return Err(MutationError::Failed(format!(
                "container removal failed: {}",
                stderr(&output)
            )));
        }
        Ok(())
    }

    async fn remove_container_for(
        &self,
        container: &str,
        owner: ResourceOwner,
    ) -> Result<(), MutationError> {
        let lock = self.resource_lock(container);
        let _guard = lock.lock().await;
        self.remove_container_locked(container, owner).await
    }

    async fn remove_execution_container_for(
        &self,
        container: &str,
        owner: ResourceOwner,
        volume: &str,
    ) -> Result<(), MutationError> {
        let lock = self.resource_lock(container);
        let _guard = lock.lock().await;
        self.remove_execution_container_locked(container, owner, volume)
            .await
    }

    /// Remove the execution container and confirm it is absent before its
    /// volume active marker may be released. Any uncertainty keeps the volume
    /// blocked.
    async fn confirm_execution_cleanup(
        &self,
        container: &str,
        owner: ResourceOwner,
        volume: &str,
    ) -> bool {
        if let Err(error) = self
            .remove_execution_container_for(container, owner, volume)
            .await
        {
            tracing::warn!(%container, %error, "execution cleanup removal failed; volume remains blocked");
            return false;
        }
        match self.container_present(container).await {
            Ok(false) => true,
            Ok(true) => {
                tracing::warn!(%container, "execution container still present; volume remains blocked");
                false
            }
            Err(error) => {
                tracing::warn!(%container, %error, "execution cleanup could not be confirmed; volume remains blocked");
                false
            }
        }
    }

    async fn require_volume_owner(
        &self,
        volume: &str,
        owner: ResourceOwner,
    ) -> Result<(), MutationError> {
        let Some(labels) = self
            .volume_labels(volume)
            .await
            .map_err(MutationError::Failed)?
        else {
            return Err(MutationError::Failed("volume is unavailable".into()));
        };
        if !resource_owner_matches(&labels, owner) {
            return Err(MutationError::Conflict(
                "volume is not owned by the authenticated service",
            ));
        }
        Ok(())
    }

    async fn volume_labels(
        &self,
        volume: &str,
    ) -> Result<Option<BTreeMap<String, String>>, String> {
        let output = self
            .run_bounded(
                ["volume", "inspect", "--format", "json", volume],
                "volume inspect",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await;
        let labels = match output {
            Ok(bytes) => parse_volume_labels(&bytes)?,
            Err(error) => {
                if !self.volume_present(volume).await? {
                    return Ok(None);
                }
                return Err(error);
            }
        };
        Ok(Some(labels))
    }

    async fn container_labels(
        &self,
        container: &str,
    ) -> Result<Option<BTreeMap<String, String>>, String> {
        let output = self
            .run_bounded(
                ["inspect", "--format", "json", container],
                "container inspect",
                MAX_RESOURCE_INVENTORY_BYTES,
            )
            .await;
        let labels = match output {
            Ok(bytes) => parse_container_labels(&bytes)?,
            Err(error) => {
                if !self.container_present(container).await? {
                    return Ok(None);
                }
                return Err(error);
            }
        };
        Ok(Some(labels))
    }

    /// Typed existence checks replace the CLI `* exists` shell-out. The typed
    /// API reports 200/404, preserving the CLI's present/absent distinction;
    /// any other transport or server error fails closed.
    async fn volume_present(&self, volume: &str) -> Result<bool, String> {
        self.engine
            .volume_exists(volume)
            .await
            .map_err(|error| format!("volume existence check failed: {error}"))
    }

    async fn container_present(&self, container: &str) -> Result<bool, String> {
        self.engine
            .container_exists(container)
            .await
            .map_err(|error| format!("container existence check failed: {error}"))
    }

    async fn image_present(&self, image: &str) -> Result<bool, String> {
        self.engine
            .image_exists(image)
            .await
            .map_err(|error| format!("image existence check failed: {error}"))
    }

    async fn run_bounded<I, S>(
        &self,
        args: I,
        operation: &str,
        limit: usize,
    ) -> Result<Vec<u8>, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let mut child = self
            .podman_command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{operation} could not start: {error}"))?;
        let Some(stdout) = child.stdout.take() else {
            return Err(format!("{operation} stdout unavailable"));
        };
        let Some(stderr) = child.stderr.take() else {
            return Err(format!("{operation} stderr unavailable"));
        };
        let deadline = time::Instant::now() + COMMAND_TIMEOUT;
        let stdout_task = tokio::spawn(read_capped(stdout, limit));
        let stderr_task = tokio::spawn(read_bounded(stderr, MAX_STREAM_BYTES));
        let (bytes, overflow) = match time::timeout_at(deadline, stdout_task).await {
            Ok(Ok(Ok(value))) => value,
            Ok(Ok(Err(error))) => {
                let _ = child.kill().await;
                return Err(format!("{operation} stdout: {error}"));
            }
            Ok(Err(error)) => {
                let _ = child.kill().await;
                return Err(format!("{operation} reader task: {error}"));
            }
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                stderr_task.abort();
                return Err(format!("{operation} timed out"));
            }
        };
        if overflow {
            let _ = child.kill().await;
            let _ = child.wait().await;
            stderr_task.abort();
            return Err(format!("{operation} exceeded its output bound"));
        }
        let status = match time::timeout_at(deadline, child.wait()).await {
            Ok(Ok(status)) => status,
            Ok(Err(error)) => return Err(format!("{operation} wait failed: {error}")),
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                stderr_task.abort();
                return Err(format!("{operation} timed out"));
            }
        };
        let stderr_bytes = match time::timeout_at(deadline, stderr_task).await {
            Ok(Ok(Ok((bytes, _)))) => bytes,
            Ok(Ok(Err(error))) => {
                return Err(format!("{operation} stderr: {error}"));
            }
            Ok(Err(error)) => return Err(format!("{operation} stderr task: {error}")),
            Err(_) => return Err(format!("{operation} stderr timed out")),
        };
        if !status.success() {
            return Err(format!(
                "{operation} failed: {}",
                String::from_utf8_lossy(&stderr_bytes).trim()
            ));
        }
        Ok(bytes)
    }

    fn podman_command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let mut command = Command::new(&self.podman);
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/tmp")
            .env("TMPDIR", "/var/lib/containers/tmp")
            .env("STORAGE_DRIVER", "vfs")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command
    }

    async fn podman_output<I, S>(&self, args: I) -> Result<std::process::Output, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        time::timeout(COMMAND_TIMEOUT, self.podman_command(args).output())
            .await
            .map_err(|_| "podman command timed out".to_owned())?
            .map_err(|error| format!("podman command failed: {error}"))
    }

    async fn run_checked<I, S>(&self, args: I, operation: &str) -> Result<Vec<u8>, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<std::ffi::OsStr>,
    {
        let output = self.podman_output(args).await?;
        if !output.status.success() {
            return Err(format!("{operation} failed: {}", stderr(&output)));
        }
        Ok(output.stdout)
    }

    async fn dependency_image_id(&self, image: &str) -> Result<String, String> {
        let output = self
            .podman_output(["image", "inspect", "--format", "{{.Id}}", image])
            .await?;
        if !output.status.success() {
            return Err(format!(
                "dependency image {image} is not available: {}",
                stderr(&output)
            ));
        }
        let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        factory_native::dependency_service::normalize_image_id(&id)
            .ok_or_else(|| format!("dependency image {image} returned an invalid identity"))
    }

    async fn ensure_dependency_egress_network(
        &self,
    ) -> Result<(String, SocketAddr, PeerSubnet), String> {
        let network = env::var("FACTORY_RUNTIME_DEPENDENCY_EGRESS_NETWORK")
            .unwrap_or_else(|_| "factory-deps-egress".into());
        if !valid_network_name(&network) {
            return Err("FACTORY_RUNTIME_DEPENDENCY_EGRESS_NETWORK is invalid".into());
        }
        let subnet = env::var("FACTORY_RUNTIME_DEPENDENCY_EGRESS_SUBNET")
            .unwrap_or_else(|_| "10.90.0.0/24".into());
        let peer_subnet = PeerSubnet::parse(&subnet).map_err(|error| error.to_string())?;
        let gateway = env::var("FACTORY_RUNTIME_DEPENDENCY_EGRESS_GATEWAY")
            .unwrap_or_else(|_| "10.90.0.1".into());
        let gateway: std::net::IpAddr = gateway
            .parse()
            .map_err(|_| "FACTORY_RUNTIME_DEPENDENCY_EGRESS_GATEWAY is invalid")?;
        if gateway.is_unspecified() || gateway.is_multicast() {
            return Err(
                "FACTORY_RUNTIME_DEPENDENCY_EGRESS_GATEWAY must be a private network address"
                    .into(),
            );
        }
        let port: u16 = env::var("FACTORY_RUNTIME_DEPENDENCY_EGRESS_PORT")
            .unwrap_or_else(|_| "18080".into())
            .parse()
            .map_err(|_| "FACTORY_RUNTIME_DEPENDENCY_EGRESS_PORT is invalid")?;
        if port == 0 {
            return Err("FACTORY_RUNTIME_DEPENDENCY_EGRESS_PORT is invalid".into());
        }
        let exists = self
            .podman_output(["network", "exists", network.as_str()])
            .await?;
        if !exists.status.success() {
            let output = self
                .podman_output([
                    "network",
                    "create",
                    "--internal",
                    "--subnet",
                    subnet.as_str(),
                    "--gateway",
                    &gateway.to_string(),
                    "--label",
                    MANAGED_LABEL,
                    network.as_str(),
                ])
                .await?;
            if !output.status.success() {
                return Err(format!(
                    "creating dependency egress network failed: {}",
                    stderr(&output)
                ));
            }
        }
        let output = self
            .podman_output([
                "network",
                "inspect",
                "--format",
                "{{json .}}",
                network.as_str(),
            ])
            .await?;
        if !output.status.success() {
            return Err(format!(
                "inspecting dependency egress network failed: {}",
                stderr(&output)
            ));
        }
        let inspected: serde_json::Value =
            serde_json::from_slice(&output.stdout).map_err(|error| {
                format!("dependency egress network inspection is not JSON: {error}")
            })?;
        validate_egress_network_inspection(&inspected, &gateway.to_string(), &subnet)?;
        Ok((network, SocketAddr::new(gateway, port), peer_subnet))
    }
}

fn dependency_configuration() -> Result<Option<(String, PathBuf)>, String> {
    let image = match env::var("FACTORY_RUNTIME_DEPENDENCY_IMAGE") {
        Ok(value) if !value.trim().is_empty() => {
            let image = value.trim().to_owned();
            if image.starts_with('-')
                || image.chars().any(char::is_whitespace)
                || image.contains("://")
            {
                return Err("FACTORY_RUNTIME_DEPENDENCY_IMAGE is invalid".into());
            }
            Some(image)
        }
        _ => None,
    };
    let bundle = match env::var("FACTORY_RUNTIME_DEPENDENCY_BUNDLE") {
        Ok(value) if !value.trim().is_empty() => Some(PathBuf::from(value.trim())),
        _ => None,
    };
    match (image, bundle) {
        (None, None) => Ok(None),
        (Some(image), Some(bundle)) => {
            if !bundle.is_absolute() || !bundle.is_file() {
                return Err(
                    "FACTORY_RUNTIME_DEPENDENCY_BUNDLE must be an absolute existing file".into(),
                );
            }
            Ok(Some((image, bundle)))
        }
        _ => Err(
            "FACTORY_RUNTIME_DEPENDENCY_IMAGE and FACTORY_RUNTIME_DEPENDENCY_BUNDLE must be set together"
                .into(),
        ),
    }
}

async fn setup_dependency_acquisition(app: &Arc<App>) -> DependencySetup {
    let configuration = match dependency_configuration() {
        Ok(configuration) => configuration,
        Err(reason) => {
            let reason = bounded_dependency_reason(&reason);
            tracing::warn!(
                code = DEPENDENCY_RUNTIME_UNAVAILABLE,
                %reason,
                "dependency acquisition disabled at startup"
            );
            return DependencySetup {
                state: DependencyAcquisitionState::disabled(DEPENDENCY_RUNTIME_UNAVAILABLE, reason),
                service: None,
                proxy: None,
            };
        }
    };
    let Some((image, bundle)) = configuration else {
        tracing::info!("dependency acquisition endpoint disabled; no dependency image configured");
        return DependencySetup {
            state: DependencyAcquisitionState::disabled(
                DEPENDENCY_RUNTIME_UNAVAILABLE,
                "no dependency image is configured",
            ),
            service: None,
            proxy: None,
        };
    };
    match try_setup_dependency_acquisition(app, &image, &bundle).await {
        Ok(setup) => setup,
        Err(failure) => {
            let reason = bounded_dependency_reason(&failure.reason);
            tracing::warn!(
                code = failure.code,
                %reason,
                "dependency acquisition disabled at startup; runtime broker remains available"
            );
            DependencySetup {
                state: DependencyAcquisitionState::disabled(failure.code, reason),
                service: None,
                proxy: None,
            }
        }
    }
}

async fn try_setup_dependency_acquisition(
    app: &Arc<App>,
    image: &str,
    bundle: &Path,
) -> Result<DependencySetup, DependencySetupFailure> {
    let runtime_failure =
        |reason: String| DependencySetupFailure::new(DEPENDENCY_RUNTIME_UNAVAILABLE, reason);
    let egress_failure =
        |reason: String| DependencySetupFailure::new(DEPENDENCY_EGRESS_UNAVAILABLE, reason);

    app.import_bundle_image(
        image,
        bundle,
        "/usr/local/bin/factory-dependency-acquire",
        "/workspace",
        "dependency-bundle.tar",
    )
    .await
    .map_err(|error| runtime_failure(error.to_string()))?;
    let image_id = app
        .dependency_image_id(image)
        .await
        .map_err(runtime_failure)?;
    let registries = match env::var("FACTORY_RUNTIME_DEPENDENCY_REGISTRIES") {
        Ok(value) if !value.trim().is_empty() => parse_registries(value),
        _ => Ok(factory_native::dependencies::DEFAULT_ALLOWED_REGISTRIES
            .iter()
            .map(|registry| (*registry).to_string())
            .collect()),
    }
    .map_err(runtime_failure)?;
    let (network, proxy_address, peer_subnet) = app
        .ensure_dependency_egress_network()
        .await
        .map_err(egress_failure)?;
    let allowlist = parse_egress_allowlist(
        env::var("FACTORY_RUNTIME_DEPENDENCY_EGRESS_ALLOW").unwrap_or_else(|_| {
            "index.crates.io:443,static.crates.io:443,github.com:443,codeload.github.com:443,registry.npmjs.org:443,registry.yarnpkg.com:443,pypi.org:443,files.pythonhosted.org:443,proxy.golang.org:443,sum.golang.org:443".into()
        }),
    )
    .map_err(egress_failure)?;
    let (proxy, binding) = spawn_dependency_proxy(proxy_address, peer_subnet, allowlist)
        .await
        .map_err(egress_failure)?;
    let proxy_url = format!("http://{proxy_address}");
    let acquirer = match factory_native::dependency_service::PodmanDependencyAcquirer::new(
        app.podman.clone(),
        image_id.clone(),
    )
    .and_then(|acquirer| acquirer.with_egress(network.clone(), proxy_url.clone(), proxy.ready()))
    {
        Ok(acquirer) => acquirer,
        Err(error) => {
            proxy.abort();
            return Err(runtime_failure(error.to_string()));
        }
    };
    let Some(supervisor_token) = app.tokens.token(ResourceOwner::Supervisor) else {
        proxy.abort();
        return Err(runtime_failure(
            "runtime broker supervisor token is unavailable".into(),
        ));
    };
    let service = match factory_native::dependency_service::DependencyService::new(
        supervisor_token.to_owned(),
        image.to_owned(),
        registries,
        Arc::new(acquirer),
    ) {
        Ok(service) => Arc::new(service.with_guard(Arc::new(BrokerDependencyGuard {
            app: Arc::clone(app),
        }))),
        Err(error) => {
            proxy.abort();
            return Err(runtime_failure(error.to_string()));
        }
    };
    tracing::info!(
        %image,
        %image_id,
        %network,
        %proxy_url,
        binding,
        "dependency acquisition endpoint enabled"
    );
    Ok(DependencySetup {
        state: DependencyAcquisitionState::enabled(network, proxy_url, binding),
        service: Some(service),
        proxy: Some(proxy),
    })
}

async fn spawn_dependency_proxy(
    address: SocketAddr,
    peer_subnet: PeerSubnet,
    allowlist: EgressAllowlist,
) -> Result<(dependency_egress::RunningProxy, &'static str), String> {
    match dependency_egress::spawn(address, allowlist.clone()).await {
        Ok(proxy) => Ok((proxy, "gateway")),
        Err(dependency_egress::EgressProxyError::Io(error))
            if error.kind() == std::io::ErrorKind::AddrNotAvailable =>
        {
            let wildcard = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), address.port());
            tracing::info!(
                %address,
                %wildcard,
                "dependency egress gateway is not assigned; binding a subnet-scoped wildcard listener"
            );
            dependency_egress::spawn_scoped(wildcard, allowlist, Some(peer_subnet))
                .await
                .map(|proxy| (proxy, "wildcard-subnet-scoped"))
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn bounded_dependency_reason(reason: &str) -> String {
    let redacted = factory_native::telemetry::redact(reason);
    let single_line = redacted.split_whitespace().collect::<Vec<_>>().join(" ");
    let bounded: String = single_line
        .chars()
        .take(MAX_DEPENDENCY_HEALTH_REASON)
        .collect();
    if bounded.is_empty() {
        "dependency acquisition setup failed".into()
    } else {
        bounded
    }
}

/// Admission guard for dependency acquisition. It reuses the broker's exact
/// per-volume lock, owner-label check and active-execution registry so the
/// dependency route cannot be used as a side channel to mutate a volume that
/// is owned by another service or currently in use.
struct BrokerDependencyGuard {
    app: Arc<App>,
}

struct DependencyLease {
    active: Arc<ActiveExecutions>,
    volume: String,
    container: String,
}

impl Drop for DependencyLease {
    fn drop(&mut self) {
        self.active.remove(&self.volume, &self.container);
    }
}

impl factory_native::dependency_service::DependencyGuard for BrokerDependencyGuard {
    fn enter<'a>(
        &'a self,
        volume: &'a str,
        container: &'a str,
    ) -> factory_native::dependency_service::DependencyGuardFuture<'a> {
        Box::pin(async move {
            let lock = self.app.resource_lock(volume);
            let guard = lock.lock_owned().await;
            let Some(labels) = self.app.volume_labels(volume).await? else {
                return Err("workspace volume does not exist".into());
            };
            if !resource_owner_matches(&labels, ResourceOwner::Supervisor) {
                return Err("workspace volume is not owned by the authenticated service".into());
            }
            if labels
                .get("io.software-factory.workspace")
                .is_none_or(|workspace| workspace.is_empty())
            {
                return Err("workspace volume is not bound to a workspace".into());
            }
            if !self.app.active.register(volume, container) {
                return Err("workspace volume already has an active execution".into());
            }
            drop(guard);
            Ok(Box::new(DependencyLease {
                active: Arc::clone(&self.app.active),
                volume: volume.to_owned(),
                container: container.to_owned(),
            }) as Box<dyn std::any::Any + Send>)
        })
    }
}

fn validate_egress_network_inspection(
    inspected: &serde_json::Value,
    expected_gateway: &str,
    expected_subnet: &str,
) -> Result<(), String> {
    if inspected
        .get("internal")
        .and_then(serde_json::Value::as_bool)
        != Some(true)
    {
        return Err("dependency egress network must be an internal network".into());
    }
    if inspected
        .pointer("/labels/io.software-factory.managed")
        .and_then(serde_json::Value::as_str)
        != Some("true")
    {
        return Err(
            "dependency egress network is missing the managed label; refusing an unmanaged network"
                .into(),
        );
    }
    let observed_gateway = inspected
        .pointer("/subnets/0/gateway")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let observed_subnet = inspected
        .pointer("/subnets/0/subnet")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if observed_gateway != expected_gateway || observed_subnet != expected_subnet {
        return Err(format!(
            "dependency egress network does not match its fixed gateway/subnet: {observed_gateway} {observed_subnet}"
        ));
    }
    Ok(())
}

fn valid_network_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn parse_egress_allowlist(raw: String) -> Result<EgressAllowlist, String> {
    let entries: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect();
    EgressAllowlist::new(entries).map_err(|error| error.to_string())
}

fn stderr(output: &std::process::Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    text.chars()
        .take(1024)
        .collect::<String>()
        .trim()
        .to_owned()
}

async fn health(State(app): State<Arc<App>>) -> Json<serde_json::Value> {
    Json(json!({
        "healthy": true,
        "isolation_certified": false,
        "engine_exposed": false,
        "network": "none",
        "dependencyAcquisition": app.dependency_acquisition().health_projection(),
        "environmentBuilder": app.environment_builder().health_projection(),
    }))
}

async fn dependency_unavailable(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if app.owner(&headers) != Some(ResourceOwner::Supervisor) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match app.dependency_acquisition() {
        DependencyAcquisitionState::Disabled { code, reason } => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": code,
                "error": format!("dependency acquisition unavailable: {reason}"),
                "reason": reason,
            })),
        )
            .into_response(),
        DependencyAcquisitionState::Enabled { .. } => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": DEPENDENCY_RUNTIME_UNAVAILABLE,
                "error": "dependency acquisition is not available",
                "reason": "dependency acquisition endpoint is not mounted",
            })),
        )
            .into_response(),
    }
}

async fn list_resources(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match app.managed_resources(owner).await {
        Ok(resources) => Json(resources).into_response(),
        Err(error) => operation_error(error),
    }
}

fn valid_workspace_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn valid_provider_session_subdir(value: &str) -> bool {
    value.len() >= 8
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

fn parse_import_images(raw: String) -> Result<Vec<(String, PathBuf)>, String> {
    let mut images = Vec::new();
    for entry in raw.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let Some((tag, path)) = entry.split_once('=') else {
            return Err("FACTORY_RUNTIME_IMPORT_IMAGES entries must be tag=/absolute/path".into());
        };
        let tag = tag.trim();
        let path = PathBuf::from(path.trim());
        if tag.is_empty()
            || tag.starts_with('-')
            || tag.chars().any(char::is_whitespace)
            || !path.is_absolute()
        {
            return Err("FACTORY_RUNTIME_IMPORT_IMAGES entry is invalid".into());
        }
        images.push((tag.to_owned(), path));
    }
    Ok(images)
}

/// The native libpod info document reports engine rootless state at
/// `host.security.rootless`. The Docker-compatible `/info` response uses a
/// top-level `Rootless` field that bollard's typed `SystemInfo` does not model,
/// so preflight must never accept that shape as proof of a rootful engine.
fn engine_is_rootful_inside_rootless_outer(info: &Value) -> bool {
    info.pointer("/host/security/rootless")
        .and_then(Value::as_bool)
        == Some(false)
}

fn has_host_root_mapping(map: &str) -> bool {
    let mut lines = map.lines().filter(|line| !line.trim().is_empty());
    let Some(_first) = lines.next() else {
        return true;
    };
    let mut any = false;
    for line in map.lines().filter(|line| !line.trim().is_empty()) {
        any = true;
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() != 3 {
            return true;
        }
        if fields[0] == "0" && fields[1] == "0" {
            return true;
        }
    }
    !any
}

#[cfg(test)]
fn bundle_digest_text(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn bundle_digest(path: &std::path::Path) -> Result<String, String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|error| format!("cannot open image bundle: {error}"))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("cannot read image bundle: {error}"))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn validate_argv(argv: &[String]) -> Result<(), String> {
    if argv.is_empty() || argv.len() > MAX_ARGV_ITEMS {
        return Err("argv size is outside the allowed bound".into());
    }
    let mut total = 0usize;
    for argument in argv {
        if argument.is_empty() || argument.len() > MAX_ARG_BYTES {
            return Err("argv item is empty or too large".into());
        }
        total = total.saturating_add(argument.len());
    }
    if total > MAX_ARGV_BYTES {
        return Err("argv is too large".into());
    }
    Ok(())
}

fn validate_env(env: &[(String, String)]) -> Result<(), String> {
    if env.len() > MAX_ENV_ITEMS {
        return Err("environment has too many entries".into());
    }
    let mut total = 0usize;
    let mut seen = BTreeSet::new();
    for (key, value) in env {
        if !PROVIDER_ENV_KEYS.contains(&key.as_str()) {
            return Err(format!("environment key {key:?} is not allowed"));
        }
        if !seen.insert(key.as_str()) {
            return Err("environment contains a duplicate key".into());
        }
        if value.len() > MAX_ARG_BYTES || value.contains('\0') {
            return Err("environment value is invalid".into());
        }
        total = total.saturating_add(key.len() + value.len());
    }
    if total > MAX_ENV_BYTES {
        return Err("environment is too large".into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct NewVolume {
    volume: String,
    workspace_id: String,
}

async fn create_volume(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<NewVolume>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !is_valid_volume_name(&input.volume) || !valid_workspace_id(&input.workspace_id) {
        return bad_request("invalid volume or workspace identity");
    }
    if owner == ResourceOwner::Provider {
        return forbidden("provider owner cannot create workspace volumes");
    }
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic workspace operations");
    }
    let lock = app.resource_lock(&input.volume);
    let _guard = lock.lock().await;
    if app.active.is_active(&input.volume) {
        return conflict("volume has an active execution");
    }
    match app.volume_labels(&input.volume).await {
        Ok(Some(labels)) => {
            if volume_identity_matches(&labels, owner, &input.workspace_id) {
                if let Err(error) = app.remove_volume_locked(&input.volume, owner).await {
                    return mutation_error(error);
                }
            } else if legacy_workspace_identity_matches(&labels, &input.workspace_id) {
                // A pre-owner managed volume for this exact workspace is safe
                // to reset. The checked removal re-validates the labels and
                // active registry under the same volume lock.
                if let Err(error) = app
                    .remove_legacy_volume_locked(&input.volume, &input.workspace_id)
                    .await
                {
                    return mutation_error(error);
                }
                tracing::info!(
                    volume = %input.volume,
                    workspace = %input.workspace_id,
                    owner = owner.as_str(),
                    "adopted legacy workspace volume"
                );
            } else {
                return conflict("volume exists with a different owner or workspace");
            }
        }
        Ok(None) => {}
        Err(error) => return operation_error(error),
    }
    let label = format!("{WORKSPACE_LABEL}={}", input.workspace_id);
    let owner_label = format!("{OWNER_LABEL}={}", owner.as_str());
    match app
        .run_checked(
            [
                "volume",
                "create",
                "--label",
                &label,
                "--label",
                &owner_label,
                "--label",
                MANAGED_LABEL,
                input.volume.as_str(),
            ],
            "volume create",
        )
        .await
    {
        Ok(stdout) => (
            StatusCode::CREATED,
            Json(json!({
                "volume": input.volume,
                "created": true,
                "output": String::from_utf8_lossy(&stdout).trim()
            })),
        )
            .into_response(),
        Err(error) => operation_error(error),
    }
}

async fn remove_volume(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(volume): AxumPath<String>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic workspace operations");
    }
    if !is_valid_volume_name(&volume) {
        return bad_request("invalid volume name");
    }
    let lock = app.resource_lock(&volume);
    let _guard = lock.lock().await;
    if app.active.is_active(&volume) {
        return conflict("volume has an active execution");
    }
    match app.remove_volume_locked(&volume, owner).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => mutation_error(error),
    }
}

async fn import_volume(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(volume): AxumPath<String>,
    body: Bytes,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic workspace operations");
    }
    if !is_valid_volume_name(&volume) || body.is_empty() || body.len() > MAX_ARCHIVE_BYTES {
        return bad_request("invalid volume import");
    }
    let lock = app.resource_lock(&volume);
    let _guard = lock.lock().await;
    if app.active.is_active(&volume) {
        return conflict("volume has an active execution");
    }
    if let Err(error) = app.require_volume_owner(&volume, owner).await {
        return mutation_error(error);
    }
    let mut child = match app
        .podman_command(["volume", "import", volume.as_str(), "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => return operation_error(format!("volume import could not start: {error}")),
    };
    let Some(mut stdin) = child.stdin.take() else {
        return operation_error("volume import stdin unavailable");
    };
    let bytes = body.to_vec();
    let writer = tokio::spawn(async move {
        stdin.write_all(&bytes).await?;
        stdin.shutdown().await
    });
    let output = match time::timeout(COMMAND_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return operation_error(format!("volume import failed: {error}")),
        Err(_) => {
            let _ = app.remove_volume_locked(&volume, owner).await;
            return operation_error("volume import timed out");
        }
    };
    if let Err(error) = writer.await.unwrap_or_else(|error| {
        Err(std::io::Error::other(format!(
            "volume import writer task: {error}"
        )))
    }) {
        return operation_error(format!("volume import writer failed: {error}"));
    }
    if !output.status.success() {
        return operation_error(format!("volume import failed: {}", stderr(&output)));
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn export_volume(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(volume): AxumPath<String>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic workspace operations");
    }
    if !is_valid_volume_name(&volume) {
        return bad_request("invalid volume name");
    }
    let lock = app.resource_lock(&volume);
    let _guard = lock.lock().await;
    if app.active.is_active(&volume) {
        return conflict("volume has an active execution");
    }
    if let Err(error) = app.require_volume_owner(&volume, owner).await {
        return mutation_error(error);
    }
    let mut child = match app
        .podman_command(["volume", "export", volume.as_str()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => return operation_error(format!("volume export could not start: {error}")),
    };
    let Some(stdout) = child.stdout.take() else {
        return operation_error("volume export stdout unavailable");
    };
    let Some(stderr) = child.stderr.take() else {
        return operation_error("volume export stderr unavailable");
    };
    let stdout_task = tokio::spawn(read_bounded(stdout, MAX_ARCHIVE_BYTES));
    let stderr_task = tokio::spawn(read_bounded(stderr, MAX_STREAM_BYTES));
    let status = match time::timeout(COMMAND_TIMEOUT, child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => return operation_error(format!("volume export failed: {error}")),
        Err(_) => {
            let _ = child.kill().await;
            return operation_error("volume export timed out");
        }
    };
    let (bytes, truncated) = match stdout_task.await {
        Ok(Ok(value)) => value,
        _ => return operation_error("volume export stdout could not be read"),
    };
    let (stderr_bytes, _) = match stderr_task.await {
        Ok(Ok(value)) => value,
        _ => return operation_error("volume export stderr could not be read"),
    };
    if !status.success() {
        return operation_error(format!(
            "volume export failed: {}",
            String::from_utf8_lossy(&stderr_bytes).trim()
        ));
    }
    if truncated {
        return operation_error("volume export exceeded the archive bound");
    }
    (
        StatusCode::OK,
        [("content-type", "application/x-tar")],
        bytes,
    )
        .into_response()
}

async fn resolve_run_image(app: &Arc<App>, image: &str) -> Result<String, Response> {
    let Some((base, digest)) = image.rsplit_once('@') else {
        if app.images.contains(image) {
            return Ok(image.to_owned());
        }
        return Err(bad_request("image is not allowlisted"));
    };
    let builder = app.environment_builder();
    let builder_base_allowed = builder.status == "READY" && builder.image == base;
    if !is_sha256_digest(digest) || (!app.images.contains(base) && !builder_base_allowed) {
        return Err(bad_request("image digest is not allowlisted"));
    }
    let output = app
        .podman_output([
            "image",
            "inspect",
            "--format",
            "{{.Id}}\t{{.Digest}}\t{{ index .Labels \"io.software-factory.environment-builder.source-digest\" }}",
            base,
        ])
        .await
        .map_err(operation_error)?;
    if !output.status.success() {
        return Err(bad_request("image digest cannot be resolved"));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text.trim().split('\t');
    let id = fields.next().and_then(normalize_image_id);
    let repo_digest = fields.next().unwrap_or_default();
    let source_digest = fields.next().unwrap_or_default();
    if id.is_none() || (repo_digest != digest && source_digest != digest) {
        return Err(bad_request(
            "image digest does not match the inspected image",
        ));
    }
    id.ok_or_else(|| bad_request("image identity is invalid"))
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RunContainer {
    volume: String,
    container: String,
    image: String,
    argv: Vec<String>,
    timeout_secs: u64,
}

async fn run_container(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<RunContainer>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !is_valid_volume_name(&input.volume) || !is_valid_container_name(&input.container) {
        return bad_request("invalid volume or container identity");
    }
    if !is_valid_exec_container_name(&input.container) {
        return bad_request("execution container has an invalid owner prefix");
    }
    if owner == ResourceOwner::Provider {
        return forbidden("provider owner cannot start execution containers");
    }
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic execution containers");
    }
    let run_image = match resolve_run_image(&app, &input.image).await {
        Ok(image) => image,
        Err(response) => return response,
    };
    if let Err(error) = validate_argv(&input.argv) {
        return bad_request(&error);
    }
    if !(1..=MAX_EXECUTION_RUNTIME.as_secs()).contains(&input.timeout_secs) {
        return bad_request("execution timeout is outside the allowed bound");
    }
    let lock = app.resource_lock(&input.volume);
    let volume_guard = lock.lock().await;
    // Volume validation and active-execution registration happen under the
    // volume lock. The lock is released before the long execution; the registry
    // blocks volume deletion/reset/import/export for the run lifetime.
    if let Err(error) = app.require_volume_owner(&input.volume, owner).await {
        return mutation_error(error);
    }
    if !app.active.register(&input.volume, &input.container) {
        return conflict("volume or container name is already active");
    }
    match app.container_present(&input.container).await {
        Ok(true) => {
            app.active.remove(&input.volume, &input.container);
            return conflict("container name is already present");
        }
        Ok(false) => {}
        Err(error) => {
            app.active.remove(&input.volume, &input.container);
            return operation_error(error);
        }
    }
    drop(volume_guard);
    drop(lock);
    let task_app = Arc::clone(&app);
    let task_input = input.clone();
    let task_image = run_image.clone();
    let task = tokio::spawn(async move {
        tracing::info!(container=%task_input.container, volume=%task_input.volume, "child execution started");
        let result = run_child(&task_app, &task_input, owner, &task_image).await;
        let confirmed = task_app
            .confirm_execution_cleanup(&task_input.container, owner, &task_input.volume)
            .await;
        if confirmed {
            task_app
                .active
                .remove(&task_input.volume, &task_input.container);
        } else {
            tracing::error!(
                container=%task_input.container,
                volume=%task_input.volume,
                "execution cleanup unconfirmed; volume remains blocked"
            );
        }
        match &result {
            Ok(output) => tracing::info!(
                container=%task_input.container,
                exit_code=?output.exit_code,
                "child execution finished"
            ),
            Err(error) => {
                tracing::warn!(container=%task_input.container, %error, "child execution failed")
            }
        }
        (result, confirmed)
    });
    // The execution task is detached from this request. If the client cancels,
    // the task still runs cleanup and only then releases the volume marker.
    match task.await {
        Ok((result, confirmed)) => {
            if !confirmed {
                return operation_error(
                    "execution cleanup could not be confirmed; volume remains blocked",
                );
            }
            match result {
                Ok(output) => Json(json!({
                    "exitCode": output.exit_code,
                    "stdout": String::from_utf8_lossy(&output.stdout),
                    "stderr": String::from_utf8_lossy(&output.stderr),
                    "stdoutTruncated": output.stdout_truncated,
                    "stderrTruncated": output.stderr_truncated
                }))
                .into_response(),
                Err(error) => operation_error(error),
            }
        }
        Err(error) => {
            tracing::error!(%error, "execution task failed; scheduling cleanup confirmation");
            let cleanup_app = Arc::clone(&app);
            let container = input.container.clone();
            let volume = input.volume.clone();
            tokio::spawn(async move {
                if cleanup_app
                    .confirm_execution_cleanup(&container, owner, &volume)
                    .await
                {
                    cleanup_app.active.remove(&volume, &container);
                }
            });
            operation_error("execution task failed; cleanup is being confirmed")
        }
    }
}

#[derive(Debug)]
struct ChildOutput {
    exit_code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
}

async fn run_child(
    app: &App,
    input: &RunContainer,
    owner: ResourceOwner,
    image: &str,
) -> Result<ChildOutput, String> {
    let timeout = Duration::from_secs(input.timeout_secs);
    let owner_label = format!("{OWNER_LABEL}={}", owner.as_str());
    let args = vec![
        "run".to_owned(),
        "--rm".to_owned(),
        format!("--name={}", input.container),
        format!("--label={MANAGED_LABEL}"),
        format!("--label={WORKSPACE_LABEL}={}", input.volume),
        format!("--label={owner_label}"),
        "--pull=never".to_owned(),
        "--network=none".to_owned(),
        "--read-only".to_owned(),
        "--tmpfs=/tmp:rw,noexec,nosuid,size=512m".to_owned(),
        "--tmpfs=/run:rw,noexec,nosuid,size=16m".to_owned(),
        // Cargo must execute freshly built test binaries. Keep its target
        // directory on an executable ephemeral tmpfs, outside the workspace
        // volume, so build artifacts never enter the exported tar.
        "--tmpfs=/cargo-target:rw,nodev,nosuid,size=512m".to_owned(),
        "--cap-drop=all".to_owned(),
        "--security-opt=no-new-privileges".to_owned(),
        "--ulimit=fsize=67108864".to_owned(),
        "--pids-limit=128".to_owned(),
        "--memory=1g".to_owned(),
        "--cpus=2".to_owned(),
        "--workdir=/workspace".to_owned(),
        "--env=HOME=/tmp".to_owned(),
        "--env=TMPDIR=/tmp".to_owned(),
        "--env=CARGO_TARGET_DIR=/cargo-target".to_owned(),
        format!("--volume={}:/workspace:rw", input.volume),
        image.to_owned(),
    ];
    let mut command = app.podman_command(args.iter().map(String::as_str));
    for argument in &input.argv {
        command.arg(argument);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("child container could not start: {error}"))?;
    let Some(stdout) = child.stdout.take() else {
        return Err("child stdout unavailable".into());
    };
    let Some(stderr) = child.stderr.take() else {
        return Err("child stderr unavailable".into());
    };
    let stdout_task = tokio::spawn(read_bounded(stdout, MAX_STREAM_BYTES));
    let stderr_task = tokio::spawn(read_bounded(stderr, MAX_STREAM_BYTES));
    let status = match time::timeout(timeout + Duration::from_secs(15), child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => {
            stdout_task.abort();
            stderr_task.abort();
            return Err(format!("child container wait failed: {error}"));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = app
                .remove_execution_container_for(&input.container, owner, &input.volume)
                .await;
            stdout_task.abort();
            stderr_task.abort();
            return Err("child container execution timed out".into());
        }
    };
    let _ = app
        .remove_execution_container_for(&input.container, owner, &input.volume)
        .await;
    let (stdout, stdout_truncated) = stdout_task
        .await
        .map_err(|error| format!("child stdout reader: {error}"))?
        .map_err(|error| format!("child stdout reader: {error}"))?;
    let (stderr, stderr_truncated) = stderr_task
        .await
        .map_err(|error| format!("child stderr reader: {error}"))?
        .map_err(|error| format!("child stderr reader: {error}"))?;
    Ok(ChildOutput {
        exit_code: status.code(),
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

async fn remove_container(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(container): AxumPath<String>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic containers");
    }
    if !is_valid_container_name(&container) {
        return bad_request("invalid container name");
    }
    let lock = app.resource_lock(&container);
    let _guard = lock.lock().await;
    match app.remove_container_locked(&container, owner).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => mutation_error(error),
    }
}

async fn container_status(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(container): AxumPath<String>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner == ResourceOwner::Environment {
        return forbidden("environment owner cannot use generic containers");
    }
    if !is_valid_container_name(&container) {
        return bad_request("invalid container name");
    }
    let lock = app.resource_lock(&container);
    let _guard = lock.lock().await;
    let Some(labels) = (match app.container_labels(&container).await {
        Ok(labels) => labels,
        Err(error) => return operation_error(error),
    }) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"container not found"})),
        )
            .into_response();
    };
    if !resource_owner_matches(&labels, owner) {
        return conflict("container is not owned by the authenticated service");
    }
    let output = match app
        .podman_output([
            "inspect",
            "--format",
            "{{.State.Status}} {{.State.ExitCode}}",
            container.as_str(),
        ])
        .await
    {
        Ok(output) => output,
        Err(error) => return operation_error(error),
    };
    if !output.status.success() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error":"container not found"})),
        )
            .into_response();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.split_whitespace();
    let status = parts.next().unwrap_or("unknown");
    let exit_code = parts
        .next()
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or(-1);
    Json(json!({"container":container,"status":status,"exitCode":exit_code})).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct StartProvider {
    container: String,
    session_subdir: String,
    timeout_secs: u64,
    env: Vec<(String, String)>,
}

async fn start_provider(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<StartProvider>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner != ResourceOwner::Provider {
        return forbidden("only the provider owner may start provider sessions");
    }
    if !is_valid_provider_container_name(&input.container) {
        return bad_request("invalid provider container identity");
    }
    if !valid_provider_session_subdir(&input.session_subdir) {
        return bad_request("invalid provider session directory");
    }
    if input.timeout_secs == 0 || input.timeout_secs > MAX_PROVIDER_RUNTIME.as_secs() {
        return bad_request("provider timeout must be between 1 and the allowed bound");
    }
    if let Err(error) = validate_env(&input.env) {
        return bad_request(&error);
    }
    if app.provider_kind.is_empty() {
        return bad_request("provider runtime is not configured");
    }
    let Some(image) = app.provider_images.iter().next() else {
        return bad_request("provider image is not configured");
    };
    if app.provider_images.len() != 1 {
        return bad_request("provider image allowlist must contain exactly one image");
    }
    let lock = app.resource_lock(&input.container);
    let _guard = lock.lock().await;
    let session_source = app.provider_session_root.join(&input.session_subdir);
    let canonical = match session_source.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return bad_request(&format!(
                "provider session directory is unavailable: {error}"
            ));
        }
    };
    let canonical_root = match app.provider_session_root.canonicalize() {
        Ok(path) => path,
        Err(error) => {
            return operation_error(format!("provider session root is unavailable: {error}"));
        }
    };
    if !canonical.starts_with(&canonical_root) || !canonical.is_dir() {
        return bad_request("provider session directory escapes the configured root");
    }
    let mount = format!(
        "type=bind,source={},destination=/session,bind-propagation=rprivate",
        canonical.to_string_lossy()
    );
    let mut args: Vec<String> = vec![
        "run".into(),
        "--detach".into(),
        format!("--name={}", input.container),
        format!("--label={MANAGED_LABEL}"),
        format!("--label={OWNER_LABEL}=provider"),
        "--pull=never".into(),
        "--network=none".into(),
        "--read-only".into(),
        "--tmpfs=/tmp:rw,noexec,nosuid,size=512m".into(),
        "--tmpfs=/run:rw,noexec,nosuid,size=16m".into(),
        "--cap-drop=all".into(),
        "--security-opt=no-new-privileges".into(),
        "--ulimit=fsize=67108864".into(),
        "--user=10001:10001".into(),
        "--pids-limit=256".into(),
        "--memory=4g".into(),
        "--cpus=2".into(),
        "--workdir=/session".into(),
        format!("--mount={mount}"),
    ];
    for (key, value) in &input.env {
        args.push(format!("--env={key}={value}"));
    }
    args.push(image.clone());
    let output = match time::timeout(
        COMMAND_TIMEOUT,
        app.podman_command(args.iter().map(String::as_str)).output(),
    )
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => return operation_error(format!("provider start failed: {error}")),
        Err(_) => return operation_error("provider start timed out"),
    };
    if !output.status.success() {
        let _ = app
            .remove_container_locked(&input.container, ResourceOwner::Provider)
            .await;
        return operation_error(format!("provider start failed: {}", stderr(&output)));
    }
    tracing::info!(container=%input.container, subdir=%input.session_subdir, "provider container started");
    let reaper = Arc::clone(&app);
    let reaper_container = input.container.clone();
    let reaper_seconds = input.timeout_secs;
    if reaper_seconds > 0 {
        tokio::spawn(async move {
            time::sleep(Duration::from_secs(reaper_seconds)).await;
            tracing::warn!(container=%reaper_container, "provider container reached its lifetime bound; removing");
            if let Err(error) = reaper
                .remove_container_for(&reaper_container, ResourceOwner::Provider)
                .await
            {
                tracing::warn!(container=%reaper_container, %error, "provider reaper cleanup failed");
            }
        });
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "container": input.container,
            "sessionSubdir": input.session_subdir,
            "image": image
        })),
    )
        .into_response()
}

#[derive(Debug)]
struct EnvironmentBrokerFailure {
    code: String,
    message: String,
    status: StatusCode,
}

impl EnvironmentBrokerFailure {
    fn new(code: &str, message: impl Into<String>) -> Self {
        let status = match code {
            "ENVIRONMENT_BUILD_TIMEOUT" => StatusCode::GATEWAY_TIMEOUT,
            "ENVIRONMENT_BUILD_FAILED" => StatusCode::UNPROCESSABLE_ENTITY,
            "ENVIRONMENT_BUILDER_UNAVAILABLE" => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        };
        Self {
            code: code.to_owned(),
            message: message.into().chars().take(2_000).collect(),
            status,
        }
    }

    fn response(self) -> Response {
        (
            self.status,
            Json(json!({
                "code": self.code,
                "error": self.message,
            })),
        )
            .into_response()
    }
}

struct ValidatedEnvironmentRequest {
    image_id: String,
    workspace: Vec<(String, Vec<u8>)>,
    fetch_hosts: BTreeSet<String>,
}

async fn build_environment(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentBrokerRequest>,
) -> Response {
    environment_operation(app, headers, input, EnvironmentBrokerOperation::Build).await
}

async fn resolve_environment(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentBrokerRequest>,
) -> Response {
    environment_operation(app, headers, input, EnvironmentBrokerOperation::Resolve).await
}

async fn install_environment(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentBrokerRequest>,
) -> Response {
    environment_operation(app, headers, input, EnvironmentBrokerOperation::InstallTool).await
}

async fn identity_facts_environment(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentBrokerRequest>,
) -> Response {
    environment_operation(
        app,
        headers,
        input,
        EnvironmentBrokerOperation::IdentityFacts,
    )
    .await
}

const ENVIRONMENT_CHECK_SETUP_GRACE_SECS: u64 = 180;

async fn check_environment(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentCheckRequest>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !matches!(
        owner,
        ResourceOwner::Environment | ResourceOwner::Supervisor | ResourceOwner::Verifier
    ) {
        return forbidden(
            "environment checks require the environment, supervisor or verifier owner token",
        );
    }
    if let Err(error) = input.validate_shape() {
        return bad_request(&error);
    }
    let image_id = match validate_environment_check_request(&app, &input).await {
        Ok(image_id) => image_id,
        Err(failure) => return failure.response(),
    };
    let container = format!("factory-env-{}", uuid::Uuid::new_v4().simple());
    let volume = input.workspace_volume.clone();
    let lock = app.resource_lock(&volume);
    let volume_guard = lock.lock().await;
    if app.active.is_active(&volume) {
        return conflict("workspace volume has an active execution");
    }
    if let Err(error) = app.require_volume_owner(&volume, owner).await {
        return mutation_error(error);
    }
    if app
        .check_cancellations
        .is_cancelled(&input.check_token, &volume)
    {
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "code": "ENVIRONMENT_CHECK_CANCELLED",
                "error": "environment check was cancelled before registration"
            })),
        )
            .into_response();
    }
    if !app
        .active
        .register_check(&volume, &container, &input.check_token)
    {
        return conflict("workspace volume or check container is already active");
    }
    match app.container_present(&container).await {
        Ok(true) => {
            app.active.remove(&volume, &container);
            return conflict("check container name is already present");
        }
        Ok(false) => {}
        Err(error) => {
            app.active.remove(&volume, &container);
            return operation_error(error);
        }
    }
    drop(volume_guard);
    drop(lock);
    let started = Instant::now();
    let deadline = started
        + Duration::from_secs(u64::from(input.check.timeout_secs))
        + Duration::from_secs(ENVIRONMENT_CHECK_SETUP_GRACE_SECS);
    let task_app = Arc::clone(&app);
    let task_container = container.clone();
    let task_volume = volume.clone();
    let task = tokio::spawn(async move {
        let result = execute_environment_check(
            task_app.clone(),
            input,
            image_id,
            task_container.clone(),
            deadline,
        )
        .await;
        let confirmed = cleanup_environment_check_container(&task_app, &task_container).await;
        if confirmed {
            task_app.active.remove(&task_volume, &task_container);
        } else {
            tracing::error!(
                container = %task_container,
                volume = %task_volume,
                "environment check cleanup unconfirmed; workspace volume remains blocked"
            );
        }
        (result, confirmed)
    });
    match task.await {
        Ok((result, confirmed)) => {
            if !confirmed {
                return operation_error(
                    "environment check cleanup could not be confirmed; workspace volume remains blocked",
                );
            }
            match result {
                Ok(mut result) => {
                    result.cleanup_confirmed = true;
                    Json(result).into_response()
                }
                Err(failure) => failure.response(),
            }
        }
        Err(error) => {
            tracing::error!(%error, "environment check task failed; scheduling cleanup confirmation");
            let cleanup_app = Arc::clone(&app);
            let cleanup_container = container.clone();
            let cleanup_volume = volume.clone();
            tokio::spawn(async move {
                if cleanup_environment_check_container(&cleanup_app, &cleanup_container).await {
                    cleanup_app
                        .active
                        .remove(&cleanup_volume, &cleanup_container);
                }
            });
            operation_error("environment check task failed; cleanup is being confirmed")
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EnvironmentCheckCancelRequest {
    workspace_volume: String,
    check_token: String,
}

/// Cancel the builder check currently using one caller-owned workspace volume.
/// The broker resolves its own check container; the caller never supplies or
/// guesses a container name. Cleanup is confirmed before reporting success.
async fn cancel_environment_check(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(input): Json<EnvironmentCheckCancelRequest>,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if !matches!(
        owner,
        ResourceOwner::Environment | ResourceOwner::Supervisor | ResourceOwner::Verifier
    ) {
        return forbidden(
            "environment check cancellation requires the environment, supervisor or verifier owner token",
        );
    }
    if !is_valid_volume_name(&input.workspace_volume) {
        return bad_request("invalid environment check workspace volume");
    }
    if !is_valid_check_token(&input.check_token) {
        return bad_request("invalid environment check token");
    }
    let lock = app.resource_lock(&input.workspace_volume);
    let _guard = lock.lock().await;
    match app
        .require_volume_owner(&input.workspace_volume, owner)
        .await
    {
        Ok(()) => {}
        // Staging removes and recreates the volume, so a cancellation that
        // races that window cannot inspect ownership yet. The token is
        // unguessable and the check handler will observe the tombstone; record
        // it instead of letting the check start.
        Err(MutationError::Failed(_)) => {}
        Err(error) => return mutation_error(error),
    }
    let active = app
        .active
        .check_for(&input.workspace_volume, &input.check_token);
    match active {
        None => {
            // The request is still validating or has not arrived. Record the
            // tombstone so it cannot register or spawn later.
            if !app
                .check_cancellations
                .cancel(&input.check_token, &input.workspace_volume)
            {
                return operation_error(
                    "environment check cancellation table is full; refusing to claim cancellation",
                );
            }
            Json(json!({"cancelled": true})).into_response()
        }
        Some(ActiveCheckLookup::Matching(container)) => {
            if !app
                .check_cancellations
                .cancel(&input.check_token, &input.workspace_volume)
            {
                return operation_error(
                    "environment check cancellation table is full; refusing to claim cancellation",
                );
            }
            // Check containers are `factory-env-<uuid>` and are the only active
            // environment-owned containers on a workspace volume. Generic exec
            // and provider containers use distinct prefixes.
            if !container.starts_with("factory-env-") || container.len() <= "factory-env-".len() {
                return conflict("active resource is not an environment check container");
            }
            if !cleanup_environment_check_container(&app, &container).await {
                return operation_error(
                    "environment check cancellation cleanup could not be confirmed; volume remains blocked",
                );
            }
            app.active.remove(&input.workspace_volume, &container);
            Json(json!({"cancelled": true})).into_response()
        }
        Some(ActiveCheckLookup::OtherCheck) => (
            StatusCode::CONFLICT,
            Json(json!({
                "cancelled": false,
                "state": "TOKEN_MISMATCH",
                "error": "the active check belongs to a different token"
            })),
        )
            .into_response(),
        Some(ActiveCheckLookup::NotCheck) => (
            StatusCode::CONFLICT,
            Json(json!({
                "cancelled": false,
                "state": "NOT_A_CHECK",
                "error": "the active resource is not an environment check"
            })),
        )
            .into_response(),
    }
}

async fn validate_environment_check_request(
    app: &Arc<App>,
    input: &EnvironmentCheckRequest,
) -> Result<String, EnvironmentBrokerFailure> {
    if input.plan.schema_version
        != factory_native::planning::environment::ENVIRONMENT_SCHEMA_VERSION
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_PLAN_INVALID",
            "unsupported environment plan schema version",
        ));
    }
    if input.image.is_empty() || input.digest.is_empty() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder image/digest is incomplete",
        ));
    }
    if factory_native::runtime_config::validate_platform_token(&input.plan.builder.platform)
        .is_err()
        || factory_native::runtime_config::validate_platform_token(&input.spec.platform).is_err()
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_UNSUPPORTED",
            "the plan or spec platform is not a valid Nix system token",
        ));
    }
    if input.plan.builder.image != input.image
        || input.plan.builder.digest != input.digest
        || input.plan.builder.policy_revision
            != factory_native::planning::environment::ENVIRONMENT_POLICY_REVISION
        || input.spec.builder_image != input.image
        || input.spec.builder_image_digest != input.digest
        || input.spec.platform != input.plan.builder.platform
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the plan, spec or request builder identity does not match",
        ));
    }
    if input.plan.status != factory_native::planning::environment::EnvironmentPlanStatus::Frozen {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NOT_FROZEN",
            "the environment check plan is not FROZEN",
        ));
    }
    if input.spec.status != factory_native::planning::environment::EnvironmentSpecStatus::Frozen {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NOT_FROZEN",
            "the environment check spec is not FROZEN",
        ));
    }
    factory_native::planning::environment::EnvironmentExecutionBinding {
        plan: input.plan.clone(),
        spec: input.spec.clone(),
        receipt: input.receipt.clone(),
        revision: None,
    }
    .validate()
    .map_err(|error| EnvironmentBrokerFailure::new(error.code_str(), error.message))?;
    if input.plan.resources.disk_mib == 0
        || input.plan.resources.disk_mib > MAX_ENVIRONMENT_DISK_MIB
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_RESOURCE_LIMIT",
            "the plan disk bound is outside the broker maximum",
        ));
    }
    if input.plan.network.fetch_allowlist.len() > 32 {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the plan fetch allowlist exceeds its bound",
        ));
    }
    app.resolve_environment_builder_image(&input.image, &input.digest)
        .await
}

fn environment_check_cache_volume(spec_sha256: &str) -> String {
    let cache_key: String = spec_sha256.chars().take(32).collect();
    format!("factory-env-cache-{cache_key}")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuilderCheckResult {
    schema_version: u32,
    status: String,
    #[serde(default)]
    check_id: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    spec_sha256: String,
    #[serde(default)]
    environment_revision_sha256: String,
    #[serde(default)]
    environment_revision_seq: u32,
    #[serde(default)]
    exit_code: Option<i32>,
    #[serde(default)]
    expect_exit: i32,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    stderr: String,
    #[serde(default)]
    stderr_tail: String,
    #[serde(default)]
    stdout_truncated: bool,
    #[serde(default)]
    stderr_truncated: bool,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    error: Option<Value>,
}

fn builder_check_request_json(
    input: &EnvironmentCheckRequest,
) -> Result<Value, EnvironmentBrokerFailure> {
    let encode = |name: &str, value: Result<Value, serde_json::Error>| {
        value.map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_SPEC_INVALID",
                format!("cannot encode the environment {name}"),
            )
        })
    };
    let plan = encode("plan", serde_json::to_value(&input.plan))?;
    let spec = encode("spec", serde_json::to_value(&input.spec))?;
    let receipt = encode("receipt", serde_json::to_value(&input.receipt))?;
    let check = encode("check", serde_json::to_value(&input.check))?;
    Ok(json!({
        "schemaVersion": 1,
        "plan": plan,
        "spec": spec,
        "receipt": receipt,
        "check": check,
        "environmentRevisionSha256": input.environment_revision_sha256,
        "environmentRevisionSeq": input.environment_revision_seq,
        "toolStorePaths": input.tool_store_paths,
        "workspace": "/inputs/workspace",
        "runDir": "/cache",
        "fetchNetwork": "none",
        "fetchPolicy": {
            "network": "none",
            "proxy": null,
            "allowlist": input.plan.network.fetch_allowlist,
            "enforcedBy": "offline",
        },
    }))
}

async fn execute_environment_check(
    app: Arc<App>,
    input: EnvironmentCheckRequest,
    image_id: String,
    container: String,
    deadline: Instant,
) -> Result<factory_native::runtime_broker::EnvironmentCheckResult, EnvironmentBrokerFailure> {
    let cache_volume = environment_check_cache_volume(&input.spec.spec_sha256);
    let outcome = execute_environment_check_inner(
        Arc::clone(&app),
        input,
        image_id,
        container,
        deadline,
        &cache_volume,
    )
    .await;
    if let Err(failure) = &outcome
        && failure.code == "ENVIRONMENT_RESOURCE_LIMIT"
        && environment_failure_is_storage_bound(failure)
        && let Err(purge_error) = purge_environment_cache(&app, &cache_volume).await
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_RESOURCE_LIMIT",
            format!("{}; cache quarantine: {purge_error}", failure.message),
        ));
    }
    outcome
}

/// The persistent cache is purged only for a storage/cache overrun or an
/// explicitly reported cache/filesystem failure. A memory OOM, SIGKILL,
/// cancellation or generic resource failure must not destroy reusable cache.
fn environment_failure_is_storage_bound(failure: &EnvironmentBrokerFailure) -> bool {
    let message = failure.message.to_ascii_lowercase();
    ["disk", "storage", "filesystem", "over-budget", "quota"]
        .iter()
        .any(|marker| message.contains(marker))
}

fn builder_fetch_recovery_request_json(
    input: &EnvironmentCheckRequest,
    network: &str,
    proxy: &str,
) -> Result<Value, EnvironmentBrokerFailure> {
    if network == "none" {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the environment fetch recovery requires broker egress",
        ));
    }
    let plan = serde_json::to_value(&input.plan).map_err(|_| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "cannot encode the environment fetch recovery plan",
        )
    })?;
    let spec = serde_json::to_value(&input.spec).map_err(|_| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "cannot encode the environment fetch recovery spec",
        )
    })?;
    Ok(json!({
        "schemaVersion": 1,
        "plan": plan,
        "spec": spec,
        "workspace": "/inputs/workspace",
        "runDir": "/cache",
        "fetchNetwork": network,
        "fetchPolicy": {
            "network": network,
            "proxy": proxy,
            "allowlist": input.plan.network.fetch_allowlist,
            "enforcedBy": "broker",
        },
        "fetchProxy": proxy,
    }))
}

fn environment_check_failure_is_cache_miss(failure: &EnvironmentBrokerFailure) -> bool {
    if failure.code == "ENVIRONMENT_NETWORK_DENIED" {
        return true;
    }
    let message = failure.message.to_ascii_lowercase();
    message.contains("store path that the broker did not prefetch")
        || (message.contains("offline") && message.contains("prefetch"))
}

/// A frozen check can only use network for this one bounded fetch recovery
/// attempt when its offline restore (or check execution) reports the exact
/// prefetch cache-miss blocker. The fetch uses the same frozen plan allowlist
/// and existing broker egress machinery; it never widens policy and always
/// removes its temporary request file and egress before the offline retry.
async fn recover_environment_check_fetch(
    app: &Arc<App>,
    input: &EnvironmentCheckRequest,
    image_id: &str,
    container: &str,
    deadline: Instant,
    cache_volume: &str,
) -> Result<(), EnvironmentBrokerFailure> {
    if app
        .check_cancellations
        .is_cancelled(&input.check_token, &input.workspace_volume)
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_CHECK_CANCELLED",
            "the environment check was cancelled before fetch recovery",
        ));
    }
    if input.spec.network_policy != input.plan.network {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the frozen spec network policy does not match the plan",
        ));
    }
    tracing::info!(
        container = %container,
        spec = %input.spec.spec_sha256,
        "environment check reported a prefetch cache miss; running bounded fetch recovery"
    );
    let hosts = plan_fetch_hosts(&input.plan.network.fetch_allowlist)?;
    let mut egress = acquire_environment_egress(app, &hosts).await?;
    let fetch = async {
        let request =
            builder_fetch_recovery_request_json(input, &egress.network, &egress.proxy_url)?;
        let request_bytes = serde_json::to_vec(&request).map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_SPEC_INVALID",
                "cannot encode the environment fetch recovery request",
            )
        })?;
        let cache_tar = build_tar(
            &[(
                ENVIRONMENT_FETCH_RECOVERY_REQUEST_FILE.to_owned(),
                request_bytes,
            )],
            &[],
        )?;
        import_environment_volume(app, cache_volume, cache_tar).await?;
        // The failed check and the recovery fetch share the active check
        // container name so cancellation continues to target whichever phase
        // is running.
        let _ = app
            .podman_output(["rm", "--force", "--time=0", container])
            .await;
        run_environment_container(
            app,
            image_id,
            container,
            &egress.network,
            Some(&egress.proxy_url),
            &input.plan,
            Some(deadline),
            &input.workspace_volume,
            cache_volume,
            "fetch",
            ENVIRONMENT_FETCH_RECOVERY_REQUEST_FILE,
            false,
            Some(&input.check_token),
        )
        .await?;
        let _ = app
            .podman_output(["rm", "--force", "--time=0", container])
            .await;
        Ok::<(), EnvironmentBrokerFailure>(())
    }
    .await;
    egress.cleanup().await;
    let cleanup = remove_environment_cache_file(
        app,
        image_id,
        cache_volume,
        ENVIRONMENT_FETCH_RECOVERY_REQUEST_FILE,
    )
    .await;
    match (fetch, cleanup) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}

async fn execute_environment_check_inner(
    app: Arc<App>,
    input: EnvironmentCheckRequest,
    image_id: String,
    container: String,
    deadline: Instant,
    cache_volume: &str,
) -> Result<factory_native::runtime_broker::EnvironmentCheckResult, EnvironmentBrokerFailure> {
    let started = Instant::now();
    // The per-spec cache holds the builder's prepared workspace and check
    // result. Serialize checks for the same spec so one check cannot overwrite
    // another's workspace or result while it runs.
    let cache_lock = app.resource_lock(cache_volume);
    let _cache_guard = cache_lock.lock().await;
    if app
        .check_cancellations
        .is_cancelled(&input.check_token, &input.workspace_volume)
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_CHECK_CANCELLED",
            "the environment check was cancelled before setup",
        ));
    }
    ensure_environment_store(&app, &image_id).await?;
    bound_environment_caches(&app, cache_volume).await?;
    create_environment_volume(&app, cache_volume, &input.spec.spec_sha256, true).await?;
    let request = builder_check_request_json(&input)?;
    let request_bytes = serde_json::to_vec(&request).map_err(|_| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "cannot encode the environment check request",
        )
    })?;
    let cache_tar = build_tar(
        &[
            ("request.json".to_owned(), request_bytes),
            (".factory-cache".to_owned(), b"factory\n".to_vec()),
        ],
        &["./"],
    )?;
    import_environment_volume(&app, cache_volume, cache_tar).await?;
    let mut outcome = execute_environment_check_attempt(
        &app,
        &input,
        &image_id,
        &container,
        deadline,
        cache_volume,
        started,
    )
    .await;
    if let Err(failure) = &outcome
        && environment_check_failure_is_cache_miss(failure)
    {
        recover_environment_check_fetch(
            &app,
            &input,
            &image_id,
            &container,
            deadline,
            cache_volume,
        )
        .await?;
        outcome = execute_environment_check_attempt(
            &app,
            &input,
            &image_id,
            &container,
            deadline,
            cache_volume,
            started,
        )
        .await;
    }
    outcome
}

async fn execute_environment_check_attempt(
    app: &Arc<App>,
    input: &EnvironmentCheckRequest,
    image_id: &str,
    container: &str,
    deadline: Instant,
    cache_volume: &str,
    started: Instant,
) -> Result<factory_native::runtime_broker::EnvironmentCheckResult, EnvironmentBrokerFailure> {
    let output = run_environment_container(
        app,
        image_id,
        container,
        "none",
        None,
        &input.plan,
        Some(deadline),
        &input.workspace_volume,
        cache_volume,
        "check",
        "request.json",
        true,
        Some(&input.check_token),
    )
    .await?;
    let result: BuilderCheckResult = match read_environment_json(
        app,
        image_id,
        cache_volume,
        "check-result.json",
        "ENVIRONMENT_BUILD_FAILED",
    )
    .await
    {
        Ok(result) => result,
        Err(failure) => {
            if let Some((code, message)) = failure_from_builder_output(&output.stdout)
                .or_else(|| failure_from_builder_output(&output.stderr))
            {
                return Err(EnvironmentBrokerFailure::new(&code, message));
            }
            return Err(failure);
        }
    };
    if let Some(error) = result.error {
        let code = error
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("ENVIRONMENT_BUILD_FAILED");
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("the environment check failed before execution");
        return Err(EnvironmentBrokerFailure::new(code, message));
    }
    if result.schema_version != 1 {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "the environment builder returned an unsupported check result",
        ));
    }
    if result.check_id != input.check.check_id {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder ran a different check id",
        ));
    }
    if result.description != input.check.description {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder check bound a different description",
        ));
    }
    if result.spec_sha256 != input.spec.spec_sha256 {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder check bound a different spec",
        ));
    }
    if result.environment_revision_sha256 != input.environment_revision_sha256
        || result.environment_revision_seq != input.environment_revision_seq
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder check bound a different environment revision",
        ));
    }
    if result.expect_exit != input.check.expect_exit {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder check bound a different expected exit",
        ));
    }
    let Some(exit_code) = result.exit_code else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            "the environment builder check produced no exit code",
        ));
    };
    let passed = exit_code == result.expect_exit;
    let status = match (result.status.as_str(), passed) {
        ("PASSED", true) => EnvironmentCheckStatus::Passed,
        ("FAILED", false) => EnvironmentCheckStatus::Failed,
        _ => {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                "the environment builder check status contradicts its exit code",
            ));
        }
    };
    let mut logs = Vec::new();
    let mut logs_truncated = false;
    append_logs(
        &mut logs,
        &mut logs_truncated,
        result.stdout.as_bytes(),
        result.stderr.as_bytes(),
    );
    let duration_ms = if result.duration_ms > 0 {
        result.duration_ms
    } else {
        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
    };
    let diagnostic = factory_native::runtime_broker::bounded_check_diagnostic(
        &result.description,
        exit_code,
        result.expect_exit,
        &result.stderr_tail,
    );
    Ok(factory_native::runtime_broker::EnvironmentCheckResult {
        check_id: result.check_id,
        spec_sha256: result.spec_sha256,
        environment_revision_sha256: result.environment_revision_sha256,
        environment_revision_seq: result.environment_revision_seq,
        description: result.description,
        status,
        exit_code: Some(exit_code),
        expect_exit: result.expect_exit,
        passed,
        diagnostic,
        logs: final_logs(logs),
        logs_truncated,
        stdout: result.stdout,
        stderr: result.stderr,
        stdout_truncated: result.stdout_truncated,
        stderr_truncated: result.stderr_truncated,
        cleanup_confirmed: false,
        duration_ms,
    })
}

async fn cleanup_environment_check_container(app: &Arc<App>, container: &str) -> bool {
    let _ = app
        .podman_output(["rm", "--force", "--time=0", container])
        .await;
    match app.container_present(container).await {
        Ok(false) => true,
        Ok(true) => {
            tracing::warn!(%container, "environment check container still present after cleanup");
            false
        }
        Err(error) => {
            tracing::warn!(%container, %error, "environment check cleanup could not be confirmed");
            false
        }
    }
}

/// Remove a per-spec cache whose operation exceeded the frozen disk bound. An
/// over-budget cache must never be reused by a later check/build, even if the
/// original container is gone. If removal cannot be confirmed, record a
/// durable ledger block and an immediate in-memory block; if the ledger cannot
/// be written, all cache reuse is denied until restart.
async fn purge_environment_cache(app: &Arc<App>, volume: &str) -> Result<(), String> {
    if !volume.starts_with("factory-env-cache-") {
        return Err("refusing to purge an unexpected cache volume name".into());
    }
    let lock = app.resource_lock(volume);
    let _guard = lock.lock().await;
    let _ = app.podman_output(["volume", "rm", "--force", volume]).await;
    match app.volume_present(volume).await {
        Ok(false) => {
            tracing::warn!(%volume, "purged over-budget environment cache");
            Ok(())
        }
        Ok(true) => {
            tracing::error!(%volume, "over-budget environment cache is still present");
            app.environment_cache_quarantine
                .block(volume)
                .map_err(|error| format!("cache quarantine failed: {error}"))?;
            Err("the over-budget environment cache could not be removed and is quarantined".into())
        }
        Err(error) => {
            tracing::error!(%volume, %error, "over-budget environment cache cleanup could not be confirmed");
            app.environment_cache_quarantine
                .block(volume)
                .map_err(|error| format!("cache quarantine failed: {error}"))?;
            Err(
                "the over-budget environment cache cleanup is unconfirmed and is quarantined"
                    .into(),
            )
        }
    }
}

fn environment_cache_is_quarantined(volume: &str) -> String {
    format!("{volume}{ENVIRONMENT_CACHE_QUARANTINE_SUFFIX}")
}

async fn environment_operation(
    app: Arc<App>,
    headers: HeaderMap,
    input: EnvironmentBrokerRequest,
    expected: EnvironmentBrokerOperation,
) -> Response {
    let Some(owner) = app.owner(&headers) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if owner != ResourceOwner::Environment {
        return forbidden("only the environment owner may run environment operations");
    }
    if input.operation != expected {
        return bad_request("the environment operation does not match its route");
    }
    if let Err(error) = input.validate_shape() {
        return bad_request(&error);
    }
    let validated = match validate_environment_request(&app, &input).await {
        Ok(validated) => validated,
        Err(failure) => return failure.response(),
    };
    // The operation is intentionally detached from HTTP request cancellation:
    // a dropped client connection must not orphan a running builder container.
    // It remains bounded by the frozen deadline and the RunResources drop guard
    // always schedules container/staging cleanup on every exit path.
    let task = tokio::spawn(execute_environment_operation(app, input, validated));
    match task.await {
        Ok(Ok(response)) => Json(response).into_response(),
        Ok(Err(failure)) => failure.response(),
        Err(error) => operation_error(format!("environment operation task failed: {error}")),
    }
}

async fn validate_environment_request(
    app: &Arc<App>,
    input: &EnvironmentBrokerRequest,
) -> Result<ValidatedEnvironmentRequest, EnvironmentBrokerFailure> {
    if input.plan.schema_version
        != factory_native::planning::environment::ENVIRONMENT_SCHEMA_VERSION
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_PLAN_INVALID",
            "unsupported environment plan schema version",
        ));
    }
    if input.image.is_empty() || input.digest.is_empty() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the environment builder image/digest is incomplete",
        ));
    }
    if factory_native::runtime_config::validate_platform_token(&input.plan.builder.platform)
        .is_err()
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_UNSUPPORTED",
            "the plan platform is not a valid Nix system token",
        ));
    }
    if input.plan.builder.image != input.image
        || input.plan.builder.digest != input.digest
        || input.plan.builder.policy_revision
            != factory_native::planning::environment::ENVIRONMENT_POLICY_REVISION
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_HASH_MISMATCH",
            "the plan builder descriptor does not match the broker request",
        ));
    }
    let image_id = app
        .resolve_environment_builder_image(&input.image, &input.digest)
        .await?;
    input.plan.resources.validate().map_err(|error| {
        EnvironmentBrokerFailure::new("ENVIRONMENT_RESOURCE_LIMIT", error.message)
    })?;
    if input.plan.resources.disk_mib == 0
        || input.plan.resources.disk_mib > MAX_ENVIRONMENT_DISK_MIB
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_RESOURCE_LIMIT",
            "the plan disk bound is outside the broker maximum",
        ));
    }
    input.plan.network.validate().map_err(|error| {
        EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error.message)
    })?;
    if !input.plan.nix.sandbox.sandbox
        || input.plan.nix.sandbox.impure
        || input.plan.nix.sandbox.privileged
        || input.plan.nix.sandbox.host_network
        || !input.plan.nix.sandbox.host_mounts.is_empty()
        || !input.plan.nix.sandbox.host_sockets.is_empty()
    {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SANDBOX_DENIED",
            "the environment plan requests an unsafe builder sandbox",
        ));
    }
    if input.plan.nix.allow_unfree {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_LICENSE_DENIED",
            "allowUnfree must remain false",
        ));
    }
    if let Some(spec) = &input.spec {
        if spec.status != factory_native::planning::environment::EnvironmentSpecStatus::Frozen {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NOT_FROZEN",
                "the environment spec is not FROZEN",
            ));
        }
        if spec.builder_image != input.image || spec.builder_image_digest != input.digest {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_HASH_MISMATCH",
                "the frozen spec builder identity does not match the request",
            ));
        }
        if spec.plan_sha256 != input.plan.plan_sha256 {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_HASH_MISMATCH",
                "the frozen spec does not bind the supplied plan hash",
            ));
        }
        if spec.resource_policy != input.plan.resources {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_RESOURCE_LIMIT",
                "the frozen spec resources do not match the plan",
            ));
        }
        if spec.network_policy != input.plan.network {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                "the frozen spec network policy does not match the plan",
            ));
        }
    } else if matches!(
        input.operation,
        EnvironmentBrokerOperation::Build | EnvironmentBrokerOperation::InstallTool
    ) {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "build and install-tool operations require a frozen environment spec",
        ));
    }
    if input.operation == EnvironmentBrokerOperation::IdentityFacts {
        // Observation never stages a workspace or runs a builder phase. It
        // reads only the persistent store and the exact spec-keyed cache
        // written by the preceding resolve/build operation.
        let Some(challenge) = &input.identity_facts else {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                "the identity-facts operation has no challenge",
            ));
        };
        if challenge.runtime_id != input.digest {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                "the identity-facts challenge binds a different runtime",
            ));
        }
        if challenge.plan_sha256 != input.plan.plan_sha256
            || challenge.pin != input.plan.nix.nixpkgs
        {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                "the identity-facts challenge binds a different plan or pin",
            ));
        }
        return Ok(ValidatedEnvironmentRequest {
            image_id,
            workspace: Vec::new(),
            fetch_hosts: BTreeSet::new(),
        });
    }
    let workspace = decode_environment_workspace(&input.workspace_files)?;
    let present: BTreeSet<&str> = workspace.iter().map(|(path, _)| path.as_str()).collect();
    for file in &input.plan.files {
        let generated = file.content.is_some();
        if !generated && !present.contains(file.path.as_str()) {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                format!(
                    "project environment file {} is missing from the broker workspace",
                    file.path
                ),
            ));
        }
    }
    if workspace.is_empty() && input.plan.files.iter().all(|file| file.content.is_none()) {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_PLAN_INVALID",
            "the broker workspace is empty",
        ));
    }
    let fetch_hosts = plan_fetch_hosts(&input.plan.network.fetch_allowlist)?;
    Ok(ValidatedEnvironmentRequest {
        image_id,
        workspace,
        fetch_hosts,
    })
}

fn plan_fetch_hosts(entries: &[String]) -> Result<BTreeSet<String>, EnvironmentBrokerFailure> {
    let mut hosts = BTreeSet::new();
    for entry in entries {
        if entry.starts_with("github:") {
            for host in [
                "github.com",
                "codeload.github.com",
                "raw.githubusercontent.com",
            ] {
                hosts.insert(format!("{host}:443"));
            }
            continue;
        }
        let url = reqwest::Url::parse(entry).map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                format!("fetch allowlist entry {entry:?} is not a valid URL"),
            )
        })?;
        if url.scheme() != "https"
            || url.username() != ""
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                format!("fetch allowlist entry {entry:?} is not a credential-free HTTPS URL"),
            ));
        }
        let host = url.host_str().ok_or_else(|| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                format!("fetch allowlist entry {entry:?} has no host"),
            )
        })?;
        let port = url.port_or_known_default().unwrap_or(443);
        hosts.insert(format!("{host}:{port}"));
        if hosts.len() > 64 {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                "fetch allowlist expands beyond its bound",
            ));
        }
    }
    Ok(hosts)
}

fn decode_environment_workspace(
    files: &[factory_native::runtime_broker::EnvironmentWorkspaceFile],
) -> Result<Vec<(String, Vec<u8>)>, EnvironmentBrokerFailure> {
    if files.len() > MAX_ENVIRONMENT_WORKSPACE_FILES {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_PLAN_INVALID",
            "the environment workspace has too many files",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0usize;
    let mut decoded = Vec::with_capacity(files.len());
    for file in files {
        if !safe_environment_path(&file.path) {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                format!("environment workspace path {:?} is not safe", file.path),
            ));
        }
        if !seen.insert(file.path.clone()) {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                format!("environment workspace path {:?} is duplicated", file.path),
            ));
        }
        let bytes = file.content.as_bytes().to_vec();
        if bytes.len() > MAX_ENVIRONMENT_WORKSPACE_FILE_BYTES {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                format!(
                    "environment workspace file {:?} exceeds its bound",
                    file.path
                ),
            ));
        }
        total = total.saturating_add(bytes.len());
        if total > MAX_ENVIRONMENT_WORKSPACE_BYTES {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                "the environment workspace exceeds its byte bound",
            ));
        }
        decoded.push((file.path.clone(), bytes));
    }
    decoded.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(decoded)
}

fn safe_environment_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && !path.contains("//")
        && path
            .split('/')
            .all(|component| !component.is_empty() && component != "." && component != "..")
}

fn build_tar(
    entries: &[(String, Vec<u8>)],
    directories: &[&str],
) -> Result<Vec<u8>, EnvironmentBrokerFailure> {
    let mut builder = Builder::new(Vec::new());
    for directory in directories {
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Directory);
        header.set_mode(0o755);
        header.set_uid(10_001);
        header.set_gid(10_001);
        header.set_mtime(0);
        header.set_size(0);
        header.set_cksum();
        builder
            .append_data(&mut header, directory, Cursor::new(Vec::new()))
            .map_err(|error| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILD_FAILED",
                    format!("cannot create the environment workspace archive: {error}"),
                )
            })?;
    }
    for (path, bytes) in entries {
        if !safe_environment_path(path) {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_PLAN_INVALID",
                format!("environment archive path {path:?} is not safe"),
            ));
        }
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Regular);
        header.set_mode(0o644);
        header.set_uid(10_001);
        header.set_gid(10_001);
        header.set_mtime(0);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        builder
            .append_data(&mut header, path, Cursor::new(bytes))
            .map_err(|error| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILD_FAILED",
                    format!("cannot create the environment workspace archive: {error}"),
                )
            })?;
    }
    builder.into_inner().map_err(|error| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            format!("cannot finalize the environment workspace archive: {error}"),
        )
    })
}

fn builder_request_json(
    input: &EnvironmentBrokerRequest,
    phase: EnvironmentBrokerOperation,
    network: &str,
    proxy: Option<&str>,
) -> Result<Value, EnvironmentBrokerFailure> {
    let allowlist = input.plan.network.fetch_allowlist.clone();
    let fetch_policy = if network == "none" {
        json!({
            "network": "none",
            "proxy": null,
            "allowlist": allowlist,
            "enforcedBy": "offline",
        })
    } else {
        json!({
            "network": network,
            "proxy": proxy,
            "allowlist": allowlist,
            "enforcedBy": "broker",
        })
    };
    let plan = serde_json::to_value(&input.plan).map_err(|_| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SPEC_INVALID",
            "cannot encode the environment plan",
        )
    })?;
    let mut request = json!({
        "schemaVersion": 1,
        "plan": plan,
        "workspace": "/inputs/workspace",
        "runDir": "/cache",
        "fetchNetwork": network,
        "fetchPolicy": fetch_policy,
    });
    if phase != EnvironmentBrokerOperation::Resolve
        && let Some(spec) = &input.spec
    {
        request["spec"] = serde_json::to_value(spec).map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_SPEC_INVALID",
                "cannot encode the environment spec",
            )
        })?;
    }
    if let Some(proxy) = proxy {
        request["fetchProxy"] = json!(proxy);
    }
    if let Some(install) = &input.install_tool {
        request["installTool"] = serde_json::to_value(install).map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_SPEC_INVALID",
                "cannot encode the install tool request",
            )
        })?;
    }
    Ok(request)
}

struct EnvironmentRunResources {
    app: Arc<App>,
    container: String,
    workspace_volume: String,
    cache_volume: String,
    cache_persistent: bool,
    cleaned: bool,
}

impl EnvironmentRunResources {
    fn new(app: Arc<App>) -> Self {
        let id = uuid::Uuid::new_v4().simple().to_string();
        Self {
            app,
            container: format!("factory-env-{}", &id[..32]),
            workspace_volume: format!("factory-env-ws-{}", &id[..32]),
            cache_volume: format!("factory-env-cache-{}", &id[..32]),
            cache_persistent: false,
            cleaned: false,
        }
    }

    /// A build leaves one owner-scoped cache per exact spec so the later check
    /// can restore the same fetched store offline. The cache name and workspace
    /// label are derived from the immutable spec hash; it is never reused for a
    /// different spec and is not exposed as a host path.
    fn for_spec(app: Arc<App>, spec_sha256: &str) -> Self {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let cache_key: String = spec_sha256.chars().take(32).collect();
        Self {
            app,
            container: format!("factory-env-{}", &id[..32]),
            workspace_volume: format!("factory-env-ws-{}", &id[..32]),
            cache_volume: format!("factory-env-cache-{cache_key}"),
            cache_persistent: true,
            cleaned: false,
        }
    }

    async fn cleanup(&mut self) -> bool {
        if self.cleaned {
            return true;
        }
        self.cleaned = true;
        cleanup_environment_resources(
            &self.app,
            &self.container,
            &self.workspace_volume,
            &self.cache_volume,
            self.cache_persistent,
        )
        .await
    }
}

impl Drop for EnvironmentRunResources {
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        let app = Arc::clone(&self.app);
        let container = self.container.clone();
        let workspace = self.workspace_volume.clone();
        let cache = self.cache_volume.clone();
        let persistent = self.cache_persistent;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ =
                    cleanup_environment_resources(&app, &container, &workspace, &cache, persistent)
                        .await;
            });
        }
    }
}

async fn cleanup_environment_resources(
    app: &Arc<App>,
    container: &str,
    workspace: &str,
    cache: &str,
    cache_persistent: bool,
) -> bool {
    let _ = app
        .podman_output(["rm", "--force", "--time=0", container])
        .await;
    let mut confirmed = true;
    let mut volumes = vec![workspace];
    if !cache_persistent {
        volumes.push(cache);
    }
    for volume in volumes {
        let _ = app.podman_output(["volume", "rm", "--force", volume]).await;
        match app.volume_present(volume).await {
            Ok(false) => {}
            Ok(true) => {
                confirmed = false;
                tracing::warn!(%volume, "environment volume still present after cleanup");
            }
            Err(error) => {
                confirmed = false;
                tracing::warn!(%volume, %error, "environment volume cleanup could not be confirmed")
            }
        }
    }
    match app.container_present(container).await {
        Ok(false) => {}
        Ok(true) => {
            confirmed = false;
            tracing::warn!(%container, "environment container still present after cleanup");
        }
        Err(error) => {
            confirmed = false;
            tracing::warn!(%container, %error, "environment container cleanup could not be confirmed")
        }
    }
    confirmed
}

struct EnvironmentEgress {
    app: Arc<App>,
    network: String,
    slot: u8,
    proxy: Option<dependency_egress::RunningProxy>,
    proxy_url: String,
    cleaned: bool,
}

impl EnvironmentEgress {
    async fn cleanup(&mut self) {
        if self.cleaned {
            return;
        }
        self.cleaned = true;
        let app = Arc::clone(&self.app);
        let network = self.network.clone();
        let slot = self.slot;
        app.environment_egress_slots.lock().await.remove(&slot);
        if let Some(proxy) = self.proxy.take() {
            proxy.abort();
        }
        let _ = app
            .podman_output(["network", "rm", "--force", network.as_str()])
            .await;
    }
}

impl Drop for EnvironmentEgress {
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        if let Some(proxy) = self.proxy.take() {
            proxy.abort();
        }
        let app = Arc::clone(&self.app);
        let network = self.network.clone();
        let slot = self.slot;
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                app.environment_egress_slots.lock().await.remove(&slot);
                let _ = app
                    .podman_output(["network", "rm", "--force", network.as_str()])
                    .await;
            });
        }
    }
}

async fn acquire_environment_egress(
    app: &Arc<App>,
    hosts: &BTreeSet<String>,
) -> Result<EnvironmentEgress, EnvironmentBrokerFailure> {
    if hosts.is_empty() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the environment fetch policy has no allowlisted broker destinations",
        ));
    }
    let allowlist = EgressAllowlist::new(hosts.iter().cloned()).map_err(|error| {
        EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error.to_string())
    })?;
    let mut slots = app.environment_egress_slots.lock().await;
    let mut chosen = None;
    for slot in 1..=ENVIRONMENT_EGRESS_SLOTS {
        if !slots.contains(&slot) {
            chosen = Some(slot);
            break;
        }
    }
    let Some(slot) = chosen else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_RESOURCE_LIMIT",
            "no environment fetch egress slot is available",
        ));
    };
    slots.insert(slot);
    drop(slots);
    #[cfg(test)]
    {
        let mut state = app
            .environment_egress_test
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.acquires += 1;
        if state.mode == TestEnvironmentEgressMode::Fake {
            return Ok(EnvironmentEgress {
                app: Arc::clone(app),
                network: format!("{ENVIRONMENT_NETWORK_PREFIX}{slot}"),
                slot,
                proxy: None,
                proxy_url: format!("http://10.91.{slot}.1:{}", environment_egress_port(slot)),
                cleaned: false,
            });
        }
    }
    let subnet = format!("10.91.{slot}.0/24");
    let gateway = format!("10.91.{slot}.1");
    let network = format!("{ENVIRONMENT_NETWORK_PREFIX}{slot}");
    let peer_subnet = PeerSubnet::parse(&subnet).map_err(|error| {
        EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error.to_string())
    })?;
    let existing = app
        .podman_output(["network", "exists", network.as_str()])
        .await
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error))?;
    if existing.status.success() {
        let inspected = app
            .podman_output([
                "network",
                "inspect",
                "--format",
                "{{json .}}",
                network.as_str(),
            ])
            .await
            .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error))?;
        let managed = serde_json::from_slice::<Value>(&inspected.stdout)
            .ok()
            .and_then(|value| {
                value
                    .pointer("/labels/io.software-factory.owner")
                    .and_then(Value::as_str)
                    .map(|owner| owner == "environment")
            })
            .unwrap_or(false);
        if !managed {
            app.environment_egress_slots.lock().await.remove(&slot);
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                "an unmanaged environment egress network already exists",
            ));
        }
        let _ = app
            .podman_output(["network", "rm", "--force", network.as_str()])
            .await;
    }
    let created = app
        .podman_output([
            "network",
            "create",
            "--internal",
            "--subnet",
            subnet.as_str(),
            "--gateway",
            gateway.as_str(),
            "--label",
            MANAGED_LABEL,
            "--label",
            "io.software-factory.owner=environment",
            network.as_str(),
        ])
        .await;
    if !created.is_ok_and(|output| output.status.success()) {
        app.environment_egress_slots.lock().await.remove(&slot);
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the environment fetch network could not be created",
        ));
    }
    let inspected = app
        .podman_output([
            "network",
            "inspect",
            "--format",
            "{{json .}}",
            network.as_str(),
        ])
        .await
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_NETWORK_DENIED", error))?;
    let value: Value = serde_json::from_slice(&inspected.stdout).map_err(|_| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the environment fetch network inspection is invalid",
        )
    })?;
    if value.get("internal").and_then(Value::as_bool) != Some(true)
        || value
            .pointer("/labels/io.software-factory.managed")
            .and_then(Value::as_str)
            != Some("true")
        || value.pointer("/subnets/0/gateway").and_then(Value::as_str) != Some(gateway.as_str())
    {
        let _ = app
            .podman_output(["network", "rm", "--force", network.as_str()])
            .await;
        app.environment_egress_slots.lock().await.remove(&slot);
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_NETWORK_DENIED",
            "the environment fetch network is not a managed internal network",
        ));
    }
    let address = SocketAddr::new(
        gateway.parse().map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                "invalid environment gateway",
            )
        })?,
        environment_egress_port(slot),
    );
    let proxy = match spawn_dependency_proxy(address, peer_subnet, allowlist).await {
        Ok((proxy, _binding)) => proxy,
        Err(error) => {
            let _ = app
                .podman_output(["network", "rm", "--force", network.as_str()])
                .await;
            app.environment_egress_slots.lock().await.remove(&slot);
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_NETWORK_DENIED",
                format!("the environment fetch proxy could not start: {error}"),
            ));
        }
    };
    Ok(EnvironmentEgress {
        app: Arc::clone(app),
        network,
        slot,
        proxy: Some(proxy),
        proxy_url: format!("http://{address}"),
        cleaned: false,
    })
}

async fn execute_environment_operation(
    app: Arc<App>,
    input: EnvironmentBrokerRequest,
    validated: ValidatedEnvironmentRequest,
) -> Result<factory_native::runtime_broker::EnvironmentBrokerResult, EnvironmentBrokerFailure> {
    if input.operation == EnvironmentBrokerOperation::IdentityFacts {
        return execute_identity_facts_operation(app, input, validated).await;
    }
    let started = Instant::now();
    // `timeoutSecs` is the builder's per-operation timeout. It is not a run
    // deadline: a resolve/build may perform many bounded operations, and the
    // operation task stays detached from the HTTP request. Explicit cleanup
    // remains in RunResources; the startup epoch sweep reconciles a broker
    // restart. There is deliberately no aggregate deadline derived here.
    let mut resources = match input.spec.as_ref() {
        Some(spec) => EnvironmentRunResources::for_spec(Arc::clone(&app), &spec.spec_sha256),
        None => EnvironmentRunResources::new(Arc::clone(&app)),
    };
    let result =
        execute_environment_inner(Arc::clone(&app), &input, &validated, &mut resources, None).await;
    let storage_limit = result.as_ref().err().is_some_and(|failure| {
        failure.code == "ENVIRONMENT_RESOURCE_LIMIT"
            && environment_failure_is_storage_bound(failure)
    });
    let cache_volume = resources.cache_volume.clone();
    let cache_persistent = resources.cache_persistent;
    let cleanup_confirmed = resources.cleanup().await;
    let purge_error = if storage_limit && cache_persistent {
        purge_environment_cache(&app, &cache_volume).await.err()
    } else {
        None
    };
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok((phase, resolution, receipt, installed_tool, logs, logs_truncated)) => {
            Ok(factory_native::runtime_broker::EnvironmentBrokerResult {
                schema_version: 1,
                operation: input.operation,
                phase,
                spec_sha256: input
                    .spec
                    .as_ref()
                    .map(|spec| spec.spec_sha256.clone())
                    .unwrap_or_default(),
                resolution,
                receipt,
                identity_facts: None,
                installed_tool,
                logs,
                logs_truncated,
                cleanup_confirmed,
                duration_ms,
            })
        }
        Err(failure) => {
            if let Some(purge_error) = purge_error {
                Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_RESOURCE_LIMIT",
                    format!("{}; cache quarantine: {purge_error}", failure.message),
                ))
            } else {
                Err(failure)
            }
        }
    }
}

async fn execute_identity_facts_operation(
    app: Arc<App>,
    input: EnvironmentBrokerRequest,
    validated: ValidatedEnvironmentRequest,
) -> Result<factory_native::runtime_broker::EnvironmentBrokerResult, EnvironmentBrokerFailure> {
    let started = Instant::now();
    let Some(spec) = input.spec.as_ref() else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
            "an identity-facts operation requires the frozen environment spec",
        ));
    };
    let Some(challenge) = input.identity_facts.as_ref() else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
            "an identity-facts operation requires a Core-issued challenge",
        ));
    };
    let mut resources = EnvironmentRunResources::for_spec(Arc::clone(&app), &spec.spec_sha256);
    let result = async {
        ensure_environment_store(&app, &validated.image_id).await?;
        create_environment_volume(
            &app,
            &resources.workspace_volume,
            &resources.workspace_volume,
            false,
        )
        .await?;
        create_environment_volume(&app, &resources.cache_volume, &spec.spec_sha256, true).await?;
        let manifest = match observe_identity_facts(
            &app,
            &validated.image_id,
            &resources.cache_volume,
            challenge,
        )
        .await
        {
            Ok(manifest) => manifest,
            Err(failure) if failure.code == "ENVIRONMENT_IDENTITY_EVIDENCE_ABSENT" => {
                let bytes = read_environment_output(
                    &app,
                    &validated.image_id,
                    &resources.cache_volume,
                    "realisation.json",
                    64 * 1024,
                )
                .await?;
                let runner = AppIdentityFactsRunner(&app);
                reobserve_from_realisation_pointer(
                    &runner,
                    &validated.image_id,
                    &resources.cache_volume,
                    challenge,
                    &spec.spec_sha256,
                    &bytes,
                )
                .await?
            }
            Err(failure) => return Err(failure),
        };
        validate_manifest(challenge, &manifest).map_err(|error| {
            EnvironmentBrokerFailure::new("ENVIRONMENT_IDENTITY_FACTS_REFUSED", error.to_string())
        })?;
        let Some(token) = app.tokens.token(ResourceOwner::Environment) else {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                "the environment owner token is unavailable for signing",
            ));
        };
        let envelope = IdentityFactsEnvelope {
            schema_version: IDENTITY_FACTS_SCHEMA_VERSION,
            context: IDENTITY_FACTS_CONTEXT.into(),
            challenge: challenge.clone(),
            manifest,
        };
        let signature = factory_native::planning::identity_facts::sign(&envelope, token.as_bytes())
            .map_err(|error| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                    error.to_string(),
                )
            })?;
        Ok(IdentityFactsReceipt {
            envelope,
            signature,
        })
    }
    .await;
    let cleanup_confirmed = resources.cleanup().await;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok(identity_facts) => Ok(factory_native::runtime_broker::EnvironmentBrokerResult {
            schema_version: 1,
            operation: input.operation,
            phase: factory_native::runtime_broker::EnvironmentBuildPhase::IdentityFacts,
            spec_sha256: spec.spec_sha256.clone(),
            resolution: None,
            receipt: None,
            identity_facts: Some(identity_facts),
            installed_tool: None,
            logs: String::new(),
            logs_truncated: false,
            cleanup_confirmed,
            duration_ms,
        }),
        Err(failure) => Err(failure),
    }
}

struct AppIdentityFactsRunner<'a>(&'a Arc<App>);

impl factory_native::runtime_broker::IdentityFactsCommandRunner for AppIdentityFactsRunner<'_> {
    fn run_identity_command<'a>(
        &'a self,
        args: Vec<String>,
        operation: &'a str,
        limit: usize,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>
    {
        Box::pin(async move { self.0.run_bounded(args, operation, limit).await })
    }
}

async fn reobserve_from_realisation_pointer(
    runner: &dyn factory_native::runtime_broker::IdentityFactsCommandRunner,
    image_id: &str,
    cache_volume: &str,
    challenge: &IdentityFactsChallenge,
    spec_sha256: &str,
    bytes: &[u8],
) -> Result<IdentityFactsManifest, EnvironmentBrokerFailure> {
    let observation: factory_native::planning::identity_facts::RealisationObservation =
        serde_json::from_slice(bytes).map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_EVIDENCE_ABSENT",
                "the builder realisation pointer is malformed",
            )
        })?;
    observation
        .validate_for(&challenge.plan_sha256, Some(spec_sha256))
        .map_err(|error| {
            EnvironmentBrokerFailure::new("ENVIRONMENT_IDENTITY_EVIDENCE_ABSENT", error.to_string())
        })?;
    factory_native::runtime_broker::observe_identity_facts_with_root(
        runner,
        image_id,
        cache_volume,
        ENVIRONMENT_NIX_STORE_VOLUME,
        challenge,
        &observation.store_path,
    )
    .await
    .map_err(|message| {
        EnvironmentBrokerFailure::new("ENVIRONMENT_IDENTITY_EVIDENCE_ABSENT", message)
    })
}

async fn observe_identity_facts(
    app: &Arc<App>,
    image_id: &str,
    cache_volume: &str,
    challenge: &IdentityFactsChallenge,
) -> Result<IdentityFactsManifest, EnvironmentBrokerFailure> {
    let runner = AppIdentityFactsRunner(app);
    factory_native::runtime_broker::observe_identity_facts_with(
        &runner,
        image_id,
        cache_volume,
        ENVIRONMENT_NIX_STORE_VOLUME,
        challenge,
    )
    .await
    .map_err(|message| {
        let code = if message.contains("no realised store root") {
            "ENVIRONMENT_IDENTITY_EVIDENCE_ABSENT"
        } else {
            "ENVIRONMENT_IDENTITY_FACTS_REFUSED"
        };
        EnvironmentBrokerFailure::new(code, message)
    })
}

async fn execute_environment_inner(
    app: Arc<App>,
    input: &EnvironmentBrokerRequest,
    validated: &ValidatedEnvironmentRequest,
    resources: &mut EnvironmentRunResources,
    deadline: Option<Instant>,
) -> Result<
    (
        factory_native::runtime_broker::EnvironmentBuildPhase,
        Option<factory_native::planning::environment::EnvironmentResolution>,
        Option<factory_native::planning::environment::EnvironmentBuildReceipt>,
        Option<factory_native::planning::environment_revision::InstalledEnvironmentTool>,
        String,
        bool,
    ),
    EnvironmentBrokerFailure,
> {
    ensure_environment_store(&app, &validated.image_id).await?;
    create_environment_volume(
        &app,
        &resources.workspace_volume,
        &resources.workspace_volume,
        false,
    )
    .await?;
    if resources.cache_persistent {
        bound_environment_caches(&app, &resources.cache_volume).await?;
    }
    create_environment_volume(
        &app,
        &resources.cache_volume,
        input
            .spec
            .as_ref()
            .map(|spec| spec.spec_sha256.as_str())
            .unwrap_or(&resources.cache_volume),
        resources.cache_persistent,
    )
    .await?;
    let workspace_tar = build_tar(&validated.workspace, &[])?;
    import_environment_volume(&app, &resources.workspace_volume, workspace_tar).await?;

    let mut egress = if validated.fetch_hosts.is_empty() {
        None
    } else {
        Some(acquire_environment_egress(&app, &validated.fetch_hosts).await?)
    };
    let (fetch_network, fetch_proxy) = match &egress {
        Some(egress) => (egress.network.clone(), Some(egress.proxy_url.clone())),
        None => ("none".to_owned(), None),
    };

    let mut cache_entries = Vec::new();
    match input.operation {
        EnvironmentBrokerOperation::Resolve => {
            let request = builder_request_json(
                input,
                input.operation,
                &fetch_network,
                fetch_proxy.as_deref(),
            )?;
            cache_entries.push((
                "request-resolve.json".to_owned(),
                serde_json::to_vec(&request).map_err(|_| {
                    EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_SPEC_INVALID",
                        "cannot encode the environment resolve request",
                    )
                })?,
            ));
        }
        EnvironmentBrokerOperation::Build => {
            let fetch = builder_request_json(
                input,
                input.operation,
                &fetch_network,
                fetch_proxy.as_deref(),
            )?;
            let build = builder_request_json(input, input.operation, "none", None)?;
            cache_entries.push((
                "request-fetch.json".to_owned(),
                serde_json::to_vec(&fetch).map_err(|_| {
                    EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_SPEC_INVALID",
                        "cannot encode the environment fetch request",
                    )
                })?,
            ));
            cache_entries.push((
                "request-build.json".to_owned(),
                serde_json::to_vec(&build).map_err(|_| {
                    EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_SPEC_INVALID",
                        "cannot encode the environment build request",
                    )
                })?,
            ));
        }
        EnvironmentBrokerOperation::InstallTool => {
            let install = builder_request_json(input, input.operation, "none", None)?;
            cache_entries.push((
                "request-install.json".to_owned(),
                serde_json::to_vec(&install).map_err(|_| {
                    EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_SPEC_INVALID",
                        "cannot encode the environment install-tool request",
                    )
                })?,
            ));
        }
        EnvironmentBrokerOperation::IdentityFacts => {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
                "an identity-facts operation never runs a builder phase",
            ));
        }
    }
    cache_entries.push((".factory-cache".to_owned(), b"factory\n".to_vec()));
    let cache_tar = build_tar(&cache_entries, &["./"])?;
    import_environment_volume(&app, &resources.cache_volume, cache_tar).await?;

    let mut logs = Vec::new();
    let mut logs_truncated = false;
    match input.operation {
        EnvironmentBrokerOperation::Resolve => {
            let output = run_environment_container(
                &app,
                &validated.image_id,
                &resources.container,
                &fetch_network,
                fetch_proxy.as_deref(),
                &input.plan,
                deadline,
                &resources.workspace_volume,
                &resources.cache_volume,
                "resolve",
                "request-resolve.json",
                false,
                None,
            )
            .await;
            if let Some(mut egress) = egress.take() {
                egress.cleanup().await;
            }
            let output = output?;
            append_logs(
                &mut logs,
                &mut logs_truncated,
                &output.stdout,
                &output.stderr,
            );
            let resolution: factory_native::planning::environment::EnvironmentResolution =
                read_environment_json(
                    &app,
                    &validated.image_id,
                    &resources.cache_volume,
                    "resolution.json",
                    "ENVIRONMENT_PIN_MISSING",
                )
                .await?;
            Ok((
                factory_native::runtime_broker::EnvironmentBuildPhase::Resolve,
                Some(resolution),
                None,
                None,
                final_logs(logs),
                logs_truncated,
            ))
        }
        EnvironmentBrokerOperation::Build => {
            if input.phase == Some(factory_native::runtime_broker::EnvironmentBuildPhase::Fetch) {
                if egress.is_none() {
                    return Err(EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_NETWORK_DENIED",
                        "the fetch phase has no allowlisted broker destinations",
                    ));
                }
                let output = run_environment_container(
                    &app,
                    &validated.image_id,
                    &resources.container,
                    &fetch_network,
                    fetch_proxy.as_deref(),
                    &input.plan,
                    deadline,
                    &resources.workspace_volume,
                    &resources.cache_volume,
                    "fetch",
                    "request-fetch.json",
                    false,
                    None,
                )
                .await;
                if let Some(mut egress) = egress.take() {
                    egress.cleanup().await;
                }
                let output = output?;
                append_logs(
                    &mut logs,
                    &mut logs_truncated,
                    &output.stdout,
                    &output.stderr,
                );
                return Ok((
                    factory_native::runtime_broker::EnvironmentBuildPhase::Fetch,
                    None,
                    None,
                    None,
                    final_logs(logs),
                    logs_truncated,
                ));
            }
            if egress.is_some() {
                let output = run_environment_container(
                    &app,
                    &validated.image_id,
                    &resources.container,
                    &fetch_network,
                    fetch_proxy.as_deref(),
                    &input.plan,
                    deadline,
                    &resources.workspace_volume,
                    &resources.cache_volume,
                    "fetch",
                    "request-fetch.json",
                    false,
                    None,
                )
                .await;
                if let Some(mut egress) = egress.take() {
                    egress.cleanup().await;
                }
                let output = output?;
                append_logs(
                    &mut logs,
                    &mut logs_truncated,
                    &output.stdout,
                    &output.stderr,
                );
                // The fetch container must release the shared name before the
                // build container starts. The build container is kept until
                // after the broker's authoritative mount inspection.
                let _ = app
                    .podman_output(["rm", "--force", "--time=0", &resources.container])
                    .await;
            }
            let output = run_environment_container(
                &app,
                &validated.image_id,
                &resources.container,
                "none",
                None,
                &input.plan,
                deadline,
                &resources.workspace_volume,
                &resources.cache_volume,
                "build",
                "request-build.json",
                false,
                None,
            )
            .await?;
            append_logs(
                &mut logs,
                &mut logs_truncated,
                &output.stdout,
                &output.stderr,
            );
            let mut receipt: factory_native::planning::environment::EnvironmentBuildReceipt =
                read_environment_json(
                    &app,
                    &validated.image_id,
                    &resources.cache_volume,
                    "result.json",
                    "ENVIRONMENT_BUILD_FAILED",
                )
                .await?;
            if receipt.status
                != factory_native::planning::environment::EnvironmentBuilderStatus::Succeeded
            {
                let blocker = receipt.blockers.first();
                return Err(EnvironmentBrokerFailure::new(
                    blocker
                        .map(|blocker| blocker.code.as_str())
                        .unwrap_or("ENVIRONMENT_BUILD_FAILED"),
                    blocker
                        .map(|blocker| blocker.message.clone())
                        .unwrap_or_else(|| "the environment builder did not succeed".into()),
                ));
            }
            // The in-container observation is not provenance: the untrusted
            // build inherits CAP_SYS_ADMIN. Replace `noHostMount` only after
            // Podman's own inspect confirms the exact named volumes and the
            // runtime files belonging to this container id.
            verify_environment_container_mounts(
                &app,
                &resources.container,
                &resources.workspace_volume,
                &resources.cache_volume,
            )
            .await?;
            receipt.sandbox_attestation.no_host_mount = true;
            if let Ok(build_log) = read_environment_output(
                &app,
                &validated.image_id,
                &resources.cache_volume,
                "build.log",
                ENVIRONMENT_MAX_LOG_BYTES,
            )
            .await
            {
                append_logs(&mut logs, &mut logs_truncated, &build_log, &[]);
            }
            Ok((
                factory_native::runtime_broker::EnvironmentBuildPhase::Build,
                None,
                Some(receipt),
                None,
                final_logs(logs),
                logs_truncated,
            ))
        }
        EnvironmentBrokerOperation::InstallTool => {
            let output = run_environment_container(
                &app,
                &validated.image_id,
                &resources.container,
                "none",
                None,
                &input.plan,
                deadline,
                &resources.workspace_volume,
                &resources.cache_volume,
                "install",
                "request-install.json",
                false,
                None,
            )
            .await?;
            append_logs(
                &mut logs,
                &mut logs_truncated,
                &output.stdout,
                &output.stderr,
            );
            let mut tool: factory_native::planning::environment_revision::InstalledEnvironmentTool =
                read_environment_json(
                    &app,
                    &validated.image_id,
                    &resources.cache_volume,
                    "install-result.json",
                    "ENVIRONMENT_BUILD_FAILED",
                )
                .await?;
            tool.validate()
                .map_err(|error| EnvironmentBrokerFailure::new(error.code_str(), error.message))?;
            let request = input.install_tool.as_ref().ok_or_else(|| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_PLAN_INVALID",
                    "an install-tool operation requires a tool request",
                )
            })?;
            if tool.name != request.package
                || tool.attr != request.attr()
                || tool.request_sha256 != request.request_sha256()
                || (!request.version.is_empty() && tool.version_constraint != request.version)
            {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_HASH_MISMATCH",
                    "the installed tool does not bind the requested package",
                ));
            }
            let spec = input.spec.as_ref().ok_or_else(|| {
                EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_SPEC_INVALID",
                    "an install-tool operation requires the frozen spec",
                )
            })?;
            factory_native::planning::environment_revision::validate_installed_tool_license(
                &tool,
                &spec.license_policy,
            )
            .map_err(|error| EnvironmentBrokerFailure::new(error.code, error.message))?;
            verify_environment_container_mounts(
                &app,
                &resources.container,
                &resources.workspace_volume,
                &resources.cache_volume,
            )
            .await?;
            tool.sandbox_attestation.no_host_mount = true;
            if let Ok(build_log) = read_environment_output(
                &app,
                &validated.image_id,
                &resources.cache_volume,
                "install.log",
                ENVIRONMENT_MAX_LOG_BYTES,
            )
            .await
            {
                append_logs(&mut logs, &mut logs_truncated, &build_log, &[]);
            }
            Ok((
                factory_native::runtime_broker::EnvironmentBuildPhase::InstallTool,
                None,
                None,
                Some(tool),
                final_logs(logs),
                logs_truncated,
            ))
        }
        EnvironmentBrokerOperation::IdentityFacts => Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_IDENTITY_FACTS_REFUSED",
            "an identity-facts operation never runs a builder phase",
        )),
    }
}

fn append_logs(target: &mut Vec<u8>, truncated: &mut bool, stdout: &[u8], stderr: &[u8]) {
    if !target.is_empty() {
        target.extend_from_slice(b"\n");
    }
    if !stdout.is_empty() {
        append_bounded(target, stdout, ENVIRONMENT_MAX_LOG_BYTES, truncated);
    }
    if !stderr.is_empty() {
        target.extend_from_slice(b"\n[stderr]\n");
        append_bounded(target, stderr, ENVIRONMENT_MAX_LOG_BYTES, truncated);
    }
}

fn append_bounded(target: &mut Vec<u8>, bytes: &[u8], limit: usize, truncated: &mut bool) {
    if target.len() >= limit {
        *truncated = true;
        return;
    }
    let remaining = limit - target.len();
    if bytes.len() > remaining {
        target.extend_from_slice(&bytes[..remaining]);
        *truncated = true;
    } else {
        target.extend_from_slice(bytes);
    }
}

fn final_logs(logs: Vec<u8>) -> String {
    String::from_utf8_lossy(&logs).into_owned()
}

fn environment_cache_inventory(bytes: &[u8], keep: &str) -> Result<Vec<String>, String> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    let entries: Vec<serde_json::Value> = serde_json::from_slice(bytes)
        .map_err(|error| format!("environment cache inventory is invalid JSON: {error}"))?;
    let mut caches = Vec::new();
    for entry in entries {
        let Some(name) = entry.get("Name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if !name.starts_with("factory-env-cache-") {
            continue;
        }
        let labels = entry.get("Labels");
        let managed = labels
            .and_then(|labels| labels.get("io.software-factory.managed"))
            .and_then(serde_json::Value::as_str)
            == Some("true");
        let owner = labels
            .and_then(|labels| labels.get(OWNER_LABEL))
            .and_then(serde_json::Value::as_str)
            == Some("environment");
        let cache = labels
            .and_then(|labels| labels.get(ENVIRONMENT_CACHE_LABEL))
            .and_then(serde_json::Value::as_str)
            == Some("true");
        if !managed || !owner || !cache {
            continue;
        }
        let created = entry
            .get("CreatedAt")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        caches.push((created, name.to_owned()));
    }
    caches.sort();
    let target_present = caches.iter().any(|(_, name)| name == keep);
    let projected = caches
        .len()
        .saturating_add(if target_present { 0 } else { 1 });
    let remove = projected.saturating_sub(MAX_ENVIRONMENT_CACHE_VOLUMES);
    Ok(caches
        .into_iter()
        .filter(|(_, name)| name != keep)
        .map(|(_, name)| name)
        .take(remove)
        .collect())
}

async fn bound_environment_caches(
    app: &Arc<App>,
    keep: &str,
) -> Result<(), EnvironmentBrokerFailure> {
    let bytes = app
        .run_bounded(
            [
                "volume",
                "ls",
                "--filter",
                "label=io.software-factory.owner=environment",
                "--format",
                "json",
            ],
            "environment cache inventory",
            MAX_RESOURCE_INVENTORY_BYTES,
        )
        .await
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_BUILDER_UNAVAILABLE", error))?;
    let evictions = environment_cache_inventory(&bytes, keep)
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_BUILDER_UNAVAILABLE", error))?;
    for volume in evictions {
        if app.active.is_active(&volume) {
            continue;
        }
        let lock = app.resource_lock(&volume);
        let _guard = lock.lock().await;
        let output = app
            .podman_output(["volume", "rm", "--force", volume.as_str()])
            .await;
        let removed = output.as_ref().is_ok_and(|output| output.status.success());
        let absent = matches!(app.volume_present(&volume).await, Ok(false));
        if !removed || !absent {
            if let Err(error) = app.environment_cache_quarantine.block(&volume) {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    format!(
                        "environment cache eviction could not remove {volume} and the quarantine ledger failed: {error}"
                    ),
                ));
            }
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                format!(
                    "environment cache eviction could not confirm removal of {volume}; the volume is quarantined"
                ),
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvironmentStoreProbe {
    Seeded,
    Unseeded,
}

/// Decide whether the persistent Nix store volume needs its one-time seed.
/// Only a completed `test -f` probe that exits 1 proves the marker is absent;
/// a timeout or engine/start failure must never trigger a destructive reseed
/// of an already seeded volume (which would overwrite its Nix validity DB).
async fn probe_environment_store(
    app: &Arc<App>,
    image_id: &str,
    mount: &str,
) -> Result<EnvironmentStoreProbe, EnvironmentBrokerFailure> {
    const PROBE_TIMEOUT: Duration = Duration::from_secs(180);
    let args = [
        "run",
        "--rm",
        "--network=none",
        "--read-only",
        "--pull=never",
        "--user=0:0",
        "--cap-drop=all",
        "--security-opt=no-new-privileges",
        "--entrypoint=/bin/sh",
        mount,
        image_id,
        "-c",
        "test -f /target/.factory-seeded",
    ];
    let output = tokio::time::timeout(PROBE_TIMEOUT, app.podman_command(args).output())
        .await
        .map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "environment store probe timed out; refusing to overwrite a possibly seeded Nix store",
            )
        })?
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                format!("environment store probe failed: {error}"),
            )
        })?;
    match output.status.code() {
        Some(0) => Ok(EnvironmentStoreProbe::Seeded),
        Some(1) => Ok(EnvironmentStoreProbe::Unseeded),
        code => Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILDER_UNAVAILABLE",
            format!(
                "environment store probe exited {:?}: {}",
                code,
                stderr(&output)
            ),
        )),
    }
}

async fn ensure_environment_store(
    app: &Arc<App>,
    image_id: &str,
) -> Result<(), EnvironmentBrokerFailure> {
    let _guard = app.environment_store_init.lock().await;
    let volume = ENVIRONMENT_NIX_STORE_VOLUME;
    match app.volume_labels(volume).await {
        Ok(Some(labels)) => {
            let managed = labels
                .get("io.software-factory.managed")
                .map(String::as_str)
                == Some("true");
            let owner = labels.get(OWNER_LABEL).map(String::as_str) == Some("environment");
            let workspace = labels.get(WORKSPACE_LABEL).map(String::as_str) == Some("nix-store");
            if !(managed && owner && workspace) {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    "the environment Nix store volume is not owned by the environment broker",
                ));
            }
        }
        Ok(None) => {
            create_environment_volume(app, volume, "nix-store", false).await?;
        }
        Err(error) => {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                error,
            ));
        }
    }
    let mount = format!("--volume={volume}:/target:rw");
    match probe_environment_store(app, image_id, &mount).await? {
        EnvironmentStoreProbe::Seeded => return Ok(()),
        EnvironmentStoreProbe::Unseeded => {}
    }
    environment_store_command(
        app,
        &[
            "run",
            "--rm",
            "--network=none",
            "--read-only",
            "--pull=never",
            "--user=0:0",
            "--cap-drop=all",
            "--cap-add=DAC_OVERRIDE",
            "--cap-add=CHOWN",
            "--security-opt=no-new-privileges",
            "--env=PATH=/home/factory/.nix-profile/bin:/nix/var/nix/profiles/default/bin:/usr/bin:/bin",
            "--entrypoint=/bin/sh",
            mount.as_str(),
            image_id,
            "-c",
            "tar --no-same-owner --no-same-permissions -C /nix -cf - . | tar --overwrite --no-same-owner --no-same-permissions -C /target -xf - && chown -R 10001:10001 /target && touch /target/.factory-seeded",
        ],
        "environment store seed",
        Duration::from_secs(1_800),
    )
    .await
    .map_err(|error| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILDER_UNAVAILABLE",
            format!("the environment Nix store volume could not be seeded: {error}"),
        )
    })?;
    Ok(())
}

async fn environment_store_command(
    app: &Arc<App>,
    args: &[&str],
    operation: &str,
    timeout: Duration,
) -> Result<(), String> {
    let output = time::timeout(timeout, app.podman_command(args.iter().copied()).output())
        .await
        .map_err(|_| format!("{operation} timed out"))?
        .map_err(|error| format!("{operation} failed: {error}"))?;
    if !output.status.success() {
        return Err(format!("{operation} failed: {}", stderr(&output)));
    }
    Ok(())
}

async fn create_environment_volume(
    app: &Arc<App>,
    volume: &str,
    workspace_label: &str,
    reuse: bool,
) -> Result<(), EnvironmentBrokerFailure> {
    if reuse {
        if app.environment_cache_quarantine.reuse_denied() {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "the environment cache quarantine ledger is unavailable; all cache reuse is denied until restart",
            ));
        }
        let mut blocked = app.environment_cache_quarantine.is_blocked(volume);
        let legacy_marker = environment_cache_is_quarantined(volume);
        match app.volume_present(legacy_marker.as_str()).await {
            Ok(true) => {
                blocked = true;
                if let Err(error) = app.environment_cache_quarantine.block(volume) {
                    tracing::error!(%volume, %error, "legacy quarantine ledger write failed");
                }
                let _ = app
                    .podman_output(["volume", "rm", "--force", legacy_marker.as_str()])
                    .await;
            }
            Ok(false) => {}
            Err(error) => {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    format!("the environment cache quarantine state is unreadable: {error}"),
                ));
            }
        }
        if blocked {
            match app.volume_present(volume).await {
                Ok(false) => {
                    // The over-budget cache is gone; clear the stale ledger
                    // entry so a fresh cache can be created for this spec.
                    app.environment_cache_quarantine.clear(volume);
                }
                Ok(true) => {
                    return Err(EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_BUILDER_UNAVAILABLE",
                        "the environment cache is quarantined after an unconfirmed resource-limit purge",
                    ));
                }
                Err(error) => {
                    return Err(EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_BUILDER_UNAVAILABLE",
                        format!("the environment cache quarantine state is unreadable: {error}"),
                    ));
                }
            }
        }
        if app.environment_cache_quarantine.reuse_denied() {
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILDER_UNAVAILABLE",
                "the environment cache quarantine ledger is unavailable; all cache reuse is denied until restart",
            ));
        }
        match app.volume_labels(volume).await {
            Ok(Some(labels)) => {
                let managed = labels
                    .get("io.software-factory.managed")
                    .map(String::as_str)
                    == Some("true");
                let owner = labels.get(OWNER_LABEL).map(String::as_str) == Some("environment");
                let workspace =
                    labels.get(WORKSPACE_LABEL).map(String::as_str) == Some(workspace_label);
                if managed && owner && workspace {
                    return Ok(());
                }
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    "the environment cache volume is not owned by the environment broker",
                ));
            }
            Ok(None) => {}
            Err(error) => {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    error,
                ));
            }
        }
    }
    let owner = format!("{OWNER_LABEL}=environment");
    let workspace = format!("{WORKSPACE_LABEL}={workspace_label}");
    let mut args = vec![
        "volume".to_owned(),
        "create".to_owned(),
        "--label".to_owned(),
        MANAGED_LABEL.to_owned(),
        "--label".to_owned(),
        owner,
        "--label".to_owned(),
        workspace,
    ];
    if reuse {
        args.push("--label".to_owned());
        args.push(format!("{ENVIRONMENT_CACHE_LABEL}=true"));
    }
    args.push(volume.to_owned());
    let output = app
        .podman_output(args.iter().map(String::as_str))
        .await
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_BUILD_FAILED", error))?;
    if !output.status.success() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            format!("environment volume creation failed: {}", stderr(&output)),
        ));
    }
    Ok(())
}

async fn import_environment_volume(
    app: &Arc<App>,
    volume: &str,
    archive: Vec<u8>,
) -> Result<(), EnvironmentBrokerFailure> {
    let mut child = app
        .podman_command(["volume", "import", volume, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment volume import could not start: {error}"),
            )
        })?;
    let Some(mut stdin) = child.stdin.take() else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            "environment volume import stdin is unavailable",
        ));
    };
    let writer = tokio::spawn(async move {
        stdin.write_all(&archive).await?;
        stdin.shutdown().await
    });
    let output = time::timeout(Duration::from_secs(120), child.wait_with_output())
        .await
        .map_err(|_| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                "environment volume import timed out",
            )
        })?
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment volume import failed: {error}"),
            )
        })?;
    if let Err(error) = writer.await.unwrap_or_else(|error| {
        Err(std::io::Error::other(format!(
            "environment volume import writer: {error}"
        )))
    }) {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            format!("environment volume import writer failed: {error}"),
        ));
    }
    if !output.status.success() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            format!("environment volume import failed: {}", stderr(&output)),
        ));
    }
    Ok(())
}

// The environment runner needs the image, identity, network, proxy, frozen
// plan, deadline and both broker-managed volumes. Each value is independently
// validated; grouping them would add no safety boundary.
#[allow(clippy::too_many_arguments)]
/// Authoritative mount provenance for a builder container.
///
/// The builder's in-container `/proc/self/mountinfo` observation can be
/// spoofed by a child with `CAP_SYS_ADMIN` (the untrusted Nix build inherits
/// it). The broker created the container and therefore asks Podman for the
/// engine's own mount record: every bind must be one of the three expected
/// named volumes with the exact name and read/write mode, and the runtime
/// host files must belong to this exact container id. Only then does the
/// broker replace the builder's `noHostMount` observation with its
/// authoritative attestation.
fn inspect_mounts_are_broker_managed(
    value: &Value,
    workspace_volume: &str,
    cache_volume: &str,
) -> Result<(), String> {
    let object = value
        .as_array()
        .and_then(|entries| entries.first())
        .ok_or_else(|| "the builder container inspect returned no object".to_owned())?;
    let id = object
        .get("Id")
        .and_then(Value::as_str)
        .filter(|id| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| "the builder container inspect has no exact container id".to_owned())?;
    let expected = [
        ("/inputs/workspace", workspace_volume, false),
        ("/cache", cache_volume, true),
        ("/nix", ENVIRONMENT_NIX_STORE_VOLUME, true),
    ];
    let mounts = object
        .get("Mounts")
        .and_then(Value::as_array)
        .ok_or_else(|| "the builder container inspect has no mount list".to_owned())?;
    let mut seen = std::collections::BTreeSet::new();
    for mount in mounts {
        let destination = mount
            .get("Destination")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some((_, expected_name, expected_rw)) = expected
            .iter()
            .find(|(expected_destination, _, _)| *expected_destination == destination)
        else {
            return Err(format!(
                "the builder container has an unexpected mount at {destination}"
            ));
        };
        if mount.get("Type").and_then(Value::as_str) != Some("volume")
            || mount.get("Name").and_then(Value::as_str) != Some(*expected_name)
            || mount.get("RW").and_then(Value::as_bool) != Some(*expected_rw)
        {
            return Err(format!(
                "the builder mount at {destination} is not the expected named volume"
            ));
        }
        seen.insert(destination);
    }
    if seen.len() != expected.len() {
        return Err("the builder container is missing an expected named volume".to_owned());
    }
    for (field, file) in [("HostsPath", "hosts"), ("HostnamePath", "hostname")] {
        let path = object
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !runtime_file_path_matches(path, id, file) {
            return Err(format!(
                "the builder container {field} is not this container's runtime file"
            ));
        }
    }
    let network_mode = object
        .get("HostConfig")
        .and_then(|config| config.get("NetworkMode"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if network_mode != "none" {
        return Err("the builder build container is not offline".to_owned());
    }
    let resolv = object
        .get("ResolvConfPath")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // A `--network=none` container has no resolv.conf mount. If the engine
    // reports one, it must be this exact container's runtime file.
    if !resolv.is_empty() && !runtime_file_path_matches(resolv, id, "resolv.conf") {
        return Err(
            "the builder container ResolvConfPath is not this container's runtime file".to_owned(),
        );
    }
    Ok(())
}

fn runtime_file_path_matches(path: &str, id: &str, file: &str) -> bool {
    path.ends_with(&format!("/vfs-containers/{id}/userdata/{file}"))
        || path.ends_with(&format!("/overlay-containers/{id}/userdata/{file}"))
}

async fn verify_environment_container_mounts(
    app: &Arc<App>,
    container: &str,
    workspace_volume: &str,
    cache_volume: &str,
) -> Result<(), EnvironmentBrokerFailure> {
    let output = app
        .podman_output(["inspect", "--format", "json", container])
        .await
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_SANDBOX_DENIED",
                format!("the broker could not inspect the builder container: {error}"),
            )
        })?;
    if !output.status.success() {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SANDBOX_DENIED",
            format!(
                "the broker could not inspect the builder container: {}",
                stderr(&output)
            ),
        ));
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_SANDBOX_DENIED",
            format!("the builder container inspect is not JSON: {error}"),
        )
    })?;
    inspect_mounts_are_broker_managed(&value, workspace_volume, cache_volume)
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_SANDBOX_DENIED", error))
}

// The broker-owned container spec is intentionally explicit; every call site
// is audited and no caller supplies arbitrary Podman flags.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
async fn run_environment_container(
    app: &Arc<App>,
    image_id: &str,
    container: &str,
    network: &str,
    proxy: Option<&str>,
    plan: &factory_native::planning::environment::EnvironmentPlan,
    deadline: Option<Instant>,
    workspace_volume: &str,
    cache_volume: &str,
    phase: &str,
    request_file: &str,
    allow_failure_exit: bool,
    check_token: Option<&str>,
) -> Result<ChildOutput, EnvironmentBrokerFailure> {
    // `deadline` is used only by callers that own an explicit bounded
    // sub-operation (for example a check or a focused test). The environment
    // resolve/build path passes None: its builder child performs many
    // per-operation bounded Nix calls and must not inherit an aggregate cap.
    let remaining = match deadline {
        Some(deadline) => Some(
            deadline
                .checked_duration_since(Instant::now())
                .filter(|duration| !duration.is_zero())
                .ok_or_else(|| {
                    EnvironmentBrokerFailure::new(
                        "ENVIRONMENT_BUILD_TIMEOUT",
                        "the environment operation exceeded its wall-clock bound",
                    )
                })?,
        ),
        None => None,
    };
    let cpus = plan.resources.cpu.to_string();
    let memory = format!("{}m", plan.resources.memory_mib);
    let pids = plan.resources.pids.to_string();
    let mut args: Vec<String> = vec![
        "run".into(),
        format!("--name={container}"),
        format!("--label={MANAGED_LABEL}"),
        format!("--label={OWNER_LABEL}=environment"),
        "--pull=never".into(),
        format!("--network={network}"),
        "--read-only".into(),
        "--tmpfs=/tmp:rw,noexec,nosuid,size=256m".into(),
        "--tmpfs=/run:rw,noexec,nosuid,size=32m".into(),
        "--tmpfs=/home/factory/.cache:rw,noexec,nosuid,size=256m".into(),
        "--tmpfs=/home/factory/.local:rw,noexec,nosuid,size=128m".into(),
        "--cap-drop=all".into(),
        "--cap-add=SYS_ADMIN".into(),
        "--cap-add=SYS_CHROOT".into(),
        "--security-opt=no-new-privileges".into(),
        "--security-opt=unmask=ALL".into(),
        "--user=10001:10001".into(),
        format!("--cpus={cpus}"),
        format!("--memory={memory}"),
        format!("--pids-limit={pids}"),
        "--workdir=/cache".into(),
        "--env=HOME=/home/factory".into(),
        "--env=TMPDIR=/tmp".into(),
        "--env=FACTORY_ENVIRONMENT_BUILDER_SHARED_STORE=1".into(),
        format!(
            "--env=FACTORY_ENVIRONMENT_BUILDER_DISK_MIB={}",
            plan.resources.disk_mib
        ),
        format!("--volume={workspace_volume}:/inputs/workspace:ro"),
        format!("--volume={cache_volume}:/cache:rw"),
        format!("--volume={ENVIRONMENT_NIX_STORE_VOLUME}:/nix:rw"),
    ];
    if let Some(proxy) = proxy {
        args.extend([
            format!("--env=HTTP_PROXY={proxy}"),
            format!("--env=HTTPS_PROXY={proxy}"),
            format!("--env=ALL_PROXY={proxy}"),
            format!("--env=http_proxy={proxy}"),
            format!("--env=https_proxy={proxy}"),
            format!("--env=all_proxy={proxy}"),
            "--env=NO_PROXY=127.0.0.1,localhost".into(),
            format!("--env=FACTORY_ENVIRONMENT_BUILDER_FETCH_PROXY={proxy}"),
        ]);
    }
    args.extend([
        image_id.to_owned(),
        phase.to_owned(),
        "--request".to_owned(),
        format!("/cache/{request_file}"),
        "--workspace".to_owned(),
        "/inputs/workspace".to_owned(),
        "--output".to_owned(),
        "/cache".to_owned(),
    ]);
    let mut command = app.podman_command(args.iter().map(String::as_str));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // If the detached operation task is dropped (broker shutdown), do not
    // leave the Podman client process alive. Container/volume reconciliation is
    // completed by the existing cleanup guard and startup epoch sweep.
    command.kill_on_drop(true);
    // The cancel endpoint uses the same volume lock. Hold it across the
    // tombstone check and container creation so cancellation cannot observe
    // "no container" while the check is about to spawn.
    let start_lock = app.resource_lock(workspace_volume);
    let start_guard = match check_token {
        Some(token) => {
            let guard = start_lock.lock().await;
            if app
                .check_cancellations
                .is_cancelled(token, workspace_volume)
                || !app.active.is_active(workspace_volume)
            {
                return Err(EnvironmentBrokerFailure::new(
                    "ENVIRONMENT_CHECK_CANCELLED",
                    "the environment check was cancelled before container creation",
                ));
            }
            Some(guard)
        }
        None => None,
    };
    let mut child = command.spawn().map_err(|error| {
        EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            format!("environment builder could not start: {error}"),
        )
    })?;
    drop(start_guard);
    let Some(stdout) = child.stdout.take() else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            "environment builder stdout is unavailable",
        ));
    };
    let Some(stderr) = child.stderr.take() else {
        return Err(EnvironmentBrokerFailure::new(
            "ENVIRONMENT_BUILD_FAILED",
            "environment builder stderr is unavailable",
        ));
    };
    let stdout_task = tokio::spawn(read_bounded(stdout, MAX_STREAM_BYTES));
    let stderr_task = tokio::spawn(read_bounded(stderr, MAX_STREAM_BYTES));
    let wait_result = match remaining {
        Some(remaining) => time::timeout(remaining, child.wait()).await,
        None => Ok(child.wait().await),
    };
    let status = match wait_result {
        Ok(Ok(status)) => status,
        Ok(Err(error)) => {
            stdout_task.abort();
            stderr_task.abort();
            let _ = app
                .podman_output(["rm", "--force", "--time=0", container])
                .await;
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment builder wait failed: {error}"),
            ));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = app
                .podman_output(["rm", "--force", "--time=0", container])
                .await;
            stdout_task.abort();
            stderr_task.abort();
            return Err(EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_TIMEOUT",
                format!("the environment {phase} phase exceeded its wall-clock bound"),
            ));
        }
    };
    // The caller owns the container lifetime. The build path keeps it alive
    // for the broker's authoritative Podman mount inspection; every path is
    // removed by the operation cleanup guard (or the startup epoch sweep).
    let (stdout, stdout_truncated) = stdout_task
        .await
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment builder stdout reader: {error}"),
            )
        })?
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment builder stdout reader: {error}"),
            )
        })?;
    let (stderr, stderr_truncated) = stderr_task
        .await
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment builder stderr reader: {error}"),
            )
        })?
        .map_err(|error| {
            EnvironmentBrokerFailure::new(
                "ENVIRONMENT_BUILD_FAILED",
                format!("environment builder stderr reader: {error}"),
            )
        })?;
    if !status.success() && !allow_failure_exit {
        let parsed =
            failure_from_builder_output(&stdout).or_else(|| failure_from_builder_output(&stderr));
        let (code, mut message) = match parsed {
            Some(value) => value,
            None => (
                "ENVIRONMENT_BUILD_FAILED".to_owned(),
                format!(
                    "the environment {phase} phase failed; stdout: {}; stderr: {}",
                    String::from_utf8_lossy(&stdout),
                    String::from_utf8_lossy(&stderr)
                ),
            ),
        };
        for log_name in ["build.log", "resolve.log", "check.log", "install.log"] {
            if let Ok(log) =
                read_environment_output(app, image_id, cache_volume, log_name, 64 * 1024).await
            {
                let log = String::from_utf8_lossy(&log);
                if !log.trim().is_empty() {
                    message.push('\n');
                    message.push_str(&log);
                    break;
                }
            }
        }
        // Capture the structured closure inventory through the existing
        // pre-cleanup cache-volume channel. The runtime log retains the full
        // bounded JSON for durable e2e diagnostics; the typed blocker retains
        // its header/IDs. The cache volume itself is disposable.
        match read_environment_output(
            app,
            image_id,
            cache_volume,
            "closure-license-inventory.json",
            64 * 1024,
        )
        .await
        {
            Ok(inventory) => {
                let inventory = String::from_utf8_lossy(&inventory);
                if !inventory.trim().is_empty() {
                    tracing::warn!(
                        phase = %phase,
                        code = %code,
                        closure_license_inventory = %inventory,
                        "closure licence inventory captured before environment cleanup"
                    );
                    message.push_str("\nclosure-license-inventory: ");
                    message.push_str(inventory.trim());
                }
            }
            Err(_) => {
                tracing::warn!(
                    phase = %phase,
                    code = %code,
                    "closure licence inventory is unavailable before environment cleanup"
                );
            }
        }
        let message: String = message.chars().take(8_000).collect();
        return Err(EnvironmentBrokerFailure::new(&code, message));
    }
    Ok(ChildOutput {
        exit_code: status.code(),
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

fn failure_from_builder_output(bytes: &[u8]) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let mut candidates = vec![text.as_ref()];
    if let Some(index) = text.find('{') {
        candidates.push(&text[index..]);
    }
    for candidate in candidates {
        let Ok(value) = serde_json::from_str::<Value>(candidate.trim()) else {
            continue;
        };
        if let Some(blocker) = value.get("blocker") {
            let code = blocker.get("code").and_then(Value::as_str)?;
            let message = blocker
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("the environment builder failed");
            return Some((code.to_owned(), message.to_owned()));
        }
        if let (Some(code), Some(message)) = (
            value.get("code").and_then(Value::as_str),
            value.get("error").and_then(Value::as_str),
        ) {
            return Some((code.to_owned(), message.to_owned()));
        }
    }
    None
}

async fn run_environment_cat(
    app: &Arc<App>,
    image_id: &str,
    cache_volume: &str,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, EnvironmentBrokerFailure> {
    let mount = format!("--volume={cache_volume}:/cache:ro");
    let path = format!("/cache/{name}");
    let args = vec![
        "run",
        "--rm",
        "--network=none",
        "--read-only",
        "--pull=never",
        "--user=10001:10001",
        "--entrypoint=/home/factory/.nix-profile/bin/cat",
        mount.as_str(),
        image_id,
        path.as_str(),
    ];
    app.run_bounded(args, "environment output read", limit)
        .await
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_BUILD_FAILED", error))
}

async fn remove_environment_cache_file(
    app: &Arc<App>,
    image_id: &str,
    cache_volume: &str,
    name: &str,
) -> Result<(), EnvironmentBrokerFailure> {
    let mount = format!("--volume={cache_volume}:/cache:rw");
    let path = format!("/cache/{name}");
    let args = vec![
        "run",
        "--rm",
        "--network=none",
        "--read-only",
        "--pull=never",
        "--user=10001:10001",
        "--cap-drop=all",
        "--security-opt=no-new-privileges",
        "--entrypoint=/home/factory/.nix-profile/bin/rm",
        mount.as_str(),
        image_id,
        "-f",
        path.as_str(),
    ];
    app.run_bounded(args, "environment fetch recovery request cleanup", 4_096)
        .await
        .map(|_| ())
        .map_err(|error| EnvironmentBrokerFailure::new("ENVIRONMENT_BUILD_FAILED", error))
}

async fn read_environment_output(
    app: &Arc<App>,
    image_id: &str,
    cache_volume: &str,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, EnvironmentBrokerFailure> {
    run_environment_cat(app, image_id, cache_volume, name, limit).await
}

async fn read_environment_json<T: serde::de::DeserializeOwned>(
    app: &Arc<App>,
    image_id: &str,
    cache_volume: &str,
    name: &str,
    missing_code: &str,
) -> Result<T, EnvironmentBrokerFailure> {
    let bytes = run_environment_cat(app, image_id, cache_volume, name, ENVIRONMENT_MAX_LOG_BYTES)
        .await
        .map_err(|_| {
            EnvironmentBrokerFailure::new(
                missing_code,
                format!("the environment builder produced no {name}"),
            )
        })?;
    serde_json::from_slice(&bytes).map_err(|_| {
        EnvironmentBrokerFailure::new(
            missing_code,
            format!("the environment builder {name} is not valid JSON"),
        )
    })
}

fn bad_request(message: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error": message}))).into_response()
}

fn forbidden(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({"error": message}))).into_response()
}

fn conflict(message: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({"error": message}))).into_response()
}

fn mutation_error(error: MutationError) -> Response {
    match error {
        MutationError::Conflict(message) => conflict(message),
        MutationError::Failed(message) => operation_error(message),
    }
}

fn operation_error(message: impl Into<String>) -> Response {
    let message = message.into();
    let message: String = message.chars().take(1024).collect();
    (StatusCode::BAD_GATEWAY, Json(json!({"error": message}))).into_response()
}

async fn read_bounded<R>(mut reader: R, limit: usize) -> std::io::Result<(Vec<u8>, bool)>
where
    R: AsyncRead + Unpin,
{
    let mut captured = Vec::new();
    let mut truncated = false;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read == 0 {
            break;
        }
        if captured.len() < limit {
            let remaining = limit - captured.len();
            captured.extend_from_slice(&chunk[..read.min(remaining)]);
            if read > remaining {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((captured, truncated))
}

/// Read at most `limit` bytes. Returning as soon as the next chunk would cross
/// the limit lets the caller terminate the child instead of buffering an
/// unbounded stream.
async fn read_capped<R>(mut reader: R, limit: usize) -> std::io::Result<(Vec<u8>, bool)>
where
    R: AsyncRead + Unpin,
{
    let mut captured = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read == 0 {
            return Ok((captured, false));
        }
        if captured.len().saturating_add(read) > limit {
            return Ok((captured, true));
        }
        captured.extend_from_slice(&chunk[..read]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use factory_native::planning::environment::{
        DEFAULT_PLATFORM, ENVIRONMENT_POLICY_REVISION, EnvironmentBuildReceipt,
        EnvironmentBuilderDescriptor, EnvironmentBuilderStatus, EnvironmentFile,
        EnvironmentFileOrigin, EnvironmentNixPolicy, EnvironmentPlan, EnvironmentPlanSource,
        EnvironmentPlanStatus, EnvironmentSpec, EnvironmentSpecStatus, ExistingEnvironmentKind,
        LicenseInventory, NetworkPolicy, ProjectConventions, ResourceLimits, SandboxAttestation,
        SandboxPolicy,
    };
    use factory_native::podman_adapter::{EngineFuture, PodmanDiscoveryError};
    use factory_native::runtime_broker::{EnvironmentCheckSpec, bounded_check_diagnostic};
    use tower::ServiceExt;

    #[test]
    fn runtime_provider_kind_accepts_only_implemented_adapters_and_fixture() {
        for supported in ["", "fixture", "openai-chat-completions", "codex-app-server"] {
            assert!(provider_kind_supported(supported), "{supported}");
        }
        for unsupported in ["opencode", "codex", "opencode-go", "acme-local"] {
            assert!(!provider_kind_supported(unsupported), "{unsupported}");
        }
    }

    #[test]
    fn rootful_outer_user_namespace_is_rejected() {
        assert!(has_host_root_mapping("         0          0 4294967295\n"));
        assert!(has_host_root_mapping("         0          0          1\n"));
        assert!(has_host_root_mapping("garbage\n"));
        assert!(has_host_root_mapping(""));
        assert!(!has_host_root_mapping(
            "         0       1000          1\n         1     100000      65536\n"
        ));
    }

    #[test]
    fn libpod_info_rootless_shape_is_enforced() {
        assert!(engine_is_rootful_inside_rootless_outer(&json!({
            "host": { "security": { "rootless": false } }
        })));
        assert!(!engine_is_rootful_inside_rootless_outer(&json!({
            "host": { "security": { "rootless": true } }
        })));
        // The Docker-compatible top-level field is not accepted as proof.
        assert!(!engine_is_rootful_inside_rootless_outer(&json!({
            "Rootless": false
        })));
        assert!(!engine_is_rootful_inside_rootless_outer(&json!({})));
    }

    #[test]
    fn environment_cache_inventory_bounds_entries_and_keeps_the_active_spec() {
        let entries = (0..10)
            .map(|index| {
                format!(
                    r#"{{"Name":"factory-env-cache-{index:032x}","CreatedAt":"2026-11-11T00:00:{index:02}Z","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.environment-cache":"true"}}}}"#
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let inventory = format!("[{entries}]");
        let keep = format!("factory-env-cache-{:032x}", 0);
        let evictions = environment_cache_inventory(inventory.as_bytes(), &keep).unwrap();
        assert_eq!(evictions.len(), 2);
        assert!(!evictions.contains(&keep));

        let foreign = format!(
            r#"[{{"Name":"factory-env-cache-{:032x}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"verifier","io.software-factory.environment-cache":"true"}}}}]"#,
            99
        );
        assert!(
            environment_cache_inventory(foreign.as_bytes(), &keep)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn bundle_digest_matches_the_standard_sha256_encoding() {
        let path =
            std::env::temp_dir().join(format!("factory-env-bundle-known-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            bundle_digest(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn bundle_sidecar_eventual_consistency_is_checked_after_each_attempt() {
        let path = std::env::temp_dir().join(format!(
            "factory-env-bundle-consistency-{}",
            uuid::Uuid::new_v4()
        ));
        let sidecar = path.with_extension("digest");
        std::fs::write(&path, b"old tar").unwrap();
        std::fs::write(
            &sidecar,
            format!("sha256:{}\n", bundle_digest(&path).unwrap()),
        )
        .unwrap();
        let old = normalize_digest(&std::fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(
            normalize_digest(&bundle_digest(&path).unwrap()).unwrap(),
            old
        );

        // The bundle service moves a new tar into place before the sidecar.
        std::fs::write(&path, b"new tar").unwrap();
        assert_ne!(
            normalize_digest(&bundle_digest(&path).unwrap()).unwrap(),
            old
        );
        std::fs::write(
            &sidecar,
            format!("sha256:{}\n", bundle_digest(&path).unwrap()),
        )
        .unwrap();
        let new = normalize_digest(&std::fs::read_to_string(&sidecar).unwrap()).unwrap();
        assert_eq!(
            normalize_digest(&bundle_digest(&path).unwrap()).unwrap(),
            new
        );
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(sidecar);
    }

    #[test]
    fn tampered_bundle_tar_does_not_match_its_sidecar_digest() {
        let path =
            std::env::temp_dir().join(format!("factory-env-bundle-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"trusted bundle bytes").unwrap();
        let expected = normalize_digest(&bundle_digest(&path).unwrap()).unwrap();
        std::fs::write(&path, b"tampered bundle bytes").unwrap();
        let actual = normalize_digest(&bundle_digest(&path).unwrap()).unwrap();
        assert_ne!(expected, actual);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn bundle_digest_normalization_accepts_prefix_and_whitespace_once() {
        let hex = "a".repeat(64);
        assert_eq!(
            normalize_digest(&format!("sha256:{hex}")).unwrap(),
            format!("sha256:{hex}")
        );
        assert_eq!(
            normalize_digest(&format!("{hex}\n")).unwrap(),
            format!("sha256:{hex}")
        );
        assert_eq!(
            normalize_digest(&format!("sha256:{}\r\n", hex.to_uppercase())).unwrap(),
            format!("sha256:{hex}")
        );
        assert!(normalize_digest("sha256:short").is_err());
        assert!(normalize_digest(&format!("sha256:sha256:{hex}")).is_err());
    }

    #[test]
    fn identities_are_strict() {
        assert!(is_valid_volume_name(
            "factory-ws-123e4567-e89b-12d3-a456-426614174000"
        ));
        assert!(!is_valid_volume_name("factory-ws-../../etc"));
        assert!(is_valid_container_name(
            "factory-exec-123e4567-e89b-12d3-a456-426614174000"
        ));
        assert!(is_valid_container_name(
            "factory-provider-123e4567-e89b-12d3-a456-426614174000"
        ));
        assert!(!is_valid_container_name("factory-provider-123"));
        assert!(!is_valid_container_name("factory-deps-123"));
        assert!(valid_provider_session_subdir("provider-session-a"));
        assert!(!valid_provider_session_subdir("../escape"));
        assert!(valid_workspace_id("attempt-1"));
    }

    #[test]
    fn dependency_registry_allowlist_is_strict() {
        assert!(parse_registries("sparse+https://index.crates.io/".into()).is_ok());
        assert!(parse_registries("a,b".into()).is_ok());
        assert!(parse_registries("a,,b".into()).is_err());
        assert!(parse_registries("a b".into()).is_err());
    }

    #[test]
    fn existing_egress_network_must_remain_internal_and_managed() {
        let valid = json!({
            "name": "factory-deps-egress",
            "driver": "bridge",
            "internal": true,
            "subnets": [{"subnet": "10.90.0.0/24", "gateway": "10.90.0.1"}],
            "labels": {"io.software-factory.managed": "true"}
        });
        assert!(validate_egress_network_inspection(&valid, "10.90.0.1", "10.90.0.0/24").is_ok());

        let mut non_internal = valid.clone();
        non_internal["internal"] = json!(false);
        let error = validate_egress_network_inspection(&non_internal, "10.90.0.1", "10.90.0.0/24")
            .expect_err("non-internal network must be rejected");
        assert!(error.contains("internal network"), "{error}");

        let mut unmanaged = valid.clone();
        unmanaged["labels"] = json!({});
        let error = validate_egress_network_inspection(&unmanaged, "10.90.0.1", "10.90.0.0/24")
            .expect_err("unmanaged network must be rejected");
        assert!(error.contains("managed label"), "{error}");

        let mut wrong_subnet = valid;
        wrong_subnet["subnets"][0]["gateway"] = json!("10.90.0.2");
        assert!(
            validate_egress_network_inspection(&wrong_subnet, "10.90.0.1", "10.90.0.0/24").is_err()
        );
    }

    #[test]
    fn argv_and_environment_are_bounded() {
        assert!(validate_argv(&["true".into()]).is_ok());
        assert!(validate_argv(&[]).is_err());
        assert!(
            validate_argv(&["x".repeat(MAX_ARG_BYTES + 1)]).is_err(),
            "oversized argv item accepted"
        );
        assert!(validate_env(&[("HOME".into(), "/tmp".into())]).is_ok());
        assert!(validate_env(&[("LD_PRELOAD".into(), "/x".into())]).is_err());
    }

    #[test]
    fn image_allowlist_rejects_flags_and_empty_entries() {
        assert!(parse_images("docker.io/library/alpine:3.20".into()).is_ok());
        assert!(parse_images("--privileged".into()).is_err());
        assert!(parse_images("a,,b".into()).is_err());
        assert!(parse_images("a b".into()).is_err());
    }

    #[test]
    fn environment_builder_allowlist_is_strict() {
        let allowlist = parse_environment_builder_images(
            "localhost/software-factory-environment-builder:dev".into(),
        )
        .unwrap();
        assert!(allowlist.contains("localhost/software-factory-environment-builder:dev"));
        assert!(parse_environment_builder_images("".into()).is_err());
        assert!(parse_environment_builder_images("--privileged".into()).is_err());
        assert!(parse_environment_builder_images("a b".into()).is_err());
    }

    #[test]
    fn import_images_are_strict() {
        assert!(parse_import_images("factory-provider:dev=/bundles/provider.tar".into()).is_ok());
        assert!(parse_import_images("factory-provider:dev=relative.tar".into()).is_err());
        assert!(parse_import_images("no-equals".into()).is_err());
    }

    #[test]
    fn owner_tokens_are_distinct_and_authenticate_exactly() {
        let directory =
            std::env::temp_dir().join(format!("factory-owner-tokens-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        for (owner, file) in OWNER_TOKEN_FILES {
            std::fs::write(
                directory.join(file),
                format!("{}-owner-token-0123456789abcdef0123456789", owner.as_str()),
            )
            .unwrap();
        }
        let tokens = OwnerTokens::from_directory(&directory).unwrap();
        for (owner, file) in OWNER_TOKEN_FILES {
            let mut headers = HeaderMap::new();
            headers.insert(
                "authorization",
                format!(
                    "Bearer {}",
                    std::fs::read_to_string(directory.join(file)).unwrap()
                )
                .trim()
                .parse()
                .unwrap(),
            );
            assert_eq!(tokens.authenticate(&headers), Some(owner));
        }
        let mut wrong = HeaderMap::new();
        wrong.insert("authorization", "Bearer wrong".parse().unwrap());
        assert_eq!(tokens.authenticate(&wrong), None);
        assert_eq!(tokens.authenticate(&HeaderMap::new()), None);

        std::fs::write(
            directory.join("runtime-broker-verifier.token"),
            std::fs::read_to_string(directory.join("runtime-broker-supervisor.token")).unwrap(),
        )
        .unwrap();
        assert!(OwnerTokens::from_directory(&directory).is_err());

        std::fs::write(directory.join("runtime-broker-verifier.token"), "short").unwrap();
        assert!(OwnerTokens::from_directory(&directory).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn constant_time_compare_requires_exact_match() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret2"));
    }

    #[tokio::test]
    async fn read_capped_stops_at_the_limit() {
        let input = vec![b'x'; 32 * 1024];
        let (bytes, overflow) = read_capped(&input[..], 1024).await.unwrap();
        assert!(overflow);
        assert!(bytes.len() <= 1024);

        let exact = vec![b'y'; 1024];
        let (bytes, overflow) = read_capped(&exact[..], 1024).await.unwrap();
        assert!(!overflow);
        assert_eq!(bytes.len(), 1024);

        let (bytes, overflow) = read_capped(&b"small"[..], 1024).await.unwrap();
        assert!(!overflow);
        assert_eq!(bytes, b"small");
    }

    #[tokio::test]
    async fn resource_locks_keep_one_identity_per_name_at_saturation() {
        let locks = ResourceLocks::new();
        let first = locks.acquire_with_limit("factory-ws-a", RESOURCE_LOCK_ENTRIES);
        assert!(Arc::ptr_eq(
            &first,
            &locks.acquire_with_limit("factory-ws-a", RESOURCE_LOCK_ENTRIES)
        ));
        assert!(!Arc::ptr_eq(
            &first,
            &locks.acquire_with_limit("factory-ws-b", RESOURCE_LOCK_ENTRIES)
        ));

        let bounded = ResourceLocks::new();
        let a = bounded.acquire_with_limit("a", 2);
        let a_identity = Arc::clone(&a);
        let b = bounded.acquire_with_limit("b", 2);
        let c = bounded.acquire_with_limit("c", 2);
        assert!(Arc::ptr_eq(&c, &bounded.overflow));

        let overflow_guard = c.lock().await;
        drop(a);
        let c_again = bounded.acquire_with_limit("c", 2);
        assert!(
            Arc::ptr_eq(&c, &c_again),
            "overflowed name received a second lock identity"
        );
        assert!(
            c_again.try_lock().is_err(),
            "same name bypassed the held overflow lock"
        );
        assert!(!bounded.entries.lock().unwrap().contains_key("c"));

        let a_again = bounded.acquire_with_limit("a", 2);
        assert!(
            Arc::ptr_eq(&a_again, &a_identity),
            "idle exact entry was reclaimed and replaced"
        );
        drop(overflow_guard);
        assert!(c_again.try_lock().is_ok());
        drop((b, c, c_again, a_again));
    }

    static FAKE_PODMAN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Serialize fake-Podman tests. Parallel tests that fork while another test
    /// is writing an executable script can observe transient `ETXTBSY`; the
    /// guard is held for the whole test body by each caller.
    async fn fake_podman(script: &str) -> (PathBuf, tokio::sync::MutexGuard<'static, ()>) {
        let guard = FAKE_PODMAN_LOCK.lock().await;
        let path =
            std::env::temp_dir().join(format!("factory-fake-podman-{}", uuid::Uuid::new_v4()));
        let temporary = path.with_extension("tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }
        let mut file = options.open(&temporary).unwrap();
        std::io::Write::write_all(&mut file, script.as_bytes()).unwrap();
        file.sync_all().unwrap();
        drop(file);
        std::fs::rename(&temporary, &path).unwrap();
        (path, guard)
    }

    const TEST_SUPERVISOR_TOKEN: &str = "supervisor-token-0123456789abcdef0123456789";
    const TEST_VERIFIER_TOKEN: &str = "verifier-token-0123456789abcdef012345678901";
    const TEST_PROVIDER_TOKEN: &str = "provider-token-0123456789abcdef012345678901";
    const TEST_ENVIRONMENT_TOKEN: &str = "environment-token-0123456789abcdef012345678";

    fn test_app(podman: PathBuf) -> Arc<App> {
        test_app_with_lock_limit(podman, RESOURCE_LOCK_ENTRIES)
    }

    /// Deterministic in-memory typed-engine double. It never shells out to
    /// the fake CLI: typed existence is modelled as API 200/404/500 responses.
    /// Tests seed presence explicitly, and CLI removal paths remain observable
    /// through their own fake scripts.
    #[derive(Clone)]
    enum FakeExistence {
        Absent,
        Present,
        Error,
        File(PathBuf),
    }

    #[derive(Default)]
    struct FakeEngineState {
        volumes: std::sync::Mutex<HashMap<String, FakeExistence>>,
        containers: std::sync::Mutex<HashMap<String, FakeExistence>>,
        images: std::sync::Mutex<HashMap<String, FakeExistence>>,
    }

    static FAKE_ENGINE_STATE: std::sync::LazyLock<FakeEngineState> =
        std::sync::LazyLock::new(FakeEngineState::default);

    fn fake_engine_state() -> &'static FakeEngineState {
        &FAKE_ENGINE_STATE
    }

    fn set_fake_existence(
        map: &std::sync::Mutex<HashMap<String, FakeExistence>>,
        name: &str,
        value: FakeExistence,
    ) {
        map.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(name.to_owned(), value);
    }

    fn expect_volume(name: &str, value: FakeExistence) {
        set_fake_existence(&fake_engine_state().volumes, name, value);
    }

    fn expect_container(name: &str, value: FakeExistence) {
        set_fake_existence(&fake_engine_state().containers, name, value);
    }

    fn expect_image(name: &str, value: FakeExistence) {
        set_fake_existence(&fake_engine_state().images, name, value);
    }

    fn fake_existence(
        map: &std::sync::Mutex<HashMap<String, FakeExistence>>,
        name: &str,
    ) -> Result<bool, PodmanDiscoveryError> {
        let value = map
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(name)
            .cloned()
            .unwrap_or(FakeExistence::Absent);
        match value {
            FakeExistence::Absent => Ok(false),
            FakeExistence::Present => Ok(true),
            FakeExistence::Error => Err(PodmanDiscoveryError::Api(
                "fake typed engine returned 500".into(),
            )),
            FakeExistence::File(path) => Ok(path.exists()),
        }
    }

    struct InMemoryEngine;

    impl EngineApi for InMemoryEngine {
        fn version(&self) -> EngineFuture<'_, Value> {
            Box::pin(async {
                let version = podman_adapter::api_version();
                Ok(json!({
                    "ApiVersion": format!("{}.{}", version.major_version, version.minor_version)
                }))
            })
        }

        fn info(&self) -> EngineFuture<'_, Value> {
            // Real `/libpod/info` shape used by the production client.
            Box::pin(async { Ok(json!({ "host": { "security": { "rootless": false } } })) })
        }

        fn volume_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool> {
            Box::pin(async move { fake_existence(&fake_engine_state().volumes, name) })
        }

        fn container_exists<'a>(&'a self, name: &'a str) -> EngineFuture<'a, bool> {
            Box::pin(async move { fake_existence(&fake_engine_state().containers, name) })
        }

        fn image_exists<'a>(&'a self, image: &'a str) -> EngineFuture<'a, bool> {
            Box::pin(async move { fake_existence(&fake_engine_state().images, image) })
        }
    }

    fn test_app_with_lock_limit(podman: PathBuf, lock_limit: usize) -> Arc<App> {
        let engine = Arc::new(InMemoryEngine);
        Arc::new(App {
            tokens: Arc::new(OwnerTokens {
                entries: vec![
                    (ResourceOwner::Supervisor, TEST_SUPERVISOR_TOKEN.into()),
                    (ResourceOwner::Verifier, TEST_VERIFIER_TOKEN.into()),
                    (ResourceOwner::Provider, TEST_PROVIDER_TOKEN.into()),
                    (ResourceOwner::Environment, TEST_ENVIRONMENT_TOKEN.into()),
                ],
            }),
            resource_locks: Arc::new(ResourceLocks::new()),
            lock_limit,
            active: Arc::new(ActiveExecutions::new()),
            check_cancellations: Arc::new(CheckCancellations::new()),
            podman,
            engine,
            images: Arc::new(BTreeSet::from(["test/image:1".to_owned()])),
            provider_images: Arc::new(BTreeSet::new()),
            provider_kind: String::new(),
            provider_session_root: std::env::temp_dir(),
            import_images: Vec::new(),
            environment_builder: Arc::new(RwLock::new(EnvironmentBuilderRuntime::unavailable(
                "test environment builder is not configured",
            ))),
            environment_egress_slots: Arc::new(tokio::sync::Mutex::new(BTreeSet::new())),
            environment_egress_test: Arc::new(std::sync::Mutex::new(
                TestEnvironmentEgressState::default(),
            )),
            environment_store_init: Arc::new(tokio::sync::Mutex::new(())),
            environment_cache_quarantine: Arc::new(EnvironmentCacheQuarantine::load(
                std::env::temp_dir().join(format!(
                    "factory-env-quarantine-ledger-{}.json",
                    uuid::Uuid::new_v4()
                )),
            )),
            dependency_acquisition: Arc::new(RwLock::new(DependencyAcquisitionState::disabled(
                DEPENDENCY_RUNTIME_UNAVAILABLE,
                "test configuration",
            ))),
        })
    }

    fn test_headers(owner: ResourceOwner) -> HeaderMap {
        let token = match owner {
            ResourceOwner::Supervisor => TEST_SUPERVISOR_TOKEN,
            ResourceOwner::Verifier => TEST_VERIFIER_TOKEN,
            ResourceOwner::Provider => TEST_PROVIDER_TOKEN,
            ResourceOwner::Environment => TEST_ENVIRONMENT_TOKEN,
        };
        let mut headers = HeaderMap::new();
        headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
        headers
    }

    async fn response_body(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test]
    async fn environment_owner_cannot_start_generic_execution_containers() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let (podman, _serial) = fake_podman("#!/bin/sh\nexit 1\n").await;
        let app = test_app(podman);
        let response = run_container(
            State(app),
            test_headers(ResourceOwner::Environment),
            Json(RunContainer {
                volume,
                container,
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn builder_image_reference_requires_the_exact_digest_label() {
        let image = "test/env-builder:1";
        let image_id = format!("sha256:{}", "b".repeat(64));
        let digest = format!("sha256:{}", "c".repeat(64));
        let rust_id = format!("sha256:{}", "d".repeat(64));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "image" ] && [ "$2" = "inspect" ]; then
  case "$5" in
    "{image}") printf '%s\t\t%s\n' "{image_id}" "{digest}" ;;
    "test/image:1") printf '%s\t%s\t\n' "{rust_id}" "sha256:{rust_tag}" ;;
    *) exit 1 ;;
  esac
  exit 0
fi
exit 1
"#,
            rust_tag = "a".repeat(64)
        );
        let (podman, _serial) = fake_podman(&script).await;
        let mut app = Arc::try_unwrap(test_app(podman)).ok().unwrap();
        app.images = Arc::new(BTreeSet::from([
            "test/image:1".to_owned(),
            image.to_owned(),
        ]));
        app.environment_builder = Arc::new(RwLock::new(EnvironmentBuilderRuntime::ready(
            image.to_owned(),
            digest.clone(),
            image_id.clone(),
            "x86_64-linux".into(),
            "nix-devenv-environment-v1".into(),
        )));
        let app = Arc::new(app);
        assert_eq!(
            resolve_run_image(&app, &format!("{image}@{digest}"))
                .await
                .unwrap(),
            image_id
        );
        assert!(
            resolve_run_image(&app, &format!("{image}@sha256:{}", "e".repeat(64)))
                .await
                .is_err()
        );
        assert!(
            resolve_run_image(&app, &format!("test/image:1@sha256:{}", "e".repeat(64)))
                .await
                .is_err()
        );
        assert_eq!(
            resolve_run_image(&app, "test/image:1").await.unwrap(),
            "test/image:1"
        );
    }

    #[tokio::test]
    async fn remove_volume_requires_the_authenticated_owner() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let marker =
            std::env::temp_dir().join(format!("factory-fake-rm-volume-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "exists" ]; then
  exit 0
fi
exit 1
"#,
            marker = marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let unauthenticated = remove_volume(
            State(Arc::clone(&app)),
            HeaderMap::new(),
            AxumPath(volume.clone()),
        )
        .await;
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);
        assert!(!marker.exists());

        let spoofed = remove_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Verifier),
            AxumPath(volume.clone()),
        )
        .await;
        let spoofed_status = spoofed.status();
        let spoofed_body = response_body(spoofed).await;
        assert_eq!(spoofed_status, StatusCode::CONFLICT, "body: {spoofed_body}");
        assert!(!marker.exists());

        let accepted = remove_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume),
        )
        .await;
        assert_eq!(accepted.status(), StatusCode::NO_CONTENT);
        assert!(marker.exists());
    }

    #[tokio::test]
    async fn import_export_execute_and_provider_start_require_the_authenticated_owner() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let marker =
            std::env::temp_dir().join(format!("factory-fake-owner-path-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"verifier"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "import" ]; then touch "{marker}"; exit 0; fi
if [ "$1" = "volume" ] && [ "$2" = "export" ]; then touch "{marker}"; exit 0; fi
if [ "$1" = "run" ]; then touch "{marker}"; exit 0; fi
exit 1
"#,
            marker = marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let import = import_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume.clone()),
            Bytes::from_static(b"archive"),
        )
        .await;
        assert_eq!(import.status(), StatusCode::CONFLICT);
        assert!(!marker.exists());

        let export = export_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume.clone()),
        )
        .await;
        assert_eq!(export.status(), StatusCode::CONFLICT);
        assert!(!marker.exists());

        let execute = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container,
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        )
        .await;
        assert_eq!(execute.status(), StatusCode::CONFLICT);
        assert!(!marker.exists());

        let provider = start_provider(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(StartProvider {
                container: format!("factory-provider-{}", uuid::Uuid::new_v4()),
                session_subdir: "provider-session-a".into(),
                timeout_secs: 30,
                env: Vec::new(),
            }),
        )
        .await;
        assert_eq!(provider.status(), StatusCode::FORBIDDEN);
        assert!(!marker.exists());
    }

    #[tokio::test]
    async fn managed_inventory_is_scoped_to_the_authenticated_owner() {
        let supervisor_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let verifier_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "ls" ]; then
  printf '%s\n' '[{{"Name":"{supervisor_volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}},{{"Name":"{verifier_volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"verifier"}}}}]'
  exit 0
fi
if [ "$1" = "ps" ]; then
  printf '%s\n' '[]'
  exit 0
fi
exit 1
"#
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let supervisor = app
            .managed_resources(ResourceOwner::Supervisor)
            .await
            .unwrap();
        assert_eq!(supervisor.volumes.len(), 1);
        assert_eq!(supervisor.volumes[0].name, supervisor_volume);
        let verifier = app
            .managed_resources(ResourceOwner::Verifier)
            .await
            .unwrap();
        assert_eq!(verifier.volumes.len(), 1);
        assert_eq!(verifier.volumes[0].name, verifier_volume);
    }

    #[tokio::test]
    async fn remove_volume_rejects_missing_owner_and_missing_resource() {
        let unlabelled = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let missing = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  if [ "$5" = "{missing}" ]; then
    exit 1
  fi
  printf '%s\n' '[{{"Name":"{unlabelled}","Labels":{{"io.software-factory.managed":"true"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "exists" ]; then
  exit 1
fi
exit 1
"#
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = remove_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(unlabelled),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);

        let response = remove_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(missing),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn forced_volume_removal_uses_the_cli_not_the_typed_api() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let log =
            std::env::temp_dir().join(format!("factory-cli-removal-log-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{log}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit 0
fi
exit 1
"#,
            log = log.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert!(
            app.remove_volume_locked(&volume, ResourceOwner::Supervisor)
                .await
                .is_ok()
        );
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            log.lines()
                .any(|line| line == format!("volume rm --force {volume}")),
            "forced removal must stay on the CLI: {log}"
        );
    }

    #[test]
    fn engine_api_exposes_no_forced_volume_removal() {
        let source = include_str!("../podman_adapter.rs");
        assert!(
            !source.contains("fn remove_volume"),
            "EngineApi must not expose typed volume removal"
        );
        assert!(
            !source.contains("remove_volume("),
            "the typed client must not call a volume removal endpoint"
        );
    }

    #[tokio::test]
    async fn typed_engine_existence_errors_fail_closed() {
        let (podman, _serial) = fake_podman("#!/bin/sh\nexit 1\n").await;
        let app = test_app(podman);
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let image = format!("test/image:{}", uuid::Uuid::new_v4());
        expect_volume(&volume, FakeExistence::Error);
        expect_container(&container, FakeExistence::Error);
        expect_image(&image, FakeExistence::Error);
        assert!(app.volume_present(&volume).await.is_err());
        assert!(app.container_present(&container).await.is_err());
        assert!(app.image_present(&image).await.is_err());
    }

    #[tokio::test]
    async fn create_volume_refuses_a_preexisting_foreign_volume() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let rm_marker =
            std::env::temp_dir().join(format!("factory-fake-create-rm-{}", uuid::Uuid::new_v4()));
        let create_marker =
            std::env::temp_dir().join(format!("factory-fake-create-new-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"verifier","io.software-factory.workspace":"other-workspace"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(!rm_marker.exists());
        assert!(!create_marker.exists());
    }

    #[tokio::test]
    async fn create_volume_reuses_a_matching_owned_workspace() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let rm_marker =
            std::env::temp_dir().join(format!("factory-fake-reuse-rm-{}", uuid::Uuid::new_v4()));
        let create_marker = std::env::temp_dir().join(format!(
            "factory-fake-reuse-create-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"workspace-a"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert!(rm_marker.exists());
        assert!(create_marker.exists());
    }

    #[tokio::test]
    async fn create_volume_adopts_a_matching_legacy_workspace_volume() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let rm_marker =
            std::env::temp_dir().join(format!("factory-fake-legacy-rm-{}", uuid::Uuid::new_v4()));
        let create_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-create-{}",
            uuid::Uuid::new_v4()
        ));
        let args_file =
            std::env::temp_dir().join(format!("factory-fake-legacy-args-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.workspace":"workspace-a"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  printf '%s\n' "$@" > "{args_file}"
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display(),
            args_file = args_file.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert!(rm_marker.exists());
        assert!(create_marker.exists());
        let args = std::fs::read_to_string(&args_file).unwrap();
        assert!(args.contains("io.software-factory.workspace=workspace-a"));
        assert!(args.contains("io.software-factory.owner=supervisor"));
        assert!(args.contains("io.software-factory.managed=true"));
        let _ = std::fs::remove_file(&rm_marker);
        let _ = std::fs::remove_file(&create_marker);
        let _ = std::fs::remove_file(&args_file);
    }

    #[tokio::test]
    async fn create_volume_preserves_a_legacy_volume_for_another_workspace() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-mismatch-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let create_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-mismatch-create-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.workspace":"workspace-b"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(!rm_marker.exists());
        assert!(!create_marker.exists());
    }

    #[tokio::test]
    async fn create_volume_rejects_an_active_legacy_volume() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-active-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let create_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-active-create-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert!(app.active.register(&volume, &container));
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(!rm_marker.exists());
        assert!(!create_marker.exists());
    }

    #[tokio::test]
    async fn create_volume_preserves_an_unlabelled_volume() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-fake-unlabelled-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let create_marker = std::env::temp_dir().join(format!(
            "factory-fake-unlabelled-create-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "{create_marker}"
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display(),
            create_marker = create_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = create_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume,
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(!rm_marker.exists());
        assert!(!create_marker.exists());
    }

    #[tokio::test]
    async fn remove_container_requires_the_expected_owner_label() {
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let marker = std::env::temp_dir().join(format!(
            "factory-fake-rm-container-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"provider"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  touch "{marker}"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 0
fi
exit 1
"#,
            marker = marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let rejected = remove_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(container.clone()),
        )
        .await;
        let rejected_status = rejected.status();
        let rejected_body = response_body(rejected).await;
        assert_eq!(
            rejected_status,
            StatusCode::CONFLICT,
            "body: {rejected_body}"
        );
        assert!(!marker.exists());

        let accepted = remove_container(
            State(app),
            test_headers(ResourceOwner::Provider),
            AxumPath(container),
        )
        .await;
        assert_eq!(accepted.status(), StatusCode::NO_CONTENT);
        assert!(marker.exists());
    }

    #[tokio::test]
    async fn execution_cleanup_adopts_a_matching_legacy_container() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-container-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 1
fi
exit 1
"#,
            rm_marker = rm_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert!(
            app.confirm_execution_cleanup(&container, ResourceOwner::Supervisor, &volume)
                .await
        );
        assert!(rm_marker.exists());
    }

    #[tokio::test]
    async fn execution_cleanup_preserves_a_legacy_container_for_another_workspace() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let other_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-fake-legacy-container-mismatch-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.workspace":"{other_volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 0
fi
exit 1
"#,
            rm_marker = rm_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert!(
            !app.confirm_execution_cleanup(&container, ResourceOwner::Supervisor, &volume)
                .await
        );
        assert!(!rm_marker.exists());
    }

    #[tokio::test]
    async fn inspect_output_is_bounded_before_parsing() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let script = r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  head -c 5000000 /dev/zero | tr '\0' 'x'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "exists" ]; then
  exit 0
fi
exit 1
"#;
        let (podman, _serial) = fake_podman(script).await;
        let app = test_app(podman);
        expect_volume(&volume, FakeExistence::Present);
        assert!(app.volume_labels(&volume).await.is_err());
    }

    fn stateful_volume_script(name: &str, state: &Path, log: &Path) -> String {
        format!(
            r#"#!/bin/sh
state="{state}"
log="{log}"
name="{name}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  echo inspect >> "$log"
  if [ -f "$state" ]; then
    cat "$state"
    exit 0
  fi
  exit 1
fi
if [ "$1" = "volume" ] && [ "$2" = "exists" ]; then
  if [ -f "$state" ]; then exit 0; else exit 1; fi
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  echo rm >> "$log"
  rm -f "$state"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  owner=""
  workspace=""
  for arg in "$@"; do
    case "$arg" in
      io.software-factory.owner=*) owner="${{arg#*=}}" ;;
      io.software-factory.workspace=*) workspace="${{arg#*=}}" ;;
    esac
  done
  echo create-start >> "$log"
  sleep 0.2
  printf '[{{"Name":"%s","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"%s","io.software-factory.workspace":"%s"}}}}]' "$name" "$owner" "$workspace" > "$state"
  echo create-end >> "$log"
  exit 0
fi
exit 1
"#,
            state = state.display(),
            log = log.display()
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_create_for_different_owners_serializes_per_name() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let state =
            std::env::temp_dir().join(format!("factory-stateful-volume-{}", uuid::Uuid::new_v4()));
        let log = std::env::temp_dir().join(format!(
            "factory-stateful-volume-log-{}",
            uuid::Uuid::new_v4()
        ));
        let (podman, _serial) = fake_podman(&stateful_volume_script(&volume, &state, &log)).await;
        let app = test_app(podman);
        let (supervisor, verifier) = tokio::join!(
            create_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                Json(NewVolume {
                    volume: volume.clone(),
                    workspace_id: "workspace-a".into(),
                }),
            ),
            create_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Verifier),
                Json(NewVolume {
                    volume: volume.clone(),
                    workspace_id: "workspace-a".into(),
                }),
            ),
        );
        let supervisor_status = supervisor.status();
        let supervisor_body = response_body(supervisor).await;
        let verifier_status = verifier.status();
        let verifier_body = response_body(verifier).await;
        let statuses = [supervisor_status, verifier_status];
        assert_eq!(
            statuses
                .iter()
                .filter(|status| **status == StatusCode::CREATED)
                .count(),
            1,
            "supervisor={supervisor_status} {supervisor_body}; verifier={verifier_status} {verifier_body}"
        );
        assert_eq!(
            statuses
                .iter()
                .filter(|status| **status == StatusCode::CONFLICT)
                .count(),
            1,
            "supervisor={supervisor_status} {supervisor_body}; verifier={verifier_status} {verifier_body}"
        );
        let state = std::fs::read_to_string(&state).unwrap();
        let created_owner = if supervisor_status == StatusCode::CREATED {
            "supervisor"
        } else {
            "verifier"
        };
        assert!(state.contains(created_owner));
        let _ = std::fs::remove_file(&log);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn execution_cleanup_serializes_with_container_delete() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let log =
            std::env::temp_dir().join(format!("factory-cleanup-lock-log-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
log="{log}"
volume="{volume}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "run" ]; then
  sleep 0.25
  exit 0
fi
if [ "$1" = "inspect" ]; then
  echo inspect-start >> "$log"
  sleep 0.4
  echo inspect-end >> "$log"
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  echo rm >> "$log"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 1
fi
exit 1
"#,
            log = log.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let run = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container: container.clone(),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        );
        let delete = async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            remove_container(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                AxumPath(container),
            )
            .await
        };
        let (run_response, delete_response) = tokio::join!(run, delete);
        let run_status = run_response.status();
        let run_body = response_body(run_response).await;
        assert_eq!(run_status, StatusCode::OK, "run body: {run_body}");
        assert_eq!(delete_response.status(), StatusCode::NO_CONTENT);
        let log = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert!(!lines.is_empty() && lines.len().is_multiple_of(3));
        for chunk in lines.chunks(3) {
            assert_eq!(
                chunk,
                ["inspect-start", "inspect-end", "rm"],
                "execution cleanup interleaved with container deletion: {lines:?}"
            );
        }
        let _ = std::fs::remove_file(&log);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn execution_cleanup_works_when_volume_and_container_share_overflow() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "run" ]; then
  sleep 0.1
  exit 0
fi
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 1
fi
exit 1
"#
        );
        // A zero-entry exact table sends both the volume and container names to
        // the shared overflow mutex. This is the former self-deadlock case.
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app_with_lock_limit(podman, 0);
        let response = tokio::time::timeout(
            Duration::from_secs(2),
            run_container(
                State(app),
                test_headers(ResourceOwner::Supervisor),
                Json(RunContainer {
                    volume,
                    container,
                    image: "test/image:1".into(),
                    argv: vec!["/bin/true".into()],
                    timeout_secs: 10,
                }),
            ),
        )
        .await
        .expect("execution cleanup deadlocked on the shared overflow lock");
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn active_execution_blocks_volume_mutation_without_holding_the_lock() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "run" ]; then
  sleep 0.5
  exit 0
fi
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 1
fi
exit 1
"#
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let run = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container: format!("factory-exec-{}", uuid::Uuid::new_v4()),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        );
        tokio::pin!(run);
        tokio::select! {
            biased;
            result = &mut run => panic!("execution finished before registration probe: {}", result.status()),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        let removed = tokio::time::timeout(
            Duration::from_millis(500),
            remove_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                AxumPath(volume.clone()),
            ),
        )
        .await
        .expect("volume removal blocked on a lock held by the execution");
        assert_eq!(removed.status(), StatusCode::CONFLICT);
        let created = create_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(NewVolume {
                volume: volume.clone(),
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(created.status(), StatusCode::CONFLICT);
        assert_eq!(run.await.status(), StatusCode::OK);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn cancelled_execution_keeps_volume_blocked_until_cleanup_is_confirmed() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let log =
            std::env::temp_dir().join(format!("factory-cancel-exec-log-{}", uuid::Uuid::new_v4()));
        let state = std::env::temp_dir().join(format!(
            "factory-cancel-exec-state-{}",
            uuid::Uuid::new_v4()
        ));
        let cleanup = std::env::temp_dir().join(format!(
            "factory-cancel-exec-cleanup-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
log="{log}"
state="{state}"
cleanup="{cleanup}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit 0
fi
if [ "$1" = "run" ]; then
  echo run-start >> "$log"
  touch "$state"
  sleep 0.5
  exit 0
fi
if [ "$1" = "inspect" ]; then
  if [ ! -f "$state" ]; then exit 1; fi
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  rm -f "$state"
  touch "$cleanup"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  if [ -f "$state" ]; then exit 0; else exit 1; fi
fi
exit 1
"#,
            log = log.display(),
            state = state.display(),
            cleanup = cleanup.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let handler = tokio::spawn(run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container,
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        ));
        for _ in 0..100 {
            if std::fs::read_to_string(&log)
                .map(|log| log.contains("run-start"))
                .unwrap_or(false)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        handler.abort();
        let _ = handler.await;

        let blocked = remove_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume.clone()),
        )
        .await;
        assert_eq!(
            blocked.status(),
            StatusCode::CONFLICT,
            "cancelled execution released the volume before cleanup confirmation"
        );

        let mut released = None;
        for _ in 0..100 {
            let response = remove_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                AxumPath(volume.clone()),
            )
            .await;
            if response.status() == StatusCode::NO_CONTENT {
                released = Some(response.status());
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(released, Some(StatusCode::NO_CONTENT));
        assert!(cleanup.exists());
        let _ = std::fs::remove_file(&log);
        let _ = std::fs::remove_file(&cleanup);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn normal_execution_releases_the_volume_marker_after_cleanup() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let state = std::env::temp_dir().join(format!(
            "factory-normal-exec-state-{}",
            uuid::Uuid::new_v4()
        ));
        let cleanup = std::env::temp_dir().join(format!(
            "factory-normal-exec-cleanup-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
state="{state}"
cleanup="{cleanup}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit 0
fi
if [ "$1" = "run" ]; then
  touch "$state"
  exit 0
fi
if [ "$1" = "inspect" ]; then
  if [ ! -f "$state" ]; then exit 1; fi
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  rm -f "$state"
  touch "$cleanup"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  if [ -f "$state" ]; then exit 0; else exit 1; fi
fi
exit 1
"#,
            state = state.display(),
            cleanup = cleanup.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let response = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container,
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(cleanup.exists());
        let removed = remove_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume),
        )
        .await;
        assert_eq!(removed.status(), StatusCode::NO_CONTENT);
        let _ = std::fs::remove_file(&cleanup);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn duplicate_active_container_name_is_rejected_without_removal() {
        let volume_a = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let volume_b = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let state = std::env::temp_dir().join(format!(
            "factory-duplicate-active-state-{}",
            uuid::Uuid::new_v4()
        ));
        let runlog = std::env::temp_dir().join(format!(
            "factory-duplicate-active-run-{}",
            uuid::Uuid::new_v4()
        ));
        let cleanup = std::env::temp_dir().join(format!(
            "factory-duplicate-active-cleanup-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
state="{state}"
runlog="{runlog}"
cleanup="{cleanup}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '[{{"Name":"%s","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]\n' "$5"
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit 0
fi
if [ "$1" = "run" ]; then
  workspace=""
  for arg in "$@"; do
    case "$arg" in
      --label=io.software-factory.workspace=*) workspace="${{arg##*workspace=}}" ;;
    esac
  done
  echo run-start >> "$runlog"
  echo "$workspace" > "$state"
  sleep 1.0
  exit 0
fi
if [ "$1" = "inspect" ]; then
  if [ ! -f "$state" ]; then exit 1; fi
  workspace="$(cat "$state")"
  printf '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"%s"}}}}}}]' "$workspace"
  exit 0
fi
if [ "$1" = "rm" ]; then
  rm -f "$state"
  touch "$cleanup"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  if [ -f "$state" ]; then exit 0; else exit 1; fi
fi
exit 1
"#,
            state = state.display(),
            runlog = runlog.display(),
            cleanup = cleanup.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let first = tokio::spawn(run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume_a.clone(),
                container: container.clone(),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        ));
        for _ in 0..100 {
            if std::fs::read_to_string(&runlog)
                .map(|log| log.lines().count() == 1)
                .unwrap_or(false)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let duplicate = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume_b,
                container: container.clone(),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        )
        .await;
        let duplicate_status = duplicate.status();
        let duplicate_body = response_body(duplicate).await;
        assert_eq!(
            duplicate_status,
            StatusCode::CONFLICT,
            "duplicate body: {duplicate_body}"
        );
        assert_eq!(
            std::fs::read_to_string(&runlog).unwrap().lines().count(),
            1,
            "duplicate execution started its own container"
        );
        assert_eq!(std::fs::read_to_string(&state).unwrap().trim(), volume_a);
        assert!(!cleanup.exists());
        assert_eq!(first.await.unwrap().status(), StatusCode::OK);
        let removed = remove_volume(
            State(app),
            test_headers(ResourceOwner::Supervisor),
            AxumPath(volume_a),
        )
        .await;
        assert_eq!(removed.status(), StatusCode::NO_CONTENT);
        let _ = std::fs::remove_file(&runlog);
        let _ = std::fs::remove_file(&cleanup);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn duplicate_present_container_with_foreign_workspace_is_not_removed() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let foreign_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let container = format!("factory-exec-{}", uuid::Uuid::new_v4());
        let run_marker = std::env::temp_dir().join(format!(
            "factory-duplicate-present-run-{}",
            uuid::Uuid::new_v4()
        ));
        let rm_marker = std::env::temp_dir().join(format!(
            "factory-duplicate-present-rm-{}",
            uuid::Uuid::new_v4()
        ));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  printf '%s\n' '[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "run" ]; then
  touch "{run_marker}"
  exit 0
fi
if [ "$1" = "inspect" ]; then
  printf '%s\n' '[{{"Config":{{"Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"{foreign_volume}"}}}}}}]'
  exit 0
fi
if [ "$1" = "rm" ]; then
  touch "{rm_marker}"
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 0
fi
exit 1
"#,
            run_marker = run_marker.display(),
            rm_marker = rm_marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        expect_container(&container, FakeExistence::Present);
        let response = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: volume.clone(),
                container: container.clone(),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        assert!(!run_marker.exists());
        assert!(!rm_marker.exists());

        // Defense in depth: even if the preflight is bypassed, execution cleanup
        // refuses a container whose workspace label is not this volume.
        assert!(
            !app.confirm_execution_cleanup(&container, ResourceOwner::Supervisor, &volume)
                .await
        );
        assert!(!rm_marker.exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn long_execution_does_not_block_an_unrelated_resource() {
        let running_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let other_volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let created =
            std::env::temp_dir().join(format!("factory-unrelated-create-{}", uuid::Uuid::new_v4()));
        let script = format!(
            r#"#!/bin/sh
other="{other_volume}"
marker="{created}"
if [ "$1" = "volume" ] && [ "$2" = "inspect" ]; then
  if [ "$5" = "$other" ]; then
    exit 1
  fi
  printf '%s\n' '[{{"Name":"{running_volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor"}}}}]'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "exists" ]; then
  if [ "$3" = "$other" ]; then exit 1; fi
  exit 0
fi
if [ "$1" = "run" ]; then
  sleep 0.8
  exit 0
fi
if [ "$1" = "container" ] && [ "$2" = "exists" ]; then
  exit 1
fi
if [ "$1" = "volume" ] && [ "$2" = "create" ]; then
  touch "$marker"
  exit 0
fi
exit 1
"#,
            created = created.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let run = run_container(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(RunContainer {
                volume: running_volume,
                container: format!("factory-exec-{}", uuid::Uuid::new_v4()),
                image: "test/image:1".into(),
                argv: vec!["/bin/true".into()],
                timeout_secs: 10,
            }),
        );
        tokio::pin!(run);
        tokio::select! {
            biased;
            result = &mut run => panic!(
                "long execution finished before the unrelated create: {}",
                result.status()
            ),
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        let create = async {
            create_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                Json(NewVolume {
                    volume: other_volume,
                    workspace_id: "workspace-other".into(),
                }),
            )
            .await
        };
        let created_response = tokio::time::timeout(Duration::from_millis(400), create)
            .await
            .expect("unrelated create was blocked by a long execution");
        assert_eq!(created_response.status(), StatusCode::CREATED);
        assert!(created.exists());
        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut run)
                .await
                .is_err(),
            "the long execution unexpectedly finished before the 100 ms probe"
        );
        assert_eq!(run.await.status(), StatusCode::OK);
        let _ = std::fs::remove_file(&created);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_delete_and_reset_never_removes_the_replacement() {
        let volume = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let state =
            std::env::temp_dir().join(format!("factory-stateful-replace-{}", uuid::Uuid::new_v4()));
        let log = std::env::temp_dir().join(format!(
            "factory-stateful-replace-log-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::write(
            &state,
            format!(
                r#"[{{"Name":"{volume}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"supervisor","io.software-factory.workspace":"workspace-a"}}}}]"#
            ),
        )
        .unwrap();
        let (podman, _serial) = fake_podman(&stateful_volume_script(&volume, &state, &log)).await;
        let app = test_app(podman);
        let (created, removed) = tokio::join!(
            create_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                Json(NewVolume {
                    volume: volume.clone(),
                    workspace_id: "workspace-a".into(),
                }),
            ),
            remove_volume(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Supervisor),
                AxumPath(volume.clone()),
            ),
        );
        assert_eq!(created.status(), StatusCode::CREATED);
        assert_eq!(removed.status(), StatusCode::NO_CONTENT);
        let log = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        let start = lines
            .iter()
            .position(|line| *line == "create-start")
            .unwrap();
        let end = lines.iter().position(|line| *line == "create-end").unwrap();
        assert!(start < end);
        assert!(
            !lines[start + 1..end].contains(&"rm"),
            "delete interleaved with create reset: {lines:?}"
        );
        let _ = std::fs::remove_file(&state);
        let _ = std::fs::remove_file(&log);
    }

    #[test]
    fn environment_egress_ports_are_distinct_per_concurrent_slot() {
        let mut ports = std::collections::BTreeSet::new();
        for slot in 1..=ENVIRONMENT_EGRESS_SLOTS {
            let port = environment_egress_port(slot);
            assert!(ports.insert(port), "slot {slot} reused a fetch proxy port");
        }
        assert_eq!(environment_egress_port(1), ENVIRONMENT_EGRESS_PORT);
        assert_eq!(environment_egress_port(2), ENVIRONMENT_EGRESS_PORT + 1);
    }

    #[tokio::test]
    async fn environment_store_probe_only_seeds_when_marker_is_confirmed_absent() {
        {
            let (podman, _serial) = fake_podman("#!/bin/sh\nexit 0\n").await;
            let app = test_app(podman);
            assert_eq!(
                probe_environment_store(&app, "test/image:1", "vol:/target")
                    .await
                    .unwrap(),
                EnvironmentStoreProbe::Seeded
            );
        }
        {
            let (podman, _serial) = fake_podman("#!/bin/sh\nexit 1\n").await;
            let app = test_app(podman);
            assert_eq!(
                probe_environment_store(&app, "test/image:1", "vol:/target")
                    .await
                    .unwrap(),
                EnvironmentStoreProbe::Unseeded
            );
        }
        {
            let (podman, _serial) =
                fake_podman("#!/bin/sh\necho engine-failure >&2\nexit 125\n").await;
            let app = test_app(podman);
            let error = probe_environment_store(&app, "test/image:1", "vol:/target")
                .await
                .unwrap_err();
            assert_eq!(error.code, "ENVIRONMENT_BUILDER_UNAVAILABLE");
            assert!(
                error.message.contains("exited Some(125)"),
                "an engine failure must never classify the store as unseeded: {}",
                error.message
            );
        }
    }

    #[test]
    fn dependency_health_projection_reports_enabled_and_disabled_state() {
        let enabled = DependencyAcquisitionState::enabled(
            "factory-deps-egress".into(),
            "http://10.90.0.1:18080".into(),
            "wildcard-subnet-scoped",
        );
        let projection = enabled.health_projection();
        assert_eq!(projection["enabled"], true);
        assert_eq!(projection["network"], "factory-deps-egress");
        assert_eq!(projection["proxy"], "http://10.90.0.1:18080");
        assert_eq!(projection["binding"], "wildcard-subnet-scoped");

        let disabled = DependencyAcquisitionState::disabled(
            DEPENDENCY_EGRESS_UNAVAILABLE,
            "dependency egress gateway 10.90.0.1:18080 is unavailable",
        );
        let projection = disabled.health_projection();
        assert_eq!(projection["enabled"], false);
        assert_eq!(projection["code"], DEPENDENCY_EGRESS_UNAVAILABLE);
        assert_eq!(
            projection["reason"],
            "dependency egress gateway 10.90.0.1:18080 is unavailable"
        );
        assert!(projection.get("network").is_none());
    }

    #[tokio::test]
    async fn disabled_dependency_route_returns_typed_unavailable_response() {
        let app = test_app(std::env::current_exe().unwrap());
        app.set_dependency_acquisition(DependencyAcquisitionState::disabled(
            DEPENDENCY_EGRESS_UNAVAILABLE,
            "dependency egress gateway is not assigned",
        ));
        let router = Router::new()
            .route(
                factory_native::dependency_service::DEPENDENCY_ACQUIRE_ROUTE,
                post(dependency_unavailable),
            )
            .with_state(app);

        let unauthorized = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(factory_native::dependency_service::DEPENDENCY_ACQUIRE_ROUTE)
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

        let response = router
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri(factory_native::dependency_service::DEPENDENCY_ACQUIRE_ROUTE)
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {TEST_SUPERVISOR_TOKEN}"))
                    .body(axum::body::Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: serde_json::Value = serde_json::from_str(&response_body(response).await).unwrap();
        assert_eq!(body["code"], DEPENDENCY_EGRESS_UNAVAILABLE);
        assert!(
            body["error"]
                .as_str()
                .is_some_and(|error| error.contains("gateway is not assigned"))
        );
        assert_eq!(body["reason"], "dependency egress gateway is not assigned");
    }

    #[tokio::test]
    async fn health_route_exposes_dependency_availability_reason() {
        let app = test_app(std::env::current_exe().unwrap());
        app.set_dependency_acquisition(DependencyAcquisitionState::disabled(
            DEPENDENCY_RUNTIME_UNAVAILABLE,
            "dependency image is not available",
        ));
        let router = Router::new().route("/health", get(health)).with_state(app);
        let response = router
            .oneshot(
                axum::http::Request::builder()
                    .method("GET")
                    .uri("/health")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&response_body(response).await).unwrap();
        assert_eq!(body["healthy"], true);
        assert_eq!(body["dependencyAcquisition"]["enabled"], false);
        assert_eq!(
            body["dependencyAcquisition"]["code"],
            DEPENDENCY_RUNTIME_UNAVAILABLE
        );
        assert_eq!(
            body["dependencyAcquisition"]["reason"],
            "dependency image is not available"
        );
    }

    const TEST_BUILDER_IMAGE: &str = "localhost/software-factory-environment-builder:dev";
    const TEST_BUILDER_DIGEST: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const TEST_BUILDER_IMAGE_ID: &str =
        "sha256:2222222222222222222222222222222222222222222222222222222222222222";
    const TEST_SPEC_SHA: &str = "3333333333333333333333333333333333333333333333333333333333333333";
    const TEST_PLAN_SHA: &str = "4444444444444444444444444444444444444444444444444444444444444444";

    fn environment_plan() -> Value {
        let content = "{ outputs = { self }: { default = builtins.currentSystem; }; }\n";
        let sha = crate::bundle_digest_text(content.as_bytes());
        json!({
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
            "files": [{
                "path": "flake.nix",
                "sha256": sha,
                "origin": "GENERATED",
                "content": content
            }],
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
                "timeoutSecs": 30
            },
            "network": {
                "build": "NONE",
                "fetch": "BROKER",
                "fetchAllowlist": []
            },
            "builder": {
                "image": TEST_BUILDER_IMAGE,
                "digest": TEST_BUILDER_DIGEST,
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
            "planSha256": TEST_PLAN_SHA,
            "createdAt": "2026-11-10T00:00:00Z"
        })
    }

    fn environment_spec(plan: &Value) -> Value {
        json!({
            "schemaVersion": 1,
            "specId": "spec-1",
            "specSha256": TEST_SPEC_SHA,
            "projectId": "project-1",
            "requestId": "request-1",
            "actionId": "action-1",
            "baseCommit": "b".repeat(40),
            "planId": "plan-1",
            "planSha256": plan["planSha256"],
            "conventionsSha256": "c".repeat(64),
            "reviewId": "review-1",
            "platform": "x86_64-linux",
            "nixVersion": "2.28.3",
            "devenvVersion": "1.11.2",
            "flakeLockSha256": "e".repeat(64),
            "devenvLockSha256": "",
            "licenseInventorySha256": "f".repeat(64),
            "licensePolicy": plan["licenseInventory"]["licensePolicy"],
            "licensePolicySha256": "725a9208ac901a7f5b4f51e9671174be456033a296daea59a578dec2f41bac54",
            "licenseCatalogSha256": "edef68e16ad7c465eb8a263d5a74e23c361b8aa7a7eb9186197699265c1e9a49",
            "sbomSha256": "1".repeat(64),
            "builderImage": TEST_BUILDER_IMAGE,
            "builderImageDigest": TEST_BUILDER_DIGEST,
            "resourcePolicy": plan["resources"],
            "networkPolicy": plan["network"],
            "status": "FROZEN",
            "frozenAt": "2026-11-10T00:00:00Z"
        })
    }

    fn environment_request(operation: EnvironmentBrokerOperation) -> EnvironmentBrokerRequest {
        let plan_value = environment_plan();
        let spec_value = environment_spec(&plan_value);
        let plan: factory_native::planning::environment::EnvironmentPlan =
            serde_json::from_value(plan_value).unwrap();
        let spec: factory_native::planning::environment::EnvironmentSpec =
            serde_json::from_value(spec_value).unwrap();
        EnvironmentBrokerRequest {
            schema_version: 1,
            operation,
            phase: Some(match operation {
                EnvironmentBrokerOperation::Resolve => {
                    factory_native::runtime_broker::EnvironmentBuildPhase::Resolve
                }
                EnvironmentBrokerOperation::Build => {
                    factory_native::runtime_broker::EnvironmentBuildPhase::Build
                }
                EnvironmentBrokerOperation::InstallTool => {
                    factory_native::runtime_broker::EnvironmentBuildPhase::InstallTool
                }
                EnvironmentBrokerOperation::IdentityFacts => {
                    factory_native::runtime_broker::EnvironmentBuildPhase::IdentityFacts
                }
            }),
            image: TEST_BUILDER_IMAGE.into(),
            digest: TEST_BUILDER_DIGEST.into(),
            plan,
            spec: matches!(
                operation,
                EnvironmentBrokerOperation::Build
                    | EnvironmentBrokerOperation::InstallTool
                    | EnvironmentBrokerOperation::IdentityFacts
            )
            .then_some(spec),
            workspace_files: Vec::new(),
            license_decisions: Vec::new(),
            identity_facts: None,

            install_tool: None,
        }
    }

    #[test]
    fn install_tool_broker_request_shape_is_bounded() {
        use factory_native::planning::environment_revision::InstallToolRequest;
        let mut request = environment_request(EnvironmentBrokerOperation::InstallTool);
        assert!(
            request.validate_shape().is_err(),
            "missing tool request is refused"
        );
        request.install_tool = Some(InstallToolRequest {
            package: "ripgrep".into(),
            attr: String::new(),
            version: "14".into(),
            reason: "search".into(),
        });
        request.validate_shape().unwrap();
        let mut wrong_phase = request.clone();
        wrong_phase.phase = Some(factory_native::runtime_broker::EnvironmentBuildPhase::Build);
        assert!(wrong_phase.validate_shape().is_err());
        let mut bad_package = request.clone();
        bad_package.install_tool = Some(InstallToolRequest {
            package: "nixpkgs#ripgrep".into(),
            attr: String::new(),
            version: String::new(),
            reason: String::new(),
        });
        assert!(bad_package.validate_shape().is_err());
        let mut extra = environment_request(EnvironmentBrokerOperation::Build);
        extra.install_tool = request.install_tool.clone();
        assert!(extra.validate_shape().is_err());
        let mut no_spec = request.clone();
        no_spec.spec = None;
        assert!(no_spec.validate_shape().is_err());
    }

    fn environment_receipt() -> Value {
        json!({
            "schemaVersion": 1,
            "receiptId": "receipt-1",
            "specSha256": TEST_SPEC_SHA,
            "platform": "x86_64-linux",
            "builderImage": TEST_BUILDER_IMAGE,
            "builderImageDigest": TEST_BUILDER_DIGEST,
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
        })
    }

    fn valid_environment_execution() -> (EnvironmentPlan, EnvironmentSpec, EnvironmentBuildReceipt)
    {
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
        let conventions_sha256 = conventions.conventions_sha256.clone();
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
            conventions_sha256,
            conventions,
            risk_class: "R0".into(),
            status: EnvironmentPlanStatus::Frozen,
            revision: 1,
            source: EnvironmentPlanSource::Generated,
            toolchains: Vec::new(),
            packages: Vec::new(),
            services: Vec::new(),
            commands: BTreeMap::new(),
            browsers: Vec::new(),
            files: vec![EnvironmentFile {
                path: "flake.nix".into(),
                sha256: crate::bundle_digest_text(content.as_bytes()),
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
                image: TEST_BUILDER_IMAGE.into(),
                digest: TEST_BUILDER_DIGEST.into(),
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
            builder_image: TEST_BUILDER_IMAGE.into(),
            builder_image_digest: TEST_BUILDER_DIGEST.into(),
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
        (plan, spec, receipt)
    }

    fn environment_check_request(workspace_volume: &str) -> EnvironmentCheckRequest {
        environment_check_request_with_network(workspace_volume, &[])
    }

    fn environment_check_request_with_network(
        workspace_volume: &str,
        allowlist: &[&str],
    ) -> EnvironmentCheckRequest {
        let (mut plan, mut spec, mut receipt) = valid_environment_execution();
        plan.network.fetch_allowlist = allowlist.iter().map(|entry| (*entry).to_owned()).collect();
        plan.refresh_hash();
        plan.validate(chrono::Utc::now()).unwrap();
        spec.plan_sha256 = plan.plan_sha256.clone();
        spec.network_policy = plan.network.clone();
        spec.spec_sha256 = spec.compute_sha256();
        spec.validate().unwrap();
        receipt.spec_sha256 = spec.spec_sha256.clone();
        receipt.validate_for(&spec).unwrap();
        EnvironmentCheckRequest {
            schema_version: 1,
            image: TEST_BUILDER_IMAGE.into(),
            digest: TEST_BUILDER_DIGEST.into(),
            plan,
            spec,
            receipt,
            check: EnvironmentCheckSpec {
                check_id: "check-1".into(),
                description: "fixture environment check".into(),
                argv: vec!["/bin/sh".into(), "-c".into(), "printf 'ok\\n'".into()],
                cwd: ".".into(),
                timeout_secs: 30,
                expect_exit: 0,
            },
            workspace_volume: workspace_volume.into(),
            check_token: uuid::Uuid::new_v4().to_string(),

            environment_revision_sha256: String::new(),
            environment_revision_seq: 0,
            tool_store_paths: Vec::new(),
        }
    }

    fn environment_resolution() -> Value {
        let content = "{\"nodes\":{\"root\":{}},\"root\":\"root\",\"version\":7}\n";
        json!({
            "schemaVersion": 1,
            "planSha256": TEST_PLAN_SHA,
            "files": [{
                "path": "flake.lock",
                "sha256": crate::bundle_digest_text(content.as_bytes()),
                "origin": "GENERATED",
                "content": content
            }],
            "nixVersion": "2.28.3",
            "devenvVersion": "1.11.2"
        })
    }

    async fn environment_test_app() -> (
        Arc<App>,
        PathBuf,
        PathBuf,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let directory =
            std::env::temp_dir().join(format!("factory-env-broker-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let result_path = directory.join("result.json");
        let resolution_path = directory.join("resolution.json");
        let check_path = directory.join("check-result.json");
        let log_path = directory.join("podman.log");
        let state_dir = directory.join("container-state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let inspect_template = directory.join("inspect-template.json");
        std::fs::write(
            &inspect_template,
            serde_json::to_vec(&json!([{
                "Id": "__ID__",
                "HostsPath": "/run/containers/storage/vfs-containers/__ID__/userdata/hosts",
                "HostnamePath": "/run/containers/storage/vfs-containers/__ID__/userdata/hostname",
                "ResolvConfPath": "",
                "HostConfig": {"NetworkMode": "none"},
                "Mounts": [
                    {"Type": "volume", "Name": "__WS__", "Destination": "/inputs/workspace", "RW": false},
                    {"Type": "volume", "Name": "__CACHE__", "Destination": "/cache", "RW": true},
                    {"Type": "volume", "Name": ENVIRONMENT_NIX_STORE_VOLUME, "Destination": "/nix", "RW": true}
                ]
            }]))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            &result_path,
            serde_json::to_vec(&environment_receipt()).unwrap(),
        )
        .unwrap();
        std::fs::write(
            &resolution_path,
            serde_json::to_vec(&environment_resolution()).unwrap(),
        )
        .unwrap();
        std::fs::write(&check_path, b"{}").unwrap();
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  image)
    if [ "$2" = "inspect" ]; then
      case "$4" in
        *source-digest*) printf '%s\t%s\t%s\n' "{}" "{}" "nix-devenv-environment-v1" ;;
        *) printf '%s\n' "{}" ;;
      esac
      exit 0
    fi
    ;;
  volume)
    case "$2" in
      create) exit 0 ;;
      import) cat >/dev/null; exit 0 ;;
      rm) exit 0 ;;
      exists) exit 1 ;;
      inspect) exit 1 ;;
    esac
    ;;
  rm) exit 0 ;;
  inspect)
    ws=$(sed -n '1p' "{}/state-$4")
    cache=$(sed -n '2p' "{}/state-$4")
    sed -e "s/__WS__/$ws/g" -e "s/__CACHE__/$cache/g" -e "s/__ID__/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/g" "{}"
    exit 0
    ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
  network)
    case "$2" in
      create) exit 0 ;;
      exists) exit 1 ;;
      rm) exit 0 ;;
      inspect) printf '%s\n' '{{"internal":true,"labels":{{"io.software-factory.managed":"true"}},"subnets":[{{"gateway":"10.91.1.1"}}]}}' ;;
    esac
    ;;
  run)
    ws=
    cache=
    name=
    for arg in "$@"; do
      case "$arg" in
        --volume=*:/inputs/workspace:ro) ws="${{arg#--volume=}}"; ws="${{ws%%:*}}" ;;
        --volume=*:/cache:rw) cache="${{arg#--volume=}}"; cache="${{cache%%:*}}" ;;
        --name=*) name="${{arg#--name=}}" ;;
      esac
    done
    if [ -n "$cache" ] && [ -n "$name" ]; then printf '%s\n%s\n' "$ws" "$cache" > "{}/state-$name"; fi
    case " $* " in
      *"/cache/result.json"*) cat "{}"; exit 0 ;;
      *"/cache/resolution.json"*) cat "{}"; exit 0 ;;
      *"/cache/check-result.json"*) cat "{}"; exit 0 ;;
      *"/cache/build.log"*) printf 'fixture build log\n'; exit 0 ;;
    esac
    exit 0
    ;;
esac
exit 0
"#,
            log_path.display(),
            TEST_BUILDER_IMAGE_ID,
            TEST_BUILDER_DIGEST,
            TEST_BUILDER_IMAGE_ID,
            state_dir.display(),
            state_dir.display(),
            inspect_template.display(),
            state_dir.display(),
            result_path.display(),
            resolution_path.display(),
            check_path.display()
        );
        let (podman, guard) = fake_podman(&script).await;
        let app = test_app(podman);
        app.set_environment_builder(EnvironmentBuilderRuntime::ready(
            TEST_BUILDER_IMAGE.into(),
            TEST_BUILDER_DIGEST.into(),
            TEST_BUILDER_IMAGE_ID.into(),
            "x86_64-linux".into(),
            "nix-devenv-environment-v1".into(),
        ));
        (app, log_path, result_path, guard)
    }

    async fn environment_response_body(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), 16 * 1024 * 1024)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn environment_check_test_app(
        owner: ResourceOwner,
        builder_exit: i32,
        result: Value,
    ) -> (
        Arc<App>,
        String,
        PathBuf,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        environment_check_test_app_with_delay(owner, builder_exit, result, 0).await
    }

    async fn environment_check_test_app_with_delay(
        owner: ResourceOwner,
        builder_exit: i32,
        result: Value,
        delay_ms: u64,
    ) -> (
        Arc<App>,
        String,
        PathBuf,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let directory =
            std::env::temp_dir().join(format!("factory-env-check-broker-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let check_path = directory.join("check-result.json");
        let log_path = directory.join("podman.log");
        let validation_marker = directory.join("validation-started");
        std::fs::write(&check_path, serde_json::to_vec(&result).unwrap()).unwrap();
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let (_, spec, _) = valid_environment_execution();
        let delay_secs = delay_ms.div_ceil(1_000);
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  image)
    if [ "$2" = "inspect" ]; then
      if [ "{delay_ms}" -gt 0 ]; then : > "{}"; sleep {delay_secs}; fi
      case "$4" in
        *source-digest*) printf '%s\t%s\t%s\n' "{}" "{}" "nix-devenv-environment-v1" ;;
        *) printf '%s\n' "{}" ;;
      esac
      exit 0
    fi
    ;;
  volume)
    case "$2" in
      create) exit 0 ;;
      import) cat >/dev/null; exit 0 ;;
      rm) exit 0 ;;
      exists) exit 1 ;;
      inspect)
        case "$5" in
          "{}") printf '%s\n' '[{{"Name":"{}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"{}"}}}}]' ;;
          factory-env-cache-*) printf '%s\n' '[{{"Name":"$5","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.workspace":"{}"}}}}]' ;;
          factory-env-nix-store) printf '%s\n' '[{{"Name":"factory-env-nix-store","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.workspace":"nix-store"}}}}]' ;;
          *) exit 1 ;;
        esac
        exit 0
        ;;
      ls) exit 0 ;;
    esac
    ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
  run)
    case " $* " in
      *"/cache/check-result.json"*) cat "{}"; exit 0 ;;
      *" check --request "*) exit {} ;;
    esac
    exit 0
    ;;
esac
exit 0
"#,
            log_path.display(),
            validation_marker.display(),
            TEST_BUILDER_IMAGE_ID,
            TEST_BUILDER_DIGEST,
            TEST_BUILDER_IMAGE_ID,
            workspace,
            workspace,
            owner.as_str(),
            spec.spec_sha256,
            check_path.display(),
            builder_exit
        );
        let (podman, guard) = fake_podman(&script).await;
        let app = test_app(podman);
        app.set_environment_builder(EnvironmentBuilderRuntime::ready(
            TEST_BUILDER_IMAGE.into(),
            TEST_BUILDER_DIGEST.into(),
            TEST_BUILDER_IMAGE_ID.into(),
            "x86_64-linux".into(),
            "nix-devenv-environment-v1".into(),
        ));
        (app, workspace, log_path, guard)
    }

    fn check_result_body(
        spec_sha256: &str,
        status: &str,
        exit_code: i32,
        expect_exit: i32,
        stdout: &str,
        stderr: &str,
    ) -> Value {
        json!({
            "schemaVersion": 1,
            "status": status,
            "checkId": "check-1",
            "description": "fixture environment check",
            "specSha256": spec_sha256,
            "outputSha256": "5".repeat(64),
            "exitCode": exit_code,
            "expectExit": expect_exit,
            "stdout": stdout,
            "stderr": stderr,
            "stderrTail": stderr.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or(""),
            "stdoutTruncated": false,
            "stderrTruncated": false,
            "durationMs": 7,
            "createdAt": "2026-11-11T00:00:00Z"
        })
    }

    fn cache_miss_check_result() -> Value {
        json!({
            "schemaVersion": 1,
            "status": "FAILED",
            "error": {
                "code": "ENVIRONMENT_NETWORK_DENIED",
                "message": "the offline check needs a store path that the broker did not prefetch"
            },
            "durationMs": 3,
            "createdAt": "2026-11-11T00:00:00Z"
        })
    }

    fn read_counter(path: &Path) -> usize {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0)
    }

    struct EnvironmentCheckRecoveryFixture {
        app: Arc<App>,
        directory: PathBuf,
        log_path: PathBuf,
        _serial: tokio::sync::MutexGuard<'static, ()>,
    }

    impl EnvironmentCheckRecoveryFixture {
        fn log(&self) -> String {
            std::fs::read_to_string(&self.log_path).unwrap()
        }

        fn check_runs(&self) -> usize {
            read_counter(&self.directory.join("check-runs"))
        }

        fn fetch_runs(&self) -> usize {
            read_counter(&self.directory.join("fetch-runs"))
        }
    }

    fn set_fake_environment_egress(app: &Arc<App>) {
        app.environment_egress_test
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .mode = TestEnvironmentEgressMode::Fake;
    }

    fn environment_egress_acquires(app: &Arc<App>) -> usize {
        app.environment_egress_test
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .acquires
    }

    fn tar_entry(path: &Path, name: &str) -> Option<Vec<u8>> {
        let bytes = std::fs::read(path).ok()?;
        let mut archive = tar::Archive::new(bytes.as_slice());
        for entry in archive.entries().ok()? {
            let mut entry = entry.ok()?;
            if entry.path().ok()?.to_str() == Some(name) {
                let mut content = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut content).ok()?;
                return Some(content);
            }
        }
        None
    }

    async fn environment_check_recovery_test_app(
        owner: ResourceOwner,
        request: EnvironmentCheckRequest,
        first_result: Value,
        retry_result: Value,
        fetch_failure: bool,
        check_delay_secs: u64,
    ) -> EnvironmentCheckRecoveryFixture {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-check-recovery-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let workspace = request.workspace_volume.clone();
        let spec_sha256 = request.spec.spec_sha256.clone();
        let first_path = directory.join("check-result-first.json");
        let retry_path = directory.join("check-result-retry.json");
        let log_path = directory.join("podman.log");
        let check_started = directory.join("check-started");
        std::fs::write(&first_path, serde_json::to_vec(&first_result).unwrap()).unwrap();
        std::fs::write(&retry_path, serde_json::to_vec(&retry_result).unwrap()).unwrap();
        let fetch_failure = if fetch_failure { "1" } else { "0" };
        let script = format!(
            r#"#!/bin/sh
DIR="{directory}"
LOG="{log_path}"
FIRST="{first_path}"
RETRY="{retry_path}"
printf '%s\n' "$*" >> "$LOG"
case "$1" in
  image)
    if [ "$2" = "inspect" ]; then
      case "$4" in
        *source-digest*) printf '%s\t%s\t%s\n' "{image_id}" "{digest}" "nix-devenv-environment-v1" ;;
        *) printf '%s\n' "{image_id}" ;;
      esac
      exit 0
    fi
    ;;
  volume)
    case "$2" in
      create) exit 0 ;;
      import)
        n=0
        if [ -f "$DIR/import-count" ]; then n=$(cat "$DIR/import-count"); fi
        n=$((n+1))
        printf '%s' "$n" > "$DIR/import-count"
        cat > "$DIR/import-$n.tar"
        exit 0
        ;;
      rm) exit 0 ;;
      exists) exit 1 ;;
      inspect)
        case "$5" in
          "{workspace}") printf '%s\n' '[{{"Name":"{workspace}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"{owner}"}}}}]' ;;
          factory-env-cache-*) printf '%s\n' '[{{"Name":"$5","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.workspace":"{spec_sha256}"}}}}]' ;;
          factory-env-nix-store) printf '%s\n' '[{{"Name":"factory-env-nix-store","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.workspace":"nix-store"}}}}]' ;;
          *) exit 1 ;;
        esac
        exit 0
        ;;
      ls) exit 0 ;;
    esac
    ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
  network)
    case "$2" in
      create) exit 0 ;;
      exists) exit 1 ;;
      rm) exit 0 ;;
      inspect) printf '%s\n' '{{"internal":true,"labels":{{"io.software-factory.managed":"true"}},"subnets":[{{"gateway":"10.91.1.1"}}]}}' ;;
    esac
    ;;
  run)
    case " $* " in
      *"/cache/check-result.json"*)
        n=0
        if [ -f "$DIR/check-runs" ]; then n=$(cat "$DIR/check-runs"); fi
        if [ "$n" -ge 2 ]; then
          cat "$RETRY"
        else
          cat "$FIRST"
        fi
        exit 0
        ;;
      *" check --request "*)
        n=0
        if [ -f "$DIR/check-runs" ]; then n=$(cat "$DIR/check-runs"); fi
        n=$((n+1))
        printf '%s' "$n" > "$DIR/check-runs"
        if [ "{delay}" -gt 0 ] && [ "$n" -eq 1 ]; then
          : > "{check_started}"
          sleep {delay}
        fi
        exit 0
        ;;
      *" fetch --request "*)
        n=0
        if [ -f "$DIR/fetch-runs" ]; then n=$(cat "$DIR/fetch-runs"); fi
        n=$((n+1))
        printf '%s' "$n" > "$DIR/fetch-runs"
        if [ "{fetch_failure}" = "1" ]; then
          printf '%s\n' '{{"status":"FAILED","blocker":{{"code":"ENVIRONMENT_NETWORK_DENIED","message":"fixture fetch failed"}}}}'
          exit 2
        fi
        exit 0
        ;;
      *) exit 0 ;;
    esac
    ;;
esac
exit 0
"#,
            directory = directory.display(),
            log_path = log_path.display(),
            first_path = first_path.display(),
            retry_path = retry_path.display(),
            image_id = TEST_BUILDER_IMAGE_ID,
            digest = TEST_BUILDER_DIGEST,
            workspace = workspace,
            owner = owner.as_str(),
            spec_sha256 = spec_sha256,
            delay = check_delay_secs,
            check_started = check_started.display(),
            fetch_failure = fetch_failure,
        );
        let (podman, guard) = fake_podman(&script).await;
        let app = test_app(podman);
        app.set_environment_builder(EnvironmentBuilderRuntime::ready(
            TEST_BUILDER_IMAGE.into(),
            TEST_BUILDER_DIGEST.into(),
            TEST_BUILDER_IMAGE_ID.into(),
            "x86_64-linux".into(),
            "nix-devenv-environment-v1".into(),
        ));
        EnvironmentCheckRecoveryFixture {
            app,
            directory,
            log_path,
            _serial: guard,
        }
    }

    #[tokio::test]
    async fn environment_check_normal_path_does_not_acquire_egress_or_run_fetch() {
        let allowlist = ["https://cache.nixos.org/"];
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let request = environment_check_request_with_network(&workspace, &allowlist);
        let spec_sha = request.spec.spec_sha256.clone();
        let success = check_result_body(&spec_sha, "PASSED", 0, 0, "ok\n", "");
        let fixture = environment_check_recovery_test_app(
            ResourceOwner::Supervisor,
            request.clone(),
            success.clone(),
            success,
            false,
            0,
        )
        .await;
        set_fake_environment_egress(&fixture.app);
        let response = check_environment(
            State(Arc::clone(&fixture.app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["status"], "PASSED");
        assert_eq!(environment_egress_acquires(&fixture.app), 0);
        assert_eq!(fixture.check_runs(), 1);
        assert_eq!(fixture.fetch_runs(), 0);
        let log = fixture.log();
        assert!(!log.contains("network create"), "{log}");
        assert!(!log.contains("network exists"), "{log}");
        assert!(!log.contains(" fetch --request "), "{log}");
        assert!(!log.contains("request-fetch-recovery.json"), "{log}");
    }

    #[tokio::test]
    async fn environment_check_cache_miss_runs_one_fetch_recovery_and_retries_check() {
        let allowlist = ["https://cache.nixos.org/"];
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let request = environment_check_request_with_network(&workspace, &allowlist);
        let spec_sha = request.spec.spec_sha256.clone();
        let success = check_result_body(&spec_sha, "PASSED", 0, 0, "ok\n", "");
        let fixture = environment_check_recovery_test_app(
            ResourceOwner::Supervisor,
            request.clone(),
            cache_miss_check_result(),
            success,
            false,
            0,
        )
        .await;
        set_fake_environment_egress(&fixture.app);
        let response = check_environment(
            State(Arc::clone(&fixture.app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["status"], "PASSED");
        assert_eq!(body["specSha256"], spec_sha);
        assert_eq!(environment_egress_acquires(&fixture.app), 1);
        assert_eq!(fixture.check_runs(), 2);
        assert_eq!(fixture.fetch_runs(), 1);
        let log = fixture.log();
        assert!(log.contains("check --request /cache/request.json"), "{log}");
        assert!(
            log.contains("fetch --request /cache/request-fetch-recovery.json"),
            "{log}"
        );
        assert!(log.contains("--network=factory-env-egress-1"), "{log}");
        assert!(log.contains("HTTP_PROXY=http://10.91.1.1:18081"), "{log}");
        assert!(
            log.contains("network rm --force factory-env-egress-1"),
            "{log}"
        );
        assert!(
            log.contains("--entrypoint=/home/factory/.nix-profile/bin/rm"),
            "{log}"
        );
        for line in log
            .lines()
            .filter(|line| line.starts_with("run ") && line.contains(" check --request "))
        {
            assert!(line.contains("--network=none"), "{line}");
            assert!(!line.contains("HTTP_PROXY"), "{line}");
        }
        let fetch_lines: Vec<_> = log
            .lines()
            .filter(|line| line.starts_with("run ") && line.contains(" fetch --request "))
            .collect();
        assert_eq!(fetch_lines.len(), 1, "{log}");
        assert!(
            fetch_lines[0].contains(&format!("--volume={workspace}:/inputs/workspace:ro")),
            "{log}"
        );
        let fetch_request = tar_entry(
            &fixture.directory.join("import-2.tar"),
            ENVIRONMENT_FETCH_RECOVERY_REQUEST_FILE,
        )
        .expect("the fetch recovery request archive");
        let fetch_request: Value = serde_json::from_slice(&fetch_request).unwrap();
        assert_eq!(fetch_request["schemaVersion"], 1);
        assert_eq!(fetch_request["workspace"], "/inputs/workspace");
        assert_eq!(fetch_request["runDir"], "/cache");
        assert_eq!(fetch_request["fetchNetwork"], "factory-env-egress-1");
        assert_eq!(fetch_request["fetchProxy"], "http://10.91.1.1:18081");
        assert_eq!(fetch_request["fetchPolicy"]["enforcedBy"], "broker");
        assert_eq!(
            fetch_request["fetchPolicy"]["network"],
            "factory-env-egress-1"
        );
        assert_eq!(
            fetch_request["fetchPolicy"]["proxy"],
            "http://10.91.1.1:18081"
        );
        assert_eq!(fetch_request["fetchPolicy"]["allowlist"], json!(allowlist));
        assert_eq!(fetch_request["spec"]["specSha256"], spec_sha);
        assert_eq!(
            fetch_request["plan"]["network"]["fetchAllowlist"],
            json!(allowlist)
        );
    }

    #[tokio::test]
    async fn environment_check_fetch_recovery_failure_returns_typed_failure_without_retry() {
        let allowlist = ["https://cache.nixos.org/"];
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let request = environment_check_request_with_network(&workspace, &allowlist);
        let spec_sha = request.spec.spec_sha256.clone();
        let success = check_result_body(&spec_sha, "PASSED", 0, 0, "ok\n", "");
        let fixture = environment_check_recovery_test_app(
            ResourceOwner::Supervisor,
            request.clone(),
            cache_miss_check_result(),
            success,
            true,
            0,
        )
        .await;
        set_fake_environment_egress(&fixture.app);
        let response = check_environment(
            State(Arc::clone(&fixture.app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_NETWORK_DENIED");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("fixture fetch failed"),
            "{body}"
        );
        assert_eq!(environment_egress_acquires(&fixture.app), 1);
        assert_eq!(fixture.check_runs(), 1);
        assert_eq!(fixture.fetch_runs(), 1);
        let log = fixture.log();
        assert!(
            log.contains("network rm --force factory-env-egress-1"),
            "{log}"
        );
        assert!(
            log.contains("--entrypoint=/home/factory/.nix-profile/bin/rm"),
            "{log}"
        );
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with("run ") && line.contains(" check --request "))
                .count(),
            1,
            "{log}"
        );
    }

    #[tokio::test]
    async fn environment_check_fetch_recovery_missing_egress_fails_closed_without_retry() {
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let request = environment_check_request_with_network(&workspace, &[]);
        let spec_sha = request.spec.spec_sha256.clone();
        let success = check_result_body(&spec_sha, "PASSED", 0, 0, "ok\n", "");
        let fixture = environment_check_recovery_test_app(
            ResourceOwner::Supervisor,
            request.clone(),
            cache_miss_check_result(),
            success,
            false,
            0,
        )
        .await;
        let response = check_environment(
            State(Arc::clone(&fixture.app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_NETWORK_DENIED");
        assert!(
            body["error"]
                .as_str()
                .unwrap()
                .contains("no allowlisted broker destinations"),
            "{body}"
        );
        assert_eq!(environment_egress_acquires(&fixture.app), 0);
        assert_eq!(fixture.check_runs(), 1);
        assert_eq!(fixture.fetch_runs(), 0);
        assert!(
            !fixture.directory.join("import-2.tar").exists(),
            "no fetch request may be staged without egress"
        );
        let log = fixture.log();
        assert!(!log.contains("network create"), "{log}");
        assert!(!log.contains(" fetch --request "), "{log}");
        assert!(!log.contains("request-fetch-recovery.json"), "{log}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn environment_check_cancellation_blocks_fetch_recovery() {
        let allowlist = ["https://cache.nixos.org/"];
        let workspace = format!("factory-ws-{}", uuid::Uuid::new_v4());
        let request = environment_check_request_with_network(&workspace, &allowlist);
        let spec_sha = request.spec.spec_sha256.clone();
        let success = check_result_body(&spec_sha, "PASSED", 0, 0, "ok\n", "");
        let fixture = environment_check_recovery_test_app(
            ResourceOwner::Supervisor,
            request.clone(),
            cache_miss_check_result(),
            success,
            false,
            1,
        )
        .await;
        set_fake_environment_egress(&fixture.app);
        let marker = fixture.directory.join("check-started");
        let task_app = Arc::clone(&fixture.app);
        let pending_request = request.clone();
        let pending = tokio::spawn(async move {
            check_environment(
                State(task_app),
                test_headers(ResourceOwner::Supervisor),
                Json(pending_request),
            )
            .await
        });
        let mut started = false;
        for _ in 0..100 {
            if marker.exists() {
                started = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            started,
            "the cache-miss check must start before cancellation"
        );
        let cancelled = cancel_environment_check(
            State(Arc::clone(&fixture.app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token: request.check_token.clone(),
            }),
        )
        .await;
        assert_eq!(cancelled.status(), StatusCode::OK);
        assert_eq!(
            environment_response_body(cancelled).await["cancelled"],
            true
        );
        let response = tokio::time::timeout(Duration::from_secs(10), pending)
            .await
            .expect("the cancelled check must finish")
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_CHECK_CANCELLED");
        assert_eq!(environment_egress_acquires(&fixture.app), 0);
        assert_eq!(fixture.check_runs(), 1);
        assert_eq!(fixture.fetch_runs(), 0);
        let log = fixture.log();
        assert!(!log.contains("network create"), "{log}");
        assert!(!log.contains(" fetch --request "), "{log}");
        assert!(!log.contains("request-fetch-recovery.json"), "{log}");
    }

    #[tokio::test]
    async fn environment_owner_is_distinct_and_generic_routes_are_refused() {
        let (app, _log, _result, _serial) = environment_test_app().await;
        let request = environment_request(EnvironmentBrokerOperation::Build);
        let supervisor = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request.clone()),
        )
        .await;
        assert_eq!(supervisor.status(), StatusCode::FORBIDDEN);

        let environment = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(environment.status(), StatusCode::OK);

        let volume = create_volume(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(NewVolume {
                volume: format!("factory-ws-{}", uuid::Uuid::new_v4()),
                workspace_id: "workspace-a".into(),
            }),
        )
        .await;
        assert_eq!(volume.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn environment_builder_allowlist_and_digest_are_exact() {
        let (app, _log, _result, _serial) = environment_test_app().await;
        let mut request = environment_request(EnvironmentBrokerOperation::Build);
        request.image = "localhost/other-builder:dev".into();
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_HASH_MISMATCH");

        app.set_environment_builder(EnvironmentBuilderRuntime::unavailable("not ready"));
        let request = environment_request(EnvironmentBrokerOperation::Build);
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_BUILDER_UNAVAILABLE");
    }

    #[tokio::test]
    async fn environment_resource_and_network_policy_fail_closed() {
        let (app, _log, _result, _serial) = environment_test_app().await;
        let mut request = environment_request(EnvironmentBrokerOperation::Build);
        request.plan.resources.cpu = 0;
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_RESOURCE_LIMIT");

        let mut request = environment_request(EnvironmentBrokerOperation::Build);
        request.plan.resources.disk_mib = 0;
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_RESOURCE_LIMIT");

        let mut request = environment_request(EnvironmentBrokerOperation::Build);
        request.plan.network.fetch_allowlist = vec!["http://insecure.invalid".into()];
        request
            .spec
            .as_mut()
            .unwrap()
            .network_policy
            .fetch_allowlist = vec!["http://insecure.invalid".into()];
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_NETWORK_DENIED");

        let mut request = environment_request(EnvironmentBrokerOperation::Build);
        request.plan.nix.sandbox.sandbox = false;
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_SANDBOX_DENIED");
    }

    #[tokio::test]
    async fn environment_build_returns_typed_receipt_and_uses_narrow_container_args() {
        let (app, log, _result, _serial) = environment_test_app().await;
        let request = environment_request(EnvironmentBrokerOperation::Build);
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["phase"], "BUILD");
        assert_eq!(body["cleanupConfirmed"], true);
        assert_eq!(body["receipt"]["status"], "SUCCEEDED");
        assert_eq!(body["receipt"]["specSha256"], TEST_SPEC_SHA);
        let log = std::fs::read_to_string(log).unwrap();
        assert!(log.contains("--network=none"), "{log}");
        assert!(log.contains("--read-only"), "{log}");
        assert!(log.contains("--cap-drop=all"), "{log}");
        assert!(log.contains("--security-opt=no-new-privileges"), "{log}");
        assert!(log.contains("--cpus=2"), "{log}");
        assert!(log.contains("--memory=4096m"), "{log}");
        assert!(log.contains("--pids-limit=512"), "{log}");
        assert!(log.contains("factory-env-ws-"), "{log}");
        assert!(log.contains("factory-env-cache-"), "{log}");
        assert!(!log.contains("--privileged"), "{log}");
        assert!(!log.contains("--network=host"), "{log}");
        assert!(!log.contains(":/workspace"), "{log}");
        assert!(!log.contains("GITHUB_TOKEN"), "{log}");
        assert!(!log.contains("OPENAI_API_KEY"), "{log}");
        assert!(log.contains("volume rm --force"), "{log}");
    }

    #[tokio::test]
    async fn environment_resolve_returns_plan_bound_lock_files() {
        let (app, _log, _result, _serial) = environment_test_app().await;
        let request = environment_request(EnvironmentBrokerOperation::Resolve);
        let response = resolve_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["phase"], "RESOLVE");
        assert_eq!(body["resolution"]["planSha256"], TEST_PLAN_SHA);
        assert_eq!(body["resolution"]["files"][0]["path"], "flake.lock");
    }

    #[tokio::test]
    async fn dropped_environment_resources_schedule_cleanup_without_the_http_task() {
        let directory =
            std::env::temp_dir().join(format!("factory-env-cancel-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s
' "$*" >> "{}"
case "$1" in
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
  volume)
    case "$2" in
      rm) exit 0 ;;
      exists) exit 1 ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        {
            let _resources = EnvironmentRunResources::new(Arc::clone(&app));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(log.contains("rm --force --time=0 factory-env-"), "{log}");
        assert!(log.contains("volume rm --force factory-env-ws-"), "{log}");
    }

    #[tokio::test]
    async fn environment_timeout_kills_and_removes_the_container() {
        let directory =
            std::env::temp_dir().join(format!("factory-env-timeout-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  run) sleep 5; exit 0 ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let plan_value = environment_plan();
        let plan: factory_native::planning::environment::EnvironmentPlan =
            serde_json::from_value(plan_value).unwrap();
        let result = run_environment_container(
            &app,
            TEST_BUILDER_IMAGE_ID,
            "factory-env-timeout",
            "none",
            None,
            &plan,
            Some(Instant::now() + Duration::from_millis(100)),
            "factory-env-ws-timeout",
            "factory-env-cache-timeout",
            "build",
            "request-build.json",
            false,
            None,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().code,
            "ENVIRONMENT_BUILD_TIMEOUT".to_owned()
        );
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("rm --force --time=0 factory-env-timeout"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn environment_container_without_aggregate_deadline_waits_for_controlled_child() {
        let directory =
            std::env::temp_dir().join(format!("factory-env-no-aggregate-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  run) sleep 2; exit 0 ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let plan_value = environment_plan();
        let plan: factory_native::planning::environment::EnvironmentPlan =
            serde_json::from_value(plan_value).unwrap();
        let started = Instant::now();
        let result = run_environment_container(
            &app,
            TEST_BUILDER_IMAGE_ID,
            "factory-env-no-aggregate",
            "none",
            None,
            &plan,
            None,
            "factory-env-ws-no-aggregate",
            "factory-env-cache-no-aggregate",
            "build",
            "request-build.json",
            false,
            None,
        )
        .await;
        assert!(result.is_ok(), "{result:?}");
        assert!(
            started.elapsed() >= Duration::from_millis(1_500),
            "the controlled child was not allowed to make progress"
        );
    }

    #[tokio::test]
    async fn closure_license_inventory_is_captured_before_cleanup_on_failure() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-inventory-capture-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let inventory = r#"{"expected":1,"observed":1,"violationCount":1,"ids":["python3@3.12.12"],"captureComplete":true}"#;
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case " $* " in
  *"/cache/closure-license-inventory.json"*) printf '%s' '{}'; exit 0 ;;
  *"/cache/resolve.log"*) printf '%s\n' 'resolve diagnostic log'; exit 0 ;;
  *"/cache/build.log"*) printf '%s\n' 'build diagnostic log'; exit 0 ;;
  *"/cache/check.log"*) printf '%s\n' 'check diagnostic log'; exit 0 ;;
esac
case "$1" in
  run)
    printf '%s\n' '{{"status":"FAILED","blocker":{{"code":"ENVIRONMENT_LICENSE_UNKNOWN","message":"Python-2.0"}}}}'
    exit 2
    ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
esac
exit 0
"#,
            log_path.display(),
            inventory
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let plan_value = environment_plan();
        let plan: factory_native::planning::environment::EnvironmentPlan =
            serde_json::from_value(plan_value).unwrap();
        let result = run_environment_container(
            &app,
            TEST_BUILDER_IMAGE_ID,
            "factory-env-inventory-capture",
            "none",
            None,
            &plan,
            None,
            "factory-env-ws-inventory-capture",
            "factory-env-cache-inventory-capture",
            "resolve",
            "request-resolve.json",
            false,
            None,
        )
        .await;
        let error = result.expect_err("the fixture failure must be returned");
        assert_eq!(error.code, "ENVIRONMENT_LICENSE_UNKNOWN");
        assert!(
            error.message.contains("closure-license-inventory"),
            "{}",
            error.message
        );
        assert!(
            error.message.contains("python3@3.12.12"),
            "{}",
            error.message
        );
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("/cache/closure-license-inventory.json"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn identity_facts_are_observed_with_fixed_nix_queries_and_signed() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-identity-facts-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let root = format!("/nix/store/{}-fixture-root", "c".repeat(32));
        let drv = format!("/nix/store/{}-fixture.drv", "d".repeat(32));
        let helper = format!("/nix/store/{}-helper.sh", "e".repeat(32));
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  image)
    if [ "$2" = "inspect" ]; then
      case "$4" in
        *source-digest*) printf '%s\t%s\t%s\n' "{}" "{}" "nix-devenv-environment-v1" ;;
        *) printf '%s\n' "{}" ;;
      esac
      exit 0
    fi
    ;;
  volume)
    case "$2" in
      create|import|rm) if [ "$2" = "import" ]; then cat >/dev/null; fi; exit 0 ;;
      exists) exit 1 ;;
      inspect) exit 1 ;;
    esac
    ;;
  run)
    case " $* " in
      *"readlink -f"*) printf '%s' "{}"; exit 0 ;;
      *"nix path-info --json --recursive --offline"*)
        printf '%s' '{{"{}":{{"narHash":"sha256-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=","deriver":"{}"}},"{}":{{"narHash":"sha256-AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=","deriver":null}}}}'
        exit 0
        ;;
      *"nix derivation show --offline"*)
        printf '%s' '{{"{}":{{"outputs":{{"out":{{"path":"{}"}}}}}}}}'
        exit 0
        ;;
    esac
    exit 0
    ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
esac
exit 0
"#,
            log_path.display(),
            TEST_BUILDER_IMAGE_ID,
            TEST_BUILDER_DIGEST,
            TEST_BUILDER_IMAGE_ID,
            root,
            root,
            drv,
            helper,
            drv,
            root,
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        app.set_environment_builder(EnvironmentBuilderRuntime::ready(
            TEST_BUILDER_IMAGE.into(),
            TEST_BUILDER_DIGEST.into(),
            TEST_BUILDER_IMAGE_ID.into(),
            "x86_64-linux".into(),
            "nix-devenv-environment-v1".into(),
        ));
        let mut request = environment_request(EnvironmentBrokerOperation::IdentityFacts);
        let challenge = IdentityFactsChallenge {
            operation_id: "identity-operation".into(),
            runtime_id: TEST_BUILDER_DIGEST.into(),
            nonce: "identity-nonce".into(),
            pin: request.plan.nix.nixpkgs.clone(),
            plan_sha256: request.plan.plan_sha256.clone(),
            spec_sha256: request
                .spec
                .as_ref()
                .expect("the identity request carries the frozen spec")
                .spec_sha256
                .clone(),
            mode: IdentityFactsMode::Enumerate,
            root: OperationRoot::Operation,
            questions: Vec::new(),
            stage: factory_native::planning::identity_facts::IdentityFactsStage::Spec,
            resolution_key: String::new(),
        };
        request.identity_facts = Some(challenge.clone());
        let response = identity_facts_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(request),
        )
        .await;
        let body = environment_response_body(response).await;
        assert_eq!(body["phase"], "IDENTITY_FACTS", "{body}");
        assert_eq!(body["cleanupConfirmed"], true);
        let receipt: IdentityFactsReceipt =
            serde_json::from_value(body["identityFacts"].clone()).unwrap();
        assert_eq!(receipt.envelope.manifest.fact_count, 2);
        assert_eq!(receipt.envelope.manifest.observed_root, root);
        assert_eq!(
            receipt.envelope.manifest.facts[0].deriver.as_deref(),
            Some(drv.as_str())
        );
        assert_eq!(receipt.envelope.manifest.facts[1].deriver, None);
        assert_eq!(
            receipt.envelope.manifest.facts[1].outputs,
            vec![helper.clone()]
        );
        factory_native::planning::identity_facts::verify(
            &receipt,
            TEST_ENVIRONMENT_TOKEN.as_bytes(),
            &challenge,
        )
        .expect("the broker receipt verifies with the environment bearer");
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("nix path-info --json --recursive --offline"),
            "{log}"
        );
        assert!(log.contains("nix derivation show --offline"), "{log}");
        assert!(!log.contains("--privileged"), "{log}");
        assert!(!log.contains("--network=host"), "{log}");
    }

    #[tokio::test]
    async fn environment_check_owner_separation_and_request_bounds() {
        let (app, _workspace, _log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(
                &valid_environment_execution().1.spec_sha256,
                "PASSED",
                0,
                0,
                "ok\n",
                "",
            ),
        )
        .await;
        let request = environment_check_request("not-a-volume");
        let unauthenticated = check_environment(
            State(Arc::clone(&app)),
            HeaderMap::new(),
            Json(request.clone()),
        )
        .await;
        assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);

        let provider = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Provider),
            Json(request.clone()),
        )
        .await;
        assert_eq!(provider.status(), StatusCode::FORBIDDEN);

        for owner in [
            ResourceOwner::Environment,
            ResourceOwner::Verifier,
            ResourceOwner::Supervisor,
        ] {
            let allowed = check_environment(
                State(Arc::clone(&app)),
                test_headers(owner),
                Json(request.clone()),
            )
            .await;
            assert_eq!(
                allowed.status(),
                StatusCode::BAD_REQUEST,
                "{owner:?} should pass authentication and fail on the invalid volume"
            );
        }

        let mut invalid =
            environment_check_request(&format!("factory-ws-{}", uuid::Uuid::new_v4()));
        invalid.check.timeout_secs = 1;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(invalid),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let mut invalid =
            environment_check_request(&format!("factory-ws-{}", uuid::Uuid::new_v4()));
        invalid.check.argv.clear();
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(invalid),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let mut invalid =
            environment_check_request(&format!("factory-ws-{}", uuid::Uuid::new_v4()));
        invalid.check.expect_exit = 9_999;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(invalid),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn environment_check_refuses_foreign_or_missing_workspace_volume() {
        let (app, workspace, _log, serial) = environment_check_test_app(
            ResourceOwner::Verifier,
            0,
            check_result_body(
                &valid_environment_execution().1.spec_sha256,
                "PASSED",
                0,
                0,
                "ok\n",
                "",
            ),
        )
        .await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CONFLICT);
        drop(serial);

        let script = r#"#!/bin/sh
case "$1" in
  image)
    if [ "$2" = "inspect" ]; then
      printf '%s\n' "sha256:2222222222222222222222222222222222222222222222222222222222222222"
      exit 0
    fi
    ;;
  volume)
    case "$2" in
      inspect) exit 1 ;;
      exists) exit 1 ;;
    esac
    ;;
esac
exit 0
"#;
        let (podman, _serial) = fake_podman(script).await;
        let missing_app = test_app(podman);
        missing_app.set_environment_builder(app.environment_builder());
        let response = check_environment(
            State(missing_app),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&format!(
                "factory-ws-{}",
                uuid::Uuid::new_v4()
            ))),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    }

    #[tokio::test]
    async fn environment_check_rejects_plan_spec_receipt_and_builder_mismatches() {
        let (app, workspace, _log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(
                &valid_environment_execution().1.spec_sha256,
                "PASSED",
                0,
                0,
                "ok\n",
                "",
            ),
        )
        .await;
        let mut request = environment_check_request(&workspace);
        request.plan.plan_sha256 = "0".repeat(64);
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_HASH_MISMATCH"
        );

        let mut request = environment_check_request(&workspace);
        request.spec.spec_sha256 = "0".repeat(64);
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_HASH_MISMATCH"
        );

        let mut request = environment_check_request(&workspace);
        request.receipt.spec_sha256 = "0".repeat(64);
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_HASH_MISMATCH"
        );

        let mut request = environment_check_request(&workspace);
        request.image = "localhost/other-builder:dev".into();
        request.plan.builder.image = request.image.clone();
        request.spec.builder_image = request.image.clone();
        request.receipt.builder_image = request.image.clone();
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(request),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_HASH_MISMATCH"
        );
    }

    #[tokio::test]
    async fn environment_check_success_returns_bounded_result_and_narrow_container_args() {
        let spec_sha = valid_environment_execution().1.spec_sha256;
        let (app, workspace, log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(&spec_sha, "PASSED", 0, 0, "checked ok\n", "warning\n"),
        )
        .await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["checkId"], "check-1");
        assert_eq!(body["specSha256"], spec_sha);
        assert_eq!(body["status"], "PASSED");
        assert_eq!(body["exitCode"], 0);
        assert_eq!(body["expectExit"], 0);
        assert_eq!(body["passed"], true);
        assert_eq!(body["cleanupConfirmed"], true);
        assert_eq!(body["durationMs"], 7);
        assert_eq!(body["stdout"], "checked ok\n");
        assert_eq!(body["stderr"], "warning\n");
        assert!(body["logs"].as_str().unwrap().contains("checked ok"));
        let log = std::fs::read_to_string(log).unwrap();
        assert!(log.contains("check --request /cache/request.json"), "{log}");
        assert!(log.contains("--network=none"), "{log}");
        assert!(log.contains("--read-only"), "{log}");
        assert!(log.contains("--cap-drop=all"), "{log}");
        assert!(log.contains("--security-opt=no-new-privileges"), "{log}");
        assert!(log.contains("--cpus=2"), "{log}");
        assert!(log.contains("--memory=4096m"), "{log}");
        assert!(log.contains("--pids-limit=512"), "{log}");
        assert!(
            log.contains(&format!("{workspace}:/inputs/workspace:ro")),
            "{log}"
        );
        assert!(log.contains(":/cache:rw"), "{log}");
        assert!(
            log.contains("FACTORY_ENVIRONMENT_BUILDER_SHARED_STORE=1"),
            "{log}"
        );
        assert!(!log.contains("--privileged"), "{log}");
        assert!(!log.contains("--network=host"), "{log}");
        assert!(!log.contains(":/workspace"), "{log}");
        assert!(!log.contains("OPENAI_API_KEY"), "{log}");
        assert!(log.contains("rm --force --time=0 factory-env-"), "{log}");
        assert!(
            !log.contains("volume rm --force factory-env-cache-"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn environment_check_failure_preserves_exit_code() {
        let (_, spec, _) = valid_environment_execution();
        let (app, workspace, _log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            1,
            check_result_body(
                &spec.spec_sha256,
                "FAILED",
                2,
                0,
                "compilation failed\n",
                "error[E0001]\n",
            ),
        )
        .await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = environment_response_body(response).await;
        assert_eq!(body["status"], "FAILED");
        assert_eq!(body["exitCode"], 2);
        assert_eq!(body["expectExit"], 0);
        assert_eq!(body["passed"], false);
        assert_eq!(body["stdout"], "compilation failed\n");
        assert_eq!(body["stderr"], "error[E0001]\n");
        assert_eq!(body["description"], "fixture environment check");
        let diagnostic = body["diagnostic"].as_str().unwrap();
        assert!(
            diagnostic.contains("fixture environment check"),
            "{diagnostic}"
        );
        assert!(diagnostic.contains("error[E0001]"), "{diagnostic}");
        assert!(diagnostic.chars().count() <= 1_400, "{diagnostic}");
    }

    #[test]
    fn check_diagnostic_is_description_first_and_bounded() {
        let diagnostic = bounded_check_diagnostic(
            "missing Delivery acceptance heading",
            1,
            0,
            "prefix\n\n  final stderr line  \n",
        );
        assert_eq!(
            diagnostic,
            "missing Delivery acceptance heading (exit 1, expected 0): final stderr line"
        );
        let long = bounded_check_diagnostic(&"d".repeat(5_000), 1, 0, &"e".repeat(5_000));
        assert!(long.chars().count() <= 1_400, "{}", long.chars().count());
        assert!(long.contains("exit 1"));
    }

    #[tokio::test]
    async fn environment_check_cancel_targets_only_an_active_owned_check() {
        let (_, spec, _) = valid_environment_execution();
        let (app, workspace, log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(&spec.spec_sha256, "PASSED", 0, 0, "ok\n", ""),
        )
        .await;
        let container = format!("factory-env-{}", uuid::Uuid::new_v4().simple());
        let check_token = uuid::Uuid::new_v4().to_string();
        assert!(
            app.active
                .register_check(&workspace, &container, &check_token)
        );

        let cancelled = cancel_environment_check(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token: check_token.clone(),
            }),
        )
        .await;
        let cancelled_status = cancelled.status();
        let body = environment_response_body(cancelled).await;
        assert_eq!(cancelled_status, StatusCode::OK, "{body}");
        assert_eq!(body["cancelled"], true);
        assert!(!app.active.is_active(&workspace));
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            log.contains(&format!("rm --force --time=0 {container}")),
            "{log}"
        );

        // A fresh token records a tombstone even though no container is
        // active; a later request carrying that token must still refuse.
        let empty = cancel_environment_check(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token: uuid::Uuid::new_v4().to_string(),
            }),
        )
        .await;
        assert_eq!(empty.status(), StatusCode::OK);
        assert_eq!(environment_response_body(empty).await["cancelled"], true);
    }

    #[tokio::test]
    async fn delayed_cancellation_a_cannot_cancel_active_check_b() {
        let (_, spec, _) = valid_environment_execution();
        let (app, workspace, log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(&spec.spec_sha256, "PASSED", 0, 0, "ok\n", ""),
        )
        .await;
        let token_a = uuid::Uuid::new_v4().to_string();
        let token_b = uuid::Uuid::new_v4().to_string();
        let container_b = format!("factory-env-{}", uuid::Uuid::new_v4().simple());
        assert!(
            app.active
                .register_check(&workspace, &container_b, &token_b)
        );

        let stale = cancel_environment_check(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token: token_a.clone(),
            }),
        )
        .await;
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        let body = environment_response_body(stale).await;
        assert_eq!(body["cancelled"], false);
        assert_eq!(body["state"], "TOKEN_MISMATCH");
        assert!(app.active.is_active(&workspace));
        let invocations = std::fs::read_to_string(&log).unwrap();
        assert!(
            !invocations
                .lines()
                .any(|line| line.contains(&format!("rm --force --time=0 {container_b}"))),
            "a stale token must not remove another check's container: {invocations}"
        );
        assert!(
            !app.check_cancellations.is_cancelled(&token_a, &workspace),
            "a stale mismatch must not record a tombstone"
        );

        let matching = cancel_environment_check(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token: token_b.clone(),
            }),
        )
        .await;
        assert_eq!(matching.status(), StatusCode::OK);
        assert_eq!(environment_response_body(matching).await["cancelled"], true);
        assert!(!app.active.is_active(&workspace));
        let invocations = std::fs::read_to_string(&log).unwrap();
        assert!(
            invocations
                .lines()
                .any(|line| line.contains(&format!("rm --force --time=0 {container_b}"))),
            "the matching token must remove its own container: {invocations}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancellation_tombstone_prevents_a_delayed_check_from_starting() {
        let (_, spec, _) = valid_environment_execution();
        let (app, workspace, log, _serial) = environment_check_test_app_with_delay(
            ResourceOwner::Supervisor,
            0,
            check_result_body(&spec.spec_sha256, "PASSED", 0, 0, "ok\n", ""),
            3_000,
        )
        .await;
        let request = environment_check_request(&workspace);
        let check_token = request.check_token.clone();
        let marker = log.parent().unwrap().join("validation-started");
        let task_app = Arc::clone(&app);
        let pending = tokio::spawn(async move {
            check_environment(
                State(task_app),
                test_headers(ResourceOwner::Supervisor),
                Json(request),
            )
            .await
        });
        let mut started = false;
        for _ in 0..100 {
            if marker.exists() {
                started = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(started, "the delayed validation must start");

        // The check is still inside broker validation and has not registered
        // an active container yet. The tombstone must still cancel it.
        let cancelled = cancel_environment_check(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(EnvironmentCheckCancelRequest {
                workspace_volume: workspace.clone(),
                check_token,
            }),
        )
        .await;
        assert_eq!(cancelled.status(), StatusCode::OK);
        let body = environment_response_body(cancelled).await;
        assert_eq!(body["cancelled"], true);

        let response = tokio::time::timeout(Duration::from_secs(10), pending)
            .await
            .expect("the delayed check must finish after cancellation")
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = environment_response_body(response).await;
        assert_eq!(body["code"], "ENVIRONMENT_CHECK_CANCELLED");
        assert!(!app.active.is_active(&workspace));
        let invocations = std::fs::read_to_string(&log).unwrap();
        assert!(
            !invocations.lines().any(|line| line.starts_with("run ")),
            "the revoked check must never create or run a container: {invocations}"
        );
    }

    #[tokio::test]
    async fn environment_check_rejects_a_fabricated_passed_status() {
        let (_, spec, _) = valid_environment_execution();
        let (app, workspace, _log, _serial) = environment_check_test_app(
            ResourceOwner::Supervisor,
            0,
            check_result_body(&spec.spec_sha256, "PASSED", 1, 0, "bad\n", ""),
        )
        .await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_BUILD_FAILED"
        );
    }

    #[tokio::test]
    async fn environment_check_resource_limit_purges_the_per_spec_cache() {
        let result = json!({
            "schemaVersion": 1,
            "status": "FAILED",
            "error": {
                "code": "ENVIRONMENT_RESOURCE_LIMIT",
                "message": "the environment check exceeded the frozen disk bound"
            },
            "durationMs": 3,
            "createdAt": "2026-11-11T00:00:00Z"
        });
        let (app, workspace, log, _serial) =
            environment_check_test_app(ResourceOwner::Supervisor, 0, result).await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_RESOURCE_LIMIT"
        );
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            log.contains("volume rm --force factory-env-cache-"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn environment_build_resource_limit_purges_the_per_spec_cache() {
        let (app, log, result_path, _serial) = environment_test_app().await;
        let mut receipt = environment_receipt();
        receipt["status"] = json!("FAILED");
        receipt["blockers"] = json!([{
            "code": "ENVIRONMENT_RESOURCE_LIMIT",
            "message": "the environment build exceeded the frozen disk bound"
        }]);
        std::fs::write(&result_path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(environment_request(EnvironmentBrokerOperation::Build)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_RESOURCE_LIMIT"
        );
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            log.contains("volume rm --force factory-env-cache-"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn environment_build_memory_resource_limit_keeps_the_per_spec_cache() {
        let (app, log, result_path, _serial) = environment_test_app().await;
        let mut receipt = environment_receipt();
        receipt["status"] = json!("FAILED");
        receipt["blockers"] = json!([{
            "code": "ENVIRONMENT_RESOURCE_LIMIT",
            "message": "the environment build exceeded its memory bound"
        }]);
        std::fs::write(&result_path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let response = build_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Environment),
            Json(environment_request(EnvironmentBrokerOperation::Build)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_RESOURCE_LIMIT"
        );
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            !log.contains("volume rm --force factory-env-cache-"),
            "a memory resource failure must not purge reusable cache: {log}"
        );
    }

    #[tokio::test]
    async fn environment_check_memory_resource_limit_keeps_the_per_spec_cache() {
        let result = json!({
            "schemaVersion": 1,
            "status": "FAILED",
            "error": {
                "code": "ENVIRONMENT_RESOURCE_LIMIT",
                "message": "the environment check exceeded its memory bound"
            },
            "durationMs": 3,
            "createdAt": "2026-11-11T00:00:00Z"
        });
        let (app, workspace, log, _serial) =
            environment_check_test_app(ResourceOwner::Supervisor, 0, result).await;
        let response = check_environment(
            State(Arc::clone(&app)),
            test_headers(ResourceOwner::Supervisor),
            Json(environment_check_request(&workspace)),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            environment_response_body(response).await["code"],
            "ENVIRONMENT_RESOURCE_LIMIT"
        );
        let log = std::fs::read_to_string(log).unwrap();
        assert!(
            !log.contains("volume rm --force factory-env-cache-"),
            "a memory resource failure must not purge reusable cache: {log}"
        );
    }

    #[tokio::test]
    async fn failed_cache_purge_quarantines_the_cache_and_refuses_reuse() {
        let directory =
            std::env::temp_dir().join(format!("factory-env-quarantine-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  volume)
    case "$2" in
      rm) exit 1 ;;
      exists)
        case "$3" in
          *-quarantine) exit 1 ;;
          *) exit 0 ;;
        esac
        ;;
      inspect) printf '%s\n' '[{{"Name":"cache","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment","io.software-factory.workspace":"spec"}}}}]' ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let cache = format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple());
        expect_volume(&cache, FakeExistence::Present);
        let error = purge_environment_cache(&app, &cache)
            .await
            .expect_err("failed removal must be quarantined and returned");
        assert!(error.contains("quarantined"), "{error}");
        assert!(app.environment_cache_quarantine.is_blocked(&cache));
        let ledger = std::fs::read_to_string(&app.environment_cache_quarantine.path).unwrap();
        assert!(ledger.contains(&cache), "{ledger}");
        let refusal = create_environment_volume(&app, &cache, "spec", true)
            .await
            .expect_err("a quarantined cache must not be reused");
        assert_eq!(refusal.code, "ENVIRONMENT_BUILDER_UNAVAILABLE");
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(log.contains("volume rm --force"), "{log}");
        assert!(!log.contains("volume create"), "{log}");
    }

    #[tokio::test]
    async fn failed_quarantine_ledger_denies_all_cache_reuse() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-quarantine-ledger-failure-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  volume)
    case "$2" in
      rm) exit 1 ;;
      exists)
        case "$3" in
          *-quarantine) exit 1 ;;
          *) exit 0 ;;
        esac
        ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let mut app = Arc::try_unwrap(test_app(podman)).ok().unwrap();
        let blocker = directory.join("not-a-directory");
        std::fs::write(&blocker, b"blocker").unwrap();
        app.environment_cache_quarantine = Arc::new(EnvironmentCacheQuarantine::load(
            blocker.join("ledger.json"),
        ));
        let app = Arc::new(app);
        let cache = format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple());
        expect_volume(&cache, FakeExistence::Present);
        let error = purge_environment_cache(&app, &cache)
            .await
            .expect_err("failed removal and ledger write must fail closed");
        assert!(error.contains("quarantine failed"), "{error}");
        assert!(app.environment_cache_quarantine.reuse_denied());
        let refusal = create_environment_volume(&app, &cache, "spec", true)
            .await
            .expect_err("all cache reuse must be denied");
        assert_eq!(refusal.code, "ENVIRONMENT_BUILDER_UNAVAILABLE");
    }

    async fn bound_cache_fixture(
        rm_exit: u8,
    ) -> (
        Arc<App>,
        Vec<String>,
        String,
        PathBuf,
        tokio::sync::MutexGuard<'static, ()>,
    ) {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-bound-failure-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let caches = (0..9)
            .map(|_| format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple()))
            .collect::<Vec<_>>();
        let keep = format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple());
        let inventory = caches
            .iter()
            .enumerate()
            .map(|(index, name)| {
                json!({
                    "Name": name,
                    "CreatedAt": format!("2026-01-01T00:00:{index:02}Z"),
                    "Labels": {
                        "io.software-factory.managed": "true",
                        "io.software-factory.owner": "environment",
                        "io.software-factory.environment-cache": "true"
                    }
                })
            })
            .collect::<Vec<_>>();
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
if [ "$1" = "volume" ] && [ "$2" = "ls" ]; then
  printf '%s\n' '{}'
  exit 0
fi
if [ "$1" = "volume" ] && [ "$2" = "rm" ]; then
  exit {rm_exit}
fi
exit 1
"#,
            log_path.display(),
            serde_json::to_string(&inventory).unwrap()
        );
        let (podman, serial) = fake_podman(&script).await;
        let app = test_app(podman);
        (app, caches, keep, log_path, serial)
    }

    #[tokio::test]
    async fn bound_environment_caches_quarantines_unconfirmed_evictions() {
        let (app, caches, keep, log_path, _serial) = bound_cache_fixture(1).await;
        for cache in &caches {
            expect_volume(cache, FakeExistence::Present);
        }
        let error = bound_environment_caches(&app, &keep)
            .await
            .expect_err("a failed removal must fail closed");
        assert_eq!(error.code, "ENVIRONMENT_BUILDER_UNAVAILABLE");
        assert!(app.environment_cache_quarantine.is_blocked(&caches[0]));
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(log.contains("volume rm --force"), "{log}");
    }

    #[tokio::test]
    async fn bound_environment_caches_quarantines_when_api_still_reports_present() {
        let (app, caches, keep, _log_path, _serial) = bound_cache_fixture(0).await;
        for cache in &caches {
            expect_volume(cache, FakeExistence::Present);
        }
        let error = bound_environment_caches(&app, &keep)
            .await
            .expect_err("a successful CLI exit with a present volume must fail closed");
        assert_eq!(error.code, "ENVIRONMENT_BUILDER_UNAVAILABLE");
        assert!(app.environment_cache_quarantine.is_blocked(&caches[0]));
    }

    #[tokio::test]
    async fn bound_environment_caches_succeeds_when_api_confirms_absent() {
        let (app, caches, keep, _log_path, _serial) = bound_cache_fixture(0).await;
        for cache in &caches {
            expect_volume(cache, FakeExistence::Absent);
        }
        bound_environment_caches(&app, &keep)
            .await
            .expect("a confirmed absent volume must allow eviction");
    }

    #[tokio::test]
    async fn quarantine_blocks_do_not_create_marker_volumes() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-quarantine-markers-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  volume)
    case "$2" in
      rm) exit 1 ;;
      exists)
        case "$3" in
          *-quarantine) exit 1 ;;
          *) exit 0 ;;
        esac
        ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        for _ in 0..3u8 {
            let cache = format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple());
            expect_volume(&cache, FakeExistence::Present);
            assert!(purge_environment_cache(&app, &cache).await.is_err());
        }
        let entries = app.environment_cache_quarantine.entries();
        assert_eq!(entries.len(), 3, "{entries:?}");
        let ledger = std::fs::read_to_string(&app.environment_cache_quarantine.path).unwrap();
        let parsed: Vec<String> = serde_json::from_str(&ledger).unwrap();
        assert_eq!(parsed, entries);
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(!log.contains("volume create"), "{log}");
    }

    #[test]
    fn quarantine_ledger_is_loaded_and_unknown_entries_are_ignored() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-quarantine-load-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ledger.json");
        let cache = format!("factory-env-cache-{}", "c".repeat(32));
        std::fs::write(
            &path,
            serde_json::to_vec(&vec![cache.clone(), "unrelated".to_owned()]).unwrap(),
        )
        .unwrap();
        let ledger = EnvironmentCacheQuarantine::load(path);
        assert!(ledger.is_blocked(&cache));
        assert!(!ledger.is_blocked("unrelated"));
        assert!(!ledger.reuse_denied());
    }

    #[tokio::test]
    async fn startup_epoch_sweep_evicts_previous_caches() {
        let directory =
            std::env::temp_dir().join(format!("factory-env-epoch-sweep-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  volume)
    case "$2" in
      ls) printf '%s\n' '[{{"Name":"factory-env-cache-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment"}}}}]' ; exit 0 ;;
      rm) exit 0 ;;
      exists) exit 1 ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert_eq!(app.sweep_environment_caches().await.unwrap(), 1);
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("volume rm --force factory-env-cache-"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn startup_epoch_sweep_removes_leftover_environment_containers() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-container-sweep-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  ps) printf '%s\n' 'factory-env-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'; exit 0 ;;
  rm) exit 0 ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert_eq!(app.sweep_environment_containers().await.unwrap(), 1);
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(log.contains("rm --force --time=0 factory-env-"), "{log}");
    }

    #[tokio::test]
    async fn startup_epoch_sweep_removes_leftover_provider_containers() {
        let directory = std::env::temp_dir().join(format!(
            "factory-provider-container-sweep-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  ps) printf '%s\n' 'factory-provider-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'; exit 0 ;;
  rm) exit 0 ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        assert_eq!(app.sweep_provider_containers().await.unwrap(), 1);
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("label=io.software-factory.owner=provider"),
            "{log}"
        );
        assert!(
            log.contains("rm --force --time=0 factory-provider-"),
            "{log}"
        );
    }

    #[tokio::test]
    async fn restart_epoch_sweep_prevents_reuse_after_ledger_write_failure() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-restart-quarantine-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let cache = format!("factory-env-cache-{}", uuid::Uuid::new_v4().simple());
        let marker = directory.join("cache-volume");
        let fail_rm = directory.join("fail-rm");
        std::fs::write(&marker, b"present").unwrap();
        std::fs::write(&fail_rm, b"fail").unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  volume)
    case "$2" in
      ls)
        if [ -f "{}" ]; then
          printf '%s\n' '[{{"Name":"{}","Labels":{{"io.software-factory.managed":"true","io.software-factory.owner":"environment"}}}}]'
        else
          printf '%s\n' '[]'
        fi
        exit 0
        ;;
      rm)
        if [ -f "{}" ]; then exit 1; fi
        rm -f "{}"
        exit 0
        ;;
      exists)
        if [ -f "{}" ]; then exit 0; else exit 1; fi
        ;;
      inspect) exit 1 ;;
      create) exit 0 ;;
    esac
    ;;
esac
exit 0
"#,
            log_path.display(),
            marker.display(),
            cache,
            fail_rm.display(),
            marker.display(),
            marker.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        expect_volume(&cache, FakeExistence::File(marker.clone()));
        let mut first = Arc::try_unwrap(test_app(podman.clone())).ok().unwrap();
        let blocker = directory.join("not-a-directory");
        std::fs::write(&blocker, b"blocker").unwrap();
        first.environment_cache_quarantine = Arc::new(EnvironmentCacheQuarantine::load(
            blocker.join("ledger.json"),
        ));
        let first = Arc::new(first);
        assert!(
            purge_environment_cache(&first, &cache).await.is_err(),
            "failed removal and ledger write must fail closed"
        );
        std::fs::remove_file(&fail_rm).unwrap();

        // Simulate a broker restart with a fresh ledger and the same engine.
        let second = test_app(podman);
        assert_eq!(second.sweep_environment_caches().await.unwrap(), 1);
        assert!(!marker.exists(), "previous-epoch cache must be evicted");
        second.environment_cache_quarantine.clear_all().unwrap();
        let ledger = std::fs::read_to_string(&second.environment_cache_quarantine.path).unwrap();
        assert_eq!(ledger, "[]");
        assert!(!second.environment_cache_quarantine.is_blocked(&cache));
    }

    #[test]
    fn quarantine_ledger_is_bounded_and_pruned() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-quarantine-bound-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ledger.json");
        let ledger = EnvironmentCacheQuarantine::load_with_limit(path.clone(), 2);
        assert!(
            ledger
                .block(&format!("factory-env-cache-{:032x}", 1))
                .is_ok()
        );
        assert!(
            ledger
                .block(&format!("factory-env-cache-{:032x}", 2))
                .is_ok()
        );
        let error = ledger
            .block(&format!("factory-env-cache-{:032x}", 3))
            .expect_err("ledger must have a hard entry bound");
        assert!(error.contains("capacity"), "{error}");
        assert!(ledger.reuse_denied());

        let pruned = EnvironmentCacheQuarantine::load_with_limit(path.clone(), 2);
        pruned.clear_all().unwrap();
        assert!(
            pruned
                .block(&format!("factory-env-cache-{:032x}", 4))
                .is_ok()
        );
        pruned.clear_all().unwrap();
        assert!(!pruned.is_blocked(&format!("factory-env-cache-{:032x}", 4)));
        let ledger = std::fs::read_to_string(path).unwrap();
        assert_eq!(ledger, "[]");
    }

    #[tokio::test]
    async fn environment_check_timeout_kills_and_removes_the_container() {
        let directory = std::env::temp_dir().join(format!(
            "factory-env-check-timeout-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let log_path = directory.join("podman.log");
        let script = format!(
            r#"#!/bin/sh
printf '%s\n' "$*" >> "{}"
case "$1" in
  run) sleep 5; exit 0 ;;
  rm) exit 0 ;;
  container) [ "$2" = "exists" ] && exit 1 ;;
esac
exit 0
"#,
            log_path.display()
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let plan = valid_environment_execution().0;
        let result = run_environment_container(
            &app,
            TEST_BUILDER_IMAGE_ID,
            "factory-env-check-timeout",
            "none",
            None,
            &plan,
            Some(Instant::now() + Duration::from_millis(100)),
            "factory-env-ws-timeout",
            "factory-env-cache-timeout",
            "check",
            "request.json",
            true,
            None,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(
            result.unwrap_err().code,
            "ENVIRONMENT_BUILD_TIMEOUT".to_owned()
        );
        let log = std::fs::read_to_string(log_path).unwrap();
        assert!(
            log.contains("rm --force --time=0 factory-env-check-timeout"),
            "{log}"
        );
    }

    #[test]
    fn broker_mount_inspection_requires_exact_named_volumes_and_runtime_files() {
        let id = "a".repeat(64);
        let valid = json!([{
            "Id": id,
            "HostsPath": format!("/run/containers/storage/vfs-containers/{id}/userdata/hosts"),
            "HostnamePath": format!("/run/containers/storage/vfs-containers/{id}/userdata/hostname"),
            "ResolvConfPath": "",
            "HostConfig": {"NetworkMode": "none"},
            "Mounts": [
                {"Type": "volume", "Name": "ws", "Destination": "/inputs/workspace", "RW": false},
                {"Type": "volume", "Name": "cache", "Destination": "/cache", "RW": true},
                {"Type": "volume", "Name": ENVIRONMENT_NIX_STORE_VOLUME, "Destination": "/nix", "RW": true}
            ]
        }]);
        inspect_mounts_are_broker_managed(&valid, "ws", "cache").unwrap();

        let mut bridge = valid.clone();
        bridge[0]["HostConfig"]["NetworkMode"] = json!("bridge");
        assert!(inspect_mounts_are_broker_managed(&bridge, "ws", "cache").is_err());

        let mut resolv = valid.clone();
        resolv[0]["ResolvConfPath"] = json!(format!(
            "/run/containers/storage/vfs-containers/{id}/userdata/resolv.conf"
        ));
        inspect_mounts_are_broker_managed(&resolv, "ws", "cache").unwrap();

        let mut wrong_resolv = valid.clone();
        wrong_resolv[0]["ResolvConfPath"] = json!(format!(
            "/run/containers/storage/vfs-containers/{}/userdata/resolv.conf",
            "b".repeat(64)
        ));
        assert!(inspect_mounts_are_broker_managed(&wrong_resolv, "ws", "cache").is_err());

        let mut wrong_name = valid.clone();
        wrong_name[0]["Mounts"][1]["Name"] = json!("other");
        assert!(inspect_mounts_are_broker_managed(&wrong_name, "ws", "cache").is_err());

        let mut extra = valid.clone();
        extra[0]["Mounts"]
            .as_array_mut()
            .expect("mounts")
            .push(json!({"Type": "bind", "Name": "", "Destination": "/etc/hosts", "RW": false}));
        assert!(inspect_mounts_are_broker_managed(&extra, "ws", "cache").is_err());

        let mut wrong_rw = valid.clone();
        wrong_rw[0]["Mounts"][0]["RW"] = json!(true);
        assert!(inspect_mounts_are_broker_managed(&wrong_rw, "ws", "cache").is_err());

        let mut wrong_host = valid.clone();
        wrong_host[0]["HostsPath"] = json!(format!(
            "/run/containers/storage/vfs-containers/{}/userdata/hosts",
            "b".repeat(64)
        ));
        assert!(inspect_mounts_are_broker_managed(&wrong_host, "ws", "cache").is_err());

        let mut missing = valid.clone();
        missing[0]["Mounts"].as_array_mut().expect("mounts").pop();
        assert!(inspect_mounts_are_broker_managed(&missing, "ws", "cache").is_err());
    }

    #[tokio::test]
    async fn generic_check_image_accepts_only_an_exact_inspected_digest() {
        let image_id = format!("sha256:{}", "9".repeat(64));
        let digest = format!("sha256:{}", "8".repeat(64));
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "image" ] && [ "$2" = "inspect" ]; then
  printf '%s\t%s\t%s\n' "{}" "{}" ""
  exit 0
fi
exit 1
"#,
            image_id, digest
        );
        let (podman, _serial) = fake_podman(&script).await;
        let app = test_app(podman);
        let resolved = resolve_run_image(&app, &format!("test/image:1@{digest}"))
            .await
            .unwrap();
        assert_eq!(resolved, image_id);
        let rejected =
            resolve_run_image(&app, &format!("test/image:1@sha256:{}", "7".repeat(64))).await;
        assert!(rejected.is_err());
        let unlisted = resolve_run_image(&app, &format!("other/image:1@{digest}")).await;
        assert!(unlisted.is_err());
    }

    #[tokio::test]
    async fn concurrent_environment_builds_use_distinct_volumes() {
        let (app, log, _result, _serial) = environment_test_app().await;
        let first = environment_request(EnvironmentBrokerOperation::Build);
        let second = environment_request(EnvironmentBrokerOperation::Build);
        let (left, right) = tokio::join!(
            build_environment(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Environment),
                Json(first),
            ),
            build_environment(
                State(Arc::clone(&app)),
                test_headers(ResourceOwner::Environment),
                Json(second),
            )
        );
        assert_eq!(left.status(), StatusCode::OK);
        assert_eq!(right.status(), StatusCode::OK);
        let log = std::fs::read_to_string(log).unwrap();
        let workspaces = log
            .match_indices("factory-env-ws-")
            .map(|(index, _)| {
                let rest = &log[index..];
                let end = rest
                    .find(|character: char| {
                        !(character.is_ascii_alphanumeric() || character == '-' || character == '_')
                    })
                    .unwrap_or(rest.len());
                &rest[..end]
            })
            .collect::<BTreeSet<_>>();
        assert!(workspaces.len() >= 2, "{log}");
    }
}

#[cfg(test)]
mod secure_identity_negative_tests {
    use super::*;
    use factory_native::planning::identity_facts::{
        IDENTITY_FACTS_CONTEXT, IDENTITY_FACTS_SCHEMA_VERSION, IdentityFact,
        IdentityFactsChallenge, IdentityFactsEnvelope, IdentityFactsManifest, IdentityFactsMode,
        IdentityFactsReceipt, IdentityFactsStage, OperationRoot, RealisationObservation,
        closure_manifest_sha256, sign, verify,
    };

    fn challenge() -> IdentityFactsChallenge {
        IdentityFactsChallenge {
            operation_id: "environment-identity:test".into(),
            runtime_id: "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                .into(),
            nonce: "identity-facts:test".into(),
            pin: "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d".into(),
            plan_sha256: "a".repeat(64),
            spec_sha256: "b".repeat(64),
            mode: IdentityFactsMode::Enumerate,
            root: OperationRoot::Operation,
            questions: Vec::new(),
            stage: IdentityFactsStage::Spec,
            resolution_key: String::new(),
        }
    }

    fn observation(store_path: &str) -> RealisationObservation {
        RealisationObservation {
            schema_version: 1,
            plan_sha256: "a".repeat(64),
            spec_sha256: "b".repeat(64),
            store_path: store_path.into(),
            closure_manifest_sha256: "c".repeat(64),
            status: "REALISED".into(),
        }
    }

    #[test]
    fn forged_realisation_roots_or_bindings_are_refused() {
        assert!(
            observation("/tmp/not-a-store")
                .validate_for(&"a".repeat(64), Some(&"b".repeat(64)))
                .is_err()
        );
        assert!(
            observation("/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1")
                .validate_for(&"0".repeat(64), Some(&"b".repeat(64)))
                .is_err()
        );
        assert!(
            observation("/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1")
                .validate_for(&"a".repeat(64), Some(&"0".repeat(64)))
                .is_err()
        );
        assert!(
            observation("/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1")
                .validate_for(&"a".repeat(64), Some(&"b".repeat(64)))
                .is_ok()
        );
    }

    #[test]
    fn a_tampered_broker_receipt_is_refused() {
        let fact = IdentityFact {
            store_path: "/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".into(),
            deriver: Some("/nix/store/frkdwgpbgh17hz57giw5rm3bs8bsflfb-ed-1.21.1.drv".into()),
            nar_hash: "sha256-humgomxjPuMnaa5VWRl8ondk5lDth9N3px977TJOpG4=".into(),
            outputs: vec!["/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".into()],
        };
        let manifest = IdentityFactsManifest {
            observed_root: fact.store_path.clone(),
            facts: vec![fact],
            fact_count: 1,
            closure_manifest_sha256: closure_manifest_sha256(&[IdentityFact {
                store_path: "/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".into(),
                deriver: Some("/nix/store/frkdwgpbgh17hz57giw5rm3bs8bsflfb-ed-1.21.1.drv".into()),
                nar_hash: "sha256-humgomxjPuMnaa5VWRl8ondk5lDth9N3px977TJOpG4=".into(),
                outputs: vec!["/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".into()],
            }]),
            truncated: false,
        };
        let envelope = IdentityFactsEnvelope {
            schema_version: IDENTITY_FACTS_SCHEMA_VERSION,
            context: IDENTITY_FACTS_CONTEXT.into(),
            challenge: challenge(),
            manifest,
        };
        let signature = sign(&envelope, b"test-bearer").expect("sign");
        let mut tampered = IdentityFactsReceipt {
            envelope: envelope.clone(),
            signature,
        };
        tampered.signature = "0".repeat(64);
        assert!(verify(&tampered, b"test-bearer", &challenge()).is_err());
        let valid = IdentityFactsReceipt {
            envelope: envelope.clone(),
            signature: sign(&envelope, b"test-bearer").unwrap(),
        };
        assert!(verify(&valid, b"test-bearer", &challenge()).is_ok());
    }
    #[tokio::test]
    async fn failure_body_has_no_builder_manifest_channel() {
        let response = EnvironmentBrokerFailure::new(
            "ENVIRONMENT_LICENSE_UNKNOWN",
            "the exact licence blocker",
        )
        .response();
        let body = axum::body::to_bytes(response.into_body(), 16 * 1024)
            .await
            .unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("ENVIRONMENT_LICENSE_UNKNOWN"));
        assert!(!body.contains("identityFactsManifest"));
        assert!(!body.contains("sourceInOutputInputDrvs"));
        assert!(!body.contains("signatureValid"));
    }

    struct FixedQueryRunner {
        calls: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        root: String,
        drv: String,
    }

    impl factory_native::runtime_broker::IdentityFactsCommandRunner for FixedQueryRunner {
        fn run_identity_command<'a>(
            &'a self,
            args: Vec<String>,
            _operation: &'a str,
            _limit: usize,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>
        {
            self.calls.lock().unwrap().push(args.clone());
            let root = self.root.clone();
            let drv = self.drv.clone();
            Box::pin(async move {
                let command = args.join(" ");
                if command.contains("path-info") {
                    Ok(serde_json::to_vec(&serde_json::json!({
                        root.clone(): {
                            "narHash": "sha256-humgomxjPuMnaa5VWRl8ondk5lDth9N3px977TJOpG4=",
                            "narSize": 1,
                            "deriver": drv,
                            "references": [],
                        }
                    }))
                    .unwrap())
                } else if command.contains("derivation show") {
                    Ok(serde_json::to_vec(&serde_json::json!({
                        drv.clone(): {"outputs": {"out": {"path": root}}}
                    }))
                    .unwrap())
                } else {
                    Err("unexpected fixed query".into())
                }
            })
        }
    }

    #[tokio::test]
    async fn realisation_pointer_fallback_reobserves_or_fails_closed() {
        let root = "/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".to_string();
        let drv = "/nix/store/frkdwgpbgh17hz57giw5rm3bs8bsflfb-ed-1.21.1.drv".to_string();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let runner = FixedQueryRunner {
            calls: calls.clone(),
            root: root.clone(),
            drv: drv.clone(),
        };
        let valid = serde_json::to_vec(&observation(&root)).unwrap();
        let manifest = reobserve_from_realisation_pointer(
            &runner,
            "image",
            "cache",
            &challenge(),
            &"b".repeat(64),
            &valid,
        )
        .await
        .expect("valid pointer re-observed");
        assert_eq!(manifest.observed_root, root);
        assert_eq!(calls.lock().unwrap().len(), 2);

        for bytes in [
            b"".to_vec(),
            b"{".to_vec(),
            serde_json::to_vec(&observation("/tmp/not-a-store")).unwrap(),
            serde_json::to_vec(&{
                let mut value = observation(&root);
                value.plan_sha256 = "0".repeat(64);
                value
            })
            .unwrap(),
            serde_json::to_vec(&{
                let mut value = observation(&root);
                value.spec_sha256 = "0".repeat(64);
                value
            })
            .unwrap(),
        ] {
            let before = calls.lock().unwrap().len();
            assert!(
                reobserve_from_realisation_pointer(
                    &runner,
                    "image",
                    "cache",
                    &challenge(),
                    &"b".repeat(64),
                    &bytes,
                )
                .await
                .is_err()
            );
            assert_eq!(
                calls.lock().unwrap().len(),
                before,
                "no fixed query on a refused pointer"
            );
        }
    }

    #[tokio::test]
    async fn broker_fixed_queries_are_the_only_manifest_producer() {
        let root = "/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1".to_string();
        let drv = "/nix/store/frkdwgpbgh17hz57giw5rm3bs8bsflfb-ed-1.21.1.drv".to_string();
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let runner = FixedQueryRunner {
            calls: calls.clone(),
            root: root.clone(),
            drv: drv.clone(),
        };
        let manifest = factory_native::runtime_broker::observe_identity_facts_with_root(
            &runner,
            "image",
            "cache",
            "store",
            &challenge(),
            &root,
        )
        .await
        .expect("fixed query manifest");
        assert_eq!(manifest.observed_root, root);
        assert_eq!(manifest.facts.len(), 1);
        assert_eq!(manifest.facts[0].deriver.as_deref(), Some(drv.as_str()));
        let recorded = calls.lock().unwrap().clone();
        assert!(
            recorded
                .iter()
                .any(|args| args.join(" ").contains("path-info") && args.contains(&root))
        );
        assert!(
            recorded
                .iter()
                .any(|args| args.join(" ").contains("derivation show"))
        );
    }
}
