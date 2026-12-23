//! Durable minimal autonomy exceptions.
//!
//! This module persists policy exceptions that require an explicit human
//! decision. Models may propose an effect/parameters draft, but no model,
//! timeout or automatic path approves it. Creation always records `PENDING`;
//! approving or denying is bound to the exact canonical draft digest and is
//! one-way from `PENDING`.
//!
//! Required schema (reserved migration `0115`):
//!
//! ```sql
//! CREATE TABLE IF NOT EXISTS autonomy_exceptions (
//!   id TEXT PRIMARY KEY,
//!   project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
//!   request_id TEXT REFERENCES lead_requests(id) ON DELETE RESTRICT,
//!   kind TEXT NOT NULL CHECK (kind IN (
//!     'RESERVED_ACTION','EXTERNAL_EFFECT','OVER_BUDGET',
//!     'AMBIGUITY','POLICY_OUTSIDE_ENVELOPE')),
//!   status TEXT NOT NULL CHECK (status IN (
//!     'PENDING','APPROVED','DENIED','EXPIRED','CANCELLED')),
//!   draft_json TEXT NOT NULL,
//!   draft_digest TEXT NOT NULL
//!     CHECK (length(draft_digest)=64 AND draft_digest NOT GLOB '*[^0-9a-f]*'),
//!   rationale TEXT NOT NULL CHECK (length(trim(rationale)) > 0),
//!   created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
//!   idempotency_key TEXT NOT NULL UNIQUE
//!     CHECK (length(trim(idempotency_key)) > 0),
//!   created_at TEXT NOT NULL,
//!   decided_by TEXT,
//!   decided_at TEXT,
//!   decision_reason TEXT,
//!   expires_at TEXT,
//!   CHECK (
//!     (status='PENDING' AND decided_by IS NULL AND decided_at IS NULL
//!       AND decision_reason IS NULL)
//!     OR (status IN ('APPROVED','DENIED') AND decided_by IS NOT NULL
//!       AND decided_at IS NOT NULL AND decision_reason IS NOT NULL)
//!     OR (status IN ('EXPIRED','CANCELLED') AND decided_by IS NULL
//!       AND decided_at IS NULL AND decision_reason IS NULL)
//!   )
//! );
//! CREATE INDEX IF NOT EXISTS autonomy_exceptions_project_idx
//!   ON autonomy_exceptions(project_id, created_at DESC, id);
//! CREATE INDEX IF NOT EXISTS autonomy_exceptions_status_idx
//!   ON autonomy_exceptions(project_id, status, created_at DESC);
//! CREATE INDEX IF NOT EXISTS autonomy_exceptions_request_idx
//!   ON autonomy_exceptions(request_id) WHERE request_id IS NOT NULL;
//! CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_identity
//! BEFORE UPDATE ON autonomy_exceptions
//! WHEN OLD.id<>NEW.id OR OLD.project_id<>NEW.project_id
//!   OR OLD.request_id IS NOT NEW.request_id OR OLD.kind<>NEW.kind
//!   OR OLD.draft_json<>NEW.draft_json OR OLD.draft_digest<>NEW.draft_digest
//!   OR OLD.rationale<>NEW.rationale OR OLD.created_by<>NEW.created_by
//!   OR OLD.idempotency_key<>NEW.idempotency_key
//!   OR OLD.created_at<>NEW.created_at OR OLD.expires_at IS NOT NEW.expires_at
//! BEGIN SELECT RAISE(ABORT, 'autonomy exception content is immutable'); END;
//! CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_delete
//! BEFORE DELETE ON autonomy_exceptions
//! BEGIN SELECT RAISE(ABORT, 'autonomy exceptions are never deleted'); END;
//! ```

use super::*;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::autonomy_exception::{
    AutonomyException, AutonomyExceptionDecision, AutonomyExceptionError, AutonomyExceptionKind,
    AutonomyExceptionStatus, PolicyDraft,
};

const AUTONOMY_EXCEPTION_LIST_LIMIT: i64 = 500;

#[derive(Debug, Clone)]
pub struct NewAutonomyException<'a> {
    pub project_id: &'a str,
    pub request_id: Option<&'a str>,
    pub kind: AutonomyExceptionKind,
    pub draft: &'a PolicyDraft,
    pub rationale: &'a str,
    pub created_by: &'a str,
    pub idempotency_key: &'a str,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct DecideAutonomyException<'a> {
    pub exception_id: &'a str,
    pub expected_digest: &'a str,
    pub decision: AutonomyExceptionDecision,
    pub actor: &'a str,
    pub reason: &'a str,
}

impl Database {
    /// Create one `PENDING` exception idempotently. Replaying the same
    /// idempotency key with the same draft/context returns the stored record;
    /// a conflicting replay fails closed. No automatic approval occurs.
    pub async fn create_autonomy_exception(
        &self,
        input: NewAutonomyException<'_>,
    ) -> Result<(AutonomyException, bool), Error> {
        if input.project_id.trim().is_empty()
            || input.project_id.len() > 128
            || input
                .request_id
                .is_some_and(|id| id.trim().is_empty() || id.len() > 200)
            || input.rationale.trim().is_empty()
            || input.rationale.len() > 2_000
            || input.created_by.trim().is_empty()
            || input.created_by.len() > 200
            || input.idempotency_key.trim().is_empty()
            || input.idempotency_key.len() > 256
        {
            return Err(Error::Invalid("autonomy exception input"));
        }
        let now = Utc::now();
        let id = Uuid::new_v4().to_string();
        let record = AutonomyException::new(
            id,
            input.project_id,
            input.request_id.map(str::to_owned),
            input.kind,
            input.draft.clone(),
            input.rationale,
            input.created_by,
            input.idempotency_key,
            now,
            input.expires_at,
        )
        .map_err(map_domain_error)?;
        let draft_json = serde_json::to_string(&record.draft)
            .map_err(|_| Error::Invalid("autonomy exception draft encoding"))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        if let Some(existing) =
            load_exception_by_idempotency(&mut transaction, input.idempotency_key).await?
        {
            let same_expiry = match (existing.expires_at.as_deref(), input.expires_at) {
                (None, None) => true,
                (Some(stored), Some(expected)) => DateTime::parse_from_rfc3339(stored)
                    .map(|value| value.with_timezone(&Utc) == expected)
                    .unwrap_or(false),
                _ => false,
            };
            if existing.project_id == input.project_id
                && existing.request_id.as_deref() == input.request_id
                && existing.kind == input.kind
                && existing.draft == *input.draft
                && existing.draft_digest == record.draft_digest
                && existing.rationale == input.rationale
                && existing.created_by == input.created_by
                && same_expiry
            {
                transaction.commit().await?;
                return Ok((existing, false));
            }
            return Err(Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_IDEMPOTENCY_CONFLICT",
                message: "the autonomy exception idempotency key was used with different content"
                    .into(),
            });
        }
        let project: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM projects WHERE id=?1")
                .bind(input.project_id)
                .fetch_optional(&mut *transaction)
                .await?;
        if project.is_none() {
            return Err(Error::NotFound);
        }
        sqlx::query::query(
            "INSERT INTO autonomy_exceptions
             (id,project_id,request_id,kind,status,draft_json,draft_digest,rationale,
              created_by,idempotency_key,created_at,decided_by,decided_at,decision_reason,expires_at)
             VALUES (?1,?2,?3,?4,'PENDING',?5,?6,?7,?8,?9,?10,NULL,NULL,NULL,?11)",
        )
        .bind(&record.id)
        .bind(&record.project_id)
        .bind(record.request_id.as_deref())
        .bind(record.kind.as_str())
        .bind(&draft_json)
        .bind(&record.draft_digest)
        .bind(&record.rationale)
        .bind(&record.created_by)
        .bind(&record.idempotency_key)
        .bind(&record.created_at)
        .bind(record.expires_at.as_deref())
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &record.id,
            "autonomy.exception_requested",
            &format!(
                "id={} project={} request={} kind={} status=PENDING digest={}",
                record.id,
                record.project_id,
                record.request_id.as_deref().unwrap_or("project"),
                record.kind.as_str(),
                record.draft_digest
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok((record, true))
    }

    pub async fn autonomy_exception(&self, id: &str) -> Result<AutonomyException, Error> {
        let mut connection = self.pool.acquire().await?;
        load_exception(&mut connection, id).await
    }

    pub async fn autonomy_exceptions(
        &self,
        project_id: &str,
        status: Option<AutonomyExceptionStatus>,
    ) -> Result<Vec<AutonomyException>, Error> {
        if project_id.trim().is_empty() || project_id.len() > 128 {
            return Err(Error::Invalid("autonomy exception project"));
        }
        let mut connection = self.pool.acquire().await?;
        let rows = match status {
            Some(status) => {
                sqlx::query::query(
                    "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,
                            rationale,created_by,idempotency_key,created_at,decided_by,
                            decided_at,decision_reason,expires_at
                     FROM autonomy_exceptions
                     WHERE project_id=?1 AND status=?2
                     ORDER BY created_at DESC,id DESC LIMIT ?3",
                )
                .bind(project_id)
                .bind(status.as_str())
                .bind(AUTONOMY_EXCEPTION_LIST_LIMIT)
                .fetch_all(&mut *connection)
                .await?
            }
            None => {
                sqlx::query::query(
                    "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,
                            rationale,created_by,idempotency_key,created_at,decided_by,
                            decided_at,decision_reason,expires_at
                     FROM autonomy_exceptions
                     WHERE project_id=?1
                     ORDER BY created_at DESC,id DESC LIMIT ?2",
                )
                .bind(project_id)
                .bind(AUTONOMY_EXCEPTION_LIST_LIMIT)
                .fetch_all(&mut *connection)
                .await?
            }
        };
        rows.iter().map(decode_exception_row).collect()
    }

    /// Operator listing across projects and/or statuses, bounded. Newest first.
    pub async fn all_autonomy_exceptions(
        &self,
        project_id: Option<&str>,
        status: Option<AutonomyExceptionStatus>,
    ) -> Result<Vec<AutonomyException>, Error> {
        let mut connection = self.pool.acquire().await?;
        let rows = sqlx::query::query(
            "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,
                    rationale,created_by,idempotency_key,created_at,decided_by,
                    decided_at,decision_reason,expires_at
             FROM autonomy_exceptions
             WHERE (?1 IS NULL OR project_id=?1)
               AND (?2 IS NULL OR status=?2)
             ORDER BY created_at DESC,id DESC LIMIT ?3",
        )
        .bind(project_id)
        .bind(status.map(AutonomyExceptionStatus::as_str))
        .bind(AUTONOMY_EXCEPTION_LIST_LIMIT)
        .fetch_all(&mut *connection)
        .await?;
        rows.iter().map(decode_exception_row).collect()
    }

    /// Exceptions bound to one lead request, newest first.
    pub async fn autonomy_exceptions_for_request(
        &self,
        request_id: &str,
    ) -> Result<Vec<AutonomyException>, Error> {
        let mut connection = self.pool.acquire().await?;
        let rows = sqlx::query::query(
            "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,
                    rationale,created_by,idempotency_key,created_at,decided_by,
                    decided_at,decision_reason,expires_at
             FROM autonomy_exceptions
             WHERE request_id=?1
             ORDER BY created_at DESC,id DESC LIMIT ?2",
        )
        .bind(request_id)
        .bind(AUTONOMY_EXCEPTION_LIST_LIMIT)
        .fetch_all(&mut *connection)
        .await?;
        rows.iter().map(decode_exception_row).collect()
    }

    /// Persist the `PENDING` -> `EXPIRED` transition for every due exception.
    /// Approved/denied/terminal records are never changed.
    pub async fn expire_due_autonomy_exceptions(&self, now: DateTime<Utc>) -> Result<u64, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let rows = sqlx::query::query(
            "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,
                    rationale,created_by,idempotency_key,created_at,decided_by,
                    decided_at,decision_reason,expires_at
             FROM autonomy_exceptions
             WHERE status='PENDING' AND expires_at IS NOT NULL
             LIMIT ?1",
        )
        .bind(AUTONOMY_EXCEPTION_LIST_LIMIT)
        .fetch_all(&mut *transaction)
        .await?;
        let mut expired = 0u64;
        for row in &rows {
            let record = decode_exception_row(row)?;
            if !record.is_expired(now).map_err(map_domain_error)? {
                continue;
            }
            let changed = sqlx::query::query(
                "UPDATE autonomy_exceptions SET status='EXPIRED'
                 WHERE id=?1 AND status='PENDING'",
            )
            .bind(&record.id)
            .execute(&mut *transaction)
            .await?
            .rows_affected();
            if changed == 1 {
                record_event(
                    &mut transaction,
                    &record.id,
                    "autonomy.exception_decided",
                    &format!(
                        "id={} project={} request={} status=EXPIRED actor=core:autonomy-expiry digest={}",
                        record.id,
                        record.project_id,
                        record.request_id.as_deref().unwrap_or("project"),
                        record.draft_digest
                    ),
                )
                .await?;
            }
            expired = expired.saturating_add(changed);
        }
        transaction.commit().await?;
        Ok(expired)
    }

    /// Approve or deny a `PENDING` exception bound to the exact draft digest.
    /// Exact replay of the same decision is idempotent; any other transition
    /// fails closed. Expired pending exceptions are persisted as `EXPIRED`
    /// instead of being decided.
    pub async fn decide_autonomy_exception(
        &self,
        input: DecideAutonomyException<'_>,
    ) -> Result<AutonomyException, Error> {
        if input.exception_id.trim().is_empty()
            || input.expected_digest.len() != 64
            || input.actor.trim().is_empty()
            || input.actor.len() > 200
            || input.reason.trim().is_empty()
            || input.reason.len() > 2_000
        {
            return Err(Error::Invalid("autonomy exception decision input"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let mut record = load_exception(&mut transaction, input.exception_id).await?;
        if input.expected_digest != record.draft_digest
            || input.expected_digest != record.draft.digest()
        {
            return Err(Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_DIGEST_MISMATCH",
                message: "the decision does not match the exact canonical effect/parameters digest"
                    .into(),
            });
        }
        let now = Utc::now();
        if record.status == AutonomyExceptionStatus::Pending
            && record.is_expired(now).map_err(map_domain_error)?
        {
            sqlx::query::query(
                "UPDATE autonomy_exceptions SET status='EXPIRED'
                 WHERE id=?1 AND status='PENDING'",
            )
            .bind(&record.id)
            .execute(&mut *transaction)
            .await?;
            record_event(
                &mut transaction,
                &record.id,
                "autonomy.exception_decided",
                &format!(
                    "id={} project={} request={} status=EXPIRED actor=core:autonomy-expiry digest={}",
                    record.id,
                    record.project_id,
                    record.request_id.as_deref().unwrap_or("project"),
                    record.draft_digest
                ),
            )
            .await?;
            transaction.commit().await?;
            return Err(Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_EXPIRED",
                message: "the autonomy exception expired before a decision".into(),
            });
        }
        if record.status != AutonomyExceptionStatus::Pending {
            if record.status == input.decision.status()
                && record.decided_by.as_deref() == Some(input.actor)
                && record.decision_reason.as_deref() == Some(input.reason)
            {
                transaction.commit().await?;
                return Ok(record);
            }
            if record.status == AutonomyExceptionStatus::Expired {
                return Err(Error::IntakeConflict {
                    code: "AUTONOMY_EXCEPTION_EXPIRED",
                    message: "the autonomy exception expired before a decision".into(),
                });
            }
            return Err(Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_ALREADY_DECIDED",
                message: format!(
                    "the autonomy exception is already {}",
                    record.status.as_str()
                ),
            });
        }
        if let Err(error) = record.decide(
            input.expected_digest,
            input.decision,
            input.actor,
            input.reason,
            now,
        ) {
            if error == AutonomyExceptionError::Expired {
                sqlx::query::query(
                    "UPDATE autonomy_exceptions SET status='EXPIRED'
                     WHERE id=?1 AND status='PENDING'",
                )
                .bind(&record.id)
                .execute(&mut *transaction)
                .await?;
                transaction.commit().await?;
                return Err(Error::IntakeConflict {
                    code: "AUTONOMY_EXCEPTION_EXPIRED",
                    message: "the autonomy exception expired before a decision".into(),
                });
            }
            return Err(map_decision_error(error));
        }
        let changed = sqlx::query::query(
            "UPDATE autonomy_exceptions
             SET status=?1,decided_by=?2,decided_at=?3,decision_reason=?4
             WHERE id=?5 AND status='PENDING'",
        )
        .bind(record.status.as_str())
        .bind(record.decided_by.as_deref())
        .bind(record.decided_at.as_deref())
        .bind(record.decision_reason.as_deref())
        .bind(&record.id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_ALREADY_DECIDED",
                message: "the autonomy exception was decided concurrently".into(),
            });
        }
        record_event(
            &mut transaction,
            &record.id,
            "autonomy.exception_decided",
            &format!(
                "id={} project={} request={} status={} actor={} digest={}",
                record.id,
                record.project_id,
                record.request_id.as_deref().unwrap_or("project"),
                record.status.as_str(),
                record.decided_by.as_deref().unwrap_or("unknown"),
                record.draft_digest
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(record)
    }
}

fn map_domain_error(error: AutonomyExceptionError) -> Error {
    match error {
        AutonomyExceptionError::DigestMismatch => Error::Invalid("autonomy exception digest"),
        AutonomyExceptionError::Expired => Error::Invalid("autonomy exception expired"),
        AutonomyExceptionError::Invalid(_) | AutonomyExceptionError::InvalidTransition { .. } => {
            Error::Invalid("autonomy exception input")
        }
    }
}

fn map_decision_error(error: AutonomyExceptionError) -> Error {
    match error {
        AutonomyExceptionError::DigestMismatch => Error::IntakeConflict {
            code: "AUTONOMY_EXCEPTION_DIGEST_MISMATCH",
            message: "the decision does not match the canonical draft digest".into(),
        },
        AutonomyExceptionError::Expired => Error::IntakeConflict {
            code: "AUTONOMY_EXCEPTION_EXPIRED",
            message: "the autonomy exception expired before a decision".into(),
        },
        AutonomyExceptionError::InvalidTransition { .. } => Error::IntakeConflict {
            code: "AUTONOMY_EXCEPTION_ALREADY_DECIDED",
            message: "only a pending autonomy exception can be decided".into(),
        },
        AutonomyExceptionError::Invalid(_) => Error::Invalid("autonomy exception decision input"),
    }
}

async fn load_exception(
    connection: &mut sqlx_sqlite::SqliteConnection,
    id: &str,
) -> Result<AutonomyException, Error> {
    let row = sqlx::query::query(
        "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,rationale,
                created_by,idempotency_key,created_at,decided_by,decided_at,
                decision_reason,expires_at
         FROM autonomy_exceptions WHERE id=?1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::NotFound)?;
    decode_exception_row(&row)
}

async fn load_exception_by_idempotency(
    connection: &mut sqlx_sqlite::SqliteConnection,
    idempotency_key: &str,
) -> Result<Option<AutonomyException>, Error> {
    let row = sqlx::query::query(
        "SELECT id,project_id,request_id,kind,status,draft_json,draft_digest,rationale,
                created_by,idempotency_key,created_at,decided_by,decided_at,
                decision_reason,expires_at
         FROM autonomy_exceptions WHERE idempotency_key=?1",
    )
    .bind(idempotency_key)
    .fetch_optional(&mut *connection)
    .await?;
    row.map(|row| decode_exception_row(&row)).transpose()
}

fn decode_exception_row(row: &sqlx_sqlite::SqliteRow) -> Result<AutonomyException, Error> {
    use sqlx::Row;
    let kind_raw: String = row.try_get("kind")?;
    let status_raw: String = row.try_get("status")?;
    let draft_raw: String = row.try_get("draft_json")?;
    let kind = AutonomyExceptionKind::parse(&kind_raw).map_err(map_domain_error)?;
    let status = AutonomyExceptionStatus::parse(&status_raw).map_err(map_domain_error)?;
    let draft: PolicyDraft = serde_json::from_str(&draft_raw)
        .map_err(|_| Error::Invalid("stored autonomy exception draft"))?;
    let record = AutonomyException {
        id: row.try_get("id")?,
        project_id: row.try_get("project_id")?,
        request_id: row.try_get("request_id")?,
        kind,
        status,
        draft,
        draft_digest: row.try_get("draft_digest")?,
        rationale: row.try_get("rationale")?,
        created_by: row.try_get("created_by")?,
        idempotency_key: row.try_get("idempotency_key")?,
        created_at: row.try_get("created_at")?,
        decided_by: row.try_get("decided_by")?,
        decided_at: row.try_get("decided_at")?,
        decision_reason: row.try_get("decision_reason")?,
        expires_at: row.try_get("expires_at")?,
    };
    record.validate().map_err(map_domain_error)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autonomy_exception::PolicyDraft;
    use crate::lead::RiskClass;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS autonomy_exceptions (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE RESTRICT,
  request_id TEXT REFERENCES lead_requests(id) ON DELETE RESTRICT,
  kind TEXT NOT NULL CHECK (kind IN (
    'RESERVED_ACTION','EXTERNAL_EFFECT','OVER_BUDGET',
    'AMBIGUITY','POLICY_OUTSIDE_ENVELOPE')),
  status TEXT NOT NULL CHECK (status IN (
    'PENDING','APPROVED','DENIED','EXPIRED','CANCELLED')),
  draft_json TEXT NOT NULL,
  draft_digest TEXT NOT NULL
    CHECK (length(draft_digest)=64 AND draft_digest NOT GLOB '*[^0-9a-f]*'),
  rationale TEXT NOT NULL CHECK (length(trim(rationale)) > 0),
  created_by TEXT NOT NULL CHECK (length(trim(created_by)) > 0),
  idempotency_key TEXT NOT NULL UNIQUE CHECK (length(trim(idempotency_key)) > 0),
  created_at TEXT NOT NULL,
  decided_by TEXT,
  decided_at TEXT,
  decision_reason TEXT,
  expires_at TEXT,
  CHECK (
    (status='PENDING' AND decided_by IS NULL AND decided_at IS NULL
      AND decision_reason IS NULL)
    OR (status IN ('APPROVED','DENIED') AND decided_by IS NOT NULL
      AND decided_at IS NOT NULL AND decision_reason IS NOT NULL)
    OR (status IN ('EXPIRED','CANCELLED') AND decided_by IS NULL
      AND decided_at IS NULL AND decision_reason IS NULL)
  )
);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_project_idx
  ON autonomy_exceptions(project_id, created_at DESC, id);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_status_idx
  ON autonomy_exceptions(project_id, status, created_at DESC);
CREATE INDEX IF NOT EXISTS autonomy_exceptions_request_idx
  ON autonomy_exceptions(request_id) WHERE request_id IS NOT NULL;
CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_identity
BEFORE UPDATE ON autonomy_exceptions
WHEN OLD.id<>NEW.id OR OLD.project_id<>NEW.project_id
  OR OLD.request_id IS NOT NEW.request_id OR OLD.kind<>NEW.kind
  OR OLD.draft_json<>NEW.draft_json OR OLD.draft_digest<>NEW.draft_digest
  OR OLD.rationale<>NEW.rationale OR OLD.created_by<>NEW.created_by
  OR OLD.idempotency_key<>NEW.idempotency_key
  OR OLD.created_at<>NEW.created_at OR OLD.expires_at IS NOT NEW.expires_at
BEGIN SELECT RAISE(ABORT, 'autonomy exception content is immutable'); END;
CREATE TRIGGER IF NOT EXISTS autonomy_exceptions_immutable_delete
BEFORE DELETE ON autonomy_exceptions
BEGIN SELECT RAISE(ABORT, 'autonomy exceptions are never deleted'); END;
"#;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()))
    }

    fn draft(effect: &str) -> PolicyDraft {
        PolicyDraft {
            project_id: "project".into(),
            effect: effect.into(),
            parameters: BTreeMap::from([("path".into(), "src/lib.rs".into())]),
            external: false,
            risk_class: RiskClass::R1,
            estimated_cost_micros: Some(10),
            budget_used_micros: Some(0),
        }
    }

    async fn fixture() -> (PathBuf, Database) {
        let path = temp_path("factory-autonomy-exception");
        let db = Database::open(&path).await.unwrap();
        sqlx::raw_sql::raw_sql(SCHEMA)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity,default_branch)
             VALUES ('project','/fixture',?1,'2026-12-22T00:00:00Z','fixture','main')",
        )
        .bind("a".repeat(40))
        .execute(&db.pool)
        .await
        .unwrap();
        (path, db)
    }

    #[tokio::test]
    async fn exception_creation_is_pending_idempotent_and_never_autoapproved() {
        let (path, db) = fixture().await;
        let draft_content = draft("merge");
        let digest = draft_content.digest();
        let expires_at = Utc::now() + chrono::Duration::hours(1);
        let input = NewAutonomyException {
            project_id: "project",
            request_id: None,
            kind: AutonomyExceptionKind::ReservedAction,
            draft: &draft_content,
            rationale: "merge is reserved",
            created_by: "operator-token",
            idempotency_key: "exception-idem",
            expires_at: Some(expires_at),
        };
        let (created, was_created) = db.create_autonomy_exception(input).await.unwrap();
        assert!(was_created);
        assert_eq!(created.status, AutonomyExceptionStatus::Pending);
        assert_eq!(created.draft_digest, digest);
        assert!(created.decided_by.is_none());

        let (replayed, was_created) = db
            .create_autonomy_exception(NewAutonomyException {
                project_id: "project",
                request_id: None,
                kind: AutonomyExceptionKind::ReservedAction,
                draft: &draft_content,
                rationale: "merge is reserved",
                created_by: "operator-token",
                idempotency_key: "exception-idem",
                expires_at: Some(expires_at),
            })
            .await
            .unwrap();
        assert!(!was_created);
        assert_eq!(replayed.id, created.id);

        let conflicting = db
            .create_autonomy_exception(NewAutonomyException {
                project_id: "project",
                request_id: None,
                kind: AutonomyExceptionKind::ReservedAction,
                draft: &draft("deploy"),
                rationale: "different",
                created_by: "operator-token",
                idempotency_key: "exception-idem",
                expires_at: Some(expires_at),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            conflicting,
            Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_IDEMPOTENCY_CONFLICT",
                ..
            }
        ));

        let loaded = db.autonomy_exception(&created.id).await.unwrap();
        assert_eq!(loaded, created);
        let listed = db
            .autonomy_exceptions("project", Some(AutonomyExceptionStatus::Pending))
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);
        assert!(
            db.autonomy_exceptions("project", Some(AutonomyExceptionStatus::Approved))
                .await
                .unwrap()
                .is_empty()
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn exception_decide_is_digest_bound_one_way_and_idempotent() {
        let (path, db) = fixture().await;
        let draft = draft("push");
        let digest = draft.digest();
        let (created, _) = db
            .create_autonomy_exception(NewAutonomyException {
                project_id: "project",
                request_id: None,
                kind: AutonomyExceptionKind::ExternalEffect,
                draft: &draft,
                rationale: "external push requires approval",
                created_by: "operator-token",
                idempotency_key: "decide-exception",
                expires_at: None,
            })
            .await
            .unwrap();

        let wrong = db
            .decide_autonomy_exception(DecideAutonomyException {
                exception_id: &created.id,
                expected_digest: &"0".repeat(64),
                decision: AutonomyExceptionDecision::Approve,
                actor: "owner",
                reason: "reviewed",
            })
            .await
            .unwrap_err();
        assert!(matches!(
            wrong,
            Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_DIGEST_MISMATCH",
                ..
            }
        ));
        assert_eq!(
            db.autonomy_exception(&created.id).await.unwrap().status,
            AutonomyExceptionStatus::Pending
        );

        let approved = db
            .decide_autonomy_exception(DecideAutonomyException {
                exception_id: &created.id,
                expected_digest: &digest,
                decision: AutonomyExceptionDecision::Approve,
                actor: "owner",
                reason: "reviewed exact effect",
            })
            .await
            .unwrap();
        assert_eq!(approved.status, AutonomyExceptionStatus::Approved);
        assert_eq!(approved.decided_by.as_deref(), Some("owner"));
        assert_eq!(approved.draft_digest, digest);

        let replay = db
            .decide_autonomy_exception(DecideAutonomyException {
                exception_id: &created.id,
                expected_digest: &digest,
                decision: AutonomyExceptionDecision::Approve,
                actor: "owner",
                reason: "reviewed exact effect",
            })
            .await
            .unwrap();
        assert_eq!(replay, approved);

        let flip = db
            .decide_autonomy_exception(DecideAutonomyException {
                exception_id: &created.id,
                expected_digest: &digest,
                decision: AutonomyExceptionDecision::Deny,
                actor: "owner",
                reason: "too late",
            })
            .await
            .unwrap_err();
        assert!(matches!(
            flip,
            Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_ALREADY_DECIDED",
                ..
            }
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn expired_exception_is_persisted_expired_and_cannot_be_decided() {
        let (path, db) = fixture().await;
        let draft = draft("deploy");
        let digest = draft.digest();
        let (created, _) = db
            .create_autonomy_exception(NewAutonomyException {
                project_id: "project",
                request_id: None,
                kind: AutonomyExceptionKind::ReservedAction,
                draft: &draft,
                rationale: "deploy requires approval",
                created_by: "operator-token",
                idempotency_key: "expired-exception",
                expires_at: Some(Utc::now() - chrono::Duration::minutes(1)),
            })
            .await
            .unwrap();
        let error = db
            .decide_autonomy_exception(DecideAutonomyException {
                exception_id: &created.id,
                expected_digest: &digest,
                decision: AutonomyExceptionDecision::Approve,
                actor: "owner",
                reason: "late approval",
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::IntakeConflict {
                code: "AUTONOMY_EXCEPTION_EXPIRED",
                ..
            }
        ));
        let stored = db.autonomy_exception(&created.id).await.unwrap();
        assert_eq!(stored.status, AutonomyExceptionStatus::Expired);
        assert!(stored.decided_by.is_none());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}
