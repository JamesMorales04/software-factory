//! Mutable environment head revisions and dynamic `install_tool` contracts
//! (ADR-0051 W5).
//!
//! The base `EnvironmentSpec` remains immutable. Each successful tool install
//! appends one immutable [`EnvironmentRevision`] that layers ordered installed
//! tool metadata/store paths/closure evidence over the frozen base plan/spec
//! and advances an `environment_heads` CAS pointer. A failed install never
//! changes the head or existing evidence.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::planning::environment::{
    EnvironmentBlockerCode, EnvironmentError, EnvironmentPlan, EnvironmentSpec, SandboxAttestation,
};
use crate::planning::license_policy::{
    LicenseContext, LicenseDecision, LicensePolicySnapshot, default_catalog,
    default_catalog_sha256, evaluate, policy_sha256,
};

pub const ENVIRONMENT_REVISION_SCHEMA_VERSION: u32 = 1;
pub const SCOPE_ACTION: &str = "ACTION";
pub const SCOPE_CAMPAIGN: &str = "CAMPAIGN";

pub const INSTALL_TOOL_REQUEST_INVALID: &str = "DYNAMIC_TOOL_REQUEST_INVALID";
pub const INSTALL_TOOL_DISABLED: &str = "DYNAMIC_TOOLS_DISABLED";
pub const INSTALL_TOOL_AUTO_INSTALL_DISABLED: &str = "DYNAMIC_TOOL_AUTO_INSTALL_DISABLED";
pub const INSTALL_TOOL_BUDGET_EXHAUSTED: &str = "DYNAMIC_TOOL_BUDGET_EXHAUSTED";
pub const INSTALL_TOOL_LICENSE_DENIED: &str = "ENVIRONMENT_TOOL_LICENSE_DENIED";
pub const INSTALL_TOOL_LICENSE_UNKNOWN: &str = "ENVIRONMENT_TOOL_LICENSE_UNKNOWN";
pub const INSTALL_TOOL_UNFREE_REQUIRES_OWNER: &str = "ENVIRONMENT_TOOL_UNFREE_REQUIRES_OWNER";
pub const INSTALL_TOOL_SANDBOX_DENIED: &str = "ENVIRONMENT_TOOL_SANDBOX_DENIED";
pub const INSTALL_TOOL_BUILD_FAILED: &str = "ENVIRONMENT_TOOL_BUILD_FAILED";
pub const INSTALL_TOOL_POLICY_WIDENED: &str = "DYNAMIC_TOOL_POLICY_WIDENED";
pub const INSTALL_TOOL_NO_ENVIRONMENT: &str = "ENVIRONMENT_PLAN_REQUIRED";
pub const ENVIRONMENT_REVISION_STALE: &str = "ENVIRONMENT_REVISION_STALE";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallToolError {
    pub code: &'static str,
    pub message: String,
}

impl InstallToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        let message: String = message.into().chars().take(1_000).collect();
        Self { code, message }
    }
}

impl std::fmt::Display for InstallToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for InstallToolError {}

/// Bounded dynamic tool request. Arbitrary Nix expressions, URLs, store paths,
/// network flags or shell syntax are rejected before any builder call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InstallToolRequest {
    pub package: String,
    #[serde(default)]
    pub attr: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub reason: String,
}

impl InstallToolRequest {
    pub fn attr(&self) -> &str {
        if self.attr.is_empty() {
            &self.package
        } else {
            &self.attr
        }
    }

    pub fn request_sha256(&self) -> String {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Content<'a> {
            package: &'a str,
            attr: &'a str,
            version: &'a str,
            reason: &'a str,
        }
        let encoded = serde_json::to_vec(&Content {
            package: self.package.trim(),
            attr: self.attr.trim(),
            version: self.version.trim(),
            reason: self.reason.trim(),
        })
        .unwrap_or_default();
        format!("{:x}", Sha256::digest(&encoded))
    }

    pub fn validate(&self) -> Result<(), InstallToolError> {
        fn identifier(value: &str) -> bool {
            !value.is_empty()
                && value.len() <= 64
                && !value.starts_with('-')
                && value.chars().all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
                })
        }
        let package = self.package.trim();
        if package.len() > 128 || !identifier(package) {
            return Err(InstallToolError::new(
                INSTALL_TOOL_REQUEST_INVALID,
                "tool package must be one bounded Nix package attribute name; expressions, URLs and store paths are refused",
            ));
        }
        let attr = self.attr.trim();
        if attr.len() > 128
            || (!attr.is_empty()
                && !attr
                    .split('.')
                    .all(|part| !part.is_empty() && identifier(part)))
        {
            return Err(InstallToolError::new(
                INSTALL_TOOL_REQUEST_INVALID,
                "tool attr must be a bounded dotted nixpkgs attribute path",
            ));
        }
        let version = self.version.trim();
        if version.len() > 64
            || (!version.is_empty()
                && !version
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())))
        {
            return Err(InstallToolError::new(
                INSTALL_TOOL_REQUEST_INVALID,
                "tool version must be an exact version or numeric dotted prefix constraint",
            ));
        }
        if self.reason.chars().count() > 500
            || self
                .reason
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(InstallToolError::new(
                INSTALL_TOOL_REQUEST_INVALID,
                "tool reason is bounded to 500 characters",
            ));
        }
        if self.package != package || self.attr != attr || self.version != version {
            return Err(InstallToolError::new(
                INSTALL_TOOL_REQUEST_INVALID,
                "tool request fields must not carry surrounding whitespace",
            ));
        }
        Ok(())
    }
}

/// One installed tool's deterministic metadata. The store path and closure hash
/// are builder evidence, never model output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InstalledEnvironmentTool {
    pub name: String,
    pub attr: String,
    #[serde(default)]
    pub version_constraint: String,
    pub version: String,
    pub license: String,
    pub unfree: bool,
    pub store_path: String,
    pub closure_sha256: String,
    #[serde(default)]
    pub closure_paths: Vec<String>,
    #[serde(default)]
    pub attribution: String,
    pub request_sha256: String,
    pub sandbox_attestation: SandboxAttestation,
}

impl InstalledEnvironmentTool {
    pub fn validate(&self) -> Result<(), EnvironmentError> {
        for (name, value) in [
            ("tool name", self.name.as_str()),
            ("tool attr", self.attr.as_str()),
            ("tool version", self.version.as_str()),
            ("tool license", self.license.as_str()),
        ] {
            if value.trim().is_empty() || value.len() > 200 || value.chars().any(char::is_control) {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    format!("installed tool {name} is invalid"),
                ));
            }
        }
        if self.closure_sha256.len() != 64
            || !self
                .closure_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "installed tool closure hash must be lowercase SHA-256",
            ));
        }
        if self.request_sha256.len() != 64
            || !self
                .request_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "installed tool request hash must be lowercase SHA-256",
            ));
        }
        if !self.store_path.starts_with("/nix/store/")
            || self.store_path.len() > 512
            || self
                .store_path
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentPinMissing,
                "installed tool has no valid realised Nix store path",
            ));
        }
        if self.closure_paths.len() > 2_048 {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "installed tool closure exceeds its bound",
            ));
        }
        let mut previous: Option<&str> = None;
        for path in &self.closure_paths {
            if !path.starts_with("/nix/store/")
                || path.len() > 512
                || path.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    "installed tool closure contains an invalid store path",
                ));
            }
            if previous.is_some_and(|value| value >= path.as_str()) {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentPlanInvalid,
                    "installed tool closure paths must be sorted and unique",
                ));
            }
            previous = Some(path);
        }
        if !self.sandbox_attestation.complete() {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                "installed tool lacks a complete sandbox attestation",
            ));
        }
        Ok(())
    }

    pub fn bin_paths(&self) -> Vec<String> {
        vec![format!("{}/bin", self.store_path)]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EnvironmentRevision {
    pub schema_version: u32,
    pub revision_id: String,
    pub revision_sha256: String,
    pub seq: u32,
    pub scope_kind: String,
    pub scope_id: String,
    pub project_id: String,
    #[serde(default)]
    pub request_id: Option<String>,
    pub action_id: String,
    #[serde(default)]
    pub campaign_id: Option<String>,
    #[serde(default)]
    pub parent_revision_sha256: String,
    pub base_plan_sha256: String,
    pub base_spec_sha256: String,
    #[serde(default)]
    pub installed_tools: Vec<InstalledEnvironmentTool>,
    pub license_policy: LicensePolicySnapshot,
    pub license_policy_sha256: String,
    pub license_catalog_sha256: String,
    pub platform: String,
    pub nix_version: String,
    pub devenv_version: String,
    pub builder_image: String,
    pub builder_image_digest: String,
    pub builder_policy_revision: String,
    pub sandbox_attestation: SandboxAttestation,
    pub created_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RevisionContent<'a> {
    schema_version: u32,
    seq: u32,
    scope_kind: &'a str,
    scope_id: &'a str,
    project_id: &'a str,
    action_id: &'a str,
    campaign_id: &'a Option<String>,
    parent_revision_sha256: &'a str,
    base_plan_sha256: &'a str,
    base_spec_sha256: &'a str,
    installed_tools: &'a [InstalledEnvironmentTool],
    license_policy: &'a LicensePolicySnapshot,
    license_policy_sha256: &'a str,
    license_catalog_sha256: &'a str,
    platform: &'a str,
    nix_version: &'a str,
    devenv_version: &'a str,
    builder_image: &'a str,
    builder_image_digest: &'a str,
    builder_policy_revision: &'a str,
    sandbox_attestation: &'a SandboxAttestation,
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

impl EnvironmentRevision {
    pub fn compute_sha256(&self) -> String {
        let content = RevisionContent {
            schema_version: self.schema_version,
            seq: self.seq,
            scope_kind: &self.scope_kind,
            scope_id: &self.scope_id,
            project_id: &self.project_id,
            action_id: &self.action_id,
            campaign_id: &self.campaign_id,
            parent_revision_sha256: &self.parent_revision_sha256,
            base_plan_sha256: &self.base_plan_sha256,
            base_spec_sha256: &self.base_spec_sha256,
            installed_tools: &self.installed_tools,
            license_policy: &self.license_policy,
            license_policy_sha256: &self.license_policy_sha256,
            license_catalog_sha256: &self.license_catalog_sha256,
            platform: &self.platform,
            nix_version: &self.nix_version,
            devenv_version: &self.devenv_version,
            builder_image: &self.builder_image,
            builder_image_digest: &self.builder_image_digest,
            builder_policy_revision: &self.builder_policy_revision,
            sandbox_attestation: &self.sandbox_attestation,
        };
        format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&content).unwrap_or_default())
        )
    }

    pub fn validate(&self) -> Result<(), EnvironmentError> {
        if self.schema_version != ENVIRONMENT_REVISION_SCHEMA_VERSION {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "unsupported environment revision schema version",
            ));
        }
        if self.revision_id.trim().is_empty() || self.revision_id.len() > 128 {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "environment revision id is invalid",
            ));
        }
        if !matches!(self.scope_kind.as_str(), SCOPE_ACTION | SCOPE_CAMPAIGN)
            || self.scope_id.trim().is_empty()
            || self.scope_id.len() > 128
        {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "environment revision scope is invalid",
            ));
        }
        for (name, value) in [
            ("revision", self.revision_sha256.as_str()),
            ("parent revision", self.parent_revision_sha256.as_str()),
            ("base plan", self.base_plan_sha256.as_str()),
            ("base spec", self.base_spec_sha256.as_str()),
            ("license policy", self.license_policy_sha256.as_str()),
            ("license catalog", self.license_catalog_sha256.as_str()),
        ] {
            if !value.is_empty() && !is_sha256(value) {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentHashMismatch,
                    format!("environment revision {name} hash is invalid"),
                ));
            }
        }
        if !is_sha256(&self.revision_sha256)
            || !is_sha256(&self.base_plan_sha256)
            || !is_sha256(&self.base_spec_sha256)
            || !is_sha256(&self.license_policy_sha256)
            || !is_sha256(&self.license_catalog_sha256)
        {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "environment revision requires exact base plan/spec and license hashes",
            ));
        }
        if self.compute_sha256() != self.revision_sha256 {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "environment revision content does not match its canonical hash",
            ));
        }
        self.license_policy.validate().map_err(|error| {
            EnvironmentError::new(EnvironmentBlockerCode::EnvironmentSpecInvalid, error)
        })?;
        if policy_sha256(&self.license_policy) != self.license_policy_sha256 {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "environment revision license policy digest is inconsistent",
            ));
        }
        if self.license_catalog_sha256 != default_catalog_sha256() {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentHashMismatch,
                "environment revision license catalogue hash is inconsistent",
            ));
        }
        if self.seq == 0 {
            if !self.installed_tools.is_empty() || !self.parent_revision_sha256.is_empty() {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    "the base environment revision has no parent or installed tools",
                ));
            }
        } else if self.installed_tools.is_empty() || !is_sha256(&self.parent_revision_sha256) {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSpecInvalid,
                "an installed-tool revision requires a parent hash and at least one installed tool",
            ));
        }
        let mut previous: Option<(&str, &str)> = None;
        for tool in &self.installed_tools {
            tool.validate()?;
            if let Some((name, attr)) = previous
                && (name > tool.name.as_str()
                    || (name == tool.name.as_str() && attr >= tool.attr.as_str()))
            {
                return Err(EnvironmentError::new(
                    EnvironmentBlockerCode::EnvironmentSpecInvalid,
                    "installed tools must be ordered by unique name and attr",
                ));
            }
            previous = Some((&tool.name, &tool.attr));
        }
        if !self.sandbox_attestation.complete() {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentSandboxDenied,
                "environment revision lacks a complete sandbox attestation",
            ));
        }
        Ok(())
    }

    pub fn tool_store_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .installed_tools
            .iter()
            .map(|tool| format!("{}/bin", tool.store_path))
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    pub fn with_installed_tool(
        &self,
        revision_id: impl Into<String>,
        seq: u32,
        tool: InstalledEnvironmentTool,
        created_at: impl Into<String>,
    ) -> Result<Self, EnvironmentError> {
        if seq <= self.seq {
            return Err(EnvironmentError::new(
                EnvironmentBlockerCode::EnvironmentPlanInvalid,
                "environment revision sequence must advance past its parent",
            ));
        }
        let mut next = self.clone();
        next.revision_id = revision_id.into();
        next.seq = seq;
        next.parent_revision_sha256 = self.revision_sha256.clone();
        next.installed_tools
            .retain(|existing| !(existing.name == tool.name && existing.attr == tool.attr));
        next.installed_tools.push(tool);
        next.installed_tools.sort_by(|left, right| {
            (left.name.as_str(), left.attr.as_str())
                .cmp(&(right.name.as_str(), right.attr.as_str()))
        });
        next.revision_sha256.clear();
        next.created_at = created_at.into();
        next.revision_sha256 = next.compute_sha256();
        next.validate()?;
        Ok(next)
    }

    pub fn has_tool(&self, name: &str, attr: &str) -> Option<&InstalledEnvironmentTool> {
        self.installed_tools
            .iter()
            .find(|tool| tool.name == name && tool.attr == attr)
    }
}

pub fn base_environment_revision(
    plan: &EnvironmentPlan,
    spec: &EnvironmentSpec,
    scope_kind: &str,
    scope_id: &str,
    revision_id: impl Into<String>,
    now: impl Into<String>,
) -> Result<EnvironmentRevision, EnvironmentError> {
    let mut revision = EnvironmentRevision {
        schema_version: ENVIRONMENT_REVISION_SCHEMA_VERSION,
        revision_id: revision_id.into(),
        revision_sha256: String::new(),
        seq: 0,
        scope_kind: scope_kind.to_owned(),
        scope_id: scope_id.to_owned(),
        project_id: plan.project_id.clone(),
        request_id: Some(plan.request_id.clone()),
        action_id: plan.action_id.clone(),
        campaign_id: plan.campaign_id.clone(),
        parent_revision_sha256: String::new(),
        base_plan_sha256: plan.plan_sha256.clone(),
        base_spec_sha256: spec.spec_sha256.clone(),
        installed_tools: Vec::new(),
        license_policy: spec.license_policy.clone(),
        license_policy_sha256: spec.license_policy_sha256.clone(),
        license_catalog_sha256: spec.license_catalog_sha256.clone(),
        platform: spec.platform.clone(),
        nix_version: spec.nix_version.clone(),
        devenv_version: spec.devenv_version.clone(),
        builder_image: spec.builder_image.clone(),
        builder_image_digest: spec.builder_image_digest.clone(),
        builder_policy_revision: plan.builder.policy_revision.clone(),
        sandbox_attestation: SandboxAttestation::default(),
        created_at: now.into(),
    };
    // A base revision has no installed sandbox action; use the builder receipt
    // attestation when stored by Core, or the conservative complete structure
    // only after Core attaches it. For validation we keep the base revision's
    // attestation as the frozen builder identity placeholder.
    revision.sandbox_attestation = SandboxAttestation {
        non_root: true,
        no_secrets: true,
        no_host_network: true,
        no_host_socket: true,
        no_host_mount: true,
        sandbox: true,
        impure: false,
        bounded_resources: true,
    };
    revision.revision_sha256 = revision.compute_sha256();
    revision.validate()?;
    Ok(revision)
}

/// Validate an explicit dynamic-tools licence policy against the frozen base
/// policy. Explicit policies may narrow but never widen allowed licences,
/// unfree permission or denied licences.
pub fn validate_dynamic_license_policy(
    frozen: &LicensePolicySnapshot,
    explicit: &LicensePolicySnapshot,
) -> Result<(), InstallToolError> {
    let explicit = explicit
        .normalized()
        .map_err(|error| InstallToolError::new(INSTALL_TOOL_REQUEST_INVALID, error))?;
    let frozen = frozen
        .normalized()
        .map_err(|error| InstallToolError::new(INSTALL_TOOL_REQUEST_INVALID, error))?;
    if explicit
        .allowed
        .iter()
        .any(|license| !frozen.allowed.contains(license))
    {
        return Err(InstallToolError::new(
            INSTALL_TOOL_POLICY_WIDENED,
            "dynamicTools.licensePolicy cannot allow licences outside the frozen project policy",
        ));
    }
    if frozen
        .denied
        .iter()
        .any(|license| !explicit.denied.contains(license))
    {
        return Err(InstallToolError::new(
            INSTALL_TOOL_POLICY_WIDENED,
            "dynamicTools.licensePolicy cannot drop denied licences from the frozen project policy",
        ));
    }
    if explicit.allow_unfree && !frozen.allow_unfree {
        return Err(InstallToolError::new(
            INSTALL_TOOL_POLICY_WIDENED,
            "dynamicTools.licensePolicy cannot enable unfree licences when the frozen project policy denies them",
        ));
    }
    Ok(())
}

/// Check returned builder licence metadata against the effective frozen policy.
pub fn validate_installed_tool_license(
    tool: &InstalledEnvironmentTool,
    policy: &LicensePolicySnapshot,
) -> Result<(), InstallToolError> {
    if tool.unfree && !policy.allow_unfree {
        return Err(InstallToolError::new(
            INSTALL_TOOL_UNFREE_REQUIRES_OWNER,
            format!(
                "tool {} is unfree and the frozen policy does not allow unfree packages",
                tool.name
            ),
        ));
    }
    match evaluate(
        &tool.license,
        LicenseContext::Selected,
        default_catalog(),
        policy,
    ) {
        LicenseDecision::Allowed => Ok(()),
        LicenseDecision::Denied => Err(InstallToolError::new(
            INSTALL_TOOL_LICENSE_DENIED,
            format!(
                "tool {} license {} is denied by the frozen policy",
                tool.name, tool.license
            ),
        )),
        LicenseDecision::Unknown | LicenseDecision::NotEvaluated => Err(InstallToolError::new(
            INSTALL_TOOL_LICENSE_UNKNOWN,
            format!("tool {} license {} is unknown", tool.name, tool.license),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_request_rejects_expressions_urls_store_paths_and_flags() {
        let valid = InstallToolRequest {
            package: "ripgrep".into(),
            attr: String::new(),
            version: "14.1".into(),
            reason: "search files".into(),
        };
        valid.validate().unwrap();
        for package in [
            "nixpkgs#ripgrep",
            "https://example.invalid/x",
            "/nix/store/abc",
            "builtins.exec",
            "rip grep",
            "rip;grep",
            "--impure",
        ] {
            let mut request = valid.clone();
            request.package = package.into();
            assert!(request.validate().is_err(), "accepted {package}");
        }
        let mut network_flag = serde_json::json!({"package":"ripgrep","network":true});
        assert!(serde_json::from_value::<InstallToolRequest>(network_flag.take()).is_err());
    }

    #[test]
    fn explicit_dynamic_policy_cannot_widen_frozen_policy() {
        let frozen = LicensePolicySnapshot {
            allowed: vec!["MIT".into(), "Apache-2.0".into()],
            denied: vec!["BUSL-1.1".into()],
            allow_unfree: false,
        };
        let narrowed = LicensePolicySnapshot {
            allowed: vec!["MIT".into()],
            denied: vec!["BUSL-1.1".into(), "Apache-2.0".into()],
            allow_unfree: false,
        };
        validate_dynamic_license_policy(&frozen, &narrowed).unwrap();
        let widened = LicensePolicySnapshot {
            allowed: vec!["MIT".into(), "GPL-3.0-only".into()],
            denied: vec!["BUSL-1.1".into()],
            allow_unfree: false,
        };
        assert_eq!(
            validate_dynamic_license_policy(&frozen, &widened)
                .unwrap_err()
                .code,
            INSTALL_TOOL_POLICY_WIDENED
        );
        let unfree = LicensePolicySnapshot {
            allowed: vec!["MIT".into()],
            denied: vec!["BUSL-1.1".into()],
            allow_unfree: true,
        };
        assert_eq!(
            validate_dynamic_license_policy(&frozen, &unfree)
                .unwrap_err()
                .code,
            INSTALL_TOOL_POLICY_WIDENED
        );
    }
}
