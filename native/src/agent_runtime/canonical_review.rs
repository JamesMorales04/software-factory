//! Core-owned execution of the canonical reviewer role sessions.
//!
//! The review-fleet library provides the frozen fleet compilation, provider
//! execution and receipt validation primitives. This module is the production
//! Core call-site wiring: it builds the immutable review bundle from the
//! candidate, freezes and admits one review handoff per required
//! specialization, runs each reviewer session through the configured provider,
//! persists the validated role verdicts and lets the deterministic Gate decide.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::agent_handoff::{HandoffEnvelope, HandoffState, HandoffTask};
use crate::agent_roles::ReviewerSpecialization;
use crate::agent_runtime::provider::AgentProvider;
use crate::agent_runtime::review_fleet::{
    FrozenReviewFleetPlan, REVIEW_FLEET_POLICY_REVISION, ReviewBundle, ReviewBundleEvidence,
    ReviewBundleSource, ReviewFleetError, ReviewFleetStaffing, ReviewTarget, review_handoff,
};
use crate::agent_runtime::{AgentCallContext, AgentRuntime, ROLE_DEFINITION_REVISION};
use crate::db::{
    AgentSession, Database, Error as DatabaseError, GateRecord, NewAgentSession, QualityRole,
};
use crate::hashing::sha256_hex;
use crate::planning::{PlanningLane, ReviewerPlan};
use crate::quality::ReceiptResult;
use crate::workspace;

#[derive(Debug, thiserror::Error)]
pub enum CanonicalReviewError {
    #[error("canonical review database error: {0}")]
    Database(#[from] DatabaseError),
    #[error("canonical review runtime error: {0}")]
    Runtime(#[from] crate::agent_runtime::AgentRuntimeError),
    #[error("canonical review fleet error: {0}")]
    Fleet(#[from] ReviewFleetError),
    #[error("canonical review workspace error: {0}")]
    Workspace(#[from] workspace::WorkspaceError),
    #[error("canonical review input is invalid: {0}")]
    Invalid(String),
}

struct StaticReviewBundle {
    bundle: ReviewBundle,
}

impl ReviewBundleSource for StaticReviewBundle {
    async fn load_review_bundle(
        &self,
        _target: &ReviewTarget,
        _handoff: &HandoffEnvelope,
    ) -> Result<ReviewBundle, ReviewFleetError> {
        Ok(self.bundle.clone())
    }
}

struct PlannedReviewer {
    handoff_id: Option<String>,
    idempotency_key: String,
    session: AgentSession,
}

/// Drive the canonical review fleet for one candidate when its executed
/// verifier receipt is present and the frozen plan requires reviewer roles.
///
/// Returns `Ok(None)` when the candidate is not ready for or does not require
/// canonical review. Any partial progress is durable and replayable: admitted
/// handoffs and recorded role verdicts are reused instead of paying for a
/// second model call. A terminal failed/expired handoff rotates to a fresh
/// reviewer session and handoff attempt, including after a prompt-bundle
/// upgrade; retries remain bounded per role.
pub async fn review_candidate<P: AgentProvider>(
    database: &Database,
    provider: &P,
    candidate_id: &str,
    actor: &str,
) -> Result<Option<GateRecord>, CanonicalReviewError> {
    if candidate_id.trim().is_empty() || actor.trim().is_empty() {
        return Err(CanonicalReviewError::Invalid(
            "canonical review requires a candidate id and Core actor".into(),
        ));
    }
    if let Some(gate) = database.gate_for_candidate(candidate_id).await? {
        return Ok(Some(gate));
    }
    match database
        .candidate_campaign_allows_canonical_review(candidate_id)
        .await?
    {
        Some(true) => {}
        Some(false) => return Ok(None),
        None => return Err(DatabaseError::NotFound.into()),
    }
    let inspection = database.candidate_inspection(candidate_id).await?;
    let receipts = database.quality_receipts(candidate_id).await?;
    let Some(verifier) = receipts.iter().find(|receipt| {
        receipt.role == QualityRole::Verifier && receipt.result == ReceiptResult::Pass
    }) else {
        return Ok(None);
    };
    let (mut roles, assignments) = database
        .candidate_reviewer_requirement(candidate_id)
        .await?;
    if roles.is_empty() {
        return Ok(None);
    }
    roles.sort();
    roles.dedup();
    if roles.iter().any(|role| !assignments.contains_key(role)) {
        return Err(CanonicalReviewError::Invalid(
            "the frozen reviewer plan does not assign every required role to a principal".into(),
        ));
    }

    let campaign_id = database.candidate_campaign_id(candidate_id).await?;
    let facts = database.agent_campaign_facts(&campaign_id).await?;
    let request = database.intake_request_for_campaign(&campaign_id).await?;
    let plan_artifact = database
        .latest_planning_artifact(&request.id, "PLAN")
        .await?;
    let plan_value: serde_json::Value = serde_json::from_str(&plan_artifact.content_json)
        .map_err(|_| CanonicalReviewError::Invalid("PLAN artifact JSON is invalid".into()))?;
    let lane: PlanningLane = plan_value
        .get("lane")
        .cloned()
        .ok_or_else(|| CanonicalReviewError::Invalid("PLAN artifact has no lane".into()))
        .and_then(|value| {
            serde_json::from_value(value)
                .map_err(|_| CanonicalReviewError::Invalid("PLAN lane is invalid".into()))
        })?;
    let work_graph_revision = database
        .agent_latest_work_graph_revision(&campaign_id)
        .await?
        .ok_or_else(|| {
            CanonicalReviewError::Invalid("the Campaign has no frozen WorkGraph for review".into())
        })?;
    let graph = database
        .agent_frozen_work_graph(&campaign_id, work_graph_revision)
        .await?;
    let (spec_revision, spec_text) = match database.agent_campaign_spec(&campaign_id).await {
        Ok(spec) => (spec.revision, spec.spec_json),
        Err(DatabaseError::NotFound) => {
            (plan_artifact.revision, plan_artifact.content_json.clone())
        }
        Err(error) => return Err(error.into()),
    };
    let work_graph_text = serde_json::to_string(&graph)
        .map_err(|_| CanonicalReviewError::Invalid("WorkGraph JSON is not encodable".into()))?;
    let (diff, _) = workspace::diff(
        Path::new(&inspection.repository),
        &inspection.base_commit,
        &inspection.candidate.commit_sha,
    )?;
    let verifier_json = serde_json::to_string(verifier)
        .map_err(|_| CanonicalReviewError::Invalid("verifier receipt is not encodable".into()))?;
    let target = ReviewTarget {
        candidate_sha: inspection.candidate.commit_sha.to_ascii_lowercase(),
        spec_revision,
        work_graph_revision,
    };
    let bundle = ReviewBundle {
        candidate_sha: target.candidate_sha.clone(),
        candidate_tree_sha: inspection.candidate.tree_sha.to_ascii_lowercase(),
        spec_revision,
        work_graph_revision,
        diff,
        spec: spec_text,
        work_graph: work_graph_text,
        evidence: vec![ReviewBundleEvidence {
            reference: format!("verifier-receipt:{}", verifier.receipt_id),
            sha256: sha256_hex(&verifier_json),
            executed: true,
            content: verifier_json,
        }],
    };
    bundle.validate(&target)?;

    let scheduler = database.agent_scheduler_policy().await?;
    let sessions = database.agent_campaign_sessions(&campaign_id).await?;
    let lead = sessions
        .iter()
        .find(|session| session.role == "lead" && author_session_usable(&session.state))
        .cloned()
        .ok_or_else(|| {
            CanonicalReviewError::Invalid("the Campaign has no active Lead session".into())
        })?;
    let lead = if lead.state == "IDLE" {
        database
            .transition_agent_session(&lead.session_id, "ACTIVE")
            .await?
    } else {
        lead
    };
    let planner = sessions
        .iter()
        .find(|session| session.role == "planner" && author_session_usable(&session.state))
        .cloned()
        .ok_or_else(|| {
            CanonicalReviewError::Invalid("the Campaign has no usable Planner session".into())
        })?;
    let spec_manager = sessions
        .iter()
        .find(|session| session.role == "spec_manager" && author_session_usable(&session.state))
        .cloned()
        .ok_or_else(|| {
            CanonicalReviewError::Invalid("the Campaign has no usable Spec Manager session".into())
        })?;
    let implementer =
        ensure_author_session(database, &facts, &sessions, "implementer", actor).await?;

    let overrides = database.agent_reviewer_route_overrides().await?;
    let reviewer_view = database.agent_role_view("reviewer").await?;
    let existing_handoffs = database.agent_campaign_handoffs(&campaign_id).await?;
    let mut reviewer_plans = BTreeMap::new();
    for role in &roles {
        let principal_id = assignments
            .get(role)
            .cloned()
            .ok_or_else(|| CanonicalReviewError::Invalid("missing reviewer assignment".into()))?;
        let specialization = ReviewerSpecialization::from(*role);
        let (provider_name, model) = overrides
            .get(&specialization)
            .map(|route| (route.provider.clone(), route.model.clone()))
            .unwrap_or_else(|| {
                (
                    reviewer_view.effective_route.provider.clone(),
                    reviewer_view.effective_route.model.clone(),
                )
            });
        let role_handoffs = existing_handoffs
            .iter()
            .filter(|handoff| {
                handoff.envelope.task == HandoffTask::Review
                    && handoff.envelope.to_role == "reviewer"
                    && handoff.envelope.constraints.candidate_sha.as_deref()
                        == Some(target.candidate_sha.as_str())
                    && handoff.envelope.constraints.reviewer_role.as_deref() == Some(role.as_str())
            })
            .collect::<Vec<_>>();

        let mut chosen: Option<PlannedReviewer> = None;
        // A recorded VALID verdict is reused with its original session.
        for handoff in role_handoffs.iter().rev() {
            match database
                .role_verdict_with_output(&handoff.envelope.handoff_id)
                .await
            {
                Ok((verdict, _)) if verdict.validation == "VALID" => {
                    let session_id = handoff.envelope.to_session_id.clone().ok_or_else(|| {
                        CanonicalReviewError::Invalid(
                            "review handoff has no reviewer session".into(),
                        )
                    })?;
                    let mut session = database.agent_session(&session_id).await?;
                    if session.state == "IDLE" {
                        session = database
                            .transition_agent_session(&session_id, "ACTIVE")
                            .await?;
                    }
                    chosen = Some(PlannedReviewer {
                        handoff_id: Some(handoff.envelope.handoff_id.clone()),
                        idempotency_key: String::new(),
                        session,
                    });
                    break;
                }
                Ok(_) => {
                    return Err(CanonicalReviewError::Invalid(format!(
                        "existing review verdict for {} is not VALID",
                        role.as_str()
                    )));
                }
                Err(DatabaseError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if chosen.is_none() {
            // Resume an in-flight, unexpired handoff so a Core restart does not
            // discard a paid provider call.
            if let Some(handoff) = role_handoffs.iter().rev().find(|handoff| {
                matches!(
                    handoff.state,
                    HandoffState::Created
                        | HandoffState::Validated
                        | HandoffState::Dispatched
                        | HandoffState::Accepted
                        | HandoffState::Running
                )
            }) {
                if review_handoff_expired(&handoff.envelope) {
                    let _ = database
                        .transition_agent_handoff(
                            &handoff.envelope.handoff_id,
                            HandoffState::Expired,
                            actor,
                            "canonical review handoff expired before execution",
                        )
                        .await;
                } else {
                    let session_id = handoff.envelope.to_session_id.clone().ok_or_else(|| {
                        CanonicalReviewError::Invalid(
                            "canonical review handoff has no reviewer session".into(),
                        )
                    })?;
                    let mut session = database.agent_session(&session_id).await?;
                    if session.state == "IDLE" {
                        session = database
                            .transition_agent_session(&session_id, "ACTIVE")
                            .await?;
                    }
                    if session.state != "ACTIVE" {
                        return Err(CanonicalReviewError::Invalid(
                            "resumable canonical reviewer session is not ACTIVE".into(),
                        ));
                    }
                    chosen = Some(PlannedReviewer {
                        handoff_id: Some(handoff.envelope.handoff_id.clone()),
                        idempotency_key: String::new(),
                        session,
                    });
                }
            }
        }
        let planned = match chosen {
            Some(planned) => planned,
            None => {
                let attempt = role_handoffs.len() + 1;
                if attempt > 4 {
                    // Leave the candidate unresolved without dispatching more
                    // paid reviewer calls; an operator can open a new request
                    // after inspecting the recorded failed handoffs.
                    return Ok(None);
                }
                let identity_id = format!("reviewer-specialization:{}", specialization.as_str());
                database
                    .provision_agent_principal("reviewer", &identity_id, &principal_id, actor)
                    .await?;
                let session = database
                    .open_agent_session(NewAgentSession {
                        campaign_id: &campaign_id,
                        operation_id: &facts.operation_id,
                        role: "reviewer",
                        identity_id: &identity_id,
                        principal_id: &principal_id,
                        role_definition_revision: ROLE_DEFINITION_REVISION,
                        route_revision: reviewer_view.revision,
                        tool_pack: reviewer_view.effective_route.tool_pack.as_str(),
                        provider: &provider_name,
                        model: &model,
                        state: "ACTIVE",
                    })
                    .await?;
                let base_key = format!(
                    "canonical-review:{}:{}",
                    target.candidate_sha,
                    role.as_str()
                );
                let idempotency_key = if attempt == 1 {
                    base_key
                } else {
                    format!("{base_key}:attempt-{attempt}")
                };
                PlannedReviewer {
                    handoff_id: None,
                    idempotency_key,
                    session,
                }
            }
        };
        reviewer_plans.insert(*role, planned);
    }

    let staffing = ReviewFleetStaffing {
        reviewers: roles
            .iter()
            .map(|role| {
                reviewer_plans
                    .get(role)
                    .map(|plan| (*role, plan.session.session_id.clone()))
                    .ok_or_else(|| {
                        CanonicalReviewError::Invalid(
                            "a required reviewer role has no session".into(),
                        )
                    })
            })
            .collect::<Result<_, _>>()?,
        implementer_session_id: implementer.session_id,
        planner_session_id: planner.session_id,
        spec_manager_session_id: spec_manager.session_id,
        repairer_session_id: None,
    };
    let plan = ReviewerPlan {
        roles: roles.clone(),
        required: roles.clone(),
        independent_principals: true,
    };
    let frozen =
        FrozenReviewFleetPlan::new(lane, facts.assurance, plan, REVIEW_FLEET_POLICY_REVISION)?;
    let runtime = AgentRuntime::new(database.clone());
    let fleet = runtime
        .compile_review_fleet(
            &frozen,
            &target,
            &campaign_id,
            &facts.operation_id,
            &staffing,
        )
        .await?;
    let bundle_source = StaticReviewBundle {
        bundle: bundle.clone(),
    };
    let mut handoffs = BTreeMap::new();
    for member in &fleet.members {
        let planned = reviewer_plans.get(&member.reviewer_role).ok_or_else(|| {
            CanonicalReviewError::Invalid("missing planned canonical reviewer".into())
        })?;
        let handoff_id = match &planned.handoff_id {
            Some(handoff_id) => handoff_id.clone(),
            None => {
                let handoff_id = format!("handoff-{}", uuid::Uuid::new_v4());
                let max_output_bytes = member
                    .route
                    .route
                    .max_output_tokens
                    .saturating_mul(4)
                    .min(facts.max_output_bytes)
                    .min(scheduler.max_handoff_bytes);
                let envelope = review_handoff(
                    &handoff_id,
                    &format!(
                        "canonical-review:{}:{}",
                        campaign_id,
                        member.reviewer_role.as_str()
                    ),
                    &planned.idempotency_key,
                    &lead,
                    member,
                    &target,
                    facts.risk,
                    facts.assurance,
                    facts.allowed_paths.clone(),
                    facts.forbidden_paths.clone(),
                    max_output_bytes,
                    &bundle,
                    Duration::from_secs(u64::from(scheduler.handoff_ttl_seconds.max(1))),
                )?;
                let admission = runtime.admit_handoff(&envelope).await?;
                let admitted_id = admission.receipt.handoff_id;
                if !admission.replayed {
                    database
                        .transition_agent_handoff(
                            &admitted_id,
                            HandoffState::Dispatched,
                            actor,
                            "dispatched to canonical reviewer role session",
                        )
                        .await?;
                    database
                        .transition_agent_handoff(
                            &admitted_id,
                            HandoffState::Accepted,
                            actor,
                            "canonical reviewer session acknowledged the assignment",
                        )
                        .await?;
                    database
                        .transition_agent_handoff(
                            &admitted_id,
                            HandoffState::Running,
                            actor,
                            "canonical reviewer session is generating its typed receipt",
                        )
                        .await?;
                    database
                        .record_agent_runtime_event(
                            &campaign_id,
                            &facts.operation_id,
                            "HANDOFF_DISPATCHED",
                            json!({
                                "handoffId": admitted_id,
                                "fromRole": "lead",
                                "toRole": "reviewer",
                                "task": "review",
                                "reviewerRole": member.reviewer_role.as_str(),
                            }),
                            actor,
                        )
                        .await?;
                }
                admitted_id
            }
        };
        handoffs.insert(member.reviewer_role, handoff_id.clone());
        match database.role_verdict_with_output(&handoff_id).await {
            Ok((verdict, _)) if verdict.validation == "VALID" => continue,
            Ok(_) => {
                return Err(CanonicalReviewError::Invalid(format!(
                    "existing review verdict for {} is not VALID",
                    member.reviewer_role.as_str()
                )));
            }
            Err(DatabaseError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        let handoff = database.agent_handoff(&handoff_id).await?;
        if matches!(
            handoff.state,
            HandoffState::Failed
                | HandoffState::Rejected
                | HandoffState::Cancelled
                | HandoffState::Expired
                | HandoffState::Completed
        ) {
            return Ok(None);
        }
        ensure_handoff_running(database, &handoff_id, actor).await?;
        let session = database.agent_session(&member.session_id).await?;
        let context = AgentCallContext::new(&session, Some(handoff_id.clone()), &facts.project_id);
        let run = match runtime
            .run_reviewer(&fleet, member, &context, provider, &bundle_source)
            .await
        {
            Ok(run) => run,
            Err(error) => {
                let detail = format!(
                    "canonical reviewer {} failed after bounded repair: {}",
                    member.reviewer_role.as_str(),
                    error
                );
                let _ = database
                    .transition_agent_handoff(&handoff_id, HandoffState::Failed, actor, &detail)
                    .await;
                return Err(error.into());
            }
        };
        if let Err(error) = runtime
            .record_review_receipt(&fleet, member, &handoff_id, &run.receipt)
            .await
        {
            let detail = format!(
                "canonical reviewer {} receipt was rejected: {}",
                member.reviewer_role.as_str(),
                error
            );
            let _ = database
                .transition_agent_handoff(&handoff_id, HandoffState::Failed, actor, &detail)
                .await;
            return Err(error.into());
        }
    }

    let _aggregate = runtime
        .aggregate_persisted_review_receipts(&fleet, &handoffs)
        .await?;
    let gate = database.decide_gate_for_candidate(candidate_id).await?;
    for handoff_id in handoffs.values() {
        let handoff = database.agent_handoff(handoff_id).await?;
        if matches!(
            handoff.state,
            HandoffState::Dispatched | HandoffState::Accepted | HandoffState::Running
        ) {
            let _ = database
                .transition_agent_handoff(
                    handoff_id,
                    HandoffState::Completed,
                    actor,
                    "canonical review receipt recorded and Gate evaluated",
                )
                .await;
        }
    }
    Ok(gate)
}

fn author_session_usable(state: &str) -> bool {
    !matches!(state, "FAILED" | "CANCELLED" | "EXPIRED")
}

fn review_handoff_expired(envelope: &HandoffEnvelope) -> bool {
    chrono::DateTime::parse_from_rfc3339(&envelope.expires_at)
        .map(|expires| expires.with_timezone(&chrono::Utc) <= chrono::Utc::now())
        .unwrap_or(true)
}

async fn ensure_author_session(
    database: &Database,
    facts: &crate::db::AgentCampaignFactsView,
    sessions: &[AgentSession],
    role: &str,
    actor: &str,
) -> Result<AgentSession, CanonicalReviewError> {
    if let Some(session) = sessions
        .iter()
        .find(|session| session.role == role && author_session_usable(&session.state))
    {
        return Ok(session.clone());
    }
    let view = database.agent_role_view(role).await?;
    let identity_id = format!("{role}:{}", facts.project_id);
    let principal_id = format!("identity:{role}:{}", facts.project_id);
    database
        .provision_agent_principal(role, &identity_id, &principal_id, actor)
        .await?;
    Ok(database
        .open_agent_session(NewAgentSession {
            campaign_id: &facts.campaign_id,
            operation_id: &facts.operation_id,
            role,
            identity_id: &identity_id,
            principal_id: &principal_id,
            role_definition_revision: ROLE_DEFINITION_REVISION,
            route_revision: view.revision,
            tool_pack: view.effective_route.tool_pack.as_str(),
            provider: &view.effective_route.provider,
            model: &view.effective_route.model,
            state: "ACTIVE",
        })
        .await?)
}

async fn ensure_handoff_running(
    database: &Database,
    handoff_id: &str,
    actor: &str,
) -> Result<(), CanonicalReviewError> {
    let handoff = database.agent_handoff(handoff_id).await?;
    let mut state = handoff.state;
    if matches!(state, HandoffState::Running) {
        return Ok(());
    }
    if matches!(state, HandoffState::Dispatched) {
        database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Accepted,
                actor,
                "canonical reviewer session acknowledged the assignment",
            )
            .await?;
        state = HandoffState::Accepted;
    }
    if matches!(state, HandoffState::Accepted) {
        database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Running,
                actor,
                "canonical reviewer session is generating its typed receipt",
            )
            .await?;
        state = HandoffState::Running;
    }
    if matches!(state, HandoffState::Running) {
        return Ok(());
    }
    if matches!(state, HandoffState::Validated | HandoffState::Created) {
        database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Dispatched,
                actor,
                "dispatched to canonical reviewer role session",
            )
            .await?;
        database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Accepted,
                actor,
                "canonical reviewer session acknowledged the assignment",
            )
            .await?;
        database
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Running,
                actor,
                "canonical reviewer session is generating its typed receipt",
            )
            .await?;
        return Ok(());
    }
    Err(CanonicalReviewError::Invalid(format!(
        "existing review handoff {handoff_id} is in terminal state {}",
        state.as_str()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_runtime::provider::FakeAgentProvider;
    use std::path::PathBuf;
    use uuid::Uuid;

    async fn terminal_fixture(prefix: &str) -> (PathBuf, Database, String) {
        let path = std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        let candidate_id = db.seed_canonical_review_candidate_fixture().await.unwrap();
        (path, db, candidate_id)
    }

    #[tokio::test]
    async fn review_candidate_skips_terminal_campaign_without_provider_call() {
        let (path, db, candidate_id) = terminal_fixture("factory-canonical-terminal-review").await;
        assert_eq!(
            db.candidate_campaign_allows_canonical_review(&candidate_id)
                .await
                .unwrap(),
            Some(true)
        );
        let provider = FakeAgentProvider::new();
        for status in ["CANCELLED", "FAILED", "COMPLETED", "BLOCKED_AUTHORIZATION"] {
            db.set_agent_campaign_status_fixture(status).await.unwrap();
            match review_candidate(&db, &provider, &candidate_id, "core").await {
                Ok(None) => {}
                other => panic!("{status} Campaign must be skipped cleanly, got {other:?}"),
            }
            assert!(
                provider.calls().is_empty(),
                "{status} Campaign must not dispatch reviewer provider calls"
            );
        }
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
