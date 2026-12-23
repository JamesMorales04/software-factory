//! Durable, best-effort OTLP/HTTP log export for Factory events.
//!
//! The `events` ledger remains the source of truth. This module only reads it
//! in sequence order and exports sanitized log records through the
//! OpenTelemetry OTLP log SDK to the collector named by
//! `FACTORY_OTLP_ENDPOINT`. It never participates in Core authorization,
//! transactions or request handling. Exports use a bounded SQLite batch and a
//! bounded wake-up queue; a full queue drops only wake-up hints, which are
//! accounted for, because the next poll still reads the durable suffix. The
//! durable cursor advances only after the SDK reports a successful export, so a
//! restart resumes without replaying accepted records.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use http::{Request, Response};

use opentelemetry::logs::{AnyValue, Severity};
use opentelemetry::{
    InstrumentationScope, KeyValue,
    logs::{LogRecord as _, Logger as _, LoggerProvider as _},
};
use opentelemetry_http::{HttpClient, HttpError};
use opentelemetry_otlp::{LogExporter, Protocol, RetryPolicy, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::{
    Resource,
    logs::{LogBatch, LogExporter as _, SdkLoggerProvider},
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{mpsc, watch};

use crate::{
    db::{Database, EVENTS_PAGE_MAX},
    otel_sink::StageSignalSink,
    stage_telemetry::CampaignStageTelemetry,
    telemetry,
};

const DEFAULT_BATCH_LIMIT: usize = 128;
const DEFAULT_QUEUE_CAPACITY: usize = 64;
const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(5);
const INITIAL_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
const MAX_QUEUE_CAPACITY: usize = 4_096;
const MAX_ERROR_CHARS: usize = 512;
const MAX_KIND_CHARS: usize = 128;
const MAX_SUBJECT_CHARS: usize = 256;
const MAX_CORRELATION_CHARS: usize = 320;
/// OTLP partial-success responses are tiny. Bound the body before JSON parse;
/// the SDK transport already enforces its larger 4 MiB response cap.
const MAX_PARTIAL_SUCCESS_BODY: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(
        "FACTORY_OTLP_ENDPOINT must be an absolute http(s) URL without credentials or fragments"
    )]
    Endpoint,
    #[error("OTLP log exporter could not be initialized")]
    Exporter,
    #[error("OTLP exporter requires a Tokio runtime")]
    Runtime,
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("database error: {0}")]
    Database(#[from] crate::db::Error),
    #[error("OTLP export failed: {0}")]
    Sdk(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogsPartialSuccessEnvelope {
    #[serde(default)]
    partial_success: Option<LogsPartialSuccess>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogsPartialSuccess {
    #[serde(default, deserialize_with = "deserialize_i64_flexible")]
    rejected_log_records: i64,
    #[serde(default)]
    error_message: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum FlexibleI64 {
    Number(i64),
    Text(String),
}

fn deserialize_i64_flexible<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match FlexibleI64::deserialize(deserializer)? {
        FlexibleI64::Number(value) => Ok(value),
        FlexibleI64::Text(value) => value
            .parse()
            .map_err(|_| serde::de::Error::custom("OTLP int64 field is not a decimal integer")),
    }
}

/// SDK HTTP transport guard: the OTLP SDK treats an HTTP 2xx as success even
/// when the collector reports a partial rejection in the response body. Factory
/// must not advance the durable cursor over rejected records, so this wrapper
/// turns a non-zero partial-success counter into an export error.
#[derive(Debug)]
struct PartialSuccessGuard {
    inner: reqwest_rmcp::Client,
}

impl HttpClient for PartialSuccessGuard {
    fn send_bytes<'life0, 'async_trait>(
        &'life0 self,
        request: Request<Bytes>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<Bytes>, HttpError>> + Send + 'async_trait>>
    where
        Self: 'async_trait,
        'life0: 'async_trait,
    {
        Box::pin(async move {
            let response = HttpClient::send_bytes(&self.inner, request)
                .await
                .map_err(|error| {
                    Box::new(io::Error::other(format!(
                        "OTLP HTTP client failed: {error}"
                    ))) as HttpError
                })?;
            reject_partial_success(response.body())?;
            Ok(response)
        })
    }
}

fn reject_partial_success(body: &Bytes) -> Result<(), HttpError> {
    if body.is_empty() {
        return Ok(());
    }
    if body.len() > MAX_PARTIAL_SUCCESS_BODY {
        return Err(Box::new(io::Error::other(format!(
            "OTLP response body exceeded {MAX_PARTIAL_SUCCESS_BODY} bytes"
        ))));
    }
    let response: LogsPartialSuccessEnvelope = serde_json::from_slice(body)
        .map_err(|_| io::Error::other("OTLP response body is not valid log-response JSON"))?;
    let Some(partial_success) = response.partial_success else {
        return Ok(());
    };
    let _ = partial_success.error_message;
    if partial_success.rejected_log_records > 0 {
        return Err(Box::new(io::Error::other(format!(
            "OTLP partial success rejected {} log record(s)",
            partial_success.rejected_log_records
        ))));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Config {
    endpoint: String,
    batch_limit: usize,
    queue_capacity: usize,
    interval: Duration,
    timeout: Duration,
}

impl Config {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            batch_limit: DEFAULT_BATCH_LIMIT,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            interval: DEFAULT_INTERVAL,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Read `FACTORY_OTLP_ENDPOINT`; absence disables export. An empty or
    /// non-Unicode value is a configuration error, not a silent disable.
    pub fn from_env() -> Result<Option<Self>, ConfigError> {
        match std::env::var("FACTORY_OTLP_ENDPOINT") {
            Ok(endpoint) if !endpoint.trim().is_empty() => Ok(Some(Self::new(endpoint))),
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(ConfigError::Endpoint),
            Err(std::env::VarError::NotPresent) => Ok(None),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StatusSnapshot {
    pub enabled: bool,
    pub cursor: i64,
    pub exported: u64,
    pub dropped: u64,
    pub failed_attempts: u64,
    pub pending: u64,
    pub last_error: Option<String>,
}

struct ExporterStatus {
    enabled: AtomicBool,
    cursor: AtomicI64,
    exported: AtomicU64,
    dropped: AtomicU64,
    failed_attempts: AtomicU64,
    pending: AtomicU64,
    last_error: Mutex<Option<String>>,
}

impl ExporterStatus {
    fn new(enabled: bool) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            cursor: AtomicI64::new(0),
            exported: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            failed_attempts: AtomicU64::new(0),
            pending: AtomicU64::new(0),
            last_error: Mutex::new(None),
        }
    }

    fn snapshot(&self) -> StatusSnapshot {
        StatusSnapshot {
            enabled: self.enabled.load(Ordering::Relaxed),
            cursor: self.cursor.load(Ordering::Relaxed),
            exported: self.exported.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            failed_attempts: self.failed_attempts.load(Ordering::Relaxed),
            pending: self.pending.load(Ordering::Relaxed),
            last_error: match self.last_error.lock() {
                Ok(value) => value.clone(),
                Err(poisoned) => poisoned.into_inner().clone(),
            },
        }
    }

    fn record_failure(&self, error: &ExportError) {
        self.failed_attempts.fetch_add(1, Ordering::Relaxed);
        let message = bounded_redacted(&error.to_string(), MAX_ERROR_CHARS);
        let mut guard = match self.last_error.lock() {
            Ok(value) => value,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = Some(message);
    }

    fn clear_error(&self) {
        let mut guard = match self.last_error.lock() {
            Ok(value) => value,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
    }

    fn add_dropped(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Bounded, best-effort wake-up hint queue. Dropping a hint never drops an
/// event because the exporter always re-reads the durable cursor.
struct WakeQueue {
    sender: mpsc::Sender<()>,
    status: Arc<ExporterStatus>,
}

impl WakeQueue {
    fn notify(&self) {
        if let Err(mpsc::error::TrySendError::Full(())) = self.sender.try_send(()) {
            self.status.add_dropped();
        }
    }
}

struct Control {
    shutdown: watch::Sender<bool>,
    wake: WakeQueue,
    join: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

pub struct ExporterHandle {
    status: Arc<ExporterStatus>,
    control: Option<Control>,
    signals: Option<Arc<StageSignalSink>>,
}

impl ExporterHandle {
    pub fn disabled() -> Self {
        Self::with_status(ExporterStatus::new(false))
    }

    pub fn disabled_with_error(error: impl AsRef<str>) -> Self {
        let status = ExporterStatus::new(false);
        let message = bounded_redacted(error.as_ref(), MAX_ERROR_CHARS);
        if let Ok(mut guard) = status.last_error.lock() {
            *guard = Some(message);
        }
        Self::with_status(status)
    }

    fn with_status(status: ExporterStatus) -> Self {
        Self {
            status: Arc::new(status),
            control: None,
            signals: None,
        }
    }

    pub fn status(&self) -> StatusSnapshot {
        self.status.snapshot()
    }

    /// Request an immediate poll. Safe to call from request or persistence
    /// paths; it only tries a bounded channel slot.
    pub fn notify(&self) {
        if let Some(control) = &self.control {
            control.wake.notify();
        }
    }

    /// Record one bounded stage projection as best-effort spans/metrics. The
    /// call is synchronous and never changes business state.
    pub fn record_stage_telemetry(&self, view: &CampaignStageTelemetry) {
        if let Some(signals) = &self.signals {
            signals.record(view);
        }
    }

    /// Record one bounded deterministic fixture-evaluation projection as
    /// best-effort metrics/spans. It never changes business state.
    pub fn record_evaluation_report(&self, report: &crate::fixture_eval::FixtureMatrixReport) {
        if let Some(signals) = &self.signals {
            signals.record_evaluation(report);
        }
    }

    pub async fn shutdown(&self) {
        if let Some(signals) = &self.signals {
            signals.shutdown().await;
        }
        let Some(control) = &self.control else {
            return;
        };
        let _ = control.shutdown.send(true);
        let mut handle = match control.join.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(handle) = handle.as_mut() {
            match tokio::time::timeout(Duration::from_secs(5), &mut *handle).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::warn!(%error, "OTLP exporter task ended with an error");
                }
                Err(_) => {
                    handle.abort();
                    tracing::warn!("OTLP exporter did not stop within 5s; task aborted");
                }
            }
        }
    }
}

struct Exporter {
    db: Database,
    config: Config,
    status: Arc<ExporterStatus>,
    exporter: LogExporter,
    provider: SdkLoggerProvider,
    scope: InstrumentationScope,
}

impl Exporter {
    fn new(db: Database, mut config: Config) -> Result<Self, ConfigError> {
        let endpoint = validate_endpoint(&config.endpoint)?;
        config.batch_limit = config.batch_limit.clamp(1, EVENTS_PAGE_MAX);
        config.queue_capacity = config.queue_capacity.clamp(1, MAX_QUEUE_CAPACITY);
        config.interval = config.interval.max(Duration::from_millis(50));
        config.timeout = config.timeout.max(Duration::from_millis(100));
        let mut exporter = LogExporter::builder()
            .with_http()
            .with_http_client(PartialSuccessGuard {
                inner: reqwest_rmcp::Client::builder()
                    .timeout(config.timeout)
                    .no_proxy()
                    .redirect(reqwest_rmcp::redirect::Policy::none())
                    .build()
                    .map_err(|_| ConfigError::Exporter)?,
            })
            .with_retry_policy(RetryPolicy::disabled())
            .with_endpoint(endpoint)
            .with_protocol(Protocol::HttpJson)
            .with_timeout(config.timeout)
            .build()
            .map_err(|_| ConfigError::Exporter)?;
        let resource = Resource::builder()
            .with_service_name("software-factory-core")
            .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
            .build();
        exporter.set_resource(&resource);
        let provider = SdkLoggerProvider::builder().build();
        let scope = InstrumentationScope::builder("factory.core.events").build();
        Ok(Self {
            db,
            config,
            status: Arc::new(ExporterStatus::new(true)),
            exporter,
            provider,
            scope,
        })
    }

    async fn run(self, mut shutdown: watch::Receiver<bool>, mut wake: mpsc::Receiver<()>) {
        let mut backoff = INITIAL_BACKOFF;
        loop {
            let outcome = tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                    continue;
                }
                outcome = self.export_once() => outcome,
            };
            match outcome {
                Ok(exported) if exported > 0 => backoff = INITIAL_BACKOFF,
                Ok(_) => {
                    backoff = INITIAL_BACKOFF;
                    if !wait(&mut shutdown, &mut wake, self.config.interval).await {
                        break;
                    }
                }
                Err(_) => {
                    if !wait(&mut shutdown, &mut wake, backoff).await {
                        break;
                    }
                    backoff = backoff.saturating_mul(2).min(MAX_BACKOFF);
                }
            }
        }
    }

    #[cfg(test)]
    fn status(&self) -> StatusSnapshot {
        self.status.snapshot()
    }

    async fn export_once(&self) -> Result<usize, ExportError> {
        let result = self.try_export().await;
        match &result {
            Ok(exported) if *exported > 0 => self.status.clear_error(),
            Ok(_) => {}
            Err(error) => self.status.record_failure(error),
        }
        result
    }

    async fn try_export(&self) -> Result<usize, ExportError> {
        let cursor = self.db.observability_cursor().await?;
        let events = self
            .db
            .events_after(cursor, self.config.batch_limit)
            .await?;
        let pending = self.db.event_count_after(cursor).await?;
        self.status.cursor.store(cursor, Ordering::Relaxed);
        self.status.pending.store(pending, Ordering::Relaxed);
        let Some(last) = events.last().map(|event| event.sequence) else {
            return Ok(0);
        };
        let logger = self.provider.logger("factory.core.events");
        let records = events
            .iter()
            .map(|event| {
                let mut record = logger.create_log_record();
                record.set_severity_number(Severity::Info);
                record.set_severity_text("INFO");
                record.set_body(AnyValue::from(bounded_redacted(
                    &event.kind,
                    MAX_KIND_CHARS,
                )));
                if let Some(timestamp) = system_time(&event.recorded_at) {
                    record.set_timestamp(timestamp);
                }
                record.set_observed_timestamp(SystemTime::now());
                record.add_attribute("factory.event.sequence", AnyValue::Int(event.sequence));
                record.add_attribute(
                    "factory.event.kind",
                    AnyValue::from(bounded_redacted(&event.kind, MAX_KIND_CHARS)),
                );
                record.add_attribute(
                    "factory.event.subject_id",
                    AnyValue::from(bounded_redacted(&event.subject_id, MAX_SUBJECT_CHARS)),
                );
                record.add_attribute(
                    "factory.event.correlation_id",
                    AnyValue::from(bounded_redacted(
                        &format!("{}:{}", event.kind, event.subject_id),
                        MAX_CORRELATION_CHARS,
                    )),
                );
                record.add_attribute(
                    "factory.event.recorded_at",
                    AnyValue::from(bounded_redacted(&event.recorded_at, 64)),
                );
                record
            })
            .collect::<Vec<_>>();
        let pairs = records
            .iter()
            .map(|record| (record, &self.scope))
            .collect::<Vec<_>>();
        self.exporter
            .export(LogBatch::new(&pairs))
            .await
            .map_err(|error| ExportError::Sdk(error.to_string()))?;
        self.db.advance_observability_cursor(last).await?;
        self.status.cursor.store(last, Ordering::Relaxed);
        self.status.pending.store(
            pending.saturating_sub(events.len() as u64),
            Ordering::Relaxed,
        );
        self.status
            .exported
            .fetch_add(events.len() as u64, Ordering::Relaxed);
        Ok(events.len())
    }
}

/// Start the background exporter. The returned handle owns the task and must be
/// shut down by Core before exit.
pub fn start(db: Database, config: Config) -> Result<ExporterHandle, ConfigError> {
    if tokio::runtime::Handle::try_current().is_err() {
        return Err(ConfigError::Runtime);
    }
    let signals = match StageSignalSink::new(&config.endpoint, config.timeout) {
        Ok(signals) => Some(Arc::new(signals)),
        Err(error) => {
            tracing::warn!(%error, "OTLP metrics/traces disabled; log export remains active");
            None
        }
    };
    let exporter = Exporter::new(db, config)?;
    let status = Arc::clone(&exporter.status);
    let capacity = exporter.config.queue_capacity;
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (wake_tx, wake_rx) = mpsc::channel(capacity);
    let wake = WakeQueue {
        sender: wake_tx,
        status: Arc::clone(&status),
    };
    let join = tokio::spawn(exporter.run(shutdown_rx, wake_rx));
    Ok(ExporterHandle {
        status,
        control: Some(Control {
            shutdown: shutdown_tx,
            wake,
            join: Mutex::new(Some(join)),
        }),
        signals,
    })
}

async fn wait(
    shutdown: &mut watch::Receiver<bool>,
    wake: &mut mpsc::Receiver<()>,
    duration: Duration,
) -> bool {
    tokio::select! {
        changed = shutdown.changed() => changed.is_ok() && !*shutdown.borrow(),
        _ = tokio::time::sleep(duration) => true,
        Some(()) = wake.recv() => true,
    }
}

fn system_time(value: &str) -> Option<SystemTime> {
    let nanos = chrono::DateTime::parse_from_rfc3339(value)
        .ok()?
        .timestamp_nanos_opt()?;
    let nanos = u64::try_from(nanos).ok()?;
    Some(UNIX_EPOCH + Duration::from_nanos(nanos))
}

fn validate_endpoint(raw: &str) -> Result<String, ConfigError> {
    let mut url = reqwest::Url::parse(raw.trim()).map_err(|_| ConfigError::Endpoint)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(ConfigError::Endpoint);
    }
    if url.path().is_empty() || url.path() == "/" {
        url.set_path("/v1/logs");
    }
    Ok(url.to_string())
}

fn unbounded_redacted(value: &str) -> String {
    telemetry::redact(value)
}

fn bounded_redacted(value: &str, max_chars: usize) -> String {
    unbounded_redacted(value).chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering as AtomicOrdering},
        },
    };

    use axum::{Json, Router, body::Bytes, extract::State, http::StatusCode, routing::post};
    use serde_json::{Value, json};

    use super::*;

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "factory-observability-{prefix}-{}.sqlite",
            uuid::Uuid::new_v4()
        ))
    }

    async fn temp_db(prefix: &str) -> (PathBuf, Database) {
        let path = temp_path(prefix);
        let db = Database::open(&path).await.unwrap();
        (path, db)
    }

    #[derive(Clone)]
    struct Capture {
        bodies: Arc<Mutex<Vec<Value>>>,
        requests: Arc<AtomicUsize>,
    }

    async fn collector(State(capture): State<Capture>, body: Bytes) -> StatusCode {
        capture.requests.fetch_add(1, AtomicOrdering::Relaxed);
        if let Ok(value) = serde_json::from_slice::<Value>(&body) {
            capture
                .bodies
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(value);
        }
        StatusCode::OK
    }

    async fn mock_collector() -> (String, Capture, tokio::task::JoinHandle<()>) {
        let capture = Capture {
            bodies: Arc::new(Mutex::new(Vec::new())),
            requests: Arc::new(AtomicUsize::new(0)),
        };
        let app = Router::new()
            .route("/v1/logs", post(collector))
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{address}/v1/logs"), capture, server)
    }

    fn log_records(body: &Value) -> &Vec<Value> {
        body["resourceLogs"][0]["scopeLogs"][0]["logRecords"]
            .as_array()
            .expect("log records")
    }

    fn sequence_attribute(record: &Value) -> &str {
        record["attributes"]
            .as_array()
            .expect("attributes")
            .iter()
            .find(|attribute| attribute["key"] == "factory.event.sequence")
            .and_then(|attribute| attribute["value"]["intValue"].as_str())
            .expect("sequence attribute")
    }

    #[tokio::test]
    async fn exports_sanitized_batch_with_stable_correlation() {
        telemetry::register_secret("canary-secret-observability");
        let (path, db) = temp_db("sanitized").await;
        let first = db
            .insert_event_for_test(
                "subject-alpha",
                "action.created",
                "objective: canary-secret-observability",
            )
            .await
            .unwrap();
        let second = db
            .insert_event_for_test(
                "subject-beta",
                "campaign.created",
                "source body canary-secret-observability",
            )
            .await
            .unwrap();
        let (endpoint, capture, server) = mock_collector().await;
        let mut config = Config::new(endpoint);
        config.batch_limit = 16;
        let exporter = Exporter::new(db.clone(), config).unwrap();

        assert_eq!(exporter.export_once().await.unwrap(), 2);

        assert_eq!(capture.requests.load(AtomicOrdering::Relaxed), 1);
        let (sequences, text) = {
            let bodies = capture
                .bodies
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let records = log_records(&bodies[0]);
            assert_eq!(records.len(), 2);
            let sequences = records
                .iter()
                .map(|record| sequence_attribute(record).to_owned())
                .collect::<Vec<_>>();
            (sequences, bodies[0].to_string())
        };
        assert_eq!(sequences, vec![first.to_string(), second.to_string()]);
        assert!(!text.contains("canary-secret-observability"));
        assert!(!text.contains("source body"));
        assert!(!text.contains("objective:"));
        assert!(text.contains("subject-alpha"));
        assert!(text.contains("factory.event.correlation_id"));
        assert!(text.contains("action.created:subject-alpha"));
        assert_eq!(db.observability_cursor().await.unwrap(), second);

        let status = exporter.status();
        assert!(status.enabled);
        assert_eq!(status.exported, 2);
        assert_eq!(status.pending, 0);
        assert_eq!(status.cursor, second);
        assert_eq!(status.dropped, 0);
        assert!(status.last_error.is_none());

        server.abort();
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn batch_limit_bounds_each_export_and_accounts_pending() {
        let (path, db) = temp_db("bounded").await;
        for index in 0..5 {
            db.insert_event_for_test(&format!("subject-{index}"), "action.created", "created")
                .await
                .unwrap();
        }
        let (endpoint, capture, server) = mock_collector().await;
        let mut config = Config::new(endpoint);
        config.batch_limit = 2;
        let exporter = Exporter::new(db.clone(), config).unwrap();

        assert_eq!(exporter.export_once().await.unwrap(), 2);
        assert_eq!(exporter.status().pending, 3);
        assert_eq!(exporter.export_once().await.unwrap(), 2);
        assert_eq!(exporter.status().pending, 1);
        assert_eq!(exporter.export_once().await.unwrap(), 1);
        assert_eq!(exporter.status().pending, 0);
        assert_eq!(exporter.export_once().await.unwrap(), 0);
        assert_eq!(capture.requests.load(AtomicOrdering::Relaxed), 3);
        assert_eq!(exporter.status().exported, 5);

        server.abort();
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    async fn partial_collector() -> (StatusCode, Json<Value>) {
        (
            StatusCode::OK,
            Json(json!({
                "partialSuccess": {
                    "rejectedLogRecords": "1",
                    "errorMessage": "collector rejected one record"
                }
            })),
        )
    }

    #[tokio::test]
    async fn guard_sends_to_a_local_collector() {
        let (endpoint, _capture, server) = mock_collector().await;
        let guard = PartialSuccessGuard {
            inner: reqwest_rmcp::Client::builder()
                .timeout(Duration::from_secs(5))
                .no_proxy()
                .redirect(reqwest_rmcp::redirect::Policy::none())
                .build()
                .unwrap(),
        };
        let request = http::Request::post(endpoint)
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(Bytes::from_static(b"{}"))
            .unwrap();
        let response = HttpClient::send_bytes(&guard, request)
            .await
            .expect("guard transport");
        assert_eq!(response.status(), http::StatusCode::OK);
        server.abort();
    }

    #[tokio::test]
    async fn partial_success_does_not_advance_the_durable_cursor() {
        let (path, db) = temp_db("partial-success").await;
        db.insert_event_for_test("subject", "action.created", "created")
            .await
            .unwrap();
        let app = Router::new().route("/v1/logs", post(partial_collector));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let exporter =
            Exporter::new(db.clone(), Config::new(format!("http://{address}/v1/logs"))).unwrap();

        let error = exporter.export_once().await.unwrap_err();
        // The SDK collapses any HttpClient error into its generic network error;
        // the typed guard test below proves the rejection itself.
        assert!(matches!(&error, ExportError::Sdk(_)), "{error:?}");
        assert_eq!(db.observability_cursor().await.unwrap(), 0);
        assert_eq!(exporter.status().failed_attempts, 1);
        assert_eq!(exporter.status().exported, 0);

        server.abort();
        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn full_wake_queue_drops_only_accounted_hints() {
        let status = Arc::new(ExporterStatus::new(true));
        let (sender, _receiver) = mpsc::channel(1);
        let wake = WakeQueue {
            sender,
            status: Arc::clone(&status),
        };
        wake.notify();
        wake.notify();
        assert_eq!(status.snapshot().dropped, 1);
    }

    #[test]
    fn malformed_and_oversized_partial_success_bodies_are_errors() {
        let malformed =
            Bytes::from_static(br#"{"partialSuccess":{"rejectedLogRecords":"not-a-number"}}"#);
        assert!(reject_partial_success(&malformed).is_err());

        let oversized = Bytes::from(vec![b' '; MAX_PARTIAL_SUCCESS_BODY + 1]);
        assert!(reject_partial_success(&oversized).is_err());

        let canonical_zero = Bytes::from_static(
            br#"{"partialSuccess":{"rejectedLogRecords":"0","errorMessage":"warning"}}"#,
        );
        assert!(reject_partial_success(&canonical_zero).is_ok());

        let canonical_one = Bytes::from_static(
            br#"{"partialSuccess":{"rejectedLogRecords":"1","errorMessage":"rejected"}}"#,
        );
        assert!(reject_partial_success(&canonical_one).is_err());
    }

    #[tokio::test]
    async fn failed_export_keeps_cursor_and_does_not_block_writes() {
        let (path, db) = temp_db("failure").await;
        db.insert_event_for_test("subject", "action.created", "created")
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let mut config = Config::new(format!("http://{address}/v1/logs"));
        config.timeout = Duration::from_millis(250);
        let exporter = Exporter::new(db.clone(), config).unwrap();

        assert!(matches!(
            exporter.export_once().await,
            Err(ExportError::Sdk(_))
        ));
        let status = exporter.status();
        assert_eq!(status.exported, 0);
        assert_eq!(status.failed_attempts, 1);
        assert_eq!(status.pending, 1);
        assert!(status.last_error.is_some());
        assert_eq!(db.observability_cursor().await.unwrap(), 0);

        db.insert_event_for_test("subject", "action.created", "still accepted")
            .await
            .unwrap();
        assert_eq!(db.event_count_after(0).await.unwrap(), 2);

        db.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn restart_resumes_from_durable_cursor_without_duplicate_export() {
        let (path, db) = temp_db("restart").await;
        for index in 0..3 {
            db.insert_event_for_test(&format!("subject-{index}"), "action.created", "created")
                .await
                .unwrap();
        }
        let (endpoint, capture, server) = mock_collector().await;
        let config = Config::new(endpoint);
        let exporter = Exporter::new(db.clone(), config.clone()).unwrap();
        assert_eq!(exporter.export_once().await.unwrap(), 3);
        assert_eq!(capture.requests.load(AtomicOrdering::Relaxed), 1);
        db.close().await;

        let reopened = Database::open(&path).await.unwrap();
        assert_eq!(reopened.observability_cursor().await.unwrap(), 3);
        let restarted = Exporter::new(reopened.clone(), config).unwrap();
        assert_eq!(restarted.export_once().await.unwrap(), 0);
        assert_eq!(capture.requests.load(AtomicOrdering::Relaxed), 1);
        assert_eq!(restarted.status().exported, 0);

        reopened
            .insert_event_for_test("subject-new", "action.created", "created")
            .await
            .unwrap();
        assert_eq!(restarted.export_once().await.unwrap(), 1);
        assert_eq!(capture.requests.load(AtomicOrdering::Relaxed), 2);

        server.abort();
        reopened.close().await;
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_credentialed_or_unsafe_endpoints() {
        for endpoint in [
            "ftp://collector.invalid/v1/logs",
            "http://user:password@collector.invalid/v1/logs",
            "http://collector.invalid/v1/logs#fragment",
            "not-a-url",
        ] {
            assert!(matches!(
                validate_endpoint(endpoint),
                Err(ConfigError::Endpoint)
            ));
        }
        let endpoint = validate_endpoint("http://collector.invalid").unwrap();
        assert!(endpoint.ends_with("/v1/logs"));
    }
}
