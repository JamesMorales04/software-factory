//! Typed, advisory Intelligent Lead planning domain.
//!
//! This module owns deterministic validation of model-informed proposals and
//! standing delegation snapshots. It performs no I/O, grants no execution
//! authority, and does not activate autonomous start. Core persistence and
//! policy remain responsible for issuance, reservation, revocation and
//! Campaign transitions.
//!
//! Decision mechanisms: semantic assessment is `MODEL` input; proposal,
//! scope, dependency, budget, risk and route checks are `DETERMINISTIC`; the
//! end-to-end planning path is `HYBRID`. Model output never grants authority.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::ActionSpec;
use crate::execution_policy::{OperationLimits, ProgressPolicy};
use crate::planning::environment::EnvironmentProposal;

/// High technical representation ceilings, never productivity caps. Owner
/// budgets are optional and null means unlimited.
pub const MAX_WORK_GRAPH_UNITS: usize = 4_096;
pub const MAX_WORK_UNIT_PREDECESSORS: usize = 2_048;
pub const MAX_UNIT_ID_CHARS: usize = 64;
pub const MAX_UNIT_DESCRIPTION_CHARS: usize = 8_000;
pub const MAX_GRAPH_TASKS: usize = 4_096;
/// Technical per-check timeout ceiling (seven days). A check timeout is a
/// per-operation safety bound, not a Campaign wall-clock deadline.
pub const MAX_CHECK_TIMEOUT_SECS: u32 = 7 * 24 * 60 * 60;
pub const MAX_ASSUMPTIONS: usize = 512;
pub const MAX_NOTE_CHARS: usize = 500;
pub const MAX_EVIDENCE_REFS: usize = 512;
pub const MAX_EFFORT_PERSON_HOURS: u32 = 10_000;
/// Technical per-attempt concurrency ceiling. Configured capacity comes from
/// the execution profile's `maxInFlightOperations`.
pub const MAX_TECHNICAL_PARALLEL: u32 = 32;

/// Bounded advisory text used when a model omits or overruns the next-action
/// field. It never creates a proposal, plan, Campaign or authority.
/// High technical representation bound for open check tags.
pub const MAX_CHECK_TAGS: usize = 256;

pub const SUGGESTED_NEXT_ACTION_REVIEW: &str = "Review the assessment before proceeding.";
pub const SUGGESTED_NEXT_ACTION_NO_ACTION: &str = "No action required; answer only.";

/// Legacy V1 evidence bounds. They remain only to validate the exact bytes of
/// historical grants; no V2 admission path uses them.
pub const LEGACY_MAX_CAMPAIGN_IMPLEMENTER_RUNS: usize = 64;
pub const LEGACY_MAX_DELEGATION_REQUESTS: u32 = 16;
pub const LEGACY_MAX_CUMULATIVE_SESSIONS: u32 = 256;
pub const LEGACY_MAX_CUMULATIVE_ATTEMPTS: u32 = 512;
pub const LEGACY_MAX_LEAD_SESSIONS: u32 =
    (MAX_GRAPH_TASKS * LEGACY_MAX_CAMPAIGN_IMPLEMENTER_RUNS) as u32;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LeadError {
    #[error("invalid identity: {0}")]
    Identity(String),
    #[error("invalid delegation: {0}")]
    Delegation(String),
    #[error("invalid assessment: {0}")]
    Assessment(String),
    #[error("transient model assessment failure: {0}")]
    TransientAssessment(String),
    #[error("invalid proposal: {0}")]
    Proposal(String),
    #[error("invalid work graph: {0}")]
    WorkGraph(String),
    #[error("invalid budget: {0}")]
    Budget(String),
    #[error("invalid route: {0}")]
    Route(String),
    #[error("invalid state transition: {0}")]
    State(String),
    #[error("invalid bounded field: {0}")]
    Field(String),
    #[error("invalid path: {0}")]
    Path(String),
    #[error("duplicate value: {0}")]
    Duplicate(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ObjectiveClass {
    Feature,
    Maintenance,
    Refactor,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum RiskClass {
    R0,
    R1,
    R2,
    R3,
}

pub const MAX_TAXONOMY_TOKEN_CHARS: usize = 100;
pub const MAX_TAXONOMY_ITEMS: usize = 256;

/// Taxonomy tokens (capabilities, check kinds and check tags) are open data.
/// They are validated as bounded lowercase identifiers, never matched against
/// a closed enum or allowlist.
pub fn is_taxonomy_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TAXONOMY_TOKEN_CHARS
        && !value.chars().any(char::is_whitespace)
        && !value.chars().any(char::is_control)
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/' | b'@' | b'+')
        })
}

/// Risk classes use their configured token spelling (for example `R0`..`R3`)
/// rather than the lowercase taxonomy slug grammar.
pub fn is_risk_class_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && !value.chars().any(char::is_whitespace)
        && !value.chars().any(char::is_control)
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':'))
}

pub fn validate_taxonomy_tokens(name: &str, values: &[String]) -> Result<(), LeadError> {
    if values.len() > MAX_TAXONOMY_ITEMS {
        return Err(LeadError::Field(format!(
            "{name} holds more than {MAX_TAXONOMY_ITEMS} tokens"
        )));
    }
    for value in values {
        if !is_taxonomy_token(value) {
            return Err(LeadError::Field(format!(
                "{name} contains invalid token {value:?}"
            )));
        }
    }
    unique_values(name, values)
}

/// Configurable project quality policy. Presets are data owned by discovery or
/// clients; Core validates only the configured kind/tag requirements.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct QualityPolicy {
    #[serde(default)]
    pub required_kinds: Vec<String>,
    #[serde(default)]
    pub required_tags: Vec<String>,
}

impl QualityPolicy {
    pub fn validate(&self) -> Result<(), LeadError> {
        validate_taxonomy_tokens("qualityProfile.requiredKinds", &self.required_kinds)?;
        validate_taxonomy_tokens("qualityProfile.requiredTags", &self.required_tags)
    }

    pub fn is_empty(&self) -> bool {
        self.required_kinds.is_empty() && self.required_tags.is_empty()
    }
}

pub const DEFAULT_ALLOWED_LICENSES: &[&str] = &["MIT", "Apache-2.0", "BSD-3-Clause"];

/// Configurable per-project license policy. W2 stores and freezes the contract;
/// environment license evaluation consumes it in a later wave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LicensePolicy {
    #[serde(default = "default_allowed_licenses")]
    pub allowed: Vec<String>,
    #[serde(default)]
    pub denied: Vec<String>,
    #[serde(default)]
    pub allow_unfree: bool,
}

fn default_allowed_licenses() -> Vec<String> {
    DEFAULT_ALLOWED_LICENSES
        .iter()
        .map(|license| (*license).to_owned())
        .collect()
}

impl Default for LicensePolicy {
    fn default() -> Self {
        Self {
            allowed: default_allowed_licenses(),
            denied: Vec::new(),
            allow_unfree: false,
        }
    }
}

impl LicensePolicy {
    pub fn validate(&self) -> Result<(), LeadError> {
        validate_license_ids("licensePolicy.allowed", &self.allowed)?;
        validate_license_ids("licensePolicy.denied", &self.denied)
    }
}

fn validate_license_ids(name: &str, values: &[String]) -> Result<(), LeadError> {
    if values.len() > MAX_TAXONOMY_ITEMS {
        return Err(LeadError::Field(format!(
            "{name} holds more than {MAX_TAXONOMY_ITEMS} licenses"
        )));
    }
    for value in values {
        if value.is_empty()
            || value.len() > MAX_TAXONOMY_TOKEN_CHARS
            || value.chars().any(char::is_whitespace)
            || value.chars().any(char::is_control)
            || !value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'+' | b'_')
            })
        {
            return Err(LeadError::Field(format!(
                "{name} contains invalid license identifier {value:?}"
            )));
        }
    }
    unique_values(name, values)
}

fn default_dynamic_tools_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExplicitDynamicLicensePolicy {
    pub allowed: Vec<String>,
    pub denied: Vec<String>,
    pub allow_unfree: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DynamicToolsLicensePolicy {
    Project,
    Explicit(ExplicitDynamicLicensePolicy),
}

impl Default for DynamicToolsLicensePolicy {
    fn default() -> Self {
        Self::Project
    }
}

impl Serialize for DynamicToolsLicensePolicy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Project => serializer.serialize_str("project"),
            Self::Explicit(policy) => policy.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for DynamicToolsLicensePolicy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if value.as_str() == Some("project") {
            return Ok(Self::Project);
        }
        if value.is_object() {
            return serde_json::from_value(value)
                .map(Self::Explicit)
                .map_err(serde::de::Error::custom);
        }
        Err(serde::de::Error::custom(
            "dynamicTools.licensePolicy must be \"project\" or {allowed,denied,allowUnfree}",
        ))
    }
}

impl DynamicToolsLicensePolicy {
    pub fn validate(&self) -> Result<(), LeadError> {
        match self {
            Self::Project => Ok(()),
            Self::Explicit(policy) => {
                validate_license_ids(
                    "environment.dynamicTools.licensePolicy.allowed",
                    &policy.allowed,
                )?;
                validate_license_ids(
                    "environment.dynamicTools.licensePolicy.denied",
                    &policy.denied,
                )
            }
        }
    }

    pub fn explicit_snapshot(
        &self,
    ) -> Option<crate::planning::license_policy::LicensePolicySnapshot> {
        match self {
            Self::Project => None,
            Self::Explicit(policy) => {
                Some(crate::planning::license_policy::LicensePolicySnapshot {
                    allowed: policy.allowed.clone(),
                    denied: policy.denied.clone(),
                    allow_unfree: policy.allow_unfree,
                })
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DynamicToolsConfig {
    #[serde(default = "default_dynamic_tools_true")]
    pub enabled: bool,
    #[serde(default = "default_dynamic_tools_true")]
    pub auto_install: bool,
    #[serde(default)]
    pub license_policy: DynamicToolsLicensePolicy,
    #[serde(default)]
    pub max_tool_installs: Option<u32>,
}

impl Default for DynamicToolsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_install: true,
            license_policy: DynamicToolsLicensePolicy::Project,
            max_tool_installs: None,
        }
    }
}

impl DynamicToolsConfig {
    pub fn validate(&self) -> Result<(), LeadError> {
        self.license_policy.validate()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectEnvironmentConfig {
    #[serde(default)]
    pub dynamic_tools: DynamicToolsConfig,
}

impl ProjectEnvironmentConfig {
    pub fn validate(&self) -> Result<(), LeadError> {
        self.dynamic_tools.validate()
    }
}

/// Project documentation baseline. `none` means no documentation is mandated;
/// `minimal` and `standard` are optional deterministic presets; a custom
/// baseline lists exact documents. The baseline never hardcodes AGENTS.md or
/// OpenSpec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DocumentationBaselinePreset {
    None,
    Minimal,
    Standard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DocumentationBaselineDocument {
    pub path: String,
    #[serde(default)]
    pub purpose: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct DocumentationBaselineCustom {
    pub documents: Vec<DocumentationBaselineDocument>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum DocumentationBaseline {
    Preset(DocumentationBaselinePreset),
    Custom(DocumentationBaselineCustom),
}

impl Default for DocumentationBaseline {
    fn default() -> Self {
        Self::Preset(DocumentationBaselinePreset::None)
    }
}

impl DocumentationBaseline {
    pub fn validate(&self) -> Result<(), LeadError> {
        if let Self::Custom(custom) = self {
            if custom.documents.len() > 512 {
                return Err(LeadError::Field(
                    "documentationBaseline.documents exceeds 512 entries".into(),
                ));
            }
            let mut seen = BTreeSet::new();
            for document in &custom.documents {
                if document.path.is_empty()
                    || document.path.len() > 1_000
                    || document.path.starts_with('/')
                    || document.path.contains('\\')
                    || document.path.chars().any(char::is_control)
                    || document.path.split('/').any(|part| {
                        part.is_empty() || part == "." || part == ".." || part == ".git"
                    })
                {
                    return Err(LeadError::Field(
                        "documentationBaseline contains an unsafe document path".into(),
                    ));
                }
                if document.purpose.chars().count() > 2_000 {
                    return Err(LeadError::Field(
                        "documentationBaseline document purpose is too long".into(),
                    ));
                }
                if !seen.insert(document.path.as_str()) {
                    return Err(LeadError::Field(format!(
                        "documentationBaseline repeats path {}",
                        document.path
                    )));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SpecCheck {
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub description: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub expect_exit: i32,
    #[serde(default = "default_check_timeout")]
    pub timeout_secs: u32,
    /// Exact `EnvironmentPlan` this check may execute in. `None` is a legacy
    /// unbound check and is refused by the environment-aware runner; it never
    /// falls back to a global language image.
    #[serde(default)]
    pub environment_plan_id: Option<String>,
    /// Exact frozen `EnvironmentSpec` hash this check may execute in.
    #[serde(default)]
    pub environment_spec_sha256: Option<String>,
}

fn default_check_timeout() -> u32 {
    60
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderRoute {
    pub provider: String,
    pub model: String,
    pub mode: String,
}

impl ProviderRoute {
    fn validate(&self) -> Result<(), LeadError> {
        for (name, value) in [
            ("provider", self.provider.as_str()),
            ("model", self.model.as_str()),
            ("mode", self.mode.as_str()),
        ] {
            if value.is_empty() || value.len() > 200 || value.chars().any(char::is_whitespace) {
                return Err(LeadError::Route(format!(
                    "{name} must be a bounded non-whitespace value"
                )));
            }
        }
        // Shape and bounds only. Provider/model availability is data owned by
        // the provider registry and configured connections, never a fixed
        // provider/model allowlist in domain policy.
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StandingDelegation {
    pub id: String,
    pub principal_id: String,
    pub audit_id: String,
    pub project_id: String,
    pub revision: u32,
    #[serde(default)]
    pub content_hash: String,
    pub objective_classes: Vec<ObjectiveClass>,
    pub allowed_paths: Vec<String>,
    pub capabilities: Vec<String>,
    pub risk_classes: Vec<RiskClass>,
    pub autonomous_start: bool,
    pub autonomous_risk_classes: Vec<RiskClass>,
    pub route: ProviderRoute,
    pub max_attempts: u32,
    pub max_timeout_secs: u32,
    pub max_repair_cycles: u32,
    pub max_wall_clock_secs: u32,
    pub max_parallel: u32,
    pub max_sessions: u32,
    pub max_requests: u32,
    pub max_cumulative_sessions: u32,
    pub max_cumulative_attempts: u32,
    pub expires_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DelegationContent<'a> {
    id: &'a str,
    principal_id: &'a str,
    audit_id: &'a str,
    project_id: &'a str,
    revision: u32,
    objective_classes: &'a [ObjectiveClass],
    allowed_paths: &'a [String],
    capabilities: &'a [String],
    risk_classes: &'a [RiskClass],
    autonomous_start: bool,
    autonomous_risk_classes: &'a [RiskClass],
    route: &'a ProviderRoute,
    max_attempts: u32,
    max_timeout_secs: u32,
    max_repair_cycles: u32,
    max_wall_clock_secs: u32,
    max_parallel: u32,
    max_sessions: u32,
    max_requests: u32,
    max_cumulative_sessions: u32,
    max_cumulative_attempts: u32,
    expires_at: &'a DateTime<Utc>,
}

impl StandingDelegation {
    /// Immutable grant identity. Revocation is a separate one-way transition
    /// and is excluded from the content hash by design.
    pub fn compute_content_hash(&self) -> String {
        let content = DelegationContent {
            id: &self.id,
            principal_id: &self.principal_id,
            audit_id: &self.audit_id,
            project_id: &self.project_id,
            revision: self.revision,
            objective_classes: &self.objective_classes,
            allowed_paths: &self.allowed_paths,
            capabilities: &self.capabilities,
            risk_classes: &self.risk_classes,
            autonomous_start: self.autonomous_start,
            autonomous_risk_classes: &self.autonomous_risk_classes,
            route: &self.route,
            max_attempts: self.max_attempts,
            max_timeout_secs: self.max_timeout_secs,
            max_repair_cycles: self.max_repair_cycles,
            max_wall_clock_secs: self.max_wall_clock_secs,
            max_parallel: self.max_parallel,
            max_sessions: self.max_sessions,
            max_requests: self.max_requests,
            max_cumulative_sessions: self.max_cumulative_sessions,
            max_cumulative_attempts: self.max_cumulative_attempts,
            expires_at: &self.expires_at,
        };
        let raw = serde_json::to_vec(&content).expect("delegation content is serializable");
        sha256_hex(&raw)
    }

    /// Validate an issued grant without applying defaults or broadening it.
    pub fn validate(&self, now: DateTime<Utc>) -> Result<(), LeadError> {
        for (name, value) in [
            ("id", self.id.as_str()),
            ("principalId", self.principal_id.as_str()),
            ("auditId", self.audit_id.as_str()),
            ("projectId", self.project_id.as_str()),
        ] {
            if value.trim().is_empty() || value.len() > 200 {
                return Err(LeadError::Delegation(format!(
                    "{name} is required and bounded"
                )));
            }
        }
        if self.revision == 0 {
            return Err(LeadError::Delegation("revision must be positive".into()));
        }
        if !is_hex(&self.content_hash, 64) || self.content_hash != self.compute_content_hash() {
            return Err(LeadError::Delegation(
                "contentHash must identify the immutable grant content".into(),
            ));
        }
        if self.revoked_at.is_some() {
            return Err(LeadError::Delegation("delegation is revoked".into()));
        }
        if self.expires_at <= now {
            return Err(LeadError::Delegation(
                "delegation is expired or has no future expiry".into(),
            ));
        }
        if self.objective_classes.is_empty() || self.risk_classes.is_empty() {
            return Err(LeadError::Delegation(
                "objective classes and risk classes must be explicit".into(),
            ));
        }
        unique_values("objectiveClasses", &self.objective_classes)?;
        unique_values("riskClasses", &self.risk_classes)?;
        validate_taxonomy_tokens("capabilities", &self.capabilities)?;
        unique_values("autonomousRiskClasses", &self.autonomous_risk_classes)?;
        validate_paths("delegation allowedPaths", &self.allowed_paths)?;
        for risk in &self.autonomous_risk_classes {
            if !self.risk_classes.contains(risk) {
                return Err(LeadError::Delegation(format!(
                    "autonomous risk class {risk:?} is outside the delegation"
                )));
            }
        }
        let has_autonomous = !self.autonomous_risk_classes.is_empty();
        if self.autonomous_start != has_autonomous {
            return Err(LeadError::Delegation(
                "autonomousStart must exactly match a nonempty autonomous risk-class list".into(),
            ));
        }
        self.route.validate()?;
        if !(1..=5).contains(&self.max_attempts)
            || !(1..=MAX_CHECK_TIMEOUT_SECS).contains(&self.max_timeout_secs)
            || self.max_repair_cycles > 3
            || !(120..=7_200).contains(&self.max_wall_clock_secs)
            || !(1..=MAX_TECHNICAL_PARALLEL).contains(&self.max_parallel)
            || !(1..=LEGACY_MAX_LEAD_SESSIONS).contains(&self.max_sessions)
        {
            return Err(LeadError::Budget(
                "per-Campaign limits are not explicit or within supported bounds".into(),
            ));
        }
        if !(1..=LEGACY_MAX_DELEGATION_REQUESTS).contains(&self.max_requests)
            || !(self.max_sessions..=LEGACY_MAX_CUMULATIVE_SESSIONS)
                .contains(&self.max_cumulative_sessions)
            || !(self.max_attempts..=LEGACY_MAX_CUMULATIVE_ATTEMPTS)
                .contains(&self.max_cumulative_attempts)
        {
            return Err(LeadError::Budget(
                "cumulative limits must be explicit, ordered and within supported bounds".into(),
            ));
        }
        Ok(())
    }

    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

/// Execution Policy V2 standing delegation authority.
///
/// Scope, tools, risk, route, expiry, revocation, per-operation timeouts and
/// bounded parallel capacity are the whole grant. It deliberately carries no
/// attempts, sessions, repair cycles, cumulative requests or universal
/// wall-clock deadline. Monetary authority lives in the shared inference ledger
/// (`#73`), not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StandingDelegationV2 {
    pub id: String,
    pub principal_id: String,
    pub audit_id: String,
    pub project_id: String,
    pub revision: u32,
    #[serde(default)]
    pub content_hash: String,
    pub objective_classes: Vec<ObjectiveClass>,
    pub allowed_paths: Vec<String>,
    pub capabilities: Vec<String>,
    pub risk_classes: Vec<RiskClass>,
    pub autonomous_start: bool,
    pub autonomous_risk_classes: Vec<RiskClass>,
    pub route: ProviderRoute,
    /// Per-operation timeout ceiling. It is not a Campaign deadline.
    pub max_timeout_secs: u32,
    /// Bounded concurrent capacity, never a lifetime work count.
    pub max_parallel: u32,
    pub operations: OperationLimits,
    pub progress: ProgressPolicy,
    pub expires_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DelegationContentV2<'a> {
    id: &'a str,
    principal_id: &'a str,
    audit_id: &'a str,
    project_id: &'a str,
    revision: u32,
    objective_classes: &'a [ObjectiveClass],
    allowed_paths: &'a [String],
    capabilities: &'a [String],
    risk_classes: &'a [RiskClass],
    autonomous_start: bool,
    autonomous_risk_classes: &'a [RiskClass],
    route: &'a ProviderRoute,
    max_timeout_secs: u32,
    max_parallel: u32,
    operations: &'a OperationLimits,
    progress: &'a ProgressPolicy,
    expires_at: &'a DateTime<Utc>,
}

impl StandingDelegationV2 {
    pub fn compute_content_hash(&self) -> String {
        let content = DelegationContentV2 {
            id: &self.id,
            principal_id: &self.principal_id,
            audit_id: &self.audit_id,
            project_id: &self.project_id,
            revision: self.revision,
            objective_classes: &self.objective_classes,
            allowed_paths: &self.allowed_paths,
            capabilities: &self.capabilities,
            risk_classes: &self.risk_classes,
            autonomous_start: self.autonomous_start,
            autonomous_risk_classes: &self.autonomous_risk_classes,
            route: &self.route,
            max_timeout_secs: self.max_timeout_secs,
            max_parallel: self.max_parallel,
            operations: &self.operations,
            progress: &self.progress,
            expires_at: &self.expires_at,
        };
        let raw = serde_json::to_vec(&content).expect("delegation content is serializable");
        sha256_hex(&raw)
    }

    /// Validate an issued V2 grant without applying defaults or broadening it.
    pub fn validate(&self, now: DateTime<Utc>) -> Result<(), LeadError> {
        for (name, value) in [
            ("id", self.id.as_str()),
            ("principalId", self.principal_id.as_str()),
            ("auditId", self.audit_id.as_str()),
            ("projectId", self.project_id.as_str()),
        ] {
            if value.trim().is_empty() || value.len() > 200 {
                return Err(LeadError::Delegation(format!(
                    "{name} is required and bounded"
                )));
            }
        }
        if self.revision == 0 {
            return Err(LeadError::Delegation("revision must be positive".into()));
        }
        if !is_hex(&self.content_hash, 64) || self.content_hash != self.compute_content_hash() {
            return Err(LeadError::Delegation(
                "contentHash must identify the immutable grant content".into(),
            ));
        }
        if self.revoked_at.is_some() {
            return Err(LeadError::Delegation("delegation is revoked".into()));
        }
        if self.expires_at <= now {
            return Err(LeadError::Delegation(
                "delegation is expired or has no future expiry".into(),
            ));
        }
        if self.objective_classes.is_empty() || self.risk_classes.is_empty() {
            return Err(LeadError::Delegation(
                "objective classes and risk classes must be explicit".into(),
            ));
        }
        unique_values("objectiveClasses", &self.objective_classes)?;
        unique_values("riskClasses", &self.risk_classes)?;
        validate_taxonomy_tokens("capabilities", &self.capabilities)?;
        unique_values("autonomousRiskClasses", &self.autonomous_risk_classes)?;
        validate_paths("delegation allowedPaths", &self.allowed_paths)?;
        for risk in &self.autonomous_risk_classes {
            if !self.risk_classes.contains(risk) {
                return Err(LeadError::Delegation(format!(
                    "autonomous risk class {risk:?} is outside the delegation"
                )));
            }
        }
        let has_autonomous = !self.autonomous_risk_classes.is_empty();
        if self.autonomous_start != has_autonomous {
            return Err(LeadError::Delegation(
                "autonomousStart must exactly match a nonempty autonomous risk-class list".into(),
            ));
        }
        self.route.validate()?;
        if !(1..=MAX_CHECK_TIMEOUT_SECS).contains(&self.max_timeout_secs)
            || !(1..=MAX_TECHNICAL_PARALLEL).contains(&self.max_parallel)
        {
            return Err(LeadError::Budget(
                "per-operation timeout or parallel capacity is outside supported bounds".into(),
            ));
        }
        validate_operation_limits(&self.operations)?;
        validate_progress_policy(&self.progress)?;
        Ok(())
    }

    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }
}

fn validate_operation_limits(limits: &OperationLimits) -> Result<(), LeadError> {
    if limits.model_request_timeout_secs.get() == 0
        || limits.tool_call_timeout_secs.get() == 0
        || limits.max_request_bytes.get() == 0
        || limits.max_response_bytes.get() == 0
        || limits.max_generation_tokens.get() == 0
        || limits.max_in_flight_operations.get() == 0
    {
        return Err(LeadError::Budget(
            "technical operation limits must be positive".into(),
        ));
    }
    Ok(())
}

fn validate_progress_policy(policy: &ProgressPolicy) -> Result<(), LeadError> {
    if policy.identical_failure_threshold.get() == 0 || policy.no_delta_threshold.get() == 0 {
        return Err(LeadError::Budget(
            "progress supervision thresholds must be positive".into(),
        ));
    }
    policy
        .autonomy
        .validate()
        .map_err(|reason| LeadError::Budget(format!("progress.autonomy: {reason}")))?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectConfig {
    pub project_id: String,
    pub revision: u32,
    pub config_hash: String,
    pub repository: String,
    pub base_commit: String,
    /// Optional outer scope restriction. An empty list means the whole
    /// repository except hard exclusions and `excluded_paths`.
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub quality_profile: QualityPolicy,
    #[serde(default)]
    pub license_policy: LicensePolicy,
    #[serde(default)]
    pub dependencies: crate::manifest_adapters::DependencyPolicy,
    #[serde(default)]
    pub environment: ProjectEnvironmentConfig,
    #[serde(default)]
    pub documentation_baseline: DocumentationBaseline,
    /// Target Nix platforms for this project; empty inherits runtime defaults.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// Validated planning/workflow policy (artifacts/reviewers/OpenSpec/repair).
    #[serde(default)]
    pub planning: crate::planning::route::PlanningWorkflowPolicy,
    pub active: bool,
    pub updated_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectConfigContent<'a> {
    project_id: &'a str,
    revision: u32,
    repository: &'a str,
    base_commit: &'a str,
    allowed_paths: &'a [String],
    excluded_paths: &'a [String],
    capabilities: &'a [String],
    quality_profile: &'a QualityPolicy,
    license_policy: &'a LicensePolicy,
    dependencies: &'a crate::manifest_adapters::DependencyPolicy,
    environment: &'a ProjectEnvironmentConfig,
    documentation_baseline: &'a DocumentationBaseline,
    platforms: &'a [String],
    planning: &'a crate::planning::route::PlanningWorkflowPolicy,
    active: bool,
}

impl ProjectConfig {
    pub fn compute_hash(&self) -> String {
        let content = ProjectConfigContent {
            project_id: &self.project_id,
            revision: self.revision,
            repository: &self.repository,
            base_commit: &self.base_commit,
            allowed_paths: &self.allowed_paths,
            excluded_paths: &self.excluded_paths,
            capabilities: &self.capabilities,
            quality_profile: &self.quality_profile,
            license_policy: &self.license_policy,
            dependencies: &self.dependencies,
            environment: &self.environment,
            documentation_baseline: &self.documentation_baseline,
            platforms: &self.platforms,
            planning: &self.planning,
            active: self.active,
        };
        let raw = serde_json::to_vec(&content).expect("project config is serializable");
        sha256_hex(&raw)
    }

    pub fn binding(&self) -> ProjectBinding {
        ProjectBinding {
            id: self.project_id.clone(),
            active: self.active,
            config_hash: self.config_hash.clone(),
            allowed_paths: self.allowed_paths.clone(),
            capabilities: self.capabilities.clone(),
            quality_profile: self.quality_profile.clone(),
            license_policy: self.license_policy.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectBinding {
    pub id: String,
    pub active: bool,
    pub config_hash: String,
    pub allowed_paths: Vec<String>,
    pub capabilities: Vec<String>,
    pub quality_profile: QualityPolicy,
    pub license_policy: LicensePolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStatus {
    Pending,
    InProgress,
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ActionBinding {
    pub id: String,
    pub project_id: String,
    pub status: ActionStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SpecBudget {
    #[serde(default = "default_single_attempt", skip_serializing)]
    #[schemars(skip)]
    pub max_attempts: u32,
    /// Optional per-spec timeout hint. Zero/absent means no extra spec-level
    /// timeout beyond the frozen per-operation limits.
    #[serde(default)]
    #[schemars(default)]
    pub timeout_secs: u32,
}

impl Default for SpecBudget {
    fn default() -> Self {
        Self {
            max_attempts: default_single_attempt(),
            timeout_secs: 0,
        }
    }
}

fn default_single_attempt() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LeadWorkUnit {
    pub id: String,
    pub kind: WorkUnitKind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<SpecCheck>,
    #[serde(default)]
    pub negative_cases: Vec<SpecCheck>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkUnitKind {
    Implementation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LeadPlanProposal {
    pub project_id: String,
    pub action_id: String,
    pub base_revision: String,
    pub project_config_hash: String,
    pub objective: String,
    pub class: ObjectiveClass,
    #[serde(default)]
    pub assumptions: Vec<String>,
    #[serde(default)]
    pub risks: Vec<String>,
    pub acceptance_criteria: Vec<SpecCheck>,
    pub negative_cases: Vec<SpecCheck>,
    pub quality_profile: QualityPolicy,
    pub risk_class: RiskClass,
    #[serde(default)]
    #[schemars(default)]
    pub budget: SpecBudget,
    pub route: ProviderRoute,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub max_repair_cycles: u32,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub max_wall_clock_secs: u32,
    pub max_parallel: u32,
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub max_sessions: u32,
    pub work_units: Vec<LeadWorkUnit>,
    /// Bounded, untrusted environment proposal for a greenfield or otherwise
    /// uncatalogued project. It supplies concrete pins, toolchains, nixpkgs
    /// packages with SPDX licenses and commands. Core validates it before the
    /// existing environment compiler can freeze a plan. `None` preserves the
    /// previous behaviour for existing projects and older proposals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment_proposal: Option<EnvironmentProposal>,
}

impl LeadPlanProposal {
    pub fn content_hash(&self) -> String {
        let raw = serde_json::to_vec(self).expect("proposal is serializable");
        sha256_hex(&raw)
    }

    pub fn terminal_units(&self) -> Vec<&LeadWorkUnit> {
        let depended_on: HashSet<&str> = self
            .work_units
            .iter()
            .flat_map(|unit| unit.depends_on.iter().map(String::as_str))
            .collect();
        self.work_units
            .iter()
            .filter(|unit| !depended_on.contains(unit.id.as_str()))
            .collect()
    }

    pub fn needs_integration(&self) -> bool {
        self.terminal_units().len() > 1
    }

    /// Number of model-backed implementer executions the frozen plan can
    /// dispatch. Deterministic integration is not counted.
    pub fn implementer_task_count(&self) -> usize {
        self.work_units.len() + self.max_repair_cycles as usize
    }

    /// Validate the resolved executable unit count against the Campaign's
    /// attempt/session budget. The Planner WorkGraph, not the Lead proposal,
    /// supplies that count during an explicit start.
    pub fn validate_resolved_units(&self, unit_count: usize) -> Result<(), LeadError> {
        if unit_count == 0 || unit_count > MAX_WORK_GRAPH_UNITS {
            return Err(LeadError::WorkGraph(format!(
                "resolved WorkGraph requires 1..={MAX_WORK_GRAPH_UNITS} implementation units"
            )));
        }
        if self.budget.max_attempts == 0 {
            return Err(LeadError::Budget(
                "Campaign attempt budget must be positive".into(),
            ));
        }
        let implementer_attempts = unit_count
            .checked_add(self.max_repair_cycles as usize)
            .and_then(|count| count.checked_mul(self.budget.max_attempts as usize))
            .ok_or_else(|| LeadError::Budget("implementer attempt count overflow".into()))?;
        if implementer_attempts > LEGACY_MAX_CAMPAIGN_IMPLEMENTER_RUNS {
            return Err(LeadError::Budget(
                "resolved WorkGraph implementer attempts exceed the supported Campaign ceiling"
                    .into(),
            ));
        }
        let required_sessions = 1usize
            .checked_add(implementer_attempts)
            .ok_or_else(|| LeadError::Budget("session count overflow".into()))?;
        // `maxSessions` is an advisory legacy field and is not serialized into
        // a V2 proposal. A reloaded V2 proposal therefore has `0` (unset) and
        // must not block a validated Planner WorkGraph; an explicit positive
        // ceiling is still enforced.
        if self.max_sessions > 0 && required_sessions > self.max_sessions as usize {
            return Err(LeadError::Budget(
                "resolved WorkGraph exceeds the Campaign session ceiling".into(),
            ));
        }
        Ok(())
    }

    /// Effective transitive scope for integration or fan-in units.
    pub fn unit_scope(&self, unit_id: &str) -> Option<(Vec<String>, Vec<String>)> {
        let by_id: HashMap<&str, &LeadWorkUnit> = self
            .work_units
            .iter()
            .map(|unit| (unit.id.as_str(), unit))
            .collect();
        let mut paths = BTreeSet::new();
        let mut capabilities = BTreeSet::new();
        let mut seen = HashSet::new();
        let mut stack = vec![unit_id];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let unit = by_id.get(id)?;
            paths.extend(unit.allowed_paths.iter().cloned());
            capabilities.extend(unit.capabilities.iter().cloned());
            stack.extend(unit.depends_on.iter().map(String::as_str));
        }
        Some((
            paths.into_iter().collect(),
            capabilities.into_iter().collect(),
        ))
    }

    /// Deterministic Core validation against the active Project, Action and
    /// delegation. Never broadens authority and never performs I/O.
    pub fn validate(
        &self,
        grant: &StandingDelegation,
        project: &ProjectBinding,
        action: &ActionBinding,
        now: DateTime<Utc>,
    ) -> Result<(), LeadError> {
        grant.validate(now)?;
        if !project.active {
            return Err(LeadError::Proposal(
                "planning requires an active registered project".into(),
            ));
        }
        if !is_hex(&project.config_hash, 64) {
            return Err(LeadError::Proposal(
                "project configuration hash is invalid".into(),
            ));
        }
        if self.project_id != project.id
            || grant.project_id != project.id
            || action.project_id != project.id
        {
            return Err(LeadError::Proposal(
                "proposal, delegation, action and project identities must match".into(),
            ));
        }
        if self.action_id != action.id {
            return Err(LeadError::Proposal(
                "proposal actionId must identify the bound Action".into(),
            ));
        }
        if !matches!(
            action.status,
            ActionStatus::Pending | ActionStatus::InProgress
        ) {
            return Err(LeadError::Proposal(
                "planning requires a nonterminal Action".into(),
            ));
        }
        if self.project_config_hash != project.config_hash {
            return Err(LeadError::Proposal(
                "proposal projectConfigHash is stale or mismatched".into(),
            ));
        }
        if !is_git_object_id(&self.base_revision) {
            return Err(LeadError::Proposal(
                "baseRevision must be a full Git object id".into(),
            ));
        }
        if self.objective.trim().is_empty() || self.objective.chars().count() > 4_000 {
            return Err(LeadError::Proposal(
                "objective is required and bounded".into(),
            ));
        }
        if !grant.objective_classes.contains(&self.class) {
            return Err(LeadError::Proposal(
                "objective class is outside the delegation".into(),
            ));
        }
        validate_notes("assumptions", &self.assumptions)?;
        validate_notes("risks", &self.risks)?;
        self.quality_profile.validate()?;
        project.quality_profile.validate()?;
        if self.quality_profile != project.quality_profile {
            return Err(LeadError::Proposal(
                "proposal quality profile differs from the registered project".into(),
            ));
        }
        validate_checks(&self.acceptance_criteria, false)?;
        validate_checks(&self.negative_cases, true)?;
        let checks_deferred = self.acceptance_criteria.is_empty() && self.negative_cases.is_empty();
        if self.acceptance_criteria.is_empty() != self.negative_cases.is_empty() {
            return Err(LeadError::Proposal(
                "acceptance criteria and negative cases must both be present or both be deferred to Core".into(),
            ));
        }
        if checks_deferred {
            if !self.work_units.is_empty() {
                return Err(LeadError::Proposal(
                    "lead-authored WorkUnits require explicit acceptance and negative checks"
                        .into(),
                ));
            }
        } else {
            require_check_requirements(
                self.acceptance_criteria
                    .iter()
                    .chain(self.negative_cases.iter()),
                &self.quality_profile,
            )?;
        }
        if !grant.risk_classes.contains(&self.risk_class) {
            return Err(LeadError::Proposal(
                "risk class is outside the delegation".into(),
            ));
        }
        if self.budget.max_attempts == 0
            || self.budget.max_attempts > grant.max_attempts
            || (self.budget.timeout_secs != 0
                && (self.budget.timeout_secs > MAX_CHECK_TIMEOUT_SECS
                    || self.budget.timeout_secs > grant.max_timeout_secs))
        {
            return Err(LeadError::Budget(
                "spec attempts or timeout exceed the delegation".into(),
            ));
        }
        if self.route != grant.route {
            return Err(LeadError::Route(
                "provider route must exactly match the delegation".into(),
            ));
        }
        if self.max_repair_cycles > grant.max_repair_cycles
            || !(120..=7_200).contains(&self.max_wall_clock_secs)
            || self.max_wall_clock_secs > grant.max_wall_clock_secs
            || self.max_parallel == 0
            || self.max_parallel > grant.max_parallel
            || self.max_parallel > MAX_TECHNICAL_PARALLEL
            || self.max_sessions == 0
            || self.max_sessions > grant.max_sessions
            || self.max_sessions > LEGACY_MAX_LEAD_SESSIONS
        {
            return Err(LeadError::Budget(
                "Campaign budgets exceed the delegation or supported bounds".into(),
            ));
        }
        if self.work_units.len() > MAX_WORK_GRAPH_UNITS {
            return Err(LeadError::WorkGraph(format!(
                "work graph exceeds the {MAX_WORK_GRAPH_UNITS}-unit bound"
            )));
        }
        self.validate_work_units(grant, project)?;
        self.validate_environment_proposal()?;
        let implementer_attempts = self
            .implementer_task_count()
            .checked_mul(self.budget.max_attempts as usize)
            .ok_or_else(|| LeadError::Budget("implementer attempt count overflow".into()))?;
        if implementer_attempts > LEGACY_MAX_CAMPAIGN_IMPLEMENTER_RUNS {
            return Err(LeadError::Budget(
                "work graph implementer attempts exceed the supported Campaign ceiling".into(),
            ));
        }
        let required_sessions = 1usize
            .checked_add(implementer_attempts)
            .ok_or_else(|| LeadError::Budget("session count overflow".into()))?;
        if required_sessions > self.max_sessions as usize {
            return Err(LeadError::Budget(
                "assessment plus model-backed work-unit/repair attempts exceed the session ceiling"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Execution Policy V2 validation. Scope, tools, risk, route, per-operation
    /// timeout integrity and the bounded WorkGraph representation are enforced.
    /// `budget.maxAttempts`, `maxRepairCycles`, `maxWallClockSecs` and
    /// `maxSessions` are legacy advisory fields in the plan schema; they grant
    /// no authority and are never frozen into a V2 policy.
    pub fn validate_v2(
        &self,
        grant: &StandingDelegationV2,
        project: &ProjectBinding,
        action: &ActionBinding,
        now: DateTime<Utc>,
    ) -> Result<(), LeadError> {
        grant.validate(now)?;
        if !project.active {
            return Err(LeadError::Proposal(
                "planning requires an active registered project".into(),
            ));
        }
        if !is_hex(&project.config_hash, 64) {
            return Err(LeadError::Proposal(
                "project configuration hash is invalid".into(),
            ));
        }
        if self.project_id != project.id
            || grant.project_id != project.id
            || action.project_id != project.id
        {
            return Err(LeadError::Proposal(
                "proposal, delegation, action and project identities must match".into(),
            ));
        }
        if self.action_id != action.id {
            return Err(LeadError::Proposal(
                "proposal actionId must identify the bound Action".into(),
            ));
        }
        if !matches!(
            action.status,
            ActionStatus::Pending | ActionStatus::InProgress
        ) {
            return Err(LeadError::Proposal(
                "planning requires a nonterminal Action".into(),
            ));
        }
        if self.project_config_hash != project.config_hash {
            return Err(LeadError::Proposal(
                "proposal projectConfigHash is stale or mismatched".into(),
            ));
        }
        if !is_git_object_id(&self.base_revision) {
            return Err(LeadError::Proposal(
                "baseRevision must be a full Git object id".into(),
            ));
        }
        if self.objective.trim().is_empty() || self.objective.chars().count() > 4_000 {
            return Err(LeadError::Proposal(
                "objective is required and bounded".into(),
            ));
        }
        if !grant.objective_classes.contains(&self.class) {
            return Err(LeadError::Proposal(
                "objective class is outside the delegation".into(),
            ));
        }
        validate_notes("assumptions", &self.assumptions)?;
        validate_notes("risks", &self.risks)?;
        self.quality_profile.validate()?;
        project.quality_profile.validate()?;
        if self.quality_profile != project.quality_profile {
            return Err(LeadError::Proposal(
                "proposal quality profile differs from the registered project".into(),
            ));
        }
        validate_checks(&self.acceptance_criteria, false)?;
        validate_checks(&self.negative_cases, true)?;
        let checks_deferred = self.acceptance_criteria.is_empty() && self.negative_cases.is_empty();
        if self.acceptance_criteria.is_empty() != self.negative_cases.is_empty() {
            return Err(LeadError::Proposal(
                "acceptance criteria and negative cases must both be present or both be deferred to Core".into(),
            ));
        }
        if checks_deferred {
            if !self.work_units.is_empty() {
                return Err(LeadError::Proposal(
                    "lead-authored WorkUnits require explicit acceptance and negative checks"
                        .into(),
                ));
            }
        } else {
            require_check_requirements(
                self.acceptance_criteria
                    .iter()
                    .chain(self.negative_cases.iter()),
                &self.quality_profile,
            )?;
        }
        if !grant.risk_classes.contains(&self.risk_class) {
            return Err(LeadError::Proposal(
                "risk class is outside the delegation".into(),
            ));
        }
        if self.budget.timeout_secs > MAX_CHECK_TIMEOUT_SECS
            || (self.budget.timeout_secs != 0 && self.budget.timeout_secs > grant.max_timeout_secs)
        {
            return Err(LeadError::Budget(
                "spec timeout exceeds the per-operation delegation bound".into(),
            ));
        }
        if self.route != grant.route {
            return Err(LeadError::Route(
                "provider route must exactly match the delegation".into(),
            ));
        }
        if self.max_parallel == 0
            || self.max_parallel > grant.max_parallel
            || self.max_parallel > MAX_TECHNICAL_PARALLEL
        {
            return Err(LeadError::Budget(
                "Campaign parallel capacity exceeds the delegation or supported bounds".into(),
            ));
        }
        if self.work_units.len() > MAX_WORK_GRAPH_UNITS {
            return Err(LeadError::WorkGraph(format!(
                "work graph exceeds the {MAX_WORK_GRAPH_UNITS}-unit bound"
            )));
        }
        self.validate_work_units_against(&grant.allowed_paths, &grant.capabilities, project)?;
        self.validate_environment_proposal()?;
        Ok(())
    }

    fn validate_environment_proposal(&self) -> Result<(), LeadError> {
        if let Some(proposal) = &self.environment_proposal {
            proposal
                .validate()
                .map_err(|error| LeadError::Proposal(error.to_string()))?;
        }
        Ok(())
    }

    fn validate_work_units(
        &self,
        grant: &StandingDelegation,
        project: &ProjectBinding,
    ) -> Result<(), LeadError> {
        self.validate_work_units_against(&grant.allowed_paths, &grant.capabilities, project)
    }

    fn validate_work_units_against(
        &self,
        grant_paths: &[String],
        grant_capabilities: &[String],
        project: &ProjectBinding,
    ) -> Result<(), LeadError> {
        let mut by_id: HashMap<&str, &LeadWorkUnit> = HashMap::new();
        let mut paths_by_id: HashMap<&str, &[String]> = HashMap::new();
        for unit in &self.work_units {
            if unit.id.is_empty() || unit.id.len() > MAX_UNIT_ID_CHARS || !is_slug(&unit.id) {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit id {:?} must be a lowercase bounded slug",
                    unit.id
                )));
            }
            if !matches!(unit.kind, WorkUnitKind::Implementation) {
                return Err(LeadError::WorkGraph(
                    "only implementation WorkUnits are supported".into(),
                ));
            }
            if unit.description.chars().count() > MAX_UNIT_DESCRIPTION_CHARS {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} description is too long",
                    unit.id
                )));
            }
            if by_id.insert(unit.id.as_str(), unit).is_some() {
                return Err(LeadError::WorkGraph(format!(
                    "duplicate WorkUnit id {:?}",
                    unit.id
                )));
            }
            if unit.depends_on.len() > MAX_WORK_UNIT_PREDECESSORS {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} declares more than {MAX_WORK_UNIT_PREDECESSORS} predecessors",
                    unit.id
                )));
            }
            unique_values("dependsOn", &unit.depends_on)?;
            validate_paths(
                &format!("WorkUnit {} allowedPaths", unit.id),
                &unit.allowed_paths,
            )?;
            validate_taxonomy_tokens("work unit capabilities", &unit.capabilities)?;
            if !unit
                .allowed_paths
                .iter()
                .all(|path| covered_by(path, grant_paths))
            {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} paths are outside the delegation",
                    unit.id
                )));
            }
            if !unit
                .allowed_paths
                .iter()
                .all(|path| covered_by(path, &project.allowed_paths))
            {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} paths are outside the project scope",
                    unit.id
                )));
            }
            if !unit
                .capabilities
                .iter()
                .all(|capability| grant_capabilities.contains(capability))
            {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} capabilities exceed the delegation",
                    unit.id
                )));
            }
            if !project.capabilities.is_empty()
                && !unit
                    .capabilities
                    .iter()
                    .all(|capability| project.capabilities.contains(capability))
            {
                return Err(LeadError::WorkGraph(format!(
                    "WorkUnit {} capabilities exceed the project grant",
                    unit.id
                )));
            }
            validate_checks(&unit.acceptance_criteria, false)?;
            validate_checks(&unit.negative_cases, true)?;
            paths_by_id.insert(unit.id.as_str(), &unit.allowed_paths);
        }
        // An empty Lead WorkUnits array is valid: the Planner's validated
        // WorkGraph is the only source of executable units.
        for unit in &self.work_units {
            for dependency in &unit.depends_on {
                if dependency == &unit.id {
                    return Err(LeadError::WorkGraph(format!(
                        "WorkUnit {} depends on itself",
                        unit.id
                    )));
                }
                if !by_id.contains_key(dependency.as_str()) {
                    return Err(LeadError::WorkGraph(format!(
                        "WorkUnit {} references unknown predecessor {dependency:?}",
                        unit.id
                    )));
                }
            }
        }
        self.validate_acyclic(&by_id)?;

        for (index, left) in self.work_units.iter().enumerate() {
            for right in &self.work_units[index + 1..] {
                if self.is_ancestor(&left.id, &right.id, &by_id)
                    || self.is_ancestor(&right.id, &left.id, &by_id)
                {
                    continue;
                }
                let left_paths = paths_by_id
                    .get(left.id.as_str())
                    .copied()
                    .unwrap_or_default();
                let right_paths = paths_by_id
                    .get(right.id.as_str())
                    .copied()
                    .unwrap_or_default();
                if left_paths
                    .iter()
                    .any(|a| right_paths.iter().any(|b| paths_overlap(a, b)))
                {
                    return Err(LeadError::WorkGraph(format!(
                        "parallel WorkUnits {} and {} have overlapping paths",
                        left.id, right.id
                    )));
                }
            }
        }
        Ok(())
    }

    fn validate_acyclic(&self, by_id: &HashMap<&str, &LeadWorkUnit>) -> Result<(), LeadError> {
        let mut state: HashMap<&str, u8> = HashMap::new();
        for unit in &self.work_units {
            visit(unit.id.as_str(), by_id, &mut state)?;
        }
        Ok(())
    }

    fn is_ancestor(
        &self,
        ancestor: &str,
        node: &str,
        by_id: &HashMap<&str, &LeadWorkUnit>,
    ) -> bool {
        let mut seen = HashSet::new();
        let mut stack = vec![node];
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            let Some(unit) = by_id.get(current) else {
                continue;
            };
            for dependency in &unit.depends_on {
                if dependency == ancestor {
                    return true;
                }
                stack.push(dependency.as_str());
            }
        }
        false
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Informational,
    Audit,
    Change,
}

pub(crate) fn default_suggested_next_action(intent: Intent) -> &'static str {
    match intent {
        Intent::Informational | Intent::Audit => SUGGESTED_NEXT_ACTION_NO_ACTION,
        Intent::Change => SUGGESTED_NEXT_ACTION_REVIEW,
    }
}

/// Deterministically bound the advisory next-action text. Empty or whitespace
/// values fall back to a truthful default for the intent; overlong values are
/// truncated on a character boundary. Returns whether the value changed.
pub(crate) fn bound_suggested_next_action(action: &mut String, intent: Intent) -> bool {
    let trimmed = action.trim();
    if trimmed.is_empty() {
        *action = default_suggested_next_action(intent).to_owned();
        return true;
    }
    let bounded = if trimmed.chars().count() > MAX_NOTE_CHARS {
        trimmed
            .chars()
            .take(MAX_NOTE_CHARS)
            .collect::<String>()
            .trim_end()
            .to_owned()
    } else {
        trimmed.to_owned()
    };
    if *action == bounded {
        false
    } else {
        *action = bounded;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Complexity {
    Small,
    Medium,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffortStatus {
    Estimated,
    Unknown,
    NotRequested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct EffortEstimate {
    pub status: EffortStatus,
    pub unit: String,
    pub min_person_hours: u32,
    pub max_person_hours: u32,
    pub assumptions: Vec<String>,
    pub unknown_reason: String,
}

impl EffortEstimate {
    fn validate(&self) -> Result<(), LeadError> {
        match self.status {
            EffortStatus::Estimated => {
                if self.unit != "person-hours"
                    || self.min_person_hours > self.max_person_hours
                    || self.max_person_hours == 0
                    || self.max_person_hours > MAX_EFFORT_PERSON_HOURS
                    || self.assumptions.is_empty()
                    || !self.unknown_reason.is_empty()
                {
                    return Err(LeadError::Assessment(
                        "estimated effort requires person-hours with 0 <= min <= max and assumptions"
                            .into(),
                    ));
                }
                validate_notes("effort assumptions", &self.assumptions)?;
            }
            EffortStatus::Unknown => {
                if !self.unit.is_empty()
                    || self.min_person_hours != 0
                    || self.max_person_hours != 0
                    || self.unknown_reason.trim().is_empty()
                    || self.unknown_reason.chars().count() > MAX_NOTE_CHARS
                {
                    return Err(LeadError::Assessment(
                        "unknown effort requires empty unit/bounds and a bounded reason".into(),
                    ));
                }
                validate_notes("effort assumptions", &self.assumptions)?;
            }
            EffortStatus::NotRequested => {
                if !self.unit.is_empty()
                    || self.min_person_hours != 0
                    || self.max_person_hours != 0
                    || !self.assumptions.is_empty()
                    || !self.unknown_reason.is_empty()
                {
                    return Err(LeadError::Assessment(
                        "not_requested effort must not carry estimates or assumptions".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LeadAssessment {
    pub schema_revision: u32,
    pub project_id: String,
    pub action_id: String,
    pub request_id: String,
    pub evidence_refs: Vec<String>,
    pub intent: Intent,
    pub complexity: Complexity,
    pub effort_estimate: EffortEstimate,
    #[serde(default)]
    pub knowledge_gaps: Vec<String>,
    #[serde(default)]
    pub change_impact: Vec<String>,
    #[serde(default)]
    pub validation_needs: Vec<String>,
    #[serde(default)]
    pub assumptions: Vec<String>,
    #[serde(default)]
    pub uncertainty: Vec<String>,
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub suggested_next_action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<LeadPlanProposal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssessmentInput {
    pub project_id: String,
    pub action_id: String,
    pub request_id: String,
    pub objective: String,
    pub allowed_evidence_refs: BTreeSet<String>,
}

impl LeadAssessment {
    /// Decode the strict advisory assessment. Unknown fields, duplicate
    /// fields, nulls and trailing JSON are rejected by the typed decoder.
    pub fn from_json(raw: &[u8], input: &AssessmentInput) -> Result<Self, LeadError> {
        let mut assessment: Self = serde_json::from_slice(raw)
            .map_err(|error| LeadError::Assessment(format!("invalid assessment JSON: {error}")))?;
        // suggestedNextAction is advisory text. Bound it deterministically so a
        // harmless model omission cannot block an informational assessment, and
        // so a change assessment still carries a truthful review step. This
        // normalization cannot create a proposal, plan, Campaign or authority.
        if bound_suggested_next_action(&mut assessment.suggested_next_action, assessment.intent) {
            tracing::debug!(
                intent = ?assessment.intent,
                "normalized advisory suggestedNextAction"
            );
        }
        // The effort estimate is advisory. When the intent is informational or
        // audit and the operator did not ask for an estimate, a model-supplied
        // estimate cannot affect execution; normalize it to not_requested
        // instead of blocking the request on a harmless advisory field.
        let requires_estimate =
            assessment.intent == Intent::Change || requests_effort_estimate(&input.objective);
        if !requires_estimate {
            assessment.effort_estimate = EffortEstimate {
                status: EffortStatus::NotRequested,
                unit: String::new(),
                min_person_hours: 0,
                max_person_hours: 0,
                assumptions: Vec::new(),
                unknown_reason: String::new(),
            };
        }
        assessment.validate(input)?;
        Ok(assessment)
    }

    pub fn validate(&self, input: &AssessmentInput) -> Result<(), LeadError> {
        if self.schema_revision != 1 {
            return Err(LeadError::Assessment(
                "unsupported assessment schemaRevision".into(),
            ));
        }
        if self.project_id != input.project_id
            || self.action_id != input.action_id
            || self.request_id != input.request_id
        {
            return Err(LeadError::Assessment(
                "assessment identities do not match the bound request".into(),
            ));
        }
        if self.evidence_refs.is_empty() || self.evidence_refs.len() > MAX_EVIDENCE_REFS {
            return Err(LeadError::Assessment(
                "assessment must cite 1..=32 evidence references".into(),
            ));
        }
        unique_values("evidenceRefs", &self.evidence_refs)?;
        for reference in &self.evidence_refs {
            if !input.allowed_evidence_refs.contains(reference) {
                return Err(LeadError::Assessment(format!(
                    "assessment cites unavailable evidence {reference:?}"
                )));
            }
        }
        for (name, values) in [
            ("knowledgeGaps", &self.knowledge_gaps),
            ("changeImpact", &self.change_impact),
            ("validationNeeds", &self.validation_needs),
            ("assumptions", &self.assumptions),
            ("uncertainty", &self.uncertainty),
        ] {
            validate_notes(name, values)?;
        }
        if self.suggested_next_action.trim().is_empty()
            || self.suggested_next_action.chars().count() > MAX_NOTE_CHARS
        {
            return Err(LeadError::Assessment(
                "suggestedNextAction is required and bounded".into(),
            ));
        }
        self.effort_estimate.validate()?;
        let requires_estimate =
            self.intent == Intent::Change || requests_effort_estimate(&input.objective);
        if requires_estimate && self.effort_estimate.status == EffortStatus::NotRequested {
            return Err(LeadError::Assessment(
                "a change or explicit estimate request requires an effort estimate".into(),
            ));
        }
        if !requires_estimate && self.effort_estimate.status != EffortStatus::NotRequested {
            return Err(LeadError::Assessment(
                "effort must be not_requested when no estimate was requested".into(),
            ));
        }
        if self.intent == Intent::Change && self.proposal.is_none() {
            return Err(LeadError::Assessment(
                "a change assessment requires an executable proposal".into(),
            ));
        }
        if self.intent != Intent::Change && self.proposal.is_some() {
            return Err(LeadError::Assessment(
                "a non-change intent cannot include an executable proposal".into(),
            ));
        }
        Ok(())
    }
}

/// Deterministic estimate-request trigger. This is intentionally a coarse
/// request marker, not a semantic classifier, and cannot substitute for model
/// understanding of an ambiguous objective.
fn visit<'a>(
    id: &'a str,
    by_id: &HashMap<&'a str, &'a LeadWorkUnit>,
    state: &mut HashMap<&'a str, u8>,
) -> Result<(), LeadError> {
    match state.get(id).copied() {
        Some(1) => {
            return Err(LeadError::WorkGraph(format!(
                "work graph contains a dependency cycle at {id:?}"
            )));
        }
        Some(2) => return Ok(()),
        _ => {}
    }
    state.insert(id, 1);
    if let Some(unit) = by_id.get(id) {
        for dependency in &unit.depends_on {
            visit(dependency.as_str(), by_id, state)?;
        }
    }
    state.insert(id, 2);
    Ok(())
}

pub fn requests_effort_estimate(objective: &str) -> bool {
    let text = objective.to_lowercase();
    text.contains("estimate")
        || text.contains("how long")
        || (text.contains("effort") && text.contains("range"))
}

/// Deterministic fixture used only to exercise the Lead lifecycle without a
/// provider. It is not a model assessment and cannot be selected by default.
pub fn fixture_lead_assessment(
    request_id: &str,
    project_config: &ProjectConfig,
    action: &ActionBinding,
    action_spec: &ActionSpec,
    objective: &str,
    grant: &StandingDelegationV2,
    now: DateTime<Utc>,
) -> Result<(LeadAssessment, LeadPlanProposal), LeadError> {
    if action_spec.checks.is_empty() {
        return Err(LeadError::Assessment(
            "fixture assessment requires frozen checks".into(),
        ));
    }
    let acceptance_criteria: Vec<SpecCheck> = action_spec
        .checks
        .iter()
        .filter(|check| !is_negative_check(check))
        .cloned()
        .collect();
    let negative_cases: Vec<SpecCheck> = action_spec
        .checks
        .iter()
        .filter(|check| is_negative_check(check))
        .cloned()
        .collect();
    if acceptance_criteria.is_empty() || negative_cases.is_empty() {
        return Err(LeadError::Assessment(
            "fixture assessment requires functional and negative checks".into(),
        ));
    }
    let risk_class = grant
        .risk_classes
        .first()
        .copied()
        .ok_or_else(|| LeadError::Delegation("delegation has no risk class".into()))?;
    let proposal = LeadPlanProposal {
        project_id: project_config.project_id.clone(),
        action_id: action.id.clone(),
        base_revision: project_config.base_commit.clone(),
        project_config_hash: project_config.config_hash.clone(),
        objective: objective.to_owned(),
        class: ObjectiveClass::Feature,
        assumptions: vec!["Deterministic fixture lifecycle; no model judgment.".into()],
        risks: vec!["Fixture output is not semantic-quality evidence.".into()],
        acceptance_criteria,
        negative_cases,
        quality_profile: project_config.quality_profile.clone(),
        risk_class,
        budget: SpecBudget {
            max_attempts: 1,
            timeout_secs: grant.max_timeout_secs,
        },
        route: grant.route.clone(),
        max_repair_cycles: 0,
        max_wall_clock_secs: 0,
        max_parallel: 1,
        max_sessions: 0,
        work_units: vec![LeadWorkUnit {
            id: "implementation".into(),
            kind: WorkUnitKind::Implementation,
            description: objective.to_owned(),
            depends_on: Vec::new(),
            allowed_paths: project_config.allowed_paths.clone(),
            capabilities: project_config.capabilities.clone(),
            acceptance_criteria: Vec::new(),
            negative_cases: Vec::new(),
        }],
        environment_proposal: None,
    };
    proposal.validate_v2(grant, &project_config.binding(), action, now)?;
    let returned_proposal = proposal.clone();
    let assessment = LeadAssessment {
        schema_revision: 1,
        project_id: project_config.project_id.clone(),
        action_id: action.id.clone(),
        request_id: request_id.into(),
        evidence_refs: vec!["repository-files".into()],
        intent: Intent::Change,
        complexity: Complexity::Small,
        effort_estimate: EffortEstimate {
            status: EffortStatus::Estimated,
            unit: "person-hours".into(),
            min_person_hours: 1,
            max_person_hours: 2,
            assumptions: vec!["Single bounded WorkUnit.".into()],
            unknown_reason: String::new(),
        },
        knowledge_gaps: Vec::new(),
        change_impact: vec!["Frozen Action scope only.".into()],
        validation_needs: vec!["Run the frozen acceptance and negative checks.".into()],
        assumptions: vec!["Fixture mechanism; no provider call.".into()],
        uncertainty: vec!["Semantic quality is not evaluated by this fixture.".into()],
        suggested_next_action: "Freeze the deterministic plan.".into(),
        proposal: Some(proposal),
    };
    Ok((assessment, returned_proposal))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LeadRequestState {
    Submitted,
    Assessing,
    Planned,
    Frozen,
    Ready,
    Running,
    Blocked,
    Failed,
}

/// Derived Office-facing disposition. This is a read projection over
/// authoritative records, not another persisted lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LeadRequestProjectionState {
    Submitted,
    Assessing,
    PlanReady,
    AwaitingApproval,
    Executing,
    Completed,
    Blocked,
    Failed,
    Withdrawn,
    Cancelled,
    Assessed,
}

/// Projection precedence: Campaign/gate outcome, then the withdrawal fact, then
/// the Lead request's own progress. A withdrawal never hides a started
/// Campaign, and a completed gate is not overwritten by later operator intent.
pub fn project_lead_request_state(
    state: LeadRequestState,
    campaign_status: Option<&str>,
    gate_outcome: Option<&str>,
    withdrawn: bool,
) -> LeadRequestProjectionState {
    project_lead_request_state_with_reason(state, campaign_status, gate_outcome, withdrawn, None)
}

pub fn project_lead_request_state_with_reason(
    state: LeadRequestState,
    campaign_status: Option<&str>,
    gate_outcome: Option<&str>,
    withdrawn: bool,
    failure_reason: Option<&str>,
) -> LeadRequestProjectionState {
    if campaign_status == Some("CANCELLED") {
        return LeadRequestProjectionState::Cancelled;
    }
    if campaign_status == Some("FAILED") {
        return LeadRequestProjectionState::Failed;
    }
    if gate_outcome == Some("ACCEPTED") {
        return LeadRequestProjectionState::Completed;
    }
    if matches!(
        gate_outcome,
        Some("BLOCKED" | "REPAIR_REQUIRED" | "HUMAN_REQUIRED" | "NOT_TESTED")
    ) {
        return LeadRequestProjectionState::Blocked;
    }
    if campaign_status == Some("AUTHORIZED") {
        return LeadRequestProjectionState::Executing;
    }
    if withdrawn {
        return LeadRequestProjectionState::Withdrawn;
    }
    match state {
        LeadRequestState::Submitted => LeadRequestProjectionState::Submitted,
        LeadRequestState::Assessing => LeadRequestProjectionState::Assessing,
        LeadRequestState::Planned => LeadRequestProjectionState::PlanReady,
        LeadRequestState::Frozen | LeadRequestState::Ready => {
            LeadRequestProjectionState::AwaitingApproval
        }
        LeadRequestState::Running => LeadRequestProjectionState::Executing,
        LeadRequestState::Blocked
            if failure_reason
                .is_some_and(|reason| reason.starts_with("informational_assessment:")) =>
        {
            LeadRequestProjectionState::Assessed
        }
        LeadRequestState::Blocked => LeadRequestProjectionState::Blocked,
        LeadRequestState::Failed => LeadRequestProjectionState::Failed,
    }
}

impl LeadRequestState {
    pub fn can_transition(self, next: Self) -> bool {
        use LeadRequestState::*;
        matches!(
            (self, next),
            (Submitted, Assessing | Blocked)
                | (Assessing, Planned | Blocked | Failed)
                | (Planned, Frozen | Blocked)
                | (Frozen, Ready | Blocked)
                | (Ready, Running | Blocked)
                | (Running, Blocked | Failed)
        )
    }

    pub fn transition(self, next: Self) -> Result<Self, LeadError> {
        if self.can_transition(next) {
            Ok(next)
        } else {
            Err(LeadError::State(format!(
                "illegal Lead request transition {self:?} -> {next:?}"
            )))
        }
    }
}

/// Hash binding the proposal, delegation and project configuration revision.
pub fn plan_hash(
    proposal: &LeadPlanProposal,
    grant: &StandingDelegation,
    config_hash: &str,
) -> String {
    let envelope = serde_json::json!({
        "schema": "s4d-plan-v1",
        "proposal": proposal.content_hash(),
        "delegation": grant.content_hash,
        "projectConfig": config_hash,
    });
    let raw = serde_json::to_vec(&envelope).expect("plan envelope is serializable");
    sha256_hex(&raw)
}

/// V2 plan binding. The envelope version is explicit so a V1 plan hash can
/// never be interpreted as a V2 plan binding.
pub fn plan_hash_v2(
    proposal: &LeadPlanProposal,
    grant: &StandingDelegationV2,
    config_hash: &str,
) -> String {
    let envelope = serde_json::json!({
        "schema": "s4d-plan-v2",
        "proposal": proposal.content_hash(),
        "delegation": grant.content_hash,
        "projectConfig": config_hash,
    });
    let raw = serde_json::to_vec(&envelope).expect("plan envelope is serializable");
    sha256_hex(&raw)
}

fn validate_notes(name: &str, values: &[String]) -> Result<(), LeadError> {
    if values.len() > MAX_ASSUMPTIONS {
        return Err(LeadError::Field(format!(
            "{name} holds more than {MAX_ASSUMPTIONS} items"
        )));
    }
    for value in values {
        if value.trim().is_empty() || value.chars().count() > MAX_NOTE_CHARS {
            return Err(LeadError::Field(format!(
                "{name} entries must be nonempty and at most {MAX_NOTE_CHARS} characters"
            )));
        }
    }
    Ok(())
}

/// Negative semantics is an explicit token/tag convention, not a closed kind.
/// A check is negative when its kind is `negative` or it carries the
/// `negative` tag. Custom kinds remain valid.
pub fn is_negative_check(check: &SpecCheck) -> bool {
    check.kind == "negative" || check.tags.iter().any(|tag| tag == "negative")
}

fn validate_checks(checks: &[SpecCheck], negative: bool) -> Result<(), LeadError> {
    if checks.len() > 32 {
        return Err(LeadError::WorkGraph(
            "a unit may declare at most 32 checks".into(),
        ));
    }
    let mut ids = HashSet::new();
    for check in checks {
        if check.id.trim().is_empty() || check.id.len() > 64 || !ids.insert(check.id.as_str()) {
            return Err(LeadError::WorkGraph(
                "check ids must be unique and bounded".into(),
            ));
        }
        if !is_taxonomy_token(&check.kind) {
            return Err(LeadError::WorkGraph(format!(
                "check kind {:?} must be a bounded taxonomy token",
                check.kind
            )));
        }
        if check.tags.len() > MAX_CHECK_TAGS {
            return Err(LeadError::WorkGraph(
                "a check may declare at most 16 tags".into(),
            ));
        }
        validate_taxonomy_tokens("check tags", &check.tags)?;
        if check.description.trim().is_empty() || check.description.chars().count() > 500 {
            return Err(LeadError::WorkGraph(
                "check description is required and bounded".into(),
            ));
        }
        if check.command.is_empty() || check.command[0].is_empty() {
            return Err(LeadError::WorkGraph(
                "check command must contain an executable".into(),
            ));
        }
        if check.command.len() > 64 || check.command.iter().any(|arg| arg.chars().count() > 4_000) {
            return Err(LeadError::WorkGraph("check argv is unbounded".into()));
        }
        if check.timeout_secs == 0 || check.timeout_secs > MAX_CHECK_TIMEOUT_SECS {
            return Err(LeadError::WorkGraph(format!(
                "check timeout must be between 1 and {MAX_CHECK_TIMEOUT_SECS} seconds"
            )));
        }
        if !(0..=255).contains(&check.expect_exit) {
            return Err(LeadError::WorkGraph(
                "check expectExit must be between 0 and 255".into(),
            ));
        }
        if negative {
            if !is_negative_check(check) {
                return Err(LeadError::WorkGraph(
                    "negative cases require the negative kind or tag".into(),
                ));
            }
            if check.expect_exit == 0 {
                return Err(LeadError::WorkGraph(
                    "negative checks must expect a nonzero exit".into(),
                ));
            }
        } else if is_negative_check(check) {
            return Err(LeadError::WorkGraph(
                "negative check belongs in negativeCases".into(),
            ));
        }
    }
    Ok(())
}

/// Validate a mixed ActionSpec check list used by an independent verifier.
/// Positive checks may expect any bounded exit; negative checks must expect a
/// nonzero exit. This reuses the same shape rules as Lead proposal checks.
pub fn validate_mixed_checks(checks: &[SpecCheck]) -> Result<(), LeadError> {
    if checks.len() > 32 {
        return Err(LeadError::WorkGraph(
            "an ActionSpec may declare at most 32 checks".into(),
        ));
    }
    let mut ids = HashSet::new();
    for check in checks {
        if check.id.trim().is_empty() || check.id.len() > 64 || !ids.insert(check.id.as_str()) {
            return Err(LeadError::WorkGraph(
                "check ids must be unique and bounded".into(),
            ));
        }
    }
    let (negative, positive): (Vec<&SpecCheck>, Vec<&SpecCheck>) =
        checks.iter().partition(|check| is_negative_check(check));
    let positive: Vec<SpecCheck> = positive.into_iter().cloned().collect();
    let negative: Vec<SpecCheck> = negative.into_iter().cloned().collect();
    validate_checks(&positive, false)?;
    validate_checks(&negative, true)?;
    Ok(())
}

fn require_check_requirements<'a>(
    checks: impl Iterator<Item = &'a SpecCheck>,
    policy: &QualityPolicy,
) -> Result<(), LeadError> {
    let checks: Vec<&SpecCheck> = checks.collect();
    let present_kinds: BTreeSet<&str> = checks.iter().map(|check| check.kind.as_str()).collect();
    for kind in &policy.required_kinds {
        if !present_kinds.contains(kind.as_str()) {
            return Err(LeadError::WorkGraph(format!(
                "quality policy requires a {kind} check"
            )));
        }
    }
    let present_tags: BTreeSet<&str> = checks
        .iter()
        .flat_map(|check| check.tags.iter().map(String::as_str))
        .collect();
    for tag in &policy.required_tags {
        if !present_tags.contains(tag.as_str()) {
            return Err(LeadError::WorkGraph(format!(
                "quality policy requires a check tagged {tag}"
            )));
        }
    }
    Ok(())
}

pub fn validate_repository_paths(name: &str, paths: &[String]) -> Result<(), LeadError> {
    if paths.is_empty() {
        return Err(LeadError::Path(format!("{name} must not be empty")));
    }
    if paths.len() > 32 {
        return Err(LeadError::Path(format!("{name} holds too many paths")));
    }
    for path in paths {
        if !is_safe_scope_path(path) {
            return Err(LeadError::Path(format!(
                "{name} contains unsafe path {path:?}"
            )));
        }
    }
    let mut unique = HashSet::new();
    for path in paths {
        if !unique.insert(path) {
            return Err(LeadError::Path(format!(
                "{name} contains duplicate path {path:?}"
            )));
        }
    }
    Ok(())
}

fn validate_paths(name: &str, paths: &[String]) -> Result<(), LeadError> {
    if paths.is_empty() {
        return Err(LeadError::Path(format!("{name} must not be empty")));
    }
    if paths.len() > 32 {
        return Err(LeadError::Path(format!("{name} holds too many paths")));
    }
    for path in paths {
        if !is_safe_relative_path(path) {
            return Err(LeadError::Path(format!(
                "{name} contains unsafe path {path:?}"
            )));
        }
    }
    let mut unique = HashSet::new();
    for path in paths {
        if !unique.insert(path) {
            return Err(LeadError::Path(format!(
                "{name} contains duplicate path {path:?}"
            )));
        }
    }
    Ok(())
}

/// A path scope may name a concrete repository-relative file/directory or the
/// explicit project root `.`. The root is a boundary for planner-proposed unit
/// paths; it is never accepted as a unit path itself.
pub fn is_safe_scope_path(path: &str) -> bool {
    path == "." || is_safe_relative_path(path)
}

pub fn is_safe_relative_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > 1_000
        || path.starts_with('/')
        || path.ends_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path == ".git"
        || path.starts_with(".git/")
    {
        return false;
    }
    path.split('/')
        .all(|component| !component.is_empty() && component != ".." && component != ".")
}

pub(crate) fn path_within(path: &str, granted: &str) -> bool {
    if granted == "." {
        return path == "." || is_safe_relative_path(path);
    }
    path == granted || path.starts_with(&format!("{granted}/"))
}

fn covered_by(path: &str, granted: &[String]) -> bool {
    granted.is_empty() || granted.iter().any(|candidate| path_within(path, candidate))
}

fn paths_overlap(left: &str, right: &str) -> bool {
    left == right
        || left.starts_with(&format!("{right}/"))
        || right.starts_with(&format!("{left}/"))
}

fn unique_values<T: PartialEq + std::fmt::Debug>(
    name: &str,
    values: &[T],
) -> Result<(), LeadError> {
    for (index, value) in values.iter().enumerate() {
        if values[index + 1..].contains(value) {
            return Err(LeadError::Duplicate(format!(
                "{name} contains duplicate value {value:?}"
            )));
        }
    }
    Ok(())
}

fn is_slug(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
}

pub fn is_git_object_id(value: &str) -> bool {
    is_hex(value, 40) || is_hex(value, 64)
}

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn sha256_hex(raw: &[u8]) -> String {
    let digest = Sha256::digest(raw);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic_quality() -> QualityPolicy {
        QualityPolicy {
            required_kinds: vec![
                "build".into(),
                "test".into(),
                "functional".into(),
                "negative".into(),
            ],
            required_tags: Vec::new(),
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-10-23T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn informational_assessment_projects_as_assessed_without_a_campaign() {
        assert_eq!(
            project_lead_request_state_with_reason(
                LeadRequestState::Blocked,
                None,
                None,
                false,
                Some("informational_assessment: no execution plan is required for this intent"),
            ),
            LeadRequestProjectionState::Assessed
        );
        assert_eq!(
            project_lead_request_state_with_reason(
                LeadRequestState::Blocked,
                None,
                None,
                false,
                Some("campaign cancelled"),
            ),
            LeadRequestProjectionState::Blocked
        );
    }

    #[test]
    fn lead_projection_precedence_is_campaign_then_withdrawal_then_state() {
        use LeadRequestProjectionState as P;
        use LeadRequestState as L;
        assert_eq!(
            project_lead_request_state(L::Failed, Some("AUTHORIZED"), None, true),
            P::Executing
        );
        assert_eq!(
            project_lead_request_state(L::Running, Some("CANCELLED"), None, false),
            P::Cancelled
        );
        assert_eq!(
            project_lead_request_state(L::Running, Some("FAILED"), None, false),
            P::Failed
        );
        assert_eq!(
            project_lead_request_state(L::Running, Some("AUTHORIZED"), Some("ACCEPTED"), false),
            P::Completed
        );
        assert_eq!(
            project_lead_request_state(
                L::Running,
                Some("AUTHORIZED"),
                Some("REPAIR_REQUIRED"),
                false
            ),
            P::Blocked
        );
        assert_eq!(
            project_lead_request_state(
                L::Running,
                Some("AUTHORIZED"),
                Some("HUMAN_REQUIRED"),
                false
            ),
            P::Blocked
        );
        assert_eq!(
            project_lead_request_state(L::Ready, None, None, true),
            P::Withdrawn
        );
        assert_eq!(
            project_lead_request_state(L::Frozen, None, None, false),
            P::AwaitingApproval
        );
        assert_eq!(
            project_lead_request_state(L::Planned, None, None, false),
            P::PlanReady
        );
    }

    fn project() -> ProjectBinding {
        ProjectBinding {
            id: "project-1".into(),
            active: true,
            config_hash: "a".repeat(64),
            allowed_paths: vec!["src".into(), "docs".into()],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            quality_profile: generic_quality(),
            license_policy: LicensePolicy::default(),
        }
    }

    fn action() -> ActionBinding {
        ActionBinding {
            id: "action-1".into(),
            project_id: "project-1".into(),
            status: ActionStatus::Pending,
        }
    }

    fn grant() -> StandingDelegation {
        let mut grant = StandingDelegation {
            id: "grant-1".into(),
            principal_id: "owner-1".into(),
            audit_id: "audit-1".into(),
            project_id: "project-1".into(),
            revision: 1,
            content_hash: String::new(),
            objective_classes: vec![ObjectiveClass::Feature, ObjectiveClass::Maintenance],
            allowed_paths: vec!["src".into(), "docs".into()],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            risk_classes: vec![RiskClass::R0, RiskClass::R1, RiskClass::R2],
            autonomous_start: true,
            autonomous_risk_classes: vec![RiskClass::R0],
            route: ProviderRoute {
                provider: "opencode".into(),
                model: "deepseek-v4.1-flash".into(),
                mode: "build".into(),
            },
            max_attempts: 2,
            max_timeout_secs: 300,
            max_repair_cycles: 1,
            max_wall_clock_secs: 1_800,
            max_parallel: 2,
            max_sessions: 16,
            max_requests: 4,
            max_cumulative_sessions: 32,
            max_cumulative_attempts: 32,
            expires_at: now() + chrono::Duration::days(1),
            revoked_at: None,
        };
        grant.content_hash = grant.compute_content_hash();
        grant
    }

    fn operations() -> OperationLimits {
        OperationLimits {
            model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
            tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
            max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_generation_tokens: std::num::NonZeroU32::new(8_192).unwrap(),
            max_in_flight_operations: std::num::NonZeroU32::new(4).unwrap(),
        }
    }

    fn progress_policy() -> ProgressPolicy {
        ProgressPolicy {
            enabled: true,
            identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
            no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
            action: crate::execution_policy::ProgressAction::Diagnose,
            autonomy: Default::default(),
        }
    }

    fn grant_v2() -> StandingDelegationV2 {
        let mut grant = StandingDelegationV2 {
            id: "grant-1".into(),
            principal_id: "owner-1".into(),
            audit_id: "audit-1".into(),
            project_id: "project-1".into(),
            revision: 1,
            content_hash: String::new(),
            objective_classes: vec![ObjectiveClass::Feature, ObjectiveClass::Maintenance],
            allowed_paths: vec!["src".into(), "docs".into()],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            risk_classes: vec![RiskClass::R0, RiskClass::R1, RiskClass::R2],
            autonomous_start: true,
            autonomous_risk_classes: vec![RiskClass::R0],
            route: ProviderRoute {
                provider: "opencode".into(),
                model: "deepseek-v4.1-flash".into(),
                mode: "build".into(),
            },
            max_timeout_secs: 300,
            max_parallel: 2,
            operations: operations(),
            progress: progress_policy(),
            expires_at: now() + chrono::Duration::days(1),
            revoked_at: None,
        };
        grant.content_hash = grant.compute_content_hash();
        grant
    }

    fn checks() -> (Vec<SpecCheck>, Vec<SpecCheck>) {
        let acceptance = vec![
            SpecCheck {
                id: "format".into(),
                kind: "format".into(),
                tags: Vec::new(),
                description: "format".into(),
                command: vec!["cargo".into(), "fmt".into(), "--check".into()],
                expect_exit: 0,
                timeout_secs: 60,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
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
                id: "test".into(),
                kind: "test".into(),
                tags: Vec::new(),
                description: "test".into(),
                command: vec!["cargo".into(), "test".into()],
                expect_exit: 0,
                timeout_secs: 120,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
            SpecCheck {
                id: "functional".into(),
                kind: "functional".into(),
                tags: Vec::new(),
                description: "functional".into(),
                command: vec!["cargo".into(), "run".into()],
                expect_exit: 0,
                timeout_secs: 120,
                environment_plan_id: None,
                environment_spec_sha256: None,
            },
        ];
        let negative = vec![SpecCheck {
            id: "negative".into(),
            kind: "negative".into(),
            tags: Vec::new(),
            description: "invalid input rejected".into(),
            command: vec!["cargo".into(), "run".into(), "--invalid".into()],
            expect_exit: 1,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }];
        (acceptance, negative)
    }

    fn unit(id: &str) -> LeadWorkUnit {
        LeadWorkUnit {
            id: id.into(),
            kind: WorkUnitKind::Implementation,
            description: format!("Implement {id}"),
            depends_on: Vec::new(),
            allowed_paths: vec![format!("src/{id}")],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            acceptance_criteria: Vec::new(),
            negative_cases: Vec::new(),
        }
    }

    fn proposal(units: Vec<LeadWorkUnit>) -> LeadPlanProposal {
        let (acceptance_criteria, negative_cases) = checks();
        LeadPlanProposal {
            project_id: "project-1".into(),
            action_id: "action-1".into(),
            base_revision: "b".repeat(40),
            project_config_hash: "a".repeat(64),
            objective: "Implement the bounded feature.".into(),
            class: ObjectiveClass::Feature,
            assumptions: vec!["The repository is clean.".into()],
            risks: vec!["Review scope.".into()],
            acceptance_criteria,
            negative_cases,
            quality_profile: generic_quality(),
            risk_class: RiskClass::R1,
            budget: SpecBudget {
                max_attempts: 2,
                timeout_secs: 300,
            },
            route: grant().route,
            max_repair_cycles: 1,
            max_wall_clock_secs: 1_800,
            max_parallel: 2,
            max_sessions: 12,
            work_units: units,
            environment_proposal: None,
        }
    }

    fn assert_valid(value: &LeadPlanProposal) {
        value
            .validate(&grant(), &project(), &action(), now())
            .expect("valid proposal");
    }

    #[test]
    fn delegation_requires_explicit_autonomous_policy_and_immutable_hash() {
        let mut value = grant();
        assert!(value.validate(now()).is_ok());
        value.autonomous_start = false;
        assert!(value.validate(now()).is_err());
        value.autonomous_start = true;
        value.autonomous_risk_classes = vec![RiskClass::R2];
        assert!(value.validate(now()).is_err());
        let mut value = grant();
        value.autonomous_risk_classes.clear();
        value.autonomous_start = false;
        value.content_hash = value.compute_content_hash();
        assert!(value.validate(now()).is_ok());
        let mut tampered = grant();
        tampered.max_attempts = 4;
        assert!(tampered.validate(now()).is_err());
    }

    #[test]
    fn delegation_rejects_expired_revoked_and_unordered_limits() {
        let mut expired = grant();
        expired.expires_at = now();
        expired.content_hash = expired.compute_content_hash();
        assert!(expired.validate(now()).is_err());

        let mut revoked = grant();
        revoked.revoked_at = Some(now());
        assert!(revoked.validate(now()).is_err());

        let mut unordered = grant();
        unordered.max_cumulative_sessions = unordered.max_sessions - 1;
        unordered.content_hash = unordered.compute_content_hash();
        assert!(unordered.validate(now()).is_err());
    }

    #[test]
    fn delegation_rejects_unsafe_paths_and_routes() {
        let mut unsafe_path = grant();
        unsafe_path.allowed_paths = vec!["../escape".into()];
        unsafe_path.content_hash = unsafe_path.compute_content_hash();
        assert!(unsafe_path.validate(now()).is_err());

        let mut route = grant();
        route.route.provider = "custom provider".into();
        route.content_hash = route.compute_content_hash();
        assert!(route.validate(now()).is_err());

        let mut custom = grant();
        custom.route = ProviderRoute {
            provider: "acme-local".into(),
            model: "acme-model-1".into(),
            mode: "build".into(),
        };
        custom.content_hash = custom.compute_content_hash();
        assert!(custom.validate(now()).is_ok());
    }

    #[test]
    fn proposal_accepts_sequential_parallel_and_fan_in_graphs() {
        let sequential = proposal(vec![unit("api"), {
            let mut second = unit("ui");
            second.depends_on = vec!["api".into()];
            second
        }]);
        assert_valid(&sequential);

        let parallel = proposal(vec![unit("api"), unit("ui")]);
        assert_valid(&parallel);

        let fan_in = proposal(vec![unit("api"), unit("ui"), {
            let mut wiring = unit("wiring");
            wiring.allowed_paths = vec!["src/wiring".into()];
            wiring.depends_on = vec!["api".into(), "ui".into()];
            wiring
        }]);
        assert_valid(&fan_in);
        assert!(!fan_in.needs_integration());
        assert_eq!(fan_in.terminal_units().len(), 1);
        let separate_terminals = proposal(vec![unit("api"), unit("ui")]);
        assert!(separate_terminals.needs_integration());
        assert_eq!(separate_terminals.terminal_units().len(), 2);
    }

    #[test]
    fn graph_rejects_invalid_shapes_scope_and_budget() {
        let mut cases: Vec<(&str, LeadPlanProposal)> = Vec::new();
        // An empty WorkUnits array is valid: the Planner owns decomposition.
        cases.push((
            "unknown dependency",
            proposal(vec![{
                let mut value = unit("api");
                value.depends_on = vec!["missing".into()];
                value
            }]),
        ));
        cases.push((
            "self dependency",
            proposal(vec![{
                let mut value = unit("api");
                value.depends_on = vec!["api".into()];
                value
            }]),
        ));
        cases.push((
            "cycle",
            proposal(vec![
                {
                    let mut api = unit("api");
                    api.depends_on = vec!["ui".into()];
                    api
                },
                {
                    let mut ui = unit("ui");
                    ui.depends_on = vec!["api".into()];
                    ui
                },
            ]),
        ));
        cases.push(("duplicate", proposal(vec![unit("api"), unit("api")])));
        cases.push((
            "parallel overlap",
            proposal(vec![
                {
                    let mut api = unit("api");
                    api.allowed_paths = vec!["src".into()];
                    api
                },
                {
                    let mut ui = unit("ui");
                    ui.allowed_paths = vec!["src/ui".into()];
                    ui
                },
            ]),
        ));
        cases.push((
            "outside grant",
            proposal(vec![{
                let mut api = unit("api");
                api.allowed_paths = vec!["outside".into()];
                api
            }]),
        ));
        cases.push((
            "capability expansion",
            proposal(vec![{
                let mut api = unit("api");
                api.capabilities.push("browser".into());
                api
            }]),
        ));
        for (name, value) in cases {
            assert!(
                value
                    .validate(&grant(), &project(), &action(), now())
                    .is_err(),
                "{name} should be rejected"
            );
        }
    }

    #[test]
    fn graph_rejects_bad_ids_checks_and_session_escalation() {
        let mut bad_id = proposal(vec![unit("API")]);
        assert!(
            bad_id
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );
        bad_id = proposal(vec![unit("api")]);
        bad_id.negative_cases[0].expect_exit = 0;
        assert!(
            bad_id
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );
        let mut escalated = proposal(vec![unit("api")]);
        escalated.max_sessions = grant().max_sessions + 1;
        assert!(
            escalated
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );
        let mut missing_kind = proposal(vec![unit("api")]);
        missing_kind
            .acceptance_criteria
            .retain(|check| check.kind != "build");
        assert!(
            missing_kind
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );
    }

    #[test]
    fn provider_route_validation_is_shape_only_for_custom_connections() {
        let route = ProviderRoute {
            provider: "acme-local".into(),
            model: "acme-model-1".into(),
            mode: "plan".into(),
        };
        assert!(route.validate().is_ok());
        let blank = ProviderRoute {
            provider: "acme-local".into(),
            model: "acme model".into(),
            mode: "build".into(),
        };
        assert!(blank.validate().is_err());
    }

    #[test]
    fn proposal_rejects_binding_scope_and_route_violations() {
        let mut wrong_action = proposal(vec![unit("api")]);
        wrong_action.action_id = "action-2".into();
        assert!(
            wrong_action
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );

        let mut stale = proposal(vec![unit("api")]);
        stale.project_config_hash = "c".repeat(64);
        assert!(
            stale
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );

        let mut outside = proposal(vec![unit("api")]);
        outside.class = ObjectiveClass::Refactor;
        assert!(
            outside
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );

        let mut route = proposal(vec![unit("api")]);
        route.route.model = "other".into();
        assert!(
            route
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );

        let mut bad_base = proposal(vec![unit("api")]);
        bad_base.base_revision = "not-a-sha".into();
        assert!(
            bad_base
                .validate(&grant(), &project(), &action(), now())
                .is_err()
        );
    }

    fn assessment() -> LeadAssessment {
        LeadAssessment {
            schema_revision: 1,
            project_id: "project-1".into(),
            action_id: "action-1".into(),
            request_id: "request-1".into(),
            evidence_refs: vec!["repository-files".into()],
            intent: Intent::Change,
            complexity: Complexity::Small,
            effort_estimate: EffortEstimate {
                status: EffortStatus::Estimated,
                unit: "person-hours".into(),
                min_person_hours: 2,
                max_person_hours: 4,
                assumptions: vec!["One component.".into()],
                unknown_reason: String::new(),
            },
            knowledge_gaps: vec!["No runtime trace.".into()],
            change_impact: vec!["src/api".into()],
            validation_needs: vec!["unit and functional checks".into()],
            assumptions: vec!["Repository remains clean.".into()],
            uncertainty: vec!["External integration untested.".into()],
            suggested_next_action: "Freeze the bounded plan.".into(),
            proposal: Some(proposal(vec![unit("api")])),
        }
    }

    fn assessment_input() -> AssessmentInput {
        AssessmentInput {
            project_id: "project-1".into(),
            action_id: "action-1".into(),
            request_id: "request-1".into(),
            objective: "Implement the bounded feature.".into(),
            allowed_evidence_refs: BTreeSet::from(["repository-files".to_string()]),
        }
    }

    #[test]
    fn assessment_accepts_typed_evidence_and_estimate() {
        assessment().validate(&assessment_input()).unwrap();
    }

    #[test]
    fn a_change_without_a_proposal_is_rejected() {
        let mut value = assessment();
        value.proposal = None;
        assert!(value.validate(&assessment_input()).is_err());
        let mut informational = assessment();
        informational.intent = Intent::Informational;
        informational.proposal = None;
        informational.effort_estimate = EffortEstimate {
            status: EffortStatus::NotRequested,
            unit: String::new(),
            min_person_hours: 0,
            max_person_hours: 0,
            assumptions: Vec::new(),
            unknown_reason: String::new(),
        };
        let input = AssessmentInput {
            objective: "Explain the behavior.".into(),
            ..assessment_input()
        };
        assert!(informational.validate(&input).is_ok());
    }

    #[test]
    fn informational_effort_is_normalized_before_validation() {
        let mut value = assessment();
        value.intent = Intent::Informational;
        value.proposal = None;
        let raw = serde_json::to_vec(&value).unwrap();
        let input = AssessmentInput {
            objective: "Explain how the validator treats leap years.".into(),
            ..assessment_input()
        };
        let decoded = LeadAssessment::from_json(&raw, &input).unwrap();
        assert_eq!(decoded.effort_estimate.status, EffortStatus::NotRequested);
        assert_eq!(decoded.effort_estimate.max_person_hours, 0);
    }

    #[test]
    fn informational_no_agent_assessment_with_blank_next_action_is_planless_and_assessed() {
        let mut value = assessment();
        value.intent = Intent::Informational;
        value.proposal = None;
        value.suggested_next_action = " \t ".into();
        let input = AssessmentInput {
            objective: "Explain what a vlog is and list typical features.".into(),
            ..assessment_input()
        };
        let raw = serde_json::to_vec(&value).unwrap();
        let decoded = LeadAssessment::from_json(&raw, &input).unwrap();
        assert_eq!(decoded.intent, Intent::Informational);
        assert_eq!(
            decoded.suggested_next_action,
            SUGGESTED_NEXT_ACTION_NO_ACTION
        );
        assert!(decoded.proposal.is_none());
        assert_eq!(
            project_lead_request_state_with_reason(
                LeadRequestState::Blocked,
                None,
                None,
                false,
                Some("informational_assessment: no execution plan is required for this intent"),
            ),
            LeadRequestProjectionState::Assessed
        );
    }

    #[test]
    fn change_assessment_with_blank_next_action_gets_review_default_and_requires_a_proposal() {
        let mut value = assessment();
        value.suggested_next_action = String::new();
        let input = assessment_input();
        let decoded =
            LeadAssessment::from_json(&serde_json::to_vec(&value).unwrap(), &input).unwrap();
        assert_eq!(decoded.suggested_next_action, SUGGESTED_NEXT_ACTION_REVIEW);
        assert!(decoded.proposal.is_some());

        value.proposal = None;
        assert!(LeadAssessment::from_json(&serde_json::to_vec(&value).unwrap(), &input).is_err());
    }

    #[test]
    fn overlong_next_action_is_truncated_on_a_character_boundary() {
        let mut value = assessment();
        value.intent = Intent::Audit;
        value.proposal = None;
        value.suggested_next_action = "é".repeat(MAX_NOTE_CHARS + 17);
        let raw = serde_json::to_vec(&value).unwrap();
        let decoded = LeadAssessment::from_json(&raw, &assessment_input()).unwrap();
        assert_eq!(
            decoded.suggested_next_action.chars().count(),
            MAX_NOTE_CHARS
        );
        assert!(decoded.suggested_next_action.starts_with('é'));
    }

    #[test]
    fn assessment_rejects_strict_schema_and_identity_violations() {
        let input = assessment_input();
        let mut wrong = assessment();
        wrong.project_id = "other".into();
        assert!(wrong.validate(&input).is_err());

        let mut evidence = assessment();
        evidence.evidence_refs = vec!["not-supplied".into()];
        assert!(evidence.validate(&input).is_err());

        let mut duplicate = assessment();
        duplicate.evidence_refs.push("repository-files".into());
        assert!(duplicate.validate(&input).is_err());

        let mut point_estimate = assessment();
        point_estimate.effort_estimate.max_person_hours =
            point_estimate.effort_estimate.min_person_hours;
        point_estimate.validate(&input).unwrap();

        let mut inverted = assessment();
        inverted.effort_estimate.min_person_hours = 2;
        inverted.effort_estimate.max_person_hours = 1;
        assert!(inverted.validate(&input).is_err());

        let mut sub_hour = assessment();
        sub_hour.effort_estimate.min_person_hours = 0;
        sub_hour.effort_estimate.max_person_hours = 1;
        sub_hour.validate(&input).unwrap();

        let mut missing = assessment();
        missing.effort_estimate = EffortEstimate {
            status: EffortStatus::NotRequested,
            unit: String::new(),
            min_person_hours: 0,
            max_person_hours: 0,
            assumptions: Vec::new(),
            unknown_reason: String::new(),
        };
        assert!(missing.validate(&input).is_err());
    }

    #[test]
    fn assessment_rejects_unknown_fields_duplicate_keys_and_trailing_json() {
        let input = assessment_input();
        let base = serde_json::to_string(&assessment()).unwrap();
        let unknown = base.replacen('{', "{\"unknownField\":1,", 1);
        assert!(LeadAssessment::from_json(unknown.as_bytes(), &input).is_err());
        let duplicate = base.replacen('{', "{\"intent\":\"change\",", 1);
        assert!(LeadAssessment::from_json(duplicate.as_bytes(), &input).is_err());
        let trailing = format!("{base}{{}}");
        assert!(LeadAssessment::from_json(trailing.as_bytes(), &input).is_err());
    }

    #[test]
    fn non_change_intent_cannot_carry_a_proposal_even_without_units() {
        let mut value = assessment();
        value.intent = Intent::Audit;
        value.effort_estimate = EffortEstimate {
            status: EffortStatus::NotRequested,
            unit: String::new(),
            min_person_hours: 0,
            max_person_hours: 0,
            assumptions: Vec::new(),
            unknown_reason: String::new(),
        };
        value.proposal.as_mut().unwrap().work_units.clear();
        let error = value.validate(&assessment_input()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid assessment: a non-change intent cannot include an executable proposal"
        );
        value.proposal.as_mut().unwrap().work_units = vec![unit("api")];
        assert!(value.validate(&assessment_input()).is_err());
    }

    #[test]
    fn change_intent_with_work_units_is_accepted() {
        let mut value = assessment();
        value.intent = Intent::Change;
        value.proposal.as_mut().unwrap().work_units = vec![unit("api")];
        value.validate(&assessment_input()).unwrap();
    }

    #[test]
    fn every_declared_work_unit_needs_its_own_path_scope() {
        let grant = grant();
        let project = project();
        let mut value = proposal(vec![unit("api")]);
        let mut empty = unit("tests");
        empty.allowed_paths.clear();
        value.work_units.push(empty);
        let error = value
            .validate_work_units_against(&grant.allowed_paths, &grant.capabilities, &project)
            .unwrap_err();
        assert!(
            error.to_string().contains("allowedPaths must not be empty"),
            "{error}"
        );
    }

    #[test]
    fn resolved_work_graph_units_must_fit_the_session_budget() {
        let mut value = proposal(vec![unit("api")]);
        value.budget.max_attempts = 1;
        value.max_repair_cycles = 0;
        value.max_sessions = 3;
        // One assessment plus two implementation attempts fit 3 sessions.
        value.validate_resolved_units(2).unwrap();
        // Three units would require a fourth session and are rejected before
        // any per-unit ActionSpec or attempt is created.
        let error = value.validate_resolved_units(3).unwrap_err();
        assert!(matches!(error, LeadError::Budget(_)), "{error}");
        assert!(value.validate_resolved_units(0).is_err());
    }

    #[test]
    fn lead_proposal_may_omit_executable_units() {
        // P1: the Lead coordinates; the Planner's validated WorkGraph is the
        // only source of executable units, so an empty Lead WorkUnits array is
        // valid and must not be replaced by a synthetic unit.
        assert_valid(&proposal(Vec::new()));
    }

    #[test]
    fn custom_check_kinds_tags_and_capabilities_are_open_data() {
        let quality = QualityPolicy {
            required_kinds: vec!["smoke".into()],
            required_tags: vec!["security".into()],
        };
        let mut project = project();
        project.quality_profile = quality.clone();
        let mut acceptance_criteria = checks().0;
        acceptance_criteria.push(SpecCheck {
            id: "smoke".into(),
            kind: "smoke".into(),
            tags: vec!["security".into()],
            description: "custom smoke check".into(),
            command: vec!["true".into()],
            expect_exit: 0,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        });
        let mut value = proposal(vec![unit("api")]);
        value.quality_profile = quality;
        value.acceptance_criteria = acceptance_criteria;
        value
            .validate(&grant(), &project, &action(), now())
            .expect("custom kind and tag satisfy configured policy");

        let mut missing_tag = value.clone();
        missing_tag
            .acceptance_criteria
            .retain(|check| check.kind != "smoke");
        let error = missing_tag
            .validate(&grant(), &project, &action(), now())
            .unwrap_err();
        assert!(error.to_string().contains("smoke"), "{error}");

        let mut escaped = value;
        escaped.acceptance_criteria[0].kind = "smoke kind".into();
        assert!(
            escaped
                .validate(&grant(), &project, &action(), now())
                .is_err()
        );
    }

    #[test]
    fn empty_project_capabilities_do_not_narrow_work_units() {
        let mut project = project();
        project.capabilities.clear();
        let value = proposal(vec![unit("api")]);
        value
            .validate(&grant(), &project, &action(), now())
            .expect("empty project capabilities are optional");
    }

    #[test]
    fn negative_tag_convention_accepts_custom_kinds() {
        let quality = QualityPolicy {
            required_kinds: vec!["custom-rejection".into()],
            required_tags: vec!["negative".into()],
        };
        let mut project = project();
        project.quality_profile = quality.clone();
        let mut value = proposal(vec![unit("api")]);
        value.quality_profile = quality;
        value.negative_cases = vec![SpecCheck {
            id: "custom-negative".into(),
            kind: "custom-rejection".into(),
            tags: vec!["negative".into()],
            description: "custom kind tagged negative".into(),
            command: vec!["false".into()],
            expect_exit: 1,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }];
        value
            .validate(&grant(), &project, &action(), now())
            .expect("custom kind/tag negative convention");
    }

    #[test]
    fn fixture_assessment_builds_a_valid_deterministic_plan() {
        let mut config = ProjectConfig {
            project_id: "project-1".into(),
            revision: 1,
            config_hash: String::new(),
            repository: "/repo".into(),
            base_commit: "a".repeat(40),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            quality_profile: generic_quality(),
            license_policy: LicensePolicy::default(),
            active: true,
            updated_at: "2026-10-24T00:00:00Z".into(),
            dependencies: Default::default(),

            environment: Default::default(),
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        config.config_hash = config.compute_hash();
        let action = ActionBinding {
            id: "action-1".into(),
            project_id: "project-1".into(),
            status: ActionStatus::Pending,
        };
        let spec = crate::db::ActionSpec {
            schema_version: 1,
            project_id: "project-1".into(),
            repository: "/repo".into(),
            base_commit: config.base_commit.clone(),
            objective: "Implement the feature.".into(),
            objective_sha256: "b".repeat(64),
            provider: "opencode".into(),
            model: "deepseek-v4.1-flash".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: config.excluded_paths.clone(),
            checks: checks().0.into_iter().chain(checks().1).collect(),
            dependency_plan: None,
            dependencies_required: false,
            environment_plan_id: None,
            environment_plan_sha256: None,
            environment_spec_sha256: None,
            environment_builder_image: None,
            environment_builder_image_digest: None,
            environment_required: false,

            environment_spec_id: None,
        };
        let (assessment, proposal) = fixture_lead_assessment(
            "request-1",
            &config,
            &action,
            &spec,
            "Implement the feature.",
            &grant_v2(),
            now(),
        )
        .unwrap();
        assert_eq!(assessment.request_id, "request-1");
        assert_eq!(assessment.intent, Intent::Change);
        assert_eq!(proposal.work_units.len(), 1);
        assert_eq!(proposal.base_revision, config.base_commit);
        assert_eq!(proposal.project_config_hash, config.config_hash);
    }

    #[test]
    fn lead_state_machine_rejects_illegal_transitions() {
        use LeadRequestState::*;
        assert_eq!(Submitted.transition(Assessing).unwrap(), Assessing);
        assert_eq!(Assessing.transition(Planned).unwrap(), Planned);
        assert_eq!(Planned.transition(Frozen).unwrap(), Frozen);
        assert_eq!(Frozen.transition(Ready).unwrap(), Ready);
        assert_eq!(Ready.transition(Running).unwrap(), Running);
        assert!(Submitted.transition(Running).is_err());
        assert!(Blocked.transition(Running).is_err());
        assert!(Running.transition(Ready).is_err());
    }

    fn environment_proposal() -> EnvironmentProposal {
        use crate::planning::environment::{
            CommandRequirement, PackageRequirement, ToolchainRequirement,
        };
        EnvironmentProposal {
            nixpkgs: Some("github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into()),
            toolchains: vec![ToolchainRequirement {
                id: "node".into(),
                version: "22.14.0".into(),
                source: "lead-proposal".into(),
                evidence: Vec::new(),
            }],
            packages: vec![PackageRequirement {
                name: "nodejs".into(),
                version: "22.14.0".into(),
                license: "MIT".into(),
                source: "nixpkgs".into(),
                attr: "nodejs_22".into(),
                sha256: String::new(),
                unfree: false,
                attribution: "Node.js is MIT licensed.".into(),
            }],
            commands: std::collections::BTreeMap::from([(
                "test".into(),
                CommandRequirement {
                    argv: vec!["npm".into(), "test".into()],
                    cwd: ".".into(),
                    timeout_secs: 300,
                    expect_exit: 0,
                },
            )]),
            ..EnvironmentProposal::default()
        }
    }

    #[test]
    fn lead_proposal_round_trips_a_bounded_environment_proposal() {
        let mut value = proposal(vec![unit("api")]);
        value.environment_proposal = Some(environment_proposal());
        let raw = serde_json::to_vec(&value).unwrap();
        let decoded: LeadPlanProposal = serde_json::from_slice(&raw).unwrap();
        assert_eq!(decoded.environment_proposal, value.environment_proposal);
        decoded
            .environment_proposal
            .as_ref()
            .expect("decoded environment proposal")
            .validate()
            .unwrap();
        let schema = serde_json::to_value(schemars::schema_for!(LeadPlanProposal)).unwrap();
        assert!(schema["properties"]["environmentProposal"].is_object());
        assert!(
            crate::model_output::validate_provider_schema(&schema).is_ok(),
            "the environment proposal schema must remain provider-compatible"
        );
    }

    #[test]
    fn lead_proposal_rejects_an_unfree_environment_proposal() {
        let mut value = proposal(vec![unit("api")]);
        let mut environment = environment_proposal();
        environment.allow_unfree = true;
        value.environment_proposal = Some(environment);
        assert!(
            value
                .validate(&grant(), &project(), &action(), now())
                .is_err(),
            "model output cannot enable allowUnfree"
        );
    }

    #[test]
    fn plan_hash_binds_proposal_grant_and_configuration() {
        let value = proposal(vec![unit("api")]);
        let grant = grant();
        let first = plan_hash(&value, &grant, &project().config_hash);
        assert_eq!(first, plan_hash(&value, &grant, &project().config_hash));
        assert_ne!(first, plan_hash(&value, &grant, &"c".repeat(64)));
        let mut changed = value.clone();
        changed.objective.push('!');
        assert_ne!(first, plan_hash(&changed, &grant, &project().config_hash));
    }

    #[test]
    fn notes_and_paths_are_bounded_and_safe() {
        for path in ["../escape", "/absolute", "a\\b", ".git", "a//b", "a/."] {
            assert!(!is_safe_relative_path(path), "{path}");
        }
        for path in ["src", "src/api", "docs/readme.md"] {
            assert!(is_safe_relative_path(path), "{path}");
        }
        assert!(is_safe_scope_path("."));
        assert!(!is_safe_scope_path(".."));
        assert!(!is_safe_scope_path("../secret"));
        assert!(path_within("web/index.html", "."));
        assert!(!path_within("../secret", "."));
        assert!(covered_by("web/index.html", &[".".into()]));
        assert!(is_git_object_id(&"a".repeat(40)));
        assert!(!is_git_object_id(&"g".repeat(40)));
    }
}
