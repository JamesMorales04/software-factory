//! Core-owned authorized model-call client.
//!
//! The Lead, semantic Reviewer and CAP-014 evaluator all use this path. Core
//! reserves a bounded token/cost envelope before the request, refuses ambiguous
//! retries, and settles measured usage after the response. The provider
//! credential never leaves Core. Model output never grants authority.

use std::time::Duration;

use futures_util::StreamExt;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::db::{
    Database, ModelCallDecision, ModelCallPolicy, ModelCallResult, ModelCallRole, ModelCallUsage,
    NewModelCallAuthorization,
};

pub const MAX_PROMPT_BYTES: usize = 512 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_UPSTREAM_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct ModelGatewayConfig {
    pub base_url: String,
    pub credential: String,
    pub provider: String,
    pub model: String,
    pub timeout: Duration,
    pub input_micros_per_million: u64,
    pub output_micros_per_million: u64,
    pub lead_policy: ModelCallPolicy,
    pub reviewer_policy: ModelCallPolicy,
    pub evaluation_policy: ModelCallPolicy,
    pub agent_policy: ModelCallPolicy,
    pub global_policy: ModelCallPolicy,
    pub allow_loopback_http: bool,
    /// A role-scoped gateway accepts only this role. The legacy default
    /// gateway keeps `None`.
    pub bound_role: Option<ModelCallRole>,
    /// Explicit test-only plain-HTTP hosts from
    /// `FACTORY_TEST_UPSTREAM_HOSTS`. Ignored unless
    /// `allow_loopback_http`/`FACTORY_ALLOW_TEST_UPSTREAM=1` is set.
    pub test_upstream_hosts: Vec<String>,
}

impl std::fmt::Debug for ModelGatewayConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelGatewayConfig")
            .field("base_url", &self.base_url)
            .field("credential", &"<redacted>")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish()
    }
}

#[derive(Clone)]
pub struct ModelGateway {
    config: ModelGatewayConfig,
    client: reqwest::Client,
}

impl std::fmt::Debug for ModelGateway {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelGateway")
            .field("config", &self.config)
            .finish()
    }
}

pub struct ModelCallRequest<'a> {
    pub role: ModelCallRole,
    pub principal_id: &'a str,
    pub project_id: &'a str,
    pub objective_id: &'a str,
    pub scope_id: &'a str,
    pub purpose: &'a str,
    pub system_prompt: &'a str,
    pub user_prompt: &'a str,
    pub max_output_tokens: u64,
    pub execution_metadata: crate::execution_policy::ModelCallExecutionMetadata,
}

/// Requested provider response format for a structured model call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructuredResponseMode {
    /// Portable `response_format: {"type":"json_object"}`.
    JsonObject,
    /// Opt-in native `response_format: {"type":"json_schema", ...}`. Only
    /// allowed when the adapter/capability explicitly supports it.
    NativeJsonSchema,
}

impl StructuredResponseMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::JsonObject => "json_object",
            Self::NativeJsonSchema => "json_schema",
        }
    }
}

/// Explicit structured-output capability supplied by the verified adapter or
/// model capability record. Native JSON Schema is never assumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructuredOutputCapability {
    pub supports_json_object: bool,
    pub supports_native_json_schema: bool,
}

impl StructuredOutputCapability {
    pub const JSON_OBJECT: Self = Self {
        supports_json_object: true,
        supports_native_json_schema: false,
    };
    pub const NATIVE_JSON_SCHEMA: Self = Self {
        supports_json_object: true,
        supports_native_json_schema: true,
    };
    pub const UNSUPPORTED: Self = Self {
        supports_json_object: false,
        supports_native_json_schema: false,
    };

    pub const fn supports(self, mode: StructuredResponseMode) -> bool {
        match mode {
            StructuredResponseMode::JsonObject => self.supports_json_object,
            StructuredResponseMode::NativeJsonSchema => {
                self.supports_json_object && self.supports_native_json_schema
            }
        }
    }
}

impl Default for StructuredOutputCapability {
    fn default() -> Self {
        Self::JSON_OBJECT
    }
}

/// New structured-call request. It wraps the existing `ModelCallRequest`
/// without changing that public struct's literal shape used by existing
/// callers, and binds the call to a registered output contract, schema digest,
/// requested mode and verified capability.
pub struct StructuredModelCallRequest<'a> {
    pub call: ModelCallRequest<'a>,
    pub role: &'a str,
    pub action: &'a str,
    pub schema_sha256: &'a str,
    pub mode: StructuredResponseMode,
    pub capability: StructuredOutputCapability,
}

impl<'a> StructuredModelCallRequest<'a> {
    pub fn for_contract(
        call: ModelCallRequest<'a>,
        contract: &'static crate::output_contracts::OutputContract,
        mode: StructuredResponseMode,
        capability: StructuredOutputCapability,
    ) -> Self {
        Self {
            call,
            role: contract.role,
            action: contract.action,
            schema_sha256: &contract.schema_sha256,
            mode,
            capability,
        }
    }
}

/// Structured model call result with the Core-revalidated output and contract
/// metadata suitable for session/verdict/usage/ledger persistence.
#[derive(Debug)]
pub struct StructuredModelCallResult {
    pub call: ModelCallResult,
    pub schema_id: &'static str,
    pub schema_sha256: String,
    pub output: serde_json::Value,
}

impl StructuredModelCallResult {
    pub fn decode_typed<T: serde::de::DeserializeOwned>(
        &self,
    ) -> Result<T, StructuredModelCallError> {
        serde_json::from_value(self.output.clone()).map_err(|error| {
            StructuredModelCallError::OutputInvalid(format!(
                "{}: decoded output is invalid: {error}",
                self.schema_id
            ))
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StructuredModelCallError {
    #[error(transparent)]
    Gateway(#[from] ModelGatewayError),
    #[error("structured output contract is invalid: {0}")]
    Contract(String),
    #[error("structured output capability is unsupported: {0}")]
    CapabilityUnsupported(String),
    #[error("structured model output is invalid: {0}")]
    OutputInvalid(String),
}

impl StructuredModelCallError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Contract(_) | Self::OutputInvalid(_) => {
                crate::output_contracts::AGENT_OUTPUT_INVALID
            }
            Self::CapabilityUnsupported(_) => "AGENT_MODEL_CAPABILITY_UNSUPPORTED",
            Self::Gateway(error) => match error {
                ModelGatewayError::Invalid(_) => "AGENT_MODEL_REQUEST_INVALID",
                ModelGatewayError::Database(_) => "AGENT_MODEL_DATABASE_ERROR",
                ModelGatewayError::Upstream(_) => "AGENT_MODEL_UPSTREAM_FAILED",
                ModelGatewayError::Ambiguous(_) => "AGENT_MODEL_UPSTREAM_AMBIGUOUS",
                ModelGatewayError::Usage(_) => "AGENT_MODEL_USAGE_UNKNOWN",
                ModelGatewayError::Truncated(_) => "AGENT_MODEL_OUTPUT_TRUNCATED",
            },
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ModelGatewayError {
    #[error("model gateway configuration is invalid: {0}")]
    Invalid(String),
    #[error("model call database error: {0}")]
    Database(#[from] crate::db::Error),
    #[error("model upstream failed: {0}")]
    Upstream(String),
    #[error("model upstream outcome is ambiguous: {0}")]
    Ambiguous(String),
    #[error("model usage is unknown: {0}")]
    Usage(String),
    /// The upstream stopped at its output limit before emitting any assistant
    /// content. The reservation is settled UNKNOWN and the budget stays held;
    /// a caller may retry once with a larger output bound under a new request
    /// digest.
    #[error("model output was truncated before any usable content: {0}")]
    Truncated(String),
}

impl ModelGateway {
    pub fn new(config: ModelGatewayConfig) -> Result<Self, ModelGatewayError> {
        validate_config(&config)?;
        let mut builder = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none());
        // A zero timeout is the explicit "no total request deadline" policy.
        // Latency remains telemetry and progress supervision handles stalls.
        if !config.timeout.is_zero() {
            builder = builder.timeout(config.timeout);
        }
        let client = builder
            .build()
            .map_err(|_| ModelGatewayError::Invalid("model HTTP client".into()))?;
        Ok(Self { config, client })
    }

    pub fn provider(&self) -> &str {
        &self.config.provider
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    pub fn bound_role(&self) -> Option<ModelCallRole> {
        self.config.bound_role
    }

    /// Exact request identity used by the gateway's durable replay fence. This
    /// is the single digest implementation shared with callers that must select
    /// a matching settled reservation before deciding whether to replay.
    pub fn request_sha256(&self, request: &ModelCallRequest<'_>) -> String {
        request_digest(&self.config, request)
    }

    /// The effective role policy after route, provider and Core intersection.
    pub fn role_policy(&self, role: ModelCallRole) -> ModelCallPolicy {
        match role {
            ModelCallRole::Lead => self.config.lead_policy,
            ModelCallRole::Evaluation => self.config.evaluation_policy,
            ModelCallRole::Agent => self.config.agent_policy,
        }
    }

    pub async fn call(
        &self,
        database: &Database,
        request: ModelCallRequest<'_>,
    ) -> Result<ModelCallResult, ModelGatewayError> {
        let request_sha256 = request_digest(&self.config, &request);
        self.call_internal(
            database,
            &request,
            request_sha256,
            json!({"type": "json_object"}),
        )
        .await
    }

    /// Execute one bounded structured call against a registered `(role, action)`
    /// contract. The schema digest and mode are bound into the durable request
    /// digest; the output is always revalidated by Core after the upstream
    /// response (including replay) and invalid output returns
    /// `AGENT_OUTPUT_INVALID`.
    pub async fn call_structured(
        &self,
        database: &Database,
        request: StructuredModelCallRequest<'_>,
    ) -> Result<StructuredModelCallResult, StructuredModelCallError> {
        let contract = resolve_structured_contract(&request)?;
        let request_sha256 = self.structured_request_sha256(&request);
        let response_format = structured_response_format(contract, request.mode);
        let call = self
            .call_internal(database, &request.call, request_sha256, response_format)
            .await?;
        let output = crate::output_contracts::decode_output(
            contract.role,
            contract.action,
            call.content.as_bytes(),
        )
        .map_err(|error| {
            StructuredModelCallError::OutputInvalid(format!("{}: {error}", error.code()))
        })?;
        Ok(StructuredModelCallResult {
            call,
            schema_id: contract.schema_id,
            schema_sha256: contract.schema_sha256.clone(),
            output,
        })
    }

    /// Exact request identity for a structured call. Includes the resolved
    /// contract, schema digest, requested mode and capability so a replay can
    /// never satisfy a different contract or mode.
    pub fn structured_request_sha256(&self, request: &StructuredModelCallRequest<'_>) -> String {
        structured_request_digest(&self.config, request)
    }

    async fn call_internal(
        &self,
        database: &Database,
        request: &ModelCallRequest<'_>,
        request_sha256: String,
        response_format: serde_json::Value,
    ) -> Result<ModelCallResult, ModelGatewayError> {
        validate_request(request)?;
        if let Some(bound) = self.config.bound_role
            && bound != request.role
        {
            return Err(ModelGatewayError::Invalid(format!(
                "this gateway is bound to the {} role and cannot execute a {} request",
                bound.as_str(),
                request.role.as_str()
            )));
        }
        let estimated_input_tokens = estimate_tokens(request.system_prompt, request.user_prompt);
        let estimated_cost_micros = estimate_cost(
            &self.config,
            estimated_input_tokens,
            request.max_output_tokens,
        );
        let policy = self.role_policy(request.role);
        let decision = database
            .authorize_model_call(&NewModelCallAuthorization {
                role: request.role,
                principal_id: request.principal_id.into(),
                project_id: request.project_id.into(),
                objective_id: request.objective_id.into(),
                scope_id: request.scope_id.into(),
                provider: self.config.provider.clone(),
                model: self.config.model.clone(),
                purpose: request.purpose.into(),
                request_sha256,
                estimated_input_tokens,
                requested_output_tokens: request.max_output_tokens,
                estimated_cost_micros,
                policy,
                global_policy: Some(self.config.global_policy),
                execution_metadata: request.execution_metadata.clone(),
            })
            .await?;
        let grant = match decision {
            ModelCallDecision::Replayed(result) => return Ok(result),
            ModelCallDecision::Reserved(grant) => grant,
        };
        // Dispatch intent is durable and committed before the upstream send.
        // A replayed intent must never authorize a second send, and every send
        // attempt owns its own reservation.
        let provider_request_id = format!("factory-model-{}", grant.reservation_id);
        let dispatch = match database
            .acquire_model_call_dispatch(&grant.reservation_id, &provider_request_id)
            .await
        {
            Ok(dispatch) => dispatch,
            Err(error) => {
                // Dispatch intent was refused before any upstream send; release
                // the undispached hold so a fixed funding/policy state can
                // retry the exact bounded call instead of a permanent RESERVED
                // poison row.
                let _ = database
                    .release_model_call(
                        &grant.reservation_id,
                        &format!("model call dispatch refused before any upstream send: {error}"),
                        false,
                    )
                    .await;
                return Err(error.into());
            }
        };
        if !dispatch.acquired {
            return Err(ModelGatewayError::Ambiguous(
                "model call already has a dispatch intent; refusing a second send".into(),
            ));
        }
        let mut body = json!({
            "model": self.config.model,
            "temperature": 0,
            "response_format": response_format,
            "messages": [
                {"role": "system", "content": request.system_prompt},
                {"role": "user", "content": request.user_prompt}
            ]
        });
        if request.max_output_tokens > 0
            && request.max_output_tokens
                < crate::execution_policy::SAFE_MAX_MODEL_CALL_OUTPUT_TOKENS
        {
            body["max_tokens"] = serde_json::Value::from(request.max_output_tokens);
        }
        let response = self
            .client
            .post(format!(
                "{}/chat/completions",
                self.config.base_url.trim_end_matches('/')
            ))
            .bearer_auth(&self.config.credential)
            .header(
                "x-opencode-session",
                format!("factory-model-{}", grant.reservation_id),
            )
            .json(&body)
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) => {
                // The request may have reached the provider; keep the hold.
                let _ = database
                    .release_model_call(
                        &grant.reservation_id,
                        &format!(
                            "model upstream transport outcome is ambiguous after dispatch: {error}"
                        ),
                        true,
                    )
                    .await;
                return Err(ModelGatewayError::Ambiguous(
                    "upstream transport outcome after dispatch".into(),
                ));
            }
        };
        let status = response.status();
        if !status.is_success() {
            let (message, _) = read_body(response, 4096).await.unwrap_or_default();
            let detail = bounded(
                &crate::telemetry::redact(&String::from_utf8_lossy(&message)),
                4096,
            );
            // A response proves the request reached the provider; it is not
            // evidence that no charge was incurred. Retain the hold.
            let _ = database
                .release_model_call(
                    &grant.reservation_id,
                    &format!("model upstream returned ambiguous {status}: {detail}"),
                    true,
                )
                .await;
            return Err(ModelGatewayError::Ambiguous(format!("HTTP {status}")));
        }
        let (body, truncated) = match read_body(response, MAX_UPSTREAM_BYTES).await {
            Ok(value) => value,
            Err(_) => {
                let _ = database
                    .release_model_call(
                        &grant.reservation_id,
                        "model upstream response stream failed",
                        true,
                    )
                    .await;
                return Err(ModelGatewayError::Ambiguous(
                    "upstream response stream failed".into(),
                ));
            }
        };
        if truncated {
            let _ = database
                .release_model_call(
                    &grant.reservation_id,
                    "model upstream response exceeded the bounded body limit",
                    true,
                )
                .await;
            return Err(ModelGatewayError::Ambiguous(
                "upstream response exceeded its body limit".into(),
            ));
        }
        let value: serde_json::Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => {
                let _ = database
                    .release_model_call(
                        &grant.reservation_id,
                        "model upstream response is not JSON",
                        true,
                    )
                    .await;
                return Err(ModelGatewayError::Ambiguous(
                    "upstream response is not JSON".into(),
                ));
            }
        };
        let finish_reason = value
            .pointer("/choices/0/finish_reason")
            .and_then(serde_json::Value::as_str);
        let content = value
            .pointer("/choices/0/message/content")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .trim();
        let message = value.pointer("/choices/0/message");
        let refusal = message
            .and_then(|message| message.get("refusal"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let top_error_value = value.get("error");
        // A reasoning model spends its output budget on reasoning_content
        // before it can emit the JSON answer. Empty content with
        // finish_reason=length is therefore a truncation, not an ambiguous
        // transport outcome. A provider refusal signal is never a truncation:
        // it must not trigger the bounded token-budget retry.
        let provider_refusal = !refusal.trim().is_empty() || top_error_value.is_some();
        let truncated_output =
            content.is_empty() && finish_reason == Some("length") && !provider_refusal;
        let diagnostic = if content.is_empty() {
            let finish_reason = finish_reason.unwrap_or("unknown");
            let message_keys = message
                .and_then(serde_json::Value::as_object)
                .map(|message| message.keys().cloned().collect::<Vec<_>>().join(","))
                .unwrap_or_default();
            let top_error = top_error_value.map(ToString::to_string).unwrap_or_default();
            tracing::warn!(
                finish_reason,
                message_keys = %message_keys,
                refusal,
                top_error = %top_error,
                "model upstream returned empty assistant content"
            );
            format!(
                "finish_reason={finish_reason}; message_keys={message_keys}; refusal={}; top_error={}",
                refusal.chars().take(120).collect::<String>(),
                top_error.chars().take(240).collect::<String>()
            )
        } else {
            String::new()
        };
        let (usage, usage_known) = parse_usage(&self.config, &value);
        let content = if content.is_empty() || content.len() > MAX_RESPONSE_BYTES {
            String::new()
        } else {
            content.to_owned()
        };
        let settled = match database
            .settle_model_call_with_diagnostic(
                &ModelCallUsage {
                    reservation_id: grant.reservation_id.clone(),
                    input_tokens: usage.0,
                    output_tokens: usage.1,
                    total_tokens: usage.2,
                    cost_micros: usage.3,
                    usage_known,
                    content: content.clone(),
                },
                &diagnostic,
            )
            .await
        {
            Ok(settled) => settled,
            // The settle path commits UNKNOWN and keeps the reservation held
            // before returning the diagnostic. Reclassify only a measured,
            // content-empty length stop; every other settlement error keeps
            // its existing meaning and is never retried by Core.
            Err(crate::db::Error::Forbidden(detail)) if truncated_output && usage_known => {
                return Err(ModelGatewayError::Truncated(bounded(&detail, 500)));
            }
            Err(error) => return Err(error.into()),
        };
        if !usage_known {
            return Err(ModelGatewayError::Usage(
                "upstream did not report measurable usage".into(),
            ));
        }
        Ok(settled)
    }
}

fn valid_base_path(path: &str) -> bool {
    matches!(path, "" | "/")
        || (path.starts_with('/')
            && path.len() <= 200
            && !path.ends_with('/')
            && !path.contains("//")
            && !path.contains("..")
            && path
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.')))
}

fn validate_config(config: &ModelGatewayConfig) -> Result<(), ModelGatewayError> {
    let url = reqwest::Url::parse(&config.base_url)
        .map_err(|_| ModelGatewayError::Invalid("model upstream URL".into()))?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !valid_base_path(url.path())
    {
        return Err(ModelGatewayError::Invalid(
            "model upstream must be an origin with a bounded fixed base path".into(),
        ));
    }
    if url.scheme() != "https"
        && !crate::provider_catalog::test_upstream_host_allowed(
            url.host_str(),
            config.allow_loopback_http,
            &config.test_upstream_hosts,
        )
    {
        return Err(ModelGatewayError::Invalid(
            "model upstream must use HTTPS outside loopback tests".into(),
        ));
    }
    if config.credential.len() < 16
        || config.provider.trim().is_empty()
        || config.model.trim().is_empty()
        || config.input_micros_per_million == 0
        || config.output_micros_per_million == 0
    {
        return Err(ModelGatewayError::Invalid(
            "provider, model, credential, rates or timeout".into(),
        ));
    }
    for policy in [
        config.lead_policy,
        config.reviewer_policy,
        config.evaluation_policy,
        config.agent_policy,
    ] {
        if policy.max_input_tokens == 0
            || policy.max_output_tokens == 0
            || policy.max_cost_micros == 0
        {
            return Err(ModelGatewayError::Invalid("model call policy".into()));
        }
    }
    Ok(())
}

fn validate_request(request: &ModelCallRequest<'_>) -> Result<(), ModelGatewayError> {
    if request.principal_id.trim().is_empty()
        || request.project_id.trim().is_empty()
        || request.objective_id.trim().is_empty()
        || request.scope_id.trim().is_empty()
        || request.purpose.trim().is_empty()
    {
        return Err(ModelGatewayError::Invalid("model call request".into()));
    }
    if request.system_prompt.is_empty()
        || request.user_prompt.is_empty()
        || request
            .system_prompt
            .len()
            .saturating_add(request.user_prompt.len())
            > MAX_PROMPT_BYTES
    {
        return Err(ModelGatewayError::Invalid("model prompt".into()));
    }
    if let Err(error) = request.execution_metadata.validate() {
        return Err(ModelGatewayError::Invalid(format!(
            "model call execution metadata: {error}"
        )));
    }
    Ok(())
}

fn request_digest(config: &ModelGatewayConfig, request: &ModelCallRequest<'_>) -> String {
    let canonical = serde_json::to_vec(&json!({
        "role": request.role,
        "principal": request.principal_id,
        "project": request.project_id,
        "objective": request.objective_id,
        "scope": request.scope_id,
        "purpose": request.purpose,
        "provider": config.provider,
        "model": config.model,
        "maxOutputTokens": request.max_output_tokens,
        "system": request.system_prompt,
        "user": request.user_prompt,
        "executionMetadata": request.execution_metadata,
    }))
    .expect("model call digest is serializable");
    sha256_hex(&canonical)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn resolve_structured_contract(
    request: &StructuredModelCallRequest<'_>,
) -> Result<&'static crate::output_contracts::OutputContract, StructuredModelCallError> {
    let contract =
        crate::output_contracts::contract(request.role, request.action).ok_or_else(|| {
            StructuredModelCallError::Contract(format!(
                "unknown output contract for role {:?} and action {:?}",
                request.role, request.action
            ))
        })?;
    if request.schema_sha256 != contract.schema_sha256 {
        return Err(StructuredModelCallError::Contract(format!(
            "schema digest mismatch for {}: request {} does not match contract {}",
            contract.schema_id, request.schema_sha256, contract.schema_sha256
        )));
    }
    let metadata = &request.call.execution_metadata;
    if !metadata.schema_id.is_empty() && metadata.schema_id != contract.schema_id {
        return Err(StructuredModelCallError::Contract(format!(
            "execution metadata schema id {} does not match {}",
            metadata.schema_id, contract.schema_id
        )));
    }
    if !metadata.schema_sha256.is_empty() && metadata.schema_sha256 != contract.schema_sha256 {
        return Err(StructuredModelCallError::Contract(format!(
            "execution metadata schema digest does not match {}",
            contract.schema_id
        )));
    }
    if crate::output_contracts::schema_sha256(&contract.schema) != contract.schema_sha256 {
        return Err(StructuredModelCallError::Contract(format!(
            "registry schema digest is inconsistent for {}",
            contract.schema_id
        )));
    }
    if !request.capability.supports(request.mode) {
        return Err(StructuredModelCallError::CapabilityUnsupported(format!(
            "the verified adapter capability does not support {}",
            request.mode.as_str()
        )));
    }
    if request.mode == StructuredResponseMode::NativeJsonSchema {
        crate::output_contracts::validate_schema_for_provider(&contract.schema).map_err(
            |error| {
                StructuredModelCallError::Contract(format!(
                    "schema {} is not provider compatible: {error}",
                    contract.schema_id
                ))
            },
        )?;
    }
    Ok(contract)
}

fn structured_request_digest(
    config: &ModelGatewayConfig,
    request: &StructuredModelCallRequest<'_>,
) -> String {
    let contract = crate::output_contracts::contract(request.role, request.action);
    let canonical = serde_json::to_vec(&json!({
        "kind": "factory.structured_model_call.v1",
        "baseRequestSha256": request_digest(config, &request.call),
        "role": request.role,
        "action": request.action,
        "schemaId": contract.map(|contract| contract.schema_id),
        "schemaSha256": request.schema_sha256,
        "contractSchemaSha256": contract.map(|contract| contract.schema_sha256.as_str()),
        "mode": request.mode.as_str(),
        "capability": {
            "jsonObject": request.capability.supports_json_object,
            "nativeJsonSchema": request.capability.supports_native_json_schema,
        },
    }))
    .expect("structured model call digest is serializable");
    sha256_hex(&canonical)
}

fn structured_response_format(
    contract: &crate::output_contracts::OutputContract,
    mode: StructuredResponseMode,
) -> serde_json::Value {
    match mode {
        StructuredResponseMode::JsonObject => json!({"type": "json_object"}),
        StructuredResponseMode::NativeJsonSchema => json!({
            "type": "json_schema",
            "json_schema": {
                "name": native_schema_name(contract.schema_id),
                "strict": true,
                "schema": contract.schema,
            }
        }),
    }
}

fn native_schema_name(schema_id: &str) -> String {
    let mut name = String::with_capacity(schema_id.len().min(64));
    for character in schema_id.chars() {
        if name.len() >= 64 {
            break;
        }
        name.push(
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
                character
            } else {
                '_'
            },
        );
    }
    if name.is_empty() {
        "factory_output".into()
    } else {
        name
    }
}

fn estimate_tokens(system_prompt: &str, user_prompt: &str) -> u64 {
    // UTF-8 tokenizers cannot emit more tokens than input bytes, and a model
    // call also has a small fixed conversation framing overhead. Reserving up
    // to the byte count is conservative but prevents a measured input from
    // exceeding its pre-request reservation.
    let bytes = system_prompt.len().saturating_add(user_prompt.len()) as u64;
    bytes.max(64)
}

fn estimate_cost(config: &ModelGatewayConfig, input: u64, output: u64) -> u64 {
    let input_cost =
        (u128::from(input) * u128::from(config.input_micros_per_million)).div_ceil(1_000_000);
    let output_cost =
        (u128::from(output) * u128::from(config.output_micros_per_million)).div_ceil(1_000_000);
    u64::try_from(input_cost.saturating_add(output_cost))
        .unwrap_or(u64::MAX)
        .max(1)
}

fn parse_usage(
    config: &ModelGatewayConfig,
    value: &serde_json::Value,
) -> ((u64, u64, u64, u64), bool) {
    let usage = value.get("usage");
    let input = usage
        .and_then(|usage| {
            usage
                .get("prompt_tokens")
                .or_else(|| usage.get("input_tokens"))
        })
        .and_then(serde_json::Value::as_u64);
    let output = usage
        .and_then(|usage| {
            usage
                .get("completion_tokens")
                .or_else(|| usage.get("output_tokens"))
        })
        .and_then(serde_json::Value::as_u64);
    let total = usage
        .and_then(|usage| usage.get("total_tokens"))
        .and_then(serde_json::Value::as_u64);
    let reported_cost = usage
        .and_then(|usage| usage.get("cost_micros"))
        .and_then(serde_json::Value::as_u64);
    match (input, output) {
        (Some(input), Some(output)) => {
            let total = total.unwrap_or_else(|| input.saturating_add(output));
            let local = estimate_cost(config, input, output);
            let cost = reported_cost.unwrap_or(0).max(local);
            ((input, output, total, cost), true)
        }
        _ => ((0, 0, 0, 0), false),
    }
}

async fn read_body(
    response: reqwest::Response,
    limit: usize,
) -> Result<(Vec<u8>, bool), reqwest::Error> {
    let mut stream = response.bytes_stream();
    let mut body = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if body.len() >= limit {
            return Ok((body, true));
        }
        let take = limit.saturating_sub(body.len()).min(chunk.len());
        body.extend_from_slice(&chunk[..take]);
        if take < chunk.len() {
            return Ok((body, true));
        }
    }
    Ok((body, false))
}

fn bounded(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let mut end = limit;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(input: u64, output: u64, cost: u64) -> ModelCallPolicy {
        ModelCallPolicy {
            max_input_tokens: input,
            max_output_tokens: output,
            max_cost_micros: cost,
        }
    }

    fn config(url: &str) -> ModelGatewayConfig {
        ModelGatewayConfig {
            base_url: url.into(),
            credential: "test-credential-1234567890".into(),
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            timeout: Duration::from_secs(10),
            input_micros_per_million: 150_000,
            output_micros_per_million: 600_000,
            lead_policy: policy(128_000, 8_192, 300_000),
            reviewer_policy: policy(400_000, 8_192, 1_000_000),
            evaluation_policy: policy(200_000, 8_192, 2_000_000),
            agent_policy: policy(200_000, 8_192, 2_000_000),
            global_policy: policy(2_000_000, 100_000, 10_000_000),
            allow_loopback_http: true,
            bound_role: None,
            test_upstream_hosts: Vec::new(),
        }
    }

    #[test]
    fn accepts_only_explicitly_allowed_test_upstream_hosts() {
        let mut allowed = config("http://model-fixture:8080/v1");
        allowed.test_upstream_hosts = vec!["model-fixture".into()];
        assert!(ModelGateway::new(allowed).is_ok());

        let mut other = config("http://other-service:8080/v1");
        other.test_upstream_hosts = vec!["model-fixture".into()];
        assert!(ModelGateway::new(other).is_err());

        let mut disabled = config("http://model-fixture:8080/v1");
        disabled.allow_loopback_http = false;
        disabled.test_upstream_hosts = vec!["model-fixture".into()];
        assert!(ModelGateway::new(disabled).is_err());
    }

    #[test]
    fn rejects_non_loopback_plain_http_and_unbounded_prompts() {
        let gateway = ModelGateway::new(config("http://example.com/v1"));
        assert!(gateway.is_err());
        let gateway = ModelGateway::new(config("http://127.0.0.1:9000/v1")).unwrap();
        let request = ModelCallRequest {
            role: ModelCallRole::Evaluation,
            principal_id: "operator",
            project_id: "evaluation",
            objective_id: "eval",
            scope_id: "eval",
            purpose: "evaluation",
            system_prompt: "",
            user_prompt: "prompt",
            max_output_tokens: 10,
            execution_metadata: crate::execution_policy::ModelCallExecutionMetadata::default(),
        };
        assert!(validate_request(&request).is_err());
        assert!(!gateway.config.credential.is_empty());
    }

    #[test]
    fn accepts_zero_timeout_as_no_total_request_deadline() {
        let mut unbounded = config("http://127.0.0.1:9000/v1");
        unbounded.timeout = Duration::ZERO;
        assert!(ModelGateway::new(unbounded).is_ok());

        let mut long = config("http://127.0.0.1:9000/v1");
        long.timeout = Duration::from_secs(24 * 60 * 60);
        assert!(ModelGateway::new(long).is_ok());
    }

    #[test]
    fn accepts_zero_output_as_model_native_default() {
        let request = ModelCallRequest {
            role: ModelCallRole::Evaluation,
            principal_id: "operator",
            project_id: "evaluation",
            objective_id: "eval",
            scope_id: "eval",
            purpose: "evaluation",
            system_prompt: "Return JSON.",
            user_prompt: "prompt",
            max_output_tokens: 0,
            execution_metadata: crate::execution_policy::ModelCallExecutionMetadata::default(),
        };
        assert!(validate_request(&request).is_ok());
    }

    #[test]
    fn estimates_cost_with_ceiling_arithmetic() {
        let gateway = ModelGateway::new(config("http://127.0.0.1:9000/v1")).unwrap();
        assert_eq!(estimate_cost(&gateway.config, 1_000_000, 0), 150_000);
        assert_eq!(estimate_cost(&gateway.config, 0, 1_000_000), 600_000);
        assert_eq!(estimate_cost(&gateway.config, 1, 1), 2);
    }

    fn structured_request<'a>(
        scope: &'a str,
        role: &'a str,
        action: &'a str,
        schema_sha256: &'a str,
        mode: StructuredResponseMode,
        capability: StructuredOutputCapability,
    ) -> StructuredModelCallRequest<'a> {
        StructuredModelCallRequest {
            call: ModelCallRequest {
                role: ModelCallRole::Evaluation,
                principal_id: "evaluator",
                project_id: "evaluation",
                objective_id: scope,
                scope_id: scope,
                purpose: "evaluation",
                system_prompt: "Return JSON.",
                user_prompt: "prompt",
                max_output_tokens: 100,
                execution_metadata: crate::execution_policy::ModelCallExecutionMetadata::default(),
            },
            role,
            action,
            schema_sha256,
            mode,
            capability,
        }
    }

    #[test]
    fn structured_capabilities_require_explicit_native_json_schema_support() {
        assert!(
            StructuredOutputCapability::JSON_OBJECT.supports(StructuredResponseMode::JsonObject)
        );
        assert!(
            !StructuredOutputCapability::JSON_OBJECT
                .supports(StructuredResponseMode::NativeJsonSchema)
        );
        assert!(
            StructuredOutputCapability::NATIVE_JSON_SCHEMA
                .supports(StructuredResponseMode::NativeJsonSchema)
        );
        assert!(
            !StructuredOutputCapability::UNSUPPORTED.supports(StructuredResponseMode::JsonObject)
        );
        let contract = crate::output_contracts::contract("lead", "route").unwrap();
        assert_eq!(
            structured_response_format(contract, StructuredResponseMode::JsonObject),
            json!({"type": "json_object"})
        );
        let native = structured_response_format(contract, StructuredResponseMode::NativeJsonSchema);
        assert_eq!(native["type"], "json_schema");
        assert_eq!(native["json_schema"]["name"], "factory_routing_decision_v1");
        assert_eq!(native["json_schema"]["strict"], true);
        assert_eq!(native["json_schema"]["schema"], contract.schema);
    }

    #[test]
    fn structured_request_digest_is_stable_and_bound_to_schema_and_mode() {
        let gateway = ModelGateway::new(config("http://127.0.0.1:9000/v1")).unwrap();
        let contract = crate::output_contracts::contract("lead", "route").unwrap();
        let first = structured_request(
            "digest-scope",
            contract.role,
            contract.action,
            &contract.schema_sha256,
            StructuredResponseMode::JsonObject,
            StructuredOutputCapability::JSON_OBJECT,
        );
        let second = structured_request(
            "digest-scope",
            contract.role,
            contract.action,
            &contract.schema_sha256,
            StructuredResponseMode::JsonObject,
            StructuredOutputCapability::JSON_OBJECT,
        );
        let digest = gateway.structured_request_sha256(&first);
        assert_eq!(digest.len(), 64);
        assert_eq!(digest, gateway.structured_request_sha256(&second));

        let native = structured_request(
            "digest-scope",
            contract.role,
            contract.action,
            &contract.schema_sha256,
            StructuredResponseMode::NativeJsonSchema,
            StructuredOutputCapability::NATIVE_JSON_SCHEMA,
        );
        assert_ne!(digest, gateway.structured_request_sha256(&native));

        let other_contract = crate::output_contracts::contract("triage", "assess").unwrap();
        let other = structured_request(
            "digest-scope",
            other_contract.role,
            other_contract.action,
            &other_contract.schema_sha256,
            StructuredResponseMode::JsonObject,
            StructuredOutputCapability::JSON_OBJECT,
        );
        assert_ne!(digest, gateway.structured_request_sha256(&other));
        assert!(!gateway.request_sha256(&first.call).is_empty());
        assert_ne!(gateway.request_sha256(&first.call), digest);

        let mut with_metadata = structured_request(
            "digest-scope",
            contract.role,
            contract.action,
            &contract.schema_sha256,
            StructuredResponseMode::JsonObject,
            StructuredOutputCapability::JSON_OBJECT,
        );
        with_metadata.call.execution_metadata.route_revision = 9;
        with_metadata.call.execution_metadata.schema_id = contract.schema_id.into();
        with_metadata.call.execution_metadata.schema_sha256 = contract.schema_sha256.clone();
        assert_ne!(
            gateway.request_sha256(&first.call),
            gateway.request_sha256(&with_metadata.call)
        );
        assert_ne!(digest, gateway.structured_request_sha256(&with_metadata));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use serde_json::Value;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    #[derive(Clone, Copy)]
    enum Behavior {
        Success,
        NoUsage,
        Empty,
        Truncated,
        Refusal,
        ProviderError,
        Oversized,
        Timeout,
        Reject,
    }

    #[derive(Clone)]
    struct Upstream {
        behavior: Behavior,
        calls: Arc<Mutex<usize>>,
    }

    async fn chat(
        axum::extract::State(state): axum::extract::State<Upstream>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        *state.calls.lock().await += 1;
        match state.behavior {
            Behavior::Success => axum::Json(json!({
                "choices":[{"message":{"content":"{\"ok\":true}"}}],
                "usage":{"prompt_tokens":12,"completion_tokens":7,"total_tokens":19,"cost_micros":11}
            }))
            .into_response(),
            Behavior::NoUsage => axum::Json(json!({
                "choices":[{"message":{"content":"{\"ok\":true}"}}]
            }))
            .into_response(),
            Behavior::Empty => axum::Json(json!({
                "choices":[{"message":{"content":""}}],
                "usage":{"prompt_tokens":12,"completion_tokens":0,"total_tokens":12}
            }))
            .into_response(),
            Behavior::Truncated => axum::Json(json!({
                "choices":[{
                    "message":{"content":"","reasoning_content":"reasoning budget exhausted","role":"assistant"},
                    "finish_reason":"length"
                }],
                "usage":{"prompt_tokens":12,"completion_tokens":100,"total_tokens":112}
            }))
            .into_response(),
            Behavior::Refusal => axum::Json(json!({
                "choices":[{
                    "message":{
                        "content":"",
                        "refusal":"I cannot help with that request.",
                        "role":"assistant"
                    },
                    "finish_reason":"length"
                }],
                "usage":{"prompt_tokens":12,"completion_tokens":100,"total_tokens":112}
            }))
            .into_response(),
            Behavior::ProviderError => axum::Json(json!({
                "error":{"message":"content policy refusal","type":"invalid_request_error"},
                "choices":[{
                    "message":{"content":"","role":"assistant"},
                    "finish_reason":"length"
                }],
                "usage":{"prompt_tokens":12,"completion_tokens":100,"total_tokens":112}
            }))
            .into_response(),
            Behavior::Oversized => axum::Json(json!({
                "choices":[{"message":{"content":"x".repeat(MAX_RESPONSE_BYTES + 1)}}],
                "usage":{"prompt_tokens":12,"completion_tokens":7,"total_tokens":19}
            }))
            .into_response(),
            Behavior::Timeout => {
                tokio::time::sleep(Duration::from_secs(2)).await;
                axum::Json(json!({"choices":[{"message":{"content":"late"}}]})).into_response()
            }
            Behavior::Reject => (
                axum::http::StatusCode::BAD_REQUEST,
                axum::Json(json!({"error":"invalid request"})),
            )
                .into_response(),
        }
    }

    async fn upstream(
        behavior: Behavior,
    ) -> (String, Arc<Mutex<usize>>, tokio::task::JoinHandle<()>) {
        use axum::{Router, routing::post};
        let calls = Arc::new(Mutex::new(0));
        let app = Router::new()
            .route("/chat/completions", post(chat))
            .with_state(Upstream {
                behavior,
                calls: calls.clone(),
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (url, calls, server)
    }

    fn gateway(url: &str, timeout_ms: u64) -> ModelGateway {
        ModelGateway::new(ModelGatewayConfig {
            base_url: url.into(),
            credential: "test-credential-1234567890".into(),
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            timeout: Duration::from_millis(timeout_ms),
            input_micros_per_million: 150_000,
            output_micros_per_million: 600_000,
            lead_policy: ModelCallPolicy {
                max_input_tokens: 128_000,
                max_output_tokens: 8_192,
                max_cost_micros: 300_000,
            },
            reviewer_policy: ModelCallPolicy {
                max_input_tokens: 400_000,
                max_output_tokens: 8_192,
                max_cost_micros: 1_000_000,
            },
            evaluation_policy: ModelCallPolicy {
                max_input_tokens: 200_000,
                max_output_tokens: 8_192,
                max_cost_micros: 2_000_000,
            },
            agent_policy: ModelCallPolicy {
                max_input_tokens: 200_000,
                max_output_tokens: 8_192,
                max_cost_micros: 2_000_000,
            },
            global_policy: ModelCallPolicy {
                max_input_tokens: 2_000_000,
                max_output_tokens: 100_000,
                max_cost_micros: 10_000_000,
            },
            allow_loopback_http: true,
            bound_role: None,
            test_upstream_hosts: Vec::new(),
        })
        .unwrap()
    }

    fn request<'a>(scope: &'a str, prompt: &'a str) -> ModelCallRequest<'a> {
        ModelCallRequest {
            role: ModelCallRole::Evaluation,
            principal_id: "evaluator",
            project_id: "evaluation",
            objective_id: scope,
            scope_id: scope,
            purpose: "evaluation",
            system_prompt: "Return JSON.",
            user_prompt: prompt,
            max_output_tokens: 100,
            execution_metadata: crate::execution_policy::ModelCallExecutionMetadata::default(),
        }
    }

    async fn database() -> (std::path::PathBuf, Database) {
        let path = std::env::temp_dir().join(format!(
            "factory-gateway-{}-{}.sqlite",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let database = Database::open(&path).await.unwrap();
        (path, database)
    }

    #[tokio::test]
    async fn success_settles_and_replays_without_a_second_upstream_call() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("gateway-success")
            .await
            .unwrap();
        let (url, calls, server) = upstream(Behavior::Success).await;
        let gateway = gateway(&url, 5_000);
        let first = gateway
            .call(&database, request("gateway-success", "prompt"))
            .await
            .unwrap();
        assert_eq!(first.content, "{\"ok\":true}");
        assert_eq!(first.total_tokens, 19);
        assert_eq!(*calls.lock().await, 1);
        let second = gateway
            .call(&database, request("gateway-success", "prompt"))
            .await
            .unwrap();
        assert_eq!(second.reservation_id, first.reservation_id);
        assert_eq!(*calls.lock().await, 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn missing_usage_marks_the_call_unknown_and_blocks_retry() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("gateway-unknown")
            .await
            .unwrap();
        let (url, calls, server) = upstream(Behavior::NoUsage).await;
        let gateway = gateway(&url, 5_000);
        assert!(
            gateway
                .call(&database, request("gateway-unknown", "prompt"))
                .await
                .is_err()
        );
        let records = database
            .model_calls_for_scope("gateway-unknown")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].state, "UNKNOWN");
        assert!(
            gateway
                .call(&database, request("gateway-unknown", "prompt"))
                .await
                .is_err()
        );
        assert_eq!(*calls.lock().await, 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn empty_and_oversized_content_never_settle_as_success() {
        for (scope, behavior) in [
            ("gateway-empty", Behavior::Empty),
            ("gateway-oversized", Behavior::Oversized),
        ] {
            let (path, database) = database().await;
            database
                .admit_test_subscription_dispatch(scope)
                .await
                .unwrap();
            let (url, _, server) = upstream(behavior).await;
            let gateway = gateway(&url, 5_000);
            let error = gateway
                .call(&database, request(scope, "prompt"))
                .await
                .expect_err("empty or oversized content never settles as success");
            assert!(
                !matches!(error, ModelGatewayError::Truncated(_)),
                "only an empty length stop is a truncation: {error:?}"
            );
            let records = database.model_calls_for_scope(scope).await.unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].state, "UNKNOWN");
            assert!(
                gateway
                    .call(&database, request(scope, "prompt"))
                    .await
                    .is_err()
            );
            database.close().await;
            let _ = std::fs::remove_file(path);
            server.abort();
        }
    }

    #[tokio::test]
    async fn truncated_output_is_typed_and_keeps_the_first_reservation_unknown() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("gateway-truncated")
            .await
            .unwrap();
        let (url, calls, server) = upstream(Behavior::Truncated).await;
        let gateway = gateway(&url, 5_000);
        let first = gateway
            .call(&database, request("gateway-truncated", "prompt"))
            .await;
        assert!(
            matches!(first, Err(ModelGatewayError::Truncated(_))),
            "empty length stop must be a typed truncation: {first:?}"
        );
        let records = database
            .model_calls_for_scope("gateway-truncated")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].state, "UNKNOWN");
        assert!(
            records[0].error.contains("finish_reason=length"),
            "the UNKNOWN settlement keeps the structural diagnostic: {}",
            records[0].error
        );
        assert_eq!(*calls.lock().await, 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn refusals_are_not_truncation_and_are_never_retried() {
        for (scope, behavior) in [
            ("gateway-refusal", Behavior::Refusal),
            ("gateway-provider-error", Behavior::ProviderError),
        ] {
            let (path, database) = database().await;
            database
                .admit_test_subscription_dispatch(scope)
                .await
                .unwrap();
            let (url, calls, server) = upstream(behavior).await;
            let gateway = gateway(&url, 5_000);
            let error = gateway
                .call(&database, request(scope, "prompt"))
                .await
                .expect_err("a refusal never settles as usable content");
            assert!(
                !matches!(error, ModelGatewayError::Truncated(_)),
                "{scope}: a refusal must not be classified as truncation: {error:?}"
            );
            assert!(
                matches!(
                    error,
                    ModelGatewayError::Database(crate::db::Error::Forbidden(_))
                ),
                "{scope}: the refusal stays an UNKNOWN settlement: {error:?}"
            );
            let records = database.model_calls_for_scope(scope).await.unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].state, "UNKNOWN");
            assert_eq!(*calls.lock().await, 1, "{scope}: no token-budget retry");
            database.close().await;
            let _ = std::fs::remove_file(path);
            server.abort();
        }
    }

    #[tokio::test]
    async fn timeout_is_ambiguous_and_never_retries_automatically() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("gateway-timeout")
            .await
            .unwrap();
        let (url, calls, server) = upstream(Behavior::Timeout).await;
        let gateway = gateway(&url, 100);
        assert!(matches!(
            gateway
                .call(&database, request("gateway-timeout", "prompt"))
                .await,
            Err(ModelGatewayError::Ambiguous(_))
        ));
        let records = database
            .model_calls_for_scope("gateway-timeout")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].state, "AMBIGUOUS");
        assert!(
            gateway
                .call(&database, request("gateway-timeout", "prompt"))
                .await
                .is_err()
        );
        assert_eq!(*calls.lock().await, 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn client_error_after_dispatch_is_ambiguous_not_released() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("gateway-rejected")
            .await
            .unwrap();
        let (url, _, server) = upstream(Behavior::Reject).await;
        let gateway = gateway(&url, 5_000);
        assert!(
            gateway
                .call(&database, request("gateway-rejected", "prompt"))
                .await
                .is_err()
        );
        let records = database
            .model_calls_for_scope("gateway-rejected")
            .await
            .unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].state, "AMBIGUOUS");
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[derive(Clone)]
    struct StructuredUpstream {
        content: Arc<String>,
        calls: Arc<Mutex<usize>>,
        bodies: Arc<Mutex<Vec<Value>>>,
    }

    async fn structured_upstream(
        content: &str,
    ) -> (
        String,
        Arc<Mutex<usize>>,
        Arc<Mutex<Vec<Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use axum::{Router, extract::State, routing::post};
        async fn chat(
            State(state): State<StructuredUpstream>,
            axum::Json(body): axum::Json<Value>,
        ) -> axum::response::Response {
            use axum::response::IntoResponse;
            *state.calls.lock().await += 1;
            state.bodies.lock().await.push(body);
            axum::Json(json!({
                "choices": [{"message": {"content": state.content.as_str()}}],
                "usage": {
                    "prompt_tokens": 12,
                    "completion_tokens": 7,
                    "total_tokens": 19,
                    "cost_micros": 11
                }
            }))
            .into_response()
        }
        let calls = Arc::new(Mutex::new(0));
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/chat/completions", post(chat))
            .with_state(StructuredUpstream {
                content: Arc::new(content.to_owned()),
                calls: calls.clone(),
                bodies: bodies.clone(),
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (url, calls, bodies, server)
    }

    fn routing_output() -> String {
        json!({
            "schema": crate::output_contracts::SCHEMA_ROUTING_DECISION,
            "campaignId": "campaign-1",
            "operationId": "operation-1",
            "nextRole": "triage",
            "task": "triage",
            "reason": "classification is not yet recorded",
            "escalateToOwner": false,
            "confidence": 100
        })
        .to_string()
    }

    fn routing_contract() -> &'static crate::output_contracts::OutputContract {
        crate::output_contracts::contract("lead", "route").unwrap()
    }

    fn structured_request<'a>(
        scope: &'a str,
        contract: &'static crate::output_contracts::OutputContract,
        mode: StructuredResponseMode,
        capability: StructuredOutputCapability,
    ) -> StructuredModelCallRequest<'a> {
        StructuredModelCallRequest::for_contract(
            request(scope, "prompt"),
            contract,
            mode,
            capability,
        )
    }

    #[tokio::test]
    async fn structured_json_object_call_uses_portable_format_and_revalidates() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("structured-json-object")
            .await
            .unwrap();
        let (url, calls, bodies, server) = structured_upstream(&routing_output()).await;
        let gateway = gateway(&url, 5_000);
        let contract = routing_contract();
        let result = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-json-object",
                    contract,
                    StructuredResponseMode::JsonObject,
                    StructuredOutputCapability::JSON_OBJECT,
                ),
            )
            .await
            .unwrap();
        assert_eq!(result.schema_id, contract.schema_id);
        assert_eq!(result.schema_sha256, contract.schema_sha256);
        assert_eq!(result.output["nextRole"], "triage");
        assert_eq!(*calls.lock().await, 1);
        let captured = bodies.lock().await.clone();
        assert_eq!(captured.len(), 1);
        assert_eq!(
            captured[0]["response_format"],
            json!({"type": "json_object"})
        );

        let replayed = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-json-object",
                    contract,
                    StructuredResponseMode::JsonObject,
                    StructuredOutputCapability::JSON_OBJECT,
                ),
            )
            .await
            .unwrap();
        assert_eq!(replayed.call.reservation_id, result.call.reservation_id);
        assert_eq!(replayed.output, result.output);
        assert_eq!(
            *calls.lock().await,
            1,
            "replay must not call upstream again"
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn structured_native_json_schema_is_used_only_with_verified_capability() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("structured-native")
            .await
            .unwrap();
        let (url, calls, bodies, server) = structured_upstream(&routing_output()).await;
        let gateway = gateway(&url, 5_000);
        let contract = routing_contract();
        let result = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-native",
                    contract,
                    StructuredResponseMode::NativeJsonSchema,
                    StructuredOutputCapability::NATIVE_JSON_SCHEMA,
                ),
            )
            .await
            .unwrap();
        assert_eq!(result.output["schema"], contract.schema_id);
        assert_eq!(*calls.lock().await, 1);
        let captured = bodies.lock().await.clone();
        assert_eq!(captured[0]["response_format"]["type"], "json_schema");
        assert_eq!(
            captured[0]["response_format"]["json_schema"]["schema"],
            contract.schema
        );
        assert_eq!(
            captured[0]["response_format"]["json_schema"]["strict"],
            true
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn structured_native_json_schema_is_rejected_without_capability() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("structured-native-rejected")
            .await
            .unwrap();
        let (url, calls, _bodies, server) = structured_upstream(&routing_output()).await;
        let gateway = gateway(&url, 5_000);
        let contract = routing_contract();
        let error = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-native-rejected",
                    contract,
                    StructuredResponseMode::NativeJsonSchema,
                    StructuredOutputCapability::JSON_OBJECT,
                ),
            )
            .await
            .expect_err("native json_schema requires explicit verified capability");
        assert_eq!(error.code(), "AGENT_MODEL_CAPABILITY_UNSUPPORTED");
        assert_eq!(*calls.lock().await, 0);
        assert!(
            database
                .model_calls_for_scope("structured-native-rejected")
                .await
                .unwrap()
                .is_empty()
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn structured_rejects_mismatched_schema_and_unknown_contract_before_dispatch() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("structured-digest")
            .await
            .unwrap();
        let (url, calls, _bodies, server) = structured_upstream(&routing_output()).await;
        let gateway = gateway(&url, 5_000);
        let contract = routing_contract();
        let bad_digest = "0".repeat(64);
        let error = gateway
            .call_structured(
                &database,
                StructuredModelCallRequest {
                    call: request("structured-digest", "prompt"),
                    role: contract.role,
                    action: contract.action,
                    schema_sha256: &bad_digest,
                    mode: StructuredResponseMode::JsonObject,
                    capability: StructuredOutputCapability::JSON_OBJECT,
                },
            )
            .await
            .expect_err("schema digest mismatch fails closed");
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        let error = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-digest",
                    contract,
                    StructuredResponseMode::JsonObject,
                    StructuredOutputCapability::UNSUPPORTED,
                ),
            )
            .await
            .expect_err("unsupported capability fails closed");
        assert_eq!(error.code(), "AGENT_MODEL_CAPABILITY_UNSUPPORTED");
        assert_eq!(*calls.lock().await, 0);
        assert!(
            database
                .model_calls_for_scope("structured-digest")
                .await
                .unwrap()
                .is_empty()
        );
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }

    #[tokio::test]
    async fn structured_invalid_output_fails_closed_even_on_replay() {
        let (path, database) = database().await;
        database
            .admit_test_subscription_dispatch("structured-invalid")
            .await
            .unwrap();
        let (url, calls, _bodies, server) = structured_upstream("{\"unexpected\":true}").await;
        let gateway = gateway(&url, 5_000);
        let contract = routing_contract();
        let error = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-invalid",
                    contract,
                    StructuredResponseMode::JsonObject,
                    StructuredOutputCapability::JSON_OBJECT,
                ),
            )
            .await
            .expect_err("schema-invalid model output fails closed");
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        assert!(matches!(error, StructuredModelCallError::OutputInvalid(_)));
        let error = gateway
            .call_structured(
                &database,
                structured_request(
                    "structured-invalid",
                    contract,
                    StructuredResponseMode::JsonObject,
                    StructuredOutputCapability::JSON_OBJECT,
                ),
            )
            .await
            .expect_err("replayed invalid output must still fail closed");
        assert_eq!(error.code(), "AGENT_OUTPUT_INVALID");
        assert_eq!(*calls.lock().await, 1);
        database.close().await;
        let _ = std::fs::remove_file(path);
        server.abort();
    }
}
