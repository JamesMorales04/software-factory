//! Append-only Planner plan-consistency review persistence.
//!
//! Records are immutable, digest-bound to the exact objective/plan/PlanSummary
//! snapshot and never delete or update. A later review appends a new row.

use super::*;

use crate::planning::consistency::{
    ConsistencyReviewStatus, PlanConsistencyReview, PlanConsistencyVerdict,
};
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;

const SELECT_COLUMNS: &str = "id,request_id,plan_revision,plan_sha256,objective_sha256,
    summary_digest,status,verdict,findings_json,blocking_count,summary,role,route_revision,
    provider,model,model_request_sha256,model_call_id,input_digest,created_at,content_digest";

fn decode_row(row: &sqlx_sqlite::SqliteRow) -> Result<PlanConsistencyReview, Error> {
    let status_raw: String = row.try_get("status")?;
    let status = ConsistencyReviewStatus::parse(&status_raw)
        .ok_or(Error::Invalid("stored consistency review status"))?;
    let verdict_raw: Option<String> = row.try_get("verdict")?;
    let verdict = match verdict_raw.as_deref() {
        Some(value) => Some(
            PlanConsistencyVerdict::parse(value)
                .ok_or(Error::Invalid("stored consistency review verdict"))?,
        ),
        None => None,
    };
    let findings_raw: String = row.try_get("findings_json")?;
    let findings: Vec<crate::planning::consistency::PlanConsistencyFinding> =
        serde_json::from_str(&findings_raw)
            .map_err(|_| Error::Invalid("stored consistency review findings"))?;
    let blocking_count = u32::try_from(row.try_get::<i64, _>("blocking_count")?)
        .map_err(|_| Error::Invalid("stored consistency review blocking count"))?;
    let record = PlanConsistencyReview {
        schema_version: crate::planning::consistency::PLAN_CONSISTENCY_SCHEMA_VERSION,
        id: row.try_get("id")?,
        request_id: row.try_get("request_id")?,
        plan_revision: u32::try_from(row.try_get::<i64, _>("plan_revision")?)
            .map_err(|_| Error::Invalid("stored consistency review revision"))?,
        plan_sha256: row.try_get("plan_sha256")?,
        objective_sha256: row.try_get("objective_sha256")?,
        summary_digest: row.try_get("summary_digest")?,
        status,
        verdict,
        findings,
        blocking_count,
        summary: row.try_get("summary")?,
        role: row.try_get("role")?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("stored consistency review route revision"))?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        model_request_sha256: row.try_get("model_request_sha256")?,
        model_call_id: row.try_get("model_call_id")?,
        input_digest: row.try_get("input_digest")?,
        created_at: row.try_get("created_at")?,
        digest: row.try_get("content_digest")?,
    };
    record.validate().map_err(Error::Validation)?;
    Ok(record)
}

impl Database {
    /// Append one immutable consistency review. Repeating the exact same
    /// record id is idempotent only when content and digest match.
    pub async fn save_plan_consistency_review(
        &self,
        review: &PlanConsistencyReview,
    ) -> Result<PlanConsistencyReview, Error> {
        review.validate().map_err(Error::Validation)?;
        let findings_json = serde_json::to_string(&review.findings)
            .map_err(|_| Error::Invalid("consistency review findings encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let existing = sqlx::query::query(&format!(
            "SELECT {SELECT_COLUMNS} FROM plan_consistency_reviews WHERE id=?1"
        ))
        .bind(&review.id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some(row) = existing {
            let stored = decode_row(&row)?;
            transaction.commit().await?;
            if stored == *review {
                return Ok(stored);
            }
            return Err(Error::Conflict(
                "plan consistency review id already exists with different content",
            ));
        }
        let request: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM intake_requests WHERE id=?1")
                .bind(&review.request_id)
                .fetch_optional(&mut *transaction)
                .await?;
        if request.is_none() {
            return Err(Error::NotFound);
        }
        sqlx::query::query(&format!(
            "INSERT INTO plan_consistency_reviews ({SELECT_COLUMNS})
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)"
        ))
        .bind(&review.id)
        .bind(&review.request_id)
        .bind(i64::from(review.plan_revision))
        .bind(&review.plan_sha256)
        .bind(&review.objective_sha256)
        .bind(review.summary_digest.as_deref())
        .bind(review.status.as_str())
        .bind(review.verdict.map(PlanConsistencyVerdict::as_str))
        .bind(&findings_json)
        .bind(i64::from(review.blocking_count))
        .bind(&review.summary)
        .bind(&review.role)
        .bind(i64::from(review.route_revision))
        .bind(&review.provider)
        .bind(&review.model)
        .bind(&review.model_request_sha256)
        .bind(&review.model_call_id)
        .bind(&review.input_digest)
        .bind(&review.created_at)
        .bind(&review.digest)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &review.request_id,
            "plan.consistency_reviewed",
            &format!(
                "review_id={} plan_revision={} plan_sha256={} status={} verdict={} blocking={} digest={} role={} route_revision={} provider={} model={}",
                review.id,
                review.plan_revision,
                review.plan_sha256,
                review.status.as_str(),
                review.verdict.map(PlanConsistencyVerdict::as_str).unwrap_or("NONE"),
                review.blocking_count,
                review.digest,
                review.role,
                review.route_revision,
                review.provider,
                review.model
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(review.clone())
    }

    pub async fn latest_plan_consistency_review(
        &self,
        request_id: &str,
    ) -> Result<Option<PlanConsistencyReview>, Error> {
        let mut connection = self.pool.acquire().await?;
        latest_in(&mut connection, request_id).await
    }

    pub async fn plan_consistency_reviews(
        &self,
        request_id: &str,
    ) -> Result<Vec<PlanConsistencyReview>, Error> {
        let mut connection = self.pool.acquire().await?;
        let rows = sqlx::query::query(&format!(
            "SELECT {SELECT_COLUMNS} FROM plan_consistency_reviews
             WHERE request_id=?1 ORDER BY rowid"
        ))
        .bind(request_id)
        .fetch_all(&mut *connection)
        .await?;
        rows.iter().map(decode_row).collect()
    }
}

async fn latest_in(
    connection: &mut SqliteConnection,
    request_id: &str,
) -> Result<Option<PlanConsistencyReview>, Error> {
    let row = sqlx::query::query(&format!(
        "SELECT {SELECT_COLUMNS} FROM plan_consistency_reviews
         WHERE request_id=?1 ORDER BY rowid DESC LIMIT 1"
    ))
    .bind(request_id)
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(decode_row).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::consistency::{
        ConsistencyFindingCategory, ConsistencyFindingSeverity, PLAN_CONSISTENCY_SCHEMA_VERSION,
        PlanConsistencyFinding, consistency_input_digest,
    };
    use uuid::Uuid;

    async fn fixture(label: &str) -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!(
            "factory-consistency-{label}-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let now = "2026-12-23T00:00:00Z";
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity,default_branch)
             VALUES ('project','/tmp/repo',?1,?2,'','main')",
        )
        .bind("a".repeat(40))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES ('profile',1,?1,?2,?2)",
        )
        .bind("b".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at)
             VALUES ('profile-rev-1','profile',1,'{}',?1,'test',?2)",
        )
        .bind("b".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES ('delegation','principal','audit','project',1,?1,'{}',?2)",
        )
        .bind("c".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
                                 objective_sha256,created_at)
             VALUES ('action','project','objective','fixture','model','R0','PENDING',?1,?2)",
        )
        .bind("d".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,created_at,updated_at)
             VALUES ('lead-1','project','action','delegation','objective',?1,?2,'SUBMITTED',?3,?3)",
        )
        .bind("e".repeat(64))
        .bind("f".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES ('request-1','project','objective','AUTONOMOUS','profile','profile-rev-1',1,
                     ?1,'Fixture','action','delegation','lead-1','{}',?2,'idem-1',?3,?3)",
        )
        .bind("1".repeat(64))
        .bind("2".repeat(64))
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        (path, db)
    }

    fn review(id: &str, blocking: bool) -> PlanConsistencyReview {
        let findings = if blocking {
            vec![PlanConsistencyFinding {
                id: "F-1".into(),
                severity: ConsistencyFindingSeverity::Blocking,
                category: ConsistencyFindingCategory::SummaryMismatch,
                message: "the summary omits the verified negative case".into(),
                evidence_refs: vec!["plan-summary:verification".into()],
            }]
        } else {
            Vec::new()
        };
        PlanConsistencyReview {
            schema_version: PLAN_CONSISTENCY_SCHEMA_VERSION,
            id: id.into(),
            request_id: "request-1".into(),
            plan_revision: 1,
            plan_sha256: "a".repeat(64),
            objective_sha256: "b".repeat(64),
            summary_digest: Some("c".repeat(64)),
            status: ConsistencyReviewStatus::Completed,
            verdict: Some(if blocking {
                PlanConsistencyVerdict::ChangesRequired
            } else {
                PlanConsistencyVerdict::Consistent
            }),
            findings,
            blocking_count: u32::from(blocking),
            summary: "reviewed the exact objective, PlanSummary and PLAN".into(),
            role: "planner".into(),
            route_revision: 3,
            provider: "fixture".into(),
            model: "planner-model".into(),
            model_request_sha256: "d".repeat(64),
            model_call_id: "call-1".into(),
            input_digest: consistency_input_digest(
                "request-1",
                1,
                &"a".repeat(64),
                Some(&"c".repeat(64)),
                &"b".repeat(64),
                &"e".repeat(64),
            ),
            created_at: "2026-12-23T00:00:00Z".into(),
            digest: String::new(),
        }
        .seal()
    }

    #[tokio::test]
    async fn reviews_are_append_only_ordered_and_idempotent_by_exact_content() {
        let (path, db) = fixture("append").await;
        let first = db
            .save_plan_consistency_review(&review("review-1", false))
            .await
            .unwrap();
        assert_eq!(first.digest.len(), 64);
        let replay = db
            .save_plan_consistency_review(&review("review-1", false))
            .await
            .unwrap();
        assert_eq!(replay, first);
        let mut conflicting = review("review-1", true);
        conflicting.id = "review-1".into();
        let error = db
            .save_plan_consistency_review(&conflicting)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)));
        let second = db
            .save_plan_consistency_review(&review("review-2", true))
            .await
            .unwrap();
        let latest = db
            .latest_plan_consistency_review("request-1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(latest.id, "review-2");
        assert!(latest.blocks_auto_approval());
        assert_eq!(second.blocking_count, 1);
        let all = db.plan_consistency_reviews("request-1").await.unwrap();
        assert_eq!(
            all.iter()
                .map(|review| review.id.as_str())
                .collect::<Vec<_>>(),
            vec!["review-1", "review-2"]
        );
        let tampered = sqlx::query::query(
            "UPDATE plan_consistency_reviews SET summary='tampered' WHERE id='review-1'",
        )
        .execute(&db.pool)
        .await;
        assert!(tampered.is_err());
        let deleted =
            sqlx::query::query("DELETE FROM plan_consistency_reviews WHERE id='review-1'")
                .execute(&db.pool)
                .await;
        assert!(deleted.is_err());
        let event_count: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM events WHERE kind='plan.consistency_reviewed'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(event_count.0, 2);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
