# Contract: deterministic multi-stack fixture evaluations and trace correlation

**Status:** implemented ADR-0051 W8 (fixture-only evidence). **Owner:** Core.
**Version:** 1.
**Related:** [ADR-0051](../architecture/decisions/ADR-0051-core-configurable-kernel.md),
[stage telemetry](../implementation/core-program-tracker.md).

## Purpose

A minimal, bounded evaluation harness measures deterministic fixture outcomes
for **scaffolding vs baseline** across multiple project stacks (Cargo/Node/
Python/Go/generic manifests). Metrics are observed outcomes, never productivity
caps or model-granted authority.

**Honesty boundary:** the embedded corpus is authored fixture data
(`fixtureOnly: true`). No live provider or real-agent evaluation is claimed;
`liveProvider` is always `NOT_TESTED` unless a separate future real evaluation
is run and recorded.

## Fixture corpus

`native/fixtures/multi-stack-fixture-evals.json` (`W8-MULTI-STACK-FIXTURE-1`,
schemaVersion 1) defines ≥5 unique stacks with objectives and baseline/scaffold
metrics: `acceptedDelivery`, `repairCycles`, `interventions`, `wallTimeMs`,
`inputTokens`, `outputTokens`, `costMicros`. Validation requires at least four
distinct stacks, unique fixture ids, bounded text and technical numeric bounds
(storage sanity only; no productivity cap). A tampered corpus/report, wrong
schemaVersion, missing `fixtureOnly`, or `productivityCapsApplied: true` fails
closed.

## Harness and report

- Library `factory_native::fixture_eval::run_fixture_matrix(run_id, created_at)`
  computes per-fixture baseline/scaffold copies and deltas, totals, summary and
  sealed SHA-256 digest bound to the corpus SHA-256. `productivityCapsApplied`
  is always `false`.
- Binary `factory-fixture-evals` prints the report JSON for reproducible
  fixture-based evidence. No network, provider or repository access occurs.
- Core operator route on both routers:
  - `POST /evaluations/fixture-matrix` — runs, persists an immutable
    `evaluation_fixture_runs` row (`0122`), records sanitized events and emits
    best-effort OTLP traces/metrics; returns report/run metadata.
  - `GET /evaluations/fixture-matrix` — returns `{latest}` persisted run/report
    or null.
- Persistence contains run/corpus/report digests, counts, actor and the bounded
  report JSON; no growth/promotion authority is created and no productivity cap
  is derived from cost/time/token telemetry.

## Trace/span/metric correlation

Existing observability plumbing (`FACTORY_OTLP_ENDPOINT`, `StageSignalSink`,
`ExporterHandle`) is reused:

- Durable events per run (`subject evaluation:{runId}`):
  `evaluation.fixture_matrix_recorded` plus one
  `evaluation.fixture_arm_measured` event per fixture arm (`BASELINE`,
  `SCAFFOLD`) with `runId`, `fixtureId`, `stack`, `arm`, `correlationId` and
  measured numbers. No fixture objective, source body, prompt or secret is
  emitted in events.
- OTLP projection emits `factory.eval.fixture_matrix` parent span and one
  `factory.eval.fixture_arm` child per arm, all sharing one trace and carrying
  bounded `factory.eval.run_id`, `fixture_id`, `stack`, `arm`,
  `correlation_id` and measurement attributes. Metrics
  (`factory.eval.accepted_delivery`, `repair_cycles`, `interventions`,
  `wall_time_ms`, `input_tokens`, `output_tokens`, `cost_micros`) use only
  low-cardinality `factory.eval.stack`/`factory.eval.arm` labels.
- Tests validate parent/child trace correlation, metric labels/values,
  sanitization and immutable/replay-safe persistence.

## Residual

Only fixture data is measured. Real live-provider/real-agent evaluations,
role-level evaluation harnesses and comparisons on real projects remain
`NOT_TESTED`/deferred in the tracker. Fixture evidence is recorded at
`docs/evidence/w8-core-2026-12-23/fixture-evals.json`.
