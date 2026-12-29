//! Durable S2 agent-runtime records: role principals, sessions, write leases,
//! the `factory.handoff.v1` ledger, typed verdicts, supervision findings and
//! per-role usage.
//!
//! Core owns every transition. A role agent only returns a typed output; the
//! caller must record a verdict and a Core transition. Idempotency is checked
//! before expiry, lease and campaign-state validation, exactly as the contract
//! requires.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::row::Row;
use sqlx_sqlite::SqliteRow;
use uuid::Uuid;

use super::{Database, Error};
use crate::agent_handoff::{
    HandoffAdmission, HandoffEnvelope, HandoffError, HandoffFacts, HandoffReceipt, HandoffState,
    HandoffTask, LeaseBinding, SessionBinding, admit_handoff, transition_receipt,
};
#[cfg(any(test, feature = "test-support"))]
use crate::agent_roles::AgentSupervisorPolicy;
use crate::agent_runtime::supervisor::{
    InterventionProposal, SupervisionDecision, SupervisorDecisionActor, SupervisorEvent,
    SupervisorModelOutput, proposal_requires_owner,
};
use crate::agentic::Assurance;
use crate::lead::RiskClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPrincipal {
    pub identity_id: String,
    pub role: String,
    pub principal_id: String,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgentSession<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub role: &'a str,
    pub identity_id: &'a str,
    pub principal_id: &'a str,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub tool_pack: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub state: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSession {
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
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions: Vec<String>,
    pub skill_hashes: Vec<String>,
    pub schema_id: String,
    pub schema_sha256: String,
    pub reviewer_mode: String,
    pub reviewer_specialization: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AgentSession {
    pub fn metadata(&self) -> crate::agent_runtime::RoleExecutionMetadata {
        crate::agent_runtime::RoleExecutionMetadata {
            role_definition_revision: self.role_definition_revision,
            route_revision: self.route_revision,
            prompt_bundle_revision: self.prompt_bundle_revision.clone(),
            prompt_bundle_sha256: self.prompt_bundle_sha256.clone(),
            skill_revisions: self.skill_revisions.clone(),
            skill_hashes: self.skill_hashes.clone(),
            schema_id: self.schema_id.clone(),
            schema_sha256: self.schema_sha256.clone(),
            reviewer_mode: crate::execution_profile::ReviewMode::parse(&self.reviewer_mode),
            reviewer_specialization: crate::agent_roles::ReviewerSpecialization::parse(
                &self.reviewer_specialization,
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgentLease<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub work_unit_id: &'a str,
    pub role: &'a str,
    pub session_id: &'a str,
    pub principal_id: &'a str,
    pub paths: &'a [String],
    pub ttl_secs: i64,
    pub actor: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLease {
    pub lease_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub work_unit_id: String,
    pub role: String,
    pub session_id: String,
    pub principal_id: String,
    pub paths: Vec<String>,
    pub generation: u64,
    pub state: String,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AgentLease {
    pub fn binding(&self) -> LeaseBinding {
        LeaseBinding {
            lease_id: self.lease_id.clone(),
            campaign_id: self.campaign_id.clone(),
            operation_id: self.operation_id.clone(),
            work_unit_id: self.work_unit_id.clone(),
            role: self.role.clone(),
            principal_id: self.principal_id.clone(),
            session_id: self.session_id.clone(),
            generation: self.generation,
            state: self.state.clone(),
            paths: self.paths.clone(),
            expires_at: self.expires_at.clone(),
        }
    }
}

/// One durable evidence reference with a Core-computed content digest. Comparing
/// only the ref would let a caller relabel the same rejected evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AgentRepairEvidence {
    pub r#ref: String,
    pub sha256: String,
}

impl AgentRepairEvidence {
    pub fn validate(&self) -> Result<(), Error> {
        if self.r#ref.trim().is_empty()
            || self.r#ref.trim() != self.r#ref
            || self.r#ref.len() > 256
            || self.r#ref.chars().any(char::is_control)
            || !is_sha256(&self.sha256)
        {
            return Err(Error::Invalid("agent repair evidence reference"));
        }
        Ok(())
    }
}

/// Core-owned facts for one bounded repair. The packet binds the exact rejected
/// candidate, the C+1 ordinal, the repair scope and the evidence that must not be
/// reused. `create_agent_repair_packet` derives every field from durable rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRepairPacket {
    pub packet_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub work_unit_id: String,
    pub rejected_candidate_id: String,
    pub rejected_candidate_sha: String,
    pub parent_candidate_sha: Option<String>,
    pub candidate_ordinal: u32,
    pub next_candidate_ordinal: u32,
    pub risk: RiskClass,
    pub assurance: Assurance,
    pub allowed_paths: Vec<String>,
    pub forbidden_paths: Vec<String>,
    pub allowed_commands: Vec<String>,
    pub rejected_evidence_refs: Vec<AgentRepairEvidence>,
    pub failed_check_refs: Vec<AgentRepairEvidence>,
    pub finding_refs: Vec<AgentRepairEvidence>,
    pub state: String,
    pub handoff_id: Option<String>,
    pub expires_at: Option<String>,
    pub result_candidate_id: Option<String>,
    pub result_candidate_sha: Option<String>,
    pub created_by: String,
    pub created_at: String,
    pub bound_at: Option<String>,
    pub closed_at: Option<String>,
    pub closed_by: Option<String>,
    pub updated_at: String,
}

/// The only caller-supplied repair packet inputs. Candidate identity, WorkUnit,
/// operation, paths, commands, Gate/check evidence and findings are derived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgentRepairPacket<'a> {
    pub campaign_id: &'a str,
    pub rejected_candidate_id: &'a str,
}

/// One exact frozen model route revision bound to a role session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRouteRevision {
    pub role: String,
    pub revision: u32,
    pub enabled: bool,
    pub provider: String,
    pub model: String,
    pub tool_pack: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCandidateContext {
    pub project_id: String,
    pub repository: String,
    pub project_identity: String,
    pub base_commit: String,
    pub candidate_id: String,
    pub commit_sha: String,
    pub tree_sha: String,
    pub attempt_id: String,
    pub lineage: Vec<String>,
    pub spec_json: Option<String>,
}

struct RepairCheckSet {
    work_unit_id: String,
    refs: Vec<AgentRepairEvidence>,
    commands: Vec<String>,
}

impl AgentSession {
    pub fn binding(&self) -> SessionBinding {
        SessionBinding {
            session_id: self.session_id.clone(),
            campaign_id: self.campaign_id.clone(),
            operation_id: self.operation_id.clone(),
            role: self.role.clone(),
            principal_id: self.principal_id.clone(),
            active: self.state == "ACTIVE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHandoffRecord {
    pub envelope: HandoffEnvelope,
    pub state: HandoffState,
    pub core_actor: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleVerdict {
    pub verdict_id: String,
    pub handoff_id: String,
    pub role: String,
    pub session_id: String,
    pub schema: String,
    pub output_sha256: String,
    pub validation: String,
    pub detail: String,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions: Vec<String>,
    pub skill_hashes: Vec<String>,
    pub schema_id: String,
    pub schema_sha256: String,
    pub reviewer_mode: String,
    pub reviewer_specialization: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRoleUsage<'a> {
    pub role: &'a str,
    pub session_id: Option<&'a str>,
    pub handoff_id: Option<&'a str>,
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub route_revision: u32,
    pub provider: &'a str,
    pub model: &'a str,
    pub purpose: &'a str,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub usage_known: bool,
    pub outcome: &'a str,
    pub metadata: &'a crate::agent_runtime::RoleExecutionMetadata,
}

#[cfg(any(test, feature = "test-support"))]
impl Database {
    pub(crate) async fn agent_role_pack_fixture_map(
        &self,
    ) -> Result<std::collections::BTreeMap<String, String>, Error> {
        self.agent_role_pack_revision_map().await
    }

    /// Test-support only: create one project/action/Campaign with a configured
    /// read scope and verified fake routes for the S2b preparation roles.
    pub async fn seed_agent_campaign_wiring_fixture(&self) -> Result<(), Error> {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-1','/repo','base',?1,'')",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO project_configs
             (project_id,revision,config_hash,repository,base_commit,allowed_paths_json,
              excluded_paths_json,capabilities_json,quality_policy_json,license_policy_json,
              active,updated_at)
             VALUES ('project-1',1,?1,'/repo','base','[\"native/src\"]','[]','[]',
                     '{\"requiredKinds\":[],\"requiredTags\":[]}',
                     '{\"allowed\":[\"MIT\",\"Apache-2.0\",\"BSD-3-Clause\"],\"denied\":[],\"allowUnfree\":false}',
                     1,?2)",
        )
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let objective_sha256 = crate::db::sha256_hex(b"objective");
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                                  objective_sha256,created_at)
             VALUES ('action-1','project-1','objective','fake','model','R1','AUTHORIZED',?1,?2)",
        )
        .bind(&objective_sha256)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let action_spec = serde_json::json!({
            "schema_version": 1,
            "project_id": "project-1",
            "repository": "/repo",
            "base_commit": "base",
            "objective": "objective",
            "objective_sha256": objective_sha256,
            "provider": "fake",
            "model": "model",
            "allowed_paths": ["native/src"],
            "environment_required": true,
            "environment_plan_id": "environment-plan",
            "environment_plan_sha256": "a".repeat(64),
            "environment_spec_id": "environment-spec",
            "environment_spec_sha256": "b".repeat(64),
            "environment_builder_image": "localhost/software-factory-dev:local",
            "environment_builder_image_digest": "sha256:fixture",
            "checks": [{
                "id": "check-1",
                "kind": "test",
                "description": "frozen test",
                "command": ["true"],
                "expectExit": 0,
                "timeoutSecs": 60,
                "environmentPlanId": "environment-plan",
                "environmentSpecSha256": "b".repeat(64),
            }],
        });
        let action_spec_json = action_spec.to_string();
        let action_spec_sha = super::sha256_hex(action_spec_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO action_specs(action_id,spec_json,spec_sha256)
             VALUES ('action-1',?1,?2)",
        )
        .bind(&action_spec_json)
        .bind(&action_spec_sha)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-1','action-1','AUTHORIZED',?1)",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        // A V2 authorization + frozen FIXTURE policy so the bridge tests can
        // exercise the real `claim_assignment` projection without a model call.
        let policy = crate::execution_policy::ExecutionPolicyV2 {
            policy_id: "policy:fixture-authorization".into(),
            authorization_id: "fixture-authorization".into(),
            monetary_envelope_id: super::NO_BILLABLE_ENVELOPE.into(),
            scope_sha256: "a".repeat(64),
            progress: crate::execution_policy::ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: crate::execution_policy::ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: crate::execution_policy::OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(32_768).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        };
        let policy_json = super::authorization::encode_execution_policy(&policy)?;
        let policy_sha256 = super::sha256_hex(policy_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO execution_policies
             (policy_id,schema_version,authorization_id,monetary_envelope_id,scope_sha256,
              progress_policy_json,operation_limits_json,policy_json,policy_sha256,created_at)
             VALUES (?1,2,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(&policy.policy_id)
        .bind(&policy.authorization_id)
        .bind(&policy.monetary_envelope_id)
        .bind(&policy.scope_sha256)
        .bind(
            serde_json::to_string(&policy.progress)
                .map_err(|_| Error::Invalid("fixture progress policy encoding"))?,
        )
        .bind(
            serde_json::to_string(&policy.operations)
                .map_err(|_| Error::Invalid("fixture operation limits encoding"))?,
        )
        .bind(&policy_json)
        .bind(&policy_sha256)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO campaign_authorizations
             (campaign_id,authorization_id,risk_class,execution_mode,actor,rationale,
              authorized_paths_json,max_attempts,created_at,max_sessions,max_turns,
              max_input_tokens,max_output_tokens,max_cost_micros,deadline_secs,
              allowed_tools_json,schema_version,policy_id)
             VALUES ('campaign-1','fixture-authorization','R0','FIXTURE','owner',
                     'fixture','[\"native/src\"]',NULL,?1,NULL,NULL,NULL,NULL,NULL,NULL,
                     '[]',2,?2)",
        )
        .bind(&now)
        .bind(&policy.policy_id)
        .execute(&self.pool)
        .await?;
        // The per-role preparation gate requires an explicit funding mode. The
        // fixture uses SUBSCRIPTION (no monetary envelope) and never calls the
        // paid gateway.
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES ('campaign-1','SUBSCRIPTION',?1,?2)",
        )
        .bind(Utc::now().timestamp_millis())
        .bind("a".repeat(64))
        .execute(&self.pool)
        .await?;
        for (role, provider, model) in [
            ("lead", "fake-lead", "lead-model"),
            ("triage", "fake-triage", "triage-model"),
            ("planner", "fake-planner", "planner-model"),
            ("spec_manager", "fake-spec", "spec-model"),
            ("operation_manager", "fake-supervisor", "supervisor-model"),
        ] {
            self.seed_agent_role_route_fixture(role, provider, model)
                .await?;
        }
        Ok(())
    }

    /// Test-support only: counts for the retained legacy paths. A Campaign
    /// prepared through the per-role path must leave both at zero.
    pub async fn agent_legacy_path_counts(&self) -> Result<(i64, i64), Error> {
        let assessments: i64 =
            sqlx::query_scalar::query_scalar("SELECT COUNT(*) FROM lead_assessments")
                .fetch_one(&self.pool)
                .await?;
        let artifacts: i64 =
            sqlx::query_scalar::query_scalar("SELECT COUNT(*) FROM planning_artifacts")
                .fetch_one(&self.pool)
                .await?;
        Ok((assessments, artifacts))
    }

    /// Test-support only: move the fixture Campaign to a different lifecycle
    /// status so the preparation gate can be exercised.
    pub async fn set_agent_campaign_status_fixture(&self, status: &str) -> Result<(), Error> {
        if !matches!(
            status,
            "BLOCKED_AUTHORIZATION" | "AUTHORIZED" | "COMPLETED" | "FAILED" | "CANCELLED"
        ) {
            return Err(Error::Invalid("test campaign status"));
        }
        let _write = self.write_lock.lock().await;
        sqlx::query::query("UPDATE campaigns SET status=?1 WHERE id='campaign-1'")
            .bind(status)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Test-support only: seed one undecided candidate with an executed
    /// verifier PASS in the fixture Campaign for canonical review tests.
    pub async fn seed_canonical_review_candidate_fixture(&self) -> Result<String, Error> {
        let now = Utc::now().to_rfc3339();
        let action_spec_sha256 = "a".repeat(64);
        let commit_sha = "b".repeat(40);
        let tree_sha = "c".repeat(40);
        let run_id = format!("run-{}", Uuid::new_v4());
        let attempt_id = format!("attempt-{}", Uuid::new_v4());
        let candidate_id = format!("candidate-{}", Uuid::new_v4());
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,'campaign-1','RUNNING',?2)",
        )
        .bind(&run_id)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
             VALUES (?1,?2,'COMPLETED',?3,1)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json)
             VALUES (?1,?2,?3,?4,?5,'implementer-review',?6,0,'[]')",
        )
        .bind(&candidate_id)
        .bind(&attempt_id)
        .bind(&action_spec_sha256)
        .bind(&commit_sha)
        .bind(&tree_sha)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO campaign_review_requirements
             (campaign_id,reviewer_count,required_roles_json,required_assignments_json,created_at)
             VALUES ('campaign-1',1,'[\"FUNCTIONAL\"]',?1,?2)",
        )
        .bind(
            r#"[{"role":"FUNCTIONAL","principalId":"reviewer-process:FUNCTIONAL","provider":"fake-provider","model":"reviewer-model"}]"#,
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO quality_receipts
             (receipt_id,candidate_id,role,principal_id,action_spec_sha256,commit_sha,tree_sha,
              result,evidence,received_at)
             VALUES ('verifier-terminal',?1,'verifier','verifier-1',?2,?3,?4,'PASS','EXECUTED',?5)",
        )
        .bind(&candidate_id)
        .bind(&action_spec_sha256)
        .bind(&commit_sha)
        .bind(&tree_sha)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(candidate_id)
    }

    /// Test-support only: insert one pending owner-required supervision
    /// proposal against the active supervisor session. It does not call a model
    /// and is only for HTTP authorization/CSRF tests.
    pub async fn seed_agent_supervision_proposal_fixture(&self) -> Result<String, Error> {
        let session: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT session_id,campaign_id,operation_id FROM agent_sessions
             WHERE role='operation_manager' AND state='ACTIVE' ORDER BY created_at DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?;
        let Some((session_id, campaign_id, operation_id)) = session else {
            return Err(Error::NotFound);
        };
        let policy = self.agent_supervisor_policy_view().await?;
        let now = Utc::now();
        let created_at = now.to_rfc3339();
        let expires_at = (now + chrono::Duration::seconds(300)).to_rfc3339();
        let finding_id = format!("finding-seed-{}", Uuid::new_v4());
        let proposal_id = format!("proposal-seed-{}", Uuid::new_v4());
        let evidence = serde_json::json!([{"ref":"runtime-event-1","sha256":"a".repeat(64)}]);
        let finding = serde_json::json!({
            "schema": "factory.supervision_finding.v1",
            "findingId": finding_id,
            "campaignId": campaign_id,
            "operationId": operation_id,
            "supervisorSessionId": session_id,
            "trigger": "STAGE_TRANSITION",
            "category": "DIRECTION",
            "severity": "INFO",
            "summary": "test finding",
            "evidenceRefs": evidence,
            "observedMetrics": {"stage":"IMPLEMENTATION"},
            "hypothesis": "test",
            "confidence": 80,
            "proposedInterventionId": proposal_id,
            "createdAt": created_at,
        });
        let proposal = serde_json::json!({
            "schema": "factory.intervention_proposal.v1",
            "proposalId": proposal_id,
            "findingId": finding_id,
            "decision": "PAUSE",
            "targetRole": "lead",
            "reason": "test pause",
            "expectedEffect": "preserve state",
            "risk": "R1",
            "requiresOwner": true,
            "evidenceRefs": evidence,
            "expiresAt": expires_at,
            "idempotencyKey": format!("{proposal_id}-key"),
            "createdAt": created_at,
        });
        let finding_json = finding.to_string();
        let proposal_json = proposal.to_string();
        let finding_sha = super::sha256_hex(finding_json.as_bytes());
        let proposal_sha = super::sha256_hex(proposal_json.as_bytes());
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO supervision_findings
             (finding_id,campaign_id,operation_id,supervisor_session_id,trigger,category,
              severity,summary,evidence_refs_json,observed_metrics_json,hypothesis,confidence,
              proposed_intervention_id,finding_json,finding_sha256,created_at,dedupe_key,
              policy_revision)
             VALUES (?1,?2,?3,?4,'STAGE_TRANSITION','DIRECTION','INFO','test finding',?5,
                     '{\"stage\":\"IMPLEMENTATION\"}','test',80,?6,?7,?8,?9,'',?10)",
        )
        .bind(&finding_id)
        .bind(&campaign_id)
        .bind(&operation_id)
        .bind(&session_id)
        .bind(evidence.to_string())
        .bind(&proposal_id)
        .bind(&finding_json)
        .bind(&finding_sha)
        .bind(&created_at)
        .bind(i64::from(policy.revision))
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO intervention_proposals
             (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
              expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
              proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at,
              policy_revision)
             VALUES (?1,?2,?3,?4,'PAUSE','lead','test pause','preserve state','R1',1,?5,
                     ?6,?7,'PENDING',?8,?9,?10,?10,?11)",
        )
        .bind(&proposal_id)
        .bind(&finding_id)
        .bind(&campaign_id)
        .bind(&operation_id)
        .bind(evidence.to_string())
        .bind(&proposal_json)
        .bind(&proposal_sha)
        .bind(format!("{proposal_id}-key"))
        .bind(&expires_at)
        .bind(&created_at)
        .bind(i64::from(policy.revision))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(proposal_id)
    }

    /// Test-support only: write raw project forbidden-path JSON so a malformed
    /// configuration can be exercised through the real freeze path.
    pub async fn set_project_forbidden_paths_fixture(&self, raw: &str) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "UPDATE project_configs SET forbidden_paths_json=?1 WHERE project_id='project-1'",
        )
        .bind(raw)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-support only: change the fixture Campaign inference classification.
    pub async fn set_agent_campaign_inference_mode_fixture(&self, mode: &str) -> Result<(), Error> {
        if !matches!(mode, "V1" | "V2" | "SUBSCRIPTION" | "METERED") {
            return Err(Error::Invalid("test campaign inference mode"));
        }
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES ('campaign-1',?1,?2,?3)
             ON CONFLICT(campaign_id) DO UPDATE SET mode=excluded.mode,
               classified_at_ms=excluded.classified_at_ms,
               evidence_sha256=excluded.evidence_sha256",
        )
        .bind(mode)
        .bind(Utc::now().timestamp_millis())
        .bind("a".repeat(64))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-support only: insert one explicit scheduler policy revision with a
    /// smaller queue bound. Production policy writes go through Core config.
    pub async fn seed_agent_scheduler_policy_fixture(
        &self,
        max_open_handoffs: u32,
    ) -> Result<u32, Error> {
        if max_open_handoffs == 0 {
            return Err(Error::Invalid("agent scheduler policy bound"));
        }
        let revision: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COALESCE(MAX(revision),0)+1 FROM agent_scheduler_policy_revisions",
        )
        .fetch_one(&self.pool)
        .await?;
        let now = Utc::now().to_rfc3339();
        let manifest = serde_json::json!({
            "maxOpenHandoffs": "EXPLICIT",
            "maxHandoffDepth": "SEEDED_DEFAULT",
            "maxHandoffBytes": "SEEDED_DEFAULT",
            "handoffTtlSeconds": "SEEDED_DEFAULT",
            "leaseTtlSeconds": "SEEDED_DEFAULT",
            "leaseRenewalGraceSeconds": "SEEDED_DEFAULT",
            "sessionIdleTimeoutSeconds": "SEEDED_DEFAULT",
            "streamingModelGuardSeconds": "SEEDED_DEFAULT",
            "nonStreamingModelGuard": "SEEDED_DEFAULT",
            "cancelGraceSeconds": "SEEDED_DEFAULT",
        });
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_scheduler_policy_revisions
             (revision,source,schema_version,max_open_handoffs,max_handoff_depth,
              max_handoff_bytes,handoff_ttl_seconds,lease_ttl_seconds,
              lease_renewal_grace_seconds,session_idle_timeout_seconds,
              streaming_model_guard_seconds,non_streaming_model_guard,
              cancel_grace_seconds,source_manifest_json,actor,reason,created_at)
             VALUES (?1,'EXPLICIT',1,?2,8,262144,900,900,60,300,300,'TRANSPORT_ALIVE',10,?3,
                     'test-owner','test scheduler bound',?4)",
        )
        .bind(revision)
        .bind(i64::from(max_open_handoffs))
        .bind(manifest.to_string())
        .bind(&now)
        .execute(&self.pool)
        .await?;
        u32::try_from(revision).map_err(|_| Error::Invalid("scheduler revision"))
    }
}

impl Database {
    pub async fn provision_agent_principal(
        &self,
        role: &str,
        identity_id: &str,
        principal_id: &str,
        actor: &str,
    ) -> Result<AgentPrincipal, Error> {
        if identity_id.trim().is_empty() || principal_id.trim().is_empty() {
            return Err(Error::Invalid("agent principal identity"));
        }
        let _write = self.write_lock.lock().await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(role,identity_id) DO UPDATE SET principal_id=excluded.principal_id",
        )
        .bind(identity_id)
        .bind(role)
        .bind(principal_id)
        .bind(actor)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_principal(role, identity_id).await
    }

    pub async fn agent_principal(
        &self,
        role: &str,
        identity_id: &str,
    ) -> Result<AgentPrincipal, Error> {
        let row = sqlx::query::query(
            "SELECT identity_id,role,principal_id,created_by,created_at
             FROM agent_principals WHERE role=?1 AND identity_id=?2",
        )
        .bind(role)
        .bind(identity_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(AgentPrincipal {
            identity_id: row.try_get("identity_id")?,
            role: row.try_get("role")?,
            principal_id: row.try_get("principal_id")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
        })
    }

    pub async fn open_agent_session(
        &self,
        input: NewAgentSession<'_>,
    ) -> Result<AgentSession, Error> {
        if !matches!(
            input.state,
            "PENDING"
                | "STARTING"
                | "ACTIVE"
                | "IDLE"
                | "COMPLETED"
                | "FAILED"
                | "CANCELLED"
                | "EXPIRED"
        ) {
            return Err(Error::Invalid("agent session state"));
        }
        let principal = self.agent_principal(input.role, input.identity_id).await?;
        if principal.principal_id != input.principal_id {
            return Err(Error::Forbidden(
                "agent session principal does not match the provisioned principal".into(),
            ));
        }
        let campaign: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM campaigns WHERE id=?1")
                .bind(input.campaign_id)
                .fetch_optional(&self.pool)
                .await?;
        if campaign.is_none() || input.operation_id.trim().is_empty() {
            return Err(Error::NotFound);
        }
        let session_id = format!("session-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_sessions
             (session_id,campaign_id,operation_id,role,identity_id,principal_id,
              role_definition_revision,route_revision,tool_pack,state,provider,model,
              created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?13)",
        )
        .bind(&session_id)
        .bind(input.campaign_id)
        .bind(input.operation_id)
        .bind(input.role)
        .bind(input.identity_id)
        .bind(input.principal_id)
        .bind(i64::from(input.role_definition_revision))
        .bind(i64::from(input.route_revision))
        .bind(input.tool_pack)
        .bind(input.state)
        .bind(input.provider)
        .bind(input.model)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_session(&session_id).await
    }

    pub async fn agent_session(&self, session_id: &str) -> Result<AgentSession, Error> {
        let row = sqlx::query::query(
            "SELECT session_id,campaign_id,operation_id,role,identity_id,principal_id,
                    role_definition_revision,route_revision,tool_pack,state,provider,model,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization,
                    created_at,updated_at
             FROM agent_sessions WHERE session_id=?1",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        session_from_row(&row)
    }

    pub async fn transition_agent_session(
        &self,
        session_id: &str,
        next: &str,
    ) -> Result<AgentSession, Error> {
        let _write = self.write_lock.lock().await;
        let current: (String,) =
            sqlx::query_as::query_as("SELECT state FROM agent_sessions WHERE session_id=?1")
                .bind(session_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(Error::NotFound)?;
        if !session_transition_allowed(&current.0, next) {
            return Err(Error::Conflict("agent session transition is not allowed"));
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query::query("UPDATE agent_sessions SET state=?1,updated_at=?2 WHERE session_id=?3")
            .bind(next)
            .bind(&now)
            .bind(session_id)
            .execute(&self.pool)
            .await?;
        self.agent_session(session_id).await
    }

    /// Freeze the exact prompt bundle/schema/skill metadata for a session the
    /// first time it executes. A later attempt must present the same frozen
    /// bundle; a mismatch fails closed with `AGENT_BUNDLE_FROZEN`.
    pub async fn freeze_agent_session_metadata(
        &self,
        session_id: &str,
        metadata: &crate::agent_runtime::RoleExecutionMetadata,
    ) -> Result<AgentSession, Error> {
        if metadata.prompt_bundle_revision.trim().is_empty()
            || metadata.prompt_bundle_sha256.len() != 64
            || metadata.schema_id.trim().is_empty()
            || metadata.schema_sha256.len() != 64
        {
            return Err(Error::Invalid("agent session execution metadata"));
        }
        let session = self.agent_session(session_id).await?;
        if session.prompt_bundle_sha256.is_empty() {
            let skill_revisions_json = serde_json::to_string(&metadata.skill_revisions)
                .map_err(|_| Error::Invalid("agent session skill revisions"))?;
            let skill_hashes_json = serde_json::to_string(&metadata.skill_hashes)
                .map_err(|_| Error::Invalid("agent session skill hashes"))?;
            let now = Utc::now().to_rfc3339();
            let _write = self.write_lock.lock().await;
            sqlx::query::query(
                "UPDATE agent_sessions
                 SET role_definition_revision=?1,route_revision=?2,
                     prompt_bundle_revision=?3,prompt_bundle_sha256=?4,
                     skill_revisions_json=?5,skill_hashes_json=?6,
                     schema_id=?7,schema_sha256=?8,reviewer_mode=?9,
                     reviewer_specialization=?10,updated_at=?11
                 WHERE session_id=?12 AND prompt_bundle_sha256=''",
            )
            .bind(i64::from(metadata.role_definition_revision))
            .bind(i64::from(metadata.route_revision))
            .bind(&metadata.prompt_bundle_revision)
            .bind(&metadata.prompt_bundle_sha256)
            .bind(&skill_revisions_json)
            .bind(&skill_hashes_json)
            .bind(&metadata.schema_id)
            .bind(&metadata.schema_sha256)
            .bind(metadata.reviewer_mode_str())
            .bind(metadata.reviewer_specialization_str())
            .bind(&now)
            .bind(session_id)
            .execute(&self.pool)
            .await
            .map_err(map_sql)?;
            return self.agent_session(session_id).await;
        }
        if session.role_definition_revision != metadata.role_definition_revision
            || session.route_revision != metadata.route_revision
            || session.prompt_bundle_sha256 != metadata.prompt_bundle_sha256
            || session.prompt_bundle_revision != metadata.prompt_bundle_revision
            || session.schema_id != metadata.schema_id
            || session.schema_sha256 != metadata.schema_sha256
            || session.skill_revisions != metadata.skill_revisions
            || session.skill_hashes != metadata.skill_hashes
            || session.reviewer_mode != metadata.reviewer_mode_str()
            || session.reviewer_specialization != metadata.reviewer_specialization_str()
        {
            return Err(Error::Validation(format!(
                "AGENT_BUNDLE_FROZEN: session {session_id} is frozen to bundle {} and cannot execute a different bundle",
                session.prompt_bundle_sha256
            )));
        }
        Ok(session)
    }

    pub async fn create_agent_lease(&self, input: NewAgentLease<'_>) -> Result<AgentLease, Error> {
        if input.ttl_secs <= 0
            || input.work_unit_id.trim().is_empty()
            || input.paths.is_empty()
            || input.actor.trim().is_empty()
        {
            return Err(Error::Invalid("agent lease request"));
        }
        for path in input.paths {
            if !crate::lead::is_safe_relative_path(path) {
                return Err(Error::Invalid("agent lease path"));
            }
        }
        let session = self.agent_session(input.session_id).await?;
        if session.state != "ACTIVE"
            || session.campaign_id != input.campaign_id
            || session.operation_id != input.operation_id
            || session.role != input.role
            || session.principal_id != input.principal_id
        {
            return Err(Error::Forbidden(
                "agent lease does not match the active role session".into(),
            ));
        }
        let campaign: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM campaigns WHERE id=?1")
                .bind(input.campaign_id)
                .fetch_optional(&self.pool)
                .await?;
        if campaign.is_none() {
            return Err(Error::NotFound);
        }
        let facts: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT allowed_paths_json,forbidden_paths_json
             FROM agent_campaign_facts WHERE campaign_id=?1",
        )
        .bind(input.campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((allowed, forbidden)) = facts else {
            return Err(Error::Forbidden(
                "agent campaign facts are not frozen".into(),
            ));
        };
        let allowed: Vec<String> =
            serde_json::from_str(&allowed).map_err(|_| Error::Invalid("agent campaign paths"))?;
        let forbidden: Vec<String> =
            serde_json::from_str(&forbidden).map_err(|_| Error::Invalid("agent campaign paths"))?;
        if !allowed.is_empty()
            && !input.paths.iter().all(|path| {
                allowed
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
            })
        {
            return Err(Error::Forbidden(
                "agent lease path is outside the frozen campaign scope".into(),
            ));
        }
        if input.paths.iter().any(|path| {
            forbidden.iter().any(|blocked| {
                path == blocked
                    || path.starts_with(&format!("{blocked}/"))
                    || blocked.starts_with(&format!("{path}/"))
            })
        }) {
            return Err(Error::Forbidden(
                "agent lease path is forbidden by the frozen campaign scope".into(),
            ));
        }
        let lease_id = format!("lease-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let expires_at = (Utc::now() + chrono::Duration::seconds(input.ttl_secs)).to_rfc3339();
        let paths_json =
            serde_json::to_string(input.paths).map_err(|_| Error::Invalid("agent lease paths"))?;
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "UPDATE agent_leases SET state='EXPIRED',updated_at=?1
             WHERE state='ACTIVE' AND expires_at<=?1",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let active = sqlx::query::query(
            "SELECT work_unit_id,paths_json FROM agent_leases
             WHERE campaign_id=?1 AND state='ACTIVE'",
        )
        .bind(input.campaign_id)
        .fetch_all(&self.pool)
        .await?;
        for row in active {
            let work_unit_id: String = row.try_get("work_unit_id")?;
            let paths_json: String = row.try_get("paths_json")?;
            let held: Vec<String> = serde_json::from_str(&paths_json)
                .map_err(|_| Error::Invalid("agent lease paths"))?;
            if input
                .paths
                .iter()
                .any(|path| held.iter().any(|granted| path_overlaps(path, granted)))
            {
                return Err(Error::Forbidden(format!(
                    "agent lease path is already held by WorkUnit {work_unit_id}"
                )));
            }
        }
        let generation: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COALESCE(MAX(generation),0)+1 FROM agent_leases
             WHERE campaign_id=?1 AND work_unit_id=?2",
        )
        .bind(input.campaign_id)
        .bind(input.work_unit_id)
        .fetch_one(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_leases
             (lease_id,campaign_id,operation_id,work_unit_id,role,session_id,principal_id,
              paths_json,generation,state,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'ACTIVE',?10,?11,?11)",
        )
        .bind(&lease_id)
        .bind(input.campaign_id)
        .bind(input.operation_id)
        .bind(input.work_unit_id)
        .bind(input.role)
        .bind(input.session_id)
        .bind(input.principal_id)
        .bind(&paths_json)
        .bind(generation)
        .bind(&expires_at)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_lease(&lease_id).await
    }

    pub async fn agent_lease(&self, lease_id: &str) -> Result<AgentLease, Error> {
        let row = sqlx::query::query(
            "SELECT lease_id,campaign_id,operation_id,work_unit_id,role,session_id,principal_id,
                    paths_json,generation,state,expires_at,created_at,updated_at,
                    COALESCE(released_by,'') AS released_by,released_at,renewed_at
             FROM agent_leases WHERE lease_id=?1",
        )
        .bind(lease_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        lease_from_row(&row)
    }

    pub async fn renew_agent_lease(
        &self,
        lease_id: &str,
        generation: u64,
        ttl_secs: i64,
    ) -> Result<AgentLease, Error> {
        if ttl_secs <= 0 {
            return Err(Error::Invalid("agent lease TTL"));
        }
        let now = Utc::now().to_rfc3339();
        let expires_at = (Utc::now() + chrono::Duration::seconds(ttl_secs)).to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_leases
             SET expires_at=?1,updated_at=?2,renewed_at=?2
             WHERE lease_id=?3 AND generation=?4 AND state='ACTIVE' AND expires_at>?2",
        )
        .bind(&expires_at)
        .bind(&now)
        .bind(lease_id)
        .bind(i64::try_from(generation).map_err(|_| Error::Invalid("agent lease generation"))?)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict(
                "agent lease is expired, fenced or not renewable",
            ));
        }
        self.agent_lease(lease_id).await
    }

    pub async fn release_agent_lease(
        &self,
        lease_id: &str,
        actor: &str,
    ) -> Result<AgentLease, Error> {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("agent lease actor"));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_leases SET state='RELEASED',updated_at=?1,released_at=?1,released_by=?2
             WHERE lease_id=?3 AND state='ACTIVE'",
        )
        .bind(&now)
        .bind(actor)
        .bind(lease_id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent lease is not active"));
        }
        self.agent_lease(lease_id).await
    }

    /// Fence every ACTIVE lease whose TTL has elapsed. Core calls this on
    /// startup and before granting a replacement writer.
    pub async fn expire_agent_leases(&self, now: chrono::DateTime<Utc>) -> Result<u64, Error> {
        let now = now.to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_leases SET state='EXPIRED',updated_at=?1
             WHERE state='ACTIVE' AND expires_at<=?1",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(changed.rows_affected())
    }

    /// Frozen Core path scope for one campaign. Empty allowed paths mean the
    /// deployment imposes no path restriction; they never mean "any absolute
    /// path".
    pub async fn agent_campaign_scope(
        &self,
        campaign_id: &str,
    ) -> Result<(Vec<String>, Vec<String>), Error> {
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT allowed_paths_json,forbidden_paths_json
             FROM agent_campaign_facts WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((allowed, forbidden)) = row else {
            return Err(Error::Forbidden(
                "agent campaign facts are not frozen".into(),
            ));
        };
        Ok((
            serde_json::from_str(&allowed).map_err(|_| Error::Invalid("agent campaign paths"))?,
            serde_json::from_str(&forbidden).map_err(|_| Error::Invalid("agent campaign paths"))?,
        ))
    }

    /// Exact project baseline for an implementation WorkUnit. A repair uses the
    /// rejected candidate instead; this method is never used for repair.
    pub async fn agent_campaign_base_commit(&self, campaign_id: &str) -> Result<String, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT p.base_commit
             FROM campaigns c
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             WHERE c.id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|(base,)| base).ok_or(Error::NotFound)
    }

    /// Freeze the only commands a writer change set may declare for one
    /// WorkUnit. An empty allowlist makes a writer fail closed.
    pub async fn freeze_agent_commands(
        &self,
        campaign_id: &str,
        work_unit_id: &str,
        commands: &[String],
        actor: &str,
    ) -> Result<(), Error> {
        if campaign_id.trim().is_empty()
            || work_unit_id.trim().is_empty()
            || commands.is_empty()
            || actor.trim().is_empty()
        {
            return Err(Error::Invalid("agent frozen commands"));
        }
        for command in commands {
            if command.trim().is_empty()
                || command.trim() != command
                || command.len() > 1_024
                || command.chars().any(char::is_control)
            {
                return Err(Error::Invalid("agent frozen command"));
            }
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin().await?;
        let existing: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT command FROM agent_frozen_commands
             WHERE campaign_id=?1 AND work_unit_id=?2 ORDER BY command",
        )
        .bind(campaign_id)
        .bind(work_unit_id)
        .fetch_all(&mut *tx)
        .await?;
        if !existing.is_empty() {
            let existing = existing
                .into_iter()
                .map(|(command,)| command)
                .collect::<std::collections::BTreeSet<_>>();
            let requested = commands
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            if existing != requested {
                return Err(Error::Conflict(
                    "frozen writer commands are already set for this WorkUnit",
                ));
            }
            tx.rollback().await?;
            return Ok(());
        }
        for command in commands {
            sqlx::query::query(
                "INSERT INTO agent_frozen_commands
                 (campaign_id,work_unit_id,command,created_by,created_at)
                 VALUES (?1,?2,?3,?4,?5)",
            )
            .bind(campaign_id)
            .bind(work_unit_id)
            .bind(command)
            .bind(actor)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(map_sql)?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn agent_frozen_commands(
        &self,
        campaign_id: &str,
        work_unit_id: &str,
    ) -> Result<Vec<String>, Error> {
        let rows: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT command FROM agent_frozen_commands
             WHERE campaign_id=?1 AND work_unit_id=?2 ORDER BY command",
        )
        .bind(campaign_id)
        .bind(work_unit_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(command,)| command).collect())
    }

    /// Effective Gate outcome, including immutable revisions. A packet must
    /// always use the current projection, never the base decision alone.
    pub async fn agent_gate_current(&self, candidate_id: &str) -> Result<Option<String>, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT outcome FROM gate_decisions_current WHERE candidate_id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(outcome,)| outcome))
    }

    /// Candidate ids in one campaign whose lineage contains the given commit.
    /// A repair packet requires zero descendants; consume requires exactly the
    /// new C+1 result.
    pub async fn agent_candidate_descendants(
        &self,
        campaign_id: &str,
        candidate_sha: &str,
    ) -> Result<Vec<String>, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT cd.id,cd.lineage_json
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let mut descendants = Vec::new();
        for (candidate_id, lineage_json) in rows {
            let lineage: Vec<String> = serde_json::from_str(&lineage_json)
                .map_err(|_| Error::Invalid("candidate lineage"))?;
            if lineage.iter().any(|parent| parent == candidate_sha) {
                descendants.push(candidate_id);
            }
        }
        Ok(descendants)
    }

    /// Ensure the rejected candidate's Attempt has its immutable WorkGraph
    /// binding. New materializations write it when scheduling; this repairs a
    /// legacy row created before the binding was written and never widens it.
    pub async fn ensure_attempt_work_unit_binding_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<(), Error> {
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT b.attempt_id FROM agent_attempt_work_units b
             JOIN candidates cd ON cd.attempt_id=b.attempt_id
             WHERE cd.id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        if existing.is_some() {
            return Ok(());
        }
        let row: Option<(String, String, i64, String, String)> = sqlx::query_as::query_as(
            "SELECT cd.attempt_id,w.campaign_id,w.graph_revision,w.unit_id,w.updated_at
             FROM candidates cd
             JOIN runs r ON r.id=(SELECT run_id FROM attempts WHERE id=cd.attempt_id)
             JOIN agent_campaign_work_units w ON w.campaign_id=r.campaign_id
             WHERE cd.id=?1 AND (w.candidate_id=cd.id OR w.attempt_id=cd.attempt_id)
             LIMIT 1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((attempt_id, campaign_id, graph_revision, unit_id, updated_at)) = row else {
            return Err(Error::Forbidden(
                "the rejected candidate has no frozen WorkGraph/WorkUnit binding".into(),
            ));
        };
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT OR IGNORE INTO agent_attempt_work_units
             (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,'core:repair-scheduler',?5)",
        )
        .bind(&attempt_id)
        .bind(&campaign_id)
        .bind(graph_revision)
        .bind(&unit_id)
        .bind(&updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Exact attempt -> frozen WorkGraph revision -> WorkUnit binding.
    pub async fn agent_attempt_work_unit(
        &self,
        attempt_id: &str,
    ) -> Result<(String, u32, String), Error> {
        let row: Option<(String, i64, String)> = sqlx::query_as::query_as(
            "SELECT campaign_id,work_graph_revision,work_unit_id
             FROM agent_attempt_work_units WHERE attempt_id=?1",
        )
        .bind(attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((campaign_id, revision, unit_id)) = row else {
            return Err(Error::Forbidden(
                "the failed Attempt has no frozen WorkGraph/WorkUnit binding".into(),
            ));
        };
        Ok((
            campaign_id,
            u32::try_from(revision).map_err(|_| Error::Invalid("attempt WorkGraph revision"))?,
            unit_id,
        ))
    }

    /// Durable, read-only identity/spec context for one candidate. The writer
    /// prompt uses this instead of model-supplied repository facts.
    pub async fn agent_candidate_context(
        &self,
        candidate_id: &str,
    ) -> Result<AgentCandidateContext, Error> {
        let row = sqlx::query::query(
            "SELECT ac.project_id,p.repository,p.identity,
                    COALESCE(aps.base_commit,p.base_commit) AS base_commit,
                    cd.id,cd.commit_sha,cd.tree_sha,cd.attempt_id,cd.lineage_json,aps.spec_json
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             LEFT JOIN attempt_specs aps ON aps.attempt_id=cd.attempt_id
             WHERE cd.id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let lineage_json: String = row.try_get("lineage_json")?;
        Ok(AgentCandidateContext {
            project_id: row.try_get("project_id")?,
            repository: row.try_get("repository")?,
            project_identity: row.try_get("identity")?,
            base_commit: row.try_get("base_commit")?,
            candidate_id: row.try_get("id")?,
            commit_sha: row.try_get("commit_sha")?,
            tree_sha: row.try_get("tree_sha")?,
            attempt_id: row.try_get("attempt_id")?,
            lineage: serde_json::from_str(&lineage_json)
                .map_err(|_| Error::Invalid("candidate lineage"))?,
            spec_json: row.try_get("spec_json")?,
        })
    }

    /// Bounded failed-check context for the writer prompt. Every packet ref is
    /// re-read from the immutable receipt and its stored SHA-256 is rechecked.
    pub async fn agent_repair_check_context(
        &self,
        packet: &AgentRepairPacket,
    ) -> Result<Vec<serde_json::Value>, Error> {
        if packet.failed_check_refs.is_empty() {
            return Err(Error::Forbidden(
                "repair packet has no failed-check context".into(),
            ));
        }
        let mut context = Vec::new();
        for reference in &packet.failed_check_refs {
            let row = sqlx::query::query(
                "SELECT receipt_id,campaign_id,work_item_id,attempt_id,check_id,suite,
                        command_json,command_sha256,candidate_sha256,candidate_commit_sha,
                        candidate_tree_sha,exit_code,expected_exit,outcome,result_sha256
                 FROM execution_check_receipts WHERE receipt_id=?1",
            )
            .bind(&reference.r#ref)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| Error::Forbidden("failed-check receipt no longer exists".into()))?;
            let value = serde_json::json!({
                "receiptId": row.try_get::<String, _>("receipt_id")?,
                "campaignId": row.try_get::<String, _>("campaign_id")?,
                "workItemId": row.try_get::<String, _>("work_item_id")?,
                "attemptId": row.try_get::<String, _>("attempt_id")?,
                "checkId": row.try_get::<String, _>("check_id")?,
                "suite": row.try_get::<String, _>("suite")?,
                "commandJson": row.try_get::<String, _>("command_json")?,
                "commandSha256": row.try_get::<String, _>("command_sha256")?,
                "candidateSha256": row.try_get::<String, _>("candidate_sha256")?,
                "candidateCommitSha": row.try_get::<String, _>("candidate_commit_sha")?,
                "candidateTreeSha": row.try_get::<String, _>("candidate_tree_sha")?,
                "exitCode": row.try_get::<Option<i64>, _>("exit_code")?,
                "expectedExit": row.try_get::<i64, _>("expected_exit")?,
                "outcome": row.try_get::<String, _>("outcome")?,
                "resultSha256": row.try_get::<String, _>("result_sha256")?,
            });
            let digest = evidence_digest(&value);
            if digest != reference.sha256 {
                return Err(Error::Forbidden(
                    "failed-check receipt digest no longer matches the repair packet".into(),
                ));
            }
            context.push(value);
        }
        Ok(context)
    }

    /// Bounded finding context for the writer prompt, derived from the same
    /// durable disposition/receipt rows as the packet evidence refs.
    pub async fn agent_repair_finding_context(
        &self,
        candidate_id: &str,
    ) -> Result<Vec<serde_json::Value>, Error> {
        Ok(self
            .repair_finding_entries(candidate_id)
            .await?
            .into_iter()
            .map(|(_, value)| value)
            .collect())
    }

    /// Derive a bounded repair packet from durable Core state. The caller
    /// supplies only campaign and candidate id; WorkUnit, operation, paths,
    /// commands, Gate/check evidence and findings are read from immutable rows.
    pub async fn create_agent_repair_packet(
        &self,
        input: NewAgentRepairPacket<'_>,
    ) -> Result<AgentRepairPacket, Error> {
        if input.campaign_id.trim().is_empty()
            || input.campaign_id.trim() != input.campaign_id
            || input.rejected_candidate_id.trim().is_empty()
            || input.rejected_candidate_id.trim() != input.rejected_candidate_id
        {
            return Err(Error::Invalid("agent repair packet input"));
        }
        let candidate: Option<(String, String, String, Option<String>)> = sqlx::query_as::query_as(
            "SELECT cd.commit_sha,cd.lineage_json,cd.attempt_id,aps.spec_json
                 FROM candidates cd
                 JOIN attempts a ON a.id=cd.attempt_id
                 JOIN runs r ON r.id=a.run_id
                 JOIN campaigns c ON c.id=r.campaign_id
                 LEFT JOIN attempt_specs aps ON aps.attempt_id=cd.attempt_id
                 WHERE cd.id=?1 AND c.id=?2",
        )
        .bind(input.rejected_candidate_id)
        .bind(input.campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((rejected_sha, lineage_json, attempt_id, spec_json)) = candidate else {
            return Err(Error::Forbidden(
                "agent repair packet candidate is not in this campaign".into(),
            ));
        };
        if !is_commit_sha(&rejected_sha) {
            return Err(Error::Invalid("agent repair packet candidate sha"));
        }
        let Some(spec_json) = spec_json else {
            return Err(Error::Forbidden(
                "agent repair packet candidate has no frozen Attempt spec".into(),
            ));
        };
        let spec: super::ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("agent repair packet attempt spec"))?;
        if self
            .agent_gate_current(input.rejected_candidate_id)
            .await?
            .as_deref()
            != Some("REPAIR_REQUIRED")
        {
            return Err(Error::Forbidden(
                "agent repair packet requires the current Gate outcome REPAIR_REQUIRED".into(),
            ));
        }
        if !self
            .agent_candidate_descendants(input.campaign_id, &rejected_sha)
            .await?
            .is_empty()
        {
            return Err(Error::Forbidden(
                "agent repair packet candidate already has a descendant candidate".into(),
            ));
        }
        let lineage: Vec<String> = serde_json::from_str(&lineage_json)
            .map_err(|_| Error::Invalid("agent repair packet candidate lineage"))?;
        let parent_candidate_sha = match lineage.last() {
            Some(parent) if is_commit_sha(parent) => Some(parent.clone()),
            Some(_) => return Err(Error::Invalid("agent repair packet parent candidate")),
            None => None,
        };
        let candidate_ordinal = u32::try_from(lineage.len())
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or_else(|| Error::Invalid("agent repair packet candidate ordinal"))?;
        let next_candidate_ordinal = candidate_ordinal
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("agent repair packet candidate ordinal"))?;
        let (mapped_campaign, graph_revision, mapped_unit) =
            self.agent_attempt_work_unit(&attempt_id).await?;
        if mapped_campaign != input.campaign_id {
            return Err(Error::Forbidden(
                "the failed Attempt binding names another Campaign".into(),
            ));
        }
        let checks = match self
            .repair_failed_checks(input.campaign_id, &attempt_id, &rejected_sha)
            .await?
        {
            Some(checks) => {
                if mapped_unit != checks.work_unit_id {
                    return Err(Error::Forbidden(
                        "the failed check WorkUnit differs from the Attempt binding".into(),
                    ));
                }
                checks
            }
            None => RepairCheckSet {
                work_unit_id: mapped_unit.clone(),
                refs: Vec::new(),
                commands: Vec::new(),
            },
        };
        let work_unit = self
            .agent_frozen_work_unit(input.campaign_id, graph_revision, &mapped_unit)
            .await?;
        if work_unit.paths.is_empty() {
            return Err(Error::Forbidden(
                "the frozen WorkUnit has no writable paths".into(),
            ));
        }
        let (campaign_allowed, campaign_forbidden) =
            self.agent_campaign_scope(input.campaign_id).await?;
        let mut allowed_paths = work_unit
            .paths
            .iter()
            .filter(|path| {
                (spec.allowed_paths.is_empty()
                    || spec
                        .allowed_paths
                        .iter()
                        .any(|granted| crate::lead::path_within(path, granted)))
                    && (campaign_allowed.is_empty()
                        || campaign_allowed
                            .iter()
                            .any(|granted| crate::lead::path_within(path, granted)))
            })
            .cloned()
            .collect::<Vec<_>>();
        allowed_paths.sort();
        allowed_paths.dedup();
        if allowed_paths.is_empty() {
            return Err(Error::Forbidden(
                "the repair WorkUnit has no path inside the frozen scopes".into(),
            ));
        }
        if allowed_paths.iter().any(|path| {
            campaign_forbidden
                .iter()
                .any(|blocked| path_overlaps(path, blocked))
        }) {
            return Err(Error::Forbidden(
                "a repair WorkUnit path is forbidden by the campaign scope".into(),
            ));
        }
        let spec_commands = spec
            .checks
            .iter()
            .map(|check| check.command.join(" "))
            .collect::<std::collections::BTreeSet<_>>();
        if checks
            .commands
            .iter()
            .any(|command| !spec_commands.contains(command))
        {
            return Err(Error::Forbidden(
                "a failed check command is not in the frozen Attempt spec".into(),
            ));
        }
        let finding_refs = self
            .repair_finding_refs(input.rejected_candidate_id)
            .await?;
        if checks.refs.is_empty() && finding_refs.is_empty() {
            return Err(Error::Forbidden(
                "agent repair packet requires a commit-bound durable failed check or an open finding"
                    .into(),
            ));
        }
        let allowed_commands = if checks.commands.is_empty() {
            let mut commands = spec_commands
                .iter()
                .filter(|command| !command.trim().is_empty())
                .map(|command| (*command).to_owned())
                .collect::<Vec<_>>();
            commands.sort();
            commands.dedup();
            commands
        } else {
            checks.commands.clone()
        };
        if allowed_commands.is_empty() {
            return Err(Error::Forbidden(
                "repair packet has no frozen commands".into(),
            ));
        }
        let operation_id = self
            .repair_operation(input.campaign_id, &mapped_unit, &attempt_id)
            .await?;
        let mut rejected_evidence_refs = checks.refs.clone();
        rejected_evidence_refs.extend(finding_refs.iter().cloned());
        rejected_evidence_refs.sort_by(|left, right| left.r#ref.cmp(&right.r#ref));
        rejected_evidence_refs.dedup();
        for reference in &rejected_evidence_refs {
            reference.validate()?;
        }
        let (risk, assurance) = self.agent_campaign_risk(input.campaign_id).await?;
        let allowed_json = serde_json::to_string(&allowed_paths)
            .map_err(|_| Error::Invalid("agent repair packet paths"))?;
        let forbidden_json = serde_json::to_string(&campaign_forbidden)
            .map_err(|_| Error::Invalid("agent repair packet paths"))?;
        let commands_json = serde_json::to_string(&allowed_commands)
            .map_err(|_| Error::Invalid("agent repair packet commands"))?;
        let evidence_json = serde_json::to_string(&rejected_evidence_refs)
            .map_err(|_| Error::Invalid("agent repair packet evidence"))?;
        let failed_json = serde_json::to_string(&checks.refs)
            .map_err(|_| Error::Invalid("agent repair packet checks"))?;
        let findings_json = serde_json::to_string(&finding_refs)
            .map_err(|_| Error::Invalid("agent repair packet findings"))?;
        let packet_id = format!("repair-packet-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        // Recheck under the writer lock so a concurrent descendant or Gate
        // revision cannot slip between derivation and insertion.
        if self
            .agent_gate_current(input.rejected_candidate_id)
            .await?
            .as_deref()
            != Some("REPAIR_REQUIRED")
            || !self
                .agent_candidate_descendants(input.campaign_id, &rejected_sha)
                .await?
                .is_empty()
        {
            return Err(Error::Forbidden(
                "repair candidate Gate changed or a descendant appeared".into(),
            ));
        }
        sqlx::query::query(
            "INSERT INTO agent_repair_packets
             (packet_id,campaign_id,operation_id,work_unit_id,rejected_candidate_id,
              rejected_candidate_sha,parent_candidate_sha,candidate_ordinal,
              next_candidate_ordinal,risk,assurance,allowed_paths_json,
              forbidden_paths_json,allowed_commands_json,rejected_evidence_refs_json,
              failed_check_refs_json,finding_refs_json,state,handoff_id,expires_at,
              result_candidate_id,result_candidate_sha,created_by,created_at,bound_at,
              closed_at,closed_by,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
                     'OPEN',NULL,NULL,NULL,NULL,'core',?18,NULL,NULL,NULL,?18)",
        )
        .bind(&packet_id)
        .bind(input.campaign_id)
        .bind(&operation_id)
        .bind(&mapped_unit)
        .bind(input.rejected_candidate_id)
        .bind(&rejected_sha)
        .bind(&parent_candidate_sha)
        .bind(i64::from(candidate_ordinal))
        .bind(i64::from(next_candidate_ordinal))
        .bind(format!("{risk:?}"))
        .bind(assurance_code(assurance))
        .bind(&allowed_json)
        .bind(&forbidden_json)
        .bind(&commands_json)
        .bind(&evidence_json)
        .bind(&failed_json)
        .bind(&findings_json)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_repair_packet(&packet_id).await
    }

    /// Schedule the production V3 Repairer Attempt for an OPEN repair packet.
    /// The rejected candidate is the exact base commit; the frozen WorkUnit
    /// paths and packet commands remain the only write/check scope. The new
    /// Attempt is bound to the same WorkGraph unit and gets a persisted repairer
    /// tool pack copied from the Campaign's implementer pack.
    pub async fn schedule_v3_repair_attempt(
        &self,
        packet: &AgentRepairPacket,
        repair_reason: &str,
    ) -> Result<(String, String), Error> {
        if packet.state != "OPEN" || packet.result_candidate_id.is_some() {
            return Err(Error::Conflict(
                "only an OPEN repair packet without a result can be scheduled",
            ));
        }
        let rejected: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT aps.attempt_id,aps.spec_json
             FROM candidates cd
             JOIN attempt_specs aps ON aps.attempt_id=cd.attempt_id
             WHERE cd.id=?1",
        )
        .bind(&packet.rejected_candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((rejected_attempt_id, rejected_spec_json)) = rejected else {
            return Err(Error::Forbidden(
                "repair scheduling requires the rejected Attempt spec".into(),
            ));
        };
        let original: super::ActionSpec = serde_json::from_str(&rejected_spec_json)
            .map_err(|_| Error::Invalid("stored rejected Attempt ActionSpec"))?;
        let findings = self
            .repair_finding_entries(&packet.rejected_candidate_id)
            .await?;
        let mut finding_messages = Vec::new();
        for (_, value) in &findings {
            let message = value
                .pointer("/finding/message")
                .and_then(serde_json::Value::as_str)
                .or_else(|| value.get("message").and_then(serde_json::Value::as_str));
            if let Some(message) = message {
                let bounded = message.chars().take(500).collect::<String>();
                if !finding_messages.contains(&bounded) {
                    finding_messages.push(bounded);
                }
            }
        }
        let findings_summary = if finding_messages.is_empty() {
            "Resolve every failed frozen check and preserve the frozen scope.".to_owned()
        } else {
            finding_messages
                .iter()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ")
                .chars()
                .take(2_000)
                .collect::<String>()
        };
        let reason = repair_reason.trim().chars().take(800).collect::<String>();
        let mut objective = format!(
            "Repair the rejected candidate {} for WorkUnit {}. Work from this exact candidate base and stay inside the frozen allowed paths. Resolve the recorded findings or failed checks, add regression coverage for every fix, and run the frozen checks before returning final. Findings: {}",
            packet.rejected_candidate_sha, packet.work_unit_id, findings_summary
        );
        if !reason.is_empty() {
            objective.push_str(&format!(" Operator context: {reason}"));
        }
        if objective.chars().count() > 3_900 {
            objective = objective.chars().take(3_900).collect::<String>();
        }
        let allowed_commands = packet
            .allowed_commands
            .iter()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let mut spec = original;
        spec.base_commit = packet.rejected_candidate_sha.clone();
        spec.allowed_paths = packet.allowed_paths.clone();
        for forbidden in &packet.forbidden_paths {
            if !spec.excluded_paths.contains(forbidden) {
                spec.excluded_paths.push(forbidden.clone());
            }
        }
        spec.checks
            .retain(|check| allowed_commands.contains(&check.command.join(" ")));
        if spec.checks.is_empty() {
            return Err(Error::Forbidden(
                "repair packet commands do not match the frozen Attempt checks".into(),
            ));
        }
        spec.objective = objective.clone();
        spec.objective_sha256 = super::sha256_hex(objective.as_bytes());
        let spec_json = serde_json::to_string(&spec)
            .map_err(|_| Error::Invalid("repair Attempt ActionSpec encoding"))?;
        let spec_sha256 = super::sha256_hex(spec_json.as_bytes());
        let pack = self
            .agent_v3_tool_pack(&packet.campaign_id, "implementer")
            .await?;
        let catalog = self.agent_tool_catalog().await?;
        crate::tool_registry::validate_tool_pack(
            &pack.allowed_tools,
            &spec,
            &pack.gateway_tools,
            &pack.skills,
            &catalog,
        )
        .map_err(Error::Forbidden)?;
        let unit: Option<(i64, String, String)> = sqlx::query_as::query_as(
            "SELECT w.graph_revision,w.status,c.action_id
             FROM agent_campaign_work_units w
             JOIN campaigns c ON c.id=w.campaign_id
             WHERE w.campaign_id=?1 AND w.unit_id=?2",
        )
        .bind(&packet.campaign_id)
        .bind(&packet.work_unit_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((graph_revision, status, campaign_action_id)) = unit else {
            return Err(Error::NotFound);
        };
        if status != "RUNNING" {
            return Err(Error::Conflict(
                "the repair WorkUnit is not in the RUNNING state",
            ));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current_packet: Option<(String, Option<String>)> = sqlx::query_as::query_as(
            "SELECT state,result_candidate_id FROM agent_repair_packets WHERE packet_id=?1",
        )
        .bind(&packet.packet_id)
        .fetch_optional(&mut *tx)
        .await?;
        if current_packet != Some(("OPEN".to_owned(), None)) {
            return Err(Error::Conflict(
                "repair packet changed before the repair Attempt was scheduled",
            ));
        }
        sqlx::query::query(
            "INSERT OR IGNORE INTO agent_attempt_work_units
             (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,'core:repair-scheduler',?5)",
        )
        .bind(&rejected_attempt_id)
        .bind(&packet.campaign_id)
        .bind(graph_revision)
        .bind(&packet.work_unit_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO agent_v3_tool_packs
             (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
              created_by,created_at)
             SELECT campaign_id,'repairer',allowed_tools_json,gateway_tools_json,skills_json,
                    source,'core:repair-scheduler',?2
             FROM agent_v3_tool_packs WHERE campaign_id=?1 AND role='implementer'",
        )
        .bind(&packet.campaign_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        let active_repair: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT a.id FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN attempt_specs aps ON aps.attempt_id=a.id
             WHERE r.campaign_id=?1 AND aps.base_commit=?2
               AND r.status IN ('QUEUED','RUNNING','REPAIR_REQUIRED')
               AND a.status IN ('QUEUED','LEASED')
             LIMIT 1",
        )
        .bind(&packet.campaign_id)
        .bind(&packet.rejected_candidate_sha)
        .fetch_optional(&mut *tx)
        .await?;
        if active_repair.is_some() {
            return Err(Error::Conflict(
                "a repair Attempt is already active for this rejected candidate",
            ));
        }
        let run_id = Uuid::new_v4().to_string();
        let attempt_id = Uuid::new_v4().to_string();
        sqlx::query::query("INSERT INTO runs VALUES (?1,?2,'QUEUED',?3)")
            .bind(&run_id)
            .bind(&packet.campaign_id)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at) VALUES (?1,?2,'QUEUED',?3)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempt_specs(attempt_id,action_id,base_commit,spec_json,spec_sha256)
             VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(&attempt_id)
        .bind(&campaign_action_id)
        .bind(&packet.rejected_candidate_sha)
        .bind(&spec_json)
        .bind(&spec_sha256)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_attempt_work_units
             (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,'core:repair-scheduler',?5)",
        )
        .bind(&attempt_id)
        .bind(&packet.campaign_id)
        .bind(graph_revision)
        .bind(&packet.work_unit_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "UPDATE agent_campaign_work_units
             SET status='RUNNING',run_id=?1,attempt_id=?2,updated_at=?3
             WHERE campaign_id=?4 AND unit_id=?5 AND status='RUNNING'",
        )
        .bind(&run_id)
        .bind(&attempt_id)
        .bind(&now)
        .bind(&packet.campaign_id)
        .bind(&packet.work_unit_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((attempt_id, run_id))
    }

    pub async fn agent_repair_packet(&self, packet_id: &str) -> Result<AgentRepairPacket, Error> {
        let row = sqlx::query::query(
            "SELECT packet_id,campaign_id,operation_id,work_unit_id,rejected_candidate_id,
                    rejected_candidate_sha,parent_candidate_sha,candidate_ordinal,
                    next_candidate_ordinal,risk,assurance,allowed_paths_json,
                    forbidden_paths_json,allowed_commands_json,
                    rejected_evidence_refs_json,failed_check_refs_json,finding_refs_json,
                    state,handoff_id,expires_at,result_candidate_id,result_candidate_sha,
                    created_by,created_at,bound_at,closed_at,closed_by,updated_at
             FROM agent_repair_packets WHERE packet_id=?1",
        )
        .bind(packet_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        repair_packet_from_row(&row)
    }

    /// Bind a packet to its one dispatched/running repair handoff. Every scope,
    /// lease and evidence check happens before the single `OPEN -> BOUND`
    /// update; a failed check leaves the packet OPEN.
    pub async fn bind_agent_repair_packet(
        &self,
        packet_id: &str,
        handoff_id: &str,
    ) -> Result<AgentRepairPacket, Error> {
        let packet = self.agent_repair_packet(packet_id).await?;
        if packet.handoff_id.as_deref() == Some(handoff_id) && packet.state == "BOUND" {
            return Ok(packet);
        }
        if packet.state != "OPEN" || packet.handoff_id.is_some() {
            return Err(Error::Conflict(
                "agent repair packet is already bound or closed",
            ));
        }
        let gate_stale = self
            .agent_gate_current(&packet.rejected_candidate_id)
            .await?
            .as_deref()
            != Some("REPAIR_REQUIRED");
        let has_descendant = !self
            .agent_candidate_descendants(&packet.campaign_id, &packet.rejected_candidate_sha)
            .await?
            .is_empty();
        if gate_stale || has_descendant {
            let _ = self.cancel_agent_repair_packet(packet_id).await;
            return Err(Error::Forbidden(
                "repair packet candidate Gate changed or already has a descendant".into(),
            ));
        }
        if packet.allowed_commands.is_empty() {
            return Err(Error::Forbidden(
                "repair packet has no frozen commands".into(),
            ));
        }
        let handoff = self.agent_handoff(handoff_id).await?;
        if !matches!(
            handoff.state,
            HandoffState::Dispatched | HandoffState::Running
        ) {
            return Err(Error::Conflict(
                "agent repair packet requires a dispatched or running handoff",
            ));
        }
        let expires = chrono::DateTime::parse_from_rfc3339(&handoff.envelope.expires_at)
            .map_err(|_| Error::Invalid("repair handoff expiry"))?
            .with_timezone(&Utc);
        if expires <= Utc::now() {
            return Err(Error::Forbidden("repair handoff has expired".into()));
        }
        let constraints = &handoff.envelope.constraints;
        if handoff.envelope.task != HandoffTask::Repair
            || handoff.envelope.to_role != "repairer"
            || handoff.envelope.expected_schema
                != crate::agent_handoff::role_output_schema("repairer").unwrap_or_default()
            || handoff.envelope.campaign_id != packet.campaign_id
            || handoff.envelope.operation_id != packet.operation_id
            || constraints.work_unit_id.as_deref() != Some(packet.work_unit_id.as_str())
            || constraints.candidate_sha.as_deref() != Some(packet.rejected_candidate_sha.as_str())
            || constraints.repair_packet_id.as_deref() != Some(packet.packet_id.as_str())
        {
            return Err(Error::Forbidden(
                "repair handoff does not match the repair packet".into(),
            ));
        }
        let session_id = handoff
            .envelope
            .to_session_id
            .as_deref()
            .ok_or_else(|| Error::Forbidden("repair handoff has no target session".into()))?;
        let session = self.agent_session(session_id).await?;
        crate::agent_runtime::implementation::validate_writer_session(
            self,
            crate::agent_runtime::implementation::WriterRole::Repairer,
            &session,
        )
        .await
        .map_err(|error| Error::Forbidden(error.to_string()))?;
        let lease_id = handoff
            .envelope
            .lease_id
            .as_deref()
            .ok_or_else(|| Error::Forbidden("repair handoff has no lease".into()))?;
        let lease = self.agent_lease(lease_id).await?;
        crate::agent_runtime::implementation::validate_writer_lease(
            "repairer",
            &handoff.envelope,
            &session,
            &lease,
            Utc::now(),
        )
        .map_err(|error| Error::Forbidden(error.to_string()))?;
        if constraints.allowed_paths.is_empty()
            || constraints.allowed_paths.iter().any(|path| {
                !packet
                    .allowed_paths
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
            })
        {
            return Err(Error::Forbidden(
                "repair handoff path is outside the repair packet scope".into(),
            ));
        }
        let mut forbidden = packet.forbidden_paths.clone();
        forbidden.extend(constraints.forbidden_paths.iter().cloned());
        if constraints
            .allowed_paths
            .iter()
            .any(|path| forbidden.iter().any(|blocked| path_overlaps(path, blocked)))
        {
            return Err(Error::Forbidden(
                "repair handoff path is forbidden by the packet scope".into(),
            ));
        }
        let rejected = packet
            .rejected_evidence_refs
            .iter()
            .map(|reference| reference.sha256.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        if handoff
            .envelope
            .evidence_refs
            .iter()
            .any(|reference| rejected.contains(reference.sha256.as_str()))
        {
            return Err(Error::Forbidden(
                "repair handoff must not reuse rejected-candidate evidence".into(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_repair_packets
             SET state='BOUND',handoff_id=?1,bound_at=?2,expires_at=?3,updated_at=?2
             WHERE packet_id=?4 AND state='OPEN' AND handoff_id IS NULL",
        )
        .bind(handoff_id)
        .bind(&now)
        .bind(&handoff.envelope.expires_at)
        .bind(packet_id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent repair packet is already bound"));
        }
        self.agent_repair_packet(packet_id).await
    }

    /// Close a bound packet after Core created and recorded candidate C+1. The
    /// candidate must be the next lineage step from the rejected candidate.
    pub async fn consume_agent_repair_packet(
        &self,
        packet_id: &str,
        result_candidate_id: &str,
    ) -> Result<AgentRepairPacket, Error> {
        let packet = self.agent_repair_packet(packet_id).await?;
        if packet.state != "BOUND" {
            return Err(Error::Conflict(
                "only a bound repair packet can be consumed",
            ));
        }
        if self
            .agent_gate_current(&packet.rejected_candidate_id)
            .await?
            .as_deref()
            != Some("REPAIR_REQUIRED")
        {
            let _ = self.cancel_agent_repair_packet(packet_id).await;
            return Err(Error::Forbidden(
                "repair packet Gate is no longer REPAIR_REQUIRED".into(),
            ));
        }
        if result_candidate_id.trim().is_empty() {
            return Err(Error::Invalid("repair result candidate"));
        }
        let result: Option<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT cd.commit_sha,cd.tree_sha,cd.lineage_json,cd.created_at
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             WHERE cd.id=?1 AND c.id=?2",
        )
        .bind(result_candidate_id)
        .bind(&packet.campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((result_sha, result_tree, lineage_json, result_created_at)) = result else {
            return Err(Error::Forbidden(
                "repair result candidate is not in this campaign".into(),
            ));
        };
        let rejected: Option<(String, String)> =
            sqlx::query_as::query_as("SELECT commit_sha,tree_sha FROM candidates WHERE id=?1")
                .bind(&packet.rejected_candidate_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((rejected_sha, rejected_tree)) = rejected else {
            return Err(Error::Forbidden(
                "repair packet rejected candidate no longer exists".into(),
            ));
        };
        if !is_commit_sha(&result_sha)
            || !is_commit_sha(&result_tree)
            || result_candidate_id == packet.rejected_candidate_id
            || result_sha == rejected_sha
            || result_tree == rejected_tree
        {
            return Err(Error::Forbidden(
                "repair result is not a distinct candidate commit/tree".into(),
            ));
        }
        let descendants = self
            .agent_candidate_descendants(&packet.campaign_id, &packet.rejected_candidate_sha)
            .await?;
        if descendants != vec![result_candidate_id.to_string()] {
            return Err(Error::Forbidden(
                "repair result is not the only new descendant of the rejected candidate".into(),
            ));
        }
        let packet_created = chrono::DateTime::parse_from_rfc3339(&packet.created_at)
            .map_err(|_| Error::Invalid("repair packet creation time"))?;
        let result_created = chrono::DateTime::parse_from_rfc3339(&result_created_at)
            .map_err(|_| Error::Invalid("repair result creation time"))?;
        if result_created <= packet_created {
            return Err(Error::Forbidden(
                "repair result candidate predates the repair packet".into(),
            ));
        }
        let lineage: Vec<String> = serde_json::from_str(&lineage_json)
            .map_err(|_| Error::Invalid("repair result lineage"))?;
        let ordinal = u32::try_from(lineage.len())
            .ok()
            .and_then(|value| value.checked_add(1))
            .ok_or_else(|| Error::Invalid("repair result ordinal"))?;
        if ordinal != packet.next_candidate_ordinal
            || lineage.last().map(String::as_str) != Some(packet.rejected_candidate_sha.as_str())
        {
            return Err(Error::Forbidden(
                "repair result is not candidate C+1 from the rejected candidate".into(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_repair_packets
             SET state='CONSUMED',result_candidate_id=?1,result_candidate_sha=?2,
                 closed_at=?3,closed_by='core',updated_at=?3
             WHERE packet_id=?4 AND state='BOUND'",
        )
        .bind(result_candidate_id)
        .bind(&result_sha)
        .bind(&now)
        .bind(packet_id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent repair packet is not bound"));
        }
        self.agent_repair_packet(packet_id).await
    }

    pub async fn cancel_agent_repair_packet(
        &self,
        packet_id: &str,
    ) -> Result<AgentRepairPacket, Error> {
        let packet = self.agent_repair_packet(packet_id).await?;
        if packet.state != "OPEN" && packet.state != "BOUND" {
            return Err(Error::Conflict(
                "only an open or bound repair packet can be cancelled",
            ));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_repair_packets
             SET state='CANCELLED',closed_at=?1,closed_by='core',updated_at=?1
             WHERE packet_id=?2 AND state IN ('OPEN','BOUND')",
        )
        .bind(&now)
        .bind(packet_id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent repair packet is already closed"));
        }
        self.agent_repair_packet(packet_id).await
    }

    /// Reconcile repair packets against the current Gate and handoff deadline.
    /// An OPEN/BOUND packet whose candidate is no longer REPAIR_REQUIRED is
    /// CANCELLED; a bound packet past its handoff deadline is EXPIRED. Core
    /// calls this with lease expiry so a packet never remains BOUND indefinitely.
    pub async fn expire_agent_repair_packets(
        &self,
        now: chrono::DateTime<Utc>,
    ) -> Result<u64, Error> {
        let now = now.to_rfc3339();
        let _write = self.write_lock.lock().await;
        let stale = sqlx::query::query(
            "UPDATE agent_repair_packets
             SET state='CANCELLED',closed_at=?1,closed_by='core',updated_at=?1
             WHERE state IN ('OPEN','BOUND')
               AND NOT EXISTS (
                 SELECT 1 FROM gate_decisions_current g
                 WHERE g.candidate_id=agent_repair_packets.rejected_candidate_id
                   AND g.outcome='REPAIR_REQUIRED'
               )",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let expired = sqlx::query::query(
            "UPDATE agent_repair_packets
             SET state='EXPIRED',closed_at=?1,closed_by='core',updated_at=?1
             WHERE state='BOUND' AND expires_at IS NOT NULL AND expires_at<=?1",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(stale
            .rows_affected()
            .saturating_add(expired.rows_affected()))
    }

    /// Exact frozen route revision bound to a role session.
    pub async fn agent_route_revision(
        &self,
        role: &str,
        revision: u32,
    ) -> Result<AgentRouteRevision, Error> {
        let row: Option<(i64, String, String, String)> = sqlx::query_as::query_as(
            "SELECT enabled,provider,model,tool_pack
             FROM agent_role_route_revisions WHERE role=?1 AND revision=?2",
        )
        .bind(role)
        .bind(i64::from(revision))
        .fetch_optional(&self.pool)
        .await?;
        let Some((enabled, provider, model, tool_pack)) = row else {
            return Err(Error::NotFound);
        };
        Ok(AgentRouteRevision {
            role: role.into(),
            revision,
            enabled: enabled != 0,
            provider,
            model,
            tool_pack,
        })
    }

    async fn repair_failed_checks(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        candidate_sha: &str,
    ) -> Result<Option<RepairCheckSet>, Error> {
        let rows = self
            .repair_check_rows(campaign_id, attempt_id, candidate_sha)
            .await?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut work_unit_id: Option<String> = None;
        let mut refs = Vec::new();
        let mut commands = std::collections::BTreeSet::new();
        for row in rows {
            let row_work_unit: String = row.try_get("work_item_id")?;
            if row_work_unit.trim().is_empty()
                || row_work_unit.trim() != row_work_unit
                || row_work_unit.len() > 256
                || row_work_unit.chars().any(char::is_control)
            {
                return Err(Error::Invalid("agent repair packet check WorkUnit"));
            }
            if let Some(existing) = &work_unit_id {
                if existing != &row_work_unit {
                    return Err(Error::Forbidden(
                        "failed checks name different WorkUnits".into(),
                    ));
                }
            } else {
                work_unit_id = Some(row_work_unit.clone());
            }
            let command_json: String = row.try_get("command_json")?;
            let command: Vec<String> = serde_json::from_str(&command_json)
                .map_err(|_| Error::Invalid("agent repair packet check command"))?;
            if command.is_empty() || command.iter().any(|part| part.trim().is_empty()) {
                return Err(Error::Invalid("agent repair packet check command"));
            }
            commands.insert(command.join(" "));
            let receipt_id: String = row.try_get("receipt_id")?;
            let digest = evidence_digest(&serde_json::json!({
                "receiptId": receipt_id,
                "campaignId": campaign_id,
                "workItemId": row_work_unit,
                "attemptId": attempt_id,
                "checkId": row.try_get::<String, _>("check_id")?,
                "suite": row.try_get::<String, _>("suite")?,
                "commandJson": command_json,
                "commandSha256": row.try_get::<String, _>("command_sha256")?,
                "candidateSha256": row.try_get::<String, _>("candidate_sha256")?,
                "candidateCommitSha": row.try_get::<String, _>("candidate_commit_sha")?,
                "candidateTreeSha": row.try_get::<String, _>("candidate_tree_sha")?,
                "exitCode": row.try_get::<Option<i64>, _>("exit_code")?,
                "expectedExit": row.try_get::<i64, _>("expected_exit")?,
                "outcome": row.try_get::<String, _>("outcome")?,
                "resultSha256": row.try_get::<String, _>("result_sha256")?,
            }));
            refs.push(AgentRepairEvidence {
                r#ref: receipt_id,
                sha256: digest,
            });
        }
        Ok(Some(RepairCheckSet {
            work_unit_id: work_unit_id.ok_or_else(|| Error::Invalid("repair check WorkUnit"))?,
            refs,
            commands: commands.into_iter().collect(),
        }))
    }

    async fn repair_check_rows(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        candidate_sha: &str,
    ) -> Result<Vec<SqliteRow>, Error> {
        Ok(sqlx::query::query(
            "SELECT receipt_id,work_item_id,check_id,suite,command_json,command_sha256,
                    candidate_sha256,candidate_commit_sha,candidate_tree_sha,exit_code,
                    expected_exit,outcome,result_sha256
             FROM execution_check_receipts
             WHERE campaign_id=?1 AND attempt_id=?2 AND outcome='FAIL'
               AND candidate_commit_sha=?3
             ORDER BY created_at, sequence",
        )
        .bind(campaign_id)
        .bind(attempt_id)
        .bind(candidate_sha)
        .fetch_all(&self.pool)
        .await?)
    }

    async fn repair_finding_refs(
        &self,
        candidate_id: &str,
    ) -> Result<Vec<AgentRepairEvidence>, Error> {
        Ok(self
            .repair_finding_entries(candidate_id)
            .await?
            .into_iter()
            .map(|(reference, _)| reference)
            .collect())
    }

    async fn repair_finding_entries(
        &self,
        candidate_id: &str,
    ) -> Result<Vec<(AgentRepairEvidence, serde_json::Value)>, Error> {
        let rows = sqlx::query::query(
            "SELECT id,request_id,candidate_id,finding_id,route,status,evidence_refs_json
             FROM finding_dispositions
             WHERE candidate_id=?1 AND status='OPEN'
             ORDER BY created_at,id",
        )
        .bind(candidate_id)
        .fetch_all(&self.pool)
        .await?;
        let mut entries = Vec::new();
        for row in rows {
            let id: String = row.try_get("id")?;
            let value = serde_json::json!({
                "id": id,
                "requestId": row.try_get::<String, _>("request_id")?,
                "candidateId": row.try_get::<String, _>("candidate_id")?,
                "findingId": row.try_get::<String, _>("finding_id")?,
                "route": row.try_get::<String, _>("route")?,
                "status": row.try_get::<String, _>("status")?,
                "evidenceRefsJson": row.try_get::<String, _>("evidence_refs_json")?,
            });
            let digest = evidence_digest(&value);
            entries.push((
                AgentRepairEvidence {
                    r#ref: id,
                    sha256: digest,
                },
                value,
            ));
        }
        if !entries.is_empty() {
            return Ok(entries);
        }
        let receipts = sqlx::query::query(
            "SELECT receipt_id,commit_sha,tree_sha,findings_json
             FROM quality_receipts
             WHERE candidate_id=?1 AND result IN ('FAIL','CHANGES_REQUESTED')
               AND json_array_length(findings_json) > 0
             ORDER BY received_at,receipt_id",
        )
        .bind(candidate_id)
        .fetch_all(&self.pool)
        .await?;
        for row in receipts {
            let receipt_id: String = row.try_get("receipt_id")?;
            let commit_sha: String = row.try_get("commit_sha")?;
            let tree_sha: String = row.try_get("tree_sha")?;
            let findings_json: String = row.try_get("findings_json")?;
            let findings: Vec<crate::review::ReviewFinding> = serde_json::from_str(&findings_json)
                .map_err(|_| Error::Invalid("agent repair packet findings"))?;
            for finding in findings {
                let value = serde_json::json!({
                    "receiptId": receipt_id,
                    "candidateId": candidate_id,
                    "commitSha": commit_sha,
                    "treeSha": tree_sha,
                    "finding": finding,
                });
                let digest = evidence_digest(&value);
                entries.push((
                    AgentRepairEvidence {
                        r#ref: format!("{receipt_id}:{}", finding.id),
                        sha256: digest,
                    },
                    value,
                ));
            }
        }
        if entries.is_empty() {
            // Canonical V3 review evidence lives in role_verdicts, not the
            // legacy quality_receipts table. Derive repair evidence from the
            // exact Gate-selected reviewer verdicts so a finding-only Gate
            // repair still carries durable, hashed finding references.
            let verdicts = sqlx::query::query(
                "SELECT rv.verdict_id,rv.reviewer_specialization,rv.output_json
                 FROM role_verdicts rv
                 JOIN gate_decision_role_verdicts gv ON gv.verdict_id=rv.verdict_id
                 WHERE gv.candidate_id=?1 AND rv.validation='VALID'
                 ORDER BY rv.created_at,rv.verdict_id",
            )
            .bind(candidate_id)
            .fetch_all(&self.pool)
            .await?;
            for row in verdicts {
                let verdict_id: String = row.try_get("verdict_id")?;
                let specialization: String = row.try_get("reviewer_specialization")?;
                let output_json: String = row.try_get("output_json")?;
                let output: serde_json::Value = serde_json::from_str(&output_json)
                    .map_err(|_| Error::Invalid("agent repair packet reviewer verdict"))?;
                if output.get("result").and_then(serde_json::Value::as_str) == Some("PASS") {
                    continue;
                }
                let receipt_id = output
                    .get("receiptId")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&verdict_id)
                    .to_owned();
                let Some(findings) = output.get("findings").and_then(serde_json::Value::as_array)
                else {
                    continue;
                };
                for finding in findings {
                    let status = finding
                        .get("status")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("OPEN");
                    if matches!(status, "RESOLVED" | "REFUTED") {
                        continue;
                    }
                    let finding_id = finding
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .ok_or_else(|| Error::Invalid("agent repair packet finding id"))?;
                    let value = serde_json::json!({
                        "verdictId": verdict_id,
                        "receiptId": receipt_id,
                        "candidateId": candidate_id,
                        "reviewerSpecialization": specialization,
                        "finding": finding,
                    });
                    let digest = evidence_digest(&value);
                    entries.push((
                        AgentRepairEvidence {
                            r#ref: format!("{verdict_id}:{finding_id}"),
                            sha256: digest,
                        },
                        value,
                    ));
                }
            }
        }
        entries.sort_by(|left, right| left.0.r#ref.cmp(&right.0.r#ref));
        entries.dedup_by(|left, right| left.0 == right.0);
        Ok(entries)
    }

    pub async fn agent_frozen_work_unit(
        &self,
        campaign_id: &str,
        revision: u32,
        work_unit_id: &str,
    ) -> Result<crate::agentic::PlannedWorkUnit, Error> {
        let graph = self.agent_frozen_work_graph(campaign_id, revision).await?;
        graph
            .units
            .into_iter()
            .find(|unit| unit.id == work_unit_id)
            .ok_or_else(|| {
                Error::Forbidden(
                    "the Attempt WorkUnit is not in its frozen WorkGraph revision".into(),
                )
            })
    }

    async fn repair_operation(
        &self,
        campaign_id: &str,
        work_unit_id: &str,
        attempt_id: &str,
    ) -> Result<String, Error> {
        let operation: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT operation_id FROM progress_checkpoints
             WHERE campaign_id=?1 AND work_item_id=?2 AND attempt_id=?3
             ORDER BY created_at DESC,checkpoint_id DESC LIMIT 1",
        )
        .bind(campaign_id)
        .bind(work_unit_id)
        .bind(attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((operation_id,)) = operation else {
            return Err(Error::Forbidden(
                "agent repair packet requires a durable operation for the failed Attempt".into(),
            ));
        };
        if operation_id.trim().is_empty() || operation_id.trim() != operation_id {
            return Err(Error::Invalid("agent repair packet operation"));
        }
        Ok(operation_id)
    }

    async fn agent_campaign_risk(
        &self,
        campaign_id: &str,
    ) -> Result<(RiskClass, Assurance), Error> {
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT risk,assurance FROM agent_campaign_facts WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((risk, assurance)) = row else {
            return Err(Error::Forbidden(
                "agent campaign facts are not frozen".into(),
            ));
        };
        let risk = match risk.as_str() {
            "R0" => RiskClass::R0,
            "R1" => RiskClass::R1,
            "R2" => RiskClass::R2,
            "R3" => RiskClass::R3,
            _ => return Err(Error::Invalid("agent campaign risk")),
        };
        let assurance = match assurance.as_str() {
            "NONE" => Assurance::None,
            "STANDARD" => Assurance::Standard,
            "ELEVATED" => Assurance::Elevated,
            "CRITICAL" => Assurance::Critical,
            _ => return Err(Error::Invalid("agent campaign assurance")),
        };
        Ok((risk, assurance))
    }

    /// Return the first implementer/repairer/spec_manager/planner session in the
    /// Campaign whose session, identity or principal matches the reviewer. A
    /// reviewer may never review its own change, specification or plan.
    pub async fn agent_review_author_conflict(
        &self,
        campaign_id: &str,
        reviewer_session_id: &str,
        reviewer_identity_id: &str,
        reviewer_principal_id: &str,
    ) -> Result<Option<String>, Error> {
        let row: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT role,session_id,identity_id
             FROM agent_sessions
             WHERE campaign_id=?1
               AND role IN ('implementer','repairer','spec_manager','planner')
               AND (session_id=?2 OR identity_id=?3 OR principal_id=?4)
             ORDER BY role,session_id
             LIMIT 1",
        )
        .bind(campaign_id)
        .bind(reviewer_session_id)
        .bind(reviewer_identity_id)
        .bind(reviewer_principal_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(role, session_id, identity_id)| {
            format!("reviewer is also {role} session {session_id} identity {identity_id}")
        }))
    }

    /// Return the first ACTIVE write lease in the Campaign held by the reviewer
    /// session or principal. A reviewer must stay read-only and never share a
    /// writer lease with an implementer or repairer.
    pub async fn agent_review_active_lease(
        &self,
        campaign_id: &str,
        reviewer_session_id: &str,
        reviewer_identity_id: &str,
        reviewer_principal_id: &str,
    ) -> Result<Option<String>, Error> {
        let row: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT l.lease_id,l.role,l.session_id
             FROM agent_leases l
             LEFT JOIN agent_sessions s ON s.session_id=l.session_id
             WHERE l.campaign_id=?1 AND l.state='ACTIVE'
               AND (l.session_id=?2 OR l.principal_id=?3 OR s.identity_id=?4)
             ORDER BY l.lease_id
             LIMIT 1",
        )
        .bind(campaign_id)
        .bind(reviewer_session_id)
        .bind(reviewer_principal_id)
        .bind(reviewer_identity_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(lease_id, role, session_id)| {
            format!("lease {lease_id} for {role} session {session_id} is active")
        }))
    }

    /// Test-support only: insert a persisted handoff envelope directly so a
    /// test can prove the DB verdict guard revalidates the handoff independently
    /// of the admission path. Never available in a release build.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn insert_agent_handoff_fixture(
        &self,
        envelope: &crate::agent_handoff::HandoffEnvelope,
    ) -> Result<(), Error> {
        let json = serde_json::to_string(envelope)
            .map_err(|_| Error::Invalid("agent handoff envelope fixture"))?;
        let risk = serde_json::to_value(envelope.constraints.risk)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or(Error::Invalid("agent handoff risk fixture"))?;
        let assurance = serde_json::to_value(envelope.constraints.assurance)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or(Error::Invalid("agent handoff assurance fixture"))?;
        let lease_generation = envelope
            .lease_generation
            .map(i64::try_from)
            .transpose()
            .map_err(|_| Error::Invalid("agent handoff lease generation fixture"))?;
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_handoffs
             (handoff_id,schema,campaign_id,operation_id,parent_handoff_id,correlation_id,
              idempotency_key,request_digest,from_role,from_session_id,from_principal_id,
              to_role,to_session_id,task,expected_schema,risk,assurance,lease_id,state,
              envelope_json,revision,expires_at,created_at,updated_at,lease_generation)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
                     ?18,'DISPATCHED',?19,?20,?21,?22,?22,?23)",
        )
        .bind(&envelope.handoff_id)
        .bind(crate::agent_handoff::HANDOFF_SCHEMA)
        .bind(&envelope.campaign_id)
        .bind(&envelope.operation_id)
        .bind(&envelope.parent_handoff_id)
        .bind(&envelope.correlation_id)
        .bind(&envelope.idempotency_key)
        .bind(envelope.canonical_digest())
        .bind(&envelope.from_role)
        .bind(&envelope.from_session_id)
        .bind(&envelope.from_principal_id)
        .bind(&envelope.to_role)
        .bind(&envelope.to_session_id)
        .bind(envelope.task.as_str())
        .bind(&envelope.expected_schema)
        .bind(&risk)
        .bind(&assurance)
        .bind(&envelope.lease_id)
        .bind(&json)
        .bind(i64::from(envelope.revision))
        .bind(&envelope.expires_at)
        .bind(&envelope.created_at)
        .bind(lease_generation)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    /// Test-support only: seed the minimal campaign/action/project row set and
    /// frozen facts used by runtime-level tests. Production campaigns are
    /// created by the existing intake/lead path.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_campaign_fixture(&self) -> Result<(), Error> {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-1','/repo',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let objective_sha256 = crate::db::sha256_hex(b"objective");
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                                  objective_sha256,created_at)
             VALUES ('action-1','project-1','objective','fake','model','R1','AUTHORIZED',?1,?2)",
        )
        .bind(&objective_sha256)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let action_spec = serde_json::json!({
            "schema_version": 1,
            "project_id": "project-1",
            "repository": "/repo",
            "base_commit": "base",
            "objective": "objective",
            "objective_sha256": objective_sha256,
            "provider": "fake",
            "model": "model",
            "allowed_paths": ["native/src"],
            "environment_required": true,
            "environment_plan_id": "environment-plan",
            "environment_plan_sha256": "a".repeat(64),
            "environment_spec_id": "environment-spec",
            "environment_spec_sha256": "b".repeat(64),
            "environment_builder_image": "localhost/software-factory-dev:local",
            "environment_builder_image_digest": "sha256:fixture",
            "checks": [{
                "id": "check-1",
                "kind": "test",
                "description": "frozen test",
                "command": ["true"],
                "expectExit": 0,
                "timeoutSecs": 60,
                "environmentPlanId": "environment-plan",
                "environmentSpecSha256": "b".repeat(64),
            }],
        });
        let action_spec_json = action_spec.to_string();
        let action_spec_sha = super::sha256_hex(action_spec_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO action_specs(action_id,spec_json,spec_sha256)
             VALUES ('action-1',?1,?2)",
        )
        .bind(&action_spec_json)
        .bind(&action_spec_sha)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-1','action-1','AUTHORIZED',?1)",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.seed_agent_role_route_fixture("lead", "fake-lead", "lead-model")
            .await?;
        self.seed_agent_role_route_fixture("planner", "fake-planner", "planner-model")
            .await?;
        self.seed_agent_role_route_fixture("triage", "fake-triage", "triage-model")
            .await?;
        self.seed_agent_role_route_fixture("spec_manager", "fake-spec_manager", "spec-model")
            .await?;
        self.seed_agent_role_route_fixture("implementer", "fake-implementer", "implementer-model")
            .await?;
        self.seed_agent_role_route_fixture("repairer", "fake-repairer", "repairer-model")
            .await?;
        self.seed_agent_role_route_fixture("reviewer", "fake-reviewer", "reviewer-model")
            .await?;
        let signals = crate::agentic::TriageSignals {
            objective: "change one bounded module".into(),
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
            explicit_informational: false,
            explicit_audit: false,
            explicit_repair: false,
        };
        let mut snapshot =
            crate::agent_runtime::routing::RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(crate::agentic::ChangeRoute::FormalSpec);
        self.record_agent_routing_facts("campaign-1", &signals, &snapshot)
            .await?;
        self.freeze_agent_campaign_facts(
            "campaign-1",
            RiskClass::R1,
            Assurance::Standard,
            &["native/src".into()],
            &["native/secret".into()],
            &self.agent_role_pack_fixture_map().await?,
            65_536,
            "owner",
        )
        .await?;
        self.freeze_agent_commands(
            "campaign-1",
            "unit-1",
            &[
                "cargo check -p factory-native".into(),
                "cargo test -p factory-native agent_runtime::implementation".into(),
            ],
            "owner",
        )
        .await?;
        self.seed_agent_supervisor_policy_fixture(&AgentSupervisorPolicy {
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
        .await?;
        Ok(())
    }

    /// Test-support only: create one exact rejected candidate with a
    /// REPAIR_REQUIRED Gate decision. Production candidates are created by the
    /// existing Worker/Core path.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_rejected_candidate_fixture(
        &self,
        campaign_id: &str,
        commit_sha: &str,
    ) -> Result<String, Error> {
        self.seed_agent_candidate_fixture(campaign_id, commit_sha, "REPAIR_REQUIRED")
            .await
    }

    /// Test-support only: create one exact candidate with a given Gate outcome.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_candidate_fixture(
        &self,
        campaign_id: &str,
        commit_sha: &str,
        gate_outcome: &str,
    ) -> Result<String, Error> {
        if campaign_id.trim().is_empty()
            || !is_commit_sha(commit_sha)
            || !matches!(
                gate_outcome,
                "ACCEPTED" | "REPAIR_REQUIRED" | "BLOCKED" | "HUMAN_REQUIRED" | "NOT_TESTED"
            )
        {
            return Err(Error::Invalid("agent candidate fixture"));
        }
        let now = Utc::now().to_rfc3339();
        let run_id = format!("run-{}", Uuid::new_v4());
        let attempt_id = format!("attempt-{}", Uuid::new_v4());
        let candidate_id = format!("candidate-{}", Uuid::new_v4());
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(campaign_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
             VALUES (?1,?2,'COMPLETED',?3,1)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json)
             VALUES (?1,?2,?3,?4,?5,'test-implementer',?6,0,'[]')",
        )
        .bind(&candidate_id)
        .bind(&attempt_id)
        .bind("a".repeat(64))
        .bind(commit_sha)
        .bind("b".repeat(40))
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO gate_decisions(candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,?2,'[]',?3)",
        )
        .bind(&candidate_id)
        .bind(gate_outcome)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(candidate_id)
    }

    /// Test-support only: append a Gate revision for the effective projection.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_gate_revision_fixture(
        &self,
        candidate_id: &str,
        outcome: &str,
    ) -> Result<(), Error> {
        if !matches!(
            outcome,
            "ACCEPTED" | "REPAIR_REQUIRED" | "BLOCKED" | "HUMAN_REQUIRED" | "NOT_TESTED"
        ) {
            return Err(Error::Invalid("agent gate revision fixture"));
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO gate_decision_revisions(candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,?2,'[]',?3)",
        )
        .bind(candidate_id)
        .bind(outcome)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-support only: point the fixture project at a real Git repository so
    /// the writer prompt can obtain a bounded candidate diff.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_project_repository_fixture(
        &self,
        repository: &str,
        base_commit: &str,
        identity: &str,
    ) -> Result<(), Error> {
        if repository.trim().is_empty() || !is_commit_sha(base_commit) || identity.trim().is_empty()
        {
            return Err(Error::Invalid("agent project repository fixture"));
        }
        sqlx::query::query(
            "UPDATE projects SET repository=?1,base_commit=?2,identity=?3 WHERE id='project-1'",
        )
        .bind(repository)
        .bind(base_commit)
        .bind(identity)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Test-support only: insert one rejected candidate with an exact Git tree.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_rejected_candidate_with_tree_fixture(
        &self,
        campaign_id: &str,
        commit_sha: &str,
        tree_sha: &str,
    ) -> Result<String, Error> {
        if campaign_id.trim().is_empty() || !is_commit_sha(commit_sha) || !is_commit_sha(tree_sha) {
            return Err(Error::Invalid("agent candidate tree fixture"));
        }
        let now = Utc::now().to_rfc3339();
        let run_id = format!("run-{}", Uuid::new_v4());
        let attempt_id = format!("attempt-{}", Uuid::new_v4());
        let candidate_id = format!("candidate-{}", Uuid::new_v4());
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(campaign_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
             VALUES (?1,?2,'COMPLETED',?3,1)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json)
             VALUES (?1,?2,?3,?4,?5,'test-implementer',?6,0,'[]')",
        )
        .bind(&candidate_id)
        .bind(&attempt_id)
        .bind("a".repeat(64))
        .bind(commit_sha)
        .bind(tree_sha)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO gate_decisions(candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,'REPAIR_REQUIRED','[]',?2)",
        )
        .bind(&candidate_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(candidate_id)
    }

    /// Test-support only: insert a candidate with an explicit lineage and Gate
    /// outcome. Used to exercise the repair C+1 lifecycle.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_candidate_lineage_fixture(
        &self,
        campaign_id: &str,
        commit_sha: &str,
        lineage: &[String],
        gate_outcome: &str,
    ) -> Result<String, Error> {
        let tree_sha = super::sha256_hex(commit_sha.as_bytes())[..40].to_string();
        self.seed_agent_candidate_lineage_with_tree_fixture(
            campaign_id,
            commit_sha,
            &tree_sha,
            lineage,
            gate_outcome,
        )
        .await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_candidate_lineage_with_tree_fixture(
        &self,
        campaign_id: &str,
        commit_sha: &str,
        tree_sha: &str,
        lineage: &[String],
        gate_outcome: &str,
    ) -> Result<String, Error> {
        if campaign_id.trim().is_empty()
            || !is_commit_sha(commit_sha)
            || !is_commit_sha(tree_sha)
            || lineage.iter().any(|parent| !is_commit_sha(parent))
            || !matches!(
                gate_outcome,
                "ACCEPTED" | "REPAIR_REQUIRED" | "BLOCKED" | "HUMAN_REQUIRED" | "NOT_TESTED"
            )
        {
            return Err(Error::Invalid("agent candidate lineage fixture"));
        }
        let now = Utc::now().to_rfc3339();
        let run_id = format!("run-{}", Uuid::new_v4());
        let attempt_id = format!("attempt-{}", Uuid::new_v4());
        let candidate_id = format!("candidate-{}", Uuid::new_v4());
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(campaign_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at,sandbox_ready)
             VALUES (?1,?2,'COMPLETED',?3,1)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json)
             VALUES (?1,?2,?3,?4,?5,'test-implementer',?6,0,?7)",
        )
        .bind(&candidate_id)
        .bind(&attempt_id)
        .bind("a".repeat(64))
        .bind(commit_sha)
        .bind(tree_sha)
        .bind(&now)
        .bind(
            serde_json::to_string(lineage)
                .map_err(|_| Error::Invalid("candidate lineage fixture"))?,
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO gate_decisions(candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,?2,'[]',?3)",
        )
        .bind(&candidate_id)
        .bind(gate_outcome)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(candidate_id)
    }

    /// Test-support only: make one candidate look like a real rejected repair
    /// context. Inserts the frozen Attempt spec, a failed execution check, a
    /// progress operation, and a frozen WorkGraph with the exact unit paths.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub async fn seed_agent_repair_context_fixture(
        &self,
        campaign_id: &str,
        candidate_id: &str,
        work_unit_id: &str,
        operation_id: &str,
        allowed_path: &str,
        command: &[String],
        commit_bound: bool,
    ) -> Result<(), Error> {
        if campaign_id.trim().is_empty()
            || candidate_id.trim().is_empty()
            || work_unit_id.trim().is_empty()
            || operation_id.trim().is_empty()
            || command.is_empty()
            || !crate::lead::is_safe_relative_path(allowed_path)
        {
            return Err(Error::Invalid("agent repair context fixture"));
        }
        let candidate: Option<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT cd.commit_sha,cd.attempt_id,ac.id,COALESCE(aps.base_commit,p.base_commit)
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             LEFT JOIN attempt_specs aps ON aps.attempt_id=cd.attempt_id
             WHERE cd.id=?1 AND c.id=?2",
        )
        .bind(candidate_id)
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((candidate_sha, attempt_id, action_id, base_commit)) = candidate else {
            return Err(Error::NotFound);
        };
        let command_text = command.join(" ");
        let spec = serde_json::json!({
            "schema_version": 2,
            "project_id": "project-1",
            "repository": "/repo",
            "base_commit": base_commit,
            "objective": "repair fixture",
            "objective_sha256": "a".repeat(64),
            "provider": "fake",
            "model": "model",
            "allowed_paths": ["native/src"],
            "checks": [{
                "id": "check-1",
                "kind": "test",
                "description": "repair fixture check",
                "command": command,
                "expectExit": 0
            }]
        });
        let spec_json = serde_json::to_string(&spec)
            .map_err(|_| Error::Invalid("repair context fixture spec"))?;
        let spec_sha = super::sha256_hex(spec_json.as_bytes());
        let now = Utc::now().to_rfc3339();
        let session_record_id = format!("repair-session-{}", Uuid::new_v4());
        let call_id = format!("repair-call-{}", Uuid::new_v4());
        let receipt_id = format!("repair-check-{}", Uuid::new_v4());
        let candidate_digest = super::sha256_hex(candidate_sha.as_bytes());
        let receipt_commit = if commit_bound {
            candidate_sha.as_str()
        } else {
            ""
        };
        let command_json = serde_json::to_string(command)
            .map_err(|_| Error::Invalid("repair context fixture command"))?;
        let command_sha = super::sha256_hex(command_json.as_bytes());
        let result_sha = super::sha256_hex(format!("{receipt_id}:FAIL").as_bytes());
        let checkpoint_id = format!("repair-checkpoint-{}", Uuid::new_v4());
        let checkpoint_json = "{}".to_string();
        let checkpoint_sha = super::sha256_hex(checkpoint_json.as_bytes());
        let outcome_sha = super::sha256_hex(format!("{checkpoint_id}:outcome").as_bytes());
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT OR REPLACE INTO attempt_specs
             (attempt_id,action_id,base_commit,spec_json,spec_sha256)
             VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(&attempt_id)
        .bind(&action_id)
        .bind(&base_commit)
        .bind(&spec_json)
        .bind(&spec_sha)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO provider_sessions
             (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,
              state,created_at,updated_at)
             VALUES (?1,?2,'test-worker',1,'fake','model','opencode','COMPLETED',?3,?3)",
        )
        .bind(&session_record_id)
        .bind(&attempt_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO provider_tool_events
             (session_record_id,sequence,call_id,tool,decision,detail,created_at)
             VALUES (?1,1,?2,'run_command','RESULT','{}',?3)",
        )
        .bind(&session_record_id)
        .bind(&call_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT INTO execution_check_receipts
             (receipt_id,session_record_id,sequence,campaign_id,attempt_id,work_item_id,
              generation,call_id,check_id,suite,command_json,command_sha256,
              candidate_sha256,candidate_commit_sha,candidate_tree_sha,exit_code,
              expected_exit,outcome,result_sha256,created_at)
             VALUES (?1,?2,1,?3,?4,?5,1,?6,'check-1',?7,?8,?9,?10,?11,?12,1,0,'FAIL',
                     ?13,?14)",
        )
        .bind(&receipt_id)
        .bind(&session_record_id)
        .bind(campaign_id)
        .bind(&attempt_id)
        .bind(work_unit_id)
        .bind(&call_id)
        .bind(format!("check:{command_text}"))
        .bind(&command_json)
        .bind(&command_sha)
        .bind(&candidate_digest)
        .bind(receipt_commit)
        .bind("b".repeat(40))
        .bind(&result_sha)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO progress_checkpoints
             (checkpoint_id,campaign_id,work_item_id,attempt_id,operation_id,evidence_ids_json,
              outcome_sha256,classification,decision,stagnant_checkpoints,unsuccessful_replans,
              checkpoint_json,checkpoint_sha256,created_at)
             VALUES (?1,?2,?3,?4,?5,'[]',?6,'VERIFIED','CONTINUE',0,0,?7,?8,?9)",
        )
        .bind(&checkpoint_id)
        .bind(campaign_id)
        .bind(work_unit_id)
        .bind(&attempt_id)
        .bind(operation_id)
        .bind(&outcome_sha)
        .bind(&checkpoint_json)
        .bind(&checkpoint_sha)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO agent_attempt_work_units
             (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
             VALUES (?1,?2,1,?3,'test-owner',?4)",
        )
        .bind(&attempt_id)
        .bind(campaign_id)
        .bind(work_unit_id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if self.agent_frozen_work_graph(campaign_id, 1).await.is_err() {
            let graph = crate::agentic::validate_work_graph(
                &crate::agentic::WorkGraphModel {
                    units: vec![crate::agentic::PlannedWorkUnit {
                        id: work_unit_id.into(),
                        title: "repair fixture".into(),
                        objective: "repair fixture".into(),
                        depends_on: Vec::new(),
                        paths: vec![allowed_path.into()],
                        acceptance: vec!["the frozen check passes".into()],
                    }],
                    assumptions: Vec::new(),
                    risks: Vec::new(),
                },
                &["native/src".into()],
            )
            .map_err(Error::Validation)?;
            self.freeze_agent_work_graph(campaign_id, 1, &graph, "owner")
                .await?;
        }
        Ok(())
    }

    /// Test-support only: create a dispatched handoff with a deliberately
    /// expired deadline, bypassing admission so the runner expiry check can be
    /// exercised deterministically.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_expired_handoff_fixture(
        &self,
        envelope: &HandoffEnvelope,
    ) -> Result<(), Error> {
        let digest = envelope.canonical_digest();
        let json = serde_json::to_string(envelope)
            .map_err(|_| Error::Invalid("expired handoff fixture encoding"))?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_handoffs
             (handoff_id,schema,campaign_id,operation_id,parent_handoff_id,correlation_id,
              idempotency_key,request_digest,from_role,from_session_id,from_principal_id,
              to_role,to_session_id,task,expected_schema,risk,assurance,lease_id,state,
              envelope_json,revision,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
                     ?18,'DISPATCHED',?19,?20,?21,?22,?22)",
        )
        .bind(&envelope.handoff_id)
        .bind(&envelope.schema)
        .bind(&envelope.campaign_id)
        .bind(&envelope.operation_id)
        .bind(&envelope.parent_handoff_id)
        .bind(&envelope.correlation_id)
        .bind(&envelope.idempotency_key)
        .bind(&digest)
        .bind(&envelope.from_role)
        .bind(&envelope.from_session_id)
        .bind(&envelope.from_principal_id)
        .bind(&envelope.to_role)
        .bind(&envelope.to_session_id)
        .bind(envelope.task.as_str())
        .bind(&envelope.expected_schema)
        .bind(format!("{:?}", envelope.constraints.risk))
        .bind(assurance_code(envelope.constraints.assurance))
        .bind(&envelope.lease_id)
        .bind(&json)
        .bind(i64::from(envelope.revision))
        .bind(&envelope.expires_at)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    /// Test-support only: prove the repair packet identity trigger rejects a
    /// direct mutation.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn mutate_agent_repair_packet_for_test(
        &self,
        packet_id: &str,
        work_unit_id: &str,
    ) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        sqlx::query::query("UPDATE agent_repair_packets SET work_unit_id=?1 WHERE packet_id=?2")
            .bind(work_unit_id)
            .bind(packet_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Test-support only: force the effective provider/model capability to a
    /// FAILED applied probe. The runner must still refuse before any call.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_failed_capability_fixture(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<(), Error> {
        let now = Utc::now().to_rfc3339();
        let probe_id = format!("failed-{}", Uuid::new_v4());
        let evidence_ref = format!("capability-probe:{probe_id}");
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES (?1,?2,?3,'test-auth',?4,'FAILED',0,0,2,20,10,9,1,?4,
                     'structured=FAILED;tools=FAILED','test-owner',1,?5,?5)",
        )
        .bind(&probe_id)
        .bind(provider)
        .bind(model)
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "UPDATE agent_model_capabilities
             SET verified_supports_structured_output=0,
                 verified_supports_tool_calls=0,
                 verified_at=?1,
                 verification_source='CORE_CAPABILITY_PROBE',
                 evidence_ref=?2,
                 verification_applied_at=?1,
                 updated_at=?1
             WHERE provider=?3 AND model=?4",
        )
        .bind(&now)
        .bind(&evidence_ref)
        .bind(provider)
        .bind(model)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persist Core-owned routing facts used by verdict validation. The
    /// handoff envelope never supplies these values.
    pub async fn record_agent_routing_facts(
        &self,
        campaign_id: &str,
        triage_signals: &crate::agentic::TriageSignals,
        routing_snapshot: &crate::agent_runtime::routing::RoutingSnapshot,
    ) -> Result<(), Error> {
        let signals_json = serde_json::to_string(triage_signals)
            .map_err(|_| Error::Invalid("triage signals encoding"))?;
        let snapshot_json = serde_json::to_string(routing_snapshot)
            .map_err(|_| Error::Invalid("routing snapshot encoding"))?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_routing_facts
             (campaign_id,triage_signals_json,routing_snapshot_json,updated_at)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(campaign_id) DO UPDATE SET
               triage_signals_json=excluded.triage_signals_json,
               routing_snapshot_json=excluded.routing_snapshot_json,
               updated_at=excluded.updated_at",
        )
        .bind(campaign_id)
        .bind(&signals_json)
        .bind(&snapshot_json)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn agent_routing_facts(
        &self,
        campaign_id: &str,
    ) -> Result<
        (
            crate::agentic::TriageSignals,
            crate::agent_runtime::routing::RoutingSnapshot,
        ),
        Error,
    > {
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT triage_signals_json,routing_snapshot_json
             FROM agent_routing_facts WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((signals, snapshot)) = row else {
            return Err(Error::NotFound);
        };
        Ok((
            serde_json::from_str(&signals)
                .map_err(|_| Error::Invalid("triage signals encoding"))?,
            serde_json::from_str(&snapshot)
                .map_err(|_| Error::Invalid("routing snapshot encoding"))?,
        ))
    }

    pub async fn record_agent_supervision_event(
        &self,
        handoff_id: &str,
        campaign_id: &str,
        operation_id: &str,
        supervisor_session_id: &str,
        trigger: &str,
    ) -> Result<(), Error> {
        self.record_agent_supervision_event_full(
            handoff_id,
            campaign_id,
            operation_id,
            supervisor_session_id,
            trigger,
            &serde_json::json!({"trigger": trigger}),
        )
        .await
    }

    pub async fn record_agent_supervision_event_full(
        &self,
        handoff_id: &str,
        campaign_id: &str,
        operation_id: &str,
        supervisor_session_id: &str,
        trigger: &str,
        event: &serde_json::Value,
    ) -> Result<(), Error> {
        if trigger.trim().is_empty() {
            return Err(Error::Invalid("supervision trigger"));
        }
        let event_json =
            serde_json::to_string(event).map_err(|_| Error::Invalid("supervision event"))?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_supervision_events
             (handoff_id,campaign_id,operation_id,supervisor_session_id,trigger,event_json,
              created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(handoff_id)
        .bind(campaign_id)
        .bind(operation_id)
        .bind(supervisor_session_id)
        .bind(trigger)
        .bind(&event_json)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn agent_supervision_event(
        &self,
        handoff_id: &str,
    ) -> Result<(String, String, String, String), Error> {
        let row: Option<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT campaign_id,operation_id,supervisor_session_id,trigger
             FROM agent_supervision_events WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(Error::NotFound)
    }

    pub async fn agent_supervision_event_json(
        &self,
        handoff_id: &str,
    ) -> Result<serde_json::Value, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT event_json FROM agent_supervision_events WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((event_json,)) = row else {
            return Err(Error::NotFound);
        };
        serde_json::from_str(&event_json).map_err(|_| Error::Invalid("supervision event"))
    }

    /// Freeze one exact WorkGraph revision for a Campaign. Spec Manager and
    /// later verdict validation read this row, never the latest graph.
    pub async fn freeze_agent_work_graph(
        &self,
        campaign_id: &str,
        revision: u32,
        graph: &crate::agentic::ValidatedWorkGraph,
        actor: &str,
    ) -> Result<(), Error> {
        if revision == 0 || actor.trim().is_empty() {
            return Err(Error::Invalid("agent frozen WorkGraph"));
        }
        let graph_json =
            serde_json::to_string(graph).map_err(|_| Error::Invalid("WorkGraph encoding"))?;
        let graph_sha256 = super::sha256_hex(graph_json.as_bytes());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_frozen_work_graphs
             (campaign_id,revision,graph_json,graph_sha256,created_by,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(campaign_id)
        .bind(i64::from(revision))
        .bind(&graph_json)
        .bind(&graph_sha256)
        .bind(actor)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn agent_frozen_work_graph(
        &self,
        campaign_id: &str,
        revision: u32,
    ) -> Result<crate::agentic::ValidatedWorkGraph, Error> {
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT graph_json,graph_sha256 FROM agent_frozen_work_graphs
             WHERE campaign_id=?1 AND revision=?2",
        )
        .bind(campaign_id)
        .bind(i64::from(revision))
        .fetch_optional(&self.pool)
        .await?;
        let Some((graph_json, graph_sha256)) = row else {
            return Err(Error::NotFound);
        };
        if super::sha256_hex(graph_json.as_bytes()) != graph_sha256 {
            return Err(Error::Conflict("frozen WorkGraph digest mismatch"));
        }
        serde_json::from_str(&graph_json).map_err(|_| Error::Invalid("frozen WorkGraph encoding"))
    }

    pub async fn agent_latest_work_graph_revision(
        &self,
        campaign_id: &str,
    ) -> Result<Option<u32>, Error> {
        let revision: Option<i64> = sqlx::query_scalar::query_scalar(
            "SELECT MAX(revision) FROM agent_frozen_work_graphs WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_one(&self.pool)
        .await?;
        revision
            .map(|value| {
                u32::try_from(value).map_err(|_| Error::Invalid("frozen WorkGraph revision"))
            })
            .transpose()
    }

    /// Read the Core-frozen path scope for one Campaign. The runner uses this
    /// to materialize frozen forbidden paths when a read-only handoff carries an
    /// empty allow-set.
    pub async fn agent_campaign_path_scope(
        &self,
        campaign_id: &str,
    ) -> Result<(Vec<String>, Vec<String>), Error> {
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT allowed_paths_json,forbidden_paths_json
             FROM agent_campaign_facts WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((allowed_json, forbidden_json)) = row else {
            return Err(Error::NotFound);
        };
        let allowed = serde_json::from_str(&allowed_json)
            .map_err(|_| Error::Invalid("agent campaign allowed paths"))?;
        let forbidden = serde_json::from_str(&forbidden_json)
            .map_err(|_| Error::Invalid("agent campaign forbidden paths"))?;
        Ok((allowed, forbidden))
    }

    /// Freeze the Core-owned facts a handoff may echo. The caller cannot
    /// supply risk/assurance/paths at admission time.
    #[allow(clippy::too_many_arguments)]
    pub async fn freeze_agent_campaign_facts(
        &self,
        campaign_id: &str,
        risk: RiskClass,
        assurance: Assurance,
        allowed_paths: &[String],
        forbidden_paths: &[String],
        tool_pack_revisions: &std::collections::BTreeMap<String, String>,
        max_output_bytes: u32,
        actor: &str,
    ) -> Result<(), Error> {
        if campaign_id.trim().is_empty()
            || tool_pack_revisions.is_empty()
            || max_output_bytes == 0
            || actor.trim().is_empty()
        {
            return Err(Error::Invalid("agent campaign facts"));
        }
        let views = self.agent_role_views().await?;
        if tool_pack_revisions.len() != views.len() {
            return Err(Error::Invalid(
                "agent tool-pack map must cover every model-backed role",
            ));
        }
        for view in &views {
            let expected = crate::agent_roles::tool_pack_revision(
                &view.role,
                view.effective_route.tool_pack,
                view.revision,
            );
            if tool_pack_revisions.get(&view.role) != Some(&expected) {
                return Err(Error::Validation(format!(
                    "agent tool-pack revision for {} does not match its executable route",
                    view.role
                )));
            }
        }
        for path in allowed_paths {
            if !crate::lead::is_safe_scope_path(path) {
                return Err(Error::Invalid("agent campaign path"));
            }
        }
        for path in forbidden_paths {
            if !crate::lead::is_safe_relative_path(path) {
                return Err(Error::Invalid("agent campaign path"));
            }
        }
        let project: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT ac.project_id, COALESCE(pc.allowed_paths_json,'[]')
             FROM campaigns c JOIN actions ac ON ac.id=c.action_id
             LEFT JOIN project_configs pc ON pc.project_id=ac.project_id AND pc.active=1
             WHERE c.id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((_project_id, configured_paths)) = project else {
            return Err(Error::NotFound);
        };
        let configured: Vec<String> = serde_json::from_str(&configured_paths).unwrap_or_default();
        if !configured.is_empty() && allowed_paths.is_empty() {
            return Err(Error::Forbidden(
                "agent campaign facts must declare the project read scope".into(),
            ));
        }
        if !configured.is_empty() {
            for path in allowed_paths {
                if !configured
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
                {
                    return Err(Error::Forbidden(
                        "agent campaign fact path is outside the project scope".into(),
                    ));
                }
            }
        }
        let allowed_json = serde_json::to_string(allowed_paths)
            .map_err(|_| Error::Invalid("agent campaign paths"))?;
        let forbidden_json = serde_json::to_string(forbidden_paths)
            .map_err(|_| Error::Invalid("agent campaign paths"))?;
        let revisions_json = serde_json::to_string(tool_pack_revisions)
            .map_err(|_| Error::Invalid("agent tool-pack revisions"))?;
        let legacy_pack = tool_pack_revisions
            .values()
            .next()
            .cloned()
            .unwrap_or_default();
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_campaign_facts
             (campaign_id,risk,assurance,allowed_paths_json,forbidden_paths_json,
              tool_pack_revision,max_output_bytes,created_by,created_at,
              tool_pack_revisions_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(campaign_id)
        .bind(format!("{risk:?}"))
        .bind(
            serde_json::to_value(assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        )
        .bind(&allowed_json)
        .bind(&forbidden_json)
        .bind(&legacy_pack)
        .bind(i64::from(max_output_bytes))
        .bind(actor)
        .bind(&now)
        .bind(&revisions_json)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    async fn load_agent_handoff_facts(
        &self,
        envelope: &HandoffEnvelope,
    ) -> Result<HandoffFacts, Error> {
        let campaign: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT c.status,ac.risk FROM campaigns c JOIN actions ac ON ac.id=c.action_id
             WHERE c.id=?1",
        )
        .bind(&envelope.campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((status, action_risk)) = campaign else {
            return Err(Error::NotFound);
        };
        let frozen: Option<(String, String, String, String, String, String, i64)> =
            sqlx::query_as::query_as(
                "SELECT risk,assurance,allowed_paths_json,forbidden_paths_json,
                        tool_pack_revision,tool_pack_revisions_json,max_output_bytes
                 FROM agent_campaign_facts WHERE campaign_id=?1",
            )
            .bind(&envelope.campaign_id)
            .fetch_optional(&self.pool)
            .await?;
        let Some((risk, assurance, allowed, forbidden, _legacy_pack, revisions_json, max_output)) =
            frozen
        else {
            return Err(Error::Forbidden(
                "agent campaign facts are not frozen; a handoff cannot invent them".into(),
            ));
        };
        let risk = match risk.as_str() {
            "R0" => RiskClass::R0,
            "R1" => RiskClass::R1,
            "R2" => RiskClass::R2,
            "R3" => RiskClass::R3,
            _ => return Err(Error::Invalid("agent campaign risk")),
        };
        if format!("{risk:?}") != action_risk {
            return Err(Error::Forbidden(
                "agent campaign facts risk differs from the frozen Action".into(),
            ));
        }
        let assurance = match assurance.as_str() {
            "NONE" => Assurance::None,
            "STANDARD" => Assurance::Standard,
            "ELEVATED" => Assurance::Elevated,
            "CRITICAL" => Assurance::Critical,
            _ => return Err(Error::Invalid("agent campaign assurance")),
        };
        let allowed_paths: Vec<String> =
            serde_json::from_str(&allowed).map_err(|_| Error::Invalid("agent campaign paths"))?;
        let forbidden_paths: Vec<String> =
            serde_json::from_str(&forbidden).map_err(|_| Error::Invalid("agent campaign paths"))?;
        let tool_pack_revisions: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&revisions_json)
                .map_err(|_| Error::Invalid("agent tool-pack revisions"))?;
        let expected_tool_pack_revision = tool_pack_revisions
            .get(&envelope.to_role)
            .cloned()
            .ok_or_else(|| {
                Error::Forbidden("agent handoff target role has no frozen tool pack".into())
            })?;
        let from_session = self.agent_session(&envelope.from_session_id).await.ok();
        if let Some(session) = &from_session {
            let principal = self
                .agent_principal(&session.role, &session.identity_id)
                .await?;
            if principal.principal_id != session.principal_id {
                return Err(Error::Forbidden(
                    "handoff source session principal is not the provisioned principal".into(),
                ));
            }
        }
        let operation_belongs_to_campaign = from_session
            .as_ref()
            .is_some_and(|session| session.operation_id == envelope.operation_id);
        let to_session = match &envelope.to_session_id {
            Some(session_id) => self.agent_session(session_id).await.ok(),
            None => None,
        };
        if let Some(session) = &to_session {
            let principal = self
                .agent_principal(&session.role, &session.identity_id)
                .await?;
            if principal.principal_id != session.principal_id {
                return Err(Error::Forbidden(
                    "handoff target session principal is not the provisioned principal".into(),
                ));
            }
        }
        let lease = match &envelope.lease_id {
            Some(lease_id) => self.agent_lease(lease_id).await.ok(),
            None => None,
        };
        let target_view = self.agent_role_view(&envelope.to_role).await?;
        if !target_view.executable || !target_view.blockers.is_empty() {
            return Err(Error::Forbidden(format!(
                "agent handoff target role route is blocked: {}",
                target_view
                    .blockers
                    .first()
                    .map(|blocker| blocker.message.as_str())
                    .unwrap_or("not executable")
            )));
        }
        let scheduler_policy = self.agent_scheduler_policy().await?;
        let max_output_tokens = i64::from(target_view.effective_route.max_output_tokens);
        let mut parent_chain = Vec::new();
        let mut parent = envelope.parent_handoff_id.clone();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(parent_id) = parent {
            if !seen.insert(parent_id.clone()) {
                break;
            }
            let row: Option<(String, String)> = sqlx::query_as::query_as(
                "SELECT parent_handoff_id,campaign_id FROM agent_handoffs WHERE handoff_id=?1",
            )
            .bind(&parent_id)
            .fetch_optional(&self.pool)
            .await?;
            let Some((next, campaign_id)) = row else {
                return Err(Error::Forbidden("handoff parent does not exist".into()));
            };
            if campaign_id != envelope.campaign_id {
                return Err(Error::Forbidden(
                    "handoff parent belongs to another campaign".into(),
                ));
            }
            parent_chain.push(parent_id);
            parent = Some(next);
        }
        let max_output_bytes = u32::try_from(
            (max_output_tokens.max(0) as u64)
                .saturating_mul(4)
                .min(u64::from(u32::MAX)),
        )
        .unwrap_or(u32::MAX)
        .min(u32::try_from(max_output).unwrap_or(u32::MAX))
        .min(scheduler_policy.max_handoff_bytes);
        Ok(HandoffFacts {
            campaign_terminal: matches!(status.as_str(), "COMPLETED" | "FAILED" | "CANCELLED"),
            operation_belongs_to_campaign,
            frozen_risk: risk,
            frozen_assurance: assurance,
            parent_chain,
            max_depth: scheduler_policy.max_handoff_depth,
            max_handoff_bytes: usize::try_from(scheduler_policy.max_handoff_bytes)
                .unwrap_or(usize::MAX),
            expected_tool_pack_revision,
            max_output_bytes,
            forbidden_paths,
            from_session: from_session.map(|session| session.binding()),
            to_session: to_session.map(|session| session.binding()),
            lease: lease.map(|lease| lease.binding()),
            allowed_paths,
        })
    }

    pub async fn agent_handoff_lookup(
        &self,
        campaign_id: &str,
        from_role: &str,
        to_role: &str,
        task: HandoffTask,
        idempotency_key: &str,
    ) -> Result<Option<HandoffReceipt>, Error> {
        let row = sqlx::query::query(
            "SELECT h.handoff_id,h.campaign_id,h.operation_id,h.from_role,h.to_role,h.task,
                    h.idempotency_key,h.request_digest,h.state,h.created_at
             FROM agent_handoffs h
             WHERE h.campaign_id=?1 AND h.from_role=?2 AND h.to_role=?3 AND h.task=?4
               AND h.idempotency_key=?5",
        )
        .bind(campaign_id)
        .bind(from_role)
        .bind(to_role)
        .bind(task.as_str())
        .bind(idempotency_key)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| receipt_from_row(&row)).transpose()
    }

    /// Admit one handoff atomically. The five-field lookup and the insert share
    /// the writer lock, so two concurrent requests cannot both create a key.
    /// A replay returns the prior receipt and performs no state change.
    pub async fn admit_agent_handoff(
        &self,
        envelope: &HandoffEnvelope,
        now: chrono::DateTime<Utc>,
        core_actor: &str,
    ) -> Result<HandoffAdmission, Error> {
        let _write = self.write_lock.lock().await;
        let existing = self
            .agent_handoff_lookup(
                &envelope.campaign_id,
                &envelope.from_role,
                &envelope.to_role,
                envelope.task,
                &envelope.idempotency_key,
            )
            .await?;
        let facts = self.load_agent_handoff_facts(envelope).await?;
        let admission =
            admit_handoff(envelope, existing.as_ref(), &facts, now).map_err(map_handoff)?;
        if admission.replayed {
            return Ok(admission);
        }
        let policy = self.agent_scheduler_policy().await?;
        let open: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM agent_handoffs
             WHERE campaign_id=?1 AND state NOT IN
               ('COMPLETED','FAILED','REJECTED','CANCELLED','EXPIRED')",
        )
        .bind(&envelope.campaign_id)
        .fetch_one(&self.pool)
        .await?;
        if u32::try_from(open).unwrap_or(u32::MAX) >= policy.max_open_handoffs {
            return Err(Error::RateLimited(
                "AGENT_HANDOFF_BACKPRESSURE: max_open_handoffs reached".into(),
            ));
        }
        let envelope_json = serde_json::to_string(envelope)
            .map_err(|_| Error::Invalid("handoff envelope encoding"))?;
        let timestamp = now.to_rfc3339();
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO agent_handoffs
             (handoff_id,schema,campaign_id,operation_id,parent_handoff_id,correlation_id,
              idempotency_key,request_digest,from_role,from_session_id,from_principal_id,
              to_role,to_session_id,task,expected_schema,risk,assurance,lease_id,
              lease_generation,state,envelope_json,revision,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,
                     'VALIDATED',?20,?21,?22,?23,?23)",
        )
        .bind(&envelope.handoff_id)
        .bind(&envelope.schema)
        .bind(&envelope.campaign_id)
        .bind(&envelope.operation_id)
        .bind(&envelope.parent_handoff_id)
        .bind(&envelope.correlation_id)
        .bind(&envelope.idempotency_key)
        .bind(&admission.receipt.request_digest)
        .bind(&envelope.from_role)
        .bind(&envelope.from_session_id)
        .bind(&envelope.from_principal_id)
        .bind(&envelope.to_role)
        .bind(&envelope.to_session_id)
        .bind(envelope.task.as_str())
        .bind(&envelope.expected_schema)
        .bind(format!("{:?}", envelope.constraints.risk))
        .bind(
            serde_json::to_value(envelope.constraints.assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        )
        .bind(&envelope.lease_id)
        .bind(
            envelope
                .lease_generation
                .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
        )
        .bind(&envelope_json)
        .bind(i64::from(envelope.revision))
        .bind(&envelope.expires_at)
        .bind(&timestamp)
        .execute(&mut *tx)
        .await
        .map_err(map_sql)?;
        let mut created = admission.receipt.clone();
        created.state = HandoffState::Created;
        created.detail = "handoff created".into();
        insert_receipt_tx(&mut tx, &created, 1, core_actor).await?;
        insert_receipt_tx(&mut tx, &admission.receipt, 2, core_actor).await?;
        tx.commit().await?;
        Ok(admission)
    }

    pub async fn agent_handoff(&self, handoff_id: &str) -> Result<AgentHandoffRecord, Error> {
        let row = sqlx::query::query(
            "SELECT envelope_json,state,created_at,updated_at FROM agent_handoffs
             WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let envelope_json: String = row.try_get("envelope_json")?;
        let envelope = serde_json::from_str(&envelope_json)
            .map_err(|_| Error::Invalid("stored handoff envelope encoding"))?;
        let state: String = row.try_get("state")?;
        Ok(AgentHandoffRecord {
            envelope,
            state: HandoffState::parse(&state).ok_or(Error::Invalid("stored handoff state"))?,
            core_actor: "core".into(),
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }

    pub async fn transition_agent_handoff(
        &self,
        handoff_id: &str,
        next: HandoffState,
        actor: &str,
        detail: &str,
    ) -> Result<HandoffReceipt, Error> {
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,expected_schema,
                    idempotency_key,request_digest,state,created_at
             FROM agent_handoffs WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let current = receipt_from_row(&row)?;
        let expected_schema: String = row.try_get("expected_schema")?;
        let now = Utc::now();
        let receipt =
            transition_receipt(&current, next, actor, detail, now).map_err(map_handoff)?;
        if next == HandoffState::Completed {
            let verdict: Option<(String, String, String, String)> = sqlx::query_as::query_as(
                "SELECT v.role,v.session_id,v.schema,v.validation
                 FROM role_verdicts v
                 JOIN agent_sessions s ON s.session_id=v.session_id
                 WHERE v.handoff_id=?1 AND v.validation='VALID'
                   AND v.role=?2 AND v.schema=?3
                   AND s.role=?2 AND s.campaign_id=?4 AND s.operation_id=?5
                 LIMIT 1",
            )
            .bind(handoff_id)
            .bind(&current.to_role)
            .bind(&expected_schema)
            .bind(&current.campaign_id)
            .bind(&current.operation_id)
            .fetch_optional(&mut *tx)
            .await?;
            if verdict.is_none() {
                return Err(Error::Forbidden(
                    "HANDOFF_VERDICT_REQUIRED: completion requires a matching VALID role verdict"
                        .into(),
                ));
            }
        }
        let now_text = now.to_rfc3339();
        sqlx::query::query("UPDATE agent_handoffs SET state=?1,updated_at=?2 WHERE handoff_id=?3")
            .bind(next.as_str())
            .bind(&now_text)
            .bind(handoff_id)
            .execute(&mut *tx)
            .await?;
        let sequence: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COALESCE(MAX(sequence),0)+1 FROM handoff_receipts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_one(&mut *tx)
        .await?;
        insert_receipt_tx(&mut tx, &receipt, sequence, actor).await?;
        tx.commit().await?;
        Ok(receipt)
    }

    /// Complete one tool-replan handoff and resolve its request in the same
    /// transaction. The verdict must already have been recorded. This closes
    /// the window where a COMPLETED handoff and a REPLAN_REQUIRED request could
    /// make a second resolution dispatch (and pay for) another Planner call.
    pub async fn complete_agent_tool_replan(
        &self,
        handoff_id: &str,
        actor: &str,
        detail: &str,
    ) -> Result<
        (
            HandoffReceipt,
            Option<crate::agent_tools::AgentToolRequestRecord>,
        ),
        Error,
    > {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("tool replan completion actor"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,
                    expected_schema,idempotency_key,request_digest,state,created_at
             FROM agent_handoffs WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(Error::NotFound)?;
        let current = receipt_from_row(&row)?;
        let now = Utc::now();
        let receipt = if current.state == HandoffState::Completed {
            current.clone()
        } else {
            if !matches!(
                current.state,
                HandoffState::Accepted | HandoffState::Running
            ) {
                return Err(Error::Conflict(
                    "tool replan completion requires an accepted/running handoff",
                ));
            }
            let verdict: Option<(String, String, String, String)> = sqlx::query_as::query_as(
                "SELECT v.role,v.session_id,v.schema,v.validation
                 FROM role_verdicts v
                 JOIN agent_sessions s ON s.session_id=v.session_id
                 WHERE v.handoff_id=?1 AND v.validation='VALID'
                   AND v.role=?2 AND v.schema=?3
                   AND s.role=?2 AND s.campaign_id=?4 AND s.operation_id=?5
                 LIMIT 1",
            )
            .bind(handoff_id)
            .bind(&current.to_role)
            .bind(row.try_get::<String, _>("expected_schema")?)
            .bind(&current.campaign_id)
            .bind(&current.operation_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if verdict.is_none() {
                return Err(Error::Forbidden(
                    "HANDOFF_VERDICT_REQUIRED: completion requires a matching VALID role verdict"
                        .into(),
                ));
            }
            let receipt = transition_receipt(&current, HandoffState::Completed, actor, detail, now)
                .map_err(map_handoff)?;
            let at = now.to_rfc3339();
            sqlx::query::query(
                "UPDATE agent_handoffs SET state='COMPLETED',updated_at=?1 WHERE handoff_id=?2",
            )
            .bind(&at)
            .bind(handoff_id)
            .execute(&mut *transaction)
            .await?;
            let sequence: i64 = sqlx::query_scalar::query_scalar(
                "SELECT COALESCE(MAX(sequence),0)+1 FROM handoff_receipts WHERE handoff_id=?1",
            )
            .bind(handoff_id)
            .fetch_one(&mut *transaction)
            .await?;
            insert_receipt_tx(&mut transaction, &receipt, sequence, actor).await?;
            receipt
        };
        sqlx::query::query(
            "UPDATE agent_tool_requests
             SET state='RESOLVED',reason_code='REPLAN_COMPLETED',updated_at=?1
             WHERE replan_handoff_id=?2 AND state='REPLAN_REQUIRED'",
        )
        .bind(now.to_rfc3339())
        .bind(handoff_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        let request = self.agent_tool_request_for_handoff(handoff_id).await?;
        Ok((receipt, request))
    }

    /// Record a decoded/domain-validated role output. A handoff has at most one
    /// verdict. The writer lock and one `BEGIN IMMEDIATE` transaction cover
    /// reading the handoff/session, validating the output and inserting the
    /// verdict, so a concurrent cancel/complete or duplicate call cannot record
    /// a verdict on a terminal handoff or insert a second row. A duplicate
    /// always conflicts and is never a rewrite.
    // Each argument is one bound identity of the verdict; a struct would only
    // move the same required fields one call away.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_role_verdict(
        &self,
        handoff_id: &str,
        role: &str,
        session_id: &str,
        schema: &str,
        output_json: &str,
        validation: &str,
        detail: &str,
    ) -> Result<RoleVerdict, Error> {
        if !matches!(validation, "VALID" | "REJECTED") {
            return Err(Error::Invalid("role verdict validation"));
        }
        let output_sha256 = super::sha256_hex(output_json.as_bytes());
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let handoff_row = sqlx::query::query(
            "SELECT envelope_json,state,created_at,updated_at FROM agent_handoffs
             WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(Error::NotFound)?;
        let envelope_json: String = handoff_row.try_get("envelope_json")?;
        let envelope: HandoffEnvelope = serde_json::from_str(&envelope_json)
            .map_err(|_| Error::Invalid("stored handoff envelope encoding"))?;
        let state_text: String = handoff_row.try_get("state")?;
        let state =
            HandoffState::parse(&state_text).ok_or(Error::Invalid("stored handoff state"))?;
        let handoff = AgentHandoffRecord {
            envelope,
            state,
            core_actor: "core".into(),
            created_at: handoff_row.try_get("created_at")?,
            updated_at: handoff_row.try_get("updated_at")?,
        };
        let existing_row = sqlx::query::query(
            "SELECT verdict_id,handoff_id,role,session_id,schema,output_sha256,validation,
                    detail,role_definition_revision,route_revision,prompt_bundle_revision,
                    prompt_bundle_sha256,skill_revisions_json,skill_hashes_json,schema_id,
                    schema_sha256,reviewer_mode,reviewer_specialization,created_at
             FROM role_verdicts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if existing_row.is_some() {
            return Err(Error::Conflict(
                "role verdict already recorded for this handoff",
            ));
        }
        if handoff.state.is_terminal()
            || !matches!(
                handoff.state,
                HandoffState::Dispatched | HandoffState::Accepted | HandoffState::Running
            )
        {
            return Err(Error::Conflict(
                "role verdict requires a dispatched or running handoff",
            ));
        }
        if role != handoff.envelope.to_role
            || schema != handoff.envelope.expected_schema
            || handoff
                .envelope
                .to_session_id
                .as_deref()
                .is_some_and(|assigned| assigned != session_id)
        {
            return Err(Error::Forbidden(
                "role verdict does not match the frozen handoff".into(),
            ));
        }
        let session_row = sqlx::query::query(
            "SELECT session_id,campaign_id,operation_id,role,identity_id,principal_id,
                    role_definition_revision,route_revision,tool_pack,state,provider,model,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization,
                    created_at,updated_at
             FROM agent_sessions WHERE session_id=?1",
        )
        .bind(session_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(Error::NotFound)?;
        let session = session_from_row(&session_row)?;
        let principal_id: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT principal_id FROM agent_principals WHERE role=?1 AND identity_id=?2",
        )
        .bind(&session.role)
        .bind(&session.identity_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let principal_id = principal_id
            .map(|(principal_id,)| principal_id)
            .ok_or(Error::NotFound)?;
        if session.state != "ACTIVE"
            || session.role != role
            || session.campaign_id != handoff.envelope.campaign_id
            || session.operation_id != handoff.envelope.operation_id
            || principal_id != session.principal_id
        {
            return Err(Error::Forbidden(
                "role verdict session does not match the handoff".into(),
            ));
        }
        if output_json.trim().is_empty() {
            return Err(Error::Invalid("role verdict output"));
        }
        let value: serde_json::Value = serde_json::from_str(output_json)
            .map_err(|_| Error::Invalid("role verdict output encoding"))?;
        if !value.is_object() {
            return Err(Error::Invalid("role verdict output schema"));
        }
        if output_json.len() > handoff.envelope.constraints.max_output_bytes as usize {
            return Err(Error::Forbidden(
                "HANDOFF_BYTES_EXCEEDED: role output exceeds max_output_bytes".into(),
            ));
        }
        if validation == "VALID" {
            if schema == crate::agent_runtime::implementation::CHANGE_SET_SCHEMA {
                crate::agent_runtime::implementation::validate_change_set_for_handoff(
                    self,
                    &handoff,
                    session_id,
                    output_json,
                )
                .await
                .map_err(|detail| Error::Forbidden(format!("HANDOFF_OUTPUT_INVALID: {detail}")))?;
            } else {
                if schema == crate::agent_runtime::review_fleet::REVIEW_RECEIPT_SCHEMA {
                    crate::agent_runtime::review_fleet::validate_receipt_for_handoff(
                        self,
                        &handoff,
                        &session,
                        output_json,
                    )
                    .await
                    .map_err(|error| {
                        Error::Forbidden(format!("HANDOFF_OUTPUT_INVALID: {error}"))
                    })?;
                } else if schema
                    == crate::agent_runtime::review_fleet::REVIEW_COMBINED_RECEIPT_SCHEMA
                {
                    crate::agent_runtime::review_fleet::validate_combined_receipt_for_handoff(
                        self,
                        &handoff,
                        &session,
                        output_json,
                    )
                    .await
                    .map_err(|error| {
                        Error::Forbidden(format!("HANDOFF_OUTPUT_INVALID: {error}"))
                    })?;
                }
                let graph_units = if schema == "factory.spec_draft.v1" {
                    let revision = handoff
                        .envelope
                        .constraints
                        .work_graph_revision
                        .ok_or_else(|| {
                            Error::Forbidden(
                                "HANDOFF_OUTPUT_INVALID: work_graph_revision is required".into(),
                            )
                        })?;
                    let graph = self
                        .agent_frozen_work_graph(&handoff.envelope.campaign_id, revision)
                        .await
                        .map_err(|_| {
                            Error::Forbidden(
                                "HANDOFF_OUTPUT_INVALID: frozen WorkGraph is missing".into(),
                            )
                        })?;
                    Some(
                        graph
                            .units
                            .into_iter()
                            .map(|unit| unit.id)
                            .collect::<std::collections::BTreeSet<_>>(),
                    )
                } else {
                    None
                };
                let (supervisor_event, supervisor_policy) = if schema
                    == "factory.supervision_finding.v1"
                {
                    let (event_campaign, event_operation, event_session, event_trigger) = self
                        .agent_supervision_event(handoff_id)
                        .await
                        .map_err(|_| {
                            Error::Forbidden(
                                "HANDOFF_OUTPUT_INVALID: durable supervisor event is missing"
                                    .into(),
                            )
                        })?;
                    if event_campaign != handoff.envelope.campaign_id
                        || event_operation != handoff.envelope.operation_id
                        || event_session != session_id
                    {
                        return Err(Error::Forbidden(
                            "HANDOFF_OUTPUT_INVALID: supervisor event identity mismatch".into(),
                        ));
                    }
                    let trigger =
                        crate::agent_runtime::supervisor::SupervisionTrigger::parse(&event_trigger)
                            .ok_or_else(|| {
                                Error::Forbidden(
                                    "HANDOFF_OUTPUT_INVALID: supervisor event trigger is unknown"
                                        .into(),
                                )
                            })?;
                    let mut event = crate::agent_runtime::supervisor::SupervisorEvent::new(trigger);
                    event.campaign_id = event_campaign;
                    event.operation_id = event_operation;
                    event.supervisor_session_id = event_session;
                    event.dedupe_key = handoff.envelope.idempotency_key.clone();
                    let view = self.agent_supervisor_policy_view().await?;
                    (Some(event), Some(view.effective_policy))
                } else {
                    (None, None)
                };
                let supervisor_context = supervisor_event.as_ref().zip(supervisor_policy.as_ref());
                let campaign_forbidden: Option<(String,)> = sqlx::query_as::query_as(
                    "SELECT forbidden_paths_json FROM agent_campaign_facts WHERE campaign_id=?1",
                )
                .bind(&handoff.envelope.campaign_id)
                .fetch_optional(&self.pool)
                .await?;
                let campaign_forbidden: Vec<String> = campaign_forbidden
                    .map(|(value,)| serde_json::from_str(&value))
                    .transpose()
                    .map_err(|_| Error::Invalid("agent campaign paths"))?
                    .unwrap_or_default();
                let mut forbidden = handoff.envelope.constraints.forbidden_paths.clone();
                forbidden.extend(campaign_forbidden);
                let routing_facts = self
                    .agent_routing_facts(&handoff.envelope.campaign_id)
                    .await
                    .ok();
                crate::agent_runtime::validate_output_for_schema(
                    schema,
                    output_json,
                    &handoff.envelope.constraints.allowed_paths,
                    &forbidden,
                    handoff.envelope.constraints.spec_revision.unwrap_or(1),
                    graph_units.as_ref(),
                    routing_facts.as_ref().map(|(_, snapshot)| snapshot),
                    routing_facts.as_ref().map(|(signals, _)| signals),
                    supervisor_context,
                )
                .map_err(|detail| Error::Forbidden(format!("HANDOFF_OUTPUT_INVALID: {detail}")))?;
            }
        }
        let verdict_id = format!("verdict-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let contract_metadata = crate::model_output::output_contract_metadata_by_schema_id(schema);
        let schema_id = if session.schema_id.is_empty() {
            schema.to_owned()
        } else {
            session.schema_id.clone()
        };
        let schema_sha256 = if session.schema_sha256.is_empty() {
            contract_metadata
                .map(|metadata| metadata.schema_sha256)
                .unwrap_or_default()
        } else {
            session.schema_sha256.clone()
        };
        let prompt_bundle_revision = session.prompt_bundle_revision.clone();
        let prompt_bundle_sha256 = session.prompt_bundle_sha256.clone();
        let skill_revisions_json = serde_json::to_string(&session.skill_revisions)
            .map_err(|_| Error::Invalid("agent verdict skill revisions"))?;
        let skill_hashes_json = serde_json::to_string(&session.skill_hashes)
            .map_err(|_| Error::Invalid("agent verdict skill hashes"))?;
        let detail = detail.chars().take(1_024).collect::<String>();
        sqlx::query::query(
            "INSERT INTO role_verdicts
             (verdict_id,handoff_id,role,session_id,schema,output_json,output_sha256,
              validation,detail,created_at,role_definition_revision,route_revision,
              prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
              skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
        )
        .bind(&verdict_id)
        .bind(handoff_id)
        .bind(role)
        .bind(session_id)
        .bind(schema)
        .bind(output_json)
        .bind(&output_sha256)
        .bind(validation)
        .bind(&detail)
        .bind(&now)
        .bind(i64::from(session.role_definition_revision))
        .bind(i64::from(session.route_revision))
        .bind(&prompt_bundle_revision)
        .bind(&prompt_bundle_sha256)
        .bind(&skill_revisions_json)
        .bind(&skill_hashes_json)
        .bind(&schema_id)
        .bind(&schema_sha256)
        .bind(&session.reviewer_mode)
        .bind(&session.reviewer_specialization)
        .execute(&mut *transaction)
        .await
        .map_err(map_sql)?;
        transaction.commit().await?;
        Ok(RoleVerdict {
            verdict_id,
            handoff_id: handoff_id.into(),
            role: role.into(),
            session_id: session_id.into(),
            schema: schema.into(),
            output_sha256,
            validation: validation.into(),
            detail,
            role_definition_revision: session.role_definition_revision,
            route_revision: session.route_revision,
            prompt_bundle_revision,
            prompt_bundle_sha256,
            skill_revisions: session.skill_revisions,
            skill_hashes: session.skill_hashes,
            schema_id,
            schema_sha256,
            reviewer_mode: session.reviewer_mode,
            reviewer_specialization: session.reviewer_specialization,
            created_at: now,
        })
    }

    pub async fn role_verdict(&self, handoff_id: &str) -> Result<RoleVerdict, Error> {
        let row = sqlx::query::query(
            "SELECT verdict_id,handoff_id,role,session_id,schema,output_sha256,validation,
                    detail,created_at,role_definition_revision,route_revision,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization
             FROM role_verdicts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        verdict_from_row(&row)
    }

    pub async fn role_verdict_with_output(
        &self,
        handoff_id: &str,
    ) -> Result<(RoleVerdict, String), Error> {
        let row = sqlx::query::query(
            "SELECT verdict_id,handoff_id,role,session_id,schema,output_json,output_sha256,
                    validation,detail,created_at,role_definition_revision,route_revision,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization
             FROM role_verdicts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let output_json: String = row.try_get("output_json")?;
        let output_sha256: String = row.try_get("output_sha256")?;
        if super::sha256_hex(output_json.as_bytes()) != output_sha256 {
            return Err(Error::Conflict("role verdict output digest mismatch"));
        }
        Ok((verdict_from_row(&row)?, output_json))
    }

    /// Persist one finding and optional proposal only after the current policy
    /// and the durable ledger admit it. The transaction reads the intervention
    /// count, cooldown and dedupe window from DB; a restart cannot reset them.
    pub async fn record_supervisor_assessment(
        &self,
        event: &SupervisorEvent,
        output: &SupervisorModelOutput,
        actor: &str,
        now: chrono::DateTime<Utc>,
    ) -> Result<(), Error> {
        self.record_supervisor_assessment_inner(event, output, actor, now, None)
            .await
    }

    /// Record an assessment bound to the durable handoff that produced it. A
    /// replayed prepare can load this exact finding/proposal instead of calling
    /// the supervisor model again.
    pub async fn record_supervisor_assessment_for_handoff(
        &self,
        event: &SupervisorEvent,
        output: &SupervisorModelOutput,
        actor: &str,
        now: chrono::DateTime<Utc>,
        handoff_id: &str,
    ) -> Result<(), Error> {
        if handoff_id.trim().is_empty() {
            return Err(Error::Invalid("supervision handoff identity"));
        }
        self.record_supervisor_assessment_inner(event, output, actor, now, Some(handoff_id))
            .await
    }

    async fn record_supervisor_assessment_inner(
        &self,
        event: &SupervisorEvent,
        output: &SupervisorModelOutput,
        actor: &str,
        now: chrono::DateTime<Utc>,
        handoff_id: Option<&str>,
    ) -> Result<(), Error> {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("supervisor actor"));
        }
        let _write = self.write_lock.lock().await;
        let policy_view = self.agent_supervisor_policy_view().await?;
        let policy = &policy_view.effective_policy;
        let policy_revision = policy_view.revision;
        let session = self.agent_session(&event.supervisor_session_id).await?;
        if session.role != "operation_manager"
            || session.campaign_id != event.campaign_id
            || session.operation_id != event.operation_id
            || session.state != "ACTIVE"
        {
            return Err(Error::Forbidden(
                "supervisor event does not match the active supervisor session".into(),
            ));
        }
        let mut tx = self.pool.begin().await?;
        let findings: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM supervision_findings WHERE campaign_id=?1",
        )
        .bind(&event.campaign_id)
        .fetch_one(&mut *tx)
        .await?;
        let interventions: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM intervention_proposals WHERE campaign_id=?1",
        )
        .bind(&event.campaign_id)
        .fetch_one(&mut *tx)
        .await?;
        let last: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT created_at FROM intervention_proposals
             WHERE campaign_id=?1 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&event.campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
        let mut ledger = crate::agent_runtime::supervisor::SupervisorLedger {
            interventions: u32::try_from(interventions).unwrap_or(u32::MAX),
            findings: u32::try_from(findings).unwrap_or(u32::MAX),
            last_intervention_at: last
                .map(|(value,)| {
                    chrono::DateTime::parse_from_rfc3339(&value)
                        .map(|value| value.with_timezone(&Utc))
                })
                .transpose()
                .map_err(|_| Error::Invalid("stored supervision timestamp"))?,
            dedupe: std::collections::BTreeMap::new(),
        };
        let dedupe_since = (now - chrono::Duration::seconds(600)).to_rfc3339();
        let rows = sqlx::query::query(
            "SELECT dedupe_key,created_at FROM supervision_findings
             WHERE campaign_id=?1 AND dedupe_key<>'' AND created_at>=?2",
        )
        .bind(&event.campaign_id)
        .bind(&dedupe_since)
        .fetch_all(&mut *tx)
        .await?;
        for row in rows {
            let key: String = row.try_get("dedupe_key")?;
            let created: String = row.try_get("created_at")?;
            let created = chrono::DateTime::parse_from_rfc3339(&created)
                .map_err(|_| Error::Invalid("stored supervision timestamp"))?
                .with_timezone(&Utc);
            ledger.dedupe.insert(key, created);
        }
        crate::agent_runtime::supervisor::admit_supervisor_output(
            policy,
            event,
            &mut ledger,
            output,
            now,
        )
        .map_err(|error| Error::Forbidden(error.to_string()))?;

        let finding = &output.finding;
        let proposed_intervention_id = output
            .proposal
            .as_ref()
            .map(|proposal| proposal.proposal_id.as_str())
            .or(finding.proposed_intervention_id.as_deref());
        let finding_json = serde_json::to_string(finding)
            .map_err(|_| Error::Invalid("supervision finding encoding"))?;
        let evidence_refs_json = serde_json::to_string(&finding.evidence_refs)
            .map_err(|_| Error::Invalid("supervision evidence"))?;
        let observed_metrics_json = serde_json::to_string(&finding.observed_metrics)
            .map_err(|_| Error::Invalid("supervision metrics"))?;
        let finding_sha256 = super::sha256_hex(finding_json.as_bytes());
        let created_at = now.to_rfc3339();
        sqlx::query::query(
            "INSERT INTO supervision_findings
             (finding_id,campaign_id,operation_id,supervisor_session_id,trigger,category,
              severity,summary,evidence_refs_json,observed_metrics_json,hypothesis,confidence,
              proposed_intervention_id,finding_json,finding_sha256,created_at,dedupe_key,
              policy_revision,handoff_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        )
        .bind(&finding.finding_id)
        .bind(&finding.campaign_id)
        .bind(&finding.operation_id)
        .bind(&finding.supervisor_session_id)
        .bind(finding.trigger.as_str())
        .bind(finding.category.as_str())
        .bind(finding.severity.as_str())
        .bind(&finding.summary)
        .bind(&evidence_refs_json)
        .bind(&observed_metrics_json)
        .bind(&finding.hypothesis)
        .bind(i64::from(finding.confidence))
        .bind(proposed_intervention_id)
        .bind(&finding_json)
        .bind(&finding_sha256)
        .bind(&created_at)
        .bind(&event.dedupe_key)
        .bind(i64::from(policy_revision))
        .bind(handoff_id)
        .execute(&mut *tx)
        .await
        .map_err(map_sql)?;

        if let Some(proposal) = &output.proposal {
            let requires_owner = proposal_requires_owner(policy, proposal.decision);
            let mut stored = proposal.clone();
            stored.requires_owner = requires_owner;
            let proposal_json = serde_json::to_string(&stored)
                .map_err(|_| Error::Invalid("intervention proposal encoding"))?;
            let evidence_refs_json = serde_json::to_string(&proposal.evidence_refs)
                .map_err(|_| Error::Invalid("intervention evidence"))?;
            let proposal_sha256 = super::sha256_hex(proposal_json.as_bytes());
            sqlx::query::query(
                "INSERT INTO intervention_proposals
                 (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
                  expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
                  proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at,
                  policy_revision,handoff_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'PENDING',?14,?15,?16,?16,?17,?18)",
            )
            .bind(&stored.proposal_id)
            .bind(&stored.finding_id)
            .bind(&finding.campaign_id)
            .bind(&finding.operation_id)
            .bind(stored.decision.as_str())
            .bind(&stored.target_role)
            .bind(&stored.reason)
            .bind(&stored.expected_effect)
            .bind(format!("{:?}", stored.risk))
            .bind(i64::from(requires_owner))
            .bind(&evidence_refs_json)
            .bind(&proposal_json)
            .bind(&proposal_sha256)
            .bind(&stored.idempotency_key)
            .bind(&stored.expires_at)
            .bind(&created_at)
            .bind(i64::from(policy_revision))
            .bind(handoff_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sql)?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Apply exactly one owner/Core decision to a PENDING proposal. The state
    /// update is conditional, the decision row is unique per proposal and the
    /// stored `requires_owner` must match the current policy.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_supervision_decision(
        &self,
        actor: SupervisorDecisionActor,
        proposal_id: &str,
        reason: &str,
        now: chrono::DateTime<Utc>,
    ) -> Result<SupervisionDecision, Error> {
        if reason.chars().count() > 4096 {
            return Err(Error::Invalid("supervision decision reason"));
        }
        let _write = self.write_lock.lock().await;
        let policy_view = self.agent_supervisor_policy_view().await?;
        let policy = &policy_view.effective_policy;
        let policy_revision = policy_view.revision;
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query::query(
            "SELECT proposal_json,campaign_id,state,requires_owner,created_at,policy_revision
             FROM intervention_proposals WHERE proposal_id=?1",
        )
        .bind(proposal_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let state: String = row.try_get("state")?;
        let owner_followup = state == "OWNER_REQUIRED" && actor == SupervisorDecisionActor::Owner;
        if state != "PENDING" && !owner_followup {
            return Err(Error::Conflict("supervision proposal is already decided"));
        }
        let proposal_json: String = row.try_get("proposal_json")?;
        let proposal: InterventionProposal = serde_json::from_str(&proposal_json)
            .map_err(|_| Error::Invalid("stored intervention proposal"))?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let stored_owner: i64 = row.try_get("requires_owner")?;
        let proposal_policy_revision: u32 =
            u32::try_from(row.try_get::<i64, _>("policy_revision")?)
                .map_err(|_| Error::Invalid("stored supervisor policy revision"))?;
        if proposal_policy_revision != policy_revision {
            let decision = SupervisionDecision {
                decision_id: format!("supervision-decision-{}", Uuid::new_v4()),
                proposal_id: proposal_id.into(),
                disposition: crate::agent_runtime::supervisor::SupervisionDisposition::Expired,
                applied_transition: "NONE".into(),
                policy_revision,
                actor,
                reason: "the supervisor policy revision changed or was disabled".into(),
                created_at: now.to_rfc3339(),
            };
            let changed = sqlx::query::query(
                "UPDATE intervention_proposals SET state='EXPIRED',updated_at=?1
                 WHERE proposal_id=?2 AND state IN ('PENDING','OWNER_REQUIRED')",
            )
            .bind(now.to_rfc3339())
            .bind(proposal_id)
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(Error::Conflict("supervision proposal is already decided"));
            }
            let decision_json = serde_json::to_string(&decision)
                .map_err(|_| Error::Invalid("supervision decision encoding"))?;
            sqlx::query::query(
                "INSERT INTO supervision_decisions
                 (decision_id,proposal_id,disposition,applied_transition,actor,reason,
                  policy_revision,decision_json,created_at)
                 VALUES (?1,?2,'EXPIRED','NONE',?3,?4,?5,?6,?7)",
            )
            .bind(&decision.decision_id)
            .bind(proposal_id)
            .bind(match actor {
                SupervisorDecisionActor::Owner => "owner",
                SupervisorDecisionActor::Core => "core",
                SupervisorDecisionActor::Lead => "lead",
            })
            .bind(&decision.reason)
            .bind(i64::from(policy_revision))
            .bind(&decision_json)
            .bind(now.to_rfc3339())
            .execute(&mut *tx)
            .await
            .map_err(map_sql)?;
            tx.commit().await?;
            return Ok(decision);
        }
        let expected_owner = proposal_requires_owner(policy, proposal.decision);
        if stored_owner != i64::from(expected_owner) {
            return Err(Error::Forbidden(
                "SUPERVISOR_PROPOSAL_INCONSISTENT: requires_owner differs from policy".into(),
            ));
        }
        let campaign_status: (String,) =
            sqlx::query_as::query_as("SELECT status FROM campaigns WHERE id=?1")
                .bind(&campaign_id)
                .fetch_one(&mut *tx)
                .await?;
        let interventions: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM intervention_proposals
             WHERE campaign_id=?1 AND state IN ('APPLIED','DEFERRED','OWNER_REQUIRED')",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *tx)
        .await?;
        let last: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT created_at FROM intervention_proposals
             WHERE campaign_id=?1 AND state IN ('APPLIED','DEFERRED','OWNER_REQUIRED')
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
        let hold: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT hold_id FROM progress_holds WHERE campaign_id=?1 AND resolved_at IS NULL LIMIT 1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
        let context = crate::agent_runtime::supervisor::SupervisionApplyContext {
            now,
            policy_revision,
            interventions: u32::try_from(interventions).unwrap_or(u32::MAX),
            last_intervention_at: last
                .map(|(value,)| {
                    chrono::DateTime::parse_from_rfc3339(&value)
                        .map(|value| value.with_timezone(&Utc))
                })
                .transpose()
                .map_err(|_| Error::Invalid("stored supervision timestamp"))?,
            no_progress_hold: hold.is_some(),
            campaign_terminal: matches!(
                campaign_status.0.as_str(),
                "COMPLETED" | "FAILED" | "CANCELLED"
            ),
        };
        let mut decision = crate::agent_runtime::supervisor::apply_supervisor_proposal(
            policy,
            proposal_policy_revision,
            actor,
            &proposal,
            &context,
        )
        .map_err(|error| Error::Forbidden(error.to_string()))?;
        decision.reason = reason.to_string();
        let changed = sqlx::query::query(
            "UPDATE intervention_proposals SET state=?1,updated_at=?2
             WHERE proposal_id=?3 AND state IN ('PENDING','OWNER_REQUIRED')",
        )
        .bind(decision.disposition.as_str())
        .bind(now.to_rfc3339())
        .bind(proposal_id)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(Error::Conflict("supervision proposal is already decided"));
        }
        let decision_json = serde_json::to_string(&decision)
            .map_err(|_| Error::Invalid("supervision decision encoding"))?;
        sqlx::query::query(
            "INSERT INTO supervision_decisions
             (decision_id,proposal_id,disposition,applied_transition,actor,reason,
              policy_revision,decision_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(&decision.decision_id)
        .bind(proposal_id)
        .bind(decision.disposition.as_str())
        .bind(&decision.applied_transition)
        .bind(match actor {
            SupervisorDecisionActor::Owner => "owner",
            SupervisorDecisionActor::Core => "core",
            SupervisorDecisionActor::Lead => "lead",
        })
        .bind(&decision.reason)
        .bind(i64::from(policy_revision))
        .bind(&decision_json)
        .bind(now.to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(map_sql)?;
        tx.commit().await?;
        Ok(decision)
    }

    pub async fn record_role_usage(&self, usage: NewRoleUsage<'_>) -> Result<(), Error> {
        let usage_id = format!("usage-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let metadata = usage.metadata;
        let skill_revisions_json = serde_json::to_string(&metadata.skill_revisions)
            .map_err(|_| Error::Invalid("role usage skill revisions"))?;
        let skill_hashes_json = serde_json::to_string(&metadata.skill_hashes)
            .map_err(|_| Error::Invalid("role usage skill hashes"))?;
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO role_usage
             (usage_id,role,session_id,handoff_id,campaign_id,operation_id,route_revision,
              provider,model,purpose,input_tokens,output_tokens,cost_micros,latency_ms,
              usage_known,outcome,created_at,role_definition_revision,prompt_bundle_revision,
              prompt_bundle_sha256,skill_revisions_json,skill_hashes_json,schema_id,
              schema_sha256,reviewer_mode,reviewer_specialization)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        )
        .bind(&usage_id)
        .bind(usage.role)
        .bind(usage.session_id)
        .bind(usage.handoff_id)
        .bind(usage.campaign_id)
        .bind(usage.operation_id)
        .bind(i64::from(usage.route_revision))
        .bind(usage.provider)
        .bind(usage.model)
        .bind(usage.purpose)
        .bind(i64::try_from(usage.input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.cost_micros).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.latency_ms).unwrap_or(i64::MAX))
        .bind(i64::from(usage.usage_known))
        .bind(usage.outcome)
        .bind(&now)
        .bind(i64::from(metadata.role_definition_revision))
        .bind(&metadata.prompt_bundle_revision)
        .bind(&metadata.prompt_bundle_sha256)
        .bind(&skill_revisions_json)
        .bind(&skill_hashes_json)
        .bind(&metadata.schema_id)
        .bind(&metadata.schema_sha256)
        .bind(metadata.reviewer_mode_str())
        .bind(metadata.reviewer_specialization_str())
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn role_usage(&self, campaign_id: &str) -> Result<Vec<NewRoleUsageOwned>, Error> {
        let rows = sqlx::query::query(
            "SELECT role,session_id,handoff_id,campaign_id,operation_id,route_revision,
                    provider,model,purpose,input_tokens,output_tokens,cost_micros,latency_ms,
                    usage_known,outcome,created_at,role_definition_revision,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization
             FROM role_usage WHERE campaign_id=?1 ORDER BY created_at,usage_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(role_usage_from_row).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRoleUsageOwned {
    pub role: String,
    pub session_id: Option<String>,
    pub handoff_id: Option<String>,
    pub campaign_id: String,
    pub operation_id: String,
    pub route_revision: u32,
    pub provider: String,
    pub model: String,
    pub purpose: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub usage_known: bool,
    pub outcome: String,
    pub created_at: String,
    pub role_definition_revision: u32,
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions: Vec<String>,
    pub skill_hashes: Vec<String>,
    pub schema_id: String,
    pub schema_sha256: String,
    pub reviewer_mode: String,
    pub reviewer_specialization: String,
}

fn role_usage_from_row(row: &SqliteRow) -> Result<NewRoleUsageOwned, Error> {
    let skill_revisions_json: String = row.try_get("skill_revisions_json")?;
    let skill_hashes_json: String = row.try_get("skill_hashes_json")?;
    Ok(NewRoleUsageOwned {
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        handoff_id: row.try_get("handoff_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("role usage revision"))?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        purpose: row.try_get("purpose")?,
        input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?).unwrap_or(0),
        output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?).unwrap_or(0),
        cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?).unwrap_or(0),
        latency_ms: u64::try_from(row.try_get::<i64, _>("latency_ms")?).unwrap_or(0),
        usage_known: row.try_get::<i64, _>("usage_known")? != 0,
        outcome: row.try_get("outcome")?,
        created_at: row.try_get("created_at")?,
        role_definition_revision: u32::try_from(row.try_get::<i64, _>("role_definition_revision")?)
            .map_err(|_| Error::Invalid("role usage definition revision"))?,
        prompt_bundle_revision: row.try_get("prompt_bundle_revision")?,
        prompt_bundle_sha256: row.try_get("prompt_bundle_sha256")?,
        skill_revisions: serde_json::from_str(&skill_revisions_json)
            .map_err(|_| Error::Invalid("role usage skill revisions"))?,
        skill_hashes: serde_json::from_str(&skill_hashes_json)
            .map_err(|_| Error::Invalid("role usage skill hashes"))?,
        schema_id: row.try_get("schema_id")?,
        schema_sha256: row.try_get("schema_sha256")?,
        reviewer_mode: row.try_get("reviewer_mode")?,
        reviewer_specialization: row.try_get("reviewer_specialization")?,
    })
}

fn verdict_from_row(row: &SqliteRow) -> Result<RoleVerdict, Error> {
    let skill_revisions_json: String = row.try_get("skill_revisions_json")?;
    let skill_hashes_json: String = row.try_get("skill_hashes_json")?;
    Ok(RoleVerdict {
        verdict_id: row.try_get("verdict_id")?,
        handoff_id: row.try_get("handoff_id")?,
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        schema: row.try_get("schema")?,
        output_sha256: row.try_get("output_sha256")?,
        validation: row.try_get("validation")?,
        detail: row.try_get("detail")?,
        role_definition_revision: u32::try_from(row.try_get::<i64, _>("role_definition_revision")?)
            .map_err(|_| Error::Invalid("agent verdict definition revision"))?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("agent verdict route revision"))?,
        prompt_bundle_revision: row.try_get("prompt_bundle_revision")?,
        prompt_bundle_sha256: row.try_get("prompt_bundle_sha256")?,
        skill_revisions: serde_json::from_str(&skill_revisions_json)
            .map_err(|_| Error::Invalid("agent verdict skill revisions"))?,
        skill_hashes: serde_json::from_str(&skill_hashes_json)
            .map_err(|_| Error::Invalid("agent verdict skill hashes"))?,
        schema_id: row.try_get("schema_id")?,
        schema_sha256: row.try_get("schema_sha256")?,
        reviewer_mode: row.try_get("reviewer_mode")?,
        reviewer_specialization: row.try_get("reviewer_specialization")?,
        created_at: row.try_get("created_at")?,
    })
}

fn session_from_row(row: &SqliteRow) -> Result<AgentSession, Error> {
    let skill_revisions_json: String = row.try_get("skill_revisions_json")?;
    let skill_hashes_json: String = row.try_get("skill_hashes_json")?;
    Ok(AgentSession {
        session_id: row.try_get("session_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        role: row.try_get("role")?,
        identity_id: row.try_get("identity_id")?,
        principal_id: row.try_get("principal_id")?,
        role_definition_revision: u32::try_from(row.try_get::<i64, _>("role_definition_revision")?)
            .map_err(|_| Error::Invalid("agent session definition revision"))?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("agent session route revision"))?,
        tool_pack: row.try_get("tool_pack")?,
        state: row.try_get("state")?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        prompt_bundle_revision: row.try_get("prompt_bundle_revision")?,
        prompt_bundle_sha256: row.try_get("prompt_bundle_sha256")?,
        skill_revisions: serde_json::from_str(&skill_revisions_json)
            .map_err(|_| Error::Invalid("agent session skill revisions"))?,
        skill_hashes: serde_json::from_str(&skill_hashes_json)
            .map_err(|_| Error::Invalid("agent session skill hashes"))?,
        schema_id: row.try_get("schema_id")?,
        schema_sha256: row.try_get("schema_sha256")?,
        reviewer_mode: row.try_get("reviewer_mode")?,
        reviewer_specialization: row.try_get("reviewer_specialization")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn lease_from_row(row: &SqliteRow) -> Result<AgentLease, Error> {
    let paths_json: String = row.try_get("paths_json")?;
    let paths =
        serde_json::from_str(&paths_json).map_err(|_| Error::Invalid("agent lease paths"))?;
    Ok(AgentLease {
        lease_id: row.try_get("lease_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        principal_id: row.try_get("principal_id")?,
        paths,
        generation: u64::try_from(row.try_get::<i64, _>("generation")?)
            .map_err(|_| Error::Invalid("agent lease generation"))?,
        state: row.try_get("state")?,
        expires_at: row.try_get("expires_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn receipt_from_row(row: &SqliteRow) -> Result<HandoffReceipt, Error> {
    let task: String = row.try_get("task")?;
    let state: String = row.try_get("state")?;
    Ok(HandoffReceipt {
        handoff_id: row.try_get("handoff_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        from_role: row.try_get("from_role")?,
        to_role: row.try_get("to_role")?,
        task: HandoffTask::parse(&task).ok_or(Error::Invalid("stored handoff task"))?,
        idempotency_key: row.try_get("idempotency_key")?,
        request_digest: row.try_get("request_digest")?,
        state: HandoffState::parse(&state).ok_or(Error::Invalid("stored handoff state"))?,
        replayed: false,
        core_actor: "core".into(),
        detail: String::new(),
        created_at: row.try_get("created_at")?,
    })
}

async fn insert_receipt_tx(
    tx: &mut sqlx_sqlite::SqliteConnection,
    receipt: &HandoffReceipt,
    sequence: i64,
    actor: &str,
) -> Result<(), Error> {
    let receipt_id = format!("receipt-{}", Uuid::new_v4());
    sqlx::query::query(
        "INSERT INTO handoff_receipts
         (receipt_id,handoff_id,sequence,state,replayed,core_actor,detail,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(&receipt_id)
    .bind(&receipt.handoff_id)
    .bind(sequence)
    .bind(receipt.state.as_str())
    .bind(i64::from(receipt.replayed))
    .bind(actor)
    .bind(receipt.detail.chars().take(1_024).collect::<String>())
    .bind(&receipt.created_at)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

fn extend_allowed_paths_with_dependency_output(
    spec: &crate::db::ActionSpec,
    allowed_paths: &mut Vec<String>,
) {
    let Some(plan) = spec.dependency_plan.as_ref() else {
        return;
    };
    for path in plan.generated_candidate_paths() {
        if !crate::workspace::path_covered(&path, allowed_paths) {
            allowed_paths.push(path);
        }
    }
}

fn session_transition_allowed(current: &str, next: &str) -> bool {
    match current {
        "PENDING" => matches!(next, "STARTING" | "FAILED" | "CANCELLED" | "EXPIRED"),
        "STARTING" => matches!(next, "ACTIVE" | "FAILED" | "CANCELLED" | "EXPIRED"),
        "ACTIVE" => matches!(
            next,
            "IDLE" | "COMPLETED" | "FAILED" | "CANCELLED" | "EXPIRED"
        ),
        "IDLE" => matches!(
            next,
            "ACTIVE" | "COMPLETED" | "FAILED" | "CANCELLED" | "EXPIRED"
        ),
        _ => false,
    }
}

fn repair_packet_from_row(row: &SqliteRow) -> Result<AgentRepairPacket, Error> {
    let risk: String = row.try_get("risk")?;
    let risk = match risk.as_str() {
        "R0" => RiskClass::R0,
        "R1" => RiskClass::R1,
        "R2" => RiskClass::R2,
        "R3" => RiskClass::R3,
        _ => return Err(Error::Invalid("agent repair packet risk")),
    };
    let assurance: String = row.try_get("assurance")?;
    let assurance = match assurance.as_str() {
        "NONE" => Assurance::None,
        "STANDARD" => Assurance::Standard,
        "ELEVATED" => Assurance::Elevated,
        "CRITICAL" => Assurance::Critical,
        _ => return Err(Error::Invalid("agent repair packet assurance")),
    };
    let allowed: String = row.try_get("allowed_paths_json")?;
    let forbidden: String = row.try_get("forbidden_paths_json")?;
    let commands: String = row.try_get("allowed_commands_json")?;
    let evidence: String = row.try_get("rejected_evidence_refs_json")?;
    let failed: String = row.try_get("failed_check_refs_json")?;
    let findings: String = row.try_get("finding_refs_json")?;
    Ok(AgentRepairPacket {
        packet_id: row.try_get("packet_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        rejected_candidate_id: row.try_get("rejected_candidate_id")?,
        rejected_candidate_sha: row.try_get("rejected_candidate_sha")?,
        parent_candidate_sha: row.try_get("parent_candidate_sha")?,
        candidate_ordinal: u32::try_from(row.try_get::<i64, _>("candidate_ordinal")?)
            .map_err(|_| Error::Invalid("agent repair packet ordinal"))?,
        next_candidate_ordinal: u32::try_from(row.try_get::<i64, _>("next_candidate_ordinal")?)
            .map_err(|_| Error::Invalid("agent repair packet ordinal"))?,
        risk,
        assurance,
        allowed_paths: serde_json::from_str(&allowed)
            .map_err(|_| Error::Invalid("agent repair packet paths"))?,
        forbidden_paths: serde_json::from_str(&forbidden)
            .map_err(|_| Error::Invalid("agent repair packet paths"))?,
        allowed_commands: serde_json::from_str(&commands)
            .map_err(|_| Error::Invalid("agent repair packet commands"))?,
        rejected_evidence_refs: serde_json::from_str(&evidence)
            .map_err(|_| Error::Invalid("agent repair packet evidence"))?,
        failed_check_refs: serde_json::from_str(&failed)
            .map_err(|_| Error::Invalid("agent repair packet checks"))?,
        finding_refs: serde_json::from_str(&findings)
            .map_err(|_| Error::Invalid("agent repair packet findings"))?,
        state: row.try_get("state")?,
        handoff_id: row.try_get("handoff_id")?,
        expires_at: row.try_get("expires_at")?,
        result_candidate_id: row.try_get("result_candidate_id")?,
        result_candidate_sha: row.try_get("result_candidate_sha")?,
        created_by: row.try_get("created_by")?,
        created_at: row.try_get("created_at")?,
        bound_at: row.try_get("bound_at")?,
        closed_at: row.try_get("closed_at")?,
        closed_by: row.try_get("closed_by")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn evidence_digest(value: &serde_json::Value) -> String {
    super::sha256_hex(crate::agent_handoff::canonical_json(value).as_bytes())
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn assurance_code(assurance: Assurance) -> &'static str {
    match assurance {
        Assurance::None => "NONE",
        Assurance::Standard => "STANDARD",
        Assurance::Elevated => "ELEVATED",
        Assurance::Critical => "CRITICAL",
    }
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

fn map_sql(error: sqlx::Error) -> Error {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            Error::Conflict("agent runtime record already exists")
        }
        sqlx::Error::Database(database) if database.is_foreign_key_violation() => {
            Error::Forbidden("agent runtime record references an unknown identity".into())
        }
        _ => Error::Sqlx(error),
    }
}

fn map_handoff(error: HandoffError) -> Error {
    Error::Forbidden(format!("{}: {error}", error.code()))
}

/// Frozen Core facts for one Campaign. Every field is a Core echo; a role
/// handoff can never supply or widen one of these values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCampaignFactsView {
    pub campaign_id: String,
    pub project_id: String,
    pub operation_id: String,
    pub risk: RiskClass,
    pub assurance: Assurance,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeAgentCampaign<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    /// Roles that must have an executable route before this slice can prepare
    /// the Campaign. A non-strict freeze records the missing roles instead of
    /// failing so the retained legacy path keeps working during the cutover.
    pub required_roles: &'a [&'a str],
    pub strict: bool,
    pub actor: &'a str,
    pub max_output_bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenAgentTopology {
    pub facts: AgentCampaignFactsView,
    pub sessions: Vec<AgentSession>,
    pub missing_roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHandoffReceiptView {
    pub receipt_id: String,
    pub sequence: u32,
    pub state: HandoffState,
    pub replayed: bool,
    pub core_actor: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCampaignSpec {
    pub campaign_id: String,
    pub revision: u32,
    pub graph_revision: u32,
    pub spec_json: String,
    pub spec_sha256: String,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRuntimeEvent {
    pub event_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub kind: String,
    pub detail_json: String,
    pub actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSchedulerPolicy {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCampaignRuntimeState {
    pub campaign_id: String,
    pub project_id: String,
    pub operation_id: String,
    pub stage: String,
    pub paused: bool,
    pub pause_reason: String,
    pub hard_stop: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentReconciliationSummary {
    pub expired_leases: u64,
    pub released_leases: u64,
    pub expired_handoffs: u64,
    pub failed_sessions: u64,
    pub idle_sessions: u64,
    pub expired_proposals: u64,
    pub ambiguous_dispatches: u64,
}

impl Database {
    /// The canonical per-role tool-pack revision map. Core freezes this exact
    /// map per Campaign; a caller cannot substitute a wider pack.
    pub async fn agent_role_pack_revision_map(
        &self,
    ) -> Result<std::collections::BTreeMap<String, String>, Error> {
        let views = self.agent_role_views().await?;
        Ok(views
            .into_iter()
            .map(|view| {
                (
                    view.role.clone(),
                    crate::agent_roles::tool_pack_revision(
                        &view.role,
                        view.effective_route.tool_pack,
                        view.revision,
                    ),
                )
            })
            .collect())
    }

    pub async fn latest_agent_session(
        &self,
        campaign_id: &str,
        role: &str,
    ) -> Result<Option<AgentSession>, Error> {
        let row = sqlx::query::query(
            "SELECT session_id,campaign_id,operation_id,role,identity_id,principal_id,
                    role_definition_revision,route_revision,tool_pack,state,provider,model,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization,
                    created_at,updated_at
             FROM agent_sessions
             WHERE campaign_id=?1 AND role=?2
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(campaign_id)
        .bind(role)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(session_from_row).transpose()
    }

    pub async fn agent_campaign_facts(
        &self,
        campaign_id: &str,
    ) -> Result<AgentCampaignFactsView, Error> {
        let row = sqlx::query::query(
            "SELECT campaign_id,project_id,operation_id,risk,assurance,allowed_paths_json,
                    forbidden_paths_json,tool_pack_revisions_json,route_revisions_json,
                    definition_revisions_json,runtime_policy_revision,
                    supervisor_policy_revision,max_output_bytes,created_by,created_at,
                    prepared_at
             FROM agent_campaign_facts WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        campaign_facts_from_row(&row)
    }

    /// A terminal/blocked Campaign must never create agent facts or sessions.
    /// This status-only guard is used by the start/authorization hook and does
    /// not require or consume inference funding.
    pub async fn ensure_agent_campaign_freezable(&self, campaign_id: &str) -> Result<(), Error> {
        let status: Option<(String,)> =
            sqlx::query_as::query_as("SELECT status FROM campaigns WHERE id=?1")
                .bind(campaign_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((status,)) = status else {
            return Err(Error::NotFound);
        };
        if status != "AUTHORIZED" {
            return Err(Error::Forbidden(format!(
                "AGENT_CAMPAIGN_NOT_AUTHORIZED: Campaign status is {status}; facts and role sessions are not created"
            )));
        }
        Ok(())
    }

    /// Fail closed before any model call: the Campaign must be exactly
    /// AUTHORIZED and its inference funding must be a live envelope or an
    /// enabled subscription. A legacy V1 Campaign has no per-request paid
    /// authorization and is refused for the new per-role path.
    pub async fn ensure_agent_campaign_preparable(&self, campaign_id: &str) -> Result<(), Error> {
        let status: Option<(String,)> =
            sqlx::query_as::query_as("SELECT status FROM campaigns WHERE id=?1")
                .bind(campaign_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((status,)) = status else {
            return Err(Error::NotFound);
        };
        if status != "AUTHORIZED" {
            return Err(Error::Forbidden(format!(
                "AGENT_CAMPAIGN_NOT_AUTHORIZED: Campaign status is {status}; only an AUTHORIZED Campaign may prepare per-role work"
            )));
        }
        let requirement = match self.require_campaign_inference_envelope(campaign_id).await {
            Ok(requirement) => requirement,
            Err(Error::Forbidden(_)) => {
                return Err(Error::Forbidden(
                    "AGENT_INFERENCE_AUTHORIZATION_REQUIRED: the per-role path requires an active inference envelope or subscription admission"
                        .into(),
                ));
            }
            Err(error) => return Err(error),
        };
        match requirement {
            crate::inference_ledger::CampaignInferenceRequirement::EnvelopeBound {
                ..
            }
            | crate::inference_ledger::CampaignInferenceRequirement::Subscription
            | crate::inference_ledger::CampaignInferenceRequirement::Metered => Ok(()),
            crate::inference_ledger::CampaignInferenceRequirement::LegacyV1 => {
                Err(Error::Forbidden(
                    "AGENT_INFERENCE_AUTHORIZATION_REQUIRED: the per-role path requires an active inference envelope or subscription admission"
                        .into(),
                ))
            }
        }
    }

    /// Freeze the Core facts and activate the exact role identities/sessions a
    /// new Campaign may use. The operation is idempotent: an identical re-freeze
    /// returns the existing facts; a different freeze is a conflict. A missing
    /// required route fails closed in strict mode and is reported in non-strict
    /// mode (the legacy path is still retained until the S6 removal gate).
    pub async fn freeze_agent_campaign_topology(
        &self,
        input: FreezeAgentCampaign<'_>,
    ) -> Result<FrozenAgentTopology, Error> {
        if input.campaign_id.trim().is_empty()
            || input.operation_id.trim().is_empty()
            || input.actor.trim().is_empty()
            || input.max_output_bytes == 0
        {
            return Err(Error::Invalid("agent campaign topology"));
        }
        self.ensure_agent_campaign_freezable(input.campaign_id)
            .await?;
        let campaign: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT ac.project_id,ac.risk,c.action_id FROM campaigns c
             JOIN actions ac ON ac.id=c.action_id WHERE c.id=?1",
        )
        .bind(input.campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let (project_id, risk, action_id) = campaign.ok_or(Error::NotFound)?;
        let risk = match risk.as_str() {
            "R0" => RiskClass::R0,
            "R1" => RiskClass::R1,
            "R2" => RiskClass::R2,
            "R3" => RiskClass::R3,
            _ => return Err(Error::Invalid("agent campaign risk")),
        };
        let assurance = match risk {
            RiskClass::R0 => Assurance::None,
            RiskClass::R1 => Assurance::Standard,
            RiskClass::R2 => Assurance::Elevated,
            RiskClass::R3 => Assurance::Critical,
        };
        let views = self.agent_role_views().await?;
        let view_map: std::collections::BTreeMap<String, _> = views
            .into_iter()
            .map(|view| (view.role.clone(), view))
            .collect();
        // Preflight: the mandatory Lead and Operation Manager routes must be
        // present and executable in every deployment. There is no fallback.
        for mandatory in crate::agent_roles::MANDATORY_ROLES {
            let Some(view) = view_map.get(mandatory) else {
                let code = if mandatory == "lead" {
                    "LEAD_ROUTE_REQUIRED"
                } else {
                    "ROLE_ROUTE_MISSING"
                };
                return Err(Error::Forbidden(format!(
                    "{code}: mandatory role {mandatory} has no configured route"
                )));
            };
            if !view.executable || !view.blockers.is_empty() {
                let code = if mandatory == "lead" {
                    "LEAD_ROUTE_REQUIRED"
                } else {
                    "ROLE_ROUTE_MISSING"
                };
                return Err(Error::Forbidden(format!(
                    "{code}: mandatory role {mandatory} route is not executable: {}",
                    view.blockers
                        .first()
                        .map(|blocker| blocker.message.clone())
                        .unwrap_or_else(|| "route blocked".into())
                )));
            }
        }
        let mut missing_roles = Vec::new();
        for role in input.required_roles {
            let Some(view) = view_map.get(*role) else {
                missing_roles.push((*role).to_string());
                continue;
            };
            if !view.executable || !view.blockers.is_empty() {
                missing_roles.push((*role).to_string());
            }
        }
        if input.strict && !missing_roles.is_empty() {
            return Err(Error::Forbidden(format!(
                "AGENT_ROLES_NOT_CONFIGURED: {}",
                missing_roles.join(", ")
            )));
        }
        let configured_paths: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT allowed_paths_json,forbidden_paths_json FROM project_configs
             WHERE project_id=?1 AND active=1",
        )
        .bind(&project_id)
        .fetch_optional(&self.pool)
        .await?;
        let (mut allowed_paths, configured_forbidden): (Vec<String>, Vec<String>) =
            match configured_paths {
                Some((allowed, forbidden)) => (
                    serde_json::from_str(&allowed).map_err(|_| {
                        Error::Validation("project allowed paths are not valid JSON".into())
                    })?,
                    serde_json::from_str(&forbidden).map_err(|_| {
                        Error::Validation("project forbidden paths are not valid JSON".into())
                    })?,
                ),
                None => (Vec::new(), Vec::new()),
            };
        // Brokered dependency acquisition deterministically writes the vendor
        // tree and supply-chain evidence into the candidate workspace. Include
        // that generated candidate path in the frozen Campaign facts so review
        // handoffs see the same candidate scope as Core and the verifier; model
        // tool write scope remains the ActionSpec allowed paths.
        let spec_row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(&action_id)
                .fetch_optional(&self.pool)
                .await?;
        if let Some((spec_json,)) = spec_row
            && let Ok(spec) = serde_json::from_str::<crate::db::ActionSpec>(&spec_json)
        {
            extend_allowed_paths_with_dependency_output(&spec, &mut allowed_paths);
        }
        let mut forbidden_paths = configured_forbidden;
        for protected in crate::agent_runtime::CORE_FORBIDDEN_PATHS {
            if !forbidden_paths.iter().any(|path| path == protected) {
                forbidden_paths.push((*protected).to_string());
            }
        }
        let tool_pack_revisions = self.agent_role_pack_revision_map().await?;
        let mut route_revisions = std::collections::BTreeMap::new();
        let mut definition_revisions = std::collections::BTreeMap::new();
        for view in view_map.values() {
            route_revisions.insert(view.role.clone(), view.revision);
            definition_revisions.insert(
                view.role.clone(),
                crate::agent_runtime::ROLE_DEFINITION_REVISION,
            );
        }
        let runtime_policy_revision = self.agent_runtime_policy_view().await?.revision;
        let supervisor_policy_revision = self.agent_supervisor_policy_view().await?.revision;
        let existing = self.agent_campaign_facts(input.campaign_id).await.ok();
        if let Some(existing) = existing {
            let same = existing.project_id == project_id
                && existing.operation_id == input.operation_id
                && existing.risk == risk
                && existing.assurance == assurance
                && existing.allowed_paths == allowed_paths
                && existing.forbidden_paths == forbidden_paths
                && existing.tool_pack_revisions == tool_pack_revisions
                && existing.route_revisions == route_revisions
                && existing.definition_revisions == definition_revisions
                && existing.runtime_policy_revision == runtime_policy_revision
                && existing.supervisor_policy_revision == supervisor_policy_revision
                && existing.max_output_bytes == input.max_output_bytes;
            if !same {
                return Err(Error::Conflict(
                    "agent campaign facts are already frozen with different values",
                ));
            }
            let sessions = self
                .activate_campaign_roles(
                    input.campaign_id,
                    input.operation_id,
                    &project_id,
                    &view_map,
                    input.required_roles,
                    input.actor,
                )
                .await?;
            return Ok(FrozenAgentTopology {
                facts: existing,
                sessions,
                missing_roles,
            });
        }
        let revisions_json = serde_json::to_string(&tool_pack_revisions)
            .map_err(|_| Error::Invalid("agent tool-pack revisions"))?;
        let route_revisions_json = serde_json::to_string(&route_revisions)
            .map_err(|_| Error::Invalid("agent route revisions"))?;
        let definition_revisions_json = serde_json::to_string(&definition_revisions)
            .map_err(|_| Error::Invalid("agent definition revisions"))?;
        let allowed_json = serde_json::to_string(&allowed_paths)
            .map_err(|_| Error::Invalid("agent campaign paths"))?;
        let forbidden_json = serde_json::to_string(&forbidden_paths)
            .map_err(|_| Error::Invalid("agent campaign paths"))?;
        let legacy_pack = tool_pack_revisions
            .values()
            .next()
            .cloned()
            .unwrap_or_default();
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_campaign_facts
             (campaign_id,project_id,operation_id,risk,assurance,allowed_paths_json,
              forbidden_paths_json,tool_pack_revision,max_output_bytes,created_by,created_at,
              tool_pack_revisions_json,route_revisions_json,definition_revisions_json,
              runtime_policy_revision,supervisor_policy_revision,prepared_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?11)",
        )
        .bind(input.campaign_id)
        .bind(&project_id)
        .bind(input.operation_id)
        .bind(format!("{risk:?}"))
        .bind(
            serde_json::to_value(assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        )
        .bind(&allowed_json)
        .bind(&forbidden_json)
        .bind(&legacy_pack)
        .bind(i64::from(input.max_output_bytes))
        .bind(input.actor)
        .bind(&now)
        .bind(&revisions_json)
        .bind(&route_revisions_json)
        .bind(&definition_revisions_json)
        .bind(i64::from(runtime_policy_revision))
        .bind(i64::from(supervisor_policy_revision))
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        drop(_write);
        self.set_agent_campaign_stage(
            input.campaign_id,
            &project_id,
            input.operation_id,
            "INTAKE",
            false,
            false,
            input.actor,
        )
        .await?;
        self.record_agent_runtime_event(
            input.campaign_id,
            input.operation_id,
            "FACTS_FROZEN",
            serde_json::json!({
                "risk": risk,
                "assurance": assurance,
                "allowedPaths": allowed_paths,
                "routeRevisions": route_revisions,
                "runtimePolicyRevision": runtime_policy_revision,
                "supervisorPolicyRevision": supervisor_policy_revision,
            }),
            input.actor,
        )
        .await?;
        let sessions = self
            .activate_campaign_roles(
                input.campaign_id,
                input.operation_id,
                &project_id,
                &view_map,
                input.required_roles,
                input.actor,
            )
            .await?;
        let facts = self.agent_campaign_facts(input.campaign_id).await?;
        Ok(FrozenAgentTopology {
            facts,
            sessions,
            missing_roles,
        })
    }

    async fn activate_campaign_roles(
        &self,
        campaign_id: &str,
        operation_id: &str,
        project_id: &str,
        views: &std::collections::BTreeMap<String, crate::agent_roles::AgentRoleConfigView>,
        required_roles: &[&str],
        actor: &str,
    ) -> Result<Vec<AgentSession>, Error> {
        let mut sessions = Vec::new();
        for role in required_roles {
            let Some(view) = views.get(*role) else {
                continue;
            };
            if !view.executable || !view.blockers.is_empty() {
                continue;
            }
            if let Some(session) = self.latest_agent_session(campaign_id, role).await? {
                match session.state.as_str() {
                    "STARTING" | "ACTIVE" => {
                        sessions.push(session);
                        continue;
                    }
                    "IDLE" => {
                        // Reconciliation idles a session after its idle timeout
                        // when no handoff is assigned. An idempotent topology
                        // re-freeze (for example an Owner retrying a preparation
                        // that failed before its first handoff) must reactivate
                        // that same session instead of leaving the role
                        // unavailable to preparation.
                        let session = self
                            .transition_agent_session(&session.session_id, "ACTIVE")
                            .await?;
                        self.record_agent_runtime_event(
                            campaign_id,
                            operation_id,
                            "SESSION_ACTIVATED",
                            serde_json::json!({
                                "role": role,
                                "sessionId": session.session_id,
                                "routeRevision": view.revision,
                                "reactivated": true,
                            }),
                            actor,
                        )
                        .await?;
                        sessions.push(session);
                        continue;
                    }
                    _ => {}
                }
            }
            let identity_id = format!("{role}:{project_id}");
            let principal_id = format!("identity:{role}:{project_id}");
            self.provision_agent_principal(role, &identity_id, &principal_id, actor)
                .await?;
            let session = self
                .open_agent_session(NewAgentSession {
                    campaign_id,
                    operation_id,
                    role,
                    identity_id: &identity_id,
                    principal_id: &principal_id,
                    role_definition_revision: crate::agent_runtime::ROLE_DEFINITION_REVISION,
                    route_revision: view.revision,
                    tool_pack: view.effective_route.tool_pack.as_str(),
                    provider: &view.effective_route.provider,
                    model: &view.effective_route.model,
                    state: "STARTING",
                })
                .await?;
            let session = self
                .transition_agent_session(&session.session_id, "ACTIVE")
                .await?;
            self.record_agent_runtime_event(
                campaign_id,
                operation_id,
                "SESSION_ACTIVATED",
                serde_json::json!({
                    "role": role,
                    "sessionId": session.session_id,
                    "routeRevision": view.revision,
                }),
                actor,
            )
            .await?;
            sessions.push(session);
        }
        Ok(sessions)
    }

    pub async fn agent_campaign_sessions(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AgentSession>, Error> {
        let rows = sqlx::query::query(
            "SELECT session_id,campaign_id,operation_id,role,identity_id,principal_id,
                    role_definition_revision,route_revision,tool_pack,state,provider,model,
                    prompt_bundle_revision,prompt_bundle_sha256,skill_revisions_json,
                    skill_hashes_json,schema_id,schema_sha256,reviewer_mode,reviewer_specialization,
                    created_at,updated_at
             FROM agent_sessions WHERE campaign_id=?1 ORDER BY role,created_at",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(session_from_row).collect()
    }

    pub async fn agent_campaign_leases(&self, campaign_id: &str) -> Result<Vec<AgentLease>, Error> {
        let rows = sqlx::query::query(
            "SELECT lease_id,campaign_id,operation_id,work_unit_id,role,session_id,
                    principal_id,paths_json,generation,state,expires_at,created_at,
                    updated_at,COALESCE(released_by,'') AS released_by,released_at,
                    renewed_at
             FROM agent_leases WHERE campaign_id=?1 ORDER BY created_at DESC",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(lease_from_row).collect()
    }

    pub async fn agent_campaign_handoffs(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AgentHandoffRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,
                    idempotency_key,request_digest,state,created_at,updated_at,envelope_json
             FROM agent_handoffs WHERE campaign_id=?1
             ORDER BY created_at,handoff_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let envelope_json: String = row.try_get("envelope_json")?;
                let envelope = serde_json::from_str(&envelope_json)
                    .map_err(|_| Error::Invalid("stored handoff envelope encoding"))?;
                let state: String = row.try_get("state")?;
                Ok(AgentHandoffRecord {
                    envelope,
                    state: HandoffState::parse(&state)
                        .ok_or(Error::Invalid("stored handoff state"))?,
                    core_actor: "core".into(),
                    created_at: row.try_get("created_at")?,
                    updated_at: row.try_get("updated_at")?,
                })
            })
            .collect()
    }

    pub async fn agent_handoff_receipts(
        &self,
        handoff_id: &str,
    ) -> Result<Vec<AgentHandoffReceiptView>, Error> {
        let rows = sqlx::query::query(
            "SELECT receipt_id,sequence,state,replayed,core_actor,detail,created_at
             FROM handoff_receipts WHERE handoff_id=?1 ORDER BY sequence",
        )
        .bind(handoff_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let state: String = row.try_get("state")?;
                Ok(AgentHandoffReceiptView {
                    receipt_id: row.try_get("receipt_id")?,
                    sequence: u32::try_from(row.try_get::<i64, _>("sequence")?)
                        .map_err(|_| Error::Invalid("handoff receipt sequence"))?,
                    state: HandoffState::parse(&state)
                        .ok_or(Error::Invalid("stored handoff state"))?,
                    replayed: row.try_get::<i64, _>("replayed")? != 0,
                    core_actor: row.try_get("core_actor")?,
                    detail: row.try_get("detail")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    pub async fn agent_open_handoff_count(&self, campaign_id: &str) -> Result<u32, Error> {
        let open: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM agent_handoffs
             WHERE campaign_id=?1 AND state NOT IN
               ('COMPLETED','FAILED','REJECTED','CANCELLED','EXPIRED')",
        )
        .bind(campaign_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(u32::try_from(open).unwrap_or(u32::MAX))
    }

    /// Claim the oldest VALIDATED handoff for dispatch. Backpressure is the
    /// persisted `max_open_handoffs`; a writer target must present its exact
    /// live lease generation before the envelope becomes DISPATCHED.
    pub async fn claim_next_agent_handoff(
        &self,
        campaign_id: &str,
        actor: &str,
    ) -> Result<Option<HandoffReceipt>, Error> {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("agent dispatch actor"));
        }
        let now = Utc::now();
        let now_text = now.to_rfc3339();
        let policy = self.agent_scheduler_policy().await?;
        let open = self.agent_open_handoff_count(campaign_id).await?;
        if open > policy.max_open_handoffs {
            return Err(Error::RateLimited(
                "AGENT_HANDOFF_BACKPRESSURE: the Campaign queue exceeds max_open_handoffs".into(),
            ));
        }
        type ClaimRow = (
            String,
            String,
            Option<String>,
            String,
            Option<String>,
            Option<i64>,
            String,
        );
        let candidate: Option<ClaimRow> = sqlx::query_as::query_as(
            "SELECT handoff_id,to_role,to_session_id,expected_schema,lease_id,lease_generation,
                    expires_at
                 FROM agent_handoffs
                 WHERE campaign_id=?1 AND state='VALIDATED'
                 ORDER BY created_at, handoff_id LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((handoff_id, to_role, to_session_id, _schema, lease_id, generation, expires_at)) =
            candidate
        else {
            return Ok(None);
        };
        if expires_at <= now_text {
            self.transition_agent_handoff(
                &handoff_id,
                HandoffState::Expired,
                actor,
                "the validated handoff expired before dispatch",
            )
            .await?;
            self.record_agent_runtime_event(
                campaign_id,
                campaign_id,
                "HANDOFF_EXPIRED_BEFORE_CLAIM",
                serde_json::json!({"handoffId": handoff_id}),
                actor,
            )
            .await?;
            return Ok(None);
        }
        let Some(session_id) = to_session_id.as_deref().filter(|value| !value.is_empty()) else {
            return Err(Error::Conflict(
                "a validated handoff has no assigned target session",
            ));
        };
        let session = self.agent_session(session_id).await?;
        if session.state != "ACTIVE" || session.role != to_role {
            return Err(Error::Conflict(
                "the assigned target session is not active for this role",
            ));
        }
        if crate::agent_handoff::role_requires_lease(&to_role) {
            let Some(lease_id) = lease_id else {
                return Err(Error::Forbidden(
                    "HANDOFF_LEASE_INVALID: a writer handoff requires its exact lease".into(),
                ));
            };
            let Some(generation) = generation else {
                return Err(Error::Forbidden(
                    "HANDOFF_LEASE_INVALID: a writer handoff requires its lease generation".into(),
                ));
            };
            let lease = self.agent_lease(&lease_id).await?;
            if lease.state != "ACTIVE"
                || lease.expires_at <= now_text
                || i64::try_from(lease.generation).unwrap_or(i64::MAX) != generation
                || to_session_id.as_deref() != Some(lease.session_id.as_str())
            {
                return Err(Error::Forbidden(
                    "HANDOFF_LEASE_INVALID: the writer lease is expired, fenced or held by another session"
                        .into(),
                ));
            }
        }
        let receipt = self
            .transition_agent_handoff(
                &handoff_id,
                HandoffState::Dispatched,
                actor,
                "claimed by the Core scheduler",
            )
            .await?;
        self.record_agent_runtime_event(
            campaign_id,
            &receipt.operation_id,
            "HANDOFF_CLAIMED",
            serde_json::json!({"handoffId": handoff_id, "toRole": to_role}),
            actor,
        )
        .await?;
        Ok(Some(receipt))
    }

    pub async fn freeze_agent_campaign_spec(
        &self,
        campaign_id: &str,
        revision: u32,
        graph_revision: u32,
        spec: &crate::agentic::FrozenSpec,
        actor: &str,
    ) -> Result<AgentCampaignSpec, Error> {
        if campaign_id.trim().is_empty()
            || revision == 0
            || graph_revision == 0
            || actor.trim().is_empty()
        {
            return Err(Error::Invalid("agent campaign specification"));
        }
        let spec_json =
            serde_json::to_string(spec).map_err(|_| Error::Invalid("frozen spec encoding"))?;
        let spec_sha256 = spec.spec_sha256.clone();
        if spec_sha256.len() != 64 {
            return Err(Error::Invalid("frozen spec identity"));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_campaign_specs
             (campaign_id,revision,graph_revision,spec_json,spec_sha256,created_by,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(campaign_id)
        .bind(i64::from(revision))
        .bind(i64::from(graph_revision))
        .bind(&spec_json)
        .bind(&spec_sha256)
        .bind(actor)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(AgentCampaignSpec {
            campaign_id: campaign_id.into(),
            revision,
            graph_revision,
            spec_json,
            spec_sha256,
            created_by: actor.into(),
            created_at: now,
        })
    }

    pub async fn agent_campaign_spec(&self, campaign_id: &str) -> Result<AgentCampaignSpec, Error> {
        let row = sqlx::query::query(
            "SELECT campaign_id,revision,graph_revision,spec_json,spec_sha256,created_by,
                    created_at
             FROM agent_campaign_specs WHERE campaign_id=?1
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(AgentCampaignSpec {
            campaign_id: row.try_get("campaign_id")?,
            revision: u32::try_from(row.try_get::<i64, _>("revision")?)
                .map_err(|_| Error::Invalid("frozen campaign spec revision"))?,
            graph_revision: u32::try_from(row.try_get::<i64, _>("graph_revision")?)
                .map_err(|_| Error::Invalid("frozen campaign spec graph revision"))?,
            spec_json: row.try_get("spec_json")?,
            spec_sha256: row.try_get("spec_sha256")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
        })
    }

    pub async fn record_agent_runtime_event(
        &self,
        campaign_id: &str,
        operation_id: &str,
        kind: &str,
        detail: serde_json::Value,
        actor: &str,
    ) -> Result<AgentRuntimeEvent, Error> {
        if campaign_id.trim().is_empty()
            || operation_id.trim().is_empty()
            || kind.trim().is_empty()
            || actor.trim().is_empty()
        {
            return Err(Error::Invalid("agent runtime event"));
        }
        let event_id = format!("runtime-event-{}", Uuid::new_v4());
        let storage = self.runtime_config().await?.storage;
        let detail_json =
            crate::runtime_config::bound_json_payload(&detail, storage.max_payload_bytes);
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_runtime_events
             (event_id,campaign_id,operation_id,kind,detail_json,actor,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(&event_id)
        .bind(campaign_id)
        .bind(operation_id)
        .bind(kind)
        .bind(&detail_json)
        .bind(actor)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(AgentRuntimeEvent {
            event_id,
            campaign_id: campaign_id.into(),
            operation_id: operation_id.into(),
            kind: kind.into(),
            detail_json,
            actor: actor.into(),
            created_at: now,
        })
    }

    pub async fn agent_runtime_events(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AgentRuntimeEvent>, Error> {
        let rows = sqlx::query::query(
            "SELECT event_id,campaign_id,operation_id,kind,detail_json,actor,created_at
             FROM agent_runtime_events WHERE campaign_id=?1
             ORDER BY created_at,event_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(AgentRuntimeEvent {
                    event_id: row.try_get("event_id")?,
                    campaign_id: row.try_get("campaign_id")?,
                    operation_id: row.try_get("operation_id")?,
                    kind: row.try_get("kind")?,
                    detail_json: row.try_get("detail_json")?,
                    actor: row.try_get("actor")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn set_agent_campaign_stage(
        &self,
        campaign_id: &str,
        project_id: &str,
        operation_id: &str,
        stage: &str,
        paused: bool,
        hard_stop: bool,
        actor: &str,
    ) -> Result<AgentCampaignRuntimeState, Error> {
        if !matches!(
            stage,
            "INTAKE"
                | "TRIAGE"
                | "PLANNING"
                | "SPECIFICATION"
                | "IMPLEMENTATION"
                | "REVIEW"
                | "SUPERVISION"
                | "DELIVERY"
                | "TERMINAL"
        ) {
            return Err(Error::Invalid("agent campaign stage"));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_campaign_runtime_state
             (campaign_id,project_id,operation_id,stage,paused,pause_reason,hard_stop,updated_at)
             VALUES (?1,?2,?3,?4,?5,'',?6,?7)
             ON CONFLICT(campaign_id) DO UPDATE SET
               stage=excluded.stage,
               paused=excluded.paused,
               hard_stop=excluded.hard_stop,
               updated_at=excluded.updated_at",
        )
        .bind(campaign_id)
        .bind(project_id)
        .bind(operation_id)
        .bind(stage)
        .bind(i64::from(paused))
        .bind(i64::from(hard_stop))
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        drop(_write);
        self.record_agent_runtime_event(
            campaign_id,
            operation_id,
            "STAGE_TRANSITION",
            serde_json::json!({"stage": stage, "paused": paused, "hardStop": hard_stop}),
            actor,
        )
        .await?;
        self.agent_campaign_runtime_state(campaign_id).await
    }

    pub async fn agent_campaign_runtime_state(
        &self,
        campaign_id: &str,
    ) -> Result<AgentCampaignRuntimeState, Error> {
        let row = sqlx::query::query(
            "SELECT campaign_id,project_id,operation_id,stage,paused,pause_reason,hard_stop,
                    updated_at
             FROM agent_campaign_runtime_state WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(AgentCampaignRuntimeState {
            campaign_id: row.try_get("campaign_id")?,
            project_id: row.try_get("project_id")?,
            operation_id: row.try_get("operation_id")?,
            stage: row.try_get("stage")?,
            paused: row.try_get::<i64, _>("paused")? != 0,
            pause_reason: row.try_get("pause_reason")?,
            hard_stop: row.try_get::<i64, _>("hard_stop")? != 0,
            updated_at: row.try_get("updated_at")?,
        })
    }

    pub async fn agent_scheduler_policy(&self) -> Result<AgentSchedulerPolicy, Error> {
        let row = sqlx::query::query(
            "SELECT revision,source,max_open_handoffs,max_handoff_depth,max_handoff_bytes,
                    handoff_ttl_seconds,lease_ttl_seconds,lease_renewal_grace_seconds,
                    session_idle_timeout_seconds,streaming_model_guard_seconds,
                    non_streaming_model_guard,cancel_grace_seconds,
                    source_manifest_json,actor,reason,created_at
             FROM agent_scheduler_policy_revisions
             ORDER BY revision DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let source_manifest_json: String = row.try_get("source_manifest_json")?;
        Ok(AgentSchedulerPolicy {
            revision: u32::try_from(row.try_get::<i64, _>("revision")?)
                .map_err(|_| Error::Invalid("agent scheduler policy revision"))?,
            source: row.try_get("source")?,
            max_open_handoffs: u32::try_from(row.try_get::<i64, _>("max_open_handoffs")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            max_handoff_depth: u32::try_from(row.try_get::<i64, _>("max_handoff_depth")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            max_handoff_bytes: u32::try_from(row.try_get::<i64, _>("max_handoff_bytes")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            handoff_ttl_seconds: u32::try_from(row.try_get::<i64, _>("handoff_ttl_seconds")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            lease_ttl_seconds: u32::try_from(row.try_get::<i64, _>("lease_ttl_seconds")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            lease_renewal_grace_seconds: u32::try_from(
                row.try_get::<i64, _>("lease_renewal_grace_seconds")?,
            )
            .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            session_idle_timeout_seconds: u32::try_from(
                row.try_get::<i64, _>("session_idle_timeout_seconds")?,
            )
            .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            streaming_model_guard_seconds: u32::try_from(
                row.try_get::<i64, _>("streaming_model_guard_seconds")?,
            )
            .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            non_streaming_model_guard: row.try_get("non_streaming_model_guard")?,
            cancel_grace_seconds: u32::try_from(row.try_get::<i64, _>("cancel_grace_seconds")?)
                .map_err(|_| Error::Invalid("agent scheduler policy"))?,
            source_manifest: serde_json::from_str(&source_manifest_json)
                .map_err(|_| Error::Invalid("agent scheduler source manifest"))?,
            actor: row.try_get("actor")?,
            reason: row.try_get("reason")?,
            created_at: row.try_get("created_at")?,
        })
    }

    /// Cancel every open handoff, session and write lease for one Campaign.
    /// Cancellation is not acceptance and never applies a Gate outcome.
    pub async fn cancel_agent_campaign_runtime(
        &self,
        campaign_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<u64, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent campaign cancellation identity"));
        }
        let now = Utc::now();
        let now_text = now.to_rfc3339();
        let storage = self.runtime_config().await?.storage;
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let campaign: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM campaigns WHERE id=?1")
                .bind(campaign_id)
                .fetch_optional(&mut *tx)
                .await?;
        if campaign.is_none() {
            return Err(Error::NotFound);
        }
        let operation_id: String = sqlx::query_scalar::query_scalar(
            "SELECT operation_id FROM agent_campaign_runtime_state WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or_else(|| campaign_id.to_string());
        let mut cancelled = 0u64;
        let handoff_rows = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,
                    idempotency_key,request_digest,state,created_at
             FROM agent_handoffs WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_all(&mut *tx)
        .await?;
        for row in handoff_rows {
            let current = receipt_from_row(&row)?;
            if current.state.is_terminal() {
                continue;
            }
            let receipt = transition_receipt(&current, HandoffState::Cancelled, actor, reason, now)
                .map_err(map_handoff)?;
            let changed = sqlx::query::query(
                "UPDATE agent_handoffs SET state='CANCELLED',updated_at=?1
                 WHERE handoff_id=?2 AND state=?3",
            )
            .bind(&now_text)
            .bind(&current.handoff_id)
            .bind(current.state.as_str())
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(Error::Conflict(
                    "agent handoff cancellation raced another transition",
                ));
            }
            let sequence: i64 = sqlx::query_scalar::query_scalar(
                "SELECT COALESCE(MAX(sequence),0)+1 FROM handoff_receipts WHERE handoff_id=?1",
            )
            .bind(&current.handoff_id)
            .fetch_one(&mut *tx)
            .await?;
            insert_receipt_tx(&mut tx, &receipt, sequence, actor).await?;
            cancelled = cancelled.saturating_add(1);
        }
        let session_rows: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT session_id,state FROM agent_sessions WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_all(&mut *tx)
        .await?;
        for (session_id, state) in session_rows {
            if matches!(state.as_str(), "PENDING" | "STARTING" | "ACTIVE" | "IDLE") {
                let changed = sqlx::query::query(
                    "UPDATE agent_sessions SET state='CANCELLED',updated_at=?1
                     WHERE session_id=?2 AND state=?3",
                )
                .bind(&now_text)
                .bind(&session_id)
                .bind(&state)
                .execute(&mut *tx)
                .await?;
                if changed.rows_affected() != 1 {
                    return Err(Error::Conflict(
                        "agent session cancellation raced another transition",
                    ));
                }
                cancelled = cancelled.saturating_add(1);
            }
        }
        let fenced = sqlx::query::query(
            "UPDATE agent_leases SET state='FENCED',updated_at=?1
             WHERE campaign_id=?2 AND state='ACTIVE'",
        )
        .bind(&now_text)
        .bind(campaign_id)
        .execute(&mut *tx)
        .await?;
        let detail = serde_json::json!({
            "cancelledHandoffsAndSessions": cancelled,
            "fencedLeases": fenced.rows_affected(),
            "reason": reason,
        });
        let event_id = format!("runtime-event-{}", Uuid::new_v4());
        let detail_json =
            crate::runtime_config::bound_json_payload(&detail, storage.max_payload_bytes);
        sqlx::query::query(
            "INSERT INTO agent_runtime_events
             (event_id,campaign_id,operation_id,kind,detail_json,actor,created_at)
             VALUES (?1,?2,?3,'CAMPAIGN_CANCELLED',?4,?5,?6)",
        )
        .bind(&event_id)
        .bind(campaign_id)
        .bind(&operation_id)
        .bind(&detail_json)
        .bind(actor)
        .bind(&now_text)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(cancelled.saturating_add(fenced.rows_affected()))
    }

    pub async fn cancel_agent_handoff(
        &self,
        campaign_id: &str,
        handoff_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<HandoffReceipt, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent handoff cancellation identity"));
        }
        let now = Utc::now();
        let now_text = now.to_rfc3339();
        let storage = self.runtime_config().await?.storage;
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,
                    idempotency_key,request_digest,state,created_at,envelope_json
             FROM agent_handoffs WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let envelope_json: String = row.try_get("envelope_json")?;
        let envelope: HandoffEnvelope = serde_json::from_str(&envelope_json)
            .map_err(|_| Error::Invalid("stored handoff envelope encoding"))?;
        if envelope.campaign_id != campaign_id {
            return Err(Error::Forbidden(
                "the handoff belongs to another campaign".into(),
            ));
        }
        let current = receipt_from_row(&row)?;
        let receipt = transition_receipt(&current, HandoffState::Cancelled, actor, reason, now)
            .map_err(map_handoff)?;
        let changed = sqlx::query::query(
            "UPDATE agent_handoffs SET state='CANCELLED',updated_at=?1
             WHERE handoff_id=?2 AND state=?3",
        )
        .bind(&now_text)
        .bind(handoff_id)
        .bind(current.state.as_str())
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(Error::Conflict(
                "agent handoff cancellation raced another transition",
            ));
        }
        let sequence: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COALESCE(MAX(sequence),0)+1 FROM handoff_receipts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_one(&mut *tx)
        .await?;
        insert_receipt_tx(&mut tx, &receipt, sequence, actor).await?;
        if let Some(lease_id) = envelope.lease_id.as_deref() {
            sqlx::query::query(
                "UPDATE agent_leases SET state='FENCED',updated_at=?1
                 WHERE lease_id=?2 AND state='ACTIVE'",
            )
            .bind(&now_text)
            .bind(lease_id)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(session_id) = envelope.to_session_id.as_deref() {
            let other_open: i64 = sqlx::query_scalar::query_scalar(
                "SELECT COUNT(*) FROM agent_handoffs
                 WHERE to_session_id=?1 AND handoff_id<>?2
                   AND state NOT IN ('COMPLETED','FAILED','REJECTED','CANCELLED','EXPIRED')",
            )
            .bind(session_id)
            .bind(handoff_id)
            .fetch_one(&mut *tx)
            .await?;
            if other_open == 0 {
                sqlx::query::query(
                    "UPDATE agent_sessions SET state='CANCELLED',updated_at=?1
                     WHERE session_id=?2 AND state IN ('PENDING','STARTING','ACTIVE','IDLE')",
                )
                .bind(&now_text)
                .bind(session_id)
                .execute(&mut *tx)
                .await?;
            }
        }
        let event_id = format!("runtime-event-{}", Uuid::new_v4());
        let detail = serde_json::json!({
            "handoffId": handoff_id,
            "leaseFenced": envelope.lease_id.is_some(),
            "reason": reason,
        });
        let detail_json =
            crate::runtime_config::bound_json_payload(&detail, storage.max_payload_bytes);
        sqlx::query::query(
            "INSERT INTO agent_runtime_events
             (event_id,campaign_id,operation_id,kind,detail_json,actor,created_at)
             VALUES (?1,?2,?3,'HANDOFF_CANCELLED',?4,?5,?6)",
        )
        .bind(&event_id)
        .bind(campaign_id)
        .bind(&envelope.operation_id)
        .bind(&detail_json)
        .bind(actor)
        .bind(&now_text)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(receipt)
    }

    /// Return the prior durable receipt for a handoff with `replayed=true`.
    /// This performs no admission, state change or model call, so it still
    /// works after expiry, lease release or a terminal Campaign.
    pub async fn replay_agent_handoff(
        &self,
        campaign_id: &str,
        handoff_id: &str,
    ) -> Result<HandoffReceipt, Error> {
        let handoff = self.agent_handoff(handoff_id).await?;
        if handoff.envelope.campaign_id != campaign_id {
            return Err(Error::Forbidden(
                "the handoff belongs to another campaign".into(),
            ));
        }
        let receipts = self.agent_handoff_receipts(handoff_id).await?;
        let last = receipts.last().ok_or(Error::NotFound)?;
        let request_digest: (String,) = sqlx::query_as::query_as(
            "SELECT request_digest FROM agent_handoffs WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(HandoffReceipt {
            handoff_id: handoff.envelope.handoff_id.clone(),
            campaign_id: handoff.envelope.campaign_id.clone(),
            operation_id: handoff.envelope.operation_id.clone(),
            from_role: handoff.envelope.from_role.clone(),
            to_role: handoff.envelope.to_role.clone(),
            task: handoff.envelope.task,
            idempotency_key: handoff.envelope.idempotency_key.clone(),
            request_digest: request_digest.0,
            state: last.state,
            replayed: true,
            core_actor: last.core_actor.clone(),
            detail: last.detail.clone(),
            created_at: last.created_at.clone(),
        })
    }

    pub async fn agent_proposal_campaign(&self, proposal_id: &str) -> Result<String, Error> {
        let campaign: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT campaign_id FROM intervention_proposals WHERE proposal_id=?1",
        )
        .bind(proposal_id)
        .fetch_optional(&self.pool)
        .await?;
        campaign.map(|(value,)| value).ok_or(Error::NotFound)
    }

    /// Startup reconciliation. A dispatched/ambiguous paid call is expired, not
    /// retried. A STARTING session that cannot be confirmed is FAILED. Expired
    /// leases are fenced and idle sessions are closed only after the persisted
    /// idle timeout, never while a non-terminal handoff is assigned.
    pub async fn reconcile_agent_runtime(
        &self,
        now: chrono::DateTime<Utc>,
    ) -> Result<AgentReconciliationSummary, Error> {
        let policy = self.agent_scheduler_policy().await?;
        let mut summary = AgentReconciliationSummary {
            expired_leases: self.expire_agent_leases(now).await?,
            ..Default::default()
        };
        let now_text = now.to_rfc3339();
        let expired: Vec<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT handoff_id,campaign_id,operation_id FROM agent_handoffs
             WHERE state IN ('VALIDATED','DISPATCHED','ACCEPTED','RUNNING')
               AND expires_at<=?1",
        )
        .bind(&now_text)
        .fetch_all(&self.pool)
        .await?;
        for (handoff_id, campaign_id, operation_id) in expired {
            // A paid Planner output may already have been validated before the
            // crash. Never discard it just because the handoff lease elapsed:
            // complete and resolve it instead of expiring.
            let paid_verdict: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT verdict_id FROM role_verdicts
                 WHERE handoff_id=?1 AND validation='VALID' LIMIT 1",
            )
            .bind(&handoff_id)
            .fetch_optional(&self.pool)
            .await?;
            if paid_verdict.is_some() {
                match self
                    .complete_agent_tool_replan(
                        &handoff_id,
                        "core-reconciliation",
                        "recovered a paid and validated replan after restart",
                    )
                    .await
                {
                    Ok(_) => {
                        self.record_agent_runtime_event(
                            &campaign_id,
                            &operation_id,
                            "TOOL_REPLAN_RECONCILED",
                            serde_json::json!({"handoffId": handoff_id, "retried": false}),
                            "core-reconciliation",
                        )
                        .await?;
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!(%error, handoff_id, "could not complete a paid replan; expiring");
                    }
                }
            }
            self.transition_agent_handoff(
                &handoff_id,
                HandoffState::Expired,
                "core-reconciliation",
                "startup reconciliation expired an unfinished dispatch; an ambiguous paid dispatch is never retried blindly",
            )
            .await?;
            summary.expired_handoffs = summary.expired_handoffs.saturating_add(1);
            self.record_agent_runtime_event(
                &campaign_id,
                &operation_id,
                "AMBIGUOUS_DISPATCH_EXPIRED",
                serde_json::json!({"handoffId": handoff_id, "retried": false}),
                "core-reconciliation",
            )
            .await?;
            summary.ambiguous_dispatches = summary.ambiguous_dispatches.saturating_add(1);
            if self
                .agent_tool_request_for_handoff(&handoff_id)
                .await?
                .is_some()
            {
                let _ = self
                    .fail_agent_tool_replan(&handoff_id, "REPLAN_EXPIRED")
                    .await?;
                self.record_agent_runtime_event(
                    &campaign_id,
                    &operation_id,
                    "TOOL_REPLAN_EXPIRED",
                    serde_json::json!({"handoffId": handoff_id, "retried": false}),
                    "core-reconciliation",
                )
                .await?;
            }
        }
        // A crash can leave a terminal handoff with a still-pending request.
        // Resolve completed replans and escalate failed/expired ones; never
        // dispatch a second paid Planner call for the same request.
        let dangling: Vec<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT h.handoff_id,h.campaign_id,h.operation_id,h.state
             FROM agent_handoffs h
             JOIN agent_tool_requests r ON r.replan_handoff_id=h.handoff_id
             WHERE r.state='REPLAN_REQUIRED'
               AND h.state IN ('COMPLETED','FAILED','EXPIRED','CANCELLED','REJECTED')",
        )
        .fetch_all(&self.pool)
        .await?;
        for (handoff_id, campaign_id, operation_id, state) in dangling {
            if state == "COMPLETED" {
                let _ = self
                    .resolve_agent_tool_replan(&handoff_id, "REPLAN_RECONCILED")
                    .await?;
                self.record_agent_runtime_event(
                    &campaign_id,
                    &operation_id,
                    "TOOL_REPLAN_RECONCILED",
                    serde_json::json!({"handoffId": handoff_id, "state": state}),
                    "core-reconciliation",
                )
                .await?;
            } else {
                let reason = if state == "EXPIRED" {
                    "REPLAN_EXPIRED"
                } else {
                    "REPLAN_RUNNER_FAILED"
                };
                let _ = self.fail_agent_tool_replan(&handoff_id, reason).await?;
                self.record_agent_runtime_event(
                    &campaign_id,
                    &operation_id,
                    "TOOL_REPLAN_ESCALATED",
                    serde_json::json!({"handoffId": handoff_id, "state": state, "reasonCode": reason}),
                    "core-reconciliation",
                )
                .await?;
            }
        }
        // A terminal handoff must not leave an active writer lease behind.
        let released = sqlx::query::query(
            "UPDATE agent_leases SET state='RELEASED',updated_at=?1
             WHERE state='ACTIVE' AND NOT EXISTS (
               SELECT 1 FROM agent_handoffs h
               WHERE h.lease_id=agent_leases.lease_id
                 AND h.state IN ('CREATED','VALIDATED','DISPATCHED','ACCEPTED','RUNNING')
             )",
        )
        .bind(&now_text)
        .execute(&self.pool)
        .await?;
        summary.released_leases = released.rows_affected();
        let starting: Vec<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT session_id,campaign_id,operation_id,role FROM agent_sessions
             WHERE state='STARTING'",
        )
        .fetch_all(&self.pool)
        .await?;
        for (session_id, campaign_id, operation_id, role) in starting {
            self.transition_agent_session(&session_id, "FAILED").await?;
            summary.failed_sessions = summary.failed_sessions.saturating_add(1);
            self.record_agent_runtime_event(
                &campaign_id,
                &operation_id,
                "SESSION_RECONCILED_FAILED",
                serde_json::json!({"sessionId": session_id, "role": role}),
                "core-reconciliation",
            )
            .await?;
        }
        let idle_cutoff = (now
            - chrono::Duration::seconds(i64::from(policy.session_idle_timeout_seconds)))
        .to_rfc3339();
        let idle: Vec<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT session_id,campaign_id,operation_id FROM agent_sessions s
             WHERE s.state='ACTIVE' AND s.updated_at<=?1
               AND NOT EXISTS (
                 SELECT 1 FROM agent_handoffs h
                 WHERE h.to_session_id=s.session_id
                   AND h.state IN ('VALIDATED','DISPATCHED','ACCEPTED','RUNNING')
               )",
        )
        .bind(&idle_cutoff)
        .fetch_all(&self.pool)
        .await?;
        for (session_id, campaign_id, operation_id) in idle {
            self.transition_agent_session(&session_id, "IDLE").await?;
            summary.idle_sessions = summary.idle_sessions.saturating_add(1);
            self.record_agent_runtime_event(
                &campaign_id,
                &operation_id,
                "SESSION_IDLE",
                serde_json::json!({"sessionId": session_id}),
                "core-reconciliation",
            )
            .await?;
        }
        let expired_proposals = sqlx::query::query(
            "UPDATE intervention_proposals SET state='EXPIRED',updated_at=?1
             WHERE state IN ('PENDING','OWNER_REQUIRED') AND expires_at<=?1",
        )
        .bind(&now_text)
        .execute(&self.pool)
        .await?;
        summary.expired_proposals = expired_proposals.rows_affected();
        Ok(summary)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentStoredFinding {
    pub finding_json: String,
    pub policy_revision: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentStoredProposal {
    pub proposal_json: String,
    pub state: String,
    pub requires_owner: bool,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSupervisionRecords {
    pub findings: Vec<AgentStoredFinding>,
    pub proposals: Vec<AgentStoredProposal>,
    pub decisions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSupervisionReplay {
    pub finding_id: String,
    pub proposal_id: Option<String>,
    pub requires_owner: bool,
    pub disposition: Option<String>,
    pub applied_transition: Option<String>,
}

impl Database {
    /// The durable assessment bound to one supervisor handoff, used to replay
    /// a prepare without a second model call or a duplicate event insert.
    pub async fn agent_supervision_assessment_for_handoff(
        &self,
        handoff_id: &str,
    ) -> Result<Option<AgentSupervisionReplay>, Error> {
        type ReplayRow = (
            String,
            Option<String>,
            Option<i64>,
            Option<String>,
            Option<String>,
        );
        let row: Option<ReplayRow> = sqlx::query_as::query_as(
            "SELECT f.finding_id,p.proposal_id,p.requires_owner,d.disposition,
                        d.applied_transition
                 FROM supervision_findings f
                 LEFT JOIN intervention_proposals p ON p.finding_id=f.finding_id
                 LEFT JOIN supervision_decisions d ON d.proposal_id=p.proposal_id
                 WHERE f.handoff_id=?1
                 ORDER BY f.created_at DESC, p.created_at DESC, d.created_at DESC
                 LIMIT 1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(finding_id, proposal_id, requires_owner, disposition, applied_transition)| {
                AgentSupervisionReplay {
                    finding_id,
                    proposal_id,
                    requires_owner: requires_owner.unwrap_or(0) != 0,
                    disposition,
                    applied_transition,
                }
            },
        ))
    }

    pub async fn agent_campaign_supervision(
        &self,
        campaign_id: &str,
    ) -> Result<AgentSupervisionRecords, Error> {
        let finding_rows = sqlx::query::query(
            "SELECT finding_json,policy_revision FROM supervision_findings
             WHERE campaign_id=?1 ORDER BY created_at, finding_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let findings = finding_rows
            .iter()
            .map(|row| {
                Ok(AgentStoredFinding {
                    finding_json: row.try_get("finding_json")?,
                    policy_revision: u32::try_from(row.try_get::<i64, _>("policy_revision")?)
                        .map_err(|_| Error::Invalid("supervision finding policy revision"))?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let proposal_rows = sqlx::query::query(
            "SELECT proposal_json,state,requires_owner,expires_at FROM intervention_proposals
             WHERE campaign_id=?1 ORDER BY created_at, proposal_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let proposals = proposal_rows
            .iter()
            .map(|row| {
                Ok(AgentStoredProposal {
                    proposal_json: row.try_get("proposal_json")?,
                    state: row.try_get("state")?,
                    requires_owner: row.try_get::<i64, _>("requires_owner")? != 0,
                    expires_at: row.try_get("expires_at")?,
                })
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let decision_rows = sqlx::query::query(
            "SELECT d.decision_json FROM supervision_decisions d
             JOIN intervention_proposals p ON p.proposal_id=d.proposal_id
             WHERE p.campaign_id=?1 ORDER BY d.created_at, d.decision_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let decisions = decision_rows
            .iter()
            .map(|row| row.try_get::<String, _>("decision_json"))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(AgentSupervisionRecords {
            findings,
            proposals,
            decisions,
        })
    }
}

fn campaign_facts_from_row(row: &SqliteRow) -> Result<AgentCampaignFactsView, Error> {
    let risk: String = row.try_get("risk")?;
    let risk = match risk.as_str() {
        "R0" => RiskClass::R0,
        "R1" => RiskClass::R1,
        "R2" => RiskClass::R2,
        "R3" => RiskClass::R3,
        _ => return Err(Error::Invalid("agent campaign risk")),
    };
    let assurance: String = row.try_get("assurance")?;
    let assurance = match assurance.as_str() {
        "NONE" => Assurance::None,
        "STANDARD" => Assurance::Standard,
        "ELEVATED" => Assurance::Elevated,
        "CRITICAL" => Assurance::Critical,
        _ => return Err(Error::Invalid("agent campaign assurance")),
    };
    let allowed_paths_json: String = row.try_get("allowed_paths_json")?;
    let forbidden_paths_json: String = row.try_get("forbidden_paths_json")?;
    let tool_pack_revisions_json: String = row.try_get("tool_pack_revisions_json")?;
    let route_revisions_json: String = row.try_get("route_revisions_json")?;
    let definition_revisions_json: String = row.try_get("definition_revisions_json")?;
    Ok(AgentCampaignFactsView {
        campaign_id: row.try_get("campaign_id")?,
        project_id: row.try_get("project_id")?,
        operation_id: row.try_get("operation_id")?,
        risk,
        assurance,
        allowed_paths: serde_json::from_str(&allowed_paths_json)
            .map_err(|_| Error::Invalid("agent campaign paths"))?,
        forbidden_paths: serde_json::from_str(&forbidden_paths_json)
            .map_err(|_| Error::Invalid("agent campaign paths"))?,
        tool_pack_revisions: serde_json::from_str(&tool_pack_revisions_json)
            .map_err(|_| Error::Invalid("agent tool-pack revisions"))?,
        route_revisions: serde_json::from_str(&route_revisions_json)
            .map_err(|_| Error::Invalid("agent route revisions"))?,
        definition_revisions: serde_json::from_str(&definition_revisions_json)
            .map_err(|_| Error::Invalid("agent definition revisions"))?,
        runtime_policy_revision: u32::try_from(row.try_get::<i64, _>("runtime_policy_revision")?)
            .map_err(|_| Error::Invalid("agent runtime policy revision"))?,
        supervisor_policy_revision: u32::try_from(
            row.try_get::<i64, _>("supervisor_policy_revision")?,
        )
        .map_err(|_| Error::Invalid("agent supervisor policy revision"))?,
        max_output_bytes: u32::try_from(row.try_get::<i64, _>("max_output_bytes")?)
            .map_err(|_| Error::Invalid("agent max output bytes"))?,
        created_by: row.try_get("created_by")?,
        created_at: row.try_get("created_at")?,
        prepared_at: row.try_get("prepared_at")?,
    })
}

/// Schedule the next automatic in-place Repairer Attempt after a terminal
/// repair failure, inside the Worker terminal-report transaction. The operator
/// already confirmed the exact rejected candidate and RepairPacket; retrying a
/// failed attempt before any candidate exists is continuation of that bounded
/// intent, not new authority. The role route `maxRetries` bounds consecutive
/// failed attempts; no retry occurs after a descendant candidate exists, the
/// Gate changes, the Campaign/Lead is not active, or another repair Attempt is
/// already queued/leased.
pub(super) async fn schedule_repair_retry_in_tx(
    connection: &mut sqlx_sqlite::SqliteConnection,
    attempt_id: &str,
    now: &str,
) -> Result<Option<(String, String, String)>, Error> {
    let context: Option<(String, String, String, String, String, i64, String, String)> =
        sqlx::query_as::query_as(
            "SELECT r.campaign_id, aps.action_id, aps.base_commit, aps.spec_json,
                    aps.spec_sha256, aw.work_graph_revision, aw.work_unit_id, w.status
             FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN attempt_specs aps ON aps.attempt_id=a.id
             JOIN agent_attempt_work_units aw
               ON aw.attempt_id=a.id AND aw.campaign_id=r.campaign_id
             JOIN agent_campaign_work_units w
               ON w.campaign_id=aw.campaign_id AND w.unit_id=aw.work_unit_id
             WHERE a.id=?1",
        )
        .bind(attempt_id)
        .fetch_optional(&mut *connection)
        .await?;
    let Some((
        campaign_id,
        action_id,
        base_commit,
        spec_json,
        spec_sha256,
        graph_revision,
        unit_id,
        unit_status,
    )) = context
    else {
        return Ok(None);
    };
    if unit_status != "RUNNING" {
        return Ok(None);
    }
    let packet: Option<(String, String, String)> = sqlx::query_as::query_as(
        "SELECT packet_id,rejected_candidate_id,rejected_candidate_sha
         FROM agent_repair_packets
         WHERE campaign_id=?1 AND work_unit_id=?2 AND state='OPEN'
           AND result_candidate_id IS NULL AND rejected_candidate_sha=?3
         ORDER BY created_at DESC,packet_id DESC LIMIT 1",
    )
    .bind(&campaign_id)
    .bind(&unit_id)
    .bind(&base_commit)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((packet_id, rejected_candidate_id, rejected_sha)) = packet else {
        return Ok(None);
    };
    let gate: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT outcome FROM gate_decisions_current WHERE candidate_id=?1",
    )
    .bind(&rejected_candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    if gate.as_ref().map(|(outcome,)| outcome.as_str()) != Some("REPAIR_REQUIRED") {
        return Ok(None);
    }
    let active_campaign: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT c.id
         FROM campaigns c
         WHERE c.id=?1 AND c.status='AUTHORIZED'
           AND NOT EXISTS (
             SELECT 1 FROM lead_requests lr
             WHERE lr.campaign_id=c.id AND lr.state <> 'RUNNING'
           )
           AND NOT EXISTS (
             SELECT 1 FROM lead_requests lr
             JOIN lead_withdrawals lw ON lw.request_id=lr.id
             WHERE lr.campaign_id=c.id
           )",
    )
    .bind(&campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    if active_campaign.is_none() {
        return Ok(None);
    }
    let descendants: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*)
         FROM candidates cd
         JOIN attempts a ON a.id=cd.attempt_id
         JOIN runs r ON r.id=a.run_id
         WHERE r.campaign_id=?1
           AND EXISTS (
             SELECT 1 FROM json_each(cd.lineage_json) WHERE value=?2
           )",
    )
    .bind(&campaign_id)
    .bind(&rejected_sha)
    .fetch_one(&mut *connection)
    .await?;
    if descendants > 0 {
        return Ok(None);
    }
    let retry_limit: i64 = sqlx::query_scalar::query_scalar(
        "SELECT r.max_retries
         FROM agent_role_route_heads h
         JOIN agent_role_route_revisions r
           ON r.role=h.role AND r.revision=h.current_revision
         WHERE h.role='repairer'",
    )
    .fetch_optional(&mut *connection)
    .await?
    .unwrap_or(0);
    let failed_attempts: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*)
         FROM attempts a
         JOIN runs r ON r.id=a.run_id
         JOIN attempt_specs aps ON aps.attempt_id=a.id
         WHERE r.campaign_id=?1 AND aps.base_commit=?2 AND a.status='FAILED'",
    )
    .bind(&campaign_id)
    .bind(&rejected_sha)
    .fetch_one(&mut *connection)
    .await?;
    if failed_attempts > retry_limit {
        return Ok(None);
    }
    let active_repair: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT a.id
         FROM attempts a
         JOIN runs r ON r.id=a.run_id
         JOIN attempt_specs aps ON aps.attempt_id=a.id
         WHERE r.campaign_id=?1 AND aps.base_commit=?2
           AND r.status IN ('QUEUED','RUNNING','REPAIR_REQUIRED')
           AND a.status IN ('QUEUED','LEASED')
         LIMIT 1",
    )
    .bind(&campaign_id)
    .bind(&rejected_sha)
    .fetch_optional(&mut *connection)
    .await?;
    if active_repair.is_some() {
        return Ok(None);
    }
    sqlx::query::query(
        "INSERT OR IGNORE INTO agent_v3_tool_packs
         (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
          created_by,created_at)
         SELECT campaign_id,'repairer',allowed_tools_json,gateway_tools_json,skills_json,
                source,'core:repair-scheduler',?2
         FROM agent_v3_tool_packs WHERE campaign_id=?1 AND role='implementer'",
    )
    .bind(&campaign_id)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    let run_id = Uuid::new_v4().to_string();
    let new_attempt_id = Uuid::new_v4().to_string();
    sqlx::query::query("INSERT INTO runs VALUES (?1,?2,'QUEUED',?3)")
        .bind(&run_id)
        .bind(&campaign_id)
        .bind(now)
        .execute(&mut *connection)
        .await?;
    sqlx::query::query(
        "INSERT INTO attempts(id,run_id,status,created_at) VALUES (?1,?2,'QUEUED',?3)",
    )
    .bind(&new_attempt_id)
    .bind(&run_id)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(
        "INSERT INTO attempt_specs(attempt_id,action_id,base_commit,spec_json,spec_sha256)
         VALUES (?1,?2,?3,?4,?5)",
    )
    .bind(&new_attempt_id)
    .bind(&action_id)
    .bind(&rejected_sha)
    .bind(&spec_json)
    .bind(&spec_sha256)
    .execute(&mut *connection)
    .await?;
    sqlx::query::query(
        "INSERT INTO agent_attempt_work_units
         (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
         VALUES (?1,?2,?3,?4,'core:repair-retry',?5)",
    )
    .bind(&new_attempt_id)
    .bind(&campaign_id)
    .bind(graph_revision)
    .bind(&unit_id)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    let changed = sqlx::query::query(
        "UPDATE agent_campaign_work_units
         SET status='RUNNING',run_id=?1,attempt_id=?2,updated_at=?3
         WHERE campaign_id=?4 AND unit_id=?5 AND status='RUNNING'",
    )
    .bind(&run_id)
    .bind(&new_attempt_id)
    .bind(now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?
    .rows_affected();
    if changed != 1 {
        return Err(Error::Conflict(
            "repair WorkUnit changed before automatic retry scheduling".into(),
        ));
    }
    Ok(Some((packet_id, run_id, new_attempt_id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::{
        ContextManifest, EvidenceRef, HandoffBudget, HandoffConstraints, HandoffTask,
    };
    use crate::agentic::Assurance;
    use crate::lead::RiskClass;
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    async fn lead_session(db: &Database) -> AgentSession {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-1','/repo','base',?1,'')",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let objective_sha256 = crate::db::sha256_hex(b"objective");
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                                  objective_sha256,created_at)
             VALUES ('action-1','project-1','objective','fake','model','R1','AUTHORIZED',?1,?2)",
        )
        .bind(&objective_sha256)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-1','action-1','AUTHORIZED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let signals = crate::agentic::TriageSignals {
            objective: "change one bounded module".into(),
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
            explicit_informational: false,
            explicit_audit: false,
            explicit_repair: false,
        };
        let mut snapshot =
            crate::agent_runtime::routing::RoutingSnapshot::new("campaign-1", "operation-1");
        snapshot.triage_present = true;
        snapshot.request_kind = Some(crate::agentic::RequestKind::Change);
        snapshot.route = Some(crate::agentic::ChangeRoute::FormalSpec);
        db.record_agent_routing_facts("campaign-1", &signals, &snapshot)
            .await
            .unwrap();
        db.freeze_agent_campaign_facts(
            "campaign-1",
            RiskClass::R1,
            Assurance::Standard,
            &["native/src".into()],
            &["native/secret".into()],
            &db.agent_role_pack_fixture_map().await.unwrap(),
            65_536,
            "owner",
        )
        .await
        .unwrap();
        db.seed_agent_role_route_fixture("lead", "fake-lead", "lead-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture("planner", "fake-planner", "planner-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture("triage", "fake-triage", "triage-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture("spec_manager", "fake-spec_manager", "spec-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture("implementer", "fake-implementer", "implementer-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture("reviewer", "fake-reviewer", "reviewer-model")
            .await
            .unwrap();
        db.seed_agent_role_route_fixture(
            "operation_manager",
            "fake-supervisor",
            "supervisor-model",
        )
        .await
        .unwrap();
        db.seed_agent_supervisor_policy_fixture(&AgentSupervisorPolicy {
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
        db.provision_agent_principal("lead", "identity-lead", "principal-lead", "owner")
            .await
            .unwrap();
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            role: "lead",
            identity_id: "identity-lead",
            principal_id: "principal-lead",
            role_definition_revision: 1,
            route_revision: 1,
            tool_pack: "NONE",
            provider: "fake-lead",
            model: "lead-model",
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    fn envelope(
        session: &AgentSession,
        key: &str,
        task: HandoffTask,
        to_role: &str,
    ) -> HandoffEnvelope {
        HandoffEnvelope {
            schema: crate::agent_handoff::HANDOFF_SCHEMA.into(),
            handoff_id: format!("handoff-{key}"),
            campaign_id: session.campaign_id.clone(),
            operation_id: session.operation_id.clone(),
            parent_handoff_id: None,
            correlation_id: format!("correlation-{key}"),
            idempotency_key: key.into(),
            from_role: "lead".into(),
            from_session_id: session.session_id.clone(),
            from_principal_id: session.principal_id.clone(),
            to_role: to_role.into(),
            to_session_id: None,
            task,
            expected_schema: task.expected_schema(to_role).unwrap().into(),
            inputs: serde_json::json!({"objective": "bounded change"}),
            constraints: HandoffConstraints {
                allowed_paths: vec!["native/src".into()],
                forbidden_paths: Vec::new(),
                risk: RiskClass::R1,
                assurance: Assurance::Standard,
                tool_pack_revision: crate::agent_roles::tool_pack_revision(
                    "planner",
                    crate::agent_roles::ToolPack::Planning,
                    1,
                ),
                read_only: true,
                work_unit_id: None,
                candidate_sha: None,
                repair_packet_id: None,
                spec_revision: Some(1),
                work_graph_revision: None,
                reviewer_role: None,
                acceptance_criteria: Vec::new(),
                max_output_bytes: 65_536,
            },
            evidence_refs: vec![EvidenceRef {
                r#ref: "evidence-1".into(),
                sha256: "a".repeat(64),
            }],
            lease_id: None,
            lease_generation: None,
            budget: HandoffBudget::default(),
            context_manifest: ContextManifest {
                artifact_refs: vec!["spec-1".into()],
                compaction_count: 0,
                summary_sha256: None,
            },
            created_at: Utc::now().to_rfc3339(),
            expires_at: (Utc::now() + chrono::Duration::minutes(15)).to_rfc3339(),
            revision: 1,
        }
    }

    #[tokio::test]
    async fn replay_is_returned_before_expiry_and_terminal_state_and_no_row_is_duplicated() {
        let (path, db) = temp_db("factory-agent-runtime-replay").await;
        let session = lead_session(&db).await;
        let mut first = envelope(&session, "key-1", HandoffTask::Plan, "planner");
        let admission = db
            .admit_agent_handoff(&first, Utc::now(), "core")
            .await
            .unwrap();
        assert!(!admission.replayed);
        assert_eq!(admission.receipt.state, HandoffState::Validated);

        // A retry uses a new handoff id and timestamps but the same key and
        // digest. Facts are deliberately stale: the replay must win before
        // expiry, lease or campaign-state checks.
        first.handoff_id = "handoff-retry".into();
        first.created_at = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
        first.expires_at = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
        let replay = db
            .admit_agent_handoff(&first, Utc::now(), "core")
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.receipt.state, HandoffState::Validated);
        let count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM agent_handoffs WHERE campaign_id='campaign-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        let states: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT state FROM handoff_receipts WHERE handoff_id=?1 ORDER BY sequence",
        )
        .bind(&admission.receipt.handoff_id)
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            states.into_iter().map(|(state,)| state).collect::<Vec<_>>(),
            vec!["CREATED".to_string(), "VALIDATED".to_string()]
        );

        let mut changed = first.clone();
        changed.inputs = serde_json::json!({"objective": "different"});
        let conflict = db.admit_agent_handoff(&changed, Utc::now(), "core").await;
        assert!(
            matches!(conflict, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_DUPLICATE"))
        );

        // The unique key is the five-field contract key, not campaign+key.
        let mut route = envelope(&session, "key-1", HandoffTask::Route, "planner");
        route.handoff_id = "handoff-route".into();
        route.correlation_id = "correlation-route".into();
        db.admit_agent_handoff(&route, Utc::now(), "core")
            .await
            .unwrap();

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn transitions_are_forward_only_and_receipted() {
        let (path, db) = temp_db("factory-agent-runtime-transitions").await;
        let session = lead_session(&db).await;
        let handoff = envelope(&session, "key-2", HandoffTask::Plan, "planner");
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        let dispatched = db
            .transition_agent_handoff(
                &handoff.handoff_id,
                HandoffState::Dispatched,
                "core",
                "dispatched",
            )
            .await
            .unwrap();
        assert_eq!(dispatched.state, HandoffState::Dispatched);
        let invalid = db
            .transition_agent_handoff(
                &handoff.handoff_id,
                HandoffState::Validated,
                "core",
                "backwards",
            )
            .await;
        assert!(matches!(invalid, Err(Error::Forbidden(_))));
        let receipts: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM handoff_receipts WHERE handoff_id=?1",
        )
        .bind(&handoff.handoff_id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(receipts, 3);

        let mut cancelled = envelope(&session, "key-cancel", HandoffTask::Plan, "planner");
        cancelled.handoff_id = "handoff-cancel".into();
        cancelled.correlation_id = "correlation-cancel".into();
        db.admit_agent_handoff(&cancelled, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &cancelled.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched",
        )
        .await
        .unwrap();
        let cancelled = db
            .transition_agent_handoff(
                &cancelled.handoff_id,
                HandoffState::Cancelled,
                "core",
                "operator cancelled the campaign",
            )
            .await
            .unwrap();
        assert_eq!(cancelled.state, HandoffState::Cancelled);
        let after_cancel = db
            .transition_agent_handoff(
                &cancelled.handoff_id,
                HandoffState::Running,
                "core",
                "must not resume a cancelled handoff",
            )
            .await;
        assert!(matches!(after_cancel, Err(Error::Forbidden(_))));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_cancellation_is_atomic_and_reports_a_failure() {
        let (path, db) = temp_db("factory-agent-runtime-cancel-atomic").await;
        let session = lead_session(&db).await;
        let handoff = envelope(&session, "cancel-atomic", HandoffTask::Plan, "planner");
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        sqlx::query::query(
            "CREATE TRIGGER test_cancel_abort BEFORE UPDATE ON agent_handoffs
             BEGIN SELECT RAISE(ABORT, 'injected cancellation failure'); END",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .cancel_agent_campaign_runtime("campaign-1", "operator", "operator cancelled")
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Sqlx(_)));
        assert_eq!(
            db.agent_handoff(&handoff.handoff_id).await.unwrap().state,
            HandoffState::Validated
        );
        assert_eq!(
            db.agent_session(&session.session_id).await.unwrap().state,
            "ACTIVE"
        );
        sqlx::query::query("DROP TRIGGER test_cancel_abort")
            .execute(&db.pool)
            .await
            .unwrap();
        let cancelled = db
            .cancel_agent_campaign_runtime("campaign-1", "operator", "operator cancelled")
            .await
            .unwrap();
        assert!(cancelled >= 1);
        assert_eq!(
            db.agent_handoff(&handoff.handoff_id).await.unwrap().state,
            HandoffState::Cancelled
        );
        assert_eq!(
            db.agent_session(&session.session_id).await.unwrap().state,
            "CANCELLED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn cancelling_a_writer_handoff_fences_its_lease_and_session() {
        let (path, db) = temp_db("factory-agent-runtime-cancel-handoff").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let paths = vec!["native/src".to_string()];
        let lease = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await
            .unwrap();
        let mut handoff = envelope(
            &lead,
            "cancel-writer",
            HandoffTask::Implement,
            "implementer",
        );
        handoff.to_session_id = Some(implementer.session_id.clone());
        handoff.lease_id = Some(lease.lease_id.clone());
        handoff.lease_generation = Some(lease.generation);
        handoff.constraints.work_unit_id = Some("unit-1".into());
        handoff.constraints.spec_revision = Some(1);
        handoff.constraints.work_graph_revision = Some(1);
        handoff.constraints.read_only = false;
        handoff.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "implementer",
            crate::agent_roles::ToolPack::Implementation,
            1,
        );
        handoff.expected_schema = "factory.change_set.v1".into();
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        sqlx::query::query(
            "CREATE TRIGGER test_cancel_handoff_abort BEFORE UPDATE ON agent_leases
             BEGIN SELECT RAISE(ABORT, 'injected handoff cancellation failure'); END",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .cancel_agent_handoff(
                "campaign-1",
                &handoff.handoff_id,
                "operator",
                "cancel the writer",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Sqlx(_)));
        assert_eq!(
            db.agent_handoff(&handoff.handoff_id).await.unwrap().state,
            HandoffState::Validated
        );
        assert_eq!(
            db.agent_lease(&lease.lease_id).await.unwrap().state,
            "ACTIVE"
        );
        assert_eq!(
            db.agent_session(&implementer.session_id)
                .await
                .unwrap()
                .state,
            "ACTIVE"
        );
        sqlx::query::query("DROP TRIGGER test_cancel_handoff_abort")
            .execute(&db.pool)
            .await
            .unwrap();
        db.cancel_agent_handoff(
            "campaign-1",
            &handoff.handoff_id,
            "operator",
            "cancel the writer",
        )
        .await
        .unwrap();
        assert_eq!(
            db.agent_handoff(&handoff.handoff_id).await.unwrap().state,
            HandoffState::Cancelled
        );
        assert_eq!(
            db.agent_lease(&lease.lease_id).await.unwrap().state,
            "FENCED"
        );
        assert_eq!(
            db.agent_session(&implementer.session_id)
                .await
                .unwrap()
                .state,
            "CANCELLED"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn one_active_writer_per_work_unit_and_verdicts_require_a_session() {
        let (path, db) = temp_db("factory-agent-runtime-lease").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let paths = vec!["native/src".to_string()];
        let lease = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await
            .unwrap();
        assert_eq!(lease.generation, 1);
        let duplicate = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await;
        assert!(duplicate.is_err());
        let renewed = db
            .renew_agent_lease(&lease.lease_id, lease.generation, 300)
            .await
            .unwrap();
        assert_eq!(renewed.generation, lease.generation);
        assert!(renewed.expires_at > lease.expires_at);
        let released = db
            .release_agent_lease(&lease.lease_id, "owner")
            .await
            .unwrap();
        assert_eq!(released.state, "RELEASED");

        let verdict = db
            .record_role_verdict(
                "handoff-missing",
                "implementer",
                &implementer.session_id,
                "factory.change_set.v1",
                "{}",
                "VALID",
                "",
            )
            .await;
        assert!(verdict.is_err(), "a verdict requires a durable handoff");
        let _ = lead;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn supervision_records_and_role_usage_are_durable() {
        let (path, db) = temp_db("factory-agent-runtime-supervision").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "operation_manager",
            "identity-supervisor",
            "principal-supervisor",
            "owner",
        )
        .await
        .unwrap();
        let supervisor = db
            .open_agent_session(NewAgentSession {
                campaign_id: &lead.campaign_id,
                operation_id: &lead.operation_id,
                role: "operation_manager",
                identity_id: "identity-supervisor",
                principal_id: "principal-supervisor",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "SUPERVISION",
                provider: "fake-supervisor",
                model: "supervisor-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        use crate::agent_runtime::supervisor::{
            InterventionDecision, InterventionProposal, SupervisionCategory, SupervisionEvidence,
            SupervisionFinding, SupervisionSeverity, SupervisionTrigger, SupervisorEvent,
            SupervisorModelOutput,
        };
        let evidence = vec![SupervisionEvidence {
            r#ref: "handoff-1".into(),
            sha256: "a".repeat(64),
        }];
        let _policy = AgentSupervisorPolicy {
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
        };
        let now = Utc::now();
        let mut event = SupervisorEvent::new(SupervisionTrigger::RepeatedRepair);
        event.campaign_id = "campaign-1".into();
        event.operation_id = "operation-1".into();
        event.supervisor_session_id = supervisor.session_id.clone();
        event.repeated_repairs = 2;
        event.dedupe_key = "repair:same-root".into();
        let output = SupervisorModelOutput {
            finding: SupervisionFinding {
                schema: crate::agent_runtime::supervisor::SUPERVISION_FINDING_SCHEMA.into(),
                finding_id: "finding-1".into(),
                campaign_id: "campaign-1".into(),
                operation_id: "operation-1".into(),
                supervisor_session_id: supervisor.session_id.clone(),
                trigger: SupervisionTrigger::RepeatedRepair,
                category: SupervisionCategory::Loop,
                severity: SupervisionSeverity::Warning,
                summary: "same repair repeated".into(),
                evidence_refs: evidence.clone(),
                observed_metrics: serde_json::json!({"repeatedRepairs": 2}),
                hypothesis: "wrong direction".into(),
                confidence: 80,
                proposed_intervention_id: Some("proposal-1".into()),
                created_at: now.to_rfc3339(),
            },
            proposal: Some(InterventionProposal {
                schema: crate::agent_runtime::supervisor::INTERVENTION_PROPOSAL_SCHEMA.into(),
                proposal_id: "proposal-1".into(),
                finding_id: "finding-1".into(),
                decision: InterventionDecision::Replan,
                target_role: "planner".into(),
                reason: "replan".into(),
                expected_effect: "new graph".into(),
                risk: RiskClass::R1,
                requires_owner: false,
                evidence_refs: evidence,
                expires_at: (now + chrono::Duration::minutes(5)).to_rfc3339(),
                idempotency_key: "proposal-key-1".into(),
                created_at: now.to_rfc3339(),
            }),
        };
        db.record_supervisor_assessment(&event, &output, "core", now)
            .await
            .unwrap();
        let owner_required = db
            .record_supervision_decision(
                crate::agent_runtime::supervisor::SupervisorDecisionActor::Core,
                "proposal-1",
                "core may not decide PROPOSAL_ONLY",
                now,
            )
            .await
            .unwrap();
        assert_eq!(
            owner_required.disposition,
            crate::agent_runtime::supervisor::SupervisionDisposition::OwnerRequired
        );
        let state: String = sqlx::query_scalar::query_scalar(
            "SELECT state FROM intervention_proposals WHERE proposal_id='proposal-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state, "OWNER_REQUIRED");
        let owner = db
            .record_supervision_decision(
                crate::agent_runtime::supervisor::SupervisorDecisionActor::Owner,
                "proposal-1",
                "owner decides after the wait state",
                now,
            )
            .await
            .unwrap();
        assert_eq!(
            owner.disposition,
            crate::agent_runtime::supervisor::SupervisionDisposition::Applied
        );
        let final_state: String = sqlx::query_scalar::query_scalar(
            "SELECT state FROM intervention_proposals WHERE proposal_id='proposal-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(final_state, "APPLIED");
        let (stored_reason, decision_json): (String, String) = sqlx::query_as::query_as(
            "SELECT reason,decision_json FROM supervision_decisions
             WHERE proposal_id='proposal-1' AND disposition='APPLIED'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(stored_reason, "owner decides after the wait state");
        assert!(decision_json.contains("owner decides after the wait state"));
        let second = db
            .record_supervision_decision(
                crate::agent_runtime::supervisor::SupervisorDecisionActor::Owner,
                "proposal-1",
                "second final decision",
                now,
            )
            .await;
        assert!(matches!(second, Err(Error::Conflict(_))));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn handoff_facts_are_loaded_from_core_and_forgeries_are_rejected() {
        let (path, db) = temp_db("factory-agent-runtime-forged-facts").await;
        let lead = lead_session(&db).await;
        let handoff = envelope(&lead, "key-forged", HandoffTask::Plan, "planner");

        let mut wrong_operation = handoff.clone();
        wrong_operation.operation_id = "operation-other".into();
        let error = db
            .admit_agent_handoff(&wrong_operation, Utc::now(), "core")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_CANCELLED"))
        );

        let mut wrong_risk = handoff.clone();
        wrong_risk.constraints.risk = RiskClass::R0;
        let error = db
            .admit_agent_handoff(&wrong_risk, Utc::now(), "core")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_SCOPE_VIOLATION"))
        );

        let mut wrong_path = handoff.clone();
        wrong_path.constraints.allowed_paths = vec!["docs".into()];
        let error = db
            .admit_agent_handoff(&wrong_path, Utc::now(), "core")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_SCOPE_VIOLATION"))
        );

        let mut wrong_session = handoff.clone();
        wrong_session.from_session_id = "missing-session".into();
        let error = db
            .admit_agent_handoff(&wrong_session, Utc::now(), "core")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_SESSION_MISMATCH") || detail.contains("HANDOFF_CANCELLED"))
        );

        // A forged write lease cannot be supplied by the envelope: Core loads
        // the lease row and finds none.
        db.seed_agent_role_route_fixture("implementer", "fake-implementer", "implementer-model")
            .await
            .unwrap();
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut write = envelope(
            &lead,
            "key-forged-lease",
            HandoffTask::Implement,
            "implementer",
        );
        write.constraints.read_only = false;
        write.constraints.work_unit_id = Some("unit-1".into());
        write.constraints.work_graph_revision = Some(1);
        write.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "implementer",
            crate::agent_roles::ToolPack::Implementation,
            1,
        );
        write.lease_id = Some("forged-lease".into());
        write.lease_generation = Some(1);
        write.to_session_id = Some(implementer.session_id.clone());
        let error = db.admit_agent_handoff(&write, Utc::now(), "core").await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_LEASE_INVALID"))
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn completion_requires_a_matching_valid_verdict() {
        let (path, db) = temp_db("factory-agent-runtime-verdict").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal("planner", "identity-planner", "principal-planner", "owner")
            .await
            .unwrap();
        let planner = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "planner",
                identity_id: "identity-planner",
                principal_id: "principal-planner",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "PLANNING",
                provider: "fake-planner",
                model: "planner-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut handoff = envelope(&lead, "key-verdict", HandoffTask::Plan, "planner");
        handoff.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let error = db
            .transition_agent_handoff(&handoff.handoff_id, HandoffState::Completed, "core", "")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_VERDICT_REQUIRED"))
        );

        let graph = r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src"],"acceptance":["passes"]}],"assumptions":[],"risks":[]}"#;
        let crossed = db
            .record_role_verdict(
                &handoff.handoff_id,
                "triage",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(matches!(crossed, Err(Error::Forbidden(_))));
        let crossed_schema = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.spec_draft.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(matches!(crossed_schema, Err(Error::Forbidden(_))));
        let invalid_output = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                "{}",
                "VALID",
                "",
            )
            .await;
        assert!(
            matches!(invalid_output, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_OUTPUT_INVALID"))
        );

        let forbidden_graph = r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src/secret"],"acceptance":["passes"]}],"assumptions":[],"risks":[]}"#;
        let mut forbidden_handoff = envelope(&lead, "key-forbidden", HandoffTask::Plan, "planner");
        forbidden_handoff.handoff_id = "handoff-forbidden".into();
        forbidden_handoff.correlation_id = "correlation-forbidden".into();
        forbidden_handoff.constraints.allowed_paths = Vec::new();
        forbidden_handoff.constraints.forbidden_paths =
            vec!["native/src/secret".into(), "native/secret".into()];
        forbidden_handoff.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&forbidden_handoff, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&forbidden_handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let forbidden_output = db
            .record_role_verdict(
                &forbidden_handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                forbidden_graph,
                "VALID",
                "",
            )
            .await;
        assert!(
            matches!(forbidden_output, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_OUTPUT_INVALID"))
        );

        let rejected = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "REJECTED",
                "rejected by Core",
            )
            .await
            .unwrap();
        assert_eq!(rejected.validation, "REJECTED");
        assert!(
            sqlx::query::query("UPDATE role_verdicts SET validation='VALID'")
                .execute(&db.pool)
                .await
                .is_err()
        );
        let error = db
            .transition_agent_handoff(&handoff.handoff_id, HandoffState::Completed, "core", "")
            .await;
        assert!(matches!(error, Err(Error::Forbidden(_))));

        let valid = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(valid.is_err(), "a handoff has one verdict");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn role_verdict_rejects_cancelled_handoffs_and_is_idempotent_under_lock() {
        let (path, db) = temp_db("factory-agent-runtime-verdict-atomic").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal("planner", "identity-planner", "principal-planner", "owner")
            .await
            .unwrap();
        let planner = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "planner",
                identity_id: "identity-planner",
                principal_id: "principal-planner",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "PLANNING",
                provider: "fake-planner",
                model: "planner-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut handoff = envelope(&lead, "key-verdict-atomic", HandoffTask::Plan, "planner");
        handoff.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let graph = r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src"],"acceptance":["passes"]}],"assumptions":[],"risks":[],"reviewPlan":{"requiredSpecializations":[{"specialization":"functional","rationale":"behavior","evidenceRefs":["spec:1"]},{"specialization":"architecture","rationale":"boundaries","evidenceRefs":["spec:1"]},{"specialization":"code_quality","rationale":"maintainability","evidenceRefs":["spec:1"]},{"specialization":"security","rationale":"security","evidenceRefs":["spec:1"]},{"specialization":"testing","rationale":"tests","evidenceRefs":["spec:1"]},{"specialization":"operability","rationale":"runtime","evidenceRefs":["spec:1"]}],"requestedMode":"INDEPENDENT"}}"#;
        let first = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await
            .unwrap();
        let replay = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(matches!(replay, Err(Error::Conflict(_))), "{replay:?}");
        assert_eq!(first.validation, "VALID");
        let verdict_count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM role_verdicts WHERE handoff_id=?1",
        )
        .bind(&handoff.handoff_id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(verdict_count, 1);
        let duplicate = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                "{}",
                "VALID",
                "",
            )
            .await;
        assert!(matches!(duplicate, Err(Error::Conflict(_))));

        let mut cancelled = envelope(&lead, "key-verdict-cancelled", HandoffTask::Plan, "planner");
        cancelled.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&cancelled, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&cancelled.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        db.cancel_agent_campaign_runtime("campaign-1", "owner", "owner cancelled")
            .await
            .unwrap();
        let rejected = db
            .record_role_verdict(
                &cancelled.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(matches!(rejected, Err(Error::Conflict(_))), "{rejected:?}");
        assert!(
            db.role_verdict(&cancelled.handoff_id).await.is_err(),
            "no VALID verdict may be recorded after cancellation"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn lease_identity_ttl_renewal_and_reaper_are_enforced() {
        let (path, db) = temp_db("factory-agent-runtime-lease-identity").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let forged_session = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-lead",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await;
        assert!(matches!(forged_session, Err(Error::Forbidden(_))));
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let paths = vec!["native/src".into()];
        let zero_ttl = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 0,
                actor: "owner",
            })
            .await;
        assert!(zero_ttl.is_err());
        let forbidden_path = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &["native/secret".into()],
                ttl_secs: 300,
                actor: "owner",
            })
            .await;
        assert!(matches!(forbidden_path, Err(Error::Forbidden(_))));
        let wrong_principal = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-lead",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await;
        assert!(matches!(wrong_principal, Err(Error::Forbidden(_))));
        let wrong_campaign = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-other",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await;
        assert!(wrong_campaign.is_err());
        let lease = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await
            .unwrap();
        let binding = lease.binding();
        assert_eq!(binding.campaign_id, "campaign-1");
        assert_eq!(binding.work_unit_id, "unit-1");
        assert_eq!(binding.principal_id, "principal-implementer");
        assert!(!binding.expires_at.is_empty());
        let renewed = db
            .renew_agent_lease(&lease.lease_id, lease.generation, 300)
            .await
            .unwrap();
        assert_eq!(renewed.generation, lease.generation);
        let renewed_again = db
            .renew_agent_lease(&lease.lease_id, lease.generation, 300)
            .await
            .unwrap();
        assert_eq!(renewed_again.generation, lease.generation);
        let no_actor = db.release_agent_lease(&lease.lease_id, "").await;
        assert!(no_actor.is_err());
        db.release_agent_lease(&lease.lease_id, "owner")
            .await
            .unwrap();

        let expiring = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-2",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 1,
                actor: "owner",
            })
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_leases SET expires_at='2000-01-01T00:00:00Z' WHERE lease_id=?1",
        )
        .bind(&expiring.lease_id)
        .execute(&db.pool)
        .await
        .unwrap();
        assert_eq!(db.expire_agent_leases(Utc::now()).await.unwrap(), 1);
        assert_eq!(
            db.agent_lease(&expiring.lease_id).await.unwrap().state,
            "EXPIRED"
        );
        let _ = lead;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn role_usage_verdicts_and_findings_are_append_only() {
        let (path, db) = temp_db("factory-agent-runtime-append-only").await;
        let lead = lead_session(&db).await;
        db.record_role_usage(NewRoleUsage {
            role: "lead",
            session_id: Some(&lead.session_id),
            handoff_id: None,
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            route_revision: 1,
            provider: "fake",
            model: "lead-model",
            purpose: "route",
            input_tokens: 1,
            output_tokens: 1,
            cost_micros: 0,
            latency_ms: 1,
            usage_known: true,
            outcome: "COMPLETED",
            metadata: &crate::agent_runtime::RoleExecutionMetadata::default(),
        })
        .await
        .unwrap();
        assert!(
            sqlx::query::query("UPDATE role_usage SET outcome='mutated'")
                .execute(&db.pool)
                .await
                .is_err()
        );
        assert!(
            sqlx::query::query("DELETE FROM role_usage")
                .execute(&db.pool)
                .await
                .is_err()
        );
        let handoff = envelope(&lead, "key-immutable", HandoffTask::Plan, "planner");
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        for mutation in [
            "UPDATE agent_handoffs SET request_digest=lower(hex(randomblob(32)))",
            "UPDATE agent_handoffs SET envelope_json='{}'",
            "UPDATE agent_handoffs SET from_role='triage'",
            "UPDATE agent_handoffs SET to_role='spec_manager'",
        ] {
            assert!(
                sqlx::query::query(mutation)
                    .execute(&db.pool)
                    .await
                    .is_err(),
                "{mutation}"
            );
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn supervisor_limits_and_owner_requirement_survive_a_reload() {
        use crate::agent_runtime::supervisor::{
            InterventionDecision, InterventionProposal, SupervisionCategory, SupervisionEvidence,
            SupervisionFinding, SupervisionSeverity, SupervisionTrigger, SupervisorDecisionActor,
            SupervisorEvent, SupervisorModelOutput,
        };
        let (path, db) = temp_db("factory-agent-runtime-supervisor-durable").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "operation_manager",
            "identity-supervisor",
            "principal-supervisor",
            "owner",
        )
        .await
        .unwrap();
        let supervisor = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "operation_manager",
                identity_id: "identity-supervisor",
                principal_id: "principal-supervisor",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "SUPERVISION",
                provider: "fake-supervisor",
                model: "supervisor-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let policy = AgentSupervisorPolicy {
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
            cooldown_seconds: 300,
            escalate_to_owner: true,
        };
        let now = Utc::now();
        let evidence = vec![SupervisionEvidence {
            r#ref: "handoff-1".into(),
            sha256: "a".repeat(64),
        }];
        let output = SupervisorModelOutput {
            finding: SupervisionFinding {
                schema: crate::agent_runtime::supervisor::SUPERVISION_FINDING_SCHEMA.into(),
                finding_id: "finding-durable".into(),
                campaign_id: "campaign-1".into(),
                operation_id: "operation-1".into(),
                supervisor_session_id: supervisor.session_id.clone(),
                trigger: SupervisionTrigger::RepeatedRepair,
                category: SupervisionCategory::Loop,
                severity: SupervisionSeverity::Warning,
                summary: "same repair repeated".into(),
                evidence_refs: evidence.clone(),
                observed_metrics: serde_json::json!({"repeatedRepairs": 2}),
                hypothesis: "wrong direction".into(),
                confidence: 80,
                proposed_intervention_id: Some("proposal-durable".into()),
                created_at: now.to_rfc3339(),
            },
            proposal: Some(InterventionProposal {
                schema: crate::agent_runtime::supervisor::INTERVENTION_PROPOSAL_SCHEMA.into(),
                proposal_id: "proposal-durable".into(),
                finding_id: "finding-durable".into(),
                decision: InterventionDecision::Replan,
                target_role: "planner".into(),
                reason: "replan".into(),
                expected_effect: "new graph".into(),
                risk: RiskClass::R1,
                requires_owner: false,
                evidence_refs: evidence,
                expires_at: (now + chrono::Duration::minutes(5)).to_rfc3339(),
                idempotency_key: "proposal-durable-key".into(),
                created_at: now.to_rfc3339(),
            }),
        };
        let mut event = SupervisorEvent::new(SupervisionTrigger::RepeatedRepair);
        event.campaign_id = "campaign-1".into();
        event.operation_id = "operation-1".into();
        event.supervisor_session_id = supervisor.session_id.clone();
        event.repeated_repairs = 2;
        event.dedupe_key = "repair:durable".into();
        db.record_supervisor_assessment(&event, &output, "core", now)
            .await
            .unwrap();
        assert!(
            sqlx::query::query("UPDATE supervision_findings SET summary='mutated'")
                .execute(&db.pool)
                .await
                .is_err()
        );
        assert!(
            sqlx::query::query("UPDATE intervention_proposals SET reason='mutated'")
                .execute(&db.pool)
                .await
                .is_err()
        );
        let stored_owner: i64 = sqlx::query_scalar::query_scalar(
            "SELECT requires_owner FROM intervention_proposals WHERE proposal_id='proposal-durable'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(stored_owner, 1, "PROPOSAL_ONLY derives owner-required");
        let policy_view = db.agent_supervisor_policy_view().await.unwrap();
        let current_revision = policy_view.revision;
        let stored_revision: i64 = sqlx::query_scalar::query_scalar(
            "SELECT policy_revision FROM intervention_proposals WHERE proposal_id='proposal-durable'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(i64::from(current_revision), stored_revision);

        let duplicate = db
            .record_supervisor_assessment(&event, &output, "core", now)
            .await;
        assert!(
            matches!(duplicate, Err(Error::Forbidden(_))),
            "{duplicate:?}"
        );

        let mut forged = output.proposal.clone().unwrap();
        forged.proposal_id = "proposal-forged".into();
        forged.idempotency_key = "proposal-forged-key".into();
        forged.requires_owner = false;
        let forged_json = serde_json::to_string(&forged).unwrap();
        sqlx::query::query(
            "INSERT INTO intervention_proposals
             (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
              expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
              proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at,
              policy_revision)
             VALUES ('proposal-forged','finding-durable','campaign-1','operation-1',
                     'REPLAN','planner','replan','new graph','R1',0,'[]',?1,?2,'PENDING',
                     'proposal-forged-key',?3,?4,?4,?5)",
        )
        .bind(&forged_json)
        .bind("f".repeat(64))
        .bind((now + chrono::Duration::minutes(5)).to_rfc3339())
        .bind(now.to_rfc3339())
        .bind(i64::from(current_revision))
        .execute(&db.pool)
        .await
        .unwrap();
        let inconsistent = db
            .record_supervision_decision(
                SupervisorDecisionActor::Owner,
                "proposal-forged",
                "forged owner flag must not decide",
                now,
            )
            .await;
        assert!(
            matches!(inconsistent, Err(Error::Forbidden(ref detail)) if detail.contains("SUPERVISOR_PROPOSAL_INCONSISTENT"))
        );

        let mut stale = output.proposal.clone().unwrap();
        stale.proposal_id = "proposal-stale".into();
        stale.idempotency_key = "proposal-stale-key".into();
        stale.requires_owner = true;
        let stale_json = serde_json::to_string(&stale).unwrap();
        let stale_revision = if current_revision == 1 { 2 } else { 1 };
        sqlx::query::query(
            "INSERT INTO intervention_proposals
             (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
              expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
              proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at,
              policy_revision)
             VALUES ('proposal-stale','finding-durable','campaign-1','operation-1',
                     'REPLAN','planner','replan','new graph','R1',1,'[]',?1,?2,'PENDING',
                     'proposal-stale-key',?3,?4,?4,?5)",
        )
        .bind(&stale_json)
        .bind("e".repeat(64))
        .bind((now + chrono::Duration::minutes(5)).to_rfc3339())
        .bind(now.to_rfc3339())
        .bind(i64::from(stale_revision))
        .execute(&db.pool)
        .await
        .unwrap();
        let stale_decision = db
            .record_supervision_decision(
                SupervisorDecisionActor::Owner,
                "proposal-stale",
                "stale policy proposal",
                now,
            )
            .await
            .unwrap();
        assert_eq!(
            stale_decision.disposition,
            crate::agent_runtime::supervisor::SupervisionDisposition::Expired
        );
        let stale_state: String = sqlx::query_scalar::query_scalar(
            "SELECT state FROM intervention_proposals WHERE proposal_id='proposal-stale'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(stale_state, "EXPIRED");

        let applied = db
            .record_supervision_decision(
                SupervisorDecisionActor::Owner,
                "proposal-durable",
                "owner approves replan",
                now,
            )
            .await
            .unwrap();
        assert_eq!(
            applied.disposition,
            crate::agent_runtime::supervisor::SupervisionDisposition::Applied
        );
        let second = db
            .record_supervision_decision(
                SupervisorDecisionActor::Owner,
                "proposal-durable",
                "second decision",
                now,
            )
            .await;
        assert!(matches!(second, Err(Error::Conflict(_))));

        let mut cooldown_policy = policy.clone();
        cooldown_policy.cooldown_seconds = 300;
        db.seed_agent_supervisor_policy_fixture(&cooldown_policy)
            .await
            .unwrap();
        let mut next = event.clone();
        next.dedupe_key = "repair:next".into();
        let mut next_output = output.clone();
        next_output.finding.finding_id = "finding-next".into();
        next_output.finding.created_at = (now + chrono::Duration::seconds(1)).to_rfc3339();
        next_output.proposal.as_mut().unwrap().proposal_id = "proposal-next".into();
        next_output.proposal.as_mut().unwrap().finding_id = "finding-next".into();
        next_output.proposal.as_mut().unwrap().idempotency_key = "proposal-next-key".into();
        let cooldown = db
            .record_supervisor_assessment(
                &next,
                &next_output,
                "core",
                now + chrono::Duration::seconds(1),
            )
            .await;
        assert!(matches!(cooldown, Err(Error::Forbidden(_))), "{cooldown:?}");
        let _ = lead;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn per_role_frozen_tool_packs_admit_each_specialist_role() {
        let (path, db) = temp_db("factory-agent-runtime-role-packs").await;
        let lead = lead_session(&db).await;
        let mut triage = envelope(&lead, "key-triage", HandoffTask::Triage, "triage");
        triage.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "triage",
            crate::agent_roles::ToolPack::Intake,
            1,
        );
        db.admit_agent_handoff(&triage, Utc::now(), "core")
            .await
            .unwrap();
        let mut wrong_pack = envelope(&lead, "key-triage-wrong", HandoffTask::Triage, "triage");
        wrong_pack.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "planner",
            crate::agent_roles::ToolPack::Planning,
            1,
        );
        let error = db
            .admit_agent_handoff(&wrong_pack, Utc::now(), "core")
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_SCOPE_VIOLATION")),
            "{error:?}"
        );

        let planner = envelope(&lead, "key-plan", HandoffTask::Plan, "planner");
        db.admit_agent_handoff(&planner, Utc::now(), "core")
            .await
            .unwrap();

        let mut spec = envelope(&lead, "key-spec", HandoffTask::Specify, "spec_manager");
        spec.constraints.work_graph_revision = Some(1);
        spec.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "spec_manager",
            crate::agent_roles::ToolPack::Spec,
            1,
        );
        db.admit_agent_handoff(&spec, Utc::now(), "core")
            .await
            .unwrap();

        let mut review = envelope(&lead, "key-review", HandoffTask::Review, "reviewer");
        review.constraints.candidate_sha = Some("a".repeat(40));
        review.constraints.work_graph_revision = Some(1);
        review.constraints.reviewer_role = Some("FUNCTIONAL".into());
        review.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "reviewer",
            crate::agent_roles::ToolPack::Review,
            1,
        );
        db.admit_agent_handoff(&review, Utc::now(), "core")
            .await
            .unwrap();

        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let paths = vec!["native/src".into()];
        let lease = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-role-pack",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
                actor: "owner",
            })
            .await
            .unwrap();
        let mut write = envelope(&lead, "key-write", HandoffTask::Implement, "implementer");
        write.constraints.read_only = false;
        write.constraints.work_unit_id = Some("unit-role-pack".into());
        write.constraints.work_graph_revision = Some(1);
        write.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "implementer",
            crate::agent_roles::ToolPack::Implementation,
            1,
        );
        write.lease_id = Some(lease.lease_id.clone());
        write.lease_generation = Some(lease.generation);
        write.to_session_id = Some(implementer.session_id.clone());
        db.admit_agent_handoff(&write, Utc::now(), "core")
            .await
            .unwrap();

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn target_session_principal_must_be_the_provisioned_principal() {
        let (path, db) = temp_db("factory-agent-runtime-target-principal").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal("planner", "identity-planner", "principal-planner", "owner")
            .await
            .unwrap();
        let planner = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "planner",
                identity_id: "identity-planner",
                principal_id: "principal-planner",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "PLANNING",
                provider: "fake-planner",
                model: "planner-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_sessions SET principal_id='principal-forged' WHERE session_id=?1",
        )
        .bind(&planner.session_id)
        .execute(&db.pool)
        .await
        .unwrap();
        let mut handoff = envelope(&lead, "key-target-principal", HandoffTask::Plan, "planner");
        handoff.to_session_id = Some(planner.session_id.clone());
        let error = db.admit_agent_handoff(&handoff, Utc::now(), "core").await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("target session principal"))
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn verdict_output_byte_bound_is_enforced() {
        let (path, db) = temp_db("factory-agent-runtime-output-bound").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal("planner", "identity-planner", "principal-planner", "owner")
            .await
            .unwrap();
        let planner = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "planner",
                identity_id: "identity-planner",
                principal_id: "principal-planner",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "PLANNING",
                provider: "fake-planner",
                model: "planner-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut handoff = envelope(&lead, "key-output-bound", HandoffTask::Plan, "planner");
        handoff.constraints.max_output_bytes = 10;
        handoff.to_session_id = Some(planner.session_id.clone());
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let graph = r#"{"units":[{"id":"unit-1","title":"change","objective":"apply","dependsOn":[],"paths":["native/src"],"acceptance":["passes"]}],"assumptions":[],"risks":[]}"#;
        let error = db
            .record_role_verdict(
                &handoff.handoff_id,
                "planner",
                &planner.session_id,
                "factory.work_graph.v1",
                graph,
                "VALID",
                "",
            )
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_BYTES_EXCEEDED"))
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn triage_verdict_uses_durable_core_routing_facts() {
        let (path, db) = temp_db("factory-agent-runtime-triage-verdict").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal("triage", "identity-triage", "principal-triage", "owner")
            .await
            .unwrap();
        let triage = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "triage",
                identity_id: "identity-triage",
                principal_id: "principal-triage",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "INTAKE",
                provider: "fake-triage",
                model: "triage-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let triage_json = serde_json::to_string(&crate::agentic::AgenticTriageModel {
            request_kind: crate::agentic::RequestKind::Change,
            route: crate::agentic::ChangeRoute::FormalSpec,
            assurance: Assurance::Elevated,
            stack: crate::agentic::StackProfile::default(),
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
        .unwrap();
        let mut handoff = envelope(&lead, "key-triage-verdict", HandoffTask::Triage, "triage");
        handoff.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "triage",
            crate::agent_roles::ToolPack::Intake,
            1,
        );
        handoff.to_session_id = Some(triage.session_id.clone());
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        db.freeze_agent_session_metadata(
            &triage.session_id,
            &crate::agent_runtime::RoleExecutionMetadata {
                role_definition_revision: 1,
                route_revision: 1,
                prompt_bundle_revision: "test-rev".into(),
                prompt_bundle_sha256: "a".repeat(64),
                skill_revisions: vec!["skill@rev".into()],
                skill_hashes: vec!["b".repeat(64)],
                schema_id: "factory.triage_decision.v1".into(),
                schema_sha256: "c".repeat(64),
                reviewer_mode: None,
                reviewer_specialization: None,
            },
        )
        .await
        .unwrap();
        let verdict = db
            .record_role_verdict(
                &handoff.handoff_id,
                "triage",
                &triage.session_id,
                "factory.triage_decision.v1",
                &triage_json,
                "VALID",
                "",
            )
            .await
            .unwrap();
        assert_eq!(verdict.schema_id, "factory.triage_decision.v1");
        assert_eq!(verdict.prompt_bundle_revision, "test-rev");
        assert_eq!(verdict.prompt_bundle_sha256, "a".repeat(64));
        assert_eq!(verdict.skill_revisions, vec!["skill@rev".to_string()]);
        assert_eq!(verdict.schema_sha256, "c".repeat(64));
        db.transition_agent_handoff(&handoff.handoff_id, HandoffState::Completed, "core", "")
            .await
            .unwrap();

        sqlx::query::query("DELETE FROM agent_routing_facts WHERE campaign_id='campaign-1'")
            .execute(&db.pool)
            .await
            .unwrap();
        let mut missing = envelope(&lead, "key-triage-no-facts", HandoffTask::Triage, "triage");
        missing.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "triage",
            crate::agent_roles::ToolPack::Intake,
            1,
        );
        missing.to_session_id = Some(triage.session_id.clone());
        db.admit_agent_handoff(&missing, Utc::now(), "core")
            .await
            .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&missing.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let error = db
            .record_role_verdict(
                &missing.handoff_id,
                "triage",
                &triage.session_id,
                "factory.triage_decision.v1",
                &triage_json,
                "VALID",
                "",
            )
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_OUTPUT_INVALID"))
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn supervisor_verdict_uses_the_durable_event_trigger() {
        let (path, db) = temp_db("factory-agent-runtime-supervisor-verdict").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "operation_manager",
            "identity-supervisor",
            "principal-supervisor",
            "owner",
        )
        .await
        .unwrap();
        let supervisor = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "operation_manager",
                identity_id: "identity-supervisor",
                principal_id: "principal-supervisor",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "SUPERVISION",
                provider: "fake-supervisor",
                model: "supervisor-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let mut handoff = envelope(
            &lead,
            "key-supervise",
            HandoffTask::Supervise,
            "operation_manager",
        );
        handoff.constraints.tool_pack_revision = crate::agent_roles::tool_pack_revision(
            "operation_manager",
            crate::agent_roles::ToolPack::Supervision,
            1,
        );
        handoff.to_session_id = Some(supervisor.session_id.clone());
        db.admit_agent_handoff(&handoff, Utc::now(), "core")
            .await
            .unwrap();
        db.record_agent_supervision_event(
            &handoff.handoff_id,
            "campaign-1",
            "operation-1",
            &supervisor.session_id,
            "REPEATED_REPAIR",
        )
        .await
        .unwrap();
        for next in [
            HandoffState::Dispatched,
            HandoffState::Accepted,
            HandoffState::Running,
        ] {
            db.transition_agent_handoff(&handoff.handoff_id, next, "core", "")
                .await
                .unwrap();
        }
        let output = |trigger: crate::agent_runtime::supervisor::SupervisionTrigger| {
            let evidence = vec![crate::agent_runtime::supervisor::SupervisionEvidence {
                r#ref: "handoff-1".into(),
                sha256: "a".repeat(64),
            }];
            serde_json::to_string(&crate::agent_runtime::supervisor::SupervisorModelOutput {
                finding: crate::agent_runtime::supervisor::SupervisionFinding {
                    schema: crate::agent_runtime::supervisor::SUPERVISION_FINDING_SCHEMA.into(),
                    finding_id: "finding-verdict".into(),
                    campaign_id: "campaign-1".into(),
                    operation_id: "operation-1".into(),
                    supervisor_session_id: supervisor.session_id.clone(),
                    trigger,
                    category: crate::agent_runtime::supervisor::SupervisionCategory::Loop,
                    severity: crate::agent_runtime::supervisor::SupervisionSeverity::Warning,
                    summary: "same repair repeated".into(),
                    evidence_refs: evidence,
                    observed_metrics: serde_json::json!({"repeatedRepairs": 2}),
                    hypothesis: "wrong direction".into(),
                    confidence: 80,
                    proposed_intervention_id: None,
                    created_at: Utc::now().to_rfc3339(),
                },
                proposal: None,
            })
            .unwrap()
        };
        let durable_event = db
            .agent_supervision_event(&handoff.handoff_id)
            .await
            .unwrap();
        assert_eq!(durable_event.3, "REPEATED_REPAIR");
        let wrong = output(crate::agent_runtime::supervisor::SupervisionTrigger::NoProgress);
        let view = db.agent_supervisor_policy_view().await.unwrap();
        let mut event = crate::agent_runtime::supervisor::SupervisorEvent::new(
            crate::agent_runtime::supervisor::SupervisionTrigger::RepeatedRepair,
        );
        event.campaign_id = "campaign-1".into();
        event.operation_id = "operation-1".into();
        event.supervisor_session_id = supervisor.session_id.clone();
        event.dedupe_key = handoff.idempotency_key.clone();
        let direct = crate::agent_runtime::validate_output_for_schema(
            "factory.supervision_finding.v1",
            &wrong,
            &handoff.constraints.allowed_paths,
            &handoff.constraints.forbidden_paths,
            1,
            None,
            None,
            None,
            Some((&event, &view.effective_policy)),
        );
        assert!(direct.is_err(), "{direct:?}");
        let error = db
            .record_role_verdict(
                &handoff.handoff_id,
                "operation_manager",
                &supervisor.session_id,
                "factory.supervision_finding.v1",
                &wrong,
                "VALID",
                "",
            )
            .await;
        assert!(
            matches!(error, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_OUTPUT_INVALID")),
            "{error:?}"
        );
        let right = output(crate::agent_runtime::supervisor::SupervisionTrigger::RepeatedRepair);
        db.record_role_verdict(
            &handoff.handoff_id,
            "operation_manager",
            &supervisor.session_id,
            "factory.supervision_finding.v1",
            &right,
            "VALID",
            "",
        )
        .await
        .unwrap();
        db.transition_agent_handoff(&handoff.handoff_id, HandoffState::Completed, "core", "")
            .await
            .unwrap();
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_tool_pack_map_must_be_complete_and_match_each_route() {
        let (path, db) = temp_db("factory-agent-runtime-pack-map").await;
        let _lead = lead_session(&db).await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-2','action-1','AUTHORIZED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let map = db.agent_role_pack_fixture_map().await.unwrap();
        let mut incomplete = map.clone();
        incomplete.remove("planner");
        let error = db
            .freeze_agent_campaign_facts(
                "campaign-2",
                RiskClass::R1,
                Assurance::Standard,
                &["native/src".into()],
                &["native/secret".into()],
                &incomplete,
                65_536,
                "owner",
            )
            .await;
        assert!(matches!(error, Err(Error::Invalid(_))), "{error:?}");
        let mut incoherent = map.clone();
        incoherent.insert("planner".into(), "toolpack:v1:planner:PLANNING:99".into());
        let error = db
            .freeze_agent_campaign_facts(
                "campaign-2",
                RiskClass::R1,
                Assurance::Standard,
                &["native/src".into()],
                &["native/secret".into()],
                &incoherent,
                65_536,
                "owner",
            )
            .await;
        assert!(matches!(error, Err(Error::Validation(_))));
        db.freeze_agent_campaign_facts(
            "campaign-2",
            RiskClass::R1,
            Assurance::Standard,
            &["native/src".into()],
            &["native/src/secret".into()],
            &map,
            65_536,
            "owner",
        )
        .await
        .unwrap();
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-2",
                operation_id: "operation-2",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let error = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-2",
                operation_id: "operation-2",
                work_unit_id: "unit-parent",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &["native/src".into()],
                ttl_secs: 300,
                actor: "owner",
            })
            .await;
        assert!(matches!(error, Err(Error::Forbidden(_))));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn topology_preflight_requires_mandatory_lead_and_operation_manager_routes() {
        for (role, expected_code) in [
            ("lead", "LEAD_ROUTE_REQUIRED"),
            ("operation_manager", "ROLE_ROUTE_MISSING"),
        ] {
            let (path, db) = temp_db(&format!("factory-agent-preflight-{role}")).await;
            db.seed_agent_campaign_fixture().await.unwrap();
            let view = db.agent_role_view(role).await.unwrap();
            let route = &view.configured_route;
            let input = crate::agent_roles::AgentRoleRouteInput {
                enabled: false,
                provider: String::new(),
                model: String::new(),
                base_url: String::new(),
                thinking: route.thinking,
                max_input_tokens: route.max_input_tokens,
                max_output_tokens: route.max_output_tokens,
                timeout_seconds: route.timeout_seconds,
                max_retries: route.max_retries,
                max_concurrency: route.max_concurrency,
                fallback_policy: crate::agent_roles::AgentFallbackPolicy::FailClosed,
                fallback: None,
            };
            db.update_agent_role_route(role, view.revision, &input, "owner")
                .await
                .unwrap();
            let error = db
                .freeze_agent_campaign_topology(FreezeAgentCampaign {
                    campaign_id: "campaign-1",
                    operation_id: "campaign-1",
                    required_roles: &["lead", "operation_manager"],
                    strict: true,
                    actor: "owner",
                    max_output_bytes: 65_536,
                })
                .await
                .unwrap_err();
            assert!(
                matches!(error, Error::Forbidden(ref detail) if detail.contains(expected_code)),
                "{role}: {error}"
            );
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn campaign_facts_include_brokered_dependency_candidate_paths() {
        let zero = "0".repeat(64);
        let plan = crate::dependencies::DependencyPlan {
            schema_version: 1,
            planning: crate::planning::DependencyPlan::default(),
            adapter: "cargo".into(),
            ecosystem: "rust".into(),
            acquisition: crate::dependencies::DependencyAcquisition::BrokeredFetch,
            evidence: crate::dependencies::DependencyEvidence {
                lockfile_sha256: zero.clone(),
                vendor_sha256: zero.clone(),
                sbom_ref: "artifacts/sbom.json".into(),
                sbom_sha256: zero.clone(),
                license_report_ref: "artifacts/licenses.json".into(),
                license_report_sha256: zero.clone(),
                advisory_report_ref: "artifacts/advisories.json".into(),
                advisory_report_sha256: zero,
            },
            contract: None,
            lockfile_path: "Cargo.lock".into(),
            vendor_path: "vendor".into(),
        };
        let spec = crate::db::ActionSpec {
            schema_version: 1,
            project_id: "project-1".into(),
            repository: "/repo".into(),
            base_commit: "a".repeat(40),
            objective: "objective".into(),
            objective_sha256: "b".repeat(64),
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            allowed_paths: vec!["src".into()],
            excluded_paths: Vec::new(),
            checks: Vec::new(),
            dependency_plan: Some(plan),
            dependencies_required: true,
            environment_plan_id: None,
            environment_plan_sha256: None,
            environment_spec_sha256: None,
            environment_builder_image: None,
            environment_builder_image_digest: None,
            environment_required: false,
            environment_spec_id: None,
        };
        let mut allowed = vec!["src".into(), "tests".into()];
        extend_allowed_paths_with_dependency_output(&spec, &mut allowed);
        assert_eq!(allowed, vec!["src", "tests", "vendor"]);
        extend_allowed_paths_with_dependency_output(&spec, &mut allowed);
        assert_eq!(allowed, vec!["src", "tests", "vendor"]);
    }
}
