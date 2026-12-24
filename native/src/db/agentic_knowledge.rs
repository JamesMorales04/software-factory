//! Durable KnowledgePacks and the canonical Skill Registry persistence layer.
//!
//! KnowledgePacks are untrusted evidence. `skill_revisions` rows are immutable
//! and append-only; lifecycle state, licence review, weekly review, promotion,
//! revocation and expiry are append-only `skill_revision_events`. Uses bind to
//! the exact revision id/hash and session pins freeze the revision chosen for an
//! active implementer/repairer session. Domain skills never grant tools, paths,
//! scope, budget or commands.

use super::*;
use chrono::Utc;
use sqlx::row::Row;
use sqlx_sqlite::{SqliteConnection, SqliteRow};
use uuid::Uuid;

use crate::skill_registry::{
    PROJECT_PROMOTION_SUCCESSES, PersistedKnowledgePack, SkillGap, SkillGapReason,
    SkillPolicyRevision, SkillRegistryError, SkillRevision, SkillRevisionSource, SkillScope,
    SkillStatus, SkillUseRecord, weekly_review_after,
};

const REVISION_SELECT: &str =
    "SELECT revision_id,skill_id,project_id,request_id,name,description,capability,content,
            content_sha256,sections_json,source_refs_json,provenance,license,
            compatibility_json,review_after,expires_at,created_at,supersedes_revision_id,
            owner_approved_by,initial_status,initial_scope,source_kind,legacy_id
     FROM skill_revisions";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgenticKnowledgePackRecord {
    pub id: String,
    pub request_id: String,
    pub project_id: String,
    pub library: String,
    pub library_id: String,
    pub query: String,
    pub pack_json: String,
    pub pack_sha256: String,
    pub provider: String,
    pub source_url: String,
    pub fetched_at: String,
    pub created_at: String,
}

impl AgenticKnowledgePackRecord {
    /// Persisted source evidence for skill proposal validation. The stored pack
    /// JSON must still match its sealed digest; file/DB tampering fails closed.
    pub fn persisted_evidence(&self) -> Result<PersistedKnowledgePack, Error> {
        let pack: crate::knowledge::KnowledgePack = serde_json::from_str(&self.pack_json)
            .map_err(|_| Error::Invalid("stored knowledge pack encoding"))?;
        if pack.pack_sha256 != self.pack_sha256 || !pack.verify_sha256() {
            return Err(Error::Invalid("stored knowledge pack digest"));
        }
        Ok(PersistedKnowledgePack::from_knowledge_pack(&pack))
    }
}

#[derive(Debug, Clone)]
pub struct NewAgenticKnowledgePack<'a> {
    pub request_id: &'a str,
    pub project_id: &'a str,
    pub pack: &'a crate::knowledge::KnowledgePack,
    pub provider: &'a str,
    pub source_url: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSessionPinRecord {
    pub session_id: String,
    pub revision_id: String,
    pub content_sha256: String,
    pub skill_id: String,
    pub project_id: String,
    pub request_id: Option<String>,
    pub role: String,
    pub pinned_at: String,
}

#[derive(Debug, Clone)]
pub struct NewSkillSessionPin<'a> {
    pub session_id: &'a str,
    pub revision_id: &'a str,
    pub project_id: &'a str,
    pub request_id: Option<&'a str>,
    pub role: &'a str,
}

#[derive(Debug, Clone)]
pub struct NewSkillUse<'a> {
    pub revision_id: &'a str,
    pub request_id: &'a str,
    pub session_id: Option<&'a str>,
    pub role: &'a str,
    pub outcome: &'a str,
    pub verified: bool,
    pub evidence: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillGapRecord {
    pub id: String,
    pub project_id: String,
    pub request_id: Option<String>,
    pub work_unit_id: Option<String>,
    pub role: String,
    pub capability: String,
    pub library: Option<String>,
    pub reason: SkillGapReason,
    pub candidate_revision_ids: Vec<String>,
    pub pinned_libraries: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewSkillGapRecord<'a> {
    pub gap: &'a SkillGap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGapRecord {
    pub id: String,
    pub project_id: String,
    pub request_id: Option<String>,
    pub work_unit_id: Option<String>,
    pub role: Option<String>,
    pub library: String,
    pub query: String,
    pub reasons: Vec<String>,
    pub manifest_version: Option<String>,
    pub evidence_refs: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewKnowledgeGapRecord<'a> {
    pub project_id: &'a str,
    pub request_id: Option<&'a str>,
    pub work_unit_id: Option<&'a str>,
    pub role: Option<&'a str>,
    pub gap: &'a crate::knowledge::KnowledgeGap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRefreshRequestRecord {
    pub id: String,
    pub target: String,
    pub project_id: Option<String>,
    pub supersedes_revision_id: Option<String>,
    pub reason: String,
    pub status: String,
    pub claimed_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewSkillRefreshRequest<'a> {
    pub target: &'a str,
    pub project_id: Option<&'a str>,
    pub supersedes_revision_id: Option<&'a str>,
    pub reason: &'a str,
}

#[derive(Debug, Clone)]
struct SkillEventRow {
    status: SkillStatus,
    scope: SkillScope,
    review_after: Option<String>,
    last_reviewed_at: Option<String>,
    license_reviewed_at: Option<String>,
    license_reviewed_by: Option<String>,
    reviewed_license: Option<String>,
    owner_approved_by: Option<String>,
}

fn sha256_hex_db(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn registry_error(error: SkillRegistryError) -> Error {
    Error::SkillRegistry(error)
}

const DEDUPE_SEPARATOR: &str = "\u{1f}";

fn join_dedupe(parts: &[&str]) -> String {
    parts.join(DEDUPE_SEPARATOR)
}

fn skill_use_dedupe_key(
    revision_id: &str,
    request_id: &str,
    session_id: Option<&str>,
    role: &str,
    outcome: &str,
    verified: i64,
    evidence: &str,
) -> String {
    let verified = verified.to_string();
    join_dedupe(&[
        revision_id,
        request_id,
        session_id.unwrap_or(""),
        role,
        outcome,
        &verified,
        evidence,
    ])
}

#[allow(clippy::too_many_arguments)]
fn skill_gap_dedupe_key(
    project_id: &str,
    request_id: Option<&str>,
    work_unit_id: Option<&str>,
    role: &str,
    capability: &str,
    library: Option<&str>,
    reason: &str,
    candidate_revision_ids_json: &str,
    pinned_libraries_json: &str,
) -> String {
    join_dedupe(&[
        project_id,
        request_id.unwrap_or(""),
        work_unit_id.unwrap_or(""),
        role,
        capability,
        library.unwrap_or(""),
        reason,
        candidate_revision_ids_json,
        pinned_libraries_json,
    ])
}

#[allow(clippy::too_many_arguments)]
fn knowledge_gap_dedupe_key(
    project_id: &str,
    request_id: Option<&str>,
    work_unit_id: Option<&str>,
    role: Option<&str>,
    library: &str,
    query: &str,
    reasons_json: &str,
    manifest_version: Option<&str>,
    evidence_refs_json: &str,
) -> String {
    join_dedupe(&[
        project_id,
        request_id.unwrap_or(""),
        work_unit_id.unwrap_or(""),
        role.unwrap_or(""),
        library,
        query,
        reasons_json,
        manifest_version.unwrap_or(""),
        evidence_refs_json,
    ])
}

fn refresh_request_from_row(row: &SqliteRow) -> Result<SkillRefreshRequestRecord, Error> {
    Ok(SkillRefreshRequestRecord {
        id: row.try_get("id")?,
        target: row.try_get("target")?,
        project_id: row.try_get("project_id")?,
        supersedes_revision_id: row.try_get("supersedes_revision_id")?,
        reason: row.try_get("reason")?,
        status: row.try_get("status")?,
        claimed_at: row.try_get("claimed_at")?,
        completed_at: row.try_get("completed_at")?,
        created_at: row.try_get("created_at")?,
    })
}

fn skill_gap_from_row(row: &SqliteRow) -> Result<SkillGapRecord, Error> {
    let reason: String = row.try_get("reason")?;
    let candidates_json: String = row.try_get("candidate_revision_ids_json")?;
    let pinned_json: String = row.try_get("pinned_libraries_json")?;
    Ok(SkillGapRecord {
        id: row.try_get("id")?,
        project_id: row.try_get("project_id")?,
        request_id: row.try_get("request_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        role: row.try_get("role")?,
        capability: row.try_get("capability")?,
        library: row.try_get("library")?,
        reason: SkillGapReason::parse(&reason).ok_or(Error::Invalid("stored skill gap reason"))?,
        candidate_revision_ids: serde_json::from_str(&candidates_json)
            .map_err(|_| Error::Invalid("stored skill gap candidates"))?,
        pinned_libraries: serde_json::from_str(&pinned_json)
            .map_err(|_| Error::Invalid("stored skill gap pinned libraries"))?,
        created_at: row.try_get("created_at")?,
    })
}

fn knowledge_gap_from_row(row: &SqliteRow) -> Result<KnowledgeGapRecord, Error> {
    let reasons_json: String = row.try_get("reasons_json")?;
    let evidence_json: String = row.try_get("evidence_refs_json")?;
    Ok(KnowledgeGapRecord {
        id: row.try_get("id")?,
        project_id: row.try_get("project_id")?,
        request_id: row.try_get("request_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        role: row.try_get("role")?,
        library: row.try_get("library")?,
        query: row.try_get("query")?,
        reasons: serde_json::from_str(&reasons_json)
            .map_err(|_| Error::Invalid("stored knowledge gap reasons"))?,
        manifest_version: row.try_get("manifest_version")?,
        evidence_refs: serde_json::from_str(&evidence_json)
            .map_err(|_| Error::Invalid("stored knowledge gap evidence"))?,
        created_at: row.try_get("created_at")?,
    })
}

fn pack_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgenticKnowledgePackRecord, Error> {
    Ok(AgenticKnowledgePackRecord {
        id: row.try_get("id")?,
        request_id: row.try_get("request_id")?,
        project_id: row.try_get("project_id")?,
        library: row.try_get("library")?,
        library_id: row.try_get("library_id")?,
        query: row.try_get("query")?,
        pack_json: row.try_get("pack_json")?,
        pack_sha256: row.try_get("pack_sha256")?,
        provider: row.try_get("provider")?,
        source_url: row.try_get("source_url")?,
        fetched_at: row.try_get("fetched_at")?,
        created_at: row.try_get("created_at")?,
    })
}

fn parse_status(value: &str) -> Result<SkillStatus, Error> {
    SkillStatus::parse(value).ok_or(Error::Invalid("stored skill status"))
}

fn parse_scope(value: &str) -> Result<SkillScope, Error> {
    SkillScope::parse(value).ok_or(Error::Invalid("stored skill scope"))
}

fn parse_source_kind(value: &str) -> Result<SkillRevisionSource, Error> {
    SkillRevisionSource::parse(value).ok_or(Error::Invalid("stored skill revision source"))
}

fn revision_from_row(row: &SqliteRow, events: &[SkillEventRow]) -> Result<SkillRevision, Error> {
    let sections_json: String = row.try_get("sections_json")?;
    let source_refs_json: String = row.try_get("source_refs_json")?;
    let compatibility_json: String = row.try_get("compatibility_json")?;
    let source_kind: String = row.try_get("source_kind")?;
    let mut revision = SkillRevision {
        revision_id: row.try_get("revision_id")?,
        skill_id: row.try_get("skill_id")?,
        name: row.try_get("name")?,
        description: row.try_get("description")?,
        status: parse_status(&row.try_get::<String, _>("initial_status")?)?,
        scope: parse_scope(&row.try_get::<String, _>("initial_scope")?)?,
        project_id: row.try_get("project_id")?,
        request_id: row.try_get("request_id")?,
        capability: row.try_get("capability")?,
        content: row.try_get("content")?,
        content_sha256: row.try_get("content_sha256")?,
        sections: serde_json::from_str(&sections_json)
            .map_err(|_| Error::Invalid("stored skill sections"))?,
        source_refs: serde_json::from_str(&source_refs_json)
            .map_err(|_| Error::Invalid("stored skill source refs"))?,
        provenance: row.try_get("provenance")?,
        license: row.try_get("license")?,
        compatibility: serde_json::from_str(&compatibility_json)
            .map_err(|_| Error::Invalid("stored skill compatibility"))?,
        review_after: row.try_get("review_after")?,
        created_at: row.try_get("created_at")?,
        supersedes_revision_id: row.try_get("supersedes_revision_id")?,
        owner_approved_by: row.try_get("owner_approved_by")?,
        license_reviewed_at: None,
        license_reviewed_by: None,
        last_reviewed_at: None,
        expires_at: row.try_get("expires_at")?,
        source_kind: parse_source_kind(&source_kind)?,
        legacy_id: row.try_get("legacy_id")?,
    };
    for event in events {
        revision.status = event.status;
        revision.scope = event.scope;
        if let Some(review_after) = &event.review_after {
            revision.review_after = review_after.clone();
        }
        if let Some(last_reviewed_at) = &event.last_reviewed_at {
            revision.last_reviewed_at = Some(last_reviewed_at.clone());
        }
        if let Some(license_reviewed_at) = &event.license_reviewed_at {
            revision.license_reviewed_at = Some(license_reviewed_at.clone());
            revision.license_reviewed_by = event.license_reviewed_by.clone();
        }
        if let Some(reviewed_license) = &event.reviewed_license {
            revision.license = reviewed_license.clone();
        }
        if let Some(owner_approved_by) = &event.owner_approved_by {
            revision.owner_approved_by = Some(owner_approved_by.clone());
        }
    }
    revision.verify_integrity().map_err(registry_error)?;
    Ok(revision)
}

async fn load_events_on(
    connection: &mut SqliteConnection,
    revision_id: &str,
) -> Result<Vec<SkillEventRow>, Error> {
    let rows = sqlx::query::query(
        "SELECT status,scope,review_after,last_reviewed_at,license_reviewed_at,
                license_reviewed_by,reviewed_license,owner_approved_by
         FROM skill_revision_events WHERE revision_id=?1 ORDER BY sequence ASC",
    )
    .bind(revision_id)
    .fetch_all(&mut *connection)
    .await?;
    let mut events = Vec::with_capacity(rows.len());
    for row in rows {
        events.push(SkillEventRow {
            status: parse_status(&row.try_get::<String, _>("status")?)?,
            scope: parse_scope(&row.try_get::<String, _>("scope")?)?,
            review_after: row.try_get("review_after")?,
            last_reviewed_at: row.try_get("last_reviewed_at")?,
            license_reviewed_at: row.try_get("license_reviewed_at")?,
            license_reviewed_by: row.try_get("license_reviewed_by")?,
            reviewed_license: row.try_get("reviewed_license")?,
            owner_approved_by: row.try_get("owner_approved_by")?,
        });
    }
    Ok(events)
}

async fn load_skill_revision_on(
    connection: &mut SqliteConnection,
    revision_id: &str,
) -> Result<SkillRevision, Error> {
    let row = sqlx::query::query(&format!("{REVISION_SELECT} WHERE revision_id=?1"))
        .bind(revision_id)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(Error::NotFound)?;
    let events = load_events_on(&mut *connection, revision_id).await?;
    revision_from_row(&row, &events)
}

async fn load_skill_revisions_on(
    connection: &mut SqliteConnection,
    project_id: Option<&str>,
) -> Result<Vec<SkillRevision>, Error> {
    let rows = if let Some(project_id) = project_id {
        sqlx::query::query(&format!(
            "{REVISION_SELECT} WHERE project_id=?1 OR project_id IS NULL
             ORDER BY skill_id,created_at DESC,revision_id"
        ))
        .bind(project_id)
        .fetch_all(&mut *connection)
        .await?
    } else {
        sqlx::query::query(&format!(
            "{REVISION_SELECT} ORDER BY skill_id,created_at DESC,revision_id"
        ))
        .fetch_all(&mut *connection)
        .await?
    };
    let mut revisions = Vec::with_capacity(rows.len());
    for row in rows {
        let revision_id: String = row.try_get("revision_id")?;
        let events = load_events_on(&mut *connection, &revision_id).await?;
        revisions.push(revision_from_row(&row, &events)?);
    }
    Ok(revisions)
}

#[allow(clippy::too_many_arguments)]
async fn append_skill_event_on(
    connection: &mut SqliteConnection,
    revision_id: &str,
    event_type: &str,
    status: SkillStatus,
    scope: SkillScope,
    actor: &str,
    reason: &str,
    review_after: Option<&str>,
    last_reviewed_at: Option<&str>,
    license_reviewed_at: Option<&str>,
    license_reviewed_by: Option<&str>,
    reviewed_license: Option<&str>,
    owner_approved_by: Option<&str>,
    created_at: &str,
) -> Result<(), Error> {
    let (next_sequence,): (i64,) = sqlx::query_as::query_as(
        "SELECT COALESCE(MAX(sequence),0)+1 FROM skill_revision_events WHERE revision_id=?1",
    )
    .bind(revision_id)
    .fetch_one(&mut *connection)
    .await?;
    sqlx::query::query(
        "INSERT INTO skill_revision_events
         (id,revision_id,sequence,event_type,status,scope,actor,reason,review_after,
          last_reviewed_at,license_reviewed_at,license_reviewed_by,reviewed_license,
          owner_approved_by,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(revision_id)
    .bind(next_sequence)
    .bind(event_type)
    .bind(status.as_str())
    .bind(scope.as_str())
    .bind(actor)
    .bind(reason)
    .bind(review_after)
    .bind(last_reviewed_at)
    .bind(license_reviewed_at)
    .bind(license_reviewed_by)
    .bind(reviewed_license)
    .bind(owner_approved_by)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

fn pin_from_row(row: &SqliteRow) -> Result<SkillSessionPinRecord, Error> {
    Ok(SkillSessionPinRecord {
        session_id: row.try_get("session_id")?,
        revision_id: row.try_get("revision_id")?,
        content_sha256: row.try_get("content_sha256")?,
        skill_id: row.try_get("skill_id")?,
        project_id: row.try_get("project_id")?,
        request_id: row.try_get("request_id")?,
        role: row.try_get("role")?,
        pinned_at: row.try_get("pinned_at")?,
    })
}

impl Database {
    pub async fn save_agentic_knowledge_pack(
        &self,
        input: &NewAgenticKnowledgePack<'_>,
    ) -> Result<AgenticKnowledgePackRecord, Error> {
        let pack_json = serde_json::to_string(input.pack)
            .map_err(|_| Error::Invalid("knowledge pack encoding"))?;
        if !input.pack.verify_sha256()
            || input.provider.trim().is_empty()
            || !input.source_url.starts_with("https://")
        {
            return Err(Error::Invalid("knowledge pack identity"));
        }
        let _write = self.write_lock.lock().await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO agentic_knowledge_packs
             (id,request_id,project_id,library,library_id,query,pack_json,pack_sha256,
              provider,source_url,fetched_at,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(request_id,library_id) DO UPDATE SET
               library=excluded.library,
               query=excluded.query,
               pack_json=excluded.pack_json,
               pack_sha256=excluded.pack_sha256,
               provider=excluded.provider,
               source_url=excluded.source_url,
               fetched_at=excluded.fetched_at,
               created_at=excluded.created_at",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(input.request_id)
        .bind(input.project_id)
        .bind(&input.pack.library)
        .bind(&input.pack.library_id)
        .bind(&input.pack.query)
        .bind(&pack_json)
        .bind(&input.pack.pack_sha256)
        .bind(input.provider)
        .bind(input.source_url)
        .bind(&input.pack.fetched_at)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        self.agentic_knowledge_pack_for_library(input.request_id, &input.pack.library_id)
            .await
    }

    pub async fn agentic_knowledge_pack(
        &self,
        request_id: &str,
    ) -> Result<AgenticKnowledgePackRecord, Error> {
        let row = sqlx::query::query(
            "SELECT id,request_id,project_id,library,library_id,query,pack_json,pack_sha256,
                    provider,source_url,fetched_at,created_at
             FROM agentic_knowledge_packs WHERE request_id=?1
             ORDER BY created_at DESC,id DESC LIMIT 1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        pack_from_row(&row)
    }

    pub async fn agentic_knowledge_pack_for_library(
        &self,
        request_id: &str,
        library_id: &str,
    ) -> Result<AgenticKnowledgePackRecord, Error> {
        let row = sqlx::query::query(
            "SELECT id,request_id,project_id,library,library_id,query,pack_json,pack_sha256,
                    provider,source_url,fetched_at,created_at
             FROM agentic_knowledge_packs WHERE request_id=?1 AND library_id=?2",
        )
        .bind(request_id)
        .bind(library_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        pack_from_row(&row)
    }

    pub async fn agentic_knowledge_packs_for_request(
        &self,
        request_id: &str,
    ) -> Result<Vec<AgenticKnowledgePackRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT id,request_id,project_id,library,library_id,query,pack_json,pack_sha256,
                    provider,source_url,fetched_at,created_at
             FROM agentic_knowledge_packs WHERE request_id=?1
             ORDER BY created_at ASC,id ASC",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(pack_from_row).collect()
    }

    pub async fn agentic_knowledge_packs_for_project(
        &self,
        project_id: &str,
    ) -> Result<Vec<AgenticKnowledgePackRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT id,request_id,project_id,library,library_id,query,pack_json,pack_sha256,
                    provider,source_url,fetched_at,created_at
             FROM agentic_knowledge_packs WHERE project_id=?1
             ORDER BY created_at ASC,id ASC",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(pack_from_row).collect()
    }

    pub async fn persisted_knowledge_packs_for_request(
        &self,
        request_id: &str,
    ) -> Result<Vec<PersistedKnowledgePack>, Error> {
        self.agentic_knowledge_packs_for_request(request_id)
            .await?
            .iter()
            .map(AgenticKnowledgePackRecord::persisted_evidence)
            .collect()
    }

    pub async fn persisted_knowledge_packs_for_project(
        &self,
        project_id: &str,
    ) -> Result<Vec<PersistedKnowledgePack>, Error> {
        self.agentic_knowledge_packs_for_project(project_id)
            .await?
            .iter()
            .map(AgenticKnowledgePackRecord::persisted_evidence)
            .collect()
    }

    pub async fn save_skill_policy_revision(
        &self,
        policy: &SkillPolicyRevision,
    ) -> Result<SkillPolicyRevision, Error> {
        policy
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        let content_json = serde_json::to_string(policy)
            .map_err(|_| Error::Validation("skill policy encoding".into()))?;
        let _write = self.write_lock.lock().await;
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT content_sha256 FROM skill_policy_revisions WHERE revision=?1",
        )
        .bind(i64::from(policy.revision))
        .fetch_optional(&self.pool)
        .await?;
        if let Some((hash,)) = existing {
            if hash != policy.content_sha256 {
                return Err(Error::Conflict("skill policy revision already exists"));
            }
            return Ok(policy.clone());
        }
        sqlx::query::query(
            "INSERT INTO skill_policy_revisions
             (revision,schema,content_json,content_sha256,created_at,supersedes_revision)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(i64::from(policy.revision))
        .bind(&policy.schema)
        .bind(&content_json)
        .bind(&policy.content_sha256)
        .bind(&policy.created_at)
        .bind(policy.supersedes_revision.map(i64::from))
        .execute(&self.pool)
        .await?;
        self.skill_policy_revision(policy.revision).await
    }

    pub async fn skill_policy_revision(&self, revision: u32) -> Result<SkillPolicyRevision, Error> {
        let row: (String,) = sqlx::query_as::query_as(
            "SELECT content_json FROM skill_policy_revisions WHERE revision=?1",
        )
        .bind(i64::from(revision))
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let policy: SkillPolicyRevision = serde_json::from_str(&row.0)
            .map_err(|_| Error::Invalid("stored skill policy encoding"))?;
        policy
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(policy)
    }

    pub async fn latest_skill_policy_revision(&self) -> Result<SkillPolicyRevision, Error> {
        let row: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT content_json FROM skill_policy_revisions
             ORDER BY revision DESC LIMIT 1",
        )
        .fetch_optional(&self.pool)
        .await?;
        let (content_json,) = row.ok_or(Error::NotFound)?;
        let policy: SkillPolicyRevision = serde_json::from_str(&content_json)
            .map_err(|_| Error::Invalid("stored skill policy encoding"))?;
        policy
            .validate()
            .map_err(|error| Error::Validation(error.to_string()))?;
        Ok(policy)
    }

    /// Persist a validated revision immutably. Replaying the same revision id
    /// and content digest is idempotent; a different digest conflicts.
    pub async fn save_skill_revision(
        &self,
        revision: &SkillRevision,
    ) -> Result<SkillRevision, Error> {
        revision.verify_integrity().map_err(registry_error)?;
        let sections_json = serde_json::to_string(&revision.sections)
            .map_err(|_| Error::Validation("skill sections encoding".into()))?;
        let source_refs_json = serde_json::to_string(&revision.source_refs)
            .map_err(|_| Error::Validation("skill source refs encoding".into()))?;
        let compatibility_json = serde_json::to_string(&revision.compatibility)
            .map_err(|_| Error::Validation("skill compatibility encoding".into()))?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT content_sha256 FROM skill_revisions WHERE revision_id=?1",
        )
        .bind(&revision.revision_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((content_sha256,)) = existing {
            if content_sha256 != revision.content_sha256 {
                return Err(Error::Conflict("skill revision identity conflict"));
            }
            transaction.rollback().await?;
            return self.skill_revision(&revision.revision_id).await;
        }
        if let Some(supersedes) = &revision.supersedes_revision_id {
            let exists: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT revision_id FROM skill_revisions WHERE revision_id=?1",
            )
            .bind(supersedes)
            .fetch_optional(&mut *transaction)
            .await?;
            if exists.is_none() {
                return Err(Error::Validation(
                    "supersedesRevisionId does not name a persisted revision".into(),
                ));
            }
        }
        sqlx::query::query(
            "INSERT INTO skill_revisions
             (revision_id,skill_id,project_id,request_id,name,description,capability,
              content,content_sha256,sections_json,source_refs_json,provenance,license,
              compatibility_json,review_after,expires_at,created_at,supersedes_revision_id,
              owner_approved_by,initial_status,initial_scope,source_kind,legacy_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,
                     ?19,?20,?21,?22,?23)",
        )
        .bind(&revision.revision_id)
        .bind(&revision.skill_id)
        .bind(&revision.project_id)
        .bind(&revision.request_id)
        .bind(&revision.name)
        .bind(&revision.description)
        .bind(&revision.capability)
        .bind(&revision.content)
        .bind(&revision.content_sha256)
        .bind(&sections_json)
        .bind(&source_refs_json)
        .bind(&revision.provenance)
        .bind(&revision.license)
        .bind(&compatibility_json)
        .bind(&revision.review_after)
        .bind(&revision.expires_at)
        .bind(&revision.created_at)
        .bind(&revision.supersedes_revision_id)
        .bind(&revision.owner_approved_by)
        .bind(revision.status.as_str())
        .bind(revision.scope.as_str())
        .bind(revision.source_kind.as_str())
        .bind(&revision.legacy_id)
        .execute(&mut *transaction)
        .await?;
        let reviewed_license = revision
            .license_reviewed_at
            .as_ref()
            .map(|_| revision.license.as_str());
        append_skill_event_on(
            &mut transaction,
            &revision.revision_id,
            "CREATED",
            revision.status,
            revision.scope,
            "core:skill-registry",
            "created immutable revision",
            Some(&revision.review_after),
            revision.last_reviewed_at.as_deref(),
            revision.license_reviewed_at.as_deref(),
            revision.license_reviewed_by.as_deref(),
            reviewed_license,
            revision.owner_approved_by.as_deref(),
            &revision.created_at,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(&revision.revision_id).await
    }

    pub async fn skill_revision(&self, revision_id: &str) -> Result<SkillRevision, Error> {
        let mut connection = self.pool.acquire().await?;
        load_skill_revision_on(&mut connection, revision_id).await
    }

    pub async fn skill_revisions(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<SkillRevision>, Error> {
        let mut connection = self.pool.acquire().await?;
        load_skill_revisions_on(&mut connection, project_id).await
    }

    pub async fn activate_skill_revision(
        &self,
        revision_id: &str,
        actor: &str,
    ) -> Result<SkillRevision, Error> {
        if actor.trim().is_empty() || actor.len() > 200 {
            return Err(Error::Invalid("skill activation actor"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, revision_id).await?;
        match revision.status {
            SkillStatus::Active => {
                transaction.rollback().await?;
                return Ok(revision);
            }
            SkillStatus::Revoked | SkillStatus::Expired => {
                return Err(Error::Conflict(
                    "revoked or expired skill cannot be activated",
                ));
            }
            SkillStatus::Candidate => {}
        }
        let now = Utc::now().to_rfc3339();
        append_skill_event_on(
            &mut transaction,
            revision_id,
            "ACTIVATED",
            SkillStatus::Active,
            revision.scope,
            actor,
            "activated after Core validation/evaluation",
            None,
            None,
            None,
            None,
            None,
            None,
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(revision_id).await
    }

    pub async fn review_skill_license(
        &self,
        revision_id: &str,
        reviewer: &str,
        license: &str,
    ) -> Result<SkillRevision, Error> {
        if reviewer.trim().is_empty()
            || reviewer.len() > 200
            || license.trim().is_empty()
            || license.trim().is_empty()
            || license.len() > 200
            || matches!(
                license.to_ascii_lowercase().as_str(),
                "unknown" | "none" | "noassertion" | "other"
            )
        {
            return Err(Error::Invalid("skill license review"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, revision_id).await?;
        if matches!(revision.status, SkillStatus::Revoked | SkillStatus::Expired) {
            return Err(Error::Conflict(
                "revoked or expired skill cannot be license reviewed",
            ));
        }
        if revision.license_is_known() && !revision.license.eq_ignore_ascii_case(license.trim()) {
            return Err(Error::Validation(
                "license review must match the immutable revision license".into(),
            ));
        }
        let now = Utc::now().to_rfc3339();
        append_skill_event_on(
            &mut transaction,
            revision_id,
            "LICENSE_REVIEWED",
            revision.status,
            revision.scope,
            reviewer,
            "licence reviewed by Core/TrustGate",
            None,
            None,
            Some(&now),
            Some(reviewer),
            Some(license.trim()),
            None,
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(revision_id).await
    }

    async fn verified_success_count_on(
        connection: &mut SqliteConnection,
        revision_id: &str,
    ) -> Result<u32, Error> {
        let (count,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(DISTINCT dedupe_key) FROM skill_uses
             WHERE revision_id=?1 AND outcome='SUCCESS' AND verified=1",
        )
        .bind(revision_id)
        .fetch_one(&mut *connection)
        .await?;
        u32::try_from(count).map_err(|_| Error::Invalid("skill verified use count"))
    }

    pub async fn verified_skill_success_count(&self, revision_id: &str) -> Result<u32, Error> {
        let mut connection = self.pool.acquire().await?;
        Self::verified_success_count_on(&mut connection, revision_id).await
    }

    pub async fn pin_skill_revision(
        &self,
        input: &NewSkillSessionPin<'_>,
    ) -> Result<SkillSessionPinRecord, Error> {
        if input.session_id.trim().is_empty()
            || input.session_id.len() > 200
            || input.session_id.chars().any(char::is_control)
            || input.project_id.trim().is_empty()
            || input
                .request_id
                .is_some_and(|request_id| request_id.trim().is_empty())
            || !matches!(
                input.role,
                "implementer" | "repairer" | "reviewer" | "verifier"
            )
        {
            return Err(Error::Invalid("skill session pin identity"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, input.revision_id).await?;
        if revision.status != SkillStatus::Active {
            return Err(Error::Conflict(
                "only an active skill revision can be pinned",
            ));
        }
        if let Some(request_id) = input.request_id {
            let request_project: Option<(String,)> =
                sqlx::query_as::query_as("SELECT project_id FROM intake_requests WHERE id=?1")
                    .bind(request_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
            let Some((request_project,)) = request_project else {
                return Err(Error::NotFound);
            };
            if request_project != input.project_id {
                return Err(Error::Forbidden(
                    "skill session pin request belongs to another project".into(),
                ));
            }
        }
        match revision.scope {
            SkillScope::Run => {
                if input.request_id.is_none() {
                    return Err(Error::Invalid(
                        "RUN skill revision pin requires an intake request",
                    ));
                }
                if revision.project_id.as_deref() != Some(input.project_id)
                    || revision.request_id.as_deref() != input.request_id
                {
                    return Err(Error::Forbidden(
                        "skill revision RUN scope does not match pin request/project".into(),
                    ));
                }
            }
            SkillScope::Project => {
                if revision.project_id.as_deref() != Some(input.project_id) {
                    return Err(Error::Forbidden(
                        "skill revision belongs to another project".into(),
                    ));
                }
            }
            SkillScope::Global => {}
        }
        let existing: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT revision_id,content_sha256 FROM skill_session_pins
             WHERE session_id=?1 AND skill_id=?2",
        )
        .bind(input.session_id)
        .bind(&revision.skill_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((existing_revision, existing_sha256)) = existing {
            if existing_revision != input.revision_id {
                return Err(Error::Conflict(
                    "session already pins a different revision of this skill",
                ));
            }
            if existing_sha256 != revision.content_sha256 {
                return Err(Error::Invalid("existing skill session pin digest mismatch"));
            }
            let row = sqlx::query::query(
                "SELECT session_id,revision_id,content_sha256,skill_id,project_id,
                        request_id,role,pinned_at
                 FROM skill_session_pins WHERE session_id=?1 AND revision_id=?2",
            )
            .bind(input.session_id)
            .bind(input.revision_id)
            .fetch_one(&mut *transaction)
            .await?;
            let pin = pin_from_row(&row)?;
            transaction.rollback().await?;
            return Ok(pin);
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO skill_session_pins
             (session_id,revision_id,content_sha256,skill_id,project_id,request_id,role,
              pinned_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(input.session_id)
        .bind(&revision.revision_id)
        .bind(&revision.content_sha256)
        .bind(&revision.skill_id)
        .bind(input.project_id)
        .bind(input.request_id)
        .bind(input.role)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        let row = sqlx::query::query(
            "SELECT session_id,revision_id,content_sha256,skill_id,project_id,request_id,
                    role,pinned_at
             FROM skill_session_pins WHERE session_id=?1 AND revision_id=?2",
        )
        .bind(input.session_id)
        .bind(&revision.revision_id)
        .fetch_one(&mut *transaction)
        .await?;
        let pin = pin_from_row(&row)?;
        transaction.commit().await?;
        Ok(pin)
    }

    pub async fn session_skill_pins(
        &self,
        session_id: &str,
    ) -> Result<Vec<SkillSessionPinRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT session_id,revision_id,content_sha256,skill_id,project_id,request_id,
                    role,pinned_at
             FROM skill_session_pins WHERE session_id=?1
             ORDER BY pinned_at ASC,revision_id ASC",
        )
        .bind(session_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(pin_from_row).collect()
    }

    pub async fn session_pinned_revisions(
        &self,
        session_id: &str,
    ) -> Result<Vec<SkillRevision>, Error> {
        let pins = self.session_skill_pins(session_id).await?;
        let mut revisions = Vec::with_capacity(pins.len());
        for pin in pins {
            let revision = self.skill_revision(&pin.revision_id).await?;
            if revision.content_sha256 != pin.content_sha256 {
                return Err(Error::Invalid("pinned skill revision digest mismatch"));
            }
            revisions.push(revision);
        }
        Ok(revisions)
    }

    pub async fn frozen_session_skills(
        &self,
        session_id: &str,
    ) -> Result<Vec<crate::agent_assets::FrozenSkillRevision>, Error> {
        Ok(self
            .session_pinned_revisions(session_id)
            .await?
            .iter()
            .map(SkillRevision::frozen_revision)
            .collect())
    }

    pub async fn session_domain_skill_inputs(
        &self,
        session_id: &str,
    ) -> Result<Vec<crate::agent_assets::DomainSkillInput>, Error> {
        Ok(self
            .session_pinned_revisions(session_id)
            .await?
            .iter()
            .map(SkillRevision::domain_skill_input)
            .collect())
    }

    pub async fn record_skill_use(&self, input: &NewSkillUse<'_>) -> Result<SkillRevision, Error> {
        if !matches!(input.outcome, "SUCCESS" | "FAILURE")
            || input.evidence.trim().is_empty()
            || input.evidence.len() > 2_000
            || input.request_id.trim().is_empty()
            || input.role.trim().is_empty()
        {
            return Err(Error::Invalid("skill use record"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, input.revision_id).await?;
        let now = Utc::now().to_rfc3339();
        if revision.status != SkillStatus::Active {
            return Err(Error::Conflict("skill revision is not active"));
        }
        if revision.is_expired(&now) {
            return Err(Error::Conflict("skill revision is expired"));
        }
        if revision.is_stale(&now) {
            return Err(Error::Conflict("skill revision weekly review is overdue"));
        }
        if !revision.license_reviewed() {
            return Err(Error::Conflict(
                "skill licence must be reviewed before the revision is used",
            ));
        }
        let request_row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT project_id FROM intake_requests WHERE id=?1")
                .bind(input.request_id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((project_id,)) = request_row else {
            return Err(Error::NotFound);
        };
        if project_id.trim().is_empty() {
            return Err(Error::Invalid("skill use request project"));
        }
        match revision.scope {
            SkillScope::Run => {
                if revision.project_id.as_deref() != Some(project_id.as_str())
                    || revision.request_id.as_deref() != Some(input.request_id)
                {
                    return Err(Error::Forbidden(
                        "RUN skill revision does not match use request/project".into(),
                    ));
                }
            }
            SkillScope::Project => {
                if revision.project_id.as_deref() != Some(project_id.as_str()) {
                    return Err(Error::Forbidden(
                        "PROJECT skill revision belongs to another project".into(),
                    ));
                }
            }
            SkillScope::Global => {}
        }

        let pin_row = if let Some(session_id) = input.session_id {
            sqlx::query::query(
                "SELECT session_id,revision_id,content_sha256,skill_id,project_id,
                        request_id,role,pinned_at
                 FROM skill_session_pins WHERE session_id=?1 AND revision_id=?2",
            )
            .bind(session_id)
            .bind(&revision.revision_id)
            .fetch_optional(&mut *transaction)
            .await?
        } else {
            sqlx::query::query(
                "SELECT session_id,revision_id,content_sha256,skill_id,project_id,
                        request_id,role,pinned_at
                 FROM skill_session_pins
                 WHERE request_id=?1 AND revision_id=?2
                 ORDER BY pinned_at ASC,session_id ASC LIMIT 1",
            )
            .bind(input.request_id)
            .bind(&revision.revision_id)
            .fetch_optional(&mut *transaction)
            .await?
        };
        let Some(pin_row) = pin_row else {
            return Err(Error::Conflict(
                "skill revision must be pinned for the session/request before a use is recorded",
            ));
        };
        let pin = pin_from_row(&pin_row)?;
        if pin.revision_id != revision.revision_id
            || pin.skill_id != revision.skill_id
            || pin.content_sha256 != revision.content_sha256
            || pin.request_id.as_deref() != Some(input.request_id)
            || pin.project_id != project_id
            || input
                .session_id
                .is_some_and(|session_id| pin.session_id != session_id)
        {
            return Err(Error::Conflict(
                "skill use pin does not match the request, project and revision",
            ));
        }

        let verified = i64::from(input.verified && input.outcome == "SUCCESS");
        let dedupe_key = skill_use_dedupe_key(
            &revision.revision_id,
            input.request_id,
            input.session_id,
            input.role,
            input.outcome,
            verified,
            input.evidence,
        );
        let existing: Option<(String,)> =
            sqlx::query_as::query_as("SELECT id FROM skill_uses WHERE dedupe_key=?1")
                .bind(&dedupe_key)
                .fetch_optional(&mut *transaction)
                .await?;
        if existing.is_some() {
            transaction.rollback().await?;
            return self.skill_revision(&revision.revision_id).await;
        }
        sqlx::query::query(
            "INSERT INTO skill_uses
             (id,revision_id,content_sha256,project_id,request_id,session_id,role,
              outcome,verified,evidence,dedupe_key,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&revision.revision_id)
        .bind(&revision.content_sha256)
        .bind(&project_id)
        .bind(input.request_id)
        .bind(input.session_id)
        .bind(input.role)
        .bind(input.outcome)
        .bind(verified)
        .bind(input.evidence)
        .bind(&dedupe_key)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        let success_count =
            Self::verified_success_count_on(&mut transaction, &revision.revision_id).await?;
        if revision.scope == SkillScope::Run
            && success_count >= PROJECT_PROMOTION_SUCCESSES
            && revision.license_reviewed()
            && !revision.is_stale(&now)
            && !revision.is_expired(&now)
        {
            let review_after =
                weekly_review_after(&now).ok_or(Error::Invalid("skill review window"))?;
            append_skill_event_on(
                &mut transaction,
                &revision.revision_id,
                "PROMOTED",
                SkillStatus::Active,
                SkillScope::Project,
                "core:skill-registry",
                "auto-promoted after two verified successful uses",
                Some(&review_after),
                None,
                None,
                None,
                None,
                None,
                &now,
            )
            .await?;
        }
        transaction.commit().await?;
        self.skill_revision(&revision.revision_id).await
    }

    pub async fn skill_uses(&self, revision_id: &str) -> Result<Vec<SkillUseRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT id,revision_id,content_sha256,project_id,request_id,session_id,role,
                    outcome,verified,evidence,created_at
             FROM skill_uses WHERE revision_id=?1 ORDER BY created_at DESC,id DESC",
        )
        .bind(revision_id)
        .fetch_all(&self.pool)
        .await?;
        let mut uses = Vec::with_capacity(rows.len());
        for row in rows {
            uses.push(SkillUseRecord {
                id: row.try_get("id")?,
                revision_id: row.try_get("revision_id")?,
                content_sha256: row.try_get("content_sha256")?,
                project_id: row.try_get("project_id")?,
                request_id: row.try_get("request_id")?,
                session_id: row.try_get("session_id")?,
                role: row.try_get("role")?,
                outcome: row.try_get("outcome")?,
                verified: row.try_get::<i64, _>("verified")? == 1,
                evidence: row.try_get("evidence")?,
                created_at: row.try_get("created_at")?,
            });
        }
        Ok(uses)
    }

    pub async fn promote_skill_revision(
        &self,
        revision_id: &str,
        target_scope: &str,
        owner_approved_by: &str,
        confirm: bool,
    ) -> Result<SkillRevision, Error> {
        let target = SkillScope::parse(target_scope)
            .filter(|scope| matches!(scope, SkillScope::Project | SkillScope::Global))
            .ok_or(Error::Invalid("skill promotion scope"))?;
        if !confirm {
            return Err(Error::Invalid("skill promotion confirmation"));
        }
        if target == SkillScope::Global && owner_approved_by.trim().is_empty() {
            return Err(Error::Invalid(
                "global skill promotion requires an owner decision",
            ));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, revision_id).await?;
        let now = Utc::now().to_rfc3339();
        if revision.status != SkillStatus::Active {
            return Err(Error::Conflict("only an active skill revision promotes"));
        }
        if revision.is_expired(&now) {
            return Err(Error::Conflict("expired skill revision cannot promote"));
        }
        if revision.is_stale(&now) {
            return Err(Error::Conflict("stale skill revision cannot promote"));
        }
        if !revision.license_reviewed() {
            return Err(Error::Conflict(
                "skill licence must be reviewed before promotion",
            ));
        }
        let success_count = Self::verified_success_count_on(&mut transaction, revision_id).await?;
        if success_count < PROJECT_PROMOTION_SUCCESSES {
            return Err(Error::Conflict(
                "project promotion requires two verified successful uses",
            ));
        }
        match target {
            SkillScope::Project if revision.scope != SkillScope::Run => {
                return Err(Error::Conflict("only a RUN revision promotes to PROJECT"));
            }
            SkillScope::Global if revision.scope != SkillScope::Project => {
                return Err(Error::Conflict(
                    "only a PROJECT revision promotes to GLOBAL",
                ));
            }
            _ => {}
        }
        let review_after =
            weekly_review_after(&now).ok_or(Error::Invalid("skill review window"))?;
        append_skill_event_on(
            &mut transaction,
            revision_id,
            "PROMOTED",
            SkillStatus::Active,
            target,
            if target == SkillScope::Global {
                "owner"
            } else {
                "core:skill-registry"
            },
            "promoted through deterministic lifecycle",
            Some(&review_after),
            None,
            None,
            None,
            None,
            (target == SkillScope::Global).then(|| owner_approved_by.trim()),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(revision_id).await
    }

    pub async fn review_skill_revision(
        &self,
        revision_id: &str,
        reviewer: &str,
    ) -> Result<SkillRevision, Error> {
        if reviewer.trim().is_empty() || reviewer.len() > 200 {
            return Err(Error::Invalid("skill reviewer"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, revision_id).await?;
        if matches!(revision.status, SkillStatus::Revoked | SkillStatus::Expired)
            || revision.is_expired(&Utc::now().to_rfc3339())
        {
            return Err(Error::Conflict("skill revision is not reviewable"));
        }
        if revision.status != SkillStatus::Active {
            return Err(Error::Conflict(
                "only an active skill revision can be reviewed",
            ));
        }
        let now = Utc::now().to_rfc3339();
        let review_after =
            weekly_review_after(&now).ok_or(Error::Invalid("skill review window"))?;
        append_skill_event_on(
            &mut transaction,
            revision_id,
            "REVIEWED",
            SkillStatus::Active,
            revision.scope,
            reviewer,
            "weekly review recorded; review_after extended",
            Some(&review_after),
            Some(&now),
            None,
            None,
            None,
            None,
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(revision_id).await
    }

    pub async fn revoke_skill_revision(
        &self,
        revision_id: &str,
        reason: &str,
    ) -> Result<SkillRevision, Error> {
        if reason.trim().is_empty() || reason.len() > 500 {
            return Err(Error::Invalid("skill revocation reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let revision = load_skill_revision_on(&mut transaction, revision_id).await?;
        if revision.status == SkillStatus::Revoked {
            transaction.rollback().await?;
            return Ok(revision);
        }
        let now = Utc::now().to_rfc3339();
        append_skill_event_on(
            &mut transaction,
            revision_id,
            "REVOKED",
            SkillStatus::Revoked,
            revision.scope,
            "core:skill-registry",
            reason,
            None,
            None,
            None,
            None,
            None,
            None,
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.skill_revision(revision_id).await
    }

    /// Deterministic expiry: a revision whose `expires_at` is reached gets an
    /// append-only EXPIRED event; its immutable content/hash is not touched.
    pub async fn expire_due_skill_revisions(&self, now: &str) -> Result<usize, Error> {
        let _write = self.write_lock.lock().await;
        let revisions = self.skill_revisions(None).await?;
        let mut expired = 0usize;
        for revision in revisions {
            if matches!(revision.status, SkillStatus::Revoked | SkillStatus::Expired) {
                continue;
            }
            let Some(expires_at) = &revision.expires_at else {
                continue;
            };
            let due = chrono::DateTime::parse_from_rfc3339(expires_at)
                .ok()
                .zip(chrono::DateTime::parse_from_rfc3339(now).ok())
                .is_some_and(|(expires, now)| now >= expires);
            if !due {
                continue;
            }
            let mut transaction = self.pool.begin().await?;
            append_skill_event_on(
                &mut transaction,
                &revision.revision_id,
                "EXPIRED",
                SkillStatus::Expired,
                revision.scope,
                "core:skill-registry",
                "deterministic expiry reached",
                None,
                None,
                None,
                None,
                None,
                None,
                now,
            )
            .await?;
            transaction.commit().await?;
            expired += 1;
        }
        Ok(expired)
    }

    pub async fn adopted_skills_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AssignmentSkill>, Error> {
        let now = Utc::now().to_rfc3339();
        let rows = sqlx::query::query(
            "SELECT p.revision_id
             FROM skill_session_pins p
             JOIN intake_requests ir ON ir.id=p.request_id
             WHERE ir.campaign_id=?1
               AND p.role IN ('implementer','repairer','reviewer','verifier')
             ORDER BY p.pinned_at ASC,p.revision_id ASC",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        let mut seen = std::collections::BTreeSet::new();
        let mut skills = Vec::new();
        for row in rows {
            let revision_id: String = row.try_get("revision_id")?;
            if !seen.insert(revision_id.clone()) {
                continue;
            }
            let revision = self.skill_revision(&revision_id).await?;
            if revision.status != SkillStatus::Active {
                return Err(Error::Conflict("adopted skill revision is not active"));
            }
            if revision.is_expired(&now) {
                return Err(Error::Conflict("adopted skill revision is expired"));
            }
            if revision.is_stale(&now) {
                return Err(Error::Conflict("adopted skill revision is stale"));
            }
            if !revision.license_reviewed() {
                return Err(Error::Conflict(
                    "adopted skill revision licence is not reviewed",
                ));
            }
            skills.push(AssignmentSkill {
                revision_id: revision.revision_id,
                skill_id: revision.skill_id,
                name: revision.name,
                content: revision.content,
                content_sha256: revision.content_sha256,
            });
        }
        Ok(skills)
    }

    pub async fn record_skill_gap(
        &self,
        input: &NewSkillGapRecord<'_>,
    ) -> Result<SkillGapRecord, Error> {
        let gap = input.gap;
        if gap.project_id.trim().is_empty()
            || gap.role.trim().is_empty()
            || gap.capability.trim().is_empty()
        {
            return Err(Error::Invalid("skill gap identity"));
        }
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let candidates_json = serde_json::to_string(&gap.candidate_revision_ids)
            .map_err(|_| Error::Invalid("skill gap candidates"))?;
        let pinned_json = serde_json::to_string(&gap.pinned_libraries)
            .map_err(|_| Error::Invalid("skill gap pinned libraries"))?;
        let dedupe_key = skill_gap_dedupe_key(
            &gap.project_id,
            gap.request_id.as_deref(),
            gap.work_unit_id.as_deref(),
            &gap.role,
            &gap.capability,
            gap.library.as_deref(),
            gap.reason.as_str(),
            &candidates_json,
            &pinned_json,
        );
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO skill_gaps
             (id,project_id,request_id,work_unit_id,role,capability,library,reason,
              candidate_revision_ids_json,pinned_libraries_json,dedupe_key,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        )
        .bind(&id)
        .bind(&gap.project_id)
        .bind(&gap.request_id)
        .bind(&gap.work_unit_id)
        .bind(&gap.role)
        .bind(&gap.capability)
        .bind(&gap.library)
        .bind(gap.reason.as_str())
        .bind(&candidates_json)
        .bind(&pinned_json)
        .bind(&dedupe_key)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        let row = sqlx::query::query(
            "SELECT id,project_id,request_id,work_unit_id,role,capability,library,reason,
                    candidate_revision_ids_json,pinned_libraries_json,created_at
             FROM skill_gaps WHERE dedupe_key=?1",
        )
        .bind(&dedupe_key)
        .fetch_one(&mut *transaction)
        .await?;
        let record = skill_gap_from_row(&row)?;
        transaction.commit().await?;
        Ok(record)
    }

    pub async fn skill_gaps(&self, project_id: Option<&str>) -> Result<Vec<SkillGapRecord>, Error> {
        let rows = if let Some(project_id) = project_id {
            sqlx::query::query(
                "SELECT id,project_id,request_id,work_unit_id,role,capability,library,reason,
                        candidate_revision_ids_json,pinned_libraries_json,created_at
                 FROM skill_gaps WHERE project_id=?1 ORDER BY created_at DESC,id DESC",
            )
            .bind(project_id)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query::query(
                "SELECT id,project_id,request_id,work_unit_id,role,capability,library,reason,
                        candidate_revision_ids_json,pinned_libraries_json,created_at
                 FROM skill_gaps ORDER BY created_at DESC,id DESC",
            )
            .fetch_all(&self.pool)
            .await?
        };
        rows.iter().map(skill_gap_from_row).collect()
    }

    pub async fn record_knowledge_gap(
        &self,
        input: &NewKnowledgeGapRecord<'_>,
    ) -> Result<KnowledgeGapRecord, Error> {
        if input.project_id.trim().is_empty()
            || input.gap.library.trim().is_empty()
            || input.gap.query.trim().is_empty()
        {
            return Err(Error::Invalid("knowledge gap identity"));
        }
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let reasons_json = serde_json::to_string(&input.gap.reasons)
            .map_err(|_| Error::Invalid("knowledge gap reasons"))?;
        let evidence_json = serde_json::to_string(&input.gap.evidence_refs)
            .map_err(|_| Error::Invalid("knowledge gap evidence"))?;
        let dedupe_key = knowledge_gap_dedupe_key(
            input.project_id,
            input.request_id,
            input.work_unit_id,
            input.role,
            &input.gap.library,
            &input.gap.query,
            &reasons_json,
            input.gap.manifest_version.as_deref(),
            &evidence_json,
        );
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT OR IGNORE INTO knowledge_gaps
             (id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
              manifest_version,evidence_refs_json,dedupe_key,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        )
        .bind(&id)
        .bind(input.project_id)
        .bind(input.request_id)
        .bind(input.work_unit_id)
        .bind(input.role)
        .bind(&input.gap.library)
        .bind(&input.gap.query)
        .bind(&reasons_json)
        .bind(&input.gap.manifest_version)
        .bind(&evidence_json)
        .bind(&dedupe_key)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        let row = sqlx::query::query(
            "SELECT id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
                    manifest_version,evidence_refs_json,created_at
             FROM knowledge_gaps WHERE dedupe_key=?1",
        )
        .bind(&dedupe_key)
        .fetch_one(&mut *transaction)
        .await?;
        let record = knowledge_gap_from_row(&row)?;
        transaction.commit().await?;
        Ok(record)
    }

    pub async fn knowledge_gaps(
        &self,
        project_id: Option<&str>,
    ) -> Result<Vec<KnowledgeGapRecord>, Error> {
        let rows = if let Some(project_id) = project_id {
            sqlx::query::query(
                "SELECT id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
                        manifest_version,evidence_refs_json,created_at
                 FROM knowledge_gaps WHERE project_id=?1
                 ORDER BY created_at DESC,id DESC",
            )
            .bind(project_id)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query::query(
                "SELECT id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
                        manifest_version,evidence_refs_json,created_at
                 FROM knowledge_gaps ORDER BY created_at DESC,id DESC",
            )
            .fetch_all(&self.pool)
            .await?
        };
        rows.iter().map(knowledge_gap_from_row).collect()
    }

    /// Queue a bounded refresh/research request with an explicit supersedes
    /// revision instead of mutating review dates or content in place. Replays
    /// with the same deterministic id are idempotent.
    pub async fn enqueue_skill_refresh(
        &self,
        input: &NewSkillRefreshRequest<'_>,
    ) -> Result<SkillRefreshRequestRecord, Error> {
        if input.target.trim().is_empty()
            || input.target.len() > 200
            || input.reason.trim().is_empty()
        {
            return Err(Error::Invalid("skill refresh request"));
        }
        let mut key = format!(
            "{}|{}|{}|{}",
            input.target,
            input.project_id.unwrap_or(""),
            input.supersedes_revision_id.unwrap_or(""),
            input.reason
        );
        let id = format!("skill-refresh-{}", &sha256_hex_db(key.as_bytes())[..32]);
        key.clear();
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT OR IGNORE INTO skill_refresh_requests
             (id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
              completed_at,created_at)
             VALUES (?1,?2,?3,?4,?5,'QUEUED',NULL,NULL,?6)",
        )
        .bind(&id)
        .bind(input.target)
        .bind(input.project_id)
        .bind(input.supersedes_revision_id)
        .bind(input.reason)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let row = sqlx::query::query(
            "SELECT id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
                    completed_at,created_at
             FROM skill_refresh_requests WHERE id=?1",
        )
        .bind(&id)
        .fetch_one(&self.pool)
        .await?;
        refresh_request_from_row(&row)
    }

    pub async fn skill_refresh_requests(&self) -> Result<Vec<SkillRefreshRequestRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
                    completed_at,created_at
             FROM skill_refresh_requests ORDER BY created_at ASC,id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(refresh_request_from_row).collect()
    }

    /// Claim a bounded batch of QUEUED refresh requests. Each claimed row
    /// transitions atomically to CLAIMED with `claimed_at` recorded.
    pub async fn claim_skill_refresh_requests(
        &self,
        limit: u32,
        now: &str,
    ) -> Result<Vec<SkillRefreshRequestRecord>, Error> {
        if limit == 0 || limit > 256 || now.trim().is_empty() {
            return Err(Error::Invalid("skill refresh request claim"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let ids: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT id FROM skill_refresh_requests WHERE status='QUEUED'
             ORDER BY created_at ASC,id ASC LIMIT ?1",
        )
        .bind(i64::from(limit))
        .fetch_all(&mut *transaction)
        .await?;
        let mut claimed = Vec::with_capacity(ids.len());
        for (id,) in ids {
            sqlx::query::query(
                "UPDATE skill_refresh_requests
                 SET status='CLAIMED',claimed_at=?1
                 WHERE id=?2 AND status='QUEUED'",
            )
            .bind(now)
            .bind(&id)
            .execute(&mut *transaction)
            .await?;
            let row = sqlx::query::query(
                "SELECT id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
                        completed_at,created_at
                 FROM skill_refresh_requests WHERE id=?1",
            )
            .bind(&id)
            .fetch_one(&mut *transaction)
            .await?;
            claimed.push(refresh_request_from_row(&row)?);
        }
        transaction.commit().await?;
        Ok(claimed)
    }

    /// Finish one CLAIMED request as DONE or FAILED with `completed_at`.
    pub async fn complete_skill_refresh_request(
        &self,
        id: &str,
        outcome: &str,
        now: &str,
    ) -> Result<SkillRefreshRequestRecord, Error> {
        if id.trim().is_empty() || !matches!(outcome, "DONE" | "FAILED") || now.trim().is_empty() {
            return Err(Error::Invalid("skill refresh request completion"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current: Option<(String,)> =
            sqlx::query_as::query_as("SELECT status FROM skill_refresh_requests WHERE id=?1")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((status,)) = current else {
            return Err(Error::NotFound);
        };
        if status != "CLAIMED" {
            return Err(Error::Conflict(
                "only a claimed skill refresh request can be completed",
            ));
        }
        sqlx::query::query(
            "UPDATE skill_refresh_requests
             SET status=?1,completed_at=?2
             WHERE id=?3 AND status='CLAIMED'",
        )
        .bind(outcome)
        .bind(now)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
        let row = sqlx::query::query(
            "SELECT id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
                    completed_at,created_at
             FROM skill_refresh_requests WHERE id=?1",
        )
        .bind(id)
        .fetch_one(&mut *transaction)
        .await?;
        let record = refresh_request_from_row(&row)?;
        transaction.commit().await?;
        Ok(record)
    }

    /// Requeue one FAILED request after an explicit bounded retry decision.
    pub async fn requeue_skill_refresh_request(
        &self,
        id: &str,
    ) -> Result<SkillRefreshRequestRecord, Error> {
        if id.trim().is_empty() {
            return Err(Error::Invalid("skill refresh request requeue"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let current: Option<(String,)> =
            sqlx::query_as::query_as("SELECT status FROM skill_refresh_requests WHERE id=?1")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await?;
        let Some((status,)) = current else {
            return Err(Error::NotFound);
        };
        if status != "FAILED" {
            return Err(Error::Conflict(
                "only a failed skill refresh request can be requeued",
            ));
        }
        sqlx::query::query(
            "UPDATE skill_refresh_requests
             SET status='QUEUED',claimed_at=NULL,completed_at=NULL
             WHERE id=?1 AND status='FAILED'",
        )
        .bind(id)
        .execute(&mut *transaction)
        .await?;
        let row = sqlx::query::query(
            "SELECT id,target,project_id,supersedes_revision_id,reason,status,claimed_at,
                    completed_at,created_at
             FROM skill_refresh_requests WHERE id=?1",
        )
        .bind(id)
        .fetch_one(&mut *transaction)
        .await?;
        let record = refresh_request_from_row(&row)?;
        transaction.commit().await?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_assets::SkillRevisionOrigin;
    use crate::output_contracts::{
        SCHEMA_SKILL_PROPOSAL, SkillCompatibility, SkillContentSections, SkillProposal,
        SkillSourceRef,
    };
    use crate::skill_registry::{
        PersistedKnowledgePack, ProjectLicensePolicy, SkillGapReason, SkillPolicyRevision,
        SkillScope, SkillStatus, validate_skill_proposal,
    };
    use chrono::Duration;

    fn temp_path(label: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("factory-{label}-{}.sqlite", Uuid::new_v4()))
    }

    async fn seed_project_and_request(db: &Database) -> (String, String) {
        let now = Utc::now().to_rfc3339();
        let project_id = "project-skill";
        let request_id = "request-skill";
        let mut connection = db.pool.acquire().await.unwrap();
        sqlx::query::query("PRAGMA foreign_keys=OFF")
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES (?1,'/repo',?2,?3,'')",
        )
        .bind(project_id)
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES (?1,?2,'objective','REVIEW_PLAN','profile','profile-revision',1,
                     'hash','profile','action','delegation','lead','campaign-skill',
                     '{}','hash',?3,?4,?4)",
        )
        .bind(request_id)
        .bind(project_id)
        .bind(format!("intake-{request_id}"))
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        (project_id.to_owned(), request_id.to_owned())
    }

    fn policy() -> SkillPolicyRevision {
        let mut policy = SkillPolicyRevision::default_v1();
        policy.allowed_licenses = vec!["MIT".into(), "Apache-2.0".into()];
        policy.seal();
        policy
    }

    fn license_policy() -> ProjectLicensePolicy {
        ProjectLicensePolicy::allow_only(&["MIT", "Apache-2.0"])
    }

    async fn insert_request(db: &Database, project_id: &str, request_id: &str) {
        let now = Utc::now().to_rfc3339();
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
             VALUES (?1,?2,'objective','REVIEW_PLAN','profile','profile-revision',1,
                     'hash','profile',?3,'delegation',?4,NULL,
                     '{}','hash',?5,?6,?6)",
        )
        .bind(request_id)
        .bind(project_id)
        .bind(format!("action-{request_id}"))
        .bind(format!("lead-{request_id}"))
        .bind(format!("intake-{request_id}"))
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
    }

    async fn save_active_revision_variant(
        db: &Database,
        pack: &crate::knowledge::KnowledgePack,
        project_id: &str,
        request_id: &str,
        skill_id: &str,
        capability: &str,
        marker: &str,
    ) -> SkillRevision {
        let mut proposal = proposal_for(pack, skill_id, capability, project_id, request_id);
        proposal
            .sections
            .best_practices
            .push(format!("variant marker: {marker}"));
        proposal.content_sha256 = proposal.canonical_content_sha256();
        let revision = validate_skill_proposal(
            &proposal,
            &policy(),
            &[PersistedKnowledgePack::from_knowledge_pack(pack)],
            &license_policy(),
            &facts(project_id, request_id, capability),
            &Utc::now().to_rfc3339(),
        )
        .unwrap();
        let saved = db.save_skill_revision(&revision).await.unwrap();
        let saved = db
            .review_skill_license(&saved.revision_id, "owner", "MIT")
            .await
            .unwrap();
        db.activate_skill_revision(&saved.revision_id, "core")
            .await
            .unwrap()
    }

    fn knowledge_pack() -> crate::knowledge::KnowledgePack {
        crate::knowledge::KnowledgePack {
            library: "chrono".into(),
            library_id: "/chronotope/chrono".into(),
            query: "timezone aware export".into(),
            sources: vec![crate::knowledge::KnowledgeSource {
                title: "Chrono docs".into(),
                url: "https://context7.com/chronotope/chrono".into(),
                kind: "CONTEXT7_MCP".into(),
                snippet: "Use Utc::now().to_rfc3339().".into(),
                reputation: None,
                benchmark_score: None,
            }],
            pack_sha256: String::new(),
            fetched_at: Utc::now().to_rfc3339(),
        }
        .seal()
    }

    fn proposal_for(
        pack: &crate::knowledge::KnowledgePack,
        skill_id: &str,
        capability: &str,
        project_id: &str,
        request_id: &str,
    ) -> SkillProposal {
        let review_after = (Utc::now() + Duration::days(30)).to_rfc3339();
        let source = &pack.sources[0];
        let mut proposal = SkillProposal {
            schema: SCHEMA_SKILL_PROPOSAL.into(),
            skill_id: skill_id.into(),
            name: format!("{capability} guidance"),
            description: "Advisory guidance derived from the persisted knowledge pack.".into(),
            capability: capability.into(),
            compatibility: SkillCompatibility {
                languages: vec!["rust".into()],
                frameworks: vec![],
                versions: vec![],
            },
            sections: SkillContentSections {
                purpose: "Use the documented API with explicit error handling.".into(),
                best_practices: vec!["Parse timestamps with RFC 3339 validation.".into()],
                anti_patterns: vec!["Do not unwrap untrusted input.".into()],
                security_notes: vec![],
                deprecations: vec![],
                verification: vec!["Run cargo test.".into()],
            },
            source_refs: vec![SkillSourceRef {
                source_ref: source.source_ref(),
                sha256: source.content_sha256(),
            }],
            provenance: crate::agent_runtime::discovery::KnowledgeProvenance::OfficialDocumentation,
            license: "MIT".into(),
            review_after,
            content_sha256: String::new(),
            supersedes_revision_id: None,
        };
        proposal.content_sha256 = proposal.canonical_content_sha256();
        let _ = (project_id, request_id);
        proposal
    }

    fn facts(
        project_id: &str,
        request_id: &str,
        capability: &str,
    ) -> crate::skill_registry::SkillValidationFacts {
        crate::skill_registry::SkillValidationFacts {
            project_id: Some(project_id.into()),
            request_id: Some(request_id.into()),
            languages: vec!["rust".into()],
            frameworks: vec![],
            versions: vec![],
            catalog_capabilities: vec![capability.into()],
            pinned_libraries: vec![],
        }
    }

    async fn save_active_revision(
        db: &Database,
        pack: &crate::knowledge::KnowledgePack,
        project_id: &str,
        request_id: &str,
        skill_id: &str,
        capability: &str,
    ) -> SkillRevision {
        let proposal = proposal_for(pack, skill_id, capability, project_id, request_id);
        let revision = validate_skill_proposal(
            &proposal,
            &policy(),
            &[PersistedKnowledgePack::from_knowledge_pack(pack)],
            &license_policy(),
            &facts(project_id, request_id, capability),
            &Utc::now().to_rfc3339(),
        )
        .unwrap();
        let saved = db.save_skill_revision(&revision).await.unwrap();
        assert_eq!(saved.status, SkillStatus::Candidate);
        let saved = db
            .review_skill_license(&saved.revision_id, "owner", "MIT")
            .await
            .unwrap();
        assert!(saved.license_reviewed());
        db.activate_skill_revision(&saved.revision_id, "core")
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn fresh_database_has_canonical_skill_registry_tables_and_policy() {
        let path = temp_path("skill-fresh");
        let db = Database::open(&path).await.unwrap();
        for query in [
            "SELECT revision_id FROM skill_revisions LIMIT 0",
            "SELECT event_type FROM skill_revision_events LIMIT 0",
            "SELECT outcome FROM skill_uses LIMIT 0",
            "SELECT session_id FROM skill_session_pins LIMIT 0",
            "SELECT reason FROM skill_gaps LIMIT 0",
            "SELECT library FROM knowledge_gaps LIMIT 0",
            "SELECT revision FROM skill_policy_revisions LIMIT 0",
            "SELECT target FROM skill_refresh_requests LIMIT 0",
        ] {
            sqlx::query::query(query).execute(&db.pool).await.unwrap();
        }
        for dropped in [
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='agentic_skills'",
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='skill_packs'",
        ] {
            let row: Option<(String,)> = sqlx::query_as::query_as(dropped)
                .fetch_optional(&db.pool)
                .await
                .unwrap();
            assert!(row.is_none(), "legacy skill table must be gone: {dropped}");
        }
        let policy = db.latest_skill_policy_revision().await.unwrap();
        assert_eq!(policy.revision, 1);
        assert!(policy.validate().is_ok());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn proposal_validation_against_persisted_pack_hash_and_immutable_revision() {
        let path = temp_path("skill-validation");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let persisted = db
            .persisted_knowledge_packs_for_request(&request_id)
            .await
            .unwrap();
        assert_eq!(persisted.len(), 1);
        let mut bad = proposal_for(
            &pack,
            "rust-testing",
            "rust-testing",
            &project_id,
            &request_id,
        );
        bad.source_refs[0].sha256 = "b".repeat(64);
        bad.content_sha256 = bad.canonical_content_sha256();
        let error = validate_skill_proposal(
            &bad,
            &policy(),
            &persisted,
            &license_policy(),
            &facts(&project_id, &request_id, "rust-testing"),
            &Utc::now().to_rfc3339(),
        )
        .unwrap_err();
        assert_eq!(error.code(), "SKILL_SOURCE_MISMATCH");

        let revision = save_active_revision(
            &db,
            &pack,
            &project_id,
            &request_id,
            "rust-testing",
            "rust-testing",
        )
        .await;
        // Replaying the exact revision is idempotent.
        let replay = db.save_skill_revision(&revision).await.unwrap();
        assert_eq!(replay.revision_id, revision.revision_id);
        // Immutable content: DB rejects updates and deletes.
        let update = sqlx::query::query(
            "UPDATE skill_revisions SET license='Apache-2.0' WHERE revision_id=?1",
        )
        .bind(&revision.revision_id)
        .execute(&db.pool)
        .await;
        assert!(update.is_err());
        let delete = sqlx::query::query("DELETE FROM skill_revisions WHERE revision_id=?1")
            .bind(&revision.revision_id)
            .execute(&db.pool)
            .await;
        assert!(delete.is_err());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn pinning_refresh_supersedes_and_two_uses_promote_then_owner_global() {
        let path = temp_path("skill-lifecycle");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let revision = save_active_revision(
            &db,
            &pack,
            &project_id,
            &request_id,
            "rust-testing",
            "rust-testing",
        )
        .await;
        let session_id = "session-implementer-1";
        let pin = db
            .pin_skill_revision(&NewSkillSessionPin {
                session_id,
                revision_id: &revision.revision_id,
                project_id: &project_id,
                request_id: Some(&request_id),
                role: "implementer",
            })
            .await
            .unwrap();
        assert_eq!(pin.content_sha256, revision.content_sha256);
        let frozen = db.frozen_session_skills(session_id).await.unwrap();
        assert_eq!(frozen.len(), 1);
        assert_eq!(frozen[0].revision_id, revision.revision_id);
        assert_eq!(frozen[0].origin, SkillRevisionOrigin::Domain);
        let domain_inputs = db.session_domain_skill_inputs(session_id).await.unwrap();
        assert_eq!(domain_inputs[0].content_sha256, revision.content_sha256);

        // A refresh creates a new immutable revision with supersedes; old
        // revision, uses and active-session pin are untouched.
        let mut refreshed_proposal = proposal_for(
            &pack,
            "rust-testing",
            "rust-testing",
            &project_id,
            &request_id,
        );
        refreshed_proposal
            .sections
            .best_practices
            .push("Use table-driven tests for parsing edge cases.".into());
        refreshed_proposal.supersedes_revision_id = Some(revision.revision_id.clone());
        refreshed_proposal.content_sha256 = refreshed_proposal.canonical_content_sha256();
        let refreshed = validate_skill_proposal(
            &refreshed_proposal,
            &policy(),
            &[PersistedKnowledgePack::from_knowledge_pack(&pack)],
            &license_policy(),
            &facts(&project_id, &request_id, "rust-testing"),
            &Utc::now().to_rfc3339(),
        )
        .unwrap();
        assert_ne!(refreshed.revision_id, revision.revision_id);
        assert_eq!(
            refreshed.supersedes_revision_id.as_deref(),
            Some(revision.revision_id.as_str())
        );
        db.save_skill_revision(&refreshed).await.unwrap();
        let old = db.skill_revision(&revision.revision_id).await.unwrap();
        assert_eq!(old.content_sha256, revision.content_sha256);
        assert_eq!(old.review_after, revision.review_after);
        let pinned_after = db.session_pinned_revisions(session_id).await.unwrap();
        assert_eq!(pinned_after[0].revision_id, revision.revision_id);
        assert_eq!(pinned_after[0].content_sha256, revision.content_sha256);

        // Two verified successful uses promote RUN -> PROJECT.
        let first = db
            .record_skill_use(&NewSkillUse {
                revision_id: &revision.revision_id,
                request_id: &request_id,
                session_id: Some(session_id),
                role: "implementer",
                outcome: "SUCCESS",
                verified: true,
                evidence: "frozen check 1 passed",
            })
            .await
            .unwrap();
        assert_eq!(first.scope, SkillScope::Run);
        let second = db
            .record_skill_use(&NewSkillUse {
                revision_id: &revision.revision_id,
                request_id: &request_id,
                session_id: Some(session_id),
                role: "implementer",
                outcome: "SUCCESS",
                verified: true,
                evidence: "frozen check 2 passed",
            })
            .await
            .unwrap();
        assert_eq!(second.scope, SkillScope::Project);
        assert_eq!(second.status, SkillStatus::Active);
        let uses = db.skill_uses(&revision.revision_id).await.unwrap();
        assert_eq!(uses.len(), 2);
        assert!(uses.iter().all(|use_record| {
            use_record.revision_id == revision.revision_id
                && use_record.content_sha256 == revision.content_sha256
                && use_record.verified
        }));

        // GLOBAL requires explicit Owner approval and PROJECT scope.
        assert!(
            db.promote_skill_revision(&revision.revision_id, "GLOBAL", "", true)
                .await
                .is_err()
        );
        let global = db
            .promote_skill_revision(&revision.revision_id, "GLOBAL", "owner-principal", true)
            .await
            .unwrap();
        assert_eq!(global.scope, SkillScope::Global);
        assert_eq!(global.owner_approved_by.as_deref(), Some("owner-principal"));

        // Weekly review, revocation and deterministic expiry.
        let reviewed = db
            .review_skill_revision(&revision.revision_id, "reviewer")
            .await
            .unwrap();
        assert!(reviewed.last_reviewed_at.is_some());
        let revoked = db
            .revoke_skill_revision(&revision.revision_id, "unsafe guidance")
            .await
            .unwrap();
        assert_eq!(revoked.status, SkillStatus::Revoked);
        let mut expiring = refreshed.clone();
        expiring.revision_id = "srev-expiring".into();
        expiring.content_sha256 = sha256_hex_db(expiring.content.as_bytes());
        expiring.created_at = Utc::now().to_rfc3339();
        expiring.review_after = (Utc::now() + Duration::days(30)).to_rfc3339();
        expiring.expires_at = Some((Utc::now() - Duration::days(1)).to_rfc3339());
        expiring.license_reviewed_at = Some(Utc::now().to_rfc3339());
        expiring.license_reviewed_by = Some("owner".into());
        expiring.status = SkillStatus::Active;
        db.save_skill_revision(&expiring).await.unwrap();
        let expired_count = db
            .expire_due_skill_revisions(&Utc::now().to_rfc3339())
            .await
            .unwrap();
        assert_eq!(expired_count, 1);
        let expired = db.skill_revision("srev-expiring").await.unwrap();
        assert_eq!(expired.status, SkillStatus::Expired);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn skill_gap_persistence_and_refresh_queue_are_separate() {
        let path = temp_path("skill-gaps");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let gap = SkillGap {
            project_id: project_id.clone(),
            request_id: Some(request_id.clone()),
            work_unit_id: Some("unit-1".into()),
            role: "implementer".into(),
            capability: "sqlite-access".into(),
            library: Some("rusqlite".into()),
            reason: SkillGapReason::NoActiveRevision,
            candidate_revision_ids: vec![],
            pinned_libraries: vec!["rusqlite".into()],
        };
        let record = db
            .record_skill_gap(&NewSkillGapRecord { gap: &gap })
            .await
            .unwrap();
        assert_eq!(record.reason, SkillGapReason::NoActiveRevision);
        let gaps = db.skill_gaps(Some(&project_id)).await.unwrap();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].pinned_libraries, vec!["rusqlite".to_string()]);

        let knowledge_gap = crate::knowledge::KnowledgeGap {
            library: "chrono".into(),
            query: "format timestamps".into(),
            reasons: vec!["named in objective".into()],
            manifest_version: None,
            evidence_refs: vec!["Cargo.toml".into()],
        };
        db.record_knowledge_gap(&NewKnowledgeGapRecord {
            project_id: &project_id,
            request_id: Some(&request_id),
            work_unit_id: Some("unit-1"),
            role: Some("implementer"),
            gap: &knowledge_gap,
        })
        .await
        .unwrap();
        assert_eq!(db.knowledge_gaps(Some(&project_id)).await.unwrap().len(), 1);
        assert_eq!(
            db.skill_gaps(Some(&project_id)).await.unwrap().len(),
            1,
            "KnowledgeGap must not create a SkillGap row"
        );

        let request = db
            .enqueue_skill_refresh(&NewSkillRefreshRequest {
                target: "rust",
                project_id: Some(&project_id),
                supersedes_revision_id: None,
                reason: "weekly review due",
            })
            .await
            .unwrap();
        let replay = db
            .enqueue_skill_refresh(&NewSkillRefreshRequest {
                target: "rust",
                project_id: Some(&project_id),
                supersedes_revision_id: None,
                reason: "weekly review due",
            })
            .await
            .unwrap();
        assert_eq!(request.id, replay.id);
        assert_eq!(db.skill_refresh_requests().await.unwrap().len(), 1);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn migration_0124_maps_legacy_agentic_skills_and_skill_packs() {
        let path = temp_path("skill-upgrade");
        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-migrations-pre0124-{}", Uuid::new_v4()));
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
            if version < 124 && name.ends_with(".sql") {
                std::fs::copy(entry.path(), subset.join(name.as_ref())).unwrap();
            }
        }
        let options = sqlx_sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx_sqlite::SqlitePoolOptions::new()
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
        let now = Utc::now().to_rfc3339();
        let mut connection = pool.acquire().await.unwrap();
        sqlx::query::query("PRAGMA foreign_keys=OFF")
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-legacy','/legacy',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES ('request-legacy','project-legacy','objective','REVIEW_PLAN',
                     'profile','profile-revision',1,'hash','profile','action','delegation',
                     'lead',NULL,'{}','hash','intake-legacy',?1,?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        let manifest = serde_json::json!({
            "name": "context7-chrono",
            "scope": "RUN",
            "instructions": "Use chrono readonly guidance.",
            "tools": ["context-read"],
            "compatibility": ["rust"],
            "provenance": "CONTEXT7_MCP:/chronotope/chrono",
            "license": "MIT",
            "sourceUrl": "https://context7.com/chronotope/chrono",
            "packSha256": "c".repeat(64),
            "createdAt": now,
            "expiresAt": (Utc::now() + Duration::days(7)).to_rfc3339(),
        })
        .to_string();
        let manifest_sha = sha256_hex_db(manifest.as_bytes());
        sqlx::query::query(
            "INSERT INTO agentic_skills
             (id,project_id,request_id,name,scope,status,manifest_json,manifest_sha256,
              provenance,license,license_reviewed_at,compatibility_json,success_count,
              failure_count,last_used_at,promoted_at,last_reviewed_at,next_review_at,
              revoked_at,owner_approved_by,expires_at,created_at,updated_at)
             VALUES ('legacy-skill-1','project-legacy','request-legacy','context7-chrono',
                     'RUN','ACTIVE',?1,?2,'CONTEXT7_MCP:/chronotope/chrono','MIT',?3,
                     '[\"rust\"]',1,0,?3,NULL,NULL,?4,NULL,NULL,?4,?3,?3)",
        )
        .bind(&manifest)
        .bind(&manifest_sha)
        .bind(&now)
        .bind((Utc::now() + Duration::days(7)).to_rfc3339())
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agentic_skill_adoptions(request_id,skill_id,role,adopted_at)
             VALUES ('request-legacy','legacy-skill-1','implementer',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agentic_skill_uses
             (id,skill_id,request_id,outcome,evidence,created_at)
             VALUES ('legacy-use-1','legacy-skill-1','request-legacy','SUCCESS',
                     'legacy evidence',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        let pack_json = serde_json::json!({
            "technology": "rust",
            "version": "1.90",
            "sourceUrls": ["https://doc.rust-lang.org/"],
            "sourceCheckedAt": "2026-01-01T00:00:00Z",
            "contentReviewedAt": "2026-01-01T00:00:00Z",
            "reviewBasis": "CONTENT_REVIEWED",
            "reviewAfter": "2026-04-01T00:00:00Z",
            "reviewScope": "Rust docs",
            "reviewedSections": ["docs"],
            "bestPractices": ["use cargo test"],
            "antiPatterns": [],
            "commands": ["cargo test"],
            "securityNotes": [],
            "deprecations": [],
            "license": "MIT",
            "provenance": "curated",
            "contentSha256": "",
        })
        .to_string();
        let pack_sha = sha256_hex_db(pack_json.as_bytes());
        sqlx::query::query(
            "INSERT INTO skill_packs
             (id,technology,version,content_json,content_sha256,source_urls_json,
              source_checked_at,content_reviewed_at,review_after,license,provenance,created_at)
             VALUES ('legacy-pack-1','rust','1.90',?1,?2,'[\"https://doc.rust-lang.org/\"]',
                     '2026-01-01T00:00:00Z','2026-01-01T00:00:00Z','2026-04-01T00:00:00Z',
                     'MIT','curated',?3)",
        )
        .bind(&pack_json)
        .bind(&pack_sha)
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        drop(connection);
        pool.close().await;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        let db = Database::open(&path).await.unwrap();
        let skill = db
            .skill_revision("agentic-skill:legacy-skill-1")
            .await
            .unwrap();
        assert_eq!(skill.source_kind, SkillRevisionSource::LegacyAgenticSkill);
        assert_eq!(skill.legacy_id.as_deref(), Some("legacy-skill-1"));
        assert_eq!(skill.content_sha256, manifest_sha);
        assert_eq!(skill.status, SkillStatus::Active);
        assert_eq!(skill.scope, SkillScope::Run);
        assert_eq!(skill.license_reviewed_at, Some(now.clone()));
        assert_eq!(
            skill.license_reviewed_by.as_deref(),
            Some("migration:0124"),
            "legacy licence review must name the migration actor"
        );
        assert_eq!(
            skill.source_refs[0].source_ref,
            "https://context7.com/chronotope/chrono"
        );
        let uses = db.skill_uses(&skill.revision_id).await.unwrap();
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].outcome, "SUCCESS");
        assert_eq!(
            uses[0].role, "implementer",
            "legacy adoption role join is deterministic"
        );
        assert!(
            !uses[0].verified,
            "legacy uses were not verification-tracked"
        );
        assert_eq!(uses[0].content_sha256, manifest_sha);
        let pins = db
            .session_skill_pins("legacy-adoption:request-legacy:implementer:legacy-skill-1")
            .await
            .unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].revision_id, skill.revision_id);
        let adopted = db
            .adopted_skills_for_campaign("campaign-skill")
            .await
            .unwrap();
        // request-legacy has campaign_id NULL; just assert mapping query works.
        assert!(adopted.is_empty());

        let pack_revision = db.skill_revision("skill-pack:legacy-pack-1").await.unwrap();
        assert_eq!(
            pack_revision.source_kind,
            SkillRevisionSource::LegacySkillPack
        );
        assert_eq!(pack_revision.legacy_id.as_deref(), Some("legacy-pack-1"));
        assert_eq!(pack_revision.skill_id, "rust");
        assert_eq!(pack_revision.content_sha256, pack_sha);
        assert_eq!(pack_revision.status, SkillStatus::Active);
        assert_eq!(pack_revision.scope, SkillScope::Run);
        assert_eq!(pack_revision.license, "MIT");
        assert_eq!(pack_revision.review_after, "2026-04-01T00:00:00Z");
        assert!(pack_revision.license_reviewed_at.is_none());
        assert_eq!(
            pack_revision.sections.best_practices,
            vec!["use cargo test"]
        );
        assert_eq!(pack_revision.sections.verification, vec!["cargo test"]);
        for dropped in [
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='agentic_skills'",
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='agentic_skill_uses'",
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='agentic_skill_adoptions'",
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='skill_packs'",
        ] {
            let row: Option<(String,)> = sqlx::query_as::query_as(dropped)
                .fetch_optional(&db.pool)
                .await
                .unwrap();
            assert!(row.is_none(), "legacy table must be dropped: {dropped}");
        }
        db.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn global_skill_use_uses_validated_request_project_and_pin_request() {
        let path = temp_path("skill-global-use");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let proposal = proposal_for(
            &pack,
            "global-skill",
            "global-cap",
            &project_id,
            &request_id,
        );
        let mut revision = validate_skill_proposal(
            &proposal,
            &policy(),
            &[PersistedKnowledgePack::from_knowledge_pack(&pack)],
            &license_policy(),
            &facts(&project_id, &request_id, "global-cap"),
            &Utc::now().to_rfc3339(),
        )
        .unwrap();
        let now = Utc::now().to_rfc3339();
        revision.scope = SkillScope::Global;
        revision.project_id = None;
        revision.request_id = None;
        revision.status = SkillStatus::Active;
        revision.license_reviewed_at = Some(now.clone());
        revision.license_reviewed_by = Some("owner".into());
        let saved = db.save_skill_revision(&revision).await.unwrap();
        assert_eq!(saved.scope, SkillScope::Global);
        assert!(saved.project_id.is_none());

        let pin = db
            .pin_skill_revision(&NewSkillSessionPin {
                session_id: "global-session",
                revision_id: &saved.revision_id,
                project_id: &project_id,
                request_id: Some(&request_id),
                role: "implementer",
            })
            .await
            .unwrap();
        assert_eq!(pin.project_id, project_id);
        let used = db
            .record_skill_use(&NewSkillUse {
                revision_id: &saved.revision_id,
                request_id: &request_id,
                session_id: Some("global-session"),
                role: "implementer",
                outcome: "SUCCESS",
                verified: true,
                evidence: "global skill applied",
            })
            .await
            .unwrap();
        assert_eq!(used.scope, SkillScope::Global);
        let uses = db.skill_uses(&saved.revision_id).await.unwrap();
        assert_eq!(uses.len(), 1);
        assert_eq!(uses[0].project_id, project_id);

        // A use addressed by request B cannot borrow request A's pin.
        insert_request(&db, &project_id, "request-other").await;
        let error = db
            .record_skill_use(&NewSkillUse {
                revision_id: &saved.revision_id,
                request_id: "request-other",
                session_id: Some("global-session"),
                role: "implementer",
                outcome: "SUCCESS",
                verified: true,
                evidence: "borrowed pin",
            })
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "got {error:?}");
        assert_eq!(db.skill_uses(&saved.revision_id).await.unwrap().len(), 1);

        // NULL project_id and incoherent project/request pairs fail in the DB.
        let null_insert = sqlx::query::query(
            "INSERT INTO skill_uses
             (id,revision_id,content_sha256,project_id,request_id,session_id,role,
              outcome,verified,evidence,dedupe_key,created_at)
             VALUES ('bad-null',?1,?2,NULL,?3,NULL,'implementer','SUCCESS',1,'e','k',?4)",
        )
        .bind(&saved.revision_id)
        .bind(&saved.content_sha256)
        .bind(&request_id)
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(null_insert.is_err());
        let incoherent_insert = sqlx::query::query(
            "INSERT INTO skill_uses
             (id,revision_id,content_sha256,project_id,request_id,session_id,role,
              outcome,verified,evidence,dedupe_key,created_at)
             VALUES ('bad-project',?1,?2,'other-project',?3,NULL,'implementer','SUCCESS',1,'e','k2',?4)",
        )
        .bind(&saved.revision_id)
        .bind(&saved.content_sha256)
        .bind(&request_id)
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(incoherent_insert.is_err());
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn identical_skill_uses_are_idempotent_and_do_not_auto_promote() {
        let path = temp_path("skill-use-dedupe");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let revision = save_active_revision(
            &db,
            &pack,
            &project_id,
            &request_id,
            "dedupe-skill",
            "dedupe-cap",
        )
        .await;
        db.pin_skill_revision(&NewSkillSessionPin {
            session_id: "dedupe-session",
            revision_id: &revision.revision_id,
            project_id: &project_id,
            request_id: Some(&request_id),
            role: "implementer",
        })
        .await
        .unwrap();
        let use_input = NewSkillUse {
            revision_id: &revision.revision_id,
            request_id: &request_id,
            session_id: Some("dedupe-session"),
            role: "implementer",
            outcome: "SUCCESS",
            verified: true,
            evidence: "identical evidence",
        };
        let first = db.record_skill_use(&use_input).await.unwrap();
        assert_eq!(first.scope, SkillScope::Run);
        let replay = db.record_skill_use(&use_input).await.unwrap();
        assert_eq!(replay.scope, SkillScope::Run);
        assert_eq!(db.skill_uses(&revision.revision_id).await.unwrap().len(), 1);
        assert_eq!(
            db.verified_skill_success_count(&revision.revision_id)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            db.skill_revision(&revision.revision_id)
                .await
                .unwrap()
                .scope,
            SkillScope::Run
        );

        let second = db
            .record_skill_use(&NewSkillUse {
                evidence: "distinct verified evidence",
                ..use_input
            })
            .await
            .unwrap();
        assert_eq!(second.scope, SkillScope::Project);
        let uses = db.skill_uses(&revision.revision_id).await.unwrap();
        assert_eq!(uses.len(), 2);
        assert_eq!(
            db.verified_skill_success_count(&revision.revision_id)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            uses.iter()
                .filter(|record| record.project_id == project_id)
                .count(),
            2
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn adopted_skills_include_all_pin_roles_and_surface_inactive_revisions() {
        let path = temp_path("skill-adopted-roles");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let campaign_id = "campaign-skill";
        let mut revisions = Vec::new();
        for (role, skill_id) in [
            ("implementer", "skill-impl"),
            ("repairer", "skill-repair"),
            ("reviewer", "skill-review"),
            ("verifier", "skill-verify"),
        ] {
            let revision = save_active_revision_variant(
                &db,
                &pack,
                &project_id,
                &request_id,
                skill_id,
                skill_id,
                role,
            )
            .await;
            db.pin_skill_revision(&NewSkillSessionPin {
                session_id: "role-session",
                revision_id: &revision.revision_id,
                project_id: &project_id,
                request_id: Some(&request_id),
                role,
            })
            .await
            .unwrap();
            revisions.push(revision);
        }
        let adopted = db.adopted_skills_for_campaign(campaign_id).await.unwrap();
        assert_eq!(adopted.len(), 4);
        for role_revision in &revisions {
            assert!(
                adopted
                    .iter()
                    .any(|skill| skill.revision_id == role_revision.revision_id)
            );
        }

        db.revoke_skill_revision(&revisions[1].revision_id, "unsafe")
            .await
            .unwrap();
        let error = db
            .adopted_skills_for_campaign(campaign_id)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Conflict(_)),
            "inactive adopted revision must surface as an error: {error:?}"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn skill_and_knowledge_gaps_dedupe_by_natural_key() {
        let path = temp_path("skill-gap-dedupe");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let gap = SkillGap {
            project_id: project_id.clone(),
            request_id: Some(request_id.clone()),
            work_unit_id: Some("unit-1".into()),
            role: "implementer".into(),
            capability: "sqlite-access".into(),
            library: Some("rusqlite".into()),
            reason: SkillGapReason::NoActiveRevision,
            candidate_revision_ids: vec!["rev-a".into()],
            pinned_libraries: vec!["rusqlite".into()],
        };
        let first = db
            .record_skill_gap(&NewSkillGapRecord { gap: &gap })
            .await
            .unwrap();
        let replay = db
            .record_skill_gap(&NewSkillGapRecord { gap: &gap })
            .await
            .unwrap();
        assert_eq!(first.id, replay.id);
        assert_eq!(db.skill_gaps(Some(&project_id)).await.unwrap().len(), 1);
        let mut other = gap.clone();
        other.capability = "other-capability".into();
        let second = db
            .record_skill_gap(&NewSkillGapRecord { gap: &other })
            .await
            .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(db.skill_gaps(Some(&project_id)).await.unwrap().len(), 2);

        let knowledge_gap = crate::knowledge::KnowledgeGap {
            library: "chrono".into(),
            query: "format timestamps".into(),
            reasons: vec!["named in objective".into()],
            manifest_version: Some("*".into()),
            evidence_refs: vec!["Cargo.toml".into()],
        };
        let knowledge_input = NewKnowledgeGapRecord {
            project_id: &project_id,
            request_id: Some(&request_id),
            work_unit_id: Some("unit-1"),
            role: Some("implementer"),
            gap: &knowledge_gap,
        };
        let first_knowledge = db.record_knowledge_gap(&knowledge_input).await.unwrap();
        let replay_knowledge = db.record_knowledge_gap(&knowledge_input).await.unwrap();
        assert_eq!(first_knowledge.id, replay_knowledge.id);
        assert_eq!(db.knowledge_gaps(Some(&project_id)).await.unwrap().len(), 1);
        let mut other_knowledge = knowledge_gap.clone();
        other_knowledge.query = "other query".into();
        db.record_knowledge_gap(&NewKnowledgeGapRecord {
            gap: &other_knowledge,
            ..knowledge_input
        })
        .await
        .unwrap();
        assert_eq!(db.knowledge_gaps(Some(&project_id)).await.unwrap().len(), 2);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn revision_load_verifies_integrity_and_events_reject_incoherent_transitions() {
        let path = temp_path("skill-event-guards");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let revision = save_active_revision(
            &db,
            &pack,
            &project_id,
            &request_id,
            "guard-skill",
            "guard-cap",
        )
        .await;

        // Direct incoherent event is rejected: REVOKED event cannot carry ACTIVE.
        let now = Utc::now().to_rfc3339();
        let invalid = sqlx::query::query(
            "INSERT INTO skill_revision_events
             (id,revision_id,sequence,event_type,status,scope,actor,reason,created_at)
             VALUES ('bad-revoked',?1,2,'REVOKED','ACTIVE','RUN','core','bad',?2)",
        )
        .bind(&revision.revision_id)
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(invalid.is_err(), "REVOKED with ACTIVE must fail closed");

        db.revoke_skill_revision(&revision.revision_id, "unsafe")
            .await
            .unwrap();
        let revoked = db.skill_revision(&revision.revision_id).await.unwrap();
        assert_eq!(revoked.status, SkillStatus::Revoked);
        let reactivate_event = sqlx::query::query(
            "INSERT INTO skill_revision_events
             (id,revision_id,sequence,event_type,status,scope,actor,reason,created_at)
             VALUES ('bad-activate',?1,3,'ACTIVATED','ACTIVE','RUN','core','bad',?2)",
        )
        .bind(&revision.revision_id)
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(
            reactivate_event.is_err(),
            "REVOKED -> ACTIVE must fail closed"
        );
        assert!(
            db.activate_skill_revision(&revision.revision_id, "core")
                .await
                .is_err()
        );

        // Loading a revision with tampered content fails verification with a typed error.
        sqlx::query::query("DROP TRIGGER skill_revisions_immutable_update")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("UPDATE skill_revisions SET content='tampered' WHERE revision_id=?1")
            .bind(&revision.revision_id)
            .execute(&db.pool)
            .await
            .unwrap();
        let error = db.skill_revision(&revision.revision_id).await.unwrap_err();
        assert!(matches!(error, Error::SkillRegistry(_)), "got {error:?}");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn session_pins_allow_one_revision_per_skill_per_session() {
        let path = temp_path("skill-pin-unique");
        let db = Database::open(&path).await.unwrap();
        let (project_id, request_id) = seed_project_and_request(&db).await;
        let pack = knowledge_pack();
        db.save_agentic_knowledge_pack(&NewAgenticKnowledgePack {
            request_id: &request_id,
            project_id: &project_id,
            pack: &pack,
            provider: "CONTEXT7_MCP",
            source_url: &pack.sources[0].url,
        })
        .await
        .unwrap();
        let first = save_active_revision_variant(
            &db,
            &pack,
            &project_id,
            &request_id,
            "pinned-skill",
            "pinned-cap",
            "one",
        )
        .await;
        let second = save_active_revision_variant(
            &db,
            &pack,
            &project_id,
            &request_id,
            "pinned-skill",
            "pinned-cap",
            "two",
        )
        .await;
        assert_ne!(first.revision_id, second.revision_id);
        db.pin_skill_revision(&NewSkillSessionPin {
            session_id: "pin-session",
            revision_id: &first.revision_id,
            project_id: &project_id,
            request_id: Some(&request_id),
            role: "implementer",
        })
        .await
        .unwrap();
        let conflict = db
            .pin_skill_revision(&NewSkillSessionPin {
                session_id: "pin-session",
                revision_id: &second.revision_id,
                project_id: &project_id,
                request_id: Some(&request_id),
                role: "implementer",
            })
            .await
            .unwrap_err();
        assert!(matches!(conflict, Error::Conflict(_)));
        let raw_duplicate = sqlx::query::query(
            "INSERT INTO skill_session_pins
             (session_id,revision_id,content_sha256,skill_id,project_id,request_id,role,pinned_at)
             VALUES ('pin-session',?1,?2,'pinned-skill',?3,?4,'implementer',?5)",
        )
        .bind(&second.revision_id)
        .bind(&second.content_sha256)
        .bind(&project_id)
        .bind(&request_id)
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await;
        assert!(
            raw_duplicate.is_err(),
            "session/skill unique index must reject duplicates"
        );
        assert!(
            db.pin_skill_revision(&NewSkillSessionPin {
                session_id: "bad\nsession",
                revision_id: &second.revision_id,
                project_id: &project_id,
                request_id: Some(&request_id),
                role: "implementer",
            })
            .await
            .is_err()
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn migration_0127_upgrades_legacy_registry_integrity() {
        let path = temp_path("skill-upgrade-0127");
        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-migrations-pre0127-{}", Uuid::new_v4()));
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
            if version < 127 && name.ends_with(".sql") {
                std::fs::copy(entry.path(), subset.join(name.as_ref())).unwrap();
            }
        }
        let options = sqlx_sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = sqlx_sqlite::SqlitePoolOptions::new()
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
        let now = Utc::now().to_rfc3339();
        let mut connection = pool.acquire().await.unwrap();
        sqlx::query::query("PRAGMA foreign_keys=OFF")
            .execute(&mut *connection)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project-legacy','/legacy',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO intake_requests
             (id,project_id,objective,mode,profile_id,profile_revision_id,profile_revision,
              profile_hash,profile_name,action_id,delegation_id,lead_request_id,campaign_id,
              submission_json,submission_hash,idempotency_key,created_at,updated_at)
             VALUES ('request-legacy','project-legacy','objective','REVIEW_PLAN',
                     'profile','profile-revision',1,'hash','profile','action','delegation',
                     'lead',NULL,'{}','hash','intake-legacy',?1,?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        let content = "legacy global content";
        let content_sha = sha256_hex_db(content.as_bytes());
        sqlx::query::query(
            "INSERT INTO skill_revisions
             (revision_id,skill_id,project_id,request_id,name,description,capability,
              content,content_sha256,sections_json,source_refs_json,provenance,license,
              compatibility_json,review_after,expires_at,created_at,supersedes_revision_id,
              owner_approved_by,initial_status,initial_scope,source_kind,legacy_id)
             VALUES ('rev-global-legacy','global-skill',NULL,NULL,'Global','desc','global-cap',
                     ?1,?2,'{\"purpose\":\"purpose\",\"bestPractices\":[\"bp\"]}','[]',
                     'OFFICIAL_DOCUMENTATION','MIT',
                     '{\"languages\":[\"rust\"],\"frameworks\":[],\"versions\":[]}',
                     '2027-01-01T00:00:00Z',NULL,?3,NULL,NULL,'CANDIDATE','GLOBAL','PROPOSAL',NULL)",
        )
        .bind(content)
        .bind(&content_sha)
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO skill_revision_events
             (id,revision_id,sequence,event_type,status,scope,actor,reason,license_reviewed_at,
              license_reviewed_by,reviewed_license,created_at)
             VALUES ('event-legacy','rev-global-legacy',1,'CREATED','CANDIDATE','GLOBAL',
                     'migration:0124','migrated',?1,NULL,'MIT',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO skill_uses
             (id,revision_id,content_sha256,project_id,request_id,session_id,role,outcome,
              verified,evidence,created_at)
             VALUES ('use-a','rev-global-legacy',?1,'project-legacy','request-legacy','s1',
                     'implementer','SUCCESS',1,'same evidence',?2),
                    ('use-b','rev-global-legacy',?1,'project-legacy','request-legacy','s1',
                     'implementer','SUCCESS',1,'same evidence',?2)",
        )
        .bind(&content_sha)
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO skill_gaps
             (id,project_id,request_id,work_unit_id,role,capability,library,reason,
              candidate_revision_ids_json,pinned_libraries_json,created_at)
             VALUES ('gap-a','project-legacy','request-legacy',NULL,'implementer','cap','lib',
                     'NO_ACTIVE_REVISION','[]','[]',?1),
                    ('gap-b','project-legacy','request-legacy',NULL,'implementer','cap','lib',
                     'NO_ACTIVE_REVISION','[]','[]',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO knowledge_gaps
             (id,project_id,request_id,work_unit_id,role,library,query,reasons_json,
              manifest_version,evidence_refs_json,created_at)
             VALUES ('kgap-a','project-legacy','request-legacy',NULL,'implementer','chrono',
                     'query','[\"reason\"]',NULL,'[]',?1),
                    ('kgap-b','project-legacy','request-legacy',NULL,'implementer','chrono',
                     'query','[\"reason\"]',NULL,'[]',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO skill_session_pins
             (session_id,revision_id,content_sha256,skill_id,project_id,request_id,role,pinned_at)
             VALUES ('session-legacy','rev-global-legacy',?1,'global-skill','project-legacy',
                     'request-legacy','implementer',?2)",
        )
        .bind(&content_sha)
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO skill_refresh_requests
             (id,target,project_id,supersedes_revision_id,reason,status,created_at)
             VALUES ('refresh-legacy','global-skill','project-legacy','rev-global-legacy',
                     'legacy queued','QUEUED',?1)",
        )
        .bind(&now)
        .execute(&mut *connection)
        .await
        .unwrap();
        drop(connection);
        pool.close().await;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        let db = Database::open(&path).await.unwrap();
        let (reviewed_by,): (Option<String>,) = sqlx::query_as::query_as(
            "SELECT license_reviewed_by FROM skill_revision_events WHERE id='event-legacy'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(reviewed_by.as_deref(), Some("migration:0124"));
        let uses = db.skill_uses("rev-global-legacy").await.unwrap();
        assert_eq!(uses.len(), 1, "identical legacy uses are deduplicated");
        assert_eq!(uses[0].project_id, "project-legacy");
        let gaps = db.skill_gaps(Some("project-legacy")).await.unwrap();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].id, "gap-a");
        let knowledge_gaps = db.knowledge_gaps(Some("project-legacy")).await.unwrap();
        assert_eq!(knowledge_gaps.len(), 1);
        assert_eq!(knowledge_gaps[0].id, "kgap-a");

        // Re-recording the same natural gap reuses the migrated row.
        let same_gap = SkillGap {
            project_id: "project-legacy".into(),
            request_id: Some("request-legacy".into()),
            work_unit_id: None,
            role: "implementer".into(),
            capability: "cap".into(),
            library: Some("lib".into()),
            reason: SkillGapReason::NoActiveRevision,
            candidate_revision_ids: vec![],
            pinned_libraries: vec![],
        };
        let replay_gap = db
            .record_skill_gap(&NewSkillGapRecord { gap: &same_gap })
            .await
            .unwrap();
        assert_eq!(replay_gap.id, "gap-a");
        assert_eq!(
            db.skill_gaps(Some("project-legacy")).await.unwrap().len(),
            1
        );

        let requests = db.skill_refresh_requests().await.unwrap();
        let legacy_request = requests
            .iter()
            .find(|request| request.id == "refresh-legacy")
            .unwrap();
        assert_eq!(legacy_request.status, "QUEUED");
        assert!(legacy_request.claimed_at.is_none());
        assert!(legacy_request.completed_at.is_none());
        let claimed = db
            .claim_skill_refresh_requests(1, "2026-12-24T00:00:00Z")
            .await
            .unwrap();
        assert_eq!(claimed[0].id, "refresh-legacy");
        let done = db
            .complete_skill_refresh_request("refresh-legacy", "DONE", "2026-12-24T00:01:00Z")
            .await
            .unwrap();
        assert_eq!(done.status, "DONE");
        assert!(done.claimed_at.is_some());
        assert!(done.completed_at.is_some());

        let bad_event = sqlx::query::query(
            "INSERT INTO skill_revision_events
             (id,revision_id,sequence,event_type,status,scope,actor,reason,created_at)
             VALUES ('bad','rev-global-legacy',2,'REVOKED','ACTIVE','GLOBAL','core','bad',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(bad_event.is_err());
        let bad_transition = sqlx::query::query(
            "UPDATE skill_refresh_requests SET status='FAILED',completed_at=?1
             WHERE id='refresh-legacy'",
        )
        .bind(&now)
        .execute(&db.pool)
        .await;
        assert!(bad_transition.is_err());
        db.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_file(path);
    }
}
