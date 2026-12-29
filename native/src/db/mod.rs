use std::{fs::OpenOptions, path::Path, sync::Arc, time::Duration};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx_macros::migrate;
use sqlx_sqlite::{
    SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous,
};

use crate::lead::SpecCheck;
use crate::quality::{
    AuthorizationStatus, EvidenceKind, FrozenActionSpec, GateOutcome, GatePolicy, ReceiptResult,
    ReviewerReceipt, RiskStatus, VerifierReceipt,
};
use crate::workspace::verify_candidate_commit;

pub use provider_sessions::{
    NewProviderIntent, ProviderSessionRecord, ProviderTerminal, ProviderToolEventInput,
    ProviderToolEventRecord, ProviderTurnAuthorization, ProviderTurnBinding,
    ProviderTurnBindingInput, ProviderTurnReservationRecord, ProviderTurnUsage,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Sqlx(sqlx::Error),
    #[error("database migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("database file error: {0}")]
    File(#[from] std::io::Error),
    #[error("database constraint: {0}")]
    Constraint(String),
    #[error("database is busy; retry the operation")]
    Busy,
    #[error("delegation validation: {0}")]
    Delegation(String),
    #[error("invalid project repository: {0}")]
    Repository(String),
    #[error("invalid request: {0}")]
    Invalid(&'static str),
    #[error("invalid request: {0}")]
    Validation(String),
    #[error("record not found")]
    NotFound,
    #[error("rate limited: {0}")]
    RateLimited(String),
    #[error("service unavailable: {0}")]
    Unavailable(String),
    #[error("subscription funding refused: {0}")]
    SubscriptionFunding(#[from] crate::execution_policy::SubscriptionFundingRefusal),
    #[error("conflict: {0}")]
    Conflict(&'static str),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("lead request was withdrawn by an authenticated operator")]
    Withdrawn,
    #[error("lead request already started Campaign {campaign_id} ({campaign_status})")]
    AlreadyStarted {
        campaign_id: String,
        campaign_status: String,
    },
    #[error("intake conflict {code}: {message}")]
    IntakeConflict { code: &'static str, message: String },
    #[error("agent role configuration: {0}")]
    AgentRole(#[from] crate::agent_roles::AgentRoleError),
    #[error("agent tool acquisition: {0}")]
    AgentTool(#[from] crate::agent_tools::AgentToolError),
    #[error("quality receipt rejected ({code}): {message}")]
    QualityReceipt { code: String, message: String },
    #[error("skill registry: {0}")]
    SkillRegistry(#[from] crate::skill_registry::SkillRegistryError),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub repository: String,
    pub base_commit: String,
    pub created_at: String,
    pub identity: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub source_key: String,
    #[serde(default)]
    pub source_visibility: String,
    #[serde(default)]
    pub default_branch: String,
    #[serde(default)]
    pub remote_origin: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub project_id: String,
    pub objective: String,
    pub provider: String,
    pub model: String,
    pub risk: String,
    pub status: String,
    pub objective_sha256: String,
    pub created_at: String,
    /// Immutable execution inputs captured when the Action is created. This is
    /// descriptive state only; it does not grant execution authority.
    pub spec: ActionSpec,
    pub spec_sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ActionSpec {
    pub schema_version: u32,
    pub project_id: String,
    pub repository: String,
    pub base_commit: String,
    pub objective: String,
    pub objective_sha256: String,
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub allowed_paths: Vec<String>,
    #[serde(default)]
    pub excluded_paths: Vec<String>,
    #[serde(default)]
    pub checks: Vec<SpecCheck>,
    /// Frozen dependency acquisition plan. `None` means the action does not
    /// require brokered dependency acquisition. A present plan is validated
    /// before persistence and is carried to the Worker assignment.
    #[serde(default)]
    pub dependency_plan: Option<crate::dependencies::DependencyPlan>,
    /// True when the frozen planning decision requires dependency acquisition
    /// or a vendor cache. Core and the Worker refuse to authorize/execute when
    /// this is true but `dependency_plan` is absent.
    #[serde(default)]
    pub dependencies_required: bool,
    /// Exact Core-frozen environment plan/spec binding. Legacy actions may have
    /// none; Core refuses a check at the environment runner boundary rather
    /// than substituting a language image.
    #[serde(default)]
    pub environment_plan_id: Option<String>,
    #[serde(default)]
    pub environment_plan_sha256: Option<String>,
    #[serde(default)]
    pub environment_spec_id: Option<String>,
    #[serde(default)]
    pub environment_spec_sha256: Option<String>,
    #[serde(default)]
    pub environment_builder_image: Option<String>,
    #[serde(default)]
    pub environment_builder_image_digest: Option<String>,
    /// True when this Action must carry a frozen EnvironmentSpec before a
    /// Campaign may be authorized.
    #[serde(default)]
    pub environment_required: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ActionSpecInput<'a> {
    pub allowed_paths: &'a [String],
    pub checks: &'a [SpecCheck],
    pub dependency_plan: Option<&'a crate::dependencies::DependencyPlan>,
}

impl ActionSpec {
    /// Candidate diff scope: the frozen model-authored allowed paths plus any
    /// deterministic paths generated by brokered dependency acquisition. This
    /// is for candidate validation only; model write authorization continues
    /// to use `allowed_paths`.
    pub fn candidate_scope_paths(&self) -> Vec<String> {
        let mut paths = self.allowed_paths.clone();
        if let Some(plan) = &self.dependency_plan {
            for path in plan.generated_candidate_paths() {
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths
    }
}

/// Deterministic dependency-requirement check shared by assignment dispatch and
/// authorization. A plan marked as required must carry its frozen execution
/// plan; absence is a hard refusal, not a silent skip.
pub fn validate_dependency_requirement(spec: &ActionSpec) -> Result<(), Error> {
    if spec.dependencies_required && spec.dependency_plan.is_none() {
        return Err(Error::Forbidden(
            "frozen work requires dependency acquisition but has no dependency plan".into(),
        ));
    }
    Ok(())
}

/// Deterministic environment-requirement check shared by authorization and
/// check dispatch. A request that Core compiled with an environment cannot be
/// authorized or executed without the exact frozen plan/spec, and every check
/// must carry the same binding. There is no language-image fallback.
pub fn validate_environment_requirement(spec: &ActionSpec) -> Result<(), Error> {
    let plan_id = spec
        .environment_plan_id
        .as_deref()
        .ok_or_else(|| Error::IntakeConflict {
            code: "ENVIRONMENT_PLAN_REQUIRED",
            message: "every executable ActionSpec requires an exact environment plan binding"
                .into(),
        })?;
    let plan_sha =
        spec.environment_plan_sha256
            .as_deref()
            .ok_or_else(|| Error::IntakeConflict {
                code: "ENVIRONMENT_PLAN_REQUIRED",
                message: "the ActionSpec has no exact environment plan hash".into(),
            })?;
    let spec_id = spec
        .environment_spec_id
        .as_deref()
        .ok_or_else(|| Error::IntakeConflict {
            code: "ENVIRONMENT_PLAN_REQUIRED",
            message: "the ActionSpec has no frozen environment spec id".into(),
        })?;
    let spec_sha =
        spec.environment_spec_sha256
            .as_deref()
            .ok_or_else(|| Error::IntakeConflict {
                code: "ENVIRONMENT_PLAN_REQUIRED",
                message: "the ActionSpec has no frozen environment spec hash".into(),
            })?;
    if !spec.environment_required
        || spec
            .environment_builder_image
            .as_deref()
            .is_none_or(str::is_empty)
        || spec
            .environment_builder_image_digest
            .as_deref()
            .is_none_or(|digest| !digest.starts_with("sha256:"))
    {
        return Err(Error::IntakeConflict {
            code: "ENVIRONMENT_PLAN_REQUIRED",
            message: "the ActionSpec does not carry a frozen environment and digest-pinned builder identity"
                .into(),
        });
    }
    if plan_id.len() > 64 || spec_id.len() > 64 || plan_sha.len() != 64 || spec_sha.len() != 64 {
        return Err(Error::IntakeConflict {
            code: "ENVIRONMENT_PLAN_REQUIRED",
            message: "the ActionSpec environment binding is not a valid plan/spec identity".into(),
        });
    }
    for check in &spec.checks {
        if check.environment_plan_id.as_deref() != Some(plan_id)
            || check.environment_spec_sha256.as_deref() != Some(spec_sha)
        {
            return Err(Error::IntakeConflict {
                code: "ENVIRONMENT_PLAN_REQUIRED",
                message: format!(
                    "check {} does not carry the ActionSpec's exact environment plan/spec binding",
                    check.id
                ),
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Campaign {
    pub id: String,
    pub action_id: String,
    pub status: String,
    pub created_at: String,
    /// Human-readable objective joined from the owning Action.
    pub objective: Option<String>,
    /// Project scope joined from the owning Action.
    pub project_id: Option<String>,
    /// Lifecycle state an operator should see: terminal Campaign status or
    /// the latest immutable Gate outcome when no Run is active.
    pub effective_status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub campaign_id: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub id: String,
    pub run_id: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssignmentSkill {
    pub revision_id: String,
    pub skill_id: String,
    pub name: String,
    /// Advisory untrusted domain skill content. It never grants tools, paths,
    /// scope, budget or commands.
    pub content: String,
    pub content_sha256: String,
}

/// Frozen Core prompt bundle delivered with one Worker assignment.
///
/// Core composes it from the code-owned asset loader and the central output
/// contract registry. The Worker consumes this exact frozen bundle and never
/// composes role prompts or selects a different provider/model route.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerPromptBundle {
    pub role: String,
    pub action: String,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub bundle_revision: String,
    pub bundle_sha256: String,
    pub schema_id: String,
    pub schema_sha256: String,
    /// Exact output schema JSON frozen from the central output registry.
    pub output_schema_json: String,
    /// Frozen role system prompt composed by Core (role prompt + frozen
    /// context + exact output schema).
    pub system_prompt: String,
    /// Frozen assignment context embedded in the system prompt as untrusted
    /// data.
    pub context_json: String,
    pub component_hashes: std::collections::BTreeMap<String, String>,
    pub skill_revisions: Vec<crate::agent_assets::FrozenSkillRevision>,
    pub protocol_version: String,
    pub protocol_sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerAssignment {
    pub lease: WorkerLease,
    pub campaign_id: String,
    /// Stable identity of the work item across attempts/repair sessions. Lead
    /// Campaigns use the frozen WorkGraph unit id; direct Campaigns use the
    /// Campaign id.
    pub work_item_id: String,
    /// Highest observed progress sequence accepted by Core for this Campaign;
    /// the Worker uses it to seed a monotonic sequence across restarts.
    pub progress_last_sequence: u64,
    pub action_id: String,
    pub action_spec: ActionSpec,
    pub action_spec_sha256: String,
    pub repository: String,
    pub execution_mode: String,
    pub kind: String,
    pub integration_candidates: Vec<String>,
    pub provider: String,
    pub model: String,
    pub provider_mode: String,
    pub delegation_id: String,
    /// Frozen Execution Policy V2. `None` and `LegacyV1` are historical evidence
    /// only and never dispatch under V2.
    pub execution_policy: Option<crate::execution_policy::FrozenExecutionPolicy>,
    pub allowed_tools: Vec<String>,
    /// Frozen Core tool definitions resolved from the code-owned registry and
    /// trusted catalog. The Worker dispatches by kind and never by closed id.
    #[serde(default)]
    pub tool_definitions: Vec<crate::tool_registry::ToolDefinition>,
    /// Role-filtered MCP gateway catalog. Core populates it at claim time; the
    /// Worker never invents a gateway tool or connects to an MCP server.
    #[serde(default)]
    pub gateway_tools: Vec<crate::tool_gateway::GatewayToolSummary>,
    /// Exact Core-issued temporary grants bound to this attempt. The Worker
    /// validates one before every local or gateway tool execution.
    #[serde(default)]
    pub tool_grants: Vec<crate::agent_tools::AgentToolGrantProjection>,
    /// A V3 assignment fails closed when a tool has no exact ACTIVE grant.
    #[serde(default)]
    pub tool_grant_required: bool,
    /// Core-derived role session identity for this V3 assignment. Empty for
    /// legacy V2 assignments.
    #[serde(default)]
    pub agent_session_id: String,
    /// Populated by Core immediately before returning a claim. The database
    /// layer never invents or stores this capability.
    #[serde(default)]
    pub attempt_grant: String,
    /// Read-only adopted skills. Core populates them from durable adoption
    /// records at claim time; they cannot widen tools or authority.
    #[serde(default)]
    pub skills: Vec<AssignmentSkill>,
    /// Frozen Core prompt bundle for this assignment. Required: the Worker
    /// fails closed when it is missing or corrupt.
    pub prompt_bundle: WorkerPromptBundle,
    /// Exact frozen environment bound to the Campaign. `None` means a legacy
    /// unbound Campaign; the Worker refuses environment-aware checks rather
    /// than substituting a language image.
    #[serde(default)]
    pub environment: Option<crate::db::CampaignEnvironmentBinding>,
    /// Exact plan/spec/receipt used to select each check's builder image.
    #[serde(default)]
    pub environment_execution: Option<crate::planning::environment::EnvironmentExecutionBinding>,
    /// Active immutable environment revision bound to this assignment.
    #[serde(default)]
    pub active_environment_revision:
        Option<crate::planning::environment_revision::EnvironmentRevision>,
}

#[derive(Clone, Debug)]
pub struct WorkspaceOperationAuthorization {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub allowed_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub checks: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerLease {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub expires_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WorkerReport {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub receipt_id: String,
    pub result_sha256: String,
    pub terminal_status: String,
    /// Bounded human-readable blocker/failure reason. It is excluded from the
    /// receipt digest so historical receipt replay remains stable, and is
    /// persisted in the run event and progress hold.
    #[serde(default, skip_serializing)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerSummary {
    pub worker_id: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerSession {
    pub worker_id: String,
    pub created: bool,
}

/// Maximum page returned by replay and exporter queries. Callers may request a
/// smaller page; a larger request is clamped rather than rejected.
pub const EVENTS_PAGE_MAX: usize = 500;

pub const EVENT_KINDS: &[&str] = &[
    "action.classified",
    "autonomy.charter_activated",
    "autonomy.exception_requested",
    "autonomy.exception_decided",
    "autonomy.charter_saved",
    "autonomy.repair_enqueued",
    "autonomy.repair_not_enqueued",
    "action.created",
    "action.spec_frozen",
    "action.spec_checks_derived",
    "attempt.created",
    "campaign.authorized",
    "campaign.cancelled",
    "campaign.created",
    "campaign.started",
    "candidate.integrated",
    "candidate.recorded",
    "delegation.recorded",
    "delegation.released",
    "delegation.reserved",
    "delegation.revoked",
    "environment.plan.recompiled",
    "environment.revision_activated",
    "environment.tool_install_requested",
    "environment.tool_install_failed",
    "environment.gate_evidence_stale",
    "environment.stale_evidence_invalidated",
    "environment.head_rolled_back",
    "execution_policy.granted",
    "github.connection_configured",
    "github.connection_revoked",
    "github.issues_synced",
    "github.project_bound",
    "intake.follow_up_created",
    "intake.message_recorded",
    "intake.request_created",
    "issue_delivery.applied",
    "issue_delivery.failed",
    "issue_delivery.pending",
    "issue_delivery.retried",
    "issue_link.created",
    "issue_intake.batch_acknowledged",
    "issue_intake.batch_revoked",
    "issue_intake.policy_configured",
    "issue_intake.policy_disabled",
    "issue_intake.policy_updated",
    "issue_intake.queue_blocked",
    "issue_intake.queue_recovered",
    "issue_intake.queue_reconciled",
    "issue_intake.queue_retry",
    "lead.approved",
    "lead.assessment_recorded",
    "lead.plan_completed",
    "lead.plan_frozen",
    "lead.plan_summary_saved",
    "lead.proposal_recorded",
    "lead.question_answered",
    "lead.question_asked",
    "lead.request_blocked",
    "lead.request_created",
    "lead.started",
    "lead.state_changed",
    "lead.withdrawn",
    "lead.work_failed",
    "model.call_ambiguous",
    "model.call_authorized",
    "model.call_released",
    "model.call_resolved",
    "model.call_settled",
    "provider.settings_configured",
    "settings.runtime_updated",
    "skill.pack.refresh_blocked",
    "skill.pack.refresh_due",
    "skill.pack.refresh_queued",
    "skill.pack.refreshed",
    "provider.session_active",
    "provider.tool_event",
    "provider.session_cancel_requested",
    "provider.session_cleaned",
    "provider.session_intended",
    "provider.turn_authorized",
    "provider.turn_request_bound",
    "provider.turn_resolved",
    "provider.turn_settled",
    "provider.session_terminal",
    "plan.recompiled",
    "project.base_advanced",
    "project.config_updated",
    "project.discovery_completed",
    "project.excluded_paths_updated",
    "project.registered",
    "project.sync_state_updated",
    "quality.acceptance_oracle_frozen",
    "quality.gate_decided",
    "quality.gate_reevaluated",
    "quality.receipt_recorded",
    "repair.auto_retry_scheduled",
    "run.created",
    "run.status_changed",
    "worker.claimed",
    "worker.claim_released",
    "worker.registered",
    "worker.session_rotated",
    "worker.stagnation_finalized",
    "worker.terminal_reported",
    "work_integration.started",
    "workflow.checkpoint.recorded",
    "workflow.step.blocked",
    "workflow.step.failed",
    "workflow.step.started",
    "workflow.step.succeeded",
    "config.exported",
    "evaluation.fixture_matrix_recorded",
    "evaluation.fixture_arm_measured",
    "plan.consistency_reviewed",
    "config.validated",
    "config.imported",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub sequence: i64,
    pub subject_id: String,
    pub kind: String,
    pub detail: String,
    pub recorded_at: String,
}

/// Paginated durable event ledger response. `nextCursor` is the last returned
/// sequence when more rows exist; callers pass it as `?after=`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPage {
    pub events: Vec<Event>,
    pub next_cursor: Option<i64>,
    pub has_more: bool,
    pub limit: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CandidateRecord {
    pub id: String,
    pub attempt_id: String,
    pub action_spec_sha256: String,
    pub commit_sha: String,
    pub tree_sha: String,
    pub implementer_id: String,
    pub created_at: String,
    #[serde(default)]
    pub integration: bool,
    #[serde(default)]
    pub lineage: Vec<String>,
    #[serde(default)]
    pub final_source: crate::quality::CandidateFinalSource,
    #[serde(default)]
    pub environment_revision_sha256: String,
    #[serde(default)]
    pub environment_revision_seq: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CandidateInspection {
    pub candidate: CandidateRecord,
    pub action_id: String,
    pub action_spec: ActionSpec,
    pub action_spec_sha256: String,
    pub repository: String,
    pub base_commit: String,
    pub integration: bool,
    pub lineage: Vec<String>,
    /// Frozen independent acceptance oracle bound to the exact Action and base
    /// commit, when one exists. The verifier must execute its checks and bind
    /// its digest into the receipt.
    #[serde(default)]
    pub acceptance_oracle: Option<crate::acceptance_oracle::AcceptanceOracle>,
    /// Exact frozen environment bound to the Campaign. The verifier selects
    /// every check's builder image from this record.
    #[serde(default)]
    pub environment_execution: Option<crate::planning::environment::EnvironmentExecutionBinding>,
    /// Active immutable environment revision at inspection time.
    #[serde(default)]
    pub active_environment_revision:
        Option<crate::planning::environment_revision::EnvironmentRevision>,
    /// Effective candidate-bound environment revision (candidate snapshot or
    /// later revision-scoped verifier revalidation).
    #[serde(default)]
    pub candidate_environment_revision_sha256: String,
    #[serde(default)]
    pub candidate_environment_revision_seq: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NewCandidate {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub action_spec_sha256: String,
    pub commit_sha: String,
    pub tree_sha: String,
    #[serde(default)]
    pub final_source: crate::quality::CandidateFinalSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salvage: Option<CandidateSalvageClaim>,
}

/// The only Worker-supplied salvage fact accepted by Core. Every trigger and
/// receipt is derived from durable Core records; this claim only binds the
/// stable work-item identity to the submission.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CandidateSalvageClaim {
    pub work_item_id: String,
}

/// Core-derived, exact-candidate salvage evidence recorded in the immutable
/// `worker.stagnation_finalized` event. No field is copied from an unverified
/// Worker count.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CandidateSalvageEvidence {
    pub campaign_id: String,
    pub work_item_id: String,
    pub attempt_id: String,
    pub model_turns: u64,
    pub final_nudges: u64,
    pub frozen_checks: u64,
    pub passed_checks: u64,
    pub written: bool,
    pub decision: String,
    pub reason: String,
    pub policy_id: String,
    pub authorization_id: String,
    pub diagnose_checkpoint_id: String,
    pub stagnant_checkpoints: u32,
    pub unsuccessful_replans: u32,
    pub diff: CandidateSalvageDiff,
    pub check_receipts: Vec<CandidateSalvageCheckReceipt>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CandidateSalvageDiff {
    pub changed_files: u64,
    pub changed_paths: Vec<String>,
    pub diff_stat: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CandidateSalvageCheckReceipt {
    pub check_id: String,
    pub receipt_id: String,
    pub result_sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NewIntegratedCandidate {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub action_spec_sha256: String,
    pub commit_sha: String,
    pub tree_sha: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QualityRole {
    Verifier,
    Reviewer,
}

impl QualityRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verifier => "verifier",
            Self::Reviewer => "reviewer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewMechanism {
    #[default]
    Deterministic,
    Model,
    /// Independent review executed by the official Codex App Server review
    /// transport. It is model-backed but does not use Core's chat gateway or a
    /// model-call reservation.
    CodexAppServer,
}

impl ReviewMechanism {
    /// Model-backed reviews must provide model provenance; the transport may be
    /// Core's chat gateway or the official Codex App Server.
    pub const fn is_model_backed(self) -> bool {
        matches!(self, Self::Model | Self::CodexAppServer)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deterministic => "DETERMINISTIC",
            Self::Model => "MODEL",
            Self::CodexAppServer => "CODEX_APP_SERVER",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "DETERMINISTIC" => Some(Self::Deterministic),
            "MODEL" => Some(Self::Model),
            "CODEX_APP_SERVER" => Some(Self::CodexAppServer),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct QualityReceiptInput {
    pub receipt_id: String,
    pub principal_id: String,
    #[serde(default)]
    pub reviewer_role: Option<crate::planning::ReviewerRole>,
    /// Digest of the frozen acceptance oracle this receipt certifies, or empty
    /// for legacy Actions with no frozen oracle.
    #[serde(default)]
    pub oracle_digest: String,
    #[serde(default)]
    pub environment_revision_sha256: String,
    #[serde(default)]
    pub environment_revision_seq: u32,
    pub action_spec_sha256: String,
    pub commit_sha: String,
    pub tree_sha: String,
    pub result: ReceiptResult,
    pub evidence: EvidenceKind,
    #[serde(default)]
    pub findings: Vec<crate::review::ReviewFinding>,
    #[serde(default)]
    pub mechanism: ReviewMechanism,
    #[serde(default)]
    pub model_provider: String,
    #[serde(default)]
    pub model_name: String,
    #[serde(default)]
    pub model_reservation_id: String,
    #[serde(default)]
    pub model_request_sha256: String,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub cost_micros: u64,
    #[serde(default)]
    pub usage_known: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QualityReceiptRecord {
    pub receipt_id: String,
    pub candidate_id: String,
    pub role: QualityRole,
    pub principal_id: String,
    pub reviewer_role: Option<crate::planning::ReviewerRole>,
    #[serde(default)]
    pub oracle_digest: String,
    #[serde(default)]
    pub environment_revision_sha256: String,
    #[serde(default)]
    pub environment_revision_seq: u32,
    pub action_spec_sha256: String,
    pub commit_sha: String,
    pub tree_sha: String,
    pub result: ReceiptResult,
    pub evidence: EvidenceKind,
    pub findings: Vec<crate::review::ReviewFinding>,
    pub mechanism: ReviewMechanism,
    pub model_provider: String,
    pub model_name: String,
    pub model_reservation_id: String,
    #[serde(default)]
    pub model_request_sha256: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
    pub received_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GateRecord {
    pub candidate_id: String,
    pub outcome: GateOutcome,
    pub reasons: Vec<String>,
    pub decided_at: String,
}

/// Append-only deterministic repair authorization for one candidate.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutonomyRepairRecord {
    pub repair_id: String,
    pub campaign_id: String,
    pub candidate_id: String,
    pub work_item_id: String,
    pub repair_trigger: String,
    pub risk_class: String,
    pub total_points: u16,
    pub critical_count: u32,
    pub blocking_count: u32,
    pub warning_count: u32,
    pub info_count: u32,
    pub cycle_index: u32,
    pub decision: String,
    pub reason_code: String,
    pub reason: String,
    pub policy_sha256: String,
    pub reviewer_receipt_id: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QualityIngestResult {
    pub receipt: QualityReceiptRecord,
    pub gate: Option<GateRecord>,
}

#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
    /// SQLite permits one writer. Serialize write transactions through an
    /// async gate so callers never hold a blocking lock or a connection mutex
    /// across an await. Reads continue under WAL.
    write_lock: Arc<tokio::sync::Mutex<()>>,
    /// Process-local provider model discovery cache. It is not authoritative
    /// state: it can only substantiate a model ID while the provider connection
    /// is enabled, credentialed and has an implemented adapter. A poisoned or
    /// empty cache fails closed.
    provider_models: Arc<std::sync::RwLock<crate::provider_catalog::ProviderModelCache>>,
}

impl Database {
    /// Start one writer transaction with `BEGIN IMMEDIATE` so separate SQLite
    /// connections and processes contend on the write lock up front instead of
    /// failing with `SQLITE_BUSY` after a deferred read-to-write upgrade.
    pub(crate) async fn begin_write(
        &self,
    ) -> Result<sqlx_sqlite::SqliteTransaction<'static>, Error> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    /// Open or create the database through versioned migrations. Existing
    /// experimental rows are adopted by `0001_initial.sql`; an incompatible
    /// schema fails with a database error instead of being recreated.
    pub async fn open(path: &Path) -> Result<Self, Error> {
        prepare_database_file(path)?;
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .min_connections(0)
            .acquire_timeout(Duration::from_secs(30))
            .connect_with(options)
            .await?;
        // Migration 0045 rebuilds `provider_turn_reservations` with DROP TABLE,
        // which fails on a populated v44 database whose child tables still
        // reference it. Repair that intermediate state deterministically and
        // let the canonical migrator record 0045/0046 and their checksums.
        upgrade_subscription_turn_cost::prepare(&pool).await?;
        execution_profiles::prepare_legacy_profiles(&pool).await?;
        migrate!("../migrations").run(&pool).await?;
        #[cfg(any(test, feature = "test-support"))]
        install_test_subscription_dispatch_admissions(&pool).await?;
        issue_intake::recover_issue_intake_leases_on_open(&pool).await?;
        // Fail closed if an unrelated/older schema was present and the
        // migrations could not establish the expected columns.
        sqlx::query::query(
            "SELECT id,repository,base_commit,created_at,identity FROM projects LIMIT 0",
        )
        .execute(&pool)
        .await?;
        let database = Self {
            pool,
            write_lock: Arc::new(tokio::sync::Mutex::new(())),
            provider_models: Arc::new(std::sync::RwLock::new(
                crate::provider_catalog::ProviderModelCache::default(),
            )),
        };
        if let Ok(config) = database.runtime_config().await {
            database
                .apply_storage_retention(&config.storage, Utc::now())
                .await?;
        }
        Ok(database)
    }

    /// Snapshot the process-local provider model catalog. Cloning releases the
    /// lock before any await so no blocking guard crosses an async boundary.
    pub fn provider_model_cache(&self) -> crate::provider_catalog::ProviderModelCache {
        match self.provider_models.read() {
            Ok(cache) => cache.clone(),
            Err(_) => crate::provider_catalog::ProviderModelCache::default(),
        }
    }

    /// Record one bounded discovery outcome. An unavailable outcome replaces the
    /// entry with an empty catalog, so stale model IDs never keep a route
    /// executable after a failed rediscovery.
    pub fn record_provider_model_discovery(
        &self,
        discovery: crate::provider_catalog::ProviderModelCatalogEntry,
    ) {
        if let Ok(mut cache) = self.provider_models.write() {
            cache.record(discovery);
        }
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    pub async fn events(&self) -> Result<Vec<Event>, Error> {
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT sequence,subject_id,kind,detail,recorded_at FROM events ORDER BY sequence",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(sequence, subject_id, kind, detail, recorded_at)| Event {
                sequence,
                subject_id,
                kind,
                detail,
                recorded_at,
            })
            .collect())
    }

    /// Return a bounded suffix of the ledger strictly after `after`.
    pub async fn events_after(&self, after: i64, limit: usize) -> Result<Vec<Event>, Error> {
        if after < 0 {
            return Err(Error::Invalid("event cursor"));
        }
        let limit = limit.clamp(1, EVENTS_PAGE_MAX) as i64;
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT sequence,subject_id,kind,detail,recorded_at FROM events
             WHERE sequence > ?1 ORDER BY sequence LIMIT ?2",
        )
        .bind(after)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(sequence, subject_id, kind, detail, recorded_at)| Event {
                sequence,
                subject_id,
                kind,
                detail,
                recorded_at,
            })
            .collect())
    }

    /// Return one bounded event page strictly after `after`. The extra row is
    /// fetched only to compute `has_more`/`next_cursor`; it is never returned.
    pub async fn events_page(&self, after: i64, limit: usize) -> Result<EventPage, Error> {
        if after < 0 {
            return Err(Error::Invalid("event cursor"));
        }
        let limit = limit.clamp(1, EVENTS_PAGE_MAX);
        let rows: Vec<(i64, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT sequence,subject_id,kind,detail,recorded_at FROM events
             WHERE sequence > ?1 ORDER BY sequence LIMIT ?2",
        )
        .bind(after)
        .bind(i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX))
        .fetch_all(&self.pool)
        .await?;
        let has_more = rows.len() > limit;
        let events: Vec<Event> = rows
            .into_iter()
            .take(limit)
            .map(|(sequence, subject_id, kind, detail, recorded_at)| Event {
                sequence,
                subject_id,
                kind,
                detail,
                recorded_at,
            })
            .collect();
        let next_cursor = if has_more {
            events.last().map(|event| event.sequence)
        } else {
            None
        };
        Ok(EventPage {
            events,
            next_cursor,
            has_more,
            limit,
        })
    }

    /// Count events still ahead of the durable export cursor.
    pub async fn event_count_after(&self, after: i64) -> Result<u64, Error> {
        let (count,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM events WHERE sequence > ?1")
                .bind(after)
                .fetch_one(&self.pool)
                .await?;
        Ok(count.max(0) as u64)
    }

    /// Read the last event sequence confirmed by the OTLP collector.
    pub async fn observability_cursor(&self) -> Result<i64, Error> {
        let row: Option<(i64,)> =
            sqlx::query_as::query_as("SELECT last_sequence FROM observability_cursor WHERE id=1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(sequence,)| sequence).unwrap_or(0))
    }

    /// Advance the durable export cursor monotonically. Callers persist this
    /// only after the collector accepted the corresponding batch.
    pub async fn advance_observability_cursor(&self, sequence: i64) -> Result<(), Error> {
        if sequence < 0 {
            return Err(Error::Invalid("event cursor"));
        }
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO observability_cursor(id,last_sequence,updated_at) VALUES (1,?1,?2)
             ON CONFLICT(id) DO UPDATE SET
               last_sequence=excluded.last_sequence,
               updated_at=excluded.updated_at
             WHERE excluded.last_sequence > observability_cursor.last_sequence",
        )
        .bind(sequence)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) async fn insert_event_for_test(
        &self,
        subject_id: &str,
        kind: &str,
        detail: &str,
    ) -> Result<i64, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        record_event(&mut transaction, subject_id, kind, detail).await?;
        let (sequence,): (i64,) =
            sqlx::query_as::query_as("SELECT sequence FROM events ORDER BY sequence DESC LIMIT 1")
                .fetch_one(&mut *transaction)
                .await?;
        transaction.commit().await?;
        Ok(sequence)
    }

    /// Append one event only when the same subject, kind and bounded detail do
    /// not already exist. Scheduler passes and retries therefore converge on one
    /// durable alert instead of duplicating it.
    pub async fn record_event_once(
        &self,
        subject_id: &str,
        kind: &str,
        detail: &str,
    ) -> Result<bool, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let existing: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT sequence FROM events
             WHERE subject_id=?1 AND kind=?2 AND detail=?3 LIMIT 1",
        )
        .bind(subject_id)
        .bind(kind)
        .bind(detail)
        .fetch_optional(&mut *transaction)
        .await?;
        if existing.is_some() {
            transaction.commit().await?;
            return Ok(false);
        }
        record_event(&mut transaction, subject_id, kind, detail).await?;
        transaction.commit().await?;
        Ok(true)
    }
}

impl From<crate::lead::LeadError> for Error {
    fn from(error: crate::lead::LeadError) -> Self {
        match error {
            crate::lead::LeadError::Delegation(_) => Self::Forbidden(error.to_string()),
            _ => Self::Delegation(error.to_string()),
        }
    }
}

impl From<crate::execution_profile::ExecutionProfileError> for Error {
    fn from(error: crate::execution_profile::ExecutionProfileError) -> Self {
        Self::Validation(error.to_string())
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::Database(database) => {
                if database.is_unique_violation() {
                    return Self::Conflict("duplicate record");
                }
                if database.is_foreign_key_violation() {
                    return Self::Constraint("foreign key violation".into());
                }
                if database.code().as_deref() == Some("5")
                    || database
                        .message()
                        .to_ascii_lowercase()
                        .contains("database is locked")
                {
                    return Self::Busy;
                }
                Self::Sqlx(error)
            }
            _ => Self::Sqlx(error),
        }
    }
}

#[cfg(unix)]
fn prepare_database_file(path: &Path) -> Result<(), Error> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(Error::Invalid(
                    "database path must be a regular non-symlink file",
                ));
            }
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err(Error::Invalid(
                    "existing database file grants group or other access",
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true).mode(0o600);
            match options.open(path) {
                Ok(file) => {
                    drop(file);
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    prepare_database_file(path)
                }
                Err(error) => Err(Error::File(error)),
            }
        }
        Err(error) => Err(Error::File(error)),
    }
}

#[cfg(not(unix))]
fn prepare_database_file(path: &Path) -> Result<(), Error> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => Err(
            Error::Invalid("database path must be a regular non-symlink file"),
        ),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(file) => {
                    drop(file);
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    prepare_database_file(path)
                }
                Err(error) => Err(Error::File(error)),
            }
        }
        Err(error) => Err(Error::File(error)),
    }
}

async fn record_event(
    connection: &mut sqlx_sqlite::SqliteConnection,
    subject_id: &str,
    kind: &str,
    detail: &str,
) -> Result<(), Error> {
    if !EVENT_KINDS.contains(&kind) {
        return Err(Error::Invalid("unknown event kind"));
    }
    let storage = runtime_settings::storage_policy_in(connection).await?;
    let detail = crate::runtime_config::bound_text_payload(detail, storage.max_payload_bytes);
    sqlx::query::query(
        "INSERT INTO events(subject_id,kind,detail,recorded_at) VALUES (?1,?2,?3,?4)",
    )
    .bind(subject_id)
    .bind(kind)
    .bind(detail)
    .bind(Utc::now().to_rfc3339())
    .execute(connection)
    .await?;
    Ok(())
}

async fn replay(
    connection: &mut sqlx_sqlite::SqliteConnection,
    key: &str,
    operation: &str,
    request_digest: &str,
) -> Result<Option<String>, Error> {
    let existing: Option<(String, String, String)> = sqlx::query_as::query_as(
        "SELECT operation,request_digest,resource_id FROM idempotency WHERE key=?1",
    )
    .bind(key)
    .fetch_optional(connection)
    .await?;
    match existing {
        Some((saved_operation, saved_digest, id))
            if saved_operation == operation && saved_digest == request_digest =>
        {
            Ok(Some(id))
        }
        Some(_) => Err(Error::Conflict(
            "idempotency key reused for another request",
        )),
        None => Ok(None),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut input = b"factory-worker-registration-key-v1\0".to_vec();
    input.extend_from_slice(message);
    let tag = ring::hmac::sign(&key, &input);
    tag.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

mod acceptance_oracle;
mod accounting;
mod agent_roles;
mod agent_runtime;
mod agent_tools;
mod agent_workgraph;
pub use agent_roles::{CapabilityProbeAuthorization, NewCapabilityProbeAuthorization};
pub use agent_runtime::{
    AgentCampaignFactsView, AgentCampaignRuntimeState, AgentCampaignSpec, AgentCandidateContext,
    AgentHandoffReceiptView, AgentHandoffRecord, AgentLease, AgentPrincipal,
    AgentReconciliationSummary, AgentRepairEvidence, AgentRepairPacket, AgentRouteRevision,
    AgentRuntimeEvent, AgentSchedulerPolicy, AgentSession, AgentStoredFinding, AgentStoredProposal,
    AgentSupervisionRecords, AgentSupervisionReplay, FreezeAgentCampaign, FrozenAgentTopology,
    NewAgentLease, NewAgentRepairPacket, NewAgentSession, NewRoleUsage, NewRoleUsageOwned,
    RoleVerdict,
};
pub use agent_tools::{
    AgentToolAttemptContext, AgentToolGatewayAuthorization, PreparedAttemptTools,
};
pub use agent_workgraph::{
    AgentCandidateWorkUnitScope, AgentV3ToolPack, AgentV3ToolPackWrite,
    AgentWorkGraphMaterialization, AgentWorkUnitRecord,
};
mod authorization;
pub use authorization::{
    CampaignAuthorizationRecord, NO_BILLABLE_ENVELOPE, NewCampaignAuthorization,
    SubscriptionFundingRecord,
};
mod agentic_assessments;
mod agentic_charter;
mod agentic_knowledge;
mod agentic_operations;
mod agentic_participants;
mod agentic_plans;
mod autonomy_exceptions;
mod consistency;
mod delegations;
mod fixture_evals;
pub use autonomy_exceptions::{DecideAutonomyException, NewAutonomyException};
mod execution_profiles;
pub use execution_profiles::{
    ExecutionProfileAudit, ExecutionProfileDefaultBinding, ExecutionProfileDefaultSource,
    ExecutionProfileRecord, ResolvedExecutionProfile,
};
mod github;
pub use github::{
    GitHubConnectionAudit, GitHubConnectionRecord, GitHubIssueDetail, GitHubIssueFilters,
    GitHubIssueList, GitHubIssueSummary, GitHubSyncFailureWrite, GitHubSyncResultWrite,
    GitHubSyncStateRecord, NewProjectGitHubBinding, ProjectGitHubBinding,
};
mod inference_ledger;
mod lead;
mod license_decisions;
pub use license_decisions::{
    LICENSE_DELEGATION_MATTER, LICENSE_DELEGATION_OPTION, LicenseDecisionRecord,
};
mod model_calls;
pub use crate::inference_ledger::{
    CampaignEnvelopeBindingInput, CampaignInferenceRequirement, InferenceEnvelopeRecord,
    InferenceLedgerMode, InferencePricingQuote, InferenceReservationRecord,
    MarkInferenceDispatchedInput, NewInferenceAuthorization, NewInferenceEnvelope,
    NewInferencePricingQuote, ReconcileInferenceInput, ReconciliationOutcome,
    RevokeInferenceEnvelopeInput,
};
pub use lead::{
    ActionDraftRecord, AuthenticatedOperatorApproval, CampaignExecutionBindingRecord,
    ExpectedStartBinding, LeadRequestRecord, LeadStartEvidenceRecord, LeadStartResult,
    LeadTaskRecord, LeadWithdrawalRecord, NewDraftLeadRequest, StartAuthority,
    ValidatedAutonomyContext,
};
mod intake;
pub use intake::{
    ExecutionPolicyGrantRecord, ExecutionPolicyGrantResult, IntakeApprovalContext,
    IntakeMessageOutcome, IntakeMessageRecord, IntakeRequestRecord, LeadExecutionContextRecord,
    NewExecutionPolicyGrant,
};
mod issue_intake;
pub use issue_intake::{
    ClaimedIssueIntakeItem, IssueIntakeBatchResult, IssueIntakeBatchState, IssueIntakeItemState,
    IssueIntakeLimits, IssueIntakePolicyResult, IssueIntakeQueueFailure,
    IssueIntakeReconcileResult, IssueIntakeState, NewIssueIntakeBatch, NewIssueIntakeBatchItem,
    NewIssueIntakePolicy, NewIssueIntakePolicyV2,
};
mod issue_links;
pub use issue_links::{
    ClaimedIssueDeliveryAttempt, IssueDeliveryClaimOutcome, IssueDeliveryEventCompletion,
    NewIssueDeliveryEvent,
};
pub use model_calls::{
    LicenseEvidenceReservation, ModelCallDecision, ModelCallGrant, ModelCallPolicy,
    ModelCallRecord, ModelCallResult, ModelCallRole, ModelCallUsage, NewModelCallAuthorization,
};
mod delivery;
pub use delivery::{
    DeliveryAttemptUpdate, NewDeliveryAttempt, NewDeliveryAttemptEvent, NewDeliveryDecision,
    NewDeliveryIncident,
};
mod lifecycle;
pub mod participants;
pub use participants::{
    ParticipantEvidence, ParticipantPage, ParticipantPageInfo, ParticipantQuery, ParticipantRecord,
    ParticipantRoute, ParticipantSession, ParticipantSource, ParticipantUsage,
    ProviderSessionContext, ProviderToolEventProjection, ProviderToolEventView,
};
mod execution_receipts;
mod portable_config;
mod project_configs;
pub use execution_receipts::{ExecutionCheckInput, ExecutionCheckReceiptRecord};
pub use portable_config::PortableConfigImport;
mod environment;
mod environment_revisions;
pub use environment::{
    CampaignEnvironmentBinding, StoredEnvironmentPlan, StoredEnvironmentSpec,
    StoredIdentityFactsReceipt,
};
#[cfg(any(test, feature = "test-support"))]
pub use environment::{
    TestEnvironmentBinding, apply_test_environment_binding,
    apply_test_environment_binding_if_enabled, test_environment_binding,
    test_environment_binding_opt_in,
};
pub use environment_revisions::{
    EnvironmentInstallReplay, EnvironmentInstallStart, EnvironmentRevisionProjection,
};
mod provider_extra_usage;
mod provider_sessions;
mod provider_settings;
mod subscription_admissions;
pub use agentic_assessments::{AgenticAssessmentRecord, NewAgenticAssessment};
pub use agentic_charter::{
    AgenticCharterRecord, AgenticOwnerDecisionRecord, NewAgenticCharter, NewAgenticOwnerDecision,
    RESERVED_MATTERS,
};
pub use agentic_knowledge::{
    AgenticKnowledgePackRecord, KnowledgeGapRecord, NewAgenticKnowledgePack, NewKnowledgeGapRecord,
    NewSkillGapRecord, NewSkillRefreshRequest, NewSkillSessionPin, NewSkillUse, SkillGapRecord,
    SkillRefreshRequestRecord, SkillSessionPinRecord,
};
pub use agentic_operations::AgenticOperationRecord;
pub use agentic_participants::AgenticParticipantPlanRecord;
pub use agentic_plans::{
    AgenticSpecIssueRecord, AgenticSpecPublicationRecord, AgenticSpecRecord,
    AgenticWorkGraphRecord, NewAgenticSpecDraft, NewAgenticSpecPublication, NewAgenticWorkGraph,
};
pub use project_configs::NewProjectConfig;
pub use provider_extra_usage::{
    DeclareProviderExtraUsage, DeclaredProviderExtraUsage, ProviderExtraUsageDeclaration,
};
pub use provider_settings::{
    ProviderConnectionMetadata, ProviderSettingsAudit, ProviderSettingsRecord,
    ProviderSettingsWrite,
};
pub use subscription_admissions::{
    OwnerExtraUsageBinding, ScopeAdmissionRecord, ScopeAdmissionWrite,
    subscription_request_fingerprint,
};
mod runtime_settings;
pub use runtime_settings::{FactorySettings, RuntimeConfigUpdate};
mod projects;
pub use projects::{ProjectCampaignSummary, ProjectDiscoveryRecord, RegisterProjectSource};
mod planning;
#[cfg(feature = "test-support")]
mod wave12_fixture;
pub use planning::{
    NewPlanReview, OpenSpecProjectionRecord, PlanReviewRecord, PlanningArtifactRecord,
};
#[cfg(feature = "test-support")]
pub use wave12_fixture::TRACE_RETRY_REQUEST as WAVE12_TRACE_RETRY_REQUEST;
mod quality;
pub use quality::{CanonicalReviewerEvidenceReceipt, CanonicalReviewerEvidenceView};
mod tool_gateway;
mod upgrade_subscription_turn_cost;
mod wave0_contracts;
mod workers;
pub use workers::{AssignedProviderGrant, WorkerSkillOutcome};
mod workflow;
pub use tool_gateway::ToolGatewayCallRecord;

mod events;
#[cfg(test)]
mod issue_intake_tests;
mod stage_telemetry;
#[cfg(test)]
mod tests;

/// Test-only subscription dispatch admission fixtures.
///
/// Milestone 1 deliberately records subscription proposals and refuses every
/// provider dispatch until trusted verification exists. Ledger, gateway, routing
/// and Worker regressions still need to exercise dispatch intent, ambiguity,
/// settlement, replay and egress binding, so an individual test can opt a
/// specific scope into this explicit per-database fixture.
///
/// Safety properties:
///
/// * the table and helpers exist only under `cfg(test)` or the explicit
///   `test-support` feature; default/release builds
///   contain no such table, helper or branch;
/// * it is not an environment variable or a runtime switch;
/// * the gate consults it only when no `subscription_funding_policies` row
///   exists for the Campaign, so a persisted proposal in any state always wins;
/// * admission is keyed by the exact scope, so opting one test scope in does not
///   admit another.
#[cfg(any(test, feature = "test-support"))]
const TEST_SUBSCRIPTION_DISPATCH_ADMISSIONS: &str = "test_subscription_dispatch_admissions";

#[cfg(any(test, feature = "test-support"))]
async fn install_test_subscription_dispatch_admissions(pool: &SqlitePool) -> Result<(), Error> {
    sqlx::query::query(
        "CREATE TABLE IF NOT EXISTS test_subscription_dispatch_admissions (
           scope TEXT PRIMARY KEY CHECK (length(scope) > 0),
           fixture_only INTEGER NOT NULL DEFAULT 0 CHECK (fixture_only IN (0,1)),
           created_at_ms INTEGER NOT NULL CHECK (created_at_ms > 0)
         );
         CREATE TABLE IF NOT EXISTS test_subscription_fixture_mode (
           id INTEGER PRIMARY KEY CHECK (id = 1),
           enabled INTEGER NOT NULL CHECK (enabled IN (0,1))
         )",
    )
    .execute(pool)
    .await?;
    let fixture = cfg!(test) || std::env::var("FACTORY_PROVIDER_KIND").as_deref() == Ok("fixture");
    sqlx::query::query(
        "INSERT INTO test_subscription_fixture_mode(id,enabled) VALUES (1,?1)
         ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled",
    )
    .bind(i64::from(fixture))
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
impl Database {
    pub(crate) fn test_pool(&self) -> &SqlitePool {
        &self.pool
    }

    pub(crate) async fn test_ensure_project_config(&self, project_id: &str) -> Result<(), Error> {
        let mut transaction = self.begin_write().await?;
        self.ensure_project_config(&mut transaction, project_id)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Database {
    /// Opt one test scope into the ledger fixture. This grants no provider
    /// entitlement outside the test process and is never reachable in a
    /// production build.
    pub async fn admit_test_subscription_dispatch(&self, scope: &str) -> Result<(), Error> {
        if scope.trim().is_empty() {
            return Err(Error::Invalid("test dispatch admission scope"));
        }
        sqlx::query::query(&format!(
            "INSERT INTO {TEST_SUBSCRIPTION_DISPATCH_ADMISSIONS}(scope,fixture_only,created_at_ms)
             VALUES (?1,?2,?3) ON CONFLICT(scope) DO NOTHING"
        ))
        .bind(scope)
        .bind(i64::from(scope == "*"))
        .bind(Utc::now().timestamp_millis())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-only deterministic fault point for the 0045 upgrade preflight.
    /// Compiled out of release builds and never reachable in production.
    pub fn set_test_subscription_upgrade_failure(after_egress: bool) {
        upgrade_subscription_turn_cost::set_test_failure_after_egress(after_egress);
    }

    /// Test-support only: remove a persisted subscription policy so the
    /// explicit test-scope admission applies. Never reachable in production.
    pub async fn clear_test_subscription_funding_policy(
        &self,
        campaign_id: &str,
    ) -> Result<(), Error> {
        sqlx::query::query("DROP TRIGGER IF EXISTS subscription_funding_policy_immutable_delete")
            .execute(&self.pool)
            .await?;
        sqlx::query::query("DELETE FROM subscription_funding_policies WHERE campaign_id=?1")
            .bind(campaign_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Database {
    /// Explicitly opt this disposable test database into fixture admission.
    /// Unlike the process environment, this does not affect other tests that
    /// open a different database concurrently.
    pub async fn enable_test_subscription_fixture_mode(&self) -> Result<(), Error> {
        sqlx::query::query(
            "INSERT INTO test_subscription_fixture_mode(id,enabled) VALUES (1,1)
             ON CONFLICT(id) DO UPDATE SET enabled=1",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) async fn test_subscription_dispatch_admitted_for_route_in_tx(
    connection: &mut sqlx_sqlite::SqliteConnection,
    scope: &str,
    provider: &str,
    _model: &str,
) -> Result<bool, Error> {
    if !test_subscription_dispatch_admitted_in_tx(connection, scope).await? {
        return Ok(false);
    }
    // Library unit tests never exercise a real adapter; the test-support
    // feature in a real binary still has to prove a fixture route. A model
    // name is not transport evidence, so only the explicit fixture provider
    // or a configured test upstream is accepted.
    if cfg!(test) || provider == "fixture" {
        return Ok(true);
    }
    let base_url: Option<(String,)> =
        sqlx::query_as::query_as("SELECT base_url FROM provider_settings WHERE provider=?1")
            .bind(provider)
            .fetch_optional(&mut *connection)
            .await?;
    Ok(base_url.is_some_and(|(value,)| crate::provider_catalog::is_test_upstream_url(&value)))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) async fn test_subscription_dispatch_admitted_in_tx(
    connection: &mut sqlx_sqlite::SqliteConnection,
    scope: &str,
) -> Result<bool, Error> {
    // `*` is reserved for the disposable Compose E2E database, where the
    // Campaign identity is created inside approval and cannot be admitted
    // before the Worker may claim it. This seam is still debug-only, applies
    // only when no funding policy row exists, and can never relax a persisted
    // disabled, paused or invalid policy.
    let fixture: Option<(i64,)> =
        sqlx::query_as::query_as("SELECT enabled FROM test_subscription_fixture_mode WHERE id=1")
            .fetch_optional(&mut *connection)
            .await?;
    if fixture != Some((1,)) {
        return Ok(false);
    }
    let exact: Option<(String,)> = sqlx::query_as::query_as(&format!(
        "SELECT scope FROM {TEST_SUBSCRIPTION_DISPATCH_ADMISSIONS} WHERE scope=?1"
    ))
    .bind(scope)
    .fetch_optional(&mut *connection)
    .await?;
    if exact.is_some() {
        return Ok(true);
    }
    let wildcard: Option<(i64, i64)> = sqlx::query_as::query_as(&format!(
        "SELECT a.fixture_only,m.enabled
         FROM {TEST_SUBSCRIPTION_DISPATCH_ADMISSIONS} a
         JOIN test_subscription_fixture_mode m ON m.id=1
         WHERE a.scope='*'"
    ))
    .fetch_optional(&mut *connection)
    .await?;
    Ok(wildcard == Some((1, 1)))
}
