//! Pure Lead coordinator and deterministic routing state machine.
//!
//! The Lead reads Core state, selects the next role and emits a typed routing
//! decision. It never plans, decomposes work, authors a specification, writes a
//! change or reviews a candidate. When the next transition is unambiguous Core
//! resolves it without a model call. An ambiguous transition may use the Lead
//! model route, but Core validates the returned decision against the same state
//! machine before any handoff exists.
//!
//! Decision mechanisms: state transition and decision validation are
//! `DETERMINISTIC`; the ambiguous routing choice is `MODEL` and is advisory.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::agent_handoff::{
    ContextManifest, EvidenceRef, HandoffBudget, HandoffConstraints, HandoffEnvelope, HandoffTask,
    role_is_read_only,
};
use crate::agentic::{Assurance, ChangeRoute, RequestKind};
use crate::lead::RiskClass;

pub const ROUTING_SCHEMA: &str = "factory.routing_decision.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RoutingStage {
    Intake,
    Triage,
    Planning,
    Specification,
    Implementation,
    Review,
    Supervision,
    Delivery,
    Terminal,
}

/// Everything the routing state machine may read. These are Core facts, never
/// model-supplied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutingSnapshot {
    pub campaign_id: String,
    pub operation_id: String,
    pub stage: RoutingStage,
    pub request_kind: Option<RequestKind>,
    pub route: Option<ChangeRoute>,
    pub assurance: Assurance,
    pub triage_present: bool,
    pub triage_ambiguous: bool,
    pub work_graph_present: bool,
    pub spec_required: bool,
    pub spec_present: bool,
    pub implementation_complete: bool,
    pub review_pending: bool,
    pub supervision_requested: bool,
    pub supervision_pending_owner: bool,
    /// Deterministic no-progress hard stop. No routing decision may clear it.
    pub hard_stop: bool,
    /// An explicit owner hold or pending owner decision.
    pub owner_hold: bool,
    pub campaign_terminal: bool,
}

impl RoutingSnapshot {
    pub fn new(campaign_id: &str, operation_id: &str) -> Self {
        Self {
            campaign_id: campaign_id.into(),
            operation_id: operation_id.into(),
            stage: RoutingStage::Intake,
            request_kind: None,
            route: None,
            assurance: Assurance::None,
            triage_present: false,
            triage_ambiguous: false,
            work_graph_present: false,
            spec_required: false,
            spec_present: false,
            implementation_complete: false,
            review_pending: false,
            supervision_requested: false,
            supervision_pending_owner: false,
            hard_stop: false,
            owner_hold: false,
            campaign_terminal: false,
        }
    }

    fn is_read_only_route(&self) -> bool {
        matches!(
            self.request_kind,
            Some(RequestKind::Informational | RequestKind::Audit)
        ) && matches!(self.route, Some(ChangeRoute::NoAgent | ChangeRoute::Direct))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RoutingDecision {
    pub schema: String,
    pub campaign_id: String,
    pub operation_id: String,
    /// A canonical model role, `owner` for escalation or `none` for no
    /// transition. No artifact field exists, by construction.
    pub next_role: String,
    pub task: HandoffTask,
    pub reason: String,
    pub escalate_to_owner: bool,
    pub confidence: u8,
}

impl RoutingDecision {
    pub fn route(
        snapshot: &RoutingSnapshot,
        next_role: &str,
        task: HandoffTask,
        reason: impl Into<String>,
        confidence: u8,
    ) -> Self {
        Self {
            schema: ROUTING_SCHEMA.into(),
            campaign_id: snapshot.campaign_id.clone(),
            operation_id: snapshot.operation_id.clone(),
            next_role: next_role.into(),
            task,
            reason: reason.into(),
            escalate_to_owner: false,
            confidence: confidence.min(100),
        }
    }

    pub fn owner(snapshot: &RoutingSnapshot, reason: impl Into<String>) -> Self {
        Self {
            schema: ROUTING_SCHEMA.into(),
            campaign_id: snapshot.campaign_id.clone(),
            operation_id: snapshot.operation_id.clone(),
            next_role: "owner".into(),
            task: HandoffTask::Route,
            reason: reason.into(),
            escalate_to_owner: true,
            confidence: 100,
        }
    }

    pub fn none(snapshot: &RoutingSnapshot, reason: impl Into<String>) -> Self {
        Self {
            schema: ROUTING_SCHEMA.into(),
            campaign_id: snapshot.campaign_id.clone(),
            operation_id: snapshot.operation_id.clone(),
            next_role: "none".into(),
            task: HandoffTask::Route,
            reason: reason.into(),
            escalate_to_owner: false,
            confidence: 100,
        }
    }

    pub fn emits_handoff(&self) -> bool {
        self.next_role != "owner" && self.next_role != "none"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutingPlan {
    Deterministic(RoutingDecision),
    ModelRequired { reason: String },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RoutingError {
    #[error("routing decision schema is invalid")]
    Schema,
    #[error("routing decision identity does not match Core state")]
    Identity,
    #[error("routing decision is not permitted by the Core state machine: {0}")]
    NotPermitted(String),
    #[error("routing decision cannot carry artifact authority")]
    ArtifactAuthority,
}

/// Decide the next transition from Core state alone. The result is either a
/// complete routing decision or an explicit request for the bounded Lead model
/// call. The function never returns a WorkGraph, spec or change.
pub fn plan_route(snapshot: &RoutingSnapshot) -> RoutingPlan {
    if snapshot.campaign_terminal {
        return RoutingPlan::Deterministic(RoutingDecision::none(
            snapshot,
            "the campaign is terminal",
        ));
    }
    if snapshot.hard_stop {
        return RoutingPlan::Deterministic(RoutingDecision::owner(
            snapshot,
            "the deterministic no-progress hard stop is open; only an authenticated owner decision can clear it",
        ));
    }
    if snapshot.owner_hold || snapshot.supervision_pending_owner {
        return RoutingPlan::Deterministic(RoutingDecision::owner(
            snapshot,
            "an owner hold or owner-only supervision decision is pending",
        ));
    }
    if snapshot.supervision_requested {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "operation_manager",
            HandoffTask::Supervise,
            "a supervision trigger fired and only the supervisor may diagnose it",
            100,
        ));
    }
    if !snapshot.triage_present {
        if snapshot.triage_ambiguous {
            return RoutingPlan::ModelRequired {
                reason: "the triage floor is ambiguous and no independent triage output exists"
                    .into(),
            };
        }
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "triage",
            HandoffTask::Triage,
            "classification is not yet recorded",
            100,
        ));
    }
    if snapshot.triage_ambiguous {
        return RoutingPlan::ModelRequired {
            reason: "triage recorded an explicit ambiguity; the Lead must route or escalate".into(),
        };
    }
    if snapshot.is_read_only_route() {
        return RoutingPlan::Deterministic(RoutingDecision::none(
            snapshot,
            "the request is informational or an audit with no executable agent route",
        ));
    }
    if matches!(snapshot.route, Some(ChangeRoute::FormalSpec)) && !snapshot.work_graph_present {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "planner",
            HandoffTask::Plan,
            "the formal route requires a validated WorkGraph before specification",
            100,
        ));
    }
    if matches!(snapshot.route, Some(ChangeRoute::FormalSpec))
        && snapshot.work_graph_present
        && snapshot.spec_required
        && !snapshot.spec_present
    {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "spec_manager",
            HandoffTask::Specify,
            "the frozen WorkGraph requires an observable specification",
            100,
        ));
    }
    if matches!(snapshot.route, Some(ChangeRoute::Delegated)) && !snapshot.work_graph_present {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "planner",
            HandoffTask::Plan,
            "the delegated route requires a validated WorkGraph",
            100,
        ));
    }
    if matches!(snapshot.route, Some(ChangeRoute::Repair)) && !snapshot.implementation_complete {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "repairer",
            HandoffTask::Repair,
            "the repair route needs an exact-candidate repair",
            100,
        ));
    }
    if matches!(
        snapshot.route,
        Some(ChangeRoute::Direct | ChangeRoute::Delegated | ChangeRoute::FormalSpec)
    ) && !snapshot.implementation_complete
    {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "implementer",
            HandoffTask::Implement,
            "the frozen plan has incomplete executable work",
            100,
        ));
    }
    if snapshot.implementation_complete && snapshot.review_pending {
        return RoutingPlan::Deterministic(RoutingDecision::route(
            snapshot,
            "reviewer",
            HandoffTask::Review,
            "the implementation is complete and an independent review is pending",
            100,
        ));
    }
    if snapshot.implementation_complete && !snapshot.review_pending {
        return RoutingPlan::Deterministic(RoutingDecision::none(
            snapshot,
            "the executable route and its review are complete",
        ));
    }
    RoutingPlan::ModelRequired {
        reason: "Core state does not determine the next role".into(),
    }
}

/// Validate a model (or deterministic) routing decision against the state
/// machine. A different next role is rejected, not repaired silently.
pub fn validate_routing_decision(
    snapshot: &RoutingSnapshot,
    decision: &RoutingDecision,
) -> Result<(), RoutingError> {
    if decision.schema != ROUTING_SCHEMA
        || decision.campaign_id != snapshot.campaign_id
        || decision.operation_id != snapshot.operation_id
        || decision.reason.trim().is_empty()
        || decision.reason.len() > 2_000
    {
        return Err(RoutingError::Identity);
    }
    if decision.next_role == "owner" {
        if !decision.escalate_to_owner || decision.task != HandoffTask::Route {
            return Err(RoutingError::NotPermitted(
                "only escalation may route to the owner".into(),
            ));
        }
        return Ok(());
    }
    if decision.next_role == "none" {
        if decision.escalate_to_owner {
            return Err(RoutingError::NotPermitted(
                "a no-transition decision cannot escalate".into(),
            ));
        }
        if !state_allows_none(snapshot) {
            return Err(RoutingError::NotPermitted(
                "a partial or ambiguous route cannot decide no transition".into(),
            ));
        }
        return Ok(());
    }
    if decision.escalate_to_owner {
        return Err(RoutingError::NotPermitted(
            "escalation target must be the owner".into(),
        ));
    }
    if !crate::agent_handoff::allowed_edge("lead", &decision.next_role, decision.task) {
        return Err(RoutingError::NotPermitted(format!(
            "lead cannot route {} to {}",
            decision.task.as_str(),
            decision.next_role
        )));
    }
    let expected_schema = decision
        .task
        .expected_schema(&decision.next_role)
        .ok_or(RoutingError::Schema)?;
    if crate::agent_handoff::role_output_schema(&decision.next_role) != Some(expected_schema) {
        return Err(RoutingError::Schema);
    }
    if !state_allows(snapshot, &decision.next_role, decision.task) {
        return Err(RoutingError::NotPermitted(format!(
            "the current state does not allow {} for {}",
            decision.task.as_str(),
            decision.next_role
        )));
    }
    Ok(())
}

fn state_allows_none(snapshot: &RoutingSnapshot) -> bool {
    if snapshot.campaign_terminal {
        return true;
    }
    if snapshot.hard_stop || snapshot.owner_hold || snapshot.supervision_pending_owner {
        return false;
    }
    if snapshot.is_read_only_route() {
        return true;
    }
    snapshot.triage_present && snapshot.implementation_complete && !snapshot.review_pending
}

fn state_allows(snapshot: &RoutingSnapshot, next_role: &str, task: HandoffTask) -> bool {
    if snapshot.campaign_terminal || snapshot.hard_stop || snapshot.owner_hold {
        return false;
    }
    if !snapshot.triage_present && next_role != "triage" && next_role != "operation_manager" {
        return false;
    }
    match (next_role, task) {
        ("triage", HandoffTask::Triage) => !snapshot.triage_present,
        ("planner", HandoffTask::Plan) => {
            !snapshot.work_graph_present
                && matches!(
                    snapshot.route,
                    Some(ChangeRoute::FormalSpec | ChangeRoute::Delegated)
                )
        }
        ("spec_manager", HandoffTask::Specify) => {
            snapshot.work_graph_present
                && snapshot.spec_required
                && !snapshot.spec_present
                && matches!(snapshot.route, Some(ChangeRoute::FormalSpec))
        }
        ("implementer", HandoffTask::Implement) => {
            !snapshot.implementation_complete
                && matches!(
                    snapshot.route,
                    Some(ChangeRoute::Direct | ChangeRoute::Delegated | ChangeRoute::FormalSpec)
                )
        }
        ("repairer", HandoffTask::Repair) => {
            !snapshot.implementation_complete && matches!(snapshot.route, Some(ChangeRoute::Repair))
        }
        ("reviewer", HandoffTask::Review) => {
            snapshot.implementation_complete && snapshot.review_pending
        }
        ("operation_manager", HandoffTask::Supervise) => snapshot.supervision_requested,
        _ => false,
    }
}

/// Core-owned material for the handoff the Lead is allowed to emit. The model
/// cannot choose any of these values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadHandoffContext {
    pub handoff_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub from_session_id: String,
    pub from_principal_id: String,
    pub to_session_id: Option<String>,
    pub risk: RiskClass,
    pub assurance: Assurance,
    pub tool_pack_revision: String,
    pub allowed_paths: Vec<String>,
    pub forbidden_paths: Vec<String>,
    pub max_output_bytes: u32,
    pub inputs: serde_json::Value,
    pub evidence_refs: Vec<EvidenceRef>,
    pub context_manifest: ContextManifest,
    pub spec_revision: Option<u32>,
    pub work_graph_revision: Option<u32>,
    pub reviewer_role: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Build the handoff envelope for a validated routing decision. A decision that
/// escalates or performs no transition emits nothing.
pub fn routing_handoff(
    decision: &RoutingDecision,
    context: &LeadHandoffContext,
) -> Result<Option<HandoffEnvelope>, RoutingError> {
    if !decision.emits_handoff() {
        return Ok(None);
    }
    let expected_schema = decision
        .task
        .expected_schema(&decision.next_role)
        .ok_or(RoutingError::Schema)?;
    let read_only = role_is_read_only(&decision.next_role);
    Ok(Some(HandoffEnvelope {
        schema: crate::agent_handoff::HANDOFF_SCHEMA.into(),
        handoff_id: context.handoff_id.clone(),
        campaign_id: context.campaign_id.clone(),
        operation_id: context.operation_id.clone(),
        parent_handoff_id: None,
        correlation_id: context.correlation_id.clone(),
        idempotency_key: context.idempotency_key.clone(),
        from_role: "lead".into(),
        from_session_id: context.from_session_id.clone(),
        from_principal_id: context.from_principal_id.clone(),
        to_role: decision.next_role.clone(),
        to_session_id: context.to_session_id.clone(),
        task: decision.task,
        expected_schema: expected_schema.into(),
        inputs: context.inputs.clone(),
        constraints: HandoffConstraints {
            allowed_paths: context.allowed_paths.clone(),
            forbidden_paths: context.forbidden_paths.clone(),
            risk: context.risk,
            assurance: context.assurance,
            tool_pack_revision: context.tool_pack_revision.clone(),
            read_only,
            work_unit_id: None,
            candidate_sha: None,
            repair_packet_id: None,
            spec_revision: context.spec_revision,
            work_graph_revision: context.work_graph_revision,
            reviewer_role: context.reviewer_role.clone(),
            acceptance_criteria: Vec::new(),
            max_output_bytes: context.max_output_bytes,
        },
        evidence_refs: context.evidence_refs.clone(),
        lease_id: None,
        lease_generation: None,
        budget: HandoffBudget::default(),
        context_manifest: context.context_manifest.clone(),
        created_at: context.created_at.to_rfc3339(),
        expires_at: context.expires_at.to_rfc3339(),
        revision: 1,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> RoutingSnapshot {
        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.request_kind = Some(RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        snapshot.assurance = Assurance::Elevated;
        snapshot.stage = RoutingStage::Planning;
        snapshot
    }

    fn assert_route(plan: RoutingPlan, role: &str, task: HandoffTask) {
        let RoutingPlan::Deterministic(decision) = plan else {
            panic!("expected a deterministic decision");
        };
        assert_eq!(decision.next_role, role);
        assert_eq!(decision.task, task);
        assert!(!decision.escalate_to_owner);
    }

    #[test]
    fn formal_route_is_triage_plan_spec_implement_review_without_a_lead_artifact() {
        let mut snapshot = snapshot();
        assert_route(plan_route(&snapshot), "triage", HandoffTask::Triage);
        snapshot.triage_present = true;
        assert_route(plan_route(&snapshot), "planner", HandoffTask::Plan);
        snapshot.work_graph_present = true;
        snapshot.spec_required = true;
        snapshot.stage = RoutingStage::Specification;
        assert_route(plan_route(&snapshot), "spec_manager", HandoffTask::Specify);
        snapshot.spec_present = true;
        snapshot.stage = RoutingStage::Implementation;
        assert_route(plan_route(&snapshot), "implementer", HandoffTask::Implement);
        snapshot.implementation_complete = true;
        snapshot.review_pending = true;
        snapshot.stage = RoutingStage::Review;
        assert_route(plan_route(&snapshot), "reviewer", HandoffTask::Review);
        snapshot.review_pending = false;
        let RoutingPlan::Deterministic(done) = plan_route(&snapshot) else {
            panic!("expected done");
        };
        assert_eq!(done.next_role, "none");
        let value = serde_json::to_value(&done).unwrap();
        assert!(value.get("units").is_none());
        assert!(value.get("requirements").is_none());
        assert!(value.get("changeSet").is_none());
    }

    #[test]
    fn direct_route_skips_planner_and_spec() {
        let mut snapshot = snapshot();
        snapshot.route = Some(ChangeRoute::Direct);
        snapshot.triage_present = true;
        snapshot.stage = RoutingStage::Implementation;
        assert_route(plan_route(&snapshot), "implementer", HandoffTask::Implement);
    }

    #[test]
    fn repair_route_uses_the_repairer_not_the_implementer() {
        let mut snapshot = snapshot();
        snapshot.route = Some(ChangeRoute::Repair);
        snapshot.request_kind = Some(RequestKind::Repair);
        snapshot.triage_present = true;
        snapshot.stage = RoutingStage::Implementation;
        assert_route(plan_route(&snapshot), "repairer", HandoffTask::Repair);
    }

    #[test]
    fn informational_route_has_no_agent_handoff() {
        let mut snapshot = snapshot();
        snapshot.request_kind = Some(RequestKind::Informational);
        snapshot.route = Some(ChangeRoute::NoAgent);
        snapshot.triage_present = true;
        let RoutingPlan::Deterministic(decision) = plan_route(&snapshot) else {
            panic!("expected deterministic");
        };
        assert_eq!(decision.next_role, "none");
        assert!(!decision.emits_handoff());
    }

    #[test]
    fn hard_stop_owner_hold_and_terminal_state_never_route_work() {
        let mut snapshot = snapshot();
        snapshot.triage_present = true;
        snapshot.hard_stop = true;
        let RoutingPlan::Deterministic(decision) = plan_route(&snapshot) else {
            panic!("expected deterministic");
        };
        assert_eq!(decision.next_role, "owner");
        assert!(decision.escalate_to_owner);
        assert!(validate_routing_decision(&snapshot, &decision).is_ok());

        snapshot.hard_stop = false;
        snapshot.owner_hold = true;
        let RoutingPlan::Deterministic(decision) = plan_route(&snapshot) else {
            panic!("expected deterministic");
        };
        assert_eq!(decision.next_role, "owner");

        snapshot.owner_hold = false;
        snapshot.campaign_terminal = true;
        let RoutingPlan::Deterministic(decision) = plan_route(&snapshot) else {
            panic!("expected deterministic");
        };
        assert_eq!(decision.next_role, "none");
    }

    #[test]
    fn ambiguous_state_requires_the_model_and_validation_rejects_artifact_targets() {
        let mut snapshot = snapshot();
        snapshot.request_kind = None;
        snapshot.triage_present = false;
        snapshot.triage_ambiguous = true;
        assert!(matches!(
            plan_route(&snapshot),
            RoutingPlan::ModelRequired { .. }
        ));

        let mut valid = RoutingDecision::route(
            &snapshot,
            "triage",
            HandoffTask::Triage,
            "ambiguous classification needs triage",
            50,
        );
        snapshot.triage_present = false;
        snapshot.triage_ambiguous = false;
        assert!(validate_routing_decision(&snapshot, &valid).is_ok());

        snapshot.work_graph_present = true;
        valid.next_role = "planner".into();
        valid.task = HandoffTask::Plan;
        assert!(matches!(
            validate_routing_decision(&snapshot, &valid),
            Err(RoutingError::NotPermitted(_))
        ));

        valid.next_role = "implementer".into();
        valid.task = HandoffTask::Implement;
        assert!(matches!(
            validate_routing_decision(&snapshot, &valid),
            Err(RoutingError::NotPermitted(_))
        ));

        let mut artifact =
            RoutingDecision::route(&snapshot, "planner", HandoffTask::Plan, "plan", 100);
        artifact.reason = "x".repeat(3_000);
        assert_eq!(
            validate_routing_decision(&snapshot, &artifact),
            Err(RoutingError::Identity)
        );
    }

    #[test]
    fn a_model_cannot_choose_none_before_the_route_is_complete() {
        let mut snapshot = snapshot();
        snapshot.triage_present = false;
        let none = RoutingDecision::none(&snapshot, "skip everything");
        assert!(matches!(
            validate_routing_decision(&snapshot, &none),
            Err(RoutingError::NotPermitted(_))
        ));
        snapshot.triage_present = true;
        snapshot.work_graph_present = false;
        assert!(matches!(
            validate_routing_decision(&snapshot, &none),
            Err(RoutingError::NotPermitted(_))
        ));
        snapshot.work_graph_present = true;
        snapshot.spec_required = true;
        snapshot.spec_present = false;
        assert!(matches!(
            validate_routing_decision(&snapshot, &none),
            Err(RoutingError::NotPermitted(_))
        ));
        snapshot.spec_present = true;
        snapshot.implementation_complete = false;
        assert!(matches!(
            validate_routing_decision(&snapshot, &none),
            Err(RoutingError::NotPermitted(_))
        ));
        snapshot.implementation_complete = true;
        snapshot.review_pending = true;
        assert!(matches!(
            validate_routing_decision(&snapshot, &none),
            Err(RoutingError::NotPermitted(_))
        ));
        snapshot.review_pending = false;
        validate_routing_decision(&snapshot, &none).unwrap();
    }

    #[test]
    fn supervision_can_route_before_triage_is_recorded() {
        let mut snapshot = snapshot();
        snapshot.triage_present = false;
        snapshot.supervision_requested = true;
        let RoutingPlan::Deterministic(decision) = plan_route(&snapshot) else {
            panic!("expected deterministic supervision");
        };
        assert_eq!(decision.next_role, "operation_manager");
        validate_routing_decision(&snapshot, &decision).unwrap();
        snapshot.supervision_requested = false;
        assert!(matches!(
            plan_route(&snapshot),
            RoutingPlan::ModelRequired { .. } | RoutingPlan::Deterministic(_)
        ));
    }

    #[test]
    fn routing_decision_has_no_artifact_authority_fields() {
        let snapshot = snapshot();
        let decision = RoutingDecision::route(
            &snapshot,
            "planner",
            HandoffTask::Plan,
            "needs decomposition",
            100,
        );
        let value = serde_json::to_value(&decision).unwrap();
        for forbidden in [
            "units",
            "requirements",
            "changeSet",
            "verdict",
            "approved",
            "authorization",
            "budgetOverride",
        ] {
            assert!(value.get(forbidden).is_none(), "{forbidden}");
        }
        let extended = serde_json::json!({
            "schema": ROUTING_SCHEMA,
            "campaignId": "campaign-1",
            "operationId": "operation-1",
            "nextRole": "planner",
            "task": "plan",
            "reason": "needs decomposition",
            "escalateToOwner": false,
            "confidence": 100,
            "units": []
        });
        assert!(serde_json::from_value::<RoutingDecision>(extended).is_err());
    }

    #[test]
    fn lead_handoff_uses_the_role_schema_and_core_echoes() {
        let mut snapshot = snapshot();
        snapshot.triage_present = true;
        let decision = RoutingDecision::route(
            &snapshot,
            "planner",
            HandoffTask::Plan,
            "needs decomposition",
            100,
        );
        let context = LeadHandoffContext {
            handoff_id: "handoff-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            correlation_id: "correlation-1".into(),
            idempotency_key: "key-1".into(),
            from_session_id: "session-lead".into(),
            from_principal_id: "principal-lead".into(),
            to_session_id: None,
            risk: RiskClass::R1,
            assurance: Assurance::Standard,
            tool_pack_revision: "lead-2026-11-25.1".into(),
            allowed_paths: vec!["native/src".into()],
            forbidden_paths: Vec::new(),
            max_output_bytes: 65_536,
            inputs: serde_json::json!({"objective": "change"}),
            evidence_refs: Vec::new(),
            context_manifest: ContextManifest {
                artifact_refs: vec!["spec-1".into()],
                compaction_count: 0,
                summary_sha256: None,
            },
            spec_revision: Some(1),
            work_graph_revision: None,
            reviewer_role: None,
            created_at: Utc::now(),
            expires_at: Utc::now() + chrono::Duration::minutes(15),
        };
        let handoff = routing_handoff(&decision, &context).unwrap().unwrap();
        assert_eq!(handoff.expected_schema, "factory.work_graph.v1");
        assert!(handoff.constraints.read_only);
        assert_eq!(handoff.constraints.risk, RiskClass::R1);
        assert_eq!(handoff.constraints.assurance, Assurance::Standard);
        let escalated = RoutingDecision::owner(&snapshot, "owner decision");
        assert!(routing_handoff(&escalated, &context).unwrap().is_none());
    }
}
