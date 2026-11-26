//! Read-only operation supervisor: typed finding, intervention proposal, Core
//! decision and deterministic limits.
//!
//! The supervisor observes bounded Core telemetry and proposes exactly one
//! decision. It never mutates campaign state, grants authority, writes an
//! artifact or calls another role. Core applies only what policy permits;
//! `ESCALATE` and `ABORT` always require the Owner, and a `PROPOSAL_ONLY`
//! decision from the Lead principal is rejected.
//!
//! Decision mechanisms: trigger evaluation, limits, dedupe, expiry and owner
//! confirmation are `DETERMINISTIC`; diagnosis is `MODEL`; the combined
//! finding-plus-proposal path is `HYBRID`.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::agent_roles::{
    AgentSupervisorPolicy, SupervisorInterventionAction, SupervisorInterventionActor,
    SupervisorInterventionApplication, SupervisorInterventionMode,
};
use crate::agentic::Assurance;
use crate::lead::RiskClass;

pub const SUPERVISION_FINDING_SCHEMA: &str = "factory.supervision_finding.v1";
pub const INTERVENTION_PROPOSAL_SCHEMA: &str = "factory.intervention_proposal.v1";
pub const MAX_FINDINGS_PER_INTERVENTION: u32 = 3;
pub const MAX_EVIDENCE_REFS_PER_FINDING: usize = 8;
pub const MAX_SUPERVISION_SUMMARY_CHARS: usize = 4_096;
pub const MAX_SUPERVISION_REASON_CHARS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisionTrigger {
    StageTransition,
    HandoffFailure,
    HandoffRejection,
    AttemptFailureThreshold,
    RepeatedRepair,
    ReviewerBlocked,
    NoProgress,
    RiskChange,
    BudgetWarning,
    SpecAmbiguity,
    ProviderFailure,
    Cancellation,
    OwnerMessage,
}

impl SupervisionTrigger {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "STAGE_TRANSITION" => Self::StageTransition,
            "HANDOFF_FAILURE" => Self::HandoffFailure,
            "HANDOFF_REJECTION" => Self::HandoffRejection,
            "ATTEMPT_FAILURE_THRESHOLD" => Self::AttemptFailureThreshold,
            "REPEATED_REPAIR" => Self::RepeatedRepair,
            "REVIEWER_BLOCKED" => Self::ReviewerBlocked,
            "NO_PROGRESS" => Self::NoProgress,
            "RISK_CHANGE" => Self::RiskChange,
            "BUDGET_WARNING" => Self::BudgetWarning,
            "SPEC_AMBIGUITY" => Self::SpecAmbiguity,
            "PROVIDER_FAILURE" => Self::ProviderFailure,
            "CANCELLATION" => Self::Cancellation,
            "OWNER_MESSAGE" => Self::OwnerMessage,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::StageTransition => "STAGE_TRANSITION",
            Self::HandoffFailure => "HANDOFF_FAILURE",
            Self::HandoffRejection => "HANDOFF_REJECTION",
            Self::AttemptFailureThreshold => "ATTEMPT_FAILURE_THRESHOLD",
            Self::RepeatedRepair => "REPEATED_REPAIR",
            Self::ReviewerBlocked => "REVIEWER_BLOCKED",
            Self::NoProgress => "NO_PROGRESS",
            Self::RiskChange => "RISK_CHANGE",
            Self::BudgetWarning => "BUDGET_WARNING",
            Self::SpecAmbiguity => "SPEC_AMBIGUITY",
            Self::ProviderFailure => "PROVIDER_FAILURE",
            Self::Cancellation => "CANCELLATION",
            Self::OwnerMessage => "OWNER_MESSAGE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisionCategory {
    Direction,
    Loop,
    Specification,
    Provider,
    Review,
    Budget,
    Policy,
}

impl SupervisionCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direction => "DIRECTION",
            Self::Loop => "LOOP",
            Self::Specification => "SPECIFICATION",
            Self::Provider => "PROVIDER",
            Self::Review => "REVIEW",
            Self::Budget => "BUDGET",
            Self::Policy => "POLICY",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisionSeverity {
    Info,
    Warning,
    Blocking,
    Critical,
}

impl SupervisionSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Blocking => "BLOCKING",
            Self::Critical => "CRITICAL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InterventionDecision {
    Continue,
    Retry,
    Replan,
    Escalate,
    Pause,
    Abort,
}

impl InterventionDecision {
    pub const ALL: [Self; 6] = [
        Self::Continue,
        Self::Retry,
        Self::Replan,
        Self::Escalate,
        Self::Pause,
        Self::Abort,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Continue => "CONTINUE",
            Self::Retry => "RETRY",
            Self::Replan => "REPLAN",
            Self::Escalate => "ESCALATE",
            Self::Pause => "PAUSE",
            Self::Abort => "ABORT",
        }
    }

    pub fn action(self) -> SupervisorInterventionAction {
        match self {
            Self::Continue => SupervisorInterventionAction::Continue,
            Self::Retry => SupervisorInterventionAction::Retry,
            Self::Replan => SupervisorInterventionAction::Replan,
            Self::Escalate => SupervisorInterventionAction::Escalate,
            Self::Pause => SupervisorInterventionAction::Pause,
            Self::Abort => SupervisorInterventionAction::Abort,
        }
    }

    pub fn requires_owner(self) -> bool {
        matches!(self, Self::Escalate | Self::Abort)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupervisionEvidence {
    pub r#ref: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupervisionFinding {
    pub schema: String,
    pub finding_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub supervisor_session_id: String,
    pub trigger: SupervisionTrigger,
    pub category: SupervisionCategory,
    pub severity: SupervisionSeverity,
    pub summary: String,
    pub evidence_refs: Vec<SupervisionEvidence>,
    pub observed_metrics: serde_json::Value,
    pub hypothesis: String,
    pub confidence: u8,
    pub proposed_intervention_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InterventionProposal {
    pub schema: String,
    pub proposal_id: String,
    pub finding_id: String,
    pub decision: InterventionDecision,
    pub target_role: String,
    pub reason: String,
    pub expected_effect: String,
    pub risk: RiskClass,
    pub requires_owner: bool,
    pub evidence_refs: Vec<SupervisionEvidence>,
    pub expires_at: String,
    pub idempotency_key: String,
    pub created_at: String,
}

/// Transport shape returned by the supervisor model. The two contract schemas
/// remain separate durable records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupervisorModelOutput {
    pub finding: SupervisionFinding,
    pub proposal: Option<InterventionProposal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupervisorEvent {
    pub campaign_id: String,
    pub operation_id: String,
    pub supervisor_session_id: String,
    pub trigger: SupervisionTrigger,
    pub failed_attempts: u32,
    pub repeated_repairs: u32,
    pub reviewer_blocked: u32,
    pub no_progress_percent: u32,
    pub stagnant_checkpoints: u32,
    pub risk_escalated: bool,
    pub budget_warning_percent: u32,
    pub spec_ambiguous: bool,
    pub provider_failures: u32,
    pub cancelled: bool,
    pub owner_message: bool,
    pub dedupe_key: String,
}

impl SupervisorEvent {
    pub fn new(trigger: SupervisionTrigger) -> Self {
        Self {
            campaign_id: String::new(),
            operation_id: String::new(),
            supervisor_session_id: String::new(),
            trigger,
            failed_attempts: 0,
            repeated_repairs: 0,
            reviewer_blocked: 0,
            no_progress_percent: 0,
            stagnant_checkpoints: 0,
            risk_escalated: false,
            budget_warning_percent: 0,
            spec_ambiguous: false,
            provider_failures: 0,
            cancelled: false,
            owner_message: false,
            dedupe_key: String::new(),
        }
    }
}

/// Deterministic trigger evaluation. A trigger that policy does not enable is
/// never a supervisor call, even when the model would have something to say.
pub fn trigger_fires(policy: &AgentSupervisorPolicy, event: &SupervisorEvent) -> bool {
    if !policy.enabled || !policy.triggers.any_active() {
        return false;
    }
    match event.trigger {
        SupervisionTrigger::StageTransition => policy.triggers.stage_transition,
        SupervisionTrigger::HandoffFailure | SupervisionTrigger::HandoffRejection => {
            policy.triggers.stage_transition
        }
        SupervisionTrigger::AttemptFailureThreshold => policy
            .triggers
            .failed_attempts_threshold
            .is_some_and(|threshold| event.failed_attempts >= threshold),
        SupervisionTrigger::RepeatedRepair => policy
            .triggers
            .repair_threshold
            .is_some_and(|threshold| event.repeated_repairs >= threshold),
        SupervisionTrigger::ReviewerBlocked => {
            policy.triggers.reviewer_blocked && event.reviewer_blocked > 0
        }
        SupervisionTrigger::NoProgress => {
            policy
                .triggers
                .no_progress_percent
                .is_some_and(|threshold| event.no_progress_percent >= threshold)
                || event.stagnant_checkpoints
                    >= policy.triggers.no_progress_diagnose_after_checkpoints
        }
        SupervisionTrigger::RiskChange => policy.triggers.risk_change && event.risk_escalated,
        SupervisionTrigger::BudgetWarning => {
            policy.triggers.budget_warning_percent > 0
                && event.budget_warning_percent >= policy.triggers.budget_warning_percent
        }
        SupervisionTrigger::SpecAmbiguity => policy.triggers.spec_ambiguity && event.spec_ambiguous,
        SupervisionTrigger::ProviderFailure => policy
            .triggers
            .provider_failure_threshold
            .is_some_and(|threshold| event.provider_failures >= threshold),
        SupervisionTrigger::Cancellation => event.cancelled && policy.triggers.stage_transition,
        SupervisionTrigger::OwnerMessage => policy.triggers.owner_message && event.owner_message,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorLedger {
    pub interventions: u32,
    pub findings: u32,
    pub last_intervention_at: Option<DateTime<Utc>>,
    pub dedupe: BTreeMap<String, DateTime<Utc>>,
}

impl SupervisorLedger {
    pub fn new() -> Self {
        Self {
            interventions: 0,
            findings: 0,
            last_intervention_at: None,
            dedupe: BTreeMap::new(),
        }
    }
}

impl Default for SupervisorLedger {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SupervisorError {
    #[error("supervisor is disabled")]
    Disabled,
    #[error("the trigger is not enabled or its threshold was not reached")]
    TriggerNotEnabled,
    #[error("the supervisor intervention limit is exhausted")]
    InterventionLimit,
    #[error("the supervisor cooldown is active")]
    Cooldown,
    #[error("an identical finding is inside the dedupe window")]
    Deduplicated,
    #[error("a finding requires at least one resolvable evidence reference")]
    EvidenceRequired,
    #[error("the finding or proposal is malformed: {0}")]
    Invalid(String),
    #[error("the supervisor proposal has expired")]
    Expired,
    #[error("the campaign is terminal")]
    CampaignTerminal,
    #[error("the deterministic no-progress hold cannot be cleared by CONTINUE")]
    NoProgressHold,
    #[error("the Lead cannot decide or apply a supervisor proposal")]
    LeadCannotApply,
    #[error("the Owner must decide this intervention")]
    OwnerRequired,
    #[error("Core cannot apply this decision without an explicit safe-apply permission")]
    ActionRequiresOwner,
    #[error("a replan cannot be accepted without a Planner WorkGraph receipt")]
    PlannerReceiptRequired,
    #[error("the applied transition is not allowed by the supervisor policy")]
    TransitionForbidden,
}

/// Identity/evidence/proposal-shape validation used by verdict recording. It
/// does not evaluate triggers or intervention counters.
pub fn validate_supervision_output(
    policy: &AgentSupervisorPolicy,
    event: &SupervisorEvent,
    output: &SupervisorModelOutput,
    now: DateTime<Utc>,
) -> Result<(), SupervisorError> {
    if !policy.enabled {
        return Err(SupervisorError::Disabled);
    }
    let finding = &output.finding;
    if finding.schema != SUPERVISION_FINDING_SCHEMA
        || finding.finding_id.trim().is_empty()
        || finding.campaign_id != event.campaign_id
        || finding.operation_id != event.operation_id
        || finding.supervisor_session_id != event.supervisor_session_id
        || finding.trigger != event.trigger
        || finding.summary.trim().is_empty()
        || finding.summary.chars().count() > MAX_SUPERVISION_SUMMARY_CHARS
        || finding.hypothesis.chars().count() > MAX_SUPERVISION_SUMMARY_CHARS
        || finding.confidence > 100
    {
        return Err(SupervisorError::Invalid("finding shape".into()));
    }
    if finding.evidence_refs.is_empty()
        || finding.evidence_refs.len() > MAX_EVIDENCE_REFS_PER_FINDING
    {
        return Err(SupervisorError::EvidenceRequired);
    }
    for evidence in &finding.evidence_refs {
        if evidence.r#ref.trim().is_empty() || !is_sha256(&evidence.sha256) {
            return Err(SupervisorError::EvidenceRequired);
        }
    }
    if let Some(proposal) = &output.proposal {
        if proposal.schema != INTERVENTION_PROPOSAL_SCHEMA
            || proposal.proposal_id.trim().is_empty()
            || proposal.finding_id != finding.finding_id
            || proposal.reason.trim().is_empty()
            || proposal.reason.chars().count() > MAX_SUPERVISION_REASON_CHARS
            || proposal.idempotency_key.trim().is_empty()
            || !is_canonical_target(&proposal.target_role)
            || proposal.evidence_refs.is_empty()
            || (proposal.decision == InterventionDecision::Replan
                && proposal.target_role != "planner")
            || (matches!(
                proposal.decision,
                InterventionDecision::Escalate | InterventionDecision::Abort
            ) && proposal.target_role != "owner")
        {
            return Err(SupervisorError::Invalid("proposal shape".into()));
        }
        for evidence in &proposal.evidence_refs {
            if evidence.r#ref.trim().is_empty() || !is_sha256(&evidence.sha256) {
                return Err(SupervisorError::EvidenceRequired);
            }
        }
        if proposal.decision.requires_owner() && !proposal.requires_owner {
            return Err(SupervisorError::Invalid(
                "ESCALATE and ABORT always require the Owner".into(),
            ));
        }
        let expires = DateTime::parse_from_rfc3339(&proposal.expires_at)
            .map_err(|_| SupervisorError::Invalid("proposal expires_at".into()))?
            .with_timezone(&Utc);
        if expires <= now {
            return Err(SupervisorError::Expired);
        }
    }
    Ok(())
}

/// Validate a finding/proposal pair against policy before any record is
/// written. The supervisor's diagnosis is evidence, never authority.
pub fn admit_supervisor_output(
    policy: &AgentSupervisorPolicy,
    event: &SupervisorEvent,
    ledger: &mut SupervisorLedger,
    output: &SupervisorModelOutput,
    now: DateTime<Utc>,
) -> Result<(), SupervisorError> {
    if !policy.enabled {
        return Err(SupervisorError::Disabled);
    }
    if event.campaign_id.trim().is_empty()
        || event.operation_id.trim().is_empty()
        || event.supervisor_session_id.trim().is_empty()
        || event.dedupe_key.trim().is_empty()
    {
        return Err(SupervisorError::Invalid("event identity".into()));
    }
    if !trigger_fires(policy, event) {
        return Err(SupervisorError::TriggerNotEnabled);
    }
    let finding = &output.finding;
    if finding.schema != SUPERVISION_FINDING_SCHEMA
        || finding.finding_id.trim().is_empty()
        || finding.campaign_id != event.campaign_id
        || finding.operation_id != event.operation_id
        || finding.supervisor_session_id != event.supervisor_session_id
        || finding.trigger != event.trigger
        || finding.summary.trim().is_empty()
        || finding.summary.chars().count() > MAX_SUPERVISION_SUMMARY_CHARS
        || finding.hypothesis.chars().count() > MAX_SUPERVISION_SUMMARY_CHARS
        || finding.confidence > 100
    {
        return Err(SupervisorError::Invalid("finding shape".into()));
    }
    if finding.evidence_refs.is_empty()
        || finding.evidence_refs.len() > MAX_EVIDENCE_REFS_PER_FINDING
    {
        return Err(SupervisorError::EvidenceRequired);
    }
    for evidence in &finding.evidence_refs {
        if evidence.r#ref.trim().is_empty() || !is_sha256(&evidence.sha256) {
            return Err(SupervisorError::EvidenceRequired);
        }
    }
    if let Some(proposal) = &output.proposal {
        if proposal.schema != INTERVENTION_PROPOSAL_SCHEMA
            || proposal.proposal_id.trim().is_empty()
            || proposal.finding_id != finding.finding_id
            || proposal.reason.trim().is_empty()
            || proposal.reason.chars().count() > MAX_SUPERVISION_REASON_CHARS
            || proposal.idempotency_key.trim().is_empty()
            || !is_canonical_target(&proposal.target_role)
            || proposal.evidence_refs.is_empty()
            || (proposal.decision == InterventionDecision::Replan
                && proposal.target_role != "planner")
            || (matches!(
                proposal.decision,
                InterventionDecision::Escalate | InterventionDecision::Abort
            ) && proposal.target_role != "owner")
        {
            return Err(SupervisorError::Invalid("proposal shape".into()));
        }
        for evidence in &proposal.evidence_refs {
            if evidence.r#ref.trim().is_empty() || !is_sha256(&evidence.sha256) {
                return Err(SupervisorError::EvidenceRequired);
            }
        }
        if proposal.decision.requires_owner() && !proposal.requires_owner {
            return Err(SupervisorError::Invalid(
                "ESCALATE and ABORT always require the Owner".into(),
            ));
        }
        let expires = DateTime::parse_from_rfc3339(&proposal.expires_at)
            .map_err(|_| SupervisorError::Invalid("proposal expires_at".into()))?
            .with_timezone(&Utc);
        if expires <= now {
            return Err(SupervisorError::Expired);
        }
        if policy.max_interventions_per_campaign == 0
            || ledger.interventions >= policy.max_interventions_per_campaign
        {
            return Err(SupervisorError::InterventionLimit);
        }
        if let Some(last) = ledger.last_intervention_at
            && now < last + chrono::Duration::seconds(i64::from(policy.cooldown_seconds))
        {
            return Err(SupervisorError::Cooldown);
        }
        if let Some(seen) = ledger.dedupe.get(&event.dedupe_key)
            && now < *seen + chrono::Duration::seconds(600)
        {
            return Err(SupervisorError::Deduplicated);
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisionApplyContext {
    pub now: DateTime<Utc>,
    pub policy_revision: u32,
    pub interventions: u32,
    pub last_intervention_at: Option<DateTime<Utc>>,
    pub no_progress_hold: bool,
    pub campaign_terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisionDisposition {
    Applied,
    Rejected,
    Deferred,
    OwnerRequired,
    Expired,
}

impl SupervisionDisposition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "APPLIED",
            Self::Rejected => "REJECTED",
            Self::Deferred => "DEFERRED",
            Self::OwnerRequired => "OWNER_REQUIRED",
            Self::Expired => "EXPIRED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SupervisionDecision {
    pub decision_id: String,
    pub proposal_id: String,
    pub disposition: SupervisionDisposition,
    /// The exact Core transition, never a model claim. `NONE` means no state
    /// mutation (CONTINUE).
    pub applied_transition: String,
    pub policy_revision: u32,
    pub actor: SupervisorDecisionActor,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SupervisorDecisionActor {
    Owner,
    Core,
    Lead,
}

impl SupervisorDecisionActor {
    fn intervention_actor(self) -> SupervisorInterventionActor {
        match self {
            Self::Owner => SupervisorInterventionActor::Owner,
            Self::Core => SupervisorInterventionActor::Core,
            Self::Lead => SupervisorInterventionActor::Lead,
        }
    }
}

/// Apply one proposal. This is the only function that produces a disposition;
/// it is called by Core authority code, never by the supervisor.
pub fn apply_supervisor_proposal(
    policy: &AgentSupervisorPolicy,
    proposal_policy_revision: u32,
    actor: SupervisorDecisionActor,
    proposal: &InterventionProposal,
    context: &SupervisionApplyContext,
) -> Result<SupervisionDecision, SupervisorError> {
    let decision_id = format!("supervision-decision-{}", uuid::Uuid::new_v4());
    let mut record = SupervisionDecision {
        decision_id,
        proposal_id: proposal.proposal_id.clone(),
        disposition: SupervisionDisposition::Rejected,
        applied_transition: "NONE".into(),
        policy_revision: context.policy_revision,
        actor,
        reason: String::new(),
        created_at: context.now.to_rfc3339(),
    };
    let expires = DateTime::parse_from_rfc3339(&proposal.expires_at)
        .map_err(|_| SupervisorError::Invalid("proposal expires_at".into()))?
        .with_timezone(&Utc);
    if proposal_policy_revision != context.policy_revision {
        record.disposition = SupervisionDisposition::Expired;
        record.reason = "the supervisor policy revision changed after the proposal".into();
        return Ok(record);
    }
    if expires <= context.now || context.campaign_terminal {
        record.disposition = SupervisionDisposition::Expired;
        record.reason = "the proposal is stale or the campaign is terminal".into();
        return Ok(record);
    }
    if actor == SupervisorDecisionActor::Lead {
        return Err(SupervisorError::LeadCannotApply);
    }
    if actor == SupervisorDecisionActor::Owner
        && proposal.decision == InterventionDecision::Continue
    {
        record.disposition = SupervisionDisposition::Applied;
        record.applied_transition = "NONE".into();
        record.reason = "the Owner recorded CONTINUE; no state mutation".into();
        return Ok(record);
    }
    if actor == SupervisorDecisionActor::Core && proposal.decision == InterventionDecision::Continue
    {
        // CONTINUE is a finding, not a state transition. It is recorded but
        // never clears a hold and never counts as an applied intervention.
        record.disposition = SupervisionDisposition::Deferred;
        record.reason = "CONTINUE performs no transition".into();
        return Ok(record);
    }
    if proposal.decision.requires_owner() && actor != SupervisorDecisionActor::Owner {
        record.disposition = SupervisionDisposition::OwnerRequired;
        record.reason = "ESCALATE and ABORT always require the Owner".into();
        return Ok(record);
    }
    let application = match crate::agent_roles::authorize_supervisor_intervention(
        policy,
        actor.intervention_actor(),
        proposal.decision.action(),
    ) {
        Ok(application) => application,
        Err(crate::agent_roles::AgentRoleError::SupervisorOwnerDecisionRequired)
        | Err(crate::agent_roles::AgentRoleError::SupervisorActionRequiresOwner) => {
            record.disposition = SupervisionDisposition::OwnerRequired;
            record.reason = "the policy requires an authenticated Owner decision".into();
            return Ok(record);
        }
        Err(crate::agent_roles::AgentRoleError::SupervisorLeadMayNotApply) => {
            return Err(SupervisorError::LeadCannotApply);
        }
        Err(_) => return Err(SupervisorError::TransitionForbidden),
    };
    if actor == SupervisorDecisionActor::Core {
        if context.interventions >= policy.max_interventions_per_campaign {
            return Err(SupervisorError::InterventionLimit);
        }
        if let Some(last) = context.last_intervention_at
            && context.now < last + chrono::Duration::seconds(i64::from(policy.cooldown_seconds))
        {
            return Err(SupervisorError::Cooldown);
        }
    }
    let transition = match proposal.decision {
        InterventionDecision::Continue => "NONE",
        InterventionDecision::Retry => "NEW_ATTEMPT",
        InterventionDecision::Replan => "CREATE_PLANNER_HANDOFF",
        InterventionDecision::Escalate => "OWNER_ESCALATION",
        InterventionDecision::Pause => match (policy.intervention_mode, application) {
            (
                SupervisorInterventionMode::ProposalWithBoundedPause,
                SupervisorInterventionApplication::CoreBoundedPause,
            ) => "PAUSE_NEW_DISPATCH",
            _ => "PAUSE_OWNER_CONFIRMED",
        },
        InterventionDecision::Abort => "ABORT_CAMPAIGN",
    };
    record.disposition = SupervisionDisposition::Applied;
    record.applied_transition = transition.into();
    record.reason = proposal.reason.clone();
    Ok(record)
}

/// A REPLAN only starts a Planner handoff. Accepting a returned WorkGraph loads
/// the durable handoff and its `role_verdicts` row by id; Core never authors a
/// WorkGraph and never accepts a caller-forged receipt.
pub async fn accept_replan_work_graph(
    database: &crate::db::Database,
    handoff_id: &str,
) -> Result<(), SupervisorError> {
    let handoff = database
        .agent_handoff(handoff_id)
        .await
        .map_err(|_| SupervisorError::PlannerReceiptRequired)?;
    let verdict = database
        .role_verdict(handoff_id)
        .await
        .map_err(|_| SupervisorError::PlannerReceiptRequired)?;
    let expected_schema = crate::agent_handoff::role_output_schema("planner")
        .ok_or(SupervisorError::PlannerReceiptRequired)?;
    if handoff.envelope.to_role != "planner"
        || handoff.envelope.task != crate::agent_handoff::HandoffTask::Plan
        || handoff.envelope.expected_schema != expected_schema
        || handoff.state != crate::agent_handoff::HandoffState::Completed
        || verdict.handoff_id != handoff.envelope.handoff_id
        || verdict.role != "planner"
        || verdict.schema != expected_schema
        || verdict.validation != "VALID"
        || verdict.session_id.trim().is_empty()
    {
        return Err(SupervisorError::PlannerReceiptRequired);
    }
    Ok(())
}

/// The durable proposal's owner requirement is derived by Core policy, never
/// trusted from the model.
pub fn proposal_requires_owner(
    policy: &AgentSupervisorPolicy,
    decision: InterventionDecision,
) -> bool {
    if policy.intervention_mode == SupervisorInterventionMode::ProposalOnly {
        return true;
    }
    match decision {
        InterventionDecision::Pause | InterventionDecision::Continue => false,
        InterventionDecision::Retry
        | InterventionDecision::Replan
        | InterventionDecision::Escalate
        | InterventionDecision::Abort => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NoProgressState {
    Healthy,
    Diagnose,
    OwnerEscalation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoProgressSnapshot {
    pub stagnant_checkpoints: u32,
    pub unsuccessful_replans: u32,
    pub diagnose_after_stagnant_checkpoints: u32,
    pub escalate_after_unsuccessful_replans: u32,
}

/// Deterministic no-progress view over the authoritative progress counters.
/// The supervisor cannot reset them; `CONTINUE` cannot clear the hard stop.
pub fn no_progress_state(snapshot: NoProgressSnapshot) -> NoProgressState {
    if snapshot.unsuccessful_replans >= snapshot.escalate_after_unsuccessful_replans {
        NoProgressState::OwnerEscalation
    } else if snapshot.stagnant_checkpoints >= snapshot.diagnose_after_stagnant_checkpoints {
        NoProgressState::Diagnose
    } else {
        NoProgressState::Healthy
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorModelRequest {
    pub campaign_id: String,
    pub operation_id: String,
    pub provider: String,
    pub model: String,
    pub risk: RiskClass,
    pub assurance: Assurance,
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn is_canonical_target(value: &str) -> bool {
    value == "owner" || value == "none" || crate::agent_handoff::is_canonical_model_role(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_roles::{AgentSupervisorTriggers, SupervisorInterventionMode};

    fn policy(mode: SupervisorInterventionMode) -> AgentSupervisorPolicy {
        AgentSupervisorPolicy {
            enabled: true,
            triggers: AgentSupervisorTriggers {
                stage_transition: true,
                failed_attempts_threshold: Some(2),
                repair_threshold: Some(2),
                no_progress_percent: Some(70),
                no_progress_diagnose_after_checkpoints: 2,
                reviewer_blocked: true,
                risk_change: true,
                budget_warning_percent: 80,
                spec_ambiguity: true,
                provider_failure_threshold: Some(3),
                owner_message: true,
            },
            max_interventions_per_campaign: 3,
            intervention_mode: mode,
            cooldown_seconds: 0,
            escalate_to_owner: true,
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-25T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn evidence() -> Vec<SupervisionEvidence> {
        vec![SupervisionEvidence {
            r#ref: "handoff-1".into(),
            sha256: "a".repeat(64),
        }]
    }

    fn finding() -> SupervisionFinding {
        SupervisionFinding {
            schema: SUPERVISION_FINDING_SCHEMA.into(),
            finding_id: "finding-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            supervisor_session_id: "session-supervisor".into(),
            trigger: SupervisionTrigger::RepeatedRepair,
            category: SupervisionCategory::Loop,
            severity: SupervisionSeverity::Warning,
            summary: "the same repair repeated".into(),
            evidence_refs: evidence(),
            observed_metrics: serde_json::json!({"repeatedRepairs": 2}),
            hypothesis: "the direction is wrong".into(),
            confidence: 80,
            proposed_intervention_id: Some("proposal-1".into()),
            created_at: now().to_rfc3339(),
        }
    }

    fn proposal(decision: InterventionDecision) -> InterventionProposal {
        InterventionProposal {
            schema: INTERVENTION_PROPOSAL_SCHEMA.into(),
            proposal_id: "proposal-1".into(),
            finding_id: "finding-1".into(),
            decision,
            target_role: "planner".into(),
            reason: "replan the direction".into(),
            expected_effect: "a new validated WorkGraph".into(),
            risk: RiskClass::R1,
            requires_owner: decision.requires_owner(),
            evidence_refs: evidence(),
            expires_at: (now() + chrono::Duration::minutes(5)).to_rfc3339(),
            idempotency_key: "proposal-key-1".into(),
            created_at: now().to_rfc3339(),
        }
    }

    fn event() -> SupervisorEvent {
        let mut event = SupervisorEvent::new(SupervisionTrigger::RepeatedRepair);
        event.campaign_id = "campaign-1".into();
        event.operation_id = "operation-1".into();
        event.supervisor_session_id = "session-supervisor".into();
        event.repeated_repairs = 2;
        event.dedupe_key = "repair:same-root".into();
        event
    }

    #[test]
    fn triggers_are_policy_gated() {
        let policy = policy(SupervisorInterventionMode::ProposalOnly);
        assert!(trigger_fires(&policy, &event()));
        let mut event = self::event();
        event.repeated_repairs = 1;
        assert!(!trigger_fires(&policy, &event));
        let mut disabled = policy.clone();
        disabled.enabled = false;
        assert!(!trigger_fires(&disabled, &self::event()));
        let mut no_progress = policy.clone();
        no_progress.triggers.no_progress_percent = Some(80);
        let mut event = self::event();
        event.trigger = SupervisionTrigger::NoProgress;
        event.no_progress_percent = 79;
        assert!(!trigger_fires(&no_progress, &event));
        event.no_progress_percent = 80;
        assert!(trigger_fires(&no_progress, &event));
    }

    #[test]
    fn dedupe_cooldown_and_intervention_limits_are_deterministic() {
        let policy = policy(SupervisorInterventionMode::ProposalOnly);
        let output = SupervisorModelOutput {
            finding: finding(),
            proposal: Some(proposal(InterventionDecision::Replan)),
        };
        let mut ledger = SupervisorLedger::new();
        admit_supervisor_output(&policy, &event(), &mut ledger, &output, now()).unwrap();
        ledger.dedupe.insert(event().dedupe_key, now());
        assert_eq!(
            admit_supervisor_output(&policy, &event(), &mut ledger, &output, now()),
            Err(SupervisorError::Deduplicated)
        );
        let mut policy = policy.clone();
        policy.cooldown_seconds = 300;
        let mut ledger = SupervisorLedger::new();
        ledger.last_intervention_at = Some(now());
        assert_eq!(
            admit_supervisor_output(&policy, &event(), &mut ledger, &output, now()),
            Err(SupervisorError::Cooldown)
        );
        policy.cooldown_seconds = 0;
        ledger.interventions = policy.max_interventions_per_campaign;
        assert_eq!(
            admit_supervisor_output(&policy, &event(), &mut ledger, &output, now()),
            Err(SupervisorError::InterventionLimit)
        );
    }

    #[test]
    fn finding_and_proposal_identity_must_match_the_event() {
        let policy = policy(SupervisorInterventionMode::ProposalOnly);
        let mut output = SupervisorModelOutput {
            finding: finding(),
            proposal: Some(proposal(InterventionDecision::Replan)),
        };
        output.finding.campaign_id = "other-campaign".into();
        assert_eq!(
            admit_supervisor_output(
                &policy,
                &event(),
                &mut SupervisorLedger::new(),
                &output,
                now()
            ),
            Err(SupervisorError::Invalid("finding shape".into()))
        );
        let mut output = SupervisorModelOutput {
            finding: finding(),
            proposal: Some(proposal(InterventionDecision::Replan)),
        };
        output.finding.trigger = SupervisionTrigger::NoProgress;
        assert_eq!(
            admit_supervisor_output(
                &policy,
                &event(),
                &mut SupervisorLedger::new(),
                &output,
                now()
            ),
            Err(SupervisorError::Invalid("finding shape".into()))
        );
        let mut output = SupervisorModelOutput {
            finding: finding(),
            proposal: Some(proposal(InterventionDecision::Replan)),
        };
        output.proposal.as_mut().unwrap().evidence_refs[0].sha256 = "not-a-sha".into();
        assert_eq!(
            admit_supervisor_output(
                &policy,
                &event(),
                &mut SupervisorLedger::new(),
                &output,
                now()
            ),
            Err(SupervisorError::EvidenceRequired)
        );
    }

    #[test]
    fn a_finding_without_evidence_is_rejected() {
        let policy = policy(SupervisorInterventionMode::ProposalOnly);
        let mut output = SupervisorModelOutput {
            finding: finding(),
            proposal: None,
        };
        output.finding.evidence_refs.clear();
        assert_eq!(
            admit_supervisor_output(
                &policy,
                &event(),
                &mut SupervisorLedger::new(),
                &output,
                now()
            ),
            Err(SupervisorError::EvidenceRequired)
        );
    }

    #[test]
    fn proposal_only_rejects_lead_and_core_and_only_owner_decides() {
        let policy = policy(SupervisorInterventionMode::ProposalOnly);
        let proposal = proposal(InterventionDecision::Replan);
        let context = SupervisionApplyContext {
            now: now(),
            policy_revision: 1,
            interventions: 0,
            last_intervention_at: None,
            no_progress_hold: false,
            campaign_terminal: false,
        };
        assert_eq!(
            apply_supervisor_proposal(
                &policy,
                1,
                SupervisorDecisionActor::Lead,
                &proposal,
                &context
            ),
            Err(SupervisorError::LeadCannotApply)
        );
        let core = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Core,
            &proposal,
            &context,
        )
        .unwrap();
        assert_eq!(core.disposition, SupervisionDisposition::OwnerRequired);
        assert_eq!(core.applied_transition, "NONE");
        let owner = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Owner,
            &proposal,
            &context,
        )
        .unwrap();
        assert_eq!(owner.disposition, SupervisionDisposition::Applied);
        assert_eq!(owner.applied_transition, "CREATE_PLANNER_HANDOFF");
    }

    #[test]
    fn bounded_pause_lets_core_pause_but_never_escalate_abort_or_continue_hold() {
        let policy = policy(SupervisorInterventionMode::ProposalWithBoundedPause);
        let context = SupervisionApplyContext {
            now: now(),
            policy_revision: 1,
            interventions: 0,
            last_intervention_at: None,
            no_progress_hold: true,
            campaign_terminal: false,
        };
        let pause = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Core,
            &proposal(InterventionDecision::Pause),
            &context,
        )
        .unwrap();
        assert_eq!(pause.disposition, SupervisionDisposition::Applied);
        assert_eq!(pause.applied_transition, "PAUSE_NEW_DISPATCH");

        for decision in [InterventionDecision::Escalate, InterventionDecision::Abort] {
            let record = apply_supervisor_proposal(
                &policy,
                1,
                SupervisorDecisionActor::Core,
                &proposal(decision),
                &context,
            )
            .unwrap();
            assert_eq!(record.disposition, SupervisionDisposition::OwnerRequired);
            assert_eq!(record.applied_transition, "NONE");
            let owner = apply_supervisor_proposal(
                &policy,
                1,
                SupervisorDecisionActor::Owner,
                &proposal(decision),
                &context,
            )
            .unwrap();
            assert_eq!(owner.disposition, SupervisionDisposition::Applied);
        }

        let continue_record = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Core,
            &proposal(InterventionDecision::Continue),
            &context,
        )
        .unwrap();
        assert_eq!(
            continue_record.disposition,
            SupervisionDisposition::Deferred
        );
        assert_eq!(continue_record.applied_transition, "NONE");
    }

    #[test]
    fn stale_or_terminal_proposals_never_apply() {
        let policy = policy(SupervisorInterventionMode::ProposalWithBoundedPause);
        let mut stale_proposal = proposal(InterventionDecision::Pause);
        stale_proposal.expires_at = (now() - chrono::Duration::minutes(1)).to_rfc3339();
        let context = SupervisionApplyContext {
            now: now(),
            policy_revision: 1,
            interventions: 0,
            last_intervention_at: None,
            no_progress_hold: false,
            campaign_terminal: false,
        };
        let record = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Owner,
            &stale_proposal,
            &context,
        )
        .unwrap();
        assert_eq!(record.disposition, SupervisionDisposition::Expired);

        let mut fresh_proposal = proposal(InterventionDecision::Pause);
        fresh_proposal.expires_at = (now() + chrono::Duration::minutes(5)).to_rfc3339();
        let context = SupervisionApplyContext {
            campaign_terminal: true,
            ..context
        };
        let record = apply_supervisor_proposal(
            &policy,
            1,
            SupervisorDecisionActor::Owner,
            &fresh_proposal,
            &context,
        )
        .unwrap();
        assert_eq!(record.disposition, SupervisionDisposition::Expired);
    }

    #[test]
    fn no_progress_breaker_is_authoritative_and_supervisor_continue_cannot_clear_it() {
        assert_eq!(
            no_progress_state(NoProgressSnapshot {
                stagnant_checkpoints: 1,
                unsuccessful_replans: 0,
                diagnose_after_stagnant_checkpoints: 2,
                escalate_after_unsuccessful_replans: 1,
            }),
            NoProgressState::Healthy
        );
        assert_eq!(
            no_progress_state(NoProgressSnapshot {
                stagnant_checkpoints: 2,
                unsuccessful_replans: 0,
                diagnose_after_stagnant_checkpoints: 2,
                escalate_after_unsuccessful_replans: 1,
            }),
            NoProgressState::Diagnose
        );
        assert_eq!(
            no_progress_state(NoProgressSnapshot {
                stagnant_checkpoints: 2,
                unsuccessful_replans: 1,
                diagnose_after_stagnant_checkpoints: 2,
                escalate_after_unsuccessful_replans: 1,
            }),
            NoProgressState::OwnerEscalation
        );
    }

    #[test]
    fn supervisor_output_has_no_authority_fields_and_accepts_closed_decisions() {
        for decision in InterventionDecision::ALL {
            let mut proposal = proposal(decision);
            let value = serde_json::to_value(&proposal).unwrap();
            for forbidden in ["approve", "authorized", "merge", "grant", "widenScope"] {
                assert!(value.get(forbidden).is_none(), "{forbidden}");
            }
            proposal.decision = decision;
        }
        let extended = serde_json::json!({
            "schema": INTERVENTION_PROPOSAL_SCHEMA,
            "proposalId": "p",
            "findingId": "f",
            "decision": "ACCEPT",
            "targetRole": "planner",
            "reason": "r",
            "expectedEffect": "e",
            "risk": "R1",
            "requiresOwner": false,
            "evidenceRefs": [],
            "expiresAt": "2026-11-25T10:05:00Z",
            "idempotencyKey": "k",
            "createdAt": "2026-11-25T10:00:00Z"
        });
        assert!(serde_json::from_value::<InterventionProposal>(extended).is_err());
    }
}
