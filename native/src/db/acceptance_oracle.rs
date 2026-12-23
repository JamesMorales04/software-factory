use super::{Database, Error, record_event};
use crate::acceptance_oracle::{AcceptanceOracle, OracleSource};
use crate::lead::{QualityPolicy, SpecCheck};
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;

impl Database {
    /// Freeze one immutable acceptance oracle for an Action/base commit.
    /// Replaying the exact same oracle is idempotent; a different oracle for
    /// the same frozen identity is refused.
    pub async fn save_acceptance_oracle(
        &self,
        oracle: &AcceptanceOracle,
    ) -> Result<AcceptanceOracle, Error> {
        oracle
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        let checks_json = serde_json::to_string(&oracle.checks)
            .map_err(|_| Error::Invalid("acceptance oracle checks encoding"))?;
        let profile_json = serde_json::to_string(&oracle.quality_profile)
            .map_err(|_| Error::Invalid("acceptance oracle quality policy encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        if let Some(existing) =
            load_acceptance_oracle(&mut transaction, &oracle.action_id, &oracle.base_commit).await?
        {
            if existing.digest == oracle.digest && existing.checks == oracle.checks {
                transaction.commit().await?;
                return Ok(existing);
            }
            return Err(Error::Conflict(
                "an acceptance oracle is already frozen for this Action and base commit",
            ));
        }
        sqlx::query::query(
            "INSERT INTO acceptance_oracles
             (oracle_id,schema_version,action_id,project_id,campaign_id,request_id,base_commit,
              request_sha256,quality_policy_json,source,checks_json,digest,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        )
        .bind(&oracle.oracle_id)
        .bind(i64::from(oracle.schema_version))
        .bind(&oracle.action_id)
        .bind(&oracle.project_id)
        .bind(&oracle.campaign_id)
        .bind(&oracle.request_id)
        .bind(&oracle.base_commit)
        .bind(&oracle.request_sha256)
        .bind(&profile_json)
        .bind(oracle.source.as_str())
        .bind(&checks_json)
        .bind(&oracle.digest)
        .bind(&oracle.created_at)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &oracle.action_id,
            "quality.acceptance_oracle_frozen",
            &format!(
                "oracle_id={} digest={} source={}",
                oracle.oracle_id,
                oracle.digest,
                oracle.source.as_str()
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(oracle.clone())
    }

    pub async fn acceptance_oracle_for_action(
        &self,
        action_id: &str,
        base_commit: &str,
    ) -> Result<Option<AcceptanceOracle>, Error> {
        let mut connection = self.pool.acquire().await?;
        load_acceptance_oracle(&mut connection, action_id, base_commit).await
    }
}

pub(super) async fn load_acceptance_oracle(
    connection: &mut SqliteConnection,
    action_id: &str,
    base_commit: &str,
) -> Result<Option<AcceptanceOracle>, Error> {
    let row = sqlx::query::query(
        "SELECT oracle_id,schema_version,action_id,project_id,campaign_id,request_id,base_commit,
                request_sha256,quality_policy_json,source,checks_json,digest,created_at
         FROM acceptance_oracles WHERE action_id=?1 AND base_commit=?2",
    )
    .bind(action_id)
    .bind(base_commit)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let schema_version: i64 = row.try_get("schema_version")?;
    let profile_raw: String = row.try_get("quality_policy_json")?;
    let quality_profile: QualityPolicy = serde_json::from_str(&profile_raw)
        .map_err(|_| Error::Invalid("stored acceptance oracle quality policy"))?;
    let source_raw: String = row.try_get("source")?;
    let source = match source_raw.as_str() {
        "OWNER" => OracleSource::Owner,
        "INDEPENDENT_MODEL" => OracleSource::IndependentModel,
        "DETERMINISTIC" => OracleSource::Deterministic,
        _ => return Err(Error::Invalid("stored acceptance oracle source")),
    };
    let checks_json: String = row.try_get("checks_json")?;
    let checks: Vec<SpecCheck> = serde_json::from_str(&checks_json)
        .map_err(|_| Error::Invalid("stored acceptance oracle checks"))?;
    let oracle = AcceptanceOracle {
        schema_version: u32::try_from(schema_version)
            .map_err(|_| Error::Invalid("stored acceptance oracle schema"))?,
        oracle_id: row.try_get("oracle_id")?,
        action_id: row.try_get("action_id")?,
        project_id: row.try_get("project_id")?,
        campaign_id: row.try_get("campaign_id")?,
        request_id: row.try_get("request_id")?,
        base_commit: row.try_get("base_commit")?,
        request_sha256: row.try_get("request_sha256")?,
        quality_profile,
        source,
        checks,
        digest: row.try_get("digest")?,
        created_at: row.try_get("created_at")?,
    };
    oracle
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    Ok(Some(oracle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lead::SpecCheck;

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
    use chrono::Utc;

    async fn test_database() -> (Database, std::path::PathBuf) {
        let path =
            std::env::temp_dir().join(format!("factory-oracle-db-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,source_key,name,
                                  source_kind,default_branch)
             VALUES ('project-1','/tmp/repo',?1,?2,'local:/tmp/repo','oracle','local','main')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('action-1','project-1','objective','opencode','test/model','R0','HUMAN_REQUIRED',?1,?2)",
        )
        .bind("b".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        (db, path)
    }

    fn check(id: &str, kind: &str, command: &[&str], expect_exit: i32) -> SpecCheck {
        SpecCheck {
            id: id.into(),
            kind: kind.into(),
            tags: Vec::new(),
            description: format!("{id} check"),
            command: command.iter().map(|value| (*value).to_owned()).collect(),
            expect_exit,
            timeout_secs: 30,
            environment_plan_id: None,
            environment_spec_sha256: None,
        }
    }

    fn oracle() -> AcceptanceOracle {
        AcceptanceOracle::new(
            "action-1",
            "project-1",
            None,
            None,
            &"a".repeat(40),
            &"b".repeat(64),
            generic_quality(),
            OracleSource::Owner,
            vec![
                check("build", "build", &["cargo", "build"], 0),
                check("test", "test", &["cargo", "test"], 0),
                check(
                    "functional",
                    "functional",
                    &["cargo", "test", "acceptance"],
                    0,
                ),
                check("negative", "negative", &["cargo", "test", "rejects"], 1),
            ],
            "2026-12-21T00:00:00Z",
        )
        .unwrap()
    }

    #[tokio::test]
    async fn oracle_is_frozen_idempotently_and_reloaded_with_digest() {
        let (db, path) = test_database().await;
        let oracle = oracle();
        let saved = db.save_acceptance_oracle(&oracle).await.unwrap();
        assert_eq!(saved, oracle);
        let replay = db.save_acceptance_oracle(&oracle).await.unwrap();
        assert_eq!(replay, oracle);
        let loaded = db
            .acceptance_oracle_for_action("action-1", &"a".repeat(40))
            .await
            .unwrap()
            .expect("oracle");
        assert_eq!(loaded, oracle);
        loaded.verify_digest(&oracle.digest).unwrap();

        let mut checks = oracle.checks.clone();
        checks[0].command.push("--release".into());
        let conflicting = AcceptanceOracle::new(
            "action-1",
            "project-1",
            None,
            None,
            &"a".repeat(40),
            &"b".repeat(64),
            generic_quality(),
            OracleSource::Owner,
            checks,
            "2026-12-21T00:00:00Z",
        )
        .unwrap();
        assert!(matches!(
            db.save_acceptance_oracle(&conflicting).await,
            Err(Error::Conflict(_))
        ));
        let events: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT kind,detail FROM events WHERE subject_id='action-1' AND kind='quality.acceptance_oracle_frozen'",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(events[0].1.contains(&oracle.digest));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
