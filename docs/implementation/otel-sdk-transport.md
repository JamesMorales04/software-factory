# OTLP SDK transport for durable events and stage signals

**Status:** implemented and checked at candidate
`73cedb9c063055d55ed315d16bdfdf49f5e2cdc5` (tree
`2ae2acf688eba3f4c0a841807da341266a6f5e41`). Exact container checks are recorded
in `fullcheck-sdk.log` / `agg-final-sdk.log`; independent composition review is
pending final documentation closure. This does not change the stage-telemetry
DTO, persistence schema, authority or product topology.
**Scope:** observability transport only. No collector, topology, product stack,
authority, write, model call or schema change.

## 1. What existed

`native/src/observability.rs` polled the durable `events` ledger from
`observability_cursor` and built an OTLP/HTTP **JSON body by hand**, then posted
it with its own `reqwest` client. The durable cursor advanced only after the
collector returned a successful HTTP status. Redaction and bounds were applied
before serialization.

That custom transport worked but duplicated the OTLP encoding and HTTP client
lifecycle. It is now replaced by the official OpenTelemetry Rust SDK transport
while keeping the Factory invariants.

## 2. Decision

Use `opentelemetry-otlp` 0.33.1 with:

```toml
opentelemetry = { version = "0.33.1", default-features = false,
  features = ["logs", "metrics", "trace"] }
opentelemetry_sdk = { version = "0.33.1", default-features = false,
  features = ["logs", "metrics", "trace", "rt-tokio",
    "experimental_metrics_periodicreader_with_async_runtime",
    "experimental_trace_batch_span_processor_with_async_runtime"] }
opentelemetry-http = { version = "0.33.1", default-features = false,
  features = ["reqwest"] }
opentelemetry-otlp = { version = "0.33.1", default-features = false,
  features = ["logs", "metrics", "trace", "http-json", "reqwest-client",
    "reqwest-rustls"] }
```

`reqwest_013 = { package = "reqwest", version = "0.13.1", default-features =
false }` is the OTLP client; the Factory's own `reqwest` 0.12 remains for other
calls.

For logs the exporter is used **directly**, not through a background batch
processor:

1. Read a bounded durable event batch.
2. Build SDK `SdkLogRecord`s from the already-redacted/bounded event fields.
3. Build one `LogBatch` with the `factory.core.events` instrumentation scope.
4. `await` `LogExporter::export(LogBatch)`.
5. Advance `observability_cursor` **only** on `Ok`.
6. Keep the existing bounded wake queue, interval, backoff, failure count,
   `pending`, `dropped`, `last_error`, shutdown and restart semantics.

A `BatchLogProcessor` was rejected because its `emit` path does not expose a
per-batch acceptance result to the ledger loop. Advancing the cursor on `emit`
would claim delivery before the collector accepted it and could lose events
after a restart. Direct `export` keeps the durable acceptance boundary.

### 2.1 OTLP partial success

The SDK HTTP exporter treats every HTTP 2xx as success and does not surface the
OTLP `partialSuccess` body to the caller. A collector can therefore accept the
request but reject individual records. Advancing the cursor on that `Ok` would
lose the rejected records after restart.

`PartialSuccessGuard` wraps the reqwest 0.13 client and parses the OTLP/HTTP
JSON response with bounded local serde structs matching the OTLP response shape
(the workspace does not add a direct `opentelemetry-proto` dependency for this
decode). A non-zero `rejected_log_records` becomes an export error; the cursor
remains unchanged and the existing retry/backoff path applies. The response body
is bounded to 64 KiB before JSON parsing; malformed JSON or a wrong field type is
an error, never a silent success. A focused mock-collector test asserts
`partialSuccess` does not advance the cursor.

The log transport is **at-least-once**, not exactly-once. A response lost after
the collector accepted a batch, or a retry of a partially rejected batch, can
duplicate records. Collection must deduplicate by event sequence/kind/subject.
The SDK's own 4 MiB response cap remains; the 64 KiB guard applies after the SDK
client has buffered the response, so a pre-buffer streaming cap is not claimed.

## 3. Invariants preserved

- The durable `events` ledger and `observability_cursor` remain authoritative.
- Detail bodies, prompts, source bodies, credentials and raw event payloads are
  never exported.
- Redaction still happens before SDK record construction.
- Log cursor advances only after a successful SDK export; failure leaves it
  unchanged.
- Exporter failure never fails or blocks Core persistence.
- Export remains optional via `FACTORY_OTLP_ENDPOINT`; absent endpoint disables
  logs and signals.
- Wake-queue drops are hints only; the next poll re-reads the durable suffix.
- Restart resumes from the durable cursor without replaying accepted log records.
- No new collector, topology, host dependency, Podman socket or network path.

## 4. Stage metrics and spans (implemented)

The bounded signal projection (`native/src/otel_signals.rs`) converts the
deterministic stage read model into static-label samples and span facts. The SDK
adapter (`native/src/otel_sink.rs`) builds `MetricExporter`, `SpanExporter`,
`PeriodicReader` and `BatchSpanProcessor` from the same configured endpoint and
is wired into the Campaign telemetry handler (`native/src/bin/core.rs`).

- Emission happens only after authorization and a successful DB read; it never
  writes, calls a model, grants authority or changes Campaign acceptance.
- Signal failure is best-effort and **cannot fail or block Core writes**; logs
  remain active when signal construction fails.
- Metric labels are static and bounded; campaign/run/attempt/candidate/receipt
  IDs, prompts and free-form causes are not labels.
- The aggregate cache keeps at most 4,096 Campaign snapshots; a previous label
  set that disappears is explicitly set to zero. The span dedup cache is bounded
  at 4,096 `(campaign_id, ledger_sequence)` keys. A restart loses the cache and
  may replay spans (declared replay semantics, not exactly-once).
- Metrics/traces have no durable cursor; partial-success bodies do not gate a
  cursor. Signal loss is possible and documented.
- The OTLP clients use no proxy and no redirects.

### Spans

- Parent: `factory.campaign.stage_telemetry` — campaign id, request id,
  `coverage`, `truncated`, `accepted`.
- Child per stage: `factory.stage` — `stage`, `status`, `cause`,
  `timing_basis`, `wait`, `cleanup`, `retries`, `elapsed_ms`.
- Correlation: campaign/request/run/attempt/candidate ids and
  `ledger_sequence`; parent context is propagated with `start_with_context`.
- `elapsed_ms` is observed from the same timestamp pair as `durationMs`; absent
  timing records no duration. A span is not proof of lifecycle completion.

### Metrics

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
sink keeps a bounded aggregate cache of the last observed snapshot per Campaign
(max 4,096). The same ledger sequence is a no-op; a newer sequence replaces that
Campaign's contribution. Two Campaigns with the same bounded labels aggregate;
they do not overwrite each other. On restart or eviction the scope coverage
becomes `PARTIAL`/`UNKNOWN` with the observed count; no Factory-wide total is
invented. The read counter is additive. Token/cost values are measured subtotals
and carry their coverage. Metrics are telemetry, never authority, acceptance or a
productivity cap.

### Transport

Reuse `FACTORY_OTLP_ENDPOINT` and the existing collector path convention. A
configured endpoint path ending in `/logs` is replaced by `/metrics` or
`/traces`; otherwise the configured base path is preserved and the signal name
is appended. The contract is tested for `/v1/logs`, `/custom/otlp/logs` and
`/custom/otlp`. A pathless endpoint is normalized to `/v1/logs` by the log
validator. No new collector, endpoint, topology, credential or background
framework.

## 5. Dependency evaluation

- OpenTelemetry crates are Apache-2.0; `tracing-opentelemetry` is not added.
- `opentelemetry-otlp` pulls a second `reqwest` major line (0.13.5) beside the
  Factory `reqwest` 0.12.28. This is a build-size cost, not a runtime topology
  change.
- The composed lock at `73cedb9c` adds the OTel 0.33.1 graph, `reqwest 0.13.5`,
  `http 1.5.0`, AWS-LC/rustls support and transitive crates: `+458/−8`, with only
  dependency-list disambiguation deletions (`rand`/`rand_core`/`reqwest`).
- Preserved successor pins: `rustix 1.1.6`, `gix 0.90.0`, `cap-std 4.0.3`,
  `ts-rs 12.0.1`, `faster-hex 0.10.1`, `process-wrap 10.0.2`,
  `factory-sqlx 0.1.0`, `toml 1.2.2+spec-1.1.0`, `clap 4.6.9`.
- `cargo audit` at `73cedb9c`: 440 crates; one allowed `chrono` unmaintained
  warning (`RUSTSEC-2026-0543`), no vulnerability failure. `cargo-deny 0.18.4
  --locked check licenses bans sources`: pass (`bans ok, licenses ok, sources
  ok`).
- No vendored crate or host installation is added.

## 6. Verification (author-side, exact candidate)

- `cargo metadata --locked`: exit 0.
- `cargo xtask check-container`: exit 0.
  - **54 suites, 1745 passed, 0 failed, 5 ignored**.
  - SQLx offline metadata through migration **88**.
  - `cargo audit` 440 crates, one allowed `chrono` warning; no vulnerability.
  - fmt, clippy `-D warnings`, build and doc pass.
- `cargo-deny 0.18.4 --locked check licenses bans sources`: exit 0; asset
  `f476ee4e…` verified.
- Focused evidence: 9 observability tests, 11 OTel signal/sink tests and the
  Campaign telemetry route test pass.
- Mock collector tests use a local HTTP test server only; they are not a real
  OTLP collector and are not independent acceptance.
- Evidence: `fullcheck-sdk.log`
  `8d7d1e93950e1c2977998d318d9de24ce371180482c3eb325e194b85b46163a0`;
  `agg-final-sdk.log`
  `16849e10833d9e851e063b0e59dc4ad46e633cb49a66f793c643de2d72db637c`,
  exit 0.

## 7. Status

| Item | Status |
|---|---|
| Manual OTLP JSON body builder retired | **IMPLEMENTED** |
| SDK `LogExporter` direct transport | **IMPLEMENTED** |
| Durable cursor/restart/redaction invariants | **PRESERVED** and tested |
| Bounded signal projection (`otel_signals`) | **IMPLEMENTED** |
| SDK meter/tracer adapter + handler wiring (`otel_sink`) | **IMPLEMENTED** and wired |
| Bounded aggregate cache (`otel_metrics`) | **IMPLEMENTED** and tested |
| Cargo manifest / lock / licence / audit / deny | **PASS at `73cedb9c`** |
| Compile / Clippy / tests | **PASS at `73cedb9c`** |
| Real collector / Compose / independent acceptance | **NOT_TESTED** |
| Exactly-once delivery | **NOT CLAIMED** (at-least-once; signals replay on restart) |

## 8. Non-claims

This document is source/transport design and author-side verification. It is not
a Quality Gate, autonomy, browser acceptance or deployment approval. The real
collector/Compose lane remains untested; independent composition review of the
final frozen candidate remains authoritative.
