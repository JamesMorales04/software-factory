//! Append-only deterministic multi-stack fixture evaluation run persistence.

use super::*;

use crate::fixture_eval::FixtureMatrixReport;
use sqlx::Row;

const SELECT_COLUMNS: &str =
    "id,corpus_sha256,report_json,report_sha256,fixture_count,actor,created_at";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureEvalRunRecord {
    pub id: String,
    pub corpus_sha256: String,
    pub report: FixtureMatrixReport,
    pub report_sha256: String,
    pub fixture_count: u32,
    pub actor: String,
    pub created_at: String,
}

fn decode_row(row: &sqlx_sqlite::SqliteRow) -> Result<FixtureEvalRunRecord, Error> {
    let report_json: String = row.try_get("report_json")?;
    let report: FixtureMatrixReport = serde_json::from_str(&report_json)
        .map_err(|_| Error::Invalid("stored fixture evaluation report"))?;
    report
        .validate()
        .map_err(|error| Error::Validation(error.to_string()))?;
    Ok(FixtureEvalRunRecord {
        id: row.try_get("id")?,
        corpus_sha256: row.try_get("corpus_sha256")?,
        report,
        report_sha256: row.try_get("report_sha256")?,
        fixture_count: u32::try_from(row.try_get::<i64, _>("fixture_count")?)
            .map_err(|_| Error::Invalid("stored fixture evaluation count"))?,
        actor: row.try_get("actor")?,
        created_at: row.try_get("created_at")?,
    })
}

impl Database {
    pub async fn save_fixture_eval_run(
        &self,
        report: &FixtureMatrixReport,
        actor: &str,
    ) -> Result<FixtureEvalRunRecord, Error> {
        report
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        if report.run_id.trim().is_empty() || report.run_id.len() > 128 {
            return Err(Error::Invalid("fixture evaluation run id"));
        }
        if actor.trim().is_empty() || actor.len() > 128 || actor.chars().any(char::is_control) {
            return Err(Error::Invalid("fixture evaluation actor"));
        }
        let report_json = serde_json::to_string(report)
            .map_err(|_| Error::Invalid("fixture evaluation report encoding"))?;
        let report_sha256 = super::sha256_hex(report_json.as_bytes());
        let fixture_count = u32::try_from(report.fixtures.len())
            .map_err(|_| Error::Invalid("fixture evaluation fixture count"))?;
        let id = report.run_id.clone();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let existing = sqlx::query::query(&format!(
            "SELECT {SELECT_COLUMNS} FROM evaluation_fixture_runs WHERE id=?1"
        ))
        .bind(&id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let stored = decode_row(&row)?;
            transaction.commit().await?;
            if stored.report == *report
                && stored.corpus_sha256 == report.corpus_sha256
                && stored.report_sha256 == report_sha256
                && stored.actor == actor
            {
                return Ok(stored);
            }
            return Err(Error::Conflict(
                "fixture evaluation run id already exists with different content",
            ));
        }
        sqlx::query::query(&format!(
            "INSERT INTO evaluation_fixture_runs ({SELECT_COLUMNS})
             VALUES (?1,?2,?3,?4,?5,?6,?7)"
        ))
        .bind(&id)
        .bind(&report.corpus_sha256)
        .bind(&report_json)
        .bind(&report_sha256)
        .bind(i64::from(fixture_count))
        .bind(actor)
        .bind(&report.created_at)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(FixtureEvalRunRecord {
            id,
            corpus_sha256: report.corpus_sha256.clone(),
            report: report.clone(),
            report_sha256,
            fixture_count,
            actor: actor.to_owned(),
            created_at: report.created_at.clone(),
        })
    }

    pub async fn latest_fixture_eval_run(&self) -> Result<Option<FixtureEvalRunRecord>, Error> {
        let row = sqlx::query::query(&format!(
            "SELECT {SELECT_COLUMNS} FROM evaluation_fixture_runs
             ORDER BY rowid DESC LIMIT 1"
        ))
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(decode_row).transpose()
    }

    pub async fn fixture_eval_run(&self, id: &str) -> Result<FixtureEvalRunRecord, Error> {
        let row = sqlx::query::query(&format!(
            "SELECT {SELECT_COLUMNS} FROM evaluation_fixture_runs WHERE id=?1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        decode_row(&row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture_eval::run_fixture_matrix;
    use uuid::Uuid;

    #[tokio::test]
    async fn fixture_eval_runs_are_persisted_immutable_and_replay_exact_content() {
        let path =
            std::env::temp_dir().join(format!("factory-fixture-eval-{}.sqlite", Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        let report = run_fixture_matrix("run-db-1", "2026-12-23T00:00:00Z").unwrap();
        let saved = db
            .save_fixture_eval_run(&report, "local-owner")
            .await
            .unwrap();
        assert_eq!(saved.report, report);
        assert_eq!(saved.fixture_count, 5);
        assert_eq!(saved.report_sha256.len(), 64);
        let replay = db
            .save_fixture_eval_run(&report, "local-owner")
            .await
            .unwrap();
        assert_eq!(replay, saved);
        let mut conflicting = report.clone();
        conflicting.run_id = "run-db-1".into();
        let conflicting = conflicting.seal();
        let error = db
            .save_fixture_eval_run(&conflicting, "another-actor")
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)));
        let latest = db.latest_fixture_eval_run().await.unwrap().unwrap();
        assert_eq!(latest.id, "run-db-1");
        let tampered = sqlx::query::query(
            "UPDATE evaluation_fixture_runs SET report_json='{}' WHERE id='run-db-1'",
        )
        .execute(&db.pool)
        .await;
        assert!(tampered.is_err());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
