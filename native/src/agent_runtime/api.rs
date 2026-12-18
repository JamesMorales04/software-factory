//! Typed Core API projections for the per-role agent runtime.
//!
//! These structs are a read-only projection of durable Core rows. They never
//! derive authority and they never include raw prompts, credentials or private
//! reasoning. Tauri/Office bindings are generated from these definitions by the
//! ts-rs codegen test; no Office type is hand-written.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::agent_handoff::HandoffState;
use crate::db::{
    AgentCampaignFactsView, AgentCampaignRuntimeState, AgentHandoffReceiptView, AgentHandoffRecord,
    AgentLease, AgentSchedulerPolicy, AgentSession, AgentSupervisionRecords, NewRoleUsageOwned,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffSummaryDto {
    pub handoff_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub parent_handoff_id: Option<String>,
    pub correlation_id: String,
    pub idempotency_key: String,
    pub from_role: String,
    pub from_session_id: String,
    pub from_principal_id: String,
    pub to_role: String,
    pub to_session_id: Option<String>,
    pub task: String,
    pub expected_schema: String,
    pub state: String,
    pub risk: String,
    pub assurance: String,
    pub lease_id: Option<String>,
    #[ts(type = "number | null")]
    pub lease_generation: Option<u64>,
    pub spec_revision: Option<u32>,
    pub work_graph_revision: Option<u32>,
    pub reviewer_role: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AgentHandoffSummaryDto {
    pub fn from_record(record: &AgentHandoffRecord) -> Self {
        let envelope = &record.envelope;
        Self {
            handoff_id: envelope.handoff_id.clone(),
            campaign_id: envelope.campaign_id.clone(),
            operation_id: envelope.operation_id.clone(),
            parent_handoff_id: envelope.parent_handoff_id.clone(),
            correlation_id: envelope.correlation_id.clone(),
            idempotency_key: envelope.idempotency_key.clone(),
            from_role: envelope.from_role.clone(),
            from_session_id: envelope.from_session_id.clone(),
            from_principal_id: envelope.from_principal_id.clone(),
            to_role: envelope.to_role.clone(),
            to_session_id: envelope.to_session_id.clone(),
            task: envelope.task.as_str().into(),
            expected_schema: envelope.expected_schema.clone(),
            state: record.state.as_str().into(),
            risk: format!("{:?}", envelope.constraints.risk),
            assurance: serde_json::to_value(envelope.constraints.assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
            lease_id: envelope.lease_id.clone(),
            lease_generation: envelope.lease_generation,
            spec_revision: envelope.constraints.spec_revision,
            work_graph_revision: envelope.constraints.work_graph_revision,
            reviewer_role: envelope.constraints.reviewer_role.clone(),
            expires_at: envelope.expires_at.clone(),
            created_at: record.created_at.clone(),
            updated_at: record.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffReceiptDto {
    pub receipt_id: String,
    pub sequence: u32,
    pub state: String,
    pub replayed: bool,
    pub core_actor: String,
    pub detail: String,
    pub created_at: String,
}

impl From<&AgentHandoffReceiptView> for AgentHandoffReceiptDto {
    fn from(receipt: &AgentHandoffReceiptView) -> Self {
        Self {
            receipt_id: receipt.receipt_id.clone(),
            sequence: receipt.sequence,
            state: receipt.state.as_str().into(),
            replayed: receipt.replayed,
            core_actor: receipt.core_actor.clone(),
            detail: receipt.detail.clone(),
            created_at: receipt.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentHandoffDetailDto {
    pub handoff: AgentHandoffSummaryDto,
    pub inputs_json: String,
    pub inputs_truncated: bool,
    pub constraints_json: String,
    pub constraints_truncated: bool,
    pub evidence_refs_json: String,
    pub evidence_refs_truncated: bool,
    pub context_manifest_json: String,
    pub context_manifest_truncated: bool,
    pub receipts: Vec<AgentHandoffReceiptDto>,
}

/// Detail JSON is bounded for the browser. The durable envelope remains
/// complete; the projection never exposes an unbounded prompt-sized body.
const MAX_DETAIL_JSON_BYTES: usize = 16 * 1024;

fn bounded_detail_json(value: &impl Serialize, empty: &str) -> (String, bool) {
    let encoded = serde_json::to_string(value).unwrap_or_else(|_| empty.into());
    if encoded.len() <= MAX_DETAIL_JSON_BYTES {
        return (encoded, false);
    }
    let mut end = MAX_DETAIL_JSON_BYTES;
    while end > 0 && !encoded.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}…[truncated]", &encoded[..end]), true)
}

impl AgentHandoffDetailDto {
    pub fn new(record: &AgentHandoffRecord, receipts: Vec<AgentHandoffReceiptView>) -> Self {
        let envelope = &record.envelope;
        let (inputs_json, inputs_truncated) = bounded_detail_json(&envelope.inputs, "{}");
        let (constraints_json, constraints_truncated) =
            bounded_detail_json(&envelope.constraints, "{}");
        let (evidence_refs_json, evidence_refs_truncated) =
            bounded_detail_json(&envelope.evidence_refs, "[]");
        let (context_manifest_json, context_manifest_truncated) =
            bounded_detail_json(&envelope.context_manifest, "{}");
        Self {
            handoff: AgentHandoffSummaryDto::from_record(record),
            inputs_json,
            inputs_truncated,
            constraints_json,
            constraints_truncated,
            evidence_refs_json,
            evidence_refs_truncated,
            context_manifest_json,
            context_manifest_truncated,
            receipts: receipts.iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionDto {
    pub session_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub role: String,
    pub identity_id: String,
    pub principal_id: String,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub tool_pack: String,
    pub state: String,
    pub provider: String,
    pub model: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&AgentSession> for AgentSessionDto {
    fn from(session: &AgentSession) -> Self {
        Self {
            session_id: session.session_id.clone(),
            campaign_id: session.campaign_id.clone(),
            operation_id: session.operation_id.clone(),
            role: session.role.clone(),
            identity_id: session.identity_id.clone(),
            principal_id: session.principal_id.clone(),
            role_definition_revision: session.role_definition_revision,
            route_revision: session.route_revision,
            tool_pack: session.tool_pack.clone(),
            state: session.state.clone(),
            provider: session.provider.clone(),
            model: session.model.clone(),
            created_at: session.created_at.clone(),
            updated_at: session.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentLeaseDto {
    pub lease_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub work_unit_id: String,
    pub role: String,
    pub session_id: String,
    pub principal_id: String,
    pub paths: Vec<String>,
    #[ts(type = "number")]
    pub generation: u64,
    pub state: String,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&AgentLease> for AgentLeaseDto {
    fn from(lease: &AgentLease) -> Self {
        Self {
            lease_id: lease.lease_id.clone(),
            campaign_id: lease.campaign_id.clone(),
            operation_id: lease.operation_id.clone(),
            work_unit_id: lease.work_unit_id.clone(),
            role: lease.role.clone(),
            session_id: lease.session_id.clone(),
            principal_id: lease.principal_id.clone(),
            paths: lease.paths.clone(),
            generation: lease.generation,
            state: lease.state.clone(),
            expires_at: lease.expires_at.clone(),
            created_at: lease.created_at.clone(),
            updated_at: lease.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentFactsDto {
    pub campaign_id: String,
    pub project_id: String,
    pub operation_id: String,
    pub risk: String,
    pub assurance: String,
    pub allowed_paths: Vec<String>,
    pub forbidden_paths: Vec<String>,
    pub tool_pack_revisions: std::collections::BTreeMap<String, String>,
    pub route_revisions: std::collections::BTreeMap<String, u32>,
    pub definition_revisions: std::collections::BTreeMap<String, u32>,
    pub runtime_policy_revision: u32,
    pub supervisor_policy_revision: u32,
    pub max_output_bytes: u32,
    pub created_by: String,
    pub created_at: String,
    pub prepared_at: Option<String>,
}

impl From<&AgentCampaignFactsView> for AgentFactsDto {
    fn from(facts: &AgentCampaignFactsView) -> Self {
        Self {
            campaign_id: facts.campaign_id.clone(),
            project_id: facts.project_id.clone(),
            operation_id: facts.operation_id.clone(),
            risk: format!("{:?}", facts.risk),
            assurance: serde_json::to_value(facts.assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
            allowed_paths: facts.allowed_paths.clone(),
            forbidden_paths: facts.forbidden_paths.clone(),
            tool_pack_revisions: facts.tool_pack_revisions.clone(),
            route_revisions: facts.route_revisions.clone(),
            definition_revisions: facts.definition_revisions.clone(),
            runtime_policy_revision: facts.runtime_policy_revision,
            supervisor_policy_revision: facts.supervisor_policy_revision,
            max_output_bytes: facts.max_output_bytes,
            created_by: facts.created_by.clone(),
            created_at: facts.created_at.clone(),
            prepared_at: facts.prepared_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentRuntimeStateDto {
    pub campaign_id: String,
    pub project_id: String,
    pub operation_id: String,
    pub stage: String,
    pub paused: bool,
    pub pause_reason: String,
    pub hard_stop: bool,
    pub updated_at: String,
}

impl From<&AgentCampaignRuntimeState> for AgentRuntimeStateDto {
    fn from(state: &AgentCampaignRuntimeState) -> Self {
        Self {
            campaign_id: state.campaign_id.clone(),
            project_id: state.project_id.clone(),
            operation_id: state.operation_id.clone(),
            stage: state.stage.clone(),
            paused: state.paused,
            pause_reason: state.pause_reason.clone(),
            hard_stop: state.hard_stop,
            updated_at: state.updated_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentSchedulerPolicyDto {
    pub revision: u32,
    pub source: String,
    pub max_open_handoffs: u32,
    pub max_handoff_depth: u32,
    pub max_handoff_bytes: u32,
    pub handoff_ttl_seconds: u32,
    pub lease_ttl_seconds: u32,
    pub lease_renewal_grace_seconds: u32,
    pub session_idle_timeout_seconds: u32,
    pub streaming_model_guard_seconds: u32,
    pub non_streaming_model_guard: String,
    pub cancel_grace_seconds: u32,
    pub source_manifest: std::collections::BTreeMap<String, String>,
    pub actor: String,
    pub reason: String,
    pub created_at: String,
}

impl From<&AgentSchedulerPolicy> for AgentSchedulerPolicyDto {
    fn from(policy: &AgentSchedulerPolicy) -> Self {
        Self {
            revision: policy.revision,
            source: policy.source.clone(),
            max_open_handoffs: policy.max_open_handoffs,
            max_handoff_depth: policy.max_handoff_depth,
            max_handoff_bytes: policy.max_handoff_bytes,
            handoff_ttl_seconds: policy.handoff_ttl_seconds,
            lease_ttl_seconds: policy.lease_ttl_seconds,
            lease_renewal_grace_seconds: policy.lease_renewal_grace_seconds,
            session_idle_timeout_seconds: policy.session_idle_timeout_seconds,
            streaming_model_guard_seconds: policy.streaming_model_guard_seconds,
            non_streaming_model_guard: policy.non_streaming_model_guard.clone(),
            cancel_grace_seconds: policy.cancel_grace_seconds,
            source_manifest: policy.source_manifest.clone(),
            actor: policy.actor.clone(),
            reason: policy.reason.clone(),
            created_at: policy.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentRoleUsageDto {
    pub role: String,
    pub session_id: Option<String>,
    pub handoff_id: Option<String>,
    pub campaign_id: String,
    pub operation_id: String,
    pub route_revision: u32,
    pub provider: String,
    pub model: String,
    pub purpose: String,
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number")]
    pub cost_micros: u64,
    #[ts(type = "number")]
    pub latency_ms: u64,
    pub usage_known: bool,
    pub outcome: String,
    pub created_at: String,
}

impl From<&NewRoleUsageOwned> for AgentRoleUsageDto {
    fn from(usage: &NewRoleUsageOwned) -> Self {
        Self {
            role: usage.role.clone(),
            session_id: usage.session_id.clone(),
            handoff_id: usage.handoff_id.clone(),
            campaign_id: usage.campaign_id.clone(),
            operation_id: usage.operation_id.clone(),
            route_revision: usage.route_revision,
            provider: usage.provider.clone(),
            model: usage.model.clone(),
            purpose: usage.purpose.clone(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_micros: usage.cost_micros,
            latency_ms: usage.latency_ms,
            usage_known: usage.usage_known,
            outcome: usage.outcome.clone(),
            created_at: usage.created_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentRuntimeStatusDto {
    pub facts: Option<AgentFactsDto>,
    pub state: Option<AgentRuntimeStateDto>,
    pub sessions: Vec<AgentSessionDto>,
    pub leases: Vec<AgentLeaseDto>,
    pub scheduler_policy: AgentSchedulerPolicyDto,
    pub open_handoff_count: u32,
    pub role_usage: Vec<AgentRoleUsageDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentFindingDto {
    pub finding_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub supervisor_session_id: String,
    pub trigger: String,
    pub category: String,
    pub severity: String,
    pub summary: String,
    pub confidence: u8,
    pub policy_revision: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentProposalDto {
    pub proposal_id: String,
    pub finding_id: String,
    pub decision: String,
    pub target_role: String,
    pub reason: String,
    pub risk: String,
    pub requires_owner: bool,
    pub state: String,
    pub expires_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentDecisionDto {
    pub decision_id: String,
    pub proposal_id: String,
    pub disposition: String,
    pub applied_transition: String,
    pub policy_revision: u32,
    pub actor: String,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentSupervisionDto {
    pub findings: Vec<AgentFindingDto>,
    pub proposals: Vec<AgentProposalDto>,
    pub decisions: Vec<AgentDecisionDto>,
}

impl AgentSupervisionDto {
    pub fn from_records(records: &AgentSupervisionRecords) -> Result<Self, serde_json::Error> {
        let findings = records
            .findings
            .iter()
            .map(|stored| {
                let value: serde_json::Value = serde_json::from_str(&stored.finding_json)?;
                Ok(AgentFindingDto {
                    finding_id: value
                        .get("findingId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    campaign_id: value
                        .get("campaignId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    operation_id: value
                        .get("operationId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    supervisor_session_id: value
                        .get("supervisorSessionId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    trigger: value
                        .get("trigger")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    category: value
                        .get("category")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    severity: value
                        .get("severity")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    summary: value
                        .get("summary")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    confidence: value
                        .get("confidence")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|value| u8::try_from(value).ok())
                        .unwrap_or(0),
                    policy_revision: stored.policy_revision,
                    created_at: value
                        .get("createdAt")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                })
            })
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        let proposals = records
            .proposals
            .iter()
            .map(|stored| {
                let value: serde_json::Value = serde_json::from_str(&stored.proposal_json)?;
                Ok(AgentProposalDto {
                    proposal_id: value
                        .get("proposalId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    finding_id: value
                        .get("findingId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    decision: value
                        .get("decision")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    target_role: value
                        .get("targetRole")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    reason: value
                        .get("reason")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    risk: value
                        .get("risk")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    requires_owner: stored.requires_owner,
                    state: stored.state.clone(),
                    expires_at: stored.expires_at.clone(),
                    created_at: value
                        .get("createdAt")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                })
            })
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        let decisions = records
            .decisions
            .iter()
            .map(|json| {
                let value: serde_json::Value = serde_json::from_str(json)?;
                Ok(AgentDecisionDto {
                    decision_id: value
                        .get("decisionId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    proposal_id: value
                        .get("proposalId")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    disposition: value
                        .get("disposition")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    applied_transition: value
                        .get("appliedTransition")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    policy_revision: value
                        .get("policyRevision")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|value| u32::try_from(value).ok())
                        .unwrap_or(0),
                    actor: value
                        .get("actor")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    reason: value
                        .get("reason")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                    created_at: value
                        .get("createdAt")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .into(),
                })
            })
            .collect::<Result<Vec<_>, serde_json::Error>>()?;
        Ok(Self {
            findings,
            proposals,
            decisions,
        })
    }
}

/// Stable state label for a handoff projection. It mirrors the durable state
/// and never invents a `replayed` state.
pub fn handoff_state_label(state: HandoffState) -> &'static str {
    state.as_str()
}

#[cfg(test)]
mod bindings {
    use super::*;
    use crate::db::{AgentWorkGraphMaterialization, AgentWorkUnitRecord};
    use std::path::{Path, PathBuf};
    use ts_rs::{Config, TS};

    #[test]
    fn handoff_detail_json_is_bounded_and_marked() {
        let large = "x".repeat(MAX_DETAIL_JSON_BYTES + 128);
        let (value, truncated) = bounded_detail_json(&large, "");
        assert!(truncated);
        assert!(value.len() <= MAX_DETAIL_JSON_BYTES + 32);
        assert!(value.ends_with("[truncated]"));
        let (small, truncated) = bounded_detail_json(&serde_json::json!({"a": 1}), "{}");
        assert!(!truncated);
        assert_eq!(small, "{\"a\":1}");
    }

    #[test]
    fn export_agent_runtime_bindings() {
        let (directory, temporary) = export_directory();
        write_bindings(&directory);
        if temporary {
            let _ = std::fs::remove_dir_all(&directory);
        }
    }

    fn export_directory() -> (PathBuf, bool) {
        match std::env::var_os("TS_RS_EXPORT_DIR") {
            Some(directory) => (PathBuf::from(directory), false),
            None => (
                std::env::temp_dir().join(format!(
                    "factory-agent-runtime-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                )),
                true,
            ),
        }
    }

    fn write_bindings(directory: &Path) {
        std::fs::create_dir_all(directory).expect("agent runtime binding directory");
        let path = directory.join("agentRuntime.ts");
        let cfg = Config::default();
        let mut output = String::from(
            "// @generated by the repository ts-rs codegen test from\n// native/src/agent_runtime/api.rs. Do not edit.\n// Regenerate with scripts/ci/check-agent-runtime-generated.sh when the Office lane consumes these DTOs.\n\n",
        );
        for declaration in [
            AgentHandoffSummaryDto::decl(&cfg),
            AgentHandoffReceiptDto::decl(&cfg),
            AgentHandoffDetailDto::decl(&cfg),
            AgentSessionDto::decl(&cfg),
            AgentLeaseDto::decl(&cfg),
            AgentFactsDto::decl(&cfg),
            AgentRuntimeStateDto::decl(&cfg),
            AgentSchedulerPolicyDto::decl(&cfg),
            AgentRoleUsageDto::decl(&cfg),
            AgentRuntimeStatusDto::decl(&cfg),
            AgentFindingDto::decl(&cfg),
            AgentProposalDto::decl(&cfg),
            AgentDecisionDto::decl(&cfg),
            AgentSupervisionDto::decl(&cfg),
            AgentWorkUnitRecord::decl(&cfg),
            AgentWorkGraphMaterialization::decl(&cfg),
        ] {
            output.push_str(&declaration);
            output.push('\n');
        }
        std::fs::write(path, output).expect("agent runtime bindings");
    }
}
