# Observability from the first slice

**Status:** The Rust tree implements transactional Core events, structured redacted logs and a bounded, best-effort OTLP/HTTP JSON log exporter (`native/src/observability.rs`). Traces, metrics and the broader event vocabulary below remain a proposed target; their full coverage is not certified.

## Three distinct planes

| Plane | Source of truth | Guarantee |
|---|---|---|
| Domain state and events | Core SQLite; state mutation and event committed in one transaction | Durable, unsampled, idempotent and replayable |
| Traces and metrics | OpenTelemetry with local exporter initially, optional OTLP | Diagnostic and optimizable; sampling/failure must not affect business state |
| Logs and artifacts | Structured redacted local logs, bounded artifacts with digests | Diagnostics, retention and access control |

A trace is **not** a delivery receipt; a log is **not** authoritative Action state. An external collector must not be a production dependency for correctness.

## Event identity and schema

Correlate appropriate fields: `traceId`, `spanId`, `projectId`, `actionId`, `campaignId`, `taskId`, `runId`, `attempt`, `workerId`, `agentId`, `providerSessionId`, `candidateDigest`, `policyRevision`. Missing means unknown, not an invented placeholder.

Conceptual `FactoryEvent` fields: `eventId`, `eventType`, `schemaVersion`, `aggregateType`, `aggregateId`, monotonic per-aggregate `sequence`, `occurredAt` from source (may be untrusted), authoritative `recordedAt` from Core, `origin`, `actor`, `correlation`, `causationId`, redacted typed `payload`, `evidenceRefs` and optional `payloadDigest`.

Persist business state and related Core-originated events atomically. Reconcile and deduplicate remote Worker observations by exact generation/attempt/source IDs. Do not claim global ordering across Workers merely from wall-clock timestamps. Browser clients restore snapshot + missed events from a cursor; message replay must not repeat effects.

## Incremental event vocabulary

`CoreStarted`, `CoreStopped`, `WorkerRegistered`, `WorkerHeartbeat`, `WorkerDisconnected`, `ActionCreated`, `ActionTransitioned`, `RunQueued`, `RunLeased`, `RunStarted`, `RunProgressObserved`, `RunCompleted`, `RunFailed`, `ProviderSessionBound`, `AgentTurnStarted`, `AgentTurnFinished`, `ToolCallObserved`, `ValidationStarted`, `ValidationFinished`, `CandidateRecorded`, `ReviewRecorded`, `DeliveryIntentCreated`, `DeliveryReceiptReconciled`, `PolicyDenied`, `IncidentObserved`.

Only implement event kinds justified by a current F1 slice. New event schemas require documented versions, replay/serialization tests, idempotency checks and redaction rules.

## Traces and metrics

Instrument HTTP and Core/Worker operations with parent/child spans and context propagation. Suggested names: `factory.action.create`, `factory.run.schedule`, `factory.worker.execute`, `factory.provider.launch`, `factory.agent.turn`, `factory.validation.run`, `factory.delivery.check`, `factory.delivery.merge`.

Begin with actual counters/histograms for Action outcomes, active/queued Runs, stage duration/errors, Worker wait/recovery time, retry/repair/first-pass rate, observed token/turn/cost usage with `KNOWN/PARTIAL/UNKNOWN` coverage, and resource consumption when available. Do not fabricate telemetry for unimplemented subsystems.

Token count, elapsed model time, request/retry count and subscription-notional cost are **telemetry**, not automatic productivity failures (ADR-0034). They are recorded per provider/model/role with provenance and exposed in Office as observed usage. The deterministic no-progress breaker is the automatic stop; billable routes retain the operator monetary envelope. Technical liveness, broker byte/connection, argv, memory and lease/grant guards remain and must be labelled as safety bounds, not budgets.

Avoid high-cardinality metric labels: `actionId`, `runId` and `sessionId` belong in trace/log correlation, not generic aggregated metric tags. Correlate structured logs to trace/span IDs. Prefer standard structured logging for Go until its logging SDK path is tested.

## Operator replay trace read

`GET /agentic/requests/{id}/trace` is the operator-authenticated read of the
latest durable workflow run. It loads at most a bounded newest page of durable
events (default 500, hard maximum 2,000) in ascending sequence order, maps them
through the pure `native/src/replay.rs` projection without a second state
machine, and returns the replayed final state, a bounded newest page of step
rows (hard maximum 500), a redacted event log and structured alerts for
duplicate sequences, state-chain gaps, open steps, terminal/non-terminal state,
event or step truncation, malformed rows and replay rejection. Payload values
under allowlisted keys retain only validated enum codes, canonical hash shapes,
operational identifiers or numbers/booleans; free-form strings are replaced by a
SHA-256 fingerprint. Property names outside the canonical payload key set are
replaced by a bounded hash label so sensitive text cannot ride in a key. Event
request, run and step IDs must match the canonical UUID, `workflow-<uuid>` or
`step-<uuid>` formats. Free-form step detail is not exposed. A truncated or
rejected replay is reported as an alert; Core never invents the missing state.

## Campaign stage telemetry read

`Database::campaign_stage_telemetry` projects the existing intake, Lead, plan,
environment, authorization, Run, Attempt, candidate, receipt, Gate, provider
turn, progress-hold and delivery rows into a bounded deterministic stage read
model. It adds no collector, write, migration, model call or authority. The
consumer contract and the exact `GET /campaigns/{id}/telemetry` integration
dependency are in [stage-telemetry-core-contract.md](../implementation/stage-telemetry-core-contract.md).
Stage success is not Campaign acceptance; only an exact `ACCEPTED` Gate marks
`accepted`. Unknown usage remains `UNKNOWN`/`PARTIAL` with measured subtotals,
and cleanup is separately `CONFIRMED`, `PENDING` or `UNCONFIRMED`.

On each authorized read, Core also records bounded stage metrics and span facts
through the OpenTelemetry SDK (`otel_signals`/`otel_sink`). Signal emission is
best-effort, deduplicated in-process by campaign/ledger sequence, never changes
Core state or acceptance, and is disabled when `FACTORY_OTLP_ENDPOINT` is absent.
Metrics/traces have no durable cursor; signal loss and span replay after restart
are possible. At-least-once delivery is claimed for the durable log cursor only.
See [otel-sdk-transport.md](../implementation/otel-sdk-transport.md).

## Native OTLP log export

`FACTORY_OTLP_ENDPOINT` enables export when it is an absolute http(s) URL; a
bare origin gains `/v1/logs`. Core polls the durable `events` ledger in
sequence order from the `observability_cursor` row and exports sanitized log
records through the OpenTelemetry OTLP log SDK (`opentelemetry-otlp` 0.33.1,
HTTP/JSON). Detail bodies are not exported; correlation uses the event
sequence, kind, subject ID and a `kind:subject` correlation ID, all redacted and
bounded. The cursor advances only after the SDK reports a successful batch
export, so a restart resumes without replaying accepted records. This is
**at-least-once**, not exactly-once: a collector that accepted data but failed
to acknowledge it, or a retried batch, can produce duplicates; consumers must
deduplicate by event sequence/kind/subject. OTLP `partialSuccess` with rejected
records is treated as a failed export and does not advance the cursor. A bounded
wake queue and batch limit account for backpressure; a full queue drops only
wake-up hints. Collector failure increments the failure count and records a bounded
error in `GET /observability`, but never fails or blocks Core writes. Export is
disabled when the variable is absent. Design and dependency status:
[otel-sdk-transport.md](../implementation/otel-sdk-transport.md).

## Security, retention and reliability

No tokens, OAuth credentials, authorization headers, complete prompts/outputs, source code bodies or unnecessary personal data in telemetry. Redact **before** export, use role/project-scoped artifact access, rotate and bound local logs, and configure retention after measurement. Large artifacts are stored by reference/hash rather than inside events.

Local operation cannot depend on telemetry SaaS or OTLP connectivity. A failing exporter is reported as telemetry degradation, not a reason to fake success or lose Core state. Synthetic canary tests must confirm that sensitive values are not exported.

## F1 acceptance

1. Create an Action through UI/API; restart Core; both state and history persist.
2. State and event sequence agree; duplicate observations do not create duplicate effects.
3. Browser reconnect obtains missing events from a snapshot/replay boundary.
4. Core, Worker and provider can be correlated using observed IDs.
5. Disabling telemetry export leaves business behavior intact.
6. Synthetic secret values never appear in logs/traces/artifacts.
7. Unreported provider usage remains `UNKNOWN` or `PARTIAL`, never an invented zero.
