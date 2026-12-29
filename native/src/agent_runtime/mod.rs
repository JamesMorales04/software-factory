//! S2 per-role agent runtime.
//!
//! Each model-backed role has its own session, principal, effective route,
//! tool pack and typed output. The runtime resolves the exact `agent_role_route`
//! revision, refuses a non-executable or unverified route before any provider
//! call, calls the existing model gateway/ledger through [`AgentProvider`] and
//! records the effective route in `role_usage`.
//!
//! The Lead is a pure coordinator: deterministic routing needs no model call,
//! and its typed output schema contains no plan, specification, change or review.
//! Triage, Planner and Spec Manager are independent agents whose decoded output
//! Core validates with the existing deterministic functions. The Supervisor is
//! read-only and every proposal is applied by [`supervisor`], never by itself.
//!
//! Decision mechanisms: route resolution, capability checks, replay, schemas and
//! domain validation are `DETERMINISTIC`; proposals are `MODEL`/`HYBRID`.

pub mod api;
pub mod campaign;
pub mod provider;
pub mod routing;
pub mod supervisor;

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::agent_assets::{BundleOptions, DomainSkillInput, PromptBundle, compose_bundle};
use crate::agent_handoff::{HandoffError, HandoffState, HandoffTask};
use crate::agent_roles::{
    AgentCapabilityVerificationState, AgentRoleConfigView, AgentRoleDefinition, AgentRoleRoute,
    AgentSupervisorPolicy, AgentThinking, ReviewerSpecialization, ToolPack,
};
use crate::agentic::{
    AgenticTriageModel, Assurance, ChangeRoute, FrozenSpec, SpecDraftModel, TriageDecision,
    TriageSignals, ValidatedWorkGraph, compile_spec, merge_model_decision, triage,
    validate_work_graph,
};
use crate::db::{AgentHandoffRecord, AgentLease, AgentSession, Database, NewRoleUsage};
use crate::execution_profile::ReviewMode;
use crate::lead::RiskClass;
use crate::output_contracts::{self, LeadRouteOutput};

use provider::{AgentProvider, AgentProviderError, AgentProviderRequest, AgentProviderResponse};
use routing::{
    LeadHandoffContext, RoutingDecision, RoutingError, RoutingSnapshot, plan_route,
    validate_routing_decision,
};
use supervisor::{
    SupervisorError, SupervisorEvent, SupervisorLedger, SupervisorModelOutput,
    admit_supervisor_output,
};

pub const ROLE_DEFINITION_REVISION: u32 = 1;

/// Exact execution metadata frozen for one role session/call and echoed into
/// verdicts, `role_usage` and the inference ledger.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleExecutionMetadata {
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions: Vec<String>,
    pub skill_hashes: Vec<String>,
    pub schema_id: String,
    pub schema_sha256: String,
    pub reviewer_mode: Option<crate::execution_profile::ReviewMode>,
    pub reviewer_specialization: Option<crate::agent_roles::ReviewerSpecialization>,
}

impl Default for RoleExecutionMetadata {
    fn default() -> Self {
        Self {
            role_definition_revision: ROLE_DEFINITION_REVISION,
            route_revision: 1,
            prompt_bundle_revision: String::new(),
            prompt_bundle_sha256: String::new(),
            skill_revisions: Vec::new(),
            skill_hashes: Vec::new(),
            schema_id: String::new(),
            schema_sha256: String::new(),
            reviewer_mode: None,
            reviewer_specialization: None,
        }
    }
}

impl RoleExecutionMetadata {
    pub fn from_bundle(
        route: &ExecutableAgentRoute,
        bundle: &crate::agent_assets::PromptBundle,
        reviewer_mode: Option<crate::execution_profile::ReviewMode>,
        reviewer_specialization: Option<crate::agent_roles::ReviewerSpecialization>,
    ) -> Self {
        Self {
            role_definition_revision: ROLE_DEFINITION_REVISION,
            route_revision: route.route_revision,
            prompt_bundle_revision: bundle.revision.clone(),
            prompt_bundle_sha256: bundle.bundle_sha256.clone(),
            skill_revisions: bundle
                .skill_revisions
                .iter()
                .map(|skill| format!("{}@{}", skill.skill_id, skill.revision_id))
                .collect(),
            skill_hashes: bundle
                .skill_revisions
                .iter()
                .map(|skill| skill.content_sha256.clone())
                .collect(),
            schema_id: bundle.schema_id.clone(),
            schema_sha256: bundle.schema_sha256.clone(),
            reviewer_mode,
            reviewer_specialization,
        }
    }

    pub fn reviewer_mode_str(&self) -> String {
        self.reviewer_mode
            .map(|mode| mode.as_str().to_owned())
            .unwrap_or_default()
    }

    pub fn reviewer_specialization_str(&self) -> String {
        self.reviewer_specialization
            .map(|specialization| specialization.as_str().to_owned())
            .unwrap_or_default()
    }

    pub fn model_call_metadata(&self) -> crate::execution_policy::ModelCallExecutionMetadata {
        crate::execution_policy::ModelCallExecutionMetadata {
            role_definition_revision: self.role_definition_revision,
            route_revision: self.route_revision,
            prompt_bundle_revision: self.prompt_bundle_revision.clone(),
            prompt_bundle_sha256: self.prompt_bundle_sha256.clone(),
            skill_revisions_json: serde_json::to_string(&self.skill_revisions)
                .unwrap_or_else(|_| "[]".into()),
            skill_hashes_json: serde_json::to_string(&self.skill_hashes)
                .unwrap_or_else(|_| "[]".into()),
            schema_id: self.schema_id.clone(),
            schema_sha256: self.schema_sha256.clone(),
            reviewer_mode: self.reviewer_mode_str(),
            reviewer_specialization: self.reviewer_specialization_str(),
        }
    }
}
/// Core-owned protected paths that are never writable by a role, regardless of
/// a project or Campaign scope. A project may add more; it cannot remove these.
pub const CORE_FORBIDDEN_PATHS: &[&str] = &[".github/workflows", ".github/actions", "deploy"];
pub const MAX_OBJECTIVE_CHARS: usize = 8_000;
pub const MAX_PROVIDER_PROMPT_BYTES: usize = 512 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum AgentRuntimeError {
    #[error("agent role route is blocked ({code}): {message}")]
    RouteBlocked { code: String, message: String },
    #[error("agent role {role} has no executable effective route: {message}")]
    RouteUnavailable { role: String, message: String },
    #[error("agent role output failed schema or domain validation ({schema}): {detail}")]
    OutputInvalid { schema: String, detail: String },
    #[error("agent asset bundle is invalid ({code}): {detail}")]
    Asset { code: &'static str, detail: String },
    #[error("agent prompt bundle is frozen to another revision: {0}")]
    BundleFrozen(String),
    #[error("review plan failed deterministic validation ({code}): {detail}")]
    ReviewPlan { code: &'static str, detail: String },
    #[error(transparent)]
    Provider(#[from] AgentProviderError),
    #[error(transparent)]
    Routing(#[from] RoutingError),
    #[error(transparent)]
    Supervisor(#[from] SupervisorError),
    #[error("handoff validation failed: {0}")]
    Handoff(#[from] HandoffError),
    #[error("agent runtime database error: {0}")]
    Database(#[from] crate::db::Error),
    #[error("tool replan handoff is already claimed or terminal")]
    ToolReplanNotClaimed,
    #[error("tool replan handoff has expired")]
    ToolReplanExpired,
}

impl AgentRuntimeError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::RouteBlocked { .. } => "AGENT_ROUTE_BLOCKED",
            Self::RouteUnavailable { .. } => "AGENT_ROUTE_UNAVAILABLE",
            Self::OutputInvalid { .. } => "AGENT_OUTPUT_INVALID",
            Self::Asset { code, .. } => code,
            Self::BundleFrozen(_) => "AGENT_BUNDLE_FROZEN",
            Self::ReviewPlan { code, .. } => code,
            Self::Provider(AgentProviderError::Transport(_)) => "AGENT_PROVIDER_TRANSPORT",
            Self::Provider(AgentProviderError::Refused(_)) => "AGENT_PROVIDER_REFUSED",
            Self::Provider(AgentProviderError::InvalidResponse(_)) => "AGENT_BAD_RESPONSE",
            Self::Routing(_) => "AGENT_ROUTING_INVALID",
            Self::Supervisor(_) => "AGENT_SUPERVISION_INVALID",
            Self::Handoff(_) => "AGENT_HANDOFF_INVALID",
            Self::Database(_) => "AGENT_RUNTIME_DATABASE",
            Self::ToolReplanNotClaimed => "AGENT_TOOL_REPLAN_ALREADY_CLAIMED",
            Self::ToolReplanExpired => "AGENT_TOOL_REPLAN_EXPIRED",
        }
    }
}

/// Integration seam for SA-4's Skill Registry. The runtime passes already
/// selected domain skill revisions into `compose_bundle`; until the registry
/// is integrated this default resolver selects nothing. Domain skills are
/// advisory untrusted context and never grant tools, scope or authority.
pub trait DomainSkillResolver: Send + Sync {
    fn resolve_domain_skills(
        &self,
        _role: &str,
        _action: &str,
    ) -> Result<Vec<DomainSkillInput>, String> {
        Ok(Vec::new())
    }
}

#[derive(Debug, Default)]
pub struct NoDomainSkills;

impl DomainSkillResolver for NoDomainSkills {}

/// Exact effective route frozen into a role call. No fallback is hidden here:
/// an attempted fallback must be a separate recorded event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableAgentRoute {
    pub role: String,
    pub definition: AgentRoleDefinition,
    pub route: AgentRoleRoute,
    pub route_revision: u32,
    pub source: crate::agent_roles::AgentConfigSource,
    pub verified_at: String,
    pub verification_source: String,
    pub evidence_ref: String,
}

impl ExecutableAgentRoute {
    pub fn from_view(view: &AgentRoleConfigView, role: &str) -> Result<Self, AgentRuntimeError> {
        if view.role != role || view.definition.role != role {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: role.into(),
                message: "the role view names a different role".into(),
            });
        }
        if !view.executable || !view.blockers.is_empty() {
            let blocker = view.blockers.first();
            return Err(AgentRuntimeError::RouteBlocked {
                code: blocker
                    .map(|blocker| blocker.code.code().to_owned())
                    .unwrap_or_else(|| "ROLE_ROUTE_DISABLED".into()),
                message: blocker
                    .map(|blocker| blocker.message.clone())
                    .unwrap_or_else(|| "the route is not executable".into()),
            });
        }
        let route = &view.effective_route;
        if !route.enabled || route.provider.trim().is_empty() || route.model.trim().is_empty() {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: role.into(),
                message: "the effective route is disabled or incomplete".into(),
            });
        }
        if route.tool_pack != view.definition.default_tool_pack {
            return Err(AgentRuntimeError::RouteBlocked {
                code: "ROLE_DEFINITION_IMMUTABLE".into(),
                message: "the configured tool pack differs from the code-owned definition".into(),
            });
        }
        let Some(capabilities) = &view.capabilities else {
            return Err(AgentRuntimeError::RouteBlocked {
                code: "ROLE_CAPABILITY_UNVERIFIED".into(),
                message: "the route has no verified capability record".into(),
            });
        };
        if capabilities.verification_state == AgentCapabilityVerificationState::Failed {
            return Err(AgentRuntimeError::RouteBlocked {
                code: "ROLE_CAPABILITY_UNSUPPORTED".into(),
                message: "the applied capability probe failed".into(),
            });
        }
        if !capabilities.verification_complete()
            || (view.definition.requires_structured_output
                && !capabilities.verified_supports_structured_output)
            || (view.definition.requires_tool_calls && !capabilities.verified_supports_tool_calls)
        {
            return Err(AgentRuntimeError::RouteBlocked {
                code: "ROLE_CAPABILITY_UNVERIFIED".into(),
                message: "a required capability is declared but not verified".into(),
            });
        }
        Ok(Self {
            role: role.into(),
            definition: view.definition.clone(),
            route: route.clone(),
            route_revision: view.revision,
            source: view.source,
            verified_at: capabilities.verified_at.clone(),
            verification_source: capabilities.verification_source.clone(),
            evidence_ref: capabilities.evidence_ref.clone(),
        })
    }

    pub fn evidence(&self) -> RouteEvidence {
        RouteEvidence {
            role: self.role.clone(),
            route_revision: self.route_revision,
            provider: self.route.provider.clone(),
            model: self.route.model.clone(),
            thinking: self.route.thinking,
            tool_pack: self.route.tool_pack,
            source: self.source,
            max_output_tokens: self.route.max_output_tokens,
            verified_at: self.verified_at.clone(),
            verification_source: self.verification_source.clone(),
            evidence_ref: self.evidence_ref.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteEvidence {
    pub role: String,
    pub route_revision: u32,
    pub provider: String,
    pub model: String,
    pub thinking: AgentThinking,
    pub tool_pack: ToolPack,
    pub source: crate::agent_roles::AgentConfigSource,
    pub max_output_tokens: u32,
    pub verified_at: String,
    pub verification_source: String,
    pub evidence_ref: String,
}

/// Core-owned call identity. A role never supplies or changes these values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCallContext {
    pub session_id: String,
    pub principal_id: String,
    pub handoff_id: Option<String>,
    pub campaign_id: String,
    pub operation_id: String,
    pub project_id: String,
}

impl AgentCallContext {
    pub fn new(session: &AgentSession, handoff_id: Option<String>, project_id: &str) -> Self {
        Self {
            session_id: session.session_id.clone(),
            principal_id: session.principal_id.clone(),
            handoff_id,
            campaign_id: session.campaign_id.clone(),
            operation_id: session.operation_id.clone(),
            project_id: project_id.into(),
        }
    }
}

pub struct AgentRuntime {
    database: Database,
    domain_skills: Arc<dyn DomainSkillResolver>,
}

impl AgentRuntime {
    pub fn new(database: Database) -> Self {
        Self {
            database,
            domain_skills: Arc::new(NoDomainSkills),
        }
    }

    pub fn with_domain_skill_resolver(mut self, resolver: Arc<dyn DomainSkillResolver>) -> Self {
        self.domain_skills = resolver;
        self
    }

    pub fn database(&self) -> &Database {
        &self.database
    }

    /// Compose one deterministic code-owned bundle from the central output
    /// contract, freeze its metadata into the role session and fail closed on
    /// any schema/asset/frozen-bundle mismatch.
    pub(crate) async fn prepare_bundle(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        action: &str,
        mut options: BundleOptions,
        reviewer_mode: Option<ReviewMode>,
        reviewer_specialization: Option<ReviewerSpecialization>,
    ) -> Result<(PromptBundle, RoleExecutionMetadata), AgentRuntimeError> {
        let contract = output_contracts::contract(&route.role, action).ok_or_else(|| {
            AgentRuntimeError::Asset {
                code: "AGENT_ASSET_INVALID",
                detail: format!(
                    "no registered output contract for canonical action {}/{}",
                    route.role, action
                ),
            }
        })?;
        options.schema_id = contract.schema_id.to_owned();
        options.schema_json = contract
            .schema_text()
            .map_err(|error| AgentRuntimeError::Asset {
                code: "AGENT_ASSET_INVALID",
                detail: error.to_string(),
            })?;
        options.schema_sha256 = contract.schema_sha256.clone();
        options.domain_skills = self
            .domain_skills
            .resolve_domain_skills(&route.role, action)
            .map_err(|detail| AgentRuntimeError::Asset {
                code: "AGENT_ASSET_INVALID",
                detail,
            })?;
        let bundle = compose_bundle(&route.role, action, &options).map_err(|error| {
            AgentRuntimeError::Asset {
                code: error.code(),
                detail: error.to_string(),
            }
        })?;
        bundle
            .verify_frozen()
            .map_err(|error| AgentRuntimeError::Asset {
                code: error.code(),
                detail: error.to_string(),
            })?;
        if bundle.schema_id != contract.schema_id || bundle.schema_sha256 != contract.schema_sha256
        {
            return Err(AgentRuntimeError::OutputInvalid {
                schema: contract.schema_id.to_owned(),
                detail: "the composed bundle schema digest does not match the output contract"
                    .into(),
            });
        }
        let metadata = RoleExecutionMetadata::from_bundle(
            route,
            &bundle,
            reviewer_mode,
            reviewer_specialization,
        );
        self.database
            .freeze_agent_session_metadata(&context.session_id, &metadata)
            .await
            .map_err(|error| match error {
                crate::db::Error::Validation(message)
                    if message.starts_with("AGENT_BUNDLE_FROZEN") =>
                {
                    AgentRuntimeError::BundleFrozen(message)
                }
                other => AgentRuntimeError::Database(other),
            })?;
        Ok((bundle, metadata))
    }

    fn decode_role_output<T: DeserializeOwned>(
        &self,
        role: &str,
        action: &str,
        response: &AgentProviderResponse,
    ) -> Result<T, AgentRuntimeError> {
        output_contracts::decode_typed::<T>(role, action, response.content.as_bytes()).map_err(
            |error| {
                let schema = output_contracts::contract(role, action)
                    .map(|contract| contract.schema_id.to_owned())
                    .unwrap_or_else(|| action.replace('/', "."));
                AgentRuntimeError::OutputInvalid {
                    schema,
                    detail: error.to_string(),
                }
            },
        )
    }

    pub async fn run_triage<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
        deterministic_signals: TriageSignals,
        objective: &str,
    ) -> Result<TriageRun, AgentRuntimeError> {
        if route.role != "triage" {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "triage".into(),
                message: format!("the selected route is for {}", route.role),
            });
        }
        self.validate_context(route, context, None).await?;
        let context_json = serde_json::json!({
            "objective": objective,
            "deterministicSignals": deterministic_signals,
        })
        .to_string();
        let (bundle, metadata) = self
            .prepare_bundle(
                route,
                context,
                "assess",
                BundleOptions {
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
                &bundle,
                &metadata,
                route.route.max_output_tokens,
                None,
            )
            .await?;
        let model: AgenticTriageModel = match self.decode_role_output("triage", "assess", &response)
        {
            Ok(model) => model,
            Err(error) => {
                self.record_usage(
                    route,
                    context,
                    "assess",
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                return Err(error);
            }
        };
        let floor = triage(&deterministic_signals);
        let merged = merge_model_decision(floor.clone(), &model);
        if route_rank(merged.route) < route_rank(floor.route) || merged.assurance < floor.assurance
        {
            return Err(AgentRuntimeError::OutputInvalid {
                schema: "factory.triage_decision.v1".into(),
                detail: "the model lowered a deterministic floor".into(),
            });
        }
        self.record_usage(route, context, "assess", "COMPLETED", &response, &metadata)
            .await?;
        Ok(TriageRun {
            model,
            outcome: merged,
            route: route.evidence(),
        })
    }

    pub async fn run_planner<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
    ) -> Result<PlannerRun, AgentRuntimeError> {
        if route.role != "planner" {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "planner".into(),
                message: format!("the selected route is for {}", route.role),
            });
        }
        self.validate_context(route, context, None).await?;
        let handoff_id =
            context
                .handoff_id
                .as_deref()
                .ok_or_else(|| AgentRuntimeError::RouteUnavailable {
                    role: "planner".into(),
                    message: "planner execution requires the admitted handoff".into(),
                })?;
        let handoff = self.database.agent_handoff(handoff_id).await?;
        self.require_assigned_handoff(&handoff, context, "planner", HandoffTask::Plan)?;
        let allowed_paths = handoff.envelope.constraints.allowed_paths.clone();
        let forbidden_paths = handoff.envelope.constraints.forbidden_paths.clone();
        // Expose the exact Core-owned deterministic review floor in the
        // planner context. The Planner must cover it; without the concrete
        // list and minimum mode the model has to guess the lane/policy floor.
        let floor_input = review_floor_input_from_handoff(&handoff);
        let review_floor = crate::planning::route::deterministic_review_floor(&floor_input);
        let review_floor_json = serde_json::json!({
            "requiredSpecializations": review_floor
                .required_specializations
                .iter()
                .map(|specialization| specialization.as_str())
                .collect::<Vec<_>>(),
            "minimumMode": review_floor.minimum_mode.as_str(),
        });
        let allowed_paths_json =
            serde_json::to_string(&allowed_paths).unwrap_or_else(|_| "[]".into());
        let context_json = serde_json::json!({
            "handoffId": handoff.envelope.handoff_id,
            "inputs": handoff.envelope.inputs,
            "constraints": handoff.envelope.constraints,
            "edges": handoff.envelope.evidence_refs,
            "reviewFloor": review_floor_json,
        })
        .to_string();
        let (bundle, metadata) = self
            .prepare_bundle(
                route,
                context,
                "work-graph",
                BundleOptions {
                    context_json,
                    ..BundleOptions::default()
                },
                None,
                None,
            )
            .await?;
        let contract_guard = format!(
            "Return exactly one corrected JSON object with top-level units, assumptions, risks and reviewPlan. Every work unit id must be a lowercase slug (lowercase letters, digits and hyphens only). Every WorkUnit must be an implementation unit that commits concrete changes within its declared paths; Core owns verification through frozen checks, the independent verifier and the Gate. Do not create verification-only or read-only units; fold test or check work into an implementation unit. Every work unit must keep at least one safe path copied from allowedPaths. Keep dependsOn acyclic and limited to declared unit ids, with at most one accepted parent candidate dependency per unit. Include reviewPlan.requestedMode and every specialization listed in reviewFloor.requiredSpecializations, each with a bounded rationale and non-empty evidenceRefs; requestedMode must be at least reviewFloor.minimumMode. Exact reviewFloor: {review_floor_json}. allowedPaths: {allowed_paths_json}."
        );
        // Bounded validation repair: a schema/domain-invalid model response
        // receives an exact Core error instruction as a fresh prompt digest
        // (and therefore its own paid-call reservation); a valid response is
        // never re-run. At most two bounded validation-repair attempts follow
        // the first response.
        const MAX_PLANNER_VALIDATION_REPAIR_ATTEMPTS: usize = 2;
        let max_attempts = 1 + MAX_PLANNER_VALIDATION_REPAIR_ATTEMPTS;
        let mut repair_instruction: Option<String> = None;
        let mut attempt = 0usize;
        loop {
            attempt += 1;
            let response = self
                .call_provider(
                    route,
                    context,
                    provider,
                    &bundle,
                    &metadata,
                    route.route.max_output_tokens,
                    repair_instruction.as_deref(),
                )
                .await?;
            let retryable = attempt < max_attempts;
            let output: crate::agentic::PlannerWorkGraphModel = match output_contracts::decode_typed::<
                crate::agentic::PlannerWorkGraphModel,
            >(
                "planner",
                "work-graph",
                response.content.as_bytes(),
            ) {
                Ok(output) => output,
                Err(error) => {
                    self.record_usage(
                        route,
                        context,
                        "plan",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    let detail = error.to_string();
                    if retryable {
                        repair_instruction = Some(format!(
                            "The previous response was not a valid factory.work_graph.v1 JSON object: {detail}. {contract_guard}"
                        ));
                        continue;
                    }
                    if detail.contains("reviewPlan") {
                        return Err(AgentRuntimeError::ReviewPlan {
                            code: "REVIEW_PLAN_INCOMPLETE",
                            detail,
                        });
                    }
                    return Err(AgentRuntimeError::OutputInvalid {
                        schema: "factory.work_graph.v1".into(),
                        detail,
                    });
                }
            };
            let review_plan = output.review_plan.clone();
            if let Err(error) =
                crate::planning::route::validate_planner_review_plan(&review_plan, &floor_input)
            {
                self.record_usage(
                    route,
                    context,
                    "plan",
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                let code = error.code();
                let detail = error.to_string();
                if retryable {
                    repair_instruction = Some(format!(
                        "The previous response failed reviewPlan validation ({code}): {detail}. {contract_guard}"
                    ));
                    continue;
                }
                return Err(AgentRuntimeError::ReviewPlan { code, detail });
            }
            let model = output.graph();
            let mut graph = match validate_work_graph(&model, &allowed_paths) {
                Ok(graph) => graph,
                Err(detail) => {
                    self.record_usage(
                        route,
                        context,
                        "plan",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    if retryable {
                        repair_instruction = Some(format!(
                            "The previous response failed Core work-graph validation: {detail}. {contract_guard}"
                        ));
                        continue;
                    }
                    return Err(AgentRuntimeError::OutputInvalid {
                        schema: "factory.work_graph.v1".into(),
                        detail,
                    });
                }
            };
            let mut forbidden_detail = None;
            for unit in &graph.units {
                for path in &unit.paths {
                    if forbidden_paths.iter().any(|forbidden| {
                        path == forbidden
                            || path.starts_with(&format!("{forbidden}/"))
                            || forbidden.starts_with(&format!("{path}/"))
                    }) {
                        forbidden_detail = Some(format!(
                            "work unit {} path is forbidden by the frozen scope",
                            unit.id
                        ));
                    }
                }
            }
            if let Some(detail) = forbidden_detail {
                self.record_usage(
                    route,
                    context,
                    "plan",
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                if retryable {
                    repair_instruction = Some(format!(
                        "The previous response failed frozen path scope validation: {detail}. {contract_guard}"
                    ));
                    continue;
                }
                return Err(AgentRuntimeError::OutputInvalid {
                    schema: "factory.work_graph.v1".into(),
                    detail,
                });
            }
            self.record_usage(route, context, "plan", "COMPLETED", &response, &metadata)
                .await?;
            graph.review_plan = Some(review_plan.clone());
            return Ok(PlannerRun {
                model: output,
                graph,
                review_plan,
                route: route.evidence(),
            });
        }
    }

    pub async fn run_spec<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
        revision: u32,
    ) -> Result<SpecRun, AgentRuntimeError> {
        if route.role != "spec_manager" {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "spec_manager".into(),
                message: format!("the selected route is for {}", route.role),
            });
        }
        self.validate_context(route, context, None).await?;
        let handoff_id =
            context
                .handoff_id
                .as_deref()
                .ok_or_else(|| AgentRuntimeError::RouteUnavailable {
                    role: "spec_manager".into(),
                    message: "spec execution requires the admitted handoff".into(),
                })?;
        let handoff = self.database.agent_handoff(handoff_id).await?;
        self.require_assigned_handoff(&handoff, context, "spec_manager", HandoffTask::Specify)?;
        if handoff.envelope.constraints.work_graph_revision != Some(revision) {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "spec_manager".into(),
                message: "spec revision does not match the frozen WorkGraph revision".into(),
            });
        }
        let graph = self
            .database
            .agent_frozen_work_graph(&context.campaign_id, revision)
            .await?;
        let context_json = serde_json::json!({
            "workGraphRevision": revision,
            "workGraph": graph,
            "handoffInputs": handoff.envelope.inputs,
            "constraints": handoff.envelope.constraints,
        })
        .to_string();
        let (bundle, metadata) = self
            .prepare_bundle(
                route,
                context,
                "specify",
                BundleOptions {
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
                &bundle,
                &metadata,
                route.route.max_output_tokens,
                None,
            )
            .await?;
        let model: SpecDraftModel =
            match self.decode_role_output("spec_manager", "specify", &response) {
                Ok(model) => model,
                Err(error) => {
                    self.record_usage(
                        route,
                        context,
                        "specify",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    return Err(error);
                }
            };
        let graph_units = graph
            .units
            .iter()
            .map(|unit| unit.id.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        for requirement in &model.requirements {
            if requirement.work_unit_id.trim().is_empty()
                || !graph_units.contains(requirement.work_unit_id.as_str())
            {
                self.record_usage(
                    route,
                    context,
                    "specify",
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                return Err(AgentRuntimeError::OutputInvalid {
                    schema: "factory.spec_draft.v1".into(),
                    detail: "a requirement does not name a validated WorkGraph unit".into(),
                });
            }
        }
        let spec = match compile_spec(&model, revision) {
            Ok(spec) => spec,
            Err(detail) => {
                self.record_usage(
                    route,
                    context,
                    "specify",
                    "OUTPUT_INVALID",
                    &response,
                    &metadata,
                )
                .await?;
                return Err(AgentRuntimeError::OutputInvalid {
                    schema: "factory.spec_draft.v1".into(),
                    detail,
                });
            }
        };
        self.record_usage(route, context, "specify", "COMPLETED", &response, &metadata)
            .await?;
        Ok(SpecRun {
            model,
            spec,
            route: route.evidence(),
        })
    }

    /// Deterministic routing performs no model call. An ambiguous state calls
    /// the Lead route once and validates the returned decision. The Lead never
    /// receives a work-graph, spec, change or review prompt.
    pub async fn run_lead<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
        snapshot: &RoutingSnapshot,
    ) -> Result<LeadRun, AgentRuntimeError> {
        if route.role != "lead" {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "lead".into(),
                message: format!("the selected route is for {}", route.role),
            });
        }
        self.validate_context(route, context, Some(snapshot))
            .await?;
        match plan_route(snapshot) {
            routing::RoutingPlan::Deterministic(decision) => {
                validate_routing_decision(snapshot, &decision)?;
                Ok(LeadRun {
                    decision,
                    model_called: false,
                    route: route.evidence(),
                })
            }
            routing::RoutingPlan::ModelRequired { reason } => {
                let context_json = serde_json::json!({
                    "ambiguityReason": reason,
                    "snapshot": snapshot_json(snapshot),
                })
                .to_string();
                let (bundle, metadata) = self
                    .prepare_bundle(
                        route,
                        context,
                        "route",
                        BundleOptions {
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
                        &bundle,
                        &metadata,
                        route.route.max_output_tokens,
                        None,
                    )
                    .await?;
                let output: LeadRouteOutput =
                    match self.decode_role_output("lead", "route", &response) {
                        Ok(output) => output,
                        Err(error) => {
                            self.record_usage(
                                route,
                                context,
                                "route",
                                "OUTPUT_INVALID",
                                &response,
                                &metadata,
                            )
                            .await?;
                            return Err(error);
                        }
                    };
                let decision = RoutingDecision {
                    schema: output.schema,
                    campaign_id: output.campaign_id,
                    operation_id: output.operation_id,
                    next_role: output.next_role,
                    task: HandoffTask::from(output.task),
                    reason: output.reason,
                    escalate_to_owner: output.escalate_to_owner,
                    confidence: output.confidence,
                };
                if let Err(error) = validate_routing_decision(snapshot, &decision) {
                    self.record_usage(
                        route,
                        context,
                        "route",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    return Err(error.into());
                }
                self.record_usage(route, context, "route", "COMPLETED", &response, &metadata)
                    .await?;
                Ok(LeadRun {
                    decision,
                    model_called: true,
                    route: route.evidence(),
                })
            }
        }
    }

    pub async fn run_operation_manager<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
        event: &SupervisorEvent,
        ledger: &mut SupervisorLedger,
    ) -> Result<SupervisorRun, AgentRuntimeError> {
        if route.role != "operation_manager" {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: "operation_manager".into(),
                message: format!("the selected route is for {}", route.role),
            });
        }
        self.validate_context(route, context, None).await?;
        let policy_view = self.database.agent_supervisor_policy_view().await?;
        let policy = &policy_view.effective_policy;
        if event.campaign_id != context.campaign_id
            || event.operation_id != context.operation_id
            || event.supervisor_session_id != context.session_id
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the operation_manager event belongs to another campaign/session".into(),
            });
        }
        let handoff_evidence = match context.handoff_id.as_deref() {
            Some(handoff_id) => {
                self.database
                    .agent_handoff(handoff_id)
                    .await?
                    .envelope
                    .evidence_refs
            }
            None => Vec::new(),
        };
        // The system bundle stays stable for the whole Operation Manager
        // session (frozen bundle metadata) while each supervision event's
        // identities, counters and evidence refs travel in the per-call user
        // instruction so a second event in the same session does not conflict
        // with the frozen bundle and the model can copy exact identities.
        let context_json = serde_json::json!({
            "policy": policy_view.effective_policy,
            "policyRevision": policy_view.revision,
        })
        .to_string();
        let (bundle, metadata) = self
            .prepare_bundle(
                route,
                context,
                "supervise",
                BundleOptions {
                    context_json,
                    ..BundleOptions::default()
                },
                None,
                None,
            )
            .await?;
        let event_instruction_context = serde_json::json!({
            "handoffId": context.handoff_id,
            "campaignId": context.campaign_id,
            "operationId": context.operation_id,
            "supervisorSessionId": context.session_id,
            "dedupeKey": event.dedupe_key,
            "handoffEvidenceRefs": handoff_evidence,
            "event": {
                "trigger": event.trigger.as_str(),
                "failedAttempts": event.failed_attempts,
                "repeatedRepairs": event.repeated_repairs,
                "reviewerBlocked": event.reviewer_blocked,
                "noProgressPercent": event.no_progress_percent,
                "riskEscalated": event.risk_escalated,
                "budgetWarningPercent": event.budget_warning_percent,
                "specAmbiguous": event.spec_ambiguous,
                "providerFailures": event.provider_failures,
                "cancelled": event.cancelled,
                "ownerMessage": event.owner_message,
            }
        })
        .to_string();
        const MAX_SUPERVISOR_VALIDATION_REPAIR_ATTEMPTS: usize = 2;
        let max_attempts = 1 + MAX_SUPERVISOR_VALIDATION_REPAIR_ATTEMPTS;
        let mut repair_instruction = format!(
            "Use this frozen Core supervision event context; copy the exact identities (campaignId, operationId, supervisorSessionId, trigger) and at least one exact evidence ref/sha256 from handoffEvidenceRefs into the finding: {event_instruction_context}"
        );
        let mut attempt = 0usize;
        loop {
            attempt += 1;
            let response = self
                .call_provider(
                    route,
                    context,
                    provider,
                    &bundle,
                    &metadata,
                    route.route.max_output_tokens,
                    Some(&repair_instruction),
                )
                .await?;
            let retryable = attempt < max_attempts;
            let output: SupervisorModelOutput = match self.decode_role_output(
                "operation_manager",
                "supervise",
                &response,
            ) {
                Ok(output) => output,
                Err(error) => {
                    self.record_usage(
                        route,
                        context,
                        "supervise",
                        "OUTPUT_INVALID",
                        &response,
                        &metadata,
                    )
                    .await?;
                    if retryable {
                        repair_instruction = format!(
                            "The previous response was not a valid factory.supervision_finding.v1 JSON object: {error}. Return exactly one corrected JSON object matching the contract. Frozen Core supervision event context: {event_instruction_context}"
                        );
                        continue;
                    }
                    return Err(error);
                }
            };
            if let Err(error) = admit_supervisor_output(policy, event, ledger, &output, Utc::now())
            {
                self.record_usage(
                    route,
                    context,
                    "supervise",
                    "OUTPUT_REJECTED",
                    &response,
                    &metadata,
                )
                .await?;
                if retryable {
                    repair_instruction = format!(
                        "The previous response failed Core supervision validation: {error}. The finding requires its exact schema, campaignId, operationId, supervisorSessionId and trigger identities, 1 to 8 evidenceRefs copied from handoffEvidenceRefs (each with a non-empty ref and 64-hex sha256), confidence 0..100, and a bounded summary/hypothesis. Return one corrected JSON object. Frozen Core supervision event context: {event_instruction_context}"
                    );
                    continue;
                }
                return Err(error.into());
            }
            ledger.findings = ledger.findings.saturating_add(1);
            ledger.dedupe.insert(event.dedupe_key.clone(), Utc::now());
            if output.proposal.is_some() {
                ledger.interventions = ledger.interventions.saturating_add(1);
                ledger.last_intervention_at = Some(Utc::now());
            }
            self.record_usage(
                route,
                context,
                "supervise",
                "COMPLETED",
                &response,
                &metadata,
            )
            .await?;
            return Ok(SupervisorRun {
                output,
                route: route.evidence(),
            });
        }
    }

    /// Admit a handoff through the durable ledger. Facts must be loaded from
    /// Core state by the caller; this method never invents a session, lease or
    /// frozen risk.
    pub async fn admit_handoff(
        &self,
        envelope: &crate::agent_handoff::HandoffEnvelope,
    ) -> Result<crate::agent_handoff::HandoffAdmission, AgentRuntimeError> {
        Ok(self
            .database
            .admit_agent_handoff(envelope, Utc::now(), "core")
            .await?)
    }

    pub async fn agent_handoff(
        &self,
        handoff_id: &str,
    ) -> Result<AgentHandoffRecord, AgentRuntimeError> {
        Ok(self.database.agent_handoff(handoff_id).await?)
    }

    pub async fn agent_session(&self, session_id: &str) -> Result<AgentSession, AgentRuntimeError> {
        Ok(self.database.agent_session(session_id).await?)
    }

    pub async fn agent_lease(&self, lease_id: &str) -> Result<AgentLease, AgentRuntimeError> {
        Ok(self.database.agent_lease(lease_id).await?)
    }

    fn require_assigned_handoff(
        &self,
        handoff: &crate::db::AgentHandoffRecord,
        context: &AgentCallContext,
        role: &str,
        task: HandoffTask,
    ) -> Result<(), AgentRuntimeError> {
        if handoff.envelope.to_role != role
            || handoff.envelope.task != task
            || handoff.envelope.campaign_id != context.campaign_id
            || handoff.envelope.operation_id != context.operation_id
            || handoff.envelope.to_session_id.as_deref() != Some(context.session_id.as_str())
            || !matches!(
                handoff.state,
                HandoffState::Dispatched | HandoffState::Accepted | HandoffState::Running
            )
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: role.into(),
                message: "the handoff is not assigned to this role session".into(),
            });
        }
        if chrono::DateTime::parse_from_rfc3339(&handoff.envelope.expires_at)
            .map(|expires| expires <= Utc::now())
            .unwrap_or(true)
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: role.into(),
                message: "the handoff has expired".into(),
            });
        }
        Ok(())
    }

    async fn validate_context(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        snapshot: Option<&RoutingSnapshot>,
    ) -> Result<(), AgentRuntimeError> {
        let session = self.database.agent_session(&context.session_id).await?;
        if session.state != "ACTIVE"
            || session.role != route.role
            || session.principal_id != context.principal_id
            || session.campaign_id != context.campaign_id
            || session.operation_id != context.operation_id
            || session.role_definition_revision != ROLE_DEFINITION_REVISION
            || session.route_revision != route.route_revision
            || session.tool_pack != route.route.tool_pack.as_str()
            || session.provider != route.route.provider
            || session.model != route.route.model
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the call context does not match the active role session and route".into(),
            });
        }
        if let Some(snapshot) = snapshot
            && (snapshot.campaign_id != session.campaign_id
                || snapshot.operation_id != session.operation_id)
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the routing snapshot belongs to another campaign/operation".into(),
            });
        }
        Ok(())
    }

    async fn call_provider<P: AgentProvider>(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        provider: &P,
        bundle: &PromptBundle,
        metadata: &RoleExecutionMetadata,
        max_output_tokens: u32,
        repair_instruction: Option<&str>,
    ) -> Result<AgentProviderResponse, AgentRuntimeError> {
        if bundle.system_prompt.len() > MAX_PROVIDER_PROMPT_BYTES {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the assembled prompt bundle exceeds the context bound".into(),
            });
        }
        if max_output_tokens == 0 || max_output_tokens > route.route.max_output_tokens {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the requested output bound exceeds the effective route".into(),
            });
        }
        let mut user_prompt = format!(
            "Execute the frozen `{}` action for role `{}` using only the Core bundle. Return exactly one JSON object for `{}`.",
            bundle.action, bundle.role, bundle.schema_id
        );
        if let Some(repair) = repair_instruction.filter(|value| !value.trim().is_empty()) {
            user_prompt.push_str("\n\nCore validation repair instruction: ");
            user_prompt.push_str(repair);
        }
        if bundle.system_prompt.len().saturating_add(user_prompt.len()) > MAX_PROVIDER_PROMPT_BYTES
        {
            return Err(AgentRuntimeError::RouteUnavailable {
                role: route.role.clone(),
                message: "the assembled prompt bundle exceeds the context bound".into(),
            });
        }
        let request = AgentProviderRequest {
            role: route.role.clone(),
            session_id: context.session_id.clone(),
            principal_id: context.principal_id.clone(),
            handoff_id: context.handoff_id.clone(),
            campaign_id: context.campaign_id.clone(),
            operation_id: context.operation_id.clone(),
            project_id: context.project_id.clone(),
            provider: route.route.provider.clone(),
            model: route.route.model.clone(),
            base_url: route.route.base_url.clone(),
            thinking: route.route.thinking,
            action: bundle.action.clone(),
            system_prompt: bundle.system_prompt.clone(),
            user_prompt,
            expected_schema: bundle.schema_id.clone(),
            max_output_tokens,
            role_definition_revision: metadata.role_definition_revision,
            route_revision: metadata.route_revision,
            prompt_bundle_revision: metadata.prompt_bundle_revision.clone(),
            prompt_bundle_sha256: metadata.prompt_bundle_sha256.clone(),
            skill_revisions: metadata.skill_revisions.clone(),
            skill_hashes: metadata.skill_hashes.clone(),
            schema_sha256: metadata.schema_sha256.clone(),
            reviewer_mode: metadata.reviewer_mode_str(),
            reviewer_specialization: metadata.reviewer_specialization_str(),
            execution_metadata: metadata.model_call_metadata(),
        };
        provider.complete(request).await.map_err(Into::into)
    }

    async fn record_usage(
        &self,
        route: &ExecutableAgentRoute,
        context: &AgentCallContext,
        purpose: &str,
        outcome: &str,
        response: &AgentProviderResponse,
        metadata: &RoleExecutionMetadata,
    ) -> Result<(), AgentRuntimeError> {
        self.database
            .record_role_usage(NewRoleUsage {
                role: &route.role,
                session_id: Some(&context.session_id),
                handoff_id: context.handoff_id.as_deref(),
                campaign_id: &context.campaign_id,
                operation_id: &context.operation_id,
                route_revision: route.route_revision,
                provider: &response.provider,
                model: &response.model,
                purpose,
                input_tokens: response.input_tokens,
                output_tokens: response.output_tokens,
                cost_micros: response.cost_micros,
                latency_ms: response.latency_ms,
                usage_known: response.usage_known,
                outcome,
                metadata,
            })
            .await?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriageRun {
    pub model: AgenticTriageModel,
    pub outcome: TriageDecision,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannerRun {
    pub model: crate::agentic::PlannerWorkGraphModel,
    pub graph: ValidatedWorkGraph,
    pub review_plan: crate::planning::ReviewPlan,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecRun {
    pub model: SpecDraftModel,
    pub spec: FrozenSpec,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadRun {
    pub decision: RoutingDecision,
    pub model_called: bool,
    pub route: RouteEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorRun {
    pub output: SupervisorModelOutput,
    pub route: RouteEvidence,
}

/// Deterministic output validation used before a VALID role verdict is
/// recorded. The schema name selects the same decoder/domain validator the
/// role runner used; an unknown schema fails closed.
#[allow(clippy::too_many_arguments)]
pub fn validate_output_for_schema(
    schema: &str,
    output_json: &str,
    allowed_paths: &[String],
    forbidden_paths: &[String],
    spec_revision: u32,
    graph_units: Option<&std::collections::BTreeSet<String>>,
    routing_snapshot: Option<&RoutingSnapshot>,
    triage_signals: Option<&TriageSignals>,
    supervisor: Option<(&SupervisorEvent, &AgentSupervisorPolicy)>,
) -> Result<(), String> {
    match schema {
        "factory.review_receipt.v1" => {
            review_fleet::validate_receipt_shape(output_json).map_err(|error| error.to_string())?;
        }
        crate::agent_runtime::review_fleet::REVIEW_COMBINED_RECEIPT_SCHEMA => {
            output_contracts::decode_typed::<crate::output_contracts::CombinedReviewReceipt>(
                "reviewer",
                "combined-review",
                output_json.as_bytes(),
            )
            .map_err(|error| error.to_string())?;
        }
        "factory.triage_decision.v1" => {
            // The semantic triage model is advisory. Core merges its recommendation
            // with the deterministic floor (`merge_model_decision`) and promotes the
            // explicit lane floor (`promote_triage_floor`); a raw model recommendation
            // below that floor is still valid evidence and must be recorded so the
            // floor can be applied instead of failing an otherwise valid Campaign.
            let _model: AgenticTriageModel =
                output_contracts::decode_typed("triage", "assess", output_json.as_bytes())
                    .map_err(|error| error.to_string())?;
            if triage_signals.is_none() {
                return Err("triage verdict requires the deterministic signals".into());
            }
        }
        "factory.work_graph.v1" => {
            let output: crate::agentic::PlannerWorkGraphModel =
                output_contracts::decode_typed("planner", "work-graph", output_json.as_bytes())
                    .map_err(|error| error.to_string())?;
            let graph = validate_work_graph(&output.graph(), allowed_paths)?;
            for unit in &graph.units {
                for path in &unit.paths {
                    if forbidden_paths.iter().any(|forbidden| {
                        path == forbidden
                            || path.starts_with(&format!("{forbidden}/"))
                            || forbidden.starts_with(&format!("{path}/"))
                    }) {
                        return Err(format!(
                            "work unit {} path is forbidden by the handoff scope",
                            unit.id
                        ));
                    }
                }
            }
        }
        "factory.spec_draft.v1" => {
            let model: SpecDraftModel =
                output_contracts::decode_typed("spec_manager", "specify", output_json.as_bytes())
                    .map_err(|error| error.to_string())?;
            let Some(units) = graph_units else {
                return Err("spec verdict requires the frozen WorkGraph".into());
            };
            if model.requirements.iter().any(|requirement| {
                requirement.work_unit_id.trim().is_empty()
                    || !units.contains(&requirement.work_unit_id)
            }) {
                return Err("spec requirement must name a validated WorkGraph unit".into());
            }
            compile_spec(&model, spec_revision)?;
        }
        "factory.routing_decision.v1" => {
            let decision: RoutingDecision =
                serde_json::from_str(output_json).map_err(|error| error.to_string())?;
            if decision.schema != routing::ROUTING_SCHEMA {
                return Err("routing decision schema".into());
            }
            let Some(snapshot) = routing_snapshot else {
                return Err("routing verdict requires the Core state snapshot".into());
            };
            validate_routing_decision(snapshot, &decision).map_err(|error| error.to_string())?;
        }
        "factory.supervision_finding.v1" => {
            let value: serde_json::Value =
                serde_json::from_str(output_json).map_err(|error| error.to_string())?;
            let output: SupervisorModelOutput = if value.get("finding").is_some() {
                serde_json::from_value(value).map_err(|error| error.to_string())?
            } else {
                let finding: supervisor::SupervisionFinding =
                    serde_json::from_value(value).map_err(|error| error.to_string())?;
                SupervisorModelOutput {
                    finding,
                    proposal: None,
                }
            };
            let Some((event, policy)) = supervisor else {
                return Err("supervisor verdict requires the event and policy".into());
            };
            supervisor::validate_supervision_output(policy, event, &output, Utc::now())
                .map_err(|error| error.to_string())?;
        }
        "factory.evidence_pack.v1" => {
            discovery::validate_evidence_pack_for_verdict(
                output_json,
                allowed_paths,
                forbidden_paths,
            )?;
        }
        "factory.knowledge_pack.v1" => {
            discovery::validate_knowledge_pack_for_verdict(output_json)?;
        }
        other => return Err(format!("unsupported role output schema {other}")),
    }
    Ok(())
}

pub fn route_rank(route: ChangeRoute) -> u8 {
    match route {
        ChangeRoute::NoAgent => 0,
        ChangeRoute::Direct => 1,
        ChangeRoute::Delegated => 2,
        ChangeRoute::FormalSpec => 3,
        ChangeRoute::Repair => 4,
    }
}

fn snapshot_json(snapshot: &RoutingSnapshot) -> serde_json::Value {
    serde_json::json!({
        "campaignId": snapshot.campaign_id,
        "operationId": snapshot.operation_id,
        "stage": format!("{:?}", snapshot.stage),
        "requestKind": snapshot.request_kind,
        "route": snapshot.route,
        "assurance": snapshot.assurance,
        "triagePresent": snapshot.triage_present,
        "triageAmbiguous": snapshot.triage_ambiguous,
        "workGraphPresent": snapshot.work_graph_present,
        "specRequired": snapshot.spec_required,
        "specPresent": snapshot.spec_present,
        "implementationComplete": snapshot.implementation_complete,
        "reviewPending": snapshot.review_pending,
        "supervisionRequested": snapshot.supervision_requested,
        "hardStop": snapshot.hard_stop,
    })
}

fn review_floor_input_from_handoff(
    handoff: &crate::db::AgentHandoffRecord,
) -> crate::planning::route::ReviewFloorInput {
    use crate::execution_profile::ReviewPolicy;
    use crate::planning::PlanningLane;
    let inputs = &handoff.envelope.inputs;
    let lane = inputs
        .get("planningLane")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| match value {
            "DIRECT" => Some(PlanningLane::Direct),
            "DELEGATED" => Some(PlanningLane::Delegated),
            "FORMAL_SPEC" => Some(PlanningLane::FormalSpec),
            "REPAIR" => Some(PlanningLane::Repair),
            _ => None,
        })
        .or_else(|| {
            inputs
                .get("route")
                .and_then(serde_json::Value::as_str)
                .and_then(|value| match value {
                    "DIRECT" => Some(PlanningLane::Direct),
                    "DELEGATED" => Some(PlanningLane::Delegated),
                    "FORMAL_SPEC" => Some(PlanningLane::FormalSpec),
                    "REPAIR" => Some(PlanningLane::Repair),
                    _ => None,
                })
        })
        .unwrap_or(match handoff.envelope.constraints.assurance {
            crate::agentic::Assurance::Elevated | crate::agentic::Assurance::Critical => {
                PlanningLane::FormalSpec
            }
            _ => PlanningLane::Delegated,
        });
    let flags = |name: &str| {
        inputs
            .get(name)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    };
    let tags = |name: &str| {
        inputs
            .get(name)
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let project_policy = inputs
        .get("reviewPolicy")
        .cloned()
        .and_then(|value| serde_json::from_value::<ReviewPolicy>(value).ok())
        .unwrap_or_default();
    // The frozen envelope assurance is risk-derived. Core's merged Triage
    // outcome may raise assurance (and therefore the review floor); carry that
    // raised Core value in the handoff inputs, never let the model lower it.
    let input_assurance = inputs
        .get("assurance")
        .cloned()
        .and_then(|value| serde_json::from_value::<crate::agentic::Assurance>(value).ok())
        .unwrap_or(crate::agentic::Assurance::None);
    let assurance = handoff.envelope.constraints.assurance.max(input_assurance);
    let mut input = crate::planning::route::ReviewFloorInput::new(
        lane,
        assurance,
        handoff.envelope.constraints.risk,
    );
    input.public_contract = flags("publicContract");
    input.data_or_schema = flags("dataOrSchema");
    input.security_boundary = flags("securityBoundary");
    input.project_policy = project_policy;
    input.check_tags = tags("checkTags");
    input.quality_profile_tags = tags("qualityProfileTags");
    if let Some(profile) = inputs
        .get("qualityProfile")
        .and_then(serde_json::Value::as_str)
    {
        input.quality_profile_tags.push(profile.to_owned());
    }
    input
}

/// In-memory liveness guard. A streaming route is cancelled only when the
/// verified capability says `streaming=true` and no provider event arrived for
/// the configured window; a non-streaming call is never failed by elapsed time
/// while its transport is alive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivenessGuard {
    pub streaming_verified: bool,
    pub stream_guard: Duration,
    pub non_streaming_transport_alive: bool,
    pub last_progress: chrono::DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivenessOutcome {
    Alive,
    CancelProgressStalled,
    ReconcileTransportLost,
}

impl LivenessGuard {
    pub fn new(
        streaming_verified: bool,
        stream_guard: Duration,
        now: chrono::DateTime<Utc>,
    ) -> Self {
        Self {
            streaming_verified,
            stream_guard,
            non_streaming_transport_alive: true,
            last_progress: now,
        }
    }

    pub fn progress(&mut self, now: chrono::DateTime<Utc>) {
        self.last_progress = now;
    }

    pub fn transport_lost(&mut self) {
        self.non_streaming_transport_alive = false;
    }

    pub fn evaluate(&self, now: chrono::DateTime<Utc>) -> LivenessOutcome {
        if !self.non_streaming_transport_alive {
            return LivenessOutcome::ReconcileTransportLost;
        }
        if self.streaming_verified
            && now
                >= self.last_progress
                    + chrono::Duration::from_std(self.stream_guard)
                        .unwrap_or_else(|_| chrono::Duration::zero())
        {
            return LivenessOutcome::CancelProgressStalled;
        }
        LivenessOutcome::Alive
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolReplanOutcome {
    pub handoff_id: String,
    pub graph_units: usize,
    pub request_state: Option<crate::agent_tools::AgentToolRequestState>,
}

/// Claim and execute one Lead→Planner tool-replan handoff with the supplied
/// provider. Core calls this with the configured provider in production; the
/// deterministic tests call it with `FakeAgentProvider`. A failure transitions
/// the handoff to FAILED and the tool request to ESCALATED with
/// `REPLAN_RUNNER_FAILED`; a success records the Planner verdict, completes the
/// handoff and resolves the tool request.
pub async fn run_tool_replan<P: AgentProvider>(
    database: &Database,
    provider: &P,
    handoff_id: &str,
) -> Result<ToolReplanOutcome, AgentRuntimeError> {
    let handoff = database.agent_handoff(handoff_id).await?;
    if handoff.envelope.task != HandoffTask::Plan || handoff.envelope.to_role != "planner" {
        return Err(AgentRuntimeError::RouteUnavailable {
            role: "planner".into(),
            message: "the tool-replan handoff is not a Planner plan task".into(),
        });
    }
    if matches!(
        handoff.state,
        HandoffState::Completed
            | HandoffState::Failed
            | HandoffState::Rejected
            | HandoffState::Cancelled
            | HandoffState::Expired
    ) {
        return Err(AgentRuntimeError::ToolReplanNotClaimed);
    }
    if !matches!(
        handoff.state,
        HandoffState::Dispatched | HandoffState::Accepted | HandoffState::Running
    ) {
        return Err(AgentRuntimeError::ToolReplanNotClaimed);
    }
    if chrono::DateTime::parse_from_rfc3339(&handoff.envelope.expires_at)
        .map(|expires| expires <= Utc::now())
        .unwrap_or(true)
    {
        let _ = database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Expired,
                "core",
                "tool replan handoff expired before the Planner runner",
            )
            .await;
        let _ = database
            .fail_agent_tool_replan(handoff_id, "REPLAN_EXPIRED")
            .await;
        return Err(AgentRuntimeError::ToolReplanExpired);
    }
    let Some(session_id) = handoff.envelope.to_session_id.as_deref() else {
        return Err(AgentRuntimeError::RouteUnavailable {
            role: "planner".into(),
            message: "the tool-replan handoff has no Planner session".into(),
        });
    };
    let session = database.agent_session(session_id).await?;
    let session = if session.state == "IDLE" {
        database
            .transition_agent_session(&session.session_id, "ACTIVE")
            .await?
    } else {
        session
    };
    if session.role != "planner" || session.state != "ACTIVE" {
        return Err(AgentRuntimeError::RouteUnavailable {
            role: "planner".into(),
            message: "the tool-replan Planner session is not active".into(),
        });
    }
    let facts = database
        .agent_campaign_facts(&handoff.envelope.campaign_id)
        .await?;
    let view = database.agent_role_view("planner").await?;
    let Some(frozen_route_revision) = facts.route_revisions.get("planner") else {
        return Err(AgentRuntimeError::RouteUnavailable {
            role: "planner".into(),
            message: "the Campaign has no frozen Planner route revision".into(),
        });
    };
    if *frozen_route_revision != view.revision {
        return Err(AgentRuntimeError::RouteUnavailable {
            role: "planner".into(),
            message: "the Planner route revision changed after Campaign freeze".into(),
        });
    }
    let route = ExecutableAgentRoute::from_view(&view, "planner")?;
    let context = AgentCallContext::new(&session, Some(handoff_id.to_string()), &facts.project_id);
    if !database.claim_agent_tool_replan_handoff(handoff_id).await? {
        return Err(AgentRuntimeError::ToolReplanNotClaimed);
    }
    database
        .transition_agent_handoff(
            handoff_id,
            HandoffState::Running,
            "core",
            "the Planner runner is generating the replan",
        )
        .await?;
    let run = async {
        let run = AgentRuntime::new(database.clone())
            .run_planner(&route, &context, provider)
            .await?;
        let output =
            serde_json::to_string(&run.model).map_err(|_| AgentRuntimeError::OutputInvalid {
                schema: "factory.work_graph.v1".into(),
                detail: "planner output encoding".into(),
            })?;
        database
            .record_role_verdict(
                handoff_id,
                "planner",
                &session.session_id,
                &handoff.envelope.expected_schema,
                &output,
                "VALID",
                "tool replan output passed deterministic WorkGraph validation",
            )
            .await?;
        let (_, request) = database
            .complete_agent_tool_replan(handoff_id, "core", "tool replan completed")
            .await?;
        Ok::<_, AgentRuntimeError>((run, request))
    }
    .await;
    match run {
        Ok((run, request)) => {
            database
                .record_agent_runtime_event(
                    &handoff.envelope.campaign_id,
                    &handoff.envelope.operation_id,
                    "TOOL_REPLAN_COMPLETED",
                    serde_json::json!({
                        "handoffId": handoff_id,
                        "plannerSessionId": session.session_id,
                        "workUnits": run.graph.units.len(),
                    }),
                    "core",
                )
                .await?;
            Ok(ToolReplanOutcome {
                handoff_id: handoff_id.into(),
                graph_units: run.graph.units.len(),
                request_state: request.map(|request| request.state),
            })
        }
        Err(error) => {
            let detail = error.to_string();
            let _ = database
                .transition_agent_handoff(
                    handoff_id,
                    HandoffState::Failed,
                    "core",
                    &detail.chars().take(1_024).collect::<String>(),
                )
                .await;
            let _ = database
                .fail_agent_tool_replan(handoff_id, "REPLAN_RUNNER_FAILED")
                .await;
            let _ = database
                .record_agent_runtime_event(
                    &handoff.envelope.campaign_id,
                    &handoff.envelope.operation_id,
                    "TOOL_REPLAN_FAILED",
                    serde_json::json!({
                        "handoffId": handoff_id,
                        "plannerSessionId": session.session_id,
                        "detail": detail.chars().take(1_024).collect::<String>(),
                    }),
                    "core",
                )
                .await;
            Err(error)
        }
    }
}

/// Core-owned projection helper for the Lead handoff material. Kept here so a
/// caller cannot accidentally let a model fill a Core echo.
// The explicit material list is the contract boundary: every value is a Core
// echo and none may be omitted. Grouping them would hide a required field.
#[allow(clippy::too_many_arguments)]
pub fn lead_handoff_context(
    handoff_id: &str,
    correlation_id: &str,
    idempotency_key: &str,
    session: &AgentSession,
    risk: RiskClass,
    assurance: Assurance,
    tool_pack_revision: &str,
    allowed_paths: Vec<String>,
    forbidden_paths: Vec<String>,
    max_output_bytes: u32,
    inputs: serde_json::Value,
    evidence_refs: Vec<crate::agent_handoff::EvidenceRef>,
    spec_revision: Option<u32>,
    work_graph_revision: Option<u32>,
    reviewer_role: Option<String>,
    ttl: Duration,
) -> LeadHandoffContext {
    let created_at = Utc::now();
    let expires_at = created_at
        + chrono::Duration::from_std(ttl).unwrap_or_else(|_| chrono::Duration::minutes(15));
    LeadHandoffContext {
        handoff_id: handoff_id.into(),
        campaign_id: session.campaign_id.clone(),
        operation_id: session.operation_id.clone(),
        correlation_id: correlation_id.into(),
        idempotency_key: idempotency_key.into(),
        from_session_id: session.session_id.clone(),
        from_principal_id: session.principal_id.clone(),
        to_session_id: None,
        risk,
        assurance,
        tool_pack_revision: tool_pack_revision.into(),
        allowed_paths,
        forbidden_paths,
        max_output_bytes,
        inputs,
        evidence_refs,
        context_manifest: crate::agent_handoff::ContextManifest {
            artifact_refs: Vec::new(),
            compaction_count: 0,
            summary_sha256: None,
        },
        spec_revision,
        work_graph_revision,
        reviewer_role,
        created_at,
        expires_at,
    }
}

/// Re-export useful routing types for callers without a second path guess.
pub use campaign::{
    AgentCampaignError, CampaignPreparation, CampaignPreparationConfig, freeze_campaign_from_core,
    prepare_campaign_roles,
};
pub use routing::{RoutingPlan, routing_handoff};
pub use supervisor::{
    InterventionDecision, InterventionProposal, SupervisionDecision, SupervisionDisposition,
    SupervisionFinding, SupervisorDecisionActor,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::{HandoffState, HandoffTask};
    use crate::agent_roles::{
        AgentCapabilityVerificationState, AgentConcurrencyLimitSource, AgentConfigSource,
        AgentFallbackPolicy, AgentModelCapabilities, AgentRoleBlocker, AgentRoleClass,
        AgentRoleFieldSources, AgentSupervisorTriggers, AgentValueSource,
        SupervisorInterventionMode,
    };
    use crate::agentic::Assurance;
    use crate::agentic::{PlannedWorkUnit, SpecRequirementDraft, StackProfile, WorkGraphModel};
    use crate::db::NewAgentSession;
    use crate::lead::RiskClass;
    use crate::model_output::decode_agentic_triage;
    use provider::FakeAgentProvider;
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", uuid::Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_fixture().await.unwrap();
        (path, db)
    }

    fn role_definition(role: &str) -> AgentRoleDefinition {
        let (class, pack, structured, tools, read_only, writes, reviewer, supervisor) = match role {
            "lead" => (
                AgentRoleClass::Coordination,
                ToolPack::None,
                true,
                false,
                true,
                false,
                false,
                false,
            ),
            "triage" => (
                AgentRoleClass::Assessment,
                ToolPack::Intake,
                true,
                true,
                true,
                false,
                false,
                false,
            ),
            "planner" => (
                AgentRoleClass::Planning,
                ToolPack::Planning,
                true,
                true,
                true,
                false,
                false,
                false,
            ),
            "spec_manager" => (
                AgentRoleClass::Specification,
                ToolPack::Spec,
                true,
                true,
                true,
                false,
                false,
                false,
            ),
            "operation_manager" => (
                AgentRoleClass::Supervision,
                ToolPack::Supervision,
                true,
                true,
                true,
                false,
                false,
                true,
            ),
            "implementer" => (
                AgentRoleClass::Implementation,
                ToolPack::Implementation,
                true,
                true,
                false,
                true,
                false,
                false,
            ),
            _ => panic!("unknown test role {role}"),
        };
        AgentRoleDefinition {
            role: role.into(),
            display_name: role.into(),
            role_class: class,
            requires_structured_output: structured,
            requires_tool_calls: tools,
            writes_artifacts: writes,
            read_only,
            is_reviewer: reviewer,
            is_supervisor: supervisor,
            allowed_tool_packs: vec![pack],
            default_tool_pack: pack,
            sort_order: 1,
        }
    }

    fn capabilities(provider: &str, model: &str) -> AgentModelCapabilities {
        AgentModelCapabilities {
            provider: provider.into(),
            model: model.into(),
            declared_supports_structured_output: true,
            declared_supports_tool_calls: true,
            declared_max_context_tokens: 128_000,
            declared_max_output_tokens: 32_768,
            declaration_source: "TESTED_ROUTE_REGISTRY".into(),
            verified_supports_structured_output: true,
            verified_supports_tool_calls: true,
            verified_at: "2026-11-25T00:00:00Z".into(),
            verification_source: "CORE_CAPABILITY_PROBE".into(),
            evidence_ref: "capability-probe:test".into(),
            verification_state: AgentCapabilityVerificationState::Verified,
            last_probe_id: Some("test".into()),
            last_probe_at: Some("2026-11-25T00:00:00Z".into()),
            updated_at: "2026-11-25T00:00:00Z".into(),
        }
    }

    fn role_view(role: &str, provider: &str, model: &str) -> AgentRoleConfigView {
        let definition = role_definition(role);
        let route = AgentRoleRoute {
            enabled: true,
            provider: provider.into(),
            model: model.into(),
            base_url: String::new(),
            thinking: AgentThinking::Medium,
            max_input_tokens: 90_000,
            max_output_tokens: 16_384,
            timeout_seconds: 300,
            max_retries: 0,
            tool_pack: definition.default_tool_pack,
            max_concurrency: 1,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        };
        AgentRoleConfigView {
            role: role.into(),
            definition,
            configured_route: route.clone(),
            effective_route: route.clone(),
            default_route: route,
            source: AgentConfigSource::Explicit,
            is_default: false,
            revision: 1,
            current_updated_at: "2026-11-25T00:00:00Z".into(),
            default_revision: 1,
            default_updated_at: "2026-11-25T00:00:00Z".into(),
            capabilities: Some(capabilities(provider, model)),
            field_sources: AgentRoleFieldSources::uniform(AgentValueSource::Explicit),
            executable: true,
            blockers: Vec::new(),
            effective_max_concurrency: 1,
            concurrency_limit_source: AgentConcurrencyLimitSource::Role,
            reviewer_specialization_overrides: Vec::new(),
        }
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
            tool_pack: role_definition(role).default_tool_pack.as_str(),
            provider,
            model,
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    async fn admit_planner_handoff(db: &Database, planner: &AgentSession) -> String {
        let lead = session(db, "lead", "fake-lead", "lead-model").await;
        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        let decision = RoutingDecision::route(
            &snapshot,
            "planner",
            HandoffTask::Plan,
            "needs a validated graph",
            100,
        );
        let context = lead_handoff_context(
            &format!("handoff-{}", uuid::Uuid::new_v4()),
            "correlation-planner",
            &format!("key-{}", uuid::Uuid::new_v4()),
            &lead,
            RiskClass::R1,
            Assurance::Standard,
            &crate::agent_roles::tool_pack_revision(
                "planner",
                crate::agent_roles::ToolPack::Planning,
                1,
            ),
            vec!["native/src".into()],
            vec!["native/secret".into()],
            65_536,
            serde_json::json!({"objective": "bounded change"}),
            Vec::new(),
            Some(1),
            None,
            None,
            Duration::from_secs(900),
        );
        let mut envelope = routing_handoff(&decision, &context).unwrap().unwrap();
        envelope.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched",
        )
        .await
        .unwrap();
        envelope.handoff_id
    }

    async fn admit_spec_handoff(db: &Database, spec: &AgentSession) -> String {
        let lead = session(db, "lead", "fake-lead", "lead-model").await;
        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        snapshot.spec_required = true;
        let decision = RoutingDecision::route(
            &snapshot,
            "spec_manager",
            HandoffTask::Specify,
            "needs a specification",
            100,
        );
        let context = lead_handoff_context(
            &format!("handoff-{}", uuid::Uuid::new_v4()),
            "correlation-spec",
            &format!("key-{}", uuid::Uuid::new_v4()),
            &lead,
            RiskClass::R1,
            Assurance::Standard,
            &crate::agent_roles::tool_pack_revision(
                "spec_manager",
                crate::agent_roles::ToolPack::Spec,
                1,
            ),
            vec!["native/src".into()],
            vec!["native/secret".into()],
            65_536,
            serde_json::json!({"objective": "bounded change"}),
            Vec::new(),
            Some(1),
            Some(1),
            None,
            Duration::from_secs(900),
        );
        let mut envelope = routing_handoff(&decision, &context).unwrap().unwrap();
        envelope.to_session_id = Some(spec.session_id.clone());
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched",
        )
        .await
        .unwrap();
        envelope.handoff_id
    }

    fn call_context(session: &AgentSession) -> AgentCallContext {
        AgentCallContext::new(session, None, "project-1")
    }

    fn triage_signals() -> TriageSignals {
        TriageSignals {
            objective: "change one bounded module".into(),
            files: vec!["native/src/agent_runtime/mod.rs".into()],
            domains: Vec::new(),
            risk: "medium".into(),
            expected_work_units: Some(1),
            ambiguous: false,
            architecture_uncertainty: false,
            cross_module: false,
            public_contract: true,
            data_or_schema: false,
            security_boundary: false,
            explicit_informational: false,
            explicit_audit: false,
            explicit_repair: false,
        }
    }

    fn triage_json() -> String {
        serde_json::to_string(&AgenticTriageModel {
            request_kind: crate::agentic::RequestKind::Change,
            route: ChangeRoute::FormalSpec,
            assurance: Assurance::Elevated,
            stack: StackProfile {
                languages: vec!["rust".into()],
                ..StackProfile::default()
            },
            files: vec!["native/src/agent_runtime/mod.rs".into()],
            domains: Vec::new(),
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
        .unwrap()
    }

    fn work_graph_json(cycle: bool) -> String {
        let units = if cycle {
            vec![
                PlannedWorkUnit {
                    id: "unit-a".into(),
                    title: "a".into(),
                    objective: "a".into(),
                    depends_on: vec!["unit-b".into()],
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["a passes".into()],
                },
                PlannedWorkUnit {
                    id: "unit-b".into(),
                    title: "b".into(),
                    objective: "b".into(),
                    depends_on: vec!["unit-a".into()],
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["b passes".into()],
                },
            ]
        } else {
            vec![PlannedWorkUnit {
                id: "unit-1".into(),
                title: "bounded change".into(),
                objective: "apply the bounded change".into(),
                depends_on: Vec::new(),
                paths: vec!["native/src/agent_runtime/mod.rs".into()],
                acceptance: vec!["the frozen checks pass".into()],
            }]
        };
        let mut value = serde_json::to_value(WorkGraphModel {
            units,
            assumptions: Vec::new(),
            risks: Vec::new(),
        })
        .unwrap();
        value["reviewPlan"] = review_plan_json();
        serde_json::to_string(&value).unwrap()
    }

    fn review_plan_json() -> serde_json::Value {
        let specializations = [
            ("functional", "functional behavior"),
            ("architecture", "architecture boundaries"),
            ("code_quality", "maintainability"),
            ("security", "security boundary"),
            ("testing", "test coverage"),
            ("operability", "runtime operability"),
        ];
        serde_json::json!({
            "requiredSpecializations": specializations
                .into_iter()
                .map(|(specialization, rationale)| serde_json::json!({
                    "specialization": specialization,
                    "rationale": format!("review {rationale}"),
                    "evidenceRefs": ["frozen:spec:1"],
                }))
                .collect::<Vec<_>>(),
            "requestedMode": "INDEPENDENT",
        })
    }

    fn spec_json(work_unit_id: &str) -> String {
        serde_json::to_string(&SpecDraftModel {
            summary: "bounded change".into(),
            requirements: vec![SpecRequirementDraft {
                statement: "the module MUST expose the operation".into(),
                work_unit_id: work_unit_id.into(),
                acceptance: vec!["the operation succeeds".into()],
                negative: vec!["an invalid input is rejected".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
        })
        .unwrap()
    }

    fn supervisor_json(supervisor_session_id: &str) -> String {
        let evidence = vec![supervisor::SupervisionEvidence {
            r#ref: "handoff-1".into(),
            sha256: "a".repeat(64),
        }];
        serde_json::to_string(&SupervisorModelOutput {
            finding: supervisor::SupervisionFinding {
                schema: supervisor::SUPERVISION_FINDING_SCHEMA.into(),
                finding_id: "finding-1".into(),
                campaign_id: "campaign-1".into(),
                operation_id: "operation-1".into(),
                supervisor_session_id: supervisor_session_id.into(),
                trigger: supervisor::SupervisionTrigger::RepeatedRepair,
                category: supervisor::SupervisionCategory::Loop,
                severity: supervisor::SupervisionSeverity::Warning,
                summary: "the same repair repeated".into(),
                evidence_refs: evidence.clone(),
                observed_metrics: serde_json::json!({"repeatedRepairs": 2}),
                hypothesis: "wrong direction".into(),
                confidence: 80,
                proposed_intervention_id: Some("proposal-1".into()),
                created_at: Utc::now().to_rfc3339(),
            },
            proposal: Some(supervisor::InterventionProposal {
                schema: supervisor::INTERVENTION_PROPOSAL_SCHEMA.into(),
                proposal_id: "proposal-1".into(),
                finding_id: "finding-1".into(),
                decision: InterventionDecision::Replan,
                target_role: "planner".into(),
                reason: "replan the direction".into(),
                expected_effect: "a new validated WorkGraph".into(),
                risk: RiskClass::R1,
                requires_owner: false,
                evidence_refs: evidence,
                expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
                idempotency_key: "proposal-key-1".into(),
                created_at: Utc::now().to_rfc3339(),
            }),
        })
        .unwrap()
    }

    struct SequenceAgentProvider {
        responses: std::sync::Mutex<std::collections::VecDeque<String>>,
        calls: std::sync::Mutex<Vec<provider::AgentProviderRequest>>,
    }

    impl SequenceAgentProvider {
        fn new(responses: Vec<String>) -> Self {
            Self {
                responses: std::sync::Mutex::new(responses.into()),
                calls: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<provider::AgentProviderRequest> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl provider::AgentProvider for SequenceAgentProvider {
        async fn complete(
            &self,
            request: provider::AgentProviderRequest,
        ) -> Result<provider::AgentProviderResponse, provider::AgentProviderError> {
            self.calls.lock().unwrap().push(request.clone());
            let content = self.responses.lock().unwrap().pop_front().ok_or_else(|| {
                provider::AgentProviderError::Refused("sequence exhausted".into())
            })?;
            Ok(provider::AgentProviderResponse {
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
    async fn planner_repairs_an_invalid_work_graph_slug_with_a_bounded_second_call() {
        let (path, db) = temp_db("factory-agent-runtime-planner-repair").await;
        let runtime = AgentRuntime::new(db.clone());
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;
        let invalid = work_graph_json(false).replace("unit-1", "WU-1");
        let provider = SequenceAgentProvider::new(vec![invalid, work_graph_json(false)]);
        let route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let run = runtime
            .run_planner(
                &route,
                &AgentCallContext::new(&planner_session, Some(planner_handoff), "project-1"),
                &provider,
            )
            .await
            .expect("the bounded repair attempt returns a valid graph");
        assert_eq!(run.graph.units[0].id, "unit-1");
        let calls = provider.calls();
        assert_eq!(calls.len(), 2, "one invalid response plus one repair call");
        assert!(
            !calls[0]
                .user_prompt
                .contains("Core validation repair instruction")
        );
        assert!(
            calls[1]
                .user_prompt
                .contains("Core validation repair instruction")
        );
        assert!(calls[1].user_prompt.contains("lowercase slug"));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn planner_repairs_a_verification_only_work_unit_with_a_bounded_second_call() {
        let (path, db) = temp_db("factory-agent-runtime-planner-verification-only").await;
        let runtime = AgentRuntime::new(db.clone());
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;
        let mut verify_only: serde_json::Value =
            serde_json::from_str(&work_graph_json(false)).unwrap();
        verify_only["units"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "id": "verify-pricing-rs",
                "title": "Verify pricing tests",
                "objective": "Run cargo test to verify the pricing discount fix",
                "dependsOn": ["unit-1"],
                "paths": ["native/src/tests.rs"],
                "acceptance": ["cargo test passes"]
            }));
        let provider = SequenceAgentProvider::new(vec![
            serde_json::to_string(&verify_only).unwrap(),
            work_graph_json(false),
        ]);
        let route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let run = runtime
            .run_planner(
                &route,
                &AgentCallContext::new(&planner_session, Some(planner_handoff), "project-1"),
                &provider,
            )
            .await
            .expect("the bounded repair attempt removes the verification-only unit");
        assert_eq!(run.graph.units.len(), 1);
        assert_eq!(run.graph.units[0].id, "unit-1");
        let calls = provider.calls();
        assert_eq!(calls.len(), 2, "one invalid response plus one repair call");
        assert!(
            calls[1].user_prompt.contains("verification-only")
                && calls[1]
                    .user_prompt
                    .contains("Core validation repair instruction"),
            "the planner repair must carry the deterministic verification-only rejection"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn planner_repair_prompt_includes_exact_review_floor_and_required_unit_paths() {
        let (path, db) = temp_db("factory-agent-runtime-planner-repair-floor").await;
        let runtime = AgentRuntime::new(db.clone());
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;

        let mut missing_mode: serde_json::Value =
            serde_json::from_str(&work_graph_json(false)).unwrap();
        missing_mode["reviewPlan"]
            .as_object_mut()
            .unwrap()
            .remove("requestedMode");
        let mut empty_paths: serde_json::Value =
            serde_json::from_str(&work_graph_json(false)).unwrap();
        empty_paths["units"][0]["paths"] = serde_json::json!([]);
        let provider = SequenceAgentProvider::new(vec![
            serde_json::to_string(&missing_mode).unwrap(),
            serde_json::to_string(&empty_paths).unwrap(),
            work_graph_json(false),
        ]);
        let route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let run = runtime
            .run_planner(
                &route,
                &AgentCallContext::new(&planner_session, Some(planner_handoff), "project-1"),
                &provider,
            )
            .await
            .expect("both bounded validation repairs lead to a valid graph");
        assert_eq!(run.graph.units[0].id, "unit-1");
        let calls = provider.calls();
        assert_eq!(calls.len(), 3, "two repairs follow the first response");
        assert!(
            calls[1].user_prompt.contains("requestedMode")
                && calls[1].user_prompt.contains("reviewFloor")
                && calls[1].user_prompt.contains("architecture")
                && calls[1].user_prompt.contains("COMBINED"),
            "the first repair must state the missing field and exact Core review floor"
        );
        assert!(
            calls[2].user_prompt.contains("at least one safe path")
                && calls[2].user_prompt.contains("allowedPaths"),
            "the second repair must preserve the non-empty path invariant"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn planner_review_floor_uses_raised_triage_assurance_from_handoff_inputs() {
        let (path, db) = temp_db("factory-agent-runtime-planner-floor-assurance").await;
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;
        let mut record = db.agent_handoff(&planner_handoff).await.unwrap();
        record.envelope.constraints.assurance = Assurance::None;
        record.envelope.inputs = serde_json::json!({
            "objective": "bounded change",
            "route": "DELEGATED",
            "assurance": "ELEVATED",
        });
        let input = review_floor_input_from_handoff(&record);
        assert_eq!(input.assurance, Assurance::Elevated);
        let floor = crate::planning::route::deterministic_review_floor(&input);
        assert_eq!(
            floor.minimum_mode,
            crate::execution_profile::ReviewMode::Independent
        );
        assert!(
            floor
                .required_specializations
                .contains(&crate::agent_roles::ReviewerSpecialization::Operability)
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn each_role_uses_its_own_effective_route_and_records_usage() {
        let (path, db) = temp_db("factory-agent-runtime-roles").await;
        let runtime = AgentRuntime::new(db.clone());
        let triage_view = role_view("triage", "fake-triage", "triage-model");
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let spec_view = role_view("spec_manager", "fake-spec", "spec-model");
        let lead_view = role_view("lead", "fake-lead", "lead-model");
        let supervisor_view = role_view("operation_manager", "fake-supervisor", "supervisor-model");

        let triage_session = session(&db, "triage", "fake-triage", "triage-model").await;
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let spec_session = session(&db, "spec_manager", "fake-spec", "spec-model").await;
        let lead_session = session(&db, "lead", "fake-lead", "lead-model").await;
        let supervisor_session = session(
            &db,
            "operation_manager",
            "fake-supervisor",
            "supervisor-model",
        )
        .await;

        let provider = FakeAgentProvider::new()
            .respond("fake-triage", "triage-model", triage_json())
            .respond("fake-planner", "planner-model", work_graph_json(false))
            .respond("fake-spec", "spec-model", spec_json("unit-1"))
            .respond(
                "fake-lead",
                "lead-model",
                serde_json::to_string(&RoutingDecision::route(
                    &RoutingSnapshot::new("campaign-1", "operation-1"),
                    "triage",
                    HandoffTask::Triage,
                    "ambiguous classification",
                    50,
                ))
                .unwrap(),
            )
            .respond(
                "fake-supervisor",
                "supervisor-model",
                supervisor_json(&supervisor_session.session_id),
            );

        let triage_route = ExecutableAgentRoute::from_view(&triage_view, "triage").unwrap();
        let triage = runtime
            .run_triage(
                &triage_route,
                &call_context(&triage_session),
                &provider,
                triage_signals(),
                "change one bounded module",
            )
            .await
            .unwrap();
        assert_eq!(triage.route.model, "triage-model");
        assert_eq!(triage.outcome.route, ChangeRoute::FormalSpec);
        assert_eq!(triage.outcome.assurance, Assurance::Critical);
        assert_eq!(
            decode_agentic_triage(triage_json().as_bytes()).unwrap(),
            triage.model
        );

        let planner_route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;
        let planner = runtime
            .run_planner(
                &planner_route,
                &AgentCallContext::new(&planner_session, Some(planner_handoff), "project-1"),
                &provider,
            )
            .await
            .unwrap();
        assert_eq!(planner.route.model, "planner-model");
        assert_eq!(planner.graph.units[0].id, "unit-1");

        db.freeze_agent_work_graph("campaign-1", 1, &planner.graph, "owner")
            .await
            .unwrap();
        let spec_route = ExecutableAgentRoute::from_view(&spec_view, "spec_manager").unwrap();
        let spec_handoff = admit_spec_handoff(&db, &spec_session).await;
        let spec = runtime
            .run_spec(
                &spec_route,
                &AgentCallContext::new(&spec_session, Some(spec_handoff), "project-1"),
                &provider,
                1,
            )
            .await
            .unwrap();
        assert_eq!(spec.route.model, "spec-model");
        assert_eq!(spec.spec.requirements[0].work_unit_id, "unit-1");
        assert!(!spec.spec.requirements[0].assertions.is_empty());

        let lead_route = ExecutableAgentRoute::from_view(&lead_view, "lead").unwrap();
        let mut deterministic = RoutingSnapshot::new("campaign-1", "operation-1");
        deterministic.triage_present = true;
        deterministic.request_kind = Some(crate::agentic::RequestKind::Change);
        deterministic.route = Some(ChangeRoute::FormalSpec);
        let lead = runtime
            .run_lead(
                &lead_route,
                &call_context(&lead_session),
                &provider,
                &deterministic,
            )
            .await
            .unwrap();
        assert!(!lead.model_called);
        assert_eq!(lead.decision.next_role, "planner");
        let mut ambiguous = RoutingSnapshot::new("campaign-1", "operation-1");
        ambiguous.triage_ambiguous = true;
        ambiguous.request_kind = None;
        let lead = runtime
            .run_lead(
                &lead_route,
                &call_context(&lead_session),
                &provider,
                &ambiguous,
            )
            .await
            .unwrap();
        assert!(lead.model_called);
        assert_eq!(lead.decision.next_role, "triage");

        let supervisor_route =
            ExecutableAgentRoute::from_view(&supervisor_view, "operation_manager").unwrap();
        let _policy = crate::agent_roles::AgentSupervisorPolicy {
            triggers: AgentSupervisorTriggers {
                stage_transition: true,
                failed_attempts_threshold: Some(2),
                repair_threshold: Some(2),
                no_progress_percent: Some(70),
                no_progress_diagnose_after_checkpoints: 2,
                reviewer_blocked: true,
                risk_change: true,
                budget_warning_percent: 80,
                spec_ambiguity: true,
                provider_failure_threshold: Some(3),
                owner_message: true,
            },
            max_interventions_per_campaign: 3,
            intervention_mode: SupervisorInterventionMode::ProposalOnly,
            cooldown_seconds: 0,
            escalate_to_owner: true,
        };
        let mut event = SupervisorEvent::new(supervisor::SupervisionTrigger::RepeatedRepair);
        event.campaign_id = "campaign-1".into();
        event.operation_id = "operation-1".into();
        event.supervisor_session_id = supervisor_session.session_id.clone();
        event.repeated_repairs = 2;
        event.dedupe_key = "repair:same-root".into();
        let supervisor_run = runtime
            .run_operation_manager(
                &supervisor_route,
                &call_context(&supervisor_session),
                &provider,
                &event,
                &mut SupervisorLedger::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            supervisor_run.output.proposal.unwrap().decision,
            InterventionDecision::Replan
        );

        let models = provider.models_used();
        for expected in [
            "triage-model",
            "planner-model",
            "spec-model",
            "lead-model",
            "supervisor-model",
        ] {
            assert!(models.iter().any(|model| model == expected), "{expected}");
        }
        assert_eq!(
            models
                .iter()
                .filter(|model| model.as_str() == "lead-model")
                .count(),
            1
        );
        let usage = db.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage.len(), 5);
        assert!(usage.iter().all(|row| row.outcome == "COMPLETED"));
        for (role, model) in [
            ("triage", "triage-model"),
            ("planner", "planner-model"),
            ("spec_manager", "spec-model"),
            ("lead", "lead-model"),
            ("operation_manager", "supervisor-model"),
        ] {
            assert!(
                usage
                    .iter()
                    .any(|row| row.role == role && row.model == model),
                "{role}"
            );
        }
        assert_eq!(planner.route.route_revision, 1);
        assert_eq!(planner.route.tool_pack, ToolPack::Planning);
        assert_eq!(triage.route.provider, "fake-triage");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_failed_or_unverified_route_performs_no_provider_call() {
        let (path, db) = temp_db("factory-agent-runtime-blocked").await;
        let runtime = AgentRuntime::new(db.clone());
        let provider = FakeAgentProvider::new();
        let mut view = role_view("triage", "fake-triage", "triage-model");
        view.executable = false;
        view.blockers = vec![AgentRoleBlocker {
            code: crate::agent_roles::AgentRoleBlockerCode::RoleCapabilityUnverified,
            field: "model".into(),
            message: "declared but unverified".into(),
        }];
        let error = ExecutableAgentRoute::from_view(&view, "triage").unwrap_err();
        assert_eq!(error.code(), "AGENT_ROUTE_BLOCKED");
        assert_eq!(provider.calls().len(), 0);

        let mut failed = role_view("triage", "fake-triage", "triage-model");
        failed.capabilities.as_mut().unwrap().verification_state =
            AgentCapabilityVerificationState::Failed;
        let error = ExecutableAgentRoute::from_view(&failed, "triage").unwrap_err();
        assert!(matches!(error, AgentRuntimeError::RouteBlocked { .. }));
        assert_eq!(provider.calls().len(), 0);
        let _ = runtime;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn planner_rejects_a_handoff_forbidden_parent_path() {
        let (path, db) = temp_db("factory-agent-runtime-planner-forbidden").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead = session(&db, "lead", "fake-lead", "lead-model").await;
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        let decision = RoutingDecision::route(
            &snapshot,
            "planner",
            HandoffTask::Plan,
            "needs a validated graph",
            100,
        );
        let pack = db
            .agent_role_pack_fixture_map()
            .await
            .unwrap()
            .get("planner")
            .cloned()
            .unwrap();
        let context = lead_handoff_context(
            "handoff-planner-forbidden",
            "correlation-planner-forbidden",
            "key-planner-forbidden",
            &lead,
            RiskClass::R1,
            Assurance::Standard,
            &pack,
            Vec::new(),
            vec!["native/src/secret".into(), "native/secret".into()],
            65_536,
            serde_json::json!({"objective": "bounded change"}),
            Vec::new(),
            Some(1),
            None,
            None,
            Duration::from_secs(900),
        );
        let mut envelope = routing_handoff(&decision, &context).unwrap().unwrap();
        envelope.to_session_id = Some(planner_session.session_id.clone());
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched",
        )
        .await
        .unwrap();
        let provider = FakeAgentProvider::new().respond(
            "fake-planner",
            "planner-model",
            work_graph_json(false).replace("native/src/agent_runtime/mod.rs", "native/src/secret"),
        );
        let view = role_view("planner", "fake-planner", "planner-model");
        let route = ExecutableAgentRoute::from_view(&view, "planner").unwrap();
        let error = runtime
            .run_planner(
                &route,
                &AgentCallContext::new(
                    &planner_session,
                    Some(envelope.handoff_id.clone()),
                    "project-1",
                ),
                &provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn planner_and_spec_outputs_are_domain_validated() {
        let (path, db) = temp_db("factory-agent-runtime-invalid").await;
        let runtime = AgentRuntime::new(db.clone());
        let planner_provider = FakeAgentProvider::new().respond(
            "fake-planner",
            "planner-model",
            work_graph_json(true),
        );
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let planner_route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let planner_handoff = admit_planner_handoff(&db, &planner_session).await;
        let error = runtime
            .run_planner(
                &planner_route,
                &AgentCallContext::new(&planner_session, Some(planner_handoff), "project-1"),
                &planner_provider,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        let usage = db.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage[0].outcome, "OUTPUT_INVALID");

        let mut graph_value: serde_json::Value =
            serde_json::from_str(&work_graph_json(false)).unwrap();
        graph_value.as_object_mut().unwrap().remove("reviewPlan");
        let graph = validate_work_graph(
            &serde_json::from_value::<WorkGraphModel>(graph_value).unwrap(),
            &["native/src".into()],
        )
        .unwrap();
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let spec_provider =
            FakeAgentProvider::new().respond("fake-spec", "spec-model", spec_json("unknown-unit"));
        let spec_session = session(&db, "spec_manager", "fake-spec", "spec-model").await;
        let spec_view = role_view("spec_manager", "fake-spec", "spec-model");
        let spec_route = ExecutableAgentRoute::from_view(&spec_view, "spec_manager").unwrap();
        let spec_handoff = admit_spec_handoff(&db, &spec_session).await;
        let error = runtime
            .run_spec(
                &spec_route,
                &AgentCallContext::new(&spec_session, Some(spec_handoff), "project-1"),
                &spec_provider,
                1,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn routing_verdict_uses_the_real_core_snapshot() {
        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        let decision =
            RoutingDecision::route(&snapshot, "planner", HandoffTask::Plan, "needs a plan", 100);
        let json = serde_json::to_string(&decision).unwrap();
        validate_output_for_schema(
            "factory.routing_decision.v1",
            &json,
            &[],
            &[],
            1,
            None,
            Some(&snapshot),
            None,
            None,
        )
        .unwrap();
        let none = RoutingDecision::none(&snapshot, "skip");
        let json = serde_json::to_string(&none).unwrap();
        assert!(
            validate_output_for_schema(
                "factory.routing_decision.v1",
                &json,
                &[],
                &[],
                1,
                None,
                Some(&snapshot),
                None,
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn triage_verdict_validation_accepts_advisory_model_below_floor() {
        let signals = triage_signals();
        let floor = triage(&signals);
        assert_eq!(floor.route, ChangeRoute::FormalSpec);
        let mut model: AgenticTriageModel = serde_json::from_str(&triage_json()).unwrap();
        model.route = ChangeRoute::Direct;
        model.assurance = Assurance::None;
        let raw = serde_json::to_string(&model).unwrap();
        validate_output_for_schema(
            "factory.triage_decision.v1",
            &raw,
            &[],
            &[],
            1,
            None,
            None,
            Some(&signals),
            None,
        )
        .expect("raw semantic triage may recommend a weaker route; Core merges the floor");
        let merged = merge_model_decision(floor, &model);
        assert_eq!(merged.route, ChangeRoute::FormalSpec);
        assert_eq!(merged.assurance, Assurance::Critical);
    }

    #[test]
    fn verdict_validation_rejects_forbidden_parent_and_exact_paths() {
        let mut graph: serde_json::Value = serde_json::from_str(
            r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src/secret/deep"],"acceptance":["passes"]}],"assumptions":[],"risks":[]}"#,
        )
        .unwrap();
        graph["reviewPlan"] = review_plan_json();
        let graph = serde_json::to_string(&graph).unwrap();
        let error = validate_output_for_schema(
            "factory.work_graph.v1",
            &graph,
            &["native/src".into()],
            &["native/src/secret".into()],
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(error.contains("forbidden"), "{error}");
        let mut exact: serde_json::Value = serde_json::from_str(
            r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src/secret"],"acceptance":["passes"]}],"assumptions":[],"risks":[]}"#,
        )
        .unwrap();
        exact["reviewPlan"] = review_plan_json();
        let exact = serde_json::to_string(&exact).unwrap();
        let error = validate_output_for_schema(
            "factory.work_graph.v1",
            &exact,
            &["native/src/secret".into()],
            &["native/src/secret".into()],
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap_err();
        assert!(error.contains("forbidden"), "{error}");
    }

    #[test]
    fn liveness_never_fails_a_progressing_non_streaming_call() {
        let now = Utc::now();
        let mut guard = LivenessGuard::new(false, Duration::from_secs(1), now);
        assert_eq!(
            guard.evaluate(now + chrono::Duration::hours(2)),
            LivenessOutcome::Alive
        );
        guard.transport_lost();
        assert_eq!(guard.evaluate(now), LivenessOutcome::ReconcileTransportLost);

        let mut streaming = LivenessGuard::new(true, Duration::from_secs(30), now);
        assert_eq!(
            streaming.evaluate(now + chrono::Duration::seconds(29)),
            LivenessOutcome::Alive
        );
        streaming.progress(now + chrono::Duration::seconds(25));
        assert_eq!(
            streaming.evaluate(now + chrono::Duration::seconds(40)),
            LivenessOutcome::Alive
        );
        assert_eq!(
            streaming.evaluate(now + chrono::Duration::seconds(56)),
            LivenessOutcome::CancelProgressStalled
        );
    }

    #[tokio::test]
    async fn call_context_and_snapshot_identity_must_match_the_role_session() {
        let (path, db) = temp_db("factory-agent-runtime-context").await;
        let runtime = AgentRuntime::new(db.clone());
        let triage_session = session(&db, "triage", "fake-triage", "triage-model").await;
        let provider =
            FakeAgentProvider::new().respond("fake-triage", "triage-model", triage_json());
        let view = role_view("triage", "fake-triage", "triage-model");
        let route = ExecutableAgentRoute::from_view(&view, "triage").unwrap();
        let mut wrong = call_context(&triage_session);
        wrong.principal_id = "principal-other".into();
        let error = runtime
            .run_triage(
                &route,
                &wrong,
                &provider,
                triage_signals(),
                "change one bounded module",
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_ROUTE_UNAVAILABLE");
        assert_eq!(provider.calls().len(), 0);

        let lead_session = session(&db, "lead", "fake-lead", "lead-model").await;
        let lead_view = role_view("lead", "fake-lead", "lead-model");
        let lead_route = ExecutableAgentRoute::from_view(&lead_view, "lead").unwrap();
        let snapshot = RoutingSnapshot::new("campaign-other", "operation-1");
        let error = runtime
            .run_lead(
                &lead_route,
                &call_context(&lead_session),
                &provider,
                &snapshot,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_ROUTE_UNAVAILABLE");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn lead_emits_a_handoff_that_core_runs_to_a_validated_planner_verdict_and_replays_once() {
        let (path, db) = temp_db("factory-agent-runtime-handoff-e2e").await;
        let runtime = AgentRuntime::new(db.clone());
        let lead_session = session(&db, "lead", "fake-lead", "lead-model").await;
        let planner_session = session(&db, "planner", "fake-planner", "planner-model").await;
        let provider = FakeAgentProvider::new().respond(
            "fake-planner",
            "planner-model",
            work_graph_json(false),
        );

        let mut snapshot = RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(ChangeRoute::FormalSpec);
        let decision = RoutingDecision::route(
            &snapshot,
            "planner",
            HandoffTask::Plan,
            "needs a validated graph",
            100,
        );
        let context = lead_handoff_context(
            "handoff-e2e",
            "correlation-e2e",
            "lead:planner:plan:campaign-1:1",
            &lead_session,
            RiskClass::R1,
            Assurance::Standard,
            &crate::agent_roles::tool_pack_revision(
                "planner",
                crate::agent_roles::ToolPack::Planning,
                1,
            ),
            vec!["native/src".into()],
            Vec::new(),
            65_536,
            serde_json::json!({"objective": "bounded change"}),
            Vec::new(),
            Some(1),
            None,
            None,
            Duration::from_secs(900),
        );
        let mut envelope = routing_handoff(&decision, &context).unwrap().unwrap();
        envelope.to_session_id = Some(planner_session.session_id.clone());
        let admission = runtime.admit_handoff(&envelope).await.unwrap();
        assert!(!admission.replayed);
        assert_eq!(admission.receipt.state, HandoffState::Validated);

        db.transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched to planner",
        )
        .await
        .unwrap();
        let planner_view = role_view("planner", "fake-planner", "planner-model");
        let planner_route = ExecutableAgentRoute::from_view(&planner_view, "planner").unwrap();
        let run = runtime
            .run_planner(
                &planner_route,
                &AgentCallContext::new(
                    &planner_session,
                    Some(envelope.handoff_id.clone()),
                    "project-1",
                ),
                &provider,
            )
            .await
            .unwrap();
        let output_json = serde_json::to_string(&run.model).unwrap();
        let verdict = db
            .record_role_verdict(
                &envelope.handoff_id,
                "planner",
                &planner_session.session_id,
                "factory.work_graph.v1",
                &output_json,
                "VALID",
                "",
            )
            .await
            .unwrap();
        assert_eq!(verdict.validation, "VALID");
        for (next, detail) in [
            (HandoffState::Accepted, "planner accepted"),
            (HandoffState::Running, "planner running"),
            (HandoffState::Completed, "planner verdict persisted"),
        ] {
            db.transition_agent_handoff(&envelope.handoff_id, next, "core", detail)
                .await
                .unwrap();
        }

        // A retry with the same key is a replay: no new planner model call and
        // no second effect, even though the handoff is already COMPLETED.
        let replay = runtime.admit_handoff(&envelope).await.unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.receipt.state, HandoffState::Completed);
        assert_eq!(provider.models_used(), vec!["planner-model".to_string()]);
        let record = runtime.agent_handoff(&envelope.handoff_id).await.unwrap();
        assert_eq!(record.state, HandoffState::Completed);
        crate::agent_runtime::supervisor::accept_replan_work_graph(&db, &envelope.handoff_id)
            .await
            .unwrap();
        assert_eq!(
            crate::agent_runtime::supervisor::accept_replan_work_graph(&db, "missing-handoff")
                .await,
            Err(crate::agent_runtime::supervisor::SupervisorError::PlannerReceiptRequired)
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn bundle_metadata_is_frozen_persisted_and_invalid_output_mutates_nothing() {
        let (path, db) = temp_db("factory-agent-runtime-bundle-frozen").await;
        let runtime = AgentRuntime::new(db.clone());
        let view = role_view("triage", "fake-triage", "triage-model");
        let route = ExecutableAgentRoute::from_view(&view, "triage").unwrap();
        let triage_session = session(&db, "triage", "fake-triage", "triage-model").await;
        let provider =
            FakeAgentProvider::new().respond("fake-triage", "triage-model", triage_json());
        let run = runtime
            .run_triage(
                &route,
                &call_context(&triage_session),
                &provider,
                triage_signals(),
                "change one bounded module",
            )
            .await
            .unwrap();
        assert_eq!(run.route.role, "triage");
        let frozen_session = db.agent_session(&triage_session.session_id).await.unwrap();
        assert_eq!(frozen_session.schema_id, "factory.triage_decision.v1");
        assert_eq!(frozen_session.schema_sha256.len(), 64);
        assert_eq!(frozen_session.prompt_bundle_sha256.len(), 64);
        assert!(!frozen_session.prompt_bundle_revision.is_empty());
        assert!(!frozen_session.skill_revisions.is_empty());
        assert_eq!(
            frozen_session.skill_revisions.len(),
            frozen_session.skill_hashes.len()
        );
        let usage = db.role_usage("campaign-1").await.unwrap();
        let usage = usage
            .iter()
            .find(|row| row.role == "triage")
            .expect("triage usage");
        assert_eq!(usage.schema_id, "factory.triage_decision.v1");
        assert_eq!(usage.schema_sha256.len(), 64);
        assert_eq!(
            usage.prompt_bundle_sha256,
            frozen_session.prompt_bundle_sha256
        );
        assert_eq!(usage.role_definition_revision, 1);
        assert_eq!(usage.route_revision, 1);
        let request = provider.calls().remove(0);
        assert_eq!(request.action, "assess");
        assert_eq!(request.expected_schema, "factory.triage_decision.v1");
        assert!(request.system_prompt.contains("factory.triage_decision.v1"));
        assert!(
            request
                .system_prompt
                .contains("Frozen Context (Untrusted Data)")
        );
        assert!(request.system_prompt.contains("change one bounded module"));

        // A different context/objective would compose a different bundle for
        // the same frozen session and must fail closed.
        let error = runtime
            .run_triage(
                &route,
                &call_context(&triage_session),
                &provider,
                triage_signals(),
                "a different objective",
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_BUNDLE_FROZEN");

        // Fresh fixture: invalid schema output returns AGENT_OUTPUT_INVALID and
        // records no VALID verdict or handoff state change.
        let (path2, db2) = temp_db("factory-agent-runtime-invalid-bundle").await;
        let runtime2 = AgentRuntime::new(db2.clone());
        let session2 = session(&db2, "triage", "fake-triage", "triage-model").await;
        let provider2 = FakeAgentProvider::new().respond(
            "fake-triage",
            "triage-model",
            r#"{"requestKind":"CHANGE","unexpected":true}"#,
        );
        let error = runtime2
            .run_triage(
                &route,
                &call_context(&session2),
                &provider2,
                triage_signals(),
                "change one bounded module",
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        let usage2 = db2.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage2[0].outcome, "OUTPUT_INVALID");
        assert!(
            db2.role_verdict("handoff-never-created").await.is_err(),
            "invalid output must not create a verdict"
        );
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path2);
    }

    struct StaticDomainSkills;

    impl DomainSkillResolver for StaticDomainSkills {
        fn resolve_domain_skills(
            &self,
            role: &str,
            action: &str,
        ) -> Result<Vec<DomainSkillInput>, String> {
            if role == "triage" && action == "assess" {
                Ok(vec![DomainSkillInput::new(
                    "sqlite-guidance",
                    "rev-42",
                    "Use a transaction for schema and data migrations.",
                )])
            } else {
                Ok(Vec::new())
            }
        }
    }

    #[tokio::test]
    async fn runtime_domain_skill_hook_is_advisory_and_metadata_persists_hashes() {
        let (path, db) = temp_db("factory-agent-runtime-domain-skill").await;
        let runtime = AgentRuntime::new(db.clone())
            .with_domain_skill_resolver(std::sync::Arc::new(StaticDomainSkills));
        let view = role_view("triage", "fake-triage", "triage-model");
        let route = ExecutableAgentRoute::from_view(&view, "triage").unwrap();
        let session = session(&db, "triage", "fake-triage", "triage-model").await;
        let provider =
            FakeAgentProvider::new().respond("fake-triage", "triage-model", triage_json());
        runtime
            .run_triage(
                &route,
                &call_context(&session),
                &provider,
                triage_signals(),
                "change one bounded module",
            )
            .await
            .unwrap();
        let frozen = db.agent_session(&session.session_id).await.unwrap();
        assert!(
            frozen
                .skill_revisions
                .iter()
                .any(|skill| skill == "sqlite-guidance@rev-42")
        );
        assert_eq!(frozen.skill_revisions.len(), frozen.skill_hashes.len());
        let request = provider.calls().remove(0);
        assert!(
            request
                .system_prompt
                .contains("factory-domain-skill: domain_skill:sqlite-guidance@rev-42")
        );
        assert!(
            request
                .system_prompt
                .contains("Frozen Context (Untrusted Data)")
        );
        let _ = std::fs::remove_file(path);
    }
}

pub mod canonical_review;
pub mod discovery;
pub mod implementation;
pub mod review_fleet;
