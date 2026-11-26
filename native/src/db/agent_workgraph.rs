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
        let existing = self.agent_work_units(campaign_id).await?;
        if !existing.is_empty() {
            return Ok(AgentWorkGraphMaterialization {
                campaign_id: campaign_id.into(),
                graph_revision,
                spec_revision: spec.map(|spec| spec.revision),
                reused: true,
                units: existing,
            });
        }
        let campaign = self.campaign(campaign_id).await?;
        let action = self.action(&campaign.action_id).await?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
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
            for path in &unit.paths {
                if !crate::lead::is_safe_relative_path(path) {
                    return Err(Error::Validation(format!(
                        "agent WorkGraph unit {} has an unsafe path",
                        unit.id
                    )));
                }
                if !facts.allowed_paths.is_empty()
                    && !facts
                        .allowed_paths
                        .iter()
                        .any(|granted| crate::lead::path_within(path, granted))
                {
                    return Err(Error::Forbidden(format!(
                        "AGENT_WORKGRAPH_SCOPE: unit {} path is outside the Campaign scope",
                        unit.id
                    )));
                }
                if facts.forbidden_paths.iter().any(|forbidden| {
                    path == forbidden
                        || path.starts_with(&format!("{forbidden}/"))
                        || forbidden.starts_with(&format!("{path}/"))
                }) {
                    return Err(Error::Forbidden(format!(
                        "AGENT_WORKGRAPH_SCOPE: unit {} path is forbidden",
                        unit.id
                    )));
                }
            }
            let mut unit_spec = action.spec.clone();
            unit_spec.allowed_paths = unit.paths.clone();
            unit_spec.objective = format!("{}: {}", unit.title, unit.objective);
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
    let Some((action_id, base_commit)) = root else {
        return Err(Error::Validation(
            "agent WorkGraph Campaign has no frozen root ActionSpec".into(),
        ));
    };
    let rows = sqlx::query::query(
        "SELECT unit_id,unit_spec_json,unit_spec_sha256,depends_on_json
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
        let unit_spec_json: String = row.try_get("unit_spec_json")?;
        let unit_spec_sha256: String = row.try_get("unit_spec_sha256")?;
        let depends_json: String = row.try_get("depends_on_json")?;
        let depends: Vec<String> = serde_json::from_str(&depends_json)
            .map_err(|_| Error::Validation("agent work unit dependencies".into()))?;
        let mut ready = true;
        for dependency in depends {
            let status: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT status FROM agent_campaign_work_units
                 WHERE campaign_id=?1 AND unit_id=?2",
            )
            .bind(campaign_id)
            .bind(&dependency)
            .fetch_optional(&mut *connection)
            .await?;
            if status.is_none_or(|(status,)| status != "SUCCEEDED") {
                ready = false;
                break;
            }
        }
        if !ready {
            continue;
        }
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
        .bind(&unit_spec_json)
        .bind(&unit_spec_sha256)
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
        scheduled = scheduled.saturating_add(1);
    }
    Ok(scheduled)
}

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
         SET status='SUCCEEDED',candidate_id=(SELECT id FROM candidates WHERE attempt_id=?1),
             updated_at=?2
         WHERE campaign_id=?3 AND unit_id=?4",
    )
    .bind(attempt_id)
    .bind(&now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?;
    Ok(Some(campaign_id))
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
    sqlx::query::query(
        "UPDATE agent_campaign_work_units SET status='CANCELLED',updated_at=?1
         WHERE campaign_id=?2 AND status='PENDING'
           AND EXISTS (
             SELECT 1 FROM json_each(agent_campaign_work_units.depends_on_json)
             WHERE value=?3
           )",
    )
    .bind(&now)
    .bind(&campaign_id)
    .bind(&unit_id)
    .execute(&mut *connection)
    .await?;
    Ok(Some(campaign_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::{FrozenSpec, PlannedWorkUnit, ValidatedWorkGraph};
    use crate::db::FreezeAgentCampaign;

    async fn setup(db: &Database) -> AgentWorkGraphMaterialization {
        db.seed_agent_campaign_wiring_fixture().await.unwrap();
        freeze_and_materialize(db).await
    }

    async fn freeze_and_materialize(db: &Database) -> AgentWorkGraphMaterialization {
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
            assumptions: Vec::new(),
            risks: Vec::new(),
            topological_order: vec!["unit-a".into(), "unit-b".into()],
            graph_sha256: "a".repeat(64),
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
        db.materialize_agent_work_graph("campaign-1", "owner")
            .await
            .unwrap()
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

        sqlx::query::query(
            "INSERT INTO candidates
             (id,attempt_id,action_spec_sha256,commit_sha,tree_sha,implementer_id,created_at)
             VALUES ('candidate-a',?1,?2,?3,?4,'worker-bridge',?5)",
        )
        .bind(root.attempt_id.as_deref().unwrap())
        .bind(&root.unit_spec_sha256)
        .bind("c".repeat(40))
        .bind("d".repeat(40))
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        let mut tx = db.pool.begin().await.unwrap();
        super::super::lead::advance_lead_task(
            &mut tx,
            root.attempt_id.as_deref().unwrap(),
            &"c".repeat(40),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let units = db.agent_work_units("campaign-1").await.unwrap();
        let root = units.iter().find(|unit| unit.unit_id == "unit-a").unwrap();
        assert_eq!(root.status, "SUCCEEDED");
        let dependent = units.iter().find(|unit| unit.unit_id == "unit-b").unwrap();
        assert_eq!(dependent.status, "RUNNING");
        assert!(dependent.attempt_id.is_some());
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
        use crate::agent_runtime::campaign::{CampaignPreparationConfig, prepare_campaign_roles};
        use crate::agent_runtime::provider::FakeAgentProvider;
        use crate::agentic::{
            AgenticTriageModel, Assurance, ChangeRoute, RequestKind, SpecDraftModel,
            SpecRequirementDraft, StackProfile, TriageSignals, WorkGraphModel,
        };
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
        let graph = serde_json::to_string(&WorkGraphModel {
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
        let spec = serde_json::to_string(&SpecDraftModel {
            summary: "bounded change".into(),
            requirements: vec![SpecRequirementDraft {
                statement: "the module prepares a campaign".into(),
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
}
