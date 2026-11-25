//! Narrow MCP client adapter over the official Rust SDK (`rmcp`).
//!
//! Only the MCP transport, JSON-RPC framing, session binding and handshake live
//! here. Core still owns the curated tool catalog, role policy, argument
//! validation, rate limits, timeouts, response bounds and durable audit. This
//! adapter never lists or selects tools, never advertises client capabilities
//! beyond the empty set, and returns only a bounded `tools/call` result.
//!
//! The handshake is pinned to [`MCP_PROTOCOL_VERSION`]; a server may answer with
//! another version it supports, and any version outside the SDK's known
//! handshake set fails closed. HTTP endpoints must be HTTPS, redirects are
//! disabled, and loopback HTTP is test-only. A per-call deadline that expires
//! drops the bound SDK session so the next call reconnects; dropping an
//! in-flight call future without deadline expiry leaves an existing session in
//! place and the next call reuses it.

use std::{collections::BTreeMap, future::Future, process::Stdio, time::Duration};

use rmcp::{
    ClientServiceExt, RoleClient,
    model::{
        CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
        ProtocolVersion,
    },
    service::{ClientInitializeError, RunningService, ServiceError},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde_json::Value;
use tokio::sync::Mutex;

/// Hard ceiling for one MCP response, independent of per-tool configuration.
pub const MAX_MCP_RESPONSE_BYTES: usize = 256 * 1024;

/// Exact MCP handshake version this adapter advertises. A server may answer
/// with another version it supports; the answer is checked against the SDK's
/// known handshake versions below.
pub const MCP_PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion::V_2025_03_26;

/// Bounded HTTP diagnostic prefix retained from an unsuccessful response.
const MAX_ERROR_DIAGNOSTIC_BYTES: usize = 8 * 1024;
const CONTROL_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, thiserror::Error)]
pub enum McpClientError {
    #[error("MCP client configuration is invalid: {0}")]
    Config(String),
    #[error("MCP tool arguments are invalid: {0}")]
    InvalidArguments(String),
    #[error("MCP transport failed: {0}")]
    Transport(String),
    #[error("MCP response exceeded the bounded size")]
    ResponseTooLarge,
    #[error("MCP protocol error: {0}")]
    Protocol(String),
}

impl McpClientError {
    /// A transport failure may leave a dead or wedged session behind. The next
    /// call reconnects instead of reusing it.
    fn resets_session(&self) -> bool {
        matches!(self, Self::Transport(_))
    }
}

pub struct HttpMcpConfig {
    pub endpoint: String,
    pub bearer: Option<String>,
    pub allow_loopback_http: bool,
    pub max_response_bytes: usize,
    pub request_timeout: Duration,
    pub client_name: &'static str,
}

/// MCP over Streamable HTTP with one Core-owned session per client instance.
pub struct HttpMcpClient {
    endpoint: String,
    bearer: Option<String>,
    http: reqwest_rmcp::Client,
    max_response_bytes: usize,
    config: ClientConfig,
    service: Mutex<Option<RunningService<RoleClient, ClientConfig>>>,
}

impl HttpMcpClient {
    pub fn new(config: HttpMcpConfig) -> Result<Self, McpClientError> {
        validate_endpoint(&config.endpoint, config.allow_loopback_http)?;
        validate_response_bound(config.max_response_bytes)?;
        install_tls_provider();
        let http = reqwest_rmcp::Client::builder()
            .timeout(config.request_timeout)
            .redirect(reqwest_rmcp::redirect::Policy::none())
            .build()
            .map_err(|error| McpClientError::Config(error.to_string()))?;
        Ok(Self {
            endpoint: config.endpoint,
            bearer: config.bearer,
            http,
            max_response_bytes: config.max_response_bytes,
            config: client_config(config.client_name),
            service: Mutex::new(None),
        })
    }

    pub async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
        timeout: Duration,
        max_response_bytes: usize,
    ) -> Result<Value, McpClientError> {
        call_bounded(
            &self.service,
            self.connect(),
            tool,
            arguments,
            timeout,
            max_response_bytes.min(self.max_response_bytes),
        )
        .await
    }

    async fn connect(&self) -> Result<RunningService<RoleClient, ClientConfig>, McpClientError> {
        let mut transport_config =
            StreamableHttpClientTransportConfig::with_uri(self.endpoint.clone())
                .max_concurrent_requests(1)
                .control_request_timeout(CONTROL_REQUEST_TIMEOUT)
                .session_recovery_timeout(CONTROL_REQUEST_TIMEOUT)
                .max_json_response_size(self.max_response_bytes)
                .max_sse_event_size(self.max_response_bytes)
                .max_error_response_size(MAX_ERROR_DIAGNOSTIC_BYTES)
                .reinit_on_expired_session(true);
        if let Some(bearer) = self.bearer.clone() {
            transport_config = transport_config.auth_header(bearer);
        }
        let transport =
            StreamableHttpClientTransport::with_client(self.http.clone(), transport_config);
        finish_handshake(
            self.config
                .clone()
                .serve_with_lifecycle(transport, rmcp::ClientLifecycleMode::Initialize)
                .await,
        )
    }
}

/// MCP over an isolated stdio child process. The child inherits no environment
/// variable except the ones Core configured explicitly.
pub struct StdioMcpClient {
    command: Vec<String>,
    env: BTreeMap<String, String>,
    max_response_bytes: usize,
    config: ClientConfig,
    service: Mutex<Option<RunningService<RoleClient, ClientConfig>>>,
}

impl StdioMcpClient {
    pub fn new(
        command: Vec<String>,
        env: BTreeMap<String, String>,
        max_response_bytes: usize,
        client_name: &'static str,
    ) -> Result<Self, McpClientError> {
        if command
            .first()
            .is_none_or(|program| program.trim().is_empty())
        {
            return Err(McpClientError::Config("stdio MCP command is empty".into()));
        }
        validate_response_bound(max_response_bytes)?;
        Ok(Self {
            command,
            env,
            max_response_bytes,
            config: client_config(client_name),
            service: Mutex::new(None),
        })
    }

    pub async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
        timeout: Duration,
        max_response_bytes: usize,
    ) -> Result<Value, McpClientError> {
        call_bounded(
            &self.service,
            self.connect(),
            tool,
            arguments,
            timeout,
            max_response_bytes.min(self.max_response_bytes),
        )
        .await
    }

    async fn connect(&self) -> Result<RunningService<RoleClient, ClientConfig>, McpClientError> {
        let (program, arguments) = self
            .command
            .split_first()
            .ok_or_else(|| McpClientError::Config("stdio MCP command is empty".into()))?;
        let mut command = tokio::process::Command::new(program);
        command
            .args(arguments)
            .env_clear()
            .envs(&self.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let (transport, _stderr) = TokioChildProcess::builder(command)
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| McpClientError::Transport(error.to_string()))?;
        finish_handshake(
            self.config
                .clone()
                .serve_with_lifecycle(transport, rmcp::ClientLifecycleMode::Initialize)
                .await,
        )
    }
}

/// Install the ring-backed rustls provider once for the MCP HTTP transport.
///
/// The transport is built with `rustls-no-provider` so the image does not gain
/// a second crypto backend or a native CMake build. Ring is already the
/// workspace TLS provider; an existing process default is left untouched.
fn install_tls_provider() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn client_config(client_name: &'static str) -> ClientConfig {
    ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new(client_name, env!("CARGO_PKG_VERSION")),
    )
    .with_protocol_version(MCP_PROTOCOL_VERSION)
}

fn finish_handshake(
    result: Result<RunningService<RoleClient, ClientConfig>, ClientInitializeError>,
) -> Result<RunningService<RoleClient, ClientConfig>, McpClientError> {
    let service = result.map_err(initialize_error)?;
    let info = service.peer().peer_info().ok_or_else(|| {
        McpClientError::Protocol("MCP server did not complete the initialize handshake".into())
    })?;
    let version = &info.protocol_version;
    if !version.has_initialize() || !ProtocolVersion::KNOWN_VERSIONS.contains(version) {
        return Err(McpClientError::Protocol(format!(
            "MCP server negotiated unsupported protocol version {}",
            version.as_str()
        )));
    }
    Ok(service)
}

fn initialize_error(error: ClientInitializeError) -> McpClientError {
    match &error {
        ClientInitializeError::JsonRpcError(_)
        | ClientInitializeError::ExpectedInitResult(_)
        | ClientInitializeError::ExpectedInitResponse(_)
        | ClientInitializeError::NoCompatibleProtocolVersion { .. } => {
            McpClientError::Protocol(error.to_string())
        }
        _ => McpClientError::Transport(error.to_string()),
    }
}

fn service_error(error: ServiceError) -> McpClientError {
    match &error {
        ServiceError::McpError(_) => McpClientError::Protocol(error.to_string()),
        ServiceError::Timeout { .. } => McpClientError::Transport("MCP request timed out".into()),
        ServiceError::TransportSend(_)
        | ServiceError::TransportClosed
        | ServiceError::Cancelled { .. } => McpClientError::Transport(error.to_string()),
        _ => McpClientError::Protocol(error.to_string()),
    }
}

fn tool_params(tool: &str, arguments: Value) -> Result<CallToolRequestParams, McpClientError> {
    let params = CallToolRequestParams::new(tool.to_owned());
    match arguments {
        Value::Null => Ok(params),
        Value::Object(arguments) => Ok(params.with_arguments(arguments)),
        _ => Err(McpClientError::InvalidArguments(
            "MCP tools/call arguments must be a JSON object".into(),
        )),
    }
}

/// Run one bounded tool call against a lazily connected, single-session client.
async fn call_bounded<F>(
    slot: &Mutex<Option<RunningService<RoleClient, ClientConfig>>>,
    connect: F,
    tool: &str,
    arguments: Value,
    timeout: Duration,
    max_response_bytes: usize,
) -> Result<Value, McpClientError>
where
    F: Future<Output = Result<RunningService<RoleClient, ClientConfig>, McpClientError>>,
{
    if timeout.is_zero() {
        return Err(McpClientError::Transport(
            "MCP call timeout must be positive".into(),
        ));
    }
    let params = tool_params(tool, arguments)?;
    let operation = async move {
        let mut guard = slot.lock().await;
        if guard.is_none() {
            *guard = Some(connect.await?);
        }
        let service = guard
            .as_ref()
            .ok_or_else(|| McpClientError::Transport("MCP service is unavailable".into()))?;
        service
            .peer()
            .call_tool(params)
            .await
            .map_err(service_error)
    };
    let outcome = tokio::time::timeout(timeout, operation).await;
    match outcome {
        Ok(Ok(result)) => bounded_result(result, max_response_bytes),
        Ok(Err(error)) => {
            if error.resets_session() {
                reset(slot).await;
            }
            Err(error)
        }
        Err(_) => {
            // A wedged request must not poison the next call: drop the service
            // (the SDK cancels the request and closes the child/session).
            reset(slot).await;
            Err(McpClientError::Transport("MCP call timed out".into()))
        }
    }
}

async fn reset(slot: &Mutex<Option<RunningService<RoleClient, ClientConfig>>>) {
    slot.lock().await.take();
}

fn bounded_result(
    result: CallToolResult,
    max_response_bytes: usize,
) -> Result<Value, McpClientError> {
    let value = serde_json::to_value(result)
        .map_err(|error| McpClientError::Protocol(error.to_string()))?;
    let bytes =
        serde_json::to_vec(&value).map_err(|error| McpClientError::Protocol(error.to_string()))?;
    if bytes.len() > max_response_bytes.min(MAX_MCP_RESPONSE_BYTES) {
        return Err(McpClientError::ResponseTooLarge);
    }
    Ok(value)
}

fn validate_response_bound(max_response_bytes: usize) -> Result<(), McpClientError> {
    if max_response_bytes == 0 || max_response_bytes > MAX_MCP_RESPONSE_BYTES {
        return Err(McpClientError::Config(format!(
            "MCP response bound must be between 1 and {MAX_MCP_RESPONSE_BYTES} bytes"
        )));
    }
    Ok(())
}

fn validate_endpoint(endpoint: &str, allow_loopback_http: bool) -> Result<(), McpClientError> {
    let url = reqwest_rmcp::Url::parse(endpoint)
        .map_err(|_| McpClientError::Config("MCP endpoint is not a URL".into()))?;
    let loopback = url.scheme() == "http"
        && url
            .host_str()
            .is_some_and(|host| matches!(host, "127.0.0.1" | "::1" | "localhost"));
    if url.scheme() != "https" && !(loopback && allow_loopback_http) {
        return Err(McpClientError::Config(
            "MCP endpoint must be HTTPS (loopback HTTP is test-only)".into(),
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(McpClientError::Config(
            "MCP endpoint must not embed credentials".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_plaintext_non_loopback_and_credential_endpoints() {
        assert!(validate_endpoint("http://example.com/mcp", false).is_err());
        assert!(validate_endpoint("http://example.com/mcp", true).is_err());
        assert!(validate_endpoint("http://127.0.0.1:9/mcp", false).is_err());
        assert!(validate_endpoint("http://127.0.0.1:9/mcp", true).is_ok());
        assert!(validate_endpoint("https://user:pass@example.com/mcp", false).is_err());
        assert!(validate_endpoint("not a url", false).is_err());
    }

    #[test]
    fn response_bound_cannot_exceed_the_hard_ceiling() {
        assert!(validate_response_bound(0).is_err());
        assert!(validate_response_bound(MAX_MCP_RESPONSE_BYTES + 1).is_err());
        assert!(validate_response_bound(MAX_MCP_RESPONSE_BYTES).is_ok());
    }

    #[test]
    fn only_object_arguments_reach_the_sdk() {
        assert!(tool_params("t", Value::Null).is_ok());
        assert!(tool_params("t", serde_json::json!({"q": 1})).is_ok());
        assert!(matches!(
            tool_params("t", serde_json::json!([1, 2])),
            Err(McpClientError::InvalidArguments(_))
        ));
    }

    #[test]
    fn handshake_version_is_pinned_to_the_supported_schema() {
        assert_eq!(MCP_PROTOCOL_VERSION.as_str(), "2025-03-26");
        assert!(MCP_PROTOCOL_VERSION.has_initialize());
        assert!(ProtocolVersion::KNOWN_VERSIONS.contains(&MCP_PROTOCOL_VERSION));
    }
}
