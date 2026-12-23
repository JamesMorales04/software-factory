//! Provider connection registry, model discovery and configuration validation.
//!
//! A provider connection is data: adapter id, display metadata, base URL,
//! configured models, pricing, funding metadata and catalog strategy. Core
//! validates routes against configured connections and the process-local model
//! discovery cache, never against a static provider/model allowlist.
//!
//! Built-in seed connections live only in [`defaults`]. Business logic,
//! adapters and policy never match provider or model names.
//!
//! Model discovery records three separate facts and never collapses them:
//!
//! - the connection's catalog strategy and its observed availability;
//! - the stored credential's presence (owned by provider settings) and, only
//!   when the provider explicitly rejects a credentialed request, a rejection
//!   signal from that request;
//! - successful inference, which Core does not perform or infer during
//!   discovery.
//!
//! A provider's inference base URL is not assumed to publish `GET /models`.
//! Each connection declares whether its catalog is at `{base_url}/models`, at a
//! configured sibling path, or unsupported. Core never invents model IDs: an
//! unavailable discovery contributes no routable models, and a previous
//! successful catalog is retained only as display provenance.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::provider_adapter::ProviderAdapter;

pub const MAX_DISCOVERED_MODELS: usize = 200;
pub const MAX_DISCOVERY_BODY_BYTES: usize = 512 * 1024;
pub const MODEL_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(10);

/// Provider token pricing in micros per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderPricing {
    pub input_micros_per_million: u64,
    pub output_micros_per_million: u64,
}

/// How the upstream account may charge extra usage outside the subscribed plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProviderExtraUsage {
    NotApplicable,
    OwnerControlled,
}

/// Funding classification declared by one provider connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderFundingMetadata {
    pub billable: bool,
    pub subscription: bool,
    pub extra_usage: ProviderExtraUsage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription_route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_base_url: Option<String>,
}

impl Default for ProviderFundingMetadata {
    fn default() -> Self {
        Self {
            billable: true,
            subscription: false,
            extra_usage: ProviderExtraUsage::NotApplicable,
            subscription_route: None,
            canonical_base_url: None,
        }
    }
}

impl ProviderFundingMetadata {
    /// Wallet-only subscription routing label used by funding status.
    pub fn subscription_route_label(&self) -> Option<&str> {
        if !self.subscription {
            return None;
        }
        self.subscription_route
            .as_deref()
            .filter(|label| !label.is_empty())
            .or(Some("SUBSCRIPTION_INCLUDED"))
    }
}

/// How Core locates a connection's model catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
pub enum ModelCatalogStrategy {
    /// `GET {base_url}/models`, the standard OpenAI-compatible catalog.
    ProviderBaseUrl,
    /// A sibling catalog path derived from the inference base URL.
    SiblingCatalog {
        #[serde(rename = "stripSuffix")]
        strip_suffix: String,
        #[serde(rename = "appendSuffix")]
        append_suffix: String,
        #[serde(rename = "requiresCredential")]
        requires_credential: bool,
    },
    /// The connection has no supported catalog transport.
    Unsupported,
}

impl Default for ModelCatalogStrategy {
    fn default() -> Self {
        Self::ProviderBaseUrl
    }
}

/// Provenance of a catalog observation, returned to Office.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ProviderCatalogSource {
    #[serde(rename = "MODELS_ENDPOINT")]
    ModelsEndpoint,
    #[serde(rename = "SIBLING_CATALOG_URL")]
    SiblingCatalogUrl,
    #[serde(rename = "UNSUPPORTED")]
    Unsupported,
}

/// One configured provider connection. Provider and model values are data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProviderConnection {
    pub id: String,
    pub adapter: String,
    pub display_name: String,
    pub base_url: String,
    pub default_model: String,
    #[serde(default)]
    pub models: Vec<String>,
    pub enabled: bool,
    #[serde(default)]
    pub is_default: bool,
    pub auth_mode: String,
    #[serde(default)]
    pub pricing: ProviderPricing,
    #[serde(default)]
    pub funding: ProviderFundingMetadata,
    #[serde(default)]
    pub catalog: ModelCatalogStrategy,
}

impl ProviderConnection {
    /// Build a connection from flat provider settings. Used by persistence and
    /// routing adapters that store settings in fixed columns; missing metadata
    /// falls back to the data defaults above, never to a provider name branch.
    #[allow(clippy::too_many_arguments)]
    pub fn configured(
        id: impl Into<String>,
        adapter: impl Into<String>,
        base_url: impl Into<String>,
        default_model: impl Into<String>,
        enabled: bool,
        is_default: bool,
        auth_mode: impl Into<String>,
        pricing: ProviderPricing,
    ) -> Self {
        Self {
            id: id.into(),
            adapter: adapter.into(),
            display_name: String::new(),
            base_url: base_url.into(),
            default_model: default_model.into(),
            models: Vec::new(),
            enabled,
            is_default,
            auth_mode: auth_mode.into(),
            pricing,
            funding: ProviderFundingMetadata::default(),
            catalog: ModelCatalogStrategy::default(),
        }
    }

    pub fn adapter(&self) -> Result<ProviderAdapter, ProviderRegistryError> {
        ProviderAdapter::from_adapter_id(&self.adapter).ok_or_else(|| {
            ProviderRegistryError::UnknownAdapter {
                provider: self.id.clone(),
                adapter: self.adapter.clone(),
            }
        })
    }

    pub fn validate(&self) -> Result<(), ProviderRegistryError> {
        validate_connection_id("id", &self.id)?;
        if ProviderAdapter::from_adapter_id(&self.adapter).is_none() {
            return Err(ProviderRegistryError::UnknownAdapter {
                provider: self.id.clone(),
                adapter: self.adapter.clone(),
            });
        }
        if !self.display_name.is_empty() {
            validate_connection_value("displayName", &self.display_name, 120)?;
        }
        validate_connection_value("baseUrl", &self.base_url, 512)?;
        if self.enabled && self.base_url.trim().is_empty() {
            return Err(ProviderRegistryError::InvalidConnection {
                provider: self.id.clone(),
                detail: "an enabled connection requires a base URL".into(),
            });
        }
        validate_model(&self.default_model).map_err(|detail| {
            ProviderRegistryError::InvalidConnection {
                provider: self.id.clone(),
                detail: format!("defaultModel is invalid: {detail}"),
            }
        })?;
        let mut seen = BTreeSet::new();
        for model in &self.models {
            validate_model(model).map_err(|detail| ProviderRegistryError::InvalidConnection {
                provider: self.id.clone(),
                detail: format!("model {model:?} is invalid: {detail}"),
            })?;
            if !seen.insert(model.as_str()) {
                return Err(ProviderRegistryError::InvalidConnection {
                    provider: self.id.clone(),
                    detail: format!("model {model:?} is duplicated"),
                });
            }
        }
        if !self.auth_mode.trim().is_empty() {
            validate_connection_value("authMode", &self.auth_mode, 64)?;
        }
        if !self.funding.billable && !self.funding.subscription {
            return Err(ProviderRegistryError::InvalidConnection {
                provider: self.id.clone(),
                detail: "funding metadata must declare billable or subscription".into(),
            });
        }
        if let Some(route) = &self.funding.subscription_route {
            validate_connection_value("funding.subscriptionRoute", route, 120)?;
        }
        if self.funding.subscription_route.is_some() && !self.funding.subscription {
            return Err(ProviderRegistryError::InvalidConnection {
                provider: self.id.clone(),
                detail: "a subscription routing label requires subscription funding".into(),
            });
        }
        if let Some(canonical) = &self.funding.canonical_base_url {
            validate_connection_value("funding.canonicalBaseUrl", canonical, 512)?;
        }
        match &self.catalog {
            ModelCatalogStrategy::ProviderBaseUrl | ModelCatalogStrategy::Unsupported => {}
            ModelCatalogStrategy::SiblingCatalog {
                strip_suffix,
                append_suffix,
                ..
            } => {
                if strip_suffix.is_empty()
                    || append_suffix.is_empty()
                    || strip_suffix.chars().any(char::is_whitespace)
                    || append_suffix.chars().any(char::is_whitespace)
                    || strip_suffix.len() > 200
                    || append_suffix.len() > 200
                {
                    return Err(ProviderRegistryError::InvalidConnection {
                        provider: self.id.clone(),
                        detail: "catalog sibling suffixes must be bounded non-whitespace paths"
                            .into(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// A validated collection of provider connections. Old callers must move to
/// this registry or the configured settings; there is no legacy provider list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderRegistry {
    connections: Vec<ProviderConnection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProviderRegistryError {
    #[error("provider connection field {field} is invalid: {detail}")]
    InvalidField { field: &'static str, detail: String },
    #[error("provider connection {provider:?} is invalid: {detail}")]
    InvalidConnection { provider: String, detail: String },
    #[error("duplicate provider connection {0:?}")]
    DuplicateConnection(String),
    #[error("provider connection {provider:?} references unknown adapter {adapter:?}")]
    UnknownAdapter { provider: String, adapter: String },
    #[error("at most one provider connection may be the default")]
    MultipleDefaults,
    #[error("unknown provider connection {0:?}")]
    UnknownProvider(String),
    #[error("provider connection {0:?} is disabled")]
    ProviderDisabled(String),
    #[error("provider {provider:?} does not provide model {model:?}")]
    ModelUnavailable { provider: String, model: String },
    #[error("provider route {provider}/{model} is invalid: {detail}")]
    InvalidRoute {
        provider: String,
        model: String,
        detail: String,
    },
}

impl ProviderRegistry {
    pub fn new(connections: Vec<ProviderConnection>) -> Result<Self, ProviderRegistryError> {
        let mut ids = BTreeSet::new();
        let mut default_count = 0usize;
        for connection in &connections {
            connection.validate()?;
            if !ids.insert(connection.id.as_str()) {
                return Err(ProviderRegistryError::DuplicateConnection(
                    connection.id.clone(),
                ));
            }
            if connection.is_default {
                default_count += 1;
            }
        }
        if default_count > 1 {
            return Err(ProviderRegistryError::MultipleDefaults);
        }
        Ok(Self { connections })
    }

    pub fn from_defaults() -> Result<Self, ProviderRegistryError> {
        Self::new(defaults::connections())
    }

    pub fn connections(&self) -> &[ProviderConnection] {
        &self.connections
    }

    pub fn connection(&self, id: &str) -> Option<&ProviderConnection> {
        self.connections.iter().find(|entry| entry.id == id)
    }

    pub fn default_connection(&self) -> Option<&ProviderConnection> {
        self.connections.iter().find(|entry| entry.is_default)
    }

    pub fn require(&self, id: &str) -> Result<&ProviderConnection, ProviderRegistryError> {
        self.connection(id)
            .ok_or_else(|| ProviderRegistryError::UnknownProvider(id.to_owned()))
    }

    pub fn adapter_for(&self, id: &str) -> Result<ProviderAdapter, ProviderRegistryError> {
        self.require(id)?.adapter()
    }

    pub fn require_enabled(&self, id: &str) -> Result<&ProviderConnection, ProviderRegistryError> {
        let connection = self.require(id)?;
        if !connection.enabled {
            return Err(ProviderRegistryError::ProviderDisabled(id.to_owned()));
        }
        Ok(connection)
    }

    /// Models substantiated by configuration and current discovery, preserving
    /// first-seen order. A failed or absent discovery contributes no models.
    pub fn available_models(
        &self,
        id: &str,
        discovery: Option<&ProviderModelCache>,
    ) -> Result<Vec<String>, ProviderRegistryError> {
        let connection = self.require(id)?;
        let mut models = Vec::new();
        let mut push = |model: &str| {
            if !model.is_empty() && !models.iter().any(|seen: &String| seen == model) {
                models.push(model.to_owned());
            }
        };
        push(&connection.default_model);
        for model in &connection.models {
            push(model);
        }
        if let Some(cache) = discovery {
            for model in cache.models(id) {
                push(model);
            }
        }
        Ok(models)
    }

    pub fn model_available(
        &self,
        id: &str,
        model: &str,
        discovery: Option<&ProviderModelCache>,
    ) -> Result<bool, ProviderRegistryError> {
        validate_route_shape(id, model).map_err(|detail| ProviderRegistryError::InvalidRoute {
            provider: id.to_owned(),
            model: model.to_owned(),
            detail,
        })?;
        Ok(self
            .available_models(id, discovery)?
            .iter()
            .any(|candidate| candidate == model))
    }

    /// Validate that a connection exists, is enabled and advertises the model.
    /// Unknown providers, disabled connections and unsubstantiated models fail
    /// closed.
    pub fn validate_route(
        &self,
        id: &str,
        model: &str,
        discovery: Option<&ProviderModelCache>,
    ) -> Result<&ProviderConnection, ProviderRegistryError> {
        validate_route_shape(id, model).map_err(|detail| ProviderRegistryError::InvalidRoute {
            provider: id.to_owned(),
            model: model.to_owned(),
            detail,
        })?;
        let connection = self.require_enabled(id)?;
        if !self.model_available(id, model, discovery)? {
            return Err(ProviderRegistryError::ModelUnavailable {
                provider: id.to_owned(),
                model: model.to_owned(),
            });
        }
        Ok(connection)
    }

    pub fn canonical_subscription_base_url(&self, id: &str) -> Option<&str> {
        self.connection(id)
            .and_then(|connection| connection.funding.canonical_base_url.as_deref())
    }

    pub fn is_canonical_subscription_base_url(&self, id: &str, base_url: &str) -> bool {
        self.canonical_subscription_base_url(id)
            .is_some_and(|expected| {
                base_url.trim_end_matches('/') == expected.trim_end_matches('/')
            })
    }
}

fn validate_route_shape(provider: &str, model: &str) -> Result<(), String> {
    if provider.is_empty()
        || provider.len() > 128
        || provider.trim() != provider
        || provider.chars().any(char::is_whitespace)
        || provider.chars().any(char::is_control)
    {
        return Err("provider must be a bounded non-whitespace identifier".into());
    }
    validate_model(model)
}

fn validate_connection_id(field: &'static str, value: &str) -> Result<(), ProviderRegistryError> {
    if value.is_empty()
        || value.len() > 128
        || value.trim() != value
        || value.chars().any(char::is_whitespace)
        || value.chars().any(char::is_control)
    {
        return Err(ProviderRegistryError::InvalidField {
            field,
            detail: "must be a bounded non-whitespace identifier".into(),
        });
    }
    Ok(())
}

fn validate_connection_value(
    field: &'static str,
    value: &str,
    max: usize,
) -> Result<(), ProviderRegistryError> {
    if value.len() > max || value.chars().any(char::is_control) {
        return Err(ProviderRegistryError::InvalidField {
            field,
            detail: format!("must be at most {max} characters and contain no control characters"),
        });
    }
    Ok(())
}

/// Built-in seed connections and their display metadata. Provider/model names
/// are permitted only in this defaults module, fixtures and tests.
pub mod defaults {
    use super::*;
    use crate::provider_adapter::{
        CODEX_APP_SERVER_ADAPTER_ID, OPENAI_CHAT_COMPLETIONS_ADAPTER_ID,
    };

    /// Deployment availability signal for the native adapter review transport.
    pub const NATIVE_REVIEW_ENV: &str = "FACTORY_ENABLE_CODEX_REVIEW";

    pub fn native_review_enabled() -> bool {
        std::env::var(NATIVE_REVIEW_ENV).as_deref() == Ok("1")
    }

    struct Seed {
        connection: ProviderConnection,
        chatgpt_oauth: &'static str,
        status: &'static str,
        note: &'static str,
    }

    fn seeds() -> Vec<Seed> {
        let chat_adapter = OPENAI_CHAT_COMPLETIONS_ADAPTER_ID;
        let native_adapter = CODEX_APP_SERVER_ADAPTER_ID;
        vec![
            Seed {
                connection: ProviderConnection {
                    id: "opencode-go".into(),
                    adapter: chat_adapter.into(),
                    display_name: "OpenCode Go".into(),
                    base_url: "https://opencode.ai/inference/go/openai/v1".into(),
                    default_model: "deepseek-v4.1-flash".into(),
                    models: vec!["deepseek-v4.1-flash".into()],
                    enabled: true,
                    is_default: false,
                    auth_mode: "api_key".into(),
                    pricing: ProviderPricing::default(),
                    funding: ProviderFundingMetadata {
                        billable: false,
                        subscription: true,
                        extra_usage: ProviderExtraUsage::OwnerControlled,
                        subscription_route: Some("GO_SUBSCRIPTION_INCLUDED".into()),
                        canonical_base_url: Some(
                            "https://opencode.ai/inference/go/openai/v1".into(),
                        ),
                    },
                    catalog: ModelCatalogStrategy::SiblingCatalog {
                        strip_suffix: "/openai/v1".into(),
                        append_suffix: "/v1/models".into(),
                        requires_credential: false,
                    },
                },
                chatgpt_oauth: "NOT_APPLICABLE",
                status: "SUPPORTED_TRUSTED_LOCAL",
                note: "OpenAI-compatible inference under /openai/v1; the model catalog is published at the sibling /v1/models path.",
            },
            Seed {
                connection: ProviderConnection {
                    id: "opencode".into(),
                    adapter: chat_adapter.into(),
                    display_name: "OpenCode".into(),
                    base_url: String::new(),
                    default_model: "deepseek-v4.1-flash".into(),
                    models: vec!["deepseek-v4.1-flash".into()],
                    enabled: false,
                    is_default: false,
                    auth_mode: "api_key".into(),
                    pricing: ProviderPricing::default(),
                    funding: ProviderFundingMetadata::default(),
                    catalog: ModelCatalogStrategy::ProviderBaseUrl,
                },
                chatgpt_oauth: "NOT_APPLICABLE",
                status: "NOT_PRECONFIGURED",
                note: "Distinct operator-supplied OpenAI-compatible chat-completions connection. This build preselects no URL.",
            },
            Seed {
                connection: ProviderConnection {
                    id: "codex".into(),
                    adapter: native_adapter.into(),
                    display_name: "Codex App Server".into(),
                    base_url: "https://api.openai.com/v1".into(),
                    default_model: "gpt-6-luna".into(),
                    models: vec!["gpt-6-luna".into()],
                    enabled: true,
                    is_default: false,
                    auth_mode: "api_key".into(),
                    pricing: ProviderPricing::default(),
                    funding: ProviderFundingMetadata {
                        billable: true,
                        subscription: false,
                        extra_usage: ProviderExtraUsage::NotApplicable,
                        subscription_route: None,
                        canonical_base_url: None,
                    },
                    catalog: ModelCatalogStrategy::Unsupported,
                },
                chatgpt_oauth: "BLOCKED",
                status: "DETERMINISTIC_ONLY",
                note: "API-key transport only. Native ChatGPT OAuth is blocked by the credential boundary.",
            },
        ]
    }

    pub fn connections() -> Vec<ProviderConnection> {
        seeds().into_iter().map(|seed| seed.connection).collect()
    }

    pub fn catalog_entries() -> Vec<ProviderCatalogEntry> {
        seeds()
            .into_iter()
            .map(|seed| {
                let connection = seed.connection;
                ProviderCatalogEntry {
                    provider: connection.id,
                    adapter: connection.adapter,
                    display_name: connection.display_name,
                    default_model: connection.default_model,
                    default_base_url: connection.base_url,
                    auth_modes: vec![connection.auth_mode],
                    chatgpt_oauth: seed.chatgpt_oauth.into(),
                    status: seed.status.into(),
                    note: seed.note.into(),
                    catalog: connection.catalog,
                    models: connection.models,
                    pricing: connection.pricing,
                    funding: connection.funding,
                }
            })
            .collect()
    }
}

/// Catalog/display projection of one connection for Office and provider APIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCatalogEntry {
    pub provider: String,
    pub adapter: String,
    pub display_name: String,
    pub default_model: String,
    pub default_base_url: String,
    pub auth_modes: Vec<String>,
    pub chatgpt_oauth: String,
    pub status: String,
    pub note: String,
    pub catalog: ModelCatalogStrategy,
    pub models: Vec<String>,
    pub pricing: ProviderPricing,
    pub funding: ProviderFundingMetadata,
}

pub fn catalog_entries() -> Vec<ProviderCatalogEntry> {
    defaults::catalog_entries()
}

/// A resolved catalog request. `requires_credential` is false for a public
/// provider-specific catalog; it is true for a generic OpenAI-compatible
/// endpoint, which Core calls with the stored credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCatalogEndpoint {
    pub url: String,
    pub source: ProviderCatalogSource,
    pub requires_credential: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CatalogEndpointError {
    #[error("unknown provider connection")]
    UnknownProvider,
    #[error("provider connection has no implemented adapter")]
    UnknownAdapter,
    #[error("{0}")]
    Unsupported(String),
    #[error("model catalog base URL does not match the configured strategy")]
    UnexpectedBaseUrl,
}

/// Resolve the catalog URL for one configured connection without performing
/// I/O. The strategy is data on the connection; there is no provider-name
/// branch. A mismatched or unsupported strategy fails closed.
pub fn catalog_endpoint_for(
    connection: &ProviderConnection,
    base_url: &str,
) -> Result<ModelCatalogEndpoint, CatalogEndpointError> {
    connection
        .adapter()
        .map_err(|_| CatalogEndpointError::UnknownAdapter)?;
    let base_url = base_url.trim_end_matches('/');
    match &connection.catalog {
        ModelCatalogStrategy::ProviderBaseUrl => {
            if base_url.is_empty() {
                return Err(CatalogEndpointError::UnexpectedBaseUrl);
            }
            Ok(ModelCatalogEndpoint {
                url: format!("{base_url}/models"),
                source: ProviderCatalogSource::ModelsEndpoint,
                requires_credential: true,
            })
        }
        ModelCatalogStrategy::SiblingCatalog {
            strip_suffix,
            append_suffix,
            requires_credential,
        } => {
            let prefix = base_url
                .strip_suffix(strip_suffix.as_str())
                .ok_or(CatalogEndpointError::UnexpectedBaseUrl)?;
            Ok(ModelCatalogEndpoint {
                url: format!("{prefix}{append_suffix}"),
                source: ProviderCatalogSource::SiblingCatalogUrl,
                requires_credential: *requires_credential,
            })
        }
        ModelCatalogStrategy::Unsupported => Err(CatalogEndpointError::Unsupported(
            "the configured connection declares no model catalog".into(),
        )),
    }
}

/// Test-only upstream exception. It is limited to loopback or explicitly
/// listed fixture hosts and is never satisfied by an arbitrary HTTPS URL.
pub fn is_test_upstream_url(value: &str) -> bool {
    if std::env::var("FACTORY_ALLOW_TEST_UPSTREAM").ok().as_deref() != Some("1") {
        return false;
    }
    is_test_upstream_url_for_hosts(
        value,
        &parse_test_upstream_hosts(std::env::var("FACTORY_TEST_UPSTREAM_HOSTS").ok().as_deref()),
    )
}

/// Pure host check used by `is_test_upstream_url`; plain HTTP only.
fn is_test_upstream_url_for_hosts(value: &str, hosts: &[String]) -> bool {
    let Ok(url) = reqwest::Url::parse(value) else {
        return false;
    };
    if url.scheme() != "http" {
        return false;
    }
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1")
        || hosts.iter().any(|entry| entry == &host)
}

/// Resolve a catalog endpoint for a built-in default connection.
pub fn catalog_endpoint(
    provider: &str,
    base_url: &str,
) -> Result<ModelCatalogEndpoint, CatalogEndpointError> {
    let registry =
        ProviderRegistry::from_defaults().map_err(|_| CatalogEndpointError::UnknownProvider)?;
    let connection = registry
        .connection(provider)
        .ok_or(CatalogEndpointError::UnknownProvider)?;
    catalog_endpoint_for(connection, base_url)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProviderDiscoveryStatus {
    Available,
    /// The provider answered but publishes no catalog at the requested URL.
    /// This says nothing about credential validity.
    EndpointUnsupported,
    /// The credentialed catalog request was explicitly rejected.
    CredentialRejected,
    /// Transport, timeout or provider-server failure.
    Unreachable,
    /// The provider answered with a malformed or oversized body.
    InvalidResponse,
    /// No catalog transport exists for this connection.
    Unsupported,
}

impl ProviderDiscoveryStatus {
    pub fn is_available(self) -> bool {
        matches!(self, Self::Available)
    }
}

/// What a catalog request observed about the credential. Only an explicit
/// rejection by a request that carried the credential sets `Rejected`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProviderCredentialSignal {
    NotObserved,
    /// A catalog requires a credential but none was usable locally.
    NotProvided,
    Rejected,
}

/// A previously successful catalog observation. It is display provenance only:
/// [`ProviderModelCache::models`] never returns it as routable while the current
/// observation is unavailable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCatalogSnapshot {
    pub source: ProviderCatalogSource,
    pub models: Vec<String>,
    pub observed_at: String,
}

/// One truthful discovery outcome for a provider connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelCatalogEntry {
    pub provider: String,
    pub status: ProviderDiscoveryStatus,
    pub source: ProviderCatalogSource,
    pub catalog_url: Option<String>,
    pub models: Vec<String>,
    pub detail: String,
    pub discovered_at: String,
    pub credential_signal: ProviderCredentialSignal,
    /// Last successful catalog in this Core process, kept for display when the
    /// current refresh fails. It never substantiates routing.
    pub last_known: Option<ProviderCatalogSnapshot>,
}

/// Process-local model catalog cache. It is a cache, never authority: a model
/// is routable only while the provider connection is enabled, credentialed and
/// the current discovery is available. Core does not persist discovery across
/// restarts.
#[derive(Debug, Clone, Default)]
pub struct ProviderModelCache {
    entries: BTreeMap<String, ProviderModelCatalogEntry>,
}

impl ProviderModelCache {
    pub fn record(&mut self, mut entry: ProviderModelCatalogEntry) {
        if !entry.status.is_available() {
            entry.last_known = self
                .entries
                .get(&entry.provider)
                .and_then(ProviderModelCatalogEntry::last_known_snapshot);
        }
        self.entries.insert(entry.provider.clone(), entry);
    }

    pub fn entry(&self, provider: &str) -> Option<&ProviderModelCatalogEntry> {
        self.entries.get(provider)
    }

    /// Only an available catalog substantiates model IDs. A failed refresh fails
    /// closed even when `last_known` preserves earlier provenance.
    pub fn models(&self, provider: &str) -> &[String] {
        match self.entries.get(provider) {
            Some(entry) if entry.status.is_available() => &entry.models,
            _ => &[],
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &ProviderModelCatalogEntry> {
        self.entries.values()
    }
}

impl ProviderModelCatalogEntry {
    fn last_known_snapshot(&self) -> Option<ProviderCatalogSnapshot> {
        if self.status.is_available() {
            Some(ProviderCatalogSnapshot {
                source: self.source,
                models: self.models.clone(),
                observed_at: self.discovered_at.clone(),
            })
        } else {
            self.last_known.clone()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn failure(
        provider: &str,
        status: ProviderDiscoveryStatus,
        source: ProviderCatalogSource,
        catalog_url: Option<String>,
        detail: String,
        credential_signal: ProviderCredentialSignal,
        discovered_at: String,
    ) -> Self {
        Self {
            provider: provider.to_owned(),
            status,
            source,
            catalog_url,
            models: Vec::new(),
            detail: bounded_detail(&detail),
            discovered_at,
            credential_signal,
            last_known: None,
        }
    }
}

/// Read one provider model catalog.
///
/// The request is bounded by [`MODEL_DISCOVERY_TIMEOUT`] and
/// [`MAX_DISCOVERY_BODY_BYTES`], never follows redirects and never includes the
/// credential in the returned value or detail. A provider-specific public
/// catalog is fetched without sending the credential; the generic
/// `{base_url}/models` endpoint is fetched with it.
pub async fn discover_models(
    connection: &ProviderConnection,
    base_url: &str,
    credential: &str,
    allow_loopback_http: bool,
    test_hosts: Vec<String>,
    discovered_at: String,
) -> ProviderModelCatalogEntry {
    let provider = connection.id.as_str();
    if connection.adapter().is_err() {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::Unsupported,
            ProviderCatalogSource::Unsupported,
            None,
            format!(
                "provider adapter {} has no implemented transport",
                connection.adapter
            ),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    let endpoint = match catalog_endpoint_for(connection, base_url) {
        Ok(endpoint) => endpoint,
        Err(CatalogEndpointError::Unsupported(detail)) => {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::Unsupported,
                ProviderCatalogSource::Unsupported,
                None,
                detail,
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
        Err(error) => {
            let source = match &connection.catalog {
                ModelCatalogStrategy::SiblingCatalog { .. } => {
                    ProviderCatalogSource::SiblingCatalogUrl
                }
                ModelCatalogStrategy::ProviderBaseUrl => ProviderCatalogSource::ModelsEndpoint,
                ModelCatalogStrategy::Unsupported => ProviderCatalogSource::Unsupported,
            };
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::Unreachable,
                source,
                None,
                error.to_string(),
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
    };
    if let Err(error) = validate_base_url(&endpoint.url, allow_loopback_http, &test_hosts) {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::Unreachable,
            endpoint.source,
            Some(endpoint.url),
            format!("provider catalog URL is not usable: {error}"),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    if endpoint.requires_credential && credential.len() < 16 {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::Unreachable,
            endpoint.source,
            Some(endpoint.url),
            "a stored provider credential is required to read this catalog".into(),
            ProviderCredentialSignal::NotProvided,
            discovered_at,
        );
    }
    let client = match reqwest::Client::builder()
        .timeout(MODEL_DISCOVERY_TIMEOUT)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::Unreachable,
                endpoint.source,
                Some(endpoint.url),
                "model discovery HTTP client is unavailable".into(),
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
    };
    let mut request = client.get(&endpoint.url);
    if endpoint.requires_credential {
        request = request.bearer_auth(credential);
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::Unreachable,
                endpoint.source,
                Some(endpoint.url),
                format!("model discovery request failed: {error}"),
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
    };
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        if endpoint.requires_credential {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::CredentialRejected,
                endpoint.source,
                Some(endpoint.url),
                format!(
                    "provider rejected the model catalog request (HTTP {status}); this is a credential or permission signal for the catalog endpoint, not proof about inference"
                ),
                ProviderCredentialSignal::Rejected,
                discovered_at,
            );
        }
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::Unreachable,
            endpoint.source,
            Some(endpoint.url),
            format!(
                "public model catalog requires authorization (HTTP {status}); Core did not send the provider credential"
            ),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
    {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::EndpointUnsupported,
            endpoint.source,
            Some(endpoint.url),
            format!(
                "provider does not expose a model catalog at the configured catalog URL (HTTP {status}); the endpoint is absent and this response does not evaluate the credential"
            ),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    if !status.is_success() {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::Unreachable,
            endpoint.source,
            Some(endpoint.url),
            format!("provider model catalog is unavailable (HTTP {status})"),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    let (body, truncated) = match read_bounded_body(response, MAX_DISCOVERY_BODY_BYTES).await {
        Ok(value) => value,
        Err(_) => {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::InvalidResponse,
                endpoint.source,
                Some(endpoint.url),
                "provider model catalog body could not be read".into(),
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
    };
    if truncated {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::InvalidResponse,
            endpoint.source,
            Some(endpoint.url),
            "provider model catalog exceeded its bounded body limit".into(),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    }
    let value: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return ProviderModelCatalogEntry::failure(
                provider,
                ProviderDiscoveryStatus::InvalidResponse,
                endpoint.source,
                Some(endpoint.url),
                "provider model catalog is not valid JSON".into(),
                ProviderCredentialSignal::NotObserved,
                discovered_at,
            );
        }
    };
    let Some(items) = value.get("data").and_then(serde_json::Value::as_array) else {
        return ProviderModelCatalogEntry::failure(
            provider,
            ProviderDiscoveryStatus::InvalidResponse,
            endpoint.source,
            Some(endpoint.url),
            "provider model catalog has no data array".into(),
            ProviderCredentialSignal::NotObserved,
            discovered_at,
        );
    };
    let mut models = Vec::new();
    for item in items {
        let Some(model) = item.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if validate_model(model).is_err() {
            continue;
        }
        if !models.iter().any(|seen: &String| seen == model) {
            models.push(model.to_owned());
        }
        if models.len() == MAX_DISCOVERED_MODELS {
            break;
        }
    }
    ProviderModelCatalogEntry {
        provider: provider.to_owned(),
        status: ProviderDiscoveryStatus::Available,
        source: endpoint.source,
        catalog_url: Some(endpoint.url),
        detail: if models.is_empty() {
            "provider returned an empty model catalog".into()
        } else {
            format!("{} model(s) discovered", models.len())
        },
        models,
        discovered_at,
        credential_signal: ProviderCredentialSignal::NotObserved,
        last_known: None,
    }
}

fn bounded_detail(value: &str) -> String {
    value.chars().take(300).collect()
}

async fn read_bounded_body(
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

pub fn validate_model(model: &str) -> Result<(), String> {
    if model.trim().is_empty()
        || model.len() > 128
        || model.trim() != model
        || model.chars().any(char::is_whitespace)
        || model.chars().any(char::is_control)
    {
        return Err("model must be a bounded non-whitespace value".into());
    }
    Ok(())
}

/// Parse the explicit test-only plain-HTTP host allowlist. The caller must have
/// checked `FACTORY_ALLOW_TEST_UPSTREAM=1`; an unset or malformed entry is
/// ignored rather than widening the allowlist.
pub fn parse_test_upstream_hosts(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|host| {
            !host.is_empty()
                && host.len() <= 253
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
        })
        .map(str::to_ascii_lowercase)
        .collect()
}

pub fn test_upstream_host_allowed(
    host: Option<&str>,
    allow_test_http: bool,
    test_hosts: &[String],
) -> bool {
    if !allow_test_http {
        return false;
    }
    let Some(host) = host else {
        return false;
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
        || test_hosts.iter().any(|allowed| allowed == &host)
}

pub fn validate_base_url(
    base_url: &str,
    allow_test_http: bool,
    test_hosts: &[String],
) -> Result<(), String> {
    let url = reqwest::Url::parse(base_url).map_err(|_| "base URL is invalid")?;
    if url.username() != ""
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none()
    {
        return Err("base URL must be a clean HTTP(S) origin with an optional path".into());
    }
    match url.scheme() {
        "https" => {}
        "http" if test_upstream_host_allowed(url.host_str(), allow_test_http, test_hosts) => {}
        _ => return Err("base URL must use HTTPS".into()),
    }
    if base_url.len() > 512 {
        return Err("base URL is too long".into());
    }
    Ok(())
}

pub fn validate_credential(credential: &str) -> Result<(), String> {
    if credential.len() < 16 || credential.len() > 16 * 1024 || credential.contains('\0') {
        return Err("credential must be between 16 bytes and 16 KiB".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom_connection() -> ProviderConnection {
        ProviderConnection {
            id: "acme-local".into(),
            adapter: "openai-chat-completions".into(),
            display_name: "Acme Local".into(),
            base_url: "http://127.0.0.1:9999/v1".into(),
            default_model: "acme-model-1".into(),
            models: vec!["acme-model-1".into()],
            enabled: true,
            is_default: false,
            auth_mode: "api_key".into(),
            pricing: ProviderPricing {
                input_micros_per_million: 100,
                output_micros_per_million: 200,
            },
            funding: ProviderFundingMetadata::default(),
            catalog: ModelCatalogStrategy::ProviderBaseUrl,
        }
    }

    fn default_connection(id: &str) -> ProviderConnection {
        ProviderRegistry::from_defaults()
            .unwrap()
            .connection(id)
            .unwrap()
            .clone()
    }

    #[test]
    fn canonical_subscription_base_comes_from_connection_metadata() {
        let registry = ProviderRegistry::from_defaults().unwrap();
        assert!(registry.is_canonical_subscription_base_url(
            "opencode-go",
            "https://opencode.ai/inference/go/openai/v1"
        ));
        assert!(registry.is_canonical_subscription_base_url(
            "opencode-go",
            "https://opencode.ai/inference/go/openai/v1/"
        ));
        assert!(
            !registry
                .is_canonical_subscription_base_url("opencode-go", "https://gateway.example/v1")
        );
        // A custom connection without canonical_base_url is never canonical.
        assert!(!registry.is_canonical_subscription_base_url("acme-local", "https://x/v1"));
    }

    #[test]
    fn test_upstream_urls_are_plain_http_fixtures_only() {
        let hosts = vec!["model-fixture".to_string()];
        assert!(is_test_upstream_url_for_hosts(
            "http://127.0.0.1:8080/v1",
            &hosts
        ));
        assert!(is_test_upstream_url_for_hosts(
            "http://model-fixture:8080/v1",
            &hosts
        ));
        assert!(!is_test_upstream_url_for_hosts(
            "https://model-fixture:8080/v1",
            &hosts
        ));
        assert!(!is_test_upstream_url_for_hosts(
            "https://api.openai.com/v1",
            &hosts
        ));
        assert!(!is_test_upstream_url_for_hosts(
            "http://unlisted:8080/v1",
            &hosts
        ));
    }

    fn available(models: &[&str], discovered_at: &str) -> ProviderModelCatalogEntry {
        ProviderModelCatalogEntry {
            provider: "acme-local".into(),
            status: ProviderDiscoveryStatus::Available,
            source: ProviderCatalogSource::ModelsEndpoint,
            catalog_url: Some("https://acme.example/v1/models".into()),
            models: models.iter().map(|model| (*model).to_owned()).collect(),
            detail: "ok".into(),
            discovered_at: discovered_at.into(),
            credential_signal: ProviderCredentialSignal::NotObserved,
            last_known: None,
        }
    }

    fn unavailable(
        status: ProviderDiscoveryStatus,
        detail: &str,
        discovered_at: &str,
    ) -> ProviderModelCatalogEntry {
        ProviderModelCatalogEntry {
            provider: "acme-local".into(),
            status,
            source: ProviderCatalogSource::ModelsEndpoint,
            catalog_url: Some("https://acme.example/v1/models".into()),
            models: Vec::new(),
            detail: detail.into(),
            discovered_at: discovered_at.into(),
            credential_signal: ProviderCredentialSignal::NotObserved,
            last_known: None,
        }
    }

    #[test]
    fn default_catalog_entries_use_adapter_ids_and_data_strategies() {
        let entries = catalog_entries();
        let chat = entries
            .iter()
            .find(|entry| entry.provider == "opencode-go")
            .unwrap();
        assert_eq!(chat.adapter, "openai-chat-completions");
        assert_eq!(
            chat.catalog,
            ModelCatalogStrategy::SiblingCatalog {
                strip_suffix: "/openai/v1".into(),
                append_suffix: "/v1/models".into(),
                requires_credential: false,
            }
        );
        assert!(chat.funding.subscription);
        let native = entries
            .iter()
            .find(|entry| entry.provider == "codex")
            .unwrap();
        assert_eq!(native.adapter, "codex-app-server");
        assert_eq!(native.chatgpt_oauth, "BLOCKED");
        assert_eq!(native.catalog, ModelCatalogStrategy::Unsupported);
        assert!(entries.iter().all(|entry| entry.provider != "unknown"));
    }

    #[test]
    fn custom_provider_connection_is_accepted_and_validated_by_registry() {
        let connection = custom_connection();
        let registry = ProviderRegistry::new(vec![connection]).unwrap();
        assert_eq!(
            registry.adapter_for("acme-local").unwrap().adapter_id(),
            "openai-chat-completions"
        );
        let mut cache = ProviderModelCache::default();
        cache.record(ProviderModelCatalogEntry {
            provider: "acme-local".into(),
            status: ProviderDiscoveryStatus::Available,
            source: ProviderCatalogSource::ModelsEndpoint,
            catalog_url: Some("https://acme.example/v1/models".into()),
            models: vec!["acme-discovered".into()],
            detail: "ok".into(),
            discovered_at: "2026-10-28T00:00:00Z".into(),
            credential_signal: ProviderCredentialSignal::NotObserved,
            last_known: None,
        });
        assert_eq!(
            registry
                .available_models("acme-local", Some(&cache))
                .unwrap(),
            vec!["acme-model-1", "acme-discovered"]
        );
        assert!(
            registry
                .validate_route("acme-local", "acme-model-1", Some(&cache))
                .is_ok()
        );
        assert!(
            registry
                .validate_route("acme-local", "acme-discovered", Some(&cache))
                .is_ok()
        );
        assert_eq!(
            registry.validate_route("acme-local", "unknown-model", Some(&cache)),
            Err(ProviderRegistryError::ModelUnavailable {
                provider: "acme-local".into(),
                model: "unknown-model".into(),
            })
        );
        assert_eq!(
            registry.validate_route("unknown-provider", "acme-model-1", Some(&cache)),
            Err(ProviderRegistryError::UnknownProvider(
                "unknown-provider".into()
            ))
        );
    }

    #[test]
    fn unknown_adapter_fails_closed_at_registry_validation() {
        let mut connection = custom_connection();
        connection.adapter = "unknown-adapter".into();
        assert_eq!(
            ProviderRegistry::new(vec![connection.clone()]),
            Err(ProviderRegistryError::UnknownAdapter {
                provider: "acme-local".into(),
                adapter: "unknown-adapter".into(),
            })
        );
        assert!(connection.adapter().is_err());
    }

    #[test]
    fn sibling_catalog_and_generic_base_url_are_data_driven() {
        let registry = ProviderRegistry::from_defaults().unwrap();
        let sibling = default_connection("opencode-go");
        let resolved =
            catalog_endpoint_for(&sibling, "https://opencode.ai/inference/go/openai/v1").unwrap();
        assert_eq!(resolved.url, "https://opencode.ai/inference/go/v1/models");
        assert_eq!(resolved.source, ProviderCatalogSource::SiblingCatalogUrl);
        assert!(!resolved.requires_credential);

        let custom = custom_connection();
        let generic = catalog_endpoint_for(&custom, "https://gateway.example/v1/").unwrap();
        assert_eq!(generic.url, "https://gateway.example/v1/models");
        assert_eq!(generic.source, ProviderCatalogSource::ModelsEndpoint);
        assert!(generic.requires_credential);

        assert_eq!(
            catalog_endpoint_for(&sibling, "https://gateway.example/v1"),
            Err(CatalogEndpointError::UnexpectedBaseUrl)
        );
        assert!(matches!(
            catalog_endpoint_for(&default_connection("codex"), "https://api.openai.com/v1"),
            Err(CatalogEndpointError::Unsupported(_))
        ));
        assert!(registry.connection("acme-local").is_none());
    }

    #[test]
    fn urls_and_models_are_strict() {
        assert!(
            validate_base_url("https://opencode.ai/inference/go/openai/v1", false, &[]).is_ok()
        );
        assert!(validate_base_url("http://opencode.ai/v1", false, &[]).is_err());
        assert!(validate_base_url("https://user:pass@opencode.ai/v1", false, &[]).is_err());
        assert!(validate_base_url("http://127.0.0.1:9999/v1", true, &[]).is_ok());
        assert!(validate_model("deepseek-v4.1-flash").is_ok());
        assert!(validate_model("bad model").is_err());
        assert!(validate_model("bad\u{7f}model").is_err());
    }

    #[test]
    fn a_failed_refresh_keeps_last_known_provenance_but_no_routable_models() {
        let mut cache = ProviderModelCache::default();
        cache.record(available(&["model-a"], "2026-10-28T00:00:00Z"));
        assert_eq!(cache.models("acme-local"), ["model-a"]);

        cache.record(unavailable(
            ProviderDiscoveryStatus::EndpointUnsupported,
            "HTTP 404",
            "2026-10-28T00:01:00Z",
        ));
        assert!(cache.models("acme-local").is_empty());
        let entry = cache.entry("acme-local").unwrap();
        assert_eq!(entry.status, ProviderDiscoveryStatus::EndpointUnsupported);
        let last_known = entry.last_known.as_ref().unwrap();
        assert_eq!(last_known.models, ["model-a"]);
        assert_eq!(last_known.observed_at, "2026-10-28T00:00:00Z");
    }

    async fn serve(app: axum::Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, server)
    }

    #[tokio::test]
    async fn sibling_catalog_discovery_omits_the_credential() {
        use axum::{Router, routing::get};

        async fn sibling(headers: axum::http::HeaderMap) -> axum::Json<serde_json::Value> {
            assert!(
                headers.get("authorization").is_none(),
                "the public sibling catalog must not receive the provider credential"
            );
            axum::Json(serde_json::json!({
                "object": "list",
                "data": [
                    {"id": "model-a"},
                    {"id": "model-b"},
                    {"id": "model-a"}
                ]
            }))
        }
        async fn inference_models() -> axum::http::StatusCode {
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        }
        let app = Router::new()
            .route("/catalog/v1/models", get(sibling))
            .route("/catalog/openai/v1/models", get(inference_models));
        let (base, server) = serve(app).await;
        let connection = ProviderConnection {
            catalog: ModelCatalogStrategy::SiblingCatalog {
                strip_suffix: "/openai/v1".into(),
                append_suffix: "/v1/models".into(),
                requires_credential: false,
            },
            ..custom_connection()
        };
        let discovery = discover_models(
            &connection,
            &format!("{base}/catalog/openai/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(discovery.status, ProviderDiscoveryStatus::Available);
        assert_eq!(discovery.source, ProviderCatalogSource::SiblingCatalogUrl);
        assert_eq!(
            discovery.catalog_url.as_deref(),
            Some(format!("{base}/catalog/v1/models").as_str())
        );
        assert_eq!(discovery.models, ["model-a", "model-b"]);
        assert_eq!(
            discovery.credential_signal,
            ProviderCredentialSignal::NotObserved
        );
        let serialized = serde_json::to_string(&discovery).unwrap();
        assert!(!serialized.contains("test-credential"));
        server.abort();
    }

    #[tokio::test]
    async fn custom_provider_discovery_reads_the_models_endpoint_with_the_credential() {
        use axum::{Router, routing::get};

        async fn models(headers: axum::http::HeaderMap) -> axum::Json<serde_json::Value> {
            assert_eq!(
                headers
                    .get("authorization")
                    .and_then(|value| value.to_str().ok()),
                Some("Bearer test-credential-1234567890")
            );
            axum::Json(serde_json::json!({
                "data": [
                    {"id": "model-a"},
                    {"id": "model-b"},
                    {"id": "model-a"},
                    {"id": "bad model"},
                    {"id": 7}
                ]
            }))
        }
        let app = Router::new().route("/v1/models", get(models));
        let (base, server) = serve(app).await;
        let discovery = discover_models(
            &custom_connection(),
            &format!("{base}/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(discovery.status, ProviderDiscoveryStatus::Available);
        assert_eq!(discovery.source, ProviderCatalogSource::ModelsEndpoint);
        assert_eq!(discovery.models, ["model-a", "model-b"]);
        assert!(!discovery.detail.contains("test-credential"));
        let serialized = serde_json::to_string(&discovery).unwrap();
        assert!(!serialized.contains("test-credential"));
        server.abort();
    }

    #[tokio::test]
    async fn a_404_is_an_absent_catalog_not_a_credential_finding() {
        use axum::{Router, routing::get};

        async fn missing() -> axum::http::StatusCode {
            axum::http::StatusCode::NOT_FOUND
        }
        let app = Router::new().route("/v1/models", get(missing));
        let (base, server) = serve(app).await;
        let discovery = discover_models(
            &custom_connection(),
            &format!("{base}/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(
            discovery.status,
            ProviderDiscoveryStatus::EndpointUnsupported
        );
        assert_eq!(
            discovery.credential_signal,
            ProviderCredentialSignal::NotObserved
        );
        assert!(discovery.detail.contains("HTTP 404"));
        assert!(!discovery.detail.contains("rejected"));
        assert!(
            !discovery
                .detail
                .to_lowercase()
                .contains("invalid credential")
        );
        server.abort();
    }

    #[tokio::test]
    async fn a_401_is_a_credential_rejection_distinct_from_an_absent_catalog() {
        use axum::{Router, routing::get};

        async fn denied() -> axum::http::StatusCode {
            axum::http::StatusCode::UNAUTHORIZED
        }
        let app = Router::new().route("/v1/models", get(denied));
        let (base, server) = serve(app).await;
        let discovery = discover_models(
            &custom_connection(),
            &format!("{base}/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(
            discovery.status,
            ProviderDiscoveryStatus::CredentialRejected
        );
        assert_eq!(
            discovery.credential_signal,
            ProviderCredentialSignal::Rejected
        );
        assert!(
            discovery.detail.contains("HTTP 401"),
            "{}",
            discovery.detail
        );
        assert!(discovery.models.is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn malformed_and_oversized_catalogs_are_bounded_and_rejected() {
        use axum::{Router, routing::get};

        async fn malformed() -> &'static str {
            "not json"
        }
        async fn oversized() -> String {
            "a".repeat(MAX_DISCOVERY_BODY_BYTES + 1)
        }
        let app = Router::new()
            .route("/v1/models", get(malformed))
            .route("/big/v1/models", get(oversized));
        let (base, server) = serve(app).await;

        let malformed = discover_models(
            &custom_connection(),
            &format!("{base}/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(malformed.status, ProviderDiscoveryStatus::InvalidResponse);
        assert!(malformed.models.is_empty());

        let oversized = discover_models(
            &custom_connection(),
            &format!("{base}/big/v1"),
            "test-credential-1234567890",
            true,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(oversized.status, ProviderDiscoveryStatus::InvalidResponse);
        assert!(oversized.models.is_empty());
        server.abort();
    }

    #[tokio::test]
    async fn unsupported_and_unknown_adapters_are_typed_unsupported() {
        let unsupported = discover_models(
            &default_connection("codex"),
            "https://api.openai.com/v1",
            "test-credential-1234567890",
            false,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(unsupported.status, ProviderDiscoveryStatus::Unsupported);
        assert!(unsupported.detail.contains("no model catalog"));
        assert!(unsupported.models.is_empty());

        let mut unknown = custom_connection();
        unknown.adapter = "unknown-adapter".into();
        let unknown = discover_models(
            &unknown,
            "https://api.openai.com/v1",
            "test-credential-1234567890",
            false,
            Vec::new(),
            "2026-10-28T00:00:00Z".into(),
        )
        .await;
        assert_eq!(unknown.status, ProviderDiscoveryStatus::Unsupported);
        assert!(unknown.models.is_empty());
    }

    #[test]
    fn provider_and_model_literals_do_not_remain_in_policy_logic() {
        let sources = [
            ("provider_adapter.rs", include_str!("provider_adapter.rs")),
            ("provider_catalog.rs", include_str!("provider_catalog.rs")),
            ("execution_profile.rs", include_str!("execution_profile.rs")),
            ("lead.rs", include_str!("lead.rs")),
            ("funding_status.rs", include_str!("funding_status.rs")),
            (
                "subscription_admission.rs",
                include_str!("subscription_admission.rs"),
            ),
            ("execution_policy.rs", include_str!("execution_policy.rs")),
            ("provider_session.rs", include_str!("provider_session.rs")),
            ("model_routing.rs", include_str!("model_routing.rs")),
            (
                "db/execution_profiles.rs",
                include_str!("db/execution_profiles.rs"),
            ),
        ];
        let forbidden = [
            "\"deepseek-v4.1-flash\"",
            "\"gpt-6-luna\"",
            "\"opencode-go\"",
            "\"opencode\"",
            "\"codex\"",
            "SubscriptionRoute::OpenCodeGo",
            "SubscriptionRoute::CodexChatGpt",
            "TEST_MODEL_ROUTES",
            "SUPPORTED_ROUTES",
            "from_kind",
        ];
        for (name, source) in sources {
            let production = source.split("#[cfg(test)]").next().unwrap_or(source);
            let production = if name == "provider_catalog.rs" {
                let start = production.find("pub mod defaults {").unwrap_or(0);
                let end = production
                    .find("/// Catalog/display projection")
                    .unwrap_or(production.len());
                format!("{}{}", &production[..start], &production[end..])
            } else {
                production.to_owned()
            };
            for literal in forbidden {
                assert!(
                    !production.contains(literal),
                    "{name} production logic still contains hardcoded {literal}"
                );
            }
        }
    }

    #[test]
    fn test_upstream_allowlist_is_narrow_and_requires_the_flag() {
        let hosts = parse_test_upstream_hosts(Some("model-fixture, other-service"));
        assert_eq!(hosts, vec!["model-fixture", "other-service"]);
        assert!(validate_base_url("http://model-fixture:8080/v1", true, &hosts).is_ok());
        assert!(validate_base_url("http://model-fixture:8080/v1", false, &hosts).is_err());
        assert!(validate_base_url("http://unlisted:8080/v1", true, &hosts).is_err());
        assert!(validate_base_url("http://model-fixture:8080/v1", true, &[]).is_err());
        assert!(validate_base_url("http://127.0.0.1:8080/v1", true, &[]).is_ok());
        assert!(validate_base_url("https://model-fixture:8080/v1", false, &[]).is_ok());
        assert!(parse_test_upstream_hosts(Some("bad host,also bad")).is_empty());
    }
}
