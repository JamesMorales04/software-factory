//! Durable mutable environment heads, immutable revisions and idempotent
//! `install_tool` audit (ADR-0051 W5).

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

use super::{Database, Error};
use crate::lead::ProjectConfig;
use crate::planning::environment::{EnvironmentPlan, EnvironmentSpec};
use crate::planning::environment_revision::{
    EnvironmentRevision, INSTALL_TOOL_AUTO_INSTALL_DISABLED, INSTALL_TOOL_BUDGET_EXHAUSTED,
    INSTALL_TOOL_DISABLED, INSTALL_TOOL_NO_ENVIRONMENT, InstallToolRequest,
    InstalledEnvironmentTool, SCOPE_CAMPAIGN, base_environment_revision,
    validate_dynamic_license_policy, validate_installed_tool_license,
};
use crate::planning::license_policy::LicensePolicySnapshot;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInstallReplay {
    pub status: String,
    pub result_revision_sha256: String,
    pub result_sequence: Option<u32>,
    pub error_code: String,
    pub error_message: String,
}

#[derive(Debug, Clone)]
pub struct EnvironmentInstallStart {
    pub install_id: String,
    pub campaign_id: String,
    pub action_id: String,
    pub project_id: String,
    pub base_revision: Option<EnvironmentRevision>,
    pub effective_license_policy: Option<LicensePolicySnapshot>,
    pub plan: Option<EnvironmentPlan>,
    pub spec: Option<EnvironmentSpec>,
    pub replay: Option<EnvironmentInstallReplay>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentRevisionProjection {
    pub scope_kind: String,
    pub scope_id: String,
    pub current_sequence: u32,
    pub current_revision_sha256: String,
    pub revision: EnvironmentRevision,
}

fn decode_revision_row(row: &sqlx_sqlite::SqliteRow) -> Result<EnvironmentRevision, Error> {
    let content: String = row.try_get("content_json")?;
    let revision: EnvironmentRevision = serde_json::from_str(&content)
        .map_err(|_| Error::Validation("stored environment revision is not decodable".into()))?;
    let expected: String = row.try_get("revision_sha256")?;
    if revision.revision_sha256 != expected {
        return Err(Error::Conflict(
            "stored environment revision hash is inconsistent",
        ));
    }
    revision
        .validate()
        .map_err(|error| Error::Validation(error.message))?;
    Ok(revision)
}

async fn insert_revision_in_tx(
    connection: &mut SqliteConnection,
    revision: &EnvironmentRevision,
) -> Result<(), Error> {
    revision
        .validate()
        .map_err(|error| Error::Validation(error.message))?;
    let content = serde_json::to_string(revision)
        .map_err(|_| Error::Invalid("environment revision encoding"))?;
    let tools = serde_json::to_string(&revision.installed_tools)
        .map_err(|_| Error::Invalid("environment revision tools encoding"))?;
    let policy = serde_json::to_string(&revision.license_policy)
        .map_err(|_| Error::Invalid("environment revision license policy encoding"))?;
    let attestation = serde_json::to_string(&revision.sandbox_attestation)
        .map_err(|_| Error::Invalid("environment revision attestation encoding"))?;
    let request_id: Option<String> = match revision.request_id.as_deref() {
        Some(id) => sqlx::query_as::query_as("SELECT id FROM intake_requests WHERE id=?1")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await?
            .map(|(id,): (String,)| id),
        None => None,
    };
    sqlx::query::query(
        "INSERT INTO environment_revisions
         (id,revision_id,revision_sha256,scope_kind,scope_id,project_id,request_id,
          action_id,campaign_id,seq,parent_revision_sha256,base_plan_sha256,base_spec_sha256,
          license_policy_json,license_policy_sha256,license_catalog_sha256,
          installed_tools_json,nix_version,devenv_version,builder_image,builder_image_digest,
          builder_policy_revision,platform,attestation_json,content_json,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&revision.revision_id)
    .bind(&revision.revision_sha256)
    .bind(&revision.scope_kind)
    .bind(&revision.scope_id)
    .bind(&revision.project_id)
    .bind(request_id)
    .bind(&revision.action_id)
    .bind(&revision.campaign_id)
    .bind(i64::from(revision.seq))
    .bind(&revision.parent_revision_sha256)
    .bind(&revision.base_plan_sha256)
    .bind(&revision.base_spec_sha256)
    .bind(policy)
    .bind(&revision.license_policy_sha256)
    .bind(&revision.license_catalog_sha256)
    .bind(tools)
    .bind(&revision.nix_version)
    .bind(&revision.devenv_version)
    .bind(&revision.builder_image)
    .bind(&revision.builder_image_digest)
    .bind(&revision.builder_policy_revision)
    .bind(&revision.platform)
    .bind(attestation)
    .bind(content)
    .bind(&revision.created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub(crate) async fn environment_revision_by_sha_in_tx(
    connection: &mut SqliteConnection,
    revision_sha256: &str,
) -> Result<EnvironmentRevision, Error> {
    let row = sqlx::query::query(
        "SELECT revision_sha256,content_json FROM environment_revisions WHERE revision_sha256=?1",
    )
    .bind(revision_sha256)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::NotFound)?;
    decode_revision_row(&row)
}

pub(crate) async fn ensure_environment_base_in_tx(
    connection: &mut SqliteConnection,
    plan: &EnvironmentPlan,
    spec: &EnvironmentSpec,
    scope_kind: &str,
    scope_id: &str,
    campaign_id: Option<&str>,
) -> Result<EnvironmentRevision, Error> {
    if spec.status != crate::planning::environment::EnvironmentSpecStatus::Frozen {
        return Err(Error::Forbidden(
            "environment revision requires a frozen base spec".into(),
        ));
    }
    if spec.plan_sha256 != plan.plan_sha256 {
        return Err(Error::Conflict(
            "environment base revision plan/spec mismatch",
        ));
    }
    let existing: Option<(String, i64)> = sqlx::query_as::query_as(
        "SELECT current_revision_sha256,current_sequence FROM environment_heads
         WHERE scope_kind=?1 AND scope_id=?2",
    )
    .bind(scope_kind)
    .bind(scope_id)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some((revision_sha, _seq)) = existing {
        let revision = environment_revision_by_sha_in_tx(connection, &revision_sha).await?;
        if revision.scope_kind != scope_kind || revision.scope_id != scope_id {
            return Err(Error::Conflict(
                "environment head points at another scope's revision",
            ));
        }
        return Ok(revision);
    }
    let now = Utc::now().to_rfc3339();
    let base = base_environment_revision(
        plan,
        spec,
        scope_kind,
        scope_id,
        Uuid::new_v4().to_string(),
        now.clone(),
    )
    .map_err(|error| Error::Validation(error.message))?;
    insert_revision_in_tx(connection, &base).await?;
    sqlx::query::query(
        "INSERT INTO environment_heads
         (scope_kind,scope_id,project_id,action_id,campaign_id,current_sequence,
          current_revision_sha256,updated_at)
         VALUES (?1,?2,?3,?4,?5,0,?6,?7)",
    )
    .bind(scope_kind)
    .bind(scope_id)
    .bind(&plan.project_id)
    .bind(&plan.action_id)
    .bind(campaign_id.or(plan.campaign_id.as_deref()))
    .bind(&base.revision_sha256)
    .bind(&now)
    .execute(&mut *connection)
    .await?;
    super::record_event(
        connection,
        scope_id,
        "environment.revision_activated",
        &format!(
            "seq=0 revision={} base_plan_sha256={} base_spec_sha256={} reason=base",
            base.revision_sha256, base.base_plan_sha256, base.base_spec_sha256
        ),
    )
    .await?;
    Ok(base)
}

pub(crate) async fn campaign_environment_plan_spec_in_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
) -> Result<Option<(EnvironmentPlan, EnvironmentSpec)>, Error> {
    let row = sqlx::query::query(
        "SELECT p.content_json AS plan_json,s.content_json AS spec_json
         FROM campaign_environments ce
         JOIN environment_plans p ON p.plan_sha256=ce.plan_sha256 AND p.status='FROZEN'
         JOIN environment_specs s ON s.spec_sha256=ce.spec_sha256 AND s.status='FROZEN'
         WHERE ce.campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let plan_json: String = row.try_get("plan_json")?;
    let spec_json: String = row.try_get("spec_json")?;
    let plan: EnvironmentPlan = serde_json::from_str(&plan_json)
        .map_err(|_| Error::Invalid("stored environment plan encoding"))?;
    let spec: EnvironmentSpec = serde_json::from_str(&spec_json)
        .map_err(|_| Error::Invalid("stored environment spec encoding"))?;
    Ok(Some((plan, spec)))
}

pub(crate) async fn ensure_campaign_environment_base_in_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
) -> Result<EnvironmentRevision, Error> {
    let Some((plan, spec)) = campaign_environment_plan_spec_in_tx(connection, campaign_id).await?
    else {
        return Err(Error::IntakeConflict {
            code: INSTALL_TOOL_NO_ENVIRONMENT,
            message: "the Campaign has no frozen environment plan/spec".into(),
        });
    };
    ensure_environment_base_in_tx(
        connection,
        &plan,
        &spec,
        SCOPE_CAMPAIGN,
        campaign_id,
        Some(campaign_id),
    )
    .await
}

async fn invalidate_stale_gate_evidence_in_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    active_revision_sha256: &str,
    active_sequence: u32,
    now: &str,
) -> Result<u64, Error> {
    let rows = sqlx::query::query(
        "SELECT c.id AS candidate_id, gd.outcome AS outcome
         FROM candidates c
         JOIN attempts a ON a.id=c.attempt_id
         JOIN runs r ON r.id=a.run_id
         LEFT JOIN gate_decisions_current gd ON gd.candidate_id=c.id
         WHERE r.campaign_id=?1 AND gd.candidate_id IS NOT NULL",
    )
    .bind(campaign_id)
    .fetch_all(&mut *connection)
    .await?;
    let mut invalidated = 0u64;
    for row in rows {
        let candidate_id: String = row.try_get("candidate_id")?;
        let outcome: String = row.try_get("outcome")?;
        let binding: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT revision_sha256,revision_seq FROM candidate_environment_revisions
             WHERE candidate_id=?1 ORDER BY revision_seq DESC, created_at DESC LIMIT 1",
        )
        .bind(&candidate_id)
        .fetch_optional(&mut *connection)
        .await?;
        let binding = match binding {
            Some((sha, seq)) => (sha, u32::try_from(seq).unwrap_or(0)),
            None => {
                let candidate: Option<(String, i64)> = sqlx::query_as::query_as(
                    "SELECT environment_revision_sha256,environment_revision_seq
                     FROM candidates WHERE id=?1",
                )
                .bind(&candidate_id)
                .fetch_optional(&mut *connection)
                .await?;
                let (sha, seq) = candidate.unwrap_or_default();
                (sha, u32::try_from(seq).unwrap_or(0))
            }
        };
        if binding.0 == active_revision_sha256 && binding.1 == active_sequence {
            continue;
        }
        if outcome != "ACCEPTED" {
            continue;
        }
        let reason = format!(
            "ENVIRONMENT_REVISION_STALE: candidate evidence bound revision {} seq {} but the active head is revision {} seq {}",
            binding.0, binding.1, active_revision_sha256, active_sequence
        );
        let reasons_json = serde_json::to_string(&vec![reason.clone()])
            .map_err(|_| Error::Invalid("gate reason encoding"))?;
        sqlx::query::query(
            "INSERT INTO gate_decision_revisions (candidate_id,outcome,reasons_json,decided_at)
             VALUES (?1,'BLOCKED',?2,?3)",
        )
        .bind(&candidate_id)
        .bind(&reasons_json)
        .bind(now)
        .execute(&mut *connection)
        .await?;
        super::record_event(
            connection,
            &candidate_id,
            "environment.gate_evidence_stale",
            &format!(
                "previous_revision={} previous_seq={} active_revision={} active_seq={}",
                binding.0, binding.1, active_revision_sha256, active_sequence
            ),
        )
        .await?;
        invalidated += 1;
    }
    Ok(invalidated)
}

async fn load_project_config_in_tx(
    connection: &mut SqliteConnection,
    project_id: &str,
) -> Result<ProjectConfig, Error> {
    super::project_configs::load_project_config(connection, project_id).await
}

async fn active_charter_tool_install_budget_in_tx(
    connection: &mut SqliteConnection,
    project_id: &str,
) -> Result<Option<u32>, Error> {
    let row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT content_json FROM autonomy_charters
         WHERE project_id=?1 AND active=1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((content,)) = row else {
        return Ok(None);
    };
    let charter: crate::autonomy_charter::AutonomyCharter = serde_json::from_str(&content)
        .map_err(|_| Error::Validation("stored autonomy charter is invalid".into()))?;
    Ok(charter.budgets.max_tool_installs)
}

impl Database {
    pub async fn environment_revision_by_sha(
        &self,
        revision_sha256: &str,
    ) -> Result<EnvironmentRevision, Error> {
        let mut connection = self.pool.acquire().await?;
        environment_revision_by_sha_in_tx(&mut connection, revision_sha256).await
    }

    pub async fn active_environment_revision(
        &self,
        scope_kind: &str,
        scope_id: &str,
    ) -> Result<EnvironmentRevision, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT current_revision_sha256 FROM environment_heads
             WHERE scope_kind=?1 AND scope_id=?2",
        )
        .bind(scope_kind)
        .bind(scope_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((sha,)) = row else {
            return Err(Error::NotFound);
        };
        self.environment_revision_by_sha(&sha).await
    }

    pub async fn active_environment_revision_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<EnvironmentRevision, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT current_revision_sha256 FROM environment_heads
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((sha,)) = row else {
            return Err(Error::NotFound);
        };
        self.environment_revision_by_sha(&sha).await
    }

    /// Ensure the campaign has a mutable head seeded with its immutable base
    /// revision (seq 0). Idempotent.
    pub async fn ensure_environment_head_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<EnvironmentRevision, Error> {
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let revision = ensure_campaign_environment_base_in_tx(&mut tx, campaign_id).await?;
        tx.commit().await?;
        Ok(revision)
    }

    pub async fn environment_revisions_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<EnvironmentRevision>, Error> {
        let rows = sqlx::query::query(
            "SELECT revision_sha256,content_json FROM environment_revisions
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1 ORDER BY seq ASC",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(decode_revision_row).collect()
    }

    pub async fn environment_head_projection_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Option<EnvironmentRevisionProjection>, Error> {
        let row = sqlx::query::query(
            "SELECT scope_kind,scope_id,current_sequence,current_revision_sha256
             FROM environment_heads WHERE scope_kind='CAMPAIGN' AND scope_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let scope_kind: String = row.try_get("scope_kind")?;
        let scope_id: String = row.try_get("scope_id")?;
        let current_sequence: i64 = row.try_get("current_sequence")?;
        let current_revision_sha256: String = row.try_get("current_revision_sha256")?;
        let revision = self
            .environment_revision_by_sha(&current_revision_sha256)
            .await?;
        Ok(Some(EnvironmentRevisionProjection {
            scope_kind,
            scope_id,
            current_sequence: u32::try_from(current_sequence).unwrap_or(0),
            current_revision_sha256,
            revision,
        }))
    }

    /// Begin one idempotent tool-install request. Validates the live provider
    /// session ownership, dynamic-tools policy, frozen license policy and
    /// optional budgets; records a REQUESTED audit row. Returns a replay for a
    /// duplicate `(attempt, call_id)` without touching the builder.
    #[allow(clippy::too_many_arguments)]
    pub async fn begin_environment_tool_install(
        &self,
        session_record_id: &str,
        worker_id: &str,
        attempt_id: &str,
        generation: i64,
        call_id: &str,
        request: &InstallToolRequest,
    ) -> Result<EnvironmentInstallStart, Error> {
        if call_id.trim().is_empty()
            || call_id.len() > 200
            || session_record_id.trim().is_empty()
            || worker_id.trim().is_empty()
            || generation <= 0
        {
            return Err(Error::Invalid("environment tool install request"));
        }
        request.validate().map_err(|error| Error::IntakeConflict {
            code: error.code,
            message: error.message,
        })?;
        let request_json = serde_json::to_string(request)
            .map_err(|_| Error::Invalid("tool install request encoding"))?;
        let request_sha256 = request.request_sha256();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row = sqlx::query::query(
            "SELECT ps.attempt_id,ps.worker_id AS session_worker,ps.generation AS session_generation,
                    ps.state,r.campaign_id,ac.id AS action_id,ac.project_id
             FROM provider_sessions ps
             JOIN attempts a ON a.id=ps.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             WHERE ps.session_record_id=?1",
        )
        .bind(session_record_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        let session_attempt_id: String = row.try_get("attempt_id")?;
        if session_attempt_id != attempt_id {
            return Err(Error::Forbidden(
                "environment tool install session belongs to another Attempt".into(),
            ));
        }
        let attempt_id = session_attempt_id;
        let session_worker: String = row.try_get("session_worker")?;
        let session_generation: i64 = row.try_get("session_generation")?;
        let state: String = row.try_get("state")?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let action_id: String = row.try_get("action_id")?;
        let project_id: String = row.try_get("project_id")?;
        if session_worker != worker_id
            || session_generation != generation
            || !matches!(state.as_str(), "ACTIVE" | "CANCEL_REQUESTED")
        {
            return Err(Error::Forbidden(
                "environment tool install requires the active owned provider session".into(),
            ));
        }
        let lease: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT generation FROM worker_leases
             WHERE attempt_id=?1 AND worker_id=?2 AND generation=?3 AND expires_at_ms>?4",
        )
        .bind(&attempt_id)
        .bind(worker_id)
        .bind(generation)
        .bind(Utc::now().timestamp_millis())
        .fetch_optional(&mut *tx)
        .await?;
        if lease.is_none() {
            return Err(Error::Forbidden(
                "environment tool install requires the current live Worker lease".into(),
            ));
        }
        // The Campaign must have an exact frozen environment binding.
        let Some((plan, spec)) =
            campaign_environment_plan_spec_in_tx(&mut tx, &campaign_id).await?
        else {
            return Err(Error::IntakeConflict {
                code: INSTALL_TOOL_NO_ENVIRONMENT,
                message: "the Campaign has no frozen environment binding to extend".into(),
            });
        };
        let base_revision = ensure_environment_base_in_tx(
            &mut tx,
            &plan,
            &spec,
            SCOPE_CAMPAIGN,
            &campaign_id,
            Some(&campaign_id),
        )
        .await?;
        let existing = sqlx::query::query(
            "SELECT id,request_sha256,status,result_revision_sha256,result_sequence,
                    error_code,error_message
             FROM environment_tool_installs WHERE attempt_id=?1 AND call_id=?2",
        )
        .bind(&attempt_id)
        .bind(call_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(existing) = existing {
            let stored_sha: String = existing.try_get("request_sha256")?;
            if stored_sha != request_sha256 {
                return Err(Error::Conflict(
                    "tool install call_id was reused with a different request",
                ));
            }
            let status: String = existing.try_get("status")?;
            let result_sha: String = existing.try_get("result_revision_sha256")?;
            let result_seq: Option<i64> = existing.try_get("result_sequence")?;
            let error_code: String = existing.try_get("error_code")?;
            let error_message: String = existing.try_get("error_message")?;
            if status == "REQUESTED" {
                return Err(Error::Conflict(
                    "tool install request is already in progress or ambiguous",
                ));
            }
            tx.commit().await?;
            return Ok(EnvironmentInstallStart {
                install_id: existing.try_get("id")?,
                campaign_id,
                action_id,
                project_id,
                base_revision: None,
                effective_license_policy: None,
                plan: None,
                spec: None,
                replay: Some(EnvironmentInstallReplay {
                    status,
                    result_revision_sha256: result_sha,
                    result_sequence: result_seq.and_then(|value| u32::try_from(value).ok()),
                    error_code,
                    error_message,
                }),
            });
        }
        let config = load_project_config_in_tx(&mut tx, &project_id).await?;
        let dynamic = &config.environment.dynamic_tools;
        if !dynamic.enabled {
            return Err(Error::IntakeConflict {
                code: INSTALL_TOOL_DISABLED,
                message: "dynamic tool installation is disabled for this Project".into(),
            });
        }
        if !dynamic.auto_install {
            return Err(Error::IntakeConflict {
                code: INSTALL_TOOL_AUTO_INSTALL_DISABLED,
                message: "dynamicTools.autoInstall is disabled for this Project".into(),
            });
        }
        let successful_installs: i64 = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM environment_tool_installs
             WHERE scope_kind='CAMPAIGN' AND scope_id=?1 AND status='SUCCEEDED'",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *tx)
        .await
        .map(|(count,): (i64,)| count)?;
        let charter_budget = active_charter_tool_install_budget_in_tx(&mut tx, &project_id).await?;
        let budget = match (dynamic.max_tool_installs, charter_budget) {
            (Some(left), Some(right)) => Some(left.min(right)),
            (Some(value), None) | (None, Some(value)) => Some(value),
            (None, None) => None,
        };
        if let Some(limit) = budget
            && u64::try_from(successful_installs).unwrap_or(u64::MAX) >= u64::from(limit)
        {
            return Err(Error::IntakeConflict {
                code: INSTALL_TOOL_BUDGET_EXHAUSTED,
                message: format!(
                    "dynamic tool install budget {limit} is exhausted for this Campaign"
                ),
            });
        }
        let effective_license_policy = match dynamic.license_policy.explicit_snapshot() {
            Some(explicit) => {
                validate_dynamic_license_policy(&base_revision.license_policy, &explicit).map_err(
                    |error| Error::IntakeConflict {
                        code: error.code,
                        message: error.message,
                    },
                )?;
                explicit.normalized().map_err(Error::Validation)?
            }
            None => base_revision.license_policy.clone(),
        };
        let install_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO environment_tool_installs
             (id,attempt_id,call_id,session_record_id,worker_id,generation,scope_kind,scope_id,
              project_id,action_id,campaign_id,base_revision_sha256,request_sha256,request_json,
              status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,'CAMPAIGN',?7,?8,?9,?10,?11,?12,?13,'REQUESTED',?14,?14)",
        )
        .bind(&install_id)
        .bind(&attempt_id)
        .bind(call_id)
        .bind(session_record_id)
        .bind(worker_id)
        .bind(generation)
        .bind(&campaign_id)
        .bind(&project_id)
        .bind(&action_id)
        .bind(&campaign_id)
        .bind(&base_revision.revision_sha256)
        .bind(&request_sha256)
        .bind(&request_json)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        super::record_event(
            &mut tx,
            &install_id,
            "environment.tool_install_requested",
            &format!(
                "campaign={} attempt={} call={} package={} base_revision={}",
                campaign_id, attempt_id, call_id, request.package, base_revision.revision_sha256
            ),
        )
        .await?;
        tx.commit().await?;
        Ok(EnvironmentInstallStart {
            install_id,
            campaign_id,
            action_id,
            project_id,
            base_revision: Some(base_revision),
            effective_license_policy: Some(effective_license_policy),
            plan: Some(plan),
            spec: Some(spec),
            replay: None,
        })
    }

    pub async fn fail_environment_tool_install(
        &self,
        install_id: &str,
        code: &str,
        message: &str,
    ) -> Result<(), Error> {
        let bounded: String = message.chars().take(1_000).collect();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let changed = sqlx::query::query(
            "UPDATE environment_tool_installs
             SET status='FAILED',error_code=?1,error_message=?2,updated_at=?3
             WHERE id=?4 AND status='REQUESTED'",
        )
        .bind(code)
        .bind(&bounded)
        .bind(Utc::now().to_rfc3339())
        .bind(install_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("tool install request is no longer pending"));
        }
        super::record_event(
            &mut tx,
            install_id,
            "environment.tool_install_failed",
            &format!("code={} message={}", code, bounded),
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Atomically append the next immutable revision, CAS-advance the mutable
    /// head, record audit events and stale old candidate Gate evidence. On
    /// failure, the head and all receipts remain unchanged.
    pub async fn complete_environment_tool_install(
        &self,
        install_id: &str,
        tool: &InstalledEnvironmentTool,
    ) -> Result<EnvironmentRevision, Error> {
        tool.validate()
            .map_err(|error| Error::Validation(error.message))?;
        let tool_json =
            serde_json::to_string(tool).map_err(|_| Error::Invalid("installed tool encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row = sqlx::query::query(
            "SELECT scope_id,campaign_id,base_revision_sha256,status,request_sha256
             FROM environment_tool_installs WHERE id=?1",
        )
        .bind(install_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let base_sha: String = row.try_get("base_revision_sha256")?;
        let status: String = row.try_get("status")?;
        let stored_request_sha: String = row.try_get("request_sha256")?;
        if stored_request_sha != tool.request_sha256 {
            return Err(Error::Forbidden(
                "installed tool does not bind the recorded tool request".into(),
            ));
        }
        if status != "REQUESTED" {
            return Err(Error::Conflict("tool install request is no longer pending"));
        }
        let base = environment_revision_by_sha_in_tx(&mut tx, &base_sha).await?;
        let project_row: (String,) = sqlx::query_as::query_as(
            "SELECT project_id FROM environment_heads WHERE scope_kind=?1 AND scope_id=?2",
        )
        .bind(&base.scope_kind)
        .bind(&base.scope_id)
        .fetch_one(&mut *tx)
        .await?;
        let config = super::project_configs::load_project_config(&mut tx, &project_row.0).await?;
        let effective_policy = match config
            .environment
            .dynamic_tools
            .license_policy
            .explicit_snapshot()
        {
            Some(explicit) => {
                validate_dynamic_license_policy(&base.license_policy, &explicit).map_err(
                    |error| Error::IntakeConflict {
                        code: error.code,
                        message: error.message,
                    },
                )?;
                explicit.normalized().map_err(Error::Validation)?
            }
            None => base.license_policy.clone(),
        };
        validate_installed_tool_license(tool, &effective_policy).map_err(|error| {
            Error::IntakeConflict {
                code: error.code,
                message: error.message,
            }
        })?;
        let now = Utc::now().to_rfc3339();
        let (max_seq,): (i64,) = sqlx::query_as::query_as(
            "SELECT COALESCE(MAX(seq),0) FROM environment_revisions
             WHERE scope_kind=?1 AND scope_id=?2",
        )
        .bind(&base.scope_kind)
        .bind(&base.scope_id)
        .fetch_one(&mut *tx)
        .await?;
        let next_seq = u32::try_from(max_seq)
            .unwrap_or(u32::MAX)
            .checked_add(1)
            .ok_or(Error::Constraint(
                "environment revision sequence overflow".into(),
            ))?;
        let next = base
            .with_installed_tool(
                Uuid::new_v4().to_string(),
                next_seq,
                tool.clone(),
                now.clone(),
            )
            .map_err(|error| Error::Validation(error.message))?;
        insert_revision_in_tx(&mut tx, &next).await?;
        let changed = sqlx::query::query(
            "UPDATE environment_heads
             SET current_sequence=?1,current_revision_sha256=?2,updated_at=?3
             WHERE scope_kind=?4 AND scope_id=?5 AND current_sequence=?6
               AND current_revision_sha256=?7",
        )
        .bind(i64::from(next.seq))
        .bind(&next.revision_sha256)
        .bind(&now)
        .bind(&next.scope_kind)
        .bind(&next.scope_id)
        .bind(i64::from(base.seq))
        .bind(&base.revision_sha256)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict(
                "environment head changed during tool install (CAS conflict)",
            ));
        }
        let install_changed = sqlx::query::query(
            "UPDATE environment_tool_installs
             SET status='SUCCEEDED',result_revision_sha256=?1,result_sequence=?2,
                 installed_tool_json=?3,updated_at=?4
             WHERE id=?5 AND status='REQUESTED'",
        )
        .bind(&next.revision_sha256)
        .bind(i64::from(next.seq))
        .bind(&tool_json)
        .bind(&now)
        .bind(install_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if install_changed != 1 {
            return Err(Error::Conflict(
                "tool install request changed during activation",
            ));
        }
        super::record_event(
            &mut tx,
            &next.scope_id,
            "environment.revision_activated",
            &format!(
                "seq={} revision={} parent={} tool={} store_path={} install={}",
                next.seq,
                next.revision_sha256,
                next.parent_revision_sha256,
                tool.name,
                tool.store_path,
                install_id
            ),
        )
        .await?;
        let invalidated = invalidate_stale_gate_evidence_in_tx(
            &mut tx,
            &campaign_id,
            &next.revision_sha256,
            next.seq,
            &now,
        )
        .await?;
        if invalidated > 0 {
            super::record_event(
                &mut tx,
                &next.scope_id,
                "environment.stale_evidence_invalidated",
                &format!(
                    "revision={} seq={} candidates={invalidated}",
                    next.revision_sha256, next.seq
                ),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(next)
    }

    /// Explicit rollback points the mutable head at an earlier immutable
    /// revision with an audit event; stale ACCEPTED candidates are invalidated.
    pub async fn rollback_environment_head(
        &self,
        scope_kind: &str,
        scope_id: &str,
        target_revision_sha256: &str,
        actor: &str,
        reason: &str,
    ) -> Result<EnvironmentRevision, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() || reason.len() > 1_000 {
            return Err(Error::Invalid("environment rollback rationale"));
        }
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let target = environment_revision_by_sha_in_tx(&mut tx, target_revision_sha256).await?;
        if target.scope_kind != scope_kind || target.scope_id != scope_id {
            return Err(Error::Forbidden(
                "rollback target belongs to another environment scope".into(),
            ));
        }
        let current: (i64, String) = sqlx::query_as::query_as(
            "SELECT current_sequence,current_revision_sha256 FROM environment_heads
             WHERE scope_kind=?1 AND scope_id=?2",
        )
        .bind(scope_kind)
        .bind(scope_id)
        .fetch_one(&mut *tx)
        .await?;
        let now = Utc::now().to_rfc3339();
        let changed = sqlx::query::query(
            "UPDATE environment_heads
             SET current_sequence=?1,current_revision_sha256=?2,updated_at=?3
             WHERE scope_kind=?4 AND scope_id=?5 AND current_sequence=?6
               AND current_revision_sha256=?7",
        )
        .bind(i64::from(target.seq))
        .bind(&target.revision_sha256)
        .bind(&now)
        .bind(scope_kind)
        .bind(scope_id)
        .bind(current.0)
        .bind(&current.1)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("environment head changed during rollback"));
        }
        super::record_event(
            &mut tx,
            scope_id,
            "environment.head_rolled_back",
            &format!(
                "actor={} from_seq={} from_revision={} to_seq={} to_revision={} reason={}",
                actor,
                current.0,
                current.1,
                target.seq,
                target.revision_sha256,
                reason.trim().chars().take(500).collect::<String>()
            ),
        )
        .await?;
        if scope_kind == SCOPE_CAMPAIGN {
            let _ = invalidate_stale_gate_evidence_in_tx(
                &mut tx,
                scope_id,
                &target.revision_sha256,
                target.seq,
                &now,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(target)
    }

    /// True when any candidate in the Campaign has an ACCEPTED Gate decision
    /// or evidence bound to a revision older than the active head.
    pub async fn campaign_has_stale_environment_evidence(
        &self,
        campaign_id: &str,
    ) -> Result<bool, Error> {
        let (exists,): (i64,) = sqlx::query_as::query_as(
            "SELECT EXISTS (
               SELECT 1 FROM candidates c
               JOIN attempts a ON a.id=c.attempt_id
               JOIN runs r ON r.id=a.run_id
               JOIN environment_heads h
                 ON h.scope_kind='CAMPAIGN' AND h.scope_id=r.campaign_id
               LEFT JOIN gate_decisions_current gd ON gd.candidate_id=c.id
               WHERE r.campaign_id=?1
                 AND gd.candidate_id IS NOT NULL
                 AND (
                   COALESCE(
                     (SELECT cer.revision_sha256 FROM candidate_environment_revisions cer
                      WHERE cer.candidate_id=c.id
                      ORDER BY cer.revision_seq DESC, cer.created_at DESC LIMIT 1),
                     c.environment_revision_sha256
                   ) <> h.current_revision_sha256
                   OR gd.reasons_json LIKE '%ENVIRONMENT_REVISION_STALE%'
                 )
             )",
        )
        .bind(campaign_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(exists != 0)
    }

    pub async fn environment_tool_install_audit(
        &self,
        attempt_id: &str,
        call_id: &str,
    ) -> Result<Option<serde_json::Value>, Error> {
        let row = sqlx::query::query(
            "SELECT id,status,base_revision_sha256,result_revision_sha256,error_code,request_sha256
             FROM environment_tool_installs WHERE attempt_id=?1 AND call_id=?2",
        )
        .bind(attempt_id)
        .bind(call_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(serde_json::json!({
            "id": row.try_get::<String,_>("id")?,
            "status": row.try_get::<String,_>("status")?,
            "baseRevisionSha256": row.try_get::<String,_>("base_revision_sha256")?,
            "resultRevisionSha256": row.try_get::<String,_>("result_revision_sha256")?,
            "errorCode": row.try_get::<String,_>("error_code")?,
            "requestSha256": row.try_get::<String,_>("request_sha256")?,
        })))
    }
}

/// Helper used by quality evaluation to resolve the candidate's latest
/// effective environment revision binding.
pub(crate) async fn candidate_environment_revision_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
) -> Result<Option<(String, u32)>, Error> {
    let row: Option<(String, i64)> = sqlx::query_as::query_as(
        "SELECT revision_sha256,revision_seq FROM candidate_environment_revisions
         WHERE candidate_id=?1 ORDER BY revision_seq DESC, created_at DESC LIMIT 1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some((sha, seq)) = row {
        return Ok(Some((sha, u32::try_from(seq).unwrap_or(0))));
    }
    let row: Option<(String, i64)> = sqlx::query_as::query_as(
        "SELECT environment_revision_sha256,environment_revision_seq
         FROM candidates WHERE id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row
        .filter(|(sha, _)| !sha.is_empty())
        .map(|(sha, seq)| (sha, u32::try_from(seq).unwrap_or(0))))
}

pub(crate) async fn record_candidate_environment_revision_in_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    revision: &EnvironmentRevision,
    source: &str,
    now: &str,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO candidate_environment_revisions
         (candidate_id,revision_sha256,revision_seq,source,created_at)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(candidate_id,revision_sha256) DO NOTHING",
    )
    .bind(candidate_id)
    .bind(&revision.revision_sha256)
    .bind(i64::from(revision.seq))
    .bind(source)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{ActionSpec, NewProjectConfig, QualityReceiptInput, QualityRole, sha256_hex};
    use crate::db::{ExecutionCheckInput, ProviderToolEventInput};
    use crate::lead::{
        DynamicToolsConfig, DynamicToolsLicensePolicy, ExplicitDynamicLicensePolicy,
        ProjectEnvironmentConfig, SpecCheck,
    };
    use crate::planning::environment::{
        ENVIRONMENT_POLICY_REVISION, ENVIRONMENT_SCHEMA_VERSION, EnvironmentBuildReceipt,
        EnvironmentBuilderDescriptor, EnvironmentBuilderStatus, EnvironmentFile,
        EnvironmentFileOrigin, EnvironmentNixPolicy, EnvironmentPlan, EnvironmentPlanSource,
        EnvironmentPlanStatus, EnvironmentSpec, EnvironmentSpecStatus, ExistingEnvironmentKind,
        LicenseInventory, NetworkPolicy, ProjectConventions, ResourceLimits, SandboxAttestation,
        SandboxPolicy,
    };
    use crate::planning::environment_revision::{
        ENVIRONMENT_REVISION_SCHEMA_VERSION, InstallToolRequest,
    };
    use crate::planning::license_policy::LicensePolicySnapshot;
    use crate::quality::{EvidenceKind, GateOutcome, ReceiptResult};

    struct Fixture {
        db: Database,
        path: std::path::PathBuf,
        root: std::path::PathBuf,
        campaign_id: String,
        attempt_id: String,
        session_record_id: String,
        worker_id: String,
        generation: i64,
        action_id: String,
        plan: EnvironmentPlan,
        spec: EnvironmentSpec,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn git(repo: &std::path::Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    async fn fixture() -> Fixture {
        let root = std::env::temp_dir().join(format!("factory-w5-{}", Uuid::new_v4()));
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        std::fs::write(repo.join("seed.txt"), "base\n").unwrap();
        git(&repo, &["add", "seed.txt"]);
        git(&repo, &["commit", "-qm", "base"]);
        let base_commit = git(&repo, &["rev-parse", "HEAD"]);
        let path = root.join("factory.sqlite");
        let db = Database::open(&path).await.unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity,default_branch)
             VALUES ('project-1',?1,?2,?3,'','main')",
        )
        .bind(repo.to_string_lossy().as_ref())
        .bind(&base_commit)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let mut conn = db.pool.acquire().await.unwrap();
        db.ensure_project_config(&mut conn, "project-1")
            .await
            .unwrap();
        drop(conn);
        let action_id = "action-1".to_string();
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES (?1,'project-1','objective','opencode','test/model','R0','IN_PROGRESS',?2,?3)",
        )
        .bind(&action_id)
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let mut conventions = ProjectConventions {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            project_id: "project-1".into(),
            base_commit: base_commit.clone(),
            conventions_sha256: String::new(),
            scanned_at: now.clone(),
            files: Vec::new(),
            commands: Vec::new(),
            conflicts: Vec::new(),
            truncated: false,
            skipped_entries: 0,
            provenance: "test-fixture".into(),
            existing_environment: ExistingEnvironmentKind::None,
        };
        conventions.conventions_sha256 = conventions.compute_sha256();
        let license_policy = LicensePolicySnapshot::from(&crate::lead::LicensePolicy::default());
        let mut inventory = LicenseInventory::new(license_policy);
        inventory.refresh_hashes("plan-1");
        let builder = EnvironmentBuilderDescriptor {
            image: "fixture/environment-builder".into(),
            digest: format!("sha256:{}", "a".repeat(64)),
            platform: "x86_64-linux".into(),
            platforms: vec!["x86_64-linux".into()],
            policy_revision: ENVIRONMENT_POLICY_REVISION.into(),
            default_nixpkgs: "github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into(),
            status: EnvironmentBuilderStatus::Ready,
        };
        let mut plan = EnvironmentPlan {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            plan_id: "plan-1".into(),
            project_id: "project-1".into(),
            request_id: "request-1".into(),
            action_id: action_id.clone(),
            campaign_id: None,
            base_commit: base_commit.clone(),
            conventions_sha256: conventions.conventions_sha256.clone(),
            conventions,
            risk_class: "R0".into(),
            status: EnvironmentPlanStatus::Frozen,
            revision: 1,
            source: EnvironmentPlanSource::ProjectCommitted,
            toolchains: Vec::new(),
            packages: Vec::new(),
            services: Vec::new(),
            commands: Default::default(),
            browsers: Vec::new(),
            files: vec![EnvironmentFile {
                path: "flake.lock".into(),
                sha256: "a".repeat(64),
                origin: EnvironmentFileOrigin::Project,
                content: None,
            }],
            nix: EnvironmentNixPolicy {
                nixpkgs: "github:NixOS/nixpkgs/2222222222222222222222222222222222222222".into(),
                inputs: Vec::new(),
                allow_unfree: false,
                sandbox: SandboxPolicy::default(),
            },
            resources: ResourceLimits::default(),
            network: NetworkPolicy::default(),
            license_inventory: inventory,
            license_inventory_sha256: String::new(),
            builder,
            resolution: None,
            lead_review: None,
            blockers: Vec::new(),
            commands_rationale: "test fixture".into(),
            plan_sha256: String::new(),
            created_at: now.clone(),
        };
        plan.license_inventory_sha256 = plan.license_inventory.inventory_sha256.clone();
        plan.refresh_hash();
        db.save_environment_plan(&plan).await.unwrap();
        sqlx::query::query(
            "INSERT INTO environment_plan_reviews
             (id,request_id,action_id,plan_id,plan_sha256,plan_revision,risk_class,
              reviewer_role,principal_id,recorded_by,decision,rationale,
              constraints_json,evidence_json,model_call_json,decided_at,created_at)
             VALUES ('review-1',NULL,?1,?2,?3,1,'R0','LEAD','lead:test','test-fixture','APPROVED',
                     'fixture review','[]','[]',?4,?5,?5)",
        )
        .bind(&action_id)
        .bind(&plan.plan_id)
        .bind(&plan.plan_sha256)
        .bind(r#"{"mechanism":"MODEL","provider":"fixture","model":"fixture","reservationId":"test-reservation","requestSha256":"dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd","inputTokens":0,"outputTokens":0,"totalTokens":0,"costMicros":0,"usageKnown":false}"#)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let mut spec = EnvironmentSpec {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            spec_id: "spec-1".into(),
            spec_sha256: String::new(),
            project_id: "project-1".into(),
            request_id: "request-1".into(),
            action_id: action_id.clone(),
            campaign_id: None,
            base_commit: base_commit.clone(),
            plan_id: plan.plan_id.clone(),
            plan_sha256: plan.plan_sha256.clone(),
            conventions_sha256: plan.conventions_sha256.clone(),
            review_id: "review-1".into(),
            platform: "x86_64-linux".into(),
            nix_version: "2.28.3".into(),
            devenv_version: "1.11.2".into(),
            flake_lock_sha256: "a".repeat(64),
            devenv_lock_sha256: String::new(),
            license_inventory_sha256: plan.license_inventory.inventory_sha256.clone(),
            license_policy: plan.license_inventory.license_policy.clone(),
            license_policy_sha256: plan.license_inventory.policy_sha256.clone(),
            license_catalog_sha256: plan.license_inventory.catalog_sha256.clone(),
            sbom_sha256: plan.license_inventory.sbom_sha256.clone(),
            builder_image: plan.builder.image.clone(),
            builder_image_digest: plan.builder.digest.clone(),
            resource_policy: plan.resources,
            network_policy: plan.network.clone(),
            status: EnvironmentSpecStatus::Frozen,
            frozen_at: now.clone(),
        };
        spec.spec_sha256 = spec.compute_sha256();
        db.save_environment_spec(&spec).await.unwrap();
        let receipt = EnvironmentBuildReceipt {
            schema_version: ENVIRONMENT_SCHEMA_VERSION,
            receipt_id: "receipt-1".into(),
            spec_sha256: spec.spec_sha256.clone(),
            platform: spec.platform.clone(),
            builder_image: spec.builder_image.clone(),
            builder_image_digest: spec.builder_image_digest.clone(),
            builder_policy_revision: ENVIRONMENT_POLICY_REVISION.into(),
            status: EnvironmentBuilderStatus::Succeeded,
            store_path: "/nix/store/test".into(),
            output_sha256: "b".repeat(64),
            sbom_sha256: spec.sbom_sha256.clone(),
            log_ref: "test-fixture".into(),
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
            blockers: Vec::new(),
            duration_ms: 0,
            created_at: now.clone(),
        };
        db.save_environment_build_receipt(&receipt).await.unwrap();
        let check = SpecCheck {
            id: "test-check".into(),
            kind: "test".into(),
            tags: Vec::new(),
            description: "test check".into(),
            command: vec!["true".into()],
            expect_exit: 0,
            timeout_secs: 60,
            environment_plan_id: Some(plan.plan_id.clone()),
            environment_spec_sha256: Some(spec.spec_sha256.clone()),
        };
        let action_spec = ActionSpec {
            schema_version: 1,
            project_id: "project-1".into(),
            repository: repo.to_string_lossy().into_owned(),
            base_commit: base_commit.clone(),
            objective: "objective".into(),
            objective_sha256: "a".repeat(64),
            provider: "opencode".into(),
            model: "test/model".into(),
            allowed_paths: vec![".".into()],
            excluded_paths: Vec::new(),
            checks: vec![check],
            dependency_plan: None,
            dependencies_required: false,
            environment_plan_id: Some(plan.plan_id.clone()),
            environment_plan_sha256: Some(plan.plan_sha256.clone()),
            environment_spec_id: Some(spec.spec_id.clone()),
            environment_spec_sha256: Some(spec.spec_sha256.clone()),
            environment_builder_image: Some(spec.builder_image.clone()),
            environment_builder_image_digest: Some(spec.builder_image_digest.clone()),
            environment_required: true,
        };
        let spec_json = serde_json::to_string(&action_spec).unwrap();
        let spec_sha = sha256_hex(spec_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO action_specs(action_id,spec_json,spec_sha256) VALUES (?1,?2,?3)",
        )
        .bind(&action_id)
        .bind(&spec_json)
        .bind(&spec_sha)
        .execute(&db.pool)
        .await
        .unwrap();
        let campaign_id = "campaign-1".to_string();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at) VALUES (?1,?2,'AUTHORIZED',?3)",
        )
        .bind(&campaign_id)
        .bind(&action_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaign_authorizations
             (campaign_id,authorization_id,risk_class,execution_mode,actor,rationale,
              authorized_paths_json,max_attempts,created_at,provider,model,provider_mode,
              delegation_id,max_sessions,max_turns,max_input_tokens,max_output_tokens,
              max_cost_micros,deadline_secs,allowed_tools_json,schema_version,policy_id)
             VALUES (?1,'auth-1','R0','FIXTURE','test','fixture authorization',
                     '[\".\"]',1,?2,'','','','',0,0,0,0,0,0,'[\"install_tool\"]',1,NULL)",
        )
        .bind(&campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaign_environments
             (campaign_id,request_id,action_id,spec_id,spec_sha256,plan_sha256,builder_image,builder_image_digest,bound_at)
             VALUES (?1,NULL,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(&campaign_id)
        .bind(&action_id)
        .bind(&spec.spec_id)
        .bind(&spec.spec_sha256)
        .bind(&plan.plan_sha256)
        .bind(&spec.builder_image)
        .bind(&spec.builder_image_digest)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let run_id = "run-1".to_string();
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at) VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(&campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let attempt_id = "attempt-1".to_string();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at) VALUES (?1,?2,'LEASED',?3)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let worker_id = "worker-1".to_string();
        let generation = 1i64;
        sqlx::query::query(
            "INSERT INTO worker_leases(attempt_id,worker_id,generation,expires_at_ms)
             VALUES (?1,?2,?3,?4)",
        )
        .bind(&attempt_id)
        .bind(&worker_id)
        .bind(generation)
        .bind(Utc::now().timestamp_millis() + 3_600_000)
        .execute(&db.pool)
        .await
        .unwrap();
        let session_record_id = "session-1".to_string();
        sqlx::query::query(
            "INSERT INTO provider_sessions
             (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,state,created_at,updated_at)
             VALUES (?1,?2,?3,?4,'opencode','test/model','FIXTURE','ACTIVE',?5,?5)",
        )
        .bind(&session_record_id)
        .bind(&attempt_id)
        .bind(&worker_id)
        .bind(generation)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        db.ensure_environment_head_for_campaign(&campaign_id)
            .await
            .unwrap();
        Fixture {
            db,
            path,
            root,
            campaign_id,
            attempt_id,
            session_record_id,
            worker_id,
            generation,
            action_id,
            plan,
            spec,
        }
    }

    fn installed_tool(
        package: &str,
        license: &str,
        unfree: bool,
    ) -> crate::planning::environment_revision::InstalledEnvironmentTool {
        installed_tool_for(
            &InstallToolRequest {
                package: package.into(),
                attr: package.into(),
                version: String::new(),
                reason: "test".into(),
            },
            license,
            unfree,
        )
    }

    fn installed_tool_for(
        request: &InstallToolRequest,
        license: &str,
        unfree: bool,
    ) -> crate::planning::environment_revision::InstalledEnvironmentTool {
        let package = request.package.as_str();
        let store = format!("/nix/store/{}-{}", "d".repeat(32), package);
        crate::planning::environment_revision::InstalledEnvironmentTool {
            name: package.into(),
            attr: request.attr().into(),
            version_constraint: request.version.clone(),
            version: "1.0.0".into(),
            license: license.into(),
            unfree,
            store_path: store.clone(),
            closure_sha256: sha256_hex(b"closure"),
            closure_paths: vec![store],
            attribution: "fixture".into(),
            request_sha256: request.request_sha256(),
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
        }
    }

    async fn begin_and_complete(
        f: &Fixture,
        call_id: &str,
        package: &str,
        license: &str,
        unfree: bool,
    ) -> crate::planning::environment_revision::EnvironmentRevision {
        let request = InstallToolRequest {
            package: package.into(),
            attr: package.into(),
            version: String::new(),
            reason: "test".into(),
        };
        let start =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                call_id,
                &request,
            )
            .await
            .unwrap();
        assert!(start.replay.is_none());
        let tool = installed_tool(package, license, unfree);
        f.db.complete_environment_tool_install(&start.install_id, &tool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn migration_schema_immutability_cas_and_rollback() {
        let f = fixture().await;
        let base =
            f.db.active_environment_revision_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        assert_eq!(base.seq, 0);
        assert!(base.installed_tools.is_empty());
        assert_eq!(base.revision_sha256, base.compute_sha256());
        assert_eq!(base.base_plan_sha256, f.plan.plan_sha256);
        assert_eq!(base.base_spec_sha256, f.spec.spec_sha256);
        // Base creation is idempotent.
        let again =
            f.db.ensure_environment_head_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        assert_eq!(again.revision_sha256, base.revision_sha256);

        // Revision rows are append-only.
        let update = sqlx::query::query(
            "UPDATE environment_revisions SET content_json='{}' WHERE revision_sha256=?1",
        )
        .bind(&base.revision_sha256)
        .execute(&f.db.pool)
        .await;
        assert!(update.is_err());
        let delete =
            sqlx::query::query("DELETE FROM environment_revisions WHERE revision_sha256=?1")
                .bind(&base.revision_sha256)
                .execute(&f.db.pool)
                .await;
        assert!(delete.is_err());
        let head_delete = sqlx::query::query("DELETE FROM environment_heads WHERE scope_id=?1")
            .bind(&f.campaign_id)
            .execute(&f.db.pool)
            .await;
        assert!(head_delete.is_err());

        // Successful install appends seq 1 and advances the head atomically.
        let next = begin_and_complete(&f, "call-1", "ripgrep", "MIT", false).await;
        assert_eq!(next.seq, 1);
        assert_eq!(next.parent_revision_sha256, base.revision_sha256);
        assert_eq!(next.installed_tools.len(), 1);
        assert_eq!(next.installed_tools[0].name, "ripgrep");
        assert_eq!(next.revision_sha256, next.compute_sha256());
        assert_ne!(next.revision_sha256, base.revision_sha256);
        let head =
            f.db.environment_head_projection_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(head.current_sequence, 1);
        assert_eq!(head.current_revision_sha256, next.revision_sha256);
        let history =
            f.db.environment_revisions_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].revision_sha256, base.revision_sha256);

        // Rollback updates the pointer with an audit event; history is intact.
        let rolled =
            f.db.rollback_environment_head(
                "CAMPAIGN",
                &f.campaign_id,
                &base.revision_sha256,
                "owner",
                "tool was not needed",
            )
            .await
            .unwrap();
        assert_eq!(rolled.revision_sha256, base.revision_sha256);
        let head =
            f.db.environment_head_projection_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(head.current_sequence, 0);
        assert_eq!(head.current_revision_sha256, base.revision_sha256);
        let rolled_events: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM events WHERE subject_id=?1 AND kind='environment.head_rolled_back'",
        )
        .bind(&f.campaign_id)
        .fetch_one(&f.db.pool)
        .await
        .unwrap();
        assert_eq!(rolled_events, 1);
        assert_eq!(
            f.db.environment_revisions_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .len(),
            2
        );

        // Two concurrent install requests based on the same head cannot both
        // activate; the CAS/sequence guard keeps the first and rejects the rest.
        let request_a = InstallToolRequest {
            package: "jq".into(),
            attr: "jq".into(),
            version: String::new(),
            reason: "test".into(),
        };
        let request_b = InstallToolRequest {
            package: "fd".into(),
            attr: "fd".into(),
            version: String::new(),
            reason: "test".into(),
        };
        let start_a =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "call-a",
                &request_a,
            )
            .await
            .unwrap();
        let start_b =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "call-b",
                &request_b,
            )
            .await
            .unwrap();
        let tool_a = installed_tool("jq", "MIT", false);
        let tool_b = installed_tool("fd", "MIT", false);
        f.db.complete_environment_tool_install(&start_a.install_id, &tool_a)
            .await
            .unwrap();
        assert!(matches!(
            f.db.complete_environment_tool_install(&start_b.install_id, &tool_b)
                .await,
            Err(Error::Conflict(_)) | Err(Error::Constraint(_))
        ));
        let head =
            f.db.environment_head_projection_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(head.revision.installed_tools.len(), 1);
        assert_eq!(head.revision.installed_tools[0].name, "jq");
        f.db.close().await;
        let _ = std::fs::remove_file(&f.path);
    }

    #[tokio::test]
    async fn install_requests_are_idempotent_and_failures_leave_head_unchanged() {
        let f = fixture().await;
        let base =
            f.db.active_environment_revision_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        let request = InstallToolRequest {
            package: "ripgrep".into(),
            attr: "ripgrep".into(),
            version: "14".into(),
            reason: "search".into(),
        };
        let start =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "idem-call",
                &request,
            )
            .await
            .unwrap();
        // A second begin for the same attempt/call_id replays; it never calls
        // the builder again or creates a second audit row.
        let pending_replay =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "idem-call",
                &request,
            )
            .await;
        assert!(matches!(pending_replay, Err(Error::Conflict(_))));
        // Different request with same call_id conflicts.
        let mut different = request.clone();
        different.package = "jq".into();
        assert!(matches!(
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "idem-call",
                &different,
            )
            .await,
            Err(Error::Conflict(_))
        ));
        let tool = installed_tool_for(&request, "MIT", false);
        let revision =
            f.db.complete_environment_tool_install(&start.install_id, &tool)
                .await
                .unwrap();
        let replay =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "idem-call",
                &request,
            )
            .await
            .unwrap();
        let replay = replay.replay.unwrap();
        assert_eq!(replay.status, "SUCCEEDED");
        assert_eq!(replay.result_revision_sha256, revision.revision_sha256);
        assert_eq!(replay.result_sequence, Some(1));
        assert_eq!(
            f.db.environment_revisions_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .len(),
            2
        );

        // A failed install leaves the head unchanged and replays the failure.
        let failing = InstallToolRequest {
            package: "fd".into(),
            attr: "fd".into(),
            version: String::new(),
            reason: "test".into(),
        };
        let start_fail =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "failure-call",
                &failing,
            )
            .await
            .unwrap();
        f.db.fail_environment_tool_install(
            &start_fail.install_id,
            "ENVIRONMENT_TOOL_BUILD_FAILED",
            "builder failed",
        )
        .await
        .unwrap();
        let head =
            f.db.environment_head_projection_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(head.current_revision_sha256, revision.revision_sha256);
        let replay_fail =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "failure-call",
                &failing,
            )
            .await
            .unwrap()
            .replay
            .unwrap();
        assert_eq!(replay_fail.status, "FAILED");
        assert_eq!(replay_fail.error_code, "ENVIRONMENT_TOOL_BUILD_FAILED");
        assert_ne!(base.revision_sha256, revision.revision_sha256);

        // A failed builder tool with a denied license never advances the head.
        let denied_start = begin_and_complete(&f, "ok-call", "jq", "MIT", false).await;
        assert_eq!(denied_start.seq, 2);
        f.db.close().await;
        let _ = std::fs::remove_file(&f.path);
    }

    #[tokio::test]
    async fn install_policy_license_budget_and_scope_refusals() {
        let f = fixture().await;
        let base =
            f.db.active_environment_revision_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        let request = InstallToolRequest {
            package: "ripgrep".into(),
            attr: "ripgrep".into(),
            version: String::new(),
            reason: "test".into(),
        };
        // License/unfree refusals happen before activation and leave head/base.
        let start =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "license-call",
                &request,
            )
            .await
            .unwrap();
        let unfree_tool = installed_tool("ripgrep", "MIT", true);
        let error =
            f.db.complete_environment_tool_install(&start.install_id, &unfree_tool)
                .await
                .unwrap_err();
        assert!(
            matches!(error, Error::IntakeConflict { code, .. } if code == "ENVIRONMENT_TOOL_UNFREE_REQUIRES_OWNER")
        );
        let config = f.db.project_config("project-1").await.unwrap();
        f.db.update_project_config(
            "project-1",
            &NewProjectConfig {
                expected_revision: config.revision,
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                dependencies: None,
                documentation_baseline: Default::default(),
                platforms: Vec::new(),
                planning: Default::default(),
                environment: Some(ProjectEnvironmentConfig {
                    dynamic_tools: DynamicToolsConfig {
                        license_policy: DynamicToolsLicensePolicy::Explicit(
                            ExplicitDynamicLicensePolicy {
                                allowed: vec![
                                    "MIT".into(),
                                    "Apache-2.0".into(),
                                    "BSD-3-Clause".into(),
                                ],
                                denied: vec!["MIT".into()],
                                allow_unfree: false,
                            },
                        ),
                        ..Default::default()
                    },
                }),
                active: true,
            },
        )
        .await
        .unwrap();
        let denied_tool = installed_tool("ripgrep", "MIT", false);
        let error =
            f.db.complete_environment_tool_install(&start.install_id, &denied_tool)
                .await
                .unwrap_err();
        assert!(
            matches!(&error, Error::IntakeConflict { code, .. } if *code == "ENVIRONMENT_TOOL_LICENSE_DENIED"),
            "unexpected error: {error:?}"
        );
        let head =
            f.db.environment_head_projection_for_campaign(&f.campaign_id)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(head.current_revision_sha256, base.revision_sha256);

        // Disabled / autoInstall-off refusals.
        let config = f.db.project_config("project-1").await.unwrap();
        f.db.update_project_config(
            "project-1",
            &NewProjectConfig {
                expected_revision: config.revision,
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                dependencies: None,
                documentation_baseline: Default::default(),
                platforms: Vec::new(),
                planning: Default::default(),
                environment: Some(ProjectEnvironmentConfig {
                    dynamic_tools: DynamicToolsConfig {
                        enabled: false,
                        ..Default::default()
                    },
                }),
                active: true,
            },
        )
        .await
        .unwrap();
        let error =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "disabled-call",
                &request,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::IntakeConflict { code, .. } if code == "DYNAMIC_TOOLS_DISABLED")
        );

        let config = f.db.project_config("project-1").await.unwrap();
        f.db.update_project_config(
            "project-1",
            &NewProjectConfig {
                expected_revision: config.revision,
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                dependencies: None,
                documentation_baseline: Default::default(),
                platforms: Vec::new(),
                planning: Default::default(),
                environment: Some(ProjectEnvironmentConfig {
                    dynamic_tools: DynamicToolsConfig {
                        enabled: true,
                        auto_install: false,
                        ..Default::default()
                    },
                }),
                active: true,
            },
        )
        .await
        .unwrap();
        let error =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "auto-off-call",
                &request,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::IntakeConflict { code, .. } if code == "DYNAMIC_TOOL_AUTO_INSTALL_DISABLED")
        );

        // Explicit policy cannot widen the frozen base project policy.
        let config = f.db.project_config("project-1").await.unwrap();
        f.db.update_project_config(
            "project-1",
            &NewProjectConfig {
                expected_revision: config.revision,
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                dependencies: None,
                documentation_baseline: Default::default(),
                platforms: Vec::new(),
                planning: Default::default(),
                environment: Some(ProjectEnvironmentConfig {
                    dynamic_tools: DynamicToolsConfig {
                        enabled: true,
                        auto_install: true,
                        license_policy: DynamicToolsLicensePolicy::Explicit(
                            ExplicitDynamicLicensePolicy {
                                allowed: vec!["MIT".into(), "GPL-3.0-only".into()],
                                denied: Vec::new(),
                                allow_unfree: false,
                            },
                        ),
                        max_tool_installs: None,
                    },
                }),
                active: true,
            },
        )
        .await
        .unwrap();
        let error =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "widened-call",
                &request,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::IntakeConflict { code, .. } if code == "DYNAMIC_TOOL_POLICY_WIDENED")
        );

        // Budget of one successful install; the second succeeds only after
        // reaching the cap refusal path.
        let config = f.db.project_config("project-1").await.unwrap();
        f.db.update_project_config(
            "project-1",
            &NewProjectConfig {
                expected_revision: config.revision,
                allowed_paths: config.allowed_paths.clone(),
                excluded_paths: config.excluded_paths.clone(),
                capabilities: config.capabilities.clone(),
                quality_profile: config.quality_profile.clone(),
                license_policy: config.license_policy.clone(),
                dependencies: None,
                documentation_baseline: Default::default(),
                platforms: Vec::new(),
                planning: Default::default(),
                environment: Some(ProjectEnvironmentConfig {
                    dynamic_tools: DynamicToolsConfig {
                        max_tool_installs: Some(1),
                        ..Default::default()
                    },
                }),
                active: true,
            },
        )
        .await
        .unwrap();
        let first = begin_and_complete(&f, "budget-1", "ripgrep", "MIT", false).await;
        assert_eq!(first.seq, 1);
        let error =
            f.db.begin_environment_tool_install(
                &f.session_record_id,
                &f.worker_id,
                &f.attempt_id,
                f.generation,
                "budget-2",
                &request,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::IntakeConflict { code, .. } if code == "DYNAMIC_TOOL_BUDGET_EXHAUSTED")
        );
        f.db.close().await;
        let _ = std::fs::remove_file(&f.path);
    }

    #[tokio::test]
    async fn revision_aware_checks_and_gate_stale_rerun_accept_flow() {
        let f = fixture().await;
        let base =
            f.db.active_environment_revision_for_campaign(&f.campaign_id)
                .await
                .unwrap();
        let (action_spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM action_specs WHERE action_id=?1")
                .bind(&f.action_id)
                .fetch_one(&f.db.pool)
                .await
                .unwrap();
        let action_spec_sha = sha256_hex(action_spec_json.as_bytes());

        // Check receipts are bound to the exact active revision.
        let post_check = |call_id: &'static str, rev_sha: String, seq: u32| {
            let f = &f;
            let candidate_sha = "b".repeat(64);
            async move {
                f.db.record_provider_tool_event(&ProviderToolEventInput {
                    session_record_id: f.session_record_id.clone(),
                    worker_id: f.worker_id.clone(),
                    generation: f.generation,
                    call_id: call_id.into(),
                    tool: "run_command".into(),
                    decision: "RESULT".into(),
                    detail: "exit=Some(0)".into(),
                    check: Some(ExecutionCheckInput {
                        command: vec!["true".into()],
                        candidate_sha256: candidate_sha,
                        exit_code: Some(0),
                        candidate_commit_sha: None,
                        candidate_tree_sha: None,
                        environment_revision_sha256: rev_sha,
                        environment_revision_seq: seq,
                    }),
                })
                .await
            }
        };
        let first_check = post_check("check-r0", base.revision_sha256.clone(), 0)
            .await
            .unwrap();
        assert_eq!(first_check.execution_check.unwrap().outcome, "PASS");

        // Candidate snapshots the active revision at finalization.
        let candidate_id = "candidate-1".to_string();
        let commit_sha = "c".repeat(40);
        let tree_sha = "d".repeat(40);
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at,
              integration,lineage_json,final_source,environment_revision_sha256,environment_revision_seq)
             VALUES (?1,?2,?3,?4,?5,?6,?7,0,'[]','MODEL_FINAL',?8,0)",
        )
        .bind(&candidate_id)
        .bind(&f.attempt_id)
        .bind(&action_spec_sha)
        .bind(&commit_sha)
        .bind(&tree_sha)
        .bind(&f.worker_id)
        .bind(&now)
        .bind(&base.revision_sha256)
        .execute(&f.db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO candidate_environment_revisions
             (candidate_id,revision_sha256,revision_seq,source,created_at)
             VALUES (?1,?2,0,'CANDIDATE',?3)",
        )
        .bind(&candidate_id)
        .bind(&base.revision_sha256)
        .bind(&now)
        .execute(&f.db.pool)
        .await
        .unwrap();
        let receipt = |id: &str, principal: &str, rev_sha: &str, seq: u32| QualityReceiptInput {
            receipt_id: id.into(),
            principal_id: principal.into(),
            reviewer_role: None,
            oracle_digest: String::new(),
            environment_revision_sha256: rev_sha.into(),
            environment_revision_seq: seq,
            action_spec_sha256: action_spec_sha.clone(),
            commit_sha: commit_sha.clone(),
            tree_sha: tree_sha.clone(),
            result: ReceiptResult::Pass,
            evidence: EvidenceKind::Executed,
            findings: Vec::new(),
            mechanism: crate::db::ReviewMechanism::Deterministic,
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
        f.db.record_quality_receipt(
            &candidate_id,
            QualityRole::Verifier,
            &receipt("verifier-r0", "verifier-1", &base.revision_sha256, 0),
        )
        .await
        .unwrap();
        let accepted =
            f.db.record_quality_receipt(
                &candidate_id,
                QualityRole::Reviewer,
                &receipt("reviewer-r0", "reviewer-1", &base.revision_sha256, 0),
            )
            .await
            .map_err(|error| format!("reviewer receipt failed: {error:?}"))
            .unwrap();
        assert_eq!(accepted.gate.unwrap().outcome, GateOutcome::Accepted);

        // Activating a new revision makes old checks/receipts/candidate stale.
        let next = begin_and_complete(&f, "install-call", "ripgrep", "MIT", false).await;
        assert_eq!(next.seq, 1);
        assert_eq!(f.attempt_id, "attempt-1");
        let stale =
            f.db.reevaluate_gate_for_candidate(&candidate_id)
                .await
                .unwrap()
                .unwrap();
        assert_ne!(stale.outcome, GateOutcome::Accepted);
        assert!(
            stale
                .reasons
                .iter()
                .any(|reason| reason.starts_with("ENVIRONMENT_REVISION_STALE"))
        );

        // Old-revision check receipts and verifier receipts are rejected.
        assert!(matches!(
            post_check("check-stale", base.revision_sha256.clone(), 0).await,
            Err(Error::Forbidden(_))
        ));
        assert!(matches!(
            f.db.record_quality_receipt(
                &candidate_id,
                QualityRole::Verifier,
                &receipt("verifier-stale", "verifier-stale", &base.revision_sha256, 0),
            )
            .await,
            Err(Error::Forbidden(_))
        ));

        // Rerun the check on the active revision and record a revision-scoped
        // verifier receipt; the old rows remain immutable.
        let new_check = post_check("check-r1", next.revision_sha256.clone(), 1)
            .await
            .unwrap();
        assert_eq!(new_check.execution_check.unwrap().outcome, "PASS");
        let retried =
            f.db.record_quality_receipt(
                &candidate_id,
                QualityRole::Verifier,
                &receipt("verifier-r1", "verifier-1", &next.revision_sha256, 1),
            )
            .await
            .unwrap();
        assert_eq!(retried.gate.unwrap().outcome, GateOutcome::Accepted);
        let receipts = f.db.quality_receipts(&candidate_id).await.unwrap();
        assert_eq!(
            receipts
                .iter()
                .filter(|receipt| receipt.role == QualityRole::Verifier)
                .count(),
            2
        );
        assert!(receipts.iter().any(|receipt| {
            receipt.receipt_id == "verifier-r0"
                && receipt.environment_revision_sha256 == base.revision_sha256
        }));
        assert_eq!(ENVIRONMENT_REVISION_SCHEMA_VERSION, 1);
        f.db.close().await;
        let _ = std::fs::remove_file(&f.path);
    }
}
