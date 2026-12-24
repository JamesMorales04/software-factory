//! Durable per-role agent topology: definitions, versioned routes, explicit
//! defaults, global runtime/supervisor policy and audit.
//!
//! Core owns every value here. A write validates the role definition, provider
//! availability, model capability and global fallback permission before it
//! persists an immutable revision; a read evaluates the stored route against
//! current provider facts and returns explicit blockers instead of substituting
//! another model. Credentials remain in the existing provider settings.

use std::collections::BTreeMap;

use chrono::Utc;
use sqlx::row::Row;
use sqlx_sqlite::{SqliteConnection, SqliteRow};
use uuid::Uuid;

use super::{Database, Error};
use crate::agent_capability_probe::CapabilityProbeOutcome;
use crate::agent_roles::{
    AgentCapabilityProbeStatus, AgentCapabilityProbeView, AgentCapabilityVerificationState,
    AgentConfigAuditEntry, AgentConfigSource, AgentFallbackMode, AgentFallbackPolicy,
    AgentFallbackRoute, AgentModelCapabilities, AgentProviderAvailability, AgentRoleConfigView,
    AgentRoleDefinition, AgentRoleError, AgentRoleRoute, AgentRoleRouteInput, AgentRuntimePolicy,
    AgentRuntimePolicyView, AgentSupervisorPolicy, AgentSupervisorPolicyView,
    AgentSupervisorTriggers, AgentThinking, ReviewerRouteOverride, ReviewerSpecialization,
    SupervisorInterventionMode, ToolPack, evaluate_role_route, resolve_effective_route,
    validate_canonical_roles, validate_role_route,
};

pub(super) struct RoleHead {
    pub(super) current_revision: u32,
    pub(super) default_revision: u32,
    pub(super) source: AgentConfigSource,
    pub(super) updated_at: String,
}

impl RoleHead {
    pub(super) fn next_revision(&self) -> Result<u32, Error> {
        self.current_revision
            .max(self.default_revision)
            .checked_add(1)
            .ok_or(Error::Conflict("agent role revision overflow"))
    }
}

pub(super) struct CurrentRoleRoute {
    pub(super) head: RoleHead,
    pub(super) route: AgentRoleRoute,
}

struct DefaultRoleRoute {
    revision: u32,
    created_at: String,
    route: AgentRoleRoute,
}

pub(super) struct PolicyHead {
    pub(super) current_revision: u32,
    pub(super) default_revision: u32,
    pub(super) source: AgentConfigSource,
    pub(super) updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProbeAuthorization {
    pub authorization_id: String,
    pub provider: String,
    pub model: String,
    pub max_calls: u32,
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_cost_micros: u64,
    pub issued_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewCapabilityProbeAuthorization<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub actor: &'a str,
    pub max_calls: u32,
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_cost_micros: u64,
    pub ttl_secs: i64,
}

impl PolicyHead {
    pub(super) fn next_revision(&self) -> Result<u32, Error> {
        self.current_revision
            .max(self.default_revision)
            .checked_add(1)
            .ok_or(Error::Conflict("agent policy revision overflow"))
    }
}

impl Database {
    pub async fn agent_role_views(&self) -> Result<Vec<AgentRoleConfigView>, Error> {
        let mut connection = self.pool.acquire().await?;
        let providers = load_agent_providers(&mut connection, &self.provider_model_cache()).await?;
        let capabilities = load_model_capabilities(&mut connection).await?;
        let runtime = load_runtime_policy(&mut connection).await?.0;
        let definitions = load_role_definitions(&mut connection).await?;
        validate_canonical_roles(&definitions)?;
        let current = load_current_role_routes(&mut connection).await?;
        let defaults = load_default_role_routes(&mut connection).await?;
        let reviewer_overrides = load_reviewer_route_overrides(&mut connection).await?;
        let reviewer_overrides: Vec<ReviewerRouteOverride> =
            reviewer_overrides.into_values().collect();
        let mut views = Vec::with_capacity(definitions.len());
        for definition in definitions {
            let role = definition.role.clone();
            let is_reviewer = definition.is_reviewer;
            let current = current
                .get(&role)
                .ok_or(Error::Conflict("agent role route head is missing"))?;
            let default = defaults
                .get(&role)
                .ok_or(Error::Conflict("agent role default route is missing"))?;
            if current.head.source.is_default()
                && current.head.current_revision != current.head.default_revision
            {
                return Err(Error::Conflict("agent role default head is inconsistent"));
            }
            let (executable, blockers) = evaluate_role_route(
                &definition,
                &current.route,
                &providers,
                &capabilities,
                runtime.fallback_mode,
            );
            let model = capabilities
                .iter()
                .find(|entry| {
                    entry.provider == current.route.provider && entry.model == current.route.model
                })
                .cloned();
            let (
                effective_route,
                field_sources,
                effective_max_concurrency,
                concurrency_limit_source,
            ) = resolve_effective_route(
                &definition,
                &current.route,
                current.head.source,
                model.as_ref(),
                &runtime,
            );
            let reviewer_specialization_overrides = if is_reviewer {
                reviewer_overrides.clone()
            } else {
                Vec::new()
            };
            views.push(AgentRoleConfigView {
                role,
                definition,
                configured_route: current.route.clone(),
                effective_route,
                default_route: default.route.clone(),
                source: current.head.source,
                is_default: current.head.source.is_default(),
                revision: current.head.current_revision,
                current_updated_at: current.head.updated_at.clone(),
                default_revision: default.revision,
                default_updated_at: default.created_at.clone(),
                capabilities: model,
                field_sources,
                executable,
                blockers,
                effective_max_concurrency,
                concurrency_limit_source,
                reviewer_specialization_overrides,
            });
        }
        Ok(views)
    }

    pub async fn agent_role_view(&self, role: &str) -> Result<AgentRoleConfigView, Error> {
        self.agent_role_views()
            .await?
            .into_iter()
            .find(|view| view.role == role)
            .ok_or_else(|| Error::AgentRole(AgentRoleError::UnknownRole(role.into())))
    }

    pub async fn agent_model_capabilities(&self) -> Result<Vec<AgentModelCapabilities>, Error> {
        let mut connection = self.pool.acquire().await?;
        load_model_capabilities(&mut connection).await
    }

    pub async fn agent_capability_probes(&self) -> Result<Vec<AgentCapabilityProbeView>, Error> {
        let rows = sqlx::query::query(
            "SELECT probe_id,provider,model,authorization_id,request_digest,status,
                    structured_output_passed,tool_calls_passed,calls,input_tokens,
                    output_tokens,cost_micros,usage_known,response_digest,detail,
                    actor,applied,started_at,completed_at
             FROM agent_capability_probes
             ORDER BY rowid DESC LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(probe_from_row).collect()
    }

    /// Issue one bounded diagnostic authorization. The probe is not a Campaign
    /// inference grant: it has two calls, explicit token/cost ceilings, an
    /// expiry and the authenticated actor, and its usage is persisted.
    pub async fn authorize_agent_capability_probe(
        &self,
        input: NewCapabilityProbeAuthorization<'_>,
    ) -> Result<CapabilityProbeAuthorization, Error> {
        validate_actor(input.actor)?;
        let provider = input.provider;
        let model = input.model;
        if provider.trim().is_empty() || model.trim().is_empty() {
            return Err(Error::Invalid("agent capability probe provider/model"));
        }
        if input.max_calls == 0
            || input.max_input_tokens == 0
            || input.max_output_tokens == 0
            || input.ttl_secs <= 0
        {
            return Err(Error::Invalid("agent capability probe authorization"));
        }
        let now = Utc::now();
        let issued_at = now.to_rfc3339();
        let expires_at = (now + chrono::Duration::seconds(input.ttl_secs)).to_rfc3339();
        let authorization_id = Uuid::new_v4().to_string();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        sqlx::query::query(
            "UPDATE agent_capability_probe_authorizations
             SET state='EXPIRED'
             WHERE provider=?1 AND model=?2 AND state='ISSUED' AND expires_at <= ?3",
        )
        .bind(provider)
        .bind(model)
        .bind(&issued_at)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_capability_probe_authorizations
             (authorization_id,provider,model,actor,max_calls,max_input_tokens,
              max_output_tokens,max_cost_micros,issued_at,expires_at,state)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'ISSUED')",
        )
        .bind(&authorization_id)
        .bind(provider)
        .bind(model)
        .bind(input.actor)
        .bind(i64::from(input.max_calls))
        .bind(i64::try_from(input.max_input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(input.max_output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(input.max_cost_micros).unwrap_or(i64::MAX))
        .bind(&issued_at)
        .bind(&expires_at)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(CapabilityProbeAuthorization {
            authorization_id,
            provider: provider.to_owned(),
            model: model.to_owned(),
            max_calls: input.max_calls,
            max_input_tokens: input.max_input_tokens,
            max_output_tokens: input.max_output_tokens,
            max_cost_micros: input.max_cost_micros,
            issued_at,
            expires_at,
        })
    }

    pub async fn acquire_agent_capability_probe_lease(
        &self,
        provider: &str,
        model: &str,
        actor: &str,
        ttl_secs: i64,
    ) -> Result<String, Error> {
        validate_actor(actor)?;
        if ttl_secs <= 0 {
            return Err(Error::Invalid("agent capability probe lease"));
        }
        let now = Utc::now();
        let started_at = now.to_rfc3339();
        let expires_at = (now + chrono::Duration::seconds(ttl_secs)).to_rfc3339();
        let lease_id = Uuid::new_v4().to_string();
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        sqlx::query::query(
            "DELETE FROM agent_capability_probe_leases
             WHERE provider=?1 AND model=?2 AND expires_at <= ?3",
        )
        .bind(provider)
        .bind(model)
        .bind(&started_at)
        .execute(&mut *transaction)
        .await?;
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT lease_id FROM agent_capability_probe_leases
             WHERE provider=?1 AND model=?2",
        )
        .bind(provider)
        .bind(model)
        .fetch_optional(&mut *transaction)
        .await?;
        if existing.is_some() {
            return Err(Error::AgentRole(AgentRoleError::CapabilityProbeInFlight));
        }
        sqlx::query::query(
            "INSERT INTO agent_capability_probe_leases
             (provider,model,lease_id,actor,started_at,expires_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
        )
        .bind(provider)
        .bind(model)
        .bind(&lease_id)
        .bind(actor)
        .bind(&started_at)
        .bind(&expires_at)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(lease_id)
    }

    pub async fn release_agent_capability_probe_lease(
        &self,
        provider: &str,
        model: &str,
        lease_id: &str,
        actor: &str,
    ) -> Result<bool, Error> {
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let result = sqlx::query::query(
            "DELETE FROM agent_capability_probe_leases
             WHERE provider=?1 AND model=?2 AND lease_id=?3 AND actor=?4",
        )
        .bind(provider)
        .bind(model)
        .bind(lease_id)
        .bind(actor)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn revoke_agent_capability_probe_authorization(
        &self,
        authorization_id: &str,
        actor: &str,
    ) -> Result<bool, Error> {
        validate_actor(actor)?;
        let now = Utc::now().to_rfc3339();
        let _write = self.write_lock.lock().await;
        let result = sqlx::query::query(
            "UPDATE agent_capability_probe_authorizations
             SET state='REVOKED', consumed_at=?1
             WHERE authorization_id=?2 AND state='ISSUED' AND actor=?3",
        )
        .bind(&now)
        .bind(authorization_id)
        .bind(actor)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Persist one bounded probe outcome. A PASSED/PARTIAL probe sets the
    /// verified flags and evidence identity that match its checks. A FAILED
    /// probe clears any previous verification so a regression cannot leave a
    /// stale verified route executable.
    pub async fn record_agent_capability_probe(
        &self,
        provider: &str,
        model: &str,
        authorization_id: &str,
        lease_id: &str,
        outcome: &CapabilityProbeOutcome,
        actor: &str,
    ) -> Result<AgentCapabilityProbeView, Error> {
        validate_actor(actor)?;
        if outcome.detail.len() > crate::agent_capability_probe::PROBE_MAX_DETAIL_CHARS {
            return Err(Error::Invalid("agent capability probe detail"));
        }
        let probe_id = Uuid::new_v4().to_string();
        let evidence_ref = format!("capability-probe:{probe_id}");
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let held: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT lease_id,actor FROM agent_capability_probe_leases
             WHERE provider=?1 AND model=?2",
        )
        .bind(provider)
        .bind(model)
        .fetch_optional(&mut *transaction)
        .await?;
        if held
            .as_ref()
            .map(|(held, actor)| (held.as_str(), actor.as_str()))
            != Some((lease_id, actor))
        {
            return Err(Error::AgentRole(
                AgentRoleError::CapabilityProbeUnavailable(
                    "probe lease is not held by this request".into(),
                ),
            ));
        }
        let authorization = sqlx::query::query(
            "SELECT provider,model,actor,max_calls,max_input_tokens,max_output_tokens,
                    max_cost_micros,expires_at,state
             FROM agent_capability_probe_authorizations
             WHERE authorization_id=?1",
        )
        .bind(authorization_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(|| {
            Error::AgentRole(AgentRoleError::CapabilityProbeUnavailable(
                "probe authorization is missing".into(),
            ))
        })?;
        let auth_provider: String = authorization.try_get("provider")?;
        let auth_model: String = authorization.try_get("model")?;
        let auth_actor: String = authorization.try_get("actor")?;
        let auth_state: String = authorization.try_get("state")?;
        if auth_provider != provider
            || auth_model != model
            || auth_actor != actor
            || auth_state != "ISSUED"
        {
            return Err(Error::AgentRole(
                AgentRoleError::CapabilityProbeUnavailable(
                    "probe authorization is not active for this provider/model/actor".into(),
                ),
            ));
        }
        let max_calls = u32::try_from(authorization.try_get::<i64, _>("max_calls")?)
            .map_err(|_| Error::Conflict("stored probe call bound is invalid"))?;
        let max_input_tokens = u64::try_from(authorization.try_get::<i64, _>("max_input_tokens")?)
            .map_err(|_| Error::Conflict("stored probe input bound is invalid"))?;
        let max_output_tokens =
            u64::try_from(authorization.try_get::<i64, _>("max_output_tokens")?)
                .map_err(|_| Error::Conflict("stored probe output bound is invalid"))?;
        let max_cost_micros = u64::try_from(authorization.try_get::<i64, _>("max_cost_micros")?)
            .map_err(|_| Error::Conflict("stored probe cost bound is invalid"))?;
        let expires_at: String = authorization.try_get("expires_at")?;
        let expired = outcome.completed_at.as_str() > expires_at.as_str();
        let within_limits = outcome.usage_known
            && outcome.calls <= max_calls
            && outcome.input_tokens <= max_input_tokens
            && outcome.output_tokens <= max_output_tokens
            && outcome.cost_micros <= max_cost_micros;
        let identity_provider: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT provider FROM agent_model_capabilities
             WHERE provider=?1 AND model=?2",
        )
        .bind(provider)
        .bind(model)
        .fetch_optional(&mut *transaction)
        .await?;
        if identity_provider.is_none() {
            // Configured provider/model facts declare the capability; a real
            // probe is still the only path that can set `verified_*`.
            let settings: Option<(i64, i64)> = sqlx::query_as::query_as(
                "SELECT max_input_tokens,max_output_tokens FROM provider_settings
                 WHERE provider=?1 AND length(trim(model)) > 0",
            )
            .bind(provider)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some((max_input, max_output)) = settings {
                let now = Utc::now().to_rfc3339();
                let declared_context = max_input.saturating_add(max_output).max(1);
                let declared_output = max_output.max(1);
                sqlx::query::query(
                    "INSERT OR IGNORE INTO agent_model_capabilities
                     (provider,model,declared_supports_structured_output,
                      declared_supports_tool_calls,declared_max_context_tokens,
                      declared_max_output_tokens,declaration_source,
                      verified_supports_structured_output,verified_supports_tool_calls,
                      verified_at,verification_source,evidence_ref,
                      verification_applied_at,updated_at)
                     VALUES (?1,?2,1,1,?3,?4,'PROVIDER_SETTINGS',0,0,'','','','',?5)",
                )
                .bind(provider)
                .bind(model)
                .bind(declared_context)
                .bind(declared_output)
                .bind(&now)
                .execute(&mut *transaction)
                .await?;
            }
        }
        let declared: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT provider FROM agent_model_capabilities
             WHERE provider=?1 AND model=?2",
        )
        .bind(provider)
        .bind(model)
        .fetch_optional(&mut *transaction)
        .await?;
        if declared.is_none() {
            return Err(Error::AgentRole(AgentRoleError::CapabilityUnknown(
                format!("model {provider}/{model} has no declared capability"),
            )));
        }
        let (last_applied,): (Option<String>,) = sqlx::query_as::query_as(
            "SELECT MAX(completed_at) FROM agent_capability_probes
             WHERE provider=?1 AND model=?2 AND applied=1",
        )
        .bind(provider)
        .bind(model)
        .fetch_one(&mut *transaction)
        .await?;
        let newer = last_applied
            .as_deref()
            .is_none_or(|last| outcome.completed_at.as_str() >= last);
        let applied = !expired && within_limits && newer;
        sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        )
        .bind(&probe_id)
        .bind(provider)
        .bind(model)
        .bind(authorization_id)
        .bind(&outcome.request_digest)
        .bind(outcome.status.as_str())
        .bind(i64::from(u8::from(outcome.structured_output_passed)))
        .bind(i64::from(u8::from(outcome.tool_calls_passed)))
        .bind(i64::from(outcome.calls))
        .bind(i64::try_from(outcome.input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(outcome.output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(outcome.cost_micros).unwrap_or(i64::MAX))
        .bind(i64::from(u8::from(outcome.usage_known)))
        .bind(&outcome.response_digest)
        .bind(&outcome.detail)
        .bind(actor)
        .bind(i64::from(u8::from(applied)))
        .bind(&outcome.started_at)
        .bind(&outcome.completed_at)
        .execute(&mut *transaction)
        .await?;
        if applied {
            if outcome.status == AgentCapabilityProbeStatus::Failed {
                sqlx::query::query(
                    "UPDATE agent_model_capabilities
                     SET verified_supports_structured_output=0,
                         verified_supports_tool_calls=0,
                         verified_at='', verification_source='', evidence_ref='',
                         verification_applied_at=?1, updated_at=?1
                     WHERE provider=?2 AND model=?3",
                )
                .bind(&outcome.completed_at)
                .bind(provider)
                .bind(model)
                .execute(&mut *transaction)
                .await?;
            } else {
                sqlx::query::query(
                    "UPDATE agent_model_capabilities
                     SET verified_supports_structured_output=?1,
                         verified_supports_tool_calls=?2,
                         verified_at=?3, verification_source='CORE_CAPABILITY_PROBE',
                         evidence_ref=?4, verification_applied_at=?3, updated_at=?3
                     WHERE provider=?5 AND model=?6",
                )
                .bind(i64::from(u8::from(outcome.structured_output_passed)))
                .bind(i64::from(u8::from(outcome.tool_calls_passed)))
                .bind(&outcome.completed_at)
                .bind(&evidence_ref)
                .bind(provider)
                .bind(model)
                .execute(&mut *transaction)
                .await?;
            }
        }
        sqlx::query::query(
            "UPDATE agent_capability_probe_authorizations
             SET state=?1, consumed_at=?2, calls=?3, input_tokens=?4,
                 output_tokens=?5, cost_micros=?6, usage_known=?7, evidence_ref=?8
             WHERE authorization_id=?9",
        )
        .bind(if expired { "EXPIRED" } else { "CONSUMED" })
        .bind(&outcome.completed_at)
        .bind(i64::from(outcome.calls))
        .bind(i64::try_from(outcome.input_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(outcome.output_tokens).unwrap_or(i64::MAX))
        .bind(i64::try_from(outcome.cost_micros).unwrap_or(i64::MAX))
        .bind(i64::from(u8::from(outcome.usage_known)))
        .bind(&evidence_ref)
        .bind(authorization_id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "DELETE FROM agent_capability_probe_leases
             WHERE provider=?1 AND model=?2 AND lease_id=?3",
        )
        .bind(provider)
        .bind(model)
        .bind(lease_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(AgentCapabilityProbeView {
            probe_id,
            provider: provider.to_owned(),
            model: model.to_owned(),
            authorization_id: authorization_id.to_owned(),
            request_digest: outcome.request_digest.clone(),
            status: outcome.status,
            structured_output_passed: outcome.structured_output_passed,
            tool_calls_passed: outcome.tool_calls_passed,
            calls: outcome.calls,
            input_tokens: outcome.input_tokens,
            output_tokens: outcome.output_tokens,
            cost_micros: outcome.cost_micros,
            usage_known: outcome.usage_known,
            response_digest: outcome.response_digest.clone(),
            detail: outcome.detail.clone(),
            actor: actor.to_owned(),
            applied,
            started_at: outcome.started_at.clone(),
            completed_at: outcome.completed_at.clone(),
        })
    }

    pub async fn update_agent_role_route(
        &self,
        role: &str,
        expected_revision: u32,
        input: &AgentRoleRouteInput,
        actor: &str,
    ) -> Result<AgentRoleConfigView, Error> {
        validate_actor(actor)?;
        if expected_revision == 0 {
            return Err(Error::Invalid("agent role expected revision"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let definition = load_role_definition(&mut transaction, role).await?;
        let route = input.clone().into_route(&definition);
        let head = load_role_head(&mut transaction, role).await?;
        if head.current_revision != expected_revision {
            return Err(Error::Conflict("agent role revision is stale"));
        }
        let providers =
            load_agent_providers(&mut transaction, &self.provider_model_cache()).await?;
        let capabilities = load_model_capabilities(&mut transaction).await?;
        let runtime = load_runtime_policy(&mut transaction).await?.0;
        validate_role_route(
            &definition,
            &route,
            &providers,
            &capabilities,
            runtime.fallback_mode,
        )?;
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_role_revision(
            &mut transaction,
            role,
            next,
            AgentConfigSource::Explicit,
            &route,
            actor,
            &now,
        )
        .await?;
        sqlx::query::query(
            "UPDATE agent_role_route_heads
             SET current_revision=?1, source='EXPLICIT', updated_at=?2
             WHERE role=?3",
        )
        .bind(i64::from(next))
        .bind(&now)
        .bind(role)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            Some(role),
            None,
            "role_route_updated",
            actor,
            &format!(
                "revision={next} source=EXPLICIT provider={}/{}",
                route.provider, route.model
            ),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_role_view(role).await
    }

    pub async fn update_agent_role_default(
        &self,
        role: &str,
        expected_default_revision: u32,
        input: &AgentRoleRouteInput,
        actor: &str,
    ) -> Result<AgentRoleConfigView, Error> {
        validate_actor(actor)?;
        if expected_default_revision == 0 {
            return Err(Error::Invalid("agent role expected default revision"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let definition = load_role_definition(&mut transaction, role).await?;
        let route = input.clone().into_route(&definition);
        let head = load_role_head(&mut transaction, role).await?;
        if head.default_revision != expected_default_revision {
            return Err(Error::Conflict("agent role default revision is stale"));
        }
        let providers =
            load_agent_providers(&mut transaction, &self.provider_model_cache()).await?;
        let capabilities = load_model_capabilities(&mut transaction).await?;
        let runtime = load_runtime_policy(&mut transaction).await?.0;
        validate_role_route(
            &definition,
            &route,
            &providers,
            &capabilities,
            runtime.fallback_mode,
        )?;
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_role_revision(
            &mut transaction,
            role,
            next,
            AgentConfigSource::Default,
            &route,
            actor,
            &now,
        )
        .await?;
        sqlx::query::query(
            "UPDATE agent_role_route_heads
             SET default_revision=?1,
                 current_revision=CASE WHEN source IN ('SEEDED_DEFAULT','DEFAULT')
                                       THEN ?1 ELSE current_revision END,
                 source=CASE WHEN source IN ('SEEDED_DEFAULT','DEFAULT')
                             THEN 'DEFAULT' ELSE source END,
                 updated_at=?2
             WHERE role=?3",
        )
        .bind(i64::from(next))
        .bind(&now)
        .bind(role)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            Some(role),
            None,
            "role_default_updated",
            actor,
            &format!(
                "revision={next} source=DEFAULT provider={}/{}",
                route.provider, route.model
            ),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_role_view(role).await
    }

    pub async fn reset_agent_role_route(
        &self,
        role: &str,
        actor: &str,
    ) -> Result<AgentRoleConfigView, Error> {
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_role_head(&mut transaction, role).await?;
        let (default_source,): (String,) = sqlx::query_as::query_as(
            "SELECT source FROM agent_role_route_revisions WHERE role=?1 AND revision=?2",
        )
        .bind(role)
        .bind(i64::from(head.default_revision))
        .fetch_one(&mut *transaction)
        .await?;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE agent_role_route_heads
             SET current_revision=default_revision, source=?1, updated_at=?2
             WHERE role=?3",
        )
        .bind(&default_source)
        .bind(&now)
        .bind(role)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            Some(role),
            None,
            "role_route_reset",
            actor,
            &format!("revision={} source={default_source}", head.default_revision),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_role_view(role).await
    }

    pub async fn agent_role_audit(&self, role: &str) -> Result<Vec<AgentConfigAuditEntry>, Error> {
        self.agent_role_view(role).await?;
        let rows = sqlx::query::query(
            "SELECT audit_id,subject,role,policy,action,actor,detail,created_at
             FROM agent_config_audit WHERE role=?1
             ORDER BY created_at DESC, audit_id DESC LIMIT 100",
        )
        .bind(role)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(audit_from_row).collect()
    }

    pub async fn agent_runtime_policy_view(&self) -> Result<AgentRuntimePolicyView, Error> {
        let mut connection = self.pool.acquire().await?;
        let (effective, head) = load_runtime_policy(&mut connection).await?;
        let (default, default_created_at) = load_runtime_policy_default(&mut connection).await?;
        Ok(AgentRuntimePolicyView {
            effective_policy: effective,
            default_policy: default,
            source: head.source,
            is_default: head.source.is_default(),
            revision: head.current_revision,
            current_updated_at: head.updated_at,
            default_revision: head.default_revision,
            default_updated_at: default_created_at,
        })
    }

    pub async fn update_agent_runtime_policy(
        &self,
        expected_revision: u32,
        policy: &AgentRuntimePolicy,
        actor: &str,
    ) -> Result<AgentRuntimePolicyView, Error> {
        validate_actor(actor)?;
        policy.validate()?;
        if expected_revision == 0 {
            return Err(Error::Invalid("agent runtime policy expected revision"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "runtime").await?;
        if head.current_revision != expected_revision {
            return Err(Error::Conflict("agent runtime policy revision is stale"));
        }
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_runtime_policy_revision(
            &mut transaction,
            next,
            AgentConfigSource::Explicit,
            policy,
            actor,
            &now,
        )
        .await?;
        update_policy_head(&mut transaction, "runtime", next, false, &now).await?;
        insert_audit(
            &mut transaction,
            None,
            Some("runtime"),
            "policy_updated",
            actor,
            &format!("revision={next} source=EXPLICIT"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_runtime_policy_view().await
    }

    pub async fn update_agent_runtime_policy_default(
        &self,
        expected_default_revision: u32,
        policy: &AgentRuntimePolicy,
        actor: &str,
    ) -> Result<AgentRuntimePolicyView, Error> {
        validate_actor(actor)?;
        policy.validate()?;
        if expected_default_revision == 0 {
            return Err(Error::Invalid(
                "agent runtime policy expected default revision",
            ));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "runtime").await?;
        if head.default_revision != expected_default_revision {
            return Err(Error::Conflict(
                "agent runtime policy default revision is stale",
            ));
        }
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_runtime_policy_revision(
            &mut transaction,
            next,
            AgentConfigSource::Default,
            policy,
            actor,
            &now,
        )
        .await?;
        update_policy_head(&mut transaction, "runtime", next, true, &now).await?;
        insert_audit(
            &mut transaction,
            None,
            Some("runtime"),
            "policy_default_updated",
            actor,
            &format!("revision={next} source=DEFAULT"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_runtime_policy_view().await
    }

    pub async fn reset_agent_runtime_policy(
        &self,
        actor: &str,
    ) -> Result<AgentRuntimePolicyView, Error> {
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "runtime").await?;
        let now = Utc::now().to_rfc3339();
        reset_policy_head(&mut transaction, "runtime", &now).await?;
        let (reset_source,): (String,) = sqlx::query_as::query_as(
            "SELECT source FROM agent_policy_heads WHERE policy='runtime'",
        )
        .fetch_one(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            None,
            Some("runtime"),
            "policy_reset",
            actor,
            &format!("revision={} source={reset_source}", head.default_revision),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_runtime_policy_view().await
    }

    pub async fn agent_runtime_policy_audit(&self) -> Result<Vec<AgentConfigAuditEntry>, Error> {
        self.policy_audit("runtime").await
    }

    pub async fn agent_supervisor_policy_view(&self) -> Result<AgentSupervisorPolicyView, Error> {
        let mut connection = self.pool.acquire().await?;
        let (effective, head) = load_supervisor_policy(&mut connection).await?;
        let (default, default_created_at) = load_supervisor_policy_default(&mut connection).await?;
        drop(connection);
        let route = self.agent_role_view("operation_manager").await?;
        Ok(AgentSupervisorPolicyView {
            effective_policy: effective,
            default_policy: default,
            source: head.source,
            is_default: head.source.is_default(),
            revision: head.current_revision,
            current_updated_at: head.updated_at,
            default_revision: head.default_revision,
            default_updated_at: default_created_at,
            route,
        })
    }

    /// Test-support only: substantiate one role route with a fake provider and
    /// a verified capability row so runtime tests exercise the real executable
    /// route path instead of bypassing it.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_role_route_fixture(
        &self,
        role: &str,
        provider: &str,
        model: &str,
    ) -> Result<(), Error> {
        let is_default = self
            .provider_settings(provider)
            .await
            .map(|settings| settings.is_default)
            .unwrap_or(false);
        self.save_provider_settings(
            &super::ProviderSettingsWrite {
                provider: provider.into(),
                kind: "openai-chat-completions".into(),
                model: model.into(),
                base_url: "https://provider.example/v1".into(),
                auth_mode: "api_key".into(),
                credential_secret: "ciphertext".into(),
                credential_fingerprint: "fingerprint".into(),
                enabled: true,
                is_default,
                max_turns: 4,
                max_input_tokens: 100_000,
                max_output_tokens: 32_768,
                max_cost_micros: 500_000,
                input_micros_per_million: 1_000,
                output_micros_per_million: 2_000,
            },
            "test-owner",
        )
        .await?;
        let now = Utc::now().to_rfc3339();
        let probe_id = format!("test-{}", Uuid::new_v4());
        let evidence_ref = format!("capability-probe:{probe_id}");
        sqlx::query::query(
            "INSERT OR REPLACE INTO agent_model_capabilities
             (provider,model,declared_supports_structured_output,declared_supports_tool_calls,
              declared_max_context_tokens,declared_max_output_tokens,declaration_source,
              verified_supports_structured_output,verified_supports_tool_calls,
              verified_at,verification_source,evidence_ref,verification_applied_at,updated_at)
             VALUES (?1,?2,1,1,128000,32768,'TESTED_ROUTE_REGISTRY',1,1,?3,
                     'CORE_CAPABILITY_PROBE',?4,?3,?3)",
        )
        .bind(provider)
        .bind(model)
        .bind(&now)
        .bind(&evidence_ref)
        .execute(&self.pool)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES (?1,?2,?3,'test-auth',?4,'PASSED',1,1,2,20,10,9,1,?4,
                     'structured=PASSED;tools=PASSED','test-owner',1,?5,?5)",
        )
        .bind(&probe_id)
        .bind(provider)
        .bind(model)
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let view = self.agent_role_view(role).await?;
        let input = AgentRoleRouteInput {
            enabled: true,
            provider: provider.into(),
            model: model.into(),
            base_url: String::new(),
            thinking: AgentThinking::Medium,
            max_input_tokens: 90_000,
            max_output_tokens: 16_384,
            timeout_seconds: 300,
            max_retries: 0,
            max_concurrency: 1,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        };
        self.update_agent_role_route(role, view.revision, &input, "test-owner")
            .await?;
        Ok(())
    }

    /// Test-support only: write a supervisor policy revision without requiring
    /// a live operation-manager route.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn seed_agent_supervisor_policy_fixture(
        &self,
        policy: &AgentSupervisorPolicy,
    ) -> Result<u32, Error> {
        validate_actor("test-owner")?;
        policy.validate()?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "supervisor").await?;
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_supervisor_policy_revision(
            &mut transaction,
            next,
            AgentConfigSource::Explicit,
            policy,
            "test-owner",
            &now,
        )
        .await?;
        update_policy_head(&mut transaction, "supervisor", next, false, &now).await?;
        transaction.commit().await?;
        Ok(next)
    }

    pub async fn update_agent_supervisor_policy(
        &self,
        expected_revision: u32,
        policy: &AgentSupervisorPolicy,
        actor: &str,
    ) -> Result<AgentSupervisorPolicyView, Error> {
        validate_actor(actor)?;
        policy.validate()?;
        if expected_revision == 0 {
            return Err(Error::Invalid("agent supervisor policy expected revision"));
        }
        let _write = self.write_lock.lock().await;
        ensure_supervisor_route(self.agent_role_view("operation_manager").await?)?;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "supervisor").await?;
        if head.current_revision != expected_revision {
            return Err(Error::Conflict("agent supervisor policy revision is stale"));
        }
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_supervisor_policy_revision(
            &mut transaction,
            next,
            AgentConfigSource::Explicit,
            policy,
            actor,
            &now,
        )
        .await?;
        update_policy_head(&mut transaction, "supervisor", next, false, &now).await?;
        insert_audit(
            &mut transaction,
            None,
            Some("supervisor"),
            "policy_updated",
            actor,
            &format!("revision={next} source=EXPLICIT"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_supervisor_policy_view().await
    }

    pub async fn update_agent_supervisor_policy_default(
        &self,
        expected_default_revision: u32,
        policy: &AgentSupervisorPolicy,
        actor: &str,
    ) -> Result<AgentSupervisorPolicyView, Error> {
        validate_actor(actor)?;
        policy.validate()?;
        if expected_default_revision == 0 {
            return Err(Error::Invalid(
                "agent supervisor policy expected default revision",
            ));
        }
        let _write = self.write_lock.lock().await;
        ensure_supervisor_route(self.agent_role_view("operation_manager").await?)?;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "supervisor").await?;
        if head.default_revision != expected_default_revision {
            return Err(Error::Conflict(
                "agent supervisor policy default revision is stale",
            ));
        }
        let next = head.next_revision()?;
        let now = Utc::now().to_rfc3339();
        insert_supervisor_policy_revision(
            &mut transaction,
            next,
            AgentConfigSource::Default,
            policy,
            actor,
            &now,
        )
        .await?;
        update_policy_head(&mut transaction, "supervisor", next, true, &now).await?;
        insert_audit(
            &mut transaction,
            None,
            Some("supervisor"),
            "policy_default_updated",
            actor,
            &format!("revision={next} source=DEFAULT"),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_supervisor_policy_view().await
    }

    pub async fn reset_agent_supervisor_policy(
        &self,
        actor: &str,
    ) -> Result<AgentSupervisorPolicyView, Error> {
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head = load_policy_head(&mut transaction, "supervisor").await?;
        let now = Utc::now().to_rfc3339();
        reset_policy_head(&mut transaction, "supervisor", &now).await?;
        let (reset_source,): (String,) = sqlx::query_as::query_as(
            "SELECT source FROM agent_policy_heads WHERE policy='supervisor'",
        )
        .fetch_one(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            None,
            Some("supervisor"),
            "policy_reset",
            actor,
            &format!("revision={} source={reset_source}", head.default_revision),
            &now,
        )
        .await?;
        transaction.commit().await?;
        self.agent_supervisor_policy_view().await
    }

    pub async fn agent_supervisor_policy_audit(&self) -> Result<Vec<AgentConfigAuditEntry>, Error> {
        self.policy_audit("supervisor").await
    }

    pub async fn agent_reviewer_route_overrides(
        &self,
    ) -> Result<BTreeMap<ReviewerSpecialization, ReviewerRouteOverride>, Error> {
        let mut connection = self.pool.acquire().await?;
        load_reviewer_route_overrides(&mut connection).await
    }

    /// Validate that a provider/model/thinking override for a reviewer
    /// specialization is configured, advertised and substantiated by the
    /// Core-owned capability registry. This reuses the exact role-route
    /// validation used for role writes; it never invents a model.
    pub async fn validate_agent_reviewer_route_override(
        &self,
        provider: &str,
        model: &str,
        thinking: AgentThinking,
    ) -> Result<(), Error> {
        let mut connection = self.pool.acquire().await?;
        validate_reviewer_route_override_in_tx(
            &mut connection,
            &self.provider_model_cache(),
            provider,
            model,
            thinking,
        )
        .await
    }

    pub async fn set_agent_reviewer_route_override(
        &self,
        specialization: ReviewerSpecialization,
        provider: &str,
        model: &str,
        thinking: AgentThinking,
        expected_revision: Option<u32>,
        actor: &str,
    ) -> Result<ReviewerRouteOverride, Error> {
        validate_actor(actor)?;
        let provider = provider.trim();
        let model = model.trim();
        if provider.is_empty()
            || provider.len() > crate::agent_roles::MAX_PROVIDER_CHARS
            || provider.chars().any(char::is_whitespace)
            || provider.chars().any(char::is_control)
        {
            return Err(Error::Invalid("reviewer override provider"));
        }
        crate::provider_catalog::validate_model(model).map_err(Error::Validation)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT current_revision FROM agent_reviewer_route_override_heads
             WHERE specialization=?1",
        )
        .bind(specialization.as_str())
        .fetch_optional(&mut *transaction)
        .await?;
        let current = head
            .map(|(revision,)| {
                u32::try_from(revision)
                    .map_err(|_| Error::Conflict("stored reviewer override revision is invalid"))
            })
            .transpose()?;
        if let Some(expected) = expected_revision
            && Some(expected) != current
        {
            return Err(Error::AgentRole(
                crate::agent_roles::AgentRoleError::RevisionStale,
            ));
        }
        let (latest_revision,): (Option<i64>,) = sqlx::query_as::query_as(
            "SELECT MAX(revision) FROM agent_reviewer_route_override_revisions
             WHERE specialization=?1",
        )
        .bind(specialization.as_str())
        .fetch_one(&mut *transaction)
        .await?;
        let latest_revision = latest_revision
            .map(|revision| {
                u32::try_from(revision)
                    .map_err(|_| Error::Conflict("stored reviewer override revision is invalid"))
            })
            .transpose()?
            .unwrap_or(0);
        let next = current
            .unwrap_or(0)
            .max(latest_revision)
            .checked_add(1)
            .ok_or(Error::Conflict("reviewer route override revision overflow"))?;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO agent_reviewer_route_override_revisions
             (specialization,revision,source,provider,model,thinking,actor,created_at)
             VALUES (?1,?2,'EXPLICIT',?3,?4,?5,?6,?7)",
        )
        .bind(specialization.as_str())
        .bind(i64::from(next))
        .bind(provider)
        .bind(model)
        .bind(thinking.as_str())
        .bind(actor)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "INSERT INTO agent_reviewer_route_override_heads
             (specialization,current_revision,source,updated_at)
             VALUES (?1,?2,'EXPLICIT',?3)
             ON CONFLICT(specialization) DO UPDATE SET
               current_revision=excluded.current_revision,
               source=excluded.source,
               updated_at=excluded.updated_at",
        )
        .bind(specialization.as_str())
        .bind(i64::from(next))
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        insert_audit(
            &mut transaction,
            Some("reviewer"),
            None,
            "reviewer_override_updated",
            actor,
            &format!(
                "specialization={} revision={next} provider={}/{} thinking={}",
                specialization.as_str(),
                provider,
                model,
                thinking.as_str()
            ),
            &now,
        )
        .await?;
        transaction.commit().await?;
        Ok(ReviewerRouteOverride {
            specialization,
            provider: provider.to_owned(),
            model: model.to_owned(),
            thinking,
            revision: next,
            source: AgentConfigSource::Explicit,
            updated_at: now,
        })
    }

    pub async fn clear_agent_reviewer_route_override(
        &self,
        specialization: ReviewerSpecialization,
        expected_revision: Option<u32>,
        actor: &str,
    ) -> Result<bool, Error> {
        validate_actor(actor)?;
        let _write = self.write_lock.lock().await;
        let mut transaction = self.begin_write().await?;
        let head: Option<(i64,)> = sqlx::query_as::query_as(
            "SELECT current_revision FROM agent_reviewer_route_override_heads
             WHERE specialization=?1",
        )
        .bind(specialization.as_str())
        .fetch_optional(&mut *transaction)
        .await?;
        let current = head
            .map(|(revision,)| {
                u32::try_from(revision)
                    .map_err(|_| Error::Conflict("stored reviewer override revision is invalid"))
            })
            .transpose()?;
        if let Some(expected) = expected_revision
            && Some(expected) != current
        {
            return Err(Error::AgentRole(
                crate::agent_roles::AgentRoleError::RevisionStale,
            ));
        }
        let result = sqlx::query::query(
            "DELETE FROM agent_reviewer_route_override_heads WHERE specialization=?1",
        )
        .bind(specialization.as_str())
        .execute(&mut *transaction)
        .await?;
        if result.rows_affected() > 0 {
            let now = Utc::now().to_rfc3339();
            insert_audit(
                &mut transaction,
                Some("reviewer"),
                None,
                "reviewer_override_cleared",
                actor,
                &format!("specialization={}", specialization.as_str()),
                &now,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(result.rows_affected() > 0)
    }

    async fn policy_audit(&self, policy: &str) -> Result<Vec<AgentConfigAuditEntry>, Error> {
        let rows = sqlx::query::query(
            "SELECT audit_id,subject,role,policy,action,actor,detail,created_at
             FROM agent_config_audit WHERE policy=?1
             ORDER BY created_at DESC, audit_id DESC LIMIT 100",
        )
        .bind(policy)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(audit_from_row).collect()
    }
}

pub(super) async fn validate_reviewer_route_override_in_tx(
    connection: &mut SqliteConnection,
    cache: &crate::provider_catalog::ProviderModelCache,
    provider: &str,
    model: &str,
    thinking: AgentThinking,
) -> Result<(), Error> {
    let definition = load_role_definition(connection, "reviewer").await?;
    if !definition.is_reviewer {
        return Err(Error::Conflict(
            "the reviewer role definition is not a reviewer",
        ));
    }
    let current = load_current_role_route(connection, "reviewer")
        .await?
        .ok_or(Error::Conflict("reviewer role route head is missing"))?;
    let providers = load_agent_providers(connection, cache).await?;
    let capabilities = load_model_capabilities(connection).await?;
    let runtime = load_runtime_policy(connection).await?.0;
    let mut candidate = current;
    candidate.enabled = true;
    candidate.provider = provider.trim().to_owned();
    candidate.model = model.trim().to_owned();
    candidate.thinking = thinking;
    validate_role_route(
        &definition,
        &candidate,
        &providers,
        &capabilities,
        runtime.fallback_mode,
    )
    .map_err(Error::AgentRole)
}

/// Evaluate the canonical routes required to execute an intake request against
/// current provider and capability facts inside the caller's transaction.
/// Returns explicit blockers instead of substituting another model.
pub(super) async fn intake_execution_route_blockers_in_tx(
    connection: &mut SqliteConnection,
    cache: &crate::provider_catalog::ProviderModelCache,
) -> Result<Vec<String>, Error> {
    let providers = load_agent_providers(connection, cache).await?;
    let capabilities = load_model_capabilities(connection).await?;
    let runtime = load_runtime_policy(connection).await?.0;
    let current = load_current_role_routes(connection).await?;
    let mut blockers = Vec::new();
    for role in ["lead", "implementer"] {
        let definition = load_role_definition(connection, role).await?;
        let Some(current) = current.get(role) else {
            blockers.push(format!("{role}: route head is missing"));
            continue;
        };
        let (executable, role_blockers) = evaluate_role_route(
            &definition,
            &current.route,
            &providers,
            &capabilities,
            runtime.fallback_mode,
        );
        if !executable {
            for blocker in role_blockers {
                blockers.push(format!(
                    "{role}: {} ({}): {}",
                    blocker.code.code(),
                    blocker.field,
                    blocker.message
                ));
            }
        }
    }
    Ok(blockers)
}

fn ensure_supervisor_route(route: AgentRoleConfigView) -> Result<(), Error> {
    if !route.executable {
        return Err(Error::AgentRole(
            AgentRoleError::SupervisorRouteNotExecutable,
        ));
    }
    Ok(())
}

async fn load_role_definitions(
    connection: &mut SqliteConnection,
) -> Result<Vec<AgentRoleDefinition>, Error> {
    let rows = sqlx::query::query(
        "SELECT role,display_name,role_class,requires_structured_output,
                requires_tool_calls,writes_artifacts,read_only,is_reviewer,is_supervisor,
                allowed_tool_packs_json,default_tool_pack,sort_order
         FROM agent_role_definitions
         ORDER BY sort_order, role",
    )
    .fetch_all(&mut *connection)
    .await?;
    rows.iter().map(definition_from_row).collect()
}

pub(super) async fn load_role_definition(
    connection: &mut SqliteConnection,
    role: &str,
) -> Result<AgentRoleDefinition, Error> {
    let rows = sqlx::query::query(
        "SELECT role,display_name,role_class,requires_structured_output,
                requires_tool_calls,writes_artifacts,read_only,is_reviewer,is_supervisor,
                allowed_tool_packs_json,default_tool_pack,sort_order
         FROM agent_role_definitions WHERE role=?1",
    )
    .bind(role)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(|| Error::AgentRole(AgentRoleError::UnknownRole(role.into())))?;
    definition_from_row(&rows)
}

fn definition_from_row(row: &SqliteRow) -> Result<AgentRoleDefinition, Error> {
    let role: String = row.try_get("role")?;
    let class: String = row.try_get("role_class")?;
    let packs_json: String = row.try_get("allowed_tool_packs_json")?;
    let default_pack: String = row.try_get("default_tool_pack")?;
    let definition = AgentRoleDefinition {
        role,
        display_name: row.try_get("display_name")?,
        role_class: crate::agent_roles::AgentRoleClass::parse(&class)
            .ok_or(Error::Conflict("stored agent role class is invalid"))?,
        requires_structured_output: row.try_get::<i64, _>("requires_structured_output")? != 0,
        requires_tool_calls: row.try_get::<i64, _>("requires_tool_calls")? != 0,
        writes_artifacts: row.try_get::<i64, _>("writes_artifacts")? != 0,
        read_only: row.try_get::<i64, _>("read_only")? != 0,
        is_reviewer: row.try_get::<i64, _>("is_reviewer")? != 0,
        is_supervisor: row.try_get::<i64, _>("is_supervisor")? != 0,
        allowed_tool_packs: serde_json::from_str(&packs_json)
            .map_err(|_| Error::Conflict("stored agent role tool packs are invalid"))?,
        default_tool_pack: ToolPack::parse(&default_pack).ok_or(Error::Conflict(
            "stored agent role default tool pack is invalid",
        ))?,
        sort_order: u32::try_from(row.try_get::<i64, _>("sort_order")?)
            .map_err(|_| Error::Conflict("stored agent role sort order is invalid"))?,
    };
    definition
        .validate()
        .map_err(|_| Error::Conflict("stored agent role definition is invalid"))?;
    Ok(definition)
}

pub(super) async fn load_current_role_routes(
    connection: &mut SqliteConnection,
) -> Result<BTreeMap<String, CurrentRoleRoute>, Error> {
    let rows = sqlx::query::query(
        "SELECT h.role,h.current_revision,h.default_revision,h.source AS head_source,
                r.created_at AS current_created_at,r.source AS revision_source,
                r.enabled,r.provider,r.model,
                r.base_url,r.thinking,r.max_input_tokens,r.max_output_tokens,
                r.timeout_seconds,r.max_retries,r.tool_pack,r.max_concurrency,
                r.fallback_policy,r.fallback_provider,r.fallback_model,r.fallback_thinking
         FROM agent_role_route_heads h
         JOIN agent_role_route_revisions r
           ON r.role=h.role AND r.revision=h.current_revision",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut routes = BTreeMap::new();
    for row in rows.iter() {
        let role: String = row.try_get("role")?;
        let head_source = AgentConfigSource::parse(&row.try_get::<String, _>("head_source")?)
            .ok_or(Error::Conflict("stored agent role head source is invalid"))?;
        let revision_source =
            AgentConfigSource::parse(&row.try_get::<String, _>("revision_source")?).ok_or(
                Error::Conflict("stored agent role revision source is invalid"),
            )?;
        if head_source != revision_source {
            return Err(Error::Conflict(
                "stored agent role head source is inconsistent",
            ));
        }
        let route = role_route_from_row(row)?;
        routes.insert(
            role,
            CurrentRoleRoute {
                head: RoleHead {
                    current_revision: revision(&row.try_get::<i64, _>("current_revision")?)?,
                    default_revision: revision(&row.try_get::<i64, _>("default_revision")?)?,
                    source: head_source,
                    updated_at: row.try_get("current_created_at")?,
                },
                route,
            },
        );
    }
    Ok(routes)
}

async fn load_default_role_routes(
    connection: &mut SqliteConnection,
) -> Result<BTreeMap<String, DefaultRoleRoute>, Error> {
    let rows = sqlx::query::query(
        "SELECT h.role,h.default_revision,r.created_at AS default_created_at,
                r.enabled,r.provider,r.model,r.base_url,r.thinking,r.max_input_tokens,
                r.max_output_tokens,r.timeout_seconds,r.max_retries,r.tool_pack,
                r.max_concurrency,r.fallback_policy,r.fallback_provider,
                r.fallback_model,r.fallback_thinking
         FROM agent_role_route_heads h
         JOIN agent_role_route_revisions r
           ON r.role=h.role AND r.revision=h.default_revision",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut routes = BTreeMap::new();
    for row in rows.iter() {
        let role: String = row.try_get("role")?;
        routes.insert(
            role,
            DefaultRoleRoute {
                revision: revision(&row.try_get::<i64, _>("default_revision")?)?,
                created_at: row.try_get("default_created_at")?,
                route: role_route_from_row(row)?,
            },
        );
    }
    Ok(routes)
}

fn role_route_from_row(row: &SqliteRow) -> Result<AgentRoleRoute, Error> {
    let thinking = AgentThinking::parse(&row.try_get::<String, _>("thinking")?)
        .ok_or(Error::Conflict("stored agent role thinking is invalid"))?;
    let tool_pack = ToolPack::parse(&row.try_get::<String, _>("tool_pack")?)
        .ok_or(Error::Conflict("stored agent role tool pack is invalid"))?;
    let fallback_policy = AgentFallbackPolicy::parse(&row.try_get::<String, _>("fallback_policy")?)
        .ok_or(Error::Conflict(
            "stored agent role fallback policy is invalid",
        ))?;
    let fallback_provider: String = row.try_get("fallback_provider")?;
    let fallback_model: String = row.try_get("fallback_model")?;
    let fallback = if fallback_policy == AgentFallbackPolicy::DeclaredRoute {
        Some(AgentFallbackRoute {
            provider: fallback_provider,
            model: fallback_model,
            thinking: AgentThinking::parse(&row.try_get::<String, _>("fallback_thinking")?).ok_or(
                Error::Conflict("stored agent role fallback thinking is invalid"),
            )?,
        })
    } else {
        None
    };
    Ok(AgentRoleRoute {
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        base_url: row.try_get("base_url")?,
        thinking,
        max_input_tokens: u32::try_from(row.try_get::<i64, _>("max_input_tokens")?)
            .map_err(|_| Error::Conflict("stored agent role input limit is invalid"))?,
        max_output_tokens: u32::try_from(row.try_get::<i64, _>("max_output_tokens")?)
            .map_err(|_| Error::Conflict("stored agent role output limit is invalid"))?,
        timeout_seconds: u32::try_from(row.try_get::<i64, _>("timeout_seconds")?)
            .map_err(|_| Error::Conflict("stored agent role timeout is invalid"))?,
        max_retries: u32::try_from(row.try_get::<i64, _>("max_retries")?)
            .map_err(|_| Error::Conflict("stored agent role retries are invalid"))?,
        tool_pack,
        max_concurrency: u32::try_from(row.try_get::<i64, _>("max_concurrency")?)
            .map_err(|_| Error::Conflict("stored agent role concurrency is invalid"))?,
        fallback_policy,
        fallback,
    })
}

pub(super) async fn load_role_head(
    connection: &mut SqliteConnection,
    role: &str,
) -> Result<RoleHead, Error> {
    let row = sqlx::query::query(
        "SELECT current_revision,default_revision,source,updated_at
         FROM agent_role_route_heads WHERE role=?1",
    )
    .bind(role)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(|| Error::AgentRole(AgentRoleError::UnknownRole(role.into())))?;
    let source = AgentConfigSource::parse(&row.try_get::<String, _>("source")?)
        .ok_or(Error::Conflict("stored agent role head source is invalid"))?;
    let head = RoleHead {
        current_revision: revision(&row.try_get::<i64, _>("current_revision")?)?,
        default_revision: revision(&row.try_get::<i64, _>("default_revision")?)?,
        source,
        updated_at: row.try_get("updated_at")?,
    };
    if head.source.is_default() && head.current_revision != head.default_revision {
        return Err(Error::Conflict("agent role default head is inconsistent"));
    }
    Ok(head)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn insert_role_revision(
    connection: &mut SqliteConnection,
    role: &str,
    revision: u32,
    source: AgentConfigSource,
    route: &AgentRoleRoute,
    actor: &str,
    created_at: &str,
) -> Result<(), Error> {
    let fallback = route.fallback.clone().unwrap_or(AgentFallbackRoute {
        provider: String::new(),
        model: String::new(),
        thinking: AgentThinking::Default,
    });
    sqlx::query::query(
        "INSERT INTO agent_role_route_revisions
         (role,revision,source,schema_version,enabled,provider,model,base_url,thinking,
          max_input_tokens,max_output_tokens,timeout_seconds,max_retries,tool_pack,
          max_concurrency,fallback_policy,fallback_provider,fallback_model,
          fallback_thinking,actor,created_at)
         VALUES (?1,?2,?3,1,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
    )
    .bind(role)
    .bind(i64::from(revision))
    .bind(source.as_str())
    .bind(i64::from(u8::from(route.enabled)))
    .bind(&route.provider)
    .bind(&route.model)
    .bind(&route.base_url)
    .bind(route.thinking.as_str())
    .bind(i64::from(route.max_input_tokens))
    .bind(i64::from(route.max_output_tokens))
    .bind(i64::from(route.timeout_seconds))
    .bind(i64::from(route.max_retries))
    .bind(route.tool_pack.as_str())
    .bind(i64::from(route.max_concurrency))
    .bind(route.fallback_policy.as_str())
    .bind(&fallback.provider)
    .bind(&fallback.model)
    .bind(fallback.thinking.as_str())
    .bind(actor)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

async fn load_agent_providers(
    connection: &mut SqliteConnection,
    cache: &crate::provider_catalog::ProviderModelCache,
) -> Result<Vec<AgentProviderAvailability>, Error> {
    let rows = sqlx::query::query(
        "SELECT provider,kind,model,base_url,enabled,credential_secret
         FROM provider_settings ORDER BY provider",
    )
    .fetch_all(&mut *connection)
    .await?;
    let probed_rows = sqlx::query::query(
        "SELECT DISTINCT c.provider,c.model
         FROM agent_model_capabilities c
         JOIN agent_capability_probes p
           ON p.provider = c.provider AND p.model = c.model AND p.applied = 1
         WHERE c.verified_at <> '' AND c.verification_source <> ''
           AND 'capability-probe:' || p.probe_id = c.evidence_ref
           AND p.completed_at = c.verification_applied_at",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut probed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in probed_rows.iter() {
        let provider: String = row.try_get("provider")?;
        let model: String = row.try_get("model")?;
        probed.entry(provider).or_default().push(model);
    }
    rows.iter()
        .map(|row| {
            let provider: String = row.try_get("provider")?;
            let model: String = row.try_get("model")?;
            let probed_models = probed.get(&provider).map(Vec::as_slice).unwrap_or(&[]);
            Ok(AgentProviderAvailability {
                models: crate::execution_profile::substantiated_models_with_probes(
                    &provider,
                    &model,
                    cache,
                    probed_models,
                ),
                provider,
                kind: row.try_get("kind")?,
                base_url: row.try_get("base_url")?,
                enabled: row.try_get::<i64, _>("enabled")? != 0,
                has_credential: !row.try_get::<String, _>("credential_secret")?.is_empty(),
            })
        })
        .collect()
}

async fn load_model_capabilities(
    connection: &mut SqliteConnection,
) -> Result<Vec<AgentModelCapabilities>, Error> {
    let rows = sqlx::query::query(
        "SELECT provider,model,declared_supports_structured_output,
                declared_supports_tool_calls,declared_max_context_tokens,
                declared_max_output_tokens,declaration_source,
                verified_supports_structured_output,verified_supports_tool_calls,
                verified_at,verification_source,evidence_ref,
                verification_applied_at,updated_at
         FROM agent_model_capabilities ORDER BY provider,model",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut capabilities = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        let provider: String = row.try_get("provider")?;
        let model: String = row.try_get("model")?;
        let verified_at: String = row.try_get("verified_at")?;
        let verification_source: String = row.try_get("verification_source")?;
        let evidence_ref: String = row.try_get("evidence_ref")?;
        let verification_applied_at: String = row.try_get("verification_applied_at")?;
        let substantiated = !verification_applied_at.is_empty() && !evidence_ref.is_empty() && {
            let matched: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT probe_id FROM agent_capability_probes
                     WHERE provider=?1 AND model=?2 AND applied=1
                       AND 'capability-probe:' || probe_id = ?3
                       AND completed_at = ?4
                     LIMIT 1",
            )
            .bind(&provider)
            .bind(&model)
            .bind(&evidence_ref)
            .bind(&verification_applied_at)
            .fetch_optional(&mut *connection)
            .await?;
            matched.is_some()
        };
        let verified_structured =
            substantiated && row.try_get::<i64, _>("verified_supports_structured_output")? != 0;
        let verified_tools =
            substantiated && row.try_get::<i64, _>("verified_supports_tool_calls")? != 0;
        let complete = substantiated
            && !verified_at.trim().is_empty()
            && !verification_source.trim().is_empty()
            && !evidence_ref.trim().is_empty();
        let latest_applied: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT completed_at,status
             FROM agent_capability_probes
             WHERE provider=?1 AND model=?2 AND applied=1
             ORDER BY completed_at DESC, probe_id DESC LIMIT 1",
        )
        .bind(&provider)
        .bind(&model)
        .fetch_optional(&mut *connection)
        .await?;
        let latest_probe: Option<(String, String)> = sqlx::query_as::query_as(
            "SELECT probe_id,completed_at
             FROM agent_capability_probes
             WHERE provider=?1 AND model=?2
             ORDER BY completed_at DESC, probe_id DESC LIMIT 1",
        )
        .bind(&provider)
        .bind(&model)
        .fetch_optional(&mut *connection)
        .await?;
        let applied_status = latest_applied
            .as_ref()
            .map(|(_, status)| {
                AgentCapabilityProbeStatus::parse(status)
                    .ok_or(Error::Conflict("stored probe status is invalid"))
            })
            .transpose()?;
        let state = capability_verification_state(
            complete,
            verified_structured,
            verified_tools,
            applied_status,
        );
        capabilities.push(AgentModelCapabilities {
            provider,
            model,
            declared_supports_structured_output: row
                .try_get::<i64, _>("declared_supports_structured_output")?
                != 0,
            declared_supports_tool_calls: row.try_get::<i64, _>("declared_supports_tool_calls")?
                != 0,
            declared_max_context_tokens: u32::try_from(
                row.try_get::<i64, _>("declared_max_context_tokens")?,
            )
            .map_err(|_| Error::Conflict("stored model context is invalid"))?,
            declared_max_output_tokens: u32::try_from(
                row.try_get::<i64, _>("declared_max_output_tokens")?,
            )
            .map_err(|_| Error::Conflict("stored model output is invalid"))?,
            declaration_source: row.try_get("declaration_source")?,
            verified_supports_structured_output: verified_structured,
            verified_supports_tool_calls: verified_tools,
            verified_at: if substantiated {
                verified_at
            } else {
                String::new()
            },
            verification_source: if substantiated {
                verification_source
            } else {
                String::new()
            },
            evidence_ref: if substantiated {
                evidence_ref
            } else {
                String::new()
            },
            verification_state: state,
            last_probe_id: latest_probe.as_ref().map(|(id, _)| id.clone()),
            last_probe_at: latest_probe.as_ref().map(|(_, at)| at.clone()),
            updated_at: row.try_get("updated_at")?,
        });
    }
    Ok(capabilities)
}

fn capability_verification_state(
    complete: bool,
    verified_structured: bool,
    verified_tools: bool,
    last_applied: Option<AgentCapabilityProbeStatus>,
) -> AgentCapabilityVerificationState {
    if last_applied == Some(AgentCapabilityProbeStatus::Failed) {
        AgentCapabilityVerificationState::Failed
    } else if complete && verified_structured && verified_tools {
        AgentCapabilityVerificationState::Verified
    } else if complete {
        AgentCapabilityVerificationState::Partial
    } else {
        AgentCapabilityVerificationState::Unverified
    }
}

fn probe_from_row(row: &SqliteRow) -> Result<AgentCapabilityProbeView, Error> {
    Ok(AgentCapabilityProbeView {
        probe_id: row.try_get("probe_id")?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        authorization_id: row.try_get("authorization_id")?,
        request_digest: row.try_get("request_digest")?,
        status: AgentCapabilityProbeStatus::parse(&row.try_get::<String, _>("status")?)
            .ok_or(Error::Conflict("stored probe status is invalid"))?,
        structured_output_passed: row.try_get::<i64, _>("structured_output_passed")? != 0,
        tool_calls_passed: row.try_get::<i64, _>("tool_calls_passed")? != 0,
        calls: u32::try_from(row.try_get::<i64, _>("calls")?)
            .map_err(|_| Error::Conflict("stored probe calls are invalid"))?,
        input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
            .map_err(|_| Error::Conflict("stored probe input usage is invalid"))?,
        output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
            .map_err(|_| Error::Conflict("stored probe output usage is invalid"))?,
        cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
            .map_err(|_| Error::Conflict("stored probe cost is invalid"))?,
        usage_known: row.try_get::<i64, _>("usage_known")? != 0,
        response_digest: row.try_get("response_digest")?,
        detail: row.try_get("detail")?,
        actor: row.try_get("actor")?,
        applied: row.try_get::<i64, _>("applied")? != 0,
        started_at: row.try_get("started_at")?,
        completed_at: row.try_get("completed_at")?,
    })
}

pub(super) async fn load_policy_head(
    connection: &mut SqliteConnection,
    policy: &str,
) -> Result<PolicyHead, Error> {
    let row = sqlx::query::query(
        "SELECT current_revision,default_revision,source,updated_at
         FROM agent_policy_heads WHERE policy=?1",
    )
    .bind(policy)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::Conflict("agent policy head is missing"))?;
    let source = AgentConfigSource::parse(&row.try_get::<String, _>("source")?)
        .ok_or(Error::Conflict("stored agent policy source is invalid"))?;
    Ok(PolicyHead {
        current_revision: revision(&row.try_get::<i64, _>("current_revision")?)?,
        default_revision: revision(&row.try_get::<i64, _>("default_revision")?)?,
        source,
        updated_at: row.try_get("updated_at")?,
    })
}

async fn load_runtime_policy(
    connection: &mut SqliteConnection,
) -> Result<(AgentRuntimePolicy, PolicyHead), Error> {
    let head = load_policy_head(connection, "runtime").await?;
    let row = sqlx::query::query(
        "SELECT max_implementer_concurrency,max_reviewer_concurrency,
                default_timeout_seconds,default_max_retries,handoff_ttl_seconds,
                no_progress_threshold_percent,fallback_mode,
                created_at AS revision_created_at
         FROM agent_runtime_policy_revisions WHERE revision=?1",
    )
    .bind(i64::from(head.current_revision))
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::Conflict("agent runtime policy revision is missing"))?;
    let mut head = head;
    head.updated_at = row.try_get("revision_created_at")?;
    Ok((runtime_policy_from_row(&row)?, head))
}

async fn load_runtime_policy_default(
    connection: &mut SqliteConnection,
) -> Result<(AgentRuntimePolicy, String), Error> {
    let head = load_policy_head(connection, "runtime").await?;
    let row = sqlx::query::query(
        "SELECT max_implementer_concurrency,max_reviewer_concurrency,
                default_timeout_seconds,default_max_retries,handoff_ttl_seconds,
                no_progress_threshold_percent,fallback_mode,created_at
         FROM agent_runtime_policy_revisions WHERE revision=?1",
    )
    .bind(i64::from(head.default_revision))
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::Conflict("agent runtime policy default is missing"))?;
    Ok((runtime_policy_from_row(&row)?, row.try_get("created_at")?))
}

fn runtime_policy_from_row(row: &SqliteRow) -> Result<AgentRuntimePolicy, Error> {
    Ok(AgentRuntimePolicy {
        max_implementer_concurrency: u32::try_from(
            row.try_get::<i64, _>("max_implementer_concurrency")?,
        )
        .map_err(|_| Error::Conflict("stored implementer concurrency is invalid"))?,
        max_reviewer_concurrency: u32::try_from(row.try_get::<i64, _>("max_reviewer_concurrency")?)
            .map_err(|_| Error::Conflict("stored reviewer concurrency is invalid"))?,
        default_timeout_seconds: u32::try_from(row.try_get::<i64, _>("default_timeout_seconds")?)
            .map_err(|_| {
            Error::Conflict("stored policy timeout is invalid")
        })?,
        default_max_retries: u32::try_from(row.try_get::<i64, _>("default_max_retries")?)
            .map_err(|_| Error::Conflict("stored policy retries are invalid"))?,
        handoff_ttl_seconds: u32::try_from(row.try_get::<i64, _>("handoff_ttl_seconds")?)
            .map_err(|_| Error::Conflict("stored handoff TTL is invalid"))?,
        no_progress_threshold_percent: u32::try_from(
            row.try_get::<i64, _>("no_progress_threshold_percent")?,
        )
        .map_err(|_| Error::Conflict("stored no-progress threshold is invalid"))?,
        fallback_mode: AgentFallbackMode::parse(&row.try_get::<String, _>("fallback_mode")?)
            .ok_or(Error::Conflict("stored fallback mode is invalid"))?,
    })
}

pub(super) async fn load_supervisor_policy(
    connection: &mut SqliteConnection,
) -> Result<(AgentSupervisorPolicy, PolicyHead), Error> {
    let head = load_policy_head(connection, "supervisor").await?;
    let row = sqlx::query::query(
        "SELECT trigger_stage_transition,failed_attempts_threshold,
                repair_threshold,no_progress_percent,no_progress_diagnose_after_checkpoints,
                trigger_reviewer_blocked,trigger_risk_change,
                trigger_budget_warning_percent,trigger_spec_ambiguity,
                trigger_provider_failure_threshold,trigger_owner_message,
                max_interventions_per_campaign,intervention_mode,cooldown_seconds,
                escalate_to_owner,created_at AS revision_created_at
         FROM agent_supervisor_policy_revisions WHERE revision=?1",
    )
    .bind(i64::from(head.current_revision))
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::Conflict(
        "agent supervisor policy revision is missing",
    ))?;
    let mut head = head;
    head.updated_at = row.try_get("revision_created_at")?;
    Ok((supervisor_policy_from_row(&row)?, head))
}

async fn load_supervisor_policy_default(
    connection: &mut SqliteConnection,
) -> Result<(AgentSupervisorPolicy, String), Error> {
    let head = load_policy_head(connection, "supervisor").await?;
    let row = sqlx::query::query(
        "SELECT trigger_stage_transition,failed_attempts_threshold,
                repair_threshold,no_progress_percent,no_progress_diagnose_after_checkpoints,
                trigger_reviewer_blocked,trigger_risk_change,
                trigger_budget_warning_percent,trigger_spec_ambiguity,
                trigger_provider_failure_threshold,trigger_owner_message,
                max_interventions_per_campaign,intervention_mode,cooldown_seconds,
                escalate_to_owner,created_at
         FROM agent_supervisor_policy_revisions WHERE revision=?1",
    )
    .bind(i64::from(head.default_revision))
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(Error::Conflict(
        "agent supervisor policy default is missing",
    ))?;
    Ok((
        supervisor_policy_from_row(&row)?,
        row.try_get("created_at")?,
    ))
}

fn supervisor_policy_from_row(row: &SqliteRow) -> Result<AgentSupervisorPolicy, Error> {
    Ok(AgentSupervisorPolicy {
        triggers: AgentSupervisorTriggers {
            stage_transition: row.try_get::<i64, _>("trigger_stage_transition")? != 0,
            failed_attempts_threshold: optional_u32(row, "failed_attempts_threshold")?,
            repair_threshold: optional_u32(row, "repair_threshold")?,
            no_progress_percent: optional_u32(row, "no_progress_percent")?,
            no_progress_diagnose_after_checkpoints: u32::try_from(
                row.try_get::<i64, _>("no_progress_diagnose_after_checkpoints")?,
            )
            .map_err(|_| Error::Conflict("stored supervisor no-progress floor is invalid"))?,
            reviewer_blocked: row.try_get::<i64, _>("trigger_reviewer_blocked")? != 0,
            risk_change: row.try_get::<i64, _>("trigger_risk_change")? != 0,
            budget_warning_percent: u32::try_from(
                row.try_get::<i64, _>("trigger_budget_warning_percent")?,
            )
            .map_err(|_| Error::Conflict("stored budget warning is invalid"))?,
            spec_ambiguity: row.try_get::<i64, _>("trigger_spec_ambiguity")? != 0,
            provider_failure_threshold: optional_u32(row, "trigger_provider_failure_threshold")?,
            owner_message: row.try_get::<i64, _>("trigger_owner_message")? != 0,
        },
        max_interventions_per_campaign: u32::try_from(
            row.try_get::<i64, _>("max_interventions_per_campaign")?,
        )
        .map_err(|_| Error::Conflict("stored intervention bound is invalid"))?,
        intervention_mode: SupervisorInterventionMode::parse(
            &row.try_get::<String, _>("intervention_mode")?,
        )
        .ok_or(Error::Conflict("stored intervention mode is invalid"))?,
        cooldown_seconds: u32::try_from(row.try_get::<i64, _>("cooldown_seconds")?)
            .map_err(|_| Error::Conflict("stored cooldown is invalid"))?,
        escalate_to_owner: row.try_get::<i64, _>("escalate_to_owner")? != 0,
    })
}

fn optional_u32(row: &SqliteRow, column: &str) -> Result<Option<u32>, Error> {
    row.try_get::<Option<i64>, _>(column)?
        .map(|value| {
            u32::try_from(value).map_err(|_| Error::Conflict("stored trigger threshold is invalid"))
        })
        .transpose()
}

async fn insert_runtime_policy_revision(
    connection: &mut SqliteConnection,
    revision: u32,
    source: AgentConfigSource,
    policy: &AgentRuntimePolicy,
    actor: &str,
    created_at: &str,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO agent_runtime_policy_revisions
         (revision,source,schema_version,max_implementer_concurrency,
          max_reviewer_concurrency,default_timeout_seconds,default_max_retries,
          handoff_ttl_seconds,no_progress_threshold_percent,fallback_mode,actor,created_at)
         VALUES (?1,?2,1,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
    )
    .bind(i64::from(revision))
    .bind(source.as_str())
    .bind(i64::from(policy.max_implementer_concurrency))
    .bind(i64::from(policy.max_reviewer_concurrency))
    .bind(i64::from(policy.default_timeout_seconds))
    .bind(i64::from(policy.default_max_retries))
    .bind(i64::from(policy.handoff_ttl_seconds))
    .bind(i64::from(policy.no_progress_threshold_percent))
    .bind(policy.fallback_mode.as_str())
    .bind(actor)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub(super) async fn insert_supervisor_policy_revision(
    connection: &mut SqliteConnection,
    revision: u32,
    source: AgentConfigSource,
    policy: &AgentSupervisorPolicy,
    actor: &str,
    created_at: &str,
) -> Result<(), Error> {
    sqlx::query::query(
        "INSERT INTO agent_supervisor_policy_revisions
         (revision,source,schema_version,trigger_stage_transition,
          failed_attempts_threshold,repair_threshold,no_progress_percent,
          no_progress_diagnose_after_checkpoints,trigger_reviewer_blocked,
          trigger_risk_change,trigger_budget_warning_percent,trigger_spec_ambiguity,
          trigger_provider_failure_threshold,trigger_owner_message,
          max_interventions_per_campaign,intervention_mode,
          cooldown_seconds,escalate_to_owner,actor,created_at)
         VALUES (?1,?2,1,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
    )
    .bind(i64::from(revision))
    .bind(source.as_str())
    .bind(i64::from(u8::from(policy.triggers.stage_transition)))
    .bind(policy.triggers.failed_attempts_threshold.map(i64::from))
    .bind(policy.triggers.repair_threshold.map(i64::from))
    .bind(policy.triggers.no_progress_percent.map(i64::from))
    .bind(i64::from(
        policy.triggers.no_progress_diagnose_after_checkpoints,
    ))
    .bind(i64::from(u8::from(policy.triggers.reviewer_blocked)))
    .bind(i64::from(u8::from(policy.triggers.risk_change)))
    .bind(i64::from(policy.triggers.budget_warning_percent))
    .bind(i64::from(u8::from(policy.triggers.spec_ambiguity)))
    .bind(policy.triggers.provider_failure_threshold.map(i64::from))
    .bind(i64::from(u8::from(policy.triggers.owner_message)))
    .bind(i64::from(policy.max_interventions_per_campaign))
    .bind(policy.intervention_mode.as_str())
    .bind(i64::from(policy.cooldown_seconds))
    .bind(i64::from(u8::from(policy.escalate_to_owner)))
    .bind(actor)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

pub(super) async fn update_policy_head(
    connection: &mut SqliteConnection,
    policy: &str,
    revision: u32,
    update_default: bool,
    updated_at: &str,
) -> Result<(), Error> {
    if update_default {
        sqlx::query::query(
            "UPDATE agent_policy_heads
             SET default_revision=?1,
                 current_revision=CASE WHEN source IN ('SEEDED_DEFAULT','DEFAULT')
                                       THEN ?1 ELSE current_revision END,
                 source=CASE WHEN source IN ('SEEDED_DEFAULT','DEFAULT')
                             THEN 'DEFAULT' ELSE source END,
                 updated_at=?2
             WHERE policy=?3",
        )
        .bind(i64::from(revision))
        .bind(updated_at)
        .bind(policy)
        .execute(&mut *connection)
        .await?;
    } else {
        sqlx::query::query(
            "UPDATE agent_policy_heads
             SET current_revision=?1, source='EXPLICIT', updated_at=?2
             WHERE policy=?3",
        )
        .bind(i64::from(revision))
        .bind(updated_at)
        .bind(policy)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn reset_policy_head(
    connection: &mut SqliteConnection,
    policy: &str,
    updated_at: &str,
) -> Result<(), Error> {
    let (default_revision,): (i64,) =
        sqlx::query_as::query_as("SELECT default_revision FROM agent_policy_heads WHERE policy=?1")
            .bind(policy)
            .fetch_one(&mut *connection)
            .await?;
    let (default_source,): (String,) = match policy {
        "runtime" => {
            sqlx::query_as::query_as(
                "SELECT source FROM agent_runtime_policy_revisions WHERE revision=?1",
            )
            .bind(default_revision)
            .fetch_one(&mut *connection)
            .await?
        }
        "supervisor" => {
            sqlx::query_as::query_as(
                "SELECT source FROM agent_supervisor_policy_revisions WHERE revision=?1",
            )
            .bind(default_revision)
            .fetch_one(&mut *connection)
            .await?
        }
        _ => return Err(Error::Invalid("agent policy")),
    };
    sqlx::query::query(
        "UPDATE agent_policy_heads
         SET current_revision=default_revision, source=?1, updated_at=?2
         WHERE policy=?3",
    )
    .bind(&default_source)
    .bind(updated_at)
    .bind(policy)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn insert_audit(
    connection: &mut SqliteConnection,
    role: Option<&str>,
    policy: Option<&str>,
    action: &str,
    actor: &str,
    detail: &str,
    created_at: &str,
) -> Result<(), Error> {
    let subject = match (role, policy) {
        (Some(role), None) => format!("role:{role}"),
        (None, Some(policy)) => format!("policy:{policy}"),
        _ => return Err(Error::Invalid("agent audit subject")),
    };
    sqlx::query::query(
        "INSERT INTO agent_config_audit
         (audit_id,subject,role,policy,action,actor,detail,created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(subject)
    .bind(role)
    .bind(policy)
    .bind(action)
    .bind(actor)
    .bind(detail)
    .bind(created_at)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

fn audit_from_row(row: &SqliteRow) -> Result<AgentConfigAuditEntry, Error> {
    Ok(AgentConfigAuditEntry {
        audit_id: row.try_get("audit_id")?,
        subject: row.try_get("subject")?,
        role: row.try_get("role")?,
        policy: row.try_get("policy")?,
        action: row.try_get("action")?,
        actor: row.try_get("actor")?,
        detail: row.try_get("detail")?,
        created_at: row.try_get("created_at")?,
    })
}

fn revision(value: &i64) -> Result<u32, Error> {
    u32::try_from(*value).map_err(|_| Error::Conflict("stored agent revision is invalid"))
}

fn validate_actor(actor: &str) -> Result<(), Error> {
    if actor.trim().is_empty() || actor.len() > 128 || actor.trim() != actor {
        return Err(Error::Invalid("agent configuration actor"));
    }
    Ok(())
}

pub(super) async fn load_reviewer_route_overrides(
    connection: &mut SqliteConnection,
) -> Result<BTreeMap<ReviewerSpecialization, ReviewerRouteOverride>, Error> {
    let rows = sqlx::query::query(
        "SELECT h.specialization,h.current_revision,h.source AS head_source,
                h.updated_at,r.provider,r.model,r.thinking
         FROM agent_reviewer_route_override_heads h
         JOIN agent_reviewer_route_override_revisions r
           ON r.specialization=h.specialization AND r.revision=h.current_revision
         ORDER BY h.specialization",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut overrides = BTreeMap::new();
    for row in rows.iter() {
        let specialization: String = row.try_get("specialization")?;
        let specialization = ReviewerSpecialization::parse(&specialization).ok_or(
            Error::Conflict("stored reviewer specialization override is invalid"),
        )?;
        let source = AgentConfigSource::parse(&row.try_get::<String, _>("head_source")?).ok_or(
            Error::Conflict("stored reviewer override source is invalid"),
        )?;
        let revision = u32::try_from(row.try_get::<i64, _>("current_revision")?)
            .map_err(|_| Error::Conflict("stored reviewer override revision is invalid"))?;
        let thinking = AgentThinking::parse(&row.try_get::<String, _>("thinking")?).ok_or(
            Error::Conflict("stored reviewer override thinking is invalid"),
        )?;
        overrides.insert(
            specialization,
            ReviewerRouteOverride {
                specialization,
                provider: row.try_get("provider")?,
                model: row.try_get("model")?,
                thinking,
                revision,
                source,
                updated_at: row.try_get("updated_at")?,
            },
        );
    }
    Ok(overrides)
}

pub(super) async fn load_current_role_route(
    connection: &mut SqliteConnection,
    role: &str,
) -> Result<Option<AgentRoleRoute>, Error> {
    let row = sqlx::query::query(
        "SELECT r.enabled,r.provider,r.model,r.base_url,r.thinking,r.max_input_tokens,
                r.max_output_tokens,r.timeout_seconds,r.max_retries,r.tool_pack,
                r.max_concurrency,r.fallback_policy,r.fallback_provider,
                r.fallback_model,r.fallback_thinking
         FROM agent_role_route_heads h
         JOIN agent_role_route_revisions r
           ON r.role=h.role AND r.revision=h.current_revision
         WHERE h.role=?1",
    )
    .bind(role)
    .fetch_optional(&mut *connection)
    .await?;
    row.map(|row| role_route_from_row(&row)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ProviderSettingsWrite;
    use std::path::PathBuf;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    async fn configure_provider(db: &Database, provider: &str, kind: &str, model: &str) {
        db.save_provider_settings(
            &ProviderSettingsWrite {
                provider: provider.into(),
                kind: kind.into(),
                model: model.into(),
                base_url: "https://provider.example/v1".into(),
                auth_mode: "api_key".into(),
                credential_secret: "ciphertext".into(),
                credential_fingerprint: "fingerprint".into(),
                enabled: true,
                is_default: provider == "opencode-go",
                max_turns: 4,
                max_input_tokens: 100_000,
                max_output_tokens: 32_768,
                max_cost_micros: 500_000,
                input_micros_per_million: 1000,
                output_micros_per_million: 2000,
            },
            "test-operator",
        )
        .await
        .unwrap();
    }

    fn probe_outcome(status: AgentCapabilityProbeStatus) -> CapabilityProbeOutcome {
        let completed_at = match status {
            AgentCapabilityProbeStatus::Passed => "2026-11-25T00:00:01Z",
            AgentCapabilityProbeStatus::Partial => "2026-11-25T00:00:02Z",
            AgentCapabilityProbeStatus::Failed => "2026-11-25T00:00:03Z",
        };
        CapabilityProbeOutcome {
            request_digest: "a".repeat(64),
            status,
            structured_output_passed: status != AgentCapabilityProbeStatus::Failed,
            tool_calls_passed: status == AgentCapabilityProbeStatus::Passed,
            calls: 2,
            input_tokens: 20,
            output_tokens: 10,
            cost_micros: 9,
            usage_known: true,
            response_digest: "b".repeat(64),
            detail: format!("structured={};tools={}", status.as_str(), status.as_str()),
            started_at: "2026-11-25T00:00:00Z".into(),
            completed_at: completed_at.into(),
        }
    }

    async fn issue_probe_authorization(
        db: &Database,
        provider: &str,
        model: &str,
    ) -> crate::db::CapabilityProbeAuthorization {
        db.authorize_agent_capability_probe(crate::db::NewCapabilityProbeAuthorization {
            provider,
            model,
            actor: "owner",
            max_calls: crate::agent_capability_probe::PROBE_MAX_CALLS,
            max_input_tokens: crate::agent_capability_probe::PROBE_MAX_INPUT_TOKENS,
            max_output_tokens: crate::agent_capability_probe::PROBE_MAX_OUTPUT_TOKENS_TOTAL,
            max_cost_micros: 1_000,
            ttl_secs: crate::agent_capability_probe::PROBE_AUTHORIZATION_TTL_SECS,
        })
        .await
        .unwrap()
    }

    async fn verify_model(db: &Database, provider: &str, model: &str) {
        let authorization = issue_probe_authorization(db, provider, model).await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                provider,
                model,
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        db.record_agent_capability_probe(
            provider,
            model,
            &authorization.authorization_id,
            &lease,
            &probe_outcome(AgentCapabilityProbeStatus::Passed),
            "owner",
        )
        .await
        .unwrap();
    }

    async fn verify_target(db: &Database) {
        verify_model(db, "opencode-go", "deepseek-v4.1-flash").await;
    }

    fn enabled_route(view: &AgentRoleConfigView) -> AgentRoleRouteInput {
        AgentRoleRouteInput {
            enabled: true,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            base_url: String::new(),
            thinking: AgentThinking::Default,
            max_input_tokens: view.default_route.max_input_tokens,
            max_output_tokens: view.default_route.max_output_tokens,
            timeout_seconds: view.default_route.timeout_seconds,
            max_retries: view.default_route.max_retries,
            max_concurrency: view.default_route.max_concurrency,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        }
    }

    fn disabled_route(view: &AgentRoleConfigView) -> AgentRoleRouteInput {
        AgentRoleRouteInput {
            enabled: false,
            provider: String::new(),
            model: String::new(),
            base_url: String::new(),
            thinking: AgentThinking::Default,
            max_input_tokens: view.default_route.max_input_tokens,
            max_output_tokens: view.default_route.max_output_tokens,
            timeout_seconds: view.default_route.timeout_seconds,
            max_retries: view.default_route.max_retries,
            max_concurrency: view.default_route.max_concurrency,
            fallback_policy: AgentFallbackPolicy::FailClosed,
            fallback: None,
        }
    }

    fn runtime_policy() -> AgentRuntimePolicy {
        AgentRuntimePolicy {
            max_implementer_concurrency: 2,
            max_reviewer_concurrency: 3,
            default_timeout_seconds: 240,
            default_max_retries: 1,
            handoff_ttl_seconds: 900,
            no_progress_threshold_percent: 60,
            fallback_mode: AgentFallbackMode::PerRoleDeclared,
        }
    }

    fn supervisor_policy() -> AgentSupervisorPolicy {
        AgentSupervisorPolicy {
            triggers: AgentSupervisorTriggers {
                stage_transition: true,
                failed_attempts_threshold: Some(2),
                repair_threshold: Some(1),
                no_progress_percent: Some(75),
                no_progress_diagnose_after_checkpoints: 2,
                reviewer_blocked: true,
                risk_change: true,
                budget_warning_percent: 80,
                spec_ambiguity: true,
                provider_failure_threshold: Some(3),
                owner_message: true,
            },
            max_interventions_per_campaign: 4,
            intervention_mode: SupervisorInterventionMode::ProposalOnly,
            cooldown_seconds: 120,
            escalate_to_owner: true,
        }
    }

    #[tokio::test]
    async fn migration_seeds_roles_defaults_and_supervisor_policy() {
        let (path, db) = temp_db("factory-agent-roles-seed").await;
        let roles = db.agent_role_views().await.unwrap();
        assert_eq!(roles.len(), crate::agent_roles::SEEDED_ROLES.len());
        let mut slugs = roles
            .iter()
            .map(|view| view.role.as_str())
            .collect::<Vec<_>>();
        slugs.sort_unstable();
        let mut expected = crate::agent_roles::SEEDED_ROLES.to_vec();
        expected.sort_unstable();
        assert_eq!(slugs, expected);
        let reviewer = roles.iter().find(|view| view.role == "reviewer").unwrap();
        assert!(reviewer.definition.is_reviewer);
        assert!(reviewer.definition.read_only);
        assert!(reviewer.definition.requires_structured_output);
        assert!(reviewer.definition.requires_tool_calls);
        for legacy in [
            "semantic_reviewer",
            "reviewer_functional",
            "reviewer_architecture",
            "reviewer_code_quality",
            "reviewer_security",
            "reviewer_testing",
            "reviewer_operability",
            "supervisor",
        ] {
            assert!(!roles.iter().any(|view| view.role == legacy), "{legacy}");
        }
        for writer in ["implementer", "repairer"] {
            let view = roles.iter().find(|view| view.role == writer).unwrap();
            assert!(view.definition.writes_artifacts);
            assert!(!view.definition.read_only);
        }
        let supervisor = roles
            .iter()
            .find(|view| view.role == "operation_manager")
            .unwrap();
        assert!(supervisor.definition.is_supervisor);
        for view in &roles {
            assert_eq!(view.source, AgentConfigSource::SeededDefault);
            assert_eq!(
                view.field_sources.provider,
                crate::agent_roles::AgentValueSource::SeededDefault
            );
            assert_eq!(
                view.field_sources.tool_pack,
                crate::agent_roles::AgentValueSource::RoleDefinition
            );
            assert!(view.is_default);
            assert_eq!(view.revision, 1);
            assert_eq!(view.default_revision, 1);
            assert_eq!(view.effective_route, view.default_route);
            assert!(!view.executable);
            assert!(
                view.blockers.iter().any(|blocker| blocker.code
                    == crate::agent_roles::AgentRoleBlockerCode::RoleDisabled)
            );
        }
        assert_eq!(reviewer.effective_max_concurrency, 2);
        assert_eq!(reviewer.definition.default_tool_pack, ToolPack::Review);

        let runtime = db.agent_runtime_policy_view().await.unwrap();
        assert_eq!(runtime.source, AgentConfigSource::SeededDefault);
        assert_eq!(runtime.revision, 1);
        assert_eq!(
            runtime.effective_policy,
            AgentRuntimePolicy {
                max_implementer_concurrency: 1,
                max_reviewer_concurrency: 4,
                default_timeout_seconds: 300,
                default_max_retries: 2,
                handoff_ttl_seconds: 900,
                no_progress_threshold_percent: 70,
                fallback_mode: AgentFallbackMode::FailClosed,
            }
        );

        let supervisor = db.agent_supervisor_policy_view().await.unwrap();
        assert_eq!(supervisor.source, AgentConfigSource::SeededDefault);
        assert_eq!(
            supervisor.effective_policy,
            AgentSupervisorPolicy {
                triggers: AgentSupervisorTriggers {
                    stage_transition: true,
                    failed_attempts_threshold: Some(3),
                    repair_threshold: Some(2),
                    no_progress_percent: Some(80),
                    no_progress_diagnose_after_checkpoints: 2,
                    reviewer_blocked: true,
                    risk_change: true,
                    budget_warning_percent: 80,
                    spec_ambiguity: true,
                    provider_failure_threshold: Some(3),
                    owner_message: true,
                },
                max_interventions_per_campaign: 3,
                intervention_mode: SupervisorInterventionMode::ProposalOnly,
                cooldown_seconds: 300,
                escalate_to_owner: true,
            }
        );
        assert_eq!(supervisor.route.role, "operation_manager");
        assert!(supervisor.route.definition.is_supervisor);

        let capabilities = db.agent_model_capabilities().await.unwrap();
        assert!(capabilities.is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn target_model_is_unverified_until_a_real_probe_records_evidence() {
        let (path, db) = temp_db("factory-agent-roles-capability-probe").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        let triage = db.agent_role_view("triage").await.unwrap();
        let route = enabled_route(&triage);
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnverified(_))
        ));
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Unverified
        );
        assert!(!cap.verification_complete());

        let authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let passed = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &authorization.authorization_id,
                &lease,
                &probe_outcome(AgentCapabilityProbeStatus::Passed),
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(passed.status, AgentCapabilityProbeStatus::Passed);
        assert!(passed.applied);
        assert_eq!(passed.calls, 2);
        assert_eq!(passed.input_tokens, 20);
        assert_eq!(passed.cost_micros, 9);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Verified
        );
        assert_eq!(cap.verification_source, "CORE_CAPABILITY_PROBE");
        assert_eq!(
            cap.evidence_ref,
            format!("capability-probe:{}", passed.probe_id)
        );
        assert_eq!(cap.verified_at, passed.completed_at);
        assert_eq!(cap.last_probe_id.as_deref(), Some(passed.probe_id.as_str()));

        let updated = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap();
        assert!(updated.executable, "{:?}", updated.blockers);

        let failed_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let failed_lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let failed = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &failed_authorization.authorization_id,
                &failed_lease,
                &probe_outcome(AgentCapabilityProbeStatus::Failed),
                "owner",
            )
            .await
            .unwrap();
        assert_eq!(failed.status, AgentCapabilityProbeStatus::Failed);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Failed
        );
        assert!(!cap.verification_complete());
        assert!(!cap.verified_supports_structured_output);
        assert!(!cap.verified_supports_tool_calls);
        let view = db.agent_role_view("triage").await.unwrap();
        assert!(!view.executable);
        assert!(view.blockers.iter().any(|blocker| {
            blocker.code == crate::agent_roles::AgentRoleBlockerCode::RoleCapabilityFailed
        }));

        let probes = db.agent_capability_probes().await.unwrap();
        assert_eq!(probes.len(), 2);
        assert!(
            probes
                .iter()
                .any(|probe| probe.status == AgentCapabilityProbeStatus::Passed)
        );
        assert!(
            probes
                .iter()
                .any(|probe| probe.status == AgentCapabilityProbeStatus::Failed)
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn probe_leases_are_single_flight_and_old_outcomes_never_regress() {
        use std::sync::Arc;
        let (path, db) = temp_db("factory-agent-roles-probe-order").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        let db = Arc::new(db);
        let first = {
            let db = Arc::clone(&db);
            tokio::spawn(async move {
                db.acquire_agent_capability_probe_lease(
                    "opencode-go",
                    "deepseek-v4.1-flash",
                    "owner",
                    crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
                )
                .await
            })
        };
        let second = {
            let db = Arc::clone(&db);
            tokio::spawn(async move {
                db.acquire_agent_capability_probe_lease(
                    "opencode-go",
                    "deepseek-v4.1-flash",
                    "owner",
                    crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
                )
                .await
            })
        };
        let first = first.await.unwrap();
        let second = second.await.unwrap();
        assert!(first.is_ok() ^ second.is_ok());
        let lease = first.or(second).unwrap();
        assert!(
            db.release_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                &lease,
                "owner"
            )
            .await
            .unwrap()
        );

        let authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut newer = probe_outcome(AgentCapabilityProbeStatus::Passed);
        newer.completed_at = "2026-11-25T00:00:05Z".into();
        let newer = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &authorization.authorization_id,
                &lease,
                &newer,
                "owner",
            )
            .await
            .unwrap();
        assert!(newer.applied);

        let old_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let old_lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut older = probe_outcome(AgentCapabilityProbeStatus::Failed);
        older.completed_at = "2026-11-25T00:00:04Z".into();
        let older = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &old_authorization.authorization_id,
                &old_lease,
                &older,
                "owner",
            )
            .await
            .unwrap();
        assert!(!older.applied);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Verified
        );
        assert_eq!(cap.last_probe_id.as_deref(), Some(newer.probe_id.as_str()));

        let repeat_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let repeat_lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut repeat = probe_outcome(AgentCapabilityProbeStatus::Passed);
        repeat.completed_at = "2026-11-25T00:00:05Z".into();
        let repeat = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &repeat_authorization.authorization_id,
                &repeat_lease,
                &repeat,
                "owner",
            )
            .await
            .unwrap();
        assert!(repeat.applied);
        let probes = db.agent_capability_probes().await.unwrap();
        assert_eq!(probes.len(), 3);
        assert_eq!(probes.iter().filter(|probe| probe.applied).count(), 2);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn legacy_verification_is_unverified_until_a_v2_probe_applies() {
        let (path, db) = temp_db("factory-agent-roles-legacy-verified").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        sqlx::query::query(
            "UPDATE agent_model_capabilities
             SET verified_supports_structured_output=1,
                 verified_supports_tool_calls=1,
                 verified_at='2026-11-25T00:00:00Z',
                 verification_source='LEGACY',
                 evidence_ref='legacy-evidence',
                 verification_applied_at=''
             WHERE provider='opencode-go' AND model='deepseek-v4.1-flash'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let legacy = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            legacy.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Unverified
        );
        assert!(!legacy.verified_supports_structured_output);
        assert!(!legacy.verified_supports_tool_calls);
        assert!(legacy.verified_at.is_empty());
        assert!(legacy.evidence_ref.is_empty());

        verify_target(&db).await;
        let verified = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            verified.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Verified
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn probe_application_requires_known_usage_limits_and_applied_evidence() {
        let (path, db) = temp_db("factory-agent-roles-probe-application").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;

        let authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut unknown_usage = probe_outcome(AgentCapabilityProbeStatus::Passed);
        unknown_usage.usage_known = false;
        let unknown_usage = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &authorization.authorization_id,
                &lease,
                &unknown_usage,
                "owner",
            )
            .await
            .unwrap();
        assert!(!unknown_usage.applied);
        assert!(!unknown_usage.usage_known);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Unverified
        );

        let narrow = db
            .authorize_agent_capability_probe(crate::db::NewCapabilityProbeAuthorization {
                provider: "opencode-go",
                model: "deepseek-v4.1-flash",
                actor: "owner",
                max_calls: 1,
                max_input_tokens: 8192,
                max_output_tokens: 512,
                max_cost_micros: 1000,
                ttl_secs: 300,
            })
            .await
            .unwrap();
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let over_limit = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &narrow.authorization_id,
                &lease,
                &probe_outcome(AgentCapabilityProbeStatus::Passed),
                "owner",
            )
            .await
            .unwrap();
        assert!(!over_limit.applied);

        let expired_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut expired = probe_outcome(AgentCapabilityProbeStatus::Failed);
        expired.completed_at = "2099-01-01T00:00:00Z".into();
        let expired = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &expired_authorization.authorization_id,
                &lease,
                &expired,
                "owner",
            )
            .await
            .unwrap();
        assert!(!expired.applied);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Unverified
        );
        assert_eq!(
            cap.last_probe_id.as_deref(),
            Some(expired.probe_id.as_str())
        );

        let failed_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut failed = probe_outcome(AgentCapabilityProbeStatus::Failed);
        failed.completed_at = "2026-11-25T00:00:06Z".into();
        let failed = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &failed_authorization.authorization_id,
                &lease,
                &failed,
                "owner",
            )
            .await
            .unwrap();
        assert!(failed.applied);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Failed
        );

        let backlog_authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let mut backlog = probe_outcome(AgentCapabilityProbeStatus::Passed);
        backlog.completed_at = "2026-11-25T00:00:04Z".into();
        let backlog = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &backlog_authorization.authorization_id,
                &lease,
                &backlog,
                "owner",
            )
            .await
            .unwrap();
        assert!(!backlog.applied);
        let cap = db
            .agent_model_capabilities()
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.provider == "opencode-go" && entry.model == "deepseek-v4.1-flash")
            .unwrap();
        assert_eq!(
            cap.verification_state,
            crate::agent_roles::AgentCapabilityVerificationState::Failed
        );
        assert!(!cap.verified_supports_structured_output);
        assert!(!cap.verified_supports_tool_calls);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn probe_authorization_actor_and_terminal_state_are_enforced() {
        let (path, db) = temp_db("factory-agent-roles-probe-authorization").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        let authorization =
            issue_probe_authorization(&db, "opencode-go", "deepseek-v4.1-flash").await;
        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let crossed = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &authorization.authorization_id,
                &lease,
                &probe_outcome(AgentCapabilityProbeStatus::Passed),
                "other-actor",
            )
            .await
            .unwrap_err();
        assert!(matches!(
            crossed,
            Error::AgentRole(AgentRoleError::CapabilityProbeUnavailable(_))
        ));
        assert!(
            !db.revoke_agent_capability_probe_authorization(
                &authorization.authorization_id,
                "other-actor"
            )
            .await
            .unwrap()
        );
        assert!(
            !db.release_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                &lease,
                "other-actor"
            )
            .await
            .unwrap()
        );
        assert!(
            db.release_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                &lease,
                "owner"
            )
            .await
            .unwrap()
        );

        let lease = db
            .acquire_agent_capability_probe_lease(
                "opencode-go",
                "deepseek-v4.1-flash",
                "owner",
                crate::agent_capability_probe::PROBE_LEASE_TTL_SECS,
            )
            .await
            .unwrap();
        let consumed = db
            .record_agent_capability_probe(
                "opencode-go",
                "deepseek-v4.1-flash",
                &authorization.authorization_id,
                &lease,
                &probe_outcome(AgentCapabilityProbeStatus::Passed),
                "owner",
            )
            .await
            .unwrap();
        assert!(consumed.applied);

        let delete = sqlx::query::query(
            "DELETE FROM agent_capability_probe_authorizations WHERE authorization_id=?1",
        )
        .bind(&authorization.authorization_id)
        .execute(&db.pool)
        .await;
        assert!(delete.is_err());
        let regression = sqlx::query::query(
            "UPDATE agent_capability_probe_authorizations SET state='ISSUED'
             WHERE authorization_id=?1",
        )
        .bind(&authorization.authorization_id)
        .execute(&db.pool)
        .await;
        assert!(regression.is_err());
        let usage_mutation = sqlx::query::query(
            "UPDATE agent_capability_probe_authorizations SET calls=99
             WHERE authorization_id=?1",
        )
        .bind(&authorization.authorization_id)
        .execute(&db.pool)
        .await;
        assert!(usage_mutation.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn role_revisions_explicit_default_and_reset_are_audited() {
        let (path, db) = temp_db("factory-agent-roles-revisions").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        verify_target(&db).await;
        let initial = db.agent_role_view("reviewer").await.unwrap();
        let route = enabled_route(&initial);

        let updated = db
            .update_agent_role_route("reviewer", 1, &route, "owner")
            .await
            .unwrap();
        assert_eq!(updated.revision, 2);
        assert_eq!(updated.source, AgentConfigSource::Explicit);
        assert!(!updated.is_default);
        assert!(updated.executable, "{:?}", updated.blockers);
        assert_eq!(updated.effective_route.provider, "opencode-go");
        let current_updated_at = updated.current_updated_at.clone();

        let stale = db
            .update_agent_role_route("reviewer", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            stale,
            Error::Conflict("agent role revision is stale")
        ));

        let default = disabled_route(&initial);
        let defaulted = db
            .update_agent_role_default("reviewer", 1, &default, "owner")
            .await
            .unwrap();
        assert_eq!(defaulted.revision, 2);
        assert_eq!(defaulted.default_revision, 3);
        assert_eq!(defaulted.source, AgentConfigSource::Explicit);
        assert!(defaulted.executable);
        assert_eq!(defaulted.current_updated_at, current_updated_at);

        let reset = db
            .reset_agent_role_route("reviewer", "owner")
            .await
            .unwrap();
        assert_eq!(reset.revision, 3);
        assert_eq!(reset.source, AgentConfigSource::Default);
        assert!(reset.is_default);
        assert!(!reset.executable);
        assert!(reset.effective_route.provider.is_empty());

        let defaulted_again = db
            .update_agent_role_default("reviewer", 3, &route, "owner")
            .await
            .unwrap();
        assert_eq!(defaulted_again.revision, 4);
        assert_eq!(defaulted_again.default_revision, 4);
        assert_eq!(defaulted_again.source, AgentConfigSource::Default);
        assert!(defaulted_again.executable);

        let audit = db.agent_role_audit("reviewer").await.unwrap();
        for action in [
            "role_route_updated",
            "role_default_updated",
            "role_route_reset",
        ] {
            assert!(audit.iter().any(|entry| entry.action == action), "{action}");
        }
        assert!(audit.iter().all(|entry| entry.actor == "owner"));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn role_validation_fails_closed_on_provider_model_and_capability() {
        let (path, db) = temp_db("factory-agent-roles-validation").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        verify_target(&db).await;

        let triage = db.agent_role_view("triage").await.unwrap();
        let mut route = enabled_route(&triage);
        route.provider = "missing-provider".into();
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::ProviderNotConfigured(_))
        ));

        let mut route = enabled_route(&triage);
        route.model = "not-advertised".into();
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnsupported(_))
        ));

        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "mystery-model",
        )
        .await;
        let triage = db.agent_role_view("triage").await.unwrap();
        let mut route = enabled_route(&triage);
        route.model = "mystery-model".into();
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnverified(_))
        ));

        // The opencode connection has a declared but unverified capability row.
        configure_provider(
            &db,
            "opencode",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        let triage = db.agent_role_view("triage").await.unwrap();
        let mut route = enabled_route(&triage);
        route.provider = "opencode".into();
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnverified(_))
        ));
        let Error::AgentRole(error) = error else {
            panic!("expected agent role error");
        };
        assert_eq!(error.code(), "ROLE_CAPABILITY_UNVERIFIED");

        sqlx::query::query(
            "INSERT INTO agent_model_capabilities
             (provider,model,declared_supports_structured_output,declared_supports_tool_calls,
              declared_max_context_tokens,declared_max_output_tokens,declaration_source,
              verified_supports_structured_output,verified_supports_tool_calls,
              verified_at,verification_source,evidence_ref,verification_applied_at,updated_at)
             VALUES ('opencode-go','text-only',0,1,128000,32768,'TEST',0,1,
                     '2026-11-25T00:00:01Z','CORE_CAPABILITY_PROBE',
                     'capability-probe:text-only-probe','2026-11-25T00:00:01Z',
                     '2026-11-25T00:00:01Z')",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES ('text-only-probe','opencode-go','text-only','auth-test',?1,'PARTIAL',
                     0,1,2,20,10,9,1,?2,'structured=FAILED;tools=PASSED','owner',1,
                     '2026-11-25T00:00:00Z','2026-11-25T00:00:01Z')",
        )
        .bind("a".repeat(64))
        .bind("b".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();
        configure_provider(&db, "opencode-go", "openai-chat-completions", "text-only").await;
        let triage = db.agent_role_view("triage").await.unwrap();
        let mut route = enabled_route(&triage);
        route.model = "text-only".into();
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnsupported(_))
        ));

        let mut route = enabled_route(&triage);
        route.max_output_tokens = 40_000;
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::CapabilityUnsupported(_))
        ));
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn disabled_provider_is_rejected_for_an_enabled_route() {
        let (path, db) = temp_db("factory-agent-roles-disabled-provider").await;
        let mut settings = ProviderSettingsWrite {
            provider: "opencode-go".into(),
            kind: "openai-chat-completions".into(),
            model: "deepseek-v4.1-flash".into(),
            base_url: "https://provider.example/v1".into(),
            auth_mode: "api_key".into(),
            credential_secret: "ciphertext".into(),
            credential_fingerprint: "fingerprint".into(),
            enabled: false,
            is_default: true,
            max_turns: 4,
            max_input_tokens: 100_000,
            max_output_tokens: 32_768,
            max_cost_micros: 500_000,
            input_micros_per_million: 1000,
            output_micros_per_million: 2000,
        };
        db.save_provider_settings(&settings, "test-operator")
            .await
            .unwrap();
        let triage = db.agent_role_view("triage").await.unwrap();
        let route = enabled_route(&triage);
        let error = db
            .update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::ProviderDisabled(_))
        ));

        settings.enabled = true;
        db.save_provider_settings(&settings, "test-operator")
            .await
            .unwrap();
        verify_target(&db).await;
        db.update_agent_role_route("triage", 1, &route, "owner")
            .await
            .unwrap();
        let view = db.agent_role_view("triage").await.unwrap();
        assert!(view.executable, "{:?}", view.blockers);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn fallback_requires_global_permission_and_an_available_route() {
        let (path, db) = temp_db("factory-agent-roles-fallback").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        configure_provider(&db, "codex", "codex-app-server", "gpt-6-luna").await;
        verify_target(&db).await;
        verify_model(&db, "codex", "gpt-6-luna").await;
        let reviewer = db.agent_role_view("reviewer").await.unwrap();
        let mut route = enabled_route(&reviewer);
        route.fallback_policy = AgentFallbackPolicy::DeclaredRoute;
        route.fallback = Some(AgentFallbackRoute {
            provider: "codex".into(),
            model: "gpt-6-luna".into(),
            thinking: AgentThinking::Default,
        });

        let denied = db
            .update_agent_role_route("reviewer", 1, &route, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            denied,
            Error::AgentRole(AgentRoleError::FallbackNotPermitted)
        ));

        db.update_agent_runtime_policy(1, &runtime_policy(), "owner")
            .await
            .unwrap();
        let updated = db
            .update_agent_role_route("reviewer", 1, &route, "owner")
            .await
            .unwrap();
        assert!(updated.executable, "{:?}", updated.blockers);
        assert_eq!(
            updated.effective_route.fallback.as_ref().unwrap().provider,
            "codex"
        );
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn runtime_policy_revisions_defaults_reset_and_audit() {
        let (path, db) = temp_db("factory-agent-roles-runtime-policy").await;
        let initial = db.agent_runtime_policy_view().await.unwrap();
        let policy = runtime_policy();
        let updated = db
            .update_agent_runtime_policy(1, &policy, "owner")
            .await
            .unwrap();
        assert_eq!(updated.revision, 2);
        assert_eq!(updated.source, AgentConfigSource::Explicit);
        assert_eq!(updated.effective_policy, policy);
        let current_updated_at = updated.current_updated_at.clone();

        let stale = db
            .update_agent_runtime_policy(1, &policy, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            stale,
            Error::Conflict("agent runtime policy revision is stale")
        ));

        let mut next_default = policy.clone();
        next_default.max_reviewer_concurrency = 5;
        let defaulted = db
            .update_agent_runtime_policy_default(1, &next_default, "owner")
            .await
            .unwrap();
        assert_eq!(defaulted.revision, 2);
        assert_eq!(defaulted.default_revision, 3);
        assert_eq!(defaulted.effective_policy, policy);
        assert_eq!(defaulted.default_policy.max_reviewer_concurrency, 5);
        assert_eq!(defaulted.current_updated_at, current_updated_at);

        let reset = db.reset_agent_runtime_policy("owner").await.unwrap();
        assert_eq!(reset.revision, 3);
        assert_eq!(reset.source, AgentConfigSource::Default);
        assert_eq!(reset.effective_policy, next_default);

        let mut invalid = initial.effective_policy.clone();
        invalid.no_progress_threshold_percent = 0;
        let error = db
            .update_agent_runtime_policy(reset.revision, &invalid, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::Invalid(_))
        ));

        let audit = db.agent_runtime_policy_audit().await.unwrap();
        for action in ["policy_updated", "policy_default_updated", "policy_reset"] {
            assert!(audit.iter().any(|entry| entry.action == action), "{action}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn supervisor_policy_requires_an_executable_route_and_valid_bounds() {
        let (path, db) = temp_db("factory-agent-roles-supervisor-policy").await;
        let policy = supervisor_policy();
        let denied = db
            .update_agent_supervisor_policy(1, &policy, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            denied,
            Error::AgentRole(AgentRoleError::SupervisorRouteNotExecutable)
        ));

        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        verify_target(&db).await;
        let route_view = db.agent_role_view("operation_manager").await.unwrap();
        let route = enabled_route(&route_view);
        db.update_agent_role_route("operation_manager", 1, &route, "owner")
            .await
            .unwrap();

        let updated = db
            .update_agent_supervisor_policy(1, &policy, "owner")
            .await
            .unwrap();
        assert_eq!(updated.revision, 2);
        assert_eq!(updated.source, AgentConfigSource::Explicit);
        assert!(updated.route.executable);

        let mut invalid = policy.clone();
        invalid.max_interventions_per_campaign = 0;
        let error = db
            .update_agent_supervisor_policy(2, &invalid, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::Invalid(_))
        ));

        let mut invalid = policy.clone();
        invalid.triggers = AgentSupervisorTriggers {
            stage_transition: false,
            failed_attempts_threshold: None,
            repair_threshold: None,
            no_progress_percent: None,
            no_progress_diagnose_after_checkpoints: 2,
            reviewer_blocked: false,
            risk_change: false,
            budget_warning_percent: 0,
            spec_ambiguity: false,
            provider_failure_threshold: None,
            owner_message: false,
        };
        let error = db
            .update_agent_supervisor_policy(2, &invalid, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::Invalid(_))
        ));

        let mut invalid = policy.clone();
        invalid.intervention_mode = SupervisorInterventionMode::ProposalWithBoundedPause;
        invalid.cooldown_seconds = 0;
        let error = db
            .update_agent_supervisor_policy(2, &invalid, "owner")
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::AgentRole(AgentRoleError::Invalid(_))
        ));

        let mut next_default = policy;
        next_default.max_interventions_per_campaign = 5;
        let defaulted = db
            .update_agent_supervisor_policy_default(1, &next_default, "owner")
            .await
            .unwrap();
        assert_eq!(defaulted.revision, 2);
        assert_eq!(defaulted.default_revision, 3);
        let reset = db.reset_agent_supervisor_policy("owner").await.unwrap();
        assert_eq!(reset.revision, 3);
        assert_eq!(reset.source, AgentConfigSource::Default);
        assert_eq!(reset.effective_policy.max_interventions_per_campaign, 5);

        let audit = db.agent_supervisor_policy_audit().await.unwrap();
        for action in ["policy_updated", "policy_default_updated", "policy_reset"] {
            assert!(audit.iter().any(|entry| entry.action == action), "{action}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn effective_limits_are_visible_and_strictest_wins() {
        let (path, db) = temp_db("factory-agent-roles-effective-limits").await;
        configure_provider(
            &db,
            "opencode-go",
            "openai-chat-completions",
            "deepseek-v4.1-flash",
        )
        .await;
        verify_target(&db).await;
        let mut policy = runtime_policy();
        policy.max_reviewer_concurrency = 1;
        db.update_agent_runtime_policy(1, &policy, "owner")
            .await
            .unwrap();

        let initial = db.agent_role_view("reviewer").await.unwrap();
        let mut route = enabled_route(&initial);
        route.max_concurrency = 8;
        let updated = db
            .update_agent_role_route("reviewer", 1, &route, "owner")
            .await
            .unwrap();
        assert_eq!(updated.configured_route.max_concurrency, 8);
        assert_eq!(updated.effective_route.max_concurrency, 1);
        assert_eq!(
            updated.field_sources.max_concurrency,
            crate::agent_roles::AgentValueSource::PolicyCeiling
        );
        assert_eq!(
            updated.field_sources.provider,
            crate::agent_roles::AgentValueSource::Explicit
        );

        sqlx::query::query(
            "UPDATE agent_model_capabilities SET declared_max_output_tokens=16384
             WHERE provider='opencode-go' AND model='deepseek-v4.1-flash'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let capped = db.agent_role_view("reviewer").await.unwrap();
        assert_eq!(capped.configured_route.max_output_tokens, 32_768);
        assert_eq!(capped.effective_route.max_output_tokens, 16_384);
        assert_eq!(
            capped.field_sources.max_output_tokens,
            crate::agent_roles::AgentValueSource::ModelCapability
        );
        assert!(capped.executable, "{:?}", capped.blockers);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn immutable_revisions_and_audit_reject_direct_mutation() {
        let (path, db) = temp_db("factory-agent-roles-immutable").await;
        configure_provider(&db, "opencode-go", "opencode", "deepseek-v4.1-flash").await;
        verify_target(&db).await;
        let update = sqlx::query::query(
            "UPDATE agent_role_route_revisions SET model='mutated' WHERE role='lead' AND revision=1",
        )
        .execute(&db.pool)
        .await;
        assert!(update.is_err());

        let definition_update = sqlx::query::query(
            "UPDATE agent_role_definitions SET display_name='mutated' WHERE role='lead'",
        )
        .execute(&db.pool)
        .await;
        assert!(definition_update.is_err());
        let definition_delete =
            sqlx::query::query("DELETE FROM agent_role_definitions WHERE role='lead'")
                .execute(&db.pool)
                .await;
        assert!(definition_delete.is_err());

        let delete =
            sqlx::query::query("DELETE FROM agent_runtime_policy_revisions WHERE revision=1")
                .execute(&db.pool)
                .await;
        assert!(delete.is_err());

        db.reset_agent_runtime_policy("owner").await.unwrap();
        let audit_update = sqlx::query::query("UPDATE agent_config_audit SET detail='mutated'")
            .execute(&db.pool)
            .await;
        assert!(audit_update.is_err());

        let probe_update = sqlx::query::query(
            "UPDATE agent_capability_probes SET detail='mutated' WHERE provider='opencode-go'",
        )
        .execute(&db.pool)
        .await;
        assert!(probe_update.is_err());
        let probe_delete =
            sqlx::query::query("DELETE FROM agent_capability_probes WHERE provider='opencode-go'")
                .execute(&db.pool)
                .await;
        assert!(probe_delete.is_err());

        let inconsistent = sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES ('bad','opencode-go','deepseek-v4.1-flash','auth',?1,'PASSED',
                     1,0,2,10,5,1,1,?2,'bad','owner',1,
                     '2026-11-25T00:00:00Z','2026-11-25T00:00:01Z')",
        )
        .bind("a".repeat(64))
        .bind("b".repeat(64))
        .execute(&db.pool)
        .await;
        assert!(inconsistent.is_err());

        let bad_digest = sqlx::query::query(
            "INSERT INTO agent_capability_probes
             (probe_id,provider,model,authorization_id,request_digest,status,
              structured_output_passed,tool_calls_passed,calls,input_tokens,
              output_tokens,cost_micros,usage_known,response_digest,detail,actor,
              applied,started_at,completed_at)
             VALUES ('bad2','opencode-go','deepseek-v4.1-flash','auth',?1,'PASSED',
                     1,1,2,10,5,1,1,?2,'bad','owner',1,
                     '2026-11-25T00:00:00Z','2026-11-25T00:00:01Z')",
        )
        .bind("a".repeat(64))
        .bind("z".repeat(64))
        .execute(&db.pool)
        .await;
        assert!(bad_digest.is_err());
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn upgrade_migrates_legacy_roles_routes_sessions_and_capabilities() {
        use sqlx_sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let repo_migrations =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrations");
        let subset =
            std::env::temp_dir().join(format!("factory-sa3-roles-0114-{}", Uuid::new_v4()));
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
        let path = temp_path("factory-agent-roles-upgrade");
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
        let now = "2026-12-23T00:00:00Z";
        sqlx::query::query("DROP TRIGGER agent_role_route_revisions_immutable_update")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query::query(
            "UPDATE agent_role_route_revisions
             SET enabled=1, provider='opencode-go', model='deepseek-v4.1-flash'
             WHERE role='semantic_reviewer' AND revision=1",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "UPDATE agent_role_route_revisions
             SET enabled=1, provider='codex', model='gpt-6-luna'
             WHERE role='reviewer_security' AND revision=1",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "UPDATE agent_role_route_revisions
             SET enabled=1, provider='opencode-go', model='deepseek-v4.1-flash'
             WHERE role='supervisor' AND revision=1",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agent_principals(identity_id,role,principal_id,created_by,created_at)
             VALUES ('sec-id','reviewer_security','sec-principal','fixture',?1),
                    ('om-id','supervisor','om-principal','fixture',?1)",
        )
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO agent_sessions
             (session_id,campaign_id,operation_id,role,identity_id,principal_id,
              role_definition_revision,route_revision,tool_pack,state,provider,model,
              created_at,updated_at)
             VALUES ('session-sec','campaign-1','op-1','reviewer_security','sec-id',
                     'sec-principal',1,1,'REVIEW','ACTIVE','codex','gpt-6-luna',?1,?1),
                    ('session-om','campaign-1','op-1','supervisor','om-id',
                     'om-principal',1,1,'SUPERVISION','ACTIVE','opencode-go',
                     'deepseek-v4.1-flash',?1,?1)",
        )
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        let db = Database::open(&path).await.unwrap();
        let roles = db.agent_role_views().await.unwrap();
        assert_eq!(roles.len(), 10);
        for legacy in [
            "semantic_reviewer",
            "reviewer_functional",
            "reviewer_architecture",
            "reviewer_code_quality",
            "reviewer_security",
            "reviewer_testing",
            "reviewer_operability",
            "supervisor",
        ] {
            assert!(!roles.iter().any(|view| view.role == legacy), "{legacy}");
        }
        let reviewer = db.agent_role_view("reviewer").await.unwrap();
        assert_eq!(reviewer.configured_route.provider, "opencode-go");
        assert_eq!(reviewer.configured_route.model, "deepseek-v4.1-flash");
        let operation_manager = db.agent_role_view("operation_manager").await.unwrap();
        assert_eq!(operation_manager.configured_route.provider, "opencode-go");
        assert!(operation_manager.definition.is_supervisor);
        let overrides = db.agent_reviewer_route_overrides().await.unwrap();
        let security = overrides
            .get(&crate::agent_roles::ReviewerSpecialization::Security)
            .unwrap();
        assert_eq!(security.provider, "codex");
        assert_eq!(security.model, "gpt-6-luna");

        let sessions: Vec<(String, String, String, String)> = sqlx::query_as::query_as(
            "SELECT session_id,role,reviewer_specialization,reviewer_mode
             FROM agent_sessions ORDER BY session_id",
        )
        .fetch_all(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            sessions,
            vec![
                (
                    "session-om".into(),
                    "operation_manager".into(),
                    String::new(),
                    String::new()
                ),
                (
                    "session-sec".into(),
                    "reviewer".into(),
                    "security".into(),
                    "INDEPENDENT".into()
                ),
            ]
        );
        let capabilities = db.agent_model_capabilities().await.unwrap();
        assert!(capabilities.is_empty());
        assert!(db.agent_supervisor_policy_view().await.is_ok());
        db.close().await;
        let _ = std::fs::remove_dir_all(subset);
        let _ = std::fs::remove_file(path);
    }
}
