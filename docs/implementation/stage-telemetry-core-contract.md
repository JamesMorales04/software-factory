# Stage telemetry Core contract (v1)

**Status:** implemented Core read model + tests; RO70 FC5 review requested B1/B2
repairs and those repairs are in this candidate. Exact-candidate checks,
independent delta review, HTTP route integration and Office consumption remain
**NOT_TESTED / assigned**. This is not acceptance.
**Base:** `12f420936224c3553745020e9d6385007b499d98`
(`factory/stage-telemetry-20261124`).
**Transport:** **B** — `GET /campaigns/{id}/telemetry`, read-only bounded
snapshot, authenticated by the existing Campaign/Office authorizations in both
`office_api_router` and `api_router`. The minimal `core.rs` route and handler
are committed as an **isolated patch on this branch** (base `12f42093`) and are
**not** applied to the frozen Core98 worktree (`9eaf25b3`). Integration rebases
this isolated hunk after independent review; it adds no authority, write or
state.
**Shape:** camelCase, `schemaVersion: 1`.
**Decision mechanism:** `DETERMINISTIC`. Every value is derived from existing
durable rows or the durable event ledger. No model call, migration, write,
collector, topology or authority is added.

## 1. Why this is a projection, not a new telemetry store

The existing durable sources are sufficient:

| Stage | Durable source |
|---|---|
| `REQUEST` | `intake_requests` |
| `LEAD` | `lead_requests`; Lead-role `model_call_reservations` by Lead request |
| `PLAN` | `frozen_lead_plans` |
| `ENVIRONMENT` | `environment_plans`, `environment_specs`, `campaign_environments`, `environment_build_receipts` |
| `AUTHORIZATION` | `campaign_authorizations` |
| `RUN` | `runs`, `run.status_changed` events |
| `ATTEMPT` | `attempts`, `provider_sessions`, `provider_turn_reservations`, `worker_receipts`, `worker_leases` |
| `CANDIDATE` | `candidates` |
| `VERIFIER` / `REVIEWER` | `quality_receipts`; reviewer model calls by candidate → Attempt → Run |
| `GATE` | `gate_decisions_current`, `gate_decision_revisions` |
| `DELIVERY` | `delivery_attempts` |
| recovery/wait | `progress_holds`, `progress_checkpoints` |

`native/src/stage_telemetry.rs` owns the pure classification;
`native/src/db/stage_telemetry.rs` loads one bounded read transaction and calls
`Database::campaign_stage_telemetry(campaign_id)`.

## 2. DTO

```text
CampaignStageTelemetry
  schemaVersion          number (1)
  campaignId             string
  actionId               string
  projectId              string | null
  requestId              string | null
  effectiveStatus        string (bounded uppercase source status; never invented)
  accepted               boolean (true only for the latest candidate's ACCEPTED Gate)
  stages                 StageTelemetry[12] (fixed Stage::ORDER)
  recovery               RecoveryTelemetry
  coverage               COMPLETE | PARTIAL | UNKNOWN
  coverageReasons        CoverageReason[]
  ledgerSequence         number (committed global event head in the same snapshot)
  truncated              boolean

StageTelemetry
  stage                  REQUEST | LEAD | PLAN | ENVIRONMENT | AUTHORIZATION | RUN |
                         ATTEMPT | CANDIDATE | VERIFIER | REVIEWER | GATE | DELIVERY
  status                 NO_RUN | SKIPPED | WAITING | RUNNING | SUCCEEDED |
                         FAILED | BLOCKED | NOT_TESTED | UNKNOWN
  cause                  StageCause (see §3)
  recordId               string | null (exact durable row that supplied the stage)
  sourceStatus           string | null (bounded source code)
  runId                  string | null
  attemptId              string | null
  candidateId            string | null
  startedAt              RFC3339 | null
  finishedAt             RFC3339 | null
  durationMs             number | null (only when both timestamps parse in order)
  timingBasis            RECORD | EVENT_TRANSITION | MIXED | UNKNOWN
  wait                   NONE | OPERATOR | WORKER | LEASE | MODEL | RECOVERY | EXTERNAL
  waitingSince           RFC3339 | null
  cleanup                NOT_APPLICABLE | CONFIRMED | PENDING | UNCONFIRMED
  records                number (bounded durable rows/observations for this stage)
  retries                number (additional recorded cycles; not a cap)
  expectedRecords        number | null (currently reviewer cardinality)
  usage                  StageUsage
  inconsistent           boolean (contradictory rows; would-be success becomes UNKNOWN)
  truncated              boolean
  accepted               boolean (true only on the GATE stage)

StageUsage
  attribution            PROVIDER_FREE | COMPLETE | INCOMPLETE
  coverage               NOT_APPLICABLE | KNOWN | PARTIAL | UNKNOWN
  calls                  number
  measuredCalls          number
  unknownCalls           number
  pendingCalls           number
  releasedCalls          number
  inputTokens            number   measured subtotal only
  outputTokens           number   measured subtotal only
  costMicros             number   measured subtotal only
  truncated              boolean

RecoveryTelemetry
  openHolds              number
  holds                  [{ workItemId, state, cause, startedAt }] (max 16)
  stagnantCheckpoints    number
  diagnoseDecisions      number
  replanDecisions        number
  escalateDecisions      number
  awaitingAuthorization  number
  awaitingReconciliation number
  latestCheckpointAt     RFC3339 | null
  truncated              boolean
```

`CoverageReason`: `USAGE_UNMEASURED`, `TRUNCATED_RECORDS`, `MISSING_TIMING`,
`NO_DURABLE_RUN`, `INCONSISTENT_RECORD`.

### 2.1 Zero and unknown usage precision

`inputTokens`, `outputTokens` and `costMicros` are **measured subtotals**, never
a complete total. They must be rendered with `coverage`/`attribution`.

| attribution | calls | coverage | meaning |
|---|---|---|---|
| `PROVIDER_FREE` | 0 | `NOT_APPLICABLE` | deterministic stage, no provider call by design |
| `COMPLETE` | 0 | `KNOWN` | a complete bounded source observed zero calls |
| `COMPLETE` | >0 | `KNOWN` / `PARTIAL` / `UNKNOWN` | measured, partially measured or no measured usage |
| `INCOMPLETE` | any | `PARTIAL` if measured >0, otherwise `UNKNOWN` | source truncated or stage can call a provider without per-call attribution |

Rules:

- `calls = 0` does **not** mean `NOT_APPLICABLE` unless the stage is explicitly
  `PROVIDER_FREE`.
- An `INCOMPLETE` source with zero calls is `UNKNOWN`; its zero token subtotals
  are not a claim that the provider was unused.
- `UNKNOWN`/`PARTIAL` are rendered without presenting the subtotal as the total.
- Tokens and cost are telemetry, not productivity caps; a token count is not
  proof that an external process or container terminated.

### 2.2 Timing precision

- `startedAt` comes only from the stage's own durable row when that row records a
  start. A different record's `created_at` is never substituted.
- `finishedAt` comes from the stage's own completion row or an explicit durable
  event transition (`run.status_changed`).
- `durationMs` is present only when both timestamps parse and finish ≥ start.
- `timingBasis` names the exact source class: `RECORD`, `EVENT_TRANSITION`,
  `MIXED`, `UNKNOWN`. This slice emits `RECORD`, `MIXED` and `UNKNOWN`; an
  `EVENT_TRANSITION` pair is defined for a future fully event-derived timing but
  is not claimed here. There is no estimated duration and no wall-clock fallback.
- If a bounded row window is truncated, a minimum `startedAt` cannot be proven;
  Attempt, Verifier and Reviewer timestamps become `null` instead of inventing
  the first row of a partial window.
- A Run `finishedAt` requires a terminal Run status (`SUCCEEDED`, `ACCEPTED`,
  `FAILED`, `CANCELLED`, `BLOCKED`, `REJECTED` or `REPAIR_REQUIRED`) and a
  terminal transition/Gate timestamp. A `RUNNING`/`WAITING` Run has
  `finishedAt=null` and `durationMs=null` even when a `status=RUNNING` event is
  the latest event.
- `waitingSince` is the durable record time of the wait; `waitingMs` is **not**
  exposed in v1 because Core does not record a durable wait-end for every wait.
  The Office must not compute a fake waiting duration from browser time.

### 2.3 Cleanup / cancellation precision

`cleanup` is explicit:

- `CONFIRMED` only when a provider-session cleanup receipt is recorded;
- `PENDING` for a recorded cancellation request without a cleanup receipt;
- `UNCONFIRMED` for an orphaned/failed/cancelled session without a receipt;
- `NOT_APPLICABLE` when no external session exists.

`WAITING_FOR_EXTERNAL` / `UNRESOLVED_EXTERNAL_RECOVERY` describe an unconfirmed
external outcome. A cancelled or failed token/turn count does not prove the
external process stopped.

## 3. Typed cause set

```text
NONE, NOT_REACHED, NOT_REQUIRED, WAITING_FOR_OPERATOR, WAITING_FOR_WORKER,
WAITING_FOR_LEASE, WAITING_FOR_MODEL, WAITING_FOR_RECOVERY, WAITING_FOR_EXTERNAL,
VERIFIER_PENDING, REVIEWER_PENDING, GATE_PENDING, AUTHORIZATION_REQUIRED,
POLICY_OR_SECURITY_BLOCKED, INFRASTRUCTURE_BLOCKED,
RECOVERABLE_IMPLEMENTATION_FAILURE, RECOVERABLE_EXECUTION_FAILURE,
ENVIRONMENT_PLAN_REQUIRED, ENVIRONMENT_PLAN_INVALID, ENVIRONMENT_BUILD_FAILED,
QUALITY_REPAIR_REQUIRED, ORACLE_DEFECT_SUSPECTED, UNRESOLVED_EXTERNAL_RECOVERY,
MODEL_OUTCOME_UNKNOWN, GATE_REJECTED, GATE_NOT_TESTED, OPERATOR_DECISION_REQUIRED,
CANCELLED, REVERTED, UNSPECIFIED_FAILURE, INCONSISTENT_RECORD, TRUNCATED_RECORDS
```

The cause is bounded and typed. Failure classification reuses the deterministic
`recovery::FailureClass` mapping. Raw error text, prompts, model output, source
bodies and event payloads are not serialized.

`retryable` is **UNSUPPORTED in v1**: retryability belongs to the existing
recovery/repair operation, not to a read-only stage label. Office must not infer
it. `recoveryRef` is represented by `recovery.holds` and the stage cause in v1;
the detailed recovery decision remains on the existing recovery surface.

## 4. Bounds

```text
MAX_RUNS=200                  MAX_ATTEMPTS=400
MAX_CANDIDATES=400            MAX_RECEIPTS=1000
MAX_MODEL_CALLS=1000          MAX_PROVIDER_TURNS=2000
MAX_SESSIONS=400              MAX_DELIVERY_ATTEMPTS=200
MAX_RUN_EVENTS=1000           MAX_EXPOSED_HOLDS=16
```

A query that returns its limit sets the affected stage's `truncated`; usage
attribution becomes `INCOMPLETE`, and the top-level `truncated` /
`TRUNCATED_RECORDS` reason is set. Counters and tokens marked truncated are
lower bounds. No unbounded cardinality, raw payload or event page is exposed.

## 5. Fifteen consumer questions resolved

1. **Transport.** Option B: `GET /campaigns/{id}/telemetry`, in both
   `office_api_router` and `api_router`, with the existing Campaign
   authentication. `core.rs` handler is a separate patch after Core98 freezes.
2. **Stage identity.** A fixed canonical pipeline stage, not a workflow step
   kind. `recordId` names the exact durable row; retries reuse the stage and
   increment `retries`. Request-scoped `WorkflowStepRecord` kinds remain on the
   existing request trace.
3. **Timing basis.** `RECORD`, `EVENT_TRANSITION`, `MIXED` or `UNKNOWN`.
   Missing/foreign timestamps stay `null`; no duration is invented.
4. **Wait kinds.** Core can record queue (`WORKER`), lease (`LEASE`), owner
   approval (`OPERATOR`), recovery (`RECOVERY`), model reservation (`MODEL`) and
   unconfirmed external outcome (`EXTERNAL`). `RETRY_BACKOFF` is **UNSUPPORTED**
   because no durable backoff start/end is recorded; `waitingMs` is omitted.
5. **Typed errors.** `StageCause` is the taxonomy. `retryable` and a per-stage
   `recoveryRef` are **UNSUPPORTED in v1**; no free-form error is the primary
   key.
6. **Model attribution.** No ledger schema change. Lead calls join
   `lead_requests.campaign_id`; reviewer calls join
   candidate → Attempt → Run; provider turns join `attempts`; Evaluation and
   agentic calls are not Campaign usage. Unattributed calls are never presented
   as Campaign usage.
7. **Bounds.** See §4; every truncation is explicit and downgrades attribution.
8. **Evidence references.** `recordId`, `runId`, `attemptId`, `candidateId` only.
   Evidence bodies remain on the existing candidate/receipt/Gate endpoints.
9. **No run vs unavailable.** `NO_RUN` means no durable stage record was
   reached. `UNKNOWN` means a contradiction, truncation or unattributed source;
   `coverageReasons` says why. Neither is success.
10. **Stale detection.** `ledgerSequence` is the committed global event head in
    the same read transaction; `truncated`/`coverage` qualify it. No
    `generatedAt` wall-clock field is needed.
11. **OTEL/tracing.** Stage telemetry is a durable Core read. The existing
    best-effort OTLP/HTTP JSON log exporter remains unchanged; no new collector,
    trace pipeline or vendor dependency is introduced. `opentelemetry-otlp`
    (logs/metrics stable in 0.33.1; traces beta) is a **candidate for a future
    adapter**, not adopted here; MSRV, licence, advisories, features and a
    container spike are required first.
12. **Cancellation/cleanup.** Tokens, turns and terminal provider status never
    prove external termination. `cleanup` and `WAITING_FOR_EXTERNAL` preserve the
    recorded cleanup receipt boundary; runtime cancellation/cleanup cycles are a
    separate Action, not this telemetry slice.
13. **Tokio-util CancellationToken/TaskTracker.** **UNSUPPORTED in this slice.**
    No runtime lifecycle code is changed; no second task framework is added.
14. **Build vs library.** Custom deterministic projection over existing SQLx
    rows; no new crate, no migration, no duplicated ledger. A library cannot
    supply Factory stage authority semantics. `opentelemetry-otlp` does not
    replace the durable read and is not a dependency of this slice.
15. **Schema/migration.** **None.** Existing tables/views/events are read-only
    inputs. A future normalized stage table would require a separate proposal.

## 6. Office consumer mapping

Keep the existing Campaign **Execution** and **Budget** panels; no new tab or
route.

- Execution panel: one row per `stages[]`, in returned order; render `status`,
  `cause`, `startedAt`/`finishedAt`/`durationMs` (or `Unknown`), `wait`,
  `waitingSince`, `cleanup`, `retries`, `records`.
- Coverage banner: `coverage` + `coverageReasons` + `truncated`; never a green
  success banner for `PARTIAL`/`UNKNOWN`.
- Budget panel: `usage.attribution`, `usage.coverage`, calls and the measured
  token/cost subtotals. Label them as measured subtotals; unknown is never zero.
- `accepted` is Gate-owned. A stage `SUCCEEDED` is not Campaign acceptance.
- Deep links reuse the existing Events, Request trace and Agent Office routes.
- The UI must not call a guessed path or field; the route is
  `GET /campaigns/{id}/telemetry` and the DTO is this section.

## 7. Integration dependency (isolated patch committed here)

The following hunk is already committed in this branch, isolated from Core98.
Integration rebases it onto the frozen `9eaf25b3` and runs the exact checks:

```rust
// both office_api_router and api_router
.route("/campaigns/{id}/telemetry", get(campaign_telemetry))

async fn campaign_telemetry(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if !authorized(&headers, &app.operator_token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match app.db.campaign_stage_telemetry(&id).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => api_error(error),
    }
}
```

If the Campaign route uses a different authorization helper, reuse that exact
helper. Do not add authority, writes or a second store.

## 8. Implementation and verification status

| Item | Status |
|---|---|
| Pure projector `native/src/stage_telemetry.rs` | **IMPLEMENTED** |
| Durable loader `native/src/db/stage_telemetry.rs` | **IMPLEMENTED** |
| Module registration | **IMPLEMENTED** |
| Focused tests (24 expected: 13 pure + 11 DB) | **NOT_TESTED exact candidate**; 21 passed on a pre-c013 working tree only |
| `cargo fmt --all -- --check` | **NOT_TESTED exact**; `cargo fmt --all` applied in the dev container |
| `cargo check -p factory-native --lib` | **NOT_TESTED exact**; earlier check predates final precision edits |
| Strict Clippy (lib + tests + `factory-core`, `test-support`) | **NOT_TESTED exact**; earlier run found 4 lints and fixes were applied |
| RO70 B1/B2 repair | **IMPLEMENTED**: truncated Attempt/Verifier/Reviewer start null; Run finish only on terminal status/event/Gate |
| DB truncation `>limit` + non-terminal Run tests | **IMPLEMENTED** in this candidate; exact run pending |
| `GET /campaigns/{id}/telemetry` route/handler | **IMPLEMENTED** in this isolated branch; integration with frozen `9eaf25b3` is **ASSIGNED** |
| Route compile/HTTP auth test | **NOT_TESTED** (Core98 CPU window; exact check assigned) |
| Office Execution/Budget consumer | **ASSIGNED** (b74) |
| Independent review, exact SHA | **ASSIGNED** (70) |
| OTEL/tracing/cancellation runtime changes | **UNSUPPORTED / separate Action** |
| New dependency, schema or migration | **ADOPTED: none** |

Historical commands, **not exact-candidate evidence** (container-native, shared
dev target, pre-c013 working tree):

```text
podman run ... cargo fmt --all
podman run ... cargo check -p factory-native --lib
podman run ... cargo test -p factory-native --lib stage_telemetry
  -> 21 passed; 0 failed
podman run ... cargo clippy -p factory-native --lib --tests -- -D warnings
  -> found 4 lints; fixes applied; rerun pending
```

No real model, paid inference, Compose product stack, browser, host network,
host socket, push or merge was used. Evidence is candidate-bound only after the
exact commit SHA is frozen.

The shared dev-target window was released after the 21-test run because a Core98
`cargo doc` was waiting on the same target lock. No further build, check or test
is run from this branch until the focused window is explicitly assigned by
Root. The strict-Clippy/check rerun and independent review remain assigned.

## 9. Known non-priority limitations

- A required-but-missing stage uses `records=1` as a sentinel observation, not
  a durable row. `recordId=null` distinguishes it; `records` is not a row count
  claim in that state.
- Reviewer usage prefers reviewer model-call rows and falls back to
  non-deterministic receipt usage. If both sources coexist, the projection can
  undercount rather than double-count; `coverage` remains qualified.
- `coverage=COMPLETE` describes the telemetry read, not lifecycle completion or
  Campaign acceptance. Only `accepted` (exact ACCEPTED Gate) claims acceptance.
