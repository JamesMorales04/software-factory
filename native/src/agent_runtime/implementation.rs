//! S4 Implementer and Repairer writers.
//!
//! Both roles receive one exact WorkUnit or repair lease, one verified effective
//! route, one code-owned `IMPLEMENTATION` tool pack and one strict
//! `factory.change_set.v1` schema. Core owns the lease generation, base,
//! candidate ordinal, repair packet, path scope, command allowlist and
//! acceptance. A writer only proposes a bounded change set; this module never
//! marks a handoff complete, creates a candidate or accepts work.
//!
//! Decision mechanisms: lease/path/command/candidate validation and the schema
//! are `DETERMINISTIC`; the change-set proposal is `MODEL` and advisory.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::agent_assets::BundleOptions;
use crate::agent_handoff::{HandoffEnvelope, HandoffTask};
use crate::agent_roles::{AgentRoleClass, ToolPack};
use crate::db::{AgentHandoffRecord, AgentLease, AgentRepairPacket, AgentSession, Database};
use crate::lead::{is_safe_relative_path, path_within};
use crate::output_contracts;

use super::provider::AgentProvider;
use super::{
    AgentCallContext, AgentRuntime, AgentRuntimeError, ExecutableAgentRoute, RouteEvidence,
};

pub const CHANGE_SET_SCHEMA: &str = "factory.change_set.v1";
pub const MAX_CHANGE_SET_CHANGES: usize = 128;
pub const MAX_CHANGE_SET_COMMANDS: usize = 32;
pub const MAX_CHANGE_SET_PATH_CHARS: usize = 1_000;
pub const MAX_CHANGE_SET_CONTENT_BYTES: usize = 256 * 1024;
pub const MAX_CHANGE_SET_SUMMARY_CHARS: usize = 8_000;
pub const MAX_CHANGE_SET_COMMAND_CHARS: usize = 1_024;
pub const MAX_WRITER_BUNDLE_BYTES: usize = 384 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ImplementationError {
    #[error(transparent)]
    Runtime(#[from] AgentRuntimeError),
    #[error("writer route is not valid for this role: {0}")]
    Route(String),
    #[error("writer lease is not valid: {0}")]
    Lease(String),
    #[error("repair packet is not valid: {0}")]
    RepairPacket(String),
    #[error("change set is not valid: {0}")]
    ChangeSet(String),
}

impl ImplementationError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Runtime(error) => error.code(),
            Self::Route(_) => "AGENT_WRITER_ROUTE_INVALID",
            Self::Lease(_) => "AGENT_WRITER_LEASE_INVALID",
            Self::RepairPacket(_) => "AGENT_WRITER_REPAIR_PACKET_INVALID",
            Self::ChangeSet(_) => "AGENT_CHANGE_SET_INVALID",
        }
    }
}

impl From<crate::db::Error> for ImplementationError {
    fn from(error: crate::db::Error) -> Self {
        Self::Runtime(AgentRuntimeError::Database(error))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriterRole {
    Implementer,
    Repairer,
}

impl WriterRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implementer => "implementer",
            Self::Repairer => "repairer",
        }
    }

    fn task(self) -> HandoffTask {
        match self {
            Self::Implementer => HandoffTask::Implement,
            Self::Repairer => HandoffTask::Repair,
        }
    }

    fn class(self) -> AgentRoleClass {
        match self {
            Self::Implementer => AgentRoleClass::Implementation,
            Self::Repairer => AgentRoleClass::Repair,
        }
    }

    fn purpose(self) -> &'static str {
        match self {
            Self::Implementer => "implement",
            Self::Repairer => "repair",
        }
    }
}

fn writer_role(role: &str) -> Option<WriterRole> {
    match role {
        "implementer" => Some(WriterRole::Implementer),
        "repairer" => Some(WriterRole::Repairer),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ChangeKind {
    Add,
    Modify,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChangeSetFile {
    pub path: String,
    pub change: ChangeKind,
    #[serde(default)]
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChangeSetCommand {
    pub command: String,
    pub description: String,
}

/// One strict `factory.change_set.v1` proposal. The schema has no approval,
/// authorization, tool-selection, budget, credential or acceptance field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChangeSetModel {
    pub schema: String,
    pub work_unit_id: String,
    /// Exact Core-frozen base. A repair base is the rejected candidate C.
    pub base_sha: String,
    /// 1 for a first implementation, C+1 for a repair.
    pub candidate_ordinal: u32,
    #[serde(default)]
    pub parent_candidate_sha: Option<String>,
    #[serde(default)]
    pub repair_packet_id: Option<String>,
    pub changes: Vec<ChangeSetFile>,
    #[serde(default)]
    pub tests: Vec<ChangeSetCommand>,
    #[serde(default)]
    pub commands: Vec<ChangeSetCommand>,
    pub summary: String,
}

pub fn change_set_schema() -> Result<Value, ImplementationError> {
    serde_json::to_value(schema_for!(ChangeSetModel)).map_err(|error| {
        ImplementationError::ChangeSet(format!("change-set schema encoding failed: {error}"))
    })
}

pub fn change_set_schema_sha256() -> Result<String, ImplementationError> {
    let schema = change_set_schema()?;
    let bytes = serde_json::to_vec(&schema).map_err(|error| {
        ImplementationError::ChangeSet(format!("change-set schema encoding failed: {error}"))
    })?;
    Ok(Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn decode_change_set(raw: &[u8]) -> Result<ChangeSetModel, String> {
    let value: Value = serde_json::from_slice(raw).map_err(|error| error.to_string())?;
    let schema = change_set_schema().map_err(|error| error.to_string())?;
    let validator = jsonschema::validator_for(&schema).map_err(|error| error.to_string())?;
    validator
        .validate(&value)
        .map_err(|error| error.to_string())?;
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Core-owned writer facts. None of these values is supplied by the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriterFacts {
    pub role: WriterRole,
    pub work_unit_id: String,
    pub lease_id: String,
    pub lease_generation: u64,
    pub base_sha: String,
    pub candidate_ordinal: u32,
    pub parent_candidate_sha: Option<String>,
    pub repair_packet_id: Option<String>,
    pub allowed_paths: Vec<String>,
    pub forbidden_paths: Vec<String>,
    pub allowed_commands: Vec<String>,
    pub max_output_bytes: u32,
    pub repair_packet: Option<AgentRepairPacket>,
}

/// Read-only Core context bundle supplied to a writer prompt. A missing WorkUnit,
/// spec, candidate diff, failed check or finding fails closed before the model
/// call; the bundle grants no execution authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriterContextBundle {
    pub work_graph_revision: u32,
    pub work_unit: crate::agentic::PlannedWorkUnit,
    pub spec: serde_json::Value,
    pub candidate: Option<serde_json::Value>,
    pub failed_checks: Vec<serde_json::Value>,
    pub findings: Vec<serde_json::Value>,
    pub commands: Vec<String>,
    pub bundle_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementationRun {
    pub model: ChangeSetModel,
    pub facts: WriterFacts,
    pub output_sha256: String,
    pub route: RouteEvidence,
}

impl AgentRuntime {
    pub async fn run_implementer<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
    ) -> Result<ImplementationRun, ImplementationError> {
        self.run_writer(WriterRole::Implementer, route, context, provider)
            .await
    }

    pub async fn run_repairer<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
    ) -> Result<ImplementationRun, ImplementationError> {
        self.run_writer(WriterRole::Repairer, route, context, provider)
            .await
    }

    async fn run_writer<P: AgentProvider>(
        &self,
        role: WriterRole,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
    ) -> Result<ImplementationRun, ImplementationError> {
        validate_writer_route(route, role)?;
        validate_route_capabilities(self.database(), route, role).await?;
        self.validate_context(route, context, None).await?;
        let session = self.database().agent_session(&context.session_id).await?;
        validate_writer_session(self.database(), role, &session).await?;
        validate_route_binding(route, &session, role)?;
        let principal = self
            .database()
            .agent_principal(&session.role, &session.identity_id)
            .await?;
        if principal.principal_id != session.principal_id {
            return Err(ImplementationError::Route(
                "the session principal is not the provisioned role principal".into(),
            ));
        }
        let handoff_id = context.handoff_id.as_deref().ok_or_else(|| {
            ImplementationError::Route("a writer call requires the admitted handoff".into())
        })?;
        let handoff = self.database().agent_handoff(handoff_id).await?;
        validate_writer_handoff(&handoff, context, role, Utc::now())?;
        let facts =
            load_writer_facts(self.database(), role, &handoff, &session, Utc::now()).await?;
        let context_bundle =
            load_writer_context_bundle(self.database(), role, &facts, &handoff).await?;
        let context_json = serde_json::json!({
            "facts": {
                "role": role.as_str(),
                "workUnitId": facts.work_unit_id,
                "leaseId": facts.lease_id,
                "leaseGeneration": facts.lease_generation,
                "baseSha": facts.base_sha,
                "candidateOrdinal": facts.candidate_ordinal,
                "parentCandidateSha": facts.parent_candidate_sha,
                "repairPacketId": facts.repair_packet_id,
                "allowedPaths": facts.allowed_paths,
                "forbiddenPaths": facts.forbidden_paths,
                "allowedCommands": facts.allowed_commands,
                "maxOutputBytes": facts.max_output_bytes,
                "repairPacket": facts.repair_packet.as_ref().map(|packet| serde_json::json!({
                    "packetId": packet.packet_id,
                    "rejectedCandidateSha": packet.rejected_candidate_sha,
                    "candidateOrdinal": packet.candidate_ordinal,
                    "nextCandidateOrdinal": packet.next_candidate_ordinal,
                    "failedCheckRefs": packet.failed_check_refs,
                    "findingRefs": packet.finding_refs,
                    "rejectedEvidenceRefs": packet.rejected_evidence_refs,
                })),
            },
            "handoffInputs": handoff.envelope.inputs,
            "constraints": handoff.envelope.constraints,
            "contextBundle": context_bundle,
        })
        .to_string();
        let action = match role {
            WriterRole::Implementer => "implement",
            WriterRole::Repairer => "repair",
        };
        let (prompt_bundle, metadata) = self
            .prepare_bundle(
                route,
                context,
                action,
                BundleOptions {
                    repo_operations: true,
                    context_json,
                    ..BundleOptions::default()
                },
                None,
                None,
            )
            .await?;
        let response = self
            .call_provider(
                route,
                context,
                provider,
                &prompt_bundle,
                &metadata,
                route.route.max_output_tokens,
                None,
            )
            .await?;
        if response.provider != route.route.provider || response.model != route.route.model {
            self.record_usage(
                route,
                context,
                role.purpose(),
                "OUTPUT_REJECTED",
                &response,
                &metadata,
            )
            .await?;
            return Err(ImplementationError::Route(
                "the provider response does not match the effective route".into(),
            ));
        }
        if response.content.len() > facts.max_output_bytes as usize {
            self.record_usage(
                route,
                context,
                role.purpose(),
                "OUTPUT_INVALID",
                &response,
                &metadata,
            )
            .await?;
            return Err(ImplementationError::ChangeSet(format!(
                "change-set output exceeds max_output_bytes ({})",
                facts.max_output_bytes
            )));
        }
        let model: ChangeSetModel = match output_contracts::decode_typed::<ChangeSetModel>(
            role.as_str(),
            action,
            response.content.as_bytes(),
        ) {
            Ok(model) => model,
            Err(error) => {
                self.record_usage(
                    route,
                    context,
                    role.purpose(),
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                return Err(ImplementationError::ChangeSet(error.to_string()));
            }
        };
        if let Err(detail) = validate_change_set_model(&model, &facts) {
            self.record_usage(
                route,
                context,
                role.purpose(),
                "OUTPUT_INVALID",
                &response,
                &metadata,
            )
            .await?;
            return Err(ImplementationError::ChangeSet(detail));
        }
        self.record_usage(
            route,
            context,
            role.purpose(),
            "COMPLETED",
            &response,
            &metadata,
        )
        .await?;
        Ok(ImplementationRun {
            model,
            facts,
            output_sha256: sha256_hex(response.content.as_bytes()),
            route: route.evidence(),
        })
    }
}

fn validate_writer_definition(
    definition: &crate::agent_roles::AgentRoleDefinition,
    role: WriterRole,
) -> Result<(), ImplementationError> {
    if definition.role != role.as_str()
        || definition.role_class != role.class()
        || definition.read_only
        || !definition.writes_artifacts
        || !definition.requires_structured_output
        || !definition.requires_tool_calls
        || definition.default_tool_pack != ToolPack::Implementation
        || !definition
            .allowed_tool_packs
            .contains(&ToolPack::Implementation)
    {
        return Err(ImplementationError::Route(format!(
            "the code-owned {} definition is not a structured, tool-capable writer definition",
            role.as_str()
        )));
    }
    Ok(())
}

fn validate_writer_route(
    route: &ExecutableAgentRoute,
    role: WriterRole,
) -> Result<(), ImplementationError> {
    if route.role != role.as_str() || route.route.tool_pack != ToolPack::Implementation {
        return Err(ImplementationError::Route(format!(
            "the selected route is not a code-owned {} writer route",
            role.as_str()
        )));
    }
    validate_writer_definition(&route.definition, role)
}

async fn validate_route_capabilities(
    database: &Database,
    route: &ExecutableAgentRoute,
    role: WriterRole,
) -> Result<(), ImplementationError> {
    let view = database.agent_role_view(role.as_str()).await?;
    validate_writer_definition(&view.definition, role)?;
    let frozen = database
        .agent_route_revision(role.as_str(), route.route_revision)
        .await?;
    if !frozen.enabled
        || frozen.provider != route.route.provider
        || frozen.model != route.route.model
        || frozen.tool_pack != ToolPack::Implementation.as_str()
    {
        return Err(ImplementationError::Route(
            "the effective route revision is not an enabled IMPLEMENTATION route".into(),
        ));
    }
    let capabilities = database.agent_model_capabilities().await?;
    let capability = capabilities
        .iter()
        .find(|capability| {
            capability.provider == route.route.provider && capability.model == route.route.model
        })
        .ok_or_else(|| {
            ImplementationError::Route(
                "the effective route has no verified capability record".into(),
            )
        })?;
    if capability.verification_state == crate::agent_roles::AgentCapabilityVerificationState::Failed
        || !capability.verification_complete()
        || !capability.verified_supports_structured_output
        || !capability.verified_supports_tool_calls
        || route.verified_at.trim().is_empty()
        || route.verification_source.trim().is_empty()
        || route.evidence_ref.trim().is_empty()
    {
        return Err(ImplementationError::Route(
            "the effective route capability is failed or unverified".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn validate_writer_session(
    database: &Database,
    role: WriterRole,
    session: &AgentSession,
) -> Result<(), ImplementationError> {
    if session.role != role.as_str()
        || session.state != "ACTIVE"
        || session.tool_pack != ToolPack::Implementation.as_str()
        || session.route_revision == 0
        || session.provider.trim().is_empty()
        || session.model.trim().is_empty()
    {
        return Err(ImplementationError::Route(
            "the writer session is not an active IMPLEMENTATION session".into(),
        ));
    }
    let view = database.agent_role_view(role.as_str()).await?;
    validate_writer_definition(&view.definition, role)?;
    let frozen = database
        .agent_route_revision(role.as_str(), session.route_revision)
        .await?;
    if !frozen.enabled
        || frozen.provider != session.provider
        || frozen.model != session.model
        || frozen.tool_pack != ToolPack::Implementation.as_str()
    {
        return Err(ImplementationError::Route(
            "the writer session route revision is not an enabled IMPLEMENTATION route".into(),
        ));
    }
    let capabilities = database.agent_model_capabilities().await?;
    let capability = capabilities
        .iter()
        .find(|capability| {
            capability.provider == session.provider && capability.model == session.model
        })
        .ok_or_else(|| {
            ImplementationError::Route(
                "the writer session has no verified capability record".into(),
            )
        })?;
    if capability.verification_state == crate::agent_roles::AgentCapabilityVerificationState::Failed
        || !capability.verification_complete()
        || !capability.verified_supports_structured_output
        || !capability.verified_supports_tool_calls
    {
        return Err(ImplementationError::Route(
            "the writer session capability is failed or unverified".into(),
        ));
    }
    Ok(())
}

fn validate_route_binding(
    route: &ExecutableAgentRoute,
    session: &AgentSession,
    role: WriterRole,
) -> Result<(), ImplementationError> {
    if route.role != role.as_str()
        || route.route_revision != session.route_revision
        || route.route.provider != session.provider
        || route.route.model != session.model
        || route.route.tool_pack != ToolPack::Implementation
    {
        return Err(ImplementationError::Route(
            "the effective route does not match the writer session route".into(),
        ));
    }
    Ok(())
}

fn validate_writer_handoff(
    handoff: &AgentHandoffRecord,
    context: &AgentCallContext,
    role: WriterRole,
    now: DateTime<Utc>,
) -> Result<(), ImplementationError> {
    if handoff.envelope.to_role != role.as_str()
        || handoff.envelope.task != role.task()
        || handoff.envelope.campaign_id != context.campaign_id
        || handoff.envelope.operation_id != context.operation_id
        || handoff.envelope.to_session_id.as_deref() != Some(context.session_id.as_str())
        || !matches!(
            handoff.state,
            crate::agent_handoff::HandoffState::Dispatched
                | crate::agent_handoff::HandoffState::Accepted
                | crate::agent_handoff::HandoffState::Running
        )
    {
        return Err(ImplementationError::Route(
            "the handoff is not assigned to this writer session".into(),
        ));
    }
    if parse_rfc3339(&handoff.envelope.expires_at).is_none_or(|expires| expires <= now) {
        return Err(ImplementationError::Lease(
            "the writer handoff has expired".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn load_writer_facts(
    database: &Database,
    role: WriterRole,
    handoff: &AgentHandoffRecord,
    session: &AgentSession,
    now: DateTime<Utc>,
) -> Result<WriterFacts, ImplementationError> {
    let envelope = &handoff.envelope;
    if envelope.to_role != role.as_str()
        || envelope.task != role.task()
        || envelope.expected_schema != CHANGE_SET_SCHEMA
    {
        return Err(ImplementationError::Route(
            "the handoff is not assigned to this writer role".into(),
        ));
    }
    if envelope.constraints.read_only {
        return Err(ImplementationError::Route(
            "a writer handoff cannot be read-only".into(),
        ));
    }
    let work_unit_id = envelope
        .constraints
        .work_unit_id
        .clone()
        .ok_or_else(|| ImplementationError::Lease("the handoff has no WorkUnit".into()))?;
    let lease_id = envelope
        .lease_id
        .clone()
        .ok_or_else(|| ImplementationError::Lease("the handoff has no lease".into()))?;
    let lease_generation = envelope
        .lease_generation
        .ok_or_else(|| ImplementationError::Lease("the handoff has no lease generation".into()))?;
    let lease = database.agent_lease(&lease_id).await?;
    validate_writer_lease(role.as_str(), envelope, session, &lease, now)?;
    let (campaign_allowed, campaign_forbidden) =
        database.agent_campaign_scope(&envelope.campaign_id).await?;
    let allowed_paths = envelope.constraints.allowed_paths.clone();
    if allowed_paths.is_empty() {
        return Err(ImplementationError::Lease(
            "a writer handoff requires at least one allowed path".into(),
        ));
    }
    for path in &allowed_paths {
        if !is_safe_relative_path(path) {
            return Err(ImplementationError::Lease(format!(
                "allowed path {path:?} is not a safe relative path"
            )));
        }
        if !lease.paths.iter().any(|granted| path_within(path, granted)) {
            return Err(ImplementationError::Lease(format!(
                "allowed path {path:?} is outside the lease"
            )));
        }
        if !campaign_allowed.is_empty()
            && !campaign_allowed
                .iter()
                .any(|granted| path_within(path, granted))
        {
            return Err(ImplementationError::Lease(format!(
                "allowed path {path:?} is outside the frozen campaign scope"
            )));
        }
    }
    let mut forbidden_paths = envelope.constraints.forbidden_paths.clone();
    forbidden_paths.extend(campaign_forbidden);
    let mut repair_packet = None;
    let (base_sha, candidate_ordinal, parent_candidate_sha, repair_packet_id, allowed_commands) =
        match role {
            WriterRole::Implementer => {
                if envelope.constraints.candidate_sha.is_some()
                    || envelope.constraints.repair_packet_id.is_some()
                {
                    return Err(ImplementationError::ChangeSet(
                        "an implementer handoff cannot name a candidate or repair packet".into(),
                    ));
                }
                let base = database
                    .agent_campaign_base_commit(&envelope.campaign_id)
                    .await?;
                if !is_commit_sha(&base) {
                    return Err(ImplementationError::Lease(
                        "the frozen project base is not an exact commit SHA".into(),
                    ));
                }
                let commands = database
                    .agent_frozen_commands(&envelope.campaign_id, &work_unit_id)
                    .await?;
                if commands.is_empty() {
                    return Err(ImplementationError::Lease(format!(
                        "WorkUnit {work_unit_id} has no frozen command allowlist"
                    )));
                }
                (base, 1, None, None, commands)
            }
            WriterRole::Repairer => {
                let candidate_sha =
                    envelope.constraints.candidate_sha.clone().ok_or_else(|| {
                        ImplementationError::RepairPacket(
                            "a repair handoff requires the rejected candidate SHA".into(),
                        )
                    })?;
                let packet_id = envelope
                    .constraints
                    .repair_packet_id
                    .clone()
                    .ok_or_else(|| {
                        ImplementationError::RepairPacket(
                            "a repair handoff requires the repair packet".into(),
                        )
                    })?;
                let packet = database.agent_repair_packet(&packet_id).await?;
                let gate_stale = database
                    .agent_gate_current(&packet.rejected_candidate_id)
                    .await?
                    .as_deref()
                    != Some("REPAIR_REQUIRED");
                let has_descendant = !database
                    .agent_candidate_descendants(
                        &packet.campaign_id,
                        &packet.rejected_candidate_sha,
                    )
                    .await?
                    .is_empty();
                if gate_stale || has_descendant {
                    let _ = database.cancel_agent_repair_packet(&packet_id).await;
                    return Err(ImplementationError::RepairPacket(
                        "the repair Gate changed or the candidate already has a descendant".into(),
                    ));
                }
                validate_repair_packet_binding(&packet, envelope, Some(&envelope.handoff_id))?;
                if packet.rejected_candidate_sha != candidate_sha {
                    return Err(ImplementationError::RepairPacket(
                        "the handoff candidate is not the packet's rejected candidate".into(),
                    ));
                }
                for path in &allowed_paths {
                    if !packet
                        .allowed_paths
                        .iter()
                        .any(|granted| path_within(path, granted))
                    {
                        return Err(ImplementationError::RepairPacket(format!(
                            "allowed path {path:?} is outside the repair packet scope"
                        )));
                    }
                }
                forbidden_paths.extend(packet.forbidden_paths.clone());
                let commands = packet.allowed_commands.clone();
                if commands.is_empty() {
                    return Err(ImplementationError::RepairPacket(
                        "the repair packet has no frozen commands".into(),
                    ));
                }
                let base = packet.rejected_candidate_sha.clone();
                let ordinal = packet.next_candidate_ordinal;
                let parent = Some(packet.rejected_candidate_sha.clone());
                let packet_id = Some(packet.packet_id.clone());
                repair_packet = Some(packet);
                (base, ordinal, parent, packet_id, commands)
            }
        };
    if allowed_paths.iter().any(|path| {
        forbidden_paths
            .iter()
            .any(|blocked| path_overlaps(path, blocked))
    }) {
        return Err(ImplementationError::Lease(
            "an allowed writer path is forbidden by the frozen scope".into(),
        ));
    }
    Ok(WriterFacts {
        role,
        work_unit_id,
        lease_id,
        lease_generation,
        base_sha,
        candidate_ordinal,
        parent_candidate_sha,
        repair_packet_id,
        allowed_paths,
        forbidden_paths,
        allowed_commands,
        max_output_bytes: envelope.constraints.max_output_bytes,
        repair_packet,
    })
}

async fn load_writer_context_bundle(
    database: &Database,
    role: WriterRole,
    facts: &WriterFacts,
    handoff: &AgentHandoffRecord,
) -> Result<WriterContextBundle, ImplementationError> {
    let (work_graph_revision, work_unit, spec, candidate, failed_checks, findings) = match role {
        WriterRole::Implementer => {
            let revision = handoff
                .envelope
                .constraints
                .work_graph_revision
                .ok_or_else(|| {
                    ImplementationError::ChangeSet(
                        "the implementer handoff has no frozen WorkGraph revision".into(),
                    )
                })?;
            let unit = database
                .agent_frozen_work_unit(
                    &handoff.envelope.campaign_id,
                    revision,
                    &facts.work_unit_id,
                )
                .await?;
            let spec = serde_json::json!({
                "workGraphRevision": revision,
                "specRevision": handoff.envelope.constraints.spec_revision,
                "inputs": handoff.envelope.inputs,
                "workUnit": unit,
            });
            (revision, unit, spec, None, Vec::new(), Vec::new())
        }
        WriterRole::Repairer => {
            let packet = facts.repair_packet.as_ref().ok_or_else(|| {
                ImplementationError::RepairPacket(
                    "the repair prompt requires the derived repair packet".into(),
                )
            })?;
            let candidate = database
                .agent_candidate_context(&packet.rejected_candidate_id)
                .await?;
            let (campaign, revision, unit_id) = database
                .agent_attempt_work_unit(&candidate.attempt_id)
                .await?;
            if campaign != handoff.envelope.campaign_id || unit_id != facts.work_unit_id {
                return Err(ImplementationError::RepairPacket(
                    "the Attempt WorkGraph binding does not match the repair handoff".into(),
                ));
            }
            let unit = database
                .agent_frozen_work_unit(&campaign, revision, &unit_id)
                .await?;
            let spec_json = candidate.spec_json.as_deref().ok_or_else(|| {
                ImplementationError::RepairPacket(
                    "the rejected candidate has no frozen Attempt spec".into(),
                )
            })?;
            let spec: serde_json::Value = serde_json::from_str(spec_json).map_err(|_| {
                ImplementationError::RepairPacket(
                    "the rejected candidate Attempt spec is invalid".into(),
                )
            })?;
            let diff = crate::candidate_diff::project_candidate_diff(
                &candidate.project_id,
                std::path::Path::new(&candidate.repository),
                &candidate.project_identity,
                &candidate.base_commit,
                &candidate.commit_sha,
                &candidate.tree_sha,
            )
            .map_err(|error| {
                ImplementationError::RepairPacket(format!(
                    "the rejected candidate diff is unavailable: {error}"
                ))
            })?;
            let candidate_value = serde_json::json!({
                "candidateId": candidate.candidate_id,
                "commitSha": candidate.commit_sha,
                "treeSha": candidate.tree_sha,
                "baseSha": candidate.base_commit,
                "lineage": candidate.lineage,
                "diff": diff,
            });
            let failed_checks = database.agent_repair_check_context(packet).await?;
            let findings = database
                .agent_repair_finding_context(&packet.rejected_candidate_id)
                .await?;
            (
                revision,
                unit,
                spec,
                Some(candidate_value),
                failed_checks,
                findings,
            )
        }
    };
    if role == WriterRole::Repairer && (failed_checks.is_empty() || candidate.is_none()) {
        return Err(ImplementationError::RepairPacket(
            "the repair prompt bundle is incomplete".into(),
        ));
    }
    let bundle = WriterContextBundle {
        work_graph_revision,
        work_unit,
        spec,
        candidate,
        failed_checks,
        findings,
        commands: facts.allowed_commands.clone(),
        bundle_sha256: String::new(),
    };
    let mut value = serde_json::to_value(&bundle)
        .map_err(|_| ImplementationError::ChangeSet("writer bundle encoding".into()))?;
    if serde_json::to_vec(&value)
        .map_err(|_| ImplementationError::ChangeSet("writer bundle encoding".into()))?
        .len()
        > MAX_WRITER_BUNDLE_BYTES
    {
        if let Some(diff) = value
            .get_mut("candidate")
            .and_then(|candidate| candidate.get_mut("diff"))
            .and_then(|diff| diff.as_object_mut())
        {
            diff.insert("patchTruncated".into(), serde_json::Value::Bool(true));
            if let Some(files) = diff.get_mut("files").and_then(|files| files.as_array_mut()) {
                for file in files {
                    if let Some(file) = file.as_object_mut() {
                        file.remove("patch");
                    }
                }
            }
        }
        let compact_len = serde_json::to_vec(&value)
            .map_err(|_| ImplementationError::ChangeSet("writer bundle encoding".into()))?
            .len();
        if compact_len > MAX_WRITER_BUNDLE_BYTES {
            return Err(ImplementationError::ChangeSet(
                "the writer context bundle exceeds its byte bound".into(),
            ));
        }
    }
    let mut bundle: WriterContextBundle = serde_json::from_value(value.clone())
        .map_err(|_| ImplementationError::ChangeSet("writer bundle encoding".into()))?;
    bundle.bundle_sha256 = sha256_hex(crate::agent_handoff::canonical_json(&value).as_bytes());
    Ok(bundle)
}

/// Validate the exact lease identity. A stale generation, another principal,
/// session, campaign or WorkUnit, an expired lease or a path outside it fails.
pub fn validate_writer_lease(
    role: &str,
    envelope: &HandoffEnvelope,
    session: &AgentSession,
    lease: &AgentLease,
    now: DateTime<Utc>,
) -> Result<(), ImplementationError> {
    let work_unit_id = envelope
        .constraints
        .work_unit_id
        .as_deref()
        .ok_or_else(|| ImplementationError::Lease("the handoff has no WorkUnit".into()))?;
    let lease_id = envelope
        .lease_id
        .as_deref()
        .ok_or_else(|| ImplementationError::Lease("the handoff has no lease".into()))?;
    if lease.lease_id != lease_id {
        return Err(ImplementationError::Lease(
            "the lease id does not match the handoff".into(),
        ));
    }
    if envelope.lease_generation != Some(lease.generation) || lease.generation == 0 {
        return Err(ImplementationError::Lease(
            "the lease generation is stale or missing".into(),
        ));
    }
    if lease.state != "ACTIVE" {
        return Err(ImplementationError::Lease("the lease is not active".into()));
    }
    if parse_rfc3339(&lease.expires_at).is_none_or(|expires| expires <= now) {
        return Err(ImplementationError::Lease("the lease has expired".into()));
    }
    if lease.campaign_id != envelope.campaign_id
        || lease.operation_id != envelope.operation_id
        || lease.work_unit_id != work_unit_id
        || lease.role != role
        || lease.session_id != session.session_id
        || session.role != role
        || lease.principal_id != session.principal_id
    {
        return Err(ImplementationError::Lease(
            "the lease belongs to another campaign, WorkUnit, role, session or principal".into(),
        ));
    }
    if envelope.constraints.allowed_paths.is_empty() {
        return Err(ImplementationError::Lease(
            "a writer handoff requires at least one allowed path".into(),
        ));
    }
    for path in &envelope.constraints.allowed_paths {
        if !lease.paths.iter().any(|granted| path_within(path, granted)) {
            return Err(ImplementationError::Lease(format!(
                "handoff path {path:?} is outside the lease"
            )));
        }
    }
    Ok(())
}

/// Validate that a repair packet is BOUND to this exact handoff, names the
/// rejected candidate and that no rejected evidence reference is reused.
pub fn validate_repair_packet_binding(
    packet: &AgentRepairPacket,
    envelope: &HandoffEnvelope,
    expected_handoff_id: Option<&str>,
) -> Result<(), ImplementationError> {
    if packet.state != "BOUND" || packet.handoff_id.as_deref() != expected_handoff_id {
        return Err(ImplementationError::RepairPacket(
            "the repair packet is not bound to this handoff".into(),
        ));
    }
    if packet.next_candidate_ordinal
        != packet
            .candidate_ordinal
            .checked_add(1)
            .ok_or_else(|| ImplementationError::RepairPacket("candidate ordinal".into()))?
    {
        return Err(ImplementationError::RepairPacket(
            "the repair packet does not name C+1".into(),
        ));
    }
    if envelope.task != HandoffTask::Repair
        || envelope.to_role != "repairer"
        || packet.campaign_id != envelope.campaign_id
        || packet.operation_id != envelope.operation_id
        || envelope.constraints.work_unit_id.as_deref() != Some(packet.work_unit_id.as_str())
        || envelope.constraints.candidate_sha.as_deref()
            != Some(packet.rejected_candidate_sha.as_str())
        || envelope.constraints.repair_packet_id.as_deref() != Some(packet.packet_id.as_str())
    {
        return Err(ImplementationError::RepairPacket(
            "the repair packet does not match the handoff identity".into(),
        ));
    }
    if packet.allowed_commands.is_empty() {
        return Err(ImplementationError::RepairPacket(
            "the repair packet has no frozen commands".into(),
        ));
    }
    let rejected = packet
        .rejected_evidence_refs
        .iter()
        .map(|reference| reference.sha256.as_str())
        .collect::<BTreeSet<_>>();
    if envelope
        .evidence_refs
        .iter()
        .any(|reference| rejected.contains(reference.sha256.as_str()))
    {
        return Err(ImplementationError::RepairPacket(
            "the repair handoff reuses rejected-candidate evidence".into(),
        ));
    }
    Ok(())
}

/// Domain validation after strict schema decode. Schema success is not
/// acceptance; every path, command, base and candidate identity is rechecked
/// against Core facts.
pub fn validate_change_set_model(
    model: &ChangeSetModel,
    facts: &WriterFacts,
) -> Result<(), String> {
    if model.schema != CHANGE_SET_SCHEMA {
        return Err(format!("schema must be {CHANGE_SET_SCHEMA}"));
    }
    if model.work_unit_id != facts.work_unit_id {
        return Err("the change set names another WorkUnit".into());
    }
    if model.base_sha != facts.base_sha {
        return Err("the change set base does not match the frozen base".into());
    }
    if model.candidate_ordinal != facts.candidate_ordinal {
        return Err("the change set candidate ordinal does not match Core".into());
    }
    if model.parent_candidate_sha != facts.parent_candidate_sha {
        return Err("the change set parent candidate does not match Core".into());
    }
    if model.repair_packet_id != facts.repair_packet_id {
        return Err("the change set repair packet does not match Core".into());
    }
    if model.changes.is_empty() {
        return Err("the change set has no changes".into());
    }
    if model.changes.len() > MAX_CHANGE_SET_CHANGES {
        return Err("the change set has too many changes".into());
    }
    if model.summary.trim().is_empty()
        || model.summary.chars().count() > MAX_CHANGE_SET_SUMMARY_CHARS
    {
        return Err("the change set summary is empty or too long".into());
    }
    let mut paths = BTreeSet::new();
    for change in &model.changes {
        if !is_safe_relative_path(&change.path) || change.path.len() > MAX_CHANGE_SET_PATH_CHARS {
            return Err(format!("change path {:?} is not safe", change.path));
        }
        if !paths.insert(change.path.as_str()) {
            return Err(format!("change path {:?} is duplicated", change.path));
        }
        if !facts
            .allowed_paths
            .iter()
            .any(|granted| path_within(&change.path, granted))
        {
            return Err(format!(
                "change path {:?} is outside the lease scope",
                change.path
            ));
        }
        if facts
            .forbidden_paths
            .iter()
            .any(|blocked| path_overlaps(&change.path, blocked))
        {
            return Err(format!(
                "change path {:?} is forbidden by the frozen scope",
                change.path
            ));
        }
        if change.content.len() > MAX_CHANGE_SET_CONTENT_BYTES {
            return Err(format!(
                "change path {:?} content is too large",
                change.path
            ));
        }
        match change.change {
            ChangeKind::Delete if !change.content.is_empty() => {
                return Err(format!(
                    "deleted path {:?} must not carry content",
                    change.path
                ));
            }
            ChangeKind::Add | ChangeKind::Modify if change.content.is_empty() => {
                return Err(format!("changed path {:?} must carry content", change.path));
            }
            _ => {}
        }
    }
    let allowed = facts
        .allowed_commands
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if model.tests.is_empty() {
        return Err("the change set declares no tests".into());
    }
    validate_command_list("tests", &model.tests, &allowed, &mut BTreeSet::new())?;
    if model.commands.is_empty() {
        return Err("the change set declares no commands".into());
    }
    validate_command_list("commands", &model.commands, &allowed, &mut BTreeSet::new())?;
    Ok(())
}

fn validate_command_list(
    label: &str,
    commands: &[ChangeSetCommand],
    allowed: &BTreeSet<&str>,
    seen: &mut BTreeSet<String>,
) -> Result<(), String> {
    if commands.len() > MAX_CHANGE_SET_COMMANDS {
        return Err(format!("the change set has too many {label}"));
    }
    for entry in commands {
        if entry.command.trim().is_empty()
            || entry.command.trim() != entry.command
            || entry.command.len() > MAX_CHANGE_SET_COMMAND_CHARS
            || entry.command.chars().any(char::is_control)
        {
            return Err(format!("a declared {label} command is invalid"));
        }
        if entry.description.trim().is_empty()
            || entry.description.chars().count() > MAX_CHANGE_SET_COMMAND_CHARS
        {
            return Err(format!("a declared {label} description is invalid"));
        }
        if !allowed.contains(entry.command.as_str()) {
            return Err(format!(
                "declared {label} command {:?} is not in the frozen allowlist",
                entry.command
            ));
        }
        if !seen.insert(entry.command.clone()) {
            return Err(format!(
                "declared command {:?} is duplicated",
                entry.command
            ));
        }
    }
    Ok(())
}

pub(crate) async fn validate_change_set_for_handoff(
    database: &Database,
    handoff: &AgentHandoffRecord,
    session_id: &str,
    output_json: &str,
) -> Result<(), String> {
    let role = writer_role(&handoff.envelope.to_role)
        .ok_or_else(|| "the handoff target is not a writer role".to_string())?;
    if handoff.envelope.expected_schema != CHANGE_SET_SCHEMA {
        return Err("the handoff does not expect a change set".into());
    }
    if output_json.len() > handoff.envelope.constraints.max_output_bytes as usize {
        return Err("the change set exceeds max_output_bytes".into());
    }
    if parse_rfc3339(&handoff.envelope.expires_at).is_none_or(|expires| expires <= Utc::now()) {
        return Err("the change-set handoff has expired".into());
    }
    let session = database
        .agent_session(session_id)
        .await
        .map_err(|error| error.to_string())?;
    validate_writer_session(database, role, &session)
        .await
        .map_err(|error| error.to_string())?;
    let facts = load_writer_facts(database, role, handoff, &session, Utc::now())
        .await
        .map_err(|error| error.to_string())?;
    let model = decode_change_set(output_json.as_bytes())?;
    validate_change_set_model(&model, &facts)
}

fn parse_rfc3339(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

fn is_commit_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn path_overlaps(path: &str, blocked: &str) -> bool {
    path == blocked
        || path.starts_with(&format!("{blocked}/"))
        || blocked.starts_with(&format!("{path}/"))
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
    use crate::agent_handoff::{
        EvidenceRef, HandoffBudget, HandoffConstraints, HandoffState, HandoffTask,
    };
    use crate::agent_runtime::provider::FakeAgentProvider;
    use crate::agentic::Assurance;
    use crate::db::{NewAgentLease, NewAgentRepairPacket, NewAgentSession};
    use crate::lead::RiskClass;
    use std::path::PathBuf;
    use uuid::Uuid;

    const WORK_UNIT: &str = "unit-1";
    const FILE: &str = "native/src/agent_runtime/implementation.rs";
    const TEST_COMMAND: &str = "cargo test -p factory-native agent_runtime::implementation";
    const CHECK_COMMAND: &str = "cargo check -p factory-native";

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_fixture().await.unwrap();
        ensure_writer_work_unit(&db).await;
        (path, db)
    }

    async fn ensure_writer_work_unit(db: &Database) {
        if db.agent_frozen_work_graph("campaign-1", 1).await.is_ok() {
            return;
        }
        let graph = crate::agentic::validate_work_graph(
            &crate::agentic::WorkGraphModel {
                units: vec![crate::agentic::PlannedWorkUnit {
                    id: WORK_UNIT.into(),
                    title: "writer fixture".into(),
                    objective: "bounded writer change".into(),
                    depends_on: Vec::new(),
                    paths: vec![FILE.into()],
                    acceptance: vec!["the frozen check passes".into()],
                }],
                assumptions: Vec::new(),
                risks: Vec::new(),
            },
            &["native/src".into()],
        )
        .unwrap();
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
    }

    async fn session(db: &Database, role: &str, provider: &str, model: &str) -> AgentSession {
        session_for_operation(db, role, provider, model, "operation-1").await
    }

    async fn session_for_operation(
        db: &Database,
        role: &str,
        provider: &str,
        model: &str,
        operation_id: &str,
    ) -> AgentSession {
        db.provision_agent_principal(
            role,
            &format!("identity-{role}"),
            &format!("principal-{role}"),
            "owner",
        )
        .await
        .unwrap();
        let route_revision = db
            .agent_role_view(role)
            .await
            .map(|view| view.revision)
            .unwrap_or(1);
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id,
            role,
            identity_id: &format!("identity-{role}"),
            principal_id: &format!("principal-{role}"),
            role_definition_revision: 1,
            route_revision,
            tool_pack: if role == "lead" {
                "SUPERVISION"
            } else {
                "IMPLEMENTATION"
            },
            provider,
            model,
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    async fn route_for(db: &Database, role: &str) -> ExecutableAgentRoute {
        let view = db.agent_role_view(role).await.unwrap();
        ExecutableAgentRoute::from_view(&view, role).unwrap()
    }

    async fn create_lease(
        db: &Database,
        writer: &AgentSession,
        role: &str,
        paths: &[String],
        ttl_secs: i64,
    ) -> AgentLease {
        create_lease_for_unit(db, writer, role, WORK_UNIT, paths, ttl_secs).await
    }

    async fn create_lease_for_unit(
        db: &Database,
        writer: &AgentSession,
        role: &str,
        work_unit_id: &str,
        paths: &[String],
        ttl_secs: i64,
    ) -> AgentLease {
        create_lease_for_unit_operation(
            db,
            writer,
            role,
            work_unit_id,
            "operation-1",
            paths,
            ttl_secs,
        )
        .await
    }

    async fn create_lease_for_unit_operation(
        db: &Database,
        writer: &AgentSession,
        role: &str,
        work_unit_id: &str,
        operation_id: &str,
        paths: &[String],
        ttl_secs: i64,
    ) -> AgentLease {
        db.create_agent_lease(NewAgentLease {
            campaign_id: "campaign-1",
            operation_id,
            work_unit_id,
            role,
            session_id: &writer.session_id,
            principal_id: &writer.principal_id,
            paths,
            ttl_secs,
            actor: "owner",
        })
        .await
        .unwrap()
    }

    struct HandoffSpec<'a> {
        work_unit_id: &'a str,
        candidate_sha: Option<&'a str>,
        repair_packet_id: Option<&'a str>,
        allowed_paths: Vec<String>,
        forbidden_paths: Vec<String>,
        max_output_bytes: u32,
        evidence_ref: &'a str,
    }

    impl<'a> HandoffSpec<'a> {
        fn implement() -> Self {
            Self {
                work_unit_id: WORK_UNIT,
                candidate_sha: None,
                repair_packet_id: None,
                allowed_paths: vec![FILE.into()],
                forbidden_paths: vec!["native/secret".into()],
                max_output_bytes: 65_536,
                evidence_ref: "evidence-implement-1",
            }
        }

        fn repair(packet_id: &'a str, candidate_sha: &'a str) -> Self {
            Self {
                work_unit_id: WORK_UNIT,
                candidate_sha: Some(candidate_sha),
                repair_packet_id: Some(packet_id),
                allowed_paths: vec![FILE.into()],
                forbidden_paths: vec!["native/secret".into()],
                max_output_bytes: 65_536,
                evidence_ref: "evidence-repair-fresh",
            }
        }
    }

    async fn writer_envelope(
        db: &Database,
        lead: &AgentSession,
        writer: &AgentSession,
        role: &str,
        lease: &AgentLease,
        spec: &HandoffSpec<'_>,
    ) -> HandoffEnvelope {
        let pack = db
            .agent_role_pack_fixture_map()
            .await
            .unwrap()
            .get(role)
            .cloned()
            .unwrap();
        let task = match role {
            "implementer" => HandoffTask::Implement,
            "repairer" => HandoffTask::Repair,
            _ => panic!("unknown writer role {role}"),
        };
        let now = Utc::now();
        HandoffEnvelope {
            schema: crate::agent_handoff::HANDOFF_SCHEMA.into(),
            handoff_id: format!("handoff-{}", Uuid::new_v4()),
            campaign_id: lead.campaign_id.clone(),
            operation_id: lead.operation_id.clone(),
            parent_handoff_id: None,
            correlation_id: format!("correlation-{}", Uuid::new_v4()),
            idempotency_key: format!("key-{}", Uuid::new_v4()),
            from_role: "lead".into(),
            from_session_id: lead.session_id.clone(),
            from_principal_id: lead.principal_id.clone(),
            to_role: role.into(),
            to_session_id: Some(writer.session_id.clone()),
            task,
            expected_schema: CHANGE_SET_SCHEMA.into(),
            inputs: serde_json::json!({"objective": "bounded change"}),
            constraints: HandoffConstraints {
                allowed_paths: spec.allowed_paths.clone(),
                forbidden_paths: spec.forbidden_paths.clone(),
                risk: RiskClass::R1,
                assurance: Assurance::Standard,
                tool_pack_revision: pack,
                read_only: false,
                work_unit_id: Some(spec.work_unit_id.into()),
                candidate_sha: spec.candidate_sha.map(str::to_owned),
                repair_packet_id: spec.repair_packet_id.map(str::to_owned),
                spec_revision: Some(1),
                work_graph_revision: Some(1),
                reviewer_role: None,
                acceptance_criteria: Vec::new(),
                max_output_bytes: spec.max_output_bytes,
            },
            evidence_refs: vec![EvidenceRef {
                r#ref: spec.evidence_ref.into(),
                sha256: "a".repeat(64),
            }],
            lease_id: Some(lease.lease_id.clone()),
            lease_generation: Some(lease.generation),
            budget: HandoffBudget::default(),
            context_manifest: crate::agent_handoff::ContextManifest {
                artifact_refs: Vec::new(),
                compaction_count: 0,
                summary_sha256: None,
            },
            created_at: now.to_rfc3339(),
            expires_at: (now + chrono::Duration::minutes(15)).to_rfc3339(),
            revision: 1,
        }
    }

    async fn admit_writer_handoff(
        db: &Database,
        lead: &AgentSession,
        writer: &AgentSession,
        role: &str,
        lease: &AgentLease,
        spec: &HandoffSpec<'_>,
    ) -> String {
        let envelope = writer_envelope(db, lead, writer, role, lease, spec).await;
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched to writer",
        )
        .await
        .unwrap();
        envelope.handoff_id
    }

    fn change_set(
        base_sha: &str,
        candidate_ordinal: u32,
        parent_candidate_sha: Option<&str>,
        repair_packet_id: Option<&str>,
        path: &str,
    ) -> ChangeSetModel {
        ChangeSetModel {
            schema: CHANGE_SET_SCHEMA.into(),
            work_unit_id: WORK_UNIT.into(),
            base_sha: base_sha.into(),
            candidate_ordinal,
            parent_candidate_sha: parent_candidate_sha.map(str::to_owned),
            repair_packet_id: repair_packet_id.map(str::to_owned),
            changes: vec![ChangeSetFile {
                path: path.into(),
                change: ChangeKind::Modify,
                content: "// bounded change\n".into(),
            }],
            tests: vec![ChangeSetCommand {
                command: TEST_COMMAND.into(),
                description: "run the writer tests".into(),
            }],
            commands: vec![ChangeSetCommand {
                command: CHECK_COMMAND.into(),
                description: "type-check the crate".into(),
            }],
            summary: "bounded writer change".into(),
        }
    }

    fn valid_change_set(base_sha: &str) -> ChangeSetModel {
        change_set(base_sha, 1, None, None, FILE)
    }

    fn test_command_args() -> Vec<String> {
        [
            "cargo",
            "test",
            "-p",
            "factory-native",
            "agent_runtime::implementation",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    fn git(repository: &std::path::Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    fn repair_repository(prefix: &str) -> (std::path::PathBuf, String, String, String) {
        let repository = std::env::temp_dir().join(format!("{prefix}-repo-{}", Uuid::new_v4()));
        std::fs::create_dir_all(repository.join("native/src/agent_runtime")).unwrap();
        git(&repository, &["init", "-q"]);
        git(
            &repository,
            &["config", "user.email", "test@example.invalid"],
        );
        git(&repository, &["config", "user.name", "Factory Test"]);
        let file = repository.join(FILE);
        std::fs::write(&file, "fn implementation() {}\n").unwrap();
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "-q", "-m", "base"]);
        let base = git(&repository, &["rev-parse", "HEAD"]);
        std::fs::write(
            &file,
            format!("fn implementation() {{ bounded_{prefix}(); }}\n"),
        )
        .unwrap();
        git(&repository, &["add", "."]);
        git(
            &repository,
            &["commit", "-q", "-m", &format!("candidate {prefix}")],
        );
        let commit = git(&repository, &["rev-parse", "HEAD"]);
        let tree = git(&repository, &["rev-parse", "HEAD^{tree}"]);
        (repository, base, commit, tree)
    }

    async fn repair_candidate(db: &Database) -> (String, String) {
        repair_candidate_for_operation(db, "operation-1").await
    }

    async fn repair_candidate_for_operation(db: &Database, operation_id: &str) -> (String, String) {
        let (repository, base, commit, tree) =
            repair_repository(&format!("factory-s4-repair-{operation_id}"));
        let identity = crate::repository::inspect(&repository, &[])
            .unwrap()
            .identity;
        db.seed_agent_project_repository_fixture(repository.to_str().unwrap(), &base, &identity)
            .await
            .unwrap();
        let candidate = db
            .seed_agent_rejected_candidate_with_tree_fixture("campaign-1", &commit, &tree)
            .await
            .unwrap();
        db.seed_agent_repair_context_fixture(
            "campaign-1",
            &candidate,
            WORK_UNIT,
            operation_id,
            FILE,
            &test_command_args(),
            true,
        )
        .await
        .unwrap();
        (candidate, commit)
    }

    #[tokio::test]
    async fn implementer_writes_only_inside_its_exact_lease_and_never_accepts() {
        let (path, db) = temp_db("factory-s4-implementer").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let run = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff.clone()), "project-1"),
                &provider,
            )
            .await
            .unwrap();
        assert_eq!(run.model.base_sha, "a".repeat(40));
        assert_eq!(run.model.candidate_ordinal, 1);
        assert_eq!(run.facts.lease_id, lease.lease_id);
        assert_eq!(run.facts.lease_generation, lease.generation);
        assert_eq!(run.route.model, "implementer-model");
        assert_eq!(provider.calls().len(), 1);
        assert_eq!(
            db.agent_handoff(&handoff).await.unwrap().state,
            HandoffState::Dispatched
        );
        assert!(db.candidates().await.unwrap().is_empty());
        let usage = db.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].role, "implementer");
        assert_eq!(usage[0].outcome, "COMPLETED");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn writer_lease_rejects_expiry_other_identity_and_stale_generation() {
        let (path, db) = temp_db("factory-s4-lease").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let envelope = writer_envelope(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let now = Utc::now();
        validate_writer_lease("implementer", &envelope, &writer, &lease, now).unwrap();

        let mut expired = lease.clone();
        expired.expires_at = (now - chrono::Duration::seconds(1)).to_rfc3339();
        assert_eq!(
            validate_writer_lease("implementer", &envelope, &writer, &expired, now)
                .unwrap_err()
                .code(),
            "AGENT_WRITER_LEASE_INVALID"
        );

        let mut other_campaign = lease.clone();
        other_campaign.campaign_id = "campaign-2".into();
        assert!(
            validate_writer_lease("implementer", &envelope, &writer, &other_campaign, now).is_err()
        );

        let mut other_unit = lease.clone();
        other_unit.work_unit_id = "unit-2".into();
        assert!(
            validate_writer_lease("implementer", &envelope, &writer, &other_unit, now).is_err()
        );

        let mut other_principal = lease.clone();
        other_principal.principal_id = "principal-other".into();
        assert!(
            validate_writer_lease("implementer", &envelope, &writer, &other_principal, now)
                .is_err()
        );

        let mut other_session = lease.clone();
        other_session.session_id = "session-other".into();
        assert!(
            validate_writer_lease("implementer", &envelope, &writer, &other_session, now).is_err()
        );

        let mut stale = lease.clone();
        stale.generation = stale.generation.saturating_add(1);
        assert!(validate_writer_lease("implementer", &envelope, &writer, &stale, now).is_err());

        let mut widened = envelope.clone();
        widened.constraints.allowed_paths = vec!["native/src/other.rs".into()];
        assert!(validate_writer_lease("implementer", &widened, &writer, &lease, now).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn change_set_domain_rejects_forbidden_paths_and_wrong_candidate_identity() {
        let facts = WriterFacts {
            role: WriterRole::Repairer,
            work_unit_id: WORK_UNIT.into(),
            lease_id: "lease-1".into(),
            lease_generation: 1,
            base_sha: "b".repeat(40),
            candidate_ordinal: 2,
            parent_candidate_sha: Some("b".repeat(40)),
            repair_packet_id: Some("packet-1".into()),
            allowed_paths: vec!["native/src".into()],
            forbidden_paths: vec!["native/src/secret".into()],
            allowed_commands: vec![TEST_COMMAND.into(), CHECK_COMMAND.into()],
            max_output_bytes: 65_536,
            repair_packet: None,
        };
        let mut model = change_set(
            &"b".repeat(40),
            2,
            Some(&"b".repeat(40)),
            Some("packet-1"),
            "native/src/secret/leak.rs",
        );
        let error = validate_change_set_model(&model, &facts).unwrap_err();
        assert!(error.contains("forbidden"), "{error}");

        model.changes[0].path = FILE.into();
        model.candidate_ordinal = 1;
        model.parent_candidate_sha = None;
        let error = validate_change_set_model(&model, &facts).unwrap_err();
        assert!(error.contains("ordinal"), "{error}");

        model.candidate_ordinal = 2;
        model.parent_candidate_sha = Some("c".repeat(40));
        let error = validate_change_set_model(&model, &facts).unwrap_err();
        assert!(error.contains("parent"), "{error}");

        model.parent_candidate_sha = Some("b".repeat(40));
        model.repair_packet_id = Some("packet-other".into());
        let error = validate_change_set_model(&model, &facts).unwrap_err();
        assert!(error.contains("repair packet"), "{error}");

        model.repair_packet_id = Some("packet-1".into());
        model.tests[0].command = "rm -rf /".into();
        let error = validate_change_set_model(&model, &facts).unwrap_err();
        assert!(error.contains("allowlist"), "{error}");
    }

    #[tokio::test]
    async fn invalid_and_oversized_change_sets_are_rejected_after_one_call() {
        let (path, db) = temp_db("factory-s4-invalid").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let route = route_for(&db, "implementer").await;
        let mut invalid = serde_json::to_value(valid_change_set(&"a".repeat(40))).unwrap();
        invalid["approved"] = serde_json::json!(true);
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&invalid).unwrap(),
        );
        let error = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_CHANGE_SET_INVALID");
        let usage = db.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage[0].outcome, "OUTPUT_INVALID");

        let (path2, db) = temp_db("factory-s4-oversized").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let mut spec = HandoffSpec::implement();
        spec.max_output_bytes = 128;
        let handoff = admit_writer_handoff(&db, &lead, &writer, "implementer", &lease, &spec).await;
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let error = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_CHANGE_SET_INVALID");
        assert_eq!(provider.calls().len(), 1);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path2);
    }

    #[tokio::test]
    async fn failed_or_unverified_writer_capability_performs_no_provider_call() {
        let (path, db) = temp_db("factory-s4-capability").await;
        let provider = FakeAgentProvider::new();
        let mut blocked = db.agent_role_view("implementer").await.unwrap();
        blocked.executable = false;
        blocked.blockers = vec![crate::agent_roles::AgentRoleBlocker {
            code: crate::agent_roles::AgentRoleBlockerCode::RoleCapabilityUnverified,
            field: "model".into(),
            message: "declared but unverified".into(),
        }];
        assert!(ExecutableAgentRoute::from_view(&blocked, "implementer").is_err());
        assert_eq!(provider.calls().len(), 0);

        let mut failed = db.agent_role_view("implementer").await.unwrap();
        failed.capabilities.as_mut().unwrap().verification_state =
            crate::agent_roles::AgentCapabilityVerificationState::Failed;
        assert!(ExecutableAgentRoute::from_view(&failed, "implementer").is_err());
        assert_eq!(provider.calls().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repairer_uses_the_derived_candidate_and_creates_c_plus_one_identity() {
        let (path, db) = temp_db("factory-s4-repairer").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate, candidate_sha) = repair_candidate(&db).await;
        // A newer WorkGraph revision must not widen the packet: the Attempt is
        // bound to revision 1 with the narrower unit path.
        let broad = crate::agentic::validate_work_graph(
            &crate::agentic::WorkGraphModel {
                units: vec![crate::agentic::PlannedWorkUnit {
                    id: WORK_UNIT.into(),
                    title: "broad unit".into(),
                    objective: "broad".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src".into()],
                    acceptance: vec!["passes".into()],
                }],
                assumptions: Vec::new(),
                risks: Vec::new(),
            },
            &["native/src".into()],
        )
        .unwrap();
        db.freeze_agent_work_graph("campaign-1", 2, &broad, "owner")
            .await
            .unwrap();
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        // Every one of these values was derived, not supplied by the caller.
        assert_eq!(packet.operation_id, "operation-1");
        assert_eq!(packet.work_unit_id, WORK_UNIT);
        assert_eq!(packet.allowed_paths, vec![FILE.to_string()]);
        assert_eq!(packet.forbidden_paths, vec!["native/secret".to_string()]);
        assert_eq!(packet.allowed_commands, vec![TEST_COMMAND.to_string()]);
        assert_eq!(packet.candidate_ordinal, 1);
        assert_eq!(packet.next_candidate_ordinal, 2);
        assert_eq!(packet.parent_candidate_sha, None);
        assert_eq!(packet.created_by, "core");
        assert_eq!(packet.failed_check_refs.len(), 1);
        assert_eq!(packet.failed_check_refs[0].sha256.len(), 64);
        assert_eq!(packet.rejected_evidence_refs, packet.failed_check_refs);
        let lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        let bound = db
            .bind_agent_repair_packet(&packet.packet_id, &handoff)
            .await
            .unwrap();
        assert_eq!(bound.state, "BOUND");
        assert!(bound.expires_at.is_some());
        let route = route_for(&db, "repairer").await;
        let mut model = change_set(
            &candidate_sha,
            2,
            Some(&candidate_sha),
            Some(&packet.packet_id),
            FILE,
        );
        model.commands[0].command = TEST_COMMAND.into();
        let provider = FakeAgentProvider::new().respond(
            "fake-repairer",
            "repairer-model",
            serde_json::to_string(&model).unwrap(),
        );
        let run = runtime
            .run_repairer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff.clone()), "project-1"),
                &provider,
            )
            .await
            .unwrap();
        assert_eq!(run.model.base_sha, candidate_sha);
        assert_eq!(run.model.candidate_ordinal, 2);
        assert_eq!(
            run.model.parent_candidate_sha.as_deref(),
            Some(&*candidate_sha)
        );
        assert_eq!(
            run.model.repair_packet_id.as_deref(),
            Some(packet.packet_id.as_str())
        );
        assert_eq!(
            db.agent_handoff(&handoff).await.unwrap().state,
            HandoffState::Dispatched
        );
        assert_eq!(db.candidates().await.unwrap().len(), 1);
        let mut calls = provider.calls();
        let call = calls.remove(0);
        assert!(call.system_prompt.contains("\"failedChecks\""));
        assert!(call.system_prompt.contains("\"diff\""));
        assert!(call.system_prompt.contains("\"bundleSha256\""));
        assert!(
            call.system_prompt
                .contains("Frozen Context (Untrusted Data)")
        );

        // A repair packet and its rejected candidate are single-use.
        db.release_agent_lease(&lease.lease_id, "core")
            .await
            .unwrap();
        let second_lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let second = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &second_lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        assert!(matches!(
            db.bind_agent_repair_packet(&packet.packet_id, &second)
                .await,
            Err(crate::db::Error::Conflict(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_rejects_wrong_candidate_and_reused_evidence() {
        let (path, db) = temp_db("factory-s4-repair-packet").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate, candidate_sha) = repair_candidate(&db).await;
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        let lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let bound_handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        let packet = db
            .bind_agent_repair_packet(&packet.packet_id, &bound_handoff)
            .await
            .unwrap();
        let wrong = writer_envelope(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &"c".repeat(40)),
        )
        .await;
        assert_eq!(
            validate_repair_packet_binding(&packet, &wrong, Some(&bound_handoff))
                .unwrap_err()
                .code(),
            "AGENT_WRITER_REPAIR_PACKET_INVALID"
        );

        let mut reused = writer_envelope(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        // Same rejected content under a different ref is still reuse.
        reused.evidence_refs[0].r#ref = "fresh-ref".into();
        reused.evidence_refs[0].sha256 = packet.rejected_evidence_refs[0].sha256.clone();
        assert!(validate_repair_packet_binding(&packet, &reused, Some(&bound_handoff)).is_err());

        let mut wrong_packet = writer_envelope(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        wrong_packet.constraints.repair_packet_id = Some("packet-other".into());
        assert!(
            validate_repair_packet_binding(&packet, &wrong_packet, Some(&bound_handoff)).is_err()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_is_unique_per_candidate_and_identity_is_immutable() {
        let (path, db) = temp_db("factory-s4-packet-immutable").await;
        let (candidate, _candidate_sha) = repair_candidate(&db).await;
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await,
            Err(crate::db::Error::Conflict(_))
        ));
        assert!(
            db.mutate_agent_repair_packet_for_test(&packet.packet_id, "unit-2")
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .work_unit_id,
            WORK_UNIT
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_binding_validates_scope_lease_state_and_stays_open_on_failure() {
        let (path, db) = temp_db("factory-s4-bind-guards").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate, candidate_sha) = repair_candidate(&db).await;
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();

        // Another WorkUnit with an otherwise valid lease must not bind.
        let other_unit =
            create_lease_for_unit(&db, &writer, "repairer", "unit-2", &[FILE.into()], 600).await;
        let mut other_spec = HandoffSpec::repair(&packet.packet_id, &candidate_sha);
        other_spec.work_unit_id = "unit-2";
        let other =
            admit_writer_handoff(&db, &lead, &writer, "repairer", &other_unit, &other_spec).await;
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &other)
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .state,
            "OPEN"
        );
        db.release_agent_lease(&other_unit.lease_id, "core")
            .await
            .unwrap();

        // A handoff path outside the packet but inside the lease/campaign fails.
        let broad = create_lease(&db, &writer, "repairer", &["native/src".into()], 600).await;
        let mut wide_spec = HandoffSpec::repair(&packet.packet_id, &candidate_sha);
        wide_spec.allowed_paths = vec!["native/src/other.rs".into()];
        let wide = admit_writer_handoff(&db, &lead, &writer, "repairer", &broad, &wide_spec).await;
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &wide)
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .state,
            "OPEN"
        );
        db.release_agent_lease(&broad.lease_id, "core")
            .await
            .unwrap();

        // A validated-but-not-dispatched handoff cannot consume the packet.
        let not_dispatched = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let envelope = writer_envelope(
            &db,
            &lead,
            &writer,
            "repairer",
            &not_dispatched,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &envelope.handoff_id)
                .await
                .is_err()
        );
        db.release_agent_lease(&not_dispatched.lease_id, "core")
            .await
            .unwrap();

        // An expired lease cannot consume the packet.
        let expired = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let expired_handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &expired,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        db.expire_agent_leases(Utc::now() + chrono::Duration::hours(1))
            .await
            .unwrap();
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &expired_handoff)
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .state,
            "OPEN"
        );

        // Finally a valid dispatched handoff binds exactly once.
        let valid = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let valid_handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &valid,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        let bound = db
            .bind_agent_repair_packet(&packet.packet_id, &valid_handoff)
            .await
            .unwrap();
        assert_eq!(bound.state, "BOUND");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn verdict_rejects_a_failed_writer_capability() {
        let (path, db) = temp_db("factory-s4-verdict-capability").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        db.seed_agent_failed_capability_fixture("fake-implementer", "implementer-model")
            .await
            .unwrap();
        let output = serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap();
        assert!(matches!(
            db.record_role_verdict(
                &handoff,
                "implementer",
                &writer.session_id,
                CHANGE_SET_SCHEMA,
                &output,
                "VALID",
                "",
            )
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn bind_rejects_a_session_with_another_route_revision() {
        let (path, db) = temp_db("factory-s4-bind-route").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let (candidate, candidate_sha) = repair_candidate(&db).await;
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        let view = db.agent_role_view("repairer").await.unwrap();
        db.provision_agent_principal(
            "repairer",
            "identity-bind-other",
            "principal-bind-other",
            "owner",
        )
        .await
        .unwrap();
        let wrong = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "repairer",
                identity_id: "identity-bind-other",
                principal_id: "principal-bind-other",
                role_definition_revision: 1,
                route_revision: view.revision + 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-repairer",
                model: "repairer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let lease = create_lease(&db, &wrong, "repairer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &wrong,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &handoff)
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .state,
            "OPEN"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_lifecycle_reaches_consumed_cancelled_or_expired() {
        let (path, db) = temp_db("factory-s4-packet-lifecycle").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;

        let (candidate_a, candidate_a_sha) = repair_candidate(&db).await;
        let packet_a = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_a,
            })
            .await
            .unwrap();
        let lease_a = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let handoff_a = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease_a,
            &HandoffSpec::repair(&packet_a.packet_id, &candidate_a_sha),
        )
        .await;
        db.bind_agent_repair_packet(&packet_a.packet_id, &handoff_a)
            .await
            .unwrap();
        assert_eq!(
            db.expire_agent_repair_packets(Utc::now() + chrono::Duration::hours(1))
                .await
                .unwrap(),
            1
        );
        let expired = db.agent_repair_packet(&packet_a.packet_id).await.unwrap();
        assert_eq!(expired.state, "EXPIRED");
        assert_eq!(expired.closed_by.as_deref(), Some("core"));

        let (candidate_b, _candidate_b_sha) =
            repair_candidate_for_operation(&db, "operation-b").await;
        let packet_b = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_b,
            })
            .await
            .unwrap();
        let cancelled = db
            .cancel_agent_repair_packet(&packet_b.packet_id)
            .await
            .unwrap();
        assert_eq!(cancelled.state, "CANCELLED");

        let (candidate_c, candidate_c_sha) =
            repair_candidate_for_operation(&db, "operation-c").await;
        let packet_c = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_c,
            })
            .await
            .unwrap();
        db.release_agent_lease(&lease_a.lease_id, "core")
            .await
            .unwrap();
        let lead_c =
            session_for_operation(&db, "lead", "fake-lead", "lead-model", "operation-c").await;
        let writer_c = session_for_operation(
            &db,
            "repairer",
            "fake-repairer",
            "repairer-model",
            "operation-c",
        )
        .await;
        let lease_c = create_lease_for_unit_operation(
            &db,
            &writer_c,
            "repairer",
            WORK_UNIT,
            "operation-c",
            &[FILE.into()],
            600,
        )
        .await;
        let handoff_c = admit_writer_handoff(
            &db,
            &lead_c,
            &writer_c,
            "repairer",
            &lease_c,
            &HandoffSpec::repair(&packet_c.packet_id, &candidate_c_sha),
        )
        .await;
        db.bind_agent_repair_packet(&packet_c.packet_id, &handoff_c)
            .await
            .unwrap();
        let wrong = db
            .seed_agent_candidate_lineage_fixture(
                "campaign-1",
                &"e".repeat(40),
                &["f".repeat(40)],
                "ACCEPTED",
            )
            .await
            .unwrap();
        assert!(matches!(
            db.consume_agent_repair_packet(&packet_c.packet_id, &wrong)
                .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let result = db
            .seed_agent_candidate_lineage_fixture(
                "campaign-1",
                &"f".repeat(40),
                std::slice::from_ref(&candidate_c_sha),
                "ACCEPTED",
            )
            .await
            .unwrap();
        let consumed = db
            .consume_agent_repair_packet(&packet_c.packet_id, &result)
            .await
            .unwrap();
        assert_eq!(consumed.state, "CONSUMED");
        assert_eq!(
            consumed.result_candidate_id.as_deref(),
            Some(result.as_str())
        );
        assert_eq!(consumed.closed_by.as_deref(), Some("core"));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_uses_the_current_gate_and_cancels_stale_bound_packets() {
        let (path, db) = temp_db("factory-s4-gate-current").await;
        let (candidate_a, _) = repair_candidate_for_operation(&db, "operation-gate-a").await;
        db.seed_agent_gate_revision_fixture(&candidate_a, "ACCEPTED")
            .await
            .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_a,
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let (candidate_b, _) = repair_candidate_for_operation(&db, "operation-gate-b").await;
        db.seed_agent_gate_revision_fixture(&candidate_b, "BLOCKED")
            .await
            .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_b,
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));

        // A packet bound while REPAIR_REQUIRED is cancelled if the Gate changes
        // before the handoff binds.
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate_c, candidate_c_sha) = repair_candidate(&db).await;
        let packet_c = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_c,
            })
            .await
            .unwrap();
        let lease_c = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let handoff_c = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease_c,
            &HandoffSpec::repair(&packet_c.packet_id, &candidate_c_sha),
        )
        .await;
        db.seed_agent_gate_revision_fixture(&candidate_c, "ACCEPTED")
            .await
            .unwrap();
        assert!(matches!(
            db.bind_agent_repair_packet(&packet_c.packet_id, &handoff_c)
                .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        assert_eq!(
            db.agent_repair_packet(&packet_c.packet_id)
                .await
                .unwrap()
                .state,
            "CANCELLED"
        );

        // The runner rechecks the current Gate before the prompt/provider.
        db.release_agent_lease(&lease_c.lease_id, "core")
            .await
            .unwrap();
        let (candidate_d, candidate_d_sha) =
            repair_candidate_for_operation(&db, "operation-gate-d").await;
        let packet_d = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_d,
            })
            .await
            .unwrap();
        let lead_d =
            session_for_operation(&db, "lead", "fake-lead", "lead-model", "operation-gate-d").await;
        let writer_d = session_for_operation(
            &db,
            "repairer",
            "fake-repairer",
            "repairer-model",
            "operation-gate-d",
        )
        .await;
        let lease_d = create_lease_for_unit_operation(
            &db,
            &writer_d,
            "repairer",
            WORK_UNIT,
            "operation-gate-d",
            &[FILE.into()],
            600,
        )
        .await;
        let handoff_d = admit_writer_handoff(
            &db,
            &lead_d,
            &writer_d,
            "repairer",
            &lease_d,
            &HandoffSpec::repair(&packet_d.packet_id, &candidate_d_sha),
        )
        .await;
        db.bind_agent_repair_packet(&packet_d.packet_id, &handoff_d)
            .await
            .unwrap();
        db.seed_agent_gate_revision_fixture(&candidate_d, "BLOCKED")
            .await
            .unwrap();
        let runtime = AgentRuntime::new(db.clone());
        let route = route_for(&db, "repairer").await;
        let provider = FakeAgentProvider::new();
        let error = runtime
            .run_repairer(
                &route,
                &AgentCallContext::new(&writer_d, Some(handoff_d), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_WRITER_REPAIR_PACKET_INVALID");
        assert_eq!(provider.calls().len(), 0);
        assert_eq!(
            db.agent_repair_packet(&packet_d.packet_id)
                .await
                .unwrap()
                .state,
            "CANCELLED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn consume_rejects_the_same_commit_or_tree_as_the_rejected_candidate() {
        let (path, db) = temp_db("factory-s4-consume-identity").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate, candidate_sha) = repair_candidate(&db).await;
        let context = db.agent_candidate_context(&candidate).await.unwrap();
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        let lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_sha),
        )
        .await;
        db.bind_agent_repair_packet(&packet.packet_id, &handoff)
            .await
            .unwrap();

        let same_commit = db
            .seed_agent_candidate_lineage_fixture(
                "campaign-1",
                &candidate_sha,
                std::slice::from_ref(&candidate_sha),
                "ACCEPTED",
            )
            .await
            .unwrap();
        assert!(matches!(
            db.consume_agent_repair_packet(&packet.packet_id, &same_commit)
                .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let same_tree = db
            .seed_agent_candidate_lineage_with_tree_fixture(
                "campaign-1",
                &"0".repeat(40),
                &context.tree_sha,
                &[candidate_sha],
                "ACCEPTED",
            )
            .await
            .unwrap();
        assert!(matches!(
            db.consume_agent_repair_packet(&packet.packet_id, &same_tree)
                .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_rejects_a_candidate_with_a_descendant() {
        let (path, db) = temp_db("factory-s4-descendant").await;
        let (candidate, candidate_sha) =
            repair_candidate_for_operation(&db, "operation-descendant").await;
        db.seed_agent_candidate_lineage_fixture(
            "campaign-1",
            &"f".repeat(40),
            &[candidate_sha],
            "ACCEPTED",
        )
        .await
        .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));

        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let (candidate_two, candidate_two_sha) = repair_candidate(&db).await;
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate_two,
            })
            .await
            .unwrap();
        db.seed_agent_candidate_lineage_fixture(
            "campaign-1",
            &"0".repeat(40),
            std::slice::from_ref(&candidate_two_sha),
            "ACCEPTED",
        )
        .await
        .unwrap();
        let lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "repairer",
            &lease,
            &HandoffSpec::repair(&packet.packet_id, &candidate_two_sha),
        )
        .await;
        assert!(
            db.bind_agent_repair_packet(&packet.packet_id, &handoff)
                .await
                .is_err()
        );
        assert_eq!(
            db.agent_repair_packet(&packet.packet_id)
                .await
                .unwrap()
                .state,
            "CANCELLED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn repair_packet_rejects_legacy_unbound_failed_checks() {
        let (path, db) = temp_db("factory-s4-unbound-check").await;
        let candidate_sha = "b".repeat(40);
        let candidate = db
            .seed_agent_rejected_candidate_fixture("campaign-1", &candidate_sha)
            .await
            .unwrap();
        db.seed_agent_repair_context_fixture(
            "campaign-1",
            &candidate,
            WORK_UNIT,
            "operation-unbound",
            FILE,
            &test_command_args(),
            false,
        )
        .await
        .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &candidate,
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn missing_writer_bundle_fails_closed_before_the_provider() {
        let (path, db) = temp_db("factory-s4-bundle-missing").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        db.freeze_agent_commands("campaign-1", "unit-2", &[CHECK_COMMAND.into()], "owner")
            .await
            .unwrap();
        let lease =
            create_lease_for_unit(&db, &writer, "implementer", "unit-2", &[FILE.into()], 600).await;
        let mut spec = HandoffSpec::implement();
        spec.work_unit_id = "unit-2";
        let handoff = admit_writer_handoff(&db, &lead, &writer, "implementer", &lease, &spec).await;
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let error = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_RUNTIME_DATABASE");
        assert_eq!(provider.calls().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn accepted_handoff_still_runs_the_writer() {
        let (path, db) = temp_db("factory-s4-accepted").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        db.transition_agent_handoff(&handoff, HandoffState::Accepted, "core", "writer accepted")
            .await
            .unwrap();
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let run = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap();
        assert_eq!(run.model.candidate_ordinal, 1);
        assert_eq!(provider.calls().len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn verdict_rejects_a_writer_session_with_another_route_revision() {
        let (path, db) = temp_db("factory-s4-verdict-route").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let view = db.agent_role_view("implementer").await.unwrap();
        db.provision_agent_principal("implementer", "identity-other", "principal-other", "owner")
            .await
            .unwrap();
        let wrong_session = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-other",
                principal_id: "principal-other",
                role_definition_revision: 1,
                route_revision: view.revision + 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let lease = create_lease(&db, &wrong_session, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &wrong_session,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let output = serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap();
        assert!(matches!(
            db.record_role_verdict(
                &handoff,
                "implementer",
                &wrong_session.session_id,
                CHANGE_SET_SCHEMA,
                &output,
                "VALID",
                "",
            )
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
        let _ = writer;
    }

    #[tokio::test]
    async fn active_lease_paths_must_not_overlap_other_writers() {
        let (path, db) = temp_db("factory-s4-lease-paths").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let first = create_lease_for_unit(
            &db,
            &writer,
            "implementer",
            "unit-1",
            &["native/src".into()],
            600,
        )
        .await;
        assert!(matches!(
            db.create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-2",
                role: "implementer",
                session_id: &writer.session_id,
                principal_id: &writer.principal_id,
                paths: &["native/src/other.rs".into()],
                ttl_secs: 600,
                actor: "owner",
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        // Path exclusivity is Campaign-wide, not just per operation.
        let writer2 = session_for_operation(
            &db,
            "implementer",
            "fake-implementer",
            "implementer-model",
            "operation-2",
        )
        .await;
        assert!(matches!(
            db.create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-2",
                work_unit_id: "unit-2",
                role: "implementer",
                session_id: &writer2.session_id,
                principal_id: &writer2.principal_id,
                paths: &["native/src/other.rs".into()],
                ttl_secs: 600,
                actor: "owner",
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        db.release_agent_lease(&first.lease_id, "core")
            .await
            .unwrap();
        let second = create_lease_for_unit_operation(
            &db,
            &writer2,
            "implementer",
            "unit-2",
            "operation-2",
            &["native/src/other.rs".into()],
            600,
        )
        .await;
        assert_eq!(second.generation, 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_capability_is_rechecked_by_the_runner_before_any_call() {
        let (path, db) = temp_db("factory-s4-runner-capability").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let route = route_for(&db, "implementer").await;
        db.seed_agent_failed_capability_fixture("fake-implementer", "implementer-model")
            .await
            .unwrap();
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let error = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_WRITER_ROUTE_INVALID");
        assert_eq!(provider.calls().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn expired_writer_handoff_is_rejected_before_the_provider() {
        let (path, db) = temp_db("factory-s4-expired-handoff").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let mut envelope = writer_envelope(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        envelope.expires_at = (Utc::now() - chrono::Duration::minutes(1)).to_rfc3339();
        db.seed_agent_expired_handoff_fixture(&envelope)
            .await
            .unwrap();
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let error = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(envelope.handoff_id.clone()), "project-1"),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_WRITER_LEASE_INVALID");
        assert_eq!(provider.calls().len(), 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn implementer_and_repairer_routes_are_not_interchangeable() {
        let (path, db) = temp_db("factory-s4-distinct").await;
        let implementer = route_for(&db, "implementer").await;
        let repairer = route_for(&db, "repairer").await;
        assert!(validate_writer_route(&implementer, WriterRole::Implementer).is_ok());
        assert!(validate_writer_route(&implementer, WriterRole::Repairer).is_err());
        assert!(validate_writer_route(&repairer, WriterRole::Repairer).is_ok());
        assert!(validate_writer_route(&repairer, WriterRole::Implementer).is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn change_set_verdict_is_domain_validated_and_can_complete_the_handoff() {
        let (path, db) = temp_db("factory-s4-verdict").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let route = route_for(&db, "implementer").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-implementer",
            "implementer-model",
            serde_json::to_string(&valid_change_set(&"a".repeat(40))).unwrap(),
        );
        let run = runtime
            .run_implementer(
                &route,
                &AgentCallContext::new(&writer, Some(handoff.clone()), "project-1"),
                &provider,
            )
            .await
            .unwrap();
        let output = serde_json::to_string(&run.model).unwrap();
        db.record_role_verdict(
            &handoff,
            "implementer",
            &writer.session_id,
            CHANGE_SET_SCHEMA,
            &output,
            "VALID",
            "",
        )
        .await
        .unwrap();
        for (next, detail) in [
            (HandoffState::Accepted, "writer accepted"),
            (HandoffState::Running, "writer running"),
            (HandoffState::Completed, "writer verdict persisted"),
        ] {
            db.transition_agent_handoff(&handoff, next, "core", detail)
                .await
                .unwrap();
        }
        assert_eq!(
            db.agent_handoff(&handoff).await.unwrap().state,
            HandoffState::Completed
        );

        let (path2, db) = temp_db("factory-s4-verdict-invalid").await;
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "implementer", "fake-implementer", "implementer-model").await;
        let lease = create_lease(&db, &writer, "implementer", &[FILE.into()], 600).await;
        let handoff = admit_writer_handoff(
            &db,
            &lead,
            &writer,
            "implementer",
            &lease,
            &HandoffSpec::implement(),
        )
        .await;
        let mut wrong = valid_change_set(&"a".repeat(40));
        wrong.base_sha = "c".repeat(40);
        let output = serde_json::to_string(&wrong).unwrap();
        assert!(matches!(
            db.record_role_verdict(
                &handoff,
                "implementer",
                &writer.session_id,
                CHANGE_SET_SCHEMA,
                &output,
                "VALID",
                "",
            )
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path2);
    }

    #[tokio::test]
    async fn repair_packet_requires_a_rejected_candidate_and_frozen_commands() {
        let (path, db) = temp_db("factory-s4-repair-gate").await;
        let accepted = db
            .seed_agent_candidate_fixture("campaign-1", &"d".repeat(40), "ACCEPTED")
            .await
            .unwrap();
        db.seed_agent_repair_context_fixture(
            "campaign-1",
            &accepted,
            WORK_UNIT,
            "operation-1",
            FILE,
            &test_command_args(),
            true,
        )
        .await
        .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                rejected_candidate_id: &accepted,
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));
        assert!(matches!(
            db.freeze_agent_commands(
                "campaign-1",
                WORK_UNIT,
                &["cargo test --workspace".into()],
                "owner"
            )
            .await,
            Err(crate::db::Error::Conflict(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn change_set_schema_is_closed_and_provider_compatible() {
        let schema = change_set_schema().unwrap();
        crate::model_output::validate_provider_schema(&schema).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        for forbidden in [
            "approved",
            "accepted",
            "authorization",
            "authorized",
            "merge",
            "deploy",
            "tools",
            "budget",
            "credential",
        ] {
            assert!(!properties.contains_key(forbidden), "{forbidden}");
        }
        assert_eq!(CHANGE_SET_SCHEMA, "factory.change_set.v1");
        assert_eq!(change_set_schema_sha256().unwrap().len(), 64);
    }
}
