# OTLP SDK transport for the durable event ledger

**Status:** source slice implemented; exact build/lock/tests **NOT_TESTED** until
the CPU window is released. This does not change the stage-telemetry DTO or the
frozen Core759 stage projection.
**Scope:** observability transport only. No collector, topology, product stack,
authority, write, model call or schema change.

## 1. What existed

`native/src/observability.rs` polled the durable `events` ledger from
`observability_cursor` and built an OTLP/HTTP **JSON body by hand**, then posted
it with its own `reqwest` client. The durable cursor advanced only after the
collector returned a successful HTTP status. Redaction and bounds were applied
before serialization.

That custom transport worked but duplicated the OTLP encoding and HTTP
client lifecycle. It is now replaced by the official OpenTelemetry Rust SDK
transport while keeping the Factory invariants.

## 2. Decision

Use `opentelemetry-otlp` 0.33.1 with:

```toml
opentelemetry = { version = "0.33.1", default-features = false, features = ["logs"] }
opentelemetry_sdk = { version = "0.33.1", default-features = false, features = ["logs"] }
opentelemetry-otlp = { version = "0.33.1", default-features = false,
  features = ["logs", "http-json", "reqwest-client", "reqwest-rustls"] }
```

The exporter is used **directly**, not through a background batch processor:

1. Read a bounded durable event batch.
2. Build SDK `SdkLogRecord`s from the already-redacted/bounded event fields.
3. Build one `LogBatch` with the `factory.core.events` instrumentation scope.
4. `await` `LogExporter::export(LogBatch)`.
5. Advance `observability_cursor` **only** on `Ok`.
6. Keep the existing bounded wake queue, interval, backoff, failure count,
   `pending`, `dropped`, `last_error`, shutdown and restart semantics.

A `BatchLogProcessor` was rejected because its `emit` path does not expose a
per-batch acceptance result to the ledger loop. Advancing the cursor on
`emit` would claim delivery before the collector accepted it and could lose
events after a restart. Direct `export` keeps the durable acceptance boundary.

### 2.1 OTLP partial success

The SDK HTTP exporter treats every HTTP 2xx as success and does not surface the
OTLP `partialSuccess` body to the caller. A collector can therefore accept the
request but reject individual records. Advancing the cursor on that `Ok` would
lose the rejected records after restart.

`PartialSuccessGuard` wraps the reqwest 0.13 client and parses the OTLP/HTTP
JSON response with the typed `opentelemetry-proto` `ExportLogsServiceResponse`.
A non-zero `rejected_log_records` becomes an export error; the cursor remains
unchanged and the existing retry/backoff path applies. The response body is
bounded to 64 KiB before JSON parsing; malformed JSON or a wrong field type is
an error, never a silent success. A focused mock-collector test asserts
`partialSuccess` does not advance the cursor. This behavior must be verified
with the exact SDK build before acceptance; it is the reason the direct
`LogExporter` is used instead of a batch processor.

The transport is **at-least-once**, not exactly-once. A response lost after the
collector accepted a batch, or a retry of a partially rejected batch, can
duplicate records. Collection must deduplicate by event sequence/kind/subject.
The SDK's own 4 MiB response cap remains; the 64 KiB guard applies after the
SDK client has buffered the response, so a pre-buffer streaming cap is not
claimed by this slice.

## 3. Invariants preserved

- The durable `events` ledger and `observability_cursor` remain authoritative.
- Detail bodies, prompts, source bodies, credentials and raw event payloads are
  never exported.
- Redaction still happens before SDK record construction.
- Cursor advances only after a successful SDK export; failure leaves it
  unchanged.
- Exporter failure never fails or blocks Core persistence.
- Export remains optional via `FACTORY_OTLP_ENDPOINT`.
- Wake-queue drops are hints only; the next poll re-reads the durable suffix.
- Restart resumes from the durable cursor without replaying accepted records.
- No new collector, topology, host dependency, Podman socket or network path.

## 4. What is not adopted

- **No trace exporter / `tracing-opentelemetry` layer in this slice.** The
  durable event records are logs; Core has no trace-span model to export without
  inventing spans. Traces remain beta in the cited SDK release. A trace slice
  needs a real span contract and is a separate Action.
- **No metrics SDK.** Stage usage remains the deterministic Core read model; no
  high-cardinality metric labels are introduced.
- **No runtime lifecycle changes.** `CancellationToken`/`TaskTracker` work is a
  separate owner; this module keeps the existing `watch`/`JoinHandle` shutdown.
- **No new background SDK processor.** The existing bounded loop is retained for
  cursor/restart correctness.

## 5. Signals contract for the next slice (metrics + spans)

This is the minimum contract for the metrics/span implementation. The bounded
signal projection (`native/src/otel_signals.rs`) is implemented separately from
the frozen stage DTO: it converts the read model into static label samples and
span facts, with tests that reject ID/high-cardinality labels. The SDK
meter/tracer adapter (`native/src/otel_sink.rs`) is implemented in a separate
commit: it builds `SdkMeterProvider`/`SdkTracerProvider` from the same configured
endpoint, records only bounded signal facts, and is wired into the Campaign
telemetry handler. Exact compile/clippy/tests and mock-collector snapshot
verification remain pending; a failing signal exporter is best-effort and never
changes Core state. Metrics/traces partial-success bodies are not used to gate a
durable cursor (there is no cursor); telemetry loss is possible and documented.

### Spans (`tracing` + SDK trace exporter, if API-compatible)

- Parent: `factory.campaign.stage_telemetry` — campaign id, request id,
  `coverage`, `truncated`, `accepted`.
- Child per stage: `factory.stage` — `stage`, `status`, `cause`,
  `timing_basis`, `wait`, `cleanup`, `retries`, `elapsed_ms`.
- Correlation: campaign/request/run/attempt/candidate ids and
  `ledger_sequence`; parent context is propagated with `start_with_context`, so
  every child has a real parent span ID. No prompt, source body, model output,
  provider payload or raw error text.
- Span emission is deduplicated by `(campaign_id, ledger_sequence)` with a
  bounded process-lifetime cache (4,096 keys). A repeated GET of the same
  snapshot does not re-emit spans; a Core restart loses the cache and may replay
  spans (declared replay semantics, not exactly-once).
- `elapsed_ms` is observed from the same timestamp pair as `durationMs`; absent
  timing records no duration. A span is not proof of lifecycle completion.

### Metrics (SDK meter, same configured endpoint, `/v1/metrics`)

Bounded labels only:

```text
factory.stage.outcomes{stage,status,cause}                  observable snapshot gauge (1)
factory.stage.duration{stage,timing_basis}                   snapshot gauge (ms, only when proven)
factory.stage.wait_state{stage,wait}                         snapshot gauge (1, NONE omitted)
factory.stage.retries{stage}                                 snapshot gauge
factory.stage.usage{stage,attribution,coverage}              snapshot gauge (calls)
factory.stage.input_tokens{stage,coverage}                   measured-subtotal gauge
factory.stage.output_tokens{stage,coverage}                  measured-subtotal gauge
factory.stage.cost_micros{stage,coverage}                    measured-subtotal gauge
factory.campaign.stage_telemetry.reads{coverage,truncated}   counter (actual reads)
```

The stage instruments are gauges because each read is a derived snapshot. The
sink keeps a bounded aggregate cache of the **last observed snapshot per
Campaign** (max 4,096). The same ledger sequence is a no-op; a newer sequence
replaces that Campaign's contribution. The aggregate exposes observed Campaign
count, evicted count, outcome/state counts, known token/cost subtotals and
coverage. Two Campaigns with the same bounded labels aggregate; they do not
overwrite each other. A previous label set that disappears is explicitly set to
zero, so a RUNNING→SUCCEEDED flip does not leave a ghost status series. On
restart or eviction the scope coverage becomes `PARTIAL`/`UNKNOWN` with the
observed count; no Factory-wide total is invented. The read counter is
intentionally additive. No
`campaign_id`, `run_id`, `attempt_id`, `candidate_id`, receipt id, prompt or
free-form cause is a metric label. `waitingMs` remains unsupported; `NONE` does
not produce a wait sample. Token/cost values are measured subtotals and carry
their coverage. Metrics are telemetry, never authority, acceptance or a
productivity cap.

### Transport

Reuse `FACTORY_OTLP_ENDPOINT` and the existing collector path convention. A
configured endpoint path ending in `/logs` is replaced by `/metrics` or
`/traces`; otherwise the configured base path is preserved and the signal name
is appended. The contract is explicit and tested for `/v1/logs`,
`/custom/otlp/logs` and `/custom/otlp`. A pathless endpoint is normalized to
`/v1/logs` by the log validator. No new collector, endpoint, topology,
credential or background framework. If the SDK trace/metrics API cannot preserve
the derived durable semantics, keep the existing `tracing`/ledger behavior and
record the exact unsupported capability rather than inventing a new pipeline.

## 6. Dependency evaluation

- Both OpenTelemetry crates are Apache-2.0; `tracing-opentelemetry` is not added.
- The SDK logs API is stable in the cited release; traces are beta and not used.
- `opentelemetry-otlp` pulls a second `reqwest` major line (0.13) beside the
  Factory `reqwest` 0.12 used elsewhere. This is a build-size cost, not a
  runtime topology change; dependency/duplicate review is still required.
- MSRV, advisories, exact lock, licence text and the container build remain to
  be checked before acceptance.
- No vendored crate or host installation is added.

## 7. Verification plan

Focused, no full workspace:

```text
cargo fmt --all -- --check
cargo clippy -p factory-native --lib --tests --bin factory-core --features test-support --locked -- -D warnings
cargo test -p factory-native --lib observability
cargo test -p factory-native --test observability
```

The existing observability tests prove:

- sanitized batch with stable correlation and no canary/detail leak;
- batch bounds and pending accounting;
- accepted cursor advance and restart without duplicate export;
- OTLP `partialSuccess` with rejected records is an export error and does not
  advance the cursor;
- unreachable collector leaves the cursor unchanged and Core writes intact;
- invalid endpoint and unsafe endpoint rejection;
- wake-queue hint dropping is accounted for.

Mock collector tests use a local HTTP test server only; they are not a real OTLP
collector and are not independent acceptance.

## 8. Status

| Item | Status |
|---|---|
| Manual OTLP JSON body builder retired | **IMPLEMENTED** in source |
| SDK `LogExporter` direct transport | **IMPLEMENTED** in source |
| Durable cursor/restart/redaction invariants | **PRESERVED** by design |
| Bounded signal projection (`otel_signals`) | **IMPLEMENTED** |
| SDK meter/tracer adapter + handler wiring (`otel_sink`) | **IMPLEMENTED** source; exact checks pending |
| Bounded aggregate cache (`otel_metrics`) | **IMPLEMENTED** source + unit tests |
| Metrics/traces mock collector snapshot | **IMPLEMENTED**: ephemeral in-test server, force-flush parent span/dedup/restart/partial-success cases; exact run pending |
| Cargo manifest entries | **ADDED**; lock/register reconciliation is Root-owned |
| Compile / Clippy / focused observability tests | **NOT_TESTED** |
| Real collector / Compose / independent acceptance | **NOT_TESTED** |
| Trace exporter / metrics SDK / Tokio-util lifecycle | **UNSUPPORTED in this slice** |
