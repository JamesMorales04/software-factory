//! Durable S2 agent-runtime records: role principals, sessions, write leases,
//! the `factory.handoff.v1` ledger, typed verdicts, supervision findings and
//! per-role usage.
//!
//! Core owns every transition. A role agent only returns a typed output; the
//! caller must record a verdict and a Core transition. Idempotency is checked
//! before expiry, lease and campaign-state validation, exactly as the contract
//! requires.

use chrono::Utc;
use sqlx::row::Row;
use sqlx_sqlite::SqliteRow;
use uuid::Uuid;

use super::{Database, Error};
use crate::agent_handoff::{
    HandoffAdmission, HandoffEnvelope, HandoffError, HandoffFacts, HandoffReceipt, HandoffState,
    HandoffTask, LeaseBinding, SessionBinding, admit_handoff, transition_receipt,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPrincipal {
    pub identity_id: String,
    pub role: String,
    pub principal_id: String,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgentSession<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub role: &'a str,
    pub identity_id: &'a str,
    pub principal_id: &'a str,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub tool_pack: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub state: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSession {
    pub session_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub role: String,
    pub identity_id: String,
    pub principal_id: String,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub tool_pack: String,
    pub state: String,
    pub provider: String,
    pub model: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgentLease<'a> {
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub work_unit_id: &'a str,
    pub role: &'a str,
    pub session_id: &'a str,
    pub principal_id: &'a str,
    pub paths: &'a [String],
    pub ttl_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLease {
    pub lease_id: String,
    pub campaign_id: String,
    pub operation_id: String,
    pub work_unit_id: String,
    pub role: String,
    pub session_id: String,
    pub principal_id: String,
    pub paths: Vec<String>,
    pub generation: u64,
    pub state: String,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AgentLease {
    pub fn binding(&self) -> LeaseBinding {
        LeaseBinding {
            lease_id: self.lease_id.clone(),
            role: self.role.clone(),
            principal_id: self.principal_id.clone(),
            session_id: self.session_id.clone(),
            generation: self.generation,
            state: self.state.clone(),
            paths: self.paths.clone(),
        }
    }
}

impl AgentSession {
    pub fn binding(&self) -> SessionBinding {
        SessionBinding {
            session_id: self.session_id.clone(),
            role: self.role.clone(),
            principal_id: self.principal_id.clone(),
            active: self.state == "ACTIVE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentHandoffRecord {
    pub envelope: HandoffEnvelope,
    pub state: HandoffState,
    pub core_actor: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleVerdict {
    pub verdict_id: String,
    pub handoff_id: String,
    pub role: String,
    pub session_id: String,
    pub schema: String,
    pub output_sha256: String,
    pub validation: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSupervisionFinding<'a> {
    pub finding_id: &'a str,
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub supervisor_session_id: &'a str,
    pub trigger: &'a str,
    pub category: &'a str,
    pub severity: &'a str,
    pub summary: &'a str,
    pub evidence_refs: &'a [String],
    pub observed_metrics: &'a serde_json::Value,
    pub hypothesis: &'a str,
    pub confidence: u32,
    pub finding_json: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInterventionProposal<'a> {
    pub proposal_id: &'a str,
    pub finding_id: &'a str,
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub decision: &'a str,
    pub target_role: &'a str,
    pub reason: &'a str,
    pub expected_effect: &'a str,
    pub risk: &'a str,
    pub requires_owner: bool,
    pub evidence_refs: &'a [String],
    pub proposal_json: &'a str,
    pub idempotency_key: &'a str,
    pub expires_at: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSupervisionDecision<'a> {
    pub decision_id: &'a str,
    pub proposal_id: &'a str,
    pub disposition: &'a str,
    pub applied_transition: &'a str,
    pub actor: &'a str,
    pub reason: &'a str,
    pub policy_revision: u32,
    pub decision_json: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRoleUsage<'a> {
    pub role: &'a str,
    pub session_id: Option<&'a str>,
    pub handoff_id: Option<&'a str>,
    pub campaign_id: &'a str,
    pub operation_id: &'a str,
    pub route_revision: u32,
    pub provider: &'a str,
    pub model: &'a str,
    pub purpose: &'a str,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub outcome: &'a str,
}

impl Database {
    pub async fn provision_agent_principal(
        &self,
        role: &str,
        identity_id: &str,
        principal_id: &str,
        actor: &str,
    ) -> Result<AgentPrincipal, Error> {
        if identity_id.trim().is_empty() || principal_id.trim().is_empty() {
            return Err(Error::Invalid("agent principal identity"));
        }
        let _write = self.write_lock.lock().await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(role,identity_id) DO UPDATE SET principal_id=excluded.principal_id",
        )
        .bind(identity_id)
        .bind(role)
        .bind(principal_id)
        .bind(actor)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_principal(role, identity_id).await
    }

    pub async fn agent_principal(
        &self,
        role: &str,
        identity_id: &str,
    ) -> Result<AgentPrincipal, Error> {
        let row = sqlx::query::query(
            "SELECT identity_id,role,principal_id,created_by,created_at
             FROM agent_principals WHERE role=?1 AND identity_id=?2",
        )
        .bind(role)
        .bind(identity_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(AgentPrincipal {
            identity_id: row.try_get("identity_id")?,
            role: row.try_get("role")?,
            principal_id: row.try_get("principal_id")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
        })
    }

    pub async fn open_agent_session(
        &self,
        input: NewAgentSession<'_>,
    ) -> Result<AgentSession, Error> {
        if !matches!(
            input.state,
            "PENDING"
                | "STARTING"
                | "ACTIVE"
                | "IDLE"
                | "COMPLETED"
                | "FAILED"
                | "CANCELLED"
                | "EXPIRED"
        ) {
            return Err(Error::Invalid("agent session state"));
        }
        let session_id = format!("session-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_sessions
             (session_id,campaign_id,operation_id,role,identity_id,principal_id,
              role_definition_revision,route_revision,tool_pack,state,provider,model,
              created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?13)",
        )
        .bind(&session_id)
        .bind(input.campaign_id)
        .bind(input.operation_id)
        .bind(input.role)
        .bind(input.identity_id)
        .bind(input.principal_id)
        .bind(i64::from(input.role_definition_revision))
        .bind(i64::from(input.route_revision))
        .bind(input.tool_pack)
        .bind(input.state)
        .bind(input.provider)
        .bind(input.model)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_session(&session_id).await
    }

    pub async fn agent_session(&self, session_id: &str) -> Result<AgentSession, Error> {
        let row = sqlx::query::query(
            "SELECT session_id,campaign_id,operation_id,role,identity_id,principal_id,
                    role_definition_revision,route_revision,tool_pack,state,provider,model,
                    created_at,updated_at
             FROM agent_sessions WHERE session_id=?1",
        )
        .bind(session_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        session_from_row(&row)
    }

    pub async fn transition_agent_session(
        &self,
        session_id: &str,
        next: &str,
    ) -> Result<AgentSession, Error> {
        let _write = self.write_lock.lock().await;
        let current: (String,) =
            sqlx::query_as::query_as("SELECT state FROM agent_sessions WHERE session_id=?1")
                .bind(session_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or(Error::NotFound)?;
        if !session_transition_allowed(&current.0, next) {
            return Err(Error::Conflict("agent session transition is not allowed"));
        }
        let now = Utc::now().to_rfc3339();
        sqlx::query::query("UPDATE agent_sessions SET state=?1,updated_at=?2 WHERE session_id=?3")
            .bind(next)
            .bind(&now)
            .bind(session_id)
            .execute(&self.pool)
            .await?;
        self.agent_session(session_id).await
    }

    pub async fn create_agent_lease(&self, input: NewAgentLease<'_>) -> Result<AgentLease, Error> {
        let lease_id = format!("lease-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let expires_at = (Utc::now() + chrono::Duration::seconds(input.ttl_secs)).to_rfc3339();
        let paths_json =
            serde_json::to_string(input.paths).map_err(|_| Error::Invalid("agent lease paths"))?;
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO agent_leases
             (lease_id,campaign_id,operation_id,work_unit_id,role,session_id,principal_id,
              paths_json,generation,state,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,1,'ACTIVE',?9,?10,?10)",
        )
        .bind(&lease_id)
        .bind(input.campaign_id)
        .bind(input.operation_id)
        .bind(input.work_unit_id)
        .bind(input.role)
        .bind(input.session_id)
        .bind(input.principal_id)
        .bind(&paths_json)
        .bind(&expires_at)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        self.agent_lease(&lease_id).await
    }

    pub async fn agent_lease(&self, lease_id: &str) -> Result<AgentLease, Error> {
        let row = sqlx::query::query(
            "SELECT lease_id,campaign_id,operation_id,work_unit_id,role,session_id,principal_id,
                    paths_json,generation,state,expires_at,created_at,updated_at
             FROM agent_leases WHERE lease_id=?1",
        )
        .bind(lease_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        lease_from_row(&row)
    }

    pub async fn renew_agent_lease(
        &self,
        lease_id: &str,
        generation: u64,
        ttl_secs: i64,
    ) -> Result<AgentLease, Error> {
        let now = Utc::now().to_rfc3339();
        let expires_at = (Utc::now() + chrono::Duration::seconds(ttl_secs)).to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_leases SET expires_at=?1,updated_at=?2
             WHERE lease_id=?3 AND generation=?4 AND state='ACTIVE'",
        )
        .bind(&expires_at)
        .bind(&now)
        .bind(lease_id)
        .bind(i64::try_from(generation).map_err(|_| Error::Invalid("agent lease generation"))?)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent lease is not renewable"));
        }
        self.agent_lease(lease_id).await
    }

    pub async fn release_agent_lease(&self, lease_id: &str) -> Result<AgentLease, Error> {
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let changed = sqlx::query::query(
            "UPDATE agent_leases SET state='RELEASED',updated_at=?1
             WHERE lease_id=?2 AND state='ACTIVE'",
        )
        .bind(&now)
        .bind(lease_id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Conflict("agent lease is not active"));
        }
        self.agent_lease(lease_id).await
    }

    pub async fn agent_handoff_lookup(
        &self,
        campaign_id: &str,
        from_role: &str,
        to_role: &str,
        task: HandoffTask,
        idempotency_key: &str,
    ) -> Result<Option<HandoffReceipt>, Error> {
        let row = sqlx::query::query(
            "SELECT h.handoff_id,h.campaign_id,h.operation_id,h.from_role,h.to_role,h.task,
                    h.idempotency_key,h.request_digest,h.state,h.created_at
             FROM agent_handoffs h
             WHERE h.campaign_id=?1 AND h.from_role=?2 AND h.to_role=?3 AND h.task=?4
               AND h.idempotency_key=?5",
        )
        .bind(campaign_id)
        .bind(from_role)
        .bind(to_role)
        .bind(task.as_str())
        .bind(idempotency_key)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| receipt_from_row(&row)).transpose()
    }

    /// Admit one handoff atomically. The five-field lookup and the insert share
    /// the writer lock, so two concurrent requests cannot both create a key.
    /// A replay returns the prior receipt and performs no state change.
    pub async fn admit_agent_handoff(
        &self,
        envelope: &HandoffEnvelope,
        facts: &HandoffFacts,
        now: chrono::DateTime<Utc>,
        core_actor: &str,
    ) -> Result<HandoffAdmission, Error> {
        let _write = self.write_lock.lock().await;
        let existing = self
            .agent_handoff_lookup(
                &envelope.campaign_id,
                &envelope.from_role,
                &envelope.to_role,
                envelope.task,
                &envelope.idempotency_key,
            )
            .await?;
        let admission =
            admit_handoff(envelope, existing.as_ref(), facts, now).map_err(map_handoff)?;
        if admission.replayed {
            return Ok(admission);
        }
        let envelope_json = serde_json::to_string(envelope)
            .map_err(|_| Error::Invalid("handoff envelope encoding"))?;
        let timestamp = now.to_rfc3339();
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO agent_handoffs
             (handoff_id,schema,campaign_id,operation_id,parent_handoff_id,correlation_id,
              idempotency_key,request_digest,from_role,from_session_id,from_principal_id,
              to_role,to_session_id,task,expected_schema,risk,assurance,lease_id,state,
              envelope_json,revision,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,
                     'VALIDATED',?19,?20,?21,?22,?22)",
        )
        .bind(&envelope.handoff_id)
        .bind(&envelope.schema)
        .bind(&envelope.campaign_id)
        .bind(&envelope.operation_id)
        .bind(&envelope.parent_handoff_id)
        .bind(&envelope.correlation_id)
        .bind(&envelope.idempotency_key)
        .bind(&admission.receipt.request_digest)
        .bind(&envelope.from_role)
        .bind(&envelope.from_session_id)
        .bind(&envelope.from_principal_id)
        .bind(&envelope.to_role)
        .bind(&envelope.to_session_id)
        .bind(envelope.task.as_str())
        .bind(&envelope.expected_schema)
        .bind(format!("{:?}", envelope.constraints.risk))
        .bind(
            serde_json::to_value(envelope.constraints.assurance)
                .ok()
                .and_then(|value| value.as_str().map(str::to_owned))
                .unwrap_or_default(),
        )
        .bind(&envelope.lease_id)
        .bind(&envelope_json)
        .bind(i64::from(envelope.revision))
        .bind(&envelope.expires_at)
        .bind(&timestamp)
        .execute(&mut *tx)
        .await
        .map_err(map_sql)?;
        insert_receipt_tx(&mut tx, &admission.receipt, 1, core_actor).await?;
        tx.commit().await?;
        Ok(admission)
    }

    pub async fn agent_handoff(&self, handoff_id: &str) -> Result<AgentHandoffRecord, Error> {
        let row = sqlx::query::query(
            "SELECT envelope_json,state,created_at,updated_at FROM agent_handoffs
             WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        let envelope_json: String = row.try_get("envelope_json")?;
        let envelope = serde_json::from_str(&envelope_json)
            .map_err(|_| Error::Invalid("stored handoff envelope encoding"))?;
        let state: String = row.try_get("state")?;
        Ok(AgentHandoffRecord {
            envelope,
            state: HandoffState::parse(&state).ok_or(Error::Invalid("stored handoff state"))?,
            core_actor: "core".into(),
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        })
    }

    pub async fn transition_agent_handoff(
        &self,
        handoff_id: &str,
        next: HandoffState,
        actor: &str,
        detail: &str,
    ) -> Result<HandoffReceipt, Error> {
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query::query(
            "SELECT handoff_id,campaign_id,operation_id,from_role,to_role,task,idempotency_key,
                    request_digest,state,created_at
             FROM agent_handoffs WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound)?;
        let current = receipt_from_row(&row)?;
        let now = Utc::now();
        let receipt =
            transition_receipt(&current, next, actor, detail, now).map_err(map_handoff)?;
        let now_text = now.to_rfc3339();
        sqlx::query::query("UPDATE agent_handoffs SET state=?1,updated_at=?2 WHERE handoff_id=?3")
            .bind(next.as_str())
            .bind(&now_text)
            .bind(handoff_id)
            .execute(&mut *tx)
            .await?;
        let sequence: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COALESCE(MAX(sequence),0)+1 FROM handoff_receipts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_one(&mut *tx)
        .await?;
        insert_receipt_tx(&mut tx, &receipt, sequence, actor).await?;
        tx.commit().await?;
        Ok(receipt)
    }

    /// Record a decoded/domain-validated role output. A handoff has at most one
    /// verdict; the unique index makes a duplicate a conflict, never a rewrite.
    // Each argument is one bound identity of the verdict; a struct would only
    // move the same required fields one call away.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_role_verdict(
        &self,
        handoff_id: &str,
        role: &str,
        session_id: &str,
        schema: &str,
        output_json: &str,
        validation: &str,
        detail: &str,
    ) -> Result<RoleVerdict, Error> {
        if !matches!(validation, "VALID" | "REJECTED") {
            return Err(Error::Invalid("role verdict validation"));
        }
        let verdict_id = format!("verdict-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let output_sha256 = super::sha256_hex(output_json.as_bytes());
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO role_verdicts
             (verdict_id,handoff_id,role,session_id,schema,output_json,output_sha256,
              validation,detail,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        )
        .bind(&verdict_id)
        .bind(handoff_id)
        .bind(role)
        .bind(session_id)
        .bind(schema)
        .bind(output_json)
        .bind(&output_sha256)
        .bind(validation)
        .bind(detail.chars().take(1_024).collect::<String>())
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(RoleVerdict {
            verdict_id,
            handoff_id: handoff_id.into(),
            role: role.into(),
            session_id: session_id.into(),
            schema: schema.into(),
            output_sha256,
            validation: validation.into(),
            detail: detail.chars().take(1_024).collect(),
            created_at: now,
        })
    }

    pub async fn role_verdict(&self, handoff_id: &str) -> Result<RoleVerdict, Error> {
        let row = sqlx::query::query(
            "SELECT verdict_id,handoff_id,role,session_id,schema,output_sha256,validation,
                    detail,created_at FROM role_verdicts WHERE handoff_id=?1",
        )
        .bind(handoff_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(Error::NotFound)?;
        Ok(RoleVerdict {
            verdict_id: row.try_get("verdict_id")?,
            handoff_id: row.try_get("handoff_id")?,
            role: row.try_get("role")?,
            session_id: row.try_get("session_id")?,
            schema: row.try_get("schema")?,
            output_sha256: row.try_get("output_sha256")?,
            validation: row.try_get("validation")?,
            detail: row.try_get("detail")?,
            created_at: row.try_get("created_at")?,
        })
    }

    pub async fn record_supervision_finding(
        &self,
        finding: NewSupervisionFinding<'_>,
    ) -> Result<(), Error> {
        let evidence_refs_json = serde_json::to_string(finding.evidence_refs)
            .map_err(|_| Error::Invalid("supervision evidence"))?;
        let observed_metrics_json = serde_json::to_string(finding.observed_metrics)
            .map_err(|_| Error::Invalid("supervision metrics"))?;
        let finding_sha256 = super::sha256_hex(finding.finding_json.as_bytes());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO supervision_findings
             (finding_id,campaign_id,operation_id,supervisor_session_id,trigger,category,
              severity,summary,evidence_refs_json,observed_metrics_json,hypothesis,confidence,
              proposed_intervention_id,finding_json,finding_sha256,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,NULL,?13,?14,?15)",
        )
        .bind(finding.finding_id)
        .bind(finding.campaign_id)
        .bind(finding.operation_id)
        .bind(finding.supervisor_session_id)
        .bind(finding.trigger)
        .bind(finding.category)
        .bind(finding.severity)
        .bind(finding.summary)
        .bind(&evidence_refs_json)
        .bind(&observed_metrics_json)
        .bind(finding.hypothesis)
        .bind(i64::from(finding.confidence))
        .bind(finding.finding_json)
        .bind(&finding_sha256)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn record_intervention_proposal(
        &self,
        proposal: NewInterventionProposal<'_>,
    ) -> Result<(), Error> {
        let evidence_refs_json = serde_json::to_string(proposal.evidence_refs)
            .map_err(|_| Error::Invalid("intervention evidence"))?;
        let proposal_sha256 = super::sha256_hex(proposal.proposal_json.as_bytes());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO intervention_proposals
             (proposal_id,finding_id,campaign_id,operation_id,decision,target_role,reason,
              expected_effect,risk,requires_owner,evidence_refs_json,proposal_json,
              proposal_sha256,state,idempotency_key,expires_at,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,'PENDING',?14,?15,?16,?16)",
        )
        .bind(proposal.proposal_id)
        .bind(proposal.finding_id)
        .bind(proposal.campaign_id)
        .bind(proposal.operation_id)
        .bind(proposal.decision)
        .bind(proposal.target_role)
        .bind(proposal.reason)
        .bind(proposal.expected_effect)
        .bind(proposal.risk)
        .bind(i64::from(proposal.requires_owner))
        .bind(&evidence_refs_json)
        .bind(proposal.proposal_json)
        .bind(&proposal_sha256)
        .bind(proposal.idempotency_key)
        .bind(proposal.expires_at)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn record_supervision_decision(
        &self,
        decision: NewSupervisionDecision<'_>,
    ) -> Result<(), Error> {
        if !matches!(
            decision.disposition,
            "APPLIED" | "REJECTED" | "DEFERRED" | "OWNER_REQUIRED" | "EXPIRED"
        ) {
            return Err(Error::Invalid("supervision disposition"));
        }
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query::query(
            "INSERT INTO supervision_decisions
             (decision_id,proposal_id,disposition,applied_transition,actor,reason,
              policy_revision,decision_json,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )
        .bind(decision.decision_id)
        .bind(decision.proposal_id)
        .bind(decision.disposition)
        .bind(decision.applied_transition)
        .bind(decision.actor)
        .bind(decision.reason)
        .bind(i64::from(decision.policy_revision))
        .bind(decision.decision_json)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(map_sql)?;
        let state = match decision.disposition {
            "APPLIED" => "APPLIED",
            "EXPIRED" => "EXPIRED",
            "REJECTED" => "REJECTED",
            "DEFERRED" | "OWNER_REQUIRED" => "PENDING",
            _ => "PENDING",
        };
        sqlx::query::query(
            "UPDATE intervention_proposals SET state=?1,updated_at=?2 WHERE proposal_id=?3",
        )
        .bind(state)
        .bind(&now)
        .bind(decision.proposal_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn record_role_usage(&self, usage: NewRoleUsage<'_>) -> Result<(), Error> {
        let usage_id = format!("usage-{}", Uuid::new_v4());
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        sqlx::query::query(
            "INSERT INTO role_usage
             (usage_id,role,session_id,handoff_id,campaign_id,operation_id,route_revision,
              provider,model,purpose,input_tokens,output_tokens,cost_micros,latency_ms,
              outcome,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        )
        .bind(&usage_id)
        .bind(usage.role)
        .bind(usage.session_id)
        .bind(usage.handoff_id)
        .bind(usage.campaign_id)
        .bind(usage.operation_id)
        .bind(i64::from(usage.route_revision))
        .bind(usage.provider)
        .bind(usage.model)
        .bind(usage.purpose)
        .bind(i64::try_from(usage.input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.cost_micros).unwrap_or(i64::MAX))
        .bind(i64::try_from(usage.latency_ms).unwrap_or(i64::MAX))
        .bind(usage.outcome)
        .bind(&now)
        .execute(&self.pool)
        .await
        .map_err(map_sql)?;
        Ok(())
    }

    pub async fn role_usage(&self, campaign_id: &str) -> Result<Vec<NewRoleUsageOwned>, Error> {
        let rows = sqlx::query::query(
            "SELECT role,session_id,handoff_id,campaign_id,operation_id,route_revision,
                    provider,model,purpose,input_tokens,output_tokens,cost_micros,latency_ms,
                    outcome,created_at
             FROM role_usage WHERE campaign_id=?1 ORDER BY created_at,usage_id",
        )
        .bind(campaign_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(role_usage_from_row).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRoleUsageOwned {
    pub role: String,
    pub session_id: Option<String>,
    pub handoff_id: Option<String>,
    pub campaign_id: String,
    pub operation_id: String,
    pub route_revision: u32,
    pub provider: String,
    pub model: String,
    pub purpose: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub outcome: String,
    pub created_at: String,
}

fn role_usage_from_row(row: &SqliteRow) -> Result<NewRoleUsageOwned, Error> {
    Ok(NewRoleUsageOwned {
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        handoff_id: row.try_get("handoff_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("role usage revision"))?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        purpose: row.try_get("purpose")?,
        input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?).unwrap_or(0),
        output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?).unwrap_or(0),
        cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?).unwrap_or(0),
        latency_ms: u64::try_from(row.try_get::<i64, _>("latency_ms")?).unwrap_or(0),
        outcome: row.try_get("outcome")?,
        created_at: row.try_get("created_at")?,
    })
}

fn session_from_row(row: &SqliteRow) -> Result<AgentSession, Error> {
    Ok(AgentSession {
        session_id: row.try_get("session_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        role: row.try_get("role")?,
        identity_id: row.try_get("identity_id")?,
        principal_id: row.try_get("principal_id")?,
        role_definition_revision: u32::try_from(row.try_get::<i64, _>("role_definition_revision")?)
            .map_err(|_| Error::Invalid("agent session definition revision"))?,
        route_revision: u32::try_from(row.try_get::<i64, _>("route_revision")?)
            .map_err(|_| Error::Invalid("agent session route revision"))?,
        tool_pack: row.try_get("tool_pack")?,
        state: row.try_get("state")?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn lease_from_row(row: &SqliteRow) -> Result<AgentLease, Error> {
    let paths_json: String = row.try_get("paths_json")?;
    let paths =
        serde_json::from_str(&paths_json).map_err(|_| Error::Invalid("agent lease paths"))?;
    Ok(AgentLease {
        lease_id: row.try_get("lease_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        work_unit_id: row.try_get("work_unit_id")?,
        role: row.try_get("role")?,
        session_id: row.try_get("session_id")?,
        principal_id: row.try_get("principal_id")?,
        paths,
        generation: u64::try_from(row.try_get::<i64, _>("generation")?)
            .map_err(|_| Error::Invalid("agent lease generation"))?,
        state: row.try_get("state")?,
        expires_at: row.try_get("expires_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn receipt_from_row(row: &SqliteRow) -> Result<HandoffReceipt, Error> {
    let task: String = row.try_get("task")?;
    let state: String = row.try_get("state")?;
    Ok(HandoffReceipt {
        handoff_id: row.try_get("handoff_id")?,
        campaign_id: row.try_get("campaign_id")?,
        operation_id: row.try_get("operation_id")?,
        from_role: row.try_get("from_role")?,
        to_role: row.try_get("to_role")?,
        task: HandoffTask::parse(&task).ok_or(Error::Invalid("stored handoff task"))?,
        idempotency_key: row.try_get("idempotency_key")?,
        request_digest: row.try_get("request_digest")?,
        state: HandoffState::parse(&state).ok_or(Error::Invalid("stored handoff state"))?,
        replayed: false,
        core_actor: "core".into(),
        detail: String::new(),
        created_at: row.try_get("created_at")?,
    })
}

async fn insert_receipt_tx(
    tx: &mut sqlx_sqlite::SqliteConnection,
    receipt: &HandoffReceipt,
    sequence: i64,
    actor: &str,
) -> Result<(), Error> {
    let receipt_id = format!("receipt-{}", Uuid::new_v4());
    sqlx::query::query(
        "INSERT INTO handoff_receipts
         (receipt_id,handoff_id,sequence,state,replayed,core_actor,detail,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(&receipt_id)
    .bind(&receipt.handoff_id)
    .bind(sequence)
    .bind(receipt.state.as_str())
    .bind(i64::from(receipt.replayed))
    .bind(actor)
    .bind(receipt.detail.chars().take(1_024).collect::<String>())
    .bind(&receipt.created_at)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

fn session_transition_allowed(current: &str, next: &str) -> bool {
    match current {
        "PENDING" => matches!(next, "STARTING" | "FAILED" | "CANCELLED" | "EXPIRED"),
        "STARTING" => matches!(next, "ACTIVE" | "FAILED" | "CANCELLED" | "EXPIRED"),
        "ACTIVE" => matches!(
            next,
            "IDLE" | "COMPLETED" | "FAILED" | "CANCELLED" | "EXPIRED"
        ),
        "IDLE" => matches!(
            next,
            "ACTIVE" | "COMPLETED" | "FAILED" | "CANCELLED" | "EXPIRED"
        ),
        _ => false,
    }
}

fn map_sql(error: sqlx::Error) -> Error {
    match &error {
        sqlx::Error::Database(database) if database.is_unique_violation() => {
            Error::Conflict("agent runtime record already exists")
        }
        sqlx::Error::Database(database) if database.is_foreign_key_violation() => {
            Error::Forbidden("agent runtime record references an unknown identity".into())
        }
        _ => Error::Sqlx(error),
    }
}

fn map_handoff(error: HandoffError) -> Error {
    Error::Forbidden(format!("{}: {error}", error.code()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_handoff::{
        ContextManifest, EvidenceRef, HandoffBudget, HandoffConstraints, HandoffTask,
    };
    use crate::agentic::Assurance;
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

    async fn lead_session(db: &Database) -> AgentSession {
        db.provision_agent_principal("lead", "identity-lead", "principal-lead", "owner")
            .await
            .unwrap();
        db.open_agent_session(NewAgentSession {
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            role: "lead",
            identity_id: "identity-lead",
            principal_id: "principal-lead",
            role_definition_revision: 1,
            route_revision: 1,
            tool_pack: "NONE",
            provider: "fake-lead",
            model: "lead-model",
            state: "ACTIVE",
        })
        .await
        .unwrap()
    }

    fn envelope(
        session: &AgentSession,
        key: &str,
        task: HandoffTask,
        to_role: &str,
    ) -> HandoffEnvelope {
        HandoffEnvelope {
            schema: crate::agent_handoff::HANDOFF_SCHEMA.into(),
            handoff_id: format!("handoff-{key}"),
            campaign_id: session.campaign_id.clone(),
            operation_id: session.operation_id.clone(),
            parent_handoff_id: None,
            correlation_id: format!("correlation-{key}"),
            idempotency_key: key.into(),
            from_role: "lead".into(),
            from_session_id: session.session_id.clone(),
            from_principal_id: session.principal_id.clone(),
            to_role: to_role.into(),
            to_session_id: None,
            task,
            expected_schema: task.expected_schema(to_role).unwrap().into(),
            inputs: serde_json::json!({"objective": "bounded change"}),
            constraints: HandoffConstraints {
                allowed_paths: vec!["native/src".into()],
                forbidden_paths: Vec::new(),
                risk: RiskClass::R1,
                assurance: Assurance::Standard,
                tool_pack_revision: "planner-2026-11-25.1".into(),
                read_only: true,
                work_unit_id: None,
                candidate_sha: None,
                repair_packet_id: None,
                spec_revision: Some(1),
                work_graph_revision: None,
                reviewer_role: None,
                acceptance_criteria: Vec::new(),
                max_output_bytes: 65_536,
            },
            evidence_refs: vec![EvidenceRef {
                r#ref: "evidence-1".into(),
                sha256: "a".repeat(64),
            }],
            lease_id: None,
            budget: HandoffBudget::default(),
            context_manifest: ContextManifest {
                artifact_refs: vec!["spec-1".into()],
                compaction_count: 0,
                summary_sha256: None,
            },
            created_at: Utc::now().to_rfc3339(),
            expires_at: (Utc::now() + chrono::Duration::minutes(15)).to_rfc3339(),
            revision: 1,
        }
    }

    fn facts(session: &AgentSession) -> HandoffFacts {
        let mut facts = HandoffFacts::unconstrained(RiskClass::R1, Assurance::Standard);
        facts.from_session = Some(session.binding());
        facts.allowed_paths = vec!["native/src".into()];
        facts
    }

    #[tokio::test]
    async fn replay_is_returned_before_expiry_and_terminal_state_and_no_row_is_duplicated() {
        let (path, db) = temp_db("factory-agent-runtime-replay").await;
        let session = lead_session(&db).await;
        let roster = facts(&session);
        let mut first = envelope(&session, "key-1", HandoffTask::Plan, "planner");
        let admission = db
            .admit_agent_handoff(&first, &roster, Utc::now(), "core")
            .await
            .unwrap();
        assert!(!admission.replayed);
        assert_eq!(admission.receipt.state, HandoffState::Validated);

        // A retry uses a new handoff id and timestamps but the same key and
        // digest. Facts are deliberately stale: the replay must win before
        // expiry, lease or campaign-state checks.
        first.handoff_id = "handoff-retry".into();
        first.created_at = (Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
        first.expires_at = (Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
        let mut terminal = HandoffFacts::unconstrained(RiskClass::R1, Assurance::Standard);
        terminal.campaign_terminal = true;
        let replay = db
            .admit_agent_handoff(&first, &terminal, Utc::now(), "core")
            .await
            .unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.receipt.state, HandoffState::Validated);
        let count: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM agent_handoffs WHERE campaign_id='campaign-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(count, 1);

        let mut changed = first.clone();
        changed.inputs = serde_json::json!({"objective": "different"});
        let conflict = db
            .admit_agent_handoff(&changed, &roster, Utc::now(), "core")
            .await;
        assert!(
            matches!(conflict, Err(Error::Forbidden(ref detail)) if detail.contains("HANDOFF_DUPLICATE"))
        );

        // The unique key is the five-field contract key, not campaign+key.
        let mut route = envelope(&session, "key-1", HandoffTask::Route, "planner");
        route.handoff_id = "handoff-route".into();
        route.correlation_id = "correlation-route".into();
        db.admit_agent_handoff(&route, &roster, Utc::now(), "core")
            .await
            .unwrap();

        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn transitions_are_forward_only_and_receipted() {
        let (path, db) = temp_db("factory-agent-runtime-transitions").await;
        let session = lead_session(&db).await;
        let roster = facts(&session);
        let handoff = envelope(&session, "key-2", HandoffTask::Plan, "planner");
        db.admit_agent_handoff(&handoff, &roster, Utc::now(), "core")
            .await
            .unwrap();
        let dispatched = db
            .transition_agent_handoff(
                &handoff.handoff_id,
                HandoffState::Dispatched,
                "core",
                "dispatched",
            )
            .await
            .unwrap();
        assert_eq!(dispatched.state, HandoffState::Dispatched);
        let invalid = db
            .transition_agent_handoff(
                &handoff.handoff_id,
                HandoffState::Validated,
                "core",
                "backwards",
            )
            .await;
        assert!(matches!(invalid, Err(Error::Forbidden(_))));
        let receipts: i64 = sqlx::query_scalar::query_scalar(
            "SELECT COUNT(*) FROM handoff_receipts WHERE handoff_id=?1",
        )
        .bind(&handoff.handoff_id)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(receipts, 2);

        let mut cancelled = envelope(&session, "key-cancel", HandoffTask::Plan, "planner");
        cancelled.handoff_id = "handoff-cancel".into();
        cancelled.correlation_id = "correlation-cancel".into();
        db.admit_agent_handoff(&cancelled, &roster, Utc::now(), "core")
            .await
            .unwrap();
        db.transition_agent_handoff(
            &cancelled.handoff_id,
            HandoffState::Dispatched,
            "core",
            "dispatched",
        )
        .await
        .unwrap();
        let cancelled = db
            .transition_agent_handoff(
                &cancelled.handoff_id,
                HandoffState::Cancelled,
                "core",
                "operator cancelled the campaign",
            )
            .await
            .unwrap();
        assert_eq!(cancelled.state, HandoffState::Cancelled);
        let after_cancel = db
            .transition_agent_handoff(
                &cancelled.handoff_id,
                HandoffState::Running,
                "core",
                "must not resume a cancelled handoff",
            )
            .await;
        assert!(matches!(after_cancel, Err(Error::Forbidden(_))));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn one_active_writer_per_work_unit_and_verdicts_require_a_session() {
        let (path, db) = temp_db("factory-agent-runtime-lease").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "implementer",
            "identity-implementer",
            "principal-implementer",
            "owner",
        )
        .await
        .unwrap();
        let implementer = db
            .open_agent_session(NewAgentSession {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                role: "implementer",
                identity_id: "identity-implementer",
                principal_id: "principal-implementer",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "IMPLEMENTATION",
                provider: "fake-implementer",
                model: "implementer-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let paths = vec!["native/src".to_string()];
        let lease = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
            })
            .await
            .unwrap();
        assert_eq!(lease.generation, 1);
        let duplicate = db
            .create_agent_lease(NewAgentLease {
                campaign_id: "campaign-1",
                operation_id: "operation-1",
                work_unit_id: "unit-1",
                role: "implementer",
                session_id: &implementer.session_id,
                principal_id: "principal-implementer",
                paths: &paths,
                ttl_secs: 300,
            })
            .await;
        assert!(duplicate.is_err());
        db.release_agent_lease(&lease.lease_id).await.unwrap();

        let verdict = db
            .record_role_verdict(
                "handoff-missing",
                "implementer",
                &implementer.session_id,
                "factory.change_set.v1",
                "{}",
                "VALID",
                "",
            )
            .await;
        assert!(verdict.is_err(), "a verdict requires a durable handoff");
        let _ = lead;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn supervision_records_and_role_usage_are_durable() {
        let (path, db) = temp_db("factory-agent-runtime-supervision").await;
        let lead = lead_session(&db).await;
        db.provision_agent_principal(
            "supervisor",
            "identity-supervisor",
            "principal-supervisor",
            "owner",
        )
        .await
        .unwrap();
        let supervisor = db
            .open_agent_session(NewAgentSession {
                campaign_id: &lead.campaign_id,
                operation_id: &lead.operation_id,
                role: "supervisor",
                identity_id: "identity-supervisor",
                principal_id: "principal-supervisor",
                role_definition_revision: 1,
                route_revision: 1,
                tool_pack: "SUPERVISION",
                provider: "fake-supervisor",
                model: "supervisor-model",
                state: "ACTIVE",
            })
            .await
            .unwrap();
        let evidence = vec!["handoff-1".to_string()];
        db.record_supervision_finding(NewSupervisionFinding {
            finding_id: "finding-1",
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            supervisor_session_id: &supervisor.session_id,
            trigger: "REPEATED_REPAIR",
            category: "LOOP",
            severity: "WARNING",
            summary: "same repair repeated",
            evidence_refs: &evidence,
            observed_metrics: &serde_json::json!({"repeatedRepairs": 2}),
            hypothesis: "wrong direction",
            confidence: 80,
            finding_json: "{}",
        })
        .await
        .unwrap();
        db.record_intervention_proposal(NewInterventionProposal {
            proposal_id: "proposal-1",
            finding_id: "finding-1",
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            decision: "REPLAN",
            target_role: "planner",
            reason: "replan",
            expected_effect: "new graph",
            risk: "R1",
            requires_owner: true,
            evidence_refs: &evidence,
            proposal_json: "{}",
            idempotency_key: "proposal-key-1",
            expires_at: &(Utc::now() + chrono::Duration::minutes(5)).to_rfc3339(),
        })
        .await
        .unwrap();
        db.record_supervision_decision(NewSupervisionDecision {
            decision_id: "decision-1",
            proposal_id: "proposal-1",
            disposition: "OWNER_REQUIRED",
            applied_transition: "NONE",
            actor: "core",
            reason: "owner must decide",
            policy_revision: 1,
            decision_json: "{}",
        })
        .await
        .unwrap();
        let state: String = sqlx::query_scalar::query_scalar(
            "SELECT state FROM intervention_proposals WHERE proposal_id='proposal-1'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state, "PENDING");

        db.record_role_usage(NewRoleUsage {
            role: "supervisor",
            session_id: Some(&supervisor.session_id),
            handoff_id: None,
            campaign_id: "campaign-1",
            operation_id: "operation-1",
            route_revision: 1,
            provider: "fake-supervisor",
            model: "supervisor-model",
            purpose: "supervise",
            input_tokens: 10,
            output_tokens: 5,
            cost_micros: 7,
            latency_ms: 12,
            outcome: "COMPLETED",
        })
        .await
        .unwrap();
        let usage = db.role_usage("campaign-1").await.unwrap();
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].model, "supervisor-model");
        let _ = std::fs::remove_file(path);
    }
}
