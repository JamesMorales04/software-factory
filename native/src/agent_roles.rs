//! Per-role agent topology configuration.
//!
//! This module is the Core-owned registry and route/policy domain for the
//! agent-per-role topology. It grants no authority: a role route selects a
//! provider connection and model for a future runtime call, while Core remains
//! the only owner of leases, budgets, authorization, tool grants, candidate
//! acceptance and delivery.
//!
//! Adding a canonical role is a **data migration**: insert an
//! `agent_role_definitions` row, a first default route revision and a head row.
//! No Rust behaviour matches on a role name; validation and presentation derive
//! from the stored role definition, capability flags and allowed tool packs.
//!
//! Decision mechanisms: role registration, bounds, capability compatibility,
//! revision identity and fallback permission are `DETERMINISTIC`. No model can
//! create, widen or validate a role configuration.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use ts_rs::TS;

pub const MAX_ROLE_SLUG_CHARS: usize = 64;
pub const MAX_DISPLAY_NAME_CHARS: usize = 80;
pub const MAX_PROVIDER_CHARS: usize = 64;
pub const MAX_MODEL_CHARS: usize = 200;
pub const MAX_BASE_URL_CHARS: usize = 2_048;
pub const MAX_INPUT_TOKENS: u32 = 10_000_000;
pub const MAX_OUTPUT_TOKENS: u32 = 1_000_000;
pub const MAX_TIMEOUT_SECS: u32 = 3_600;
pub const MAX_RETRIES: u32 = 10;
pub const MAX_ROLE_CONCURRENCY: u32 = 32;
pub const MAX_POLICY_CONCURRENCY: u32 = 32;
pub const MAX_TRIGGER_THRESHOLD: u32 = 100;
pub const MAX_INTERVENTIONS_PER_CAMPAIGN: u32 = 100;
pub const MAX_COOLDOWN_SECS: u32 = 86_400;
pub const MAX_HANDOFF_TTL_SECS: u32 = 86_400;

/// Canonical model-backed role slugs. These constants exist for tests,
/// documentation and the built-in Office projection; runtime behaviour must
/// read the registry, not a hard-coded list.
pub const SEEDED_ROLES: [&str; 10] = [
    "lead",
    "triage",
    "planner",
    "spec_manager",
    "explorer",
    "librarian",
    "implementer",
    "repairer",
    "reviewer",
    "operation_manager",
];

/// Roles that must always exist and have a route in a complete deployment.
pub const MANDATORY_ROLES: [&str; 2] = ["lead", "operation_manager"];

/// Reviewer specializations are skills of the single `reviewer` role, never
/// separate model roles.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS,
)]
#[serde(rename_all = "snake_case")]
pub enum ReviewerSpecialization {
    Functional,
    Architecture,
    CodeQuality,
    Security,
    Testing,
    Operability,
}

impl ReviewerSpecialization {
    pub const ALL: [Self; 6] = [
        Self::Functional,
        Self::Architecture,
        Self::CodeQuality,
        Self::Security,
        Self::Testing,
        Self::Operability,
    ];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "functional" => Some(Self::Functional),
            "architecture" => Some(Self::Architecture),
            "code_quality" => Some(Self::CodeQuality),
            "security" => Some(Self::Security),
            "testing" => Some(Self::Testing),
            "operability" => Some(Self::Operability),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Functional => "functional",
            Self::Architecture => "architecture",
            Self::CodeQuality => "code_quality",
            Self::Security => "security",
            Self::Testing => "testing",
            Self::Operability => "operability",
        }
    }

    /// The exact code-owned reviewer wire value used by frozen plans.
    pub fn wire_value(self) -> &'static str {
        match self {
            Self::Functional => "FUNCTIONAL",
            Self::Architecture => "ARCHITECTURE",
            Self::CodeQuality => "CODE_QUALITY",
            Self::Security => "SECURITY",
            Self::Testing => "TESTING",
            Self::Operability => "OPERABILITY",
        }
    }
}

/// Optional provider/model override for one reviewer specialization. The
/// specialization inherits the base `reviewer` route for every other field and
/// when no override exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewerRouteOverride {
    pub specialization: ReviewerSpecialization,
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
    pub revision: u32,
    pub source: AgentConfigSource,
    pub updated_at: String,
}

/// Apply one specialization override to the base reviewer route. The
/// provider/model/thinking selection changes; limits, fallback and tool pack
/// stay inherited from the single canonical reviewer route.
pub fn resolve_reviewer_specialization_route(
    base: &AgentRoleRoute,
    override_route: Option<&ReviewerRouteOverride>,
) -> AgentRoleRoute {
    let Some(override_route) = override_route else {
        return base.clone();
    };
    let mut route = base.clone();
    route.provider = override_route.provider.clone();
    route.model = override_route.model.clone();
    route.thinking = override_route.thinking;
    route
}

/// Validate the canonical role set: exactly the ten model-backed roles, with
/// the mandatory lead and operation-manager roles present.
pub fn validate_canonical_roles(definitions: &[AgentRoleDefinition]) -> Result<(), AgentRoleError> {
    let mut seen = BTreeSet::new();
    for definition in definitions {
        definition.validate()?;
        if !SEEDED_ROLES.contains(&definition.role.as_str()) {
            return Err(AgentRoleError::UnknownRole(definition.role.clone()));
        }
        if !seen.insert(definition.role.as_str()) {
            return Err(AgentRoleError::Invalid(
                "agent role definitions must be unique".into(),
            ));
        }
    }
    if !seen.contains("lead") {
        return Err(AgentRoleError::LeadRouteRequired);
    }
    if !seen.contains("operation_manager") {
        return Err(AgentRoleError::SupervisionPolicyRequired);
    }
    if seen.len() != SEEDED_ROLES.len() {
        let missing = SEEDED_ROLES
            .iter()
            .filter(|role| !seen.contains(*role))
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AgentRoleError::UnknownRole(format!(
            "canonical roles are missing: {missing}"
        )));
    }
    Ok(())
}

/// Canonical compiled tool-pack revision. Core freezes this exact string into a
/// handoff; a caller cannot select a wider pack by supplying a different value.
pub fn tool_pack_revision(role: &str, pack: ToolPack, _route_revision: u32) -> String {
    format!("toolpack:v1:{role}:{}", pack.as_str())
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AgentRoleError {
    #[error("unknown agent role: {0}")]
    UnknownRole(String),
    #[error("invalid agent role configuration: {0}")]
    Invalid(String),
    #[error("agent model capability is unsupported: {0}")]
    CapabilityUnsupported(String),
    #[error("agent role capability is unverified: {0}")]
    CapabilityUnverified(String),
    #[error("agent model capability is unknown: {0}")]
    CapabilityUnknown(String),
    #[error("agent provider is not configured: {0}")]
    ProviderNotConfigured(String),
    #[error("agent provider is disabled: {0}")]
    ProviderDisabled(String),
    #[error("agent fallback is not permitted by the runtime policy")]
    FallbackNotPermitted,
    #[error("agent fallback route is invalid: {0}")]
    FallbackInvalid(String),
    #[error("agent supervisor route is not executable")]
    SupervisorRouteNotExecutable,
    #[error("agent capability probe is unavailable: {0}")]
    CapabilityProbeUnavailable(String),
    #[error("an agent capability probe is already in flight for this provider/model")]
    CapabilityProbeInFlight,
    #[error("agent capability probe requires a stored provider credential and master key")]
    CapabilityProbeCredentialRequired,
    #[error("agent capability probe does not support this provider transport: {0}")]
    CapabilityProbeUnsupportedTransport(String),
    #[error("the Lead cannot apply a Supervisor intervention")]
    SupervisorLeadMayNotApply,
    #[error("the Owner must decide this Supervisor intervention")]
    SupervisorOwnerDecisionRequired,
    #[error("this Supervisor action requires an explicit Owner decision")]
    SupervisorActionRequiresOwner,
    #[error("a supervision policy is required")]
    SupervisionPolicyRequired,
    #[error("a lead route is required")]
    LeadRouteRequired,
    #[error("agent role revision is stale")]
    RevisionStale,
}

impl AgentRoleError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownRole(_) => "AGENT_ROLE_UNKNOWN",
            Self::Invalid(_) => "AGENT_ROLE_INVALID",
            Self::CapabilityUnsupported(_) => "AGENT_MODEL_CAPABILITY_UNSUPPORTED",
            Self::CapabilityUnverified(_) => "ROLE_CAPABILITY_UNVERIFIED",
            Self::CapabilityUnknown(_) => "AGENT_MODEL_CAPABILITY_UNKNOWN",
            Self::ProviderNotConfigured(_) => "AGENT_PROVIDER_NOT_CONFIGURED",
            Self::ProviderDisabled(_) => "AGENT_PROVIDER_DISABLED",
            Self::FallbackNotPermitted => "AGENT_FALLBACK_NOT_PERMITTED",
            Self::FallbackInvalid(_) => "AGENT_FALLBACK_INVALID",
            Self::SupervisorRouteNotExecutable => "AGENT_SUPERVISOR_ROUTE_NOT_EXECUTABLE",
            Self::CapabilityProbeUnavailable(_) => "AGENT_CAPABILITY_PROBE_UNAVAILABLE",
            Self::CapabilityProbeInFlight => "AGENT_CAPABILITY_PROBE_IN_FLIGHT",
            Self::CapabilityProbeCredentialRequired => "AGENT_CAPABILITY_PROBE_CREDENTIAL_REQUIRED",
            Self::CapabilityProbeUnsupportedTransport(_) => {
                "AGENT_CAPABILITY_PROBE_UNSUPPORTED_TRANSPORT"
            }
            Self::SupervisorLeadMayNotApply => "AGENT_SUPERVISOR_LEAD_CANNOT_APPLY",
            Self::SupervisorOwnerDecisionRequired => "AGENT_SUPERVISOR_OWNER_DECISION_REQUIRED",
            Self::SupervisorActionRequiresOwner => "AGENT_SUPERVISOR_ACTION_REQUIRES_OWNER",
            Self::SupervisionPolicyRequired => "SUPERVISION_POLICY_REQUIRED",
            Self::LeadRouteRequired => "LEAD_ROUTE_REQUIRED",
            Self::RevisionStale => "AGENT_ROLE_REVISION_STALE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentRoleClass {
    Coordination,
    Assessment,
    Planning,
    Specification,
    Discovery,
    Implementation,
    Repair,
    Review,
    Supervision,
}

impl AgentRoleClass {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "COORDINATION" => Some(Self::Coordination),
            "ASSESSMENT" => Some(Self::Assessment),
            "PLANNING" => Some(Self::Planning),
            "SPECIFICATION" => Some(Self::Specification),
            "DISCOVERY" => Some(Self::Discovery),
            "IMPLEMENTATION" => Some(Self::Implementation),
            "REPAIR" => Some(Self::Repair),
            "REVIEW" => Some(Self::Review),
            "SUPERVISION" => Some(Self::Supervision),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Coordination => "COORDINATION",
            Self::Assessment => "ASSESSMENT",
            Self::Planning => "PLANNING",
            Self::Specification => "SPECIFICATION",
            Self::Discovery => "DISCOVERY",
            Self::Implementation => "IMPLEMENTATION",
            Self::Repair => "REPAIR",
            Self::Review => "REVIEW",
            Self::Supervision => "SUPERVISION",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolPack {
    None,
    Intake,
    Planning,
    Spec,
    Discovery,
    Implementation,
    Review,
    Supervision,
}

impl ToolPack {
    pub const ALL: [Self; 8] = [
        Self::None,
        Self::Intake,
        Self::Planning,
        Self::Spec,
        Self::Discovery,
        Self::Implementation,
        Self::Review,
        Self::Supervision,
    ];

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "NONE" => Some(Self::None),
            "INTAKE" => Some(Self::Intake),
            "PLANNING" => Some(Self::Planning),
            "SPEC" => Some(Self::Spec),
            "DISCOVERY" => Some(Self::Discovery),
            "IMPLEMENTATION" => Some(Self::Implementation),
            "REVIEW" => Some(Self::Review),
            "SUPERVISION" => Some(Self::Supervision),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Intake => "INTAKE",
            Self::Planning => "PLANNING",
            Self::Spec => "SPEC",
            Self::Discovery => "DISCOVERY",
            Self::Implementation => "IMPLEMENTATION",
            Self::Review => "REVIEW",
            Self::Supervision => "SUPERVISION",
        }
    }

    /// A non-empty tool pack requires provider-native tool calling. Empty
    /// packs are the only case where a model without tool calls can run.
    pub fn requires_tool_calls(self) -> bool {
        self != Self::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum AgentThinking {
    Default,
    Low,
    Medium,
    High,
}

impl AgentThinking {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "DEFAULT" | "default" => Some(Self::Default),
            "LOW" | "low" => Some(Self::Low),
            "MEDIUM" | "medium" => Some(Self::Medium),
            "HIGH" | "high" => Some(Self::High),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "DEFAULT",
            Self::Low => "LOW",
            Self::Medium => "MEDIUM",
            Self::High => "HIGH",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentFallbackPolicy {
    FailClosed,
    DeclaredRoute,
}

impl AgentFallbackPolicy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "FAIL_CLOSED" => Some(Self::FailClosed),
            "DECLARED_ROUTE" => Some(Self::DeclaredRoute),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FailClosed => "FAIL_CLOSED",
            Self::DeclaredRoute => "DECLARED_ROUTE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentFallbackMode {
    FailClosed,
    PerRoleDeclared,
}

impl AgentFallbackMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "FAIL_CLOSED" => Some(Self::FailClosed),
            "PER_ROLE_DECLARED" => Some(Self::PerRoleDeclared),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::FailClosed => "FAIL_CLOSED",
            Self::PerRoleDeclared => "PER_ROLE_DECLARED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentConfigSource {
    /// The exact value persisted by the initial data migration.
    SeededDefault,
    /// A default revision written later by the Owner.
    Default,
    Explicit,
}

impl AgentConfigSource {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "SEEDED_DEFAULT" => Some(Self::SeededDefault),
            "DEFAULT" => Some(Self::Default),
            "EXPLICIT" => Some(Self::Explicit),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SeededDefault => "SEEDED_DEFAULT",
            Self::Default => "DEFAULT",
            Self::Explicit => "EXPLICIT",
        }
    }

    pub fn is_default(self) -> bool {
        matches!(self, Self::SeededDefault | Self::Default)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisorInterventionMode {
    ProposalOnly,
    ProposalWithBoundedPause,
}

impl SupervisorInterventionMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "PROPOSAL_ONLY" => Some(Self::ProposalOnly),
            "PROPOSAL_WITH_BOUNDED_PAUSE" => Some(Self::ProposalWithBoundedPause),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProposalOnly => "PROPOSAL_ONLY",
            Self::ProposalWithBoundedPause => "PROPOSAL_WITH_BOUNDED_PAUSE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentConcurrencyLimitSource {
    Role,
    ImplementerPolicy,
    ReviewerPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentRoleBlockerCode {
    RoleDisabled,
    ProviderNotConfigured,
    ProviderDisabled,
    ProviderCredentialMissing,
    ModelNotAdvertised,
    ModelCapabilityUnknown,
    #[serde(rename = "ROLE_CAPABILITY_UNVERIFIED")]
    RoleCapabilityUnverified,
    RoleCapabilityFailed,
    StructuredOutputUnsupported,
    ToolCallsUnsupported,
    FallbackNotPermitted,
    FallbackUnavailable,
    AdapterUnsupported,
}

impl AgentRoleBlockerCode {
    /// Stable fail-closed code surfaced by the runtime. The enum variant name is
    /// an internal detail; this mapping is the contract.
    pub fn code(self) -> &'static str {
        match self {
            Self::RoleDisabled => "ROLE_ROUTE_DISABLED",
            Self::ProviderNotConfigured
            | Self::ProviderDisabled
            | Self::ProviderCredentialMissing => "ROLE_PROVIDER_UNAVAILABLE",
            Self::ModelNotAdvertised => "ROLE_MODEL_UNAVAILABLE",
            Self::ModelCapabilityUnknown => "ROLE_CAPABILITY_UNKNOWN",
            Self::RoleCapabilityUnverified => "ROLE_CAPABILITY_UNVERIFIED",
            Self::RoleCapabilityFailed => "ROLE_CAPABILITY_UNSUPPORTED",
            Self::StructuredOutputUnsupported => "ROLE_OUTPUT_SCHEMA_UNSUPPORTED",
            Self::ToolCallsUnsupported => "ROLE_TOOL_PACK_UNSUPPORTED",
            Self::FallbackNotPermitted => "ROLE_FALLBACK_DISABLED",
            Self::FallbackUnavailable => "ROLE_FALLBACK_INVALID",
            Self::AdapterUnsupported => "ROLE_ADAPTER_UNSUPPORTED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleBlocker {
    pub code: AgentRoleBlockerCode,
    pub field: String,
    pub message: String,
}

/// Provenance of one effective route value. `POLICY_CEILING` and
/// `MODEL_CAPABILITY` mean the visible configured value was capped by a
/// stricter Core-owned bound. `ROLE_DEFINITION` marks a code-owned value that
/// the Owner API cannot change (the tool pack).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentValueSource {
    Explicit,
    /// A default revision written later by the Owner.
    Default,
    /// The exact value persisted by the initial data migration.
    SeededDefault,
    PolicyCeiling,
    ModelCapability,
    RoleDefinition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleFieldSources {
    pub enabled: AgentValueSource,
    pub provider: AgentValueSource,
    pub model: AgentValueSource,
    pub base_url: AgentValueSource,
    pub thinking: AgentValueSource,
    pub max_input_tokens: AgentValueSource,
    pub max_output_tokens: AgentValueSource,
    pub timeout_seconds: AgentValueSource,
    pub max_retries: AgentValueSource,
    pub tool_pack: AgentValueSource,
    pub max_concurrency: AgentValueSource,
    pub fallback_policy: AgentValueSource,
    pub fallback: AgentValueSource,
}

impl AgentRoleFieldSources {
    pub fn uniform(source: AgentValueSource) -> Self {
        Self {
            enabled: source,
            provider: source,
            model: source,
            base_url: source,
            thinking: source,
            max_input_tokens: source,
            max_output_tokens: source,
            timeout_seconds: source,
            max_retries: source,
            tool_pack: AgentValueSource::RoleDefinition,
            max_concurrency: source,
            fallback_policy: source,
            fallback: source,
        }
    }
}

/// Writable role-route fields. Tool packs, authority, output schemas and role
/// capability flags are code-owned by the role definition and are deliberately
/// absent: an Owner PUT can change route/policy/enabled/default values, never
/// elevate a tool pack or authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleRouteInput {
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub thinking: AgentThinking,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
    pub timeout_seconds: u32,
    pub max_retries: u32,
    pub max_concurrency: u32,
    pub fallback_policy: AgentFallbackPolicy,
    pub fallback: Option<AgentFallbackRoute>,
}

impl AgentRoleRouteInput {
    /// Bind the code-owned tool pack from the role definition. There is no
    /// caller-controlled path to a tool pack.
    pub fn into_route(self, definition: &AgentRoleDefinition) -> AgentRoleRoute {
        AgentRoleRoute {
            enabled: self.enabled,
            provider: self.provider,
            model: self.model,
            base_url: self.base_url,
            thinking: self.thinking,
            max_input_tokens: self.max_input_tokens,
            max_output_tokens: self.max_output_tokens,
            timeout_seconds: self.timeout_seconds,
            max_retries: self.max_retries,
            tool_pack: definition.default_tool_pack,
            max_concurrency: self.max_concurrency,
            fallback_policy: self.fallback_policy,
            fallback: self.fallback,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleDefinition {
    pub role: String,
    pub display_name: String,
    pub role_class: AgentRoleClass,
    pub requires_structured_output: bool,
    pub requires_tool_calls: bool,
    pub writes_artifacts: bool,
    pub read_only: bool,
    pub is_reviewer: bool,
    pub is_supervisor: bool,
    pub allowed_tool_packs: Vec<ToolPack>,
    pub default_tool_pack: ToolPack,
    pub sort_order: u32,
}

impl AgentRoleDefinition {
    pub fn validate(&self) -> Result<(), AgentRoleError> {
        validate_slug("role", &self.role)?;
        validate_text(
            "displayName",
            &self.display_name,
            MAX_DISPLAY_NAME_CHARS,
            true,
        )?;
        if self.sort_order == 0 {
            return Err(AgentRoleError::Invalid("sortOrder must be positive".into()));
        }
        if self.read_only && self.writes_artifacts {
            return Err(AgentRoleError::Invalid(
                "a role cannot be both read-only and an artifact writer".into(),
            ));
        }
        if self.is_reviewer && !self.read_only {
            return Err(AgentRoleError::Invalid(
                "a reviewer role must be read-only".into(),
            ));
        }
        if self.is_supervisor && !self.read_only {
            return Err(AgentRoleError::Invalid(
                "the supervisor role must be read-only".into(),
            ));
        }
        if self.allowed_tool_packs.is_empty() {
            return Err(AgentRoleError::Invalid(
                "allowedToolPacks must not be empty".into(),
            ));
        }
        let mut seen = BTreeSet::new();
        for pack in &self.allowed_tool_packs {
            if !seen.insert(*pack) {
                return Err(AgentRoleError::Invalid(
                    "allowedToolPacks must not contain duplicates".into(),
                ));
            }
        }
        if !self.allowed_tool_packs.contains(&self.default_tool_pack) {
            return Err(AgentRoleError::Invalid(
                "defaultToolPack must be an allowed tool pack".into(),
            ));
        }
        if self.requires_tool_calls != self.default_tool_pack.requires_tool_calls() {
            return Err(AgentRoleError::Invalid(
                "requiresToolCalls must match the default tool pack".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentFallbackRoute {
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleRoute {
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub thinking: AgentThinking,
    pub max_input_tokens: u32,
    pub max_output_tokens: u32,
    pub timeout_seconds: u32,
    pub max_retries: u32,
    pub tool_pack: ToolPack,
    pub max_concurrency: u32,
    pub fallback_policy: AgentFallbackPolicy,
    pub fallback: Option<AgentFallbackRoute>,
}

impl AgentRoleRoute {
    /// Validate values that do not need Core-owned provider facts. Provider,
    /// model availability and model capabilities are validated separately
    /// against the stored inventory.
    pub fn validate_shape(&self, definition: &AgentRoleDefinition) -> Result<(), AgentRoleError> {
        definition.validate()?;
        if !definition.allowed_tool_packs.contains(&self.tool_pack) {
            return Err(AgentRoleError::Invalid(format!(
                "toolPack {} is not allowed for role {}",
                self.tool_pack.as_str(),
                definition.role
            )));
        }
        if definition.requires_tool_calls && !self.tool_pack.requires_tool_calls() {
            return Err(AgentRoleError::Invalid(
                "this role requires a tool pack that enables tool calls".into(),
            ));
        }
        if definition.writes_artifacts && self.tool_pack != ToolPack::Implementation {
            return Err(AgentRoleError::Invalid(
                "an artifact-writing role requires the IMPLEMENTATION tool pack".into(),
            ));
        }
        if definition.read_only && self.tool_pack == ToolPack::Implementation {
            return Err(AgentRoleError::Invalid(
                "a read-only role must not select the IMPLEMENTATION tool pack".into(),
            ));
        }
        if self.enabled {
            if self.provider.is_empty() || self.model.is_empty() {
                return Err(AgentRoleError::Invalid(
                    "an enabled route requires provider and model".into(),
                ));
            }
        } else if self.provider.is_empty() != self.model.is_empty() {
            return Err(AgentRoleError::Invalid(
                "provider and model must both be empty or both be set".into(),
            ));
        }
        validate_text_optional(
            "provider",
            &self.provider,
            MAX_PROVIDER_CHARS,
            self.provider.is_empty(),
        )?;
        if !self.model.is_empty() {
            crate::provider_catalog::validate_model(&self.model)
                .map_err(|message| AgentRoleError::Invalid(format!("model: {message}")))?;
        }
        validate_base_url(&self.base_url)?;
        validate_positive("maxInputTokens", self.max_input_tokens, MAX_INPUT_TOKENS)?;
        validate_positive("maxOutputTokens", self.max_output_tokens, MAX_OUTPUT_TOKENS)?;
        validate_positive("timeoutSeconds", self.timeout_seconds, MAX_TIMEOUT_SECS)?;
        validate_bounded("maxRetries", self.max_retries, MAX_RETRIES)?;
        validate_positive("maxConcurrency", self.max_concurrency, MAX_ROLE_CONCURRENCY)?;
        match (self.fallback_policy, &self.fallback) {
            (AgentFallbackPolicy::FailClosed, None) => {}
            (AgentFallbackPolicy::FailClosed, Some(_)) => {
                return Err(AgentRoleError::Invalid(
                    "FAIL_CLOSED must not declare a fallback route".into(),
                ));
            }
            (AgentFallbackPolicy::DeclaredRoute, None) => {
                return Err(AgentRoleError::Invalid(
                    "DECLARED_ROUTE requires an explicit fallback route".into(),
                ));
            }
            (AgentFallbackPolicy::DeclaredRoute, Some(fallback)) => {
                validate_text(
                    "fallback.provider",
                    &fallback.provider,
                    MAX_PROVIDER_CHARS,
                    true,
                )?;
                crate::provider_catalog::validate_model(&fallback.model).map_err(|message| {
                    AgentRoleError::FallbackInvalid(format!("fallback.model: {message}"))
                })?;
                if fallback.provider == self.provider
                    && fallback.model == self.model
                    && fallback.thinking == self.thinking
                {
                    return Err(AgentRoleError::FallbackInvalid(
                        "the fallback route must differ from the primary route".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentCapabilityProbeStatus {
    Passed,
    Partial,
    Failed,
}

impl AgentCapabilityProbeStatus {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "PASSED" => Some(Self::Passed),
            "PARTIAL" => Some(Self::Partial),
            "FAILED" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "PASSED",
            Self::Partial => "PARTIAL",
            Self::Failed => "FAILED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentCapabilityVerificationState {
    /// Declared only; no probe evidence exists.
    Unverified,
    /// A probe passed every required capability.
    Verified,
    /// A probe ran but at least one capability failed.
    Partial,
    /// The latest probe failed before either capability was verified.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentCapabilityProbeView {
    pub probe_id: String,
    pub provider: String,
    pub model: String,
    pub authorization_id: String,
    pub request_digest: String,
    pub status: AgentCapabilityProbeStatus,
    pub structured_output_passed: bool,
    pub tool_calls_passed: bool,
    pub calls: u32,
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cost_micros: u64,
    pub usage_known: bool,
    pub response_digest: String,
    pub detail: String,
    pub actor: String,
    pub applied: bool,
    pub started_at: String,
    pub completed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentModelCapabilities {
    pub provider: String,
    pub model: String,
    pub declared_supports_structured_output: bool,
    pub declared_supports_tool_calls: bool,
    pub declared_max_context_tokens: u32,
    pub declared_max_output_tokens: u32,
    pub declaration_source: String,
    pub verified_supports_structured_output: bool,
    pub verified_supports_tool_calls: bool,
    pub verified_at: String,
    pub verification_source: String,
    pub evidence_ref: String,
    pub verification_state: AgentCapabilityVerificationState,
    pub last_probe_id: Option<String>,
    pub last_probe_at: Option<String>,
    pub updated_at: String,
}

impl AgentModelCapabilities {
    pub fn verification_complete(&self) -> bool {
        !self.verified_at.trim().is_empty()
            && !self.verification_source.trim().is_empty()
            && !self.evidence_ref.trim().is_empty()
    }
}

/// Core-owned provider facts used to evaluate a role route. The DB layer loads
/// them from the existing provider settings and model-discovery cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProviderAvailability {
    pub provider: String,
    pub kind: String,
    pub base_url: String,
    pub enabled: bool,
    pub has_credential: bool,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisorInterventionAction {
    Continue,
    Retry,
    Replan,
    Escalate,
    Pause,
    Abort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisorInterventionActor {
    Owner,
    Core,
    Lead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisorInterventionApplication {
    /// The Owner must decide; nothing is applied automatically.
    OwnerDecisionRequired,
    /// Core may apply a bounded pause only; the Owner still decides any
    /// resume/replan/abort/escalation.
    CoreBoundedPause,
}

/// Deterministic boundary for applying a Supervisor proposal. The Supervisor
/// only diagnoses and proposes. The Lead never applies a proposal. Under
/// `PROPOSAL_ONLY`, only the Owner decides. Under
/// `PROPOSAL_WITH_BOUNDED_PAUSE`, Core may apply a bounded pause and nothing
/// else; every other action still needs the Owner.
pub fn authorize_supervisor_intervention(
    policy: &AgentSupervisorPolicy,
    actor: SupervisorInterventionActor,
    action: SupervisorInterventionAction,
) -> Result<SupervisorInterventionApplication, AgentRoleError> {
    if actor == SupervisorInterventionActor::Lead {
        return Err(AgentRoleError::SupervisorLeadMayNotApply);
    }
    match (policy.intervention_mode, actor, action) {
        (_, SupervisorInterventionActor::Owner, _) => {
            Ok(SupervisorInterventionApplication::OwnerDecisionRequired)
        }
        (SupervisorInterventionMode::ProposalOnly, SupervisorInterventionActor::Core, _) => {
            Err(AgentRoleError::SupervisorOwnerDecisionRequired)
        }
        (
            SupervisorInterventionMode::ProposalWithBoundedPause,
            SupervisorInterventionActor::Core,
            SupervisorInterventionAction::Pause,
        ) => Ok(SupervisorInterventionApplication::CoreBoundedPause),
        _ => Err(AgentRoleError::SupervisorActionRequiresOwner),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRoleConfigView {
    pub role: String,
    pub definition: AgentRoleDefinition,
    pub configured_route: AgentRoleRoute,
    pub effective_route: AgentRoleRoute,
    pub default_route: AgentRoleRoute,
    pub source: AgentConfigSource,
    pub is_default: bool,
    pub revision: u32,
    pub current_updated_at: String,
    pub default_revision: u32,
    pub default_updated_at: String,
    pub capabilities: Option<AgentModelCapabilities>,
    pub field_sources: AgentRoleFieldSources,
    pub executable: bool,
    pub blockers: Vec<AgentRoleBlocker>,
    pub effective_max_concurrency: u32,
    pub concurrency_limit_source: AgentConcurrencyLimitSource,
    #[serde(default)]
    #[ts(optional = nullable, type = "Array<ReviewerRouteOverride> | null")]
    pub reviewer_specialization_overrides: Vec<ReviewerRouteOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRuntimePolicy {
    pub max_implementer_concurrency: u32,
    pub max_reviewer_concurrency: u32,
    pub default_timeout_seconds: u32,
    pub default_max_retries: u32,
    pub handoff_ttl_seconds: u32,
    pub no_progress_threshold_percent: u32,
    pub fallback_mode: AgentFallbackMode,
}

impl AgentRuntimePolicy {
    pub fn validate(&self) -> Result<(), AgentRoleError> {
        validate_positive(
            "maxImplementerConcurrency",
            self.max_implementer_concurrency,
            MAX_POLICY_CONCURRENCY,
        )?;
        validate_positive(
            "maxReviewerConcurrency",
            self.max_reviewer_concurrency,
            MAX_POLICY_CONCURRENCY,
        )?;
        validate_positive(
            "defaultTimeoutSeconds",
            self.default_timeout_seconds,
            MAX_TIMEOUT_SECS,
        )?;
        validate_bounded("defaultMaxRetries", self.default_max_retries, MAX_RETRIES)?;
        validate_positive(
            "handoffTtlSeconds",
            self.handoff_ttl_seconds,
            MAX_HANDOFF_TTL_SECS,
        )?;
        if !(1..=100).contains(&self.no_progress_threshold_percent) {
            return Err(AgentRoleError::Invalid(
                "noProgressThresholdPercent must be between 1 and 100".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSupervisorTriggers {
    pub stage_transition: bool,
    pub failed_attempts_threshold: Option<u32>,
    pub repair_threshold: Option<u32>,
    pub no_progress_percent: Option<u32>,
    /// Minimum runtime stagnant checkpoints that also trigger diagnosis. The
    /// value must be at or above the deterministic runtime floor.
    pub no_progress_diagnose_after_checkpoints: u32,
    pub reviewer_blocked: bool,
    pub risk_change: bool,
    /// `0` disables the telemetry warning trigger.
    pub budget_warning_percent: u32,
    pub spec_ambiguity: bool,
    /// `None` disables the repeated-provider-failure trigger.
    pub provider_failure_threshold: Option<u32>,
    pub owner_message: bool,
}

impl AgentSupervisorTriggers {
    pub fn any_active(&self) -> bool {
        self.stage_transition
            || self.reviewer_blocked
            || self.risk_change
            || self.spec_ambiguity
            || self.owner_message
            || self.failed_attempts_threshold.is_some()
            || self.repair_threshold.is_some()
            || self.no_progress_percent.is_some()
            || self.budget_warning_percent > 0
            || self.provider_failure_threshold.is_some()
    }

    pub fn validate(&self) -> Result<(), AgentRoleError> {
        for (field, value) in [
            (
                "triggers.failedAttemptsThreshold",
                self.failed_attempts_threshold,
            ),
            ("triggers.repairThreshold", self.repair_threshold),
            ("triggers.noProgressPercent", self.no_progress_percent),
            (
                "triggers.providerFailureThreshold",
                self.provider_failure_threshold,
            ),
        ] {
            if let Some(value) = value
                && !(1..=MAX_TRIGGER_THRESHOLD).contains(&value)
            {
                return Err(AgentRoleError::Invalid(format!(
                    "{field} must be between 1 and {MAX_TRIGGER_THRESHOLD}"
                )));
            }
        }
        if !(1..=MAX_TRIGGER_THRESHOLD).contains(&self.no_progress_diagnose_after_checkpoints) {
            return Err(AgentRoleError::Invalid(format!(
                "triggers.noProgressDiagnoseAfterCheckpoints must be between 1 and {MAX_TRIGGER_THRESHOLD}"
            )));
        }
        if self.budget_warning_percent > 100 {
            return Err(AgentRoleError::Invalid(
                "triggers.budgetWarningPercent must be between 0 and 100".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSupervisorPolicy {
    pub triggers: AgentSupervisorTriggers,
    pub max_interventions_per_campaign: u32,
    pub intervention_mode: SupervisorInterventionMode,
    pub cooldown_seconds: u32,
    pub escalate_to_owner: bool,
}

impl AgentSupervisorPolicy {
    pub fn validate(&self) -> Result<(), AgentRoleError> {
        self.triggers.validate()?;
        validate_bounded(
            "maxInterventionsPerCampaign",
            self.max_interventions_per_campaign,
            MAX_INTERVENTIONS_PER_CAMPAIGN,
        )?;
        validate_bounded("cooldownSeconds", self.cooldown_seconds, MAX_COOLDOWN_SECS)?;
        if !self.triggers.any_active() {
            return Err(AgentRoleError::Invalid(
                "the supervisor policy requires at least one trigger".into(),
            ));
        }
        if self.max_interventions_per_campaign == 0 {
            return Err(AgentRoleError::Invalid(
                "the supervisor policy requires a positive intervention bound".into(),
            ));
        }
        if self.intervention_mode == SupervisorInterventionMode::ProposalWithBoundedPause
            && self.cooldown_seconds == 0
        {
            return Err(AgentRoleError::Invalid(
                "a bounded pause requires a positive cooldown".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRuntimePolicyView {
    pub effective_policy: AgentRuntimePolicy,
    pub default_policy: AgentRuntimePolicy,
    pub source: AgentConfigSource,
    pub is_default: bool,
    pub revision: u32,
    pub current_updated_at: String,
    pub default_revision: u32,
    pub default_updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentSupervisorPolicyView {
    pub effective_policy: AgentSupervisorPolicy,
    pub default_policy: AgentSupervisorPolicy,
    pub source: AgentConfigSource,
    pub is_default: bool,
    pub revision: u32,
    pub current_updated_at: String,
    pub default_revision: u32,
    pub default_updated_at: String,
    pub route: AgentRoleConfigView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentConfigAuditEntry {
    pub audit_id: String,
    pub subject: String,
    pub role: Option<String>,
    pub policy: Option<String>,
    pub action: String,
    pub actor: String,
    pub detail: String,
    pub created_at: String,
}

fn adapter_supports_role(adapter: crate::provider_adapter::ProviderAdapter, role: &str) -> bool {
    match role {
        "implementer" | "repairer" => adapter.supports_provider_session(),
        "reviewer" => adapter.review_transport().is_some(),
        _ => adapter.supports_chat_completions(),
    }
}

fn adapter_issue(
    definition: &AgentRoleDefinition,
    provider: &AgentProviderAvailability,
) -> Option<String> {
    match crate::provider_adapter::ProviderAdapter::from_adapter_id(&provider.kind) {
        None => Some(format!(
            "provider {} has unknown adapter {}",
            provider.provider, provider.kind
        )),
        Some(adapter) if !adapter_supports_role(adapter, definition.role.as_str()) => {
            Some(format!(
                "provider {} adapter {} does not support role {}",
                provider.provider, provider.kind, definition.role
            ))
        }
        Some(_) => None,
    }
}

/// Validate one route against the Core-owned provider inventory. Writes use
/// this to fail closed; reads use [`evaluate_role_route`] to return every
/// blocker instead of silently substituting a route.
pub fn validate_role_route(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    providers: &[AgentProviderAvailability],
    capabilities: &[AgentModelCapabilities],
    fallback_mode: AgentFallbackMode,
) -> Result<(), AgentRoleError> {
    route.validate_shape(definition)?;
    if route.fallback_policy == AgentFallbackPolicy::DeclaredRoute {
        if fallback_mode != AgentFallbackMode::PerRoleDeclared {
            return Err(AgentRoleError::FallbackNotPermitted);
        }
        let fallback = route
            .fallback
            .as_ref()
            .ok_or_else(|| AgentRoleError::FallbackInvalid("fallback route is missing".into()))?;
        validate_fallback_route(definition, route, fallback, providers, capabilities)?;
    }
    if route.provider.is_empty() {
        return Ok(());
    }
    let provider = require_provider(providers, &route.provider)?;
    if route.enabled && !provider.enabled {
        return Err(AgentRoleError::ProviderDisabled(route.provider.clone()));
    }
    if let Some(message) = adapter_issue(definition, provider) {
        return Err(AgentRoleError::CapabilityUnsupported(message));
    }
    if !provider.models.iter().any(|model| model == &route.model) {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "{} route {}/{} model is not advertised by the provider connection",
            definition.role, route.provider, route.model
        )));
    }
    let model = capability(capabilities, &route.provider, &route.model).ok_or_else(|| {
        AgentRoleError::CapabilityUnknown(format!(
            "{} route {}/{} has no declared model capability",
            definition.role, route.provider, route.model
        ))
    })?;
    validate_capability(definition, route, model)?;
    Ok(())
}

fn validate_fallback_route(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    fallback: &AgentFallbackRoute,
    providers: &[AgentProviderAvailability],
    capabilities: &[AgentModelCapabilities],
) -> Result<(), AgentRoleError> {
    let provider = providers
        .iter()
        .find(|provider| provider.provider == fallback.provider)
        .ok_or_else(|| {
            AgentRoleError::FallbackInvalid(format!(
                "fallback provider {} is not configured",
                fallback.provider
            ))
        })?;
    if !provider.enabled {
        return Err(AgentRoleError::FallbackInvalid(format!(
            "fallback provider {} is disabled",
            fallback.provider
        )));
    }
    if !provider.models.iter().any(|model| model == &fallback.model) {
        return Err(AgentRoleError::FallbackInvalid(format!(
            "fallback model {}/{} is not advertised",
            fallback.provider, fallback.model
        )));
    }
    let model = capability(capabilities, &fallback.provider, &fallback.model).ok_or_else(|| {
        AgentRoleError::FallbackInvalid(format!(
            "fallback model {}/{} has no declared capability",
            fallback.provider, fallback.model
        ))
    })?;
    validate_capability(definition, route, model)
}

/// Evaluate a stored route against current provider facts. The result is
/// truthful even when a provider is later disabled or a credential removed:
/// the route stays configured and becomes non-executable with an explicit
/// blocker.
pub fn evaluate_role_route(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    providers: &[AgentProviderAvailability],
    capabilities: &[AgentModelCapabilities],
    fallback_mode: AgentFallbackMode,
) -> (bool, Vec<AgentRoleBlocker>) {
    let mut blockers = Vec::new();
    if !route.enabled {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::RoleDisabled,
            "enabled",
            "the role is disabled",
        );
    }
    if route.fallback_policy == AgentFallbackPolicy::DeclaredRoute {
        evaluate_fallback_route(
            definition,
            route,
            providers,
            capabilities,
            fallback_mode,
            &mut blockers,
        );
    }
    if route.provider.is_empty() {
        if route.enabled {
            push_blocker(
                &mut blockers,
                AgentRoleBlockerCode::ProviderNotConfigured,
                "provider",
                "no provider is configured for this role",
            );
        }
        return (false, blockers);
    }
    let Some(provider) = providers
        .iter()
        .find(|provider| provider.provider == route.provider)
    else {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::ProviderNotConfigured,
            "provider",
            &format!("provider {} is not configured", route.provider),
        );
        return (false, blockers);
    };
    if !provider.enabled {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::ProviderDisabled,
            "provider",
            &format!("provider {} is disabled", route.provider),
        );
    }
    if let Some(message) = adapter_issue(definition, provider) {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::AdapterUnsupported,
            "provider",
            &message,
        );
    }
    if !provider.has_credential {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::ProviderCredentialMissing,
            "provider",
            &format!("provider {} has no stored credential", route.provider),
        );
    }
    if !provider.models.iter().any(|model| model == &route.model) {
        push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::ModelNotAdvertised,
            "model",
            &format!(
                "model {}/{} is not advertised by the provider connection",
                route.provider, route.model
            ),
        );
    }
    match capability(capabilities, &route.provider, &route.model) {
        None => push_blocker(
            &mut blockers,
            AgentRoleBlockerCode::ModelCapabilityUnknown,
            "model",
            &format!(
                "model {}/{} has no declared capability",
                route.provider, route.model
            ),
        ),
        Some(model) => evaluate_capability(definition, route, model, &mut blockers),
    }
    (blockers.is_empty(), blockers)
}

fn evaluate_fallback_route(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    providers: &[AgentProviderAvailability],
    capabilities: &[AgentModelCapabilities],
    fallback_mode: AgentFallbackMode,
    blockers: &mut Vec<AgentRoleBlocker>,
) {
    if fallback_mode != AgentFallbackMode::PerRoleDeclared {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackNotPermitted,
            "fallbackPolicy",
            "the runtime policy forbids per-role fallback routes",
        );
    }
    let Some(fallback) = &route.fallback else {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            "the fallback route is missing",
        );
        return;
    };
    let Some(provider) = providers
        .iter()
        .find(|provider| provider.provider == fallback.provider)
    else {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            &format!("fallback provider {} is not configured", fallback.provider),
        );
        return;
    };
    if !provider.enabled || !provider.has_credential {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            &format!(
                "fallback provider {} is disabled or has no credential",
                fallback.provider
            ),
        );
    }
    if !provider.models.iter().any(|model| model == &fallback.model) {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            &format!(
                "fallback model {}/{} is not advertised",
                fallback.provider, fallback.model
            ),
        );
    }
    let Some(model) = capability(capabilities, &fallback.provider, &fallback.model) else {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            &format!(
                "fallback model {}/{} has no declared capability",
                fallback.provider, fallback.model
            ),
        );
        return;
    };
    if (definition.requires_structured_output || definition.requires_tool_calls)
        && !model.verification_complete()
    {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            "the fallback model capability is unverified",
        );
        return;
    }
    let mut capability_blockers = Vec::new();
    evaluate_capability(definition, route, model, &mut capability_blockers);
    if !capability_blockers.is_empty() {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            "the fallback model does not satisfy the role capability",
        );
    }
    let total = route
        .max_input_tokens
        .saturating_add(route.max_output_tokens);
    if route.max_input_tokens > model.declared_max_context_tokens
        || route.max_output_tokens > model.declared_max_output_tokens
        || total > model.declared_max_context_tokens
    {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::FallbackUnavailable,
            "fallback",
            "the configured token limits exceed the fallback model capability",
        );
    }
}

fn evaluate_capability(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    model: &AgentModelCapabilities,
    blockers: &mut Vec<AgentRoleBlocker>,
) {
    let requires_structured = definition.requires_structured_output;
    let requires_tools = definition.requires_tool_calls || route.tool_pack.requires_tool_calls();
    if model.verification_state == AgentCapabilityVerificationState::Failed {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::RoleCapabilityFailed,
            "model",
            &format!(
                "model {}/{} has a FAILED applied capability probe; role {} is not executable",
                model.provider, model.model, definition.role
            ),
        );
        return;
    }
    if (requires_structured || requires_tools) && !model.verification_complete() {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::RoleCapabilityUnverified,
            "model",
            &format!(
                "model {}/{} has declared but unverified capabilities required by role {}",
                model.provider, model.model, definition.role
            ),
        );
        return;
    }
    if requires_structured && !model.verified_supports_structured_output {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::StructuredOutputUnsupported,
            "model",
            &format!(
                "model {}/{} is not verified for structured output required by role {}",
                model.provider, model.model, definition.role
            ),
        );
    }
    if requires_tools && !model.verified_supports_tool_calls {
        push_blocker(
            blockers,
            AgentRoleBlockerCode::ToolCallsUnsupported,
            "model",
            &format!(
                "model {}/{} is not verified for tool calls required by {}",
                model.provider,
                model.model,
                route.tool_pack.as_str()
            ),
        );
    }
}

fn validate_capability(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    model: &AgentModelCapabilities,
) -> Result<(), AgentRoleError> {
    let requires_structured = definition.requires_structured_output;
    let requires_tools = definition.requires_tool_calls || route.tool_pack.requires_tool_calls();
    if model.verification_state == AgentCapabilityVerificationState::Failed {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "model {}/{} has a FAILED applied capability probe; role {} is not executable",
            model.provider, model.model, definition.role
        )));
    }
    if (requires_structured || requires_tools) && !model.verification_complete() {
        return Err(AgentRoleError::CapabilityUnverified(format!(
            "model {}/{} has declared but unverified capabilities required by role {}",
            model.provider, model.model, definition.role
        )));
    }
    if requires_structured && !model.verified_supports_structured_output {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "model {}/{} is not verified for structured output required by role {}",
            model.provider, model.model, definition.role
        )));
    }
    if requires_tools && !model.verified_supports_tool_calls {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "model {}/{} is not verified for tool calls required by {}",
            model.provider,
            model.model,
            route.tool_pack.as_str()
        )));
    }
    if route.max_input_tokens > model.declared_max_context_tokens {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "maxInputTokens {} exceeds declared model context {}",
            route.max_input_tokens, model.declared_max_context_tokens
        )));
    }
    if route.max_output_tokens > model.declared_max_output_tokens {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "maxOutputTokens {} exceeds declared model output {}",
            route.max_output_tokens, model.declared_max_output_tokens
        )));
    }
    let total = route
        .max_input_tokens
        .checked_add(route.max_output_tokens)
        .ok_or_else(|| {
            AgentRoleError::CapabilityUnsupported("input/output token sum overflow".into())
        })?;
    if total > model.declared_max_context_tokens {
        return Err(AgentRoleError::CapabilityUnsupported(format!(
            "maxInputTokens + maxOutputTokens ({total}) exceeds declared total model context {}",
            model.declared_max_context_tokens
        )));
    }
    Ok(())
}

fn require_provider<'a>(
    providers: &'a [AgentProviderAvailability],
    provider: &str,
) -> Result<&'a AgentProviderAvailability, AgentRoleError> {
    providers
        .iter()
        .find(|entry| entry.provider == provider)
        .ok_or_else(|| AgentRoleError::ProviderNotConfigured(provider.to_owned()))
}

fn capability<'a>(
    capabilities: &'a [AgentModelCapabilities],
    provider: &str,
    model: &str,
) -> Option<&'a AgentModelCapabilities> {
    capabilities
        .iter()
        .find(|entry| entry.provider == provider && entry.model == model)
}

fn push_blocker(
    blockers: &mut Vec<AgentRoleBlocker>,
    code: AgentRoleBlockerCode,
    field: &str,
    message: &str,
) {
    blockers.push(AgentRoleBlocker {
        code,
        field: field.to_owned(),
        message: message.to_owned(),
    });
}

/// Effective concurrency is the role bound capped by the global policy class
/// bound. Both values are returned to Office, so the lower value is never a
/// hidden default.
pub fn effective_concurrency(
    definition: &AgentRoleDefinition,
    route: &AgentRoleRoute,
    runtime: &AgentRuntimePolicy,
) -> (u32, AgentConcurrencyLimitSource) {
    if definition.is_reviewer {
        (
            route.max_concurrency.min(runtime.max_reviewer_concurrency),
            AgentConcurrencyLimitSource::ReviewerPolicy,
        )
    } else if matches!(
        definition.role_class,
        AgentRoleClass::Implementation | AgentRoleClass::Repair
    ) {
        (
            route
                .max_concurrency
                .min(runtime.max_implementer_concurrency),
            AgentConcurrencyLimitSource::ImplementerPolicy,
        )
    } else {
        (route.max_concurrency, AgentConcurrencyLimitSource::Role)
    }
}

/// Resolve the route a runtime call must use and identify the provenance of
/// every field. `configured` is the exact stored revision value; `effective`
/// applies the stricter of the configured value, the global policy ceiling and
/// the declared model limits. No derived value is hidden: each field carries
/// `EXPLICIT`/`DEFAULT` or the stricter Core-owned source.
pub fn resolve_effective_route(
    definition: &AgentRoleDefinition,
    configured: &AgentRoleRoute,
    source: AgentConfigSource,
    model: Option<&AgentModelCapabilities>,
    runtime: &AgentRuntimePolicy,
) -> (
    AgentRoleRoute,
    AgentRoleFieldSources,
    u32,
    AgentConcurrencyLimitSource,
) {
    let base = match source {
        AgentConfigSource::Explicit => AgentValueSource::Explicit,
        AgentConfigSource::Default => AgentValueSource::Default,
        AgentConfigSource::SeededDefault => AgentValueSource::SeededDefault,
    };
    let mut effective = configured.clone();
    let mut sources = AgentRoleFieldSources::uniform(base);
    effective.tool_pack = definition.default_tool_pack;
    if let Some(model) = model {
        if effective.max_output_tokens > model.declared_max_output_tokens {
            effective.max_output_tokens = model.declared_max_output_tokens;
            sources.max_output_tokens = AgentValueSource::ModelCapability;
        }
        if model.declared_max_context_tokens > 1
            && effective.max_output_tokens >= model.declared_max_context_tokens
        {
            effective.max_output_tokens = model.declared_max_context_tokens - 1;
            sources.max_output_tokens = AgentValueSource::ModelCapability;
        }
        let available_input = model
            .declared_max_context_tokens
            .saturating_sub(effective.max_output_tokens)
            .max(1);
        if effective.max_input_tokens > available_input {
            effective.max_input_tokens = available_input;
            sources.max_input_tokens = AgentValueSource::ModelCapability;
        }
    }
    let (effective_max_concurrency, concurrency_limit_source) =
        effective_concurrency(definition, configured, runtime);
    if effective_max_concurrency < effective.max_concurrency {
        effective.max_concurrency = effective_max_concurrency;
        sources.max_concurrency = AgentValueSource::PolicyCeiling;
    }
    (
        effective,
        sources,
        effective_max_concurrency,
        concurrency_limit_source,
    )
}

fn validate_slug(field: &str, value: &str) -> Result<(), AgentRoleError> {
    if value.is_empty()
        || value.len() > MAX_ROLE_SLUG_CHARS
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        || value.as_bytes()[0].is_ascii_digit()
    {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must be a lowercase snake_case identifier"
        )));
    }
    Ok(())
}

fn validate_text(
    field: &str,
    value: &str,
    max_chars: usize,
    required: bool,
) -> Result<(), AgentRoleError> {
    if required && value.trim().is_empty() {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must not be empty"
        )));
    }
    if value.chars().count() > max_chars {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    if value.trim() != value {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must not have surrounding whitespace"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(())
}

fn validate_text_optional(
    field: &str,
    value: &str,
    max_chars: usize,
    empty: bool,
) -> Result<(), AgentRoleError> {
    if empty {
        if value.is_empty() {
            return Ok(());
        }
        return Err(AgentRoleError::Invalid(format!("{field} must be empty")));
    }
    validate_text(field, value, max_chars, true)?;
    if value.chars().any(char::is_whitespace) {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must not contain whitespace"
        )));
    }
    Ok(())
}

fn validate_base_url(value: &str) -> Result<(), AgentRoleError> {
    validate_text("baseUrl", value, MAX_BASE_URL_CHARS, false)?;
    if value.is_empty() {
        return Ok(());
    }
    let url = reqwest::Url::parse(value)
        .map_err(|_| AgentRoleError::Invalid("baseUrl must be a valid URL".into()))?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err(AgentRoleError::Invalid(
            "baseUrl must use http or https".into(),
        ));
    }
    if url.scheme() == "http" && !is_loopback_host(url.host_str().unwrap_or_default()) {
        return Err(AgentRoleError::Invalid(
            "baseUrl must use https unless it targets loopback".into(),
        ));
    }
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AgentRoleError::Invalid(
            "baseUrl must not carry credentials, a query or a fragment".into(),
        ));
    }
    Ok(())
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

fn validate_positive(field: &str, value: u32, maximum: u32) -> Result<(), AgentRoleError> {
    if value == 0 || value > maximum {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must be between 1 and {maximum}"
        )));
    }
    Ok(())
}

fn validate_bounded(field: &str, value: u32, maximum: u32) -> Result<(), AgentRoleError> {
    if value > maximum {
        return Err(AgentRoleError::Invalid(format!(
            "{field} must be between 0 and {maximum}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(role: &str) -> AgentRoleDefinition {
        AgentRoleDefinition {
            role: role.into(),
            display_name: "Role".into(),
            role_class: AgentRoleClass::Review,
            requires_structured_output: true,
            requires_tool_calls: true,
            writes_artifacts: false,
            read_only: true,
            is_reviewer: true,
            is_supervisor: false,
            allowed_tool_packs: vec![ToolPack::Review],
            default_tool_pack: ToolPack::Review,
            sort_order: 1,
        }
    }

    fn route() -> AgentRoleRoute {
        AgentRoleRoute {
            enabled: true,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            base_url: String::new(),
            thinking: AgentThinking::Medium,
            max_input_tokens: 90_000,
            max_output_tokens: 32_768,
            timeout_seconds: 300,
            max_retries: 2,
            tool_pack: ToolPack::Review,
            max_concurrency: 2,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        }
    }

    fn provider() -> AgentProviderAvailability {
        AgentProviderAvailability {
            provider: "opencode-go".into(),
            kind: "openai-chat-completions".into(),
            base_url: "https://opencode.ai/inference/go/openai/v1".into(),
            enabled: true,
            has_credential: true,
            models: vec!["deepseek-v4.1-flash".into()],
        }
    }

    fn capability() -> AgentModelCapabilities {
        AgentModelCapabilities {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            declared_supports_structured_output: true,
            declared_supports_tool_calls: true,
            declared_max_context_tokens: 128_000,
            declared_max_output_tokens: 32_768,
            declaration_source: "TESTED_ROUTE_REGISTRY".into(),
            verified_supports_structured_output: true,
            verified_supports_tool_calls: true,
            verified_at: "2026-11-25T00:00:00Z".into(),
            verification_source: "CORE_CAPABILITY_PROBE".into(),
            evidence_ref: "capability-probe:test".into(),
            verification_state: AgentCapabilityVerificationState::Verified,
            last_probe_id: Some("test".into()),
            last_probe_at: Some("2026-11-25T00:00:00Z".into()),
            updated_at: "2026-11-25T00:00:00Z".into(),
        }
    }

    #[test]
    fn seeded_roles_are_stable_slugs() {
        assert_eq!(SEEDED_ROLES.len(), 10);
        for role in SEEDED_ROLES {
            validate_slug("role", role).unwrap();
        }
        assert!(SEEDED_ROLES.contains(&"operation_manager"));
        assert!(SEEDED_ROLES.contains(&"reviewer"));
        assert_eq!(MANDATORY_ROLES, ["lead", "operation_manager"]);
        for legacy in [
            "semantic_reviewer",
            "reviewer_functional",
            "reviewer_architecture",
            "reviewer_code_quality",
            "reviewer_security",
            "reviewer_testing",
            "reviewer_operability",
            "supervisor",
        ] {
            assert!(!SEEDED_ROLES.contains(&legacy), "{legacy}");
        }
    }

    #[test]
    fn role_definition_rejects_contradictory_capabilities() {
        let mut role = definition("reviewer");
        role.validate().unwrap();
        role.writes_artifacts = true;
        assert!(role.validate().is_err());

        let mut role = definition("implementer");
        role.role_class = AgentRoleClass::Implementation;
        role.requires_structured_output = false;
        role.requires_tool_calls = true;
        role.writes_artifacts = true;
        role.read_only = false;
        role.is_reviewer = false;
        role.allowed_tool_packs = vec![ToolPack::Implementation];
        role.default_tool_pack = ToolPack::Implementation;
        role.validate().unwrap();
        role.default_tool_pack = ToolPack::Review;
        assert!(role.validate().is_err());
    }

    #[test]
    fn route_shape_rejects_unknown_or_zero_values() {
        let role = definition("reviewer");
        let mut value = route();
        value.validate_shape(&role).unwrap();
        value.max_output_tokens = 0;
        assert!(value.validate_shape(&role).is_err());

        let mut value = route();
        value.timeout_seconds = MAX_TIMEOUT_SECS + 1;
        assert!(value.validate_shape(&role).is_err());

        let mut value = route();
        value.tool_pack = ToolPack::Implementation;
        assert!(value.validate_shape(&role).is_err());

        let mut value = route();
        value.base_url = "https://example.test/v1?token=secret".into();
        assert!(value.validate_shape(&role).is_err());
    }

    #[test]
    fn fallback_requires_an_explicit_distinct_route() {
        let role = definition("reviewer");
        let mut value = route();
        value.fallback_policy = AgentFallbackPolicy::DeclaredRoute;
        assert!(value.validate_shape(&role).is_err());
        value.fallback = Some(AgentFallbackRoute {
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::Medium,
        });
        value.validate_shape(&role).unwrap();
        value.fallback = Some(AgentFallbackRoute {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            thinking: AgentThinking::Medium,
        });
        assert!(value.validate_shape(&role).is_err());
    }

    #[test]
    fn capability_validation_fails_closed() {
        let role = definition("planner");
        let value = route();
        let mut model = capability();
        model.verified_supports_structured_output = false;
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[model],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnsupported(_))
        ));

        let mut value = route();
        value.tool_pack = ToolPack::Review;
        let mut model = capability();
        model.verified_supports_tool_calls = false;
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[model],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnsupported(_))
        ));

        let mut value = route();
        value.max_output_tokens = 40_000;
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[capability()],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnsupported(_))
        ));
    }

    #[test]
    fn evaluation_reports_blockers_without_substitution() {
        let role = definition("reviewer");
        let mut value = route();
        value.enabled = false;
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[provider()],
            &[capability()],
            AgentFallbackMode::FailClosed,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::RoleDisabled)
        );

        let value = route();
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[],
            &[capability()],
            AgentFallbackMode::FailClosed,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::ProviderNotConfigured)
        );
    }

    #[test]
    fn fallback_policy_is_checked_against_the_global_mode() {
        let role = definition("reviewer");
        let mut value = route();
        value.fallback_policy = AgentFallbackPolicy::DeclaredRoute;
        value.fallback = Some(AgentFallbackRoute {
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::Medium,
        });
        let mut codex = provider();
        codex.provider = "codex".into();
        codex.kind = "codex".into();
        codex.models = vec!["gpt-6-luna".into()];
        let mut codex_model = capability();
        codex_model.provider = "codex".into();
        codex_model.model = "gpt-6-luna".into();
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider(), codex.clone()],
                &[capability(), codex_model.clone()],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::FallbackNotPermitted)
        ));
        validate_role_route(
            &role,
            &value,
            &[provider(), codex],
            &[capability(), codex_model],
            AgentFallbackMode::PerRoleDeclared,
        )
        .unwrap();
    }

    #[test]
    fn policy_bounds_are_explicit() {
        let policy = AgentRuntimePolicy {
            max_implementer_concurrency: 1,
            max_reviewer_concurrency: 4,
            default_timeout_seconds: 300,
            default_max_retries: 2,
            handoff_ttl_seconds: 900,
            no_progress_threshold_percent: 70,
            fallback_mode: AgentFallbackMode::FailClosed,
        };
        policy.validate().unwrap();
        let mut invalid = policy.clone();
        invalid.no_progress_threshold_percent = 0;
        assert!(invalid.validate().is_err());
        let mut invalid = policy;
        invalid.max_reviewer_concurrency = MAX_POLICY_CONCURRENCY + 1;
        assert!(invalid.validate().is_err());

        let mut supervisor = AgentSupervisorPolicy {
            triggers: AgentSupervisorTriggers {
                stage_transition: true,
                failed_attempts_threshold: Some(3),
                repair_threshold: Some(2),
                no_progress_percent: Some(80),
                no_progress_diagnose_after_checkpoints: 2,
                reviewer_blocked: true,
                risk_change: true,
                budget_warning_percent: 80,
                spec_ambiguity: true,
                provider_failure_threshold: Some(3),
                owner_message: true,
            },
            max_interventions_per_campaign: 3,
            intervention_mode: SupervisorInterventionMode::ProposalWithBoundedPause,
            cooldown_seconds: 300,
            escalate_to_owner: true,
        };
        supervisor.validate().unwrap();
        supervisor.cooldown_seconds = 0;
        assert!(supervisor.validate().is_err());
        supervisor.intervention_mode = SupervisorInterventionMode::ProposalOnly;
        supervisor.validate().unwrap();
        supervisor.triggers = AgentSupervisorTriggers {
            stage_transition: false,
            failed_attempts_threshold: None,
            repair_threshold: None,
            no_progress_percent: None,
            no_progress_diagnose_after_checkpoints: 2,
            reviewer_blocked: false,
            risk_change: false,
            budget_warning_percent: 0,
            spec_ambiguity: false,
            provider_failure_threshold: None,
            owner_message: false,
        };
        assert!(supervisor.validate().is_err());
        supervisor.max_interventions_per_campaign = 0;
        supervisor.triggers.stage_transition = true;
        assert!(supervisor.validate().is_err());
    }

    #[test]
    fn effective_concurrency_uses_the_visible_global_bound() {
        let mut role = definition("reviewer");
        role.is_reviewer = true;
        let mut value = route();
        value.max_concurrency = 8;
        let runtime = AgentRuntimePolicy {
            max_implementer_concurrency: 2,
            max_reviewer_concurrency: 3,
            default_timeout_seconds: 300,
            default_max_retries: 2,
            handoff_ttl_seconds: 900,
            no_progress_threshold_percent: 70,
            fallback_mode: AgentFallbackMode::FailClosed,
        };
        assert_eq!(
            effective_concurrency(&role, &value, &runtime),
            (3, AgentConcurrencyLimitSource::ReviewerPolicy)
        );
        role.is_reviewer = false;
        role.role_class = AgentRoleClass::Implementation;
        role.read_only = false;
        role.writes_artifacts = true;
        role.allowed_tool_packs = vec![ToolPack::Implementation];
        role.default_tool_pack = ToolPack::Implementation;
        value.tool_pack = ToolPack::Implementation;
        assert_eq!(
            effective_concurrency(&role, &value, &runtime),
            (2, AgentConcurrencyLimitSource::ImplementerPolicy)
        );
    }

    #[test]
    fn dto_serializes_effective_and_default_values() {
        let role = definition("reviewer");
        let route = route();
        let view = AgentRoleConfigView {
            role: role.role.clone(),
            definition: role.clone(),
            configured_route: route.clone(),
            effective_route: route.clone(),
            default_route: route,
            source: AgentConfigSource::Explicit,
            is_default: false,
            revision: 2,
            current_updated_at: "2026-11-25T00:00:00Z".into(),
            default_revision: 1,
            default_updated_at: "2026-11-25T00:00:00Z".into(),
            capabilities: Some(capability()),
            field_sources: AgentRoleFieldSources::uniform(AgentValueSource::Explicit),
            executable: true,
            blockers: Vec::new(),
            effective_max_concurrency: 2,
            concurrency_limit_source: AgentConcurrencyLimitSource::ReviewerPolicy,
            reviewer_specialization_overrides: Vec::new(),
        };
        let value = serde_json::to_value(view).unwrap();
        assert_eq!(value["source"], "EXPLICIT");
        assert_eq!(value["isDefault"], false);
        assert_eq!(value["defaultRevision"], 1);
        assert!(value["defaultRoute"]["provider"].is_string());
        assert_eq!(value["fieldSources"]["toolPack"], "ROLE_DEFINITION");
        assert!(value["effectiveRoute"]["fallbackPolicy"].is_string());
    }

    #[test]
    fn failed_applied_state_rejects_stale_verified_flags() {
        let role = definition("planner");
        let value = route();
        let mut model = capability();
        model.verified_supports_structured_output = true;
        model.verified_supports_tool_calls = true;
        model.verification_state = AgentCapabilityVerificationState::Failed;
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[model.clone()],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnsupported(_))
        ));
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[provider()],
            &[model],
            AgentFallbackMode::FailClosed,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::RoleCapabilityFailed)
        );
    }

    #[test]
    fn unverified_declared_capability_is_rejected_and_reported() {
        let role = definition("planner");
        let value = route();
        let mut model = capability();
        model.verified_at.clear();
        model.verification_source.clear();
        model.evidence_ref.clear();
        assert!(!model.verification_complete());
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[model.clone()],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnverified(_))
        ));
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[provider()],
            &[model],
            AgentFallbackMode::FailClosed,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| { blocker.code == AgentRoleBlockerCode::RoleCapabilityUnverified })
        );
    }

    #[test]
    fn route_input_cannot_select_a_tool_pack() {
        let role = definition("reviewer");
        let input = AgentRoleRouteInput {
            enabled: true,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            base_url: String::new(),
            thinking: AgentThinking::Default,
            max_input_tokens: 90_000,
            max_output_tokens: 32_768,
            timeout_seconds: 300,
            max_retries: 2,
            max_concurrency: 1,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        };
        let route = input.into_route(&role);
        assert_eq!(route.tool_pack, role.default_tool_pack);
        assert_eq!(route.tool_pack, ToolPack::Review);
    }

    #[test]
    fn fallback_without_capability_or_with_excess_limits_is_unavailable() {
        let role = definition("reviewer");
        let mut value = route();
        value.fallback_policy = AgentFallbackPolicy::DeclaredRoute;
        value.fallback = Some(AgentFallbackRoute {
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::Medium,
        });
        let mut codex = provider();
        codex.provider = "codex".into();
        codex.kind = "codex".into();
        codex.models = vec!["gpt-6-luna".into()];
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[provider(), codex.clone()],
            &[capability()],
            AgentFallbackMode::PerRoleDeclared,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::FallbackUnavailable)
        );

        let mut codex_model = capability();
        codex_model.provider = "codex".into();
        codex_model.model = "gpt-6-luna".into();
        codex_model.declared_max_output_tokens = 16_000;
        value.max_output_tokens = 20_000;
        let (executable, blockers) = evaluate_role_route(
            &role,
            &value,
            &[provider(), codex],
            &[capability(), codex_model],
            AgentFallbackMode::PerRoleDeclared,
        );
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::FallbackUnavailable)
        );
    }

    #[test]
    fn fallback_mode_is_checked_before_the_primary_route_early_return() {
        let role = definition("reviewer");
        let mut value = route();
        value.enabled = false;
        value.provider.clear();
        value.model.clear();
        value.fallback_policy = AgentFallbackPolicy::DeclaredRoute;
        value.fallback = Some(AgentFallbackRoute {
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::Medium,
        });
        assert!(matches!(
            validate_role_route(&role, &value, &[], &[], AgentFallbackMode::FailClosed),
            Err(AgentRoleError::FallbackNotPermitted)
        ));
        let (executable, blockers) =
            evaluate_role_route(&role, &value, &[], &[], AgentFallbackMode::FailClosed);
        assert!(!executable);
        assert!(
            blockers
                .iter()
                .any(|blocker| blocker.code == AgentRoleBlockerCode::FallbackNotPermitted)
        );
    }

    #[test]
    fn context_limit_is_the_total_of_input_and_output() {
        let role = definition("planner");
        let mut value = route();
        value.max_input_tokens = 100_000;
        value.max_output_tokens = 32_768;
        let mut model = capability();
        model.declared_max_context_tokens = 128_000;
        assert!(matches!(
            validate_role_route(
                &role,
                &value,
                &[provider()],
                &[model],
                AgentFallbackMode::FailClosed
            ),
            Err(AgentRoleError::CapabilityUnsupported(_))
        ));
        value.max_input_tokens = 90_000;
        validate_role_route(
            &role,
            &value,
            &[provider()],
            &[capability()],
            AgentFallbackMode::FailClosed,
        )
        .unwrap();
    }

    #[test]
    fn effective_route_is_strictest_wins_and_field_attributed() {
        let mut role = definition("reviewer");
        role.is_reviewer = true;
        let mut configured = route();
        configured.max_concurrency = 8;
        configured.max_output_tokens = 40_000;
        let mut model = capability();
        model.declared_max_output_tokens = 20_000;
        let runtime = AgentRuntimePolicy {
            max_implementer_concurrency: 2,
            max_reviewer_concurrency: 3,
            default_timeout_seconds: 300,
            default_max_retries: 2,
            handoff_ttl_seconds: 900,
            no_progress_threshold_percent: 70,
            fallback_mode: AgentFallbackMode::FailClosed,
        };
        let (effective, sources, concurrency, limit_source) = resolve_effective_route(
            &role,
            &configured,
            AgentConfigSource::Explicit,
            Some(&model),
            &runtime,
        );
        assert_eq!(effective.max_concurrency, 3);
        assert_eq!(effective.max_output_tokens, 20_000);
        assert_eq!(sources.max_concurrency, AgentValueSource::PolicyCeiling);
        assert_eq!(sources.max_output_tokens, AgentValueSource::ModelCapability);
        assert_eq!(sources.provider, AgentValueSource::Explicit);
        assert_eq!(sources.tool_pack, AgentValueSource::RoleDefinition);
        assert_eq!(concurrency, 3);
        assert_eq!(limit_source, AgentConcurrencyLimitSource::ReviewerPolicy);
    }

    #[test]
    fn supervisor_proposal_only_never_lets_the_lead_apply() {
        let mut policy = AgentSupervisorPolicy {
            triggers: AgentSupervisorTriggers {
                stage_transition: true,
                failed_attempts_threshold: None,
                repair_threshold: None,
                no_progress_percent: None,
                no_progress_diagnose_after_checkpoints: 2,
                reviewer_blocked: false,
                risk_change: false,
                budget_warning_percent: 0,
                spec_ambiguity: false,
                provider_failure_threshold: None,
                owner_message: false,
            },
            max_interventions_per_campaign: 3,
            intervention_mode: SupervisorInterventionMode::ProposalOnly,
            cooldown_seconds: 0,
            escalate_to_owner: true,
        };
        assert_eq!(
            authorize_supervisor_intervention(
                &policy,
                SupervisorInterventionActor::Owner,
                SupervisorInterventionAction::Pause
            ),
            Ok(SupervisorInterventionApplication::OwnerDecisionRequired)
        );
        for action in [
            SupervisorInterventionAction::Continue,
            SupervisorInterventionAction::Retry,
            SupervisorInterventionAction::Replan,
            SupervisorInterventionAction::Escalate,
            SupervisorInterventionAction::Pause,
            SupervisorInterventionAction::Abort,
        ] {
            assert_eq!(
                authorize_supervisor_intervention(
                    &policy,
                    SupervisorInterventionActor::Lead,
                    action
                ),
                Err(AgentRoleError::SupervisorLeadMayNotApply)
            );
            assert_eq!(
                authorize_supervisor_intervention(
                    &policy,
                    SupervisorInterventionActor::Core,
                    action
                ),
                Err(AgentRoleError::SupervisorOwnerDecisionRequired)
            );
        }
        policy.intervention_mode = SupervisorInterventionMode::ProposalWithBoundedPause;
        assert_eq!(
            authorize_supervisor_intervention(
                &policy,
                SupervisorInterventionActor::Core,
                SupervisorInterventionAction::Pause
            ),
            Ok(SupervisorInterventionApplication::CoreBoundedPause)
        );
        assert_eq!(
            authorize_supervisor_intervention(
                &policy,
                SupervisorInterventionActor::Core,
                SupervisorInterventionAction::Replan
            ),
            Err(AgentRoleError::SupervisorActionRequiresOwner)
        );
    }

    #[test]
    fn reviewer_specializations_are_skills_of_the_single_reviewer_role() {
        use crate::planning::ReviewerRole;
        assert_eq!(ReviewerSpecialization::ALL.len(), 6);
        assert_eq!(
            ReviewerSpecialization::Functional.wire_value(),
            ReviewerRole::Functional.as_str()
        );
        assert_eq!(ReviewerSpecialization::Security.as_str(), "security");
        assert_eq!(
            ReviewerSpecialization::parse("code_quality"),
            Some(ReviewerSpecialization::CodeQuality)
        );
        assert_eq!(ReviewerSpecialization::parse("reviewer"), None);
        let mut base = route();
        base.provider = "opencode-go".into();
        base.model = "base-model".into();
        let inherited = resolve_reviewer_specialization_route(&base, None);
        assert_eq!(inherited.provider, "opencode-go");
        assert_eq!(inherited.model, "base-model");
        let override_route = ReviewerRouteOverride {
            specialization: ReviewerSpecialization::Security,
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::High,
            revision: 1,
            source: AgentConfigSource::Explicit,
            updated_at: "2026-12-23T00:00:00Z".into(),
        };
        let overridden = resolve_reviewer_specialization_route(&base, Some(&override_route));
        assert_eq!(overridden.provider, "codex");
        assert_eq!(overridden.model, "gpt-6-luna");
        assert_eq!(overridden.thinking, AgentThinking::High);
        assert_eq!(overridden.max_input_tokens, base.max_input_tokens);
    }
}

#[cfg(test)]
mod bindings {
    use super::*;
    use std::path::{Path, PathBuf};
    use ts_rs::{Config, TS};

    #[test]
    fn export_agent_role_bindings() {
        let (directory, temporary) = export_directory();
        write_bindings(&directory);
        if temporary {
            let _ = std::fs::remove_dir_all(&directory);
        }
    }

    fn export_directory() -> (PathBuf, bool) {
        match std::env::var_os("TS_RS_EXPORT_DIR") {
            Some(directory) => (PathBuf::from(directory), false),
            None => (
                std::env::temp_dir().join(format!(
                    "factory-agent-roles-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                )),
                true,
            ),
        }
    }

    fn write_bindings(directory: &Path) {
        let path = directory.join("agentRoles.ts");
        let cfg = Config::default();
        let mut output = String::from(
            "// @generated by the repository ts-rs codegen test from\n// native/src/agent_roles.rs. Do not edit.\n// Regenerate with scripts/ci/check-agent-roles-generated.sh.\n\n",
        );
        for declaration in [
            AgentRoleClass::decl(&cfg),
            ToolPack::decl(&cfg),
            AgentThinking::decl(&cfg),
            AgentFallbackPolicy::decl(&cfg),
            AgentFallbackMode::decl(&cfg),
            AgentConfigSource::decl(&cfg),
            SupervisorInterventionMode::decl(&cfg),
            AgentConcurrencyLimitSource::decl(&cfg),
            AgentRoleBlockerCode::decl(&cfg),
            AgentValueSource::decl(&cfg),
            AgentRoleBlocker::decl(&cfg),
            AgentRoleFieldSources::decl(&cfg),
            AgentRoleDefinition::decl(&cfg),
            AgentFallbackRoute::decl(&cfg),
            AgentRoleRoute::decl(&cfg),
            AgentRoleRouteInput::decl(&cfg),
            AgentCapabilityProbeStatus::decl(&cfg),
            AgentCapabilityVerificationState::decl(&cfg),
            AgentCapabilityProbeView::decl(&cfg),
            AgentModelCapabilities::decl(&cfg),
            ReviewerSpecialization::decl(&cfg),
            ReviewerRouteOverride::decl(&cfg),
            AgentRoleConfigView::decl(&cfg),
            AgentRuntimePolicy::decl(&cfg),
            AgentSupervisorTriggers::decl(&cfg),
            AgentSupervisorPolicy::decl(&cfg),
            SupervisorInterventionAction::decl(&cfg),
            SupervisorInterventionActor::decl(&cfg),
            SupervisorInterventionApplication::decl(&cfg),
            AgentRuntimePolicyView::decl(&cfg),
            AgentSupervisorPolicyView::decl(&cfg),
            AgentConfigAuditEntry::decl(&cfg),
        ] {
            output.push_str("export ");
            output.push_str(&declaration);
            output.push_str("\n\n");
        }
        let body = output
            .lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n");
        let normalized = format!("{}\n", body.trim_end());
        std::fs::create_dir_all(directory).expect("create bindings directory");
        std::fs::write(path, normalized).expect("write agent role bindings");
    }
}
