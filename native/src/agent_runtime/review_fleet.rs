//! S5 reviewer fleets by frozen reviewer role.
//!
//! One canonical `reviewer` role is executed by six code-owned reviewer roles
//! with the exact wire values `FUNCTIONAL`, `ARCHITECTURE`, `CODE_QUALITY`,
//! `SECURITY`, `TESTING` and `OPERABILITY`. Each required role has its own
//! provisioned identity, principal, session and verified effective route. The
//! module compiles the required fleet from the frozen plan and fails closed with
//! `REVIEWER_INDEPENDENCE_REQUIRED` instead of reducing, remapping or silently
//! reusing another role's identity.
//!
//! The receipt is `factory.review_receipt.v1`. It is bound to the exact
//! candidate, specification revision and WorkGraph revision, and to the exact
//! reviewer role/principal/session. Findings are canonical and evidence-bearing.
//! A model result is a proposal: this module never approves the Quality Gate,
//! merges, deploys or mutates campaign state. Core records a VALID role verdict
//! only after deterministic validation, and the existing handoff transition and
//! Gate remain separate authorities.
//!
//! Decision mechanisms: fleet compilation, identity/route validation, receipt
//! binding, finding validation, self-review rejection and aggregation are
//! `DETERMINISTIC`; the review finding text is `MODEL` output that Core validates.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::Utc;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::agent_handoff::{
    EvidenceRef, FROZEN_REVIEWER_ROLES, HANDOFF_SCHEMA, HandoffBudget, HandoffConstraints,
    HandoffEnvelope, HandoffState, HandoffTask,
};
use crate::agent_roles::{
    AgentRoleConfigView, ToolPack, reviewer_role_from_slug, reviewer_role_slug, tool_pack_revision,
};
use crate::agent_runtime::{
    AgentCallContext, AgentRuntime, AgentRuntimeError, ExecutableAgentRoute, RouteEvidence,
};
use crate::db::{AgentHandoffRecord, AgentSession, Database, RoleVerdict};
use crate::planning::route::required_reviewers;
use crate::planning::{FindingStatus, PlanningLane, ReviewerPlan, ReviewerRole};

pub const REVIEW_RECEIPT_SCHEMA: &str = "factory.review_receipt.v1";
pub const REVIEW_FLEET_POLICY_REVISION: u32 = 1;
pub const MAX_REVIEW_FINDINGS: usize = 32;
pub const MAX_REVIEW_MESSAGE_CHARS: usize = 2_000;
pub const MAX_REVIEW_RECEIPT_BYTES: usize = 65_536;
pub const MAX_REVIEW_IDENTIFIER_CHARS: usize = 128;

#[derive(Debug, Error)]
pub enum ReviewFleetError {
    #[error("reviewer independence required: {0}")]
    IndependenceRequired(String),
    #[error("review target is invalid: {0}")]
    TargetInvalid(String),
    #[error("review fleet is invalid: {0}")]
    FleetInvalid(String),
    #[error("review receipt rejected ({code}): {detail}")]
    ReceiptRejected { code: &'static str, detail: String },
    #[error(transparent)]
    Runtime(#[from] AgentRuntimeError),
    #[error(transparent)]
    Database(#[from] crate::db::Error),
}

impl ReviewFleetError {
    pub fn code(&self) -> &str {
        match self {
            Self::IndependenceRequired(_) => "REVIEWER_INDEPENDENCE_REQUIRED",
            Self::TargetInvalid(_) => "REVIEW_TARGET_INVALID",
            Self::FleetInvalid(_) => "REVIEW_FLEET_INVALID",
            Self::ReceiptRejected { code, .. } => code,
            Self::Runtime(AgentRuntimeError::RouteBlocked { code, .. }) => code,
            Self::Runtime(error) => error.code(),
            Self::Database(_) => "REVIEW_DATABASE",
        }
    }
}

/// The exact frozen review target. A review receipt must echo these values and
/// cannot silently review a different candidate, specification or plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewTarget {
    pub candidate_sha: String,
    pub spec_revision: u32,
    pub work_graph_revision: u32,
}

impl ReviewTarget {
    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        if !is_git_object_id(&self.candidate_sha) {
            return Err(ReviewFleetError::TargetInvalid(
                "candidateSha must be a 40-character lowercase Git object id".into(),
            ));
        }
        if self.spec_revision == 0 || self.work_graph_revision == 0 {
            return Err(ReviewFleetError::TargetInvalid(
                "specRevision and workGraphRevision must be positive".into(),
            ));
        }
        Ok(())
    }

    pub fn from_handoff(handoff: &HandoffEnvelope) -> Result<Self, ReviewFleetError> {
        if handoff.task != HandoffTask::Review {
            return Err(ReviewFleetError::FleetInvalid(
                "the handoff is not a review task".into(),
            ));
        }
        let target =
            Self {
                candidate_sha: handoff.constraints.candidate_sha.clone().ok_or_else(|| {
                    ReviewFleetError::TargetInvalid("candidateSha is missing".into())
                })?,
                spec_revision: handoff.constraints.spec_revision.ok_or_else(|| {
                    ReviewFleetError::TargetInvalid("specRevision is missing".into())
                })?,
                work_graph_revision: handoff.constraints.work_graph_revision.ok_or_else(|| {
                    ReviewFleetError::TargetInvalid("workGraphRevision is missing".into())
                })?,
            };
        target.validate()?;
        Ok(target)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewResult {
    Pass,
    ChangesRequested,
    NotTested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewEvidence {
    Executed,
    Mocked,
    Unknown,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSeverity {
    Critical,
    Blocking,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewEvidenceRef {
    #[serde(rename = "ref")]
    pub reference: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewFinding {
    pub id: String,
    pub severity: ReviewSeverity,
    pub status: FindingStatus,
    pub message: String,
    pub evidence_refs: Vec<ReviewEvidenceRef>,
}

/// One typed `factory.review_receipt.v1` result. The type deliberately has no
/// approval, merge, deploy, lease, budget or Gate field. Serde rejects unknown
/// fields, so a model cannot add one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewReceipt {
    pub schema: String,
    pub receipt_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub reviewer_role: ReviewerRole,
    pub reviewer_session_id: String,
    pub reviewer_principal_id: String,
    pub candidate_sha: String,
    pub spec_revision: u32,
    pub work_graph_revision: u32,
    pub result: ReviewResult,
    pub evidence: ReviewEvidence,
    pub findings: Vec<ReviewFinding>,
}

impl ReviewReceipt {
    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        if self.schema != REVIEW_RECEIPT_SCHEMA {
            return Err(receipt_invalid("the review receipt schema is not exact"));
        }
        for (field, value) in [
            ("receiptId", self.receipt_id.as_str()),
            ("campaignId", self.campaign_id.as_str()),
            ("operationId", self.operation_id.as_str()),
            ("reviewerSessionId", self.reviewer_session_id.as_str()),
            ("reviewerPrincipalId", self.reviewer_principal_id.as_str()),
        ] {
            validate_identifier(field, value)?;
        }
        ReviewTarget {
            candidate_sha: self.candidate_sha.clone(),
            spec_revision: self.spec_revision,
            work_graph_revision: self.work_graph_revision,
        }
        .validate()?;
        if self.findings.len() > MAX_REVIEW_FINDINGS {
            return Err(receipt_invalid(
                "the review finding count exceeds its bound",
            ));
        }
        let mut ids = BTreeSet::new();
        for finding in &self.findings {
            validate_identifier("findingId", &finding.id)?;
            if finding.message.trim().is_empty()
                || finding.message.chars().count() > MAX_REVIEW_MESSAGE_CHARS
            {
                return Err(receipt_invalid(
                    "every finding requires a bounded, non-empty message",
                ));
            }
            if !ids.insert(finding.id.as_str()) {
                return Err(receipt_invalid("review finding ids must be unique"));
            }
            if finding.evidence_refs.is_empty() {
                return Err(receipt_invalid(
                    "every review finding requires evidence references",
                ));
            }
            for reference in &finding.evidence_refs {
                validate_identifier("findingEvidenceRef", &reference.reference)?;
                if !is_sha256(&reference.sha256) {
                    return Err(receipt_invalid(
                        "finding evidence sha256 must be 64 lowercase hex characters",
                    ));
                }
            }
        }
        let open = self
            .findings
            .iter()
            .any(|finding| finding.status == FindingStatus::Open);
        match self.result {
            ReviewResult::Pass => {
                if self.evidence != ReviewEvidence::Executed {
                    return Err(receipt_invalid("a PASS review requires EXECUTED evidence"));
                }
                if open {
                    return Err(receipt_invalid(
                        "a PASS review cannot carry an open finding",
                    ));
                }
            }
            ReviewResult::ChangesRequested => {
                if !open {
                    return Err(receipt_invalid(
                        "CHANGES_REQUESTED requires at least one open finding",
                    ));
                }
            }
            ReviewResult::NotTested => {}
        }
        Ok(())
    }
}

/// The frozen reviewer plan plus the deterministic floor derived from the
/// frozen route and assurance. Risk and candidate impact feed the route/lane
/// upstream. The plan may add roles; it may never omit a floor role or remap
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenReviewFleetPlan {
    pub lane: PlanningLane,
    pub assurance: crate::agentic::Assurance,
    pub plan: ReviewerPlan,
    pub policy_revision: u32,
}

impl FrozenReviewFleetPlan {
    pub fn required_floor(&self) -> ReviewerPlan {
        required_reviewers(self.lane, self.assurance)
    }

    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        self.plan
            .validate()
            .map_err(ReviewFleetError::FleetInvalid)?;
        let floor = self.required_floor();
        floor.validate().map_err(ReviewFleetError::FleetInvalid)?;
        if self.policy_revision == 0 {
            return Err(ReviewFleetError::FleetInvalid(
                "the review fleet policy revision must be positive".into(),
            ));
        }
        if self.plan.required_count() > FROZEN_REVIEWER_ROLES.len() {
            return Err(ReviewFleetError::FleetInvalid(
                "the frozen reviewer plan exceeds the six-role bound".into(),
            ));
        }
        for role in &floor.required {
            if !self.plan.required.contains(role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "the frozen plan omits required reviewer role {role:?}"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewFleetStaffing {
    pub reviewers: BTreeMap<ReviewerRole, String>,
    pub implementer_session_id: String,
    pub planner_session_id: String,
    pub spec_manager_session_id: String,
    pub repairer_session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewAuthor {
    pub role: String,
    pub identity_id: String,
    pub principal_id: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewAuthors {
    pub implementer: ReviewAuthor,
    pub repairer: Option<ReviewAuthor>,
    pub planner: ReviewAuthor,
    pub spec_manager: ReviewAuthor,
}

impl ReviewAuthors {
    fn all(&self) -> impl Iterator<Item = &ReviewAuthor> {
        std::iter::once(&self.implementer)
            .chain(self.repairer.iter())
            .chain(std::iter::once(&self.planner))
            .chain(std::iter::once(&self.spec_manager))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewFleetMember {
    pub reviewer_role: ReviewerRole,
    pub execution_role: String,
    pub identity_id: String,
    pub principal_id: String,
    pub session_id: String,
    pub route: ExecutableAgentRoute,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewFleet {
    pub campaign_id: String,
    pub operation_id: String,
    pub target: ReviewTarget,
    pub plan: ReviewerPlan,
    pub required_floor: ReviewerPlan,
    pub policy_revision: u32,
    pub members: Vec<ReviewFleetMember>,
    pub authors: ReviewAuthors,
}

impl ReviewFleet {
    pub fn member(&self, role: ReviewerRole) -> Option<&ReviewFleetMember> {
        self.members
            .iter()
            .find(|member| member.reviewer_role == role)
    }

    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        if self.campaign_id.trim().is_empty()
            || self.operation_id.trim().is_empty()
            || self.policy_revision == 0
        {
            return Err(ReviewFleetError::FleetInvalid(
                "the review fleet identity or policy revision is incomplete".into(),
            ));
        }
        self.target.validate()?;
        self.plan
            .validate()
            .map_err(ReviewFleetError::FleetInvalid)?;
        self.required_floor
            .validate()
            .map_err(ReviewFleetError::FleetInvalid)?;
        for role in &self.required_floor.required {
            if !self.plan.required.contains(role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "the plan omits required reviewer role {role:?}"
                )));
            }
        }
        if self.members.len() != self.plan.required_count() {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "the fleet needs exactly {} independent reviewer roles",
                self.plan.required_count()
            )));
        }
        let required = self.plan.required.iter().copied().collect::<BTreeSet<_>>();
        let mut roles = BTreeSet::new();
        let mut identities = BTreeSet::new();
        let mut principals = BTreeSet::new();
        let mut sessions = BTreeSet::new();
        for member in &self.members {
            if !required.contains(&member.reviewer_role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {:?} is not required by the frozen plan",
                    member.reviewer_role
                )));
            }
            if member.execution_role != reviewer_role_slug(member.reviewer_role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {:?} was remapped to execution role {}",
                    member.reviewer_role, member.execution_role
                )));
            }
            if !roles.insert(member.reviewer_role)
                || !identities.insert(member.identity_id.as_str())
                || !principals.insert(member.principal_id.as_str())
                || !sessions.insert(member.session_id.as_str())
            {
                return Err(ReviewFleetError::IndependenceRequired(
                    "reviewer identity, principal and session must be distinct per role".into(),
                ));
            }
            if member.route.role != member.execution_role
                || !member.route.definition.is_reviewer
                || !member.route.definition.read_only
                || member.route.definition.writes_artifacts
                || member.route.route.tool_pack != ToolPack::Review
            {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {:?} is not a read-only review route",
                    member.reviewer_role
                )));
            }
            for author in self.authors.all() {
                if member.session_id == author.session_id
                    || member.identity_id == author.identity_id
                    || member.principal_id == author.principal_id
                {
                    return Err(ReviewFleetError::ReceiptRejected {
                        code: "REVIEW_SELF_REVIEW_FORBIDDEN",
                        detail: format!(
                            "reviewer role {:?} shares identity with the {} author",
                            member.reviewer_role, author.role
                        ),
                    });
                }
            }
        }
        for role in &self.plan.required {
            if !roles.contains(role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "required reviewer role {role:?} has no independent session"
                )));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerRun {
    pub receipt: ReviewReceipt,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewFleetAggregate {
    pub required_roles: Vec<ReviewerRole>,
    pub present_roles: Vec<ReviewerRole>,
    pub missing_roles: Vec<ReviewerRole>,
    pub blocking_roles: Vec<ReviewerRole>,
    pub not_tested_roles: Vec<ReviewerRole>,
    /// Advisory input to the deterministic Quality Gate. It is not an
    /// acceptance, merge or deployment decision.
    pub ready_for_gate: bool,
}

pub fn review_receipt_schema() -> Value {
    serde_json::to_value(schema_for!(ReviewReceipt))
        .expect("generated review receipt schema is serializable")
}

pub fn review_receipt_schema_sha256() -> String {
    let bytes = serde_json::to_vec(&review_receipt_schema())
        .expect("generated review receipt schema is serializable");
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn decode_review_receipt(raw: &[u8]) -> Result<ReviewReceipt, ReviewFleetError> {
    if raw.is_empty() || raw.len() > MAX_REVIEW_RECEIPT_BYTES {
        return Err(receipt_invalid(
            "the review receipt is empty or exceeds its byte bound",
        ));
    }
    let value: Value = serde_json::from_slice(raw)
        .map_err(|error| receipt_invalid(format!("review receipt JSON: {error}")))?;
    reject_authority_fields(&value, "receipt")?;
    let schema = review_receipt_schema();
    let validator = jsonschema::validator_for(&schema)
        .map_err(|error| receipt_invalid(format!("review receipt schema: {error}")))?;
    validator
        .validate(&value)
        .map_err(|error| receipt_invalid(format!("review receipt schema: {error}")))?;
    let receipt: ReviewReceipt = serde_json::from_value(value)
        .map_err(|error| receipt_invalid(format!("review receipt fields: {error}")))?;
    receipt.validate()?;
    Ok(receipt)
}

pub fn validate_receipt_shape(output_json: &str) -> Result<ReviewReceipt, ReviewFleetError> {
    decode_review_receipt(output_json.as_bytes())
}

/// Validate a receipt against the exact frozen handoff, independent of the
/// in-memory fleet. Called by Core before it records a VALID role verdict.
pub async fn validate_receipt_for_handoff(
    database: &Database,
    handoff: &AgentHandoffRecord,
    session: &AgentSession,
    output_json: &str,
) -> Result<ReviewReceipt, ReviewFleetError> {
    let receipt = validate_receipt_shape(output_json)?;
    let envelope = &handoff.envelope;
    if envelope.task != HandoffTask::Review || envelope.expected_schema != REVIEW_RECEIPT_SCHEMA {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the handoff is not a review receipt assignment".into(),
        });
    }
    let Some(execution_role) = reviewer_role_from_slug(&session.role) else {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!("session role {} is not a per-role reviewer", session.role),
        });
    };
    let expected_role = reviewer_role_slug(execution_role);
    if envelope.to_role != expected_role {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!(
                "reviewer role {execution_role:?} cannot review a {} handoff",
                envelope.to_role
            ),
        });
    }
    let handoff_role = envelope
        .constraints
        .reviewer_role
        .as_deref()
        .and_then(ReviewerRole::parse)
        .ok_or_else(|| ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the handoff has no exact reviewer role".into(),
        })?;
    if handoff_role != execution_role {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!(
                "the handoff role {:?} does not match session role {}",
                handoff_role, session.role
            ),
        });
    }
    if receipt.reviewer_role != execution_role {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!(
                "the receipt role {:?} does not match the handoff role",
                receipt.reviewer_role
            ),
        });
    }
    if receipt.reviewer_session_id != session.session_id
        || envelope.to_session_id.as_deref() != Some(session.session_id.as_str())
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SESSION_MISMATCH",
            detail: "the receipt session does not match the assigned reviewer session".into(),
        });
    }
    if receipt.reviewer_principal_id != session.principal_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PRINCIPAL_MISMATCH",
            detail: "the receipt principal does not match the assigned reviewer principal".into(),
        });
    }
    if receipt.campaign_id != envelope.campaign_id || receipt.operation_id != envelope.operation_id
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the receipt campaign or operation does not match the handoff".into(),
        });
    }
    let target = ReviewTarget::from_handoff(envelope)?;
    if receipt.candidate_sha != target.candidate_sha {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the receipt candidate does not match the frozen handoff".into(),
        });
    }
    if receipt.spec_revision != target.spec_revision {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SPEC_MISMATCH",
            detail: "the receipt specification revision does not match the frozen handoff".into(),
        });
    }
    if receipt.work_graph_revision != target.work_graph_revision {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PLAN_MISMATCH",
            detail: "the receipt WorkGraph revision does not match the frozen handoff".into(),
        });
    }
    let view = database.agent_role_view(&session.role).await?;
    if !view.definition.is_reviewer
        || !view.definition.read_only
        || view.definition.writes_artifacts
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the reviewer session role is not a read-only reviewer".into(),
        });
    }
    if let Some(detail) = database
        .agent_review_author_conflict(
            &envelope.campaign_id,
            &session.session_id,
            &session.identity_id,
            &session.principal_id,
        )
        .await?
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_SELF_REVIEW_FORBIDDEN",
            detail,
        });
    }
    if let Some(detail) = database
        .agent_review_active_lease(
            &envelope.campaign_id,
            &session.session_id,
            &session.principal_id,
        )
        .await?
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_LEASE_CONFLICT",
            detail,
        });
    }
    Ok(receipt)
}

/// Compile the required fleet from the frozen plan and Core-owned staffing.
/// Missing, duplicate, remapped, unverified or self-reviewing roles fail closed
/// with `REVIEWER_INDEPENDENCE_REQUIRED`; no provider call is made here.
impl AgentRuntime {
    pub async fn compile_review_fleet(
        &self,
        frozen: &FrozenReviewFleetPlan,
        target: &ReviewTarget,
        campaign_id: &str,
        operation_id: &str,
        staffing: &ReviewFleetStaffing,
    ) -> Result<ReviewFleet, ReviewFleetError> {
        frozen.validate()?;
        target.validate()?;
        if staffing.reviewers.len() != frozen.plan.required_count() {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "expected exactly {} reviewer sessions, received {}",
                frozen.plan.required_count(),
                staffing.reviewers.len()
            )));
        }
        let authors = ReviewAuthors {
            implementer: self
                .load_review_author(
                    campaign_id,
                    operation_id,
                    &staffing.implementer_session_id,
                    "implementer",
                )
                .await?,
            repairer: match &staffing.repairer_session_id {
                Some(session_id) => Some(
                    self.load_review_author(campaign_id, operation_id, session_id, "repairer")
                        .await?,
                ),
                None => None,
            },
            planner: self
                .load_review_author(
                    campaign_id,
                    operation_id,
                    &staffing.planner_session_id,
                    "planner",
                )
                .await?,
            spec_manager: self
                .load_review_author(
                    campaign_id,
                    operation_id,
                    &staffing.spec_manager_session_id,
                    "spec_manager",
                )
                .await?,
        };
        let mut members = Vec::new();
        for role in &frozen.plan.required {
            let session_id = staffing.reviewers.get(role).ok_or_else(|| {
                ReviewFleetError::IndependenceRequired(format!(
                    "required reviewer role {role:?} has no session"
                ))
            })?;
            let execution_role = reviewer_role_slug(*role);
            let session = self.database.agent_session(session_id).await.map_err(|_| {
                ReviewFleetError::IndependenceRequired(format!(
                    "required reviewer role {role:?} has no durable session"
                ))
            })?;
            if session.role != execution_role
                || session.campaign_id != campaign_id
                || session.operation_id != operation_id
                || session.state != "ACTIVE"
            {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {role:?} is bound to another role, campaign or state"
                )));
            }
            let principal = self
                .database
                .agent_principal(&session.role, &session.identity_id)
                .await
                .map_err(|_| {
                    ReviewFleetError::IndependenceRequired(format!(
                        "reviewer role {role:?} has no provisioned principal"
                    ))
                })?;
            if principal.principal_id != session.principal_id {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {role:?} principal is not the provisioned principal"
                )));
            }
            let view = self
                .database
                .agent_role_view(execution_role)
                .await
                .map_err(|error| match error {
                    crate::db::Error::NotFound => ReviewFleetError::IndependenceRequired(format!(
                        "reviewer role {role:?} has no effective route"
                    )),
                    other => ReviewFleetError::Database(other),
                })?;
            let route = executable_reviewer_route(&view, execution_role)?;
            if session.provider != route.route.provider
                || session.model != route.route.model
                || session.route_revision != route.route_revision
                || session.tool_pack != route.route.tool_pack.as_str()
                || session.role_definition_revision
                    != crate::agent_runtime::ROLE_DEFINITION_REVISION
            {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {role:?} session does not use the verified effective route"
                )));
            }
            members.push(ReviewFleetMember {
                reviewer_role: *role,
                execution_role: execution_role.into(),
                identity_id: session.identity_id,
                principal_id: session.principal_id,
                session_id: session.session_id,
                route,
            });
        }
        let fleet = ReviewFleet {
            campaign_id: campaign_id.into(),
            operation_id: operation_id.into(),
            target: target.clone(),
            plan: frozen.plan.clone(),
            required_floor: frozen.required_floor(),
            policy_revision: frozen.policy_revision,
            members,
            authors,
        };
        fleet.validate()?;
        for member in &fleet.members {
            ensure_reviewer_independence(&self.database, &fleet, member).await?;
        }
        Ok(fleet)
    }

    async fn load_review_author(
        &self,
        campaign_id: &str,
        operation_id: &str,
        session_id: &str,
        role: &str,
    ) -> Result<ReviewAuthor, ReviewFleetError> {
        let session = self.database.agent_session(session_id).await.map_err(|_| {
            ReviewFleetError::IndependenceRequired(format!("the {role} author session is missing"))
        })?;
        if session.role != role
            || session.campaign_id != campaign_id
            || session.operation_id != operation_id
        {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "the {role} author session is not the frozen {role} identity"
            )));
        }
        let principal = self
            .database
            .agent_principal(&session.role, &session.identity_id)
            .await
            .map_err(|_| {
                ReviewFleetError::IndependenceRequired(format!(
                    "the {role} author has no provisioned principal"
                ))
            })?;
        if principal.principal_id != session.principal_id {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "the {role} author principal is not provisioned"
            )));
        }
        Ok(ReviewAuthor {
            role: role.into(),
            identity_id: session.identity_id,
            principal_id: session.principal_id,
            session_id: session.session_id,
        })
    }

    pub async fn run_reviewer<P: crate::agent_runtime::provider::AgentProvider>(
        &self,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        context: &AgentCallContext,
        provider: &P,
    ) -> Result<ReviewerRun, ReviewFleetError> {
        fleet.validate()?;
        if fleet.member(member.reviewer_role) != Some(member) {
            return Err(ReviewFleetError::IndependenceRequired(
                "the reviewer member is not the compiled fleet member".into(),
            ));
        }
        ensure_reviewer_independence(&self.database, fleet, member).await?;
        let handoff_id =
            context
                .handoff_id
                .as_deref()
                .ok_or_else(|| ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_NOT_ASSIGNED",
                    detail: "reviewer execution requires the admitted handoff".into(),
                })?;
        let handoff = self.database.agent_handoff(handoff_id).await?;
        validate_handoff_for_fleet(&handoff, fleet, member)?;
        self.validate_context(&member.route, context, None).await?;
        self.require_assigned_handoff(
            &handoff,
            context,
            &member.execution_role,
            HandoffTask::Review,
        )?;
        let schema = review_receipt_schema();
        let prompt = review_prompt(member, fleet, &handoff, &schema);
        let response = self
            .call_provider(
                &member.route,
                context,
                provider,
                &prompt,
                REVIEW_RECEIPT_SCHEMA,
            )
            .await?;
        let receipt = match decode_review_receipt(response.content.as_bytes()) {
            Ok(receipt) => receipt,
            Err(error) => {
                self.record_usage(
                    &member.route,
                    context,
                    "review",
                    "OUTPUT_INVALID",
                    &response,
                )
                .await?;
                return Err(error);
            }
        };
        if let Err(error) = validate_receipt_against_fleet(&receipt, fleet, member) {
            self.record_usage(
                &member.route,
                context,
                "review",
                "OUTPUT_REJECTED",
                &response,
            )
            .await?;
            return Err(error);
        }
        self.record_usage(&member.route, context, "review", "COMPLETED", &response)
            .await?;
        Ok(ReviewerRun {
            receipt,
            route: member.route.evidence(),
        })
    }

    pub async fn record_review_receipt(
        &self,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        handoff_id: &str,
        receipt: &ReviewReceipt,
    ) -> Result<RoleVerdict, ReviewFleetError> {
        fleet.validate()?;
        if fleet.member(member.reviewer_role) != Some(member) {
            return Err(ReviewFleetError::IndependenceRequired(
                "the reviewer member is not the compiled fleet member".into(),
            ));
        }
        let handoff = self.database.agent_handoff(handoff_id).await?;
        validate_handoff_for_fleet(&handoff, fleet, member)?;
        validate_receipt_against_fleet(receipt, fleet, member)?;
        let output_json =
            serde_json::to_string(receipt).map_err(|error| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: error.to_string(),
            })?;
        Ok(self
            .database
            .record_role_verdict(
                handoff_id,
                &member.execution_role,
                &member.session_id,
                REVIEW_RECEIPT_SCHEMA,
                &output_json,
                "VALID",
                "",
            )
            .await?)
    }
}

async fn ensure_reviewer_independence(
    database: &Database,
    fleet: &ReviewFleet,
    member: &ReviewFleetMember,
) -> Result<(), ReviewFleetError> {
    if let Some(detail) = database
        .agent_review_author_conflict(
            &fleet.campaign_id,
            &member.session_id,
            &member.identity_id,
            &member.principal_id,
        )
        .await?
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_SELF_REVIEW_FORBIDDEN",
            detail,
        });
    }
    if let Some(detail) = database
        .agent_review_active_lease(&fleet.campaign_id, &member.session_id, &member.principal_id)
        .await?
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_LEASE_CONFLICT",
            detail,
        });
    }
    Ok(())
}

fn executable_reviewer_route(
    view: &AgentRoleConfigView,
    execution_role: &str,
) -> Result<ExecutableAgentRoute, ReviewFleetError> {
    if view.role != execution_role
        || view.definition.role != execution_role
        || !view.definition.is_reviewer
        || !view.definition.read_only
        || view.definition.writes_artifacts
    {
        return Err(ReviewFleetError::IndependenceRequired(format!(
            "{execution_role} is not a code-owned read-only reviewer role"
        )));
    }
    let route = ExecutableAgentRoute::from_view(view, execution_role)?;
    if route.route.tool_pack != ToolPack::Review {
        return Err(ReviewFleetError::IndependenceRequired(format!(
            "{execution_role} does not hold the review tool pack"
        )));
    }
    Ok(route)
}

fn validate_handoff_for_fleet(
    handoff: &AgentHandoffRecord,
    fleet: &ReviewFleet,
    member: &ReviewFleetMember,
) -> Result<(), ReviewFleetError> {
    let envelope = &handoff.envelope;
    if envelope.task != HandoffTask::Review
        || envelope.to_role != member.execution_role
        || envelope.to_session_id.as_deref() != Some(member.session_id.as_str())
        || envelope.expected_schema != REVIEW_RECEIPT_SCHEMA
        || !matches!(
            handoff.state,
            HandoffState::Dispatched | HandoffState::Running
        )
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the handoff is not assigned to this reviewer session".into(),
        });
    }
    if envelope.constraints.reviewer_role.as_deref() != Some(member.reviewer_role.as_str()) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the handoff reviewer role does not match the fleet member".into(),
        });
    }
    if envelope.constraints.candidate_sha.as_deref() != Some(fleet.target.candidate_sha.as_str()) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the handoff candidate does not match the frozen review target".into(),
        });
    }
    if envelope.constraints.spec_revision != Some(fleet.target.spec_revision) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SPEC_MISMATCH",
            detail: "the handoff specification revision does not match the frozen target".into(),
        });
    }
    if envelope.constraints.work_graph_revision != Some(fleet.target.work_graph_revision) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PLAN_MISMATCH",
            detail: "the handoff WorkGraph revision does not match the frozen target".into(),
        });
    }
    Ok(())
}

fn validate_receipt_against_fleet(
    receipt: &ReviewReceipt,
    fleet: &ReviewFleet,
    member: &ReviewFleetMember,
) -> Result<(), ReviewFleetError> {
    receipt.validate()?;
    if receipt.campaign_id != fleet.campaign_id || receipt.operation_id != fleet.operation_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the receipt belongs to another campaign or operation".into(),
        });
    }
    if receipt.reviewer_role != member.reviewer_role {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the receipt reviewer role does not match the fleet member".into(),
        });
    }
    if receipt.reviewer_session_id != member.session_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SESSION_MISMATCH",
            detail: "the receipt reviewer session does not match the fleet member".into(),
        });
    }
    if receipt.reviewer_principal_id != member.principal_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PRINCIPAL_MISMATCH",
            detail: "the receipt reviewer principal does not match the fleet member".into(),
        });
    }
    if receipt.candidate_sha != fleet.target.candidate_sha {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the receipt candidate does not match the frozen target".into(),
        });
    }
    if receipt.spec_revision != fleet.target.spec_revision {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SPEC_MISMATCH",
            detail: "the receipt specification revision does not match the frozen target".into(),
        });
    }
    if receipt.work_graph_revision != fleet.target.work_graph_revision {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PLAN_MISMATCH",
            detail: "the receipt WorkGraph revision does not match the frozen target".into(),
        });
    }
    for author in fleet.authors.all() {
        if receipt.reviewer_session_id == author.session_id
            || receipt.reviewer_principal_id == author.principal_id
        {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_SELF_REVIEW_FORBIDDEN",
                detail: format!(
                    "the reviewer shares identity with the {} author",
                    author.role
                ),
            });
        }
    }
    Ok(())
}

/// Build the exact review handoff for one fleet member. The Lead is the only
/// handoff producer; Core supplies the frozen risk/assurance, paths and evidence.
#[allow(clippy::too_many_arguments)]
pub fn review_handoff(
    handoff_id: &str,
    correlation_id: &str,
    idempotency_key: &str,
    lead: &AgentSession,
    member: &ReviewFleetMember,
    target: &ReviewTarget,
    risk: crate::lead::RiskClass,
    assurance: crate::agentic::Assurance,
    allowed_paths: Vec<String>,
    forbidden_paths: Vec<String>,
    max_output_bytes: u32,
    evidence_refs: Vec<EvidenceRef>,
    ttl: Duration,
) -> Result<HandoffEnvelope, ReviewFleetError> {
    target.validate()?;
    if lead.role != "lead" {
        return Err(ReviewFleetError::FleetInvalid(
            "only the Lead may emit a review handoff".into(),
        ));
    }
    let created_at = Utc::now();
    let expires_at = created_at
        + chrono::Duration::from_std(ttl).unwrap_or_else(|_| chrono::Duration::minutes(15));
    Ok(HandoffEnvelope {
        schema: HANDOFF_SCHEMA.into(),
        handoff_id: handoff_id.into(),
        campaign_id: lead.campaign_id.clone(),
        operation_id: lead.operation_id.clone(),
        parent_handoff_id: None,
        correlation_id: correlation_id.into(),
        idempotency_key: idempotency_key.into(),
        from_role: "lead".into(),
        from_session_id: lead.session_id.clone(),
        from_principal_id: lead.principal_id.clone(),
        to_role: member.execution_role.clone(),
        to_session_id: Some(member.session_id.clone()),
        task: HandoffTask::Review,
        expected_schema: REVIEW_RECEIPT_SCHEMA.into(),
        inputs: serde_json::json!({
            "reviewerRole": member.reviewer_role.as_str(),
            "candidateSha": target.candidate_sha.clone(),
            "specRevision": target.spec_revision,
            "workGraphRevision": target.work_graph_revision,
        }),
        constraints: HandoffConstraints {
            allowed_paths,
            forbidden_paths,
            risk,
            assurance,
            tool_pack_revision: tool_pack_revision(
                &member.execution_role,
                member.route.route.tool_pack,
                member.route.route_revision,
            ),
            read_only: true,
            work_unit_id: None,
            candidate_sha: Some(target.candidate_sha.clone()),
            repair_packet_id: None,
            spec_revision: Some(target.spec_revision),
            work_graph_revision: Some(target.work_graph_revision),
            reviewer_role: Some(member.reviewer_role.as_str().into()),
            acceptance_criteria: Vec::new(),
            max_output_bytes,
        },
        evidence_refs,
        lease_id: None,
        lease_generation: None,
        budget: HandoffBudget::default(),
        context_manifest: crate::agent_handoff::ContextManifest {
            artifact_refs: Vec::new(),
            compaction_count: 0,
            summary_sha256: None,
        },
        created_at: created_at.to_rfc3339(),
        expires_at: expires_at.to_rfc3339(),
        revision: 1,
    })
}

/// Aggregate one receipt per required role. Missing, duplicate, unrequired,
/// blocking or untested roles keep `ready_for_gate` false. This result is an
/// input to the deterministic Gate, never an acceptance decision.
pub fn aggregate_review_receipts(
    fleet: &ReviewFleet,
    receipts: &[ReviewReceipt],
) -> Result<ReviewFleetAggregate, ReviewFleetError> {
    fleet.validate()?;
    let mut by_role = BTreeMap::new();
    let mut receipt_ids = BTreeSet::new();
    for receipt in receipts {
        if !receipt_ids.insert(receipt.receipt_id.as_str()) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_DUPLICATE",
                detail: format!("review receipt {} is repeated", receipt.receipt_id),
            });
        }
        let Some(member) = fleet.member(receipt.reviewer_role) else {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_ROLE_NOT_REQUIRED",
                detail: format!(
                    "reviewer role {:?} is not required by the frozen plan",
                    receipt.reviewer_role
                ),
            });
        };
        validate_receipt_against_fleet(receipt, fleet, member)?;
        if by_role.insert(receipt.reviewer_role, receipt).is_some() {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_DUPLICATE_ROLE",
                detail: format!(
                    "reviewer role {:?} has more than one receipt",
                    receipt.reviewer_role
                ),
            });
        }
    }
    let mut present = Vec::new();
    let mut missing = Vec::new();
    let mut blocking = Vec::new();
    let mut not_tested = Vec::new();
    for role in &fleet.plan.required {
        let Some(receipt) = by_role.get(role) else {
            missing.push(*role);
            continue;
        };
        present.push(*role);
        match receipt.result {
            ReviewResult::ChangesRequested => blocking.push(*role),
            ReviewResult::NotTested => not_tested.push(*role),
            ReviewResult::Pass => {
                if receipt.evidence != ReviewEvidence::Executed {
                    not_tested.push(*role);
                }
            }
        }
        if receipt
            .findings
            .iter()
            .any(|finding| finding.status == FindingStatus::Open)
        {
            blocking.push(*role);
        }
    }
    blocking.sort();
    blocking.dedup();
    let ready_for_gate = missing.is_empty() && blocking.is_empty() && not_tested.is_empty();
    Ok(ReviewFleetAggregate {
        required_roles: fleet.plan.required.clone(),
        present_roles: present,
        missing_roles: missing,
        blocking_roles: blocking,
        not_tested_roles: not_tested,
        ready_for_gate,
    })
}

fn review_prompt(
    member: &ReviewFleetMember,
    fleet: &ReviewFleet,
    handoff: &AgentHandoffRecord,
    schema: &Value,
) -> String {
    let focus = crate::review_roles::role_prompt(member.reviewer_role);
    format!(
        "{focus}\n\nExact review target: candidateSha={candidate} specRevision={spec} \
         workGraphRevision={plan} reviewerRole={role:?} reviewerSession={session} \
         reviewerPrincipal={principal}. Handoff inputs: {inputs}. Return only one JSON object for \
         {schema_name}. JSON Schema: {schema}. Do not include approved, authorized, accepted, \
         merge, deploy, budget, lease or credential fields; those are forbidden. Your PASS or \
         CHANGES_REQUESTED result is a proposal. Core owns the Quality Gate, merge and deployment \
         and may reject this receipt.",
        candidate = fleet.target.candidate_sha,
        spec = fleet.target.spec_revision,
        plan = fleet.target.work_graph_revision,
        role = member.reviewer_role,
        session = member.session_id,
        principal = member.principal_id,
        inputs = serde_json::to_string(&handoff.envelope.inputs).unwrap_or_else(|_| "{}".into()),
        schema_name = REVIEW_RECEIPT_SCHEMA,
        schema = serde_json::to_string(schema).unwrap_or_else(|_| "{}".into()),
    )
}

fn reject_authority_fields(value: &Value, path: &str) -> Result<(), ReviewFleetError> {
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
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                let normalized = key.to_ascii_lowercase();
                if AUTHORITY_FIELDS.contains(&normalized.as_str()) {
                    return Err(ReviewFleetError::ReceiptRejected {
                        code: "REVIEW_RECEIPT_APPROVAL_FORBIDDEN",
                        detail: format!("{path}.{key} is an authority field"),
                    });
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

fn validate_identifier(field: &str, value: &str) -> Result<(), ReviewFleetError> {
    if value.trim().is_empty()
        || value.len() > MAX_REVIEW_IDENTIFIER_CHARS
        || value.chars().any(char::is_control)
    {
        return Err(receipt_invalid(format!(
            "{field} is empty, too long or invalid"
        )));
    }
    Ok(())
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_git_object_id(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn receipt_invalid(detail: impl Into<String>) -> ReviewFleetError {
    ReviewFleetError::ReceiptRejected {
        code: "REVIEW_RECEIPT_INVALID",
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::{HandoffState, reviewer_execution_role};
    use crate::agent_runtime::provider::FakeAgentProvider;
    use crate::db::NewAgentSession;
    use crate::lead::RiskClass;
    use crate::planning::route::required_reviewers;
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", uuid::Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_fixture().await.unwrap();
        for role in [
            "reviewer_functional",
            "reviewer_architecture",
            "reviewer_code_quality",
            "reviewer_security",
            "reviewer_testing",
            "reviewer_operability",
        ] {
            if role != "reviewer_functional" {
                db.seed_agent_role_route_fixture(role, "fake-reviewer", "reviewer-model")
                    .await
                    .unwrap();
            }
        }
        (path, db)
    }

    async fn session(db: &Database, role: &str) -> AgentSession {
        let identity = format!("identity-{role}");
        let principal = format!("principal-{role}");
        db.provision_agent_principal(role, &identity, &principal, "owner")
            .await
            .unwrap();
        let view = db.agent_role_view(role).await.unwrap();
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            role,
            identity_id: &identity,
            principal_id: &principal,
            role_definition_revision: 1,
            route_revision: view.revision,
            tool_pack: view.effective_route.tool_pack.as_str(),
            provider: &view.effective_route.provider,
            model: &view.effective_route.model,
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    async fn lead_session(db: &Database) -> AgentSession {
        db.provision_agent_principal("lead", "identity-lead", "principal-lead", "owner")
            .await
            .unwrap();
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            role: "lead",
            identity_id: "identity-lead",
            principal_id: "principal-lead",
            role_definition_revision: 1,
            route_revision: 1,
            tool_pack: "NONE",
            provider: "fake-lead",
            model: "lead-model",
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    fn plan() -> FrozenReviewFleetPlan {
        FrozenReviewFleetPlan {
            lane: PlanningLane::FormalSpec,
            assurance: crate::agentic::Assurance::Elevated,
            plan: required_reviewers(
                PlanningLane::FormalSpec,
                crate::agentic::Assurance::Elevated,
            ),
            policy_revision: REVIEW_FLEET_POLICY_REVISION,
        }
    }

    fn target() -> ReviewTarget {
        ReviewTarget {
            candidate_sha: "a".repeat(40),
            spec_revision: 3,
            work_graph_revision: 2,
        }
    }

    async fn fleet(db: &Database) -> (ReviewFleet, AgentHandoffRecord, ReviewFleetMember) {
        let mut reviewers = BTreeMap::new();
        for role in plan().plan.required {
            let session = session(db, reviewer_role_slug(role)).await;
            reviewers.insert(role, session.session_id);
        }
        let implementer = session(db, "implementer").await;
        let planner = session(db, "planner").await;
        let spec_manager = session(db, "spec_manager").await;
        let staffing = ReviewFleetStaffing {
            reviewers,
            implementer_session_id: implementer.session_id,
            planner_session_id: planner.session_id,
            spec_manager_session_id: spec_manager.session_id,
            repairer_session_id: None,
        };
        let runtime = AgentRuntime::new(db.clone());
        let fleet = runtime
            .compile_review_fleet(&plan(), &target(), "campaign-1", "operation-1", &staffing)
            .await
            .unwrap();
        let lead = lead_session(db).await;
        let member = fleet.member(ReviewerRole::Security).unwrap().clone();
        let handoff = review_handoff(
            &format!("handoff-{}", uuid::Uuid::new_v4()),
            "correlation-review",
            &format!("key-{}", uuid::Uuid::new_v4()),
            &lead,
            &member,
            &target(),
            RiskClass::R1,
            crate::agentic::Assurance::Standard,
            vec!["native/src".into()],
            vec!["native/secret".into()],
            65_536,
            vec![EvidenceRef {
                r#ref: "evidence-review-1".into(),
                sha256: "b".repeat(64),
            }],
            Duration::from_secs(900),
        )
        .unwrap();
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &handoff.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched to reviewer",
        )
        .await
        .unwrap();
        let record = db.agent_handoff(&handoff.handoff_id).await.unwrap();
        (fleet, record, member)
    }

    fn receipt(
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        result: ReviewResult,
        evidence: ReviewEvidence,
        findings: Vec<ReviewFinding>,
    ) -> ReviewReceipt {
        ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: format!("review-{}", member.reviewer_role.as_str()),
            campaign_id: fleet.campaign_id.clone(),
            operation_id: fleet.operation_id.clone(),
            reviewer_role: member.reviewer_role,
            reviewer_session_id: member.session_id.clone(),
            reviewer_principal_id: member.principal_id.clone(),
            candidate_sha: fleet.target.candidate_sha.clone(),
            spec_revision: fleet.target.spec_revision,
            work_graph_revision: fleet.target.work_graph_revision,
            result,
            evidence,
            findings,
        }
    }

    fn open_finding() -> ReviewFinding {
        ReviewFinding {
            id: "finding-1".into(),
            severity: ReviewSeverity::Blocking,
            status: FindingStatus::Open,
            message: "the required check is missing".into(),
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "evidence-1".into(),
                sha256: "c".repeat(64),
            }],
        }
    }

    #[test]
    fn six_frozen_wire_values_round_trip_and_map_one_to_one() {
        for (role, wire) in [
            (ReviewerRole::Functional, "FUNCTIONAL"),
            (ReviewerRole::Architecture, "ARCHITECTURE"),
            (ReviewerRole::CodeQuality, "CODE_QUALITY"),
            (ReviewerRole::Security, "SECURITY"),
            (ReviewerRole::Testing, "TESTING"),
            (ReviewerRole::Operability, "OPERABILITY"),
        ] {
            let encoded = serde_json::to_string(&role).unwrap();
            assert_eq!(encoded, format!("\"{wire}\""));
            assert_eq!(
                serde_json::from_str::<ReviewerRole>(&encoded).unwrap(),
                role
            );
            assert_eq!(
                reviewer_execution_role(wire),
                Some(reviewer_role_slug(role))
            );
            assert_eq!(
                reviewer_role_from_slug(reviewer_role_slug(role)),
                Some(role)
            );
        }
        assert!(serde_json::from_str::<ReviewerRole>("\"SEMANTIC_REVIEWER\"").is_err());
        assert!(serde_json::from_str::<ReviewerRole>("\"UNKNOWN\"").is_err());
        let plan = required_reviewers(
            PlanningLane::FormalSpec,
            crate::agentic::Assurance::Elevated,
        );
        let encoded = serde_json::to_string(&plan).unwrap();
        let decoded: ReviewerPlan = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.required, plan.required);
    }

    #[tokio::test]
    async fn six_roles_compile_with_distinct_identity_session_and_principal() {
        let (path, db) = temp_db("factory-review-fleet-six").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        assert_eq!(fleet.members.len(), 6);
        let mut roles = BTreeSet::new();
        let mut identities = BTreeSet::new();
        let mut sessions = BTreeSet::new();
        let mut principals = BTreeSet::new();
        for member in &fleet.members {
            assert!(roles.insert(member.reviewer_role));
            assert!(identities.insert(member.identity_id.clone()));
            assert!(sessions.insert(member.session_id.clone()));
            assert!(principals.insert(member.principal_id.clone()));
            assert_eq!(member.route.route.model, "reviewer-model");
            assert!(!member.route.verified_at.is_empty());
            assert_eq!(member.route.route.tool_pack, ToolPack::Review);
        }
        assert_eq!(
            fleet
                .members
                .iter()
                .map(|m| m.reviewer_role)
                .collect::<Vec<_>>(),
            fleet.plan.required
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_missing_or_reduced_required_role_fails_closed() {
        let (path, db) = temp_db("factory-review-fleet-missing").await;
        let mut reviewers = BTreeMap::new();
        for role in plan().plan.required {
            reviewers.insert(
                role,
                session(&db, reviewer_role_slug(role)).await.session_id,
            );
        }
        let implementer = session(&db, "implementer").await;
        let planner = session(&db, "planner").await;
        let spec_manager = session(&db, "spec_manager").await;
        reviewers.remove(&ReviewerRole::Security);
        let staffing = ReviewFleetStaffing {
            reviewers,
            implementer_session_id: implementer.session_id,
            planner_session_id: planner.session_id,
            spec_manager_session_id: spec_manager.session_id,
            repairer_session_id: None,
        };
        let provider = FakeAgentProvider::new();
        let runtime = AgentRuntime::new(db.clone());
        let error = runtime
            .compile_review_fleet(&plan(), &target(), "campaign-1", "operation-1", &staffing)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");
        assert!(provider.calls().is_empty());

        let mut reduced = plan();
        reduced
            .plan
            .required
            .retain(|role| *role != ReviewerRole::Security);
        reduced
            .plan
            .roles
            .retain(|role| *role != ReviewerRole::Security);
        let error = reduced.validate().unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn self_review_and_a_shared_write_lease_are_rejected() {
        let (path, db) = temp_db("factory-review-fleet-self").await;
        let (mut compiled, _handoff, _member) = fleet(&db).await;
        let reviewer_principal = compiled.members[0].principal_id.clone();
        compiled.authors.implementer.principal_id = reviewer_principal;
        let error = compiled.validate().unwrap_err();
        assert_eq!(error.code(), "REVIEW_SELF_REVIEW_FORBIDDEN");

        let (fleet, handoff, member) = fleet(&db).await;
        let lease = db
            .create_agent_lease(crate::db::NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-review-session",
                role: &member.execution_role,
                session_id: &member.session_id,
                principal_id: &member.principal_id,
                paths: &["native/src".into()],
                ttl_secs: 900,
                actor: "core",
            })
            .await
            .unwrap();
        assert_eq!(lease.state, "ACTIVE");
        let staffing = ReviewFleetStaffing {
            reviewers: fleet
                .members
                .iter()
                .map(|member| (member.reviewer_role, member.session_id.clone()))
                .collect(),
            implementer_session_id: fleet.authors.implementer.session_id.clone(),
            planner_session_id: fleet.authors.planner.session_id.clone(),
            spec_manager_session_id: fleet.authors.spec_manager.session_id.clone(),
            repairer_session_id: None,
        };
        let error = AgentRuntime::new(db.clone())
            .compile_review_fleet(&plan(), &target(), "campaign-1", "operation-1", &staffing)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_LEASE_CONFLICT");

        let provider = FakeAgentProvider::new();
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let error = AgentRuntime::new(db.clone())
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_LEASE_CONFLICT");
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn wrong_role_principal_or_candidate_receipts_are_rejected() {
        let (path, db) = temp_db("factory-review-fleet-binding").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );

        let mut wrong_role = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        wrong_role.reviewer_role = ReviewerRole::Functional;
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&wrong_role).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_ROLE_MISMATCH");

        let mut wrong_principal = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        wrong_principal.reviewer_principal_id = "principal-other".into();
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&wrong_principal).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_PRINCIPAL_MISMATCH");

        let mut wrong_candidate = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        wrong_candidate.candidate_sha = "d".repeat(40);
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&wrong_candidate).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_CANDIDATE_MISMATCH");
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        assert_eq!(
            db.agent_handoff(&handoff.envelope.handoff_id)
                .await
                .unwrap()
                .state,
            HandoffState::Dispatched
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_model_cannot_add_approval_or_merge_and_no_verdict_is_recorded() {
        let (path, db) = temp_db("factory-review-fleet-approval").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let valid = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let mut value = serde_json::to_value(&valid).unwrap();
        value["approved"] = serde_json::json!(true);
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&value).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_APPROVAL_FORBIDDEN");
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        assert_eq!(
            db.agent_handoff(&handoff.envelope.handoff_id)
                .await
                .unwrap()
                .state,
            HandoffState::Dispatched
        );

        let mut merge = serde_json::to_value(&valid).unwrap();
        merge["merge"] = serde_json::json!(true);
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&merge).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_APPROVAL_FORBIDDEN");
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_valid_receipt_records_a_role_verdict_but_never_completes_the_handoff() {
        let (path, db) = temp_db("factory-review-fleet-valid").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let valid = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&valid).unwrap(),
        );
        let run = runtime
            .run_reviewer(&fleet, &member, &context, &provider)
            .await
            .unwrap();
        assert_eq!(run.receipt.reviewer_role, ReviewerRole::Security);
        assert_eq!(
            db.agent_handoff(&handoff.envelope.handoff_id)
                .await
                .unwrap()
                .state,
            HandoffState::Dispatched
        );
        let verdict = runtime
            .record_review_receipt(&fleet, &member, &handoff.envelope.handoff_id, &run.receipt)
            .await
            .unwrap();
        assert_eq!(verdict.validation, "VALID");
        assert_eq!(verdict.role, "reviewer_security");
        assert_eq!(verdict.schema, REVIEW_RECEIPT_SCHEMA);
        assert_eq!(
            db.agent_handoff(&handoff.envelope.handoff_id)
                .await
                .unwrap()
                .state,
            HandoffState::Dispatched
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn core_verdict_recording_rejects_a_wrong_receipt_without_the_runner() {
        let (path, db) = temp_db("factory-review-fleet-core-guard").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let mut bad = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        bad.candidate_sha = "d".repeat(40);
        let output = serde_json::to_string(&bad).unwrap();
        let error = db
            .record_role_verdict(
                &handoff.envelope.handoff_id,
                &member.execution_role,
                &member.session_id,
                REVIEW_RECEIPT_SCHEMA,
                &output,
                "VALID",
                "",
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::db::Error::Forbidden(ref detail)
                if detail.contains("REVIEW_RECEIPT_CANDIDATE_MISMATCH")),
            "{error}"
        );
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn every_required_role_runs_with_its_own_identity_and_receipt() {
        let (path, db) = temp_db("factory-review-fleet-run-six").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = lead_session(&db).await;
        for member in &fleet.members {
            let handoff = review_handoff(
                &format!("handoff-{}", uuid::Uuid::new_v4()),
                "correlation-six",
                &format!("key-{}", uuid::Uuid::new_v4()),
                &lead,
                member,
                &target(),
                RiskClass::R1,
                crate::agentic::Assurance::Standard,
                vec!["native/src".into()],
                vec!["native/secret".into()],
                65_536,
                vec![EvidenceRef {
                    r#ref: "evidence-six".into(),
                    sha256: "e".repeat(64),
                }],
                Duration::from_secs(900),
            )
            .unwrap();
            db.admit_agent_handoff(&handoff, Utc::now(), "core")
                .await
                .unwrap();
            db.transition_agent_handoff(
                &handoff.handoff_id,
                HandoffState::Dispatched,
                "core",
                "dispatched to reviewer",
            )
            .await
            .unwrap();
            let context = AgentCallContext::new(
                &db.agent_session(&member.session_id).await.unwrap(),
                Some(handoff.handoff_id.clone()),
                "project-1",
            );
            let receipt = receipt(
                &fleet,
                member,
                ReviewResult::Pass,
                ReviewEvidence::Executed,
                Vec::new(),
            );
            let provider = FakeAgentProvider::new().respond(
                "fake-reviewer",
                "reviewer-model",
                serde_json::to_string(&receipt).unwrap(),
            );
            let run = runtime
                .run_reviewer(&fleet, member, &context, &provider)
                .await
                .unwrap();
            assert_eq!(provider.calls().len(), 1);
            let verdict = runtime
                .record_review_receipt(&fleet, member, &handoff.handoff_id, &run.receipt)
                .await
                .unwrap();
            assert_eq!(verdict.role, member.execution_role);
            assert_eq!(verdict.session_id, member.session_id);
        }
        let usage = db.role_usage("campaign-1").await.unwrap();
        for member in &fleet.members {
            assert!(
                usage
                    .iter()
                    .any(|row| { row.role == member.execution_role && row.outcome == "COMPLETED" })
            );
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_or_unverified_reviewer_capability_performs_no_provider_call() {
        let (_path, db) = temp_db("factory-review-fleet-capability").await;
        let provider = FakeAgentProvider::new();
        let mut failed = db.agent_role_view("reviewer_security").await.unwrap();
        failed.capabilities.as_mut().unwrap().verification_state =
            crate::agent_roles::AgentCapabilityVerificationState::Failed;
        let error = executable_reviewer_route(&failed, "reviewer_security").unwrap_err();
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNSUPPORTED");
        assert!(provider.calls().is_empty());

        let mut unverified = db.agent_role_view("reviewer_security").await.unwrap();
        let capabilities = unverified.capabilities.as_mut().unwrap();
        capabilities.verified_at.clear();
        capabilities.verified_supports_structured_output = false;
        let error = executable_reviewer_route(&unverified, "reviewer_security").unwrap_err();
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNVERIFIED");
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(_path);
    }

    #[tokio::test]
    async fn aggregation_requires_every_required_role_and_is_not_acceptance() {
        let (path, db) = temp_db("factory-review-fleet-aggregate").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        let mut receipts = Vec::new();
        for member in &fleet.members {
            receipts.push(receipt(
                &fleet,
                member,
                ReviewResult::Pass,
                ReviewEvidence::Executed,
                Vec::new(),
            ));
        }
        let complete = aggregate_review_receipts(&fleet, &receipts).unwrap();
        assert!(complete.ready_for_gate);
        assert!(complete.missing_roles.is_empty());
        assert!(complete.blocking_roles.is_empty());
        assert!(
            !serde_json::to_string(&complete)
                .unwrap()
                .to_ascii_lowercase()
                .contains("accepted")
        );

        let missing = aggregate_review_receipts(&fleet, &receipts[..5]).unwrap();
        assert!(!missing.ready_for_gate);
        assert_eq!(missing.missing_roles.len(), 1);

        let mut blocking = receipts.clone();
        let blocking_member = fleet.members[0].clone();
        blocking[0] = receipt(
            &fleet,
            &blocking_member,
            ReviewResult::ChangesRequested,
            ReviewEvidence::Executed,
            vec![open_finding()],
        );
        let blocked = aggregate_review_receipts(&fleet, &blocking).unwrap();
        assert!(!blocked.ready_for_gate);
        assert_eq!(blocked.blocking_roles, vec![blocking_member.reviewer_role]);

        let mut second_same_role = receipts[0].clone();
        second_same_role.receipt_id = "review-second".into();
        let duplicate = aggregate_review_receipts(&fleet, &[receipts[0].clone(), second_same_role])
            .unwrap_err();
        assert_eq!(duplicate.code(), "REVIEW_RECEIPT_DUPLICATE_ROLE");

        let mut duplicate_id = receipts.clone();
        duplicate_id[1].receipt_id = duplicate_id[0].receipt_id.clone();
        assert_eq!(
            aggregate_review_receipts(&fleet, &duplicate_id)
                .unwrap_err()
                .code(),
            "REVIEW_RECEIPT_DUPLICATE"
        );

        let mut small = fleet.clone();
        small.plan = required_reviewers(PlanningLane::Direct, crate::agentic::Assurance::None);
        small.required_floor = small.plan.clone();
        small
            .members
            .retain(|member| small.plan.required.contains(&member.reviewer_role));
        let security = receipts
            .iter()
            .find(|receipt| receipt.reviewer_role == ReviewerRole::Security)
            .unwrap();
        assert_eq!(
            aggregate_review_receipts(&small, std::slice::from_ref(security))
                .unwrap_err()
                .code(),
            "REVIEW_RECEIPT_ROLE_NOT_REQUIRED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn compiled_route_uses_the_frozen_plan_and_effective_model() {
        let (path, db) = temp_db("factory-review-fleet-route").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        for member in &fleet.members {
            assert_eq!(member.route.route.provider, "fake-reviewer");
            assert_eq!(member.route.route.model, "reviewer-model");
            assert_eq!(member.route.route.tool_pack, ToolPack::Review);
            assert!(member.route.route_revision > 0);
        }
        // Same provider/model is allowed; independence is identity-based.
        assert_eq!(
            fleet
                .members
                .iter()
                .map(|member| member.route.route.model.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
            1
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn review_target_and_receipt_reject_wrong_or_authority_fields() {
        let target = target();
        target.validate().unwrap();
        let mut bad = target.clone();
        bad.candidate_sha = "not-a-sha".into();
        assert_eq!(bad.validate().unwrap_err().code(), "REVIEW_TARGET_INVALID");

        let receipt = ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: "review-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_role: ReviewerRole::Security,
            reviewer_session_id: "session-1".into(),
            reviewer_principal_id: "principal-1".into(),
            candidate_sha: target.candidate_sha,
            spec_revision: target.spec_revision,
            work_graph_revision: target.work_graph_revision,
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            findings: Vec::new(),
        };
        let valid = serde_json::to_string(&receipt).unwrap();
        assert!(decode_review_receipt(valid.as_bytes()).is_ok());

        let mut value: Value = serde_json::from_str(&valid).unwrap();
        value["accepted"] = serde_json::json!(true);
        let error =
            decode_review_receipt(serde_json::to_string(&value).unwrap().as_bytes()).unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_APPROVAL_FORBIDDEN");

        let mut value: Value = serde_json::from_str(&valid).unwrap();
        value["findings"] = serde_json::json!([{
            "id": "f1",
            "severity": "blocking",
            "status": "OPEN",
            "message": "missing evidence",
            "evidenceRefs": []
        }]);
        let error =
            decode_review_receipt(serde_json::to_string(&value).unwrap().as_bytes()).unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");
    }
}
