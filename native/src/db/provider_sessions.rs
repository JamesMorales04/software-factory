//! Durable provider-session intent and terminal accounting.
//!
//! Intent is recorded before any external provider effect. Terminal evidence is
//! explicit; a disconnect or cleanup request is never treated as proof of stop.

use super::*;

use crate::execution_policy::{
    InferenceRole, ReserveInferenceInput, UsdMicros, check_model_call_technical_ceilings,
};
use crate::inference_ledger::MarkInferenceDispatchedInput;
use chrono::Utc;
use sqlx::connection::Connection;
use sqlx::transaction::Transaction;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

type IntentContext = (
    String,
    i64,
    i64,
    String,
    String,
    String,
    String,
    String,
    i64,
);
type TerminalRow = (String, String, i64, String, String, String, String, String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewProviderIntent {
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub provider: String,
    pub model: String,
    pub provider_mode: String,
    #[serde(default)]
    pub provider_directory: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderTerminal {
    pub session_record_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub state: String,
    #[serde(default)]
    pub provider_session_id: String,
    #[serde(default)]
    pub turn_id: String,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub cost_micros: u64,
    #[serde(default)]
    pub usage_known: bool,
    #[serde(default)]
    pub cleanup_receipt: String,
    #[serde(default)]
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTurnAuthorization {
    pub reservation_id: String,
    pub session_record_id: String,
    pub attempt_id: String,
    pub generation: i64,
    pub provider: String,
    pub model: String,
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_total_tokens: u64,
    pub max_cost_micros: u64,
    pub request_sha256: String,
    pub expires_at_ms: i64,
    #[serde(default = "default_max_requests")]
    pub max_requests: u32,
    #[serde(default)]
    pub requests_bound: u32,
}

fn default_max_requests() -> u32 {
    0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTurnUsage {
    pub reservation_id: String,
    pub worker_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTurnBindingInput {
    pub reservation_id: String,
    pub session_record_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub request_sha256: String,
    pub model: String,
    pub path: String,
    pub body_bytes: u64,
    #[serde(default)]
    pub sequence: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTurnBinding {
    pub reservation_id: String,
    pub request_sha256: String,
    pub bound_at: String,
    #[serde(default)]
    pub sequence: u32,
    #[serde(default)]
    pub requests_bound: u32,
    #[serde(default = "default_max_requests")]
    pub max_requests: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderTurnReservationRecord {
    pub reservation_id: String,
    pub session_record_id: String,
    pub attempt_id: String,
    pub generation: i64,
    pub provider: String,
    pub model: String,
    pub state: String,
    pub actual_request_sha256: String,
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_total_tokens: u64,
    pub max_cost_micros: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
    pub error: String,
    pub expires_at_ms: i64,
    pub max_requests: u32,
    pub requests_bound: u32,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSessionRecord {
    pub session_record_id: String,
    pub attempt_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub provider: String,
    pub model: String,
    pub provider_mode: String,
    pub state: String,
    pub provider_session_id: String,
    pub provider_directory: String,
    pub turn_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
    pub cleanup_receipt: String,
    pub error: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Database {
    pub async fn authorize_provider_turn(
        &self,
        session_record_id: &str,
        worker_id: &str,
        generation: i64,
        requested_output_tokens: u64,
        request_sha256: &str,
        max_requests: u32,
    ) -> Result<ProviderTurnAuthorization, Error> {
        if request_sha256.len() != 64
            || !request_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(Error::Invalid("provider turn request"));
        }
        // requested_output_tokens == 0 and max_requests == 0 mean "provider
        // default / uncapped". They are telemetry decisions, not productivity
        // authority. Core still binds the exact request, model and session.
        let requested_output_tokens = requested_output_tokens.max(1);
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        use sqlx::row::Row;
        let now_ms = Utc::now().timestamp_millis();
        let session = sqlx::query::query(
            "SELECT attempt_id,worker_id,generation,state,provider,model
             FROM provider_sessions WHERE session_record_id=?1",
        )
        .bind(session_record_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(session) = session else {
            return Err(Error::NotFound);
        };
        let attempt_id: String = session.try_get("attempt_id")?;
        let session_worker: String = session.try_get("worker_id")?;
        let session_generation: i64 = session.try_get("generation")?;
        let state: String = session.try_get("state")?;
        let provider: String = session.try_get("provider")?;
        let model: String = session.try_get("model")?;
        if session_worker != worker_id || session_generation != generation || state != "ACTIVE" {
            return Err(Error::Forbidden(
                "provider turn is not authorized by the active session".into(),
            ));
        }
        let lease = sqlx::query::query(
            "SELECT l.worker_id,l.generation,l.expires_at_ms,a.status,c.status AS campaign_status,
                    r.campaign_id,ca.schema_version,ca.max_input_tokens,ca.max_output_tokens,
                    ca.max_cost_micros,ca.deadline_secs
             FROM attempts a JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             JOIN campaign_authorizations ca ON ca.campaign_id=c.id
             LEFT JOIN worker_leases l ON l.attempt_id=a.id
             WHERE a.id=?1",
        )
        .bind(&attempt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(lease) = lease else {
            return Err(Error::Forbidden(
                "provider turn has no current lease".into(),
            ));
        };
        let lease_worker: Option<String> = lease.try_get("worker_id")?;
        let lease_generation: Option<i64> = lease.try_get("generation")?;
        let lease_expiry: Option<i64> = lease.try_get("expires_at_ms")?;
        let attempt_status: String = lease.try_get("status")?;
        let campaign_status: String = lease.try_get("campaign_status")?;
        if lease_worker.as_deref() != Some(worker_id)
            || lease_generation != Some(generation)
            || lease_expiry.is_none_or(|expiry| expiry <= now_ms)
            || attempt_status != "LEASED"
            || campaign_status != "AUTHORIZED"
        {
            return Err(Error::Forbidden(
                "provider turn is not authorized by the current lease".into(),
            ));
        }
        let campaign_id: String = lease.try_get("campaign_id")?;
        let authorization_version: i64 = lease.try_get("schema_version")?;
        // Subscription eligibility precedes historical monetary requirements.
        // Keep V2's durable blocking hold so a refused turn cannot churn
        // through repeated assignments. No monetary reservation is created.
        if let Err(error) =
            super::inference_ledger::require_enabled_subscription_funding_for_route_in_tx(
                &mut transaction,
                &campaign_id,
                &provider,
                &model,
            )
            .await
        {
            if authorization_version == 2 && matches!(error, Error::SubscriptionFunding(_)) {
                super::lead::record_blocking_progress_hold_in_tx(
                    &mut transaction,
                    &attempt_id,
                    "BLOCKED",
                    &error.to_string(),
                )
                .await?;
                transaction.commit().await?;
            }
            return Err(error);
        }
        super::inference_ledger::require_subscription_route_in_tx(
            &mut transaction,
            &campaign_id,
            &provider,
            &model,
        )
        .await?;
        // An expired, unbound turn has provably produced no egress request.
        // Release its shared-ledger hold before reclaiming the legacy row; a
        // linked hold that is already ambiguous refuses new turns instead.
        let expired_unbound: Vec<(String, String)> = sqlx::query_as::query_as(
            "SELECT reservation_id,ledger_reservation_id FROM provider_turn_reservations
             WHERE state='RESERVED' AND requests_bound=0 AND expires_at_ms<=?1
               AND ledger_reservation_id IS NOT NULL",
        )
        .bind(now_ms)
        .fetch_all(&mut *transaction)
        .await?;
        for (reservation_id, ledger_reservation_id) in expired_unbound {
            super::inference_ledger::release_inference_in_tx(
                &mut transaction,
                &ledger_reservation_id,
                "core:provider_turn",
                &format!("provider_turn:{reservation_id}:expired_unbound"),
                now_ms,
            )
            .await?;
        }
        sqlx::query::query(
            "UPDATE provider_turn_reservations
             SET state='RELEASED',error='expired before any egress request',updated_at=?1
             WHERE state='RESERVED' AND requests_bound=0 AND expires_at_ms<=?2",
        )
        .bind(Utc::now().to_rfc3339())
        .bind(now_ms)
        .execute(&mut *transaction)
        .await?;
        // V1 may use legacy accounting; V2 (or a global V2 cutover) must have a
        // bound active envelope before this billable turn is even reserved.
        let requirement =
            super::inference_ledger::campaign_requirement_in_tx(&mut transaction, &campaign_id)
                .await?;
        let unbounded_funding = matches!(
            &requirement,
            crate::inference_ledger::CampaignInferenceRequirement::Subscription
                | crate::inference_ledger::CampaignInferenceRequirement::Metered
        );
        let ledger_quote = match requirement {
            crate::inference_ledger::CampaignInferenceRequirement::EnvelopeBound { .. } => Some(
                super::inference_ledger::latest_pricing_quote_in_tx(
                    &mut transaction,
                    &provider,
                    &model,
                )
                .await
                .map_err(|_| {
                    Error::Forbidden(
                        "inference-bound provider turn has no enforceable pricing quote".into(),
                    )
                })?,
            ),
            crate::inference_ledger::CampaignInferenceRequirement::LegacyV1
            | crate::inference_ledger::CampaignInferenceRequirement::Subscription
            | crate::inference_ledger::CampaignInferenceRequirement::Metered => None,
        };
        let ledger_turn_cost_bound = ledger_quote
            .as_ref()
            .map(|quote| {
                quote
                    .upper_bound_micros
                    .get()
                    .checked_mul(u64::from(max_requests.max(1)))
                    .ok_or(Error::Validation(
                        "provider turn cost bound overflow".into(),
                    ))
            })
            .transpose()?;
        // V2 has no cumulative per-role token/cost ceiling. The frozen quote
        // bounds one request; provider settings bound its context and the
        // frozen operation limits bound its timeout. V1 keeps its historical
        // accounting path and caps.
        let (
            max_input,
            max_output,
            max_cost,
            deadline_secs,
            used_input,
            used_output,
            used_total,
            used_cost,
            reserved_input,
            reserved_output,
            reserved_cost,
        ) = if authorization_version == 2 && !unbounded_funding {
            let Some(quote) = ledger_quote.as_ref() else {
                super::lead::record_blocking_progress_hold_in_tx(
                    &mut transaction,
                    &attempt_id,
                    "BLOCKED",
                    "V2 provider turn authorization requires a bound inference envelope",
                )
                .await?;
                transaction.commit().await?;
                return Err(Error::Unavailable(
                    "V2 provider turn authorization requires a bound inference envelope".into(),
                ));
            };
            // The frozen quote is monetary evidence, not a token/productivity
            // ceiling. V2 records actual usage; the shared ledger enforces the
            // operator's monetary envelope. The legacy columns still need
            // finite technical bounds so their signed-integer sums stay safe.
            let (safe_input, safe_output, safe_total) = provider_turn_safe_token_bounds()?;
            let _ = quote;
            (safe_input, safe_output, safe_total, 0, 0, 0, 0, 0, 0, 0, 0)
        } else if unbounded_funding {
            // A subscription or metered turn has no pre-authorized monetary
            // envelope and no
            // productivity token/time cap. The legacy reservation columns
            // hold finite technical ceilings so SQLite remains valid; no
            // executor treats them as a ceiling. Observed usage and latency are
            // telemetry, and progress supervision is the only automatic brake.
            let (safe_input, safe_output, safe_total) = provider_turn_safe_token_bounds()?;
            (safe_input, safe_output, safe_total, 0, 0, 0, 0, 0, 0, 0, 0)
        } else if authorization_version == 1 {
            let max_input: Option<i64> = lease.try_get("max_input_tokens")?;
            let max_output: Option<i64> = lease.try_get("max_output_tokens")?;
            let max_cost: Option<i64> = lease.try_get("max_cost_micros")?;
            let deadline_secs: Option<i64> = lease.try_get("deadline_secs")?;
            let (max_input, max_output, max_cost, deadline_secs) =
                match (max_input, max_output, max_cost, deadline_secs) {
                    (Some(input), Some(output), Some(cost), Some(deadline)) => {
                        (input, output, cost, deadline)
                    }
                    _ => {
                        return Err(Error::Invalid("legacy authorization is missing its caps"));
                    }
                };
            let used = super::accounting::checked_stream_totals(
                &mut transaction,
                "SELECT ps.input_tokens,ps.output_tokens,ps.total_tokens,ps.cost_micros
                 FROM provider_sessions ps JOIN attempts a ON a.id=ps.attempt_id
                 JOIN runs r ON r.id=a.run_id WHERE r.campaign_id=?1",
                &[campaign_id.as_str()],
                &[
                    "input_tokens",
                    "output_tokens",
                    "total_tokens",
                    "cost_micros",
                ],
                "provider session usage",
            )
            .await?;
            let reserved = super::accounting::checked_stream_totals(
                &mut transaction,
                "SELECT ptr.max_input_tokens,ptr.max_output_tokens,ptr.max_cost_micros
                 FROM provider_turn_reservations ptr JOIN attempts a ON a.id=ptr.attempt_id
                 JOIN runs r ON r.id=a.run_id
                 WHERE r.campaign_id=?1 AND ptr.state='RESERVED'",
                &[campaign_id.as_str()],
                &["max_input_tokens", "max_output_tokens", "max_cost_micros"],
                "provider turn reservation",
            )
            .await?;
            let [used_input, used_output, used_total, used_cost] = used.as_slice() else {
                return Err(Error::Invalid("provider session usage"));
            };
            let [reserved_input, reserved_output, reserved_cost] = reserved.as_slice() else {
                return Err(Error::Invalid("provider turn reservation"));
            };
            // The legacy V1 budget columns are signed `i64`. A checked total
            // above that range saturates at `i64::MAX`, which makes every
            // remaining allowance zero (fail-closed) instead of raising a
            // database error or wrapping into apparent availability.
            let saturate_i64 = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
            (
                max_input,
                max_output,
                max_cost,
                deadline_secs,
                saturate_i64(*used_input),
                saturate_i64(*used_output),
                saturate_i64(*used_total),
                saturate_i64(*used_cost),
                saturate_i64(*reserved_input),
                saturate_i64(*reserved_output),
                saturate_i64(*reserved_cost),
            )
        } else {
            return Err(Error::Invalid("unknown authorization policy version"));
        };
        let max_total = max_input.saturating_add(max_output);
        let remaining_input = max_input
            .saturating_sub(used_input)
            .saturating_sub(reserved_input);
        let remaining_output = max_output
            .saturating_sub(used_output)
            .saturating_sub(reserved_output);
        let remaining_total = max_total
            .saturating_sub(used_total)
            .saturating_sub(reserved_input)
            .saturating_sub(reserved_output);
        let remaining_cost = max_cost
            .saturating_sub(used_cost)
            .saturating_sub(reserved_cost);
        let requested_output = if unbounded_funding {
            i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS)
                .map_err(|_| Error::Invalid("uncapped provider turn output"))?
        } else if requested_output_tokens == 0 {
            // A billable or legacy turn still has a monetary envelope. Use
            // its quote/remaining output for settlement when the caller asked
            // for the provider default.
            ledger_quote
                .as_ref()
                .map(|quote| i64::try_from(quote.output_tokens))
                .transpose()
                .map_err(|_| Error::Invalid("provider turn output quote"))?
                .unwrap_or(remaining_output)
        } else {
            i64::try_from(requested_output_tokens)
                .map_err(|_| Error::Invalid("provider turn output"))?
        };
        if let Some(quote) = &ledger_quote {
            // The frozen quote is copied into the shared ledger and the legacy
            // provider-turn columns. A quote above the technical ceiling must
            // be refused before either durable write, exactly like the
            // model-call authorization path.
            check_model_call_technical_ceilings(
                quote.input_tokens,
                quote.output_tokens,
                quote.upper_bound_micros.get(),
            )
            .map_err(|error| Error::Invalid(error.message()))?;
        }
        let (reservation_input, grant_output, reservation_total) =
            if let Some(quote) = &ledger_quote {
                // V2 grants only the frozen per-request token envelope; it does
                // not subtract lifetime campaign token allowances.
                let input = i64::try_from(quote.input_tokens)
                    .map_err(|_| Error::Invalid("provider turn input quote"))?;
                let output = i64::try_from(quote.output_tokens)
                    .map_err(|_| Error::Invalid("provider turn output quote"))?;
                let grant = requested_output.min(output);
                let total = input
                    .checked_add(grant)
                    .ok_or(Error::Invalid("provider turn total quote"))?;
                (input, grant, total)
            } else {
                let grant = requested_output.min(remaining_output).min(remaining_total);
                (remaining_input, grant, remaining_total)
            };
        if reservation_input <= 0
            || grant_output <= 0
            || (!unbounded_funding && ledger_turn_cost_bound.is_none() && remaining_cost <= 0)
        {
            return Err(Error::Forbidden("provider turn budget is exhausted".into()));
        }
        let reservation_cost = match ledger_turn_cost_bound {
            Some(bound) => {
                i64::try_from(bound).map_err(|_| Error::Invalid("provider turn ledger bound"))?
            }
            None => remaining_cost,
        };
        // Validate the exact amounts that will become durable columns. For a
        // legacy V1 authorization this refuses a sentinel-sized remainder
        // instead of storing an amount whose sums cannot stay finite.
        check_model_call_technical_ceilings(
            u64::try_from(reservation_input)
                .map_err(|_| Error::Invalid("provider turn input reservation"))?,
            u64::try_from(grant_output)
                .map_err(|_| Error::Invalid("provider turn output reservation"))?,
            u64::try_from(reservation_cost)
                .map_err(|_| Error::Invalid("provider turn cost reservation"))?,
        )
        .map_err(|error| Error::Invalid(error.message()))?;
        let reservation_id = Uuid::new_v4().to_string();
        let expires_at_ms = if unbounded_funding || authorization_version >= 2 {
            crate::execution_policy::UNCAPPED_EXPIRES_AT_MS
        } else {
            now_ms
                .saturating_add(deadline_secs.saturating_mul(1000))
                .saturating_add(30_000)
        };
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO provider_turn_reservations
             (reservation_id,session_record_id,attempt_id,generation,provider,model,
              max_input_tokens,max_output_tokens,max_total_tokens,max_cost_micros,
              request_sha256,state,expires_at_ms,created_at,updated_at,max_requests,requests_bound)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'RESERVED',?12,?13,?13,?14,0)",
        )
        .bind(&reservation_id)
        .bind(session_record_id)
        .bind(&attempt_id)
        .bind(generation)
        .bind(&provider)
        .bind(&model)
        .bind(reservation_input)
        .bind(grant_output)
        .bind(reservation_total)
        .bind(reservation_cost)
        .bind(request_sha256)
        .bind(expires_at_ms)
        .bind(&now)
        .bind(i64::from(max_requests))
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &attempt_id,
            "provider.turn_authorized",
            &format!("reservation={reservation_id} output={grant_output} cost={reservation_cost}"),
        )
        .await?;
        transaction.commit().await?;
        Ok(ProviderTurnAuthorization {
            reservation_id,
            session_record_id: session_record_id.into(),
            attempt_id,
            generation,
            provider,
            model,
            max_input_tokens: u64::try_from(reservation_input)
                .map_err(|_| Error::Invalid("provider turn input"))?,
            max_output_tokens: u64::try_from(grant_output)
                .map_err(|_| Error::Invalid("provider turn output"))?,
            max_total_tokens: u64::try_from(reservation_total)
                .map_err(|_| Error::Invalid("provider turn total"))?,
            max_cost_micros: u64::try_from(reservation_cost)
                .map_err(|_| Error::Invalid("provider turn cost"))?,
            request_sha256: request_sha256.into(),
            expires_at_ms,
            max_requests,
            requests_bound: 0,
        })
    }

    pub async fn bind_provider_turn(
        &self,
        input: &ProviderTurnBindingInput,
    ) -> Result<ProviderTurnBinding, Error> {
        if input.reservation_id.trim().is_empty()
            || input.session_record_id.trim().is_empty()
            || input.worker_id.trim().is_empty()
            || input.generation <= 0
            || !is_sha256(&input.request_sha256)
            || input.model.trim().is_empty()
            || !matches!(
                input.path.as_str(),
                "/v1/chat/completions" | "/v1/responses"
            )
            || input.body_bytes == 0
            || input.body_bytes > 2 * 1024 * 1024
        {
            return Err(Error::Invalid("provider turn binding request"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        use sqlx::row::Row;
        let row = sqlx::query::query(
            "SELECT ptr.session_record_id,ptr.attempt_id,ptr.generation,ptr.provider,ptr.model,
                    ptr.state,ptr.actual_request_sha256,ptr.expires_at_ms,ptr.max_requests,
                    ptr.requests_bound,ptr.max_input_tokens,ptr.max_output_tokens,
                    ps.worker_id,ps.provider AS session_provider,ps.model AS session_model,
                    ps.state AS session_state,
                    l.worker_id AS lease_worker,l.generation AS lease_generation,
                    l.expires_at_ms AS lease_expires, a.status AS attempt_status,
                    c.status AS campaign_status,r.campaign_id
             FROM provider_turn_reservations ptr
             JOIN provider_sessions ps ON ps.session_record_id=ptr.session_record_id
             JOIN attempts a ON a.id=ptr.attempt_id
             JOIN runs r ON r.id=a.run_id
             JOIN campaigns c ON c.id=r.campaign_id
             LEFT JOIN worker_leases l ON l.attempt_id=a.id
             WHERE ptr.reservation_id=?1",
        )
        .bind(&input.reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        let session_record_id: String = row.try_get("session_record_id")?;
        let attempt_id: String = row.try_get("attempt_id")?;
        let generation: i64 = row.try_get("generation")?;
        let provider: String = row.try_get("provider")?;
        let model: String = row.try_get("model")?;
        let state: String = row.try_get("state")?;
        let actual_request_sha256: String = row.try_get("actual_request_sha256")?;
        let expires_at_ms: i64 = row.try_get("expires_at_ms")?;
        let max_requests: i64 = row.try_get("max_requests")?;
        let requests_bound: i64 = row.try_get("requests_bound")?;
        let reservation_input_tokens: i64 = row.try_get("max_input_tokens")?;
        let reservation_output_tokens: i64 = row.try_get("max_output_tokens")?;
        let session_worker: String = row.try_get("worker_id")?;
        let session_provider: String = row.try_get("session_provider")?;
        let session_model: String = row.try_get("session_model")?;
        let session_state: String = row.try_get("session_state")?;
        let lease_worker: Option<String> = row.try_get("lease_worker")?;
        let lease_generation: Option<i64> = row.try_get("lease_generation")?;
        let lease_expires: Option<i64> = row.try_get("lease_expires")?;
        let attempt_status: String = row.try_get("attempt_status")?;
        let campaign_status: String = row.try_get("campaign_status")?;
        let campaign_id: String = row.try_get("campaign_id")?;
        let now_ms = Utc::now().timestamp_millis();
        if session_record_id != input.session_record_id
            || generation != input.generation
            || session_worker != input.worker_id
            || provider != session_provider
            || model != session_model
            || session_state != "ACTIVE"
            || state != "RESERVED"
            || expires_at_ms <= now_ms
            || model != input.model
            || lease_worker.as_deref() != Some(input.worker_id.as_str())
            || lease_generation != Some(input.generation)
            || lease_expires.is_none_or(|expiry| expiry <= now_ms)
            || attempt_status != "LEASED"
            || campaign_status != "AUTHORIZED"
        {
            return Err(Error::Forbidden(
                "provider turn binding is not authorized by the active session, lease and reservation"
                    .into(),
            ));
        }
        let sequence = i64::from(input.sequence);
        if sequence != requests_bound {
            return Err(Error::Conflict(
                "provider turn egress request sequence is not contiguous",
            ));
        }
        if sequence == 0 && !actual_request_sha256.is_empty() {
            return Err(Error::Conflict("provider turn request is already bound"));
        }
        super::inference_ledger::require_enabled_subscription_funding_for_route_in_tx(
            &mut transaction,
            &campaign_id,
            &provider,
            &model,
        )
        .await?;
        let now = Utc::now().to_rfc3339();
        let request_id = Uuid::new_v4().to_string();
        sqlx::query::query(
            "INSERT INTO provider_turn_egress_requests
             (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .bind(&request_id)
        .bind(&input.reservation_id)
        .bind(sequence)
        .bind(&input.request_sha256)
        .bind(&input.model)
        .bind(&input.path)
        .bind(i64::try_from(input.body_bytes).map_err(|_| Error::Invalid("provider turn body bytes"))?)
        .bind(&now)
        .execute(&mut *transaction)
        .await?;
        let first_digest = if sequence == 0 {
            input.request_sha256.clone()
        } else {
            actual_request_sha256
        };
        let changed = sqlx::query::query(
            "UPDATE provider_turn_reservations
             SET actual_request_sha256=?1,requests_bound=requests_bound+1,updated_at=?2
             WHERE reservation_id=?3 AND state='RESERVED' AND requests_bound=?4",
        )
        .bind(&first_digest)
        .bind(&now)
        .bind(&input.reservation_id)
        .bind(sequence)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("provider turn egress request raced"));
        }
        // Each billable egress request owns a fresh ledger reservation and a
        // fresh envelope-state/revocation check, even when one turn groups up
        // to eight requests. V1 campaigns remain on historical evidence rows.
        let requirement =
            super::inference_ledger::campaign_requirement_in_tx(&mut transaction, &campaign_id)
                .await?;
        if let crate::inference_ledger::CampaignInferenceRequirement::EnvelopeBound {
            envelope_id,
        } = requirement
        {
            let quote = super::inference_ledger::latest_pricing_quote_in_tx(
                &mut transaction,
                &provider,
                &model,
            )
            .await
            .map_err(|_| {
                Error::Forbidden(
                    "inference-bound provider request has no enforceable pricing quote".into(),
                )
            })?;
            if u64::try_from(reservation_input_tokens)
                .map_or(true, |value| value > quote.input_tokens)
                || u64::try_from(reservation_output_tokens)
                    .map_or(true, |value| value > quote.output_tokens)
            {
                return Err(Error::Forbidden(
                    "provider request exceeds its frozen token quote".into(),
                ));
            }
            let (authorization_revision, scope_sha256) =
                super::inference_ledger::envelope_authorization_context_in_tx(
                    &mut transaction,
                    &envelope_id,
                )
                .await?
                .ok_or(Error::Conflict(
                    "inference envelope has no durable authorization",
                ))?;
            let operation_id = format!("provider_turn:{}:request:{sequence}", input.reservation_id);
            let reserved = super::inference_ledger::reserve_inference_in_tx(
                &mut transaction,
                &ReserveInferenceInput {
                    envelope_id: envelope_id.clone(),
                    operation_id: operation_id.clone(),
                    idempotency_key: operation_id,
                    request_sha256: input.request_sha256.clone(),
                    role: InferenceRole::Implementer,
                    principal_id: input.worker_id.clone(),
                    parent_operation_id: None,
                    provider: provider.clone(),
                    model: model.clone(),
                    pricing_revision: quote.quote_id.clone(),
                    pricing_snapshot_json: quote.snapshot_json.clone(),
                    upper_bound_micros: quote.upper_bound_micros,
                    expires_at_ms,
                    authorization_revision,
                    scope_sha256,
                    worker_id: Some(input.worker_id.clone()),
                    generation: Some(input.generation),
                    execution_metadata: Default::default(),
                },
                now_ms,
            )
            .await?;
            super::inference_ledger::acquire_inference_dispatch_in_tx(
                &mut transaction,
                &MarkInferenceDispatchedInput {
                    reservation_id: reserved.reservation_id.clone(),
                    worker_id: Some(input.worker_id.clone()),
                    generation: Some(input.generation),
                    provider_request_id: Some(request_id.clone()),
                    attempt_id: Some(attempt_id.clone()),
                    actor: "core:provider_turn".into(),
                },
                now_ms,
            )
            .await?;
            sqlx::query::query(
                "INSERT INTO provider_turn_ledger_requests
                 (reservation_id,sequence,ledger_reservation_id,created_at_ms)
                 VALUES (?1,?2,?3,?4)",
            )
            .bind(&input.reservation_id)
            .bind(sequence)
            .bind(&reserved.reservation_id)
            .bind(now_ms)
            .execute(&mut *transaction)
            .await?;
            if sequence == 0 {
                sqlx::query::query(
                    "UPDATE provider_turn_reservations SET ledger_reservation_id=?1
                     WHERE reservation_id=?2 AND ledger_reservation_id IS NULL",
                )
                .bind(&reserved.reservation_id)
                .bind(&input.reservation_id)
                .execute(&mut *transaction)
                .await?;
            }
        }
        record_event(
            &mut transaction,
            &attempt_id,
            "provider.turn_request_bound",
            &format!(
                "reservation={} sequence={sequence} path={} model={} bytes={} digest={}",
                input.reservation_id,
                input.path,
                input.model,
                input.body_bytes,
                input.request_sha256
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(ProviderTurnBinding {
            reservation_id: input.reservation_id.clone(),
            request_sha256: input.request_sha256.clone(),
            bound_at: now,
            sequence: input.sequence,
            requests_bound: u32::try_from(requests_bound + 1).unwrap_or(u32::MAX),
            max_requests: u32::try_from(max_requests).unwrap_or(u32::MAX),
        })
    }

    pub async fn resolve_provider_turn_reservation(
        &self,
        reservation_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<(), Error> {
        if reservation_id.trim().is_empty()
            || actor.trim().is_empty()
            || actor.len() > 128
            || reason.trim().is_empty()
            || reason.len() > 500
        {
            return Err(Error::Invalid("provider turn resolution identity"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        use sqlx::row::Row;
        let row = sqlx::query::query(
            "SELECT session_record_id,attempt_id,max_input_tokens,max_output_tokens,
                    max_total_tokens,max_cost_micros,actual_request_sha256,ledger_reservation_id
             FROM provider_turn_reservations
             WHERE reservation_id=?1 AND state='RESERVED'",
        )
        .bind(reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            return Err(Error::Conflict("provider turn is not reserved"));
        };
        let session_record_id: String = row.try_get("session_record_id")?;
        let attempt_id: String = row.try_get("attempt_id")?;
        let max_input: i64 = row.try_get("max_input_tokens")?;
        let max_output: i64 = row.try_get("max_output_tokens")?;
        let max_total: i64 = row.try_get("max_total_tokens")?;
        let max_cost: i64 = row.try_get("max_cost_micros")?;
        let actual_request_sha256: String = row.try_get("actual_request_sha256")?;
        if actual_request_sha256.is_empty() {
            return Err(Error::Conflict(
                "provider turn has no bound request; use the worker release path",
            ));
        }
        let now = Utc::now().to_rfc3339();
        let error = format!(
            "resolved by {actor}: {reason}; worst-case bound reservation charged because usage is unknown"
        );
        sqlx::query::query(
            "UPDATE provider_turn_reservations
             SET state='SETTLED',input_tokens=?1,output_tokens=?2,total_tokens=?3,
                 cost_micros=?4,usage_known=0,error=?5,updated_at=?6
             WHERE reservation_id=?7 AND state='RESERVED'",
        )
        .bind(max_input)
        .bind(max_output)
        .bind(max_total)
        .bind(max_cost)
        .bind(&error)
        .bind(&now)
        .bind(reservation_id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "UPDATE provider_sessions
             SET input_tokens=input_tokens+?1,output_tokens=output_tokens+?2,
                 total_tokens=total_tokens+?3,cost_micros=cost_micros+?4,
                 usage_known=0,
                 error=?5,updated_at=?6
             WHERE session_record_id=?7",
        )
        .bind(max_input)
        .bind(max_output)
        .bind(max_total)
        .bind(max_cost)
        .bind(&error)
        .bind(&now)
        .bind(&session_record_id)
        .execute(&mut *transaction)
        .await?;
        super::inference_ledger::settle_provider_turn_ledger_at_bounds_in_tx(
            &mut transaction,
            reservation_id,
            actor,
            &format!("provider_turn:{reservation_id}:resolve"),
            Utc::now().timestamp_millis(),
        )
        .await?;
        record_event(
            &mut transaction,
            &attempt_id,
            "provider.turn_resolved",
            &format!(
                "reservation={reservation_id} actor={actor} reason={reason} settlement=worst_case_bound"
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn settle_provider_turn(
        &self,
        usage: &ProviderTurnUsage,
    ) -> Result<ProviderTurnUsage, Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        use sqlx::row::Row;
        let row = sqlx::query::query(
            "SELECT session_record_id,attempt_id,state,max_input_tokens,max_output_tokens,
                    max_total_tokens,max_cost_micros,input_tokens,output_tokens,total_tokens,
                    cost_micros,usage_known,ledger_reservation_id
             FROM provider_turn_reservations WHERE reservation_id=?1",
        )
        .bind(&usage.reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(row) = row else {
            return Err(Error::NotFound);
        };
        let session_record_id: String = row.try_get("session_record_id")?;
        let attempt_id: String = row.try_get("attempt_id")?;
        let state: String = row.try_get("state")?;
        let session_worker: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT worker_id FROM provider_sessions WHERE session_record_id=?1",
        )
        .bind(&session_record_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if session_worker.as_ref().map(|(worker,)| worker.as_str())
            != Some(usage.worker_id.as_str())
        {
            return Err(Error::Forbidden(
                "provider turn worker does not match".into(),
            ));
        }
        if state == "SETTLED" {
            let prior = ProviderTurnUsage {
                reservation_id: usage.reservation_id.clone(),
                worker_id: usage.worker_id.clone(),
                input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
                    .map_err(|_| Error::Invalid("stored turn input"))?,
                output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
                    .map_err(|_| Error::Invalid("stored turn output"))?,
                total_tokens: u64::try_from(row.try_get::<i64, _>("total_tokens")?)
                    .map_err(|_| Error::Invalid("stored turn total"))?,
                cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
                    .map_err(|_| Error::Invalid("stored turn cost"))?,
                usage_known: row.try_get::<i64, _>("usage_known")? != 0,
            };
            if prior == *usage {
                super::inference_ledger::settle_provider_turn_ledger_in_tx(
                    &mut transaction,
                    &usage.reservation_id,
                    UsdMicros::new(prior.cost_micros)
                        .map_err(|_| Error::Invalid("stored provider turn cost"))?,
                    "core:provider_turn",
                    &format!("provider_turn:{}:settle", usage.reservation_id),
                    Utc::now().timestamp_millis(),
                )
                .await?;
                transaction.commit().await?;
                return Ok(prior);
            }
            return Err(Error::Conflict("provider turn already settled"));
        }
        if state != "RESERVED" {
            return Err(Error::Conflict("provider turn is not reserved"));
        }
        if !usage.usage_known {
            super::inference_ledger::mark_provider_turn_ledger_ambiguous_in_tx(
                &mut transaction,
                &usage.reservation_id,
                "core:provider_turn",
                &format!("provider_turn:{}:unknown_usage", usage.reservation_id),
                &sha256_hex(
                    format!("provider-turn-unknown:v1:{}", usage.reservation_id).as_bytes(),
                ),
                Utc::now().timestamp_millis(),
            )
            .await?;
            transaction.commit().await?;
            return Err(Error::Forbidden(
                "provider turn usage is unknown; operator resolution is required".into(),
            ));
        }
        let max_input: i64 = row.try_get("max_input_tokens")?;
        let max_output: i64 = row.try_get("max_output_tokens")?;
        let max_total: i64 = row.try_get("max_total_tokens")?;
        let max_cost: i64 = row.try_get("max_cost_micros")?;
        let input = i64::try_from(usage.input_tokens)
            .map_err(|_| Error::Invalid("provider turn input usage"))?;
        let output = i64::try_from(usage.output_tokens)
            .map_err(|_| Error::Invalid("provider turn output usage"))?;
        let total = i64::try_from(usage.total_tokens)
            .map_err(|_| Error::Invalid("provider turn total usage"))?;
        let cost = i64::try_from(usage.cost_micros)
            .map_err(|_| Error::Invalid("provider turn cost usage"))?;
        // Token/cost values on the legacy reservation are telemetry, not a
        // productivity or spending stop. The monetary ledger and progress
        // supervisor own those decisions. Record the observation without
        // rejecting a healthy provider turn.
        let observed_over_former_bound =
            input > max_input || output > max_output || total > max_total || cost > max_cost;
        if observed_over_former_bound {
            tracing::info!(
                max_input,
                max_output,
                max_total,
                max_cost,
                input,
                output,
                total,
                cost,
                "provider turn usage exceeded former reservation; recorded as telemetry"
            );
        }
        let error = "";
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET state='SETTLED',input_tokens=?1,
             output_tokens=?2,total_tokens=?3,cost_micros=?4,usage_known=?5,error=?6,updated_at=?7
             WHERE reservation_id=?8",
        )
        .bind(input)
        .bind(output)
        .bind(total)
        .bind(cost)
        .bind(i64::from(usage.usage_known))
        .bind(nullable(error))
        .bind(&now)
        .bind(&usage.reservation_id)
        .execute(&mut *transaction)
        .await?;
        sqlx::query::query(
            "UPDATE provider_sessions
             SET input_tokens=input_tokens+?1,output_tokens=output_tokens+?2,
                 total_tokens=total_tokens+?3,cost_micros=cost_micros+?4,
                 usage_known=usage_known & ?5,updated_at=?6
             WHERE session_record_id=?7",
        )
        .bind(input)
        .bind(output)
        .bind(total)
        .bind(cost)
        .bind(i64::from(usage.usage_known))
        .bind(&now)
        .bind(&session_record_id)
        .execute(&mut *transaction)
        .await?;
        super::inference_ledger::settle_provider_turn_ledger_in_tx(
            &mut transaction,
            &usage.reservation_id,
            UsdMicros::new(usage.cost_micros)
                .map_err(|_| Error::Invalid("provider turn cost usage"))?,
            "core:provider_turn",
            &format!("provider_turn:{}:settle", usage.reservation_id),
            Utc::now().timestamp_millis(),
        )
        .await?;
        record_event(
            &mut transaction,
            &attempt_id,
            "provider.turn_settled",
            &format!(
                "reservation={} input={input} output={output} total={total} cost={cost}",
                usage.reservation_id
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(usage.clone())
    }

    pub async fn release_provider_turn(
        &self,
        reservation_id: &str,
        session_record_id: &str,
        worker_id: &str,
        generation: i64,
        reason: &str,
    ) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let binding: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT ptr.actual_request_sha256,ptr.requests_bound
             FROM provider_turn_reservations ptr
             JOIN provider_sessions ps ON ps.session_record_id=ptr.session_record_id
             WHERE ptr.reservation_id=?1 AND ptr.session_record_id=?2
               AND ps.worker_id=?3 AND ptr.generation=?4 AND ptr.state='RESERVED'",
        )
        .bind(reservation_id)
        .bind(session_record_id)
        .bind(worker_id)
        .bind(generation)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((actual_request_sha256, requests_bound)) = binding else {
            return Err(Error::Conflict("provider turn is not reserved"));
        };
        if !actual_request_sha256.is_empty() || requests_bound != 0 {
            return Err(Error::Conflict(
                "provider turn has a bound request; explicit operator resolution is required",
            ));
        }
        let changed = sqlx::query::query(
            "UPDATE provider_turn_reservations
             SET state='RELEASED',error=?1,updated_at=?2
             WHERE reservation_id=?3 AND state='RESERVED'",
        )
        .bind(reason)
        .bind(Utc::now().to_rfc3339())
        .bind(reservation_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("provider turn is not reserved"));
        }
        for (_, ledger_id) in super::inference_ledger::provider_turn_ledger_ids_in_tx(
            &mut transaction,
            reservation_id,
        )
        .await?
        {
            super::inference_ledger::release_inference_in_tx(
                &mut transaction,
                &ledger_id,
                "core:provider_turn",
                &format!("provider_turn:{reservation_id}:release"),
                Utc::now().timestamp_millis(),
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn provider_turn_reservations(
        &self,
        limit: usize,
    ) -> Result<Vec<ProviderTurnReservationRecord>, Error> {
        let limit = limit.clamp(1, 200) as i64;
        use sqlx::row::Row;
        let rows = sqlx::query::query(
            "SELECT reservation_id,session_record_id,attempt_id,generation,provider,model,
                    state,actual_request_sha256,max_input_tokens,max_output_tokens,
                    max_total_tokens,max_cost_micros,input_tokens,output_tokens,total_tokens,
                    cost_micros,usage_known,COALESCE(error,'') AS error,expires_at_ms,
                    max_requests,requests_bound,created_at,updated_at
             FROM provider_turn_reservations ORDER BY created_at DESC,reservation_id LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|row| {
                Ok(ProviderTurnReservationRecord {
                    reservation_id: row.try_get("reservation_id")?,
                    session_record_id: row.try_get("session_record_id")?,
                    attempt_id: row.try_get("attempt_id")?,
                    generation: row.try_get("generation")?,
                    provider: row.try_get("provider")?,
                    model: row.try_get("model")?,
                    state: row.try_get("state")?,
                    actual_request_sha256: row.try_get("actual_request_sha256")?,
                    max_input_tokens: u64::try_from(row.try_get::<i64, _>("max_input_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn input budget"))?,
                    max_output_tokens: u64::try_from(row.try_get::<i64, _>("max_output_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn output budget"))?,
                    max_total_tokens: u64::try_from(row.try_get::<i64, _>("max_total_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn total budget"))?,
                    max_cost_micros: u64::try_from(row.try_get::<i64, _>("max_cost_micros")?)
                        .map_err(|_| Error::Invalid("stored turn cost budget"))?,
                    input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn input"))?,
                    output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn output"))?,
                    total_tokens: u64::try_from(row.try_get::<i64, _>("total_tokens")?)
                        .map_err(|_| Error::Invalid("stored turn total"))?,
                    cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
                        .map_err(|_| Error::Invalid("stored turn cost"))?,
                    usage_known: row.try_get::<i64, _>("usage_known")? != 0,
                    error: row.try_get("error")?,
                    expires_at_ms: row.try_get("expires_at_ms")?,
                    max_requests: u32::try_from(row.try_get::<i64, _>("max_requests")?)
                        .map_err(|_| Error::Invalid("stored turn max requests"))?,
                    requests_bound: u32::try_from(row.try_get::<i64, _>("requests_bound")?)
                        .map_err(|_| Error::Invalid("stored turn requests bound"))?,
                    created_at: row.try_get("created_at")?,
                    updated_at: row.try_get("updated_at")?,
                })
            })
            .collect()
    }

    pub async fn record_provider_intent(
        &self,
        input: &NewProviderIntent,
    ) -> Result<ProviderSessionRecord, Error> {
        if input.attempt_id.trim().is_empty()
            || input.worker_id.trim().is_empty()
            || input.generation <= 0
            || input.provider.is_empty()
            || input.model.is_empty()
            || input.provider_mode.is_empty()
        {
            return Err(Error::Invalid("provider session intent"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let context: Option<IntentContext> = sqlx::query_as::query_as(
            "SELECT l.worker_id,l.generation,l.expires_at_ms,
                        COALESCE(ca.execution_mode,''),COALESCE(ca.provider,''),
                        COALESCE(ca.model,''),COALESCE(ca.provider_mode,''),r.campaign_id,
                        COALESCE(ca.schema_version,0)
                 FROM attempts a
                 JOIN runs r ON r.id=a.run_id
                 JOIN campaigns c ON c.id=r.campaign_id
                 LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
                 JOIN worker_leases l ON l.attempt_id=a.id
                 WHERE a.id=?1",
        )
        .bind(&input.attempt_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (
            worker_id,
            generation,
            expires_at_ms,
            mode,
            provider,
            model,
            provider_mode,
            campaign_id,
            authorization_version,
        ) = context.ok_or(Error::Forbidden(
            "provider intent requires a live Worker lease and authorization".into(),
        ))?;
        // A V3 subscription Campaign may either carry the proposed route mode
        // (`build`) on a Campaign authorization row or have no V2 row at all.
        // Its Worker assignment projects `SUBSCRIPTION`; accept that mode only
        // when the exact enabled Campaign subscription policy validates the
        // requested route.
        let subscription_mode_accepted = if input.provider_mode == "SUBSCRIPTION" {
            super::inference_ledger::require_enabled_subscription_funding_for_route_in_tx(
                &mut transaction,
                &campaign_id,
                &input.provider,
                &input.model,
            )
            .await?;
            true
        } else {
            false
        };
        let route_matches = if authorization_version == 0 {
            subscription_mode_accepted
        } else {
            mode == "TRUSTED_LOCAL_PROVIDER"
                && provider == input.provider
                && model == input.model
                && (provider_mode == input.provider_mode || subscription_mode_accepted)
        };
        if worker_id != input.worker_id
            || generation != input.generation
            || expires_at_ms <= Utc::now().timestamp_millis()
            || !route_matches
        {
            return Err(Error::Forbidden(
                "provider intent does not match the live lease or authorization".into(),
            ));
        }
        let existing: Option<(String,)> = sqlx::query_as::query_as(
            "SELECT session_record_id FROM provider_sessions WHERE attempt_id=?1 AND generation=?2",
        )
        .bind(&input.attempt_id)
        .bind(input.generation)
        .fetch_optional(&mut *transaction)
        .await?;
        if let Some((existing_id,)) = existing {
            let record = load_provider_session(&mut transaction, &existing_id).await?;
            if record.worker_id == input.worker_id
                && record.provider == input.provider
                && record.model == input.model
                && record.provider_mode == input.provider_mode
                && matches!(record.state.as_str(), "INTENT" | "ACTIVE")
            {
                transaction.commit().await?;
                return Ok(record);
            }
            return Err(Error::Conflict(
                "attempt/generation already has different provider session intent",
            ));
        }
        let (session_count,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM provider_sessions ps
             JOIN attempts a ON a.id=ps.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_one(&mut *transaction)
        .await?;
        let stored_max_sessions: Option<i64> = sqlx::query_as::query_as::<_, (Option<i64>,)>(
            "SELECT max_sessions FROM campaign_authorizations WHERE campaign_id=?1",
        )
        .bind(&campaign_id)
        .fetch_optional(&mut *transaction)
        .await?
        .and_then(|(max_sessions,)| max_sessions);
        match authorization_version {
            0 => {
                // A V3 subscription Campaign has no V2 authorization row; the
                // validated subscription policy is its funding/route authority
                // and it has no lifetime provider-session cap.
                if !subscription_mode_accepted {
                    return Err(Error::Invalid("provider authorization schema version"));
                }
            }
            1 => {
                let max_sessions = stored_max_sessions.ok_or(Error::Invalid(
                    "legacy provider authorization is missing its session cap",
                ))?;
                if session_count >= max_sessions {
                    return Err(Error::Forbidden(
                        "provider session budget is exhausted".into(),
                    ));
                }
            }
            2 => {
                // V2 has no lifetime provider-session cap. Session count remains
                // diagnostic telemetry.
            }
            _ => return Err(Error::Invalid("provider authorization schema version")),
        }
        let now = Utc::now().to_rfc3339();
        let record = ProviderSessionRecord {
            session_record_id: Uuid::new_v4().to_string(),
            attempt_id: input.attempt_id.clone(),
            worker_id: input.worker_id.clone(),
            generation: input.generation,
            provider: input.provider.clone(),
            model: input.model.clone(),
            provider_mode: input.provider_mode.clone(),
            state: "INTENT".into(),
            provider_session_id: String::new(),
            provider_directory: input.provider_directory.clone(),
            turn_id: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: false,
            cleanup_receipt: String::new(),
            error: String::new(),
            created_at: now.clone(),
            updated_at: now,
        };
        sqlx::query::query(
            "INSERT INTO provider_sessions
             (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,state,
              provider_session_id,provider_directory,turn_id,input_tokens,output_tokens,total_tokens,
              cost_micros,usage_known,cleanup_receipt,error,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,'INTENT',NULL,?8,NULL,0,0,0,0,0,NULL,NULL,?9,?9)",
        )
        .bind(&record.session_record_id)
        .bind(&record.attempt_id)
        .bind(&record.worker_id)
        .bind(record.generation)
        .bind(&record.provider)
        .bind(&record.model)
        .bind(&record.provider_mode)
        .bind(nullable(&record.provider_directory))
        .bind(&record.created_at)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &record.attempt_id,
            "provider.session_intended",
            "provider session intent recorded before external effect",
        )
        .await?;
        transaction.commit().await?;
        Ok(record)
    }

    pub async fn record_provider_terminal(
        &self,
        input: &ProviderTerminal,
    ) -> Result<ProviderSessionRecord, Error> {
        if !matches!(input.state.as_str(), "COMPLETED" | "FAILED" | "CANCELLED") {
            return Err(Error::Invalid("provider terminal state"));
        }
        if input.state == "COMPLETED"
            && (input.cleanup_receipt.trim().is_empty()
                || !input.usage_known
                || input.cleanup_receipt.contains("unconfirmed"))
        {
            return Err(Error::Forbidden(
                "completed provider session requires confirmed cleanup and known usage".into(),
            ));
        }
        if input.state == "FAILED"
            && (input.cleanup_receipt.trim().is_empty()
                || input.cleanup_receipt.contains("unconfirmed"))
        {
            return Err(Error::Forbidden(
                "failed provider session requires a confirmed cleanup receipt or no_external_session"
                    .into(),
            ));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let row: Option<TerminalRow> = sqlx::query_as::query_as(
            "SELECT session_record_id,state,generation,worker_id,attempt_id,
                        COALESCE(provider_session_id,''),COALESCE(turn_id,''),provider_mode
                 FROM provider_sessions WHERE session_record_id=?1",
        )
        .bind(&input.session_record_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let (record_id, state, generation, worker_id, attempt_id, _, _, _) =
            row.ok_or(Error::NotFound)?;
        if generation != input.generation || worker_id != input.worker_id {
            return Err(Error::Forbidden(
                "provider terminal evidence does not match the session owner".into(),
            ));
        }
        if !matches!(state.as_str(), "INTENT" | "ACTIVE") {
            return Err(Error::Conflict("provider session is already terminal"));
        }
        let campaign: (String, i64, Option<i64>, Option<i64>, Option<i64>) =
            sqlx::query_as::query_as(
                "SELECT r.campaign_id,ca.schema_version,ca.max_input_tokens,
                        ca.max_output_tokens,ca.max_cost_micros
                 FROM attempts a JOIN runs r ON r.id=a.run_id
                 JOIN campaign_authorizations ca ON ca.campaign_id=r.campaign_id
                 WHERE a.id=?1",
            )
            .bind(&attempt_id)
            .fetch_one(&mut *transaction)
            .await?;
        let (campaign_id, _authorization_version, max_input, max_output, max_cost) = campaign;
        let used = super::accounting::checked_stream_totals(
            &mut transaction,
            "SELECT ps.input_tokens,ps.output_tokens,ps.total_tokens,ps.cost_micros
             FROM provider_sessions ps
             JOIN attempts a ON a.id=ps.attempt_id
             JOIN runs r ON r.id=a.run_id
             WHERE r.campaign_id=?1 AND ps.session_record_id<>?2",
            &[campaign_id.as_str(), record_id.as_str()],
            &[
                "input_tokens",
                "output_tokens",
                "total_tokens",
                "cost_micros",
            ],
            "provider session usage",
        )
        .await?;
        let [used_input, used_output, used_total, used_cost] = used.as_slice() else {
            return Err(Error::Invalid("provider session usage"));
        };
        let saturate_i64 = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        let used_input = saturate_i64(*used_input);
        let used_output = saturate_i64(*used_output);
        let used_total = saturate_i64(*used_total);
        let used_cost = saturate_i64(*used_cost);
        let existing: (i64, i64, i64, i64) = sqlx::query_as::query_as(
            "SELECT input_tokens,output_tokens,total_tokens,cost_micros
             FROM provider_sessions WHERE session_record_id=?1",
        )
        .bind(&record_id)
        .fetch_one(&mut *transaction)
        .await?;
        let session_input = existing
            .0
            .max(input.input_tokens.min(i64::MAX as u64) as i64);
        let session_output = existing
            .1
            .max(input.output_tokens.min(i64::MAX as u64) as i64);
        let session_total = existing
            .2
            .max(input.total_tokens.min(i64::MAX as u64) as i64);
        let session_cost = existing
            .3
            .max(input.cost_micros.min(i64::MAX as u64) as i64);
        let next_input = used_input.saturating_add(session_input);
        let next_output = used_output.saturating_add(session_output);
        let next_total = used_total.saturating_add(session_total);
        let next_cost = used_cost.saturating_add(session_cost);
        // Historical V1 caps and V2 usage are both telemetry here. The ledger,
        // progress supervisor and Quality Gate are the authoritative controls.
        let _ = (
            &max_input,
            &max_output,
            &max_cost,
            &next_input,
            &next_output,
            &next_total,
            &next_cost,
        );
        let over_budget = false;
        let cancel_requested = state == "CANCEL_REQUESTED";
        let stored_state = if over_budget {
            "FAILED"
        } else if cancel_requested && input.state == "COMPLETED" {
            "CANCELLED"
        } else {
            input.state.as_str()
        };
        let error = if over_budget {
            "provider usage exceeded the authorized budget"
        } else if cancel_requested && input.state == "COMPLETED" {
            "cancellation was requested before provider completion"
        } else {
            input.error.as_str()
        };
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE provider_sessions
             SET state=?1,provider_session_id=?2,turn_id=?3,input_tokens=?4,output_tokens=?5,
                 total_tokens=?6,cost_micros=?7,usage_known=?8,cleanup_receipt=?9,error=?10,updated_at=?11
             WHERE session_record_id=?12",
        )
        .bind(stored_state)
        .bind(nullable(&input.provider_session_id))
        .bind(nullable(&input.turn_id))
        .bind(session_input)
        .bind(session_output)
        .bind(session_total)
        .bind(session_cost)
        .bind(i64::from(input.usage_known))
        .bind(nullable(&input.cleanup_receipt))
        .bind(nullable(error))
        .bind(&now)
        .bind(&record_id)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &attempt_id,
            "provider.session_terminal",
            &format!("state={stored_state} usage_known={}", input.usage_known),
        )
        .await?;
        if input.state == "FAILED" && provider_quota_error(&input.error) {
            let authorization: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT authorization_id FROM campaign_authorizations WHERE campaign_id=?1",
            )
            .bind(&campaign_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if let Some((authorization_id,)) = authorization {
                let now_ms = Utc::now().timestamp_millis();
                let reason: String = input.error.chars().take(480).collect::<String>();
                sqlx::query::query(
                    "UPDATE subscription_funding_policies
                     SET state='PAUSED_QUOTA',reason=?1,observed_at_ms=?2,resets_at_ms=NULL,updated_at_ms=?2
                     WHERE campaign_id=?3 AND authorization_id=?4 AND state='ENABLED'",
                )
                .bind(format!("provider quota exhaustion: {reason}"))
                .bind(now_ms)
                .bind(&campaign_id)
                .bind(&authorization_id)
                .execute(&mut *transaction)
                .await?;
            }
        }
        let record = load_provider_session(&mut transaction, &record_id).await?;
        transaction.commit().await?;
        if over_budget {
            return Err(Error::Forbidden(
                "provider usage exceeded the authorized budget".into(),
            ));
        }
        if cancel_requested && input.state == "COMPLETED" {
            return Err(Error::Forbidden(
                "provider cancellation was requested before completion".into(),
            ));
        }
        Ok(record)
    }

    pub async fn mark_provider_active(
        &self,
        session_record_id: &str,
        worker_id: &str,
        generation: i64,
        provider_session_id: &str,
        provider_directory: &str,
    ) -> Result<ProviderSessionRecord, Error> {
        if provider_session_id.trim().is_empty() {
            return Err(Error::Invalid("provider session id"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let changed = sqlx::query::query(
            "UPDATE provider_sessions
             SET state='ACTIVE',provider_session_id=?1,provider_directory=?2,updated_at=?3
             WHERE session_record_id=?4 AND worker_id=?5 AND generation=?6 AND state='INTENT'",
        )
        .bind(provider_session_id)
        .bind(provider_directory)
        .bind(Utc::now().to_rfc3339())
        .bind(session_record_id)
        .bind(worker_id)
        .bind(generation)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("provider session is not an owned intent"));
        }
        record_event(
            &mut transaction,
            session_record_id,
            "provider.session_active",
            "provider session identity bound after external creation",
        )
        .await?;
        let record = load_provider_session(&mut transaction, session_record_id).await?;
        transaction.commit().await?;
        Ok(record)
    }

    pub async fn record_provider_cleanup(
        &self,
        session_record_id: &str,
        worker_id: &str,
        generation: i64,
        cleanup_receipt: &str,
    ) -> Result<ProviderSessionRecord, Error> {
        if cleanup_receipt.trim().is_empty() {
            return Err(Error::Invalid("provider cleanup receipt"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin().await?;
        let changed = sqlx::query::query(
            "UPDATE provider_sessions
             SET state='CLEANED',cleanup_receipt=?1,updated_at=?2
             WHERE session_record_id=?3 AND worker_id=?4 AND generation=?5
               AND state IN ('INTENT','ACTIVE','CANCEL_REQUESTED','CANCELLED','ORPHANED')",
        )
        .bind(cleanup_receipt)
        .bind(Utc::now().to_rfc3339())
        .bind(session_record_id)
        .bind(worker_id)
        .bind(generation)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict(
                "provider session is not cleanable by this owner",
            ));
        }
        record_event(
            &mut transaction,
            session_record_id,
            "provider.session_cleaned",
            "external cleanup confirmed",
        )
        .await?;
        let record = load_provider_session(&mut transaction, session_record_id).await?;
        transaction.commit().await?;
        Ok(record)
    }

    /// Recovery Worker view: sessions whose external lifecycle is not terminal.
    pub async fn unresolved_provider_sessions(&self) -> Result<Vec<ProviderSessionRecord>, Error> {
        self.unresolved_provider_sessions_for_worker(None).await
    }

    /// Recovery Worker view scoped to the worker that owns the session.
    pub async fn unresolved_provider_sessions_for_worker(
        &self,
        worker_id: Option<&str>,
    ) -> Result<Vec<ProviderSessionRecord>, Error> {
        let ids: Vec<(String,)> = if let Some(worker_id) = worker_id {
            sqlx::query_as::query_as(
                "SELECT session_record_id FROM provider_sessions
                 WHERE worker_id=?1 AND state IN ('INTENT','ACTIVE','CANCEL_REQUESTED','ORPHANED')
                 ORDER BY created_at,session_record_id",
            )
            .bind(worker_id)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query_as::query_as(
                "SELECT session_record_id FROM provider_sessions
                 WHERE state IN ('INTENT','ACTIVE','CANCEL_REQUESTED','ORPHANED')
                 ORDER BY created_at,session_record_id",
            )
            .fetch_all(&self.pool)
            .await?
        };
        let mut connection = self.pool.acquire().await?;
        let mut records = Vec::with_capacity(ids.len());
        for (id,) in ids {
            records.push(load_provider_session(&mut connection, &id).await?);
        }
        Ok(records)
    }

    pub async fn provider_session(
        &self,
        session_record_id: &str,
    ) -> Result<ProviderSessionRecord, Error> {
        let mut connection = self.pool.acquire().await?;
        load_provider_session(&mut connection, session_record_id).await
    }

    pub async fn provider_sessions(&self) -> Result<Vec<ProviderSessionRecord>, Error> {
        let ids: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT session_record_id FROM provider_sessions ORDER BY updated_at DESC LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut connection = self.pool.acquire().await?;
        let mut records = Vec::with_capacity(ids.len());
        for (id,) in ids {
            records.push(load_provider_session(&mut connection, &id).await?);
        }
        Ok(records)
    }

    pub async fn provider_sessions_for_attempt(
        &self,
        attempt_id: &str,
    ) -> Result<Vec<ProviderSessionRecord>, Error> {
        let ids: Vec<(String,)> = sqlx::query_as::query_as(
            "SELECT session_record_id FROM provider_sessions WHERE attempt_id=?1 ORDER BY created_at",
        )
        .bind(attempt_id)
        .fetch_all(&self.pool)
        .await?;
        let mut connection = self.pool.acquire().await?;
        let mut records = Vec::with_capacity(ids.len());
        for (id,) in ids {
            records.push(load_provider_session(&mut connection, &id).await?);
        }
        Ok(records)
    }
}

fn nullable(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}

/// Technical token ceilings for a subscription/ledger-bound provider turn.
/// These keep the legacy signed-integer reservation columns and their sums
/// finite; they are not productivity limits and are never enforced as such.
fn provider_turn_safe_token_bounds() -> Result<(i64, i64, i64), Error> {
    Ok((
        i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_INPUT_TOKENS)
            .map_err(|_| Error::Invalid("safe provider turn input bound"))?,
        i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS)
            .map_err(|_| Error::Invalid("safe provider turn output bound"))?,
        i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_TOTAL_TOKENS)
            .map_err(|_| Error::Invalid("safe provider turn total bound"))?,
    ))
}

async fn load_provider_session(
    connection: &mut SqliteConnection,
    id: &str,
) -> Result<ProviderSessionRecord, Error> {
    use sqlx::row::Row;
    let row = sqlx::query::query(
        "SELECT session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,
                state,COALESCE(provider_session_id,'') AS provider_session_id,
                COALESCE(provider_directory,'') AS provider_directory,
                COALESCE(turn_id,'') AS turn_id,input_tokens,output_tokens,
                total_tokens,cost_micros,usage_known,COALESCE(cleanup_receipt,'') AS cleanup_receipt,COALESCE(error,'') AS error,
                created_at,updated_at
         FROM provider_sessions WHERE session_record_id=?1",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?
    .ok_or(Error::NotFound)?;
    Ok(ProviderSessionRecord {
        session_record_id: row.try_get("session_record_id")?,
        attempt_id: row.try_get("attempt_id")?,
        worker_id: row.try_get("worker_id")?,
        generation: row.try_get("generation")?,
        provider: row.try_get("provider")?,
        model: row.try_get("model")?,
        provider_mode: row.try_get("provider_mode")?,
        state: row.try_get("state")?,
        provider_session_id: row.try_get("provider_session_id")?,
        provider_directory: row.try_get("provider_directory")?,
        turn_id: row.try_get("turn_id")?,
        input_tokens: u64::try_from(row.try_get::<i64, _>("input_tokens")?)
            .map_err(|_| Error::Invalid("stored provider input usage"))?,
        output_tokens: u64::try_from(row.try_get::<i64, _>("output_tokens")?)
            .map_err(|_| Error::Invalid("stored provider output usage"))?,
        total_tokens: u64::try_from(row.try_get::<i64, _>("total_tokens")?)
            .map_err(|_| Error::Invalid("stored provider total usage"))?,
        cost_micros: u64::try_from(row.try_get::<i64, _>("cost_micros")?)
            .map_err(|_| Error::Invalid("stored provider cost usage"))?,
        usage_known: row.try_get::<i64, _>("usage_known")? != 0,
        cleanup_receipt: row.try_get("cleanup_receipt")?,
        error: row.try_get("error")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    async fn fixture(max_input: i64) -> (std::path::PathBuf, Database) {
        fixture_with_authorization(max_input, false).await
    }

    async fn v2_fixture() -> (std::path::PathBuf, Database) {
        fixture_with_authorization(100, true).await
    }

    async fn fixture_with_authorization(
        max_input: i64,
        v2: bool,
    ) -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!(
            "factory-provider-session-{}.sqlite",
            Uuid::new_v4()
        ));
        let db = Database::open(&path).await.unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project','/fixture',?1,?2,'')",
        )
        .bind("a".repeat(40))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO actions VALUES ('action','project','objective','opencode','deepseek-v4.1-flash','R0','AUTHORIZED','hash',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let spec = r#"{"schema_version":1,"project_id":"project","repository":"/fixture","base_commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","objective":"objective","objective_sha256":"hash","provider":"opencode","model":"deepseek-v4.1-flash","allowed_paths":["src"],"checks":[{"id":"test","kind":"test","description":"test","command":["cargo","test"],"expectExit":0,"timeoutSecs":60}]}"#;
        sqlx::query::query(
            "INSERT INTO action_specs(action_id,spec_json,spec_sha256) VALUES ('action',?1,?2)",
        )
        .bind(spec)
        .bind(crate::db::sha256_hex(spec.as_bytes()))
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query("INSERT INTO campaigns VALUES ('campaign','action','AUTHORIZED',?1)")
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("INSERT INTO runs VALUES ('run','campaign','QUEUED',?1)")
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at) VALUES ('attempt','run','LEASED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        if v2 {
            let hash = "a".repeat(64);
            sqlx::query::query(
                "INSERT INTO standing_delegations
                 (id,principal_id,audit_id,project_id,revision,content_hash,content_json,
                  revoked_at,created_at,schema_version,authority_json,authority_sha256)
                 VALUES ('grant','test','audit','project',1,?1,'',NULL,?2,2,'{}',?1)",
            )
            .bind(&hash)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
            sqlx::query::query(
                "INSERT INTO delegation_usage(delegation_id,requests,sessions,attempts)
                 VALUES ('grant',0,0,0)",
            )
            .execute(&db.pool)
            .await
            .unwrap();
            sqlx::query::query(
                "INSERT INTO execution_policies
                 (policy_id,schema_version,authorization_id,monetary_envelope_id,scope_sha256,
                  progress_policy_json,operation_limits_json,policy_json,policy_sha256,created_at)
                 VALUES ('policy',2,'auth','envelope',?1,'{}','{}','{}',?1,?2)",
            )
            .bind(&hash)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
            sqlx::query::query(
                "INSERT INTO campaign_authorizations
                 (campaign_id,authorization_id,risk_class,execution_mode,actor,rationale,
                  authorized_paths_json,provider,model,provider_mode,delegation_id,
                  allowed_tools_json,created_at,schema_version,policy_id)
                 VALUES ('campaign','auth','R0','TRUSTED_LOCAL_PROVIDER','test','test','[\"src\"]',
                         'opencode','deepseek-v4.1-flash','build','grant',
                         '[\"write_file\",\"run_command\",\"gateway_call\"]',?1,2,'policy')",
            )
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        } else {
            sqlx::query::query(
                "INSERT INTO campaign_authorizations
                 (campaign_id,authorization_id,risk_class,execution_mode,actor,rationale,
                  authorized_paths_json,max_attempts,provider,model,provider_mode,delegation_id,
                  max_sessions,max_turns,max_input_tokens,max_output_tokens,max_cost_micros,
                  deadline_secs,allowed_tools_json,created_at)
                 VALUES ('campaign','auth','R0','TRUSTED_LOCAL_PROVIDER','test','test','[\"src\"]',1,
                         'opencode','deepseek-v4.1-flash','build','grant',1,1,?1,100,1000,30,'[]',?2)",
            )
            .bind(max_input)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        (path, db)
    }

    async fn insert_session(db: &Database, id: &str, attempt: &str) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO provider_sessions
             (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,state,
              created_at,updated_at)
             VALUES (?1,?2,'worker',1,'opencode','deepseek-v4.1-flash','build','INTENT',?3,?3)",
        )
        .bind(id)
        .bind(attempt)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    pub(super) async fn active_turn_fixture(
        max_input: i64,
    ) -> (std::path::PathBuf, Database, String) {
        let (path, db) = fixture(max_input).await;
        active_turn_fixture_with(db, path).await
    }

    async fn active_turn_fixture_v2() -> (std::path::PathBuf, Database, String) {
        let (path, db) = v2_fixture().await;
        active_turn_fixture_with(db, path).await
    }

    pub(super) async fn insert_reserved_turn(
        db: &Database,
        session_record_id: &str,
        reservation_id: &str,
        provider: &str,
        model: &str,
    ) {
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO provider_turn_reservations
             (reservation_id,session_record_id,attempt_id,generation,provider,model,
              max_input_tokens,max_output_tokens,max_total_tokens,max_cost_micros,
              request_sha256,state,expires_at_ms,created_at,updated_at,max_requests)
             VALUES (?1,?2,'attempt',1,?3,?4,100,100,200,1000,?5,'RESERVED',?6,?7,?7,1)",
        )
        .bind(reservation_id)
        .bind(session_record_id)
        .bind(provider)
        .bind(model)
        .bind("a".repeat(64))
        .bind(Utc::now().timestamp_millis() + 60_000)
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn insert_bound_test_turn(
        db: &Database,
        session_record_id: &str,
        reservation_id: &str,
        provider: &str,
        model: &str,
    ) {
        insert_reserved_turn(db, session_record_id, reservation_id, provider, model).await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO provider_turn_egress_requests
             (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
             VALUES (?1,?2,0,?3,?4,'/v1/chat/completions',100,?5)",
        )
        .bind(format!("egress-{reservation_id}"))
        .bind(reservation_id)
        .bind("b".repeat(64))
        .bind(model)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET actual_request_sha256=?1,requests_bound=1
             WHERE reservation_id=?2",
        )
        .bind("b".repeat(64))
        .bind(reservation_id)
        .execute(&db.pool)
        .await
        .unwrap();
    }

    async fn active_turn_fixture_with(
        db: Database,
        path: std::path::PathBuf,
    ) -> (std::path::PathBuf, Database, String) {
        let now = Utc::now().timestamp_millis();
        sqlx::query::query("INSERT INTO worker_leases VALUES ('attempt','worker',1,?1)")
            .bind(now + 60_000)
            .execute(&db.pool)
            .await
            .unwrap();
        insert_session(&db, "session-turn", "attempt").await;
        db.mark_provider_active("session-turn", "worker", 1, "ses_turn", "/tmp/turn")
            .await
            .unwrap();
        (path, db, "session-turn".into())
    }

    #[tokio::test]
    async fn v2_provider_turn_refuses_funding_before_monetary_prerequisites() {
        let (_path, db, session) = active_turn_fixture_v2().await;
        for _ in 0..2 {
            let error = db
                .authorize_provider_turn(&session, "worker", 1, 1_000, &"a".repeat(64), 1)
                .await
                .unwrap_err();
            assert!(
                matches!(
                    error,
                    Error::SubscriptionFunding(
                        crate::execution_policy::SubscriptionFundingRefusal::BindingRequired
                    )
                ),
                "a monetary prerequisite must not obscure missing subscription funding: {error:?}"
            );
        }
        assert!(
            db.progress_hold("campaign", "campaign")
                .await
                .unwrap()
                .is_some_and(|hold| hold.reason.contains("subscription funding")),
            "a V2 funding refusal must retain its truthful blocking progress hold"
        );
        let counts: (i64, i64, i64, i64) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM provider_turn_reservations),
                    (SELECT COUNT(*) FROM provider_turn_egress_requests),
                    (SELECT COUNT(*) FROM inference_reservations),
                    (SELECT COUNT(*) FROM progress_holds)",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            counts,
            (0, 0, 0, 1),
            "repeated refusal must not reserve, bind egress or duplicate the hold"
        );
        sqlx::query::query("UPDATE attempts SET status='QUEUED' WHERE id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(
            db.claim_assignment("worker-2", Utc::now().timestamp_millis(), 30_000)
                .await
                .unwrap()
                .is_none(),
            "the subscription funding hold must prevent repeated assignment"
        );
        db.close().await;
    }

    #[tokio::test]
    async fn provider_turn_refuses_quote_above_the_technical_ceiling_without_rows() {
        let (_path, db, session) = active_turn_fixture_v2().await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO provider_settings
             (provider,kind,model,base_url,auth_mode,credential_secret,
              credential_fingerprint,metadata_json,enabled,is_default,max_turns,max_input_tokens,
              max_output_tokens,max_cost_micros,input_micros_per_million,
              output_micros_per_million,revision,updated_at)
             VALUES ('opencode','openai-chat-completions','deepseek-v4.1-flash','http://127.0.0.1:9','api_key',
                     'cipher','fingerprint','',1,0,1,?1,100,1000,1000000,0,1,?2)",
        )
        .bind(i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_INPUT_TOKENS + 1).unwrap())
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        // A legacy provider setting freezes a token envelope above the shared
        // ceiling. The provider-turn path must apply the same check as
        // authorize_model_call before copying the quote into durable columns.
        db.create_inference_pricing_quote(&NewInferencePricingQuote {
            provider: "opencode".into(),
            model: "deepseek-v4.1-flash".into(),
            revision: 1,
            evidence_sha256: "e".repeat(64),
            actor: "operator".into(),
        })
        .await
        .unwrap();
        let envelope = db
            .create_inference_envelope(&NewInferenceEnvelope {
                request_id: "request-turn-ceiling".into(),
                project_id: "project".into(),
                authorized_micros: UsdMicros::new(20_000_000).unwrap(),
                actor: "operator".into(),
                scope_sha256: "a".repeat(64),
                evidence_sha256: "b".repeat(64),
                idempotency_key: "envelope-turn-ceiling".into(),
            })
            .await
            .unwrap();
        sqlx::query::query(
            "INSERT INTO inference_campaign_modes
             (campaign_id,mode,classified_at_ms,evidence_sha256)
             VALUES ('campaign','V2',?1,?2)",
        )
        .bind(Utc::now().timestamp_millis())
        .bind("c".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO inference_campaign_bindings(campaign_id,envelope_id,bound_at_ms)
             VALUES ('campaign',?1,?2)",
        )
        .bind(&envelope.envelope_id)
        .bind(Utc::now().timestamp_millis())
        .execute(&db.pool)
        .await
        .unwrap();
        db.admit_test_subscription_dispatch("campaign")
            .await
            .unwrap();

        let error = db
            .authorize_provider_turn(&session, "worker", 1, 100, &"a".repeat(64), 1)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Invalid(_)),
            "an oversized frozen quote must fail with the shared bounded error: {error:?}"
        );
        let counts: (i64, i64) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM provider_turn_reservations),
                    (SELECT COUNT(*) FROM inference_reservations)",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            counts,
            (0, 0),
            "refusal must precede every provider-turn and ledger write"
        );
        db.close().await;
    }

    #[tokio::test]
    async fn provider_egress_binding_refuses_over_ceiling_token_quote_without_rows() {
        let (_path, db, session) = active_turn_fixture(100).await;
        ledger_link_tests::setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-egress-token-ceiling",
            1_000,
        )
        .await;
        db.admit_test_subscription_dispatch("campaign")
            .await
            .unwrap();
        insert_reserved_turn(
            &db,
            &session,
            "reserved-egress-ceiling",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        // Replace the trusted quote with a newer revision whose cost is well
        // under the monetary ceiling but whose output token envelope is above
        // the shared token ceiling. The egress binding must draw the same
        // boundary as a direct ledger reservation and roll back its intent.
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE provider_settings
             SET max_input_tokens=1000000,max_output_tokens=?1,max_cost_micros=?2,
                 revision=2,updated_at=?3
             WHERE provider='opencode'",
        )
        .bind(
            i64::try_from(crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS + 1).unwrap(),
        )
        .bind(2_000_001_i64)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        db.create_inference_pricing_quote(&NewInferencePricingQuote {
            provider: "opencode".into(),
            model: "deepseek-v4.1-flash".into(),
            revision: 2,
            evidence_sha256: "f".repeat(64),
            actor: "operator".into(),
        })
        .await
        .unwrap();

        let error = db
            .bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "reserved-egress-ceiling".into(),
                session_record_id: session,
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "b".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 123,
                sequence: 0,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::Invalid(_)),
            "provider egress must inherit the ledger token ceiling: {error:?}"
        );
        let counts: (i64, i64, i64, i64) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM provider_turn_egress_requests
                     WHERE reservation_id='reserved-egress-ceiling'),
                    (SELECT COUNT(*) FROM provider_turn_ledger_requests
                     WHERE reservation_id='reserved-egress-ceiling'),
                    (SELECT COUNT(*) FROM inference_reservations),
                    (SELECT requests_bound FROM provider_turn_reservations
                     WHERE reservation_id='reserved-egress-ceiling')",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            counts,
            (0, 0, 0, 0),
            "the refused egress binding must leave no durable intent or reservation"
        );
        db.close().await;
    }

    #[tokio::test]
    async fn legacy_provider_accounting_folds_near_i64_rows_without_sql_overflow() {
        let (path, db, session) = active_turn_fixture(100).await;
        let now = Utc::now().to_rfc3339();
        let legacy = i64::MAX / 2;
        for index in 0..3 {
            let attempt = format!("legacy-attempt-{index}");
            sqlx::query::query(
                "INSERT INTO attempts(id,run_id,status,created_at)
                 VALUES (?1,'run','ACCEPTED',?2)",
            )
            .bind(&attempt)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
            sqlx::query::query(
                "INSERT INTO provider_sessions
                 (session_record_id,attempt_id,worker_id,generation,provider,model,provider_mode,
                  state,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
                  created_at,updated_at)
                 VALUES (?1,?2,'worker',1,'opencode','deepseek-v4.1-flash','build','COMPLETED',
                         ?3,?3,?3,?3,1,?4,?4)",
            )
            .bind(format!("legacy-session-{index}"))
            .bind(&attempt)
            .bind(legacy)
            .bind(&now)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        db.admit_test_subscription_dispatch("campaign")
            .await
            .unwrap();
        // The V1 budget path used SQL SUM() and failed with a database error
        // once these rows were aggregated. It must stay finite and fail closed.
        let error = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
            .await
            .unwrap_err();
        assert!(
            matches!(&error, Error::Forbidden(message) if message.contains("budget is exhausted")),
            "legacy usage must exhaust the remaining budget, not overflow SQL: {error:?}"
        );
        let reservations: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations.0, 0);

        // The terminal settlement path uses the same streaming fold and must
        // also accept the legacy history without raising `integer overflow`.
        let record = db
            .record_provider_terminal(&ProviderTerminal {
                session_record_id: session,
                worker_id: "worker".into(),
                generation: 1,
                state: "COMPLETED".into(),
                provider_session_id: "ses_turn".into(),
                turn_id: "turn".into(),
                input_tokens: 1,
                output_tokens: 1,
                total_tokens: 2,
                cost_micros: 1,
                usage_known: true,
                cleanup_receipt: "session_delete_verified_absent".into(),
                error: String::new(),
            })
            .await
            .unwrap();
        assert_eq!(record.state, "COMPLETED");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn funding_storage_failure_does_not_become_a_durable_policy_refusal() {
        let (_path, db, session) = active_turn_fixture_v2().await;
        sqlx::query::query("DROP TABLE subscription_funding_policies")
            .execute(&db.pool)
            .await
            .unwrap();
        let error = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Sqlx(_)), "{error:?}");
        assert!(
            db.progress_hold("campaign", "campaign")
                .await
                .unwrap()
                .is_none()
        );
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0);
        db.close().await;
    }

    #[tokio::test]
    async fn provider_turn_refuses_subscription_proposal_before_reservation() {
        let (_path, db, session) = active_turn_fixture_v2().await;
        // Simulate a stale/partially migrated state that the normal immutable
        // triggers prevent. Runtime admission must still fail closed if the
        // subscription record is present beside an executable authorization.
        sqlx::query::query("DROP TRIGGER subscription_funding_policy_requires_unapproved_campaign")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("DROP TRIGGER campaign_authorization_excludes_subscription_proposal")
            .execute(&db.pool)
            .await
            .unwrap();
        let policy_json = r#"{"funding":{"kind":"SUBSCRIPTION"}}"#;
        sqlx::query::query(
            "INSERT INTO subscription_funding_policies
             (campaign_id,authorization_id,policy_json,policy_sha256,state,reason,
              observed_at_ms,resets_at_ms,created_at_ms,updated_at_ms)
             VALUES ('campaign','subscription-auth',?1,?2,'DISABLED',NULL,1,NULL,1,1)",
        )
        .bind(policy_json)
        .bind("a".repeat(64))
        .execute(&db.pool)
        .await
        .unwrap();

        let error = db
            .authorize_provider_turn(&session, "worker", 1, 1_000, &"a".repeat(64), 1)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::SubscriptionFunding(_)),
            "a subscription proposal cannot authorize Worker egress without runtime admission: {error:?}"
        );
        let reservations: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations.0, 0, "refusal must precede reservation");
    }

    #[tokio::test]
    async fn provider_turn_refuses_when_subscription_funding_evidence_is_absent() {
        let (_path, db, session) = active_turn_fixture(100).await;
        let error = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::SubscriptionFunding(_)),
            "missing subscription evidence must not fall through to legacy billing: {error:?}"
        );
        let reservations: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations.0, 0, "refusal must precede reservation");
    }

    #[tokio::test]
    async fn provider_egress_binding_refuses_missing_subscription_evidence() {
        let (_path, db, session) = active_turn_fixture(100).await;
        let now = Utc::now().to_rfc3339();
        let now_ms = Utc::now().timestamp_millis();
        sqlx::query::query(
            "INSERT INTO provider_turn_reservations
             (reservation_id,session_record_id,attempt_id,generation,provider,model,
              max_input_tokens,max_output_tokens,max_total_tokens,max_cost_micros,
              request_sha256,state,expires_at_ms,created_at,updated_at)
             VALUES ('stale-subscription-turn',?1,'attempt',1,'opencode',
                     'deepseek-v4.1-flash',100,50,150,1000,?2,'RESERVED',?3,?4,?4)",
        )
        .bind(&session)
        .bind("a".repeat(64))
        .bind(now_ms + 60_000)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();

        let error = db
            .bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "stale-subscription-turn".into(),
                session_record_id: session,
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "b".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 100,
                sequence: 0,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::SubscriptionFunding(_)),
            "Worker egress must recheck funding before binding an external request: {error:?}"
        );
        let bound: (i64, i64) = sqlx::query_as::query_as(
            "SELECT requests_bound,
                    (SELECT COUNT(*) FROM provider_turn_egress_requests
                     WHERE reservation_id='stale-subscription-turn')
             FROM provider_turn_reservations WHERE reservation_id='stale-subscription-turn'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(bound, (0, 0), "refusal must precede egress binding");
    }

    #[tokio::test]
    async fn v2_provider_tool_events_have_no_lifetime_turn_cap() {
        let (_path, db, session) = active_turn_fixture_v2().await;
        for index in 0..64 {
            db.record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: session.clone(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: format!("call-{index}"),
                tool: "run_command".into(),
                decision: "REQUEST".into(),
                detail: "bounded tool request".into(),
                check: None,
            })
            .await
            .unwrap();
        }
        let count: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM provider_tool_events WHERE session_record_id=?1 AND decision='REQUEST'",
        )
        .bind(&session)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(count.0, 64);
        db.close().await;
    }

    #[tokio::test]
    async fn provider_profile_requires_live_v2_assignment_and_lease_fence() {
        let (_path, db, _session) = active_turn_fixture_v2().await;
        let now_ms = Utc::now().timestamp_millis();
        assert_eq!(
            db.assigned_provider_route("worker", "attempt", 1, now_ms)
                .await
                .unwrap(),
            ("opencode".into(), "deepseek-v4.1-flash".into())
        );
        assert_eq!(
            db.assigned_provider_grant("worker", "attempt", 1, now_ms)
                .await
                .unwrap()
                .allowed_tools,
            vec!["write_file", "run_command", "gateway_call"]
        );

        sqlx::query::query("UPDATE attempts SET status='CANDIDATE_READY' WHERE id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            db.assigned_provider_route("worker", "attempt", 1, now_ms)
                .await,
            Err(Error::Forbidden(_))
        ));

        sqlx::query::query("UPDATE attempts SET status='LEASED' WHERE id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("UPDATE campaigns SET status='CANCELLED' WHERE id='campaign'")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            db.assigned_provider_route("worker", "attempt", 1, now_ms)
                .await,
            Err(Error::Forbidden(_))
        ));

        sqlx::query::query("UPDATE campaigns SET status='AUTHORIZED' WHERE id='campaign'")
            .execute(&db.pool)
            .await
            .unwrap();
        sqlx::query::query("UPDATE worker_leases SET expires_at_ms=1 WHERE attempt_id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            db.assigned_provider_route("worker", "attempt", 1, now_ms)
                .await,
            Err(Error::Forbidden(_))
        ));
        db.close().await;
    }

    #[tokio::test]
    async fn provider_turn_binding_binds_the_exact_request_and_requires_operator_release() {
        let (_path, db, session) = active_turn_fixture(100).await;
        insert_reserved_turn(
            &db,
            &session,
            "reserved-binding",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        let error = db
            .bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "reserved-binding".into(),
                session_record_id: session.clone(),
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "b".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 123,
                sequence: 0,
            })
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::SubscriptionFunding(_)),
            "verified subscription evidence is required: {error:?}"
        );
        let bound: (i64, i64) = sqlx::query_as::query_as(
            "SELECT requests_bound,(SELECT COUNT(*) FROM provider_turn_egress_requests WHERE reservation_id='reserved-binding') FROM provider_turn_reservations WHERE reservation_id='reserved-binding'",
        ).fetch_one(&db.pool).await.unwrap();
        assert_eq!(
            bound,
            (0, 0),
            "funding refusal must precede binding and dispatch intent"
        );
        db.release_provider_turn("reserved-binding", &session, "worker", 1, "not dispatched")
            .await
            .unwrap();
        let state: (String,) = sqlx::query_as::query_as(
            "SELECT state FROM provider_turn_reservations WHERE reservation_id='reserved-binding'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state.0, "RELEASED");
    }

    #[tokio::test]
    async fn provider_turn_binding_rejects_wrong_identity_scope_and_expiry() {
        let (_path, db, session) = active_turn_fixture(1000).await;
        insert_reserved_turn(
            &db,
            &session,
            "reserved-identity",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        let bind = |model: &str, worker: &str, generation: i64| ProviderTurnBindingInput {
            reservation_id: "reserved-identity".into(),
            session_record_id: session.clone(),
            worker_id: worker.into(),
            generation,
            request_sha256: "b".repeat(64),
            model: model.into(),
            path: "/v1/chat/completions".into(),
            body_bytes: 123,
            sequence: 0,
        };
        for input in [
            bind("other-model", "worker", 1),
            bind("deepseek-v4.1-flash", "other-worker", 1),
            bind("deepseek-v4.1-flash", "worker", 2),
        ] {
            assert!(matches!(
                db.bind_provider_turn(&input).await,
                Err(Error::Forbidden(_))
            ));
        }
        let mut wrong_path = bind("deepseek-v4.1-flash", "worker", 1);
        wrong_path.path = "/v1/embeddings".into();
        assert!(matches!(
            db.bind_provider_turn(&wrong_path).await,
            Err(Error::Invalid(_))
        ));
        let mut wrong_session = bind("deepseek-v4.1-flash", "worker", 1);
        wrong_session.session_record_id = "other-session".into();
        assert!(matches!(
            db.bind_provider_turn(&wrong_session).await,
            Err(Error::Forbidden(_))
        ));
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET provider='codex' WHERE reservation_id='reserved-identity'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        assert!(
            matches!(
                db.bind_provider_turn(&bind("deepseek-v4.1-flash", "worker", 1))
                    .await,
                Err(Error::Forbidden(_))
            ),
            "reservation provider must remain bound to the active session provider"
        );
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET provider='opencode' WHERE reservation_id='reserved-identity'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let valid = bind("deepseek-v4.1-flash", "worker", 1);
        assert!(matches!(
            db.bind_provider_turn(&valid).await,
            Err(Error::SubscriptionFunding(_))
        ));
        sqlx::query::query("UPDATE provider_turn_reservations SET expires_at_ms=1 WHERE reservation_id='reserved-identity'").execute(&db.pool).await.unwrap();
        assert!(matches!(
            db.bind_provider_turn(&valid).await,
            Err(Error::Forbidden(_))
        ));
        let egress: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_egress_requests")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(egress.0, 0);
    }

    #[tokio::test]
    async fn unknown_turn_usage_leaves_the_bound_reservation_reserved() {
        let (_path, db, session) = active_turn_fixture(100).await;
        insert_bound_test_turn(
            &db,
            &session,
            "unknown-usage",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        let result = db
            .settle_provider_turn(&ProviderTurnUsage {
                reservation_id: "unknown-usage".into(),
                worker_id: "worker".into(),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_micros: 0,
                usage_known: false,
            })
            .await;
        assert!(
            matches!(result, Err(Error::Forbidden(_))),
            "unknown usage must remain unreconciled: {result:?}"
        );
        let state: (String,) = sqlx::query_as::query_as(
            "SELECT state FROM provider_turn_reservations WHERE reservation_id='unknown-usage'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state.0, "RESERVED");
        db.resolve_provider_turn_reservation("unknown-usage", "operator", "unknown usage")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn failed_terminal_preserves_prior_settled_session_usage() {
        let (_path, db, session) = active_turn_fixture(100).await;
        insert_reserved_turn(
            &db,
            &session,
            "settled-before-failure",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        db.settle_provider_turn(&ProviderTurnUsage {
            reservation_id: "settled-before-failure".into(),
            worker_id: "worker".into(),
            input_tokens: 4,
            output_tokens: 20,
            total_tokens: 24,
            cost_micros: 100,
            usage_known: true,
        })
        .await
        .unwrap();
        db.record_provider_terminal(&ProviderTerminal {
            session_record_id: session.clone(),
            worker_id: "worker".into(),
            generation: 1,
            state: "FAILED".into(),
            provider_session_id: "ses_prior".into(),
            turn_id: String::new(),
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            cost_micros: 0,
            usage_known: false,
            cleanup_receipt: "sandbox_process_terminated_verified".into(),
            error: "failed after one settled turn".into(),
        })
        .await
        .unwrap();
        let (input, output, total, cost): (i64, i64, i64, i64) = sqlx::query_as::query_as(
            "SELECT input_tokens,output_tokens,total_tokens,cost_micros FROM provider_sessions WHERE session_record_id=?1",
        ).bind(&session).fetch_one(&db.pool).await.unwrap();
        assert_eq!((input, output, total, cost), (4, 20, 24, 100));
    }

    #[tokio::test]
    async fn subscription_only_admission_refuses_without_verified_funding_but_settlement_is_idempotent()
     {
        let (_path, db, session) = active_turn_fixture(10).await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "no verified subscription route is available: {result:?}"
        );
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0, "refusal precedes budget reservation");
        let (_path, db, session) = active_turn_fixture(10).await;
        insert_reserved_turn(
            &db,
            &session,
            "settlement-idempotency",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        let usage = ProviderTurnUsage {
            reservation_id: "settlement-idempotency".into(),
            worker_id: "worker".into(),
            input_tokens: 4,
            output_tokens: 20,
            total_tokens: 24,
            cost_micros: 100,
            usage_known: true,
        };
        db.settle_provider_turn(&usage).await.unwrap();
        db.settle_provider_turn(&usage).await.unwrap();
        let mut conflicting = usage;
        conflicting.output_tokens = 21;
        assert!(matches!(
            db.settle_provider_turn(&conflicting).await,
            Err(Error::Conflict(_))
        ));
    }

    #[tokio::test]
    async fn repeated_turn_admission_refuses_without_verified_funding() {
        let (_path, db, session) = active_turn_fixture(10).await;
        for _ in 0..2 {
            assert!(matches!(
                db.authorize_provider_turn(&session, "worker", 1, 10, &"a".repeat(64), 1)
                    .await,
                Err(Error::SubscriptionFunding(_))
            ));
        }
        let reservations: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(
            reservations.0, 0,
            "concurrent/unreliable funding cannot reserve budget"
        );
    }

    #[tokio::test]
    async fn unknown_turn_usage_fails_closed() {
        let (_path, db, session) = active_turn_fixture(10).await;
        insert_reserved_turn(
            &db,
            &session,
            "unknown-session-usage",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        let result = db
            .settle_provider_turn(&ProviderTurnUsage {
                reservation_id: "unknown-session-usage".into(),
                worker_id: "worker".into(),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_micros: 0,
                usage_known: false,
            })
            .await;
        assert!(matches!(result, Err(Error::Forbidden(_))));
        let state: (String,) = sqlx::query_as::query_as(
            "SELECT state FROM provider_sessions WHERE session_record_id='session-turn'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state.0, "ACTIVE");
        let reservation: (String,) = sqlx::query_as::query_as("SELECT state FROM provider_turn_reservations WHERE reservation_id='unknown-session-usage'").fetch_one(&db.pool).await.unwrap();
        assert_eq!(reservation.0, "RESERVED");
    }

    #[tokio::test]
    async fn failed_terminal_requires_a_cleanup_receipt() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-failed-cleanup", "attempt").await;
        let result = db
            .record_provider_terminal(&ProviderTerminal {
                session_record_id: "session-failed-cleanup".into(),
                worker_id: "worker".into(),
                generation: 1,
                state: "FAILED".into(),
                provider_session_id: String::new(),
                turn_id: String::new(),
                input_tokens: 0,
                output_tokens: 0,
                total_tokens: 0,
                cost_micros: 0,
                usage_known: false,
                cleanup_receipt: String::new(),
                error: "failed".into(),
            })
            .await;
        assert!(matches!(result, Err(Error::Forbidden(_))), "{result:?}");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn terminal_evidence_requires_cleanup_and_records_budget_as_telemetry() {
        let (path, db) = fixture(5).await;
        insert_session(&db, "session-budget", "attempt").await;
        let result = db
            .record_provider_terminal(&ProviderTerminal {
                session_record_id: "session-budget".into(),
                worker_id: "worker".into(),
                generation: 1,
                state: "COMPLETED".into(),
                provider_session_id: "ses_budget".into(),
                turn_id: "msg_budget".into(),
                input_tokens: 10,
                output_tokens: 20,
                total_tokens: 30,
                cost_micros: 100,
                usage_known: true,
                cleanup_receipt: "deleted:404".into(),
                error: String::new(),
            })
            .await;
        assert!(
            result.is_ok(),
            "legacy token caps are telemetry, not failure: {result:?}"
        );
        let (state, input, cleanup): (String, i64, Option<String>) =
            sqlx::query_as::query_as(
                "SELECT state,input_tokens,cleanup_receipt FROM provider_sessions WHERE session_record_id='session-budget'",
            )
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(state, "COMPLETED");
        assert_eq!(input, 10);
        assert_eq!(cleanup.as_deref(), Some("deleted:404"));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn codex_egress_binding_refuses_without_subscription_evidence() {
        let (_path, db, session) = active_turn_fixture(100).await;
        sqlx::query::query("UPDATE provider_sessions SET provider='codex',model='gpt-6-luna' WHERE session_record_id=?1").bind(&session).execute(&db.pool).await.unwrap();
        insert_reserved_turn(&db, &session, "codex-sequence", "codex", "gpt-6-luna").await;
        for sequence in [0] {
            let result = db
                .bind_provider_turn(&ProviderTurnBindingInput {
                    reservation_id: "codex-sequence".into(),
                    session_record_id: session.clone(),
                    worker_id: "worker".into(),
                    generation: 1,
                    request_sha256: "b".repeat(64),
                    model: "gpt-6-luna".into(),
                    path: "/v1/responses".into(),
                    body_bytes: 123,
                    sequence,
                })
                .await;
            assert!(
                matches!(result, Err(Error::SubscriptionFunding(_))),
                "subscription refusal precedes egress binding: {result:?}"
            );
        }
        let (bound, egress): (i64, i64) = sqlx::query_as::query_as("SELECT requests_bound,(SELECT COUNT(*) FROM provider_turn_egress_requests WHERE reservation_id='codex-sequence') FROM provider_turn_reservations WHERE reservation_id='codex-sequence'").fetch_one(&db.pool).await.unwrap();
        assert_eq!((bound, egress), (0, 0));
    }

    #[tokio::test]
    async fn funding_refusal_does_not_mutate_expired_reservation() {
        let (_path, db, session) = active_turn_fixture(100).await;
        insert_reserved_turn(
            &db,
            &session,
            "expired-unbound",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        sqlx::query::query("UPDATE provider_turn_reservations SET expires_at_ms=1 WHERE reservation_id='expired-unbound'").execute(&db.pool).await.unwrap();
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"b".repeat(64), 1)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "funding remains the first dispatch gate: {result:?}"
        );
        let state: (String,) = sqlx::query_as::query_as(
            "SELECT state FROM provider_turn_reservations WHERE reservation_id='expired-unbound'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            state.0, "RESERVED",
            "the denied route must not mutate existing reservation evidence"
        );
    }

    #[tokio::test]
    async fn opencode_multiple_requests_reach_the_funding_gate() {
        let (_path, db, session) = active_turn_fixture(100).await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 8)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "the provider-specific rejection is gone; funding remains the first dispatch gate: {result:?}"
        );
    }

    #[tokio::test]
    async fn dynamic_tool_events_are_unique_without_a_lifetime_turn_budget() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-tools", "attempt").await;
        db.mark_provider_active("session-tools", "worker", 1, "ses_tools", "/tmp/tools")
            .await
            .unwrap();
        for index in 0..8 {
            db.record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-tools".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: format!("call-{index}"),
                tool: "write_file".into(),
                decision: "REQUEST".into(),
                detail: "requested".into(),
                check: None,
            })
            .await
            .unwrap();
        }
        // There is no lifetime `max_turns * 8` allowance. The call beyond the
        // former budget succeeds; per-request capacity and tool timeouts are
        // enforced by the operation loop instead.
        db.record_provider_tool_event(&ProviderToolEventInput {
            session_record_id: "session-tools".into(),
            worker_id: "worker".into(),
            generation: 1,
            call_id: "call-over-former-budget".into(),
            tool: "write_file".into(),
            decision: "REQUEST".into(),
            detail: "requested".into(),
            check: None,
        })
        .await
        .unwrap();
        assert!(matches!(
            db.record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-tools".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: "call-0".into(),
                tool: "write_file".into(),
                decision: "REQUEST".into(),
                detail: "duplicate".into(),
                check: None,
            })
            .await,
            Err(Error::Conflict(_))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn execution_check_receipts_bind_the_frozen_command_and_candidate() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-check", "attempt").await;
        db.mark_provider_active("session-check", "worker", 1, "ses_check", "/tmp/check")
            .await
            .unwrap();
        let record = db
            .record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-check".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: "check-call".into(),
                tool: "run_command".into(),
                decision: "RESULT".into(),
                detail: "exit=Some(0)".into(),
                check: Some(ExecutionCheckInput {
                    command: vec!["cargo".into(), "test".into()],
                    candidate_sha256: "c".repeat(64),
                    candidate_commit_sha: None,
                    candidate_tree_sha: None,
                    exit_code: Some(0),

                    environment_revision_sha256: String::new(),
                    environment_revision_seq: 0,
                }),
            })
            .await
            .unwrap();
        let receipt = record.execution_check.expect("execution receipt");
        assert_eq!(receipt.suite, "check:cargo\u{0}test");
        assert_eq!(receipt.outcome, "PASS");
        assert_eq!(receipt.candidate_sha256, "c".repeat(64));
        assert_eq!(receipt.result_sha256.len(), 64);

        let missing = db
            .record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-check".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: "check-missing".into(),
                tool: "run_command".into(),
                decision: "RESULT".into(),
                detail: "exit=Some(0)".into(),
                check: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(missing, Error::Forbidden(_)), "{missing:?}");

        let false_command = db
            .record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-check".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: "check-false".into(),
                tool: "run_command".into(),
                decision: "RESULT".into(),
                detail: "exit=Some(0)".into(),
                check: Some(ExecutionCheckInput {
                    command: vec!["false".into()],
                    candidate_sha256: "c".repeat(64),
                    candidate_commit_sha: None,
                    candidate_tree_sha: None,
                    exit_code: Some(0),

                    environment_revision_sha256: String::new(),
                    environment_revision_seq: 0,
                }),
            })
            .await
            .unwrap_err();
        assert!(
            matches!(false_command, Error::Forbidden(_)),
            "{false_command:?}"
        );

        let bad_candidate = db
            .record_provider_tool_event(&ProviderToolEventInput {
                session_record_id: "session-check".into(),
                worker_id: "worker".into(),
                generation: 1,
                call_id: "check-bad-candidate".into(),
                tool: "run_command".into(),
                decision: "RESULT".into(),
                detail: "exit=Some(0)".into(),
                check: Some(ExecutionCheckInput {
                    command: vec!["cargo".into(), "test".into()],
                    candidate_sha256: "not-a-digest".into(),
                    candidate_commit_sha: None,
                    candidate_tree_sha: None,
                    exit_code: Some(0),

                    environment_revision_sha256: String::new(),
                    environment_revision_seq: 0,
                }),
            })
            .await
            .unwrap_err();
        assert!(
            matches!(bad_candidate, Error::Invalid(_)),
            "{bad_candidate:?}"
        );
        // A rejected execution check must not persist a provider tool event.
        // The recorded flake followed a rejected check that had already
        // written: its rollback was queued asynchronously while the next
        // transaction attempted a deferred read-to-write upgrade.
        let (events,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM provider_tool_events WHERE session_record_id='session-check'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(events, 1);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn rejected_execution_checks_never_race_the_next_writer() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-race", "attempt").await;
        db.mark_provider_active("session-race", "worker", 1, "ses_race", "/tmp/race")
            .await
            .unwrap();
        let db = std::sync::Arc::new(db);
        let mut accepted = 0_i64;
        for index in 0..24 {
            let invalid_call = format!("invalid-{index}");
            let valid_call = format!("valid-{index}");
            let invalid = {
                let db = db.clone();
                async move {
                    db.record_provider_tool_event(&ProviderToolEventInput {
                        session_record_id: "session-race".into(),
                        worker_id: "worker".into(),
                        generation: 1,
                        call_id: invalid_call,
                        tool: "run_command".into(),
                        decision: "RESULT".into(),
                        detail: "exit=Some(0)".into(),
                        check: Some(ExecutionCheckInput {
                            command: vec!["false".into()],
                            candidate_sha256: "c".repeat(64),
                            candidate_commit_sha: None,
                            candidate_tree_sha: None,
                            exit_code: Some(0),

                            environment_revision_sha256: String::new(),
                            environment_revision_seq: 0,
                        }),
                    })
                    .await
                }
            };
            let valid = {
                let db = db.clone();
                async move {
                    db.record_provider_tool_event(&ProviderToolEventInput {
                        session_record_id: "session-race".into(),
                        worker_id: "worker".into(),
                        generation: 1,
                        call_id: valid_call,
                        tool: "run_command".into(),
                        decision: "RESULT".into(),
                        detail: "exit=Some(0)".into(),
                        check: Some(ExecutionCheckInput {
                            command: vec!["cargo".into(), "test".into()],
                            candidate_sha256: "c".repeat(64),
                            candidate_commit_sha: None,
                            candidate_tree_sha: None,
                            exit_code: Some(0),

                            environment_revision_sha256: String::new(),
                            environment_revision_seq: 0,
                        }),
                    })
                    .await
                }
            };
            // The per-database write gate serializes these in-process writers,
            // so this exercises ordering after a rejected call rather than
            // cross-process SQLite contention.
            let (invalid, valid) = tokio::join!(invalid, valid);
            let invalid = invalid.expect_err("the frozen check does not include `false`");
            assert!(
                matches!(invalid, Error::Forbidden(_)),
                "unexpected invalid outcome: {invalid:?}"
            );
            valid.expect("valid execution checks must not fail with Busy");
            accepted += 1;
        }
        let (events,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM provider_tool_events WHERE session_record_id='session-race'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(events, accepted);
        let (receipts,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM execution_check_receipts WHERE session_record_id='session-race'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(receipts, accepted);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn unresolved_provider_session_blocks_replacement_dispatch() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-unresolved", "attempt").await;
        sqlx::query::query("UPDATE attempts SET status='QUEUED' WHERE id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        let result = db
            .claim_assignment("worker", Utc::now().timestamp_millis(), 60_000)
            .await;
        assert!(matches!(result, Err(Error::Forbidden(_))), "{result:?}");
        let (leases,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM worker_leases WHERE attempt_id='attempt'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(leases, 0);
        let (status,): (String,) =
            sqlx::query_as::query_as("SELECT status FROM attempts WHERE id='attempt'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(status, "QUEUED");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn completed_without_cleanup_is_rejected_before_mutation() {
        let (path, db) = fixture(100).await;
        insert_session(&db, "session-cleanup", "attempt").await;
        let result = db
            .record_provider_terminal(&ProviderTerminal {
                session_record_id: "session-cleanup".into(),
                worker_id: "worker".into(),
                generation: 1,
                state: "COMPLETED".into(),
                provider_session_id: "ses_cleanup".into(),
                turn_id: "msg_cleanup".into(),
                input_tokens: 1,
                output_tokens: 1,
                total_tokens: 2,
                cost_micros: 1,
                usage_known: true,
                cleanup_receipt: String::new(),
                error: String::new(),
            })
            .await;
        assert!(matches!(result, Err(Error::Forbidden(_))), "{result:?}");
        let (state,): (String,) = sqlx::query_as::query_as(
            "SELECT state FROM provider_sessions WHERE session_record_id='session-cleanup'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state, "INTENT");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn delegation_revocation_fences_the_active_provider_session_and_lease() {
        use crate::lead::{ObjectiveClass, ProviderRoute, RiskClass, StandingDelegation};

        let (path, db, session) = active_turn_fixture(100).await;
        let mut grant = StandingDelegation {
            id: "grant".into(),
            principal_id: "owner".into(),
            audit_id: "audit".into(),
            project_id: "project".into(),
            revision: 1,
            content_hash: String::new(),
            objective_classes: vec![ObjectiveClass::Maintenance],
            allowed_paths: vec!["src".into()],
            capabilities: vec!["repository-edit".into(), "generic-toolchain".into()],
            risk_classes: vec![RiskClass::R0],
            autonomous_start: false,
            autonomous_risk_classes: Vec::new(),
            route: ProviderRoute {
                provider: "opencode".into(),
                model: "deepseek-v4.1-flash".into(),
                mode: "build".into(),
            },
            max_attempts: 1,
            max_timeout_secs: 600,
            max_repair_cycles: 0,
            max_wall_clock_secs: 1_800,
            max_parallel: 1,
            max_sessions: 1,
            max_requests: 8,
            max_cumulative_sessions: 1,
            max_cumulative_attempts: 1,
            expires_at: Utc::now() + chrono::Duration::days(1),
            revoked_at: None,
        };
        grant.content_hash = grant.compute_content_hash();
        db.create_standing_delegation(&grant, "revocation-grant")
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,
              project_config_hash,state,campaign_id,created_at,updated_at)
             VALUES ('request','project','action','grant','objective',?1,?1,'RUNNING','campaign',?2,?2)",
        )
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();

        assert_eq!(db.provider_session(&session).await.unwrap().state, "ACTIVE");
        let revoked = db
            .revoke_standing_delegation("grant", Utc::now())
            .await
            .unwrap();
        assert!(revoked.revoked_at.is_some());
        let (lead_state,): (String,) =
            sqlx::query_as::query_as("SELECT state FROM lead_requests WHERE id='request'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(lead_state, "BLOCKED");

        let (state, error): (String, Option<String>) = sqlx::query_as::query_as(
            "SELECT state,error FROM provider_sessions WHERE session_record_id=?1",
        )
        .bind(&session)
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(state, "CANCEL_REQUESTED");
        assert!(error.unwrap_or_default().contains("delegation revoked"));

        let (leases,): (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM worker_leases WHERE attempt_id='attempt'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(leases, 0);
        let (campaign,): (String,) =
            sqlx::query_as::query_as("SELECT status FROM campaigns WHERE id='campaign'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(campaign, "CANCELLED");
        let (attempt,): (String,) =
            sqlx::query_as::query_as("SELECT status FROM attempts WHERE id='attempt'")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(attempt, "CANCELLED");
        assert!(
            db.authorize_provider_turn(&session, "worker", 1, 100, &"a".repeat(64), 1)
                .await
                .is_err()
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderToolEventInput {
    pub session_record_id: String,
    pub worker_id: String,
    pub generation: i64,
    pub call_id: String,
    pub tool: String,
    pub decision: String,
    pub detail: String,
    /// Present for `run_command` RESULTS. Core validates the command against
    /// the frozen Attempt spec and records an immutable execution receipt.
    #[serde(default)]
    pub check: Option<super::execution_receipts::ExecutionCheckInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderToolEventRecord {
    pub session_record_id: String,
    pub sequence: i64,
    pub call_id: String,
    pub tool: String,
    pub decision: String,
    pub detail: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_check: Option<super::execution_receipts::ExecutionCheckReceiptRecord>,
}

impl Database {
    pub async fn record_provider_tool_event(
        &self,
        input: &ProviderToolEventInput,
    ) -> Result<ProviderToolEventRecord, Error> {
        if input.call_id.trim().is_empty()
            || input.tool.trim().is_empty()
            || !matches!(
                input.decision.as_str(),
                "REQUEST" | "ALLOW" | "DENY" | "RESULT" | "ERROR"
            )
        {
            return Err(Error::Invalid("provider tool event"));
        }
        let _write = self.write_lock.lock().await;
        // `BEGIN` is deferred in SQLite: a read followed by a write upgrades
        // the snapshot and can fail with BUSY_SNAPSHOT, which bypasses the busy
        // handler. Writer transactions take the reserved lock up front.
        let mut connection = self.pool.acquire().await?;
        let mut transaction = Connection::begin_with(&mut *connection, "BEGIN IMMEDIATE").await?;
        let outcome = Self::record_provider_tool_event_in_tx(&mut transaction, input).await;
        match outcome {
            Ok(record) => {
                transaction.commit().await?;
                Ok(record)
            }
            Err(error) => {
                // Await the rollback so the write lock is released before any
                // queued writer observes the failed attempt.
                transaction.rollback().await?;
                Err(error)
            }
        }
    }

    async fn record_provider_tool_event_in_tx(
        transaction: &mut Transaction<'_, sqlx_sqlite::Sqlite>,
        input: &ProviderToolEventInput,
    ) -> Result<ProviderToolEventRecord, Error> {
        let row: Option<(String, i64)> = sqlx::query_as::query_as(
            "SELECT worker_id,generation FROM provider_sessions
             WHERE session_record_id=?1 AND state IN ('ACTIVE','CANCEL_REQUESTED')",
        )
        .bind(&input.session_record_id)
        .fetch_optional(&mut **transaction)
        .await?;
        let (worker_id, generation) = row.ok_or(Error::Forbidden(
            "provider tool event requires an active owned session".into(),
        ))?;
        if worker_id != input.worker_id || generation != input.generation {
            return Err(Error::Forbidden(
                "provider tool event owner mismatch".into(),
            ));
        }
        if input.decision == "REQUEST" {
            let duplicate: Option<(i64,)> = sqlx::query_as::query_as(
                "SELECT 1 FROM provider_tool_events
                 WHERE session_record_id=?1 AND call_id=?2 AND decision='REQUEST' LIMIT 1",
            )
            .bind(&input.session_record_id)
            .bind(&input.call_id)
            .fetch_optional(&mut **transaction)
            .await?;
            if duplicate.is_some() {
                return Err(Error::Conflict(
                    "provider dynamic tool call id was already used",
                ));
            }
            // There is no lifetime dynamic-tool allowance tied to campaign
            // turns. Each operation remains bounded by the per-turn client
            // capacity, tool timeout and lease/fencing checks.
        }
        let (sequence,): (i64,) = sqlx::query_as::query_as(
            "SELECT COALESCE(MAX(sequence),0)+1 FROM provider_tool_events WHERE session_record_id=?1",
        )
        .bind(&input.session_record_id)
        .fetch_one(&mut **transaction)
        .await?;
        // Resolve every execution-check fact before writing so an invalid
        // result cannot persist a tool event and then rely on a rollback.
        let requires_check = input.tool == "run_command" && input.decision == "RESULT";
        let resolved_check = if requires_check {
            let check = input.check.as_ref().ok_or(Error::Forbidden(
                "run_command result requires an execution check receipt".into(),
            ))?;
            Some(
                super::execution_receipts::resolve_execution_check(
                    transaction,
                    &input.session_record_id,
                    input.generation,
                    check,
                )
                .await?,
            )
        } else {
            None
        };
        let created_at = Utc::now().to_rfc3339();
        let storage = super::runtime_settings::storage_policy_in(transaction).await?;
        let bounded_detail =
            crate::runtime_config::bound_text_payload(&input.detail, storage.max_payload_bytes);
        sqlx::query::query(
            "INSERT INTO provider_tool_events
             (session_record_id,sequence,call_id,tool,decision,detail,created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
        )
        .bind(&input.session_record_id)
        .bind(sequence)
        .bind(&input.call_id)
        .bind(&input.tool)
        .bind(&input.decision)
        .bind(&bounded_detail)
        .bind(&created_at)
        .execute(&mut **transaction)
        .await?;
        let execution_check = match resolved_check {
            Some(resolved) => Some(
                super::execution_receipts::insert_execution_check_receipt(
                    transaction,
                    &resolved,
                    &input.session_record_id,
                    sequence,
                    input.generation,
                    &input.call_id,
                )
                .await?,
            ),
            None => None,
        };
        record_event(
            transaction,
            &input.session_record_id,
            "provider.tool_event",
            &format!(
                "call={} tool={} decision={}",
                input.call_id, input.tool, input.decision
            ),
        )
        .await?;
        Ok(ProviderToolEventRecord {
            session_record_id: input.session_record_id.clone(),
            sequence,
            call_id: input.call_id.clone(),
            tool: input.tool.clone(),
            decision: input.decision.clone(),
            detail: bounded_detail,
            created_at,
            execution_check,
        })
    }

    pub async fn provider_tool_events(
        &self,
        session_record_id: &str,
    ) -> Result<Vec<ProviderToolEventRecord>, Error> {
        let rows: Vec<(String, i64, String, String, String, String, String)> =
            sqlx::query_as::query_as(
                "SELECT session_record_id,sequence,call_id,tool,decision,detail,created_at
                 FROM provider_tool_events WHERE session_record_id=?1 ORDER BY sequence",
            )
            .bind(session_record_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(
                |(session_record_id, sequence, call_id, tool, decision, detail, created_at)| {
                    ProviderToolEventRecord {
                        session_record_id,
                        sequence,
                        call_id,
                        tool,
                        decision,
                        detail,
                        created_at,
                        execution_check: None,
                    }
                },
            )
            .collect())
    }
}

#[cfg(test)]
mod ledger_link_tests {
    use super::tests::active_turn_fixture;
    use super::*;
    use crate::db::CampaignEnvelopeBindingInput;
    use crate::execution_policy::ReservationState;
    use crate::inference_ledger::NewInferenceEnvelope;

    pub(super) async fn setup_turn_envelope(
        db: &Database,
        provider: &str,
        model: &str,
        request_id: &str,
        bound: u64,
    ) -> String {
        let envelope = db
            .create_inference_envelope(&NewInferenceEnvelope {
                request_id: request_id.into(),
                project_id: "project".into(),
                authorized_micros: UsdMicros::new(10_000).unwrap(),
                actor: "operator".into(),
                scope_sha256: "a".repeat(64),
                evidence_sha256: "b".repeat(64),
                idempotency_key: format!("envelope-{request_id}"),
            })
            .await
            .unwrap();
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO standing_delegations
             (id,principal_id,audit_id,project_id,revision,content_hash,content_json,created_at)
             VALUES (?1,'worker','audit','project',1,'hash','{}',?2)",
        )
        .bind(format!("delegation-{request_id}"))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_requests
             (id,project_id,action_id,delegation_id,objective,request_hash,project_config_hash,
              state,created_at,updated_at)
             VALUES (?1,'project','action',?2,'objective','hash','hash','FROZEN',?3,?3)",
        )
        .bind(request_id)
        .bind(format!("delegation-{request_id}"))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO lead_start_evidence
             (request_id,campaign_id,mode,principal_id,principal_label,rationale,
              idempotency_key,request_hash,plan_hash,profile_revision_id,profile_hash,
              spec_sha256,config_hash,delegation_hash,policy_hash,authorization_digest,created_at)
             VALUES (?1,'campaign','OPERATOR','operator',NULL,'test',?2,?3,?3,NULL,NULL,?3,?3,?3,?3,?3,?4)",
        )
        .bind(request_id)
        .bind(format!("lead-start-{request_id}"))
        .bind("a".repeat(64))
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO provider_settings
             (provider,kind,model,base_url,auth_mode,credential_secret,
              credential_fingerprint,metadata_json,enabled,is_default,max_turns,max_input_tokens,
              max_output_tokens,max_cost_micros,input_micros_per_million,
              output_micros_per_million,revision,updated_at)
             VALUES (?1,?2,?3,'http://127.0.0.1:9','api_key','cipher','fingerprint','',
                     1,0,1,?4,?5,?6,1000000,0,1,?7)
             ON CONFLICT(provider) DO UPDATE SET
               kind=excluded.kind,model=excluded.model,max_input_tokens=excluded.max_input_tokens,
               max_output_tokens=excluded.max_output_tokens,max_cost_micros=excluded.max_cost_micros,
               input_micros_per_million=excluded.input_micros_per_million,
               output_micros_per_million=excluded.output_micros_per_million,
               revision=excluded.revision,updated_at=excluded.updated_at",
        )
        .bind(provider)
        .bind(if provider == "codex" {
            "codex-app-server"
        } else {
            "openai-chat-completions"
        })
        .bind(model)
        .bind(i64::try_from(bound / 2).unwrap())
        .bind(i64::try_from(bound / 2).unwrap())
        .bind(i64::try_from(bound).unwrap())
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        db.create_inference_pricing_quote(&crate::inference_ledger::NewInferencePricingQuote {
            provider: provider.into(),
            model: model.into(),
            revision: 1,
            evidence_sha256: "f".repeat(64),
            actor: "operator".into(),
        })
        .await
        .unwrap();
        db.bind_campaign_inference_envelope(&CampaignEnvelopeBindingInput {
            campaign_id: "campaign".into(),
            envelope_id: envelope.envelope_id.clone(),
            actor: "operator".into(),
            evidence_sha256: "c".repeat(64),
        })
        .await
        .unwrap();
        envelope.envelope_id
    }

    // Seed an already-persisted, previously authorized dispatch via the normal
    // ledger APIs. Tests exercise recovery/settlement without sending upstream.
    async fn seed_worker_ledger_link(
        db: &Database,
        worker_reservation_id: &str,
        envelope_id: &str,
        sequence: u32,
    ) -> String {
        let provider = "opencode";
        let model = "deepseek-v4.1-flash";
        let quote = db.inference_pricing_quote(provider, model).await.unwrap();
        let request_sha256 = if sequence == 0 { "b" } else { "c" }.repeat(64);
        let operation_id = format!("provider_turn:{worker_reservation_id}:request:{sequence}");
        let ledger = db
            .reserve_inference(&ReserveInferenceInput {
                envelope_id: envelope_id.into(),
                operation_id: operation_id.clone(),
                idempotency_key: operation_id,
                request_sha256: request_sha256.clone(),
                role: InferenceRole::Implementer,
                principal_id: "worker".into(),
                parent_operation_id: None,
                provider: provider.into(),
                model: model.into(),
                pricing_revision: quote.quote_id,
                pricing_snapshot_json: quote.snapshot_json,
                upper_bound_micros: quote.upper_bound_micros,
                expires_at_ms: Utc::now().timestamp_millis() + 60_000,
                authorization_revision: 1,
                scope_sha256: "a".repeat(64),
                worker_id: Some("worker".into()),
                generation: Some(1),
                execution_metadata: Default::default(),
            })
            .await
            .unwrap();
        let provider_request_id = format!("historical-provider-request-{sequence}");
        db.mark_inference_dispatched(&MarkInferenceDispatchedInput {
            reservation_id: ledger.reservation_id.clone(),
            worker_id: Some("worker".into()),
            generation: Some(1),
            provider_request_id: Some(provider_request_id),
            attempt_id: Some("attempt".into()),
            actor: "test:persisted_worker_dispatch".into(),
        })
        .await
        .unwrap();

        let now = Utc::now().timestamp_millis();
        sqlx::query::query(
            "INSERT INTO provider_turn_egress_requests
             (request_id,reservation_id,sequence,actual_request_sha256,model,path,body_bytes,created_at)
             VALUES (?1,?2,?3,?4,?5,'/v1/chat/completions',128,?6)",
        )
        .bind(format!("historical-egress-{worker_reservation_id}-{sequence}"))
        .bind(worker_reservation_id)
        .bind(i64::from(sequence))
        .bind(&request_sha256)
        .bind(model)
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO provider_turn_ledger_requests
             (reservation_id,sequence,ledger_reservation_id,created_at_ms)
             VALUES (?1,?2,?3,?4)",
        )
        .bind(worker_reservation_id)
        .bind(i64::from(sequence))
        .bind(&ledger.reservation_id)
        .bind(now)
        .execute(&db.pool)
        .await
        .unwrap();
        if sequence == 0 {
            sqlx::query::query(
                "UPDATE provider_turn_reservations
                 SET actual_request_sha256=?1,requests_bound=1,ledger_reservation_id=?2
                 WHERE reservation_id=?3",
            )
            .bind(&request_sha256)
            .bind(&ledger.reservation_id)
            .bind(worker_reservation_id)
            .execute(&db.pool)
            .await
            .unwrap();
        } else {
            sqlx::query::query(
                "UPDATE provider_turn_reservations SET requests_bound=?1 WHERE reservation_id=?2",
            )
            .bind(i64::from(sequence + 1))
            .bind(worker_reservation_id)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        ledger.reservation_id
    }

    #[tokio::test]
    async fn persisted_worker_egress_links_replay_and_settle_after_restart() {
        let (path, db, session) = active_turn_fixture(100).await;
        let envelope_id = setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-linked-restart",
            1_000,
        )
        .await;
        super::tests::insert_reserved_turn(
            &db,
            &session,
            "worker-linked-turn",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET max_requests=2,max_cost_micros=3000 WHERE reservation_id='worker-linked-turn'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let first_ledger_id =
            seed_worker_ledger_link(&db, "worker-linked-turn", &envelope_id, 0).await;
        let second_ledger_id =
            seed_worker_ledger_link(&db, "worker-linked-turn", &envelope_id, 1).await;
        let mappings: (i64,) = sqlx::query_as::query_as(
            "SELECT COUNT(*) FROM provider_turn_ledger_requests WHERE reservation_id='worker-linked-turn'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(mappings.0, 2, "each persisted egress owns one ledger hold");
        db.close().await;

        let reopened = Database::open(&path).await.unwrap();
        let replay = reopened
            .bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "worker-linked-turn".into(),
                session_record_id: session.clone(),
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "b".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 128,
                sequence: 0,
            })
            .await;
        assert!(matches!(replay, Err(Error::Conflict(_))));
        let (next_request,): (i64,) = sqlx::query_as::query_as(
            "SELECT requests_bound FROM provider_turn_reservations WHERE reservation_id='worker-linked-turn'",
        )
        .fetch_one(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            next_request, 2,
            "persisted second egress cannot be replayed"
        );
        let replay_counts: (i64, i64) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM provider_turn_ledger_requests WHERE reservation_id='worker-linked-turn'),
                    (SELECT COUNT(*) FROM provider_turn_egress_requests WHERE reservation_id='worker-linked-turn')",
        )
        .fetch_one(&reopened.pool)
        .await
        .unwrap();
        assert_eq!(
            replay_counts,
            (2, 2),
            "restart replay must not duplicate per-egress links"
        );

        reopened
            .settle_provider_turn(&ProviderTurnUsage {
                reservation_id: "worker-linked-turn".into(),
                worker_id: "worker".into(),
                input_tokens: 10,
                output_tokens: 20,
                total_tokens: 30,
                cost_micros: 1_500,
                usage_known: true,
            })
            .await
            .unwrap();
        reopened
            .settle_provider_turn(&ProviderTurnUsage {
                reservation_id: "worker-linked-turn".into(),
                worker_id: "worker".into(),
                input_tokens: 10,
                output_tokens: 20,
                total_tokens: 30,
                cost_micros: 1_500,
                usage_known: true,
            })
            .await
            .unwrap();
        for (ledger_id, expected) in [(first_ledger_id, 1_000), (second_ledger_id, 500)] {
            let record = reopened.inference_reservation(&ledger_id).await.unwrap();
            assert_eq!(record.state, ReservationState::Settled);
            assert_eq!(record.settled_micros.unwrap().get(), expected);
            assert!(record.dispatched_at_ms.is_some());
        }
        let status = reopened
            .inference_spending_status(&envelope_id)
            .await
            .unwrap();
        assert_eq!(status.settled_micros.get(), 1_500);
        assert_eq!(status.reserved_micros.get(), 0);
        reopened.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn mid_turn_revocation_blocks_next_egress_and_preserves_first_hold() {
        let (path, db, session) = active_turn_fixture(100).await;
        let envelope_id = setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-revoke-linked",
            1_000,
        )
        .await;
        super::tests::insert_reserved_turn(
            &db,
            &session,
            "revoked-worker-turn",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        sqlx::query::query(
            "UPDATE provider_turn_reservations SET max_requests=2 WHERE reservation_id='revoked-worker-turn'",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let first_ledger_id =
            seed_worker_ledger_link(&db, "revoked-worker-turn", &envelope_id, 0).await;
        db.revoke_inference_envelope(&crate::inference_ledger::RevokeInferenceEnvelopeInput {
            envelope_id: envelope_id.clone(),
            actor: "operator".into(),
            evidence_ref: "mid-turn-revoke".into(),
            evidence_sha256: "d".repeat(64),
        })
        .await
        .unwrap();

        let next = db
            .bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "revoked-worker-turn".into(),
                session_record_id: session,
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "c".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 128,
                sequence: 1,
            })
            .await;
        assert!(matches!(next, Err(Error::SubscriptionFunding(_))));
        let quote = db
            .inference_pricing_quote("opencode", "deepseek-v4.1-flash")
            .await
            .unwrap();
        let second_request = db
            .reserve_inference(&ReserveInferenceInput {
                envelope_id: envelope_id.clone(),
                operation_id: "provider_turn:revoked-worker-turn:request:1".into(),
                idempotency_key: "provider_turn:revoked-worker-turn:request:1".into(),
                request_sha256: "c".repeat(64),
                role: InferenceRole::Implementer,
                principal_id: "worker".into(),
                parent_operation_id: None,
                provider: "opencode".into(),
                model: "deepseek-v4.1-flash".into(),
                pricing_revision: quote.quote_id,
                pricing_snapshot_json: quote.snapshot_json,
                upper_bound_micros: quote.upper_bound_micros,
                expires_at_ms: Utc::now().timestamp_millis() + 60_000,
                authorization_revision: 1,
                scope_sha256: "a".repeat(64),
                worker_id: Some("worker".into()),
                generation: Some(1),
                execution_metadata: Default::default(),
            })
            .await;
        assert!(
            matches!(second_request, Err(Error::Forbidden(_))),
            "the lower-level ledger must reject a second request after envelope revocation"
        );
        let counts: (i64, i64) = sqlx::query_as::query_as(
            "SELECT requests_bound,(SELECT COUNT(*) FROM provider_turn_egress_requests WHERE reservation_id='revoked-worker-turn') FROM provider_turn_reservations WHERE reservation_id='revoked-worker-turn'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            counts,
            (1, 1),
            "failed second egress must preserve first request only"
        );
        assert!(matches!(
            db.inference_reservation(&first_ledger_id)
                .await
                .unwrap()
                .state,
            ReservationState::Reserved
        ));
        db.settle_provider_turn(&ProviderTurnUsage {
            reservation_id: "revoked-worker-turn".into(),
            worker_id: "worker".into(),
            input_tokens: 4,
            output_tokens: 8,
            total_tokens: 12,
            cost_micros: 500,
            usage_known: true,
        })
        .await
        .unwrap();
        let first = db.inference_reservation(&first_ledger_id).await.unwrap();
        assert_eq!(first.state, ReservationState::Settled);
        assert_eq!(first.settled_micros.unwrap().get(), 500);
        let status = db.inference_spending_status(&envelope_id).await.unwrap();
        assert_eq!(status.settled_micros.get(), 500);
        assert_eq!(status.reserved_micros.get(), 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn monetary_envelope_does_not_authorize_provider_dispatch() {
        let (path, db, session) = active_turn_fixture(100).await;
        let envelope_id = setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-crash",
            1_000,
        )
        .await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "monetary envelope is not subscription evidence: {result:?}"
        );
        let status = db.inference_spending_status(&envelope_id).await.unwrap();
        assert_eq!(status.reserved_micros.get(), 0);
        assert_eq!(status.ambiguous_micros.get(), 0);
        let counts: (i64, i64, i64) = sqlx::query_as::query_as(
            "SELECT (SELECT COUNT(*) FROM provider_turn_reservations),
                    (SELECT COUNT(*) FROM provider_turn_egress_requests),
                    (SELECT COUNT(*) FROM provider_turn_ledger_requests)",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert_eq!(
            counts,
            (0, 0, 0),
            "denial must precede Worker dispatch intent"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v2_turn_without_subscription_funding_fails_closed() {
        let (_path, db, session) = active_turn_fixture(100).await;
        db.set_inference_ledger_mode_v2("operator", &"e".repeat(64))
            .await
            .unwrap();
        assert!(matches!(
            db.authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 1)
                .await,
            Err(Error::SubscriptionFunding(_) | Error::Forbidden(_))
        ));
        let count: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(count.0, 0);
        db.close().await;
    }

    #[tokio::test]
    async fn monetary_quote_does_not_authorize_subscription_turn() {
        let (_path, db, session) = active_turn_fixture(10).await;
        setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-token-quote",
            200,
        )
        .await;
        let quote = db
            .inference_pricing_quote("opencode", "deepseek-v4.1-flash")
            .await
            .unwrap();
        assert_eq!(quote.upper_bound_micros.get(), 200);
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 500, &"a".repeat(64), 1)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "positive USD and token envelopes still need subscription route evidence: {result:?}"
        );
        let count: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(count.0, 0);
    }

    #[tokio::test]
    async fn codex_chatgpt_identity_requires_verified_plan_funding() {
        let (_path, db, session) = active_turn_fixture(100).await;
        sqlx::query::query("UPDATE provider_sessions SET provider='codex',model='gpt-6' WHERE session_record_id=?1").bind(&session).execute(&db.pool).await.unwrap();
        setup_turn_envelope(&db, "codex", "gpt-6", "request-multi", 1_000).await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 2)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "Codex model identity does not prove ChatGPT-plan funding: {result:?}"
        );
        let counts: (i64, i64, i64) = sqlx::query_as::query_as("SELECT (SELECT COUNT(*) FROM provider_turn_reservations),(SELECT COUNT(*) FROM provider_turn_egress_requests),(SELECT COUNT(*) FROM inference_reservations)").fetch_one(&db.pool).await.unwrap();
        assert_eq!(counts, (0, 0, 0));
    }

    #[tokio::test]
    async fn envelope_revocation_persists_without_provider_egress() {
        let (_path, db, session) = active_turn_fixture(100).await;
        sqlx::query::query("UPDATE provider_sessions SET provider='codex',model='gpt-6' WHERE session_record_id=?1").bind(&session).execute(&db.pool).await.unwrap();
        let envelope_id =
            setup_turn_envelope(&db, "codex", "gpt-6", "request-revoke-turn", 1_000).await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"a".repeat(64), 2)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "provider turn is blocked before the first egress without verified subscription evidence"
        );
        db.revoke_inference_envelope(&crate::inference_ledger::RevokeInferenceEnvelopeInput {
            envelope_id: envelope_id.clone(),
            actor: "operator".into(),
            evidence_ref: "revoke-turn".into(),
            evidence_sha256: "d".repeat(64),
        })
        .await
        .unwrap();
        let revoked: (String,) =
            sqlx::query_as::query_as("SELECT state FROM inference_envelopes WHERE id=?1")
                .bind(&envelope_id)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(revoked.0, "REVOKED");
        let counts: (i64, i64) = sqlx::query_as::query_as("SELECT (SELECT COUNT(*) FROM provider_turn_egress_requests),(SELECT COUNT(*) FROM provider_turn_ledger_requests)").fetch_one(&db.pool).await.unwrap();
        assert_eq!(
            counts,
            (0, 0),
            "revocation test must not require or create upstream egress"
        );
    }

    #[tokio::test]
    async fn stale_lease_blocks_egress_binding() {
        let (_path, db, session) = active_turn_fixture(100).await;
        super::tests::insert_reserved_turn(
            &db,
            &session,
            "stale-lease-reservation",
            "opencode",
            "deepseek-v4.1-flash",
        )
        .await;
        sqlx::query::query("UPDATE worker_leases SET expires_at_ms=1 WHERE attempt_id='attempt'")
            .execute(&db.pool)
            .await
            .unwrap();
        assert!(matches!(
            db.bind_provider_turn(&ProviderTurnBindingInput {
                reservation_id: "stale-lease-reservation".into(),
                session_record_id: session,
                worker_id: "worker".into(),
                generation: 1,
                request_sha256: "b".repeat(64),
                model: "deepseek-v4.1-flash".into(),
                path: "/v1/chat/completions".into(),
                body_bytes: 123,
                sequence: 0,
            })
            .await,
            Err(Error::Forbidden(_))
        ));
        let counts: (i64, i64) = sqlx::query_as::query_as("SELECT requests_bound,(SELECT COUNT(*) FROM provider_turn_egress_requests WHERE reservation_id='stale-lease-reservation') FROM provider_turn_reservations WHERE reservation_id='stale-lease-reservation'").fetch_one(&db.pool).await.unwrap();
        assert_eq!(
            counts,
            (0, 0),
            "stale lease must block before any egress row is written"
        );
    }

    #[tokio::test]
    async fn monetary_envelope_does_not_substitute_for_subscription_funding() {
        let (_path, db, session) = active_turn_fixture(100).await;
        let envelope_id = setup_turn_envelope(
            &db,
            "opencode",
            "deepseek-v4.1-flash",
            "request-turn",
            1_000,
        )
        .await;
        let result = db
            .authorize_provider_turn(&session, "worker", 1, 50, &"d".repeat(64), 1)
            .await;
        assert!(
            matches!(result, Err(Error::SubscriptionFunding(_))),
            "a shared monetary ledger cannot substitute for subscription verification: {result:?}"
        );
        let status = db.inference_spending_status(&envelope_id).await.unwrap();
        assert_eq!(status.reserved_micros.get(), 0);
        let reservations: (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM provider_turn_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations.0, 0);
    }
}

fn provider_quota_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    [
        "insufficient_quota",
        "quota exhausted",
        "quota_exhausted",
        "usage limit",
        "exceeded your current quota",
        "included quota",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

#[cfg(test)]
mod quota_error_tests {
    use super::provider_quota_error;

    #[test]
    fn provider_quota_errors_are_classified_narrowly() {
        for message in [
            "HTTP 429: insufficient_quota",
            "included quota exhausted",
            "usage limit reached",
            "exceeded your current quota",
        ] {
            assert!(provider_quota_error(message), "{message}");
        }
        for message in [
            "connection reset",
            "invalid model",
            "authentication failed",
            "temporary upstream 500",
            "HTTP 429 Too Many Requests",
            "rate limit exceeded",
        ] {
            assert!(!provider_quota_error(message), "{message}");
        }
    }
}
