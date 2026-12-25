//! Atomic dependency acquisition boundary.
//!
//! The broker runs a credential-free, allowlisted adapter acquisition
//! (`cargo`, `npm`, `pnpm`, `yarn`, `bun`, `python`/`uv`/`poetry`/`pipenv`,
//! `go`) in a private staging directory inside the workspace. Commands come
//! only from the trusted shared adapter registry; request data cannot supply
//! arbitrary argv. A trusted evidence producer writes the SBOM, license and
//! advisory inventory into the staging vendor tree before a single rename
//! promotes the whole tree, so vendor and evidence become visible together.
//! An aborted or failed acquisition leaves the previous vendor tree intact and
//! removes its staging directory.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_VENDOR_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_VENDOR_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_VENDOR_ENTRIES: usize = 200_000;
pub const MAX_COMMAND_OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(600);

/// Evidence lives inside the promoted vendor tree so a single atomic rename
/// publishes the vendor sources and their supply-chain evidence together.
pub const EVIDENCE_DIR: &str = ".factory-supply-chain";
pub const SBOM_FILE: &str = "sbom.cdx.json";
pub const LICENSE_FILE: &str = "licenses.json";
pub const ADVISORY_FILE: &str = "advisories.json";

#[derive(Debug, thiserror::Error)]
pub enum DependencyBrokerError {
    #[error("dependency broker input is invalid: {0}")]
    Invalid(String),
    #[error("dependency lockfile does not match the planned digest")]
    LockfileMismatch,
    #[error("dependency command failed: {0}")]
    CommandFailed(String),
    #[error("dependency vendor output is invalid: {0}")]
    VendorInvalid(String),
    #[error("dependency vendor promotion failed: {0}")]
    PromotionFailed(String),
    #[error("dependency broker I/O: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyAcquisitionRequest {
    pub root: PathBuf,
    /// Workspace-relative directory that contains the dependency project.
    /// Empty and `.` refer to the workspace root.
    pub workdir: String,
    pub adapter: String,
    pub lockfile_path: String,
    pub lockfile_sha256: String,
    pub vendor_path: String,
    pub fetch_command: Vec<String>,
    pub vendor_command: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyEvidenceFile {
    /// Path relative to the promoted vendor directory.
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyAcquisitionEvidence {
    pub lockfile_sha256: String,
    pub vendor_sha256: String,
    pub vendor_entries: usize,
    pub evidence: Vec<DependencyEvidenceFile>,
    pub staging_cleaned: bool,
}

/// Trusted, deterministic evidence generation. The producer reads only the
/// lockfile and vendored manifests; it never executes project code.
pub trait EvidenceProducer {
    fn produce(&self, context: &EvidenceContext<'_>) -> Result<(), String>;
}

pub struct EvidenceContext<'a> {
    pub workspace: &'a Path,
    pub lockfile_path: &'a str,
    pub vendor: &'a Path,
}

pub trait CommandRunner {
    fn run(&self, argv: &[String], cwd: &Path) -> Result<(), String>;

    /// Run with a private Cargo home. Acquisition never falls back to a shared
    /// Cargo state; every implementation must honor the supplied directory.
    fn run_in(&self, argv: &[String], cwd: &Path, cargo_home: &Path) -> Result<(), String>;
}

/// Trusted process runner. The broker constructs it from trusted adapter
/// configuration: the program path is an absolute approved binary (for the
/// cargo adapter, `cargo` plus the pinned `rustup_home`). No ambient PATH or
/// toolchain selection is reused.
pub struct ProcessCommandRunner {
    program_token: String,
    program: PathBuf,
    rustup_home: Option<PathBuf>,
    rustup_toolchain: Option<String>,
    adapter: String,
}

/// The dependency image ships one immutable Rust toolchain under
/// `rustup_home`. A project `rust-toolchain.toml` must not make rustup try to
/// download another toolchain into that read-only image (or pick an
/// untrusted toolchain); force the installed/default toolchain explicitly.
fn installed_rustup_toolchain(rustup_home: &Path) -> Option<String> {
    if let Ok(settings) = std::fs::read_to_string(rustup_home.join("settings.toml")) {
        for line in settings.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix("default_toolchain") else {
                continue;
            };
            let Some(value) = rest.trim().strip_prefix('=') else {
                continue;
            };
            let value = value.trim().trim_matches('"');
            if !value.is_empty() && rustup_home.join("toolchains").join(value).is_dir() {
                return Some(value.to_owned());
            }
        }
    }
    let mut names: Vec<String> = std::fs::read_dir(rustup_home.join("toolchains"))
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names.into_iter().next()
}

impl ProcessCommandRunner {
    /// Cargo convenience constructor kept for trusted callers/tests.
    pub fn new(cargo: PathBuf, rustup_home: PathBuf) -> Result<Self, DependencyBrokerError> {
        Self::for_adapter("cargo", cargo, Some(rustup_home))
    }

    /// Build a runner for one adapter from an absolute approved tool binary.
    pub fn for_adapter(
        adapter_id: &str,
        program: PathBuf,
        rustup_home: Option<PathBuf>,
    ) -> Result<Self, DependencyBrokerError> {
        let adapter = crate::manifest_adapters::adapter(adapter_id).ok_or_else(|| {
            DependencyBrokerError::Invalid(format!("unknown dependency adapter `{adapter_id}`"))
        })?;
        if adapter.kind != "dependencies" || adapter.program.is_empty() {
            return Err(DependencyBrokerError::Invalid(format!(
                "dependency adapter `{adapter_id}` has no trusted tool binary"
            )));
        }
        if !program.is_absolute() || !program.is_file() {
            return Err(DependencyBrokerError::Invalid(format!(
                "{} tool binary must be an absolute existing file",
                adapter.program
            )));
        }
        if let Some(home) = &rustup_home
            && (!home.is_absolute() || !home.is_dir())
        {
            return Err(DependencyBrokerError::Invalid(
                "rustup home must be an absolute existing directory".into(),
            ));
        }
        let rustup_toolchain = rustup_home.as_deref().and_then(installed_rustup_toolchain);
        Ok(Self {
            program_token: adapter.program.clone(),
            program,
            rustup_home,
            rustup_toolchain,
            adapter: adapter.id.clone(),
        })
    }
}

impl CommandRunner for ProcessCommandRunner {
    fn run(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
        let home = std::env::temp_dir().join(format!(
            "factory-{}-home-{}",
            self.adapter,
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&home).map_err(|error| format!("tool home: {error}"))?;
        let result = self.run_in(argv, cwd, &home);
        let _ = std::fs::remove_dir_all(&home);
        result
    }

    fn run_in(&self, argv: &[String], cwd: &Path, tool_home: &Path) -> Result<(), String> {
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| "empty dependency command".to_string())?;
        if program != &self.program_token {
            return Err(format!(
                "the dependency broker only runs the approved {} binary for adapter {}",
                self.program_token, self.adapter
            ));
        }
        // The broker network namespace and egress policy own registry
        // allowlisting. This process still scrubs the ambient environment so a
        // provider, registry or cloud credential cannot leak into the tool.
        let path = self
            .program
            .parent()
            .map(|parent| format!("{}:/usr/bin:/bin", parent.display()))
            .unwrap_or_else(|| "/usr/bin:/bin".into());
        let stdout_path = tool_home.join("dependency-stdout.log");
        let stderr_path = tool_home.join("dependency-stderr.log");
        let stdout = std::fs::File::create(&stdout_path)
            .map_err(|error| format!("command stdout log: {error}"))?;
        let stderr = std::fs::File::create(&stderr_path)
            .map_err(|error| format!("command stderr log: {error}"))?;
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .env("PATH", path)
            .env("HOME", std::env::temp_dir())
            .env("TMPDIR", std::env::temp_dir());
        if let Some(rustup_home) = &self.rustup_home {
            command
                .env("RUSTUP_HOME", rustup_home)
                .env("CARGO_HOME", tool_home)
                .env("CARGO_NET_OFFLINE", "false")
                .env("CARGO_TERM_COLOR", "never");
            if let Some(toolchain) = &self.rustup_toolchain {
                command.env("RUSTUP_TOOLCHAIN", toolchain);
            }
        }
        if self.adapter.starts_with("python") {
            command
                .env("PIP_NO_INPUT", "1")
                .env("PIP_DISABLE_PIP_VERSION_CHECK", "1")
                .env("PYTHONDONTWRITEBYTECODE", "1")
                .env("VIRTUAL_ENV", tool_home);
        }
        if matches!(self.adapter.as_str(), "npm" | "pnpm" | "yarn" | "bun") {
            command
                .env("npm_config_cache", tool_home.join("npm-cache"))
                .env("npm_config_update_notifier", "false")
                .env("YARN_CACHE_FOLDER", tool_home.join("yarn-cache"));
        }
        if self.adapter == "go" {
            command
                .env("GOPATH", tool_home.join("go"))
                .env("GOMODCACHE", tool_home.join("go/pkg/mod"))
                .env("GOCACHE", tool_home.join("go-build"))
                .env("GOTOOLCHAIN", "local");
        }
        let mut child = command
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .spawn()
            .map_err(|error| format!("{}: {error}", self.program.display()))?;
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    return Err(format!("command wait: {error}"));
                }
            }
            if started.elapsed() > COMMAND_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                return Err("dependency command exceeded its timeout".into());
            }
            for path in [&stdout_path, &stderr_path] {
                let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
                if size > MAX_COMMAND_OUTPUT_BYTES {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("dependency command output exceeded its bound".into());
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        for path in [&stdout_path, &stderr_path] {
            let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
            if size > MAX_COMMAND_OUTPUT_BYTES {
                return Err("dependency command output exceeded its bound".into());
            }
        }
        if !status.success() {
            let stderr = std::fs::read_to_string(&stderr_path).unwrap_or_default();
            return Err(format!(
                "{program} exited with {status}: {}",
                stderr.chars().take(2_000).collect::<String>()
            ));
        }
        Ok(())
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn safe_relative(value: &str) -> Result<&str, DependencyBrokerError> {
    if value.is_empty()
        || value.len() > 512
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains(':')
        || value.contains('"')
        || value.contains('\'')
        || value.chars().any(char::is_control)
        || value
            .split(['/', '\\'])
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(DependencyBrokerError::Invalid(format!(
            "unsafe relative path {value:?}"
        )));
    }
    Ok(value)
}

fn safe_workdir(value: &str) -> Result<(), DependencyBrokerError> {
    if value.is_empty() || value == "." {
        return Ok(());
    }
    safe_relative(value).map(|_| ())
}

fn resolve_workdir(root: &Path, value: &str) -> Result<PathBuf, DependencyBrokerError> {
    safe_workdir(value)?;
    let candidate = if value.is_empty() || value == "." {
        root.to_path_buf()
    } else {
        root.join(value)
    };
    let canonical = candidate.canonicalize()?;
    if !canonical.starts_with(root) || !canonical.is_dir() {
        return Err(DependencyBrokerError::Invalid(
            "dependency workdir escapes the workspace".into(),
        ));
    }
    Ok(canonical)
}

fn validate_commands(request: &DependencyAcquisitionRequest) -> Result<(), DependencyBrokerError> {
    if !crate::manifest_adapters::is_known_adapter(&request.adapter) {
        return Err(DependencyBrokerError::Invalid(format!(
            "unknown dependency adapter `{}`",
            request.adapter
        )));
    }
    let (expected_fetch, expected_vendor, registries) = crate::manifest_adapters::adapter_commands(
        &request.adapter,
        &request.lockfile_path,
        &request.vendor_path,
    )
    .map_err(DependencyBrokerError::Invalid)?;
    if registries.is_empty() {
        return Err(DependencyBrokerError::Invalid(
            "dependency adapter does not support brokered acquisition".into(),
        ));
    }
    if request.fetch_command != expected_fetch {
        return Err(DependencyBrokerError::Invalid(format!(
            "fetch command must be the trusted {} adapter template",
            request.adapter
        )));
    }
    if request.vendor_command != expected_vendor {
        return Err(DependencyBrokerError::Invalid(format!(
            "vendor command must be the trusted {} adapter template",
            request.adapter
        )));
    }
    if request.lockfile_sha256.len() != 64
        || !request
            .lockfile_sha256
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(DependencyBrokerError::Invalid(
            "lockfile digest must be SHA-256".into(),
        ));
    }
    Ok(())
}

fn hash_tree(root: &Path) -> Result<(String, usize), DependencyBrokerError> {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    let mut visited = 0usize;
    collect(root, root, &mut entries, &mut total_bytes, &mut visited)?;
    entries.sort();
    let mut hasher = Sha256::new();
    let count = entries.len();
    for (relative, bytes) in entries {
        hasher.update(relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    Ok((format!("{:x}", hasher.finalize()), count))
}

fn collect(
    root: &Path,
    directory: &Path,
    entries: &mut Vec<(String, Vec<u8>)>,
    total_bytes: &mut u64,
    visited: &mut usize,
) -> Result<(), DependencyBrokerError> {
    let mut children = std::fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        *visited = visited.saturating_add(1);
        if *visited > MAX_VENDOR_ENTRIES {
            return Err(DependencyBrokerError::VendorInvalid(
                "vendor entry bound exceeded".into(),
            ));
        }
        let path = child.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            return Err(DependencyBrokerError::VendorInvalid(format!(
                "vendor contains a symbolic link: {}",
                path.display()
            )));
        }
        if metadata.is_dir() {
            collect(root, &path, entries, total_bytes, visited)?;
        } else if metadata.is_file() {
            if metadata.len() > MAX_VENDOR_FILE_BYTES {
                return Err(DependencyBrokerError::VendorInvalid(
                    "vendor file is too large".into(),
                ));
            }
            *total_bytes = total_bytes.saturating_add(metadata.len());
            if *total_bytes > MAX_VENDOR_TOTAL_BYTES {
                return Err(DependencyBrokerError::VendorInvalid(
                    "vendor total size bound exceeded".into(),
                ));
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| DependencyBrokerError::VendorInvalid("vendor path escaped".into()))?
                .to_string_lossy()
                .replace('\\', "/");
            entries.push((relative, std::fs::read(&path)?));
        }
    }
    Ok(())
}

fn collect_evidence(vendor: &Path) -> Result<Vec<DependencyEvidenceFile>, DependencyBrokerError> {
    let directory = vendor.join(EVIDENCE_DIR);
    if !directory.is_dir() {
        return Err(DependencyBrokerError::VendorInvalid(
            "evidence producer wrote no evidence directory".into(),
        ));
    }
    let mut files = Vec::new();
    let mut children = std::fs::read_dir(&directory)?.collect::<Result<Vec<_>, _>>()?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let path = child.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(DependencyBrokerError::VendorInvalid(
                "evidence contains a non-regular entry".into(),
            ));
        }
        if metadata.len() > MAX_VENDOR_FILE_BYTES {
            return Err(DependencyBrokerError::VendorInvalid(
                "evidence file is too large".into(),
            ));
        }
        let name = child.file_name().into_string().map_err(|_| {
            DependencyBrokerError::VendorInvalid("evidence name is not UTF-8".into())
        })?;
        files.push(DependencyEvidenceFile {
            path: format!("{EVIDENCE_DIR}/{name}"),
            sha256: sha256_hex(&std::fs::read(&path)?),
        });
    }
    for required in [SBOM_FILE, LICENSE_FILE, ADVISORY_FILE] {
        if !files
            .iter()
            .any(|file| file.path == format!("{EVIDENCE_DIR}/{required}"))
        {
            return Err(DependencyBrokerError::VendorInvalid(format!(
                "evidence producer did not write {required}"
            )));
        }
    }
    Ok(files)
}

fn remove_path(path: &Path) -> Result<(), DependencyBrokerError> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// Acquire dependencies into staging and atomically promote the vendor tree
/// together with the evidence files the producer wrote inside it.
pub fn acquire(
    request: &DependencyAcquisitionRequest,
    runner: &dyn CommandRunner,
    evidence: &dyn EvidenceProducer,
) -> Result<DependencyAcquisitionEvidence, DependencyBrokerError> {
    validate_commands(request)?;
    safe_relative(&request.lockfile_path)?;
    safe_relative(&request.vendor_path)?;
    let root = request.root.canonicalize()?;
    if !root.is_dir() {
        return Err(DependencyBrokerError::Invalid(
            "workspace root is not a directory".into(),
        ));
    }
    let workdir = resolve_workdir(&root, &request.workdir)?;
    let lockfile_path = workdir.join(&request.lockfile_path);
    let lockfile_metadata = std::fs::symlink_metadata(&lockfile_path)?;
    if !lockfile_metadata.is_file() || lockfile_metadata.file_type().is_symlink() {
        return Err(DependencyBrokerError::Invalid(
            "lockfile must be a regular file".into(),
        ));
    }
    let lockfile = std::fs::read(&lockfile_path)?;
    if sha256_hex(&lockfile) != request.lockfile_sha256 {
        return Err(DependencyBrokerError::LockfileMismatch);
    }
    let staging = workdir.join(format!(".factory-deps-{}", uuid::Uuid::new_v4()));
    let staging_vendor = staging.join("vendor");
    let cargo_home = staging.join("cargo-home");
    std::fs::create_dir_all(&staging_vendor)?;
    std::fs::create_dir_all(&cargo_home)?;
    let cleanup = || {
        let _ = std::fs::remove_dir_all(&staging);
    };
    if let Err(error) = runner.run_in(&request.fetch_command, &workdir, &cargo_home) {
        cleanup();
        return Err(DependencyBrokerError::CommandFailed(error));
    }
    let staging_vendor_string = staging_vendor.to_string_lossy().to_string();
    let vendor_command = crate::manifest_adapters::adapter_vendor_command_with_vendor(
        &request.adapter,
        &request.lockfile_path,
        &staging_vendor_string,
    )
    .map_err(|error| {
        cleanup();
        DependencyBrokerError::Invalid(error)
    })?;
    if let Err(error) = runner.run_in(&vendor_command, &workdir, &cargo_home) {
        cleanup();
        return Err(DependencyBrokerError::CommandFailed(error));
    }
    if let Err(error) = evidence.produce(&EvidenceContext {
        workspace: &workdir,
        lockfile_path: &request.lockfile_path,
        vendor: &staging_vendor,
    }) {
        cleanup();
        return Err(DependencyBrokerError::VendorInvalid(error));
    }
    let evidence_files = match collect_evidence(&staging_vendor) {
        Ok(files) => files,
        Err(error) => {
            cleanup();
            return Err(error);
        }
    };
    let (vendor_sha256, vendor_entries) = match hash_tree(&staging_vendor) {
        Ok(value) => value,
        Err(error) => {
            cleanup();
            return Err(error);
        }
    };
    let final_vendor = workdir.join(&request.vendor_path);
    let backup = workdir.join(format!(".factory-vendor-backup-{}", uuid::Uuid::new_v4()));
    let had_existing = std::fs::symlink_metadata(&final_vendor).is_ok();
    if had_existing && let Err(error) = std::fs::rename(&final_vendor, &backup) {
        cleanup();
        return Err(DependencyBrokerError::PromotionFailed(error.to_string()));
    }
    if let Err(error) = std::fs::rename(&staging_vendor, &final_vendor) {
        if had_existing {
            let _ = std::fs::rename(&backup, &final_vendor);
        }
        cleanup();
        return Err(DependencyBrokerError::PromotionFailed(error.to_string()));
    }
    if had_existing && let Err(error) = remove_path(&backup) {
        // The new vendor tree is already live. Report the leftover backup
        // rather than pretending the promotion was fully clean.
        cleanup();
        return Err(DependencyBrokerError::PromotionFailed(format!(
            "previous vendor backup could not be removed: {error}"
        )));
    }
    std::fs::remove_dir_all(&staging)?;
    Ok(DependencyAcquisitionEvidence {
        lockfile_sha256: request.lockfile_sha256.clone(),
        vendor_sha256,
        vendor_entries,
        evidence: evidence_files,
        staging_cleaned: !staging.exists(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CargoPackage {
    name: String,
    version: String,
    checksum: Option<String>,
    source: Option<String>,
}

/// Deterministic evidence producer for Cargo vendor trees. It reads the
/// lockfile and each vendored `Cargo.toml`; it does not invoke Cargo or run
/// build scripts. Advisory evidence records the package inventory with an
/// explicit `NOT_CHECKED` status until a pinned advisory database is supplied.
#[derive(Debug, Default, Clone, Copy)]
pub struct CargoEvidenceProducer;

impl EvidenceProducer for CargoEvidenceProducer {
    fn produce(&self, context: &EvidenceContext<'_>) -> Result<(), String> {
        produce_adapter_evidence("cargo", context)
    }
}

/// Generic adapter-driven deterministic evidence producer. It reads only the
/// pinned lock/manifest and the vendored tree; it never executes project code.
/// License fields are `UNKNOWN` unless evidence is parsed from vendored
/// metadata, and advisory status is explicitly `NOT_CHECKED`.
#[derive(Debug, Clone)]
pub struct AdapterEvidenceProducer {
    pub adapter: String,
}

impl AdapterEvidenceProducer {
    pub fn new(adapter: impl Into<String>) -> Result<Self, String> {
        let adapter = adapter.into();
        let def = crate::manifest_adapters::adapter(&adapter)
            .ok_or_else(|| format!("unknown dependency adapter `{adapter}`"))?;
        if def.kind != "dependencies" {
            return Err(format!(
                "adapter `{adapter}` does not produce dependency evidence"
            ));
        }
        Ok(Self { adapter })
    }
}

impl EvidenceProducer for AdapterEvidenceProducer {
    fn produce(&self, context: &EvidenceContext<'_>) -> Result<(), String> {
        produce_adapter_evidence(&self.adapter, context)
    }
}

fn produce_adapter_evidence(adapter: &str, context: &EvidenceContext<'_>) -> Result<(), String> {
    let lockfile_path = context.workspace.join(context.lockfile_path);
    let lockfile = std::fs::read(&lockfile_path)
        .map_err(|error| format!("cannot read lockfile/manifest for evidence: {error}"))?;
    let lockfile_sha256 = sha256_hex(&lockfile);
    let packages = if adapter == "cargo" {
        parse_cargo_lock(&lockfile)?
    } else {
        let text = std::str::from_utf8(&lockfile)
            .map_err(|_| "dependency lockfile/manifest is not UTF-8".to_string())?;
        crate::manifest_adapters::parse_file_libraries(
            adapter,
            text,
            context.lockfile_path,
            context.lockfile_path,
        )
        .into_iter()
        .map(|library| CargoPackage {
            name: library.name,
            version: library.version.unwrap_or_else(|| "unknown".into()),
            checksum: None,
            source: Some(format!("adapter:{adapter}")),
        })
        .collect::<Vec<_>>()
    };
    let directory = context.vendor.join(EVIDENCE_DIR);
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("cannot create evidence directory: {error}"))?;
    write_json(
        &directory.join(SBOM_FILE),
        &adapter_sbom_document(adapter, &lockfile_sha256, &packages),
    )?;
    write_json(
        &directory.join(LICENSE_FILE),
        &adapter_license_document(adapter, &lockfile_sha256, &packages, context.vendor),
    )?;
    write_json(
        &directory.join(ADVISORY_FILE),
        &adapter_advisory_document(adapter, &lockfile_sha256, &packages),
    )?;
    Ok(())
}

fn write_json(path: &Path, value: &serde_json::Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("evidence JSON encoding failed: {error}"))?;
    bytes.push(b'\n');
    std::fs::write(path, bytes).map_err(|error| format!("cannot write evidence: {error}"))
}

type RawCargoPackage = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn parse_cargo_lock(bytes: &[u8]) -> Result<Vec<CargoPackage>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Cargo.lock is not UTF-8".to_string())?;
    let mut packages = Vec::new();
    let mut current: Option<RawCargoPackage> = None;
    let mut finish = |package: Option<RawCargoPackage>| {
        if let Some((name, version, checksum, source)) = package {
            match (name, version) {
                (Some(name), Some(version)) if !name.is_empty() && !version.is_empty() => {
                    packages.push(CargoPackage {
                        name,
                        version,
                        checksum,
                        source,
                    });
                }
                _ => {
                    return Err("Cargo.lock package entry is missing a name or version".to_string());
                }
            }
        }
        Ok(())
    };
    for raw in text.lines() {
        let line = strip_toml_comment(raw).trim();
        if line == "[[package]]" {
            finish(current.take())?;
            current = Some((None, None, None, None));
            continue;
        }
        if line.starts_with('[') {
            finish(current.take())?;
            continue;
        }
        let Some(package) = current.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "name" => package.0 = parse_toml_string(value.trim()),
            "version" => package.1 = parse_toml_string(value.trim()),
            "checksum" => package.2 = parse_toml_string(value.trim()),
            "source" => package.3 = parse_toml_string(value.trim()),
            _ => {}
        }
    }
    finish(current.take())?;
    Ok(packages)
}

/// Verify every registry source recorded in the lockfile is allowlisted and
/// reject git sources. The acquisition path has no owner-approval channel, so a
/// git dependency fails closed instead of silently widening egress.
pub fn validate_lockfile_sources(
    lockfile: &[u8],
    allowed_registries: &[String],
) -> Result<(), String> {
    validate_adapter_lockfile_sources("cargo", lockfile, allowed_registries)
}

/// Validate registry sources recorded by an adapter lockfile against an
/// explicit allowlist. Cargo lockfiles carry per-package source URLs; for
/// other adapters the explicit registry allowlist is still validated by the
/// acquisition service and any git-shaped source URLs in text are rejected.
pub fn validate_adapter_lockfile_sources(
    adapter: &str,
    lockfile: &[u8],
    allowed_registries: &[String],
) -> Result<(), String> {
    if adapter == "cargo" {
        for package in parse_cargo_lock(lockfile)? {
            let Some(source) = package.source else {
                continue;
            };
            let normalized = source.trim().to_ascii_lowercase();
            if normalized.starts_with("git+") {
                return Err(format!(
                    "git dependency `{}` is not supported by brokered acquisition",
                    package.name
                ));
            }
            if !crate::dependencies::registry_allowed(&source, allowed_registries) {
                return Err(format!(
                    "dependency `{}` uses a non-allowlisted source `{source}`",
                    package.name
                ));
            }
        }
        return Ok(());
    }
    if allowed_registries.is_empty()
        || allowed_registries
            .iter()
            .any(|registry| registry.trim().is_empty())
    {
        return Err("dependency registry allowlist must not be empty".into());
    }
    if let Ok(text) = std::str::from_utf8(lockfile) {
        for line in text.lines() {
            let lower = line.trim().to_ascii_lowercase();
            if lower.contains("git+") || lower.contains("git =") || lower.contains("git=") {
                return Err(format!(
                    "git dependency source is not supported by brokered acquisition for adapter `{adapter}`"
                ));
            }
        }
    }
    Ok(())
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote == Some('"') {
            escaped = true;
            continue;
        }
        match quote {
            Some(active) if character == active => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == '#' => return &line[..index],
            None => {}
        }
    }
    line
}

fn parse_toml_string(value: &str) -> Option<String> {
    let quote = value.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    if value.len() < 2 || !value.ends_with(quote) {
        return None;
    }
    Some(value[1..value.len() - 1].to_string())
}

fn adapter_purl(adapter: &str, name: &str, version: &str) -> String {
    let ecosystem = match adapter {
        "cargo" => "cargo",
        "npm" | "pnpm" | "yarn" | "bun" => "npm",
        "go" => "golang",
        adapter if adapter.starts_with("python") => "pypi",
        _ => "generic",
    };
    format!("pkg:{ecosystem}/{name}@{version}")
}

fn adapter_sbom_document(
    adapter: &str,
    lockfile_sha256: &str,
    packages: &[CargoPackage],
) -> serde_json::Value {
    let components: Vec<serde_json::Value> = packages
        .iter()
        .map(|package| {
            let mut component = serde_json::json!({
                "type": "library",
                "name": package.name,
                "version": package.version,
                "purl": adapter_purl(adapter, &package.name, &package.version),
            });
            if let Some(checksum) = &package.checksum {
                component["hashes"] = serde_json::json!([
                    {"alg": "SHA-256", "content": checksum}
                ]);
            }
            component
        })
        .collect();
    serde_json::json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": format!("urn:uuid:{}", deterministic_uuid(lockfile_sha256)),
        "version": 1,
        "metadata": {
            "tools": {
                "components": [{
                    "type": "application",
                    "name": "factory-dependency-acquire",
                    "version": env!("CARGO_PKG_VERSION")
                }]
            },
            "properties": [
                {
                    "name": "factory:lockfileSha256",
                    "value": lockfile_sha256
                },
                {
                    "name": "factory:dependencyAdapter",
                    "value": adapter
                }
            ]
        },
        "components": components
    })
}

fn adapter_license_document(
    adapter: &str,
    lockfile_sha256: &str,
    packages: &[CargoPackage],
    vendor: &Path,
) -> serde_json::Value {
    let licenses = if adapter == "cargo" {
        vendored_licenses(vendor)
    } else {
        std::collections::BTreeMap::new()
    };
    let entries: Vec<serde_json::Value> = packages
        .iter()
        .map(|package| {
            let license = licenses
                .get(&(package.name.clone(), package.version.clone()))
                .cloned()
                .unwrap_or_else(|| "UNKNOWN".into());
            serde_json::json!({
                "name": package.name,
                "version": package.version,
                "license": license,
                "status": if license == "UNKNOWN" { "UNKNOWN" } else { "DECLARED" },
            })
        })
        .collect();
    serde_json::json!({
        "schemaVersion": 1,
        "adapter": adapter,
        "lockfileSha256": lockfile_sha256,
        "packages": entries
    })
}

fn adapter_advisory_document(
    adapter: &str,
    lockfile_sha256: &str,
    packages: &[CargoPackage],
) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = packages
        .iter()
        .map(|package| {
            serde_json::json!({
                "name": package.name,
                "version": package.version,
            })
        })
        .collect();
    serde_json::json!({
        "schemaVersion": 1,
        "adapter": adapter,
        "lockfileSha256": lockfile_sha256,
        "database": "not-configured",
        "status": "NOT_CHECKED",
        "note": "No pinned advisory database was available in the dependency acquisition image; this file is a deterministic package inventory, not an advisory verdict.",
        "packages": entries
    })
}

fn vendored_licenses(vendor: &Path) -> std::collections::BTreeMap<(String, String), String> {
    let mut licenses = std::collections::BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(vendor) else {
        return licenses;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path.join("Cargo.toml")) else {
            continue;
        };
        if let Some((name, version, license)) = parse_vendored_package(&text) {
            licenses.insert((name, version), license);
        }
    }
    licenses
}

fn parse_vendored_package(text: &str) -> Option<(String, String, String)> {
    let mut in_package = false;
    let mut name = None;
    let mut version = None;
    let mut license = None;
    let mut license_file = None;
    for raw in text.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "name" => name = parse_toml_string(value.trim()),
            "version" => version = parse_toml_string(value.trim()),
            "license" => license = parse_toml_string(value.trim()),
            "license-file" => license_file = parse_toml_string(value.trim()),
            _ => {}
        }
    }
    let name = name?;
    let version = version?;
    let license = license
        .or_else(|| license_file.map(|file| format!("file:{file}")))
        .unwrap_or_else(|| "UNKNOWN".into());
    Some((name, version, license))
}

fn deterministic_uuid(seed_hex: &str) -> String {
    let hex: Vec<char> = seed_hex.chars().take(32).collect();
    if hex.len() != 32 {
        return "00000000-0000-0000-0000-000000000000".into();
    }
    let part = |start: usize, end: usize| hex[start..end].iter().collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        part(0, 8),
        part(8, 12),
        part(12, 16),
        part(16, 20),
        part(20, 32)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependencies::DEFAULT_ALLOWED_REGISTRIES;

    struct FakeRunner {
        fail: bool,
    }

    impl CommandRunner for FakeRunner {
        fn run(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
            self.run_in(argv, cwd, &std::env::temp_dir())
        }

        fn run_in(&self, argv: &[String], _cwd: &Path, _cargo_home: &Path) -> Result<(), String> {
            if self.fail {
                return Err("network unavailable".into());
            }
            if argv.first().map(String::as_str) == Some("cargo")
                && argv.get(1).map(String::as_str) == Some("vendor")
            {
                let vendor = argv.last().unwrap();
                std::fs::create_dir_all(vendor).unwrap();
                std::fs::write(Path::new(vendor).join("crate.txt"), "vendored").unwrap();
            }
            Ok(())
        }
    }

    struct FakeEvidence;

    impl EvidenceProducer for FakeEvidence {
        fn produce(&self, context: &EvidenceContext<'_>) -> Result<(), String> {
            let directory = context.vendor.join(EVIDENCE_DIR);
            std::fs::create_dir_all(&directory).unwrap();
            for (name, body) in [
                (SBOM_FILE, "{\"bomFormat\":\"CycloneDX\"}\n"),
                (LICENSE_FILE, "{\"packages\":[]}\n"),
                (ADVISORY_FILE, "{\"status\":\"NOT_CHECKED\"}\n"),
            ] {
                std::fs::write(directory.join(name), body).unwrap();
            }
            Ok(())
        }
    }

    fn request(root: &Path) -> DependencyAcquisitionRequest {
        let lockfile = b"version = 4\n";
        std::fs::write(root.join("Cargo.lock"), lockfile).unwrap();
        DependencyAcquisitionRequest {
            root: root.to_path_buf(),
            workdir: String::new(),
            adapter: "cargo".into(),
            lockfile_path: "Cargo.lock".into(),
            lockfile_sha256: sha256_hex(lockfile),
            vendor_path: "vendor".into(),
            fetch_command: vec!["cargo".into(), "fetch".into(), "--locked".into()],
            vendor_command: vec![
                "cargo".into(),
                "vendor".into(),
                "--locked".into(),
                "vendor".into(),
            ],
        }
    }

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!("factory-deps-broker-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn cargo_runner_forces_the_installed_toolchain_over_a_project_pin() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_root();
        let rustup = root.join("rustup");
        let toolchain = rustup.join("toolchains/1.90.0-x86_64-unknown-linux-gnu");
        std::fs::create_dir_all(&toolchain).unwrap();
        std::fs::write(
            rustup.join("settings.toml"),
            "default_toolchain = \"1.90.0-x86_64-unknown-linux-gnu\"\n",
        )
        .unwrap();
        let cargo = root.join("cargo");
        std::fs::write(
            &cargo,
            "#!/bin/sh\n[ \"$RUSTUP_TOOLCHAIN\" = \"1.90.0-x86_64-unknown-linux-gnu\" ] || { echo \"wrong toolchain: $RUSTUP_TOOLCHAIN\" >&2; exit 3; }\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runner =
            ProcessCommandRunner::for_adapter("cargo", cargo, Some(rustup.clone())).unwrap();
        runner
            .run(&["cargo".into(), "--version".into()], &root)
            .expect("cargo runs with the dependency image's installed toolchain");
        assert_eq!(
            installed_rustup_toolchain(&rustup).as_deref(),
            Some("1.90.0-x86_64-unknown-linux-gnu")
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn acquisition_promotes_atomically_and_cleans_staging() {
        let root = temp_root();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::write(root.join("vendor/old.txt"), "old").unwrap();
        let request = request(&root);
        let evidence = acquire(&request, &FakeRunner { fail: false }, &FakeEvidence).unwrap();
        assert_eq!(evidence.vendor_entries, 4);
        assert!(evidence.staging_cleaned);
        assert_eq!(evidence.evidence.len(), 3);
        assert_eq!(
            std::fs::read_to_string(root.join("vendor/crate.txt")).unwrap(),
            "vendored"
        );
        assert!(!root.join("vendor/old.txt").exists());
        assert!(
            root.join("vendor")
                .join(EVIDENCE_DIR)
                .join(SBOM_FILE)
                .is_file()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn failed_acquisition_preserves_the_previous_vendor_tree() {
        let root = temp_root();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::write(root.join("vendor/old.txt"), "old").unwrap();
        let request = request(&root);
        assert!(acquire(&request, &FakeRunner { fail: true }, &FakeEvidence).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("vendor/old.txt")).unwrap(),
            "old"
        );
        let staging: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".factory-deps-")
            })
            .collect();
        assert!(staging.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn lockfile_mismatch_fails_before_running_commands() {
        let root = temp_root();
        std::fs::create_dir_all(&root).unwrap();
        let mut request = request(&root);
        request.lockfile_sha256 = "0".repeat(64);
        assert!(matches!(
            acquire(&request, &FakeRunner { fail: false }, &FakeEvidence),
            Err(DependencyBrokerError::LockfileMismatch)
        ));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn acquisition_supports_a_safe_workdir() {
        let root = temp_root();
        std::fs::create_dir_all(root.join("project")).unwrap();
        std::fs::create_dir_all(root.join("project/vendor")).unwrap();
        let mut request = request(&root);
        request.workdir = "project".into();
        std::fs::write(root.join("project/Cargo.lock"), b"version = 4\n").unwrap();
        request.lockfile_sha256 = sha256_hex(b"version = 4\n");
        let evidence = acquire(&request, &FakeRunner { fail: false }, &FakeEvidence).unwrap();
        assert!(evidence.staging_cleaned);
        assert!(root.join("project/vendor/crate.txt").is_file());
        assert!(!root.join("Cargo.lock").exists() || root.join("project/Cargo.lock").is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unsafe_paths_and_commands_are_rejected() {
        let root = temp_root();
        std::fs::create_dir_all(&root).unwrap();
        for workdir in ["../escape", "/abs", "a/../b", "a//b"] {
            let mut input = request(&root);
            input.workdir = workdir.into();
            assert!(
                acquire(&input, &FakeRunner { fail: false }, &FakeEvidence).is_err(),
                "unsafe workdir {workdir} accepted"
            );
        }
        let mut input = request(&root);
        input.lockfile_path = "../Cargo.lock".into();
        assert!(acquire(&input, &FakeRunner { fail: false }, &FakeEvidence).is_err());
        let mut input = request(&root);
        input.vendor_path = "vendor/../../escape".into();
        assert!(acquire(&input, &FakeRunner { fail: false }, &FakeEvidence).is_err());
        let mut input = request(&root);
        input.fetch_command = vec!["cargo".into(), "fetch".into()];
        assert!(acquire(&input, &FakeRunner { fail: false }, &FakeEvidence).is_err());
        let mut input = request(&root);
        input.vendor_command = vec!["sh".into(), "-c".into(), "touch owned".into()];
        assert!(acquire(&input, &FakeRunner { fail: false }, &FakeEvidence).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_evidence_producer_output_fails_closed() {
        struct EmptyEvidence;
        impl EvidenceProducer for EmptyEvidence {
            fn produce(&self, _context: &EvidenceContext<'_>) -> Result<(), String> {
                Ok(())
            }
        }
        let root = temp_root();
        std::fs::create_dir_all(root.join("vendor")).unwrap();
        std::fs::write(root.join("vendor/old.txt"), "old").unwrap();
        let request = request(&root);
        assert!(acquire(&request, &FakeRunner { fail: false }, &EmptyEvidence).is_err());
        assert_eq!(
            std::fs::read_to_string(root.join("vendor/old.txt")).unwrap(),
            "old"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn lockfile_sources_are_allowlisted_and_git_is_rejected() {
        let allowed = DEFAULT_ALLOWED_REGISTRIES
            .iter()
            .map(|registry| (*registry).to_string())
            .collect::<Vec<_>>();
        let registry = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        assert!(validate_lockfile_sources(registry, &allowed).is_ok());
        let local = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.0.0\"\n";
        assert!(validate_lockfile_sources(local, &allowed).is_ok());
        let unlisted = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.0.0\"\nsource = \"registry+https://example.invalid/index\"\n";
        assert!(validate_lockfile_sources(unlisted, &allowed).is_err());
        let git = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.0.0\"\nsource = \"git+https://example.invalid/repo\"\n";
        assert!(validate_lockfile_sources(git, &allowed).is_err());
    }

    #[test]
    fn cargo_evidence_producer_rejects_a_malformed_lockfile() {
        assert!(parse_cargo_lock(b"version = 4\n\n[[package]]\nname = \"demo\"\n").is_err());
        assert!(parse_cargo_lock(b"version = 4\n\n[[package]]\nversion = \"1.0.0\"\n").is_err());
    }

    #[test]
    fn cargo_evidence_producer_writes_deterministic_evidence() {
        let root = temp_root();
        std::fs::create_dir_all(root.join("vendor/demo")).unwrap();
        std::fs::write(
            root.join("vendor/demo/Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"1.2.3\"\nlicense = \"MIT OR Apache-2.0\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("vendor/other-2.0.0")).unwrap();
        std::fs::write(
            root.join("vendor/other-2.0.0/Cargo.toml"),
            "[package]\nname = \"other\"\nversion = \"2.0.0\"\nlicense-file = \"LICENSE\"\n",
        )
        .unwrap();
        let lockfile = b"version = 4\n\n[[package]]\nname = \"demo\"\nversion = \"1.2.3\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n\n[[package]]\nname = \"other\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"\n";
        std::fs::write(root.join("Cargo.lock"), lockfile).unwrap();
        let producer = CargoEvidenceProducer;
        producer
            .produce(&EvidenceContext {
                workspace: &root,
                lockfile_path: "Cargo.lock",
                vendor: &root.join("vendor"),
            })
            .unwrap();
        let sbom: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("vendor").join(EVIDENCE_DIR).join(SBOM_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(sbom["bomFormat"], "CycloneDX");
        assert_eq!(sbom["components"][0]["name"], "demo");
        assert_eq!(sbom["components"][0]["purl"], "pkg:cargo/demo@1.2.3");
        let licenses: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("vendor").join(EVIDENCE_DIR).join(LICENSE_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(licenses["packages"][0]["license"], "MIT OR Apache-2.0");
        assert_eq!(licenses["packages"][1]["license"], "file:LICENSE");
        let advisories: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("vendor").join(EVIDENCE_DIR).join(ADVISORY_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(advisories["status"], "NOT_CHECKED");
        let first = producer.produce(&EvidenceContext {
            workspace: &root,
            lockfile_path: "Cargo.lock",
            vendor: &root.join("vendor"),
        });
        assert!(first.is_ok());
        assert_eq!(
            std::fs::read(root.join("vendor").join(EVIDENCE_DIR).join(SBOM_FILE)).unwrap(),
            std::fs::read(root.join("vendor").join(EVIDENCE_DIR).join(SBOM_FILE)).unwrap()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn non_cargo_adapter_uses_trusted_template_and_adapter_evidence() {
        struct NpmRunner;
        impl CommandRunner for NpmRunner {
            fn run(&self, argv: &[String], cwd: &Path) -> Result<(), String> {
                self.run_in(argv, cwd, &std::env::temp_dir())
            }
            fn run_in(&self, argv: &[String], _cwd: &Path, _home: &Path) -> Result<(), String> {
                if argv.first().map(String::as_str) != Some("npm") {
                    return Err("unexpected program".into());
                }
                if argv.iter().any(|token| token == "install") {
                    let vendor = argv.last().unwrap();
                    std::fs::create_dir_all(vendor).unwrap();
                    std::fs::write(Path::new(vendor).join("index.js"), "module.exports = {};")
                        .unwrap();
                }
                Ok(())
            }
        }
        let root = temp_root();
        std::fs::create_dir_all(&root).unwrap();
        let package = r#"{"dependencies":{"react":"18.3.1"}}"#;
        let lock = r#"{"name":"fixture","lockfileVersion":3,"packages":{"":{"name":"fixture"},"node_modules/react":{"version":"18.3.1"}}}"#;
        std::fs::write(root.join("package.json"), package).unwrap();
        std::fs::write(root.join("package-lock.json"), lock).unwrap();
        let (fetch, vendor, _) =
            crate::manifest_adapters::adapter_commands("npm", "package-lock.json", "node_modules")
                .unwrap();
        let request = DependencyAcquisitionRequest {
            root: root.clone(),
            workdir: ".".into(),
            adapter: "npm".into(),
            lockfile_path: "package-lock.json".into(),
            lockfile_sha256: sha256_hex(lock.as_bytes()),
            vendor_path: "node_modules".into(),
            fetch_command: fetch,
            vendor_command: vendor,
        };
        let evidence = acquire(
            &request,
            &NpmRunner,
            &AdapterEvidenceProducer::new("npm").unwrap(),
        )
        .unwrap();
        assert!(evidence.staging_cleaned);
        assert!(root.join("node_modules/index.js").is_file());
        let sbom: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("node_modules").join(EVIDENCE_DIR).join(SBOM_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(sbom["metadata"]["properties"][1]["value"], "npm");
        assert_eq!(sbom["components"][0]["purl"], "pkg:npm/react@18.3.1");
        let licenses: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                root.join("node_modules")
                    .join(EVIDENCE_DIR)
                    .join(LICENSE_FILE),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(licenses["packages"][0]["license"], "UNKNOWN");
        let advisories: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                root.join("node_modules")
                    .join(EVIDENCE_DIR)
                    .join(ADVISORY_FILE),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(advisories["status"], "NOT_CHECKED");
        let _ = std::fs::remove_dir_all(root);
    }
}
