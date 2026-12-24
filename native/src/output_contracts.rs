//! Central `(role, action)` structured-output contract registry.
//!
//! SA-2 owns this module. See `docs/contracts/agent-execution-cutover.md`.
//! Every canonical model action resolves to exactly one generated JSON Schema,
//! its SHA-256 digest, a strict typed decoder (`deny_unknown_fields`) and a
//! deterministic domain validator. Model output is advisory: schema and domain
//! validity never grants authority, tools, scope, budget or acceptance.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::agent_handoff::HandoffTask;
use crate::agent_runtime::discovery::{
    EvidencePackOutput, KnowledgePackOutput, KnowledgeProvenance,
};
use crate::agent_runtime::implementation::ChangeSetModel;
use crate::agent_runtime::review_fleet::{
    ReviewEvidence, ReviewEvidenceRef, ReviewFinding, ReviewReceipt, ReviewResult, ReviewSeverity,
};
use crate::agent_runtime::supervisor::SupervisorModelOutput;
use crate::agentic::{AgenticTriageModel, PlannerWorkGraphModel, SpecDraftModel, WorkGraphModel};
pub use crate::execution_profile::ReviewMode;
use crate::lead::is_safe_relative_path;
use crate::planning::environment::{ENVIRONMENT_SCHEMA_VERSION, EnvironmentLeadReviewModel};
use crate::planning::license_decision::LicenseDecisionReview;
use crate::planning::stack::StackSelectionModel;
use crate::planning::{FindingStatus, ReviewerRole};

/// Stable contract error code for every invalid structured model output,
/// unknown contract, schema failure or domain failure.
pub const AGENT_OUTPUT_INVALID: &str = "AGENT_OUTPUT_INVALID";

pub const SCHEMA_ROUTING_DECISION: &str = "factory.routing_decision.v1";
pub const SCHEMA_TRIAGE_DECISION: &str = "factory.triage_decision.v1";
pub const SCHEMA_WORK_GRAPH: &str = "factory.work_graph.v1";
pub const SCHEMA_PLAN_CONSISTENCY: &str = "factory.plan_consistency.v1";
pub const SCHEMA_STACK_ARCHITECTURE: &str = "factory.stack_architecture.v1";
pub const SCHEMA_ENVIRONMENT_REVIEW: &str = "factory.environment_review.v1";
pub const SCHEMA_SPEC_DRAFT: &str = "factory.spec_draft.v1";
pub const SCHEMA_EVIDENCE_PACK: &str = "factory.evidence_pack.v1";
pub const SCHEMA_KNOWLEDGE_PACK: &str = "factory.knowledge_pack.v1";
pub const SCHEMA_SKILL_PROPOSAL: &str = "factory.skill_proposal.v1";
pub const SCHEMA_LICENSE_EVIDENCE_REVIEW: &str = "factory.license_evidence_review.v1";
pub const SCHEMA_CHANGE_SET: &str = "factory.change_set.v1";
pub const SCHEMA_REVIEW_RECEIPT: &str = "factory.review_receipt.v1";
pub const SCHEMA_COMBINED_REVIEW_RECEIPT: &str = "factory.combined_review_receipt.v1";
pub const SCHEMA_SUPERVISION_FINDING: &str = "factory.supervision_finding.v1";
pub const SCHEMA_INTERVENTION_PROPOSAL: &str = "factory.intervention_proposal.v1";

pub const MAX_CONTRACT_IDENTIFIER_CHARS: usize = 128;
pub const MAX_SKILL_SOURCE_REFS: usize = 16;
pub const MAX_SKILL_LIST_ITEMS: usize = 32;
pub const MAX_COMBINED_REVIEW_SPECIALIZATIONS: usize = 6;
pub const MAX_PLAN_CONSISTENCY_ISSUES: usize = 64;
pub const MAX_PLAN_CONSISTENCY_EVIDENCE_REFS: usize = 32;

/// Canonical model-backed roles. Deterministic roles have no entry here.
pub const CANONICAL_MODEL_ROLES: [&str; 10] = [
    "lead",
    "triage",
    "planner",
    "spec_manager",
    "explorer",
    "librarian",
    "implementer",
    "repairer",
    "reviewer",
    "operation_manager",
];

/// Canonical targets of a Lead route decision (Lead never routes to itself).
const LEAD_ROUTE_TARGETS: [&str; 9] = [
    "triage",
    "planner",
    "spec_manager",
    "explorer",
    "librarian",
    "implementer",
    "repairer",
    "reviewer",
    "operation_manager",
];

/// One registered output contract. `schema` is always generated from the Rust
/// DTO with `schemars`; `schema_sha256` is the digest of the exact serialized
/// schema bytes that are injected into the prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputContract {
    pub role: &'static str,
    pub action: &'static str,
    pub schema_id: &'static str,
    pub schema: Value,
    pub schema_sha256: String,
}

/// Metadata echoed into session, verdict, role-usage and ledger rows once the
/// persistence packages wire the columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputContractMetadata {
    pub role: String,
    pub action: String,
    pub schema_id: String,
    pub schema_sha256: String,
}

impl OutputContract {
    pub fn metadata(&self) -> OutputContractMetadata {
        OutputContractMetadata {
            role: self.role.to_owned(),
            action: self.action.to_owned(),
            schema_id: self.schema_id.to_owned(),
            schema_sha256: self.schema_sha256.clone(),
        }
    }

    /// Exact schema text to inject into a prompt. Never build a schema by hand.
    pub fn schema_text(&self) -> Result<String, OutputContractError> {
        serde_json::to_string(&self.schema).map_err(|error| OutputContractError::Encoding {
            detail: error.to_string(),
        })
    }
}

#[derive(Debug, Error)]
pub enum OutputContractError {
    #[error("unknown output contract for role {role:?} and action {action:?}")]
    UnknownContract { role: String, action: String },
    #[error("unknown output contract for schema {schema_id:?}")]
    UnknownSchema { schema_id: String },
    #[error("model output is not valid JSON: {detail}")]
    Json { detail: String },
    #[error("model output does not satisfy the {schema_id} schema: {detail}")]
    Schema {
        schema_id: &'static str,
        detail: String,
    },
    #[error("model output violates the {schema_id} domain contract: {detail}")]
    Domain {
        schema_id: &'static str,
        detail: String,
    },
    #[error("output schema {schema_id} is not provider compatible: {detail}")]
    UnsupportedSchema {
        schema_id: &'static str,
        detail: String,
    },
    #[error("output contract serialization failed: {detail}")]
    Encoding { detail: String },
}

impl OutputContractError {
    pub const CODE: &'static str = AGENT_OUTPUT_INVALID;

    pub fn code(&self) -> &'static str {
        Self::CODE
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LeadRouteOutput {
    #[schemars(length(min = 1, max = 64))]
    pub schema: String,
    #[schemars(length(min = 1, max = 128))]
    pub campaign_id: String,
    #[schemars(length(min = 1, max = 128))]
    pub operation_id: String,
    #[schemars(length(min = 1, max = 64))]
    pub next_role: String,
    pub task: LeadRouteTask,
    #[schemars(length(min = 1, max = 2000))]
    pub reason: String,
    pub escalate_to_owner: bool,
    #[schemars(range(min = 0, max = 100))]
    pub confidence: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeadRouteTask {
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

impl From<LeadRouteTask> for HandoffTask {
    fn from(task: LeadRouteTask) -> Self {
        match task {
            LeadRouteTask::Route => Self::Route,
            LeadRouteTask::Triage => Self::Triage,
            LeadRouteTask::Plan => Self::Plan,
            LeadRouteTask::Specify => Self::Specify,
            LeadRouteTask::Explore => Self::Explore,
            LeadRouteTask::Research => Self::Research,
            LeadRouteTask::Implement => Self::Implement,
            LeadRouteTask::Repair => Self::Repair,
            LeadRouteTask::Review => Self::Review,
            LeadRouteTask::Supervise => Self::Supervise,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlanConsistencyVerdict {
    Consistent,
    Inconsistent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanConsistencyIssue {
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    pub severity: ReviewSeverity,
    #[schemars(length(min = 1, max = 2000))]
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_unit_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirement_id: Option<String>,
    #[schemars(length(min = 1, max = 16))]
    pub evidence_refs: Vec<String>,
}

/// Strict `factory.plan_consistency.v1` advisory output. It checks that a
/// Planner specification and WorkGraph agree; it never approves a spec or
/// grants scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct PlanConsistencyModel {
    #[schemars(length(min = 1, max = 64))]
    pub schema: String,
    pub spec_revision: u32,
    pub work_graph_revision: u32,
    pub verdict: PlanConsistencyVerdict,
    #[schemars(length(min = 1, max = 4000))]
    pub summary: String,
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub issues: Vec<PlanConsistencyIssue>,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReviewRouteEvidence {
    #[schemars(length(min = 1, max = 64))]
    pub provider: String,
    #[schemars(length(min = 1, max = 200))]
    pub model: String,
    #[schemars(range(min = 1))]
    pub route_revision: u32,
}

/// Strict `factory.combined_review_receipt.v1`. The single `reviewer` role
/// produces one receipt with every specialization it covered in a combined
/// session; Core/Gate decide whether COMBINED independence is permitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CombinedReviewReceipt {
    #[schemars(length(min = 1, max = 64))]
    pub schema: String,
    #[schemars(length(min = 1, max = 128))]
    pub receipt_id: String,
    #[schemars(length(min = 1, max = 128))]
    pub campaign_id: String,
    #[schemars(length(min = 1, max = 128))]
    pub operation_id: String,
    pub reviewer_mode: ReviewMode,
    #[schemars(length(min = 1, max = 6))]
    pub specializations: Vec<ReviewerRole>,
    #[schemars(length(min = 1, max = 128))]
    pub reviewer_session_id: String,
    #[schemars(length(min = 1, max = 128))]
    pub reviewer_principal_id: String,
    pub candidate_sha: String,
    #[schemars(range(min = 1))]
    pub spec_revision: u32,
    #[schemars(range(min = 1))]
    pub work_graph_revision: u32,
    pub route: ReviewRouteEvidence,
    pub bundle_sha256: String,
    pub schema_sha256: String,
    pub result: ReviewResult,
    pub evidence: ReviewEvidence,
    pub evidence_refs: Vec<ReviewEvidenceRef>,
    #[schemars(length(max = 32))]
    pub findings: Vec<ReviewFinding>,
}

/// One exact source reference and digest cited by a skill proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillSourceRef {
    #[schemars(length(min = 1, max = 256))]
    pub source_ref: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillCompatibility {
    #[schemars(length(min = 1, max = 16))]
    pub languages: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 16))]
    pub frameworks: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 16))]
    pub versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillContentSections {
    #[schemars(length(min = 1, max = 4000))]
    pub purpose: String,
    #[schemars(length(min = 1, max = 32))]
    pub best_practices: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub anti_patterns: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub security_notes: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub deprecations: Vec<String>,
    #[serde(default)]
    #[schemars(length(max = 32))]
    pub verification: Vec<String>,
}

/// Strict, safe `factory.skill_proposal.v1` authored only by the Librarian.
/// It deliberately has no tools, authority, scope grant, commands, budget,
/// merge or approve field; all fields are advisory content for Core/SA-4 to
/// validate against a versioned SkillPolicyRevision and persist as an immutable
/// SkillRevision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SkillProposal {
    #[schemars(length(min = 1, max = 64))]
    pub schema: String,
    #[schemars(length(min = 1, max = 64))]
    pub skill_id: String,
    #[schemars(length(min = 1, max = 120))]
    pub name: String,
    #[schemars(length(min = 1, max = 2000))]
    pub description: String,
    #[schemars(length(min = 1, max = 120))]
    pub capability: String,
    pub compatibility: SkillCompatibility,
    pub sections: SkillContentSections,
    #[schemars(length(min = 1, max = 16))]
    pub source_refs: Vec<SkillSourceRef>,
    pub provenance: KnowledgeProvenance,
    #[schemars(length(min = 1, max = 200))]
    pub license: String,
    #[schemars(length(min = 1, max = 64))]
    pub review_after: String,
    pub content_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_revision_id: Option<String>,
}

impl SkillProposal {
    /// Canonical JSON content covered by `contentSha256`; excludes the digest
    /// field itself. SA-4 persists this exact canonical content/hash.
    pub fn canonical_content(&self) -> Value {
        serde_json::json!({
            "schema": &self.schema,
            "skillId": &self.skill_id,
            "name": &self.name,
            "description": &self.description,
            "capability": &self.capability,
            "compatibility": &self.compatibility,
            "sections": &self.sections,
            "sourceRefs": &self.source_refs,
            "provenance": &self.provenance,
            "license": &self.license,
            "reviewAfter": &self.review_after,
            "supersedesRevisionId": &self.supersedes_revision_id,
        })
    }

    pub fn canonical_content_sha256(&self) -> String {
        sha256_hex(crate::agent_handoff::canonical_json(&self.canonical_content()).as_bytes())
    }

    pub fn validate_domain(&self) -> Result<(), String> {
        validate_skill_proposal_domain(self)
    }
}

type Decoder = fn(&Value, &OutputContract) -> Result<(), OutputContractError>;

struct Registry {
    contracts: Vec<OutputContract>,
    decoders: std::collections::BTreeMap<&'static str, Decoder>,
}

static REGISTRY: OnceLock<Result<Registry, OutputContractError>> = OnceLock::new();

fn registry() -> Result<&'static Registry, &'static OutputContractError> {
    REGISTRY.get_or_init(build_registry).as_ref()
}

const CONTRACT_DEFS: [(&str, &str, &str); 16] = [
    ("lead", "route", SCHEMA_ROUTING_DECISION),
    ("triage", "assess", SCHEMA_TRIAGE_DECISION),
    ("planner", "work-graph", SCHEMA_WORK_GRAPH),
    ("planner", "plan-consistency", SCHEMA_PLAN_CONSISTENCY),
    ("planner", "stack-architecture", SCHEMA_STACK_ARCHITECTURE),
    ("planner", "environment-review", SCHEMA_ENVIRONMENT_REVIEW),
    ("spec_manager", "specify", SCHEMA_SPEC_DRAFT),
    ("explorer", "explore", SCHEMA_EVIDENCE_PACK),
    ("librarian", "research", SCHEMA_KNOWLEDGE_PACK),
    ("librarian", "skill-author", SCHEMA_SKILL_PROPOSAL),
    (
        "librarian",
        "source-license-review",
        SCHEMA_LICENSE_EVIDENCE_REVIEW,
    ),
    ("implementer", "implement", SCHEMA_CHANGE_SET),
    ("repairer", "repair", SCHEMA_CHANGE_SET),
    ("reviewer", "review", SCHEMA_REVIEW_RECEIPT),
    (
        "reviewer",
        "combined-review",
        SCHEMA_COMBINED_REVIEW_RECEIPT,
    ),
    ("operation_manager", "supervise", SCHEMA_SUPERVISION_FINDING),
];

fn build_registry() -> Result<Registry, OutputContractError> {
    let mut contracts = Vec::with_capacity(CONTRACT_DEFS.len());
    for (role, action, schema_id) in CONTRACT_DEFS {
        let schema = generated_schema(schema_id)?;
        let digest = try_schema_sha256(&schema)?;
        contracts.push(OutputContract {
            role,
            action,
            schema_id,
            schema,
            schema_sha256: digest,
        });
    }
    let mut decoders: std::collections::BTreeMap<&'static str, Decoder> =
        std::collections::BTreeMap::new();
    for (schema_id, decoder) in [
        (SCHEMA_ROUTING_DECISION, decode_routing as Decoder),
        (SCHEMA_TRIAGE_DECISION, decode_triage),
        (SCHEMA_WORK_GRAPH, decode_work_graph),
        (SCHEMA_PLAN_CONSISTENCY, decode_plan_consistency),
        (SCHEMA_STACK_ARCHITECTURE, decode_stack_architecture),
        (SCHEMA_ENVIRONMENT_REVIEW, decode_environment_review),
        (SCHEMA_SPEC_DRAFT, decode_spec_draft),
        (SCHEMA_EVIDENCE_PACK, decode_evidence_pack),
        (SCHEMA_KNOWLEDGE_PACK, decode_knowledge_pack),
        (SCHEMA_SKILL_PROPOSAL, decode_skill_proposal),
        (SCHEMA_LICENSE_EVIDENCE_REVIEW, decode_license_review),
        (SCHEMA_CHANGE_SET, decode_change_set),
        (SCHEMA_REVIEW_RECEIPT, decode_review_receipt),
        (SCHEMA_COMBINED_REVIEW_RECEIPT, decode_combined_review),
        (SCHEMA_SUPERVISION_FINDING, decode_supervision),
    ] {
        decoders.insert(schema_id, decoder);
    }
    Ok(Registry {
        contracts,
        decoders,
    })
}

fn generated_schema(schema_id: &str) -> Result<Value, OutputContractError> {
    let schema = match schema_id {
        SCHEMA_ROUTING_DECISION => schema_for!(LeadRouteOutput),
        SCHEMA_TRIAGE_DECISION => schema_for!(AgenticTriageModel),
        SCHEMA_WORK_GRAPH => schema_for!(PlannerWorkGraphModel),
        SCHEMA_PLAN_CONSISTENCY => schema_for!(PlanConsistencyModel),
        SCHEMA_STACK_ARCHITECTURE => schema_for!(StackSelectionModel),
        SCHEMA_ENVIRONMENT_REVIEW => schema_for!(EnvironmentLeadReviewModel),
        SCHEMA_SPEC_DRAFT => schema_for!(SpecDraftModel),
        SCHEMA_EVIDENCE_PACK => schema_for!(EvidencePackOutput),
        SCHEMA_KNOWLEDGE_PACK => schema_for!(KnowledgePackOutput),
        SCHEMA_SKILL_PROPOSAL => schema_for!(SkillProposal),
        SCHEMA_LICENSE_EVIDENCE_REVIEW => schema_for!(LicenseDecisionReview),
        SCHEMA_CHANGE_SET => schema_for!(ChangeSetModel),
        SCHEMA_REVIEW_RECEIPT => schema_for!(ReviewReceipt),
        SCHEMA_COMBINED_REVIEW_RECEIPT => schema_for!(CombinedReviewReceipt),
        SCHEMA_SUPERVISION_FINDING => schema_for!(SupervisorModelOutput),
        other => {
            return Err(OutputContractError::UnknownSchema {
                schema_id: other.to_owned(),
            });
        }
    };
    serde_json::to_value(schema).map_err(|error| OutputContractError::Encoding {
        detail: error.to_string(),
    })
}

/// All registry contracts in canonical table order. An initialization failure
/// yields an empty slice so every lookup fails closed as unknown contract.
pub fn contracts() -> &'static [OutputContract] {
    match registry() {
        Ok(registry) => &registry.contracts,
        Err(_) => &[],
    }
}

/// Resolve a contract by exact `(role, action)`. Unknown pairs fail closed.
pub fn contract(role: &str, action: &str) -> Option<&'static OutputContract> {
    registry()
        .ok()?
        .contracts
        .iter()
        .find(|contract| contract.role == role && contract.action == action)
}

/// Resolve a registered contract by exact schema id. Change set is shared by
/// `implementer/implement` and `repairer/repair`; the first canonical entry is
/// returned and both entries carry the same generated schema and digest.
pub fn contract_by_schema_id(schema_id: &str) -> Option<&'static OutputContract> {
    registry()
        .ok()?
        .contracts
        .iter()
        .find(|contract| contract.schema_id == schema_id)
}

/// Every `(role, action)` contract that uses one exact schema id.
pub fn contracts_for_schema_id(schema_id: &str) -> Vec<&'static OutputContract> {
    registry()
        .map(|registry| {
            registry
                .contracts
                .iter()
                .filter(|contract| contract.schema_id == schema_id)
                .collect()
        })
        .unwrap_or_default()
}

/// Fallible SHA-256 of the exact serialized schema value.
pub fn try_schema_sha256(schema: &Value) -> Result<String, OutputContractError> {
    let bytes = serde_json::to_vec(schema).map_err(|error| OutputContractError::Encoding {
        detail: error.to_string(),
    })?;
    Ok(sha256_hex(&bytes))
}

/// SHA-256 of the exact serialized schema value.
///
/// Serialization of a `serde_json::Value` only fails for pathological nesting
/// limits; in that case an empty digest is returned so every equality check
/// fails closed instead of panicking in a production path.
pub fn schema_sha256(schema: &Value) -> String {
    try_schema_sha256(schema).unwrap_or_default()
}

/// Exact JSON Schema text for a canonical action, for prompt assembly.
pub fn schema_text(role: &str, action: &str) -> Result<String, OutputContractError> {
    contract(role, action)
        .ok_or_else(|| OutputContractError::UnknownContract {
            role: role.to_owned(),
            action: action.to_owned(),
        })?
        .schema_text()
}

/// Strictly decode raw model output for `(role, action)`: valid JSON, exact
/// generated schema, `deny_unknown_fields` typed decoder and deterministic
/// domain validation. Any failure returns code `AGENT_OUTPUT_INVALID`.
pub fn decode_output(role: &str, action: &str, raw: &[u8]) -> Result<Value, OutputContractError> {
    let contract = contract(role, action).ok_or_else(|| OutputContractError::UnknownContract {
        role: role.to_owned(),
        action: action.to_owned(),
    })?;
    decode_contract_value(contract, raw)
}

/// Strictly decode raw model output for one registered schema id.
pub fn decode_output_by_schema(schema_id: &str, raw: &[u8]) -> Result<Value, OutputContractError> {
    let contract =
        contract_by_schema_id(schema_id).ok_or_else(|| OutputContractError::UnknownSchema {
            schema_id: schema_id.to_owned(),
        })?;
    decode_contract_value(contract, raw)
}

/// Decode the registered contract and deserialize it into an existing typed
/// model. The typed decode is still strict because `decode_output` already ran
/// the generated schema and `deny_unknown_fields` decoder.
pub fn decode_typed<T: serde::de::DeserializeOwned>(
    role: &str,
    action: &str,
    raw: &[u8],
) -> Result<T, OutputContractError> {
    let contract = contract(role, action).ok_or_else(|| OutputContractError::UnknownContract {
        role: role.to_owned(),
        action: action.to_owned(),
    })?;
    let value = decode_contract_value(contract, raw)?;
    serde_json::from_value(value).map_err(|error| OutputContractError::Schema {
        schema_id: contract.schema_id,
        detail: error.to_string(),
    })
}

/// Validate and encode a typed value against its registered contract. The
/// resulting bytes are guaranteed to pass `decode_output`.
pub fn encode_output<T: Serialize>(
    role: &str,
    action: &str,
    value: &T,
) -> Result<Vec<u8>, OutputContractError> {
    let contract = contract(role, action).ok_or_else(|| OutputContractError::UnknownContract {
        role: role.to_owned(),
        action: action.to_owned(),
    })?;
    let raw = serde_json::to_vec(value).map_err(|error| OutputContractError::Encoding {
        detail: error.to_string(),
    })?;
    decode_contract_value(contract, &raw)?;
    Ok(raw)
}

fn decode_contract_value(
    contract: &OutputContract,
    raw: &[u8],
) -> Result<Value, OutputContractError> {
    if raw.is_empty() {
        return Err(OutputContractError::Json {
            detail: "empty model output".into(),
        });
    }
    let value: Value = serde_json::from_slice(raw).map_err(|error| OutputContractError::Json {
        detail: error.to_string(),
    })?;
    let validator = jsonschema::validator_for(&contract.schema).map_err(|error| {
        OutputContractError::UnsupportedSchema {
            schema_id: contract.schema_id,
            detail: format!("schema is not a valid JSON Schema: {error}"),
        }
    })?;
    validator
        .validate(&value)
        .map_err(|error| OutputContractError::Schema {
            schema_id: contract.schema_id,
            detail: error.to_string(),
        })?;
    let decoder = registry()
        .map_err(|error| OutputContractError::Encoding {
            detail: format!("output contract registry unavailable: {error}"),
        })?
        .decoders
        .get(contract.schema_id)
        .ok_or(OutputContractError::UnknownSchema {
            schema_id: contract.schema_id.to_owned(),
        })?;
    decoder(&value, contract)?;
    Ok(value)
}

/// Conservative provider compatibility gate for the JSON Schema subset sent to
/// OpenAI-compatible upstreams and the Codex/OpenCode adapters. Fails closed on
/// any keyword not explicitly classified.
pub fn validate_schema_for_provider(schema: &Value) -> Result<(), String> {
    const ALLOWED: &[&str] = &[
        "$schema",
        "$defs",
        "$ref",
        "title",
        "description",
        "default",
        "examples",
        "deprecated",
        "readOnly",
        "writeOnly",
        "type",
        "properties",
        "required",
        "additionalProperties",
        "items",
        "prefixItems",
        "anyOf",
        "oneOf",
        "allOf",
        "enum",
        "const",
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "minLength",
        "maxLength",
        "pattern",
        "minItems",
        "maxItems",
        "uniqueItems",
        "format",
    ];
    visit_schema_for_provider(schema, ALLOWED)
}

fn visit_schema_for_provider(schema: &Value, allowed: &[&str]) -> Result<(), String> {
    let Some(object) = schema.as_object() else {
        return Ok(());
    };
    for (key, value) in object {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("keyword {key:?}"));
        }
        match key.as_str() {
            "properties" | "$defs" => {
                let Some(map) = value.as_object() else {
                    return Err(format!("{key} must be an object"));
                };
                for nested in map.values() {
                    visit_schema_for_provider(nested, allowed)?;
                }
            }
            "items" | "additionalProperties" | "not" => visit_schema_for_provider(value, allowed)?,
            "prefixItems" | "anyOf" | "oneOf" | "allOf" => {
                let Some(items) = value.as_array() else {
                    return Err(format!("{key} must be an array"));
                };
                for nested in items {
                    visit_schema_for_provider(nested, allowed)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn decode_typed_value<T: serde::de::DeserializeOwned>(
    value: &Value,
    contract: &OutputContract,
) -> Result<T, OutputContractError> {
    serde_json::from_value(value.clone()).map_err(|error| OutputContractError::Schema {
        schema_id: contract.schema_id,
        detail: error.to_string(),
    })
}

fn domain_err(schema_id: &'static str, detail: impl Into<String>) -> OutputContractError {
    OutputContractError::Domain {
        schema_id,
        detail: detail.into(),
    }
}

fn decode_routing(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let model: LeadRouteOutput = decode_typed_value(value, contract)?;
    validate_routing_domain(&model, contract)
}

fn validate_routing_domain(
    model: &LeadRouteOutput,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let schema_id = contract.schema_id;
    if model.schema != contract.schema_id {
        return Err(domain_err(schema_id, "schema literal is not exact"));
    }
    bounded_identifier("campaignId", &model.campaign_id, 128)
        .map_err(|detail| domain_err(schema_id, detail))?;
    bounded_identifier("operationId", &model.operation_id, 128)
        .map_err(|detail| domain_err(schema_id, detail))?;
    bounded_text("reason", &model.reason, 1, 2000, true)
        .map_err(|detail| domain_err(schema_id, detail))?;
    if model.confidence > 100 {
        return Err(domain_err(schema_id, "confidence exceeds 100"));
    }
    match model.next_role.as_str() {
        "owner" => {
            if !model.escalate_to_owner || model.task != LeadRouteTask::Route {
                return Err(domain_err(
                    schema_id,
                    "owner escalation requires escalateToOwner=true and task=route",
                ));
            }
        }
        "none" => {
            if model.escalate_to_owner {
                return Err(domain_err(
                    schema_id,
                    "a no-transition decision cannot escalate to the owner",
                ));
            }
        }
        role => {
            if !LEAD_ROUTE_TARGETS.contains(&role) {
                return Err(domain_err(
                    schema_id,
                    format!("nextRole {role:?} is not a canonical model role or owner/none"),
                ));
            }
            if model.escalate_to_owner {
                return Err(domain_err(schema_id, "escalation target must be owner"));
            }
            if !route_task_allows(model.task, role) {
                return Err(domain_err(
                    schema_id,
                    format!("task {:?} cannot route to role {role:?}", model.task),
                ));
            }
            let _: HandoffTask = model.task.into();
        }
    }
    Ok(())
}

fn route_task_allows(task: LeadRouteTask, role: &str) -> bool {
    match task {
        LeadRouteTask::Route => LEAD_ROUTE_TARGETS.contains(&role),
        LeadRouteTask::Triage => role == "triage",
        LeadRouteTask::Plan => role == "planner",
        LeadRouteTask::Specify => role == "spec_manager",
        LeadRouteTask::Explore => role == "explorer",
        LeadRouteTask::Research => role == "librarian",
        LeadRouteTask::Implement => role == "implementer",
        LeadRouteTask::Repair => role == "repairer",
        LeadRouteTask::Review => role == "reviewer",
        LeadRouteTask::Supervise => role == "operation_manager",
    }
}

fn decode_triage(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let model: AgenticTriageModel = decode_typed_value(value, contract)?;
    validate_triage_domain(&model).map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_triage_domain(model: &AgenticTriageModel) -> Result<(), String> {
    let bounded_list = |label: &str, values: &[String], max_items: usize, max_chars: usize| {
        if values.len() > max_items {
            return Err(format!("{label} exceeds {max_items} entries"));
        }
        for value in values {
            bounded_text(label, value, 1, max_chars, true)?;
        }
        Ok::<(), String>(())
    };
    bounded_list("files", &model.files, 64, 1_000)?;
    bounded_list("domains", &model.domains, 32, 256)?;
    bounded_list("skillNeeds", &model.skill_needs, 32, 256)?;
    bounded_list("unknowns", &model.unknowns, 64, 1_000)?;
    if !model.risk.is_empty() {
        bounded_text("risk", &model.risk, 1, 64, true)?;
    }
    if let Some(units) = model.expected_work_units
        && (units == 0 || units > 24)
    {
        return Err("expectedWorkUnits must be within 1..=24".into());
    }
    let stack = &model.stack;
    for (label, values) in [
        ("stack.languages", &stack.languages),
        ("stack.frameworks", &stack.frameworks),
        ("stack.runtimes", &stack.runtimes),
        ("stack.packageManagers", &stack.package_managers),
        ("stack.buildTools", &stack.build_tools),
        ("stack.data", &stack.data),
        ("stack.testFrameworks", &stack.test_frameworks),
        ("stack.browser", &stack.browser),
        ("stack.infra", &stack.infra),
        ("stack.securitySensitive", &stack.security_sensitive),
        ("stack.conventions", &stack.conventions),
        ("stack.evidenceRefs", &stack.evidence_refs),
        ("stack.unknowns", &stack.unknowns),
    ] {
        bounded_list(label, values, 32, 256)?;
    }
    if stack.confidence.len() > 32 || stack.confidence.chars().any(char::is_control) {
        return Err("stack.confidence must be bounded and control-free".into());
    }
    Ok(())
}

fn decode_work_graph(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let model: PlannerWorkGraphModel = decode_typed_value(value, contract)?;
    validate_planner_work_graph_domain(&model)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_planner_work_graph_domain(model: &PlannerWorkGraphModel) -> Result<(), String> {
    validate_work_graph_domain(&model.graph())?;
    model
        .review_plan
        .validate_structure()
        .map_err(|error| format!("reviewPlan: {error}"))?;
    Ok(())
}

fn validate_work_graph_domain(model: &WorkGraphModel) -> Result<(), String> {
    crate::agentic::validate_work_graph(model, &[])?;
    if model.assumptions.len() > 64 || model.risks.len() > 64 {
        return Err("work graph assumptions/risks exceed their bound".into());
    }
    for value in model.assumptions.iter().chain(model.risks.iter()) {
        bounded_text("work graph note", value, 1, 2_000, true)?;
    }
    Ok(())
}

fn decode_plan_consistency(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: PlanConsistencyModel = decode_typed_value(value, contract)?;
    validate_plan_consistency_domain(&model, contract)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_plan_consistency_domain(
    model: &PlanConsistencyModel,
    contract: &OutputContract,
) -> Result<(), String> {
    if model.schema != contract.schema_id {
        return Err("schema literal is not exact".into());
    }
    if model.spec_revision == 0 || model.work_graph_revision == 0 {
        return Err("specRevision and workGraphRevision must be positive".into());
    }
    bounded_text("summary", &model.summary, 1, 4_000, true)?;
    if model.issues.len() > MAX_PLAN_CONSISTENCY_ISSUES {
        return Err("plan consistency issues exceed their bound".into());
    }
    if model.evidence_refs.len() > MAX_PLAN_CONSISTENCY_EVIDENCE_REFS {
        return Err("plan consistency evidence refs exceed their bound".into());
    }
    for reference in &model.evidence_refs {
        bounded_text("evidenceRef", reference, 1, 512, false)?;
    }
    let mut ids = BTreeSet::new();
    let mut has_blocking = false;
    for issue in &model.issues {
        bounded_identifier("issue.id", &issue.id, 64)?;
        if !ids.insert(issue.id.as_str()) {
            return Err("plan consistency issue ids must be unique".into());
        }
        bounded_text("issue.message", &issue.message, 1, 2_000, true)?;
        if let Some(unit) = &issue.work_unit_id {
            bounded_identifier("issue.workUnitId", unit, 128)?;
        }
        if let Some(requirement) = &issue.requirement_id {
            bounded_identifier("issue.requirementId", requirement, 128)?;
        }
        if issue.evidence_refs.is_empty() || issue.evidence_refs.len() > 16 {
            return Err("every issue must cite 1..=16 evidence refs".into());
        }
        for reference in &issue.evidence_refs {
            bounded_text("issue.evidenceRef", reference, 1, 512, false)?;
        }
        if matches!(
            issue.severity,
            ReviewSeverity::Blocking | ReviewSeverity::Critical
        ) {
            has_blocking = true;
        }
    }
    match model.verdict {
        PlanConsistencyVerdict::Consistent => {
            if has_blocking {
                return Err("a consistent verdict cannot carry a blocking issue".into());
            }
        }
        PlanConsistencyVerdict::Inconsistent => {
            if model.issues.is_empty() {
                return Err("an inconsistent verdict requires at least one issue".into());
            }
        }
    }
    Ok(())
}

fn decode_stack_architecture(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: StackSelectionModel = decode_typed_value(value, contract)?;
    validate_stack_architecture_domain(&model)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_stack_architecture_domain(model: &StackSelectionModel) -> Result<(), String> {
    bounded_stack_identifier("language", &model.language)?;
    bounded_stack_identifier("framework", &model.framework)?;
    if !model.option_id.is_empty() {
        bounded_stack_identifier("optionId", &model.option_id)?;
    }
    bounded_text("rationale", &model.rationale, 1, 500, true)?;
    model
        .environment_proposal
        .validate()
        .map_err(|error| format!("environment proposal: {}", error.message))?;
    let proposal = &model.environment_proposal;
    if proposal.toolchains.is_empty() && proposal.packages.is_empty() {
        return Err("the selection must name at least one toolchain or package".into());
    }
    if proposal.commands.is_empty() {
        return Err(
            "the selection must provide build/test/lint/format/typecheck/run commands".into(),
        );
    }
    if proposal.packages.iter().any(|package| package.unfree) {
        return Err("a stack selection cannot include an unfree package".into());
    }
    Ok(())
}

fn bounded_stack_identifier(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.chars().count() > 64 {
        return Err(format!("{label} must be 1..=64 characters"));
    }
    if !value.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '+' | '#')
    }) {
        return Err(format!(
            "{label} contains characters outside the identifier set"
        ));
    }
    Ok(())
}

fn decode_environment_review(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: EnvironmentLeadReviewModel = decode_typed_value(value, contract)?;
    validate_environment_review_domain(&model)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_environment_review_domain(model: &EnvironmentLeadReviewModel) -> Result<(), String> {
    if model.schema_version != ENVIRONMENT_SCHEMA_VERSION {
        return Err("unsupported environment review schema version".into());
    }
    bounded_identifier("requestId", &model.request_id, 256)?;
    bounded_identifier("actionId", &model.action_id, 256)?;
    if !is_sha256(&model.plan_sha256) {
        return Err("planSha256 must be 64 lowercase hex characters".into());
    }
    if model.plan_revision == 0 {
        return Err("planRevision must be positive".into());
    }
    if !matches!(model.risk_class.as_str(), "R0" | "R1" | "R2" | "R3") {
        return Err("riskClass must be R0, R1, R2 or R3".into());
    }
    if model.rationale.trim().chars().count() < 8 {
        return Err("rationale must be at least 8 characters".into());
    }
    bounded_text("rationale", &model.rationale, 8, 4_000, true)?;
    if model.constraints.len() > 16 {
        return Err("constraints exceed 16 entries".into());
    }
    for constraint in &model.constraints {
        bounded_text("constraint", constraint, 1, 500, true)?;
    }
    Ok(())
}

fn decode_spec_draft(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let model: SpecDraftModel = decode_typed_value(value, contract)?;
    validate_spec_draft_domain(&model).map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_spec_draft_domain(model: &SpecDraftModel) -> Result<(), String> {
    crate::agentic::compile_spec(model, 1)?;
    if model.assumptions.len() > 64 || model.risks.len() > 64 {
        return Err("spec assumptions/risks exceed their bound".into());
    }
    for value in model.assumptions.iter().chain(model.risks.iter()) {
        bounded_text("spec note", value, 1, 2_000, true)?;
    }
    for requirement in &model.requirements {
        bounded_identifier("workUnitId", &requirement.work_unit_id, 128)?;
    }
    Ok(())
}

fn decode_evidence_pack(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: EvidencePackOutput = decode_typed_value(value, contract)?;
    let raw = serde_json::to_string(&model).map_err(|error| OutputContractError::Encoding {
        detail: error.to_string(),
    })?;
    crate::agent_runtime::discovery::validate_evidence_pack_for_verdict(&raw, &[], &[])
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn decode_knowledge_pack(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: KnowledgePackOutput = decode_typed_value(value, contract)?;
    let raw = serde_json::to_string(&model).map_err(|error| OutputContractError::Encoding {
        detail: error.to_string(),
    })?;
    crate::agent_runtime::discovery::validate_knowledge_pack_for_verdict(&raw)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn decode_skill_proposal(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: SkillProposal = decode_typed_value(value, contract)?;
    validate_skill_proposal_domain(&model).map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_skill_proposal_domain(model: &SkillProposal) -> Result<(), String> {
    if model.schema != SCHEMA_SKILL_PROPOSAL {
        return Err("schema literal is not factory.skill_proposal.v1".into());
    }
    if !valid_slug(&model.skill_id) {
        return Err("skillId must be a lowercase slug (1..=64 characters)".into());
    }
    bounded_identifier("capability", &model.capability, 120)?;
    bounded_text("name", &model.name, 1, 120, false)?;
    bounded_text("description", &model.description, 1, 2_000, true)?;
    no_secret("name", &model.name)?;
    no_secret("description", &model.description)?;

    if model.compatibility.languages.is_empty()
        || model.compatibility.languages.len() > 16
        || model.compatibility.frameworks.len() > 16
        || model.compatibility.versions.len() > 16
    {
        return Err("compatibility lists exceed their bounds".into());
    }
    for value in model
        .compatibility
        .languages
        .iter()
        .chain(model.compatibility.frameworks.iter())
        .chain(model.compatibility.versions.iter())
    {
        bounded_text("compatibility entry", value, 1, 120, false)?;
        no_secret("compatibility entry", value)?;
    }

    let sections = &model.sections;
    bounded_text("sections.purpose", &sections.purpose, 1, 4_000, true)?;
    no_secret("sections.purpose", &sections.purpose)?;
    let section_lists = [
        ("sections.bestPractices", &sections.best_practices),
        ("sections.antiPatterns", &sections.anti_patterns),
        ("sections.securityNotes", &sections.security_notes),
        ("sections.deprecations", &sections.deprecations),
        ("sections.verification", &sections.verification),
    ];
    for (label, values) in section_lists {
        if values.len() > MAX_SKILL_LIST_ITEMS {
            return Err(format!("{label} exceeds {MAX_SKILL_LIST_ITEMS} entries"));
        }
        for value in values {
            bounded_text(label, value, 1, 1_000, true)?;
            no_secret(label, value)?;
        }
    }
    if sections.best_practices.is_empty() {
        return Err("sections.bestPractices must not be empty".into());
    }

    if model.source_refs.is_empty() || model.source_refs.len() > MAX_SKILL_SOURCE_REFS {
        return Err(format!(
            "sourceRefs must contain 1..={MAX_SKILL_SOURCE_REFS} exact references"
        ));
    }
    let mut sources = BTreeSet::new();
    for source in &model.source_refs {
        bounded_identifier("sourceRef", &source.source_ref, 256)?;
        if !is_sha256(&source.sha256) {
            return Err("sourceRef sha256 must be 64 lowercase hex characters".into());
        }
        if !sources.insert((source.source_ref.as_str(), source.sha256.as_str())) {
            return Err("sourceRefs must be unique".into());
        }
    }
    if !valid_license_identifier(&model.license) {
        return Err("license must be a concrete expression within 200 characters".into());
    }
    if !valid_rfc3339(&model.review_after) {
        return Err("reviewAfter must be RFC 3339".into());
    }
    if !is_sha256(&model.content_sha256) {
        return Err("contentSha256 must be 64 lowercase hex characters".into());
    }
    if model.canonical_content_sha256() != model.content_sha256 {
        return Err("contentSha256 does not match the canonical proposal content".into());
    }
    if let Some(supersedes) = &model.supersedes_revision_id {
        bounded_identifier("supersedesRevisionId", supersedes, 128)?;
    }
    Ok(())
}

fn valid_license_identifier(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 200
        && !trimmed.eq_ignore_ascii_case("unknown")
        && !trimmed.eq_ignore_ascii_case("none")
        && trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, '-' | '.' | '+' | '(' | ')' | ' ')
        })
}

fn decode_license_review(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let model: LicenseDecisionReview = decode_typed_value(value, contract)?;
    validate_license_review_domain(&model).map_err(|detail| domain_err(contract.schema_id, detail))
}

pub(crate) fn validate_license_review_domain(review: &LicenseDecisionReview) -> Result<(), String> {
    if !matches!(
        review.decision.as_str(),
        "ACCEPT" | "NEEDS_EVIDENCE" | "DENY"
    ) || review.pin.trim().is_empty()
        || review.name.trim().is_empty()
        || review.version.trim().is_empty()
        || review.output_drv_path.trim().is_empty()
        || review.output_store_path.trim().is_empty()
        || review.output_nar_hash.trim().is_empty()
        || review.source_drv_path.trim().is_empty()
        || review.source_store_path.trim().is_empty()
        || review.source_output_hash.trim().is_empty()
        || review.license_expression.trim().is_empty()
        || review.selected_branch.trim().is_empty()
        || review.use_context.trim().is_empty()
        || !review.request_sha256.is_empty()
        || !review.response_sha256.is_empty()
    {
        return Err("licence evidence review has invalid or Core-owned fields".into());
    }
    let mut docs = BTreeSet::new();
    for document in &review.documentation {
        if document.path.trim().is_empty()
            || document.license.trim().is_empty()
            || document.output_sha256.trim().is_empty()
            || document.license_text_path.trim().is_empty()
            || !docs.insert((document.path.as_str(), document.license.as_str()))
        {
            return Err("licence evidence documentation is incomplete or duplicated".into());
        }
    }
    Ok(())
}

fn decode_change_set(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let model: ChangeSetModel = decode_typed_value(value, contract)?;
    validate_change_set_domain(&model).map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_change_set_domain(model: &ChangeSetModel) -> Result<(), String> {
    if model.schema != SCHEMA_CHANGE_SET {
        return Err("schema literal is not factory.change_set.v1".into());
    }
    bounded_identifier("workUnitId", &model.work_unit_id, 128)?;
    if !is_git_object_id(&model.base_sha) {
        return Err("baseSha must be a 40-character lowercase Git object id".into());
    }
    if model.candidate_ordinal == 0 {
        return Err("candidateOrdinal must be positive".into());
    }
    if let Some(parent) = &model.parent_candidate_sha
        && !is_git_object_id(parent)
    {
        return Err("parentCandidateSha must be a 40-character lowercase Git object id".into());
    }
    if let Some(packet) = &model.repair_packet_id {
        bounded_identifier("repairPacketId", packet, 128)?;
    }
    if model.changes.is_empty() || model.changes.len() > 128 {
        return Err("changes must contain 1..=128 entries".into());
    }
    let mut paths = BTreeSet::new();
    for change in &model.changes {
        if !is_safe_relative_path(&change.path) || change.path.chars().count() > 1_000 {
            return Err(format!("change path {:?} is not safe", change.path));
        }
        if !paths.insert(change.path.as_str()) {
            return Err(format!("change path {:?} is duplicated", change.path));
        }
        if change.content.len() > 256 * 1024 {
            return Err(format!(
                "change path {:?} content is too large",
                change.path
            ));
        }
        match change.change {
            crate::agent_runtime::implementation::ChangeKind::Delete
                if !change.content.is_empty() =>
            {
                return Err(format!(
                    "deleted path {:?} must not carry content",
                    change.path
                ));
            }
            crate::agent_runtime::implementation::ChangeKind::Add
            | crate::agent_runtime::implementation::ChangeKind::Modify
                if change.content.is_empty() =>
            {
                return Err(format!("changed path {:?} must carry content", change.path));
            }
            _ => {}
        }
    }
    if model.summary.trim().is_empty() || model.summary.chars().count() > 8_000 {
        return Err("summary must be non-empty and at most 8000 characters".into());
    }
    validate_change_commands("tests", &model.tests)?;
    validate_change_commands("commands", &model.commands)?;
    Ok(())
}

fn validate_change_commands(
    label: &str,
    commands: &[crate::agent_runtime::implementation::ChangeSetCommand],
) -> Result<(), String> {
    if commands.is_empty() || commands.len() > 32 {
        return Err(format!("{label} must contain 1..=32 entries"));
    }
    let mut seen = BTreeSet::new();
    for entry in commands {
        if entry.command.trim().is_empty()
            || entry.command.trim() != entry.command
            || entry.command.chars().count() > 1_024
            || entry.command.chars().any(char::is_control)
        {
            return Err(format!("a declared {label} command is invalid"));
        }
        if entry.description.trim().is_empty()
            || entry.description.chars().count() > 1_024
            || entry.description.chars().any(char::is_control)
        {
            return Err(format!("a declared {label} description is invalid"));
        }
        if !seen.insert(entry.command.as_str()) {
            return Err(format!("a declared {label} command is duplicated"));
        }
    }
    Ok(())
}

fn decode_review_receipt(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let receipt: ReviewReceipt = decode_typed_value(value, contract)?;
    receipt
        .validate()
        .map_err(|error| domain_err(contract.schema_id, error.to_string()))
}

fn decode_combined_review(
    value: &Value,
    contract: &OutputContract,
) -> Result<(), OutputContractError> {
    let receipt: CombinedReviewReceipt = decode_typed_value(value, contract)?;
    validate_combined_review_domain(&receipt, contract)
        .map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_combined_review_domain(
    receipt: &CombinedReviewReceipt,
    contract: &OutputContract,
) -> Result<(), String> {
    if receipt.schema != contract.schema_id {
        return Err("schema literal is not factory.combined_review_receipt.v1".into());
    }
    if receipt.schema_sha256 != contract.schema_sha256 {
        return Err("schemaSha256 does not match the registered contract schema".into());
    }
    for (label, value) in [
        ("receiptId", receipt.receipt_id.as_str()),
        ("campaignId", receipt.campaign_id.as_str()),
        ("operationId", receipt.operation_id.as_str()),
        ("reviewerSessionId", receipt.reviewer_session_id.as_str()),
        (
            "reviewerPrincipalId",
            receipt.reviewer_principal_id.as_str(),
        ),
    ] {
        bounded_identifier(label, value, MAX_CONTRACT_IDENTIFIER_CHARS)?;
    }
    if receipt.reviewer_mode != ReviewMode::Combined {
        return Err("a combined review receipt must declare mode COMBINED".into());
    }
    if receipt.specializations.is_empty()
        || receipt.specializations.len() > MAX_COMBINED_REVIEW_SPECIALIZATIONS
    {
        return Err("specializations must contain 1..=6 reviewer specializations".into());
    }
    let mut specializations = BTreeSet::new();
    for specialization in &receipt.specializations {
        if !specializations.insert(*specialization) {
            return Err("specializations must be unique".into());
        }
    }
    if !is_git_object_id(&receipt.candidate_sha) {
        return Err("candidateSha must be a 40-character lowercase Git object id".into());
    }
    if receipt.spec_revision == 0 || receipt.work_graph_revision == 0 {
        return Err("specRevision and workGraphRevision must be positive".into());
    }
    bounded_identifier("route.provider", &receipt.route.provider, 64)?;
    bounded_identifier("route.model", &receipt.route.model, 200)?;
    if receipt.route.route_revision == 0 {
        return Err("route.routeRevision must be positive".into());
    }
    if !is_sha256(&receipt.bundle_sha256) {
        return Err("bundleSha256 must be 64 lowercase hex characters".into());
    }
    if receipt.evidence_refs.is_empty() || receipt.evidence_refs.len() > 32 {
        return Err("a review receipt requires 1..=32 evidence references".into());
    }
    let mut receipt_evidence = BTreeSet::new();
    for reference in &receipt.evidence_refs {
        validate_review_evidence_ref(reference)?;
        receipt_evidence.insert((reference.reference.as_str(), reference.sha256.as_str()));
    }
    if receipt.findings.len() > 32 {
        return Err("the review finding count exceeds its bound".into());
    }
    let mut ids = BTreeSet::new();
    for finding in &receipt.findings {
        bounded_identifier("findingId", &finding.id, 64)?;
        bounded_text("finding.message", &finding.message, 1, 2_000, true)?;
        no_secret("finding.message", &finding.message)?;
        if !ids.insert(finding.id.as_str()) {
            return Err("review finding ids must be unique".into());
        }
        if finding.evidence_refs.is_empty() || finding.evidence_refs.len() > 16 {
            return Err("every review finding requires 1..=16 evidence references".into());
        }
        for reference in &finding.evidence_refs {
            validate_review_evidence_ref(reference)?;
            if !receipt_evidence
                .contains(&(reference.reference.as_str(), reference.sha256.as_str()))
            {
                return Err(
                    "a finding evidence reference is not in the receipt evidence list".into(),
                );
            }
        }
    }
    let open = receipt
        .findings
        .iter()
        .any(|finding| finding.status == FindingStatus::Open);
    match receipt.result {
        ReviewResult::Pass => {
            if receipt.evidence != ReviewEvidence::Executed {
                return Err("a PASS review requires EXECUTED evidence".into());
            }
            if open {
                return Err("a PASS review cannot carry an open finding".into());
            }
        }
        ReviewResult::ChangesRequested => {
            if !open {
                return Err("CHANGES_REQUESTED requires at least one open finding".into());
            }
        }
        ReviewResult::NotTested => {}
    }
    Ok(())
}

fn validate_review_evidence_ref(reference: &ReviewEvidenceRef) -> Result<(), String> {
    bounded_identifier(
        "evidenceRef",
        &reference.reference,
        MAX_CONTRACT_IDENTIFIER_CHARS,
    )?;
    if !is_sha256(&reference.sha256) {
        return Err("evidenceRef sha256 must be 64 lowercase hex characters".into());
    }
    Ok(())
}

fn decode_supervision(value: &Value, contract: &OutputContract) -> Result<(), OutputContractError> {
    let output: SupervisorModelOutput = decode_typed_value(value, contract)?;
    validate_supervision_domain(&output).map_err(|detail| domain_err(contract.schema_id, detail))
}

fn validate_supervision_domain(output: &SupervisorModelOutput) -> Result<(), String> {
    let finding = &output.finding;
    if finding.schema != SCHEMA_SUPERVISION_FINDING {
        return Err("finding schema literal is not factory.supervision_finding.v1".into());
    }
    bounded_identifier(
        "findingId",
        &finding.finding_id,
        MAX_CONTRACT_IDENTIFIER_CHARS,
    )?;
    bounded_identifier(
        "campaignId",
        &finding.campaign_id,
        MAX_CONTRACT_IDENTIFIER_CHARS,
    )?;
    bounded_identifier(
        "operationId",
        &finding.operation_id,
        MAX_CONTRACT_IDENTIFIER_CHARS,
    )?;
    bounded_identifier(
        "supervisorSessionId",
        &finding.supervisor_session_id,
        MAX_CONTRACT_IDENTIFIER_CHARS,
    )?;
    bounded_text("finding.summary", &finding.summary, 1, 4_096, true)?;
    bounded_text("finding.hypothesis", &finding.hypothesis, 1, 4_096, true)?;
    if finding.confidence > 100 {
        return Err("finding confidence exceeds 100".into());
    }
    if finding.evidence_refs.is_empty() || finding.evidence_refs.len() > 8 {
        return Err("a supervision finding requires 1..=8 evidence refs".into());
    }
    validate_supervision_evidence(&finding.evidence_refs)?;
    if let Some(proposal) = &output.proposal {
        if proposal.schema != SCHEMA_INTERVENTION_PROPOSAL {
            return Err("proposal schema literal is not factory.intervention_proposal.v1".into());
        }
        bounded_identifier(
            "proposalId",
            &proposal.proposal_id,
            MAX_CONTRACT_IDENTIFIER_CHARS,
        )?;
        if proposal.finding_id != finding.finding_id {
            return Err("proposal findingId does not match the finding".into());
        }
        bounded_text("proposal.reason", &proposal.reason, 1, 4_096, true)?;
        bounded_text(
            "proposal.expectedEffect",
            &proposal.expected_effect,
            1,
            4_096,
            true,
        )?;
        bounded_identifier(
            "proposal.idempotencyKey",
            &proposal.idempotency_key,
            MAX_CONTRACT_IDENTIFIER_CHARS,
        )?;
        if proposal.evidence_refs.is_empty() || proposal.evidence_refs.len() > 8 {
            return Err("an intervention proposal requires 1..=8 evidence refs".into());
        }
        validate_supervision_evidence(&proposal.evidence_refs)?;
        if !valid_intervention_target(&proposal.target_role) {
            return Err("proposal targetRole is not canonical".into());
        }
        if proposal.decision == crate::agent_runtime::supervisor::InterventionDecision::Replan
            && proposal.target_role != "planner"
        {
            return Err("REPLAN must target planner".into());
        }
        if matches!(
            proposal.decision,
            crate::agent_runtime::supervisor::InterventionDecision::Escalate
                | crate::agent_runtime::supervisor::InterventionDecision::Abort
        ) && proposal.target_role != "owner"
        {
            return Err("ESCALATE and ABORT must target owner".into());
        }
        if proposal.decision.requires_owner() && !proposal.requires_owner {
            return Err("ESCALATE and ABORT always require the Owner".into());
        }
        if !valid_rfc3339(&proposal.expires_at) {
            return Err("proposal expiresAt must be RFC 3339".into());
        }
        if !valid_rfc3339(&proposal.created_at) {
            return Err("proposal createdAt must be RFC 3339".into());
        }
    }
    Ok(())
}

fn validate_supervision_evidence(
    evidence: &[crate::agent_runtime::supervisor::SupervisionEvidence],
) -> Result<(), String> {
    for entry in evidence {
        bounded_identifier("evidenceRef", &entry.r#ref, MAX_CONTRACT_IDENTIFIER_CHARS)?;
        if !is_sha256(&entry.sha256) {
            return Err("evidenceRef sha256 must be 64 lowercase hex characters".into());
        }
    }
    Ok(())
}

fn valid_intervention_target(role: &str) -> bool {
    matches!(role, "owner" | "none") || CANONICAL_MODEL_ROLES.contains(&role)
}

fn valid_rfc3339(value: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(value).is_ok()
}

fn valid_slug(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
}

fn bounded_identifier(label: &str, value: &str, max_chars: usize) -> Result<(), String> {
    if value.trim().is_empty()
        || value.trim() != value
        || value.chars().count() > max_chars
        || value.chars().any(char::is_control)
    {
        return Err(format!(
            "{label} must be a non-empty trimmed identifier of at most {max_chars} characters"
        ));
    }
    Ok(())
}

fn bounded_text(
    label: &str,
    value: &str,
    min_chars: usize,
    max_chars: usize,
    allow_newlines: bool,
) -> Result<(), String> {
    let count = value.chars().count();
    if value.trim().is_empty() || count < min_chars || count > max_chars {
        return Err(format!(
            "{label} must be {min_chars}..={max_chars} non-empty characters"
        ));
    }
    let invalid_control = value.chars().any(|character| {
        if allow_newlines && matches!(character, '\n' | '\r' | '\t') {
            false
        } else {
            character.is_control()
        }
    });
    if invalid_control {
        return Err(format!("{label} contains a control character"));
    }
    Ok(())
}

fn no_secret(label: &str, value: &str) -> Result<(), String> {
    if crate::environment_builder::util::redact(value) != value {
        return Err(format!("{label} contains secret-shaped material"));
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

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::implementation::{ChangeKind, ChangeSetCommand, ChangeSetFile};
    use crate::agent_runtime::supervisor::{
        InterventionDecision, InterventionProposal, SupervisionCategory, SupervisionEvidence,
        SupervisionFinding, SupervisionSeverity, SupervisionTrigger,
    };
    use crate::agentic::{Assurance, ChangeRoute};
    use crate::agentic::{PlannedWorkUnit, RequestKind, StackProfile};

    fn contract_for(schema_id: &str) -> &'static OutputContract {
        contract_by_schema_id(schema_id).unwrap()
    }

    fn valid_routing() -> Value {
        serde_json::json!({
            "schema": SCHEMA_ROUTING_DECISION,
            "campaignId": "campaign-1",
            "operationId": "operation-1",
            "nextRole": "triage",
            "task": "triage",
            "reason": "classification is not yet recorded",
            "escalateToOwner": false,
            "confidence": 100
        })
    }

    fn valid_skill_proposal() -> SkillProposal {
        let mut proposal = SkillProposal {
            schema: SCHEMA_SKILL_PROPOSAL.into(),
            skill_id: "rust-testing".into(),
            name: "Rust testing skill".into(),
            description: "Advisory testing guidance derived from official Rust documentation."
                .into(),
            capability: "rust-testing".into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: Vec::new(),
                versions: vec!["1.80.0".into()],
            },
            sections: SkillContentSections {
                purpose: "Use deterministic tests with explicit failure assertions.".into(),
                best_practices: vec!["Assert observable failure behavior.".into()],
                anti_patterns: vec!["Do not rely on network access in unit tests.".into()],
                security_notes: Vec::new(),
                deprecations: Vec::new(),
                verification: vec!["Run cargo test for the target crate.".into()],
            },
            source_refs: vec![SkillSourceRef {
                source_ref: "doc:rust-book/testing".into(),
                sha256: "a".repeat(64),
            }],
            provenance: KnowledgeProvenance::OfficialDocumentation,
            license: "MIT OR Apache-2.0".into(),
            review_after: "2099-01-01T00:00:00Z".into(),
            content_sha256: String::new(),
            supersedes_revision_id: None,
        };
        proposal.content_sha256 = proposal.canonical_content_sha256();
        proposal
    }

    fn valid_change_set() -> ChangeSetModel {
        ChangeSetModel {
            schema: SCHEMA_CHANGE_SET.into(),
            work_unit_id: "unit-1".into(),
            base_sha: "b".repeat(40),
            candidate_ordinal: 1,
            parent_candidate_sha: None,
            repair_packet_id: None,
            changes: vec![ChangeSetFile {
                path: "src/lib.rs".into(),
                change: ChangeKind::Modify,
                content: "// bounded change\n".into(),
            }],
            tests: vec![ChangeSetCommand {
                command: "cargo test".into(),
                description: "run the tests".into(),
            }],
            commands: vec![ChangeSetCommand {
                command: "cargo check".into(),
                description: "type-check the crate".into(),
            }],
            summary: "bounded writer change".into(),
        }
    }

    fn valid_review_plan() -> crate::planning::ReviewPlan {
        crate::planning::ReviewPlan {
            required_specializations: crate::agent_roles::ReviewerSpecialization::ALL
                .into_iter()
                .map(|specialization| crate::planning::ReviewPlanSpecialization {
                    specialization,
                    rationale: format!("review {}", specialization.as_str()),
                    evidence_refs: vec!["spec:1".into()],
                })
                .collect(),
            requested_mode: ReviewMode::Independent,
        }
    }

    fn valid_review_receipt() -> ReviewReceipt {
        let contract = contract_for(SCHEMA_REVIEW_RECEIPT);
        ReviewReceipt {
            schema: SCHEMA_REVIEW_RECEIPT.into(),
            receipt_id: "receipt-1".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_mode: ReviewMode::Independent,
            reviewer_role: ReviewerRole::Functional,
            reviewer_session_id: "session-1".into(),
            reviewer_principal_id: "principal-1".into(),
            candidate_sha: "a".repeat(40),
            spec_revision: 1,
            work_graph_revision: 1,
            route: ReviewRouteEvidence {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                route_revision: 1,
            },
            bundle_sha256: "b".repeat(64),
            schema_sha256: contract.schema_sha256.clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "diff:1".into(),
                sha256: "c".repeat(64),
            }],
            findings: Vec::new(),
        }
    }

    fn valid_combined_receipt(contract: &OutputContract) -> CombinedReviewReceipt {
        CombinedReviewReceipt {
            schema: SCHEMA_COMBINED_REVIEW_RECEIPT.into(),
            receipt_id: "receipt-2".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
            reviewer_mode: ReviewMode::Combined,
            specializations: vec![ReviewerRole::Functional, ReviewerRole::Security],
            reviewer_session_id: "session-2".into(),
            reviewer_principal_id: "principal-2".into(),
            candidate_sha: "a".repeat(40),
            spec_revision: 1,
            work_graph_revision: 1,
            route: ReviewRouteEvidence {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                route_revision: 1,
            },
            bundle_sha256: "b".repeat(64),
            schema_sha256: contract.schema_sha256.clone(),
            result: ReviewResult::Pass,
            evidence: ReviewEvidence::Executed,
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "diff:1".into(),
                sha256: "c".repeat(64),
            }],
            findings: Vec::new(),
        }
    }

    fn valid_supervision() -> SupervisorModelOutput {
        SupervisorModelOutput {
            finding: SupervisionFinding {
                schema: SCHEMA_SUPERVISION_FINDING.into(),
                finding_id: "finding-1".into(),
                campaign_id: "campaign-1".into(),
                operation_id: "operation-1".into(),
                supervisor_session_id: "session-3".into(),
                trigger: SupervisionTrigger::NoProgress,
                category: SupervisionCategory::Loop,
                severity: SupervisionSeverity::Warning,
                summary: "The campaign made no progress across two checkpoints.".into(),
                evidence_refs: vec![SupervisionEvidence {
                    r#ref: "telemetry:1".into(),
                    sha256: "d".repeat(64),
                }],
                observed_metrics: serde_json::json!({"stagnantCheckpoints": 2}),
                hypothesis: "The repair loop is repeating the same failed check.".into(),
                confidence: 80,
                proposed_intervention_id: None,
                created_at: "2026-12-23T00:00:00Z".into(),
            },
            proposal: None,
        }
    }

    fn valid_payload(schema_id: &str) -> Value {
        match schema_id {
            SCHEMA_ROUTING_DECISION => valid_routing(),
            SCHEMA_TRIAGE_DECISION => serde_json::to_value(AgenticTriageModel {
                request_kind: RequestKind::Change,
                route: ChangeRoute::Direct,
                assurance: Assurance::Standard,
                stack: StackProfile::default(),
                files: vec!["src/lib.rs".into()],
                domains: vec!["api".into()],
                risk: "low".into(),
                expected_work_units: Some(1),
                ambiguous: false,
                architecture_uncertainty: false,
                cross_module: false,
                public_contract: false,
                data_or_schema: false,
                security_boundary: false,
                skill_needs: Vec::new(),
                unknowns: Vec::new(),
            })
            .unwrap(),
            SCHEMA_WORK_GRAPH => serde_json::to_value(PlannerWorkGraphModel {
                units: vec![PlannedWorkUnit {
                    id: "unit-1".into(),
                    title: "bounded change".into(),
                    objective: "apply the bounded change".into(),
                    depends_on: Vec::new(),
                    paths: vec!["src/lib.rs".into()],
                    acceptance: vec!["the frozen check passes".into()],
                }],
                assumptions: vec!["the repository is available".into()],
                risks: Vec::new(),
                review_plan: valid_review_plan(),
            })
            .unwrap(),
            SCHEMA_PLAN_CONSISTENCY => serde_json::to_value(PlanConsistencyModel {
                schema: SCHEMA_PLAN_CONSISTENCY.into(),
                spec_revision: 1,
                work_graph_revision: 1,
                verdict: PlanConsistencyVerdict::Consistent,
                summary: "Every requirement maps to a WorkUnit.".into(),
                issues: Vec::new(),
                evidence_refs: vec!["spec:1".into()],
            })
            .unwrap(),
            SCHEMA_STACK_ARCHITECTURE => serde_json::from_slice::<Value>(include_bytes!(
                "../fixtures/model-phases/stack.json"
            ))
            .unwrap(),
            SCHEMA_ENVIRONMENT_REVIEW => serde_json::from_slice::<Value>(include_bytes!(
                "../fixtures/model-phases/environment.json"
            ))
            .unwrap(),
            SCHEMA_SPEC_DRAFT => serde_json::from_slice::<Value>(include_bytes!(
                "../fixtures/model-phases/spec.json"
            ))
            .unwrap(),
            SCHEMA_EVIDENCE_PACK => serde_json::json!({
                "schema": SCHEMA_EVIDENCE_PACK,
                "campaignId": "campaign-1",
                "operationId": "operation-1",
                "explorerSessionId": "session-4",
                "summary": "Observed the bounded source file.",
                "evidence": [{
                    "id": "ev-1",
                    "path": "src/lib.rs",
                    "sha256": "a".repeat(64),
                    "bytes": 12
                }],
                "claims": [{
                    "id": "claim-1",
                    "statement": "The source file exists.",
                    "kind": "OBSERVED",
                    "evidence": ["ev-1"]
                }],
                "unknowns": [],
                "requestedTools": []
            }),
            SCHEMA_KNOWLEDGE_PACK => serde_json::json!({
                "schema": SCHEMA_KNOWLEDGE_PACK,
                "campaignId": "campaign-1",
                "operationId": "operation-1",
                "librarianSessionId": "session-5",
                "summary": "Researched official documentation.",
                "sources": [{
                    "id": "source-1",
                    "title": "Official docs",
                    "url": "https://example.com/docs",
                    "publisher": "Example",
                    "provenance": "OFFICIAL_DOCUMENTATION",
                    "fetchedAt": "2020-01-01T00:00:00Z",
                    "lastVerifiedAt": "2020-01-02T00:00:00Z",
                    "reviewAfter": "2099-01-01T00:00:00Z",
                    "license": "MIT",
                    "rank": 1,
                    "snippet": "A bounded documentation excerpt.",
                    "sha256": "a".repeat(64),
                    "sourceRef": "context7:/example"
                }],
                "unknowns": [],
                "requestedTools": []
            }),
            SCHEMA_SKILL_PROPOSAL => serde_json::to_value(valid_skill_proposal()).unwrap(),
            SCHEMA_LICENSE_EVIDENCE_REVIEW => serde_json::json!({
                "decision": "ACCEPT",
                "pin": "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d",
                "name": "ed",
                "version": "1.21.1",
                "outputDrvPath": "/nix/store/frk.drv",
                "outputStorePath": "/nix/store/out",
                "outputNarHash": "sha256-humg",
                "sourceDrvPath": "/nix/store/src.drv",
                "sourceStorePath": "/nix/store/src",
                "sourceOutputHash": "sha256-flat",
                "licenseExpression": "GPL-2.0-or-later",
                "softwareTextSha256": "a".repeat(64),
                "softwareTexts": [],
                "selectedBranch": "GPL-2.0-or-later",
                "documentation": [{
                    "path": "share/doc",
                    "license": "GFDL-1.3-or-later",
                    "outputSha256": "b".repeat(64),
                    "licenseTextPath": "doc/fdl.texi",
                    "licenseTextSha256": "c".repeat(64),
                    "obligations": ["notice", "source"]
                }],
                "useContext": "commercial-development",
                "commercialUse": true,
                "paymentRequired": false,
                "obligationsReviewed": true,
                "softwareObligations": ["notice", "source"],
                "documentationObligations": ["notice", "source"]
            }),
            SCHEMA_CHANGE_SET => serde_json::to_value(valid_change_set()).unwrap(),
            SCHEMA_REVIEW_RECEIPT => serde_json::to_value(valid_review_receipt()).unwrap(),
            SCHEMA_COMBINED_REVIEW_RECEIPT => {
                let contract = contract_for(SCHEMA_COMBINED_REVIEW_RECEIPT);
                serde_json::to_value(valid_combined_receipt(contract)).unwrap()
            }
            SCHEMA_SUPERVISION_FINDING => serde_json::to_value(valid_supervision()).unwrap(),
            other => panic!("unhandled schema id {other}"),
        }
    }

    #[test]
    fn registry_covers_every_canonical_action_with_generated_valid_schemas() {
        assert_eq!(contracts().len(), 16);
        let expected = [
            ("lead", "route", SCHEMA_ROUTING_DECISION),
            ("triage", "assess", SCHEMA_TRIAGE_DECISION),
            ("planner", "work-graph", SCHEMA_WORK_GRAPH),
            ("planner", "plan-consistency", SCHEMA_PLAN_CONSISTENCY),
            ("planner", "stack-architecture", SCHEMA_STACK_ARCHITECTURE),
            ("planner", "environment-review", SCHEMA_ENVIRONMENT_REVIEW),
            ("spec_manager", "specify", SCHEMA_SPEC_DRAFT),
            ("explorer", "explore", SCHEMA_EVIDENCE_PACK),
            ("librarian", "research", SCHEMA_KNOWLEDGE_PACK),
            ("librarian", "skill-author", SCHEMA_SKILL_PROPOSAL),
            (
                "librarian",
                "source-license-review",
                SCHEMA_LICENSE_EVIDENCE_REVIEW,
            ),
            ("implementer", "implement", SCHEMA_CHANGE_SET),
            ("repairer", "repair", SCHEMA_CHANGE_SET),
            ("reviewer", "review", SCHEMA_REVIEW_RECEIPT),
            (
                "reviewer",
                "combined-review",
                SCHEMA_COMBINED_REVIEW_RECEIPT,
            ),
            ("operation_manager", "supervise", SCHEMA_SUPERVISION_FINDING),
        ];
        let mut pairs = BTreeSet::new();
        for (role, action, schema_id) in expected {
            let contract = contract(role, action).unwrap_or_else(|| panic!("{role}/{action}"));
            assert_eq!(contract.role, role);
            assert_eq!(contract.action, action);
            assert_eq!(contract.schema_id, schema_id);
            assert!(pairs.insert((role, action)));
            assert!(contract.schema["type"] == "object");
            assert_eq!(
                contract.schema["additionalProperties"],
                serde_json::json!(false),
                "{schema_id} must be a closed schema"
            );
            assert_eq!(contract.schema_sha256.len(), 64);
            assert!(is_sha256(&contract.schema_sha256));
            assert_eq!(contract.schema_sha256, schema_sha256(&contract.schema));
            assert_eq!(
                contract.schema_sha256,
                schema_sha256(&contract_by_schema_id(schema_id).unwrap().schema)
            );
            validate_schema_for_provider(&contract.schema)
                .unwrap_or_else(|error| panic!("{schema_id}: {error}"));
            jsonschema::validator_for(&contract.schema).unwrap();
            assert_eq!(contract.metadata().schema_id, schema_id);
            assert_eq!(
                contract.schema_text().unwrap(),
                serde_json::to_string(&contract.schema).unwrap()
            );
        }
        assert_eq!(pairs.len(), 16);
        assert_eq!(contracts_for_schema_id(SCHEMA_CHANGE_SET).len(), 2);
        for contract in contracts() {
            assert_eq!(
                contract_by_schema_id(contract.schema_id)
                    .unwrap()
                    .schema_sha256,
                contract.schema_sha256
            );
        }
        assert!(contract("supervisor", "supervise").is_none());
        assert!(contract("reviewer", "review").is_some());
    }

    #[test]
    fn every_contract_decodes_its_valid_payload_and_rejects_unknown_fields() {
        for contract in contracts() {
            let payload = valid_payload(contract.schema_id);
            let raw = serde_json::to_vec(&payload).unwrap();
            decode_output(contract.role, contract.action, &raw)
                .unwrap_or_else(|error| panic!("{}/{}: {error}", contract.role, contract.action));
            let by_schema = decode_output_by_schema(contract.schema_id, &raw)
                .unwrap_or_else(|error| panic!("{}: {error}", contract.schema_id));
            assert_eq!(by_schema, payload);
            assert_eq!(
                schema_text(contract.role, contract.action).unwrap(),
                contract.schema_text().unwrap()
            );

            let mut unknown = payload.clone();
            unknown
                .as_object_mut()
                .unwrap()
                .insert("authorityGrant".into(), serde_json::json!(true));
            let error = decode_output(
                contract.role,
                contract.action,
                &serde_json::to_vec(&unknown).unwrap(),
            )
            .expect_err("unknown field must fail closed");
            assert_eq!(error.code(), AGENT_OUTPUT_INVALID);
            assert!(
                matches!(error, OutputContractError::Schema { .. }),
                "{}/{}: {error:?}",
                contract.role,
                contract.action
            );
        }
    }

    #[test]
    fn unregistered_actions_and_invalid_json_fail_closed_with_contract_code() {
        assert_eq!(
            decode_output("supervisor", "supervise", b"{}")
                .unwrap_err()
                .code(),
            AGENT_OUTPUT_INVALID
        );
        assert_eq!(
            decode_output("lead", "unknown", b"{}").unwrap_err().code(),
            AGENT_OUTPUT_INVALID
        );
        assert_eq!(
            decode_output_by_schema("factory.legacy.v1", b"{}")
                .unwrap_err()
                .code(),
            AGENT_OUTPUT_INVALID
        );
        assert!(matches!(
            decode_output("lead", "route", b"{not-json"),
            Err(OutputContractError::Json { .. })
        ));
        assert!(matches!(
            decode_output("lead", "route", b""),
            Err(OutputContractError::Json { .. })
        ));
    }

    #[test]
    fn typed_decode_and_encode_round_trip() {
        let payload = valid_payload(SCHEMA_WORK_GRAPH);
        let raw = serde_json::to_vec(&payload).unwrap();
        let graph: PlannerWorkGraphModel = decode_typed("planner", "work-graph", &raw).unwrap();
        assert_eq!(graph.units[0].id, "unit-1");
        assert_eq!(graph.review_plan.requested_mode, ReviewMode::Independent);
        let encoded = encode_output("planner", "work-graph", &graph).unwrap();
        decode_output("planner", "work-graph", &encoded).unwrap();
    }

    #[test]
    fn routing_domain_rejects_removed_roles_and_inconsistent_escalation() {
        for next_role in [
            "supervisor",
            "semantic_reviewer",
            "reviewer_security",
            "lead",
        ] {
            let mut payload = valid_routing();
            payload["nextRole"] = serde_json::json!(next_role);
            payload["task"] = serde_json::json!("route");
            assert!(
                matches!(
                    decode_output("lead", "route", &serde_json::to_vec(&payload).unwrap()),
                    Err(OutputContractError::Domain { .. })
                ),
                "role {next_role} must not be routable"
            );
        }
        let mut owner = valid_routing();
        owner["nextRole"] = serde_json::json!("owner");
        owner["task"] = serde_json::json!("route");
        owner["escalateToOwner"] = serde_json::json!(false);
        assert!(decode_output("lead", "route", &serde_json::to_vec(&owner).unwrap()).is_err());
        owner["escalateToOwner"] = serde_json::json!(true);
        decode_output("lead", "route", &serde_json::to_vec(&owner).unwrap()).unwrap();

        let mut mismatch = valid_routing();
        mismatch["nextRole"] = serde_json::json!("planner");
        mismatch["task"] = serde_json::json!("triage");
        assert!(matches!(
            decode_output("lead", "route", &serde_json::to_vec(&mismatch).unwrap()),
            Err(OutputContractError::Domain { .. })
        ));

        let mut none = valid_routing();
        none["nextRole"] = serde_json::json!("none");
        none["escalateToOwner"] = serde_json::json!(true);
        assert!(decode_output("lead", "route", &serde_json::to_vec(&none).unwrap()).is_err());
    }

    #[test]
    fn routing_supervise_targets_operation_manager_not_supervisor() {
        let mut payload = valid_routing();
        payload["nextRole"] = serde_json::json!("operation_manager");
        payload["task"] = serde_json::json!("supervise");
        decode_output("lead", "route", &serde_json::to_vec(&payload).unwrap()).unwrap();
    }

    #[test]
    fn plan_consistency_domain_is_deterministic() {
        let mut inconsistent = valid_payload(SCHEMA_PLAN_CONSISTENCY);
        inconsistent["verdict"] = serde_json::json!("INCONSISTENT");
        assert!(
            decode_output(
                "planner",
                "plan-consistency",
                &serde_json::to_vec(&inconsistent).unwrap()
            )
            .is_err()
        );

        inconsistent["issues"] = serde_json::json!([{
            "id": "issue-1",
            "severity": "blocking",
            "message": "Requirement REQ-001 has no matching WorkUnit.",
            "requirementId": "REQ-001",
            "evidenceRefs": ["spec:1"]
        }]);
        decode_output(
            "planner",
            "plan-consistency",
            &serde_json::to_vec(&inconsistent).unwrap(),
        )
        .unwrap();

        let mut consistent = valid_payload(SCHEMA_PLAN_CONSISTENCY);
        consistent["issues"] = inconsistent["issues"].clone();
        assert!(matches!(
            decode_output(
                "planner",
                "plan-consistency",
                &serde_json::to_vec(&consistent).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn skill_proposal_is_strict_safe_and_hash_bound() {
        let proposal = valid_skill_proposal();
        let raw = serde_json::to_vec(&proposal).unwrap();
        decode_output("librarian", "skill-author", &raw).unwrap();

        for forbidden in [
            "tools",
            "authority",
            "scopeGrant",
            "commands",
            "budget",
            "merge",
            "approve",
        ] {
            let mut value: Value = serde_json::from_slice(&raw).unwrap();
            value[forbidden] = serde_json::json!(true);
            assert!(
                matches!(
                    decode_output(
                        "librarian",
                        "skill-author",
                        &serde_json::to_vec(&value).unwrap()
                    ),
                    Err(OutputContractError::Schema { .. })
                ),
                "field {forbidden} must be rejected"
            );
        }

        let mut bad_hash = proposal.clone();
        bad_hash.content_sha256 = "0".repeat(64);
        assert!(matches!(
            decode_output(
                "librarian",
                "skill-author",
                &serde_json::to_vec(&bad_hash).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut nested_unknown = serde_json::to_value(&proposal).unwrap();
        nested_unknown["sections"]["commands"] = serde_json::json!(["sudo rm -rf /"]);
        assert!(matches!(
            decode_output(
                "librarian",
                "skill-author",
                &serde_json::to_vec(&nested_unknown).unwrap()
            ),
            Err(OutputContractError::Schema { .. })
        ));

        let mut secret = serde_json::to_value(&proposal).unwrap();
        secret["sections"]["bestPractices"] =
            serde_json::json!(["Use token ghp_0123456789abcdefghijklmnopqrstuvwx"]);
        assert!(matches!(
            decode_output(
                "librarian",
                "skill-author",
                &serde_json::to_vec(&secret).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut bad_source = serde_json::to_value(&proposal).unwrap();
        bad_source["sourceRefs"][0]["sha256"] = serde_json::json!("not-a-sha256");
        assert!(matches!(
            decode_output(
                "librarian",
                "skill-author",
                &serde_json::to_vec(&bad_source).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn combined_review_receipt_binds_mode_specializations_and_schema_digest() {
        let contract = contract_for(SCHEMA_COMBINED_REVIEW_RECEIPT);
        let receipt = valid_combined_receipt(contract);
        let raw = serde_json::to_vec(&receipt).unwrap();
        decode_output("reviewer", "combined-review", &raw).unwrap();

        let mut independent = receipt.clone();
        independent.reviewer_mode = ReviewMode::Independent;
        assert!(matches!(
            decode_output(
                "reviewer",
                "combined-review",
                &serde_json::to_vec(&independent).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut digest = receipt.clone();
        digest.schema_sha256 = "0".repeat(64);
        assert!(matches!(
            decode_output(
                "reviewer",
                "combined-review",
                &serde_json::to_vec(&digest).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut duplicate = receipt.clone();
        duplicate.specializations = vec![ReviewerRole::Functional, ReviewerRole::Functional];
        assert!(matches!(
            decode_output(
                "reviewer",
                "combined-review",
                &serde_json::to_vec(&duplicate).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut open_pass = receipt.clone();
        open_pass.findings = vec![ReviewFinding {
            id: "finding-1".into(),
            severity: ReviewSeverity::Warning,
            status: FindingStatus::Open,
            message: "Documentation is missing.".into(),
            evidence_refs: vec![ReviewEvidenceRef {
                reference: "diff:1".into(),
                sha256: "c".repeat(64),
            }],
        }];
        assert!(matches!(
            decode_output(
                "reviewer",
                "combined-review",
                &serde_json::to_vec(&open_pass).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn work_graph_contract_requires_structural_review_plan() {
        let payload = valid_payload(SCHEMA_WORK_GRAPH);
        let raw = serde_json::to_vec(&payload).unwrap();
        decode_output("planner", "work-graph", &raw).unwrap();

        let mut missing = payload.clone();
        missing.as_object_mut().unwrap().remove("reviewPlan");
        assert!(matches!(
            decode_output(
                "planner",
                "work-graph",
                &serde_json::to_vec(&missing).unwrap()
            ),
            Err(OutputContractError::Schema { .. })
        ));

        let mut empty = payload.clone();
        empty["reviewPlan"]["requiredSpecializations"] = serde_json::json!([]);
        assert!(matches!(
            decode_output(
                "planner",
                "work-graph",
                &serde_json::to_vec(&empty).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut duplicate = payload;
        duplicate["reviewPlan"]["requiredSpecializations"] = serde_json::json!([{
            "specialization": "functional",
            "rationale": "behavior",
            "evidenceRefs": ["spec:1"]
        }, {
            "specialization": "functional",
            "rationale": "behavior again",
            "evidenceRefs": ["spec:1"]
        }]);
        assert!(matches!(
            decode_output(
                "planner",
                "work-graph",
                &serde_json::to_vec(&duplicate).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn independent_review_receipt_binds_mode_route_and_schema_digest() {
        let receipt = valid_review_receipt();
        let raw = serde_json::to_vec(&receipt).unwrap();
        decode_output("reviewer", "review", &raw).unwrap();

        let mut combined_mode = receipt.clone();
        combined_mode.reviewer_mode = ReviewMode::Combined;
        assert!(matches!(
            decode_output(
                "reviewer",
                "review",
                &serde_json::to_vec(&combined_mode).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut wrong_digest = receipt.clone();
        wrong_digest.schema_sha256 = "0".repeat(64);
        assert!(matches!(
            decode_output(
                "reviewer",
                "review",
                &serde_json::to_vec(&wrong_digest).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut wrong_route = receipt.clone();
        wrong_route.route.route_revision = 0;
        assert!(matches!(
            decode_output(
                "reviewer",
                "review",
                &serde_json::to_vec(&wrong_route).unwrap()
            ),
            Err(OutputContractError::Schema { .. })
        ));

        let mut wrong_provider = receipt.clone();
        wrong_provider.route.provider = " ".into();
        assert!(matches!(
            decode_output(
                "reviewer",
                "review",
                &serde_json::to_vec(&wrong_provider).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut wrong_identity = receipt;
        wrong_identity.reviewer_session_id = " ".into();
        assert!(matches!(
            decode_output(
                "reviewer",
                "review",
                &serde_json::to_vec(&wrong_identity).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn change_set_domain_rejects_unsafe_paths_and_empty_tests() {
        let payload = valid_payload(SCHEMA_CHANGE_SET);
        decode_output(
            "implementer",
            "implement",
            &serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();
        decode_output("repairer", "repair", &serde_json::to_vec(&payload).unwrap()).unwrap();

        let mut unsafe_path = payload.clone();
        unsafe_path["changes"][0]["path"] = serde_json::json!("../escape.rs");
        assert!(matches!(
            decode_output(
                "implementer",
                "implement",
                &serde_json::to_vec(&unsafe_path).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
        let mut no_tests = payload;
        no_tests["tests"] = serde_json::json!([]);
        assert!(matches!(
            decode_output(
                "repairer",
                "repair",
                &serde_json::to_vec(&no_tests).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn supervision_contract_is_the_finding_proposal_wrapper() {
        let contract = contract("operation_manager", "supervise").unwrap();
        let properties = contract.schema["properties"].as_object().unwrap();
        assert_eq!(properties.len(), 2);
        assert!(properties.contains_key("finding"));
        assert!(properties.contains_key("proposal"));
        assert!(!properties.contains_key("schema"));
        assert!(!properties.contains_key("findingId"));
        assert!(!properties.contains_key("evidenceRefs"));
    }

    #[test]
    fn supervision_domain_requires_evidence_and_canonical_targets() {
        let payload = valid_payload(SCHEMA_SUPERVISION_FINDING);
        decode_output(
            "operation_manager",
            "supervise",
            &serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();

        let mut no_evidence = serde_json::to_value(valid_supervision()).unwrap();
        no_evidence["finding"]["evidenceRefs"] = serde_json::json!([]);
        assert!(matches!(
            decode_output(
                "operation_manager",
                "supervise",
                &serde_json::to_vec(&no_evidence).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));

        let mut proposal = serde_json::to_value(valid_supervision()).unwrap();
        proposal["proposal"] = serde_json::to_value(InterventionProposal {
            schema: SCHEMA_INTERVENTION_PROPOSAL.into(),
            proposal_id: "proposal-1".into(),
            finding_id: "finding-1".into(),
            decision: InterventionDecision::Escalate,
            target_role: "supervisor".into(),
            reason: "The campaign needs owner attention.".into(),
            expected_effect: "Owner resolves the blocked state.".into(),
            risk: crate::lead::RiskClass::R0,
            requires_owner: true,
            evidence_refs: vec![SupervisionEvidence {
                r#ref: "telemetry:1".into(),
                sha256: "d".repeat(64),
            }],
            expires_at: "2099-01-01T00:00:00Z".into(),
            idempotency_key: "finding-1:1".into(),
            created_at: "2026-12-23T00:00:00Z".into(),
        })
        .unwrap();
        assert!(matches!(
            decode_output(
                "operation_manager",
                "supervise",
                &serde_json::to_vec(&proposal).unwrap()
            ),
            Err(OutputContractError::Domain { .. })
        ));
    }

    #[test]
    fn provider_compatibility_gate_fails_closed_on_unknown_keywords() {
        let schema = serde_json::json!({"type": "object", "dependentSchemas": {}});
        assert!(validate_schema_for_provider(&schema).is_err());
    }
}
