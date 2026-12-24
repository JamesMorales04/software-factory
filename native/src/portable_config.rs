//! Canonical portable configuration export/import.
//!
//! `agents.routes` is the single model-route source. A reviewer specialization
//! without an override inherits the base `reviewer` route. Execution profiles
//! are policy-only (`operations`, `progress`, `autoStart`, `reviewPolicy`);
//! they carry no role routes and no legacy `semanticReviewer`.
//!
//! Resolution precedence is `env > config > defaults`: a caller supplies the
//! defaults layer, overlays the on-disk config, then applies explicit
//! `FACTORY_AGENT_ROUTE_<ROLE>` / `FACTORY_REVIEWER_ROUTE_<SPECIALIZATION>`
//! overrides (`provider/model` or `provider/model/thinking`). Missing values are
//! never silently invented; the merged result is validated against the mandatory
//! `lead` and `operation_manager` routes.
//!
//! Decision mechanism: `DETERMINISTIC`. This module reads and validates
//! configuration only. It never grants authority, imports work state or imports
//! dynamic skills. Unknown fields are rejected and export JSON is deterministic.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::agent_roles::{
    AgentRoleError, AgentSupervisorPolicy, AgentThinking, MAX_MODEL_CHARS, MAX_PROVIDER_CHARS,
    ReviewerSpecialization,
};
use crate::execution_profile::ExecutionProfileContent;
use crate::provider_catalog;

/// The policy-only execution profile entry shape used by portable configs.
pub type ExecutionProfilePolicy = ExecutionProfileContent;

pub const ROUTE_ENV_PREFIX: &str = "FACTORY_AGENT_ROUTE_";
pub const REVIEWER_ROUTE_ENV_PREFIX: &str = "FACTORY_REVIEWER_ROUTE_";

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum PortableConfigError {
    #[error("invalid portable config JSON: {0}")]
    InvalidJson(String),
    #[error("invalid portable config: {0}")]
    Invalid(String),
    #[error("portable config contains an unknown field: {0}")]
    UnknownField(String),
    #[error("a lead route is required")]
    LeadRouteRequired,
    #[error("a route is required for role {0}")]
    RoleRouteMissing(String),
    #[error("execution profile is invalid: {0}")]
    Profile(String),
    #[error(transparent)]
    SupervisorPolicy(#[from] AgentRoleError),
}

impl PortableConfigError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidJson(_) | Self::Invalid(_) | Self::Profile(_) => "PORTABLE_CONFIG_INVALID",
            Self::UnknownField(_) => "PORTABLE_CONFIG_UNKNOWN_FIELD",
            Self::LeadRouteRequired => "LEAD_ROUTE_REQUIRED",
            Self::RoleRouteMissing(_) => "ROLE_ROUTE_MISSING",
            Self::SupervisorPolicy(error) => error.code(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRouteConfig {
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
}

impl AgentRouteConfig {
    fn validate(&self, field: &str) -> Result<(), PortableConfigError> {
        validate_provider(&format!("{field}.provider"), &self.provider)?;
        validate_model(&format!("{field}.model"), &self.model)?;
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

    fn validate(&self) -> Result<(), PortableConfigError> {
        validate_provider("reviewer.provider", &self.provider)?;
        validate_model("reviewer.model", &self.model)?;
        for (specialization, route) in &self.specialization_overrides {
            route.validate(&format!(
                "reviewer.specializationOverrides.{}",
                specialization.as_str()
            ))?;
        }
        Ok(())
    }
}

/// The canonical route table. All ten roles are present in a complete config.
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
    pub fn validate(&self) -> Result<(), PortableConfigError> {
        if self.lead.is_none() {
            return Err(PortableConfigError::LeadRouteRequired);
        }
        for (role, route) in self.role_routes() {
            let Some(route) = route else {
                return Err(PortableConfigError::RoleRouteMissing(role.to_owned()));
            };
            route.validate(role)?;
        }
        self.reviewer
            .as_ref()
            .ok_or_else(|| PortableConfigError::RoleRouteMissing("reviewer".into()))?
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsConfig {
    pub routes: AgentRoutesConfig,
}

impl AgentsConfig {
    pub fn validate(&self) -> Result<(), PortableConfigError> {
        self.routes.validate()
    }
}

/// Execution-profile default bindings exported and imported by name.
///
/// Import semantics are replace: the document's bindings become the complete
/// durable default set, and an absent/empty section clears every default.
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
    pub agents: AgentsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supervisor_policy: Option<AgentSupervisorPolicy>,
    #[serde(default)]
    pub execution_profiles: Vec<ExecutionProfilePolicy>,
    #[serde(
        default,
        skip_serializing_if = "ExecutionProfileDefaultsConfig::is_empty"
    )]
    pub execution_profile_defaults: ExecutionProfileDefaultsConfig,
}

impl PortableConfig {
    pub fn validate(&self) -> Result<(), PortableConfigError> {
        self.agents.validate()?;
        if let Some(policy) = &self.supervisor_policy {
            policy.validate()?;
        }
        let mut names = BTreeSet::new();
        for profile in &self.execution_profiles {
            profile
                .validate()
                .map_err(|error| PortableConfigError::Profile(error.to_string()))?;
            if !names.insert(profile.name.clone()) {
                return Err(PortableConfigError::Profile(format!(
                    "duplicate execution profile name {}",
                    profile.name
                )));
            }
        }
        if let Some(global) = &self.execution_profile_defaults.global
            && !names.contains(global)
        {
            return Err(PortableConfigError::Profile(format!(
                "global execution profile default references unknown profile {global}"
            )));
        }
        for (project_id, profile_name) in &self.execution_profile_defaults.projects {
            if project_id.is_empty()
                || project_id.len() > 128
                || project_id.chars().any(char::is_whitespace)
            {
                return Err(PortableConfigError::Invalid(
                    "execution profile default project id is invalid".into(),
                ));
            }
            if !names.contains(profile_name) {
                return Err(PortableConfigError::Profile(format!(
                    "project execution profile default references unknown profile {profile_name}"
                )));
            }
        }
        Ok(())
    }

    /// Deterministic canonical JSON export: fixed struct order, reviewer
    /// specialization overrides ordered by specialization, stable two-space
    /// indentation and a trailing newline.
    pub fn export_json(&self) -> Result<String, PortableConfigError> {
        self.validate()?;
        let mut raw = serde_json::to_string_pretty(self)
            .map_err(|error| PortableConfigError::Invalid(error.to_string()))?;
        raw.push('\n');
        Ok(raw)
    }

    pub fn to_json(&self) -> Result<String, PortableConfigError> {
        self.export_json()
    }

    pub fn import_json(raw: &str) -> Result<Self, PortableConfigError> {
        let value: Self = serde_json::from_str(raw).map_err(map_serde_error)?;
        value.validate()?;
        Ok(value)
    }

    pub fn from_json(raw: &str) -> Result<Self, PortableConfigError> {
        Self::import_json(raw)
    }

    /// Resolve `env > config > defaults` for route configuration. The merged
    /// result is validated, including the mandatory lead and operation-manager
    /// routes.
    pub fn resolve_routes(
        defaults: &AgentRoutesConfig,
        config: &AgentRoutesConfig,
        env: &BTreeMap<String, String>,
    ) -> Result<AgentRoutesConfig, PortableConfigError> {
        let mut resolved = defaults.overlay(config);
        apply_route_env_overrides(&mut resolved, env)?;
        resolved.validate()?;
        Ok(resolved)
    }
}

impl AgentRoutesConfig {
    /// Resolve `env > config > defaults` for the route table.
    pub fn resolve(
        defaults: &AgentRoutesConfig,
        config: &AgentRoutesConfig,
        env: &BTreeMap<String, String>,
    ) -> Result<AgentRoutesConfig, PortableConfigError> {
        PortableConfig::resolve_routes(defaults, config, env)
    }
}

fn map_serde_error(error: serde_json::Error) -> PortableConfigError {
    let message = error.to_string();
    if let Some(field) = message
        .strip_prefix("unknown field `")
        .and_then(|rest| rest.split('`').next())
    {
        return PortableConfigError::UnknownField(field.to_owned());
    }
    if let Some(field) = message
        .split("unknown field `")
        .nth(1)
        .and_then(|rest| rest.split('`').next())
    {
        return PortableConfigError::UnknownField(field.to_owned());
    }
    PortableConfigError::InvalidJson(message)
}

fn validate_provider(field: &str, value: &str) -> Result<(), PortableConfigError> {
    if value.is_empty()
        || value.len() > MAX_PROVIDER_CHARS
        || value.trim() != value
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(PortableConfigError::Invalid(format!(
            "{field} must be a bounded non-whitespace provider id"
        )));
    }
    Ok(())
}

fn validate_model(field: &str, value: &str) -> Result<(), PortableConfigError> {
    if value.len() > MAX_MODEL_CHARS {
        return Err(PortableConfigError::Invalid(format!(
            "{field} exceeds the model length bound"
        )));
    }
    provider_catalog::validate_model(value)
        .map_err(|message| PortableConfigError::Invalid(format!("{field}: {message}")))
}

fn apply_route_env_overrides(
    routes: &mut AgentRoutesConfig,
    env: &BTreeMap<String, String>,
) -> Result<(), PortableConfigError> {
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
        let reviewer = routes
            .reviewer
            .as_mut()
            .ok_or(PortableConfigError::RoleRouteMissing("reviewer".into()))?;
        reviewer
            .specialization_overrides
            .insert(specialization, route);
    }
    Ok(())
}

fn parse_env_route(key: &str, raw: &str) -> Result<AgentRouteConfig, PortableConfigError> {
    let mut parts = raw.split('/');
    let Some(provider) = parts.next() else {
        return Err(PortableConfigError::Invalid(format!(
            "{key} must be provider/model or provider/model/thinking"
        )));
    };
    let Some(model) = parts.next() else {
        return Err(PortableConfigError::Invalid(format!(
            "{key} must be provider/model or provider/model/thinking"
        )));
    };
    let thinking = match parts.next() {
        Some(value) => AgentThinking::parse(value).ok_or_else(|| {
            PortableConfigError::Invalid(format!(
                "{key} thinking must be default, low, medium or high"
            ))
        })?,
        None => AgentThinking::Default,
    };
    if parts.next().is_some() {
        return Err(PortableConfigError::Invalid(format!(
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

    fn example_json() -> String {
        std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../factory.example.json"
        ))
        .expect("factory.example.json")
    }

    fn example_config() -> PortableConfig {
        PortableConfig::import_json(&example_json()).expect("valid example config")
    }

    #[test]
    fn example_config_is_valid_and_roundtrips_deterministically() {
        let config = example_config();
        assert_eq!(
            config.agents.routes.route("lead").unwrap().provider,
            "opencode-go"
        );
        assert_eq!(
            config
                .agents
                .routes
                .route("operation_manager")
                .unwrap()
                .model,
            "deepseek-v4.1-flash"
        );
        assert_eq!(
            config.agents.routes.route("lead").unwrap().thinking,
            AgentThinking::Medium
        );
        assert_eq!(
            config
                .agents
                .routes
                .reviewer_route_for(ReviewerSpecialization::Security)
                .unwrap()
                .thinking,
            AgentThinking::High
        );
        assert_eq!(config.execution_profiles.len(), 1);
        assert_eq!(
            config.execution_profiles[0].review_policy.minimum_mode,
            crate::execution_profile::ReviewMode::Independent
        );
        let first = config.export_json().unwrap();
        let imported = PortableConfig::import_json(&first).unwrap();
        assert_eq!(imported, config);
        let second = imported.export_json().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["agents"]["routes"]["lead"]["extra"] = serde_json::json!(true);
        let error = PortableConfig::import_json(&value.to_string()).unwrap_err();
        assert!(
            matches!(error, PortableConfigError::UnknownField(_)),
            "{error:?}"
        );

        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["unsupported"] = serde_json::json!("work state");
        assert!(PortableConfig::import_json(&value.to_string()).is_err());

        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["executionProfiles"][0]["skills"] = serde_json::json!([]);
        assert!(PortableConfig::import_json(&value.to_string()).is_err());
    }

    #[test]
    fn missing_lead_operation_manager_and_other_routes_are_rejected() {
        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["agents"]["routes"]
            .as_object_mut()
            .unwrap()
            .remove("lead");
        let error = PortableConfig::import_json(&value.to_string()).unwrap_err();
        assert_eq!(error.code(), "LEAD_ROUTE_REQUIRED");

        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["agents"]["routes"]
            .as_object_mut()
            .unwrap()
            .remove("operation_manager");
        let error = PortableConfig::import_json(&value.to_string()).unwrap_err();
        assert_eq!(error.code(), "ROLE_ROUTE_MISSING");
        assert!(
            matches!(error, PortableConfigError::RoleRouteMissing(role) if role == "operation_manager")
        );

        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["agents"]["routes"]
            .as_object_mut()
            .unwrap()
            .remove("triage");
        let error = PortableConfig::import_json(&value.to_string()).unwrap_err();
        assert_eq!(error.code(), "ROLE_ROUTE_MISSING");
    }

    #[test]
    fn reviewer_override_inherits_the_base_route() {
        let config = example_config();
        let reviewer = config.agents.routes.reviewer.as_ref().unwrap();
        let functional = reviewer.route_for(ReviewerSpecialization::Functional);
        assert_eq!(functional.provider, reviewer.provider);
        assert_eq!(functional.model, reviewer.model);
        assert_eq!(functional.thinking, AgentThinking::Medium);
        assert_eq!(
            config
                .agents
                .routes
                .reviewer_route_for(ReviewerSpecialization::Functional)
                .unwrap(),
            functional
        );
        let security = reviewer.route_for(ReviewerSpecialization::Security);
        assert_eq!(security.provider, "codex");
        assert_eq!(security.model, "gpt-6-luna");
        assert_eq!(security.thinking, AgentThinking::High);
        assert_eq!(
            config
                .agents
                .routes
                .reviewer_route_for(ReviewerSpecialization::Operability)
                .unwrap(),
            functional
        );
    }

    #[test]
    fn execution_profiles_are_policy_only() {
        let config = example_config();
        let value = serde_json::to_value(&config).unwrap();
        for profile in value["executionProfiles"].as_array().unwrap() {
            for forbidden in ["roles", "semanticReviewer"] {
                assert!(
                    profile.get(forbidden).is_none(),
                    "{forbidden} must be absent"
                );
            }
            assert!(profile["operations"].is_object());
            assert!(profile["progress"].is_object());
            assert!(profile["autoStart"].is_object());
            assert!(profile["reviewPolicy"].is_object());
        }
        assert!(value.get("roles").is_none());
        assert!(value.get("semanticReviewer").is_none());
    }

    #[test]
    fn profile_roles_and_supervisor_enabled_are_rejected() {
        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["executionProfiles"][0]["roles"] = serde_json::json!({"lead": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"}});
        assert!(PortableConfig::import_json(&value.to_string()).is_err());

        let mut value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        value["supervisorPolicy"]["enabled"] = serde_json::json!(true);
        let error = PortableConfig::import_json(&value.to_string()).unwrap_err();
        assert!(
            matches!(error, PortableConfigError::UnknownField(_)),
            "{error:?}"
        );
        assert!(value["supervisorPolicy"].get("enabled").is_some());
    }

    #[test]
    fn env_overrides_config_and_config_overrides_defaults() {
        let defaults = example_config().agents.routes;
        let mut config_value: serde_json::Value = serde_json::from_str(&example_json()).unwrap();
        config_value["agents"]["routes"]["lead"] = serde_json::json!({
            "provider": "opencode",
            "model": "config-model",
            "thinking": "high"
        });
        config_value["agents"]["routes"]["triage"] = serde_json::json!({
            "provider": "opencode",
            "model": "config-triage",
            "thinking": "low"
        });
        let config: AgentRoutesConfig =
            serde_json::from_value(config_value["agents"]["routes"].clone()).unwrap();
        let mut env = BTreeMap::new();
        env.insert(
            "FACTORY_AGENT_ROUTE_LEAD".to_owned(),
            "codex/gpt-6-luna".to_owned(),
        );
        env.insert(
            "FACTORY_REVIEWER_ROUTE_SECURITY".to_owned(),
            "opencode-go/security-model/high".to_owned(),
        );
        let resolved = AgentRoutesConfig::resolve(&defaults, &config, &env).unwrap();
        assert_eq!(resolved.route("lead").unwrap().provider, "codex");
        assert_eq!(resolved.route("lead").unwrap().model, "gpt-6-luna");
        assert_eq!(
            resolved.route("lead").unwrap().thinking,
            AgentThinking::Default
        );
        assert_eq!(resolved.route("triage").unwrap().model, "config-triage");
        assert_eq!(
            resolved.route("triage").unwrap().thinking,
            AgentThinking::Low
        );
        assert_eq!(
            resolved.route("planner").unwrap().model,
            defaults.route("planner").unwrap().model
        );
        let env_security = resolved
            .reviewer_route_for(ReviewerSpecialization::Security)
            .unwrap();
        assert_eq!(env_security.model, "security-model");
        assert_eq!(env_security.thinking, AgentThinking::High);
        assert_eq!(
            resolved
                .reviewer_route_for(ReviewerSpecialization::Functional)
                .unwrap()
                .model,
            defaults.reviewer.as_ref().unwrap().model
        );
    }
}
