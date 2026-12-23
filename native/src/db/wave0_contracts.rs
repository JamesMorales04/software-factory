//! Wave 0 domain persistence: project policy/sync, autonomy charters, plan
//! summaries and Lead conversation questions.

use super::*;

use crate::autonomy_charter::{AutonomyCharter, LeadQuestion, LeadQuestionStatus, PlanSummary};
use crate::project_sync::{ProjectSyncState, ProjectSyncStatus};
use chrono::Utc;
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

fn validate_project_id(project_id: &str) -> Result<(), Error> {
    if project_id.is_empty()
        || project_id.len() > 200
        || project_id.trim() != project_id
        || project_id.chars().any(char::is_control)
    {
        return Err(Error::Validation("invalid project id".into()));
    }
    Ok(())
}

fn validate_request_id(request_id: &str) -> Result<(), Error> {
    if request_id.is_empty()
        || request_id.len() > 200
        || request_id.trim() != request_id
        || request_id.chars().any(char::is_control)
    {
        return Err(Error::Validation("invalid lead request id".into()));
    }
    Ok(())
}

impl Database {
    pub async fn get_project_excluded_paths(&self, project_id: &str) -> Result<Vec<String>, Error> {
        validate_project_id(project_id)?;
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT excluded_paths_json FROM project_configs WHERE project_id=?1",
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        if let Some((raw,)) = row {
            let paths: Vec<String> = serde_json::from_str(&raw)
                .map_err(|_| Error::Invalid("stored project excluded paths"))?;
            crate::project_policy::validate_excluded_paths(&paths)
                .map_err(|error| Error::Validation(error.to_string()))?;
            return Ok(paths);
        }
        let exists: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM projects WHERE id=?1")
                .bind(project_id)
                .fetch_optional(&self.pool)
                .await?;
        if exists.is_none() {
            return Err(Error::NotFound);
        }
        Ok(Vec::new())
    }

    pub async fn set_project_excluded_paths(
        &self,
        project_id: &str,
        excluded_paths: &[String],
    ) -> Result<Vec<String>, Error> {
        validate_project_id(project_id)?;
        crate::project_policy::validate_excluded_paths(excluded_paths)
            .map_err(|error| Error::Validation(error.to_string()))?;
        let current = match self.project_config(project_id).await {
            Ok(config) => config,
            Err(Error::NotFound) => {
                let _write = self.write_lock.lock().await;
                let mut transaction = self.pool.begin().await?;
                let config = self
                    .ensure_project_config(&mut transaction, project_id)
                    .await?;
                transaction.commit().await?;
                config
            }
            Err(error) => return Err(error),
        };
        let next = self
            .update_project_config(
                project_id,
                &NewProjectConfig {
                    expected_revision: current.revision,
                    allowed_paths: current.allowed_paths,
                    excluded_paths: excluded_paths.to_vec(),
                    capabilities: current.capabilities,
                    quality_profile: current.quality_profile,
                    license_policy: current.license_policy,
                    active: current.active,
                    dependencies: None,
                    environment: None,
                    documentation_baseline: Default::default(),
                    platforms: Vec::new(),
                    planning: Default::default(),
                },
            )
            .await?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        record_event(
            &mut transaction,
            project_id,
            "project.excluded_paths_updated",
            &format!("excluded_paths={}", next.excluded_paths.len()),
        )
        .await?;
        transaction.commit().await?;
        Ok(next.excluded_paths)
    }

    pub async fn upsert_project_sync_status(
        &self,
        status: &ProjectSyncStatus,
    ) -> Result<ProjectSyncStatus, Error> {
        status
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let project: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM projects WHERE id=?1")
                .bind(&status.project_id)
                .fetch_optional(&mut *transaction)
                .await?;
        if project.is_none() {
            return Err(Error::NotFound);
        }
        sqlx::query::query(
            "INSERT INTO project_sync_states
             (project_id,remote_url,branch,local_base_commit,remote_commit,state,
              last_fetched_at,last_error,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(project_id) DO UPDATE SET
               remote_url=excluded.remote_url,
               branch=excluded.branch,
               local_base_commit=excluded.local_base_commit,
               remote_commit=excluded.remote_commit,
               state=excluded.state,
               last_fetched_at=excluded.last_fetched_at,
               last_error=excluded.last_error,
               updated_at=excluded.updated_at",
        )
        .bind(&status.project_id)
        .bind(&status.remote_url)
        .bind(&status.branch)
        .bind(&status.local_base_commit)
        .bind(&status.remote_commit)
        .bind(status.state.as_str())
        .bind(&status.last_fetched_at)
        .bind(&status.last_error)
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &status.project_id,
            "project.sync_state_updated",
            &format!("state={} branch={}", status.state.as_str(), status.branch),
        )
        .await?;
        transaction.commit().await?;
        Ok(status.clone())
    }

    pub async fn get_project_sync_status(
        &self,
        project_id: &str,
    ) -> Result<Option<ProjectSyncStatus>, Error> {
        validate_project_id(project_id)?;
        let mut connection = self.pool.acquire().await?;
        load_project_sync_status(&mut connection, project_id).await
    }

    pub async fn save_autonomy_charter(
        &self,
        created_by: &str,
        charter: &AutonomyCharter,
    ) -> Result<AutonomyCharter, Error> {
        charter
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if created_by.is_empty()
            || created_by.len() > 200
            || created_by.trim() != created_by
            || created_by.chars().any(char::is_control)
        {
            return Err(Error::Validation("invalid charter created_by".into()));
        }
        let content_json = serde_json::to_string(charter)
            .map_err(|_| Error::Invalid("autonomy charter encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing = sqlx::query::query(
            "SELECT charter_id,content_hash,content_json,active
             FROM autonomy_charters WHERE project_id=?1 AND revision=?2",
        )
        .bind(&charter.project_id)
        .bind(i64::from(charter.revision))
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let stored_hash: String = row.try_get("content_hash")?;
            if stored_hash == charter.content_hash {
                let stored_json: String = row.try_get("content_json")?;
                let stored: AutonomyCharter = serde_json::from_str(&stored_json)
                    .map_err(|_| Error::Invalid("stored autonomy charter"))?;
                let stored = AutonomyCharter {
                    active: row.try_get::<i64, _>("active")? == 1,
                    ..stored
                };
                stored
                    .validate()
                    .map_err(|error| Error::Validation(error.to_string()))?;
                transaction.commit().await?;
                return Ok(stored);
            }
            return Err(Error::Conflict(
                "autonomy charter revision already exists with different content",
            ));
        }
        if charter.active {
            sqlx::query::query(
                "UPDATE autonomy_charters SET active=0
                 WHERE project_id=?1 AND active=1",
            )
            .bind(&charter.project_id)
            .execute(&mut *transaction)
            .await?;
        }
        let charter_id = Uuid::new_v4().to_string();
        sqlx::query::query(
            "INSERT INTO autonomy_charters
             (charter_id,project_id,revision,content_hash,content_json,active,created_by,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(&charter_id)
        .bind(&charter.project_id)
        .bind(i64::from(charter.revision))
        .bind(&charter.content_hash)
        .bind(&content_json)
        .bind(i64::from(charter.active))
        .bind(created_by)
        .bind(&charter.created_at)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &charter.project_id,
            "autonomy.charter_saved",
            &format!(
                "charter_id={} revision={} hash={} active={}",
                charter_id, charter.revision, charter.content_hash, charter.active
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(charter.clone())
    }

    pub async fn get_latest_active_autonomy_charter(
        &self,
        project_id: &str,
    ) -> Result<Option<AutonomyCharter>, Error> {
        validate_project_id(project_id)?;
        let mut connection = self.pool.acquire().await?;
        let row = sqlx::query::query(
            "SELECT content_json,active FROM autonomy_charters
             WHERE project_id=?1 AND active=1
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(project_id)
        .fetch_optional(&mut *connection)
        .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let stored_json: String = row.try_get("content_json")?;
        let mut charter: AutonomyCharter = serde_json::from_str(&stored_json)
            .map_err(|_| Error::Invalid("stored autonomy charter"))?;
        charter.active = row.try_get::<i64, _>("active")? == 1;
        charter
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(Some(charter))
    }

    pub async fn activate_autonomy_charter(
        &self,
        project_id: &str,
        charter_id: &str,
    ) -> Result<AutonomyCharter, Error> {
        validate_project_id(project_id)?;
        if charter_id.trim().is_empty() {
            return Err(Error::Validation("invalid charter id".into()));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let row = sqlx::query::query(
            "SELECT content_json,active FROM autonomy_charters
             WHERE project_id=?1 AND charter_id=?2",
        )
        .bind(project_id)
        .bind(charter_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        let stored_json: String = row.try_get("content_json")?;
        let already_active = row.try_get::<i64, _>("active")? == 1;
        let mut charter: AutonomyCharter = serde_json::from_str(&stored_json)
            .map_err(|_| Error::Invalid("stored autonomy charter"))?;
        if !already_active {
            sqlx::query::query(
                "UPDATE autonomy_charters
                 SET active=CASE WHEN charter_id=?1 THEN 1 ELSE 0 END
                 WHERE project_id=?2",
            )
            .bind(charter_id)
            .bind(project_id)
            .execute(&mut *transaction)
            .await?;
            record_event(
                &mut transaction,
                project_id,
                "autonomy.charter_activated",
                &format!("charter_id={} revision={}", charter_id, charter.revision),
            )
            .await?;
        }
        charter.active = true;
        charter
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        transaction.commit().await?;
        Ok(charter)
    }

    pub async fn save_plan_summary(
        &self,
        request_id: &str,
        revision: u32,
        status: &str,
        summary: &PlanSummary,
    ) -> Result<PlanSummary, Error> {
        validate_request_id(request_id)?;
        if revision == 0 {
            return Err(Error::Validation("plan summary revision".into()));
        }
        if status.is_empty()
            || status.len() > 64
            || status.trim() != status
            || status.chars().any(char::is_control)
        {
            return Err(Error::Validation("invalid plan summary status".into()));
        }
        summary
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if let Some(summary_request_id) = &summary.request_id
            && summary_request_id != request_id
        {
            return Err(Error::Validation(
                "plan summary request_id does not match its request".into(),
            ));
        }
        let summary_json =
            serde_json::to_string(summary).map_err(|_| Error::Invalid("plan summary encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        ensure_lead_request(&mut transaction, request_id).await?;
        let existing = sqlx::query::query(
            "SELECT digest,summary_json,status FROM lead_plan_summaries
             WHERE request_id=?1 AND revision=?2",
        )
        .bind(request_id)
        .bind(i64::from(revision))
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let digest: String = row.try_get("digest")?;
            let stored_json: String = row.try_get("summary_json")?;
            let stored_status: String = row.try_get("status")?;
            if digest == summary.digest && stored_json == summary_json && stored_status == status {
                transaction.commit().await?;
                return Ok(summary.clone());
            }
            return Err(Error::Conflict(
                "plan summary revision already recorded with different content",
            ));
        }
        sqlx::query::query(
            "INSERT INTO lead_plan_summaries
             (request_id,revision,digest,summary_json,status,created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(request_id)
        .bind(i64::from(revision))
        .bind(&summary.digest)
        .bind(&summary_json)
        .bind(status)
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            request_id,
            "lead.plan_summary_saved",
            &format!(
                "revision={} digest={} status={}",
                revision, summary.digest, status
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(summary.clone())
    }

    pub async fn get_latest_plan_summary(
        &self,
        request_id: &str,
    ) -> Result<Option<PlanSummary>, Error> {
        validate_request_id(request_id)?;
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT summary_json FROM lead_plan_summaries
             WHERE request_id=?1 ORDER BY revision DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((summary_json,)) = row else {
            return Ok(None);
        };
        let summary: PlanSummary = serde_json::from_str(&summary_json)
            .map_err(|_| Error::Invalid("stored plan summary"))?;
        summary
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(Some(summary))
    }

    pub async fn save_lead_question(
        &self,
        request_id: &str,
        question: &LeadQuestion,
    ) -> Result<LeadQuestion, Error> {
        validate_request_id(request_id)?;
        question
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        let question_json = serde_json::to_string(question)
            .map_err(|_| Error::Invalid("lead question encoding"))?;
        let answer_json = match &question.answer {
            Some(answer) => Some(
                serde_json::to_string(answer)
                    .map_err(|_| Error::Invalid("lead question answer encoding"))?,
            ),
            None => None,
        };
        let now = Utc::now().to_rfc3339();
        let answered_at = (question.status == LeadQuestionStatus::Answered).then(|| now.clone());
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        ensure_lead_request(&mut transaction, request_id).await?;
        let existing = sqlx::query::query(
            "SELECT request_id,question_json,status FROM lead_questions WHERE question_id=?1",
        )
        .bind(&question.question_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let stored_request: String = row.try_get("request_id")?;
            let stored_json: String = row.try_get("question_json")?;
            let stored_status: String = row.try_get("status")?;
            if stored_request == request_id
                && stored_json == question_json
                && stored_status == question.status.as_str()
            {
                transaction.commit().await?;
                return Ok(question.clone());
            }
            return Err(Error::Conflict(
                "lead question already exists with different content",
            ));
        }
        sqlx::query::query(
            "INSERT INTO lead_questions
             (question_id,request_id,question_json,status,answer_json,asked_at,answered_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(&question.question_id)
        .bind(request_id)
        .bind(&question_json)
        .bind(question.status.as_str())
        .bind(&answer_json)
        .bind(&now)
        .bind(&answered_at)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            request_id,
            "lead.question_asked",
            &format!(
                "question_id={} kind={}",
                question.question_id,
                question.kind.as_str()
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(question.clone())
    }

    pub async fn answer_lead_question(
        &self,
        question_id: &str,
        answer: &str,
    ) -> Result<LeadQuestion, Error> {
        if question_id.trim().is_empty() || question_id.len() > 128 {
            return Err(Error::Validation("invalid lead question id".into()));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let row = sqlx::query::query(
            "SELECT request_id,question_json FROM lead_questions WHERE question_id=?1",
        )
        .bind(question_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        let request_id: String = row.try_get("request_id")?;
        let question_json: String = row.try_get("question_json")?;
        let mut question: LeadQuestion = serde_json::from_str(&question_json)
            .map_err(|_| Error::Invalid("stored lead question"))?;
        question
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        question
            .answer_with(answer)
            .map_err(|error| Error::Validation(error.to_string()))?;
        let encoded = serde_json::to_string(&question)
            .map_err(|_| Error::Invalid("lead question encoding"))?;
        let answer_json = question
            .answer
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| Error::Invalid("lead question answer encoding"))?;
        sqlx::query::query(
            "UPDATE lead_questions
             SET question_json=?1, status=?2, answer_json=?3, answered_at=?4
             WHERE question_id=?5",
        )
        .bind(&encoded)
        .bind(question.status.as_str())
        .bind(&answer_json)
        .bind(Utc::now().to_rfc3339())
        .bind(question_id)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &request_id,
            "lead.question_answered",
            &format!("question_id={question_id}"),
        )
        .await?;
        transaction.commit().await?;
        Ok(question)
    }

    pub async fn list_lead_questions(&self, request_id: &str) -> Result<Vec<LeadQuestion>, Error> {
        validate_request_id(request_id)?;
        let rows: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT question_json FROM lead_questions
             WHERE request_id=?1 ORDER BY asked_at, question_id",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await?;
        let mut questions = Vec::with_capacity(rows.len());
        for (question_json,) in rows {
            let question: LeadQuestion = serde_json::from_str(&question_json)
                .map_err(|_| Error::Invalid("stored lead question"))?;
            question
                .validate()
                .map_err(|error| Error::Validation(error.to_string()))?;
            questions.push(question);
        }
        Ok(questions)
    }
}

async fn ensure_lead_request(
    connection: &mut SqliteConnection,
    request_id: &str,
) -> Result<(), Error> {
    let row: Option<(String,)> =
        sqlx::query_as::query_as("SELECT id FROM lead_requests WHERE id=?1")
            .bind(request_id)
            .fetch_optional(&mut *connection)
            .await?;
    if row.is_none() {
        return Err(Error::NotFound);
    }
    Ok(())
}

async fn load_project_sync_status(
    connection: &mut SqliteConnection,
    project_id: &str,
) -> Result<Option<ProjectSyncStatus>, Error> {
    let row = sqlx::query::query(
        "SELECT project_id,remote_url,branch,local_base_commit,remote_commit,state,
                last_fetched_at,last_error
         FROM project_sync_states WHERE project_id=?1",
    )
    .bind(project_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let state_raw: String = row.try_get("state")?;
    let state = ProjectSyncState::parse(&state_raw)
        .map_err(|error| Error::Validation(error.to_string()))?;
    let status = ProjectSyncStatus {
        project_id: row.try_get("project_id")?,
        remote_url: row.try_get("remote_url")?,
        branch: row.try_get("branch")?,
        local_base_commit: row.try_get("local_base_commit")?,
        remote_commit: row.try_get("remote_commit")?,
        state,
        last_fetched_at: row.try_get("last_fetched_at")?,
        last_error: row.try_get("last_error")?,
    };
    status
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    Ok(Some(status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy_charter::{AutonomyBudgets, LeadQuestionKind};

    async fn fixture() -> (std::path::PathBuf, Database) {
        let path =
            std::env::temp_dir().join(format!("factory-wave0-contracts-{}.sqlite", Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity,default_branch)
             VALUES ('project-1','/tmp/repo-1',?1,?2,'','main')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                                 objective_sha256,created_at)
             VALUES ('action-1','project-1','objective','opencode','test/model','R0',
                     'HUMAN_REQUIRED',?1,?2)",
        )
        .bind("b".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES ('delegation-1','principal','audit','project-1',1,?1,'{}',?2)",
        )
        .bind("c".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,created_at,updated_at)
             VALUES ('request-1','project-1','action-1','delegation-1','objective',?1,?2,
                     'SUBMITTED',?3,?3)",
        )
        .bind("d".repeat(64))
        .bind("e".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        (path, db)
    }

    fn charter(revision: u32, scope: &str, active: bool) -> AutonomyCharter {
        AutonomyCharter {
            schema_version: 1,
            project_id: "project-1".into(),
            revision,
            scope_summary: scope.into(),
            excluded_paths: vec!["generated".into()],
            budgets: AutonomyBudgets {
                max_cost_micros: Some(1_000_000),
                max_wall_clock_secs: Some(600),
                max_repair_cycles: Some(2),
                max_tool_installs: Some(2),
            },
            allowed_external_effects: vec!["open_pr".into()],
            reserved_actions: vec!["merge".into()],
            active,
            created_at: "2026-12-21T00:00:00Z".into(),
            content_hash: String::new(),
        }
        .seal()
    }

    fn question(id: &str) -> LeadQuestion {
        LeadQuestion {
            question_id: id.into(),
            kind: LeadQuestionKind::Choice,
            prompt: "Choose a path".into(),
            options: vec!["a".into(), "b".into()],
            required: true,
            answer: None,
            status: LeadQuestionStatus::Asked,
        }
    }

    #[tokio::test]
    async fn project_excluded_paths_default_and_update_persist() {
        let (path, db) = fixture().await;
        assert!(
            db.get_project_excluded_paths("project-1")
                .await
                .unwrap()
                .is_empty()
        );
        let created = db
            .set_project_excluded_paths("project-1", &["generated".to_owned()])
            .await
            .unwrap();
        assert_eq!(created, vec!["generated".to_owned()]);
        let first = db.project_config("project-1").await.unwrap();
        assert_eq!(first.excluded_paths, vec!["generated".to_owned()]);
        assert_eq!(first.config_hash, first.compute_hash());

        let saved = db
            .set_project_excluded_paths("project-1", &["generated".to_owned(), "*.snap".to_owned()])
            .await
            .unwrap();
        assert_eq!(saved, vec!["generated".to_owned(), "*.snap".to_owned()]);
        assert_eq!(
            db.get_project_excluded_paths("project-1").await.unwrap(),
            saved
        );
        let second = db.project_config("project-1").await.unwrap();
        assert_eq!(second.revision, first.revision + 1);
        assert_ne!(second.config_hash, first.config_hash);
        assert_eq!(second.config_hash, second.compute_hash());
        assert!(matches!(
            db.set_project_excluded_paths("project-1", &["../escape".to_owned()])
                .await,
            Err(Error::Validation(_))
        ));
        assert_eq!(db.project_config("project-1").await.unwrap(), second);
        assert!(matches!(
            db.get_project_excluded_paths("missing").await,
            Err(Error::NotFound)
        ));
        let events: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT kind FROM events WHERE subject_id='project-1' ORDER BY sequence",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        let kinds = events.into_iter().map(|(kind,)| kind).collect::<Vec<_>>();
        assert!(kinds.contains(&"project.config_updated".to_owned()));
        assert_eq!(
            kinds.last().map(String::as_str),
            Some("project.excluded_paths_updated")
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn project_sync_status_roundtrips_and_upserts() {
        let (path, db) = fixture().await;
        assert!(
            db.get_project_sync_status("project-1")
                .await
                .unwrap()
                .is_none()
        );
        let mut status = ProjectSyncStatus {
            project_id: "project-1".into(),
            remote_url: "https://example.invalid/repo.git".into(),
            branch: "main".into(),
            local_base_commit: "a".repeat(40),
            remote_commit: Some("b".repeat(40)),
            state: ProjectSyncState::Behind,
            last_fetched_at: Some("2026-12-21T00:00:00Z".into()),
            last_error: None,
        };
        db.upsert_project_sync_status(&status).await.unwrap();
        let loaded = db
            .get_project_sync_status("project-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded, status);

        status.state = ProjectSyncState::FetchError;
        status.last_error = Some("remote unreachable".into());
        db.upsert_project_sync_status(&status).await.unwrap();
        let loaded = db
            .get_project_sync_status("project-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.state, ProjectSyncState::FetchError);
        assert_eq!(loaded.last_error.as_deref(), Some("remote unreachable"));

        let mut invalid = status.clone();
        invalid.last_error = None;
        assert!(matches!(
            db.upsert_project_sync_status(&invalid).await,
            Err(Error::Validation(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn autonomy_charter_is_versioned_idempotent_and_activatable() {
        let (path, db) = fixture().await;
        let first = charter(1, "first scope", true);
        let saved = db.save_autonomy_charter("owner", &first).await.unwrap();
        assert_eq!(saved, first);
        assert_eq!(
            db.save_autonomy_charter("owner", &first).await.unwrap(),
            first
        );
        let conflict = charter(1, "changed scope", true);
        assert!(matches!(
            db.save_autonomy_charter("owner", &conflict).await,
            Err(Error::Conflict(_))
        ));

        let second = charter(2, "second scope", true);
        db.save_autonomy_charter("owner", &second).await.unwrap();
        let active = db
            .get_latest_active_autonomy_charter("project-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.revision, 2);

        let (first_id,): (String,) = sqlx::query_as::query_as(
            "SELECT charter_id FROM autonomy_charters WHERE project_id='project-1' AND revision=1",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let activated = db
            .activate_autonomy_charter("project-1", &first_id)
            .await
            .unwrap();
        assert_eq!(activated.revision, 1);
        assert!(activated.active);
        let active = db
            .get_latest_active_autonomy_charter("project-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.revision, 1);
        assert!(matches!(
            db.activate_autonomy_charter("project-1", "missing").await,
            Err(Error::NotFound)
        ));

        let tamper = sqlx::query::query(
            "UPDATE autonomy_charters SET content_json='{}' WHERE charter_id=?1",
        )
        .bind(&first_id)
        .execute(&db.pool)
        .await;
        assert!(tamper.is_err());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn plan_summaries_and_lead_questions_roundtrip() {
        let (path, db) = fixture().await;
        let summary = PlanSummary {
            schema_version: 1,
            request_id: Some("request-1".into()),
            what: "Deliver Wave 0 contracts".into(),
            changes: vec!["native/src/project_policy.rs".into()],
            tools_to_install: vec![],
            verification_summary: "unit and db tests".into(),
            risk_summary: "low".into(),
            external_effects: vec![],
            budget_summary: "within budget".into(),
            questions: vec![question("q-1")],
            digest: String::new(),
        }
        .seal();
        db.save_plan_summary("request-1", 1, "RECORDED", &summary)
            .await
            .unwrap();
        assert_eq!(
            db.save_plan_summary("request-1", 1, "RECORDED", &summary)
                .await
                .unwrap(),
            summary
        );
        let mut revised = summary.clone();
        revised.what = "Revised plan".into();
        let revised = revised.seal();
        db.save_plan_summary("request-1", 2, "RECORDED", &revised)
            .await
            .unwrap();
        assert_eq!(
            db.get_latest_plan_summary("request-1").await.unwrap(),
            Some(revised.clone())
        );
        let conflicting = PlanSummary {
            what: "Different".into(),
            ..summary.clone()
        }
        .seal();
        assert!(matches!(
            db.save_plan_summary("request-1", 1, "RECORDED", &conflicting)
                .await,
            Err(Error::Conflict(_))
        ));

        let first_question = question("q-1");
        db.save_lead_question("request-1", &first_question)
            .await
            .unwrap();
        assert_eq!(
            db.save_lead_question("request-1", &first_question)
                .await
                .unwrap(),
            first_question
        );
        db.save_lead_question("request-1", &question("q-2"))
            .await
            .unwrap();
        let listed = db.list_lead_questions("request-1").await.unwrap();
        assert_eq!(listed.len(), 2);
        assert!(
            listed
                .iter()
                .all(|item| item.status == LeadQuestionStatus::Asked)
        );
        let answered = db.answer_lead_question("q-1", "b").await.unwrap();
        assert_eq!(answered.status, LeadQuestionStatus::Answered);
        assert_eq!(answered.answer.as_deref(), Some("b"));
        assert!(matches!(
            db.answer_lead_question("q-1", "a").await,
            Err(Error::Validation(_))
        ));
        assert!(matches!(
            db.answer_lead_question("q-2", "not-an-option").await,
            Err(Error::Validation(_))
        ));
        assert!(matches!(
            db.answer_lead_question("missing", "a").await,
            Err(Error::NotFound)
        ));
        let listed = db.list_lead_questions("request-1").await.unwrap();
        let answered = listed
            .iter()
            .find(|item| item.question_id == "q-1")
            .unwrap();
        assert_eq!(answered.answer.as_deref(), Some("b"));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
