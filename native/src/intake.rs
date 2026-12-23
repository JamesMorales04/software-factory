//! Unified intake domain.
//!
//! An intake request is an operator intent bound to one Project, one execution
//! profile revision and one durable Lead request. It does not own a lifecycle:
//! the derived state, withdrawal fact, frozen plan and Campaign/gate outcome
//! remain authoritative in the Lead and Campaign records.
//!
//! Decision mechanisms in this module are `DETERMINISTIC`: state projection,
//! authorization reason codes and execution-scope derivation are mechanical
//! facts, never model judgments. Approval freezes scope, tools, risk, route and
//! technical operation limits; deterministic progress supervision decides
//! continuation.

use serde::{Deserialize, Serialize};

use crate::execution_policy::{OperationLimits, ProgressPolicy};
use crate::execution_profile::ExecutionProfileContent;
use crate::lead::{
    LeadPlanProposal, LeadRequestProjectionState, ObjectiveClass, ProviderRoute, RiskClass,
    StandingDelegationV2,
};

/// Core-owned validity of one explicit execution-policy grant. This is a
/// grant-lifetime bound, not a Campaign productivity deadline.
pub const EXECUTION_POLICY_VALIDITY_DAYS: i64 = 30;
/// Technical concurrent implementation capacity ceiling. The active profile's
/// `maxInFlightOperations` configures capacity; this is not a lifetime work cap.
pub const EXECUTION_POLICY_MAX_PARALLEL: u32 = crate::lead::MAX_TECHNICAL_PARALLEL;

/// Material bounds of the non-autonomous grant that an operator is
/// acknowledging. This is a projection of Core policy, not a second authority.
/// It contains no turns, attempts, sessions, repair cycles, universal Campaign
/// deadline, cumulative tokens or per-role money.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeExecutionPolicyTerms {
    pub objective_classes: Vec<ObjectiveClass>,
    pub risk_classes: Vec<RiskClass>,
    pub autonomous_start: bool,
    pub validity_days: i64,
    pub max_parallel: u32,
    /// Per-operation timeout, not a universal Campaign deadline.
    pub max_timeout_secs: u32,
    pub progress: ProgressPolicy,
    pub operations: OperationLimits,
}

/// Derive the exact bounded grant terms from one profile revision. The
/// execution-policy writer and the `EXECUTION_POLICY_REQUIRED` projection both
/// use this function so the acknowledgement cannot disagree with the grant.
/// Autonomous execution is profile/provider-agnostic: it derives from the
/// executable profile's explicit `autoStart` risk classes, never from a
/// provider name or subscription assumption.
pub fn execution_policy_terms(profile: &ExecutionProfileContent) -> IntakeExecutionPolicyTerms {
    let risk_classes = if profile.auto_start.enabled {
        profile.auto_start.risk_classes.clone()
    } else {
        Vec::new()
    };
    IntakeExecutionPolicyTerms {
        objective_classes: vec![
            ObjectiveClass::Feature,
            ObjectiveClass::Maintenance,
            ObjectiveClass::Refactor,
        ],
        autonomous_start: profile.auto_start.enabled && !risk_classes.is_empty(),
        risk_classes,
        validity_days: EXECUTION_POLICY_VALIDITY_DAYS,
        max_parallel: profile
            .operations
            .max_in_flight_operations
            .get()
            .min(EXECUTION_POLICY_MAX_PARALLEL),
        max_timeout_secs: profile.operations.tool_call_timeout_secs.get(),
        progress: profile.progress,
        operations: profile.operations,
    }
}

/// Risk classes the profile explicitly permits for autonomous start. A profile
/// with auto-start disabled authorizes none.
pub fn profile_auto_start_risk_classes(profile: &ExecutionProfileContent) -> &[RiskClass] {
    if profile.auto_start.enabled {
        &profile.auto_start.risk_classes
    } else {
        &[]
    }
}

/// Determine whether a grant's risk envelope is strictly inside the profile's
/// active auto-start envelope. There is no built-in R0 default: every permitted
/// class must be declared by the profile and by the autonomous grant.
pub fn grant_matches_profile_autonomy(
    profile: &ExecutionProfileContent,
    grant: &StandingDelegationV2,
) -> bool {
    let permitted = profile_auto_start_risk_classes(profile);
    !permitted.is_empty()
        && !grant.risk_classes.is_empty()
        && grant
            .risk_classes
            .iter()
            .all(|risk| permitted.contains(risk))
        && grant.autonomous_start
        && !grant.autonomous_risk_classes.is_empty()
        && grant
            .autonomous_risk_classes
            .iter()
            .all(|risk| grant.risk_classes.contains(risk) && permitted.contains(risk))
}

/// Deterministic authorization check for one requested risk class. Both the
/// profile's auto-start risk classes and the exact grant's autonomous risk
/// classes must include it. Local reversible R1 is allowed when configured.
pub fn execution_risk_permitted(
    profile: &ExecutionProfileContent,
    grant: &StandingDelegationV2,
    risk_class: RiskClass,
) -> bool {
    grant_matches_profile_autonomy(profile, grant)
        && grant.risk_classes.contains(&risk_class)
        && grant.autonomous_risk_classes.contains(&risk_class)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IntakeMode {
    Autonomous,
}

impl IntakeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Autonomous => "AUTONOMOUS",
        }
    }
}

/// Derived operator-facing intake state. This is a projection, not a persisted
/// second lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IntakeState {
    Submitted,
    Assessing,
    PlanReady,
    AwaitingApproval,
    Executing,
    Blocked,
    Failed,
    Completed,
    Cancelled,
    Assessed,
}

impl IntakeState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Submitted => "SUBMITTED",
            Self::Assessing => "ASSESSING",
            Self::PlanReady => "PLAN_READY",
            Self::AwaitingApproval => "AWAITING_APPROVAL",
            Self::Executing => "EXECUTING",
            Self::Blocked => "BLOCKED",
            Self::Failed => "FAILED",
            Self::Completed => "COMPLETED",
            Self::Cancelled => "CANCELLED",
            Self::Assessed => "ASSESSED",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled)
    }

    /// Project the Lead request disposition into the operator-facing intake
    /// state. This is a mechanical mapping used by both Core and persistence.
    pub fn from_lead_projection(state: LeadRequestProjectionState) -> Self {
        match state {
            LeadRequestProjectionState::Submitted => Self::Submitted,
            LeadRequestProjectionState::Assessing => Self::Assessing,
            LeadRequestProjectionState::PlanReady => Self::PlanReady,
            LeadRequestProjectionState::AwaitingApproval => Self::AwaitingApproval,
            LeadRequestProjectionState::Executing => Self::Executing,
            LeadRequestProjectionState::Completed => Self::Completed,
            LeadRequestProjectionState::Blocked => Self::Blocked,
            LeadRequestProjectionState::Failed => Self::Failed,
            LeadRequestProjectionState::Assessed => Self::Assessed,
            LeadRequestProjectionState::Withdrawn | LeadRequestProjectionState::Cancelled => {
                Self::Cancelled
            }
        }
    }
}

/// Stable reason codes surfaced to Office. A reason is diagnostic metadata; it
/// never grants authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntakeAuthorizationReason {
    ExecutionPolicyRequired,
    ExecutionProfileStale,
    ExecutionProfileNotExecutable,
    ProjectConfigChanged,
    DelegationRevoked,
    DelegationExpired,
    DelegationCapacityExhausted,
    ExecutionPolicyScopeChanged,
    FrozenPlanRequired,
    PlanNotReady,
    Withdrawn,
    CampaignStarted,
    RequestBlocked,
    RequestFailed,
}

impl IntakeAuthorizationReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExecutionPolicyRequired => "EXECUTION_POLICY_REQUIRED",
            Self::ExecutionProfileStale => "EXECUTION_PROFILE_STALE",
            Self::ExecutionProfileNotExecutable => "EXECUTION_PROFILE_NOT_EXECUTABLE",
            Self::ProjectConfigChanged => "PROJECT_CONFIG_CHANGED",
            Self::DelegationRevoked => "DELEGATION_REVOKED",
            Self::DelegationExpired => "DELEGATION_EXPIRED",
            Self::DelegationCapacityExhausted => "DELEGATION_CAPACITY_EXHAUSTED",
            Self::ExecutionPolicyScopeChanged => "EXECUTION_POLICY_SCOPE_CHANGED",
            Self::FrozenPlanRequired => "FROZEN_PLAN_REQUIRED",
            Self::PlanNotReady => "PLAN_NOT_READY",
            Self::Withdrawn => "INTAKE_WITHDRAWN",
            Self::CampaignStarted => "CAMPAIGN_STARTED",
            Self::RequestBlocked => "REQUEST_BLOCKED",
            Self::RequestFailed => "REQUEST_FAILED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeAuthorizationState {
    pub required: bool,
    pub available: bool,
    pub reason: Option<String>,
}

impl IntakeAuthorizationState {
    pub fn available() -> Self {
        Self {
            required: true,
            available: true,
            reason: None,
        }
    }

    pub fn blocked(reason: IntakeAuthorizationReason) -> Self {
        Self {
            required: true,
            available: false,
            reason: Some(reason.as_str().to_owned()),
        }
    }

    pub fn not_required() -> Self {
        Self {
            required: false,
            available: false,
            reason: None,
        }
    }
}

/// The exact frozen scope of an operator-approved Campaign. Productivity
/// counters are deliberately absent: an approval grants scope, tools, risk,
/// route and technical operation bounds, and progress supervision decides
/// continuation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntakeExecutionScope {
    pub risk_class: RiskClass,
    pub route: ProviderRoute,
    pub allowed_paths: Vec<String>,
    pub capabilities: Vec<String>,
    pub max_parallel: u32,
    pub max_timeout_secs: u32,
    pub progress: ProgressPolicy,
    pub operations: OperationLimits,
}

/// Derive the implementation scope for one autonomous approval. This never
/// broadens the frozen plan or delegation. The requested risk class must be
/// permitted by both the profile's auto-start configuration and the grant's
/// risk list. Insufficient scope is a typed refusal; the caller must not
/// invent a cap or silently widen authority.
pub fn validate_execution_scope(
    profile: &ExecutionProfileContent,
    proposal: &LeadPlanProposal,
    grant: &StandingDelegationV2,
    behavior: &IntakeMode,
) -> Result<IntakeExecutionScope, IntakeScopeError> {
    // Autonomous submission is the only mode; risk/profile/grant authority is
    // still the sole source of start permission.
    let _ = behavior;
    if !execution_risk_permitted(profile, grant, proposal.risk_class) {
        return Err(IntakeScopeError::RiskNotPermitted);
    }
    let implementer = &profile.roles.implementer;
    if implementer.provider != grant.route.provider
        || implementer.model != grant.route.model
        || grant.route.mode != "build"
        || proposal.route != grant.route
    {
        return Err(IntakeScopeError::RouteMismatch);
    }
    let max_parallel = profile
        .operations
        .max_in_flight_operations
        .get()
        .min(EXECUTION_POLICY_MAX_PARALLEL);
    if proposal.max_parallel == 0
        || proposal.max_parallel > grant.max_parallel
        || proposal.max_parallel > max_parallel
    {
        return Err(IntakeScopeError::ParallelUnavailable);
    }
    let max_timeout_secs = if proposal.budget.timeout_secs == 0 {
        profile.operations.tool_call_timeout_secs.get()
    } else {
        proposal.budget.timeout_secs
    };
    if max_timeout_secs > grant.max_timeout_secs
        || max_timeout_secs > profile.operations.tool_call_timeout_secs.get()
    {
        return Err(IntakeScopeError::OperationTimeout);
    }
    Ok(IntakeExecutionScope {
        risk_class: proposal.risk_class,
        route: grant.route.clone(),
        allowed_paths: grant.allowed_paths.clone(),
        capabilities: grant.capabilities.clone(),
        max_parallel: proposal.max_parallel.min(max_parallel),
        max_timeout_secs,
        progress: profile.progress,
        operations: profile.operations,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntakeScopeError {
    RiskNotPermitted,
    RouteMismatch,
    ParallelUnavailable,
    OperationTimeout,
}

impl IntakeScopeError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::RiskNotPermitted => "AUTHORIZATION_UNAVAILABLE_RISK",
            Self::RouteMismatch => "AUTHORIZATION_UNAVAILABLE_ROUTE",
            Self::ParallelUnavailable => "AUTHORIZATION_UNAVAILABLE_CAPACITY",
            Self::OperationTimeout => "AUTHORIZATION_UNAVAILABLE_OPERATION_TIMEOUT",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution_policy::ProgressPolicy;
    use crate::execution_profile::{
        AutoStartPolicy, ExecutionProfileCategory, ExecutionProfileRoles, ExecutionRoleRoute,
        ReasoningEffort,
    };
    use crate::lead::{
        ObjectiveClass, ProviderRoute, QualityPolicy, SpecBudget, SpecCheck, WorkUnitKind,
    };
    use chrono::Utc;
    use std::num::NonZeroU32;

    const PROVIDER: &str = "opencode";
    const MODEL: &str = "deepseek-v4.1-flash";

    fn route() -> ExecutionRoleRoute {
        ExecutionRoleRoute {
            provider: PROVIDER.into(),
            model: MODEL.into(),
            reasoning: Some(ReasoningEffort::Medium),
        }
    }

    fn operations() -> OperationLimits {
        OperationLimits {
            model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
            tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
            max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
            max_in_flight_operations: NonZeroU32::new(4).unwrap(),
        }
    }

    fn progress() -> ProgressPolicy {
        ProgressPolicy {
            enabled: true,
            identical_failure_threshold: NonZeroU32::new(3).unwrap(),
            no_delta_threshold: NonZeroU32::new(2).unwrap(),
            action: crate::execution_policy::ProgressAction::Diagnose,
            autonomy: Default::default(),
        }
    }

    fn profile() -> ExecutionProfileContent {
        ExecutionProfileContent {
            name: "Balanced".into(),
            description: "test".into(),
            category: ExecutionProfileCategory::Balanced,
            roles: ExecutionProfileRoles {
                lead: route(),
                implementer: route(),
                semantic_reviewer: route(),
            },
            operations: operations(),
            progress: progress(),
            auto_start: AutoStartPolicy {
                enabled: true,
                risk_classes: vec![RiskClass::R0, RiskClass::R1],
            },
        }
    }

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

    fn check(id: &str, kind: &str, expect_exit: i32) -> SpecCheck {
        SpecCheck {
            id: id.into(),
            kind: kind.into(),
            tags: Vec::new(),
            description: id.into(),
            command: vec!["cargo".into(), "test".into()],
            expect_exit,
            timeout_secs: 60,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    fn proposal() -> LeadPlanProposal {
        LeadPlanProposal {
            project_id: "project".into(),
            action_id: "action".into(),
            base_revision: "a".repeat(40),
            project_config_hash: "b".repeat(64),
            objective: "objective".into(),
            class: ObjectiveClass::Feature,
            assumptions: Vec::new(),
            risks: Vec::new(),
            acceptance_criteria: vec![check("test", "test", 0)],
            negative_cases: vec![check("negative", "negative", 1)],
            quality_profile: generic_quality(),
            risk_class: RiskClass::R0,
            budget: SpecBudget {
                max_attempts: 2,
                timeout_secs: 300,
            },
            route: ProviderRoute {
                provider: PROVIDER.into(),
                model: MODEL.into(),
                mode: "build".into(),
            },
            max_repair_cycles: 0,
            max_wall_clock_secs: 900,
            max_parallel: 1,
            max_sessions: 3,
            work_units: vec![crate::lead::LeadWorkUnit {
                id: "unit-1".into(),
                kind: WorkUnitKind::Implementation,
                description: "unit".into(),
                depends_on: Vec::new(),
                allowed_paths: vec!["src".into()],
                capabilities: vec!["repository-edit".into()],
                acceptance_criteria: Vec::new(),
                negative_cases: Vec::new(),
            }],
            environment_proposal: None,
        }
    }

    fn grant() -> StandingDelegationV2 {
        let mut grant = StandingDelegationV2 {
            id: "grant".into(),
            principal_id: "operator-token".into(),
            audit_id: "audit".into(),
            project_id: "project".into(),
            revision: 1,
            content_hash: String::new(),
            objective_classes: vec![ObjectiveClass::Feature],
            allowed_paths: vec!["src".into()],
            capabilities: vec!["repository-edit".into()],
            risk_classes: vec![RiskClass::R0, RiskClass::R1],
            autonomous_start: true,
            autonomous_risk_classes: vec![RiskClass::R0, RiskClass::R1],
            route: ProviderRoute {
                provider: PROVIDER.into(),
                model: MODEL.into(),
                mode: "build".into(),
            },
            max_timeout_secs: 300,
            max_parallel: 1,
            operations: operations(),
            progress: progress(),
            expires_at: Utc::now() + chrono::Duration::days(30),
            revoked_at: None,
        };
        grant.content_hash = grant.compute_content_hash();
        grant
    }

    #[test]
    fn single_autonomous_mode_has_no_review_plan_variant() {
        assert_eq!(IntakeMode::Autonomous.as_str(), "AUTONOMOUS");
        assert_eq!(
            serde_json::to_value(IntakeMode::Autonomous).unwrap(),
            serde_json::json!("AUTONOMOUS")
        );
        assert!(serde_json::from_str::<IntakeMode>("\"REVIEW_PLAN\"").is_err());
    }

    #[test]
    fn autonomy_is_provider_agnostic_and_profile_driven() {
        let profile = profile();
        let grant = grant();
        let terms = execution_policy_terms(&profile);
        assert!(terms.autonomous_start);
        assert_eq!(terms.risk_classes, vec![RiskClass::R0, RiskClass::R1]);
        assert!(grant_matches_profile_autonomy(&profile, &grant));

        let mut custom_provider = profile.clone();
        custom_provider.roles.lead.provider = "custom-lead".into();
        custom_provider.roles.implementer.provider = "custom-implementer".into();
        let mut custom_grant = grant.clone();
        custom_grant.route.provider = "custom-implementer".into();
        custom_grant.content_hash = custom_grant.compute_content_hash();
        assert!(grant_matches_profile_autonomy(
            &custom_provider,
            &custom_grant
        ));
        assert!(execution_risk_permitted(
            &custom_provider,
            &custom_grant,
            RiskClass::R1
        ));

        let mut disabled = profile;
        disabled.auto_start.enabled = false;
        assert!(!execution_policy_terms(&disabled).autonomous_start);
        assert!(execution_policy_terms(&disabled).risk_classes.is_empty());
        assert!(!grant_matches_profile_autonomy(&disabled, &grant));
    }

    #[test]
    fn scope_is_explicit_and_has_no_productivity_counters() {
        let scope =
            validate_execution_scope(&profile(), &proposal(), &grant(), &IntakeMode::Autonomous)
                .unwrap();
        assert_eq!(scope.risk_class, RiskClass::R0);
        assert_eq!(scope.allowed_paths, vec!["src".to_owned()]);
        assert_eq!(scope.max_parallel, 1);
        assert_eq!(scope.max_timeout_secs, 300);
        assert!(scope.operations.tool_call_timeout_secs.get() >= 1);

        let terms = execution_policy_terms(&profile());
        let value = serde_json::to_value(&terms).unwrap();
        for forbidden in [
            "maxAttemptsPerRequest",
            "maxSessionsPerRequest",
            "maxTurnsPerRequest",
            "maxInputTokensPerRequest",
            "maxOutputTokensPerRequest",
            "maxCostMicrosPerRequest",
            "maxWallClockSecsPerRequest",
            "maxRepairCycles",
            "maxRequests",
            "maxCumulativeSessions",
            "maxCumulativeAttempts",
        ] {
            assert!(value.get(forbidden).is_none(), "{forbidden} must be absent");
        }
    }

    #[test]
    fn r1_plan_is_authorized_when_profile_and_grant_permit_it() {
        let mut proposal = proposal();
        proposal.risk_class = RiskClass::R1;
        let scope =
            validate_execution_scope(&profile(), &proposal, &grant(), &IntakeMode::Autonomous)
                .unwrap();
        assert_eq!(scope.risk_class, RiskClass::R1);
    }

    #[test]
    fn risk_outside_profile_or_grant_is_refused() {
        let mut proposal = proposal();
        proposal.risk_class = RiskClass::R2;
        assert_eq!(
            validate_execution_scope(&profile(), &proposal, &grant(), &IntakeMode::Autonomous),
            Err(IntakeScopeError::RiskNotPermitted)
        );

        let mut narrow_profile = profile();
        narrow_profile.auto_start.risk_classes = vec![RiskClass::R0];
        let mut r1 = proposal;
        r1.risk_class = RiskClass::R1;
        assert_eq!(
            validate_execution_scope(&narrow_profile, &r1, &grant(), &IntakeMode::Autonomous),
            Err(IntakeScopeError::RiskNotPermitted)
        );

        let mut narrow_grant = grant();
        narrow_grant.risk_classes = vec![RiskClass::R0];
        narrow_grant.autonomous_risk_classes = vec![RiskClass::R0];
        narrow_grant.content_hash = narrow_grant.compute_content_hash();
        assert_eq!(
            validate_execution_scope(&profile(), &r1, &narrow_grant, &IntakeMode::Autonomous),
            Err(IntakeScopeError::RiskNotPermitted)
        );
    }

    #[test]
    fn scope_allows_allow_all_paths_and_empty_capabilities() {
        let mut grant = grant();
        grant.allowed_paths.clear();
        grant.capabilities.clear();
        grant.content_hash = grant.compute_content_hash();
        let scope =
            validate_execution_scope(&profile(), &proposal(), &grant, &IntakeMode::Autonomous)
                .unwrap();
        assert!(scope.allowed_paths.is_empty());
        assert!(scope.capabilities.is_empty());
    }

    #[test]
    fn route_mismatch_and_parallel_capacity_fail_closed() {
        let mut mismatched = profile();
        mismatched.roles.implementer.model = "other-model".into();
        assert_eq!(
            validate_execution_scope(&mismatched, &proposal(), &grant(), &IntakeMode::Autonomous),
            Err(IntakeScopeError::RouteMismatch)
        );

        let mut parallel = proposal();
        parallel.max_parallel = 2;
        assert_eq!(
            validate_execution_scope(&profile(), &parallel, &grant(), &IntakeMode::Autonomous),
            Err(IntakeScopeError::ParallelUnavailable)
        );
    }

    #[test]
    fn per_operation_timeout_is_bounded_but_no_campaign_deadline_exists() {
        let mut grant = grant();
        grant.max_timeout_secs = 60;
        grant.content_hash = grant.compute_content_hash();
        assert_eq!(
            validate_execution_scope(&profile(), &proposal(), &grant, &IntakeMode::Autonomous),
            Err(IntakeScopeError::OperationTimeout)
        );

        let mut long = proposal();
        long.max_wall_clock_secs = 8 * 24 * 60 * 60;
        assert!(
            validate_execution_scope(
                &profile(),
                &long,
                &grant_with_timeout(600),
                &IntakeMode::Autonomous
            )
            .is_ok(),
            "a Campaign wall-clock hint is not authority"
        );
    }

    fn grant_with_timeout(timeout: u32) -> StandingDelegationV2 {
        let mut grant = grant();
        grant.max_timeout_secs = timeout;
        grant.content_hash = grant.compute_content_hash();
        grant
    }
}
