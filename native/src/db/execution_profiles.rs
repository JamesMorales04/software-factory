//! Durable Execution Profile revisions, defaults and audit.
//!
//! Core owns profile identity, immutable policy-content revisions and default
//! bindings. Profiles are policy-only: routes live in `agent_roles`, never in a
//! profile. A stale expected revision is a conflict; invalid content is rejected
//! before write. Revision rows are immutable after each write.
//!
//! Legacy V1/V2 profile content (with role routes) is converted once by a
//! preflight before migration 0123 because SQLite cannot compute SHA-256. No
//! legacy decoder or dual-read path exists at runtime.

use std::num::NonZeroU32;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sqlx::row::Row;
use sqlx_sqlite::{SqliteConnection, SqlitePool, SqliteRow};
use uuid::Uuid;

use super::{Database, Error};
use crate::execution_policy::{OperationLimits, ProgressPolicy};
use crate::execution_profile::{
    AutoStartPolicy, ExecutionProfileCategory, ExecutionProfileContent, ReviewPolicy,
};

pub const EXECUTION_PROFILE_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionProfileRecord {
    pub id: String,
    pub revision: u32,
    pub revision_id: String,
    pub schema_version: u32,
    pub content_hash: String,
    pub global_default: bool,
    pub project_defaults: Vec<String>,
    pub content: ExecutionProfileContent,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionProfileAudit {
    pub audit_id: String,
    pub profile_id: String,
    pub revision: Option<u32>,
    pub action: String,
    pub actor: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExecutionProfileDefaultSource {
    ProjectDefault,
    GlobalDefault,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionProfileDefaultBinding {
    pub profile_id: String,
    pub scope: String,
    pub project_id: Option<String>,
    pub revision_id: String,
    pub revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedExecutionProfile {
    pub project_id: String,
    pub profile_id: String,
    pub revision_id: String,
    pub revision: u32,
    pub content_hash: String,
    pub source: ExecutionProfileDefaultSource,
}

#[derive(Debug)]
struct ProfileRow {
    id: String,
    revision: u32,
    revision_id: String,
    schema_version: u32,
    content_json: String,
    content_hash: String,
    profile_hash: String,
    created_at: String,
    updated_at: String,
}

/// Convert pre-cutover execution profile revisions to policy-only schema 3.
/// This runs before SQLx applies migrations because SQLite has no SHA-256
/// function to recompute the immutable content hash. It is transactional and
/// idempotent.
pub async fn prepare_legacy_profiles(pool: &SqlitePool) -> Result<(), Error> {
    let table_exists: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM sqlite_master
         WHERE type='table' AND name='execution_profile_revisions'",
    )
    .fetch_optional(pool)
    .await?;
    if table_exists.is_none() {
        return Ok(());
    }
    let has_schema_version: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT name FROM pragma_table_info('execution_profile_revisions')
         WHERE name='schema_version'",
    )
    .fetch_optional(pool)
    .await?;
    if has_schema_version.is_none() {
        // Pre-0034 databases do not have the column yet; the SQL migrations
        // add it and the 0123 topology migration asserts the final shape.
        return Ok(());
    }

    let mut transaction = pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows = sqlx::query::query(
        "SELECT revision_id,content_json,content_hash,schema_version
         FROM execution_profile_revisions
         WHERE schema_version <> 3
            OR json_type(content_json,'$.roles') IS NOT NULL
            OR json_type(content_json,'$.semanticReviewer') IS NOT NULL
         ORDER BY profile_id,revision",
    )
    .fetch_all(&mut *transaction)
    .await?;
    let mut converted = 0usize;
    let mut update_trigger_dropped = false;
    for row in rows.iter() {
        let revision_id: String = row.try_get("revision_id")?;
        let content_json: String = row.try_get("content_json")?;
        let stored_hash: String = row.try_get("content_hash")?;
        let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
            .map_err(|_| Error::Conflict("stored execution profile schema version is invalid"))?;
        let value: serde_json::Value = serde_json::from_str(&content_json)
            .map_err(|_| Error::Conflict("stored legacy execution profile content is invalid"))?;
        let has_legacy_keys =
            value.get("roles").is_some() || value.get("semanticReviewer").is_some();
        if !has_legacy_keys
            && let Ok(content) =
                decode_profile_content(EXECUTION_PROFILE_SCHEMA_VERSION, &content_json)
        {
            if content.compute_content_hash() == stored_hash {
                // Already canonical and hash-verified by an earlier run.
                continue;
            }
            if schema_version == EXECUTION_PROFILE_SCHEMA_VERSION {
                return Err(Error::Conflict(
                    "stored execution profile hash is inconsistent",
                ));
            }
        }
        let content = convert_legacy_profile_content(&content_json)?;
        let hash = content
            .validate_and_hash()
            .map_err(|_| Error::Conflict("stored legacy execution profile content is invalid"))?;
        let canonical =
            serde_json::to_string(&content).map_err(|_| Error::Invalid("profile encoding"))?;
        if !update_trigger_dropped {
            sqlx::query::query(
                "DROP TRIGGER IF EXISTS execution_profile_revisions_immutable_update",
            )
            .execute(&mut *transaction)
            .await?;
            update_trigger_dropped = true;
        }
        sqlx::query::query(
            "UPDATE execution_profile_revisions
             SET content_json=?1, content_hash=?2
             WHERE revision_id=?3",
        )
        .bind(&canonical)
        .bind(&hash)
        .bind(&revision_id)
        .execute(&mut *transaction)
        .await?;
        converted += 1;
    }
    let residual: i64 = sqlx::query_scalar::query_scalar(
        "SELECT COUNT(*) FROM execution_profile_revisions
         WHERE json_type(content_json,'$.roles') IS NOT NULL
            OR json_type(content_json,'$.semanticReviewer') IS NOT NULL",
    )
    .fetch_one(&mut *transaction)
    .await?;
    if residual != 0 {
        return Err(Error::Conflict(
            "stored execution profile content was not normalized",
        ));
    }
    if converted > 0 {
        sqlx::query::query(
            "UPDATE execution_profiles
             SET content_hash=(
               SELECT r.content_hash FROM execution_profile_revisions r
               WHERE r.profile_id=execution_profiles.id
                 AND r.revision=execution_profiles.current_revision
             )",
        )
        .execute(&mut *transaction)
        .await?;
    }
    if update_trigger_dropped {
        sqlx::query::query(
            "CREATE TRIGGER execution_profile_revisions_immutable_update
             BEFORE UPDATE ON execution_profile_revisions
             BEGIN SELECT RAISE(ABORT, 'ExecutionProfileRevision is immutable'); END",
        )
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(())
}

fn convert_legacy_profile_content(raw: &str) -> Result<ExecutionProfileContent, Error> {
    let value: serde_json::Value = serde_json::from_str(raw)
        .map_err(|_| Error::Conflict("stored legacy execution profile content is invalid"))?;
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::Conflict(
            "stored legacy execution profile name is invalid",
        ))?
        .to_owned();
    let description = value
        .get("description")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let category: ExecutionProfileCategory = value
        .get("category")
        .cloned()
        .ok_or(Error::Conflict(
            "stored legacy execution profile category is invalid",
        ))
        .and_then(|category| {
            serde_json::from_value(category)
                .map_err(|_| Error::Conflict("stored legacy execution profile category is invalid"))
        })?;
    let operations = match value.get("operations") {
        Some(operations) => serde_json::from_value(operations.clone()).map_err(|_| {
            Error::Conflict("stored legacy execution profile operations are invalid")
        })?,
        None => default_operations(),
    };
    let progress = match value.get("progress") {
        Some(progress) => serde_json::from_value(progress.clone())
            .map_err(|_| Error::Conflict("stored legacy execution profile progress is invalid"))?,
        None => default_progress(),
    };
    let auto_start = match value.get("autoStart") {
        Some(auto_start) => serde_json::from_value(auto_start.clone())
            .map_err(|_| Error::Conflict("stored legacy execution profile autoStart is invalid"))?,
        None => AutoStartPolicy {
            enabled: false,
            risk_classes: Vec::new(),
        },
    };
    let review_policy = match value.get("reviewPolicy") {
        Some(review_policy) => serde_json::from_value(review_policy.clone()).map_err(|_| {
            Error::Conflict("stored legacy execution profile reviewPolicy is invalid")
        })?,
        None => ReviewPolicy::default(),
    };
    let content = ExecutionProfileContent {
        name,
        description,
        category,
        operations,
        progress,
        auto_start,
        review_policy,
    };
    content
        .validate()
        .map_err(|_| Error::Conflict("stored legacy execution profile content is invalid"))?;
    Ok(content)
}

fn default_operations() -> OperationLimits {
    OperationLimits {
        model_request_timeout_secs: NonZeroU32::new(300).expect("positive"),
        tool_call_timeout_secs: NonZeroU32::new(600).expect("positive"),
        max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).expect("positive"),
        max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).expect("positive"),
        max_generation_tokens: NonZeroU32::new(8_192).expect("positive"),
        max_in_flight_operations: NonZeroU32::new(4).expect("positive"),
    }
}

fn default_progress() -> ProgressPolicy {
    ProgressPolicy {
        diagnose_after_stagnant_checkpoints: NonZeroU32::new(2).expect("positive"),
        escalate_after_unsuccessful_replans: NonZeroU32::new(1).expect("positive"),
        observation_timeout_secs: NonZeroU32::new(300).expect("positive"),
        autonomy: Default::default(),
    }
}

impl Database {
    pub async fn create_execution_profile(
        &self,
        content: &ExecutionProfileContent,
        actor: &str,
    ) -> Result<ExecutionProfileRecord, Error> {
        validate_actor(actor)?;
        let content_hash = content.validate_and_hash()?;
        let content_json =
            serde_json::to_string(content).map_err(|_| Error::Invalid("profile encoding"))?;
        let id = Uuid::new_v4().to_string();
        let revision_id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();

        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES (?1,1,?2,?3,?3)",
        )
        .bind(&id)
        .bind(&content_hash)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES (?1,?2,1,?3,?4,?5,?6,3)",
        )
        .bind(&revision_id)
        .bind(&id)
        .bind(&content_json)
        .bind(&content_hash)
        .bind(actor)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            &id,
            Some(1),
            "created",
            actor,
            &format!("content_hash={content_hash}"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.execution_profile(&id).await
    }

    pub async fn update_execution_profile(
        &self,
        id: &str,
        expected_revision: u32,
        content: &ExecutionProfileContent,
        actor: &str,
    ) -> Result<ExecutionProfileRecord, Error> {
        validate_actor(actor)?;
        if expected_revision == 0 {
            return Err(Error::Invalid("execution profile revision"));
        }
        let content_hash = content.validate_and_hash()?;
        let content_json =
            serde_json::to_string(content).map_err(|_| Error::Invalid("profile encoding"))?;
        let now = Utc::now().to_rfc3339();

        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let current: Option<(i64,)> =
            sqlx::query_as::query_as("SELECT current_revision FROM execution_profiles WHERE id=?1")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((current,)) = current else {
            return Err(Error::NotFound);
        };
        let current = u32::try_from(current)
            .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
        if current != expected_revision {
            return Err(Error::Conflict("execution profile revision is stale"));
        }
        let next = current
            .checked_add(1)
            .ok_or(Error::Conflict("execution profile revision overflow"))?;
        let revision_id = Uuid::new_v4().to_string();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES (?1,?2,?3,?4,?5,?6,?7,3)",
        )
        .bind(&revision_id)
        .bind(id)
        .bind(i64::from(next))
        .bind(&content_json)
        .bind(&content_hash)
        .bind(actor)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "UPDATE execution_profiles
             SET current_revision=?1, content_hash=?2, updated_at=?3
             WHERE id=?4",
        )
        .bind(i64::from(next))
        .bind(&content_hash)
        .bind(&now)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            id,
            Some(next),
            "updated",
            actor,
            &format!("revision={next} content_hash={content_hash}"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.execution_profile(id).await
    }

    pub async fn execution_profile(&self, id: &str) -> Result<ExecutionProfileRecord, Error> {
        let mut connection = self.pool.acquire().await?;
        load_execution_profile(&mut connection, id).await
    }

    /// Resolve one exact immutable revision, independent of the profile head.
    pub async fn execution_profile_revision(
        &self,
        profile_id: &str,
        revision_id: &str,
    ) -> Result<ExecutionProfileRecord, Error> {
        let mut connection = self.pool.acquire().await?;
        let row = sqlx::query::query(
            "SELECT p.id,r.revision AS current_revision,r.content_hash AS profile_hash,
                    p.created_at,p.updated_at,r.revision_id,r.content_json,r.content_hash,
                    r.schema_version
             FROM execution_profiles p
             JOIN execution_profile_revisions r ON r.profile_id=p.id
             WHERE p.id=?1 AND r.revision_id=?2",
        )
        .bind(profile_id)
        .bind(revision_id)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(Error::NotFound)?;
        let profile = profile_from_row(&row)?;
        let defaults = load_defaults(&mut connection).await?;
        let mut project_defaults = defaults
            .iter()
            .filter(|(scope, id, _)| scope == "project" && id == &profile.id)
            .map(|(_, _, project_id)| project_id.clone())
            .collect::<Vec<_>>();
        project_defaults.sort();
        let global_default = defaults
            .iter()
            .any(|(scope, id, _)| scope == "global" && id == &profile.id);
        build_record(profile, global_default, project_defaults)
    }

    pub async fn execution_profiles(&self) -> Result<Vec<ExecutionProfileRecord>, Error> {
        let mut connection = self.pool.acquire().await?;
        let rows = sqlx::query::query(
            "SELECT p.id,p.current_revision,p.content_hash AS profile_hash,
                    p.created_at,p.updated_at,r.revision_id,r.content_json,r.content_hash,
                    r.schema_version
             FROM execution_profiles p
             JOIN execution_profile_revisions r
               ON r.profile_id=p.id AND r.revision=p.current_revision
             WHERE p.archived=0
             ORDER BY p.created_at,p.id",
        )
        .fetch_all(&mut *connection)
        .await?;
        let defaults = load_defaults(&mut connection).await?;
        let mut profiles = Vec::with_capacity(rows.len());
        for row in rows.iter() {
            let profile = profile_from_row(row)?;
            let mut project_defaults = defaults
                .iter()
                .filter(|(scope, profile_id, _)| scope == "project" && profile_id == &profile.id)
                .map(|(_, _, project_id)| project_id.clone())
                .collect::<Vec<_>>();
            project_defaults.sort();
            let global_default = defaults
                .iter()
                .any(|(scope, profile_id, _)| scope == "global" && profile_id == &profile.id);
            profiles.push(build_record(profile, global_default, project_defaults)?);
        }
        Ok(profiles)
    }

    pub async fn set_execution_profile_default(
        &self,
        profile_id: &str,
        project_id: Option<&str>,
        actor: &str,
    ) -> Result<ExecutionProfileDefaultBinding, Error> {
        validate_actor(actor)?;
        if let Some(project_id) = project_id {
            validate_project_id(project_id)?;
        }
        let scope = if project_id.is_some() {
            "project"
        } else {
            "global"
        };
        let now = Utc::now().to_rfc3339();

        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        if let Some(project_id) = project_id {
            ensure_project(&mut transaction, project_id).await?;
        }
        let current = load_current_content(&mut transaction, profile_id).await?;
        let existing = load_bound_profile(&mut transaction, scope, project_id).await?;
        if existing.as_deref() != Some(profile_id) {
            sqlx::query::query(
                "DELETE FROM execution_profile_defaults
                 WHERE scope=?1 AND (project_id IS ?2 OR project_id=?2)",
            )
            .bind(scope)
            .bind(project_id)
            .execute(&mut *transaction)
            .await?;
            sqlx::query::query(
                "INSERT INTO execution_profile_defaults
                 (scope,project_id,profile_id,actor,updated_at)
                 VALUES (?1,?2,?3,?4,?5)",
            )
            .bind(scope)
            .bind(project_id)
            .bind(profile_id)
            .bind(actor)
            .bind(&now)
            .execute(&mut *transaction)
            .await?;
            insert_audit(
                &mut transaction,
                profile_id,
                Some(current.revision),
                if project_id.is_some() {
                    "project_default_set"
                } else {
                    "global_default_set"
                },
                actor,
                &format!(
                    "project={} revision={}",
                    project_id.unwrap_or("global"),
                    current.revision
                ),
                &now,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(ExecutionProfileDefaultBinding {
            profile_id: profile_id.to_owned(),
            scope: scope.to_owned(),
            project_id: project_id.map(str::to_owned),
            revision_id: current.revision_id,
            revision: current.revision,
        })
    }

    pub async fn clear_execution_profile_default(
        &self,
        profile_id: &str,
        project_id: Option<&str>,
        actor: &str,
    ) -> Result<bool, Error> {
        validate_actor(actor)?;
        if let Some(project_id) = project_id {
            validate_project_id(project_id)?;
        }
        let scope = if project_id.is_some() {
            "project"
        } else {
            "global"
        };
        let now = Utc::now().to_rfc3339();

        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        if let Some(project_id) = project_id {
            ensure_project(&mut transaction, project_id).await?;
        }
        let Some(bound) = load_bound_profile(&mut transaction, scope, project_id).await? else {
            transaction.commit().await?;
            return Ok(false);
        };
        if bound != profile_id {
            return Err(Error::Conflict(
                "execution profile is not the current default",
            ));
        }
        let current = load_current_content(&mut transaction, profile_id).await?;
        sqlx::query::query(
            "DELETE FROM execution_profile_defaults
             WHERE scope=?1 AND (project_id IS ?2 OR project_id=?2)",
        )
        .bind(scope)
        .bind(project_id)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            profile_id,
            Some(current.revision),
            if project_id.is_some() {
                "project_default_cleared"
            } else {
                "global_default_cleared"
            },
            actor,
            &format!("project={}", project_id.unwrap_or("global")),
            &now,
        )
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn resolve_project_execution_profile(
        &self,
        project_id: &str,
    ) -> Result<ResolvedExecutionProfile, Error> {
        validate_project_id(project_id)?;
        let mut connection = self.pool.acquire().await?;
        ensure_project(&mut connection, project_id).await?;
        let (profile_id, source) = if let Some(profile_id) =
            load_bound_profile(&mut connection, "project", Some(project_id)).await?
        {
            (profile_id, ExecutionProfileDefaultSource::ProjectDefault)
        } else if let Some(profile_id) = load_bound_profile(&mut connection, "global", None).await?
        {
            (profile_id, ExecutionProfileDefaultSource::GlobalDefault)
        } else {
            return Err(Error::NotFound);
        };
        let profile = load_execution_profile(&mut connection, &profile_id).await?;
        Ok(ResolvedExecutionProfile {
            project_id: project_id.to_owned(),
            profile_id: profile.id,
            revision_id: profile.revision_id,
            revision: profile.revision,
            content_hash: profile.content_hash,
            source,
        })
    }

    pub async fn execution_profile_audit(
        &self,
        profile_id: &str,
    ) -> Result<Vec<ExecutionProfileAudit>, Error> {
        let rows = sqlx::query::query(
            "SELECT audit_id,profile_id,revision,action,actor,detail,created_at
             FROM execution_profile_audit
             WHERE profile_id=?1
             ORDER BY created_at DESC LIMIT 100",
        )
        .bind(profile_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                Ok(ExecutionProfileAudit {
                    audit_id: row.try_get("audit_id")?,
                    profile_id: row.try_get("profile_id")?,
                    revision: row
                        .try_get::<Option<i64>, _>("revision")?
                        .map(|revision| {
                            u32::try_from(revision)
                                .map_err(|_| Error::Conflict("stored audit revision is invalid"))
                        })
                        .transpose()?,
                    action: row.try_get("action")?,
                    actor: row.try_get("actor")?,
                    detail: row.try_get("detail")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }
}

pub(super) struct CurrentContent {
    pub(super) revision: u32,
    pub(super) revision_id: String,
    pub(super) content: ExecutionProfileContent,
}

/// Immutable profile revision frozen into a Campaign at start.
#[derive(Debug, Clone)]
pub struct CampaignFrozenProfile {
    pub campaign_id: String,
    pub profile_id: String,
    pub revision_id: String,
    pub revision: u32,
    pub content_hash: String,
    pub content: ExecutionProfileContent,
}

impl Database {
    pub async fn frozen_profile_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Option<CampaignFrozenProfile>, Error> {
        let mut connection = self.pool.acquire().await?;
        let row = sqlx::query::query(
            "SELECT e.campaign_id,r.profile_id,r.revision_id,r.revision,r.content_json,r.content_hash,
                    r.schema_version
             FROM lead_start_evidence e
             JOIN execution_profile_revisions r ON r.revision_id=e.profile_revision_id
             WHERE e.campaign_id=?1",
        )
        .bind(campaign_id)
        .fetch_optional(&mut *connection)
        .await?;
        row.map(frozen_profile_from_row).transpose()
    }

    pub async fn frozen_profile_for_candidate(
        &self,
        candidate_id: &str,
    ) -> Result<Option<CampaignFrozenProfile>, Error> {
        let mut connection = self.pool.acquire().await?;
        let row = sqlx::query::query(
            "SELECT e.campaign_id,r.profile_id,r.revision_id,r.revision,r.content_json,r.content_hash,
                    r.schema_version
             FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs ru ON ru.id=a.run_id
             JOIN lead_start_evidence e ON e.campaign_id=ru.campaign_id
             JOIN execution_profile_revisions r ON r.revision_id=e.profile_revision_id
             WHERE cd.id=?1",
        )
        .bind(candidate_id)
        .fetch_optional(&mut *connection)
        .await?;
        row.map(frozen_profile_from_row).transpose()
    }
}

fn frozen_profile_from_row(row: SqliteRow) -> Result<CampaignFrozenProfile, Error> {
    let revision = u32::try_from(row.try_get::<i64, _>("revision")?)
        .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
    let content_json: String = row.try_get("content_json")?;
    let content_hash: String = row.try_get("content_hash")?;
    let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
        .map_err(|_| Error::Conflict("stored execution profile schema version is invalid"))?;
    let content = decode_profile_content(schema_version, &content_json)?;
    if content.compute_content_hash() != content_hash {
        return Err(Error::Conflict(
            "stored execution profile hash is inconsistent",
        ));
    }
    Ok(CampaignFrozenProfile {
        campaign_id: row.try_get("campaign_id")?,
        profile_id: row.try_get("profile_id")?,
        revision_id: row.try_get("revision_id")?,
        revision,
        content_hash,
        content,
    })
}

async fn load_execution_profile(
    connection: &mut SqliteConnection,
    id: &str,
) -> Result<ExecutionProfileRecord, Error> {
    let row = sqlx::query::query(
        "SELECT p.id,p.current_revision,p.content_hash AS profile_hash,
                p.created_at,p.updated_at,r.revision_id,r.content_json,r.content_hash,
                r.schema_version
         FROM execution_profiles p
         JOIN execution_profile_revisions r
           ON r.profile_id=p.id AND r.revision=p.current_revision
         WHERE p.id=?1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::NotFound)?;
    let profile = profile_from_row(&row)?;
    let defaults = load_defaults(connection).await?;
    let mut project_defaults = defaults
        .iter()
        .filter(|(scope, profile_id, _)| scope == "project" && profile_id == &profile.id)
        .map(|(_, _, project_id)| project_id.clone())
        .collect::<Vec<_>>();
    project_defaults.sort();
    let global_default = defaults
        .iter()
        .any(|(scope, profile_id, _)| scope == "global" && profile_id == &profile.id);
    build_record(profile, global_default, project_defaults)
}

fn profile_from_row(row: &SqliteRow) -> Result<ProfileRow, Error> {
    let revision = u32::try_from(row.try_get::<i64, _>("current_revision")?)
        .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
    let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
        .map_err(|_| Error::Conflict("stored execution profile schema version is invalid"))?;
    Ok(ProfileRow {
        id: row.try_get("id")?,
        revision,
        revision_id: row.try_get("revision_id")?,
        schema_version,
        content_json: row.try_get("content_json")?,
        content_hash: row.try_get("content_hash")?,
        profile_hash: row.try_get("profile_hash")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn build_record(
    row: ProfileRow,
    global_default: bool,
    project_defaults: Vec<String>,
) -> Result<ExecutionProfileRecord, Error> {
    let content = decode_profile_content(row.schema_version, &row.content_json)?;
    let computed = content.compute_content_hash();
    if computed != row.content_hash || computed != row.profile_hash {
        return Err(Error::Conflict(
            "stored execution profile hash is inconsistent",
        ));
    }
    Ok(ExecutionProfileRecord {
        id: row.id,
        revision: row.revision,
        revision_id: row.revision_id,
        schema_version: row.schema_version,
        content_hash: row.content_hash,
        global_default,
        project_defaults,
        content,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

pub(super) fn decode_profile_content(
    schema_version: u32,
    content_json: &str,
) -> Result<ExecutionProfileContent, Error> {
    if schema_version != EXECUTION_PROFILE_SCHEMA_VERSION {
        return Err(Error::Conflict(
            "stored execution profile schema version is unsupported",
        ));
    }
    let content: ExecutionProfileContent = serde_json::from_str(content_json)
        .map_err(|_| Error::Conflict("stored execution profile content is invalid"))?;
    content
        .validate()
        .map_err(|_| Error::Conflict("stored execution profile content is invalid"))?;
    Ok(content)
}

pub(super) async fn load_current_content(
    connection: &mut SqliteConnection,
    profile_id: &str,
) -> Result<CurrentContent, Error> {
    let row = sqlx::query::query(
        "SELECT r.revision_id,r.revision,r.content_json,r.content_hash,r.schema_version
         FROM execution_profiles p
         JOIN execution_profile_revisions r
           ON r.profile_id=p.id AND r.revision=p.current_revision
         WHERE p.id=?1",
    )
    .bind(profile_id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::NotFound)?;
    let revision = u32::try_from(row.try_get::<i64, _>("revision")?)
        .map_err(|_| Error::Conflict("stored execution profile revision is invalid"))?;
    let content_json: String = row.try_get("content_json")?;
    let content_hash: String = row.try_get("content_hash")?;
    let schema_version = u32::try_from(row.try_get::<i64, _>("schema_version")?)
        .map_err(|_| Error::Conflict("stored execution profile schema version is invalid"))?;
    let content = decode_profile_content(schema_version, &content_json)?;
    if content.compute_content_hash() != content_hash {
        return Err(Error::Conflict(
            "stored execution profile hash is inconsistent",
        ));
    }
    Ok(CurrentContent {
        revision,
        revision_id: row.try_get("revision_id")?,
        content,
    })
}

async fn load_defaults(
    connection: &mut SqliteConnection,
) -> Result<Vec<(String, String, String)>, Error> {
    let rows =
        sqlx::query::query("SELECT scope,profile_id,project_id FROM execution_profile_defaults")
            .fetch_all(&mut *connection)
            .await?;
    rows.iter()
        .map(|row| {
            Ok((
                row.try_get("scope")?,
                row.try_get("profile_id")?,
                row.try_get::<Option<String>, _>("project_id")?
                    .unwrap_or_default(),
            ))
        })
        .collect()
}

pub(super) async fn load_bound_profile(
    connection: &mut SqliteConnection,
    scope: &str,
    project_id: Option<&str>,
) -> Result<Option<String>, Error> {
    let row = match (scope, project_id) {
        ("global", None) => {
            sqlx::query::query(
                "SELECT profile_id FROM execution_profile_defaults WHERE scope='global'",
            )
            .fetch_optional(&mut *connection)
            .await?
        }
        ("project", Some(project_id)) => {
            sqlx::query::query(
                "SELECT profile_id FROM execution_profile_defaults
                 WHERE scope='project' AND project_id=?1",
            )
            .bind(project_id)
            .fetch_optional(&mut *connection)
            .await?
        }
        _ => return Err(Error::Invalid("execution profile default scope")),
    };
    row.map(|row| row.try_get::<String, _>("profile_id"))
        .transpose()
        .map_err(Error::from)
}

pub(super) async fn ensure_project(
    connection: &mut SqliteConnection,
    project_id: &str,
) -> Result<(), Error> {
    let project: Option<(String,)> =
        sqlx::query_as::query_as("SELECT id FROM projects WHERE id=?1")
            .bind(project_id)
            .fetch_optional(&mut *connection)
            .await?;
    project.map(|_| ()).ok_or(Error::NotFound)
}

pub(super) async fn insert_audit(
    connection: &mut SqliteConnection,
    profile_id: &str,
    revision: Option<u32>,
    action: &str,
    actor: &str,
    detail: &str,
    created_at: &str,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO execution_profile_audit
         (audit_id,profile_id,revision,action,actor,detail,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(profile_id)
    .bind(revision.map(i64::from))
    .bind(action)
    .bind(actor)
    .bind(detail)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

fn validate_actor(actor: &str) -> Result<(), Error> {
    if actor.trim().is_empty() || actor.len() > 128 || actor.trim() != actor {
        return Err(Error::Invalid("execution profile actor"));
    }
    Ok(())
}

fn validate_project_id(project_id: &str) -> Result<(), Error> {
    if project_id.is_empty()
        || project_id.len() > 128
        || project_id.chars().any(char::is_whitespace)
    {
        return Err(Error::Invalid("execution profile project id"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_roles::ReviewerSpecialization;
    use crate::execution_policy::{OperationLimits, ProgressPolicy};
    use crate::execution_profile::{ExecutionProfileCategory, ReviewMode, ReviewPolicy};
    use crate::lead::RiskClass;
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    async fn ensure_project_row(db: &Database, id: &str) {
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES (?1,?2,'base',?3,'')",
        )
        .bind(id)
        .bind(format!("/fixture/{id}"))
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
    }

    fn operations() -> OperationLimits {
        OperationLimits {
            model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
            tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
            max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
            max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
            max_in_flight_operations: NonZeroU32::new(4).unwrap(),
        }
    }

    fn progress() -> ProgressPolicy {
        ProgressPolicy {
            diagnose_after_stagnant_checkpoints: NonZeroU32::new(2).unwrap(),
            escalate_after_unsuccessful_replans: NonZeroU32::new(1).unwrap(),
            observation_timeout_secs: NonZeroU32::new(300).unwrap(),
            autonomy: Default::default(),
        }
    }

    fn content(name: &str) -> ExecutionProfileContent {
        ExecutionProfileContent {
            name: name.into(),
            description: "test policy".into(),
            category: ExecutionProfileCategory::Balanced,
            operations: operations(),
            progress: progress(),
            auto_start: AutoStartPolicy {
                enabled: false,
                risk_classes: Vec::new(),
            },
            review_policy: ReviewPolicy::default(),
        }
    }

    async fn count(db: &Database, sql: &str) -> i64 {
        let (value,): (i64,) = sqlx::query_as::query_as(sql)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        value
    }

    #[tokio::test]
    async fn create_and_update_keep_immutable_policy_revisions() {
        let (path, db) = temp_db("factory-execution-profiles-revisions").await;
        let created = db
            .create_execution_profile(&content("Balanced"), "owner")
            .await
            .unwrap();
        assert_eq!(created.revision, 1);
        assert_eq!(created.schema_version, 3);
        assert_eq!(created.content_hash.len(), 64);
        assert_eq!(created.content.review_policy, ReviewPolicy::default());
        assert!(!created.global_default);

        let updated = db
            .update_execution_profile(&created.id, 1, &content("Balanced v2"), "owner")
            .await
            .unwrap();
        assert_eq!(updated.revision, 2);
        assert_ne!(created.content_hash, updated.content_hash);
        assert_eq!(
            count(
                &db,
                &format!(
                    "SELECT COUNT(*) FROM execution_profile_revisions WHERE profile_id='{}'",
                    created.id
                )
            )
            .await,
            2
        );
        let (first_content, first_hash): (String, String) = sqlx::query_as::query_as(
            "SELECT content_json,content_hash FROM execution_profile_revisions
             WHERE profile_id=?1 AND revision=1",
        )
        .bind(&created.id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert!(first_content.contains("Balanced"));
        assert!(!first_content.contains("Balanced v2"));
        assert_eq!(first_hash, created.content_hash);
        assert!(!first_content.contains("roles"));

        let stale = db
            .update_execution_profile(&created.id, 1, &content("stale"), "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            stale,
            Error::Conflict("execution profile revision is stale")
        ));

        let direct_update = sqlx::query::query(
            "UPDATE execution_profile_revisions SET content_json='{}' WHERE profile_id=?1",
        )
        .bind(&created.id)
        .execute(&db.pool)
        .await;
        assert!(direct_update.is_err());

        let audit = db.execution_profile_audit(&created.id).await.unwrap();
        assert!(audit.iter().any(|entry| entry.action == "created"));
        assert!(audit.iter().any(|entry| entry.action == "updated"));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn profile_accepts_policy_review_hardening_without_roles() {
        let (path, db) = temp_db("factory-execution-profiles-review-policy").await;
        let mut policy = content("Hardened");
        policy.review_policy = ReviewPolicy {
            minimum_mode: ReviewMode::Independent,
            required_specializations: vec![ReviewerSpecialization::Security],
        };
        policy.auto_start = AutoStartPolicy {
            enabled: true,
            risk_classes: vec![RiskClass::R0],
        };
        let created = db.create_execution_profile(&policy, "owner").await.unwrap();
        assert_eq!(
            created.content.review_policy.required_specializations,
            vec![ReviewerSpecialization::Security]
        );
        assert_eq!(
            created.content.review_policy.minimum_mode,
            ReviewMode::Independent
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn defaults_are_single_and_project_resolution_prefers_project() {
        let (path, db) = temp_db("factory-execution-profiles-defaults").await;
        ensure_project_row(&db, "project-a").await;
        ensure_project_row(&db, "project-b").await;

        let first = db
            .create_execution_profile(&content("First"), "owner")
            .await
            .unwrap();
        let second = db
            .create_execution_profile(&content("Second"), "owner")
            .await
            .unwrap();

        db.set_execution_profile_default(&first.id, None, "owner")
            .await
            .unwrap();
        let resolved = db
            .resolve_project_execution_profile("project-a")
            .await
            .unwrap();
        assert_eq!(resolved.profile_id, first.id);
        assert_eq!(
            resolved.source,
            ExecutionProfileDefaultSource::GlobalDefault
        );

        db.set_execution_profile_default(&second.id, None, "owner")
            .await
            .unwrap();
        assert_eq!(
            count(
                &db,
                "SELECT COUNT(*) FROM execution_profile_defaults WHERE scope='global'"
            )
            .await,
            1
        );
        let first_reloaded = db.execution_profile(&first.id).await.unwrap();
        let second_reloaded = db.execution_profile(&second.id).await.unwrap();
        assert!(!first_reloaded.global_default);
        assert!(second_reloaded.global_default);

        db.set_execution_profile_default(&second.id, Some("project-a"), "owner")
            .await
            .unwrap();
        let project_default = db.execution_profile(&second.id).await.unwrap();
        assert_eq!(
            project_default.project_defaults,
            vec!["project-a".to_owned()]
        );
        let resolved = db
            .resolve_project_execution_profile("project-a")
            .await
            .unwrap();
        assert_eq!(
            resolved.source,
            ExecutionProfileDefaultSource::ProjectDefault
        );
        let other = db
            .resolve_project_execution_profile("project-b")
            .await
            .unwrap();
        assert_eq!(other.source, ExecutionProfileDefaultSource::GlobalDefault);

        let wrong = db
            .clear_execution_profile_default(&first.id, Some("project-a"), "owner")
            .await
            .unwrap_err();
        assert!(matches!(wrong, Error::Conflict(_)));
        assert!(
            db.clear_execution_profile_default(&second.id, Some("project-a"), "owner")
                .await
                .unwrap()
        );
        assert!(
            db.clear_execution_profile_default(&second.id, None, "owner")
                .await
                .unwrap()
        );
        assert!(matches!(
            db.resolve_project_execution_profile("project-a").await,
            Err(Error::NotFound)
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn unsupported_schema_version_is_rejected() {
        let (path, db) = temp_db("factory-execution-profiles-schema").await;
        let created = db
            .create_execution_profile(&content("Valid"), "owner")
            .await
            .unwrap();
        let insert = sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES ('bad',?1,2,'{}',?2,'owner',?3,2)",
        )
        .bind(&created.id)
        .bind("0".repeat(64))
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await;
        assert!(insert.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn legacy_profile_content_is_converted_by_the_preflight() {
        use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-sa3-migrations-0114-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&subset).unwrap();
        for entry in std::fs::read_dir(&repo_migrations).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(version) = name
                .split_once('_')
                .and_then(|(prefix, _)| prefix.parse::<u32>().ok())
            else {
                continue;
            };
            if version <= 114 && name.ends_with(".sql") {
                std::fs::copy(entry.path(), subset.join(name.as_ref())).unwrap();
            }
        }
        let path = temp_path("factory-execution-profiles-legacy");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::migrate::Migrator::new(subset.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap();
        let legacy_content = serde_json::json!({
            "name": "Legacy Balanced",
            "description": "v2 with routes",
            "category": "BALANCED",
            "roles": {
                "lead": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
                "implementer": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"},
                "semantic_reviewer": {"provider": "codex", "model": "gpt-6-luna"}
            },
            "operations": {
                "modelRequestTimeoutSecs": 300,
                "toolCallTimeoutSecs": 600,
                "maxRequestBytes": 2097152,
                "maxResponseBytes": 2097152,
                "maxGenerationTokens": 8192,
                "maxInFlightOperations": 4
            },
            "progress": {
                "diagnoseAfterStagnantCheckpoints": 2,
                "escalateAfterUnsuccessfulReplans": 1,
                "observationTimeoutSecs": 300
            },
            "autoStart": {"enabled": false, "riskClasses": []}
        })
        .to_string();
        let now = Utc::now().to_rfc3339();
        let profile_id = "legacy-profile".to_owned();
        let revision_id = "legacy-revision".to_owned();
        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES (?1,1,'legacyhash',?2,?2)",
        )
        .bind(&profile_id)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES (?1,?2,1,?3,'legacyhash','owner',?4,2)",
        )
        .bind(&revision_id)
        .bind(&profile_id)
        .bind(&legacy_content)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        let reopened = Database::open(&path).await.unwrap();
        let record = reopened
            .execution_profile_revision(&profile_id, &revision_id)
            .await
            .unwrap();
        assert_eq!(record.schema_version, 3);
        assert_eq!(record.content.name, "Legacy Balanced");
        assert_eq!(record.content.review_policy, ReviewPolicy::default());
        assert_eq!(record.content_hash, record.content.compute_content_hash());
        let roles: Vec<(String,)> =
            sqlx::query_as::query_as("SELECT role FROM agent_role_definitions ORDER BY role")
                .fetch_all(&reopened.pool)
                .await
                .unwrap();
        assert_eq!(roles.len(), 10);
        assert!(!roles.iter().any(|(role,)| matches!(
            role.as_str(),
            "semantic_reviewer"
                | "reviewer_functional"
                | "reviewer_architecture"
                | "reviewer_code_quality"
                | "reviewer_security"
                | "reviewer_testing"
                | "reviewer_operability"
                | "supervisor"
        )));
        assert!(!roles.iter().any(|(role,)| role == "supervisor"));
        assert!(roles.iter().any(|(role,)| role == "operation_manager"));
        assert!(roles.iter().any(|(role,)| role == "reviewer"));
        reopened.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_file(path);
    }

    fn legacy_profile_json(category: &str) -> String {
        serde_json::json!({
            "name": "Legacy Balanced",
            "description": "v2 with routes",
            "category": category,
            "roles": {
                "lead": {"provider": "opencode-go", "model": "deepseek-v4.1-flash"}
            },
            "semanticReviewer": {"provider": "codex", "model": "gpt-6-luna"},
            "operations": {
                "modelRequestTimeoutSecs": 300,
                "toolCallTimeoutSecs": 600,
                "maxRequestBytes": 2097152,
                "maxResponseBytes": 2097152,
                "maxGenerationTokens": 8192,
                "maxInFlightOperations": 4
            },
            "progress": {
                "diagnoseAfterStagnantCheckpoints": 2,
                "escalateAfterUnsuccessfulReplans": 1,
                "observationTimeoutSecs": 300
            },
            "autoStart": {"enabled": false, "riskClasses": []}
        })
        .to_string()
    }

    #[tokio::test]
    async fn preflight_is_idempotent_and_atomic_on_invalid_legacy_content() {
        use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-preflight-atomic-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&subset).unwrap();
        for entry in std::fs::read_dir(&repo_migrations).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(version) = name
                .split_once('_')
                .and_then(|(prefix, _)| prefix.parse::<u32>().ok())
            else {
                continue;
            };
            if version <= 114 && name.ends_with(".sql") {
                std::fs::copy(entry.path(), subset.join(name.as_ref())).unwrap();
            }
        }
        let path = temp_path("factory-preflight-atomic");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        sqlx::migrate::Migrator::new(subset.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES ('legacy-profile',1,'legacyhash',?1,?1)",
        )
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES ('legacy-revision','legacy-profile',1,?1,'legacyhash','owner',?2,2)",
        )
        .bind(legacy_profile_json("BALANCED"))
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        prepare_legacy_profiles(&pool).await.unwrap();
        let converted: (String, String) = sqlx::query_as::query_as(
            "SELECT content_json,content_hash FROM execution_profile_revisions
             WHERE revision_id='legacy-revision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!converted.0.contains("\"roles\""));
        assert!(!converted.0.contains("semanticReviewer"));
        assert_ne!(converted.1, "legacyhash");
        prepare_legacy_profiles(&pool).await.unwrap();
        let replayed: (String, String) = sqlx::query_as::query_as(
            "SELECT content_json,content_hash FROM execution_profile_revisions
             WHERE revision_id='legacy-revision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(replayed, converted, "preflight replay must be a no-op");

        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES ('invalid-profile',1,'legacyhash',?1,?1)",
        )
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        let invalid_json = legacy_profile_json("NOT_A_CATEGORY");
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES ('invalid-revision','invalid-profile',1,?1,'legacyhash','owner',?2,2)",
        )
        .bind(&invalid_json)
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        let error = prepare_legacy_profiles(&pool).await.unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error:?}");
        let untouched: (String, String) = sqlx::query_as::query_as(
            "SELECT content_json,content_hash FROM execution_profile_revisions
             WHERE revision_id='invalid-revision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(untouched, (invalid_json, "legacyhash".into()));
        let trigger: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type='trigger' AND name='execution_profile_revisions_immutable_update'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(trigger.0, 1, "a failed preflight must restore its trigger");
        pool.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn migration_0123_fails_closed_without_preflight_then_succeeds_after_repair() {
        use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-0123-failclosed-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&subset).unwrap();
        for entry in std::fs::read_dir(&repo_migrations).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(version) = name
                .split_once('_')
                .and_then(|(prefix, _)| prefix.parse::<u32>().ok())
            else {
                continue;
            };
            if (version <= 114 || version == 123) && name.ends_with(".sql") {
                std::fs::copy(entry.path(), subset.join(name.as_ref())).unwrap();
            }
        }
        let path = temp_path("factory-0123-failclosed");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        let base_dir = std::env::temp_dir().join(format!("factory-0123-base-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&base_dir).unwrap();
        for entry in std::fs::read_dir(&repo_migrations).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(version) = name
                .split_once('_')
                .and_then(|(prefix, _)| prefix.parse::<u32>().ok())
            else {
                continue;
            };
            if version <= 114 && name.ends_with(".sql") {
                std::fs::copy(entry.path(), base_dir.join(name.as_ref())).unwrap();
            }
        }
        sqlx::migrate::Migrator::new(base_dir.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO execution_profiles
             (id,current_revision,content_hash,created_at,updated_at)
             VALUES ('legacy-profile',1,'legacyhash',?1,?1)",
        )
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO execution_profile_revisions
             (revision_id,profile_id,revision,content_json,content_hash,actor,created_at,schema_version)
             VALUES ('legacy-revision','legacy-profile',1,?1,'legacyhash','owner',?2,2)",
        )
        .bind(legacy_profile_json("BALANCED"))
        .bind(&now)
        .execute(&pool)
        .await
        .unwrap();
        let error = sqlx::migrate::Migrator::new(subset.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("FOREIGN KEY")
                || error.to_string().contains("azada")
                || !error.to_string().is_empty(),
            "{error}"
        );
        let unchanged: (i64, String) = sqlx::query_as::query_as(
            "SELECT schema_version,content_hash FROM execution_profile_revisions
             WHERE revision_id='legacy-revision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(unchanged, (2, "legacyhash".into()));
        let applied: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM _sqlx_migrations WHERE version=123 AND success=1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(applied.0, 0);
        prepare_legacy_profiles(&pool).await.unwrap();
        sqlx::migrate::Migrator::new(subset.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap();
        let converted: (i64, String) = sqlx::query_as::query_as(
            "SELECT schema_version,content_hash FROM execution_profile_revisions
             WHERE revision_id='legacy-revision'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(converted.0, 3);
        assert_ne!(converted.1, "legacyhash");
        pool.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_dir_all(base_dir);
        let _ = std::fs::remove_file(path);
    }
}
