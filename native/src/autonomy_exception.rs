//! Minimal policy-exception domain.
//!
//! This module is pure domain logic: it performs no database, HTTP or model
//! call and grants no authority by itself. It describes one deterministic
//! autonomy exception request, bounds its canonical digest to the exact
//! effect/parameters draft, and evaluates a draft against an autonomy charter
//! envelope. Models may propose a draft; only Core records it and only an
//! explicit authenticated decision transitions it from `PENDING`.
//!
//! Decision mechanisms in this module are `DETERMINISTIC`: canonicalization,
//! digest comparison, envelope classification, status transitions and
//! idempotent decision binding are mechanical facts.

use std::collections::BTreeMap;
use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::autonomy_charter::AutonomyCharter;
use crate::lead::RiskClass;

pub const POLICY_DRAFT_SCHEMA_VERSION: u32 = 1;
pub const MAX_EFFECT_LEN: usize = 200;
pub const MAX_PARAMETER_KEY_LEN: usize = 128;
pub const MAX_PARAMETER_VALUE_LEN: usize = 1_000;
pub const MAX_PARAMETER_COUNT: usize = 128;
pub const MAX_RATIONALE_LEN: usize = 2_000;
pub const MAX_IDENTIFIER_LEN: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutonomyExceptionError {
    Invalid(String),
    DigestMismatch,
    InvalidTransition {
        from: AutonomyExceptionStatus,
        to: AutonomyExceptionStatus,
    },
    Expired,
}

impl fmt::Display for AutonomyExceptionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => write!(formatter, "invalid autonomy exception: {message}"),
            Self::DigestMismatch => {
                formatter.write_str("autonomy exception decision does not match the draft digest")
            }
            Self::InvalidTransition { from, to } => write!(
                formatter,
                "autonomy exception cannot transition from {} to {}",
                from.as_str(),
                to.as_str()
            ),
            Self::Expired => formatter.write_str("autonomy exception has expired"),
        }
    }
}

impl std::error::Error for AutonomyExceptionError {}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_IDENTIFIER_LEN
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn valid_effect(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_EFFECT_LEN
        && value.trim() == value
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.' | ':' | '/')
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AutonomyExceptionKind {
    ReservedAction,
    ExternalEffect,
    OverBudget,
    Ambiguity,
    PolicyOutsideEnvelope,
}

impl AutonomyExceptionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReservedAction => "RESERVED_ACTION",
            Self::ExternalEffect => "EXTERNAL_EFFECT",
            Self::OverBudget => "OVER_BUDGET",
            Self::Ambiguity => "AMBIGUITY",
            Self::PolicyOutsideEnvelope => "POLICY_OUTSIDE_ENVELOPE",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AutonomyExceptionError> {
        match value {
            "RESERVED_ACTION" => Ok(Self::ReservedAction),
            "EXTERNAL_EFFECT" => Ok(Self::ExternalEffect),
            "OVER_BUDGET" => Ok(Self::OverBudget),
            "AMBIGUITY" => Ok(Self::Ambiguity),
            "POLICY_OUTSIDE_ENVELOPE" => Ok(Self::PolicyOutsideEnvelope),
            _ => Err(AutonomyExceptionError::Invalid(
                "unknown autonomy exception kind".into(),
            )),
        }
    }
}

/// Effects that can never be delegated or exempted by a model, budget, timeout
/// or even an approved exception. These remain forbidden regardless of any
/// stored `APPROVED` row; an exception can only authorize bounded reserved,
/// external, within-policy-risk or over-budget effects, never these.
pub const NEVER_DELEGABLE_EFFECTS: &[&str] = &[
    "credentials",
    "secret_access",
    "isolation",
    "production",
    "deployment",
    "destructive_migrations",
    "data_deletion",
    "security_exceptions",
    "policy_changes",
    "scope_widening",
];

pub fn is_never_delegable_effect(effect: &str) -> bool {
    let normalized = effect.trim().to_ascii_lowercase();
    NEVER_DELEGABLE_EFFECTS
        .iter()
        .any(|forbidden| *forbidden == normalized)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AutonomyGateOutcome {
    Allowed,
    ExceptionRequired(AutonomyExceptionKind),
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AutonomyExceptionStatus {
    Pending,
    Approved,
    Denied,
    Expired,
    Cancelled,
}

impl AutonomyExceptionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Approved => "APPROVED",
            Self::Denied => "DENIED",
            Self::Expired => "EXPIRED",
            Self::Cancelled => "CANCELLED",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AutonomyExceptionError> {
        match value {
            "PENDING" => Ok(Self::Pending),
            "APPROVED" => Ok(Self::Approved),
            "DENIED" => Ok(Self::Denied),
            "EXPIRED" => Ok(Self::Expired),
            "CANCELLED" => Ok(Self::Cancelled),
            _ => Err(AutonomyExceptionError::Invalid(
                "unknown autonomy exception status".into(),
            )),
        }
    }

    pub fn is_terminal(self) -> bool {
        !matches!(self, Self::Pending)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AutonomyExceptionDecision {
    Approve,
    Deny,
}

impl AutonomyExceptionDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "APPROVE",
            Self::Deny => "DENY",
        }
    }

    pub fn status(self) -> AutonomyExceptionStatus {
        match self {
            Self::Approve => AutonomyExceptionStatus::Approved,
            Self::Deny => AutonomyExceptionStatus::Denied,
        }
    }
}

/// Minimal action/parameter draft compared against a charter envelope. The
/// digest binds the exact effect, ordered parameters, externality, risk class
/// and optional budget observations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PolicyDraft {
    pub project_id: String,
    pub effect: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, String>,
    #[serde(default)]
    pub external: bool,
    pub risk_class: RiskClass,
    /// Estimated incremental cost. `None` means not estimated here.
    #[serde(default)]
    pub estimated_cost_micros: Option<u64>,
    /// Cost already consumed in the relevant scope. `None` means unknown.
    #[serde(default)]
    pub budget_used_micros: Option<u64>,
}

#[derive(Serialize)]
struct CanonicalPolicyDraft<'a> {
    schema_version: u32,
    project_id: &'a str,
    effect: &'a str,
    parameters: &'a BTreeMap<String, String>,
    external: bool,
    risk_class: RiskClass,
    estimated_cost_micros: Option<u64>,
    budget_used_micros: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EnvelopeDecision {
    Allowed,
    ExceptionRequired(AutonomyExceptionKind),
}

impl PolicyDraft {
    pub fn validate(&self) -> Result<(), AutonomyExceptionError> {
        if !valid_identifier(&self.project_id) {
            return Err(AutonomyExceptionError::Invalid(
                "invalid draft project_id".into(),
            ));
        }
        if !valid_effect(&self.effect) {
            return Err(AutonomyExceptionError::Invalid(
                "invalid draft effect".into(),
            ));
        }
        if self.parameters.len() > MAX_PARAMETER_COUNT {
            return Err(AutonomyExceptionError::Invalid(
                "draft parameters exceed the allowed count".into(),
            ));
        }
        for (key, value) in &self.parameters {
            if !valid_effect(key)
                || key.len() > MAX_PARAMETER_KEY_LEN
                || value.len() > MAX_PARAMETER_VALUE_LEN
                || value.chars().any(char::is_control)
            {
                return Err(AutonomyExceptionError::Invalid(
                    "draft parameters contain an invalid key or value".into(),
                ));
            }
        }
        Ok(())
    }

    /// Canonical SHA-256 over the exact draft content. `parameters` is a
    /// `BTreeMap`, so key order is deterministic and independent of insertion.
    pub fn digest(&self) -> String {
        let canonical = CanonicalPolicyDraft {
            schema_version: POLICY_DRAFT_SCHEMA_VERSION,
            project_id: &self.project_id,
            effect: &self.effect,
            parameters: &self.parameters,
            external: self.external,
            risk_class: self.risk_class,
            estimated_cost_micros: self.estimated_cost_micros,
            budget_used_micros: self.budget_used_micros,
        };
        let bytes = serde_json::to_vec(&canonical).expect("policy draft is serializable");
        sha256_hex(&bytes)
    }

    /// Deterministic envelope comparison. The draft must match the charter's
    /// project and the charter must be active. Reserved actions, unallowed
    /// external effects, disallowed risk classes and known over-budget drafts
    /// require an explicit human exception; `None` budgets are unlimited.
    pub fn evaluate(
        &self,
        charter: &AutonomyCharter,
        allowed_risk_classes: &[RiskClass],
    ) -> Result<EnvelopeDecision, AutonomyExceptionError> {
        self.validate()?;
        if charter.project_id != self.project_id || !charter.active {
            return Ok(EnvelopeDecision::ExceptionRequired(
                AutonomyExceptionKind::PolicyOutsideEnvelope,
            ));
        }
        if charter
            .reserved_actions
            .iter()
            .any(|action| action == &self.effect)
        {
            return Ok(EnvelopeDecision::ExceptionRequired(
                AutonomyExceptionKind::ReservedAction,
            ));
        }
        if self.external {
            let allowed = charter.allowed_external_effects.iter().any(|effect| {
                effect == &self.effect || effect == "external_write" || effect == "*"
            });
            if !allowed {
                return Ok(EnvelopeDecision::ExceptionRequired(
                    AutonomyExceptionKind::ExternalEffect,
                ));
            }
        }
        if !allowed_risk_classes.contains(&self.risk_class) {
            return Ok(EnvelopeDecision::ExceptionRequired(
                AutonomyExceptionKind::PolicyOutsideEnvelope,
            ));
        }
        if let Some(limit) = charter.budgets.max_cost_micros {
            let used = self.budget_used_micros.unwrap_or(0);
            let total = used.saturating_add(self.estimated_cost_micros.unwrap_or(0));
            if used > limit || total > limit {
                return Ok(EnvelopeDecision::ExceptionRequired(
                    AutonomyExceptionKind::OverBudget,
                ));
            }
        }
        Ok(EnvelopeDecision::Allowed)
    }

    /// Policy gate used by real Core flows. Never-delegable effects are
    /// forbidden before any charter exception evaluation, so an approved
    /// exception can never release them. A missing charter allows ordinary
    /// within-policy effects; callers with an explicit reserved-matter signal
    /// pass that classification through the exception lookup instead.
    pub fn evaluate_gate(
        &self,
        charter: Option<&AutonomyCharter>,
        allowed_risk_classes: &[RiskClass],
    ) -> Result<AutonomyGateOutcome, AutonomyExceptionError> {
        self.validate()?;
        if is_never_delegable_effect(&self.effect) {
            return Ok(AutonomyGateOutcome::Forbidden);
        }
        match charter {
            None => Ok(AutonomyGateOutcome::Allowed),
            Some(charter) => match self.evaluate(charter, allowed_risk_classes)? {
                EnvelopeDecision::Allowed => Ok(AutonomyGateOutcome::Allowed),
                EnvelopeDecision::ExceptionRequired(kind) => {
                    Ok(AutonomyGateOutcome::ExceptionRequired(kind))
                }
            },
        }
    }

    pub fn classify_exception(
        &self,
        charter: &AutonomyCharter,
        allowed_risk_classes: &[RiskClass],
    ) -> Result<Option<AutonomyExceptionKind>, AutonomyExceptionError> {
        match self.evaluate(charter, allowed_risk_classes)? {
            EnvelopeDecision::Allowed => Ok(None),
            EnvelopeDecision::ExceptionRequired(kind) => Ok(Some(kind)),
        }
    }
}

/// Pure policy exception record. It stays `PENDING` on creation; no model or
/// automatic fallback can approve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AutonomyException {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub request_id: Option<String>,
    pub kind: AutonomyExceptionKind,
    pub status: AutonomyExceptionStatus,
    pub draft: PolicyDraft,
    pub draft_digest: String,
    pub rationale: String,
    pub created_by: String,
    pub idempotency_key: String,
    pub created_at: String,
    #[serde(default)]
    pub decided_by: Option<String>,
    #[serde(default)]
    pub decided_at: Option<String>,
    #[serde(default)]
    pub decision_reason: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

impl AutonomyException {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        project_id: impl Into<String>,
        request_id: Option<String>,
        kind: AutonomyExceptionKind,
        draft: PolicyDraft,
        rationale: impl Into<String>,
        created_by: impl Into<String>,
        idempotency_key: impl Into<String>,
        created_at: DateTime<Utc>,
        expires_at: Option<DateTime<Utc>>,
    ) -> Result<Self, AutonomyExceptionError> {
        let record = Self {
            id: id.into(),
            project_id: project_id.into(),
            request_id,
            kind,
            status: AutonomyExceptionStatus::Pending,
            draft_digest: draft.digest(),
            draft,
            rationale: rationale.into(),
            created_by: created_by.into(),
            idempotency_key: idempotency_key.into(),
            created_at: created_at.to_rfc3339(),
            decided_by: None,
            decided_at: None,
            decision_reason: None,
            expires_at: expires_at.map(|value| value.to_rfc3339()),
        };
        record.validate()?;
        Ok(record)
    }

    pub fn validate(&self) -> Result<(), AutonomyExceptionError> {
        if !valid_identifier(&self.id) || !valid_identifier(&self.project_id) {
            return Err(AutonomyExceptionError::Invalid(
                "invalid exception identity or project".into(),
            ));
        }
        if self
            .request_id
            .as_deref()
            .is_some_and(|request_id| !valid_identifier(request_id))
        {
            return Err(AutonomyExceptionError::Invalid(
                "invalid exception request_id".into(),
            ));
        }
        self.draft.validate()?;
        if self.draft.project_id != self.project_id {
            return Err(AutonomyExceptionError::Invalid(
                "exception project differs from draft project".into(),
            ));
        }
        if !is_sha256_hex(&self.draft_digest) || self.draft_digest != self.draft.digest() {
            return Err(AutonomyExceptionError::DigestMismatch);
        }
        if self.rationale.trim().is_empty()
            || self.rationale.len() > MAX_RATIONALE_LEN
            || self.rationale.chars().any(char::is_control)
        {
            return Err(AutonomyExceptionError::Invalid(
                "invalid exception rationale".into(),
            ));
        }
        if !valid_identifier(&self.created_by) || !valid_identifier(&self.idempotency_key) {
            return Err(AutonomyExceptionError::Invalid(
                "invalid exception creator or idempotency key".into(),
            ));
        }
        DateTime::parse_from_rfc3339(&self.created_at)
            .map_err(|_| AutonomyExceptionError::Invalid("invalid exception created_at".into()))?;
        if let Some(expires_at) = &self.expires_at {
            DateTime::parse_from_rfc3339(expires_at).map_err(|_| {
                AutonomyExceptionError::Invalid("invalid exception expires_at".into())
            })?;
        }
        match self.status {
            AutonomyExceptionStatus::Pending => {
                if self.decided_by.is_some()
                    || self.decided_at.is_some()
                    || self.decision_reason.is_some()
                {
                    return Err(AutonomyExceptionError::Invalid(
                        "pending exception must not carry a decision".into(),
                    ));
                }
            }
            AutonomyExceptionStatus::Approved | AutonomyExceptionStatus::Denied => {
                if self
                    .decided_by
                    .as_deref()
                    .is_none_or(|actor| !valid_identifier(actor))
                    || self
                        .decided_at
                        .as_deref()
                        .is_none_or(|at| DateTime::parse_from_rfc3339(at).is_err())
                    || self.decision_reason.as_deref().is_none_or(|reason| {
                        reason.trim().is_empty() || reason.len() > MAX_RATIONALE_LEN
                    })
                {
                    return Err(AutonomyExceptionError::Invalid(
                        "decided exception requires actor, timestamp and reason".into(),
                    ));
                }
            }
            AutonomyExceptionStatus::Expired | AutonomyExceptionStatus::Cancelled => {
                if self.decided_by.is_some()
                    || self.decided_at.is_some()
                    || self.decision_reason.is_some()
                {
                    return Err(AutonomyExceptionError::Invalid(
                        "expired or cancelled exception must not carry a decision".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> Result<bool, AutonomyExceptionError> {
        let Some(expires_at) = &self.expires_at else {
            return Ok(false);
        };
        let expires_at = DateTime::parse_from_rfc3339(expires_at)
            .map_err(|_| AutonomyExceptionError::Invalid("invalid exception expires_at".into()))?
            .with_timezone(&Utc);
        Ok(expires_at <= now)
    }

    /// Expire a pending exception exactly once when its optional deadline has
    /// passed. Decided or terminal records are never changed.
    pub fn expire_if_due(&mut self, now: DateTime<Utc>) -> Result<bool, AutonomyExceptionError> {
        if self.status != AutonomyExceptionStatus::Pending {
            return Ok(false);
        }
        if !self.is_expired(now)? {
            return Ok(false);
        }
        self.status = AutonomyExceptionStatus::Expired;
        self.validate()?;
        Ok(true)
    }

    /// True only when this is an approved, unexpired exception for the exact
    /// project, exact request binding (including `None` when project-scoped),
    /// exact canonical draft content/digest and a delegable effect. An
    /// approval for one request, candidate, effect or parameter set can never
    /// authorize another flow.
    pub fn is_active_approval_for(
        &self,
        project_id: &str,
        request_id: Option<&str>,
        draft: &PolicyDraft,
        now: DateTime<Utc>,
    ) -> Result<bool, AutonomyExceptionError> {
        if is_never_delegable_effect(&draft.effect) {
            return Ok(false);
        }
        Ok(self.status == AutonomyExceptionStatus::Approved
            && self.project_id == project_id
            && self.request_id.as_deref() == request_id
            && self.draft == *draft
            && self.draft_digest == draft.digest()
            && !self.is_expired(now)?)
    }

    /// Transition `PENDING` to `APPROVED`/`DENIED`, bound to the exact canonical
    /// draft digest. A stale/foreign digest fails closed. No automatic
    /// approval or model decision is representable by this API.
    pub fn decide(
        &mut self,
        expected_digest: &str,
        decision: AutonomyExceptionDecision,
        actor: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<(), AutonomyExceptionError> {
        if self.status != AutonomyExceptionStatus::Pending {
            return Err(AutonomyExceptionError::InvalidTransition {
                from: self.status,
                to: decision.status(),
            });
        }
        if !is_sha256_hex(expected_digest)
            || expected_digest != self.draft_digest
            || expected_digest != self.draft.digest()
        {
            return Err(AutonomyExceptionError::DigestMismatch);
        }
        if self.is_expired(now)? {
            self.status = AutonomyExceptionStatus::Expired;
            return Err(AutonomyExceptionError::Expired);
        }
        if !valid_identifier(actor)
            || reason.trim().is_empty()
            || reason.len() > MAX_RATIONALE_LEN
            || reason.chars().any(char::is_control)
        {
            return Err(AutonomyExceptionError::Invalid(
                "decision requires a valid actor and reason".into(),
            ));
        }
        let next = decision.status();
        self.status = next;
        self.decided_by = Some(actor.to_owned());
        self.decided_at = Some(now.to_rfc3339());
        self.decision_reason = Some(reason.to_owned());
        self.validate()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy_charter::{AutonomyBudgets, AutonomyCharter};

    fn charter() -> AutonomyCharter {
        AutonomyCharter {
            schema_version: 1,
            project_id: "project-1".into(),
            revision: 1,
            scope_summary: "Bounded autonomous changes".into(),
            excluded_paths: vec!["generated".into()],
            budgets: AutonomyBudgets {
                max_cost_micros: Some(1_000_000),
                max_wall_clock_secs: Some(3_600),
                max_repair_cycles: Some(3),
                max_tool_installs: Some(5),
            },
            allowed_external_effects: vec!["open_pr".into()],
            reserved_actions: vec!["merge".into(), "deploy".into()],
            active: true,
            created_at: "2026-12-22T00:00:00Z".into(),
            content_hash: String::new(),
        }
        .seal()
    }

    fn draft(effect: &str) -> PolicyDraft {
        PolicyDraft {
            project_id: "project-1".into(),
            effect: effect.into(),
            parameters: BTreeMap::from([
                ("branch".into(), "feature".into()),
                ("commit".into(), "a".repeat(40)),
            ]),
            external: false,
            risk_class: RiskClass::R1,
            estimated_cost_micros: Some(100),
            budget_used_micros: Some(0),
        }
    }

    #[test]
    fn draft_digest_is_canonical_and_sensitive_to_effect_and_parameters() {
        let first = draft("local_edit");
        let mut reordered = first.clone();
        reordered.parameters = BTreeMap::from([
            ("commit".into(), "a".repeat(40)),
            ("branch".into(), "feature".into()),
        ]);
        assert_eq!(first.digest(), reordered.digest());
        assert_eq!(first.digest().len(), 64);

        let mut changed = first.clone();
        changed.effect = "different_edit".into();
        assert_ne!(changed.digest(), first.digest());
        changed = first.clone();
        changed.parameters.insert("branch".into(), "other".into());
        assert_ne!(changed.digest(), first.digest());
    }

    #[test]
    fn envelope_comparison_covers_reserved_external_risk_and_optional_budget() {
        let policy = charter();
        let allowed_risks = [RiskClass::R0, RiskClass::R1];
        assert_eq!(
            draft("local_edit")
                .evaluate(&policy, &allowed_risks)
                .unwrap(),
            EnvelopeDecision::Allowed
        );

        let reserved = draft("merge");
        assert_eq!(
            reserved.evaluate(&policy, &allowed_risks).unwrap(),
            EnvelopeDecision::ExceptionRequired(AutonomyExceptionKind::ReservedAction)
        );

        let mut external = draft("push");
        external.external = true;
        assert_eq!(
            external.evaluate(&policy, &allowed_risks).unwrap(),
            EnvelopeDecision::ExceptionRequired(AutonomyExceptionKind::ExternalEffect)
        );
        let mut allowed_external = draft("open_pr");
        allowed_external.external = true;
        assert_eq!(
            allowed_external.evaluate(&policy, &allowed_risks).unwrap(),
            EnvelopeDecision::Allowed
        );

        let mut r2 = draft("local_edit");
        r2.risk_class = RiskClass::R2;
        assert_eq!(
            r2.evaluate(&policy, &allowed_risks).unwrap(),
            EnvelopeDecision::ExceptionRequired(AutonomyExceptionKind::PolicyOutsideEnvelope)
        );

        let mut over = draft("local_edit");
        over.budget_used_micros = Some(999_950);
        over.estimated_cost_micros = Some(100);
        assert_eq!(
            over.evaluate(&policy, &allowed_risks).unwrap(),
            EnvelopeDecision::ExceptionRequired(AutonomyExceptionKind::OverBudget)
        );

        let mut unlimited = charter();
        unlimited.budgets = AutonomyBudgets::unlimited();
        let unlimited = unlimited.seal();
        let mut huge = draft("local_edit");
        huge.budget_used_micros = Some(u64::MAX);
        huge.estimated_cost_micros = Some(u64::MAX);
        assert_eq!(
            huge.evaluate(&unlimited, &allowed_risks).unwrap(),
            EnvelopeDecision::Allowed
        );
    }

    #[test]
    fn decision_is_bound_to_exact_digest_and_never_autoapproves() {
        let now = Utc::now();
        let draft = draft("merge");
        let digest = draft.digest();
        let mut exception = AutonomyException::new(
            "exception-1",
            "project-1",
            Some("request-1".into()),
            AutonomyExceptionKind::ReservedAction,
            draft,
            "merge requires explicit owner decision",
            "operator-token",
            "idem-1",
            now,
            Some(now + chrono::Duration::hours(1)),
        )
        .unwrap();
        assert_eq!(exception.status, AutonomyExceptionStatus::Pending);
        assert!(exception.decided_by.is_none());

        let mut wrong = exception.clone();
        assert_eq!(
            wrong.decide(
                &"0".repeat(64),
                AutonomyExceptionDecision::Approve,
                "owner",
                "wrong digest",
                now
            ),
            Err(AutonomyExceptionError::DigestMismatch)
        );
        assert_eq!(wrong.status, AutonomyExceptionStatus::Pending);

        exception
            .decide(
                &digest,
                AutonomyExceptionDecision::Deny,
                "owner",
                "reserved action denied",
                now,
            )
            .unwrap();
        assert_eq!(exception.status, AutonomyExceptionStatus::Denied);
        assert_eq!(exception.decided_by.as_deref(), Some("owner"));
        assert_eq!(
            exception.decide(
                &digest,
                AutonomyExceptionDecision::Approve,
                "owner",
                "cannot flip",
                now
            ),
            Err(AutonomyExceptionError::InvalidTransition {
                from: AutonomyExceptionStatus::Denied,
                to: AutonomyExceptionStatus::Approved,
            })
        );
    }

    #[test]
    fn expired_pending_exception_cannot_be_approved() {
        let now = Utc::now();
        let draft = draft("deploy");
        let digest = draft.digest();
        let mut exception = AutonomyException::new(
            "exception-2",
            "project-1",
            None,
            AutonomyExceptionKind::ReservedAction,
            draft,
            "deploy requires explicit owner decision",
            "operator-token",
            "idem-2",
            now - chrono::Duration::hours(2),
            Some(now - chrono::Duration::hours(1)),
        )
        .unwrap();
        assert_eq!(
            exception.decide(
                &digest,
                AutonomyExceptionDecision::Approve,
                "owner",
                "too late",
                now
            ),
            Err(AutonomyExceptionError::Expired)
        );
        assert_eq!(exception.status, AutonomyExceptionStatus::Expired);
    }
    #[test]
    fn forbidden_effects_and_active_approval_are_non_transferable() {
        assert!(is_never_delegable_effect("credentials"));
        assert!(is_never_delegable_effect("isolation"));
        assert!(is_never_delegable_effect("deployment"));
        assert!(is_never_delegable_effect("destructive_migrations"));
        assert!(!is_never_delegable_effect("merge_protected_branch"));
        assert!(!is_never_delegable_effect("repair"));

        let policy = charter();
        let risks = [RiskClass::R0, RiskClass::R1];
        let forbidden = draft("credentials");
        assert_eq!(
            forbidden.evaluate_gate(Some(&policy), &risks).unwrap(),
            AutonomyGateOutcome::Forbidden
        );
        assert_eq!(
            forbidden.evaluate_gate(None, &risks).unwrap(),
            AutonomyGateOutcome::Forbidden
        );
        assert_eq!(
            draft("local_edit")
                .evaluate_gate(Some(&policy), &risks)
                .unwrap(),
            AutonomyGateOutcome::Allowed
        );
        assert_eq!(
            draft("merge").evaluate_gate(Some(&policy), &risks).unwrap(),
            AutonomyGateOutcome::ExceptionRequired(AutonomyExceptionKind::ReservedAction)
        );

        let now = Utc::now();
        let merge = draft("merge");
        let mut exception = AutonomyException::new(
            "exception-approval",
            "project-1",
            Some("request-1".into()),
            AutonomyExceptionKind::ReservedAction,
            merge.clone(),
            "merge requires exact approval",
            "local-owner",
            "idem-approval",
            now,
            Some(now + chrono::Duration::hours(1)),
        )
        .unwrap();
        exception
            .decide(
                &merge.digest(),
                AutonomyExceptionDecision::Approve,
                "local-owner",
                "exact merge approved",
                now,
            )
            .unwrap();
        assert!(
            exception
                .is_active_approval_for("project-1", Some("request-1"), &merge, now)
                .unwrap()
        );
        // Different request, project, effect or parameter content cannot reuse it.
        assert!(
            !exception
                .is_active_approval_for("project-1", Some("request-2"), &merge, now)
                .unwrap()
        );
        assert!(
            !exception
                .is_active_approval_for("project-2", Some("request-1"), &merge, now)
                .unwrap()
        );
        let mut changed = merge.clone();
        changed.parameters.insert("branch".into(), "other".into());
        assert!(
            !exception
                .is_active_approval_for("project-1", Some("request-1"), &changed, now)
                .unwrap()
        );
        // Expired approvals can never authorize work.
        let later = now + chrono::Duration::hours(2);
        assert!(
            !exception
                .is_active_approval_for("project-1", Some("request-1"), &merge, later)
                .unwrap()
        );
        // Even an approved row can never release a never-delegable effect.
        let forbidden = draft("credentials");
        let mut forbidden_exception = AutonomyException::new(
            "exception-forbidden",
            "project-1",
            Some("request-1".into()),
            AutonomyExceptionKind::ReservedAction,
            forbidden.clone(),
            "credentials are never delegable",
            "local-owner",
            "idem-forbidden",
            now,
            None,
        )
        .unwrap();
        forbidden_exception
            .decide(
                &forbidden.digest(),
                AutonomyExceptionDecision::Approve,
                "local-owner",
                "should not authorize",
                now,
            )
            .unwrap();
        assert!(
            !forbidden_exception
                .is_active_approval_for("project-1", Some("request-1"), &forbidden, now)
                .unwrap()
        );
    }
}
