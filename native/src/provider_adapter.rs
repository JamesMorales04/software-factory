//! Explicit provider adapter registry.
//!
//! A provider *connection* names one configured provider (for example
//! `acme-local`) and references an adapter by its stable adapter id. This
//! module states which adapters Core can actually apply and their capability
//! metadata. An adapter is not a credential or an authorization; it only
//! answers which transports exist for a role.
//!
//! - `openai-chat-completions` exposes one-shot chat completions (Lead
//!   assessment, semantic review, evaluation) and Worker provider sessions.
//! - `codex-app-server` exposes a Worker provider session and a native review
//!   transport. It deliberately has no one-shot chat gateway.
//!
//! Unknown adapter ids fail closed: they are never coerced to the nearest
//! adapter. Provider/model catalog and funding metadata live on the connection
//! (`provider_catalog::ProviderConnection`), not on the adapter.
//!
//! Decision mechanism: `DETERMINISTIC`.

use serde::{Deserialize, Serialize};

pub const OPENAI_CHAT_COMPLETIONS_ADAPTER_ID: &str = "openai-chat-completions";
pub const CODEX_APP_SERVER_ADAPTER_ID: &str = "codex-app-server";

/// The review transport a configured adapter can execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewTransport {
    /// Core semantic-review gateway (`MODEL` receipt mechanism).
    ChatCompletions,
    /// Adapter-native review (`CODEX_APP_SERVER` receipt mechanism).
    NativeAdapter,
}

/// Capability metadata for one implemented adapter. Roles are validated
/// against these facts; callers never match provider names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAdapterCapabilities {
    pub supports_chat_completions: bool,
    pub supports_provider_session: bool,
    pub review_transport: Option<ReviewTransport>,
}

/// A transport Core implements for provider connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderAdapter {
    /// OpenAI-compatible `POST /chat/completions`.
    #[serde(rename = "openai-chat-completions")]
    OpenAiChatCompletions,
    /// Native provider app-server transport driven by the Worker or reviewer.
    #[serde(rename = "codex-app-server")]
    CodexAppServer,
}

impl ProviderAdapter {
    /// Resolve an adapter id from the registry. An unknown id fails closed and
    /// is never coerced to another adapter.
    pub fn from_adapter_id(adapter_id: &str) -> Option<Self> {
        match adapter_id {
            OPENAI_CHAT_COMPLETIONS_ADAPTER_ID => Some(Self::OpenAiChatCompletions),
            CODEX_APP_SERVER_ADAPTER_ID => Some(Self::CodexAppServer),
            _ => None,
        }
    }

    pub fn adapter_id(self) -> &'static str {
        match self {
            Self::OpenAiChatCompletions => OPENAI_CHAT_COMPLETIONS_ADAPTER_ID,
            Self::CodexAppServer => CODEX_APP_SERVER_ADAPTER_ID,
        }
    }

    pub fn capabilities(self) -> ProviderAdapterCapabilities {
        match self {
            Self::OpenAiChatCompletions => ProviderAdapterCapabilities {
                supports_chat_completions: true,
                supports_provider_session: true,
                review_transport: Some(ReviewTransport::ChatCompletions),
            },
            Self::CodexAppServer => ProviderAdapterCapabilities {
                supports_chat_completions: false,
                supports_provider_session: true,
                review_transport: Some(ReviewTransport::NativeAdapter),
            },
        }
    }

    /// Whether Core can execute bounded one-shot model calls (Lead assessment,
    /// semantic review, evaluation) through this adapter.
    pub fn supports_chat_completions(self) -> bool {
        self.capabilities().supports_chat_completions
    }

    /// Whether the Worker can execute an implementation session through this
    /// adapter.
    pub fn supports_provider_session(self) -> bool {
        self.capabilities().supports_provider_session
    }

    /// Which independent-review transport this adapter exposes. A role that
    /// selects a provider without a review transport is not executable.
    pub fn review_transport(self) -> Option<ReviewTransport> {
        self.capabilities().review_transport
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_are_resolved_by_string_id_and_unknown_ids_fail_closed() {
        assert_eq!(
            ProviderAdapter::from_adapter_id("openai-chat-completions"),
            Some(ProviderAdapter::OpenAiChatCompletions)
        );
        assert_eq!(
            ProviderAdapter::from_adapter_id("codex-app-server"),
            Some(ProviderAdapter::CodexAppServer)
        );
        assert_eq!(ProviderAdapter::from_adapter_id("fixture"), None);
        assert_eq!(ProviderAdapter::from_adapter_id("opencode"), None);
        assert_eq!(
            ProviderAdapter::OpenAiChatCompletions.adapter_id(),
            "openai-chat-completions"
        );
        assert_eq!(
            ProviderAdapter::CodexAppServer.adapter_id(),
            "codex-app-server"
        );
    }

    #[test]
    fn native_adapter_is_honest_about_chat_completions_and_exposes_native_review() {
        let native = ProviderAdapter::CodexAppServer;
        let capabilities = native.capabilities();
        assert!(!capabilities.supports_chat_completions);
        assert!(capabilities.supports_provider_session);
        assert_eq!(
            capabilities.review_transport,
            Some(ReviewTransport::NativeAdapter)
        );
        assert!(!native.supports_chat_completions());
        assert!(native.supports_provider_session());

        let chat = ProviderAdapter::OpenAiChatCompletions;
        assert!(chat.supports_chat_completions());
        assert!(chat.supports_provider_session());
        assert_eq!(
            chat.review_transport(),
            Some(ReviewTransport::ChatCompletions)
        );
    }
}
