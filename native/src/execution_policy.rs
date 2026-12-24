//! Shared Execution Policy V2 and inference-ledger interface.
//!
//! This module is the frozen boundary between the execution-policy lane and the
//! shared-ledger lane. It contains typed identities, policy versions, progress
//! supervision values and monetary ledger DTOs; it deliberately contains no
//! database access, no provider call and no authorization decision.
//!
//! Decision mechanism: `DETERMINISTIC`. Money arithmetic, continuation
//! classification and input validation are mechanical. A model never creates,
//! widens or settles a monetary authorization.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::provider_catalog::ProviderConnection;

/// Largest amount representable without overflowing SQLite's signed INTEGER.
pub const MAX_USD_MICROS: u64 = i64::MAX as u64;

/// Hard per-reservation arithmetic ceilings for the model-call ledger.
///
/// These values are **technical safety bounds, not productivity or spending
/// policy**. Every durable reservation column is a signed SQLite `INTEGER`, and
/// budget projections add several reservations together. A policy that used an
/// effectively unbounded sentinel (for example `i64::MAX / 4` for cost) could
/// overflow those sums after only a handful of calls, producing a database
/// error instead of a model call. Keeping each reservation at or below these
/// ceilings leaves enough headroom for millions of concurrent reservations
/// without lowering any real, lower policy budget: callers clamp only values
/// that exceed the ceiling and still enforce their own smaller budget.
///
/// `SAFE_MAX_MODEL_CALL_COST_MICROS` is $1,000,000, far above any per-call
/// invoice-bound quote in this product, so it never acts as a practical spend
/// cap. Token ceilings cover the largest provider context/output envelopes
/// currently permitted by the provider catalog.
pub const SAFE_MAX_MODEL_CALL_INPUT_TOKENS: u64 = 10_000_000;
pub const SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS: u64 = 1_000_000;
pub const SAFE_MAX_MODEL_CALL_TOTAL_TOKENS: u64 =
    SAFE_MAX_MODEL_CALL_INPUT_TOKENS + SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS;
pub const SAFE_MAX_MODEL_CALL_COST_MICROS: u64 = 1_000_000_000_000;

/// Bounded refusal for a reservation that exceeds the shared technical
/// ceilings above. The variant, not caller-supplied text, defines the error so
/// an oversized quote cannot produce unbounded error evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ModelCallCeilingError {
    #[error("model call input token reservation exceeds the technical ceiling")]
    InputTokens,
    #[error("model call output token reservation exceeds the technical ceiling")]
    OutputTokens,
    #[error("model call total token reservation exceeds the technical ceiling")]
    TotalTokens,
    #[error("model call cost reservation exceeds the technical ceiling")]
    CostMicros,
}

impl ModelCallCeilingError {
    pub const fn message(self) -> &'static str {
        match self {
            Self::InputTokens => "model call input exceeds the technical ceiling",
            Self::OutputTokens => "model call output exceeds the technical ceiling",
            Self::TotalTokens => "model call total exceeds the technical ceiling",
            Self::CostMicros => "model call cost exceeds the technical ceiling",
        }
    }
}

/// Check one reservation envelope against the shared arithmetic ceilings.
///
/// Returns the checked total token amount. This is a safety bound only: a
/// caller's lower policy remains authoritative, and no real budget is rounded.
/// Every durable model-call, provider-turn and inference-ledger reservation
/// must pass through this helper before it writes an amount.
pub fn check_model_call_technical_ceilings(
    input_tokens: u64,
    output_tokens: u64,
    cost_micros: u64,
) -> Result<u64, ModelCallCeilingError> {
    if input_tokens > SAFE_MAX_MODEL_CALL_INPUT_TOKENS {
        return Err(ModelCallCeilingError::InputTokens);
    }
    if output_tokens > SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS {
        return Err(ModelCallCeilingError::OutputTokens);
    }
    let total_tokens = input_tokens
        .checked_add(output_tokens)
        .ok_or(ModelCallCeilingError::TotalTokens)?;
    if total_tokens > SAFE_MAX_MODEL_CALL_TOTAL_TOKENS {
        return Err(ModelCallCeilingError::TotalTokens);
    }
    check_model_call_cost_ceiling(cost_micros)?;
    Ok(total_tokens)
}

/// Check only the monetary ceiling. The shared inference ledger stores a cost
/// bound without token columns, but that bound must obey the same arithmetic
/// safety limit as a model-call or provider-turn reservation.
pub fn check_model_call_cost_ceiling(cost_micros: u64) -> Result<(), ModelCallCeilingError> {
    if cost_micros > SAFE_MAX_MODEL_CALL_COST_MICROS {
        return Err(ModelCallCeilingError::CostMicros);
    }
    Ok(())
}

/// Fold non-negative accounting units in checked `u128` arithmetic. A total
/// above the durable `u64` range saturates at `u64::MAX`, which makes a budget
/// projection look exhausted rather than available and never grants authority.
pub fn total_model_call_units<I: IntoIterator<Item = u64>>(values: I) -> u64 {
    let total = values.into_iter().fold(0u128, |total, value| {
        total.saturating_add(u128::from(value))
    });
    u64::try_from(total).unwrap_or(u64::MAX)
}

/// Reserved deadline sentinel for a subscription call with no total deadline.
/// This is a timestamp, not a budget, and cannot overflow a cost/token sum.
pub const UNCAPPED_EXPIRES_AT_MS: i64 = i64::MAX - 1;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExecutionPolicyError {
    #[error("invalid execution policy value: {0}")]
    Invalid(String),
    #[error("monetary amount overflow")]
    Overflow,
}

/// Integer United States dollars, in millionths of a dollar.
///
/// The Factory never uses floating point for money. Construction is checked so
/// an amount always fits the durable `INTEGER` representation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub struct UsdMicros(u64);

/// Deserialization must not bypass the SQLite `INTEGER` range. A derived
/// implementation would accept any `u64`, including values that cannot be
/// stored durably.
impl<'de> Deserialize<'de> for UsdMicros {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = u64::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

impl UsdMicros {
    pub const ZERO: Self = Self(0);

    pub fn new(value: u64) -> Result<Self, ExecutionPolicyError> {
        if value > MAX_USD_MICROS {
            return Err(ExecutionPolicyError::Overflow);
        }
        Ok(Self(value))
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, other: Self) -> Result<Self, ExecutionPolicyError> {
        self.0
            .checked_add(other.0)
            .ok_or(ExecutionPolicyError::Overflow)
            .and_then(Self::new)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, ExecutionPolicyError> {
        self.0
            .checked_sub(other.0)
            .ok_or(ExecutionPolicyError::Overflow)
            .and_then(Self::new)
    }
}

/// The policy version frozen into one authorization.
///
/// A legacy grant keeps its original evidence identity and is never decoded
/// using V2 defaults. New grants carry an explicit V2 policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LegacyExecutionPolicy {
    pub evidence_id: String,
    pub content_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "version")]
pub enum FrozenExecutionPolicy {
    #[serde(rename = "V1")]
    LegacyV1(LegacyExecutionPolicy),
    #[serde(rename = "V2")]
    V2(ExecutionPolicyV2),
    /// Subscription-funded execution has no monetary envelope. This is a new
    /// frozen contract; V1/V2 rows retain their original decoding semantics.
    #[serde(rename = "V3")]
    V3(Box<ExecutionPolicyV3>),
}

impl FrozenExecutionPolicy {
    pub fn is_legacy(&self) -> bool {
        matches!(self, Self::LegacyV1(_))
    }

    pub fn v2(&self) -> Option<&ExecutionPolicyV2> {
        match self {
            Self::V2(policy) => Some(policy),
            Self::LegacyV1(_) | Self::V3(_) => None,
        }
    }

    pub fn v3(&self) -> Option<&ExecutionPolicyV3> {
        match self {
            Self::V3(policy) => Some(policy.as_ref()),
            Self::LegacyV1(_) | Self::V2(_) => None,
        }
    }
}

/// Funding classification frozen into an authorization. Subscription
/// admission is based on verified entitlement and no-charge route evidence,
/// never on a synthetic USD envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum FundingPolicy {
    Subscription {
        grant_id: String,
        binding_sha256: String,
        binding: Box<SubscriptionBinding>,
    },
    Billable {
        monetary_envelope_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum ProviderEntitlement {
    Verified {
        plan_id: String,
        provider_account_id: String,
    },
    Unknown {
        reason: String,
    },
    Revoked {
        observed_at_ms: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum FundingRecoveryState {
    Disabled {
        recorded_at_ms: i64,
    },
    /// An explicit, bounded Owner-confirmed subscription admission. This is
    /// the only state that authorizes provider dispatch; `admission_id` is the
    /// receipt identity and is never provider-issued evidence.
    Enabled {
        admitted_at_ms: i64,
        admission_id: String,
    },
    PausedQuota {
        observed_at_ms: i64,
        resets_at_ms: Option<i64>,
        reason: String,
    },
    Recoverable {
        observed_at_ms: i64,
        reason: String,
    },
}

/// Provider connection identity bound into a subscription policy. The value
/// is configuration data (a connection id), never a closed provider enum.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SubscriptionRoute(String);

impl SubscriptionRoute {
    pub fn new(provider_id: impl Into<String>) -> Self {
        Self(provider_id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_valid(&self) -> bool {
        !self.0.is_empty()
            && self.0.len() <= 128
            && self.0.trim() == self.0
            && !self.0.chars().any(char::is_whitespace)
            && !self.0.chars().any(char::is_control)
    }
}

/// Provider-reported quota is an observation; unknown is not unlimited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum QuotaObservation {
    Available {
        observed_at_ms: i64,
        valid_until_ms: i64,
        remaining: Option<u64>,
    },
    Exhausted {
        observed_at_ms: i64,
        resets_at_ms: Option<i64>,
    },
    Unknown {
        observed_at_ms: i64,
        reason: String,
    },
}

/// Evidence that subscription routing cannot fall through to a paid balance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SubscriptionBinding {
    pub route: SubscriptionRoute,
    pub entitlement: ProviderEntitlement,
    pub provider_account_id: String,
    pub plan_id: String,
    pub model_id: String,
    pub settings_revision: String,
    pub entitlement_verified: bool,
    pub no_charge_route_verified: bool,
    pub extra_usage_disabled: bool,
    pub api_key_route_disabled: bool,
    pub quota: QuotaObservation,
    #[serde(default)]
    pub admission_basis: SubscriptionAdmissionBasis,
}

impl SubscriptionBinding {
    pub fn is_verified_no_charge_route(&self) -> bool {
        let entitlement_matches = matches!(
            &self.entitlement,
            ProviderEntitlement::Verified { plan_id, provider_account_id }
                if plan_id == &self.plan_id && provider_account_id == &self.provider_account_id
        );
        let quota_available = matches!(
            self.quota,
            QuotaObservation::Available { observed_at_ms, valid_until_ms, .. }
                if observed_at_ms > 0 && valid_until_ms > observed_at_ms
        );
        entitlement_matches
            && self.entitlement_verified
            && self.no_charge_route_verified
            && self.extra_usage_disabled
            && self.api_key_route_disabled
            && quota_available
    }

    pub fn is_verified_no_charge_route_at(&self, now_ms: i64) -> bool {
        let fresh_quota = matches!(
            self.quota,
            QuotaObservation::Available { observed_at_ms, valid_until_ms, .. }
                if observed_at_ms > 0 && observed_at_ms <= now_ms && valid_until_ms > now_ms
        );
        now_ms > 0 && self.is_verified_no_charge_route() && fresh_quota
    }

    /// Owner-confirmed admission. It does not require provider-issued
    /// entitlement or no-overage evidence, but it still refuses an exhausted
    /// quota, a missing/expired Owner assumption, or a paid fallback route.
    pub fn is_owner_confirmed_admissible_at(&self, now_ms: i64) -> bool {
        let SubscriptionAdmissionBasis::OwnerConfirmedConfiguration { assumption } =
            &self.admission_basis
        else {
            return false;
        };
        self.route.is_valid()
            && assumption.validate_at(now_ms).is_ok()
            && self.extra_usage_disabled
            && self.api_key_route_disabled
            && !matches!(
                self.quota,
                QuotaObservation::Exhausted { .. }
                    | QuotaObservation::Available {
                        remaining: Some(0),
                        ..
                    }
            )
    }
}

/// V3 replaces V2's mandatory envelope with an explicit funding policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecutionPolicyV3 {
    pub policy_id: String,
    pub authorization_id: String,
    pub authorization_revision: i64,
    pub funding: FundingPolicy,
    pub scope_sha256: String,
    pub progress: ProgressPolicy,
    pub operations: OperationLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FundingAdmissionDecision {
    Allowed,
    Disabled,
    UnverifiedEntitlement,
    UnknownQuota,
    BillableRouteForbidden,
    ExtraUsageUnverified,
    QuotaExhausted,
    ProviderUnavailable,
    AuthorizationInvalid,
}

/// Fail-closed runtime refusal while trusted subscription admission is absent.
/// This type has no successful variant and cannot confer dispatch authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SubscriptionFundingRefusal {
    #[error(
        "request or Campaign has no verified subscription funding binding; dispatch is NOT_VERIFIED"
    )]
    BindingRequired,
    #[error(
        "subscription funding execution remains disabled pending trusted provider verification"
    )]
    VerificationRequired,
    #[error("subscription funding is durably paused after a provider quota exhaustion observation")]
    QuotaPaused {
        observed_at_ms: i64,
        resets_at_ms: Option<i64>,
    },
    #[error("subscription funding evidence is invalid; provider dispatch is disabled")]
    InvalidEvidence,
}

impl SubscriptionFundingRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::BindingRequired => "SUBSCRIPTION_FUNDING_BINDING_REQUIRED",
            Self::VerificationRequired => "SUBSCRIPTION_FUNDING_VERIFICATION_REQUIRED",
            Self::QuotaPaused { .. } => "SUBSCRIPTION_FUNDING_QUOTA_PAUSED",
            Self::InvalidEvidence => "SUBSCRIPTION_FUNDING_EVIDENCE_INVALID",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderAuthenticationClass {
    /// API-key credential on a connection whose funding metadata declares a
    /// subscription route. Authentication shape is not a billing classification.
    ApiKey,
    /// Provider-native plan/session authentication.
    SubscriptionPlan,
    Unknown,
}

/// The Owner-controlled upstream Extra Usage setting. This is an assumption
/// recorded by an authenticated operator, not provider-issued evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OwnerControlledExtraUsage {
    Disabled,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OwnerBillingAssumption {
    pub assumption_id: String,
    pub confirmed_by: String,
    pub confirmed_at_ms: i64,
    pub valid_until_ms: i64,
    pub extra_usage: OwnerControlledExtraUsage,
    pub statement: String,
}

impl OwnerBillingAssumption {
    pub fn validate_at(&self, now_ms: i64) -> Result<(), &'static str> {
        if self.assumption_id.trim().is_empty()
            || self.assumption_id.len() > 128
            || self.confirmed_by.trim().is_empty()
            || self.confirmed_by.len() > 128
            || self.confirmed_at_ms <= 0
            || self.confirmed_at_ms > now_ms
            || self.valid_until_ms <= now_ms
            || self.valid_until_ms <= self.confirmed_at_ms
        {
            return Err("Owner billing assumption is invalid or expired");
        }
        if self.extra_usage != OwnerControlledExtraUsage::Disabled {
            return Err("Owner must confirm Extra Usage is disabled");
        }
        if self.statement.trim().len() < 20 || self.statement.len() > 2_000 {
            return Err("Owner billing assumption statement is not bounded");
        }
        Ok(())
    }
}

/// How a subscription binding was admitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(
    tag = "basis",
    rename_all = "SCREAMING_SNAKE_CASE",
    deny_unknown_fields
)]
pub enum SubscriptionAdmissionBasis {
    /// Historical path: provider-issued entitlement and no-charge evidence.
    #[default]
    ProviderVerified,
    /// Owner confirms the upstream Extra Usage setting. Core records the
    /// assumption truthfully and does not claim provider verification.
    OwnerConfirmedConfiguration { assumption: OwnerBillingAssumption },
}

/// Trusted facts needed for one deterministic subscription admission check.
/// `funding_enabled` is read from authoritative campaign state; provider and
/// authentication values come from the provider adapter, never model output.
pub struct FundingAdmissionContext<'a> {
    pub policy: &'a ExecutionPolicyV3,
    pub authorization_id: &'a str,
    pub authorization_revision: i64,
    pub authorization_revoked: bool,
    pub funding_revoked: bool,
    pub grant_id: &'a str,
    /// Configured provider connection. Funding classification and route
    /// identity come from this metadata, never a provider-name match.
    pub connection: &'a ProviderConnection,
    pub model: &'a str,
    pub authentication: ProviderAuthenticationClass,
    pub scope_sha256: &'a str,
    pub settings_revision: &'a str,
    pub funding_enabled: bool,
    pub provider_available: bool,
    pub now_ms: i64,
}

/// Deterministic admission. This only evaluates evidence supplied by a
/// trusted provider adapter; user labels and model responses are not evidence.
pub fn evaluate_funding_admission(
    context: &FundingAdmissionContext<'_>,
) -> FundingAdmissionDecision {
    if !context.provider_available || !context.connection.enabled {
        return FundingAdmissionDecision::ProviderUnavailable;
    }
    if context.connection.adapter().is_err() {
        return FundingAdmissionDecision::ProviderUnavailable;
    }
    if !context.funding_enabled {
        return FundingAdmissionDecision::Disabled;
    }
    let policy = context.policy;
    let provider = context.connection.id.as_str();
    let (model, authentication, scope_sha256, now_ms) = (
        context.model,
        context.authentication,
        context.scope_sha256,
        context.now_ms,
    );
    if policy.policy_id.trim().is_empty()
        || policy.authorization_id.trim().is_empty()
        || policy.authorization_id != context.authorization_id
        || policy.authorization_revision <= 0
        || policy.authorization_revision != context.authorization_revision
        || context.authorization_revoked
        || context.funding_revoked
        || context.grant_id.trim().is_empty()
        || policy.scope_sha256 != scope_sha256
        || scope_sha256.len() != 64
        || !scope_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        || now_ms <= 0
    {
        return FundingAdmissionDecision::AuthorizationInvalid;
    }
    let FundingPolicy::Subscription {
        grant_id, binding, ..
    } = &policy.funding
    else {
        return FundingAdmissionDecision::BillableRouteForbidden;
    };
    if grant_id != context.grant_id {
        return FundingAdmissionDecision::AuthorizationInvalid;
    }
    if !context.connection.funding.subscription
        || !binding.route.is_valid()
        || binding.route.as_str() != provider
        || model != binding.model_id
        || context.settings_revision != binding.settings_revision
    {
        return FundingAdmissionDecision::BillableRouteForbidden;
    }
    if authentication == ProviderAuthenticationClass::Unknown {
        return FundingAdmissionDecision::BillableRouteForbidden;
    }
    match &binding.admission_basis {
        SubscriptionAdmissionBasis::ProviderVerified => {
            if !binding.extra_usage_disabled
                || !binding.api_key_route_disabled
                || !binding.no_charge_route_verified
            {
                return FundingAdmissionDecision::ExtraUsageUnverified;
            }
            if binding.provider_account_id.trim().is_empty()
                || binding.plan_id.trim().is_empty()
                || binding.model_id.trim().is_empty()
                || binding.settings_revision.trim().is_empty()
            {
                return FundingAdmissionDecision::AuthorizationInvalid;
            }
            match binding.quota {
                QuotaObservation::Exhausted { .. } => {
                    return FundingAdmissionDecision::QuotaExhausted;
                }
                QuotaObservation::Unknown { .. } => {
                    return FundingAdmissionDecision::UnknownQuota;
                }
                QuotaObservation::Available {
                    observed_at_ms,
                    valid_until_ms,
                    ..
                } if observed_at_ms <= 0 || observed_at_ms > now_ms || valid_until_ms <= now_ms => {
                    return FundingAdmissionDecision::UnknownQuota;
                }
                QuotaObservation::Available { .. } => {}
            }
            if !binding.is_verified_no_charge_route_at(now_ms) {
                return FundingAdmissionDecision::UnverifiedEntitlement;
            }
        }
        SubscriptionAdmissionBasis::OwnerConfirmedConfiguration { assumption } => {
            if assumption.validate_at(now_ms).is_err() {
                return FundingAdmissionDecision::UnverifiedEntitlement;
            }
            if !binding.extra_usage_disabled || !binding.api_key_route_disabled {
                return FundingAdmissionDecision::ExtraUsageUnverified;
            }
            match binding.quota {
                QuotaObservation::Exhausted { .. } => {
                    return FundingAdmissionDecision::QuotaExhausted;
                }
                QuotaObservation::Available {
                    remaining: Some(0), ..
                } => return FundingAdmissionDecision::QuotaExhausted,
                _ => {}
            }
        }
    }
    FundingAdmissionDecision::Allowed
}

/// Technical operation bounds. These are per-operation and capacity limits,
/// never cumulative productivity budgets for a Campaign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OperationLimits {
    pub model_request_timeout_secs: std::num::NonZeroU32,
    pub tool_call_timeout_secs: std::num::NonZeroU32,
    pub max_request_bytes: std::num::NonZeroU32,
    pub max_response_bytes: std::num::NonZeroU32,
    pub max_generation_tokens: std::num::NonZeroU32,
    pub max_in_flight_operations: std::num::NonZeroU32,
}

/// Action Core takes when the evidence-delta no-progress breaker triggers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProgressAction {
    #[default]
    Diagnose,
    Escalate,
    Pause,
}

impl ProgressAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Diagnose => "DIAGNOSE",
            Self::Escalate => "ESCALATE",
            Self::Pause => "PAUSE",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "DIAGNOSE" => Some(Self::Diagnose),
            "ESCALATE" => Some(Self::Escalate),
            "PAUSE" => Some(Self::Pause),
            _ => None,
        }
    }
}

/// Deterministic evidence-delta progress supervision.
///
/// No wall clock or heartbeat participates in stagnation: only verified
/// evidence deltas reset the counters. `enabled = false` disables the breaker
/// entirely. `identical_failure_threshold` counts consecutive checkpoints with
/// the same failed/blocker fingerprint; `no_delta_threshold` counts consecutive
/// checkpoints without verified evidence delta. `action` decides what Core
/// does when either threshold is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProgressPolicy {
    #[serde(default = "default_progress_enabled")]
    pub enabled: bool,
    #[serde(default = "default_identical_failure_threshold")]
    pub identical_failure_threshold: std::num::NonZeroU32,
    #[serde(default = "default_no_delta_threshold")]
    pub no_delta_threshold: std::num::NonZeroU32,
    #[serde(default)]
    pub action: ProgressAction,
    /// Optional bounded autonomous repair policy. R2/R3 are never eligible for
    /// autonomous repair.
    #[serde(default, skip_serializing_if = "AutonomyPolicy::is_disabled")]
    pub autonomy: AutonomyPolicy,
}

const fn default_progress_enabled() -> bool {
    true
}

fn default_identical_failure_threshold() -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(3).expect("non-zero")
}

fn default_no_delta_threshold() -> std::num::NonZeroU32 {
    std::num::NonZeroU32::new(4).expect("non-zero")
}

impl Default for ProgressPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            identical_failure_threshold: default_identical_failure_threshold(),
            no_delta_threshold: default_no_delta_threshold(),
            action: ProgressAction::Diagnose,
            autonomy: AutonomyPolicy::default(),
        }
    }
}

/// Operator-defined outer boundary for autonomous repair. Point and cycle
/// budgets are indexed by risk class R0..R3; R2/R3 must remain zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AutonomyPolicy {
    pub enabled: bool,
    pub repair_point_budgets: [u16; 4],
    pub repair_cycle_budgets: [u32; 4],
}

impl AutonomyPolicy {
    /// The field is omitted when this is true, preserving historical hashes.
    pub fn is_disabled(&self) -> bool {
        !self.enabled && self.repair_point_budgets == [0; 4] && self.repair_cycle_budgets == [0; 4]
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enabled {
            if self.repair_point_budgets != [0; 4] || self.repair_cycle_budgets != [0; 4] {
                return Err("disabled autonomy must have zero repair budgets".into());
            }
            return Ok(());
        }
        if self.repair_point_budgets[0] == 0
            || self.repair_cycle_budgets[0] == 0
            || self.repair_point_budgets[2] != 0
            || self.repair_cycle_budgets[2] != 0
            || self.repair_point_budgets[3] != 0
            || self.repair_cycle_budgets[3] != 0
        {
            return Err("enabled autonomy requires R0 budgets and zero R2/R3 budgets".into());
        }
        Ok(())
    }
}

/// A typed, versioned execution policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExecutionPolicyV2 {
    pub policy_id: String,
    pub authorization_id: String,
    pub monetary_envelope_id: String,
    pub scope_sha256: String,
    pub progress: ProgressPolicy,
    pub operations: OperationLimits,
}

/// Observable engineering progress. Every variant must be backed by a durable
/// artifact reference; prose, heartbeat, elapsed time and token spend do not
/// count as progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProgressKind {
    CandidateChanged,
    TestsImproved,
    FindingsResolved,
    WorkGraphAdvanced,
    UnitAccepted,
    RepairValidated,
    BlockerIdentified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProgressEvidence {
    pub evidence_id: String,
    pub campaign_id: String,
    pub work_item_id: String,
    /// Attempt that produced this observation. Required for V2 progress.
    #[serde(default)]
    pub attempt_id: String,
    pub kind: ProgressKind,
    pub artifact_ref: String,
    pub artifact_sha256: String,
    pub baseline_ref: String,
    pub observed_sequence: u64,
    /// The immutable Core execution receipt for `TestsImproved`.
    #[serde(default)]
    pub execution_receipt_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProgressCheckpoint {
    pub checkpoint_id: String,
    pub work_item_id: String,
    pub operation_id: String,
    pub evidence_ids: Vec<String>,
    pub outcome_sha256: String,
}

/// What Core may do after a terminal operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContinuationDecision {
    Continue,
    Diagnose,
    Replan,
    Escalate,
    Pause,
    AwaitAuthorization,
    AwaitReconciliation,
    Cancel,
    Complete,
}

/// Every billable inference role is attributed to the same Campaign envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum InferenceRole {
    Lead,
    Implementer,
    Evaluation,
    /// Auxiliary model work. Per-role agent calls use this stable ledger role;
    /// the exact role is retained in the call purpose and `role_usage`.
    Auxiliary,
}

impl InferenceRole {
    pub const ALL: [Self; 4] = [
        Self::Lead,
        Self::Implementer,
        Self::Evaluation,
        Self::Auxiliary,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lead => "LEAD",
            Self::Implementer => "IMPLEMENTER",
            Self::Evaluation => "EVALUATION",
            Self::Auxiliary => "AUXILIARY",
        }
    }
}

/// Exact execution metadata recorded with each inference reservation and
/// ledger event: role-definition/route revisions, frozen prompt bundle
/// revision/hash, skill revision/hash lists, output schema id/hash and
/// reviewer mode/specialization. Defaults are safe for non-role evaluation
/// calls; role sessions populate every field from the frozen bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct ModelCallExecutionMetadata {
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions_json: String,
    pub skill_hashes_json: String,
    pub schema_id: String,
    pub schema_sha256: String,
    pub reviewer_mode: String,
    pub reviewer_specialization: String,
}

impl Default for ModelCallExecutionMetadata {
    fn default() -> Self {
        Self {
            role_definition_revision: 1,
            route_revision: 1,
            prompt_bundle_revision: String::new(),
            prompt_bundle_sha256: String::new(),
            skill_revisions_json: "[]".into(),
            skill_hashes_json: "[]".into(),
            schema_id: String::new(),
            schema_sha256: String::new(),
            reviewer_mode: String::new(),
            reviewer_specialization: String::new(),
        }
    }
}

impl ModelCallExecutionMetadata {
    pub fn validate(&self) -> Result<(), ExecutionPolicyError> {
        if self.role_definition_revision == 0 || self.route_revision == 0 {
            return Err(ExecutionPolicyError::Invalid(
                "execution metadata revisions must be positive".into(),
            ));
        }
        for (name, value, max) in [
            (
                "prompt_bundle_revision",
                self.prompt_bundle_revision.as_str(),
                256,
            ),
            ("schema_id", self.schema_id.as_str(), 128),
        ] {
            if value.chars().count() > max || value.chars().any(char::is_control) {
                return Err(ExecutionPolicyError::Invalid(format!(
                    "execution metadata {name} is invalid"
                )));
            }
        }
        for (name, value) in [
            ("prompt_bundle_sha256", self.prompt_bundle_sha256.as_str()),
            ("schema_sha256", self.schema_sha256.as_str()),
        ] {
            if !value.is_empty() && !is_sha256(value) {
                return Err(ExecutionPolicyError::Invalid(format!(
                    "execution metadata {name} is not a lowercase SHA-256"
                )));
            }
        }
        for (name, raw) in [
            ("skill_revisions_json", self.skill_revisions_json.as_str()),
            ("skill_hashes_json", self.skill_hashes_json.as_str()),
        ] {
            let values: Vec<String> = serde_json::from_str(raw).map_err(|_| {
                ExecutionPolicyError::Invalid(format!(
                    "execution metadata {name} is not a JSON string array"
                ))
            })?;
            if values.len() > 64
                || values.iter().any(|value| {
                    value.is_empty() || value.len() > 256 || value.chars().any(char::is_control)
                })
            {
                return Err(ExecutionPolicyError::Invalid(format!(
                    "execution metadata {name} entries are invalid"
                )));
            }
        }
        if !matches!(self.reviewer_mode.as_str(), "" | "COMBINED" | "INDEPENDENT") {
            return Err(ExecutionPolicyError::Invalid(
                "execution metadata reviewer_mode is invalid".into(),
            ));
        }
        if !matches!(
            self.reviewer_specialization.as_str(),
            "" | "functional"
                | "architecture"
                | "code_quality"
                | "security"
                | "testing"
                | "operability"
        ) {
            return Err(ExecutionPolicyError::Invalid(
                "execution metadata reviewer_specialization is invalid".into(),
            ));
        }
        Ok(())
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EnvelopeState {
    Active,
    Revoked,
    Closed,
    Overdrawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReservationState {
    Reserved,
    Settled,
    Released,
    Ambiguous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ReserveInferenceInput {
    pub envelope_id: String,
    pub operation_id: String,
    pub idempotency_key: String,
    pub request_sha256: String,
    pub role: InferenceRole,
    pub principal_id: String,
    pub parent_operation_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub pricing_revision: String,
    pub pricing_snapshot_json: String,
    pub upper_bound_micros: UsdMicros,
    pub expires_at_ms: i64,
    /// Authorization revision the caller believes is current. Core re-reads
    /// the durable revision inside the ledger transaction and rejects a stale
    /// expectation; this field is never trusted on its own.
    pub authorization_revision: i64,
    /// The exact scope digest bound to the frozen policy.
    pub scope_sha256: String,
    /// Fencing identity for Worker-dispatched calls. Assessment and review
    /// calls legitimately have no Worker lease.
    pub worker_id: Option<String>,
    pub generation: Option<i64>,
    #[serde(default)]
    pub execution_metadata: ModelCallExecutionMetadata,
}

impl ReserveInferenceInput {
    /// Mechanical validation only. Authorization, fencing and balance checks
    /// belong to the Core ledger transaction.
    pub fn validate(&self) -> Result<(), ExecutionPolicyError> {
        for (name, value) in [
            ("envelope_id", &self.envelope_id),
            ("operation_id", &self.operation_id),
            ("idempotency_key", &self.idempotency_key),
            ("principal_id", &self.principal_id),
            ("provider", &self.provider),
            ("model", &self.model),
            ("pricing_revision", &self.pricing_revision),
        ] {
            if value.trim().is_empty() {
                return Err(ExecutionPolicyError::Invalid(format!("{name} is empty")));
            }
        }
        if !is_sha256(&self.request_sha256) {
            return Err(ExecutionPolicyError::Invalid(
                "request_sha256 is not a lowercase SHA-256".into(),
            ));
        }
        if self.pricing_snapshot_json.trim().is_empty() {
            return Err(ExecutionPolicyError::Invalid(
                "pricing_snapshot_json is empty".into(),
            ));
        }
        if self.expires_at_ms <= 0 {
            return Err(ExecutionPolicyError::Invalid(
                "expires_at_ms must be positive".into(),
            ));
        }
        if self.authorization_revision <= 0 {
            return Err(ExecutionPolicyError::Invalid(
                "authorization_revision must be positive".into(),
            ));
        }
        if !is_sha256(&self.scope_sha256) {
            return Err(ExecutionPolicyError::Invalid(
                "scope_sha256 is not a lowercase SHA-256".into(),
            ));
        }
        match (&self.worker_id, self.generation) {
            (None, None) => {}
            (Some(worker), Some(generation)) if !worker.trim().is_empty() && generation > 0 => {}
            _ => {
                return Err(ExecutionPolicyError::Invalid(
                    "worker_id and generation must be both absent or both valid".into(),
                ));
            }
        }
        self.execution_metadata.validate()?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InferenceReservation {
    pub reservation_id: String,
    pub envelope_id: String,
    pub operation_id: String,
    pub idempotency_key: String,
    pub request_sha256: String,
    pub role: InferenceRole,
    pub principal_id: String,
    pub parent_operation_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub pricing_revision: String,
    pub pricing_snapshot_json: String,
    pub authorization_revision: i64,
    pub worker_id: Option<String>,
    pub generation: Option<i64>,
    pub state: ReservationState,
    pub upper_bound_micros: UsdMicros,
    pub settled_micros: Option<UsdMicros>,
    pub expires_at_ms: i64,
    pub execution_metadata: ModelCallExecutionMetadata,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InferenceSettlement {
    pub reservation_id: String,
    pub settled_micros: UsdMicros,
    /// Settlement identity is `(reservation_id, settled_micros,
    /// usage_evidence_sha256)`: an identical duplicate replays its receipt, a
    /// different amount or evidence for the same reservation conflicts.
    pub usage_evidence_sha256: String,
}

impl InferenceSettlement {
    pub fn validate(&self) -> Result<(), ExecutionPolicyError> {
        if self.reservation_id.trim().is_empty() {
            return Err(ExecutionPolicyError::Invalid(
                "reservation_id is empty".into(),
            ));
        }
        if !is_sha256(&self.usage_evidence_sha256) {
            return Err(ExecutionPolicyError::Invalid(
                "usage_evidence_sha256 is not a lowercase SHA-256".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SpendingStatus {
    pub envelope_id: String,
    pub currency: String,
    pub state: EnvelopeState,
    pub authorized_micros: UsdMicros,
    pub settled_micros: UsdMicros,
    pub reserved_micros: UsdMicros,
    pub ambiguous_micros: UsdMicros,
    /// Floors at zero; an overrun is reported in `overrun_micros` instead of
    /// producing a negative available balance.
    pub available_micros: UsdMicros,
    pub overrun_micros: UsdMicros,
    pub authorization_revision: i64,
    pub billing_basis: String,
    pub pricing_provenance: String,
    pub unresolved_count: u64,
    pub by_role: Vec<SpendingBreakdown>,
    pub by_provider: Vec<SpendingBreakdown>,
    pub as_of: String,
}

/// Attributed spending for one role or provider. Breakdowns are telemetry and
/// never create per-role authorization ceilings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SpendingBreakdown {
    pub key: String,
    pub settled_micros: UsdMicros,
    pub reserved_micros: UsdMicros,
    pub ambiguous_micros: UsdMicros,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InferenceLedgerError {
    #[error("inference envelope not found")]
    NotFound,
    #[error("inference envelope is not active")]
    NotActive,
    #[error("authorized spending is exhausted")]
    Exhausted,
    #[error("inference operation conflicts with its recorded identity")]
    Conflict,
    #[error("inference outcome is ambiguous; reconciliation is required")]
    Ambiguous,
    #[error("invalid inference ledger request: {0}")]
    Invalid(String),
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    fn policy() -> ExecutionPolicyV2 {
        ExecutionPolicyV2 {
            policy_id: "policy".into(),
            authorization_id: "authorization".into(),
            monetary_envelope_id: "envelope".into(),
            scope_sha256: "a".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: NonZeroU32::new(3).unwrap(),
                no_delta_threshold: NonZeroU32::new(2).unwrap(),
                action: ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: NonZeroU32::new(300).unwrap(),
                tool_call_timeout_secs: NonZeroU32::new(600).unwrap(),
                max_request_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_response_bytes: NonZeroU32::new(2 * 1024 * 1024).unwrap(),
                max_generation_tokens: NonZeroU32::new(8_192).unwrap(),
                max_in_flight_operations: NonZeroU32::new(4).unwrap(),
            },
        }
    }

    #[test]
    fn money_arithmetic_is_checked() {
        let one = UsdMicros::new(1).unwrap();
        assert_eq!(one.checked_add(one).unwrap(), UsdMicros::new(2).unwrap());
        assert_eq!(
            UsdMicros::new(MAX_USD_MICROS)
                .unwrap()
                .checked_add(one)
                .unwrap_err(),
            ExecutionPolicyError::Overflow
        );
        assert_eq!(
            UsdMicros::new(MAX_USD_MICROS + 1).unwrap_err(),
            ExecutionPolicyError::Overflow
        );
        assert_eq!(
            one.checked_sub(UsdMicros::new(2).unwrap()).unwrap_err(),
            ExecutionPolicyError::Overflow
        );
    }

    #[test]
    fn technical_ceilings_and_unit_folds_fail_closed() {
        assert_eq!(
            check_model_call_technical_ceilings(
                SAFE_MAX_MODEL_CALL_INPUT_TOKENS,
                SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS,
                SAFE_MAX_MODEL_CALL_COST_MICROS,
            )
            .unwrap(),
            SAFE_MAX_MODEL_CALL_TOTAL_TOKENS
        );
        assert_eq!(
            check_model_call_technical_ceilings(SAFE_MAX_MODEL_CALL_INPUT_TOKENS + 1, 1, 1,)
                .unwrap_err(),
            ModelCallCeilingError::InputTokens
        );
        assert_eq!(
            check_model_call_cost_ceiling(SAFE_MAX_MODEL_CALL_COST_MICROS + 1).unwrap_err(),
            ModelCallCeilingError::CostMicros
        );
        assert_eq!(total_model_call_units([1, 2, 3]), 6);
        assert_eq!(
            total_model_call_units([u64::MAX, 1]),
            u64::MAX,
            "a total beyond the durable u64 range must look exhausted, not wrap"
        );
    }

    #[test]
    fn v2_policy_has_no_productivity_counters() {
        let value = serde_json::to_value(FrozenExecutionPolicy::V2(policy())).unwrap();
        for forbidden in [
            "maxTurns",
            "maxAttempts",
            "maxSessions",
            "maxRepairCycles",
            "maxWallClockSecs",
            "maxInputTokens",
            "maxOutputTokens",
            "maxCostMicros",
        ] {
            assert!(value.get(forbidden).is_none(), "{forbidden} must be absent");
        }
        assert!(value["version"] == "V2");
        let decoded: FrozenExecutionPolicy = serde_json::from_value(value).unwrap();
        assert!(!decoded.is_legacy());
    }

    #[test]
    fn legacy_policy_keeps_its_evidence_identity() {
        let legacy = FrozenExecutionPolicy::LegacyV1(LegacyExecutionPolicy {
            evidence_id: "evidence".into(),
            content_sha256: "b".repeat(64),
        });
        let value = serde_json::to_value(&legacy).unwrap();
        assert_eq!(value["version"], "V1");
        assert_eq!(value["evidenceId"], "evidence");
        assert_eq!(
            serde_json::from_value::<FrozenExecutionPolicy>(value).unwrap(),
            legacy
        );
    }

    #[test]
    fn reserve_input_validation_rejects_bad_digest_and_empty_identity() {
        let input = ReserveInferenceInput {
            envelope_id: "envelope".into(),
            operation_id: "operation".into(),
            idempotency_key: "idempotency".into(),
            request_sha256: "c".repeat(64),
            role: InferenceRole::Lead,
            principal_id: "owner".into(),
            parent_operation_id: None,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            pricing_revision: "models.dev@1".into(),
            pricing_snapshot_json: "{}".into(),
            upper_bound_micros: UsdMicros::new(1_000).unwrap(),
            expires_at_ms: 1_800_000_000_000,
            authorization_revision: 1,
            scope_sha256: "d".repeat(64),
            worker_id: Some("worker-1".into()),
            generation: Some(3),
            execution_metadata: ModelCallExecutionMetadata::default(),
        };
        assert!(input.validate().is_ok());
        let mut bad = input.clone();
        bad.request_sha256 = "nope".into();
        assert!(bad.validate().is_err());
        let mut empty = input;
        empty.envelope_id = " ".into();
        assert!(empty.validate().is_err());
    }

    #[test]
    fn execution_metadata_defaults_are_safe_and_malformed_values_fail_closed() {
        let metadata = ModelCallExecutionMetadata::default();
        metadata.validate().unwrap();
        assert!(metadata.is_default());

        let mut bad_digest = metadata.clone();
        bad_digest.prompt_bundle_sha256 = "not-a-digest".into();
        assert!(bad_digest.validate().is_err());

        let mut bad_mode = metadata.clone();
        bad_mode.reviewer_mode = "AUTO".into();
        assert!(bad_mode.validate().is_err());

        let mut bad_skills = metadata.clone();
        bad_skills.skill_revisions_json = "not-json".into();
        assert!(bad_skills.validate().is_err());

        let mut bad_revision = metadata.clone();
        bad_revision.route_revision = 0;
        assert!(bad_revision.validate().is_err());

        let mut input = ReserveInferenceInput {
            envelope_id: "envelope".into(),
            operation_id: "operation".into(),
            idempotency_key: "idempotency".into(),
            request_sha256: "a".repeat(64),
            role: InferenceRole::Auxiliary,
            principal_id: "principal".into(),
            parent_operation_id: None,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            pricing_revision: "models.dev@1".into(),
            pricing_snapshot_json: "{}".into(),
            upper_bound_micros: UsdMicros::new(1_000).unwrap(),
            expires_at_ms: 2_000,
            authorization_revision: 1,
            scope_sha256: "b".repeat(64),
            worker_id: None,
            generation: None,
            execution_metadata: metadata,
        };
        input.validate().unwrap();
        input.execution_metadata.reviewer_specialization = "unknown".into();
        assert!(input.validate().is_err());
    }

    #[test]
    fn money_deserialization_cannot_bypass_the_sqlite_range() {
        let max: UsdMicros = serde_json::from_str(&MAX_USD_MICROS.to_string()).unwrap();
        assert_eq!(max.get(), MAX_USD_MICROS);
        for invalid in [
            "9223372036854775808",
            "18446744073709551615",
            "-1",
            "1.5",
            "\"1\"",
        ] {
            assert!(
                serde_json::from_str::<UsdMicros>(invalid).is_err(),
                "{invalid} must be rejected"
            );
        }
    }

    #[test]
    fn reserve_context_requires_stale_revision_and_fencing_pairing() {
        let mut input = ReserveInferenceInput {
            envelope_id: "envelope".into(),
            operation_id: "operation".into(),
            idempotency_key: "idempotency".into(),
            request_sha256: "c".repeat(64),
            role: InferenceRole::Implementer,
            principal_id: "owner".into(),
            parent_operation_id: None,
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            pricing_revision: "models.dev@1".into(),
            pricing_snapshot_json: "{}".into(),
            upper_bound_micros: UsdMicros::new(1_000).unwrap(),
            expires_at_ms: 1_800_000_000_000,
            authorization_revision: 2,
            scope_sha256: "d".repeat(64),
            worker_id: Some("worker-1".into()),
            generation: Some(3),
            execution_metadata: ModelCallExecutionMetadata::default(),
        };
        assert!(input.validate().is_ok());
        input.authorization_revision = 0;
        assert!(input.validate().is_err());
        let mut unfenced = input.clone();
        unfenced.authorization_revision = 2;
        unfenced.worker_id = Some("worker-1".into());
        unfenced.generation = None;
        assert!(unfenced.validate().is_err());
        let mut bad_scope = input;
        bad_scope.worker_id = None;
        bad_scope.generation = None;
        bad_scope.scope_sha256 = "not-a-digest".into();
        assert!(bad_scope.validate().is_err());
    }

    #[test]
    fn all_inference_roles_are_attributed() {
        assert_eq!(InferenceRole::ALL.len(), 4);
        assert_eq!(InferenceRole::Auxiliary.as_str(), "AUXILIARY");
    }

    #[test]
    fn historical_progress_policy_json_is_byte_stable() {
        let raw = r#"{"enabled":true,"identicalFailureThreshold":3,"noDeltaThreshold":2,"action":"DIAGNOSE"}"#;
        let policy: ProgressPolicy = serde_json::from_str(raw).unwrap();
        assert!(policy.autonomy.is_disabled());
        assert_eq!(serde_json::to_string(&policy).unwrap(), raw);
    }

    #[test]
    fn enabled_autonomy_round_trips_and_rejects_human_risk_budgets() {
        let policy = AutonomyPolicy {
            enabled: true,
            repair_point_budgets: [8, 5, 0, 0],
            repair_cycle_budgets: [2, 1, 0, 0],
        };
        assert!(policy.validate().is_ok());
        let encoded = serde_json::to_string(&policy).unwrap();
        assert_eq!(
            serde_json::from_str::<AutonomyPolicy>(&encoded).unwrap(),
            policy
        );

        let invalid = AutonomyPolicy {
            enabled: true,
            repair_point_budgets: [8, 5, 1, 0],
            repair_cycle_budgets: [2, 1, 1, 0],
        };
        assert!(invalid.validate().is_err());
    }
}

#[cfg(test)]
mod subscription_funding_tests {
    use super::*;
    use crate::provider_catalog::{
        ModelCatalogStrategy, ProviderExtraUsage, ProviderFundingMetadata, ProviderPricing,
    };

    fn subscription_connection(provider: &str) -> ProviderConnection {
        ProviderConnection {
            id: provider.into(),
            adapter: "openai-chat-completions".into(),
            display_name: "Subscription fixture".into(),
            base_url: "https://provider.example/v1".into(),
            default_model: "model".into(),
            models: vec!["model".into(), "other-model".into()],
            enabled: true,
            is_default: true,
            auth_mode: "api_key".into(),
            pricing: ProviderPricing::default(),
            funding: ProviderFundingMetadata {
                billable: false,
                subscription: true,
                extra_usage: ProviderExtraUsage::OwnerControlled,
                subscription_route: Some("SUBSCRIPTION_INCLUDED".into()),
                canonical_base_url: Some("https://provider.example/v1".into()),
            },
            catalog: ModelCatalogStrategy::ProviderBaseUrl,
        }
    }

    fn admission_policy() -> ExecutionPolicyV3 {
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("acme-local"),
            entitlement: ProviderEntitlement::Verified {
                plan_id: "go".into(),
                provider_account_id: "account".into(),
            },
            provider_account_id: "account".into(),
            plan_id: "go".into(),
            model_id: "model".into(),
            settings_revision: "revision-1".into(),
            admission_basis: SubscriptionAdmissionBasis::ProviderVerified,
            entitlement_verified: true,
            no_charge_route_verified: true,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota: QuotaObservation::Available {
                observed_at_ms: 10,
                valid_until_ms: 20,
                remaining: Some(100),
            },
        };
        ExecutionPolicyV3 {
            policy_id: "policy-1".into(),
            authorization_id: "auth-1".into(),
            authorization_revision: 1,
            funding: FundingPolicy::Subscription {
                grant_id: "grant-1".into(),
                binding_sha256: "a".repeat(64),
                binding: Box::new(binding),
            },
            scope_sha256: "b".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(60).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(60).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(1024).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        }
    }

    fn admission(policy: &ExecutionPolicyV3) -> FundingAdmissionDecision {
        admission_for(
            policy,
            &subscription_connection("acme-local"),
            "model",
            ProviderAuthenticationClass::SubscriptionPlan,
            &"b".repeat(64),
            true,
        )
    }

    fn admission_for(
        policy: &ExecutionPolicyV3,
        connection: &ProviderConnection,
        model: &str,
        authentication: ProviderAuthenticationClass,
        scope_sha256: &str,
        funding_enabled: bool,
    ) -> FundingAdmissionDecision {
        evaluate_funding_admission(&FundingAdmissionContext {
            policy,
            authorization_id: "auth-1",
            authorization_revision: 1,
            authorization_revoked: false,
            funding_revoked: false,
            grant_id: "grant-1",
            connection,
            model,
            authentication,
            scope_sha256,
            settings_revision: "revision-1",
            funding_enabled,
            provider_available: true,
            now_ms: 15,
        })
    }

    #[test]
    fn subscription_funding_policy_round_trips_without_usd_envelope() {
        let policy = FundingPolicy::Subscription {
            grant_id: "grant-1".into(),
            binding_sha256: "a".repeat(64),
            binding: Box::new(SubscriptionBinding {
                route: SubscriptionRoute::new("acme-local"),
                entitlement: ProviderEntitlement::Verified {
                    plan_id: "go".into(),
                    provider_account_id: "account".into(),
                },
                provider_account_id: "account".into(),
                plan_id: "go".into(),
                model_id: "model".into(),
                settings_revision: "r1".into(),
                admission_basis: SubscriptionAdmissionBasis::ProviderVerified,
                entitlement_verified: true,
                no_charge_route_verified: true,
                extra_usage_disabled: true,
                api_key_route_disabled: true,
                quota: QuotaObservation::Available {
                    observed_at_ms: 1,
                    valid_until_ms: 2,
                    remaining: None,
                },
            }),
        };
        let encoded = serde_json::to_string(&policy).unwrap();
        let decoded: FundingPolicy = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, policy);
        assert!(!encoded.contains("usd"));
        assert!(!encoded.contains("envelope"));
        assert!(encoded.contains("acme-local"));
    }

    #[test]
    fn subscription_quota_unknown_is_not_treated_as_available() {
        let quota = QuotaObservation::Unknown {
            observed_at_ms: 1,
            reason: "provider did not expose quota".into(),
        };
        let encoded = serde_json::to_string(&quota).unwrap();
        assert!(encoded.contains("UNKNOWN"));
        assert!(!matches!(quota, QuotaObservation::Available { .. }));
    }

    #[test]
    fn no_charge_admission_requires_matching_verified_entitlement_and_fresh_quota() {
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("acme-local"),
            entitlement: ProviderEntitlement::Verified {
                plan_id: "go".into(),
                provider_account_id: "account".into(),
            },
            provider_account_id: "account".into(),
            plan_id: "go".into(),
            model_id: "model".into(),
            settings_revision: "revision-1".into(),
            admission_basis: SubscriptionAdmissionBasis::ProviderVerified,
            entitlement_verified: true,
            no_charge_route_verified: true,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota: QuotaObservation::Available {
                observed_at_ms: 10,
                valid_until_ms: 20,
                remaining: None,
            },
        };
        assert!(binding.is_verified_no_charge_route());
        let mut mismatched = binding;
        mismatched.plan_id = "other-plan".into();
        assert!(!mismatched.is_verified_no_charge_route());
    }

    #[test]
    fn funding_admission_requires_enabled_verified_subscription_and_fresh_quota() {
        let mut policy = admission_policy();
        assert_eq!(admission(&policy), FundingAdmissionDecision::Allowed);

        assert_eq!(
            admission_for(
                &policy,
                &subscription_connection("acme-local"),
                "model",
                ProviderAuthenticationClass::SubscriptionPlan,
                &"b".repeat(64),
                false,
            ),
            FundingAdmissionDecision::Disabled
        );
        if let FundingPolicy::Subscription { binding, .. } = &mut policy.funding {
            binding.extra_usage_disabled = false;
        } else {
            panic!("expected subscription binding");
        }
        assert_eq!(
            admission(&policy),
            FundingAdmissionDecision::ExtraUsageUnverified
        );
        if let FundingPolicy::Subscription { binding, .. } = &mut policy.funding {
            binding.extra_usage_disabled = true;
            binding.quota = QuotaObservation::Unknown {
                observed_at_ms: 10,
                reason: "provider quota is not observable".into(),
            };
        }
        assert_eq!(admission(&policy), FundingAdmissionDecision::UnknownQuota);
        if let FundingPolicy::Subscription { binding, .. } = &mut policy.funding {
            binding.quota = QuotaObservation::Available {
                observed_at_ms: 10,
                valid_until_ms: 14,
                remaining: Some(10),
            };
        }
        assert_eq!(admission(&policy), FundingAdmissionDecision::UnknownQuota);
    }

    #[test]
    fn funding_admission_refuses_changed_route_billable_connection_or_unknown_auth() {
        let policy = admission_policy();
        assert_eq!(
            admission_for(
                &policy,
                &subscription_connection("acme-local"),
                "different-model",
                ProviderAuthenticationClass::SubscriptionPlan,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden
        );
        assert_eq!(
            admission_for(
                &policy,
                &subscription_connection("other-connection"),
                "model",
                ProviderAuthenticationClass::SubscriptionPlan,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden,
            "the provider id must match the bound route"
        );
        let mut billable = subscription_connection("acme-local");
        billable.funding = ProviderFundingMetadata::default();
        assert_eq!(
            admission_for(
                &policy,
                &billable,
                "model",
                ProviderAuthenticationClass::SubscriptionPlan,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden
        );
        assert_eq!(
            admission_for(
                &policy,
                &subscription_connection("acme-local"),
                "model",
                ProviderAuthenticationClass::Unknown,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden
        );
        assert_eq!(
            admission_for(
                &policy,
                &subscription_connection("acme-local"),
                "model",
                ProviderAuthenticationClass::SubscriptionPlan,
                &"c".repeat(64),
                true,
            ),
            FundingAdmissionDecision::AuthorizationInvalid
        );
    }

    #[test]
    fn funding_admission_fences_revocation_and_authorization_or_settings_revisions() {
        let policy = admission_policy();
        let scope_sha256 = "b".repeat(64);
        let connection = subscription_connection("acme-local");
        let mut context = FundingAdmissionContext {
            policy: &policy,
            authorization_id: "auth-1",
            authorization_revision: 1,
            authorization_revoked: false,
            funding_revoked: false,
            grant_id: "grant-1",
            connection: &connection,
            model: "model",
            authentication: ProviderAuthenticationClass::SubscriptionPlan,
            scope_sha256: &scope_sha256,
            settings_revision: "revision-1",
            funding_enabled: true,
            provider_available: true,
            now_ms: 15,
        };
        context.authorization_revision = 2;
        assert_eq!(
            evaluate_funding_admission(&context),
            FundingAdmissionDecision::AuthorizationInvalid
        );
        context.authorization_revision = 1;
        context.authorization_revoked = true;
        assert_eq!(
            evaluate_funding_admission(&context),
            FundingAdmissionDecision::AuthorizationInvalid
        );
        context.authorization_revoked = false;
        context.funding_revoked = true;
        assert_eq!(
            evaluate_funding_admission(&context),
            FundingAdmissionDecision::AuthorizationInvalid
        );
        context.funding_revoked = false;
        context.settings_revision = "revision-2";
        assert_eq!(
            evaluate_funding_admission(&context),
            FundingAdmissionDecision::BillableRouteForbidden
        );
    }

    fn owner_assumption() -> OwnerBillingAssumption {
        OwnerBillingAssumption {
            assumption_id: "owner-extra-usage-2026-11".into(),
            confirmed_by: "Product Owner".into(),
            confirmed_at_ms: 10,
            valid_until_ms: 100,
            extra_usage: OwnerControlledExtraUsage::Disabled,
            statement: "Owner confirms upstream Extra Usage is disabled".into(),
        }
    }

    fn owner_confirmed_policy() -> ExecutionPolicyV3 {
        let binding = SubscriptionBinding {
            route: SubscriptionRoute::new("acme-local"),
            entitlement: ProviderEntitlement::Unknown {
                reason: "not provider-issued".into(),
            },
            provider_account_id: String::new(),
            plan_id: "OWNER_CONFIRMED".into(),
            model_id: "acme-model-1".into(),
            settings_revision: "revision-1".into(),
            entitlement_verified: false,
            no_charge_route_verified: false,
            extra_usage_disabled: true,
            api_key_route_disabled: true,
            quota: QuotaObservation::Unknown {
                observed_at_ms: 10,
                reason: "no provider quota observation required".into(),
            },
            admission_basis: SubscriptionAdmissionBasis::OwnerConfirmedConfiguration {
                assumption: owner_assumption(),
            },
        };
        ExecutionPolicyV3 {
            policy_id: "policy-owner".into(),
            authorization_id: "auth-1".into(),
            authorization_revision: 1,
            funding: FundingPolicy::Subscription {
                grant_id: "grant-1".into(),
                binding_sha256: "a".repeat(64),
                binding: Box::new(binding),
            },
            scope_sha256: "b".repeat(64),
            progress: ProgressPolicy {
                enabled: true,
                identical_failure_threshold: std::num::NonZeroU32::new(3).unwrap(),
                no_delta_threshold: std::num::NonZeroU32::new(2).unwrap(),
                action: ProgressAction::Diagnose,
                autonomy: Default::default(),
            },
            operations: OperationLimits {
                model_request_timeout_secs: std::num::NonZeroU32::new(60).unwrap(),
                tool_call_timeout_secs: std::num::NonZeroU32::new(60).unwrap(),
                max_request_bytes: std::num::NonZeroU32::new(1024).unwrap(),
                max_response_bytes: std::num::NonZeroU32::new(1024).unwrap(),
                max_generation_tokens: std::num::NonZeroU32::new(1024).unwrap(),
                max_in_flight_operations: std::num::NonZeroU32::new(1).unwrap(),
            },
        }
    }

    fn owner_connection() -> ProviderConnection {
        let mut connection = subscription_connection("acme-local");
        connection.default_model = "acme-model-1".into();
        connection.models = vec!["acme-model-1".into()];
        connection
    }

    #[test]
    fn owner_confirmation_admits_api_key_on_subscription_connection_without_provider_evidence() {
        let policy = owner_confirmed_policy();
        let connection = owner_connection();
        assert_eq!(
            admission_for(
                &policy,
                &connection,
                "acme-model-1",
                ProviderAuthenticationClass::ApiKey,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::Allowed
        );
        let mut other = owner_connection();
        other.id = "other-connection".into();
        assert_eq!(
            admission_for(
                &policy,
                &other,
                "acme-model-1",
                ProviderAuthenticationClass::ApiKey,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden
        );
        assert_eq!(
            admission_for(
                &policy,
                &connection,
                "different-model",
                ProviderAuthenticationClass::ApiKey,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::BillableRouteForbidden
        );
    }

    #[test]
    fn owner_confirmation_refuses_exhausted_quota_and_expired_assumption() {
        let mut policy = owner_confirmed_policy();
        let connection = owner_connection();
        if let FundingPolicy::Subscription { binding, .. } = &mut policy.funding {
            binding.quota = QuotaObservation::Exhausted {
                observed_at_ms: 11,
                resets_at_ms: None,
            };
        }
        assert_eq!(
            admission_for(
                &policy,
                &connection,
                "acme-model-1",
                ProviderAuthenticationClass::ApiKey,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::QuotaExhausted
        );
        let mut expired = owner_confirmed_policy();
        if let FundingPolicy::Subscription { binding, .. } = &mut expired.funding
            && let SubscriptionAdmissionBasis::OwnerConfirmedConfiguration { assumption } =
                &mut binding.admission_basis
        {
            assumption.valid_until_ms = 11;
        }
        assert_eq!(
            admission_for(
                &expired,
                &connection,
                "acme-model-1",
                ProviderAuthenticationClass::ApiKey,
                &"b".repeat(64),
                true,
            ),
            FundingAdmissionDecision::UnverifiedEntitlement
        );
    }

    #[test]
    fn subscription_binding_rejects_unrecognized_fields() {
        let value = serde_json::json!({
            "providerAccountId": "acct",
            "planId": "go",
            "modelId": "model",
            "settingsRevision": "r1",
            "entitlementVerified": true,
            "noChargeRouteVerified": true,
            "extraUsageDisabled": true,
            "apiKeyRouteDisabled": true,
            "quota": { "state": "UNKNOWN", "observed_at_ms": 1, "reason": "missing" },
            "paidFallback": true
        });
        assert!(serde_json::from_value::<SubscriptionBinding>(value).is_err());
    }
}
