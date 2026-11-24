# Stage telemetry — Office consumer contract request

**Status:** transport and DTO shape frozen at
`7421df31c00b2d881f82b3bcd4cccff6f5e4220e`; the B1/B2 timing repair is in that
candidate with no DTO shape change. Core exact checks/review remain pending; the
route is written in the isolated branch and must land in the integrated runtime.
**Base:** `12f420936224c3553745020e9d6385007b499d98`.
**Parent plan:** [stage-telemetry-office-plan.md](stage-telemetry-office-plan.md).

The Office will not invent an endpoint, path, field or enum. This annex states
the minimum consumer needs and the questions Root must settle with the Core
owner (`factory/stage-telemetry-20261124`). Until the DTO commit lands, every
field below is **proposed**.

## 1. Current facts the request builds on

- `GET /campaigns/{id}` returns `campaign`, `authorization`, `environment`,
  `inference`, `tasks`, `runs`, `attempts`, `candidates`, related `events` and
  `linked_issues` (`native/src/bin/core.rs` `campaign_detail_projection`,
  L8428–8556). The Office `CampaignDetail` DTO currently omits `inference`
  (`office/src/coreApi.ts` L1197–1207).
- Campaign Events is an unbounded reversed list in Office; Core has a bounded
  `GET /events?after&limit` cursor (`native/src/bin/core.rs` L9062–9082) that
  Office does not use.
- `GET /agentic/requests/{id}/trace` already returns a bounded replayed
  workflow trace with steps, alerts, redacted events and truncation flags
  (`native/src/trace.rs`, `office/src/views/RequestTrace.tsx`).
- `WorkflowStepRecord` has `created_at`, `updated_at`, `attempt`, `status`,
  `kind`, input/output hashes (`native/src/workflow.rs` L389–403).
- `GET /model/calls` accepts only `limit` (handler L9802–9812); the record has
  `objective_id`/`scope_id` but no `campaign_id`
  (`office/src/coreApi.ts` L1304). The Campaign Budget tab currently renders
  Lead reservations only (`CampaignDetail.tsx` L1320–1404), not every call.
- Provider sessions expose `usage_known`, tokens, cost and free-text `error`
  (`office/src/coreApi.ts` L309–331).
- There is **no Campaign/Run/Attempt stage enum**. `WorkflowState` belongs to
  the agentic planning pipeline; `IntakeState` belongs to request intake.
  `ProgressHoldRecord`, `stagnant_checkpoints` and `unsuccessful_replans` are
  persisted but have no HTTP route.
- Rich typed errors exist for delivery/issue/GitHub/candidate-diff/model-gateway
  domains, but the generic `api_error` body is flat `{error}` and
  `run.status_changed` carries a free-text reason.
- Most DB records serialize snake_case; trace/participant/inference/delivery
  projections serialize camelCase.
- `/lead/requests/{id}` already includes that request's `model_calls` and
  `spending`; `/office/overview` exposes a measured/unmeasured budget block but
  samples only the latest 200 model calls. Neither is a Campaign-wide total.
- `office_api_router` (`core.rs` L1147–1444) is the Office-access subset; a read
  that exists only on `api_router` is not callable by the browser.
- Telemetry rules: stage duration/errors, wait/recovery and
  `KNOWN/PARTIAL/UNKNOWN` usage are targets (`docs/observability/telemetry.md`
  L33–35); redaction before export, no prompts/outputs/source (L73); unreported
  usage is never zero (L85).

## 2. Transport decision (resolved)

**Root selected Option B on 2026-11-24:**

- `GET /campaigns/{id}/telemetry`, read-only.
- Registered on the Office-access router with Campaign authorization.
- camelCase, `schemaVersion: 1`.
- Response type `CampaignStageTelemetry`, authored by Core slice `782`, is the
  contract to freeze.
- `ledgerSequence` controls staleness; do not replace it with browser time.
- Usage is exposed as measured subtotals plus `KNOWN/PARTIAL/UNKNOWN` coverage.
  Never total unknown usage as zero, and never turn zero observed calls into an
  automatic not-applicable result.
- No wait duration when the basis is missing; no model-attribution heuristic.

Option A (embed in `GET /campaigns/{id}`) is no longer the target.

## 3. Requested semantic fields

```text
StageTelemetry
  campaignId            string
  generatedAt?          RFC3339 (display only; ledgerSequence controls stale)
  coverage              COMPLETE | PARTIAL | UNKNOWN
  coverageReasons       enum[] (see §4)
  run                   TraceRun-shaped | null
  stages                Stage[] (bounded, recorded order)
  usage                 UsageRollup
  links                 { requestId?, participantIds[] }

Stage
  stageId               stable string
  stepKind              recorded kind | null
  phase                 NEW Campaign stage code (vocabulary pending;
                        must not reuse WorkflowState)
  status                PENDING | RUNNING | SUCCEEDED | FAILED | BLOCKED |
                        SKIPPED | UNKNOWN
  attempt               number
  runId                 string | null
  open                  boolean
  startedAt             RFC3339 | null
  finishedAt            RFC3339 | null
  observedDurationMs    number | null
  timingBasis           STEP_RECORD | EVENTS | EVENT_DURATION | UNKNOWN
  waitingMs             number | null
  waitKind              QUEUE | WORKER_LEASE | OWNER_APPROVAL | RETRY_BACKOFF |
                        UNKNOWN | null
  lastSequence          number | null
  error                 { code, class, retryable, attempt, recoveryRef } | null
  evidenceRefs          [{ kind, id, sha256? }]

UsageRollup
  calls                 number
  measuredCalls         number
  inputTokens           number | null
  outputTokens          number | null
  totalTokens           number | null
  costMicros            number | null
  coverage              KNOWN | PARTIAL | UNKNOWN
  byRole                [{ role, calls, coverage, tokens? }]
```

## 4. Coverage reasons and unknowns

Requested stable codes (names may change; semantics may not):

`EVENTS_TRUNCATED`, `STEPS_TRUNCATED`, `REPLAY_REJECTED`, `USAGE_UNMEASURED`,
`MISSING_TIMING`, `NO_DURABLE_RUN`, `SOURCE_UNAVAILABLE`,
`UNATTRIBUTED_MODEL_CALLS`, `UNKNOWN_WAIT_BASIS`.

Rules:

- `PARTIAL`/`UNKNOWN` must be renderable without any numeric value.
- A missing timestamp is `null`, never `generatedAt`, `created_at` of another
  record or `0`.
- Token/cost totals with unmeasured calls are not summed into a fake total;
  show measured subtotal plus `PARTIAL`.
- Zero observed calls is a real observation, not automatic `NOT_APPLICABLE`.
- `ledgerSequence` is the staleness control. A `generatedAt` value may be
  displayed but cannot substitute for the sequence.
- `ACCEPTED` is not a stage status; it belongs to the Gate.

## 5. Questions for Root / Core owner

1. Which transport (A or B), exact path and cache/poll semantics?
2. Is `stage` a lifecycle phase, a workflow step kind, or both? What is the
   stable identity when retries reuse a kind?
3. What is the authoritative timing basis for `startedAt`/`finishedAt`? Are step
   `created_at`/`updated_at` execution times or record times?
4. Which wait kinds can Core record today, and from which event/payload? If none,
   should `waitingMs` be omitted entirely rather than shown as `UNKNOWN`?
5. What typed error taxonomy exists or will be introduced? Which codes are
   retryable, and how is the recovery decision referenced?
6. How will model calls be attributed to Campaign/run/attempt/stage? Add
   `campaign_id`/`run_id`/`attempt_id` to the ledger, add a query filter, or
   return a rollup only?
7. What are the bounds (stages per response, events per stage, max payload) and
   truncation flags?
8. Which evidence references are allowed (candidate sha, receipt id, gate id,
   event sequence)? Confirm no evidence bodies.
9. How should the Office distinguish "no run yet" from "run exists but events
   are unavailable"?
10. Is `generatedAt` plus a monotonic sequence enough for stale detection, or
    will the read expose a cursor/etag?
11. Confirm that a **new** Campaign/Run/Attempt stage vocabulary is being added;
    `WorkflowState` is planning-only and must not be reused as Campaign
    execution. What is the phase set and its terminal/non-terminal semantics?
12. Will the read be registered on `office_api_router` (L1147–1444), not only
    the full `api_router`? Which method/path will the browser call?
13. What is the serialization casing of every field? Existing records are
    snake_case; trace/participant projections are camelCase.
14. Can Core expose committed progress holds (`progress_holds`) or the
    `stagnant_checkpoints`/`unsuccessful_replans` counters as the wait/blocked
    basis? If not, the UI must omit waits rather than infer them.
15. Does the projection include the existing `inference` spending status
    (`SpendingStatus`), and how are legacy excluded rows represented? If not
    included, the UI will not show Campaign spend.

## 6. Consumer acceptance for the contract

The contract is accepted for Office consumption only when:

1. Every field has a documented nullability and enum set; no free-form error
   text is required to render a stage.
2. Redaction is proven for prompts, outputs, source bodies, credentials and raw
   payloads.
3. A truncated/missing/unknown fixture is representable without inventing state.
4. Campaign attribution of model calls is either present or explicitly
   unavailable; the UI can render `UNATTRIBUTED_MODEL_CALLS`.
5. A bounded deterministic fixture can reach: complete, empty, missing timing,
   failed+retry, unknown usage, truncated events, stale refresh.
6. The Core owner confirms the exact transport and commit; Root records it in
   the parent plan before UI work starts.
7. The route is reachable through the Office-access router and uses one declared
   casing consistently.
8. The response contains no raw `event.detail`, `workflow_checkpoints.state_json`,
   model response text, prompt or source body.

## 7. Explicit non-requests

- No prompt, completion, transcript, source body, raw event payload, tool output
  or credential in the response.
- No new retry/repair/delivery operation for Office.
- No separate telemetry database or model-generated stage labels.
- No fabricated timestamps, zero usage, "current stage" heuristic or success
  state.
