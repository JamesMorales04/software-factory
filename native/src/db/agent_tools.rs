//! Durable S2d state: acquisition policy revisions, trusted catalog, temporary
//! grants, owner requests and the deterministic missing-tool resolution.
//!
//! Every mutation is Core-owned. A model cannot call these helpers directly;
//! the Worker only presents an exact `grant_id` that Core issued and revalidates
//! before executing a gateway call.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::{SecondsFormat, TimeZone, Utc};
use serde_json::Value;
use sqlx::Row;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

use crate::agent_handoff::{EvidenceRef, HandoffState, HandoffTask};
use crate::agent_runtime::routing::{RoutingDecision, RoutingSnapshot};
use crate::agent_runtime::{lead_handoff_context, routing_handoff};
use crate::agent_tools::{
    AgentToolAcquisitionPolicy, AgentToolCatalogEntry, AgentToolCatalogSource,
    AgentToolCatalogSourceKind, AgentToolError, AgentToolGrant, AgentToolGrantPolicyView,
    AgentToolGrantState, AgentToolOwnerRequestRecord, AgentToolPolicyAuditEntry,
    AgentToolRequestInput, AgentToolRequestRecord, AgentToolRequestResolution,
    AgentToolRequestState, CompiledSessionTools, MissingToolAction, ToolCapabilityClass,
    ToolGrantScope, ToolPolicyScopeRef, compile_session_tools, grant_sha256,
    normalize_grant_scope_for_class, policy_source_manifest, schema_sha256,
    validate_gateway_grant_call, validate_tool_schema, write_scoped_grant_paths,
};

use super::{Database, Error};

const OWNER_REQUEST_TTL_SECS: i64 = 86_400;
const REPLAN_DISPATCH_LEASE_MS: i64 = 60_000;

fn map_sql(error: sqlx::Error) -> Error {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            Error::Conflict("agent tool record already exists")
        }
        sqlx::Error::Database(database) if database.is_foreign_key_violation() => Error::AgentTool(
            AgentToolError::Invalid("agent tool record references an unknown identity"),
        ),
        _ => Error::Sqlx(error),
    }
}

fn timestamp(now_ms: i64) -> String {
    Utc.timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Utc::now)
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn parse_json<T: serde::de::DeserializeOwned>(text: &str, field: &'static str) -> Result<T, Error> {
    serde_json::from_str(text).map_err(|_| Error::Conflict(field))
}

fn encode<T: serde::Serialize>(value: &T, field: &'static str) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|_| Error::Conflict(field))
}

fn parse_classes(text: &str, field: &'static str) -> Result<Vec<ToolCapabilityClass>, Error> {
    let values: Vec<String> = parse_json(text, field)?;
    values
        .iter()
        .map(|value| {
            ToolCapabilityClass::parse(value)
                .ok_or(Error::Conflict("stored agent tool capability class"))
        })
        .collect()
}

struct PolicyRevisionRow {
    policy: AgentToolAcquisitionPolicy,
    source_manifest: BTreeMap<String, String>,
    created_by: String,
    reason: String,
    created_at: String,
    revision: u32,
}

fn policy_revision_row(row: &sqlx_sqlite::SqliteRow) -> Result<PolicyRevisionRow, Error> {
    let trusted_sources: Vec<String> = parse_json(
        row.try_get("trusted_sources_json")?,
        "agent tool policy sources",
    )?;
    let policy = AgentToolAcquisitionPolicy {
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        trusted_sources,
        auto_grant_classes: parse_classes(
            row.try_get("auto_grant_classes_json")?,
            "agent tool policy auto classes",
        )?,
        owner_grant_classes: parse_classes(
            row.try_get("owner_grant_classes_json")?,
            "agent tool policy owner classes",
        )?,
        max_grants_per_attempt: row
            .try_get::<Option<i64>, _>("max_grants_per_attempt")?
            .map(|value| {
                u32::try_from(value).map_err(|_| Error::Conflict("stored agent tool grant bound"))
            })
            .transpose()?,
        grant_ttl_secs: u32::try_from(row.try_get::<i64, _>("grant_ttl_secs")?)
            .map_err(|_| Error::Conflict("stored agent tool grant TTL"))?,
        max_ttl_secs: u32::try_from(row.try_get::<i64, _>("max_ttl_secs")?)
            .map_err(|_| Error::Conflict("stored agent tool max TTL"))?,
        max_replans_before_escalation: row
            .try_get::<Option<i64>, _>("max_replans_before_escalation")?
            .map(|value| {
                u32::try_from(value).map_err(|_| Error::Conflict("stored agent tool replan bound"))
            })
            .transpose()?,
        on_missing_tool: MissingToolAction::parse(row.try_get("on_missing_tool")?)
            .ok_or(Error::Conflict("stored agent tool missing-tool action"))?,
    };
    Ok(PolicyRevisionRow {
        policy,
        source_manifest: parse_json(
            row.try_get("source_manifest_json")?,
            "agent tool policy manifest",
        )?,
        created_by: row.try_get("created_by")?,
        reason: row.try_get("reason")?,
        created_at: row.try_get("created_at")?,
        revision: u32::try_from(row.try_get::<i64, _>("revision")?)
            .map_err(|_| Error::Conflict("stored agent tool policy revision"))?,
    })
}

struct HeadRow {
    current_revision: u32,
    default_revision: u32,
}

async fn load_head(
    connection: &mut SqliteConnection,
    scope: &ToolPolicyScopeRef,
) -> Result<Option<HeadRow>, Error> {
    let row = sqlx::query::query(
        "SELECT current_revision,default_revision
         FROM agent_tool_grant_policy_heads
         WHERE scope_kind=?1 AND scope_id=?2",
    )
    .bind(scope.kind())
    .bind(scope.id())
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(HeadRow {
        current_revision: u32::try_from(row.try_get::<i64, _>("current_revision")?)
            .map_err(|_| Error::Conflict("agent tool policy head"))?,
        default_revision: u32::try_from(row.try_get::<i64, _>("default_revision")?)
            .map_err(|_| Error::Conflict("agent tool policy head"))?,
    }))
}

async fn load_revision(
    connection: &mut SqliteConnection,
    scope: &ToolPolicyScopeRef,
    revision: u32,
) -> Result<Option<PolicyRevisionRow>, Error> {
    let row = sqlx::query::query(
        "SELECT revision,enabled,trusted_sources_json,auto_grant_classes_json,
                owner_grant_classes_json,max_grants_per_attempt,grant_ttl_secs,
                max_ttl_secs,max_replans_before_escalation,on_missing_tool,
                source_manifest_json,created_by,reason,created_at
         FROM agent_tool_grant_policy_revisions
         WHERE scope_kind=?1 AND scope_id=?2 AND revision=?3",
    )
    .bind(scope.kind())
    .bind(scope.id())
    .bind(i64::from(revision))
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(policy_revision_row).transpose()
}

async fn active_policy_view(
    connection: &mut SqliteConnection,
    requested_scope: &ToolPolicyScopeRef,
) -> Result<AgentToolGrantPolicyView, Error> {
    let mut view_scope = requested_scope.clone();
    let mut inherited = false;
    let head = match load_head(connection, requested_scope).await? {
        Some(head) => head,
        None => {
            if matches!(requested_scope, ToolPolicyScopeRef::Campaign { .. }) {
                inherited = true;
                view_scope = ToolPolicyScopeRef::Deployment;
                load_head(connection, &view_scope)
                    .await?
                    .ok_or(Error::Conflict("agent tool deployment policy is missing"))?
            } else {
                return Err(Error::Conflict("agent tool deployment policy is missing"));
            }
        }
    };
    let current = load_revision(connection, &view_scope, head.current_revision)
        .await?
        .ok_or(Error::Conflict("agent tool policy revision is missing"))?;
    let default = load_revision(connection, &view_scope, head.default_revision)
        .await?
        .ok_or(Error::Conflict("agent tool policy default is missing"))?;
    Ok(AgentToolGrantPolicyView {
        policy: current.policy,
        default_policy: default.policy,
        scope: requested_scope.clone(),
        inherited,
        revision: current.revision,
        default_revision: default.revision,
        created_by: current.created_by,
        reason: current.reason,
        source_manifest: current.source_manifest,
        created_at: current.created_at,
        default_created_at: default.created_at,
    })
}

pub(super) async fn catalog_entries_in(
    connection: &mut SqliteConnection,
) -> Result<Vec<AgentToolCatalogEntry>, Error> {
    let rows = sqlx::query::query(
        "SELECT tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
                scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
                enabled,registered_by,registered_at
         FROM agent_tool_catalog_entries ORDER BY tool_id",
    )
    .fetch_all(&mut *connection)
    .await?;
    rows.iter().map(catalog_entry_from_row).collect()
}

fn catalog_entry_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgentToolCatalogEntry, Error> {
    let schema_json: String = row.try_get("schema_json")?;
    let schema: Value = parse_json(&schema_json, "agent tool catalog schema")?;
    validate_tool_schema(&schema).map_err(Error::AgentTool)?;
    let digest: String = row.try_get("schema_sha256")?;
    if schema_sha256(&schema) != digest {
        return Err(Error::Conflict("agent tool catalog schema digest mismatch"));
    }
    let entry = AgentToolCatalogEntry {
        tool_id: row.try_get("tool_id")?,
        source_id: row.try_get("source_id")?,
        capability_class: ToolCapabilityClass::parse(row.try_get("capability_class")?)
            .ok_or(Error::Conflict("agent tool catalog class"))?,
        read_only: row.try_get::<i64, _>("read_only")? != 0,
        side_effects: row.try_get::<i64, _>("side_effects")? != 0,
        schema_json: schema,
        schema_sha256: digest,
        default_scope: parse_json(
            row.try_get("default_scope_json")?,
            "agent tool catalog scope",
        )?,
        roles: parse_json(row.try_get("roles_json")?, "agent tool catalog roles")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        tool_kind: crate::tool_registry::ToolKind::parse(row.try_get("tool_kind")?)
            .ok_or(Error::Conflict("agent tool catalog kind"))?,
        scope_requirement: crate::tool_registry::ToolScopeRequirement::parse(
            row.try_get("scope_requirement")?,
        )
        .ok_or(Error::Conflict("agent tool catalog scope requirement"))?,
        registered_by: row.try_get("registered_by")?,
        registered_at: row.try_get("registered_at")?,
    };
    entry.validate().map_err(Error::AgentTool)?;
    Ok(entry)
}

async fn catalog_source_in(
    connection: &mut SqliteConnection,
    source_id: &str,
) -> Result<Option<AgentToolCatalogSource>, Error> {
    let row = sqlx::query::query(
        "SELECT source_id,source_kind,display_name,source_uri,trusted,revision,
                registered_by,registered_at,reason
         FROM agent_tool_catalog_sources WHERE source_id=?1",
    )
    .bind(source_id)
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(catalog_source_from_row).transpose()
}

fn catalog_source_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgentToolCatalogSource, Error> {
    Ok(AgentToolCatalogSource {
        source_id: row.try_get("source_id")?,
        source_kind: AgentToolCatalogSourceKind::parse(row.try_get("source_kind")?)
            .ok_or(Error::Conflict("agent tool catalog source kind"))?,
        display_name: row.try_get("display_name")?,
        source_uri: row.try_get("source_uri")?,
        trusted: row.try_get::<i64, _>("trusted")? != 0,
        revision: u32::try_from(row.try_get::<i64, _>("revision")?)
            .map_err(|_| Error::Conflict("agent tool catalog source revision"))?,
        registered_by: row.try_get("registered_by")?,
        registered_at: row.try_get("registered_at")?,
        reason: row.try_get("reason")?,
    })
}

async fn trusted_source_ids(connection: &mut SqliteConnection) -> Result<BTreeSet<String>, Error> {
    let rows = sqlx::query::query(
        "SELECT source_id FROM agent_tool_catalog_sources WHERE trusted=1 ORDER BY source_id",
    )
    .fetch_all(&mut *connection)
    .await?;
    rows.iter()
        .map(|row| Ok(row.try_get::<String, _>("source_id")?))
        .collect()
}

async fn grant_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgentToolGrant, Error> {
    let grant = AgentToolGrant {
        grant_id: row.try_get("grant_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        attempt_id: row.try_get("attempt_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        tool_id: row.try_get("tool_id")?,
        source_id: row.try_get("source_id")?,
        capability_class: ToolCapabilityClass::parse(row.try_get("capability_class")?)
            .ok_or(Error::Conflict("agent tool grant class"))?,
        scope: parse_json(row.try_get("scope_json")?, "agent tool grant scope")?,
        policy_revision: u32::try_from(row.try_get::<i64, _>("policy_revision")?)
            .map_err(|_| Error::Conflict("agent tool grant policy revision"))?,
        issued_by: row.try_get("issued_by")?,
        issued_at: row.try_get("issued_at")?,
        expires_at: row.try_get("expires_at")?,
        expires_at_ms: row.try_get("expires_at_ms")?,
        state: AgentToolGrantState::parse(row.try_get("state")?)
            .ok_or(Error::Conflict("agent tool grant state"))?,
        request_id: row.try_get("request_id")?,
        owner_request_id: row.try_get("owner_request_id")?,
        consumed_at: row.try_get("consumed_at")?,
        revoked_at: row.try_get("revoked_at")?,
        revoke_reason: row.try_get("revoke_reason")?,
        grant_sha256: row.try_get("grant_sha256")?,
    };
    let digest = grant_sha256(
        &grant.campaign_id,
        &grant.operation_id,
        &grant.role,
        &grant.session_id,
        &grant.attempt_id,
        grant.work_unit_id.as_deref(),
        &grant.tool_id,
        &grant.source_id,
        grant.capability_class,
        &grant.scope,
        grant.policy_revision,
        &grant.issued_at,
        &grant.expires_at,
    );
    if digest != grant.grant_sha256 {
        return Err(Error::Conflict("agent tool grant digest mismatch"));
    }
    Ok(grant)
}

const GRANT_COLUMNS: &str = "grant_id,campaign_id,operation_id,role,session_id,attempt_id,\
     work_unit_id,tool_id,source_id,capability_class,scope_json,policy_revision,issued_by,\
     issued_at,expires_at,expires_at_ms,state,request_id,owner_request_id,consumed_at,\
     revoked_at,revoke_reason,grant_sha256";

async fn grant_in(
    connection: &mut SqliteConnection,
    grant_id: &str,
) -> Result<Option<AgentToolGrant>, Error> {
    let query = format!("SELECT {GRANT_COLUMNS} FROM agent_tool_grants WHERE grant_id=?1");
    let row = sqlx::query::query(&query)
        .bind(grant_id)
        .fetch_optional(&mut *connection)
        .await?;
    match row {
        Some(row) => Ok(Some(grant_from_row(&row).await?)),
        None => Ok(None),
    }
}

async fn expire_grants_in(connection: &mut SqliteConnection, now_ms: i64) -> Result<u64, Error> {
    let now_text = timestamp(now_ms);
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_audit
         (audit_id,grant_id,action,actor,reason,created_at)
         SELECT 'audit-'||lower(hex(randomblob(16))),grant_id,'EXPIRE','CORE',
                'temporary grant TTL elapsed',?2
         FROM agent_tool_grants
         WHERE state='ACTIVE' AND expires_at_ms<=?1",
    )
    .bind(now_ms)
    .bind(&now_text)
    .execute(&mut *connection)
    .await?;
    let result = sqlx::query::query(
        "UPDATE agent_tool_grants SET state='EXPIRED'
         WHERE state='ACTIVE' AND expires_at_ms<=?1",
    )
    .bind(now_ms)
    .execute(&mut *connection)
    .await?;
    Ok(result.rows_affected())
}

async fn insert_grant_audit(
    connection: &mut SqliteConnection,
    grant_id: &str,
    action: &str,
    actor: &str,
    reason: &str,
    now_ms: i64,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_audit
         (audit_id,grant_id,action,actor,reason,created_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
    )
    .bind(format!("audit-{}", Uuid::new_v4()))
    .bind(grant_id)
    .bind(action)
    .bind(actor)
    .bind(reason)
    .bind(timestamp(now_ms))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

struct GrantIssue<'a> {
    campaign_id: &'a str,
    operation_id: &'a str,
    role: &'a str,
    session_id: &'a str,
    attempt_id: &'a str,
    work_unit_id: Option<&'a str>,
    entry: &'a AgentToolCatalogEntry,
    scope: &'a ToolGrantScope,
    policy_revision: u32,
    ttl_secs: u32,
    request_id: Option<&'a str>,
    owner_request_id: Option<&'a str>,
    now_ms: i64,
}

async fn insert_grant_in(
    connection: &mut SqliteConnection,
    issue: GrantIssue<'_>,
) -> Result<AgentToolGrant, Error> {
    let grant_id = format!("grant-{}", Uuid::new_v4());
    let issued_at = timestamp(issue.now_ms);
    let expires_at_ms = issue
        .now_ms
        .checked_add(i64::from(issue.ttl_secs).saturating_mul(1_000))
        .ok_or(Error::Conflict("agent tool grant expiry overflow"))?;
    let expires_at = timestamp(expires_at_ms);
    let scope_json = encode(issue.scope, "agent tool grant scope")?;
    let digest = grant_sha256(
        issue.campaign_id,
        issue.operation_id,
        issue.role,
        issue.session_id,
        issue.attempt_id,
        issue.work_unit_id,
        &issue.entry.tool_id,
        &issue.entry.source_id,
        issue.entry.capability_class,
        issue.scope,
        issue.policy_revision,
        &issued_at,
        &expires_at,
    );
    sqlx::query::query(
        "INSERT INTO agent_tool_grants
         (grant_id,campaign_id,operation_id,role,session_id,attempt_id,work_unit_id,
          tool_id,source_id,capability_class,scope_json,policy_revision,issued_by,
          issued_at,expires_at,expires_at_ms,state,request_id,owner_request_id,
          consumed_at,revoked_at,revoke_reason,grant_sha256)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'CORE',?13,?14,?15,
                 'ACTIVE',?16,?17,NULL,NULL,NULL,?18)",
    )
    .bind(&grant_id)
    .bind(issue.campaign_id)
    .bind(issue.operation_id)
    .bind(issue.role)
    .bind(issue.session_id)
    .bind(issue.attempt_id)
    .bind(issue.work_unit_id)
    .bind(&issue.entry.tool_id)
    .bind(&issue.entry.source_id)
    .bind(issue.entry.capability_class.as_str())
    .bind(&scope_json)
    .bind(i64::from(issue.policy_revision))
    .bind(&issued_at)
    .bind(&expires_at)
    .bind(expires_at_ms)
    .bind(issue.request_id)
    .bind(issue.owner_request_id)
    .bind(&digest)
    .execute(&mut *connection)
    .await
    .map_err(map_sql)?;
    insert_grant_audit(
        connection,
        &grant_id,
        "ISSUE",
        "CORE",
        "deterministic Core grant issuance",
        issue.now_ms,
    )
    .await?;
    grant_in(connection, &grant_id)
        .await?
        .ok_or(Error::Conflict("agent tool grant disappeared after insert"))
}

async fn grant_count_for_attempt(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<u32, Error> {
    let (count,): (i64,) =
        sqlx::query_as::query_as("SELECT COUNT(*) FROM agent_tool_grants WHERE attempt_id=?1")
            .bind(attempt_id)
            .fetch_one(&mut *connection)
            .await?;
    u32::try_from(count).map_err(|_| Error::Conflict("agent tool grant count"))
}

async fn active_grant_for(
    connection: &mut SqliteConnection,
    attempt_id: &str,
    tool_id: &str,
    now_ms: i64,
) -> Result<Option<AgentToolGrant>, Error> {
    let query = format!(
        "SELECT {GRANT_COLUMNS} FROM agent_tool_grants
         WHERE attempt_id=?1 AND tool_id=?2 AND state='ACTIVE' AND expires_at_ms>?3"
    );
    let row = sqlx::query::query(&query)
        .bind(attempt_id)
        .bind(tool_id)
        .bind(now_ms)
        .fetch_optional(&mut *connection)
        .await?;
    match row {
        Some(row) => Ok(Some(grant_from_row(&row).await?)),
        None => Ok(None),
    }
}

async fn request_by_handoff(
    connection: &mut SqliteConnection,
    handoff_id: &str,
) -> Result<Option<AgentToolRequestRecord>, Error> {
    let row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT request_id FROM agent_tool_requests WHERE replan_handoff_id=?1 LIMIT 1",
    )
    .bind(handoff_id)
    .fetch_optional(&mut *connection)
    .await?;
    match row {
        Some((request_id,)) => request_in(connection, &request_id).await,
        None => Ok(None),
    }
}

async fn request_in(
    connection: &mut SqliteConnection,
    request_id: &str,
) -> Result<Option<AgentToolRequestRecord>, Error> {
    let row = sqlx::query::query(
        "SELECT request_id,campaign_id,operation_id,role,session_id,attempt_id,
                work_unit_id,tool_id,capability_class,requested_scope_json,request_key,
                reason,reason_code,state,replan_count,policy_revision,grant_id,
                owner_request_id,replan_handoff_id,created_at,updated_at
         FROM agent_tool_requests WHERE request_id=?1",
    )
    .bind(request_id)
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(request_from_row).transpose()
}

fn request_from_row(row: &sqlx_sqlite::SqliteRow) -> Result<AgentToolRequestRecord, Error> {
    Ok(AgentToolRequestRecord {
        request_id: row.try_get("request_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        attempt_id: row.try_get("attempt_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        tool_id: row.try_get("tool_id")?,
        capability_class: row
            .try_get::<Option<String>, _>("capability_class")?
            .map(|value| {
                ToolCapabilityClass::parse(&value)
                    .ok_or(Error::Conflict("agent tool request class"))
            })
            .transpose()?,
        requested_scope: parse_json(
            row.try_get("requested_scope_json")?,
            "agent tool request scope",
        )?,
        request_key: row.try_get("request_key")?,
        reason: row.try_get("reason")?,
        reason_code: row.try_get("reason_code")?,
        state: AgentToolRequestState::parse(row.try_get("state")?)
            .ok_or(Error::Conflict("agent tool request state"))?,
        replan_count: u32::try_from(row.try_get::<i64, _>("replan_count")?)
            .map_err(|_| Error::Conflict("agent tool replan count"))?,
        policy_revision: u32::try_from(row.try_get::<i64, _>("policy_revision")?)
            .map_err(|_| Error::Conflict("agent tool request policy revision"))?,
        grant_id: row.try_get("grant_id")?,
        owner_request_id: row.try_get("owner_request_id")?,
        replan_handoff_id: row.try_get("replan_handoff_id")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn owner_request_from_row(
    row: &sqlx_sqlite::SqliteRow,
) -> Result<AgentToolOwnerRequestRecord, Error> {
    Ok(AgentToolOwnerRequestRecord {
        owner_request_id: row.try_get("owner_request_id")?,
        request_id: row.try_get("request_id")?,
        campaign_id: row.try_get("campaign_id")?,
        tool_id: row.try_get("tool_id")?,
        capability_class: row
            .try_get::<Option<String>, _>("capability_class")?
            .map(|value| {
                ToolCapabilityClass::parse(&value)
                    .ok_or(Error::Conflict("agent tool Owner request class"))
            })
            .transpose()?,
        requested_scope: parse_json(
            row.try_get("requested_scope_json")?,
            "agent tool Owner request scope",
        )?,
        policy_revision: u32::try_from(row.try_get::<i64, _>("policy_revision")?)
            .map_err(|_| Error::Conflict("agent tool Owner request revision"))?,
        state: row.try_get("state")?,
        decided_by: row.try_get("decided_by")?,
        decided_at: row.try_get("decided_at")?,
        decision_reason: row.try_get("decision_reason")?,
        created_at: row.try_get("created_at")?,
        expires_at: row.try_get("expires_at")?,
    })
}

async fn owner_request_in(
    connection: &mut SqliteConnection,
    owner_request_id: &str,
) -> Result<Option<AgentToolOwnerRequestRecord>, Error> {
    let row = sqlx::query::query(
        "SELECT owner_request_id,request_id,campaign_id,tool_id,capability_class,
                requested_scope_json,policy_revision,state,decided_by,decided_at,
                decision_reason,created_at,expires_at
         FROM agent_tool_owner_requests WHERE owner_request_id=?1",
    )
    .bind(owner_request_id)
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(owner_request_from_row).transpose()
}

async fn write_owner_request(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    input: &AgentToolRequestInput,
    request_id: &str,
    policy_revision: u32,
    scope: &ToolGrantScope,
    at_ms: i64,
) -> Result<AgentToolOwnerRequestRecord, Error> {
    let owner_request_id = format!("owner-request-{}", Uuid::new_v4());
    let created_at = timestamp(at_ms);
    let expires_at = timestamp(at_ms.saturating_add(OWNER_REQUEST_TTL_SECS * 1_000));
    sqlx::query::query(
        "INSERT INTO agent_tool_owner_requests
         (owner_request_id,request_id,campaign_id,tool_id,capability_class,
          requested_scope_json,policy_revision,state,decided_by,decided_at,
          decision_reason,created_at,expires_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,'PENDING',NULL,NULL,NULL,?8,?9)",
    )
    .bind(&owner_request_id)
    .bind(request_id)
    .bind(campaign_id)
    .bind(&input.tool_id)
    .bind(input.capability_class.map(ToolCapabilityClass::as_str))
    .bind(encode(scope, "agent tool Owner request scope")?)
    .bind(i64::from(policy_revision))
    .bind(&created_at)
    .bind(&expires_at)
    .execute(&mut *connection)
    .await
    .map_err(map_sql)?;
    owner_request_in(connection, &owner_request_id)
        .await?
        .ok_or(Error::Conflict("agent tool Owner request disappeared"))
}

#[derive(Debug, Clone)]
struct ReplanDispatch {
    request_id: String,
    campaign_id: String,
    operation_id: String,
    replan_count: u32,
    token: String,
}

fn replan_dispatch_token_is_stale(token: &str, now_ms: i64) -> bool {
    token
        .strip_prefix("dispatch:")
        .and_then(|rest| rest.split(':').next())
        .and_then(|value| value.parse::<i64>().ok())
        .is_none_or(|started| now_ms.saturating_sub(started) > REPLAN_DISPATCH_LEASE_MS)
}

async fn request_dispatch_token(
    connection: &mut SqliteConnection,
    request_id: &str,
) -> Result<Option<String>, Error> {
    let row: Option<(Option<String>,)> = sqlx::query_as::query_as(
        "SELECT replan_dispatch_token FROM agent_tool_requests WHERE request_id=?1",
    )
    .bind(request_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.and_then(|(token,)| token))
}

struct RequestWrite<'a> {
    campaign_id: &'a str,
    operation_id: &'a str,
    role: &'a str,
    session_id: &'a str,
    attempt_id: &'a str,
    work_unit_id: Option<&'a str>,
    tool_id: Option<&'a str>,
    capability_class: Option<ToolCapabilityClass>,
    requested_scope: &'a ToolGrantScope,
    request_key: &'a str,
    reason: &'a str,
    reason_code: &'a str,
    state: AgentToolRequestState,
    replan_count: u32,
    policy_revision: u32,
    grant_id: Option<&'a str>,
    owner_request_id: Option<&'a str>,
    at_ms: i64,
}

async fn upsert_request_in(
    connection: &mut SqliteConnection,
    write: RequestWrite<'_>,
) -> Result<AgentToolRequestRecord, Error> {
    let existing = sqlx::query::query(
        "SELECT request_id FROM agent_tool_requests
         WHERE campaign_id=?1 AND attempt_id=?2 AND session_id=?3 AND request_key=?4",
    )
    .bind(write.campaign_id)
    .bind(write.attempt_id)
    .bind(write.session_id)
    .bind(write.request_key)
    .fetch_optional(&mut *connection)
    .await?;
    let at = timestamp(write.at_ms);
    let request_id = if let Some(row) = existing {
        let request_id: String = row.try_get("request_id")?;
        sqlx::query::query(
            "UPDATE agent_tool_requests
             SET reason_code=?1,state=?2,replan_count=?3,grant_id=?4,
                 owner_request_id=?5,updated_at=?6
             WHERE request_id=?7",
        )
        .bind(write.reason_code)
        .bind(write.state.as_str())
        .bind(i64::from(write.replan_count))
        .bind(write.grant_id)
        .bind(write.owner_request_id)
        .bind(&at)
        .bind(&request_id)
        .execute(&mut *connection)
        .await?;
        request_id
    } else {
        let request_id = format!("tool-request-{}", Uuid::new_v4());
        sqlx::query::query(
            "INSERT INTO agent_tool_requests
             (request_id,campaign_id,operation_id,role,session_id,attempt_id,
              work_unit_id,tool_id,capability_class,requested_scope_json,request_key,
              reason,reason_code,state,replan_count,policy_revision,grant_id,
              owner_request_id,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,
                     ?18,?19,?19)",
        )
        .bind(&request_id)
        .bind(write.campaign_id)
        .bind(write.operation_id)
        .bind(write.role)
        .bind(write.session_id)
        .bind(write.attempt_id)
        .bind(write.work_unit_id)
        .bind(write.tool_id)
        .bind(write.capability_class.map(ToolCapabilityClass::as_str))
        .bind(encode(write.requested_scope, "agent tool request scope")?)
        .bind(write.request_key)
        .bind(write.reason)
        .bind(write.reason_code)
        .bind(write.state.as_str())
        .bind(i64::from(write.replan_count))
        .bind(i64::from(write.policy_revision))
        .bind(write.grant_id)
        .bind(write.owner_request_id)
        .bind(&at)
        .execute(&mut *connection)
        .await
        .map_err(map_sql)?;
        request_id
    };
    request_in(connection, &request_id)
        .await?
        .ok_or(Error::Conflict("agent tool request disappeared"))
}

fn resolution(
    request: AgentToolRequestRecord,
    grant: Option<AgentToolGrant>,
    owner_request: Option<AgentToolOwnerRequestRecord>,
    fallback_permitted: bool,
) -> AgentToolRequestResolution {
    AgentToolRequestResolution {
        request,
        grant: grant.map(|grant| grant.projection()),
        owner_request,
        fallback_permitted,
    }
}

async fn campaign_exists(
    connection: &mut SqliteConnection,
    campaign_id: &str,
) -> Result<bool, Error> {
    let row: Option<(String,)> = sqlx::query_as::query_as("SELECT id FROM campaigns WHERE id=?1")
        .bind(campaign_id)
        .fetch_optional(&mut *connection)
        .await?;
    Ok(row.is_some())
}

async fn attempt_belongs_to_campaign(
    connection: &mut SqliteConnection,
    attempt_id: &str,
    campaign_id: &str,
) -> Result<bool, Error> {
    let row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT a.id FROM attempts a JOIN runs r ON r.id=a.run_id
         WHERE a.id=?1 AND r.campaign_id=?2 LIMIT 1",
    )
    .bind(attempt_id)
    .bind(campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.is_some())
}

async fn operation_id_for(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    fallback: Option<&str>,
) -> Result<String, Error> {
    let row: Option<(String,)> = sqlx::query_as::query_as(
        "SELECT operation_id FROM agent_campaign_facts WHERE campaign_id=?1",
    )
    .bind(campaign_id)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row
        .map(|(operation,)| operation)
        .or_else(|| fallback.map(str::to_owned))
        .unwrap_or_default())
}

struct AttemptScope {
    unit_paths: Vec<String>,
    boundary: Vec<String>,
    checks: Vec<Vec<String>>,
}

async fn attempt_scope_for(
    connection: &mut SqliteConnection,
    attempt_id: &str,
) -> Result<Option<AttemptScope>, Error> {
    if attempt_id.trim().is_empty() {
        return Ok(None);
    }
    let row: Option<(String, String)> = sqlx::query_as::query_as(
        "SELECT aw.paths_json,acs.spec_json
         FROM agent_campaign_work_units aw
         JOIN campaigns c ON c.id=aw.campaign_id
         JOIN action_specs acs ON acs.action_id=c.action_id
         WHERE aw.attempt_id=?1",
    )
    .bind(attempt_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((paths_json, spec_json)) = row else {
        return Ok(None);
    };
    let unit_paths: Vec<String> = parse_json(&paths_json, "agent tool unit scope")?;
    let spec: Value = parse_json(&spec_json, "agent tool action scope")?;
    let boundary = spec
        .get("allowed_paths")
        .and_then(Value::as_array)
        .map(|paths| {
            paths
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let checks = spec
        .get("checks")
        .and_then(Value::as_array)
        .map(|checks| {
            checks
                .iter()
                .filter_map(|check| check.get("command").and_then(Value::as_array))
                .map(|argv| {
                    argv.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(Some(AttemptScope {
        unit_paths,
        boundary,
        checks,
    }))
}

fn write_scope_within_attempt(scope: &ToolGrantScope, attempt: &AttemptScope) -> bool {
    !scope.paths.is_empty()
        && scope.paths.iter().all(|path| {
            attempt.unit_paths.iter().any(|unit| unit == path)
                && crate::workspace::path_covered(path, &attempt.boundary)
        })
}

fn frozen_argv_within_attempt(scope: &ToolGrantScope, attempt: &AttemptScope) -> bool {
    !scope.argv.is_empty()
        && scope
            .argv
            .iter()
            .all(|argv| attempt.checks.iter().any(|check| check == argv))
}

async fn entry_for_tool(
    connection: &mut SqliteConnection,
    tool_id: &str,
) -> Result<Option<AgentToolCatalogEntry>, Error> {
    let row = sqlx::query::query(
        "SELECT tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
                scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
                enabled,registered_by,registered_at
         FROM agent_tool_catalog_entries WHERE tool_id=?1",
    )
    .bind(tool_id)
    .fetch_optional(&mut *connection)
    .await?;
    row.as_ref().map(catalog_entry_from_row).transpose()
}

async fn candidate_entries(
    connection: &mut SqliteConnection,
    class: ToolCapabilityClass,
    role: &str,
    trusted: &BTreeSet<String>,
) -> Result<Vec<AgentToolCatalogEntry>, Error> {
    let rows = sqlx::query::query(
        "SELECT tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
                scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
                enabled,registered_by,registered_at
         FROM agent_tool_catalog_entries
         WHERE capability_class=?1 AND enabled=1 ORDER BY tool_id",
    )
    .bind(class.as_str())
    .fetch_all(&mut *connection)
    .await?;
    let mut entries = Vec::new();
    for row in &rows {
        let entry = catalog_entry_from_row(row)?;
        if entry.role_allowed(role) && trusted.contains(&entry.source_id) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

#[derive(Debug, Clone)]
pub struct AgentToolAttemptContext<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub role: &'a str,
    pub session_id: &'a str,
    pub attempt_id: &'a str,
    pub work_unit_id: Option<&'a str>,
    pub unit_paths: &'a [String],
    pub project_boundary: &'a [String],
    pub check_argv: &'a [Vec<String>],
    pub requested_tools: &'a [String],
    /// Exact pack summaries, including the provider hint. Only tools that also
    /// receive an ACTIVE grant survive compilation.
    pub requested_gateway_tools: &'a [crate::tool_gateway::GatewayToolSummary],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedAttemptTools {
    pub policy_revision: u32,
    pub tool_grant_required: bool,
    pub session_id: String,
    pub compiled: CompiledSessionTools,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentToolGatewayAuthorization {
    pub grant: AgentToolGrant,
    pub requires_delivery_authorization: bool,
}

impl Database {
    pub async fn agent_tool_grant_policy_view(
        &self,
        scope: &ToolPolicyScopeRef,
    ) -> Result<AgentToolGrantPolicyView, Error> {
        scope.validate().map_err(Error::AgentTool)?;
        let mut connection = self.pool.acquire().await?;
        if let ToolPolicyScopeRef::Campaign { campaign_id } = scope
            && !campaign_exists(&mut connection, campaign_id).await?
        {
            return Err(Error::NotFound);
        }
        active_policy_view(&mut connection, scope).await
    }

    pub async fn effective_agent_tool_grant_policy(
        &self,
        campaign_id: Option<&str>,
    ) -> Result<AgentToolGrantPolicyView, Error> {
        let scope = campaign_id
            .map(ToolPolicyScopeRef::campaign)
            .unwrap_or(ToolPolicyScopeRef::Deployment);
        self.agent_tool_grant_policy_view(&scope).await
    }

    pub async fn update_agent_tool_grant_policy(
        &self,
        scope: &ToolPolicyScopeRef,
        expected_revision: u32,
        policy: &AgentToolAcquisitionPolicy,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolGrantPolicyView, Error> {
        scope.validate().map_err(Error::AgentTool)?;
        if actor.trim().is_empty() || reason.trim().is_empty() || reason.len() > 2_048 {
            return Err(Error::Invalid("agent tool policy actor/reason"));
        }
        let policy = policy.clone().normalized();
        policy.validate().map_err(Error::AgentTool)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        if let ToolPolicyScopeRef::Campaign { campaign_id } = scope
            && !campaign_exists(connection, campaign_id).await?
        {
            return Err(Error::NotFound);
        }
        let head = load_head(connection, scope).await?;
        let (next_revision, default_revision) = match head {
            Some(head) => {
                if expected_revision != head.current_revision {
                    return Err(Error::Conflict("agent tool policy revision changed"));
                }
                (head.current_revision + 1, head.default_revision)
            }
            None => {
                if expected_revision != 0 {
                    return Err(Error::Conflict("agent tool policy has no such revision"));
                }
                if !matches!(scope, ToolPolicyScopeRef::Campaign { .. }) {
                    return Err(Error::Conflict("agent tool deployment policy is missing"));
                }
                let default = AgentToolAcquisitionPolicy::builtin_default();
                insert_policy_revision(
                    connection,
                    1,
                    scope,
                    &default,
                    "campaign-default",
                    "inherited ADR-0050 default at campaign scope",
                    now_ms(),
                )
                .await?;
                (2, 1)
            }
        };
        let trusted = trusted_source_ids(connection).await?;
        for source in &policy.trusted_sources {
            if !trusted.contains(source) {
                return Err(Error::AgentTool(AgentToolError::SourceNotTrusted(
                    source.clone(),
                )));
            }
        }
        insert_policy_revision(
            connection,
            next_revision,
            scope,
            &policy,
            actor,
            reason,
            now_ms(),
        )
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_tool_grant_policy_heads
             (scope_kind,scope_id,current_revision,default_revision,updated_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(scope_kind,scope_id) DO UPDATE SET
               current_revision=excluded.current_revision,updated_at=excluded.updated_at",
        )
        .bind(scope.kind())
        .bind(scope.id())
        .bind(i64::from(next_revision))
        .bind(i64::from(default_revision))
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await?;
        insert_policy_audit(
            connection,
            scope,
            next_revision,
            "PUT",
            actor,
            reason,
            now_ms(),
        )
        .await?;
        transaction.commit().await?;
        self.agent_tool_grant_policy_view(scope).await
    }

    pub async fn reset_agent_tool_grant_policy(
        &self,
        scope: &ToolPolicyScopeRef,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolGrantPolicyView, Error> {
        scope.validate().map_err(Error::AgentTool)?;
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent tool policy actor/reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        if let ToolPolicyScopeRef::Campaign { campaign_id } = scope
            && !campaign_exists(connection, campaign_id).await?
        {
            return Err(Error::NotFound);
        }
        let Some(head) = load_head(connection, scope).await? else {
            if matches!(scope, ToolPolicyScopeRef::Campaign { .. }) {
                transaction.rollback().await?;
                return self.agent_tool_grant_policy_view(scope).await;
            }
            return Err(Error::Conflict("agent tool deployment policy is missing"));
        };
        let next_revision = head.current_revision + 1;
        insert_policy_revision(
            connection,
            next_revision,
            scope,
            &AgentToolAcquisitionPolicy::builtin_default(),
            actor,
            reason,
            now_ms(),
        )
        .await?;
        sqlx::query::query(
            "UPDATE agent_tool_grant_policy_heads
             SET current_revision=?3,updated_at=?4
             WHERE scope_kind=?1 AND scope_id=?2",
        )
        .bind(scope.kind())
        .bind(scope.id())
        .bind(i64::from(next_revision))
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await?;
        insert_policy_audit(
            connection,
            scope,
            next_revision,
            "RESET",
            actor,
            reason,
            now_ms(),
        )
        .await?;
        transaction.commit().await?;
        self.agent_tool_grant_policy_view(scope).await
    }

    pub async fn agent_tool_grant_policy_audit(
        &self,
        scope: &ToolPolicyScopeRef,
    ) -> Result<Vec<AgentToolPolicyAuditEntry>, Error> {
        let rows = sqlx::query::query(
            "SELECT scope_kind,scope_id,revision,action,actor,reason,created_at
             FROM agent_tool_grant_policy_audit
             WHERE scope_kind=?1 AND scope_id=?2
             ORDER BY revision DESC,created_at DESC",
        )
        .bind(scope.kind())
        .bind(scope.id())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let kind: String = row.try_get("scope_kind")?;
                let id: String = row.try_get("scope_id")?;
                Ok(AgentToolPolicyAuditEntry {
                    scope: match kind.as_str() {
                        "DEPLOYMENT" => ToolPolicyScopeRef::Deployment,
                        "CAMPAIGN" => ToolPolicyScopeRef::Campaign { campaign_id: id },
                        _ => return Err(Error::Conflict("agent tool policy audit scope")),
                    },
                    revision: u32::try_from(row.try_get::<i64, _>("revision")?)
                        .map_err(|_| Error::Conflict("agent tool policy audit revision"))?,
                    action: row.try_get("action")?,
                    actor: row.try_get("actor")?,
                    reason: row.try_get("reason")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    pub async fn agent_tool_catalog_sources(&self) -> Result<Vec<AgentToolCatalogSource>, Error> {
        let rows = sqlx::query::query(
            "SELECT source_id,source_kind,display_name,source_uri,trusted,revision,
                    registered_by,registered_at,reason
             FROM agent_tool_catalog_sources ORDER BY source_id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(catalog_source_from_row).collect()
    }

    pub async fn agent_tool_catalog(&self) -> Result<Vec<AgentToolCatalogEntry>, Error> {
        let mut connection = self.pool.acquire().await?;
        catalog_entries_in(&mut connection).await
    }

    pub async fn register_agent_tool_source(
        &self,
        source_id: &str,
        source_kind: AgentToolCatalogSourceKind,
        display_name: &str,
        source_uri: &str,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolCatalogSource, Error> {
        if !crate::agent_tools::is_source_id(source_id)
            || display_name.trim().is_empty()
            || display_name.len() > 128
            || actor.trim().is_empty()
            || reason.trim().is_empty()
            || reason.len() > 2_048
        {
            return Err(Error::Invalid("agent tool catalog source"));
        }
        if !source_uri.trim().is_empty() {
            let Ok(url) = reqwest::Url::parse(source_uri) else {
                return Err(Error::Invalid("agent tool catalog source URI"));
            };
            if url.scheme() != "https" || url.host_str().is_none() {
                return Err(Error::Invalid("agent tool catalog source URI"));
            }
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        sqlx::query::query(
            "INSERT INTO agent_tool_catalog_sources
             (source_id,source_kind,display_name,source_uri,trusted,revision,
              registered_by,registered_at,reason)
             VALUES (?1,?2,?3,?4,0,1,?5,?6,?7)",
        )
        .bind(source_id)
        .bind(source_kind.as_str())
        .bind(display_name)
        .bind(source_uri)
        .bind(actor)
        .bind(timestamp(now_ms()))
        .bind(reason)
        .execute(&mut *connection)
        .await
        .map_err(map_sql)?;
        sqlx::query::query(
            "INSERT INTO agent_tool_catalog_audit
             (audit_id,source_id,tool_id,action,actor,reason,created_at)
             VALUES (?1,?2,NULL,'REGISTER_SOURCE',?3,?4,?5)",
        )
        .bind(format!("audit-{}", Uuid::new_v4()))
        .bind(source_id)
        .bind(actor)
        .bind(reason)
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await?;
        transaction.commit().await?;
        let mut connection = self.pool.acquire().await?;
        catalog_source_in(&mut connection, source_id)
            .await?
            .ok_or(Error::Conflict("agent tool catalog source disappeared"))
    }

    /// Trust is a one-way Owner decision. Registration always creates an
    /// untrusted source; an untrusted source can never auto-grant a tool.
    pub async fn trust_agent_tool_source(
        &self,
        source_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolCatalogSource, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent tool catalog trust actor/reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let source = catalog_source_in(connection, source_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::SourceUnknown(
                source_id.to_string(),
            )))?;
        if source.trusted {
            return Err(Error::Conflict(
                "agent tool catalog source is already trusted",
            ));
        }
        sqlx::query::query(
            "UPDATE agent_tool_catalog_sources
             SET trusted=1,revision=revision+1 WHERE source_id=?1",
        )
        .bind(source_id)
        .execute(&mut *connection)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_tool_catalog_audit
             (audit_id,source_id,tool_id,action,actor,reason,created_at)
             VALUES (?1,?2,NULL,'TRUST_SOURCE',?3,?4,?5)",
        )
        .bind(format!("audit-{}", Uuid::new_v4()))
        .bind(source_id)
        .bind(actor)
        .bind(reason)
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await?;
        transaction.commit().await?;
        let mut connection = self.pool.acquire().await?;
        catalog_source_in(&mut connection, source_id)
            .await?
            .ok_or(Error::Conflict("agent tool catalog source disappeared"))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn register_agent_tool_entry(
        &self,
        tool_id: &str,
        source_id: &str,
        capability_class: ToolCapabilityClass,
        read_only: bool,
        side_effects: bool,
        tool_kind: crate::tool_registry::ToolKind,
        scope_requirement: crate::tool_registry::ToolScopeRequirement,
        schema_json: Value,
        default_scope: ToolGrantScope,
        roles: &[String],
        enabled: bool,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolCatalogEntry, Error> {
        if !crate::agent_tools::is_tool_id(tool_id)
            || actor.trim().is_empty()
            || reason.trim().is_empty()
        {
            return Err(Error::Invalid("agent tool catalog entry"));
        }
        validate_tool_schema(&schema_json).map_err(Error::AgentTool)?;
        default_scope.validate().map_err(Error::AgentTool)?;
        if roles.is_empty() || roles.len() > 64 {
            return Err(Error::Invalid("agent tool catalog roles"));
        }
        for role in roles {
            if !crate::agent_tools::is_role_slug(role) {
                return Err(Error::Invalid("agent tool catalog role"));
            }
        }
        let digest = schema_sha256(&schema_json);
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        if catalog_source_in(connection, source_id).await?.is_none() {
            return Err(Error::AgentTool(AgentToolError::SourceUnknown(
                source_id.to_string(),
            )));
        }
        for role in roles {
            let role_exists: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT role FROM agent_role_definitions WHERE role=?1 LIMIT 1",
            )
            .bind(role)
            .fetch_optional(&mut *connection)
            .await?;
            if role_exists.is_none() {
                return Err(Error::Invalid("agent tool catalog role is not registered"));
            }
        }
        sqlx::query::query(
            "INSERT INTO agent_tool_catalog_entries
             (tool_id,source_id,capability_class,read_only,side_effects,tool_kind,
              scope_requirement,schema_json,schema_sha256,default_scope_json,roles_json,
              enabled,registered_by,registered_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        )
        .bind(tool_id)
        .bind(source_id)
        .bind(capability_class.as_str())
        .bind(i64::from(u8::from(read_only)))
        .bind(i64::from(u8::from(side_effects)))
        .bind(tool_kind.as_str())
        .bind(scope_requirement.as_str())
        .bind(encode(&schema_json, "agent tool catalog schema")?)
        .bind(&digest)
        .bind(encode(&default_scope, "agent tool catalog scope")?)
        .bind(encode(&roles, "agent tool catalog roles")?)
        .bind(i64::from(u8::from(enabled)))
        .bind(actor)
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await
        .map_err(map_sql)?;
        sqlx::query::query(
            "INSERT INTO agent_tool_catalog_audit
             (audit_id,source_id,tool_id,action,actor,reason,created_at)
             VALUES (?1,?2,?3,'REGISTER_TOOL',?4,?5,?6)",
        )
        .bind(format!("audit-{}", Uuid::new_v4()))
        .bind(source_id)
        .bind(tool_id)
        .bind(actor)
        .bind(reason)
        .bind(timestamp(now_ms()))
        .execute(&mut *connection)
        .await?;
        transaction.commit().await?;
        let mut connection = self.pool.acquire().await?;
        let entry = entry_for_tool(&mut connection, tool_id).await?;
        entry.ok_or(Error::Conflict("agent tool catalog entry disappeared"))
    }

    pub async fn agent_tool_grants(
        &self,
        campaign_id: Option<&str>,
        attempt_id: Option<&str>,
        state: Option<&str>,
        tool_id: Option<&str>,
    ) -> Result<Vec<AgentToolGrant>, Error> {
        if let Some(state) = state
            && AgentToolGrantState::parse(state).is_none()
        {
            return Err(Error::Invalid("agent tool grant state filter"));
        }
        let _write = self.write_lock.lock().await;
        let mut connection = self.pool.acquire().await?;
        expire_grants_in(&mut connection, now_ms()).await?;
        let query = format!(
            "SELECT {GRANT_COLUMNS} FROM agent_tool_grants
             WHERE (?1 IS NULL OR campaign_id=?1)
               AND (?2 IS NULL OR attempt_id=?2)
               AND (?3 IS NULL OR state=?3)
               AND (?4 IS NULL OR tool_id=?4)
             ORDER BY issued_at DESC,grant_id"
        );
        let rows = sqlx::query::query(&query)
            .bind(campaign_id)
            .bind(attempt_id)
            .bind(state)
            .bind(tool_id)
            .fetch_all(&mut *connection)
            .await?;
        let mut grants = Vec::with_capacity(rows.len());
        for row in &rows {
            grants.push(grant_from_row(row).await?);
        }
        Ok(grants)
    }

    pub async fn agent_tool_grant(&self, grant_id: &str) -> Result<AgentToolGrant, Error> {
        let mut connection = self.pool.acquire().await?;
        grant_in(&mut connection, grant_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::GrantNotFound))
    }

    pub async fn revoke_agent_tool_grant(
        &self,
        grant_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolGrant, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent tool revoke actor/reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let grant = grant_in(connection, grant_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::GrantNotFound))?;
        if grant.state != AgentToolGrantState::Active {
            return Err(Error::Conflict("agent tool grant is not ACTIVE"));
        }
        let at = timestamp(now_ms());
        sqlx::query::query(
            "UPDATE agent_tool_grants
             SET state='REVOKED',revoked_at=?1,revoke_reason=?2
             WHERE grant_id=?3 AND state='ACTIVE'",
        )
        .bind(&at)
        .bind(reason)
        .bind(grant_id)
        .execute(&mut *connection)
        .await?;
        insert_grant_audit(connection, grant_id, "REVOKE", actor, reason, now_ms()).await?;
        transaction.commit().await?;
        self.agent_tool_grant(grant_id).await
    }

    pub async fn agent_tool_requests(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<AgentToolRequestRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT request_id,campaign_id,operation_id,role,session_id,attempt_id,
                    work_unit_id,tool_id,capability_class,requested_scope_json,
                    request_key,reason,reason_code,state,replan_count,policy_revision,
                    grant_id,owner_request_id,replan_handoff_id,created_at,updated_at
             FROM agent_tool_requests WHERE campaign_id=?1
             ORDER BY updated_at DESC,request_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(request_from_row).collect()
    }

    pub async fn agent_tool_owner_requests(
        &self,
        state: Option<&str>,
    ) -> Result<Vec<AgentToolOwnerRequestRecord>, Error> {
        if let Some(state) = state
            && !matches!(state, "PENDING" | "APPROVED" | "DENIED" | "EXPIRED")
        {
            return Err(Error::Invalid("agent tool Owner request state filter"));
        }
        let rows = sqlx::query::query(
            "SELECT owner_request_id,request_id,campaign_id,tool_id,capability_class,
                    requested_scope_json,policy_revision,state,decided_by,decided_at,
                    decision_reason,created_at,expires_at
             FROM agent_tool_owner_requests
             WHERE (?1 IS NULL OR state=?1)
             ORDER BY created_at DESC,owner_request_id",
        )
        .bind(state)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(owner_request_from_row).collect()
    }

    /// Deterministic resolver without a model runner. It is used by the claim
    /// path and by tests that assert fail-closed escalation; the product HTTP
    /// path uses [`Self::resolve_agent_tool_request_with_runner`] with an
    /// explicit availability check.
    pub async fn resolve_agent_tool_request_without_runner(
        &self,
        input: &AgentToolRequestInput,
        actor: &str,
    ) -> Result<AgentToolRequestResolution, Error> {
        self.resolve_agent_tool_request_with_runner(input, actor, false)
            .await
    }

    /// `runner_available` is the explicit production-consumer fence. Without a
    /// wired replan runner, a missing tool escalates with
    /// `REPLAN_RUNNER_UNAVAILABLE` instead of leaving a DISPATCHED handoff
    /// waiting forever. Tests inject `true` and then fake-execute the handoff.
    pub async fn resolve_agent_tool_request_with_runner(
        &self,
        input: &AgentToolRequestInput,
        actor: &str,
        runner_available: bool,
    ) -> Result<AgentToolRequestResolution, Error> {
        if actor.trim().is_empty() {
            return Err(Error::Invalid("agent tool request actor"));
        }
        input.validate().map_err(Error::AgentTool)?;
        let mut resolution;
        let dispatch;
        {
            let _write = self.write_lock.lock().await;
            let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
            let connection = &mut *transaction;
            (resolution, dispatch) = self
                .resolve_agent_tool_request_in(connection, input, actor)
                .await?;
            transaction.commit().await?;
        }
        self.finish_replan_dispatch(&mut resolution, dispatch, runner_available)
            .await?;
        Ok(resolution)
    }

    async fn resolve_agent_tool_request_in(
        &self,
        connection: &mut SqliteConnection,
        input: &AgentToolRequestInput,
        actor: &str,
    ) -> Result<(AgentToolRequestResolution, Option<ReplanDispatch>), Error> {
        let now = now_ms();
        expire_grants_in(connection, now).await?;
        if !campaign_exists(connection, &input.campaign_id).await? {
            return Err(Error::NotFound);
        }
        let operation_id = operation_id_for(
            connection,
            &input.campaign_id,
            input.operation_id.as_deref(),
        )
        .await?;
        let attempt_id = input.attempt_id.clone().unwrap_or_default();
        let session_id = match input.session_id.clone() {
            Some(session_id) if !session_id.trim().is_empty() => session_id,
            _ if !attempt_id.trim().is_empty() => {
                let latest: Option<(String,)> = sqlx::query_as::query_as(
                    "SELECT session_id FROM agent_sessions
                     WHERE campaign_id=?1 AND role=?2
                     ORDER BY created_at DESC,session_id DESC LIMIT 1",
                )
                .bind(&input.campaign_id)
                .bind(&input.role)
                .fetch_optional(&mut *connection)
                .await?;
                latest
                    .map(|(session_id,)| session_id)
                    .unwrap_or_else(|| format!("attempt:{attempt_id}"))
            }
            _ => String::new(),
        };
        let request_key = input.request_key();
        let view = active_policy_view(
            connection,
            &ToolPolicyScopeRef::campaign(input.campaign_id.clone()),
        )
        .await?;
        let policy = view.policy.clone();
        let requested_scope = input.requested_scope.clone().unwrap_or_default();
        let existing = sqlx::query::query(
            "SELECT request_id FROM agent_tool_requests
             WHERE campaign_id=?1 AND attempt_id=?2 AND session_id=?3 AND request_key=?4",
        )
        .bind(&input.campaign_id)
        .bind(&attempt_id)
        .bind(&session_id)
        .bind(&request_key)
        .fetch_optional(&mut *connection)
        .await?;
        let existing_id: Option<String> = existing
            .as_ref()
            .map(|row| row.try_get("request_id"))
            .transpose()?;

        if !policy.enabled {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope: &requested_scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "POLICY_DISABLED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }

        let trusted = trusted_source_ids(connection).await?;
        let entry = match input.tool_id.as_deref() {
            Some(tool_id) => entry_for_tool(connection, tool_id).await?,
            None => {
                let class =
                    input
                        .capability_class
                        .ok_or(Error::AgentTool(AgentToolError::Invalid(
                            "capability class is required",
                        )))?;
                candidate_entries(connection, class, &input.role, &trusted)
                    .await?
                    .into_iter()
                    .next()
            }
        };

        // Repeat calls on a resolved/owner-pending request return the durable
        // outcome instead of minting a second grant or Owner request.
        if let Some(request_id) = existing_id.as_deref()
            && let Some(existing) = request_in(connection, request_id).await?
        {
            match existing.state {
                AgentToolRequestState::AutoGranted | AgentToolRequestState::Resolved => {
                    let grant = match existing.grant_id.as_deref() {
                        Some(grant_id) => grant_in(connection, grant_id).await?,
                        None => None,
                    };
                    let owner_request = match existing.owner_request_id.as_deref() {
                        Some(id) => owner_request_in(connection, id).await?,
                        None => None,
                    };
                    if grant.as_ref().is_some_and(|grant| grant.is_live_at(now)) {
                        return Ok((resolution(existing, grant, owner_request, false), None));
                    }
                    if existing.state == AgentToolRequestState::Resolved {
                        // A resolved replan decision is terminal for this
                        // request key; a later claim must not dispatch another
                        // Planner call.
                        return Ok((resolution(existing, None, owner_request, false), None));
                    }
                }
                AgentToolRequestState::OwnerPending => {
                    let owner_request = match existing.owner_request_id.as_deref() {
                        Some(id) => owner_request_in(connection, id).await?,
                        None => None,
                    };
                    return Ok((resolution(existing, None, owner_request, false), None));
                }
                AgentToolRequestState::Denied | AgentToolRequestState::Escalated => {
                    return Ok((resolution(existing, None, None, false), None));
                }
                _ => {}
            }
        }

        let Some(entry) = entry.filter(|entry| entry.enabled) else {
            return self
                .missing_tool_in(
                    connection,
                    input,
                    &operation_id,
                    &session_id,
                    &attempt_id,
                    &request_key,
                    &requested_scope,
                    &policy,
                    view.revision,
                    existing_id.as_deref(),
                    now,
                )
                .await;
        };

        let source = catalog_source_in(connection, &entry.source_id).await?;
        let Some(source) = source.filter(|source| source.trusted) else {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &requested_scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "SOURCE_NOT_TRUSTED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        };
        if !policy.source_is_trusted(&source.source_id) {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &requested_scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "SOURCE_NOT_TRUSTED_BY_POLICY",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        if !entry.role_allowed(&input.role) {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &requested_scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "TOOL_NOT_PERMITTED_FOR_ROLE",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }

        if policy.class_is_owner_granted(entry.capability_class) {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &requested_scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "OWNER_GRANT_REQUIRED",
                    state: AgentToolRequestState::OwnerPending,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            let owner_request = match request.owner_request_id.as_deref() {
                Some(id) => owner_request_in(connection, id).await?,
                None => {
                    let owner = write_owner_request(
                        connection,
                        &input.campaign_id,
                        input,
                        &request.request_id,
                        view.revision,
                        &requested_scope,
                        now,
                    )
                    .await?;
                    let updated = upsert_request_in(
                        connection,
                        RequestWrite {
                            campaign_id: &input.campaign_id,
                            operation_id: &operation_id,
                            role: &input.role,
                            session_id: &session_id,
                            attempt_id: &attempt_id,
                            work_unit_id: input.work_unit_id.as_deref(),
                            tool_id: Some(&entry.tool_id),
                            capability_class: Some(entry.capability_class),
                            requested_scope: &requested_scope,
                            request_key: &request_key,
                            reason: &input.reason,
                            reason_code: "OWNER_GRANT_REQUIRED",
                            state: AgentToolRequestState::OwnerPending,
                            replan_count: 0,
                            policy_revision: view.revision,
                            grant_id: None,
                            owner_request_id: Some(&owner.owner_request_id),
                            at_ms: now,
                        },
                    )
                    .await?;
                    return Ok((resolution(updated, None, Some(owner), false), None));
                }
            };
            return Ok((resolution(request, None, owner_request, false), None));
        }

        match policy.on_missing_tool {
            MissingToolAction::Block if input.tool_id.is_none() => {
                let request = upsert_request_in(
                    connection,
                    RequestWrite {
                        campaign_id: &input.campaign_id,
                        operation_id: &operation_id,
                        role: &input.role,
                        session_id: &session_id,
                        attempt_id: &attempt_id,
                        work_unit_id: input.work_unit_id.as_deref(),
                        tool_id: Some(&entry.tool_id),
                        capability_class: Some(entry.capability_class),
                        requested_scope: &requested_scope,
                        request_key: &request_key,
                        reason: &input.reason,
                        reason_code: "ON_MISSING_TOOL_BLOCKED",
                        state: AgentToolRequestState::Blocked,
                        replan_count: 0,
                        policy_revision: view.revision,
                        grant_id: None,
                        owner_request_id: None,
                        at_ms: now,
                    },
                )
                .await?;
                return Ok((resolution(request, None, None, false), None));
            }
            MissingToolAction::ReplanThenEscalate if input.tool_id.is_none() => {
                return self
                    .missing_tool_in(
                        connection,
                        input,
                        &operation_id,
                        &session_id,
                        &attempt_id,
                        &request_key,
                        &requested_scope,
                        &policy,
                        view.revision,
                        existing_id.as_deref(),
                        now,
                    )
                    .await;
            }
            _ => {}
        }

        let scope = match normalize_grant_scope_for_class(
            entry.capability_class,
            &requested_scope,
            &entry.default_scope,
            &attempt_id,
        ) {
            Ok(scope) => scope,
            Err(error) => {
                let request = upsert_request_in(
                    connection,
                    RequestWrite {
                        campaign_id: &input.campaign_id,
                        operation_id: &operation_id,
                        role: &input.role,
                        session_id: &session_id,
                        attempt_id: &attempt_id,
                        work_unit_id: input.work_unit_id.as_deref(),
                        tool_id: Some(&entry.tool_id),
                        capability_class: Some(entry.capability_class),
                        requested_scope: &requested_scope,
                        request_key: &request_key,
                        reason: &input.reason,
                        reason_code: error.code(),
                        state: AgentToolRequestState::Blocked,
                        replan_count: 0,
                        policy_revision: view.revision,
                        grant_id: None,
                        owner_request_id: None,
                        at_ms: now,
                    },
                )
                .await?;
                return Ok((resolution(request, None, None, false), None));
            }
        };

        if attempt_id.is_empty() {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "ATTEMPT_REQUIRED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        if !attempt_belongs_to_campaign(connection, &attempt_id, &input.campaign_id).await? {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "ATTEMPT_REQUIRED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        if matches!(
            entry.capability_class,
            ToolCapabilityClass::WriteScoped
                | ToolCapabilityClass::ExecuteFrozen
                | ToolCapabilityClass::ExecuteArbitrary
        ) {
            let Some(attempt) = attempt_scope_for(connection, &attempt_id).await? else {
                let request = upsert_request_in(
                    connection,
                    RequestWrite {
                        campaign_id: &input.campaign_id,
                        operation_id: &operation_id,
                        role: &input.role,
                        session_id: &session_id,
                        attempt_id: &attempt_id,
                        work_unit_id: input.work_unit_id.as_deref(),
                        tool_id: Some(&entry.tool_id),
                        capability_class: Some(entry.capability_class),
                        requested_scope: &scope,
                        request_key: &request_key,
                        reason: &input.reason,
                        reason_code: "ATTEMPT_SCOPE_REQUIRED",
                        state: AgentToolRequestState::Blocked,
                        replan_count: 0,
                        policy_revision: view.revision,
                        grant_id: None,
                        owner_request_id: None,
                        at_ms: now,
                    },
                )
                .await?;
                return Ok((resolution(request, None, None, false), None));
            };
            let within_scope = match entry.capability_class {
                ToolCapabilityClass::WriteScoped => write_scope_within_attempt(&scope, &attempt),
                ToolCapabilityClass::ExecuteFrozen => frozen_argv_within_attempt(&scope, &attempt),
                ToolCapabilityClass::ExecuteArbitrary => true,
                _ => true,
            };
            if !within_scope {
                let request = upsert_request_in(
                    connection,
                    RequestWrite {
                        campaign_id: &input.campaign_id,
                        operation_id: &operation_id,
                        role: &input.role,
                        session_id: &session_id,
                        attempt_id: &attempt_id,
                        work_unit_id: input.work_unit_id.as_deref(),
                        tool_id: Some(&entry.tool_id),
                        capability_class: Some(entry.capability_class),
                        requested_scope: &scope,
                        request_key: &request_key,
                        reason: &input.reason,
                        reason_code: "GRANT_SCOPE_OUTSIDE_ATTEMPT",
                        state: AgentToolRequestState::Blocked,
                        replan_count: 0,
                        policy_revision: view.revision,
                        grant_id: None,
                        owner_request_id: None,
                        at_ms: now,
                    },
                )
                .await?;
                return Ok((resolution(request, None, None, false), None));
            }
        }

        if let Some(grant) = active_grant_for(connection, &attempt_id, &entry.tool_id, now).await? {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "AUTO_GRANT_ISSUED",
                    state: AgentToolRequestState::AutoGranted,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: Some(&grant.grant_id),
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, Some(grant), None, false), None));
        }

        let count = grant_count_for_attempt(connection, &attempt_id).await?;
        if policy
            .max_grants_per_attempt
            .is_some_and(|max_grants| count >= max_grants)
        {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id: &operation_id,
                    role: &input.role,
                    session_id: &session_id,
                    attempt_id: &attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: Some(&entry.tool_id),
                    capability_class: Some(entry.capability_class),
                    requested_scope: &scope,
                    request_key: &request_key,
                    reason: &input.reason,
                    reason_code: "GRANT_LIMIT_REACHED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision: view.revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }

        let staged_request = upsert_request_in(
            connection,
            RequestWrite {
                campaign_id: &input.campaign_id,
                operation_id: &operation_id,
                role: &input.role,
                session_id: &session_id,
                attempt_id: &attempt_id,
                work_unit_id: input.work_unit_id.as_deref(),
                tool_id: Some(&entry.tool_id),
                capability_class: Some(entry.capability_class),
                requested_scope: &scope,
                request_key: &request_key,
                reason: &input.reason,
                reason_code: "AUTO_GRANT_ISSUED",
                state: AgentToolRequestState::AutoGranted,
                replan_count: 0,
                policy_revision: view.revision,
                grant_id: None,
                owner_request_id: None,
                at_ms: now,
            },
        )
        .await?;
        let grant = insert_grant_in(
            connection,
            GrantIssue {
                campaign_id: &input.campaign_id,
                operation_id: &operation_id,
                role: &input.role,
                session_id: &session_id,
                attempt_id: &attempt_id,
                work_unit_id: input.work_unit_id.as_deref(),
                entry: &entry,
                scope: &scope,
                policy_revision: view.revision,
                ttl_secs: policy.grant_ttl_secs,
                request_id: Some(&staged_request.request_id),
                owner_request_id: None,
                now_ms: now,
            },
        )
        .await?;
        let request = upsert_request_in(
            connection,
            RequestWrite {
                campaign_id: &input.campaign_id,
                operation_id: &operation_id,
                role: &input.role,
                session_id: &session_id,
                attempt_id: &attempt_id,
                work_unit_id: input.work_unit_id.as_deref(),
                tool_id: Some(&entry.tool_id),
                capability_class: Some(entry.capability_class),
                requested_scope: &scope,
                request_key: &request_key,
                reason: &input.reason,
                reason_code: "AUTO_GRANT_ISSUED",
                state: AgentToolRequestState::AutoGranted,
                replan_count: 0,
                policy_revision: view.revision,
                grant_id: Some(&grant.grant_id),
                owner_request_id: None,
                at_ms: now,
            },
        )
        .await?;
        let _ = actor;
        Ok((resolution(request, Some(grant), None, false), None))
    }

    #[allow(clippy::too_many_arguments)]
    async fn missing_tool_in(
        &self,
        connection: &mut SqliteConnection,
        input: &AgentToolRequestInput,
        operation_id: &str,
        session_id: &str,
        attempt_id: &str,
        request_key: &str,
        requested_scope: &ToolGrantScope,
        policy: &AgentToolAcquisitionPolicy,
        policy_revision: u32,
        existing_id: Option<&str>,
        now: i64,
    ) -> Result<(AgentToolRequestResolution, Option<ReplanDispatch>), Error> {
        let prior = match existing_id {
            Some(id) => request_in(connection, id).await?,
            None => None,
        };
        let prior_count = prior
            .as_ref()
            .map(|request| request.replan_count)
            .unwrap_or(0);
        if prior.as_ref().is_some_and(|request| {
            matches!(
                request.state,
                AgentToolRequestState::Escalated
                    | AgentToolRequestState::Resolved
                    | AgentToolRequestState::AutoGranted
            )
        }) {
            return Ok((
                resolution(prior.expect("checked above"), None, None, false),
                None,
            ));
        }
        let prior_handoff_state: Option<String> = if let Some(handoff_id) = prior
            .as_ref()
            .filter(|request| request.state == AgentToolRequestState::ReplanRequired)
            .and_then(|request| request.replan_handoff_id.as_deref())
        {
            sqlx::query_as::query_as("SELECT state FROM agent_handoffs WHERE handoff_id=?1")
                .bind(handoff_id)
                .fetch_optional(&mut *connection)
                .await?
                .map(|(state,): (String,)| state)
        } else {
            None
        };
        if prior_handoff_state.as_deref() == Some("COMPLETED") {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id,
                    role: &input.role,
                    session_id,
                    attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope,
                    request_key,
                    reason: &input.reason,
                    reason_code: "REPLAN_COMPLETED",
                    state: AgentToolRequestState::Resolved,
                    replan_count: prior_count,
                    policy_revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        if let Some(state) = prior_handoff_state.as_deref()
            && matches!(state, "FAILED" | "EXPIRED" | "CANCELLED" | "REJECTED")
        {
            let reason_code = if state == "EXPIRED" {
                "REPLAN_EXPIRED"
            } else {
                "REPLAN_RUNNER_FAILED"
            };
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id,
                    role: &input.role,
                    session_id,
                    attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope,
                    request_key,
                    reason: &input.reason,
                    reason_code,
                    state: AgentToolRequestState::Escalated,
                    replan_count: prior_count,
                    policy_revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            sqlx::query::query(
                "UPDATE agent_tool_requests SET replan_dispatch_token=NULL WHERE request_id=?1",
            )
            .bind(&request.request_id)
            .execute(&mut *connection)
            .await?;
            let request = request_in(connection, &request.request_id)
                .await?
                .ok_or(Error::Conflict("agent tool request disappeared"))?;
            return Ok((resolution(request, None, None, false), None));
        }
        if policy.on_missing_tool == MissingToolAction::Block {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id,
                    role: &input.role,
                    session_id,
                    attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope,
                    request_key,
                    reason: &input.reason,
                    reason_code: "ON_MISSING_TOOL_BLOCKED",
                    state: AgentToolRequestState::Blocked,
                    replan_count: 0,
                    policy_revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        // An in-flight dispatch token or an open replan handoff is the
        // durable "already replanning" fence. A second resolution must observe
        // it rather than dispatch a duplicate.
        let prior_token = match prior.as_ref() {
            Some(request) => request_dispatch_token(connection, &request.request_id).await?,
            None => None,
        };
        let mut already_replanning = prior.as_ref().is_some_and(|request| {
            request.state == AgentToolRequestState::ReplanRequired
                && prior_token
                    .as_deref()
                    .is_some_and(|token| !replan_dispatch_token_is_stale(token, now))
        });
        if !already_replanning
            && prior
                .as_ref()
                .is_some_and(|request| request.state == AgentToolRequestState::ReplanRequired)
            && let Some(handoff_id) = prior
                .as_ref()
                .and_then(|request| request.replan_handoff_id.as_deref())
        {
            let state: Option<(String,)> =
                sqlx::query_as::query_as("SELECT state FROM agent_handoffs WHERE handoff_id=?1")
                    .bind(handoff_id)
                    .fetch_optional(&mut *connection)
                    .await?;
            already_replanning = state.as_ref().is_some_and(|(state,)| {
                !matches!(
                    state.as_str(),
                    "COMPLETED" | "FAILED" | "REJECTED" | "CANCELLED" | "EXPIRED"
                )
            });
        }
        if already_replanning {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id,
                    role: &input.role,
                    session_id,
                    attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope,
                    request_key,
                    reason: &input.reason,
                    reason_code: "REPLAN_ALREADY_DISPATCHED",
                    state: AgentToolRequestState::ReplanRequired,
                    replan_count: prior_count,
                    policy_revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, true), None));
        }
        let next_count = prior_count.saturating_add(1);
        if policy
            .max_replans_before_escalation
            .is_some_and(|max_replans| next_count > max_replans)
        {
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &input.campaign_id,
                    operation_id,
                    role: &input.role,
                    session_id,
                    attempt_id,
                    work_unit_id: input.work_unit_id.as_deref(),
                    tool_id: input.tool_id.as_deref(),
                    capability_class: input.capability_class,
                    requested_scope,
                    request_key,
                    reason: &input.reason,
                    reason_code: "REPLAN_LIMIT_REACHED",
                    state: AgentToolRequestState::Escalated,
                    replan_count: next_count,
                    policy_revision,
                    grant_id: None,
                    owner_request_id: None,
                    at_ms: now,
                },
            )
            .await?;
            return Ok((resolution(request, None, None, false), None));
        }
        let request = upsert_request_in(
            connection,
            RequestWrite {
                campaign_id: &input.campaign_id,
                operation_id,
                role: &input.role,
                session_id,
                attempt_id,
                work_unit_id: input.work_unit_id.as_deref(),
                tool_id: input.tool_id.as_deref(),
                capability_class: input.capability_class,
                requested_scope,
                request_key,
                reason: &input.reason,
                reason_code: "REPLAN_DISPATCHING",
                state: AgentToolRequestState::ReplanRequired,
                replan_count: next_count,
                policy_revision,
                grant_id: None,
                owner_request_id: None,
                at_ms: now,
            },
        )
        .await?;
        let token = format!("dispatch:{now}:{}", Uuid::new_v4());
        let changed = sqlx::query::query(
            "UPDATE agent_tool_requests
             SET replan_dispatch_token=?1,reason_code='REPLAN_DISPATCHING',updated_at=?2
             WHERE request_id=?3
               AND ((?4 IS NULL AND replan_dispatch_token IS NULL)
                    OR replan_dispatch_token=?4)",
        )
        .bind(&token)
        .bind(timestamp(now))
        .bind(&request.request_id)
        .bind(prior_token.as_deref())
        .execute(&mut *connection)
        .await?;
        if changed.rows_affected() == 0 {
            let request = request_in(connection, &request.request_id)
                .await?
                .ok_or(Error::Conflict("agent tool request disappeared"))?;
            return Ok((resolution(request, None, None, true), None));
        }
        Ok((
            resolution(request.clone(), None, None, true),
            Some(ReplanDispatch {
                request_id: request.request_id,
                campaign_id: input.campaign_id.clone(),
                operation_id: operation_id.to_string(),
                replan_count: next_count,
                token,
            }),
        ))
    }

    pub async fn decide_agent_tool_owner_request(
        &self,
        owner_request_id: &str,
        approve: bool,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolRequestResolution, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent tool Owner decision actor/reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let owner = owner_request_in(connection, owner_request_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::RequestNotFound))?;
        if owner.state != "PENDING" {
            return Err(Error::AgentTool(AgentToolError::OwnerRequestDecided));
        }
        let now = now_ms();
        if chrono::DateTime::parse_from_rfc3339(&owner.expires_at)
            .map(|expires| expires.timestamp_millis() <= now)
            .unwrap_or(true)
        {
            sqlx::query::query(
                "UPDATE agent_tool_owner_requests SET state='EXPIRED'
                 WHERE owner_request_id=?1 AND state='PENDING'",
            )
            .bind(owner_request_id)
            .execute(&mut *connection)
            .await?;
            transaction.commit().await?;
            return Err(Error::Conflict("agent tool Owner request has expired"));
        }
        let request = request_in(connection, &owner.request_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::RequestNotFound))?;
        if !approve {
            sqlx::query::query(
                "UPDATE agent_tool_owner_requests
                 SET state='DENIED',decided_by=?1,decided_at=?2,decision_reason=?3
                 WHERE owner_request_id=?4 AND state='PENDING'",
            )
            .bind(actor)
            .bind(timestamp(now))
            .bind(reason)
            .bind(owner_request_id)
            .execute(&mut *connection)
            .await?;
            let request = upsert_request_in(
                connection,
                RequestWrite {
                    campaign_id: &request.campaign_id,
                    operation_id: &request.operation_id,
                    role: &request.role,
                    session_id: &request.session_id,
                    attempt_id: &request.attempt_id,
                    work_unit_id: request.work_unit_id.as_deref(),
                    tool_id: request.tool_id.as_deref(),
                    capability_class: request.capability_class,
                    requested_scope: &request.requested_scope,
                    request_key: &request.request_key,
                    reason: &request.reason,
                    reason_code: "OWNER_DENIED",
                    state: AgentToolRequestState::Denied,
                    replan_count: request.replan_count,
                    policy_revision: request.policy_revision,
                    grant_id: None,
                    owner_request_id: Some(owner_request_id),
                    at_ms: now,
                },
            )
            .await?;
            transaction.commit().await?;
            return Ok(resolution(request, None, None, false));
        }

        if request.attempt_id.trim().is_empty()
            || !attempt_belongs_to_campaign(connection, &request.attempt_id, &request.campaign_id)
                .await?
        {
            return Err(Error::Conflict(
                "agent tool Owner approval requires an exact attempt",
            ));
        }
        let view = active_policy_view(
            connection,
            &ToolPolicyScopeRef::campaign(owner.campaign_id.clone()),
        )
        .await?;
        if view.revision != owner.policy_revision {
            return Err(Error::AgentTool(AgentToolError::PolicyRevisionChanged));
        }
        if !view.policy.enabled {
            return Err(Error::AgentTool(AgentToolError::PolicyDisabled));
        }
        let trusted = trusted_source_ids(connection).await?;
        let entry = match owner.tool_id.as_deref() {
            Some(tool_id) => entry_for_tool(connection, tool_id).await?,
            None => {
                let class =
                    owner
                        .capability_class
                        .ok_or(Error::AgentTool(AgentToolError::Invalid(
                            "Owner request class",
                        )))?;
                candidate_entries(connection, class, &request.role, &trusted)
                    .await?
                    .into_iter()
                    .next()
            }
        }
        .ok_or(Error::AgentTool(AgentToolError::ToolNotInCatalog(
            owner.tool_id.clone().unwrap_or_default(),
        )))?;
        let source = catalog_source_in(connection, &entry.source_id)
            .await?
            .filter(|source| source.trusted)
            .ok_or(Error::AgentTool(AgentToolError::SourceNotTrusted(
                entry.source_id.clone(),
            )))?;
        if !view.policy.source_is_trusted(&source.source_id)
            || !view.policy.class_is_owner_granted(entry.capability_class)
        {
            return Err(Error::AgentTool(AgentToolError::BlockedByPolicy));
        }
        let scope = normalize_grant_scope_for_class(
            entry.capability_class,
            &owner.requested_scope,
            &entry.default_scope,
            &request.attempt_id,
        )
        .map_err(Error::AgentTool)?;
        let grant = insert_grant_in(
            connection,
            GrantIssue {
                campaign_id: &owner.campaign_id,
                operation_id: &request.operation_id,
                role: &request.role,
                session_id: &request.session_id,
                attempt_id: &request.attempt_id,
                work_unit_id: request.work_unit_id.as_deref(),
                entry: &entry,
                scope: &scope,
                policy_revision: view.revision,
                ttl_secs: view.policy.grant_ttl_secs,
                request_id: Some(&request.request_id),
                owner_request_id: Some(owner_request_id),
                now_ms: now,
            },
        )
        .await?;
        sqlx::query::query(
            "UPDATE agent_tool_owner_requests
             SET state='APPROVED',decided_by=?1,decided_at=?2,decision_reason=?3
             WHERE owner_request_id=?4 AND state='PENDING'",
        )
        .bind(actor)
        .bind(timestamp(now))
        .bind(reason)
        .bind(owner_request_id)
        .execute(&mut *connection)
        .await?;
        let request = upsert_request_in(
            connection,
            RequestWrite {
                campaign_id: &request.campaign_id,
                operation_id: &request.operation_id,
                role: &request.role,
                session_id: &request.session_id,
                attempt_id: &request.attempt_id,
                work_unit_id: request.work_unit_id.as_deref(),
                tool_id: request.tool_id.as_deref(),
                capability_class: request.capability_class,
                requested_scope: &scope,
                request_key: &request.request_key,
                reason: &request.reason,
                reason_code: "OWNER_APPROVED",
                state: AgentToolRequestState::Resolved,
                replan_count: request.replan_count,
                policy_revision: view.revision,
                grant_id: Some(&grant.grant_id),
                owner_request_id: Some(owner_request_id),
                at_ms: now,
            },
        )
        .await?;
        let owner = owner_request_in(connection, owner_request_id).await?;
        transaction.commit().await?;
        Ok(resolution(request, Some(grant), owner, false))
    }

    /// Deterministic compiler used by the claim path. It resolves every
    /// requested tool once, then intersects the pack with the trusted catalog,
    /// exact ACTIVE grants and the unit/project scope.
    pub async fn prepare_agent_attempt_tools(
        &self,
        context: &AgentToolAttemptContext<'_>,
    ) -> Result<PreparedAttemptTools, Error> {
        if context.campaign_id.trim().is_empty()
            || context.role.trim().is_empty()
            || context.attempt_id.trim().is_empty()
        {
            return Err(Error::Invalid("agent tool attempt identity"));
        }
        let view = self
            .effective_agent_tool_grant_policy(Some(context.campaign_id))
            .await?;
        if !view.policy.enabled {
            return Err(Error::AgentTool(AgentToolError::PolicyDisabled));
        }
        let unit_write_paths = if context
            .requested_tools
            .iter()
            .any(|tool| tool == "write_file")
        {
            write_scoped_grant_paths(context.unit_paths, context.project_boundary)
                .map_err(Error::AgentTool)?
        } else {
            Vec::new()
        };
        let catalog = self.agent_tool_catalog().await?;
        let read_paths = crate::agent_tools::read_grant_paths(context.project_boundary)
            .map_err(Error::AgentTool)?;
        let mut requested = context.requested_tools.to_vec();
        requested.sort_unstable();
        requested.dedup();
        for tool_id in &requested {
            let entry = catalog.iter().find(|entry| entry.tool_id == *tool_id);
            if let Some(entry) = entry
                && entry.tool_kind.is_local_worker_tool()
            {
                crate::tool_registry::definition_from_catalog(entry).map_err(|reason| {
                    Error::Forbidden(format!("AGENT_V3_TOOL_PACK_INVALID: {reason}"))
                })?;
            }
            let requested_scope = match entry.map(|entry| entry.capability_class) {
                Some(ToolCapabilityClass::ReadRepository) => ToolGrantScope {
                    paths: read_paths.clone(),
                    lease_id: context.work_unit_id.map(str::to_owned),
                    ..ToolGrantScope::default()
                },
                Some(ToolCapabilityClass::WriteScoped) => ToolGrantScope {
                    paths: if unit_write_paths.is_empty() {
                        write_scoped_grant_paths(context.unit_paths, context.project_boundary)
                            .map_err(Error::AgentTool)?
                    } else {
                        unit_write_paths.clone()
                    },
                    lease_id: context.work_unit_id.map(str::to_owned),
                    ..ToolGrantScope::default()
                },
                Some(ToolCapabilityClass::ExecuteFrozen)
                | Some(ToolCapabilityClass::ExecuteArbitrary) => {
                    let class = entry
                        .map(|entry| entry.capability_class)
                        .unwrap_or(ToolCapabilityClass::ExecuteFrozen);
                    ToolGrantScope {
                        argv: if class == ToolCapabilityClass::ExecuteFrozen {
                            if tool_id == "install_tool" {
                                vec![vec!["install_tool".to_string()]]
                            } else {
                                context.check_argv.to_vec()
                            }
                        } else {
                            Vec::new()
                        },
                        lease_id: context
                            .work_unit_id
                            .map(str::to_owned)
                            .or_else(|| Some(context.attempt_id.to_string())),
                        ..ToolGrantScope::default()
                    }
                }
                _ => match tool_id.as_str() {
                    "write_file" => ToolGrantScope {
                        paths: unit_write_paths.clone(),
                        lease_id: context.work_unit_id.map(str::to_owned),
                        ..ToolGrantScope::default()
                    },
                    "install_tool" => ToolGrantScope {
                        argv: vec![vec!["install_tool".to_string()]],
                        lease_id: context
                            .work_unit_id
                            .map(str::to_owned)
                            .or_else(|| Some(context.attempt_id.to_string())),
                        ..ToolGrantScope::default()
                    },
                    "run_command" | "exec" => {
                        let class = if tool_id == "exec" {
                            ToolCapabilityClass::ExecuteArbitrary
                        } else {
                            ToolCapabilityClass::ExecuteFrozen
                        };
                        ToolGrantScope {
                            argv: if class == ToolCapabilityClass::ExecuteFrozen {
                                context.check_argv.to_vec()
                            } else {
                                Vec::new()
                            },
                            lease_id: context
                                .work_unit_id
                                .map(str::to_owned)
                                .or_else(|| Some(context.attempt_id.to_string())),
                            ..ToolGrantScope::default()
                        }
                    }
                    _ => ToolGrantScope::default(),
                },
            };
            let input = AgentToolRequestInput {
                campaign_id: context.campaign_id.to_string(),
                operation_id: Some(context.operation_id.to_string()),
                role: context.role.to_string(),
                session_id: Some(context.session_id.to_string()),
                attempt_id: Some(context.attempt_id.to_string()),
                work_unit_id: context.work_unit_id.map(str::to_owned),
                tool_id: Some(tool_id.clone()),
                capability_class: None,
                requested_scope: Some(requested_scope),
                reason: "V3 session tool compilation".into(),
            };
            let _ = self
                .resolve_agent_tool_request_in_unlocked(&input, false)
                .await?;
        }
        let mut connection = self.pool.acquire().await?;
        let _write = self.write_lock.lock().await;
        expire_grants_in(&mut connection, now_ms()).await?;
        let grants = sqlx::query::query(&format!(
            "SELECT {GRANT_COLUMNS} FROM agent_tool_grants
             WHERE attempt_id=?1 ORDER BY tool_id"
        ))
        .bind(context.attempt_id)
        .fetch_all(&mut *connection)
        .await?;
        let mut parsed = Vec::with_capacity(grants.len());
        for row in &grants {
            parsed.push(grant_from_row(row).await?);
        }
        let catalog = catalog_entries_in(&mut connection).await?;
        let trusted: BTreeSet<String> = view.policy.trusted_sources.iter().cloned().collect();
        let role = context.role;
        let compiled_grants = parsed;
        let mut pack_allowed: Vec<String> = context
            .requested_tools
            .iter()
            .filter(|tool| {
                tool.as_str() != "gateway_call"
                    && catalog.iter().any(|entry| {
                        entry.tool_id == **tool
                            && entry.enabled
                            && entry.tool_kind.is_local_worker_tool()
                    })
            })
            .cloned()
            .collect();
        if !context.requested_gateway_tools.is_empty() {
            pack_allowed.push("gateway_call".into());
        }
        let summaries = context.requested_gateway_tools.to_vec();
        let compiled = compile_session_tools(
            role,
            &pack_allowed,
            &summaries,
            &catalog,
            &trusted,
            &compiled_grants,
            context.attempt_id,
            now_ms(),
        );
        Ok(PreparedAttemptTools {
            policy_revision: view.revision,
            tool_grant_required: true,
            session_id: context.session_id.to_string(),
            compiled,
        })
    }

    async fn resolve_agent_tool_request_in_unlocked(
        &self,
        input: &AgentToolRequestInput,
        runner_available: bool,
    ) -> Result<AgentToolRequestResolution, Error> {
        let mut resolution;
        let dispatch;
        {
            let _write = self.write_lock.lock().await;
            let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
            (resolution, dispatch) = self
                .resolve_agent_tool_request_in(&mut transaction, input, "CORE")
                .await?;
            transaction.commit().await?;
        }
        self.finish_replan_dispatch(&mut resolution, dispatch, runner_available)
            .await?;
        Ok(resolution)
    }

    async fn finish_replan_dispatch(
        &self,
        resolution: &mut AgentToolRequestResolution,
        dispatch: Option<ReplanDispatch>,
        runner_available: bool,
    ) -> Result<(), Error> {
        let Some(dispatch) = dispatch else {
            return Ok(());
        };
        if !runner_available {
            self.escalate_agent_tool_replan(
                &dispatch,
                "REPLAN_RUNNER_UNAVAILABLE",
                "no production tool-replan consumer is wired",
            )
            .await?;
            if let Ok(request) = self.agent_tool_request(&dispatch.request_id).await {
                resolution.fallback_permitted = false;
                resolution.request = request;
            }
            return Ok(());
        }
        let outcome = self.dispatch_tool_replan_handoff(&dispatch).await;
        match outcome {
            Ok(Some(handoff_id)) => {
                match self
                    .attach_agent_tool_replan(&dispatch.request_id, &dispatch.token, &handoff_id)
                    .await
                {
                    Ok(true) => {}
                    Ok(false) => {
                        // The request was escalated or another resolver won
                        // the CAS. Do not leave a dispatched handoff orphaned.
                        let _ = self
                            .transition_agent_handoff(
                                &handoff_id,
                                HandoffState::Cancelled,
                                "core",
                                "tool request no longer awaits this replan",
                            )
                            .await;
                    }
                    Err(error) => {
                        let detail = error.to_string();
                        let _ = self
                            .escalate_agent_tool_replan(&dispatch, "REPLAN_ATTACH_FAILED", &detail)
                            .await;
                    }
                }
            }
            Ok(None) => {}
            Err(error) => {
                let detail = error.to_string();
                let _ = self
                    .escalate_agent_tool_replan(&dispatch, "REPLAN_DISPATCH_FAILED", &detail)
                    .await;
            }
        }
        if let Ok(request) = self.agent_tool_request(&dispatch.request_id).await {
            resolution.fallback_permitted = request.state == AgentToolRequestState::ReplanRequired;
            resolution.request = request;
        }
        Ok(())
    }

    async fn dispatch_tool_replan_handoff(
        &self,
        dispatch: &ReplanDispatch,
    ) -> Result<Option<String>, Error> {
        let Some(lead) = self
            .latest_agent_session(&dispatch.campaign_id, "lead")
            .await?
            .filter(|session| matches!(session.state.as_str(), "ACTIVE" | "IDLE"))
        else {
            self.escalate_agent_tool_replan(
                dispatch,
                "REPLAN_RUNNER_UNAVAILABLE",
                "no active Lead session can produce a tool replan",
            )
            .await?;
            return Ok(None);
        };
        let Some(planner) = self
            .latest_agent_session(&dispatch.campaign_id, "planner")
            .await?
            .filter(|session| matches!(session.state.as_str(), "ACTIVE" | "IDLE"))
        else {
            self.escalate_agent_tool_replan(
                dispatch,
                "REPLAN_RUNNER_UNAVAILABLE",
                "no active Planner session can consume a tool replan",
            )
            .await?;
            return Ok(None);
        };
        let facts = self.agent_campaign_facts(&dispatch.campaign_id).await?;
        let Some(tool_pack_revision) = facts.tool_pack_revisions.get("planner") else {
            self.escalate_agent_tool_replan(
                dispatch,
                "REPLAN_CONFIGURATION_MISSING",
                "the frozen Campaign has no Planner tool-pack revision",
            )
            .await?;
            return Ok(None);
        };
        let handoff_id = format!("tool-replan-{}", Uuid::new_v4());
        let reason = format!(
            "tool replan {} for request {} (attempt {})",
            dispatch.replan_count, dispatch.request_id, dispatch.campaign_id
        );
        let inputs = serde_json::json!({
            "kind": "TOOL_REPLAN",
            "requestId": dispatch.request_id,
            "replanCount": dispatch.replan_count,
            "campaignId": dispatch.campaign_id,
            "operationId": dispatch.operation_id,
        });
        let evidence = vec![EvidenceRef {
            r#ref: format!("tool-request:{}", dispatch.request_id),
            sha256: super::sha256_hex(dispatch.request_id.as_bytes()),
        }];
        let context = lead_handoff_context(
            &handoff_id,
            &dispatch.request_id,
            &format!(
                "tool-replan:{}:{}",
                dispatch.request_id, dispatch.replan_count
            ),
            &lead,
            facts.risk,
            facts.assurance,
            tool_pack_revision,
            facts.allowed_paths.clone(),
            facts.forbidden_paths.clone(),
            facts.max_output_bytes,
            inputs,
            evidence,
            None,
            None,
            None,
            Duration::from_secs(900),
        );
        let snapshot = RoutingSnapshot::new(&dispatch.campaign_id, &dispatch.operation_id);
        let decision = RoutingDecision::route(&snapshot, "planner", HandoffTask::Plan, reason, 100);
        let Some(mut envelope) = routing_handoff(&decision, &context)
            .map_err(|error| Error::Forbidden(format!("AGENT_TOOL_REPLAN: {error}")))?
        else {
            self.escalate_agent_tool_replan(
                dispatch,
                "REPLAN_CONFIGURATION_MISSING",
                "the Planner task has no expected schema",
            )
            .await?;
            return Ok(None);
        };
        envelope.to_session_id = Some(planner.session_id.clone());
        if let Err(error) = self
            .admit_agent_handoff(&envelope, Utc::now(), "core")
            .await
        {
            self.escalate_agent_tool_replan(dispatch, "REPLAN_DISPATCH_FAILED", &error.to_string())
                .await?;
            return Ok(None);
        }
        self.transition_agent_handoff(
            &handoff_id,
            HandoffState::Dispatched,
            "core",
            "tool replan dispatched to the Planner session",
        )
        .await?;
        self.record_agent_runtime_event(
            &dispatch.campaign_id,
            &dispatch.operation_id,
            "TOOL_REPLAN_DISPATCHED",
            serde_json::json!({
                "requestId": dispatch.request_id,
                "handoffId": handoff_id,
                "replanCount": dispatch.replan_count,
                "plannerSessionId": planner.session_id,
            }),
            "core",
        )
        .await?;
        Ok(Some(handoff_id))
    }

    async fn attach_agent_tool_replan(
        &self,
        request_id: &str,
        token: &str,
        handoff_id: &str,
    ) -> Result<bool, Error> {
        let _write = self.write_lock.lock().await;
        let result = sqlx::query::query(
            "UPDATE agent_tool_requests
             SET replan_handoff_id=?1,replan_dispatch_token=NULL,
                 reason_code='REPLAN_DISPATCHED',updated_at=?2
             WHERE request_id=?3 AND replan_dispatch_token=?4
               AND state='REPLAN_REQUIRED'",
        )
        .bind(handoff_id)
        .bind(timestamp(now_ms()))
        .bind(request_id)
        .bind(token)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    async fn escalate_agent_tool_replan(
        &self,
        dispatch: &ReplanDispatch,
        reason_code: &str,
        detail: &str,
    ) -> Result<(), Error> {
        {
            let _write = self.write_lock.lock().await;
            sqlx::query::query(
                "UPDATE agent_tool_requests
                 SET state='ESCALATED',reason_code=?1,
                     replan_dispatch_token=NULL,updated_at=?2
                 WHERE request_id=?3",
            )
            .bind(reason_code)
            .bind(timestamp(now_ms()))
            .bind(&dispatch.request_id)
            .execute(&self.pool)
            .await?;
        }
        self.record_agent_runtime_event(
            &dispatch.campaign_id,
            &dispatch.operation_id,
            "TOOL_REPLAN_ESCALATED",
            serde_json::json!({
                "requestId": dispatch.request_id,
                "reasonCode": reason_code,
                "detail": detail.chars().take(1_024).collect::<String>(),
            }),
            "core",
        )
        .await?;
        Ok(())
    }

    pub async fn agent_tool_request(
        &self,
        request_id: &str,
    ) -> Result<AgentToolRequestRecord, Error> {
        let mut connection = self.pool.acquire().await?;
        request_in(&mut connection, request_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::RequestNotFound))
    }

    pub async fn agent_tool_request_for_handoff(
        &self,
        handoff_id: &str,
    ) -> Result<Option<AgentToolRequestRecord>, Error> {
        let mut connection = self.pool.acquire().await?;
        request_by_handoff(&mut connection, handoff_id).await
    }

    /// Apply a completed replan to the tool request. The state guard makes a
    /// late completion harmless after escalation or a newer request.
    pub async fn resolve_agent_tool_replan(
        &self,
        handoff_id: &str,
        reason_code: &str,
    ) -> Result<Option<AgentToolRequestRecord>, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let Some(request) = request_by_handoff(connection, handoff_id).await? else {
            transaction.rollback().await?;
            return Ok(None);
        };
        sqlx::query::query(
            "UPDATE agent_tool_requests
             SET state='RESOLVED',reason_code=?1,updated_at=?2
             WHERE request_id=?3 AND state='REPLAN_REQUIRED'
               AND replan_handoff_id=?4",
        )
        .bind(reason_code)
        .bind(timestamp(now_ms()))
        .bind(&request.request_id)
        .bind(handoff_id)
        .execute(&mut *connection)
        .await?;
        let updated = request_in(connection, &request.request_id).await?;
        transaction.commit().await?;
        Ok(updated)
    }

    /// A runner failure is terminal for this request. A later resolution cannot
    /// overwrite it because `missing_tool_in` only dispatches from
    /// `REPLAN_REQUIRED` and the escalation path is monotonic.
    pub async fn fail_agent_tool_replan(
        &self,
        handoff_id: &str,
        reason_code: &str,
    ) -> Result<Option<AgentToolRequestRecord>, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let Some(request) = request_by_handoff(connection, handoff_id).await? else {
            transaction.rollback().await?;
            return Ok(None);
        };
        sqlx::query::query(
            "UPDATE agent_tool_requests
             SET state='ESCALATED',reason_code=?1,replan_dispatch_token=NULL,updated_at=?2
             WHERE request_id=?3 AND state='REPLAN_REQUIRED'",
        )
        .bind(reason_code)
        .bind(timestamp(now_ms()))
        .bind(&request.request_id)
        .execute(&mut *connection)
        .await?;
        let updated = request_in(connection, &request.request_id).await?;
        transaction.commit().await?;
        Ok(updated)
    }

    pub async fn has_agent_v3_tool_pack(&self, campaign_id: &str) -> Result<bool, Error> {
        let row: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT 1 FROM agent_v3_tool_packs WHERE campaign_id=?1 LIMIT 1",
        )
        .bind(campaign_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// Atomically claim a DISPATCHED tool-replan handoff for one runner. The
    /// handoff transition is state-guarded, so a concurrent runner receives
    /// `false` instead of starting a second model call.
    pub async fn claim_agent_tool_replan_handoff(&self, handoff_id: &str) -> Result<bool, Error> {
        let row: Option<(String,)> =
            sqlx::query_as::query_as("SELECT state FROM agent_handoffs WHERE handoff_id=?1")
                .bind(handoff_id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((state,)) = row else {
            return Ok(false);
        };
        if state != "DISPATCHED" {
            return Ok(false);
        }
        match self
            .transition_agent_handoff(
                handoff_id,
                HandoffState::Accepted,
                "core",
                "tool replan claimed by the Planner runner",
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(Error::Conflict(_)) | Err(Error::Forbidden(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn authorize_agent_tool_gateway_call(
        &self,
        worker_id: &str,
        attempt_id: &str,
        generation: i64,
        grant_id: &str,
        session_id: Option<&str>,
        tool_id: &str,
        arguments: &Value,
    ) -> Result<AgentToolGatewayAuthorization, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let now = now_ms();
        expire_grants_in(connection, now).await?;
        let grant = grant_in(connection, grant_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::GrantNotFound))?;
        if session_id != Some(grant.session_id.as_str()) {
            return Err(Error::AgentTool(AgentToolError::GrantBindingMismatch));
        }
        let lease: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT wl.generation FROM worker_leases wl
             WHERE wl.attempt_id=?1 AND wl.worker_id=?2 AND wl.generation=?3
               AND wl.expires_at_ms>?4",
        )
        .bind(attempt_id)
        .bind(worker_id)
        .bind(generation)
        .bind(now)
        .fetch_optional(&mut *connection)
        .await?;
        if lease.is_none() {
            return Err(Error::Forbidden(
                "agent tool grant requires the exact live Worker lease".into(),
            ));
        }
        let campaign: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT r.campaign_id FROM attempts a JOIN runs r ON r.id=a.run_id
             WHERE a.id=?1",
        )
        .bind(attempt_id)
        .fetch_optional(&mut *connection)
        .await?;
        if campaign.as_ref().map(|(id,)| id) != Some(&grant.campaign_id) {
            return Err(Error::AgentTool(AgentToolError::GrantBindingMismatch));
        }
        if grant.capability_class == ToolCapabilityClass::Network {
            let Some(object) = arguments.as_object() else {
                return Err(Error::AgentTool(AgentToolError::GrantScopeMismatch));
            };
            if object.len() != 1 || !grant.scope.network {
                return Err(Error::AgentTool(AgentToolError::GrantScopeMismatch));
            }
            let Some(url) = object.get("url").and_then(Value::as_str) else {
                return Err(Error::AgentTool(AgentToolError::GrantScopeMismatch));
            };
            validate_gateway_grant_call(&grant, tool_id, attempt_id, now, Some(url))
                .map_err(Error::AgentTool)?;
        } else {
            let url = arguments.get("url").and_then(Value::as_str);
            validate_gateway_grant_call(&grant, tool_id, attempt_id, now, url)
                .map_err(Error::AgentTool)?;
        }
        insert_grant_audit(
            connection,
            grant_id,
            "GATEWAY_CALL",
            worker_id,
            "Core revalidated the exact grant before the gateway call",
            now,
        )
        .await?;
        transaction.commit().await?;
        Ok(AgentToolGatewayAuthorization {
            requires_delivery_authorization: grant
                .capability_class
                .requires_delivery_authorization(),
            grant,
        })
    }

    pub async fn consume_agent_tool_grant(
        &self,
        grant_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<AgentToolGrant, Error> {
        if actor.trim().is_empty() || reason.trim().is_empty() {
            return Err(Error::Invalid("agent tool consume actor/reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let connection = &mut *transaction;
        let grant = grant_in(connection, grant_id)
            .await?
            .ok_or(Error::AgentTool(AgentToolError::GrantNotFound))?;
        if grant.state != AgentToolGrantState::Active {
            return Err(Error::Conflict("agent tool grant is not ACTIVE"));
        }
        sqlx::query::query(
            "UPDATE agent_tool_grants
             SET state='CONSUMED',consumed_at=?1 WHERE grant_id=?2 AND state='ACTIVE'",
        )
        .bind(timestamp(now_ms()))
        .bind(grant_id)
        .execute(&mut *connection)
        .await?;
        insert_grant_audit(connection, grant_id, "CONSUME", actor, reason, now_ms()).await?;
        transaction.commit().await?;
        self.agent_tool_grant(grant_id).await
    }
}

async fn insert_policy_revision(
    connection: &mut SqliteConnection,
    revision: u32,
    scope: &ToolPolicyScopeRef,
    policy: &AgentToolAcquisitionPolicy,
    actor: &str,
    reason: &str,
    at_ms: i64,
) -> Result<(), Error> {
    let policy = policy.clone().normalized();
    policy.validate().map_err(Error::AgentTool)?;
    let manifest = policy_source_manifest(&policy);
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_policy_revisions
         (scope_kind,scope_id,revision,enabled,trusted_sources_json,
          auto_grant_classes_json,owner_grant_classes_json,max_grants_per_attempt,
          grant_ttl_secs,max_ttl_secs,max_replans_before_escalation,on_missing_tool,
          source_manifest_json,created_by,reason,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
    )
    .bind(scope.kind())
    .bind(scope.id())
    .bind(i64::from(revision))
    .bind(i64::from(u8::from(policy.enabled)))
    .bind(encode(
        &policy.trusted_sources,
        "agent tool policy sources",
    )?)
    .bind(encode(
        &policy
            .auto_grant_classes
            .iter()
            .map(|class| class.as_str())
            .collect::<Vec<_>>(),
        "agent tool policy auto classes",
    )?)
    .bind(encode(
        &policy
            .owner_grant_classes
            .iter()
            .map(|class| class.as_str())
            .collect::<Vec<_>>(),
        "agent tool policy owner classes",
    )?)
    .bind(policy.max_grants_per_attempt.map(i64::from))
    .bind(i64::from(policy.grant_ttl_secs))
    .bind(i64::from(policy.max_ttl_secs))
    .bind(policy.max_replans_before_escalation.map(i64::from))
    .bind(policy.on_missing_tool.as_str())
    .bind(encode(&manifest, "agent tool policy manifest")?)
    .bind(actor)
    .bind(reason)
    .bind(timestamp(at_ms))
    .execute(&mut *connection)
    .await
    .map_err(map_sql)?;
    Ok(())
}

async fn insert_policy_audit(
    connection: &mut SqliteConnection,
    scope: &ToolPolicyScopeRef,
    revision: u32,
    action: &str,
    actor: &str,
    reason: &str,
    at_ms: i64,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO agent_tool_grant_policy_audit
         (audit_id,scope_kind,scope_id,revision,action,actor,reason,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(format!("audit-{}", Uuid::new_v4()))
    .bind(scope.kind())
    .bind(scope.id())
    .bind(i64::from(revision))
    .bind(action)
    .bind(actor)
    .bind(reason)
    .bind(timestamp(at_ms))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replan_graph() -> &'static str {
        r#"{
            "units":[{
                "id":"replan-unit",
                "title":"Replan",
                "objective":"Resolve missing tool",
                "dependsOn":[],
                "paths":["native/src/v3_e2e.rs"],
                "acceptance":["replanned"]
            }],
            "assumptions":[],
            "risks":[],
            "reviewPlan":{
                "requiredSpecializations":[
                    {"specialization":"functional","rationale":"verify the replanned unit behavior","evidenceRefs":["handoff:replan"]},
                    {"specialization":"architecture","rationale":"verify the changed boundary","evidenceRefs":["handoff:replan"]},
                    {"specialization":"code_quality","rationale":"verify maintainability","evidenceRefs":["handoff:replan"]},
                    {"specialization":"testing","rationale":"verify acceptance coverage","evidenceRefs":["handoff:replan"]}
                ],
                "requestedMode":"COMBINED"
            }
        }"#
    }

    async fn temp_db(prefix: &str) -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!("{prefix}-{}.sqlite", uuid::Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    async fn seed_campaign(db: &Database, campaign_id: &str) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES (?1,'/repo','base',?2,'')",
        )
        .bind(format!("project-{campaign_id}"))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions(id,project_id,objective,provider,model,risk,status,
              objective_sha256,created_at)
             VALUES (?1,?2,'objective','fixture','fixture','R1','DRAFT',?3,?4)",
        )
        .bind(format!("action-{campaign_id}"))
        .bind(format!("project-{campaign_id}"))
        .bind("b".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES (?1,?2,'BLOCKED_AUTHORIZATION',?3)",
        )
        .bind(campaign_id)
        .bind(format!("action-{campaign_id}"))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn seed_attempt(db: &Database, campaign_id: &str, attempt_id: &str) {
        let now = Utc::now().to_rfc3339();
        let run_id = format!("run-{attempt_id}");
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES (?1,?2,'LEASED',?3)",
        )
        .bind(attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn seed_attempt_scope(
        db: &Database,
        campaign_id: &str,
        attempt_id: &str,
        unit_id: &str,
        unit_paths: &[String],
        boundary: &[String],
        checks: &[Vec<String>],
    ) {
        let now = Utc::now().to_rfc3339();
        let spec = serde_json::json!({
            "schema_version": 1,
            "allowed_paths": boundary,
            "checks": checks.iter().enumerate().map(|(index, argv)| serde_json::json!({
                "id": format!("check-{index}"),
                "kind": "test",
                "description": "frozen check",
                "command": argv,
                "expectExit": 0,
                "timeoutSecs": 60
            })).collect::<Vec<_>>(),
        });
        let spec_json = spec.to_string();
        sqlx::query::query(
            "INSERT INTO action_specs(action_id,spec_json,spec_sha256) VALUES (?1,?2,?3)",
        )
        .bind(format!("action-{campaign_id}"))
        .bind(&spec_json)
        .bind(super::super::sha256_hex(spec_json.as_bytes()))
        .execute(&db.pool)
        .await
        .unwrap();
        let run_id = format!("run-{attempt_id}");
        sqlx::query::query(
            "INSERT INTO runs(id,campaign_id,status,created_at)
             VALUES (?1,?2,'RUNNING',?3)",
        )
        .bind(&run_id)
        .bind(campaign_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES (?1,?2,'LEASED',?3)",
        )
        .bind(attempt_id)
        .bind(&run_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agent_campaign_work_units
             (campaign_id,graph_revision,unit_id,sequence,status,spec_revision,
              spec_sha256,unit_spec_json,unit_spec_sha256,paths_json,depends_on_json,
              run_id,attempt_id,created_at,updated_at)
             VALUES (?1,1,?2,0,'RUNNING',1,?3,'{}',?3,?4,'[]',?5,?6,?7,?7)",
        )
        .bind(campaign_id)
        .bind(unit_id)
        .bind("a".repeat(64))
        .bind(serde_json::to_string(unit_paths).unwrap())
        .bind(&run_id)
        .bind(attempt_id)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn migration_seeds_the_owner_policy_and_trusted_catalog() {
        let (path, db) = temp_db("factory-agent-tools-seed").await;
        let view = db
            .agent_tool_grant_policy_view(&ToolPolicyScopeRef::Deployment)
            .await
            .unwrap();
        assert_eq!(view.revision, 2);
        assert_eq!(view.default_revision, 2);
        assert_eq!(view.policy.auto_grant_classes.len(), 6);
        assert_eq!(
            view.policy.owner_grant_classes,
            vec![
                ToolCapabilityClass::Network,
                ToolCapabilityClass::Secrets,
                ToolCapabilityClass::ExecuteArbitrary
            ]
        );
        assert_eq!(view.source_manifest.len(), 9);
        assert!(
            view.source_manifest
                .values()
                .all(|value| value == "SEEDED_DEFAULT")
        );
        let sources = db.agent_tool_catalog_sources().await.unwrap();
        assert!(
            sources
                .iter()
                .any(|source| source.source_id == "context7" && source.trusted)
        );
        let catalog = db.agent_tool_catalog().await.unwrap();
        assert!(catalog.iter().any(|entry| entry.tool_id == "write_file"));
        assert!(catalog.iter().any(|entry| entry.tool_id == "run_command"
            && entry.capability_class == ToolCapabilityClass::ExecuteFrozen));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn policy_put_reset_and_audit_are_revisioned() {
        let (path, db) = temp_db("factory-agent-tools-policy").await;
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.grant_ttl_secs = 120;
        policy.max_ttl_secs = 600;
        let view = db
            .update_agent_tool_grant_policy(
                &ToolPolicyScopeRef::Deployment,
                2,
                &policy,
                "owner",
                "tighter TTL",
            )
            .await
            .unwrap();
        assert_eq!(view.revision, 3);
        assert_eq!(view.policy.grant_ttl_secs, 120);
        assert_eq!(view.source_manifest["grantTtlSecs"], "OWNER");
        assert_eq!(view.source_manifest["enabled"], "SEEDED_DEFAULT");
        let stale = db
            .update_agent_tool_grant_policy(
                &ToolPolicyScopeRef::Deployment,
                2,
                &policy,
                "owner",
                "stale",
            )
            .await;
        assert!(matches!(stale, Err(Error::Conflict(_))));
        let reset = db
            .reset_agent_tool_grant_policy(
                &ToolPolicyScopeRef::Deployment,
                "owner",
                "restore default",
            )
            .await
            .unwrap();
        assert_eq!(reset.revision, 4);
        assert_eq!(reset.policy.grant_ttl_secs, 900);
        let audit = db
            .agent_tool_grant_policy_audit(&ToolPolicyScopeRef::Deployment)
            .await
            .unwrap();
        assert_eq!(audit.len(), 2);
        assert_eq!(audit[0].action, "RESET");
        assert_eq!(audit[1].action, "PUT");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn campaign_policy_inherits_deployment_then_overrides() {
        let (path, db) = temp_db("factory-agent-tools-campaign-policy").await;
        seed_campaign(&db, "campaign-policy").await;
        let inherited = db
            .effective_agent_tool_grant_policy(Some("campaign-policy"))
            .await
            .unwrap();
        assert!(inherited.inherited);
        assert_eq!(
            inherited.scope,
            ToolPolicyScopeRef::campaign("campaign-policy")
        );
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.max_replans_before_escalation = Some(4);
        let view = db
            .update_agent_tool_grant_policy(
                &ToolPolicyScopeRef::campaign("campaign-policy"),
                0,
                &policy,
                "owner",
                "campaign override",
            )
            .await
            .unwrap();
        assert!(!view.inherited);
        assert_eq!(view.revision, 2);
        assert_eq!(view.policy.max_replans_before_escalation, Some(4));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn untrusted_new_source_never_auto_grants() {
        let (path, db) = temp_db("factory-agent-tools-untrusted").await;
        seed_campaign(&db, "campaign-untrusted").await;
        db.register_agent_tool_source(
            "new-mcp",
            AgentToolCatalogSourceKind::McpServer,
            "New MCP",
            "",
            "owner",
            "register for review",
        )
        .await
        .unwrap();
        db.register_agent_tool_entry(
            "new-mcp.fetch",
            "new-mcp",
            ToolCapabilityClass::NewMcpServer,
            true,
            false,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope::default(),
            &["implementer".to_string()],
            true,
            "owner",
            "register for review",
        )
        .await
        .unwrap();
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-untrusted".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: None,
                    attempt_id: None,
                    work_unit_id: None,
                    tool_id: Some("new-mcp.fetch".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "need the new source".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(resolution.request.state, AgentToolRequestState::Blocked);
        assert_eq!(resolution.request.reason_code, "SOURCE_NOT_TRUSTED");
        assert!(resolution.grant.is_none());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn owner_class_creates_a_non_blocking_owner_request() {
        let (path, db) = temp_db("factory-agent-tools-owner").await;
        seed_campaign(&db, "campaign-owner").await;
        seed_attempt(&db, "campaign-owner", "attempt-owner").await;
        db.register_agent_tool_source(
            "net-mcp",
            AgentToolCatalogSourceKind::McpServer,
            "Network MCP",
            "https://example.com/mcp",
            "owner",
            "register",
        )
        .await
        .unwrap();
        db.trust_agent_tool_source("net-mcp", "owner", "trusted explicitly")
            .await
            .unwrap();
        db.register_agent_tool_entry(
            "net-mcp.fetch",
            "net-mcp",
            ToolCapabilityClass::Network,
            true,
            false,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope {
                urls: vec!["https://example.com/".into()],
                network: true,
                ..ToolGrantScope::default()
            },
            &["implementer".to_string()],
            true,
            "owner",
            "register",
        )
        .await
        .unwrap();
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.trusted_sources.push("net-mcp".into());
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-owner"),
            0,
            &policy,
            "owner",
            "trust net mcp",
        )
        .await
        .unwrap();
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-owner".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: None,
                    attempt_id: Some("attempt-owner".into()),
                    work_unit_id: None,
                    tool_id: Some("net-mcp.fetch".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "need network".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(
            resolution.request.state,
            AgentToolRequestState::OwnerPending
        );
        assert!(!resolution.fallback_permitted);
        assert!(resolution.owner_request.is_some());
        assert!(resolution.grant.is_none());
        let owner = db.agent_tool_owner_requests(Some("PENDING")).await.unwrap();
        assert_eq!(owner.len(), 1);
        let approved = db
            .decide_agent_tool_owner_request(
                &owner[0].owner_request_id,
                true,
                "owner",
                "approve exact URL",
            )
            .await
            .unwrap();
        assert_eq!(approved.request.state, AgentToolRequestState::Resolved);
        assert!(approved.grant.is_some());
        assert!(approved.grant.as_ref().unwrap().capability_class == ToolCapabilityClass::Network);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn missing_tool_reuses_open_replan_then_escalates_on_runner_failure() {
        let (path, db) = temp_db("factory-agent-tools-replan-dispatch").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-replan-dispatch",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.max_replans_before_escalation = Some(1);
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-v3-e2e"),
            0,
            &policy,
            "owner",
            "one bounded replan",
        )
        .await
        .unwrap();
        let input = AgentToolRequestInput {
            campaign_id: "campaign-v3-e2e".into(),
            operation_id: None,
            role: "implementer".into(),
            session_id: Some(assignment.agent_session_id.clone()),
            attempt_id: Some(assignment.lease.attempt_id.clone()),
            work_unit_id: Some("unit-v3-e2e".into()),
            tool_id: Some("missing.tool".into()),
            capability_class: None,
            requested_scope: None,
            reason: "missing helper".into(),
        };
        let first = db
            .resolve_agent_tool_request_with_runner(&input, "owner", true)
            .await
            .unwrap();
        assert_eq!(first.request.state, AgentToolRequestState::ReplanRequired);
        assert_eq!(first.request.replan_count, 1);
        assert_eq!(first.request.reason_code, "REPLAN_DISPATCHED");
        assert!(first.fallback_permitted);
        let handoff_id = first
            .request
            .replan_handoff_id
            .clone()
            .expect("a replan handoff");
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Dispatched);
        assert_eq!(handoff.envelope.task, HandoffTask::Plan);
        assert_eq!(handoff.envelope.from_role, "lead");
        assert_eq!(handoff.envelope.to_role, "planner");
        assert_eq!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .len(),
            1
        );

        // Re-resolving while the handoff is open must observe it, not mint a
        // second replan or increment the bounded count.
        let repeated = db
            .resolve_agent_tool_request_with_runner(&input, "owner", true)
            .await
            .unwrap();
        assert_eq!(repeated.request.replan_count, 1);
        assert_eq!(
            repeated.request.replan_handoff_id.as_deref(),
            Some(handoff_id.as_str())
        );
        assert_eq!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .len(),
            1
        );

        // A failed Planner runner is a second failure: escalate, never
        // dispatch a duplicate paid handoff.
        db.transition_agent_handoff(
            &handoff_id,
            HandoffState::Failed,
            "fake-planner",
            "fake runner failure",
        )
        .await
        .unwrap();
        let escalated = db
            .resolve_agent_tool_request_with_runner(&input, "owner", true)
            .await
            .unwrap();
        assert_eq!(escalated.request.state, AgentToolRequestState::Escalated);
        assert_eq!(escalated.request.reason_code, "REPLAN_RUNNER_FAILED");
        assert!(!escalated.fallback_permitted);
        assert_eq!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .len(),
            1,
            "escalation must not create a second replan"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn fake_replan_runner_claims_completes_and_resolves_without_escalation() {
        let (path, db) = temp_db("factory-agent-tools-replan-runner").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-replan-runner",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.runner.tool".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "missing tool handled by the fake runner".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        assert_eq!(
            resolution.request.state,
            AgentToolRequestState::ReplanRequired
        );
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Dispatched);
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        assert_eq!(planner.state, "ACTIVE");
        let graph = replan_graph();
        let provider = crate::agent_runtime::provider::FakeAgentProvider::new().respond(
            &planner.provider,
            &planner.model,
            graph,
        );
        let outcome = crate::agent_runtime::run_tool_replan(&db, &provider, &handoff_id)
            .await
            .unwrap();
        assert_eq!(outcome.graph_units, 1);
        assert_eq!(outcome.request_state, Some(AgentToolRequestState::Resolved));
        assert_eq!(provider.calls().len(), 1);
        let completed = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(completed.state, HandoffState::Completed);
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Resolved);
        assert_eq!(request.reason_code, "REPLAN_COMPLETED");
        assert_ne!(request.state, AgentToolRequestState::Escalated);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn completed_replan_with_a_pending_request_is_reused_without_a_second_paid_call() {
        let (path, db) = temp_db("factory-agent-tools-replan-completed-window").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-replan-completed-window",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let input = AgentToolRequestInput {
            campaign_id: "campaign-v3-e2e".into(),
            operation_id: None,
            role: "implementer".into(),
            session_id: Some(assignment.agent_session_id.clone()),
            attempt_id: Some(assignment.lease.attempt_id.clone()),
            work_unit_id: Some("unit-v3-e2e".into()),
            tool_id: Some("missing.completed.window".into()),
            capability_class: None,
            requested_scope: None,
            reason: "completion/resolve window".into(),
        };
        let resolution = db
            .resolve_agent_tool_request_with_runner(&input, "owner", true)
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        let graph = replan_graph();
        let provider = crate::agent_runtime::provider::FakeAgentProvider::new().respond(
            &planner.provider,
            &planner.model,
            graph,
        );
        crate::agent_runtime::run_tool_replan(&db, &provider, &handoff_id)
            .await
            .unwrap();
        assert_eq!(provider.calls().len(), 1, "one paid planner call");
        // Simulate a crash or a legacy write that completed the handoff before
        // the request row was resolved.
        sqlx::query::query(
            "UPDATE agent_tool_requests
             SET state='REPLAN_REQUIRED',reason_code='MISSING_TOOL_REPLAN_REQUIRED'
             WHERE request_id=?1",
        )
        .bind(&resolution.request.request_id)
        .execute(&db.pool)
        .await
        .unwrap();
        let first_db = db.clone();
        let second_db = db.clone();
        let first_input = input.clone();
        let (first, second) = tokio::join!(
            first_db.resolve_agent_tool_request_with_runner(&first_input, "owner", true),
            second_db.resolve_agent_tool_request_with_runner(&input, "owner", true),
        );
        assert!(first.is_ok(), "{first:?}");
        assert!(second.is_ok(), "{second:?}");
        eprintln!(
            "first={:?} second={:?} handoffs={:?} calls={}",
            first.as_ref().map(|r| (
                &r.request.state,
                r.request.replan_count,
                &r.request.replan_handoff_id
            )),
            second.as_ref().map(|r| (
                &r.request.state,
                r.request.replan_count,
                &r.request.replan_handoff_id
            )),
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .iter()
                .map(|h| h.state)
                .collect::<Vec<_>>(),
            provider.calls().len()
        );
        assert_eq!(provider.calls().len(), 1, "COMPLETED must be reused");
        assert_eq!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .len(),
            1
        );
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Resolved);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn expired_replan_handoff_never_calls_the_provider() {
        let (path, db) = temp_db("factory-agent-tools-replan-expired").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-replan-expired",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.expired.tool".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "expiry fence".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        let mut handoff = db.agent_handoff(&handoff_id).await.unwrap();
        handoff.envelope.expires_at = (Utc::now() - chrono::Duration::seconds(1)).to_rfc3339();
        let envelope_json = serde_json::to_string(&handoff.envelope).unwrap();
        sqlx::query::query("DROP TRIGGER agent_handoffs_immutable_identity")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_handoffs SET envelope_json=?1, expires_at=?2 WHERE handoff_id=?3",
        )
        .bind(&envelope_json)
        .bind(&handoff.envelope.expires_at)
        .bind(&handoff_id)
        .execute(&db.pool)
        .await
        .unwrap();
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        let provider = crate::agent_runtime::provider::FakeAgentProvider::new().respond(
            &planner.provider,
            &planner.model,
            "{\"units\":[],\"assumptions\":[],\"risks\":[]}",
        );
        let error = crate::agent_runtime::run_tool_replan(&db, &provider, &handoff_id)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            crate::agent_runtime::AgentRuntimeError::ToolReplanExpired
        ));
        assert_eq!(
            provider.calls().len(),
            0,
            "expired handoff must not call the provider"
        );
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Expired);
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Escalated);
        assert_eq!(request.reason_code, "REPLAN_EXPIRED");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn second_replan_runner_observed_accepted_handoff_without_failing_it() {
        let (path, db) = temp_db("factory-agent-tools-replan-two-runners").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-replan-two", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.two.runners".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "two runners".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        let graph = replan_graph();
        let first_provider = crate::agent_runtime::provider::FakeAgentProvider::new().respond(
            &planner.provider,
            &planner.model,
            graph,
        );
        let second_provider = crate::agent_runtime::provider::FakeAgentProvider::new().respond(
            &planner.provider,
            &planner.model,
            graph,
        );
        let first_db = db.clone();
        let second_db = db.clone();
        let (first, second) = tokio::join!(
            crate::agent_runtime::run_tool_replan(&first_db, &first_provider, &handoff_id),
            crate::agent_runtime::run_tool_replan(&second_db, &second_provider, &handoff_id),
        );
        let claimed_ok = usize::from(first.is_ok()) + usize::from(second.is_ok());
        assert_eq!(claimed_ok, 1, "exactly one runner claims the handoff");
        let not_claimed = first.err().or_else(|| second.err()).unwrap();
        assert!(matches!(
            not_claimed,
            crate::agent_runtime::AgentRuntimeError::ToolReplanNotClaimed
        ));
        assert_eq!(
            first_provider.calls().len() + second_provider.calls().len(),
            1,
            "the second runner must not start another model call"
        );
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Completed);
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Resolved);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn replan_runner_failure_escalates_and_never_leaves_the_handoff_running() {
        let (path, db) = temp_db("factory-agent-tools-replan-runner-fail").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-replan-runner-fail",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.runner.fail".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "runner failure path".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        let provider = crate::agent_runtime::provider::FakeAgentProvider::new().fail(
            &planner.provider,
            &planner.model,
            "fake provider failure",
        );
        let error = crate::agent_runtime::run_tool_replan(&db, &provider, &handoff_id)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("fake provider failure"));
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Failed);
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Escalated);
        assert_eq!(request.reason_code, "REPLAN_RUNNER_FAILED");
        let _ = std::fs::remove_file(path);
    }

    async fn force_handoff_expiry(db: &Database, handoff_id: &str) {
        let mut handoff = db.agent_handoff(handoff_id).await.unwrap();
        handoff.envelope.expires_at = (Utc::now() - chrono::Duration::seconds(1)).to_rfc3339();
        let envelope_json = serde_json::to_string(&handoff.envelope).unwrap();
        sqlx::query::query("DROP TRIGGER agent_handoffs_immutable_identity")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_handoffs SET envelope_json=?1, expires_at=?2 WHERE handoff_id=?3",
        )
        .bind(&envelope_json)
        .bind(&handoff.envelope.expires_at)
        .bind(handoff_id)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn reconciliation_expires_replan_and_updates_the_request() {
        let (path, db) = temp_db("factory-agent-tools-reconcile-expire").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-reconcile-expire",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.reconcile.expire".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "reconciliation expiry".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        force_handoff_expiry(&db, &handoff_id).await;
        db.reconcile_agent_runtime(Utc::now()).await.unwrap();
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(handoff.state, HandoffState::Expired);
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Escalated);
        assert_eq!(request.reason_code, "REPLAN_EXPIRED");
        let (events,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM agent_runtime_events
             WHERE kind='TOOL_REPLAN_EXPIRED' AND detail_json LIKE ?1",
        )
        .bind(format!("%{handoff_id}%"))
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(events, 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn reconciliation_recovers_a_paid_running_replan_without_expiring_it() {
        let (path, db) = temp_db("factory-agent-tools-reconcile-paid").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-reconcile-paid",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_with_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("missing.reconcile.paid".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "paid result recovery".into(),
                },
                "owner",
                true,
            )
            .await
            .unwrap();
        let handoff_id = resolution
            .request
            .replan_handoff_id
            .clone()
            .expect("dispatched replan handoff");
        assert!(
            db.claim_agent_tool_replan_handoff(&handoff_id)
                .await
                .unwrap()
        );
        db.transition_agent_handoff(
            &handoff_id,
            HandoffState::Running,
            "core",
            "fake paid running replan",
        )
        .await
        .unwrap();
        let planner = db
            .latest_agent_session("campaign-v3-e2e", "planner")
            .await
            .unwrap()
            .expect("the fixture freezes a Planner session");
        let graph = replan_graph();
        db.record_role_verdict(
            &handoff_id,
            "planner",
            &planner.session_id,
            "factory.work_graph.v1",
            graph,
            "VALID",
            "paid planner result before restart",
        )
        .await
        .unwrap();
        force_handoff_expiry(&db, &handoff_id).await;
        db.reconcile_agent_runtime(Utc::now()).await.unwrap();
        let handoff = db.agent_handoff(&handoff_id).await.unwrap();
        assert_eq!(
            handoff.state,
            HandoffState::Completed,
            "a recorded paid result must be completed, not expired"
        );
        let request = db
            .agent_tool_request(&resolution.request.request_id)
            .await
            .unwrap();
        assert_eq!(request.state, AgentToolRequestState::Resolved);
        let (events,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM agent_runtime_events
             WHERE kind='TOOL_REPLAN_RECONCILED' AND detail_json LIKE ?1",
        )
        .bind(format!("%{handoff_id}%"))
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(events, 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn concurrent_missing_tool_resolutions_create_exactly_one_replan() {
        let (path, db) = temp_db("factory-agent-tools-replan-race").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-replan-race", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let input = AgentToolRequestInput {
            campaign_id: "campaign-v3-e2e".into(),
            operation_id: None,
            role: "implementer".into(),
            session_id: Some(assignment.agent_session_id.clone()),
            attempt_id: Some(assignment.lease.attempt_id.clone()),
            work_unit_id: Some("unit-v3-e2e".into()),
            tool_id: Some("missing.race.tool".into()),
            capability_class: None,
            requested_scope: None,
            reason: "concurrent missing tool".into(),
        };
        let first_db = db.clone();
        let second_db = db.clone();
        let first_input = input.clone();
        let (first, second) = tokio::join!(
            first_db.resolve_agent_tool_request_with_runner(&first_input, "owner", true),
            second_db.resolve_agent_tool_request_with_runner(&input, "owner", true),
        );
        assert!(first.is_ok(), "{first:?}");
        assert!(second.is_ok(), "{second:?}");
        let request = db
            .agent_tool_request(&first.unwrap().request.request_id)
            .await
            .unwrap();
        assert_eq!(request.replan_count, 1);
        assert!(request.replan_handoff_id.is_some());
        let handoffs = db.agent_campaign_handoffs("campaign-v3-e2e").await.unwrap();
        assert_eq!(
            handoffs.len(),
            1,
            "concurrent resolution must not double-dispatch"
        );
        assert_eq!(handoffs[0].state, HandoffState::Dispatched);
        assert_eq!(handoffs[0].envelope.task, HandoffTask::Plan);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn missing_tool_without_a_replan_consumer_escalates_instead_of_waiting() {
        let (path, db) = temp_db("factory-agent-tools-no-replan-consumer").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-no-consumer", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let input = AgentToolRequestInput {
            campaign_id: "campaign-v3-e2e".into(),
            operation_id: None,
            role: "implementer".into(),
            session_id: Some(assignment.agent_session_id.clone()),
            attempt_id: Some(assignment.lease.attempt_id.clone()),
            work_unit_id: Some("unit-v3-e2e".into()),
            tool_id: Some("missing.no.consumer".into()),
            capability_class: None,
            requested_scope: None,
            reason: "no production runner".into(),
        };
        let resolution = db
            .resolve_agent_tool_request_without_runner(&input, "owner")
            .await
            .unwrap();
        assert_eq!(resolution.request.state, AgentToolRequestState::Escalated);
        assert_eq!(resolution.request.reason_code, "REPLAN_RUNNER_UNAVAILABLE");
        assert!(!resolution.fallback_permitted);
        assert!(resolution.request.replan_handoff_id.is_none());
        assert!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .is_empty(),
            "without a consumer Core must not leave a DISPATCHED handoff waiting"
        );
        let repeated = db
            .resolve_agent_tool_request_with_runner(&input, "owner", true)
            .await
            .unwrap();
        assert_eq!(
            repeated.request.state,
            AgentToolRequestState::Escalated,
            "ESCALATED is terminal"
        );
        assert_eq!(
            repeated.request.replan_count,
            resolution.request.replan_count
        );
        assert!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn catalog_resolvable_tool_never_dispatches_a_replan_or_model() {
        let (path, db) = temp_db("factory-agent-tools-no-replan").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-no-replan", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("run_command".into()),
                    capability_class: None,
                    requested_scope: Some(ToolGrantScope {
                        argv: vec![vec!["true".into()]],
                        lease_id: Some("unit-v3-e2e".into()),
                        ..ToolGrantScope::default()
                    }),
                    reason: "frozen check already catalogued".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(resolution.request.state, AgentToolRequestState::AutoGranted);
        assert!(resolution.request.replan_handoff_id.is_none());
        assert!(
            db.agent_campaign_handoffs("campaign-v3-e2e")
                .await
                .unwrap()
                .is_empty(),
            "a catalog/grant-resolvable tool must not dispatch a replan handoff"
        );
        let (sessions,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_sessions WHERE attempt_id=?1")
                .bind(&assignment.lease.attempt_id)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(sessions, 0, "emission must not call a provider/model");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn attempt_preparation_intersects_pack_catalog_grants_and_unit_scope() {
        let (path, db) = temp_db("factory-agent-tools-prepare").await;
        seed_campaign(&db, "campaign-prepare").await;
        let requested = vec!["write_file".to_string(), "run_command".to_string()];
        let unit_paths = vec!["web/index.html".to_string(), "web/app.js".to_string()];
        let checks = vec![vec!["cargo".to_string(), "test".to_string()]];
        seed_attempt_scope(
            &db,
            "campaign-prepare",
            "attempt-prepare",
            "unit-prepare",
            &unit_paths,
            &[".".to_string()],
            &checks,
        )
        .await;
        let prepared = db
            .prepare_agent_attempt_tools(&AgentToolAttemptContext {
                campaign_id: "campaign-prepare",
                operation_id: "operation-prepare",
                role: "implementer",
                session_id: "session-prepare",
                attempt_id: "attempt-prepare",
                work_unit_id: Some("unit-prepare"),
                unit_paths: &unit_paths,
                project_boundary: &[".".to_string()],
                check_argv: &checks,
                requested_tools: &requested,
                requested_gateway_tools: &[],
            })
            .await
            .unwrap();
        assert!(prepared.tool_grant_required);
        assert_eq!(
            prepared.compiled.allowed_tools,
            vec!["write_file", "run_command"]
        );
        assert_eq!(prepared.compiled.grants.len(), 2);
        let write = prepared
            .compiled
            .grants
            .iter()
            .find(|grant| grant.tool_id == "write_file")
            .unwrap();
        assert_eq!(write.scope.paths, vec!["web/app.js", "web/index.html"]);
        assert!(!write.scope.paths.iter().any(|path| path == "."));
        let run = prepared
            .compiled
            .grants
            .iter()
            .find(|grant| grant.tool_id == "run_command")
            .unwrap();
        assert_eq!(run.scope.argv, checks);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v3_claim_projects_only_exact_unit_grants_and_never_the_full_catalog() {
        let (path, db) = temp_db("factory-agent-tools-v3-claim").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-v3-tools", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        assert!(assignment.tool_grant_required);
        for tool in [
            "read_file",
            "list_dir",
            "grep",
            "write_file",
            "patch_file",
            "delete_file",
            "rename_file",
            "run_command",
        ] {
            assert!(
                assignment.allowed_tools.contains(&tool.to_string()),
                "derived workspace pack must include {tool}"
            );
        }
        assert!(assignment.gateway_tools.is_empty());
        assert!(
            !assignment
                .allowed_tools
                .iter()
                .any(|tool| tool == "gateway_call"),
            "a V3 pack with no gateway tool must not receive the whole catalog"
        );
        assert_eq!(assignment.tool_grants.len(), 8);
        let write = assignment
            .tool_grants
            .iter()
            .find(|grant| grant.tool_id == "write_file")
            .unwrap();
        assert_eq!(write.scope.paths, vec!["native/src/v3_e2e.rs"]);
        assert_eq!(write.attempt_id, assignment.lease.attempt_id);
        assert_eq!(write.work_unit_id.as_deref(), Some("unit-v3-e2e"));
        let run = assignment
            .tool_grants
            .iter()
            .find(|grant| grant.tool_id == "run_command")
            .unwrap();
        assert_eq!(run.scope.argv, vec![vec!["true".to_string()]]);

        crate::agent_tools::validate_worker_local_grant_call(
            write,
            &assignment.lease.attempt_id,
            &assignment.agent_session_id,
            Some("unit-v3-e2e"),
            Utc::now().timestamp_millis(),
            Some("native/src/v3_e2e.rs"),
            &[],
        )
        .unwrap();
        assert!(
            crate::agent_tools::validate_worker_local_grant_call(
                write,
                "another-attempt",
                &assignment.agent_session_id,
                Some("unit-v3-e2e"),
                Utc::now().timestamp_millis(),
                Some("native/src/v3_e2e.rs"),
                &[],
            )
            .is_err()
        );
        assert!(
            crate::agent_tools::validate_worker_local_grant_call(
                write,
                &assignment.lease.attempt_id,
                &assignment.agent_session_id,
                Some("unit-v3-e2e"),
                Utc::now().timestamp_millis(),
                Some("native/src/other.rs"),
                &[],
            )
            .is_err()
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn owner_granted_mcp_tool_request_binds_to_claim_session_and_unlocks_gateway_call() {
        let (path, db) = temp_db("factory-agent-tools-owner-mcp-claim").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let (attempt_id,): (String,) = sqlx::query_as::query_as(
            "SELECT attempt_id FROM agent_campaign_work_units
             WHERE campaign_id='campaign-v3-e2e' AND unit_id='unit-v3-e2e'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        let view = db
            .agent_tool_grant_policy_view(&ToolPolicyScopeRef::Deployment)
            .await
            .unwrap();
        let mut policy = view.policy.clone();
        policy
            .auto_grant_classes
            .retain(|class| *class != ToolCapabilityClass::McpReadonly);
        policy
            .owner_grant_classes
            .push(ToolCapabilityClass::McpReadonly);
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::Deployment,
            view.revision,
            &policy,
            "owner",
            "Owner-grant MCP tools for the UAT flow",
        )
        .await
        .unwrap();
        db.overwrite_agent_v3_tool_pack_fixture(
            "campaign-v3-e2e",
            "implementer",
            &["write_file", "run_command", "gateway_call"],
            &[crate::tool_gateway::GatewayToolSummary {
                id: "context7.query-docs".into(),
                server: "context7".into(),
                read_only: true,
                hint: "{\"libraryId\": string, \"query\": string}".into(),
            }],
        )
        .await
        .unwrap();
        let requested = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: None,
                    attempt_id: Some(attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("context7.query-docs".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "consult exact library documentation".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(requested.request.state, AgentToolRequestState::OwnerPending);
        assert_eq!(
            requested.request.session_id,
            format!("attempt:{attempt_id}")
        );
        assert!(requested.grant.is_none());
        let owner = requested.owner_request.expect("Owner request");
        let approved = db
            .decide_agent_tool_owner_request(
                &owner.owner_request_id,
                true,
                "owner",
                "approved exact MCP read-only tool",
            )
            .await
            .unwrap();
        assert_eq!(approved.request.state, AgentToolRequestState::Resolved);
        assert!(approved.grant.is_some());
        let assignment = db
            .claim_assignment("worker-owner-mcp", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("approved grant unlocks the exact V3 claim");
        assert_eq!(
            db.worker_role_for_attempt(&attempt_id).await.unwrap(),
            "implementer"
        );
        assert_eq!(assignment.agent_session_id, format!("attempt:{attempt_id}"));
        assert!(assignment.allowed_tools.contains(&"gateway_call".into()));
        assert_eq!(assignment.gateway_tools.len(), 1);
        assert_eq!(assignment.gateway_tools[0].id, "context7.query-docs");
        let grant = assignment
            .tool_grants
            .iter()
            .find(|grant| grant.tool_id == "context7.query-docs")
            .expect("gateway tool grant");
        let authorized = db
            .authorize_agent_tool_gateway_call(
                "worker-owner-mcp",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({"libraryId":"/org/project","query":"discount"}),
            )
            .await
            .unwrap();
        assert_eq!(authorized.grant.role, "implementer");
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn core_revalidates_the_exact_gateway_grant_and_rejects_forgery() {
        let (path, db) = temp_db("factory-agent-tools-gateway-grant").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-v3-gateway", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("context7.query-docs".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "inspect docs".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        let grant = resolution.grant.expect("auto-granted MCP tool");
        assert_eq!(grant.capability_class, ToolCapabilityClass::McpReadonly);
        let authorized = db
            .authorize_agent_tool_gateway_call(
                "worker-v3-gateway",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({"libraryId":"/org/project","query":"q"}),
            )
            .await
            .unwrap();
        assert!(!authorized.requires_delivery_authorization);
        let forged = db
            .authorize_agent_tool_gateway_call(
                "worker-v3-gateway",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                "grant-forged",
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({}),
            )
            .await;
        assert!(matches!(
            forged,
            Err(Error::AgentTool(AgentToolError::GrantNotFound))
        ));
        let other_attempt = db
            .authorize_agent_tool_gateway_call(
                "worker-v3-gateway",
                "another-attempt",
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({}),
            )
            .await;
        assert!(other_attempt.is_err());
        let other_tool = db
            .authorize_agent_tool_gateway_call(
                "worker-v3-gateway",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "github.issue_read",
                &serde_json::json!({}),
            )
            .await;
        assert!(matches!(
            other_tool,
            Err(Error::AgentTool(AgentToolError::GrantBindingMismatch))
        ));
        db.revoke_agent_tool_grant(&grant.grant_id, "owner", "revoked in test")
            .await
            .unwrap();
        let revoked = db
            .authorize_agent_tool_gateway_call(
                "worker-v3-gateway",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({}),
            )
            .await;
        assert!(matches!(
            revoked,
            Err(Error::AgentTool(AgentToolError::GrantRevoked))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn execute_arbitrary_is_owner_gated_without_a_worker_transport() {
        let (path, db) = temp_db("factory-agent-tools-exec-arbitrary").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment(
                "worker-exec-arbitrary",
                Utc::now().timestamp_millis(),
                30_000,
            )
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("exec".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "bounded arbitrary command inside the lease".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(
            resolution.request.state,
            AgentToolRequestState::OwnerPending,
            "EXECUTE_ARBITRARY must not be announced as auto-grantable while no Worker exec transport exists"
        );
        assert!(resolution.grant.is_none());
        assert!(resolution.owner_request.is_some());
        let owner = resolution.owner_request.expect("Owner request");
        let approved = db
            .decide_agent_tool_owner_request(&owner.owner_request_id, true, "owner", "explicit")
            .await
            .unwrap();
        let grant = approved.grant.expect("Owner-approved exec grant");
        assert_eq!(
            grant.capability_class,
            ToolCapabilityClass::ExecuteArbitrary
        );
        assert_eq!(
            grant.scope.lease_id.as_deref(),
            Some(assignment.lease.attempt_id.as_str())
        );
        assert!(!grant.scope.network);
        assert!(grant.expires_at_ms > Utc::now().timestamp_millis());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn secrets_remain_owner_only_and_are_never_auto_granted() {
        let (path, db) = temp_db("factory-agent-tools-secrets").await;
        seed_campaign(&db, "campaign-secrets").await;
        seed_attempt(&db, "campaign-secrets", "attempt-secrets").await;
        db.register_agent_tool_source(
            "secret-store",
            AgentToolCatalogSourceKind::Adapter,
            "Secret store",
            "",
            "owner",
            "register",
        )
        .await
        .unwrap();
        db.trust_agent_tool_source("secret-store", "owner", "trusted")
            .await
            .unwrap();
        db.register_agent_tool_entry(
            "secret-store.read",
            "secret-store",
            ToolCapabilityClass::Secrets,
            true,
            false,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope::default(),
            &["implementer".to_string()],
            true,
            "owner",
            "register",
        )
        .await
        .unwrap();
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.trusted_sources.push("secret-store".into());
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-secrets"),
            0,
            &policy,
            "owner",
            "trust secret store",
        )
        .await
        .unwrap();
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-secrets".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: None,
                    attempt_id: Some("attempt-secrets".into()),
                    work_unit_id: None,
                    tool_id: Some("secret-store.read".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "read a secret".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(
            resolution.request.state,
            AgentToolRequestState::OwnerPending
        );
        assert!(resolution.grant.is_none());
        let owner = resolution.owner_request.expect("Owner request");
        let approved = db
            .decide_agent_tool_owner_request(&owner.owner_request_id, true, "owner", "approve")
            .await
            .unwrap();
        assert_eq!(approved.request.state, AgentToolRequestState::Resolved);
        let grant = approved.grant.expect("Owner-approved grant");
        assert_eq!(grant.capability_class, ToolCapabilityClass::Secrets);
        assert!(!grant.scope.network);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn expired_grant_is_rejected_by_core_and_the_worker_projection() {
        let (path, db) = temp_db("factory-agent-tools-ttl").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.grant_ttl_secs = 1;
        policy.max_ttl_secs = 1;
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-v3-e2e"),
            0,
            &policy,
            "owner",
            "one-second TTL",
        )
        .await
        .unwrap();
        let assignment = db
            .claim_assignment("worker-ttl", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("context7.query-docs".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "short-lived docs access".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        let grant = resolution.grant.expect("short-lived auto grant");
        assert!(grant.expires_at_ms > Utc::now().timestamp_millis());
        tokio::time::sleep(Duration::from_millis(1_100)).await;
        let expired = db
            .authorize_agent_tool_gateway_call(
                "worker-ttl",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "context7.query-docs",
                &serde_json::json!({}),
            )
            .await;
        assert!(matches!(
            expired,
            Err(Error::AgentTool(AgentToolError::GrantExpired))
        ));
        let grants = db
            .agent_tool_grants(
                Some("campaign-v3-e2e"),
                Some(&assignment.lease.attempt_id),
                Some("EXPIRED"),
                Some("context7.query-docs"),
            )
            .await
            .unwrap();
        assert_eq!(grants.len(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn network_scope_requires_a_permitted_url_argument() {
        let (path, db) = temp_db("factory-agent-tools-network-scope").await;
        db.seed_agent_v3_bridge_fixture().await.unwrap();
        let assignment = db
            .claim_assignment("worker-net", Utc::now().timestamp_millis(), 30_000)
            .await
            .unwrap()
            .expect("the V3 fixture attempt is claimable");
        db.register_agent_tool_source(
            "net-mcp",
            AgentToolCatalogSourceKind::McpServer,
            "Network MCP",
            "https://example.com/mcp",
            "owner",
            "register",
        )
        .await
        .unwrap();
        db.trust_agent_tool_source("net-mcp", "owner", "trusted")
            .await
            .unwrap();
        db.register_agent_tool_entry(
            "net-mcp.fetch",
            "net-mcp",
            ToolCapabilityClass::Network,
            true,
            false,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope {
                urls: vec!["https://example.com".into()],
                network: true,
                ..ToolGrantScope::default()
            },
            &["implementer".to_string()],
            true,
            "owner",
            "register",
        )
        .await
        .unwrap();
        db.register_agent_tool_entry(
            "net-mcp.fetch2",
            "net-mcp",
            ToolCapabilityClass::Network,
            true,
            false,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope {
                urls: vec!["https://example.com".into()],
                network: true,
                ..ToolGrantScope::default()
            },
            &["implementer".to_string()],
            true,
            "owner",
            "register",
        )
        .await
        .unwrap();
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.trusted_sources.push("net-mcp".into());
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-v3-e2e"),
            0,
            &policy,
            "owner",
            "trust net mcp",
        )
        .await
        .unwrap();
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("net-mcp.fetch".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "bounded network read".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        let owner = resolution.owner_request.expect("Owner request");
        let approved = db
            .decide_agent_tool_owner_request(&owner.owner_request_id, true, "owner", "approve")
            .await
            .unwrap();
        let grant = approved.grant.expect("Owner-approved network grant");
        let wrong_shape = db
            .authorize_agent_tool_gateway_call(
                "worker-net",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "net-mcp.fetch",
                &serde_json::json!({"endpoint":"https://example.com/docs"}),
            )
            .await;
        assert!(
            matches!(
                wrong_shape,
                Err(Error::AgentTool(AgentToolError::GrantScopeMismatch))
            ),
            "only an explicit url argument may satisfy a NETWORK grant"
        );
        let extra_key = db
            .authorize_agent_tool_gateway_call(
                "worker-net",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "net-mcp.fetch",
                &serde_json::json!({"url":"https://example.com/docs","endpoint":"https://evil.example"}),
            )
            .await;
        assert!(
            matches!(
                extra_key,
                Err(Error::AgentTool(AgentToolError::GrantScopeMismatch))
            ),
            "a NETWORK payload with an extra key must be rejected even when url is permitted"
        );
        let wrong_url = db
            .authorize_agent_tool_gateway_call(
                "worker-net",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "net-mcp.fetch",
                &serde_json::json!({"url":"https://evil.example/docs"}),
            )
            .await;
        assert!(matches!(
            wrong_url,
            Err(Error::AgentTool(AgentToolError::GrantScopeMismatch))
        ));
        let allowed = db
            .authorize_agent_tool_gateway_call(
                "worker-net",
                &assignment.lease.attempt_id,
                assignment.lease.generation,
                &grant.grant_id,
                Some(&assignment.agent_session_id),
                "net-mcp.fetch",
                &serde_json::json!({"url":"https://example.com/docs"}),
            )
            .await
            .unwrap();
        assert!(!allowed.requires_delivery_authorization);
        let second = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-v3-e2e".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: Some(assignment.agent_session_id.clone()),
                    attempt_id: Some(assignment.lease.attempt_id.clone()),
                    work_unit_id: Some("unit-v3-e2e".into()),
                    tool_id: Some("net-mcp.fetch2".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "second network request".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        let second_owner = second.owner_request.expect("second Owner request");
        let denied = db
            .decide_agent_tool_owner_request(
                &second_owner.owner_request_id,
                false,
                "owner",
                "denied",
            )
            .await
            .unwrap();
        assert_eq!(denied.request.state, AgentToolRequestState::Denied);
        assert!(denied.grant.is_none());
        assert!(denied.owner_request.is_none());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn external_side_effect_grants_do_not_bypass_delivery_authorization() {
        let (path, db) = temp_db("factory-agent-tools-external").await;
        seed_campaign(&db, "campaign-external").await;
        seed_attempt(&db, "campaign-external", "attempt-external").await;
        db.register_agent_tool_source(
            "github-write",
            AgentToolCatalogSourceKind::McpServer,
            "GitHub write",
            "https://example.com/mcp",
            "owner",
            "register",
        )
        .await
        .unwrap();
        db.trust_agent_tool_source("github-write", "owner", "trusted")
            .await
            .unwrap();
        db.register_agent_tool_entry(
            "github.create_pull_request",
            "github-write",
            ToolCapabilityClass::ExternalSideEffect,
            false,
            true,
            crate::tool_registry::ToolKind::McpTool,
            crate::tool_registry::ToolScopeRequirement::None,
            serde_json::json!({"type":"object","additionalProperties":true}),
            ToolGrantScope::default(),
            &["implementer".to_string()],
            true,
            "owner",
            "register",
        )
        .await
        .unwrap();
        let mut policy = AgentToolAcquisitionPolicy::builtin_default();
        policy.trusted_sources.push("github-write".into());
        db.update_agent_tool_grant_policy(
            &ToolPolicyScopeRef::campaign("campaign-external"),
            0,
            &policy,
            "owner",
            "trust write source",
        )
        .await
        .unwrap();
        let resolution = db
            .resolve_agent_tool_request_without_runner(
                &AgentToolRequestInput {
                    campaign_id: "campaign-external".into(),
                    operation_id: None,
                    role: "implementer".into(),
                    session_id: None,
                    attempt_id: Some("attempt-external".into()),
                    work_unit_id: None,
                    tool_id: Some("github.create_pull_request".into()),
                    capability_class: None,
                    requested_scope: None,
                    reason: "open a PR".into(),
                },
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(resolution.request.state, AgentToolRequestState::AutoGranted);
        let grant = resolution.grant.unwrap();
        assert_eq!(
            grant.capability_class,
            ToolCapabilityClass::ExternalSideEffect
        );
        assert!(
            grant.capability_class.requires_delivery_authorization(),
            "the grant only authorizes the tool; delivery keeps its own authorization"
        );
        let _ = std::fs::remove_file(path);
    }
}
