//! Provider seam for role agents.
//!
//! The runtime never lets a role agent call another agent. Each call receives
//! its exact effective provider/model route and returns one typed payload; Core
//! decodes and validates it. Deterministic tests use [`FakeAgentProvider`] with
//! a distinct model per role, so no paid inference runs in tests.

use std::time::Duration;

#[cfg(any(test, feature = "test-support"))]
use std::collections::BTreeMap;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Mutex;

use crate::agent_roles::AgentThinking;
use crate::db::ModelCallPolicy;
use crate::execution_policy::ModelCallExecutionMetadata;
use crate::model_gateway::{ModelCallRequest, ModelGateway, ModelGatewayConfig, ModelGatewayError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProviderRequest {
    pub role: String,
    pub session_id: String,
    pub principal_id: String,
    pub handoff_id: Option<String>,
    pub campaign_id: String,
    pub operation_id: String,
    pub project_id: String,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub thinking: AgentThinking,
    pub action: String,
    pub system_prompt: String,
    pub user_prompt: String,
    pub expected_schema: String,
    pub max_output_tokens: u32,
    pub role_definition_revision: u32,
    pub route_revision: u32,
    pub prompt_bundle_revision: String,
    pub prompt_bundle_sha256: String,
    pub skill_revisions: Vec<String>,
    pub skill_hashes: Vec<String>,
    pub schema_sha256: String,
    pub reviewer_mode: String,
    pub reviewer_specialization: String,
    pub execution_metadata: ModelCallExecutionMetadata,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProviderResponse {
    pub content: String,
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub latency_ms: u64,
    pub usage_known: bool,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum AgentProviderError {
    #[error("agent provider transport failed: {0}")]
    Transport(String),
    #[error("agent provider refused the route: {0}")]
    Refused(String),
    #[error("agent provider returned an unusable response: {0}")]
    InvalidResponse(String),
}

/// One bounded completion. Implementations must not retry, switch model or
/// widen the request.
pub trait AgentProvider {
    fn complete(
        &self,
        request: AgentProviderRequest,
    ) -> impl std::future::Future<Output = Result<AgentProviderResponse, AgentProviderError>> + Send;
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
struct FakeEntry {
    content: Result<String, AgentProviderError>,
}

/// Deterministic test provider keyed by `(provider, model)`. It records every
/// request so a test can assert the effective route used for each role.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct FakeAgentProvider {
    entries: Mutex<BTreeMap<(String, String), FakeEntry>>,
    calls: Mutex<Vec<AgentProviderRequest>>,
}

#[cfg(any(test, feature = "test-support"))]
impl FakeAgentProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn respond(mut self, provider: &str, model: &str, content: impl Into<String>) -> Self {
        self.entries.get_mut().expect("test mutex").insert(
            (provider.into(), model.into()),
            FakeEntry {
                content: Ok(content.into()),
            },
        );
        self
    }

    pub fn fail(mut self, provider: &str, model: &str, error: impl Into<String>) -> Self {
        self.entries.get_mut().expect("test mutex").insert(
            (provider.into(), model.into()),
            FakeEntry {
                content: Err(AgentProviderError::Transport(error.into())),
            },
        );
        self
    }

    pub fn calls(&self) -> Vec<AgentProviderRequest> {
        self.calls.lock().expect("test mutex").clone()
    }

    pub fn models_used(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .map(|call| call.model)
            .collect::<Vec<_>>()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AgentProvider for FakeAgentProvider {
    async fn complete(
        &self,
        request: AgentProviderRequest,
    ) -> Result<AgentProviderResponse, AgentProviderError> {
        self.calls.lock().expect("test mutex").push(request.clone());
        let entry = self
            .entries
            .lock()
            .expect("test mutex")
            .get(&(request.provider.clone(), request.model.clone()))
            .map(|entry| entry.content.clone())
            .unwrap_or_else(|| {
                Err(AgentProviderError::Refused(format!(
                    "no fixture for {}/{}",
                    request.provider, request.model
                )))
            });
        let content = entry?;
        Ok(AgentProviderResponse {
            content,
            provider: request.provider,
            model: request.model,
            input_tokens: 1,
            output_tokens: 1,
            cost_micros: 0,
            latency_ms: 0,
            usage_known: true,
        })
    }
}

/// Real adapter for one already-authorized per-role route. Credentials are
/// supplied by Core; the runtime never reads provider settings or environment
/// secrets. The call is recorded by the existing model-call ledger under the
/// `AGENT` role and the campaign id, and the effective route is recorded by the
/// caller in `role_usage`.
pub struct GatewayAgentProvider {
    gateway: ModelGateway,
    database: crate::db::Database,
}

#[derive(Clone)]
pub struct AgentGatewayMaterial {
    pub database: crate::db::Database,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub credential: String,
    pub input_micros_per_million: u64,
    pub output_micros_per_million: u64,
    pub policy: ModelCallPolicy,
    pub global_policy: ModelCallPolicy,
    pub timeout: Duration,
    pub allow_loopback_http: bool,
    pub test_upstream_hosts: Vec<String>,
}

impl std::fmt::Debug for AgentGatewayMaterial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AgentGatewayMaterial")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("credential", &"<redacted>")
            .finish()
    }
}

impl GatewayAgentProvider {
    pub fn new(material: AgentGatewayMaterial) -> Result<Self, AgentProviderError> {
        let config = ModelGatewayConfig {
            base_url: material.base_url,
            credential: material.credential,
            provider: material.provider,
            model: material.model,
            timeout: material.timeout,
            input_micros_per_million: material.input_micros_per_million,
            output_micros_per_million: material.output_micros_per_million,
            lead_policy: material.policy,
            reviewer_policy: material.policy,
            evaluation_policy: material.policy,
            agent_policy: material.policy,
            global_policy: material.global_policy,
            allow_loopback_http: material.allow_loopback_http,
            bound_role: Some(crate::db::ModelCallRole::Agent),
            test_upstream_hosts: material.test_upstream_hosts,
        };
        ModelGateway::new(config)
            .map(|gateway| Self {
                gateway,
                database: material.database,
            })
            .map_err(|error| AgentProviderError::Refused(error.to_string()))
    }
}

impl AgentProvider for GatewayAgentProvider {
    async fn complete(
        &self,
        request: AgentProviderRequest,
    ) -> Result<AgentProviderResponse, AgentProviderError> {
        let purpose = format!("agent:{}:{}", request.role, request.expected_schema);
        let purpose = purpose.chars().take(64).collect::<String>();
        let started = std::time::Instant::now();
        let result = self
            .gateway
            .call(
                &self.database,
                ModelCallRequest {
                    role: crate::db::ModelCallRole::Agent,
                    principal_id: &request.principal_id,
                    project_id: &request.project_id,
                    // Agent calls are funded by the Campaign inference
                    // requirement; the gateway identifies it by campaign id.
                    objective_id: &request.campaign_id,
                    scope_id: request
                        .handoff_id
                        .as_deref()
                        .unwrap_or(&request.operation_id),
                    purpose: &purpose,
                    system_prompt: &request.system_prompt,
                    user_prompt: &request.user_prompt,
                    max_output_tokens: u64::from(request.max_output_tokens),
                    execution_metadata: request.execution_metadata.clone(),
                },
            )
            .await;
        let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let result = result.map_err(map_gateway_error)?;
        Ok(AgentProviderResponse {
            content: result.content,
            provider: result.provider,
            model: result.model,
            input_tokens: result.input_tokens,
            output_tokens: result.output_tokens,
            cost_micros: result.cost_micros,
            latency_ms,
            usage_known: result.usage_known,
        })
    }
}

fn map_gateway_error(error: ModelGatewayError) -> AgentProviderError {
    match error {
        ModelGatewayError::Invalid(_) => AgentProviderError::Refused(error.to_string()),
        ModelGatewayError::Database(crate::db::Error::Forbidden(_))
        | ModelGatewayError::Database(crate::db::Error::Conflict(_)) => {
            AgentProviderError::Refused(error.to_string())
        }
        ModelGatewayError::Upstream(_)
        | ModelGatewayError::Ambiguous(_)
        | ModelGatewayError::Usage(_)
        | ModelGatewayError::Truncated(_) => AgentProviderError::Transport(error.to_string()),
        ModelGatewayError::Database(_) => AgentProviderError::Transport(error.to_string()),
    }
}

/// Core-owned multi-route provider for the per-role Campaign driver. Each call
/// selects the exact provider connection named by the frozen role route, loads
/// its credential through the existing provider-settings boundary and builds
/// one bounded gateway. There is no fallback and no silent model substitution.
pub struct ConfiguredAgentProvider {
    database: crate::db::Database,
    master_key: crate::provider_secrets::ProviderSecretKey,
    policy: ModelCallPolicy,
    global_policy: ModelCallPolicy,
    allow_loopback_http: bool,
    test_upstream_hosts: Vec<String>,
}

impl ConfiguredAgentProvider {
    pub fn new(
        database: crate::db::Database,
        master_key: crate::provider_secrets::ProviderSecretKey,
        policy: ModelCallPolicy,
        global_policy: ModelCallPolicy,
        allow_loopback_http: bool,
        test_upstream_hosts: Vec<String>,
    ) -> Self {
        Self {
            database,
            master_key,
            policy,
            global_policy,
            allow_loopback_http,
            test_upstream_hosts,
        }
    }

    async fn material(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<AgentGatewayMaterial, AgentProviderError> {
        let settings = self
            .database
            .provider_settings(provider)
            .await
            .map_err(|error| {
                AgentProviderError::Refused(format!(
                    "the role provider connection is unavailable: {error}"
                ))
            })?;
        if !settings.enabled {
            return Err(AgentProviderError::Refused(format!(
                "provider {provider} is disabled"
            )));
        }
        let adapter = crate::provider_adapter::ProviderAdapter::from_kind(&settings.kind)
            .ok_or_else(|| {
                AgentProviderError::Refused(format!(
                    "provider {provider} has an unsupported adapter"
                ))
            })?;
        if !adapter.supports_chat_completions() {
            return Err(AgentProviderError::Refused(format!(
                "provider {provider} does not support chat completions"
            )));
        }
        let credential = self
            .master_key
            .decrypt(&settings.credential_ciphertext, &settings.credential_nonce)
            .map_err(|_| {
                AgentProviderError::Refused(
                    "the role provider credential could not be decrypted".into(),
                )
            })
            .and_then(|bytes| {
                String::from_utf8(bytes).map_err(|_| {
                    AgentProviderError::Refused("the role provider credential is not UTF-8".into())
                })
            })?;
        crate::telemetry::register_secret(&credential);
        Ok(AgentGatewayMaterial {
            database: self.database.clone(),
            provider: provider.into(),
            model: model.into(),
            base_url: settings.base_url,
            credential,
            input_micros_per_million: settings.input_micros_per_million,
            output_micros_per_million: settings.output_micros_per_million,
            policy: self.policy,
            global_policy: self.global_policy,
            timeout: Duration::ZERO,
            allow_loopback_http: self.allow_loopback_http,
            test_upstream_hosts: self.test_upstream_hosts.clone(),
        })
    }

    /// Validate that the configured route has an enabled connection, a
    /// supported chat-completions adapter and a decryptable credential without
    /// making a model call. Runner availability uses this instead of trusting
    /// non-empty ciphertext columns.
    pub async fn validate_route(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<(), AgentProviderError> {
        self.material(provider, model).await.map(|_| ())
    }
}

impl AgentProvider for ConfiguredAgentProvider {
    async fn complete(
        &self,
        request: AgentProviderRequest,
    ) -> Result<AgentProviderResponse, AgentProviderError> {
        let material = self.material(&request.provider, &request.model).await?;
        let provider = GatewayAgentProvider::new(material)?;
        provider.complete(request).await
    }
}
