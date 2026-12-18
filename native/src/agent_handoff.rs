//! `factory.handoff.v1` envelope, validation and deterministic replay contract.
//!
//! Core mediates every cross-role request. A role agent never calls another
//! role: it returns a typed output to Core, and Core emits the next handoff.
//! The envelope is untrusted input. Validation runs in the contract order:
//!
//! 1. shape, schema literal, unknown fields and authority-field rejection;
//! 2. identifier/timestamp syntax needed to form the idempotency key;
//! 3. replay lookup by the five-field key. A matching canonical digest returns
//!    the prior durable receipt unchanged even when the envelope has expired,
//!    its lease was released or the campaign is terminal;
//! 4. only a new key proceeds through edge, parent/depth, state, expiry,
//!    session/principal, lease, path/risk/assurance, byte and context checks.
//!
//! `risk` and `assurance` are Core-frozen echoes. A model may not raise or
//! lower them here. `handoff_id`, `created_at`, `expires_at`, `revision` and
//! the output-only `core_receipt` are excluded from the request digest.
//!
//! Decision mechanism: `DETERMINISTIC`.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::agentic::Assurance;
use crate::lead::RiskClass;

pub const HANDOFF_SCHEMA: &str = "factory.handoff.v1";
/// Contract default from `agent_runtime_policy`. A persisted policy revision
/// overrides it; this constant is only the fallback for a pure validation test.
pub const DEFAULT_MAX_HANDOFF_BYTES: usize = 262_144;
pub const DEFAULT_MAX_HANDOFF_DEPTH: u32 = 8;

/// Canonical model-backed role ids. Deterministic roles receive a typed Core
/// job, not this envelope.
pub const MODEL_ROLES: [&str; 10] = [
    "lead",
    "triage",
    "planner",
    "spec_manager",
    "explorer",
    "librarian",
    "implementer",
    "repairer",
    "reviewer",
    "supervisor",
];

/// Seeded reviewer execution roles. The contract role `reviewer` carries a
/// `reviewer_role`; this set keeps the frozen six-role plan lossless while the
/// per-role reviewer sessions land.
pub const REVIEWER_EXECUTION_ROLES: [&str; 6] = [
    "reviewer_functional",
    "reviewer_architecture",
    "reviewer_code_quality",
    "reviewer_security",
    "reviewer_testing",
    "reviewer_operability",
];

/// Exact frozen reviewer wire values. A handoff or receipt may use only these
/// values; `semantic_reviewer` is an execution route, not a reviewer role.
pub const FROZEN_REVIEWER_ROLES: [&str; 6] = [
    "FUNCTIONAL",
    "ARCHITECTURE",
    "CODE_QUALITY",
    "SECURITY",
    "TESTING",
    "OPERABILITY",
];

/// The one execution role that may carry a frozen reviewer role. This is a
/// code-owned 1:1 mapping; a handoff cannot remap one reviewer role to another
/// execution role.
pub fn reviewer_execution_role(reviewer_role: &str) -> Option<&'static str> {
    crate::planning::ReviewerRole::parse(reviewer_role).map(crate::agent_roles::reviewer_role_slug)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffTask {
    Route,
    Triage,
    Plan,
    Specify,
    Explore,
    Research,
    Implement,
    Repair,
    Review,
    Supervise,
}

impl HandoffTask {
    pub const ALL: [Self; 10] = [
        Self::Route,
        Self::Triage,
        Self::Plan,
        Self::Specify,
        Self::Explore,
        Self::Research,
        Self::Implement,
        Self::Repair,
        Self::Review,
        Self::Supervise,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Route => "route",
            Self::Triage => "triage",
            Self::Plan => "plan",
            Self::Specify => "specify",
            Self::Explore => "explore",
            Self::Research => "research",
            Self::Implement => "implement",
            Self::Repair => "repair",
            Self::Review => "review",
            Self::Supervise => "supervise",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "route" => Some(Self::Route),
            "triage" => Some(Self::Triage),
            "plan" => Some(Self::Plan),
            "specify" => Some(Self::Specify),
            "explore" => Some(Self::Explore),
            "research" => Some(Self::Research),
            "implement" => Some(Self::Implement),
            "repair" => Some(Self::Repair),
            "review" => Some(Self::Review),
            "supervise" => Some(Self::Supervise),
            _ => None,
        }
    }

    /// The expected output schema for this task. Only `route` is dynamic: it
    /// returns the target role's own output schema.
    pub fn expected_schema(self, to_role: &str) -> Option<&'static str> {
        match self {
            Self::Triage => Some("factory.triage_decision.v1"),
            Self::Plan => Some("factory.work_graph.v1"),
            Self::Specify => Some("factory.spec_draft.v1"),
            Self::Explore => Some("factory.evidence_pack.v1"),
            Self::Research => Some("factory.knowledge_pack.v1"),
            Self::Implement | Self::Repair => Some("factory.change_set.v1"),
            Self::Review => Some("factory.review_receipt.v1"),
            Self::Supervise => Some("factory.supervision_finding.v1"),
            Self::Route => role_output_schema(to_role),
        }
    }

    pub fn requires_evidence(self) -> bool {
        matches!(
            self,
            Self::Explore | Self::Research | Self::Implement | Self::Repair | Self::Review
        )
    }
}

pub fn role_output_schema(role: &str) -> Option<&'static str> {
    match role {
        "lead" => Some("factory.routing_decision.v1"),
        "triage" => Some("factory.triage_decision.v1"),
        "planner" => Some("factory.work_graph.v1"),
        "spec_manager" => Some("factory.spec_draft.v1"),
        "explorer" => Some("factory.evidence_pack.v1"),
        "librarian" => Some("factory.knowledge_pack.v1"),
        "implementer" | "repairer" => Some("factory.change_set.v1"),
        "reviewer"
        | "reviewer_functional"
        | "reviewer_architecture"
        | "reviewer_code_quality"
        | "reviewer_security"
        | "reviewer_testing"
        | "reviewer_operability" => Some("factory.review_receipt.v1"),
        "supervisor" => Some("factory.supervision_finding.v1"),
        _ => None,
    }
}

pub fn is_canonical_model_role(role: &str) -> bool {
    MODEL_ROLES.contains(&role)
        || REVIEWER_EXECUTION_ROLES.contains(&role)
        || role == "semantic_reviewer"
}

pub fn role_is_read_only(role: &str) -> bool {
    matches!(
        role,
        "lead"
            | "triage"
            | "planner"
            | "spec_manager"
            | "explorer"
            | "librarian"
            | "reviewer"
            | "supervisor"
            | "semantic_reviewer"
    ) || REVIEWER_EXECUTION_ROLES.contains(&role)
}

pub fn role_requires_lease(role: &str) -> bool {
    matches!(role, "implementer" | "repairer")
}

/// The Lead is the only model role that emits handoffs. The Supervisor, Planner
/// and every specialist agent return their typed output to Core; they never
/// emit a cross-role request. Core-originated handoffs use a Core-owned Lead
/// session, not another role's identity.
pub fn role_can_emit(role: &str) -> bool {
    role == "lead"
}

/// Allowed task edge. A role never hands off to itself, and only the Lead may
/// originate the edge in the S2 topology.
pub fn allowed_edge(from_role: &str, to_role: &str, task: HandoffTask) -> bool {
    if from_role == to_role || !role_can_emit(from_role) || !is_canonical_model_role(to_role) {
        return false;
    }
    match task {
        HandoffTask::Route => true,
        HandoffTask::Triage => to_role == "triage",
        HandoffTask::Plan => to_role == "planner",
        HandoffTask::Specify => to_role == "spec_manager",
        HandoffTask::Explore => to_role == "explorer",
        HandoffTask::Research => to_role == "librarian",
        HandoffTask::Implement => to_role == "implementer",
        HandoffTask::Repair => to_role == "repairer",
        HandoffTask::Review => to_role == "reviewer" || REVIEWER_EXECUTION_ROLES.contains(&to_role),
        HandoffTask::Supervise => to_role == "supervisor",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffEnvelope {
    pub schema: String,
    pub handoff_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    #[serde(default)]
    pub parent_handoff_id: Option<String>,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub from_role: String,
    pub from_session_id: String,
    pub from_principal_id: String,
    pub to_role: String,
    #[serde(default)]
    pub to_session_id: Option<String>,
    pub task: HandoffTask,
    pub expected_schema: String,
    pub inputs: Value,
    pub constraints: HandoffConstraints,
    pub evidence_refs: Vec<EvidenceRef>,
    #[serde(default)]
    pub lease_id: Option<String>,
    #[serde(default)]
    pub lease_generation: Option<u64>,
    pub budget: HandoffBudget,
    pub context_manifest: ContextManifest,
    pub created_at: String,
    pub expires_at: String,
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffConstraints {
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub forbidden_paths: Vec<String>,
    pub risk: RiskClass,
    pub assurance: Assurance,
    pub tool_pack_revision: String,
    pub read_only: bool,
    #[serde(default)]
    pub work_unit_id: Option<String>,
    #[serde(default)]
    pub candidate_sha: Option<String>,
    #[serde(default)]
    pub repair_packet_id: Option<String>,
    #[serde(default)]
    pub spec_revision: Option<u32>,
    #[serde(default)]
    pub work_graph_revision: Option<u32>,
    #[serde(default)]
    pub reviewer_role: Option<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    pub max_output_bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRef {
    pub r#ref: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffBudget {
    /// Telemetry only. A handoff never grants or widens monetary authority.
    pub telemetry_only: bool,
}

impl Default for HandoffBudget {
    fn default() -> Self {
        Self {
            telemetry_only: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextManifest {
    #[serde(default)]
    pub artifact_refs: Vec<String>,
    #[serde(default)]
    pub compaction_count: u32,
    #[serde(default)]
    pub summary_sha256: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HandoffState {
    Created,
    Validated,
    Dispatched,
    Accepted,
    Running,
    Completed,
    Failed,
    Rejected,
    Cancelled,
    Expired,
}

impl HandoffState {
    pub const ALL: [Self; 10] = [
        Self::Created,
        Self::Validated,
        Self::Dispatched,
        Self::Accepted,
        Self::Running,
        Self::Completed,
        Self::Failed,
        Self::Rejected,
        Self::Cancelled,
        Self::Expired,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Validated => "VALIDATED",
            Self::Dispatched => "DISPATCHED",
            Self::Accepted => "ACCEPTED",
            Self::Running => "RUNNING",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
            Self::Rejected => "REJECTED",
            Self::Cancelled => "CANCELLED",
            Self::Expired => "EXPIRED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "CREATED" => Self::Created,
            "VALIDATED" => Self::Validated,
            "DISPATCHED" => Self::Dispatched,
            "ACCEPTED" => Self::Accepted,
            "RUNNING" => Self::Running,
            "COMPLETED" => Self::Completed,
            "FAILED" => Self::Failed,
            "REJECTED" => Self::Rejected,
            "CANCELLED" => Self::Cancelled,
            "EXPIRED" => Self::Expired,
            _ => return None,
        })
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Rejected | Self::Cancelled | Self::Expired
        )
    }

    /// Every transition has a durable receipt, and only Core performs one.
    pub fn can_transition_to(self, next: Self) -> bool {
        match self {
            Self::Created => matches!(
                next,
                Self::Validated | Self::Rejected | Self::Cancelled | Self::Expired
            ),
            Self::Validated => matches!(
                next,
                Self::Dispatched | Self::Rejected | Self::Cancelled | Self::Expired
            ),
            Self::Dispatched => matches!(
                next,
                Self::Accepted | Self::Failed | Self::Rejected | Self::Cancelled | Self::Expired
            ),
            Self::Accepted => matches!(
                next,
                Self::Running | Self::Failed | Self::Rejected | Self::Cancelled | Self::Expired
            ),
            Self::Running => matches!(
                next,
                Self::Completed | Self::Failed | Self::Cancelled | Self::Expired
            ),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoffReceipt {
    pub handoff_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub from_role: String,
    pub to_role: String,
    pub task: HandoffTask,
    pub idempotency_key: String,
    pub request_digest: String,
    pub state: HandoffState,
    /// True only when this receipt is a replay of a prior durable receipt.
    pub replayed: bool,
    pub core_actor: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffAdmission {
    pub receipt: HandoffReceipt,
    /// True when the previous durable receipt is returned unchanged.
    pub replayed: bool,
}

/// Facts Core must load from durable state before accepting a new handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffFacts {
    pub campaign_terminal: bool,
    pub operation_belongs_to_campaign: bool,
    pub frozen_risk: RiskClass,
    pub frozen_assurance: Assurance,
    /// Ancestor ids, nearest first. `parent_handoff_id` must be the first.
    pub parent_chain: Vec<String>,
    pub max_depth: u32,
    pub max_handoff_bytes: usize,
    /// Exact compiled tool-pack revision Core froze for the target role.
    pub expected_tool_pack_revision: String,
    /// Real output bound derived from the route's verified output tokens.
    pub max_output_bytes: u32,
    pub forbidden_paths: Vec<String>,
    pub from_session: Option<SessionBinding>,
    pub to_session: Option<SessionBinding>,
    pub lease: Option<LeaseBinding>,
    /// Frozen project/lease scope. Empty means the deployment has no path
    /// restriction, never "any absolute path".
    pub allowed_paths: Vec<String>,
}

impl HandoffFacts {
    /// Minimal unconstrained facts for pure contract tests. Runtime callers
    /// must load real sessions, leases and frozen scope.
    pub fn unconstrained(risk: RiskClass, assurance: Assurance) -> Self {
        Self {
            campaign_terminal: false,
            operation_belongs_to_campaign: true,
            frozen_risk: risk,
            frozen_assurance: assurance,
            parent_chain: Vec::new(),
            max_depth: DEFAULT_MAX_HANDOFF_DEPTH,
            max_handoff_bytes: DEFAULT_MAX_HANDOFF_BYTES,
            expected_tool_pack_revision: String::new(),
            max_output_bytes: 65_536,
            forbidden_paths: Vec::new(),
            from_session: None,
            to_session: None,
            lease: None,
            allowed_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBinding {
    pub session_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub role: String,
    pub principal_id: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaseBinding {
    pub lease_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub work_unit_id: String,
    pub role: String,
    pub principal_id: String,
    pub session_id: String,
    pub generation: u64,
    pub state: String,
    pub paths: Vec<String>,
    pub expires_at: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum HandoffError {
    #[error("handoff schema is invalid: {0}")]
    SchemaInvalid(String),
    #[error("handoff bytes exceed the policy bound")]
    BytesExceeded,
    #[error("handoff authority or credential field is forbidden: {0}")]
    AuthorityField(String),
    #[error("handoff role is unknown: {0}")]
    RoleUnknown(String),
    #[error("handoff edge is forbidden for {from} -> {to} ({task})")]
    RoleEdgeForbidden {
        from: String,
        to: String,
        task: String,
    },
    #[error("handoff expected schema is not registered for the task")]
    SchemaUnsupported,
    #[error("handoff session does not belong to the from role/principal")]
    SessionMismatch,
    #[error("handoff principal/role binding is invalid")]
    PrincipalMismatch,
    #[error("handoff lease is missing, expired, fenced or out of scope")]
    LeaseInvalid,
    #[error("handoff path, tool, risk or assurance exceeds the frozen scope")]
    ScopeViolation,
    #[error("handoff has expired")]
    Expired,
    #[error("handoff idempotency key was already used with a different request digest")]
    Duplicate,
    #[error("handoff campaign or operation is cancelled or terminal")]
    Cancelled,
    #[error("handoff parent chain contains a cycle")]
    ParentCycle,
    #[error("handoff parent depth exceeds the policy")]
    DepthExceeded,
    #[error("handoff context manifest is invalid")]
    ContextInvalid,
    #[error("handoff state does not allow this transition")]
    StateRejected,
    #[error("handoff receipt identity does not match the envelope")]
    ReceiptMismatch,
}

impl HandoffError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::SchemaInvalid(_) => "HANDOFF_SCHEMA_INVALID",
            Self::BytesExceeded => "HANDOFF_BYTES_EXCEEDED",
            Self::AuthorityField(_) => "HANDOFF_AUTHORITY_FIELD_FORBIDDEN",
            Self::RoleUnknown(_) => "HANDOFF_ROLE_UNKNOWN",
            Self::RoleEdgeForbidden { .. } => "HANDOFF_ROLE_EDGE_FORBIDDEN",
            Self::SchemaUnsupported => "HANDOFF_SCHEMA_UNSUPPORTED",
            Self::SessionMismatch => "HANDOFF_SESSION_MISMATCH",
            Self::PrincipalMismatch => "HANDOFF_PRINCIPAL_MISMATCH",
            Self::LeaseInvalid => "HANDOFF_LEASE_INVALID",
            Self::ScopeViolation => "HANDOFF_SCOPE_VIOLATION",
            Self::Expired => "HANDOFF_EXPIRED",
            Self::Duplicate => "HANDOFF_DUPLICATE",
            Self::Cancelled => "HANDOFF_CANCELLED",
            Self::ParentCycle => "HANDOFF_PARENT_CYCLE",
            Self::DepthExceeded => "HANDOFF_DEPTH_EXCEEDED",
            Self::ContextInvalid => "HANDOFF_CONTEXT_INVALID",
            Self::StateRejected => "HANDOFF_STATE_REJECTED",
            Self::ReceiptMismatch => "HANDOFF_RECEIPT_MISMATCH",
        }
    }
}

const AUTHORITY_FIELDS: [&str; 18] = [
    "approved",
    "authorized",
    "authorization",
    "accepted",
    "permission",
    "merge",
    "deploy",
    "budget",
    "budget_override",
    "cost",
    "lease",
    "lease_override",
    "credential",
    "secret",
    "access_token",
    "tool_pack",
    "scope",
    "allow",
];

impl HandoffEnvelope {
    /// Canonical digest over the immutable request fields. `handoff_id`,
    /// timestamps, revision and the output-only receipt are excluded so a
    /// retry under the same key is a replay, not a conflict.
    pub fn canonical_digest(&self) -> String {
        let value = serde_json::json!({
            "schema": self.schema,
            "campaign_id": self.campaign_id,
            "operation_id": self.operation_id,
            "parent_handoff_id": self.parent_handoff_id,
            "correlation_id": self.correlation_id,
            "idempotency_key": self.idempotency_key,
            "from_role": self.from_role,
            "from_session_id": self.from_session_id,
            "from_principal_id": self.from_principal_id,
            "to_role": self.to_role,
            "to_session_id": self.to_session_id,
            "task": self.task,
            "expected_schema": self.expected_schema,
            "inputs": self.inputs,
            "constraints": self.constraints,
            "evidence_refs": self.evidence_refs,
            "lease_id": self.lease_id,
            "lease_generation": self.lease_generation,
            "budget": self.budget,
            "context_manifest": self.context_manifest,
        });
        sha256_hex(canonical_json(&value).as_bytes())
    }

    /// Shape/syntax validation shared by replay and new admission. This runs
    /// before the idempotency lookup; it never performs an edge/lease/expiry
    /// check.
    pub fn validate_shape(&self, max_bytes: usize) -> Result<(), HandoffError> {
        if self.schema != HANDOFF_SCHEMA {
            return Err(HandoffError::SchemaInvalid(format!(
                "schema must be {HANDOFF_SCHEMA}"
            )));
        }
        for (field, value) in [
            ("handoff_id", self.handoff_id.as_str()),
            ("campaign_id", self.campaign_id.as_str()),
            ("operation_id", self.operation_id.as_str()),
            ("correlation_id", self.correlation_id.as_str()),
            ("idempotency_key", self.idempotency_key.as_str()),
            ("from_role", self.from_role.as_str()),
            ("from_session_id", self.from_session_id.as_str()),
            ("from_principal_id", self.from_principal_id.as_str()),
            ("to_role", self.to_role.as_str()),
            ("expected_schema", self.expected_schema.as_str()),
            (
                "tool_pack_revision",
                self.constraints.tool_pack_revision.as_str(),
            ),
        ] {
            validate_identifier(field, value)?;
        }
        if self.revision == 0 {
            return Err(HandoffError::SchemaInvalid(
                "revision must be positive".into(),
            ));
        }
        if !self.budget.telemetry_only {
            return Err(HandoffError::AuthorityField("budget.telemetry_only".into()));
        }
        if !is_canonical_model_role(&self.from_role) {
            return Err(HandoffError::RoleUnknown(self.from_role.clone()));
        }
        if !is_canonical_model_role(&self.to_role) {
            return Err(HandoffError::RoleUnknown(self.to_role.clone()));
        }
        if self.from_role == self.to_role {
            return Err(HandoffError::RoleEdgeForbidden {
                from: self.from_role.clone(),
                to: self.to_role.clone(),
                task: self.task.as_str().into(),
            });
        }
        let created = parse_timestamp("created_at", &self.created_at)?;
        let expires = parse_timestamp("expires_at", &self.expires_at)?;
        if expires <= created {
            return Err(HandoffError::SchemaInvalid(
                "expires_at must be after created_at".into(),
            ));
        }
        if self.constraints.max_output_bytes == 0 {
            return Err(HandoffError::SchemaInvalid(
                "max_output_bytes must be positive".into(),
            ));
        }
        if self.constraints.read_only != role_is_read_only(&self.to_role) {
            return Err(HandoffError::ScopeViolation);
        }
        if self.inputs.is_null() || !self.inputs.is_object() {
            return Err(HandoffError::SchemaInvalid(
                "inputs must be a JSON object".into(),
            ));
        }
        if self.lease_id.is_some() != self.lease_generation.is_some() {
            return Err(HandoffError::LeaseInvalid);
        }
        if self.lease_generation == Some(0) {
            return Err(HandoffError::LeaseInvalid);
        }
        if let Some(reviewer_role) = &self.constraints.reviewer_role
            && !FROZEN_REVIEWER_ROLES.contains(&reviewer_role.as_str())
        {
            return Err(HandoffError::SchemaUnsupported);
        }
        for path in &self.constraints.allowed_paths {
            if !crate::lead::is_safe_scope_path(path) {
                return Err(HandoffError::ScopeViolation);
            }
        }
        for path in &self.constraints.forbidden_paths {
            if !crate::lead::is_safe_relative_path(path) {
                return Err(HandoffError::ScopeViolation);
            }
        }
        for reference in &self.evidence_refs {
            validate_identifier("evidence_ref", &reference.r#ref)?;
            if !is_sha256(&reference.sha256) {
                return Err(HandoffError::SchemaInvalid(
                    "evidence sha256 must be 64 lowercase hex characters".into(),
                ));
            }
        }
        if self.task.requires_evidence() && self.evidence_refs.is_empty() {
            return Err(HandoffError::SchemaInvalid(
                "an evidence-bearing task requires at least one evidence ref".into(),
            ));
        }
        reject_authority_fields(&self.inputs, "inputs")?;
        let encoded = serde_json::to_vec(self)
            .map_err(|_| HandoffError::SchemaInvalid("envelope encoding".into()))?;
        if encoded.len() > max_bytes {
            return Err(HandoffError::BytesExceeded);
        }
        Ok(())
    }

    /// Full validation for a **new** handoff. Replay is handled before this by
    /// [`admit_handoff`]; a replay must never fail because of these checks.
    pub fn validate_new(
        &self,
        facts: &HandoffFacts,
        now: DateTime<Utc>,
    ) -> Result<HandoffReceipt, HandoffError> {
        self.validate_shape(facts.max_handoff_bytes)?;
        self.validate_edge()?;
        self.validate_context()?;
        if facts.campaign_terminal {
            return Err(HandoffError::Cancelled);
        }
        if !facts.operation_belongs_to_campaign {
            return Err(HandoffError::Cancelled);
        }
        if parse_timestamp("expires_at", &self.expires_at)? <= now {
            return Err(HandoffError::Expired);
        }
        self.validate_parent(facts)?;
        self.validate_sessions(facts)?;
        self.validate_lease(facts, now)?;
        self.validate_scope(facts)?;
        self.validate_task_constraints()?;
        Ok(HandoffReceipt {
            handoff_id: self.handoff_id.clone(),
            campaign_id: self.campaign_id.clone(),
            operation_id: self.operation_id.clone(),
            from_role: self.from_role.clone(),
            to_role: self.to_role.clone(),
            task: self.task,
            idempotency_key: self.idempotency_key.clone(),
            request_digest: self.canonical_digest(),
            state: HandoffState::Validated,
            replayed: false,
            core_actor: "core".into(),
            detail: String::new(),
            created_at: now.to_rfc3339(),
        })
    }

    fn validate_task_constraints(&self) -> Result<(), HandoffError> {
        match self.task {
            HandoffTask::Repair => {
                if self
                    .constraints
                    .candidate_sha
                    .as_deref()
                    .is_none_or(str::is_empty)
                    || self
                        .constraints
                        .repair_packet_id
                        .as_deref()
                        .is_none_or(str::is_empty)
                    || self.constraints.spec_revision.is_none()
                    || self.constraints.work_graph_revision.is_none()
                {
                    return Err(HandoffError::ScopeViolation);
                }
            }
            HandoffTask::Review => {
                if self
                    .constraints
                    .candidate_sha
                    .as_deref()
                    .is_none_or(str::is_empty)
                    || self.constraints.spec_revision.is_none()
                    || self.constraints.work_graph_revision.is_none()
                {
                    return Err(HandoffError::ScopeViolation);
                }
            }
            HandoffTask::Implement => {
                if self
                    .constraints
                    .work_unit_id
                    .as_deref()
                    .is_none_or(str::is_empty)
                    || self.constraints.spec_revision.is_none()
                    || self.constraints.work_graph_revision.is_none()
                {
                    return Err(HandoffError::ScopeViolation);
                }
            }
            HandoffTask::Specify => {
                if self.constraints.spec_revision.is_none()
                    || self.constraints.work_graph_revision.is_none()
                {
                    return Err(HandoffError::ScopeViolation);
                }
            }
            _ => {}
        }
        if self.constraints.work_graph_revision == Some(0)
            || self.constraints.spec_revision == Some(0)
        {
            return Err(HandoffError::ScopeViolation);
        }
        Ok(())
    }

    fn validate_edge(&self) -> Result<(), HandoffError> {
        if !role_can_emit(&self.from_role) {
            return Err(HandoffError::RoleEdgeForbidden {
                from: self.from_role.clone(),
                to: self.to_role.clone(),
                task: self.task.as_str().into(),
            });
        }
        if !allowed_edge(&self.from_role, &self.to_role, self.task) {
            return Err(HandoffError::RoleEdgeForbidden {
                from: self.from_role.clone(),
                to: self.to_role.clone(),
                task: self.task.as_str().into(),
            });
        }
        let expected = self
            .task
            .expected_schema(&self.to_role)
            .ok_or(HandoffError::SchemaUnsupported)?;
        if self.expected_schema != expected {
            return Err(HandoffError::SchemaUnsupported);
        }
        Ok(())
    }

    fn validate_parent(&self, facts: &HandoffFacts) -> Result<(), HandoffError> {
        if let Some(parent) = &self.parent_handoff_id {
            if parent == &self.handoff_id {
                return Err(HandoffError::ParentCycle);
            }
            if facts.parent_chain.first() != Some(parent) {
                if facts.parent_chain.iter().any(|entry| entry == parent) {
                    return Err(HandoffError::ParentCycle);
                }
                return Err(HandoffError::ParentCycle);
            }
            let unique = facts.parent_chain.iter().collect::<BTreeSet<_>>();
            if unique.len() != facts.parent_chain.len() {
                return Err(HandoffError::ParentCycle);
            }
            if facts
                .parent_chain
                .iter()
                .any(|entry| entry == &self.handoff_id)
            {
                return Err(HandoffError::ParentCycle);
            }
            if facts.parent_chain.len() as u32 + 1 > facts.max_depth {
                return Err(HandoffError::DepthExceeded);
            }
        } else if !facts.parent_chain.is_empty() {
            return Err(HandoffError::SchemaInvalid(
                "a root handoff must not have a parent chain".into(),
            ));
        }
        Ok(())
    }

    fn validate_sessions(&self, facts: &HandoffFacts) -> Result<(), HandoffError> {
        let Some(session) = &facts.from_session else {
            return Err(HandoffError::SessionMismatch);
        };
        if session.session_id != self.from_session_id
            || session.campaign_id != self.campaign_id
            || session.operation_id != self.operation_id
            || session.role != self.from_role
            || !session.active
        {
            return Err(HandoffError::SessionMismatch);
        }
        if session.principal_id != self.from_principal_id {
            return Err(HandoffError::PrincipalMismatch);
        }
        if let Some(to_session_id) = &self.to_session_id {
            let Some(target) = &facts.to_session else {
                return Err(HandoffError::SessionMismatch);
            };
            if target.session_id != *to_session_id
                || target.campaign_id != self.campaign_id
                || target.operation_id != self.operation_id
                || target.role != self.to_role
            {
                return Err(HandoffError::SessionMismatch);
            }
            if !target.active {
                return Err(HandoffError::SessionMismatch);
            }
            if target.principal_id == self.from_principal_id {
                return Err(HandoffError::PrincipalMismatch);
            }
        }
        Ok(())
    }

    fn validate_lease(&self, facts: &HandoffFacts, now: DateTime<Utc>) -> Result<(), HandoffError> {
        if role_requires_lease(&self.to_role) {
            let Some(lease_id) = &self.lease_id else {
                return Err(HandoffError::LeaseInvalid);
            };
            let Some(lease) = &facts.lease else {
                return Err(HandoffError::LeaseInvalid);
            };
            let Some(target) = &facts.to_session else {
                return Err(HandoffError::LeaseInvalid);
            };
            let Some(work_unit_id) = self.constraints.work_unit_id.as_deref() else {
                return Err(HandoffError::LeaseInvalid);
            };
            if lease.lease_id != *lease_id
                || lease.campaign_id != self.campaign_id
                || lease.operation_id != self.operation_id
                || lease.work_unit_id != work_unit_id
                || lease.role != self.to_role
                || lease.principal_id != target.principal_id
                || lease.session_id != target.session_id
                || lease.state != "ACTIVE"
                || self.lease_generation != Some(lease.generation)
                || lease.generation == 0
                || parse_timestamp("lease.expires_at", &lease.expires_at)? <= now
                || self.constraints.allowed_paths.is_empty()
            {
                return Err(HandoffError::LeaseInvalid);
            }
            for path in &self.constraints.allowed_paths {
                if !lease
                    .paths
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
                {
                    return Err(HandoffError::LeaseInvalid);
                }
            }
        } else if self.lease_id.is_some() {
            return Err(HandoffError::LeaseInvalid);
        }
        Ok(())
    }

    fn validate_scope(&self, facts: &HandoffFacts) -> Result<(), HandoffError> {
        if self.constraints.risk != facts.frozen_risk
            || self.constraints.assurance != facts.frozen_assurance
        {
            return Err(HandoffError::ScopeViolation);
        }
        if self.constraints.tool_pack_revision.trim().is_empty()
            || (!facts.expected_tool_pack_revision.is_empty()
                && self.constraints.tool_pack_revision != facts.expected_tool_pack_revision)
        {
            return Err(HandoffError::ScopeViolation);
        }
        if self.constraints.max_output_bytes as usize > facts.max_handoff_bytes {
            return Err(HandoffError::BytesExceeded);
        }
        if self.constraints.max_output_bytes > facts.max_output_bytes {
            return Err(HandoffError::BytesExceeded);
        }
        let forbidden = self
            .constraints
            .forbidden_paths
            .iter()
            .chain(facts.forbidden_paths.iter())
            .collect::<Vec<_>>();
        for path in &self.constraints.allowed_paths {
            if !facts.allowed_paths.is_empty()
                && !facts
                    .allowed_paths
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
            {
                return Err(HandoffError::ScopeViolation);
            }
            if forbidden.iter().any(|forbidden| {
                path == *forbidden
                    || path.starts_with(&format!("{forbidden}/"))
                    || forbidden.starts_with(&format!("{path}/"))
            }) {
                return Err(HandoffError::ScopeViolation);
            }
        }
        if self.constraints.allowed_paths.is_empty() {
            // A non-writing role may carry an empty allow-set. In that case the
            // handoff must still materialize every Core-frozen forbidden path so
            // the target cannot read a protected path through an empty scope.
            for forbidden in &facts.forbidden_paths {
                if !self.constraints.forbidden_paths.iter().any(|declared| {
                    declared == forbidden || forbidden.starts_with(&format!("{declared}/"))
                }) {
                    return Err(HandoffError::ScopeViolation);
                }
            }
        }
        match &self.constraints.reviewer_role {
            Some(reviewer_role) => {
                let expected_execution_role = reviewer_execution_role(reviewer_role)
                    .ok_or(HandoffError::SchemaUnsupported)?;
                if self.to_role != "reviewer" && self.to_role != expected_execution_role {
                    return Err(HandoffError::ScopeViolation);
                }
            }
            None => {
                if self.to_role == "reviewer"
                    || REVIEWER_EXECUTION_ROLES.contains(&self.to_role.as_str())
                {
                    return Err(HandoffError::ScopeViolation);
                }
            }
        }
        Ok(())
    }

    fn validate_context(&self) -> Result<(), HandoffError> {
        if self.context_manifest.compaction_count > 2 {
            return Err(HandoffError::ContextInvalid);
        }
        if let Some(summary) = &self.context_manifest.summary_sha256
            && !is_sha256(summary)
        {
            return Err(HandoffError::ContextInvalid);
        }
        for reference in &self.context_manifest.artifact_refs {
            validate_identifier("context_artifact_ref", reference)
                .map_err(|_| HandoffError::ContextInvalid)?;
        }
        Ok(())
    }
}

/// Validate the schema/key first, then replay, then the remaining checks.
/// `existing` is the durable receipt found by the five-field key, if any.
pub fn admit_handoff(
    envelope: &HandoffEnvelope,
    existing: Option<&HandoffReceipt>,
    facts: &HandoffFacts,
    now: DateTime<Utc>,
) -> Result<HandoffAdmission, HandoffError> {
    envelope.validate_shape(facts.max_handoff_bytes)?;
    if let Some(existing) = existing {
        if existing.campaign_id != envelope.campaign_id
            || existing.operation_id != envelope.operation_id
            || existing.from_role != envelope.from_role
            || existing.to_role != envelope.to_role
            || existing.task != envelope.task
            || existing.idempotency_key != envelope.idempotency_key
        {
            return Err(HandoffError::ReceiptMismatch);
        }
        if existing.request_digest != envelope.canonical_digest() {
            return Err(HandoffError::Duplicate);
        }
        let mut receipt = existing.clone();
        receipt.replayed = true;
        return Ok(HandoffAdmission {
            receipt,
            replayed: true,
        });
    }
    let receipt = envelope.validate_new(facts, now)?;
    Ok(HandoffAdmission {
        receipt,
        replayed: false,
    })
}

/// Validate a Core-owned transition. Only `CREATED -> VALIDATED` is produced by
/// admission; every other transition is explicit and receipted.
pub fn transition_receipt(
    receipt: &HandoffReceipt,
    next: HandoffState,
    actor: &str,
    detail: &str,
    now: DateTime<Utc>,
) -> Result<HandoffReceipt, HandoffError> {
    if !receipt.state.can_transition_to(next) {
        return Err(HandoffError::StateRejected);
    }
    if actor.trim().is_empty() {
        return Err(HandoffError::StateRejected);
    }
    let mut receipt = receipt.clone();
    receipt.state = next;
    receipt.replayed = false;
    receipt.core_actor = actor.into();
    receipt.detail = detail.chars().take(1_024).collect();
    receipt.created_at = now.to_rfc3339();
    Ok(receipt)
}

/// Canonical JSON: object keys are sorted recursively before serialization.
/// Array order is preserved because it is semantic.
pub fn canonical_json(value: &Value) -> String {
    serde_json::to_string(&canonicalize(value)).expect("canonical JSON is serializable")
}

fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries = map.iter().collect::<Vec<_>>();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = serde_json::Map::new();
            for (key, value) in entries {
                sorted.insert(key.clone(), canonicalize(value));
            }
            Value::Object(sorted)
        }
        Value::Array(values) => Value::Array(values.iter().map(canonicalize).collect()),
        _ => value.clone(),
    }
}

fn validate_identifier(field: &str, value: &str) -> Result<(), HandoffError> {
    if value.trim().is_empty() || value.len() > 256 || value.trim() != value {
        return Err(HandoffError::SchemaInvalid(format!(
            "{field} is empty or unbounded"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(HandoffError::SchemaInvalid(format!(
            "{field} contains a control character"
        )));
    }
    Ok(())
}

fn parse_timestamp(field: &str, value: &str) -> Result<DateTime<Utc>, HandoffError> {
    DateTime::parse_from_rfc3339(value)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| HandoffError::SchemaInvalid(format!("{field} must be RFC 3339")))
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn reject_authority_fields(value: &Value, path: &str) -> Result<(), HandoffError> {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let normalized = key.to_ascii_lowercase();
                if AUTHORITY_FIELDS.contains(&normalized.as_str()) {
                    return Err(HandoffError::AuthorityField(format!("{path}.{key}")));
                }
                reject_authority_fields(value, &format!("{path}.{key}"))?;
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                reject_authority_fields(value, &format!("{path}[{index}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 25, 10, 0, 0)
            .single()
            .unwrap()
    }

    fn envelope(task: HandoffTask, to_role: &str) -> HandoffEnvelope {
        HandoffEnvelope {
            schema: HANDOFF_SCHEMA.into(),
            handoff_id: "handoff-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            parent_handoff_id: None,
            correlation_id: "correlation-1".into(),
            idempotency_key: "key-1".into(),
            from_role: "lead".into(),
            from_session_id: "session-lead".into(),
            from_principal_id: "principal-lead".into(),
            to_role: to_role.into(),
            to_session_id: None,
            task,
            expected_schema: task.expected_schema(to_role).unwrap().into(),
            inputs: serde_json::json!({"spec_revision": 3}),
            constraints: HandoffConstraints {
                allowed_paths: vec!["native/src".into()],
                forbidden_paths: vec!["docs/protected".into()],
                risk: RiskClass::R1,
                assurance: Assurance::Standard,
                tool_pack_revision: "planner-2026-11-25.1".into(),
                read_only: true,
                work_unit_id: None,
                candidate_sha: None,
                repair_packet_id: None,
                spec_revision: Some(3),
                work_graph_revision: None,
                reviewer_role: None,
                acceptance_criteria: Vec::new(),
                max_output_bytes: 65_536,
            },
            evidence_refs: vec![EvidenceRef {
                r#ref: "evidence-1".into(),
                sha256: "a".repeat(64),
            }],
            lease_id: None,
            lease_generation: None,
            budget: HandoffBudget::default(),
            context_manifest: ContextManifest {
                artifact_refs: vec!["spec-3".into()],
                compaction_count: 0,
                summary_sha256: None,
            },
            created_at: "2026-11-25T10:00:00Z".into(),
            expires_at: "2026-11-25T10:15:00Z".into(),
            revision: 1,
        }
    }

    fn session(role: &str, principal: &str) -> SessionBinding {
        SessionBinding {
            session_id: format!("session-{role}"),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            role: role.into(),
            principal_id: principal.into(),
            active: true,
        }
    }

    fn facts() -> HandoffFacts {
        let mut facts = HandoffFacts::unconstrained(RiskClass::R1, Assurance::Standard);
        facts.from_session = Some(SessionBinding {
            session_id: "session-lead".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            role: "lead".into(),
            principal_id: "principal-lead".into(),
            active: true,
        });
        facts.expected_tool_pack_revision = "planner-2026-11-25.1".into();
        facts.max_output_bytes = 65_536;
        facts
    }

    #[test]
    fn canonical_digest_ignores_field_order_and_excludes_identity_timestamps() {
        let left = envelope(HandoffTask::Plan, "planner");
        let mut right = left.clone();
        right.handoff_id = "handoff-2".into();
        right.created_at = "2026-11-25T11:00:00Z".into();
        right.expires_at = "2026-11-25T11:15:00Z".into();
        right.revision = 9;
        assert_eq!(left.canonical_digest(), right.canonical_digest());
        assert_eq!(left.canonical_digest().len(), 64);

        right.inputs = serde_json::json!({"spec_revision": 4});
        assert_ne!(left.canonical_digest(), right.canonical_digest());

        let mut lease_bound = left.clone();
        lease_bound.lease_id = Some("lease-1".into());
        lease_bound.lease_generation = Some(1);
        let mut newer_holder = lease_bound.clone();
        newer_holder.lease_generation = Some(2);
        assert_ne!(
            lease_bound.canonical_digest(),
            newer_holder.canonical_digest()
        );
    }

    #[test]
    fn replay_is_checked_before_expiry_lease_and_campaign_state() {
        let envelope = envelope(HandoffTask::Plan, "planner");
        let receipt = HandoffReceipt {
            handoff_id: envelope.handoff_id.clone(),
            campaign_id: envelope.campaign_id.clone(),
            operation_id: envelope.operation_id.clone(),
            from_role: envelope.from_role.clone(),
            to_role: envelope.to_role.clone(),
            task: envelope.task,
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: envelope.canonical_digest(),
            state: HandoffState::Expired,
            replayed: false,
            core_actor: "core".into(),
            detail: String::new(),
            created_at: "2026-11-25T09:00:00Z".into(),
        };
        let mut stale = facts();
        stale.campaign_terminal = true;
        stale.from_session = None;
        let admission = admit_handoff(
            &envelope,
            Some(&receipt),
            &stale,
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        assert!(admission.replayed);
        assert_eq!(admission.receipt.state, HandoffState::Expired);
    }

    #[test]
    fn a_different_digest_under_the_same_key_is_a_conflict() {
        let envelope = envelope(HandoffTask::Plan, "planner");
        let receipt = HandoffReceipt {
            handoff_id: envelope.handoff_id.clone(),
            campaign_id: envelope.campaign_id.clone(),
            operation_id: envelope.operation_id.clone(),
            from_role: envelope.from_role.clone(),
            to_role: envelope.to_role.clone(),
            task: envelope.task,
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: "b".repeat(64),
            state: HandoffState::Running,
            replayed: false,
            core_actor: "core".into(),
            detail: String::new(),
            created_at: "2026-11-25T09:00:00Z".into(),
        };
        assert_eq!(
            admit_handoff(&envelope, Some(&receipt), &facts(), now()),
            Err(HandoffError::Duplicate)
        );
    }

    #[test]
    fn invalid_schema_wins_before_replay_lookup() {
        let mut envelope = envelope(HandoffTask::Plan, "planner");
        envelope.schema = "factory.handoff.v2".into();
        let receipt = HandoffReceipt {
            handoff_id: envelope.handoff_id.clone(),
            campaign_id: envelope.campaign_id.clone(),
            operation_id: envelope.operation_id.clone(),
            from_role: envelope.from_role.clone(),
            to_role: envelope.to_role.clone(),
            task: envelope.task,
            idempotency_key: envelope.idempotency_key.clone(),
            request_digest: envelope.canonical_digest(),
            state: HandoffState::Completed,
            replayed: false,
            core_actor: "core".into(),
            detail: String::new(),
            created_at: "2026-11-25T09:00:00Z".into(),
        };
        assert!(matches!(
            admit_handoff(&envelope, Some(&receipt), &facts(), now()),
            Err(HandoffError::SchemaInvalid(_))
        ));
    }

    #[test]
    fn a_new_expired_handoff_is_rejected_after_syntax() {
        let envelope = envelope(HandoffTask::Plan, "planner");
        assert_eq!(
            admit_handoff(
                &envelope,
                None,
                &facts(),
                now() + chrono::Duration::hours(1)
            ),
            Err(HandoffError::Expired)
        );
        let admission = admit_handoff(&envelope, None, &facts(), now()).unwrap();
        assert!(!admission.replayed);
        assert_eq!(admission.receipt.state, HandoffState::Validated);
    }

    #[test]
    fn only_lead_emits_and_edges_are_task_specific() {
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.from_role = "planner".into();
        value.from_session_id = "session-planner".into();
        value.from_principal_id = "principal-planner".into();
        let mut planner_facts = facts();
        planner_facts.from_session = Some(SessionBinding {
            session_id: "session-planner".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            role: "planner".into(),
            principal_id: "principal-planner".into(),
            active: true,
        });
        assert!(matches!(
            admit_handoff(&value, None, &planner_facts, now()),
            Err(HandoffError::RoleEdgeForbidden { .. })
        ));

        let mut wrong = envelope(HandoffTask::Specify, "planner");
        wrong.expected_schema = "factory.work_graph.v1".into();
        assert_eq!(
            admit_handoff(&wrong, None, &facts(), now()),
            Err(HandoffError::RoleEdgeForbidden {
                from: "lead".into(),
                to: "planner".into(),
                task: "specify".into(),
            })
        );
    }

    #[test]
    fn session_and_principal_mismatch_fail_closed() {
        let value = envelope(HandoffTask::Plan, "planner");
        let mut facts = self::facts();
        facts.from_session.as_mut().unwrap().role = "triage".into();
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::SessionMismatch)
        );
        let mut facts = self::facts();
        facts.from_session.as_mut().unwrap().principal_id = "other".into();
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::PrincipalMismatch)
        );
    }

    #[test]
    fn write_roles_require_a_matching_lease() {
        let mut value = envelope(HandoffTask::Implement, "implementer");
        value.constraints.read_only = false;
        value.constraints.work_unit_id = Some("unit-1".into());
        value.constraints.work_graph_revision = Some(1);
        let mut facts = self::facts();
        facts.to_session = Some(session("implementer", "principal-implementer"));
        value.to_session_id = Some("session-implementer".into());
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::LeaseInvalid)
        );
        facts.lease = Some(LeaseBinding {
            lease_id: "lease-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            work_unit_id: "unit-1".into(),
            role: "implementer".into(),
            principal_id: "principal-implementer".into(),
            session_id: "session-implementer".into(),
            generation: 1,
            state: "ACTIVE".into(),
            paths: vec!["native/src".into()],
            expires_at: (now() + chrono::Duration::minutes(5)).to_rfc3339(),
        });
        value.lease_id = Some("lease-1".into());
        value.lease_generation = Some(1);
        admit_handoff(&value, None, &facts, now()).unwrap();
        for mutate in [
            |lease: &mut LeaseBinding| lease.expires_at = "2000-01-01T00:00:00Z".into(),
            |lease: &mut LeaseBinding| lease.campaign_id = "campaign-other".into(),
            |lease: &mut LeaseBinding| lease.work_unit_id = "unit-other".into(),
            |lease: &mut LeaseBinding| lease.principal_id = "principal-other".into(),
            |lease: &mut LeaseBinding| lease.generation = 2,
        ] {
            let mut invalid = facts.clone();
            mutate(invalid.lease.as_mut().unwrap());
            assert_eq!(
                admit_handoff(&value, None, &invalid, now()),
                Err(HandoffError::LeaseInvalid)
            );
        }
        value.lease_id = None;
        value.lease_generation = None;
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::LeaseInvalid)
        );
    }

    #[test]
    fn risk_assurance_paths_and_authority_fields_are_core_echoes() {
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.risk = RiskClass::R3;
        assert_eq!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::ScopeViolation)
        );
        let mut forbidden_facts = self::facts();
        forbidden_facts.forbidden_paths = vec!["native/src/secret".into()];
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.allowed_paths = vec!["native/src/secret".into()];
        assert_eq!(
            admit_handoff(&value, None, &forbidden_facts, now()),
            Err(HandoffError::ScopeViolation)
        );
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.allowed_paths = vec!["native".into()];
        value.constraints.forbidden_paths = vec!["native/secret".into()];
        assert_eq!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::ScopeViolation)
        );
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.allowed_paths = vec!["native/../secret".into()];
        assert_eq!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::ScopeViolation)
        );
        for field in [
            "authorized",
            "authorization",
            "permission",
            "tool_pack",
            "scope",
            "budget",
            "cost",
            "lease",
            "allow",
        ] {
            let mut value = envelope(HandoffTask::Plan, "planner");
            value.inputs = serde_json::json!({"nested": {field: true}});
            assert!(
                matches!(
                    admit_handoff(&value, None, &facts(), now()),
                    Err(HandoffError::AuthorityField(_))
                ),
                "{field}"
            );
        }
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.expected_schema = "factory.work_graph.v2".into();
        assert_eq!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::SchemaUnsupported)
        );
    }

    #[test]
    fn tool_pack_and_output_bounds_are_checked_against_core_facts() {
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.tool_pack_revision = "toolpack:v1:planner:PLANNING:9".into();
        assert_eq!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::ScopeViolation)
        );
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.constraints.max_output_bytes = 65_537;
        let mut facts = self::facts();
        facts.max_output_bytes = 65_536;
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::BytesExceeded)
        );
        let mut facts = self::facts();
        facts.max_handoff_bytes = 64;
        assert_eq!(
            admit_handoff(&envelope(HandoffTask::Plan, "planner"), None, &facts, now()),
            Err(HandoffError::BytesExceeded)
        );
    }

    #[test]
    fn task_specific_constraints_and_input_shape_fail_closed() {
        let mut repair = envelope(HandoffTask::Repair, "repairer");
        repair.constraints.read_only = false;
        repair.constraints.work_unit_id = Some("unit-1".into());
        repair.constraints.work_graph_revision = Some(1);
        repair.constraints.candidate_sha = Some("a".repeat(40));
        repair.constraints.repair_packet_id = Some("packet-1".into());
        let mut repair_facts = self::facts();
        repair_facts.to_session = Some(session("repairer", "principal-repairer"));
        repair_facts.lease = Some(LeaseBinding {
            lease_id: "lease-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            work_unit_id: "unit-1".into(),
            role: "repairer".into(),
            principal_id: "principal-repairer".into(),
            session_id: "session-repairer".into(),
            generation: 1,
            state: "ACTIVE".into(),
            paths: vec!["native/src".into()],
            expires_at: (now() + chrono::Duration::minutes(5)).to_rfc3339(),
        });
        repair.to_session_id = Some("session-repairer".into());
        repair.lease_id = Some("lease-1".into());
        repair.lease_generation = Some(1);
        repair.constraints.repair_packet_id = None;
        assert_eq!(
            admit_handoff(&repair, None, &repair_facts, now()),
            Err(HandoffError::ScopeViolation)
        );
        repair.constraints.repair_packet_id = Some("packet-1".into());
        admit_handoff(&repair, None, &repair_facts, now()).unwrap();

        let mut review = envelope(HandoffTask::Review, "reviewer_functional");
        review.constraints.work_graph_revision = Some(1);
        assert_eq!(
            admit_handoff(&review, None, &facts(), now()),
            Err(HandoffError::ScopeViolation)
        );
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.inputs = serde_json::json!(["not", "an", "object"]);
        assert!(matches!(
            admit_handoff(&value, None, &facts(), now()),
            Err(HandoffError::SchemaInvalid(_))
        ));
    }

    #[test]
    fn reviewer_execution_role_must_match_the_frozen_reviewer_role() {
        let mut review = envelope(HandoffTask::Review, "reviewer_security");
        review.constraints.reviewer_role = Some("SECURITY".into());
        review.constraints.candidate_sha = Some("a".repeat(40));
        review.constraints.work_graph_revision = Some(1);
        review.to_session_id = Some("session-reviewer_security".into());
        let mut facts = self::facts();
        facts.to_session = Some(session("reviewer_security", "principal-reviewer"));
        admit_handoff(&review, None, &facts, now()).unwrap();

        // The same reviewer role on another execution role is a remap, not an
        // alias. It must fail closed instead of silently changing the fleet.
        let mut remapped = review.clone();
        remapped.to_role = "reviewer_code_quality".into();
        remapped.to_session_id = Some("session-reviewer_code_quality".into());
        facts.to_session = Some(session(
            "reviewer_code_quality",
            "principal-reviewer-code-quality",
        ));
        assert_eq!(
            admit_handoff(&remapped, None, &facts, now()),
            Err(HandoffError::ScopeViolation)
        );

        // The canonical `reviewer` role still requires an explicit role.
        let mut canonical = review.clone();
        canonical.to_role = "reviewer".into();
        canonical.constraints.reviewer_role = None;
        canonical.to_session_id = Some("session-reviewer".into());
        facts.to_session = Some(session("reviewer", "principal-reviewer-canonical"));
        assert_eq!(
            admit_handoff(&canonical, None, &facts, now()),
            Err(HandoffError::ScopeViolation)
        );
    }

    #[test]
    fn parent_cycle_and_depth_are_rejected() {
        let mut value = envelope(HandoffTask::Plan, "planner");
        value.parent_handoff_id = Some("parent-1".into());
        let mut facts = self::facts();
        facts.parent_chain = vec!["parent-1".into(), "grandparent-1".into()];
        admit_handoff(&value, None, &facts, now()).unwrap();
        facts.max_depth = 2;
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::DepthExceeded)
        );
        facts.max_depth = 8;
        facts.parent_chain = vec!["parent-1".into(), "parent-1".into()];
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::ParentCycle)
        );
        facts.parent_chain = vec!["parent-1".into(), "handoff-1".into()];
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::ParentCycle)
        );
    }

    #[test]
    fn terminal_campaign_and_expired_context_are_rejected() {
        let value = envelope(HandoffTask::Plan, "planner");
        let mut facts = self::facts();
        facts.campaign_terminal = true;
        assert_eq!(
            admit_handoff(&value, None, &facts, now()),
            Err(HandoffError::Cancelled)
        );
        let mut value = self::envelope(HandoffTask::Plan, "planner");
        value.context_manifest.compaction_count = 3;
        assert_eq!(
            admit_handoff(&value, None, &self::facts(), now()),
            Err(HandoffError::ContextInvalid)
        );
    }

    #[test]
    fn state_machine_is_forward_only_and_terminal_is_final() {
        let receipt = HandoffReceipt {
            handoff_id: "handoff-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            from_role: "lead".into(),
            to_role: "planner".into(),
            task: HandoffTask::Plan,
            idempotency_key: "key-1".into(),
            request_digest: "a".repeat(64),
            state: HandoffState::Validated,
            replayed: false,
            core_actor: "core".into(),
            detail: String::new(),
            created_at: "2026-11-25T10:00:00Z".into(),
        };
        let dispatched = transition_receipt(
            &receipt,
            HandoffState::Dispatched,
            "core",
            "dispatched",
            now(),
        )
        .unwrap();
        assert_eq!(dispatched.state, HandoffState::Dispatched);
        assert_eq!(
            transition_receipt(&dispatched, HandoffState::Validated, "core", "", now()),
            Err(HandoffError::StateRejected)
        );
        let mut completed = dispatched;
        completed.state = HandoffState::Completed;
        assert_eq!(
            transition_receipt(&completed, HandoffState::Running, "core", "", now()),
            Err(HandoffError::StateRejected)
        );
    }

    #[test]
    fn task_schema_map_and_role_packs_are_consistent() {
        for task in HandoffTask::ALL {
            let target = match task {
                HandoffTask::Route => "planner",
                HandoffTask::Triage => "triage",
                HandoffTask::Plan => "planner",
                HandoffTask::Specify => "spec_manager",
                HandoffTask::Explore => "explorer",
                HandoffTask::Research => "librarian",
                HandoffTask::Implement => "implementer",
                HandoffTask::Repair => "repairer",
                HandoffTask::Review => "reviewer",
                HandoffTask::Supervise => "supervisor",
            };
            assert!(allowed_edge("lead", target, task), "{task:?}");
            assert!(task.expected_schema(target).is_some(), "{task:?}");
            assert!(!allowed_edge(target, "lead", task), "{task:?}");
        }
        assert!(!allowed_edge("lead", "lead", HandoffTask::Route));
        assert!(!role_can_emit("planner"));
        assert!(!role_can_emit("supervisor"));
    }
}
