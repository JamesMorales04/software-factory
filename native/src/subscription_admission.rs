//! Automated real-model route admission policy derived from provider data.
//!
//! There is no fixed provider/model allowlist here. A route binding is
//! admitted only when the configured provider connection exists, is enabled,
//! declares subscription funding, advertises the exact model, and resolves to
//! an implemented adapter whose capability metadata supports the requested
//! role. The binding transport must match the adapter id from that registry.
//!
//! Decision mechanism: `DETERMINISTIC`. No model output grants admission.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::provider_adapter::{ProviderAdapter, ReviewTransport};
use crate::provider_catalog::{
    ProviderConnection, ProviderModelCache, ProviderRegistry, ProviderRegistryError,
};

pub const WAVE3_TEST_PROFILE_ID: &str = "wave3-real-model-2026-11";
pub const MAX_STATEMENT_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TestModelRole {
    Lead,
    Implementer,
    SemanticReviewer,
}

impl TestModelRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lead => "lead",
            Self::Implementer => "implementer",
            Self::SemanticReviewer => "semanticReviewer",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TestRouteError {
    #[error("provider connection is not configured")]
    ProviderNotConfigured,
    #[error("provider connection is disabled")]
    ProviderDisabled,
    #[error("provider/model pair is not advertised by the configured connection")]
    ModelUnavailable,
    #[error("provider connection adapter is unknown")]
    AdapterUnknown,
    #[error("provider connection is not subscription funded")]
    NotSubscriptionFunded,
    #[error("provider adapter does not support this role")]
    RoleUnsupported,
    #[error("test route transport differs from the configured adapter")]
    TransportMismatch,
    #[error("test route binding is invalid: {0}")]
    Invalid(&'static str),
}

fn map_registry_error(error: ProviderRegistryError) -> TestRouteError {
    match error {
        ProviderRegistryError::UnknownProvider(_) => TestRouteError::ProviderNotConfigured,
        ProviderRegistryError::ProviderDisabled(_) => TestRouteError::ProviderDisabled,
        ProviderRegistryError::ModelUnavailable { .. }
        | ProviderRegistryError::InvalidRoute { .. } => TestRouteError::ModelUnavailable,
        ProviderRegistryError::UnknownAdapter { .. } => TestRouteError::AdapterUnknown,
        ProviderRegistryError::MultipleDefaults => TestRouteError::Invalid("multiple defaults"),
        ProviderRegistryError::InvalidField { .. }
        | ProviderRegistryError::InvalidConnection { .. }
        | ProviderRegistryError::DuplicateConnection(_) => TestRouteError::ProviderNotConfigured,
    }
}

/// Capability check by role and adapter metadata. No provider name is matched.
pub fn adapter_allows_role(adapter: ProviderAdapter, role: TestModelRole) -> bool {
    match role {
        TestModelRole::Lead => adapter.supports_chat_completions(),
        TestModelRole::Implementer => adapter.supports_provider_session(),
        TestModelRole::SemanticReviewer => {
            matches!(
                adapter.review_transport(),
                Some(ReviewTransport::ChatCompletions | ReviewTransport::NativeAdapter)
            )
        }
    }
}

/// Validate one subscription-funded route against a configured connection and
/// return the adapter transport identifier expected in a binding.
pub fn route_transport(
    connection: &ProviderConnection,
    model: &str,
    role: TestModelRole,
    discovery: Option<&ProviderModelCache>,
) -> Result<&'static str, TestRouteError> {
    if !connection.enabled {
        return Err(TestRouteError::ProviderDisabled);
    }
    if !connection.funding.subscription {
        return Err(TestRouteError::NotSubscriptionFunded);
    }
    let adapter = connection
        .adapter()
        .map_err(|_| TestRouteError::AdapterUnknown)?;
    let registry = ProviderRegistry::new(vec![connection.clone()]).map_err(map_registry_error)?;
    registry
        .validate_route(&connection.id, model, discovery)
        .map_err(map_registry_error)?;
    if !adapter_allows_role(adapter, role) {
        return Err(TestRouteError::RoleUnsupported);
    }
    Ok(adapter.adapter_id())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TestRouteBinding {
    pub role: TestModelRole,
    pub provider: String,
    pub model: String,
    pub settings_revision: String,
    pub transport: String,
}

impl TestRouteBinding {
    /// Shape and bounds only. Availability and funding are validated against
    /// the configured provider registry by [`Self::validate`].
    pub fn validate_shape(&self) -> Result<(), TestRouteError> {
        if self.provider.is_empty()
            || self.provider.len() > 128
            || self.provider.trim() != self.provider
            || self.provider.chars().any(char::is_whitespace)
            || self.provider.chars().any(char::is_control)
        {
            return Err(TestRouteError::Invalid(
                "provider must be a bounded identifier",
            ));
        }
        if self.provider != self.provider.trim() {
            return Err(TestRouteError::Invalid(
                "provider must not have surrounding whitespace",
            ));
        }
        if crate::provider_catalog::validate_model(&self.model).is_err() {
            return Err(TestRouteError::Invalid("model must be a bounded value"));
        }
        if self.settings_revision.trim().is_empty() || self.settings_revision.len() > 128 {
            return Err(TestRouteError::Invalid("settings revision is invalid"));
        }
        if self.transport.is_empty()
            || self.transport.len() > 128
            || self.transport.trim() != self.transport
        {
            return Err(TestRouteError::Invalid("transport is invalid"));
        }
        Ok(())
    }

    pub fn validate(
        &self,
        registry: &ProviderRegistry,
        discovery: Option<&ProviderModelCache>,
    ) -> Result<(), TestRouteError> {
        self.validate_shape()?;
        let connection = registry
            .require(&self.provider)
            .map_err(map_registry_error)?;
        self.validate_against_connection(connection, discovery)
    }

    pub fn validate_against_connection(
        &self,
        connection: &ProviderConnection,
        discovery: Option<&ProviderModelCache>,
    ) -> Result<(), TestRouteError> {
        if connection.id != self.provider {
            return Err(TestRouteError::ProviderNotConfigured);
        }
        let transport = route_transport(connection, &self.model, self.role, discovery)?;
        if self.transport != transport {
            return Err(TestRouteError::TransportMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider_catalog::{
        ModelCatalogStrategy, ProviderExtraUsage, ProviderFundingMetadata, ProviderPricing,
    };

    fn connection(id: &str, adapter: &str, model: &str, subscription: bool) -> ProviderConnection {
        ProviderConnection {
            id: id.into(),
            adapter: adapter.into(),
            display_name: "Fixture".into(),
            base_url: "https://fixture.example/v1".into(),
            default_model: model.into(),
            models: vec![model.into()],
            enabled: true,
            is_default: true,
            auth_mode: "api_key".into(),
            pricing: ProviderPricing::default(),
            funding: ProviderFundingMetadata {
                billable: !subscription,
                subscription,
                extra_usage: if subscription {
                    ProviderExtraUsage::OwnerControlled
                } else {
                    ProviderExtraUsage::NotApplicable
                },
                subscription_route: subscription.then(|| "SUBSCRIPTION_INCLUDED".into()),
                canonical_base_url: None,
            },
            catalog: ModelCatalogStrategy::ProviderBaseUrl,
        }
    }

    fn binding(role: TestModelRole) -> TestRouteBinding {
        TestRouteBinding {
            role,
            provider: "acme-local".into(),
            model: "acme-model-1".into(),
            settings_revision: "7".into(),
            transport: "openai-chat-completions".into(),
        }
    }

    #[test]
    fn custom_provider_route_is_admitted_by_connection_metadata() {
        let registry = ProviderRegistry::new(vec![connection(
            "acme-local",
            "openai-chat-completions",
            "acme-model-1",
            true,
        )])
        .unwrap();
        for role in [
            TestModelRole::Lead,
            TestModelRole::Implementer,
            TestModelRole::SemanticReviewer,
        ] {
            assert_eq!(
                binding(role).validate(&registry, None),
                Ok(()),
                "role {role:?}"
            );
        }
    }

    #[test]
    fn unknown_provider_model_or_adapter_fails_closed() {
        let registry = ProviderRegistry::new(vec![connection(
            "acme-local",
            "openai-chat-completions",
            "acme-model-1",
            true,
        )])
        .unwrap();

        let mut unknown_provider = binding(TestModelRole::Lead);
        unknown_provider.provider = "unknown-provider".into();
        assert_eq!(
            unknown_provider.validate(&registry, None),
            Err(TestRouteError::ProviderNotConfigured)
        );

        let mut unknown_model = binding(TestModelRole::Lead);
        unknown_model.model = "unknown-model".into();
        assert_eq!(
            unknown_model.validate(&registry, None),
            Err(TestRouteError::ModelUnavailable)
        );

        let unknown_adapter = connection("bad-adapter", "unknown-adapter", "acme-model-1", true);
        assert_eq!(
            route_transport(&unknown_adapter, "acme-model-1", TestModelRole::Lead, None),
            Err(TestRouteError::AdapterUnknown)
        );

        let mut disabled = connection(
            "acme-local",
            "openai-chat-completions",
            "acme-model-1",
            true,
        );
        disabled.enabled = false;
        assert_eq!(
            route_transport(&disabled, "acme-model-1", TestModelRole::Lead, None),
            Err(TestRouteError::ProviderDisabled)
        );
    }

    #[test]
    fn funding_and_role_capabilities_are_enforced_from_metadata() {
        let billable = ProviderRegistry::new(vec![connection(
            "acme-local",
            "openai-chat-completions",
            "acme-model-1",
            false,
        )])
        .unwrap();
        assert_eq!(
            binding(TestModelRole::Lead).validate(&billable, None),
            Err(TestRouteError::NotSubscriptionFunded)
        );

        let native = ProviderRegistry::new(vec![connection(
            "native-local",
            "codex-app-server",
            "native-model-1",
            true,
        )])
        .unwrap();
        let mut lead = binding(TestModelRole::Lead);
        lead.provider = "native-local".into();
        lead.model = "native-model-1".into();
        lead.transport = "codex-app-server".into();
        assert_eq!(
            lead.validate(&native, None),
            Err(TestRouteError::RoleUnsupported)
        );
        let mut implementer = lead;
        implementer.role = TestModelRole::Implementer;
        assert_eq!(implementer.validate(&native, None), Ok(()));
    }

    #[test]
    fn transport_must_equal_the_configured_adapter_id() {
        let registry = ProviderRegistry::new(vec![connection(
            "acme-local",
            "openai-chat-completions",
            "acme-model-1",
            true,
        )])
        .unwrap();
        let valid = binding(TestModelRole::Implementer);
        assert_eq!(valid.validate(&registry, None), Ok(()));
        let mut wrong_transport = valid;
        wrong_transport.transport = "SOME_FIXED_TRANSPORT".into();
        assert_eq!(
            wrong_transport.validate(&registry, None),
            Err(TestRouteError::TransportMismatch)
        );
    }
}
