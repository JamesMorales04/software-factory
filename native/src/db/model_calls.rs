//! Core-owned model-call reservation ledger.
//!
//! Every non-Worker model call (Lead assessment, semantic review, CAP-014
//! evaluation) reserves a bounded token/cost envelope in Core before any
//! upstream effect. Settlement records measured usage. An interrupted call is
//! marked ambiguous and cannot be silently replayed; an operator must resolve
//! it explicitly.

use super::*;

use crate::execution_policy::{
    InferenceRole, InferenceSettlement, ReserveInferenceInput, SubscriptionFundingRefusal,
    UsdMicros, check_model_call_technical_ceilings,
};
use chrono::Utc;
use futures_util::TryStreamExt;
use sqlx::row::Row;
use sqlx_sqlite::SqliteConnection;
use uuid::Uuid;

/// Deterministic settlement evidence for a model call. The same stored usage
/// always produces the same digest, so an identical settlement replays.
fn model_call_settlement_digest(
    reservation_id: &str,
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
    cost_micros: u64,
    usage_known: bool,
) -> String {
    sha256_hex(
        format!(
            "model-call-settlement:v1:{reservation_id}:{input_tokens}:{output_tokens}:{total_tokens}:{cost_micros}:{usage_known}"
        )
        .as_bytes(),
    )
}

fn model_call_ledger_role(role: ModelCallRole) -> InferenceRole {
    match role {
        ModelCallRole::Lead => InferenceRole::Lead,
        ModelCallRole::SemanticReviewer => InferenceRole::SemanticReviewer,
        ModelCallRole::Evaluation => InferenceRole::Evaluation,
        // Per-role agent calls are auxiliary consumers of the same campaign
        // envelope. The role identity is retained in `purpose` and `role_usage`.
        ModelCallRole::Agent => InferenceRole::Auxiliary,
    }
}

/// Test-only admission for campaign-less ledger scopes. Production always
/// refuses; only a scope explicitly opted into the per-database fixture can
/// proceed. See `super::test_subscription_dispatch_admissions`.
#[cfg(any(test, feature = "test-support"))]
async fn test_scope_admitted(
    connection: &mut SqliteConnection,
    objective_id: &str,
    provider: &str,
    model: &str,
) -> Result<bool, Error> {
    super::test_subscription_dispatch_admitted_for_route_in_tx(
        connection,
        objective_id,
        provider,
        model,
    )
    .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ModelCallFunding {
    Subscription,
    Metered,
    Envelope(String),
    LegacyV1,
}

/// Resolve the funding requirement only after current Owner funding policy has
/// admitted the provider route. Subscription calls use per-request technical
/// bounds and telemetry; they never use a cumulative lifetime token allowance.
async fn model_call_funding(
    connection: &mut SqliteConnection,
    role: ModelCallRole,
    objective_id: &str,
    provider: &str,
    model: &str,
) -> Result<ModelCallFunding, Error> {
    match role {
        ModelCallRole::Lead => {
            #[cfg(any(test, feature = "test-support"))]
            if test_scope_admitted(connection, objective_id, provider, model).await? {
                // The test admission opens the subscription gate; it does not
                // erase a request-scoped monetary envelope that an existing
                // billable regression is exercising.
                if let Some(envelope) = super::inference_ledger::find_envelope_for_request_alias(
                    connection,
                    objective_id,
                )
                .await?
                {
                    return Ok(ModelCallFunding::Envelope(envelope));
                }
                return Ok(ModelCallFunding::LegacyV1);
            }
            // Provider-agnostic funding: a subscription-funded connection needs
            // an exact request-scoped admission; a billable API-key connection
            // uses a request envelope when present or is metered without one.
            let registry = super::provider_settings::load_provider_registry_in(connection).await?;
            let provider_connection = registry
                .require_enabled(provider)
                .map_err(|error| Error::Forbidden(error.to_string()))?;
            if provider_connection.funding.subscription {
                super::subscription_admissions::require_scope_admission_in_tx(
                    connection,
                    objective_id,
                    provider,
                    model,
                )
                .await?;
                return Ok(ModelCallFunding::Subscription);
            }
            if let Some(envelope) =
                super::inference_ledger::find_envelope_for_request_alias(connection, objective_id)
                    .await?
            {
                return Ok(ModelCallFunding::Envelope(envelope));
            }
            Ok(ModelCallFunding::Metered)
        }
        ModelCallRole::SemanticReviewer => {
            let campaign: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT r.campaign_id FROM candidates cd
                 JOIN attempts a ON a.id=cd.attempt_id
                 JOIN runs r ON r.id=a.run_id
                 WHERE cd.id=?1",
            )
            .bind(objective_id)
            .fetch_optional(&mut *connection)
            .await?;
            let Some((campaign_id,)) = campaign else {
                return Err(Error::NotFound);
            };
            campaign_requirement_to_funding(connection, &campaign_id, provider, model).await
        }
        ModelCallRole::Evaluation => {
            let campaign: Option<(String,)> = sqlx::query_as::query_as(
                "SELECT r.campaign_id FROM candidates cd
                 JOIN attempts a ON a.id=cd.attempt_id
                 JOIN runs r ON r.id=a.run_id
                 WHERE cd.id=?1",
            )
            .bind(objective_id)
            .fetch_optional(&mut *connection)
            .await?;
            if let Some((campaign_id,)) = campaign {
                return campaign_requirement_to_funding(connection, &campaign_id, provider, model)
                    .await;
            }
            #[cfg(any(test, feature = "test-support"))]
            if test_scope_admitted(connection, objective_id, provider, model).await? {
                return Ok(
                    match super::inference_ledger::test_request_envelope_in_tx(
                        connection,
                        objective_id,
                    )
                    .await?
                    {
                        Some(envelope) => ModelCallFunding::Envelope(envelope),
                        None => ModelCallFunding::LegacyV1,
                    },
                );
            }
            Err(SubscriptionFundingRefusal::BindingRequired.into())
        }
        ModelCallRole::Agent => {
            // Per-role agent calls identify their Campaign in `objective_id`.
            // Funding is the exact frozen campaign requirement; a missing
            // envelope/subscription fails closed and never becomes a legacy
            // implicit allowance.
            campaign_requirement_to_funding(connection, objective_id, provider, model).await
        }
    }
}

async fn campaign_requirement_to_funding(
    connection: &mut SqliteConnection,
    campaign_id: &str,
    provider: &str,
    model: &str,
) -> Result<ModelCallFunding, Error> {
    super::inference_ledger::require_enabled_subscription_funding_for_route_in_tx(
        connection,
        campaign_id,
        provider,
        model,
    )
    .await?;
    match super::inference_ledger::campaign_requirement_in_tx(connection, campaign_id).await? {
        crate::inference_ledger::CampaignInferenceRequirement::LegacyV1 => {
            Ok(ModelCallFunding::LegacyV1)
        }
        crate::inference_ledger::CampaignInferenceRequirement::EnvelopeBound { envelope_id } => {
            Ok(ModelCallFunding::Envelope(envelope_id))
        }
        crate::inference_ledger::CampaignInferenceRequirement::Subscription => {
            Ok(ModelCallFunding::Subscription)
        }
        crate::inference_ledger::CampaignInferenceRequirement::Metered => {
            Ok(ModelCallFunding::Metered)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCallRole {
    Lead,
    SemanticReviewer,
    Evaluation,
    /// A per-role agent call (triage, planner, spec manager, supervisor). The
    /// exact role is recorded in `purpose` and `role_usage`.
    Agent,
}

impl ModelCallRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lead => "LEAD",
            Self::SemanticReviewer => "SEMANTIC_REVIEWER",
            Self::Evaluation => "EVALUATION",
            Self::Agent => "AGENT",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "LEAD" => Some(Self::Lead),
            "SEMANTIC_REVIEWER" => Some(Self::SemanticReviewer),
            "EVALUATION" => Some(Self::Evaluation),
            "AGENT" => Some(Self::Agent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCallPolicy {
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_cost_micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewModelCallAuthorization {
    pub role: ModelCallRole,
    pub principal_id: String,
    pub project_id: String,
    pub objective_id: String,
    pub scope_id: String,
    pub provider: String,
    pub model: String,
    pub purpose: String,
    pub request_sha256: String,
    pub estimated_input_tokens: u64,
    pub requested_output_tokens: u64,
    pub estimated_cost_micros: u64,
    pub policy: ModelCallPolicy,
    #[serde(default)]
    pub global_policy: Option<ModelCallPolicy>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCallGrant {
    pub reservation_id: String,
    pub role: ModelCallRole,
    pub max_input_tokens: u64,
    pub max_output_tokens: u64,
    pub max_total_tokens: u64,
    pub max_cost_micros: u64,
    pub request_sha256: String,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCallResult {
    pub reservation_id: String,
    pub role: ModelCallRole,
    pub provider: String,
    pub model: String,
    pub request_sha256: String,
    pub content: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelCallDecision {
    Reserved(ModelCallGrant),
    Replayed(ModelCallResult),
}

/// Result of one dispatch-intent acquisition. `acquired=false` means an earlier
/// send already owns this reservation; the caller must not send again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCallDispatch {
    pub reservation_id: String,
    pub dispatched_at_ms: i64,
    pub provider_request_id: Option<String>,
    pub acquired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCallUsage {
    pub reservation_id: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
    pub content: String,
}

/// Database proof of the exact SETTLED Lead evidence-review reservation.
/// Fields are crate-visible for the planning/actor constructor but not for an
/// HTTP or model caller.
#[derive(Debug, Clone)]
#[allow(dead_code)] // fields are consumed by the Core endpoint/actor integration.
pub struct LicenseEvidenceReservation {
    pub(crate) reservation_id: String,
    pub(crate) role: String,
    pub(crate) project_id: String,
    pub(crate) objective_id: String,
    pub(crate) scope_id: String,
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) purpose: String,
    pub(crate) request_sha256: String,
    pub(crate) state: String,
    pub(crate) response_text: String,
    pub(crate) principal_id: String,
    pub(crate) expires_at_ms: i64,
    pub(crate) lead_state: String,
    pub(crate) withdrawn: bool,
    pub(crate) updated_at: String,
}

impl LicenseEvidenceReservation {
    pub fn reservation_id(&self) -> &str {
        &self.reservation_id
    }

    pub fn response_text(&self) -> &str {
        &self.response_text
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn project_id(&self) -> &str {
        &self.project_id
    }

    pub fn objective_id(&self) -> &str {
        &self.objective_id
    }

    pub fn purpose(&self) -> &str {
        &self.purpose
    }

    pub fn request_sha256(&self) -> &str {
        &self.request_sha256
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn principal_id(&self) -> &str {
        &self.principal_id
    }

    pub fn expires_at_ms(&self) -> i64 {
        self.expires_at_ms
    }

    pub fn lead_state(&self) -> &str {
        &self.lead_state
    }

    pub fn withdrawn(&self) -> bool {
        self.withdrawn
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCallRecord {
    pub reservation_id: String,
    pub role: ModelCallRole,
    pub principal_id: String,
    pub project_id: String,
    pub objective_id: String,
    pub scope_id: String,
    pub provider: String,
    pub model: String,
    pub purpose: String,
    pub request_sha256: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cost_micros: u64,
    pub max_cost_micros: u64,
    pub usage_known: bool,
    pub state: String,
    pub error: String,
    pub created_at: String,
    pub updated_at: String,
}

type SettleRow = (
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    String,
    String,
    Option<String>,
);
type IdentityRow = (
    String,
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    String,
    String,
    String,
    String,
);
type ReplayRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    i64,
);
type DispatchReservationRow = (
    String,
    String,
    Option<i64>,
    Option<String>,
    String,
    String,
    String,
    String,
);

/// Subscription cost is telemetry. This bound exists only to keep SQLite and
/// aggregation arithmetic finite; it is not a spending cap.
const SUBSCRIPTION_COST_BOUND: u64 = crate::execution_policy::SAFE_MAX_MODEL_CALL_COST_MICROS;

impl Database {
    pub async fn authorize_model_call(
        &self,
        input: &NewModelCallAuthorization,
    ) -> Result<ModelCallDecision, Error> {
        // A policy may arrive with an intentionally unbounded sentinel (the
        // deployment default or a legacy profile). Clamp it to the technical
        // reservation ceiling before it can reach durable arithmetic. A lower
        // policy is preserved unchanged and remains authoritative below.
        let (input, policy_capped) = clamp_model_call_authorization(input);
        validate_model_call_authorization(&input)?;
        let _write = self.write_lock.lock().await;
        // Withdrawal uses the same immediate write transaction. Whichever
        // commits first defines the outcome: a committed withdrawal makes this
        // authorization fail before any reservation or upstream effect.
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        self.validate_model_call_scope(&mut transaction, &input)
            .await?;
        let now = Utc::now();
        let now_ms = now.timestamp_millis();
        expire_reserved_model_calls(&mut transaction, now_ms).await?;
        if let Some(existing) = load_model_call_identity(&mut transaction, &input).await? {
            match existing.state.as_str() {
                "SETTLED" => {
                    let result = replay_model_call(&mut transaction, &existing).await?;
                    transaction.commit().await?;
                    return Ok(ModelCallDecision::Replayed(result));
                }
                "AMBIGUOUS" | "UNKNOWN" => {
                    transaction.commit().await?;
                    return Err(Error::Forbidden(
                        "model call has an unresolved upstream outcome; explicit operator release is required"
                            .into(),
                    ));
                }
                "RESERVED" => {
                    return Err(Error::Conflict("model call is already in flight"));
                }
                "RELEASED" => {}
                _ => return Err(Error::Invalid("stored model call state")),
            }
        }
        // A campaign-bound call inherits the request envelope. The envelope is
        // the single monetary authority for this operation; the legacy scope
        // and role columns below remain evidence projections.
        let funding = model_call_funding(
            &mut transaction,
            input.role,
            &input.objective_id,
            &input.provider,
            &input.model,
        )
        .await?;
        let ledger_envelope_id = match &funding {
            ModelCallFunding::Envelope(envelope) => Some(envelope.clone()),
            ModelCallFunding::Subscription
            | ModelCallFunding::Metered
            | ModelCallFunding::LegacyV1 => None,
        };
        let (used_input, used_output, used_cost) =
            model_call_usage(&mut transaction, &input.scope_id).await?;
        let (reserved_input, reserved_output, reserved_cost) =
            model_call_reservations(&mut transaction, &input.scope_id).await?;
        let scope_remaining_input = input
            .policy
            .max_input_tokens
            .saturating_sub(used_input)
            .saturating_sub(reserved_input);
        let scope_remaining_output = input
            .policy
            .max_output_tokens
            .saturating_sub(used_output)
            .saturating_sub(reserved_output);
        let scope_remaining_cost = input
            .policy
            .max_cost_micros
            .saturating_sub(used_cost)
            .saturating_sub(reserved_cost);
        let (remaining_input, remaining_output, remaining_cost) = match input.global_policy {
            Some(global) => {
                let (global_used_input, global_used_output, global_used_cost) =
                    model_call_role_usage(&mut transaction, input.role).await?;
                let (global_reserved_input, global_reserved_output, global_reserved_cost) =
                    model_call_role_reservations(&mut transaction, input.role).await?;
                (
                    scope_remaining_input.min(
                        global
                            .max_input_tokens
                            .saturating_sub(global_used_input)
                            .saturating_sub(global_reserved_input),
                    ),
                    scope_remaining_output.min(
                        global
                            .max_output_tokens
                            .saturating_sub(global_used_output)
                            .saturating_sub(global_reserved_output),
                    ),
                    scope_remaining_cost.min(
                        global
                            .max_cost_micros
                            .saturating_sub(global_used_cost)
                            .saturating_sub(global_reserved_cost),
                    ),
                )
            }
            None => (
                scope_remaining_input,
                scope_remaining_output,
                scope_remaining_cost,
            ),
        };
        // Reserve the whole remaining input envelope rather than a tokenizer
        // estimate. For a ledger-bound call the monetary bound comes only from
        // a trusted frozen adapter quote; the caller estimate is never used for
        // authorization. Legacy V1 cost columns are not intersected again.
        let pricing_quote = if ledger_envelope_id.is_some() {
            Some(
                super::inference_ledger::latest_pricing_quote_in_tx(
                    &mut transaction,
                    &input.provider,
                    &input.model,
                )
                .await
                .map_err(|_| {
                    Error::Forbidden(
                        "invoice-bound model call has no enforceable pricing quote".into(),
                    )
                })?,
            )
        } else {
            None
        };
        let (max_input, max_output, max_cost) = if let Some(quote) = &pricing_quote {
            // V2 uses a per-request technical token bound, never cumulative
            // lifetime role/scope allowances. The bound must fit the frozen
            // quote envelope or the request is refused before any effect. The
            // quote itself is checked here because a legacy or corrupt provider
            // setting could otherwise carry an amount above the shared ceiling
            // into the inference ledger and legacy reservation columns.
            check_model_call_technical_ceilings(
                quote.input_tokens,
                quote.output_tokens,
                quote.upper_bound_micros.get(),
            )
            .map_err(|error| Error::Invalid(error.message()))?;
            if input.estimated_input_tokens > input.policy.max_input_tokens {
                return Err(Error::Forbidden(
                    "model call request exceeds its technical policy".into(),
                ));
            }
            if input.estimated_input_tokens > quote.input_tokens {
                return Err(Error::Forbidden(
                    "model call request exceeds its frozen token quote".into(),
                ));
            }
            // A zero requested output means "provider default" on the
            // subscription path. Billable calls still reserve the frozen
            // monetary quote, so use its output envelope for settlement.
            let output = if input.requested_output_tokens == 0 {
                quote.output_tokens
            } else {
                input.requested_output_tokens
            };
            if output > quote.output_tokens {
                return Err(Error::Forbidden(
                    "model call request exceeds its frozen token quote".into(),
                ));
            }
            (
                input.estimated_input_tokens,
                output,
                quote.upper_bound_micros,
            )
        } else if matches!(
            funding,
            ModelCallFunding::Subscription | ModelCallFunding::Metered
        ) {
            // Subscription model calls have no monetary ledger, no cumulative
            // role token allowance and no fixed output/token policy ceiling.
            // Model/provider capability plus the request body bound decide what
            // can be sent; observed usage remains telemetry.
            // The legacy reservation columns still need finite values. Use the
            // per-reservation technical ceilings so a handful of calls can
            // never overflow SQLite's signed integer aggregation; these are not
            // enforced productivity caps.
            (
                crate::execution_policy::SAFE_MAX_MODEL_CALL_INPUT_TOKENS,
                crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS,
                UsdMicros::new(SUBSCRIPTION_COST_BOUND)
                    .map_err(|_| Error::Invalid("model call cost reservation"))?,
            )
        } else {
            // Legacy V1 keeps its historical cumulative accounting.
            if input.estimated_input_tokens > remaining_input
                || input.estimated_cost_micros > remaining_cost
                || remaining_input == 0
                || remaining_cost == 0
            {
                return Err(Error::Forbidden("model call budget is exhausted".into()));
            }
            let max_input = remaining_input;
            let max_output = if input.requested_output_tokens == 0 {
                remaining_output
            } else {
                input.requested_output_tokens.min(remaining_output)
            };
            if max_output == 0 {
                return Err(Error::Forbidden("model call budget is exhausted".into()));
            }
            (
                max_input,
                max_output,
                UsdMicros::new(remaining_cost)
                    .map_err(|_| Error::Invalid("model call cost reservation"))?,
            )
        };
        // A frozen quote is the only path that can supply a value larger than
        // the policy clamp. Never store a reservation that exceeds the
        // technical ceiling: clamping it would under-reserve the real amount,
        // so fail with the shared bounded error before any upstream effect.
        let max_total = check_model_call_technical_ceilings(max_input, max_output, max_cost.get())
            .map_err(|error| Error::Invalid(error.message()))?;
        let request_sha256 = input.request_sha256.to_ascii_lowercase();
        let reservation_id = Uuid::new_v4().to_string();
        // There is no total model-call deadline. Latency is telemetry; an
        // unresolved reservation is surfaced explicitly instead of being
        // expired by an unrelated dashboard poll.
        let expires_at_ms = crate::execution_policy::UNCAPPED_EXPIRES_AT_MS;
        let now_text = now.to_rfc3339();
        let ledger_reservation_id =
            if let (Some(envelope_id), Some(quote)) = (&ledger_envelope_id, &pricing_quote) {
                let (authorization_revision, scope_sha256) =
                    super::inference_ledger::envelope_authorization_context_in_tx(
                        &mut transaction,
                        envelope_id,
                    )
                    .await?
                    .ok_or(Error::Conflict(
                        "inference envelope has no durable authorization",
                    ))?;
                let ledger_input = ReserveInferenceInput {
                    envelope_id: envelope_id.clone(),
                    operation_id: reservation_id.clone(),
                    // The legacy reservation id is the operation identity. A
                    // released attempt legitimately creates a new operation; an
                    // identical replay keeps this key and returns the durable row.
                    idempotency_key: format!("model_call:{reservation_id}"),
                    request_sha256: request_sha256.clone(),
                    role: model_call_ledger_role(input.role),
                    principal_id: input.principal_id.clone(),
                    parent_operation_id: None,
                    provider: input.provider.clone(),
                    model: input.model.clone(),
                    pricing_revision: quote.quote_id.clone(),
                    pricing_snapshot_json: quote.snapshot_json.clone(),
                    upper_bound_micros: quote.upper_bound_micros,
                    expires_at_ms,
                    authorization_revision,
                    scope_sha256,
                    worker_id: None,
                    generation: None,
                };
                let reserved = super::inference_ledger::reserve_inference_in_tx(
                    &mut transaction,
                    &ledger_input,
                    now_ms,
                )
                .await?;
                Some(reserved.reservation_id)
            } else {
                None
            };
        sqlx::query::query(
            "INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,state,expires_at_ms,created_at,updated_at,ledger_reservation_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,'RESERVED',?15,?16,?16,?17)",
        )
        .bind(&reservation_id)
        .bind(input.role.as_str())
        .bind(&input.principal_id)
        .bind(&input.project_id)
        .bind(&input.objective_id)
        .bind(&input.scope_id)
        .bind(&input.provider)
        .bind(&input.model)
        .bind(&input.purpose)
        .bind(&request_sha256)
        .bind(
            i64::try_from(max_input)
                .map_err(|_| Error::Invalid("model call input token reservation"))?,
        )
        .bind(
            i64::try_from(max_output)
                .map_err(|_| Error::Invalid("model call output token reservation"))?,
        )
        .bind(
            i64::try_from(max_total)
                .map_err(|_| Error::Invalid("model call total token reservation"))?,
        )
        .bind(
            i64::try_from(max_cost.get())
                .map_err(|_| Error::Invalid("model call cost reservation"))?,
        )
        .bind(expires_at_ms)
        .bind(&now_text)
        .bind(&ledger_reservation_id)
        .execute(&mut *transaction)
        .await?;
        record_event(
            &mut transaction,
            &input.objective_id,
            "model.call_authorized",
            &format!(
                "role={} reservation={reservation_id} provider={} model={} input={max_input} output={max_output} cost={} capped={policy_capped}",
                input.role.as_str(),
                input.provider,
                input.model,
                max_cost.get()
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(ModelCallDecision::Reserved(ModelCallGrant {
            reservation_id,
            role: input.role,
            max_input_tokens: max_input,
            max_output_tokens: max_output,
            max_total_tokens: max_total,
            max_cost_micros: max_cost.get(),
            request_sha256,
            expires_at_ms,
        }))
    }

    /// Acquire durable dispatch intent before the model HTTP request is sent.
    /// Only the first acquisition returns `acquired=true`; a replay of the
    /// intent returns `acquired=false` and must not authorize another send.
    pub async fn acquire_model_call_dispatch(
        &self,
        reservation_id: &str,
        provider_request_id: &str,
    ) -> Result<ModelCallDispatch, Error> {
        if reservation_id.trim().is_empty()
            || provider_request_id.trim().is_empty()
            || provider_request_id.len() > 256
        {
            return Err(Error::Invalid("model call dispatch identity"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let now_ms = Utc::now().timestamp_millis();
        let row: Option<DispatchReservationRow> = sqlx::query_as::query_as(
            "SELECT role,state,dispatched_at_ms,ledger_reservation_id,request_sha256,objective_id,provider,model
                 FROM model_call_reservations WHERE reservation_id=?1",
        )
        .bind(reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((
            _role,
            state,
            dispatched_at_ms,
            ledger_reservation_id,
            _request_sha256,
            objective_id,
            provider,
            model,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        // Candidate-bound Core calls share the same campaign funding check as
        // Worker turns. Re-read it at dispatch so a funding proposal recorded
        // after reservation cannot be bypassed by a stale reservation.
        if let Some((campaign_id,)) = sqlx::query_as::query_as::<_, (String,)>(
            "SELECT r.campaign_id FROM candidates cd
             JOIN attempts a ON a.id=cd.attempt_id
             JOIN runs r ON r.id=a.run_id WHERE cd.id=?1",
        )
        .bind(&objective_id)
        .fetch_optional(&mut *transaction)
        .await?
        {
            super::inference_ledger::require_enabled_subscription_funding_for_route_in_tx(
                &mut transaction,
                &campaign_id,
                &provider,
                &model,
            )
            .await?;
        } else {
            #[cfg(any(test, feature = "test-support"))]
            let test_admitted =
                test_scope_admitted(&mut transaction, &objective_id, &provider, &model).await?;
            #[cfg(not(any(test, feature = "test-support")))]
            let test_admitted = false;
            if !test_admitted {
                let registry =
                    super::provider_settings::load_provider_registry_in(&mut transaction).await?;
                let provider_connection = registry
                    .require_enabled(&provider)
                    .map_err(|error| Error::Forbidden(error.to_string()))?;
                if provider_connection.funding.subscription {
                    super::subscription_admissions::require_scope_admission_in_tx(
                        &mut transaction,
                        &objective_id,
                        &provider,
                        &model,
                    )
                    .await?;
                }
            }
        }
        if dispatched_at_ms.is_some() {
            if let Some(ledger_id) = &ledger_reservation_id {
                let (ledger_dispatched,): (Option<i64>,) = sqlx::query_as::query_as(
                    "SELECT dispatched_at_ms FROM inference_reservations WHERE id=?1",
                )
                .bind(ledger_id)
                .fetch_one(&mut *transaction)
                .await?;
                if ledger_dispatched.is_none() {
                    return Err(Error::Conflict(
                        "model dispatch record is inconsistent with the inference ledger",
                    ));
                }
            }
            transaction.commit().await?;
            return Ok(ModelCallDispatch {
                reservation_id: reservation_id.to_owned(),
                dispatched_at_ms: dispatched_at_ms.unwrap_or(now_ms),
                provider_request_id: Some(provider_request_id.to_owned()),
                acquired: false,
            });
        }
        if state != "RESERVED" {
            return Err(Error::Conflict("model call is not reserved"));
        }
        if let Some(ledger_id) = &ledger_reservation_id {
            super::inference_ledger::acquire_inference_dispatch_in_tx(
                &mut transaction,
                &MarkInferenceDispatchedInput {
                    reservation_id: ledger_id.clone(),
                    worker_id: None,
                    generation: None,
                    provider_request_id: Some(provider_request_id.to_owned()),
                    attempt_id: None,
                    actor: "core:model_gateway".into(),
                },
                now_ms,
            )
            .await?;
        }
        let changed = sqlx::query::query(
            "UPDATE model_call_reservations
             SET dispatched_at_ms=?1,provider_request_id=?2,updated_at=?3
             WHERE reservation_id=?4 AND state='RESERVED' AND dispatched_at_ms IS NULL",
        )
        .bind(now_ms)
        .bind(provider_request_id)
        .bind(Utc::now().to_rfc3339())
        .bind(reservation_id)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed != 1 {
            return Err(Error::Conflict("model call dispatch intent raced"));
        }

        transaction.commit().await?;
        Ok(ModelCallDispatch {
            reservation_id: reservation_id.to_owned(),
            dispatched_at_ms: now_ms,
            provider_request_id: Some(provider_request_id.to_owned()),
            acquired: true,
        })
    }

    pub async fn settle_model_call(
        &self,
        usage: &ModelCallUsage,
    ) -> Result<ModelCallResult, Error> {
        self.settle_model_call_with_diagnostic(usage, "").await
    }

    /// Settle a model call while preserving non-content upstream metadata in
    /// the durable failure reason. The diagnostic must never contain prompt or
    /// assistant content.
    pub async fn settle_model_call_with_diagnostic(
        &self,
        usage: &ModelCallUsage,
        diagnostic: &str,
    ) -> Result<ModelCallResult, Error> {
        if usage.content.len() > 256 * 1024 {
            return Err(Error::Invalid("model call response is too large"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row: Option<SettleRow> = sqlx::query_as::query_as(
            "SELECT state,role,provider,model,request_sha256,max_input_tokens,
                    max_output_tokens,max_total_tokens,max_cost_micros,
                    COALESCE(response_text,''),COALESCE(error,''),ledger_reservation_id
             FROM model_call_reservations WHERE reservation_id=?1",
        )
        .bind(&usage.reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((
            state,
            role,
            provider,
            model,
            request_sha256,
            max_input,
            max_output,
            max_total,
            max_cost,
            prior_content,
            _,
            ledger_reservation_id,
        )) = row
        else {
            return Err(Error::NotFound);
        };
        let role = ModelCallRole::parse(&role).ok_or(Error::Invalid("stored model call role"))?;
        if state == "SETTLED" {
            let result = replay_model_call_by_id(&mut transaction, &usage.reservation_id).await?;
            if result.input_tokens == usage.input_tokens
                && result.output_tokens == usage.output_tokens
                && result.total_tokens == usage.total_tokens
                && result.cost_micros == usage.cost_micros
                && result.usage_known == usage.usage_known
                && prior_content == usage.content
            {
                if let Some(ledger_id) = &ledger_reservation_id {
                    let digest = model_call_settlement_digest(
                        ledger_id,
                        result.input_tokens,
                        result.output_tokens,
                        result.total_tokens,
                        result.cost_micros,
                        result.usage_known,
                    );
                    super::inference_ledger::settle_inference_in_tx(
                        &mut transaction,
                        &InferenceSettlement {
                            reservation_id: ledger_id.clone(),
                            settled_micros: UsdMicros::new(result.cost_micros)
                                .map_err(|_| Error::Invalid("stored model call cost"))?,
                            usage_evidence_sha256: digest,
                        },
                        Utc::now().timestamp_millis(),
                    )
                    .await?;
                }
                transaction.commit().await?;
                return Ok(result);
            }
            return Err(Error::Conflict("model call already settled differently"));
        }
        if state != "RESERVED" {
            return Err(Error::Conflict("model call is not reserved"));
        }
        let input = i64::try_from(usage.input_tokens)
            .map_err(|_| Error::Invalid("model call input usage"))?;
        let output = i64::try_from(usage.output_tokens)
            .map_err(|_| Error::Invalid("model call output usage"))?;
        let total = i64::try_from(usage.total_tokens)
            .map_err(|_| Error::Invalid("model call total usage"))?;
        let cost = i64::try_from(usage.cost_micros)
            .map_err(|_| Error::Invalid("model call cost usage"))?;
        let exceeds = input > max_input
            || output > max_output
            || total > max_total
            || cost > max_cost
            || total < input.saturating_add(output);
        let diagnostic = diagnostic.trim().chars().take(500).collect::<String>();
        let (next_state, error) = if !usage.usage_known {
            (
                "UNKNOWN",
                "model call usage is unknown; budget remains reserved".to_string(),
            )
        } else if usage.content.trim().is_empty() {
            (
                "UNKNOWN",
                if diagnostic.is_empty() {
                    "model call returned no usable response; budget remains reserved".to_string()
                } else {
                    format!(
                        "model call returned no usable response; budget remains reserved; {diagnostic}"
                    )
                },
            )
        } else if exceeds {
            (
                "UNKNOWN",
                "model call exceeded its authorized budget; budget remains reserved".to_string(),
            )
        } else {
            ("SETTLED", String::new())
        };
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "UPDATE model_call_reservations
             SET state=?1,input_tokens=?2,output_tokens=?3,total_tokens=?4,cost_micros=?5,
                 usage_known=?6,response_text=?7,error=?8,updated_at=?9
             WHERE reservation_id=?10 AND state='RESERVED'",
        )
        .bind(next_state)
        .bind(input)
        .bind(output)
        .bind(total)
        .bind(cost)
        .bind(i64::from(usage.usage_known))
        .bind(&usage.content)
        .bind(if error.is_empty() { None } else { Some(&error) })
        .bind(&now)
        .bind(&usage.reservation_id)
        .execute(&mut *transaction)
        .await?;
        if let Some(ledger_id) = &ledger_reservation_id {
            let ledger_now_ms = Utc::now().timestamp_millis();
            if usage.usage_known {
                let digest = model_call_settlement_digest(
                    ledger_id,
                    usage.input_tokens,
                    usage.output_tokens,
                    usage.total_tokens,
                    usage.cost_micros,
                    usage.usage_known,
                );
                super::inference_ledger::settle_inference_in_tx(
                    &mut transaction,
                    &InferenceSettlement {
                        reservation_id: ledger_id.clone(),
                        settled_micros: UsdMicros::new(usage.cost_micros)
                            .map_err(|_| Error::Invalid("model call cost usage"))?,
                        usage_evidence_sha256: digest,
                    },
                    ledger_now_ms,
                )
                .await?;
            } else {
                super::inference_ledger::mark_inference_ambiguous_in_tx(
                    &mut transaction,
                    ledger_id,
                    "core:model_call",
                    &format!("model_call:{}:ambiguous", usage.reservation_id),
                    &request_sha256,
                    ledger_now_ms,
                )
                .await?;
            }
        }
        let objective_id: String = sqlx::query::query(
            "SELECT objective_id FROM model_call_reservations WHERE reservation_id=?1",
        )
        .bind(&usage.reservation_id)
        .fetch_one(&mut *transaction)
        .await?
        .try_get("objective_id")?;
        record_event(
            &mut transaction,
            &objective_id,
            "model.call_settled",
            &format!(
                "role={} reservation={} state={next_state} input={input} output={output} total={total} cost={cost}",
                role.as_str(),
                usage.reservation_id
            ),
        )
        .await?;
        transaction.commit().await?;
        if next_state == "UNKNOWN" {
            return Err(Error::Forbidden(error));
        }
        Ok(ModelCallResult {
            reservation_id: usage.reservation_id.clone(),
            role,
            provider,
            model,
            request_sha256,
            content: usage.content.clone(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            total_tokens: usage.total_tokens,
            cost_micros: usage.cost_micros,
            usage_known: usage.usage_known,
        })
    }

    /// Authenticated late settlement for a model call whose legacy row became
    /// ambiguous/unknown or whose envelope was revoked after dispatch. This is
    /// financial reconciliation only; it never grants permission to continue
    /// work.
    pub async fn settle_late_model_call(
        &self,
        usage: &ModelCallUsage,
        actor: &str,
        evidence_ref: &str,
    ) -> Result<ModelCallResult, Error> {
        if !usage.usage_known {
            return Err(Error::Invalid("late model settlement requires known usage"));
        }
        if actor.trim().is_empty() || evidence_ref.trim().is_empty() {
            return Err(Error::Invalid("late model settlement evidence"));
        }
        if usage.content.len() > 256 * 1024 {
            return Err(Error::Invalid("model call response is too large"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let row: Option<(String, String, String, String, String, Option<String>)> =
            sqlx::query_as::query_as(
                "SELECT state,role,provider,model,request_sha256,ledger_reservation_id
                 FROM model_call_reservations WHERE reservation_id=?1",
            )
            .bind(&usage.reservation_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some((state, role, provider, model, request_sha256, ledger_reservation_id)) = row
        else {
            return Err(Error::NotFound);
        };
        if state == "SETTLED" {
            return Err(Error::Conflict("model call is already settled"));
        }
        if !matches!(state.as_str(), "AMBIGUOUS" | "UNKNOWN") {
            return Err(Error::Conflict("model call is not ambiguous or unknown"));
        }
        let role = ModelCallRole::parse(&role).ok_or(Error::Invalid("stored model call role"))?;
        let input = i64::try_from(usage.input_tokens)
            .map_err(|_| Error::Invalid("model call input usage"))?;
        let output = i64::try_from(usage.output_tokens)
            .map_err(|_| Error::Invalid("model call output usage"))?;
        let total = i64::try_from(usage.total_tokens)
            .map_err(|_| Error::Invalid("model call total usage"))?;
        let cost = i64::try_from(usage.cost_micros)
            .map_err(|_| Error::Invalid("model call cost usage"))?;
        let now = Utc::now();
        sqlx::query::query(
            "UPDATE model_call_reservations
             SET state='SETTLED',input_tokens=?1,output_tokens=?2,total_tokens=?3,cost_micros=?4,
                 usage_known=1,response_text=?5,error=NULL,updated_at=?6
             WHERE reservation_id=?7 AND state IN ('AMBIGUOUS','UNKNOWN')",
        )
        .bind(input)
        .bind(output)
        .bind(total)
        .bind(cost)
        .bind(&usage.content)
        .bind(now.to_rfc3339())
        .bind(&usage.reservation_id)
        .execute(&mut *transaction)
        .await?;
        if let Some(ledger_id) = &ledger_reservation_id {
            let digest = model_call_settlement_digest(
                ledger_id,
                usage.input_tokens,
                usage.output_tokens,
                usage.total_tokens,
                usage.cost_micros,
                usage.usage_known,
            );
            super::inference_ledger::settle_or_reconcile_in_tx(
                &mut transaction,
                ledger_id,
                UsdMicros::new(usage.cost_micros)
                    .map_err(|_| Error::Invalid("model call cost usage"))?,
                &digest,
                actor,
                evidence_ref,
                now.timestamp_millis(),
            )
            .await?;
        }
        let objective_id: String = sqlx::query::query(
            "SELECT objective_id FROM model_call_reservations WHERE reservation_id=?1",
        )
        .bind(&usage.reservation_id)
        .fetch_one(&mut *transaction)
        .await?
        .try_get("objective_id")?;
        record_event(
            &mut transaction,
            &objective_id,
            "model.call_resolved",
            &format!(
                "reservation={} actor={actor} late_settlement cost={}",
                usage.reservation_id, usage.cost_micros
            ),
        )
        .await?;
        transaction.commit().await?;
        Ok(ModelCallResult {
            reservation_id: usage.reservation_id.clone(),
            role,
            provider,
            model,
            request_sha256,
            content: usage.content.clone(),
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            total_tokens: usage.total_tokens,
            cost_micros: usage.cost_micros,
            usage_known: true,
        })
    }

    pub async fn release_model_call(
        &self,
        reservation_id: &str,
        reason: &str,
        ambiguous: bool,
    ) -> Result<(), Error> {
        if reason.trim().is_empty() || reason.len() > 500 {
            return Err(Error::Invalid("model call release reason"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let state = if ambiguous { "AMBIGUOUS" } else { "RELEASED" };
        let now = Utc::now().to_rfc3339();
        let objective_id: Option<(String, Option<String>, String, Option<i64>)> =
            sqlx::query_as::query_as(
                "SELECT objective_id,ledger_reservation_id,request_sha256,dispatched_at_ms
                 FROM model_call_reservations WHERE reservation_id=?1 AND state='RESERVED'",
            )
            .bind(reservation_id)
            .fetch_optional(&mut *transaction)
            .await?;
        let Some((objective_id, ledger_reservation_id, request_sha256, dispatched_at_ms)) =
            objective_id
        else {
            return Err(Error::Conflict("model call is not reserved"));
        };
        if !ambiguous && dispatched_at_ms.is_some() {
            return Err(Error::Conflict(
                "a dispatched model call cannot be released; reconciliation is required",
            ));
        }
        sqlx::query::query(
            "UPDATE model_call_reservations SET state=?1,error=?2,updated_at=?3
             WHERE reservation_id=?4 AND state='RESERVED'",
        )
        .bind(state)
        .bind(reason)
        .bind(&now)
        .bind(reservation_id)
        .execute(&mut *transaction)
        .await?;
        if let Some(ledger_id) = &ledger_reservation_id {
            let ledger_now_ms = Utc::now().timestamp_millis();
            if ambiguous {
                super::inference_ledger::mark_inference_ambiguous_in_tx(
                    &mut transaction,
                    ledger_id,
                    "core:model_call",
                    &format!("model_call:{reservation_id}:release"),
                    &request_sha256,
                    ledger_now_ms,
                )
                .await?;
            } else {
                super::inference_ledger::release_inference_in_tx(
                    &mut transaction,
                    ledger_id,
                    "core:model_call",
                    &format!("model_call:{reservation_id}:release"),
                    ledger_now_ms,
                )
                .await?;
            }
        }
        record_event(
            &mut transaction,
            &objective_id,
            "model.call_released",
            &format!("reservation={reservation_id} state={state} reason={reason}"),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn resolve_ambiguous_model_call(
        &self,
        reservation_id: &str,
        actor: &str,
        reason: &str,
    ) -> Result<(), Error> {
        if actor.trim().is_empty()
            || actor.len() > 128
            || reason.trim().is_empty()
            || reason.len() > 500
        {
            return Err(Error::Invalid("model call resolution identity"));
        }
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let objective_id: Option<(String, Option<String>)> = sqlx::query_as::query_as(
            "SELECT objective_id,ledger_reservation_id FROM model_call_reservations
             WHERE reservation_id=?1 AND state IN ('AMBIGUOUS','UNKNOWN')",
        )
        .bind(reservation_id)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some((objective_id, ledger_reservation_id)) = objective_id else {
            return Err(Error::Conflict("model call is not ambiguous"));
        };
        sqlx::query::query(
            "UPDATE model_call_reservations SET state='RELEASED',error=?1,updated_at=?2
             WHERE reservation_id=?3 AND state IN ('AMBIGUOUS','UNKNOWN')",
        )
        .bind(format!("resolved by {actor}: {reason}"))
        .bind(Utc::now().to_rfc3339())
        .bind(reservation_id)
        .execute(&mut *transaction)
        .await?;
        if let Some(ledger_id) = &ledger_reservation_id {
            let evidence_sha256 = sha256_hex(
                format!("model-call-resolution:v1:{reservation_id}:{actor}:{reason}").as_bytes(),
            );
            super::inference_ledger::release_or_reconcile_in_tx(
                &mut transaction,
                ledger_id,
                actor,
                &format!("model_call:{reservation_id}:resolve"),
                &evidence_sha256,
                Utc::now().timestamp_millis(),
            )
            .await?;
        }
        record_event(
            &mut transaction,
            &objective_id,
            "model.call_resolved",
            &format!("reservation={reservation_id} actor={actor} reason={reason}"),
        )
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn model_calls_for_scope(
        &self,
        scope_id: &str,
    ) -> Result<Vec<ModelCallRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,
                    model,purpose,request_sha256,input_tokens,output_tokens,total_tokens,
                    cost_micros,max_cost_micros,usage_known,state,COALESCE(error,'') AS error,
                    created_at,updated_at
             FROM model_call_reservations WHERE scope_id=?1 ORDER BY created_at,reservation_id",
        )
        .bind(scope_id)
        .fetch_all(&self.pool)
        .await?;
        model_call_records(rows)
    }

    /// Lead model-call provenance bound to one Lead request. This exposes the
    /// Core reservation identity, route and measured usage without returning
    /// prompts, responses or credentials.
    /// Exact SETTLED `license_evidence_review` reservation for one Lead request.
    /// The fields are private to the database/planning modules; an HTTP caller
    /// cannot construct this proof from payload strings.
    pub async fn lead_license_evidence_reservation(
        &self,
        lead_request_id: &str,
    ) -> Result<LicenseEvidenceReservation, Error> {
        let rows = sqlx::query::query(
            "SELECT m.reservation_id,m.role,m.project_id,m.objective_id,m.scope_id,m.provider,m.model,
                    m.purpose,m.request_sha256,m.state,COALESCE(m.response_text,'') AS response_text,
                    m.principal_id,m.expires_at_ms,COALESCE(l.state,'') AS lead_state,
                    EXISTS(SELECT 1 FROM lead_withdrawals w WHERE w.request_id=m.objective_id) AS withdrawn,
                    m.updated_at
             FROM model_call_reservations m
             LEFT JOIN lead_requests l ON l.id=m.objective_id
             WHERE m.role='LEAD' AND m.objective_id=?1 AND m.purpose='license_evidence_review'
               AND m.state='SETTLED'
             ORDER BY m.created_at DESC,m.reservation_id DESC LIMIT 2",
        )
        .bind(lead_request_id)
        .fetch_all(&self.pool)
        .await?;
        if rows.is_empty() {
            return Err(Error::NotFound);
        }
        if rows.len() > 1 {
            return Err(Error::Conflict(
                "multiple SETTLED license_evidence_review reservations",
            ));
        }
        let row = &rows[0];
        let expires_at_ms: i64 = row.try_get("expires_at_ms")?;
        if expires_at_ms <= Utc::now().timestamp_millis() {
            return Err(Error::Conflict(
                "license_evidence_review reservation expired",
            ));
        }
        Ok(LicenseEvidenceReservation {
            reservation_id: row.try_get("reservation_id")?,
            role: row.try_get("role")?,
            project_id: row.try_get("project_id")?,
            objective_id: row.try_get("objective_id")?,
            scope_id: row.try_get("scope_id")?,
            provider: row.try_get("provider")?,
            model: row.try_get("model")?,
            purpose: row.try_get("purpose")?,
            request_sha256: row.try_get("request_sha256")?,
            state: row.try_get("state")?,
            response_text: row.try_get("response_text")?,
            principal_id: row.try_get("principal_id")?,
            expires_at_ms,
            lead_state: row.try_get("lead_state")?,
            withdrawn: row.try_get("withdrawn")?,
            updated_at: row.try_get("updated_at")?,
        })
    }

    /// Exact SETTLED reservation selected by the gateway's request digest, not
    /// by Lead alone. This is the selector used by the decision consumer.
    pub async fn lead_license_evidence_reservation_for_request(
        &self,
        lead_request_id: &str,
        request_sha256: &str,
    ) -> Result<LicenseEvidenceReservation, Error> {
        let rows = sqlx::query::query(
            "SELECT m.reservation_id,m.role,m.project_id,m.objective_id,m.scope_id,m.provider,m.model,
                    m.purpose,m.request_sha256,m.state,COALESCE(m.response_text,'') AS response_text,
                    m.principal_id,m.expires_at_ms,COALESCE(l.state,'') AS lead_state,
                    EXISTS(SELECT 1 FROM lead_withdrawals w WHERE w.request_id=m.objective_id) AS withdrawn,
                    m.updated_at
             FROM model_call_reservations m
             LEFT JOIN lead_requests l ON l.id=m.objective_id
             WHERE m.role='LEAD' AND m.objective_id=?1 AND m.purpose='license_evidence_review'
               AND m.request_sha256=?2 AND m.state='SETTLED'
             ORDER BY m.created_at DESC,m.reservation_id DESC LIMIT 2",
        )
        .bind(lead_request_id)
        .bind(request_sha256)
        .fetch_all(&self.pool)
        .await?;
        if rows.is_empty() {
            return Err(Error::NotFound);
        }
        if rows.len() > 1 {
            return Err(Error::Conflict(
                "multiple SETTLED license_evidence_review reservations for the exact request",
            ));
        }
        let row = &rows[0];
        let expires_at_ms: i64 = row.try_get("expires_at_ms")?;
        if expires_at_ms <= Utc::now().timestamp_millis() {
            return Err(Error::Conflict(
                "license_evidence_review reservation expired",
            ));
        }
        Ok(LicenseEvidenceReservation {
            reservation_id: row.try_get("reservation_id")?,
            role: row.try_get("role")?,
            project_id: row.try_get("project_id")?,
            objective_id: row.try_get("objective_id")?,
            scope_id: row.try_get("scope_id")?,
            provider: row.try_get("provider")?,
            model: row.try_get("model")?,
            purpose: row.try_get("purpose")?,
            request_sha256: row.try_get("request_sha256")?,
            state: row.try_get("state")?,
            response_text: row.try_get("response_text")?,
            principal_id: row.try_get("principal_id")?,
            expires_at_ms,
            lead_state: row.try_get("lead_state")?,
            withdrawn: row.try_get("withdrawn")?,
            updated_at: row.try_get("updated_at")?,
        })
    }

    pub async fn lead_model_calls(&self, request_id: &str) -> Result<Vec<ModelCallRecord>, Error> {
        let rows = sqlx::query::query(
            "SELECT reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,
                    model,purpose,request_sha256,input_tokens,output_tokens,total_tokens,
                    cost_micros,max_cost_micros,usage_known,state,COALESCE(error,'') AS error,
                    created_at,updated_at
             FROM model_call_reservations
             WHERE role='LEAD' AND objective_id=?1
             ORDER BY created_at,reservation_id",
        )
        .bind(request_id)
        .fetch_all(&self.pool)
        .await?;
        model_call_records(rows)
    }

    /// Every unresolved reservation regardless of age. Unlike the bounded
    /// recent-call listing, this projection must not hide an old ambiguous
    /// reservation that still holds budget.
    /// Deterministically expire reservations whose deadline passed. The
    /// transition and audit event are committed before callers read the full
    /// unresolved ledger, so an expired-but-unswept reservation cannot hide.
    pub async fn expire_model_calls(&self, now_ms: i64) -> Result<(), Error> {
        let _write = self.write_lock.lock().await;
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        expire_reserved_model_calls(&mut transaction, now_ms).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn unresolved_model_calls(&self) -> Result<Vec<ModelCallRecord>, Error> {
        self.expire_model_calls(Utc::now().timestamp_millis())
            .await?;
        let rows = sqlx::query::query(
            "SELECT reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,
                    model,purpose,request_sha256,input_tokens,output_tokens,total_tokens,
                    cost_micros,max_cost_micros,usage_known,state,COALESCE(error,'') AS error,
                    created_at,updated_at
             FROM model_call_reservations
             WHERE state IN ('AMBIGUOUS','UNKNOWN')
             ORDER BY updated_at DESC,reservation_id",
        )
        .fetch_all(&self.pool)
        .await?;
        model_call_records(rows)
    }

    /// Count and reservation ceiling for unresolved model calls whose usage is
    /// unknown. The ceiling comes from `max_cost_micros`, not the observed
    /// `cost_micros` column, because an expired reservation may never have
    /// settled any observed cost.
    pub async fn unresolved_model_call_budget(&self) -> Result<(u64, u64), Error> {
        self.expire_model_calls(Utc::now().timestamp_millis())
            .await?;
        let mut rows = sqlx::query_as::query_as::<_, (i64,)>(
            "SELECT max_cost_micros
             FROM model_call_reservations
             WHERE state IN ('AMBIGUOUS','UNKNOWN') AND usage_known=0",
        )
        .fetch(&self.pool);
        let mut count = 0u64;
        let mut bound = 0u128;
        while let Some((value,)) = rows.try_next().await? {
            count = count
                .checked_add(1)
                .ok_or(Error::Invalid("model call count"))?;
            bound = bound
                .checked_add(
                    u128::try_from(value).map_err(|_| Error::Invalid("model reservation"))?,
                )
                .ok_or(Error::Invalid("model reservation"))?;
        }
        Ok((count, u64::try_from(bound).unwrap_or(u64::MAX)))
    }

    pub async fn model_calls(&self, limit: usize) -> Result<Vec<ModelCallRecord>, Error> {
        let limit = limit.clamp(1, 500) as i64;
        let rows = sqlx::query::query(
            "SELECT reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,
                    model,purpose,request_sha256,input_tokens,output_tokens,total_tokens,
                    cost_micros,max_cost_micros,usage_known,state,COALESCE(error,'') AS error,
                    created_at,updated_at
             FROM model_call_reservations ORDER BY created_at DESC,reservation_id LIMIT ?1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        model_call_records(rows)
    }

    async fn validate_model_call_scope(
        &self,
        transaction: &mut SqliteConnection,
        input: &NewModelCallAuthorization,
    ) -> Result<(), Error> {
        match input.role {
            ModelCallRole::Lead => {
                let row: Option<(String, String, String, String)> = sqlx::query_as::query_as(
                    "SELECT project_id,delegation_id,state,action_id FROM lead_requests WHERE id=?1",
                )
                .bind(&input.objective_id)
                .fetch_optional(&mut *transaction)
                .await?;
                let Some((project_id, delegation_id, state, action_id)) = row else {
                    return Err(Error::NotFound);
                };
                if super::lead::withdrawal_in_tx(transaction, &input.objective_id).await? {
                    return Err(Error::Withdrawn);
                }
                if project_id != input.project_id || scope_id_mismatch(&delegation_id, input) {
                    return Err(Error::Forbidden(
                        "Lead model call is not bound to the request delegation".into(),
                    ));
                }
                // Agentic triage, Planner, Spec Manager and environment review
                // calls are bounded, read-only semantic work over an existing
                // request. They do not advance the Lead lifecycle, grant
                // authority or mutate a frozen plan; Core validates and stores
                // their output separately. They may run outside ASSESSING. The
                // Lead assessment and every other Lead-role purpose remain
                // restricted to an assessing request.
                let bounded_agentic_purpose = matches!(
                    input.purpose.as_str(),
                    "agentic_triage"
                        | "agentic_planner"
                        | "agentic_spec_manager"
                        | "lead_environment_review"
                        | "lead_stack_selection"
                        | "license_evidence_review"
                        | "agentic_plan_consistency_review"
                );
                if state != "ASSESSING" && !bounded_agentic_purpose {
                    return Err(Error::Forbidden(
                        "Lead model call requires an assessing request".into(),
                    ));
                }
                // An intake request freezes an execution-profile revision whose
                // Lead route may differ from the Implementer route used by the
                // Action and the delegation. The old Action/delegation route
                // equality check made such profiles executable but unusable.
                let frozen_lead_route =
                    match super::intake::load_execution_context(transaction, &input.objective_id)
                        .await?
                    {
                        Some(context) => Some(
                            // The context is immutable; loading the exact
                            // revision here also rechecks its stored hash.
                            super::intake::load_frozen_profile_content(transaction, &context)
                                .await?,
                        ),
                        None => None,
                    };
                if input.purpose == "agentic_plan_consistency_review" {
                    // The consistency review is a bounded Planner call. It
                    // must use the active, enabled Planner agent-role route,
                    // never a caller-selected or Lead route substitution.
                    let planner_route: Option<(String, String, i64)> = sqlx::query_as::query_as(
                        "SELECT r.provider,r.model,r.enabled
                             FROM agent_role_route_heads h
                             JOIN agent_role_route_revisions r
                               ON r.role=h.role AND r.revision=h.current_revision
                             WHERE h.role='planner'",
                    )
                    .fetch_optional(&mut *transaction)
                    .await?;
                    let Some((provider, model, enabled)) = planner_route else {
                        return Err(Error::Forbidden(
                            "plan consistency review has no Planner role route".into(),
                        ));
                    };
                    if enabled == 0
                        || provider.trim().is_empty()
                        || model.trim().is_empty()
                        || provider != input.provider
                        || model != input.model
                    {
                        return Err(Error::Forbidden(
                            "plan consistency review route differs from the active Planner role route"
                                .into(),
                        ));
                    }
                } else if let Some(content) = &frozen_lead_route {
                    let route = &content.roles.lead;
                    if route.provider != input.provider || route.model != input.model {
                        return Err(Error::Forbidden(
                            "Lead model call differs from the frozen Lead route".into(),
                        ));
                    }
                } else {
                    let action: Option<(String, String)> =
                        sqlx::query_as::query_as("SELECT provider,model FROM actions WHERE id=?1")
                            .bind(&action_id)
                            .fetch_optional(&mut *transaction)
                            .await?;
                    let Some((provider, model)) = action else {
                        return Err(Error::NotFound);
                    };
                    if provider != input.provider || model != input.model {
                        return Err(Error::Forbidden(
                            "Lead model call route differs from the Action".into(),
                        ));
                    }
                }
                let delegation_version: i64 = sqlx::query_scalar::query_scalar(
                    "SELECT schema_version FROM standing_delegations WHERE id=?1",
                )
                .bind(&delegation_id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(Error::NotFound)?;
                if delegation_version == 2 {
                    let grant =
                        super::delegations::load_delegation_v2(transaction, &delegation_id).await?;
                    grant.validate(Utc::now())?;
                    if grant.principal_id != input.principal_id
                        || grant.project_id != input.project_id
                    {
                        return Err(Error::Forbidden(
                            "Lead model call differs from the active V2 delegation".into(),
                        ));
                    }
                    if frozen_lead_route.is_none()
                        && (grant.route.provider != input.provider
                            || grant.route.model != input.model)
                    {
                        return Err(Error::Forbidden(
                            "Lead model call differs from the active V2 delegation".into(),
                        ));
                    }
                } else {
                    let grant =
                        super::delegations::load_delegation(transaction, &delegation_id).await?;
                    grant.validate(Utc::now())?;
                    if grant.principal_id != input.principal_id
                        || grant.project_id != input.project_id
                    {
                        return Err(Error::Forbidden(
                            "Lead model call differs from the active delegation".into(),
                        ));
                    }
                    if frozen_lead_route.is_none()
                        && (grant.route.provider != input.provider
                            || grant.route.model != input.model)
                    {
                        return Err(Error::Forbidden(
                            "Lead model call differs from the active delegation".into(),
                        ));
                    }
                }
            }
            ModelCallRole::SemanticReviewer => {
                let row: Option<(String, String, String, Option<String>, String)> =
                    sqlx::query_as::query_as(
                        "SELECT ac.project_id,cd.implementer_id,c.status,e.profile_revision_id,
                                COALESCE(ca.provider,'') || '|' || COALESCE(ca.model,'')
                         FROM candidates cd
                         JOIN attempts a ON a.id=cd.attempt_id
                         JOIN runs r ON r.id=a.run_id
                         JOIN campaigns c ON c.id=r.campaign_id
                         JOIN actions ac ON ac.id=c.action_id
                         LEFT JOIN campaign_authorizations ca ON ca.campaign_id=c.id
                         LEFT JOIN lead_start_evidence e ON e.campaign_id=c.id
                         WHERE cd.id=?1",
                    )
                    .bind(&input.objective_id)
                    .fetch_optional(&mut *transaction)
                    .await?;
                let Some((
                    project_id,
                    implementer_id,
                    campaign_status,
                    profile_revision_id,
                    legacy_route,
                )) = row
                else {
                    return Err(Error::NotFound);
                };
                if project_id != input.project_id
                    || input.scope_id != input.objective_id
                    || campaign_status != "AUTHORIZED"
                {
                    return Err(Error::Forbidden(
                        "review model call is not bound to an authorized candidate campaign".into(),
                    ));
                }
                if input.principal_id == implementer_id {
                    return Err(Error::Forbidden(
                        "implementer cannot request an independent review".into(),
                    ));
                }
                // A Campaign started from a frozen Execution Profile must use
                // the exact semanticReviewer route declared by that immutable
                // revision. The Campaign authorization only carries the
                // implementer route and is a legacy fallback, never a
                // substitute for a frozen profile.
                let route = match profile_revision_id {
                    Some(revision_id) => {
                        let row: Option<(String,)> = sqlx::query_as::query_as(
                            "SELECT content_json FROM execution_profile_revisions
                             WHERE revision_id=?1",
                        )
                        .bind(&revision_id)
                        .fetch_optional(&mut *transaction)
                        .await?;
                        let Some((content_json,)) = row else {
                            return Err(Error::Forbidden(
                                "frozen execution profile revision is missing".into(),
                            ));
                        };
                        let content: crate::execution_profile::ExecutionProfileContent =
                            serde_json::from_str(&content_json).map_err(|_| {
                                Error::Conflict("stored execution profile content is invalid")
                            })?;
                        (
                            content.roles.semantic_reviewer.provider,
                            content.roles.semantic_reviewer.model,
                        )
                    }
                    None => {
                        let (provider, model) = legacy_route.split_once('|').ok_or(
                            Error::Forbidden("review model call has no frozen route".into()),
                        )?;
                        (provider.to_owned(), model.to_owned())
                    }
                };
                if !route.0.is_empty() && (route.0 != input.provider || route.1 != input.model) {
                    return Err(Error::Forbidden(
                        "review model call route differs from the frozen reviewer route".into(),
                    ));
                }
            }
            ModelCallRole::Evaluation => {
                if input.scope_id != input.objective_id {
                    return Err(Error::Forbidden(
                        "evaluation model call scope must identify the evaluation".into(),
                    ));
                }
            }
            ModelCallRole::Agent => {
                // The route was resolved from the exact `agent_role_route`
                // revision before this call. Core still verifies that the
                // campaign belongs to the claimed project and that the call is
                // scoped to the campaign/handoff identity.
                if input.scope_id.trim().is_empty() {
                    return Err(Error::Forbidden(
                        "agent model call requires a handoff or operation scope".into(),
                    ));
                }
                let row: Option<(String,)> = sqlx::query_as::query_as(
                    "SELECT ac.project_id
                     FROM campaigns c JOIN actions ac ON ac.id=c.action_id
                     WHERE c.id=?1",
                )
                .bind(&input.objective_id)
                .fetch_optional(&mut *transaction)
                .await?;
                let Some((project_id,)) = row else {
                    return Err(Error::NotFound);
                };
                if project_id != input.project_id {
                    return Err(Error::Forbidden(
                        "agent model call campaign differs from the project".into(),
                    ));
                }
            }
        }
        Ok(())
    }
}

fn validate_model_call_authorization(input: &NewModelCallAuthorization) -> Result<(), Error> {
    for (value, max) in [
        (input.principal_id.as_str(), 128),
        (input.project_id.as_str(), 128),
        (input.objective_id.as_str(), 128),
        (input.scope_id.as_str(), 128),
        (input.provider.as_str(), 200),
        (input.model.as_str(), 200),
        (input.purpose.as_str(), 64),
    ] {
        if value.trim().is_empty() || value.len() > max || value.chars().any(char::is_control) {
            return Err(Error::Invalid("model call identity"));
        }
        if value.chars().any(char::is_whitespace) {
            return Err(Error::Invalid("model call identity"));
        }
    }
    if !is_sha256(&input.request_sha256) {
        return Err(Error::Invalid("model call request digest"));
    }
    if input.estimated_input_tokens == 0 || input.estimated_cost_micros == 0 {
        return Err(Error::Invalid("model call budget request"));
    }
    // `clamp_model_call_authorization` has already reduced every policy field
    // to its technical ceiling. Reject only impossible values here; the
    // ceiling itself remains available for subscription/legacy callers and is
    // never interpreted as a productivity or spending policy by Core.
    if input.policy.max_input_tokens == 0
        || input.policy.max_output_tokens == 0
        || input.policy.max_cost_micros == 0
    {
        return Err(Error::Invalid("model call policy"));
    }
    Ok(())
}

fn clamp_model_call_policy(policy: ModelCallPolicy) -> (ModelCallPolicy, bool) {
    let clamped = ModelCallPolicy {
        max_input_tokens: policy
            .max_input_tokens
            .min(crate::execution_policy::SAFE_MAX_MODEL_CALL_INPUT_TOKENS),
        max_output_tokens: policy
            .max_output_tokens
            .min(crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS),
        max_cost_micros: policy
            .max_cost_micros
            .min(crate::execution_policy::SAFE_MAX_MODEL_CALL_COST_MICROS),
    };
    (clamped, clamped != policy)
}

fn clamp_model_call_authorization(
    input: &NewModelCallAuthorization,
) -> (NewModelCallAuthorization, bool) {
    let mut normalized = input.clone();
    let (policy, mut capped) = clamp_model_call_policy(input.policy);
    normalized.policy = policy;
    if let Some(global) = input.global_policy {
        let (global, global_capped) = clamp_model_call_policy(global);
        normalized.global_policy = Some(global);
        capped |= global_capped;
    }
    (normalized, capped)
}

fn scope_id_mismatch(expected: &str, input: &NewModelCallAuthorization) -> bool {
    expected != input.scope_id
}

async fn expire_reserved_model_calls(
    connection: &mut SqliteConnection,
    now_ms: i64,
) -> Result<(), Error> {
    let expired: Vec<(String, String, String, Option<String>)> = sqlx::query_as::query_as(
        "SELECT reservation_id,objective_id,request_sha256,ledger_reservation_id
         FROM model_call_reservations
         WHERE state='RESERVED' AND expires_at_ms<=?1",
    )
    .bind(now_ms)
    .fetch_all(&mut *connection)
    .await?;
    for (reservation_id, objective_id, request_sha256, ledger_reservation_id) in expired {
        sqlx::query::query(
            "UPDATE model_call_reservations
             SET state='AMBIGUOUS',error='reservation expired before settlement',updated_at=?1
             WHERE reservation_id=?2 AND state='RESERVED'",
        )
        .bind(Utc::now().to_rfc3339())
        .bind(&reservation_id)
        .execute(&mut *connection)
        .await?;
        if let Some(ledger_id) = &ledger_reservation_id {
            super::inference_ledger::mark_inference_ambiguous_in_tx(
                connection,
                ledger_id,
                "core:expiry",
                &format!("model_call:{reservation_id}:expiry"),
                &request_sha256,
                now_ms,
            )
            .await?;
        }
        record_event(
            connection,
            &objective_id,
            "model.call_ambiguous",
            &format!("reservation={reservation_id} expired"),
        )
        .await?;
    }
    Ok(())
}

async fn load_model_call_identity(
    connection: &mut SqliteConnection,
    input: &NewModelCallAuthorization,
) -> Result<Option<ModelCallRecord>, Error> {
    let row: Option<IdentityRow> = sqlx::query_as::query_as(
        "SELECT reservation_id,role,state,input_tokens,output_tokens,total_tokens,cost_micros,
                    max_cost_micros,usage_known,provider,model,created_at,updated_at
             FROM model_call_reservations
             WHERE role=?1 AND objective_id=?2 AND request_sha256=?3
             ORDER BY created_at DESC LIMIT 1",
    )
    .bind(input.role.as_str())
    .bind(&input.objective_id)
    .bind(input.request_sha256.to_ascii_lowercase())
    .fetch_optional(&mut *connection)
    .await?;
    row.map(
        |(
            reservation_id,
            role,
            state,
            input_tokens,
            output_tokens,
            total_tokens,
            cost_micros,
            max_cost_micros,
            usage_known,
            provider,
            model,
            created_at,
            updated_at,
        )| {
            Ok(ModelCallRecord {
                reservation_id,
                role: ModelCallRole::parse(&role)
                    .ok_or(Error::Invalid("stored model call role"))?,
                principal_id: input.principal_id.clone(),
                project_id: input.project_id.clone(),
                objective_id: input.objective_id.clone(),
                scope_id: input.scope_id.clone(),
                provider,
                model,
                purpose: input.purpose.clone(),
                request_sha256: input.request_sha256.to_ascii_lowercase(),
                input_tokens: u64::try_from(input_tokens)
                    .map_err(|_| Error::Invalid("stored model call input"))?,
                output_tokens: u64::try_from(output_tokens)
                    .map_err(|_| Error::Invalid("stored model call output"))?,
                total_tokens: u64::try_from(total_tokens)
                    .map_err(|_| Error::Invalid("stored model call total"))?,
                cost_micros: u64::try_from(cost_micros)
                    .map_err(|_| Error::Invalid("stored model call cost"))?,
                max_cost_micros: u64::try_from(max_cost_micros)
                    .map_err(|_| Error::Invalid("stored model call reservation"))?,
                usage_known: usage_known != 0,
                state,
                error: String::new(),
                created_at,
                updated_at,
            })
        },
    )
    .transpose()
}

async fn replay_model_call(
    connection: &mut SqliteConnection,
    record: &ModelCallRecord,
) -> Result<ModelCallResult, Error> {
    replay_model_call_by_id(connection, &record.reservation_id).await
}

async fn replay_model_call_by_id(
    connection: &mut SqliteConnection,
    reservation_id: &str,
) -> Result<ModelCallResult, Error> {
    let row: Option<ReplayRow> = sqlx::query_as::query_as(
        "SELECT role,provider,model,request_sha256,COALESCE(response_text,''),state,
                    input_tokens,output_tokens,total_tokens,cost_micros,usage_known
             FROM model_call_reservations WHERE reservation_id=?1",
    )
    .bind(reservation_id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((
        role,
        provider,
        model,
        request_sha256,
        content,
        state,
        input_tokens,
        output_tokens,
        total_tokens,
        cost_micros,
        usage_known,
    )) = row
    else {
        return Err(Error::NotFound);
    };
    if state != "SETTLED" {
        return Err(Error::Conflict("model call is not settled"));
    }
    Ok(ModelCallResult {
        reservation_id: reservation_id.to_owned(),
        role: ModelCallRole::parse(&role).ok_or(Error::Invalid("stored model call role"))?,
        provider,
        model,
        request_sha256,
        content,
        input_tokens: u64::try_from(input_tokens)
            .map_err(|_| Error::Invalid("stored model call input"))?,
        output_tokens: u64::try_from(output_tokens)
            .map_err(|_| Error::Invalid("stored model call output"))?,
        total_tokens: u64::try_from(total_tokens)
            .map_err(|_| Error::Invalid("stored model call total"))?,
        cost_micros: u64::try_from(cost_micros)
            .map_err(|_| Error::Invalid("stored model call cost"))?,
        usage_known: usage_known != 0,
    })
}

fn model_call_records(rows: Vec<sqlx_sqlite::SqliteRow>) -> Result<Vec<ModelCallRecord>, Error> {
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let role: String = row.try_get("role")?;
        let input_tokens: i64 = row.try_get("input_tokens")?;
        let output_tokens: i64 = row.try_get("output_tokens")?;
        let total_tokens: i64 = row.try_get("total_tokens")?;
        let cost_micros: i64 = row.try_get("cost_micros")?;
        let max_cost_micros: i64 = row.try_get("max_cost_micros")?;
        let usage_known: i64 = row.try_get("usage_known")?;
        records.push(ModelCallRecord {
            reservation_id: row.try_get("reservation_id")?,
            role: ModelCallRole::parse(&role).ok_or(Error::Invalid("stored model call role"))?,
            principal_id: row.try_get("principal_id")?,
            project_id: row.try_get("project_id")?,
            objective_id: row.try_get("objective_id")?,
            scope_id: row.try_get("scope_id")?,
            provider: row.try_get("provider")?,
            model: row.try_get("model")?,
            purpose: row.try_get("purpose")?,
            request_sha256: row.try_get("request_sha256")?,
            input_tokens: u64::try_from(input_tokens)
                .map_err(|_| Error::Invalid("stored model call input"))?,
            output_tokens: u64::try_from(output_tokens)
                .map_err(|_| Error::Invalid("stored model call output"))?,
            total_tokens: u64::try_from(total_tokens)
                .map_err(|_| Error::Invalid("stored model call total"))?,
            cost_micros: u64::try_from(cost_micros)
                .map_err(|_| Error::Invalid("stored model call cost"))?,
            max_cost_micros: u64::try_from(max_cost_micros)
                .map_err(|_| Error::Invalid("stored model call reservation"))?,
            usage_known: usage_known != 0,
            state: row.try_get("state")?,
            error: row.try_get("error")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        });
    }
    Ok(records)
}

/// Sum model-call token/cost columns in checked `u128` arithmetic while
/// streaming the matching rows. SQLite's `SUM()` over a signed `INTEGER`
/// column raises `integer overflow` as soon as a single scope contains enough
/// legacy large reservations; materializing the whole history into a `Vec`
/// would instead move the failure into process memory. If a total exceeds
/// `u64` it saturates at `u64::MAX`, which can only make a budget look
/// exhausted (fail-closed) and never grants additional authority.
async fn model_call_totals(
    connection: &mut SqliteConnection,
    sql: &'static str,
    key: &str,
    field: &'static str,
) -> Result<(u64, u64, u64), Error> {
    let totals = super::accounting::checked_stream_totals(
        connection,
        sql,
        &[key],
        &["input_tokens", "output_tokens", "cost_micros"],
        field,
    )
    .await?;
    let [input, output, cost] = totals.as_slice() else {
        return Err(Error::Invalid(field));
    };
    Ok((*input, *output, *cost))
}

async fn model_call_role_usage(
    connection: &mut SqliteConnection,
    role: ModelCallRole,
) -> Result<(u64, u64, u64), Error> {
    model_call_totals(
        connection,
        "SELECT input_tokens,output_tokens,cost_micros
         FROM model_call_reservations WHERE role=?1 AND state='SETTLED'",
        role.as_str(),
        "model usage",
    )
    .await
}

async fn model_call_role_reservations(
    connection: &mut SqliteConnection,
    role: ModelCallRole,
) -> Result<(u64, u64, u64), Error> {
    model_call_totals(
        connection,
        "SELECT max_input_tokens AS input_tokens,
                max_output_tokens AS output_tokens,
                max_cost_micros AS cost_micros
         FROM model_call_reservations
         WHERE role=?1 AND state IN ('RESERVED','AMBIGUOUS','UNKNOWN')",
        role.as_str(),
        "model reservation",
    )
    .await
}

async fn model_call_usage(
    connection: &mut SqliteConnection,
    scope_id: &str,
) -> Result<(u64, u64, u64), Error> {
    model_call_totals(
        connection,
        "SELECT input_tokens,output_tokens,cost_micros
         FROM model_call_reservations WHERE scope_id=?1 AND state='SETTLED'",
        scope_id,
        "model usage",
    )
    .await
}

async fn model_call_reservations(
    connection: &mut SqliteConnection,
    scope_id: &str,
) -> Result<(u64, u64, u64), Error> {
    model_call_totals(
        connection,
        "SELECT max_input_tokens AS input_tokens,
                max_output_tokens AS output_tokens,
                max_cost_micros AS cost_micros
         FROM model_call_reservations
         WHERE scope_id=?1 AND state IN ('RESERVED','AMBIGUOUS','UNKNOWN')",
        scope_id,
        "model reservation",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inference_ledger::NewInferenceEnvelope;

    fn evaluation_input(scope: &str) -> NewModelCallAuthorization {
        NewModelCallAuthorization {
            role: ModelCallRole::Evaluation,
            principal_id: "evaluator".into(),
            project_id: "project".into(),
            objective_id: scope.into(),
            scope_id: scope.into(),
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            purpose: "evaluate".into(),
            request_sha256: "c".repeat(64),
            estimated_input_tokens: 100,
            requested_output_tokens: 50,
            estimated_cost_micros: 500,
            policy: ModelCallPolicy {
                max_input_tokens: 1_000,
                max_output_tokens: 1_000,
                max_cost_micros: 1_000,
            },
            global_policy: None,
        }
    }

    async fn project_db(prefix: &str) -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!("{prefix}-{}.sqlite", Uuid::new_v4()));
        let db = Database::open(&path).await.unwrap();
        sqlx::query::query(
            "INSERT INTO projects(id,repository,base_commit,created_at,identity)
             VALUES ('project','/fixture','base',?1,'')",
        )
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        (path, db)
    }

    #[test]
    fn every_model_call_role_uses_the_same_technical_ceiling() {
        for role in [
            ModelCallRole::Lead,
            ModelCallRole::SemanticReviewer,
            ModelCallRole::Evaluation,
        ] {
            let mut input = evaluation_input("ceiling-scope");
            input.role = role;
            input.policy = ModelCallPolicy {
                max_input_tokens: u64::MAX,
                max_output_tokens: i64::MAX as u64,
                max_cost_micros: i64::MAX as u64,
            };
            input.global_policy = Some(input.policy);
            let (normalized, capped) = clamp_model_call_authorization(&input);
            assert!(capped, "{role:?} must report the ceiling clamp");
            assert_eq!(
                normalized.policy,
                ModelCallPolicy {
                    max_input_tokens: crate::execution_policy::SAFE_MAX_MODEL_CALL_INPUT_TOKENS,
                    max_output_tokens: crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS,
                    max_cost_micros: crate::execution_policy::SAFE_MAX_MODEL_CALL_COST_MICROS,
                }
            );
            assert_eq!(normalized.global_policy, Some(normalized.policy));
        }
    }

    #[test]
    fn lower_model_call_policy_is_not_reinterpreted_by_the_ceiling() {
        let mut input = evaluation_input("lower-budget");
        input.policy = ModelCallPolicy {
            max_input_tokens: 400,
            max_output_tokens: 50,
            max_cost_micros: 1_000,
        };
        let (normalized, capped) = clamp_model_call_authorization(&input);
        assert!(!capped);
        assert_eq!(normalized.policy, input.policy);
    }

    async fn envelope_for(db: &Database, request_id: &str) -> String {
        db.create_inference_envelope(&NewInferenceEnvelope {
            request_id: request_id.into(),
            project_id: "project".into(),
            authorized_micros: UsdMicros::new(5_000).unwrap(),
            actor: "operator".into(),
            scope_sha256: "a".repeat(64),
            evidence_sha256: "b".repeat(64),
            idempotency_key: format!("envelope-{request_id}"),
        })
        .await
        .unwrap()
        .envelope_id
    }

    async fn quote_with(db: &Database, input_tokens: u64, output_tokens: u64) {
        sqlx::query::query(
            "INSERT INTO provider_settings
             (provider,kind,model,base_url,auth_mode,credential_secret,
              credential_fingerprint,metadata_json,enabled,is_default,max_turns,max_input_tokens,
              max_output_tokens,max_cost_micros,input_micros_per_million,
              output_micros_per_million,revision,updated_at)
             VALUES ('opencode-go','openai-chat-completions','deepseek-v4.1-flash','http://127.0.0.1:9',
                     'api_key','cipher','fingerprint','',1,0,1,?1,?2,?3,1000000,0,1,?4)
             ON CONFLICT(provider) DO UPDATE SET
               max_input_tokens=excluded.max_input_tokens,
               max_output_tokens=excluded.max_output_tokens,
               max_cost_micros=excluded.max_cost_micros,
               input_micros_per_million=excluded.input_micros_per_million,
               output_micros_per_million=excluded.output_micros_per_million,
               revision=excluded.revision,updated_at=excluded.updated_at",
        )
        .bind(i64::try_from(input_tokens).unwrap())
        .bind(i64::try_from(output_tokens).unwrap())
        .bind(i64::try_from(input_tokens + output_tokens).unwrap())
        .bind(Utc::now().to_rfc3339())
        .execute(&db.pool)
        .await
        .unwrap();
        db.create_inference_pricing_quote(&crate::inference_ledger::NewInferencePricingQuote {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            revision: 1,
            evidence_sha256: "f".repeat(64),
            actor: "operator".into(),
        })
        .await
        .unwrap();
    }

    async fn quote(db: &Database) {
        quote_with(db, 250, 250).await;
    }

    #[tokio::test]
    async fn model_call_cannot_reach_dispatch_without_subscription_funding() {
        let (path, db) = project_db("factory-model-call-dispatch").await;
        quote(&db).await;
        let scope = "evaluation-dispatch";
        envelope_for(&db, scope).await;
        assert!(matches!(
            db.authorize_model_call(&evaluation_input(scope)).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0, "no dispatch reservation may be created");
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn existing_monetary_envelope_does_not_substitute_for_subscription_evidence() {
        let (path, db) = project_db("factory-model-call-dispatch-revoke").await;
        quote(&db).await;
        let scope = "evaluation-revoked";
        envelope_for(&db, scope).await;
        assert!(matches!(
            db.authorize_model_call(&evaluation_input(scope)).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn core_dispatch_refuses_missing_subscription_funding_after_reservation() {
        let (path, db) = project_db("factory-model-call-subscription-fence").await;
        let now = Utc::now().to_rfc3339();
        sqlx::query::query(
            "INSERT INTO actions
             (id,project_id,objective,provider,model,risk,status,objective_sha256,created_at)
             VALUES ('action-subscription','project','objective','opencode','model',
                     'R0','AUTHORIZED','hash',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO campaigns(id,action_id,status,created_at)
             VALUES ('campaign-subscription','action-subscription','AUTHORIZED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO runs VALUES ('run-subscription','campaign-subscription','QUEUED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO attempts(id,run_id,status,created_at)
             VALUES ('attempt-subscription','run-subscription','ACCEPTED',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query::query(
            "INSERT INTO candidates(id,attempt_id,action_spec_sha256,commit_sha,tree_sha,
                                    implementer_id,created_at)
             VALUES ('candidate-subscription','attempt-subscription','hash','commit','tree',
                     'worker',?1)",
        )
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();
        let request = evaluation_input("candidate-subscription");
        sqlx::query::query(
            "INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,state,expires_at_ms,created_at,updated_at)
             VALUES ('reservation-subscription','EVALUATION','evaluator','project',?1,?1,
                     'opencode-go','deepseek-v4.1-flash','evaluate',?2,100,100,200,1000,
                     'RESERVED',?3,?4,?4)",
        )
        .bind(&request.objective_id)
        .bind(&request.request_sha256)
        .bind(Utc::now().timestamp_millis() + 60_000)
        .bind(&now)
        .execute(&db.pool)
        .await
        .unwrap();

        let error = db
            .acquire_model_call_dispatch("reservation-subscription", "provider-request")
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                Error::SubscriptionFunding(SubscriptionFundingRefusal::BindingRequired)
            ),
            "Core dispatch must refuse missing funding before writing dispatch intent: {error:?}"
        );
        let dispatched: (Option<i64>,) = sqlx::query_as::query_as(
            "SELECT dispatched_at_ms FROM model_call_reservations
             WHERE reservation_id='reservation-subscription'",
        )
        .fetch_one(&db.pool)
        .await
        .unwrap();
        assert!(
            dispatched.0.is_none(),
            "refusal must precede dispatch intent"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn lead_model_call_refuses_without_request_level_subscription_evidence() {
        let (path, db) = project_db("factory-lead-subscription-funding").await;
        let mut connection = db.pool.acquire().await.unwrap();
        let error = model_call_funding(
            &mut connection,
            ModelCallRole::Lead,
            "lead-request-without-subscription-binding",
            "opencode-go",
            "deepseek-v4.1-flash",
        )
        .await
        .unwrap_err();
        assert!(
            matches!(
                error,
                Error::SubscriptionFunding(SubscriptionFundingRefusal::BindingRequired)
            ),
            "Lead inference must not use a monetary request envelope under subscription-only policy: {error:?}"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn core_campaign_model_admission_refuses_missing_subscription_binding() {
        let (path, db) = project_db("factory-core-subscription-funding-missing").await;
        let mut connection = db.pool.acquire().await.unwrap();
        let error = campaign_requirement_to_funding(
            &mut connection,
            "campaign-without-funding",
            "opencode-go",
            "deepseek-v4.1-flash",
        )
        .await
        .unwrap_err();
        assert!(
            matches!(
                error,
                Error::SubscriptionFunding(SubscriptionFundingRefusal::BindingRequired)
            ),
            "Core campaign inference must refuse before reservation without subscription evidence: {error:?}"
        );
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v2_monetary_quote_does_not_bypass_subscription_only_policy() {
        let (path, db) = project_db("factory-model-call-token-quote").await;
        quote_with(&db, 50, 25).await;
        let scope = "evaluation-token-bound";
        envelope_for(&db, scope).await;
        let mut input = evaluation_input(scope);
        input.estimated_input_tokens = 100;
        assert!(matches!(
            db.authorize_model_call(&input).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let mut fitting = evaluation_input(scope);
        fitting.estimated_input_tokens = 40;
        fitting.requested_output_tokens = 20;
        assert!(matches!(
            db.authorize_model_call(&fitting).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn historical_usage_does_not_substitute_for_subscription_evidence() {
        let (path, db) = project_db("factory-model-call-history").await;
        quote(&db).await;
        let scope = "evaluation-history";
        envelope_for(&db, scope).await;
        for digest in ["a".repeat(64), "b".repeat(64)] {
            sqlx::query::query(
                "INSERT INTO model_call_reservations
                 (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
                  purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
                  max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
                  state,expires_at_ms,created_at,updated_at)
                 VALUES (?1,'EVALUATION','evaluator','project',?2,?2,'opencode-go',
                         'deepseek-v4.1-flash','evaluate',?3,1000000,1000000,2000000,1000000,
                         1000000,1000000,2000000,1000000,1,'SETTLED',1,'now','now')",
            )
            .bind(format!("history-{}", digest))
            .bind(scope)
            .bind(digest)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        assert!(matches!(
            db.authorize_model_call(&evaluation_input(scope)).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v2_without_envelope_fails_before_a_billable_model_call() {
        let (path, db) = project_db("factory-model-call-v2").await;
        db.set_inference_ledger_mode_v2("operator", &"e".repeat(64))
            .await
            .unwrap();
        assert!(matches!(
            db.authorize_model_call(&evaluation_input("evaluation-v2"))
                .await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (count,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(count, 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn v1_without_subscription_binding_is_not_legacy_dispatch_authority() {
        let (path, db) = project_db("factory-model-call-v1").await;
        assert!(matches!(
            db.authorize_model_call(&evaluation_input("evaluation-v1"))
                .await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (count,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(count, 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn envelope_bound_model_call_cannot_use_billable_fallback() {
        let (path, db) = project_db("factory-model-call-ledger").await;
        let scope = "evaluation-ledger";
        envelope_for(&db, scope).await;
        assert!(matches!(
            db.authorize_model_call(&evaluation_input(scope)).await,
            Err(Error::SubscriptionFunding(
                SubscriptionFundingRefusal::BindingRequired
            ))
        ));
        let (reservations,): (i64,) =
            sqlx::query_as::query_as("SELECT COUNT(*) FROM model_call_reservations")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(reservations, 0);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn long_model_call_history_is_folded_without_materializing_it() {
        let (path, db) = project_db("factory-model-call-stream").await;
        // `model_call_totals` consumes the query with `fetch`/`try_next`; this
        // fixture exercises a long history through that streaming fold rather
        // than a `fetch_all` vector. The exact total also proves the fold did
        // not truncate or wrap at the 10k row boundary.
        sqlx::query::query(
            "WITH RECURSIVE seq(n) AS (
               SELECT 1
               UNION ALL
               SELECT n+1 FROM seq WHERE n < 10000
             )
             INSERT INTO model_call_reservations
             (reservation_id,role,principal_id,project_id,objective_id,scope_id,provider,model,
              purpose,request_sha256,max_input_tokens,max_output_tokens,max_total_tokens,
              max_cost_micros,input_tokens,output_tokens,total_tokens,cost_micros,usage_known,
              state,expires_at_ms,created_at,updated_at)
             SELECT 'stream-'||n,'EVALUATION','evaluator','project','stream','stream',
                    'opencode-go','deepseek-v4.1-flash','evaluate',printf('%064d',n),
                    10,10,20,10,1,1,2,1,1,'SETTLED',1,'now','now'
             FROM seq",
        )
        .execute(&db.pool)
        .await
        .unwrap();
        let mut connection = db.pool.acquire().await.unwrap();
        assert_eq!(
            model_call_usage(&mut connection, "stream").await.unwrap(),
            (10_000, 10_000, 10_000)
        );
        assert_eq!(
            model_call_role_usage(&mut connection, ModelCallRole::Evaluation)
                .await
                .unwrap(),
            (10_000, 10_000, 10_000)
        );
        drop(connection);
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn agent_calls_use_the_existing_auxiliary_ledger_role_and_keep_their_purpose() {
        assert_eq!(
            model_call_ledger_role(ModelCallRole::Agent),
            crate::execution_policy::InferenceRole::Auxiliary
        );
        assert_eq!(ModelCallRole::Agent.as_str(), "AGENT");
        assert_eq!(ModelCallRole::parse("AGENT"), Some(ModelCallRole::Agent));
    }
}
