use super::*;
use crate::secure_compare::constant_time_eq;

use chrono::Utc;
use uuid::Uuid;

/// Worker-reported skill outcome bound to the exact pinned revisions of one
/// Attempt. Core derives the revision/hash list from durable session pins; the
/// Worker only supplies the bounded outcome and evidence.
#[derive(Debug, Clone)]
pub struct WorkerSkillOutcome<'a> {
    pub attempt_id: &'a str,
    pub worker_id: &'a str,
    pub generation: i64,
    pub outcome: &'a str,
    pub verified: bool,
    pub idempotency_key: &'a str,
    pub evidence: &'a str,
}

/// Exact provider-tool grant and repository identity resolved for a live
/// Worker lease. Core uses it before a mediated tool call so a Worker cannot
/// widen its Campaign authorization or read another project's GitHub data.
#[derive(Debug, Clone)]
pub struct AssignedProviderGrant {
    pub allowed_tools: Vec<String>,
    pub source_kind: String,
    pub source_url: String,
    pub remote_origin: String,
    pub campaign_id: String,
}

fn worker_skill_session_id(attempt_id: &str) -> String {
    crate::worker_protocol::worker_skill_session_id(attempt_id)
}

fn skill_error(error: crate::worker_protocol::WorkerProtocolError) -> Error {
    Error::Forbidden(error.to_string())
}

fn skill_asset_error(detail: impl Into<String>) -> Error {
    Error::Forbidden(format!(
        "{}: {}",
        crate::worker_protocol::WorkerProtocolError::Asset(String::new()).code(),
        detail.into()
    ))
}

fn skill_frozen_error(detail: impl Into<String>) -> Error {
    Error::Forbidden(format!(
        "{}: {}",
        crate::worker_protocol::WorkerProtocolError::BundleFrozen(String::new()).code(),
        detail.into()
    ))
}

fn canonical_assignment_skill(
    revision: &crate::skill_registry::SkillRevision,
) -> crate::db::AssignmentSkill {
    crate::db::AssignmentSkill {
        revision_id: revision.revision_id.clone(),
        skill_id: revision.skill_id.clone(),
        name: revision.name.clone(),
        content: revision.content.clone(),
        content_sha256: revision.content_sha256.clone(),
    }
}

fn validate_assignment_provider_route(
    execution_mode: &str,
    provider: &str,
    model: &str,
    provider_mode: &str,
    delegation_id: &str,
    subscription: bool,
) -> Result<(), Error> {
    if execution_mode == "TRUSTED_LOCAL_PROVIDER"
        && !subscription
        && (provider_mode.is_empty() || delegation_id.is_empty())
    {
        return Err(Error::Forbidden(
            "provider assignment has no route identity".into(),
        ));
    }
    if execution_mode == "TRUSTED_LOCAL_PROVIDER" && (provider.is_empty() || model.is_empty()) {
        return Err(Error::Forbidden(
            "provider assignment has no authorized route".into(),
        ));
    }
    Ok(())
}

fn validate_v3_assignment_tools(
    spec: &ActionSpec,
    pack: &crate::db::AgentV3ToolPack,
    catalog: &[crate::agent_tools::AgentToolCatalogEntry],
) -> Result<(), Error> {
    let _ = crate::tool_registry::validate_tool_pack(
        &pack.allowed_tools,
        spec,
        &pack.gateway_tools,
        &pack.skills,
        catalog,
    )
    .map_err(Error::Forbidden)?;
    Ok(())
}

impl Database {
    pub async fn register_worker_session(
        &self,
        worker_id: &str,
        registration_key: &str,
        bootstrap_secret: &str,
        session_token: &str,
    ) -> Result<WorkerSession, Error> {
        if worker_id.trim().is_empty()
            || worker_id.len() > 128
            || registration_key.trim().is_empty()
            || registration_key.len() > 256
            || bootstrap_secret.len() < 32
            || session_token.len() < 32
        {
            return Err(Error::Invalid("worker registration"));
        }
        let digest = sha256_hex(
            serde_json::to_string(&(worker_id, "worker-session-v1"))
                .expect("worker digest serializes")
                .as_bytes(),
        );
        let persisted_registration_key = format!(
            "worker-registration-v1:{}",
            hmac_sha256_hex(bootstrap_secret.as_bytes(), registration_key.as_bytes())
        );
        let token_hash = sha256_hex(session_token.as_bytes());
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let replayed = replay(
            &mut transaction,
            &persisted_registration_key,
            "register_worker_session",
            &digest,
        )
        .await?;
        if let Some(resource_id) = replayed {
            if resource_id != worker_id {
                return Err(Error::Conflict(
                    "registration key belongs to another Worker",
                ));
            }
            let changed = sqlx::query::query(
                "UPDATE worker_sessions SET token_sha256=?1,updated_at=?2 WHERE worker_id=?3",
            )
            .bind(&token_hash)
            .bind(Utc::now().to_rfc3339())
            .bind(worker_id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
            if changed != 1 {
                return Err(Error::Conflict("Worker registration session is missing"));
            }
            record_event(
                &mut transaction,
                worker_id,
                "worker.session_rotated",
                "session token rotated; prior token invalidated",
            )
            .await?;
            transaction.commit().await?;
            return Ok(WorkerSession {
                worker_id: worker_id.into(),
                created: false,
            });
        }
        let existing: Option<(String,)> =
            sqlx::query_as::query_as("SELECT worker_id FROM worker_sessions WHERE worker_id=?1")
                .bind(worker_id)
                .fetch_optional(&mut *transaction)
                .await?;
        if existing.is_some() {
            return Err(Error::Conflict(
                "Worker identity already registered; reuse its registration key to rotate session",
            ));
        }
        sqlx::query::query("INSERT INTO worker_sessions VALUES (?1,?2,?3)")
            .bind(worker_id)
            .bind(&token_hash)
            .bind(Utc::now().to_rfc3339())
            .execute(&mut *transaction)
            .await?;
        sqlx::query::query("INSERT INTO idempotency VALUES (?1,?2,?3,?4)")
            .bind(&persisted_registration_key)
            .bind("register_worker_session")
            .bind(&digest)
            .bind(worker_id)
            .execute(&mut *transaction)
            .await?;
        record_event(
            &mut transaction,
            worker_id,
            "worker.registered",
            "session token digest stored",
        )
        .await?;
        transaction.commit().await?;
        Ok(WorkerSession {
            worker_id: worker_id.into(),
            created: true,
        })
    }

    /// Return the provider route for a live Worker lease. This binds provider
    /// credential disclosure to the exact attempt, generation and worker.
    pub async fn assigned_provider_route(
        &self,
        worker_id: &str,
        attempt_id: &str,
        generation: i64,
        now_ms: i64,
    ) -> Result<(String, String), Error> {
        let (provider, model, _, _, _, _, _) = self
            .assigned_provider_binding(worker_id, attempt_id, generation, now_ms)
            .await?;
        Ok((provider, model))
    }

    /// Return the exact provider-tool grant and project repository identity for
    /// a live Worker lease. Core uses this before a mediated tool call so a
    /// Worker cannot widen its Campaign authorization or read another project's
    /// GitHub data by calling the endpoint directly.
    pub async fn assigned_provider_grant(
        &self,
        worker_id: &str,
        attempt_id: &str,
        generation: i64,
        now_ms: i64,
    ) -> Result<AssignedProviderGrant, Error> {
        let (_, _, allowed_tools, source_kind, source_url, remote_origin, campaign_id) = self
            .assigned_provider_binding(worker_id, attempt_id, generation, now_ms)
            .await?;
        Ok(AssignedProviderGrant {
            allowed_tools: serde_json::from_str(&allowed_tools)
                .map_err(|_| Error::Invalid("stored allowed tools encoding"))?,
            source_kind,
            source_url,
            remote_origin,
            campaign_id,
        })
    }

    /// Role of the Worker assignment for one exact Attempt. A repair Attempt
    /// carries the rejected candidate SHA as its frozen base; the matching
    /// active RepairPacket is the Core-owned proof that this is a Repairer
    /// attempt rather than an ordinary Implementer unit.
    pub async fn worker_role_for_attempt(&self, attempt_id: &str) -> Result<String, Error> {
        if attempt_id.trim().is_empty() {
            return Err(Error::Invalid("worker attempt role identity"));
        }
        let repair: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT rp.packet_id
             FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN attempt_specs aps ON aps.attempt_id=a.id
             JOIN agent_repair_packets rp
               ON rp.campaign_id=r.campaign_id
              AND rp.rejected_candidate_sha=aps.base_commit
              AND rp.state IN ('OPEN','BOUND')
              AND rp.result_candidate_id IS NULL
             WHERE a.id=?1
             ORDER BY rp.created_at DESC,rp.packet_id DESC
             LIMIT 1",
        )
        .bind(attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(if repair.is_some() {
            "repairer".into()
        } else {
            "implementer".into()
        })
    }

    async fn assigned_provider_binding(
        &self,
        worker_id: &str,
        attempt_id: &str,
        generation: i64,
        now_ms: i64,
    ) -> Result<(String, String, String, String, String, String, String), Error> {
        if worker_id.trim().is_empty() || attempt_id.trim().is_empty() || generation <= 0 {
            return Err(Error::Invalid("provider assignment identity"));
        }
        let worker_role = self.worker_role_for_attempt(attempt_id).await?;
        type ProviderBindingRow = (String, String, String, String, String, String, String);
        let row: Option<ProviderBindingRow> = sqlx::query_as::query_as(
            "SELECT COALESCE(ca.provider,''),COALESCE(ca.model,''),
                    COALESCE(ca.allowed_tools_json,'[]'),
                    COALESCE(p.source_kind,''),COALESCE(p.source_url,''),
                    COALESCE(p.remote_origin,''),COALESCE(ca.campaign_id,c.id)
             FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
             LEFT JOIN execution_policies ep ON ep.policy_id=ca.policy_id
             LEFT JOIN standing_delegations d ON d.id=ca.delegation_id
             JOIN worker_leases wl ON wl.attempt_id=a.id
             WHERE a.id=?1 AND wl.worker_id=?2 AND wl.generation=?3
               AND wl.expires_at_ms>?4 AND a.status='LEASED' AND c.status='AUTHORIZED'
               AND (
                 (ca.schema_version=2 AND ep.policy_id IS NOT NULL
                  AND d.schema_version=2 AND d.revoked_at IS NULL
                  AND ca.execution_mode='TRUSTED_LOCAL_PROVIDER')
                 OR (
                   ca.campaign_id IS NULL AND EXISTS (
                     SELECT 1 FROM subscription_funding_policies sfp
                     WHERE sfp.campaign_id=c.id AND sfp.state='ENABLED'
                   )
                 )
               )",
        )
        .bind(attempt_id)
        .bind(worker_id)
        .bind(generation)
        .bind(now_ms)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            mut provider,
            mut model,
            mut allowed_tools,
            source_kind,
            source_url,
            remote_origin,
            campaign_id,
        )) = row
        else {
            return Err(Error::Forbidden(
                "no live V2/V3 authorized provider assignment for this Worker attempt".into(),
            ));
        };
        if provider.is_empty() || model.is_empty() {
            // V3 subscription Campaigns have no V2 provider columns; derive the
            // exact provider/model from the enabled V3 binding.
            let campaign_id = campaign_id.clone();
            let policy = self
                .enabled_subscription_policy_for_campaign(&campaign_id)
                .await?
                .ok_or_else(|| {
                    Error::Forbidden(
                        "AGENT_SUBSCRIPTION_ADMISSION_REQUIRED: no enabled V3 provider binding"
                            .into(),
                    )
                })?;
            let crate::execution_policy::FundingPolicy::Subscription { binding, .. } =
                &policy.funding
            else {
                return Err(Error::Forbidden(
                    "AGENT_SUBSCRIPTION_INVALID: V3 policy is not subscription funded".into(),
                ));
            };
            provider = binding.route.as_str().to_owned();
            model = binding.model_id.clone();
            let pack = self.agent_v3_tool_pack(&campaign_id, &worker_role).await?;
            allowed_tools = serde_json::to_string(&pack.allowed_tools)
                .map_err(|_| Error::Invalid("agent V3 allowed tools encoding"))?;
        }
        Ok((
            provider,
            model,
            allowed_tools,
            source_kind,
            source_url,
            remote_origin,
            campaign_id,
        ))
    }

    pub async fn workers(&self) -> Result<Vec<WorkerSummary>, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT worker_id,updated_at FROM worker_sessions ORDER BY updated_at,worker_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(worker_id, updated_at)| WorkerSummary {
                worker_id,
                updated_at,
            })
            .collect())
    }

    pub async fn worker_session_matches(
        &self,
        worker_id: &str,
        token: &str,
    ) -> Result<bool, Error> {
        if token.len() < 32 || token.len() > 256 {
            return Ok(false);
        }
        let stored: Option<(String,)> =
            sqlx::query_as::query_as("SELECT token_sha256 FROM worker_sessions WHERE worker_id=?1")
                .bind(worker_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(stored.is_some_and(|(stored,)| {
            constant_time_eq(stored.as_bytes(), sha256_hex(token.as_bytes()).as_bytes())
        }))
    }

    pub async fn claim_attempt(
        &self,
        worker_id: &str,
        now_ms: i64,
        lease_ms: i64,
    ) -> Result<Option<WorkerLease>, Error> {
        Ok(self
            .claim_candidate(worker_id, now_ms, lease_ms)
            .await?
            .map(|(lease, _)| lease))
    }

    /// Claim an authorized Attempt and return the frozen assignment data the
    /// Worker needs. Isolated mode is never returned.
    pub async fn claim_assignment(
        &self,
        worker_id: &str,
        now_ms: i64,
        lease_ms: i64,
    ) -> Result<Option<WorkerAssignment>, Error> {
        let Some((lease, attempt_id)) = self.claim_candidate(worker_id, now_ms, lease_ms).await?
        else {
            // A paused/disabled V3 policy must not leave the Worker silently
            // idle with queued subscription work.
            let blocked: Option<(String, String)> = sqlx::query_as::query_as(
                "SELECT c.id,sfp.state
                 FROM subscription_funding_policies sfp
                 JOIN campaigns c ON c.id=sfp.campaign_id
                 JOIN runs r ON r.campaign_id=c.id
                 JOIN attempts a ON a.run_id=r.id
                 WHERE sfp.state<>'ENABLED' AND c.status='AUTHORIZED'
                   AND a.status IN ('QUEUED','LEASED')
                 LIMIT 1",
            )
            .fetch_optional(&self.pool)
            .await?;
            if let Some((campaign_id, state)) = blocked {
                return Err(Error::Forbidden(format!(
                    "AGENT_SUBSCRIPTION_ADMISSION_INACTIVE: Campaign {campaign_id} policy is {state}"
                )));
            }
            return Ok(None);
        };
        match self.load_assignment(&lease, &attempt_id).await {
            Ok(assignment) => Ok(Some(assignment)),
            Err(error) => {
                let _ = self.release_claim(&lease, &attempt_id).await;
                Err(error)
            }
        }
    }

    async fn campaign_intake_request_id(&self, campaign_id: &str) -> Result<Option<String>, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT id FROM intake_requests WHERE campaign_id=?1
             ORDER BY created_at ASC,id ASC LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(id,)| id))
    }

    /// Resolve the exact revision-bound domain skills for one Worker
    /// assignment, pin them to the per-Attempt skill session, and return the
    /// canonical advisory skills plus the asset-loader inputs. Any missing,
    /// corrupt, revoked or unpinnable revision fails closed.
    async fn resolve_worker_assignment_skills(
        &self,
        campaign_id: &str,
        project_id: &str,
        attempt_id: &str,
        role: &str,
        v3_pack_skills: Option<&[AssignmentSkill]>,
    ) -> Result<
        (
            Vec<AssignmentSkill>,
            Vec<crate::agent_assets::DomainSkillInput>,
        ),
        Error,
    > {
        let session_id = worker_skill_session_id(attempt_id);
        let now = Utc::now().to_rfc3339();
        let mut requested: Vec<(String, Option<String>)> = Vec::new();
        let from_pack = v3_pack_skills.is_some();
        if let Some(pack_skills) = v3_pack_skills {
            let campaign_request = self.campaign_intake_request_id(campaign_id).await?;
            for skill in pack_skills {
                if skill.revision_id.trim().is_empty()
                    || skill.skill_id.trim().is_empty()
                    || skill.name.trim().is_empty()
                    || skill.content.trim().is_empty()
                    || skill.content_sha256.len() != 64
                    || super::sha256_hex(skill.content.as_bytes()) != skill.content_sha256
                {
                    return Err(skill_asset_error(
                        "V3 tool pack contains an invalid or unhashed domain skill",
                    ));
                }
                let revision = self.skill_revision(&skill.revision_id).await.map_err(|_| {
                    skill_asset_error(format!(
                        "V3 tool pack skill revision {} is not in the registry",
                        skill.revision_id
                    ))
                })?;
                revision.verify_integrity().map_err(|error| {
                    skill_asset_error(format!(
                        "V3 tool pack skill revision {} is corrupt: {error}",
                        skill.revision_id
                    ))
                })?;
                if revision.skill_id != skill.skill_id
                    || revision.content != skill.content
                    || revision.content_sha256 != skill.content_sha256
                {
                    return Err(skill_asset_error(format!(
                        "V3 tool pack skill {}@{} does not match the immutable registry revision",
                        skill.skill_id, skill.revision_id
                    )));
                }
                if let Some(revision_project) = revision.project_id.as_deref()
                    && revision_project != project_id
                {
                    return Err(skill_asset_error(format!(
                        "V3 tool pack skill {} belongs to another project",
                        skill.skill_id
                    )));
                }
                if revision.status != crate::skill_registry::SkillStatus::Active
                    || revision.is_expired(&now)
                    || revision.is_stale(&now)
                    || !revision.license_reviewed()
                {
                    return Err(skill_asset_error(format!(
                        "V3 tool pack skill {}@{} is not active, fresh and licensed",
                        skill.skill_id, revision.revision_id
                    )));
                }
                let request_id = campaign_request
                    .clone()
                    .or_else(|| revision.request_id.clone())
                    .ok_or_else(|| {
                        skill_asset_error(format!(
                            "skill {}@{} has no intake request for usage binding",
                            skill.skill_id, revision.revision_id
                        ))
                    })?;
                requested.push((revision.revision_id.clone(), Some(request_id)));
            }
        } else {
            let rows = sqlx::query::query(
                "SELECT p.revision_id,p.request_id
                 FROM skill_session_pins p
                 JOIN intake_requests ir ON ir.id=p.request_id
                 WHERE ir.campaign_id=?1 AND p.role='implementer'
                 ORDER BY p.pinned_at ASC,p.revision_id ASC",
            )
            .bind(campaign_id)
            .fetch_all(&self.pool)
            .await?;
            use sqlx::row::Row;
            for row in rows {
                let revision_id: String = row.try_get("revision_id")?;
                let request_id: Option<String> = row.try_get("request_id")?;
                if !requested
                    .iter()
                    .any(|(existing, _)| existing == &revision_id)
                {
                    requested.push((revision_id, request_id));
                }
            }
        }

        let mut skills = Vec::with_capacity(requested.len());
        let mut domain_inputs = Vec::with_capacity(requested.len());
        let mut seen_skill_ids = std::collections::BTreeSet::new();
        for (revision_id, request_id) in requested {
            let revision = match self.skill_revision(&revision_id).await {
                Ok(revision) => revision,
                Err(error) if !from_pack && matches!(error, Error::NotFound) => continue,
                Err(error) => {
                    return Err(skill_asset_error(format!(
                        "skill revision {revision_id} is unavailable: {error}"
                    )));
                }
            };
            revision.verify_integrity().map_err(|error| {
                skill_asset_error(format!("skill revision {revision_id} is corrupt: {error}"))
            })?;
            if let Some(revision_project) = revision.project_id.as_deref()
                && revision_project != project_id
            {
                return Err(skill_asset_error(format!(
                    "skill revision {revision_id} belongs to another project"
                )));
            }
            if revision.status != crate::skill_registry::SkillStatus::Active
                || revision.is_expired(&now)
                || revision.is_stale(&now)
                || !revision.license_reviewed()
            {
                if from_pack {
                    return Err(skill_asset_error(format!(
                        "skill revision {revision_id} is not active, fresh and licensed"
                    )));
                }
                continue;
            }
            if !seen_skill_ids.insert(revision.skill_id.clone()) {
                return Err(skill_asset_error(format!(
                    "duplicate domain skill selection for {}",
                    revision.skill_id
                )));
            }
            let request_id = request_id
                .or_else(|| revision.request_id.clone())
                .or(self.campaign_intake_request_id(campaign_id).await?)
                .ok_or_else(|| {
                    skill_asset_error(format!(
                        "skill revision {revision_id} has no intake request for usage binding"
                    ))
                })?;
            match self
                .pin_skill_revision(&super::NewSkillSessionPin {
                    session_id: &session_id,
                    revision_id: &revision.revision_id,
                    project_id,
                    request_id: Some(&request_id),
                    role,
                })
                .await
            {
                Ok(_) => {}
                Err(Error::Conflict(_)) => {
                    return Err(skill_frozen_error(format!(
                        "skill session {session_id} is already pinned to a different revision for {}",
                        revision.skill_id
                    )));
                }
                Err(error) => {
                    return Err(skill_asset_error(format!(
                        "skill revision {} could not be pinned: {error}",
                        revision.revision_id
                    )));
                }
            }
            domain_inputs.push(revision.domain_skill_input());
            skills.push(canonical_assignment_skill(&revision));
        }
        Ok((skills, domain_inputs))
    }

    async fn load_assignment(
        &self,
        lease: &WorkerLease,
        attempt_id: &str,
    ) -> Result<WorkerAssignment, Error> {
        let mut connection = self.pool.acquire().await?;
        super::lead::validate_lead_attempt_lineage(&mut connection, attempt_id).await?;
        drop(connection);
        let row = sqlx::query::query(
            "SELECT COALESCE(aps.action_id,c.action_id) AS action_id,
                    r.campaign_id,COALESCE(lt.unit_id,aw.unit_id,li.integration_id,c.id) AS work_item_id,
                    p.repository,p.id AS project_id,
                    COALESCE(aps.spec_json,s.spec_json) AS spec_json,
                    COALESCE(aps.spec_sha256,s.spec_sha256) AS spec_sha256,
                    COALESCE(aps.base_commit,p.base_commit) AS base_commit,
                    COALESCE(aps.kind,'UNIT') AS kind,
                    COALESCE(aps.integration_candidates_json,'[]') AS integration_candidates,
                    ca.execution_mode,ca.authorization_id AS authorization_id,
                    COALESCE(ca.provider,'') AS provider,
                    COALESCE(ca.model,'') AS model,COALESCE(ca.provider_mode,'') AS provider_mode,
                    COALESCE(ca.delegation_id,'') AS delegation_id,
                    ca.schema_version AS authorization_version,
                    ca.policy_id AS policy_id,
                    xp.policy_json AS policy_json,
                    d.revoked_at AS delegation_revoked_at,
                    COALESCE(ca.allowed_tools_json,'[]') AS allowed_tools
             FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN projects p ON p.id=ac.project_id
             JOIN action_specs s ON s.action_id=ac.id
             LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
             LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
             LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
             LEFT JOIN lead_integrations li ON li.attempt_id=a.id
             LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
             LEFT JOIN execution_policies xp ON xp.policy_id=ca.policy_id
             LEFT JOIN standing_delegations d ON d.id=ca.delegation_id
             WHERE a.id=?1",
        )
        .bind(attempt_id)
        .fetch_one(&self.pool)
        .await?;
        use sqlx::row::Row;
        let action_id: String = row.try_get("action_id")?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let work_item_id: String = row.try_get("work_item_id")?;
        let progress_last_sequence: u64 = {
            let state_json: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT state_json FROM campaign_progress_state WHERE campaign_id=?1",
            )
            .bind(&campaign_id)
            .fetch_optional(&self.pool)
            .await?;
            state_json
                .and_then(|(json,)| {
                    serde_json::from_str::<crate::progress::ProgressSupervisorState>(&json).ok()
                })
                .and_then(|state| {
                    state
                        .work_items
                        .values()
                        .map(|item| item.last_sequence)
                        .max()
                })
                .unwrap_or(0)
        };
        let repository: String = row.try_get("repository")?;
        let project_id: String = row.try_get("project_id")?;
        let spec_json: String = row.try_get("spec_json")?;
        let spec_sha256: String = row.try_get("spec_sha256")?;
        let kind: String = row.try_get("kind")?;
        let integration_candidates: String = row.try_get("integration_candidates")?;
        let integration_candidates: Vec<String> = serde_json::from_str(&integration_candidates)
            .map_err(|_| Error::Invalid("stored integration candidates"))?;
        let inference = self
            .require_campaign_inference_envelope(&campaign_id)
            .await?;
        let subscription_mode = matches!(
            inference,
            crate::inference_ledger::CampaignInferenceRequirement::Subscription
        );
        let subscription_record = match self.subscription_funding_policy(&campaign_id).await {
            Ok(record) => Some(record),
            Err(Error::NotFound) => None,
            Err(error) => return Err(error),
        };
        if subscription_mode && subscription_record.is_none() {
            return Err(Error::Forbidden(
                "AGENT_SUBSCRIPTION_ADMISSION_REQUIRED: subscription Campaign has no V3 funding policy"
                    .into(),
            ));
        }
        if !subscription_mode && subscription_record.is_some() {
            return Err(Error::Forbidden(
                "AGENT_SUBSCRIPTION_MODE_MISMATCH: V3 funding exists for a non-subscription Campaign"
                    .into(),
            ));
        }
        let execution_mode: String = match row.try_get::<Option<String>, _>("execution_mode")? {
            Some(mode) => mode,
            None if subscription_mode => "TRUSTED_LOCAL_PROVIDER".into(),
            None => "ISOLATED".into(),
        };
        if !matches!(
            execution_mode.as_str(),
            "FIXTURE" | "TRUSTED_LOCAL_PROVIDER"
        ) {
            return Err(Error::Forbidden(
                "assignment execution mode is not enabled".into(),
            ));
        }
        let unresolved: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT session_record_id FROM provider_sessions
             WHERE attempt_id=?1 AND state IN ('INTENT','ACTIVE') LIMIT 1",
        )
        .bind(attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        if unresolved.is_some() {
            return Err(Error::Forbidden(
                "unresolved provider session blocks replacement dispatch".into(),
            ));
        }
        let row_provider: String = row.try_get("provider")?;
        let row_model: String = row.try_get("model")?;
        let row_provider_mode: String = row.try_get("provider_mode")?;
        let row_delegation_id: String = row.try_get("delegation_id")?;
        let allowed_tools: String = row.try_get("allowed_tools")?;
        let revocation: Option<String> = row.try_get("delegation_revoked_at")?;
        let authorization_version: Option<i64> = row.try_get("authorization_version")?;
        let authorization_id: Option<String> = row.try_get("authorization_id")?;
        let subscription_policy = if let Some(record) = &subscription_record {
            if !record.enabled {
                return Err(Error::Forbidden(
                    "AGENT_SUBSCRIPTION_ADMISSION_INACTIVE: the subscription funding policy is not ENABLED"
                        .into(),
                ));
            }
            let policy = match self
                .enabled_subscription_policy_for_campaign(&campaign_id)
                .await
            {
                Ok(Some(policy)) => policy,
                Ok(None) => {
                    return Err(Error::Forbidden(
                        "AGENT_SUBSCRIPTION_ADMISSION_REQUIRED: no active subscription admission validates this Campaign"
                            .into(),
                    ));
                }
                Err(Error::SubscriptionFunding(refusal)) => {
                    return Err(Error::Forbidden(format!(
                        "AGENT_SUBSCRIPTION_INVALID: {refusal}"
                    )));
                }
                Err(error) => return Err(error),
            };
            if authorization_id
                .as_deref()
                .is_some_and(|authorized| authorized != policy.authorization_id)
            {
                return Err(Error::Forbidden(
                    "AGENT_SUBSCRIPTION_AUTHORIZATION_MISMATCH: the V3 policy and Campaign authorization differ"
                        .into(),
                ));
            }
            Some(policy)
        } else {
            None
        };
        let subscription_route = subscription_policy.as_ref().and_then(|policy| {
            let crate::execution_policy::FundingPolicy::Subscription { binding, .. } =
                &policy.funding
            else {
                return None;
            };
            Some((binding.route.as_str().to_owned(), binding.model_id.clone()))
        });
        if subscription_policy.is_some() && subscription_route.is_none() {
            return Err(Error::Forbidden(
                "AGENT_SUBSCRIPTION_INVALID: the V3 policy is not subscription funded".into(),
            ));
        }
        let has_subscription_policy = subscription_policy.is_some();
        let (provider, model, provider_mode, delegation_id) =
            if let Some((provider, model)) = subscription_route {
                (provider, model, "SUBSCRIPTION".to_string(), String::new())
            } else {
                (
                    row_provider,
                    row_model,
                    row_provider_mode,
                    row_delegation_id,
                )
            };
        let execution_policy = match subscription_policy {
            Some(policy) => crate::execution_policy::FrozenExecutionPolicy::V3(Box::new(policy)),
            None => {
                if authorization_version == Some(3) {
                    return Err(Error::Forbidden(
                        "AGENT_SUBSCRIPTION_ADMISSION_REQUIRED: V3 assignment has no active subscription policy"
                            .into(),
                    ));
                }
                if authorization_version != Some(2) {
                    return Err(Error::Forbidden(
                        "legacy V1 authorization is historical evidence and cannot be resumed; create a linked V2 request"
                            .into(),
                    ));
                }
                let policy_json: Option<String> = row.try_get("policy_json")?;
                let policy_json = policy_json
                    .ok_or_else(|| Error::Forbidden("V2 assignment has no frozen policy".into()))?;
                let policy = super::authorization::decode_execution_policy(&policy_json)?;
                if let Option::<String>::Some(policy_id) = row.try_get("policy_id")?
                    && policy_id != policy.policy_id
                {
                    return Err(Error::Invalid("assignment policy identity mismatch"));
                }
                crate::execution_policy::FrozenExecutionPolicy::V2(policy)
            }
        };
        validate_assignment_provider_route(
            &execution_mode,
            &provider,
            &model,
            &provider_mode,
            &delegation_id,
            subscription_mode,
        )?;
        if revocation.is_some() {
            return Err(Error::Forbidden(
                "delegation was revoked; assignment is no longer authorized".into(),
            ));
        }
        let spec: ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        if sha256_hex(spec_json.as_bytes()) != spec_sha256 {
            return Err(Error::Invalid("stored ActionSpec digest mismatch"));
        }
        if spec.allowed_paths.is_empty() {
            return Err(Error::Forbidden(
                "assignment has no frozen allowed-path scope".into(),
            ));
        }
        super::validate_dependency_requirement(&spec)?;
        super::validate_environment_requirement(&spec)?;
        let environment = self.campaign_environment(&campaign_id).await.ok();
        let environment_execution = self
            .environment_execution_for_campaign(&campaign_id)
            .await?;
        if spec.environment_required && environment_execution.is_none() {
            #[cfg(not(any(test, feature = "test-support")))]
            return Err(Error::IntakeConflict {
                code: "ENVIRONMENT_PLAN_REQUIRED",
                message: "the Campaign has no exact frozen environment execution binding".into(),
            });
        }
        let repair_packet: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT rp.packet_id FROM agent_repair_packets rp
             JOIN attempt_specs aps ON aps.attempt_id=?1
             WHERE rp.campaign_id=?2 AND rp.work_unit_id=?3
               AND rp.state IN ('OPEN','BOUND')
               AND rp.result_candidate_id IS NULL
               AND rp.rejected_candidate_sha=aps.base_commit
             ORDER BY rp.created_at DESC,rp.packet_id DESC LIMIT 1",
        )
        .bind(attempt_id)
        .bind(&campaign_id)
        .bind(&work_item_id)
        .fetch_optional(&self.pool)
        .await?;
        let (worker_role, worker_action) = if repair_packet.is_some() {
            ("repairer", "repair")
        } else {
            ("implementer", "implement")
        };
        let v3_tool_pack = if has_subscription_policy {
            Some(self.agent_v3_tool_pack(&campaign_id, worker_role).await?)
        } else {
            None
        };
        let (skills, domain_skills) = self
            .resolve_worker_assignment_skills(
                &campaign_id,
                &project_id,
                attempt_id,
                worker_role,
                v3_tool_pack.as_ref().map(|pack| pack.skills.as_slice()),
            )
            .await?;
        let prepared_tools = if let Some(pack) = &v3_tool_pack {
            let catalog = self.agent_tool_catalog().await?;
            validate_v3_assignment_tools(&spec, pack, &catalog)?;
            let unit_row: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT paths_json FROM agent_campaign_work_units WHERE attempt_id=?1",
            )
            .bind(attempt_id)
            .fetch_optional(&self.pool)
            .await?;
            let Some((unit_paths_json,)) = unit_row else {
                return Err(Error::Forbidden(
                    "AGENT_TOOL_UNIT_SCOPE_REQUIRED: a V3 assignment has no frozen WorkUnit path scope"
                        .into(),
                ));
            };
            let unit_paths: Vec<String> = serde_json::from_str(&unit_paths_json)
                .map_err(|_| Error::Invalid("stored WorkUnit path scope"))?;
            let session_row: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT session_id FROM agent_sessions
                 WHERE campaign_id=?1 AND role=?2
                 ORDER BY created_at DESC,session_id DESC LIMIT 1",
            )
            .bind(&campaign_id)
            .bind(&pack.role)
            .fetch_optional(&self.pool)
            .await?;
            let session_id = session_row
                .map(|(session_id,)| session_id)
                .unwrap_or_else(|| format!("attempt:{attempt_id}"));
            let operation_row: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT operation_id FROM agent_campaign_facts WHERE campaign_id=?1",
            )
            .bind(&campaign_id)
            .fetch_optional(&self.pool)
            .await?;
            let operation_id = operation_row
                .map(|(operation_id,)| operation_id)
                .unwrap_or_else(|| campaign_id.clone());
            let mut requested_tools = pack
                .allowed_tools
                .iter()
                .filter(|tool| tool.as_str() != "gateway_call")
                .cloned()
                .collect::<Vec<_>>();
            requested_tools.extend(pack.gateway_tools.iter().map(|tool| tool.id.clone()));
            let check_argv = spec
                .checks
                .iter()
                .map(|check| check.command.clone())
                .collect::<Vec<_>>();
            Some(
                self.prepare_agent_attempt_tools(&crate::db::AgentToolAttemptContext {
                    campaign_id: &campaign_id,
                    operation_id: &operation_id,
                    role: &pack.role,
                    session_id: &session_id,
                    attempt_id,
                    work_unit_id: Some(work_item_id.as_str()),
                    unit_paths: &unit_paths,
                    project_boundary: &spec.allowed_paths,
                    check_argv: &check_argv,
                    requested_tools: &requested_tools,
                    requested_gateway_tools: &pack.gateway_tools,
                })
                .await?,
            )
        } else {
            None
        };
        let agent_session_id = prepared_tools
            .as_ref()
            .map(|prepared| prepared.session_id.clone())
            .unwrap_or_default();
        let (allowed_tools, gateway_tools, tool_grants, tool_grant_required) = match prepared_tools
        {
            Some(prepared) => (
                prepared.compiled.allowed_tools,
                prepared.compiled.gateway_tools,
                prepared.compiled.grants,
                true,
            ),
            None => (
                serde_json::from_str(&allowed_tools)
                    .map_err(|_| Error::Invalid("stored allowed tools encoding"))?,
                Vec::new(),
                Vec::new(),
                false,
            ),
        };
        let tool_catalog = self.agent_tool_catalog().await?;
        let mut tool_definitions = Vec::with_capacity(allowed_tools.len());
        for tool_id in &allowed_tools {
            let definition = if tool_id == "gateway_call" {
                crate::tool_registry::builtin_definition(tool_id)
            } else if let Some(entry) = tool_catalog.iter().find(|entry| entry.tool_id == *tool_id)
            {
                Some(
                    crate::tool_registry::definition_from_catalog(entry).map_err(|reason| {
                        Error::Forbidden(format!("AGENT_TOOL_DEFINITION_INVALID: {reason}"))
                    })?,
                )
            } else {
                crate::tool_registry::builtin_definition(tool_id)
            };
            let definition = definition.ok_or_else(|| {
                Error::Forbidden(format!(
                    "AGENT_TOOL_DEFINITION_UNKNOWN: tool {tool_id} is not declared by the Core registry"
                ))
            })?;
            if !definition.enabled || !definition.kind.is_local_worker_tool() {
                return Err(Error::Forbidden(format!(
                    "AGENT_TOOL_DEFINITION_INVALID: tool {tool_id} is disabled or not executable"
                )));
            }
            definition.validate().map_err(|reason| {
                Error::Forbidden(format!("AGENT_TOOL_DEFINITION_INVALID: {reason}"))
            })?;
            tool_definitions.push(definition);
        }
        let active_environment_revision = environment_execution
            .as_ref()
            .and_then(|execution| execution.revision.clone());
        let provider_tools = allowed_tools
            .iter()
            .filter(|tool| tool.as_str() != "gateway_call" || !gateway_tools.is_empty())
            .cloned()
            .collect::<Vec<_>>();
        let context_json = serde_json::to_string(&serde_json::json!({
            "campaignId": &campaign_id,
            "workItemId": &work_item_id,
            "attemptId": attempt_id,
            "projectId": &project_id,
            "kind": &kind,
            "objective": &spec.objective,
            "objectiveSha256": &spec.objective_sha256,
            "baseCommit": &spec.base_commit,
            "allowedPaths": &spec.allowed_paths,
            "excludedPaths": &spec.excluded_paths,
            "frozenChecks": spec.checks.iter().map(|check| serde_json::json!({
                "id": check.id,
                "kind": check.kind,
                "description": check.description,
                "command": check.command,
                "expectExit": check.expect_exit,
                "timeoutSecs": check.timeout_secs,
            })).collect::<Vec<_>>(),
            "providerTools": &provider_tools,
            "gatewayTools": gateway_tools.iter().map(|tool| serde_json::json!({
                "id": tool.id,
                "server": tool.server,
                "readOnly": tool.read_only,
                "hint": tool.hint,
            })).collect::<Vec<_>>(),
            "skills": skills.iter().map(|skill| serde_json::json!({
                "skillId": skill.skill_id,
                "revisionId": skill.revision_id,
                "name": skill.name,
                "contentSha256": skill.content_sha256,
                "advisory": true,
            })).collect::<Vec<_>>(),
            "repairPacketId": repair_packet.as_ref().map(|(packet_id,)| packet_id),
        }))
        .map_err(|_| Error::Invalid("worker bundle context encoding"))?;
        let route_revision: u32 = match sqlx::query_as::query_as::<_, (i64,)>(
            "SELECT route_revision FROM agent_sessions
             WHERE campaign_id=?1 AND role=?2
             ORDER BY created_at DESC,session_id DESC LIMIT 1",
        )
        .bind(&campaign_id)
        .bind(worker_role)
        .fetch_optional(&self.pool)
        .await?
        .and_then(|(revision,)| u32::try_from(revision).ok())
        .filter(|revision| *revision > 0)
        {
            Some(revision) => revision,
            None => {
                let max_revision: i64 = sqlx::query_scalar::query_scalar(
                    "SELECT COALESCE(MAX(revision),0) FROM agent_role_route_revisions
                     WHERE role=?1",
                )
                .bind(worker_role)
                .fetch_one(&self.pool)
                .await?;
                u32::try_from(max_revision)
                    .ok()
                    .filter(|revision| *revision > 0)
                    .unwrap_or(1)
            }
        };
        let prompt_bundle = crate::worker_protocol::compose_worker_bundle(
            worker_role,
            worker_action,
            &crate::agent_assets::BundleOptions {
                repo_operations: true,
                reviewer_specialization: None,
                domain_skills,
                context_json,
                ..crate::agent_assets::BundleOptions::default()
            },
            crate::agent_runtime::ROLE_DEFINITION_REVISION,
            route_revision,
        )
        .map_err(skill_error)?;
        Ok(WorkerAssignment {
            lease: lease.clone(),
            campaign_id,
            work_item_id,
            progress_last_sequence,
            action_id,
            action_spec: spec,
            action_spec_sha256: spec_sha256,
            repository,
            execution_mode,
            kind,
            integration_candidates,
            provider,
            model,
            provider_mode,
            delegation_id,
            execution_policy: Some(execution_policy),
            allowed_tools,
            tool_definitions,
            gateway_tools,
            tool_grants,
            tool_grant_required,
            agent_session_id,
            attempt_grant: String::new(),
            skills,
            prompt_bundle,
            environment,
            environment_execution,
            active_environment_revision,
        })
    }

    async fn release_claim(&self, lease: &WorkerLease, attempt_id: &str) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        sqlx::query::query("UPDATE attempts SET status='QUEUED' WHERE id=?1 AND status='LEASED'")
            .bind(attempt_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query::query(
            "DELETE FROM worker_leases WHERE attempt_id=?1 AND worker_id=?2 AND generation=?3",
        )
        .bind(attempt_id)
        .bind(&lease.worker_id)
        .bind(lease.generation)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            attempt_id,
            "worker.claim_released",
            "assignment validation failed before dispatch",
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    async fn claim_candidate(
        &self,
        worker_id: &str,
        now_ms: i64,
        lease_ms: i64,
    ) -> Result<Option<(WorkerLease, String)>, Error> {
        if worker_id.trim().is_empty() || lease_ms <= 0 || lease_ms > 60_000 {
            return Err(Error::Invalid("worker lease request"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let candidate: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT a.id,a.run_id FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
             LEFT JOIN worker_leases l ON l.attempt_id=a.id
             LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
             LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
             LEFT JOIN lead_integrations li ON li.attempt_id=a.id
             WHERE a.status IN ('QUEUED','LEASED') AND c.status='AUTHORIZED'
             AND r.status IN ('QUEUED','RUNNING','REPAIR_REQUIRED')
             AND (
               ca.execution_mode IN ('FIXTURE','TRUSTED_LOCAL_PROVIDER')
               OR (
                 ca.campaign_id IS NULL
                 AND EXISTS (
                   SELECT 1 FROM subscription_funding_policies sfp
                   WHERE sfp.campaign_id=c.id AND sfp.state='ENABLED'
                 )
               )
             )
             AND (l.attempt_id IS NULL OR l.expires_at_ms<=?1)
             AND NOT EXISTS (
               SELECT 1 FROM progress_holds ph
               WHERE ph.campaign_id=c.id
                 AND ph.work_item_id=COALESCE(lt.unit_id,aw.unit_id,li.integration_id,c.id)
                 AND ph.resolved_at IS NULL
             )
             ORDER BY a.created_at,a.id LIMIT 1",
        )
        .bind(now_ms)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((attempt_id, run_id)) = candidate else {
            transaction.commit().await?;
            return Ok(None);
        };
        super::lead::validate_lead_attempt_lineage(&mut transaction, &attempt_id).await?;
        let prior: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT worker_id,generation FROM worker_leases WHERE attempt_id=?1",
        )
        .bind(&attempt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let generation = match prior {
            Some((_, generation)) => generation
                .checked_add(1)
                .ok_or(Error::Invalid("worker generation exhausted"))?,
            None => 1,
        };
        let expires_at_ms = now_ms
            .checked_add(lease_ms)
            .ok_or(Error::Invalid("worker lease expiry overflow"))?;
        sqlx::query::query(
            "INSERT INTO worker_leases VALUES (?1,?2,?3,?4)
             ON CONFLICT(attempt_id) DO UPDATE SET
               worker_id=excluded.worker_id,
               generation=excluded.generation,
               expires_at_ms=excluded.expires_at_ms",
        )
        .bind(&attempt_id)
        .bind(worker_id)
        .bind(generation)
        .bind(expires_at_ms)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query("UPDATE attempts SET status='LEASED' WHERE id=?1")
            .bind(&attempt_id)
            .execute(&mut *transaction)
            .await?;
        let run_changed =
            sqlx::query::query(
                "UPDATE runs SET status='RUNNING' WHERE id=?1 AND status IN ('QUEUED','REPAIR_REQUIRED')",
            )
                .bind(&run_id)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        if run_changed == 1 {
            record_event(
                &mut transaction,
                &run_id,
                "run.status_changed",
                &format!("status=RUNNING attempt={attempt_id}"),
            )
            .await?;
        }
        record_event(
            &mut transaction,
            &attempt_id,
            "worker.claimed",
            &format!("generation={generation}"),
        )
        .await?;
        transaction.commit().await?;
        Ok(Some((
            WorkerLease {
                attempt_id: attempt_id.clone(),
                worker_id: worker_id.into(),
                generation,
                expires_at_ms,
            },
            attempt_id,
        )))
    }

    pub async fn workspace_operation_authorization(
        &self,
        attempt_id: &str,
        worker_id: &str,
        generation: i64,
        operation: &str,
    ) -> Result<WorkspaceOperationAuthorization, Error> {
        if !matches!(
            operation,
            "write"
                | "read"
                | "list"
                | "grep"
                | "patch"
                | "delete"
                | "rename"
                | "run"
                | "finalize"
                | "apply"
                | "execute"
                | "dependencies"
                | "integrate"
        ) {
            return Err(Error::Invalid("workspace operation"));
        }
        let now_ms = Utc::now().timestamp_millis();
        let row = sqlx::query::query(
            "SELECT l.worker_id,l.generation,l.expires_at_ms,a.status,c.status AS campaign_status,
                    ca.execution_mode AS execution_mode,
                    COALESCE(aps.spec_json,s.spec_json) AS spec_json
             FROM attempts a
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN actions ac ON ac.id=c.action_id
             JOIN action_specs s ON s.action_id=ac.id
             LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
             LEFT JOIN attempt_specs aps ON aps.attempt_id=a.id
             LEFT JOIN worker_leases l ON l.attempt_id=a.id
             WHERE a.id=?1",
        )
        .bind(attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        use sqlx::row::Row;
        let lease_worker: Option<String> = row.try_get("worker_id")?;
        let lease_generation: Option<i64> = row.try_get("generation")?;
        let lease_expiry: Option<i64> = row.try_get("expires_at_ms")?;
        let attempt_status: String = row.try_get("status")?;
        let campaign_status: String = row.try_get("campaign_status")?;
        let execution_mode: Option<String> = row.try_get("execution_mode")?;
        if lease_worker.as_deref() != Some(worker_id)
            || lease_generation != Some(generation)
            || lease_expiry.is_none_or(|expiry| expiry <= now_ms)
            || attempt_status != "LEASED"
            || campaign_status != "AUTHORIZED"
        {
            return Err(Error::Forbidden(
                "workspace operation is not authorized by the current lease".into(),
            ));
        }
        if operation == "execute" && execution_mode.as_deref() != Some("FIXTURE") {
            return Err(Error::Forbidden(
                "execute operation is reserved for FIXTURE attempts".into(),
            ));
        }
        if matches!(
            operation,
            "write"
                | "read"
                | "list"
                | "grep"
                | "patch"
                | "delete"
                | "rename"
                | "run"
                | "finalize"
                | "apply"
                | "dependencies"
        ) {
            // Integration is a provider-free Git merge on a leased Attempt; it
            // deliberately does not require an active provider session.
            let provider_state: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT state FROM provider_sessions WHERE attempt_id=?1 AND generation=?2",
            )
            .bind(attempt_id)
            .bind(generation)
            .fetch_optional(&self.pool)
            .await?;
            if provider_state.as_ref().map(|(state,)| state.as_str()) != Some("ACTIVE") {
                return Err(Error::Forbidden(
                    "workspace operation requires an active provider session".into(),
                ));
            }
        }
        let spec_json: String = row.try_get("spec_json")?;
        let spec: ActionSpec = serde_json::from_str(&spec_json)
            .map_err(|_| Error::Invalid("stored ActionSpec encoding"))?;
        let checks = spec
            .checks
            .iter()
            .map(|check| check.command.clone())
            .collect();
        Ok(WorkspaceOperationAuthorization {
            attempt_id: attempt_id.into(),
            worker_id: worker_id.into(),
            generation,
            allowed_paths: spec.allowed_paths,
            excluded_paths: spec.excluded_paths,
            checks,
        })
    }

    pub async fn heartbeat(
        &self,
        attempt_id: &str,
        worker_id: &str,
        generation: i64,
        now_ms: i64,
        lease_ms: i64,
    ) -> Result<WorkerLease, Error> {
        if lease_ms <= 0 || lease_ms > 60_000 {
            return Err(Error::Invalid("worker lease duration"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current: Option<(String, i64, i64, String)> = sqlx::query_as::query_as(
            "SELECT l.worker_id,l.generation,l.expires_at_ms,a.status
             FROM worker_leases l JOIN attempts a ON a.id=l.attempt_id
             WHERE l.attempt_id=?1",
        )
        .bind(attempt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (owner, saved_generation, expires_at, status) = current.ok_or(Error::NotFound)?;
        if owner != worker_id || saved_generation != generation || expires_at <= now_ms {
            return Err(Error::Invalid("stale or expired worker lease"));
        }
        if status != "LEASED" {
            return Err(Error::Invalid("attempt is not leased"));
        }
        let expires_at_ms = now_ms
            .checked_add(lease_ms)
            .ok_or_else(|| Error::Invalid("worker lease expiry overflow"))?
            .max(expires_at);
        sqlx::query::query(
            "UPDATE worker_leases SET expires_at_ms=?1
             WHERE attempt_id=?2 AND worker_id=?3 AND generation=?4",
        )
        .bind(expires_at_ms)
        .bind(attempt_id)
        .bind(worker_id)
        .bind(generation)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(WorkerLease {
            attempt_id: attempt_id.into(),
            worker_id: worker_id.into(),
            generation,
            expires_at_ms,
        })
    }

    async fn clear_worker_skill_idempotency(&self, key: &str) {
        let _write = self.write_lock.lock().await;
        let _ = sqlx::query::query("DELETE FROM idempotency WHERE key=?1")
            .bind(key)
            .execute(&self.pool)
            .await;
    }

    /// Record one Worker skill outcome against every exact revision pinned for
    /// the Attempt session. Core derives revisions/hashes from durable pins;
    /// the Worker only supplies the bounded outcome and evidence. Replays for
    /// the same idempotency key are no-ops.
    pub async fn record_worker_skill_outcome(
        &self,
        input: &WorkerSkillOutcome<'_>,
    ) -> Result<u32, Error> {
        if input.attempt_id.trim().is_empty()
            || input.worker_id.trim().is_empty()
            || input.generation <= 0
            || !matches!(input.outcome, "SUCCESS" | "FAILURE")
            || input.idempotency_key.trim().is_empty()
            || input.idempotency_key.len() > 256
            || input.evidence.trim().is_empty()
            || input.evidence.len() > 2_000
            || (input.verified && input.outcome != "SUCCESS")
        {
            return Err(Error::Invalid("worker skill outcome"));
        }
        let lease: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT worker_id,generation FROM worker_leases WHERE attempt_id=?1",
        )
        .bind(input.attempt_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((owner, generation)) = lease else {
            return Err(Error::Invalid("worker skill outcome has no lease"));
        };
        if owner != input.worker_id || generation != input.generation {
            return Err(Error::Invalid("stale worker skill outcome lease"));
        }
        let session_id = worker_skill_session_id(input.attempt_id);
        let pins: Vec<(String, String, Option<String>, String)> = sqlx::query_as::query_as(
            "SELECT revision_id,content_sha256,request_id,role
             FROM skill_session_pins WHERE session_id=?1
             ORDER BY revision_id ASC",
        )
        .bind(&session_id)
        .fetch_all(&self.pool)
        .await?;
        if pins.is_empty() {
            return Ok(0);
        }
        let request_digest = sha256_hex(
            serde_json::to_string(&(
                input.attempt_id,
                input.worker_id,
                input.generation,
                input.outcome,
                input.verified,
                input.idempotency_key,
                input.evidence,
            ))
            .map_err(|_| Error::Invalid("worker skill outcome encoding"))?
            .as_bytes(),
        );
        let key = format!(
            "worker-skill-outcome:{}:{}",
            input.attempt_id, input.idempotency_key
        );
        {
            let _write = self.write_lock.lock().await;
            let mut transaction = self.pool.begin().await?;
            if replay(
                &mut transaction,
                &key,
                "record_worker_skill_outcome",
                &request_digest,
            )
            .await?
            .is_some()
            {
                transaction.commit().await?;
                return Ok(0);
            }
            sqlx::query::query("INSERT INTO idempotency VALUES (?1,?2,?3,?4)")
                .bind(&key)
                .bind("record_worker_skill_outcome")
                .bind(&request_digest)
                .bind(input.attempt_id)
                .execute(&mut *transaction)
                .await?;
            transaction.commit().await?;
        }
        let mut recorded = 0_u32;
        for (revision_id, _pinned_sha256, request_id, role) in pins {
            let Some(request_id) = request_id else {
                self.clear_worker_skill_idempotency(&key).await;
                return Err(skill_asset_error(format!(
                    "pinned skill revision {revision_id} has no intake request for usage binding"
                )));
            };
            match self
                .record_skill_use(&super::NewSkillUse {
                    revision_id: &revision_id,
                    request_id: &request_id,
                    session_id: Some(&session_id),
                    role: &role,
                    outcome: input.outcome,
                    verified: input.verified && input.outcome == "SUCCESS",
                    evidence: input.evidence,
                })
                .await
            {
                Ok(_) => recorded = recorded.saturating_add(1),
                Err(error) => {
                    self.clear_worker_skill_idempotency(&key).await;
                    return Err(match error {
                        Error::Conflict(detail) => Error::Conflict(detail),
                        other => other,
                    });
                }
            }
        }
        Ok(recorded)
    }

    pub async fn report_terminal(&self, report: &WorkerReport, now_ms: i64) -> Result<(), Error> {
        if report.worker_id.trim().is_empty()
            || report.receipt_id.trim().is_empty()
            || report.receipt_id.len() > 128
            || report.generation <= 0
            || !is_sha256(&report.result_sha256)
            || report.reason.len() > 4_096
            || report.reason.chars().any(|character| character == '\0')
            || !matches!(
                report.terminal_status.as_str(),
                "FAILED" | "CANCELLED" | "BLOCKED"
            )
        {
            return Err(Error::Invalid("worker terminal report"));
        }
        let digest = sha256_hex(
            serde_json::to_string(report)
                .expect("report serializes")
                .as_bytes(),
        );
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let receipt: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT request_digest,attempt_id FROM worker_receipts WHERE receipt_id=?1",
        )
        .bind(&report.receipt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((saved_digest, saved_attempt)) = receipt {
            if saved_digest == digest && saved_attempt == report.attempt_id {
                transaction.commit().await?;
                drop(_write);
                self.record_terminal_skill_failure(report).await?;
                return Ok(());
            }
            return Err(Error::Invalid("receipt id reused with different report"));
        }
        let lease: Option<(String, i64, i64, String)> = sqlx::query_as::query_as(
            "SELECT l.worker_id,l.generation,l.expires_at_ms,a.run_id
             FROM worker_leases l JOIN attempts a ON a.id=l.attempt_id
             WHERE l.attempt_id=?1",
        )
        .bind(&report.attempt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (owner, generation, expires_at_ms, run_id) = lease.ok_or(Error::NotFound)?;
        if owner != report.worker_id || generation != report.generation || expires_at_ms <= now_ms {
            return Err(Error::Invalid("stale or expired worker lease"));
        }
        let changed =
            sqlx::query::query("UPDATE attempts SET status=?1 WHERE id=?2 AND status='LEASED'")
                .bind(&report.terminal_status)
                .bind(&report.attempt_id)
                .execute(&mut *transaction)
                .await?
                .rows_affected();
        if changed != 1 {
            return Err(Error::Invalid("attempt is not leased"));
        }
        sqlx::query::query("INSERT INTO worker_receipts VALUES (?1,?2,?3,?4)")
            .bind(&report.receipt_id)
            .bind(&digest)
            .bind(&report.attempt_id)
            .bind(Utc::now().to_rfc3339())
            .execute(&mut *transaction)
            .await?;
        let run_changed = sqlx::query::query(
            "UPDATE runs SET status=?1 WHERE id=?2 AND status IN ('QUEUED','RUNNING','REPAIR_REQUIRED')",
        )
        .bind(&report.terminal_status)
        .bind(&run_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if run_changed == 1 {
            record_event(
                &mut transaction,
                &run_id,
                "run.status_changed",
                &format!(
                    "status={} attempt={} reason={}",
                    report.terminal_status,
                    report.attempt_id,
                    report.reason.chars().take(1_024).collect::<String>()
                ),
            )
            .await?;
        }
        if report.terminal_status == "BLOCKED" {
            // A deterministic progress hold is a control state, not a failed
            // campaign. Preserve Lead work and record a hold so no attempt can
            // be redispatched until an operator decision or verified change.
            let work_item: Option<(String, String)> = sqlx::query_as::query_as(
                "SELECT r.campaign_id,COALESCE(lt.unit_id,aw.unit_id,r.campaign_id)
                 FROM attempts a
                 JOIN runs r ON r.id=a.run_id
                 LEFT JOIN agent_campaign_work_units aw ON aw.attempt_id=a.id
                 LEFT JOIN lead_tasks lt ON lt.attempt_id=a.id
                 WHERE a.id=?1",
            )
            .bind(&report.attempt_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some((campaign_id, work_item_id)) = work_item {
                sqlx::query::query(
                    "INSERT INTO progress_holds
                     (hold_id,campaign_id,work_item_id,state,reason,checkpoint_id,created_at)
                     SELECT ?1,?2,?3,'BLOCKED',?4,NULL,?5
                     WHERE NOT EXISTS (
                       SELECT 1 FROM progress_holds
                       WHERE campaign_id=?2 AND work_item_id=?3 AND resolved_at IS NULL
                     )",
                )
                .bind(Uuid::new_v4().to_string())
                .bind(&campaign_id)
                .bind(&work_item_id)
                .bind(format!(
                    "worker reported BLOCKED receipt={} result={} reason={}",
                    report.receipt_id,
                    report.result_sha256,
                    report.reason.chars().take(1_024).collect::<String>()
                ))
                .bind(Utc::now().to_rfc3339())
                .execute(&mut *transaction)
                .await?;
            }
        } else {
            let now_text = Utc::now().to_rfc3339();
            let repair_retry = if report.terminal_status == "FAILED" {
                super::agent_runtime::schedule_repair_retry_in_tx(
                    &mut transaction,
                    &report.attempt_id,
                    &now_text,
                )
                .await?
            } else {
                None
            };
            if let Some((packet_id, retry_run_id, retry_attempt_id)) = repair_retry {
                record_event(
                    &mut transaction,
                    &report.attempt_id,
                    "repair.auto_retry_scheduled",
                    &format!(
                        "packet={packet_id} previousAttempt={} newAttempt={retry_attempt_id} newRun={retry_run_id} reason={}",
                        report.attempt_id,
                        report.reason.chars().take(512).collect::<String>()
                    ),
                )
                .await?;
            } else {
                super::lead::fail_lead_work(
                    &mut transaction,
                    &report.attempt_id,
                    &format!(
                        "worker terminal {} reason={}",
                        report.terminal_status,
                        report.reason.chars().take(1_024).collect::<String>()
                    ),
                )
                .await?;
            }
        }
        record_event(
            &mut transaction,
            &report.attempt_id,
            "worker.terminal_reported",
            &report.terminal_status,
        )
        .await?;
        transaction.commit().await?;
        drop(_write);
        self.record_terminal_skill_failure(report).await?;
        Ok(())
    }

    async fn record_terminal_skill_failure(&self, report: &WorkerReport) -> Result<(), Error> {
        let evidence: String = format!(
            "worker terminal {} receipt {} result {}: {}",
            report.terminal_status,
            report.receipt_id,
            report.result_sha256,
            report.reason.chars().take(1_600).collect::<String>()
        )
        .chars()
        .take(2_000)
        .collect();
        self.record_worker_skill_outcome(&WorkerSkillOutcome {
            attempt_id: &report.attempt_id,
            worker_id: &report.worker_id,
            generation: report.generation,
            outcome: "FAILURE",
            verified: false,
            idempotency_key: &report.receipt_id,
            evidence: &evidence,
        })
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{WorkerSkillOutcome, validate_assignment_provider_route};
    use crate::db::Error;
    use crate::db::{AgentV3ToolPackWrite, AssignmentSkill, Database, WorkerReport};
    use crate::output_contracts::{SkillCompatibility, SkillContentSections};
    use crate::skill_registry::{SkillRevision, SkillRevisionSource, SkillScope, SkillStatus};
    use chrono::Utc;
    use uuid::Uuid;

    #[test]
    fn fixture_assignments_do_not_require_provider_route_identity() {
        assert!(validate_assignment_provider_route("FIXTURE", "", "", "", "", false).is_ok());
    }

    #[tokio::test]
    async fn workspace_operation_authorization_admits_integrate_shape() {
        let path = std::env::temp_dir().join(format!(
            "factory-worker-integrate-grant-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        assert!(matches!(
            db.workspace_operation_authorization("missing-attempt", "worker-1", 1, "integrate")
                .await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            db.workspace_operation_authorization("missing-attempt", "worker-1", 1, "unknown")
                .await,
            Err(Error::Invalid(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn provider_assignments_require_route_and_delegation_identity() {
        assert!(matches!(
            validate_assignment_provider_route(
                "TRUSTED_LOCAL_PROVIDER",
                "opencode",
                "model",
                "build",
                "",
                false
            ),
            Err(Error::Forbidden(message)) if message == "provider assignment has no route identity"
        ));
        assert!(matches!(
            validate_assignment_provider_route(
                "TRUSTED_LOCAL_PROVIDER",
                "opencode",
                "model",
                "",
                "delegation",
                false
            ),
            Err(Error::Forbidden(message)) if message == "provider assignment has no route identity"
        ));
        assert!(matches!(
            validate_assignment_provider_route(
                "TRUSTED_LOCAL_PROVIDER",
                "",
                "model",
                "build",
                "delegation",
                false
            ),
            Err(Error::Forbidden(message)) if message == "provider assignment has no authorized route"
        ));
    }

    #[test]
    fn worker_report_json_remains_serde_compatible() {
        let legacy = serde_json::json!({
            "attempt_id": "attempt-1",
            "worker_id": "worker-1",
            "generation": 1,
            "receipt_id": "receipt-1",
            "result_sha256": "a".repeat(64),
            "terminal_status": "FAILED"
        });
        let report: WorkerReport = serde_json::from_value(legacy).unwrap();
        assert_eq!(report.reason, "");
        assert_eq!(report.attempt_id, "attempt-1");
        let serialized = serde_json::to_value(&report).unwrap();
        assert!(serialized.get("reason").is_none());
        assert_eq!(serialized["terminal_status"], "FAILED");
    }

    #[tokio::test]
    async fn assignment_freezes_bundle_pins_skill_and_records_exact_use() {
        let path = std::env::temp_dir().join(format!(
            "factory-worker-skill-bundle-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_v3_bridge_fixture_frozen().await.unwrap();
        let now = Utc::now().to_rfc3339();
        let review_after = (Utc::now() + chrono::Duration::days(30)).to_rfc3339();
        {
            let mut connection = db.pool.acquire().await.unwrap();
            sqlx::query::query("PRAGMA foreign_keys=OFF")
                .execute(&mut *connection)
                .await
                .unwrap();
            sqlx::query::query(
                "INSERT INTO intake_requests
                 (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
                  profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
                  submission_json,submission_hash,idempotency_key,created_at,updated_at)
                 VALUES ('request-worker-skill','project-1','objective','REVIEW_PLAN',
                         'profile','profile-revision',1,'hash','profile','action','delegation',
                         'lead','campaign-v3-e2e','{}','hash','intake-worker-skill',?1,?1)",
            )
            .bind(&now)
            .execute(&mut *connection)
            .await
            .unwrap();
        }
        let content = "Advisory guidance that never grants tools, paths or scope.".to_string();
        let revision = SkillRevision {
            revision_id: "worker-skill-rev-1".into(),
            skill_id: "worker-advisory".into(),
            name: "Worker advisory".into(),
            description: "Advisory domain skill for Worker assignment tests.".into(),
            status: SkillStatus::Active,
            scope: SkillScope::Project,
            project_id: Some("project-1".into()),
            request_id: Some("request-worker-skill".into()),
            capability: "rust".into(),
            content: content.clone(),
            content_sha256: super::sha256_hex(content.as_bytes()),
            sections: SkillContentSections {
                purpose: "Advisory guidance only.".into(),
                best_practices: vec!["Follow the frozen Core contract.".into()],
                anti_patterns: vec![],
                security_notes: vec![],
                deprecations: vec![],
                verification: vec!["cargo test".into()],
            },
            source_refs: vec![],
            provenance: "OFFICIAL_DOCUMENTATION".into(),
            license: "MIT".into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: vec![],
                versions: vec!["1.90".into()],
            },
            review_after,
            created_at: now.clone(),
            supersedes_revision_id: None,
            owner_approved_by: None,
            license_reviewed_at: Some(now.clone()),
            license_reviewed_by: Some("owner".into()),
            last_reviewed_at: None,
            expires_at: None,
            source_kind: SkillRevisionSource::Proposal,
            legacy_id: None,
        };
        let saved = db.save_skill_revision(&revision).await.unwrap();
        let skill = AssignmentSkill {
            revision_id: saved.revision_id.clone(),
            skill_id: saved.skill_id.clone(),
            name: saved.name.clone(),
            content: saved.content.clone(),
            content_sha256: saved.content_sha256.clone(),
        };
        db.record_agent_v3_tool_pack(AgentV3ToolPackWrite {
            campaign_id: "campaign-v3-e2e",
            role: "implementer",
            allowed_tools: &["write_file".into(), "run_command".into()],
            gateway_tools: &[],
            skills: std::slice::from_ref(&skill),
            source: "OWNER_CONFIGURED",
            actor: "owner",
        })
        .await
        .unwrap();
        db.materialize_agent_work_graph("campaign-v3-e2e", "owner")
            .await
            .unwrap();
        let assignment = db
            .claim_assignment("skill-worker", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("fixture assignment");
        assert_eq!(assignment.prompt_bundle.role, "implementer");
        assert_eq!(assignment.prompt_bundle.action, "implement");
        assert_eq!(
            assignment.prompt_bundle.schema_id,
            crate::worker_protocol::WORKER_OUTPUT_SCHEMA_ID
        );
        assert_eq!(
            assignment.prompt_bundle.protocol_version,
            crate::worker_protocol::PROTOCOL_VERSION
        );
        crate::worker_protocol::verify_worker_bundle(&assignment.prompt_bundle).unwrap();
        crate::worker_protocol::validate_worker_skills(
            &assignment.skills,
            &assignment.prompt_bundle,
        )
        .unwrap();
        assert_eq!(assignment.skills.len(), 1);
        assert_eq!(assignment.skills[0].revision_id, saved.revision_id);
        assert_eq!(assignment.skills[0].content_sha256, saved.content_sha256);
        assert!(
            assignment
                .prompt_bundle
                .system_prompt
                .contains("worker-skill-rev-1")
        );
        let session_id =
            crate::worker_protocol::worker_skill_session_id(&assignment.lease.attempt_id);
        let pins = db.session_skill_pins(&session_id).await.unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].revision_id, saved.revision_id);
        assert_eq!(pins[0].content_sha256, saved.content_sha256);
        assert_eq!(pins[0].role, "implementer");

        let recorded = db
            .record_worker_skill_outcome(&WorkerSkillOutcome {
                attempt_id: &assignment.lease.attempt_id,
                worker_id: &assignment.lease.worker_id,
                generation: assignment.lease.generation,
                outcome: "SUCCESS",
                verified: true,
                idempotency_key: "candidate:test",
                evidence: "candidate confirmed by Core",
            })
            .await
            .unwrap();
        assert_eq!(recorded, 1);
        let uses = db.skill_uses(&saved.revision_id).await.unwrap();
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].revision_id, saved.revision_id);
        assert_eq!(uses[0].content_sha256, saved.content_sha256);
        assert_eq!(uses[0].session_id.as_deref(), Some(session_id.as_str()));
        assert_eq!(uses[0].request_id, "request-worker-skill");
        assert_eq!(uses[0].outcome, "SUCCESS");
        assert!(uses[0].verified);

        let replay = db
            .record_worker_skill_outcome(&WorkerSkillOutcome {
                attempt_id: &assignment.lease.attempt_id,
                worker_id: &assignment.lease.worker_id,
                generation: assignment.lease.generation,
                outcome: "SUCCESS",
                verified: true,
                idempotency_key: "candidate:test",
                evidence: "candidate confirmed by Core",
            })
            .await
            .unwrap();
        assert_eq!(replay, 0);
        assert_eq!(db.skill_uses(&saved.revision_id).await.unwrap().len(), 1);

        let failed = db
            .record_worker_skill_outcome(&WorkerSkillOutcome {
                attempt_id: &assignment.lease.attempt_id,
                worker_id: &assignment.lease.worker_id,
                generation: assignment.lease.generation,
                outcome: "FAILURE",
                verified: false,
                idempotency_key: "receipt:failed",
                evidence: "worker terminal FAILED receipt failed",
            })
            .await
            .unwrap();
        assert_eq!(failed, 1);
        let uses = db.skill_uses(&saved.revision_id).await.unwrap();
        assert_eq!(uses.len(), 2);
        let failure = uses
            .iter()
            .find(|use_record| use_record.outcome == "FAILURE")
            .expect("failure use");
        assert!(!failure.verified);
        assert_eq!(failure.revision_id, saved.revision_id);
        assert_eq!(failure.content_sha256, saved.content_sha256);

        assert!(matches!(
            db.record_worker_skill_outcome(&WorkerSkillOutcome {
                attempt_id: &assignment.lease.attempt_id,
                worker_id: &assignment.lease.worker_id,
                generation: assignment.lease.generation,
                outcome: "FAILURE",
                verified: true,
                idempotency_key: "receipt:invalid",
                evidence: "invalid",
            })
            .await,
            Err(Error::Invalid(_))
        ));

        let terminal = WorkerReport {
            attempt_id: assignment.lease.attempt_id.clone(),
            worker_id: assignment.lease.worker_id.clone(),
            generation: assignment.lease.generation,
            receipt_id: "terminal-receipt-1".into(),
            result_sha256: "c".repeat(64),
            terminal_status: "FAILED".into(),
            reason: "frozen check failed".into(),
        };
        db.report_terminal(&terminal, Utc::now().timestamp_millis())
            .await
            .unwrap();
        let uses = db.skill_uses(&saved.revision_id).await.unwrap();
        assert_eq!(uses.len(), 3);
        assert!(uses.iter().any(|use_record| {
            use_record.outcome == "FAILURE"
                && !use_record.verified
                && use_record.evidence.contains("terminal-receipt-1")
                && use_record.content_sha256 == saved.content_sha256
        }));
        // Terminal report replay is idempotent for the skill outcome too.
        db.report_terminal(&terminal, Utc::now().timestamp_millis())
            .await
            .unwrap();
        assert_eq!(db.skill_uses(&saved.revision_id).await.unwrap().len(), 3);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    async fn lease_attempt_for_test(db: &Database, attempt_id: &str, generation: i64, now_ms: i64) {
        sqlx::query::query(
            "INSERT OR REPLACE INTO worker_leases(attempt_id,worker_id,generation,expires_at_ms)
             VALUES (?1,'test-worker',?2,?3)",
        )
        .bind(attempt_id)
        .bind(generation)
        .bind(now_ms + 60_000)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query("UPDATE attempts SET status='LEASED' WHERE id=?1")
            .bind(attempt_id)
            .execute(&db.pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn failed_in_place_repair_schedules_automatic_retry_within_route_budget() {
        let path = std::env::temp_dir().join(format!(
            "factory-worker-repair-auto-retry-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_v3_bridge_fixture_frozen().await.unwrap();
        db.materialize_agent_work_graph("campaign-v3-e2e", "owner")
            .await
            .unwrap();
        // The fixture materializer leaves its initial attempt queued; mark it
        // terminal so the claim selects the scheduled repair attempt.
        sqlx::query::query(
            "UPDATE attempts SET status='CANCELLED'
             WHERE run_id IN (SELECT id FROM runs WHERE campaign_id='campaign-v3-e2e')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let view = db.agent_role_view("repairer").await.unwrap();
        let route = &view.effective_route;
        db.update_agent_role_route(
            "repairer",
            view.revision,
            &crate::agent_roles::AgentRoleRouteInput {
                enabled: route.enabled,
                provider: route.provider.clone(),
                model: route.model.clone(),
                base_url: route.base_url.clone(),
                thinking: route.thinking,
                max_input_tokens: route.max_input_tokens,
                max_output_tokens: route.max_output_tokens,
                timeout_seconds: route.timeout_seconds,
                max_retries: 2,
                max_concurrency: route.max_concurrency,
                fallback_policy: route.fallback_policy,
                fallback: route.fallback.clone(),
            },
            "test-owner",
        )
        .await
        .unwrap();
        let candidate_sha = "e".repeat(40);
        let tree_sha = "f".repeat(40);
        let candidate = db
            .seed_agent_rejected_candidate_with_tree_fixture(
                "campaign-v3-e2e",
                &candidate_sha,
                &tree_sha,
            )
            .await
            .unwrap();
        db.seed_agent_repair_context_fixture(
            "campaign-v3-e2e",
            &candidate,
            "unit-v3-e2e",
            "campaign-v3-e2e",
            "native/src/v3_e2e.rs",
            &["true".to_string()],
            true,
        )
        .await
        .unwrap();
        let packet = db
            .create_agent_repair_packet(crate::db::NewAgentRepairPacket {
                campaign_id: "campaign-v3-e2e",
                rejected_candidate_id: &candidate,
            })
            .await
            .unwrap();
        let (attempt_id, _) = db
            .schedule_v3_repair_attempt(&packet, "fix the failed frozen check")
            .await
            .unwrap();
        let now_ms = Utc::now().timestamp_millis();
        let report = |attempt_id: &str, generation: i64, receipt: &str| WorkerReport {
            attempt_id: attempt_id.into(),
            worker_id: "test-worker".into(),
            generation,
            receipt_id: receipt.into(),
            result_sha256: "c".repeat(64),
            terminal_status: "FAILED".into(),
            reason: "frozen check infrastructure failure".into(),
        };
        lease_attempt_for_test(&db, &attempt_id, 1, now_ms).await;
        db.report_terminal(&report(&attempt_id, 1, "retry-receipt-1"), now_ms + 1)
            .await
            .unwrap();
        let units = db.agent_work_units("campaign-v3-e2e").await.unwrap();
        let unit = units
            .iter()
            .find(|unit| unit.unit_id == "unit-v3-e2e")
            .unwrap();
        assert_eq!(unit.status, "RUNNING");
        let first_retry = unit.attempt_id.clone().expect("retry attempt");
        assert_ne!(first_retry, attempt_id);
        assert_eq!(
            db.worker_role_for_attempt(&first_retry).await.unwrap(),
            "repairer"
        );
        assert_eq!(
            db.campaign("campaign-v3-e2e").await.unwrap().status,
            "AUTHORIZED",
            "the Campaign stays active for the automatic repair retry"
        );
        lease_attempt_for_test(&db, &first_retry, 1, now_ms + 2).await;
        db.report_terminal(&report(&first_retry, 1, "retry-receipt-2"), now_ms + 3)
            .await
            .unwrap();
        let units = db.agent_work_units("campaign-v3-e2e").await.unwrap();
        let second_retry = units
            .iter()
            .find(|unit| unit.unit_id == "unit-v3-e2e")
            .unwrap()
            .attempt_id
            .clone()
            .expect("second retry attempt");
        assert_ne!(second_retry, first_retry);
        lease_attempt_for_test(&db, &second_retry, 1, now_ms + 4).await;
        db.report_terminal(&report(&second_retry, 1, "retry-receipt-3"), now_ms + 5)
            .await
            .unwrap();
        assert_eq!(
            db.campaign("campaign-v3-e2e").await.unwrap().status,
            "FAILED",
            "the route maxRetries budget bounds automatic retries"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
