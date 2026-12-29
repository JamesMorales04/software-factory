//! Core-owned execution of the canonical reviewer role sessions.
//!
//! The review-fleet library provides the frozen fleet compilation, provider
//! execution and receipt validation primitives. This module is the production
//! Core call-site wiring: it builds the immutable review bundle from the
//! candidate, freezes and admits one review handoff per required
//! specialization, runs each reviewer session through the configured provider,
//! persists the validated role verdicts and lets the deterministic Gate decide.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::agent_handoff::{HandoffEnvelope, HandoffState, HandoffTask};
use crate::agent_roles::ReviewerSpecialization;
use crate::agent_runtime::provider::AgentProvider;
use crate::agent_runtime::review_fleet::{
    FrozenReviewFleetPlan, REVIEW_COMBINED_RECEIPT_SCHEMA, REVIEW_FLEET_POLICY_REVISION,
    ReviewBundle, ReviewBundleEvidence, ReviewBundleSource, ReviewFleetError, ReviewFleetStaffing,
    ReviewTarget, review_handoff_for_mode,
};
use crate::agent_runtime::{AgentCallContext, AgentRuntime, ROLE_DEFINITION_REVISION};
use crate::db::{
    AgentSession, Database, Error as DatabaseError, GateRecord, NewAgentSession, QualityRole,
};
use crate::execution_profile::{ReviewMode, ReviewPolicy};
use crate::hashing::sha256_hex;
use crate::planning::route::ReviewFloorInput;
use crate::planning::{PlanningLane, PlanningSignals, ReviewPlan, ReviewerPlan};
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

/// Scope the frozen specification shown to reviewers to the candidate's exact
/// WorkUnit. Requirements with a different `workUnitId` belong to other units
/// in the same WorkGraph and must not block this candidate; requirements without
/// a `workUnitId` remain applicable. The full campaign spec revision/digest is
/// unchanged; only the review bundle text is scoped (and bound by its digest).
fn scope_review_spec_text(
    spec_text: &str,
    scope: Option<&crate::db::AgentCandidateWorkUnitScope>,
) -> Result<String, CanonicalReviewError> {
    let Some(scope) = scope else {
        return Ok(spec_text.to_owned());
    };
    let mut spec: serde_json::Value = serde_json::from_str(spec_text).map_err(|_| {
        CanonicalReviewError::Invalid("frozen review specification JSON is invalid".into())
    })?;
    let Some(object) = spec.as_object_mut() else {
        return Err(CanonicalReviewError::Invalid(
            "frozen review specification must be a JSON object".into(),
        ));
    };
    if let Some(requirements) = object
        .get_mut("requirements")
        .and_then(|value| value.as_array_mut())
    {
        requirements.retain(|requirement| {
            match requirement
                .get("workUnitId")
                .and_then(|value| value.as_str())
            {
                Some(unit_id) => unit_id == scope.unit_id,
                None => true,
            }
        });
    }
    let unit_spec: serde_json::Value =
        serde_json::from_str(&scope.unit_spec_json).map_err(|_| {
            CanonicalReviewError::Invalid("frozen WorkUnit specification JSON is invalid".into())
        })?;
    object.insert(
        "workUnitScope".into(),
        serde_json::json!({
            "workUnitId": &scope.unit_id,
            "workGraphRevision": scope.graph_revision,
            "unitSpecSha256": &scope.unit_spec_sha256,
            "objective": unit_spec.get("objective").cloned().unwrap_or(serde_json::Value::Null),
            "allowedPaths": &scope.paths,
            "reviewScope": "Only requirements assigned to this WorkUnit are acceptance criteria for this candidate. Requirements assigned to other WorkGraph units are deferred to those units.",
        }),
    );
    serde_json::to_string(&spec).map_err(|_| {
        CanonicalReviewError::Invalid("scoped review specification JSON is not encodable".into())
    })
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
    let planner_review_plan = parse_frozen_review_plan(&plan_value)?;
    let frozen = match planner_review_plan.as_ref() {
        Some(review_plan) if review_plan.requested_mode == ReviewMode::Combined => {
            let floor_input =
                canonical_review_floor_input(database, &request, &facts, lane, &plan_value).await?;
            let frozen = FrozenReviewFleetPlan::from_planner_review_plan(
                lane,
                facts.assurance,
                facts.risk,
                review_plan.clone(),
                &floor_input,
                REVIEW_FLEET_POLICY_REVISION,
            )?;
            if frozen.mode != ReviewMode::Combined || frozen.requires_independent() {
                return Err(CanonicalReviewError::Fleet(
                    ReviewFleetError::IndependenceRequired(
                        "the deterministic review floor requires INDEPENDENT review; COMBINED is rejected before any reviewer session or provider call".into(),
                    ),
                ));
            }
            frozen
        }
        _ => FrozenReviewFleetPlan::new(
            lane,
            facts.assurance,
            ReviewerPlan {
                roles: roles.clone(),
                required: roles.clone(),
                independent_principals: true,
            },
            REVIEW_FLEET_POLICY_REVISION,
        )?,
    };
    let combined_principal_id = if frozen.mode == ReviewMode::Combined {
        let required_roles = roles.iter().copied().collect::<BTreeSet<_>>();
        let planned_roles = frozen
            .plan
            .required
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();
        if required_roles != planned_roles {
            return Err(CanonicalReviewError::Fleet(
                ReviewFleetError::ReceiptRejected {
                    code: "REVIEW_PLAN_INCOMPLETE",
                    detail: "the frozen reviewPlan specializations do not match the frozen Campaign reviewer roles".into(),
                },
            ));
        }
        let principals = roles
            .iter()
            .map(|role| {
                assignments.get(role).cloned().ok_or_else(|| {
                    CanonicalReviewError::Invalid(format!(
                        "the frozen reviewer plan has no assignment for {}",
                        role.as_str()
                    ))
                })
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        if principals.len() != 1 {
            return Err(CanonicalReviewError::Invalid(
                "COMBINED review requires every frozen required role to be assigned to one reviewer principal".into(),
            ));
        }
        principals.into_iter().next()
    } else {
        None
    };
    let work_graph_revision = database
        .agent_latest_work_graph_revision(&campaign_id)
        .await?
        .ok_or_else(|| {
            CanonicalReviewError::Invalid("the Campaign has no frozen WorkGraph for review".into())
        })?;
    let graph = database
        .agent_frozen_work_graph(&campaign_id, work_graph_revision)
        .await?;
    let work_unit = database
        .agent_candidate_work_unit_scope(candidate_id)
        .await?;
    if let Some(scope) = &work_unit {
        if scope.campaign_id != campaign_id {
            return Err(CanonicalReviewError::Invalid(
                "candidate WorkUnit belongs to another Campaign".into(),
            ));
        }
        if scope.graph_revision != work_graph_revision {
            return Err(CanonicalReviewError::Invalid(
                "candidate WorkUnit binding does not match the latest frozen WorkGraph revision"
                    .into(),
            ));
        }
    }
    let (spec_revision, spec_text) = match database.agent_campaign_spec(&campaign_id).await {
        Ok(spec) => (
            spec.revision,
            scope_review_spec_text(&spec.spec_json, work_unit.as_ref())?,
        ),
        Err(DatabaseError::NotFound) => (
            plan_artifact.revision,
            scope_review_spec_text(&plan_artifact.content_json, work_unit.as_ref())?,
        ),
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
    if frozen.mode == ReviewMode::Combined {
        let principal_id = combined_principal_id.clone().ok_or_else(|| {
            CanonicalReviewError::Invalid("COMBINED review has no frozen reviewer principal".into())
        })?;
        let combined_role = frozen.plan.required.first().copied().ok_or_else(|| {
            CanonicalReviewError::Invalid("COMBINED review has no required specialization".into())
        })?;
        let role_handoffs = existing_handoffs
            .iter()
            .filter(|handoff| {
                handoff.envelope.task == HandoffTask::Review
                    && handoff.envelope.to_role == "reviewer"
                    && handoff.envelope.expected_schema == REVIEW_COMBINED_RECEIPT_SCHEMA
                    && handoff.envelope.constraints.candidate_sha.as_deref()
                        == Some(target.candidate_sha.as_str())
            })
            .collect::<Vec<_>>();
        let mut chosen: Option<PlannedReviewer> = None;
        for handoff in role_handoffs.iter().rev() {
            match database
                .role_verdict_with_output(&handoff.envelope.handoff_id)
                .await
            {
                Ok((verdict, _)) if verdict.validation == "VALID" => {
                    let session_id = handoff.envelope.to_session_id.clone().ok_or_else(|| {
                        CanonicalReviewError::Invalid(
                            "combined review handoff has no reviewer session".into(),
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
                    return Err(CanonicalReviewError::Invalid(
                        "existing combined review verdict is not VALID".into(),
                    ));
                }
                Err(DatabaseError::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if chosen.is_none()
            && let Some(handoff) = role_handoffs.iter().rev().find(|handoff| {
                matches!(
                    handoff.state,
                    HandoffState::Created
                        | HandoffState::Validated
                        | HandoffState::Dispatched
                        | HandoffState::Accepted
                        | HandoffState::Running
                )
            })
        {
            if review_handoff_expired(&handoff.envelope) {
                let _ = database
                    .transition_agent_handoff(
                        &handoff.envelope.handoff_id,
                        HandoffState::Expired,
                        actor,
                        "combined canonical review handoff expired before execution",
                    )
                    .await;
            } else {
                let session_id = handoff.envelope.to_session_id.clone().ok_or_else(|| {
                    CanonicalReviewError::Invalid(
                        "combined review handoff has no reviewer session".into(),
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
                        "resumable combined reviewer session is not ACTIVE".into(),
                    ));
                }
                chosen = Some(PlannedReviewer {
                    handoff_id: Some(handoff.envelope.handoff_id.clone()),
                    idempotency_key: String::new(),
                    session,
                });
            }
        }
        let planned = match chosen {
            Some(planned) => planned,
            None => {
                let attempt = role_handoffs.len() + 1;
                if attempt > 4 {
                    return Ok(None);
                }
                let identity_id = "reviewer-specialization:combined";
                database
                    .provision_agent_principal("reviewer", identity_id, &principal_id, actor)
                    .await?;
                // COMBINED always uses the base reviewer route; per-role
                // specialization route overrides only apply to INDEPENDENT.
                let session = database
                    .open_agent_session(NewAgentSession {
                        campaign_id: &campaign_id,
                        operation_id: &facts.operation_id,
                        role: "reviewer",
                        identity_id,
                        principal_id: &principal_id,
                        role_definition_revision: ROLE_DEFINITION_REVISION,
                        route_revision: reviewer_view.revision,
                        tool_pack: reviewer_view.effective_route.tool_pack.as_str(),
                        provider: &reviewer_view.effective_route.provider,
                        model: &reviewer_view.effective_route.model,
                        state: "ACTIVE",
                    })
                    .await?;
                let base_key = format!("canonical-review:{}:combined", target.candidate_sha);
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
        reviewer_plans.insert(combined_role, planned);
    } else {
        for role in &roles {
            let principal_id = assignments.get(role).cloned().ok_or_else(|| {
                CanonicalReviewError::Invalid("missing reviewer assignment".into())
            })?;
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
                        && handoff.envelope.constraints.reviewer_role.as_deref()
                            == Some(role.as_str())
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
                        let session_id =
                            handoff.envelope.to_session_id.clone().ok_or_else(|| {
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
                        let session_id =
                            handoff.envelope.to_session_id.clone().ok_or_else(|| {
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
                    let identity_id =
                        format!("reviewer-specialization:{}", specialization.as_str());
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
    }

    let reviewers = if frozen.mode == ReviewMode::Combined {
        let role = frozen.plan.required[0];
        let planned = reviewer_plans.get(&role).ok_or_else(|| {
            CanonicalReviewError::Invalid("missing planned combined canonical reviewer".into())
        })?;
        BTreeMap::from([(role, planned.session.session_id.clone())])
    } else {
        roles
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
            .collect::<Result<_, _>>()?
    };
    let staffing = ReviewFleetStaffing {
        reviewers,
        implementer_session_id: implementer.session_id,
        planner_session_id: planner.session_id,
        spec_manager_session_id: spec_manager.session_id,
        repairer_session_id: None,
    };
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
                let envelope = review_handoff_for_mode(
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
                    frozen.mode,
                    work_unit.as_ref().map(|scope| scope.unit_id.as_str()),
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
        if frozen.mode == ReviewMode::Combined {
            let run = match runtime
                .run_combined_reviewer(&fleet, &context, provider, &bundle_source)
                .await
            {
                Ok(run) => run,
                Err(error) => {
                    let detail = format!(
                        "combined canonical reviewer failed after bounded repair: {}",
                        error
                    );
                    let _ = database
                        .transition_agent_handoff(&handoff_id, HandoffState::Failed, actor, &detail)
                        .await;
                    return Err(error.into());
                }
            };
            if let Err(error) = runtime
                .record_combined_review_receipt(&fleet, &handoff_id, &run.receipt)
                .await
            {
                let detail = format!("combined canonical reviewer receipt was rejected: {error}");
                let _ = database
                    .transition_agent_handoff(&handoff_id, HandoffState::Failed, actor, &detail)
                    .await;
                return Err(error.into());
            }
        } else {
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
    }

    let _aggregate = if frozen.mode == ReviewMode::Combined {
        let handoff_id = handoffs.values().next().ok_or_else(|| {
            CanonicalReviewError::Invalid("combined review has no persisted handoff".into())
        })?;
        runtime
            .aggregate_persisted_combined_receipt(&fleet, handoff_id)
            .await?
    } else {
        runtime
            .aggregate_persisted_review_receipts(&fleet, &handoffs)
            .await?
    };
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

fn parse_frozen_review_plan(
    plan_value: &serde_json::Value,
) -> Result<Option<ReviewPlan>, CanonicalReviewError> {
    match plan_value.get("reviewPlan") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => serde_json::from_value::<ReviewPlan>(value.clone())
            .map(Some)
            .map_err(|_| CanonicalReviewError::Invalid("PLAN reviewPlan is invalid".into())),
    }
}

/// Reconstruct the deterministic review floor from durable frozen artifacts
/// only. Historical requests without these optional rows fall back to the
/// default policy; a malformed frozen profile fails closed.
async fn canonical_review_floor_input(
    database: &Database,
    request: &crate::db::IntakeRequestRecord,
    facts: &crate::db::AgentCampaignFactsView,
    lane: PlanningLane,
    plan_value: &serde_json::Value,
) -> Result<ReviewFloorInput, CanonicalReviewError> {
    let plan_signals = plan_value
        .get("signals")
        .cloned()
        .and_then(|value| serde_json::from_value::<PlanningSignals>(value).ok());
    let semantic = match database.agentic_assessment(&request.id).await {
        Ok(record) => {
            serde_json::from_str::<crate::agentic::AgenticTriageModel>(&record.response_json).ok()
        }
        Err(DatabaseError::NotFound) => None,
        Err(error) => return Err(error.into()),
    };
    let project_policy = match database
        .execution_profile_revision(&request.profile_id, &request.profile_revision_id)
        .await
    {
        Ok(profile) => profile.content.review_policy,
        Err(DatabaseError::NotFound) => ReviewPolicy::default(),
        Err(error) => return Err(error.into()),
    };
    let quality_profile_tags = match database.project_config(&facts.project_id).await {
        Ok(config) => config.quality_profile.required_tags,
        Err(DatabaseError::NotFound) => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let mut input = ReviewFloorInput::new(lane, facts.assurance, facts.risk);
    input.public_contract = plan_signals
        .as_ref()
        .is_some_and(|signals| signals.public_contract)
        || semantic.as_ref().is_some_and(|model| model.public_contract);
    input.data_or_schema = plan_signals
        .as_ref()
        .is_some_and(|signals| signals.data_or_schema)
        || semantic.as_ref().is_some_and(|model| model.data_or_schema);
    input.security_boundary = plan_signals
        .as_ref()
        .is_some_and(|signals| signals.security_boundary)
        || semantic
            .as_ref()
            .is_some_and(|model| model.security_boundary);
    input.project_policy = project_policy;
    input.quality_profile_tags = quality_profile_tags;
    Ok(input)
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
    use crate::agent_roles::ReviewerSpecialization;
    use crate::agent_runtime::provider::{
        AgentProviderError, AgentProviderRequest, AgentProviderResponse,
    };
    use crate::agent_runtime::review_fleet::REVIEW_RECEIPT_SCHEMA;
    use crate::agentic::{PlannedWorkUnit, WorkGraphModel, validate_work_graph};
    use crate::db::{
        ActionSpecInput, FreezeAgentCampaign, NewCampaignAuthorization, NewCandidate,
        QualityReceiptInput, QualityRole, ReviewMechanism,
    };
    use crate::execution_policy::{OperationLimits, ProgressAction, ProgressPolicy};
    use crate::execution_profile::{
        AutoStartPolicy, ExecutionProfileCategory, ExecutionProfileContent, ReviewPolicy,
    };
    use crate::planning::{ReviewPlanSpecialization, ReviewerRole};
    use crate::quality::{EvidenceKind, GateOutcome, ReceiptResult};
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::Mutex;

    struct ReviewFixture {
        root: PathBuf,
        db: Database,
        candidate_id: String,
    }

    impl Drop for ReviewFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn git(cwd: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    fn operations() -> OperationLimits {
        OperationLimits {
            model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
            tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
            max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_generation_tokens: std::num::NonZeroU32::new(8_192).unwrap(),
            max_in_flight_operations: std::num::NonZeroU32::new(4).unwrap(),
        }
    }

    fn progress() -> ProgressPolicy {
        ProgressPolicy {
            enabled: true,
            identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
            no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
            action: ProgressAction::Diagnose,
            autonomy: Default::default(),
        }
    }

    fn review_plan(mode: ReviewMode) -> ReviewPlan {
        ReviewPlan {
            required_specializations: [
                ReviewerSpecialization::Functional,
                ReviewerSpecialization::CodeQuality,
            ]
            .into_iter()
            .map(|specialization| ReviewPlanSpecialization {
                specialization,
                rationale: format!("{} review is required", specialization.as_str()),
                evidence_refs: vec![format!("plan:{}", specialization.as_str())],
            })
            .collect(),
            requested_mode: mode,
        }
    }

    fn lane_code(lane: PlanningLane) -> &'static str {
        match lane {
            PlanningLane::Direct => "DIRECT",
            PlanningLane::Delegated => "DELEGATED",
            PlanningLane::FormalSpec => "FORMAL_SPEC",
            PlanningLane::Repair => "REPAIR",
        }
    }

    async fn fixture(
        lane: PlanningLane,
        risk_class: &str,
        review_policy: ReviewPolicy,
        review_plan: Option<ReviewPlan>,
        assignments: &[(ReviewerRole, &str)],
    ) -> ReviewFixture {
        let root =
            std::env::temp_dir().join(format!("factory-canonical-review-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::write(repo.join("seed.txt"), "base\n").unwrap();
        git(&repo, &["add", "seed.txt"]);
        git(&repo, &["commit", "-qm", "base"]);

        let db = Database::open(&root.join("factory.sqlite")).await.unwrap();
        let project = db.register_project(&repo, "project-key").await.unwrap();
        db.test_ensure_project_config(&project.id).await.unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let current_config = db.project_config(&project.id).await.unwrap();
        db.update_project_config(
            &project.id,
            &crate::db::NewProjectConfig {
                expected_revision: current_config.revision,
                allowed_paths: vec!["seed.txt".into()],
                excluded_paths: current_config.excluded_paths.clone(),
                capabilities: current_config.capabilities.clone(),
                quality_profile: current_config.quality_profile.clone(),
                license_policy: current_config.license_policy.clone(),
                dependencies: None,
                environment: None,
                documentation_baseline: current_config.documentation_baseline.clone(),
                platforms: current_config.platforms.clone(),
                planning: current_config.planning.clone(),
                active: current_config.active,
            },
        )
        .await
        .unwrap();
        let action = db
            .create_action_with_spec(
                &project.id,
                "bounded objective",
                "opencode-go",
                "deepseek-v4.1-flash",
                "action-key",
                ActionSpecInput {
                    allowed_paths: &["seed.txt".to_string()],
                    checks: &[],
                    dependency_plan: None,
                },
            )
            .await
            .unwrap();
        let campaign = db
            .create_campaign(&action.id, "campaign-key")
            .await
            .unwrap();
        db.authorize_campaign(
            &campaign.id,
            &NewCampaignAuthorization {
                authorization_id: format!("auth-{}", uuid::Uuid::new_v4()),
                risk_class: risk_class.into(),
                execution_mode: "FIXTURE".into(),
                actor: "test".into(),
                rationale: "canonical review fixture".into(),
                authorized_paths: vec!["seed.txt".into()],
                provider: String::new(),
                model: String::new(),
                provider_mode: String::new(),
                delegation_id: String::new(),
                allowed_tools: Vec::new(),
                monetary_envelope_id: crate::db::NO_BILLABLE_ENVELOPE.into(),
                progress: progress(),
                operations: operations(),
            },
        )
        .await
        .unwrap();
        let run = db.create_run(&campaign.id, "run-key").await.unwrap();
        let attempt = db.create_attempt(&run.id, "attempt-key").await.unwrap();
        // Authorization required the real frozen environment identity, but this
        // isolated canonical-review fixture marks only its attempt snapshot as
        // not requiring environment execution so candidate inspection/Gate do
        // not need a full environment builder receipt. The ActionSpec hash
        // remains bound to the exact attempt snapshot throughout.
        let (attempt_spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM attempt_specs WHERE attempt_id=?1")
                .bind(&attempt.id)
                .fetch_one(db.test_pool())
                .await
                .unwrap();
        let mut attempt_spec_value: serde_json::Value =
            serde_json::from_str(&attempt_spec_json).unwrap();
        attempt_spec_value["environment_required"] = json!(false);
        let attempt_spec_json = attempt_spec_value.to_string();
        let attempt_spec_sha256 = crate::hashing::sha256_hex(&attempt_spec_json);
        sqlx::query::query("DROP TRIGGER IF EXISTS attempt_specs_immutable_update")
            .execute(db.test_pool())
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE attempt_specs SET spec_json=?1,spec_sha256=?2 WHERE attempt_id=?3",
        )
        .bind(&attempt_spec_json)
        .bind(&attempt_spec_sha256)
        .bind(&attempt.id)
        .execute(db.test_pool())
        .await
        .unwrap();
        let now_ms = chrono::Utc::now().timestamp_millis();
        let lease = db
            .claim_attempt("worker-fixture", now_ms, 60_000)
            .await
            .unwrap()
            .unwrap();
        let workspace_root = root.join("attempts");
        let allocator = crate::workspace::WorkspaceAllocator::new(&repo, &workspace_root).unwrap();
        let mut workspace = allocator
            .allocate(&attempt.id, &project.base_commit)
            .unwrap();
        std::fs::write(workspace.path().join("seed.txt"), "candidate\n").unwrap();
        git(workspace.path(), &["add", "seed.txt"]);
        git(workspace.path(), &["commit", "-qm", "candidate"]);
        let revision = workspace.candidate_revision().unwrap();
        workspace.cleanup().unwrap();
        let candidate = db
            .record_candidate(
                &NewCandidate {
                    attempt_id: attempt.id.clone(),
                    worker_id: "worker-fixture".into(),
                    generation: lease.generation,
                    action_spec_sha256: attempt_spec_sha256.clone(),
                    commit_sha: revision.commit_sha.clone(),
                    tree_sha: revision.tree_sha.clone(),
                    final_source: crate::quality::CandidateFinalSource::ModelFinal,
                    salvage: None,
                },
                now_ms,
            )
            .await
            .unwrap();

        let content = ExecutionProfileContent {
            name: "canonical review".into(),
            description: "canonical review fixture profile".into(),
            category: ExecutionProfileCategory::Balanced,
            operations: operations(),
            progress: progress(),
            auto_start: AutoStartPolicy {
                enabled: false,
                risk_classes: Vec::new(),
            },
            review_policy,
        };
        let profile = db
            .create_execution_profile(&content, "owner")
            .await
            .unwrap();
        let delegation_id = format!("delegation-{}", uuid::Uuid::new_v4());
        let lead_id = format!("lead-{}", uuid::Uuid::new_v4());
        let request_id = format!("request-{}", uuid::Uuid::new_v4());
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES (?1,'owner','audit',?2,1,'hash','{}',?3)",
        )
        .bind(&delegation_id)
        .bind(&project.id)
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,created_at,updated_at)
             VALUES (?1,?2,?3,?4,'bounded objective','hash','hash','RUNNING',?5,?5)",
        )
        .bind(&lead_id)
        .bind(&project.id)
        .bind(&action.id)
        .bind(&delegation_id)
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES (?1,?2,'bounded objective','AUTONOMOUS',?3,?4,?5,?6,?7,?8,?9,?10,?11,
                     '{}','hash',?12,?13,?13)",
        )
        .bind(&request_id)
        .bind(&project.id)
        .bind(&profile.id)
        .bind(&profile.revision_id)
        .bind(i64::from(profile.revision))
        .bind(&profile.content_hash)
        .bind(&profile.content.name)
        .bind(&action.id)
        .bind(&delegation_id)
        .bind(&lead_id)
        .bind(&campaign.id)
        .bind(format!("intake-key-{}", uuid::Uuid::new_v4()))
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaign_execution_profile_bindings
             (campaign_id,request_id,profile_revision_id,profile_revision,profile_hash,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(&campaign.id)
        .bind(&lead_id)
        .bind(&profile.revision_id)
        .bind(i64::from(profile.revision))
        .bind(&profile.content_hash)
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();

        let roles = [ReviewerRole::Functional, ReviewerRole::CodeQuality];
        let roles_json =
            serde_json::to_string(&roles.iter().map(|role| role.as_str()).collect::<Vec<_>>())
                .unwrap();
        let assignments_json = serde_json::to_string(
            &assignments
                .iter()
                .map(|(role, principal)| {
                    serde_json::json!({
                        "role": role.as_str(),
                        "principalId": principal,
                        "provider": "opencode-go",
                        "model": "deepseek-v4.1-flash",
                    })
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaign_review_requirements
             (campaign_id,reviewer_count,required_roles_json,required_assignments_json,created_at)
             VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(&campaign.id)
        .bind(roles.len() as i64)
        .bind(&roles_json)
        .bind(&assignments_json)
        .bind(&now)
        .execute(db.test_pool())
        .await
        .unwrap();

        let mut plan_bundle = json!({
            "schemaVersion": crate::planning::SCHEMA_VERSION,
            "requestId": request_id,
            "lane": lane_code(lane),
            "planRevision": 1,
            "assurance": crate::agentic::Assurance::Standard,
            "signals": {
                "objective": "bounded objective",
                "greenfield": false,
                "large": false,
                "missingDocs": false,
                "missingStack": false,
                "architectureUncertainty": false,
                "publicContract": false,
                "dataOrSchema": false,
                "securityBoundary": false,
                "crossModule": false,
                "changedFiles": 1,
                "expectedUnits": 1,
                "explicitRepair": false
            }
        });
        if let Some(plan) = &review_plan {
            plan_bundle["reviewPlan"] = serde_json::to_value(plan).unwrap();
        }
        db.save_planning_artifact(&request_id, "PLAN", 1, &plan_bundle.to_string())
            .await
            .unwrap();

        let mut graph = validate_work_graph(
            &WorkGraphModel {
                units: vec![PlannedWorkUnit {
                    id: "unit-1".into(),
                    title: "bounded change".into(),
                    objective: "apply the bounded change".into(),
                    depends_on: Vec::new(),
                    paths: vec!["seed.txt".into()],
                    acceptance: vec!["the frozen checks pass".into()],
                }],
                assumptions: Vec::new(),
                risks: Vec::new(),
            },
            &[],
        )
        .unwrap();
        graph.review_plan = review_plan.clone();
        db.freeze_agent_work_graph(&campaign.id, 1, &graph, "owner")
            .await
            .unwrap();

        for (role, provider, model) in [
            ("lead", "fake-lead", "lead-model"),
            ("triage", "fake-triage", "triage-model"),
            ("planner", "fake-planner", "planner-model"),
            ("spec_manager", "fake-spec", "spec-model"),
            (
                "operation_manager",
                "fake-operation-manager",
                "operation-model",
            ),
            ("implementer", "fake-implementer", "implementer-model"),
            ("reviewer", "fake-reviewer", "reviewer-model"),
        ] {
            db.seed_agent_role_route_fixture(role, provider, model)
                .await
                .unwrap();
        }
        db.seed_agent_scheduler_policy_fixture(8).await.unwrap();
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: &campaign.id,
            operation_id: &campaign.id,
            required_roles: &["lead", "planner", "spec_manager", "implementer"],
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();

        let verifier = QualityReceiptInput {
            receipt_id: "verifier-1".into(),
            principal_id: "verifier-principal".into(),
            reviewer_role: None,
            oracle_digest: String::new(),
            environment_revision_sha256: String::new(),
            environment_revision_seq: 0,
            action_spec_sha256: attempt_spec_sha256.clone(),
            commit_sha: revision.commit_sha.clone(),
            tree_sha: revision.tree_sha.clone(),
            result: ReceiptResult::Pass,
            evidence: EvidenceKind::Executed,
            findings: Vec::new(),
            mechanism: ReviewMechanism::Deterministic,
            model_provider: String::new(),
            model_name: String::new(),
            model_reservation_id: String::new(),
            model_request_sha256: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: false,
        };
        let ingested = db
            .record_quality_receipt(&candidate.id, QualityRole::Verifier, &verifier)
            .await
            .unwrap();
        assert!(ingested.gate.is_none());

        ReviewFixture {
            root,
            db,
            candidate_id: candidate.id,
        }
    }

    #[derive(Default)]
    struct DynamicReviewProvider {
        calls: Mutex<Vec<AgentProviderRequest>>,
    }

    impl DynamicReviewProvider {
        fn calls(&self) -> usize {
            self.calls.lock().unwrap().len()
        }
    }

    fn context_from_prompt(system_prompt: &str) -> serde_json::Value {
        const BEGIN: &str = "<<<FACTORY_UNTRUSTED_CONTEXT_BEGIN>>>\n";
        const END: &str = "<<<FACTORY_UNTRUSTED_CONTEXT_END>>>";
        let start = system_prompt
            .find(BEGIN)
            .map(|index| index + BEGIN.len())
            .expect("frozen context begin marker");
        let end = system_prompt[start..]
            .find(END)
            .map(|index| start + index)
            .expect("frozen context end marker");
        serde_json::from_str(system_prompt[start..end].trim()).unwrap()
    }

    fn review_response(request: &AgentProviderRequest) -> String {
        let context = context_from_prompt(&request.system_prompt);
        let bundle = &context["reviewBundle"];
        let evidence = bundle["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                json!({
                    "ref": entry["ref"],
                    "sha256": entry["sha256"],
                })
            })
            .collect::<Vec<_>>();
        if request.expected_schema == REVIEW_COMBINED_RECEIPT_SCHEMA {
            json!({
                "schema": request.expected_schema,
                "receiptId": format!("combined-{}", request.session_id),
                "campaignId": context["campaignId"],
                "operationId": context["operationId"],
                "reviewerMode": context["reviewMode"],
                "specializations": context["specializations"],
                "reviewerSessionId": context["reviewerSessionId"],
                "reviewerPrincipalId": context["reviewerPrincipalId"],
                "candidateSha": context["reviewTarget"]["candidateSha"],
                "specRevision": context["reviewTarget"]["specRevision"],
                "workGraphRevision": context["reviewTarget"]["workGraphRevision"],
                "route": context["route"],
                "bundleSha256": context["bundleSha256"],
                "schemaSha256": context["schemaSha256"],
                "result": "PASS",
                "evidence": "EXECUTED",
                "evidenceRefs": evidence,
                "findings": []
            })
            .to_string()
        } else {
            json!({
                "schema": request.expected_schema,
                "receiptId": format!("review-{}", request.session_id),
                "campaignId": context["campaignId"],
                "operationId": context["operationId"],
                "reviewerMode": context["reviewMode"],
                "reviewerRole": context["reviewerRole"],
                "reviewerSessionId": context["reviewerSessionId"],
                "reviewerPrincipalId": context["reviewerPrincipalId"],
                "candidateSha": context["reviewTarget"]["candidateSha"],
                "specRevision": context["reviewTarget"]["specRevision"],
                "workGraphRevision": context["reviewTarget"]["workGraphRevision"],
                "route": context["route"],
                "bundleSha256": context["bundleSha256"],
                "schemaSha256": context["schemaSha256"],
                "result": "PASS",
                "evidence": "EXECUTED",
                "evidenceRefs": evidence,
                "findings": []
            })
            .to_string()
        }
    }

    impl AgentProvider for DynamicReviewProvider {
        async fn complete(
            &self,
            request: AgentProviderRequest,
        ) -> Result<AgentProviderResponse, AgentProviderError> {
            self.calls.lock().unwrap().push(request.clone());
            let content = review_response(&request);
            Ok(AgentProviderResponse {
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
    async fn combined_frozen_plan_uses_one_receipt_and_replays_without_a_second_call() {
        let review_plan = review_plan(ReviewMode::Combined);
        let fixture = fixture(
            PlanningLane::Direct,
            "R0",
            ReviewPolicy {
                minimum_mode: ReviewMode::Combined,
                required_specializations: Vec::new(),
            },
            Some(review_plan),
            &[
                (ReviewerRole::Functional, "reviewer-combined-process"),
                (ReviewerRole::CodeQuality, "reviewer-combined-process"),
            ],
        )
        .await;
        let provider = DynamicReviewProvider::default();
        let gate = review_candidate(&fixture.db, &provider, &fixture.candidate_id, "core")
            .await
            .unwrap()
            .expect("combined review decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted, "{:?}", gate.reasons);
        assert_eq!(provider.calls(), 1, "one combined reviewer provider call");

        let verdict_ids = fixture
            .db
            .gate_role_verdict_ids(&fixture.candidate_id)
            .await
            .unwrap();
        assert_eq!(verdict_ids.len(), 1);
        let (schema, count): (String, i64) = sqlx::query_as::query_as(
            "SELECT schema,COUNT(*) FROM role_verdicts WHERE validation='VALID' GROUP BY schema",
        )
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        assert_eq!(schema, REVIEW_COMBINED_RECEIPT_SCHEMA);
        assert_eq!(count, 1);
        let (verdict_role, schema_count): (String, i64) = sqlx::query_as::query_as(
            "SELECT role,COUNT(*) FROM role_verdicts WHERE validation='VALID' GROUP BY role",
        )
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        assert_eq!(verdict_role, "reviewer");
        assert_eq!(schema_count, 1);
        let (handoff_schema,): (String,) = sqlx::query_as::query_as(
            "SELECT expected_schema FROM agent_handoffs WHERE task='review' ORDER BY created_at DESC LIMIT 1",
        )
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        assert_eq!(handoff_schema, REVIEW_COMBINED_RECEIPT_SCHEMA);

        // Replay with the durable Gate present returns it without any model call.
        let replay = review_candidate(&fixture.db, &provider, &fixture.candidate_id, "core")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(replay.outcome, GateOutcome::Accepted);
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn combined_floor_rejection_fails_closed_before_any_provider_call() {
        let combined_plan = review_plan(ReviewMode::Combined);
        let formal = fixture(
            PlanningLane::FormalSpec,
            "R0",
            ReviewPolicy {
                minimum_mode: ReviewMode::Combined,
                required_specializations: Vec::new(),
            },
            Some(combined_plan.clone()),
            &[
                (ReviewerRole::Functional, "reviewer-combined-process"),
                (ReviewerRole::CodeQuality, "reviewer-combined-process"),
            ],
        )
        .await;
        let provider = DynamicReviewProvider::default();
        let error = review_candidate(&formal.db, &provider, &formal.candidate_id, "core")
            .await
            .unwrap_err();
        match error {
            CanonicalReviewError::Fleet(fleet) => {
                assert!(
                    matches!(
                        fleet.code(),
                        "REVIEW_MODE_INSUFFICIENT" | "REVIEW_PLAN_INCOMPLETE"
                    ),
                    "{}",
                    fleet.code()
                );
            }
            other => panic!("unexpected error: {other}"),
        }
        assert_eq!(provider.calls(), 0);
        let (reviewer_sessions,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM agent_sessions WHERE role='reviewer'")
                .fetch_one(formal.db.test_pool())
                .await
                .unwrap();
        assert_eq!(reviewer_sessions, 0);

        let profile_floor = fixture(
            PlanningLane::Direct,
            "R0",
            ReviewPolicy {
                minimum_mode: ReviewMode::Independent,
                required_specializations: Vec::new(),
            },
            Some(combined_plan),
            &[
                (ReviewerRole::Functional, "reviewer-combined-process"),
                (ReviewerRole::CodeQuality, "reviewer-combined-process"),
            ],
        )
        .await;
        let provider = DynamicReviewProvider::default();
        let error = review_candidate(
            &profile_floor.db,
            &provider,
            &profile_floor.candidate_id,
            "core",
        )
        .await
        .unwrap_err();
        match error {
            CanonicalReviewError::Fleet(fleet) => {
                assert_eq!(fleet.code(), "REVIEW_MODE_INSUFFICIENT");
            }
            other => panic!("unexpected error: {other}"),
        }
        assert_eq!(provider.calls(), 0);
        assert!(
            profile_floor
                .db
                .gate_for_candidate(&profile_floor.candidate_id)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn independent_legacy_plan_keeps_one_receipt_per_required_role() {
        let fixture = fixture(
            PlanningLane::Direct,
            "R0",
            ReviewPolicy {
                minimum_mode: ReviewMode::Combined,
                required_specializations: Vec::new(),
            },
            None,
            &[
                (ReviewerRole::Functional, "reviewer-functional-process"),
                (ReviewerRole::CodeQuality, "reviewer-code-quality-process"),
            ],
        )
        .await;
        let provider = DynamicReviewProvider::default();
        let gate = review_candidate(&fixture.db, &provider, &fixture.candidate_id, "core")
            .await
            .unwrap()
            .expect("independent review decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted, "{:?}", gate.reasons);
        assert_eq!(provider.calls(), 2, "one provider call per required role");
        let verdict_ids = fixture
            .db
            .gate_role_verdict_ids(&fixture.candidate_id)
            .await
            .unwrap();
        assert_eq!(verdict_ids.len(), 2);
        let (schema, count): (String, i64) = sqlx::query_as::query_as(
            "SELECT schema,COUNT(*) FROM role_verdicts WHERE validation='VALID' GROUP BY schema",
        )
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        assert_eq!(schema, REVIEW_RECEIPT_SCHEMA);
        assert_eq!(count, 2);
        let (role_count,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(DISTINCT json_extract(output_json,'$.reviewerRole')) FROM role_verdicts WHERE validation='VALID'",
        )
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        assert_eq!(role_count, 2);
    }

    #[tokio::test]
    async fn review_bundle_is_scoped_to_the_candidate_work_unit_and_projects_reviewer_evidence() {
        let fixture = fixture(
            PlanningLane::Direct,
            "R0",
            ReviewPolicy {
                minimum_mode: ReviewMode::Independent,
                required_specializations: Vec::new(),
            },
            None,
            &[
                (ReviewerRole::Functional, "reviewer-functional-process"),
                (ReviewerRole::CodeQuality, "reviewer-code-quality-process"),
            ],
        )
        .await;
        let (attempt_id, run_id, campaign_id): (String, String, String) = sqlx::query_as::query_as(
            "SELECT c.attempt_id,r.id,r.campaign_id
             FROM candidates c
             JOIN attempts a ON a.id=c.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE c.id=?1",
        )
        .bind(&fixture.candidate_id)
        .fetch_one(fixture.db.test_pool())
        .await
        .unwrap();
        let spec_json = json!({
            "revision": 1,
            "summary": "two-unit formal specification",
            "requirements": [
                {
                    "id": "REQ-001",
                    "workUnitId": "core-unit",
                    "statement": "change seed.txt",
                    "assertions": [{
                        "id": "ASR-001",
                        "kind": "ACCEPTANCE",
                        "statement": "seed.txt changes",
                        "checkId": "CHK-001"
                    }]
                },
                {
                    "id": "REQ-002",
                    "workUnitId": "docs-unit",
                    "statement": "write documentation",
                    "assertions": [{
                        "id": "ASR-002",
                        "kind": "ACCEPTANCE",
                        "statement": "docs exist",
                        "checkId": "CHK-002"
                    }]
                }
            ],
            "assumptions": [],
            "risks": [],
            "specSha256": "a".repeat(64),
        })
        .to_string();
        let spec_sha = crate::hashing::sha256_hex(&spec_json);
        sqlx::query::query(
            "INSERT INTO agent_campaign_specs
             (campaign_id,revision,graph_revision,spec_json,spec_sha256,created_by,created_at)
             VALUES (?1,1,1,?2,?3,'owner','2026-12-29T00:00:00Z')",
        )
        .bind(&campaign_id)
        .bind(&spec_json)
        .bind(&spec_sha)
        .execute(fixture.db.test_pool())
        .await
        .unwrap();
        let unit_spec_json = json!({
            "schema_version": 1,
            "objective": "change seed.txt in core-unit",
            "allowed_paths": ["seed.txt"],
            "excluded_paths": [],
            "checks": [],
        })
        .to_string();
        let unit_spec_sha = crate::hashing::sha256_hex(&unit_spec_json);
        sqlx::query::query(
            "INSERT INTO agent_campaign_work_units
             (campaign_id,graph_revision,unit_id,sequence,status,spec_revision,
              spec_sha256,unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,
              run_id,attempt_id,candidate_id,created_at,updated_at)
             VALUES (?1,1,'core-unit',0,'RUNNING',1,?2,?3,?4,'[\"seed.txt\"]','[]',
                     ?5,?6,?7,'2026-12-29T00:00:00Z','2026-12-29T00:00:00Z')",
        )
        .bind(&campaign_id)
        .bind(&spec_sha)
        .bind(&unit_spec_json)
        .bind(&unit_spec_sha)
        .bind(&run_id)
        .bind(&attempt_id)
        .bind(&fixture.candidate_id)
        .execute(fixture.db.test_pool())
        .await
        .unwrap();

        let provider = DynamicReviewProvider::default();
        let gate = review_candidate(&fixture.db, &provider, &fixture.candidate_id, "core")
            .await
            .unwrap()
            .expect("unit-scoped review decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted, "{:?}", gate.reasons);
        let requests = provider.calls.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests.iter() {
            let context = context_from_prompt(&request.system_prompt);
            let scoped_spec: serde_json::Value =
                serde_json::from_str(context["reviewBundle"]["spec"].as_str().unwrap()).unwrap();
            let requirements = scoped_spec["requirements"].as_array().unwrap();
            assert_eq!(requirements.len(), 1, "{scoped_spec}");
            assert_eq!(requirements[0]["id"], "REQ-001");
            assert_eq!(scoped_spec["workUnitScope"]["workUnitId"], "core-unit");
            assert_eq!(context["constraints"]["work_unit_id"], "core-unit");
            assert_eq!(context["handoffInputs"]["workUnitId"], "core-unit");
            assert!(
                context["scopeNote"]
                    .as_str()
                    .unwrap()
                    .contains("other WorkGraph units")
            );
        }
        let evidence = fixture
            .db
            .canonical_reviewer_evidence_view(&campaign_id, &fixture.candidate_id)
            .await
            .unwrap();
        assert_eq!(evidence.receipts.len(), 2);
        assert!(
            evidence
                .receipts
                .iter()
                .all(|receipt| receipt.result == "PASS" && receipt.evidence == "EXECUTED")
        );
        assert_eq!(evidence.independent_reviewer_count, 2);
        assert!(
            evidence
                .receipts
                .iter()
                .any(|receipt| receipt.role.as_deref() == Some("FUNCTIONAL"))
        );
        assert!(
            evidence
                .receipts
                .iter()
                .any(|receipt| receipt.role.as_deref() == Some("CODE_QUALITY"))
        );
        drop(requests);
        fixture.db.close().await;
        let _ = std::fs::remove_dir_all(&fixture.root);
    }

    use crate::agent_runtime::provider::FakeAgentProvider;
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
