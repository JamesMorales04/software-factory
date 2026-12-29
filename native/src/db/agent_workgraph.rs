//! S2c-1 bridge from a frozen per-role WorkGraph/spec to the existing Worker
//! execution path.
//!
//! The bridge creates one exact `agent_campaign_work_units` row per frozen
//! WorkGraph unit and, when the unit is ready, one Run/Attempt/attempt_specs
//! row that the existing Worker claim and workspace lease machinery already
//! understands. Dependencies are advanced from the existing
//! `advance_lead_task` completion hook. Core remains the only authority.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;
use ts_rs::TS;
use uuid::Uuid;

use super::{Database, Error};

/// Exact WorkUnit scope for one candidate under review. Candidate review must
/// only apply requirements owned by this unit; requirements of other units in
/// the same frozen WorkGraph are deferred deliverables. `None` preserves the
/// legacy single-ActionSpec behavior for fixtures/pre-WorkGraph candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCandidateWorkUnitScope {
    pub campaign_id: String,
    pub graph_revision: u32,
    pub unit_id: String,
    pub unit_spec_json: String,
    pub unit_spec_sha256: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorkUnitRecord {
    pub campaign_id: String,
    pub graph_revision: u32,
    pub unit_id: String,
    pub sequence: u32,
    pub status: String,
    pub spec_revision: Option<u32>,
    pub spec_sha256: String,
    pub unit_spec_sha256: String,
    pub paths: Vec<String>,
    pub depends_on: Vec<String>,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub candidate_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Explicit owner/frozen-spec request to persist a V3 tool pack. A single
/// struct keeps the immutability inputs together and avoids positional
/// confusion between the grant, gateway and skill lists.
pub struct AgentV3ToolPackWrite<'a> {
    pub campaign_id: &'a str,
    pub role: &'a str,
    pub allowed_tools: &'a [String],
    pub gateway_tools: &'a [crate::tool_gateway::GatewayToolSummary],
    pub skills: &'a [crate::db::AssignmentSkill],
    pub source: &'a str,
    pub actor: &'a str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentV3ToolPack {
    pub campaign_id: String,
    pub role: String,
    pub allowed_tools: Vec<String>,
    pub gateway_tools: Vec<crate::tool_gateway::GatewayToolSummary>,
    pub skills: Vec<crate::db::AssignmentSkill>,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentWorkGraphMaterialization {
    pub campaign_id: String,
    pub graph_revision: u32,
    pub spec_revision: Option<u32>,
    pub reused: bool,
    pub units: Vec<AgentWorkUnitRecord>,
}

impl Database {
    /// Resolve the exact materialized WorkUnit that produced or owns this
    /// candidate. Direct attempt/candidate bindings win; a repair result maps
    /// through its immutable repair packet. Unknown/legacy candidates return
    /// `None` so callers keep the existing campaign-wide review bundle.
    pub async fn agent_candidate_work_unit_scope(
        &self,
        candidate_id: &str,
    ) -> Result<Option<AgentCandidateWorkUnitScope>, Error> {
        type Row = (String, i64, String, String, String, String);
        let row: Option<Row> = sqlx::query_as::query_as(
            "SELECT w.campaign_id,w.graph_revision,w.unit_id,w.unit_spec_json,
                    w.unit_spec_sha256,w.paths_json
             FROM agent_campaign_work_units w
             JOIN candidates c ON c.id=?1
             WHERE w.campaign_id=(
                     SELECT r.campaign_id
                     FROM candidates c2
                     JOIN attempts a ON a.id=c2.attempt_id
                     JOIN runs r ON r.id=a.run_id
                     WHERE c2.id=?1
                   )
               AND (w.candidate_id=c.id OR w.attempt_id=c.attempt_id)
             LIMIT 1",
        )
        .bind(candidate_id)
        .fetch_optional(&self.pool)
        .await?;
        let row = match row {
            Some(row) => Some(row),
            None => {
                sqlx::query_as::query_as(
                    "SELECT w.campaign_id,w.graph_revision,w.unit_id,w.unit_spec_json,
                            w.unit_spec_sha256,w.paths_json
                     FROM agent_repair_packets rp
                     JOIN agent_campaign_work_units w
                       ON w.campaign_id=rp.campaign_id AND w.unit_id=rp.work_unit_id
                     WHERE rp.result_candidate_id=?1
                     LIMIT 1",
                )
                .bind(candidate_id)
                .fetch_optional(&self.pool)
                .await?
            }
        };
        let Some((
            campaign_id,
            graph_revision,
            unit_id,
            unit_spec_json,
            unit_spec_sha256,
            paths_json,
        )) = row
        else {
            return Ok(None);
        };
        let graph_revision = u32::try_from(graph_revision)
            .map_err(|_| Error::Validation("agent work unit graph revision".into()))?;
        let paths = serde_json::from_str(&paths_json)
            .map_err(|_| Error::Validation("agent work unit paths".into()))?;
        Ok(Some(AgentCandidateWorkUnitScope {
            campaign_id,
            graph_revision,
            unit_id,
            unit_spec_json,
            unit_spec_sha256,
            paths,
        }))
    }

    /// `None` when this Campaign has no materialized WorkGraph; otherwise true
    /// only when every WorkGraph unit is SUCCEEDED.
    pub async fn campaign_workgraph_complete(
        &self,
        campaign_id: &str,
    ) -> Result<Option<bool>, Error> {
        let mut connection = self.pool.acquire().await?;
        workgraph_units_complete_in_tx(&mut connection, campaign_id).await
    }

    pub async fn agent_v3_tool_pack(
        &self,
        campaign_id: &str,
        role: &str,
    ) -> Result<AgentV3ToolPack, Error> {
        let row: Option<(String, String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT role,allowed_tools_json,gateway_tools_json,skills_json,source
             FROM agent_v3_tool_packs WHERE campaign_id=?1 AND role=?2",
        )
        .bind(campaign_id)
        .bind(role)
        .fetch_optional(&self.pool)
        .await?;
        let Some((role, allowed_json, gateway_json, skills_json, source)) = row else {
            return Err(Error::Forbidden(
                "AGENT_V3_TOOL_PACK_REQUIRED: subscription assignment has no persisted tool pack; re-run agent-runtime materialization to derive it or configure the Owner pack before materializing"
                    .into(),
            ));
        };
        Ok(AgentV3ToolPack {
            campaign_id: campaign_id.into(),
            role,
            allowed_tools: serde_json::from_str(&allowed_json)
                .map_err(|_| Error::Validation("agent V3 allowed tools".into()))?,
            gateway_tools: serde_json::from_str(&gateway_json)
                .map_err(|_| Error::Validation("agent V3 gateway tools".into()))?,
            skills: serde_json::from_str(&skills_json)
                .map_err(|_| Error::Validation("agent V3 skills".into()))?,
            source,
        })
    }

    pub async fn record_agent_v3_tool_pack(
        &self,
        write: AgentV3ToolPackWrite<'_>,
    ) -> Result<AgentV3ToolPack, Error> {
        let AgentV3ToolPackWrite {
            campaign_id,
            role,
            allowed_tools,
            gateway_tools,
            skills,
            source,
            actor,
        } = write;
        if actor.trim().is_empty() || !matches!(role, "implementer" | "repairer") {
            return Err(Error::Invalid("agent V3 tool pack identity"));
        }
        if !matches!(source, "FROZEN_ACTION_SPEC" | "OWNER_CONFIGURED") {
            return Err(Error::Invalid("agent V3 tool pack source"));
        }
        let campaign = self.campaign(campaign_id).await?;
        let action = self.action(&campaign.action_id).await?;
        if !self.agent_work_units(campaign_id).await?.is_empty() {
            return Err(Error::Conflict(
                "AGENT_V3_TOOL_PACK_LOCKED: configure the V3 tool pack before materializing the WorkGraph",
            ));
        }
        let catalog = self.agent_tool_catalog().await?;
        validate_v3_tool_pack(&action.spec, allowed_tools, gateway_tools, skills, &catalog)?;
        let allowed_json = serde_json::to_string(allowed_tools)
            .map_err(|_| Error::Validation("agent V3 allowed tools".into()))?;
        let gateway_json = serde_json::to_string(gateway_tools)
            .map_err(|_| Error::Validation("agent V3 gateway tools".into()))?;
        let skills_json = serde_json::to_string(skills)
            .map_err(|_| Error::Validation("agent V3 skills".into()))?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT role FROM agent_v3_tool_packs WHERE campaign_id=?1 AND role=?2",
        )
        .bind(campaign_id)
        .bind(role)
        .fetch_optional(&mut *tx)
        .await?;
        if existing.is_some() {
            return Err(Error::Conflict(
                "agent V3 tool pack is already persisted for this Campaign/role",
            ));
        }
        sqlx::query::query(
            "INSERT INTO agent_v3_tool_packs
             (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
              created_by,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(campaign_id)
        .bind(role)
        .bind(&allowed_json)
        .bind(&gateway_json)
        .bind(&skills_json)
        .bind(source)
        .bind(actor)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.agent_v3_tool_pack(campaign_id, role).await
    }

    pub async fn agent_work_units(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AgentWorkUnitRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT campaign_id,graph_revision,unit_id,sequence,status,spec_revision,
                    spec_sha256,unit_spec_sha256,paths_json,depends_on_json,run_id,
                    attempt_id,candidate_id,created_at,updated_at
             FROM agent_campaign_work_units WHERE campaign_id=?1
             ORDER BY sequence,unit_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(work_unit_from_row).collect()
    }

    /// Materialize the latest frozen per-role WorkGraph once. A replay returns
    /// the existing bridge rows. Legacy queued attempts from the retained intake
    /// plan are cancelled only when none has been claimed or started.
    /// Project the materialized canonical WorkGraph units into the Campaign
    /// task shape consumed by the existing Campaign UI. Legacy lead_tasks are
    /// retained only for Campaigns that never materialized an agent WorkGraph.
    pub async fn campaign_work_unit_tasks(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<super::LeadTaskRecord>, Error> {
        use sqlx::row::Row;
        let request_id: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM intake_requests WHERE campaign_id=?1 LIMIT 1")
                .bind(campaign_id)
                .fetch_optional(&self.pool)
                .await?;
        let request_id = request_id.map(|(id,)| id).unwrap_or_default();
        let rows = sqlx::query::query(
            "SELECT w.unit_id,w.sequence,w.status,w.unit_spec_json,w.depends_on_json,
                    w.run_id,w.attempt_id,w.candidate_id,w.updated_at,
                    c.commit_sha,c.tree_sha,
                    COALESCE(aps.base_commit,
                             json_extract(w.unit_spec_json,'$.base_commit')) AS base_commit
             FROM agent_campaign_work_units w
             LEFT JOIN attempt_specs aps ON aps.attempt_id=w.attempt_id
             LEFT JOIN candidates c ON c.id=w.candidate_id
             WHERE w.campaign_id=?1
             ORDER BY w.sequence,w.unit_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows {
            let unit_id: String = row.try_get("unit_id")?;
            let depends_json: String = row.try_get("depends_on_json")?;
            let base_commit: String = row
                .try_get::<Option<String>, _>("base_commit")?
                .unwrap_or_default();
            let status: String = row.try_get("status")?;
            tasks.push(super::LeadTaskRecord {
                task_id: format!("work-unit:{unit_id}"),
                campaign_id: campaign_id.into(),
                request_id: request_id.clone(),
                unit_id,
                sequence: i64::from(row.try_get::<i64, _>("sequence")?),
                status,
                base_commit,
                depends_on: serde_json::from_str(&depends_json)
                    .map_err(|_| Error::Invalid("agent work unit dependencies"))?,
                run_id: row.try_get("run_id")?,
                attempt_id: row.try_get("attempt_id")?,
                candidate_id: row.try_get("candidate_id")?,
                candidate_commit: row.try_get("commit_sha")?,
                candidate_tree: row.try_get("tree_sha")?,
                updated_at: row.try_get("updated_at")?,
            });
        }
        Ok(tasks)
    }

    pub async fn materialize_agent_work_graph(
        &self,
        campaign_id: &str,
        actor: &str,
    ) -> Result<AgentWorkGraphMaterialization, Error> {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("agent WorkGraph materialization actor"));
        }
        self.ensure_agent_campaign_preparable(campaign_id).await?;
        let facts = self.agent_campaign_facts(campaign_id).await?;
        let graph_revision = self
            .agent_latest_work_graph_revision(campaign_id)
            .await?
            .ok_or_else(|| Error::Conflict("the Campaign has no frozen WorkGraph"))?;
        let graph = self
            .agent_frozen_work_graph(campaign_id, graph_revision)
            .await?;
        let spec = self.agent_campaign_spec(campaign_id).await.ok();
        let campaign = self.campaign(campaign_id).await?;
        let action = self.action(&campaign.action_id).await?;
        let subscription_mode = matches!(
            self.require_campaign_inference_envelope(campaign_id)
                .await?,
            crate::inference_ledger::CampaignInferenceRequirement::Subscription
        );
        let existing = self.agent_work_units(campaign_id).await?;
        if !existing.is_empty() {
            if existing[0].graph_revision != graph_revision {
                return Err(Error::Conflict(
                    "AGENT_WORKGRAPH_REVISION_CHANGED: materialized units belong to an older WorkGraph revision",
                ));
            }
            if existing[0].spec_revision != spec.as_ref().map(|spec| spec.revision) {
                return Err(Error::Conflict(
                    "AGENT_WORKGRAPH_SPEC_REVISION_CHANGED: materialized units belong to an older specification revision",
                ));
            }
            if subscription_mode {
                // A Campaign materialized before migration 0107 has units but no
                // V3 tool pack. Reuse the frozen ActionSpec to repair it on the
                // next materialize replay instead of leaving every claim with an
                // unrecoverable AGENT_V3_TOOL_PACK_REQUIRED.
                let adopted_skills = self.adopted_skills_for_campaign(campaign_id).await?;
                let now = Utc::now().to_rfc3339();
                let _write = self.write_lock.lock().await;
                let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
                insert_derived_v3_tool_pack_tx(
                    &mut tx,
                    campaign_id,
                    &action.spec,
                    &adopted_skills,
                    actor,
                    &now,
                )
                .await?;
                tx.commit().await?;
            }
            return Ok(AgentWorkGraphMaterialization {
                campaign_id: campaign_id.into(),
                graph_revision,
                spec_revision: spec.map(|spec| spec.revision),
                reused: true,
                units: existing,
            });
        }
        let authorization_paths_json: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT authorized_paths_json FROM campaign_authorizations WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        let authorization_paths: Vec<String> = match authorization_paths_json {
            Some((json,)) => serde_json::from_str(&json).map_err(|_| {
                Error::Validation("Campaign authorization paths are not valid JSON".into())
            })?,
            // A V3 subscription Campaign has no V2 campaign_authorizations row;
            // its path authorization is the frozen ActionSpec, while the V3
            // policy remains the funding/budget authority.
            None if subscription_mode => action.spec.allowed_paths.clone(),
            None => Vec::new(),
        };
        let adopted_skills = self.adopted_skills_for_campaign(campaign_id).await?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        // Re-check under the write lock/transaction: two concurrent materialize
        // requests must reuse, not race into duplicate primary keys.
        let existing_under_lock: Option<(i64, i64, Option<i64>)> = sqlx::query_as::query_as(
            "SELECT COUNT(*),COALESCE(MAX(graph_revision),0),MAX(spec_revision)
             FROM agent_campaign_work_units WHERE campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((count, stored_revision, stored_spec_revision)) = existing_under_lock
            && count > 0
        {
            if u32::try_from(stored_revision).unwrap_or(0) != graph_revision {
                return Err(Error::Conflict(
                    "AGENT_WORKGRAPH_REVISION_CHANGED: materialized units belong to an older WorkGraph revision",
                ));
            }
            let stored_spec_revision = stored_spec_revision
                .map(|revision| {
                    u32::try_from(revision)
                        .map_err(|_| Error::Validation("agent work unit spec revision".into()))
                })
                .transpose()?;
            if stored_spec_revision != spec.as_ref().map(|spec| spec.revision) {
                return Err(Error::Conflict(
                    "AGENT_WORKGRAPH_SPEC_REVISION_CHANGED: materialized units belong to an older specification revision",
                ));
            }
            tx.commit().await?;
            drop(_write);
            return Ok(AgentWorkGraphMaterialization {
                campaign_id: campaign_id.into(),
                graph_revision,
                spec_revision: spec.map(|spec| spec.revision),
                reused: true,
                units: self.agent_work_units(campaign_id).await?,
            });
        }
        // Never replace work that a Worker already holds or started.
        let started: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT a.id,a.status FROM attempts a
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1
               AND (a.status NOT IN ('QUEUED','CANCELLED','FAILED')
                    OR EXISTS (SELECT 1 FROM worker_leases l WHERE l.attempt_id=a.id))
             LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((attempt_id, status)) = started {
            return Err(Error::Forbidden(format!(
                "AGENT_WORKGRAPH_MATERIALIZATION_BLOCKED: legacy attempt {attempt_id} is {status}"
            )));
        }
        // The retained intake start created queued legacy work. It is cancelled
        // atomically before the new frozen graph is materialized.
        sqlx::query::query(
            "UPDATE lead_tasks SET status='CANCELLED',updated_at=?1
             WHERE campaign_id=?2 AND status IN ('PENDING','RUNNING')",
        )
        .bind(&now)
        .bind(campaign_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "UPDATE attempts SET status='CANCELLED'
             WHERE status='QUEUED' AND run_id IN
               (SELECT id FROM runs WHERE campaign_id=?1)",
        )
        .bind(campaign_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query::query(
            "UPDATE runs SET status='CANCELLED'
             WHERE campaign_id=?1 AND status='QUEUED'",
        )
        .bind(campaign_id)
        .execute(&mut *tx)
        .await?;
        let mut sequence = 0u32;
        for unit in &graph.units {
            if unit.paths.is_empty() {
                return Err(Error::Validation(format!(
                    "agent WorkGraph unit {} has no paths",
                    unit.id
                )));
            }
            crate::agentic::validate_work_unit_contract(unit).map_err(|detail| {
                Error::Validation(format!("AGENT_WORKGRAPH_UNIT_INVALID: {detail}"))
            })?;
            if unit.depends_on.len() > 1 {
                return Err(Error::Validation(format!(
                    "AGENT_WORKGRAPH_UNIT_INVALID: agent WorkGraph unit {} has multiple dependencies; an explicit integrated candidate is required",
                    unit.id
                )));
            }
            validate_unit_scope(
                &unit.id,
                &unit.paths,
                &facts.allowed_paths,
                &facts.forbidden_paths,
                &action.spec.allowed_paths,
                &authorization_paths,
            )?;
            let mut unit_spec = action.spec.clone();
            unit_spec.allowed_paths = unit.paths.clone();
            unit_spec.objective = unit.objective.clone();
            unit_spec.objective_sha256 = super::sha256_hex(unit_spec.objective.as_bytes());
            if super::sha256_hex(unit_spec.objective.as_bytes()) != unit_spec.objective_sha256 {
                return Err(Error::Validation(
                    "agent WorkGraph unit spec objective hash mismatch".into(),
                ));
            }
            let unit_spec_json = serde_json::to_string(&unit_spec)
                .map_err(|_| Error::Validation("agent WorkGraph unit spec encoding".into()))?;
            let unit_spec_sha256 = super::sha256_hex(unit_spec_json.as_bytes());
            let paths_json = serde_json::to_string(&unit.paths)
                .map_err(|_| Error::Validation("agent WorkGraph unit paths".into()))?;
            let depends_json = serde_json::to_string(&unit.depends_on)
                .map_err(|_| Error::Validation("agent WorkGraph unit dependencies".into()))?;
            sqlx::query::query(
                "INSERT INTO agent_campaign_work_units
                 (campaign_id,graph_revision,unit_id,sequence,status,spec_revision,
                  spec_sha256,unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,
                  run_id,attempt_id,candidate_id,created_at,updated_at)
                 VALUES (?1,?2,?3,?4,'PENDING',?5,?6,?7,?8,?9,?10,NULL,NULL,NULL,?11,?11)",
            )
            .bind(campaign_id)
            .bind(i64::from(graph_revision))
            .bind(&unit.id)
            .bind(i64::from(sequence))
            .bind(spec.as_ref().map(|spec| i64::from(spec.revision)))
            .bind(
                spec.as_ref()
                    .map(|spec| spec.spec_sha256.as_str())
                    .unwrap_or(&unit_spec_sha256),
            )
            .bind(&unit_spec_json)
            .bind(&unit_spec_sha256)
            .bind(&paths_json)
            .bind(&depends_json)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            sequence = sequence.saturating_add(1);
        }
        if subscription_mode {
            insert_derived_v3_tool_pack_tx(
                &mut tx,
                campaign_id,
                &action.spec,
                &adopted_skills,
                actor,
                &now,
            )
            .await?;
        }
        schedule_ready_agent_units_tx(&mut tx, campaign_id).await?;
        tx.commit().await?;
        let units = self.agent_work_units(campaign_id).await?;
        Ok(AgentWorkGraphMaterialization {
            campaign_id: campaign_id.into(),
            graph_revision,
            spec_revision: spec.map(|spec| spec.revision),
            reused: false,
            units,
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_unit_scope(
    unit_id: &str,
    paths: &[String],
    facts_allowed: &[String],
    facts_forbidden: &[String],
    action_allowed: &[String],
    authorization_allowed: &[String],
) -> Result<(), Error> {
    if paths.is_empty() {
        return Err(Error::Validation(format!(
            "agent WorkGraph unit {unit_id} has no paths"
        )));
    }
    if action_allowed.is_empty() || authorization_allowed.is_empty() {
        return Err(Error::Forbidden(format!(
            "AGENT_WORKGRAPH_SCOPE: unit {unit_id} has no frozen ActionSpec/authorization path scope"
        )));
    }
    for path in paths {
        if !crate::lead::is_safe_relative_path(path) {
            return Err(Error::Validation(format!(
                "agent WorkGraph unit {unit_id} has an unsafe path"
            )));
        }
        for (scope, allowed) in [
            ("Campaign", facts_allowed),
            ("ActionSpec", action_allowed),
            ("authorization", authorization_allowed),
        ] {
            if !allowed.is_empty()
                && !allowed
                    .iter()
                    .any(|granted| crate::lead::path_within(path, granted))
            {
                return Err(Error::Forbidden(format!(
                    "AGENT_WORKGRAPH_SCOPE: unit {unit_id} path is outside the {scope} scope"
                )));
            }
        }
        if facts_forbidden.iter().any(|forbidden| {
            path == forbidden
                || path.starts_with(&format!("{forbidden}/"))
                || forbidden.starts_with(&format!("{path}/"))
        }) {
            return Err(Error::Forbidden(format!(
                "AGENT_WORKGRAPH_SCOPE: unit {unit_id} path is forbidden"
            )));
        }
    }
    Ok(())
}

async fn insert_derived_v3_tool_pack_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    spec: &crate::db::ActionSpec,
    adopted_skills: &[crate::db::AssignmentSkill],
    actor: &str,
    now: &str,
) -> Result<(), Error> {
    let existing: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT role FROM agent_v3_tool_packs WHERE campaign_id=?1 AND role='implementer'",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    if existing.is_some() {
        return Ok(());
    }
    // The V3 subscription Campaign has no V2 allowed_tools_json. Derive a
    // minimal default-deny pack from the frozen ActionSpec: ordinary read and
    // file operations need allowed paths, commands require a frozen check. No
    // model output or implicit broad tool is accepted.
    let mut allowed_tools = vec![
        "read_file".to_string(),
        "list_dir".to_string(),
        "grep".to_string(),
        "write_file".to_string(),
        "patch_file".to_string(),
        "delete_file".to_string(),
        "rename_file".to_string(),
    ];
    if !spec.checks.is_empty() {
        allowed_tools.push("run_command".to_string());
    }
    if spec.environment_required {
        allowed_tools.push("install_tool".to_string());
    }
    validate_v3_tool_pack(spec, &allowed_tools, &[], adopted_skills, &[])?;
    let allowed_json = serde_json::to_string(&allowed_tools)
        .map_err(|_| Error::Validation("agent V3 allowed tools".into()))?;
    let skills_json = serde_json::to_string(adopted_skills)
        .map_err(|_| Error::Validation("agent V3 skills".into()))?;
    sqlx::query::query(
        "INSERT INTO agent_v3_tool_packs
         (campaign_id,role,allowed_tools_json,gateway_tools_json,skills_json,source,
          created_by,created_at)
         VALUES (?1,'implementer',?2,'[]',?3,'FROZEN_ACTION_SPEC',?4,?5)",
    )
    .bind(campaign_id)
    .bind(&allowed_json)
    .bind(&skills_json)
    .bind(actor)
    .bind(now)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

fn validate_v3_tool_pack(
    spec: &crate::db::ActionSpec,
    allowed_tools: &[String],
    gateway_tools: &[crate::tool_gateway::GatewayToolSummary],
    skills: &[crate::db::AssignmentSkill],
    catalog: &[crate::agent_tools::AgentToolCatalogEntry],
) -> Result<(), Error> {
    let _ = crate::tool_registry::validate_tool_pack(
        allowed_tools,
        spec,
        gateway_tools,
        skills,
        catalog,
    )
    .map_err(Error::Forbidden)?;
    Ok(())
}

/// Test-support only: build one V3 subscription Campaign with an ENABLED policy,
/// a frozen one-unit WorkGraph/spec and materialized Worker attempts. It is used
/// by the Worker end-to-end fixture test and never compiled in production.
#[cfg(any(test, feature = "test-support"))]
impl Database {
    /// Test-support only: simulate a corrupted/tampered immutable pack without
    /// widening the production API. The production trigger is re-created only
    /// on a fresh database; tests use an isolated file.
    pub async fn overwrite_agent_v3_tool_pack_fixture(
        &self,
        campaign_id: &str,
        role: &str,
        allowed_tools: &[&str],
        gateway_tools: &[crate::tool_gateway::GatewayToolSummary],
    ) -> Result<(), Error> {
        sqlx::query::query("DROP TRIGGER IF EXISTS agent_v3_tool_packs_immutable_update")
            .execute(&self.pool)
            .await?;
        let allowed = serde_json::to_string(allowed_tools)
            .map_err(|_| Error::Validation("fixture V3 allowed tools".into()))?;
        let gateway = serde_json::to_string(gateway_tools)
            .map_err(|_| Error::Validation("fixture V3 gateway tools".into()))?;
        sqlx::query::query(
            "UPDATE agent_v3_tool_packs SET allowed_tools_json=?1,gateway_tools_json=?2
             WHERE campaign_id=?3 AND role=?4",
        )
        .bind(&allowed)
        .bind(&gateway)
        .bind(campaign_id)
        .bind(role)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn seed_agent_v3_bridge_fixture(&self) -> Result<(), Error> {
        self.seed_agent_v3_bridge_fixture_frozen().await?;
        self.materialize_agent_work_graph("campaign-v3-e2e", "owner")
            .await?;
        Ok(())
    }

    pub async fn seed_agent_v3_bridge_fixture_frozen(&self) -> Result<(), Error> {
        use crate::agentic::{FrozenSpec, PlannedWorkUnit, ValidatedWorkGraph};
        use crate::db::FreezeAgentCampaign;
        self.seed_agent_campaign_wiring_fixture().await?;
        let now_text = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-v3-e2e','action-1','BLOCKED_AUTHORIZATION',?1)",
        )
        .bind(&now_text)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES ('campaign-v3-e2e','SUBSCRIPTION',?1,?2)",
        )
        .bind(Utc::now().timestamp_millis())
        .bind("a".repeat(64))
        .execute(&self.pool)
        .await?;
        let settings = self
            .save_provider_settings(
                &crate::db::ProviderSettingsWrite {
                    provider: "opencode-go".into(),
                    kind: "openai-chat-completions".into(),
                    model: "model".into(),
                    base_url: "https://opencode.ai/inference/go/openai/v1".into(),
                    auth_mode: "api_key".into(),
                    credential_secret: "ciphertext".into(),
                    credential_fingerprint: "fingerprint".into(),
                    enabled: true,
                    is_default: false,
                    max_turns: 4,
                    max_input_tokens: 128_000,
                    max_output_tokens: 32_768,
                    max_cost_micros: 500_000,
                    input_micros_per_million: 1_000,
                    output_micros_per_million: 2_000,
                },
                "owner",
            )
            .await?;
        use crate::execution_policy::{
            ExecutionPolicyV3, FundingPolicy, OperationLimits, OwnerBillingAssumption,
            OwnerControlledExtraUsage, ProgressPolicy, ProviderEntitlement, QuotaObservation,
            SubscriptionAdmissionBasis, SubscriptionBinding, SubscriptionRoute,
        };
        let now = Utc::now().timestamp_millis();
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("opencode-go"),
            entitlement: ProviderEntitlement::Unknown {
                reason: "fixture route".into(),
            },
            provider_account_id: String::new(),
            plan_id: "OWNER_CONFIRMED".into(),
            model_id: "model".into(),
            settings_revision: settings.revision.to_string(),
            entitlement_verified: false,
            no_charge_route_verified: false,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota: QuotaObservation::Unknown {
                observed_at_ms: now,
                reason: "fixture quota".into(),
            },
            admission_basis: SubscriptionAdmissionBasis::OwnerConfirmedConfiguration {
                assumption: OwnerBillingAssumption {
                    assumption_id: "fixture-assumption".into(),
                    confirmed_by: "owner".into(),
                    confirmed_at_ms: now.saturating_sub(10),
                    valid_until_ms: now.saturating_add(3_600_000),
                    extra_usage: OwnerControlledExtraUsage::Disabled,
                    statement: "Owner confirms Extra Usage is disabled for this route".into(),
                },
            },
        };
        let binding_json = serde_json::to_string(&binding)
            .map_err(|_| Error::Validation("fixture V3 binding encoding".into()))?;
        let policy = ExecutionPolicyV3 {
            policy_id: "subscription:fixture-authorization".into(),
            authorization_id: "fixture-authorization".into(),
            authorization_revision: 1,
            funding: FundingPolicy::Subscription {
                grant_id: "owner-admission:fixture".into(),
                binding_sha256: super::sha256_hex(binding_json.as_bytes()),
                binding: Box::new(binding),
            },
            scope_sha256: "a".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: crate::execution_policy::ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(32_768).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        };
        let policy_json = serde_json::to_string(&policy)
            .map_err(|_| Error::Validation("fixture V3 policy encoding".into()))?;
        let digest = super::sha256_hex(policy_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO subscription_funding_policies
             (campaign_id,authorization_id,policy_json,policy_sha256,state,reason,
              observed_at_ms,resets_at_ms,created_at_ms,updated_at_ms)
             VALUES ('campaign-v3-e2e','fixture-authorization',?1,?2,'ENABLED',
                     'fixture-admission',?3,NULL,?3,?3)",
        )
        .bind(&policy_json)
        .bind(&digest)
        .bind(now)
        .execute(&self.pool)
        .await?;
        sqlx::query::query("UPDATE campaigns SET status='AUTHORIZED' WHERE id='campaign-v3-e2e'")
            .execute(&self.pool)
            .await?;
        self.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-v3-e2e",
            operation_id: "campaign-v3-e2e",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await?;
        let graph = ValidatedWorkGraph {
            units: vec![PlannedWorkUnit {
                id: "unit-v3-e2e".into(),
                title: "v3 e2e".into(),
                objective: "v3 e2e objective".into(),
                depends_on: Vec::new(),
                paths: vec!["native/src/v3_e2e.rs".into()],
                acceptance: vec!["v3 e2e".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-v3-e2e".into()],
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        self.freeze_agent_work_graph("campaign-v3-e2e", 1, &graph, "owner")
            .await?;
        self.freeze_agent_campaign_spec(
            "campaign-v3-e2e",
            1,
            1,
            &FrozenSpec {
                revision: 1,
                summary: "v3 e2e spec".into(),
                requirements: Vec::new(),
                assumptions: Vec::new(),
                risks: Vec::new(),
                spec_sha256: "b".repeat(64),
            },
            "owner",
        )
        .await?;
        Ok(())
    }
}

fn work_unit_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgentWorkUnitRecord, Error> {
    let paths_json: String = row.try_get("paths_json")?;
    let depends_json: String = row.try_get("depends_on_json")?;
    Ok(AgentWorkUnitRecord {
        campaign_id: row.try_get("campaign_id")?,
        graph_revision: u32::try_from(row.try_get::<i64, _>("graph_revision")?)
            .map_err(|_| Error::Validation("agent work unit graph revision".into()))?,
        unit_id: row.try_get("unit_id")?,
        sequence: u32::try_from(row.try_get::<i64, _>("sequence")?)
            .map_err(|_| Error::Validation("agent work unit sequence".into()))?,
        status: row.try_get("status")?,
        spec_revision: row
            .try_get::<Option<i64>, _>("spec_revision")?
            .map(|value| {
                u32::try_from(value)
                    .map_err(|_| Error::Validation("agent work unit spec revision".into()))
            })
            .transpose()?,
        spec_sha256: row.try_get("spec_sha256")?,
        unit_spec_sha256: row.try_get("unit_spec_sha256")?,
        paths: serde_json::from_str(&paths_json)
            .map_err(|_| Error::Validation("agent work unit paths".into()))?,
        depends_on: serde_json::from_str(&depends_json)
            .map_err(|_| Error::Validation("agent work unit dependencies".into()))?,
        run_id: row.try_get("run_id")?,
        attempt_id: row.try_get("attempt_id")?,
        candidate_id: row.try_get("candidate_id")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

pub(super) async fn schedule_ready_agent_units_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
) -> Result<u64, Error> {
    let root: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT ac.id,json_extract(acs.spec_json,'$.base_commit') FROM campaigns c
         JOIN actions ac ON ac.id=c.action_id
         JOIN action_specs acs ON acs.action_id=ac.id
         WHERE c.id=?1",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((action_id, root_base_commit)) = root else {
        return Err(Error::Validation(
            "agent WorkGraph Campaign has no frozen root ActionSpec".into(),
        ));
    };
    let rows = sqlx::query::query(
        "SELECT unit_id,graph_revision,unit_spec_json,unit_spec_sha256,depends_on_json
         FROM agent_campaign_work_units
         WHERE campaign_id=?1 AND status='PENDING' ORDER BY sequence,unit_id",
    )
    .bind(campaign_id)
    .fetch_all(&mut *connection)
    .await?;
    let now = Utc::now().to_rfc3339();
    let mut scheduled = 0u64;
    for row in rows {
        let unit_id: String = row.try_get("unit_id")?;
        let graph_revision: i64 = row.try_get("graph_revision")?;
        let unit_spec_json: String = row.try_get("unit_spec_json")?;
        let unit_spec_sha256: String = row.try_get("unit_spec_sha256")?;
        let depends_json: String = row.try_get("depends_on_json")?;
        let depends: Vec<String> = serde_json::from_str(&depends_json)
            .map_err(|_| Error::Validation("agent work unit dependencies".into()))?;
        let base_commit = match depends.as_slice() {
            [] => root_base_commit.clone(),
            [dependency] => {
                let dependency_row: Option<(String, Option<String>)> = sqlx::query_as::query_as(
                    "SELECT status,candidate_id FROM agent_campaign_work_units
                     WHERE campaign_id=?1 AND unit_id=?2",
                )
                .bind(campaign_id)
                .bind(dependency)
                .fetch_optional(&mut *connection)
                .await?;
                let Some((status, Some(candidate_id))) = dependency_row else {
                    continue;
                };
                if status != "SUCCEEDED" {
                    continue;
                }
                let accepted: Option<(String,)> = sqlx::query_as::query_as(
                    "SELECT c.commit_sha FROM candidates c
                     JOIN gate_decisions_current gd ON gd.candidate_id=c.id
                     WHERE c.id=?1 AND gd.outcome='ACCEPTED'",
                )
                .bind(&candidate_id)
                .fetch_optional(&mut *connection)
                .await?;
                let Some((commit_sha,)) = accepted else {
                    continue;
                };
                if commit_sha.trim().is_empty() {
                    return Err(Error::Validation(format!(
                        "agent WorkGraph dependency {dependency} has an empty accepted candidate base"
                    )));
                }
                commit_sha
            }
            _ => {
                return Err(Error::Validation(format!(
                    "agent WorkGraph unit {unit_id} has multiple dependencies; an explicit integrated candidate is required"
                )));
            }
        };
        let (attempt_spec_json, attempt_spec_sha256) = if depends.is_empty() {
            (unit_spec_json, unit_spec_sha256)
        } else {
            // A dependent unit builds on the accepted parent candidate, not on
            // the root base. The frozen WorkUnit row stays immutable; the
            // derived attempt ActionSpec carries the inherited base commit and
            // a matching digest so Worker, candidate, verifier and reviewer
            // bindings all agree on the exact base.
            let mut spec: crate::db::ActionSpec = serde_json::from_str(&unit_spec_json)
                .map_err(|_| Error::Validation("stored agent work unit ActionSpec".into()))?;
            spec.base_commit = base_commit.clone();
            let spec_json = serde_json::to_string(&spec)
                .map_err(|_| Error::Validation("derived agent work unit ActionSpec".into()))?;
            let spec_sha256 = super::sha256_hex(spec_json.as_bytes());
            (spec_json, spec_sha256)
        };
        let run_id = Uuid::new_v4().to_string();
        let attempt_id = Uuid::new_v4().to_string();
        sqlx::query::query("INSERT INTO runs VALUES (?1,?2,'QUEUED',?3)")
            .bind(&run_id)
            .bind(campaign_id)
            .bind(&now)
            .execute(&mut *connection)
            .await?;
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at) VALUES (?1,?2,'QUEUED',?3)",
        )
        .bind(&attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&mut *connection)
        .await?;
        sqlx::query::query(
            "INSERT INTO attempt_specs(attempt_id,action_id,base_commit,spec_json,spec_sha256)
             VALUES (?1,?2,?3,?4,?5)",
        )
        .bind(&attempt_id)
        .bind(&action_id)
        .bind(&base_commit)
        .bind(&attempt_spec_json)
        .bind(&attempt_spec_sha256)
        .execute(&mut *connection)
        .await?;
        sqlx::query::query(
            "UPDATE agent_campaign_work_units
             SET status='RUNNING',run_id=?1,attempt_id=?2,updated_at=?3
             WHERE campaign_id=?4 AND unit_id=?5 AND status='PENDING'",
        )
        .bind(&run_id)
        .bind(&attempt_id)
        .bind(&now)
        .bind(campaign_id)
        .bind(&unit_id)
        .execute(&mut *connection)
        .await?;
        // Durably bind every scheduled Attempt to its exact frozen WorkGraph
        // revision/unit so repair-packet derivation never depends on the latest
        // graph revision or on test-only fixture rows.
        sqlx::query::query(
            "INSERT OR IGNORE INTO agent_attempt_work_units
             (attempt_id,campaign_id,work_graph_revision,work_unit_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,'core-scheduler',?5)",
        )
        .bind(&attempt_id)
        .bind(campaign_id)
        .bind(graph_revision)
        .bind(&unit_id)
        .bind(&now)
        .execute(&mut *connection)
        .await?;
        scheduled = scheduled.saturating_add(1);
    }
    Ok(scheduled)
}

/// Candidate recording is not acceptance. Attach the candidate identity for
/// traceability but leave the unit RUNNING and keep dependents PENDING until
/// the deterministic Gate records ACCEPTED through `apply_gate_outcome_tx`.
pub(super) async fn advance_agent_work_unit_tx(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<Option<String>, Error> {
    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT campaign_id,unit_id FROM agent_campaign_work_units WHERE attempt_id=?1",
    )
    .bind(attempt_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((campaign_id, unit_id)) = row else {
        return Ok(None);
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query::query(
        "UPDATE agent_campaign_work_units
         SET candidate_id=(SELECT id FROM candidates WHERE attempt_id=?1),updated_at=?2
         WHERE campaign_id=?3 AND unit_id=?4 AND status='RUNNING'",
    )
    .bind(attempt_id)
    .bind(&now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?;
    Ok(Some(campaign_id))
}

/// Gate-decision hook. Only a deterministic Gate ACCEPTED decision may mark
/// its WorkGraph unit SUCCEEDED and schedule ready dependents; pending Gate
/// decisions, REPAIR_REQUIRED and every other non-accepted outcome leave the
/// unit and dependents unchanged.
/// Whether a materialized WorkGraph has no unfinished active work. `None`
/// means the Campaign has no materialized work units (legacy Campaign
/// projection keeps its existing behavior). An accepted parent candidate does
/// not complete the request while a dependent unit is PENDING or has an active
/// Run. A legacy residual `RUNNING` unit whose Run is `BLOCKED` by a progress
/// hold that an operator already resolved is settled history, not active work.
pub(super) async fn workgraph_units_complete_in_tx(
    connection: &mut SqliteConnection,
    campaign_id: &str,
) -> Result<Option<bool>, Error> {
    let (total, active): (i64, i64) = sqlx::query_as::query_as(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE
                  WHEN w.status <> 'SUCCEEDED'
                   AND NOT (
                     w.status='RUNNING'
                     AND r.status='BLOCKED'
                     AND NOT EXISTS (
                       SELECT 1 FROM progress_holds ph
                       WHERE ph.campaign_id=w.campaign_id
                         AND ph.work_item_id=w.unit_id
                         AND ph.resolved_at IS NULL
                     )
                   )
                  THEN 1 ELSE 0 END),0)
         FROM agent_campaign_work_units w
         LEFT JOIN runs r ON r.id=w.run_id
         WHERE w.campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_one(&mut *connection)
    .await?;
    Ok((total > 0).then_some(active == 0))
}

pub(super) async fn apply_gate_outcome_tx(
    connection: &mut SqliteConnection,
    candidate_id: &str,
    outcome: &str,
) -> Result<(), Error> {
    if outcome != "ACCEPTED" {
        return Ok(());
    }
    let current: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT outcome FROM gate_decisions_current WHERE candidate_id=?1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    if current.as_ref().map(|(outcome,)| outcome.as_str()) != Some("ACCEPTED") {
        return Ok(());
    }
    let direct: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT w.campaign_id,w.unit_id
         FROM candidates c
         JOIN attempts a ON a.id=c.attempt_id
         JOIN agent_campaign_work_units w ON w.attempt_id=a.id
         WHERE c.id=?1
         LIMIT 1",
    )
    .bind(candidate_id)
    .fetch_optional(&mut *connection)
    .await?;
    let unit = if let Some(unit) = direct {
        Some(unit)
    } else {
        let repair: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT rp.campaign_id,rp.work_unit_id FROM agent_repair_packets rp
             WHERE rp.result_candidate_id=?1
             LIMIT 1",
        )
        .bind(candidate_id)
        .fetch_optional(&mut *connection)
        .await?;
        if repair.is_some() {
            repair
        } else {
            sqlx::query_as::query_as(
                "SELECT w.campaign_id,w.unit_id
                 FROM candidates c
                 JOIN attempts a ON a.id=c.attempt_id
                 JOIN runs r ON r.id=a.run_id
                 JOIN agent_campaign_work_units w ON w.campaign_id=r.campaign_id
                 JOIN candidates previous ON previous.id=w.candidate_id
                 WHERE c.id=?1
                   AND EXISTS (
                     SELECT 1 FROM json_each(c.lineage_json)
                     WHERE value=previous.commit_sha
                   )
                 LIMIT 1",
            )
            .bind(candidate_id)
            .fetch_optional(&mut *connection)
            .await?
        }
    };
    let Some((campaign_id, unit_id)) = unit else {
        return Ok(());
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query::query(
        "UPDATE agent_campaign_work_units
         SET status='SUCCEEDED',candidate_id=?1,updated_at=?2
         WHERE campaign_id=?3 AND unit_id=?4 AND status IN ('RUNNING','SUCCEEDED')",
    )
    .bind(candidate_id)
    .bind(&now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?;
    schedule_ready_agent_units_tx(connection, &campaign_id).await?;
    Ok(())
}

pub(super) async fn fail_agent_work_unit_tx(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<Option<String>, Error> {
    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT campaign_id,unit_id FROM agent_campaign_work_units WHERE attempt_id=?1",
    )
    .bind(attempt_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((campaign_id, unit_id)) = row else {
        return Ok(None);
    };
    let now = Utc::now().to_rfc3339();
    sqlx::query::query(
        "UPDATE agent_campaign_work_units SET status='FAILED',updated_at=?1
         WHERE campaign_id=?2 AND unit_id=?3",
    )
    .bind(&now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?;
    // Cancel every transitive dependent, not only the direct children.
    let mut frontier = vec![unit_id];
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for failed_parent in frontier {
            let dependents: Vec<(String,)> = sqlx::query_as::query_as(
                "SELECT unit_id FROM agent_campaign_work_units
                 WHERE campaign_id=?1 AND status='PENDING'
                   AND EXISTS (
                     SELECT 1 FROM json_each(agent_campaign_work_units.depends_on_json)
                     WHERE value=?2
                   )",
            )
            .bind(&campaign_id)
            .bind(&failed_parent)
            .fetch_all(&mut *connection)
            .await?;
            for (dependent,) in dependents {
                sqlx::query::query(
                    "UPDATE agent_campaign_work_units SET status='CANCELLED',updated_at=?1
                     WHERE campaign_id=?2 AND unit_id=?3 AND status='PENDING'",
                )
                .bind(&now)
                .bind(&campaign_id)
                .bind(&dependent)
                .execute(&mut *connection)
                .await?;
                next.push(dependent);
            }
        }
        frontier = next;
    }
    Ok(Some(campaign_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::{FrozenSpec, PlannedWorkUnit, ValidatedWorkGraph};
    use crate::db::{FreezeAgentCampaign, QualityReceiptInput, QualityRole, ReviewMechanism};
    use crate::quality::{EvidenceKind, GateOutcome, ReceiptResult};

    async fn setup(db: &Database) -> AgentWorkGraphMaterialization {
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_and_materialize(db).await
    }

    async fn freeze_and_materialize(db: &Database) -> AgentWorkGraphMaterialization {
        freeze_only(db).await;
        db.materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap()
    }

    async fn freeze_with_units(db: &Database, units: Vec<PlannedWorkUnit>) {
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let topological_order = units.iter().map(|unit| unit.id.clone()).collect();
        let graph = ValidatedWorkGraph {
            units,
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order,
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let spec = FrozenSpec {
            revision: 1,
            summary: "frozen spec".into(),
            requirements: Vec::new(),
            assumptions: Vec::new(),
            risks: Vec::new(),
            spec_sha256: "b".repeat(64),
        };
        db.freeze_agent_campaign_spec("campaign-1", 1, 1, &spec, "owner")
            .await
            .unwrap();
    }

    async fn freeze_only(db: &Database) {
        freeze_with_units(
            db,
            vec![
                PlannedWorkUnit {
                    id: "unit-a".into(),
                    title: "a".into(),
                    objective: "root unit".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["a passes".into()],
                },
                PlannedWorkUnit {
                    id: "unit-b".into(),
                    title: "b".into(),
                    objective: "dependent unit".into(),
                    depends_on: vec!["unit-a".into()],
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["b passes".into()],
                },
            ],
        )
        .await;
    }

    fn deterministic_receipt(
        spec_sha256: &str,
        commit_sha: &str,
        tree_sha: &str,
        id: &str,
        principal: &str,
        result: ReceiptResult,
    ) -> QualityReceiptInput {
        QualityReceiptInput {
            receipt_id: id.into(),
            principal_id: principal.into(),
            reviewer_role: None,
            oracle_digest: String::new(),
            environment_revision_sha256: String::new(),
            environment_revision_seq: 0,
            action_spec_sha256: spec_sha256.into(),
            commit_sha: commit_sha.into(),
            tree_sha: tree_sha.into(),
            result,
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
        }
    }

    async fn record_verifier_gate(
        db: &Database,
        candidate_id: &str,
        spec_sha256: &str,
        commit_sha: &str,
        tree_sha: &str,
        result: ReceiptResult,
    ) -> Option<crate::db::GateRecord> {
        let receipt = deterministic_receipt(
            spec_sha256,
            commit_sha,
            tree_sha,
            &format!("verifier-{candidate_id}"),
            "verifier-bridge",
            result,
        );
        db.record_quality_receipt(candidate_id, QualityRole::Verifier, &receipt)
            .await
            .unwrap()
            .gate
    }

    async fn record_reviewer_gate(
        db: &Database,
        candidate_id: &str,
        spec_sha256: &str,
        commit_sha: &str,
        tree_sha: &str,
        result: ReceiptResult,
    ) -> Option<crate::db::GateRecord> {
        let receipt = deterministic_receipt(
            spec_sha256,
            commit_sha,
            tree_sha,
            &format!("reviewer-{candidate_id}"),
            "reviewer-bridge",
            result,
        );
        db.record_quality_receipt(candidate_id, QualityRole::Reviewer, &receipt)
            .await
            .unwrap()
            .gate
    }

    async fn record_parent_candidate(
        db: &Database,
        unit: &AgentWorkUnitRecord,
        candidate_id: &str,
        commit_sha: &str,
        tree_sha: &str,
    ) {
        let attempt_id = unit.attempt_id.as_deref().unwrap();
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at)
             VALUES (?1,?2,?3,?4,?5,'worker-bridge',?6)",
        )
        .bind(candidate_id)
        .bind(attempt_id)
        .bind(&unit.unit_spec_sha256)
        .bind(commit_sha)
        .bind(tree_sha)
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        let mut tx = db.pool.begin().await.unwrap();
        super::super::lead::advance_lead_task(&mut tx, attempt_id, commit_sha)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    #[test]
    fn unit_scope_is_the_exact_facts_actionspec_and_authorization_intersection() {
        let facts = vec!["native/src".to_string()];
        let action = vec!["native/src/a.rs".to_string()];
        let authorization = vec!["native/src".to_string()];
        validate_unit_scope(
            "unit-a",
            &["native/src/a.rs".to_string()],
            &facts,
            &[],
            &action,
            &authorization,
        )
        .unwrap();
        let outside_action = validate_unit_scope(
            "unit-b",
            &["native/src/b.rs".to_string()],
            &facts,
            &[],
            &action,
            &authorization,
        )
        .unwrap_err();
        assert!(matches!(
            outside_action,
            Error::Forbidden(ref detail) if detail.contains("ActionSpec")
        ));
        let outside_authorization = validate_unit_scope(
            "unit-a",
            &["native/src/a.rs".to_string()],
            &facts,
            &[],
            &facts,
            &["native/src/other.rs".to_string()],
        )
        .unwrap_err();
        assert!(matches!(
            outside_authorization,
            Error::Forbidden(ref detail) if detail.contains("authorization")
        ));
        let forbidden = validate_unit_scope(
            "unit-a",
            &["native/src/a.rs".to_string()],
            &facts,
            &["native/src".to_string()],
            &action,
            &authorization,
        )
        .unwrap_err();
        assert!(matches!(
            forbidden,
            Error::Forbidden(ref detail) if detail.contains("forbidden")
        ));
    }

    async fn bind_fixture_environment(db: &Database, campaign_id: &str) {
        let mut tx = db.pool.begin().await.unwrap();
        super::super::environment::bind_test_campaign_environment_in_tx(
            &mut tx,
            campaign_id,
            "action-1",
            &"a".repeat(64),
            "environment-spec",
            &"b".repeat(64),
            "localhost/software-factory-dev:local",
            "sha256:fixture",
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    async fn seed_v3_subscription_policy(
        db: &Database,
        campaign_id: &str,
        authorization_id: &str,
    ) -> crate::execution_policy::ExecutionPolicyV3 {
        let now = Utc::now().timestamp_millis();
        seed_v3_subscription_policy_with(
            db,
            campaign_id,
            authorization_id,
            now.saturating_add(3_600_000),
            crate::execution_policy::QuotaObservation::Unknown {
                observed_at_ms: now,
                reason: "test quota".into(),
            },
            "ENABLED",
        )
        .await
    }

    async fn seed_v3_subscription_policy_with(
        db: &Database,
        campaign_id: &str,
        authorization_id: &str,
        assumption_valid_until_ms: i64,
        quota: crate::execution_policy::QuotaObservation,
        state: &str,
    ) -> crate::execution_policy::ExecutionPolicyV3 {
        use crate::execution_policy::{
            ExecutionPolicyV3, FundingPolicy, OperationLimits, OwnerBillingAssumption,
            OwnerControlledExtraUsage, ProgressPolicy, ProviderEntitlement,
            SubscriptionAdmissionBasis, SubscriptionBinding, SubscriptionRoute,
        };
        let settings = db
            .save_provider_settings(
                &crate::db::ProviderSettingsWrite {
                    provider: "opencode-go".into(),
                    kind: "openai-chat-completions".into(),
                    model: "model".into(),
                    base_url: "https://opencode.ai/inference/go/openai/v1".into(),
                    auth_mode: "api_key".into(),
                    credential_secret: "ciphertext".into(),
                    credential_fingerprint: "fingerprint".into(),
                    enabled: true,
                    is_default: false,
                    max_turns: 4,
                    max_input_tokens: 128_000,
                    max_output_tokens: 32_768,
                    max_cost_micros: 500_000,
                    input_micros_per_million: 1_000,
                    output_micros_per_million: 2_000,
                },
                "owner",
            )
            .await
            .unwrap();
        let now = Utc::now().timestamp_millis();
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("opencode-go"),
            entitlement: ProviderEntitlement::Unknown {
                reason: "test route".into(),
            },
            provider_account_id: String::new(),
            plan_id: "OWNER_CONFIRMED".into(),
            model_id: "model".into(),
            settings_revision: settings.revision.to_string(),
            entitlement_verified: false,
            no_charge_route_verified: false,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota,
            admission_basis: SubscriptionAdmissionBasis::OwnerConfirmedConfiguration {
                assumption: OwnerBillingAssumption {
                    assumption_id: "assumption-test".into(),
                    confirmed_by: "owner".into(),
                    confirmed_at_ms: now.saturating_sub(10),
                    valid_until_ms: assumption_valid_until_ms,
                    extra_usage: OwnerControlledExtraUsage::Disabled,
                    statement: "Owner confirms Extra Usage is disabled for this route".into(),
                },
            },
        };
        let binding_json = serde_json::to_string(&binding).unwrap();
        let binding_sha256 = super::super::sha256_hex(binding_json.as_bytes());
        let policy = ExecutionPolicyV3 {
            policy_id: format!("subscription:{authorization_id}"),
            authorization_id: authorization_id.into(),
            authorization_revision: 1,
            funding: FundingPolicy::Subscription {
                grant_id: "owner-admission:test".into(),
                binding_sha256,
                binding: Box::new(binding),
            },
            scope_sha256: "a".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: crate::execution_policy::ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(600).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(32_768).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        };
        let policy_json = serde_json::to_string(&policy).unwrap();
        let digest = super::super::sha256_hex(policy_json.as_bytes());
        let now_text = Utc::now().to_rfc3339();
        let _write = db.write_lock.lock().await;
        sqlx::query::query("UPDATE campaigns SET status='BLOCKED_AUTHORIZATION' WHERE id=?1")
            .bind(campaign_id)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO subscription_funding_policies
             (campaign_id,authorization_id,policy_json,policy_sha256,state,reason,
              observed_at_ms,resets_at_ms,created_at_ms,updated_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,?7,?7)",
        )
        .bind(campaign_id)
        .bind(authorization_id)
        .bind(&policy_json)
        .bind(&digest)
        .bind(state)
        .bind((state != "DISABLED").then_some("test-admission"))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query("UPDATE campaigns SET status='AUTHORIZED' WHERE id=?1")
            .bind(campaign_id)
            .execute(&db.pool)
            .await
            .unwrap();
        let _ = now_text;
        policy
    }

    async fn setup_v3(db: &Database) {
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        setup_v3_campaign(db, "campaign-v3", "fixture-authorization", "unit-v3").await;
    }

    async fn freeze_v3_campaign(
        db: &Database,
        campaign_id: &str,
        authorization_id: &str,
        unit_id: &str,
    ) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES (?1,'action-1','BLOCKED_AUTHORIZATION',?2)",
        )
        .bind(campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES (?1,'SUBSCRIPTION',?2,?3)",
        )
        .bind(campaign_id)
        .bind(Utc::now().timestamp_millis())
        .bind("a".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();
        seed_v3_subscription_policy(db, campaign_id, authorization_id).await;
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id,
            operation_id: campaign_id,
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let graph = ValidatedWorkGraph {
            units: vec![PlannedWorkUnit {
                id: unit_id.into(),
                title: "v3".into(),
                objective: "v3 root".into(),
                depends_on: Vec::new(),
                paths: vec![format!("native/src/{unit_id}.rs")],
                acceptance: vec!["v3".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec![unit_id.into()],
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph(campaign_id, 1, &graph, "owner")
            .await
            .unwrap();
        db.freeze_agent_campaign_spec(
            campaign_id,
            1,
            1,
            &FrozenSpec {
                revision: 1,
                summary: "v3 spec".into(),
                requirements: Vec::new(),
                assumptions: Vec::new(),
                risks: Vec::new(),
                spec_sha256: "b".repeat(64),
            },
            "owner",
        )
        .await
        .unwrap();
    }

    async fn setup_v3_campaign(
        db: &Database,
        campaign_id: &str,
        authorization_id: &str,
        unit_id: &str,
    ) {
        freeze_v3_campaign(db, campaign_id, authorization_id, unit_id).await;
        db.materialize_agent_work_graph(campaign_id, "owner")
            .await
            .unwrap();
    }

    #[test]
    fn root_boundary_accepts_planner_unit_paths_and_rejects_parent_escape() {
        let root = vec![".".to_string()];
        assert!(
            validate_unit_scope(
                "web",
                &["web/index.html".into(), "web/app.js".into()],
                &root,
                &[],
                &root,
                &root,
            )
            .is_ok()
        );
        assert!(
            validate_unit_scope("escape", &["../secret".into()], &root, &[], &root, &root,)
                .is_err()
        );
    }

    #[tokio::test]
    async fn campaign_tasks_project_materialized_agent_work_units() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-tasks-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        let tasks = db.campaign_work_unit_tasks("campaign-1").await.unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].unit_id, "unit-a");
        assert_eq!(tasks[0].status, "RUNNING");
        assert_eq!(tasks[1].unit_id, "unit-b");
        assert_eq!(tasks[1].status, "PENDING");
        assert_eq!(tasks[1].depends_on, vec!["unit-a".to_string()]);
        assert!(tasks[0].attempt_id.is_some());
        assert_eq!(tasks[0].base_commit, "base");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn progress_checkpoints_accept_bridge_unit_ids() {
        use crate::execution_policy::ProgressCheckpoint;
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-progress-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        for unit in ["unit-a", "unit-b"] {
            let checkpoint = ProgressCheckpoint {
                checkpoint_id: format!("checkpoint-{unit}"),
                work_item_id: unit.into(),
                operation_id: format!("operation-{unit}"),
                evidence_ids: Vec::new(),
                outcome_sha256: "a".repeat(64),
            };
            db.record_progress_checkpoint("campaign-1", &checkpoint, &[], None)
                .await
                .unwrap();
        }
        let checkpoints: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT work_item_id FROM progress_checkpoints
             WHERE campaign_id='campaign-1' ORDER BY work_item_id",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            checkpoints
                .into_iter()
                .map(|(unit,)| unit)
                .collect::<Vec<_>>(),
            vec!["unit-a", "unit-b"]
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn progress_checkpoint_accepts_a_v3_subscription_policy() {
        use crate::execution_policy::ProgressCheckpoint;
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-progress-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        let checkpoint = ProgressCheckpoint {
            checkpoint_id: "checkpoint-v3".into(),
            work_item_id: "unit-v3".into(),
            operation_id: "operation-v3".into(),
            evidence_ids: Vec::new(),
            outcome_sha256: "a".repeat(64),
        };
        db.record_progress_checkpoint("campaign-v3", &checkpoint, &[], None)
            .await
            .unwrap();
        let stored: (String,) = sqlx::query_as::query_as(
            "SELECT policy_sha256 FROM campaign_progress_state WHERE campaign_id='campaign-v3'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let policy_json: (String,) = sqlx::query_as::query_as(
            "SELECT policy_json FROM subscription_funding_policies WHERE campaign_id='campaign-v3'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(stored.0, super::super::sha256_hex(policy_json.0.as_bytes()));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn progress_checkpoint_rejects_a_disabled_v3_subscription_policy() {
        use crate::execution_policy::ProgressCheckpoint;
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-progress-disabled-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        new_subscription_campaign(&db, "campaign-v3-disabled").await;
        let now = Utc::now().timestamp_millis();
        seed_v3_subscription_policy_with(
            &db,
            "campaign-v3-disabled",
            "fixture-authorization",
            now.saturating_add(3_600_000),
            crate::execution_policy::QuotaObservation::Unknown {
                observed_at_ms: now,
                reason: "test".into(),
            },
            "DISABLED",
        )
        .await;
        let checkpoint = ProgressCheckpoint {
            checkpoint_id: "checkpoint-v3".into(),
            work_item_id: "campaign-v3-disabled".into(),
            operation_id: "operation-v3".into(),
            evidence_ids: Vec::new(),
            outcome_sha256: "a".repeat(64),
        };
        let error = db
            .record_progress_checkpoint("campaign-v3-disabled", &checkpoint, &[], None)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_SUBSCRIPTION_ADMISSION_INACTIVE")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn full_claim_assignment_projects_v2_authorization_environment_and_bridge_unit() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-assignment-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        db.set_agent_campaign_inference_mode_fixture("V1")
            .await
            .unwrap();
        bind_fixture_environment(&db, "campaign-1").await;
        let assignment = db
            .claim_assignment("worker-assignment", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the bridge attempt has a full assignment");
        assert_eq!(assignment.work_item_id, "unit-a");
        assert_eq!(assignment.execution_mode, "FIXTURE");
        assert_eq!(
            assignment.action_spec.allowed_paths,
            vec!["native/src/a.rs".to_string()]
        );
        assert_eq!(assignment.action_spec.objective, "root unit");
        assert_eq!(
            assignment.action_spec.objective_sha256,
            super::super::sha256_hex(b"root unit")
        );
        assert!(matches!(
            assignment.execution_policy,
            Some(crate::execution_policy::FrozenExecutionPolicy::V2(_))
        ));
        assert!(assignment.environment.is_some());
        assert!(assignment.allowed_tools.is_empty());
        assert!(assignment.gateway_tools.is_empty());
        assert!(assignment.skills.is_empty());
        let _ = std::fs::remove_file(path);
    }

    async fn new_subscription_campaign(db: &Database, campaign_id: &str) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES (?1,'action-1','BLOCKED_AUTHORIZATION',?2)",
        )
        .bind(campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES (?1,'SUBSCRIPTION',?2,?3)",
        )
        .bind(campaign_id)
        .bind(Utc::now().timestamp_millis())
        .bind("a".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn v3_digest_mismatch_is_rejected() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-digest-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        new_subscription_campaign(&db, "campaign-digest").await;
        sqlx::query::query(
            "INSERT INTO subscription_funding_policies
             (campaign_id,authorization_id,policy_json,policy_sha256,state,reason,
              observed_at_ms,resets_at_ms,created_at_ms,updated_at_ms)
             VALUES ('campaign-digest','fixture-authorization','{}',?1,'ENABLED',
                     'test-admission',?2,NULL,?2,?2)",
        )
        .bind("a".repeat(64))
        .bind(Utc::now().timestamp_millis())
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .enabled_subscription_policy_for_campaign("campaign-digest")
            .await
            .unwrap_err();
        assert!(matches!(error, Error::SubscriptionFunding(_)));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_expired_owner_assumption_is_rejected() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-expired-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        new_subscription_campaign(&db, "campaign-expired").await;
        let now = Utc::now().timestamp_millis();
        seed_v3_subscription_policy_with(
            &db,
            "campaign-expired",
            "fixture-authorization",
            now.saturating_sub(1),
            crate::execution_policy::QuotaObservation::Unknown {
                observed_at_ms: now,
                reason: "test".into(),
            },
            "ENABLED",
        )
        .await;
        let error = db
            .enabled_subscription_policy_for_campaign("campaign-expired")
            .await
            .unwrap_err();
        assert!(matches!(error, Error::SubscriptionFunding(_)));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_exhausted_quota_is_rejected() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-quota-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        new_subscription_campaign(&db, "campaign-quota").await;
        let now = Utc::now().timestamp_millis();
        seed_v3_subscription_policy_with(
            &db,
            "campaign-quota",
            "fixture-authorization",
            now.saturating_add(3_600_000),
            crate::execution_policy::QuotaObservation::Exhausted {
                observed_at_ms: now,
                resets_at_ms: None,
            },
            "ENABLED",
        )
        .await;
        let error = db
            .enabled_subscription_policy_for_campaign("campaign-quota")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::SubscriptionFunding(
                crate::execution_policy::SubscriptionFundingRefusal::QuotaPaused { .. }
            )
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_authorization_mismatch_with_a_campaign_authorization_is_rejected() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-auth-mismatch-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        // Simulate the only shape that can make a CA coexist with a V3 policy
        // (the normal trigger forbids it) to exercise the identity check.
        sqlx::query::query("DROP TRIGGER subscription_funding_policy_requires_unapproved_campaign")
            .execute(&db.pool)
            .await
            .unwrap();
        seed_v3_subscription_policy(&db, "campaign-1", "other-authorization").await;
        let error = db
            .enabled_subscription_policy_for_campaign("campaign-1")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::SubscriptionFunding(
                crate::execution_policy::SubscriptionFundingRefusal::InvalidEvidence
            )
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_accepts_an_enabled_v3_subscription_policy() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        bind_fixture_environment(&db, "campaign-v3").await;
        let policy = db
            .subscription_funding_policy("campaign-v3")
            .await
            .unwrap()
            .policy;
        let assignment = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("V3 subscription assignment");
        assert_eq!(assignment.work_item_id, "unit-v3");
        let Some(crate::execution_policy::FrozenExecutionPolicy::V3(assigned)) =
            assignment.execution_policy
        else {
            panic!("expected a V3 assignment policy");
        };
        assert_eq!(assigned.policy_id, policy.policy_id);
        assert_eq!(assigned.authorization_id, "fixture-authorization");
        assert_eq!(assignment.lease.attempt_id, assignment.lease.attempt_id);
        assert!(assignment.environment.is_some());
        assert!(assignment.allowed_tools.contains(&"write_file".into()));
        assert!(assignment.allowed_tools.contains(&"run_command".into()));
        assert!(assignment.gateway_tools.is_empty());
        assert!(assignment.skills.is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_subscription_funding_guard_uses_the_enabled_campaign_policy() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-funding-guard-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        db.require_enabled_campaign_subscription_funding("campaign-v3")
            .await
            .expect("an enabled Campaign policy validates after start");
        sqlx::query::query(
            "UPDATE subscription_funding_policies
             SET state='PAUSED_QUOTA',reason='quota exhausted',resets_at_ms=NULL
             WHERE campaign_id='campaign-v3'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .require_enabled_campaign_subscription_funding("campaign-v3")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::SubscriptionFunding(
                crate::execution_policy::SubscriptionFundingRefusal::QuotaPaused { .. }
            )
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn agent_model_call_dispatch_uses_the_campaign_subscription_policy() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-agent-dispatch-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        let now = Utc::now().to_rfc3339();
        let expires_at_ms = Utc::now().timestamp_millis() + 60_000;
        sqlx::query::query(
            "INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,state,expires_at_ms,created_at,updated_at)
             VALUES ('reservation-agent-v3','AGENT','triage','project','campaign-v3','handoff-1',
                     'opencode-go','model','agent:triage',?1,100,100,200,1000,
                     'RESERVED',?2,?3,?3)",
        )
        .bind("c".repeat(64))
        .bind(expires_at_ms)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let dispatch = db
            .acquire_model_call_dispatch("reservation-agent-v3", "provider-request")
            .await
            .expect("an Agent dispatch validates the Campaign policy, not a post-start request admission");
        assert!(dispatch.acquired);
        let dispatched: (Option<i64>,) = sqlx::query_as::query_as(
            "SELECT dispatched_at_ms FROM model_call_reservations
             WHERE reservation_id='reservation-agent-v3'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert!(dispatched.0.is_some());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn subscription_provider_intent_accepts_v3_subscription_mode() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-subscription-intent-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        let assignment = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("V3 subscription assignment");
        assert_eq!(assignment.provider_mode, "SUBSCRIPTION");
        let intent = crate::db::NewProviderIntent {
            attempt_id: assignment.lease.attempt_id.clone(),
            worker_id: "worker-v3".into(),
            generation: assignment.lease.generation,
            provider: assignment.provider.clone(),
            model: assignment.model.clone(),
            provider_mode: "SUBSCRIPTION".into(),
            provider_directory: "/tmp/factory-provider-session".into(),
        };
        let record = db
            .record_provider_intent(&intent)
            .await
            .expect("the enabled Campaign subscription policy validates SUBSCRIPTION mode");
        assert_eq!(record.provider_mode, "SUBSCRIPTION");
        assert_eq!(record.state, "INTENT");
        let replay = db.record_provider_intent(&intent).await.unwrap();
        assert_eq!(replay.session_record_id, record.session_record_id);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_rejects_subscription_without_an_active_policy() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-missing-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        let error = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_SUBSCRIPTION_ADMISSION_REQUIRED")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_rejects_a_disabled_v3_policy() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-disabled-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        sqlx::query::query(
            "UPDATE subscription_funding_policies
             SET state='PAUSED_QUOTA',reason='quota exhausted',resets_at_ms=NULL
             WHERE campaign_id='campaign-v3'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_SUBSCRIPTION_ADMISSION_INACTIVE")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_projects_only_the_declared_v3_gateway_tool() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-gateway-claim-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_v3_campaign(
            &db,
            "campaign-v3-gateway",
            "fixture-authorization",
            "unit-v3-gateway",
        )
        .await;
        let declared = crate::tool_gateway::GatewayToolSummary {
            id: "context7.query-docs".into(),
            server: "context7".into(),
            read_only: true,
            hint: "{\"query\": string}".into(),
        };
        db.record_agent_v3_tool_pack(AgentV3ToolPackWrite {
            campaign_id: "campaign-v3-gateway",
            role: "implementer",
            allowed_tools: &[
                "write_file".into(),
                "run_command".into(),
                "gateway_call".into(),
            ],
            gateway_tools: std::slice::from_ref(&declared),
            skills: &[],
            source: "OWNER_CONFIGURED",
            actor: "owner",
        })
        .await
        .unwrap();
        db.materialize_agent_work_graph("campaign-v3-gateway", "owner")
            .await
            .unwrap();
        bind_fixture_environment(&db, "campaign-v3-gateway").await;
        let assignment = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("V3 subscription assignment");
        assert_eq!(assignment.gateway_tools, vec![declared]);
        assert!(assignment.allowed_tools.contains(&"gateway_call".into()));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_rejects_inconsistent_v3_authorization() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-v3-mismatch-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        setup_v3_campaign(
            &db,
            "campaign-v3-bad",
            "fixture-authorization",
            "unit-v3-bad",
        )
        .await;
        // The V3 policy is valid but its authorization identity does not match
        // the frozen Campaign authorization identity.
        // Advance the provider settings revision so the frozen binding no
        // longer matches; the policy digest itself is still valid.
        db.save_provider_settings(
            &crate::db::ProviderSettingsWrite {
                provider: "opencode-go".into(),
                kind: "openai-chat-completions".into(),
                model: "model".into(),
                base_url: "https://opencode.ai/inference/go/openai/v1".into(),
                auth_mode: "api_key".into(),
                credential_secret: "ciphertext-2".into(),
                credential_fingerprint: "fingerprint-2".into(),
                enabled: true,
                is_default: false,
                max_turns: 4,
                max_input_tokens: 128_000,
                max_output_tokens: 32_768,
                max_cost_micros: 500_000,
                input_micros_per_million: 1_000,
                output_micros_per_million: 2_000,
            },
            "owner",
        )
        .await
        .unwrap();
        let error = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_SUBSCRIPTION_INVALID")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_accepts_a_read_only_v3_pack_without_write_file() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-read-only-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_v3_campaign(
            &db,
            "campaign-v3-read",
            "fixture-authorization",
            "unit-v3-read",
        )
        .await;
        db.record_agent_v3_tool_pack(AgentV3ToolPackWrite {
            campaign_id: "campaign-v3-read",
            role: "implementer",
            allowed_tools: &["read_file".into(), "list_dir".into(), "grep".into()],
            gateway_tools: &[],
            skills: &[],
            source: "OWNER_CONFIGURED",
            actor: "owner",
        })
        .await
        .unwrap();
        db.materialize_agent_work_graph("campaign-v3-read", "owner")
            .await
            .unwrap();
        bind_fixture_environment(&db, "campaign-v3-read").await;
        let assignment = db
            .claim_assignment("worker-v3-read", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("read-only V3 assignment");
        assert_eq!(
            assignment.allowed_tools,
            vec!["read_file", "list_dir", "grep"]
        );
        assert!(
            !assignment
                .allowed_tools
                .iter()
                .any(|tool| tool == "write_file")
        );
        assert_eq!(assignment.tool_definitions.len(), 3);
        assert!(assignment.tool_definitions.iter().all(|definition| {
            definition.is_read_only()
                && matches!(
                    definition.kind,
                    crate::tool_registry::ToolKind::ReadFile
                        | crate::tool_registry::ToolKind::ListDir
                        | crate::tool_registry::ToolKind::Grep
                )
        }));
        assert_eq!(assignment.tool_grants.len(), 3);
        for grant in &assignment.tool_grants {
            assert!(
                !grant.scope.paths.is_empty(),
                "read grants must bind the frozen ActionSpec boundary"
            );
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_tool_pack_rejects_an_unauthorized_tool() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-tool-unauthorized-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        let error = db
            .record_agent_v3_tool_pack(AgentV3ToolPackWrite {
                campaign_id: "campaign-1",
                role: "implementer",
                allowed_tools: &["delete_all".into()],
                gateway_tools: &[],
                skills: &[],
                source: "OWNER_CONFIGURED",
                actor: "owner",
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_V3_TOOL_PACK_INVALID")
        ));
        assert!(matches!(
            db.agent_v3_tool_pack("campaign-1", "implementer").await,
            Err(Error::Forbidden(ref detail)) if detail.contains("AGENT_V3_TOOL_PACK_REQUIRED")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_tool_pack_projects_a_centralized_gateway_tool() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-tool-gateway-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        let gateway = crate::tool_gateway::GatewayToolSummary {
            id: "context7.query-docs".into(),
            server: "context7".into(),
            read_only: true,
            hint: "{\"query\": string}".into(),
        };
        let skill_content =
            "Advisory review guidance only; no tool or authority grant.".to_string();
        let skill_content_sha256 = super::super::sha256_hex(skill_content.as_bytes());
        let skill = crate::db::AssignmentSkill {
            revision_id: "rev-skill-1".into(),
            skill_id: "review".into(),
            name: "review".into(),
            content: skill_content,
            content_sha256: skill_content_sha256.clone(),
        };
        let pack = db
            .record_agent_v3_tool_pack(AgentV3ToolPackWrite {
                campaign_id: "campaign-1",
                role: "implementer",
                allowed_tools: &[
                    "write_file".into(),
                    "run_command".into(),
                    "gateway_call".into(),
                ],
                gateway_tools: std::slice::from_ref(&gateway),
                skills: std::slice::from_ref(&skill),
                source: "OWNER_CONFIGURED",
                actor: "owner",
            })
            .await
            .unwrap();
        assert_eq!(pack.gateway_tools, vec![gateway]);
        assert_eq!(pack.skills.len(), 1);
        assert_eq!(pack.skills[0].revision_id, "rev-skill-1");
        assert_eq!(pack.skills[0].skill_id, "review");
        assert_eq!(pack.skills[0].content_sha256, skill_content_sha256);
        assert!(pack.allowed_tools.contains(&"gateway_call".into()));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn owner_v3_tool_pack_configured_before_materialize_is_preserved() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-owner-pack-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_v3_campaign(
            &db,
            "campaign-v3-owner",
            "fixture-authorization",
            "unit-v3-owner",
        )
        .await;
        let gateway = crate::tool_gateway::GatewayToolSummary {
            id: "context7.query-docs".into(),
            server: "context7".into(),
            read_only: true,
            hint: "{\"query\": string}".into(),
        };
        db.record_agent_v3_tool_pack(AgentV3ToolPackWrite {
            campaign_id: "campaign-v3-owner",
            role: "implementer",
            allowed_tools: &[
                "write_file".into(),
                "run_command".into(),
                "gateway_call".into(),
            ],
            gateway_tools: std::slice::from_ref(&gateway),
            skills: &[],
            source: "OWNER_CONFIGURED",
            actor: "owner",
        })
        .await
        .unwrap();
        db.materialize_agent_work_graph("campaign-v3-owner", "owner")
            .await
            .unwrap();
        let pack = db
            .agent_v3_tool_pack("campaign-v3-owner", "implementer")
            .await
            .unwrap();
        assert_eq!(pack.source, "OWNER_CONFIGURED");
        assert_eq!(pack.gateway_tools, vec![gateway]);
        assert!(pack.allowed_tools.contains(&"gateway_call".into()));
        assert!(matches!(
            db.record_agent_v3_tool_pack(AgentV3ToolPackWrite {
                campaign_id: "campaign-v3-owner",
                role: "implementer",
                allowed_tools: &["write_file".into()],
                gateway_tools: &[],
                skills: &[],
                source: "OWNER_CONFIGURED",
                actor: "owner",
            })
            .await,
            Err(Error::Conflict(detail)) if detail.contains("AGENT_V3_TOOL_PACK_LOCKED")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialize_replay_repairs_a_pre_0107_pack() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-pack-replay-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        sqlx::query::query("DROP TRIGGER agent_v3_tool_packs_immutable_delete")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("DELETE FROM agent_v3_tool_packs WHERE campaign_id='campaign-v3'")
            .execute(&db.pool)
            .await
            .unwrap();
        let replay = db
            .materialize_agent_work_graph("campaign-v3", "owner")
            .await
            .unwrap();
        assert!(replay.reused);
        let pack = db
            .agent_v3_tool_pack("campaign-v3", "implementer")
            .await
            .unwrap();
        assert!(pack.allowed_tools.contains(&"write_file".into()));
        assert!(pack.allowed_tools.contains(&"run_command".into()));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_rejects_a_v3_policy_digest_mismatch() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-digest-claim-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        bind_fixture_environment(&db, "campaign-v3").await;
        sqlx::query::query("DROP TRIGGER subscription_funding_policy_identity_immutable")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE subscription_funding_policies SET policy_sha256=?1
             WHERE campaign_id='campaign-v3'",
        )
        .bind("b".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Invalid(detail) if detail.contains("subscription policy digest mismatch")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn claim_assignment_rejects_a_tampered_v3_tool_pack() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-pack-tampered-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup_v3(&db).await;
        bind_fixture_environment(&db, "campaign-v3").await;
        sqlx::query::query("DROP TRIGGER agent_v3_tool_packs_immutable_update")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_v3_tool_packs SET allowed_tools_json='[\"delete_all\"]'
             WHERE campaign_id='campaign-v3' AND role='implementer'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .claim_assignment("worker-v3", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("AGENT_V3_TOOL_PACK_INVALID")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_tool_pack_allows_read_only_and_requires_gateway_call_for_gateway_tools() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-v3-pack-write-required-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        let gateway = crate::tool_gateway::GatewayToolSummary {
            id: "context7.query-docs".into(),
            server: "context7".into(),
            read_only: true,
            hint: "{\"query\": string}".into(),
        };
        let read_only = db
            .record_agent_v3_tool_pack(AgentV3ToolPackWrite {
                campaign_id: "campaign-1",
                role: "implementer",
                allowed_tools: &["read_file".into(), "list_dir".into(), "grep".into()],
                gateway_tools: &[],
                skills: &[],
                source: "OWNER_CONFIGURED",
                actor: "owner",
            })
            .await
            .unwrap();
        assert!(
            !read_only
                .allowed_tools
                .iter()
                .any(|tool| tool == "write_file")
        );
        let error = db
            .record_agent_v3_tool_pack(AgentV3ToolPackWrite {
                campaign_id: "campaign-1",
                role: "implementer",
                allowed_tools: &["write_file".into()],
                gateway_tools: std::slice::from_ref(&gateway),
                skills: &[],
                source: "OWNER_CONFIGURED",
                actor: "owner",
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail) if detail.contains("gateway tools require gateway_call")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn concurrent_materialization_reuses_one_bridge_without_primary_key_conflicts() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-concurrent-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_only(&db).await;
        let (left, right) = tokio::join!(
            db.materialize_agent_work_graph("campaign-1", "owner"),
            db.materialize_agent_work_graph("campaign-1", "owner")
        );
        let left = left.unwrap();
        let right = right.unwrap();
        assert_ne!(left.reused, right.reused);
        assert_eq!(left.units.len(), 2);
        assert_eq!(right.units.len(), 2);
        assert_eq!(db.agent_work_units("campaign-1").await.unwrap().len(), 2);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialization_creates_one_exact_worker_attempt_per_ready_unit() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let materialized = setup(&db).await;
        assert!(!materialized.reused);
        assert_eq!(materialized.graph_revision, 1);
        assert_eq!(materialized.spec_revision, Some(1));
        assert_eq!(materialized.units.len(), 2);
        let root = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap();
        assert_eq!(root.status, "RUNNING");
        assert!(root.attempt_id.is_some());
        assert_eq!(
            root.paths,
            vec!["native/src/a.rs".to_string()],
            "the bridge must carry the exact frozen unit paths"
        );
        let dependent = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-b")
            .unwrap();
        assert_eq!(dependent.status, "PENDING");
        assert!(dependent.attempt_id.is_none());

        let now_ms = Utc::now().timestamp_millis();
        let lease = db
            .claim_attempt("worker-bridge", now_ms, 30_000)
            .await
            .unwrap()
            .expect("the root bridge attempt is claimable");
        assert_eq!(lease.attempt_id, root.attempt_id.clone().unwrap());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn dependent_unit_waits_for_parent_gate_acceptance_and_inherits_accepted_base() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-dependent-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let materialized = setup(&db).await;
        let root = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap()
            .clone();
        let parent_commit = "c".repeat(40);
        let parent_tree = "d".repeat(40);
        record_parent_candidate(&db, &root, "candidate-a", &parent_commit, &parent_tree).await;

        let units = db.agent_work_units("campaign-1").await.unwrap();
        let root = units.iter().find(|unit| unit.unit_id == "unit-a").unwrap();
        assert_eq!(
            root.status, "RUNNING",
            "candidate recording is not Gate acceptance"
        );
        assert_eq!(root.candidate_id.as_deref(), Some("candidate-a"));
        let dependent = units.iter().find(|unit| unit.unit_id == "unit-b").unwrap();
        assert_eq!(dependent.status, "PENDING");
        assert!(dependent.attempt_id.is_none());
        assert!(dependent.run_id.is_none());
        let runs_before_gate: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM runs WHERE campaign_id='campaign-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(runs_before_gate, 1);

        assert!(
            record_verifier_gate(
                &db,
                "candidate-a",
                &root.unit_spec_sha256,
                &parent_commit,
                &parent_tree,
                ReceiptResult::Pass,
            )
            .await
            .is_none(),
            "the verifier alone cannot decide the Gate"
        );
        let units = db.agent_work_units("campaign-1").await.unwrap();
        assert_eq!(
            units
                .iter()
                .find(|unit| unit.unit_id == "unit-a")
                .unwrap()
                .status,
            "RUNNING",
            "a verifier PASS is not the deterministic Gate decision"
        );
        assert_eq!(
            units
                .iter()
                .find(|unit| unit.unit_id == "unit-b")
                .unwrap()
                .status,
            "PENDING"
        );

        let gate = record_reviewer_gate(
            &db,
            "candidate-a",
            &root.unit_spec_sha256,
            &parent_commit,
            &parent_tree,
            ReceiptResult::Pass,
        )
        .await
        .expect("reviewer PASS decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted);

        let units = db.agent_work_units("campaign-1").await.unwrap();
        let root = units.iter().find(|unit| unit.unit_id == "unit-a").unwrap();
        assert_eq!(root.status, "SUCCEEDED");
        assert_eq!(root.candidate_id.as_deref(), Some("candidate-a"));
        let dependent = units.iter().find(|unit| unit.unit_id == "unit-b").unwrap();
        assert_eq!(dependent.status, "RUNNING");
        let dependent_attempt = dependent
            .attempt_id
            .as_deref()
            .expect("Gate acceptance schedules the dependent");
        let (base_commit, spec_json, spec_sha256): (String, String, String) =
            sqlx::query_as::query_as(
                "SELECT base_commit,spec_json,spec_sha256 FROM attempt_specs WHERE attempt_id=?1",
            )
            .bind(dependent_attempt)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(base_commit, parent_commit);
        let derived_spec: crate::db::ActionSpec = serde_json::from_str(&spec_json).unwrap();
        assert_eq!(derived_spec.base_commit, parent_commit);
        assert_eq!(
            derived_spec.allowed_paths,
            vec!["native/src/b.rs".to_string()]
        );
        assert_eq!(spec_sha256, super::super::sha256_hex(spec_json.as_bytes()));
        let tasks = db.campaign_work_unit_tasks("campaign-1").await.unwrap();
        let dependent_task = tasks.iter().find(|task| task.unit_id == "unit-b").unwrap();
        assert_eq!(dependent_task.base_commit, parent_commit);
        assert_eq!(
            db.campaign_workgraph_complete("campaign-1").await.unwrap(),
            Some(false)
        );
        assert_eq!(
            db.campaign_status_and_gate("campaign-1").await.unwrap().1,
            None,
            "an accepted parent unit must not project ACCEPTED/COMPLETED while the dependent unit is RUNNING"
        );
        let dependent_candidate_commit = "1".repeat(40);
        let dependent_candidate_tree = "2".repeat(40);
        let dependent_spec_sha256 = dependent.unit_spec_sha256.clone();
        record_parent_candidate(
            &db,
            dependent,
            "candidate-b",
            &dependent_candidate_commit,
            &dependent_candidate_tree,
        )
        .await;
        assert!(
            record_verifier_gate(
                &db,
                "candidate-b",
                &dependent_spec_sha256,
                &dependent_candidate_commit,
                &dependent_candidate_tree,
                ReceiptResult::Pass,
            )
            .await
            .is_none(),
            "dependent verifier alone cannot decide the Gate"
        );
        let dependent_gate = record_reviewer_gate(
            &db,
            "candidate-b",
            &dependent_spec_sha256,
            &dependent_candidate_commit,
            &dependent_candidate_tree,
            ReceiptResult::Pass,
        )
        .await
        .expect("dependent reviewer PASS decides its Gate");
        assert_eq!(dependent_gate.outcome, GateOutcome::Accepted);
        assert_eq!(
            db.campaign_workgraph_complete("campaign-1").await.unwrap(),
            Some(true)
        );
        assert_eq!(
            db.campaign_status_and_gate("campaign-1")
                .await
                .unwrap()
                .1
                .as_deref(),
            Some("ACCEPTED")
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn resolved_progress_hold_on_blocked_legacy_unit_keeps_accepted_projection() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-resolved-hold-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let materialized = setup(&db).await;
        let root = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap()
            .clone();
        let commit = "3".repeat(40);
        let tree = "4".repeat(40);
        record_parent_candidate(&db, &root, "candidate-held-parent", &commit, &tree).await;
        assert!(
            record_verifier_gate(
                &db,
                "candidate-held-parent",
                &root.unit_spec_sha256,
                &commit,
                &tree,
                ReceiptResult::Pass,
            )
            .await
            .is_none()
        );
        let gate = record_reviewer_gate(
            &db,
            "candidate-held-parent",
            &root.unit_spec_sha256,
            &commit,
            &tree,
            ReceiptResult::Pass,
        )
        .await
        .expect("accepted parent gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted);
        let dependent = db
            .agent_work_units("campaign-1")
            .await
            .unwrap()
            .into_iter()
            .find(|unit| unit.unit_id == "unit-b")
            .unwrap();
        sqlx::query::query("UPDATE runs SET status='BLOCKED' WHERE id=?1")
            .bind(dependent.run_id.as_deref())
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO progress_holds(hold_id,campaign_id,work_item_id,state,reason,created_at,resolved_at,resolution,resolved_by)
             VALUES ('hold-resolved','campaign-1','unit-b','DIAGNOSE','stalled','2026-12-25T00:00:00Z','2026-12-28T00:00:00Z','CANCELLED','owner')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            db.campaign_workgraph_complete("campaign-1").await.unwrap(),
            Some(true)
        );
        assert_eq!(
            db.campaign_status_and_gate("campaign-1")
                .await
                .unwrap()
                .1
                .as_deref(),
            Some("ACCEPTED"),
            "a resolved blocked legacy unit must not keep the request executing forever"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn rejected_parent_gate_does_not_succeed_unit_or_schedule_dependents() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-rejected-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let materialized = setup(&db).await;
        let root = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap()
            .clone();
        let parent_commit = "e".repeat(40);
        let parent_tree = "f".repeat(40);
        record_parent_candidate(
            &db,
            &root,
            "candidate-rejected",
            &parent_commit,
            &parent_tree,
        )
        .await;
        assert!(
            record_verifier_gate(
                &db,
                "candidate-rejected",
                &root.unit_spec_sha256,
                &parent_commit,
                &parent_tree,
                ReceiptResult::Pass,
            )
            .await
            .is_none()
        );
        let gate = record_reviewer_gate(
            &db,
            "candidate-rejected",
            &root.unit_spec_sha256,
            &parent_commit,
            &parent_tree,
            ReceiptResult::ChangesRequested,
        )
        .await
        .expect("a changes-requested reviewer decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::RepairRequired);

        let units = db.agent_work_units("campaign-1").await.unwrap();
        let root = units.iter().find(|unit| unit.unit_id == "unit-a").unwrap();
        assert_eq!(root.status, "RUNNING");
        assert_eq!(root.candidate_id.as_deref(), Some("candidate-rejected"));
        let dependent = units.iter().find(|unit| unit.unit_id == "unit-b").unwrap();
        assert_eq!(dependent.status, "PENDING");
        assert!(dependent.attempt_id.is_none());
        assert!(dependent.run_id.is_none());
        let runs: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM runs WHERE campaign_id='campaign-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(runs, 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_parent_verifier_gate_does_not_succeed_unit_or_schedule_dependents() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-verifier-fail-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let materialized = setup(&db).await;
        let root = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap()
            .clone();
        let parent_commit = "1".repeat(40);
        let parent_tree = "2".repeat(40);
        record_parent_candidate(
            &db,
            &root,
            "candidate-verifier-fail",
            &parent_commit,
            &parent_tree,
        )
        .await;
        let gate = record_verifier_gate(
            &db,
            "candidate-verifier-fail",
            &root.unit_spec_sha256,
            &parent_commit,
            &parent_tree,
            ReceiptResult::Fail,
        )
        .await
        .expect("a failing verifier decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::RepairRequired);
        let units = db.agent_work_units("campaign-1").await.unwrap();
        assert_eq!(
            units
                .iter()
                .find(|unit| unit.unit_id == "unit-a")
                .unwrap()
                .status,
            "RUNNING"
        );
        let dependent = units.iter().find(|unit| unit.unit_id == "unit-b").unwrap();
        assert_eq!(dependent.status, "PENDING");
        assert!(dependent.attempt_id.is_none());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn verification_only_unit_is_rejected_before_materialization() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-verify-only-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_with_units(
            &db,
            vec![
                PlannedWorkUnit {
                    id: "fix-discount-calculation".into(),
                    title: "Fix discount calculation".into(),
                    objective: "Implement the discount calculation fix.".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["the discount is correct".into()],
                },
                PlannedWorkUnit {
                    id: "verify-pricing-rs".into(),
                    title: "Verify pricing tests".into(),
                    objective: "Run cargo test to verify the pricing discount fix.".into(),
                    depends_on: vec!["fix-discount-calculation".into()],
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["cargo test passes".into()],
                },
            ],
        )
        .await;
        let error = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Validation(ref detail)
                if detail.contains("AGENT_WORKGRAPH_UNIT_INVALID")
                    && detail.contains("verification-only")
        ));
        assert!(db.agent_work_units("campaign-1").await.unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn multiple_dependency_unit_fails_closed_before_materialization() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-fanin-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_with_units(
            &db,
            vec![
                PlannedWorkUnit {
                    id: "unit-a".into(),
                    title: "a".into(),
                    objective: "implement a".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["a passes".into()],
                },
                PlannedWorkUnit {
                    id: "unit-b".into(),
                    title: "b".into(),
                    objective: "implement b".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["b passes".into()],
                },
                PlannedWorkUnit {
                    id: "unit-c".into(),
                    title: "c".into(),
                    objective: "implement c".into(),
                    depends_on: vec!["unit-a".into(), "unit-b".into()],
                    paths: vec!["native/src/c.rs".into()],
                    acceptance: vec!["c passes".into()],
                },
            ],
        )
        .await;
        let error = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Validation(ref detail)
                if detail.contains("AGENT_WORKGRAPH_UNIT_INVALID")
                    && detail.contains("multiple dependencies")
        ));
        assert!(db.agent_work_units("campaign-1").await.unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialization_cancels_unclaimed_legacy_work_and_replays_idempotently() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-legacy-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let now = Utc::now().to_rfc3339();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        sqlx::query::query("INSERT INTO runs VALUES ('legacy-run','campaign-1','QUEUED',?1)")
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('legacy-attempt','legacy-run','QUEUED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let legacy_spec = serde_json::json!({
            "schema_version": 1,
            "project_id": "project-1",
            "repository": "/repo",
            "base_commit": "base",
            "objective": "legacy objective",
            "objective_sha256": "a".repeat(64),
            "provider": "fake",
            "model": "model",
            "allowed_paths": ["legacy/src"],
        })
        .to_string();
        let legacy_sha = super::super::sha256_hex(legacy_spec.as_bytes());
        sqlx::query::query(
            "INSERT INTO attempt_specs(attempt_id,action_id,base_commit,spec_json,spec_sha256)
             VALUES ('legacy-attempt','action-1','base',?1,?2)",
        )
        .bind(&legacy_spec)
        .bind(&legacy_sha)
        .execute(&db.pool)
        .await
        .unwrap();

        let materialized = freeze_and_materialize(&db).await;
        let legacy_status: (String,) =
            sqlx::query_as::query_as("SELECT status FROM attempts WHERE id='legacy-attempt'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(legacy_status.0, "CANCELLED");
        let replay = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap();
        assert!(replay.reused);
        assert_eq!(replay.units, materialized.units);
        let lease = db
            .claim_attempt("worker-bridge", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("new bridge attempt is claimable");
        assert_ne!(lease.attempt_id, "legacy-attempt");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn prepare_materialize_claim_and_candidate_use_the_new_frozen_graph() {
        use crate::agent_roles::ReviewerSpecialization;
        use crate::agent_runtime::campaign::{CampaignPreparationConfig, prepare_campaign_roles};
        use crate::agent_runtime::provider::FakeAgentProvider;
        use crate::agentic::{
            AgenticTriageModel, Assurance, ChangeRoute, PlannerWorkGraphModel, RequestKind,
            SpecDraftModel, SpecRequirementDraft, StackProfile, TriageSignals,
        };
        use crate::execution_profile::ReviewMode;
        use crate::planning::{ReviewPlan, ReviewPlanSpecialization};
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-e2e-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let triage = serde_json::to_string(&AgenticTriageModel {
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
        .unwrap();
        let review_plan = ReviewPlan {
            required_specializations: [
                ReviewerSpecialization::Functional,
                ReviewerSpecialization::Architecture,
                ReviewerSpecialization::CodeQuality,
                ReviewerSpecialization::Security,
                ReviewerSpecialization::Testing,
                ReviewerSpecialization::Operability,
            ]
            .into_iter()
            .map(|specialization| ReviewPlanSpecialization {
                specialization,
                rationale: format!(
                    "{} review is required for the frozen change.",
                    specialization.as_str()
                ),
                evidence_refs: vec![format!("spec:{}", specialization.as_str())],
            })
            .collect(),
            requested_mode: ReviewMode::Independent,
        };
        let graph = serde_json::to_string(&PlannerWorkGraphModel {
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
            review_plan,
        })
        .unwrap();
        let spec = serde_json::to_string(&SpecDraftModel {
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
        .unwrap();
        let provider = FakeAgentProvider::new()
            .respond("fake-triage", "triage-model", triage)
            .respond("fake-planner", "planner-model", graph)
            .respond("fake-spec", "spec-model", spec);
        let signals = TriageSignals {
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
        };
        prepare_campaign_roles(
            &db,
            &provider,
            &CampaignPreparationConfig {
                campaign_id: "campaign-1",
                objective: "change one bounded module",
                triage_signals: signals,
                spec_required: true,
                route_floor: None,
                actor: "owner",
            },
        )
        .await
        .unwrap();
        let materialized = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap();
        assert_eq!(materialized.units.len(), 1);
        let unit = &materialized.units[0];
        assert_eq!(unit.unit_id, "unit-1");
        assert_eq!(unit.paths, vec!["native/src/agent_runtime/campaign.rs"]);
        assert_eq!(unit.status, "RUNNING");
        let lease = db
            .claim_attempt("worker-e2e", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the prepared unit is claimable");
        assert_eq!(Some(lease.attempt_id.clone()), unit.attempt_id);
        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at)
             VALUES ('candidate-e2e',?1,?2,?3,?4,'worker-e2e',?5)",
        )
        .bind(&lease.attempt_id)
        .bind(&unit.unit_spec_sha256)
        .bind("c".repeat(40))
        .bind("d".repeat(40))
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        let mut tx = db.pool.begin().await.unwrap();
        super::super::lead::advance_lead_task(&mut tx, &lease.attempt_id, &"c".repeat(40))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let units = db.agent_work_units("campaign-1").await.unwrap();
        assert_eq!(units[0].status, "RUNNING");
        assert_eq!(units[0].candidate_id.as_deref(), Some("candidate-e2e"));
        let parent_commit = "c".repeat(40);
        let parent_tree = "d".repeat(40);
        assert!(
            record_verifier_gate(
                &db,
                "candidate-e2e",
                &unit.unit_spec_sha256,
                &parent_commit,
                &parent_tree,
                ReceiptResult::Pass,
            )
            .await
            .is_none()
        );
        let gate = record_reviewer_gate(
            &db,
            "candidate-e2e",
            &unit.unit_spec_sha256,
            &parent_commit,
            &parent_tree,
            ReceiptResult::Pass,
        )
        .await
        .expect("reviewer PASS decides the Gate");
        assert_eq!(gate.outcome, GateOutcome::Accepted);
        let units = db.agent_work_units("campaign-1").await.unwrap();
        assert_eq!(units[0].status, "SUCCEEDED");
        assert_eq!(units[0].candidate_id.as_deref(), Some("candidate-e2e"));
        assert_eq!(
            db.agent_campaign_runtime_state("campaign-1")
                .await
                .unwrap()
                .stage,
            "IMPLEMENTATION"
        );
        // Negative evidence: the new path did not create the old planning
        // artifacts or Lead tasks for this Campaign.
        let (assessments, artifacts) = db.agent_legacy_path_counts().await.unwrap();
        assert_eq!(assessments, 0);
        assert_eq!(artifacts, 0);
        let lead_tasks: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM lead_tasks WHERE campaign_id='campaign-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(lead_tasks, 0);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn two_bridge_units_have_separate_holds_and_check_receipts() {
        use crate::db::execution_receipts::{
            ExecutionCheckInput, insert_execution_check_receipt, resolve_execution_check,
        };
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-units-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let graph = ValidatedWorkGraph {
            units: vec![
                PlannedWorkUnit {
                    id: "unit-a".into(),
                    title: "a".into(),
                    objective: "root a".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["a".into()],
                },
                PlannedWorkUnit {
                    id: "unit-b".into(),
                    title: "b".into(),
                    objective: "root b".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["b".into()],
                },
            ],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-a".into(), "unit-b".into()],
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let materialized = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap();
        let expected_unit_for_attempt: std::collections::HashMap<String, String> = materialized
            .units
            .iter()
            .filter_map(|unit| {
                unit.attempt_id
                    .clone()
                    .map(|attempt| (attempt, unit.unit_id.clone()))
            })
            .collect();
        let mut attempts = Vec::new();
        for _ in 0..2 {
            let lease = db
                .claim_attempt("worker-units", Utc::now().timestamp_millis(), 30_000)
                .await
                .unwrap()
                .unwrap();
            attempts.push(lease.attempt_id);
        }
        let now = Utc::now().to_rfc3339();
        for (index, attempt_id) in attempts.iter().enumerate() {
            let mut tx = db.pool.begin().await.unwrap();
            super::super::lead::record_blocking_progress_hold_in_tx(
                &mut tx,
                attempt_id,
                "BLOCKED",
                &format!("hold-{index}"),
            )
            .await
            .unwrap();
            tx.commit().await.unwrap();
            sqlx::query::query(
                "INSERT INTO provider_sessions
                 (session_record_id,attempt_id,worker_id,generation,provider,model,
                  provider_mode,state,created_at,updated_at)
                 VALUES (?1,?2,'worker-units',1,'fake','model','build','ACTIVE',?3,?3)",
            )
            .bind(format!("session-{index}"))
            .bind(attempt_id)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
            sqlx::query::query(
                "INSERT INTO provider_tool_events
                 (session_record_id,sequence,call_id,tool,decision,detail,created_at)
                 VALUES (?1,1,?2,'run_command','RESULT','{}',?3)",
            )
            .bind(format!("session-{index}"))
            .bind(format!("call-{index}"))
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        let holds: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT work_item_id,reason FROM progress_holds
             WHERE campaign_id='campaign-1' ORDER BY reason",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        let held_units = holds
            .iter()
            .map(|(work, _)| work.clone())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            held_units,
            std::collections::BTreeSet::from(["unit-a".to_string(), "unit-b".to_string()])
        );
        let _write = db.write_lock.lock().await;
        for (index, attempt_id) in attempts.iter().enumerate() {
            let _ = attempt_id;
            let mut tx = db.pool.begin().await.unwrap();
            let session_record_id = format!("session-{index}");
            let resolved = resolve_execution_check(
                &mut tx,
                &session_record_id,
                1,
                &ExecutionCheckInput {
                    command: vec!["true".into()],
                    candidate_sha256: "d".repeat(64),
                    exit_code: Some(1),
                    candidate_commit_sha: None,
                    candidate_tree_sha: None,

                    environment_revision_sha256: String::new(),
                    environment_revision_seq: 0,
                },
            )
            .await
            .unwrap();
            let receipt = insert_execution_check_receipt(
                &mut tx,
                &resolved,
                &session_record_id,
                1,
                1,
                &format!("call-{index}"),
            )
            .await
            .unwrap();
            assert_eq!(receipt.outcome, "FAIL");
            assert_eq!(
                Some(&receipt.work_item_id),
                expected_unit_for_attempt.get(attempt_id)
            );
            tx.commit().await.unwrap();
        }
        drop(_write);
        assert_eq!(materialized.units.len(), 2);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialization_rejects_reuse_of_an_older_graph_revision() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-newer-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        let newer = ValidatedWorkGraph {
            units: vec![PlannedWorkUnit {
                id: "unit-new".into(),
                title: "new".into(),
                objective: "new".into(),
                depends_on: Vec::new(),
                paths: vec!["native/src/new.rs".into()],
                acceptance: vec!["new".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-new".into()],
            graph_sha256: "e".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph("campaign-1", 2, &newer, "owner")
            .await
            .unwrap();
        let error = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Conflict(detail) if detail.contains("AGENT_WORKGRAPH_REVISION_CHANGED")
        ));
        let units = db.agent_work_units("campaign-1").await.unwrap();
        assert_eq!(units[0].graph_revision, 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialization_rejects_reuse_of_an_older_spec_revision() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-spec-newer-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        setup(&db).await;
        db.freeze_agent_campaign_spec(
            "campaign-1",
            2,
            1,
            &FrozenSpec {
                revision: 2,
                summary: "newer spec".into(),
                requirements: Vec::new(),
                assumptions: Vec::new(),
                risks: Vec::new(),
                spec_sha256: "c".repeat(64),
            },
            "owner",
        )
        .await
        .unwrap();
        let error = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Conflict(detail)
                if detail.contains("AGENT_WORKGRAPH_SPEC_REVISION_CHANGED")
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn failed_unit_cancels_transitive_dependents() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-transitive-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let graph = ValidatedWorkGraph {
            units: vec![
                PlannedWorkUnit {
                    id: "unit-a".into(),
                    title: "a".into(),
                    objective: "root".into(),
                    depends_on: Vec::new(),
                    paths: vec!["native/src/a.rs".into()],
                    acceptance: vec!["a".into()],
                },
                PlannedWorkUnit {
                    id: "unit-b".into(),
                    title: "b".into(),
                    objective: "middle".into(),
                    depends_on: vec!["unit-a".into()],
                    paths: vec!["native/src/b.rs".into()],
                    acceptance: vec!["b".into()],
                },
                PlannedWorkUnit {
                    id: "unit-c".into(),
                    title: "c".into(),
                    objective: "leaf".into(),
                    depends_on: vec!["unit-b".into()],
                    paths: vec!["native/src/c.rs".into()],
                    acceptance: vec!["c".into()],
                },
            ],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-a".into(), "unit-b".into(), "unit-c".into()],
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let materialized = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap();
        let root_attempt = materialized
            .units
            .iter()
            .find(|unit| unit.unit_id == "unit-a")
            .unwrap()
            .attempt_id
            .clone()
            .unwrap();
        let mut tx = db.pool.begin().await.unwrap();
        super::super::lead::fail_lead_work(&mut tx, &root_attempt, "root failed")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let units = db.agent_work_units("campaign-1").await.unwrap();
        for unit in units {
            if unit.unit_id == "unit-a" {
                assert_eq!(unit.status, "FAILED");
            } else {
                assert_eq!(unit.status, "CANCELLED", "{}", unit.unit_id);
            }
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn materialization_refuses_to_replace_a_claimed_legacy_attempt() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-claimed-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        db.freeze_agent_campaign_topology(FreezeAgentCampaign {
            campaign_id: "campaign-1",
            operation_id: "campaign-1",
            required_roles: &crate::agent_runtime::campaign::PREPARATION_ROLES,
            strict: true,
            actor: "owner",
            max_output_bytes: 65_536,
        })
        .await
        .unwrap();
        let graph = ValidatedWorkGraph {
            units: vec![PlannedWorkUnit {
                id: "unit-a".into(),
                title: "a".into(),
                objective: "root".into(),
                depends_on: Vec::new(),
                paths: vec!["native/src/a.rs".into()],
                acceptance: vec!["a".into()],
            }],
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-a".into()],
            graph_sha256: "a".repeat(64),
            review_plan: None,
        };
        db.freeze_agent_work_graph("campaign-1", 1, &graph, "owner")
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query("INSERT INTO runs VALUES ('legacy-run','campaign-1','RUNNING',?1)")
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('legacy-attempt','legacy-run','LEASED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let error = db
            .materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Forbidden(ref detail)
                if detail.contains("AGENT_WORKGRAPH_MATERIALIZATION_BLOCKED")
        ));
        assert!(db.agent_work_units("campaign-1").await.unwrap().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_repair_scheduler_creates_exact_repairer_attempt_and_pack() {
        let path = std::env::temp_dir().join(format!(
            "factory-agent-workgraph-repair-scheduler-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        db.seed_agent_v3_bridge_fixture_frozen().await.unwrap();
        db.materialize_agent_work_graph("campaign-v3-e2e", "owner")
            .await
            .unwrap();
        let candidate_sha = "c".repeat(40);
        let tree_sha = "d".repeat(40);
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
        let (attempt_id, _run_id) = db
            .schedule_v3_repair_attempt(&packet, "fix the recorded failure")
            .await
            .unwrap();
        assert_eq!(
            db.worker_role_for_attempt(&attempt_id).await.unwrap(),
            "repairer"
        );
        let pack = db
            .agent_v3_tool_pack("campaign-v3-e2e", "repairer")
            .await
            .unwrap();
        assert!(pack.allowed_tools.contains(&"write_file".into()));
        let (spec_json,): (String,) =
            sqlx::query_as::query_as("SELECT spec_json FROM attempt_specs WHERE attempt_id=?1")
                .bind(&attempt_id)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        let spec: crate::db::ActionSpec = serde_json::from_str(&spec_json).unwrap();
        assert_eq!(spec.base_commit, candidate_sha);
        assert_eq!(spec.allowed_paths, vec!["native/src/v3_e2e.rs".to_string()]);
        assert_eq!(spec.checks.len(), 1);
        assert!(spec.objective.contains("Repair the rejected candidate"));
        assert!(
            spec.objective
                .contains("Operator context: fix the recorded failure")
        );
        let units = db.agent_work_units("campaign-v3-e2e").await.unwrap();
        assert_eq!(units[0].attempt_id.as_deref(), Some(attempt_id.as_str()));
        let _ = std::fs::remove_file(path);
    }
}
