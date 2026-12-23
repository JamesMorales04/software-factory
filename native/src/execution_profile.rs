//! Versioned Execution Profile policy domain.
//!
//! A profile is operator policy only: `operations`, `progress`, `autoStart` and
//! `reviewPolicy`. Model routes live exclusively in `agents.routes`
//! (`agent_roles`); a profile carries no role routes, no legacy reviewer route
//! and no productivity caps.
//!
//! Decision mechanisms: policy validation, field bounds, revision identity and
//! content hashing are `DETERMINISTIC`. No model can create, validate or widen a
//! profile.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::agent_roles::ReviewerSpecialization;
use crate::execution_policy::{OperationLimits, ProgressPolicy};
use crate::lead::RiskClass;
use crate::provider_catalog;

pub const MAX_NAME_CHARS: usize = 80;
pub const MAX_DESCRIPTION_CHARS: usize = 500;

/// Technical operation bounds accepted in a profile. These are per-operation
/// and capacity limits, never cumulative Campaign productivity budgets.
pub const MAX_MODEL_REQUEST_TIMEOUT_SECS: u32 = 3_600;
pub const MAX_TOOL_CALL_TIMEOUT_SECS: u32 = 3_600;
pub const MAX_OPERATION_BYTES: u32 = 64 * 1024 * 1024;
pub const MAX_GENERATION_TOKENS: u32 = 1_000_000;
pub const MAX_IN_FLIGHT_OPERATIONS: u32 = 32;
pub const MAX_DIAGNOSE_AFTER_CHECKPOINTS: u32 = 100;
pub const MAX_ESCALATE_AFTER_REPLANS: u32 = 100;
pub const MAX_OBSERVATION_TIMEOUT_SECS: u32 = 3_600;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExecutionProfileError {
    #[error("invalid execution profile: {0}")]
    Invalid(String),
    #[error("unsupported execution profile route: {0}")]
    UnsupportedRoute(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionProfileCategory {
    Budget,
    Balanced,
    Quality,
    Custom,
}

impl ExecutionProfileCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Budget => "BUDGET",
            Self::Balanced => "BALANCED",
            Self::Quality => "QUALITY",
            Self::Custom => "CUSTOM",
        }
    }
}

/// Reviewer execution mode. `INDEPENDENT` requires one session, principal and
/// receipt per required specialization; `COMBINED` uses one session with the
/// required specialization skills and one combined receipt.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewMode {
    Combined,
    Independent,
}

impl ReviewMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Combined => "COMBINED",
            Self::Independent => "INDEPENDENT",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "COMBINED" => Some(Self::Combined),
            "INDEPENDENT" => Some(Self::Independent),
            _ => None,
        }
    }
}

/// Owner policy that may harden the deterministic review floor. It can require
/// more specializations or a stricter mode, never fewer or a weaker mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewPolicy {
    pub minimum_mode: ReviewMode,
    #[serde(default)]
    pub required_specializations: Vec<ReviewerSpecialization>,
}

impl Default for ReviewPolicy {
    fn default() -> Self {
        Self {
            minimum_mode: ReviewMode::Combined,
            required_specializations: Vec::new(),
        }
    }
}

impl ReviewPolicy {
    pub fn validate(&self) -> Result<(), ExecutionProfileError> {
        let mut seen = BTreeSet::new();
        if self
            .required_specializations
            .iter()
            .any(|specialization| !seen.insert(*specialization))
        {
            return Err(ExecutionProfileError::Invalid(
                "reviewPolicy.requiredSpecializations must not contain duplicates".into(),
            ));
        }
        Ok(())
    }

    /// Union the hardened floor into this policy. Mode only moves upward
    /// (`COMBINED` -> `INDEPENDENT`); specializations are only added.
    pub fn harden_with(&mut self, floor: &ReviewPolicy) {
        if floor.minimum_mode > self.minimum_mode {
            self.minimum_mode = floor.minimum_mode;
        }
        for specialization in &floor.required_specializations {
            if !self.required_specializations.contains(specialization) {
                self.required_specializations.push(*specialization);
            }
        }
        self.required_specializations.sort();
    }

    /// True when this policy is at least as strict as `floor` on both mode and
    /// required specialization coverage.
    pub fn satisfies(&self, floor: &ReviewPolicy) -> bool {
        self.minimum_mode >= floor.minimum_mode
            && floor
                .required_specializations
                .iter()
                .all(|specialization| self.required_specializations.contains(specialization))
    }
}

/// The three profile-era execution route labels retained only by the bounded
/// model-gateway factory. They are not a profile field: profiles have no roles.
/// `Reviewer` is the single canonical reviewer role, never a per-specialization
/// role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionRole {
    Lead,
    Implementer,
    Reviewer,
}

impl ExecutionRole {
    pub const ALL: [Self; 3] = [Self::Lead, Self::Implementer, Self::Reviewer];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Implementer => "implementer",
            Self::Reviewer => "reviewer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
}

impl ReasoningEffort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Provider/model route selection used by the bounded model-gateway factory.
/// Request bounds are technical operation limits on the profile, not
/// replenishing role allowances.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecutionRoleRoute {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningEffort>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AutoStartPolicy {
    pub enabled: bool,
    #[serde(default)]
    pub risk_classes: Vec<RiskClass>,
}

/// Execution profile policy content: technical operation limits,
/// deterministic progress supervision, automatic-start policy and owner review
/// hardening. It deliberately carries no roles, routes, turns, attempts,
/// sessions, repair cycles, cumulative role tokens, per-role money or Campaign
/// wall-clock deadline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecutionProfileContent {
    pub name: String,
    pub description: String,
    pub category: ExecutionProfileCategory,
    pub operations: OperationLimits,
    pub progress: ProgressPolicy,
    pub auto_start: AutoStartPolicy,
    #[serde(default)]
    pub review_policy: ReviewPolicy,
}

impl ExecutionProfileContent {
    /// Validate every bounded policy value. Routes are validated in
    /// `agent_roles`; a profile has no route to validate.
    pub fn validate(&self) -> Result<(), ExecutionProfileError> {
        validate_text("name", &self.name, MAX_NAME_CHARS, true)?;
        validate_text(
            "description",
            &self.description,
            MAX_DESCRIPTION_CHARS,
            false,
        )?;
        validate_operation_limits(&self.operations)?;
        validate_progress_policy(&self.progress)?;
        validate_auto_start(&self.auto_start)?;
        self.review_policy.validate()?;
        Ok(())
    }

    /// SHA-256 over the canonical content JSON. Lists that are semantically
    /// sets (risk classes and required reviewer specializations) are sorted so
    /// equivalent policies share one deterministic hash.
    pub fn compute_content_hash(&self) -> String {
        let mut canonical = self.clone();
        canonical.auto_start.risk_classes.sort();
        canonical.review_policy.required_specializations.sort();
        let raw =
            serde_json::to_vec(&canonical).expect("execution profile content is serializable");
        sha256_hex(&raw)
    }

    pub fn validate_and_hash(&self) -> Result<String, ExecutionProfileError> {
        self.validate()?;
        Ok(self.compute_content_hash())
    }
}

/// Models Core can currently substantiate for one provider connection: the
/// configured model and real discovery results. A static seed is never an
/// availability authority. Verified capability-probe models may be added by
/// the DB caller through [`substantiated_models_with_probes`].
pub fn substantiated_models(
    provider: &str,
    configured_model: &str,
    cache: &provider_catalog::ProviderModelCache,
) -> Vec<String> {
    substantiated_models_with_probes(provider, configured_model, cache, &[])
}

/// Same as [`substantiated_models`] plus model IDs backed by real applied
/// capability-probe evidence.
pub fn substantiated_models_with_probes(
    provider: &str,
    configured_model: &str,
    cache: &provider_catalog::ProviderModelCache,
    probed_models: &[String],
) -> Vec<String> {
    let mut models = Vec::new();
    let mut push = |model: &str| {
        if !model.is_empty() && !models.iter().any(|seen: &String| seen == model) {
            models.push(model.to_owned());
        }
    };
    push(configured_model);
    for model in probed_models {
        push(model);
    }
    for model in cache.models(provider) {
        push(model);
    }
    models
}

fn validate_text(
    field: &str,
    value: &str,
    max_chars: usize,
    required: bool,
) -> Result<(), ExecutionProfileError> {
    let chars = value.chars().count();
    if required && chars == 0 {
        return Err(ExecutionProfileError::Invalid(format!(
            "{field} must not be empty"
        )));
    }
    if chars > max_chars {
        return Err(ExecutionProfileError::Invalid(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    if value.trim() != value {
        return Err(ExecutionProfileError::Invalid(format!(
            "{field} must not have surrounding whitespace"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(ExecutionProfileError::Invalid(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(())
}

fn validate_operation_limits(limits: &OperationLimits) -> Result<(), ExecutionProfileError> {
    let checks = [
        (
            "operations.modelRequestTimeoutSecs",
            limits.model_request_timeout_secs.get(),
            MAX_MODEL_REQUEST_TIMEOUT_SECS,
        ),
        (
            "operations.toolCallTimeoutSecs",
            limits.tool_call_timeout_secs.get(),
            MAX_TOOL_CALL_TIMEOUT_SECS,
        ),
        (
            "operations.maxRequestBytes",
            limits.max_request_bytes.get(),
            MAX_OPERATION_BYTES,
        ),
        (
            "operations.maxResponseBytes",
            limits.max_response_bytes.get(),
            MAX_OPERATION_BYTES,
        ),
        (
            "operations.maxGenerationTokens",
            limits.max_generation_tokens.get(),
            MAX_GENERATION_TOKENS,
        ),
        (
            "operations.maxInFlightOperations",
            limits.max_in_flight_operations.get(),
            MAX_IN_FLIGHT_OPERATIONS,
        ),
    ];
    for (field, value, maximum) in checks {
        if value == 0 || value > maximum {
            return Err(ExecutionProfileError::Invalid(format!(
                "{field} must be between 1 and {maximum}"
            )));
        }
    }
    Ok(())
}

fn validate_progress_policy(policy: &ProgressPolicy) -> Result<(), ExecutionProfileError> {
    if !(1..=MAX_DIAGNOSE_AFTER_CHECKPOINTS)
        .contains(&policy.diagnose_after_stagnant_checkpoints.get())
    {
        return Err(ExecutionProfileError::Invalid(format!(
            "progress.diagnoseAfterStagnantCheckpoints must be between 1 and {MAX_DIAGNOSE_AFTER_CHECKPOINTS}"
        )));
    }
    if !(1..=MAX_ESCALATE_AFTER_REPLANS).contains(&policy.escalate_after_unsuccessful_replans.get())
    {
        return Err(ExecutionProfileError::Invalid(format!(
            "progress.escalateAfterUnsuccessfulReplans must be between 1 and {MAX_ESCALATE_AFTER_REPLANS}"
        )));
    }
    if !(1..=MAX_OBSERVATION_TIMEOUT_SECS).contains(&policy.observation_timeout_secs.get()) {
        return Err(ExecutionProfileError::Invalid(format!(
            "progress.observationTimeoutSecs must be between 1 and {MAX_OBSERVATION_TIMEOUT_SECS}"
        )));
    }
    policy
        .autonomy
        .validate()
        .map_err(|reason| ExecutionProfileError::Invalid(format!("progress.autonomy: {reason}")))?;
    Ok(())
}

fn validate_auto_start(policy: &AutoStartPolicy) -> Result<(), ExecutionProfileError> {
    let mut seen = BTreeSet::new();
    if policy.risk_classes.iter().any(|risk| !seen.insert(*risk)) {
        return Err(ExecutionProfileError::Invalid(
            "autoStart.riskClasses must not contain duplicates".into(),
        ));
    }
    if policy.enabled && policy.risk_classes.is_empty() {
        return Err(ExecutionProfileError::Invalid(
            "autoStart.riskClasses must be explicit when auto start is enabled".into(),
        ));
    }
    if !policy.enabled && !policy.risk_classes.is_empty() {
        return Err(ExecutionProfileError::Invalid(
            "autoStart.riskClasses require auto start to be enabled".into(),
        ));
    }
    Ok(())
}

fn sha256_hex(raw: &[u8]) -> String {
    let digest = Sha256::digest(raw);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_policy::ProgressPolicy;
    use std::num::NonZeroU32;

    pub(super) fn operations() -> OperationLimits {
        OperationLimits {
            model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
            tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
            max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
            max_in_flight_operations: NonZeroU32::new(4).unwrap(),
        }
    }

    pub(super) fn progress_policy() -> ProgressPolicy {
        ProgressPolicy {
            diagnose_after_stagnant_checkpoints: NonZeroU32::new(2).unwrap(),
            escalate_after_unsuccessful_replans: NonZeroU32::new(1).unwrap(),
            observation_timeout_secs: NonZeroU32::new(300).unwrap(),
            autonomy: Default::default(),
        }
    }

    pub(super) fn valid_content() -> ExecutionProfileContent {
        ExecutionProfileContent {
            name: "Balanced".into(),
            description: "Policy-only profile".into(),
            category: ExecutionProfileCategory::Balanced,
            operations: operations(),
            progress: progress_policy(),
            auto_start: AutoStartPolicy {
                enabled: false,
                risk_classes: Vec::new(),
            },
            review_policy: ReviewPolicy::default(),
        }
    }

    #[test]
    fn execution_roles_are_canonical_and_have_no_semantic_reviewer() {
        assert_eq!(
            ExecutionRole::ALL.map(ExecutionRole::as_str),
            ["lead", "implementer", "reviewer"]
        );
        assert!(
            !ExecutionRole::ALL
                .iter()
                .any(|role| role.as_str().contains("semantic"))
        );
    }

    #[test]
    fn content_hash_is_canonical_and_content_bound() {
        let content = valid_content();
        let hash = content.validate_and_hash().unwrap();
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, content.compute_content_hash());

        let mut reordered = content.clone();
        reordered.auto_start = AutoStartPolicy {
            enabled: true,
            risk_classes: vec![RiskClass::R1, RiskClass::R0],
        };
        reordered.review_policy = ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: vec![
                ReviewerSpecialization::Security,
                ReviewerSpecialization::Functional,
            ],
        };
        let mut sorted = reordered.clone();
        sorted.auto_start.risk_classes = vec![RiskClass::R0, RiskClass::R1];
        sorted.review_policy.required_specializations = vec![
            ReviewerSpecialization::Functional,
            ReviewerSpecialization::Security,
        ];
        assert_eq!(
            reordered.compute_content_hash(),
            sorted.compute_content_hash()
        );

        let mut changed = content;
        changed.name = "Quality".into();
        assert_ne!(hash, changed.compute_content_hash());
    }

    #[test]
    fn profile_content_has_only_policy_fields() {
        let value = serde_json::to_value(valid_content()).unwrap();
        for forbidden in [
            "roles",
            "semanticReviewer",
            "budgets",
            "maxTurns",
            "maxAttempts",
            "maxSessions",
            "maxRepairCycles",
            "maxWallClockSecs",
            "maxInputTokens",
            "maxOutputTokens",
            "maxCostMicros",
        ] {
            assert!(value.get(forbidden).is_none(), "{forbidden} must be absent");
        }
        assert!(value["operations"]["toolCallTimeoutSecs"].is_number());
        assert!(value["progress"]["diagnoseAfterStagnantCheckpoints"].is_number());
        assert!(value["reviewPolicy"]["minimumMode"].is_string());
        assert!(value.get("schemaVersion").is_none());
    }

    #[test]
    fn bounds_auto_start_and_review_policy_are_strict() {
        let mut content = valid_content();
        content.operations.max_in_flight_operations =
            NonZeroU32::new(MAX_IN_FLIGHT_OPERATIONS + 1).unwrap();
        assert!(content.validate().is_err());

        let mut content = valid_content();
        content.operations.max_generation_tokens =
            NonZeroU32::new(MAX_GENERATION_TOKENS + 1).unwrap();
        assert!(content.validate().is_err());

        let mut content = valid_content();
        content.progress.diagnose_after_stagnant_checkpoints =
            NonZeroU32::new(MAX_DIAGNOSE_AFTER_CHECKPOINTS + 1).unwrap();
        assert!(content.validate().is_err());

        let mut content = valid_content();
        content.auto_start = AutoStartPolicy {
            enabled: true,
            risk_classes: Vec::new(),
        };
        assert!(content.validate().is_err());

        let mut content = valid_content();
        content.auto_start = AutoStartPolicy {
            enabled: false,
            risk_classes: vec![RiskClass::R0],
        };
        assert!(content.validate().is_err());

        let mut content = valid_content();
        content.review_policy = ReviewPolicy {
            minimum_mode: ReviewMode::Independent,
            required_specializations: vec![
                ReviewerSpecialization::Security,
                ReviewerSpecialization::Security,
            ],
        };
        assert!(content.validate().is_err());
    }

    #[test]
    fn review_policy_only_hardens() {
        let mut policy = ReviewPolicy::default();
        policy.harden_with(&ReviewPolicy {
            minimum_mode: ReviewMode::Independent,
            required_specializations: vec![ReviewerSpecialization::Security],
        });
        assert_eq!(policy.minimum_mode, ReviewMode::Independent);
        assert_eq!(
            policy.required_specializations,
            vec![ReviewerSpecialization::Security]
        );
        assert!(policy.satisfies(&ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: vec![ReviewerSpecialization::Security],
        }));
        assert!(!ReviewPolicy::default().satisfies(&policy));
    }

    #[test]
    fn substantiated_models_merge_configured_discovery_and_probe_evidence() {
        let mut cache = provider_catalog::ProviderModelCache::default();
        cache.record(provider_catalog::ProviderModelCatalogEntry {
            provider: "opencode-go".into(),
            status: provider_catalog::ProviderDiscoveryStatus::Available,
            source: provider_catalog::ProviderCatalogSource::OpenCodeGoCatalogUrl,
            catalog_url: Some("https://opencode.ai/inference/go/v1/models".into()),
            models: vec!["discovered-model".into(), "deepseek-v4.1-flash".into()],
            detail: "ok".into(),
            discovered_at: "2026-10-28T00:00:00Z".into(),
            credential_signal: provider_catalog::ProviderCredentialSignal::NotObserved,
            last_known: None,
        });
        let models = substantiated_models("opencode-go", "configured-model", &cache);
        assert_eq!(
            models,
            [
                "configured-model",
                "discovered-model",
                "deepseek-v4.1-flash"
            ]
        );
        assert_eq!(
            substantiated_models("codex", "configured-model", &cache),
            ["configured-model"]
        );
        let with_probe = substantiated_models_with_probes(
            "opencode-go",
            "configured-model",
            &cache,
            &["probed-model".into()],
        );
        assert_eq!(
            with_probe,
            [
                "configured-model",
                "probed-model",
                "discovered-model",
                "deepseek-v4.1-flash"
            ]
        );
        assert!(!models.iter().any(|model| model == "gpt-6-luna"));
    }
}
