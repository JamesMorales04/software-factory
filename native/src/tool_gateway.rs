//! Core-mediated tool gateway for MCP-backed capabilities.
//!
//! The gateway is the only path from an agent role to an MCP server. It owns
//! the curated catalog, role policy, argument validation, rate limits, timeouts
//! and audit records. MCP servers are never connected directly to a Worker,
//! Reviewer or Verifier.
//!
//! This slice supports HTTP MCP (Context7/GitHub read-only) and stdio MCP
//! (Playwright) through one narrow adapter over the official `rmcp` SDK, but a
//! gateway is disabled unless an explicit configuration is supplied. The SDK
//! provides transport, JSON-RPC framing, session binding and cancellation; it
//! never selects tools, grants roles or decides that a call is allowed. The
//! gateway does not grant authority, budgets, acceptance or merge rights.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::mcp_client::{
    HttpMcpClient, HttpMcpConfig, MAX_MCP_RESPONSE_BYTES, McpClientError, StdioMcpClient,
};

const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: usize = MAX_MCP_RESPONSE_BYTES;
/// Hard ceiling for a per-tool call deadline, independent of configuration.
const MAX_TIMEOUT_SECS: u64 = 300;
const MAX_AUDIT_RECORDS: usize = 256;
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const DEFAULT_CALLS_PER_MINUTE: usize = 60;

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("tool gateway is not configured")]
    NotConfigured,
    #[error("unknown tool: {0}")]
    UnknownTool(String),
    #[error("tool {tool} is not allowed for role {role:?}")]
    Denied { role: GatewayRole, tool: String },
    #[error("tool arguments are invalid: {0}")]
    InvalidArguments(String),
    #[error("tool rate limit exceeded for {0}")]
    RateLimited(String),
    #[error("tool transport failed: {0}")]
    Transport(String),
    #[error("tool response exceeded the bound")]
    ResponseTooLarge,
    #[error("tool response is invalid: {0}")]
    InvalidResponse(String),
    #[error("tool configuration is invalid: {0}")]
    Config(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GatewayRole {
    Implementer,
    Repairer,
    Reviewer,
    Verifier,
    Planner,
}

impl GatewayRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Implementer => "IMPLEMENTER",
            Self::Repairer => "REPAIRER",
            Self::Reviewer => "REVIEWER",
            Self::Verifier => "VERIFIER",
            Self::Planner => "PLANNER",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_uppercase().as_str() {
            "IMPLEMENTER" => Some(Self::Implementer),
            "REPAIRER" => Some(Self::Repairer),
            "REVIEWER" => Some(Self::Reviewer),
            "VERIFIER" => Some(Self::Verifier),
            "PLANNER" | "LEAD" => Some(Self::Planner),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayToolSpec {
    pub id: String,
    pub server: String,
    pub tool: String,
    pub roles: Vec<GatewayRole>,
    pub read_only: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default = "default_max_response")]
    pub max_response_bytes: usize,
}

/// Immutable Core catalog: gateway tool id, MCP server id, exact MCP tool name,
/// read-only classification and a bounded argument hint for the provider prompt.
/// Configuration may select and grant roles for these identities but cannot
/// invent an identity, remap a server, or rename the downstream MCP tool.
#[derive(Debug, Clone, Copy)]
struct KnownTool {
    id: &'static str,
    server: &'static str,
    tool: &'static str,
    read_only: bool,
    hint: &'static str,
}

const KNOWN_TOOLS: &[KnownTool] = &[
    KnownTool {
        id: "context7.resolve-library-id",
        server: "context7",
        tool: "resolve-library-id",
        read_only: true,
        hint: "{\"libraryName\": string, \"query\": string}",
    },
    KnownTool {
        id: "context7.query-docs",
        server: "context7",
        tool: "query-docs",
        read_only: true,
        hint: "{\"libraryId\": \"/org/project\", \"query\": string}",
    },
    KnownTool {
        id: "playwright.browser_snapshot",
        server: "playwright",
        tool: "browser_snapshot",
        read_only: true,
        hint: "{}",
    },
    KnownTool {
        id: "playwright.browser_take_screenshot",
        server: "playwright",
        tool: "browser_take_screenshot",
        read_only: true,
        hint: "{}",
    },
    KnownTool {
        id: "playwright.browser_close",
        server: "playwright",
        tool: "browser_close",
        read_only: false,
        hint: "{}",
    },
    KnownTool {
        id: "github.issue_read",
        server: "github-read",
        tool: "issue_read",
        read_only: true,
        hint: "{\"method\": \"get\"|\"list\", \"owner\": string, \"repo\": string, \"issue_number\": integer}",
    },
    KnownTool {
        id: "github.pull_request_read",
        server: "github-read",
        tool: "pull_request_read",
        read_only: true,
        hint: "{\"method\": \"get\"|\"list\", \"owner\": string, \"repo\": string, \"pullNumber\": integer}",
    },
    KnownTool {
        id: "github.get_file_contents",
        server: "github-read",
        tool: "get_file_contents",
        read_only: true,
        hint: "{\"owner\": string, \"repo\": string, \"path\": string}",
    },
];

fn known_tool(id: &str) -> Option<&'static KnownTool> {
    KNOWN_TOOLS.iter().find(|known| known.id == id)
}

fn core_tool_is_read_only(tool: &GatewayToolSpec) -> bool {
    known_tool(&tool.id).is_some_and(|known| known.read_only)
}

fn role_allowed(spec: &GatewayToolSpec, role: GatewayRole) -> bool {
    role != GatewayRole::Verifier
        && spec.roles.contains(&role)
        && (role != GatewayRole::Reviewer || core_tool_is_read_only(spec))
}

fn audit_error(error: &GatewayError) -> &'static str {
    match error {
        GatewayError::NotConfigured => "not_configured",
        GatewayError::UnknownTool(_) => "unknown_tool",
        GatewayError::Denied { .. } => "role_denied",
        GatewayError::InvalidArguments(_) => "invalid_arguments",
        GatewayError::RateLimited(_) => "rate_limited",
        GatewayError::Transport(_) => "transport",
        GatewayError::ResponseTooLarge => "response_too_large",
        GatewayError::InvalidResponse(_) => "invalid_response",
        GatewayError::Config(_) => "configuration",
    }
}

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_max_response() -> usize {
    MAX_RESPONSE_BYTES
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "transport",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum GatewayServerConfig {
    Http {
        id: String,
        endpoint: String,
        #[serde(default)]
        bearer_env: Option<String>,
        #[serde(default)]
        allow_loopback_http: bool,
    },
    Stdio {
        id: String,
        command: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayConfig {
    pub servers: Vec<GatewayServerConfig>,
    pub tools: Vec<GatewayToolSpec>,
    #[serde(default = "default_rate")]
    pub max_calls_per_minute: usize,
}

fn default_rate() -> usize {
    DEFAULT_CALLS_PER_MINUTE
}

impl GatewayConfig {
    /// A conservative example catalog. Servers are only connected when this
    /// configuration is supplied through `FACTORY_TOOL_GATEWAY_CONFIG`.
    pub fn example() -> Self {
        Self {
            servers: vec![
                GatewayServerConfig::Http {
                    id: "context7".into(),
                    endpoint: "https://mcp.context7.com/mcp".into(),
                    bearer_env: None,
                    allow_loopback_http: false,
                },
                GatewayServerConfig::Http {
                    id: "github-read".into(),
                    endpoint: "https://api.githubcopilot.com/mcp/readonly".into(),
                    bearer_env: Some("GITHUB_MCP_TOKEN".into()),
                    allow_loopback_http: false,
                },
                GatewayServerConfig::Stdio {
                    id: "playwright".into(),
                    command: vec![
                        "npx".into(),
                        "-y".into(),
                        "@playwright/mcp@0.0.84".into(),
                        "--isolated".into(),
                        "--allowed-hosts".into(),
                        "127.0.0.1,localhost,::1".into(),
                    ],
                    env: BTreeMap::new(),
                },
            ],
            tools: vec![
                tool(
                    "context7.resolve-library-id",
                    "context7",
                    "resolve-library-id",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Planner,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "context7.query-docs",
                    "context7",
                    "query-docs",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Planner,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "playwright.browser_snapshot",
                    "playwright",
                    "browser_snapshot",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "playwright.browser_take_screenshot",
                    "playwright",
                    "browser_take_screenshot",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "playwright.browser_close",
                    "playwright",
                    "browser_close",
                    &[GatewayRole::Implementer, GatewayRole::Repairer],
                    false,
                ),
                tool(
                    "github.issue_read",
                    "github-read",
                    "issue_read",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "github.pull_request_read",
                    "github-read",
                    "pull_request_read",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
                tool(
                    "github.get_file_contents",
                    "github-read",
                    "get_file_contents",
                    &[
                        GatewayRole::Implementer,
                        GatewayRole::Repairer,
                        GatewayRole::Reviewer,
                    ],
                    true,
                ),
            ],
            max_calls_per_minute: DEFAULT_CALLS_PER_MINUTE,
        }
    }

    pub fn validate(&self) -> Result<(), GatewayError> {
        if self.servers.is_empty() || self.tools.is_empty() {
            return Err(GatewayError::Config(
                "gateway requires at least one server and one tool".into(),
            ));
        }
        let mut servers = std::collections::BTreeSet::new();
        for server in &self.servers {
            let id = match server {
                GatewayServerConfig::Http {
                    id,
                    endpoint,
                    allow_loopback_http,
                    ..
                } => {
                    let url = reqwest::Url::parse(endpoint).map_err(|_| {
                        GatewayError::Config(format!("invalid MCP endpoint for {id}"))
                    })?;
                    let loopback = url.scheme() == "http"
                        && url
                            .host_str()
                            .is_some_and(|host| matches!(host, "127.0.0.1" | "::1" | "localhost"));
                    if url.scheme() != "https" && !(loopback && *allow_loopback_http) {
                        return Err(GatewayError::Config(format!(
                            "MCP endpoint for {id} must be HTTPS (loopback HTTP is test-only)"
                        )));
                    }
                    let trusted = match id.as_str() {
                        "context7" => endpoint == "https://mcp.context7.com/mcp" || loopback,
                        "github-read" => {
                            endpoint == "https://api.githubcopilot.com/mcp/readonly" || loopback
                        }
                        _ => false,
                    };
                    if !trusted {
                        return Err(GatewayError::Config(format!(
                            "MCP endpoint for {id} is not a trusted server identity"
                        )));
                    }
                    id
                }
                GatewayServerConfig::Stdio { id, command, .. } => {
                    if command.is_empty() || command[0].trim().is_empty() {
                        return Err(GatewayError::Config(format!(
                            "stdio server {id} has no command"
                        )));
                    }
                    if id != "playwright" {
                        return Err(GatewayError::Config(format!(
                            "stdio server {id} is not in the immutable gateway catalog"
                        )));
                    }
                    id
                }
            };
            if !servers.insert(id) {
                return Err(GatewayError::Config(format!(
                    "duplicate gateway server: {id}"
                )));
            }
        }
        let mut tools = std::collections::BTreeSet::new();
        for tool in &self.tools {
            if !tools.insert(&tool.id) {
                return Err(GatewayError::Config(format!(
                    "duplicate gateway tool: {}",
                    tool.id
                )));
            }
            if !servers.contains(&tool.server) {
                return Err(GatewayError::Config(format!(
                    "tool {} references unknown server {}",
                    tool.id, tool.server
                )));
            }
            let Some(known) = known_tool(&tool.id) else {
                return Err(GatewayError::Config(format!(
                    "tool {} is not in the immutable gateway catalog",
                    tool.id
                )));
            };
            if known.server != tool.server {
                return Err(GatewayError::Config(format!(
                    "tool {} must use server {}, not {}",
                    tool.id, known.server, tool.server
                )));
            }
            if known.tool != tool.tool {
                return Err(GatewayError::Config(format!(
                    "tool {} must dispatch MCP tool {}, not {}",
                    tool.id, known.tool, tool.tool
                )));
            }
            if tool.roles.is_empty() {
                return Err(GatewayError::Config(format!(
                    "tool {} has no roles",
                    tool.id
                )));
            }
            if tool.roles.contains(&GatewayRole::Verifier) {
                return Err(GatewayError::Config(format!(
                    "tool {} cannot grant Verifier access",
                    tool.id
                )));
            }
            if tool.roles.contains(&GatewayRole::Reviewer) && !core_tool_is_read_only(tool) {
                return Err(GatewayError::Config(format!(
                    "tool {} is mutating and cannot grant Reviewer access",
                    tool.id
                )));
            }
            if tool.max_response_bytes == 0 || tool.max_response_bytes > MAX_RESPONSE_BYTES {
                return Err(GatewayError::Config(format!(
                    "tool {} response bound must be between 1 and {MAX_RESPONSE_BYTES} bytes",
                    tool.id
                )));
            }
            if tool.timeout_secs == 0 || tool.timeout_secs > MAX_TIMEOUT_SECS {
                return Err(GatewayError::Config(format!(
                    "tool {} timeout must be between 1 and {MAX_TIMEOUT_SECS} seconds",
                    tool.id
                )));
            }
        }
        Ok(())
    }
}

fn tool(
    id: &str,
    server: &str,
    tool: &str,
    roles: &[GatewayRole],
    read_only: bool,
) -> GatewayToolSpec {
    GatewayToolSpec {
        id: id.into(),
        server: server.into(),
        tool: tool.into(),
        roles: roles.to_vec(),
        read_only,
        timeout_secs: DEFAULT_TIMEOUT_SECS,
        max_response_bytes: MAX_RESPONSE_BYTES,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayAuditRecord {
    pub role: GatewayRole,
    pub tool: String,
    pub args_sha256: String,
    pub decision: String,
    pub duration_ms: u64,
    pub response_bytes: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct GatewayToolSummary {
    pub id: String,
    pub server: String,
    pub read_only: bool,
    /// Short argument hint for the provider prompt. It is not a schema and the
    /// gateway still validates the exact MCP call at its boundary.
    pub hint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayServerSummary {
    pub id: String,
    pub transport: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GatewayStatus {
    pub enabled: bool,
    pub servers: Vec<GatewayServerSummary>,
    pub tools: Vec<GatewayToolSummary>,
    pub max_calls_per_minute: usize,
}

impl GatewayStatus {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            servers: Vec::new(),
            tools: Vec::new(),
            max_calls_per_minute: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkerToolGatewayRequest {
    pub worker_id: String,
    pub attempt_id: String,
    pub generation: i64,
    /// Exact Core grant for V3 assignments. A V3 gateway call without it is
    /// rejected; the V2 path remains grant-free for compatibility.
    #[serde(default)]
    pub grant_id: Option<String>,
    /// Core-derived V3 role session identity. Core requires it to match the
    /// grant's session binding.
    #[serde(default)]
    pub session_id: Option<String>,
    pub tool: String,
    #[serde(default)]
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerToolGatewayResponse {
    pub tool: String,
    pub content: Value,
}

#[derive(Debug, Default)]
struct AuditLog {
    records: Mutex<VecDeque<GatewayAuditRecord>>,
}

impl AuditLog {
    fn record(&self, record: GatewayAuditRecord) -> GatewayAuditRecord {
        let mut records = self
            .records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        records.push_back(record.clone());
        while records.len() > MAX_AUDIT_RECORDS {
            records.pop_front();
        }
        record
    }

    pub fn snapshot(&self) -> Vec<GatewayAuditRecord> {
        self.records
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .cloned()
            .collect()
    }
}

#[derive(Debug, Default)]
struct RateLimiter {
    buckets: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    fn check(&self, key: &str, limit: usize) -> Result<(), GatewayError> {
        if limit == 0 {
            return Err(GatewayError::RateLimited(key.into()));
        }
        let now = Instant::now();
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let bucket = buckets.entry(key.to_string()).or_default();
        while bucket
            .front()
            .is_some_and(|timestamp| now.duration_since(*timestamp) > Duration::from_secs(60))
        {
            bucket.pop_front();
        }
        if bucket.len() >= limit {
            return Err(GatewayError::RateLimited(key.into()));
        }
        bucket.push_back(now);
        Ok(())
    }
}

enum McpClient {
    Http(Box<HttpMcpClient>),
    Stdio(Box<StdioMcpClient>),
}

impl McpClient {
    async fn call_tool(
        &self,
        tool: &str,
        arguments: Value,
        timeout_secs: u64,
        max_response_bytes: usize,
    ) -> Result<Value, GatewayError> {
        let timeout = Duration::from_secs(timeout_secs.min(MAX_TIMEOUT_SECS));
        let max_response_bytes = max_response_bytes.min(MAX_RESPONSE_BYTES);
        match self {
            Self::Http(client) => client
                .call_tool(tool, arguments, timeout, max_response_bytes)
                .await
                .map_err(gateway_error),
            Self::Stdio(client) => client
                .call_tool(tool, arguments, timeout, max_response_bytes)
                .await
                .map_err(gateway_error),
        }
    }
}

fn gateway_error(error: McpClientError) -> GatewayError {
    match error {
        McpClientError::Config(message) => GatewayError::Config(message),
        McpClientError::InvalidArguments(message) => GatewayError::InvalidArguments(message),
        McpClientError::Transport(message) => GatewayError::Transport(message),
        McpClientError::ResponseTooLarge => GatewayError::ResponseTooLarge,
        McpClientError::Protocol(message) => GatewayError::InvalidResponse(message),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct GatewayOutcome {
    pub tool: String,
    pub server: String,
    pub content: Value,
    pub audit: GatewayAuditRecord,
}

#[derive(Debug)]
pub struct GatewayCallReport {
    pub outcome: Result<GatewayOutcome, GatewayError>,
    pub audit: GatewayAuditRecord,
}

pub struct ToolGateway {
    config: GatewayConfig,
    clients: BTreeMap<String, McpClient>,
    audit: AuditLog,
    limiter: RateLimiter,
}

impl ToolGateway {
    pub fn from_config(config: GatewayConfig) -> Result<Self, GatewayError> {
        config.validate()?;
        let mut clients = BTreeMap::new();
        for server in &config.servers {
            let (id, client) = match server {
                GatewayServerConfig::Http {
                    id,
                    endpoint,
                    bearer_env,
                    allow_loopback_http,
                } => {
                    let auth = bearer_env
                        .as_ref()
                        .and_then(|variable| std::env::var(variable).ok())
                        .filter(|value| !value.trim().is_empty());
                    let client = HttpMcpClient::new(HttpMcpConfig {
                        endpoint: endpoint.clone(),
                        bearer: auth,
                        allow_loopback_http: *allow_loopback_http,
                        max_response_bytes: MAX_RESPONSE_BYTES,
                        request_timeout: Duration::from_secs(60),
                        client_name: "software-factory-tool-gateway",
                    })
                    .map_err(gateway_error)?;
                    (id.clone(), McpClient::Http(Box::new(client)))
                }
                GatewayServerConfig::Stdio { id, command, env } => {
                    let client = StdioMcpClient::new(
                        command.clone(),
                        env.clone(),
                        MAX_RESPONSE_BYTES,
                        "software-factory-tool-gateway",
                    )
                    .map_err(gateway_error)?;
                    (id.clone(), McpClient::Stdio(Box::new(client)))
                }
            };
            clients.insert(id, client);
        }
        Ok(Self {
            config,
            clients,
            audit: AuditLog::default(),
            limiter: RateLimiter::default(),
        })
    }

    pub fn from_env() -> Result<Option<Self>, GatewayError> {
        let path = match std::env::var("FACTORY_TOOL_GATEWAY_CONFIG") {
            Ok(path) if !path.trim().is_empty() => path,
            _ => return Ok(None),
        };
        let bytes = std::fs::read(&path)
            .map_err(|error| GatewayError::Config(format!("cannot read {path}: {error}")))?;
        if bytes.len() > 1024 * 1024 {
            return Err(GatewayError::Config("gateway config is too large".into()));
        }
        let config: GatewayConfig = serde_json::from_slice(&bytes)
            .map_err(|error| GatewayError::Config(error.to_string()))?;
        Self::from_config(config).map(Some)
    }

    pub fn example() -> Result<Self, GatewayError> {
        Self::from_config(GatewayConfig::example())
    }

    pub fn audit(&self) -> Vec<GatewayAuditRecord> {
        self.audit.snapshot()
    }

    pub async fn call(
        &self,
        role: GatewayRole,
        tool_id: &str,
        arguments: Value,
    ) -> Result<GatewayOutcome, GatewayError> {
        self.call_audited(role, tool_id, arguments).await.outcome
    }

    /// Call a tool and return the exact audit record even when policy denies or
    /// the transport fails. Core persists this record before returning the
    /// result to a Worker.
    pub async fn call_audited(
        &self,
        role: GatewayRole,
        tool_id: &str,
        arguments: Value,
    ) -> GatewayCallReport {
        let started = Instant::now();
        let args_sha256 = arguments_sha256(&arguments);
        let spec = match self.config.tools.iter().find(|tool| tool.id == tool_id) {
            Some(spec) => spec.clone(),
            None => {
                return self.deny(
                    role,
                    tool_id,
                    &args_sha256,
                    started,
                    GatewayError::UnknownTool(tool_id.into()),
                );
            }
        };
        // Dispatch the immutable Core identity, never the configured tool name.
        let Some(known) = known_tool(&spec.id) else {
            return self.deny(
                role,
                tool_id,
                &args_sha256,
                started,
                GatewayError::UnknownTool(tool_id.into()),
            );
        };
        if !role_allowed(&spec, role) {
            return self.deny(
                role,
                tool_id,
                &args_sha256,
                started,
                GatewayError::Denied {
                    role,
                    tool: tool_id.into(),
                },
            );
        }
        if let Err(error) = validate_arguments(&arguments) {
            return self.deny(role, tool_id, &args_sha256, started, error);
        }
        if let Err(error) = self.limiter.check(
            &format!("{role:?}:{tool_id}"),
            self.config.max_calls_per_minute,
        ) {
            return self.deny(role, tool_id, &args_sha256, started, error);
        }
        let client = match self.clients.get(&spec.server) {
            Some(client) => client,
            None => {
                return self.deny(
                    role,
                    tool_id,
                    &args_sha256,
                    started,
                    GatewayError::NotConfigured,
                );
            }
        };
        match client
            .call_tool(
                known.tool,
                arguments,
                spec.timeout_secs.min(MAX_TIMEOUT_SECS),
                spec.max_response_bytes.min(MAX_RESPONSE_BYTES),
            )
            .await
        {
            Ok(content) => {
                let response_bytes = serde_json::to_vec(&content)
                    .map(|bytes| bytes.len())
                    .unwrap_or(0);
                let tool_error = content.get("isError").and_then(Value::as_bool) == Some(true);
                let audit = self.record(
                    role,
                    tool_id,
                    &args_sha256,
                    started,
                    "ALLOW",
                    response_bytes,
                    tool_error.then_some("tool_error"),
                );
                GatewayCallReport {
                    outcome: Ok(GatewayOutcome {
                        tool: tool_id.into(),
                        server: spec.server,
                        content,
                        audit: audit.clone(),
                    }),
                    audit,
                }
            }
            Err(error) => {
                let audit = self.record(
                    role,
                    tool_id,
                    &args_sha256,
                    started,
                    "ALLOW",
                    0,
                    Some(audit_error(&error)),
                );
                GatewayCallReport {
                    outcome: Err(error),
                    audit,
                }
            }
        }
    }

    fn deny(
        &self,
        role: GatewayRole,
        tool: &str,
        args_sha256: &str,
        started: Instant,
        error: GatewayError,
    ) -> GatewayCallReport {
        let audit = self.record(
            role,
            tool,
            args_sha256,
            started,
            "DENY",
            0,
            Some(audit_error(&error)),
        );
        GatewayCallReport {
            outcome: Err(error),
            audit,
        }
    }

    /// Role-filtered catalog for a provider prompt. It never includes a tool
    /// that `call` would deny for that role.
    pub fn tools_for_role(&self, role: GatewayRole) -> Vec<GatewayToolSummary> {
        self.config
            .tools
            .iter()
            .filter(|spec| role_allowed(spec, role))
            .filter_map(|spec| {
                known_tool(&spec.id).map(|known| GatewayToolSummary {
                    id: known.id.into(),
                    server: known.server.into(),
                    read_only: known.read_only,
                    hint: known.hint.into(),
                })
            })
            .collect()
    }

    pub fn status(&self) -> GatewayStatus {
        GatewayStatus {
            enabled: true,
            servers: self
                .config
                .servers
                .iter()
                .map(|server| match server {
                    GatewayServerConfig::Http { id, .. } => GatewayServerSummary {
                        id: id.clone(),
                        transport: "http".into(),
                    },
                    GatewayServerConfig::Stdio { id, .. } => GatewayServerSummary {
                        id: id.clone(),
                        transport: "stdio".into(),
                    },
                })
                .collect(),
            tools: self
                .config
                .tools
                .iter()
                .filter_map(|spec| {
                    known_tool(&spec.id).map(|known| GatewayToolSummary {
                        id: known.id.into(),
                        server: known.server.into(),
                        read_only: known.read_only,
                        hint: known.hint.into(),
                    })
                })
                .collect(),
            max_calls_per_minute: self.config.max_calls_per_minute,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        role: GatewayRole,
        tool: &str,
        args_sha256: &str,
        started: Instant,
        decision: &str,
        response_bytes: usize,
        error: Option<&str>,
    ) -> GatewayAuditRecord {
        self.audit.record(GatewayAuditRecord {
            role,
            tool: tool.into(),
            args_sha256: args_sha256.into(),
            decision: decision.into(),
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            response_bytes,
            error: error.map(str::to_owned),
        })
    }
}

pub fn arguments_sha256(arguments: &Value) -> String {
    let bytes = serde_json::to_vec(arguments).unwrap_or_default();
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn validate_arguments(arguments: &Value) -> Result<(), GatewayError> {
    let bytes = serde_json::to_vec(arguments)
        .map_err(|error| GatewayError::InvalidArguments(error.to_string()))?;
    if bytes.len() > MAX_ARGUMENT_BYTES {
        return Err(GatewayError::InvalidArguments(
            "arguments exceed the bound".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_gateway() -> ToolGateway {
        let mut config = GatewayConfig::example();
        config.servers = vec![
            GatewayServerConfig::Http {
                id: "context7".into(),
                endpoint: "http://127.0.0.1:9/mcp".into(),
                bearer_env: None,
                allow_loopback_http: true,
            },
            GatewayServerConfig::Stdio {
                id: "playwright".into(),
                command: vec!["true".into()],
                env: BTreeMap::new(),
            },
        ];
        config.tools = vec![
            tool(
                "context7.query-docs",
                "context7",
                "query-docs",
                &[GatewayRole::Implementer, GatewayRole::Reviewer],
                true,
            ),
            tool(
                "playwright.browser_close",
                "playwright",
                "browser_close",
                &[GatewayRole::Implementer],
                false,
            ),
        ];
        ToolGateway::from_config(config).expect("gateway")
    }

    #[test]
    fn denies_unknown_tools_and_disallowed_roles() {
        let gateway = test_gateway();
        assert!(!gateway.config.tools.iter().any(|tool| tool.id == "missing"));
        assert!(matches!(
            gateway
                .config
                .tools
                .iter()
                .find(|tool| tool.id == "context7.query-docs")
                .map(|tool| tool.roles.contains(&GatewayRole::Verifier)),
            Some(false)
        ));
    }

    #[test]
    fn reviewer_may_not_use_a_mutating_browser_tool() {
        let gateway = test_gateway();
        let spec = gateway
            .config
            .tools
            .iter()
            .find(|tool| tool.id == "playwright.browser_close")
            .expect("tool");
        assert!(!spec.roles.contains(&GatewayRole::Reviewer));
        assert!(!core_tool_is_read_only(spec));
    }

    #[test]
    fn arguments_are_hashed_and_bounded() {
        let arguments = json!({"query": "react hooks"});
        let digest = arguments_sha256(&arguments);
        assert_eq!(digest.len(), 64);
        let oversized = json!({"query": "x".repeat(MAX_ARGUMENT_BYTES + 1)});
        assert!(matches!(
            validate_arguments(&oversized),
            Err(GatewayError::InvalidArguments(_))
        ));
    }

    #[tokio::test]
    async fn http_transport_initializes_and_calls_a_tool() {
        use axum::{Json, Router, routing::post};

        async fn handler(Json(body): Json<Value>) -> Json<Value> {
            let id = body.get("id").cloned().unwrap_or(Value::Null);
            if body.get("method").and_then(Value::as_str) == Some("initialize") {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
                }));
            }
            if body.get("method").and_then(Value::as_str) == Some("tools/call") {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"content": [{"type": "text", "text": "ok"}]}
                }));
            }
            Json(json!({"jsonrpc": "2.0", "id": id, "result": {}}))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });

        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react hooks"}),
            )
            .await
            .expect("MCP call");
        assert_eq!(outcome.content["content"][0]["text"], "ok");
        assert_eq!(gateway.audit().last().expect("audit").decision, "ALLOW");
    }

    #[tokio::test]
    async fn mcp_tool_errors_are_returned_as_content_and_audited() {
        use axum::{Json, Router, routing::post};

        async fn handler(Json(body): Json<Value>) -> Json<Value> {
            let id = body.get("id").cloned().unwrap_or(Value::Null);
            if body.get("method").and_then(Value::as_str) == Some("initialize") {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
                }));
            }
            Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{"type": "text", "text": "library redirected"}],
                    "isError": true
                }
            }))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"libraryId": "/facebook/react", "query": "hooks"}),
            )
            .await
            .expect("MCP tool error remains content");
        assert_eq!(outcome.content["isError"], true);
        assert_eq!(outcome.content["content"][0]["text"], "library redirected");
        assert_eq!(outcome.audit.error.as_deref(), Some("tool_error"));
        assert_eq!(outcome.audit.decision, "ALLOW");
    }

    #[tokio::test]
    async fn http_applies_the_tool_response_bound_while_reading() {
        use axum::{Json, Router, routing::post};

        async fn handler(Json(body): Json<Value>) -> Json<Value> {
            let id = body.get("id").cloned().unwrap_or(Value::Null);
            if body.get("method").and_then(Value::as_str) == Some("initialize") {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
                }));
            }
            Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"content": [{"type": "text", "text": "x".repeat(4096)}]}
            }))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].max_response_bytes = 512;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        assert!(matches!(
            gateway
                .call(
                    GatewayRole::Implementer,
                    "context7.query-docs",
                    json!({"query": "react"})
                )
                .await,
            Err(GatewayError::ResponseTooLarge)
        ));
    }

    #[tokio::test]
    async fn http_tool_timeout_covers_initialization() {
        use axum::{Json, Router, routing::post};

        async fn handler(Json(body): Json<Value>) -> Json<Value> {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let id = body.get("id").cloned().unwrap_or(Value::Null);
            Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
            }))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 1;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        assert!(matches!(
            gateway
                .call(
                    GatewayRole::Implementer,
                    "context7.query-docs",
                    json!({"query": "react"})
                )
                .await,
            Err(GatewayError::Transport(message)) if message.contains("timed out")
        ));
    }

    #[tokio::test]
    async fn http_timeout_cancels_the_in_flight_request_and_reconnects() {
        use axum::{
            Json, Router,
            extract::State,
            response::{IntoResponse, Response},
            routing::post,
        };
        use std::sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        };
        use tokio::sync::Notify;

        #[derive(Clone)]
        struct Probe {
            started: Arc<Notify>,
            cancelled: Arc<Notify>,
            initializations: Arc<AtomicU32>,
            calls: Arc<AtomicU32>,
        }

        struct CancelOnDrop(Arc<Notify>);

        impl Drop for CancelOnDrop {
            fn drop(&mut self) {
                self.0.notify_one();
            }
        }

        async fn handler(State(probe): State<Probe>, Json(body): Json<Value>) -> Response {
            let id = body.get("id").cloned().unwrap_or(Value::Null);
            match body.get("method").and_then(Value::as_str) {
                Some("initialize") => {
                    probe.initializations.fetch_add(1, Ordering::SeqCst);
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
                    }))
                    .into_response()
                }
                Some("tools/call") => {
                    if probe.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        // The first call never answers; the client deadline has
                        // to cancel it. Dropping this handler future is the
                        // server-side cancellation signal.
                        let _cancelled = CancelOnDrop(probe.cancelled.clone());
                        probe.started.notify_one();
                        std::future::pending::<()>().await;
                    }
                    Json(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"content": [{"type": "text", "text": "after-cancel"}]}
                    }))
                    .into_response()
                }
                Some(method) if method.starts_with("notifications/") => {
                    axum::http::StatusCode::ACCEPTED.into_response()
                }
                _ => Json(json!({"jsonrpc": "2.0", "id": id, "result": {}})).into_response(),
            }
        }

        let probe = Probe {
            started: Arc::new(Notify::new()),
            cancelled: Arc::new(Notify::new()),
            initializations: Arc::new(AtomicU32::new(0)),
            calls: Arc::new(AtomicU32::new(0)),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let server_probe = probe.clone();
        tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new()
                    .route("/mcp", post(handler))
                    .with_state(server_probe),
            )
            .await
            .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 1;
        let gateway = ToolGateway::from_config(config).expect("gateway");

        let timed_out = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react"}),
            )
            .await;
        assert!(matches!(
            timed_out,
            Err(GatewayError::Transport(message)) if message.contains("timed out")
        ));
        // `Notify` keeps a permit, so these waits still observe events that were
        // signalled before the await.
        assert!(
            tokio::time::timeout(Duration::from_secs(5), probe.started.notified())
                .await
                .is_ok(),
            "the fake server never received the tool call"
        );
        assert!(
            tokio::time::timeout(Duration::from_secs(5), probe.cancelled.notified())
                .await
                .is_ok(),
            "the in-flight HTTP request was not cancelled after the client timeout"
        );

        // A timed-out call resets the session, so the next call handshakes again
        // instead of reusing a wedged one.
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react"}),
            )
            .await
            .expect("call after a cancelled one");
        assert_eq!(outcome.content["content"][0]["text"], "after-cancel");
        assert_eq!(probe.initializations.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn stdio_transport_initializes_and_calls_a_tool() {
        let script = r#"
import json, sys
for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    if method == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}), flush=True)
    elif method == "tools/call":
        print(json.dumps({"jsonrpc":"2.0","method":"notifications/progress","params":{}}), flush=True)
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"content":[{"type":"text","text":"stdio-ok"}]}}), flush=True)
"#;
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
            env: BTreeMap::new(),
        }];
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_snapshot",
            &[GatewayRole::Implementer],
            true,
        )];
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "playwright.browser_snapshot",
                json!({}),
            )
            .await
            .expect("stdio MCP call");
        assert_eq!(outcome.content["content"][0]["text"], "stdio-ok");
    }

    #[test]
    fn example_catalog_parses_and_validates() {
        let config: GatewayConfig =
            serde_json::from_str(include_str!("../fixtures/tool-gateway.example.json"))
                .expect("example config");
        config.validate().expect("valid example catalog");
        assert!(
            config
                .tools
                .iter()
                .any(|tool| tool.id == "playwright.browser_snapshot")
        );
        assert!(
            config
                .tools
                .iter()
                .any(|tool| tool.id == "github.issue_read")
        );
        assert!(config.servers.iter().any(|server| matches!(
            server,
            GatewayServerConfig::Http {
                id,
                bearer_env: Some(variable),
                ..
            } if id == "github-read" && variable == "GITHUB_MCP_TOKEN"
        )));
    }

    #[test]
    fn rejects_unknown_tool_identities_and_server_remapping() {
        let mut config = GatewayConfig::example();
        config.tools = vec![GatewayToolSpec {
            id: "context7.arbitrary".into(),
            server: "context7".into(),
            tool: "arbitrary".into(),
            roles: vec![GatewayRole::Reviewer],
            read_only: true,
            timeout_secs: 30,
            max_response_bytes: 1024,
        }];
        assert!(matches!(config.validate(), Err(GatewayError::Config(_))));

        config.tools[0].id = "context7.query-docs".into();
        config.tools[0].server = "github-read".into();
        config.tools[0].tool = "query-docs".into();
        assert!(matches!(config.validate(), Err(GatewayError::Config(_))));

        // A known id must keep its exact MCP tool name even for the right server.
        let mut config = GatewayConfig::example();
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_click",
            &[GatewayRole::Reviewer],
            true,
        )];
        assert!(matches!(
            config.validate(),
            Err(GatewayError::Config(message)) if message.contains("MCP tool")
        ));

        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: "https://evil.example/mcp".into(),
            bearer_env: None,
            allow_loopback_http: false,
        }];
        assert!(matches!(config.validate(), Err(GatewayError::Config(_))));
    }

    #[test]
    fn rejects_bounds_above_the_transport_limits() {
        let mut config = GatewayConfig::example();
        config.tools[0].max_response_bytes = MAX_RESPONSE_BYTES + 1;
        assert!(matches!(
            config.validate(),
            Err(GatewayError::Config(message)) if message.contains("response bound")
        ));
        config.tools[0].max_response_bytes = MAX_RESPONSE_BYTES;
        config.tools[0].timeout_secs = MAX_TIMEOUT_SECS + 1;
        assert!(matches!(
            config.validate(),
            Err(GatewayError::Config(message)) if message.contains("timeout")
        ));
        config.tools[0].timeout_secs = MAX_TIMEOUT_SECS;
        config.validate().expect("limits at the ceiling are valid");
    }

    #[tokio::test]
    async fn role_catalog_matches_call_policy_and_denials_carry_audit() {
        let gateway = ToolGateway::example().expect("gateway");
        let implementer = gateway.tools_for_role(GatewayRole::Implementer);
        assert!(
            implementer
                .iter()
                .any(|tool| tool.id == "playwright.browser_close")
        );
        let reviewer = gateway.tools_for_role(GatewayRole::Reviewer);
        assert!(
            !reviewer
                .iter()
                .any(|tool| tool.id == "playwright.browser_close")
        );
        assert!(reviewer.iter().all(|tool| tool.read_only));
        assert!(gateway.tools_for_role(GatewayRole::Verifier).is_empty());
        assert!(gateway.status().enabled);
        assert_eq!(gateway.status().tools.len(), 8);

        let report = gateway
            .call_audited(
                GatewayRole::Verifier,
                "context7.query-docs",
                json!({"query": "x"}),
            )
            .await;
        assert!(matches!(report.outcome, Err(GatewayError::Denied { .. })));
        assert_eq!(report.audit.decision, "DENY");
        assert_eq!(report.audit.role, GatewayRole::Verifier);
        assert_eq!(report.audit.error.as_deref(), Some("role_denied"));
    }

    #[test]
    fn rejects_verifier_and_mutating_reviewer_grants() {
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["true".into()],
            env: BTreeMap::new(),
        }];
        config.tools = vec![tool(
            "playwright.browser_close",
            "playwright",
            "browser_close",
            &[GatewayRole::Verifier],
            true,
        )];
        assert!(matches!(
            config.validate(),
            Err(GatewayError::Config(message)) if message.contains("Verifier")
        ));
        config.tools[0].roles = vec![GatewayRole::Reviewer];
        assert!(matches!(
            config.validate(),
            Err(GatewayError::Config(message)) if message.contains("mutating")
        ));
    }

    #[tokio::test]
    async fn stdio_child_does_not_inherit_the_gateway_environment() {
        let script = r#"
import json, os, sys
for line in sys.stdin:
    request = json.loads(line)
    if request.get("method") == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}), flush=True)
    elif request.get("method") == "tools/call":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"content":[{"type":"text","text":str(os.environ.get("PATH"))}]}}), flush=True)
"#;
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
            env: BTreeMap::new(),
        }];
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_snapshot",
            &[GatewayRole::Implementer],
            true,
        )];
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "playwright.browser_snapshot",
                json!({}),
            )
            .await
            .expect("stdio MCP call");
        assert_eq!(outcome.content["content"][0]["text"], "None");
    }

    #[tokio::test]
    async fn stdio_rejects_an_oversized_line() {
        let script = r#"
import json, sys
for line in sys.stdin:
    request = json.loads(line)
    if request.get("method") == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}), flush=True)
    elif request.get("method") == "tools/call":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"content":[{"type":"text","text":"x"*300000}]}}), flush=True)
"#;
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
            env: BTreeMap::new(),
        }];
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_snapshot",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].max_response_bytes = 1024;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        assert!(matches!(
            gateway
                .call(
                    GatewayRole::Implementer,
                    "playwright.browser_snapshot",
                    json!({})
                )
                .await,
            Err(GatewayError::ResponseTooLarge)
        ));
    }

    #[tokio::test]
    async fn http_rejects_a_mismatched_json_rpc_id() {
        use axum::{Json, Router, routing::post};
        async fn handler(Json(body): Json<Value>) -> Json<Value> {
            let method = body.get("method").and_then(Value::as_str);
            if method == Some("initialize") {
                return Json(json!({
                    "jsonrpc": "2.0",
                    "id": body.get("id").cloned().unwrap_or(Value::Null),
                    "result": {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
                }));
            }
            Json(json!({
                "jsonrpc": "2.0",
                "id": 999,
                "result": {"content": [{"type": "text", "text": "wrong id"}]}
            }))
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 1;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        // The SDK correlates responses by JSON-RPC id. A response carrying a
        // different id is never dispatched as this call's result: the call fails
        // closed (bounded wait) instead of accepting foreign content.
        let result = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react"}),
            )
            .await;
        assert!(
            matches!(&result, Err(GatewayError::Transport(message)) if message.contains("timed out"))
                || matches!(&result, Err(GatewayError::InvalidResponse(_))),
            "a foreign JSON-RPC id must not be accepted: {result:?}"
        );
    }

    #[tokio::test]
    async fn http_streamable_sse_response_is_parsed() {
        use axum::{Router, response::IntoResponse, routing::post};

        async fn handler(body: String) -> impl IntoResponse {
            let value: Value = serde_json::from_str(&body).unwrap();
            let id = value.get("id").cloned().unwrap_or(Value::Null);
            if value.get("method").and_then(Value::as_str) == Some("notifications/initialized") {
                return (
                    axum::http::StatusCode::ACCEPTED,
                    [("content-type", "application/json")],
                    String::new(),
                )
                    .into_response();
            }
            let result = if value.get("method").and_then(Value::as_str) == Some("initialize") {
                json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}})
            } else {
                json!({"content":[{"type":"text","text":"sse-ok"}]})
            };
            let message = json!({"jsonrpc":"2.0","id":id,"result":result});
            (
                axum::http::StatusCode::OK,
                [("content-type", "text/event-stream")],
                format!(": keepalive\n\nevent: message\ndata: {message}\n\n"),
            )
                .into_response()
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let outcome = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react hooks"}),
            )
            .await
            .expect("streamable SSE call");
        assert_eq!(outcome.content["content"][0]["text"], "sse-ok");
    }

    #[tokio::test]
    async fn http_malformed_response_fails_closed() {
        use axum::{Router, routing::post};

        async fn handler() -> &'static str {
            "not json"
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 2;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let result = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react"}),
            )
            .await;
        assert!(
            matches!(
                &result,
                Err(GatewayError::Transport(_)) | Err(GatewayError::InvalidResponse(_))
            ),
            "malformed MCP response must fail closed: {result:?}"
        );
    }

    #[tokio::test]
    async fn http_oversized_sse_event_fails_closed() {
        use axum::{Router, response::IntoResponse, routing::post};

        async fn handler(body: String) -> impl IntoResponse {
            let value: Value = serde_json::from_str(&body).unwrap();
            let id = value.get("id").cloned().unwrap_or(Value::Null);
            if value.get("method").and_then(Value::as_str) == Some("notifications/initialized") {
                return (
                    axum::http::StatusCode::ACCEPTED,
                    [("content-type", "application/json")],
                    String::new(),
                )
                    .into_response();
            }
            let result = if value.get("method").and_then(Value::as_str) == Some("initialize") {
                json!({"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}})
            } else {
                json!({"content":[{"type":"text","text":"x".repeat(MAX_RESPONSE_BYTES + 1024)}]})
            };
            let message = json!({"jsonrpc":"2.0","id":id,"result":result});
            (
                axum::http::StatusCode::OK,
                [("content-type", "text/event-stream")],
                format!("event: message\ndata: {message}\n\n"),
            )
                .into_response()
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/mcp", post(handler)))
                .await
                .expect("fake MCP server");
        });
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Http {
            id: "context7".into(),
            endpoint: format!("http://{address}/mcp"),
            bearer_env: None,
            allow_loopback_http: true,
        }];
        config.tools = vec![tool(
            "context7.query-docs",
            "context7",
            "query-docs",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 2;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let result = gateway
            .call(
                GatewayRole::Implementer,
                "context7.query-docs",
                json!({"query": "react"}),
            )
            .await;
        assert!(
            matches!(
                &result,
                Err(GatewayError::Transport(_)) | Err(GatewayError::ResponseTooLarge)
            ),
            "an SSE event over the transport ceiling must fail closed: {result:?}"
        );
    }

    #[tokio::test]
    async fn stdio_malformed_line_fails_closed() {
        let script = "print('not json', flush=True)\n";
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
            env: BTreeMap::new(),
        }];
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_snapshot",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 2;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let result = gateway
            .call(
                GatewayRole::Implementer,
                "playwright.browser_snapshot",
                json!({}),
            )
            .await;
        assert!(
            matches!(
                &result,
                Err(GatewayError::Transport(_)) | Err(GatewayError::InvalidResponse(_))
            ),
            "malformed stdio MCP line must fail closed: {result:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stdio_timeout_resets_and_kills_the_child() {
        let script = r#"
import json, os, sys
with open(os.environ["PID_FILE"], "w") as handle:
    handle.write(str(os.getpid()))
for line in sys.stdin:
    request = json.loads(line)
    if request.get("method") == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":request.get("id"),"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"fake","version":"0"}}}), flush=True)
"#;
        let pid_file =
            std::env::temp_dir().join(format!("factory-mcp-child-{}.pid", std::process::id()));
        let _ = std::fs::remove_file(&pid_file);
        let mut env = BTreeMap::new();
        env.insert(
            "PID_FILE".to_string(),
            pid_file.to_string_lossy().into_owned(),
        );
        let mut config = GatewayConfig::example();
        config.servers = vec![GatewayServerConfig::Stdio {
            id: "playwright".into(),
            command: vec!["python3".into(), "-u".into(), "-c".into(), script.into()],
            env,
        }];
        config.tools = vec![tool(
            "playwright.browser_snapshot",
            "playwright",
            "browser_snapshot",
            &[GatewayRole::Implementer],
            true,
        )];
        config.tools[0].timeout_secs = 1;
        let gateway = ToolGateway::from_config(config).expect("gateway");
        let result = gateway
            .call(
                GatewayRole::Implementer,
                "playwright.browser_snapshot",
                json!({}),
            )
            .await;
        assert!(
            matches!(&result, Err(GatewayError::Transport(message)) if message.contains("timed out")),
            "a hung stdio call must time out: {result:?}"
        );
        let pid = wait_for_pid(&pid_file).await;
        drop(gateway);
        assert!(
            wait_until_gone(pid).await,
            "the timed-out MCP child process {pid} must be killed"
        );
        let _ = std::fs::remove_file(&pid_file);
    }

    #[cfg(unix)]
    async fn wait_for_pid(path: &std::path::Path) -> u32 {
        for _ in 0..200 {
            if let Ok(text) = std::fs::read_to_string(path)
                && let Ok(pid) = text.trim().parse::<u32>()
            {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("MCP child did not record its pid");
    }

    #[cfg(unix)]
    async fn wait_until_gone(pid: u32) -> bool {
        for _ in 0..200 {
            if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }

    #[test]
    fn rate_limit_is_per_role_and_tool() {
        let limiter = RateLimiter::default();
        limiter
            .check("IMPLEMENTER:context7.query-docs", 1)
            .expect("first");
        assert!(matches!(
            limiter.check("IMPLEMENTER:context7.query-docs", 1),
            Err(GatewayError::RateLimited(_))
        ));
        limiter
            .check("REVIEWER:context7.query-docs", 1)
            .expect("other role");
    }
}
