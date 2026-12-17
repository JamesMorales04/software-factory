//! Bounded capability probe for a declared `(provider, model)` route.
//!
//! This is the only path that may set `verified_*` on an agent model
//! capability. It performs two minimal OpenAI-compatible calls:
//!
//! 1. a structured-output request that must return `{"status":"ok"}`;
//! 2. a forced tool-call request that must call the probe function with
//!    `{"token":"ok"}`.
//!
//! Both outcomes, including failure, become durable evidence. Transport and
//! HTTP failures are returned as a `FAILED` outcome, not retried and not
//! treated as verified. No prompt, provider response body or credential is
//! stored; only bounded status codes and response digests.
//!
//! Decision mechanism: `DETERMINISTIC`. The probe is a diagnostic; it grants no
//! authority or model call envelope for Campaign work.

use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::agent_roles::{AgentCapabilityProbeStatus, AgentRoleError};

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(30);
/// Diagnostic output bound, not a product token cap. The probe must be cheap.
pub const PROBE_MAX_OUTPUT_TOKENS: u32 = 256;
pub const PROBE_MAX_CALLS: u32 = 2;
pub const PROBE_MAX_INPUT_TOKENS: u64 = 8_192;
pub const PROBE_MAX_OUTPUT_TOKENS_TOTAL: u64 = 512;
pub const PROBE_AUTHORIZATION_TTL_SECS: i64 = 300;
pub const PROBE_LEASE_TTL_SECS: i64 = 120;
pub const MAX_PROBE_RESPONSE_BYTES: usize = 256 * 1024;
pub const PROBE_TOOL_NAME: &str = "factory_capability_probe";
pub const PROBE_MAX_DETAIL_CHARS: usize = 1_024;

#[derive(Clone, PartialEq, Eq)]
pub struct CapabilityProbeConfig {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub credential: String,
    pub input_micros_per_million: u64,
    pub output_micros_per_million: u64,
    pub timeout: Duration,
    pub allow_loopback_http: bool,
    pub test_upstream_hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityProbeOutcome {
    pub request_digest: String,
    pub status: AgentCapabilityProbeStatus,
    pub structured_output_passed: bool,
    pub tool_calls_passed: bool,
    pub calls: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
    pub usage_known: bool,
    pub response_digest: String,
    pub detail: String,
    pub started_at: String,
    pub completed_at: String,
}

#[derive(Debug, Clone)]
struct Check {
    passed: bool,
    code: &'static str,
    response_sha256: Option<String>,
    input_tokens: u64,
    output_tokens: u64,
    usage_known: bool,
}

pub async fn run_capability_probe(
    config: &CapabilityProbeConfig,
) -> Result<CapabilityProbeOutcome, AgentRoleError> {
    validate_config(config)?;
    let started_at = chrono::Utc::now().to_rfc3339();
    let structured_body = structured_body(&config.model);
    let tool_body = tool_body(&config.model);
    let request_digest = sha256_hex(
        crate::agent_handoff::canonical_json(&json!({
            "provider": config.provider,
            "model": config.model,
            "structured": structured_body,
            "tools": tool_body,
        }))
        .as_bytes(),
    );
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if !config.timeout.is_zero() {
        builder = builder.timeout(config.timeout);
    }
    let client = builder
        .build()
        .map_err(|_| AgentRoleError::CapabilityProbeUnavailable("probe HTTP client".into()))?;

    let structured = post_check(&client, config, &structured_body, true).await;
    let tools = post_check(&client, config, &tool_body, false).await;
    let status = match (structured.passed, tools.passed) {
        (true, true) => AgentCapabilityProbeStatus::Passed,
        (false, false) => AgentCapabilityProbeStatus::Failed,
        _ => AgentCapabilityProbeStatus::Partial,
    };
    let completed_at = chrono::Utc::now().to_rfc3339();
    let input_tokens = structured.input_tokens.saturating_add(tools.input_tokens);
    let output_tokens = structured.output_tokens.saturating_add(tools.output_tokens);
    let cost_micros = probe_cost_micros(
        input_tokens,
        output_tokens,
        config.input_micros_per_million,
        config.output_micros_per_million,
    );
    let usage_known = structured.usage_known && tools.usage_known;
    let response_digest = sha256_hex(
        format!(
            "{}:{}",
            structured.response_sha256.as_deref().unwrap_or("none"),
            tools.response_sha256.as_deref().unwrap_or("none")
        )
        .as_bytes(),
    );
    let detail = bounded(
        &format!("structured={};tools={}", structured.code, tools.code),
        PROBE_MAX_DETAIL_CHARS,
    );
    Ok(CapabilityProbeOutcome {
        request_digest,
        status,
        structured_output_passed: structured.passed,
        tool_calls_passed: tools.passed,
        calls: PROBE_MAX_CALLS,
        input_tokens,
        output_tokens,
        cost_micros,
        usage_known,
        response_digest,
        detail,
        started_at,
        completed_at,
    })
}

async fn post_check(
    client: &reqwest::Client,
    config: &CapabilityProbeConfig,
    body: &Value,
    structured: bool,
) -> Check {
    let response = client
        .post(format!(
            "{}/chat/completions",
            config.base_url.trim_end_matches('/')
        ))
        .bearer_auth(&config.credential)
        .header("x-opencode-session", "factory-agent-capability-probe")
        .json(body)
        .send()
        .await;
    let response = match response {
        Ok(response) => response,
        Err(_) => return failed("TRANSPORT_ERROR"),
    };
    let status = response.status();
    if !status.is_success() {
        return failed(match status.as_u16() {
            401 => "HTTP_401",
            403 => "HTTP_403",
            404 => "HTTP_404",
            429 => "HTTP_429",
            _ => "HTTP_ERROR",
        });
    }
    let (raw, truncated) = match read_body(response, MAX_PROBE_RESPONSE_BYTES).await {
        Ok(value) => value,
        Err(_) => return failed("RESPONSE_READ_ERROR"),
    };
    if truncated {
        return failed("RESPONSE_TOO_LARGE");
    }
    let value: Value = match serde_json::from_slice(&raw) {
        Ok(value) => value,
        Err(_) => return failed("INVALID_RESPONSE_JSON"),
    };
    let response_sha256 = Some(sha256_hex(&raw));
    let (input_tokens, output_tokens, usage_known) = response_usage(&value);
    let passed = if structured {
        structured_output_passes(&value)
    } else {
        tool_call_passes(&value)
    };
    if passed {
        Check {
            passed: true,
            code: "PASSED",
            response_sha256,
            input_tokens,
            output_tokens,
            usage_known,
        }
    } else {
        Check {
            passed: false,
            code: if structured {
                "STRUCTURED_OUTPUT_MISMATCH"
            } else {
                "TOOL_CALL_MISMATCH"
            },
            response_sha256,
            input_tokens,
            output_tokens,
            usage_known,
        }
    }
}

fn response_usage(value: &Value) -> (u64, u64, bool) {
    let input = value
        .pointer("/usage/prompt_tokens")
        .and_then(Value::as_u64);
    let output = value
        .pointer("/usage/completion_tokens")
        .and_then(Value::as_u64);
    match (input, output) {
        (Some(input), Some(output)) => (input, output, true),
        _ => (input.unwrap_or(0), output.unwrap_or(0), false),
    }
}

pub fn probe_cost_micros(
    input_tokens: u64,
    output_tokens: u64,
    input_micros_per_million: u64,
    output_micros_per_million: u64,
) -> u64 {
    let input = u128::from(input_tokens).saturating_mul(u128::from(input_micros_per_million));
    let output = u128::from(output_tokens).saturating_mul(u128::from(output_micros_per_million));
    let total = input.saturating_add(output);
    let micros = total.saturating_add(999_999) / 1_000_000;
    u64::try_from(micros).unwrap_or(u64::MAX)
}

fn structured_output_passes(value: &Value) -> bool {
    value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .and_then(|content| serde_json::from_str::<Value>(content).ok())
        .is_some_and(|content| content.get("status").and_then(Value::as_str) == Some("ok"))
}

fn tool_call_passes(value: &Value) -> bool {
    let Some(calls) = value
        .pointer("/choices/0/message/tool_calls")
        .and_then(Value::as_array)
    else {
        return false;
    };
    calls.iter().any(|call| {
        call.pointer("/function/name").and_then(Value::as_str) == Some(PROBE_TOOL_NAME)
            && call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .and_then(|arguments| serde_json::from_str::<Value>(arguments).ok())
                .is_some_and(|arguments| {
                    arguments.get("token").and_then(Value::as_str) == Some("ok")
                })
    })
}

fn failed(code: &'static str) -> Check {
    Check {
        passed: false,
        code,
        response_sha256: None,
        input_tokens: 0,
        output_tokens: 0,
        usage_known: false,
    }
}

fn structured_body(model: &str) -> Value {
    json!({
        "model": model,
        "temperature": 0,
        "max_tokens": PROBE_MAX_OUTPUT_TOKENS,
        "response_format": {"type": "json_object"},
        "messages": [
            {
                "role": "system",
                "content": "Return only the JSON object {\"status\":\"ok\"}."
            },
            {
                "role": "user",
                "content": "Run the Factory capability probe and return the required JSON."
            }
        ]
    })
}

fn tool_body(model: &str) -> Value {
    json!({
        "model": model,
        "temperature": 0,
        "max_tokens": PROBE_MAX_OUTPUT_TOKENS,
        "tools": [{
            "type": "function",
            "function": {
                "name": PROBE_TOOL_NAME,
                "description": "Return the Factory capability probe token.",
                "parameters": {
                    "type": "object",
                    "properties": {"token": {"type": "string", "enum": ["ok"]}},
                    "required": ["token"],
                    "additionalProperties": false
                }
            }
        }],
        "tool_choice": {
            "type": "function",
            "function": {"name": PROBE_TOOL_NAME}
        },
        "messages": [
            {
                "role": "system",
                "content": "Call the provided function with token \"ok\"."
            },
            {
                "role": "user",
                "content": "Run the Factory tool-call capability probe."
            }
        ]
    })
}

fn validate_config(config: &CapabilityProbeConfig) -> Result<(), AgentRoleError> {
    let url = reqwest::Url::parse(&config.base_url).map_err(|_| {
        AgentRoleError::CapabilityProbeUnavailable("model upstream URL is invalid".into())
    })?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().starts_with('/')
        || url.path().contains("..")
        || config.base_url.len() > 2048
    {
        return Err(AgentRoleError::CapabilityProbeUnavailable(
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
        return Err(AgentRoleError::CapabilityProbeUnavailable(
            "model upstream must use HTTPS outside loopback tests".into(),
        ));
    }
    if config.provider.trim().is_empty() || config.model.trim().is_empty() {
        return Err(AgentRoleError::CapabilityProbeUnavailable(
            "provider and model are required".into(),
        ));
    }
    if config.credential.len() < 16 {
        return Err(AgentRoleError::CapabilityProbeUnavailable(
            "provider credential is missing".into(),
        ));
    }
    Ok(())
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

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    #[derive(Clone)]
    struct Upstream {
        calls: Arc<Mutex<usize>>,
        structured_ok: bool,
        tools_ok: bool,
        delay_ms: u64,
        include_usage: bool,
    }

    async fn chat(
        axum::extract::State(state): axum::extract::State<Upstream>,
        axum::Json(body): axum::Json<Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        *state.calls.lock().await += 1;
        if state.delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(state.delay_ms)).await;
        }
        if body.get("tools").is_some() {
            if state.tools_ok {
                let usage = if state.include_usage {
                    json!({"prompt_tokens": 10, "completion_tokens": 5})
                } else {
                    Value::Null
                };
                return axum::Json(json!({
                    "choices": [{"message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_probe",
                            "type": "function",
                            "function": {
                                "name": PROBE_TOOL_NAME,
                                "arguments": "{\"token\":\"ok\"}"
                            }
                        }]
                    }}],
                    "usage": usage
                }))
                .into_response();
            }
            return axum::Json(json!({
                "choices": [{"message": {"role": "assistant", "content": "no tool"}}]
            }))
            .into_response();
        }
        if state.structured_ok {
            let usage = if state.include_usage {
                json!({"prompt_tokens": 10, "completion_tokens": 5})
            } else {
                Value::Null
            };
            axum::Json(json!({
                "choices": [{"message": {
                    "role": "assistant",
                    "content": "{\"status\":\"ok\"}"
                }}],
                "usage": usage
            }))
            .into_response()
        } else {
            axum::Json(json!({
                "choices": [{"message": {"role": "assistant", "content": "not json"}}]
            }))
            .into_response()
        }
    }

    async fn upstream(structured_ok: bool, tools_ok: bool) -> (String, Arc<Mutex<usize>>) {
        upstream_with_delay(structured_ok, tools_ok, 0).await
    }

    async fn upstream_without_usage() -> (String, Arc<Mutex<usize>>) {
        upstream_inner(true, true, 0, false).await
    }

    async fn upstream_with_delay(
        structured_ok: bool,
        tools_ok: bool,
        delay_ms: u64,
    ) -> (String, Arc<Mutex<usize>>) {
        upstream_inner(structured_ok, tools_ok, delay_ms, true).await
    }

    async fn upstream_inner(
        structured_ok: bool,
        tools_ok: bool,
        delay_ms: u64,
        include_usage: bool,
    ) -> (String, Arc<Mutex<usize>>) {
        let calls = Arc::new(Mutex::new(0));
        let app = axum::Router::new()
            .route("/v1/chat/completions", axum::routing::post(chat))
            .with_state(Upstream {
                calls: calls.clone(),
                structured_ok,
                tools_ok,
                delay_ms,
                include_usage,
            });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{address}/v1"), calls)
    }

    fn config(base_url: String) -> CapabilityProbeConfig {
        CapabilityProbeConfig {
            provider: "opencode-go".into(),
            model: "deepseek-v4.1-flash".into(),
            base_url,
            credential: "test-credential-1234567890".into(),
            input_micros_per_million: 150_000,
            output_micros_per_million: 600_000,
            timeout: Duration::from_secs(10),
            allow_loopback_http: true,
            test_upstream_hosts: Vec::new(),
        }
    }

    #[tokio::test]
    async fn passing_probe_verifies_both_capabilities() {
        let (url, calls) = upstream(true, true).await;
        let outcome = run_capability_probe(&config(url)).await.unwrap();
        assert_eq!(outcome.status, AgentCapabilityProbeStatus::Passed);
        assert!(outcome.structured_output_passed);
        assert!(outcome.tool_calls_passed);
        assert_eq!(outcome.request_digest.len(), 64);
        assert_eq!(outcome.response_digest.len(), 64);
        assert_eq!(outcome.calls, 2);
        assert_eq!(outcome.input_tokens, 20);
        assert_eq!(outcome.output_tokens, 10);
        assert!(outcome.usage_known);
        assert_eq!(outcome.cost_micros, 9);
        assert_eq!(*calls.lock().await, 2);
    }

    #[tokio::test]
    async fn partial_and_failed_probes_never_claim_full_verification() {
        let (url, _) = upstream(true, false).await;
        let partial = run_capability_probe(&config(url)).await.unwrap();
        assert_eq!(partial.status, AgentCapabilityProbeStatus::Partial);
        assert!(partial.structured_output_passed);
        assert!(!partial.tool_calls_passed);

        let (url, _) = upstream(false, false).await;
        let failed = run_capability_probe(&config(url)).await.unwrap();
        assert_eq!(failed.status, AgentCapabilityProbeStatus::Failed);
        assert!(!failed.structured_output_passed);
        assert!(!failed.tool_calls_passed);
    }

    #[tokio::test]
    async fn an_upstream_without_usage_cannot_support_application() {
        let (url, _) = upstream_without_usage().await;
        let outcome = run_capability_probe(&config(url)).await.unwrap();
        assert_eq!(outcome.status, AgentCapabilityProbeStatus::Passed);
        assert!(!outcome.usage_known);
        assert_eq!(outcome.input_tokens, 0);
        assert_eq!(outcome.output_tokens, 0);
        assert_eq!(outcome.cost_micros, 0);
    }

    #[tokio::test]
    async fn long_non_streaming_probe_within_its_diagnostic_bound_passes() {
        // No model/tool stall guard is implemented in S1. The only bound on the
        // diagnostic probe is its explicit Owner-action timeout, not a runtime
        // non-streaming model deadline.
        let (url, _) = upstream_with_delay(true, true, 250).await;
        let mut config = config(url);
        config.timeout = Duration::from_secs(2);
        let outcome = run_capability_probe(&config).await.unwrap();
        assert_eq!(outcome.status, AgentCapabilityProbeStatus::Passed);
    }

    #[test]
    fn malformed_or_plain_http_upstreams_are_rejected() {
        let mut invalid = config("http://example.com/v1".into());
        assert!(validate_config(&invalid).is_err());
        invalid.base_url = "http://127.0.0.1:1/v1?token=1".into();
        assert!(validate_config(&invalid).is_err());
        let mut short = config("http://127.0.0.1:1/v1".into());
        short.credential = "short".into();
        assert!(validate_config(&short).is_err());
    }
}
