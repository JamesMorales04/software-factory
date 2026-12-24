//! Durable environment plans, Lead reviews, frozen specs, license inventories,
//! build receipts and Campaign bindings.
//!
//! Core owns these records. A model may propose a plan, and a Lead may record a
//! planning review, but only deterministic validation and an exact freeze can
//! produce an executable [`EnvironmentSpec`].

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

use super::{Database, Error, record_event};
use crate::planning::environment::{
    EnvironmentBuildReceipt, EnvironmentPlan, EnvironmentPlanReview, EnvironmentSpec,
    LicenseInventory,
};
use crate::planning::environment::{EnvironmentPlanStatus, EnvironmentSpecStatus};
use crate::planning::identity_facts::{
    BoundIdentityFacts, IDENTITY_FACTS_CONTEXT, IDENTITY_FACTS_SCHEMA_VERSION,
    IdentityFactsChallenge, IdentityFactsRootBinding, IdentityFactsStage, validate_manifest,
};

const MAX_ENVIRONMENT_JSON_BYTES: usize = 4 * 1024 * 1024;

type PlanRow = (
    String,
    String,
    Option<String>,
    i64,
    String,
    String,
    String,
    String,
    String,
);

type SpecRow = (String, String, String, String, String);
type ReviewRow = (
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);
type ModelCallProvenanceRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);
type CampaignRow = (
    String,
    Option<String>,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);
type IdentityFactsReceiptRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredEnvironmentPlan {
    pub row_id: String,
    pub revision: u32,
    pub status: String,
    pub plan_sha256: String,
    pub content_json: String,
    pub created_at: String,
    pub updated_at: String,
    pub plan: EnvironmentPlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredEnvironmentSpec {
    pub row_id: String,
    pub spec_sha256: String,
    pub content_json: String,
    pub frozen_at: String,
    pub created_at: String,
    pub spec: EnvironmentSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignEnvironmentBinding {
    pub campaign_id: String,
    pub request_id: Option<String>,
    pub action_id: String,
    pub spec_id: String,
    pub spec_sha256: String,
    pub plan_sha256: String,
    pub builder_image: String,
    pub builder_image_digest: String,
    pub bound_at: String,
}

/// Durable, immutable identity-facts receipt. The manifest and the complete
/// signed envelope are retained verbatim so a later audit can re-check the
/// exact bytes against the broker bearer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredIdentityFactsReceipt {
    pub nonce: String,
    pub operation_id: String,
    pub runtime_id: String,
    pub plan_sha256: String,
    pub spec_sha256: String,
    pub pin: String,
    pub observed_root: String,
    pub root_binding: IdentityFactsRootBinding,
    pub stage: IdentityFactsStage,
    pub resolution_key: String,
    pub fact_count: u32,
    pub closure_manifest_sha256: String,
    pub manifest_json: String,
    pub envelope_json: String,
    pub signature: String,
    pub created_at: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn validate_json_size(name: &str, content: &str) -> Result<(), Error> {
    if content.len() > MAX_ENVIRONMENT_JSON_BYTES {
        return Err(Error::Validation(format!("{name} exceeds the byte bound")));
    }
    Ok(())
}

fn decode_plan(
    row_id: String,
    revision: i64,
    status: String,
    plan_sha256: String,
    content_json: String,
    created_at: String,
    updated_at: String,
) -> Result<StoredEnvironmentPlan, Error> {
    let plan: EnvironmentPlan = serde_json::from_str(&content_json)
        .map_err(|_| Error::Validation("stored environment plan is not decodable".into()))?;
    if plan.plan_sha256 != plan_sha256 {
        return Err(Error::Validation(
            "stored environment plan hash does not match its column".into(),
        ));
    }
    Ok(StoredEnvironmentPlan {
        row_id,
        revision: u32::try_from(revision)
            .map_err(|_| Error::Invalid("stored environment plan revision"))?,
        status,
        plan_sha256,
        content_json,
        created_at,
        updated_at,
        plan,
    })
}

fn decode_spec(
    row_id: String,
    spec_sha256: String,
    content_json: String,
    frozen_at: String,
    created_at: String,
) -> Result<StoredEnvironmentSpec, Error> {
    let spec: EnvironmentSpec = serde_json::from_str(&content_json)
        .map_err(|_| Error::Validation("stored environment spec is not decodable".into()))?;
    if spec.spec_sha256 != spec_sha256 {
        return Err(Error::Validation(
            "stored environment spec hash does not match its column".into(),
        ));
    }
    Ok(StoredEnvironmentSpec {
        row_id,
        spec_sha256,
        content_json,
        frozen_at,
        created_at,
        spec,
    })
}

impl Database {
    /// Persist one immutable environment plan revision. Repeating the same
    /// content is idempotent; a different payload for the same request revision
    /// is a conflict.
    pub async fn save_environment_plan(
        &self,
        plan: &EnvironmentPlan,
    ) -> Result<StoredEnvironmentPlan, Error> {
        let content_json =
            serde_json::to_string(plan).map_err(|_| Error::Invalid("environment plan encoding"))?;
        validate_json_size("environment plan", &content_json)?;
        if plan.plan_sha256 != plan.compute_sha256() {
            return Err(Error::Validation(
                "environment plan content does not match its hash".into(),
            ));
        }
        let status = match plan.status {
            EnvironmentPlanStatus::Draft => "DRAFT",
            EnvironmentPlanStatus::CoreValidated => "CORE_VALIDATED",
            EnvironmentPlanStatus::LeadApproved => "LEAD_APPROVED",
            EnvironmentPlanStatus::Frozen => "FROZEN",
            EnvironmentPlanStatus::Rejected => "REJECTED",
            EnvironmentPlanStatus::Blocked => "BLOCKED",
        };
        let source = match plan.source {
            crate::planning::environment::EnvironmentPlanSource::ProjectCommitted => {
                "PROJECT_COMMITTED"
            }
            crate::planning::environment::EnvironmentPlanSource::Generated => "GENERATED",
        };
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing: Option<(String, i64, String, String, String, String)> =
            sqlx::query_as::query_as(
                "SELECT id,revision,status,content_json,created_at,updated_at
                 FROM environment_plans WHERE plan_sha256=?1",
            )
            .bind(&plan.plan_sha256)
            .fetch_optional(&mut *transaction)
            .await?;
        if let Some((row_id, revision, stored_status, stored_json, created_at, updated_at)) =
            existing
        {
            transaction.commit().await?;
            if stored_json != content_json {
                return Err(Error::Conflict(
                    "environment plan hash already has different content",
                ));
            }
            return decode_plan(
                row_id,
                revision,
                stored_status,
                plan.plan_sha256.clone(),
                stored_json,
                created_at,
                updated_at,
            );
        }
        let (request_id,): (Option<String>,) =
            sqlx::query_as::query_as("SELECT id FROM intake_requests WHERE id=?1")
                .bind(&plan.request_id)
                .fetch_optional(&mut *transaction)
                .await?
                .map_or((None,), |(id,)| (Some(id),));
        let duplicate: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT plan_sha256 FROM environment_plans
             WHERE request_id=?1 AND revision=?2",
        )
        .bind(&plan.request_id)
        .bind(i64::from(plan.revision))
        .fetch_optional(&mut *transaction)
        .await?;
        if duplicate.is_some() {
            return Err(Error::Conflict(
                "environment plan revision already has different content",
            ));
        }
        let row_id = Uuid::new_v4().to_string();
        sqlx::query::query(
            "INSERT INTO environment_plans
             (id,plan_id,project_id,request_id,action_id,campaign_id,revision,
              base_commit,risk_class,conventions_sha256,plan_sha256,status,source,
              builder_image,builder_image_digest,license_inventory_sha256,
              sbom_sha256,content_json,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
        )
        .bind(&row_id)
        .bind(&plan.plan_id)
        .bind(&plan.project_id)
        .bind(&request_id)
        .bind(&plan.action_id)
        .bind(&plan.campaign_id)
        .bind(i64::from(plan.revision))
        .bind(&plan.base_commit)
        .bind(&plan.risk_class)
        .bind(&plan.conventions_sha256)
        .bind(&plan.plan_sha256)
        .bind(status)
        .bind(source)
        .bind(&plan.builder.image)
        .bind(&plan.builder.digest)
        .bind(&plan.license_inventory_sha256)
        .bind(&plan.license_inventory.sbom_sha256)
        .bind(&content_json)
        .bind(&now)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        decode_plan(
            row_id,
            i64::from(plan.revision),
            status.into(),
            plan.plan_sha256.clone(),
            content_json,
            now.clone(),
            now,
        )
    }

    pub async fn mark_environment_plan_status(
        &self,
        plan_sha256: &str,
        status: EnvironmentPlanStatus,
    ) -> Result<StoredEnvironmentPlan, Error> {
        let status_name = match status {
            EnvironmentPlanStatus::Draft => "DRAFT",
            EnvironmentPlanStatus::CoreValidated => "CORE_VALIDATED",
            EnvironmentPlanStatus::LeadApproved => "LEAD_APPROVED",
            EnvironmentPlanStatus::Frozen => "FROZEN",
            EnvironmentPlanStatus::Rejected => "REJECTED",
            EnvironmentPlanStatus::Blocked => "BLOCKED",
        };
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let row: Option<(String, i64, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT id,revision,status,content_json,created_at,updated_at
                 FROM environment_plans WHERE plan_sha256=?1",
        )
        .bind(plan_sha256)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((row_id, revision, stored_status, content_json, created_at, _)) = row else {
            return Err(Error::NotFound);
        };
        if stored_status == "FROZEN" && status != EnvironmentPlanStatus::Frozen {
            return Err(Error::Conflict("a frozen environment plan is immutable"));
        }
        let mut plan: EnvironmentPlan = serde_json::from_str(&content_json)
            .map_err(|_| Error::Validation("stored environment plan is not decodable".into()))?;
        plan.status = status;
        let content_json = serde_json::to_string(&plan)
            .map_err(|_| Error::Invalid("environment plan encoding"))?;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE environment_plans SET status=?1,content_json=?2,updated_at=?3
             WHERE plan_sha256=?4",
        )
        .bind(status_name)
        .bind(&content_json)
        .bind(&now)
        .bind(plan_sha256)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        decode_plan(
            row_id,
            revision,
            status_name.into(),
            plan_sha256.into(),
            content_json,
            created_at,
            now,
        )
    }

    pub async fn environment_plan_by_sha(
        &self,
        plan_sha256: &str,
    ) -> Result<StoredEnvironmentPlan, Error> {
        let row: Option<PlanRow> = sqlx::query_as::query_as(
            "SELECT id,plan_id,request_id,revision,status,plan_sha256,content_json,created_at,updated_at
             FROM environment_plans WHERE plan_sha256=?1",
        )
        .bind(plan_sha256)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            row_id,
            _plan_id,
            _request_id,
            revision,
            status,
            hash,
            content,
            created,
            updated,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        decode_plan(row_id, revision, status, hash, content, created, updated)
    }

    pub async fn environment_plan(
        &self,
        request_id: &str,
        revision: u32,
    ) -> Result<StoredEnvironmentPlan, Error> {
        let row: Option<PlanRow> = sqlx::query_as::query_as(
            "SELECT id,plan_id,request_id,revision,status,plan_sha256,content_json,created_at,updated_at
             FROM environment_plans WHERE request_id=?1 AND revision=?2",
        )
        .bind(request_id)
        .bind(i64::from(revision))
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            row_id,
            _plan_id,
            _request_id,
            revision,
            status,
            hash,
            content,
            created,
            updated,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        decode_plan(row_id, revision, status, hash, content, created, updated)
    }

    pub async fn latest_environment_plan(
        &self,
        request_id: &str,
    ) -> Result<StoredEnvironmentPlan, Error> {
        let row: Option<PlanRow> = sqlx::query_as::query_as(
            "SELECT id,plan_id,request_id,revision,status,plan_sha256,content_json,created_at,updated_at
             FROM environment_plans WHERE request_id=?1
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            row_id,
            _plan_id,
            _request_id,
            revision,
            status,
            hash,
            content,
            created,
            updated,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        decode_plan(row_id, revision, status, hash, content, created, updated)
    }

    pub async fn environment_plans(
        &self,
        request_id: &str,
    ) -> Result<Vec<StoredEnvironmentPlan>, Error> {
        let rows: Vec<PlanRow> = sqlx::query_as::query_as(
            "SELECT id,plan_id,request_id,revision,status,plan_sha256,content_json,created_at,updated_at
             FROM environment_plans WHERE request_id=?1 ORDER BY revision",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(
                |(
                    row_id,
                    _plan_id,
                    _request_id,
                    revision,
                    status,
                    hash,
                    content,
                    created,
                    updated,
                )| {
                    decode_plan(row_id, revision, status, hash, content, created, updated)
                },
            )
            .collect()
    }

    pub async fn save_environment_plan_review(
        &self,
        review: &EnvironmentPlanReview,
    ) -> Result<EnvironmentPlanReview, Error> {
        let content_json = serde_json::to_string(&review.evidence_refs)
            .map_err(|_| Error::Invalid("environment review evidence encoding"))?;
        let constraints_json = serde_json::to_string(&review.constraints)
            .map_err(|_| Error::Invalid("environment review constraints encoding"))?;
        let model_call_json = serde_json::to_string(&review.model_call)
            .map_err(|_| Error::Invalid("environment review model call encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let plan_row: Option<(String, i64, String)> = sqlx::query_as::query_as(
            "SELECT plan_sha256,revision,content_json FROM environment_plans
             WHERE plan_sha256=?1 AND revision=?2",
        )
        .bind(&review.plan_sha256)
        .bind(i64::from(review.plan_revision))
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((plan_sha256, revision, content)) = plan_row else {
            return Err(Error::NotFound);
        };
        let plan: EnvironmentPlan = serde_json::from_str(&content)
            .map_err(|_| Error::Validation("stored environment plan is not decodable".into()))?;
        review
            .validate_for(&plan, Utc::now())
            .map_err(|error| Error::Validation(error.message))?;
        let call: Option<ModelCallProvenanceRow> = sqlx::query_as::query_as(
            "SELECT role,provider,model,request_sha256,purpose,state,project_id,objective_id
                 FROM model_call_reservations WHERE reservation_id=?1",
        )
        .bind(&review.model_call.reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((role, provider, model, request_sha256, purpose, state, project_id, objective_id)) =
            call
        else {
            return Err(Error::Validation(
                "the Lead environment review has no recorded model call".into(),
            ));
        };
        let expected_lead: Option<(String,)> =
            sqlx::query_as::query_as("SELECT lead_request_id FROM intake_requests WHERE id=?1")
                .bind(&plan.request_id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((expected_lead,)) = expected_lead else {
            return Err(Error::Validation(
                "the environment plan has no intake request to bind the Lead model call".into(),
            ));
        };
        if role != "LEAD"
            || purpose != "lead_environment_review"
            || state != "SETTLED"
            || provider != review.model_call.provider
            || model != review.model_call.model
            || request_sha256 != review.model_call.request_sha256
            || project_id != plan.project_id
            || objective_id != expected_lead
        {
            return Err(Error::Validation(
                "the Lead environment review model call provenance does not match its reservation"
                    .into(),
            ));
        }
        if plan_sha256 != review.plan_sha256 || revision != i64::from(review.plan_revision) {
            return Err(Error::Conflict(
                "environment review does not bind the stored plan",
            ));
        }
        let existing: Option<(String, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT id,decision,rationale,evidence_json,decided_at
                 FROM environment_plan_reviews
                 WHERE plan_sha256=?1 AND principal_id=?2 AND decision=?3 AND decided_at=?4",
        )
        .bind(&review.plan_sha256)
        .bind(&review.principal_id)
        .bind(match review.decision {
            crate::planning::environment::LeadReviewDecision::Approved => "APPROVED",
            crate::planning::environment::LeadReviewDecision::ChangesRequested => {
                "CHANGES_REQUESTED"
            }
            crate::planning::environment::LeadReviewDecision::Rejected => "REJECTED",
        })
        .bind(&review.decided_at)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((id, _decision, _rationale, stored_evidence, _decided_at)) = existing {
            transaction.commit().await?;
            let mut stored = review.clone();
            stored.review_id = id;
            if stored_evidence != content_json {
                return Err(Error::Conflict(
                    "environment review replay has different evidence",
                ));
            }
            return Ok(stored);
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO environment_plan_reviews
             (id,request_id,action_id,plan_id,plan_sha256,plan_revision,risk_class,
              reviewer_role,principal_id,recorded_by,decision,rationale,
              constraints_json,evidence_json,model_call_json,decided_at,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,'LEAD',?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )
        .bind(&review.review_id)
        .bind(&review.request_id)
        .bind(&review.action_id)
        .bind(&review.plan_id)
        .bind(&review.plan_sha256)
        .bind(i64::from(review.plan_revision))
        .bind(&review.risk_class)
        .bind(&review.principal_id)
        .bind(&review.recorded_by)
        .bind(match review.decision {
            crate::planning::environment::LeadReviewDecision::Approved => "APPROVED",
            crate::planning::environment::LeadReviewDecision::ChangesRequested => {
                "CHANGES_REQUESTED"
            }
            crate::planning::environment::LeadReviewDecision::Rejected => "REJECTED",
        })
        .bind(&review.rationale)
        .bind(&constraints_json)
        .bind(&content_json)
        .bind(&model_call_json)
        .bind(&review.decided_at)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(review.clone())
    }

    pub async fn latest_environment_plan_review(
        &self,
        plan_sha256: &str,
    ) -> Result<EnvironmentPlanReview, Error> {
        let row: Option<ReviewRow> = sqlx::query_as::query_as(
            "SELECT id,request_id,action_id,plan_id,plan_revision,risk_class,
                        principal_id,recorded_by,decision,rationale,constraints_json,
                        decided_at,evidence_json,model_call_json
                 FROM environment_plan_reviews WHERE plan_sha256=?1
                 ORDER BY decided_at DESC,id DESC LIMIT 1",
        )
        .bind(plan_sha256)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            id,
            request_id,
            action_id,
            plan_id,
            plan_revision,
            risk_class,
            principal_id,
            recorded_by,
            decision,
            rationale,
            constraints_json,
            decided_at,
            evidence_json,
            model_call_json,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        Ok(EnvironmentPlanReview {
            schema_version: crate::planning::environment::ENVIRONMENT_SCHEMA_VERSION,
            review_id: id,
            request_id,
            action_id,
            plan_id,
            plan_sha256: plan_sha256.into(),
            plan_revision: u32::try_from(plan_revision)
                .map_err(|_| Error::Invalid("stored environment review revision"))?,
            risk_class,
            reviewer_role: crate::planning::environment::EnvironmentReviewerRole::Lead,
            principal_id,
            recorded_by,
            decision: match decision.as_str() {
                "APPROVED" => crate::planning::environment::LeadReviewDecision::Approved,
                "CHANGES_REQUESTED" => {
                    crate::planning::environment::LeadReviewDecision::ChangesRequested
                }
                "REJECTED" => crate::planning::environment::LeadReviewDecision::Rejected,
                _ => {
                    return Err(Error::Validation(
                        "unknown environment review decision".into(),
                    ));
                }
            },
            rationale,
            constraints: serde_json::from_str(&constraints_json).unwrap_or_default(),
            decided_at,
            evidence_refs: serde_json::from_str(&evidence_json).unwrap_or_default(),
            model_call: serde_json::from_str(&model_call_json).map_err(|_| {
                Error::Validation("stored environment review model call is not decodable".into())
            })?,
        })
    }

    pub async fn environment_plan_reviews(
        &self,
        request_id: &str,
    ) -> Result<Vec<EnvironmentPlanReview>, Error> {
        let rows: Vec<ReviewRow> = sqlx::query_as::query_as(
            "SELECT id,request_id,action_id,plan_id,plan_revision,risk_class,
                        principal_id,recorded_by,decision,rationale,constraints_json,
                        decided_at,evidence_json,model_call_json
                 FROM environment_plan_reviews WHERE request_id=?1
                 ORDER BY decided_at,id",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(
                |(
                    id,
                    request_id,
                    action_id,
                    plan_id,
                    plan_revision,
                    risk_class,
                    principal_id,
                    recorded_by,
                    decision,
                    rationale,
                    constraints_json,
                    decided_at,
                    evidence_json,
                    model_call_json,
                )| {
                    Ok(EnvironmentPlanReview {
                        schema_version: crate::planning::environment::ENVIRONMENT_SCHEMA_VERSION,
                        review_id: id,
                        request_id,
                        action_id,
                        plan_id,
                        plan_sha256: String::new(),
                        plan_revision: u32::try_from(plan_revision)
                            .map_err(|_| Error::Invalid("stored environment review revision"))?,
                        risk_class,
                        reviewer_role: crate::planning::environment::EnvironmentReviewerRole::Lead,
                        principal_id,
                        recorded_by,
                        decision: match decision.as_str() {
                            "APPROVED" => {
                                crate::planning::environment::LeadReviewDecision::Approved
                            }
                            "CHANGES_REQUESTED" => {
                                crate::planning::environment::LeadReviewDecision::ChangesRequested
                            }
                            "REJECTED" => {
                                crate::planning::environment::LeadReviewDecision::Rejected
                            }
                            _ => {
                                return Err(Error::Validation(
                                    "unknown environment review decision".into(),
                                ));
                            }
                        },
                        rationale,
                        constraints: serde_json::from_str(&constraints_json).unwrap_or_default(),
                        decided_at,
                        evidence_refs: serde_json::from_str(&evidence_json).unwrap_or_default(),
                        model_call: serde_json::from_str(&model_call_json).map_err(|_| {
                            Error::Validation(
                                "stored environment review model call is not decodable".into(),
                            )
                        })?,
                    })
                },
            )
            .collect()
    }

    /// Persist one immutable frozen spec. Repeating the exact spec is
    /// idempotent; a different spec for the same plan is a conflict.
    pub async fn save_environment_spec(
        &self,
        spec: &EnvironmentSpec,
    ) -> Result<StoredEnvironmentSpec, Error> {
        spec.validate()
            .map_err(|error| Error::Validation(error.message))?;
        let content_json =
            serde_json::to_string(spec).map_err(|_| Error::Invalid("environment spec encoding"))?;
        validate_json_size("environment spec", &content_json)?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT id,content_json,created_at FROM environment_specs WHERE spec_sha256=?1",
        )
        .bind(&spec.spec_sha256)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((row_id, stored_json, created_at)) = existing {
            transaction.commit().await?;
            if stored_json != content_json {
                return Err(Error::Conflict(
                    "environment spec hash already has different content",
                ));
            }
            return decode_spec(
                row_id,
                spec.spec_sha256.clone(),
                stored_json,
                spec.frozen_at.clone(),
                created_at,
            );
        }
        let duplicate: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT spec_sha256 FROM environment_specs WHERE plan_sha256=?1",
        )
        .bind(&spec.plan_sha256)
        .fetch_optional(&mut *transaction)
        .await?;
        if duplicate.is_some() {
            return Err(Error::Conflict(
                "the environment plan already has a frozen spec",
            ));
        }
        let row_id = Uuid::new_v4().to_string();
        let stored_request: Option<(Option<String>,)> =
            sqlx::query_as::query_as("SELECT id FROM intake_requests WHERE id=?1")
                .bind(&spec.request_id)
                .fetch_optional(&mut *transaction)
                .await?;
        let spec_request_id = stored_request.and_then(|(id,)| id);
        sqlx::query::query(
            "INSERT INTO environment_specs
             (id,spec_id,spec_sha256,project_id,request_id,action_id,campaign_id,
              base_commit,plan_id,plan_sha256,conventions_sha256,review_id,platform,
              nix_version,devenv_version,flake_lock_sha256,devenv_lock_sha256,
              license_inventory_sha256,sbom_sha256,builder_image,builder_image_digest,
              status,content_json,frozen_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
                     ?18,?19,?20,?21,'FROZEN',?22,?23,?24,?25)",
        )
        .bind(&row_id)
        .bind(&spec.spec_id)
        .bind(&spec.spec_sha256)
        .bind(&spec.project_id)
        .bind(&spec_request_id)
        .bind(&spec.action_id)
        .bind(&spec.campaign_id)
        .bind(&spec.base_commit)
        .bind(&spec.plan_id)
        .bind(&spec.plan_sha256)
        .bind(&spec.conventions_sha256)
        .bind(&spec.review_id)
        .bind(&spec.platform)
        .bind(&spec.nix_version)
        .bind(&spec.devenv_version)
        .bind(&spec.flake_lock_sha256)
        .bind(&spec.devenv_lock_sha256)
        .bind(&spec.license_inventory_sha256)
        .bind(&spec.sbom_sha256)
        .bind(&spec.builder_image)
        .bind(&spec.builder_image_digest)
        .bind(&content_json)
        .bind(&spec.frozen_at)
        .bind(&now)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        decode_spec(
            row_id,
            spec.spec_sha256.clone(),
            content_json,
            spec.frozen_at.clone(),
            now,
        )
    }

    pub async fn environment_spec_by_sha(
        &self,
        spec_sha256: &str,
    ) -> Result<StoredEnvironmentSpec, Error> {
        let row: Option<SpecRow> = sqlx::query_as::query_as(
            "SELECT id,spec_sha256,frozen_at,content_json,created_at
             FROM environment_specs WHERE spec_sha256=?1",
        )
        .bind(spec_sha256)
        .fetch_optional(&self.pool)
        .await?;
        let Some((row_id, spec_sha256, frozen_at, content, created_at)) = row else {
            return Err(Error::NotFound);
        };
        decode_spec(row_id, spec_sha256, content, frozen_at, created_at)
    }

    pub async fn environment_spec_for_request(
        &self,
        request_id: &str,
    ) -> Result<StoredEnvironmentSpec, Error> {
        let row: Option<SpecRow> = sqlx::query_as::query_as(
            "SELECT id,spec_sha256,frozen_at,content_json,created_at
             FROM environment_specs WHERE request_id=?1 AND status='FROZEN'
             ORDER BY frozen_at DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((row_id, spec_sha256, frozen_at, content, created_at)) = row else {
            return Err(Error::NotFound);
        };
        decode_spec(row_id, spec_sha256, content, frozen_at, created_at)
    }

    pub async fn environment_spec_for_action(
        &self,
        action_id: &str,
    ) -> Result<StoredEnvironmentSpec, Error> {
        let row: Option<SpecRow> = sqlx::query_as::query_as(
            "SELECT id,spec_sha256,frozen_at,content_json,created_at
             FROM environment_specs WHERE action_id=?1 AND status='FROZEN'
             ORDER BY frozen_at DESC LIMIT 1",
        )
        .bind(action_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((row_id, spec_sha256, frozen_at, content, created_at)) = row else {
            return Err(Error::NotFound);
        };
        decode_spec(row_id, spec_sha256, content, frozen_at, created_at)
    }

    pub async fn save_environment_license_inventory(
        &self,
        plan_sha256: &str,
        spec_sha256: Option<&str>,
        inventory: &LicenseInventory,
    ) -> Result<(), Error> {
        let content_json = serde_json::to_string(inventory)
            .map_err(|_| Error::Invalid("license inventory encoding"))?;
        validate_json_size("license inventory", &content_json)?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT OR IGNORE INTO environment_license_inventories
             (id,plan_sha256,spec_sha256,inventory_sha256,sbom_sha256,coverage,
              content_json,created_at)
             VALUES (?1,?2,?3,?4,?5,'SUBSTRATE_AND_DECLARED_PACKAGES',?6,?7)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(plan_sha256)
        .bind(spec_sha256.unwrap_or(""))
        .bind(&inventory.inventory_sha256)
        .bind(&inventory.sbom_sha256)
        .bind(&content_json)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persist the Core-issued identity-facts challenge as PENDING before any
    /// external observation dispatch. A repeated exact challenge is idempotent;
    /// a different challenge under the same nonce is a conflict.
    pub async fn issue_identity_facts_challenge(
        &self,
        challenge: &IdentityFactsChallenge,
        request_id: Option<&str>,
        plan_id: &str,
        ttl_secs: i64,
    ) -> Result<(), Error> {
        challenge
            .validate_shape()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if plan_id.trim().is_empty() || plan_id.len() > 200 {
            return Err(Error::Validation(
                "identity-facts plan id is empty or unbounded".into(),
            ));
        }
        let questions_json = serde_json::to_string(&challenge.questions)
            .map_err(|_| Error::Invalid("identity-facts questions encoding"))?;
        let challenge_json = serde_json::to_string(challenge)
            .map_err(|_| Error::Invalid("identity-facts challenge encoding"))?;
        validate_json_size("identity facts challenge", &challenge_json)?;
        let now = Utc::now();
        let expires_at = (now + chrono::Duration::seconds(ttl_secs.max(1))).to_rfc3339();
        let now = now.to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT challenge_json,state FROM identity_facts_challenges WHERE nonce=?1",
        )
        .bind(&challenge.nonce)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((stored_json, state)) = existing {
            transaction.commit().await?;
            if stored_json != challenge_json {
                return Err(Error::Conflict(
                    "identity-facts nonce already has a different challenge",
                ));
            }
            if state != "PENDING" {
                return Err(Error::Conflict(
                    "identity-facts challenge is no longer pending",
                ));
            }
            return Ok(());
        }
        sqlx::query::query(
            "INSERT INTO identity_facts_challenges
             (nonce,operation_id,runtime_id,plan_sha256,spec_sha256,pin,mode,root,
              questions_json,challenge_json,request_id,plan_id,state,created_at,
              expires_at,consumed_at,stage,resolution_key)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'PENDING',?13,?14,NULL,?15,?16)",
        )
        .bind(&challenge.nonce)
        .bind(&challenge.operation_id)
        .bind(&challenge.runtime_id)
        .bind(&challenge.plan_sha256)
        .bind(&challenge.spec_sha256)
        .bind(&challenge.pin)
        .bind(format!("{:?}", challenge.mode).to_uppercase())
        .bind(format!("{:?}", challenge.root).to_uppercase())
        .bind(&questions_json)
        .bind(&challenge_json)
        .bind(request_id)
        .bind(plan_id)
        .bind(&now)
        .bind(&expires_at)
        .bind(challenge.stage.as_db_value())
        .bind(&challenge.resolution_key)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Atomically consume one PENDING challenge and insert its immutable
    /// receipt. The `UPDATE ... WHERE state='PENDING'` is the replay fence: a
    /// replayed, concurrent or foreign nonce matches no row, changes nothing and
    /// deletes nothing.
    pub async fn consume_identity_facts(
        &self,
        challenge: &IdentityFactsChallenge,
        bound: &BoundIdentityFacts,
    ) -> Result<StoredIdentityFactsReceipt, Error> {
        let receipt = bound.receipt();
        let root_binding = bound.binding();
        challenge
            .validate_shape()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if receipt.envelope.schema_version != IDENTITY_FACTS_SCHEMA_VERSION
            || receipt.envelope.context != IDENTITY_FACTS_CONTEXT
            || &receipt.envelope.challenge != challenge
        {
            return Err(Error::Validation(
                "identity-facts receipt is not bound to the issued challenge".into(),
            ));
        }
        if challenge.stage == IdentityFactsStage::Resolution
            && root_binding != IdentityFactsRootBinding::SpecCacheObservation
        {
            return Err(Error::Validation(
                "a resolution-stage observation cannot bind a build receipt".into(),
            ));
        }
        validate_manifest(challenge, &receipt.envelope.manifest)
            .map_err(|error| Error::Validation(error.to_string()))?;
        if receipt.signature.len() != 64
            || !receipt
                .signature
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(Error::Validation(
                "identity-facts receipt signature is malformed".into(),
            ));
        }
        let challenge_json = serde_json::to_string(challenge)
            .map_err(|_| Error::Invalid("identity-facts challenge encoding"))?;
        let manifest_json = serde_json::to_string(&receipt.envelope.manifest)
            .map_err(|_| Error::Invalid("identity-facts manifest encoding"))?;
        let envelope_json = serde_json::to_string(&receipt.envelope)
            .map_err(|_| Error::Invalid("identity-facts envelope encoding"))?;
        validate_json_size("identity facts envelope", &envelope_json)?;
        let manifest = &receipt.envelope.manifest;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let row: Option<(String, String, String)> = sqlx::query_as::query_as(
            "SELECT challenge_json,state,expires_at FROM identity_facts_challenges
             WHERE nonce=?1",
        )
        .bind(&challenge.nonce)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((stored_json, state, expires_at)) = row else {
            transaction.rollback().await?;
            return Err(Error::Conflict(
                "identity-facts challenge is foreign or unknown",
            ));
        };
        if stored_json != challenge_json {
            transaction.rollback().await?;
            return Err(Error::Conflict(
                "identity-facts receipt does not echo the issued challenge",
            ));
        }
        if state != "PENDING" {
            transaction.rollback().await?;
            return Err(Error::Conflict(
                "identity-facts challenge was already consumed or revoked",
            ));
        }
        if expires_at <= now {
            sqlx::query::query(
                "UPDATE identity_facts_challenges SET state='EXPIRED'
                 WHERE nonce=?1 AND state='PENDING'",
            )
            .bind(&challenge.nonce)
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            return Err(Error::Conflict("identity-facts challenge expired"));
        }
        let updated = sqlx::query::query(
            "UPDATE identity_facts_challenges
             SET state='CONSUMED',consumed_at=?2
             WHERE nonce=?1 AND state='PENDING'",
        )
        .bind(&challenge.nonce)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        if updated.rows_affected() != 1 {
            transaction.rollback().await?;
            return Err(Error::Conflict(
                "identity-facts challenge is no longer pending",
            ));
        }
        if let Err(error) = sqlx::query::query(
            "INSERT INTO environment_identity_facts_receipts
             (nonce,operation_id,runtime_id,plan_sha256,spec_sha256,pin,observed_root,
              root_binding,fact_count,closure_manifest_sha256,manifest_json,
              envelope_json,signature,created_at,stage,resolution_key)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )
        .bind(&challenge.nonce)
        .bind(&challenge.operation_id)
        .bind(&challenge.runtime_id)
        .bind(&challenge.plan_sha256)
        .bind(&challenge.spec_sha256)
        .bind(&challenge.pin)
        .bind(&manifest.observed_root)
        .bind(root_binding.as_db_value())
        .bind(i64::try_from(manifest.fact_count).unwrap_or(i64::MAX))
        .bind(&manifest.closure_manifest_sha256)
        .bind(&manifest_json)
        .bind(&envelope_json)
        .bind(&receipt.signature)
        .bind(&now)
        .bind(challenge.stage.as_db_value())
        .bind(&challenge.resolution_key)
        .execute(&mut *transaction)
        .await
        {
            tracing::warn!(%error, "identity-facts receipt insert refused; preserving the pending state");
            transaction.rollback().await?;
            return Err(Error::Conflict(
                "identity-facts receipt already exists for this operation",
            ));
        }
        transaction.commit().await?;
        Ok(StoredIdentityFactsReceipt {
            nonce: challenge.nonce.clone(),
            operation_id: challenge.operation_id.clone(),
            runtime_id: challenge.runtime_id.clone(),
            plan_sha256: challenge.plan_sha256.clone(),
            spec_sha256: challenge.spec_sha256.clone(),
            pin: challenge.pin.clone(),
            observed_root: manifest.observed_root.clone(),
            root_binding,
            stage: challenge.stage,
            resolution_key: challenge.resolution_key.clone(),
            fact_count: u32::try_from(manifest.fact_count).unwrap_or(u32::MAX),
            closure_manifest_sha256: manifest.closure_manifest_sha256.clone(),
            manifest_json,
            envelope_json,
            signature: receipt.signature.clone(),
            created_at: now,
        })
    }

    pub async fn identity_facts_receipt(
        &self,
        nonce: &str,
    ) -> Result<StoredIdentityFactsReceipt, Error> {
        let row: Option<IdentityFactsReceiptRow> = sqlx::query_as::query_as(
            "SELECT nonce,operation_id,runtime_id,plan_sha256,spec_sha256,pin,
                    observed_root,root_binding,fact_count,closure_manifest_sha256,
                    manifest_json,envelope_json,signature,created_at,stage,resolution_key
             FROM environment_identity_facts_receipts WHERE nonce=?1",
        )
        .bind(nonce)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            nonce,
            operation_id,
            runtime_id,
            plan_sha256,
            spec_sha256,
            pin,
            observed_root,
            root_binding,
            fact_count,
            closure_manifest_sha256,
            manifest_json,
            envelope_json,
            signature,
            created_at,
            stage,
            resolution_key,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        Ok(StoredIdentityFactsReceipt {
            nonce,
            operation_id,
            runtime_id,
            plan_sha256,
            spec_sha256,
            pin,
            observed_root,
            root_binding: match root_binding.as_str() {
                "BUILD_RECEIPT" => IdentityFactsRootBinding::BuildReceipt,
                "SPEC_CACHE_OBSERVATION" => IdentityFactsRootBinding::SpecCacheObservation,
                _ => {
                    return Err(Error::Validation(
                        "stored identity-facts root binding is invalid".into(),
                    ));
                }
            },
            stage: IdentityFactsStage::from_db_value(&stage).ok_or_else(|| {
                Error::Validation("stored identity-facts stage is invalid".into())
            })?,
            resolution_key,
            fact_count: u32::try_from(fact_count).unwrap_or(u32::MAX),
            closure_manifest_sha256,
            manifest_json,
            envelope_json,
            signature,
            created_at,
        })
    }

    pub async fn latest_identity_facts_receipt(
        &self,
        plan_sha256: &str,
    ) -> Result<StoredIdentityFactsReceipt, Error> {
        let nonce: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT nonce FROM environment_identity_facts_receipts
             WHERE plan_sha256=?1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(plan_sha256)
        .fetch_optional(&self.pool)
        .await?;
        let Some((nonce,)) = nonce else {
            return Err(Error::NotFound);
        };
        self.identity_facts_receipt(&nonce).await
    }

    /// Read-only receipt rows for one plan, newest first. The caller must
    /// verify each row's MAC and match its digest to the decision; this helper
    /// never selects a receipt by itself.
    pub async fn identity_facts_receipts_for_plan(
        &self,
        plan_sha256: &str,
    ) -> Result<Vec<StoredIdentityFactsReceipt>, Error> {
        let nonces: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT nonce FROM environment_identity_facts_receipts
             WHERE plan_sha256=?1 ORDER BY created_at DESC, rowid DESC LIMIT 512",
        )
        .bind(plan_sha256)
        .fetch_all(&self.pool)
        .await?;
        let mut receipts = Vec::with_capacity(nonces.len());
        for (nonce,) in nonces {
            receipts.push(self.identity_facts_receipt(&nonce).await?);
        }
        Ok(receipts)
    }

    pub async fn save_environment_build_receipt(
        &self,
        receipt: &EnvironmentBuildReceipt,
    ) -> Result<EnvironmentBuildReceipt, Error> {
        let content_json = serde_json::to_string(receipt)
            .map_err(|_| Error::Invalid("environment build receipt encoding"))?;
        validate_json_size("environment build receipt", &content_json)?;
        let status = match receipt.status {
            crate::planning::environment::EnvironmentBuilderStatus::Unavailable => "UNAVAILABLE",
            crate::planning::environment::EnvironmentBuilderStatus::Ready => "READY",
            crate::planning::environment::EnvironmentBuilderStatus::Building => "BUILDING",
            crate::planning::environment::EnvironmentBuilderStatus::Succeeded => "SUCCEEDED",
            crate::planning::environment::EnvironmentBuilderStatus::Failed => "FAILED",
        };
        let attestation = serde_json::to_string(&receipt.sandbox_attestation)
            .map_err(|_| Error::Invalid("sandbox attestation encoding"))?;
        let blockers = serde_json::to_string(&receipt.blockers)
            .map_err(|_| Error::Invalid("environment blockers encoding"))?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT receipt_id,content_json FROM environment_build_receipts
             WHERE spec_sha256=?1 AND platform=?2 AND builder_policy_revision=?3
               AND builder_image_digest=?4",
        )
        .bind(&receipt.spec_sha256)
        .bind(&receipt.platform)
        .bind(&receipt.builder_policy_revision)
        .bind(&receipt.builder_image_digest)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((receipt_id, stored_json)) = existing {
            transaction.commit().await?;
            if stored_json != content_json {
                return Err(Error::Conflict(
                    "environment build receipt already exists with different content",
                ));
            }
            let mut value = receipt.clone();
            value.receipt_id = receipt_id;
            return Ok(value);
        }
        sqlx::query::query(
            "INSERT INTO environment_build_receipts
             (id,receipt_id,spec_sha256,platform,builder_image,builder_image_digest,
              builder_policy_revision,status,store_path,output_sha256,log_ref,
              attestation_json,blockers_json,duration_ms,content_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&receipt.receipt_id)
        .bind(&receipt.spec_sha256)
        .bind(&receipt.platform)
        .bind(&receipt.builder_image)
        .bind(&receipt.builder_image_digest)
        .bind(&receipt.builder_policy_revision)
        .bind(status)
        .bind(&receipt.store_path)
        .bind(&receipt.output_sha256)
        .bind(&receipt.log_ref)
        .bind(&attestation)
        .bind(&blockers)
        .bind(i64::try_from(receipt.duration_ms).unwrap_or(i64::MAX))
        .bind(&content_json)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(receipt.clone())
    }

    pub async fn latest_environment_build_receipt(
        &self,
        spec_sha256: &str,
    ) -> Result<EnvironmentBuildReceipt, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT content_json FROM environment_build_receipts
             WHERE spec_sha256=?1 ORDER BY created_at DESC LIMIT 1",
        )
        .bind(spec_sha256)
        .fetch_optional(&self.pool)
        .await?;
        let Some((content,)) = row else {
            return Err(Error::NotFound);
        };
        serde_json::from_str(&content).map_err(|_| {
            Error::Validation("stored environment build receipt is not decodable".into())
        })
    }

    /// Bind the exact environment plan/spec to an ActionSpec before a Campaign
    /// exists. The ActionSpec stays immutable after Campaign creation.
    pub async fn set_action_environment_binding(
        &self,
        action_id: &str,
        plan: &EnvironmentPlan,
        spec: &EnvironmentSpec,
    ) -> Result<(), Error> {
        if plan.action_id != action_id || spec.action_id != action_id {
            return Err(Error::Validation(
                "the environment plan/spec belongs to a different Action".into(),
            ));
        }
        if plan.status != EnvironmentPlanStatus::Frozen
            || spec.status != EnvironmentSpecStatus::Frozen
            || spec.plan_sha256 != plan.plan_sha256
        {
            return Err(Error::Conflict(
                "only a frozen environment plan/spec can bind an Action",
            ));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let campaigns: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM campaigns WHERE action_id=?1")
                .bind(action_id)
                .fetch_one(&mut *transaction)
                .await?;
        if campaigns.0 != 0 {
            return Err(Error::Conflict("a Campaign already exists for this action"));
        }
        let (spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(action_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(Error::NotFound)?;
        let mut action_spec: crate::db::ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("frozen ActionSpec encoding"))?;
        for (existing, next) in [
            (
                action_spec.environment_plan_id.as_deref(),
                Some(plan.plan_id.as_str()),
            ),
            (
                action_spec.environment_plan_sha256.as_deref(),
                Some(plan.plan_sha256.as_str()),
            ),
            (
                action_spec.environment_spec_id.as_deref(),
                Some(spec.spec_id.as_str()),
            ),
            (
                action_spec.environment_spec_sha256.as_deref(),
                Some(spec.spec_sha256.as_str()),
            ),
        ] {
            if let Some(existing) = existing
                && Some(existing) != next
            {
                return Err(Error::Conflict(
                    "the ActionSpec already has a different environment binding",
                ));
            }
        }
        action_spec.environment_plan_id = Some(plan.plan_id.clone());
        action_spec.environment_plan_sha256 = Some(plan.plan_sha256.clone());
        action_spec.environment_spec_id = Some(spec.spec_id.clone());
        action_spec.environment_spec_sha256 = Some(spec.spec_sha256.clone());
        action_spec.environment_builder_image = Some(spec.builder_image.clone());
        action_spec.environment_builder_image_digest = Some(spec.builder_image_digest.clone());
        action_spec.environment_required = true;
        for check in &mut action_spec.checks {
            if let Some(existing) = &check.environment_plan_id
                && existing != &plan.plan_id
            {
                return Err(Error::Conflict(
                    "a check is already bound to a different environment plan",
                ));
            }
            if let Some(existing) = &check.environment_spec_sha256
                && existing != &spec.spec_sha256
            {
                return Err(Error::Conflict(
                    "a check is already bound to a different environment spec",
                ));
            }
            check.environment_plan_id = Some(plan.plan_id.clone());
            check.environment_spec_sha256 = Some(spec.spec_sha256.clone());
        }
        let spec_json = serde_json::to_string(&action_spec)
            .map_err(|_| Error::Invalid("frozen ActionSpec encoding"))?;
        let spec_sha256 = sha256_hex(spec_json.as_bytes());
        sqlx::query::query(
            "UPDATE action_specs SET spec_json=?1,spec_sha256=?2 WHERE action_id=?3",
        )
        .bind(&spec_json)
        .bind(&spec_sha256)
        .bind(action_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    /// Populate the frozen ActionSpec checks from Core-derived environment
    /// commands when the fresh-intake assessment deferred them. Existing
    /// checks are never replaced, and a Campaign/bound execution cannot be
    /// mutated.
    pub async fn seed_deferred_action_spec_checks(
        &self,
        action_id: &str,
        checks: &[crate::lead::SpecCheck],
    ) -> Result<bool, Error> {
        if checks.is_empty() {
            return Ok(false);
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let campaigns: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM campaigns WHERE action_id=?1")
                .bind(action_id)
                .fetch_one(&mut *transaction)
                .await?;
        if campaigns.0 != 0 {
            return Ok(false);
        }
        let row: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT spec_json,spec_sha256 FROM action_specs WHERE action_id=?1",
        )
        .bind(action_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((spec_json, saved_sha256)) = row else {
            return Ok(false);
        };
        if sha256_hex(spec_json.as_bytes()) != saved_sha256 {
            return Err(Error::Invalid("frozen ActionSpec digest mismatch"));
        }
        let mut spec: crate::db::ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("frozen ActionSpec encoding"))?;
        if !spec.checks.is_empty() {
            return Ok(false);
        }
        let mut derived = checks.to_vec();
        if let (Some(plan_id), Some(spec_sha256)) = (
            spec.environment_plan_id.clone(),
            spec.environment_spec_sha256.clone(),
        ) {
            for check in &mut derived {
                check.environment_plan_id = Some(plan_id.clone());
                check.environment_spec_sha256 = Some(spec_sha256.clone());
            }
        }
        spec.checks = derived;
        let spec_json = serde_json::to_string(&spec)
            .map_err(|_| Error::Invalid("frozen ActionSpec encoding"))?;
        let spec_sha256 = sha256_hex(spec_json.as_bytes());
        sqlx::query::query(
            "UPDATE action_specs SET spec_json=?1,spec_sha256=?2 WHERE action_id=?3",
        )
        .bind(&spec_json)
        .bind(&spec_sha256)
        .bind(action_id)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            action_id,
            "action.spec_checks_derived",
            &spec_sha256,
        )
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Load the exact plan/spec/receipt set bound to a Campaign. A missing,
    /// mismatched or unsuccessful build is a typed refusal, never a language
    /// image fallback.
    pub async fn environment_execution_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Option<crate::planning::environment::EnvironmentExecutionBinding>, Error> {
        let binding = match self.campaign_environment(campaign_id).await {
            Ok(binding) => binding,
            Err(Error::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        let spec = match self.environment_spec_by_sha(&binding.spec_sha256).await {
            Ok(spec) => spec,
            Err(Error::NotFound) => {
                #[cfg(any(test, feature = "test-support"))]
                return Ok(None);
                #[cfg(not(any(test, feature = "test-support")))]
                return Err(Error::IntakeConflict {
                    code: "ENVIRONMENT_PLAN_REQUIRED",
                    message: "the Campaign environment spec is missing".into(),
                });
            }
            Err(error) => return Err(error),
        };
        let plan = self.environment_plan_by_sha(&binding.plan_sha256).await?;
        let receipt = self
            .latest_environment_build_receipt(&binding.spec_sha256)
            .await
            .map_err(|error| match error {
                Error::NotFound => Error::IntakeConflict {
                    code: "ENVIRONMENT_BUILDER_UNAVAILABLE",
                    message: "the Campaign environment has no successful build receipt".into(),
                },
                other => other,
            })?;
        let revision = match self
            .active_environment_revision_for_campaign(campaign_id)
            .await
        {
            Ok(revision) => Some(revision),
            Err(Error::NotFound) => None,
            Err(error) => return Err(error),
        };
        let execution = crate::planning::environment::EnvironmentExecutionBinding {
            plan: plan.plan,
            spec: spec.spec,
            receipt,
            revision,
        };
        execution
            .validate()
            .map_err(|error| Error::IntakeConflict {
                code: error.code_str(),
                message: error.message,
            })?;
        Ok(Some(execution))
    }

    pub async fn campaign_environment(
        &self,
        campaign_id: &str,
    ) -> Result<CampaignEnvironmentBinding, Error> {
        let row: Option<CampaignRow> = sqlx::query_as::query_as(
            "SELECT campaign_id,request_id,action_id,spec_id,spec_sha256,plan_sha256,
                    builder_image,builder_image_digest,bound_at
             FROM campaign_environments WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            campaign_id,
            request_id,
            action_id,
            spec_id,
            spec_sha256,
            plan_sha256,
            builder_image,
            builder_image_digest,
            bound_at,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        Ok(CampaignEnvironmentBinding {
            campaign_id,
            request_id,
            action_id,
            spec_id,
            spec_sha256,
            plan_sha256,
            builder_image,
            builder_image_digest,
            bound_at,
        })
    }
}

/// Debug-only fallback for deterministic unit and binary test harnesses that
/// create a Campaign without real environment rows. It is compiled for `test`
/// and the debug-only `test-support` feature, never for production builds;
/// Core authorization and execution still require the real frozen spec row in
/// production.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn bind_test_campaign_environment_in_tx(
    transaction: &mut SqliteConnection,
    campaign_id: &str,
    action_id: &str,
    plan_sha256: &str,
    spec_id: &str,
    spec_sha256: &str,
    builder_image: &str,
    builder_image_digest: &str,
) -> Result<(), Error> {
    let existing: Option<(String, String, String, String)> = sqlx::query_as::query_as(
        "SELECT spec_sha256,plan_sha256,builder_image,builder_image_digest
         FROM campaign_environments WHERE campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some((stored_spec, stored_plan, stored_image, stored_digest)) = existing {
        if stored_spec != spec_sha256
            || stored_plan != plan_sha256
            || stored_image != builder_image
            || stored_digest != builder_image_digest
        {
            return Err(Error::Conflict(
                "Campaign already has a different environment binding",
            ));
        }
        return Ok(());
    }
    sqlx::query::query(
        "INSERT INTO campaign_environments
         (campaign_id,request_id,action_id,spec_id,spec_sha256,plan_sha256,
          builder_image,builder_image_digest,bound_at)
         VALUES (?1,NULL,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(campaign_id)
    .bind(action_id)
    .bind(spec_id)
    .bind(spec_sha256)
    .bind(plan_sha256)
    .bind(builder_image)
    .bind(builder_image_digest)
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *transaction)
    .await?;
    Ok(())
}

/// Insert or verify the exact Campaign environment binding inside the caller's
/// authorization transaction. A different binding is a hard conflict.
pub(crate) async fn bind_campaign_environment_in_tx(
    transaction: &mut SqliteConnection,
    campaign_id: &str,
    request_id: Option<&str>,
    action_id: &str,
    spec: &EnvironmentSpec,
) -> Result<(), Error> {
    if spec.status != EnvironmentSpecStatus::Frozen {
        return Err(Error::Forbidden(
            "a Campaign cannot bind a non-frozen environment spec".into(),
        ));
    }
    let plan_json: (String,) = sqlx::query_as::query_as(
        "SELECT content_json FROM environment_plans WHERE plan_sha256=?1 AND status='FROZEN'",
    )
    .bind(&spec.plan_sha256)
    .fetch_optional(&mut *transaction)
    .await?
    .ok_or_else(|| Error::IntakeConflict {
        code: "ENVIRONMENT_PLAN_REQUIRED",
        message: "the Campaign environment plan is missing or not frozen".into(),
    })?;
    let plan: EnvironmentPlan = serde_json::from_str(&plan_json.0)
        .map_err(|_| Error::Invalid("stored EnvironmentPlan encoding"))?;
    let existing: Option<(String, String, String, String)> = sqlx::query_as::query_as(
        "SELECT spec_sha256,plan_sha256,builder_image,builder_image_digest
         FROM campaign_environments WHERE campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some((spec_sha256, plan_sha256, builder_image, builder_image_digest)) = existing {
        if spec_sha256 != spec.spec_sha256
            || plan_sha256 != spec.plan_sha256
            || builder_image != spec.builder_image
            || builder_image_digest != spec.builder_image_digest
        {
            return Err(Error::Conflict(
                "Campaign already has a different environment binding",
            ));
        }
    } else {
        sqlx::query::query(
            "INSERT INTO campaign_environments
             (campaign_id,request_id,action_id,spec_id,spec_sha256,plan_sha256,
              builder_image,builder_image_digest,bound_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(campaign_id)
        .bind(request_id)
        .bind(action_id)
        .bind(&spec.spec_id)
        .bind(&spec.spec_sha256)
        .bind(&spec.plan_sha256)
        .bind(&spec.builder_image)
        .bind(&spec.builder_image_digest)
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *transaction)
        .await?;
    }
    super::environment_revisions::ensure_environment_base_in_tx(
        transaction,
        &plan,
        spec,
        crate::planning::environment_revision::SCOPE_CAMPAIGN,
        campaign_id,
        Some(campaign_id),
    )
    .await?;
    Ok(())
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct TestEnvironmentBinding {
    pub plan_id: String,
    pub plan_sha256: String,
    pub spec_id: String,
    pub spec_sha256: String,
    pub builder_image: String,
    pub builder_image_digest: String,
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn apply_test_environment_binding(spec: &mut crate::db::ActionSpec, action_id: &str) {
    let binding = test_environment_binding(action_id);
    spec.environment_plan_id = Some(binding.plan_id.clone());
    spec.environment_plan_sha256 = Some(binding.plan_sha256);
    spec.environment_spec_id = Some(binding.spec_id);
    spec.environment_spec_sha256 = Some(binding.spec_sha256.clone());
    spec.environment_builder_image = Some(binding.builder_image);
    spec.environment_builder_image_digest = Some(binding.builder_image_digest);
    spec.environment_required = true;
    for check in &mut spec.checks {
        check.environment_plan_id = Some(binding.plan_id.clone());
        check.environment_spec_sha256 = Some(binding.spec_sha256.clone());
    }
}

/// Whether the automatic test-support environment placeholder is installed when
/// a frozen Lead plan persists its ActionSpec.
///
/// The Compose E2E image is built with `test-support`, but the autonomous
/// journey binds a real `EnvironmentPlan`/`EnvironmentSpec`. An unconditional
/// placeholder would collide with that real binding under the CAS, so only an
/// explicit opt-in installs it: fixture-only journeys set
/// `FACTORY_TEST_ENVIRONMENT_BINDING=1`, and product-shaped journeys never
/// inherit scaffolding. Unit tests keep the historical behaviour because they
/// build a draft ActionSpec that never receives a real environment.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn test_environment_binding_opt_in(raw: Option<&str>) -> bool {
    raw == Some("1")
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn apply_test_environment_binding_if_enabled(
    spec: &mut crate::db::ActionSpec,
    action_id: &str,
) {
    #[cfg(test)]
    {
        apply_test_environment_binding(spec, action_id);
    }
    #[cfg(all(not(test), feature = "test-support"))]
    {
        let raw = std::env::var("FACTORY_TEST_ENVIRONMENT_BINDING").ok();
        if test_environment_binding_opt_in(raw.as_deref()) {
            apply_test_environment_binding(spec, action_id);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn test_environment_binding(action_id: &str) -> TestEnvironmentBinding {
    TestEnvironmentBinding {
        plan_id: format!("test-plan-{action_id}"),
        plan_sha256: sha256_hex(format!("test-plan:{action_id}").as_bytes()),
        spec_id: format!("test-spec-{action_id}"),
        spec_sha256: sha256_hex(format!("test-spec:{action_id}").as_bytes()),
        builder_image: "fixture/environment-builder".into(),
        builder_image_digest: format!("sha256:{}", "a".repeat(64)),
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Database {
    /// Fixture-only binding used by deterministic tests. It marks an ActionSpec
    /// as carrying an exact environment identity so authorization/readiness
    /// fixtures can exercise product paths without fabricating a production
    /// EnvironmentPlan or Lead model call. Worker/Verifier still require the
    /// real DB plan/spec/receipt and fail closed when this fixture binding has
    /// no execution evidence. Production code never calls this method.
    #[doc(hidden)]
    #[doc(hidden)]
    pub async fn clear_test_action_environment(&self, action_id: &str) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let (spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(action_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(Error::NotFound)?;
        let mut spec: crate::db::ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        spec.environment_plan_id = None;
        spec.environment_plan_sha256 = None;
        spec.environment_spec_id = None;
        spec.environment_spec_sha256 = None;
        spec.environment_builder_image = None;
        spec.environment_builder_image_digest = None;
        spec.environment_required = false;
        for check in &mut spec.checks {
            check.environment_plan_id = None;
            check.environment_spec_sha256 = None;
        }
        let spec_json =
            serde_json::to_string(&spec).map_err(|_| Error::Invalid("ActionSpec encoding"))?;
        let spec_sha256 = sha256_hex(spec_json.as_bytes());
        sqlx::query::query(
            "UPDATE action_specs SET spec_json=?1,spec_sha256=?2 WHERE action_id=?3",
        )
        .bind(&spec_json)
        .bind(&spec_sha256)
        .bind(action_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn bind_test_action_environment(&self, action_id: &str) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let (spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(action_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(Error::NotFound)?;
        let mut spec: crate::db::ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        apply_test_environment_binding(&mut spec, action_id);
        let spec_json =
            serde_json::to_string(&spec).map_err(|_| Error::Invalid("ActionSpec encoding"))?;
        let spec_sha256 = sha256_hex(spec_json.as_bytes());
        sqlx::query::query(
            "UPDATE action_specs SET spec_json=?1,spec_sha256=?2 WHERE action_id=?3",
        )
        .bind(&spec_json)
        .bind(&spec_sha256)
        .bind(action_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod identity_facts_tests {
    use super::*;
    use crate::planning::identity_facts::{
        BoundIdentityFacts, IdentityFactsChallenge, IdentityFactsMode, IdentityFactsRootBinding,
        IdentityFactsStage, OperationRoot, fixture_verified_receipt,
    };

    fn challenge(nonce: &str) -> IdentityFactsChallenge {
        IdentityFactsChallenge {
            operation_id: format!("operation-{nonce}"),
            runtime_id: format!("sha256:{}", "a".repeat(64)),
            nonce: nonce.into(),
            pin: "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d".into(),
            plan_sha256: "b".repeat(64),
            spec_sha256: "c".repeat(64),
            mode: IdentityFactsMode::Enumerate,
            root: OperationRoot::Operation,
            questions: Vec::new(),
            stage: crate::planning::identity_facts::IdentityFactsStage::Spec,
            resolution_key: String::new(),
        }
    }

    async fn database() -> (Database, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "factory-identity-facts-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        (db, path)
    }

    #[tokio::test]
    async fn a_pending_challenge_consumes_once_and_preserves_the_receipt() {
        let (db, path) = database().await;
        let challenge = challenge("nonce-1");
        db.issue_identity_facts_challenge(&challenge, Some("request-1"), "plan-1", 900)
            .await
            .unwrap();
        let receipt = BoundIdentityFacts::spec_cache_observation(fixture_verified_receipt(
            &challenge, "seed-1",
        ));
        let stored = db
            .consume_identity_facts(&challenge, &receipt)
            .await
            .unwrap();
        assert_eq!(stored.nonce, "nonce-1");
        assert_eq!(stored.fact_count, 1);
        // Replay refuses without deleting the original receipt.
        assert!(matches!(
            db.consume_identity_facts(&challenge, &receipt).await,
            Err(Error::Conflict(_))
        ));
        let preserved = db.identity_facts_receipt("nonce-1").await.unwrap();
        assert_eq!(preserved.signature, receipt.receipt().signature);
        assert_eq!(preserved.envelope_json, stored.envelope_json);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn concurrent_consumption_accepts_exactly_one_receipt() {
        let (db, path) = database().await;
        let challenge = challenge("nonce-concurrent");
        db.issue_identity_facts_challenge(&challenge, None, "plan-1", 900)
            .await
            .unwrap();
        let receipt = BoundIdentityFacts::spec_cache_observation(fixture_verified_receipt(
            &challenge,
            "seed-concurrent",
        ));
        let db = std::sync::Arc::new(db);
        let first = {
            let db = std::sync::Arc::clone(&db);
            let challenge = challenge.clone();
            let receipt = receipt.clone();
            tokio::spawn(async move { db.consume_identity_facts(&challenge, &receipt).await })
        };
        let second = {
            let db = std::sync::Arc::clone(&db);
            let challenge = challenge.clone();
            let receipt = receipt.clone();
            tokio::spawn(async move { db.consume_identity_facts(&challenge, &receipt).await })
        };
        let results = [first.await.unwrap(), second.await.unwrap()];
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|result| matches!(result, Err(Error::Conflict(_))))
                .count(),
            1
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn foreign_expired_or_different_challenge_is_refused() {
        let (db, path) = database().await;
        let foreign = challenge("nonce-foreign");
        db.issue_identity_facts_challenge(&foreign, None, "plan-1", 900)
            .await
            .unwrap();
        let receipt = BoundIdentityFacts::spec_cache_observation(fixture_verified_receipt(
            &foreign,
            "seed-foreign",
        ));
        let mut different = foreign.clone();
        different.operation_id = "operation-other".into();
        assert!(matches!(
            db.consume_identity_facts(&different, &receipt).await,
            Err(Error::Conflict(_)) | Err(Error::Validation(_))
        ));
        let unknown = challenge("nonce-unknown");
        let unknown_receipt = BoundIdentityFacts::spec_cache_observation(fixture_verified_receipt(
            &unknown,
            "seed-unknown",
        ));
        assert!(matches!(
            db.consume_identity_facts(&unknown, &unknown_receipt).await,
            Err(Error::Conflict(_))
        ));
        sqlx::query::query("UPDATE identity_facts_challenges SET state='REVOKED' WHERE nonce=?1")
            .bind(&foreign.nonce)
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            db.consume_identity_facts(&foreign, &receipt).await,
            Err(Error::Conflict(_))
        ));
        sqlx::query::query("UPDATE identity_facts_challenges SET state='PENDING' WHERE nonce=?1")
            .bind(&foreign.nonce)
            .execute(&db.pool)
            .await
            .unwrap();
        // Force expiry without changing the binding.
        sqlx::query::query(
            "UPDATE identity_facts_challenges SET expires_at='2000-01-01T00:00:00+00:00'
             WHERE nonce=?1",
        )
        .bind(&foreign.nonce)
        .execute(&db.pool)
        .await
        .unwrap();
        assert!(matches!(
            db.consume_identity_facts(&foreign, &receipt).await,
            Err(Error::Conflict(_))
        ));
        assert!(matches!(
            db.identity_facts_receipt(&foreign.nonce).await,
            Err(Error::NotFound)
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    fn resolution_challenge(nonce: &str) -> IdentityFactsChallenge {
        let mut challenge = challenge(nonce);
        challenge.stage = IdentityFactsStage::Resolution;
        challenge.spec_sha256 = String::new();
        challenge.resolution_key = "d".repeat(64);
        challenge
    }

    #[tokio::test]
    async fn a_resolution_observation_needs_no_spec_and_never_binds_a_build_receipt() {
        let (db, path) = database().await;
        let challenge = resolution_challenge("nonce-resolution");
        db.issue_identity_facts_challenge(&challenge, None, "plan-1", 900)
            .await
            .unwrap();
        let receipt = BoundIdentityFacts::spec_cache_observation(fixture_verified_receipt(
            &challenge,
            "seed-resolution",
        ));
        let stored = db
            .consume_identity_facts(&challenge, &receipt)
            .await
            .expect("a resolution observation is consumed without a spec");
        assert_eq!(stored.stage, IdentityFactsStage::Resolution);
        assert_eq!(stored.spec_sha256, "");
        assert_eq!(stored.resolution_key, "d".repeat(64));
        assert_eq!(
            stored.root_binding,
            IdentityFactsRootBinding::SpecCacheObservation
        );
        let reread = db.identity_facts_receipt("nonce-resolution").await.unwrap();
        assert_eq!(reread.stage, IdentityFactsStage::Resolution);
        assert_eq!(reread.resolution_key, stored.resolution_key);
        assert_eq!(reread.envelope_json, stored.envelope_json);

        // A failed realisation can never be elevated to a build receipt.
        let elevated = resolution_challenge("nonce-resolution-elevated");
        db.issue_identity_facts_challenge(&elevated, None, "plan-1", 900)
            .await
            .unwrap();
        let bound = BoundIdentityFacts::fixture_bound(
            fixture_verified_receipt(&elevated, "seed-elevated"),
            IdentityFactsRootBinding::BuildReceipt,
        );
        assert!(matches!(
            db.consume_identity_facts(&elevated, &bound).await,
            Err(Error::Validation(_))
        ));
        assert!(matches!(
            db.identity_facts_receipt("nonce-resolution-elevated").await,
            Err(Error::NotFound)
        ));
        // The refusal preserved the pending challenge.
        db.issue_identity_facts_challenge(&elevated, None, "plan-1", 900)
            .await
            .expect("the refused challenge stays pending");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod test_environment_binding_opt_in_tests {
    use super::test_environment_binding_opt_in;

    #[test]
    fn only_an_explicit_one_enables_the_placeholder() {
        assert!(test_environment_binding_opt_in(Some("1")));
        assert!(!test_environment_binding_opt_in(None));
        assert!(!test_environment_binding_opt_in(Some("0")));
        assert!(!test_environment_binding_opt_in(Some("true")));
        assert!(!test_environment_binding_opt_in(Some("")));
    }

    #[test]
    fn a_product_shaped_compase_journey_has_no_opt_in() {
        // The Compose E2E container exports no opt-in variable, so the gate is
        // closed and a real environment binding remains the first binding the
        // CAS sees.
        assert!(!test_environment_binding_opt_in(None));
    }
}
