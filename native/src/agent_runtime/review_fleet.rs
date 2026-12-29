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
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::agent_assets::BundleOptions;
use crate::agent_handoff::{
    EvidenceRef, FROZEN_REVIEWER_ROLES, HANDOFF_SCHEMA, HandoffBudget, HandoffConstraints,
    HandoffEnvelope, HandoffState, HandoffTask,
};
use crate::agent_roles::ReviewerSpecialization;
use crate::agent_roles::{
    AgentRoleConfigView, ToolPack, resolve_reviewer_specialization_route, tool_pack_revision,
};
use crate::agent_runtime::{
    AgentCallContext, AgentRuntime, AgentRuntimeError, ExecutableAgentRoute, RouteEvidence,
};
use crate::db::{AgentHandoffRecord, AgentSession, Database, RoleVerdict};
use crate::execution_profile::ReviewMode;
use crate::output_contracts::{self, CombinedReviewReceipt, ReviewRouteEvidence};
use crate::planning::route::{ReviewFloorInput, required_reviewers, validate_planner_review_plan};
use crate::planning::{FindingStatus, PlanningLane, ReviewPlan, ReviewerPlan, ReviewerRole};

pub const REVIEW_RECEIPT_SCHEMA: &str = "factory.review_receipt.v1";
pub const REVIEW_COMBINED_RECEIPT_SCHEMA: &str = "factory.combined_review_receipt.v1";
pub const REVIEW_FLEET_POLICY_REVISION: u32 = 1;
pub const MAX_REVIEW_FINDINGS: usize = 32;
pub const MAX_REVIEW_MESSAGE_CHARS: usize = 2_000;
pub const MAX_REVIEW_RECEIPT_BYTES: usize = 65_536;
pub const MAX_REVIEW_BUNDLE_BYTES: usize = 384 * 1024;
pub const MAX_REVIEW_BUNDLE_FIELD_CHARS: usize = 128 * 1024;
pub const MAX_REVIEW_BUNDLE_EVIDENCE: usize = 32;
pub const MAX_REVIEW_IDENTIFIER_CHARS: usize = 128;

#[derive(Debug, Error)]
pub enum ReviewFleetError {
    #[error("reviewer independence required: {0}")]
    IndependenceRequired(String),
    #[error("review target is invalid: {0}")]
    TargetInvalid(String),
    #[error("review fleet is invalid: {0}")]
    FleetInvalid(String),
    #[error("review fleet is not the exact compiled fleet: {0}")]
    FleetUnsealed(String),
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
            Self::FleetUnsealed(_) => "REVIEW_FLEET_UNSEALED",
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

impl ReviewResult {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::ChangesRequested => "CHANGES_REQUESTED",
            Self::NotTested => "NOT_TESTED",
        }
    }
}

impl ReviewEvidence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Executed => "EXECUTED",
            Self::Mocked => "MOCKED",
            Self::Unknown => "UNKNOWN",
        }
    }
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
pub struct ReviewBundleEvidence {
    #[serde(rename = "ref")]
    pub reference: String,
    pub sha256: String,
    pub executed: bool,
    pub content: String,
}

/// The exact read-only bundle a reviewer must see before it can produce a
/// receipt: candidate identity, diff, specification, WorkGraph and evidence.
/// Core loads it through [`ReviewBundleSource`]; the runtime never invents it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewBundle {
    pub candidate_sha: String,
    pub candidate_tree_sha: String,
    pub spec_revision: u32,
    pub work_graph_revision: u32,
    pub diff: String,
    pub spec: String,
    pub work_graph: String,
    pub evidence: Vec<ReviewBundleEvidence>,
}

impl ReviewBundle {
    pub fn validate(&self, target: &ReviewTarget) -> Result<(), ReviewFleetError> {
        target.validate()?;
        if self.candidate_sha != target.candidate_sha
            || self.spec_revision != target.spec_revision
            || self.work_graph_revision != target.work_graph_revision
        {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_TARGET_MISMATCH",
                detail: "the review bundle target does not match the frozen fleet target".into(),
            });
        }
        if !is_git_object_id(&self.candidate_tree_sha) {
            return Err(review_bundle_invalid(
                "candidateTreeSha must be a 40-character lowercase Git object id",
            ));
        }
        for (field, value) in [
            ("diff", self.diff.as_str()),
            ("spec", self.spec.as_str()),
            ("workGraph", self.work_graph.as_str()),
        ] {
            validate_bundle_text(field, value)?;
        }
        if self.evidence.is_empty() || self.evidence.len() > MAX_REVIEW_BUNDLE_EVIDENCE {
            return Err(review_bundle_invalid(
                "the review bundle requires bounded non-empty evidence",
            ));
        }
        let mut refs = BTreeSet::new();
        let mut executed = false;
        for evidence in &self.evidence {
            validate_identifier("bundleEvidenceRef", &evidence.reference)?;
            if !is_sha256(&evidence.sha256) {
                return Err(review_bundle_invalid(
                    "bundle evidence sha256 must be 64 lowercase hex characters",
                ));
            }
            validate_bundle_text("bundleEvidenceContent", &evidence.content)?;
            if sha256_hex(evidence.content.as_bytes()) != evidence.sha256 {
                return Err(review_bundle_invalid(
                    "bundle evidence content does not match its declared sha256",
                ));
            }
            if !refs.insert((evidence.reference.as_str(), evidence.sha256.as_str())) {
                return Err(review_bundle_invalid(
                    "bundle evidence references must be unique",
                ));
            }
            executed |= evidence.executed;
        }
        if !executed {
            return Err(review_bundle_invalid(
                "the review bundle requires at least one executed evidence item",
            ));
        }
        let encoded = serde_json::to_vec(self)
            .map_err(|_| review_bundle_invalid("the review bundle is not encodable"))?;
        if encoded.len() > MAX_REVIEW_BUNDLE_BYTES {
            return Err(review_bundle_invalid(
                "the review bundle exceeds its byte bound",
            ));
        }
        Ok(())
    }

    pub fn sha256(&self) -> String {
        let value = serde_json::to_value(self).expect("review bundle is serializable");
        let canonical = crate::agent_handoff::canonical_json(&value);
        sha256_hex(canonical.as_bytes())
    }

    pub fn evidence_refs(&self) -> Vec<ReviewEvidenceRef> {
        self.evidence
            .iter()
            .map(|evidence| ReviewEvidenceRef {
                reference: evidence.reference.clone(),
                sha256: evidence.sha256.clone(),
            })
            .collect()
    }

    pub fn executed_evidence_refs(&self) -> Vec<ReviewEvidenceRef> {
        self.evidence
            .iter()
            .filter(|evidence| evidence.executed)
            .map(|evidence| ReviewEvidenceRef {
                reference: evidence.reference.clone(),
                sha256: evidence.sha256.clone(),
            })
            .collect()
    }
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
    pub reviewer_mode: ReviewMode,
    pub reviewer_role: ReviewerRole,
    pub reviewer_session_id: String,
    pub reviewer_principal_id: String,
    pub candidate_sha: String,
    pub spec_revision: u32,
    pub work_graph_revision: u32,
    pub route: ReviewRouteEvidence,
    pub bundle_sha256: String,
    pub schema_sha256: String,
    pub result: ReviewResult,
    pub evidence: ReviewEvidence,
    pub evidence_refs: Vec<ReviewEvidenceRef>,
    pub findings: Vec<ReviewFinding>,
}

impl ReviewReceipt {
    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        if self.schema != REVIEW_RECEIPT_SCHEMA {
            return Err(receipt_invalid("the review receipt schema is not exact"));
        }
        let contract = output_contracts::contract("reviewer", "review").ok_or_else(|| {
            receipt_invalid("the reviewer/review output contract is not registered")
        })?;
        if self.schema_sha256 != contract.schema_sha256 {
            return Err(receipt_invalid(
                "schemaSha256 does not match the registered reviewer/review contract",
            ));
        }
        if self.reviewer_mode != ReviewMode::Independent {
            return Err(receipt_invalid(
                "a review_receipt.v1 must declare reviewerMode INDEPENDENT; COMBINED uses combined_review_receipt.v1",
            ));
        }
        validate_route_evidence(&self.route)?;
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
        if !is_sha256(&self.bundle_sha256) {
            return Err(receipt_invalid(
                "bundleSha256 must be 64 lowercase hex characters",
            ));
        }
        if self.evidence_refs.is_empty() || self.evidence_refs.len() > MAX_REVIEW_BUNDLE_EVIDENCE {
            return Err(receipt_invalid(
                "a review receipt requires bounded non-empty evidence references",
            ));
        }
        let mut receipt_evidence = BTreeSet::new();
        for reference in &self.evidence_refs {
            validate_evidence_ref("evidenceRef", reference)?;
            receipt_evidence.insert((reference.reference.as_str(), reference.sha256.as_str()));
        }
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
            if crate::environment_builder::util::redact(&finding.message) != finding.message {
                return Err(receipt_invalid(
                    "a finding message contains a secret-shaped value",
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
                validate_evidence_ref("findingEvidenceRef", reference)?;
                if !receipt_evidence
                    .contains(&(reference.reference.as_str(), reference.sha256.as_str()))
                {
                    return Err(receipt_invalid(
                        "a finding evidence reference is not in the receipt evidence list",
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
    pub mode: ReviewMode,
    pub planner_plan: Option<ReviewPlan>,
    pub policy_revision: u32,
    compile_seal: String,
}

impl FrozenReviewFleetPlan {
    pub fn new(
        lane: PlanningLane,
        assurance: crate::agentic::Assurance,
        plan: ReviewerPlan,
        policy_revision: u32,
    ) -> Result<Self, ReviewFleetError> {
        let mut frozen = Self {
            lane,
            assurance,
            plan,
            mode: ReviewMode::Independent,
            planner_plan: None,
            policy_revision,
            compile_seal: String::new(),
        };
        frozen.validate_semantics()?;
        frozen.compile_seal = frozen_plan_seal(&frozen);
        Ok(frozen)
    }

    /// Compile a fleet from the Planner's validated reviewPlan and Core's
    /// deterministic floor inputs. A plan missing a mandatory specialization
    /// or below the required mode is rejected before any session or model call.
    pub fn from_planner_review_plan(
        lane: PlanningLane,
        assurance: crate::agentic::Assurance,
        risk: crate::lead::RiskClass,
        planner_plan: ReviewPlan,
        floor_input: &ReviewFloorInput,
        policy_revision: u32,
    ) -> Result<Self, ReviewFleetError> {
        let floor = validate_planner_review_plan(&planner_plan, floor_input).map_err(|error| {
            ReviewFleetError::ReceiptRejected {
                code: error.code(),
                detail: error.to_string(),
            }
        })?;
        let mut plan = planner_plan.to_reviewer_plan();
        for specialization in &floor.required_specializations {
            let role = ReviewerRole::from(*specialization);
            if !plan.required.contains(&role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewPlan omits mandatory specialization {}",
                    specialization.as_str()
                )));
            }
        }
        plan.roles = plan.required.clone();
        let mode = planner_plan.requested_mode;
        let mut frozen = Self {
            lane,
            assurance,
            plan,
            mode,
            planner_plan: Some(planner_plan),
            policy_revision,
            compile_seal: String::new(),
        };
        let _ = risk;
        frozen.validate_semantics()?;
        frozen.compile_seal = frozen_plan_seal(&frozen);
        Ok(frozen)
    }

    pub fn requires_independent(&self) -> bool {
        self.mode == ReviewMode::Independent
            || matches!(
                self.assurance,
                crate::agentic::Assurance::Elevated | crate::agentic::Assurance::Critical
            )
            || self.lane == PlanningLane::FormalSpec
    }

    pub fn required_floor(&self) -> ReviewerPlan {
        required_reviewers(self.lane, self.assurance)
    }

    pub fn validate(&self) -> Result<(), ReviewFleetError> {
        self.validate_semantics()?;
        if self.compile_seal.is_empty() || self.compile_seal != frozen_plan_seal(self) {
            return Err(ReviewFleetError::FleetUnsealed(
                "the frozen plan was altered after compilation".into(),
            ));
        }
        Ok(())
    }

    fn validate_semantics(&self) -> Result<(), ReviewFleetError> {
        self.plan
            .validate()
            .map_err(ReviewFleetError::FleetInvalid)?;
        let floor = self.required_floor();
        floor.validate().map_err(ReviewFleetError::FleetInvalid)?;
        if self.policy_revision != REVIEW_FLEET_POLICY_REVISION {
            return Err(ReviewFleetError::FleetInvalid(
                "the review fleet policy revision is not the current code-owned revision".into(),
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

fn frozen_plan_seal(frozen: &FrozenReviewFleetPlan) -> String {
    let value = serde_json::json!({
        "lane": frozen.lane,
        "assurance": frozen.assurance,
        "plan": frozen.plan,
        "mode": frozen.mode.as_str(),
        "plannerPlan": frozen.planner_plan,
        "policyRevision": frozen.policy_revision,
    });
    sha256_hex(crate::agent_handoff::canonical_json(&value).as_bytes())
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
    pub state: String,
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
    pub specializations: Vec<ReviewerRole>,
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
    pub lane: PlanningLane,
    pub assurance: crate::agentic::Assurance,
    pub plan: ReviewerPlan,
    pub mode: ReviewMode,
    pub required_floor: ReviewerPlan,
    pub policy_revision: u32,
    pub members: Vec<ReviewFleetMember>,
    pub authors: ReviewAuthors,
    compile_seal: String,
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
            || self.policy_revision != REVIEW_FLEET_POLICY_REVISION
        {
            return Err(ReviewFleetError::FleetInvalid(
                "the review fleet identity or policy revision is incomplete or stale".into(),
            ));
        }
        self.target.validate()?;
        self.plan
            .validate()
            .map_err(ReviewFleetError::FleetInvalid)?;
        let floor = required_reviewers(self.lane, self.assurance);
        floor.validate().map_err(ReviewFleetError::FleetInvalid)?;
        if self.required_floor != floor {
            return Err(ReviewFleetError::FleetInvalid(
                "the stored review fleet floor is not the frozen lane/assurance floor".into(),
            ));
        }
        for role in &floor.required {
            if !self.plan.required.contains(role) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "the plan omits required reviewer role {role:?}"
                )));
            }
        }
        for author in self.authors.all() {
            if matches!(author.state.as_str(), "FAILED" | "CANCELLED" | "EXPIRED") {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "the {} author session is not usable for review",
                    author.role
                )));
            }
        }
        let required = self.plan.required.iter().copied().collect::<BTreeSet<_>>();
        if self.mode == ReviewMode::Combined {
            if self.members.len() != 1 {
                return Err(ReviewFleetError::IndependenceRequired(
                    "COMBINED review requires exactly one session, principal and receipt".into(),
                ));
            }
            let member = &self.members[0];
            let covered = member
                .specializations
                .iter()
                .copied()
                .collect::<BTreeSet<_>>();
            if member.specializations.len() != covered.len()
                || covered != required
                || member.specializations.len() != self.plan.required_count()
            {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_PLAN_INCOMPLETE",
                    detail:
                        "the combined reviewer member does not cover every required specialization"
                            .into(),
                });
            }
            if member.execution_role != "reviewer"
                || member.route.role != "reviewer"
                || member.route.definition.role != "reviewer"
                || !member.route.definition.is_reviewer
                || !member.route.definition.read_only
                || member.route.definition.writes_artifacts
                || member.route.route.tool_pack != ToolPack::Review
            {
                return Err(ReviewFleetError::IndependenceRequired(
                    "combined review is not assigned to a read-only canonical reviewer route"
                        .into(),
                ));
            }
            for author in self.authors.all() {
                if member.session_id == author.session_id
                    || member.identity_id == author.identity_id
                    || member.principal_id == author.principal_id
                {
                    return Err(ReviewFleetError::ReceiptRejected {
                        code: "REVIEW_SELF_REVIEW_FORBIDDEN",
                        detail: "the combined reviewer shares identity with an author".into(),
                    });
                }
            }
        } else {
            if self.members.len() != self.plan.required_count() {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "the fleet needs exactly {} independent reviewer roles",
                    self.plan.required_count()
                )));
            }
            let mut roles = BTreeSet::new();
            let mut identities = BTreeSet::new();
            let mut principals = BTreeSet::new();
            let mut sessions = BTreeSet::new();
            for member in &self.members {
                if !required.contains(&member.reviewer_role)
                    || member.specializations != vec![member.reviewer_role]
                {
                    return Err(ReviewFleetError::IndependenceRequired(format!(
                        "reviewer role {:?} is not required by the frozen plan",
                        member.reviewer_role
                    )));
                }
                if member.execution_role != "reviewer" {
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
                    || member.route.definition.role != member.execution_role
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
        }
        if self.compile_seal.is_empty() || self.compile_seal != review_fleet_seal(self) {
            return Err(ReviewFleetError::FleetUnsealed(
                "the review fleet was altered after compilation".into(),
            ));
        }
        Ok(())
    }
}

fn review_fleet_seal(fleet: &ReviewFleet) -> String {
    let members = fleet
        .members
        .iter()
        .map(|member| {
            serde_json::json!({
                "reviewerRole": member.reviewer_role,
                "specializations": member.specializations,
                "executionRole": member.execution_role,
                "identityId": member.identity_id,
                "principalId": member.principal_id,
                "sessionId": member.session_id,
                "definitionRole": member.route.definition.role,
                "routeRevision": member.route.route_revision,
                "provider": member.route.route.provider,
                "model": member.route.route.model,
                "toolPack": member.route.route.tool_pack.as_str(),
                "verifiedAt": member.route.verified_at,
                "verificationSource": member.route.verification_source,
                "evidenceRef": member.route.evidence_ref,
            })
        })
        .collect::<Vec<_>>();
    let authors = serde_json::json!({
        "implementer": author_seal(&fleet.authors.implementer),
        "repairer": fleet.authors.repairer.as_ref().map(author_seal),
        "planner": author_seal(&fleet.authors.planner),
        "specManager": author_seal(&fleet.authors.spec_manager),
    });
    let value = serde_json::json!({
        "campaignId": fleet.campaign_id,
        "operationId": fleet.operation_id,
        "target": fleet.target,
        "lane": fleet.lane,
        "assurance": fleet.assurance,
        "plan": fleet.plan,
        "mode": fleet.mode.as_str(),
        "requiredFloor": fleet.required_floor,
        "policyRevision": fleet.policy_revision,
        "members": members,
        "authors": authors,
    });
    sha256_hex(crate::agent_handoff::canonical_json(&value).as_bytes())
}

fn author_seal(author: &ReviewAuthor) -> Value {
    serde_json::json!({
        "role": author.role,
        "identityId": author.identity_id,
        "principalId": author.principal_id,
        "sessionId": author.session_id,
        "state": author.state,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerRun {
    pub receipt: ReviewReceipt,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombinedReviewerRun {
    pub receipt: CombinedReviewReceipt,
    pub route: RouteEvidence,
}

/// Core-owned read-only port for the frozen review bundle. The runtime never
/// reads the repository, specification or WorkGraph itself and never invents a
/// bundle: if this port cannot return one, the reviewer fails closed before a
/// provider call.
pub trait ReviewBundleSource {
    fn load_review_bundle(
        &self,
        target: &ReviewTarget,
        handoff: &HandoffEnvelope,
    ) -> impl std::future::Future<Output = Result<ReviewBundle, ReviewFleetError>> + Send;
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
    output_contracts::contract("reviewer", "review")
        .expect("reviewer/review output contract is registered")
        .schema
        .clone()
}

pub fn review_receipt_schema_sha256() -> String {
    output_contracts::contract("reviewer", "review")
        .expect("reviewer/review output contract is registered")
        .schema_sha256
        .clone()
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

fn review_bundle_binding(
    envelope: &HandoffEnvelope,
) -> Result<(String, BTreeSet<(String, String)>), ReviewFleetError> {
    let bundle_sha256 = envelope
        .inputs
        .get("reviewBundleSha256")
        .and_then(Value::as_str)
        .filter(|value| is_sha256(value))
        .ok_or_else(|| ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_UNAVAILABLE",
            detail: "the handoff has no frozen review bundle digest".into(),
        })?;
    let executed = envelope
        .inputs
        .get("reviewExecutedEvidenceRefs")
        .and_then(Value::as_array)
        .ok_or_else(|| ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_UNAVAILABLE",
            detail: "the handoff has no executed review evidence list".into(),
        })?;
    if executed.is_empty() {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_UNAVAILABLE",
            detail: "the handoff has no executed review evidence".into(),
        });
    }
    let handoff_evidence = envelope
        .evidence_refs
        .iter()
        .map(|reference| (reference.r#ref.as_str(), reference.sha256.as_str()))
        .collect::<BTreeSet<_>>();
    let mut executed_refs = BTreeSet::new();
    for value in executed {
        let reference = value.get("ref").and_then(Value::as_str).ok_or_else(|| {
            ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_UNAVAILABLE",
                detail: "an executed review evidence reference has no ref".into(),
            }
        })?;
        let sha256 = value.get("sha256").and_then(Value::as_str).ok_or_else(|| {
            ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_UNAVAILABLE",
                detail: "an executed review evidence reference has no sha256".into(),
            }
        })?;
        if !is_sha256(sha256) || !handoff_evidence.contains(&(reference, sha256)) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_UNAVAILABLE",
                detail: "an executed review evidence reference is not in the handoff".into(),
            });
        }
        executed_refs.insert((reference.to_owned(), sha256.to_owned()));
    }
    Ok((bundle_sha256.to_owned(), executed_refs))
}

fn validate_receipt_evidence(
    receipt: &ReviewReceipt,
    envelope: &HandoffEnvelope,
) -> Result<(), ReviewFleetError> {
    let (bundle_sha256, executed_refs) = review_bundle_binding(envelope)?;
    if receipt.bundle_sha256 != bundle_sha256 {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_MISMATCH",
            detail: "the receipt bundle digest does not match the frozen handoff".into(),
        });
    }
    let handoff_evidence = envelope
        .evidence_refs
        .iter()
        .map(|reference| (reference.r#ref.as_str(), reference.sha256.as_str()))
        .collect::<BTreeSet<_>>();
    for reference in &receipt.evidence_refs {
        if !handoff_evidence.contains(&(reference.reference.as_str(), reference.sha256.as_str())) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                detail: format!(
                    "receipt evidence {} is not in the frozen handoff evidence ledger",
                    reference.reference
                ),
            });
        }
    }
    for finding in &receipt.findings {
        for reference in &finding.evidence_refs {
            if !handoff_evidence
                .contains(&(reference.reference.as_str(), reference.sha256.as_str()))
            {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                    detail: format!(
                        "finding evidence {} is not in the frozen handoff evidence ledger",
                        reference.reference
                    ),
                });
            }
        }
    }
    if receipt.result == ReviewResult::Pass
        && !receipt.evidence_refs.iter().any(|reference| {
            executed_refs.contains(&(reference.reference.clone(), reference.sha256.clone()))
        })
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
            detail: "a PASS review requires at least one executed evidence reference".into(),
        });
    }
    Ok(())
}

fn validate_bundle_against_handoff(
    bundle: &ReviewBundle,
    envelope: &HandoffEnvelope,
) -> Result<(), ReviewFleetError> {
    bundle.validate(&ReviewTarget::from_handoff(envelope)?)?;
    let (expected_sha256, executed_refs) = review_bundle_binding(envelope)?;
    if bundle.sha256() != expected_sha256 {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_MISMATCH",
            detail: "the review bundle does not match the frozen handoff digest".into(),
        });
    }
    let bundle_refs = bundle
        .evidence
        .iter()
        .map(|evidence| {
            (
                evidence.reference.as_str(),
                evidence.sha256.as_str(),
                evidence.executed,
            )
        })
        .collect::<BTreeSet<_>>();
    for reference in &envelope.evidence_refs {
        if !bundle_refs.iter().any(|(bundle_ref, sha256, _)| {
            *bundle_ref == reference.r#ref.as_str() && *sha256 == reference.sha256.as_str()
        }) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_MISMATCH",
                detail: "the review bundle omits handoff evidence".into(),
            });
        }
    }
    for (reference, sha256) in &executed_refs {
        if !bundle_refs
            .iter()
            .any(|(bundle_ref, bundle_sha, executed)| {
                *bundle_ref == reference.as_str() && *bundle_sha == sha256.as_str() && *executed
            })
        {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_BUNDLE_MISMATCH",
                detail: "the review bundle does not mark executed evidence".into(),
            });
        }
    }
    Ok(())
}

fn session_route_matches(
    session: &AgentSession,
    view: &AgentRoleConfigView,
    route: &ExecutableAgentRoute,
) -> bool {
    session.role_definition_revision == crate::agent_runtime::ROLE_DEFINITION_REVISION
        && session.route_revision == route.route_revision
        && session.tool_pack == route.route.tool_pack.as_str()
        && session.provider == route.route.provider
        && session.model == route.route.model
        && view.revision == route.route_revision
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
    if receipt.reviewer_mode != ReviewMode::Independent {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_MODE_MISMATCH",
            detail: "a review_receipt.v1 must declare reviewerMode INDEPENDENT".into(),
        });
    }
    let envelope = &handoff.envelope;
    if envelope.task != HandoffTask::Review || envelope.expected_schema != REVIEW_RECEIPT_SCHEMA {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the handoff is not a review receipt assignment".into(),
        });
    }
    if session.role != "reviewer" {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!(
                "session role {} is not the canonical reviewer",
                session.role
            ),
        });
    }
    if envelope.to_role != "reviewer" {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: format!("reviewer cannot review a {} handoff", envelope.to_role),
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
    if receipt.reviewer_role != handoff_role {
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
    validate_receipt_evidence(&receipt, envelope)?;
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
    let route = ExecutableAgentRoute::from_view(&view, &session.role)?;
    if !session_route_matches(session, &view, &route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the reviewer session does not use the verified effective route".into(),
        });
    }
    validate_review_handoff_scope(
        handoff,
        &session.role,
        &session.session_id,
        &route,
        &target,
        REVIEW_RECEIPT_SCHEMA,
    )?;
    if receipt.route != review_route_evidence(&route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the receipt route does not match the verified reviewer route".into(),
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
            &session.identity_id,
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

/// Validate a combined receipt against the exact frozen handoff and DB
/// session. Called by Core before it persists a VALID combined role verdict.
pub async fn validate_combined_receipt_for_handoff(
    database: &Database,
    handoff: &AgentHandoffRecord,
    session: &AgentSession,
    output_json: &str,
) -> Result<CombinedReviewReceipt, ReviewFleetError> {
    let receipt: CombinedReviewReceipt =
        output_contracts::decode_typed("reviewer", "combined-review", output_json.as_bytes())
            .map_err(|error| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: error.to_string(),
            })?;
    let envelope = &handoff.envelope;
    if receipt.schema != REVIEW_COMBINED_RECEIPT_SCHEMA {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_INVALID",
            detail: "the combined review receipt schema is not exact".into(),
        });
    }
    if envelope.task != HandoffTask::Review
        || envelope.expected_schema != REVIEW_COMBINED_RECEIPT_SCHEMA
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the handoff is not a combined review receipt assignment".into(),
        });
    }
    if session.role != "reviewer" || envelope.to_role != "reviewer" {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "combined review requires the canonical reviewer session".into(),
        });
    }
    if receipt.reviewer_session_id != session.session_id
        || envelope.to_session_id.as_deref() != Some(session.session_id.as_str())
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SESSION_MISMATCH",
            detail: "the combined receipt session does not match the assigned reviewer session"
                .into(),
        });
    }
    if receipt.reviewer_principal_id != session.principal_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PRINCIPAL_MISMATCH",
            detail: "the combined receipt principal does not match the assigned reviewer principal"
                .into(),
        });
    }
    if receipt.campaign_id != envelope.campaign_id || receipt.operation_id != envelope.operation_id
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the combined receipt campaign or operation does not match the handoff".into(),
        });
    }
    let target = ReviewTarget::from_handoff(envelope)?;
    if receipt.candidate_sha != target.candidate_sha
        || receipt.spec_revision != target.spec_revision
        || receipt.work_graph_revision != target.work_graph_revision
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the combined receipt target does not match the frozen handoff".into(),
        });
    }
    let declared = envelope
        .inputs
        .get("reviewSpecializations")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter_map(ReviewerRole::parse)
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    let actual = receipt
        .specializations
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if declared.is_empty() || receipt.specializations.len() != actual.len() || actual != declared {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_PLAN_INCOMPLETE",
            detail: "the combined receipt specializations do not match the frozen handoff".into(),
        });
    }
    if let Some(reviewer_role) = envelope.constraints.reviewer_role.as_deref()
        && let Some(role) = ReviewerRole::parse(reviewer_role)
        && !actual.contains(&role)
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the combined receipt omits the handoff reviewer specialization".into(),
        });
    }
    let (bundle_sha256, executed_refs) = review_bundle_binding(envelope)?;
    if receipt.bundle_sha256 != bundle_sha256 {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_MISMATCH",
            detail: "the combined receipt bundle digest does not match the frozen handoff".into(),
        });
    }
    let handoff_evidence = envelope
        .evidence_refs
        .iter()
        .map(|reference| (reference.r#ref.as_str(), reference.sha256.as_str()))
        .collect::<BTreeSet<_>>();
    for reference in &receipt.evidence_refs {
        if !handoff_evidence.contains(&(reference.reference.as_str(), reference.sha256.as_str())) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                detail: "combined receipt evidence is not in the frozen handoff".into(),
            });
        }
    }
    for finding in &receipt.findings {
        for reference in &finding.evidence_refs {
            if !handoff_evidence
                .contains(&(reference.reference.as_str(), reference.sha256.as_str()))
            {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                    detail: "combined finding evidence is not in the frozen handoff".into(),
                });
            }
        }
    }
    if receipt.result == ReviewResult::Pass
        && !receipt.evidence_refs.iter().any(|reference| {
            executed_refs.contains(&(reference.reference.clone(), reference.sha256.clone()))
        })
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
            detail: "a PASS combined receipt requires an executed evidence reference".into(),
        });
    }
    let view = database.agent_role_view(&session.role).await?;
    if !view.definition.is_reviewer
        || !view.definition.read_only
        || view.definition.writes_artifacts
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the combined reviewer session role is not a read-only reviewer".into(),
        });
    }
    let route = ExecutableAgentRoute::from_view(&view, &session.role)?;
    if !session_route_matches(session, &view, &route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the combined reviewer session does not use the verified effective route"
                .into(),
        });
    }
    if receipt.route != review_route_evidence(&route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the combined receipt route does not match the verified reviewer route".into(),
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
            &session.identity_id,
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
        let expected_staff = if frozen.mode == ReviewMode::Combined {
            1
        } else {
            frozen.plan.required_count()
        };
        if staffing.reviewers.len() != expected_staff {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "expected exactly {expected_staff} reviewer session(s) for {} mode, received {}",
                frozen.mode.as_str(),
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
        let member_specs: Vec<(ReviewerRole, Vec<ReviewerRole>, &String)> =
            if frozen.mode == ReviewMode::Combined {
                let (key, session_id) = staffing.reviewers.iter().next().ok_or_else(|| {
                    ReviewFleetError::IndependenceRequired(
                        "COMBINED review requires one reviewer session".into(),
                    )
                })?;
                let _ = key;
                vec![(
                    frozen.plan.required[0],
                    frozen.plan.required.clone(),
                    session_id,
                )]
            } else {
                frozen
                    .plan
                    .required
                    .iter()
                    .map(|role| {
                        staffing
                            .reviewers
                            .get(role)
                            .map(|session_id| (*role, vec![*role], session_id))
                            .ok_or_else(|| {
                                ReviewFleetError::IndependenceRequired(format!(
                                    "required reviewer role {role:?} has no session"
                                ))
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            };
        for (role, specializations, session_id) in member_specs {
            let execution_role = "reviewer";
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
            let view =
                apply_reviewer_specialization_override(&self.database, &view, role, frozen.mode)
                    .await?;
            let route = executable_reviewer_route(&view, execution_role)?;
            if !session_route_matches(&session, &view, &route) {
                return Err(ReviewFleetError::IndependenceRequired(format!(
                    "reviewer role {role:?} session does not use the verified effective route"
                )));
            }
            members.push(ReviewFleetMember {
                reviewer_role: role,
                specializations,
                execution_role: execution_role.into(),
                identity_id: session.identity_id,
                principal_id: session.principal_id,
                session_id: session.session_id,
                route,
            });
        }
        let mut fleet = ReviewFleet {
            campaign_id: campaign_id.into(),
            operation_id: operation_id.into(),
            target: target.clone(),
            lane: frozen.lane,
            assurance: frozen.assurance,
            plan: frozen.plan.clone(),
            mode: frozen.mode,
            required_floor: frozen.required_floor(),
            policy_revision: frozen.policy_revision,
            members,
            authors,
            compile_seal: String::new(),
        };
        fleet.compile_seal = review_fleet_seal(&fleet);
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
            || matches!(session.state.as_str(), "FAILED" | "CANCELLED" | "EXPIRED")
        {
            return Err(ReviewFleetError::IndependenceRequired(format!(
                "the {role} author session is not a usable frozen {role} identity"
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
            state: session.state,
        })
    }

    async fn validate_review_member_route(
        &self,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
    ) -> Result<(), ReviewFleetError> {
        let view = self
            .database
            .agent_role_view(&member.execution_role)
            .await?;
        let view = apply_reviewer_specialization_override(
            &self.database,
            &view,
            member.reviewer_role,
            fleet.mode,
        )
        .await?;
        let route = ExecutableAgentRoute::from_view(&view, &member.execution_role)?;
        if route != member.route {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_FLEET_ROUTE_MISMATCH",
                detail: "the fleet member route is not the verified effective route".into(),
            });
        }
        let session = self.database.agent_session(&member.session_id).await?;
        if !session_route_matches(&session, &view, &route) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_FLEET_ROUTE_MISMATCH",
                detail: "the reviewer session does not use the verified effective route".into(),
            });
        }
        Ok(())
    }

    pub async fn run_reviewer<
        P: crate::agent_runtime::provider::AgentProvider,
        S: ReviewBundleSource,
    >(
        &self,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        context: &AgentCallContext,
        provider: &P,
        bundle_source: &S,
    ) -> Result<ReviewerRun, ReviewFleetError> {
        fleet.validate()?;
        if fleet.mode != ReviewMode::Independent {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_MISMATCH",
                detail:
                    "run_reviewer executes INDEPENDENT mode; use run_combined_reviewer for COMBINED"
                        .into(),
            });
        }
        if fleet.member(member.reviewer_role) != Some(member) {
            return Err(ReviewFleetError::IndependenceRequired(
                "the reviewer member is not the compiled fleet member".into(),
            ));
        }
        ensure_reviewer_independence(&self.database, fleet, member).await?;
        self.validate_review_member_route(fleet, member).await?;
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
        let bundle = bundle_source
            .load_review_bundle(&fleet.target, &handoff.envelope)
            .await?;
        validate_bundle_against_handoff(&bundle, &handoff.envelope)?;
        let specialization = ReviewerSpecialization::from(member.reviewer_role);
        let contract = output_contracts::contract("reviewer", "review").ok_or_else(|| {
            ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "the reviewer/review output contract is not registered".into(),
            }
        })?;
        let context_json = serde_json::json!({
            "campaignId": fleet.campaign_id,
            "operationId": fleet.operation_id,
            "scopeNote": "constraints.allowedPaths is the authoritative frozen candidate scope; it may include a Core-frozen dependency vendor path generated by brokered acquisition. If reviewBundle.spec.workUnitScope is present, this candidate belongs to that exact WorkUnit: only requirements assigned to it are acceptance criteria, and requirements assigned to other WorkGraph units are deferred and out of scope for this candidate.",
            "reviewTarget": fleet.target,
            "reviewMode": fleet.mode.as_str(),
            "specializations": member.specializations,
            "reviewerRole": member.reviewer_role.as_str(),
            "reviewerSessionId": member.session_id,
            "reviewerPrincipalId": member.principal_id,
            "route": review_route_evidence(&member.route),
            "schemaId": contract.schema_id,
            "schemaSha256": contract.schema_sha256,
            "bundleSha256": bundle.sha256(),
            "handoffInputs": handoff.envelope.inputs,
            "constraints": handoff.envelope.constraints,
            "reviewBundle": bundle,
            "reviewPlan": fleet.plan,
        })
        .to_string();
        let (prompt_bundle, metadata) = self
            .prepare_bundle(
                &member.route,
                context,
                "review",
                BundleOptions {
                    reviewer_specialization: Some(specialization.as_str().to_owned()),
                    context_json,
                    ..BundleOptions::default()
                },
                Some(fleet.mode),
                Some(specialization),
            )
            .await?;
        let max_output_tokens = review_max_output_tokens(member, &handoff)?;
        let mut repair_instruction: Option<String> = None;
        let mut attempt = 0usize;
        const MAX_REPAIRS: usize = 2;
        loop {
            let response = self
                .call_provider(
                    &member.route,
                    context,
                    provider,
                    &prompt_bundle,
                    &metadata,
                    max_output_tokens,
                    repair_instruction.as_deref(),
                )
                .await?;
            let receipt = match output_contracts::decode_typed::<ReviewReceipt>(
                "reviewer",
                "review",
                response.content.as_bytes(),
            ) {
                Ok(receipt) => receipt,
                Err(error) => {
                    self.record_usage(
                        &member.route,
                        context,
                        "review",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    if attempt >= MAX_REPAIRS {
                        return Err(ReviewFleetError::Runtime(
                            AgentRuntimeError::OutputInvalid {
                                schema: REVIEW_RECEIPT_SCHEMA.into(),
                                detail: error.to_string(),
                            },
                        ));
                    }
                    repair_instruction = Some(review_repair_instruction(
                        &error.to_string(),
                        REVIEW_RECEIPT_SCHEMA,
                    ));
                    attempt += 1;
                    continue;
                }
            };
            if let Err(error) = validate_receipt_against_fleet(&receipt, fleet, member, &handoff) {
                self.record_usage(
                    &member.route,
                    context,
                    "review",
                    "OUTPUT_REJECTED",
                    &response,
                    &metadata,
                )
                .await?;
                if attempt >= MAX_REPAIRS {
                    return Err(error);
                }
                repair_instruction = Some(review_repair_instruction(
                    &error.to_string(),
                    REVIEW_RECEIPT_SCHEMA,
                ));
                attempt += 1;
                continue;
            }
            self.record_usage(
                &member.route,
                context,
                "review",
                "COMPLETED",
                &response,
                &metadata,
            )
            .await?;
            return Ok(ReviewerRun {
                receipt,
                route: member.route.evidence(),
            });
        }
    }

    pub async fn run_combined_reviewer<
        P: crate::agent_runtime::provider::AgentProvider,
        S: ReviewBundleSource,
    >(
        &self,
        fleet: &ReviewFleet,
        context: &AgentCallContext,
        provider: &P,
        bundle_source: &S,
    ) -> Result<CombinedReviewerRun, ReviewFleetError> {
        fleet.validate()?;
        if fleet.mode != ReviewMode::Combined {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_MISMATCH",
                detail: "run_combined_reviewer requires COMBINED mode".into(),
            });
        }
        let member = fleet
            .members
            .first()
            .ok_or_else(|| ReviewFleetError::FleetInvalid("combined fleet has no member".into()))?;
        ensure_reviewer_independence(&self.database, fleet, member).await?;
        self.validate_review_member_route(fleet, member).await?;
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
        self.require_assigned_handoff(&handoff, context, "reviewer", HandoffTask::Review)?;
        let bundle = bundle_source
            .load_review_bundle(&fleet.target, &handoff.envelope)
            .await?;
        validate_bundle_against_handoff(&bundle, &handoff.envelope)?;
        let specialization_list = member
            .specializations
            .iter()
            .map(|role| ReviewerSpecialization::from(*role).as_str())
            .collect::<Vec<_>>()
            .join(",");
        let contract =
            output_contracts::contract("reviewer", "combined-review").ok_or_else(|| {
                ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_INVALID",
                    detail: "the reviewer/combined-review output contract is not registered".into(),
                }
            })?;
        let context_json = serde_json::json!({
            "campaignId": fleet.campaign_id,
            "operationId": fleet.operation_id,
            "scopeNote": "constraints.allowedPaths is the authoritative frozen candidate scope; it may include a Core-frozen dependency vendor path generated by brokered acquisition. If reviewBundle.spec.workUnitScope is present, this candidate belongs to that exact WorkUnit: only requirements assigned to it are acceptance criteria, and requirements assigned to other WorkGraph units are deferred and out of scope for this candidate.",
            "reviewTarget": fleet.target,
            "reviewMode": fleet.mode.as_str(),
            "specializations": member.specializations,
            "reviewerSessionId": member.session_id,
            "reviewerPrincipalId": member.principal_id,
            "route": review_route_evidence(&member.route),
            "schemaId": contract.schema_id,
            "schemaSha256": contract.schema_sha256,
            "bundleSha256": bundle.sha256(),
            "handoffInputs": handoff.envelope.inputs,
            "constraints": handoff.envelope.constraints,
            "reviewBundle": bundle,
            "reviewPlan": fleet.plan,
        })
        .to_string();
        let (prompt_bundle, metadata) = self
            .prepare_bundle(
                &member.route,
                context,
                "combined-review",
                BundleOptions {
                    reviewer_specialization: Some(specialization_list),
                    context_json,
                    ..BundleOptions::default()
                },
                Some(fleet.mode),
                None,
            )
            .await?;
        let max_output_tokens = review_max_output_tokens(member, &handoff)?;
        let mut repair_instruction: Option<String> = None;
        let mut attempt = 0usize;
        const MAX_REPAIRS: usize = 2;
        loop {
            let response = self
                .call_provider(
                    &member.route,
                    context,
                    provider,
                    &prompt_bundle,
                    &metadata,
                    max_output_tokens,
                    repair_instruction.as_deref(),
                )
                .await?;
            let receipt = match output_contracts::decode_typed::<CombinedReviewReceipt>(
                "reviewer",
                "combined-review",
                response.content.as_bytes(),
            ) {
                Ok(receipt) => receipt,
                Err(error) => {
                    self.record_usage(
                        &member.route,
                        context,
                        "combined-review",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    if attempt >= MAX_REPAIRS {
                        return Err(ReviewFleetError::Runtime(
                            AgentRuntimeError::OutputInvalid {
                                schema: REVIEW_COMBINED_RECEIPT_SCHEMA.into(),
                                detail: error.to_string(),
                            },
                        ));
                    }
                    repair_instruction = Some(review_repair_instruction(
                        &error.to_string(),
                        REVIEW_COMBINED_RECEIPT_SCHEMA,
                    ));
                    attempt += 1;
                    continue;
                }
            };
            if let Err(error) =
                validate_combined_receipt_against_fleet(&receipt, fleet, member, &handoff)
            {
                self.record_usage(
                    &member.route,
                    context,
                    "combined-review",
                    "OUTPUT_REJECTED",
                    &response,
                    &metadata,
                )
                .await?;
                if attempt >= MAX_REPAIRS {
                    return Err(error);
                }
                repair_instruction = Some(review_repair_instruction(
                    &error.to_string(),
                    REVIEW_COMBINED_RECEIPT_SCHEMA,
                ));
                attempt += 1;
                continue;
            }
            self.record_usage(
                &member.route,
                context,
                "combined-review",
                "COMPLETED",
                &response,
                &metadata,
            )
            .await?;
            return Ok(CombinedReviewerRun {
                receipt,
                route: member.route.evidence(),
            });
        }
    }

    pub async fn record_review_receipt(
        &self,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        handoff_id: &str,
        receipt: &ReviewReceipt,
    ) -> Result<RoleVerdict, ReviewFleetError> {
        fleet.validate()?;
        if fleet.mode != ReviewMode::Independent {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_MISMATCH",
                detail: "record_review_receipt requires INDEPENDENT mode".into(),
            });
        }
        if fleet.member(member.reviewer_role) != Some(member) {
            return Err(ReviewFleetError::IndependenceRequired(
                "the reviewer member is not the compiled fleet member".into(),
            ));
        }
        let handoff = self.database.agent_handoff(handoff_id).await?;
        validate_handoff_for_fleet(&handoff, fleet, member)?;
        validate_receipt_against_fleet(receipt, fleet, member, &handoff)?;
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

    pub async fn record_combined_review_receipt(
        &self,
        fleet: &ReviewFleet,
        handoff_id: &str,
        receipt: &CombinedReviewReceipt,
    ) -> Result<RoleVerdict, ReviewFleetError> {
        fleet.validate()?;
        if fleet.mode != ReviewMode::Combined {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_MISMATCH",
                detail: "record_combined_review_receipt requires COMBINED mode".into(),
            });
        }
        let member = fleet
            .members
            .first()
            .ok_or_else(|| ReviewFleetError::FleetInvalid("combined fleet has no member".into()))?;
        let handoff = self.database.agent_handoff(handoff_id).await?;
        validate_handoff_for_fleet(&handoff, fleet, member)?;
        validate_combined_receipt_against_fleet(receipt, fleet, member, &handoff)?;
        let output_json =
            serde_json::to_string(receipt).map_err(|error| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: error.to_string(),
            })?;
        Ok(self
            .database
            .record_role_verdict(
                handoff_id,
                "reviewer",
                &member.session_id,
                REVIEW_COMBINED_RECEIPT_SCHEMA,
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
        .agent_review_active_lease(
            &fleet.campaign_id,
            &member.session_id,
            &member.identity_id,
            &member.principal_id,
        )
        .await?
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_LEASE_CONFLICT",
            detail,
        });
    }
    Ok(())
}

/// Apply an optional per-specialization provider/model override to the single
/// reviewer route. COMBINED mode always uses the base reviewer route and one
/// model. INDEPENDENT mode applies the override for that member's
/// specialization while inheriting limits, thinking, fallback and tool pack.
async fn apply_reviewer_specialization_override(
    database: &Database,
    base_view: &AgentRoleConfigView,
    reviewer_role: ReviewerRole,
    mode: ReviewMode,
) -> Result<AgentRoleConfigView, ReviewFleetError> {
    if mode != ReviewMode::Independent {
        return Ok(base_view.clone());
    }
    let specialization = ReviewerSpecialization::from(reviewer_role);
    let overrides = database.agent_reviewer_route_overrides().await?;
    let Some(override_route) = overrides.get(&specialization) else {
        return Ok(base_view.clone());
    };
    let mut view = base_view.clone();
    view.effective_route =
        resolve_reviewer_specialization_route(&base_view.effective_route, Some(override_route));
    let capabilities = database.agent_model_capabilities().await?;
    view.capabilities = capabilities.into_iter().find(|capability| {
        capability.provider == view.effective_route.provider
            && capability.model == view.effective_route.model
    });
    Ok(view)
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
    let expected_schema = if fleet.mode == ReviewMode::Combined {
        REVIEW_COMBINED_RECEIPT_SCHEMA
    } else {
        REVIEW_RECEIPT_SCHEMA
    };
    validate_review_handoff_scope(
        handoff,
        &member.execution_role,
        &member.session_id,
        &member.route,
        &fleet.target,
        expected_schema,
    )?;
    if fleet.mode == ReviewMode::Combined {
        let declared = handoff
            .envelope
            .inputs
            .get("reviewSpecializations")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .filter_map(ReviewerRole::parse)
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        let expected = member
            .specializations
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        if declared != expected || member.specializations.len() != fleet.plan.required_count() {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_PLAN_INCOMPLETE",
                detail: "the combined handoff does not declare every required specialization"
                    .into(),
            });
        }
    }
    Ok(())
}

fn validate_review_handoff_scope(
    handoff: &AgentHandoffRecord,
    execution_role: &str,
    session_id: &str,
    route: &ExecutableAgentRoute,
    target: &ReviewTarget,
    expected_schema: &str,
) -> Result<(), ReviewFleetError> {
    let envelope = &handoff.envelope;
    if envelope.task != HandoffTask::Review
        || envelope.to_role != execution_role
        || envelope.to_session_id.as_deref() != Some(session_id)
        || envelope.expected_schema != expected_schema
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
    if execution_role != "reviewer" {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the handoff target is not the canonical reviewer".into(),
        });
    }
    let reviewer_role = envelope
        .constraints
        .reviewer_role
        .as_deref()
        .and_then(ReviewerRole::parse)
        .ok_or_else(|| ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the handoff has no exact reviewer specialization".into(),
        })?;
    if envelope.constraints.reviewer_role.as_deref() != Some(reviewer_role.as_str()) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROLE_MISMATCH",
            detail: "the handoff reviewer role does not match the reviewer session".into(),
        });
    }
    if envelope.constraints.candidate_sha.as_deref() != Some(target.candidate_sha.as_str()) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the handoff candidate does not match the frozen review target".into(),
        });
    }
    if envelope.constraints.spec_revision != Some(target.spec_revision) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SPEC_MISMATCH",
            detail: "the handoff specification revision does not match the frozen target".into(),
        });
    }
    if envelope.constraints.work_graph_revision != Some(target.work_graph_revision) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_PLAN_MISMATCH",
            detail: "the handoff WorkGraph revision does not match the frozen target".into(),
        });
    }
    let expected_pack =
        tool_pack_revision(execution_role, route.route.tool_pack, route.route_revision);
    if envelope.constraints.tool_pack_revision != expected_pack
        || !envelope.constraints.read_only
        || !route.definition.read_only
        || envelope.lease_id.is_some()
        || envelope.lease_generation.is_some()
        || envelope.constraints.max_output_bytes == 0
        || envelope.constraints.max_output_bytes > route.route.max_output_tokens.saturating_mul(4)
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_HANDOFF_SCOPE_INVALID",
            detail: "the review handoff tool pack, read-only or output bound is invalid".into(),
        });
    }
    Ok(())
}

fn review_repair_instruction(error: &str, schema: &str) -> String {
    format!(
        "Core rejected the previous output for {schema}: {error}. Return exactly one JSON object matching {schema} with no prose wrapper or Markdown fence. A PASS receipt must contain zero OPEN findings (omit observations or mark them RESOLVED/REFUTED); use CHANGES_REQUESTED with at least one OPEN finding when changes are required. Echo the exact frozen schema, campaignId, operationId, reviewerSessionId, reviewerPrincipalId, candidateSha, specRevision, workGraphRevision, route, reviewBundleSha256 as bundleSha256, schemaSha256, evidence and evidenceRefs fields from the request context. Cite only evidence references present in the frozen handoff evidence list. constraints.allowedPaths is the authoritative frozen candidate scope, including any Core-frozen dependency vendor path generated by brokered acquisition; do not report a path listed there as out of scope."
    )
}

fn review_max_output_tokens(
    member: &ReviewFleetMember,
    handoff: &AgentHandoffRecord,
) -> Result<u32, ReviewFleetError> {
    let by_bytes = handoff.envelope.constraints.max_output_bytes / 4;
    let tokens = member.route.route.max_output_tokens.min(by_bytes);
    if tokens == 0 {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_HANDOFF_SCOPE_INVALID",
            detail: "the review handoff output bound is too small".into(),
        });
    }
    Ok(tokens)
}

fn validate_combined_receipt_against_fleet(
    receipt: &CombinedReviewReceipt,
    fleet: &ReviewFleet,
    member: &ReviewFleetMember,
    handoff: &AgentHandoffRecord,
) -> Result<(), ReviewFleetError> {
    if fleet.mode != ReviewMode::Combined
        || receipt.reviewer_mode != output_contracts::ReviewMode::Combined
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEWER_INDEPENDENCE_REQUIRED",
            detail: "a combined receipt cannot satisfy a fleet that requires independent review"
                .into(),
        });
    }
    if receipt.campaign_id != fleet.campaign_id || receipt.operation_id != fleet.operation_id {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_ASSIGNED",
            detail: "the combined receipt belongs to another campaign or operation".into(),
        });
    }
    if receipt.reviewer_session_id != member.session_id
        || receipt.reviewer_principal_id != member.principal_id
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_SESSION_MISMATCH",
            detail: "the combined receipt identity does not match the frozen reviewer session"
                .into(),
        });
    }
    if receipt.candidate_sha != fleet.target.candidate_sha
        || receipt.spec_revision != fleet.target.spec_revision
        || receipt.work_graph_revision != fleet.target.work_graph_revision
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_CANDIDATE_MISMATCH",
            detail: "the combined receipt target does not match the frozen target".into(),
        });
    }
    if receipt.route != review_route_evidence(&member.route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the combined receipt route does not match the frozen reviewer route".into(),
        });
    }
    let expected_specializations = fleet.plan.required.iter().copied().collect::<BTreeSet<_>>();
    let actual = receipt
        .specializations
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    if receipt.specializations.len() != actual.len()
        || actual != expected_specializations
        || receipt.specializations.len() != fleet.plan.required_count()
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_PLAN_INCOMPLETE",
            detail: "the combined receipt omits or duplicates a required specialization".into(),
        });
    }
    let (bundle_sha256, executed_refs) = review_bundle_binding(&handoff.envelope)?;
    if receipt.bundle_sha256 != bundle_sha256 {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_BUNDLE_MISMATCH",
            detail: "the combined receipt bundle digest does not match the frozen handoff".into(),
        });
    }
    let handoff_evidence = handoff
        .envelope
        .evidence_refs
        .iter()
        .map(|reference| (reference.r#ref.as_str(), reference.sha256.as_str()))
        .collect::<BTreeSet<_>>();
    for reference in &receipt.evidence_refs {
        if !handoff_evidence.contains(&(reference.reference.as_str(), reference.sha256.as_str())) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                detail: "combined receipt evidence is not in the frozen handoff".into(),
            });
        }
    }
    for finding in &receipt.findings {
        for reference in &finding.evidence_refs {
            if !handoff_evidence
                .contains(&(reference.reference.as_str(), reference.sha256.as_str()))
            {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
                    detail: "combined finding evidence is not in the frozen handoff".into(),
                });
            }
        }
    }
    if receipt.result == ReviewResult::Pass
        && !receipt.evidence_refs.iter().any(|reference| {
            executed_refs.contains(&(reference.reference.clone(), reference.sha256.clone()))
        })
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_EVIDENCE_MISMATCH",
            detail: "a PASS combined receipt requires an executed evidence reference".into(),
        });
    }
    for author in fleet.authors.all() {
        if receipt.reviewer_session_id == author.session_id
            || receipt.reviewer_principal_id == author.principal_id
        {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_SELF_REVIEW_FORBIDDEN",
                detail: format!(
                    "the combined reviewer shares identity with the {} author",
                    author.role
                ),
            });
        }
    }
    Ok(())
}

fn validate_receipt_against_fleet(
    receipt: &ReviewReceipt,
    fleet: &ReviewFleet,
    member: &ReviewFleetMember,
    handoff: &AgentHandoffRecord,
) -> Result<(), ReviewFleetError> {
    receipt.validate()?;
    if receipt.reviewer_mode != ReviewMode::Independent {
        return Err(ReviewFleetError::IndependenceRequired(
            "an independent review requires reviewerMode INDEPENDENT".into(),
        ));
    }
    if receipt.route != review_route_evidence(&member.route) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_ROUTE_MISMATCH",
            detail: "the receipt route does not match the frozen fleet member route".into(),
        });
    }
    validate_receipt_evidence(receipt, &handoff.envelope)?;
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
    bundle: &ReviewBundle,
    ttl: Duration,
) -> Result<HandoffEnvelope, ReviewFleetError> {
    let mode = if member.specializations.len() > 1 {
        ReviewMode::Combined
    } else {
        ReviewMode::Independent
    };
    review_handoff_for_mode(
        handoff_id,
        correlation_id,
        idempotency_key,
        lead,
        member,
        target,
        risk,
        assurance,
        allowed_paths,
        forbidden_paths,
        max_output_bytes,
        bundle,
        ttl,
        mode,
        None,
    )
}

/// Mode-explicit review handoff builder. COMBINED mode with a single required
/// specialization still needs the combined handoff schema, which cannot be
/// inferred from the specialization count alone.
#[allow(clippy::too_many_arguments)]
pub fn review_handoff_for_mode(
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
    bundle: &ReviewBundle,
    ttl: Duration,
    mode: ReviewMode,
    work_unit_id: Option<&str>,
) -> Result<HandoffEnvelope, ReviewFleetError> {
    target.validate()?;
    bundle.validate(target)?;
    if lead.role != "lead" {
        return Err(ReviewFleetError::FleetInvalid(
            "only the Lead may emit a review handoff".into(),
        ));
    }
    if max_output_bytes == 0
        || max_output_bytes > member.route.route.max_output_tokens.saturating_mul(4)
    {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_HANDOFF_SCOPE_INVALID",
            detail: "the review handoff output bound exceeds the effective route".into(),
        });
    }
    for path in allowed_paths.iter().chain(forbidden_paths.iter()) {
        if !crate::lead::is_safe_relative_path(path) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_HANDOFF_SCOPE_INVALID",
                detail: "a review handoff path is not a safe relative path".into(),
            });
        }
    }
    for allowed in &allowed_paths {
        if forbidden_paths.iter().any(|forbidden| {
            allowed == forbidden
                || allowed.starts_with(&format!("{forbidden}/"))
                || forbidden.starts_with(&format!("{allowed}/"))
        }) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_HANDOFF_SCOPE_INVALID",
                detail: "an allowed review path is also forbidden".into(),
            });
        }
    }
    let combined = mode == ReviewMode::Combined;
    if combined && member.specializations.is_empty() {
        return Err(ReviewFleetError::IndependenceRequired(
            "COMBINED review requires at least one specialization".into(),
        ));
    }
    let expected_schema = if combined {
        REVIEW_COMBINED_RECEIPT_SCHEMA
    } else {
        REVIEW_RECEIPT_SCHEMA
    };
    let executed_evidence_refs = bundle.executed_evidence_refs();
    let evidence_refs = bundle
        .evidence
        .iter()
        .map(|evidence| EvidenceRef {
            r#ref: evidence.reference.clone(),
            sha256: evidence.sha256.clone(),
        })
        .collect::<Vec<_>>();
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
        expected_schema: expected_schema.into(),
        inputs: {
            let mut inputs = serde_json::json!({
                "reviewerRole": member.reviewer_role.as_str(),
                "reviewSpecializations": member.specializations.iter().map(|role| role.as_str()).collect::<Vec<_>>(),
                "candidateSha": target.candidate_sha.clone(),
                "specRevision": target.spec_revision,
                "workGraphRevision": target.work_graph_revision,
                "reviewBundleSha256": bundle.sha256(),
                "reviewExecutedEvidenceRefs": executed_evidence_refs,
            });
            if let Some(unit_id) = work_unit_id {
                inputs["workUnitId"] = serde_json::json!(unit_id);
            }
            inputs
        },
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
            work_unit_id: work_unit_id.map(str::to_owned),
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

/// Gate-side aggregation of independent and combined reviewer receipts.
///
/// `COMBINED` records `independent=false` and is rejected whenever Core's
/// deterministic floor requires `INDEPENDENT`. Independent mode requires one
/// receipt per required specialization with a distinct session and principal.
/// The persisted Quality Gate first selects at most one current verdict per
/// specialization (active session, then newest verdict) before calling this
/// strict aggregator, so historical duplicate specialization rows cannot mix
/// into a single Gate decision.
pub fn validate_review_gate_receipts(
    floor: &crate::execution_profile::ReviewPolicy,
    required: &ReviewerPlan,
    receipts: &[ReviewReceipt],
    combined: Option<&CombinedReviewReceipt>,
    implementer_principal: &str,
) -> Result<(ReviewMode, bool), ReviewFleetError> {
    required
        .validate()
        .map_err(ReviewFleetError::FleetInvalid)?;
    floor
        .validate()
        .map_err(|error| ReviewFleetError::FleetInvalid(error.to_string()))?;
    let floor_roles = floor
        .required_specializations
        .iter()
        .map(|specialization| ReviewerRole::from(*specialization))
        .collect::<BTreeSet<_>>();
    let plan_roles = required.required.iter().copied().collect::<BTreeSet<_>>();
    let requires_independent = floor.minimum_mode == ReviewMode::Independent;
    if let Some(combined) = combined {
        if requires_independent {
            return Err(ReviewFleetError::IndependenceRequired(
                "Core's deterministic review floor requires INDEPENDENT receipts; COMBINED is insufficient"
                    .into(),
            ));
        }
        if !receipts.is_empty() {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "a review cannot mix one combined receipt with independent receipts".into(),
            });
        }
        // Shape/domain validation stays first: a malformed mode or duplicate
        // specialization is a REVIEW_RECEIPT_INVALID receipt before Gate policy
        // compares it with the frozen plan. The policy branches below keep
        // REVIEW_MODE_INSUFFICIENT / REVIEW_PLAN_INCOMPLETE for well-formed
        // receipts or plans that omit a mandatory floor specialization.
        let combined_raw =
            serde_json::to_vec(combined).map_err(|_| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "the combined review receipt is not encodable".into(),
            })?;
        output_contracts::decode_output("reviewer", "combined-review", &combined_raw).map_err(
            |error| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: error.to_string(),
            },
        )?;
        if !floor_roles.is_subset(&plan_roles) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_PLAN_INCOMPLETE",
                detail: "the frozen reviewer plan omits a mandatory floor specialization".into(),
            });
        }
        if combined.reviewer_mode != output_contracts::ReviewMode::Combined {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_INSUFFICIENT",
                detail: "the combined receipt does not declare COMBINED mode".into(),
            });
        }
        let expected = required.required.iter().copied().collect::<BTreeSet<_>>();
        let actual = combined
            .specializations
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        if combined.specializations.len() != actual.len() || actual != expected {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_PLAN_INCOMPLETE",
                detail: "the combined receipt does not cover the exact required specializations"
                    .into(),
            });
        }
        if combined.reviewer_principal_id == implementer_principal {
            return Err(ReviewFleetError::IndependenceRequired(
                "the implementer cannot be the combined reviewer".into(),
            ));
        }
        return Ok((ReviewMode::Combined, false));
    }
    if !floor_roles.is_subset(&plan_roles) {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_PLAN_INCOMPLETE",
            detail: "the frozen reviewer plan omits a mandatory floor specialization".into(),
        });
    }
    if receipts.is_empty() {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_RECEIPT_NOT_PERSISTED",
            detail: "no reviewer receipt was provided to the Gate".into(),
        });
    }
    let mut roles = BTreeSet::new();
    let mut sessions = BTreeSet::new();
    let mut principals = BTreeSet::new();
    let mut receipt_ids = BTreeSet::new();
    for receipt in receipts {
        receipt.validate()?;
        if receipt.reviewer_mode != ReviewMode::Independent {
            return Err(ReviewFleetError::IndependenceRequired(
                "every independent reviewer receipt must declare reviewerMode INDEPENDENT".into(),
            ));
        }
        if !receipt_ids.insert(receipt.receipt_id.as_str()) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "duplicate review receipt id".into(),
            });
        }
        if !required.required.contains(&receipt.reviewer_role) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "a receipt specialization is not required by the frozen plan".into(),
            });
        }
        if !roles.insert(receipt.reviewer_role) {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: "duplicate reviewer specialization receipts".into(),
            });
        }
        if !sessions.insert(receipt.reviewer_session_id.clone())
            || !principals.insert(receipt.reviewer_principal_id.clone())
        {
            return Err(ReviewFleetError::IndependenceRequired(
                "independent reviewer receipts must use distinct sessions and principals".into(),
            ));
        }
        if receipt.reviewer_principal_id == implementer_principal {
            return Err(ReviewFleetError::IndependenceRequired(
                "the implementer cannot be a reviewer".into(),
            ));
        }
    }
    let expected = required.required.iter().copied().collect::<BTreeSet<_>>();
    if roles != expected {
        return Err(ReviewFleetError::ReceiptRejected {
            code: "REVIEW_PLAN_INCOMPLETE",
            detail: "independent review receipts do not cover every required specialization".into(),
        });
    }
    let independent = receipts.len() >= required.required_count();
    if requires_independent && !independent {
        return Err(ReviewFleetError::IndependenceRequired(
            "Core's deterministic review floor requires independent receipts".into(),
        ));
    }
    Ok((ReviewMode::Independent, independent))
}

/// Aggregate only durable VALID `role_verdicts` receipts for the exact six
/// handoffs. Missing, duplicate, unrequired, blocking or untested roles keep
/// `ready_for_gate` false. This result is an input to the deterministic Gate,
/// never an acceptance decision.
impl AgentRuntime {
    pub async fn aggregate_persisted_review_receipts(
        &self,
        fleet: &ReviewFleet,
        handoffs: &BTreeMap<ReviewerRole, String>,
    ) -> Result<ReviewFleetAggregate, ReviewFleetError> {
        fleet.validate()?;
        if handoffs.len() != fleet.plan.required_count() {
            return Err(ReviewFleetError::FleetInvalid(
                "the review fleet handoff map does not cover every required role".into(),
            ));
        }
        let mut receipts = Vec::new();
        let mut receipt_ids = BTreeSet::new();
        for role in &fleet.plan.required {
            let handoff_id =
                handoffs
                    .get(role)
                    .ok_or_else(|| ReviewFleetError::ReceiptRejected {
                        code: "REVIEW_RECEIPT_NOT_PERSISTED",
                        detail: format!("required reviewer role {role:?} has no handoff"),
                    })?;
            let member = fleet.member(*role).ok_or_else(|| {
                ReviewFleetError::IndependenceRequired(format!(
                    "required reviewer role {role:?} has no fleet member"
                ))
            })?;
            let handoff = self.database.agent_handoff(handoff_id).await?;
            validate_handoff_for_fleet(&handoff, fleet, member)?;
            let (verdict, output_json) =
                match self.database.role_verdict_with_output(handoff_id).await {
                    Ok(verdict) => verdict,
                    Err(crate::db::Error::NotFound) => continue,
                    Err(other) => return Err(ReviewFleetError::Database(other)),
                };
            if verdict.validation != "VALID"
                || verdict.role != member.execution_role
                || verdict.session_id != member.session_id
                || verdict.schema != REVIEW_RECEIPT_SCHEMA
            {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_NOT_PERSISTED",
                    detail: format!(
                        "reviewer role {role:?} verdict is not a matching VALID receipt"
                    ),
                });
            }
            let receipt = decode_review_receipt(output_json.as_bytes())?;
            if !receipt_ids.insert(receipt.receipt_id.clone()) {
                return Err(ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_RECEIPT_DUPLICATE",
                    detail: format!("review receipt {} is repeated", receipt.receipt_id),
                });
            }
            validate_receipt_against_fleet(&receipt, fleet, member, &handoff)?;
            receipts.push((*role, receipt));
        }
        Ok(aggregate_validated_receipts(fleet, &receipts))
    }

    pub async fn aggregate_persisted_combined_receipt(
        &self,
        fleet: &ReviewFleet,
        handoff_id: &str,
    ) -> Result<ReviewFleetAggregate, ReviewFleetError> {
        fleet.validate()?;
        if fleet.mode != ReviewMode::Combined {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_MODE_MISMATCH",
                detail: "combined aggregation requires a COMBINED fleet".into(),
            });
        }
        let member = fleet
            .members
            .first()
            .ok_or_else(|| ReviewFleetError::FleetInvalid("combined fleet has no member".into()))?;
        let handoff = self.database.agent_handoff(handoff_id).await?;
        validate_handoff_for_fleet(&handoff, fleet, member)?;
        let (verdict, output_json) = self
            .database
            .role_verdict_with_output(handoff_id)
            .await
            .map_err(|_| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_NOT_PERSISTED",
                detail: "combined review receipt was not persisted as a VALID verdict".into(),
            })?;
        if verdict.validation != "VALID"
            || verdict.role != "reviewer"
            || verdict.session_id != member.session_id
            || verdict.schema != REVIEW_COMBINED_RECEIPT_SCHEMA
        {
            return Err(ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_NOT_PERSISTED",
                detail: "combined reviewer verdict is not a matching VALID receipt".into(),
            });
        }
        let receipt: CombinedReviewReceipt =
            output_contracts::decode_typed("reviewer", "combined-review", output_json.as_bytes())
                .map_err(|error| ReviewFleetError::ReceiptRejected {
                code: "REVIEW_RECEIPT_INVALID",
                detail: error.to_string(),
            })?;
        validate_combined_receipt_against_fleet(&receipt, fleet, member, &handoff)?;
        let required = fleet.plan.required.clone();
        Ok(ReviewFleetAggregate {
            required_roles: required.clone(),
            present_roles: required.clone(),
            missing_roles: Vec::new(),
            blocking_roles: if matches!(receipt.result, ReviewResult::ChangesRequested)
                || receipt
                    .findings
                    .iter()
                    .any(|finding| finding.status == FindingStatus::Open)
            {
                required.clone()
            } else {
                Vec::new()
            },
            not_tested_roles: if matches!(receipt.result, ReviewResult::NotTested)
                || (matches!(receipt.result, ReviewResult::Pass)
                    && receipt.evidence != ReviewEvidence::Executed)
            {
                required
            } else {
                Vec::new()
            },
            ready_for_gate: false,
        })
    }
}

fn aggregate_validated_receipts(
    fleet: &ReviewFleet,
    receipts: &[(ReviewerRole, ReviewReceipt)],
) -> ReviewFleetAggregate {
    let mut by_role = BTreeMap::new();
    for (role, receipt) in receipts {
        by_role.insert(*role, receipt);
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
    ReviewFleetAggregate {
        required_roles: fleet.plan.required.clone(),
        present_roles: present,
        missing_roles: missing,
        blocking_roles: blocking,
        not_tested_roles: not_tested,
        ready_for_gate,
    }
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

fn validate_route_evidence(route: &ReviewRouteEvidence) -> Result<(), ReviewFleetError> {
    if route.provider.trim().is_empty()
        || route.provider.len() > 64
        || route.provider.chars().any(char::is_control)
    {
        return Err(receipt_invalid("route.provider is invalid"));
    }
    if route.model.trim().is_empty()
        || route.model.len() > 200
        || route.model.chars().any(char::is_control)
    {
        return Err(receipt_invalid("route.model is invalid"));
    }
    if route.route_revision == 0 {
        return Err(receipt_invalid("route.routeRevision must be positive"));
    }
    Ok(())
}

fn review_route_evidence(route: &ExecutableAgentRoute) -> ReviewRouteEvidence {
    ReviewRouteEvidence {
        provider: route.route.provider.clone(),
        model: route.route.model.clone(),
        route_revision: route.route_revision,
    }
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

fn review_bundle_invalid(detail: impl Into<String>) -> ReviewFleetError {
    ReviewFleetError::ReceiptRejected {
        code: "REVIEW_BUNDLE_INVALID",
        detail: detail.into(),
    }
}

fn validate_bundle_text(field: &str, value: &str) -> Result<(), ReviewFleetError> {
    if value.trim().is_empty() || value.chars().count() > MAX_REVIEW_BUNDLE_FIELD_CHARS {
        return Err(review_bundle_invalid(format!(
            "{field} is empty or exceeds its bound"
        )));
    }
    if value.chars().any(|character| {
        character.is_control() && character != '\n' && character != '\r' && character != '\t'
    }) {
        return Err(review_bundle_invalid(format!(
            "{field} contains a control character"
        )));
    }
    if crate::environment_builder::util::redact(value) != value {
        return Err(review_bundle_invalid(format!(
            "{field} contains a secret-shaped value"
        )));
    }
    Ok(())
}

fn validate_evidence_ref(
    field: &str,
    reference: &ReviewEvidenceRef,
) -> Result<(), ReviewFleetError> {
    validate_identifier(field, &reference.reference)?;
    if !is_sha256(&reference.sha256) {
        return Err(receipt_invalid(format!(
            "{field} sha256 must be 64 lowercase hex characters"
        )));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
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
        // The canonical reviewer route is seeded by the campaign fixture.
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

    async fn reviewer_session(db: &Database, suffix: &str) -> AgentSession {
        let view = db.agent_role_view("reviewer").await.unwrap();
        reviewer_session_with_route(
            db,
            suffix,
            &view.effective_route.provider,
            &view.effective_route.model,
        )
        .await
    }

    async fn reviewer_session_with_route(
        db: &Database,
        suffix: &str,
        provider: &str,
        model: &str,
    ) -> AgentSession {
        let role = "reviewer";
        let identity = format!("identity-reviewer-{suffix}");
        let principal = format!("principal-reviewer-{suffix}");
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
            provider,
            model,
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
        FrozenReviewFleetPlan::new(
            PlanningLane::FormalSpec,
            crate::agentic::Assurance::Elevated,
            required_reviewers(
                PlanningLane::FormalSpec,
                crate::agentic::Assurance::Elevated,
            ),
            REVIEW_FLEET_POLICY_REVISION,
        )
        .unwrap()
    }

    fn target() -> ReviewTarget {
        ReviewTarget {
            candidate_sha: "a".repeat(40),
            spec_revision: 3,
            work_graph_revision: 2,
        }
    }

    fn bundle_evidence_content() -> &'static str {
        "verifier: PASS; command=frozen-check"
    }

    fn bundle_evidence_sha() -> String {
        sha256_hex(bundle_evidence_content().as_bytes())
    }

    fn evidence_ref() -> ReviewEvidenceRef {
        ReviewEvidenceRef {
            reference: "evidence-review-1".into(),
            sha256: bundle_evidence_sha(),
        }
    }

    fn bundle_for(target: &ReviewTarget) -> ReviewBundle {
        ReviewBundle {
            candidate_sha: target.candidate_sha.clone(),
            candidate_tree_sha: "c".repeat(40),
            spec_revision: target.spec_revision,
            work_graph_revision: target.work_graph_revision,
            diff: "diff --git a/native/src/lib.rs b/native/src/lib.rs".into(),
            spec: "The module exposes the review-fleet operation.".into(),
            work_graph: r#"{"units":[{"id":"unit-1","paths":["native/src/lib.rs"]}]}"#.into(),
            evidence: vec![ReviewBundleEvidence {
                reference: "evidence-review-1".into(),
                sha256: bundle_evidence_sha(),
                executed: true,
                content: bundle_evidence_content().into(),
            }],
        }
    }

    struct FakeReviewBundleSource(Option<ReviewBundle>);

    impl ReviewBundleSource for FakeReviewBundleSource {
        async fn load_review_bundle(
            &self,
            _target: &ReviewTarget,
            _handoff: &HandoffEnvelope,
        ) -> Result<ReviewBundle, ReviewFleetError> {
            self.0
                .clone()
                .ok_or_else(|| ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_BUNDLE_UNAVAILABLE",
                    detail: "the test bundle source is empty".into(),
                })
        }
    }

    fn bundle_source(fleet: &ReviewFleet) -> FakeReviewBundleSource {
        FakeReviewBundleSource(Some(bundle_for(&fleet.target)))
    }

    async fn admit_review_handoff(
        db: &Database,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
    ) -> AgentHandoffRecord {
        let lead = lead_session(db).await;
        let bundle = bundle_for(&fleet.target);
        let handoff = review_handoff(
            &format!("handoff-{}", uuid::Uuid::new_v4()),
            "correlation-persist",
            &format!("key-{}", uuid::Uuid::new_v4()),
            &lead,
            member,
            &fleet.target,
            RiskClass::R1,
            crate::agentic::Assurance::Standard,
            vec!["native/src".into()],
            vec!["native/secret".into()],
            65_536,
            &bundle,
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
        db.agent_handoff(&handoff.handoff_id).await.unwrap()
    }

    async fn persist_review(
        runtime: &AgentRuntime,
        db: &Database,
        fleet: &ReviewFleet,
        member: &ReviewFleetMember,
        result: ReviewResult,
        findings: Vec<ReviewFinding>,
    ) -> String {
        let handoff = admit_review_handoff(db, fleet, member).await;
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let receipt = receipt(fleet, member, result, ReviewEvidence::Executed, findings);
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&receipt).unwrap(),
        );
        let run = runtime
            .run_reviewer(
                fleet,
                member,
                &context,
                &provider,
                &FakeReviewBundleSource(Some(bundle_for(&fleet.target))),
            )
            .await
            .unwrap();
        runtime
            .record_review_receipt(fleet, member, &handoff.envelope.handoff_id, &run.receipt)
            .await
            .unwrap();
        handoff.envelope.handoff_id
    }

    async fn fleet(db: &Database) -> (ReviewFleet, AgentHandoffRecord, ReviewFleetMember) {
        let mut reviewers = BTreeMap::new();
        for role in plan().plan.required {
            let session = reviewer_session(db, role.as_str()).await;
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
        let bundle = bundle_for(&target());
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
            &bundle,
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
        let bundle = bundle_for(&fleet.target);
        ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: format!("review-{}", member.reviewer_role.as_str()),
            campaign_id: fleet.campaign_id.clone(),
            operation_id: fleet.operation_id.clone(),
            reviewer_mode: ReviewMode::Independent,
            reviewer_role: member.reviewer_role,
            reviewer_session_id: member.session_id.clone(),
            reviewer_principal_id: member.principal_id.clone(),
            candidate_sha: fleet.target.candidate_sha.clone(),
            spec_revision: fleet.target.spec_revision,
            work_graph_revision: fleet.target.work_graph_revision,
            route: review_route_evidence(&member.route),
            bundle_sha256: bundle.sha256(),
            schema_sha256: crate::output_contracts::contract("reviewer", "review")
                .unwrap()
                .schema_sha256
                .clone(),
            result,
            evidence,
            evidence_refs: bundle.evidence_refs(),
            findings,
        }
    }

    fn open_finding() -> ReviewFinding {
        ReviewFinding {
            id: "finding-1".into(),
            severity: ReviewSeverity::Blocking,
            status: FindingStatus::Open,
            message: "the required check is missing".into(),
            evidence_refs: vec![evidence_ref()],
        }
    }

    struct SequenceReviewProvider {
        responses: std::sync::Mutex<std::collections::VecDeque<String>>,
        calls: std::sync::Mutex<Vec<crate::agent_runtime::provider::AgentProviderRequest>>,
    }

    impl SequenceReviewProvider {
        fn new(responses: Vec<String>) -> Self {
            Self {
                responses: std::sync::Mutex::new(responses.into()),
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<crate::agent_runtime::provider::AgentProviderRequest> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl crate::agent_runtime::provider::AgentProvider for SequenceReviewProvider {
        async fn complete(
            &self,
            request: crate::agent_runtime::provider::AgentProviderRequest,
        ) -> Result<
            crate::agent_runtime::provider::AgentProviderResponse,
            crate::agent_runtime::provider::AgentProviderError,
        > {
            self.calls.lock().unwrap().push(request.clone());
            let content = self.responses.lock().unwrap().pop_front().ok_or_else(|| {
                crate::agent_runtime::provider::AgentProviderError::Transport(
                    "no sequence response".into(),
                )
            })?;
            Ok(crate::agent_runtime::provider::AgentProviderResponse {
                content,
                provider: request.provider,
                model: request.model,
                input_tokens: 1,
                output_tokens: 1,
                cost_micros: 0,
                latency_ms: 0,
                usage_known: true,
            })
        }
    }

    #[tokio::test]
    async fn reviewer_repairs_a_pass_with_open_finding_using_one_bounded_retry() {
        let (path, db) = temp_db("factory-review-fleet-open-finding-repair").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let invalid = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            vec![ReviewFinding {
                id: "warning-1".into(),
                severity: ReviewSeverity::Warning,
                status: FindingStatus::Open,
                message: "minor observation left open".into(),
                evidence_refs: vec![evidence_ref()],
            }],
        );
        let valid = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let provider = SequenceReviewProvider::new(vec![
            serde_json::to_string(&invalid).unwrap(),
            serde_json::to_string(&valid).unwrap(),
        ]);
        let run = runtime
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .expect("bounded validation repair must accept the corrected receipt");
        assert_eq!(run.receipt.result, ReviewResult::Pass);
        let calls = provider.calls();
        assert_eq!(calls.len(), 2, "one invalid receipt plus one repair call");
        assert!(
            calls[1]
                .user_prompt
                .contains("Core validation repair instruction")
        );
        assert!(
            calls[1]
                .user_prompt
                .contains("PASS receipt must contain zero OPEN findings")
        );
        let _ = std::fs::remove_file(path);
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
            assert_eq!(reviewer_execution_role(wire), Some("reviewer"));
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
    async fn independent_reviewer_specialization_overrides_apply_and_unverified_overrides_fail_closed()
     {
        let (path, db) = temp_db("factory-review-fleet-override").await;
        db.seed_agent_role_route_fixture(
            "repairer",
            "fake-security-reviewer",
            "security-review-model",
        )
        .await
        .unwrap();
        db.set_agent_reviewer_route_override(
            ReviewerSpecialization::Security,
            "fake-security-reviewer",
            "security-review-model",
            crate::agent_roles::AgentThinking::High,
            None,
            "owner",
        )
        .await
        .unwrap();
        let mut reviewers = BTreeMap::new();
        for role in plan().plan.required {
            let session = if role == ReviewerRole::Security {
                reviewer_session_with_route(
                    &db,
                    role.as_str(),
                    "fake-security-reviewer",
                    "security-review-model",
                )
                .await
            } else {
                reviewer_session(&db, role.as_str()).await
            };
            reviewers.insert(role, session.session_id);
        }
        let implementer = session(&db, "implementer").await;
        let planner = session(&db, "planner").await;
        let spec_manager = session(&db, "spec_manager").await;
        let staffing = ReviewFleetStaffing {
            reviewers: reviewers.clone(),
            implementer_session_id: implementer.session_id.clone(),
            planner_session_id: planner.session_id.clone(),
            spec_manager_session_id: spec_manager.session_id.clone(),
            repairer_session_id: None,
        };
        let runtime = AgentRuntime::new(db.clone());
        let fleet = runtime
            .compile_review_fleet(&plan(), &target(), "campaign-1", "operation-1", &staffing)
            .await
            .unwrap();
        let security = fleet.member(ReviewerRole::Security).unwrap();
        assert_eq!(security.route.route.provider, "fake-security-reviewer");
        assert_eq!(security.route.route.model, "security-review-model");
        assert_eq!(
            fleet
                .member(ReviewerRole::Functional)
                .unwrap()
                .route
                .route
                .model,
            "reviewer-model"
        );

        db.set_agent_reviewer_route_override(
            ReviewerSpecialization::Testing,
            "missing-reviewer-provider",
            "missing-review-model",
            crate::agent_roles::AgentThinking::Low,
            None,
            "owner",
        )
        .await
        .unwrap();
        let mut updated = reviewers;
        updated.insert(
            ReviewerRole::Testing,
            reviewer_session_with_route(
                &db,
                "Testing",
                "missing-reviewer-provider",
                "missing-review-model",
            )
            .await
            .session_id,
        );
        let staffing = ReviewFleetStaffing {
            reviewers: updated,
            implementer_session_id: implementer.session_id.clone(),
            planner_session_id: planner.session_id.clone(),
            spec_manager_session_id: spec_manager.session_id.clone(),
            repairer_session_id: None,
        };
        let error = runtime
            .compile_review_fleet(&plan(), &target(), "campaign-1", "operation-1", &staffing)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNVERIFIED");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_missing_or_reduced_required_role_fails_closed() {
        let (path, db) = temp_db("factory-review-fleet-missing").await;
        let mut reviewers = BTreeMap::new();
        for role in plan().plan.required {
            reviewers.insert(role, reviewer_session(&db, role.as_str()).await.session_id);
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

        let mut stale = plan();
        stale.policy_revision = REVIEW_FLEET_POLICY_REVISION + 1;
        assert_eq!(stale.validate().unwrap_err().code(), "REVIEW_FLEET_INVALID");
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_CANDIDATE_MISMATCH");

        let mut wrong_route = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        wrong_route.route.model = "other-model".into();
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&wrong_route).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_ROUTE_MISMATCH");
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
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
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap();
        assert_eq!(run.receipt.reviewer_role, ReviewerRole::Security);
        let prompt = &provider.calls()[0].system_prompt;
        for expected in [
            "diff --git a/native/src/lib.rs",
            "The module exposes the review-fleet operation.",
            "unit-1",
            "verifier: PASS",
            "campaignId",
            "campaign-1",
            "operationId",
            "operation-1",
        ] {
            assert!(prompt.contains(expected), "missing bundle item {expected}");
        }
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
        assert_eq!(verdict.role, "reviewer");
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
            let bundle = bundle_for(&target());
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
                &bundle,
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
                .run_reviewer(
                    &fleet,
                    member,
                    &context,
                    &provider,
                    &FakeReviewBundleSource(Some(bundle)),
                )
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
        let mut failed = db.agent_role_view("reviewer").await.unwrap();
        failed.capabilities.as_mut().unwrap().verification_state =
            crate::agent_roles::AgentCapabilityVerificationState::Failed;
        let error = executable_reviewer_route(&failed, "reviewer").unwrap_err();
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNSUPPORTED");
        assert!(provider.calls().is_empty());

        let mut unverified = db.agent_role_view("reviewer").await.unwrap();
        let capabilities = unverified.capabilities.as_mut().unwrap();
        capabilities.verified_at.clear();
        capabilities.verified_supports_structured_output = false;
        let error = executable_reviewer_route(&unverified, "reviewer").unwrap_err();
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNVERIFIED");
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(_path);
    }

    #[tokio::test]
    async fn invented_evidence_and_an_empty_pass_are_rejected() {
        let (path, db) = temp_db("factory-review-fleet-evidence").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );

        let mut invented = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        invented.evidence_refs[0].sha256 = "d".repeat(64);
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&invented).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_EVIDENCE_MISMATCH");

        let mut empty = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        empty.evidence_refs.clear();
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&empty).unwrap(),
        );
        let error = runtime
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn an_unavailable_bundle_fails_closed_before_a_provider_call() {
        let (path, db) = temp_db("factory-review-fleet-bundle-missing").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let provider = FakeAgentProvider::new();
        let error = runtime
            .run_reviewer(
                &fleet,
                &member,
                &context,
                &provider,
                &FakeReviewBundleSource(None),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_BUNDLE_UNAVAILABLE");
        assert!(provider.calls().is_empty());
        assert!(db.role_verdict(&handoff.envelope.handoff_id).await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn the_handoff_output_bound_is_applied_to_the_provider_request() {
        let (path, db) = temp_db("factory-review-fleet-output-bound").await;
        let (fleet, _handoff, member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let bundle = bundle_for(&fleet.target);
        let lead = lead_session(&db).await;
        let handoff = review_handoff(
            "handoff-output-bound",
            "correlation-output-bound",
            "key-output-bound",
            &lead,
            &member,
            &fleet.target,
            RiskClass::R1,
            crate::agentic::Assurance::Standard,
            vec!["native/src".into()],
            vec!["native/secret".into()],
            100,
            &bundle,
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
            Some(handoff.handoff_id),
            "project-1",
        );
        let receipt = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let provider = FakeAgentProvider::new().respond(
            "fake-reviewer",
            "reviewer-model",
            serde_json::to_string(&receipt).unwrap(),
        );
        runtime
            .run_reviewer(&fleet, &member, &context, &provider, &bundle_source(&fleet))
            .await
            .unwrap();
        assert_eq!(provider.calls()[0].max_output_tokens, 25);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn handoff_scope_revalidation_rejects_tampered_tool_pack_read_only_or_bound() {
        let (path, db) = temp_db("factory-review-fleet-scope").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let mut tampered = handoff.clone();
        tampered.envelope.constraints.tool_pack_revision = "wrong-pack".into();
        assert_eq!(
            validate_handoff_for_fleet(&tampered, &fleet, &member)
                .unwrap_err()
                .code(),
            "REVIEW_HANDOFF_SCOPE_INVALID"
        );
        let mut tampered = handoff.clone();
        tampered.envelope.constraints.read_only = false;
        assert_eq!(
            validate_handoff_for_fleet(&tampered, &fleet, &member)
                .unwrap_err()
                .code(),
            "REVIEW_HANDOFF_SCOPE_INVALID"
        );
        let mut tampered = handoff;
        tampered.envelope.constraints.max_output_bytes =
            member.route.route.max_output_tokens.saturating_mul(4) + 1;
        assert_eq!(
            validate_handoff_for_fleet(&tampered, &fleet, &member)
                .unwrap_err()
                .code(),
            "REVIEW_HANDOFF_SCOPE_INVALID"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn the_db_verdict_guard_revalidates_a_manipulated_handoff_scope() {
        let (path, db) = temp_db("factory-review-fleet-db-handoff").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let mut envelope = handoff.envelope.clone();
        envelope.handoff_id = format!("handoff-{}", uuid::Uuid::new_v4());
        envelope.idempotency_key = format!("key-{}", uuid::Uuid::new_v4());
        envelope.constraints.tool_pack_revision = "wrong-pack".into();
        db.insert_agent_handoff_fixture(&envelope).await.unwrap();
        let receipt = receipt(
            &fleet,
            &member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let output = serde_json::to_string(&receipt).unwrap();
        let error = db
            .record_role_verdict(
                &envelope.handoff_id,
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
                if detail.contains("REVIEW_HANDOFF_SCOPE_INVALID")),
            "{error}"
        );
        assert!(db.role_verdict(&envelope.handoff_id).await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_resealed_fleet_with_a_mutated_route_cannot_reach_the_provider() {
        let (path, db) = temp_db("factory-review-fleet-route-mutation").await;
        let (fleet, handoff, member) = fleet(&db).await;
        let mut fleet = fleet;
        let index = fleet
            .members
            .iter()
            .position(|candidate| candidate.reviewer_role == member.reviewer_role)
            .unwrap();
        let mut mutated = fleet.members[index].clone();
        mutated.route.route.model = "mutated-model".into();
        fleet.members[index] = mutated.clone();
        fleet.compile_seal = review_fleet_seal(&fleet);
        let context = AgentCallContext::new(
            &db.agent_session(&member.session_id).await.unwrap(),
            Some(handoff.envelope.handoff_id.clone()),
            "project-1",
        );
        let provider = FakeAgentProvider::new();
        let error = AgentRuntime::new(db.clone())
            .run_reviewer(
                &fleet,
                &mutated,
                &context,
                &provider,
                &bundle_source(&fleet),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_FLEET_ROUTE_MISMATCH");
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn the_core_guard_rejects_a_reviewer_session_on_a_different_route() {
        let (path, db) = temp_db("factory-review-fleet-core-route").await;
        let (fleet, _handoff, member) = fleet(&db).await;
        let wrong_session = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: &member.execution_role,
                identity_id: &member.identity_id,
                principal_id: &member.principal_id,
                role_definition_revision: 1,
                route_revision: member.route.route_revision,
                tool_pack: "REVIEW",
                provider: "wrong-provider",
                model: "wrong-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut wrong_member = member.clone();
        wrong_member.session_id = wrong_session.session_id.clone();
        let bundle = bundle_for(&fleet.target);
        let lead = lead_session(&db).await;
        let handoff = review_handoff(
            &format!("handoff-{}", uuid::Uuid::new_v4()),
            "correlation-wrong-route",
            &format!("key-{}", uuid::Uuid::new_v4()),
            &lead,
            &wrong_member,
            &fleet.target,
            RiskClass::R1,
            crate::agentic::Assurance::Standard,
            vec!["native/src".into()],
            vec!["native/secret".into()],
            65_536,
            &bundle,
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
        let receipt = receipt(
            &fleet,
            &wrong_member,
            ReviewResult::Pass,
            ReviewEvidence::Executed,
            Vec::new(),
        );
        let output = serde_json::to_string(&receipt).unwrap();
        let error = db
            .record_role_verdict(
                &handoff.handoff_id,
                &wrong_member.execution_role,
                &wrong_session.session_id,
                REVIEW_RECEIPT_SCHEMA,
                &output,
                "VALID",
                "",
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::db::Error::Forbidden(ref detail)
                if detail.contains("REVIEW_RECEIPT_ROUTE_MISMATCH")),
            "{error}"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn an_active_lease_on_another_session_of_the_same_identity_is_a_conflict() {
        let (path, db) = temp_db("factory-review-fleet-identity-lease").await;
        let (fleet, _handoff, member) = fleet(&db).await;
        let another_session = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: &member.execution_role,
                identity_id: &member.identity_id,
                principal_id: &member.principal_id,
                role_definition_revision: 1,
                route_revision: member.route.route_revision,
                tool_pack: "REVIEW",
                provider: &member.route.route.provider,
                model: &member.route.route.model,
                state: "ACTIVE",
            })
            .await
            .unwrap();
        db.create_agent_lease(crate::db::NewAgentLease {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            work_unit_id: "unit-identity-lease",
            role: &member.execution_role,
            session_id: &another_session.session_id,
            principal_id: &member.principal_id,
            paths: &["native/src".into()],
            ttl_secs: 900,
            actor: "core",
        })
        .await
        .unwrap();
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
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn aggregation_uses_only_persisted_valid_receipts() {
        let (path, db) = temp_db("factory-review-fleet-aggregate").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let mut handoffs = BTreeMap::new();
        for member in &fleet.members {
            let handoff_id = persist_review(
                &runtime,
                &db,
                &fleet,
                member,
                ReviewResult::Pass,
                Vec::new(),
            )
            .await;
            handoffs.insert(member.reviewer_role, handoff_id);
        }
        let complete = runtime
            .aggregate_persisted_review_receipts(&fleet, &handoffs)
            .await
            .unwrap();
        assert!(complete.ready_for_gate);
        assert!(complete.missing_roles.is_empty());
        assert!(complete.blocking_roles.is_empty());
        assert!(
            !serde_json::to_string(&complete)
                .unwrap()
                .to_ascii_lowercase()
                .contains("accepted")
        );

        let blocking_member = fleet.members[0].clone();
        let blocking_handoff = persist_review(
            &runtime,
            &db,
            &fleet,
            &blocking_member,
            ReviewResult::ChangesRequested,
            vec![open_finding()],
        )
        .await;
        handoffs.insert(blocking_member.reviewer_role, blocking_handoff);
        let blocked = runtime
            .aggregate_persisted_review_receipts(&fleet, &handoffs)
            .await
            .unwrap();
        assert!(!blocked.ready_for_gate);
        assert_eq!(blocked.blocking_roles, vec![blocking_member.reviewer_role]);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn aggregation_fails_closed_for_a_not_persisted_receipt() {
        let (path, db) = temp_db("factory-review-fleet-aggregate-missing").await;
        let (fleet, _handoff, _member) = fleet(&db).await;
        let runtime = AgentRuntime::new(db.clone());
        let mut handoffs = BTreeMap::new();
        for (index, member) in fleet.members.iter().enumerate() {
            if index == 0 {
                let handoff = admit_review_handoff(&db, &fleet, member).await;
                handoffs.insert(member.reviewer_role, handoff.envelope.handoff_id);
                continue;
            }
            let handoff_id = persist_review(
                &runtime,
                &db,
                &fleet,
                member,
                ReviewResult::Pass,
                Vec::new(),
            )
            .await;
            handoffs.insert(member.reviewer_role, handoff_id);
        }
        let aggregate = runtime
            .aggregate_persisted_review_receipts(&fleet, &handoffs)
            .await
            .unwrap();
        assert!(!aggregate.ready_for_gate);
        assert_eq!(
            aggregate.missing_roles,
            vec![fleet.members[0].reviewer_role]
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_reduced_fleet_fails_validate_outside_compile() {
        let (path, db) = temp_db("factory-review-fleet-reduced").await;
        let (mut fleet, _handoff, _member) = fleet(&db).await;
        fleet
            .plan
            .required
            .retain(|role| *role != ReviewerRole::Security);
        let error = fleet.validate().unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");

        let direct = required_reviewers(PlanningLane::Direct, crate::agentic::Assurance::None);
        fleet.lane = PlanningLane::Direct;
        fleet.assurance = crate::agentic::Assurance::None;
        fleet.plan = direct.clone();
        fleet.required_floor = direct;
        let required = fleet.plan.required.clone();
        fleet
            .members
            .retain(|member| required.contains(&member.reviewer_role));
        let error = fleet.validate().unwrap_err();
        assert_eq!(error.code(), "REVIEW_FLEET_UNSEALED");

        let mut consistent_plan = plan();
        consistent_plan.lane = PlanningLane::Direct;
        consistent_plan.assurance = crate::agentic::Assurance::None;
        consistent_plan.plan =
            required_reviewers(PlanningLane::Direct, crate::agentic::Assurance::None);
        let error = consistent_plan.validate().unwrap_err();
        assert_eq!(error.code(), "REVIEW_FLEET_UNSEALED");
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
    fn bundle_content_hash_and_secret_or_control_scan_are_enforced() {
        let target = target();
        let bundle = bundle_for(&target);
        bundle.validate(&target).unwrap();

        let mut mismatch = bundle.clone();
        mismatch.evidence[0].content.push_str(" altered");
        assert_eq!(
            mismatch.validate(&target).unwrap_err().code(),
            "REVIEW_BUNDLE_INVALID"
        );

        let mut secret = bundle.clone();
        secret.diff = format!("+token ghp_{}", "a".repeat(30));
        assert_eq!(
            secret.validate(&target).unwrap_err().code(),
            "REVIEW_BUNDLE_INVALID"
        );

        let mut control = bundle;
        control.spec.push('\u{7}');
        assert_eq!(
            control.validate(&target).unwrap_err().code(),
            "REVIEW_BUNDLE_INVALID"
        );
    }

    #[test]
    fn review_target_and_receipt_reject_wrong_or_authority_fields() {
        let target = target();
        target.validate().unwrap();
        let mut bad = target.clone();
        bad.candidate_sha = "not-a-sha".into();
        assert_eq!(bad.validate().unwrap_err().code(), "REVIEW_TARGET_INVALID");

        let bundle = bundle_for(&target);
        let receipt = ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: "review-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_mode: ReviewMode::Independent,
            reviewer_role: ReviewerRole::Security,
            reviewer_session_id: "session-1".into(),
            reviewer_principal_id: "principal-1".into(),
            candidate_sha: target.candidate_sha.clone(),
            spec_revision: target.spec_revision,
            work_graph_revision: target.work_graph_revision,
            route: ReviewRouteEvidence {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                route_revision: 1,
            },
            bundle_sha256: bundle.sha256(),
            schema_sha256: crate::output_contracts::contract("reviewer", "review")
                .unwrap()
                .schema_sha256
                .clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: bundle.evidence_refs(),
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

        let mut secret = receipt;
        secret.result = ReviewResult::ChangesRequested;
        secret.findings = vec![ReviewFinding {
            id: "secret-finding".into(),
            severity: ReviewSeverity::Blocking,
            status: FindingStatus::Open,
            message: format!("token ghp_{}", "a".repeat(30)),
            evidence_refs: vec![evidence_ref()],
        }];
        let error =
            decode_review_receipt(serde_json::to_string(&secret).unwrap().as_bytes()).unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");
    }

    fn simple_receipt(role: ReviewerRole, session: &str, principal: &str) -> ReviewReceipt {
        ReviewReceipt {
            schema: REVIEW_RECEIPT_SCHEMA.into(),
            receipt_id: format!("receipt-{}", role.as_str()),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_mode: ReviewMode::Independent,
            reviewer_role: role,
            reviewer_session_id: session.into(),
            reviewer_principal_id: principal.into(),
            candidate_sha: "a".repeat(40),
            spec_revision: 1,
            work_graph_revision: 1,
            route: ReviewRouteEvidence {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                route_revision: 1,
            },
            bundle_sha256: "b".repeat(64),
            schema_sha256: crate::output_contracts::contract("reviewer", "review")
                .unwrap()
                .schema_sha256
                .clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "evidence-1".into(),
                sha256: "c".repeat(64),
            }],
            findings: Vec::new(),
        }
    }

    fn simple_combined(specializations: Vec<ReviewerRole>) -> CombinedReviewReceipt {
        let contract = crate::output_contracts::contract("reviewer", "combined-review").unwrap();
        CombinedReviewReceipt {
            schema: REVIEW_COMBINED_RECEIPT_SCHEMA.into(),
            receipt_id: "combined-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_mode: crate::output_contracts::ReviewMode::Combined,
            specializations,
            reviewer_session_id: "session-combined".into(),
            reviewer_principal_id: "principal-combined".into(),
            candidate_sha: "a".repeat(40),
            spec_revision: 1,
            work_graph_revision: 1,
            route: crate::output_contracts::ReviewRouteEvidence {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                route_revision: 1,
            },
            bundle_sha256: "b".repeat(64),
            schema_sha256: contract.schema_sha256.clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "evidence-1".into(),
                sha256: "c".repeat(64),
            }],
            findings: Vec::new(),
        }
    }

    #[test]
    fn independent_receipt_rejects_combined_mode_wrong_schema_and_invalid_route() {
        let mut receipt = simple_receipt(ReviewerRole::Functional, "session-1", "principal-1");
        assert!(decode_review_receipt(serde_json::to_string(&receipt).unwrap().as_bytes()).is_ok());

        let mut combined_mode = receipt.clone();
        combined_mode.reviewer_mode = ReviewMode::Combined;
        assert_eq!(
            decode_review_receipt(serde_json::to_string(&combined_mode).unwrap().as_bytes())
                .unwrap_err()
                .code(),
            "REVIEW_RECEIPT_INVALID"
        );

        let mut wrong_digest = receipt.clone();
        wrong_digest.schema_sha256 = "0".repeat(64);
        assert_eq!(
            decode_review_receipt(serde_json::to_string(&wrong_digest).unwrap().as_bytes())
                .unwrap_err()
                .code(),
            "REVIEW_RECEIPT_INVALID"
        );

        receipt.route.route_revision = 0;
        assert_eq!(
            decode_review_receipt(serde_json::to_string(&receipt).unwrap().as_bytes())
                .unwrap_err()
                .code(),
            "REVIEW_RECEIPT_INVALID"
        );
    }

    #[test]
    fn combined_receipt_is_allowed_only_when_the_floor_does_not_require_independence() {
        use crate::execution_profile::{ReviewMode, ReviewPolicy};
        let plan = ReviewerPlan::for_lane(PlanningLane::Direct, false);
        let combined = simple_combined(plan.required.clone());
        let combined_floor = ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: Vec::new(),
        };
        let (mode, independent) = validate_review_gate_receipts(
            &combined_floor,
            &plan,
            &[],
            Some(&combined),
            "implementer",
        )
        .unwrap();
        assert_eq!(mode, ReviewMode::Combined);
        assert!(!independent);

        let independent_floor = ReviewPolicy {
            minimum_mode: ReviewMode::Independent,
            required_specializations: Vec::new(),
        };
        let error = validate_review_gate_receipts(
            &independent_floor,
            &plan,
            &[],
            Some(&combined),
            "implementer",
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");
    }

    #[test]
    fn gate_floor_rejects_a_plan_that_omits_a_mandatory_specialization() {
        use crate::agent_roles::ReviewerSpecialization;
        use crate::execution_profile::{ReviewMode, ReviewPolicy};
        use crate::planning::ReviewerRole;

        let plan = ReviewerPlan::for_lane(PlanningLane::Direct, false);
        let floor = ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: vec![ReviewerSpecialization::Security],
        };
        let error =
            validate_review_gate_receipts(&floor, &plan, &[], None, "implementer").unwrap_err();
        assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");
        let reduced_plan = ReviewerPlan {
            roles: vec![ReviewerRole::Functional],
            required: vec![ReviewerRole::Functional],
            independent_principals: true,
        };
        let floor = ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: vec![ReviewerSpecialization::CodeQuality],
        };
        let error = validate_review_gate_receipts(&floor, &reduced_plan, &[], None, "implementer")
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");
    }

    #[test]
    fn combined_receipt_shape_validation_precedes_plan_policy_checks() {
        use crate::execution_profile::{ReviewMode, ReviewPolicy};
        let plan = ReviewerPlan::for_lane(PlanningLane::Direct, false);
        let floor = ReviewPolicy {
            minimum_mode: ReviewMode::Combined,
            required_specializations: Vec::new(),
        };
        // Strict combined-review schema domain validation runs first.
        let mut wrong_mode = simple_combined(plan.required.clone());
        wrong_mode.reviewer_mode = ReviewMode::Independent;
        let error =
            validate_review_gate_receipts(&floor, &plan, &[], Some(&wrong_mode), "implementer")
                .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");

        let duplicate = simple_combined(vec![ReviewerRole::Functional, ReviewerRole::Functional]);
        let error =
            validate_review_gate_receipts(&floor, &plan, &[], Some(&duplicate), "implementer")
                .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");

        let mut invalid = simple_combined(plan.required.clone());
        invalid.schema_sha256 = "0".repeat(64);
        let error =
            validate_review_gate_receipts(&floor, &plan, &[], Some(&invalid), "implementer")
                .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");

        // Well-shaped receipts reach the deterministic plan coverage checks.
        let missing = simple_combined(vec![ReviewerRole::Functional]);
        let error =
            validate_review_gate_receipts(&floor, &plan, &[], Some(&missing), "implementer")
                .unwrap_err();
        assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");

        let mut extra = simple_combined(plan.required.clone());
        extra.specializations.push(ReviewerRole::Security);
        let error = validate_review_gate_receipts(&floor, &plan, &[], Some(&extra), "implementer")
            .unwrap_err();
        assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");
    }

    #[test]
    fn independent_receipts_require_distinct_sessions_and_principals() {
        use crate::execution_profile::{ReviewMode, ReviewPolicy};
        let plan = ReviewerPlan::for_lane(PlanningLane::Direct, false);
        let floor = ReviewPolicy {
            minimum_mode: ReviewMode::Independent,
            required_specializations: Vec::new(),
        };
        let functional = simple_receipt(ReviewerRole::Functional, "session-1", "principal-1");
        let quality = simple_receipt(ReviewerRole::CodeQuality, "session-2", "principal-2");
        let (mode, independent) = validate_review_gate_receipts(
            &floor,
            &plan,
            &[functional.clone(), quality.clone()],
            None,
            "implementer",
        )
        .unwrap();
        assert_eq!(mode, ReviewMode::Independent);
        assert!(independent);

        let duplicate_principal =
            simple_receipt(ReviewerRole::CodeQuality, "session-2", "principal-1");
        let error = validate_review_gate_receipts(
            &floor,
            &plan,
            &[functional.clone(), duplicate_principal],
            None,
            "implementer",
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");

        let implementer = simple_receipt(ReviewerRole::Functional, "session-1", "implementer");
        let error = validate_review_gate_receipts(
            &floor,
            &plan,
            &[implementer, quality.clone()],
            None,
            "implementer",
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEWER_INDEPENDENCE_REQUIRED");

        let mut duplicate_id =
            simple_receipt(ReviewerRole::CodeQuality, "session-3", "principal-3");
        duplicate_id.receipt_id = functional.receipt_id.clone();
        let error = validate_review_gate_receipts(
            &floor,
            &plan,
            &[functional.clone(), duplicate_id],
            None,
            "implementer",
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEW_RECEIPT_INVALID");

        let mut combined_in_independent = functional;
        combined_in_independent.reviewer_mode = ReviewMode::Combined;
        let error = validate_review_gate_receipts(
            &floor,
            &plan,
            &[combined_in_independent, quality],
            None,
            "implementer",
        )
        .unwrap_err();
        assert!(
            matches!(
                error.code(),
                "REVIEW_RECEIPT_INVALID" | "REVIEWER_INDEPENDENCE_REQUIRED"
            ),
            "{}",
            error.code()
        );
    }

    #[test]
    fn planner_review_plan_floor_rejects_missing_specialization_or_low_mode() {
        use crate::agent_roles::ReviewerSpecialization;
        use crate::execution_profile::ReviewMode;
        use crate::lead::RiskClass;
        use crate::planning::route::ReviewFloorInput;
        use crate::planning::{ReviewPlan, ReviewPlanSpecialization};

        let floor_input = ReviewFloorInput::new(
            PlanningLane::FormalSpec,
            crate::agentic::Assurance::Standard,
            RiskClass::R1,
        );
        let incomplete = ReviewPlan {
            required_specializations: vec![ReviewPlanSpecialization {
                specialization: ReviewerSpecialization::Functional,
                rationale: "only one".into(),
                evidence_refs: vec!["spec:1".into()],
            }],
            requested_mode: ReviewMode::Independent,
        };
        let error = FrozenReviewFleetPlan::from_planner_review_plan(
            PlanningLane::FormalSpec,
            crate::agentic::Assurance::Standard,
            RiskClass::R1,
            incomplete,
            &floor_input,
            REVIEW_FLEET_POLICY_REVISION,
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEW_PLAN_INCOMPLETE");

        let complete = ReviewPlan {
            required_specializations: ReviewerSpecialization::ALL
                .into_iter()
                .map(|specialization| ReviewPlanSpecialization {
                    specialization,
                    rationale: format!("review {}", specialization.as_str()),
                    evidence_refs: vec!["spec:1".into()],
                })
                .collect(),
            requested_mode: ReviewMode::Combined,
        };
        let error = FrozenReviewFleetPlan::from_planner_review_plan(
            PlanningLane::FormalSpec,
            crate::agentic::Assurance::Standard,
            RiskClass::R1,
            complete,
            &floor_input,
            REVIEW_FLEET_POLICY_REVISION,
        )
        .unwrap_err();
        assert_eq!(error.code(), "REVIEW_MODE_INSUFFICIENT");
    }
}
