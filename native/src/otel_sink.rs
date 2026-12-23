//! SDK meter/tracer sink for the bounded stage-signal projection.
//!
//! This adapter exports only facts derived from `CampaignStageTelemetry`. It
//! does not create spans or metrics for unrecorded work, and it uses the same
//! configured OTLP endpoint as logs (`/v1/metrics`, `/v1/traces`). It is
//! best-effort telemetry: a failing SDK provider never changes Core state,
//! authorization or acceptance.

use std::{
    collections::{BTreeSet, VecDeque},
    sync::Mutex,
    time::Duration,
};

use opentelemetry::{
    Context, KeyValue,
    metrics::{Counter, Gauge, MeterProvider as _},
    trace::{Span as _, TraceContextExt as _, Tracer, TracerProvider as _},
};
use opentelemetry_otlp::{
    MetricExporter, Protocol, RetryPolicy, SpanExporter, WithExportConfig, WithHttpConfig,
};
use opentelemetry_sdk::{
    Resource,
    metrics::{SdkMeterProvider, Temporality, periodic_reader_with_async_runtime::PeriodicReader},
    runtime::Tokio,
    trace::{SdkTracer, SdkTracerProvider, span_processor_with_async_runtime::BatchSpanProcessor},
};

use crate::{
    fixture_eval::FixtureMatrixReport,
    otel_metrics::{self, ObservedMetrics},
    otel_signals::{
        self, MetricSample, SPAN_EVAL_FIXTURE_ARM, SPAN_EVAL_MATRIX, SPAN_PARENT, SPAN_STAGE,
    },
    stage_telemetry::CampaignStageTelemetry,
};

struct StageInstruments {
    outcomes: Gauge<u64>,
    duration: Gauge<f64>,
    wait: Gauge<u64>,
    retries: Gauge<u64>,
    usage: Gauge<u64>,
    input_tokens: Gauge<u64>,
    output_tokens: Gauge<u64>,
    cost_micros: Gauge<u64>,
    observed_campaigns: Gauge<u64>,
    evicted_campaigns: Gauge<u64>,
    reads: Counter<u64>,
}

struct EvalInstruments {
    accepted_delivery: Gauge<u64>,
    repair_cycles: Gauge<u64>,
    interventions: Gauge<u64>,
    wall_time_ms: Gauge<u64>,
    input_tokens: Gauge<u64>,
    output_tokens: Gauge<u64>,
    cost_micros: Gauge<u64>,
}

impl EvalInstruments {
    fn new(meter: &opentelemetry::metrics::Meter) -> Self {
        Self {
            accepted_delivery: meter.u64_gauge(otel_signals::METRIC_EVAL_ACCEPTED).build(),
            repair_cycles: meter
                .u64_gauge(otel_signals::METRIC_EVAL_REPAIR_CYCLES)
                .build(),
            interventions: meter
                .u64_gauge(otel_signals::METRIC_EVAL_INTERVENTIONS)
                .build(),
            wall_time_ms: meter
                .u64_gauge(otel_signals::METRIC_EVAL_WALL_TIME_MS)
                .build(),
            input_tokens: meter
                .u64_gauge(otel_signals::METRIC_EVAL_INPUT_TOKENS)
                .build(),
            output_tokens: meter
                .u64_gauge(otel_signals::METRIC_EVAL_OUTPUT_TOKENS)
                .build(),
            cost_micros: meter
                .u64_gauge(otel_signals::METRIC_EVAL_COST_MICROS)
                .build(),
        }
    }

    fn record(&self, fixture: &str, arm: &str, metrics: &crate::fixture_eval::EvalMetrics) {
        let attributes = vec![
            KeyValue::new("factory.eval.stack", fixture.to_owned()),
            KeyValue::new("factory.eval.arm", arm.to_owned()),
        ];
        self.accepted_delivery
            .record(u64::from(metrics.accepted_delivery), &attributes);
        self.repair_cycles
            .record(metrics.repair_cycles, &attributes);
        self.interventions
            .record(metrics.interventions, &attributes);
        self.wall_time_ms.record(metrics.wall_time_ms, &attributes);
        self.input_tokens.record(metrics.input_tokens, &attributes);
        self.output_tokens
            .record(metrics.output_tokens, &attributes);
        self.cost_micros.record(metrics.cost_micros, &attributes);
    }
}

impl StageInstruments {
    fn new(meter: &opentelemetry::metrics::Meter) -> Self {
        Self {
            outcomes: meter.u64_gauge(otel_signals::METRIC_OUTCOMES).build(),
            duration: meter.f64_gauge(otel_signals::METRIC_DURATION).build(),
            wait: meter.u64_gauge(otel_signals::METRIC_WAIT).build(),
            retries: meter.u64_gauge(otel_signals::METRIC_RETRIES).build(),
            usage: meter.u64_gauge(otel_signals::METRIC_USAGE).build(),
            input_tokens: meter.u64_gauge(otel_signals::METRIC_INPUT_TOKENS).build(),
            output_tokens: meter.u64_gauge(otel_signals::METRIC_OUTPUT_TOKENS).build(),
            cost_micros: meter.u64_gauge(otel_signals::METRIC_COST_MICROS).build(),
            observed_campaigns: meter
                .u64_gauge(otel_signals::METRIC_OBSERVED_CAMPAIGNS)
                .build(),
            evicted_campaigns: meter
                .u64_gauge(otel_signals::METRIC_EVICTED_CAMPAIGNS)
                .build(),
            reads: meter.u64_counter(otel_signals::METRIC_READS).build(),
        }
    }

    fn record(&self, samples: &[MetricSample]) {
        for sample in samples {
            let attributes = sample.attributes();
            match sample.name {
                otel_signals::METRIC_OUTCOMES => self
                    .outcomes
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_DURATION => self.duration.record(sample.value, &attributes),
                otel_signals::METRIC_WAIT => {
                    self.wait.record(sample.value.max(0.0) as u64, &attributes)
                }
                otel_signals::METRIC_RETRIES => self
                    .retries
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_USAGE => {
                    self.usage.record(sample.value.max(0.0) as u64, &attributes)
                }
                otel_signals::METRIC_INPUT_TOKENS => self
                    .input_tokens
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_OUTPUT_TOKENS => self
                    .output_tokens
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_COST_MICROS => self
                    .cost_micros
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_OBSERVED_CAMPAIGNS => self
                    .observed_campaigns
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_EVICTED_CAMPAIGNS => self
                    .evicted_campaigns
                    .record(sample.value.max(0.0) as u64, &attributes),
                otel_signals::METRIC_READS => self.reads.add(1, &attributes),
                _ => {}
            }
        }
    }
}

/// Live SDK sink. Providers own their background export pipelines and must be
/// shut down with [`Self::shutdown`].
pub struct StageSignalSink {
    meter_provider: SdkMeterProvider,
    tracer_provider: SdkTracerProvider,
    instruments: StageInstruments,
    eval_instruments: EvalInstruments,
    tracer: SdkTracer,
    seen_spans: Mutex<SpanDedup>,
    observed: Mutex<ObservedMetrics>,
    previous_samples: Mutex<Vec<MetricSample>>,
}

const MAX_SEEN_SPANS: usize = 4_096;

#[derive(Default)]
struct SpanDedup {
    seen: BTreeSet<(String, i64)>,
    order: VecDeque<(String, i64)>,
}

impl SpanDedup {
    fn insert(&mut self, campaign_id: &str, ledger_sequence: i64) -> bool {
        let key = (campaign_id.to_owned(), ledger_sequence);
        if !self.seen.insert(key.clone()) {
            return false;
        }
        self.order.push_back(key);
        while self.order.len() > MAX_SEEN_SPANS {
            if let Some(oldest) = self.order.pop_front() {
                self.seen.remove(&oldest);
            }
        }
        true
    }
}

impl std::fmt::Debug for StageSignalSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StageSignalSink")
            .finish_non_exhaustive()
    }
}

impl StageSignalSink {
    /// Build metrics/traces exporters from the already validated log endpoint.
    /// No new endpoint or collector is introduced.
    pub fn new(logs_endpoint: &str, timeout: Duration) -> Result<Self, String> {
        let metrics_endpoint = signal_endpoint(logs_endpoint, "metrics")?;
        let traces_endpoint = signal_endpoint(logs_endpoint, "traces")?;
        let resource = Resource::builder()
            .with_service_name("software-factory-core")
            .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
            .build();

        let metrics_client = http_client(timeout)?;
        let metric_exporter = MetricExporter::builder()
            .with_http()
            .with_http_client(metrics_client)
            .with_retry_policy(RetryPolicy::disabled())
            .with_endpoint(metrics_endpoint)
            .with_protocol(Protocol::HttpJson)
            .with_temporality(Temporality::Cumulative)
            .with_timeout(timeout)
            .build()
            .map_err(|_| "OTLP metric exporter could not be initialized".to_owned())?;
        let metric_reader = PeriodicReader::builder(metric_exporter, Tokio).build();
        let meter_provider = SdkMeterProvider::builder()
            .with_resource(resource.clone())
            .with_reader(metric_reader)
            .build();
        let meter = meter_provider.meter("factory.core");
        let instruments = StageInstruments::new(&meter);

        let traces_client = http_client(timeout)?;
        let span_exporter = SpanExporter::builder()
            .with_http()
            .with_http_client(traces_client)
            .with_retry_policy(RetryPolicy::disabled())
            .with_endpoint(traces_endpoint)
            .with_protocol(Protocol::HttpJson)
            .with_timeout(timeout)
            .build()
            .map_err(|_| "OTLP span exporter could not be initialized".to_owned())?;
        let span_processor = BatchSpanProcessor::builder(span_exporter, Tokio).build();
        let tracer_provider = SdkTracerProvider::builder()
            .with_resource(resource)
            .with_span_processor(span_processor)
            .build();
        let tracer = tracer_provider.tracer("factory.core");

        Ok(Self {
            meter_provider,
            tracer_provider,
            instruments,
            eval_instruments: EvalInstruments::new(&meter),
            tracer,
            seen_spans: Mutex::new(SpanDedup::default()),
            observed: Mutex::new(ObservedMetrics::default()),
            previous_samples: Mutex::new(Vec::new()),
        })
    }

    /// Record one bounded projection. The spans are derived from real stage
    /// rows; no stage is synthesized.
    pub fn record(&self, view: &CampaignStageTelemetry) {
        let signals = otel_signals::project(view);
        let read_samples = signals
            .metrics
            .iter()
            .filter(|sample| sample.name == otel_signals::METRIC_READS)
            .cloned()
            .collect::<Vec<_>>();
        self.instruments.record(&read_samples);
        if let Ok(mut observed) = self.observed.lock() {
            observed.upsert(view);
            let current = otel_metrics::samples(&observed.snapshot());
            if let Ok(mut previous) = self.previous_samples.lock() {
                for old in previous.iter() {
                    if !current
                        .iter()
                        .any(|new| new.name == old.name && new.labels == old.labels)
                    {
                        let mut zero = old.clone();
                        zero.value = 0.0;
                        self.instruments.record(std::slice::from_ref(&zero));
                    }
                }
                *previous = current.clone();
            }
            self.instruments.record(&current);
        }
        let should_emit_spans = self
            .seen_spans
            .lock()
            .map(|mut seen| {
                seen.insert(
                    &signals.campaign.campaign_id,
                    signals.campaign.ledger_sequence,
                )
            })
            .unwrap_or(false);
        if !should_emit_spans {
            return;
        }
        let mut campaign_span = self.tracer.start(SPAN_PARENT);
        campaign_span.set_attribute(KeyValue::new(
            "factory.campaign.id",
            signals.campaign.campaign_id.clone(),
        ));
        campaign_span.set_attribute(KeyValue::new(
            "factory.campaign.coverage",
            signals.campaign.coverage,
        ));
        campaign_span.set_attribute(KeyValue::new(
            "factory.campaign.accepted",
            signals.campaign.accepted,
        ));
        campaign_span.set_attribute(KeyValue::new(
            "factory.campaign.truncated",
            signals.campaign.truncated,
        ));
        campaign_span.set_attribute(KeyValue::new(
            "factory.campaign.ledger_sequence",
            signals.campaign.ledger_sequence,
        ));
        if let Some(request_id) = &signals.campaign.request_id {
            campaign_span.set_attribute(KeyValue::new("factory.request.id", request_id.clone()));
        }
        let parent_context = Context::current_with_span(campaign_span);
        for stage in &signals.stages {
            let mut span = self.tracer.start_with_context(SPAN_STAGE, &parent_context);
            span.set_attribute(KeyValue::new("factory.stage", stage.stage));
            span.set_attribute(KeyValue::new("factory.stage.status", stage.status));
            span.set_attribute(KeyValue::new("factory.stage.cause", stage.cause));
            span.set_attribute(KeyValue::new(
                "factory.stage.timing_basis",
                stage.timing_basis,
            ));
            span.set_attribute(KeyValue::new("factory.stage.wait", stage.wait));
            span.set_attribute(KeyValue::new("factory.stage.cleanup", stage.cleanup));
            span.set_attribute(KeyValue::new(
                "factory.stage.retries",
                i64::from(stage.retries),
            ));
            if let Some(elapsed_ms) = stage.elapsed_ms {
                span.set_attribute(KeyValue::new("factory.stage.elapsed_ms", elapsed_ms as i64));
            }
            span.set_attribute(KeyValue::new(
                "factory.campaign.id",
                stage.campaign_id.clone(),
            ));
            span.set_attribute(KeyValue::new(
                "factory.campaign.ledger_sequence",
                stage.ledger_sequence,
            ));
            if let Some(request_id) = &stage.request_id {
                span.set_attribute(KeyValue::new("factory.request.id", request_id.clone()));
            }
            if let Some(run_id) = &stage.run_id {
                span.set_attribute(KeyValue::new("factory.run.id", run_id.clone()));
            }
            if let Some(attempt_id) = &stage.attempt_id {
                span.set_attribute(KeyValue::new("factory.attempt.id", attempt_id.clone()));
            }
            if let Some(candidate_id) = &stage.candidate_id {
                span.set_attribute(KeyValue::new("factory.candidate.id", candidate_id.clone()));
            }
            span.end();
        }
        parent_context.span().end();
    }

    /// Emit one bounded, sanitized evaluation projection: a parent matrix
    /// span with one child per fixture arm, correlated by run/fixture/arm
    /// attributes, plus low-cardinality stack/arm metrics. No prompt, source
    /// body, secret or arbitrary text is recorded.
    pub fn record_evaluation(&self, report: &FixtureMatrixReport) {
        if report.validate().is_err() {
            return;
        }
        let mut matrix_span = self.tracer.start(SPAN_EVAL_MATRIX);
        matrix_span.set_attribute(KeyValue::new("factory.eval.run_id", report.run_id.clone()));
        matrix_span.set_attribute(KeyValue::new(
            "factory.eval.corpus_id",
            report.corpus_id.clone(),
        ));
        matrix_span.set_attribute(KeyValue::new(
            "factory.eval.corpus_sha256",
            report.corpus_sha256.clone(),
        ));
        matrix_span.set_attribute(KeyValue::new(
            "factory.eval.fixture_count",
            i64::from(report.totals.fixtures),
        ));
        matrix_span.set_attribute(KeyValue::new("factory.eval.fixture_only", true));
        matrix_span.set_attribute(KeyValue::new(
            "factory.eval.live_provider",
            report.live_provider.clone(),
        ));
        matrix_span.set_attribute(KeyValue::new(
            "factory.eval.productivity_caps_applied",
            report.productivity_caps_applied,
        ));
        let parent_context = Context::current_with_span(matrix_span);
        for fixture in &report.fixtures {
            for (arm, metrics) in [
                ("BASELINE", &fixture.baseline),
                ("SCAFFOLD", &fixture.scaffold),
            ] {
                let correlation_id = format!("eval:{}:{}:{arm}", report.run_id, fixture.fixture_id);
                let mut span = self
                    .tracer
                    .start_with_context(SPAN_EVAL_FIXTURE_ARM, &parent_context);
                span.set_attribute(KeyValue::new("factory.eval.run_id", report.run_id.clone()));
                span.set_attribute(KeyValue::new(
                    "factory.eval.fixture_id",
                    fixture.fixture_id.clone(),
                ));
                span.set_attribute(KeyValue::new("factory.eval.stack", fixture.stack.clone()));
                span.set_attribute(KeyValue::new("factory.eval.arm", arm));
                span.set_attribute(KeyValue::new("factory.eval.correlation_id", correlation_id));
                span.set_attribute(KeyValue::new(
                    "factory.eval.accepted_delivery",
                    metrics.accepted_delivery,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.repair_cycles",
                    metrics.repair_cycles as i64,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.interventions",
                    metrics.interventions as i64,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.wall_time_ms",
                    metrics.wall_time_ms as i64,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.input_tokens",
                    metrics.input_tokens as i64,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.output_tokens",
                    metrics.output_tokens as i64,
                ));
                span.set_attribute(KeyValue::new(
                    "factory.eval.cost_micros",
                    metrics.cost_micros as i64,
                ));
                span.end();
                self.eval_instruments.record(&fixture.stack, arm, metrics);
            }
        }
        parent_context.span().end();
    }

    #[cfg(test)]
    pub fn force_flush(&self) -> Result<(), String> {
        self.meter_provider
            .force_flush()
            .map_err(|_| "metric export flush failed".to_owned())?;
        self.tracer_provider
            .force_flush()
            .map_err(|_| "span export flush failed".to_owned())
    }

    pub async fn shutdown(&self) {
        let meter = self.meter_provider.clone();
        let tracer = self.tracer_provider.clone();
        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            tokio::task::spawn_blocking(move || {
                let _ = meter.shutdown_with_timeout(Duration::from_secs(5));
                let _ = tracer.shutdown_with_timeout(Duration::from_secs(5));
            }),
        )
        .await;
    }
}

fn http_client(timeout: Duration) -> Result<reqwest_rmcp::Client, String> {
    reqwest_rmcp::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .redirect(reqwest_rmcp::redirect::Policy::none())
        .build()
        .map_err(|_| "OTLP signal HTTP client could not be initialized".to_owned())
}

fn signal_endpoint(logs_endpoint: &str, signal: &str) -> Result<String, String> {
    let mut url = reqwest::Url::parse(logs_endpoint)
        .map_err(|_| "OTLP endpoint is not a valid URL".to_owned())?;
    let path = url.path().trim_end_matches('/');
    let prefix = path.strip_suffix("/logs").unwrap_or(path);
    let prefix = if prefix.is_empty() { "" } else { prefix };
    url.set_path(&format!("{prefix}/{signal}"));
    Ok(url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metric_value(body: &serde_json::Value, name: &str, labels: &[(&str, &str)]) -> Option<f64> {
        let metrics = body["resourceMetrics"][0]["scopeMetrics"][0]["metrics"].as_array()?;
        let metric = metrics.iter().find(|metric| metric["name"] == name)?;
        let points = metric["gauge"]["dataPoints"].as_array()?;
        for point in points {
            let attributes = point["attributes"].as_array()?;
            let matches = labels.iter().all(|(key, value)| {
                attributes.iter().any(|attribute| {
                    attribute["key"] == *key && attribute["value"]["stringValue"] == *value
                })
            });
            if matches {
                return point["asInt"]
                    .as_str()
                    .and_then(|value| value.parse::<f64>().ok())
                    .or_else(|| point["asDouble"].as_f64());
            }
        }
        None
    }

    fn view(
        campaign: &str,
        ledger_sequence: i64,
        gate_status: &str,
    ) -> crate::stage_telemetry::CampaignStageTelemetry {
        use crate::stage_telemetry::{
            RawStage, RecoveryTelemetry, Stage, StageExpectation, project,
        };
        let mut gate = RawStage::new(Stage::Gate, StageExpectation::Required);
        gate.records = 1;
        gate.source_status = Some(gate_status.into());
        gate.accepted = gate_status == "ACCEPTED";
        gate.finished_at = Some("2026-11-24T10:00:06Z".into());
        let mut view = project(
            campaign,
            "action",
            None,
            None,
            "AUTHORIZED",
            vec![gate],
            RecoveryTelemetry::default(),
        );
        view.ledger_sequence = ledger_sequence;
        view.coverage = crate::stage_telemetry::TelemetryCoverage::Complete;
        view
    }

    fn accepted_view() -> crate::stage_telemetry::CampaignStageTelemetry {
        view("campaign", 0, "ACCEPTED")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sdk_exports_parented_spans_once_for_the_same_ledger() {
        use std::sync::Arc;

        use axum::{Router, body::Bytes, extract::State, http::StatusCode, routing::post};
        use serde_json::Value;
        use tokio::sync::Mutex;

        #[derive(Clone, Default)]
        struct Capture {
            metrics: Arc<Mutex<Vec<Value>>>,
            traces: Arc<Mutex<Vec<Value>>>,
        }

        async fn metrics(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.metrics.lock().await.push(value);
            }
            StatusCode::OK
        }
        async fn traces(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.traces.lock().await.push(value);
            }
            StatusCode::OK
        }

        let capture = Capture::default();
        let app = Router::new()
            .route("/v1/metrics", post(metrics))
            .route("/v1/traces", post(traces))
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let endpoint = format!("http://{address}/v1/logs");

        let sink =
            std::sync::Arc::new(StageSignalSink::new(&endpoint, Duration::from_secs(2)).unwrap());
        let view = accepted_view();
        sink.record(&view);
        sink.record(&view);
        let flush_sink = std::sync::Arc::clone(&sink);
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || flush_sink.force_flush()),
        )
        .await
        .expect("flush timeout")
        .expect("flush join")
        .expect("flush");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !capture.traces.lock().await.is_empty()
                    && !capture.metrics.lock().await.is_empty()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("collector timeout");

        let traces = capture.traces.lock().await;
        assert_eq!(traces.len(), 1, "repeated ledger must not re-export spans");
        let spans = traces[0]["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .expect("spans");
        assert_eq!(spans.len(), 13, "parent + 12 stage spans");
        let parent = spans
            .iter()
            .find(|span| span["name"] == "factory.campaign.stage_telemetry")
            .expect("parent span");
        let parent_id = parent["spanId"].as_str().expect("parent span id");
        let trace_id = parent["traceId"].as_str().expect("trace id");
        for child in spans.iter().filter(|span| span["name"] == "factory.stage") {
            assert_eq!(child["parentSpanId"].as_str(), Some(parent_id));
            assert_eq!(child["traceId"].as_str(), Some(trace_id));
        }
        let metrics = capture.metrics.lock().await;
        assert_eq!(
            metric_value(
                &metrics[0],
                otel_signals::METRIC_OBSERVED_CAMPAIGNS,
                &[
                    ("scope_coverage", "COMPLETE"),
                    ("population_coverage", "UNKNOWN")
                ],
            ),
            Some(1.0)
        );

        sink.shutdown().await;
        drop(sink);
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sdk_metrics_export_two_campaigns_and_status_flip() {
        use std::sync::Arc;

        use axum::{Router, body::Bytes, extract::State, http::StatusCode, routing::post};
        use serde_json::Value;
        use tokio::sync::Mutex;

        #[derive(Clone, Default)]
        struct Capture {
            metrics: Arc<Mutex<Vec<Value>>>,
        }
        async fn metrics(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.metrics.lock().await.push(value);
            }
            StatusCode::OK
        }
        async fn ok() -> StatusCode {
            StatusCode::OK
        }

        let capture = Capture::default();
        let app = Router::new()
            .route("/v1/metrics", post(metrics))
            .route("/v1/traces", post(ok))
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let endpoint = format!("http://{address}/v1/logs");
        let sink =
            std::sync::Arc::new(StageSignalSink::new(&endpoint, Duration::from_secs(2)).unwrap());

        sink.record(&view("campaign-a", 1, "ACCEPTED"));
        sink.record(&view("campaign-b", 1, "ACCEPTED"));
        let flush_sink = std::sync::Arc::clone(&sink);
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || flush_sink.force_flush()),
        )
        .await
        .expect("flush timeout")
        .expect("flush join")
        .expect("flush");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !capture.metrics.lock().await.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("collector timeout");
        let metrics = capture.metrics.lock().await;
        assert_eq!(
            metric_value(
                &metrics[0],
                otel_signals::METRIC_OUTCOMES,
                &[
                    ("stage", "GATE"),
                    ("status", "SUCCEEDED"),
                    ("cause", "NONE")
                ],
            ),
            Some(2.0)
        );
        drop(metrics);

        sink.record(&view("campaign-a", 2, "REPAIR_REQUIRED"));
        let flush_sink = std::sync::Arc::clone(&sink);
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || flush_sink.force_flush()),
        )
        .await
        .expect("flush timeout")
        .expect("flush join")
        .expect("flush");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if capture.metrics.lock().await.len() >= 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("collector timeout");
        let metrics = capture.metrics.lock().await;
        let latest = metrics.last().unwrap();
        assert_eq!(
            metric_value(
                latest,
                otel_signals::METRIC_OUTCOMES,
                &[
                    ("stage", "GATE"),
                    ("status", "FAILED"),
                    ("cause", "QUALITY_REPAIR_REQUIRED")
                ],
            ),
            Some(1.0)
        );
        assert_eq!(
            metric_value(
                latest,
                otel_signals::METRIC_OUTCOMES,
                &[
                    ("stage", "GATE"),
                    ("status", "SUCCEEDED"),
                    ("cause", "NONE")
                ],
            ),
            Some(1.0)
        );

        sink.shutdown().await;
        drop(sink);
        server.abort();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sdk_metrics_zero_old_label_after_single_campaign_flip() {
        use std::sync::Arc;

        use axum::{Router, body::Bytes, extract::State, http::StatusCode, routing::post};
        use serde_json::Value;
        use tokio::sync::Mutex;

        #[derive(Clone, Default)]
        struct Capture {
            metrics: Arc<Mutex<Vec<Value>>>,
        }
        async fn metrics(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.metrics.lock().await.push(value);
            }
            StatusCode::OK
        }
        async fn ok() -> StatusCode {
            StatusCode::OK
        }

        let capture = Capture::default();
        let app = Router::new()
            .route("/v1/metrics", post(metrics))
            .route("/v1/traces", post(ok))
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let endpoint = format!("http://{address}/v1/logs");
        let sink =
            std::sync::Arc::new(StageSignalSink::new(&endpoint, Duration::from_secs(2)).unwrap());
        sink.record(&view("campaign", 1, "ACCEPTED"));
        sink.record(&view("campaign", 2, "REPAIR_REQUIRED"));
        let flush_sink = std::sync::Arc::clone(&sink);
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || flush_sink.force_flush()),
        )
        .await
        .expect("flush timeout")
        .expect("flush join")
        .expect("flush");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !capture.metrics.lock().await.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("collector timeout");
        let metrics = capture.metrics.lock().await;
        let latest = metrics.last().unwrap();
        assert_eq!(
            metric_value(
                latest,
                otel_signals::METRIC_OUTCOMES,
                &[
                    ("stage", "GATE"),
                    ("status", "SUCCEEDED"),
                    ("cause", "NONE")
                ],
            ),
            Some(0.0)
        );
        assert_eq!(
            metric_value(
                latest,
                otel_signals::METRIC_OUTCOMES,
                &[
                    ("stage", "GATE"),
                    ("status", "FAILED"),
                    ("cause", "QUALITY_REPAIR_REQUIRED")
                ],
            ),
            Some(1.0)
        );

        sink.shutdown().await;
        drop(sink);
        server.abort();
    }

    #[test]
    fn span_dedup_is_idempotent_and_bounded() {
        let mut dedup = SpanDedup::default();
        assert!(dedup.insert("campaign", 7));
        assert!(!dedup.insert("campaign", 7));
        assert!(dedup.insert("campaign", 8));
        for sequence in 0..(MAX_SEEN_SPANS as i64 + 8) {
            dedup.insert("campaign", sequence + 100);
        }
        assert!(dedup.seen.len() <= MAX_SEEN_SPANS);
    }

    #[test]
    fn signal_endpoints_are_derived_from_the_configured_log_endpoint() {
        assert_eq!(
            signal_endpoint("http://collector.invalid/v1/logs", "metrics").unwrap(),
            "http://collector.invalid/v1/metrics"
        );
        assert_eq!(
            signal_endpoint("http://collector.invalid/v1/logs", "traces").unwrap(),
            "http://collector.invalid/v1/traces"
        );
        assert_eq!(
            signal_endpoint("http://collector.invalid/custom/otlp/logs", "metrics").unwrap(),
            "http://collector.invalid/custom/otlp/metrics"
        );
        assert_eq!(
            signal_endpoint("http://collector.invalid/custom/otlp", "traces").unwrap(),
            "http://collector.invalid/custom/otlp/traces"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn evaluation_projection_exports_correlated_bounded_spans_and_metrics() {
        use axum::{Router, body::Bytes, extract::State, http::StatusCode, routing::post};
        use serde_json::Value;
        use std::sync::Arc;
        use tokio::sync::Mutex;

        #[derive(Clone, Default)]
        struct Capture {
            metrics: Arc<Mutex<Vec<Value>>>,
            traces: Arc<Mutex<Vec<Value>>>,
        }
        async fn metrics(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.metrics.lock().await.push(value);
            }
            StatusCode::OK
        }
        async fn traces(State(capture): State<Capture>, body: Bytes) -> StatusCode {
            if let Ok(value) = serde_json::from_slice::<Value>(&body) {
                capture.traces.lock().await.push(value);
            }
            StatusCode::OK
        }
        let capture = Capture::default();
        let app = Router::new()
            .route("/v1/metrics", post(metrics))
            .route("/v1/traces", post(traces))
            .with_state(capture.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let endpoint = format!("http://{address}/v1/logs");
        let sink = Arc::new(StageSignalSink::new(&endpoint, Duration::from_secs(2)).unwrap());
        let report =
            crate::fixture_eval::run_fixture_matrix("otel-eval-run-1", "2026-12-23T00:00:00Z")
                .unwrap();
        sink.record_evaluation(&report);
        let flush_sink = Arc::clone(&sink);
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || flush_sink.force_flush()),
        )
        .await
        .expect("flush timeout")
        .expect("flush join")
        .expect("flush");
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !capture.traces.lock().await.is_empty()
                    && !capture.metrics.lock().await.is_empty()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("collector timeout");

        let traces = capture.traces.lock().await;
        let exported = serde_json::to_string(&*traces).unwrap();
        assert!(!exported.contains("objective"));
        assert!(!exported.contains("fixture-only data authored"));
        let spans = traces[0]["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .expect("spans");
        let parent = spans
            .iter()
            .find(|span| span["name"] == otel_signals::SPAN_EVAL_MATRIX)
            .expect("matrix parent span");
        let parent_id = parent["spanId"].as_str().unwrap();
        let trace_id = parent["traceId"].as_str().unwrap();
        let children = spans
            .iter()
            .filter(|span| span["name"] == otel_signals::SPAN_EVAL_FIXTURE_ARM)
            .collect::<Vec<_>>();
        assert_eq!(children.len(), report.fixtures.len() * 2);
        for child in children {
            assert_eq!(child["parentSpanId"].as_str(), Some(parent_id));
            assert_eq!(child["traceId"].as_str(), Some(trace_id));
            let attributes = child["attributes"].as_array().unwrap();
            assert!(attributes.iter().any(|attribute| {
                attribute["key"] == "factory.eval.run_id"
                    && attribute["value"]["stringValue"] == "otel-eval-run-1"
            }));
            assert!(attributes.iter().any(|attribute| {
                attribute["key"] == "factory.eval.correlation_id"
                    && attribute["value"]["stringValue"]
                        .as_str()
                        .is_some_and(|value| value.starts_with("eval:otel-eval-run-1:"))
            }));
        }
        let metrics_bodies = capture.metrics.lock().await;
        let metric_text = serde_json::to_string(&*metrics_bodies).unwrap();
        assert!(!metric_text.contains("objective"));
        let metric_names = metrics_bodies
            .iter()
            .flat_map(|body| {
                body["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter_map(|metric| metric["name"].as_str().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>();
        for name in [
            otel_signals::METRIC_EVAL_ACCEPTED,
            otel_signals::METRIC_EVAL_REPAIR_CYCLES,
            otel_signals::METRIC_EVAL_INTERVENTIONS,
            otel_signals::METRIC_EVAL_WALL_TIME_MS,
            otel_signals::METRIC_EVAL_INPUT_TOKENS,
            otel_signals::METRIC_EVAL_OUTPUT_TOKENS,
            otel_signals::METRIC_EVAL_COST_MICROS,
        ] {
            assert!(metric_names.contains(name), "missing metric {name}");
        }
        assert_eq!(
            metric_value(
                metrics_bodies.last().unwrap(),
                otel_signals::METRIC_EVAL_ACCEPTED,
                &[
                    ("factory.eval.arm", "SCAFFOLD"),
                    ("factory.eval.stack", "cargo")
                ],
            ),
            Some(1.0)
        );
        sink.shutdown().await;
        drop(sink);
        server.abort();
    }
}
