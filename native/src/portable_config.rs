//! Portable local configuration (`factory.local.json`) schema and validation.
//!
//! The file contains every durable single-owner configuration value and local
//! secret needed to rebuild an installation: runtime/storage/progress/platform
//! settings, access/Tailscale configuration, providers and credentials,
//! execution profiles and their default, projects/policies/charters, tool
//! policy/catalog/MCP definitions, agent role routes and integrations.
//!
//! It never contains work state (Campaigns, Runs, Attempts, candidates,
//! receipts, events/audit, workspaces, sessions). The local Owner model keeps
//! secrets in clear locally; the file is ignored by Git and written atomically
//! with mode 0600. Legacy schema versions are rejected without conversion.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    agent_roles::{
        AgentSupervisorPolicy, AgentThinking, MAX_MODEL_CHARS, MAX_PROVIDER_CHARS,
        ReviewerSpecialization,
    },
    agent_tools::{
        AgentToolAcquisitionPolicy, AgentToolCatalogEntry, AgentToolCatalogSourceKind,
        ToolCapabilityClass, ToolGrantScope, is_role_slug, is_source_id, is_tool_id, schema_sha256,
        validate_tool_schema,
    },
    autonomy_charter::{AUTONOMY_CHARTER_SCHEMA_VERSION, AutonomyBudgets, AutonomyCharter},
    execution_profile::ExecutionProfileContent,
    lead::{
        DocumentationBaseline, LicensePolicy, ProjectEnvironmentConfig, QualityPolicy,
        validate_repository_paths, validate_taxonomy_tokens,
    },
    manifest_adapters::DependencyPolicy,
    planning::route::PlanningWorkflowPolicy,
    provider_catalog::{
        ModelCatalogStrategy, ProviderConnection, ProviderFundingMetadata, ProviderPricing,
        validate_base_url, validate_model,
    },
    runtime_config::{RuntimeConfig, validate_platforms},
    tool_registry::{ToolKind, ToolScopeRequirement},
};

pub const PORTABLE_CONFIG_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_OFFICE_PORT: u16 = 8893;
pub const LOCAL_CONFIG_FILE_NAME: &str = "factory.local.json";
pub const ROUTE_ENV_PREFIX: &str = "FACTORY_AGENT_ROUTE_";
pub const REVIEWER_ROUTE_ENV_PREFIX: &str = "FACTORY_REVIEWER_ROUTE_";
const MAX_TOKEN_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    code: &'static str,
    message: String,
}

impl ConfigError {
    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "CONFIG_INVALID",
            message: message.into(),
        }
    }

    fn unknown(message: impl Into<String>) -> Self {
        Self {
            code: "CONFIG_UNKNOWN_FIELD",
            message: message.into(),
        }
    }

    fn unsupported(message: impl Into<String>) -> Self {
        Self {
            code: "CONFIG_SCHEMA_UNSUPPORTED",
            message: message.into(),
        }
    }

    fn file(message: impl Into<String>) -> Self {
        Self {
            code: "CONFIG_FILE_INVALID",
            message: message.into(),
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ConfigError {}

fn route_error(code: &'static str, message: impl Into<String>) -> ConfigError {
    ConfigError {
        code,
        message: message.into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessMode {
    Local,
    Tailscale,
}

impl AccessMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Tailscale => "tailscale",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TailscaleConfig {
    pub enabled: bool,
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub trusted_origin: String,
    /// Optional Tailscale auth key. Local single-owner default is interactive
    /// node login; when present it is a clear local secret and never logged.
    #[serde(default)]
    pub auth_key: String,
}

impl Default for TailscaleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hostname: "factory-office".into(),
            trusted_origin: String::new(),
            auth_key: String::new(),
        }
    }
}

impl TailscaleConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.hostname.is_empty() {
            validate_hostname(&self.hostname)?;
        }
        validate_optional_secret("access.tailscale.authKey", &self.auth_key, 512)?;
        if self.trusted_origin.is_empty() {
            if self.enabled {
                return Err(ConfigError::invalid(
                    "access.tailscale.trustedOrigin is required when Tailscale access is enabled",
                ));
            }
            return Ok(());
        }
        validate_tailscale_origin(&self.trusted_origin, &self.hostname)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AccessSection {
    pub mode: AccessMode,
    pub tailscale: TailscaleConfig,
    /// Optional static remote token; not required by default. Bounded clear
    /// local secret, never logged.
    #[serde(default)]
    pub remote_access_token: String,
}

impl Default for AccessSection {
    fn default() -> Self {
        Self {
            mode: AccessMode::Local,
            tailscale: TailscaleConfig::default(),
            remote_access_token: String::new(),
        }
    }
}

impl AccessSection {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.tailscale.validate()?;
        validate_optional_secret("access.remoteAccessToken", &self.remote_access_token, 512)?;
        match self.mode {
            AccessMode::Local => {
                if self.tailscale.enabled {
                    return Err(ConfigError::invalid(
                        "access.mode=local requires access.tailscale.enabled=false",
                    ));
                }
            }
            AccessMode::Tailscale => {
                if !self.tailscale.enabled {
                    return Err(ConfigError::invalid(
                        "access.mode=tailscale requires access.tailscale.enabled=true",
                    ));
                }
                if self.tailscale.hostname.is_empty() || self.tailscale.trusted_origin.is_empty() {
                    return Err(ConfigError::invalid(
                        "access.mode=tailscale requires a hostname and exact trustedOrigin",
                    ));
                }
                validate_tailscale_origin(
                    &self.tailscale.trusted_origin,
                    &self.tailscale.hostname,
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableProvider {
    pub id: String,
    pub adapter: String,
    #[serde(default)]
    pub display_name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub auth_mode: String,
    pub default_model: String,
    #[serde(default)]
    pub models: Vec<String>,
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default = "default_max_turns")]
    pub max_turns: u32,
    #[serde(default = "default_max_input_tokens")]
    pub max_input_tokens: u64,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: u64,
    #[serde(default = "default_max_cost_micros")]
    pub max_cost_micros: u64,
    #[serde(default)]
    pub pricing: ProviderPricing,
    #[serde(default)]
    pub funding: ProviderFundingMetadata,
    #[serde(default)]
    pub catalog: ModelCatalogStrategy,
}

fn default_max_turns() -> u32 {
    4
}
fn default_max_input_tokens() -> u64 {
    60_000
}
fn default_max_output_tokens() -> u64 {
    32_768
}
fn default_max_cost_micros() -> u64 {
    500_000
}

impl PortableProvider {
    pub fn connection(&self) -> ProviderConnection {
        ProviderConnection {
            id: self.id.clone(),
            adapter: self.adapter.clone(),
            display_name: self.display_name.clone(),
            base_url: self.base_url.clone(),
            default_model: self.default_model.clone(),
            models: self.models.clone(),
            enabled: self.enabled,
            is_default: self.is_default,
            auth_mode: self.auth_mode.clone(),
            pricing: self.pricing,
            funding: self.funding.clone(),
            catalog: self.catalog.clone(),
        }
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.connection()
            .validate()
            .map_err(|error| ConfigError::invalid(format!("providers[{}]: {error}", self.id)))?;
        validate_base_url(&self.base_url, true, &[])
            .map_err(|error| ConfigError::invalid(format!("providers[{}]: {error}", self.id)))?;
        if self.max_turns == 0
            || self.max_input_tokens == 0
            || self.max_output_tokens == 0
            || self.max_cost_micros == 0
        {
            return Err(ConfigError::invalid(format!(
                "providers[{}] token bounds must be positive",
                self.id
            )));
        }
        if !self.api_key.is_empty() {
            if self.api_key.len() > 16 * 1024
                || self.api_key.contains('\0')
                || self.api_key.chars().any(|character| character.is_control())
            {
                return Err(ConfigError::invalid(format!(
                    "providers[{}].apiKey is not a bounded local secret",
                    self.id
                )));
            }
        } else if self.enabled {
            return Err(ConfigError::invalid(format!(
                "providers[{}].apiKey is required for an enabled connection",
                self.id
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectSource {
    pub kind: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub default_branch: String,
    #[serde(default)]
    pub base_commit: String,
}

impl ProjectSource {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with_insecure_git(false)
    }

    /// Validate the source URL. `allow_insecure_git` mirrors the explicit
    /// `FACTORY_ALLOW_INSECURE_GIT=1` deployment override used for trusted
    /// local test fixtures and never defaults to true.
    pub fn validate_with_insecure_git(&self, allow_insecure_git: bool) -> Result<(), ConfigError> {
        if !matches!(self.kind.as_str(), "local" | "git" | "github") {
            return Err(ConfigError::invalid(
                "project source.kind must be local, git or github",
            ));
        }
        if self.url.len() > 2_048 || self.url.chars().any(char::is_control) {
            return Err(ConfigError::invalid("project source.url is invalid"));
        }
        if self.kind != "local" && self.url.trim().is_empty() {
            return Err(ConfigError::invalid(
                "git/github project source requires a url",
            ));
        }
        if self.kind == "github" {
            crate::github::repository_coordinates_from_url(&self.url)
                .ok_or_else(|| ConfigError::invalid("github project source url is invalid"))?;
        } else if self.kind == "git" && !self.url.trim().is_empty() {
            let url = reqwest::Url::parse(&self.url)
                .map_err(|_| ConfigError::invalid("project source.url is invalid"))?;
            if !matches!(url.scheme(), "https" | "http")
                || url.host_str().is_none()
                || url.username() != ""
                || url.password().is_some()
            {
                return Err(ConfigError::invalid("project source.url is unsafe"));
            }
            if url.scheme() == "http"
                && !allow_insecure_git
                && !url
                    .host_str()
                    .is_some_and(|host| matches!(host, "127.0.0.1" | "localhost" | "::1"))
            {
                return Err(ConfigError::invalid(
                    "project source.url must use HTTPS outside loopback",
                ));
            }
        }
        if !self.base_commit.is_empty()
            && (self.base_commit.len() != 40
                || !self
                    .base_commit
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(ConfigError::invalid(
                "project source.baseCommit must be a 40-hex commit",
            ));
        }
        if !self.default_branch.is_empty() {
            crate::github::validate_default_branch(&self.default_branch)
                .map_err(|_| ConfigError::invalid("project source.defaultBranch is unsafe"))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableCharterBudgets {
    #[serde(default)]
    pub max_cost_micros: Option<u64>,
    #[serde(default)]
    pub max_wall_clock_secs: Option<u64>,
    #[serde(default)]
    pub max_repair_cycles: Option<u32>,
    #[serde(default)]
    pub max_tool_installs: Option<u32>,
}

impl PortableCharterBudgets {
    fn from_budgets(budgets: &AutonomyBudgets) -> Self {
        Self {
            max_cost_micros: budgets.max_cost_micros,
            max_wall_clock_secs: budgets.max_wall_clock_secs,
            max_repair_cycles: budgets.max_repair_cycles,
            max_tool_installs: budgets.max_tool_installs,
        }
    }

    fn to_budgets(&self) -> AutonomyBudgets {
        AutonomyBudgets {
            max_cost_micros: self.max_cost_micros,
            max_wall_clock_secs: self.max_wall_clock_secs,
            max_repair_cycles: self.max_repair_cycles,
            max_tool_installs: self.max_tool_installs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableCharter {
    pub scope_summary: String,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    #[serde(default)]
    pub allowed_external_effects: Vec<String>,
    #[serde(default)]
    pub reserved_actions: Vec<String>,
    #[serde(default)]
    pub budgets: PortableCharterBudgets,
}

impl PortableCharter {
    pub fn from_charter(charter: &AutonomyCharter) -> Self {
        Self {
            scope_summary: charter.scope_summary.clone(),
            excluded_paths: charter.excluded_paths.clone(),
            allowed_external_effects: charter.allowed_external_effects.clone(),
            reserved_actions: charter.reserved_actions.clone(),
            budgets: PortableCharterBudgets::from_budgets(&charter.budgets),
        }
    }

    pub fn charter(&self, project_id: &str, revision: u32) -> AutonomyCharter {
        self.charter_at(project_id, revision, "1970-01-01T00:00:00Z")
    }

    pub fn charter_at(&self, project_id: &str, revision: u32, created_at: &str) -> AutonomyCharter {
        AutonomyCharter {
            schema_version: AUTONOMY_CHARTER_SCHEMA_VERSION,
            project_id: project_id.to_owned(),
            revision,
            scope_summary: self.scope_summary.clone(),
            excluded_paths: self.excluded_paths.clone(),
            budgets: self.budgets.to_budgets(),
            allowed_external_effects: self.allowed_external_effects.clone(),
            reserved_actions: self.reserved_actions.clone(),
            active: true,
            created_at: created_at.to_owned(),
            content_hash: String::new(),
        }
        .seal()
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        // The charter projection is validated by the same domain type used by
        // Core; a placeholder project id is replaced at import time.
        let charter = self.charter("project-placeholder", 1);
        charter
            .validate()
            .map_err(|error| ConfigError::invalid(format!("project charter: {error}")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableProject {
    /// Optional durable project id. Export preserves it so repeated imports of
    /// the same complete file are idempotent.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub source: ProjectSource,
    #[serde(default)]
    pub repository: String,
    #[serde(default)]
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
    pub documentation_baseline: DocumentationBaseline,
    #[serde(default)]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub planning: PlanningWorkflowPolicy,
    #[serde(default)]
    pub dependencies: DependencyPolicy,
    #[serde(default)]
    pub environment: ProjectEnvironmentConfig,
    #[serde(default)]
    pub charter: Option<PortableCharter>,
}

impl PortableProject {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with_insecure_git(false)
    }

    pub fn validate_with_insecure_git(&self, allow_insecure_git: bool) -> Result<(), ConfigError> {
        if !self.id.is_empty() && !is_bounded_id(&self.id, 200) {
            return Err(ConfigError::invalid(
                "project id must be a bounded identifier",
            ));
        }
        if self.name.trim().is_empty()
            || self.name.chars().count() > crate::project_import::MAX_PROJECT_NAME_CHARS
            || self.name.chars().any(char::is_control)
        {
            return Err(ConfigError::invalid("project name is invalid"));
        }
        self.source.validate_with_insecure_git(allow_insecure_git)?;
        if self.source.kind == "local" && self.repository.trim().is_empty() {
            return Err(ConfigError::invalid(
                "local project requires a repository path",
            ));
        }
        if !self.repository.is_empty()
            && (self.repository.len() > 4_096
                || self.repository.chars().any(char::is_control)
                || !Path::new(&self.repository).is_absolute())
        {
            return Err(ConfigError::invalid(
                "project repository must be an absolute clean path",
            ));
        }
        if !self.allowed_paths.is_empty() {
            validate_repository_paths("allowedPaths", &self.allowed_paths)
                .map_err(|error| ConfigError::invalid(error.to_string()))?;
        }
        crate::project_policy::validate_excluded_paths(&self.excluded_paths)
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        validate_taxonomy_tokens("capabilities", &self.capabilities)
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        self.quality_profile
            .validate()
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        self.license_policy
            .validate()
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        self.documentation_baseline
            .validate()
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        validate_platforms(&self.platforms).map_err(ConfigError::invalid)?;
        self.planning.validate().map_err(ConfigError::invalid)?;
        self.dependencies.validate().map_err(ConfigError::invalid)?;
        self.environment
            .validate()
            .map_err(|error| ConfigError::invalid(error.to_string()))?;
        if let Some(charter) = &self.charter {
            charter.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableCatalogSource {
    pub source_id: String,
    pub source_kind: AgentToolCatalogSourceKind,
    pub display_name: String,
    #[serde(default)]
    pub source_uri: String,
    pub trusted: bool,
    #[serde(default)]
    pub reason: String,
}

impl PortableCatalogSource {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !is_source_id(&self.source_id) {
            return Err(ConfigError::invalid("catalog source id is invalid"));
        }
        if self.display_name.trim().is_empty()
            || self.display_name.len() > 128
            || self
                .display_name
                .chars()
                .any(|character| character.is_control())
        {
            return Err(ConfigError::invalid(
                "catalog source displayName is invalid",
            ));
        }
        if self.reason.len() > 2_048 {
            return Err(ConfigError::invalid("catalog source reason is too long"));
        }
        if !self.source_uri.trim().is_empty() {
            let url = reqwest::Url::parse(&self.source_uri)
                .map_err(|_| ConfigError::invalid("catalog source sourceUri is invalid"))?;
            if url.scheme() != "https" || url.host_str().is_none() {
                return Err(ConfigError::invalid(
                    "catalog source sourceUri must be HTTPS",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableCatalogEntry {
    pub tool_id: String,
    pub source_id: String,
    pub capability_class: ToolCapabilityClass,
    pub read_only: bool,
    pub side_effects: bool,
    pub tool_kind: ToolKind,
    pub scope_requirement: ToolScopeRequirement,
    pub schema: Value,
    #[serde(default)]
    pub default_scope: ToolGrantScope,
    pub roles: Vec<String>,
    pub enabled: bool,
}

impl PortableCatalogEntry {
    pub fn validate(&self) -> Result<(), ConfigError> {
        let schema_text = serde_json::to_string(&self.schema)
            .map_err(|_| ConfigError::invalid("catalog entry schema is not serializable"))?;
        if schema_text.len() > 64 * 1024 {
            return Err(ConfigError::invalid("catalog entry schema is too large"));
        }
        validate_tool_schema(&self.schema)
            .map_err(|error| ConfigError::invalid(format!("catalog entry schema: {error}")))?;
        if self.roles.is_empty() || self.roles.len() > 64 {
            return Err(ConfigError::invalid("catalog entry roles are invalid"));
        }
        let mut roles = BTreeSet::new();
        for role in &self.roles {
            if !is_role_slug(role) || !roles.insert(role.as_str()) {
                return Err(ConfigError::invalid("catalog entry role is invalid"));
            }
        }
        let entry = AgentToolCatalogEntry {
            tool_id: self.tool_id.clone(),
            source_id: self.source_id.clone(),
            capability_class: self.capability_class,
            read_only: self.read_only,
            side_effects: self.side_effects,
            schema_json: self.schema.clone(),
            schema_sha256: schema_sha256(&self.schema),
            default_scope: self.default_scope.clone(),
            roles: self.roles.clone(),
            enabled: self.enabled,
            tool_kind: self.tool_kind,
            scope_requirement: self.scope_requirement,
            registered_by: "config".into(),
            registered_at: "1970-01-01T00:00:00Z".into(),
        };
        entry
            .validate()
            .map_err(|error| ConfigError::invalid(format!("catalog entry: {error}")))?;
        if !is_tool_id(&self.tool_id) || !is_source_id(&self.source_id) {
            return Err(ConfigError::invalid("catalog entry identities are invalid"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableMcpServer {
    pub id: String,
    /// `http` (Streamable HTTP) or `stdio`.
    pub transport: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Name of the environment variable holding the bearer token, if any.
    #[serde(default)]
    pub token_env: String,
    /// Optional clear local token secret. Bounded and never logged.
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub allow_loopback_http: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

impl PortableMcpServer {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !is_bounded_id(&self.id, 64) {
            return Err(ConfigError::invalid("mcpServers[].id is invalid"));
        }
        validate_optional_secret("mcpServers[].token", &self.token, MAX_TOKEN_BYTES)?;
        if !self.token_env.is_empty()
            && (self.token_env.len() > 128
                || !self
                    .token_env
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                || self.token_env.as_bytes()[0].is_ascii_digit())
        {
            return Err(ConfigError::invalid(
                "mcpServers[].tokenEnv must be an environment variable name",
            ));
        }
        match self.transport.as_str() {
            "http" => {
                let url = reqwest::Url::parse(&self.endpoint)
                    .map_err(|_| ConfigError::invalid("mcpServers[].endpoint is invalid"))?;
                if url.host_str().is_none()
                    || url.username() != ""
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(ConfigError::invalid(
                        "mcpServers[].endpoint must be a clean URL",
                    ));
                }
                let loopback = url
                    .host_str()
                    .is_some_and(|host| matches!(host, "127.0.0.1" | "localhost" | "::1"));
                if url.scheme() != "https"
                    && !(url.scheme() == "http" && loopback && self.allow_loopback_http)
                {
                    return Err(ConfigError::invalid(
                        "MCP HTTP endpoint must be HTTPS (loopback HTTP is explicit test-only)",
                    ));
                }
                if self.endpoint.len() > 2_048 {
                    return Err(ConfigError::invalid("mcpServers[].endpoint is too long"));
                }
            }
            "stdio" => {
                if self.command.is_empty()
                    || self.command.len() > 64
                    || self
                        .command
                        .iter()
                        .any(|part| part.is_empty() || part.len() > 2_048 || part.contains('\0'))
                {
                    return Err(ConfigError::invalid("mcpServers[].command is invalid"));
                }
            }
            _ => {
                return Err(ConfigError::invalid(
                    "mcpServers[].transport must be http or stdio",
                ));
            }
        }
        if self.env.len() > 64 {
            return Err(ConfigError::invalid("mcpServers[].env is too large"));
        }
        for (key, value) in &self.env {
            if key.is_empty()
                || key.len() > 128
                || !key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                || value.len() > MAX_TOKEN_BYTES
                || value.contains('\0')
            {
                return Err(ConfigError::invalid("mcpServers[].env entry is invalid"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ToolsSection {
    pub acquisition_policy: AgentToolAcquisitionPolicy,
    #[serde(default)]
    pub catalog_sources: Vec<PortableCatalogSource>,
    #[serde(default)]
    pub catalog_overrides: Vec<PortableCatalogEntry>,
    #[serde(default)]
    pub mcp_servers: Vec<PortableMcpServer>,
}

impl ToolsSection {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.acquisition_policy
            .validate()
            .map_err(|error| ConfigError::invalid(format!("tools.acquisitionPolicy: {error}")))?;
        let mut sources = BTreeSet::new();
        for source in &self.catalog_sources {
            source.validate()?;
            if !sources.insert(source.source_id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate catalog source: {}",
                    source.source_id
                )));
            }
        }
        let mut tools = BTreeSet::new();
        for entry in &self.catalog_overrides {
            entry.validate()?;
            if !tools.insert(entry.tool_id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate catalog tool: {}",
                    entry.tool_id
                )));
            }
            if !sources.contains(entry.source_id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "catalog tool {} references unknown source {}",
                    entry.tool_id, entry.source_id
                )));
            }
        }
        let mut servers = BTreeSet::new();
        for server in &self.mcp_servers {
            server.validate()?;
            if !servers.insert(server.id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate MCP server id: {}",
                    server.id
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct GitHubIntegration {
    #[serde(default)]
    pub token: String,
    #[serde(default = "default_github_branch")]
    pub default_branch: String,
    #[serde(default)]
    pub login: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub scopes_reported: bool,
    #[serde(default)]
    pub enabled: bool,
}

fn default_github_branch() -> String {
    "main".into()
}

impl Default for GitHubIntegration {
    fn default() -> Self {
        Self {
            token: String::new(),
            default_branch: default_github_branch(),
            login: String::new(),
            scopes: Vec::new(),
            scopes_reported: false,
            enabled: false,
        }
    }
}

impl GitHubIntegration {
    pub fn validate(&self) -> Result<(), ConfigError> {
        crate::github::validate_default_branch(&self.default_branch)
            .map_err(|_| ConfigError::invalid("integrations.github.defaultBranch is unsafe"))?;
        if !self.token.is_empty() {
            if self.token.len() > 512 || !self.token.bytes().all(|byte| byte.is_ascii_graphic()) {
                return Err(ConfigError::invalid(
                    "integrations.github.token is not a bounded printable token",
                ));
            }
        } else if self.enabled {
            return Err(ConfigError::invalid(
                "integrations.github.enabled requires a token",
            ));
        }
        if self.login.len() > 100 || self.login.chars().any(|character| character.is_control()) {
            return Err(ConfigError::invalid("integrations.github.login is invalid"));
        }
        if self.scopes.len() > 50
            || self.scopes.iter().any(|scope| {
                scope.is_empty()
                    || scope.len() > 100
                    || scope.chars().any(|character| character.is_control())
            })
        {
            return Err(ConfigError::invalid(
                "integrations.github.scopes are invalid",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct IntegrationsSection {
    pub github: GitHubIntegration,
    pub tailscale: TailscaleConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRouteConfig {
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
}

impl AgentRouteConfig {
    fn validate(&self, field: &str) -> Result<(), ConfigError> {
        if self.provider.is_empty()
            || self.provider.len() > MAX_PROVIDER_CHARS
            || self.provider.trim() != self.provider
            || self
                .provider
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(ConfigError::invalid(format!(
                "{field}.provider must be a bounded non-whitespace provider id"
            )));
        }
        if self.model.len() > MAX_MODEL_CHARS {
            return Err(ConfigError::invalid(format!(
                "{field}.model exceeds the model length bound"
            )));
        }
        validate_model(&self.model)
            .map_err(|message| ConfigError::invalid(format!("{field}.model: {message}")))?;
        Ok(())
    }
}

/// Reviewer route config with optional per-specialization provider/model
/// overrides. Every specialization without an override inherits the base route.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewerRouteConfig {
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
    #[serde(default)]
    pub specialization_overrides: BTreeMap<ReviewerSpecialization, AgentRouteConfig>,
}

impl ReviewerRouteConfig {
    pub fn base_route(&self) -> AgentRouteConfig {
        AgentRouteConfig {
            provider: self.provider.clone(),
            model: self.model.clone(),
            thinking: self.thinking,
        }
    }

    /// Resolve one reviewer specialization: an explicit override or the base
    /// reviewer route, never a missing or synthesized route.
    pub fn route_for(&self, specialization: ReviewerSpecialization) -> AgentRouteConfig {
        self.specialization_overrides
            .get(&specialization)
            .cloned()
            .unwrap_or_else(|| self.base_route())
    }

    fn validate(&self) -> Result<(), ConfigError> {
        self.base_route().validate("reviewer")?;
        for (specialization, route) in &self.specialization_overrides {
            route.validate(&format!(
                "reviewer.specializationOverrides.{}",
                specialization.as_str()
            ))?;
        }
        Ok(())
    }
}

/// Canonical `agents.routes` table. All ten role entries are required in a
/// complete config; `spec_manager` and `operation_manager` keep their canonical
/// role-slug keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRoutesConfig {
    #[serde(default)]
    pub lead: Option<AgentRouteConfig>,
    #[serde(default)]
    pub triage: Option<AgentRouteConfig>,
    #[serde(default)]
    pub planner: Option<AgentRouteConfig>,
    #[serde(default)]
    pub spec_manager: Option<AgentRouteConfig>,
    #[serde(default)]
    pub explorer: Option<AgentRouteConfig>,
    #[serde(default)]
    pub librarian: Option<AgentRouteConfig>,
    #[serde(default)]
    pub implementer: Option<AgentRouteConfig>,
    #[serde(default)]
    pub repairer: Option<AgentRouteConfig>,
    #[serde(default)]
    pub reviewer: Option<ReviewerRouteConfig>,
    #[serde(default)]
    pub operation_manager: Option<AgentRouteConfig>,
}

impl AgentRoutesConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.lead.is_none() {
            return Err(route_error(
                "LEAD_ROUTE_REQUIRED",
                "a lead route is required",
            ));
        }
        for (role, route) in self.role_routes() {
            let Some(route) = route else {
                return Err(route_error(
                    "ROLE_ROUTE_MISSING",
                    format!("a route is required for role {role}"),
                ));
            };
            route.validate(role)?;
        }
        self.reviewer
            .as_ref()
            .ok_or_else(|| {
                route_error(
                    "ROLE_ROUTE_MISSING",
                    "a route is required for role reviewer",
                )
            })?
            .validate()?;
        Ok(())
    }

    fn role_routes(&self) -> [(&'static str, Option<&AgentRouteConfig>); 9] {
        [
            ("lead", self.lead.as_ref()),
            ("triage", self.triage.as_ref()),
            ("planner", self.planner.as_ref()),
            ("spec_manager", self.spec_manager.as_ref()),
            ("explorer", self.explorer.as_ref()),
            ("librarian", self.librarian.as_ref()),
            ("implementer", self.implementer.as_ref()),
            ("repairer", self.repairer.as_ref()),
            ("operation_manager", self.operation_manager.as_ref()),
        ]
    }

    pub fn route(&self, role: &str) -> Option<&AgentRouteConfig> {
        match role {
            "lead" => self.lead.as_ref(),
            "triage" => self.triage.as_ref(),
            "planner" => self.planner.as_ref(),
            "spec_manager" => self.spec_manager.as_ref(),
            "explorer" => self.explorer.as_ref(),
            "librarian" => self.librarian.as_ref(),
            "implementer" => self.implementer.as_ref(),
            "repairer" => self.repairer.as_ref(),
            "operation_manager" => self.operation_manager.as_ref(),
            _ => None,
        }
    }

    pub fn reviewer_route_for(
        &self,
        specialization: ReviewerSpecialization,
    ) -> Option<AgentRouteConfig> {
        self.reviewer
            .as_ref()
            .map(|reviewer| reviewer.route_for(specialization))
    }

    /// Overlay `overrides` onto `self`: each present field replaces the lower
    /// layer, and reviewer specialization overrides merge per specialization.
    pub fn overlay(&self, overrides: &AgentRoutesConfig) -> AgentRoutesConfig {
        let mut merged = self.clone();
        for (slot, value) in [
            (&mut merged.lead, overrides.lead.clone()),
            (&mut merged.triage, overrides.triage.clone()),
            (&mut merged.planner, overrides.planner.clone()),
            (&mut merged.spec_manager, overrides.spec_manager.clone()),
            (&mut merged.explorer, overrides.explorer.clone()),
            (&mut merged.librarian, overrides.librarian.clone()),
            (&mut merged.implementer, overrides.implementer.clone()),
            (&mut merged.repairer, overrides.repairer.clone()),
            (
                &mut merged.operation_manager,
                overrides.operation_manager.clone(),
            ),
        ] {
            if value.is_some() {
                *slot = value;
            }
        }
        if let Some(reviewer) = &overrides.reviewer {
            match &mut merged.reviewer {
                Some(base) => {
                    base.provider = reviewer.provider.clone();
                    base.model = reviewer.model.clone();
                    base.thinking = reviewer.thinking;
                    for (specialization, route) in &reviewer.specialization_overrides {
                        base.specialization_overrides
                            .insert(*specialization, route.clone());
                    }
                }
                None => merged.reviewer = Some(reviewer.clone()),
            }
        }
        merged
    }

    pub fn resolve(
        defaults: &AgentRoutesConfig,
        config: &AgentRoutesConfig,
        env: &BTreeMap<String, String>,
    ) -> Result<AgentRoutesConfig, ConfigError> {
        PortableConfig::resolve_routes(defaults, config, env)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsConfig {
    pub routes: AgentRoutesConfig,
}

impl AgentsConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        self.routes.validate()
    }
}

/// Execution-profile default bindings exported and imported by profile name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecutionProfileDefaultsConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, String>,
}

impl ExecutionProfileDefaultsConfig {
    pub fn is_empty(&self) -> bool {
        self.global.is_none() && self.projects.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PortableConfig {
    pub schema_version: u32,
    pub runtime: RuntimeConfig,
    pub access: AccessSection,
    pub providers: Vec<PortableProvider>,
    pub agents: AgentsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor_policy: Option<AgentSupervisorPolicy>,
    pub execution_profiles: Vec<ExecutionProfileContent>,
    #[serde(default)]
    pub execution_profile_defaults: ExecutionProfileDefaultsConfig,
    pub projects: Vec<PortableProject>,
    pub tools: ToolsSection,
    pub integrations: IntegrationsSection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigSummary {
    pub schema_version: u32,
    pub providers: usize,
    pub secret_providers: usize,
    pub execution_profiles: usize,
    pub agent_roles: usize,
    pub projects: usize,
    pub projects_with_charters: usize,
    pub catalog_sources: usize,
    pub catalog_entries: usize,
    pub mcp_servers: usize,
    pub mcp_servers_with_secrets: usize,
    pub github_configured: bool,
    pub access_mode: &'static str,
    pub tailscale_enabled: bool,
    pub applied: bool,
}

impl PortableConfig {
    pub fn parse_and_validate(bytes: &[u8]) -> Result<Self, ConfigError> {
        Self::parse_and_validate_with_insecure_git(bytes, false)
    }

    pub fn parse_and_validate_with_insecure_git(
        bytes: &[u8],
        allow_insecure_git: bool,
    ) -> Result<Self, ConfigError> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(ConfigError::invalid("configuration file is too large"));
        }
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|error| ConfigError::invalid(format!("invalid JSON: {error}")))?;
        let object = value
            .as_object()
            .ok_or_else(|| ConfigError::invalid("configuration must be a JSON object"))?;
        if !object.contains_key("schemaVersion") {
            return Err(ConfigError::invalid("schemaVersion is required"));
        }
        let schema_version = object
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .ok_or_else(|| ConfigError::invalid("schemaVersion must be an integer"))?;
        if schema_version != u64::from(PORTABLE_CONFIG_SCHEMA_VERSION) {
            return Err(ConfigError::unsupported(format!(
                "unsupported schemaVersion {schema_version}; expected {PORTABLE_CONFIG_SCHEMA_VERSION}"
            )));
        }
        let config: Self = serde_json::from_value(value).map_err(|error| {
            let text = error.to_string();
            if text.contains("unknown field") {
                ConfigError::unknown(text)
            } else {
                ConfigError::invalid(text)
            }
        })?;
        config.validate_with_insecure_git(allow_insecure_git)?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.validate_with_insecure_git(false)
    }

    pub fn validate_with_insecure_git(&self, allow_insecure_git: bool) -> Result<(), ConfigError> {
        if self.schema_version != PORTABLE_CONFIG_SCHEMA_VERSION {
            return Err(ConfigError::unsupported(format!(
                "unsupported schemaVersion {}; expected {PORTABLE_CONFIG_SCHEMA_VERSION}",
                self.schema_version
            )));
        }
        self.runtime.validate().map_err(ConfigError::invalid)?;
        self.access.validate()?;
        if self.integrations.tailscale != self.access.tailscale {
            return Err(ConfigError::invalid(
                "integrations.tailscale must match access.tailscale",
            ));
        }
        self.integrations.github.validate()?;

        let mut provider_ids = BTreeSet::new();
        let mut default_providers = 0usize;
        for provider in &self.providers {
            provider.validate()?;
            if !provider_ids.insert(provider.id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate provider id: {}",
                    provider.id
                )));
            }
            if provider.is_default {
                default_providers += 1;
            }
        }
        if default_providers > 1 {
            return Err(ConfigError::invalid(
                "at most one provider may be the default",
            ));
        }

        self.agents.validate()?;
        if let Some(policy) = &self.supervisor_policy {
            policy
                .validate()
                .map_err(|error| ConfigError::invalid(format!("supervisorPolicy: {error}")))?;
        }

        let mut profile_names = BTreeSet::new();
        for profile in &self.execution_profiles {
            profile.validate().map_err(|error| {
                ConfigError::invalid(format!("executionProfiles[{}]: {error}", profile.name))
            })?;
            if !profile_names.insert(profile.name.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate execution profile name: {}",
                    profile.name
                )));
            }
        }
        if let Some(global) = &self.execution_profile_defaults.global
            && !profile_names.contains(global.as_str())
        {
            return Err(ConfigError::invalid(
                "executionProfileDefaults.global references an unknown profile",
            ));
        }
        for (project_id, profile_name) in &self.execution_profile_defaults.projects {
            if !is_bounded_id(project_id, 128) {
                return Err(ConfigError::invalid(
                    "executionProfileDefaults.projects contains an invalid project id",
                ));
            }
            if !profile_names.contains(profile_name.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "executionProfileDefaults.projects[{project_id}] references an unknown profile"
                )));
            }
        }

        for (role, route) in self.agents.routes.role_routes() {
            let Some(route) = route else {
                continue;
            };
            if !provider_ids.contains(route.provider.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "agents.routes.{role} references unknown provider {}",
                    route.provider
                )));
            }
        }
        if let Some(reviewer) = &self.agents.routes.reviewer {
            if !provider_ids.contains(reviewer.provider.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "agents.routes.reviewer references unknown provider {}",
                    reviewer.provider
                )));
            }
            for (specialization, route) in &reviewer.specialization_overrides {
                if !provider_ids.contains(route.provider.as_str()) {
                    return Err(ConfigError::invalid(format!(
                        "agents.routes.reviewer.specializationOverrides.{} references unknown provider {}",
                        specialization.as_str(),
                        route.provider
                    )));
                }
            }
        }

        let mut project_ids = BTreeSet::new();
        let mut project_names = BTreeSet::new();
        for project in &self.projects {
            project.validate_with_insecure_git(allow_insecure_git)?;
            if !project.id.is_empty() && !project_ids.insert(project.id.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate project id: {}",
                    project.id
                )));
            }
            if !project_names.insert(project.name.as_str()) {
                return Err(ConfigError::invalid(format!(
                    "duplicate project name: {}",
                    project.name
                )));
            }
        }

        self.tools.validate()?;

        Ok(())
    }

    pub fn to_json_pretty(&self) -> Result<String, ConfigError> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| ConfigError::invalid(format!("cannot encode config: {error}")))?;
        Ok(text + "\n")
    }

    /// Deterministic canonical JSON export: fixed struct order, reviewer
    /// specialization overrides ordered by specialization, stable two-space
    /// indentation and a trailing newline.
    pub fn export_json(&self) -> Result<String, ConfigError> {
        self.to_json_pretty()
    }

    pub fn import_json(raw: &str) -> Result<Self, ConfigError> {
        Self::parse_and_validate(raw.as_bytes())
    }

    pub fn from_json(raw: &str) -> Result<Self, ConfigError> {
        Self::import_json(raw)
    }

    /// Resolve `env > config > defaults` for route configuration. The merged
    /// result is validated, including all ten canonical role routes.
    pub fn resolve_routes(
        defaults: &AgentRoutesConfig,
        config: &AgentRoutesConfig,
        env: &BTreeMap<String, String>,
    ) -> Result<AgentRoutesConfig, ConfigError> {
        let mut resolved = defaults.overlay(config);
        apply_route_env_overrides(&mut resolved, env)?;
        resolved.validate()?;
        Ok(resolved)
    }

    pub fn summary(&self, applied: bool) -> ConfigSummary {
        ConfigSummary {
            schema_version: self.schema_version,
            providers: self.providers.len(),
            secret_providers: self
                .providers
                .iter()
                .filter(|provider| !provider.api_key.is_empty())
                .count(),
            execution_profiles: self.execution_profiles.len(),
            agent_roles: self
                .agents
                .routes
                .role_routes()
                .iter()
                .filter(|(_, route)| route.is_some())
                .count()
                + usize::from(self.agents.routes.reviewer.is_some()),
            projects: self.projects.len(),
            projects_with_charters: self
                .projects
                .iter()
                .filter(|project| project.charter.is_some())
                .count(),
            catalog_sources: self.tools.catalog_sources.len(),
            catalog_entries: self.tools.catalog_overrides.len(),
            mcp_servers: self.tools.mcp_servers.len(),
            mcp_servers_with_secrets: self
                .tools
                .mcp_servers
                .iter()
                .filter(|server| !server.token.is_empty())
                .count(),
            github_configured: !self.integrations.github.token.is_empty(),
            access_mode: self.access.mode.as_str(),
            tailscale_enabled: self.access.tailscale.enabled,
            applied,
        }
    }
}

/// Resolve the configured local file path. Explicit `FACTORY_CONFIG_FILE`
/// wins; otherwise the repository-root `factory.local.json`, then
/// `~/.config/factory/factory.local.json`. Non-existent defaults are optional.
pub fn local_config_path(
    env: &impl Fn(&str) -> Option<String>,
) -> Result<Option<PathBuf>, ConfigError> {
    if let Some(explicit) = env("FACTORY_CONFIG_FILE").filter(|value| !value.trim().is_empty()) {
        let path = PathBuf::from(explicit.trim());
        if !path.is_absolute() {
            return Err(ConfigError::file(
                "FACTORY_CONFIG_FILE must be an absolute path",
            ));
        }
        return Ok(Some(path));
    }
    let cwd = env("FACTORY_CONFIG_DIR")
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    if let Some(directory) = cwd {
        let candidate = directory.join(LOCAL_CONFIG_FILE_NAME);
        if candidate.exists() || candidate.is_symlink() {
            return Ok(Some(candidate));
        }
    }
    if let Some(home) = env("HOME").filter(|value| !value.trim().is_empty()) {
        let candidate = PathBuf::from(home)
            .join(".config")
            .join("factory")
            .join(LOCAL_CONFIG_FILE_NAME);
        if candidate.exists() || candidate.is_symlink() {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

pub fn read_local_config_file(path: &Path) -> Result<PortableConfig, ConfigError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        ConfigError::file(format!("cannot inspect {}: {error}", path.display()))
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(ConfigError::file(
            "local configuration must be a regular non-symlink file",
        ));
    }
    if metadata.len() > 8 * 1024 * 1024 {
        return Err(ConfigError::file("local configuration file is too large"));
    }
    let bytes = fs::read(path)
        .map_err(|error| ConfigError::file(format!("cannot read {}: {error}", path.display())))?;
    PortableConfig::parse_and_validate(&bytes)
}

pub fn load_configured_local_file(
    env: &impl Fn(&str) -> Option<String>,
) -> Result<Option<PortableConfig>, ConfigError> {
    let Some(path) = local_config_path(env)? else {
        return Ok(None);
    };
    if !path.exists() && !path.is_symlink() {
        if env("FACTORY_CONFIG_FILE").is_some() {
            return Err(ConfigError::file(format!(
                "FACTORY_CONFIG_FILE does not exist: {}",
                path.display()
            )));
        }
        return Ok(None);
    }
    read_local_config_file(&path).map(Some)
}

/// Write the portable configuration to a regular file atomically with mode
/// 0600. The temporary file lives in the destination directory and is renamed
/// only after a successful fsync.
pub fn write_local_config_file(path: &Path, config: &PortableConfig) -> Result<(), ConfigError> {
    config.validate()?;
    if path.file_name().is_none() {
        return Err(ConfigError::file("configuration path has no file name"));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|error| {
            ConfigError::file(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.file_type().is_file() => {
            return Err(ConfigError::file(
                "refusing to replace a symlink or non-regular configuration file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(ConfigError::file(format!(
                "cannot inspect {}: {error}",
                path.display()
            )));
        }
    }
    let encoded = config.to_json_pretty()?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporary = parent.join(format!(
        ".{}.tmp-{}-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("config"),
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let write_result = (|| -> Result<(), ConfigError> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .map_err(|error| ConfigError::file(format!("cannot create config temp: {error}")))?;
        file.write_all(encoded.as_bytes())
            .map_err(|error| ConfigError::file(format!("cannot write config: {error}")))?;
        file.sync_all()
            .map_err(|error| ConfigError::file(format!("cannot sync config: {error}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))
                .map_err(|error| ConfigError::file(format!("cannot chmod config: {error}")))?;
        }
        fs::rename(&temporary, path).map_err(|error| {
            ConfigError::file(format!("cannot replace {}: {error}", path.display()))
        })?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result
}

fn is_bounded_id(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value.trim() == value
        && !value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

fn validate_optional_secret(name: &str, value: &str, max: usize) -> Result<(), ConfigError> {
    if value.len() > max
        || value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(ConfigError::invalid(format!(
            "{name} must be a bounded visible token"
        )));
    }
    Ok(())
}

fn validate_hostname(hostname: &str) -> Result<(), ConfigError> {
    if hostname.is_empty() || hostname.len() > 253 || hostname.ends_with('.') {
        return Err(ConfigError::invalid("access.tailscale.hostname is invalid"));
    }
    for label in hostname.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return Err(ConfigError::invalid("access.tailscale.hostname is invalid"));
        }
    }
    Ok(())
}

fn validate_tailscale_origin(origin: &str, hostname: &str) -> Result<(), ConfigError> {
    let url = reqwest::Url::parse(origin).map_err(|_| {
        ConfigError::invalid("Tailscale trustedOrigin must be an exact HTTPS origin")
    })?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.username() != ""
        || url.password().is_some()
        || !(url.path().is_empty() || url.path() == "/")
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ConfigError::invalid(
            "Tailscale trustedOrigin must be an exact HTTPS origin with no path/query/credentials",
        ));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".local") || host.starts_with("127.") {
        return Err(ConfigError::invalid(
            "Tailscale trustedOrigin must be a private HTTPS Serve origin, not loopback",
        ));
    }
    if !hostname.is_empty() {
        let expected_prefix = format!("{hostname}.");
        if host != hostname && !host.starts_with(&expected_prefix) {
            return Err(ConfigError::invalid(
                "Tailscale trustedOrigin host must match access.tailscale.hostname",
            ));
        }
    }
    Ok(())
}

/// Runtime section loaded from the configured local file for the layered
/// `env > config-file > stored > defaults` resolver.
pub fn configured_runtime_from_env() -> Result<Option<RuntimeConfig>, String> {
    match load_configured_local_file(&|name| std::env::var(name).ok()) {
        Ok(config) => Ok(config.map(|config| config.runtime)),
        Err(error) => Err(error.to_string()),
    }
}

/// Resolve access configuration with `env > config-file > stored > defaults`.
/// Environment overrides supported: `FACTORY_TRUSTED_ORIGINS` (exact HTTPS
/// origin, comma-separated first exact entry), `FACTORY_TAILSCALE_ORIGIN`,
/// `FACTORY_TAILSCALE_HOSTNAME`, `FACTORY_TAILSCALE_ENABLED` and
/// `FACTORY_ACCESS_MODE`.
pub fn resolve_access_config(
    stored: Option<&str>,
    configured: Option<&AccessSection>,
    env: &impl Fn(&str) -> Option<String>,
) -> Result<AccessSection, String> {
    let mut access = match configured {
        Some(configured) => configured.clone(),
        None => match stored.map(str::trim).filter(|value| !value.is_empty()) {
            Some(raw) if raw != "{}" => serde_json::from_str::<AccessSection>(raw)
                .map_err(|error| format!("stored access config is invalid: {error}"))?,
            _ => AccessSection::default(),
        },
    };
    if let Some(raw) = env("FACTORY_ACCESS_MODE").filter(|value| !value.trim().is_empty()) {
        access.mode = match raw.trim().to_ascii_lowercase().as_str() {
            "local" => AccessMode::Local,
            "tailscale" => AccessMode::Tailscale,
            _ => return Err("FACTORY_ACCESS_MODE must be local or tailscale".into()),
        };
    }
    if let Some(raw) = env("FACTORY_TAILSCALE_ENABLED").filter(|value| !value.trim().is_empty()) {
        access.tailscale.enabled = match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => return Err("FACTORY_TAILSCALE_ENABLED must be a boolean".into()),
        };
    }
    if let Some(raw) = env("FACTORY_TAILSCALE_HOSTNAME").filter(|value| !value.trim().is_empty()) {
        access.tailscale.hostname = raw.trim().to_owned();
    }
    if let Some(raw) = env("FACTORY_TAILSCALE_ORIGIN").filter(|value| !value.trim().is_empty()) {
        access.tailscale.trusted_origin = raw.trim().to_owned();
    } else if let Some(raw) =
        env("FACTORY_TRUSTED_ORIGINS").filter(|value| !value.trim().is_empty())
        && let Some(first) = raw
            .split(',')
            .map(str::trim)
            .find(|origin| !origin.is_empty())
    {
        access.tailscale.trusted_origin = first.to_owned();
    }
    if access.mode == AccessMode::Local && !access.tailscale.enabled {
        // Keep local direct mode unless an explicit environment override
        // selects Tailscale; validate only configured non-empty origin shapes.
    }
    access.validate().map_err(|error| error.to_string())?;
    Ok(access)
}

static CURRENT_ACCESS: std::sync::OnceLock<std::sync::RwLock<AccessSection>> =
    std::sync::OnceLock::new();

fn current_access_cell() -> &'static std::sync::RwLock<AccessSection> {
    CURRENT_ACCESS.get_or_init(|| std::sync::RwLock::new(AccessSection::default()))
}

/// Install the resolved access configuration for middleware/status use.
pub fn install_runtime_access_config(access: AccessSection) {
    if let Ok(mut guard) = current_access_cell().write() {
        *guard = access;
    }
}

/// Current resolved access configuration. Defaults to local direct mode when
/// Core has not installed a stored configuration.
pub fn current_runtime_access_config() -> AccessSection {
    current_access_cell()
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn apply_route_env_overrides(
    routes: &mut AgentRoutesConfig,
    env: &BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    for role in crate::agent_roles::SEEDED_ROLES {
        if role == "reviewer" {
            continue;
        }
        let key = format!("{ROUTE_ENV_PREFIX}{}", role.to_ascii_uppercase());
        let Some(raw) = env.get(&key) else {
            continue;
        };
        let route = parse_env_route(&key, raw)?;
        match role {
            "lead" => routes.lead = Some(route),
            "triage" => routes.triage = Some(route),
            "planner" => routes.planner = Some(route),
            "spec_manager" => routes.spec_manager = Some(route),
            "explorer" => routes.explorer = Some(route),
            "librarian" => routes.librarian = Some(route),
            "implementer" => routes.implementer = Some(route),
            "repairer" => routes.repairer = Some(route),
            "operation_manager" => routes.operation_manager = Some(route),
            _ => {}
        }
    }
    for specialization in ReviewerSpecialization::ALL {
        let key = format!(
            "{REVIEWER_ROUTE_ENV_PREFIX}{}",
            specialization.as_str().to_ascii_uppercase()
        );
        let Some(raw) = env.get(&key) else {
            continue;
        };
        let route = parse_env_route(&key, raw)?;
        let reviewer = routes.reviewer.as_mut().ok_or_else(|| {
            route_error(
                "ROLE_ROUTE_MISSING",
                "a route is required for role reviewer",
            )
        })?;
        reviewer
            .specialization_overrides
            .insert(specialization, route);
    }
    Ok(())
}

fn parse_env_route(key: &str, raw: &str) -> Result<AgentRouteConfig, ConfigError> {
    let mut parts = raw.split('/');
    let Some(provider) = parts.next() else {
        return Err(ConfigError::invalid(format!(
            "{key} must be provider/model or provider/model/thinking"
        )));
    };
    let Some(model) = parts.next() else {
        return Err(ConfigError::invalid(format!(
            "{key} must be provider/model or provider/model/thinking"
        )));
    };
    let thinking = match parts.next() {
        Some(value) => AgentThinking::parse(value).ok_or_else(|| {
            ConfigError::invalid(format!(
                "{key} thinking must be default, low, medium or high"
            ))
        })?,
        None => AgentThinking::Default,
    };
    if parts.next().is_some() {
        return Err(ConfigError::invalid(format!(
            "{key} must be provider/model or provider/model/thinking"
        )));
    }
    let route = AgentRouteConfig {
        provider: provider.to_owned(),
        model: model.to_owned(),
        thinking,
    };
    route.validate(key)?;
    Ok(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example_bytes() -> Vec<u8> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../factory.example.json"
        ))
        .expect("factory.example.json exists at repository root")
    }

    #[test]
    fn committed_example_parses_and_validates() {
        let config = PortableConfig::parse_and_validate(&example_bytes()).unwrap();
        assert_eq!(config.schema_version, PORTABLE_CONFIG_SCHEMA_VERSION);
        assert_eq!(config.access.mode, AccessMode::Local);
        assert_eq!(config.providers.len(), 2);
        assert_eq!(config.projects.len(), 1);
        let encoded = config.to_json_pretty().unwrap();
        let reparsed = PortableConfig::parse_and_validate(encoded.as_bytes()).unwrap();
        assert_eq!(reparsed, config);
    }

    #[test]
    fn rejects_unknown_fields_versions_and_partial_files() {
        let mut value: Value = serde_json::from_slice(&example_bytes()).unwrap();
        value["unexpected"] = serde_json::json!(true);
        let error =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap_err();
        assert_eq!(error.code(), "CONFIG_UNKNOWN_FIELD");

        let mut value: Value = serde_json::from_slice(&example_bytes()).unwrap();
        value["schemaVersion"] = serde_json::json!(2);
        let error =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap_err();
        assert_eq!(error.code(), "CONFIG_SCHEMA_UNSUPPORTED");

        let mut value: Value = serde_json::from_slice(&example_bytes()).unwrap();
        value.as_object_mut().unwrap().remove("providers");
        let error =
            PortableConfig::parse_and_validate(&serde_json::to_vec(&value).unwrap()).unwrap_err();
        assert_eq!(error.code(), "CONFIG_INVALID");
    }

    #[test]
    fn insecure_git_source_requires_explicit_override() {
        let mut config = PortableConfig::parse_and_validate(&example_bytes()).unwrap();
        config.projects[0].source = ProjectSource {
            kind: "git".into(),
            url: "http://git-fixture:8080/pricing-rs.git".into(),
            default_branch: "main".into(),
            base_commit: String::new(),
        };
        let error = config.validate().unwrap_err();
        assert!(
            error
                .to_string()
                .contains("project source.url must use HTTPS outside loopback")
        );
        let bytes = serde_json::to_vec(&config).unwrap();
        assert!(PortableConfig::parse_and_validate(&bytes).is_err());
        assert!(PortableConfig::parse_and_validate_with_insecure_git(&bytes, true).is_ok());
        config.validate_with_insecure_git(true).unwrap();
    }

    #[test]
    fn validates_tailscale_access_boundary() {
        let mut config = PortableConfig::parse_and_validate(&example_bytes()).unwrap();
        config.access.mode = AccessMode::Tailscale;
        config.access.tailscale.enabled = true;
        config.access.tailscale.trusted_origin.clear();
        config.integrations.tailscale = config.access.tailscale.clone();
        let error = config.validate().unwrap_err();
        assert!(error.to_string().contains("trustedOrigin"));

        config.access.tailscale.trusted_origin = "http://factory-office.tailnet.ts.net".into();
        config.integrations.tailscale = config.access.tailscale.clone();
        assert!(config.validate().is_err());

        config.access.tailscale.trusted_origin = "https://factory-office.tailnet.ts.net".into();
        config.integrations.tailscale = config.access.tailscale.clone();
        config.validate().unwrap();

        config.access.tailscale.trusted_origin =
            "https://factory-office.tailnet.ts.net/extra".into();
        config.integrations.tailscale = config.access.tailscale.clone();
        assert!(config.validate().is_err());
    }

    #[test]
    fn access_resolution_prefers_env_then_config() {
        let configured = AccessSection {
            mode: AccessMode::Tailscale,
            tailscale: TailscaleConfig {
                enabled: true,
                hostname: "factory-office".into(),
                trusted_origin: "https://factory-office.tailnet.ts.net".into(),
                auth_key: String::new(),
            },
            remote_access_token: String::new(),
        };
        let resolved = resolve_access_config(None, Some(&configured), &|name: &str| {
            (name == "FACTORY_TAILSCALE_ORIGIN")
                .then(|| "https://factory-office.other.ts.net".to_owned())
        })
        .unwrap();
        assert_eq!(
            resolved.tailscale.trusted_origin,
            "https://factory-office.other.ts.net"
        );
        assert_eq!(resolved.mode, AccessMode::Tailscale);

        let local = resolve_access_config(None, None, &|_| None).unwrap();
        assert_eq!(local.mode, AccessMode::Local);
        assert!(!local.tailscale.enabled);
    }

    #[test]
    fn atomic_write_is_0600_and_rejects_symlinks() {
        let root =
            std::env::temp_dir().join(format!("factory-config-write-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("factory.local.json");
        let config = PortableConfig::parse_and_validate(&example_bytes()).unwrap();
        write_local_config_file(&path, &config).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert_eq!(read_local_config_file(&path).unwrap(), config);
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            1,
            "no temporary file remains"
        );
        let link = root.join("link.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(write_local_config_file(&link, &config).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
