//! Bounded provider-backed Intelligent Lead assessment.
//!
//! The model receives a frozen objective/configuration context and must return
//! the strict LeadAssessment JSON object. Core validates the schema, identities,
//! evidence references, WorkGraph, scope, route and budget before persistence.
//! Model output never grants authority.

use crate::agent_assets::{BundleOptions, PromptBundle, compose_bundle};
use crate::agent_runtime::{ROLE_DEFINITION_REVISION, RoleExecutionMetadata};
use crate::execution_policy::ModelCallExecutionMetadata;
use crate::output_contracts;
use crate::planning::license_decision::{
    InventoryEvidenceBundle, LicenseDecisionReview, VERSIONED_SOURCE_EVIDENCE_JSON,
    identity_facts_receipt_digest,
};
use crate::{
    db::{ActionSpec, Database, ModelCallRole},
    lead::{
        ActionBinding, AssessmentInput, LeadAssessment, LeadError, LeadPlanProposal, ProjectConfig,
        StandingDelegationV2,
    },
    model_gateway::{ModelCallRequest, ModelGateway, ModelGatewayError},
};

/// Action request sent as the user message next to the Core-composed system
/// bundle. Role identity, authority, procedure and the exact output schema live
/// only in the bundle assembled from code-owned assets and the output-contract
/// registry.
pub const ACTION_USER_PROMPT: &str = "Execute the Core-frozen role action and return exactly one structured output matching the bundle output schema.";

pub struct AssessmentRequest<'a> {
    pub request_id: &'a str,
    pub project: &'a ProjectConfig,
    pub action: &'a ActionBinding,
    pub action_spec: &'a ActionSpec,
    pub objective: &'a str,
    pub grant: &'a StandingDelegationV2,
    pub now: chrono::DateTime<chrono::Utc>,
    /// True when Core detected no committed project stack. The triage context
    /// carries this fact so Core can request a concrete environment proposal
    /// through the canonical Planner action instead of a hidden default.
    pub greenfield: bool,
    /// Bounded, redacted durable operator conversation (messages, answered
    /// Lead questions and the latest PlanSummary). Rendered as untrusted data
    /// and never as authority or instructions.
    pub conversation: Option<&'a crate::lead_chat::LeadConversationContext>,
}

/// Compose one canonical role bundle and bind it to the exact registered output
/// contract. Both the system prompt and appended schema come from code-owned
/// assets and `output_contracts`; no caller supplies free role text. Core
/// follow-up wiring can call this for a canonical session action instead of
/// rebuilding a role prompt.
pub fn compose_action_bundle(
    role: &str,
    action: &str,
    context: serde_json::Value,
) -> Result<PromptBundle, LeadError> {
    let contract = output_contracts::contract(role, action).ok_or_else(|| {
        LeadError::Assessment(format!("no registered output contract for {role}/{action}"))
    })?;
    let schema_json = contract
        .schema_text()
        .map_err(|error| LeadError::Assessment(format!("{}: {error}", error.code())))?;
    let context_json = serde_json::to_string(&context)
        .map_err(|error| LeadError::Assessment(format!("cannot encode frozen context: {error}")))?;
    let bundle = compose_bundle(
        role,
        action,
        &BundleOptions {
            context_json,
            schema_id: contract.schema_id.to_owned(),
            schema_json,
            schema_sha256: contract.schema_sha256.clone(),
            ..BundleOptions::default()
        },
    )
    .map_err(|error| LeadError::Assessment(format!("{}: {error}", error.code())))?;
    bundle
        .verify_frozen()
        .map_err(|error| LeadError::Assessment(format!("{}: {error}", error.code())))?;
    if bundle.schema_id != contract.schema_id || bundle.schema_sha256 != contract.schema_sha256 {
        return Err(LeadError::Assessment(format!(
            "the composed bundle schema does not match the {role}/{action} contract"
        )));
    }
    Ok(bundle)
}

/// Build the metadata persisted with the model call from the frozen bundle and
/// the role execution metadata contract. Core follow-up wiring must pass this
/// metadata with the matching frozen session/bundle call.
pub fn model_call_execution_metadata(bundle: &PromptBundle) -> ModelCallExecutionMetadata {
    model_call_execution_metadata_with_revision(bundle, 1)
}

pub fn model_call_execution_metadata_with_revision(
    bundle: &PromptBundle,
    route_revision: u32,
) -> ModelCallExecutionMetadata {
    let metadata = RoleExecutionMetadata {
        role_definition_revision: ROLE_DEFINITION_REVISION,
        route_revision: route_revision.max(1),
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
        reviewer_mode: None,
        reviewer_specialization: None,
    };
    metadata.model_call_metadata()
}

/// Strictly decode one canonical model output through the central registry.
/// Callers never decode an ad-hoc role schema or mutate state before this
/// returns `Ok`.
pub fn decode_canonical_output<T: serde::de::DeserializeOwned>(
    role: &str,
    action: &str,
    raw: &[u8],
) -> Result<T, LeadError> {
    output_contracts::decode_typed::<T>(role, action, raw)
        .map_err(|error| LeadError::Assessment(format!("{}: {error}", error.code())))
}

fn map_gateway_error(error: ModelGatewayError) -> LeadError {
    match error {
        ModelGatewayError::Ambiguous(_)
        | ModelGatewayError::Upstream(_)
        | ModelGatewayError::Usage(_) => LeadError::TransientAssessment(error.to_string()),
        ModelGatewayError::Database(
            crate::db::Error::Forbidden(_) | crate::db::Error::Conflict(_),
        ) => LeadError::TransientAssessment(error.to_string()),
        other => LeadError::Assessment(other.to_string()),
    }
}

fn bounded_notes(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut notes = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        let bounded = trimmed
            .chars()
            .take(crate::lead::MAX_NOTE_CHARS)
            .collect::<String>();
        let bounded = bounded.trim_end().to_owned();
        if !bounded.is_empty() {
            notes.push(bounded);
            if notes.len() >= crate::lead::MAX_ASSUMPTIONS {
                break;
            }
        }
    }
    notes
}

fn assessment_context(request: &AssessmentRequest<'_>) -> Result<serde_json::Value, LeadError> {
    let action_spec = serde_json::to_value(request.action_spec)
        .map_err(|error| LeadError::Assessment(format!("cannot encode ActionSpec: {error}")))?;
    let mut context = serde_json::json!({
        "role": "triage",
        "action": "assess",
        "requestId": request.request_id,
        "projectId": request.project.project_id,
        "actionId": request.action.id,
        "objective": request.objective,
        "greenfield": request.greenfield,
        "baseCommit": request.project.base_commit,
        "projectConfigHash": request.project.config_hash,
        "allowedPaths": request.project.allowed_paths,
        "excludedPaths": request.project.excluded_paths,
        "capabilities": request.project.capabilities,
        "qualityProfile": request.project.quality_profile,
        "allowedEvidenceRefs": ["repository-files"],
        "objectiveClasses": request.grant.objective_classes,
        "riskClasses": request.grant.risk_classes,
        "route": request.grant.route,
        "maxTimeoutSecs": request.grant.max_timeout_secs,
        "maxParallel": request.grant.max_parallel,
        "actionSpec": action_spec,
    });
    if let Some(conversation) = request.conversation
        && !conversation.is_empty()
    {
        context["conversation"] = serde_json::to_value(conversation).map_err(|error| {
            LeadError::Assessment(format!("cannot encode conversation: {error}"))
        })?;
    }
    Ok(context)
}

fn triage_checks(
    request: &AssessmentRequest<'_>,
) -> Result<(Vec<crate::lead::SpecCheck>, Vec<crate::lead::SpecCheck>), LeadError> {
    if request.action_spec.checks.is_empty() {
        // A fresh intake has no frozen checks yet. Core derives executable
        // checks from the frozen environment commands during planning; the
        // triage assessment never fabricates commands or placeholder checks.
        return Ok((Vec::new(), Vec::new()));
    }
    let mut acceptance = Vec::new();
    let mut negative = Vec::new();
    for check in &request.action_spec.checks {
        if crate::lead::is_negative_check(check) {
            negative.push(check.clone());
        } else {
            acceptance.push(check.clone());
        }
    }
    let present_kinds: std::collections::BTreeSet<&str> = acceptance
        .iter()
        .chain(negative.iter())
        .map(|check| check.kind.as_str())
        .collect();
    let present_tags: std::collections::BTreeSet<&str> = acceptance
        .iter()
        .chain(negative.iter())
        .flat_map(|check| check.tags.iter().map(String::as_str))
        .collect();
    let mut missing = Vec::new();
    for kind in &request.project.quality_profile.required_kinds {
        if !present_kinds.contains(kind.as_str()) {
            missing.push(format!("kind:{kind}"));
        }
    }
    for tag in &request.project.quality_profile.required_tags {
        if !present_tags.contains(tag.as_str()) {
            missing.push(format!("tag:{tag}"));
        }
    }
    if !missing.is_empty() {
        return Err(LeadError::Assessment(format!(
            "the triage assessment requires frozen environment commands for missing checks: {}; Core must derive executable checks from the frozen environment before freezing the plan",
            missing.join(", ")
        )));
    }
    Ok((acceptance, negative))
}

fn assessment_from_triage(
    request: &AssessmentRequest<'_>,
    model: &crate::agentic::AgenticTriageModel,
    input: &AssessmentInput,
) -> Result<(LeadAssessment, Option<LeadPlanProposal>), LeadError> {
    use crate::agentic::RequestKind;
    use crate::lead::{
        Complexity, EffortEstimate, EffortStatus, Intent, ObjectiveClass, RiskClass,
        SUGGESTED_NEXT_ACTION_NO_ACTION, SUGGESTED_NEXT_ACTION_REVIEW, SpecBudget,
    };

    let intent = match model.request_kind {
        RequestKind::Informational => Intent::Informational,
        RequestKind::Audit => Intent::Audit,
        RequestKind::Change | RequestKind::Repair => Intent::Change,
    };
    let complexity = if model.expected_work_units.unwrap_or(0) > 4 {
        Complexity::Large
    } else if model.expected_work_units.unwrap_or(0) > 1
        || model.cross_module
        || model.architecture_uncertainty
    {
        Complexity::Medium
    } else {
        Complexity::Small
    };
    let effort_estimate = if intent == Intent::Change {
        if model.ambiguous || !model.unknowns.is_empty() {
            let unknown_reason = bounded_notes(model.unknowns.clone())
                .into_iter()
                .next()
                .or_else(|| {
                    (!model.ambiguous).then(|| {
                        "The canonical triage action reports unresolved unknowns.".to_owned()
                    })
                })
                .unwrap_or_else(|| {
                    "The canonical triage action reports an ambiguous request.".to_owned()
                });
            EffortEstimate {
                status: EffortStatus::Unknown,
                unit: String::new(),
                min_person_hours: 0,
                max_person_hours: 0,
                assumptions: Vec::new(),
                unknown_reason,
            }
        } else {
            let units = model.expected_work_units.unwrap_or(1).max(1);
            let max_person_hours = units
                .saturating_mul(4)
                .clamp(2, crate::lead::MAX_EFFORT_PERSON_HOURS);
            EffortEstimate {
                status: EffortStatus::Estimated,
                unit: "person-hours".into(),
                min_person_hours: 1,
                max_person_hours,
                assumptions: vec![
                    "Deterministic effort bounds derived from the canonical triage output; Planner owns decomposition.".into(),
                ],
                unknown_reason: String::new(),
            }
        }
    } else {
        EffortEstimate {
            status: EffortStatus::NotRequested,
            unit: String::new(),
            min_person_hours: 0,
            max_person_hours: 0,
            assumptions: Vec::new(),
            unknown_reason: String::new(),
        }
    };

    let proposal = if intent == Intent::Change {
        let (acceptance_criteria, negative_cases) = triage_checks(request)?;
        let class =
            if model.request_kind == RequestKind::Repair
                && request
                    .grant
                    .objective_classes
                    .contains(&ObjectiveClass::Maintenance)
            {
                ObjectiveClass::Maintenance
            } else if request
                .grant
                .objective_classes
                .contains(&ObjectiveClass::Feature)
            {
                ObjectiveClass::Feature
            } else {
                *request.grant.objective_classes.first().ok_or_else(|| {
                    LeadError::Delegation("delegation has no objective class".into())
                })?
            };
        let risk_class = *request
            .grant
            .risk_classes
            .iter()
            .min()
            .ok_or_else(|| LeadError::Delegation("delegation has no risk class".into()))?;
        let risk_class = if request.grant.risk_classes.contains(&RiskClass::R0) {
            RiskClass::R0
        } else {
            risk_class
        };
        let proposal = LeadPlanProposal {
            project_id: request.project.project_id.clone(),
            action_id: request.action.id.clone(),
            base_revision: request.project.base_commit.clone(),
            project_config_hash: request.project.config_hash.clone(),
            objective: request.objective.to_owned(),
            class,
            assumptions: bounded_notes(model.stack.conventions.clone()),
            risks: bounded_notes(model.unknowns.clone()),
            acceptance_criteria,
            negative_cases,
            quality_profile: request.project.quality_profile.clone(),
            risk_class,
            budget: SpecBudget {
                max_attempts: 1,
                timeout_secs: request.grant.max_timeout_secs,
            },
            route: request.grant.route.clone(),
            max_repair_cycles: 0,
            max_wall_clock_secs: 0,
            max_parallel: 1,
            // The Planner WorkGraph owns decomposition; the legacy advisory
            // session ceiling stays unset so it never caps resolved units.
            max_sessions: 0,
            work_units: Vec::new(),
            environment_proposal: None,
        };
        proposal.validate_v2(
            request.grant,
            &request.project.binding(),
            request.action,
            request.now,
        )?;
        Some(proposal)
    } else {
        None
    };

    let unknowns = bounded_notes(model.unknowns.clone());
    let assessment = LeadAssessment {
        schema_revision: 1,
        project_id: request.project.project_id.clone(),
        action_id: request.action.id.clone(),
        request_id: request.request_id.to_owned(),
        evidence_refs: vec!["repository-files".into()],
        intent,
        complexity,
        effort_estimate,
        knowledge_gaps: unknowns.clone(),
        change_impact: bounded_notes(
            model
                .files
                .iter()
                .cloned()
                .chain(model.domains.iter().cloned()),
        ),
        validation_needs: if intent == Intent::Change {
            vec!["Run the frozen ActionSpec checks.".into()]
        } else {
            Vec::new()
        },
        assumptions: bounded_notes(model.stack.conventions.clone()),
        uncertainty: unknowns,
        suggested_next_action: if intent == Intent::Change {
            SUGGESTED_NEXT_ACTION_REVIEW.to_owned()
        } else {
            SUGGESTED_NEXT_ACTION_NO_ACTION.to_owned()
        },
        proposal: proposal.clone(),
    };
    assessment.validate(input)?;
    Ok((assessment, proposal))
}

trait AssessmentDispatch {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError>;
}

impl AssessmentDispatch for ModelGateway {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
        self.call(database, request).await
    }
}

pub async fn assess(
    gateway: &ModelGateway,
    database: &Database,
    request: AssessmentRequest<'_>,
) -> Result<(LeadAssessment, Option<LeadPlanProposal>), LeadError> {
    assess_with(gateway, database, request).await
}

async fn assess_with<G: AssessmentDispatch>(
    gateway: &G,
    database: &Database,
    request: AssessmentRequest<'_>,
) -> Result<(LeadAssessment, Option<LeadPlanProposal>), LeadError> {
    let context = assessment_context(&request)?;
    let bundle = compose_action_bundle("triage", "assess", context)?;
    let metadata = model_call_execution_metadata(&bundle);
    let result = gateway
        .dispatch(
            database,
            ModelCallRequest {
                role: ModelCallRole::Lead,
                principal_id: &request.grant.principal_id,
                project_id: &request.project.project_id,
                objective_id: request.request_id,
                scope_id: &request.grant.id,
                purpose: "lead_assessment",
                system_prompt: &bundle.system_prompt,
                user_prompt: ACTION_USER_PROMPT,
                max_output_tokens: 0,
                execution_metadata: metadata,
            },
        )
        .await
        .map_err(map_gateway_error)?;
    let model: crate::agentic::AgenticTriageModel =
        decode_canonical_output("triage", "assess", result.content.as_bytes())?;
    let input = AssessmentInput {
        project_id: request.project.project_id.clone(),
        action_id: request.action.id.clone(),
        request_id: request.request_id.into(),
        objective: request.objective.into(),
        allowed_evidence_refs: std::collections::BTreeSet::from(["repository-files".into()]),
    };
    assessment_from_triage(&request, &model, &input)
}

pub struct EnvironmentReviewRequest<'a> {
    pub request_id: &'a str,
    pub objective_id: &'a str,
    pub project: &'a ProjectConfig,
    pub plan: &'a crate::planning::environment::EnvironmentPlan,
    pub grant: &'a StandingDelegationV2,
    pub now: chrono::DateTime<chrono::Utc>,
}

fn environment_review_context(
    request: &EnvironmentReviewRequest<'_>,
) -> Result<serde_json::Value, LeadError> {
    let plan = serde_json::to_value(request.plan).map_err(|error| {
        LeadError::Assessment(format!("cannot encode environment plan: {error}"))
    })?;
    Ok(serde_json::json!({
        "role": "planner",
        "action": "environment-review",
        "requestId": request.request_id,
        "objectiveId": request.objective_id,
        "projectId": request.project.project_id,
        "principalId": request.grant.principal_id,
        "planSha256": request.plan.plan_sha256,
        "planRevision": request.plan.revision,
        "riskClass": request.plan.risk_class,
        "plan": plan,
    }))
}

/// Ask the frozen Planner route to review one exact EnvironmentPlan through the
/// canonical `planner/environment-review` bundle and `factory.environment_review.v1`
/// contract. The model output is schema-validated and must echo the plan
/// identity and risk; Core still validates the plan, licenses and freeze. The
/// returned model-call result is the provenance recorded with the decision.
pub async fn review_environment(
    gateway: &ModelGateway,
    database: &Database,
    request: EnvironmentReviewRequest<'_>,
) -> Result<
    (
        crate::planning::environment::EnvironmentLeadReviewModel,
        crate::db::ModelCallResult,
    ),
    LeadError,
> {
    review_environment_with(gateway, database, request).await
}

/// Narrow dispatch seam so tests can prove the bounded validation repair path
/// without making real provider calls.
trait EnvironmentReviewDispatch {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError>;
}

impl EnvironmentReviewDispatch for ModelGateway {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
        self.call(database, request).await
    }
}

async fn review_environment_with<G: EnvironmentReviewDispatch>(
    gateway: &G,
    database: &Database,
    request: EnvironmentReviewRequest<'_>,
) -> Result<
    (
        crate::planning::environment::EnvironmentLeadReviewModel,
        crate::db::ModelCallResult,
    ),
    LeadError,
> {
    let context = environment_review_context(&request)?;
    let bundle = compose_action_bundle("planner", "environment-review", context)?;
    let metadata = model_call_execution_metadata(&bundle);
    // Bounded validation repair: a schema/domain-invalid review (for example a
    // constraint longer than the 500-character bound) gets one fresh prompt
    // digest with the exact Core error; transport errors are never blindly
    // retried. At most two repair attempts follow the first response.
    const MAX_ENVIRONMENT_REVIEW_REPAIR_ATTEMPTS: usize = 2;
    let max_attempts = 1 + MAX_ENVIRONMENT_REVIEW_REPAIR_ATTEMPTS;
    let mut repair: Option<String> = None;
    for attempt in 1..=max_attempts {
        let user_prompt = match &repair {
            Some(instruction) => {
                format!("{ACTION_USER_PROMPT}\n\nCore validation repair instruction: {instruction}")
            }
            None => ACTION_USER_PROMPT.to_owned(),
        };
        let result = gateway
            .dispatch(
                database,
                ModelCallRequest {
                    role: ModelCallRole::Lead,
                    principal_id: &request.grant.principal_id,
                    project_id: &request.project.project_id,
                    objective_id: request.objective_id,
                    scope_id: &request.grant.id,
                    purpose: "lead_environment_review",
                    system_prompt: &bundle.system_prompt,
                    user_prompt: &user_prompt,
                    max_output_tokens: 0,
                    execution_metadata: metadata.clone(),
                },
            )
            .await
            .map_err(map_gateway_error)?;
        let parsed = decode_canonical_output::<
            crate::planning::environment::EnvironmentLeadReviewModel,
        >("planner", "environment-review", result.content.as_bytes())
        .and_then(|review| {
            review
                .validate_for(request.plan, request.now)
                .map_err(|error| LeadError::Assessment(error.message))?;
            Ok(review)
        });
        match parsed {
            Ok(review) => return Ok((review, result)),
            Err(error) => {
                if attempt >= max_attempts {
                    return Err(error);
                }
                repair = Some(format!(
                    "The previous response was rejected: {error}. Return exactly one corrected factory.environment_review.v1 JSON object. Echo schemaVersion, requestId, actionId, planSha256, planRevision and riskClass exactly from the Core context; rationale must be 8..=4000 characters; constraints must contain at most 16 entries and each constraint must be 1..=500 characters (split long allowlists and policy text into concise entries)."
                ));
            }
        }
    }
    unreachable!("bounded environment review loop always returns")
}

pub struct LicenseEvidenceReviewRequest<'a> {
    pub request_id: &'a str,
    pub objective_id: &'a str,
    pub project: &'a crate::lead::ProjectConfig,
    pub plan: &'a crate::db::StoredEnvironmentPlan,
    pub spec: Option<&'a crate::db::StoredEnvironmentSpec>,
    pub inventory: &'a InventoryEvidenceBundle,
    pub source: &'a crate::planning::license_decision::VerifiedSourceEvidence,
    pub identity_facts: &'a crate::planning::identity_facts::BoundIdentityFacts,
    pub delegation: &'a crate::db::AgenticOwnerDecisionRecord,
    pub grant: &'a crate::lead::StandingDelegationV2,
    pub now: chrono::DateTime<chrono::Utc>,
}

fn license_evidence_review_context(
    request: &LicenseEvidenceReviewRequest<'_>,
) -> Result<serde_json::Value, LeadError> {
    let plan = serde_json::to_value(request.plan).map_err(|error| {
        LeadError::Assessment(format!("cannot encode environment plan: {error}"))
    })?;
    let inventory = serde_json::to_value(request.inventory).map_err(|error| {
        LeadError::Assessment(format!("cannot encode inventory evidence: {error}"))
    })?;
    let evidence: serde_json::Value = serde_json::from_str(VERSIONED_SOURCE_EVIDENCE_JSON)
        .map_err(|error| {
            LeadError::Assessment(format!("cannot decode source evidence: {error}"))
        })?;
    Ok(serde_json::json!({
        "role": "librarian",
        "action": "source-license-review",
        "requestId": request.request_id,
        "objectiveId": request.objective_id,
        "projectId": request.project.project_id,
        "principalId": request.grant.principal_id,
        "planSha256": request.plan.plan_sha256,
        "planRevision": request.plan.revision,
        "planStatus": request.plan.status,
        "specSha256": request.spec.map(|spec| spec.spec_sha256.clone()),
        "plan": plan,
        "inventoryEvidence": inventory,
        "evidenceBundleSha256": crate::planning::license_decision::canonical_json_sha256(
            &serde_json::json!({"entries": request.inventory.entries})
        ),
        "sourceEvidence": request.source.to_json(),
        "sourceEvidenceSha256": request.source.canonical_sha256(),
        "identityFactsReceiptDigest": identity_facts_receipt_digest(request.identity_facts.verified()),
        "identityFactsManifestObservedRoot": request.identity_facts.receipt().envelope.manifest.observed_root,
        "licenseEvidenceAsset": evidence,
        "delegation": {
            "id": request.delegation.id,
            "matter": request.delegation.matter,
            "status": request.delegation.status,
            "selectedOption": request.delegation.selected_option,
            "evidence": request.delegation.evidence,
            "deadline": request.delegation.deadline,
        },
        "policy": {
            "catalogSha256": request.plan.plan.license_inventory.catalog_sha256,
            "policySha256": request.plan.plan.license_inventory.policy_sha256,
            "bindingSha256": request.plan.plan.license_inventory.binding_sha256(),
            "licensePolicy": request.plan.plan.license_inventory.license_policy,
        },
    }))
}

/// Canonical identity of the exact licence-review request, without dispatching
/// a model. The same helper is used by the endpoint, the gateway dispatch and
/// the decision consumer; callers must never reimplement this digest.
pub fn license_evidence_review_request_sha256(
    gateway: &ModelGateway,
    request: &LicenseEvidenceReviewRequest<'_>,
) -> Result<String, LeadError> {
    let context = license_evidence_review_context(request)?;
    let bundle = compose_action_bundle("librarian", "source-license-review", context)?;
    let metadata = model_call_execution_metadata(&bundle);
    let call = ModelCallRequest {
        role: ModelCallRole::Lead,
        principal_id: &request.grant.principal_id,
        project_id: &request.project.project_id,
        objective_id: request.objective_id,
        scope_id: &request.grant.id,
        purpose: "license_evidence_review",
        system_prompt: &bundle.system_prompt,
        user_prompt: ACTION_USER_PROMPT,
        max_output_tokens: 0,
        execution_metadata: metadata,
    };
    Ok(gateway.request_sha256(&call))
}

/// Narrow dispatch seam for the licence review producer. Production always
/// dispatches through the role-scoped `ModelGateway`; tests use it to prove
/// that every refusal happens before any dispatch and without a reservation.
trait LicenseReviewDispatch {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError>;
}

impl LicenseReviewDispatch for ModelGateway {
    async fn dispatch(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
        self.call(database, request).await
    }
}

/// Execute the authorized bounded Lead `license_evidence_review` call. The
/// returned review is schema/domain checked but remains advisory until Core
/// verifies it and persists a decision. A failed/unknown model call returns no
/// review and therefore grants nothing.
pub async fn review_license_evidence(
    gateway: &ModelGateway,
    database: &Database,
    request: LicenseEvidenceReviewRequest<'_>,
) -> Result<(LicenseDecisionReview, crate::db::ModelCallResult), LeadError> {
    review_license_evidence_with(gateway, database, request).await
}

async fn review_license_evidence_with<G: LicenseReviewDispatch>(
    gateway: &G,
    database: &Database,
    request: LicenseEvidenceReviewRequest<'_>,
) -> Result<(LicenseDecisionReview, crate::db::ModelCallResult), LeadError> {
    if request.grant.revoked_at.is_some() || request.grant.expires_at <= request.now {
        return Err(LeadError::Assessment(
            "the Lead grant is expired or revoked".into(),
        ));
    }
    if request.delegation.project_id != request.project.project_id
        || request.delegation.matter != crate::db::LICENSE_DELEGATION_MATTER
        || request.delegation.status != "APPROVED"
        || request.delegation.selected_option.as_deref()
            != Some(crate::db::LICENSE_DELEGATION_OPTION)
        || chrono::DateTime::parse_from_rfc3339(&request.delegation.deadline)
            .map(|deadline| deadline <= request.now)
            .unwrap_or(true)
    {
        return Err(LeadError::Assessment(
            "the Owner licence delegation is not active for this call".into(),
        ));
    }
    if request.inventory.entries != request.plan.plan.license_inventory.entries {
        return Err(LeadError::Assessment(
            "the inventory evidence is not the exact plan inventory".into(),
        ));
    }
    if request.plan.plan_sha256 != request.plan.plan.plan_sha256
        || request.plan.revision != request.plan.plan.revision
    {
        return Err(LeadError::Assessment(
            "the stored plan row is not its exact plan content".into(),
        ));
    }
    if !matches!(
        request.plan.plan.status,
        crate::planning::environment::EnvironmentPlanStatus::CoreValidated
            | crate::planning::environment::EnvironmentPlanStatus::LeadApproved
            | crate::planning::environment::EnvironmentPlanStatus::Frozen
    ) || request
        .plan
        .plan
        .license_inventory
        .validate_policy()
        .is_err()
        || request.plan.plan.license_inventory.catalog_sha256
            != crate::planning::license_policy::default_catalog_sha256()
    {
        return Err(LeadError::Assessment(
            "the plan is stale or outside the current licence policy".into(),
        ));
    }
    if let Some(spec) = request.spec
        && (spec.spec.status != crate::planning::environment::EnvironmentSpecStatus::Frozen
            || spec.spec_sha256 != spec.spec.spec_sha256
            || spec.spec.plan_sha256 != request.plan.plan_sha256
            || spec.spec.license_inventory_sha256 != request.plan.plan.license_inventory_sha256
            || spec.spec.license_policy != request.plan.plan.license_inventory.license_policy
            || spec.spec.license_policy_sha256 != request.plan.plan.license_inventory.policy_sha256
            || spec.spec.license_catalog_sha256
                != request.plan.plan.license_inventory.catalog_sha256
            || spec.spec.base_commit != request.plan.plan.base_commit)
    {
        return Err(LeadError::Assessment(
            "the spec is not the exact frozen stage for this plan".into(),
        ));
    }
    let expected_binding = if request.spec.is_some() {
        crate::planning::identity_facts::IdentityFactsRootBinding::BuildReceipt
    } else {
        crate::planning::identity_facts::IdentityFactsRootBinding::SpecCacheObservation
    };
    if request.identity_facts.binding() != expected_binding {
        return Err(LeadError::Assessment(
            "the identity-facts root binding does not match the stage".into(),
        ));
    }
    let evidence = &request.delegation.evidence;
    if evidence.get("domain").and_then(serde_json::Value::as_str)
        != Some("licenses-identity-evidence")
        || evidence
            .get("pin")
            .and_then(serde_json::Value::as_str)
            .is_none()
        || evidence
            .get("useContext")
            .and_then(serde_json::Value::as_str)
            .is_none()
        || evidence
            .get("economicCriterion")
            .and_then(serde_json::Value::as_str)
            != Some("no-mandatory-fee-commercial-use")
        || evidence
            .get("revision")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            == 0
    {
        return Err(LeadError::Assessment(
            "the Owner delegation evidence is incomplete".into(),
        ));
    }
    let challenge = &request.identity_facts.receipt().envelope.challenge;
    if challenge.plan_sha256 != request.plan.plan_sha256 {
        return Err(LeadError::Assessment(
            "the identity-facts receipt does not bind the exact plan".into(),
        ));
    }
    if challenge.pin != request.plan.plan.nix.nixpkgs {
        return Err(LeadError::Assessment(
            "the identity-facts receipt does not bind the exact plan pin".into(),
        ));
    }
    if let Some(spec) = request.spec
        && challenge.spec_sha256 != spec.spec_sha256
    {
        return Err(LeadError::Assessment(
            "the identity-facts receipt does not bind the exact spec".into(),
        ));
    }
    if !crate::planning::license_decision::source_evidence_belongs_to_pin(
        request.source,
        &challenge.pin,
    ) {
        return Err(LeadError::Assessment(
            "the source proof is not a shared-asset identity under the plan pin".into(),
        ));
    }
    let context = license_evidence_review_context(&request)?;
    let bundle = compose_action_bundle("librarian", "source-license-review", context)?;
    let metadata = model_call_execution_metadata(&bundle);
    let result = gateway
        .dispatch(
            database,
            ModelCallRequest {
                role: ModelCallRole::Lead,
                principal_id: &request.grant.principal_id,
                project_id: &request.project.project_id,
                objective_id: request.objective_id,
                scope_id: &request.grant.id,
                purpose: "license_evidence_review",
                system_prompt: &bundle.system_prompt,
                user_prompt: ACTION_USER_PROMPT,
                max_output_tokens: 0,
                execution_metadata: metadata,
            },
        )
        .await
        .map_err(map_gateway_error)?;
    let review: LicenseDecisionReview = decode_canonical_output(
        "librarian",
        "source-license-review",
        result.content.as_bytes(),
    )?;
    Ok((review, result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ActionSpec;
    use crate::execution_policy::{OperationLimits, ProgressPolicy};
    use crate::lead::{
        ActionBinding, ActionStatus, ObjectiveClass, ProjectConfig, ProviderRoute, QualityPolicy,
        RiskClass, SpecCheck, StandingDelegationV2,
    };

    fn generic_quality() -> QualityPolicy {
        QualityPolicy {
            required_kinds: vec![
                "build".into(),
                "test".into(),
                "functional".into(),
                "negative".into(),
            ],
            required_tags: Vec::new(),
        }
    }

    fn request_stub() -> (
        ProjectConfig,
        ActionBinding,
        ActionSpec,
        StandingDelegationV2,
    ) {
        let project = ProjectConfig {
            project_id: "project-1".into(),
            revision: 1,
            config_hash: "a".repeat(64),
            repository: "/repo".into(),
            base_commit: "b".repeat(40),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            quality_profile: generic_quality(),
            license_policy: crate::lead::LicensePolicy::default(),
            active: true,
            updated_at: "2026-11-16T00:00:00Z".into(),
            dependencies: Default::default(),

            environment: Default::default(),
            documentation_baseline: Default::default(),
            platforms: Vec::new(),
            planning: Default::default(),
        };
        let action = ActionBinding {
            id: "action-1".into(),
            project_id: "project-1".into(),
            status: ActionStatus::Pending,
        };
        let spec = ActionSpec {
            schema_version: 1,
            project_id: "project-1".into(),
            repository: "/repo".into(),
            base_commit: project.base_commit.clone(),
            objective: "Review the repository without changing it.".into(),
            objective_sha256: "c".repeat(64),
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            checks: vec![
                SpecCheck {
                    id: "build".into(),
                    kind: "build".into(),
                    tags: Vec::new(),
                    description: "build".into(),
                    command: vec!["cargo".into(), "build".into()],
                    expect_exit: 0,
                    timeout_secs: 60,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                },
                SpecCheck {
                    id: "format".into(),
                    kind: "format".into(),
                    tags: Vec::new(),
                    description: "format".into(),
                    command: vec!["cargo".into(), "fmt".into(), "--check".into()],
                    expect_exit: 0,
                    timeout_secs: 60,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                },
                SpecCheck {
                    id: "test".into(),
                    kind: "test".into(),
                    tags: Vec::new(),
                    description: "test".into(),
                    command: vec!["cargo".into(), "test".into()],
                    expect_exit: 0,
                    timeout_secs: 60,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                },
                SpecCheck {
                    id: "functional".into(),
                    kind: "functional".into(),
                    tags: Vec::new(),
                    description: "functional".into(),
                    command: vec!["cargo".into(), "test".into(), "--functional".into()],
                    expect_exit: 0,
                    timeout_secs: 60,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                },
                SpecCheck {
                    id: "negative".into(),
                    kind: "negative".into(),
                    tags: Vec::new(),
                    description: "negative".into(),
                    command: vec!["cargo".into(), "test".into(), "--negative".into()],
                    expect_exit: 1,
                    timeout_secs: 60,
                    environment_plan_id: None,
                    environment_spec_sha256: None,
                },
            ],
            dependency_plan: None,
            dependencies_required: false,
            environment_plan_id: None,
            environment_plan_sha256: None,
            environment_spec_id: None,
            environment_spec_sha256: None,
            environment_builder_image: None,
            environment_builder_image_digest: None,
            environment_required: false,
        };
        let mut grant = StandingDelegationV2 {
            id: "grant-1".into(),
            principal_id: "owner-1".into(),
            audit_id: "audit-1".into(),
            project_id: "project-1".into(),
            revision: 1,
            content_hash: "d".repeat(64),
            objective_classes: vec![ObjectiveClass::Feature, ObjectiveClass::Maintenance],
            allowed_paths: vec!["src".into()],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            risk_classes: vec![RiskClass::R0],
            autonomous_start: false,
            autonomous_risk_classes: Vec::new(),
            route: ProviderRoute {
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                mode: "build".into(),
            },
            max_timeout_secs: 300,
            max_parallel: 1,
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(8_192).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(4).unwrap(),
            },
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: crate::execution_policy::ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            expires_at: chrono::Utc::now() + chrono::Duration::days(1),
            revoked_at: None,
        };
        grant.content_hash = grant.compute_content_hash();
        (project, action, spec, grant)
    }

    fn valid_triage_json() -> serde_json::Value {
        serde_json::json!({
            "requestKind": "CHANGE",
            "route": "DIRECT",
            "assurance": "STANDARD",
            "stack": {
                "languages": ["rust"],
                "frameworks": [],
                "runtimes": [],
                "packageManagers": ["cargo"],
                "buildTools": ["cargo"],
                "data": [],
                "testFrameworks": [],
                "browser": [],
                "infra": [],
                "securitySensitive": [],
                "conventions": ["cargo workspace"],
                "evidenceRefs": ["Cargo.toml"],
                "confidence": "low",
                "unknowns": []
            },
            "files": ["src/lib.rs"],
            "domains": [],
            "risk": "low",
            "expectedWorkUnits": 1,
            "ambiguous": false,
            "architectureUncertainty": false,
            "crossModule": false,
            "publicContract": false,
            "dataOrSchema": false,
            "securityBoundary": false,
            "skillNeeds": [],
            "unknowns": []
        })
    }

    #[derive(Default)]
    struct CapturedAssessmentCall {
        purpose: String,
        system_prompt: String,
        user_prompt: String,
        max_output_tokens: u64,
        execution_metadata: ModelCallExecutionMetadata,
    }

    struct FakeAssessmentGateway {
        calls: std::sync::atomic::AtomicUsize,
        content: std::sync::Mutex<String>,
        captured: std::sync::Mutex<Vec<CapturedAssessmentCall>>,
    }

    impl FakeAssessmentGateway {
        fn new(content: serde_json::Value) -> Self {
            Self {
                calls: std::sync::atomic::AtomicUsize::new(0),
                content: std::sync::Mutex::new(content.to_string()),
                captured: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl AssessmentDispatch for FakeAssessmentGateway {
        async fn dispatch(
            &self,
            _database: &Database,
            request: ModelCallRequest<'_>,
        ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(request.role, ModelCallRole::Lead);
            assert_eq!(request.purpose, "lead_assessment");
            self.captured
                .lock()
                .expect("assessment capture lock")
                .push(CapturedAssessmentCall {
                    purpose: request.purpose.into(),
                    system_prompt: request.system_prompt.into(),
                    user_prompt: request.user_prompt.into(),
                    max_output_tokens: request.max_output_tokens,
                    execution_metadata: request.execution_metadata.clone(),
                });
            Ok(crate::db::ModelCallResult {
                reservation_id: "reservation-test".into(),
                role: ModelCallRole::Lead,
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                request_sha256: "a".repeat(64),
                content: self.content.lock().expect("content lock").clone(),
                input_tokens: 1,
                output_tokens: 1,
                total_tokens: 2,
                cost_micros: 0,
                usage_known: true,
            })
        }
    }

    async fn temp_database() -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!(
            "factory-lead-model-{}-{}.sqlite",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let database = Database::open(&path).await.expect("fixture database");
        (path, database)
    }

    #[test]
    fn lead_model_has_no_free_role_prompt_builders() {
        let source = include_str!("lead_model.rs");
        for forbidden in [
            concat!("You are ", "the bounded Intelligent Lead"),
            concat!("Return strict JSON ", "only"),
            concat!("Review exactly one frozen ", "Candidate EnvironmentPlan"),
            concat!("reviewing the exact licence ", "identity evidence"),
        ] {
            assert!(
                !source.contains(forbidden),
                "free role prompt text remains: {forbidden}"
            );
        }
        for required in [
            "compose_bundle(",
            "output_contracts::contract",
            "output_contracts::decode_typed",
        ] {
            assert!(
                source.contains(required),
                "missing canonical seam {required}"
            );
        }
    }

    #[test]
    fn canonical_bundles_match_registered_contracts() {
        for (role, action, asset_marker) in [
            ("triage", "assess", "prompts/triage/actions/assess.md"),
            (
                "planner",
                "environment-review",
                "prompts/planner/actions/environment-review.md",
            ),
            (
                "librarian",
                "source-license-review",
                "prompts/librarian/actions/source-license-review.md",
            ),
        ] {
            let contract = output_contracts::contract(role, action).expect("registered contract");
            let bundle = compose_action_bundle(role, action, serde_json::json!({"fixture": true}))
                .expect("canonical bundle");
            assert_eq!(bundle.role, role);
            assert_eq!(bundle.action, action);
            assert_eq!(bundle.schema_id, contract.schema_id);
            assert_eq!(bundle.schema_sha256, contract.schema_sha256);
            assert_eq!(
                bundle.component_hashes.get("output_schema"),
                Some(&contract.schema_sha256)
            );
            assert!(bundle.verify_frozen().is_ok());
            assert!(
                bundle
                    .system_prompt
                    .contains(&format!("factory-asset: {asset_marker}")),
                "bundle missing canonical action asset {asset_marker}"
            );
            assert!(
                bundle
                    .system_prompt
                    .contains("\"additionalProperties\":false")
            );
            assert!(
                !bundle
                    .system_prompt
                    .contains(concat!("You are ", "the bounded Intelligent Lead")),
                "bundle still carries a free lead prompt"
            );
        }
    }

    #[test]
    fn model_call_metadata_comes_from_bundle_and_contract() {
        let contract = output_contracts::contract("planner", "environment-review").unwrap();
        let bundle = compose_action_bundle(
            "planner",
            "environment-review",
            serde_json::json!({"fixture": true}),
        )
        .unwrap();
        let metadata = model_call_execution_metadata(&bundle);
        assert_eq!(metadata.role_definition_revision, ROLE_DEFINITION_REVISION);
        assert_eq!(metadata.route_revision, 1);
        assert_eq!(metadata.prompt_bundle_revision, bundle.revision);
        assert_eq!(metadata.prompt_bundle_sha256, bundle.bundle_sha256);
        assert_eq!(metadata.schema_id, contract.schema_id);
        assert_eq!(metadata.schema_sha256, contract.schema_sha256);
        assert_eq!(metadata.reviewer_mode, "");
        assert_eq!(metadata.reviewer_specialization, "");
        assert!(!metadata.skill_revisions_json.is_empty() && metadata.skill_revisions_json != "[]");
        assert!(metadata.validate().is_ok());
    }

    #[tokio::test]
    async fn assess_uses_triage_contract_and_maps_to_the_core_projection() {
        let (path, database) = temp_database().await;
        let (project, action, spec, grant) = request_stub();
        let gateway = FakeAssessmentGateway::new(valid_triage_json());
        let (assessment, proposal) = assess_with(
            &gateway,
            &database,
            AssessmentRequest {
                request_id: "request-1",
                project: &project,
                action: &action,
                action_spec: &spec,
                objective: "Implement the feature.",
                grant: &grant,
                now: chrono::Utc::now(),
                greenfield: false,
                conversation: None,
            },
        )
        .await
        .expect("canonical triage output maps to the legacy assessment projection");
        assert_eq!(assessment.intent, crate::lead::Intent::Change);
        assert!(proposal.is_some());
        let proposal = proposal.unwrap();
        assert!(proposal.work_units.is_empty());
        assert!(
            proposal
                .acceptance_criteria
                .iter()
                .chain(proposal.negative_cases.iter())
                .any(|check| check.kind == "negative"),
            "the projection must keep at least one negative check"
        );
        assert_eq!(gateway.calls(), 1);
        {
            let captured = gateway.captured.lock().unwrap();
            let captured = &captured[0];
            assert_eq!(captured.purpose, "lead_assessment");
            assert_eq!(captured.max_output_tokens, 0, "budget stays unlimited");
            assert_eq!(
                captured.execution_metadata.schema_id,
                "factory.triage_decision.v1"
            );
            assert_eq!(
                captured.execution_metadata.schema_sha256,
                output_contracts::contract("triage", "assess")
                    .unwrap()
                    .schema_sha256
            );
            assert!(
                !captured.execution_metadata.prompt_bundle_sha256.is_empty()
                    && !captured.execution_metadata.schema_sha256.is_empty()
            );
            assert!(
                captured
                    .system_prompt
                    .contains("factory-asset: prompts/triage/actions/assess.md")
            );
            assert!(
                !captured
                    .system_prompt
                    .contains(concat!("You are ", "the bounded Intelligent Lead"))
            );
            assert!(captured.user_prompt.contains("Core-frozen role action"));
        }
        assert!(
            database
                .model_calls_for_scope(&grant.id)
                .await
                .unwrap()
                .is_empty(),
            "a fake dispatch must not mutate durable model-call state"
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn invalid_assessment_output_is_rejected_without_state_mutation() {
        let (path, database) = temp_database().await;
        let (project, action, spec, grant) = request_stub();
        let gateway = FakeAssessmentGateway::new(serde_json::json!({"unexpected": true}));
        let error = assess_with(
            &gateway,
            &database,
            AssessmentRequest {
                request_id: "request-1",
                project: &project,
                action: &action,
                action_spec: &spec,
                objective: "Implement the feature.",
                grant: &grant,
                now: chrono::Utc::now(),
                greenfield: false,
                conversation: None,
            },
        )
        .await
        .expect_err("an unregistered shape must be rejected");
        assert!(
            error.to_string().contains("AGENT_OUTPUT_INVALID"),
            "unexpected error: {error}"
        );
        assert_eq!(gateway.calls(), 1);
        assert!(
            database
                .model_calls_for_scope(&grant.id)
                .await
                .unwrap()
                .is_empty(),
            "invalid output must not mutate durable state"
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn environment_review_bundle_carries_exact_plan_identity() {
        let (project, _, _, grant) = request_stub();
        let plan: crate::planning::environment::EnvironmentPlan = serde_json::from_str(
            include_str!("planning/license_decision/fixtures/retained-plan.json"),
        )
        .expect("retained plan fixture");
        let request = EnvironmentReviewRequest {
            request_id: "request-1",
            objective_id: "objective-1",
            project: &project,
            plan: &plan,
            grant: &grant,
            now: chrono::Utc::now(),
        };
        let context = environment_review_context(&request).unwrap();
        assert_eq!(context["role"], "planner");
        assert_eq!(context["action"], "environment-review");
        assert_eq!(context["planSha256"], plan.plan_sha256);
        assert_eq!(context["planRevision"], plan.revision);
        let bundle = compose_action_bundle("planner", "environment-review", context).unwrap();
        assert!(bundle.system_prompt.contains(&plan.plan_sha256));
        assert!(
            bundle
                .system_prompt
                .contains("factory-asset: prompts/planner/actions/environment-review.md")
        );
        assert!(
            !bundle
                .system_prompt
                .contains(concat!("You are ", "the bounded Intelligent Lead"))
        );
    }

    struct FakeEnvironmentReviewGateway {
        responses: std::sync::Mutex<std::collections::VecDeque<String>>,
        typed_prompts: std::sync::Mutex<Vec<String>>,
    }

    impl FakeEnvironmentReviewGateway {
        fn new(responses: Vec<serde_json::Value>) -> Self {
            Self {
                responses: std::sync::Mutex::new(
                    responses.into_iter().map(|v| v.to_string()).collect(),
                ),
                typed_prompts: std::sync::Mutex::new(Vec::new()),
            }
        }

        fn prompts(&self) -> Vec<String> {
            self.typed_prompts.lock().unwrap().clone()
        }
    }

    impl EnvironmentReviewDispatch for FakeEnvironmentReviewGateway {
        async fn dispatch(
            &self,
            _database: &Database,
            request: ModelCallRequest<'_>,
        ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
            self.typed_prompts
                .lock()
                .unwrap()
                .push(request.user_prompt.to_owned());
            let content = self
                .responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("environment review sequence");
            Ok(crate::db::ModelCallResult {
                reservation_id: "reservation-env-review".into(),
                role: ModelCallRole::Lead,
                provider: "opencode-go".into(),
                model: "deepseek-v4.1-flash".into(),
                request_sha256: "b".repeat(64),
                content,
                input_tokens: 1,
                output_tokens: 1,
                total_tokens: 2,
                cost_micros: 0,
                usage_known: true,
            })
        }
    }

    fn environment_review_output(
        plan: &crate::planning::environment::EnvironmentPlan,
        constraints: Vec<String>,
    ) -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1,
            "requestId": plan.request_id,
            "actionId": plan.action_id,
            "planSha256": plan.plan_sha256,
            "planRevision": plan.revision,
            "riskClass": plan.risk_class,
            "decision": "APPROVE",
            "rationale": "Frozen plan identity and sandbox posture match Core facts.",
            "constraints": constraints,
        })
    }

    #[tokio::test]
    async fn environment_review_repairs_overlong_constraints_with_a_bounded_second_call() {
        let (path, database) = temp_database().await;
        let (project, _, _, grant) = request_stub();
        let plan: crate::planning::environment::EnvironmentPlan = serde_json::from_str(
            include_str!("planning/license_decision/fixtures/retained-plan.json"),
        )
        .expect("retained plan fixture");
        let bad = environment_review_output(&plan, vec!["x".repeat(701)]);
        let good = environment_review_output(
            &plan,
            vec!["Execute only frozen checks; keep sandbox and network posture.".into()],
        );
        let gateway = FakeEnvironmentReviewGateway::new(vec![bad, good]);
        let (review, result) = review_environment_with(
            &gateway,
            &database,
            EnvironmentReviewRequest {
                request_id: "request-1",
                objective_id: "objective-1",
                project: &project,
                plan: &plan,
                grant: &grant,
                now: chrono::Utc::now(),
            },
        )
        .await
        .expect("the bounded repair returns a valid environment review");
        assert_eq!(review.constraints.len(), 1);
        assert_eq!(result.role, ModelCallRole::Lead);
        let prompts = gateway.prompts();
        assert_eq!(
            prompts.len(),
            2,
            "one invalid response plus one repair call"
        );
        assert!(!prompts[0].contains("Core validation repair instruction"));
        assert!(prompts[1].contains("Core validation repair instruction"));
        assert!(prompts[1].contains("1..=500"));
        database.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn assess_rejects_missing_environment_commands_instead_of_fabricating_false() {
        let (path, database) = temp_database().await;
        let (project, action, mut spec, grant) = request_stub();
        spec.checks.retain(|check| check.kind == "format");
        let gateway = FakeAssessmentGateway::new(valid_triage_json());
        let error = assess_with(
            &gateway,
            &database,
            AssessmentRequest {
                request_id: "request-1",
                project: &project,
                action: &action,
                action_spec: &spec,
                objective: "Implement the feature.",
                grant: &grant,
                now: chrono::Utc::now(),
                greenfield: false,
                conversation: None,
            },
        )
        .await
        .expect_err("missing frozen environment checks must reject explicitly");
        assert!(error.to_string().contains("missing checks"), "{error}");
        assert_eq!(gateway.calls(), 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
    }

    mod license_review {
        use super::*;
        use crate::db::{AgenticOwnerDecisionRecord, StoredEnvironmentPlan, StoredEnvironmentSpec};
        use crate::lead::RiskClass;
        use crate::planning::environment::{
            EnvironmentBuildReceipt, EnvironmentBuilderStatus, EnvironmentPlan,
            EnvironmentPlanStatus, EnvironmentSpec, EnvironmentSpecStatus, SandboxAttestation,
        };
        use crate::planning::identity_facts::{
            BoundIdentityFacts, IdentityFact, IdentityFactsChallenge, IdentityFactsEnvelope,
            IdentityFactsManifest, IdentityFactsMode, IdentityFactsReceipt, OperationRoot,
            VerifiedIdentityFacts, closure_manifest_sha256, sign, verify,
        };
        use crate::planning::license_decision::{
            InventoryEvidenceBundle, SourceEvidenceProof, VerifiedSourceEvidence,
        };
        use std::sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        };

        const BEARER: &[u8] = b"scoped-environment-bearer-0123456789abcdef";
        const PIN: &str = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d";
        const OBSERVED_SPEC: &str =
            "067f8c8948e570e3ac2c8b8c8a9c47a0120759916b19e3c420308ff509d1b901";
        const OUTPUT_PATH: &str = "/nix/store/36qzlljldgb41snr4l38pfpcy19w7s2j-ed-1.21.1";
        const OUTPUT_DRV: &str = "/nix/store/frkdwgpbgh17hz57giw5rm3bs8bsflfb-ed-1.21.1.drv";
        const OUTPUT_NAR: &str = "sha256-humgomxjPuMnaa5VWRl8ondk5lDth9N3px977TJOpG4=";
        const SOURCE_DRV: &str = "/nix/store/j151nb5vh176kdrrh1rkilxkdkmvm47w-ed-1.21.1.tar.lz.drv";
        const SOURCE_PATH: &str = "/nix/store/wa88qds9615j2r5imfryzbyg86c97iga-ed-1.21.1.tar.lz";
        const SOURCE_NAR: &str = "sha256-dEsPDHFVSahejFEnqz5gAMxx+ls+idLXQ6qOovYOecE=";
        const SOURCE_FLAT: &str =
            "d6d0c7192b02b0519c902a93719053e865ade5a784a3b327d93d888457b23c4b";
        const SOURCE_SIZE: u64 = 70136;
        const SOURCE_SIGNATURE: &str = "cache.nixos.org-1:xYwC8Vo2buDIPQNzCyHhC8Kz7Y6riU596Zp3tnRTIicdLtih5xQzAPlip25FtXIsShiTfkl4eABEg4TX0c+ZDA==";

        fn current_plan() -> EnvironmentPlan {
            let mut plan: EnvironmentPlan = serde_json::from_str(include_str!(
                "planning/license_decision/fixtures/retained-plan.json"
            ))
            .expect("the retained plan fixture is valid");
            plan.license_inventory.catalog_sha256 =
                crate::planning::license_policy::default_catalog_sha256().into();
            plan.license_inventory.policy_sha256 = plan.license_inventory.license_policy.sha256();
            plan.license_inventory.inventory_sha256 =
                plan.license_inventory.compute_sha256(&plan.plan_id);
            plan.license_inventory_sha256 = plan.license_inventory.inventory_sha256.clone();
            plan.plan_sha256 = plan.compute_sha256();
            plan.status = EnvironmentPlanStatus::CoreValidated;
            plan
        }

        fn stored_plan(plan: &EnvironmentPlan) -> StoredEnvironmentPlan {
            StoredEnvironmentPlan {
                row_id: "plan-row".into(),
                revision: plan.revision,
                status: "CORE_VALIDATED".into(),
                plan_sha256: plan.plan_sha256.clone(),
                content_json: serde_json::to_string(plan).expect("plan serializes"),
                created_at: "2026-11-20T19:24:23Z".into(),
                updated_at: "2026-11-20T19:24:23Z".into(),
                plan: plan.clone(),
            }
        }

        fn environment_spec(plan: &EnvironmentPlan, spec_sha256: &str) -> EnvironmentSpec {
            EnvironmentSpec {
                schema_version: 1,
                spec_id: "spec-1".into(),
                spec_sha256: spec_sha256.into(),
                project_id: plan.project_id.clone(),
                request_id: plan.request_id.clone(),
                action_id: plan.action_id.clone(),
                campaign_id: None,
                base_commit: plan.base_commit.clone(),
                plan_id: plan.plan_id.clone(),
                plan_sha256: plan.plan_sha256.clone(),
                conventions_sha256: plan.conventions_sha256.clone(),
                review_id: "review-1".into(),
                platform: "x86_64-linux".into(),
                nix_version: "2.24.0".into(),
                devenv_version: "1.0.0".into(),
                flake_lock_sha256: String::new(),
                devenv_lock_sha256: String::new(),
                license_inventory_sha256: plan.license_inventory_sha256.clone(),
                license_policy: plan.license_inventory.license_policy.clone(),
                license_policy_sha256: plan.license_inventory.policy_sha256.clone(),
                license_catalog_sha256: plan.license_inventory.catalog_sha256.clone(),
                sbom_sha256: plan.license_inventory.sbom_sha256.clone(),
                builder_image: plan.builder.image.clone(),
                builder_image_digest: plan.builder.digest.clone(),
                resource_policy: plan.resources,
                network_policy: plan.network.clone(),
                status: EnvironmentSpecStatus::Frozen,
                frozen_at: "2026-11-20T20:00:00Z".into(),
            }
        }

        fn stored_spec(spec: EnvironmentSpec) -> StoredEnvironmentSpec {
            StoredEnvironmentSpec {
                row_id: "spec-row".into(),
                spec_sha256: spec.spec_sha256.clone(),
                content_json: serde_json::to_string(&spec).expect("spec serializes"),
                frozen_at: spec.frozen_at.clone(),
                created_at: "2026-11-20T20:00:00Z".into(),
                spec,
            }
        }

        fn receipt_for(plan_sha256: &str, spec_sha256: &str, pin: &str) -> IdentityFactsReceipt {
            let challenge = IdentityFactsChallenge {
                operation_id: "operation-1".into(),
                runtime_id: "runtime-1".into(),
                nonce: format!(
                    "identity-facts:{}",
                    plan_sha256.get(..8).unwrap_or_default()
                ),
                pin: pin.into(),
                plan_sha256: plan_sha256.into(),
                spec_sha256: spec_sha256.into(),
                mode: IdentityFactsMode::Questions,
                root: OperationRoot::Operation,
                questions: vec![
                    crate::planning::identity_facts::IdentityQuestion {
                        store_path: OUTPUT_PATH.into(),
                        deriver: Some(OUTPUT_DRV.into()),
                        nar_hash: OUTPUT_NAR.into(),
                        outputs: vec![OUTPUT_PATH.into()],
                    },
                    crate::planning::identity_facts::IdentityQuestion {
                        store_path: SOURCE_PATH.into(),
                        deriver: Some(SOURCE_DRV.into()),
                        nar_hash: SOURCE_NAR.into(),
                        outputs: vec![SOURCE_PATH.into()],
                    },
                ],
                stage: crate::planning::identity_facts::IdentityFactsStage::Spec,
                resolution_key: String::new(),
            };
            let facts = vec![
                IdentityFact {
                    store_path: OUTPUT_PATH.into(),
                    deriver: Some(OUTPUT_DRV.into()),
                    nar_hash: OUTPUT_NAR.into(),
                    outputs: vec![OUTPUT_PATH.into()],
                },
                IdentityFact {
                    store_path: SOURCE_PATH.into(),
                    deriver: Some(SOURCE_DRV.into()),
                    nar_hash: SOURCE_NAR.into(),
                    outputs: vec![SOURCE_PATH.into()],
                },
            ];
            let envelope = IdentityFactsEnvelope {
                schema_version: 1,
                context: crate::planning::identity_facts::IDENTITY_FACTS_CONTEXT.into(),
                challenge,
                manifest: IdentityFactsManifest {
                    observed_root: OUTPUT_PATH.into(),
                    fact_count: facts.len(),
                    closure_manifest_sha256: closure_manifest_sha256(&facts),
                    facts,
                    truncated: false,
                },
            };
            let signature = sign(&envelope, BEARER).expect("the fixture receipt signs");
            IdentityFactsReceipt {
                envelope,
                signature,
            }
        }

        fn verified_facts(
            plan_sha256: &str,
            spec_sha256: &str,
            pin: &str,
        ) -> VerifiedIdentityFacts {
            let receipt = receipt_for(plan_sha256, spec_sha256, pin);
            verify(&receipt, BEARER, &receipt.envelope.challenge)
                .expect("the fixture receipt verifies")
        }

        fn source_proof() -> SourceEvidenceProof {
            SourceEvidenceProof {
                source_store_path: SOURCE_PATH.into(),
                source_drv_path: SOURCE_DRV.into(),
                flat_sha256: SOURCE_FLAT.into(),
                nar_sri: SOURCE_NAR.into(),
                nar_size: SOURCE_SIZE,
                signature: SOURCE_SIGNATURE.into(),
                output_drv_path: OUTPUT_DRV.into(),
                output_store_path: OUTPUT_PATH.into(),
                output_drv_input_drvs: vec![
                    "/nix/store/05q48dcd4lgk4vh7wyk330gr2fr082i2-bootstrap-tools.drv".into(),
                    "/nix/store/37wqz292qyx3z03p4s50lrs32vcgq9f4-bash-5.2p37.drv".into(),
                    SOURCE_DRV.into(),
                    "/nix/store/vxv9n01jpwvh83byh2q72mcf4vqlm3j5-lzip-1.25.drv".into(),
                    "/nix/store/zd1gad3l5xmc1i9hivj0l468srnsmvb2-bootstrap-stage4-stdenv-linux.drv"
                        .into(),
                ],
                output_drv_aterm_sha256:
                    "294060511213ba226bb3687e28ad65650d8058e4b60fab50157ba19d2ad46d8c".into(),
                source_drv_aterm_sha256:
                    "5c1177a7e9a55b0e5fc1860375b211e13560ae88776e3796fee8ec105d9cf52e".into(),
                nar_nix32: None,
                fingerprint: None,
                ca: None,
            }
        }

        fn delegation(project_id: &str) -> AgenticOwnerDecisionRecord {
            let now = chrono::Utc::now();
            AgenticOwnerDecisionRecord {
                id: "delegation-1".into(),
                project_id: project_id.into(),
                request_id: None,
                campaign_id: None,
                matter: crate::db::LICENSE_DELEGATION_MATTER.into(),
                risk: RiskClass::R0,
                status: "APPROVED".into(),
                options: vec![
                    crate::db::LICENSE_DELEGATION_OPTION.into(),
                    "DENY_DELEGATION".into(),
                ],
                evidence: serde_json::json!({
                    "domain": "licenses-identity-evidence",
                    "pin": PIN,
                    "useContext": "commercial-development",
                    "economicCriterion": "no-mandatory-fee-commercial-use",
                    "revision": 7,
                }),
                recommendation: "Delegate the exact licence decision.".into(),
                deadline: (now + chrono::Duration::hours(1)).to_rfc3339(),
                selected_option: Some(crate::db::LICENSE_DELEGATION_OPTION.into()),
                rationale: Some("Owner delegated the exact decision.".into()),
                resolved_by: Some("operator".into()),
                created_at: now.to_rfc3339(),
                updated_at: now.to_rfc3339(),
                resolved_at: Some(now.to_rfc3339()),
            }
        }

        struct Fixture {
            plan: EnvironmentPlan,
            stored: StoredEnvironmentPlan,
            inventory: InventoryEvidenceBundle,
            facts: BoundIdentityFacts,
            source: VerifiedSourceEvidence,
            project: ProjectConfig,
            delegation: AgenticOwnerDecisionRecord,
            grant: StandingDelegationV2,
            now: chrono::DateTime<chrono::Utc>,
        }

        impl Fixture {
            fn new() -> Self {
                let plan = current_plan();
                let inventory = InventoryEvidenceBundle::from_plan(&plan);
                let facts = BoundIdentityFacts::spec_cache_observation(verified_facts(
                    &plan.plan_sha256,
                    OBSERVED_SPEC,
                    PIN,
                ));
                let (project, _, _, grant) = request_stub();
                Self {
                    stored: stored_plan(&plan),
                    plan,
                    inventory,
                    facts,
                    source: VerifiedSourceEvidence::verify(&source_proof())
                        .expect("the pinned cache signature verifies"),
                    project,
                    delegation: delegation("project-1"),
                    grant,
                    now: chrono::Utc::now(),
                }
            }

            fn request<'a>(
                &'a self,
                spec: Option<&'a StoredEnvironmentSpec>,
            ) -> LicenseEvidenceReviewRequest<'a> {
                LicenseEvidenceReviewRequest {
                    request_id: "lead-1",
                    objective_id: "objective-1",
                    project: &self.project,
                    plan: &self.stored,
                    spec,
                    inventory: &self.inventory,
                    source: &self.source,
                    identity_facts: &self.facts,
                    delegation: &self.delegation,
                    grant: &self.grant,
                    now: self.now,
                }
            }
        }

        #[derive(Default)]
        struct Captured {
            purpose: String,
            scope_id: String,
            system_prompt: String,
            user_prompt: String,
            max_output_tokens: u64,
            execution_metadata: ModelCallExecutionMetadata,
        }

        #[derive(Default)]
        struct FakeGateway {
            calls: AtomicUsize,
            captured: Mutex<Vec<Captured>>,
            content: Mutex<Option<String>>,
        }

        impl FakeGateway {
            fn with_review() -> Self {
                Self {
                    content: Mutex::new(Some(valid_review().to_string())),
                    ..Self::default()
                }
            }

            fn calls(&self) -> usize {
                self.calls.load(Ordering::SeqCst)
            }

            fn captured(&self) -> std::sync::MutexGuard<'_, Vec<Captured>> {
                self.captured.lock().expect("fake gateway capture lock")
            }
        }

        impl LicenseReviewDispatch for FakeGateway {
            async fn dispatch(
                &self,
                _database: &Database,
                request: ModelCallRequest<'_>,
            ) -> Result<crate::db::ModelCallResult, ModelGatewayError> {
                self.calls.fetch_add(1, Ordering::SeqCst);
                assert_eq!(request.role, ModelCallRole::Lead);
                assert_eq!(request.purpose, "license_evidence_review");
                assert_eq!(request.max_output_tokens, 0);
                assert_eq!(
                    request.execution_metadata.schema_id,
                    "factory.license_evidence_review.v1"
                );
                self.captured
                    .lock()
                    .expect("fake gateway capture lock")
                    .push(Captured {
                        purpose: request.purpose.into(),
                        scope_id: request.scope_id.into(),
                        system_prompt: request.system_prompt.into(),
                        user_prompt: request.user_prompt.into(),
                        max_output_tokens: request.max_output_tokens,
                        execution_metadata: request.execution_metadata.clone(),
                    });
                let content = self
                    .content
                    .lock()
                    .expect("fake gateway content lock")
                    .clone()
                    .unwrap_or_else(|| "{}".into());
                Ok(crate::db::ModelCallResult {
                    reservation_id: "reservation-test".into(),
                    role: ModelCallRole::Lead,
                    provider: "opencode-go".into(),
                    model: "deepseek-v4.1-flash".into(),
                    request_sha256: "a".repeat(64),
                    content,
                    input_tokens: 1,
                    output_tokens: 1,
                    total_tokens: 2,
                    cost_micros: 0,
                    usage_known: true,
                })
            }
        }

        fn valid_review() -> serde_json::Value {
            serde_json::json!({
                "decision": "ACCEPT",
                "pin": PIN,
                "name": "ed",
                "version": "1.21.1",
                "outputDrvPath": OUTPUT_DRV,
                "outputStorePath": OUTPUT_PATH,
                "outputNarHash": OUTPUT_NAR,
                "sourceDrvPath": SOURCE_DRV,
                "sourceStorePath": SOURCE_PATH,
                "sourceOutputHash": "sha256-1tDHGSsCsFGckCqTcZBT6GWt5aeEo7Mn2T2IhFeyPEs=",
                "licenseExpression": "GPL-2.0-or-later",
                "softwareTextSha256": "022e9c2e9cc1aac3622313df6f971fbb39c1d1b0cb45324c16b8a1fe231c5ea6",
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
            })
        }

        async fn database() -> Database {
            let path = std::env::temp_dir().join(format!(
                "factory-lead-license-review-{}-{}.sqlite",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            Database::open(&path).await.expect("fixture database")
        }

        async fn assert_refused(
            fixture: &Fixture,
            database: &Database,
            gateway: &FakeGateway,
            spec: Option<&StoredEnvironmentSpec>,
            needle: &str,
        ) {
            let before = gateway.calls();
            let error = review_license_evidence_with(gateway, database, fixture.request(spec))
                .await
                .err()
                .unwrap_or_else(|| panic!("the request must be refused: {needle}"));
            assert!(
                error.to_string().contains(needle),
                "unexpected refusal `{error}`; expected `{needle}`"
            );
            assert_eq!(
                gateway.calls(),
                before,
                "a refused review must not dispatch a model call"
            );
            assert!(
                database
                    .model_calls_for_scope(&fixture.grant.id)
                    .await
                    .expect("scope read")
                    .is_empty(),
                "a refused review must not create a reservation"
            );
        }

        #[tokio::test]
        async fn every_pre_dispatch_guard_refuses_without_a_call_or_reservation() {
            let database = database().await;
            let gateway = FakeGateway::with_review();

            let mut revoked = Fixture::new();
            revoked.grant.revoked_at = Some(chrono::Utc::now());
            assert_refused(&revoked, &database, &gateway, None, "expired or revoked").await;

            let mut expired = Fixture::new();
            expired.grant.expires_at = chrono::Utc::now() - chrono::Duration::seconds(1);
            assert_refused(&expired, &database, &gateway, None, "expired or revoked").await;

            let mut unapproved = Fixture::new();
            unapproved.delegation.status = "PENDING".into();
            unapproved.delegation.selected_option = None;
            assert_refused(&unapproved, &database, &gateway, None, "not active").await;

            let mut denied = Fixture::new();
            denied.delegation.selected_option = Some("DENY_DELEGATION".into());
            assert_refused(&denied, &database, &gateway, None, "not active").await;

            let mut foreign_project = Fixture::new();
            foreign_project.delegation.project_id = "project-2".into();
            assert_refused(&foreign_project, &database, &gateway, None, "not active").await;

            let mut lapsed = Fixture::new();
            lapsed.delegation.deadline =
                (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
            assert_refused(&lapsed, &database, &gateway, None, "not active").await;

            let mut widened_inventory = Fixture::new();
            widened_inventory.inventory = InventoryEvidenceBundle { entries: vec![] };
            assert_refused(
                &widened_inventory,
                &database,
                &gateway,
                None,
                "not the exact plan inventory",
            )
            .await;

            let mut stale_plan = Fixture::new();
            stale_plan.stored.plan.license_inventory.catalog_sha256 = "f".repeat(64);
            assert_refused(
                &stale_plan,
                &database,
                &gateway,
                None,
                "stale or outside the current licence policy",
            )
            .await;

            let mut unvalidated = Fixture::new();
            unvalidated.stored.plan.status = EnvironmentPlanStatus::Draft;
            assert_refused(
                &unvalidated,
                &database,
                &gateway,
                None,
                "stale or outside the current licence policy",
            )
            .await;

            let mut incomplete_evidence = Fixture::new();
            incomplete_evidence.delegation.evidence["economicCriterion"] =
                serde_json::json!("mandatory-fee");
            assert_refused(
                &incomplete_evidence,
                &database,
                &gateway,
                None,
                "Owner delegation evidence is incomplete",
            )
            .await;

            let mut foreign_receipt = Fixture::new();
            foreign_receipt.facts = BoundIdentityFacts::spec_cache_observation(verified_facts(
                &"e".repeat(64),
                OBSERVED_SPEC,
                PIN,
            ));
            assert_refused(
                &foreign_receipt,
                &database,
                &gateway,
                None,
                "does not bind the exact plan",
            )
            .await;

            let mut forged_row = Fixture::new();
            forged_row.stored.plan_sha256 = "f".repeat(64);
            assert_refused(
                &forged_row,
                &database,
                &gateway,
                None,
                "not its exact plan content",
            )
            .await;

            let mut foreign_pin = Fixture::new();
            foreign_pin.facts = BoundIdentityFacts::spec_cache_observation(verified_facts(
                &foreign_pin.plan.plan_sha256,
                OBSERVED_SPEC,
                &format!("github:NixOS/nixpkgs/{}", "1".repeat(40)),
            ));
            assert_refused(
                &foreign_pin,
                &database,
                &gateway,
                None,
                "does not bind the exact plan pin",
            )
            .await;

            let mut foreign_source = Fixture::new();
            let mut proof = source_proof();
            proof.output_store_path = format!("/nix/store/{}-other", "b".repeat(32));
            foreign_source.source =
                VerifiedSourceEvidence::verify(&proof).expect("the signature covers the source");
            assert_refused(
                &foreign_source,
                &database,
                &gateway,
                None,
                "not a shared-asset identity under the plan pin",
            )
            .await;
        }

        fn build_receipt(spec: &EnvironmentSpec) -> EnvironmentBuildReceipt {
            EnvironmentBuildReceipt {
                schema_version: 1,
                receipt_id: "receipt-1".into(),
                spec_sha256: spec.spec_sha256.clone(),
                platform: spec.platform.clone(),
                builder_image: spec.builder_image.clone(),
                builder_image_digest: spec.builder_image_digest.clone(),
                builder_policy_revision: "nix-devenv-environment-v1".into(),
                status: EnvironmentBuilderStatus::Succeeded,
                store_path: OUTPUT_PATH.into(),
                output_sha256: "e".repeat(64),
                sbom_sha256: spec.sbom_sha256.clone(),
                log_ref: "log".into(),
                sandbox_attestation: SandboxAttestation {
                    non_root: true,
                    no_secrets: true,
                    no_host_network: true,
                    no_host_socket: true,
                    no_host_mount: true,
                    sandbox: true,
                    impure: false,
                    bounded_resources: true,
                },
                blockers: vec![],
                duration_ms: 1,
                created_at: "2026-11-20T20:00:01Z".into(),
            }
        }

        fn with_build_receipt(fixture: &mut Fixture, spec: &StoredEnvironmentSpec) {
            fixture.facts = BoundIdentityFacts::bind_build_receipt(
                verified_facts(&fixture.plan.plan_sha256, &spec.spec.spec_sha256, PIN),
                &build_receipt(&spec.spec),
                &spec.spec,
            )
            .expect("the build receipt binds the exact frozen spec");
        }

        #[tokio::test]
        async fn a_spec_stage_review_requires_the_build_receipt_root_and_the_exact_spec() {
            let database = database().await;
            let gateway = FakeGateway::with_review();
            let fixture = Fixture::new();
            let spec = stored_spec(environment_spec(&fixture.plan, &"d".repeat(64)));

            // A spec stage with a spec-cache root is refused before dispatch.
            assert_refused(
                &fixture,
                &database,
                &gateway,
                Some(&spec),
                "root binding does not match the stage",
            )
            .await;

            // A build receipt bound to another spec cannot authorise this spec.
            let mut foreign = Fixture::new();
            let foreign_spec = stored_spec(environment_spec(&foreign.plan, &"e".repeat(64)));
            with_build_receipt(&mut foreign, &foreign_spec);
            assert_refused(
                &foreign,
                &database,
                &gateway,
                Some(&spec),
                "does not bind the exact spec",
            )
            .await;

            // A stored row that is not its content cannot stand in for it.
            let mut forged_row = Fixture::new();
            let mut forged_spec = stored_spec(environment_spec(&forged_row.plan, &"d".repeat(64)));
            forged_spec.spec_sha256 = "f".repeat(64);
            with_build_receipt(&mut forged_row, &forged_spec);
            assert_refused(
                &forged_row,
                &database,
                &gateway,
                Some(&forged_spec),
                "not the exact frozen stage for this plan",
            )
            .await;

            let mut unfrozen = Fixture::new();
            let mut unfrozen_spec = stored_spec(environment_spec(&unfrozen.plan, &"d".repeat(64)));
            unfrozen_spec.spec.status = EnvironmentSpecStatus::Superseded;
            with_build_receipt(&mut unfrozen, &unfrozen_spec);
            assert_refused(
                &unfrozen,
                &database,
                &gateway,
                Some(&unfrozen_spec),
                "not the exact frozen stage for this plan",
            )
            .await;
        }

        #[tokio::test]
        async fn a_valid_plan_review_dispatches_exactly_once_with_a_stable_exact_request() {
            let database = database().await;
            let gateway = FakeGateway::with_review();
            let fixture = Fixture::new();

            let (review, result) =
                review_license_evidence_with(&gateway, &database, fixture.request(None))
                    .await
                    .expect("the valid plan review dispatches");
            assert_eq!(review.decision, "ACCEPT");
            assert_eq!(result.role, ModelCallRole::Lead);
            assert_eq!(gateway.calls(), 1);

            // The same evidence produces the same exact request, which is what
            // the gateway's request digest dedupes on replay.
            let (_, _) = review_license_evidence_with(&gateway, &database, fixture.request(None))
                .await
                .expect("the replay dispatches the identical request");
            assert_eq!(gateway.calls(), 2);
            let captured = gateway.captured();
            assert_eq!(captured[0].purpose, "license_evidence_review");
            assert_eq!(captured[0].scope_id, "grant-1");
            assert_eq!(
                captured[0].system_prompt, captured[1].system_prompt,
                "the producer must build one deterministic request from one evidence set"
            );
            assert_eq!(captured[0].user_prompt, captured[1].user_prompt);
            assert_eq!(captured[0].max_output_tokens, 0, "budget stays unlimited");
            assert_eq!(
                captured[0].execution_metadata.schema_id,
                "factory.license_evidence_review.v1"
            );
            assert_eq!(
                captured[0].execution_metadata.schema_sha256,
                output_contracts::contract("librarian", "source-license-review")
                    .unwrap()
                    .schema_sha256
            );
            assert!(
                !captured[0]
                    .execution_metadata
                    .prompt_bundle_sha256
                    .is_empty()
            );
            assert!(
                captured[0]
                    .system_prompt
                    .contains("factory-asset: prompts/librarian/actions/source-license-review.md")
            );
            assert!(
                captured[0]
                    .system_prompt
                    .contains(&fixture.plan.plan_sha256)
            );
            assert!(
                captured[0]
                    .system_prompt
                    .contains(&fixture.stored.plan_sha256)
            );
            assert!(
                captured[0]
                    .system_prompt
                    .contains(&fixture.source.canonical_sha256())
            );
        }

        #[tokio::test]
        async fn a_valid_frozen_spec_review_dispatches_exactly_once() {
            let database = database().await;
            let gateway = FakeGateway::with_review();
            let mut fixture = Fixture::new();
            let spec = stored_spec(environment_spec(&fixture.plan, &"d".repeat(64)));
            with_build_receipt(&mut fixture, &spec);

            review_license_evidence_with(&gateway, &database, fixture.request(Some(&spec)))
                .await
                .expect("the valid spec review dispatches");
            assert_eq!(gateway.calls(), 1);
            assert!(
                gateway.captured()[0]
                    .system_prompt
                    .contains(&spec.spec.spec_sha256)
            );
        }

        #[tokio::test]
        async fn an_invalid_model_payload_is_refused_after_exactly_one_dispatch() {
            let database = database().await;
            let gateway = FakeGateway::default();
            *gateway.content.lock().expect("content lock") = Some("{}".into());
            let fixture = Fixture::new();
            let error = review_license_evidence_with(&gateway, &database, fixture.request(None))
                .await
                .expect_err("an untyped payload is not a review");
            assert!(error.to_string().contains("AGENT_OUTPUT_INVALID"));
            assert_eq!(gateway.calls(), 1);
            assert!(
                database
                    .model_calls_for_scope(&fixture.grant.id)
                    .await
                    .expect("scope read")
                    .is_empty(),
                "invalid output must not mutate durable state"
            );
        }
    }
}
