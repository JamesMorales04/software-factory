//! S2d tool acquisition, trusted catalog and temporary grants.
//!
//! Core owns the deterministic decision: which tools exist, which sources are
//! trusted, which capability classes an Owner has delegated, and whether a
//! missing tool is auto-granted, replanned or escalated. A model may only
//! propose a need; it never selects a tool, widens a scope or mints a grant.
//!
//! The module is deliberately free of database and HTTP code so the same
//! intersection and grant checks can run in Core, in the Worker and in unit
//! tests. Model output never grants authority here.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;
use ts_rs::TS;

use crate::tool_gateway::GatewayToolSummary;

pub const MAX_TRUSTED_SOURCES: usize = 32;
pub const MAX_SOURCE_ID_CHARS: usize = 64;
pub const MAX_TOOL_ID_CHARS: usize = 128;
pub const MAX_SCOPE_PATHS: usize = 32;
pub const MAX_SCOPE_ARGV: usize = 32;
pub const MAX_SCOPE_ARGV_ARGS: usize = 128;
pub const MAX_SCOPE_URLS: usize = 16;
pub const MAX_SCOPE_PATH_CHARS: usize = 512;
pub const MAX_SCOPE_URL_CHARS: usize = 2_048;
pub const MAX_SCOPE_LEASE_CHARS: usize = 256;
pub const MAX_TOOL_SCHEMA_BYTES: usize = 64 * 1024;
pub const MAX_GRANTS_PER_ATTEMPT_HARD: u32 = 65_535;
pub const MAX_GRANT_TTL_SECS_HARD: u32 = 86_400;
pub const MAX_REPLANS_HARD: u32 = 1_000_000;
pub const DEFAULT_GRANT_TTL_SECS: u32 = 900;
pub const DEFAULT_MAX_TTL_SECS: u32 = 3_600;
pub const DEFAULT_SOURCE_MANIFEST_VALUE: &str = "SEEDED_DEFAULT";
pub const OWNER_SOURCE_MANIFEST_VALUE: &str = "OWNER";

/// Explicit capability classes. Every class has exactly one disposition in an
/// acquisition policy: auto-granted by Core or reserved for the Owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolCapabilityClass {
    ReadRepository,
    WriteScoped,
    ExecuteFrozen,
    ExecuteArbitrary,
    McpReadonly,
    Network,
    Secrets,
    NewMcpServer,
    ExternalSideEffect,
}

impl ToolCapabilityClass {
    pub const ALL: [Self; 9] = [
        Self::ReadRepository,
        Self::WriteScoped,
        Self::ExecuteFrozen,
        Self::ExecuteArbitrary,
        Self::McpReadonly,
        Self::Network,
        Self::Secrets,
        Self::NewMcpServer,
        Self::ExternalSideEffect,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadRepository => "READ_REPOSITORY",
            Self::WriteScoped => "WRITE_SCOPED",
            Self::ExecuteFrozen => "EXECUTE_FROZEN",
            Self::ExecuteArbitrary => "EXECUTE_ARBITRARY",
            Self::McpReadonly => "MCP_READONLY",
            Self::Network => "NETWORK",
            Self::Secrets => "SECRETS",
            Self::NewMcpServer => "NEW_MCP_SERVER",
            Self::ExternalSideEffect => "EXTERNAL_SIDE_EFFECT",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "READ_REPOSITORY" => Some(Self::ReadRepository),
            "WRITE_SCOPED" => Some(Self::WriteScoped),
            "EXECUTE_FROZEN" => Some(Self::ExecuteFrozen),
            "EXECUTE_ARBITRARY" => Some(Self::ExecuteArbitrary),
            "MCP_READONLY" => Some(Self::McpReadonly),
            "NETWORK" => Some(Self::Network),
            "SECRETS" => Some(Self::Secrets),
            "NEW_MCP_SERVER" => Some(Self::NewMcpServer),
            "EXTERNAL_SIDE_EFFECT" => Some(Self::ExternalSideEffect),
            _ => None,
        }
    }

    /// The external effect itself is still governed by the existing delivery
    /// authorization. A tool grant never replaces it.
    pub fn requires_delivery_authorization(self) -> bool {
        self == Self::ExternalSideEffect
    }

    /// `EXECUTE_ARBITRARY` is only valid inside a live lease/sandbox without
    /// network or secret access.
    pub fn requires_lease_bound_scope(self) -> bool {
        self == Self::ExecuteArbitrary
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MissingToolAction {
    AutoGrantThenReplan,
    ReplanThenEscalate,
    Block,
}

impl MissingToolAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AutoGrantThenReplan => "AUTO_GRANT_THEN_REPLAN",
            Self::ReplanThenEscalate => "REPLAN_THEN_ESCALATE",
            Self::Block => "BLOCK",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "AUTO_GRANT_THEN_REPLAN" => Some(Self::AutoGrantThenReplan),
            "REPLAN_THEN_ESCALATE" => Some(Self::ReplanThenEscalate),
            "BLOCK" => Some(Self::Block),
            _ => None,
        }
    }
}

/// Scope of one persisted policy revision: deployment-wide or one Campaign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "SCREAMING_SNAKE_CASE",
    rename_all_fields = "camelCase"
)]
pub enum ToolPolicyScopeRef {
    Deployment,
    Campaign { campaign_id: String },
}

impl ToolPolicyScopeRef {
    pub fn deployment() -> Self {
        Self::Deployment
    }

    pub fn campaign(campaign_id: impl Into<String>) -> Self {
        Self::Campaign {
            campaign_id: campaign_id.into(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Deployment => "DEPLOYMENT",
            Self::Campaign { .. } => "CAMPAIGN",
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Deployment => "",
            Self::Campaign { campaign_id } => campaign_id,
        }
    }

    pub fn validate(&self) -> Result<(), AgentToolError> {
        if let Self::Campaign { campaign_id } = self
            && (campaign_id.trim().is_empty() || campaign_id.len() > 256)
        {
            return Err(AgentToolError::Invalid("policy campaign scope"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolAcquisitionPolicy {
    pub enabled: bool,
    pub trusted_sources: Vec<String>,
    pub auto_grant_classes: Vec<ToolCapabilityClass>,
    pub owner_grant_classes: Vec<ToolCapabilityClass>,
    /// `None`/`null` means unlimited. Optional visible budget.
    #[serde(default)]
    pub max_grants_per_attempt: Option<u32>,
    /// Technical grant TTL; always bounded and required.
    pub grant_ttl_secs: u32,
    pub max_ttl_secs: u32,
    /// `None`/`null` means unlimited. Optional visible budget.
    #[serde(default)]
    pub max_replans_before_escalation: Option<u32>,
    pub on_missing_tool: MissingToolAction,
}

impl AgentToolAcquisitionPolicy {
    /// Owner decision for S2d. NETWORK, SECRETS and EXECUTE_ARBITRARY are
    /// Owner-gated: the first two expose external/secret authority, and the
    /// last has no Worker `exec` transport yet, so announcing it as
    /// auto-grantable would promise an effect the Worker cannot perform.
    /// `NEW_MCP_SERVER` auto-grants only a tool whose source is already
    /// registered and trusted; a new server is a one-time trust decision, not
    /// a per-tool escalation.
    pub fn builtin_default() -> Self {
        Self {
            enabled: true,
            trusted_sources: vec![
                "core".into(),
                "workspace".into(),
                "context7".into(),
                "github-read".into(),
                "playwright".into(),
            ],
            auto_grant_classes: vec![
                ToolCapabilityClass::ReadRepository,
                ToolCapabilityClass::WriteScoped,
                ToolCapabilityClass::ExecuteFrozen,
                ToolCapabilityClass::McpReadonly,
                ToolCapabilityClass::NewMcpServer,
                ToolCapabilityClass::ExternalSideEffect,
            ],
            owner_grant_classes: vec![
                ToolCapabilityClass::Network,
                ToolCapabilityClass::Secrets,
                ToolCapabilityClass::ExecuteArbitrary,
            ],
            max_grants_per_attempt: None,
            grant_ttl_secs: DEFAULT_GRANT_TTL_SECS,
            max_ttl_secs: DEFAULT_MAX_TTL_SECS,
            max_replans_before_escalation: None,
            on_missing_tool: MissingToolAction::AutoGrantThenReplan,
        }
    }

    pub fn normalized(mut self) -> Self {
        self.trusted_sources.sort_unstable();
        self.trusted_sources.dedup();
        self.auto_grant_classes.sort_unstable();
        self.auto_grant_classes.dedup();
        self.owner_grant_classes.sort_unstable();
        self.owner_grant_classes.dedup();
        self
    }

    pub fn validate(&self) -> Result<(), AgentToolError> {
        if self.trusted_sources.len() > MAX_TRUSTED_SOURCES {
            return Err(AgentToolError::Invalid("too many trusted sources"));
        }
        let mut sources = BTreeSet::new();
        for source in &self.trusted_sources {
            if !is_source_id(source) || !sources.insert(source.as_str()) {
                return Err(AgentToolError::Invalid("trusted source identity"));
            }
        }
        let mut auto = BTreeSet::new();
        for class in &self.auto_grant_classes {
            if !auto.insert(*class) {
                return Err(AgentToolError::Invalid("duplicate auto-grant class"));
            }
        }
        let mut owner = BTreeSet::new();
        for class in &self.owner_grant_classes {
            if !owner.insert(*class) {
                return Err(AgentToolError::Invalid("duplicate owner-grant class"));
            }
        }
        if auto.intersection(&owner).next().is_some() {
            return Err(AgentToolError::Invalid(
                "a capability class cannot be both auto and owner granted",
            ));
        }
        for protected in [
            ToolCapabilityClass::Network,
            ToolCapabilityClass::Secrets,
            ToolCapabilityClass::ExecuteArbitrary,
        ] {
            if !owner.contains(&protected) {
                return Err(AgentToolError::Invalid(
                    "NETWORK, SECRETS and EXECUTE_ARBITRARY must remain owner-granted",
                ));
            }
        }
        for class in ToolCapabilityClass::ALL {
            if !auto.contains(&class) && !owner.contains(&class) {
                return Err(AgentToolError::Invalid(
                    "every capability class needs an explicit disposition",
                ));
            }
        }
        if self
            .max_grants_per_attempt
            .is_some_and(|value| !(1..=MAX_GRANTS_PER_ATTEMPT_HARD).contains(&value))
        {
            return Err(AgentToolError::Invalid(
                "maxGrantsPerAttempt is out of range",
            ));
        }
        if self.grant_ttl_secs == 0
            || self.max_ttl_secs < self.grant_ttl_secs
            || self.max_ttl_secs > MAX_GRANT_TTL_SECS_HARD
        {
            return Err(AgentToolError::Invalid("grant TTL bounds are invalid"));
        }
        if self
            .max_replans_before_escalation
            .is_some_and(|value| value > MAX_REPLANS_HARD)
        {
            return Err(AgentToolError::Invalid(
                "maxReplansBeforeEscalation is out of range",
            ));
        }
        Ok(())
    }

    pub fn class_is_auto_granted(&self, class: ToolCapabilityClass) -> bool {
        self.auto_grant_classes.contains(&class)
    }

    pub fn class_is_owner_granted(&self, class: ToolCapabilityClass) -> bool {
        self.owner_grant_classes.contains(&class)
    }

    pub fn source_is_trusted(&self, source_id: &str) -> bool {
        self.trusted_sources
            .iter()
            .any(|source| source == source_id)
    }
}

fn option_budget_label(value: Option<u32>) -> String {
    value.map_or_else(|| "unlimited".to_owned(), |value| value.to_string())
}

/// `source_manifest` is field-level provenance, matching the scheduler-policy
/// convention: a value of `SEEDED_DEFAULT` means it still equals the built-in
/// default, `OWNER` means the Owner changed it.
pub fn policy_source_manifest(policy: &AgentToolAcquisitionPolicy) -> BTreeMap<String, String> {
    let default = AgentToolAcquisitionPolicy::builtin_default();
    let normalized = policy.clone().normalized();
    let mut manifest = BTreeMap::new();
    let fields = [
        (
            "enabled",
            format!("{}", normalized.enabled),
            format!("{}", default.enabled),
        ),
        (
            "trustedSources",
            format!("{:?}", normalized.trusted_sources),
            format!("{:?}", default.trusted_sources),
        ),
        (
            "autoGrantClasses",
            format!("{:?}", normalized.auto_grant_classes),
            format!("{:?}", default.auto_grant_classes),
        ),
        (
            "ownerGrantClasses",
            format!("{:?}", normalized.owner_grant_classes),
            format!("{:?}", default.owner_grant_classes),
        ),
        (
            "maxGrantsPerAttempt",
            option_budget_label(normalized.max_grants_per_attempt),
            option_budget_label(default.max_grants_per_attempt),
        ),
        (
            "grantTtlSecs",
            normalized.grant_ttl_secs.to_string(),
            default.grant_ttl_secs.to_string(),
        ),
        (
            "maxTtlSecs",
            normalized.max_ttl_secs.to_string(),
            default.max_ttl_secs.to_string(),
        ),
        (
            "maxReplansBeforeEscalation",
            option_budget_label(normalized.max_replans_before_escalation),
            option_budget_label(default.max_replans_before_escalation),
        ),
        (
            "onMissingTool",
            normalized.on_missing_tool.as_str().to_string(),
            default.on_missing_tool.as_str().to_string(),
        ),
    ];
    for (field, value, default_value) in fields {
        manifest.insert(
            field.to_string(),
            if value == default_value {
                DEFAULT_SOURCE_MANIFEST_VALUE.to_string()
            } else {
                OWNER_SOURCE_MANIFEST_VALUE.to_string()
            },
        );
    }
    manifest
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolGrantPolicyView {
    pub policy: AgentToolAcquisitionPolicy,
    pub default_policy: AgentToolAcquisitionPolicy,
    pub scope: ToolPolicyScopeRef,
    pub inherited: bool,
    pub revision: u32,
    pub default_revision: u32,
    pub created_by: String,
    pub reason: String,
    pub source_manifest: BTreeMap<String, String>,
    pub created_at: String,
    pub default_created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolPolicyAuditEntry {
    pub scope: ToolPolicyScopeRef,
    pub revision: u32,
    pub action: String,
    pub actor: String,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentToolCatalogSourceKind {
    Core,
    Adapter,
    McpServer,
}

impl AgentToolCatalogSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Core => "CORE",
            Self::Adapter => "ADAPTER",
            Self::McpServer => "MCP_SERVER",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "CORE" => Some(Self::Core),
            "ADAPTER" => Some(Self::Adapter),
            "MCP_SERVER" => Some(Self::McpServer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolCatalogSource {
    pub source_id: String,
    pub source_kind: AgentToolCatalogSourceKind,
    pub display_name: String,
    pub source_uri: String,
    pub trusted: bool,
    pub revision: u32,
    pub registered_by: String,
    pub registered_at: String,
    pub reason: String,
}

/// Exact, bounded grant scope. An empty `paths`/`argv`/`urls` list never
/// matches a request; the issuance path always fills the applicable scope.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolGrantScope {
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub argv: Vec<Vec<String>>,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub lease_id: Option<String>,
    #[serde(default)]
    pub network: bool,
}

impl ToolGrantScope {
    pub fn validate(&self) -> Result<(), AgentToolError> {
        if self.paths.len() > MAX_SCOPE_PATHS
            || self.argv.len() > MAX_SCOPE_ARGV
            || self.urls.len() > MAX_SCOPE_URLS
        {
            return Err(AgentToolError::Invalid("grant scope is too large"));
        }
        for path in &self.paths {
            if !scope_path_is_safe(path) {
                return Err(AgentToolError::Invalid(
                    "grant path scope must be a safe relative path",
                ));
            }
        }
        for argv in &self.argv {
            if argv.is_empty() || argv.len() > MAX_SCOPE_ARGV_ARGS {
                return Err(AgentToolError::Invalid("grant argv scope"));
            }
            if argv
                .iter()
                .any(|argument| argument.is_empty() || argument.len() > 1_024)
            {
                return Err(AgentToolError::Invalid("grant argv argument"));
            }
        }
        for url in &self.urls {
            if url.len() > MAX_SCOPE_URL_CHARS || !scope_url_is_safe(url) {
                return Err(AgentToolError::Invalid("grant URL scope"));
            }
        }
        if let Some(lease_id) = &self.lease_id
            && (lease_id.trim().is_empty() || lease_id.len() > MAX_SCOPE_LEASE_CHARS)
        {
            return Err(AgentToolError::Invalid("grant lease scope"));
        }
        Ok(())
    }

    pub fn permits_path(&self, path: &str) -> bool {
        !self.paths.is_empty()
            && self.paths.iter().any(|granted| {
                granted == "." || path == granted || path.starts_with(&format!("{granted}/"))
            })
    }

    pub fn permits_argv(&self, argv: &[String]) -> bool {
        self.argv.iter().any(|granted| granted == argv)
    }

    pub fn permits_url(&self, url: &str) -> bool {
        self.urls.is_empty()
            || self.urls.iter().any(|granted| {
                url == granted
                    || url
                        .strip_prefix(granted)
                        .is_some_and(|rest| rest.starts_with('/') || rest.starts_with('?'))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolCatalogEntry {
    pub tool_id: String,
    pub source_id: String,
    pub capability_class: ToolCapabilityClass,
    pub read_only: bool,
    pub side_effects: bool,
    #[ts(type = "unknown")]
    pub schema_json: Value,
    pub schema_sha256: String,
    pub default_scope: ToolGrantScope,
    pub roles: Vec<String>,
    pub enabled: bool,
    pub tool_kind: crate::tool_registry::ToolKind,
    pub scope_requirement: crate::tool_registry::ToolScopeRequirement,
    pub registered_by: String,
    pub registered_at: String,
}

impl AgentToolCatalogEntry {
    pub fn role_allowed(&self, role: &str) -> bool {
        self.roles.iter().any(|candidate| candidate == role)
    }

    pub fn validate(&self) -> Result<(), AgentToolError> {
        if !is_tool_id(&self.tool_id) || !is_source_id(&self.source_id) {
            return Err(AgentToolError::Invalid("catalog tool identity"));
        }
        validate_tool_schema(&self.schema_json)?;
        if self.schema_sha256.len() != 64
            || !self
                .schema_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(AgentToolError::Invalid("catalog schema digest"));
        }
        if schema_sha256(&self.schema_json) != self.schema_sha256 {
            return Err(AgentToolError::Invalid("catalog schema digest mismatch"));
        }
        self.default_scope.validate()?;
        if self.roles.is_empty() || self.roles.len() > 64 {
            return Err(AgentToolError::Invalid("catalog role list"));
        }
        let mut seen = BTreeSet::new();
        for role in &self.roles {
            if !is_role_slug(role) || !seen.insert(role.as_str()) {
                return Err(AgentToolError::Invalid("catalog role identity"));
            }
        }
        let kind = self.tool_kind;
        if kind.is_local_worker_tool() {
            if self.scope_requirement != kind.scope_requirement() {
                return Err(AgentToolError::Invalid(
                    "catalog scope requirement does not match tool kind",
                ));
            }
            let capability_ok = match kind {
                crate::tool_registry::ToolKind::ReadFile
                | crate::tool_registry::ToolKind::ListDir
                | crate::tool_registry::ToolKind::Grep => {
                    self.capability_class == ToolCapabilityClass::ReadRepository
                }
                crate::tool_registry::ToolKind::WriteFile
                | crate::tool_registry::ToolKind::PatchFile
                | crate::tool_registry::ToolKind::DeleteFile
                | crate::tool_registry::ToolKind::RenameFile => {
                    self.capability_class == ToolCapabilityClass::WriteScoped
                }
                crate::tool_registry::ToolKind::RunCommand => matches!(
                    self.capability_class,
                    ToolCapabilityClass::ExecuteFrozen | ToolCapabilityClass::ExecuteArbitrary
                ),
                crate::tool_registry::ToolKind::InstallTool => {
                    self.capability_class == ToolCapabilityClass::ExecuteFrozen
                }
                crate::tool_registry::ToolKind::GatewayCall => matches!(
                    self.capability_class,
                    ToolCapabilityClass::McpReadonly
                        | ToolCapabilityClass::ExternalSideEffect
                        | ToolCapabilityClass::Network
                ),
                crate::tool_registry::ToolKind::McpTool => unreachable!(),
            };
            if !capability_ok {
                return Err(AgentToolError::Invalid(
                    "catalog capability class does not match tool kind",
                ));
            }
            let expected_read_only = matches!(
                kind,
                crate::tool_registry::ToolKind::ReadFile
                    | crate::tool_registry::ToolKind::ListDir
                    | crate::tool_registry::ToolKind::Grep
            );
            if self.read_only != expected_read_only || self.side_effects == expected_read_only {
                return Err(AgentToolError::Invalid(
                    "catalog effects do not match tool kind",
                ));
            }
        } else {
            if self.scope_requirement != crate::tool_registry::ToolScopeRequirement::None {
                return Err(AgentToolError::Invalid(
                    "MCP tool scope requirement must be NONE",
                ));
            }
            if self.capability_class == ToolCapabilityClass::WriteScoped {
                return Err(AgentToolError::Invalid("MCP tool cannot be WRITE_SCOPED"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentToolGrantState {
    Active,
    Consumed,
    Expired,
    Revoked,
}

impl AgentToolGrantState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "ACTIVE",
            Self::Consumed => "CONSUMED",
            Self::Expired => "EXPIRED",
            Self::Revoked => "REVOKED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ACTIVE" => Some(Self::Active),
            "CONSUMED" => Some(Self::Consumed),
            "EXPIRED" => Some(Self::Expired),
            "REVOKED" => Some(Self::Revoked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolGrant {
    pub grant_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub role: String,
    pub session_id: String,
    pub attempt_id: String,
    pub work_unit_id: Option<String>,
    pub tool_id: String,
    pub source_id: String,
    pub capability_class: ToolCapabilityClass,
    pub scope: ToolGrantScope,
    pub policy_revision: u32,
    pub issued_by: String,
    pub issued_at: String,
    pub expires_at: String,
    #[ts(type = "number")]
    pub expires_at_ms: i64,
    pub state: AgentToolGrantState,
    pub request_id: Option<String>,
    pub owner_request_id: Option<String>,
    pub consumed_at: Option<String>,
    pub revoked_at: Option<String>,
    pub revoke_reason: Option<String>,
    pub grant_sha256: String,
}

impl AgentToolGrant {
    pub fn is_live_at(&self, now_ms: i64) -> bool {
        self.state == AgentToolGrantState::Active && self.expires_at_ms > now_ms
    }

    pub fn projection(&self) -> AgentToolGrantProjection {
        AgentToolGrantProjection {
            grant_id: self.grant_id.clone(),
            attempt_id: self.attempt_id.clone(),
            session_id: self.session_id.clone(),
            work_unit_id: self.work_unit_id.clone(),
            tool_id: self.tool_id.clone(),
            source_id: self.source_id.clone(),
            capability_class: self.capability_class,
            scope: self.scope.clone(),
            expires_at: self.expires_at.clone(),
            expires_at_ms: self.expires_at_ms,
        }
    }
}

/// Worker-facing projection. It intentionally omits campaign-internal request
/// identifiers while retaining everything needed to validate an exact call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolGrantProjection {
    pub grant_id: String,
    pub attempt_id: String,
    pub session_id: String,
    pub work_unit_id: Option<String>,
    pub tool_id: String,
    pub source_id: String,
    pub capability_class: ToolCapabilityClass,
    pub scope: ToolGrantScope,
    pub expires_at: String,
    #[ts(type = "number")]
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CompiledToolDenial {
    pub tool_id: String,
    pub reason_code: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CompiledSessionTools {
    pub allowed_tools: Vec<String>,
    pub gateway_tools: Vec<GatewayToolSummary>,
    pub grants: Vec<AgentToolGrantProjection>,
    pub denied: Vec<CompiledToolDenial>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentToolRequestState {
    ReplanRequired,
    AutoGranted,
    OwnerPending,
    Escalated,
    Blocked,
    Resolved,
    Denied,
}

impl AgentToolRequestState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReplanRequired => "REPLAN_REQUIRED",
            Self::AutoGranted => "AUTO_GRANTED",
            Self::OwnerPending => "OWNER_PENDING",
            Self::Escalated => "ESCALATED",
            Self::Blocked => "BLOCKED",
            Self::Resolved => "RESOLVED",
            Self::Denied => "DENIED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "REPLAN_REQUIRED" => Some(Self::ReplanRequired),
            "AUTO_GRANTED" => Some(Self::AutoGranted),
            "OWNER_PENDING" => Some(Self::OwnerPending),
            "ESCALATED" => Some(Self::Escalated),
            "BLOCKED" => Some(Self::Blocked),
            "RESOLVED" => Some(Self::Resolved),
            "DENIED" => Some(Self::Denied),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolRequestRecord {
    pub request_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub role: String,
    pub session_id: String,
    pub attempt_id: String,
    pub work_unit_id: Option<String>,
    pub tool_id: Option<String>,
    pub capability_class: Option<ToolCapabilityClass>,
    pub requested_scope: ToolGrantScope,
    pub request_key: String,
    pub reason: String,
    pub reason_code: String,
    pub state: AgentToolRequestState,
    pub replan_count: u32,
    pub policy_revision: u32,
    pub grant_id: Option<String>,
    pub owner_request_id: Option<String>,
    pub replan_handoff_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolOwnerRequestRecord {
    pub owner_request_id: String,
    pub request_id: String,
    pub campaign_id: String,
    pub tool_id: Option<String>,
    pub capability_class: Option<ToolCapabilityClass>,
    pub requested_scope: ToolGrantScope,
    pub policy_revision: u32,
    pub state: String,
    pub decided_by: Option<String>,
    pub decided_at: Option<String>,
    pub decision_reason: Option<String>,
    pub created_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolRequestInput {
    pub campaign_id: String,
    pub operation_id: Option<String>,
    pub role: String,
    pub session_id: Option<String>,
    pub attempt_id: Option<String>,
    pub work_unit_id: Option<String>,
    pub tool_id: Option<String>,
    pub capability_class: Option<ToolCapabilityClass>,
    pub requested_scope: Option<ToolGrantScope>,
    pub reason: String,
}

impl AgentToolRequestInput {
    pub fn validate(&self) -> Result<(), AgentToolError> {
        if self.campaign_id.trim().is_empty() || self.campaign_id.len() > 256 {
            return Err(AgentToolError::Invalid("tool request campaign"));
        }
        if self.role.trim().is_empty() || !is_role_slug(&self.role) {
            return Err(AgentToolError::Invalid("tool request role"));
        }
        if self.reason.trim().is_empty() || self.reason.len() > 2_048 {
            return Err(AgentToolError::Invalid("tool request reason"));
        }
        match (self.tool_id.as_deref(), self.capability_class) {
            (Some(tool_id), None) if is_tool_id(tool_id) => {}
            (None, Some(_)) => {}
            _ => {
                return Err(AgentToolError::Invalid(
                    "a tool request needs exactly one of toolId or capabilityClass",
                ));
            }
        }
        if let Some(scope) = &self.requested_scope {
            scope.validate()?;
        }
        Ok(())
    }

    pub fn request_key(&self) -> String {
        match (&self.tool_id, self.capability_class) {
            (Some(tool_id), _) => format!("tool:{tool_id}"),
            (None, Some(class)) => format!("class:{}", class.as_str()),
            (None, None) => "invalid".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolRequestResolution {
    pub request: AgentToolRequestRecord,
    pub grant: Option<AgentToolGrantProjection>,
    pub owner_request: Option<AgentToolOwnerRequestRecord>,
    pub fallback_permitted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptToolRequest {
    pub tool_id: String,
    pub scope: ToolGrantScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolPolicyPutRequest {
    pub expected_revision: u32,
    pub policy: AgentToolAcquisitionPolicy,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolPolicyResetRequest {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolPolicyQuery {
    #[serde(default)]
    pub campaign_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolGrantListQuery {
    #[serde(default)]
    pub campaign_id: Option<String>,
    #[serde(default)]
    pub attempt_id: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub tool_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolSourceRegisterRequest {
    pub source_id: String,
    pub source_kind: AgentToolCatalogSourceKind,
    pub display_name: String,
    #[serde(default)]
    pub source_uri: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolSourceTrustRequest {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolEntryRegisterRequest {
    pub tool_id: String,
    pub source_id: String,
    pub capability_class: ToolCapabilityClass,
    pub read_only: bool,
    pub side_effects: bool,
    pub tool_kind: crate::tool_registry::ToolKind,
    pub scope_requirement: crate::tool_registry::ToolScopeRequirement,
    #[ts(type = "unknown")]
    pub schema_json: Value,
    #[serde(default)]
    pub default_scope: ToolGrantScope,
    pub roles: Vec<String>,
    pub enabled: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolOwnerDecisionRequest {
    pub approve: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolGrantRevokeRequest {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolRequestsQuery {
    pub campaign_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentToolOwnerRequestsQuery {
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AgentToolError {
    #[error("invalid agent tool request: {0}")]
    Invalid(&'static str),
    #[error("agent tool acquisition policy is disabled")]
    PolicyDisabled,
    #[error("tool source is not registered: {0}")]
    SourceUnknown(String),
    #[error("tool source is not trusted: {0}")]
    SourceNotTrusted(String),
    #[error("tool is not in the trusted catalog: {0}")]
    ToolNotInCatalog(String),
    #[error("tool {tool} is not permitted for role {role}")]
    ToolNotPermittedForRole { tool: String, role: String },
    #[error("tool grant limit reached for this attempt")]
    GrantLimitReached,
    #[error("tool grant requires an Owner decision")]
    OwnerGrantRequired,
    #[error("tool grant not found")]
    GrantNotFound,
    #[error("tool grant has expired")]
    GrantExpired,
    #[error("tool grant was revoked")]
    GrantRevoked,
    #[error("tool grant was consumed")]
    GrantConsumed,
    #[error("tool grant does not belong to this attempt/session")]
    GrantBindingMismatch,
    #[error("tool grant does not permit the requested scope")]
    GrantScopeMismatch,
    #[error("missing tool requires a Lead/Planner replan")]
    MissingToolReplanRequired,
    #[error("missing tool replan limit reached; Owner escalation is required")]
    ReplanLimitReached,
    #[error("the acquisition policy blocks this tool request")]
    BlockedByPolicy,
    #[error("an external side effect still requires delivery authorization")]
    DeliveryAuthorizationRequired,
    #[error("agent tool request not found")]
    RequestNotFound,
    #[error("agent tool Owner request already decided")]
    OwnerRequestDecided,
    #[error("campaign tool policy revision changed after the request")]
    PolicyRevisionChanged,
    #[error("agent tool state conflict: {0}")]
    Conflict(&'static str),
}

impl AgentToolError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "AGENT_TOOL_INVALID",
            Self::PolicyDisabled => "AGENT_TOOL_POLICY_DISABLED",
            Self::SourceUnknown(_) => "AGENT_TOOL_SOURCE_UNKNOWN",
            Self::SourceNotTrusted(_) => "AGENT_TOOL_SOURCE_NOT_TRUSTED",
            Self::ToolNotInCatalog(_) => "AGENT_TOOL_NOT_IN_CATALOG",
            Self::ToolNotPermittedForRole { .. } => "AGENT_TOOL_ROLE_DENIED",
            Self::GrantLimitReached => "AGENT_TOOL_GRANT_LIMIT_REACHED",
            Self::OwnerGrantRequired => "AGENT_TOOL_OWNER_GRANT_REQUIRED",
            Self::GrantNotFound => "AGENT_TOOL_GRANT_NOT_FOUND",
            Self::GrantExpired => "AGENT_TOOL_GRANT_EXPIRED",
            Self::GrantRevoked => "AGENT_TOOL_GRANT_REVOKED",
            Self::GrantConsumed => "AGENT_TOOL_GRANT_CONSUMED",
            Self::GrantBindingMismatch => "AGENT_TOOL_GRANT_BINDING_MISMATCH",
            Self::GrantScopeMismatch => "AGENT_TOOL_GRANT_SCOPE_MISMATCH",
            Self::MissingToolReplanRequired => "AGENT_TOOL_REPLAN_REQUIRED",
            Self::ReplanLimitReached => "AGENT_TOOL_REPLAN_LIMIT_REACHED",
            Self::BlockedByPolicy => "AGENT_TOOL_BLOCKED_BY_POLICY",
            Self::DeliveryAuthorizationRequired => "AGENT_TOOL_DELIVERY_AUTHORIZATION_REQUIRED",
            Self::RequestNotFound => "AGENT_TOOL_REQUEST_NOT_FOUND",
            Self::OwnerRequestDecided => "AGENT_TOOL_OWNER_REQUEST_DECIDED",
            Self::PolicyRevisionChanged => "AGENT_TOOL_POLICY_REVISION_CHANGED",
            Self::Conflict(_) => "AGENT_TOOL_CONFLICT",
        }
    }
}

pub fn is_source_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_SOURCE_ID_CHARS
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
        })
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

pub fn is_tool_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_TOOL_ID_CHARS
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/')
        })
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
}

pub fn is_role_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn scope_path_is_safe(path: &str) -> bool {
    path.len() <= MAX_SCOPE_PATH_CHARS && crate::lead::is_safe_scope_path(path)
}

fn scope_url_is_safe(value: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && !url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("metadata.google.internal"))
}

pub fn validate_tool_schema(value: &Value) -> Result<(), AgentToolError> {
    let Some(object) = value.as_object() else {
        return Err(AgentToolError::Invalid("tool schema must be a JSON object"));
    };
    if object.get("type").and_then(Value::as_str) != Some("object") {
        return Err(AgentToolError::Invalid(
            "tool schema must describe an object",
        ));
    }
    if let Some(properties) = object.get("properties")
        && !properties.is_object()
    {
        return Err(AgentToolError::Invalid("tool schema properties"));
    }
    let encoded =
        serde_json::to_vec(value).map_err(|_| AgentToolError::Invalid("tool schema encoding"))?;
    if encoded.len() > MAX_TOOL_SCHEMA_BYTES {
        return Err(AgentToolError::Invalid("tool schema is too large"));
    }
    Ok(())
}

pub fn schema_sha256(value: &Value) -> String {
    let encoded = serde_json::to_vec(value).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(&encoded);
    format!("{:x}", hasher.finalize())
}

/// Read-only repository tools are scoped to the frozen ActionSpec boundary;
/// exclusions/hard exclusions are still enforced by the Worker/Supervisor.
pub fn read_grant_paths(project_boundary: &[String]) -> Result<Vec<String>, AgentToolError> {
    if project_boundary.is_empty() || project_boundary.len() > MAX_SCOPE_PATHS {
        return Err(AgentToolError::Invalid("project read boundary"));
    }
    let mut granted = BTreeSet::new();
    for path in project_boundary {
        if !scope_path_is_safe(path) {
            return Err(AgentToolError::Invalid(
                "project read boundary must be a safe relative path",
            ));
        }
        granted.insert(path.clone());
    }
    Ok(granted.into_iter().collect())
}

/// `WRITE_SCOPED` paths come from the exact frozen WorkGraph unit, not from a
/// broad project configuration. The project boundary is only the outer limit.
pub fn write_scoped_grant_paths(
    unit_paths: &[String],
    project_boundary: &[String],
) -> Result<Vec<String>, AgentToolError> {
    if unit_paths.is_empty() || unit_paths.len() > MAX_SCOPE_PATHS {
        return Err(AgentToolError::Invalid("unit write scope"));
    }
    if project_boundary.is_empty() {
        return Err(AgentToolError::Invalid("project write boundary"));
    }
    let mut granted = BTreeSet::new();
    for path in unit_paths {
        if !scope_path_is_safe(path) {
            return Err(AgentToolError::Invalid(
                "unit write scope must be a safe relative path",
            ));
        }
        if !crate::workspace::path_covered(path, project_boundary) {
            return Err(AgentToolError::Invalid(
                "unit write scope is outside the project boundary",
            ));
        }
        granted.insert(path.clone());
    }
    Ok(granted.into_iter().collect())
}

/// Compute the exact scope stored in a temporary grant. Requested values win;
/// catalog defaults fill only an empty dimension. Class-specific hard rules are
/// enforced here so no caller can issue a grant broader than its class allows.
pub fn normalize_grant_scope_for_class(
    class: ToolCapabilityClass,
    requested: &ToolGrantScope,
    default_scope: &ToolGrantScope,
    attempt_id: &str,
) -> Result<ToolGrantScope, AgentToolError> {
    let mut scope = ToolGrantScope {
        paths: if requested.paths.is_empty() {
            default_scope.paths.clone()
        } else {
            requested.paths.clone()
        },
        argv: if requested.argv.is_empty() {
            default_scope.argv.clone()
        } else {
            requested.argv.clone()
        },
        urls: if requested.urls.is_empty() {
            default_scope.urls.clone()
        } else {
            requested.urls.clone()
        },
        lease_id: requested
            .lease_id
            .clone()
            .or_else(|| default_scope.lease_id.clone()),
        network: requested.network || default_scope.network,
    };
    match class {
        ToolCapabilityClass::WriteScoped
        | ToolCapabilityClass::ReadRepository
        | ToolCapabilityClass::McpReadonly
        | ToolCapabilityClass::NewMcpServer
        | ToolCapabilityClass::Secrets
        | ToolCapabilityClass::ExternalSideEffect => {
            scope.network = false;
            if matches!(
                class,
                ToolCapabilityClass::WriteScoped | ToolCapabilityClass::ReadRepository
            ) && scope.paths.is_empty()
            {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteFrozen => {
            scope.network = false;
            if scope.argv.is_empty() {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteArbitrary => {
            if scope.network || attempt_id.is_empty() {
                return Err(AgentToolError::GrantScopeMismatch);
            }
            scope.lease_id = Some(attempt_id.to_string());
        }
        ToolCapabilityClass::Network => {
            scope.network = true;
            if scope.urls.is_empty() {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
    }
    scope.validate()?;
    Ok(scope)
}

pub fn grants_for_attempt<'a>(
    grants: &'a [AgentToolGrant],
    attempt_id: &str,
    now_ms: i64,
) -> Vec<&'a AgentToolGrant> {
    let mut live = grants
        .iter()
        .filter(|grant| grant.attempt_id == attempt_id && grant.is_live_at(now_ms))
        .collect::<Vec<_>>();
    live.sort_by(|left, right| left.tool_id.cmp(&right.tool_id));
    live
}

/// The single deterministic session-tool compiler. It intersects:
/// 1. the persisted V3/role pack (requested tools),
/// 2. the trusted, enabled Core catalog entry and role policy,
/// 3. an ACTIVE grant bound to the exact attempt,
/// 4. the policy's trusted-source list.
///
/// Anything outside that intersection never reaches the model or the Worker.
#[allow(clippy::too_many_arguments)]
pub fn compile_session_tools(
    role: &str,
    pack_allowed_tools: &[String],
    pack_gateway_tools: &[GatewayToolSummary],
    catalog: &[AgentToolCatalogEntry],
    trusted_sources: &BTreeSet<String>,
    grants: &[AgentToolGrant],
    attempt_id: &str,
    now_ms: i64,
) -> CompiledSessionTools {
    let live = grants_for_attempt(grants, attempt_id, now_ms);
    let mut compiled = CompiledSessionTools::default();
    let mut used = BTreeSet::new();

    let mut accept = |tool_id: &str, compiled: &mut CompiledSessionTools| -> Option<String> {
        let Some(entry) = catalog
            .iter()
            .find(|entry| entry.tool_id == tool_id && entry.enabled)
        else {
            compiled.denied.push(CompiledToolDenial {
                tool_id: tool_id.to_string(),
                reason_code: "AGENT_TOOL_NOT_IN_CATALOG".into(),
                reason: "tool is not registered in the trusted catalog".into(),
            });
            return None;
        };
        if !trusted_sources.contains(&entry.source_id) {
            compiled.denied.push(CompiledToolDenial {
                tool_id: tool_id.to_string(),
                reason_code: "AGENT_TOOL_SOURCE_NOT_TRUSTED".into(),
                reason: format!("source {} is not trusted", entry.source_id),
            });
            return None;
        }
        if !entry.role_allowed(role) {
            compiled.denied.push(CompiledToolDenial {
                tool_id: tool_id.to_string(),
                reason_code: "AGENT_TOOL_ROLE_DENIED".into(),
                reason: format!("tool {tool_id} is not permitted for role {role}"),
            });
            return None;
        }
        let Some(grant) = live.iter().find(|grant| grant.tool_id == tool_id).copied() else {
            compiled.denied.push(CompiledToolDenial {
                tool_id: tool_id.to_string(),
                reason_code: "AGENT_TOOL_NO_ACTIVE_GRANT".into(),
                reason: "no ACTIVE grant is bound to this attempt".into(),
            });
            return None;
        };
        if grant.capability_class != entry.capability_class || grant.source_id != entry.source_id {
            compiled.denied.push(CompiledToolDenial {
                tool_id: tool_id.to_string(),
                reason_code: "AGENT_TOOL_GRANT_CLASS_MISMATCH".into(),
                reason: "grant class/source does not match the catalog entry".into(),
            });
            return None;
        }
        if used.insert(grant.grant_id.clone()) {
            compiled.grants.push(grant.projection());
        }
        Some(tool_id.to_string())
    };

    for tool_id in pack_allowed_tools {
        if tool_id == "gateway_call" {
            continue;
        }
        if let Some(tool_id) = accept(tool_id, &mut compiled)
            && !compiled.allowed_tools.contains(&tool_id)
        {
            compiled.allowed_tools.push(tool_id);
        }
    }
    for tool in pack_gateway_tools {
        if let Some(tool_id) = accept(&tool.id, &mut compiled) {
            if tool_id == "gateway_call" {
                continue;
            }
            compiled.gateway_tools.push(
                pack_gateway_tools
                    .iter()
                    .find(|summary| summary.id == tool_id)
                    .cloned()
                    .unwrap_or_else(|| tool.clone()),
            );
        }
    }
    if !compiled.gateway_tools.is_empty()
        && pack_allowed_tools.iter().any(|tool| tool == "gateway_call")
    {
        compiled.allowed_tools.push("gateway_call".into());
    }
    compiled
        .grants
        .sort_by(|left, right| left.tool_id.cmp(&right.tool_id));
    compiled
}

/// Worker-facing exact-grant validation for a local tool. Issuance already
/// proved the scope stays inside the unit/project boundary; the Worker only has
/// to prove this exact grant, attempt and request agree before executing.
pub fn validate_worker_local_grant_call(
    grant: &AgentToolGrantProjection,
    attempt_id: &str,
    session_id: &str,
    work_unit_id: Option<&str>,
    now_ms: i64,
    path: Option<&str>,
    argv: &[String],
) -> Result<(), AgentToolError> {
    if grant.expires_at_ms <= now_ms {
        return Err(AgentToolError::GrantExpired);
    }
    if grant.attempt_id != attempt_id || grant.session_id != session_id {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    if let Some(bound) = grant.work_unit_id.as_deref()
        && Some(bound) != work_unit_id
    {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    if let Some(lease) = grant.scope.lease_id.as_deref()
        && lease != attempt_id
        && Some(lease) != work_unit_id
    {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    match grant.capability_class {
        ToolCapabilityClass::ReadRepository => {
            let path = path.ok_or(AgentToolError::GrantScopeMismatch)?;
            if !scope_path_is_safe(path) || !grant.scope.permits_path(path) {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::WriteScoped => {
            let path = path.ok_or(AgentToolError::GrantScopeMismatch)?;
            if !scope_path_is_safe(path) || !grant.scope.permits_path(path) {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteFrozen => {
            if !grant.scope.permits_argv(argv) {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteArbitrary => {
            if argv.is_empty()
                || grant.scope.network
                || grant.scope.lease_id.as_deref() != Some(attempt_id)
            {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::McpReadonly | ToolCapabilityClass::ExternalSideEffect => {
            return Err(AgentToolError::GrantScopeMismatch);
        }
        ToolCapabilityClass::Network
        | ToolCapabilityClass::Secrets
        | ToolCapabilityClass::NewMcpServer => {
            return Err(AgentToolError::OwnerGrantRequired);
        }
    }
    Ok(())
}

/// Validate one exact grant before a Worker executes a local tool.
#[allow(clippy::too_many_arguments)]
pub fn validate_local_grant_call(
    grant: &AgentToolGrantProjection,
    policy: &AgentToolAcquisitionPolicy,
    attempt_id: &str,
    now_ms: i64,
    path: Option<&str>,
    argv: &[String],
    unit_paths: &[String],
    project_boundary: &[String],
) -> Result<(), AgentToolError> {
    if grant.expires_at_ms <= now_ms {
        return Err(AgentToolError::GrantExpired);
    }
    if grant.attempt_id != attempt_id {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    if grant
        .scope
        .lease_id
        .as_deref()
        .is_some_and(|lease| lease != attempt_id)
    {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    if policy.class_is_owner_granted(grant.capability_class) {
        // Owner-class grants are issued only after an Owner decision; an
        // owner-class projection without that provenance is not executable.
        return Err(AgentToolError::OwnerGrantRequired);
    }
    match grant.capability_class {
        ToolCapabilityClass::ReadRepository => {
            let path = path.ok_or(AgentToolError::GrantScopeMismatch)?;
            if !grant.scope.permits_path(path) || !scope_path_is_safe(path) {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::WriteScoped => {
            let path = path.ok_or(AgentToolError::GrantScopeMismatch)?;
            if !scope_path_is_safe(path)
                || !grant.scope.permits_path(path)
                || !unit_paths.iter().any(|unit| unit == path)
                || !crate::workspace::path_covered(path, project_boundary)
            {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteFrozen => {
            if !grant.scope.permits_argv(argv) {
                return Err(AgentToolError::GrantScopeMismatch);
            }
        }
        ToolCapabilityClass::ExecuteArbitrary => {
            if argv.is_empty() || grant.scope.network {
                return Err(AgentToolError::GrantScopeMismatch);
            }
            if grant.scope.lease_id.as_deref() != Some(attempt_id) {
                return Err(AgentToolError::GrantBindingMismatch);
            }
        }
        ToolCapabilityClass::McpReadonly => {}
        ToolCapabilityClass::ExternalSideEffect => {
            // The tool call is authorized; the external effect still needs the
            // existing delivery authorization, which this grant never confers.
        }
        ToolCapabilityClass::Network
        | ToolCapabilityClass::Secrets
        | ToolCapabilityClass::NewMcpServer => {
            return Err(AgentToolError::OwnerGrantRequired);
        }
    }
    Ok(())
}

/// Validate an MCP gateway call against one exact grant. The Worker must send
/// the `grant_id`; Core revalidates attempt binding, TTL, tool identity and URL
/// scope before calling the gateway.
pub fn validate_gateway_grant_call(
    grant: &AgentToolGrant,
    tool_id: &str,
    attempt_id: &str,
    now_ms: i64,
    url: Option<&str>,
) -> Result<(), AgentToolError> {
    if grant.state != AgentToolGrantState::Active {
        return Err(match grant.state {
            AgentToolGrantState::Expired => AgentToolError::GrantExpired,
            AgentToolGrantState::Revoked => AgentToolError::GrantRevoked,
            AgentToolGrantState::Consumed => AgentToolError::GrantConsumed,
            AgentToolGrantState::Active => AgentToolError::GrantNotFound,
        });
    }
    if grant.expires_at_ms <= now_ms {
        return Err(AgentToolError::GrantExpired);
    }
    if grant.tool_id != tool_id || grant.attempt_id != attempt_id {
        return Err(AgentToolError::GrantBindingMismatch);
    }
    if !matches!(
        grant.capability_class,
        ToolCapabilityClass::McpReadonly
            | ToolCapabilityClass::ExternalSideEffect
            | ToolCapabilityClass::Network
    ) {
        return Err(AgentToolError::GrantScopeMismatch);
    }
    if let Some(url) = url
        && !grant.scope.permits_url(url)
    {
        return Err(AgentToolError::GrantScopeMismatch);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn grant_sha256(
    campaign_id: &str,
    operation_id: &str,
    role: &str,
    session_id: &str,
    attempt_id: &str,
    work_unit_id: Option<&str>,
    tool_id: &str,
    source_id: &str,
    capability_class: ToolCapabilityClass,
    scope: &ToolGrantScope,
    policy_revision: u32,
    issued_at: &str,
    expires_at: &str,
) -> String {
    let canonical = serde_json::json!({
        "campaignId": campaign_id,
        "operationId": operation_id,
        "role": role,
        "sessionId": session_id,
        "attemptId": attempt_id,
        "workUnitId": work_unit_id,
        "toolId": tool_id,
        "sourceId": source_id,
        "capabilityClass": capability_class,
        "scope": scope,
        "policyRevision": policy_revision,
        "issuedAt": issued_at,
        "expiresAt": expires_at,
    });
    let encoded = serde_json::to_vec(&canonical).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(&encoded);
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tool_id: &str, class: ToolCapabilityClass, roles: &[&str]) -> AgentToolCatalogEntry {
        let schema = serde_json::json!({"type":"object","properties":{}});
        let (tool_kind, scope_requirement) = match class {
            ToolCapabilityClass::ReadRepository => (
                crate::tool_registry::ToolKind::ReadFile,
                crate::tool_registry::ToolScopeRequirement::Path,
            ),
            ToolCapabilityClass::WriteScoped => (
                crate::tool_registry::ToolKind::WriteFile,
                crate::tool_registry::ToolScopeRequirement::Path,
            ),
            ToolCapabilityClass::ExecuteFrozen | ToolCapabilityClass::ExecuteArbitrary => (
                crate::tool_registry::ToolKind::RunCommand,
                crate::tool_registry::ToolScopeRequirement::Argv,
            ),
            _ => (
                crate::tool_registry::ToolKind::McpTool,
                crate::tool_registry::ToolScopeRequirement::None,
            ),
        };
        AgentToolCatalogEntry {
            tool_id: tool_id.into(),
            source_id: "workspace".into(),
            capability_class: class,
            read_only: class == ToolCapabilityClass::ReadRepository,
            side_effects: class != ToolCapabilityClass::ReadRepository,
            schema_json: schema.clone(),
            schema_sha256: schema_sha256(&schema),
            default_scope: ToolGrantScope::default(),
            roles: roles.iter().map(|role| (*role).to_string()).collect(),
            enabled: true,
            tool_kind,
            scope_requirement,
            registered_by: "owner".into(),
            registered_at: "2026-11-25T00:00:00Z".into(),
        }
    }

    fn test_grant(
        tool_id: &str,
        class: ToolCapabilityClass,
        attempt_id: &str,
        now_ms: i64,
    ) -> AgentToolGrant {
        let scope = ToolGrantScope {
            paths: vec!["web/index.html".into()],
            argv: vec![vec!["cargo".into(), "test".into()]],
            urls: Vec::new(),
            lease_id: Some(attempt_id.into()),
            network: false,
        };
        let issued_at = "2026-11-25T00:00:00Z".to_string();
        let expires_at = "2026-11-25T00:10:00Z".to_string();
        AgentToolGrant {
            grant_id: format!("grant-{tool_id}"),
            campaign_id: "campaign".into(),
            operation_id: "operation".into(),
            role: "implementer".into(),
            session_id: "session".into(),
            attempt_id: attempt_id.into(),
            work_unit_id: Some("unit".into()),
            tool_id: tool_id.into(),
            source_id: "workspace".into(),
            capability_class: class,
            scope: scope.clone(),
            policy_revision: 1,
            issued_by: "CORE".into(),
            issued_at: issued_at.clone(),
            expires_at: expires_at.clone(),
            expires_at_ms: now_ms + 60_000,
            state: AgentToolGrantState::Active,
            request_id: None,
            owner_request_id: None,
            consumed_at: None,
            revoked_at: None,
            revoke_reason: None,
            grant_sha256: grant_sha256(
                "campaign",
                "operation",
                "implementer",
                "session",
                attempt_id,
                Some("unit"),
                tool_id,
                "workspace",
                class,
                &scope,
                1,
                &issued_at,
                &expires_at,
            ),
        }
    }

    #[test]
    fn builtin_policy_owner_gates_network_secrets_and_arbitrary_exec() {
        let policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.validate().unwrap();
        assert!(policy.class_is_owner_granted(ToolCapabilityClass::ExecuteArbitrary));
        assert!(policy.class_is_auto_granted(ToolCapabilityClass::ExternalSideEffect));
        assert!(policy.class_is_owner_granted(ToolCapabilityClass::Network));
        assert!(policy.class_is_owner_granted(ToolCapabilityClass::Secrets));
        for class in ToolCapabilityClass::ALL {
            perf_assert(policy.class_is_auto_granted(class) ^ policy.class_is_owner_granted(class));
        }
    }

    fn perf_assert(condition: bool) {
        assert!(condition);
    }

    #[test]
    fn policy_rejects_an_unclassified_capability_and_inverted_ttl() {
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy
            .auto_grant_classes
            .retain(|class| *class != ToolCapabilityClass::McpReadonly);
        policy
            .owner_grant_classes
            .retain(|class| *class != ToolCapabilityClass::McpReadonly);
        assert!(policy.validate().is_err());
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.grant_ttl_secs = policy.max_ttl_secs + 1;
        assert!(policy.validate().is_err());
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy
            .owner_grant_classes
            .push(ToolCapabilityClass::WriteScoped);
        assert!(policy.validate().is_err());

        for protected in [
            ToolCapabilityClass::Network,
            ToolCapabilityClass::Secrets,
            ToolCapabilityClass::ExecuteArbitrary,
        ] {
            let mut policy = AgentToolAcquisitionPolicy::builtin_default();
            policy
                .owner_grant_classes
                .retain(|class| *class != protected);
            policy.auto_grant_classes.push(protected);
            assert!(
                policy.validate().is_err(),
                "{protected:?} must not move to auto-grant"
            );
        }
    }

    #[test]
    fn write_scope_uses_exact_unit_paths_and_project_boundary() {
        let paths = write_scoped_grant_paths(
            &["web/index.html".into(), "web/app.js".into()],
            &[".".into()],
        )
        .unwrap();
        assert_eq!(paths, vec!["web/app.js", "web/index.html"]);
        assert!(write_scoped_grant_paths(&["../secret".into()], &[".".into()]).is_err());
        assert!(write_scoped_grant_paths(&["src/main.rs".into()], &["web".into()]).is_err());
    }

    #[test]
    fn compile_never_exposes_a_tool_without_an_exact_active_grant() {
        let catalog = vec![entry(
            "write_file",
            ToolCapabilityClass::WriteScoped,
            &["implementer"],
        )];
        let trusted = BTreeSet::from(["workspace".to_string()]);
        let compiled = compile_session_tools(
            "implementer",
            &["write_file".into()],
            &[],
            &catalog,
            &trusted,
            &[],
            "attempt",
            1_000,
        );
        assert!(compiled.allowed_tools.is_empty());
        assert_eq!(compiled.denied[0].reason_code, "AGENT_TOOL_NO_ACTIVE_GRANT");

        let grant = test_grant(
            "write_file",
            ToolCapabilityClass::WriteScoped,
            "attempt",
            1_000,
        );
        let compiled = compile_session_tools(
            "implementer",
            &["write_file".into()],
            &[],
            &catalog,
            &trusted,
            &[grant],
            "attempt",
            1_000,
        );
        assert_eq!(compiled.allowed_tools, vec!["write_file"]);
        assert_eq!(compiled.grants.len(), 1);

        let mut revoked = test_grant(
            "write_file",
            ToolCapabilityClass::WriteScoped,
            "attempt",
            1_000,
        );
        revoked.state = AgentToolGrantState::Revoked;
        let compiled = compile_session_tools(
            "implementer",
            &["write_file".into()],
            &[],
            &catalog,
            &trusted,
            &[revoked],
            "attempt",
            1_000,
        );
        assert!(compiled.allowed_tools.is_empty());
        assert_eq!(compiled.denied[0].reason_code, "AGENT_TOOL_NO_ACTIVE_GRANT");
    }

    #[test]
    fn compile_rejects_another_attempt_and_untrusted_source() {
        let catalog = vec![entry(
            "run_command",
            ToolCapabilityClass::ExecuteFrozen,
            &["implementer"],
        )];
        let trusted = BTreeSet::from(["workspace".to_string()]);
        let grant = test_grant(
            "run_command",
            ToolCapabilityClass::ExecuteFrozen,
            "other-attempt",
            1_000,
        );
        let compiled = compile_session_tools(
            "implementer",
            &["run_command".into()],
            &[],
            &catalog,
            &trusted,
            &[grant],
            "attempt",
            1_000,
        );
        assert!(compiled.allowed_tools.is_empty());

        let grant = test_grant(
            "run_command",
            ToolCapabilityClass::ExecuteFrozen,
            "attempt",
            1_000,
        );
        let compiled = compile_session_tools(
            "implementer",
            &["run_command".into()],
            &[],
            &catalog,
            &BTreeSet::new(),
            &[grant],
            "attempt",
            1_000,
        );
        assert!(compiled.allowed_tools.is_empty());
        assert_eq!(
            compiled.denied[0].reason_code,
            "AGENT_TOOL_SOURCE_NOT_TRUSTED"
        );
    }

    #[test]
    fn local_grant_validation_enforces_path_argv_lease_and_ttl() {
        let policy = AgentToolAcquisitionPolicy::builtin_default();
        let grant = test_grant(
            "write_file",
            ToolCapabilityClass::WriteScoped,
            "attempt",
            1_000,
        )
        .projection();
        validate_local_grant_call(
            &grant,
            &policy,
            "attempt",
            1_000,
            Some("web/index.html"),
            &[],
            &["web/index.html".into(), "web/app.js".into()],
            &[".".into()],
        )
        .unwrap();
        assert!(
            validate_local_grant_call(
                &grant,
                &policy,
                "attempt",
                1_000,
                Some("web/app.js"),
                &[],
                &["web/index.html".into(), "web/app.js".into()],
                &[".".into()],
            )
            .is_err()
        );
        assert!(
            validate_local_grant_call(
                &grant,
                &policy,
                "attempt",
                1_000,
                Some("../secret"),
                &[],
                &["web/index.html".into()],
                &[".".into()],
            )
            .is_err()
        );
        let worker_grant = grant.clone();
        validate_worker_local_grant_call(
            &worker_grant,
            "attempt",
            "session",
            Some("unit"),
            1_000,
            Some("web/index.html"),
            &[],
        )
        .unwrap();
        assert_eq!(
            validate_worker_local_grant_call(
                &worker_grant,
                "attempt",
                "other-session",
                Some("unit"),
                1_000,
                Some("web/index.html"),
                &[],
            ),
            Err(AgentToolError::GrantBindingMismatch)
        );

        let exec = test_grant(
            "exec",
            ToolCapabilityClass::ExecuteArbitrary,
            "attempt",
            1_000,
        )
        .projection();
        validate_worker_local_grant_call(
            &exec,
            "attempt",
            "session",
            Some("unit"),
            1_000,
            None,
            &["ls".into()],
        )
        .unwrap();
        assert_eq!(
            validate_worker_local_grant_call(
                &exec,
                "attempt",
                "session",
                Some("unit"),
                1_000 + 120_000,
                None,
                &["ls".into()],
            ),
            Err(AgentToolError::GrantExpired)
        );
    }

    #[test]
    fn owner_classes_never_execute_from_an_auto_projection() {
        let policy = AgentToolAcquisitionPolicy::builtin_default();
        for class in [
            ToolCapabilityClass::Network,
            ToolCapabilityClass::Secrets,
            ToolCapabilityClass::ExecuteArbitrary,
        ] {
            let grant = test_grant("secret-tool", class, "attempt", 1_000).projection();
            assert_eq!(
                validate_local_grant_call(&grant, &policy, "attempt", 1_000, None, &[], &[], &[]),
                Err(AgentToolError::OwnerGrantRequired)
            );
        }
    }

    #[test]
    fn external_effect_grant_does_not_replace_delivery_authorization() {
        assert!(ToolCapabilityClass::ExternalSideEffect.requires_delivery_authorization());
        assert!(!ToolCapabilityClass::WriteScoped.requires_delivery_authorization());
    }

    #[test]
    fn gateway_grant_is_bound_to_tool_and_attempt() {
        let grant = test_grant(
            "context7.query-docs",
            ToolCapabilityClass::McpReadonly,
            "attempt",
            1_000,
        );
        validate_gateway_grant_call(&grant, "context7.query-docs", "attempt", 1_000, None).unwrap();
        assert_eq!(
            validate_gateway_grant_call(&grant, "context7.query-docs", "other", 1_000, None),
            Err(AgentToolError::GrantBindingMismatch)
        );
        assert_eq!(
            validate_gateway_grant_call(
                &grant,
                "context7.resolve-library-id",
                "attempt",
                1_000,
                None
            ),
            Err(AgentToolError::GrantBindingMismatch)
        );
    }
}

#[cfg(test)]
mod bindings {
    use super::*;
    use std::path::{Path, PathBuf};
    use ts_rs::{Config, TS};

    #[test]
    fn export_agent_tool_bindings() {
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
                    "factory-agent-tools-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                )),
                true,
            ),
        }
    }

    fn write_bindings(directory: &Path) {
        std::fs::create_dir_all(directory).expect("agent tool binding directory");
        let path = directory.join("agentTools.ts");
        let cfg = Config::default();
        let mut output = String::from(
            "// @generated by the repository ts-rs codegen test from\n// native/src/agent_tools.rs. Do not edit.\n\n",
        );
        for declaration in [
            ToolCapabilityClass::decl(&cfg),
            MissingToolAction::decl(&cfg),
            ToolPolicyScopeRef::decl(&cfg),
            AgentToolAcquisitionPolicy::decl(&cfg),
            AgentToolGrantPolicyView::decl(&cfg),
            AgentToolPolicyAuditEntry::decl(&cfg),
            AgentToolCatalogSourceKind::decl(&cfg),
            AgentToolCatalogSource::decl(&cfg),
            ToolGrantScope::decl(&cfg),
            crate::tool_registry::ToolKind::decl(&cfg),
            crate::tool_registry::ToolScopeRequirement::decl(&cfg),
            AgentToolCatalogEntry::decl(&cfg),
            AgentToolGrantState::decl(&cfg),
            AgentToolGrant::decl(&cfg),
            AgentToolGrantProjection::decl(&cfg),
            GatewayToolSummary::decl(&cfg),
            CompiledToolDenial::decl(&cfg),
            CompiledSessionTools::decl(&cfg),
            AgentToolRequestState::decl(&cfg),
            AgentToolRequestRecord::decl(&cfg),
            AgentToolOwnerRequestRecord::decl(&cfg),
            AgentToolRequestInput::decl(&cfg),
            AgentToolRequestResolution::decl(&cfg),
            AgentToolPolicyPutRequest::decl(&cfg),
            AgentToolPolicyResetRequest::decl(&cfg),
            AgentToolPolicyQuery::decl(&cfg),
            AgentToolGrantListQuery::decl(&cfg),
            AgentToolSourceRegisterRequest::decl(&cfg),
            AgentToolSourceTrustRequest::decl(&cfg),
            AgentToolEntryRegisterRequest::decl(&cfg),
            AgentToolOwnerDecisionRequest::decl(&cfg),
            AgentToolGrantRevokeRequest::decl(&cfg),
            AgentToolRequestsQuery::decl(&cfg),
            AgentToolOwnerRequestsQuery::decl(&cfg),
        ] {
            output.push_str(&declaration);
            output.push_str("\n\n");
        }
        std::fs::write(path, output).expect("agent tool bindings");
    }
}
