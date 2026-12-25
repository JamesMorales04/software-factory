//! Dependency planning, vendor/cache and brokered acquisition contracts.
//!
//! This module is a deterministic contract/builder layer over the shared
//! manifest adapter registry. It validates generic dependency plans, builds
//! exact trusted command vectors, describes the brokered-fetch boundary and
//! verifies a candidate workspace's lockfile/manifest, vendor tree and
//! evidence. It never performs network or process I/O; Core owns execution,
//! authorization and evidence persistence.

use std::io::Read;
use std::path::Path;

use cap_std::{ambient_authority, fs::Dir};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::manifest_adapters::{
    self, DependencyPolicy, adapter as manifest_adapter, adapter_commands, build_dependency_plan,
    is_known_adapter, is_safe_relative_path,
};
use crate::planning::{DependencyPlan as PlanningDependencyPlan, DependencyStrategy};

/// Version of the dependency execution contract emitted by this module.
pub const DEPENDENCY_SCHEMA_VERSION: u32 = 1;

/// Default registries across all supported adapters. Adapter-specific default
/// registries come from the shared registry; this aggregate is used by runtime
/// configuration when no narrower explicit allowlist is supplied. It is not a
/// Cargo-only default.
pub const DEFAULT_ALLOWED_REGISTRIES: &[&str] = &[
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
    "https://registry.npmjs.org/",
    "https://registry.yarnpkg.com/",
    "https://pypi.org/simple/",
    "https://files.pythonhosted.org/",
    "https://proxy.golang.org/",
    "https://sum.golang.org/",
];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DependencyError {
    #[error("invalid dependency plan: {0}")]
    Invalid(String),
    #[error("dependency evidence is missing `{0}`")]
    MissingEvidence(&'static str),
    #[error("dependency check is online: `{0}`")]
    OnlineCheck(String),
    #[error("dependency command is invalid: `{0}`")]
    InvalidCommand(String),
    #[error("brokered fetch registry is not allowlisted: `{0}`")]
    RegistryNotAllowlisted(String),
    #[error("brokered fetch may not carry credentials")]
    CredentialsNotAllowed,
    #[error("brokered vendor write must be atomic")]
    NonAtomicVendorWrite,
    #[error("dependency workspace verification failed: {0}")]
    Workspace(String),
    #[error("dependency evidence does not match the candidate: {0}")]
    EvidenceMismatch(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DependencyAcquisition {
    NotRequired,
    NixProvided,
    VendorCache,
    BrokeredFetch,
    Both,
    Unsupported,
}

impl DependencyAcquisition {
    pub fn requires_evidence(self) -> bool {
        self.uses_vendor() || self.uses_broker()
    }

    pub fn uses_vendor(self) -> bool {
        matches!(self, Self::VendorCache | Self::Both)
    }

    pub fn uses_broker(self) -> bool {
        matches!(self, Self::BrokeredFetch | Self::Both)
    }
}

impl From<DependencyStrategy> for DependencyAcquisition {
    fn from(strategy: DependencyStrategy) -> Self {
        match strategy {
            DependencyStrategy::NotRequired => Self::NotRequired,
            DependencyStrategy::NixProvided => Self::NixProvided,
            DependencyStrategy::VendorCache => Self::VendorCache,
            DependencyStrategy::BrokeredFetch => Self::BrokeredFetch,
            DependencyStrategy::Both => Self::Both,
            DependencyStrategy::Unsupported => Self::Unsupported,
        }
    }
}

impl From<DependencyAcquisition> for DependencyStrategy {
    fn from(acquisition: DependencyAcquisition) -> Self {
        match acquisition {
            DependencyAcquisition::NotRequired => Self::NotRequired,
            DependencyAcquisition::NixProvided => Self::NixProvided,
            DependencyAcquisition::VendorCache => Self::VendorCache,
            DependencyAcquisition::BrokeredFetch => Self::BrokeredFetch,
            DependencyAcquisition::Both => Self::Both,
            DependencyAcquisition::Unsupported => Self::Unsupported,
        }
    }
}

/// Candidate-bound supply-chain evidence. Hashes are SHA-256 hex digests and
/// references point at immutable artifacts, never at mutable prose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DependencyEvidence {
    pub lockfile_sha256: String,
    pub vendor_sha256: String,
    pub sbom_ref: String,
    pub sbom_sha256: String,
    pub license_report_ref: String,
    pub license_report_sha256: String,
    pub advisory_report_ref: String,
    pub advisory_report_sha256: String,
}

impl DependencyEvidence {
    pub fn validate(&self, acquisition: DependencyAcquisition) -> Result<(), DependencyError> {
        if !acquisition.requires_evidence() {
            return Ok(());
        }
        validate_sha256("lockfile", &self.lockfile_sha256)?;
        validate_sha256("vendor", &self.vendor_sha256)?;
        for (name, reference, sha256) in [
            ("sbom", self.sbom_ref.as_str(), self.sbom_sha256.as_str()),
            (
                "license",
                self.license_report_ref.as_str(),
                self.license_report_sha256.as_str(),
            ),
            (
                "advisory",
                self.advisory_report_ref.as_str(),
                self.advisory_report_sha256.as_str(),
            ),
        ] {
            if reference.trim().is_empty() {
                return Err(DependencyError::MissingEvidence(name));
            }
            if !is_safe_relative_path(reference) {
                return Err(DependencyError::Workspace(format!(
                    "{name} evidence reference must be a safe relative path"
                )));
            }
            validate_sha256(name, sha256)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VendorWriteMode {
    Atomic,
    InPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CredentialMode {
    None,
    Ambient,
}

/// Trusted adapter acquisition contract. Command vectors are copied from the
/// shared Core adapter registry; model/config data can only select a known
/// adapter and validated paths, never arbitrary argv.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AdapterAcquisitionContract {
    pub adapter: String,
    pub registry: String,
    pub allowed_registries: Vec<String>,
    pub lockfile_path: String,
    pub lockfile_sha256: String,
    pub vendor_path: String,
    pub write_mode: VendorWriteMode,
    pub credentials: CredentialMode,
    pub execute_checks: bool,
    pub fetch_command: Vec<String>,
    pub vendor_command: Vec<String>,
}

impl AdapterAcquisitionContract {
    pub fn new(planning: &PlanningDependencyPlan) -> Result<Self, DependencyError> {
        let (fetch_command, vendor_command, _registries) = adapter_commands(
            &planning.adapter,
            &planning.lockfile_path,
            &planning.vendor_path,
        )
        .map_err(DependencyError::Invalid)?;
        Ok(Self {
            adapter: planning.adapter.clone(),
            registry: planning.registry.clone(),
            allowed_registries: planning.allowed_registries.clone(),
            lockfile_path: planning.lockfile_path.clone(),
            lockfile_sha256: planning.lockfile_sha256.clone(),
            vendor_path: planning.vendor_path.clone(),
            write_mode: VendorWriteMode::Atomic,
            credentials: CredentialMode::None,
            execute_checks: false,
            fetch_command,
            vendor_command,
        })
    }

    pub fn validate(&self) -> Result<(), DependencyError> {
        if !is_known_adapter(&self.adapter) {
            return Err(DependencyError::Invalid(format!(
                "unknown dependency adapter `{}`",
                self.adapter
            )));
        }
        if self.registry.trim().is_empty() {
            return Err(DependencyError::Invalid(
                "brokered fetch registry is required".into(),
            ));
        }
        if self.allowed_registries.is_empty()
            || self
                .allowed_registries
                .iter()
                .any(|registry| registry.trim().is_empty())
        {
            return Err(DependencyError::Invalid(
                "brokered fetch requires a non-empty registry allowlist".into(),
            ));
        }
        if !registry_allowed(&self.registry, &self.allowed_registries) {
            return Err(DependencyError::RegistryNotAllowlisted(
                self.registry.clone(),
            ));
        }
        if !is_safe_relative_path(&self.lockfile_path) {
            return Err(DependencyError::Invalid(
                "lockfile/manifest path must be a safe relative path".into(),
            ));
        }
        validate_sha256("lockfile", &self.lockfile_sha256)?;
        if !is_safe_relative_path(&self.vendor_path) {
            return Err(DependencyError::Invalid(
                "vendor path must be a safe relative path".into(),
            ));
        }
        if self.write_mode != VendorWriteMode::Atomic {
            return Err(DependencyError::NonAtomicVendorWrite);
        }
        if self.credentials != CredentialMode::None {
            return Err(DependencyError::CredentialsNotAllowed);
        }
        if self.execute_checks {
            return Err(DependencyError::Invalid(
                "brokered fetch may not execute checks".into(),
            ));
        }
        let (expected_fetch, expected_vendor, _) =
            adapter_commands(&self.adapter, &self.lockfile_path, &self.vendor_path)
                .map_err(DependencyError::Invalid)?;
        if !command_eq(&self.fetch_command, &expected_fetch) {
            return Err(DependencyError::InvalidCommand(
                "fetch command must match the trusted adapter template".into(),
            ));
        }
        if !command_eq(&self.vendor_command, &expected_vendor) {
            return Err(DependencyError::InvalidCommand(
                "vendor command must match the trusted adapter template".into(),
            ));
        }
        for command in [&self.fetch_command, &self.vendor_command] {
            if command.is_empty()
                || command.iter().any(|token| {
                    token.is_empty() || token.len() > 512 || token.chars().any(char::is_control)
                })
            {
                return Err(DependencyError::InvalidCommand(
                    "dependency command contains an empty or unsafe token".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn fetch_command(&self) -> &[String] {
        &self.fetch_command
    }

    pub fn vendor_command(&self) -> &[String] {
        &self.vendor_command
    }
}

/// Generic dependency execution plan. Old Cargo-specific shapes (`kind`/`rust`
/// fields or Cargo-only commands) are rejected by `deny_unknown_fields` and
/// adapter command validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DependencyPlan {
    pub schema_version: u32,
    pub planning: PlanningDependencyPlan,
    pub adapter: String,
    #[serde(default)]
    pub ecosystem: String,
    pub acquisition: DependencyAcquisition,
    pub evidence: DependencyEvidence,
    #[serde(default)]
    pub contract: Option<AdapterAcquisitionContract>,
    #[serde(default)]
    pub lockfile_path: String,
    #[serde(default)]
    pub vendor_path: String,
}

impl DependencyPlan {
    pub fn from_planning(
        planning: &PlanningDependencyPlan,
        evidence: DependencyEvidence,
        contract: Option<AdapterAcquisitionContract>,
    ) -> Result<Self, DependencyError> {
        let adapter = planning.adapter.clone();
        let ecosystem = manifest_adapter(&adapter)
            .map(|adapter| adapter.ecosystem.clone())
            .unwrap_or_else(|| "unknown".into());
        let plan = Self {
            schema_version: DEPENDENCY_SCHEMA_VERSION,
            planning: planning.clone(),
            adapter,
            ecosystem,
            acquisition: planning.strategy.into(),
            evidence,
            contract,
            lockfile_path: planning.lockfile_path.clone(),
            vendor_path: planning.vendor_path.clone(),
        };
        plan.validate()?;
        Ok(plan)
    }

    pub fn commands(&self) -> Option<&AdapterAcquisitionContract> {
        self.contract.as_ref()
    }

    /// Workspace paths that brokered dependency acquisition may generate
    /// alongside the model-authored candidate. The vendor tree carries the
    /// vendored sources and supply-chain evidence needed by offline checks in
    /// the verifier's clean worktree. These paths are candidate-scope inputs
    /// only; they never widen model tool write authorization.
    pub fn generated_candidate_paths(&self) -> Vec<String> {
        if !self.acquisition.uses_broker() {
            return Vec::new();
        }
        let path = self.vendor_path.trim();
        if path.is_empty() || path == "." || !is_safe_relative_path(path) {
            return Vec::new();
        }
        vec![path.to_owned()]
    }

    pub fn validate(&self) -> Result<(), DependencyError> {
        if self.schema_version != DEPENDENCY_SCHEMA_VERSION {
            return Err(DependencyError::Invalid(
                "unsupported dependency schema version".into(),
            ));
        }
        self.planning.validate().map_err(DependencyError::Invalid)?;
        if self.adapter != self.planning.adapter {
            return Err(DependencyError::Invalid(
                "dependency plan adapter must match the planning adapter".into(),
            ));
        }
        if !is_known_adapter(&self.adapter) {
            return Err(DependencyError::Invalid(format!(
                "unknown dependency adapter `{}`",
                self.adapter
            )));
        }
        if self.acquisition != DependencyAcquisition::from(self.planning.strategy) {
            return Err(DependencyError::Invalid(
                "dependency acquisition must match the planning strategy".into(),
            ));
        }
        if self.acquisition == DependencyAcquisition::NotRequired {
            if !self.planning.items.is_empty() || self.contract.is_some() {
                return Err(DependencyError::Invalid(
                    "a not-required dependency plan cannot carry acquisition contracts".into(),
                ));
            }
            return Ok(());
        }
        if matches!(
            self.acquisition,
            DependencyAcquisition::NixProvided | DependencyAcquisition::Unsupported
        ) {
            if self.contract.is_some() {
                return Err(DependencyError::Invalid(
                    "a non-acquiring dependency plan cannot carry an acquisition contract".into(),
                ));
            }
            return Ok(());
        }
        self.evidence.validate(self.acquisition)?;
        if self.lockfile_path != self.planning.lockfile_path
            || self.vendor_path != self.planning.vendor_path
        {
            return Err(DependencyError::Invalid(
                "dependency execution paths must match the planning contract".into(),
            ));
        }
        if self.evidence.lockfile_sha256 != self.planning.lockfile_sha256 {
            return Err(DependencyError::EvidenceMismatch(
                "lockfile digest differs from planning".into(),
            ));
        }
        let contract = self.contract.as_ref().ok_or_else(|| {
            DependencyError::Invalid(
                "dependency acquisition requires a trusted adapter contract".into(),
            )
        })?;
        contract.validate()?;
        if contract.adapter != self.planning.adapter {
            return Err(DependencyError::Invalid(
                "dependency contract adapter must match the planning adapter".into(),
            ));
        }
        if contract.lockfile_path != self.planning.lockfile_path {
            return Err(DependencyError::Invalid(
                "dependency contract lockfile must match the planning contract".into(),
            ));
        }
        if contract.lockfile_sha256 != self.planning.lockfile_sha256 {
            return Err(DependencyError::Invalid(
                "dependency contract lockfile digest must match the planning contract".into(),
            ));
        }
        if contract.vendor_path != self.planning.vendor_path {
            return Err(DependencyError::Invalid(
                "dependency contract vendor path must match the planning contract".into(),
            ));
        }
        if contract.registry != self.planning.registry {
            return Err(DependencyError::Invalid(
                "dependency contract registry must match the planning contract".into(),
            ));
        }
        if !self.acquisition.uses_broker() && contract.credentials != CredentialMode::None {
            return Err(DependencyError::CredentialsNotAllowed);
        }
        Ok(())
    }
}

/// Build a frozen execution plan from the generic planning contract. Evidence
/// hashes are placeholders until acquisition produces candidate-bound evidence;
/// the pinned lock/manifest digest is already computed from the committed tree
/// by Core planning.
pub fn from_frozen_planning(
    planning: &PlanningDependencyPlan,
    sbom_ref: &str,
) -> Result<Option<DependencyPlan>, DependencyError> {
    planning.validate().map_err(DependencyError::Invalid)?;
    if planning.strategy == DependencyStrategy::NotRequired {
        return Ok(None);
    }
    let zero = "0".repeat(64);
    let acquisition = DependencyAcquisition::from(planning.strategy);
    let adapter = manifest_adapter(&planning.adapter)
        .ok_or_else(|| DependencyError::Invalid("unknown dependency adapter".into()))?;
    let _ = adapter;
    let evidence = DependencyEvidence {
        lockfile_sha256: if planning.lockfile_sha256.is_empty() {
            zero.clone()
        } else {
            planning.lockfile_sha256.clone()
        },
        vendor_sha256: zero.clone(),
        sbom_ref: if sbom_ref.trim().is_empty() {
            if planning.sbom_ref.trim().is_empty() {
                "artifacts/sbom.json".into()
            } else {
                planning.sbom_ref.clone()
            }
        } else {
            sbom_ref.into()
        },
        sbom_sha256: zero.clone(),
        license_report_ref: "artifacts/licenses.json".into(),
        license_report_sha256: zero.clone(),
        advisory_report_ref: "artifacts/advisories.json".into(),
        advisory_report_sha256: zero,
    };
    let contract = if acquisition.requires_evidence() {
        Some(AdapterAcquisitionContract::new(planning)?)
    } else {
        None
    };
    let plan = DependencyPlan {
        schema_version: DEPENDENCY_SCHEMA_VERSION,
        planning: planning.clone(),
        adapter: planning.adapter.clone(),
        ecosystem: manifest_adapter(&planning.adapter)
            .map(|adapter| adapter.ecosystem.clone())
            .unwrap_or_else(|| "unknown".into()),
        acquisition,
        evidence,
        contract,
        lockfile_path: planning.lockfile_path.clone(),
        vendor_path: planning.vendor_path.clone(),
    };
    plan.validate()?;
    Ok(Some(plan))
}

/// Build a generic planning plan from a committed-tree inventory and project
/// policy through the shared adapter registry.
pub fn plan_from_inventory(
    inventory: &crate::knowledge::RepositoryInventory,
    policy: &DependencyPolicy,
) -> Result<PlanningDependencyPlan, DependencyError> {
    build_dependency_plan(inventory, policy).map_err(DependencyError::Invalid)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DependencyWorkspaceEvidence {
    pub lockfile_sha256: String,
    pub vendor_sha256: String,
    pub source_replacement: String,
}

impl DependencyPlan {
    /// Candidate-bound verification that the workspace contains the planned
    /// lockfile/manifests and vendor tree. Read-only and fails closed on
    /// missing or unsafe paths.
    pub fn validate_workspace(
        &self,
        root: &Path,
    ) -> Result<DependencyWorkspaceEvidence, DependencyError> {
        self.validate()?;
        if !self.acquisition.requires_evidence() {
            return Ok(DependencyWorkspaceEvidence {
                lockfile_sha256: String::new(),
                vendor_sha256: String::new(),
                source_replacement: String::new(),
            });
        }
        let root_handle = AnchoredWorkspace::open(root)?;
        for manifest in &self.planning.manifests {
            if !root_handle.is_file(&manifest.path)? {
                return Err(DependencyError::Workspace(format!(
                    "manifest is missing: {}",
                    manifest.path
                )));
            }
        }
        if !root_handle.is_file(&self.lockfile_path)? {
            return Err(DependencyError::Workspace(format!(
                "lockfile/manifest is missing: {}",
                self.lockfile_path
            )));
        }
        if self.acquisition.uses_vendor() && !root_handle.is_dir(&self.vendor_path)? {
            return Err(DependencyError::Workspace(format!(
                "vendor directory is missing: {}",
                self.vendor_path
            )));
        }
        let lockfile = root_handle.read(&self.lockfile_path, "lockfile")?;
        let lockfile_sha256 = hex_sha256(&lockfile);
        let vendor_sha256 = if self.acquisition.uses_vendor() {
            let vendor = root_handle.open_dir(&self.vendor_path, "vendor directory")?;
            hash_tree(&vendor)?
        } else {
            String::new()
        };
        Ok(DependencyWorkspaceEvidence {
            lockfile_sha256,
            vendor_sha256,
            source_replacement: format!(
                "{}:{} -> {}",
                self.adapter, self.lockfile_path, self.vendor_path
            ),
        })
    }

    /// Verify the candidate workspace against persisted supply-chain evidence.
    pub fn validate_workspace_evidence(
        &self,
        root: &Path,
        evidence: &DependencyEvidence,
        acquisition: DependencyAcquisition,
    ) -> Result<DependencyWorkspaceEvidence, DependencyError> {
        evidence.validate(acquisition)?;
        if !acquisition.requires_evidence() {
            return Ok(DependencyWorkspaceEvidence {
                lockfile_sha256: String::new(),
                vendor_sha256: String::new(),
                source_replacement: String::new(),
            });
        }
        let workspace = self.validate_workspace(root)?;
        if workspace.lockfile_sha256 != evidence.lockfile_sha256 {
            return Err(DependencyError::EvidenceMismatch("lockfile".into()));
        }
        if acquisition.uses_vendor() && workspace.vendor_sha256 != evidence.vendor_sha256 {
            return Err(DependencyError::EvidenceMismatch("vendor".into()));
        }
        let root = AnchoredWorkspace::open(root)?;
        for (name, reference, expected) in [
            ("sbom", &evidence.sbom_ref, &evidence.sbom_sha256),
            (
                "license",
                &evidence.license_report_ref,
                &evidence.license_report_sha256,
            ),
            (
                "advisory",
                &evidence.advisory_report_ref,
                &evidence.advisory_report_sha256,
            ),
        ] {
            let bytes = root.read(reference, &format!("{name} evidence is unavailable"))?;
            if hex_sha256(&bytes) != *expected {
                return Err(DependencyError::EvidenceMismatch(name.into()));
            }
        }
        Ok(workspace)
    }
}

/// Read-only view of a candidate workspace anchored at an already-opened
/// directory handle. This reduces pathname race exposure; it is not process,
/// credential or OS isolation.
struct AnchoredWorkspace {
    root: Dir,
}

impl AnchoredWorkspace {
    fn open(root: &Path) -> Result<Self, DependencyError> {
        let root = Dir::open_ambient_dir(root, ambient_authority()).map_err(|error| {
            DependencyError::Workspace(format!("workspace root is unavailable: {error}"))
        })?;
        Ok(Self { root })
    }

    fn path(relative: &str) -> Result<&Path, DependencyError> {
        if !is_safe_relative_path(relative) {
            return Err(DependencyError::Workspace(format!(
                "unsafe dependency path: {relative}"
            )));
        }
        Ok(Path::new(relative))
    }

    fn is_file(&self, relative: &str) -> Result<bool, DependencyError> {
        Ok(self.root.is_file(Self::path(relative)?))
    }

    fn is_dir(&self, relative: &str) -> Result<bool, DependencyError> {
        Ok(self.root.is_dir(Self::path(relative)?))
    }

    fn read(&self, relative: &str, label: &str) -> Result<Vec<u8>, DependencyError> {
        self.root
            .read(Self::path(relative)?)
            .map_err(|error| DependencyError::Workspace(format!("{label}: {error}")))
    }

    fn open_dir(&self, relative: &str, label: &str) -> Result<Dir, DependencyError> {
        self.root
            .open_dir(Self::path(relative)?)
            .map_err(|error| DependencyError::Workspace(format!("{label}: {error}")))
    }
}

fn hash_tree(vendor: &Dir) -> Result<String, DependencyError> {
    let mut entries = Vec::new();
    collect_files(vendor, "", &mut entries)?;
    entries.sort();
    let mut hasher = Sha256::new();
    for (relative, bytes) in entries {
        hasher.update(relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn collect_files(
    directory: &Dir,
    prefix: &str,
    entries: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), DependencyError> {
    if entries.len() > 200_000 {
        return Err(DependencyError::Workspace(
            "vendor tree exceeds its entry bound".into(),
        ));
    }
    let mut children = directory
        .entries()
        .map_err(|error| DependencyError::Workspace(format!("vendor directory: {error}")))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| DependencyError::Workspace(format!("vendor entry: {error}")))?;
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let name = child.file_name();
        let name = name.to_string_lossy();
        let relative = if prefix.is_empty() {
            name.into_owned()
        } else {
            format!("{prefix}/{name}")
        };
        let file_type = child
            .file_type()
            .map_err(|error| DependencyError::Workspace(format!("vendor metadata: {error}")))?;
        if file_type.is_symlink() {
            return Err(DependencyError::Workspace(format!(
                "vendor contains a symbolic link: {relative}"
            )));
        }
        if file_type.is_dir() {
            let nested = child.open_dir().map_err(|error| {
                DependencyError::Workspace(format!("vendor directory: {error}"))
            })?;
            collect_files(&nested, &relative, entries)?;
        } else if file_type.is_file() {
            let mut file = child
                .open()
                .map_err(|error| DependencyError::Workspace(format!("vendor file: {error}")))?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| DependencyError::Workspace(format!("vendor file: {error}")))?;
            entries.push((relative, bytes));
        }
    }
    Ok(())
}

fn hex_sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn validate_sha256(field: &'static str, value: &str) -> Result<(), DependencyError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(DependencyError::Invalid(format!(
            "{field} must be a SHA-256 hex digest"
        )));
    }
    Ok(())
}

fn command_eq(command: &[String], expected: &[String]) -> bool {
    command == expected
}

fn normalize_registry(value: &str) -> String {
    manifest_adapters::normalize_registry(value)
}

/// Whether a registry reference matches one of the explicitly allowed
/// registries. Prefix (`registry+`/`sparse+`) and trailing-slash differences
/// are normalized; no wildcard or prefix matching is performed.
pub fn registry_allowed(registry: &str, allowed: &[String]) -> bool {
    let registry = normalize_registry(registry);
    !registry.is_empty()
        && allowed
            .iter()
            .any(|candidate| normalize_registry(candidate) == registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest_adapters::{DependencyPolicy, scan_contents};
    use std::collections::BTreeMap;

    fn evidence() -> DependencyEvidence {
        DependencyEvidence {
            lockfile_sha256: "b".repeat(64),
            vendor_sha256: "c".repeat(64),
            sbom_ref: "artifacts/sbom.json".into(),
            sbom_sha256: "d".repeat(64),
            license_report_ref: "artifacts/licenses.json".into(),
            license_report_sha256: "e".repeat(64),
            advisory_report_ref: "artifacts/advisories.json".into(),
            advisory_report_sha256: "f".repeat(64),
        }
    }

    fn tree(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(path, content)| ((*path).to_owned(), (*content).to_owned()))
            .collect()
    }

    fn plan_for(contents: &[(&str, &str)], policy: &DependencyPolicy) -> DependencyPlan {
        let inventory = scan_contents(&tree(contents));
        let planning = plan_from_inventory(&inventory, policy).unwrap();
        from_frozen_planning(&planning, "artifacts/sbom.json")
            .unwrap()
            .expect("acquisition plan")
    }

    #[test]
    fn generated_candidate_paths_are_limited_to_brokered_vendor_output() {
        let manifest = "[dependencies]\nserde = \"1.0.210\"\n";
        let lockfile = "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n";
        let brokered = plan_for(
            &[("Cargo.toml", manifest), ("Cargo.lock", lockfile)],
            &DependencyPolicy::default(),
        );
        assert_eq!(brokered.acquisition, DependencyAcquisition::BrokeredFetch);
        assert_eq!(
            brokered.generated_candidate_paths(),
            vec!["vendor".to_string()]
        );
        let vendored = plan_for(
            &[
                ("Cargo.toml", manifest),
                ("Cargo.lock", lockfile),
                ("vendor/serde/lib.rs", "pub fn x() {}\n"),
            ],
            &DependencyPolicy::default(),
        );
        assert_eq!(vendored.acquisition, DependencyAcquisition::VendorCache);
        assert!(vendored.generated_candidate_paths().is_empty());
    }

    #[test]
    fn nix_plan_is_nix_provided_without_broker_or_cargo() {
        let inventory = scan_contents(&tree(&[
            ("flake.nix", "{ }\n"),
            ("flake.lock", "{\"nodes\":{\"root\":{\"inputs\":{}}}}\n"),
            ("devenv.nix", "{ }\n"),
        ]));
        let planning = plan_from_inventory(&inventory, &DependencyPolicy::default()).unwrap();
        assert_eq!(planning.strategy, DependencyStrategy::NixProvided);
        let plan = from_frozen_planning(&planning, "artifacts/sbom.json")
            .unwrap()
            .unwrap();
        assert_eq!(plan.acquisition, DependencyAcquisition::NixProvided);
        assert!(plan.contract.is_none());
        assert!(!plan.acquisition.uses_broker());
        assert!(!plan.acquisition.uses_vendor());
        assert!(plan.commands().is_none());
    }

    #[test]
    fn node_python_and_go_use_their_own_adapter_templates_not_cargo() {
        let node = plan_for(
            &[
                ("web/package.json", r#"{"dependencies":{"react":"18.3.1"}}"#),
                ("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            ],
            &DependencyPolicy::default(),
        );
        assert_eq!(node.adapter, "pnpm");
        assert_eq!(node.acquisition, DependencyAcquisition::BrokeredFetch);
        let node_contract = node.contract.as_ref().unwrap();
        assert_eq!(node_contract.fetch_command[0], "pnpm");
        assert!(
            !node_contract
                .fetch_command
                .iter()
                .any(|token| token == "cargo")
        );

        let python = plan_for(
            &[
                (
                    "pyproject.toml",
                    "[project]\ndependencies = [\"requests==2.32.3\"]\n",
                ),
                (
                    "uv.lock",
                    "[[package]]\nname=\"requests\"\nversion=\"2.32.3\"\n",
                ),
            ],
            &DependencyPolicy::default(),
        );
        assert_eq!(python.adapter, "python-uv");
        let python_contract = python.contract.as_ref().unwrap();
        assert_eq!(python_contract.fetch_command[0], "uv");
        assert!(
            python_contract
                .allowed_registries
                .iter()
                .any(|r| r.contains("pypi"))
        );

        let go = plan_for(
            &[(
                "go.mod",
                "module example.com/x\n\nrequire github.com/gin-gonic/gin v1.10.0\n",
            )],
            &DependencyPolicy::default(),
        );
        assert_eq!(go.adapter, "go");
        let go_contract = go.contract.as_ref().unwrap();
        assert_eq!(go_contract.fetch_command, vec!["go", "mod", "download"]);
        assert!(
            go_contract
                .allowed_registries
                .iter()
                .any(|r| r.contains("golang"))
        );
    }

    #[test]
    fn unsupported_manifest_is_explicit_and_never_not_required() {
        let inventory = scan_contents(&tree(&[("pom.xml", "<project/>\n")]));
        let planning = plan_from_inventory(&inventory, &DependencyPolicy::default()).unwrap();
        assert_eq!(planning.strategy, DependencyStrategy::Unsupported);
        assert!(!planning.manifests.is_empty());
        let plan = from_frozen_planning(&planning, "artifacts/sbom.json")
            .unwrap()
            .unwrap();
        assert_eq!(plan.acquisition, DependencyAcquisition::Unsupported);
        assert!(!plan.acquisition.requires_evidence());
        assert!(!plan.acquisition.uses_broker());
        assert!(plan.planning.strategy.requires_acquisition());
    }

    #[test]
    fn generic_validation_rejects_old_shapes_unsafe_paths_and_commands() {
        let legacy = serde_json::json!({
            "schemaVersion": 1,
            "kind": "RUST",
            "acquisition": "BROKERED_FETCH",
            "evidence": evidence(),
            "rust": { "manifestPath": "Cargo.toml" },
            "brokeredFetch": { "fetchCommand": ["cargo", "fetch"] }
        });
        assert!(serde_json::from_value::<DependencyPlan>(legacy).is_err());

        let plan = plan_for(
            &[
                ("Cargo.toml", "[dependencies]\nserde = \"1.0.210\"\n"),
                (
                    "Cargo.lock",
                    "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n",
                ),
            ],
            &DependencyPolicy::default(),
        );
        let mut unsafe_path = plan.clone();
        unsafe_path.planning.lockfile_path = "../Cargo.lock".into();
        assert!(unsafe_path.validate().is_err());

        let mut bad_command = plan.clone();
        bad_command.contract.as_mut().unwrap().fetch_command =
            vec!["sh".into(), "-c".into(), "x".into()];
        assert!(bad_command.validate().is_err());

        let mut bad_evidence = plan.clone();
        bad_evidence.evidence.sbom_ref = "../sbom.json".into();
        assert!(bad_evidence.validate().is_err());
    }

    #[test]
    fn registry_allowlisting_normalizes_prefixes_but_not_wildcards() {
        let allowed = vec![
            "sparse+https://index.crates.io/".into(),
            "https://registry.npmjs.org/".into(),
        ];
        assert!(registry_allowed(
            "registry+https://index.crates.io",
            &allowed
        ));
        assert!(registry_allowed("https://registry.npmjs.org", &allowed));
        assert!(!registry_allowed("https://example.invalid/index", &allowed));
    }

    #[test]
    fn workspace_validation_checks_paths_and_vendor_tree() {
        let root = std::env::temp_dir().join(format!(
            "factory-dependencies-workspace-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(root.join("vendor/serde")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[dependencies]\nserde = \"1.0.210\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("Cargo.lock"),
            "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n",
        )
        .unwrap();
        std::fs::write(root.join("vendor/serde/lib.rs"), "pub fn x() {}\n").unwrap();
        let plan = plan_for(
            &[
                ("Cargo.toml", "[dependencies]\nserde = \"1.0.210\"\n"),
                (
                    "Cargo.lock",
                    "version = 4\n[[package]]\nname=\"serde\"\nversion=\"1.0.210\"\n",
                ),
                ("vendor/serde/lib.rs", "pub fn x() {}\n"),
            ],
            &DependencyPolicy::default(),
        );
        let workspace = plan.validate_workspace(&root).unwrap();
        assert_eq!(workspace.lockfile_sha256.len(), 64);
        assert_eq!(workspace.vendor_sha256.len(), 64);
        let mut mismatched = evidence();
        mismatched.lockfile_sha256 = "a".repeat(64);
        assert!(
            plan.validate_workspace_evidence(
                &root,
                &mismatched,
                DependencyAcquisition::BrokeredFetch
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
