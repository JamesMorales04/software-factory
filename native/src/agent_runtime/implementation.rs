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

use crate::agent_handoff::{HandoffEnvelope, HandoffTask};
use crate::agent_roles::{AgentRoleClass, ToolPack};
use crate::db::{AgentHandoffRecord, AgentLease, AgentRepairPacket, AgentSession, Database};
use crate::lead::{is_safe_relative_path, path_within};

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

pub fn change_set_schema() -> Value {
    serde_json::to_value(schema_for!(ChangeSetModel))
        .expect("generated change-set schema is serializable")
}

pub fn change_set_schema_sha256() -> String {
    let bytes = serde_json::to_vec(&change_set_schema())
        .expect("generated change-set schema is serializable");
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn decode_change_set(raw: &[u8]) -> Result<ChangeSetModel, String> {
    let value: Value = serde_json::from_slice(raw).map_err(|error| error.to_string())?;
    let schema = change_set_schema();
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
        self.validate_context(route, context, None).await?;
        let session = self.database().agent_session(&context.session_id).await?;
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
        self.require_assigned_handoff(&handoff, context, role.as_str(), role.task())?;
        let facts =
            load_writer_facts(self.database(), role, &handoff, &session, Utc::now()).await?;
        let schema = change_set_schema();
        let prompt = writer_prompt(role, &facts, &schema);
        let response = self
            .call_provider(route, context, provider, &prompt, CHANGE_SET_SCHEMA)
            .await?;
        if response.content.len() > facts.max_output_bytes as usize {
            self.record_usage(route, context, role.purpose(), "OUTPUT_INVALID", &response)
                .await?;
            return Err(ImplementationError::ChangeSet(format!(
                "change-set output exceeds max_output_bytes ({})",
                facts.max_output_bytes
            )));
        }
        let model = match decode_change_set(response.content.as_bytes()) {
            Ok(model) => model,
            Err(detail) => {
                self.record_usage(route, context, role.purpose(), "OUTPUT_INVALID", &response)
                    .await?;
                return Err(ImplementationError::ChangeSet(detail));
            }
        };
        if let Err(detail) = validate_change_set_model(&model, &facts) {
            self.record_usage(route, context, role.purpose(), "OUTPUT_INVALID", &response)
                .await?;
            return Err(ImplementationError::ChangeSet(detail));
        }
        self.record_usage(route, context, role.purpose(), "COMPLETED", &response)
            .await?;
        Ok(ImplementationRun {
            model,
            facts,
            output_sha256: sha256_hex(response.content.as_bytes()),
            route: route.evidence(),
        })
    }
}

fn validate_writer_route(
    route: &ExecutableAgentRoute,
    role: WriterRole,
) -> Result<(), ImplementationError> {
    if route.role != role.as_str()
        || route.definition.role_class != role.class()
        || route.definition.read_only
        || !route.definition.writes_artifacts
        || route.definition.default_tool_pack != ToolPack::Implementation
        || route.route.tool_pack != ToolPack::Implementation
    {
        return Err(ImplementationError::Route(format!(
            "the selected route is not a code-owned {} writer route",
            role.as_str()
        )));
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
    let allowed_commands = database
        .agent_frozen_commands(&envelope.campaign_id, &work_unit_id)
        .await?;
    if allowed_commands.is_empty() {
        return Err(ImplementationError::Lease(format!(
            "WorkUnit {work_unit_id} has no frozen command allowlist"
        )));
    }
    let mut repair_packet = None;
    let (base_sha, candidate_ordinal, parent_candidate_sha, repair_packet_id) = match role {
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
            (base, 1, None, None)
        }
        WriterRole::Repairer => {
            let candidate_sha = envelope.constraints.candidate_sha.clone().ok_or_else(|| {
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
            let base = packet.rejected_candidate_sha.clone();
            let ordinal = packet.next_candidate_ordinal;
            let parent = Some(packet.rejected_candidate_sha.clone());
            let packet_id = Some(packet.packet_id.clone());
            repair_packet = Some(packet);
            (base, ordinal, parent, packet_id)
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
    let rejected = packet
        .rejected_evidence_refs
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if envelope
        .evidence_refs
        .iter()
        .any(|reference| rejected.contains(reference.r#ref.as_str()))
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
    let mut seen = BTreeSet::new();
    if model.tests.is_empty() {
        return Err("the change set declares no tests".into());
    }
    validate_command_list("tests", &model.tests, &allowed, &mut seen)?;
    if model.commands.is_empty() {
        return Err("the change set declares no commands".into());
    }
    validate_command_list("commands", &model.commands, &allowed, &mut seen)?;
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
    let session = database
        .agent_session(session_id)
        .await
        .map_err(|error| error.to_string())?;
    let facts = load_writer_facts(database, role, handoff, &session, Utc::now())
        .await
        .map_err(|error| error.to_string())?;
    let model = decode_change_set(output_json.as_bytes())?;
    validate_change_set_model(&model, &facts)
}

fn writer_prompt(role: WriterRole, facts: &WriterFacts, schema: &Value) -> String {
    let packet = facts
        .repair_packet
        .as_ref()
        .map(|packet| {
            serde_json::json!({
                "packetId": packet.packet_id,
                "rejectedCandidateSha": packet.rejected_candidate_sha,
                "candidateOrdinal": packet.candidate_ordinal,
                "nextCandidateOrdinal": packet.next_candidate_ordinal,
                "failedCheckRefs": packet.failed_check_refs,
                "findingRefs": packet.finding_refs,
                "rejectedEvidenceRefs": packet.rejected_evidence_refs,
            })
        })
        .unwrap_or(Value::Null);
    format!(
        "Produce one bounded change set for the Software Factory {role} role. Return only one JSON \
         object for {CHANGE_SET_SCHEMA}. Core owns the lease, base, candidate ordinal, paths, commands \
         and acceptance: do not approve, accept, merge, deploy, select tools, widen paths or reuse \
         rejected evidence. WorkUnit: {work_unit}. Lease: {lease} generation {generation}. Base: \
         {base}. Candidate ordinal: {ordinal}. Parent candidate: {parent}. Repair packet: {packet}. \
         Allowed paths: {allowed:?}. Forbidden paths: {forbidden:?}. Frozen commands (exact strings \
         only): {commands:?}.\n\nJSON Schema:\n{schema}",
        role = role.as_str(),
        work_unit = facts.work_unit_id,
        lease = facts.lease_id,
        generation = facts.lease_generation,
        base = facts.base_sha,
        ordinal = facts.candidate_ordinal,
        parent = facts.parent_candidate_sha.as_deref().unwrap_or("null"),
        packet = packet,
        allowed = facts.allowed_paths,
        forbidden = facts.forbidden_paths,
        commands = facts.allowed_commands,
        schema = serde_json::to_string(schema).unwrap_or_else(|_| "{}".into()),
    )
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
        (path, db)
    }

    async fn session(db: &Database, role: &str, provider: &str, model: &str) -> AgentSession {
        db.provision_agent_principal(
            role,
            &format!("identity-{role}"),
            &format!("principal-{role}"),
            "owner",
        )
        .await
        .unwrap();
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            role,
            identity_id: &format!("identity-{role}"),
            principal_id: &format!("principal-{role}"),
            role_definition_revision: 1,
            route_revision: 1,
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
        db.create_agent_lease(NewAgentLease {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            work_unit_id: WORK_UNIT,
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
            campaign_id: "campaign-1".into(),
            operation_id: "operation-1".into(),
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
    async fn repairer_uses_the_rejected_candidate_and_creates_c_plus_one_identity() {
        let (path, db) = temp_db("factory-s4-repairer").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let writer = session(&db, "repairer", "fake-repairer", "repairer-model").await;
        let candidate_sha = "b".repeat(40);
        let candidate = db
            .seed_agent_rejected_candidate_fixture("campaign-1", &candidate_sha)
            .await
            .unwrap();
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: WORK_UNIT,
                rejected_candidate_id: &candidate,
                allowed_paths: &[FILE.into()],
                forbidden_paths: &["native/secret".into()],
                rejected_evidence_refs: &["candidate-c-check-1".into()],
                failed_check_refs: &["check-c-1".into()],
                finding_refs: &["finding-c-1".into()],
                actor: "owner",
            })
            .await
            .unwrap();
        assert_eq!(packet.candidate_ordinal, 1);
        assert_eq!(packet.next_candidate_ordinal, 2);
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
            .bind_agent_repair_packet(&packet.packet_id, &handoff, "core")
            .await
            .unwrap();
        assert_eq!(bound.state, "BOUND");
        let route = route_for(&db, "repairer").await;
        let model = change_set(
            &candidate_sha,
            2,
            Some(&candidate_sha),
            Some(&packet.packet_id),
            FILE,
        );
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
            db.bind_agent_repair_packet(&packet.packet_id, &second, "core")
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
        let candidate_sha = "b".repeat(40);
        let candidate = db
            .seed_agent_rejected_candidate_fixture("campaign-1", &candidate_sha)
            .await
            .unwrap();
        let packet = db
            .create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: WORK_UNIT,
                rejected_candidate_id: &candidate,
                allowed_paths: &[FILE.into()],
                forbidden_paths: &[],
                rejected_evidence_refs: &["candidate-c-check-1".into()],
                failed_check_refs: &["check-fixture".into()],
                finding_refs: &["finding-fixture".into()],
                actor: "owner",
            })
            .await
            .unwrap();
        let lease = create_lease(&db, &writer, "repairer", &[FILE.into()], 600).await;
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
            validate_repair_packet_binding(&packet, &wrong, Some(&wrong.handoff_id))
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
        reused.evidence_refs[0].r#ref = "candidate-c-check-1".into();
        assert!(
            validate_repair_packet_binding(&packet, &reused, Some(&reused.handoff_id)).is_err()
        );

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
            validate_repair_packet_binding(&packet, &wrong_packet, Some(&wrong_packet.handoff_id))
                .is_err()
        );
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
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: WORK_UNIT,
                rejected_candidate_id: &accepted,
                allowed_paths: &[FILE.into()],
                forbidden_paths: &[],
                rejected_evidence_refs: &["candidate-d-check-1".into()],
                failed_check_refs: &["check-fixture".into()],
                finding_refs: &["finding-fixture".into()],
                actor: "owner",
            })
            .await,
            Err(crate::db::Error::Forbidden(_))
        ));

        let rejected = db
            .seed_agent_rejected_candidate_fixture("campaign-1", &"e".repeat(40))
            .await
            .unwrap();
        assert!(matches!(
            db.create_agent_repair_packet(NewAgentRepairPacket {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-without-commands",
                rejected_candidate_id: &rejected,
                allowed_paths: &[FILE.into()],
                forbidden_paths: &[],
                rejected_evidence_refs: &["candidate-e-check-1".into()],
                failed_check_refs: &["check-fixture".into()],
                finding_refs: &["finding-fixture".into()],
                actor: "owner",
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
        let schema = change_set_schema();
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
        assert_eq!(change_set_schema_sha256().len(), 64);
    }
}
