//! Core wiring for the per-role Campaign path.
//!
//! This module is the production call site for the S2 runtime foundation. Core
//! freezes the Campaign facts and activates the exact role identities/sessions,
//! then drives Triage -> Lead routing -> Planner -> Spec Manager through typed
//! handoffs. The Lead never receives an artifact prompt: deterministic routing
//! is resolved by Core and the Lead model is only called for an ambiguous
//! transition with Core state.
//!
//! Decision mechanisms: facts, routes, leases, handoff admission, graph/spec
//! validation and routing are `DETERMINISTIC`; Triage, Planner and Spec
//! Manager outputs are `MODEL` proposals validated by Core. No role output
//! grants authority.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::agent_handoff::{EvidenceRef, HandoffState, HandoffTask};
use crate::agent_roles::AgentSupervisorPolicy;
use crate::agentic::{
    AgenticTriageModel, ChangeRoute, RequestKind, TriageDecision, TriageSignals,
    merge_model_decision, triage,
};
use crate::db::{
    AgentCampaignFactsView, AgentSession, Database, FreezeAgentCampaign, FrozenAgentTopology,
};
use crate::lead::RiskClass;

use super::provider::AgentProvider;
use super::routing::{RoutingDecision, RoutingSnapshot, RoutingStage, routing_handoff};
use super::supervisor::{
    SupervisionTrigger, SupervisorDecisionActor, SupervisorEvent, SupervisorLedger,
};
use super::{
    AgentCallContext, AgentRuntime, AgentRuntimeError, ExecutableAgentRoute, RouteEvidence,
    lead_handoff_context,
};

/// Roles this slice requires before it may prepare a Campaign. Implementer,
/// Repairer, reviewer fleets, Explorer and Librarian are later slices (S3-S5).
pub const PREPARATION_ROLES: [&str; 4] = ["lead", "triage", "planner", "spec_manager"];

/// Per-Campaign preparation lock. Two Core requests for one Campaign must not
/// both execute the paid runners; the second waits, then observes the frozen
/// graph/spec and replays. This is an in-process lock; Core is the single
/// scheduler process and the durable replay check remains the final fence.
static PREPARATION_LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
    OnceLock::new();

struct PreparationLock {
    campaign_id: String,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl PreparationLock {
    fn new(campaign_id: &str) -> Self {
        let locks = PREPARATION_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut locks = locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let lock = Arc::clone(
            locks
                .entry(campaign_id.to_owned())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
        );
        Self {
            campaign_id: campaign_id.to_owned(),
            lock,
        }
    }

    async fn acquire(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }
}

impl Drop for PreparationLock {
    fn drop(&mut self) {
        // Remove the map entry only when no other caller is waiting. The global
        // map lock makes the strong-count check and removal atomic with respect
        // to `PreparationLock::new`.
        let locks = PREPARATION_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut locks = locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if locks.get(&self.campaign_id).is_some_and(|existing| {
            Arc::ptr_eq(existing, &self.lock) && Arc::strong_count(&self.lock) <= 2
        }) {
            locks.remove(&self.campaign_id);
        }
    }
}

/// The exact roles the freeze/activation must staff. Supervision is always
/// active, so the canonical operation-manager role is always included.
pub fn preparation_roles(_policy: &AgentSupervisorPolicy) -> Vec<&'static str> {
    let mut roles = PREPARATION_ROLES.to_vec();
    roles.push("operation_manager");
    roles
}

#[derive(Debug, thiserror::Error)]
pub enum AgentCampaignError {
    #[error("campaign agent facts are not frozen: {0}")]
    FactsNotFrozen(String),
    #[error("required role routes are not configured: {0}")]
    RolesNotConfigured(String),
    #[error("campaign scope has no allowed paths; a planner cannot propose a WorkGraph")]
    ScopeNotFrozen,
    #[error("campaign agent topology is not executable: {0}")]
    Topology(String),
    #[error("campaign preparation reached an unsupported slice: {0}")]
    SliceNotImplemented(String),
    #[error(transparent)]
    Database(#[from] crate::db::Error),
    #[error(transparent)]
    Runtime(#[from] AgentRuntimeError),
}

impl AgentCampaignError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::FactsNotFrozen(_) => "AGENT_FACTS_NOT_FROZEN",
            Self::RolesNotConfigured(_) => "AGENT_ROLES_NOT_CONFIGURED",
            Self::ScopeNotFrozen => "AGENT_SCOPE_NOT_FROZEN",
            Self::Topology(_) => "AGENT_TOPOLOGY_INVALID",
            Self::SliceNotImplemented(_) => "AGENT_SLICE_NOT_IMPLEMENTED",
            Self::Database(_) => "AGENT_RUNTIME_DATABASE",
            Self::Runtime(error) => error.code(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignPreparationConfig<'a> {
    pub campaign_id: &'a str,
    pub objective: &'a str,
    pub triage_signals: TriageSignals,
    /// A formal route requires an observable spec. A delegated route stops
    /// after the validated WorkGraph; implementation is S4.
    pub spec_required: bool,
    /// Core's effective planning/triage route floor. The model and the raw
    /// deterministic signals may only raise it; a direct-looking signal set
    /// from a DELEGATED/FORMAL_SPEC planning lane must not route the campaign
    /// to the implementer before its validated WorkGraph exists.
    pub route_floor: Option<ChangeRoute>,
    pub actor: &'a str,
}

/// An informational/audit Campaign terminates before a WorkGraph exists; a
/// materialize call must not turn that valid preparation into a 409.
pub fn preparation_requires_materialization(preparation: &CampaignPreparation) -> bool {
    preparation.stage != "TERMINAL" && preparation.work_graph_revision > 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignPreparation {
    pub campaign_id: String,
    pub operation_id: String,
    pub stage: String,
    pub replayed: bool,
    pub work_graph_revision: u32,
    pub spec_revision: Option<u32>,
    pub spec_sha256: Option<String>,
    pub triage_route: Option<RouteEvidence>,
    pub planner_route: Option<RouteEvidence>,
    pub spec_route: Option<RouteEvidence>,
    pub handoff_ids: Vec<String>,
}

/// Freeze facts and activate the roles this slice can execute. The hook is
/// deliberately non-strict: an unconfigured deployment keeps the retained
/// legacy path, while an explicit new-path preparation fails closed.
pub async fn freeze_campaign_from_core(
    database: &Database,
    campaign_id: &str,
    actor: &str,
) -> Result<FrozenAgentTopology, AgentCampaignError> {
    let policy = database.agent_scheduler_policy().await?;
    let supervisor = database.agent_supervisor_policy_view().await?;
    let roles = preparation_roles(&supervisor.effective_policy);
    Ok(database
        .freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id,
            operation_id: campaign_id,
            required_roles: &roles,
            strict: false,
            actor,
            max_output_bytes: policy.max_handoff_bytes,
        })
        .await?)
}

/// Prepare one Campaign through the per-role path. Core owns every handoff,
/// verdict, frozen artifact and stage transition. The old Lead structured-call
/// path is not called.
pub async fn prepare_campaign_roles<P: AgentProvider>(
    database: &Database,
    provider: &P,
    config: &CampaignPreparationConfig<'_>,
) -> Result<CampaignPreparation, AgentCampaignError> {
    if config.actor.trim().is_empty() || config.objective.trim().is_empty() {
        return Err(AgentCampaignError::Topology(
            "preparation requires a Core actor and objective".into(),
        ));
    }
    let lock = PreparationLock::new(config.campaign_id);
    let _guard = lock.acquire().await;
    database
        .ensure_agent_campaign_preparable(config.campaign_id)
        .await?;
    let facts = database
        .agent_campaign_facts(config.campaign_id)
        .await
        .map_err(|error| match error {
            crate::db::Error::NotFound => {
                AgentCampaignError::FactsNotFrozen("facts row is missing".into())
            }
            other => other.into(),
        })?;
    let max_retries = preparation_retry_budget(database, config.spec_required).await?;
    let mut retries = 0u32;
    loop {
        match prepare_with_facts(database, provider, config, facts.clone()).await {
            Ok(preparation) => return Ok(preparation),
            Err(error) if automatic_preparation_retryable(&error) && retries < max_retries => {
                retries = retries.saturating_add(1);
                let _ = database
                    .record_agent_runtime_event(
                        &facts.campaign_id,
                        &facts.operation_id,
                        "CAMPAIGN_PREPARATION_RETRY",
                        serde_json::json!({
                            "attempt": retries + 1,
                            "maxRetries": max_retries,
                            "code": error.code(),
                            "reason": error.to_string(),
                        }),
                        config.actor,
                    )
                    .await;
            }
            Err(error) => {
                let _ = close_unfinished_preparation_handoffs(database, &facts, config.actor).await;
                return Err(error);
            }
        }
    }
}

/// Bounded automatic retry budget for settled model outputs that failed
/// schema/domain validation during Campaign preparation. The role route owns
/// `maxRetries`; Core uses the largest configured retry budget among the
/// preparation roles so one invalid structured output does not require a
/// second operator click. Transport/refusal errors are never retried blindly
/// because the paid call outcome may be ambiguous.
async fn preparation_retry_budget(
    database: &Database,
    spec_required: bool,
) -> Result<u32, AgentCampaignError> {
    let mut roles = vec!["triage", "planner"];
    if spec_required {
        roles.push("spec_manager");
    }
    let mut retries = 0u32;
    for role in roles {
        if let Ok(view) = database.agent_role_view(role).await {
            retries = retries.max(view.effective_route.max_retries);
        }
    }
    Ok(retries)
}

fn automatic_preparation_retryable(error: &AgentCampaignError) -> bool {
    matches!(
        error,
        AgentCampaignError::Runtime(
            AgentRuntimeError::OutputInvalid { .. }
                | AgentRuntimeError::Provider(
                    crate::agent_runtime::provider::AgentProviderError::InvalidResponse(_)
                )
        )
    )
}

/// Close any unfinished preparation handoff after a terminal preparation
/// failure so the UI never observes a stale RUNNING handoff that requires a
/// second operator click to rotate.
async fn close_unfinished_preparation_handoffs(
    database: &Database,
    facts: &AgentCampaignFactsView,
    actor: &str,
) -> Result<(), AgentCampaignError> {
    let handoffs = database.agent_campaign_handoffs(&facts.campaign_id).await?;
    for handoff in handoffs {
        if !matches!(
            handoff.envelope.to_role.as_str(),
            "triage" | "planner" | "spec_manager"
        ) {
            continue;
        }
        if matches!(
            handoff.state,
            HandoffState::Created
                | HandoffState::Validated
                | HandoffState::Dispatched
                | HandoffState::Accepted
                | HandoffState::Running
        ) {
            database
                .cancel_agent_handoff(
                    &facts.campaign_id,
                    &handoff.envelope.handoff_id,
                    actor,
                    "preparation failed; unfinished handoff closed",
                )
                .await?;
        }
    }
    Ok(())
}

async fn prepare_with_facts<P: AgentProvider>(
    database: &Database,
    provider: &P,
    config: &CampaignPreparationConfig<'_>,
    facts: AgentCampaignFactsView,
) -> Result<CampaignPreparation, AgentCampaignError> {
    let campaign_id = facts.campaign_id.clone();
    let operation_id = facts.operation_id.clone();
    // A completed preparation is replayed without a second model call and
    // without rewriting the routing snapshot or stage.
    if let Some(graph_revision) = database
        .agent_latest_work_graph_revision(&campaign_id)
        .await?
    {
        let spec = database.agent_campaign_spec(&campaign_id).await.ok();
        let delegated_complete = !config.spec_required
            && database
                .agent_campaign_runtime_state(&campaign_id)
                .await
                .is_ok_and(|state| state.stage == "IMPLEMENTATION");
        if spec.is_some() || delegated_complete {
            return Ok(CampaignPreparation {
                campaign_id,
                operation_id,
                stage: "IMPLEMENTATION".into(),
                replayed: true,
                work_graph_revision: graph_revision,
                spec_revision: spec.as_ref().map(|spec| spec.revision),
                spec_sha256: spec.as_ref().map(|spec| spec.spec_sha256.clone()),
                triage_route: None,
                planner_route: None,
                spec_route: None,
                handoff_ids: Vec::new(),
            });
        }
    }

    if facts.allowed_paths.is_empty() {
        return Err(AgentCampaignError::ScopeNotFrozen);
    }
    if facts.max_output_bytes == 0 {
        return Err(AgentCampaignError::Topology(
            "the frozen output-byte bound is zero".into(),
        ));
    }
    // Retrying a preparation that failed after dispatching a role handoff must
    // not reuse an unfinished handoff/session that may be frozen to an older
    // prompt bundle (for example after a Core deploy). Close the unfinished
    // attempt and rotate the role session; a new handoff key scopes the next
    // attempt. Completed Triage/Spec handoffs are preserved and reused.
    let triage_retry_scope = rotate_incomplete_preparation_handoff(
        database,
        &facts,
        "triage",
        HandoffTask::Triage,
        config.actor,
    )
    .await?;
    let planner_retry_scope = if database
        .agent_latest_work_graph_revision(&campaign_id)
        .await?
        .is_none()
    {
        rotate_incomplete_preparation_handoff(
            database,
            &facts,
            "planner",
            HandoffTask::Plan,
            config.actor,
        )
        .await?
    } else {
        None
    };
    let spec_retry_scope =
        if config.spec_required && database.agent_campaign_spec(&campaign_id).await.is_err() {
            rotate_incomplete_preparation_handoff(
                database,
                &facts,
                "spec_manager",
                HandoffTask::Specify,
                config.actor,
            )
            .await?
        } else {
            None
        };
    let policy = database.agent_scheduler_policy().await?;
    let ttl = chrono::Duration::seconds(i64::from(policy.handoff_ttl_seconds));
    let sessions = database.agent_campaign_sessions(&campaign_id).await?;
    let lead_session = require_active_session(&sessions, "lead")?;
    let triage_session = require_active_session(&sessions, "triage")?;
    let planner_session = require_active_session(&sessions, "planner")?;
    let spec_session = if config.spec_required {
        Some(require_active_session(&sessions, "spec_manager")?)
    } else {
        None
    };
    let lead_route = frozen_route_for(database, &facts, "lead").await?;
    let triage_route = frozen_route_for(database, &facts, "triage").await?;
    let planner_route = frozen_route_for(database, &facts, "planner").await?;
    let spec_route = if config.spec_required {
        Some(frozen_route_for(database, &facts, "spec_manager").await?)
    } else {
        None
    };
    let runtime = AgentRuntime::new(database.clone());
    let mut handoff_ids = Vec::new();

    let mut snapshot = RoutingSnapshot::new(&campaign_id, &operation_id);
    snapshot.assurance = facts.assurance;
    database
        .record_agent_routing_facts(&campaign_id, &config.triage_signals, &snapshot)
        .await?;
    database
        .set_agent_campaign_stage(
            &campaign_id,
            &facts.project_id,
            &operation_id,
            "TRIAGE",
            false,
            false,
            config.actor,
        )
        .await?;

    // 1. Triage. The Lead decision is deterministic and performs no model call.
    let triage_decision = lead_decision(
        database,
        &runtime,
        provider,
        &lead_route,
        lead_session,
        &facts.project_id,
        &snapshot,
    )
    .await?;
    let completed_triage = database
        .agent_campaign_handoffs(&facts.campaign_id)
        .await?
        .into_iter()
        .filter(|handoff| {
            handoff.envelope.from_role == "lead"
                && handoff.envelope.to_role == "triage"
                && handoff.envelope.task == HandoffTask::Triage
                && handoff.state == HandoffState::Completed
        })
        .last();
    let triage = if let Some(receipt) = completed_triage {
        // Resume a preparation that already finished Triage but failed before
        // freezing its WorkGraph: reuse the durable verdict instead of calling
        // the triage model or re-completing a terminal handoff.
        let handoff_id = receipt.envelope.handoff_id;
        let (_verdict, output_json) = database.role_verdict_with_output(&handoff_id).await?;
        let model: AgenticTriageModel = serde_json::from_str(&output_json).map_err(|_| {
            AgentCampaignError::Topology(
                "the completed triage verdict output is not decodable".into(),
            )
        })?;
        let mut outcome = merge_model_decision(triage(&config.triage_signals), &model);
        promote_triage_floor(&mut outcome, config.route_floor);
        handoff_ids.push(handoff_id);
        crate::agent_runtime::TriageRun {
            model,
            outcome,
            route: triage_route.evidence(),
        }
    } else {
        let triage_handoff = dispatch_role_handoff(
            database,
            &runtime,
            lead_session,
            triage_session,
            &facts,
            &triage_decision,
            serde_json::json!({
                "objective": config.objective,
                "signals": config.triage_signals,
            }),
            Vec::new(),
            None,
            None,
            triage_retry_scope.as_deref(),
            ttl,
        )
        .await?;
        handoff_ids.push(triage_handoff.clone());
        let triage_context = AgentCallContext::new(
            triage_session,
            Some(triage_handoff.clone()),
            &facts.project_id,
        );
        let mut triage = runtime
            .run_triage(
                &triage_route,
                &triage_context,
                provider,
                config.triage_signals.clone(),
                config.objective,
            )
            .await?;
        promote_triage_floor(&mut triage.outcome, config.route_floor);
        record_valid_verdict(
            database,
            &triage_handoff,
            "triage",
            triage_session,
            "factory.triage_decision.v1",
            &triage.model,
            "triage output passed the deterministic floors",
        )
        .await?;
        complete_handoff(database, &triage_handoff, "triage completed").await?;
        triage
    };
    if matches!(
        triage.outcome.request_kind,
        RequestKind::Informational | RequestKind::Audit
    ) && matches!(
        triage.outcome.route,
        ChangeRoute::NoAgent | ChangeRoute::Direct
    ) {
        database
            .set_agent_campaign_stage(
                &campaign_id,
                &facts.project_id,
                &operation_id,
                "TERMINAL",
                false,
                false,
                config.actor,
            )
            .await?;
        return Ok(CampaignPreparation {
            campaign_id,
            operation_id,
            stage: "TERMINAL".into(),
            replayed: false,
            work_graph_revision: 0,
            spec_revision: None,
            spec_sha256: None,
            triage_route: Some(triage.route),
            planner_route: None,
            spec_route: None,
            handoff_ids,
        });
    }
    snapshot.triage_present = true;
    snapshot.request_kind = Some(triage.outcome.request_kind);
    snapshot.route = Some(triage.outcome.route);
    snapshot.assurance = triage.outcome.assurance;
    snapshot.triage_ambiguous = triage.model.ambiguous;
    snapshot.stage = RoutingStage::Planning;
    database
        .record_agent_routing_facts(&campaign_id, &config.triage_signals, &snapshot)
        .await?;
    database
        .set_agent_campaign_stage(
            &campaign_id,
            &facts.project_id,
            &operation_id,
            "PLANNING",
            false,
            false,
            config.actor,
        )
        .await?;

    // 2. Planner. Core validates the returned WorkGraph and freezes it.
    let (graph, graph_revision, planner_evidence) = match database
        .agent_latest_work_graph_revision(&campaign_id)
        .await?
    {
        Some(revision) => (
            database
                .agent_frozen_work_graph(&campaign_id, revision)
                .await?,
            revision,
            None,
        ),
        None => {
            let planner_decision = lead_decision(
                database,
                &runtime,
                provider,
                &lead_route,
                lead_session,
                &facts.project_id,
                &snapshot,
            )
            .await?;
            if planner_decision.next_role != "planner" {
                return Err(AgentCampaignError::SliceNotImplemented(format!(
                    "the Lead routed to {} before a validated WorkGraph",
                    planner_decision.next_role
                )));
            }
            let planner_handoff = dispatch_role_handoff(
                database,
                &runtime,
                lead_session,
                planner_session,
                &facts,
                &planner_decision,
                serde_json::json!({
                    "objective": config.objective,
                    "route": snapshot.route,
                    "planningLane": match snapshot.route {
                        Some(ChangeRoute::FormalSpec) => "FORMAL_SPEC",
                        Some(ChangeRoute::Repair) => "REPAIR",
                        Some(ChangeRoute::Delegated) | None => "DELEGATED",
                        Some(ChangeRoute::Direct) | Some(ChangeRoute::NoAgent) => "DIRECT",
                    },
                    "assurance": snapshot.assurance,
                    "publicContract": config.triage_signals.public_contract,
                    "dataOrSchema": config.triage_signals.data_or_schema,
                    "securityBoundary": config.triage_signals.security_boundary,
                }),
                Vec::new(),
                None,
                None,
                planner_retry_scope.as_deref(),
                ttl,
            )
            .await?;
            handoff_ids.push(planner_handoff.clone());
            let planner_context = AgentCallContext::new(
                planner_session,
                Some(planner_handoff.clone()),
                &facts.project_id,
            );
            let planner = runtime
                .run_planner(&planner_route, &planner_context, provider)
                .await?;
            record_valid_verdict(
                database,
                &planner_handoff,
                "planner",
                planner_session,
                "factory.work_graph.v1",
                &planner.model,
                "planner output passed deterministic WorkGraph validation",
            )
            .await?;
            let revision = database
                .agent_latest_work_graph_revision(&campaign_id)
                .await?
                .unwrap_or(0)
                .saturating_add(1);
            database
                .freeze_agent_work_graph(&campaign_id, revision, &planner.graph, config.actor)
                .await?;
            complete_handoff(database, &planner_handoff, "planner completed").await?;
            (planner.graph, revision, Some(planner.route))
        }
    };
    snapshot.work_graph_present = true;
    snapshot.stage = RoutingStage::Specification;
    snapshot.spec_required =
        config.spec_required && snapshot.route == Some(ChangeRoute::FormalSpec);
    database
        .record_agent_routing_facts(&campaign_id, &config.triage_signals, &snapshot)
        .await?;

    // 3. Spec Manager. A delegated route has no observable specification and
    // stops here until S4 wires Implementer leases.
    if !config.spec_required {
        database
            .set_agent_campaign_stage(
                &campaign_id,
                &facts.project_id,
                &operation_id,
                "IMPLEMENTATION",
                false,
                false,
                config.actor,
            )
            .await?;
        database
            .record_agent_runtime_event(
                &campaign_id,
                &operation_id,
                "CAMPAIGN_PREPARED",
                serde_json::json!({
                    "stage": "IMPLEMENTATION",
                    "workGraphRevision": graph_revision,
                    "specRevision": serde_json::Value::Null,
                    "specSha256": serde_json::Value::Null,
                    "handoffIds": handoff_ids,
                }),
                config.actor,
            )
            .await?;
        return Ok(CampaignPreparation {
            campaign_id,
            operation_id,
            stage: "IMPLEMENTATION".into(),
            replayed: false,
            work_graph_revision: graph_revision,
            spec_revision: None,
            spec_sha256: None,
            triage_route: Some(triage.route),
            planner_route: planner_evidence,
            spec_route: None,
            handoff_ids,
        });
    }
    let spec_session = spec_session.ok_or_else(|| {
        AgentCampaignError::RolesNotConfigured("spec_manager session is missing".into())
    })?;
    let spec_route = spec_route.ok_or_else(|| {
        AgentCampaignError::RolesNotConfigured("spec_manager route is missing".into())
    })?;
    database
        .set_agent_campaign_stage(
            &campaign_id,
            &facts.project_id,
            &operation_id,
            "SPECIFICATION",
            false,
            false,
            config.actor,
        )
        .await?;
    if database.agent_campaign_spec(&campaign_id).await.is_err() {
        let spec_decision = lead_decision(
            database,
            &runtime,
            provider,
            &lead_route,
            lead_session,
            &facts.project_id,
            &snapshot,
        )
        .await?;
        if spec_decision.next_role != "spec_manager" {
            return Err(AgentCampaignError::SliceNotImplemented(format!(
                "the Lead routed to {} before a frozen specification",
                spec_decision.next_role
            )));
        }
        let spec_handoff = dispatch_role_handoff(
            database,
            &runtime,
            lead_session,
            spec_session,
            &facts,
            &spec_decision,
            serde_json::json!({
                "objective": config.objective,
                "workGraphRevision": graph_revision,
                "graphSha256": graph.graph_sha256,
            }),
            Vec::new(),
            Some(graph_revision),
            Some(graph_revision),
            spec_retry_scope.as_deref(),
            ttl,
        )
        .await?;
        handoff_ids.push(spec_handoff.clone());
        let spec_context =
            AgentCallContext::new(spec_session, Some(spec_handoff.clone()), &facts.project_id);
        let spec = runtime
            .run_spec(&spec_route, &spec_context, provider, graph_revision)
            .await?;
        record_valid_verdict(
            database,
            &spec_handoff,
            "spec_manager",
            spec_session,
            "factory.spec_draft.v1",
            &spec.model,
            "spec output passed deterministic compilation",
        )
        .await?;
        database
            .freeze_agent_campaign_spec(
                &campaign_id,
                spec.spec.revision,
                graph_revision,
                &spec.spec,
                config.actor,
            )
            .await?;
        complete_handoff(database, &spec_handoff, "specification completed").await?;
        snapshot.spec_present = true;
        snapshot.spec_required = true;
        database
            .record_agent_routing_facts(&campaign_id, &config.triage_signals, &snapshot)
            .await?;
        database
            .set_agent_campaign_stage(
                &campaign_id,
                &facts.project_id,
                &operation_id,
                "IMPLEMENTATION",
                false,
                false,
                config.actor,
            )
            .await?;
        let spec_record = database.agent_campaign_spec(&campaign_id).await?;
        database
            .record_agent_runtime_event(
                &campaign_id,
                &operation_id,
                "CAMPAIGN_PREPARED",
                serde_json::json!({
                    "stage": "IMPLEMENTATION",
                    "workGraphRevision": graph_revision,
                    "specRevision": spec_record.revision,
                    "specSha256": spec_record.spec_sha256,
                    "handoffIds": handoff_ids,
                }),
                config.actor,
            )
            .await?;
        return Ok(CampaignPreparation {
            campaign_id,
            operation_id,
            stage: "IMPLEMENTATION".into(),
            replayed: false,
            work_graph_revision: graph_revision,
            spec_revision: Some(spec_record.revision),
            spec_sha256: Some(spec_record.spec_sha256),
            triage_route: Some(triage.route),
            planner_route: planner_evidence,
            spec_route: Some(spec.route),
            handoff_ids,
        });
    }
    let spec_record = database.agent_campaign_spec(&campaign_id).await?;
    database
        .set_agent_campaign_stage(
            &campaign_id,
            &facts.project_id,
            &operation_id,
            "IMPLEMENTATION",
            false,
            false,
            config.actor,
        )
        .await?;
    database
        .record_agent_runtime_event(
            &campaign_id,
            &operation_id,
            "CAMPAIGN_PREPARED",
            serde_json::json!({
                "stage": "IMPLEMENTATION",
                "workGraphRevision": graph_revision,
                "specRevision": spec_record.revision,
                "specSha256": spec_record.spec_sha256,
                "handoffIds": handoff_ids,
            }),
            config.actor,
        )
        .await?;
    Ok(CampaignPreparation {
        campaign_id,
        operation_id,
        stage: "IMPLEMENTATION".into(),
        replayed: false,
        work_graph_revision: graph_revision,
        spec_revision: Some(spec_record.revision),
        spec_sha256: Some(spec_record.spec_sha256),
        triage_route: Some(triage.route),
        planner_route: planner_evidence,
        spec_route: Some(spec_route.evidence()),
        handoff_ids,
    })
}

fn require_active_session<'a>(
    sessions: &'a [AgentSession],
    role: &str,
) -> Result<&'a AgentSession, AgentCampaignError> {
    sessions
        .iter()
        .find(|session| session.role == role && session.state == "ACTIVE")
        .ok_or_else(|| {
            AgentCampaignError::RolesNotConfigured(format!("{role} has no active Campaign session"))
        })
}

async fn route_for(
    database: &Database,
    role: &str,
) -> Result<ExecutableAgentRoute, AgentCampaignError> {
    let view = database.agent_role_view(role).await?;
    ExecutableAgentRoute::from_view(&view, role).map_err(AgentCampaignError::Runtime)
}

/// A Campaign keeps the exact route revision it froze. A later configuration
/// revision is visible but is never silently adopted by the active Campaign.
async fn frozen_route_for(
    database: &Database,
    facts: &AgentCampaignFactsView,
    role: &str,
) -> Result<ExecutableAgentRoute, AgentCampaignError> {
    let route = route_for(database, role).await?;
    let frozen = facts.route_revisions.get(role).copied().ok_or_else(|| {
        AgentCampaignError::Topology(format!("no frozen route revision for {role}"))
    })?;
    if route.route_revision != frozen {
        return Err(AgentCampaignError::Topology(format!(
            "ROLE_ROUTE_STALE: {role} is frozen at revision {frozen} but the current route is {}",
            route.route_revision
        )));
    }
    Ok(route)
}

async fn lead_decision<P: AgentProvider>(
    database: &Database,
    runtime: &AgentRuntime,
    provider: &P,
    route: &ExecutableAgentRoute,
    session: &AgentSession,
    project_id: &str,
    snapshot: &RoutingSnapshot,
) -> Result<RoutingDecision, AgentCampaignError> {
    let context = AgentCallContext::new(session, None, project_id);
    let run = runtime
        .run_lead(route, &context, provider, snapshot)
        .await?;
    database
        .record_agent_runtime_event(
            &snapshot.campaign_id,
            &snapshot.operation_id,
            "LEAD_ROUTED",
            serde_json::json!({
                "nextRole": run.decision.next_role,
                "task": run.decision.task.as_str(),
                "modelCalled": run.model_called,
                "reason": run.decision.reason,
            }),
            "core",
        )
        .await?;
    Ok(run.decision)
}

/// Deterministic, bounded idempotency key for one role handoff. A supervision
/// event supplies its trigger/dedupe identity as `event_scope`; preparation
/// transitions keep the stable `:1` suffix so a replayed preparation reuses the
/// same handoff. Without a scope, two distinct supervision events would share
/// one key and the second would fail as `HANDOFF_DUPLICATE`.
fn role_handoff_idempotency_key(
    campaign_id: &str,
    role: &str,
    task: HandoffTask,
    event_scope: Option<&str>,
) -> String {
    let suffix = match event_scope.filter(|scope| !scope.trim().is_empty()) {
        Some(scope) => {
            let digest =
                crate::planning::environment::sha256_hex(format!("{role}:{scope}").as_bytes());
            digest[..32].to_owned()
        }
        None => "1".into(),
    };
    let key = format!("s2b:{campaign_id}:{role}:{}:{suffix}", task.as_str());
    if key.len() <= 256 {
        key
    } else {
        format!(
            "s2b:{}",
            crate::planning::environment::sha256_hex(key.as_bytes())
        )
    }
}

#[allow(clippy::too_many_arguments)]
/// Four bytes per verified output token is the compact UTF-8 upper bound
/// Core admits for one role output; the scheduler handoff ceiling still caps
/// it. Handoff admission independently derives the same target-role bound
/// from the route's effective `max_output_tokens`, so the envelope constraint
/// must be this target-role bound rather than the campaign-wide handoff cap.
fn handoff_output_bound(output_tokens: u32, max_handoff_bytes: u32) -> u32 {
    output_tokens.saturating_mul(4).min(max_handoff_bytes)
}

/// Close an unfinished preparation handoff for `role` and rotate its session so
/// a retry starts a fresh attempt (including a fresh prompt-bundle freeze). A
/// Completed handoff is left untouched; callers resume its durable verdict or
/// artifact instead of paying for another model call. Returns the idempotency
/// scope for the next handoff attempt.
async fn rotate_incomplete_preparation_handoff(
    database: &Database,
    facts: &AgentCampaignFactsView,
    role: &str,
    task: HandoffTask,
    actor: &str,
) -> Result<Option<String>, AgentCampaignError> {
    let handoffs = database.agent_campaign_handoffs(&facts.campaign_id).await?;
    let matching = handoffs
        .into_iter()
        .filter(|handoff| handoff.envelope.to_role == role && handoff.envelope.task == task)
        .collect::<Vec<_>>();
    let Some(latest) = matching.last() else {
        return Ok(None);
    };
    if latest.state == HandoffState::Completed {
        return Ok(None);
    }
    for handoff in &matching {
        if matches!(
            handoff.state,
            HandoffState::Created
                | HandoffState::Validated
                | HandoffState::Dispatched
                | HandoffState::Accepted
                | HandoffState::Running
        ) {
            database
                .cancel_agent_handoff(
                    &facts.campaign_id,
                    &handoff.envelope.handoff_id,
                    actor,
                    "preparation retry supersedes an unfinished handoff",
                )
                .await?;
        }
    }
    if let Some(session) = database
        .latest_agent_session(&facts.campaign_id, role)
        .await?
    {
        let current = database.agent_session(&session.session_id).await?;
        if matches!(
            current.state.as_str(),
            "PENDING" | "STARTING" | "ACTIVE" | "IDLE"
        ) {
            database
                .transition_agent_session(&current.session_id, "CANCELLED")
                .await?;
        }
        let fresh = database
            .open_agent_session(crate::db::NewAgentSession {
                campaign_id: &facts.campaign_id,
                operation_id: &facts.operation_id,
                role,
                identity_id: &current.identity_id,
                principal_id: &current.principal_id,
                role_definition_revision: crate::agent_runtime::ROLE_DEFINITION_REVISION,
                route_revision: current.route_revision,
                tool_pack: &current.tool_pack,
                provider: &current.provider,
                model: &current.model,
                state: "STARTING",
            })
            .await?;
        let fresh = database
            .transition_agent_session(&fresh.session_id, "ACTIVE")
            .await?;
        database
            .record_agent_runtime_event(
                &facts.campaign_id,
                &facts.operation_id,
                "SESSION_ACTIVATED",
                serde_json::json!({
                    "role": role,
                    "sessionId": fresh.session_id,
                    "routeRevision": fresh.route_revision,
                    "rotatedFrom": current.session_id,
                    "reason": "preparation_retry",
                }),
                actor,
            )
            .await?;
    }
    let next_attempt = matching.len().saturating_add(1);
    Ok(Some(format!("prepare-attempt-{next_attempt}")))
}

fn promote_triage_floor(outcome: &mut TriageDecision, floor: Option<ChangeRoute>) {
    if let Some(floor) = floor
        && crate::agentic::route_rank(floor) > crate::agentic::route_rank(outcome.route)
    {
        outcome.route = floor;
    }
}

async fn target_handoff_output_bound(
    database: &Database,
    role: &str,
    campaign_facts_max_output_bytes: u32,
) -> Result<u32, AgentCampaignError> {
    let view = database.agent_role_view(role).await?;
    let scheduler = database.agent_scheduler_policy().await?;
    Ok(handoff_output_bound(
        view.effective_route.max_output_tokens,
        scheduler
            .max_handoff_bytes
            .min(campaign_facts_max_output_bytes),
    ))
}

async fn dispatch_role_handoff(
    database: &Database,
    runtime: &AgentRuntime,
    lead_session: &AgentSession,
    target_session: &AgentSession,
    facts: &AgentCampaignFactsView,
    decision: &RoutingDecision,
    inputs: serde_json::Value,
    evidence_refs: Vec<EvidenceRef>,
    spec_revision: Option<u32>,
    work_graph_revision: Option<u32>,
    event_scope: Option<&str>,
    ttl: chrono::Duration,
) -> Result<String, AgentCampaignError> {
    let tool_pack_revision = facts
        .tool_pack_revisions
        .get(&target_session.role)
        .cloned()
        .ok_or_else(|| {
            AgentCampaignError::Topology(format!(
                "no frozen tool-pack revision for {}",
                target_session.role
            ))
        })?;
    let max_output_bytes =
        target_handoff_output_bound(database, &target_session.role, facts.max_output_bytes).await?;
    let task = decision.task;
    let context = lead_handoff_context(
        &format!("handoff-{}", uuid::Uuid::new_v4()),
        &format!("s2b:{}:{}", facts.campaign_id, task.as_str()),
        &role_handoff_idempotency_key(&facts.campaign_id, &decision.next_role, task, event_scope),
        lead_session,
        facts.risk,
        facts.assurance,
        &tool_pack_revision,
        facts.allowed_paths.clone(),
        facts.forbidden_paths.clone(),
        max_output_bytes,
        inputs,
        evidence_refs,
        spec_revision,
        work_graph_revision,
        None,
        std::time::Duration::from_secs(u64::try_from(ttl.num_seconds().max(1)).unwrap_or(900)),
    );
    let mut envelope = routing_handoff(decision, &context)
        .map_err(|error| AgentCampaignError::Runtime(AgentRuntimeError::Routing(error)))?
        .ok_or_else(|| {
            AgentCampaignError::Topology("a role handoff decision emitted no envelope".into())
        })?;
    envelope.to_session_id = Some(target_session.session_id.clone());
    let admission = runtime.admit_handoff(&envelope).await?;
    if admission.replayed {
        return Ok(admission.receipt.handoff_id);
    }
    database
        .transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched to the target role session",
        )
        .await?;
    database
        .transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Accepted,
            "core",
            "the target role session acknowledged the assignment",
        )
        .await?;
    database
        .transition_agent_handoff(
            &envelope.handoff_id,
            HandoffState::Running,
            "core",
            "the target role session is generating its typed output",
        )
        .await?;
    database
        .record_agent_runtime_event(
            &facts.campaign_id,
            &facts.operation_id,
            "HANDOFF_DISPATCHED",
            serde_json::json!({
                "handoffId": envelope.handoff_id,
                "fromRole": envelope.from_role,
                "toRole": envelope.to_role,
                "task": envelope.task.as_str(),
            }),
            "core",
        )
        .await?;
    Ok(envelope.handoff_id)
}

async fn record_valid_verdict<T: Serialize>(
    database: &Database,
    handoff_id: &str,
    role: &str,
    session: &AgentSession,
    schema: &str,
    output: &T,
    detail: &str,
) -> Result<(), AgentCampaignError> {
    let output = serde_json::to_string(output)
        .map_err(|_| AgentCampaignError::Topology("role output does not serialize".into()))?;
    database
        .record_role_verdict(
            handoff_id,
            role,
            &session.session_id,
            schema,
            &output,
            "VALID",
            detail,
        )
        .await?;
    Ok(())
}

async fn complete_handoff(
    database: &Database,
    handoff_id: &str,
    detail: &str,
) -> Result<(), AgentCampaignError> {
    database
        .transition_agent_handoff(handoff_id, HandoffState::Completed, "core", detail)
        .await?;
    Ok(())
}

/// Risk/assurance echo helper shared by the Core start hook and tests.
pub fn assurance_for_risk(risk: RiskClass) -> crate::agentic::Assurance {
    match risk {
        RiskClass::R0 => crate::agentic::Assurance::None,
        RiskClass::R1 => crate::agentic::Assurance::Standard,
        RiskClass::R2 => crate::agentic::Assurance::Elevated,
        RiskClass::R3 => crate::agentic::Assurance::Critical,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CampaignSupervisionRequest {
    pub trigger: SupervisionTrigger,
    pub failed_attempts: u32,
    pub repeated_repairs: u32,
    pub reviewer_blocked: u32,
    pub no_progress_percent: u32,
    pub stagnant_checkpoints: u32,
    pub risk_escalated: bool,
    pub budget_warning_percent: u32,
    pub spec_ambiguous: bool,
    pub provider_failures: u32,
    pub cancelled: bool,
    pub owner_message: bool,
    pub dedupe_key: String,
    pub evidence: Vec<EvidenceRef>,
}

impl CampaignSupervisionRequest {
    pub fn stage_transition(dedupe_key: impl Into<String>, evidence: Vec<EvidenceRef>) -> Self {
        Self {
            trigger: SupervisionTrigger::StageTransition,
            failed_attempts: 0,
            repeated_repairs: 0,
            reviewer_blocked: 0,
            no_progress_percent: 0,
            stagnant_checkpoints: 0,
            risk_escalated: false,
            budget_warning_percent: 0,
            spec_ambiguous: false,
            provider_failures: 0,
            cancelled: false,
            owner_message: false,
            dedupe_key: dedupe_key.into(),
            evidence,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignSupervisionOutcome {
    pub handoff_id: String,
    pub finding_id: String,
    pub proposal_id: Option<String>,
    pub disposition: Option<String>,
    pub applied_transition: Option<String>,
    pub requires_owner: bool,
}

/// Run one event-driven supervisor assessment through its own identity,
/// session, route and durable handoff. Core records the finding/proposal and
/// applies only the policy-permitted disposition.
pub async fn supervise_campaign_event<P: AgentProvider>(
    database: &Database,
    provider: &P,
    campaign_id: &str,
    request: CampaignSupervisionRequest,
    actor: &str,
) -> Result<Option<CampaignSupervisionOutcome>, AgentCampaignError> {
    let policy_view = database.agent_supervisor_policy_view().await?;
    let policy = &policy_view.effective_policy;
    let facts = database.agent_campaign_facts(campaign_id).await?;
    let sessions = database.agent_campaign_sessions(campaign_id).await?;
    let Some(supervisor_session) = sessions
        .iter()
        .find(|session| session.role == "operation_manager" && session.state == "ACTIVE")
    else {
        return Err(AgentCampaignError::RolesNotConfigured(
            "the supervisor policy is enabled but the Campaign has no active supervisor session"
                .into(),
        ));
    };
    let lead_session = require_active_session(&sessions, "lead")?;
    let mut event = SupervisorEvent::new(request.trigger);
    event.campaign_id = facts.campaign_id.clone();
    event.operation_id = facts.operation_id.clone();
    event.supervisor_session_id = supervisor_session.session_id.clone();
    event.failed_attempts = request.failed_attempts;
    event.repeated_repairs = request.repeated_repairs;
    event.reviewer_blocked = request.reviewer_blocked;
    event.no_progress_percent = request.no_progress_percent;
    event.stagnant_checkpoints = request.stagnant_checkpoints;
    event.risk_escalated = request.risk_escalated;
    event.budget_warning_percent = request.budget_warning_percent;
    event.spec_ambiguous = request.spec_ambiguous;
    event.provider_failures = request.provider_failures;
    event.cancelled = request.cancelled;
    event.owner_message = request.owner_message;
    event.dedupe_key = request.dedupe_key;
    if !super::supervisor::trigger_fires(policy, &event) {
        return Ok(None);
    }
    let route = frozen_route_for(database, &facts, "operation_manager").await?;
    let runtime = AgentRuntime::new(database.clone());
    let mut snapshot = RoutingSnapshot::new(&facts.campaign_id, &facts.operation_id);
    snapshot.triage_present = true;
    snapshot.supervision_requested = true;
    snapshot.stage = RoutingStage::Supervision;
    let decision = RoutingDecision::route(
        &snapshot,
        "operation_manager",
        HandoffTask::Supervise,
        "a supervisor trigger fired and only the supervisor may diagnose it",
        100,
    );
    let event_json = serde_json::json!({
        "trigger": event.trigger.as_str(),
        "failedAttempts": event.failed_attempts,
        "repeatedRepairs": event.repeated_repairs,
        "reviewerBlocked": event.reviewer_blocked,
        "noProgressPercent": event.no_progress_percent,
        "stagnantCheckpoints": event.stagnant_checkpoints,
        "riskEscalated": event.risk_escalated,
        "budgetWarningPercent": event.budget_warning_percent,
        "specAmbiguous": event.spec_ambiguous,
        "providerFailures": event.provider_failures,
        "cancelled": event.cancelled,
        "ownerMessage": event.owner_message,
        "dedupeKey": event.dedupe_key,
    });
    let ttl = chrono::Duration::seconds(i64::from(
        database.agent_scheduler_policy().await?.handoff_ttl_seconds,
    ));
    // A supervision event is identified by its trigger and dedupe key; an
    // empty dedupe key falls back to the exact event payload so distinct
    // events still get distinct durable handoffs.
    let supervision_scope = if event.dedupe_key.trim().is_empty() {
        format!(
            "supervision:{}:{}",
            event.trigger.as_str(),
            serde_json::to_string(&event_json).unwrap_or_default()
        )
    } else {
        format!(
            "supervision:{}:{}",
            event.trigger.as_str(),
            event.dedupe_key
        )
    };
    let handoff_id = dispatch_role_handoff(
        database,
        &runtime,
        lead_session,
        supervisor_session,
        &facts,
        &decision,
        event_json.clone(),
        request.evidence,
        None,
        None,
        Some(&supervision_scope),
        ttl,
    )
    .await?;
    // A replayed prepare reuses the admitted handoff. If its event/assessment
    // already exists, return that durable outcome without a second model call
    // or a duplicate event insert.
    if database
        .agent_supervision_event_json(&handoff_id)
        .await
        .is_ok()
    {
        let replay = database
            .agent_supervision_assessment_for_handoff(&handoff_id)
            .await?
            .ok_or_else(|| {
                AgentCampaignError::Topology(
                    "a supervisor event exists without a completed assessment; no blind retry"
                        .into(),
                )
            })?;
        return Ok(Some(CampaignSupervisionOutcome {
            handoff_id,
            finding_id: replay.finding_id,
            proposal_id: replay.proposal_id,
            disposition: replay.disposition,
            applied_transition: replay.applied_transition,
            requires_owner: replay.requires_owner,
        }));
    }
    database
        .record_agent_supervision_event_full(
            &handoff_id,
            &facts.campaign_id,
            &facts.operation_id,
            &supervisor_session.session_id,
            event.trigger.as_str(),
            &event_json,
        )
        .await?;
    let context = AgentCallContext::new(
        supervisor_session,
        Some(handoff_id.clone()),
        &facts.project_id,
    );
    let mut ledger = SupervisorLedger::new();
    let run = runtime
        .run_operation_manager(&route, &context, provider, &event, &mut ledger)
        .await?;
    record_valid_verdict(
        database,
        &handoff_id,
        "operation_manager",
        supervisor_session,
        "factory.supervision_finding.v1",
        &run.output,
        "supervisor output passed identity, evidence and policy validation",
    )
    .await?;
    // Persist the finding/proposal before completing the handoff. A failed
    // assessment leaves the handoff RUNNING for reconciliation and never a
    // COMPLETED supervisor handoff without a durable finding.
    database
        .record_supervisor_assessment_for_handoff(
            &event,
            &run.output,
            actor,
            Utc::now(),
            &handoff_id,
        )
        .await?;
    complete_handoff(database, &handoff_id, "supervision completed").await?;
    let mut outcome = CampaignSupervisionOutcome {
        handoff_id,
        finding_id: run.output.finding.finding_id.clone(),
        proposal_id: run
            .output
            .proposal
            .as_ref()
            .map(|proposal| proposal.proposal_id.clone()),
        disposition: None,
        applied_transition: None,
        requires_owner: false,
    };
    if let Some(proposal) = &run.output.proposal {
        outcome.requires_owner =
            super::supervisor::proposal_requires_owner(policy, proposal.decision);
        let decision_record = database
            .record_supervision_decision(
                SupervisorDecisionActor::Core,
                &proposal.proposal_id,
                "Core applied the supervisor policy to the recorded proposal",
                Utc::now(),
            )
            .await?;
        outcome.disposition = Some(decision_record.disposition.as_str().into());
        outcome.applied_transition = Some(decision_record.applied_transition);
    }
    Ok(Some(outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::HandoffState;
    use crate::agent_handoff::HandoffTask;
    use crate::agent_runtime::provider::FakeAgentProvider;
    use crate::agentic::{
        AgenticTriageModel, Assurance, PlannedWorkUnit, SpecDraftModel, SpecRequirementDraft,
        StackProfile, WorkGraphModel,
    };
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", uuid::Uuid::new_v4()))
    }

    async fn fixture(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        (path, db)
    }

    fn triage_signals() -> TriageSignals {
        TriageSignals {
            objective: "change one bounded module".into(),
            files: vec!["native/src/agent_runtime/campaign.rs".into()],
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
            request_kind: RequestKind::Change,
            route: ChangeRoute::FormalSpec,
            assurance: Assurance::Critical,
            stack: StackProfile::default(),
            files: vec!["native/src/agent_runtime/campaign.rs".into()],
            domains: Vec::new(),
            risk: "medium".into(),
            expected_work_units: Some(1),
            ambiguous: false,
            architecture_uncertainty: false,
            cross_module: false,
            public_contract: true,
            data_or_schema: false,
            security_boundary: false,
            skill_needs: Vec::new(),
            unknowns: Vec::new(),
        })
        .unwrap()
    }

    fn graph_json() -> String {
        let mut value = serde_json::to_value(WorkGraphModel {
            units: vec![PlannedWorkUnit {
                id: "unit-1".into(),
                title: "bounded change".into(),
                objective: "apply the bounded change".into(),
                depends_on: Vec::new(),
                paths: vec!["native/src/agent_runtime/campaign.rs".into()],
                acceptance: vec!["the frozen checks pass".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
        })
        .unwrap();
        value["reviewPlan"] = serde_json::json!({
            "requiredSpecializations": [
                {"specialization":"functional","rationale":"behavior","evidenceRefs":["spec:1"]},
                {"specialization":"architecture","rationale":"boundaries","evidenceRefs":["spec:1"]},
                {"specialization":"code_quality","rationale":"maintainability","evidenceRefs":["spec:1"]},
                {"specialization":"security","rationale":"security","evidenceRefs":["spec:1"]},
                {"specialization":"testing","rationale":"tests","evidenceRefs":["spec:1"]},
                {"specialization":"operability","rationale":"runtime","evidenceRefs":["spec:1"]}
            ],
            "requestedMode":"INDEPENDENT"
        });
        serde_json::to_string(&value).unwrap()
    }

    fn spec_json() -> String {
        serde_json::to_string(&SpecDraftModel {
            summary: "bounded change".into(),
            requirements: vec![SpecRequirementDraft {
                statement: "the module MUST prepare a campaign".into(),
                work_unit_id: "unit-1".into(),
                acceptance: vec!["preparation succeeds".into()],
                negative: vec!["an invalid route is rejected".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
        })
        .unwrap()
    }

    fn provider() -> FakeAgentProvider {
        FakeAgentProvider::new()
            .respond("fake-triage", "triage-model", triage_json())
            .respond("fake-planner", "planner-model", graph_json())
            .respond("fake-spec", "spec-model", spec_json())
    }

    async fn set_role_retries(db: &Database, role: &str, max_retries: u32) {
        let view = db.agent_role_view(role).await.unwrap();
        let route = &view.effective_route;
        let input = crate::agent_roles::AgentRoleRouteInput {
            enabled: route.enabled,
            provider: route.provider.clone(),
            model: route.model.clone(),
            base_url: route.base_url.clone(),
            thinking: route.thinking,
            max_input_tokens: route.max_input_tokens,
            max_output_tokens: route.max_output_tokens,
            timeout_seconds: route.timeout_seconds,
            max_retries,
            max_concurrency: route.max_concurrency,
            fallback_policy: route.fallback_policy,
            fallback: route.fallback.clone(),
        };
        db.update_agent_role_route(role, view.revision, &input, "test-owner")
            .await
            .unwrap();
    }

    struct InvalidTriageProvider {
        inner: FakeAgentProvider,
        triage_calls: std::sync::atomic::AtomicUsize,
        fail_always: bool,
    }

    impl InvalidTriageProvider {
        fn once_then_valid() -> Self {
            Self {
                inner: provider(),
                triage_calls: std::sync::atomic::AtomicUsize::new(0),
                fail_always: false,
            }
        }

        fn always_invalid() -> Self {
            Self {
                inner: provider(),
                triage_calls: std::sync::atomic::AtomicUsize::new(0),
                fail_always: true,
            }
        }
    }

    impl crate::agent_runtime::provider::AgentProvider for InvalidTriageProvider {
        fn complete(
            &self,
            request: crate::agent_runtime::provider::AgentProviderRequest,
        ) -> impl std::future::Future<
            Output = Result<
                crate::agent_runtime::provider::AgentProviderResponse,
                crate::agent_runtime::provider::AgentProviderError,
            >,
        > + Send {
            let is_triage = request.model == "triage-model";
            let triage_index = if is_triage {
                self.triage_calls
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            } else {
                0
            };
            let invalid = is_triage && (self.fail_always || triage_index == 0);
            let inner = &self.inner;
            async move {
                if invalid {
                    return Ok(crate::agent_runtime::provider::AgentProviderResponse {
                        content: "{\"invalid\":true}".into(),
                        provider: request.provider,
                        model: request.model,
                        input_tokens: 1,
                        output_tokens: 1,
                        cost_micros: 0,
                        latency_ms: 0,
                        usage_known: true,
                    });
                }
                inner.complete(request).await
            }
        }
    }

    async fn triage_envelope(
        db: &Database,
        topology: &FrozenAgentTopology,
        key: &str,
    ) -> crate::agent_handoff::HandoffEnvelope {
        let lead = topology
            .sessions
            .iter()
            .find(|session| session.role == "lead")
            .unwrap();
        let triage = topology
            .sessions
            .iter()
            .find(|session| session.role == "triage")
            .unwrap();
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let snapshot = RoutingSnapshot::new("campaign-1", "campaign-1");
        let decision = RoutingDecision::route(
            &snapshot,
            "triage",
            HandoffTask::Triage,
            "classification is not yet recorded",
            100,
        );
        let context = lead_handoff_context(
            &format!("handoff-{key}"),
            &format!("correlation-{key}"),
            key,
            lead,
            facts.risk,
            facts.assurance,
            facts.tool_pack_revisions.get("triage").unwrap(),
            facts.allowed_paths.clone(),
            facts.forbidden_paths.clone(),
            facts.max_output_bytes,
            serde_json::json!({"objective": "bounded"}),
            Vec::new(),
            None,
            None,
            None,
            std::time::Duration::from_secs(900),
        );
        let mut envelope = routing_handoff(&decision, &context).unwrap().unwrap();
        envelope.to_session_id = Some(triage.session_id.clone());
        envelope
    }

    #[tokio::test]
    async fn scheduler_claims_a_validated_handoff_and_reports_no_more_work() {
        let (path, db) = fixture("factory-agent-campaign-scheduler").await;
        let topology = ready_campaign(&db).await;
        let envelope = triage_envelope(&db, &topology, "scheduler:1").await;
        db.admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
            .unwrap();
        let claimed = db
            .claim_next_agent_handoff("campaign-1", "core")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claimed.state, HandoffState::Dispatched);
        assert!(
            db.claim_next_agent_handoff("campaign-1", "core")
                .await
                .unwrap()
                .is_none()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn persisted_max_open_handoffs_applies_backpressure() {
        let (path, db) = fixture("factory-agent-campaign-backpressure").await;
        let topology = ready_campaign(&db).await;
        db.seed_agent_scheduler_policy_fixture(1).await.unwrap();
        let first = triage_envelope(&db, &topology, "backpressure:1").await;
        db.admit_agent_handoff(&first, Utc::now(), "core")
            .await
            .unwrap();
        let mut second = triage_envelope(&db, &topology, "backpressure:2").await;
        second.handoff_id = "handoff-backpressure-2".into();
        second.correlation_id = "correlation-backpressure-2".into();
        let error = db
            .admit_agent_handoff(&second, Utc::now(), "core")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            crate::db::Error::RateLimited(ref detail) if detail.contains("AGENT_HANDOFF_BACKPRESSURE")
        ));
        let _ = std::fs::remove_file(path);
    }

    async fn ready_campaign(db: &Database) -> FrozenAgentTopology {
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap()
    }

    #[test]
    fn handoff_output_bound_respects_target_route_tokens_and_policy_cap() {
        assert_eq!(handoff_output_bound(32_768, 262_144), 131_072);
        assert_eq!(handoff_output_bound(32_768, 65_536), 65_536);
        assert_eq!(handoff_output_bound(8_192, 262_144), 32_768);
    }

    #[tokio::test]
    async fn campaign_preparation_uses_the_target_role_output_bound_not_the_campaign_cap() {
        let (path, db) = fixture("factory-agent-campaign-role-bound").await;
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 262_144,
        })
        .await
        .unwrap();
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let expected = target_handoff_output_bound(&db, "triage", facts.max_output_bytes)
            .await
            .unwrap();
        assert!(expected < facts.max_output_bytes);
        let provider = provider();
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .expect("triage handoff uses the route-derived bound below the campaign cap");
        assert_eq!(preparation.handoff_ids.len(), 3);
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        let triage = handoffs
            .iter()
            .find(|handoff| handoff.envelope.to_role == "triage")
            .expect("triage handoff");
        assert_eq!(triage.envelope.constraints.max_output_bytes, expected);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_preparation_applies_the_core_route_floor_before_lead_routing() {
        let (path, db) = fixture("factory-agent-campaign-route-floor").await;
        ready_campaign(&db).await;
        let mut signals = triage_signals();
        signals.public_contract = false;
        signals.files = vec!["src/lib.rs".into()];
        let mut model: AgenticTriageModel = serde_json::from_str(&triage_json()).unwrap();
        model.route = ChangeRoute::Direct;
        model.public_contract = false;
        model.files = signals.files.clone();
        let provider = FakeAgentProvider::new()
            .respond(
                "fake-triage",
                "triage-model",
                serde_json::to_string(&model).unwrap(),
            )
            .respond("fake-planner", "planner-model", graph_json());
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: signals,
                spec_required: false,
                route_floor: Some(ChangeRoute::Delegated),
                actor: "owner",
            },
        )
        .await
        .expect("a DELEGATED planning floor must route to the Planner, not to the implementer");
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(preparation.work_graph_revision, 1);
        assert_eq!(preparation.handoff_ids.len(), 2);
        assert_eq!(
            provider.models_used(),
            vec!["triage-model", "planner-model"],
            "the triage output is raised to the Core Delegated floor before routing"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn preparation_resumes_from_a_completed_triage_verdict() {
        let (path, db) = fixture("factory-agent-campaign-resume-triage").await;
        let topology = ready_campaign(&db).await;
        let lead_session = topology
            .sessions
            .iter()
            .find(|session| session.role == "lead")
            .unwrap();
        let triage_session = topology
            .sessions
            .iter()
            .find(|session| session.role == "triage")
            .unwrap();
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let snapshot = RoutingSnapshot::new("campaign-1", "campaign-1");
        let decision = RoutingDecision::route(
            &snapshot,
            "triage",
            HandoffTask::Triage,
            "classification is not yet recorded",
            100,
        );
        let runtime = AgentRuntime::new(db.clone());
        let mut signals = triage_signals();
        signals.public_contract = false;
        signals.files = vec!["src/lib.rs".into()];
        db.record_agent_routing_facts("campaign-1", &signals, &snapshot)
            .await
            .unwrap();
        let handoff_id = dispatch_role_handoff(
            &db,
            &runtime,
            lead_session,
            triage_session,
            &facts,
            &decision,
            serde_json::json!({"objective": "change one bounded module", "signals": signals}),
            Vec::new(),
            None,
            None,
            None,
            chrono::Duration::seconds(900),
        )
        .await
        .unwrap();
        let mut model: AgenticTriageModel = serde_json::from_str(&triage_json()).unwrap();
        model.route = ChangeRoute::Direct;
        model.public_contract = false;
        model.files = signals.files.clone();
        record_valid_verdict(
            &db,
            &handoff_id,
            "triage",
            triage_session,
            "factory.triage_decision.v1",
            &model,
            "valid triage result",
        )
        .await
        .unwrap();
        complete_handoff(&db, &handoff_id, "triage completed")
            .await
            .unwrap();
        let provider =
            FakeAgentProvider::new().respond("fake-planner", "planner-model", graph_json());
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: signals,
                spec_required: false,
                route_floor: Some(ChangeRoute::Delegated),
                actor: "owner",
            },
        )
        .await
        .expect("a completed triage verdict resumes into Planner without another triage call");
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(preparation.work_graph_revision, 1);
        assert_eq!(preparation.handoff_ids.len(), 2);
        assert_eq!(preparation.handoff_ids[0], handoff_id);
        assert_eq!(
            provider.models_used(),
            vec!["planner-model"],
            "the durable triage verdict is reused"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn direct_route_preparation_reuses_a_prefrozen_planning_work_graph() {
        let (path, db) = fixture("factory-agent-campaign-direct-prefrozen").await;
        let topology = ready_campaign(&db).await;
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let planner_model =
            serde_json::from_str::<crate::agentic::PlannerWorkGraphModel>(&graph_json()).unwrap();
        let graph =
            crate::agentic::validate_work_graph(&planner_model.graph(), &facts.allowed_paths)
                .unwrap();
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let mut triage_model: AgenticTriageModel = serde_json::from_str(&triage_json()).unwrap();
        triage_model.route = ChangeRoute::Direct;
        triage_model.assurance = Assurance::Standard;
        triage_model.public_contract = false;
        let mut signals = triage_signals();
        signals.public_contract = false;
        signals.risk = "low".into();
        let provider = FakeAgentProvider::new().respond(
            "fake-triage",
            "triage-model",
            serde_json::to_string(&triage_model).unwrap(),
        );
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: signals,
                spec_required: false,
                route_floor: Some(ChangeRoute::Direct),
                actor: "owner",
            },
        )
        .await
        .expect("a Direct route reuses the validated planning WorkGraph without a Planner call");
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(preparation.work_graph_revision, 1);
        assert_eq!(preparation.handoff_ids.len(), 1);
        assert_eq!(
            provider.models_used(),
            vec!["triage-model"],
            "the pre-frozen Direct WorkGraph must not call Planner or Spec Manager"
        );
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        assert!(handoffs.iter().any(|handoff| {
            handoff.envelope.to_role == "triage" && handoff.state == HandoffState::Completed
        }));
        assert!(
            !handoffs
                .iter()
                .any(|handoff| handoff.envelope.to_role == "planner")
        );
        assert!(
            topology
                .sessions
                .iter()
                .any(|session| session.role == "planner" && session.state == "ACTIVE")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn preparation_retry_rotates_an_unfinished_role_handoff_and_session() {
        let (path, db) = fixture("factory-agent-campaign-retry-rotate").await;
        ready_campaign(&db).await;
        let first = FakeAgentProvider::new()
            .respond("fake-triage", "triage-model", triage_json())
            .fail(
                "fake-planner",
                "planner-model",
                "transient provider transport failure",
            );
        let error = prepare_campaign_roles(
            &db,
            &first,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, AgentCampaignError::Runtime(_)),
            "the first preparation fails at the planner call: {error:?}"
        );
        let old_sessions = db.agent_campaign_sessions("campaign-1").await.unwrap();
        let old_triage = old_sessions
            .iter()
            .find(|session| session.role == "triage")
            .unwrap()
            .clone();
        let old_planner = old_sessions
            .iter()
            .find(|session| session.role == "planner")
            .unwrap()
            .clone();
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        let failed_planner_handoff = handoffs
            .iter()
            .find(|handoff| handoff.envelope.task == HandoffTask::Plan)
            .unwrap()
            .envelope
            .handoff_id
            .clone();
        assert_eq!(
            handoffs
                .iter()
                .find(|handoff| handoff.envelope.task == HandoffTask::Plan)
                .unwrap()
                .state,
            HandoffState::Cancelled,
            "a terminal preparation failure closes the unfinished handoff instead of leaving it RUNNING"
        );

        let second = provider();
        let preparation = prepare_campaign_roles(
            &db,
            &second,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .expect("a retry closes the unfinished attempt and completes preparation");
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(
            second.models_used(),
            vec!["planner-model", "spec-model"],
            "the completed triage verdict is reused on retry"
        );

        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        let cancelled = handoffs
            .iter()
            .find(|handoff| handoff.envelope.handoff_id == failed_planner_handoff)
            .unwrap();
        assert_eq!(cancelled.state, HandoffState::Cancelled);
        let planner_handoffs = handoffs
            .iter()
            .filter(|handoff| handoff.envelope.task == HandoffTask::Plan)
            .collect::<Vec<_>>();
        assert_eq!(planner_handoffs.len(), 2);
        assert_eq!(planner_handoffs[1].state, HandoffState::Completed);
        assert_ne!(
            planner_handoffs[1].envelope.idempotency_key,
            planner_handoffs[0].envelope.idempotency_key
        );

        let sessions = db.agent_campaign_sessions("campaign-1").await.unwrap();
        assert_eq!(
            sessions
                .iter()
                .filter(|session| session.role == "triage")
                .count(),
            1,
            "the completed triage session is preserved"
        );
        assert_eq!(
            sessions
                .iter()
                .find(|session| session.session_id == old_triage.session_id)
                .unwrap()
                .state,
            "ACTIVE"
        );
        assert_eq!(
            sessions
                .iter()
                .find(|session| session.session_id == old_planner.session_id)
                .unwrap()
                .state,
            "CANCELLED"
        );
        let new_planner = sessions
            .iter()
            .filter(|session| session.role == "planner")
            .max_by(|left, right| left.created_at.cmp(&right.created_at))
            .unwrap();
        assert_ne!(new_planner.session_id, old_planner.session_id);
        assert_eq!(new_planner.state, "ACTIVE");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn invalid_structured_output_is_retried_automatically_without_operator_click() {
        let (path, db) = fixture("factory-agent-campaign-auto-retry").await;
        set_role_retries(&db, "triage", 2).await;
        ready_campaign(&db).await;
        let provider = InvalidTriageProvider::once_then_valid();
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .expect("one invalid structured output is retried automatically");
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(
            provider
                .triage_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            2
        );
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        let triage_handoffs = handoffs
            .iter()
            .filter(|handoff| handoff.envelope.to_role == "triage")
            .collect::<Vec<_>>();
        assert_eq!(triage_handoffs.len(), 2);
        assert_eq!(triage_handoffs[0].state, HandoffState::Cancelled);
        assert_eq!(triage_handoffs[1].state, HandoffState::Completed);
        assert_ne!(
            triage_handoffs[0].envelope.idempotency_key,
            triage_handoffs[1].envelope.idempotency_key
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn persistent_invalid_output_exhausts_route_retries_and_closes_handoffs() {
        let (path, db) = fixture("factory-agent-campaign-auto-retry-exhausted").await;
        set_role_retries(&db, "triage", 2).await;
        ready_campaign(&db).await;
        let budget = db
            .agent_role_view("triage")
            .await
            .unwrap()
            .effective_route
            .max_retries;
        let provider = InvalidTriageProvider::always_invalid();
        let error = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        assert_eq!(
            provider
                .triage_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            usize::try_from(budget + 1).unwrap()
        );
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        assert!(!handoffs.is_empty());
        assert!(
            handoffs
                .iter()
                .all(|handoff| handoff.state == HandoffState::Cancelled),
            "exhausted preparation leaves no unfinished handoff"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn idempotent_topology_freeze_reactivates_idle_role_sessions() {
        let (path, db) = fixture("factory-agent-campaign-reactivate").await;
        let topology = ready_campaign(&db).await;
        for session in &topology.sessions {
            db.transition_agent_session(&session.session_id, "IDLE")
                .await
                .unwrap();
        }
        let refrozen = db
            .freeze_agent_campaign_topology(FreezeAgentCampaign {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                required_roles: &PREPARATION_ROLES,
                strict: true,
                actor: "owner",
                max_output_bytes: 65_536,
            })
            .await
            .unwrap();
        assert_eq!(refrozen.sessions.len(), topology.sessions.len());
        assert!(
            refrozen
                .sessions
                .iter()
                .all(|session| session.state == "ACTIVE"),
            "an idempotent re-freeze reactivates reconciled idle sessions"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_preparation_uses_triage_lead_planner_and_spec_with_distinct_models() {
        let (path, db) = fixture("factory-agent-campaign-prepare").await;
        ready_campaign(&db).await;
        let provider = provider();
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap();
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(preparation.work_graph_revision, 1);
        assert_eq!(preparation.spec_revision, Some(1));
        assert!(!preparation.replayed);
        assert_eq!(preparation.handoff_ids.len(), 3);

        let models = provider.models_used();
        assert_eq!(
            models,
            vec!["triage-model", "planner-model", "spec-model"],
            "the Lead routing is deterministic and must not make a model call"
        );
        let sessions = db.agent_campaign_sessions("campaign-1").await.unwrap();
        for role in PREPARATION_ROLES {
            assert!(
                sessions
                    .iter()
                    .any(|session| session.role == role && session.state == "ACTIVE"),
                "missing active {role} session"
            );
        }
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        assert_eq!(
            facts.route_revisions.len(),
            crate::agent_roles::SEEDED_ROLES.len()
        );
        assert_eq!(
            facts.tool_pack_revisions.len(),
            crate::agent_roles::SEEDED_ROLES.len()
        );
        assert!(!facts.forbidden_paths.is_empty());
        assert!(facts.runtime_policy_revision > 0);
        assert_eq!(
            db.agent_campaign_runtime_state("campaign-1")
                .await
                .unwrap()
                .stage,
            "IMPLEMENTATION"
        );
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        assert_eq!(handoffs.len(), 3);
        assert!(
            handoffs
                .iter()
                .all(|handoff| handoff.state == HandoffState::Completed)
        );
        let replay = db
            .replay_agent_handoff("campaign-1", &preparation.handoff_ids[0])
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.state, HandoffState::Completed);
        assert_eq!(provider.calls().len(), 3);
        let verdicts = preparation
            .handoff_ids
            .iter()
            .map(|handoff_id| db.role_verdict(handoff_id))
            .collect::<Vec<_>>();
        for verdict in verdicts {
            assert_eq!(verdict.await.unwrap().validation, "VALID");
        }
        // Negative evidence: this Campaign never invoked the bounded Lead
        // assessment or the legacy planning-artifact path.
        let (lead_assessments, planning_artifacts) = db.agent_legacy_path_counts().await.unwrap();
        assert_eq!(lead_assessments, 0);
        assert_eq!(planning_artifacts, 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_prepared_campaign_is_replayed_without_a_second_model_call() {
        let (path, db) = fixture("factory-agent-campaign-replay").await;
        ready_campaign(&db).await;
        let provider = provider();
        let config = CampaignPreparationConfig {
            campaign_id: "campaign-1",
            objective: "change one bounded module",
            triage_signals: triage_signals(),
            spec_required: true,
            route_floor: None,
            actor: "owner",
        };
        prepare_campaign_roles(&db, &provider, &config)
            .await
            .unwrap();
        let calls = provider.calls().len();
        let replay = prepare_campaign_roles(&db, &provider, &config)
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(provider.calls().len(), calls);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn an_unconfigured_route_fails_closed_before_any_provider_call() {
        let (path, db) = fixture("factory-agent-campaign-blocked").await;
        // Disable the planner route; the freeze is strict and must fail.
        let view = db.agent_role_view("planner").await.unwrap();
        let mut input = crate::agent_roles::AgentRoleRouteInput {
            enabled: false,
            provider: view.effective_route.provider.clone(),
            model: view.effective_route.model.clone(),
            base_url: view.effective_route.base_url.clone(),
            thinking: view.effective_route.thinking,
            max_input_tokens: view.effective_route.max_input_tokens,
            max_output_tokens: view.effective_route.max_output_tokens,
            timeout_seconds: view.effective_route.timeout_seconds,
            max_retries: view.effective_route.max_retries,
            max_concurrency: view.effective_route.max_concurrency,
            fallback_policy: view.effective_route.fallback_policy,
            fallback: view.effective_route.fallback.clone(),
        };
        input.enabled = false;
        db.update_agent_role_route("planner", view.revision, &input, "owner")
            .await
            .unwrap();
        let error = db
            .freeze_agent_campaign_topology(FreezeAgentCampaign {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                required_roles: &PREPARATION_ROLES,
                strict: true,
                actor: "owner",
                max_output_bytes: 65_536,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::db::Error::Forbidden(ref detail) if detail.contains("AGENT_ROLES_NOT_CONFIGURED"))
        );
        let provider = provider();
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn reconciliation_expires_an_ambiguous_dispatch_without_retrying_it() {
        let (path, db) = fixture("factory-agent-campaign-reconcile").await;
        let topology = ready_campaign(&db).await;
        db.record_agent_routing_facts(
            "campaign-1",
            &triage_signals(),
            &RoutingSnapshot::new("campaign-1", "campaign-1"),
        )
        .await
        .unwrap();
        let lead_session = topology
            .sessions
            .iter()
            .find(|session| session.role == "lead")
            .unwrap();
        let triage_session = topology
            .sessions
            .iter()
            .find(|session| session.role == "triage")
            .unwrap();
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let snapshot = RoutingSnapshot::new("campaign-1", "campaign-1");
        let decision = RoutingDecision::route(
            &snapshot,
            "triage",
            HandoffTask::Triage,
            "classification is not yet recorded",
            100,
        );
        let runtime = AgentRuntime::new(db.clone());
        let handoff_id = dispatch_role_handoff(
            &db,
            &runtime,
            lead_session,
            triage_session,
            &facts,
            &decision,
            serde_json::json!({"objective": "bounded"}),
            Vec::new(),
            None,
            None,
            None,
            chrono::Duration::seconds(900),
        )
        .await
        .unwrap();
        let validated = triage_envelope(&db, &topology, "validated-expiry").await;
        db.admit_agent_handoff(&validated, Utc::now(), "core")
            .await
            .unwrap();
        let summary = db
            .reconcile_agent_runtime(chrono::Utc::now() + chrono::Duration::hours(1))
            .await
            .unwrap();
        assert!(summary.expired_handoffs >= 2);
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Expired);
        assert_eq!(
            db.agent_handoff(&validated.handoff_id).await.unwrap().state,
            HandoffState::Expired
        );
        let events = db.agent_runtime_events("campaign-1").await.unwrap();
        assert!(events.iter().any(|event| {
            event.kind == "AMBIGUOUS_DISPATCH_EXPIRED"
                && event.detail_json.contains("\"retried\":false")
        }));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_cancellation_cancels_sessions_and_fences_leases() {
        let (path, db) = fixture("factory-agent-campaign-cancel").await;
        let topology = ready_campaign(&db).await;
        db.seed_agent_role_route_fixture("implementer", "fake-implementer", "implementer-model")
            .await
            .unwrap();
        let identity = "implementer:project-1";
        let principal = "identity:implementer:project-1";
        db.provision_agent_principal("implementer", identity, principal, "owner")
            .await
            .unwrap();
        let implementer = db
            .open_agent_session(crate::db::NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                role: "implementer",
                identity_id: identity,
                principal_id: principal,
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "repository-write",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let lease = db
            .create_agent_lease(crate::db::NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: principal,
                paths: &["native/src".to_string()],
                ttl_secs: 900,
                actor: "owner",
            })
            .await
            .unwrap();
        let cancelled = db
            .cancel_agent_campaign_runtime("campaign-1", "owner", "operator cancelled")
            .await
            .unwrap();
        assert!(cancelled >= 1);
        let lease = db.agent_lease(&lease.lease_id).await.unwrap();
        assert_eq!(lease.state, "FENCED");
        for session in db.agent_campaign_sessions("campaign-1").await.unwrap() {
            assert_eq!(session.state, "CANCELLED", "{}", session.role);
        }
        assert!(
            topology
                .sessions
                .iter()
                .all(|session| session.state == "ACTIVE")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn startup_reconciliation_fails_an_unconfirmed_starting_session() {
        let (path, db) = fixture("factory-agent-campaign-starting").await;
        ready_campaign(&db).await;
        db.seed_agent_role_route_fixture("implementer", "fake-implementer", "implementer-model")
            .await
            .unwrap();
        let identity = "implementer:project-1";
        let principal = "identity:implementer:project-1";
        db.provision_agent_principal("implementer", identity, principal, "owner")
            .await
            .unwrap();
        let session = db
            .open_agent_session(crate::db::NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                role: "implementer",
                identity_id: identity,
                principal_id: principal,
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "repository-write",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "STARTING",
            })
            .await
            .unwrap();
        let summary = db
            .reconcile_agent_runtime(chrono::Utc::now())
            .await
            .unwrap();
        assert!(summary.failed_sessions >= 1);
        assert_eq!(
            db.agent_session(&session.session_id).await.unwrap().state,
            "FAILED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn an_active_campaign_rejects_a_newer_route_revision() {
        let (path, db) = fixture("factory-agent-campaign-stale-route").await;
        ready_campaign(&db).await;
        let view = db.agent_role_view("planner").await.unwrap();
        let input = crate::agent_roles::AgentRoleRouteInput {
            enabled: true,
            provider: view.effective_route.provider.clone(),
            model: view.effective_route.model.clone(),
            base_url: view.effective_route.base_url.clone(),
            thinking: view.effective_route.thinking,
            max_input_tokens: view.effective_route.max_input_tokens,
            max_output_tokens: view.effective_route.max_output_tokens,
            timeout_seconds: view.effective_route.timeout_seconds,
            max_retries: view.effective_route.max_retries,
            max_concurrency: view.effective_route.max_concurrency,
            fallback_policy: view.effective_route.fallback_policy,
            fallback: view.effective_route.fallback.clone(),
        };
        db.update_agent_role_route("planner", view.revision, &input, "owner")
            .await
            .unwrap();
        let provider = provider();
        let error = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            AgentCampaignError::Topology(ref detail) if detail.contains("ROLE_ROUTE_STALE")
        ));
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_terminal_campaign_does_not_freeze_facts_or_sessions() {
        let (path, db) = fixture("factory-agent-campaign-terminal-freeze").await;
        db.set_agent_campaign_status_fixture("CANCELLED")
            .await
            .unwrap();
        let error = freeze_campaign_from_core(&db, "campaign-1", "core-start")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            AgentCampaignError::Database(crate::db::Error::Forbidden(ref detail))
                if detail.contains("AGENT_CAMPAIGN_NOT_AUTHORIZED")
        ));
        assert!(db.agent_campaign_facts("campaign-1").await.is_err());
        assert!(
            db.agent_campaign_sessions("campaign-1")
                .await
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn malformed_project_forbidden_paths_fail_closed() {
        let (path, db) = fixture("factory-agent-campaign-invalid-forbidden").await;
        db.set_project_forbidden_paths_fixture("not-json")
            .await
            .unwrap();
        let error = db
            .freeze_agent_campaign_topology(FreezeAgentCampaign {
                campaign_id: "campaign-1",
                operation_id: "campaign-1",
                required_roles: &PREPARATION_ROLES,
                strict: true,
                actor: "owner",
                max_output_bytes: 65_536,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            crate::db::Error::Validation(ref detail)
                if detail.contains("forbidden paths")
        ));
        assert!(db.agent_campaign_facts("campaign-1").await.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn preparation_requires_an_authorized_campaign_and_inference_authorization() {
        let (path, db) = fixture("factory-agent-campaign-gate").await;
        ready_campaign(&db).await;
        let provider = provider();
        let config = CampaignPreparationConfig {
            campaign_id: "campaign-1",
            objective: "change one bounded module",
            triage_signals: triage_signals(),
            spec_required: true,
            route_floor: None,
            actor: "owner",
        };
        for status in ["BLOCKED_AUTHORIZATION", "CANCELLED"] {
            db.set_agent_campaign_status_fixture(status).await.unwrap();
            let error = prepare_campaign_roles(&db, &provider, &config)
                .await
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    AgentCampaignError::Database(crate::db::Error::Forbidden(ref detail))
                        if detail.contains("AGENT_CAMPAIGN_NOT_AUTHORIZED")
                ),
                "{status}: {error}"
            );
            assert!(provider.calls().is_empty());
        }
        db.set_agent_campaign_status_fixture("AUTHORIZED")
            .await
            .unwrap();
        db.set_agent_campaign_inference_mode_fixture("V2")
            .await
            .unwrap();
        let error = prepare_campaign_roles(&db, &provider, &config)
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                AgentCampaignError::Database(crate::db::Error::Forbidden(ref detail))
                    if detail.contains("AGENT_INFERENCE_AUTHORIZATION_REQUIRED")
            ),
            "{error}"
        );
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn lead_misattribution_uses_the_frozen_project_id() {
        let (path, db) = fixture("factory-agent-campaign-lead-project").await;
        let topology = ready_campaign(&db).await;
        let facts = db.agent_campaign_facts("campaign-1").await.unwrap();
        let lead = topology
            .sessions
            .iter()
            .find(|session| session.role == "lead")
            .unwrap();
        let lead_route = frozen_route_for(&db, &facts, "lead").await.unwrap();
        let provider = FakeAgentProvider::new().respond(
            "fake-lead",
            "lead-model",
            serde_json::to_string(&RoutingDecision::route(
                &RoutingSnapshot::new("campaign-1", "campaign-1"),
                "triage",
                HandoffTask::Triage,
                "ambiguous classification",
                50,
            ))
            .unwrap(),
        );
        let runtime = AgentRuntime::new(db.clone());
        let mut snapshot = RoutingSnapshot::new("campaign-1", "campaign-1");
        snapshot.triage_ambiguous = true;
        lead_decision(
            &db,
            &runtime,
            &provider,
            &lead_route,
            lead,
            &facts.project_id,
            &snapshot,
        )
        .await
        .unwrap();
        let calls = provider.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].project_id, "project-1");
        assert_eq!(calls[0].campaign_id, "campaign-1");
        let _ = std::fs::remove_file(path);
    }

    fn supervisor_output(
        session_id: &str,
        finding_id: &str,
        proposal_id: &str,
    ) -> crate::agent_runtime::supervisor::SupervisorModelOutput {
        let evidence = vec![crate::agent_runtime::supervisor::SupervisionEvidence {
            r#ref: "runtime-event-1".into(),
            sha256: "a".repeat(64),
        }];
        crate::agent_runtime::supervisor::SupervisorModelOutput {
            finding: crate::agent_runtime::supervisor::SupervisionFinding {
                schema: crate::agent_runtime::supervisor::SUPERVISION_FINDING_SCHEMA.into(),
                finding_id: finding_id.into(),
                campaign_id: "campaign-1".into(),
                operation_id: "campaign-1".into(),
                supervisor_session_id: session_id.into(),
                trigger: SupervisionTrigger::StageTransition,
                category: crate::agent_runtime::supervisor::SupervisionCategory::Direction,
                severity: crate::agent_runtime::supervisor::SupervisionSeverity::Info,
                summary: "the Campaign advanced".into(),
                evidence_refs: evidence.clone(),
                observed_metrics: serde_json::json!({"stage": "IMPLEMENTATION"}),
                hypothesis: "no intervention is required".into(),
                confidence: 80,
                proposed_intervention_id: Some(proposal_id.into()),
                created_at: Utc::now().to_rfc3339(),
            },
            proposal: Some(crate::agent_runtime::supervisor::InterventionProposal {
                schema: crate::agent_runtime::supervisor::INTERVENTION_PROPOSAL_SCHEMA.into(),
                proposal_id: proposal_id.into(),
                finding_id: finding_id.into(),
                decision: crate::agent_runtime::supervisor::InterventionDecision::Pause,
                target_role: "lead".into(),
                reason: "pause new dispatch".into(),
                expected_effect: "preserve state".into(),
                risk: RiskClass::R1,
                requires_owner: false,
                evidence_refs: evidence,
                expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
                idempotency_key: format!("{proposal_id}-key"),
                created_at: Utc::now().to_rfc3339(),
            }),
        }
    }

    async fn enable_supervisor_policy(db: &Database, max_interventions: u32) {
        db.seed_agent_supervisor_policy_fixture(&crate::agent_roles::AgentSupervisorPolicy {
            triggers: crate::agent_roles::AgentSupervisorTriggers {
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
            max_interventions_per_campaign: max_interventions,
            intervention_mode: crate::agent_roles::SupervisorInterventionMode::ProposalOnly,
            cooldown_seconds: 0,
            escalate_to_owner: true,
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn enabled_supervisor_policy_staffs_a_supervisor_session() {
        let (path, db) = fixture("factory-agent-campaign-supervisor-staff").await;
        enable_supervisor_policy(&db, 3).await;
        let policy = db.agent_supervisor_policy_view().await.unwrap();
        let roles = preparation_roles(&policy.effective_policy);
        assert!(roles.contains(&"operation_manager"));
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &roles,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        assert!(
            db.agent_campaign_sessions("campaign-1")
                .await
                .unwrap()
                .iter()
                .any(|session| session.role == "operation_manager" && session.state == "ACTIVE")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_failed_supervisor_assessment_leaves_the_handoff_incomplete() {
        let (path, db) = fixture("factory-agent-campaign-supervisor-failure").await;
        enable_supervisor_policy(&db, 1).await;
        let policy = db.agent_supervisor_policy_view().await.unwrap();
        let roles = preparation_roles(&policy.effective_policy);
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &roles,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let supervisor = db
            .agent_campaign_sessions("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|session| session.role == "operation_manager")
            .unwrap();
        let mut first_event = SupervisorEvent::new(SupervisionTrigger::StageTransition);
        first_event.campaign_id = "campaign-1".into();
        first_event.operation_id = "campaign-1".into();
        first_event.supervisor_session_id = supervisor.session_id.clone();
        first_event.dedupe_key = "seed-intervention".into();
        db.record_supervisor_assessment(
            &first_event,
            &supervisor_output(&supervisor.session_id, "finding-seed", "proposal-seed"),
            "owner",
            Utc::now(),
        )
        .await
        .unwrap();
        let provider = FakeAgentProvider::new().respond(
            "fake-supervisor",
            "supervisor-model",
            serde_json::to_string(&supervisor_output(
                &supervisor.session_id,
                "finding-second",
                "proposal-second",
            ))
            .unwrap(),
        );
        let error = supervise_campaign_event(
            &db,
            &provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition(
                "stage:failure",
                vec![EvidenceRef {
                    r#ref: "runtime-event-1".into(),
                    sha256: "a".repeat(64),
                }],
            ),
            "owner",
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            AgentCampaignError::Database(crate::db::Error::Forbidden(ref detail))
                if detail.contains("intervention")
        ));
        let handoff = db
            .agent_campaign_handoffs("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|handoff| handoff.envelope.task == HandoffTask::Supervise)
            .unwrap();
        assert_ne!(handoff.state, HandoffState::Completed);
        let records = db.agent_campaign_supervision("campaign-1").await.unwrap();
        assert_eq!(records.findings.len(), 1, "no second finding was recorded");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn concurrent_preparation_runs_one_paid_path_and_one_replay() {
        let (path, db) = fixture("factory-agent-campaign-concurrent").await;
        ready_campaign(&db).await;
        let provider = provider();
        let config = CampaignPreparationConfig {
            campaign_id: "campaign-1",
            objective: "change one bounded module",
            triage_signals: triage_signals(),
            spec_required: true,
            route_floor: None,
            actor: "owner",
        };
        let (left, right) = tokio::join!(
            prepare_campaign_roles(&db, &provider, &config),
            prepare_campaign_roles(&db, &provider, &config)
        );
        let left = left.unwrap();
        let right = right.unwrap();
        assert_ne!(left.replayed, right.replayed);
        assert_eq!(provider.calls().len(), 3);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn informational_preparation_is_terminal_and_does_not_require_materialization() {
        let (path, db) = fixture("factory-agent-campaign-informational").await;
        ready_campaign(&db).await;
        let mut signals = triage_signals();
        signals.explicit_informational = true;
        let provider = FakeAgentProvider::new().respond(
            "fake-triage",
            "triage-model",
            serde_json::to_string(&AgenticTriageModel {
                request_kind: RequestKind::Informational,
                route: ChangeRoute::NoAgent,
                assurance: Assurance::None,
                stack: StackProfile::default(),
                files: Vec::new(),
                domains: Vec::new(),
                risk: "low".into(),
                expected_work_units: None,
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
        );
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "explain the current state",
                triage_signals: signals,
                spec_required: false,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap();
        assert_eq!(preparation.stage, "TERMINAL");
        assert_eq!(preparation.work_graph_revision, 0);
        assert!(!preparation_requires_materialization(&preparation));
        assert!(db.agent_campaign_spec("campaign-1").await.is_err());
        assert_eq!(provider.calls().len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn delegated_preparation_records_the_prepared_event_without_a_spec() {
        let (path, db) = fixture("factory-agent-campaign-delegated").await;
        ready_campaign(&db).await;
        let provider = FakeAgentProvider::new()
            .respond("fake-triage", "triage-model", triage_json())
            .respond("fake-planner", "planner-model", graph_json());
        let preparation = prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: triage_signals(),
                spec_required: false,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap();
        assert_eq!(preparation.stage, "IMPLEMENTATION");
        assert_eq!(preparation.spec_revision, None);
        assert!(db.agent_campaign_spec("campaign-1").await.is_err());
        assert!(
            db.agent_runtime_events("campaign-1")
                .await
                .unwrap()
                .iter()
                .any(|event| event.kind == "CAMPAIGN_PREPARED")
        );
        assert_eq!(provider.calls().len(), 2);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn double_prepare_with_supervisor_replays_without_a_second_supervision_call() {
        let (path, db) = fixture("factory-agent-campaign-supervisor-replay").await;
        enable_supervisor_policy(&db, 3).await;
        let policy = db.agent_supervisor_policy_view().await.unwrap();
        let roles = preparation_roles(&policy.effective_policy);
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &roles,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let supervisor = db
            .agent_campaign_sessions("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|session| session.role == "operation_manager")
            .unwrap();
        let provider = provider().respond(
            "fake-supervisor",
            "supervisor-model",
            serde_json::to_string(&supervisor_output(
                &supervisor.session_id,
                "finding-replay",
                "proposal-replay",
            ))
            .unwrap(),
        );
        let config = CampaignPreparationConfig {
            campaign_id: "campaign-1",
            objective: "change one bounded module",
            triage_signals: triage_signals(),
            spec_required: true,
            route_floor: None,
            actor: "owner",
        };
        let first = prepare_campaign_roles(&db, &provider, &config)
            .await
            .unwrap();
        assert!(!first.replayed);
        let evidence = vec![EvidenceRef {
            r#ref: "runtime-event-1".into(),
            sha256: "a".repeat(64),
        }];
        let first_supervision = supervise_campaign_event(
            &db,
            &provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition("stage:replay", evidence.clone()),
            "owner",
        )
        .await
        .unwrap()
        .unwrap();
        let calls_after_first = provider.calls().len();
        assert_eq!(calls_after_first, 4);
        let second = prepare_campaign_roles(&db, &provider, &config)
            .await
            .unwrap();
        assert!(second.replayed);
        let second_supervision = supervise_campaign_event(
            &db,
            &provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition("stage:replay", evidence),
            "owner",
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(provider.calls().len(), calls_after_first);
        assert_eq!(first_supervision.finding_id, second_supervision.finding_id);
        assert_eq!(
            first_supervision.proposal_id,
            second_supervision.proposal_id
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn distinct_supervision_events_in_one_campaign_get_distinct_handoffs() {
        let (path, db) = fixture("factory-agent-campaign-supervisor-events").await;
        enable_supervisor_policy(&db, 3).await;
        let policy = db.agent_supervisor_policy_view().await.unwrap();
        let roles = preparation_roles(&policy.effective_policy);
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &roles,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let supervisor = db
            .agent_campaign_sessions("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|session| session.role == "operation_manager")
            .unwrap();
        let first_provider = FakeAgentProvider::new().respond(
            "fake-supervisor",
            "supervisor-model",
            serde_json::to_string(&supervisor_output(
                &supervisor.session_id,
                "finding-event-one",
                "proposal-event-one",
            ))
            .unwrap(),
        );
        let second_provider = FakeAgentProvider::new().respond(
            "fake-supervisor",
            "supervisor-model",
            serde_json::to_string(&supervisor_output(
                &supervisor.session_id,
                "finding-event-two",
                "proposal-event-two",
            ))
            .unwrap(),
        );
        let evidence = vec![EvidenceRef {
            r#ref: "runtime-event-1".into(),
            sha256: "a".repeat(64),
        }];
        let first = supervise_campaign_event(
            &db,
            &first_provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition("stage:first", evidence.clone()),
            "owner",
        )
        .await
        .unwrap()
        .unwrap();
        let second = supervise_campaign_event(
            &db,
            &second_provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition("stage:second", evidence),
            "owner",
        )
        .await
        .unwrap()
        .unwrap();
        assert_ne!(first.handoff_id, second.handoff_id);
        assert_ne!(first.finding_id, second.finding_id);
        assert_ne!(first.proposal_id, second.proposal_id);
        assert_eq!(first_provider.calls().len(), 1);
        assert_eq!(second_provider.calls().len(), 1);
        let records = db.agent_campaign_supervision("campaign-1").await.unwrap();
        assert_eq!(records.findings.len(), 2);
        assert_eq!(records.proposals.len(), 2);
        let handoffs = db.agent_campaign_handoffs("campaign-1").await.unwrap();
        let supervision_handoffs = handoffs
            .iter()
            .filter(|handoff| handoff.envelope.task == HandoffTask::Supervise)
            .collect::<Vec<_>>();
        assert_eq!(supervision_handoffs.len(), 2);
        assert!(
            supervision_handoffs
                .iter()
                .all(|handoff| handoff.state == HandoffState::Completed)
        );
        assert_ne!(
            supervision_handoffs[0].envelope.idempotency_key,
            supervision_handoffs[1].envelope.idempotency_key
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn enabled_supervisor_policy_without_a_session_fails_closed() {
        let (path, db) = fixture("factory-agent-campaign-supervisor-missing").await;
        enable_supervisor_policy(&db, 3).await;
        ready_campaign(&db).await;
        let provider = FakeAgentProvider::new();
        let error = supervise_campaign_event(
            &db,
            &provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition(
                "stage:missing",
                vec![EvidenceRef {
                    r#ref: "runtime-event-1".into(),
                    sha256: "a".repeat(64),
                }],
            ),
            "owner",
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            AgentCampaignError::RolesNotConfigured(ref detail)
                if detail.contains("supervisor session")
        ));
        assert!(provider.calls().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn a_stage_transition_supervisor_proposal_is_owner_only_under_proposal_only_policy() {
        let (path, db) = fixture("factory-agent-campaign-supervisor").await;
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &[
                "lead",
                "triage",
                "planner",
                "spec_manager",
                "operation_manager",
            ],
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        db.seed_agent_supervisor_policy_fixture(&crate::agent_roles::AgentSupervisorPolicy {
            triggers: crate::agent_roles::AgentSupervisorTriggers {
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
            intervention_mode: crate::agent_roles::SupervisorInterventionMode::ProposalOnly,
            cooldown_seconds: 0,
            escalate_to_owner: true,
        })
        .await
        .unwrap();
        let supervisor = db
            .agent_campaign_sessions("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|session| session.role == "operation_manager")
            .unwrap();
        let evidence = vec![EvidenceRef {
            r#ref: "runtime-event-1".into(),
            sha256: "a".repeat(64),
        }];
        let finding = crate::agent_runtime::supervisor::SupervisionFinding {
            schema: crate::agent_runtime::supervisor::SUPERVISION_FINDING_SCHEMA.into(),
            finding_id: "finding-s2b".into(),
            campaign_id: "campaign-1".into(),
            operation_id: "campaign-1".into(),
            supervisor_session_id: supervisor.session_id.clone(),
            trigger: SupervisionTrigger::StageTransition,
            category: crate::agent_runtime::supervisor::SupervisionCategory::Direction,
            severity: crate::agent_runtime::supervisor::SupervisionSeverity::Info,
            summary: "the Campaign advanced to implementation".into(),
            evidence_refs: evidence
                .iter()
                .map(
                    |evidence| crate::agent_runtime::supervisor::SupervisionEvidence {
                        r#ref: evidence.r#ref.clone(),
                        sha256: evidence.sha256.clone(),
                    },
                )
                .collect(),
            observed_metrics: serde_json::json!({"stage": "IMPLEMENTATION"}),
            hypothesis: "no intervention is required".into(),
            confidence: 80,
            proposed_intervention_id: Some("proposal-s2b".into()),
            created_at: Utc::now().to_rfc3339(),
        };
        let proposal = crate::agent_runtime::supervisor::InterventionProposal {
            schema: crate::agent_runtime::supervisor::INTERVENTION_PROPOSAL_SCHEMA.into(),
            proposal_id: "proposal-s2b".into(),
            finding_id: finding.finding_id.clone(),
            decision: crate::agent_runtime::supervisor::InterventionDecision::Pause,
            target_role: "lead".into(),
            reason: "pause new dispatch".into(),
            expected_effect: "preserve state".into(),
            risk: RiskClass::R1,
            requires_owner: false,
            evidence_refs: finding.evidence_refs.clone(),
            expires_at: (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
            idempotency_key: "proposal-s2b-key".into(),
            created_at: Utc::now().to_rfc3339(),
        };
        let provider = FakeAgentProvider::new().respond(
            "fake-supervisor",
            "supervisor-model",
            serde_json::to_string(&crate::agent_runtime::supervisor::SupervisorModelOutput {
                finding,
                proposal: Some(proposal),
            })
            .unwrap(),
        );
        let outcome = supervise_campaign_event(
            &db,
            &provider,
            "campaign-1",
            CampaignSupervisionRequest::stage_transition("stage:IMPLEMENTATION", evidence),
            "owner",
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(outcome.disposition.as_deref(), Some("OWNER_REQUIRED"));
        assert!(outcome.requires_owner);
        let records = db.agent_campaign_supervision("campaign-1").await.unwrap();
        assert_eq!(records.findings.len(), 1);
        assert_eq!(records.proposals.len(), 1);
        let lead = db
            .record_supervision_decision(
                SupervisorDecisionActor::Lead,
                "proposal-s2b",
                "the Lead cannot decide",
                Utc::now(),
            )
            .await;
        assert!(lead.is_err());
        let owner = db
            .record_supervision_decision(
                SupervisorDecisionActor::Owner,
                "proposal-s2b",
                "the Owner pauses new dispatch",
                Utc::now(),
            )
            .await
            .unwrap();
        assert_eq!(owner.disposition.as_str(), "APPLIED");
        let _ = std::fs::remove_file(path);
    }
}
